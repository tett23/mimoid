# ADR 0134: `deriving` 展開の再パースへの外部パーサコールバック伝播

Status: accepted-pending

## 文脈

[ADR 0119](0119-optional-peghs-link-and-cbor-parser-hook.md) により、`mimoid-hs`（`languages/haskell`）は `peghs` feature を無効化した構成でも `compile_program_with_parser_and_options` 経由で外部 CBOR CST パーサフック（`CborParserFn`）を受け取り、Haskell モジュール群をコンパイルできるように設計された。

しかし、`tett23/emet` における `peg-hs` import 到達範囲調査の結果、`peghs` feature 無効時（`default-features = false`）に `deriving` を含む型宣言をコンパイルすると `derived instances: libpeghs support is disabled` エラーで失敗することが判明した。
この失敗はユーザー定義の代数的データ型だけでなく、標準ライブラリ `Data.Char` が定義する `GeneralCategory` を経由して `Data.Text` 等をインポートする場合にも発生する。

そのため、`compile_program_with_parser_and_options` から呼び出される `deriving` 展開処理の再パースにも同じ外部パーサコールバックを伝播させる必要がある。
本 ADR は、`derive.rs` へのパーサコールバック注入 API の追加と、`program.rs` のソース読み込み段階への `deriving` 展開統合を定める。

## 調査した事項

`tett23/emet` の調査報告書 `docs/research/2026-12-18-peg-hs-haskell-import-coverage.md`（HEAD `3ff8b93`、`mimoid` コミット `b6314784cd68d07c44837608b78df65d9150c761`）において、`min_deriving`（`data P = P Int deriving (Eq, Show)`）、`min_text`（`Data.Text.Text`）、および `Peg.Runtime.Position` がいずれも `E03006: derived instances: libpeghs support is disabled` で失敗することを確認した。

失敗の直接原因は、`languages/haskell/src/derive.rs:215-269` の `derived_instances` が 269 行目で `parse_module(&src)` を直接呼び出している点にある。
`languages/haskell/src/lower.rs:75-129` において、`parse_module` は `parse_module_with_path(source, None)` を呼び出し、`#[cfg(not(feature = "peghs"))]` の環境では常に `peghs_disabled_err()`（`"libpeghs support is disabled ..."`）を返す。
また、`languages/haskell/lib/Data/Char.hs:25-56` は `data GeneralCategory` に `deriving (Eq, Ord, Show, Enum, Bounded)` を指定しているため、`Data.Char` を直接または間接にインポートするすべてのプログラムで `derive.rs:269` が実行される。

一方、`languages/haskell/src/program.rs:841-852` の `compile_program_with_parser_and_options` は、呼び出し元スレッド上で `load_sources` に `&mut |text, path| parse_module_with_parser(text, path, parser)` を渡して全モジュールを構文解析した後、その結果 `loaded` を `with_compile_stack(move || compile_loaded_with_options(loaded, &options))` へ渡している。
しかし、`derived_instances(&l.root)` は `with_compile_stack` の内側で実行される `analyze_loaded`（`languages/haskell/src/program.rs:696`）から呼ばれている。
`with_compile_stack`（`languages/common/src/cli.rs:263-279`）は別スレッドを起動するためクロージャに `Send` を要求するが、`CborParserFn`（`languages/haskell/src/lower.rs:112` の `dyn Fn(&str, &str) -> Result<Vec<u8>, String>`）は `Sync` 境界を持たないため、別スレッド内の `analyze_loaded` へそのまま持ち込めない。

同時に、`derived_instances` の入力は単一モジュールの `CstNode` だけであり、生成コードはすべて `MimoidDerive.` 修飾子を参照し、`import` 宣言や `FixDecl`（結合度宣言）を追加しないため、トポロジカルソート（`topo_order`）や他モジュールの型環境に依存しない。

## 実装すること

