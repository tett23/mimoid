# GitHub Actions CI 時間短縮方法の調査（2027-01-02）

## 概要

本調査は、`origin/main`（`016eac10`）における GitHub Actions の通常 CI（`.github/workflows/ci.yml`）の所要時間とキュー待ち時間を実測し、時間短縮の選択肢を比較した性能調査である。
結論として、現在の最大のボトルネックは単一ジョブの計算時間ではなく、`macos-15` ランナーの同時実行上限（Free、Pro、Team プランでは最大 5 並列）に対して大量のジョブを投入する構造と、全 shard で同じビルドを毎回やり直す重複ビルドである。

`PR #361`（Haskell 単一言語変更、run `53207935183`）では、`macos-15` の 29 ジョブ（`languages` 1 件と `haskell-e2e` 28 件）の合計実行時間が 6,747 秒（112.5 分）に達し、最大キュー待ち時間は 21,063 秒（5.85 時間）に及んだ。
一方で `ubuntu-latest` の 33 ジョブ（`languages` 1 件と `haskell-e2e` 32 件）は平均 150 秒、最大 211 秒、`CANCELLED` 0 件で完了しており、`.github/workflows/ci.yml:547` の「Ubuntu ランナーの方が遅い」というコメントは実測と逆である。

未確認事項として、`PR #353`（run `53181025420`）のジョブ一覧は GitHub API の HTTP 502 により取得できなかった。
また、各改善案の適用後の実測値は未実測であり、本文の削減効果は現行ログからの試算として区別して記載する。

## 測定経路

```mermaid
flowchart TD
  Push["PR または main push"] --> Changes["changes ジョブ (ubuntu-latest)"]
  Changes --> Decide["scripts/ci/needs-build.sh による対象判定"]
  Decide --> Rust["rust (ubuntu / macos-15 / windows)"]
  Decide --> Langs["languages (ubuntu / macos-15)"]
  Decide --> HsE2E["haskell-e2e (ubuntu 32 shard / macos-15 28 shard)"]
  Decide --> LangTests["language-tests (ubuntu / macos-15)"]
  HsE2E --> BuildDup["全 60 ジョブが個別に cargo test --no-run を実行"]
  LangTests --> BuildDup2["各ジョブが個別に cargo test をビルド"]
  Rust --> MacQ["macos-15 同時実行上限 (Free/Pro/Team: 5)"]
  Langs --> MacQ
  HsE2E --> MacQ
  LangTests --> MacQ
  MacQ --> Timeout["5 分タイムアウト CANCELLED と数時間のキュー待ち"]
  BuildDup -.-> Fix["提案: 1 回ビルドして artifact 共有"]
  MacQ -.-> Fix2["提案: main push のキャンセルと macos-15 投入数削減"]
```

実線の経路は `origin/main`（`016eac10`）のワークフローと API 実測で観測した構造である。
破線の経路は本調査で提案する未実測の改善対象である。

## 環境と方法

対象リポジトリは `tett23/mimoid`、基準コミットは `016eac10`（`baf12cd6` からの差分に `.github/workflows/`、`scripts/ci/`、`languages/haskell/e2e-shard.sh`、`languages/haskell/e2e-run.sh`、`docs/budgets.md` の変更なし）である。
計測日は 2027-01-02 であり、`gh api repos/tett23/mimoid/actions/runs/<run_id>/jobs?per_page=100&page=<n>` の返却 JSON から各ジョブと各ステップの `created_at`、`started_at`、`completed_at`、`conclusion` を集計した。

ビルド時間とテスト時間の内訳は、`gh api repos/tett23/mimoid/actions/jobs/<job_id>/logs --allow-escape-sequences` のタイムスタンプから `Finished \`test\` profile`（または `Finished \`dev\` profile`）までをビルド時間、それ以降をテスト時間として分離した。
対象 run は PR #355（`53199658225`）、PR #356（`53199725268`）、PR #357（`53200257827`）、PR #358（`53202111734`）、PR #359（`53203260597`）、PR #361（`53207935183`）、PR #362（`53211684882`）、PR #363（`53222666474`）の各 1 実行（n=1）である。

