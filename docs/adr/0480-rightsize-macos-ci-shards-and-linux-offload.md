# ADR 0480: macOS 5 並列上限に合わせた CI shard 適正化と Linux オフロード境界

Status: accepted

## 文脈

現在の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) は、Linux（`ubuntu-latest`）とほぼ同数の重い言語テストおよび `haskell-e2e` shard を `macos-15` にも投入している。
しかし、GitHub の Free、Pro、Team プランでは macOS ランナーの同時実行数が最大 5 ジョブに限られるため、1 件の Haskell 変更 PR が 29 件の `macos-15` ジョブを投入すると 6 回分の直列待ちが発生する。

さらに、`ci.yml` の 547 行目には「Ubuntu ランナーの方が遅い」という実測と逆のコメントが残っており、`languages/haskell/e2e-shard.sh` の重み配分も `macos-15` の 5 分タイムアウトによる `CANCELLED` を防げていない。
本 ADR は、`macos-15` の同時実行上限 5 並列を前提として、実測に基づくコメント修正、`haskell-e2e` の重みと shard 数の再調整、Linux オフロードと macOS ABI およびコード生成検証の境界設定、ならびに `official smoke` 前の冗長な `cargo build` 削除を定める。

## 調査した事項

`origin/main`（コミット `016eac10`）の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) と `languages/haskell/e2e-shard.sh` を確認し、ジョブ配置と重み表を確かめた。

1. `ci.yml` の `rust`（117 行目）、`rc-balance`（238 行目）、`small-first-arena`（261 行目）、`languages`（347 行目）、`haskell-e2e`（546 行目から 553 行目、28 shard）、および `language-tests`（640 行目、最大 9 shard）はすべて `macos-15` をマトリクスに含めている。
2. `ci.yml` の 547 行目は `# Ubuntu runners are slower here, and there are more of them, so the tests are split finer.` と記し、`ubuntu-latest` を 32 shard、`macos-15` を 28 shard に設定している。
3. `languages/haskell/e2e-shard.sh` の `weights` 表（38 行目から 184 行目）は 145 件のエントリを持ち、重みの合計は 5,156 秒（未登録テストは 228 行目で 6 秒換算、`lane_weights` は 186 行目から 191 行目の 4 件）であり、33 行目から 35 行目は「28 の macOS と 32 の Ubuntu ジョブの既存割り当てを保つ」前提を置いている。
4. `ci.yml` の 453 行目から 481 行目で各言語のテストを実行した直後、501 行目から 502 行目で毎回無条件に `cargo +stable build --manifest-path "languages/${{ matrix.lang }}/Cargo.toml"` を呼び出してから 503 行目で `scripts/run-official-tests.sh --mode smoke` を実行している。

