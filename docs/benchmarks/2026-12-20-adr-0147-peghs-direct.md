# Benchmark Record: root [ADR 0147](../adr/0147-interprocedural-may-throw-exception-analysis.md) (`peghs_direct.mcor`)

## 概要

[ADR 0147](../adr/0147-interprocedural-may-throw-exception-analysis.md) の実装前後で、既存の `peghs_direct.mcor`（`libpeghs 4ced2f0` 由来のキャッシュ入力）を `mimoid compile --target aarch64-apple-darwin --emit staticlib --profile-json` でコンパイルし、`mSSA` の `ExcCheck` 数、`CondBr` 数、基本ブロック数、命令数、および静的ライブラリサイズを比較した。

`ExcCheck` は `45,060` 件から `31,786` 件へ `-13,274` 件（`-29.5%`）、`CondBr` は `54,019` 件から `40,745` 件へ `-13,274` 件（`-24.6%`）、基本ブロック数は `136,687` 個から `110,139` 個へ `-26,548` 個（`-19.4%`）減少した。
あわせて、`.a` の総サイズは `30,466,936 B` から `28,186,368 B` へ `-2,280,568 B`（`-7.5%`）、`text_bytes` は `23,828,532 B` から `21,962,640 B` へ `-1,865,892 B`（`-7.8%`）、`aarch64_metrics.branch_insns` は `832,525` から `756,888` へ `-75,637`（`-9.1%`）減少した。
なお、`bench_direct` をリンクした実行時時間ベンチマークおよび `mcore.rs` の `CoreHostEffect.may_throw` 属性追加は本 PR では未実施である。

## 計測環境と再現条件

- 計測日時: `2026-12-20`（UTC `2026-12-19T16:20Z`〜`16:23Z`）
- ベースコミット: `39cc8bd`（`origin/main`、[ADR 0145](../adr/0145-single-cell-thunk-direct-call-and-escape-adapters.md) および [ADR 0151](../adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md) マージ済み）
- 入力ファイル（読み取り専用）: `/tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor`（`2,718,315 B`）
- 出力先: `/tmp/mimoid-adr0147-bench/`
- コマンド:
  - 変更前: `./target/release/mimoid compile /tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor --target aarch64-apple-darwin --emit staticlib -o /tmp/mimoid-adr0147-bench/libpeghs_before.a --profile-json 2>/tmp/mimoid-adr0147-bench/before_profile.json`
  - 変更後: `./target/release/mimoid compile /tmp/mimoid-audit-2026-12-19/peghs/peghs_direct.mcor --target aarch64-apple-darwin --emit staticlib -o /tmp/mimoid-adr0147-bench/libpeghs_after.a --profile-json 2>/tmp/mimoid-adr0147-bench/after_profile.json`

## 計測結果（mSSA および静的ライブラリ）

| 指標 | 変更前 (`39cc8bd`) | 変更後 ([ADR 0147](../adr/0147-interprocedural-may-throw-exception-analysis.md)) | 差分 |
| --- | ---: | ---: | ---: |
| `ssa_funcs` | 25,721 | 25,721 | 0 |
| `ssa_blocks` | 136,687 | 110,139 | -26,548 (-19.4%) |
| `ssa_insts` | 669,640 | 619,926 | -49,714 (-7.4%) |
| `ExcCheck` | 45,060 | 31,786 | -13,274 (-29.5%) |
| `ExcTake` | 1 | 1 | 0 |
| `ExcThrow` | 655 | 649 | -6 (-0.9%) |
| `Trap` | 0 | 6 | +6 |
| `CondBr` | 54,019 | 40,745 | -13,274 (-24.6%) |
| `Return` | 75,102 | 61,822 | -13,280 (-17.7%) |
| `Drop` | 127,871 | 113,624 | -14,247 (-11.1%) |
| `BoxInt` | 89,508 | 78,481 | -11,027 (-12.3%) |
| `ConstInt` | 80,175 | 69,015 | -11,160 (-13.9%) |
| `total_bytes` (`.a`) | 30,466,936 | 28,186,368 | -2,280,568 (-7.5%) |
| `text_bytes` | 23,828,532 | 21,962,640 | -1,865,892 (-7.8%) |
| `aarch64_metrics.total_insns` | 5,957,133 | 5,490,660 | -466,473 (-7.8%) |
| `aarch64_metrics.mem_insns` | 2,493,497 | 2,335,420 | -158,077 (-6.3%) |
| `aarch64_metrics.branch_insns` | 832,525 | 756,888 | -75,637 (-9.1%) |

## 内訳と未計測事項

残存する `ExcCheck` `31,786` 件の大半は、標的サンクが静的証明できない `Force`（`31,700` 件）に対応する保守的チェックである。
`Call`（`10,477` 件）および `ApplyClosure`（`2,862` 件）由来の不要な `ExcCheck` は、ほぼすべて削減された（`Call + ApplyClosure = 13,339` 件に対し、`ExcCheck` 削減 `13,274` 件）。
なお、並列実行中のフルワークスペーステストと同時計測となったため、コンパイル時間の比較（wall clock `total_us = 16,025,655` 対 `45,635,397`）にはホスト負荷の影響が混入しており参考外とした。
`bench_direct` による実行時時間・命令数の比較は未実施（`accepted-pending` で追跡する）。
