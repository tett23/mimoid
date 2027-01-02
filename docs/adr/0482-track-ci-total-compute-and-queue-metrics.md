# ADR 0482: CI の合計計算時間と `macos-15` キュー待ち時間の別枠計測

Status: accepted

## 文脈

現在の通常 CI の時間予算は、[docs/budgets.md](../budgets.md) に `GitHub Actions CI <= 300` 秒として定義されている。
この予算を測る `bin/ci-elapsed-seconds` は、`changes` ジョブの開始から各ジョブ末尾の `bin/check-ci-budget` までの wall-clock 経過時間だけを加算する（[root ADR 0001](0001-ci-docs-only-and-time-budget.md) A2、[root ADR 0005](0005-golem-style-docs-ci-skip.md) A3）。

しかし、この wall-clock 経過時間の仕組みは、マトリクス分割によって膨張する総計算時間やランナーのキュー待ち時間を検知できない。
`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）によれば、PR #361（Haskell 変更）では単一ジョブが 5 分枠近辺で動作する裏側で、`macos-15` 29 ジョブの合計計算時間が 6,747 秒、`ubuntu-latest` 33 ジョブの合計計算時間が 4,937 秒に達し、`macos-15` の最大キュー待ち時間は 21,063 秒（5.85 時間）に及んだ。

本 ADR は、`docs/budgets.md` の既存 300 秒予算と `bin/check-ci-budget` の構文および動作を一切壊さずに、実行単位の CI 合計計算時間と `macos-15` キュー待ち時間を別枠で計測し、予算超過を GitHub Issue へ記録する仕組みを定める。

## 調査した事項

`origin/main`（コミット `016eac10`）の関連ファイルと `tett23/dotfiles` の `bin/budget-check` を確認し、次の 4 つの構造的制約を確かめた。

第一に、`docs/budgets.md:3-6` の最初の表には `GitHub Actions CI`（`<= 300`、`bin/ci-elapsed-seconds`、`[ADR 0001 A2, ADR 0005 A3]`）と `テストの skip 件数`（`<= 0`、`bin/skipped-tests-count`、`[ADR 0113 A1]`）の 2 行のみがある。
`.github/workflows/ci.yml` では `changes`（102 行目）、`rust`（189 行目）、`languages`（531 行目）、`haskell-e2e`（624 行目）、`language-tests`（707 行目）の各ジョブが `sh bin/check-ci-budget` を実行している。

第二に、`bin/check-ci-budget:5-20` は `.dotfiles/bin/budget-check --measure-to "$results" docs/budgets.md` を実行し、結果ファイルの全行が `R` レコードかつ 8 フィールド、比較演算子 `<=`、閾値と実測値が非負整数（`/^[0-9]+$/`）であることを要求する。
さらにいずれか 1 行でも超過（`$8 + 0 > $5 + 0`）または計測エラーがあれば即座に終了コード `1` で失敗し、`GitHub Actions CI` 行の実測値を `elapsed_seconds` として出力する。
`scripts/test-ci-budget.sh:45-101` および `tests/zero_skipped_tests_budget_adr0113.rs:73-138` はこの振る舞いを自動検証している。

第三に、実行途中の個別ジョブ内で動く `bin/check-ci-budget` は、同じ workflow run に属する他の並列マトリクスジョブの完了時刻を知ることができない。
特に最初の `changes` ジョブの時点では `rust` や `languages` や `haskell-e2e` がまだ起動しておらず、ランナーのキュー待ち時間も確定していない。
さらに `tett23/dotfiles` の `bin/budget-check:106-119,161-164` は指定ファイルの最初の表だけを評価し、各計測コマンドの実行時に `GH_TOKEN` と `GITHUB_TOKEN` を `unset` してトークンを隔離する（`dotfiles ADR 0132`）。

第四に、`.github/workflows/budget-report.yml` は `CI` ワークフローの完了後（`workflow_run: types: [completed]`）に起動し、`permissions` に `contents: read`、`issues: write`、`actions: read` を持つ。
また、本リポジトリにはすでに通常 CI 以外の予算を別ファイルへ分離した前例（`docs/budgets-nightly.md`、`docs/scala3/budgets.md`）が存在する。

| 対象 | `016eac10` の制約 | 本 ADR の設計への影響 |
| --- | --- | --- |
| `docs/budgets.md:3-6` | 最初の表を `bin/check-ci-budget` が全ジョブで評価 | 最初の表を変更せず `root ADR 0001 A2`、`0005 A3`、`0113 A1` を保つ |
| `bin/check-ci-budget:7-16` | 全行を必須成功、整数のみ、1 行でも違反で即失敗 | 実行完了後に測る指標を同じ表へ混ぜられない |
| `budget-check:161-164` | 計測コマンド実行時に `GH_TOKEN` と `GITHUB_TOKEN` を除去 | 事前の別ステップで `jobs` JSON をファイルへ保存して渡す |
| `.github/workflows/budget-report.yml` | `CI` 完了後に実行され `actions: read` と `issues: write` を保有 | 実行全体の集計と `budget-check --report-from` の実行基盤に使える |

## 実装すること

### 1. 実行単位の予算一覧 `docs/budgets-ci-run.md` の新設

`docs/budgets.md` の最初の表は一切変更せず、実行完了後に評価する専用の予算ファイル `docs/budgets-ci-run.md` を新設する。
表の形式は `.dotfiles/bin/budget-check` が読む標準の 6 列構成とし、次の 2 つの指標を定義する。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| CI 合計計算時間 | 1 回の `ci.yml` 実行で完了または実行された全ジョブの実行時間（`completed_at - started_at`）の合計（秒） | <= | 3600 | `bin/ci-run-compute-seconds` | `[ADR 0482 A1](adr/0482-track-ci-total-compute-and-queue-metrics.md)`（`docs/budgets-ci-run.md` 上の表記） |
| `macos-15` 最大キュー待ち時間 | 1 回の `ci.yml` 実行における `macos-15` ジョブの開始待ち時間（`started_at - created_at`）の最大値（秒） | <= | 900 | `bin/ci-macos-queue-seconds` | `[ADR 0482 A1](adr/0482-track-ci-total-compute-and-queue-metrics.md)`（`docs/budgets-ci-run.md` 上の表記） |

`3600` 秒（60 分）および `900` 秒（15 分）は暫定の上限値（`仮の値`）である。
`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）の計測表では、`haskell` 以外の 7 PR の `ubuntu-latest` と `macos-15` 合算計算時間がいずれも 1,500 秒未満だった一方、PR #361（`haskell`）は両 OS 合計 11,684 秒、PR #355 から #363 の `macos-15` 最大キュー待ち時間はすべて 1,932 秒から 21,983 秒だった。
したがって、この閾値は現状の過剰な shard 投入と `macos-15` 滞留を即座に GitHub Issue として可視化でき、高速化施策の導入後は別 ADR で引き下げられる。

