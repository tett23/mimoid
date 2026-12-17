# ADR 0097: 6 言語公式テストスイートの取得、分類、および継続的実行境界

Status: accepted

## 文脈

[ロードマップ](../roadmap.md) の「6 言語実コンパイラ統合とフル公式テスト網羅」が示すとおり、Haskell、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2 に対するバックエンド機構、マルチモジュール結合、独立プロジェクト化、および言語別差分 CI は [ADR 0019](0019-general-letrec-and-updatable-thunks.md) から [ADR 0025](0025-per-language-independent-ci-filtering.md) までで完了している。
しかし、[6 言語 E2E 通過率報告](../research/six-language-e2e-pass-rates.md) で検証した対象は各言語 2 本の代表スイート（計 12 本）にとどまり、各言語処理系が持つ数千から数万件の公式テストスイートを無改変で走査する仕組みは未整備である。

外部リポジトリの公式テストスイートをそのまま本リポジトリへコミットすると、リポジトリサイズの肥大化やライセンス境界の混在を招く。
さらに、数千件以上の公式テストを PR ごとの CI で毎回全数実行すると、[予算一覧](../budgets.md) に定めた 300 秒の CI 時間予算を確実に超過する。

そのため、外部テストスイートの非コミット取得と CI キャッシュ、リポジトリ内の軽量な分類マニフェスト管理、および PR 差分 CI と全数実行バッチの 2 層分離を定める必要がある。
本 ADR は、6 言語それぞれの公式テストスイートを取得して実行する境界と、差分 CI および 300 秒予算との両立方式を設計する。

## 調査した事項

現行リポジトリのコード、スクリプト、ワークフロー、および調査文書を確認し、次の一次事実を確かめた。

1. **ロードマップと先行検証の境界**：[docs/roadmap.md](../roadmap.md)（30 行）は、6 言語基盤の完了後の課題として各言語処理系の公式テスト全数実行と継続的組み込みを挙げている。[docs/research/six-language-e2e-pass-rates.md](../research/six-language-e2e-pass-rates.md)（5 行、9 行、15 から 23 行、63 行）は代表 12 本の 100% 一致を報告する一方、公式テストスイート全数の無改変自動実行は未実施であると明記している。また、[docs/research/official-testsuite-compilation-trial.md](../research/official-testsuite-compilation-trial.md)（7 から 9 行、38 から 45 行）は GHC 25 本と Scala 3 25 本の試行で外部シムなし（Tier A）とシム込み（Tier B）を分けて評価し、Tier A では GHC が 1/25、Scala 3 が 10/25 にとどまったことを記録している。
2. **外部標準ライブラリの取得と非コミット管理（[ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md)）**：[scripts/fetch-lang-libs.sh](../../scripts/fetch-lang-libs.sh)（5 から 9 行、14 から 35 行、37 から 70 行、214 から 273 行）は Koka（コミット `6ae33558b7e2d92d7f2799b02a5c0f6daa84f616`）と OCaml（コミット `c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d`）の標準ライブラリだけを `ghq` 優先または `--depth 1` の `git fetch` 経由の `git archive` で取得し、`.fetched-rev` で冪等性を保っている。[.gitignore](../../.gitignore)（5 から 10 行）はこれら取得物を追跡から除外している。
3. **言語別クレートのビルドと CLI 基盤**：[scripts/build-languages.sh](../../scripts/build-languages.sh)（8 から 26 行）は `scripts/fetch-libpeghs.sh` と言語別の `scripts/fetch-lang-libs.sh` を呼んだ後に各クレートをビルドする。[languages/haskell/src/main.rs](../../languages/haskell/src/main.rs)（37 行）は `run_program_compiler_cli` を用い、他 5 言語（`scala3`、`ocaml`、`fsharp`、`koka`、`idris2`）の `src/main.rs`（各 1 から 6 行）は [languages/common/src/cli.rs](../../languages/common/src/cli.rs)（345 から 388 行）の `run_module_compiler_cli` と環境変数 `MIMOID_PARSE_THREADS` による並列構文解析を共有している。各言語の統合テスト `languages/*/tests/e2e.rs`（合計 7,860 行）は現在クレート内の埋め込みサンプルを中心に検証している。
4. **差分 CI と 300 秒予算の現状**：[.github/workflows/ci.yml](../../.github/workflows/ci.yml)（144 から 235 行）は `changes` ジョブが出力する `languages` 配列に応じて `ubuntu-latest` と `macos-15` で言語別マトリクスを実行し、`actions/cache@v4` で Koka と OCaml の標準ライブラリをキャッシュし、末尾で `bin/check-ci-budget` により [docs/budgets.md](../budgets.md)（5 行）の 300 秒以内を検査している。[scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh)（57 から 94 行）は `languages/<lang>/?*` 変更時に該当言語のみを選択し、`scripts/fetch-libpeghs.sh` と `scripts/build-languages.sh` の変更時に全言語を選択する設計である。

