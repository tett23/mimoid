# ADR 0109: Emet 標準ライブラリ単体コンパイル時の組込再宣言境界と外部関数クロージャ解決

Status: accepted-pending

## 文脈

`docs/research/2026-12-17-six-languages-and-emet-stdlib-survey.md` で実施した標準ライブラリ単体コンパイル調査において、`emet/stdlib/**/*.emet`（全 86 ファイル）の通過数は 61 件にとどまり、25 件が失敗した。失敗のうち 22 件は、標準ライブラリ自身が組込ホストエフェクト・組込データ型・不透明型を自己宣言または自己参照することに起因するフロントエンド診断（`E04006` 11 件、`E02104` 4 件、`E02102` 7 件）である。残る失敗のうち 1 件（`Contravariant.emet`）は、`--emit mcore-ir` を通過した後に `mimoid` バックエンドで `E09008: unknown closure target 'Function.const'` となり、6 言語を含めた全調査対象の中で唯一の `mimoid` 連携失敗となっている。

これらの失敗は、ユーザープログラム向けの安全ガードと標準ライブラリ自身のコンパイル境界が未分離である点、および外部モジュール関数へのクロージャ参照を `mcore-ir` に自己完結して渡す経路が欠落している点に根ざしている。したがって、標準ライブラリ自己コンパイルの明示的な境界（`--stdlib`）を定義し、あわせて外部関数クロージャターゲットの解決と IR 検証境界を `emet` と `mimoid` の双方で確立する必要がある。

## 調査した事項

`emet/src/` および `mimoid/crates/` を直接調査し、各エラーの発生箇所と構造を確認した。

第一に、組込ホストエフェクト再宣言エラー（`E04006`）は `emet/src/typesys.rs:2112` の `TypeEnv::with_builtins` と `typesys.rs:13214-13221` の組み合わせで発生する。`with_builtins` が `register_builtin_host_effects()` によって `Console`・`File`・`Clock`・`Net` 等のホストエフェクトを事前登録するため、`stdlib/Console.emet:1-4` のように標準ライブラリ自身が `pub effect Console { ... }` を宣言すると `is_protected_host_effect(name) || env.get_effect(name).is_some_and(|e| e.is_host)` が真となり、`E04006` で無条件に拒否される（同等のガードは `emet/src/embed.rs:149-160` の `HostModuleSpec::validate` にも存在する）。

第二に、組込コンストラクタ重複定義エラー（`E02104`）は `emet/src/typesys.rs:1950-2054` と `typesys.rs:13136-13142` で発生する。`with_builtins` が `Maybe`（`Nothing`, `Just`）・`Ordering`（`LT`, `EQ`, `GT`）・`Either`（`Left`, `Right`）・`NonEmpty`（`:|`）のコンストラクタを事前登録しているため、`stdlib/Either.emet:1`（`pub data Either a b = Left a | Right b`）や `Maybe.emet`・`NonEmpty.emet`・`Ord.emet` の単体コンパイル時に `env.contains_ctor(&c.node.name)` が真となり `E02104` となる。

第三に、不透明型の未定義型コンストラクタエラー（`E02102`）は `emet/src/typesys.rs:2131-2340` の `register_adr0085_std_module` の呼び出し条件に起因する。`Array`・`DenseArray`・`IntMap`・`IntSet`・`Seq`・`ViewL`・`ViewR`・`STRef`・`STArray`・`MutRef`・`MutArray` などの不透明型は、利用側が `import std::Array` 等を書いたときに `typesys.rs:2567` 経由で登録される仕組みである。一方、`stdlib/Array.emet:3-29`、`stdlib/IntMap.emet:1-29`、`stdlib/ST.emet:4-24` には `data` 宣言も自己 `import` も存在しないため、単体コンパイル時に型コンストラクタが未登録のままとなり `E02102` が発生する。

