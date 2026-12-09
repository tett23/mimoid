# ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤

Status: proposed

## 文脈

[ADR 0019](0019-general-letrec-and-updatable-thunks.md)、[ADR 0020](0020-float64-bitwise-and-string-primops.md)、および [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) によって、単一モジュール内では一般 `LetRec`・`Float64`・ビット・拡張文字列・可変セル/配列/バイト列・`While`・同期例外がすべて利用可能となった。
しかし、対象 6 言語（Haskell/GHC、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2）の公式コンパイラテストスイートや実 OSS ライブラリは、標準ライブラリ（`Prelude` / `Stdlib` / `std/core`）や複数パッケージにまたがるモジュール群をリンクして実行する必要がある。

既存の [src/lib.rs](../../src/lib.rs)（560–592 行）は `compile_frontend_cores` を持つものの、重複関数・衝突コンストラクタの検証や `MCOR` バイナリ単位の静的リンク API を欠き、CLI の [src/main.rs](../../src/main.rs) も単一入力ファイルしか受け付けない。
また、大規模標準モジュールをリンクした後に未到達の非公開関数（`is_pub == false`）がすべてコード生成へ残ると、Wasm とネイティブの出力サイズおよびコンパイル時間が膨らむ。

本 ADR は、`FrontendCoreModule` と `MCOR` バイナリの決定論的な静的リンク API・CLI サブコマンド、未到達非公開関数の木刈り込み、および 6 言語すべての実コンパイラ（Idris 2 を含む）から生成した公式テスト・OSS ライブラリコードの E2E コンパイル・リンク・実行検証の手順を定義する。

## 調査した事項

現行コードベースを精査し、次の一次事実を確認した。

- **マルチモジュールAPIの欠落と衝突未検査（[src/lib.rs](../../src/lib.rs) 540–592 行）**：`compile_mcore_binary` は単一 `&[u8]` のみを処理し、`compile_frontend_cores` は複数モジュールの `ctors` を上書き結合・`funcs` を単純連結するため、同名関数が複数モジュールにある場合も検証時に検出できずバックエンドのシンボル重複エラーまで遅延する。
- **CLI の入力制約（[src/main.rs](../../src/main.rs) 65–84 行および 240–314 行）**：`mimoid` CLI には `compile` と `lower-emet` のみがあり、複数 `.mcor` バイナリをリンクして 1 つの `.mcor` やターゲットバイナリへまとめる経路（`link` サブコマンドや複数モジュール指定フラグ）が存在しない。
- **未到達非公開関数の残存（[src/mcore.rs](../../src/mcore.rs) 326–339 行）**：`optimize_core_program` はハンドラ展開、既知クロージャ直接呼び出し、およびトランポリン化を行うが、複数モジュール結合後に不要となった非公開関数（`is_pub == false`）を到達可能性解析で取り除くパスを持たない。

## 実装すること

### 1. MCore モジュールおよび `MCOR` バイナリの静的リンク API と CLI（[src/lib.rs](../../src/lib.rs)、[src/main.rs](../../src/main.rs)）

- **`link_frontend_modules(&[FrontendCoreModule]) -> Result<FrontendCoreModule, CompileError>`**：
  - 空スライスは `CompileErrorKind::Validation` で拒否する。
  - 各モジュールの `validate()` を実行し、`ctors`・`builtins`・`host_effects`・`funcs` を決定論的な出現順で結合する。
  - 完全一致する `FrontendCtor`・`FrontendBuiltin`・`FrontendHostEffect`・`FrontendFunc`（同一ファイルへの共有プレリュード展開等）は冪等に重複除去する。
  - 同一名でタグ・アリティ・型・本体が異なる衝突（別定義の関数名衝突、タグ違いのコンストラクタ名衝突、シグネチャ違いのホストエフェクト衝突）は `CompileErrorKind::Validation` で即座に拒否する。
  - `schema_version` は入力モジュールの最大値（1 または 2）を引き継ぐ。
- **`link_mcore_binaries(&[&[u8]]) -> Result<Vec<u8>, CompileError>` と `compile_mcore_binaries(&[&[u8]], &CompileOptions) -> Result<CompileOutput, CompileError>`**：
  - 各バイト列を `parse_frontend_core_binary` で復号して `link_frontend_modules` で統合し、前者は連結済み `MCOR` バイナリを返し、後者はそのまま全ターゲットへコンパイルする。
- **CLI の拡張（[src/main.rs](../../src/main.rs)）**：
  - `mimoid link <in1.mcor> [<in2.mcor> ...] -o <out.mcor|->` サブコマンドを追加する。
  - `mimoid compile` に反復指定可能な `--link-mcor <path>` オプションを追加し、主入力の `MCOR` バイナリと連結してからターゲットバイナリを出力できるようにする。

### 2. 最適化有効時の未到達非公開関数の木刈り込み（[src/mcore.rs](../../src/mcore.rs)）

- `optimize_core_program`（`optimize == true` の場合）は、フェーズ 1 の各パス適用後に、公開関数（`is_pub == true`）、`"main"`、および `"mimoid_entry"` を起点とするコールグラフ・クロージャ・自由変数到達可能性を計算し、どこからも到達できない非公開関数（`is_pub == false`）を除去する（起点が 1 つも存在しないライブラリ／単体モジュールでは除去を行わない）。
- 最適化フラグオフ（`--no-opt` または `MeteringMode::Exact` で最適化無効時）および公開関数自体は一切削除しない。