## 実装すること

### 1. 公式テストスイートの外部取得と非コミット管理

[ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md) と同じ方針に基づき、6 言語の公式テストスイートをリポジトリへコミットせず、新設する `scripts/fetch-lang-tests.sh` によってピン留めされた上流コミットから部分木取得する。
取得先は各言語ディレクトリ配下の `languages/<lang>/.official-tests/` とし、`.gitignore` へ `languages/*/.official-tests/` を追加して追跡対象から除外する。

取得機構は `scripts/fetch-lang-libs.sh` の `fetch_commit_tree` と同等に、ローカル `ghq` リポジトリに該当コミットがあればネットワークなしで `git archive` 展開し、なければ `--depth 1` で対象リポジトリを取得する。
展開ディレクトリ直下にはコミットハッシュを記録した `.fetched-rev` を配置し、同一リビジョンかつ主要エントリが存在する場合は再取得を行わない冪等設計とする。

各言語の上流リポジトリと取得対象ディレクトリは次の境界とする。

| 言語 | 上流リポジトリ | 取得対象テストディレクトリ | 配置先 |
| --- | --- | --- | --- |
| Haskell | `ghc/ghc` | `testsuite/tests/` | `languages/haskell/.official-tests/` |
| Scala 3 | `scala/scala3` | `tests/run/` および `tests/pos/` | `languages/scala3/.official-tests/` |
| OCaml 5 | `ocaml/ocaml` | `testsuite/tests/` | `languages/ocaml/.official-tests/` |
| F# 8 | `dotnet/fsharp` | `tests/FSharp.Compiler.ComponentTests/` | `languages/fsharp/.official-tests/` |
| Koka 3 | `koka-lang/koka` | `test/` | `languages/koka/.official-tests/` |
| Idris 2 | `idris-lang/Idris2` | `tests/` | `languages/idris2/.official-tests/` |

### 2. 分類マニフェストによる無改変テスト管理

外部取得した公式テストのソースファイルは一切改変せず、各言語のリポジトリ管理領域に軽量なタブ区切りマニフェスト `languages/<lang>/official-tests.tsv` を配置する。
このマニフェストには、テストの相対パス、状態分類、言語処理系比較または期待出力の参照値、および実行層区分を記録する。

状態分類は `supported`（`mimoid-<lang>` でコンパイルと実行が成功し期待値と一致する）、`xfail`（既知の未実装機能により失敗が想定される）、および `unsupported:<reason>`（外部 FFI、JVM や .NET BCL 依存、専用テストハーネス構文など現行境界外である）の 3 種に統一する。
マニフェストに登録されていない新規または未分類のテストファイルが `.official-tests/` 内に検出された場合、実行ハーネスは黙って無視せず未分類エラーとして報告し、全数母数に対する透明性を保つ。

### 3. PR 差分 CI と全数バッチの 2 層実行境界

