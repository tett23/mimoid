# [ADR 0053](../adr/0053-uniform-representation-for-values-in-untyped-positions.md) / [ADR 0067](../adr/0067-uniform-value-comparisons-and-exactint-ops.md) 均一値表現と演算規則のベンチマーク比較（2026-12-16）

## 概要

[ADR 0053](../adr/0053-uniform-representation-for-values-in-untyped-positions.md) と [ADR 0067](../adr/0067-uniform-value-comparisons-and-exactint-ops.md) の実装前後で、[scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) を各 5 回実行し、出力サイズ・ヒープ割り当て・実行時間を比較した。

## 計測条件

- ターゲット: `wasm32-unknown-unknown`（Node.js v26.13.1）および `aarch64-apple-darwin`（`cc -O2`）
- 比較対象: `main`（変更前ベースライン 5 回） vs 本ブランチ（変更後 5 回）
- 注意: 本ブランチ側の計測時点のホスト負荷平均は `136.06 108.12 105.98`（並列ビルド・テスト実行による高負荷状態）であり、割り当て回数 0 の純粋ループ（`sum_loop`, `licm_loop`）にも大きな実行時間ばらつきが生じている。

## 出力サイズとヒープ割り当ての比較

| ワークロード | 変更前サイズ | 変更後サイズ | 変更前ヒープ / `allocs` | 変更後ヒープ / `allocs` |
| --- | ---: | ---: | --- | --- |
| `workloads.json` (Wasm) | 9,800 B | 11,751 B | `non_tail` mem_all=1,966,080 | `non_tail` mem_all=1,966,080 |
| `workloads.json` (AArch64 obj) | 16,875 B | 19,972 B | `non_tail` allocs=98,978 / `tree_fbip` 2,047 / `list_fbip` 1,201 | `non_tail` allocs=98,978 / `tree_fbip` 2,047 / `list_fbip` 1,201 |
| `cyclic_ones.json` (Wasm) | 3,057 B | 3,281 B | mem_all=0 | mem_all=0 |
| `cyclic_ones.json` (AArch64 obj) | 4,190 B | 4,494 B | allocs=1, peak=32 | allocs=1, peak=32 |

スカラー専用ループ（`sum_loop`, `licm_loop`, `lazy_unused`）のヒープ割り当ては引き続き `allocs=0` であり、小整数即値タグ付けにより `tree_fbip`, `list_fbip`, `non_tail`, `cyclic_ones` でも追加のヒープ割り当ては発生していない。

## 5 回計測の中央値（ms）

| ターゲット | ワークロード | `main` 中央値 (ms) | ブランチ中央値 (ms) | 比 (`branch / main`) |
| --- | --- | ---: | ---: | ---: |
| WASM | `sum_loop` | 4.3105 | 15.5041 | 3.60x |
| WASM | `licm_loop` | 3.4377 | 23.9724 | 6.97x |
| WASM | `tree_fbip` | 1.5868 | 7.4406 | 4.69x |
| WASM | `non_tail` | 1.6030 | 2.8055 | 1.75x |
| WASM | `lazy_unused` | 0.0003 | 0.0004 | 1.33x |
| WASM | `list_fbip` | 2.7062 | 8.8055 | 3.25x |
| WASM | `cyclic_ones` | 0.1167 | 0.1799 | 1.54x |
| NATIVE | `sum_loop` | 4.2346 | 5.5410 | 1.31x |
| NATIVE | `licm_loop` | 4.6812 | 38.3192 | 8.19x |
| NATIVE | `tree_fbip` | 0.3954 | 2.6974 | 6.82x |
| NATIVE | `non_tail` | 1.6502 | 7.7694 | 4.71x |
| NATIVE | `lazy_unused` | 0.0000 | 0.0000 | — |
| NATIVE | `list_fbip` | 0.3888 | 3.7234 | 9.58x |
| NATIVE | `cyclic_ones` | 0.0138 | 0.0184 | 1.33x |

`main` 計測時（低負荷）と本ブランチ計測時（ホスト負荷平均 `136.06`）でマシン負荷が大きく異なるため、純粋スカラー計算（`sum_loop`, `licm_loop`）を含めて見かけ上の比率が `1.10x` を超えている。`ADR 0053 A3` の `<= 1.10x` 判定は、ホスト負荷が落ち着いた環境で同条件の再計測を行う必要がある。
