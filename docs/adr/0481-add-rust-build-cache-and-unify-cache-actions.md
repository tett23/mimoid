# ADR 0481: Rust ビルドキャッシュの導入と `actions/cache` v6 への統一

Status: superseded [{"part":"`languages` ジョブへの `Swatinem/rust-cache` 配置と不変条件 I2 およびテスト設計 `adr0481_i2_i3_rust_cache_workspaces_and_save_if` の `languages` 検証","by":["docs/adr/0488-remove-rust-cache-from-languages-job.md"],"kind":"replace"}]

## 文脈

通常 CI（`.github/workflows/ci.yml`）では、`rust` ジョブ内の `linker` 以外のジョブが Cargo のビルド成果物を毎回ゼロから再コンパイルしている。
`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）によれば、PR #361 の `haskell-e2e (macos-15, 4)` では `cargo test --no-run` だけで 114.2 秒を費やし、5 分タイムアウトによる `CANCELLED` の一因になっている。

同時に、`.github/workflows/ci.yml` には `actions/cache@v4` の参照が 13 箇所残っており、`rust` ジョブで使用している SHA 固定の `v6.1.0` と設定が揃っていない。
`actions/cache@v4` は Node 20 ランタイムに依存するため、Node 20 非推奨警告の解消とワークフロー保守の統一が必要である。

本 ADR は、`ci.yml` における Rust ビルド成果物のキャッシュ方針と、`actions/cache@v4` の SHA 固定 v6 系への統一仕様を定める。

## 調査した事項

`origin/main`（コミット `016eac10`）の `.github/workflows/ci.yml` および `Cargo.lock` 群を確認し、現行のキャッシュ構成とワークスペース構造について次の 4 点を確かめた。

第一に、`ci.yml` の 154 行目と 165 行目だけが `actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9 # v6.1.0` と `actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9 # v6.1.0` を使用している。
一方、301、323、370、393、402、411、429、490、507、573、661、667、676 行目の計 13 箇所ではタグ指定のまま `actions/cache@v4` が残っている。
`actions/cache` のコミット `55cc8345863c7cc4c66a329aec7e433d2d1c52a9`（タグ `v6.1.0` および `v6`）の `action.yml` では `runs.using` が `node24` である。

第二に、`Cargo.toml` のルートワークスペース（`Cargo.lock` は 5 パッケージ）と、`languages/` 配下の 8 クレート（`common`、`emet`、`fsharp`、`haskell`、`idris2`、`koka`、`ocaml`、`scala3`）はすべて独立した `[workspace]` を宣言している。
`languages/*/Cargo.lock` の登録パッケージ数は `emet` が 1 個、`common` が 6 個、他 6 言語が各 7 個であり、外部依存クレートを含まずに `mimoid = { path = "../.." }` と `mimoid-lang-common = { path = "../common" }` を自前の `target/` へ毎回コンパイルしている。
外部依存を持つのは `linker/Cargo.lock`（66 パッケージ）のみであり、こちらは `ci.yml:146-171` で既に `linker/target`、`~/.cargo/git`、`~/.cargo/registry` をキャッシュしている。

第三に、`Swatinem/rust-cache`（コミット `d1527c8f67ef9af357290475d4af4b0fab8f12e0`、タグ `v2.9.3`、`runs.using: node24`）の `action.yml` と `README.md` を確認したところ、既定値では `cache-workspace-crates` が `false` であり、保存前にワークスペース内のクレート成果物を削除する。
したがって、外部依存がゼロである本リポジトリの `languages/*` やルートワークスペースで既定値のまま使用すると、`mimoid` 本体や `mimoid-lang-common` のビルド成果物が破棄されて短縮効果が得られない。
さらに、8 つの言語クレートが個別の `target/` を持つため、`workspaces` 入力に該当ディレクトリを明示指定する必要がある。

