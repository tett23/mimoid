# ADR 0011: フロントエンド非依存 mCore 入力契約（mcore-ir v1）と Emet 降下境界の分離

Status: superseded [{"part":"mcore-ir v1 の JSON シリアライズ形式および compile_mcore_json","by":["docs/adr/0016-binary-mcore-ir-and-crate-api.md"],"kind":"replace"}]

## 文脈

現行の `mimoid` は、Emet の構文木（[src/ast.rs](../../src/emet/ast.rs)）を直接の入力契約として構築されており、コンパイラの中核である最適化およびコード生成と Emet 固有のフロントエンド処理が同じクレート内で結合している。
しかし、[Haskell と Scala の PoC 実装による接続方式の実測評価](../research/haskell-and-scala-poc-evaluation.md) で実証されたとおり、GHC STG から直接 `mSSA` へ接続する（H2）と `mCore` の自動 CPS と再利用解析が失われてスタック溢れ（`RangeError`）が起きる一方、他言語フロントエンドが `ast::Module` へ偽装変換する（H1 と S2）と二重の脱糖コストと特例処理の漏れ込みが発生する。

一方で、既存の結合テスト 8 ファイルおよび検証スクリプト（[scripts/build-compiler.sh](../../scripts/build-compiler.sh) や [scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) 等）は、すべて `compile_ast_json` と `ast.json` 入力に依存している。
そのため、一度に Emet AST の入口を廃止したり別リポジトリへ分割したりする方式は、既存テストとツールの全面書き換えを伴い現実的ではない。

したがって本 ADR では、既存の Emet 互換性とテスト資産を壊さずに段階移行できるよう、言語非依存の安定入力契約 `mcore-ir v1`（`FrontendCoreModule`）を `mimoid` の第一級入口として導入し、Emet 固有の降下処理を任意機能 `emet-frontend` 境界へ物理分離する設計を定める。

## 調査した事項

現行 `main`（`27d2f3e`）のソースコードとテスト群を調査し、次の 6 点を一次事実として確かめた。

- [src/lib.rs](../../src/lib.rs)（166–395 行）が公開するコンパイル入口は `compile_ast_json` と `compile_modules` だけであり、複数モジュール時の非公開名修飾 `mangle_private_decls` も `ast::Module` の構文木を直接走査している。
- [src/mcore.rs](../../src/mcore.rs)（全 4,805 行）のうち、11–230 行が `mCore` の型定義、240–1891 行が `LowerCtx` による Emet AST からの降下処理、1931–4805 行が言語非依存の `CoreProgram` 最適化および自動 CPS 変換である。
  また、1931–4805 行の最適化パス群は `CoreFunc.constraints`（2267 行、2276 行）の有無判定と消去を除き、`crate::ast` の構文型を一切参照していない。
- [src/builtins.rs](../../src/builtins.rs)（全 422 行）は、1–80 行が汎用型情報（`ValType`、`CtorInfo`、`BuiltinKind`、および `False` から `Right` の基本コンストラクタ）を定義する一方、86–422 行は `Golem.Emet.Builtins.*` と Emet 標準組込表をハードコードしている。
- [src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/mod.rs](../../src/native/mod.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) が [src/builtins.rs](../../src/builtins.rs) から参照しているのは `ValType` と `CtorInfo` のみであり、`crate::ast` への参照はゼロである。
- 既存の結合テスト（[tests/poc_adr0002.rs](../../tests/poc_adr0002.rs) から [tests/mold_link_boundary_adr0010.rs](../../tests/mold_link_boundary_adr0010.rs) までの 8 ファイル）は、`compile_ast_json`、`compile_modules`、および `mimoid::ast` に依存している。
- [tests/benchmark_and_valtype_adr0006.rs](../../tests/benchmark_and_valtype_adr0006.rs)（741–751 行）と [tests/mold_link_boundary_adr0010.rs](../../tests/mold_link_boundary_adr0010.rs)（119–130 行）は、[Cargo.toml](../../Cargo.toml) を文字列 `"[dependencies]"` で分割して後半が空であることを検査している。
  そのため、`[features]` セクションを `[dependencies]` より前に配置すれば既存の依存ゼロ検査と共存できる。

## 実装すること