数千から数万件に及ぶ公式テスト全数を PR ごとに実行すると 300 秒予算を超過するため、実行ハーネス `scripts/run-official-tests.sh` は `smoke` モードと `full` モードの 2 層に分ける。
`smoke` モードは、マニフェストで `tier=smoke` と印付けた各言語の確定サブセット（標準ライブラリ境界、高階関数、パターン照合、エフェクトまたは例外を網羅する代表ケース群）のみを `mimoid-<lang>` でコンパイルして期待出力と比較する。

`.github/workflows/ci.yml` の `languages` ジョブは、`actions/cache@v4` で `languages/<lang>/.official-tests/` を `${{ runner.os }}-<lang>-official-tests-<rev>` キーでキャッシュし、キャッシュミス時のみ `sh scripts/fetch-lang-tests.sh "${{ matrix.lang }}"` を実行した上で `smoke` モードを実行する。
一方、`full` モードは `MIMOID_PARSE_THREADS` による並列構文解析（[ADR 0088](0088-fsharp-library-replacement-and-parallel-parse.md)）と 1 ケースあたりのタイムアウト上限を有効にして対象言語の `supported`、`xfail`、および `unsupported` の全数を走査し、通過率と非対応分類の内訳を集計する。

`full` モードは 300 秒予算の PR ゲートである `ci.yml` には組み込まず、ローカル計測および定期実行や手動トリガー用の別ワークフロー（`.github/workflows/official-tests.yml`）から実行し、結果は `docs/benchmarks/` または `docs/research/` へ記録する。

### 4. 差分 CI フィルタリングとの整合

[scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh) を更新し、`languages/<lang>/official-tests.tsv` の変更は `languages/<lang>/?*` として既存の言語別選択ルールへ自然に一致させる。
同時に、`scripts/fetch-lang-tests.sh` および `scripts/run-official-tests.sh` の変更時は `scripts/fetch-libpeghs.sh` や `scripts/build-languages.sh` と同様に全 6 言語と `common` を選択し、ルート `build` は不要（`false`）とする。

ドキュメントのみの変更（`docs/?*`、ルートおよび言語配下の `README*` と `*.md`）では従来どおり `languages` ジョブを起動しない。
また、`scripts/ci/docs-refs.sh` の検査規則に反しないよう、実行スクリプト内から `docs/` 配下への暗黙参照を作らない。

## 実装しないこと

- 6 言語の公式テストスイート本体（数千から数万ファイル）を本リポジトリの Git 履歴へコミットすること。
- PR ごとの `.github/workflows/ci.yml` 内に外部公式コンパイラ（GHC、Scala 3、OCaml 5、.NET SDK、Koka、Idris 2）のインストールおよび全数実行を組み込むこと。
- PR ごとの CI における 300 秒時間予算（[docs/budgets.md](../budgets.md)）の緩和または引き上げ。
- `unsupported:<reason>` に分類された外部 FFI や JVM、.NET BCL 依存テストを通過させるための汎用外部ランタイム実装（各言語の最小境界は個別の言語別 ADR で扱う）。

## 型とデータ構造

`languages/<lang>/official-tests.tsv` の各行はヘッダ行を除き次の 5 列のタブ区切り形式とする。

| 列名 | 型または値域 | 意味 |
| --- | --- | --- |
| `path` | `.official-tests/` からの相対パス文字列 | テスト対象ファイルまたはディレクトリエントリ |
| `status` | `supported` / `xfail` / `unsupported:<reason>` | 分類状態と非対応理由タグ |
| `tier` | `smoke` / `full` | PR 差分 CI 対象（`smoke`）か全数バッチ対象（`full`）か |
| `expect_mode` | `stdout` / `exit_zero` / `compile_only` / `skip` | 検証方法の種別 |
| `expect_value` | 期待標準出力（エスケープ済み文字列）または `-` | `expect_mode` が `stdout` のときの期待出力 |

