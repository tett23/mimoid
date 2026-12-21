# ADR 0026: 独立ファジングクレート（`fuzz/`）によるカバレッジ駆動ファジングと入力検証ハードニング

Status: accepted

## 文脈

`mimoid` は外部プロセスや非 Rust ホスト（[ADR 0018](0018-host-effects-metering-and-embed-abi.md)）および複数言語フロントエンド（[ADR 0023](0023-peghs-libpeghs-language-frontends.md)）から、信頼できない、あるいは複雑な任意入力を受け取るコンパイラバックエンドへと成長した。主な外部入力境界は、`MCOR` v1/v2 バイナリ（[ADR 0016](0016-binary-mcore-ir-and-crate-api.md)、[ADR 0018](0018-host-effects-metering-and-embed-abi.md)）、複数 `MCOR` モジュールの静的リンク結合（[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md)）、Emet AST JSON（`emet-frontend` 機能）、C ABI エントリポイント（`c-abi` 機能）、および `languages/` 配下の 6 言語フロントエンドソースである。

現状の検証は手書きの単体・統合テストおよび E2E スイートに依存しており、異常バイト列、予期しない IR 式構造の組み合わせ、深い JSON ネスト、あるいは複数モジュール結合と最適化パス（`mcore` → `mssa` → Wasm/Native/Component）を跨ぐエッジケースを連続的に探索する仕組みがない。一方で、本体 [Cargo.toml](../../Cargo.toml) の `[dependencies]` 空制約（[ADR 0011](0011-frontend-core-ir-boundary.md)、[ADR 0016](0016-binary-mcore-ir-and-crate-api.md)）と通常 CI の 300 秒予算（[ADR 0001](0001-ci-docs-only-and-time-budget.md)、[ADR 0025](0025-per-language-independent-ci-filtering.md)）は厳守しなければならない。

本 ADR は、ルートパッケージを汚染しない独立パッケージ `fuzz/` に `cargo-fuzz`（`libfuzzer-sys`）ファズターゲット群とシード／クラッシュ回帰テストを設計し、合わせて事前調査で判明した JSON パーサの再帰深さ制限などの入力検証ハードニングおよび通常 CI 境界との分離を定める。

## 調査した事項

手元のリポジトリコードおよびツールチェインを直接調査し、次の一次事実を確認した。

