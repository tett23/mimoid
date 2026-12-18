# ADR 0119: `libpeghs` 静的リンクの任意 feature 化と外部 CBOR CST パーサフック

Status: proposed

## 文脈

[ADR 0118](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md) により `mimoid-hs`（`languages/haskell`）は多相型インターフェース `HaskellInterface` と `FrontendCoreModule` を返す `compile_program_with_options` を備えた。
しかし `mimoid-lang-common` と `mimoid-hs` はビルドスクリプトで無条件に `libpeghs` を探索し、見つからない場合はビルド時点でパニックする。

そのため、組み込みパーサ（`tett23/emet` における `peghs_parse_cbor_cst` 等）を用いる環境や `wasm32-wasip1` のように GHC 製 `libpeghs` をリンクできないターゲットから `mimoid-hs` をライブラリとして利用できない。
本 ADR は `libpeghs` の FFI とリンクフラグ出力を既定有効の `peghs` feature として分離し、`peghs` 無効時でも純粋 Rust の CBOR CST デコーダと外部パーサフック経由で `HaskellCompileOutput` を生成できる API を定める。

## 調査した事項

- [languages/common/Cargo.toml](../../languages/common/Cargo.toml) には `[features]` 定義がなく、[languages/common/build.rs](../../languages/common/build.rs)（4 行目）と [languages/haskell/build.rs](../../languages/haskell/build.rs)（4 行目）がいずれも無条件に `emit_libpeghs_link_flags()` を呼んでいる。
- [languages/common/link.rs](../../languages/common/link.rs)（41–46 行目）の `emit_libpeghs_link_flags()` は `LIBPEGHS_DIR`、ローカルキャッシュ、`HOME/.local/share/libpeghs/5c9e704` のいずれにも `include/peghs.h` が見つからない場合にパニックする。
- [languages/common/src/peghs.rs](../../languages/common/src/peghs.rs)（12–36 行目、72–212 行目）は C FFI シンボル `peghs_grammar_load`、`peghs_grammar_free`、`peghs_parse`、`peghs_free`、`peghs_version` と `PeghsGrammar` を公開しているが、同じファイル内の `Pos`、`Span`、`CstNode`、`CstOutput`、`CstJson`、`read_cst_json` は純粋 Rust だけで構成されている。
- [languages/common/src/cli.rs](../../languages/common/src/cli.rs)（263–275 行目）の `with_compile_stack` は `std::thread::Builder::new().spawn_scoped` を無条件に呼んでおり、スレッド生成を持たない `wasm32-wasip1` 等では実行時に失敗する。
- [languages/haskell/src/lower.rs](../../languages/haskell/src/lower.rs)（41 行目、49 行目、58–89 行目）は `HASKELL_GRAMMAR` を非公開定数とし、`PeghsGrammar::load` に直接依存している。
- [languages/haskell/src/program.rs](../../languages/haskell/src/program.rs)（461–574 行目、666–673 行目、736–760 行目）の `compile_program_with_options` は `with_compile_stack` の内側で `parse_module_with_path` と `parse_module` を呼んでおり、非 `Send` の外部クロージャをそのまま渡せない。
- `tett23/peg-hs` の `Peg.Runtime.Cbor` と `Peg.Runtime.Json` が出力する CBOR（`PEGHS_CBOR` と `PEGHS_CBOR_CST`）は、トップレベルが `cst`、`ast`、`errors` の 3 キーを持つマップであり、`cst` 内の各ノードは `read_cst_json` と同じ構造（`type`、`kind`、`label`、`range`、`children`、`text`）を持つ。

## 実装すること

1. **Cargo feature `peghs` の導入とビルドスクリプト分岐**:
   [languages/common/Cargo.toml](../../languages/common/Cargo.toml) に `default = ["peghs"]` と `peghs = []` を追加し、[languages/haskell/Cargo.toml](../../languages/haskell/Cargo.toml) に `default = ["peghs"]`、`peghs = ["mimoid-lang-common/peghs"]`、`mimoid-lang-common = { path = "../common", default-features = false }` を設定する。
   [languages/common/build.rs](../../languages/common/build.rs) と [languages/haskell/build.rs](../../languages/haskell/build.rs) は `CARGO_FEATURE_PEGHS` 環境変数が設定されている場合のみ `emit_libpeghs_link_flags()` を呼ぶ。
