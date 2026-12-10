# 回帰ベンチマーク計測（2026-12-10: 内蔵プロファイラ導入、シンボルインターン、IR 最適化、トランポリン統合後）

本記録は、[ADR 0028](../adr/0028-builtin-compile-ir-and-size-profiler.md) から [ADR 0032](../adr/0032-cps-trampoline-frame-consolidation.md) までの統合後 `main` における実行性能、バイナリサイズ、IR 品質、およびコンパイル速度の実測値を保持する不変スナップショットである。
比較対照には、[ADR 0027](../adr/0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) 統合時点の [ベースライン調査報告](../research/ir-optimization-size-and-compile-speed-baseline.md)（コミット `d3ac8e3`）を用いる。

## 計測環境とコマンド

すべての計測は Apple Silicon（`aarch64-apple-darwin`）上で `CARGO_INCREMENTAL=0 cargo build --release --locked` でビルドした `target/release/mimoid` を用いて行った。

- 実行時間とヒープ計測: `CARGO_INCREMENTAL=0 sh scripts/run-benchmarks.sh`（Wasm ランタイム `node` と [driver.js](../../benchmarks/driver.js)、ARM64 ネイティブ `cc -O2` と [driver.c](../../benchmarks/driver.c)）
- 1x プロファイリングと逆アセンブル: `target/release/mimoid compile benchmarks/workloads.json -o <out> --target <triple> [--emit obj] --profile-json`（別途 `--profile` 出力と `otool -tV` を併用）
- 250x スケーリング計測: 名前衝突なく複製した `250x` 入力（`core_funcs = 8,252`、`ssa_funcs = 11,003`、`ssa_insts + ssa_terms = 112,267`）に対する `mimoid compile ... --profile-json`

## コンパイル統計とバイナリサイズ（`workloads.json` と `cyclic_ones.json`）

`AbiManifest` の到達可能コンストラクタ選別（[ADR 0029](../adr/0029-reachable-abi-manifest-ctors.md)）、`mSSA` の DCE と再結合と型伝播（[ADR 0030](../adr/0030-mssa-dce-reassociation-and-valtype-propagation.md)）、および単一バウンスクロージャトランポリン統合（[ADR 0032](../adr/0032-cps-trampoline-frame-consolidation.md)）により、Wasm と ARM64 の双方でコードサイズとメタデータサイズが大きく縮小した。

| 項目 | 統合前（`d3ac8e3`） | 統合後（`ADR 0028` から `0032`） | 差分 |
| --- | --- | --- | --- |
| `workloads.json` Wasm 総サイズ | `19,204` B | `10,705` B | `-44.3%` |
| Wasm `Custom(mimoid.abi.v1)`（`abi_ctors`） | `6,095` B（`343`） | `229` B（`4`） | `-96.2%` |
| Wasm `Code` セクション（関数数と本体） | `12,535` B（`113`、`12,378` B） | `9,877` B（`109`、`9,727` B） | `-21.2%` |
| `workloads.json` ARM64 `.o` 総サイズ | `20,239` B | `16,883` B | `-16.6%` |
| ARM64 `.text` バイト数（`cps_tramp` 関数数と容量） | `13,284` B（`29` 関数、`7,484` B） | `10,352` B（`25` 関数、`4,672` B） | `-22.1%`（`cps_tramp` `-37.6%`） |
| ARM64 `aarch64_metrics`（総命令、メモリ、分岐） | `3,321` / `1,150` / `531` | `2,588` / `815` / `457` | 総命令 `-22.1%`、メモリ `-29.1%` |
| `cyclic_ones.json` Wasm / ARM64 `.o` サイズ | `8,924` B / `4,214` B | `3,057` B / `4,190` B | Wasm `-65.7%` / ARM64 `-0.6%` |
| `workloads.json` IR（`ssa_funcs` / `ssa_blocks` / `ssa_insts` / `ssa_terms`） | `51` / `172` / `442` / `172` | `47` / `155` / `311` / `155` | 合計命令 `-24.1%` |
| `workloads.json` `ValType`（`Scalar` / `HeapPtr` / `SmallInt` / `Unknown`） | `284` / `162` / `0` / `137` | `246` / `135` / `0` / `51` | `unknown_vregs` `-62.8%` |
| `workloads.json` `rc_drops_emitted` / `cse_eliminated` / `trampolines_lowered` | `40` / `43` / `12` | `23` / `44` / `11` | `rc_drops` `-42.5%` |

1x `workloads.json` のその他の `--stats` 項目は、`reuse_allocs: 4`、`loops_lowered: 11`、`tail_calls_emitted: 12`、`thunks_strictified: 1`、`inlined_calls: 6`、`thunks_sunk: 1`、`licm_hoisted: 43`、`cps_functions_converted: 4`、および `rc_scalar_skipped: 0` であった。

ARM64 逆アセンブリ（`otool -tV`）でも、`ADR 0030` による最適化効果を確認した。
`_licm_loop` ではループ本体の不変式がループ前へ単一化されて 3 命令（`sub x14, x14, #0x1`、`add x20, x20, x13`、`b`）と `cbnz` へ縮退し、`_sum_loop` でも即値吸収済み `ConstInt` の退避が消滅していた。

