# ADR 0478: main への後続プッシュによる古い CI 実行の自動キャンセル

Status: proposed

## 文脈

現在の通常 CI ワークフロー（`.github/workflows/ci.yml`）では、`pull_request` の古い実行だけが自動キャンセルされ、`main` ブランチへの `push` 実行は後続コミットが届いても完了するまで走り続ける。
そのため、`main` へ短時間に連続してプルリクエストをマージすると、すでに新しいコミットで追い越された古い `main` 実行がランナー枠を占有し続ける。

特に `macos-15` ランナーは GitHub のプラン制約により同時実行数が最大 5 ジョブに制限されており、古い `main` 実行の滞留は後続のプルリクエストと最新の `main` 検証の双方に長時間のキュー待ちを生む。
本 ADR は、既存のプルリクエスト向けキャンセル動作と夜間およびリリース系の非キャンセル動作を保ったまま、追い越された `main` プッシュの通常 CI 実行だけを自動キャンセルする設定変更を定める。

## 調査した事項

`origin/main`（コミット `016eac10`）における [.github/workflows/ci.yml](../../.github/workflows/ci.yml) の 1 行目から 13 行目を確認し、トリガーと並列実行制御の仕様を確かめた。
`ci.yml` は `push`（`branches: [main]`）と `pull_request` のみをトリガーとしており、11 行目から 13 行目では `group` を `${{ github.event_name == 'pull_request' && format('ci-pr-{0}', github.event.pull_request.number) || format('ci-run-{0}', github.run_id) }}`、`cancel-in-progress` を `${{ github.event_name == 'pull_request' }}` と定義している。