1. **`derive.rs` へのパーサコールバック注入 API の追加**:
   - `languages/haskell/src/derive.rs` に `derived_instances_with(root: &CstNode, parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>) -> Result<CstNode, String>` を追加し、生成ソース `src` が非空の場合のみ `parse_fn(&src)` を呼び出して再パースする。
   - 既存の `pub fn derived_instances(root: &CstNode) -> Result<CstNode, String>` は `derived_instances_with(root, &mut parse_module)` へ委譲するラッパーとして維持する。
   - 外部パーサ型 `CborParserFn` を直接受け取る `pub fn derived_instances_with_parser(root: &CstNode, parser: &crate::lower::CborParserFn) -> Result<CstNode, String>` を公開し、`parse_module_with_parser(src, None, parser)` を渡して展開する。

2. **`load_sources` への `deriving` 展開の統合**:
   - `languages/haskell/src/program.rs:582-655` の `load_sources` 内で、ユーザーソースおよび `BASE_LIBRARY` モジュールの構文解析直後に、受け取った `parse_fn` を用いて `derived_instances_with(&root, &mut |src| parse_fn(src, None))` を実行し、展開済みの `CstNode` を `Loaded.root` へ格納する。
   - ユーザーソースの `deriving` 展開が失敗した場合は `with_source_path(&src.path, &e)` でパスを付与し、`BASE_LIBRARY` モジュールの展開が失敗した場合は `format!("in the base library module {m}: {e}")` でモジュール名を付与する。
   - `compile_program_with_parser_and_options` は呼び出し元スレッド上の `load_sources` 内で `deriving` 展開まで完了するため、非 `Send` かつ非 `Sync` の `parser` を `with_compile_stack` の別スレッドへ渡す必要がなくなる。
   - `analyze_loaded`（`languages/haskell/src/program.rs:696`）にある重複した `crate::derive::derived_instances(&l.root)?` の呼び出しを削除する。

## 実装しないこと

- `CborParserFn` に `Send + Sync` 境界を追加すること（[ADR 0119](0119-optional-peghs-link-and-cbor-parser-hook.md) の非 `Send` パーサクロージャ許容の方針を維持するため）。
- スレッドローカル変数を用いた暗黙のパーサフック導入（[ADR 0119](0119-optional-peghs-link-and-cbor-parser-hook.md) の引数による明示的受け渡し方針を維持するため）。
- `derived_instances` のサポート対象型クラス（`Eq`, `Ord`, `Show`, `Enum`, `Bounded`）の拡張や生成コード形式の変更。
- Haskell 以外の言語フロントエンドに対する変更。

## 型とデータ構造

`languages/haskell/src/derive.rs` に以下の公開関数を追加する（既存の `derived_instances` のシグネチャは変更しない）。

```rust
pub fn derived_instances_with(
    root: &CstNode,
    parse_fn: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String>

pub fn derived_instances_with_parser(
    root: &CstNode,
    parser: &crate::lower::CborParserFn,
) -> Result<CstNode, String>
```

## 不変条件

- I1: `compile_program_with_parser_and_options` は、`peghs` feature 無効時（`--no-default-features`）であっても、`deriving` を含むユーザー定義データ型および `Data.Char.GeneralCategory` 等の `BASE_LIBRARY` モジュール内の `deriving` を外部パーサコールバック `parser` 経由で再パースしてコンパイルを完了し、`libpeghs support is disabled` エラーを返さない。
- I2: `derived_instances_with` および `derived_instances_with_parser` は、モジュール内に `deriving` を持つ型宣言が存在しない場合にパーサコールバックを一切呼び出さず入力 `CstNode` の複製を返し、`deriving` を持つ型宣言が存在する場合のみ生成されたインスタンス宣言ソースに対してパーサコールバックを 1 回呼び出して `Block` へ `TopDecl` を追加する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `deriving` を持たないモジュール（`data Pos = Pos Int Int Int`） | `derived_instances_with` はパーサコールバックを 0 回呼び出して入力と同等の `CstNode` を返す | I2 |
| `deriving (Eq, Ord, Show)` を持つユーザー定義データ型（`--no-default-features`） | 外部パーサコールバックが生成ソースに対して呼ばれ、インスタンス宣言が追加されて型検査と降下が成功する | I1, I2 |
| `Data.Char`（`GeneralCategory` の `deriving`）をインポートするモジュール（`--no-default-features`） | `BASE_LIBRARY` ロード時に外部パーサコールバック経由で `GeneralCategory` の `deriving` が展開され、コンパイルが成功する | I1, I2 |
| `deriving` 展開後の再パースで外部パーサコールバックが `Err` を返す入力 | `derived instances:` で始まるエラーを返し、ユーザーソースのパスまたは `BASE_LIBRARY` モジュール名を付与して失敗する | I1, I2 |

