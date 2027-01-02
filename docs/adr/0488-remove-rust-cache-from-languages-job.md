# ADR 0488: `languages` ジョブの `Swatinem/rust-cache` 廃止と静的検査の `build-languages` 集約

Status: proposed

## 文脈

[ADR 0481](0481-add-rust-build-cache-and-unify-cache-actions.md) は `languages` ジョブにも `Swatinem/rust-cache` の配置を定めたが、その後に [ADR 0479](0479-share-compiled-test-artifacts-across-ci-shards.md) が `build-languages` ジョブでテストバイナリとコンパイラバイナリを一括ビルドして圧縮配布する構成を導入した。
その結果、`main` ブランチでは `build-languages` と `languages` の双方が `languages/<lang>/target/` を別々のキャッシュキーで保存し、GitHub Actions のリポジトリ既定上限 10 GB を超過している。

本 ADR は、`languages` ジョブから `Swatinem/rust-cache` を外し、`ubuntu-latest` でのみ実行している `fmt`、`clippy`、および `wasm32-wasip1` 検査を既存の `Swatinem/rust-cache` を持つ `build-languages` ジョブへ移すことで、キャッシュ重複の解消と CI 計算時間の削減を定める。

## 調査した事項

`origin/main`（コミット `336ae63e`）の [.github/workflows/ci.yml](../../.github/workflows/ci.yml)、関連スクリプト、および GitHub Actions のキャッシュ使用状況を計測し、次の 4 点を確かめた。

第一に、`gh api repos/tett23/mimoid/actions/cache/usage` の出力では、アクティブなキャッシュ合計が `15563876339` バイト（15.56 GB、72 件）に達しており、10 GB 上限を超えている。
`gh api --paginate repos/tett23/mimoid/actions/caches` の内訳では、`v1-rust-languages-*` が 16 件で合計 6.32 GB（うち `haskell` だけで `macos-15` の `1407850423` バイトと `ubuntu-latest` の `1277213785` バイトの計 2.69 GB / 2.50 GiB）、`v1-rust-build-languages-*` が 16 件で合計 6.61 GB、非 Rust キャッシュ（`libpeghs`、標準ライブラリ、公式テスト、人気ライブラリ）が 40 件で合計 2.63 GB である。

第二に、`ci.yml` の `languages` ジョブ（548 行目から 769 行目）は、`Swatinem/rust-cache`（580 行目から 590 行目、`workspaces: languages/${{ matrix.lang }}`、`cache-targets: 'true'`、`save-if: ${{ github.ref == 'refs/heads/main' }}`）を実行した後、`Download compiled language tests`（673 行目から 677 行目）と `scripts/ci/unpack-lang-tests.sh`（685 行目）によって `languages/${{ matrix.lang }}/target/debug/` 配下へ `mimoid-<lang>` と全テストバイナリを展開している（[scripts/ci/unpack-lang-tests.sh](../../scripts/ci/unpack-lang-tests.sh) 39 行目、76 行目から 84 行目）。
その後 `run-lang-test-binaries.sh`（696 行目、700 行目、702 行目）、`run-official-smoke.sh`（729 行目、既展開の実行ファイルを検出して `cargo build` を省略）、および `run-popular-libs.sh`（748 行目）は `cargo` を起動せず展開済みバイナリのみを実行する。
例外として `languages/emet/src/lib.rs`（149 行目）は外部の取得済み `emet` を `languages/emet/lib/target` へビルドするため `cargo` を呼ぶが、`languages/emet/target` には書き込まない。

第三に、`languages` ジョブの `macos-15` 実行では `Check language formatting and Clippy`（`ci.yml` 660 行目、`if: matrix.os == 'ubuntu-latest'`）および `Check the Haskell frontend for a 32-bit target`（`ci.yml` 668 行目、`if: matrix.os == 'ubuntu-latest' && matrix.lang == 'haskell'`）がともにスキップされるため、`cargo` によるコンパイルを一度も実行しない。
それにもかかわらず、`Swatinem/rust-cache` の事後ステップが `unpack-lang-tests.sh` の展開した `languages/${{ matrix.lang }}/target/debug/` を丸ごと `v1-rust-languages-macos-15-*` として保存している。
`ubuntu-latest` 実行でも `fmt`、`clippy`、`wasm32-wasip1` の検査後に同じ展開済みバイナリが `v1-rust-languages-ubuntu-latest-*` へ保存されている。