### 3. 6 言語実コンパイラを用いた公式テスト・OSS ライブラリ E2E 検証

`mimoid` 本体のゼロ依存（`Cargo.toml` `[dependencies]` 空）および `--no-default-features` 互換を維持したまま、リポジトリ外の作業領域に 6 言語（GHC 9.14.1、Scala 3.5.1、OCaml 5.5.2、F# 8 / .NET 8.0、Koka 3.2.9、および Idris 2 0.8.0）のフロントエンド変換ドライバとランタイムテストハーネスを構築し、各言語の実コンパイラ出力（GHC Core、Scala TASTy/AST、OCaml Lambda IR、F# Quotations/AST、Koka `--showicore`、Idris 2 `--dumpcases` / Lifted IR）を `MCOR` へ変換し、`mimoid` で単一および複数モジュールリンク・Wasm32 実行・ARM64 ネイティブ実行まで通して本家実行結果との完全一致を確認する。
検証過程で発見した実コンパイラ生成 IR 由来の言語機構ギャップ（循環データ、相互再帰、標準演算、例外、配列・文字列プリミティブ等）は `mimoid` 側のテスト付き修正として解消する。

## 実装しないこと

- ELF/Mach-O リンカの汎用置換や動的シンボルテーブルの再配置機能は対象外とする（複数ネイティブ `.o`/`.a` の結合は既存の外部リンカ経路、または本 ADR の `MCOR` レベル静的リンクで扱う）。
- 6 言語それぞれのフロントエンドパーサ・型検査器を `mimoid` クレート本体へ取り込むことは行わない（[ADR 0011](0011-frontend-core-ir-boundary.md) および [ADR 0016](0016-binary-mcore-ir-and-crate-api.md) の境界を維持する）。

## 不変条件

| ID | 不変条件 | 確認観点 |
| --- | --- | --- |
| I1 | `link_frontend_modules` と `link_mcore_binaries` が複数モジュール（`v1`/`v2` 混在を含む）のクロスモジュール呼び出し・クロージャ捕捉・共有 ADT を正しく結合し、名前衝突を拒否する | Wasm32・ARM64・Linux x86_64 でクロスモジュールプログラムを実行して一致すること、異定義の関数・コンストラクタ衝突で `CompileErrorKind::Validation` を返すこと |
| I2 | `mimoid link` および `mimoid compile --link-mcor` が複数 `.mcor` 入力から単一成果物を決定論的に出力する | CLI 2 段階リンク（`link` -> `compile`）と `--link-mcor` 1 段階コンパイルの出力が実行結果および `AbiManifest` で一致すること |
| I3 | `optimize == true` の木刈り込みが未到達 `is_pub == false` 関数を除去しつつ、`is_pub == true` 関数と間接到達クロージャを 100% 保存する | 連結モジュールで未到達非公開関数が `mssa_ir` から消え、公開関数経由のクロージャ呼び出し・トランポリンが正答すること |
| I4 | `Cargo.toml` の `[dependencies]` が空のまま、`--no-default-features`・`c-abi`・既存性能予算（AArch64 `mem_insns <= 1160`）が保たれる | 既存全テストおよび予算テストが回帰なく成功すること |

## 受けいれ条件

- A1：`tests/multi_module_linking_adr0022.rs` に定義した不変条件 `I1`–`I3` のテストが全ターゲットで通過する。
- A2：6 言語（Haskell/GHC 9.14.1、Scala 3.5.1、OCaml 5.5.2、F# 8、Koka 3.2.9、Idris 2 0.8.0）それぞれの公式テストスイート由来プログラムと複数モジュール OSS ライブラリ題材が、実コンパイラ経由の `MCOR` 生成から `mimoid` による Wasm32・ARM64 実行まで本家コンパイラと一致した結果を返す。
- A3：`cargo test --all-features --locked`、`cargo test --no-default-features --locked`（対象統合テスト群）、`cargo check --no-default-features --features c-abi --locked`、および `adr-guard` 検証がすべて成功する。

## テスト設計

1. 複数モジュール結合と衝突検出（`adr0022_i1_module_linking_and_conflict_rejection`）：モジュール A（共有型・ヘルパ）、モジュール B（`v2` `Float64`/可変配列/例外を含む関数）、モジュール C（`is_pub` エントリ）を `link_frontend_modules` と `link_mcore_binaries` で結合し、Wasm32 と ARM64 で同一実行結果を得るとともに、異定義シンボル衝突が `CompileErrorKind::Validation` で弾かれることを検証する。
2. CLI 連結と未到達非公開関数除去（`adr0022_i2_i3_cli_link_and_dead_private_pruning`）：`mimoid link` と `mimoid compile --link-mcor` が同一実行結果を生むこと、`is_pub == false` の未到達関数が `optimize == true` で除去され、クロージャ捕捉経由で到達可能な非公開関数は保持されることを検証する。
3. 6 言語実コンパイラ E2E 検証：リポジトリ外の検証ハーネスで 6 言語すべての公式テストコードと OSS ライブラリコードを実行し、正答率と性能を検証・記録する。