## 受けいれ条件

- A1: `LIBPEGHS_DIR` 未設定環境において `cargo test --manifest-path languages/haskell/Cargo.toml --no-default-features --test adr0134` が全件通過すること。
- A2: 既定の `peghs` feature 有効時に `cargo test --manifest-path languages/haskell/Cargo.toml --test adr0119 --test adr0134 --test e2e` が全件通過すること。

## テスト設計

`languages/haskell/tests/adr0134.rs` を新設し、以下の識別子名でテストを実装する。

- `adr0134_i1_compile_user_deriving_with_parser_without_peghs`: `--no-default-features` 環境で、`data P = P Int deriving (Eq, Show)` を含むモジュールを `compile_program_with_parser_and_options` に渡し、外部パーサコールバックが元ソースと生成インスタンス宣言の双方をパースして `HaskellCompileOutput` を返すことを検証する。
- `adr0134_i1_compile_data_char_general_category_with_parser_without_peghs`: `--no-default-features` 環境で、`import Data.Char (GeneralCategory(..), generalCategory)` を含むモジュールを `compile_program_with_parser_and_options` に渡し、`BASE_LIBRARY` の `Data.Char` ロード時に `GeneralCategory` の `deriving` 再パースが外部パーサコールバック経由で成功することを検証する。
- `adr0134_i2_derived_instances_with_skips_parser_when_no_deriving`: `deriving` 節を持たないモジュールの `CstNode` に対して `derived_instances_with` を呼び出し、コールバックの呼び出し回数が `0` 回であり、返却された `CstNode` が入力と一致することを検証する。
- `adr0134_i2_derived_instances_with_propagates_parser_error`: 再パース時に外部パーサコールバックが `Err("mock parse error")` を返した場合、`derived_instances_with` および `compile_program_with_parser_and_options` が `derived instances: mock parse error` を含む `Err` を返すことを検証する。

## トレードオフ

`load_sources` 内で `deriving` 展開を完結させ、`analyze_loaded` 側の `derived_instances` 呼び出しを削除する設計は、全コンパイル経路（`compile_program`、`compile_program_with_options`、`compile_program_with_parser_and_options`）でパース関数と `deriving` 展開の経路を一本化できる。
一方、別案として `compile_program_with_parser_and_options` のみで `load_sources` 後に展開ループを追加し `Loaded` に展開済みフラグを持たせる案は、経路分岐と状態フラグが増えて保守漏れを招きやすいため採用しない。

また、`CborParserFn` に `Send + Sync` を要求して `with_compile_stack` 内の `analyze_loaded` へ渡す案は、呼び出し側の非 `Send` パーサクロージャ（Wasmtime 等の埋め込みホスト環境）を排除してしまうため採用しない。

なお、`load_sources` での展開順変更により、不正な `deriving`（例として `deriving anyclass`）と未解決モジュール参照（`unknown module`）が同時に存在する入力では、`deriving` エラーが先に報告されるようになるが、正常系での生成 CST および型検査結果への影響はない。

## 参考文献

- [ADR 0119: `libpeghs` 静的リンクの任意 feature 化と外部 CBOR CST パーサフック](0119-optional-peghs-link-and-cbor-parser-hook.md)
- `tett23/emet` 調査報告書: `docs/research/2026-12-18-peg-hs-haskell-import-coverage.md`
- `languages/haskell/src/derive.rs:215-290`
- `languages/haskell/src/program.rs:582-725, 841-852`
- `languages/haskell/src/lower.rs:75-129`
- `languages/haskell/lib/Data/Char.hs:21-56`
- `languages/common/src/cli.rs:263-279`