2. **`mimoid-lang-common::peghs` の純粋 Rust 化と CBOR CST デコーダ公開**:
   `PeghsGrammar`、`libpeghs_version`、および `peghs_*` の C FFI 宣言を `#[cfg(feature = "peghs")]` に限定し、`Pos`、`Span`、`CstNode`、`CstOutput`、`CstJson`、`read_cst_json`、ならびに `NodeBuilder` によるトリビア除去は feature に関係なく利用可能にする。
   あわせて RFC 8949 の CBOR CST バイト列を非再帰の明示スタックで `CstNode` へ復号する `read_cst_cbor` と `decode_cbor_cst` を純粋 Rust で実装して公開する（[ADR 0059](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の深い木への耐性を保つ）。
   また [languages/common/src/cli.rs](../../languages/common/src/cli.rs) の `with_compile_stack` は `wasm32`（`atomics` 無効時）に限り別スレッドを生成せず呼び出し元スレッドで直接実行する。
3. **`mimoid-hs` の文法文字列公開と外部パーサフック API**:
   [languages/haskell/src/lower.rs](../../languages/haskell/src/lower.rs) の `HASKELL_GRAMMAR` と `HASKELL_TRIVIA` を公開し、[languages/haskell/src/lib.rs](../../languages/haskell/src/lib.rs) から `HASKELL_GRAMMAR` を再エクスポートする。
   `lower.rs` の `PeghsGrammar` 依存箇所を `#[cfg(feature = "peghs")]` に分岐し、`#[cfg(not(feature = "peghs"))]` では明示エラーを返してコンパイルを通すとともに、外部パーサ `parser: &dyn Fn(&str, &str) -> Result<Vec<u8>, String>` を受け取る `parse_module_with_parser` を追加する。
   [languages/haskell/src/program.rs](../../languages/haskell/src/program.rs) と [languages/haskell/src/lib.rs](../../languages/haskell/src/lib.rs) に `compile_program_with_parser_and_options(files, options, parser)` を公開し、利用者ソースと必要な `BASE_LIBRARY` モジュールをすべて `parser` で構文解析したうえで型推論と降下を実行して `HaskellCompileOutput` を返す。

## 実装しないこと

- Haskell 以外の 5 言語クレート（`scala3`、`ocaml`、`fsharp`、`koka`、`idris2`）の `Cargo.toml` と `build.rs` の `peghs` feature 分離。
- 外部パーサ用のスレッドローカルな暗黙状態の導入（呼び出し引数として明示的に渡す設計に一本化する）。

## 型とデータ構造

- `mimoid-lang-common::peghs` に以下を追加する（feature に関係なく公開）:
  - `pub fn read_cst_cbor(cbor: &[u8], trivia_kinds: &[&str]) -> Result<CstJson, String>`
  - `pub fn decode_cbor_cst(cbor: &[u8], trivia_kinds: &[&str]) -> Result<CstNode, String>`
- `mimoid-lang-common::peghs::PeghsGrammar`（`#[cfg(feature = "peghs")]`）に以下を追加する:
  - `pub fn parse_raw_cbor_cst_bytes(&self, input: &[u8]) -> Result<(i32, Vec<u8>), String>`
- `mimoid-hs`（`lib.rs`、`lower.rs`、`program.rs`）に以下を公開する:
  - `pub const HASKELL_GRAMMAR: &str`
  - `pub const HASKELL_TRIVIA: &[&str]`
  - `pub fn parse_module_with_parser(source: &str, path: Option<&Path>, parser: &dyn Fn(&str, &str) -> Result<Vec<u8>, String>) -> Result<CstNode, String>`
  - `pub fn compile_program_with_parser_and_options<I: ToSourceText>(files: &[I], options: &HaskellCompileOptions, parser: &dyn Fn(&str, &str) -> Result<Vec<u8>, String>) -> Result<HaskellCompileOutput, String>`

## 不変条件

- I1: `LIBPEGHS_DIR` 未設定かつキャッシュ不在の環境で、`default-features = false` を指定した `mimoid-hs` および `wasm32-wasip1` ターゲット向けビルドチェックが `libpeghs` リンクエラーなしで通る。
- I2: `decode_cbor_cst` は `read_cst_json` と同じ CST スキーマ（`cst`、`ast`、`errors`）の CBOR バイト列からトリビアを除去した同一の `CstNode` を返し、`errors` が非空、必須キー欠損、不正な CBOR、末尾余剰バイト、または `cst: null` の場合は `Err` を返す。
- I3: `read_cst_cbor` と `decode_cbor_cst` は 1,000 段以上の深い入れ子を持つ CBOR CST を小さいスタック（256 KiB）上でもスタックオーバーフローせずに復号および破棄できる。
- I4: `compile_program_with_parser_and_options` は外部パーサ `parser(HASKELL_GRAMMAR, source)` が返した CBOR CST バイト列から `compile_program_with_options` と同等の `HaskellCompileOutput`（`HaskellInterface` および `FrontendCoreModule`）を生成する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `LIBPEGHS_DIR` 無しで `--no-default-features` ビルド | ビルドとテストが通る | I1 |
| 空 `errors` とトリビア付き `cst` の CBOR バイト列 | トリビア除去済みの `CstNode` を返す | I2 |
| `errors` 非空、不正 CBOR、または `cst: null` の入力 | `Err` を返す | I2 |
| 1,500 段ネストの CBOR CST（256 KiB スタック） | パニックせず深さ 1,500 の `CstNode` を返す | I3 |
| 外部パーサ経由の `PolyMod.hs` と `StrictHaskell2010` | `HaskellInterface` と `FrontendCoreModule` を返し、拡張は拒否される | I4 |

## 受けいれ条件

- A1: `LIBPEGHS_DIR` 未設定環境で `cargo check --manifest-path languages/haskell/Cargo.toml --no-default-features` と `cargo check --manifest-path languages/haskell/Cargo.toml --no-default-features --target wasm32-wasip1` が通ること。
- A2: `LIBPEGHS_DIR` 未設定環境で `cargo test --manifest-path languages/haskell/Cargo.toml --no-default-features --test adr0119` が全件通過すること。
- A3: 既定の `peghs` feature 有効時に `cargo test --manifest-path languages/haskell/Cargo.toml --test adr0118` および `adr0119`（`libpeghs` の `PEGHS_CBOR_CST` との一致テストを含む）が通過すること。

## テスト設計

- `languages/haskell/tests/adr0119.rs` に以下を実装する:
  - `adr0119_i2_decode_cbor_cst_strips_trivia_and_rejects_errors`: 正常 CBOR CST のトリビア除去と、`errors` 非空、`cst: null`、末尾余剰、および非マップ入力の拒否を検証する。
  - `adr0119_i3_decode_cbor_cst_handles_deep_nesting_without_stack_overflow`: 1,500 段ネストした CBOR CST を 256 KiB スタックのスレッドで復号および破棄できることを検証する。
  - `adr0119_i1_i4_compile_program_with_parser_and_options_without_peghs`: `HASKELL_GRAMMAR` を受け取る純粋 Rust モックパーサを `compile_program_with_parser_and_options` に渡し、`StrictHaskell2010` 検証、多相 `HaskellInterface` 出力、`FrontendCoreModule` 降下、および `HaskellExternalSymbol` 注入が `libpeghs` なしで動作することを検証する。
  - `adr0119_i4_cbor_parser_matches_compile_program_with_options`（`#[cfg(feature = "peghs")]`）: 実 `PeghsGrammar` の `PEGHS_CBOR_CST` 出力を渡した `compile_program_with_parser_and_options` の結果が `compile_program_with_options` と完全一致することを検証する。

## トレードオフ

- スレッドローカルな暗黙フックではなく `compile_program_with_parser_and_options` の引数でパーサを渡す設計としたため、既存の `compile_program_with_options` を変えずに済み、かつ非 `Send` のパーサクロージャ（Wasmtime 実行環境など）を呼び出し元スレッドで安全に利用できる。
- `mimoid-lang-common` の `peghs` 以外の既存機能は変更せず、`languages/common/Cargo.toml` の `mimoid` 依存もそのまま維持しているため、`mimoid` 本体の `json::JsonValue` を `errors` 配列のデコードに再利用できている。

## 参考文献

- [ADR 0023: peg-hs / libpeghs による言語フロントエンド統合](0023-peghs-libpeghs-language-frontends.md)
- [ADR 0059: 深い構文木と非 UTF-8 ソースの扱い](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md)
- [ADR 0118: Haskell TypeInfo インターフェース出力と透過的 thunk 境界の提供](0118-haskell-typeinfo-interface-and-transparent-thunk-bridge.md)
- [languages/common/src/peghs.rs](../../languages/common/src/peghs.rs)
- [languages/haskell/src/program.rs](../../languages/haskell/src/program.rs)
