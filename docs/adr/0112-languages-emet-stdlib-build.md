# ADR 0112: languages/emet 独立クレートによる Emet 標準ライブラリ取得・ビルド統合

Status: accepted-pending

## 文脈

`mimoid` は 6 つの言語フロントエンド（Haskell・Scala 3・OCaml・F#・Koka・Idris 2）を `languages/` 配下の独立クレートとして管理し、外部標準ライブラリの取得と CI ビルドを統一的に運用している（[ADR 0023](0023-peghs-libpeghs-language-frontends.md)、[ADR 0025](0025-per-language-independent-ci-filtering.md)、[ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md)）。一方、Emet の標準ライブラリ単体コンパイルについては [ADR 0109](0109-emet-stdlib-builtins-and-closure-resolution.md) で `--stdlib` 境界とクロージャ解決を定めたものの、`mimoid` リポジトリ内に Emet 用の独立クレート・標準ライブラリ取得手順・CI ビルド経路が存在しない。

このままでは、Emet 標準ライブラリ（`stdlib/**/*.emet`）のビルド検証を他言語と同じ `scripts/build-languages.sh` や GitHub Actions の `languages` マトリクスで自動実行できない。したがって、`languages/emet/` に外部クレート依存を持たない独立クレート `mimoid-emet` を新設し、取得スクリプト・ビルドスクリプト・CI ワークフローへ Emet を統合する。

## 調査した事項

既存の取得・ビルド・CI 構成を調査し、次の一次事実を確認した。

第一に、`scripts/fetch-lang-libs.sh:5-10` は `KOKA_REPO`/`KOKA_REV` と `OCAML_REPO`/`OCAML_REV` のみを定義し、`scripts/fetch-lang-libs.sh:258-273` は既定ターゲットを `koka ocaml` として他の言語を no-op または未知ターゲットエラーにしている。取得処理自体は `scripts/fetch-lang-libs.sh:14-35` の `fetch_commit_tree` が `ghq` ローカルクローンまたは `git fetch --depth 1` と `git archive` を用いて指定パスのみを展開し、`.fetched-rev` と `LICENSE` で冪等性を保証する構造である。

第二に、`scripts/build-languages.sh:11` は `langs="haskell scala3 ocaml fsharp koka idris2"` の 6 言語のみを対象とし、各 `languages/$lang/Cargo.toml` に対して `fetch-lang-libs.sh` の実行と `cargo build --locked --release` を行い、最後に `mimoid-$bin_name` バイナリの存在を検査している（`scripts/build-languages.sh:16-33`）。

第三に、`scripts/ci/needs-build.sh:30-46, 62-85, 103` は `common` と上記 6 言語のみを認識し、`emet` 用のフラグや `languages/emet/?*)` 分岐を持たない。さらに `.github/workflows/ci.yml:60` のフォールバック配列にも 6 言語しか含まれず、`.github/workflows/ci.yml:190-211` の stdlib キャッシュは `koka` と `ocaml` のみを扱う。また `.github/workflows/ci.yml:229, 237, 243, 246` の公式テスト関連 4 ステップは `matrix.lang != 'common'` のみでガードされているため、`official-tests.tsv` や `scripts/fetch-lang-tests.sh` 上の `EMET_REV` を持たない `emet` をそのまま追加すると `grep` と公式テスト取得が失敗する。

第四に、`.gitignore:5-10` は `languages/koka/lib/` と `languages/ocaml/lib/` の取得物を除外しているが、`languages/emet/lib/` の除外設定は未定義である。

第五に、`tett23/emet` のリビジョン `8df6521ce41642405f58c0b283e2ea4774ae4651` には `stdlib/` 配下に 86 個の `.emet` ファイルが存在し、ルートの `Cargo.toml`、`Cargo.lock`、`build.rs`、`src/`、`grammar/`、`LICENSE` が揃っている。同リビジョン時点では `emet` の `src/main.rs` に `--stdlib` フラグがまだ実装されておらず、`Cargo.toml` は `mimoid` への git リビジョン依存のみを持つ。

## 実装すること