本 ADR では、外部依存ゼロと 7 ターゲット互換を保ったまま、次の 3 段階で言語フロントエンド分離を実現する。

### 1. バージョン付き安定入力 IR 契約 `mcore-ir v1`（`src/frontend_ir.rs`）

外部クレート依存を追加せず [src/json.rs](../../src/json.rs) だけで読書きできる `src/frontend_ir.rs` を新設し、フロントエンドからバックエンドへの公開入力契約 `FrontendCoreModule`（`schema_version: u32`、値 `1`）を定義する。

- **入力スキーマの構造**: `FrontendCoreModule` は `schema_version`（`1` 必須）、`source_lang`（任意識別子）、`ctors: Vec<FrontendCtor>`（`name`, `tag`, `arity`, `field_names`, `field_types`）、`builtins: Vec<FrontendBuiltin>`（`name`, `arity`, `kind`）、および `funcs: Vec<FrontendFunc>`（`name`, `is_pub`, `params`, `param_types`, `ret_type`, `constraints`, `erased_params`, `assumes`, `body`）を持つ。
- **式ノード（`FrontendExpr`）**: 内部の [CoreExpr](../../src/mcore.rs) の全 23 変種（`Var`、`IntLit`、`BoolLit`、`StrLit`、`UnitLit`、`Erased`、`Let`、`LetThunk`、`Force`、`Join`、`Jump`、`Prim`、`MakeCon`、`Case`、`If`、`App`、`BuiltinCall`、`Closure`、`CallClosure`、`Perform`、`Handle`、`Resume`、`Assume`）に対応する JSON 形式を定め、未知の変種、未対応の `schema_version`、または `arity != field_names.len()` などの不正入力には構造化エラー `CompileError` を返す。
- **内部表現との疎結合**: 最適化器が使う内部 [CoreProgram](../../src/mcore.rs) とは別型に保ち、`lower_frontend_core(&FrontendCoreModule) -> Result<CoreProgram, LowerError>` で内部表現へ変換する。
  あわせて `CoreFunc.constraints` を `crate::ast::Constraint` から言語非依存の `CoreConstraint`（または文字列ベクトル）へ変更し、基本型 `ValType` と `CtorInfo` を汎用側へ切り出して [src/mcore.rs](../../src/mcore.rs) から `crate::ast` 依存を完全に排除する。
- **JSON フォーマット補助**: 既存の `src/json.rs` へ依存せずに `FrontendCoreModule::to_json_string(&self) -> String` を実装し、`mimoid lower-emet` から標準 JSON を出力できるようにする。

### 2. Emet 降下の `src/emet/` 隔離と `emet-frontend` Feature 境界

Emet 固有の AST 型、Golem 組込テーブル、AST からの降下処理、および非公開名修飾を独立サブシステムへまとめる。

- **移設と単一経路化**: 現 `src/ast.rs`、現 `src/builtins.rs` の Emet 専用定義（`Golem.Emet.Builtins.*` と標準組込表）、現 `src/mcore.rs`（240–1891 行）の Emet AST 降下、および現 `src/lib.rs`（230–395 行）の `mangle_private_decls` を `src/emet/` 配下へ移設する。
  さらに、Emet AST 降下の出力を直接の `CoreProgram` ではなく **`FrontendCoreModule`（`mcore-ir v1`）** へ統一し、既存の `compile_ast_json` と `compile_modules` 自身も `ast::Module -> FrontendCoreModule -> compile_frontend_core` を通るようにする。
- **Cargo Feature 境界**: [Cargo.toml](../../Cargo.toml) の `[dependencies]` より前に以下を追加し、既定ビルドでは既存互換を保ちつつ、`--no-default-features` で Emet 依存ゼロを検証できるようにする。

```toml
[features]
default = ["emet-frontend"]
emet-frontend = []
```

- **条件付きコンパイル境界**: `pub mod ast`、`pub mod emet`、`compile_ast_json`、`compile_modules`、および [src/main.rs](../../src/main.rs) の `--source` / `--parser` / `lower-emet` サブコマンドに `#[cfg(feature = "emet-frontend")]` を付与する。
  これにより、`--no-default-features` でビルドした際は Emet 関連コードが 1 行もコンパイルされず、他ファイルから `emet` や `ast` への誤参照があれば即座にコンパイルエラーとなる。

