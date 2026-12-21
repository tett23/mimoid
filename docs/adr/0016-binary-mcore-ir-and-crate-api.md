# ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備

Status: accepted

## 文脈

[ADR 0011](0011-frontend-core-ir-boundary.md) により、言語非依存の入力契約 `mcore-ir v1`（`FrontendCoreModule`）と Emet 降下境界の分離が確定し、`mimoid` は OCaml 5、F# 8、および Koka 3.2.9 からの PoC 入力を受理できるようになった。
しかし、当時の設計では [src/json.rs](../../src/json.rs) を再利用して JSON テキスト表現だけで入力を受けており、外部プロセスとの受け渡しや中規模以上のモジュールにおいて JSON の生成と `JsonValue` 木の中間構築が不要なオーバーヘッドになっていた。

さらに、JSON とバイナリの両形式を並行維持すると、入力パーサ、シリアライザ、および CLI 判定ロジックが二重化し、本来 `--no-default-features`（非 Emet バックエンド単体）では不要であるはずの `src/json.rs` がコア依存として残り続ける。
あわせて、Rust 製フロントエンドからクレート API 経由で `FrontendCoreModule` を直接構築して渡す際も、`FrontendExpr` に必要な列挙型が内部モジュール（`crate::mcore` や `crate::builtins`）へ分散している。

したがって本 ADR では、**`mcore-ir` の表現形式として JSON テキストを破棄（廃止）** し、外部クレート依存ゼロのまま、決定論的バイナリ表現（`mcore-ir` バイナリ、`MCOR` 形式）と Rust クレート直接入力 API のみへ一本化する。
なお、Emet 構文木パーサ `peg-hs` の出力形式（`--input-format ast` / `compile_ast_json`）は Emet フロントエンド境界（`--features emet-frontend`）専用の入力としてそのまま維持し、`src/json.rs` も `emet-frontend` 配下へ隔離する。

## 調査した事項

現行 `main`（`11fbee4`）のソースコードとテスト群を調査し、次の 5 点を一次事実として確かめた。

- [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)（全 1,544 行）のうち、594–1544 行（約 950 行）が JSON パーサ `parse_frontend_core_json` と JSON ライター `to_json_string` の実装であり、これを取り除けば同ファイルは DTO 定義と `lower_frontend_core` の検証・変換のみに単純化できる。
- [src/json.rs](../../src/json.rs) の `parse_json` と `JsonValue` を参照しているのは、[src/emet/ast.rs](../../src/emet/ast.rs)（263 行）、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)（4 行）、および [src/main.rs](../../src/main.rs)（1 行）の 3 箇所だけである。そのため、`mcore-ir` JSON を廃止すれば `--no-default-features` ビルドから `src/json.rs` 自体を完全に切り離せる。
- [src/mcore.rs](../../src/mcore.rs)（8–53 行）および [src/builtins.rs](../../src/builtins.rs)（3–29 行）には `FrontendCoreModule` 構築に必須の `Purity`、`CycleMode`、`HandlerKind`、`PrimOp`、`ConstraintPred`、`ValType`、および `BuiltinKind` が定義されているが、[src/lib.rs](../../src/lib.rs)（19–22 行）でクレート直下に再エクスポートされているのは `ValType`、`OptimizationStats`、`NativeCodeMetrics`、および `TailCallMode` のみである。
- [src/lib.rs](../../src/lib.rs)（170–212 行）の公開コンパイル入口は `compile_mcore_json(&str, _)`、`compile_frontend_core(&FrontendCoreModule, _)`、および `compile_frontend_cores(&[FrontendCoreModule], _)` であり、バイト列 `&[u8]` を受け取る入口が存在しない。
- [src/main.rs](../../src/main.rs)（32–51 行、84–195 行、197–420 行）では、`InputFormat`（`Auto | Ast | McoreIr`）が UTF-8 文字列読み込みと `parse_json` を前提としており、`lower-emet` も JSON 出力のみを行っている。また、[tests/frontend_core_ir_adr0011.rs](../../tests/frontend_core_ir_adr0011.rs) から [tests/closure_and_ctor_unboxing_adr0015.rs](../../tests/closure_and_ctor_unboxing_adr0015.rs) までの 5 テストファイルが `compile_mcore_json` または `to_json_string` を使用している。

## 実装すること

本 ADR では、外部依存ゼロと第 1 級ターゲット 7 環境の互換性を保ったまま、以下の 4 点を実装する。

### 1. 決定論的バイナリ形式 `mcore-ir`（`MCOR`）の導入（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）