### 2. 集計コマンド `bin/ci-run-compute-seconds` と `bin/ci-macos-queue-seconds` の追加

POSIX シェル（`sh` と `jq` または `awk`）で動作する 2 つの計測スクリプトを `bin/` に追加する。
両スクリプトは環境変数 `MIMOID_CI_JOBS_JSON`（または第 1 引数）で与えられた GitHub Actions `jobs` API 互換 JSON ファイルのみを読み取り、ネットワークアクセスやトークン環境変数を参照しない。

- `bin/ci-run-compute-seconds`: `jobs` 配列から `conclusion != "skipped"` かつ `started_at` と `completed_at` が非 null である全ジョブの `completed_at - started_at`（整数秒）を合計し、単一の非負整数を標準出力に出す。ファイル不在、JSON 不正、ジョブ数 0、または `completed_at < started_at` のジョブがある場合は終了コード `1` で失敗する。
- `bin/ci-macos-queue-seconds`: `jobs` 配列から `labels` に `"macos-15"` を含み、`conclusion != "skipped"` かつ `created_at` と `started_at` が非 null であるジョブの `started_at - created_at`（整数秒）の最大値を単一の非負整数で出力する。該当する `macos-15` ジョブが 0 件の場合（`docs-only` 実行など）は `0` を出力し、ファイル不在、JSON 不正、または `started_at < created_at` のジョブがある場合は終了コード `1` で失敗する。

### 3. `.github/workflows/budget-report.yml` での計測と Issue 報告