現行の予算は [docs/budgets.md](../budgets.md) に `GitHub Actions CI <= 300` 秒として登録されており、`bin/ci-elapsed-seconds` が各ジョブの `changes` 開始から予算検査までの wall-clock 経過時間を合計する。
この予算はジョブ単体の経過時間を見るため、ジョブ数増加による合計計算時間とキュー待ち時間は対象外である。

## 結果

### 直近 PR 実行のジョブ数、計算時間、キュー待ち時間

| PR（種別） | OS | 完了数 | Cancel 数 | 合計計算時間 (秒) | 平均 (秒) | 最大 (秒) | 平均キュー待ち (秒) | 最大キュー待ち (秒) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PR #363 (`rust` 中心) | `ubuntu-latest` | 1 | 0 | 216 | 216 | 216 | 2 | 2 |
| PR #363 (`rust` 中心) | `windows-latest` | 1 | 0 | 191 | 191 | 191 | 3 | 3 |
| PR #363 (`rust` 中心) | `macos-15` | 1 | 0 | 251 | 251 | 251 | 11,697 | 11,697 |
| PR #355 (`fsharp`) | `ubuntu-latest` | 2 | 0 | 313 | 156 | 186 | 6 | 10 |
| PR #355 (`fsharp`) | `macos-15` | 2 | 0 | 435 | 218 | 257 | 2,542 | 3,346 |
| PR #356 (`koka`) | `ubuntu-latest` | 5 | 0 | 654 | 131 | 154 | 2 | 3 |
| PR #356 (`koka`) | `macos-15` | 5 | 0 | 717 | 143 | 170 | 3,258 | 3,992 |
| PR #357 (`scala3`) | `ubuntu-latest` | 2 | 0 | 402 | 201 | 225 | 2 | 2 |
| PR #357 (`scala3`) | `macos-15` | 2 | 0 | 425 | 212 | 220 | 2,369 | 3,086 |
| PR #358 (`idris2`) | `ubuntu-latest` | 1 | 0 | 225 | 225 | 225 | 19 | 19 |
| PR #358 (`idris2`) | `macos-15` | 1 | 0 | 245 | 245 | 245 | 1,932 | 1,932 |
| PR #359 (`ocaml`) | `ubuntu-latest` | 4 | 0 | 624 | 156 | 166 | 4 | 13 |
| PR #359 (`ocaml`) | `macos-15` | 4 | 0 | 776 | 194 | 232 | 1,752 | 3,069 |
| PR #361 (`haskell`) | `ubuntu-latest` | 33 | 0 | 4,937 | 150 | 211 | 120 | 221 |
| PR #361 (`haskell`) | `macos-15` | 29 | 3 | 6,747 | 233 | 322 | 7,301 | 21,063 |
| PR #362 (`haskell`, 4 件待機中) | `ubuntu-latest` | 33 | 0 | 5,098 | 154 | 238 | 247 | 403 |
| PR #362 (`haskell`, 4 件待機中) | `macos-15` | 25 | 3 | 5,975 | 239 | 320 | 15,038 | 21,983 |

### 代表ジョブのビルド時間とテスト時間の内訳

| ジョブ | 判定 | コンパイル (秒) | テスト以降 (秒) | 根拠 job ID |
| --- | --- | ---: | ---: | --- |
| PR #361 `haskell-e2e (macos-15, 4)` | `cancelled` | 114.2 | 171.1 | `164770642735` |
| PR #361 `languages (macos-15, haskell)` | `cancelled` | 29.9 | 260.7 | `164770641314` |
| PR #359 `language-tests (macos-15, ocaml, 1)` | `success` | 33.1 | 154.2 | `164755160245` |
| PR #355 `language-tests (macos-15, fsharp, 1)` | `success` | 32.5 | 191.3 | `164743807830` |
| PR #356 `language-tests (macos-15, koka, 2)` | `success` | 25.0 | 110.1 | `164744127345` |

### 時間短縮策の比較