`FrontendCoreModule` の唯一の直列化表現として、バイナリ形式（`MCORE_BIN_MAGIC = b"MCOR"`、`MCORE_IR_SCHEMA_VERSION = 1`）を定義し、`FrontendCoreModule::to_binary_bytes(&self) -> Vec<u8>`、および `parse_frontend_core_binary(bytes: &[u8]) -> Result<FrontendCoreModule, String>`（併せて `FrontendCoreModule::from_binary_bytes`）を実装する。

| 領域 | 配置と符号化 | 検証ルールとエラー処理 |
| --- | --- | --- |
| ヘッダ（8 バイト） | マジック `b"MCOR"`（4B）、`version: u16` LE（`self.schema_version`、値 `1`）、`flags: u16` LE（`0`） | マジック不一致、`version != 1`、`flags != 0` は構造化エラー |
| 文字列テーブル | `count: uleb128` に続き `count` 個の `[len: uleb128, utf8_bytes...]` | 境界超過または不正 UTF-8 で即エラー（エンコード時に重複排除） |
| モジュールメタと宣言 | `source_lang`（0/1 + `str_id`）、`ctors`、`builtins`、`funcs` | `ValType`（0..=3）、`BuiltinKind`（0..=1）、`field_names.len() != field_types.len()` を検査 |
| 関数と式木（23 変種） | 各種 `uleb128`、識別子は `str_id: uleb128`、`IntLit` は ZigZag `uleb128`、`FrontendExpr` はタグ `0..=22` | 未知タグ、範囲外 `str_id`、式深度上限 `4096` 超過、EOF 不足または余剰バイト残存で即エラー |

整数符号化には unsigned LEB128（符号付き `i64` は ZigZag 変換後の unsigned LEB128）を用い、識別子、型名、および文字列リテラルはヘッダ直後の文字列テーブルへのインデックス参照として重複を排除する。
さらに、`lower_frontend_core` の前段検証規則を `FrontendCoreModule::validate(&self) -> Result<(), String>` として公開する。

### 2. `mcore-ir` JSON の破棄と `src/json.rs` の Emet 専用隔離

- [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) から `parse_frontend_core_json`、`FrontendCoreModule::to_json_string`、および JSON 専用の変換ヘルパ（594–1544 行）を削除する。
- [src/lib.rs](../../src/lib.rs) から `compile_mcore_json` を削除し、`pub mod json;` に `#[cfg(feature = "emet-frontend")]` を付与する。これにより `--no-default-features` ビルドでは JSON パーサコードが一切コンパイルされない。
- [tests/frontend_core_ir_adr0011.rs](../../tests/frontend_core_ir_adr0011.rs) から [tests/closure_and_ctor_unboxing_adr0015.rs](../../tests/closure_and_ctor_unboxing_adr0015.rs) の `compile_mcore_json` と `to_json_string` 呼び出しを `compile_mcore_binary`、`to_binary_bytes`、および `compile_frontend_core` へ移行し、採択・実装時に [ADR 0011](0011-frontend-core-ir-boundary.md) の JSON 契約部分（`superseded` 記録）を本 ADR へ置換する。

### 3. Rust クレート直接入力 API の整備（[src/lib.rs](../../src/lib.rs) と [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）

- [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) で `FrontendValType`（既存）、`BuiltinKind`、`Purity`、`CycleMode`、`HandlerKind`、`PrimOp`、および `ConstraintPred` を `pub use` として再エクスポートし、外部 Rust クレートが `crate::mcore` と `crate::builtins` へ依存せず `FrontendCoreModule` と `FrontendExpr` を直接構築できるようにする。
- [src/lib.rs](../../src/lib.rs) に `compile_mcore_binary(bytes: &[u8], opts: &CompileOptions) -> Result<CompileOutput, CompileError>` を追加し、既存の `compile_frontend_core` と `compile_frontend_cores` とともにクレートの正規入口として提供する。いずれも `--no-default-features` および `wasm32-wasip1` で動作する。

### 4. CLI のバイナリ `mcore-ir` 一本化（[src/main.rs](../../src/main.rs)）

- `mimoid compile` の入力読み込みを `read_input_bytes`（`fs::read` および `io::stdin().read_to_end`）へ変更する。
- `--input-format <auto|ast|mcore-ir>` の意味をバイナリ中心に整理する。
  - `--input-format mcore-ir` は `MCOR` バイナリのみを受け付け、JSON テキスト（廃止済み `mcore-ir` JSON を含む）など `b"MCOR"` で始まらない入力は終了コード `2` で明確に拒否する。また、`--source` または `--parser` との併用も終了コード `2` で拒否する。
  - `--input-format auto` は先頭 4 バイトが `b"MCOR"` であれば `McoreIr`（`compile_mcore_binary`）へ進む。`b"MCOR"` 以外の場合、`--no-default-features` ビルドでは終了コード `2` で拒否し、`emet-frontend` 有効時のみ UTF-8 JSON（Emet AST）として判定する。Emet AST 判定で `"schema_version"` を持ち `"decls"` を持たない入力が来た場合も、廃止済み `mcore-ir` JSON である旨を示して終了コード `2` で拒否する。