1. **ツールチェインとパッケージ境界**：手元環境には `cargo-fuzz 0.13.2` と `nightly-aarch64-apple-darwin` が利用可能である。また [Cargo.toml](../../Cargo.toml) は `[dependencies]` が空の単一 `[package]` であり、[linker/Cargo.toml](../../linker/Cargo.toml)（[ADR 0010](0010-mold-native-link-boundary.md)）の独立パッケージ分離および `languages/*/Cargo.toml`（[ADR 0023](0023-peghs-libpeghs-language-frontends.md)）の `[workspace]` 宣言付き分離と同様に、`fuzz/` を独立パッケージとして切り離すことで本体の依存ゼロ制約と `--no-default-features` 互換を維持できる。
2. **`MCOR` バイナリデコーダの境界（[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）**：`parse_frontend_core_binary` はマジック `MCOR`・`schema_version`（1/2）・`flags` を検査し、`BinaryCursor::read_count`（`n > self.remaining()` 拒否）、`MAX_EXACT_INT_WORDS`（`64`）、および `decode_expr` の反復フレーム＋`MCORE_MAX_EXPR_DEPTH`（`4096`）を実装済みである。しかし、デコード成功後に `compile_frontend_core`／`compile_mcore_binaries` へ進んだ際の全パイプラインの非パニック網羅は構造化探索が未実施である。
3. **JSON パーサの無制限再帰（[src/json.rs](../../src/json.rs)）**：`parse_json` は `parse_value` → `parse_array`／`parse_object` → `parse_value` の直接再帰下降で実装されており、ネスト深さの上限検査を持たない。深い `[` や `{` の連続入力は `Result::Err(JsonError)` を返す前に呼び出しスタックを消費してスタックオーバーフローを起こしうる。
4. **C ABI と 6 言語フロントエンドの境界**：[src/c_abi.rs](../../src/c_abi.rs) の `mimoid_compile_mcore` / `mimoid_free_result` は生バイトスライスと `MimoidCompileOptions` の数値コード・C 文字列ポインタを解釈する。また [languages/common/src/peghs.rs](../../languages/common/src/peghs.rs) の `PeghsGrammar::parse_cst` および `PeghsGrammar::parse_raw_json_bytes` は任意入力を `libpeghs`（GHC RTS 内蔵）へ渡して `Result<CstOutput, String>`（または生 JSON バイト列）を返し、各言語クレートのローワーがこれを受け取る。
5. **現行 CI パス分類（[scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh)）**：現行の `needs-build.sh` は `docs/`、`languages/`、特定スクリプト以外のディレクトリ配下ファイルをすべて `*/*)` で `need_root=true` へ分類するため、`fuzz/` を追加しただけでは `fuzz/` 配下のコーパスやハーネス変更時にルート `rust` ビルドが発火する。

## 実装すること

### 1. 独立ファジングパッケージ（`fuzz/`）と補助スクリプト（`scripts/fuzz.sh`）

- ルート [Cargo.toml](../../Cargo.toml) とは独立した `fuzz/Cargo.toml`（空の `[workspace]` 節と `[package]` を持ち、ルートパッケージに依存ゼロ制約を課さずに `mimoid = { path = "..", features = ["emet-frontend", "c-abi"] }`、`libfuzzer-sys`、および構造化入力用の `arbitrary` を参照する）を作成する。
- [.gitignore](../../.gitignore) に `fuzz/target/`、`fuzz/artifacts/`、および自動生成された大容量コーパスディレクトリ（例：`fuzz/corpus/` 配下の生成物）を除外するよう追記し、リポジトリには最小限の代表シードとクラッシュ回帰テストのみを残す。
- `scripts/fuzz.sh` を追加し、全ターゲットの `cargo +nightly fuzz build`、単一／全ターゲットの短時間スモーク実行（例：`sh scripts/fuzz.sh --smoke <seconds>`）、および発見クラッシュの再現実行を統一手順で行えるようにする。
- [scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh) に `fuzz/?*)` 分岐を追加し、`fuzz/` 配下のみを変更した場合は `need_root=false` かつ `languages=[]` を返すよう分類する（`src/` や `tests/` との同時変更時のみ `need_root=true` となる）。これにより、`fuzz/` 変更時に無関係な通常 `rust` ビルド（7 ターゲット検査含む）および 6 言語ビルドが発火しないようにし、長時間の `cargo +nightly fuzz run` 自体も通常 PR CI（300 秒予算）へは含めない。

### 2. ファズターゲットの分割と安全契約

| ターゲット名 | 入力境界 | 呼び出し対象 | 検査する安全性質 |
| --- | --- | --- | --- |
| `fuzz_mcore_binary` | 任意 `&[u8]`（先頭バイトをターゲット・オプション選択へ使用可） | `parse_frontend_core_binary`、`compile_mcore_binary`（全 7 ターゲット・`EmitKind`・`CompileOptions::for_embedding` を含む） | パニックなし、無制限メモリ確保なし、不正入力には `Err` で終了すること |
| `fuzz_mcore_structured` | `arbitrary` による構造化生成モジュール（1〜複数 `FrontendCoreModule`） | `compile_frontend_core`、`link_frontend_modules`、`compile_frontend_cores` | 最適化・MSSA・トランポリン・コード生成でパニックせず、`Ok` 時の Wasm 出力が先頭マジック `\0asm\x01\0\0\0` 等の最小妥当性条件を満たすこと |
| `fuzz_json_and_emet_ast` | 任意 `&[u8]`／`&str` 入力 | `mimoid::json::parse_json`、`mimoid::compile_ast_json` | スタックオーバーフロー・パニックなし、不正構文・不正エスケープ・深さ超過・不正 AST に `Err` を返すこと |
| `fuzz_c_abi` | 任意バイト列とファズ選択した数値オプション（`target`、`emit`、`optimize`、`metering`、`step_limit`、`depth_limit`、`heap_limit`、`trap_mode`、`host_dispatch`） | `mimoid_compile_mcore`、`mimoid_free_result` | 有効ポインタ境界下でパニック・リーク・不正解放を起こさず終了すること（C 文字列 NUL 終端をファズ側で保証） |

`languages/` 配下の 6 言語フロントエンド（`libpeghs` 依存）については、コアの `fuzz/` に GHC ランタイムや動的ライブラリパス依存を持ち込まないため、コアとは別の言語別スモーク／ファズ手順（または `languages/common` 配下の任意ターゲット）として分離し、本段階ではコア境界 4 ターゲットを先行実装する。

### 3. 本体パーサ・コンパイラの入力ハードニングとクラッシュ回帰定着

- **JSON パーサの深さ上限追加（[src/json.rs](../../src/json.rs)）**：`pub const JSON_MAX_DEPTH: usize = 512;` を定義し、`parse_json` の `parse_value` / `parse_array` / `parse_object` に現在のネスト深さ `depth` を追跡させる。トップレベル値の開始を `depth = 0` とし、`parse_array` / `parse_object` に突入して `[` または `{` を開くたびに `next_depth = depth + 1` を算出して `next_depth > JSON_MAX_DEPTH` なら要素解析前に即時 `Err(JsonError)` を返す（したがって 512 重ネストの `[...[0]...]` および空配列・空オブジェクト `[...[]...]` は `512 <= 512` として受理し、513 重ネストは空・非空ともに `513 > 512` として `Err(JsonError)` を返す）。
- **クラッシュ回帰テストの固定（`tests/fuzz_regression_adr0026.rs`）**：ファジング中に見つかったパニック、境界外参照、または深さ超過ケースは、最小化したリプロデューサをルート `tests/` の決定論的統合テスト（外部クレート依存ゼロ）として登録してから修正し、`cargo test` で恒久的に検証する。Feature 依存の回帰ケースは `#[cfg(feature = "emet-frontend")]` および `#[cfg(feature = "c-abi")]` で適切にゲートし、`--no-default-features`・既定 feature・`--all-features` のすべてでコンパイル・検証できるようにする。

## 実装しないこと

- ルート [Cargo.toml](../../Cargo.toml) の `[dependencies]` または `[dev-dependencies]` へ `libfuzzer-sys` や `arbitrary` を追加すること。
- GitHub Actions の通常 PR CI（300 秒予算）へ数十分以上の連続ファジングジョブを組み込むこと（連続ファジングはローカル実行または独立した夜間・手動ワークフローの範囲とし、通常 PR CI では決定論的回帰テストのみ実行する）。
- ファジングで生成された `Ok` ネイティブバイナリをすべて実機実行して出力正当性まで比較すること（本 ADR の構造化ファズは非パニックとヘッダ等の構造的妥当性までを対象とする）。

## 不変条件

- I1: `fuzz/` クレートの追加後も、ルートの [Cargo.toml](../../Cargo.toml) は `[dependencies]` が空のまま保たれ、既存ビルド・`--no-default-features`・`--features c-abi`・`--all-features` のいずれも `fuzz/` 依存を引き込まずに通過する。
- I2: `parse_json`（[src/json.rs](../../src/json.rs)）は `depth <= JSON_MAX_DEPTH`（`512`）の妥当な JSON 配列・オブジェクトを受理して `depth > JSON_MAX_DEPTH` のネスト入力にはスタックオーバーフローを起こさず `Err(JsonError)` を返し、`compile_ast_json`（[src/lib.rs](../../src/lib.rs)）も深いネストや任意不正入力に対してパニックせず `Err(CompileError)` を返す。
- I3: `fuzz_mcore_binary` および `fuzz_c_abi` のシード入力・回帰ケースを含む任意の不正バイト列に対し、`parse_frontend_core_binary`・`compile_mcore_binary`・`mimoid_compile_mcore` はパニックせずに `Ok` または構造化された `Err`（`mimoid_free_result` で安全解放可能）を返す。
- I4: `fuzz_mcore_structured` が生成する正当構造範囲（単体および複数モジュールリンク）に対して、全 7 ターゲットへのコンパイルがパニックせずに終了し、競合するモジュール結合は `Err(CompileError)`（`CompileErrorKind::Validation`）を返す。
- I5: [scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh) は `fuzz/` 配下のみの変更に対してルート `build=false`・`languages=[]` を返し、`src/` や `tests/` との混合変更時は `build=true`（未変更の `languages` は含めない）を返す。

| 入力・条件 | 期待される振る舞い | 不変条件 |
| --- | --- | --- |
| 空バイト列 `[]` および `"MCOR"` 不正ヘッダ | `Decode` 系エラー（非ゼロ／`Err`）を返しパニックしない | I3 |
| 巨大な要素数・文字列長を偽装した `MCOR`（例：`str_count` が残バイト数を超過） | `BinaryCursor::read_count` が即時 `Err` を返し OOM 確保しない | I3 |
| ネスト深さが `JSON_MAX_DEPTH`（`512`）ちょうどの JSON 配列・オブジェクト | `parse_json` が正常に `Ok` を返す（`compile_ast_json` は AST 検証エラー `Err` を返す） | I2 |
| ネスト深さが `JSON_MAX_DEPTH + 1`（`513`）の JSON 配列・オブジェクト | `parse_json` および `compile_ast_json` がスタックオーバーフローせず `Err` を返す | I2 |
| C ABI の `MimoidCompileOptions` に未知の数値コードや `mcore_len = 0` を渡す | `status = 1`・解放可能な `error_msg` を返し安全に解放できる | I3 |
| 複数 `FrontendCoreModule` の不整合リンク・正当リンクのランダム組み合わせ | パニックせず競合は `Err(Validation)`、整合時は全 7 ターゲットのコンパイルが非パニックで終了する | I4 |
| ルートから `--no-default-features`・既定・`--all-features` でテスト実行 | `fuzz/` の依存を一切引かず全対象テストが通過する | I1 |
| `scripts/ci/needs-build.sh` に `fuzz/fuzz_targets/a.rs` のみ／`src/json.rs` との混合を入力 | 単独時は `build=false`, `languages=[]`、混合時は `build=true`, `languages=[]` を返す | I5 |

## 受けいれ条件

- A1：`fuzz/Cargo.toml` と 4 つのファズターゲット（`fuzz_mcore_binary`、`fuzz_mcore_structured`、`fuzz_json_and_emet_ast`、`fuzz_c_abi`）が `cargo +nightly fuzz build` でビルドでき、`sh scripts/fuzz.sh --smoke 5` で全ターゲットがパニックなしで短時間実行を完走する。
- A2：ルート `tests/fuzz_regression_adr0026.rs` の `adr0026_i1_`〜`adr0026_i4_` テスト（`Cargo.toml` 境界、JSON 深さ `512`/`513` 境界、悪意ある `MCOR`・`c-abi` 境界、構造化リンク衝突・非パニック回帰）が `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011 --test binary_mcore_and_crate_api_adr0016 --test fuzz_regression_adr0026` で通過する。
- A3：ルート `Cargo.toml` の `[dependencies]` が空のままであり、`scripts/ci/test.sh` の `ADR 0026 I5:` ケース、`scripts/ci/docs-refs.sh`、および通常 CI（300 秒予算）に回帰がない。

## テスト設計

- ルート統合テスト `tests/fuzz_regression_adr0026.rs` に次の決定論的テストを配置する。
  - `adr0026_i1_cargo_boundary_and_empty_deps`: ルートの `Cargo.toml` に外部 `[dependencies]` が存在しないことを検証する（`--no-default-features`／`--all-features` 双方の実行で確認）。
  - `adr0026_i2_json_depth_boundary_at_limit_and_overflow`: `pub mod json` および `compile_ast_json` の境界に合わせてテスト全体を `#[cfg(feature = "emet-frontend")]` でゲートし、`JSON_MAX_DEPTH`（`512`）ちょうどの配列・オブジェクトおよび空ネストを `parse_json` が `Ok` とし、`JSON_MAX_DEPTH + 1`（`513`）のネストに対しては `parse_json` が `Err(JsonError)`・`compile_ast_json` がパニックせず `Err(CompileError)` を返すことを検証する。
  - `adr0026_i3_malformed_mcor_count_and_c_abi_errors_no_panic`: 空・不正マジック・残バイト超過カウントに対して `parse_frontend_core_binary` / `compile_mcore_binary` が非パニックで `Err` を返すことを検証し、合わせて `#[cfg(feature = "c-abi")]` 下で無効 `MimoidCompileOptions` コードと `mcore_len = 0` に対する `mimoid_compile_mcore` / `mimoid_free_result` の安全終了を検証する。
  - `adr0026_i4_structured_multi_module_regression_cases`: ファジングで採取した最小リプロデューサ（および代表的複雑構造）を全 7 ターゲットへコンパイルしてパニックしないこと、ならびに同名関数・コンストラクタが衝突する複数 `FrontendCoreModule` で `link_frontend_modules` が `Err(e)`（`e.kind == CompileErrorKind::Validation`）を返すことを検証する。
- CI 分類スクリプトテスト（[scripts/ci/test.sh](../../scripts/ci/test.sh)）：`ADR 0026 I5:` ケースを追加し、`fuzz/` のみの変更で `needs-build.sh` が `false` かつ `--languages` が `[]` となること、`src/json.rs` との混合変更で `true` かつ `[]` となることを検証する。
- 独立ファジングスモーク確認（手作業・補助スクリプト実行）：`sh scripts/fuzz.sh --smoke 5` により 4 ターゲットすべてを `libFuzzer` で実行し、初期コーパス上でクラッシュ・リーク・サニタイザエラーが出ないことを確認する。

## トレードオフ

- `fuzz/` を独立パッケージとして切り離したため、`fuzz/Cargo.lock` の維持と `nightly` ツールチェインでの別ビルドが必要になるが、本体 `Cargo.toml` のゼロ外部依存契約と `c-abi`/`--no-default-features`/300 秒 CI 予算を一切損なわずに `libFuzzer` + ASan/UBSan と `arbitrary` を活用できる利点を優先した。
- 6 言語フロントエンド（`languages/*`）のファズは `libpeghs` 動的リンクと GHC RTS 初期化を要するため第一段階の対象から外し、まずは共有コア境界 4 ターゲットの堅牢化に集中する段階設計とした。

## 参考文献

- [ADR 0010: `mold` ネイティブリンク境界の独立クレート分離](0010-mold-native-link-boundary.md)
- [ADR 0011: フロントエンドと `mcore` IR 境界の確立およびゼロ依存維持](0011-frontend-core-ir-boundary.md)
- [ADR 0016: バイナリ `mcore-ir v1` 契約とゼロ依存クレート API](0016-binary-mcore-ir-and-crate-api.md)
- [ADR 0018: 外部ホストエフェクト・燃料計量・埋め込みライブラリ ABI](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0023: peg-hs v0.1.0-rc10（libpeghs）組み込みによる Emet 外 6 言語フロントエンドの再現可能 Rust ビルド基盤](0023-peghs-libpeghs-language-frontends.md)
- [ADR 0025: 言語別独立プロジェクトに対応した CI の差分ビルド最適化](0025-per-language-independent-ci-filtering.md)
