# ADR 0113: テストの skip 件数 0 件予算と CI 予算検査の複数行対応

Status: accepted-pending

## 文脈

これまで [docs/budgets.md](../budgets.md) には `GitHub Actions CI` の経過時間上限（`<= 300` 秒）のみが登録されており、テストスイート内に `#[ignore]` によるスキップが残っていても予算違反として検出されない状態にあった。実際、`cargo test --workspace --all-targets` の実行結果でも [tests/auto_simd_vectorization_adr0098.rs](../../tests/auto_simd_vectorization_adr0098.rs#L766-L768) の `adr0098_a3_benchmark_map_and_reduce_100k` が `#[ignore]` として残っていた。

また、[bin/check-ci-budget](../../bin/check-ci-budget#L6-L20) は [docs/budgets.md](../budgets.md) の計測結果行数がちょうど `1` 行であること（`rows != 1` で失敗）を前提としており、2 つ目の予算を追加すると CI の予算検査が失敗する構造になっていた。本 ADR は、テストの skip（`#[ignore]`）件数を `0` 件以下とする予算、その決定論的計測スクリプト、および複数行予算に対応する `bin/check-ci-budget` の更新を定める。

## 調査した事項

1. [docs/budgets.md](../budgets.md#L1-L5) には現在 `GitHub Actions CI` の 1 行のみが定義されている。
2. [bin/check-ci-budget](../../bin/check-ci-budget#L6-L20) は `.dotfiles/bin/budget-check --measure-to "$results" docs/budgets.md` の出力を行単位で検証し、`rows != 1` の場合に終了コード `1` で失敗し、最後の行の値を `elapsed_seconds` として `GITHUB_OUTPUT` に書き出している。
3. リポジトリ内の Rust ソースおよびテスト（`crates/`、`src/`、`tests/`、`languages/*/src/`、`languages/*/tests/`）を検索した結果、`#[ignore` は [tests/auto_simd_vectorization_adr0098.rs](../../tests/auto_simd_vectorization_adr0098.rs#L767) の 1 箇所のみに存在し、同テストを `--ignored` で単独実行したところ `11.40` 秒で通過した（`wasm32` `4.36x`、`aarch64` `11.68x`）。

## 実装すること

1. **計測スクリプト [bin/skipped-tests-count](../../bin/skipped-tests-count) の追加**:
   リポジトリのルートから実行すると、`crates/`、`src/`、`tests/`、および `languages/*/src`・`languages/*/tests` 配下の `.rs` ファイル（`target/`・`lib/`・`.official-tests/`・`.libpeghs/` を除く）に含まれる行頭の `#[ignore` 属性の総数を決定論的に数え、標準出力に 1 つの整数として出力して終了コード `0` で終了するスクリプトを追加する。
2. **[bin/check-ci-budget](../../bin/check-ci-budget) の複数行対応**:
   [docs/budgets.md](../budgets.md) のすべての予算行を検査して超過（`$8 + 0 > $5 + 0`）があれば失敗し、`rows < 1` の場合のみ構造エラーとする。`elapsed_seconds` には `$2 == "GitHub Actions CI"` の行の計測値を設定する。
3. **[docs/budgets.md](../budgets.md) への予算行追加**:
   見出し形式に従い、`テストの skip 件数`（指標: `Rust テストの #[ignore] 属性件数（件）`、比較: `<=`、値: `0`、計測のコマンド: `bin/skipped-tests-count`、ADR: `[ADR 0113 A1](adr/0113-zero-skipped-tests-budget.md)`）を追加する。
4. **既存 `#[ignore]` の解消**:
   [tests/auto_simd_vectorization_adr0098.rs](../../tests/auto_simd_vectorization_adr0098.rs#L767) の `#[ignore]` を外し、通常実行で全件（`ignored = 0`）通過する状態にする。

## 実装しないこと

- 外部テストスイート（`scripts/run-official-tests.sh` 内の言語別 `.tsv` スキップ等）の件数集計は本予算の対象外とする。
- 既存の `GitHub Actions CI` 予算（`<= 300` 秒）の閾値および計測コマンドは変更しない。

## 型とデータ構造

新規の Rust 型は追加しない。`bin/skipped-tests-count` は 0 以上の整数を 1 行で標準出力へ返す POSIX シェルスクリプトとして実装する。

## 不変条件

- `I1`: `bin/skipped-tests-count` は任意の作業ツリー状態で 0 以上の 10 進整数を 1 行だけ標準出力へ出力し、終了コード `0` で終了する。
- `I2`: `crates/`、`src/`、`tests/`、`languages/*/src`、`languages/*/tests` に `#[ignore]` が存在しない状態では `bin/skipped-tests-count` は `0` を返し、`#[ignore]` を 1 件追加すると `1` を返す。
- `I3`: `bin/check-ci-budget` は [docs/budgets.md](../budgets.md) の複数行結果をすべて検査し、いずれか 1 行でも閾値を超過した場合は終了コード `1` で失敗し、全行が閾値以内であれば `GitHub Actions CI` の経過秒数を `elapsed_seconds` へ出力する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 現在の作業ツリー（`#[ignore]` 除去後） | `bin/skipped-tests-count` が `0` を出力する | I1, I2 |
| テストファイルに `#[ignore]` を 1 つ仮追加した状態 | `bin/skipped-tests-count` が `1` を出力する | I1, I2 |
| `docs/budgets.md` 2 行とも閾値以内の結果ファイル | `bin/check-ci-budget` が終了コード `0` で完了する | I3 |
| 2 行目の `テストの skip 件数` が `1` の結果ファイル | `bin/check-ci-budget` が終了コード `1` で失敗する | I3 |

## 受けいれ条件

- `A1`: [docs/budgets.md](../budgets.md) に `テストの skip 件数 <= 0`（`bin/skipped-tests-count`）が記載され、`bin/skipped-tests-count` の実行結果が `0` であること。
- `A2`: `bin/check-ci-budget` が複数行の予算結果を検査し、正常時通過・違反時失敗することを検証できること。
- `A3`: `cargo test --workspace --all-targets` が `0 failed` かつ `0 ignored` で通過すること。

## テスト設計

- `adr0113_i1_i2_skipped_tests_count_reports_zero_and_detects_ignore`: `bin/skipped-tests-count` が現行リポジトリで `0` を返すこと、および一時ファイルへの `#[ignore]` 追加でカウントが増えることを確認する。
- `adr0113_i3_check_ci_budget_handles_multiple_rows`: `bin/check-ci-budget` の複数行パース・閾値超過検出を確認する。
- `adr0113_a3_workspace_tests_have_zero_ignored`: `cargo test --workspace --all-targets` で `ignored` が `0` 件であることを確認する。

## トレードオフ

- `cargo test -- --list` を毎回全クレートで実行する方式は精度が高い反面、各言語クレートのビルド時間を含め数十秒〜数分を要し CI の 300 秒予算を圧迫する。そのため、`#[ignore` 属性を直接走査する方式を採用し、全 CI ジョブで `0.1` 秒未満かつビルド不要で検査できるようにする。

## 参考文献

- [docs/budgets.md](../budgets.md#L1-L5)、[bin/check-ci-budget](../../bin/check-ci-budget#L1-L23)、[tests/auto_simd_vectorization_adr0098.rs](../../tests/auto_simd_vectorization_adr0098.rs#L766-L768)、参照日: 2026-12-18。
