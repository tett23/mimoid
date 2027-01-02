# ADR 0005: Golem 方式のドキュメント専用ワークフロー分離と docs-only 判定の導入

Status: superseded [{"part":"ci.yml の push 並列実行制御","by":["docs/adr/0478-cancel-superseded-main-ci-runs.md"]}]

## 文脈

[ADR 0001](0001-ci-docs-only-and-time-budget.md) により、`mimoid` はすでに `docs/` 配下と一部のルート文書だけの変更時に `rust` ジョブをスキップする仕組みを備えている。
しかし、現行の実装は `tett23/golem`（`tett23/golem ADR 0009`、`tett23/golem ADR 0021`）と比べてワークフロー分離、文字コード引用の抑止、対象拡張子の網羅性、`docs/` 参照の整合検査、およびゲートジョブの構成が不足している。
本 ADR は、`mimoid` のドキュメント専用更新におけるビルドとテストのスキップ処理を `tett23/golem` と同等の構造へ揃える仕様を定める。

## 調査した事項

現行の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) と [scripts/ci-docs-only.sh](../../scripts/ci-docs-only.sh) を確認し、`tett23/golem` の該当ファイルと比較して次の 5 点の差異を確かめた。

1. **ワークフローの分離と並列実行制御**: `mimoid` は `adr` ジョブと `rust` ジョブを [.github/workflows/ci.yml](../../.github/workflows/ci.yml) に混在させ、全体に `cancel-in-progress: true` と `CI-${{ ... || github.ref }}` を設定している。一方 `tett23/golem` は ADR 検査を `.github/workflows/docs.yml`（`adr` ジョブ）へ切り離し、`.github/workflows/ci.yml` の `concurrency` は `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` として `push` 時のグループに `github.run_id` を使うことで `main` 上のコミット検証が後続プッシュで取り消されないようにしている。
2. **変更パス抽出と `core.quotePath=false`**: `mimoid` は [.github/workflows/ci.yml](../../.github/workflows/ci.yml) 内の bash で `git diff --name-only --no-renames "$start" "$HEAD_SHA"` を実行しており、`-c core.quotePath=false` を指定していないため非 ASCII ファイル名が二重引用符でエスケープされて `docs/?*` に一致しない。`tett23/golem` の `scripts/ci/changed-paths.sh` は `git -c core.quotePath=false diff --no-renames --name-only "$RANGE"` を独立スクリプトとして持ち、`pull_request` は `BASE...HEAD`、`push` は `BASE..HEAD`（先頭がすべて `0` の場合や空の場合は終了コード 3）で安全側に倒す。
3. **ルート直下 `*.md` の判定**: [scripts/ci-docs-only.sh](../../scripts/ci-docs-only.sh) は `README`、`README.*`、`CONTRIBUTING`、`CONTRIBUTING.*`、`LICENSE`、`LICENSE.*` だけを文書とみなしており、`CHANGELOG.md` などその他のルート直下 `*.md` ファイルの変更では `rust` ジョブを実行する。`tett23/golem` の `scripts/ci/needs-build.sh` はルート直下の任意の `*.md`（`^[^/]+\.md$`）をビルド不要とする。
4. **`docs/` 参照漏れの検査（`docs-refs`）**: `rg -n 'docs/' src/ tests/ scripts/ Cargo.toml` で確認した結果、現在の `mimoid` の Rust ソースとテストに `docs/` 配下を読み込む箇所はない。しかし将来 `include_str!` やテストフィクスチャで `docs/` 内のファイルを参照した場合に、[scripts/ci-docs-only.sh](../../scripts/ci-docs-only.sh) の `is_build_input` への追記漏れを自動で防ぐ仕組みがない。
5. **単一ゲートジョブ `ci`**: `tett23/golem` の `scripts/ci/gate.sh` は `changes`、ビルド系ジョブ（スキップ時 `skipped`）、および関連検査ジョブの結果を集約する最終 `ci` ジョブを提供し、ブランチ保護の必須チェックを `ci`（`ci.yml`）と `adr`（`docs.yml`）の 2 項目へ集約できるようにしている。

なお、直近の PR #2（`docs/research/haskell-and-scala-poc-evaluation.md` ほか README のみ更新）では [.github/workflows/ci.yml](../../.github/workflows/ci.yml) 上で `CI/adr` が 6 秒で通過し `CI/rust` がスキップされたことを `gh pr checks` で確認した。

## 実装すること

### 1. 変更パス取得と `docs/` 参照検査の独立スクリプト化