| 優先度 | 対策 | 対象箇所 | 期待効果（根拠区分） | 実装負荷 | リスクと制約 |
| --- | --- | --- | --- | --- | --- |
| 高 | `main` push の古い実行を自動キャンセルする | `.github/workflows/ci.yml:11-13` | 連続マージ時の滞留解消（2027-01-02 に旧 `main` 実行 6 件を手動キャンセルしてキューを 11 件から 5 件へ削減） | 極小 | `main` の途中コミットの結果が省略されるため、最新 `main` の検証のみを残す運用への合意が必要 |
| 高 | ビルドを 1 回に集約し、shard 間で成果物を共有する | `.github/workflows/ci.yml:540-632,634-715` | `haskell-e2e` の `macos-15` だけで 27 回 × 114.2 秒 = 約 3,083 秒（51 分）の重複ビルド削減（試算、未実測） | 中 | `cargo nextest archive` または `tar.zst` でのバイナリ配布と `libpeghs` 動的ライブラリ経路の検証が必要 |
| 高 | `macos-15` の shard 数を減らす、または重い試験を Linux へ寄せる | `.github/workflows/ci.yml:347,546-555,640` | 同時実行上限 5 のキュー待ち時間を数時間から数分〜十数分へ圧縮（試算、未実測） | 小〜中 | macOS 固有の ABI とコード生成の検証範囲を落とさない設計（`rust` と代表スモークのみ macOS など）が必要 |
| 高 | `Swatinem/rust-cache` または `sccache` を各言語とワークスペースに導入する | `.github/workflows/ci.yml:111-177,340-715` | 外部依存クレートの再コンパイルを削減（試算、未実測） | 小 | `languages/*/Cargo.toml` が個別の `[workspace]` のため、`workspaces` の明示指定が必要 |
| 中 | `haskell-e2e` の `macos-15` 28 shard 制限と `e2e-shard.sh` の重みを見直す | `.github/workflows/ci.yml:547-553,604`, `languages/haskell/e2e-shard.sh` | shard 4、8、16 の 5 分タイムアウト `CANCELLED` と再実行の往復時間を解消（観察に基づく判断） | 小 | shard 数を増やすだけだと `macos-15` キューが悪化するため、ビルド共有と併せて実施する |
| 中 | `languages` の `official smoke` 前の二重 `cargo build` を省く | `.github/workflows/ci.yml:456-478,501-502` | テスト実行直後の Cargo 再起動分を削減（小規模、未実測） | 極小 | `--lib --bins` で構築済みバイナリを再利用できるか確認が必要 |
| 低 | `actions/cache@v4` 13 箇所を v6 系 SHA pin へ揃える | `.github/workflows/ci.yml:301-676` | Node 20 deprecation 警告の解消と `rust` ジョブとの挙動統一 | 小 | 短縮効果自体は小さい（Cache step は 3〜6 秒） |
| 低 | `docs/budgets.md` に合計計算時間または `macos-15` キュー問題の指標を別枠で設ける | `docs/budgets.md`, `bin/ci-elapsed-seconds` | shard 増加による総コスト肥大化を早期検知する | 小 | `ADR 0001` と `ADR 0005` の 300 秒予算の意味を壊さない別 ADR が必要 |

## 詳細と再現

### 1. 最大の遅延要因は `macos-15` の同時実行上限 5 並列である

GitHub 公式文書によれば、標準 GitHub-hosted ランナーの macOS 同時実行上限は、GitHub Free、Pro、Team のいずれでも最大 5 ジョブ（Enterprise のみ 50 ジョブ）である `[P1]`。
この上限は標準ランナーと larger ランナーで共有される。

そのため、単一 PR で `haskell-e2e` が `macos-15` に 28 ジョブを同時投入すると、5 並列の枠を 6 回（ウェーブ）順番に消化することになる。
実測でも、PR #361 の `macos-15` は平均キュー待ち 7,301 秒（2.0 時間）、最大 21,063 秒（5.85 時間）だったのに対し、`ubuntu-latest` は平均 120 秒、最大 221 秒で完了していた。
PR が複数並行すると、1 PR あたりの待機時間はさらに直線的に悪化する。