第四に、`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）でも指摘されているとおり、GitHub Actions のキャッシュ容量上限はリポジトリ単位で既定 10 GB である。
`ci.yml` は既に `libpeghs`、4 言語の標準ライブラリ、公式テスト、人気ライブラリのキャッシュを保持しているため、PR ごとに全 OS と全言語の `target/` を保存すると LRU 追い出しで既存キャッシュが消えるおそれがある。
なお、キャッシュ導入後のビルド短縮秒数と `target/` 合計サイズは現時点で未実測である。

| 対象 | `016eac10` の状態 | 確認した制約 |
| --- | --- | --- |
| `ci.yml:154,165` | `actions/cache/{restore,save}` SHA 固定 `v6.1.0` | `runs.using: node24` |
| `ci.yml:301-676`（13 箇所） | `actions/cache@v4` | Node 20 依存、SHA 未固定 |
| ルートおよび `languages/*` | 9 個の独立 `[workspace]`、`Cargo.lock` 1〜7 個 | 外部依存 0 個、`workspaces` と `cache-workspace-crates` の検討が必須 |
| 既存キャッシュ群 | `libpeghs`、std、`.official-tests`、`.popular-libs`、502+ 行 | 合計 10 GB 上限を共有 |

## 実装すること

### 1. `.github/workflows/ci.yml` の `actions/cache@v4` 13 箇所の統一

`.github/workflows/ci.yml` の 301、323、370、393、402、411、429、490、507、573、661、667、676 行目にある `actions/cache@v4` をすべて `actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9 # v6.1.0` へ統一する。
既存の `path`、`key`、`restore-keys`、`id`、および `cache-hit` 参照条件は維持し、動作互換性を保つ。

### 2. Rust ビルドキャッシュの導入と `workspaces` 明示指定

`ci.yml` の Rust コンパイルを行う全 7 ジョブ群に対し、`Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2.9.3` を `Set up Rust` ステップの直後に配置する。
代替案の `sccache` ではなく `Swatinem/rust-cache` を採用し、ツール追加のインストール時間と `RUSTC_WRAPPER` の構成増を避ける。

各ジョブの `workspaces`、`key`、および依存入力は、独立 `[workspace]` ごとの衝突と誤ヒットを防ぐため次の表のとおり設定する。

| ジョブ | `workspaces` 指定 | `key` に含める識別要素 | 備考 |
| --- | --- | --- | --- |
| `rust` | `.` | `rust-${{ matrix.os }}`、`rustc` 版、`Cargo.lock` | `linker` は既存の 154,165 行目を維持 |
| `targets` | `.` | `targets-${{ matrix.os }}`、9 ターゲット群 | `ubuntu-latest` のみ |
| `rc-balance` | `.` | `rc-balance-${{ matrix.os }}` | `CARGO_INCREMENTAL=0` を併用 |
| `small-first-arena` | `.` | `small-first-arena-${{ matrix.os }}-${{ env.RUSTFLAGS }}` | `env-vars: RUST` で `RUSTFLAGS` を分離 |
| `languages` | `languages/${{ matrix.lang }}` | `languages-${{ matrix.os }}-${{ matrix.lang }}` | `libpeghs` 復元後に実行 |
| `haskell-e2e` | `languages/haskell` | `haskell-e2e-${{ matrix.os }}` | 全 60 shard で同じ基底キャッシュを参照 |
| `language-tests` | `languages/${{ matrix.test.lang }}` | `language-tests-${{ matrix.os }}-${{ matrix.test.lang }}` | `test-seconds.txt` 対象言語のみ |

本リポジトリは `Cargo.lock` がローカルクレート中心であるため、すべての呼び出しで `cache-workspace-crates: 'true'` と `cache-targets: 'true'` を指定し、`mimoid` 本体と `mimoid-lang-common` の中間成果物（`rlib`、`rmeta`）を保持する。
同時に `CARGO_INCREMENTAL: '0'` および `CARGO_PROFILE_DEV_DEBUG: '0'`（テスト時は `CARGO_PROFILE_TEST_DEBUG: '0'`）を維持し、キャッシュ対象サイズを抑える。

### 3. キャッシュキー分離と 10 GB 容量追い出し対策

キャッシュ容量が GitHub Actions の既定上限 10 GB を圧迫して `libpeghs` や標準ライブラリキャッシュを追い出さないよう、次の 3 点の制御を入れる。

- **保存を `main` ブランチへ限定**: すべての `Swatinem/rust-cache` ステップに `save-if: ${{ github.ref == 'refs/heads/main' }}` を設定し、PR 実行は `main`（既定ブランチ）由来のキャッシュの復元のみを行う。これにより、並行する PR ブランチごとに数百 MB から数 GB の `target/` が重複保存されることを防ぐ。
- **キーの先頭世代管理**: `prefix-key: v1-rust` を明示し、不要な古いキャッシュや構造変更時にはプレフィックスを上げて世代を切り替えられるようにする。`add-rust-environment-hash-key: 'true'` と `env-vars: 'CARGO RUST'` により、`Cargo.toml`、`Cargo.lock`、`rustc` バージョン、`CARGO_PROFILE_*`、および `RUSTFLAGS` の差異を厳密に区別する。
- **容量計測と監視**: 導入後に `gh api repos/tett23/mimoid/actions/cache/usage` でリポジトリ全体の使用量を確認し、Rust キャッシュ導入による LRU 追い出しが発生していないかを検証する。

## 実装しないこと

- `compiler-release.yml`、`nightly.yml`、`official-tests.yml` に残る `actions/cache@v4` の更新は本 ADR の対象に含めず、別作業として扱う。
- 8 つの独立した `languages/*/Cargo.toml` の `[workspace]` 宣言をルート `Cargo.toml` へ統合する変更は行わない。
- `ci.yml:146-171` の `linker` 用キャッシュ（`actions/cache/restore` と `save`）の構成変更は行わない。
- `cargo nextest archive` によるビルド共有、`macos-15` の shard 削減、`main` push の自動キャンセルは別 ADR（[root ADR 0478](0478-cancel-superseded-main-ci-runs.md)、[root ADR 0479](0479-share-compiled-test-artifacts-across-ci-shards.md)、[root ADR 0480](0480-rightsize-macos-ci-shards-and-linux-offload.md)）に分離し、本 ADR では実装しない。
  なお、[root ADR 0479](0479-share-compiled-test-artifacts-across-ci-shards.md) を先に実装する場合は、上表の `haskell-e2e` と `language-tests` 向け `Swatinem/rust-cache` を `build-languages` ジョブへ集約する。

## 不変条件

- `I1`: `.github/workflows/ci.yml` に `actions/cache@v4` の記述が 0 件であり、すべての `actions/cache` ステップが `55cc8345863c7cc4c66a329aec7e433d2d1c52a9` で SHA 固定されている。
- `I2`: `.github/workflows/ci.yml` で Rust をコンパイルするすべてのジョブの `Swatinem/rust-cache` ステップが、対応するクレートの `workspaces`（`.` または `languages/<lang>`）とジョブ固有の識別キーを明示している。
- `I3`: すべての `Swatinem/rust-cache` ステップが `save-if: ${{ github.ref == 'refs/heads/main' }}` を持ち、プルリクエストの実行ではリポジトリキャッシュへ新しい `target/` エントリを保存しない。
- `I4`: `docs-only` の変更時は `changes` ジョブの判定に従い、Rust ビルドキャッシュの復元と保存を伴う全ジョブがスキップされる（[root ADR 0005](0005-golem-style-docs-ci-skip.md)）。
- `I5`: キャッシュ保存後のリポジトリ合計キャッシュ使用量が GitHub Actions の既定上限 10 GB 未満に収まり、`libpeghs` キャッシュが保持される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `.github/workflows/ci.yml` の全 `actions/cache` ステップ走査 | `@v4` が 0 件であり、すべて `@55cc8345863c7cc4c66a329aec7e433d2d1c52a9` である | I1 |
| `languages` ジョブ（`matrix.lang = haskell`）の設定検証 | `workspaces: languages/haskell` と `cache-workspace-crates: 'true'` を持つ | I2 |
| `small-first-arena` ジョブの設定検証 | `RUSTFLAGS` を含む環境変数ハッシュで `rust` ジョブと別キーになる | I2 |
| プルリクエストイベントでの `Swatinem/rust-cache` 実行 | キャッシュの復元のみを行い、新しい `target/` キャッシュを保存しない | I3 |
| `docs/roadmap.md` のみを変更したプルリクエスト | `rust`、`targets`、`languages`、`haskell-e2e`、`language-tests` がスキップされる | I4 |
| `main` へのマージ後に `gh api repos/tett23/mimoid/actions/cache/usage` を実行 | 合計使用量が 10 GB 未満であり、`libpeghs` キーが残存する | I5 |

## 受けいれ条件

- `A1`: `.github/workflows/ci.yml` を変更した後、`scripts/ci/test.sh`、`scripts/test-ci-docs-only.sh`、`scripts/test-ci-budget.sh`、および追加する静的検証テストがすべて成功すること。
- `A2`: `ci.yml` の実行ログに `actions/cache@v4` に起因する Node 20 非推奨警告が出ないこと。
- `A3`: `main` へのマージ後に `Swatinem/rust-cache` がキャッシュを保存し、後続 PR で `cache-hit: true` または `restore-keys` による復元が確認できること（期待される短縮時間は依存クレートと未変更クレートの再コンパイル削減による試算であり、未実測であるため導入後に実測値を記録する）。
- `A4`: `main` でのキャッシュ保存後、`gh api repos/tett23/mimoid/actions/cache/usage` の `active_caches_size_in_bytes` が 10 GB 未満であり、既存の `libpeghs` と標準ライブラリキャッシュが追い出されていないこと。

## テスト設計

- `adr0481_i1_ci_workflow_pins_actions_cache_v6`: `scripts/ci/` 配下のシェルスクリプトテストとして、`.github/workflows/ci.yml` に `actions/cache@v4` が含まれないこと、およびすべての `actions/cache` 呼び出しが `55cc8345863c7cc4c66a329aec7e433d2d1c52a9` を参照していることを検証する。
- `adr0481_i2_i3_rust_cache_workspaces_and_save_if`: 同テスト内で `.github/workflows/ci.yml` の対象 7 ジョブそれぞれが `Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0`、`workspaces`、`cache-workspace-crates`、および `save-if: ${{ github.ref == 'refs/heads/main' }}` を持つことを検証する。
- `adr0481_i4_docs_only_still_skips_cached_jobs`: `scripts/test-ci-docs-only.sh` と `scripts/ci/test.sh` を実行し、`docs/` のみの変更で `build=false`、`has_languages=false` が維持されることを検証する。
- `adr0481_a2_a3_a4_ci_run_and_cache_usage`: `A2`、`A3`、`A4` について、実 CI 実行のログで Node 20 警告が 0 件であること、キャッシュ復元後にビルドが成功すること、および `gh api repos/tett23/mimoid/actions/cache/usage` で 10 GB 未満であることを確認する。

## トレードオフ

### 利点

- `actions/cache` v6 系への統一により、Node 20 非推奨警告の解消と `ci.yml` 全体でのアクション固定方針（SHA pin）の一貫性を確保できる。
- `cache-workspace-crates: 'true'` と明示的な `workspaces` 指定により、外部依存を持たない `mimoid` 本体と 8 つの独立言語ワークスペースでも未変更クレートの成果物を再利用できる。
- 保存を `main` に限定することで、PR 乱立による 10 GB キャッシュ上限の枯渇と既存キャッシュの連鎖的な追い出しを防げる。

### リスクと緩和策

- `mimoid-ir` などコア側の変更時は `Cargo.lock` ハッシュが変わらなくてもクレート内容が更新されるため、PR 上のキャッシュ復元は古いコア成果物を一部再利用したうえで差分クレートを再コンパイルする。これに対し、Cargo はソースファイルのハッシュと指紋（fingerprint）で整合性を判定するため誤リンクは起きないが、ヒット率低下が起きる点は導入後の実測で評価する。
- `cache-workspace-crates: 'true'` はデフォルトよりキャッシュサイズが大きくなる（試算、未実測）。これに対し、`CARGO_INCREMENTAL=0` とデバッグ情報抑止（`CARGO_PROFILE_*_DEBUG=0`）および `save-if` の `main` 限定により増加を抑え、10 GB へ近づいた場合は重いジョブ（`haskell-e2e` 等）のキャッシュ対象から `cache-workspace-crates` や `cache-targets` を見直す。
- `haskell-e2e` が全 shard で個別に `cargo test --no-run` を実行する構造自体は残るため、より大きな短縮には別 ADR による `cargo nextest archive` などのビルド集約を併用する。

## 参考文献

- `docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`）
- [root ADR 0005](0005-golem-style-docs-ci-skip.md)
- [root ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md)
- [root ADR 0105](0105-compile-speed-and-crate-splitting.md)
- [root ADR 0113](0113-zero-skipped-tests-budget.md)
- `Swatinem/rust-cache`（コミット `d1527c8f67ef9af357290475d4af4b0fab8f12e0`、`action.yml`、`README.md`）
- `actions/cache`（コミット `55cc8345863c7cc4c66a329aec7e433d2d1c52a9`、`action.yml`）
- `tett23/mimoid` コミット `016eac10`（`.github/workflows/ci.yml`、`Cargo.lock`、`languages/*/Cargo.toml`、`languages/*/Cargo.lock`、`linker/Cargo.lock`）