全数走査時に `scripts/run-official-tests.sh` が標準出力および要約ファイルへ出力する集計構造は、言語名、総数、分類別件数（`supported_pass`、`supported_fail`、`xfail_expected`、`xfail_unexpected_pass`、`unsupported`、`unclassified`）、および総経過時間を含むキー値形式とする。

## CLI の呼び出しとヘルプ

新設する 2 つの POSIX シェルスクリプトの呼び出し構文と `--help` 表示は次のとおりとする。

```sh
# 取得スクリプトの呼び出し例
sh scripts/fetch-lang-tests.sh --help
sh scripts/fetch-lang-tests.sh haskell koka

# 実行ハーネスの呼び出し例
sh scripts/run-official-tests.sh --help
sh scripts/run-official-tests.sh --mode smoke --lang haskell
MIMOID_PARSE_THREADS=4 sh scripts/run-official-tests.sh --mode full --lang scala3 --timeout 10
```

`--help` 呼び出し時の表示文面は次のとおりとする。

```text
Usage: fetch-lang-tests.sh [--help] [lang...]
Fetch pinned upstream official test suites into languages/<lang>/.official-tests/.
Targets: haskell scala3 ocaml fsharp koka idris2 (default: all)
```

```text
Usage: run-official-tests.sh [--help] --mode <smoke|full> --lang <lang> [--timeout <sec>]
Run pinned official tests against mimoid-<lang> using languages/<lang>/official-tests.tsv.
```

## 不変条件

- I1: `scripts/fetch-lang-tests.sh` が取得する公式テストスイートおよび `.fetched-rev` はすべて `.gitignore` により無視され、`git ls-files` に含まれず、同一リビジョンに対する 2 回目の実行は再取得せずに終了する。
- I2: 取得済みディレクトリ `languages/<lang>/.official-tests/` に存在する全対象テストは `languages/<lang>/official-tests.tsv` の `path` と 1 対 1 で対応し、未分類テストが存在する場合は実行ハーネスが非ゼロで失敗する。
- I3: `scripts/run-official-tests.sh` は入力テストファイルを一切書き換えず、`status` が `supported` の全対象が `expect_mode` と `expect_value` に一致して通過したときのみ終了コード `0` を返す。
- I4: `scripts/ci/needs-build.sh --languages` は、`languages/<lang>/official-tests.tsv` のみの変更では該当 `<lang>` だけを返し、`scripts/fetch-lang-tests.sh` または `scripts/run-official-tests.sh` の変更では全 6 言語と `common` の配列を返し、ドキュメントのみの変更では空配列 `[]` を返す。
- I5: `.github/workflows/ci.yml` の `languages` ジョブは `actions/cache@v4` で公式テストをキャッシュした状態で `smoke` モードを実行し、単一言語変更時も複数言語変更時も `bin/check-ci-budget` の 300 秒予算内で完了する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `scripts/fetch-lang-tests.sh <lang>` を 2 回連続実行し `git ls-files languages/<lang>/.official-tests` を確認 | 2 回目は `.fetched-rev` 一致で即終了し、`git ls-files` 出力は空 | I1 |
| `languages/<lang>/.official-tests/` にマニフェスト未登録ファイルを追加して `run-official-tests.sh` を実行 | 未分類エラーを報告し非ゼロ終了する | I2 |
| `status=supported` かつ期待出力不一致のテストを含む状態で `run-official-tests.sh` を実行 | 入力ファイルは不変のまま、失敗件数を報告し非ゼロ終了する | I3 |
| `languages/ocaml/official-tests.tsv` のみを `needs-build.sh --languages` へ入力 | `["ocaml"]` を返し、`needs-build.sh` 本体は `false` を返す | I4 |
| `scripts/fetch-lang-tests.sh` を `needs-build.sh --languages` へ入力 | `["common","haskell","scala3","ocaml","fsharp","koka","idris2"]` を返す | I4 |
| キャッシュヒット状態の CI で `languages` ジョブ（`smoke` モード）を実行 | `bin/check-ci-budget` が `<= 300` 秒で成功する | I5 |

