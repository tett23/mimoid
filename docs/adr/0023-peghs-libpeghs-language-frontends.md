# ADR 0023: peg-hs v0.1.0-rc10（libpeghs）組み込みによる Emet 外 6 言語フロントエンドの再現可能 Rust ビルド基盤

Status: superseded [{"part":"3. `mimoid-lang-common` の共通 CST・IR 補助・CLI 契約のうち、複数入力ファイルを順に独立して低下する部分と、境界条件の複数ソースファイルの行","by":["docs/adr/0052-module-qualified-symbols-and-import-resolution.md"],"kind":"replace"}]

## 文脈

[ADR 0019](0019-general-letrec-and-updatable-thunks.md)–[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md) の採択実装により、`mimoid` 本体は Emet に加え Haskell・Scala 3・OCaml 5・F# 8・Koka 3・Idris 2 の 6 言語について代表ワークロード E2E 12/12 PASS を実証した（[6 言語 E2E 通過率報告](../research/six-language-e2e-pass-rates.md)）。
しかし、これまでの 6 言語検証はリポジトリ外の作業用 Python スクリプト群および外部の各言語公式コンパイラ（GHC、`scalac`、`ocamlc`、`dotnet`、`koka`、`idris2`）へ依存しており、リポジトリ単体での再現可能なコンパイラビルドを提供できていなかった。

一方、`tett23/peg-hs` の `v0.1.0-rc10`（`tett23/peg-hs` [ADR 0113](0113-zero-skipped-tests-budget.md)）により、GHC や `peg-hs` サブプロセス起動なしで `.hpeg` 文法をロードして具象構文木（CST）を返す C ライブラリ `libpeghs` が公開され、さらに同リポジトリの各適合性ブランチに `Scala3.hpeg`・`OCaml.hpeg`・`FSharp.hpeg`・`Koka.hpeg`・`Idris2.hpeg` が整備された。

本 ADR は、`Cargo.toml` の `[dependencies]` 空制約および `--no-default-features` 互換（[ADR 0011](0011-frontend-core-ir-boundary.md)、[ADR 0016](0016-binary-mcore-ir-and-crate-api.md)）を一切崩さずに、`languages/` 配下へ言語ごとの独立 Rust プロジェクトディレクトリを切り、`libpeghs v0.1.0-rc10` を C ライブラリとして組み込んだパーサおよびコンパイラを言語別に再現可能ビルドできる構造を定める。

## 調査した事項

手元環境（`Darwin arm64`）およびローカルチェックアウト済み `tett23/peg-hs` と GitHub Release `v0.1.0-rc10` を調査し、次の一次事実を確かめた。

1. **`libpeghs v0.1.0-rc10` の公開契約と再現性**：GitHub Release `v0.1.0-rc10`（`tett23/peg-hs`）は `libpeghs-0.1.0-rc10-aarch64-macos.tar.gz`、`libpeghs-0.1.0-rc10-x86_64-linux.tar.gz`、および `SHA256SUMS` を配布している。展開後のアーカイブは `include/peghs.h`、`lib/libpeghs.a`、および `lib/shared/` を含み、`peghs_grammar_load`・`peghs_parse`（`PEGHS_JSON = 0` / `PEGHS_CBOR = 1`）・`peghs_free`・`peghs_grammar_free`・`peghs_version` を提供する。GHC RTS は初回呼び出し時に自動初期化され、複数スレッドからの `peghs_parse` 同時呼び出しに対応する。
2. **各言語 `.hpeg` 文法と `_col` 述語互換性**：`peg-hs` の `conformance-scala3`・`conformance-ocaml`・`origin/conformance-fsharp`・`conformance-koka`・`conformance-idris2` にある `Scala3.hpeg`・`OCaml.hpeg`・`FSharp.hpeg`・`Koka.hpeg`・`Idris2.hpeg` は、いずれも `_col` と整数引数比較のみを用いるため `libpeghs` が Haskell 式述語を無視せずに解釈できる。これら 5 文法を `libpeghs v0.1.0-rc10` で実測したところ、5 言語 18 本の E2E ソースすべてが `peghs_grammar_load` で警告 `[]`（`rc = 0`）、`peghs_parse(..., PEGHS_JSON, ...)` で構文エラーなし（`rc = 0`）で通過した。
3. **CST JSON 形式とゼロ外部クレート JSON 解析**：`peghs_parse(..., PEGHS_JSON, ...)` はトップレベル `{"cst": ..., "ast": ..., "errors": [...]}` を返し、`cst` 各ノードは `type`（`"rule"` / `"token"`）、`kind`、`range`、`children` または `text` を持つ。`mimoid` ルートの [src/lib.rs](../../src/lib.rs) は外部依存ゼロの [src/json.rs](../../src/json.rs)（`mimoid::json::parse_json`）を公開しているため、言語プロジェクト側も `serde` 等の外部 Rust クレートに依存せずに CST を解析できる。
4. **Workspace 境界の分離方法**：[linker/Cargo.toml](../../linker/Cargo.toml)（[ADR 0010](0010-mold-native-link-boundary.md)）と同様にルート [Cargo.toml](../../Cargo.toml) の外へ独立プロジェクトとして配置すれば、`cargo test --workspace` や `--no-default-features` チェック、および CI 時間予算 300 秒へ GHC ランタイムリンク負荷を持ち込まずに済む。

