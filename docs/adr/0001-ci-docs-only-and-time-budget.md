# ADR 0001: docs/ のみ変更時の Rust 検査省略と CI 時間予算 300 秒の導入

Status: superseded [{"by":["docs/adr/0005-golem-style-docs-ci-skip.md"],"part":"ワークフロー構成、変更パス取得、ルート直下 *.md 分類、docs/ 参照検査、および ci ゲート"},{"by":["docs/adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md"],"part":"budget-check --report-from による自動 issue 起票の見送り"}]

## 文脈

文書だけを変更したコミットやプルリクエストで Rust のビルドとテストを毎回走らせると、待機時間が長くなり CI 資源を消費する。
また、`mimoid` の CI が肥大化して開発の回転を落とさないよう、通常 CI の実行時間の上限を 300 秒に固定する必要がある。
本 ADR は、`docs/` 配下を含む文書だけの変更時に Rust のビルドとテストを省略する規則と、CI 時間予算 300 秒の計測および強制の仕組みを定める。

## 調査した事項

現在の [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（コミット `6367125` 時点）を確認し、次の 3 点の不足を確かめた。

- 変更パスの分類処理は `docs/adr/*` や `docs/research/*` など個別のパスだけを列挙しており、`docs/` 配下に新しく置かれた一般的な文書やサブディレクトリ（将来のモジュール別ディレクトリを含む）を文書扱いにしていない。
- プルリクエスト時の比較範囲に `git merge-base` を使っておらず、ベースブランチ側の先行コミットが差分へ混入するおそれがある。
- `rust` ジョブのタイムアウトは 10 分（600 秒）であり、実行時間を 300 秒以内で計測して合否を判定する仕組みと `docs/budgets.md` が存在しない。

また、直近の GitHub Actions の実行履歴（`gh run list -R tett23/mimoid`）では、`README.md` と `README.ja.md` だけを変えた `6367125` の実行（ID `47976184185`）が `adr` ジョブ 12 秒で完了して `rust` ジョブを省略し、初回コミット `37eec81` の実行（ID `47975561571`）は 46 秒で完了したことを確認した。

他リポジトリの既存実装として、次の 3 点を参照した。

- `tett23/golem`（`scripts/ci/needs-build.sh:27-37`）と `tett23/sofel`（`ci/documentation-only.rules:3`）は、ビルドまたはテストの入力として明示したファイルを除き、`docs/` 配下全体とルート直下の文書をビルド不要と判定している。
- `tett23/sofel`（`scripts/ci-docs-only.sh:17-22`）は、`pull_request` イベントで `git merge-base "$base" "$head"` を使って分岐点からの差分だけを取り出している。
- `tett23/ktav`（`docs/adr/0013-separate-adr-and-rust-ci.md:20`、`docs/budgets.md:1-5`、`bin/check-ci-budget:1-21`、`bin/ci-elapsed-seconds:1-15`）は、`tett23/dotfiles` の `bin/budget-check` を使って各ジョブの経過秒数を加算し、合計 300 秒以内であることを CI 上で検査している。
- `tett23/dotfiles` の最新コミットは `de920769ddbc414c2c3ac4abf00e0370ab1d1356` であり、`bin/budget-check --measure-to` が `docs/budgets.md` の表（見出し `| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |`）を評価する。

## 実装すること

### 文書のみ変更時の判定（`scripts/ci-docs-only.sh`）

変更ファイルの分類ロジックを独立したシェルスクリプト `scripts/ci-docs-only.sh` へ切り出し、POSIX シェルと標準コマンド（macOS の BSD 版および Linux の GNU 版の双方で動く形）で実装する。
スクリプトは標準入力から変更ファイル一覧（改行区切り、または改名前後を含む `git diff --name-only` の出力）を受け取り、Rust の検査が必要かを判定する。

文書のみとみなすファイルは、次のとおりとする。

- ルート直下の `README`、`README.*`、`CONTRIBUTING`、`CONTRIBUTING.*`、`LICENSE`、`LICENSE.*`
- `docs/` 配下のすべてのファイル（`docs/budgets.md` および将来の `docs/<module>/...` を含む。ただし、ビルドまたはテストの入力として明示したファイル一覧を除く）

変更ファイルが 0 件の場合、差分取得に失敗した場合、比較元のコミット（`pull_request` では `git merge-base`、`push` では `github.event.before`）が解決できない場合、または `Cargo.toml` が無い場合は、安全側に倒して判定結果を決定する（`Cargo.toml` が無いときは Rust 検査不要、あるときで差分不明なら Rust 検査必要とする）。
`docs/budgets.md` だけの変更では Rust のビルドとテストを省略するが、予算の検査（`bin/check-ci-budget`）自体は `adr` ジョブ内で毎回実行するため省略されない。

### CI 時間予算 300 秒の定義と計測

`docs/budgets.md` を新設し、通常 CI の時間予算を 300 秒以下として定義する。
計測と検証のために次の 2 つのスクリプトを `bin/` に配置する。

- `bin/ci-elapsed-seconds`: 環境変数 `MIMOID_CI_STARTED_AT`（ジョブの最初のステップで記録した UNIX 秒）と `MIMOID_CI_PREVIOUS_SECONDS`（先行ジョブからの引き継ぎ秒数、既定値 `0`）から、現在時刻までの累積経過秒数を計算して標準出力の最終行に出す。
- `bin/check-ci-budget`: 外部から取得した `.dotfiles/bin/budget-check --measure-to` で `docs/budgets.md` を計測し、結果が `<= 300` であることと計測行数が 1 件であることを検証し、失敗時は非ゼロ終了し、成功時は `elapsed_seconds` を `GITHUB_OUTPUT` へ書き出す。

### ワークフロー（`.github/workflows/ci.yml`）の更新

`adr` ジョブと `rust` ジョブの両方に `timeout-minutes: 5` を設定し、各ジョブの最初のステップで `MIMOID_CI_STARTED_AT` を環境変数へ記録する。
`adr` ジョブでは `adr-guard`、変更パス判定、`tett23/dotfiles`（コミット `de920769ddbc414c2c3ac4abf00e0370ab1d1356` 固定、`persist-credentials: false`）の取得、および `sh bin/check-ci-budget` を実行して `elapsed_seconds` を出力する。
`rust` ジョブでは `MIMOID_CI_PREVIOUS_SECONDS` に `needs.adr.outputs.elapsed_seconds` を引き継ぎ、`ubuntu-latest` と `macos-15` の各実行系統の末尾で `sh bin/check-ci-budget` を実行する。
これにより、`adr` から各 `rust` 実行系統の完了までのクリティカルパスが 300 秒以内であることを毎回機械的に検査する。

### README の更新

[README.md](../../README.md) と [README.ja.md](../../README.ja.md) の開発および CI の説明を更新し、`docs/` 配下とルート文書だけの変更時は ADR 検査と CI 予算検査のみを実行して Rust のビルドとテストを省略すること、および通常 CI の予算が 300 秒（`docs/budgets.md`）であることを明記する。

## 実装しないこと

- タグ打ち時のリリースビルド用ワークフロー（`release.yml`）の構築と時間予算化。
- `mimoid` が生成するバイナリや最適化パスの性能ベンチマーク予算の定義（実装が進んだ段階で別 ADR にて定める）。
- `budget-check --report-from` を使った GitHub Issue への自動起票ジョブの追加。

## 不変条件

- I1: `main` への `push` と `pull_request` では、変更ファイルの種類にかかわらず `adr` ジョブが ADR 検査と CI 予算検査を実行する。
- I2: 変更ファイルが 1 件以上あり、そのすべてが文書専用パス（ルートの `README`、`README.*`、`CONTRIBUTING`、`CONTRIBUTING.*`、`LICENSE`、`LICENSE.*`、およびビルドまたはテストの入力として明示されていない `docs/` 配下）であるとき、`rust` ジョブは実行されない。
- I3: `Cargo.toml` が存在し、変更に文書専用パス以外のファイルまたはビルドとテストの入力が含まれる場合、あるいは差分範囲を確定できない場合、`adr` の成功後に `rust` ジョブが実行される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 変更なし（空入力） | `rust` を実行する（安全側） | I1, I3 |
| `docs/research/a.md` だけの変更 | `adr` のみ実行し `rust` を省略する | I1, I2 |
| `docs/budgets.md` だけの変更 | `adr`（予算検査含む）のみ実行し `rust` を省略する | I1, I2 |
| `docs/custom/note.md` だけの変更 | `adr` のみ実行し `rust` を省略する | I1, I2 |
| `README.md` と `README.ja.md` だけの変更 | `adr` のみ実行し `rust` を省略する | I1, I2 |
| `docs/a.md` から `src/a.rs` へのリネーム | `adr` と `rust` を実行する | I1, I3 |
| `.github/workflows/ci.yml` の変更 | `adr` と `rust` を実行する | I1, I3 |

## 受けいれ条件

- A1: `docs/` 配下のファイルだけを変更したプルリクエストおよび `main` へのプッシュで、`adr` ジョブが成功し、`rust` ジョブがスキップされる。
- A2: `adr` ジョブおよび `rust` ジョブの各実行系統について、最初のステップから予算検査までの累積経過秒数が 300 秒以下なら `bin/check-ci-budget` は終了コード 0 で成功し、300 秒を超える（301 秒以上）か計測値が欠落または不正な場合は非ゼロで失敗する。また両ジョブに `timeout-minutes: 5` が設定されている。
- A3: `docs/budgets.md` が `bin/budget-check` の表形式で記載され、`README.md` と `README.ja.md` がこの CI の振る舞いと 300 秒予算を説明している。

## テスト設計

- I2、I3: 自動テストスクリプト `scripts/test-ci-docs-only.sh` を作成し、上の不変条件の境界入力表にある全 7 パターン（空入力、`docs/research/`、`docs/budgets.md`、`docs/` 内の新規サブディレクトリ、`README.*`、リネーム、`ci.yml` 変更）に対する判定出力を検証する。実装前に失敗を確かめてから `scripts/ci-docs-only.sh` を実装する。
- A2: 自動テストスクリプト `scripts/test-ci-budget.sh` を作成し、累積秒数が `300` の境界で成功すること、`301` で失敗すること、`MIMOID_CI_STARTED_AT` 未設定や負の時間逆転で失敗することを検証する。また、`adr` ジョブ内で毎回テストスクリプトを実行して回帰を防ぐ。
- A1、A3: ワークフロー更新後に GitHub Actions 上で実行ログを確認し、コード変更時の `adr` と `rust` の両方の計測出力、および `docs/` 変更時の `rust` スキップを目視で確認する。

## トレードオフ

- `docs/` 配下を既定で文書専用とみなすため、将来 `include_str!` などで Rust のテストが `docs/` 内のファイルを読むようになった場合は、そのパスを `scripts/ci-docs-only.sh` のビルド入力除外リストへ明示的に追加する必要がある。
- `rust` ジョブを `ubuntu-latest` と `macos-15` の並列マトリクスとしているため、課金総時間ではなく「開発者が待つクリティカルパス（`adr` と各 OS ジョブの合算）が 300 秒以内」を予算対象とする。もし並列実行による課金合計の上限が必要になった場合は、後続の ADR でジョブ統合または別予算を追加する。

## 参考文献

- `tett23/ktav` [docs/adr/0013-separate-adr-and-rust-ci.md](https://github.com/tett23/ktav/blob/main/docs/adr/0013-separate-adr-and-rust-ci.md)
- `tett23/sofel` `scripts/ci-docs-only.sh`、`ci/documentation-only.rules`
- `tett23/golem` `scripts/ci/needs-build.sh`
- `tett23/dotfiles` `bin/budget-check`（コミット `de920769ddbc414c2c3ac4abf00e0370ab1d1356`）
