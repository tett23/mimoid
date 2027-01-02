# CI 実行予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| CI 合計計算時間 | 1 回の `ci.yml` 実行で完了または実行された全ジョブの実行時間（`completed_at - started_at`）の合計（秒） | <= | 3600 | `bin/ci-run-compute-seconds` | [ADR 0482 A1](adr/0482-track-ci-total-compute-and-queue-metrics.md) |
| `macos-15` 最大キュー待ち時間 | 1 回の `ci.yml` 実行における `macos-15` ジョブの開始待ち時間（`started_at - created_at`）の最大値（秒） | <= | 900 | `bin/ci-macos-queue-seconds` | [ADR 0482 A1](adr/0482-track-ci-total-compute-and-queue-metrics.md) |