### 2. 全 shard の重複ビルドと個別 `[workspace]` が計算時間を膨張させている

`languages/haskell/Cargo.toml` をはじめとする 8 つの `languages/*/Cargo.toml` はすべて独立した `[workspace]` を宣言しており、`mimoid = { path = "../.." }` を自前の `target/` に毎回コンパイルする `[P2]`。
しかも `.github/workflows/ci.yml` は `rust` ジョブの `linker/target`、`~/.cargo/git`、`~/.cargo/registry` を除き、ワークスペース本体や各言語の Rust コンパイル成果物と `~/.cargo/registry` のキャッシュを持っていない `[P3]`。
（`libpeghs` や各言語の stdlib、公式テスト、人気ライブラリのキャッシュは既に存在する。）

その結果、PR #361 では `haskell-e2e` の 60 ジョブが毎回ゼロから `cargo test --no-run` を実行している。
`haskell-e2e (macos-15, 4)` のログ実測では、ビルドに 114.2 秒、テストに 171.1 秒を要した。
`checkout`（4 秒）、`setup-node`（8 秒）、`Set up Rust`（9 秒）、`Cache libpeghs`（3 秒）の固定費 24 秒を加えると、テスト本体に入る前に 138.2 秒（5 分枠の 46%）を消費している。

### 3. `ci.yml:547` の前提が実測と逆転し、`macos-15` の 5 分タイムアウトを誘発している

`.github/workflows/ci.yml:547-553` は「Ubuntu runners are slower here, and there are more of them, so the tests are split finer.」として `ubuntu-latest` を 32 shard、`macos-15` を 28 shard に設定している `[P3]`。
しかし実測（PR #361、PR #362）では、`ubuntu-latest` の平均実行時間が 150〜154 秒（最大 211〜238 秒、`CANCELLED` 0 件）なのに対し、`macos-15` は平均 233〜239 秒（最大 320〜322 秒、`CANCELLED` 各 3 件）で約 1.55 倍遅い。

さらに、`languages/haskell/e2e-shard.sh` は 145 件の重み表（合計 5,156 秒）を持ち、2 レーン並列（`e2e-run.sh`）で実行するが、単一ジョブである `PR #361` の `languages (macos-15, haskell)` でもコンパイル 29.9 秒、テスト以降（`official smoke` と `popular libs` を含む）260.7 秒で 5 分枠を超過した `[P4]`。
ビルド共有を導入すれば 114 秒のビルドが消えるため、既存の 28 shard のままでも、あるいは shard 数を 8〜12 に減らしても、5 分枠に余裕を持って収まる見込みがある（試算、未実測）。

### 4. `main` push の自動キャンセル欠如がキューを二重に詰まらせている

`.github/workflows/ci.yml:11-13` は `cancel-in-progress: ${{ github.event_name == 'pull_request' }}` を設定している `[P3]`。
そのため、`main` へ連続して PR をマージすると、すでに新しいコミットで追い越された古い `main` push の CI 実行がキャンセルされず、`macos-15` の 5 並列枠を占有し続ける。
実際、2027-01-02 の調査時点では、#348 から #359 までの古い `main` 実行 6 件がキューに残っており、手動キャンセルでキューの待機件数を 11 件から 5 件へ減らした。

### 5. `cargo-nextest` の archive 機能と `Swatinem/rust-cache` が最も直接的な解決策である

`cargo-nextest` は `cargo nextest archive --archive-file nextest-archive.tar.zst` でテストバイナリ、動的ライブラリ、1 階層下の `OUT_DIR` を圧縮アーカイブ化し、下流ジョブで `cargo nextest run --archive-file ... --partition count:i/n` として再ビルドなしで並列実行できる `[P5]`。
`Swatinem/rust-cache` は `workspaces` 指定でサブディレクトリごとの `target/` と `~/.cargo/registry` をキャッシュできる `[P6]`。

