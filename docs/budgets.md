# 予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| GitHub Actions CI | 実行したジョブ系列（`adr`、`rust`、および `languages` の各系統）の最初のステップから予算検査までの経過時間の合計（秒） | <= | 300 | `bin/ci-elapsed-seconds` | [ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md) |
