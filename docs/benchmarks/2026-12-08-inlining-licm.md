# 回帰ベンチマーク計測（2026-12-08: インライン展開、サンク沈降、投機的 LICM と CSE 後）

本記録は、[ADR 0008](../adr/0008-inlining-thunk-sinking-and-ssa-licm-cse.md) による `mCore` 小関数インライン展開、条件付きサンク沈降、手続き間純粋性伝播、および `mSSA` 投機的 LICM と CSE 導入後における共通 7 ワークロードの実測値を保持する不変スナップショットである。

## 計測環境とコマンド

- **対象ビルド**: `feat/adr-0008-opt-inlining-licm`（Rust リリースビルド `cargo build --release --locked`）
- **ホスト環境**: Apple Silicon（`aarch64-apple-darwin`）、Wasm ランタイム `node`
- **実行コマンド**: `CARGO_INCREMENTAL=0 sh scripts/run-benchmarks.sh`
- **AArch64 静的命令計測**: `target/release/mimoid compile benchmarks/workloads.json -o <tmp.o> --target aarch64-apple-darwin --emit obj` に対する `otool -tV`

## コンパイル統計とサイズ

`benchmarks/workloads.json`（6 ワークロード）のコンパイル結果と [レジスタ割り付け後スナップショット](2026-12-08-regalloc.md) からの比較は以下のとおりである。

- `wasm32-unknown-unknown` バイナリサイズ: `10511` bytes
- `aarch64-apple-darwin` オブジェクトサイズ（`--emit obj`）: `16941` bytes
- AArch64 `.text` 静的命令数（`otool -tV`）: 総命令数 `3176`、メモリアクセス命令数 `1004`、分岐命令数 `537`
- 最適化統計（`--stats`）: `inlined_calls: 6`、`thunks_sunk: 1`、`licm_hoisted: 43`、`cse_eliminated: 21`、`thunks_strictified: 1`、`loops_lowered: 11`、`tail_calls_emitted: 12`、`cps_functions_converted: 4`、`trampolines_lowered: 12`
- `ValType` 分類集計（`--stats`）: `scalar_vregs: 231`、`heap_ptr_vregs: 145`、`small_int_vregs: 0`、`unknown_vregs: 114`
- `benchmarks/cyclic_ones.json`: `EXPECTED_ERROR (mimoid: compile error: unbound variable 'ones')`

## 実行時間とメモリ統計

| ワークロード | WebAssembly（時間 / メモリ増加） | ARM64 ネイティブ（期待値 / 時間 / 確保回数 / ピーク生存） | 前回（[ADR 0007](../adr/0007-native-linear-scan-regalloc.md)）比（ARM64 時間） |
| --- | --- | --- | --- |
| `sum_loop`（500 万回） | `15.4690 ms` / 初回 `0 B`（合計 `0 B`） | `12500002500000` / `8.3352 ms` / `0 回` / `0 B` | 6.3782 ms → 8.3352 ms |
| `licm_loop`（500 万回） | `24.6498 ms` / 初回 `0 B`（合計 `0 B`） | `9175000000` / `8.1448 ms` / `0 回` / `0 B` | 14.1308 ms → 8.1448 ms（1.74 倍、初期比 8.44 倍） |
| `tree_fbip`（50 × 2047） | `54.3472 ms` / 初回 `23789568 B`（合計 `142737408 B`） | `67584` / `17.4774 ms` / `796205 回` / `25511296 B` | 14.3108 ms → 17.4774 ms |
| `non_tail`（5 万段） | `28.8691 ms` / 初回 `6029312 B`（合計 `36044800 B`） | `50000` / `5.0222 ms` / `200005 回` / `6400160 B` | 9.7330 ms → 5.0222 ms（1.94 倍） |
| `lazy_unused`（`x = 100000`） | `0.0003 ms` / 初回 `0 B`（合計 `0 B`） | `100001` / `0.0000 ms` / `0 回` / `0 B` | 2.1470 ms → 0.0000 ms（先行評価消滅） |
| `list_fbip`（200 × 1000） | `38.4957 ms` / 初回 `6422528 B`（合計 `38600704 B`） | `700500` / `2.5270 ms` / `201201 回` / `6435216 B` | 4.9996 ms → 2.5270 ms（1.98 倍） |
| `cyclic_ones` | コンパイルエラー（想定未実装） | コンパイルエラー（想定未実装） | 対象外 |