- `mimoid lower-emet` の出力を `FrontendCoreModule::to_binary_bytes()` のみに変更し、ファイル（`-o <out.mcore>`）または標準出力（`-o -`）へ `MCOR` バイナリを書き出す。

## 実装しないこと

- `FrontendCoreModule` の意味論的構造および表現可能ノード集合（全 23 種の `FrontendExpr` 等）の拡張（`ExactInt`、`MutCell`、およびミュータブル循環等の新構文追加は別 ADR で扱う）。
- `mcore-ir` JSON フォーマットの後方互換維持や変換シムの残置。
- `bincode`、`postcard`、`serde` 等を含む外部クレートの `Cargo.toml` への追加。
- 最適化後の内部表現 `CoreProgram`（[src/mcore.rs](../../src/mcore.rs)）の直接受け入れ（検証境界を `FrontendCoreModule` と `lower_frontend_core` に一本化する）。

## 不変条件

- I1: 任意の妥当な `FrontendCoreModule`（空モジュール、Emet の [benchmarks/workloads.json](../../benchmarks/workloads.json) と [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json) を降下したもの、および全 23 種の `FrontendExpr` を含む構成）に対し、`parse_frontend_core_binary(&module.to_binary_bytes())` は元の `module` と構造的に一致し、`compile_frontend_core`、`compile_frontend_cores`、および `compile_mcore_binary` の出力 `artifact` バイト列は全 7 ターゲットで完全に一致する。
- I2: [Cargo.toml](../../Cargo.toml) の `[dependencies]` セクションは空のまま維持され、`--no-default-features` ビルド（`wasm32-wasip1` を含む）には `src/json.rs` と `src/emet/` が一切含まれず、`mimoid::frontend_ir` の公開型だけで `FrontendCoreModule` を直接構築して `compile_frontend_core`、`compile_frontend_cores`、および `compile_mcore_binary` を全 7 ターゲットで実行できる。
- I3: Emet AST 入力（[benchmarks/workloads.json](../../benchmarks/workloads.json) および [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json)）を通常の `mimoid compile` で出力したバイナリと、`mimoid lower-emet` の出力（`MCOR` バイナリ）を `mimoid compile - --input-format auto`（および `--input-format mcore-ir`）へパイプして出力したバイナリは、ネイティブ版および `mimoid.wasm` 版の双方かつ全 7 ターゲットでバイト列が完全に一致する。
- I4: 不正マジックバイト、未対応 `version`（`0` や `2`）、非ゼロ `flags`、途中切れ EOF、未消費末尾バイト、範囲外 `str_id`、不正 UTF-8 文字列テーブル、未知タグ、または式ネスト深度上限超過（`4096` 超）のバイト列に対し、`parse_frontend_core_binary` と `compile_mcore_binary` および CLI はパニックせず構造化エラー（CLI は非ゼロ終了）を返す。
- I5: 廃止済み `mcore-ir` JSON（`{"schema_version": 1, ...}`）を CLI（`--input-format auto` / `mcore-ir` / `ast` のいずれか）へ渡した場合、`--input-format mcore-ir` に `MCOR` 以外を渡した場合、`--input-format mcore-ir` に `--source` または `--parser` を併用した場合、および `--no-default-features` ビルドで `MCOR` 以外の入力や `lower-emet` を実行した場合は、いずれも終了コード `2` で拒否される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空 `FrontendCoreModule`（関数およびコンストラクタ 0 件）のバイナリ符号化と直接構築 | 往復復号が一致し、全 7 ターゲットでコンパイル成功する | I1, I2 |
| `workloads.json` と `cyclic_ones.json`、および全 23 種 `FrontendExpr` の直接構築対バイナリ対 2 段 CLI | 直接 API、バイナリ API、および `lower-emet \| compile` の全 7 ターゲット `artifact` がバイト一致する | I1, I3 |
| 式ネスト深度がちょうど `4096` のバイナリ列と `4097` のバイナリ列 | `4096` は復号成功し、`4097` はパニックせず深度超過エラーを返す | I4 |
| `version = 0` や `2`、`flags = 1`、末尾 1 バイト欠損、余剰 1 バイト、および不正 UTF-8 バイト列 | いずれもパニックせず構造化エラー（CLI は非ゼロ終了）を返す | I4 |
| 廃止済み JSON `{"schema_version": 1, ...}`、`--input-format mcore-ir` への非 `MCOR`、feature 無効時の `ast` や `lower-emet` | いずれも終了コード `2` で拒否される | I5 |

