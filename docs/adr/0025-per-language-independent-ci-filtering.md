# ADR 0025: 言語別独立プロジェクトに対応した CI の差分ビルド最適化

Status: proposed

## 文脈

[ADR 0023](0023-peghs-libpeghs-language-frontends.md) により、Emet 以外の 6 言語コンパイラ（`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}`）および共有クレート `languages/common` をルート `Cargo.toml` から独立した Rust プロジェクト群として分離した。

しかし、従来の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) と [scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh) は変更パスを「ドキュメントのみ」か「ルート `rust` ビルドが必要」かの 2 値でのみ分類していた。そのため、`languages/haskell` だけを変更してもルート `rust` ジョブ（7 ターゲット `cargo check` を含む）が走り、一方で `languages/*` クレート自体の独立した `fmt`・`clippy`・E2E テストが CI へ統合されておらず、さらに無関係な他言語まで毎回ビルド・テストする無駄や [予算一覧](../budgets.md)（300 秒）超過のリスクがあった。

本 ADR は、各言語プロジェクトの独立性に合わせて変更された言語クレートだけを選択的にビルド・検査・テストし、触れていない言語および無関係なルート `rust` ジョブを実行しない CI 分類・ジョブ構成を定める。

## 調査した事項

1. **既存 CI 分類とゲート契約（[ADR 0001](0001-ci-docs-only-and-time-budget.md)、[ADR 0005](0005-golem-style-docs-ci-skip.md)）**：[scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh) は標準入力のパス一覧を受け取り、`--list` で `BUILD_DOCS` を返し、既定出力で `true` / `false` を返す。また [scripts/ci/gate.sh](../../scripts/ci/gate.sh) は `toJSON(needs)` 上の対象ジョブ結果がすべて `success` または `skipped` のときのみ成功する。
2. **`languages/*` の依存グラフ**：`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}` の各 `Cargo.toml` は相互に依存せず、`languages/common` とルート `mimoid` および `libpeghs v0.1.0-rc10`（[scripts/fetch-libpeghs.sh](../../scripts/fetch-libpeghs.sh)）にのみ依存する。ルート `mimoid` 自体は `languages/*` に依存しない。

## 実装すること

### 1. 変更パス分類の 2 軸化（[scripts/ci/needs-build.sh](../../scripts/ci/needs-build.sh)）

- 従来の `needs-build.sh`（引数なし）は「ルート `rust` ジョブの実行要否（`true` / `false`）」を返し、`--list` の振る舞いも従来通り維持する。
- 新たに `--languages` オプションを追加し、検査・テスト対象となった `languages/` 配下の独立クレート名を `["common","haskell","scala3","ocaml","fsharp","koka","idris2"]` の決定論的順序の部分集合 JSON 配列（例：`[]`、`["haskell"]`、`["haskell","koka"]`）として出力する。
- パス分類規則は次のとおりとする。
  - ビルド入力（`BUILD_DOCS`）以外のドキュメント（ルートの `README | README.*`、`CONTRIBUTING | CONTRIBUTING.*`、`LICENSE | LICENSE.*`、`docs/?*`、ルート直下の `*.md`、および `languages/*` 配下直下の `README | README.*`・`*.md` と `languages/*/docs/?*`）：ルートビルドも言語ビルドも要求しない。
  - `languages/<lang>/?*`（`<lang>` は 6 言語のいずれか）：`<lang>` のみを言語配列へ追加し、ルート `build` は要求しない。
  - `languages/common/?*`、[scripts/fetch-libpeghs.sh](../../scripts/fetch-libpeghs.sh)、[scripts/build-languages.sh](../../scripts/build-languages.sh)：共有基盤と全 6 言語（`["common","haskell","scala3","ocaml","fsharp","koka","idris2"]`）を選択し、ルート `build` は要求しない。
  - その他のルートファイル（`src/**`、`tests/**`、`Cargo.toml`、`.github/workflows/ci.yml`、ファイル `docs`、兄弟ディレクトリ `docsx/a.md` 等）：ルート `build=true` を要求し、触れていない言語は言語配列へ追加しない。
  - 入力が空（0 ファイル、または `git diff` 失敗時のフォールバック）：安全側として `build=true` および全言語クレートを選択する。

### 2. ワークフローへの選択的 `languages` マトリクス導入とゲート統合（[.github/workflows/ci.yml](../../.github/workflows/ci.yml)、[scripts/ci/gate.sh](../../scripts/ci/gate.sh)）

- `changes` ジョブに `languages`（JSON 配列）と `has_languages`（`true` / `false`）出力を追加する。
- `languages` ジョブを `if: needs.changes.outputs.has_languages == 'true'`、マトリクス `os: [ubuntu-latest, macos-15]`、`lang: ${{ fromJSON(needs.changes.outputs.languages) }}` として追加する。各ジョブは `sh scripts/fetch-libpeghs.sh` を実行し、`ubuntu-latest` では `cargo fmt --check` と `cargo clippy --all-targets -- -D warnings`、両 OS で `cargo test --all-targets`（`LIBPEGHS_DIR` 指定・`CARGO_INCREMENTAL=0`）および `bin/check-ci-budget`（[予算一覧](../budgets.md) に `languages` 系統を追記して 300 秒以内を計測）を実行する。
- [scripts/ci/gate.sh](../../scripts/ci/gate.sh) は環境変数 `GATE_NAMES`（未指定時の既定値は従来互換で内部変数 `NAMES` の初期値 `"changes rust"`）を読み取り、`.github/workflows/ci.yml` の `ci` ジョブは `needs: [changes, rust, languages]` かつ `GATE_NAMES: changes rust languages` として対象 3 ジョブがすべて `success` または `skipped` であることを検証する。