## 実装すること

### 1. ディレクトリ構成と言語別独立 Rust プロジェクト（`languages/`）

- `languages/common/`（クレート `mimoid-lang-common`）：6 言語プロジェクトが共有するライブラリクレート。`mimoid` 本体（`path = "../.."`）と `libpeghs` のみに依存し、外部 Rust クレート依存を持たない。
- 言語ごとの独立 Rust プロジェクトディレクトリ（各々 `[workspace]` を持つ独立クレートとし、それぞれのディレクトリ配下の `target/release/` へコンパイラバイナリを生成する）：
  - `languages/haskell/`（パッケージ `mimoid-hs`、生成バイナリ `mimoid-hs`、内蔵文法 `grammar/Haskell.hpeg`）
  - `languages/scala3/`（パッケージ `mimoid-scala3`、生成バイナリ `mimoid-scala3`、内蔵文法 `grammar/Scala3.hpeg`）
  - `languages/ocaml/`（パッケージ `mimoid-ocaml`、生成バイナリ `mimoid-ocaml`、内蔵文法 `grammar/OCaml.hpeg`）
  - `languages/fsharp/`（パッケージ `mimoid-fsharp`、生成バイナリ `mimoid-fsharp`、内蔵文法 `grammar/FSharp.hpeg`）
  - `languages/koka/`（パッケージ `mimoid-koka`、生成バイナリ `mimoid-koka`、内蔵文法 `grammar/Koka.hpeg`）
  - `languages/idris2/`（パッケージ `mimoid-idris2`、生成バイナリ `mimoid-idris2`、内蔵文法 `grammar/Idris2.hpeg`）

### 2. `libpeghs v0.1.0-rc10` の再現可能取得とリンク境界（`scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`languages/common/build.rs`）

- [scripts/fetch-libpeghs.sh](../../scripts/fetch-libpeghs.sh)：OS・アーキテクチャ（`Darwin arm64` / `Linux x86_64`）に応じた `libpeghs-0.1.0-rc10-*.tar.gz` と `SHA256SUMS` を GitHub Release `v0.1.0-rc10` から取得し、SHA-256 検証を行ってキャッシュ先（既定 `languages/.libpeghs/0.1.0-rc10`、環境変数 `LIBPEGHS_CACHE_DIR` で上書き可能）へ展開する。すでに検証済みヘッダ・ライブラリが存在する場合は再ダウンロードせず終了する。ローカル `peg-hs` チェックアウトからソースビルドする `PEG_HS_SRC` 指定経路も併せてサポートする。
- [languages/common/link.rs](../../languages/common/link.rs)（各クレートの `build.rs` から `include!` で利用）：`LIBPEGHS_DIR`、`languages/.libpeghs/0.1.0-rc10`、`$HOME/.local/share/libpeghs/0.1.0-rc10` の順に探索し、`LIBPEGHS_STATIC=1` 時は `lib/libpeghs.a`＋OS 固有ライブラリ（macOS は `iconv`・`ffi`、Linux は `-no-pie`・`gmp`・`m`・`rt`・`dl`・`pthread`）、既定時は `lib/shared/` の `libpeghs` 動的ライブラリ＋`rpath` をリンクする。未配置時は `sh scripts/fetch-libpeghs.sh` の案内を明示して停止する。
- [scripts/build-languages.sh](../../scripts/build-languages.sh)：`fetch-libpeghs.sh` を呼んだうえで 6 言語すべての独立プロジェクトで `cargo build --release` を実行し、各プロジェクトディレクトリ内にコンパイラバイナリを生成する。

### 3. `mimoid-lang-common` の共通 CST・IR 補助・CLI 契約