次のスクリプトを `scripts/ci/` 配下に置く（既存 `scripts/ci-docs-only.sh` と `scripts/test-ci-docs-only.sh` のテストを引き継ぐ）。

- `scripts/ci/changed-paths.sh`: `EVENT [BASE HEAD]` を受け取り、`pull_request` では `BASE...HEAD`、`push` では `BASE` が非ゼロかつ空でない場合に `BASE..HEAD` に対して `git -c core.quotePath=false diff --no-renames --name-only` を実行する。範囲を確定できないイベントや入力では終了コード 3 で終了する。
- `scripts/ci/needs-build.sh`（または [scripts/ci-docs-only.sh](../../scripts/ci-docs-only.sh) の拡張）: `--list` で `BUILD_DOCS`（コードまたはテストが読む `docs/` パス一覧）を出力し、標準入力のパスが 1 件以上あり、すべてが `BUILD_DOCS` を除く `docs/?*`、ルート直下の `*.md`、またはルート直下の `README` / `README.*` / `CONTRIBUTING` / `CONTRIBUTING.*` / `LICENSE` / `LICENSE.*` である場合だけビルド不要（`needs-build.sh` では `false`）を返す。
- `scripts/ci/docs-refs.sh`: `src/`、`tests/`、`Cargo.toml`、および `scripts/`（テストスクリプト自体と `/adr/` 引用を除く）から `docs/[A-Za-z0-9_./-]*\.(md|toml|txt|json)` およびパス組み立て用の `"docs"` リテラル（`docs-refs: docs/<path>` 注釈の有無）を走査し、`--list` に未登録の `docs/` 参照があれば非ゼロ終了する。
- `scripts/ci/gate.sh`: `ci` ジョブが受け取る `needs` JSON（`changes`、`rust`）を検証し、すべてが `success` または `skipped` であれば終了コード 0、欠落または失敗があれば終了コード 1 を返す。

### 2. `.github/workflows/docs.yml` と `.github/workflows/ci.yml` の分離

- `.github/workflows/docs.yml` を新設し、`main` への `push` とすべての `pull_request` で `adr` ジョブ（`adr-guard --allow-status --allow-links`）を実行する。パスフィルタ（`paths` / `paths-ignore`）は付けず、ドキュメントだけの変更でも必須チェック `adr` が待ちにならないようにする。
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml) は `changes`、`rust`、`ci` の 3 ジョブ構成へ改める。
  - `concurrency` は `group: ${{ github.event_name == 'pull_request' && format('ci-pr-{0}', github.event.pull_request.number) || format('ci-run-{0}', github.run_id) }}`、`cancel-in-progress: ${{ github.event_name == 'pull_request' }}` とする。
  - `changes` ジョブは `docs-refs.sh`、ヘルパーテスト群（`test-ci-docs-only.sh`、`test-ci-budget.sh`）、および `changed-paths.sh` と `needs-build.sh` を実行し、`build` 出力と予算用の経過秒数 `elapsed_seconds` を出力する。
  - `rust` ジョブは `needs: changes` と `if: needs.changes.outputs.build == 'true'` を持ち、従来のフォーマット、Clippy、全テスト、Tier-1 ターゲット検査、および 300 秒予算検査を実行する。
  - `ci` ジョブは `needs: [changes, rust]` と `if: always()` を持ち、`scripts/ci/gate.sh` を実行する。

### 3. ドキュメントと既存 ADR の更新

採択および実装完了時に、[ADR 0001](0001-ci-docs-only-and-time-budget.md) のワークフロー分離、分類規則、およびゲート構成に関する部分を `superseded` として記録し、[README.md](../../README.md)、[README.ja.md](../../README.ja.md)、および [docs/specifications.md](../specifications.md) の CI 構成の説明を更新する。

## 実装しないこと

- GitHub リポジトリ設定上の Ruleset / Branch Protection の自動変更（メンテナンス手順として案内する）。
- `golem` のような textlint 環境や日本語マニュアル自動ビルドの追加。
- 300 秒 CI 時間予算の閾値変更（[docs/budgets.md](../budgets.md) の `<= 300` は維持する）。

## 不変条件