6 言語に加えて Emet の標準ライブラリを `languages/emet/` 内で再現可能に取得・ビルド・CI 検証するため、次の 4 点を実装する。

1. **`scripts/fetch-lang-libs.sh` への `emet` ターゲット追加と `.gitignore` 更新**:
   `EMET_REPO="tett23/emet"` および `EMET_REV="8df6521ce41642405f58c0b283e2ea4774ae4651"` を定義し、`fetch_emet` 関数を追加する。`fetch_commit_tree` を用いて `stdlib/`・`src/`・`grammar/`・`Cargo.toml`・`Cargo.lock`・`build.rs`・`LICENSE` を `languages/emet/lib/` へ展開し、`languages/emet/lib/.fetched-rev` に `$EMET_REV` を書き込む。既定の `targets` を `"koka ocaml emet"` に変更し、`.gitignore` に `languages/emet/lib/` 配下の取得対象および `languages/emet/lib/target/` を追加してコミット対象から除外する。

2. **`languages/emet/` 独立クレート `mimoid-emet` の新設**:
   `languages/emet/Cargo.toml` に `[workspace]` を設定してルートワークスペースから分離し、依存関係を `mimoid = { path = "../.." }` と `mimoid-lang-common = { path = "../common" }` のみに限定する（外部クレート依存ゼロ）。`languages/emet/Cargo.lock` を配置して `--locked` ビルドに対応する。`mimoid-emet` は `EMET_BIN` 環境変数が指定されていればそのバイナリを、未指定であれば `languages/emet/lib/Cargo.toml` からビルドした `emet` バイナリを用いて、`languages/emet/lib/stdlib/**/*.emet` を辞書順で走査し、`--stdlib` 付きでコンパイル・ビルドする。

3. **`scripts/build-languages.sh` および `scripts/ci/needs-build.sh` の拡張**:
   `scripts/build-languages.sh` の `langs` 変数に `emet` を追加し、`mimoid-emet` の `--locked --release` ビルドとバイナリ出力検査の対象に含める。`scripts/ci/needs-build.sh` には `need_emet` フラグ、`languages/emet/?*)` の判定分岐、`mark_all_languages` および `--languages` 出力列挙への `emet` 追加を行い、あわせて `scripts/ci/test.sh` の期待値を更新する。

4. **`.github/workflows/ci.yml` への Emet キャッシュとガード統合**:
   `changes` ジョブのフォールバック配列に `"emet"` を加える。`languages` ジョブに `cache-emet-lib` ステップ（キーは `${{ runner.os }}-emet-lib-8df6521`、対象パスは `languages/emet/lib/` 配下の取得ファイル群）を追加し、`Fetch language stdlib` の実行条件に `matrix.lang == 'emet'` を含める。さらに `official-tests-rev`、`cache-official-tests`、`Fetch official test suite`、`Run official smoke tests` の 4 ステップの条件を `matrix.lang != 'common' && matrix.lang != 'emet'` に変更する。

## 実装しないこと

- `tett23/emet` 本体（`8df6521ce41642405f58c0b283e2ea4774ae4651`）に対する `--stdlib` 実装や `List.emet`・`Read.emet` の型検査修正（これらは [ADR 0109](0109-emet-stdlib-builtins-and-closure-resolution.md) および `tett23/emet` 側の変更範囲とする）。
- `languages/emet/official-tests.tsv` の作成および `scripts/fetch-lang-tests.sh`・`scripts/run-official-tests.sh` への Emet 公式テストスイート統合。
- `languages/emet/lib/` 内の取得済みファイル群の Git リポジトリへのコミット。

## 型とデータ構造

`languages/emet/src/lib.rs` に、標準ライブラリビルドの入力設定・コンパイラ解決先・実行結果を表現する型を定義する。外部クレートは一切使用せず、`std` と `mimoid`・`mimoid_lang_common` のみで構成する。