## 受けいれ条件

- A1: `scripts/fetch-lang-tests.sh` が追加され、6 言語すべてについてピン留めコミットからの冪等取得と `.gitignore` 除外（I1）が検証される。
- A2: 6 言語それぞれに `languages/<lang>/official-tests.tsv` と `scripts/run-official-tests.sh` が整備され、I2 と I3 を満たすテストが通過する。
- A3: `scripts/ci/needs-build.sh`、`scripts/ci/test.sh`、および `.github/workflows/ci.yml` が更新され、`scripts/ci/test.sh`、`scripts/ci/docs-refs.sh`、`scripts/test-ci-docs-only.sh`、および `scripts/test-ci-budget.sh` がすべて通過する。
- A4: 全数実行ワークフローまたはローカル `full` モード実行により 6 言語それぞれの初回全数母数と分類集計が計測され、結果が `docs/benchmarks/` または `docs/research/` に記録される。

## テスト設計

1. `scripts/ci/test.sh` に `ADR 0097 I4:` として `languages/<lang>/official-tests.tsv`、`scripts/fetch-lang-tests.sh`、`scripts/run-official-tests.sh`、および文書変更に対する `needs-build.sh` 分類テストを追加する。
2. 結合テストまたはシェルスクリプトテスト `scripts/test-official-tests.sh` に `adr0097_i1_fetch_idempotent_and_gitignored`、`adr0097_i2_unclassified_test_fails`、`adr0097_i3_supported_mismatch_fails_without_modifying_input` を実装し、一時ディレクトリ上のモックリポジトリとモックコンパイラを用いて I1 から I3 を検証する。
3. 各言語クレートでは `smoke` モード実行の通過と既存の `cargo test --locked --all-targets`、および `scripts/test-ci-budget.sh` による 300 秒予算適合（I5）を確かめ、A4 の初回全数計測は実装完了後に実環境で実行して記録する。

## トレードオフ

公式テストを Git に含めずピン留めコミットからオンデマンド取得する方式は、オフラインの完全な初期環境では事前キャッシュまたはローカル `ghq` 複製を必要とする。
しかし、この方式は [ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md) と一貫しており、リポジトリ肥大化と他ライセンス混入を防ぎつつ、CI 上では `actions/cache@v4` によって取得コストをほぼゼロに抑えられる。

また、PR 差分 CI を `smoke` サブセットに限定し `full` 全数走査を別バッチへ分離したことで、PR ごとに未選定テストの回帰を即座には検出できない場合がある。
一方、この分離により [docs/budgets.md](../budgets.md) の 300 秒予算と言語別差分 CI の高速性を確実に維持しながら、全数母数に対する継続的なカバレッジ計測を両立できる。

## 参考文献

- [ロードマップ](../roadmap.md)
- [6 言語 E2E スイート（公式ベンチマークと OSS ワークロード）の通過率報告](../research/six-language-e2e-pass-rates.md)
- [公式コンパイラテストスイートを用いた GHC と Scala 3 のコンパイル検証](../research/official-testsuite-compilation-trial.md)
- [ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤](0022-multi-module-linking-and-six-language-e2e.md)
- [ADR 0024: ネイティブコード生成の未定義関数ガードと 6 言語サンプル拡張の一貫性確保](0024-native-callee-guard-and-six-language-sample-parity.md)
- [ADR 0025: 言語別独立プロジェクトに対応した CI の差分ビルド最適化](0025-per-language-independent-ci-filtering.md)
- [ADR 0087: 外部言語標準ライブラリの取得スクリプト分離と CI キャッシュ](0087-fetch-language-stdlibs-and-cache-in-ci.md)
- [ADR 0088: F# の他言語依存ライブラリの差し替え基準と全言語共通の並列構文解析](0088-fsharp-library-replacement-and-parallel-parse.md)