## 受けいれ条件

- A1: [src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) への `mcore-ir` バイナリ実装と JSON 削除、[src/lib.rs](../../src/lib.rs) の `json` 隔離と `compile_mcore_json` 削除および `compile_mcore_binary` 追加、ならびに [src/main.rs](../../src/main.rs) のバイナリ一本化を実装する。
- A2: [tests/frontend_core_ir_adr0011.rs](../../tests/frontend_core_ir_adr0011.rs) から [tests/closure_and_ctor_unboxing_adr0015.rs](../../tests/closure_and_ctor_unboxing_adr0015.rs) の JSON 呼び出しを直接 API とバイナリ API へ移行し、さらに `tests/binary_mcore_and_crate_api_adr0016.rs` に `adr0016_i1_...` から `adr0016_i5_...` のテストを実装して既定と `--no-default-features` の双方で全件成功する。
- A3: [scripts/build-compiler.sh](../../scripts/build-compiler.sh) でビルドした `mimoid` および `mimoid.wasm` の両方で、`lower-emet` から `compile - --input-format auto` へのバイナリ 2 段パイプラインが正常終了し、1 段実行とバイト一致する。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、全 7 ターゲット（`--no-default-features` 含む）の `cargo check`、全テストスイート、[仕様書](../specifications.md) および `README` の更新、[ADR 0011](0011-frontend-core-ir-boundary.md) の置換記録（`superseded`）、および `adr-guard` 検査が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/binary_mcore_and_crate_api_adr0016.rs` へ `adr0016_i1_...` から `adr0016_i5_...` のテストを作成し、未定義シンボルと JSON 残存による失敗を先に確かめる。
- **非 Emet かつ非 JSON の境界検証（I2）**: `--no-default-features` 有効状態で `mimoid::frontend_ir` の再エクスポート型だけで `FrontendCoreModule`（`Let`、`Prim`、`MakeCon`、`Case`、`Handle`、`Perform`、`Resume` 等）を構築し、`compile_frontend_core`、`compile_frontend_cores`、および `compile_mcore_binary` が動作し、`mimoid::json` が存在しない（`#[cfg(feature = "emet-frontend")]`）境界を保つことを確認する。
- **堅牢性と廃止 JSON 拒否（I4, I5）**: 式深度 `4096`（成功）と `4097`（エラー）、不正ヘッダ、1 バイト欠損、1 バイト余剰、範囲外 `str_id`、不正 UTF-8 列、および廃止済み `mcore-ir` JSON（`{"schema_version": 1, ...}`）の終了コード `2` 拒否をサブプロセス実行で網羅する。
- **Emet と WASI の実機検証（A3）**: [benchmarks/workloads.json](../../benchmarks/workloads.json) と [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json) を `mimoid lower-emet` で `MCOR` バイナリへ変換し、ネイティブ版 `mimoid` と `mimoid.wasm`（`node:wasi`）へパイプして 1 段実行との全ターゲットバイト一致を確認する。

## トレードオフ

- **JSON 形式を廃止してバイナリ + クレート直接 API に一本化する理由**: JSON とバイナリの両方を維持すると二重実装、テスト、および CLI 判定の複雑さが残る上、`--no-default-features` の純粋バックエンドにも `src/json.rs` を抱え続けることになる。バイナリと Rust API だけに絞ることで `src/frontend_ir.rs` から約 950 行の JSON コードを削ぎ落とし、バックエンド単体から JSON 依存を完全に排除できる。デバッグ時の可視化は既存の `--dump-mcore` と `--dump-mssa` の人間可読表示で代替する。
- **`--input-format mcore-ir` のフラグ名を引き継ぎ、Emet AST JSON は残す理由**: CLI の `--input-format` 語彙は `mcore-ir` のまま表現だけをバイナリに統一する方が単純である。一方、`peg-hs` が生成する `ast.json` は外部パーサが依存するフロントエンド固有フォーマットであるため `emet-frontend` 機能の内側へ留め、バックエンド境界とは分離する。
- **`CoreProgram` 直接受け入れではなく `FrontendCoreModule` + `compile_frontend_core` を維持する理由**: [src/mcore.rs](../../src/mcore.rs) の内部表現は最適化パスの進化とともに頻繁に変わるため、クレート公開契約は型再エクスポートを備えた `FrontendCoreModule` に固定し、検証境界を 1 箇所に保つ方が安全性と保守性が高い。

## 参考文献

- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0011: フロントエンド非依存 mCore 入力契約（mcore-ir v1）と Emet 降下境界の分離](0011-frontend-core-ir-boundary.md)
- [バックエンド仕様案](../research/backend-specification-draft.md)