### 3. 言語非依存エントリポイントと 2 段 CLI パイプライン

- [src/lib.rs](../../src/lib.rs) に `compile_frontend_core`、`compile_frontend_cores`、および `compile_mcore_json` を常時公開する（`--no-default-features` および `wasm32-wasip1` でも利用可能）。
- [src/main.rs](../../src/main.rs) の `mimoid compile` に `--input-format <auto|ast|mcore-ir>`（既定値 `auto`）を追加する。
  - `mcore-ir` 指定時は入力を `FrontendCoreModule` JSON として `compile_mcore_json` へ渡す。
  - `ast` 指定時（または `auto` で `"decls"` を検出した場合）は、`emet-frontend` 有効時のみ Emet AST として処理し、`emet-frontend` 無効時は終了コード `2` で明確に拒否する。
  - `auto` では先頭オブジェクトに `"schema_version"` キーがある場合に `mcore-ir`、`"decls"` がある場合に `ast` と判定し、両方欠落または競合時は非ゼロエラーとする。
- `mimoid lower-emet <ast.json|-> -o <out.mcore.json|-> [--source <file.emet>] [--parser <emet-parse>]` サブコマンド（`emet-frontend` 有効時）を追加し、Emet の前段変換とバックエンドを別プロセス（UNIX パイプ）で接続して実行および検査できるようにする。

## 実装しないこと

- `tests/poc_adr0002.rs` から `tests/mold_link_boundary_adr0010.rs` までの既存 8 テストファイルおよび `emetc` スクリプトの一斉変更または `compile_ast_json` の即座の削除。
- `frontends/emet/` としての物理別クレート化（本 ADR でモジュール境界と `mcore-ir v1` 契約および `--no-default-features` コンパイル分離を固めたうえで、Haskell や Scala フロントエンド接続段階または次期整理 ADR で必要に応じて外出しする）。
- `mcore-ir v1` のバイナリシリアライズ導入（初期契約は既存のゼロ依存 JSON パーサ上で確定させ、将来の高スループット要求時に別バージョンまたはバイナリ形式で拡張する）。
- GHC Core や `scalac` プラグイン本体の実装。

## 不変条件

- I1: [Cargo.toml](../../Cargo.toml) の `[dependencies]` セクションは空のまま維持され、`cargo check --workspace --locked --no-default-features --lib --bins` および `wasm32-wasip1` 向け `--no-default-features` チェックが通り、バックエンド本体が `src/emet/` と `ast` にコンパイル時依存しない。
- I2: `compile_mcore_json` および `mimoid compile --input-format mcore-ir` は、`schema_version == 1` の `FrontendCoreModule` JSON（独自 `FrontendCtor`、独自 `FrontendBuiltin`、`LetThunk`、`Handle`、`Assume`、`ValType` を含む）を `emet-frontend` 無効のビルドからでも全 7 ターゲットへコンパイルできる。
- I3: `schema_version != 1`、未知の `FrontendExpr` 変種、不正な `arity`、およびフォーマット不一致（`mcore-ir` 指定に `ast.json`、または `ast` 指定に `mcore-ir` JSON）に対して、パニックせず構造化エラーまたは終了コード `2`（デコードや検証のエラーは非ゼロ）で終了する。
- I4: Emet AST 入力（[examples/showcase.emet](../../examples/showcase.emet) 相当 AST、[benchmarks/workloads.json](../../benchmarks/workloads.json)、および [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json)）を従来の `mimoid compile` 経路で出力した結果と、`mimoid lower-emet` で得た `mcore-ir v1` JSON を `mimoid compile --input-format mcore-ir` へ渡して出力した結果は、全 7 ターゲットでバイト列が完全に一致する。
- I5: 既定機能（`default = ["emet-frontend"]`）のもとで既存の結合テスト 8 ファイル、CLI テスト、および [scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) が回帰なく通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `--no-default-features` でビルドした `mimoid` ライブラリと CLI（`wasm32-wasip1` 含む） | `src/emet/` を含まずコンパイル成功し、`mcore-ir v1` のコンパイルが通る | I1, I2 |
| Emet 依存のない自己宣言型 `FrontendCtor` と `FrontendBuiltin` を持つ `mcore-ir v1` JSON | `--no-default-features` のテストおよび CLI（`--input-format mcore-ir`）で全 7 ターゲット出力が成功する | I2 |
| `schema_version: 2`、未知式ノード、または `ast.json` に `--input-format mcore-ir` を指定 | パニックせず非ゼロ終了（CLI 指定矛盾は `2`）を返す | I3 |
| `--no-default-features` ビルドの `mimoid` へ `--input-format ast` または `lower-emet` を渡す | 終了コード `2` で明示拒否する | I3 |
| `workloads.json` と `cyclic_ones.json` を通常 `compile` と `lower-emet \| compile --input-format mcore-ir` で比較 | 全 7 ターゲットで出力 `artifact` がバイト一致し、既存全テストが通過する | I4, I5 |