```rust
use std::path::PathBuf;

/// `emet` コンパイラバイナリの解決元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmetCompilerSource {
    /// 環境変数 `EMET_BIN` で明示指定された実行ファイル。
    ExplicitBin(PathBuf),
    /// `languages/emet/lib/Cargo.toml` からビルドして得る実行ファイル。
    FetchedManifest(PathBuf),
}

/// Emet 標準ライブラリビルドの設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetStdlibConfig {
    /// 取得済みライブラリディレクトリ（既定: `languages/emet/lib`）。
    pub lib_dir: PathBuf,
    /// `emet` コンパイラの解決元。
    pub compiler: EmetCompilerSource,
    /// `--stdlib` フラグを付与するか（既定: `true`）。
    pub use_stdlib_flag: bool,
    /// 出力形式（例: `"json"` または `"mcor"`）。
    pub format: String,
    /// 中間生成物を書き出す出力ディレクトリ。
    pub out_dir: PathBuf,
}

/// 単一 `.emet` ファイルのコンパイル結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetFileResult {
    /// 対象ファイルパス（`stdlib/` 相対または絶対パス）。
    pub source_path: PathBuf,
    /// 終了コードが 0 で出力ファイルが生成されたか。
    pub succeeded: bool,
    /// 失敗時の標準エラー出力要約。
    pub diagnostic: Option<String>,
}

/// 標準ライブラリ全体のビルド集計結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetBuildReport {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub results: Vec<EmetFileResult>,
}
```

`EmetStdlibConfig` の構築時には、`EMET_BIN` が空でない場合は `EmetCompilerSource::ExplicitBin` を優先し、未設定または空の場合は `lib_dir.join("Cargo.toml")` を指す `EmetCompilerSource::FetchedManifest` を選択する。

## 不変条件

- `I1`: `scripts/fetch-lang-libs.sh emet` を実行すると、`languages/emet/lib/` に `stdlib/`・`src/`・`grammar/`・`Cargo.toml`・`Cargo.lock`・`build.rs`・`LICENSE` および `EMET_REV` を記録した `.fetched-rev` が配置され、再実行時は同一リビジョンであれば再取得をスキップする。
- `I2`: `languages/emet/Cargo.toml` は `[workspace]` を持ち、依存クレートは `mimoid` と `mimoid-lang-common` のみであって外部クレート依存を含まない。
- `I3`: `EMET_BIN` が設定されている場合、`mimoid-emet` は `FetchedManifest` ではなく `ExplicitBin` のパスを優先して `--stdlib` 付きで `stdlib/**/*.emet` をコンパイルする。
- `I4`: `stdlib/` 配下の `.emet` ファイル走査結果が 0 件の場合、標準ライブラリビルドは空成功を装わずエラーを返す。
- `I5`: `scripts/ci/needs-build.sh` は `languages/emet/` 配下のコード変更で `build=false` かつ `--languages` に `"emet"` のみを含み、`languages/emet/README.md` 等の文書変更では `[]` を返す。
- `I6`: `.github/workflows/ci.yml` の `languages` ジョブは `matrix.lang == 'emet'` のとき `cache-emet-lib` を用いて取得し、`official-tests` 系 4 ステップを実行しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `scripts/fetch-lang-libs.sh emet` を空の `lib/` に対して実行し続けて再実行する | 初回で全必須ファイルと `.fetched-rev` が揃い、2 回目は再取得せず終了コード 0 で戻る | `I1` |
| `languages/emet/Cargo.toml` の `[dependencies]` を検査する | `mimoid` と `mimoid-lang-common` 以外の外部クレートが存在しない | `I2` |
| `EMET_BIN=/path/to/mock-emet` を指定し `.emet` ファイル 1 件を含む `stdlib/` をビルドする | `/path/to/mock-emet` が `--stdlib` 引数付きで 1 回呼び出される | `I3` |
| `.emet` ファイルが 0 件の空 `stdlib/` に対してビルドを実行する | 非ゼロ終了または `Err` を返し、0 件成功として通過させない | `I4` |
| `needs-build.sh --languages` に `languages/emet/src/lib.rs` のみを渡す | `need_root=false` かつ `["emet"]` を返す | `I5` |
| `needs-build.sh --languages` に `languages/emet/README.md` のみを渡す | `need_root=false` かつ `[]` を返す | `I5` |
| CI マトリクスで `matrix.lang == 'emet'` のステップ条件を評価する | `cache-emet-lib` が有効になり、`official-tests-rev` 等 4 ステップがスキップされる | `I6` |