`.github/workflows/budget-report.yml` に、完了したトリガー対象が `CI` ワークフロー（`default_branch` 上で `conclusion != 'cancelled'`、または `workflow_dispatch` で `run_id` 指定時）である場合の後処理ステップを追加する。
最初に `GH_TOKEN: ${{ github.token }}` を持つステップで `gh api --paginate "repos/${{ github.repository }}/actions/runs/${RUN_ID}/jobs?per_page=100"` を実行し、`jq -s '{jobs: [.[].jobs[]]}'` で全ページを 1 つの `jobs` 配列へ統合した JSON を `"$RUNNER_TEMP/ci-run-jobs.json"` へ書き出す。
続いて、`MIMOID_CI_JOBS_JSON="$RUNNER_TEMP/ci-run-jobs.json"` を渡して `sh .dotfiles/bin/budget-check --measure-to "$RUNNER_TEMP/ci-run-budget-results" docs/budgets-ci-run.md` を実行し、`sh .dotfiles/bin/budget-check --report-from "$RUNNER_TEMP/ci-run-budget-results"` により予算超過を既存の `budget-violation` Issue 運用（[root ADR 0151](0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）へ接続する。

`budget-report.yml` にはデフォルトで `--fail-on-violation` を渡さず、超過時はジョブを失敗させずに Issue の起票と更新のみを行う。
これにより、キュー待ち時間の外部要因で `Budget report` ワークフロー自体が赤くなり続けることを防ぐ。

## 実装しないこと

- `docs/budgets.md` の最初の表、`bin/ci-elapsed-seconds`、`bin/check-ci-budget`、および `ci.yml` 各ジョブの 300 秒 wall-clock 予算検査は変更しない。
- `ci.yml` へ `actions: read` 権限を付与する変更は行わない。
- PR ブランチ上の実行に対して `macos-15` キュー待ち時間による自動 Issue 起票は行わず、既存の `budget-report.yml` と同じく `default_branch` の完了実行のみを対象とする。
- `macos-15` の shard 削減やジョブ構成の変更自体は別 ADR とし、本 ADR では計測と記録のみを扱う。

## CLI の呼び出しとヘルプ

`bin/ci-run-compute-seconds` と `bin/ci-macos-queue-seconds` は `bin/ci-elapsed-seconds` と同じく引数を任意（環境変数 `MIMOID_CI_JOBS_JSON` で入力パスを指定、第 1 引数での上書きも許可）とし、成功時は 1 行の非負整数のみを標準出力へ返す。

```sh
MIMOID_CI_JOBS_JSON=/path/to/jobs.json sh bin/ci-run-compute-seconds
MIMOID_CI_JOBS_JSON=/path/to/jobs.json sh bin/ci-macos-queue-seconds
```

引数 `--help` を与えた場合は、入力仕様と終了コード（正常 `0`、入力エラー `1`）を簡潔に表示して終了コード `0` で終了する。

```text
Usage: MIMOID_CI_JOBS_JSON=<jobs.json> bin/ci-run-compute-seconds [<jobs.json>]
Print total compute seconds across non-skipped jobs in a GitHub Actions jobs JSON file.
Exit 0 with a non-negative integer on stdout, or exit 1 on missing/invalid input.
```

## 不変条件

- `I1`: `docs/budgets.md` の最初の表、`bin/ci-elapsed-seconds`、`bin/check-ci-budget`、および既存のテスト（`scripts/test-ci-budget.sh` と `tests/zero_skipped_tests_budget_adr0113.rs`）の判定結果が変更前と一致する。
- `I2`: `bin/ci-run-compute-seconds` は `conclusion != "skipped"` の全ジョブの `completed_at - started_at` 合計秒数を単一の非負整数で返し、不正入力または時刻逆転では終了コード `1` で失敗する。
- `I3`: `bin/ci-macos-queue-seconds` は `labels` に `"macos-15"` を含む非スキップジョブの `started_at - created_at` 最大秒数を返し、対象ジョブが 0 件のときは `0` を返し、不正入力または時刻逆転では終了コード `1` で失敗する。
- `I4`: `docs/budgets-ci-run.md` の表は `tett23/dotfiles` の `bin/budget-check --measure-to` がエラー行 `E` を出さずに `R` 行 2 件として読み取れる形式である。
- `I5`: `budget-check --measure-to` による計測実行時に `GH_TOKEN` と `GITHUB_TOKEN` が除去された状態でも、`MIMOID_CI_JOBS_JSON` を経由して両スクリプトが正常に終了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `docs/budgets.md` に対する `bin/check-ci-budget` と既存テスト | `GitHub Actions CI` と `テストの skip 件数` のみが読まれ全件通過する | I1 |
| 非スキップ 2 ジョブ（各 100 秒と 250 秒）と `skipped` 1 ジョブの JSON | `bin/ci-run-compute-seconds` が `350` を出力して終了コード `0` を返す | I2 |
| `completed_at < started_at` を含む JSON または空の `jobs: []` | `bin/ci-run-compute-seconds` が終了コード `1` で失敗する | I2 |
| `macos-15` 2 ジョブ（待ち 10 秒と 120 秒）と `ubuntu-latest`（待ち 300 秒）の JSON | `bin/ci-macos-queue-seconds` が `120` を出力する | I3 |
| `ubuntu-latest` のみの `docs-only` 実行 JSON | `bin/ci-macos-queue-seconds` が `0` を出力して終了コード `0` を返す | I3 |
| `env -u GH_TOKEN -u GITHUB_TOKEN` 下で `budget-check --measure-to` に `docs/budgets-ci-run.md` を渡す | `E` 行 0 件かつ `R` 行 2 件の結果ファイルが出力される | I4, I5 |

## 受けいれ条件

- `A1`: `docs/budgets-ci-run.md`、`bin/ci-run-compute-seconds`、および `bin/ci-macos-queue-seconds` が追加され、既存の `bin/check-ci-budget`、`scripts/test-ci-budget.sh`、および `tests/zero_skipped_tests_budget_adr0113.rs` が無修正のまま通過すること。
- `A2`: 新設する自動テストが `I2` から `I5` の正常系と異常系の境界入力をすべて検証して通過すること。
- `A3`: `.github/workflows/budget-report.yml` が `CI` 完了時にページネーション込みで `jobs` JSON を取得し、`docs/budgets-ci-run.md` の計測結果を `--report-from` へ渡して `budget-violation` Issue を作成または更新できること。
- `A4`: `docs/specifications.md` と `README.md` および `README.ja.md` が、従来の 300 秒 wall-clock 予算に加えて `docs/budgets-ci-run.md` による合計計算時間と `macos-15` キュー待ち時間の事後監視を説明していること。

## テスト設計

- `adr0482_i1_existing_ci_budget_checks_unchanged`: `scripts/test-ci-budget.sh` および `cargo test --test zero_skipped_tests_budget_adr0113` を実行し、`root ADR 0001 A2`、`root ADR 0005 A3`、および `root ADR 0113 A1` の検査がすべて変化なく通ることを確かめる。
- `adr0482_i2_ci_run_compute_seconds_boundaries`: モックの `jobs` JSON フィクスチャ（正常複数ジョブ、`skipped` 混在、ページ連結後配列、時刻逆転、空配列、ファイル不在）に対し、`bin/ci-run-compute-seconds` の出力値と終了コードを検証する。
- `adr0482_i3_ci_macos_queue_seconds_boundaries`: `macos-15` と `ubuntu-latest` の混在、`macos-15` 0 件（`docs-only` 相当）、複数 `macos-15` ジョブの最大値選択、および時刻逆転に対する `bin/ci-macos-queue-seconds` の出力値と終了コードを検証する。
- `adr0482_i4_i5_budget_check_parses_ci_run_table_without_tokens`: `GH_TOKEN` と `GITHUB_TOKEN` を明示的に除去した環境下で `budget-check --measure-to`（または同一プロトコルのハーネス）に `docs/budgets-ci-run.md` とモック JSON を渡し、`R` 行 2 件が生成されることを検証する。
- `adr0482_a3_workflow_dispatch_replay`: 実装後の手動および CI 確認として、`budget-report.yml` を既存 `CI` run ID に対して `workflow_dispatch` で実行し、`CI 合計計算時間` と `macos-15 最大キュー待ち時間` の結果アーティファクトまたは Issue 更新が期待どおり動くことを確認する。

## トレードオフ

### 利点

- 既存の `docs/budgets.md` と `bin/check-ci-budget` に手を加えないため、現行の 5 系統ジョブにおける 300 秒予算検査や `root ADR 0113` の skip 件数検査を壊すおそれがない。
- `budget-report.yml` 側の `actions: read` 権限で `jobs` JSON を事前取得し、`budget-check` へファイル経由で渡す設計により、`ci.yml` への権限追加と `dotfiles ADR 0132` のトークン隔離違反を同時に回避できる。
- PR ごとに赤くするのではなく `default_branch` 完了後に Issue へ記録するため、他 PR 混雑によるキュー待ち時間の揺らぎで開発者のマージ作業を止めない。

### リスクと緩和策

- `workflow_run` で複数ページにわたる大量ジョブ（PR #361 規模の 60 ジョブ以上）の JSON を取得する際、API の一時的な HTTP 502（`docs/research/2027-01-02-ci-speedup-options.md` でも `PR #353` で観測）が起きる可能性がある。これに対し、`gh api --paginate` のリトライまたは取得失敗時の明確なログ出力を入れ、本処理が通常の `budget-results-*` 集計を妨げない構成にする。
- `workflow_run` は `main` 上の実行完了後のみ走るため、マージ前の PR 段階での計算時間増大は事後検出になる。この点は PR 段階での `ci.yml` 5 分タイムアウトと、本 ADR で蓄積される Issue 履歴の組み合わせで補う。

## 参考文献

- `docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）
- [root ADR 0001](0001-ci-docs-only-and-time-budget.md)
- [root ADR 0005](0005-golem-style-docs-ci-skip.md)
- [root ADR 0113](0113-zero-skipped-tests-budget.md)
- [root ADR 0151](0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)
- `tett23/dotfiles` コミット `fc39cd029f784c4dfd04776ecd2cf1d7846d3032`（`bin/budget-check`、`dotfiles ADR 0126`、`dotfiles ADR 0132`、`dotfiles ADR 0166`）
- `tett23/mimoid` コミット `016eac10`（`docs/budgets.md`、`bin/ci-elapsed-seconds`、`bin/check-ci-budget`、`.github/workflows/ci.yml`、`.github/workflows/budget-report.yml`、`scripts/test-ci-budget.sh`、`tests/zero_skipped_tests_budget_adr0113.rs`）