この `github.run_id` を用いたグループ名と `cancel-in-progress: false` の組み合わせは、[root ADR 0005](0005-golem-style-docs-ci-skip.md) の 2 節が `main` 上の各コミット検証を途中で取り消さないために導入したものである。
しかし、`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）の実測記録によれば、2027-01-02 時点で #348 から #359 までの古い `main` 実行 6 件がキューに滞留しており、手動キャンセルによって全体の待機件数が 11 件から 5 件へ減少した。
同調査の一次参照によれば、GitHub Free、Pro、Team プランの macOS ランナー同時実行上限は標準ランナーと larger ランナーを合算して最大 5 ジョブである。

あわせて、他ワークフローの `concurrency` と後続報告経路を `016eac10` 時点で確認した。

- `.github/workflows/nightly.yml` の 22 行目から 24 行目は `group: nightly-${{ github.ref }}` および `cancel-in-progress: false` であり、定期検証が後続実行で取り消されない。
- `.github/workflows/compiler-release.yml` の 19 行目から 21 行目は `group: compiler-release-${{ github.ref }}` および `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` であり、タグ `v*` のリリースビルドは取り消されない。
- `.github/workflows/docs.yml` の 11 行目から 13 行目は `docs-pr-{0}` と `docs-run-{0}` を分け、`push` 側のキャンセルを無効にしている。
- `.github/workflows/budget-report.yml` の 25 行目から 28 行目と `.github/workflows/report-ci-failure.yml` の 24 行目から 28 行目は `github.event.workflow_run.conclusion != 'cancelled'` を条件に含めており、キャンセルされたワークフロー実行を予算違反や障害として誤起票しない（[root ADR 0151](0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)）。

## 実装すること

### 1. `.github/workflows/ci.yml` の `concurrency` 更新

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) の 11 行目から 13 行目を次の式へ変更し、`pull_request` の PR 単位キャンセルを維持したまま、`main` への `push` を単一グループへ束ねて自動キャンセルする。

```yaml
concurrency:
  group: ${{ github.event_name == 'pull_request' && format('ci-pr-{0}', github.event.pull_request.number) || format('ci-push-{0}', github.ref) }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' || (github.event_name == 'push' && github.ref == 'refs/heads/main') }}
```

`group` に `ci-push-${{ github.ref }}` を使うことで、`main` の実行どうしは `ci-push-refs/heads/main` で競合して古い実行だけが取り消され、`ci-pr-<番号>` を使うプルリクエスト実行とはグループが完全に分離される。
`cancel-in-progress` に `github.event_name == 'push' && github.ref == 'refs/heads/main'` を明示することで、将来 `workflow_dispatch` などを追加しても意図しないイベントの実行を取り消さない。

### 2. 他ワークフローの非キャンセル維持と文書更新

[.github/workflows/nightly.yml](../../.github/workflows/nightly.yml) の 22 行目から 24 行目、[.github/workflows/compiler-release.yml](../../.github/workflows/compiler-release.yml) の 19 行目から 21 行目、および [.github/workflows/docs.yml](../../.github/workflows/docs.yml) の 11 行目から 13 行目は変更せず、夜間検証、タグリリース、および文書検査の完了を保つ。
また、[.github/workflows/budget-report.yml](../../.github/workflows/budget-report.yml) の `conclusion != 'cancelled'` ガードを維持し、キャンセルされた `main` 実行で予算違反 Issue が起票されない状態を保つ。

本 ADR の採択および実装時には、[root ADR 0005](0005-golem-style-docs-ci-skip.md) の `Status` 行へ `ci.yml` の `push` 並列実行制御を本 ADR で一部置換した旨を記録し、[docs/specifications.md](../specifications.md) および README 類の CI 記述を同期する。

## 実装しないこと

- `.github/workflows/nightly.yml` と `.github/workflows/compiler-release.yml`（タグプッシュ時）の自動キャンセル化。
- `.github/workflows/docs.yml` の `main` プッシュ実行に対する自動キャンセル化。
- GitHub リポジトリの Merge Queue 導入やブランチ保護規則の自動変更、ならびに `macos-15` 投入ジョブ数自体の削減（別 ADR で扱う）。

## 不変条件

- I1: `pull_request` イベントに対する `ci.yml` の `concurrency.group` は `ci-pr-<PR番号>` となり、`cancel-in-progress` が `true` に評価されるため、同一プルリクエストの先行実行のみがキャンセルされ他のプルリクエストおよび `main` の実行には干渉しない。
- I2: `main` ブランチへの `push` イベントに対する `ci.yml` の `concurrency.group` は `ci-push-refs/heads/main` となり、`cancel-in-progress` が `true` に評価されるため、後続の `main` プッシュ開始時に未完了の先行 `main` 実行は自動的にキャンセルされる。
- I3: `.github/workflows/nightly.yml` の `cancel-in-progress` は `false` のまま維持され、`.github/workflows/compiler-release.yml` のタグ `push` イベントに対する `cancel-in-progress` も `false` のまま維持される。
- I4: キャンセル完了した `CI` ワークフロー実行を受け取る `.github/workflows/budget-report.yml` は `conclusion != 'cancelled'` 条件により `report` ジョブを実行せず、誤った予算違反 Issue を起票しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| PR #100 の新規プッシュと PR #101 の実行中ジョブ | `ci-pr-100` の先行実行のみキャンセルされ `ci-pr-101` は継続する | I1 |
| `main` へコミット A 実行中にコミット B をプッシュ | 同一グループ `ci-push-refs/heads/main` によりコミット A がキャンセルされコミット B のみ実行される | I2 |
| PR #100 の実行と `main` プッシュの同時発生 | `ci-pr-100` と `ci-push-refs/heads/main` でグループが分かれ相互にキャンセルされない | I1, I2 |
| `nightly.yml` の実行と `compiler-release.yml` のタグ `v1.0.0` プッシュ | ともに `cancel-in-progress` が `false` となり自動キャンセルされない | I3 |
| キャンセルされた `main` の `CI` 実行完了後 | `budget-report.yml` の `report` ジョブがスキップされる | I4 |

## 受けいれ条件

- A1: `.github/workflows/ci.yml` の `concurrency` が I1 と I2 を満たす式に更新され、`main` への連続プッシュ時に古い未完了実行が `cancelled` となり最新実行が完了する。
- A2: `.github/workflows/nightly.yml` の `cancel-in-progress: false` と `.github/workflows/compiler-release.yml` の `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` が変更されずに維持されている。
- A3: キャンセルされた `main` 実行の完了後に `.github/workflows/budget-report.yml` が `budget-violation` Issue を起票しない。

## テスト設計

- `adr0478_i1_i2_ci_concurrency_cancels_superseded_pr_and_main`: CI スクリプトテスト（`scripts/ci/test.sh` または専用検証スクリプト）で `.github/workflows/ci.yml` の `concurrency.group` と `cancel-in-progress` を解析し、`pull_request` で `ci-pr-` かつ有効、`push` かつ `refs/heads/main` で `ci-push-` かつ有効になる定義であることを検証する。
- `adr0478_i3_nightly_and_release_keep_no_cancel`: `.github/workflows/nightly.yml` が `cancel-in-progress: false` を保ち、`.github/workflows/compiler-release.yml` が `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` を保つことを検査する。
- `adr0478_i4_a3_budget_report_skips_cancelled_runs`: `.github/workflows/budget-report.yml` に `github.event.workflow_run.conclusion != 'cancelled'` が含まれることを検査し、マージ後の連続 `main` プッシュで古い実行の `cancelled` 遷移と `budget-report.yml` のスキップを GitHub Actions 上で確認する。

## トレードオフ

`main` 上の連続マージで途中コミットの CI 実行が取り消されるため、複数マージの合間に回帰が混入した場合の切り分けには事後的な `git bisect` が必要になる。
しかし、各コミットはマージ前のプルリクエスト上で同一の `ci.yml` 検査を通過しており、2027-01-02 に手動キャンセルだけで待機キューが 11 件から 5 件へ減った通り、古い `main` 実行による `macos-15` 5 並列枠の占有解消を優先する。

代替案として GitHub の Merge Queue による順次検証も考えられるが、マージまでの待ち時間が増加し設定変更を伴うため、まずは単一ワークフローの `concurrency` 修正で最小限かつ即時効果のある改善を行う。

## 参考文献

- `docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）
- [root ADR 0005: Golem 方式のドキュメント専用ワークフロー分離と docs-only 判定の導入](0005-golem-style-docs-ci-skip.md)
- [root ADR 0151: CI 失敗および予算違反の Issue 起票接続、形式検証の自動化、および適合性監査指摘の是正](0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md)
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（1 行目から 13 行目、コミット `016eac10`）
- [.github/workflows/nightly.yml](../../.github/workflows/nightly.yml)（22 行目から 24 行目、コミット `016eac10`）
- [.github/workflows/compiler-release.yml](../../.github/workflows/compiler-release.yml)（19 行目から 21 行目、コミット `016eac10`）
- [.github/workflows/budget-report.yml](../../.github/workflows/budget-report.yml)（25 行目から 28 行目、コミット `016eac10`）