- **FFI と CST**：`peghs_grammar_load` / `peghs_parse` / `peghs_free` / `peghs_grammar_free` の安全ラッパー `PeghsGrammar` を提供し、`mimoid::json::parse_json` によって `CstNode` へ変換する。`%trivia` トークンを除外して子ノード列・文字範囲・先頭規則検索を行う共通ユーティリティを備える。
- **Lowering 補助**：`CtorRegistry`、変数生成、演算/ADT/`Handle`/`Perform`/`While`/`TryCatch` ビルダー、`rt_putstr` ホスト効果宣言、`mimoid_entry` ラッパー生成を提供する。
- **CLI 契約**：各言語バイナリ `<langc> <main_src> [<dep_src> ...] -o <out> [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib|mcor>] [--dump-cst] [--dump-mcore] [--dump-mssa] [--stats] [--no-opt]` を提供し、複数入力ファイル時は順に `FrontendCoreModule` へ低下して `mimoid::link_frontend_modules` で静的リンクしてからターゲット出力を行う。また `--emit exe` でホスト標準出力 `rt_putstr` を使う場合は、`EmitKind::StaticLib` の出力へ最小限の組み込み C ホストシムをリンクして単体実行可能ファイル（または指定先 `--emit staticlib`/`mcor`）を生成する。

### 4. `.hpeg` 内蔵と 6 言語 AST → `FrontendCoreModule` ローワー

- `Scala3.hpeg`、`OCaml.hpeg`、`FSharp.hpeg`、`Koka.hpeg`、`Idris2.hpeg` は `peg-hs` conformance ブランチから取り込み、`Haskell.hpeg` は [ADR 0114](0114-ocaml-stdlib-100-percent-compilation.md) 形式（`_col` 述語と `%syntax`）で実装して `languages/haskell/grammar/Haskell.hpeg` へ配置する。各バイナリは `include_str!` で自身の文法を内蔵する。
- 各言語プロジェクトの CST ローワーは、先行 [6 言語 E2E 通過率報告](../research/six-language-e2e-pass-rates.md) で定義した全 12 スイート（モジュール定義、分割ファイル `import`/`--link-mcor` 結合、ADT/Enum/DU/Record、パターンマッチ、相互再帰/高階関数、遅延/State/コンテナ、`Float64`、可変配列/参照/`while`/`for`、同期例外、および代数的エフェクト）を含む対象言語構文を外部公式コンパイラなしに直接 `FrontendCoreModule` へ変換して実行できる水準まで実装する。

## 実装しないこと

- `mimoid` ルートの `Cargo.toml`（本体クレート）へ `libpeghs` や言語固有クレート依存を追加しない（[ADR 0011](0011-frontend-core-ir-boundary.md)、[ADR 0016](0016-binary-mcore-ir-and-crate-api.md) 維持）。
- `mimoid` コアバックエンドの既存公開 API・最適化戦略自体は拡張しない（パーサ・コンビネータ結合で顕在化した [src/mssa.rs](../../src/mssa.rs) の `cse_ssa` における `Dup` 欠落バグの修正を除く）。
- 各言語の公式標準ライブラリ全体（数千ファイルの外部エコシステムパッケージ全体）の全量同梱およびコンパイルは本 ADR の対象外とする。

## 不変条件

| ID | 不変条件 | 確認観点 |
| --- | --- | --- |
| I1 | `mimoid` ルートの [Cargo.toml](../../Cargo.toml) は `[dependencies]` を空のまま保ち、既存の本線ビルド・全テスト・`--no-default-features`・`c-abi` が影響を受けない | ルートで `cargo test --workspace --locked --all-targets` と `--no-default-features` 検査が従来どおり成功すること |
| I2 | `languages/` 配下の各言語 Rust プロジェクトが独立して `libpeghs v0.1.0-rc10` をリンクし、自ディレクトリ内に単体実行可能なコンパイラバイナリを生成できる | 6 言語各ディレクトリで `cargo build --release` が成功し、外部 `.hpeg` ファイルパスや外部公式コンパイラなしで起動できること |
| I3 | `libpeghs` への正しい言語入力は `rc = 0`（構文エラーなし）で CST を生成し、構文不正入力・非 UTF-8 入力は明示的な構文診断エラーを返して非ゼロ終了する | 各言語プロジェクトの `cargo test` で正常パース・構文エラー拒否・不正 UTF-8 拒否が検証されること |
| I4 | 各言語コンパイラがソースコード群から直接生成した `Wasm32` および `ARM64` 実行結果が、先行 E2E 12 スイートの本家出力と一致する（全 6 言語・単一およびマルチモジュールリンク） | 各言語プロジェクトの E2E 統合テスト（Wasm32 実行・ARM64 実行）が全件期待 stdout と 1 バイトの差異なく一致すること |
| I5 | `scripts/fetch-libpeghs.sh` と `scripts/build-languages.sh` が `SHA256SUMS` 検証とキャッシュチェックを行い、再実行しても冪等かつ再現可能に完了する | クリーン状態・キャッシュ済み状態の両方でスクリプトが成功すること |