第四に、`Contravariant.emet` の `E09008: unknown closure target 'Function.const'` は `emet` の部分適用ローワリングと `mimoid` の IR 検証欠如の複合で発生する。`stdlib/Contravariant.emet:11` の `const ()` は、`emet/src/stdlib.rs:621` で正規名 `"Function.const"`（アリティ 2）として `STD_EXPORTS` に登録されており、`emet/src/compiler/mcore.rs:873-880` で `ctx.fn_arities` に登録される。その後、`mcore.rs:2588-2601` の `Expr::Var` ローワリングが部分適用を `CoreExpr::Closure { func: "Function.const", captures: [...] }` へ変換するが、`emet/src/compiler/mcore/typeclassopedia.rs:4-100` の `ensure_typeclass_builtin` は `Contravariant.contramap` 等の限られた関数しか `extra_funcs` に生成しないため、実体定義が `stdlib/Function.emet:7-8` にある `Function.const` は `CoreProgram.funcs` に含まれない。そのまま `emet/src/compiler/mcore_ir.rs:1788-1799` で `FrontendExpr::Closure` へ出力され、`mimoid/crates/mimoid-ir/src/frontend_ir.rs:979-1055, 1325-1400` の `lower_frontend_core` / `FrontendCoreModule::validate` がターゲット関数の存在を検査せずに `mimoid/crates/mimoid-ir/src/mssa.rs:1360, 1744, 2282` の `SsaInst::MakeClosure` へ通す。最終的に `mimoid/crates/mimoid-wasm/src/wasm.rs:6489-6495`（および `mimoid/crates/mimoid-native/src/aarch64.rs:5205-5210`、`x86_64.rs:5079-5084`）の `ctx.fn_lookup.get(func)` が `None` となり、`unknown closure target 'Function.const'`（`emet/src/compiler/mod.rs:246` で `E09008`）で失敗する。

## 実装すること

標準ライブラリ単体コンパイルの境界と外部関数クロージャの自己完結解決について、次の 2 点を実装する。

1. **標準ライブラリ自己定義モード（`--stdlib`）の導入（`emet`）**:
   `emet check` および `emet build` に `--stdlib` フラグを追加し、入力モジュールが標準ライブラリ自身の定義ファイルであることを明示できるようにする。`--stdlib` が指定された場合、入力ファイル名（またはモジュール宣言）から正規化モジュール名を導出し、以下の 3 境界を切り替える。
   - **組込ホストエフェクト自己定義**: 当該モジュール自身が正規定義元であるホストエフェクト（例: `Console.emet` の `Console`）に限り、`E04006` を抑止し、事前登録済みホストエフェクトの操作シグネチャと一致することを検証したうえでローカル宣言を受理する。他モジュールの保護対象再宣言は引き続き `E04006` とする。
   - **組込コンストラクタ自己定義**: 当該モジュール自身が正規定義元である組込データ型（`Either.emet`, `Maybe.emet`, `NonEmpty.emet`, `Ord.emet`）に限り、`with_builtins` で事前登録されたコンストラクタとの重複 `E02104` を抑止し、ローカル宣言で上書きする。同一ファイル内の真の重複定義は引き続き `E02104` とする。
   - **不透明型の自己モジュール登録**: 型検査開始前に `env.register_adr0085_std_module(&self_module_name)` を実行し、`Array`, `IntMap`, `IntSet`, `Sequence`, `ST`, `Mut` 等が不透明型を自己参照できるようにする。

2. **外部モジュール関数のクロージャターゲット解決と IR 検証強化（`emet` + `mimoid`）**:
   - **`emet` 側の到達可能標準ライブラリ関数取り込み**: `lower_module_to_mcore_for_lowering` の後段で、`CoreProgram` 内の `CoreExpr::Closure { func, .. }` および `CoreExpr::App { func, .. }` が参照する未定義関数 `func` を走査する。`CoreProgram.funcs` に存在せず、かつ `EMBEDDED_STD_MODULES`（`emet/src/stdlib.rs:7085`）に対応する標準ライブラリモジュールが存在する場合、該当標準ライブラリモジュールから対象関数およびその推移的依存関数をローワリングして非公開関数（`is_pub: false`）として `CoreProgram.funcs` に取り込む。
   - **`mimoid` 側の `FrontendCoreModule::validate` 強化**: `mimoid/crates/mimoid-ir/src/frontend_ir.rs` の `validate()` において、すべての `FrontendExpr::Closure { func, .. }` のターゲット `func` が `self.funcs` に存在することを検証する。未定義ターゲットが存在する場合はバックエンド到達前に確定的な検証エラーを返す。

## 実装しないこと

- `List.emet` の `Nat` 型検査・パターン網羅性エラーおよび `Read.emet` の `Read Int` インスタンス不在エラーの修正（これらは型検査器・標準ライブラリ仕様の別課題として扱う）。
- OCaml・Koka・Idris 2・F# フロントエンドのローワリング未実装（`PrimitiveDecl`、`ExternDecl`、`ImplDecl`、`Choice1Of2`）の解消。
- 複数 `.mcor` ファイル間の分割コンパイルや Wasm コンポーネントモデルによる外部クロージャテーブルの動的リンク（本 ADR は単一 `.mcor` 生成時の自己完結性を対象とする）。