## 実装しないこと

- ルート `src/**` の変更時に、触れていない 6 言語クレートすべてを無条件で再ビルド・E2E 実行すること（[予算一覧](../budgets.md)の 300 秒枠および「触っていない言語のビルド・テスト不要」の方針を維持する）。
- [ADR 0005](0005-golem-style-docs-ci-skip.md) で定めたドキュメント専用スキップ規則と `BUILD_DOCS` 参照検査（[scripts/ci/docs-refs.sh](../../scripts/ci/docs-refs.sh)）の弱体化。

## 不変条件

- I1: ドキュメントのみ（ルートの非 `BUILD_DOCS` 文書および `languages/*/README*` / `languages/*/*.md`）の変更では、`needs-build.sh` が `false`、`needs-build.sh --languages` が `[]` を返し、`rust` と `languages` の両ジョブをスキップする。
- I2: 特定の `languages/<lang>/**`（`<lang>` は 6 言語の任意の部分集合）の非ドキュメント変更では、触れた `<lang>` だけが `languages` に含まれ、ルート側変更がなければ `needs-build.sh` は `false` を返す。
- I3: `languages/common/**`、[scripts/fetch-libpeghs.sh](../../scripts/fetch-libpeghs.sh)、または [scripts/build-languages.sh](../../scripts/build-languages.sh) の変更では、7 クレート配列 `["common","haskell","scala3","ocaml","fsharp","koka","idris2"]` を返し、ルート側変更がなければ `needs-build.sh` は `false` を返す。
- I4: 空入力では `build=true` かつ 7 クレート配列へフォールバックし、ルートコードのみ（`src/lib.rs` 等）の変更では `build=true` かつ `languages=[]` を返し、ルートコードと言語 `<lang>` の同時変更では `build=true` かつ該当 `<lang>` のみを返す。
- I5: [scripts/ci/gate.sh](../../scripts/ci/gate.sh) は `GATE_NAMES` で指定した全ジョブ結果が `success` または `skipped` の場合のみ成功（終了コード `0`）し、`failure`・`cancelled`・欠落時は非ゼロ終了する。

| 入力・条件 | 期待される振る舞い | 不変条件 |
| --- | --- | --- |
| `docs/roadmap.md` または `languages/scala3/README.md` のみ | `build=false`, `languages=[]` | I1 |
| `languages/haskell/src/lower.rs` のみ | `build=false`, `languages=["haskell"]` | I2 |
| `languages/koka/Cargo.toml` と `languages/haskell/src/lower.rs` | `build=false`, `languages=["haskell","koka"]` | I2 |
| `languages/common/src/ir.rs` または `scripts/fetch-libpeghs.sh` | `build=false`, `languages=["common","haskell","scala3","ocaml","fsharp","koka","idris2"]` | I3 |
| 空入力（0 件） | `build=true`, `languages=["common","haskell","scala3","ocaml","fsharp","koka","idris2"]` | I4 |
| `src/lib.rs` のみ | `build=true`, `languages=[]` | I4 |
| `src/native/aarch64.rs` と `languages/idris2/src/lower.rs` | `build=true`, `languages=["idris2"]` | I2, I4 |
| `GATE_NAMES="changes rust languages"` で `rust=skipped`, `languages=success` / `failure` | `success` 時終了コード `0`、`failure` 時非ゼロ | I5 |

## 受けいれ条件

- A1：[scripts/ci/test.sh](../../scripts/ci/test.sh) 内の既存 [ADR 0005](0005-golem-style-docs-ci-skip.md) テストおよび新規 `ADR 0025 I1`–`I5` テストがすべて通過する。
- A2：[scripts/ci/docs-refs.sh](../../scripts/ci/docs-refs.sh)、[scripts/test-ci-docs-only.sh](../../scripts/test-ci-docs-only.sh)、および [scripts/test-ci-budget.sh](../../scripts/test-ci-budget.sh) がすべて通過し、[予算一覧](../budgets.md)（300 秒以内）との整合性を保つ。

## テスト設計

- [scripts/ci/test.sh](../../scripts/ci/test.sh) に `ADR 0025 I1:`〜`ADR 0025 I5:` の単体テストケースを追加し、`needs-build.sh`（既定と `--languages`）および `GATE_NAMES="changes rust languages"` による `gate.sh` を網羅的に検証する（既存の `--list` および既定の未指定 `gate.sh` 検査は [ADR 0005](0005-golem-style-docs-ci-skip.md) のテスト節で引き続き検証する）。
- [scripts/ci/docs-refs.sh](../../scripts/ci/docs-refs.sh)、[scripts/test-ci-docs-only.sh](../../scripts/test-ci-docs-only.sh)、[scripts/test-ci-budget.sh](../../scripts/test-ci-budget.sh) を実行し、文書のみスキップと予算計測に回帰がないことを確認する。

## トレードオフ

- ルート `mimoid` クレートの公開 API を変更した場合、触れていない `languages/*` クレートは直ちに CI では検査されないが、各言語クレートを触った PR でのみ高速に `ubuntu-latest` / `macos-15` 両環境で `clippy` と E2E を完結でき、CI 全体 300 秒予算を余裕を持って守れる利点を優先した。

## 参考文献

- [ADR 0001: ドキュメントのみ変更時の CI スキップと 300 秒時間予算](0001-ci-docs-only-and-time-budget.md)
- [ADR 0005: golem 流のドキュメントのみ変更時 CI スキップ方式への一本化](0005-golem-style-docs-ci-skip.md)
- [ADR 0023: peg-hs v0.1.0-rc10（libpeghs）組み込みによる Emet 外 6 言語フロントエンドの再現可能 Rust ビルド基盤](0023-peghs-libpeghs-language-frontends.md)