第四に、`main` 実行 `53326787814` のログから各ステップの所要時間を確認した。
`languages (macos-15, haskell)`（ジョブ `165149230238`）は `v1-rust-languages-*` の復元だけに約 21 秒（`16:49:06` から `16:49:27`）を費やし、`languages (ubuntu-latest, haskell)`（ジョブ `165149230069`）は復元に約 40 秒（`16:48:57` から `16:49:37`）、`fmt` と `clippy` に約 9.5 秒（`16:49:38` から `16:49:47`）、`wasm32-wasip1` 検査に約 8.1 秒（`16:49:47` から `16:49:55`）を費やしていた。
一方、上流の `build-languages (ubuntu-latest, haskell)`（ジョブ `165148050671`）は 96 秒、`build-languages (macos-15, haskell)`（ジョブ `165148050636`）は 186 秒であり、`languages` ジョブは `needs: [changes, build-languages]` により `macos-15` の完了を待つ構造になっている。

## 実装すること

### 1. `languages` ジョブからの `Swatinem/rust-cache` 廃止

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) の `languages` ジョブにある `Cache Rust build`（`Swatinem/rust-cache`、580 行目から 590 行目）を削除し、`v1-rust-languages-*` キャッシュの復元と保存を廃止する。
`languages` ジョブの `Set up Rust`（578 行目から 579 行目）からは `--component rustfmt,clippy` を外し、`languages/emet/src/lib.rs`（149 行目）および [scripts/ci/run-official-smoke.sh](../../scripts/ci/run-official-smoke.sh)（19 行目から 21 行目）のフォールバック用に `rustup toolchain install stable --profile minimal` のみを残す。

### 2. `fmt`、`clippy`、`wasm32-wasip1` 検査の `build-languages` 集約

`languages` ジョブにあった `Check language formatting and Clippy`（659 行目から 665 行目）および `Check the Haskell frontend for a 32-bit target`（666 行目から 672 行目）を、`build-languages` ジョブの `Build and pack language test executables`（519 行目）直後かつ `Upload compiled language tests`（520 行目）直前へ移す。
あわせて `build-languages` ジョブの `Set up Rust`（436 行目から 437 行目）は `matrix.os == 'ubuntu-latest'` の場合のみ `--component rustfmt,clippy` を追加し、`macos-15` では従来の `--profile minimal` を維持する。

### 3. [ADR 0481](0481-add-rust-build-cache-and-unify-cache-actions.md) の部分置換と検証テスト更新

[ADR 0481](0481-add-rust-build-cache-and-unify-cache-actions.md) のステータスの行を `superseded` へ更新し、`languages` ジョブへの `Swatinem/rust-cache` 配置を本 ADR で置き換えたことを記録する。
[scripts/ci/test.sh](../../scripts/ci/test.sh) の `adr0481_i2_i3_rust_cache_workspaces_and_save_if` から `languages` の検証を外し、`languages` に `Swatinem/rust-cache` および言語クレートの `fmt`、`clippy`、`wasm32-wasip1` 検査が存在しないことと、`build-languages` がそれらを保持することを検査する `adr0488_i1_i2_languages_no_rust_cache_and_build_languages_lints` を追加する。

## 実装しないこと

- `rust`、`targets`、`rc-balance`、`small-first-arena`、および `build-languages` ジョブの `Swatinem/rust-cache` 設定変更。
- 既存の `v1-rust-languages-*` キャッシュの即時手動削除（`main` での新規保存停止と GitHub Actions の LRU または 7 日期限による自然失効に委ねる）。
- `languages` ジョブからの `actions/setup-node` 削除（[root ADR 0228](0228-share-wasm-locals-in-large-functions.md) A3 のため維持する）。

## 不変条件