## 型とデータ構造

`emet` 側に標準ライブラリ自己定義モードを表現する列挙型と、コンパイル設定へのフィールド追加を行う。

```rust
/// コンパイル対象のモジュール境界モード。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CompileBoundary {
    /// 通常のユーザーコード／パッケージコンパイル。組込再宣言を禁止する。
    #[default]
    Standard,
    /// 標準ライブラリ自身の単体コンパイル（`--stdlib`）。
    /// `self_module` は `stdlib::normalize_module_name` で正規化されたモジュール名。
    StdlibSelf { self_module: String },
}
```

`BuildConfig`（`emet/src/compiler/mod.rs`）および型検査オプションに `boundary: CompileBoundary` を追加する。また、`emet/src/compiler/mcore.rs` のクロージャ解決パスでは、取り込み済み関数名を追跡する `BTreeSet<String>` を用いて推移的依存の無限ループを防ぐ。

`mimoid` 側では `FrontendCoreModule` のスキーマ変更は行わず、`FrontendCoreModule::validate(&self) -> Result<(), String>` の検査項目に式走査 `check_expr_closure_targets(&f.body, &defined_funcs)` を追加する。

## CLI の呼び出しとヘルプ

`emet check` および `emet build` に `--stdlib` オプションを追加する。引数なしで渡された場合は入力ファイルパスからモジュール名を導出し、自己定義境界として動作する。

```text
emet build [--stdlib] <FILE> [--format <FMT>] [-o <OUT>]
emet check [--stdlib] <FILE>

例:
  emet build --stdlib stdlib/Console.emet --format json -o out.wasm
  emet build --stdlib stdlib/Contravariant.emet --format json -o out.wasm
```

`--help` 出力のオプション一覧に次の行を追加する。

```text
      --stdlib    Compile a standard library module in self-definition mode
```

## 不変条件

- `I1`: `CompileBoundary::Standard`（`--stdlib` 未指定）のとき、保護されたホストエフェクトまたは組込コンストラクタの再宣言はそれぞれ `E04006` または `E02104` で拒否される。
- `I2`: `CompileBoundary::StdlibSelf`（`--stdlib` 指定）のとき、正規定義元モジュール自身のホストエフェクトおよび組込データ型・コンストラクタの宣言は重複エラー（`E04006`, `E02104`）を起こさず受理され、同一ファイル内の真の重複宣言および他モジュール由来保護対象の宣言は引き続き拒否される。
- `I3`: `CompileBoundary::StdlibSelf` のとき、型検査開始前に当該モジュールの `register_adr0085_std_module` が適用され、不透明型の自己参照で `E02102` が発生しない。
- `I4`: `emet` が出力する任意の `FrontendCoreModule` について、式中のすべての `FrontendExpr::Closure { func, .. }` の `func` は同一モジュールの `funcs` 内に存在する（標準ライブラリ外部関数参照時は推移的依存を含めて取り込まれる）。
- `I5`: `mimoid` の `FrontendCoreModule::validate` は、`self.funcs` に存在しない `func` を指す `FrontendExpr::Closure` を含む入力をバックエンド（`wasm.rs` / `aarch64.rs` / `x86_64.rs`）到達前にエラーとして拒否する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 通常モードで `effect Console { ... }` を宣言 | `E04006` で失敗する | `I1` |
| 通常モードで `data Either a b = Left a \| Right b` を宣言 | `E02104` で失敗する | `I1` |
| `--stdlib` で `stdlib/Console.emet`（自己ホストエフェクト 1 件）を検査 | `E04006` なしで通過する | `I2` |
| `--stdlib` で `stdlib/Console.emet` 内に `File` または重複 `Console` を宣言 | `E04006` または `E02104` で失敗する | `I2` |
| `--stdlib` で `stdlib/Either.emet`（組込コンストラクタ再定義）を検査 | `E02104` なしで通過する | `I2` |
| `--stdlib` で `stdlib/Array.emet`（不透明型 `Array`, `DenseArray` 参照）を検査 | `E02102` なしで通過する | `I3` |
| `stdlib/Contravariant.emet` を `mcore-ir` / Wasm へコンパイル | `Function.const` が `funcs` に取り込まれ Wasm 生成が成功する | `I4, I5` |
| `funcs` に無い `"Missing.fn"` を指す `FrontendExpr::Closure` を含む `FrontendCoreModule` | `validate()` が `unknown closure target 'Missing.fn'` で失敗する | `I5` |