## 受けいれ条件

- `A1`: `sh scripts/fetch-lang-libs.sh emet` により `tett23/emet` (`8df6521ce41642405f58c0b283e2ea4774ae4651`) の必要ファイル一式が `languages/emet/lib/` に取得され、`git status` で未追跡ファイルとして現れないこと。
- `A2`: `sh scripts/build-languages.sh emet` がエラーなく完了し、`languages/emet/target/release/mimoid-emet` が生成されること。
- `A3`: `--stdlib` 対応済みの `EMET_BIN`（または取得ソースからビルドした `emet`）を用いて `mimoid-emet` が `languages/emet/lib/stdlib/**/*.emet` をコンパイルし、`EmetBuildReport` を出力できること。
- `A4`: `sh scripts/ci/test.sh` および `cargo test --manifest-path languages/emet/Cargo.toml --locked` がすべて通過し、GitHub Actions の `changes`・`languages` マトリクスで `emet` が独立してビルド・テストされること。

## テスト設計

単体テストおよびシェルスクリプト結合テストを次の名前で追加する。

- `languages/emet/src/lib.rs`（Rust 単体テスト）:
  - `adr0112_i2_no_external_crate_dependencies`: `include_str!("../Cargo.toml")` 等を検査し、依存先が `mimoid` と `mimoid-lang-common` のみであることを検証する。
  - `adr0112_i3_emet_bin_env_overrides_fetched_manifest`: `EMET_BIN` 指定時に `ExplicitBin` が選ばれ、モック実行ファイルへ `--stdlib` 引数が渡ることを検証する。
  - `adr0112_i4_empty_stdlib_dir_returns_error`: `.emet` ファイルが 0 件のディレクトリに対してビルドを実行したときエラーとなることを検証する。
- `scripts/ci/test.sh`（CI フィルタ結合テスト）:
  - `ADR 0112 I5: languages/emet code selects only emet` と `ADR 0112 I5: languages/emet docs returns empty languages` を追加し、`needs-build.sh` の分類結果を検証する。
- 手動およびスクリプト検証（`A1`, `A2`, `A3`, `I1`, `I6`）:
  - `sh scripts/fetch-lang-libs.sh emet` の初回・再実行と `git status --short` による `.gitignore` 除外確認。
  - `sh scripts/build-languages.sh emet` による `mimoid-emet` リリースビルド確認。
  - GitHub Actions ワークフロー構文および `matrix.lang == 'emet'` 条件分岐の目視・dry-run 確認。

## トレードオフ

`mimoid-emet` から `languages/emet/lib/Cargo.toml` を直接 Rust のライブラリ依存として取り込む案も考えられるが、同 `Cargo.toml` は別リビジョンの `mimoid` を git 依存として参照しているため、ビルドグラフの二重化とオフライン `--locked` ビルドの破綻を招く。本 ADR では `mimoid-emet` の依存を `mimoid` と `mimoid-lang-common` のみに限定し、`emet` 本体は `EMET_BIN` または取得ソースのサブプロセスビルドとして扱うことで、独立クレートの外部依存ゼロ規約と CI 再現性を両立させる。

## 参考文献

- [ADR 0023: peghs/libpeghs と独立言語フロントエンドクレート構成](0023-peghs-libpeghs-language-frontends.md)
- [ADR 0025: 言語ごとの独立 CI フィルタリング](0025-per-language-independent-ci-filtering.md)
- [ADR 0087: 外部言語標準ライブラリの取得と CI キャッシュ](0087-fetch-language-stdlibs-and-cache-in-ci.md)
- [ADR 0109: Emet 標準ライブラリ単体コンパイル時の組込再宣言境界と外部関数クロージャ解決](0109-emet-stdlib-builtins-and-closure-resolution.md)
- `tett23/emet` リビジョン `8df6521ce41642405f58c0b283e2ea4774ae4651`