- `I1`: `.github/workflows/ci.yml` の `languages` ジョブは `Swatinem/rust-cache` ステップを持たず、`v1-rust-languages-*` キャッシュを復元も保存もしない。
- `I2`: `.github/workflows/ci.yml` の言語別 `cargo +stable fmt --check`、`cargo +stable clippy`、`wasm32-wasip1` の `cargo +stable check` は `build-languages` ジョブの `ubuntu-latest` 上でのみ実行され、`languages` ジョブはこれらを実行しない。
- `I3`: `.github/workflows/ci.yml` の残る 5 つの Rust ビルドジョブ（`rust`、`targets`、`rc-balance`、`small-first-arena`、`build-languages`）は引き続き `Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0`、`prefix-key: v1-rust`、`save-if: ${{ github.ref == 'refs/heads/main' }}` を保持する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `.github/workflows/ci.yml` の `languages` ジョブ走査 | `Swatinem/rust-cache`、言語別 `fmt`、`clippy`、`wasm32-wasip1` 検査がいずれも 0 件である | I1, I2 |
| `.github/workflows/ci.yml` の `build-languages` ジョブ走査 | `Swatinem/rust-cache` と `ubuntu-latest` 条件付きの `fmt`、`clippy`、および Haskell 向け `wasm32-wasip1` 検査を持つ | I2, I3 |
| `.github/workflows/ci.yml` の `rust`、`targets`、`rc-balance`、`small-first-arena` 走査 | `prefix-key: v1-rust` と `save-if: ${{ github.ref == 'refs/heads/main' }}` を維持する | I3 |

## 受けいれ条件

- `A1`: `ruby -ryaml -e 'YAML.load_file(".github/workflows/ci.yml")'`、`sh scripts/ci/test.sh`、`sh scripts/test-ci-docs-only.sh`、`sh scripts/test-ci-budget.sh`、および `adr-guard` 検査がすべて成功すること。
- `A2`: `main` マージ後の通常 CI 実行で `v1-rust-languages-*` キャッシュが新規保存されず、既存の `v1-rust-languages-*`（6.32 GB）の失効または掃除後にリポジトリ全体のキャッシュ使用量が 10 GB 未満に収まること。

## テスト設計

- `adr0488_i1_i2_languages_no_rust_cache_and_build_languages_lints`: [scripts/ci/test.sh](../../scripts/ci/test.sh) にワークフロー静的検査を追加し、`languages` ジョブに `Swatinem/rust-cache`、`cargo +stable fmt`、`cargo +stable clippy`、`wasm32-wasip1` が含まれないこと、および `build-languages` ジョブに `Swatinem/rust-cache`、条件付き `rustfmt,clippy` 導入、`fmt`、`clippy`、`wasm32-wasip1` ステップが含まれることを検証する。
- `adr0481_i2_i3_rust_cache_workspaces_and_save_if`: 同スクリプトの既存テストについて対象を `rust`、`targets`、`rc-balance`、`small-first-arena`、`build-languages` の 5 ジョブへ更新し、I3 を検証する。

## トレードオフ

`ubuntu-latest` の `build-languages` ジョブへ `fmt`、`clippy`、`wasm32-wasip1` 検査を移すことで、`build-languages (ubuntu-latest, haskell)` の実行時間は従来の 96 秒から約 18 秒増加する見込みである（未実測）。
しかし、並列する `build-languages (macos-15, haskell)` が 186 秒を要するためクリティカルパスへの影響はなく、`languages` ジョブ側では 1.28 GB から 1.41 GB に及ぶキャッシュ復元（約 21 秒から 40 秒）と `clippy` 実行時間が消えるため、PR 全体の待ち時間と合計計算時間（Issue #371）の双方が短縮される。

## 参考文献

- [ADR 0479: テストバイナリの OS 別単一ビルドと CI shard 間の共有](0479-share-compiled-test-artifacts-across-ci-shards.md)
- [ADR 0481: Rust ビルドキャッシュの導入と `actions/cache` v6 への統一](0481-add-rust-build-cache-and-unify-cache-actions.md)
- [ADR 0228: 大きな関数で wasm のローカルを使い回す](0228-share-wasm-locals-in-large-functions.md)
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（411 行目から 769 行目、コミット `336ae63e`）
- [scripts/ci/unpack-lang-tests.sh](../../scripts/ci/unpack-lang-tests.sh)（39 行目から 84 行目、コミット `336ae63e`）
- [scripts/ci/run-official-smoke.sh](../../scripts/ci/run-official-smoke.sh)（18 行目から 21 行目、コミット `336ae63e`）
- [languages/emet/src/lib.rs](../../languages/emet/src/lib.rs)（148 行目から 157 行目、コミット `336ae63e`）