## 受けいれ条件

- `A1`: `emet build --stdlib` を用いて、`Console.emet` 等の組込ホストエフェクト宣言モジュール（11 件）、`Either.emet` 等の組込コンストラクタ宣言モジュール（4 件）、および `Array.emet` 等の不透明型モジュール（7 件）の計 22 件が型検査およびコンパイルを通過すること。
- `A2`: `Contravariant.emet` の単体コンパイルで `Function.const` が取り込まれ、`E09008` なしで Wasm 生成が成功すること。
- `A3`: `--stdlib` 未指定の既存テストスイートにおいて、組込ホストエフェクト再宣言（`E04006`）および組込コンストラクタ重複（`E02104`）の拒否挙動が維持されること。
- `A4`: `mimoid-ir` の `FrontendCoreModule::validate` が未定義クロージャターゲットを検出し、Wasm・AArch64・x86_64 の各バックエンドに不正 IR を渡さないこと。

## テスト設計

単体テストおよび結合テストは次の識別子規約に従って追加する。

- `emet`:
  - `adr0109_i1_standard_mode_rejects_builtin_redeclarations`: 通常モードで `Console` 再宣言が `E04006`、`Either` 再宣言が `E02104` になることを検証する。
  - `adr0109_i2_stdlib_self_allows_own_effect_and_ctors_only`: `--stdlib` で `Console.emet` と `Either.emet` が通過し、かつ同一ファイル内重複や他モジュール保護エフェクト宣言が失敗することを検証する。
  - `adr0109_i3_stdlib_self_registers_opaque_types`: `--stdlib` で `Array.emet`, `IntMap.emet`, `ST.emet` が `E02102` なしで通過することを検証する。
  - `adr0109_i4_closure_target_imports_transitive_std_funcs`: `Contravariant.emet`（`const ()` による `Function.const` 参照）の `mcore-ir` 出力に `Function.const` が含まれ、Wasm ビルドが成功することを検証する。
- `mimoid`:
  - `adr0109_i5_validate_rejects_unknown_closure_target`: `crates/mimoid-ir/src/frontend_ir.rs` の単体テストで、未定義関数名を持つ `FrontendExpr::Closure` が `validate()` で拒否されることを検証する。

## トレードオフ

第一に、標準ライブラリ自己定義の判定をファイルパスからの自動推測ではなく明示的な `--stdlib` フラグとした点である。自動推測は CLI 引数が不要になる反面、ユーザープロジェクトに同名の `Console.emet` や `Either.emet` を置いた際に意図せず組込保護（`E04006` / `E02104`）が緩和されるリスクがある。明示フラグであれば安全境界が保たれ、既存のユーザーコードの挙動を一切変えない。

第二に、外部モジュール関数の解決を「分割リンクの実装」ではなく「`emet` 側での到達可能標準ライブラリ関数の取り込み」とした点である。分割コンパイルとリンクは将来的に大規模パッケージで有効だが、現時点の `mcore-ir` および `mimoid` は単一自己完結モジュールを前提としており、外部シンボル解決のための新セクション追加は変更範囲が過大になる。到達可能関数の取り込みであれば `mcore-ir` のバイナリ形式を変えずに `Contravariant.emet` を含むすべての標準ライブラリ外部参照を解決でき、`FrontendCoreModule::validate` の不変条件も単純に保てる。

## 参考文献

- `docs/research/2026-12-17-six-languages-and-emet-stdlib-survey.md`
- `emet` リポジトリ（コミット `b096b66f4b16543b341b7026494074d9bbd76229`）: `src/typesys.rs`, `src/stdlib.rs`, `src/embed.rs`, `src/compiler/mod.rs`, `src/compiler/mcore.rs`, `src/compiler/mcore/typeclassopedia.rs`, `src/compiler/mcore_ir.rs`
- `mimoid` リポジトリ（コミット `4a678c5d0b05e92a4fb5b65d9dfb9a36b4853118`）: `crates/mimoid-ir/src/frontend_ir.rs`, `crates/mimoid-ir/src/mssa.rs`, `crates/mimoid-wasm/src/wasm.rs`, `crates/mimoid-native/src/aarch64.rs`, `crates/mimoid-native/src/x86_64.rs`
