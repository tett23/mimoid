# [ADR 0149](../adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) `peghs_direct` 計測記録

## 計測条件

- 基準（before）: `/tmp/mimoid-audit-2026-12-19/peghs/` の計測結果（`62d0330` 監査時点）。
- 実装後（after）: ブランチ `feat/adr-0149-hlir-llir-and-tagged-immediates`（`origin/main` `d405b08` ベース、[ADR 0144](../adr/0144-separate-host-call-from-algebraic-effects.md)–[0148](../adr/0148-mcore-demand-analysis-inline-budget-and-simplify.md) 適用済み）。
- 入力: `/tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor`（2,718,315 bytes）。
- コマンド:
  - `./target/release/mimoid compile /tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor -o /tmp/mimoid-adr0149-bench/libpeghs_direct_opt.a --target aarch64-apple-darwin --emit staticlib --stats --profile-json`
  - `./target/release/mimoid compile /tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor -o /tmp/mimoid-adr0149-bench/peghs_direct_opt.wasm --target wasm32-unknown-unknown --stats --profile-json`

## `peghs_direct` 比較結果

| 指標 | before (`62d0330` 監査) | after (`ADR 0149` + `0144–0148`) | 差分 |
| --- | ---: | ---: | ---: |
| `unknown_vregs` (native) | 295,182 | 176,865 | -118,317 (-40.1%) |
| `unknown_vregs` (wasm) | 294,113 | 175,175 | -118,938 (-40.4%) |
| `BoxInt` (native) | 89,508 | 1,870 | -87,638 (-97.9%) |
| `BoxInt` (wasm) | 89,506 | 1,806 | -87,700 (-98.0%) |
| `ConstTaggedInt` (native / wasm) | 0 | 74,427 | +74,427 |
| `TagImm63` (native / wasm) | 0 | 24 | +24 |
| `UnboxInt` (native / wasm) | 1,067 | 870 | -197 (-18.5%) |
| `DecodeBits` (native / wasm) | 728 | 586 | -142 (-19.5%) |
| `rc_scalar_skipped` (native) | 0 | 325,776 | +325,776 |
| `local_allocs` (native) | 22 | 271 | +249 (12.3x) |
| `reuse_allocs` (native) | 42 | 523 | +481 (12.5x) |
| `Dup` (native) | 137,298 | 128,492 | -8,806 (-6.4%) |
| `Drop` (native) | 114,822 | 99,516 | -15,306 (-13.3%) |
| `AllocCon` (native) | 51,157 | 47,606 | -3,551 (-6.9%) |
| `AllocThunk` (native) | 18,322 | 9,541 | -8,781 (-47.9%) |
| `Force` (native) | 31,700 | 23,385 | -8,315 (-26.2%) |
| `infer_vreg_types_us` (native) | 745,189 us | 301,763 us | -443,426 us (-59.5%) |
| `infer_vreg_types_us` (wasm) | 1,756,442 us | 304,395 us | -1,452,047 us (-82.7%) |
| `backend_codegen_us` (wasm) | 223,992 us | 71,608 us | -152,384 us (-68.0%) |
| `total_us` (native) | 17,703,089 us | 2,893,734 us | -14,809,355 us (-83.7%) |
| `libpeghs_direct_opt.a` | 32,243,352 B | 27,880,632 B | -4,362,720 B (-13.5%) |
| `peghs_direct_opt.wasm` | 18,675,306 B | 11,936,740 B | -6,738,566 B (-36.1%) |
| `aarch64_metrics.total_insns` | 6,161,604 | 6,055,774 | -105,830 (-1.7%) |
| `aarch64_metrics.mem_insns` | 2,533,376 | 2,029,780 | -503,596 (-19.9%) |
| `aarch64_metrics.branch_insns` | 863,604 | 1,638,282 | +774,678 (インライン RC 高速パス分岐) |

## 未計測項目

- 実行時プロファイル（`sample` による `__mimoid_dup` / `__mimoid_drop` leaf サンプル比率の再計測）および `micro` ワークロードの再計測は本 PR では未実施のため、[ADR 0149](../adr/0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) のステータスは `accepted-pending` とする。
- x86_64 実機での `ConstTaggedInt` / `TagImm63` / `UntagImm63` 実行検証および x86_64 インライン RC 高速パスは未実施。