### 境界条件の整理

| 入力・条件 | 期待される振る舞い | 対応不変条件 |
| --- | --- | --- |
| `LIBPEGHS_DIR` 未設定かつキャッシュ未配置状態でビルド | `fetch-libpeghs.sh` 実行案内付きの明確な `build.rs` エラーで停止し、黙って別の古い `peg-hs` を使わない | I2, I5 |
| 空ソースまたは構文エラーを含む入力ファイル | `peghs_parse` が非 0 を返し、行・列付きエラーを出力して非ゼロ終了する | I3 |
| 複数ソースファイル（ライブラリ＋パーサ＋エントリ）を CLI へ渡す | 各ファイルを独立 `FrontendCoreModule` へ変換後に `link_frontend_modules` で静的リンクして単一出力を生成する | I4 |
| ルートディレクトリから `cargo check --no-default-features` を実行 | `languages/` を巻き込まずゼロ外部依存で通過する | I1 |

## 受けいれ条件

- A1：`scripts/fetch-libpeghs.sh` および `scripts/build-languages.sh` により `languages/{haskell,scala3,ocaml,fsharp,koka,idris2}` それぞれの `target/release/mimoid-*` バイナリがビルド・再現できる。
- A2：6 言語プロジェクトすべての `cargo test` が成功し、構文パース（正常/異常境界）・複数モジュールリンク・Wasm32 実行・ARM64 ネイティブ実行が先行 E2E 期待結果と一致する。
- A3：ルート `mimoid` クレートの `cargo fmt --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、`--no-default-features` チェック、および `adr-guard` と `scripts/ci/docs-refs.sh` がすべて成功する。

## テスト設計

1. `languages/common` 単体テスト：`PeghsGrammar` の読み込み・不正文法エラー・正常 JSON CST 解析・非 UTF-8 拒否を検証する。
2. 言語別 6 クレートの統合テスト（`languages/<lang>/tests/e2e.rs`）：
   - `libpeghs` パース検証（`ScalaOfficial`/`OCamlSuite`/`FsOfficial`/`KokaOfficial`/`IdrisOfficial`/`HsOfficial` 等＋構文エラー入力）。
   - 生成バイナリまたはコンパイラ API を用いた単一／複数モジュールコンパイル → Wasm32 (`node`) と ARM64 ネイティブ実行での期待 stdout 一致検証。
3. リポジトリ全体整合性テスト：`scripts/build-languages.sh` の再現ビルド検証とルート側 `cargo test` / `adr-guard` / `docs-refs.sh` の無回帰検証。

## トレードオフ

- `libpeghs` は GHC ランタイムを内蔵するためネイティブリンク対象（Linux x86_64 / macOS aarch64）向けの実行ファイルサイズが数十 MB 増えるが、コンパイラバイナリ実行時の GHC / `peg-hs` CLI 依存をゼロにし、複数言語文法を単一インターフェースで安全かつ高速に解析できる点を優先した。
- `languages/` を独立プロジェクト群に分離したことで `languages/` 側にはローカルキャッシュ等の構築手順が増えるが、`mimoid` コアバックエンドクレート（ゼロ外部依存・7 ターゲットビルド・300s CI 予算）の純粋性とビルド速度を完全に保護できる。

## 参考文献

- [tett23/peg-hs ADR 0113: C library of the grammar interpreter (`libpeghs`)](https://github.com/tett23/peg-hs/blob/v0.1.0-rc10/docs/adr/0113-c-library-of-the-grammar-interpreter.md)
- [6 言語 E2E スイート（公式ベンチマーク・OSS ワークロード）の通過率報告](../research/six-language-e2e-pass-rates.md)
- [ADR 0010: rui314/mold ライブラリを用いたネイティブリンク境界](0010-mold-native-link-boundary.md)
- [ADR 0016: バイナリ形式 mcore-ir とゼロ依存クレート API 境界](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤](0022-multi-module-linking-and-six-language-e2e.md)