- I1: `main` への `push` とすべての `pull_request` では、変更内容にかかわらず `.github/workflows/docs.yml` の `adr` ジョブが `adr-guard` を実行する。
- I2: 変更パスが 1 件以上あり、そのすべてが `BUILD_DOCS` を除く `docs/` 配下、ルート直下の `*.md`、またはルート直下の `README` / `CONTRIBUTING` / `LICENSE`（拡張子付きを含む）である場合、`needs-build.sh` は `false` を返し、`ci.yml` の `rust` ジョブは実行されず、`ci` ジョブは成功する。
- I3: 空の差分入力、取得不能な差分範囲、リネーム元を含む非文書パス、`src/`、`tests/`、`scripts/`、`.github/workflows/` の変更、または `BUILD_DOCS` に含まれる `docs/` ファイルの変更では `needs-build.sh` が `true` を返し、`rust` ジョブが実行される。
- I4: `src/`、`tests/`、`Cargo.toml`、または `scripts/` に `--list` 未登録の `docs/` 読み込みパスがあるとき、`docs-refs.sh` は非ゼロで失敗し、ドキュメントのみ変更として `rust` を省略させない。
- I5: `gate.sh` は必要な全ジョブが `success` または `skipped` のときにのみ終了コード 0 を返し、1 つでも `failure`、`cancelled`、または `missing` があれば終了コード 1 を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空入力または差分確定不能（終了コード 3） | `build=true`（`rust` を実行） | I3 |
| `docs/仕様案.md`（非 ASCII パス）だけの変更 | `-c core.quotePath=false` により `build=false`、`rust` スキップ、`ci` 成功 | I2, I5 |
| ルートの `CHANGELOG.md` だけの変更 | `build=false`、`rust` スキップ、`ci` 成功 | I2, I5 |
| `docs/adr/0005-golem-style-docs-ci-skip.md` だけの変更 | `docs.yml` の `adr` 実行、`rust` スキップ、`ci` 成功 | I1, I2, I5 |
| `tests/` が `docs/spec.txt` を参照するが `BUILD_DOCS` 未記載 | `docs-refs.sh` が非ゼロ終了 | I4 |
| `rust` が `failure` のときの `gate.sh` | 終了コード 1 | I5 |

## 受けいれ条件

- A1: ドキュメントのみを変更したプルリクエストおよび `main` へのプッシュで、`docs.yml` の `adr` が成功し、`ci.yml` の `changes` と `ci` のみが実行されて `rust` が `skipped` になる。
- A2: `scripts/ci/` の自動テストが I2 から I5 の境界ケース（非 ASCII パス、ルート `*.md`、空入力、範囲エラー、`docs-refs` 漏れ、`gate.sh` 異常系）をすべて通過する。
- A3: 非ドキュメント変更時の `changes` から各 `rust` 系統完了までの合計時間が [docs/budgets.md](../budgets.md) の 300 秒予算以内に収まる。

## テスト設計

- I2, I3: 既存の 9 ケースに加え、ルート `CHANGELOG.md`、非 ASCII パス `docs/日本語.md`、スペースを含む `docs/a b.md`、`BUILD_DOCS` 一覧対象のモック入力、`docs` 同名ファイル、`docsx/a.md` に対する `needs-build.sh` と `changed-paths.sh` の失敗先行テストを追加する。
- I4: 一時ディレクトリに `src/` または `scripts/` が `docs/sample.md` を読むダミーファイルを置き、`docs-refs.sh` が未登録時に非ゼロ終了し、`BUILD_DOCS` 登録後に 0 で終了するテストを追加する。
- I5: `gate.sh` に `{"changes":{"result":"success"},"rust":{"result":"skipped"}}`（0）、`rust: failure`（1）、`rust: cancelled`（1）、`missing`（1）を与えるテストを追加する。
- A1, A3: ワークフロー適用後、ドキュメントのみのコミットおよびコード変更コミットで GitHub Actions の `Docs` / `CI` 実行結果を目視確認する。

## トレードオフ

- `docs.yml` と `ci.yml` を分けることで、ドキュメントだけの PR でコード側ワークフローと独立に ADR 検査履歴が残る一方、ワークフロー定義ファイルが 1 つ増える。
- `gate.sh` と 3 つの `scripts/ci/*.sh` スクリプトを新設する代わりに、`ci.yml` 内のインラインシェルを減らし、ローカルで単体テスト可能な形で `tett23/golem` と保守手順を揃えられる。

## 参考文献

- [ADR 0001: docs/ のみ変更時の Rust 検査省略と CI 時間予算 300 秒の導入](0001-ci-docs-only-and-time-budget.md)
- `tett23/golem` `docs/adr/0009-ci-speed.md`、`docs/adr/0021-docs-workflow-and-ci-gate.md`
- `tett23/golem` `.github/workflows/docs.yml`、`.github/workflows/ci.yml`
- `tett23/golem` `scripts/ci/changed-paths.sh`、`scripts/ci/needs-build.sh`、`scripts/ci/docs-refs.sh`、`scripts/ci/gate.sh`