## 実行時間とメモリ統計

単一バウンスクロージャ統合と DCE およびループ不変式の再結合により、非末尾再帰ワークロード `non_tail` とループ計算 `licm_loop` で顕著な実行時間短縮とヒープ削減を達成した。

| ワークロード | WebAssembly（統合後時間 / メモリ `mem_first` と `mem_all`） | ARM64 ネイティブ（期待値 / 統合後時間 / 確保数 / 解放と再利用 / ピーク） | 統合前（`d3ac8e3`）比 |
| --- | --- | --- | --- |
| `sum_loop`（500 万回） | `9.5941 ms` / `0 B`（`0 B`） | `12500002500000` / `3.2932 ms` / `0 回` / `hits=0, frees=0` / `0 B` | Wasm `9.9509 ms` → `9.5941 ms` |
| `licm_loop`（500 万回） | `12.8554 ms` / `0 B`（`0 B`） | `9175000000` / `3.4954 ms` / `0 回` / `hits=0, frees=0` / `0 B` | ARM64 `4.8464 ms` → `3.4954 ms`（`-27.9%`） |
| `tree_fbip`（50 × 2047） | `1.1535 ms` / `65536 B`（`393216 B`） | `67584` / `0.4006 ms` / `2047 回` / `hits=0, frees=0` / `65504 B` | ほぼ同等（`0.4024 ms` 対 `0.4006 ms`） |
| `non_tail`（5 万段） | `0.9139 ms` / `1966080 B`（`1966080 B`） | `50000` / `1.2272 ms` / `98978 回` / `hits=49488, frees=98978` / `1583712 B` | Wasm 時間 `-39.4%` と総増加 `-83.4%`、ARM64 時間 `-42.3%` と確保 `-50.0%` |
| `lazy_unused`（`x = 100000`） | `0.0002 ms` / `0 B`（`0 B`） | `100001` / `0.0000 ms` / `0 回` / `hits=0, frees=0` / `0 B` | 先行評価消滅を維持 |
| `list_fbip`（200 × 1000） | `1.4997 ms` / `65536 B`（`65536 B`） | `700500` / `0.2770 ms` / `1201 回` / `hits=0, frees=0` / `35216 B` | Wasm `mem_all` `327680 B` → `65536 B`（`-80.0%`） |
| `cyclic_ones`（1 万段） | `0.0936 ms` / `0 B`（`0 B`） | `10000` / `0.0114 ms` / `1 回` / `hits=0, frees=0` / `32 B` | Wasm `8924 B` → `3057 B` |

## コンパイル速度の内訳（`1x` および `250x`）

内蔵プロファイラ（[ADR 0028](../adr/0028-builtin-compile-ir-and-size-profiler.md)）とシンボルインターン（[ADR 0031](../adr/0031-symbol-interning-and-dense-compiler-tables.md)）導入後における `1x`（`workloads.json`）および `250x` 入力のコンパイル時間を示す。
なお、統合前の `d3ac8e3` では `pass_bench`（`frontend_decode` と `lower_frontend_core` を含まない）を用いて計測していたため、統合後の `mcore` 最適化群は `specialize_typeclasses_us` から `rewrite_non_tail_recursion_us` までの合算値で対応づける。

| 対象と項目 | 統合前（`d3ac8e3` `pass_bench`） | 統合後（`--profile-json`） | 差分と内訳備考 |
| --- | --- | --- | --- |
| `1x` Wasm 総コンパイル時間（フロントエンド含む、CLI `--profile`） | `2.31 ms`（`parse_json 0.48` + `emet_lower 0.67` + `e2e_fcm_wasm 1.16`） | `1.597 ms`（`total_us = 1597`） | `-30.9%`（フロント除き `0.984 ms` 対 `1.16 ms`、`backend_codegen_us = 124`、IR ダンプ `0 us`） |
| `250x` Wasm `mcore` 最適化合算 | `mcore_opt`: `103.61 ms` | `45.50 ms`（`45,498 us`） | `-56.1%`（`simplify_core_us = 27,637`、`rewrite_non_tail_recursion_us = 12,226`） |
| `250x` Wasm `backend_codegen` | `wasm_emit`: `26.61 ms` | `14.92 ms`（`14,924 us`） | `-43.9%` |
| `250x` Wasm 総時間（フロントエンド含む全工程） | 未計測（フロント + バックエンド単純和 `256.67 ms`） | `216.62 ms`（`216,616 us`） | `frontend_decode = 41.90 ms`、`lower_frontend_core = 34.18 ms`、`ssa` とトランポリン `55.43 ms` |
| `250x` ARM64 `.o` `backend_codegen` | `nat_emit`: `67.92 ms` | `48.84 ms`（`48,836 us`） | `-28.1%`（`mcore` 最適化合算 `40.40 ms`、`total_us = 244,976`） |