`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）の実測データにより、次の事実を確認した。

- GitHub 公式文書（`[P1]`）によれば、標準 GitHub-hosted ランナーの macOS 同時実行上限は Free、Pro、Team プランで最大 5 ジョブ（標準と larger の合算）である。
- PR #361（run `53207935183`）では、`ubuntu-latest` の 33 ジョブが平均 150 秒、最大 211 秒、`CANCELLED` 0 件、最大キュー待ち 221 秒で完了した一方、`macos-15`（完了 29 件、キャンセル 3 件）は平均 233 秒、最大 322 秒、平均キュー待ち 7,301 秒、最大キュー待ち 21,063 秒（5.85 時間）を要した。
- PR #362（run `53211684882`）でも `ubuntu-latest` は平均 154 秒（最大 238 秒、`CANCELLED` 0 件）に対し、`macos-15` は平均 239 秒（最大 320 秒、`CANCELLED` 3 件）であり、`macos-15` はジョブ単体で約 1.55 倍遅い。

`scripts/run-official-tests.sh`（87 行目から 100 行目）と `languages/*/tests/` を確認したところ、`run-official-tests.sh` は `languages/<lang>/target/debug/mimoid-<bin_name>` が実行可能であればそれを直接利用する。
また、`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}/tests/` の複数ファイルが `env!("CARGO_BIN_EXE_mimoid-<lang>")` を参照しているため、`languages` ジョブの `cargo test` がそれらの統合テストを実行した場合、または [ADR 0479](0479-share-compiled-test-artifacts-across-ci-shards.md) の共有アーカイブを展開した場合は、`target/debug/mimoid-<bin_name>` がすでに生成されている。

## 実装すること

### 1. `ci.yml:547` の誤記修正

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) の 547 行目のコメントを事実に合わせて書き換え、`macos-15` はジョブ単体が `ubuntu-latest` より遅く（実測で約 1.55 倍）同時実行数も 5 並列に制限されるため、全量分割は `ubuntu-latest` 側で細かく実行し `macos-15` の投入数を絞る旨を明記する。

### 2. Linux オフロードと macOS ABI およびコード生成検証の境界

通常 CI（`ci.yml`）における OS 間の責務境界を次のとおり分割し、単一プルリクエストで投入する `macos-15` ジョブ数を原則 5 件以下（最大同時実行上限以内）へ収める。

| 検証対象 | `ubuntu-latest`（通常 CI） | `macos-15`（通常 CI） | `macos-15`（夜間 CI） |
| --- | --- | --- | --- |
| ルート `rust`（Mach-O 生成、ABI、`mimoid-link`） | 全テストと `fmt`、`clippy` | 全テスト維持 | 全テスト |
| `rc-balance` と `small-first-arena` | 実行 | 実行維持（Darwin 実行検証） | 実行 |
| `languages`（言語別単体、`official smoke`、`popular libs`） | 全言語フル実行 | 各変更言語 1 ジョブ（`libpeghs` `.dylib` と代表 Darwin 実行） | 全言語フル実行 |
| `language-tests`（`test-seconds.txt` の分割統合テスト） | 全 shard 実行 | オフロード（実行しない） | 全 shard 実行 |
| `haskell-e2e`（`adr0124+` と `e2e`） | 全 32 shard 実行 | Darwin 固有ネイティブおよび ABI 代表テストのみ最大 2 shard で実行 | 全テスト実行 |

具体的には、プラットフォーム非依存なフロントエンド構文解析、型推論、低下処理、および IR 検証の多数テスト（`language-tests` の全 shard と `haskell-e2e` の非 Darwin 固有テスト群）を `ubuntu-latest` へ集約する。
一方で、`macos-15` には `aarch64-apple-darwin` の Mach-O 生成、アドホック署名、Darwin 呼び出し規約とシステムコール、`mimoid-link`、および `libpeghs` 動的ライブラリ（`.dylib`）読み込みを確かめる検証（`rust`、`rc-balance`、`small-first-arena`、`languages` の代表スモーク、および Darwin 固有 `haskell-e2e` サブセット最大 2 shard）を残し、フルマトリクスは [.github/workflows/nightly.yml](../../.github/workflows/nightly.yml) へ引き継ぐ。

### 3. `haskell-e2e` の重み見直しと shard 数適正化

`languages/haskell/e2e-shard.sh` の `weights`（145 件、合計 5,156 秒）と `lane_weights`（4 件）を直近の `ubuntu-latest` および `macos-15` 実測ログに基づいて再計測値へ更新し、PR #361 と PR #362 で 5 分タイムアウトを起こした shard 偏りを解消する。
あわせて、`e2e-shard.sh`（33 行目から 35 行目）の「28 macOS と 32 Ubuntu を維持する」制約コメントを改め、OS ごとの役割（`ubuntu-latest` は 32 shard 全量、`macos-15` は上限 2 shard の Darwin 固有テスト群、または夜間実行での再配分）を引数で明示指定する形へ整理する。

この結果、`macos-15` の `haskell-e2e` 投入数は 28 ジョブから最大 2 ジョブへ減少し、`ubuntu-latest` 側は [ADR 0479](0479-share-compiled-test-artifacts-across-ci-shards.md) のビルド共有と重み再調整により全 32 shard が余裕を持って 300 秒予算内に収まる見込みである（試算、未実測）。

### 4. `official smoke` 前の冗長な `cargo build` 削除

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) の 501 行目から 502 行目にある無条件の `cargo +stable build` を削除し、`scripts/run-official-tests.sh` が参照する `languages/<lang>/target/debug/mimoid-<bin_name>` が既に実行可能であれば再ビルドを行わない。
ただし、対象言語の `languages` ステップで `CARGO_BIN_EXE_mimoid-<lang>` を使うテストが 1 件も選ばれずバイナリが未生成のケースに備え、`[ ! -x "languages/${{ matrix.lang }}/target/debug/mimoid-$bin_name" ]` の場合のみ `cargo +stable build --manifest-path "languages/${{ matrix.lang }}/Cargo.toml" --bin "mimoid-$bin_name"` を実行するガードを置く。

## 実装しないこと

- `rust`、`rc-balance`、および `small-first-arena` の `macos-15` 実行の廃止。
- GitHub Enterprise プランへの契約変更またはセルフホスト macOS ランナーの導入。
- `languages/*` クレートの `Cargo.toml` ワークスペース統合（別 ADR で扱う）。

## 不変条件

- I1: `.github/workflows/ci.yml` の通常実行において、単一言語またはルートコードのみを変更した単一プルリクエストが `macos-15` へ投入するジョブ総数は最大 5 件以下（`rust` 系最大 3 件、単一言語最大 3 件）であり、`language-tests` は `ubuntu-latest` のみを対象とする。
- I2: `rust`、`rc-balance`、`small-first-arena`、`languages`（変更言語ごとの `libpeghs` と代表テストおよび `official smoke`）、および Darwin 固有 `haskell-e2e` サブセットは引き続き `macos-15` 上で実行され、`aarch64-apple-darwin` の Mach-O 生成と ABI と `.dylib` 動的読み込みの検証が省略されない。
- I3: `languages/haskell/e2e-shard.sh` は入力テスト集合に対してすべてのテストを重複も欠落もなくちょうど 1 つの shard へ割り当て、145 件の重み表および `alone` 排他設定を用いて 2 レーン並列を保ち、無効な shard 番号または空集合に対して非ゼロで終了する。
- I4: `ci.yml` の `Run official smoke tests` ステップは、`languages/<lang>/target/debug/mimoid-<bin_name>` が既に実行可能である場合に `cargo build` を起動せず、未生成の場合にのみ `--bin mimoid-<bin_name>` をビルドする。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| Haskell 単一変更時の `ci.yml` の `macos-15` ジョブ数 | `languages` 1 件と Darwin 固有 `haskell-e2e` 最大 2 件の計 3 件以下（28 件ではない） | I1, I2 |
| OCaml 単一変更時の `ci.yml` の `macos-15` ジョブ数 | `languages` 1 件のみで `language-tests` は `ubuntu-latest` のみ実行 | I1, I2 |
| `rust` 変更時の `ci.yml` の `macos-15` ジョブ | `rust`、`rc-balance`、`small-first-arena` の 3 件が実行される | I1, I2 |
| `e2e-shard.sh` へ全 Haskell E2E テストを入力し全 shard を合算 | 元のテスト集合と重複なしに完全一致する | I3 |
| `target/debug/mimoid-hs` が既に存在する状態で `official smoke` ステップを実行 | `cargo build` を実行せず `run-official-tests.sh` を直接呼ぶ | I4 |
| `target/debug/mimoid-koka` が存在しない状態で `official smoke` ステップを実行 | `cargo build --bin mimoid-koka` を実行した後に `run-official-tests.sh` を呼ぶ | I4 |

## 受けいれ条件

- A1: `.github/workflows/ci.yml` の 547 行目コメントが実測に合う内容へ更新され、`language-tests` の `os` が `[ubuntu-latest]` のみ、`haskell-e2e` の `macos-15` が最大 2 shard の Darwin 固有テスト群になっている。
- A2: `.github/workflows/nightly.yml` が `macos-15` 上での全 `language-tests` および全 `haskell-e2e` の実行を引き継ぎ、夜間検証でフルカバレッジが維持されている。
- A3: `languages/haskell/e2e-shard.sh` の重みが更新され、`ubuntu-latest` 全 shard と `macos-15` サブセットの全テストが重複も欠落もなく 300 秒予算内で通過する。
- A4: `Run official smoke tests` ステップが既存の `mimoid-<bin_name>` を再利用し、ビルド済み状態で余分な `cargo build` を実行しない。

## テスト設計

- `adr0480_i1_i2_macos_job_budget_and_boundary`: `scripts/ci/test.sh` にワークフロー検証を追加し、`ci.yml` の `language-tests` が `macos-15` を含まないこと、`haskell-e2e` の `macos-15` shard 数が 2 以下であること、および `rust`、`rc-balance`、`small-first-arena`、`languages` が `macos-15` を維持していることを検査する。
- `adr0480_i3_e2e_shard_partition_completeness`: `e2e-shard.sh` に全テスト一覧を入力し、全 `ubuntu-latest` shard 出力の和集合が入力と完全一致して重複 0 件であること、および Darwin 固有テスト選定リストが空でなく有効なターゲットを含むことを検証する。
- `adr0480_i4_official_smoke_skips_redundant_cargo_build`: ダミーの `target/debug/mimoid-hs` 実行ファイルがある環境とない環境の双方で `official smoke` 前処理ロジックを実行し、既存バイナリありの場合は `cargo` が呼ばれず、なしの場合のみ `cargo build --bin` が呼ばれることを検証する。

## トレードオフ

通常 CI の `macos-15` からプラットフォーム非依存な `language-tests` と非 Darwin 固有の `haskell-e2e` 大半を外すことで、まれに macOS 固有の Rust 標準ライブラリ挙動（ファイルシステム大文字小文字区別など）に依存するテストが PR 時点ではなく夜間 CI で検出される可能性がある。
しかし、29 ジョブ同時投入による 2.0 時間から 5.85 時間の `macos-15` キュー待ちと 5 分タイムアウト `CANCELLED` の頻発は PR 検証自体の機能不全を引き起こしており、Mach-O 生成、ABI、動的リンク、`official smoke` を通常 CI の `macos-15` 5 並列枠内に残しつつ、全数を `ubuntu-latest` と夜間 `macos-15` で検証する分割が最も均衡している。

また、PR 時に `ubuntu-latest` 上で 32 shard の全 `haskell-e2e` を維持することで、言語意味論とコンパイラ IR の回帰検知速度は一切落とさずに済む。

## 参考文献

- `docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）
- [root ADR 0003: 第 1 級ターゲット 7 環境向けコード生成の順次実装](0003-tier1-build-targets.md)
- [root ADR 0097: 6 言語公式テストスイートの取得、分類、および継続的実行境界](0097-six-language-official-test-integration.md)
- [root ADR 0122](0122-windows-target-ci-release-and-nightly.md)
- [root ADR 0133](0133-twenty-popular-libraries-and-sampling-ci.md)
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（114 行目から 715 行目、コミット `016eac10`）
- `languages/haskell/e2e-shard.sh`（1 行目から 236 行目、コミット `016eac10`）
- [scripts/run-official-tests.sh](../../scripts/run-official-tests.sh)（87 行目から 100 行目、コミット `016eac10`）
