# 予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| GitHub Actions CI | 実行した `ci.yml` の 5 系統（`changes`、`rust`、`languages`、`haskell-e2e`、`koka-e2e`）の最初のステップから予算検査までの経過時間の合計（秒） | <= | 300 | `bin/ci-elapsed-seconds` | [ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md), [ADR 0005 A3](adr/0005-golem-style-docs-ci-skip.md) |
| テストの skip 件数 | ワークスペースおよび各言語クレートの Rust テストにおける `#[ignore]` 属性件数（件） | <= | 0 | `bin/skipped-tests-count` | [ADR 0113 A1](adr/0113-zero-skipped-tests-budget.md) |