なお、現行 `ci.yml` の `rust` ジョブ（`windows-latest` を含む）と `languages` ジョブは [root ADR 0005](../adr/0005-golem-style-docs-ci-skip.md)（`docs-only` スキップ）および [root ADR 0113](../adr/0113-zero-skipped-tests-budget.md)（`#[ignore]` 0 件予算）に従っている `[P7]`。
また `languages`、`haskell-e2e`、`language-tests` の `setup-node` は `.github/workflows/ci.yml:361-365` のコメントによれば V8 メモリ上限のために必要であり、削除可否は別途検証が要る（未確認）。

### 6. 再現コマンド

本調査の集計は、次のコマンドで再現できる。

```sh
gh api 'repos/tett23/mimoid/actions/runs/53207935183/jobs?per_page=100&page=1'
gh api 'repos/tett23/mimoid/actions/runs/53211684882/jobs?per_page=100&page=1'
gh api 'repos/tett23/mimoid/actions/runs/53222666474/jobs?per_page=100&page=1'
gh api 'repos/tett23/mimoid/actions/jobs/164770642735/logs' --allow-escape-sequences
git show origin/main:.github/workflows/ci.yml
git show origin/main:scripts/ci/needs-build.sh
```

## 限界

各 PR の標本数は n=1 であり、`macos-15` のキュー待ち時間は GitHub 側の需給や同時実行中の他 PR（#352、#354、#363 など）の影響を大きく受ける。
また、`PR #353`（run `53181025420`、`rust`＋全言語マトリクスの 106 ジョブ）は GitHub API の HTTP 502 が継続したため、集計表から除外した。

`actions/cache` によるビルド短縮時間、`cargo nextest archive` のアップロードおよびダウンロード所要時間、`macos-15` の shard 削減後の実所要時間はすべて未実測である。
`Swatinem/rust-cache` 導入時は、`languages/*/target` のキャッシュサイズが GitHub Actions のリポジトリ上限（既定 10 GB）を圧迫しないかを実測で確かめる必要がある。
また、本リポジトリの `.github/workflows/ci.yml:361` が参照する `root ADR 0228` の実ファイル名が `docs/adr/0228-share-wasm-locals-in-large-functions.md` であり、Node.js LTS 固定の根拠 ADR との対応は未確認である。

## 参考文献

- [P1] GitHub Docs, *GitHub Actions limits*（旧題 *Usage limits, billing, and administration*）, Maximum concurrent jobs for standard GitHub-hosted runners and larger runners（参照日: 2027-01-02、検索経由で確認）。直接 URL は検索リダイレクト応答のため未取得。
- [P2] `tett23/mimoid` コミット `016eac10`, `Cargo.toml`, `languages/*/Cargo.toml`, `docs/budgets.md`, `bin/ci-elapsed-seconds`.
- [P3] `tett23/mimoid` コミット `016eac10`, `.github/workflows/ci.yml:11-13,111-177,279-339,340-539,540-632,634-715`.
- [P4] `tett23/mimoid` コミット `016eac10`, `languages/haskell/e2e-shard.sh`, `languages/haskell/e2e-run.sh`, `scripts/ci/needs-build.sh`.
- [P5] `cargo-nextest` 公式ドキュメント, *Archiving and reusing builds*, https://nexte.st/docs/ci-features/archiving （参照日: 2027-01-02、検索経由で確認）。
- [P6] `Swatinem/rust-cache` GitHub リポジトリ README, https://github.com/Swatinem/rust-cache （参照日: 2027-01-02）。
- [P7] `tett23/mimoid` コミット `016eac10`, `docs/adr/0001-ci-docs-only-and-time-budget.md`, `docs/adr/0005-golem-style-docs-ci-skip.md`, `docs/adr/0113-zero-skipped-tests-budget.md`, `docs/adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md`.
- [P8] GitHub Actions REST API 実測ログ（`tett23/mimoid` runs `53199658225`, `53199725268`, `53200257827`, `53202111734`, `53203260597`, `53207935183`, `53211684882`, `53222666474`、jobs `164770642735`, `164770641314`, `164755160245`, `164743807830`, `164744127345`、取得日: 2027-01-02）。
