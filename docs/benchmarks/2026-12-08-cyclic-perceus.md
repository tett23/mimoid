# 回帰ベンチマーク計測（2026-12-08: 循環 LetThunk、FBIP 末尾再利用、Perceus drop 後）

本記録は、[ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md) による循環 `LetThunk` のフィールド後埋めと不死化、末尾文脈 `AllocReuse` 伝播、および `ptr_mask` と `__mimoid_drop` による Perceus 参照カウント解放導入後における共通 7 ワークロードの実測値を保持する不変スナップショットである。

## 計測環境とコマンド

- **対象ビルド**: `feat/adr-0009-cyclic-perceus`（Rust リリースビルド `cargo build --release --locked`）
- **ホスト環境**: Apple Silicon（`aarch64-apple-darwin`）、Wasm ランタイム `node`
- **実行コマンド**: `CARGO_INCREMENTAL=0 sh scripts/run-benchmarks.sh`
- **AArch64 静的命令計測**: `target/release/mimoid compile benchmarks/workloads.json -o <tmp.o> --target aarch64-apple-darwin --emit obj` に対する `otool -tV`

## コンパイル統計とサイズ

`benchmarks/workloads.json`（6 ワークロード）のコンパイル結果と [インライン展開、サンク沈降、投機的 LICM と CSE 後スナップショット](2026-12-08-inlining-licm.md) からの比較は以下のとおりである。

- `wasm32-unknown-unknown` バイナリサイズ: `11302` bytes
- `aarch64-apple-darwin` オブジェクトサイズ（`--emit obj`）: `18254` bytes
- AArch64 `.text` 静的命令数（`otool -tV`）: 総命令数 `3481`、メモリアクセス命令数 `1101`、分岐命令数 `602`
- 最適化統計（`--stats`）: `reuse_allocs: 4`、`inlined_calls: 6`、`thunks_sunk: 1`、`licm_hoisted: 43`、`cse_eliminated: 21`、`thunks_strictified: 1`、`loops_lowered: 11`、`tail_calls_emitted: 12`、`cps_functions_converted: 4`、`trampolines_lowered: 12`、`rc_drops_emitted: 40`、`rc_scalar_skipped: 0`
- `ValType` 分類集計（`--stats`）: `scalar_vregs: 235`、`heap_ptr_vregs: 145`、`small_int_vregs: 0`、`unknown_vregs: 114`
- `benchmarks/cyclic_ones.json`: コンパイル成功、`wasm32-unknown-unknown` `1965` bytes、`aarch64-apple-darwin` オブジェクトサイズ `3191` bytes（`licm_hoisted: 5`、`cse_eliminated: 4`）

## 実行時間とメモリ統計

| ワークロード | WebAssembly（時間 / メモリ増加） | ARM64 ネイティブ（期待値 / 時間 / 確保回数 / 再利用と解放 / ピーク生存） | 前回（[ADR 0008](../adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md)）比 |
| --- | --- | --- | --- |
| `sum_loop`（500 万回） | `18.2478 ms` / 初回 `0 B`（合計 `0 B`） | `12500002500000` / `8.4576 ms` / `0 回` / `hits=0, frees=0` / `0 B` | 8.3352 ms → 8.4576 ms（同等） |
| `licm_loop`（500 万回） | `23.5473 ms` / 初回 `0 B`（合計 `0 B`） | `9175000000` / `8.4996 ms` / `0 回` / `hits=0, frees=0` / `0 B` | 8.1448 ms → 8.4996 ms（同等） |
| `tree_fbip`（50 × 2047） | `43.6340 ms` / 初回 `20840448 B`（合計 `125370368 B`） | `67584` / `18.1554 ms` / `692832 回` / `hits=478966, frees=478972` / `6860048 B`（総要求 `22203360 B`） | ARM64 ピーク `25511296 B` → `6860048 B` |
| `non_tail`（5 万段） | `24.6874 ms` / 初回 `6029312 B`（合計 `35979264 B`） | `50000` / `6.6046 ms` / `200005 回` / `hits=149999, frees=150004` / `1600192 B`（総要求 `6400160 B`） | ARM64 ピーク `6400160 B` → `1600192 B` |
| `lazy_unused`（`x = 100000`） | `0.0004 ms` / 初回 `0 B`（合計 `0 B`） | `100001` / `0.0000 ms` / `0 回` / `hits=0, frees=0` / `0 B` | 0.0000 ms（先行評価消滅維持） |
| `list_fbip`（200 × 1000） | `2.7814 ms` / 初回 `65536 B`（合計 `262144 B`） | `700500` / `0.7282 ms` / `1201 回` / `hits=0, frees=0` / `35216 B`（総要求 `35216 B`） | ARM64 確保 `201201` → `1201` 回、時間 `2.5270 ms` → `0.7282 ms`、Wasm 時間 `38.4957 ms` → `2.7814 ms` |
| `cyclic_ones`（1 万段） | `0.1620 ms` / 初回 `0 B`（合計 `0 B`） | `10000` / `0.0304 ms` / `1 回` / `hits=0, frees=0` / `32 B`（総要求 `32 B`） | 初回計測成功（期待値 `10000` 一致） |