## 受けいれ条件

- A1: `src/frontend_ir.rs` と `src/emet/` の分離、`default = ["emet-frontend"]` の追加、および `src/lib.rs` と `src/main.rs` への `mcore-ir v1` 入口追加を実装する。
- A2: `tests/frontend_core_ir_adr0011.rs` に `adr0011_i1_...` から `adr0011_i5_...` のテストを実装し、さらに `cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011` が成功する。
- A3: [scripts/build-compiler.sh](../../scripts/build-compiler.sh) でビルドした `mimoid` および `mimoid.wasm` を使い、`mimoid lower-emet` から `--input-format mcore-ir` への 2 段実行がネイティブ版と `mimoid.wasm` 版の両方で一致することを確認する。
- A4: 既定と `--no-default-features` の双方で `cargo fmt --all -- --check`、`cargo clippy`（`-D warnings`）、全 7 ターゲット `cargo check`、既定の `cargo test --workspace --locked --all-targets`、文書更新（[仕様書](../specifications.md) と `README`）、および `adr-guard` がすべて通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/frontend_core_ir_adr0011.rs` へ `adr0011_i1_...` から `adr0011_i5_...` を作成し、`compile_mcore_json` 未定義および `--input-format` 未対応による失敗を先に確かめる。
- **非 Emet 境界検証（`--no-default-features`）**: `tests/frontend_core_ir_adr0011.rs` 自体は `crate::ast` や `compile_ast_json` を使わないテスト群を分離するか `#[cfg(feature = "emet-frontend")]` で Emet 等価テストだけを保護し、`cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011` が Emet コードなしで直接走るようにする。
- **Emet 等価性と CLI 境界（I3–I5）**: 既定フィーチャ有効時のテストで `workloads.json`、`cyclic_ones.json`、および効果、型クラス、依存型を含むモジュールの 1 段実行と `lower-emet` 経由 2 段実行の全ターゲットバイト比較を行い、`wasm32-wasip1`（`mimoid.wasm`）上の `node:wasi` 実行でも `--input-format mcore-ir` が同一バイナリを返すことを実機確認する。

## トレードオフ

- **ビッグバン分離ではなく `emet-frontend` Feature と内部アダプタ化を先に行う理由**: いきなり別クレートや別リポへ切り出すと既存 8 テストファイル 55 件と全スクリプトの書き換えが一挙に発生し、検証のリスクとレビュー負荷が跳ね上がる。
  先に `mcore-ir v1` 契約と `--no-default-features` コンパイル境界を確立すれば、既存テストを 1 行も壊さずに Emet 非依存化をコンパイラ自身に検証させられ、将来の完全別クレート化も物理移動だけで済む。
- **公開入力 IR に `FrontendCoreModule` DTO を挟む理由**: 内部の `CoreProgram` を直接公開すると最適化パスの内部状態まで互換義務が生まれるため、安定境界として v1 スキーマを薄く分離する。

## 参考文献

- [Haskell と Scala の PoC 実装による接続方式の実測評価](../research/haskell-and-scala-poc-evaluation.md)
- [Haskell と Scala 3 の OSS ライブラリを用いたコンパイル検証](../research/oss-libraries-compilation-trial.md)
- [対象言語とバックエンド構成の調査](../research/target-languages-and-backend-architecture.md)
- [ADR 0002: Emet Wasm PoC コンパイラの統合仕様](0002-emet-wasm-poc.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0010: mold ライブラリ連携用のネイティブ専用リンク境界](0010-mold-native-link-boundary.md)
