# ADR 0479: テストバイナリの OS 別単一ビルドと CI shard 間の共有

Status: proposed

## 文脈

現在の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) では、`haskell-e2e` の全 60 ジョブと `language-tests` の各 shard ジョブが、それぞれ独立したランナー上で毎回ゼロから Rust のテストバイナリをコンパイルしている。
そのため、同じコミットかつ同じ OS のテストを実行しているにもかかわらず、外部依存クレートと `mimoid` 本体クレートと対象言語クレートのコンパイルが shard 数だけ重複して走っている。

特に `macos-15` ランナーは同時実行上限が 5 ジョブに限られるため、各 shard が 100 秒前後のビルド時間を費やすことは 5 分タイムアウトの超過と数時間規模のキュー待ち悪化を招く。
本 ADR は、OS と対象言語の組ごとにテストバイナリとコンパイラバイナリを 1 回だけビルドし、圧縮成果物アーカイブによって `haskell-e2e` と `language-tests` の全 shard へ共有する構造と、動的ライブラリ経路、コミット一致検証、および保持期限の境界を定める。

## 調査した事項

`origin/main`（コミット `016eac10`）の [.github/workflows/ci.yml](../../.github/workflows/ci.yml) と関連クレートを確認し、重複ビルドの構造を確かめた。

1. `haskell-e2e` ジョブ（`ci.yml` 540 行目から 631 行目）は `ubuntu-latest` の 32 shard と `macos-15` の 28 shard の計 60 ジョブを起動し、590 行目から 597 行目で全ジョブが毎回 `cargo +stable test --manifest-path "languages/haskell/Cargo.toml" "${args[@]}" --no-run` を実行している。
2. `language-tests` ジョブ（`ci.yml` 634 行目から 714 行目）は `languages/<lang>/test-seconds.txt` を持つ言語（`fsharp` 1 件、`scala3` 1 件、`ocaml` 3 件、`koka` 4 件）について `ubuntu-latest` と `macos-15` の両方で各ジョブが `cargo +stable test`（693 行目から 694 行目）を再ビルド込みで実行している。
3. `languages/*/Cargo.toml` の全 8 クレートは独立した `[workspace]` を宣言しており（例として `languages/haskell/Cargo.toml` 6 行目）、`ci.yml` には `rust` ジョブの `linker/target` を除いて各言語の `target/` キャッシュが存在しない。

`docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）の実測ログから、ビルド時間の内訳を確認した。

- PR #361 の `haskell-e2e (macos-15, 4)`（job `164770642735`）はコンパイルに 114.2 秒、テスト本体に 171.1 秒を要し、初期セットアップ 24 秒と合わせて 5 分枠を超過し `cancelled` となった。
- PR #359 の `language-tests (macos-15, ocaml, 1)`（job `164755160245`）はコンパイル 33.1 秒、PR #355 の `fsharp, 1`（job `164743807830`）はコンパイル 32.5 秒、PR #356 の `koka, 2`（job `164744127345`）はコンパイル 25.0 秒を費やしていた。
- 同調査では、`haskell-e2e` の `macos-15`（28 shard）だけで 27 回分の重複ビルド（27 × 114.2 秒 = 約 3,083 秒、約 51 分）を削減できると試算（未実測）している。

共有アーカイブの実装方式を確かめるため、テストバイナリの実行時依存を調査した。

- `languages/haskell/tests/adr0120.rs`（142 行目）や `languages/haskell/tests/e2e.rs`（395 行目）を含む 6 言語の統合テストは、`env!("CARGO_BIN_EXE_mimoid-<lang>")`（Haskell は `mimoid-hs`）によりコンパイル時の絶対パスでコンパイラバイナリを参照している。
- `languages/common/link.rs`（74 行目から 79 行目）は `LIBPEGHS_STATIC` 未指定時に `dylib=peghs` を動的リンクし、`-Wl,-rpath,<shared_dir>`（`$LIBPEGHS_DIR/lib/shared`）をバイナリへ埋め込む。
- `languages/haskell/e2e-run.sh`（23 行目から 26 行目）は実行時に `LD_LIBRARY_PATH` と `DYLD_FALLBACK_LIBRARY_PATH` を `$LIBPEGHS_DIR/lib/shared` へ向けて設定し、各テストバイナリを直接起動している。
- 共有手段として、`cargo-nextest archive`（`--archive-file` と `--partition`）はテストバイナリと動的ライブラリと `OUT_DIR` 1 階層を圧縮アーカイブ化して再ビルドなしで並列実行できるが、既存の `e2e-shard.sh`（重み付き 2 レーン並列と `alone` 排他制御）や `language-tests.sh` とは分割単位が異なる。

## 実装すること

### 1. OS と言語単位のビルドジョブ新設

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) に `build-languages` ジョブを追加し、`changes` ジョブの `has_languages == 'true'` 時に、対象 OS と対象言語ごとに 1 回だけテストバイナリと `mimoid-<lang>` バイナリをビルドする。
ビルド時には `CARGO_INCREMENTAL=0` と `CARGO_PROFILE_TEST_DEBUG=0` を統一し、`languages/<lang>/Cargo.toml` に対して `cargo +stable test --manifest-path "languages/${{ matrix.lang }}/Cargo.toml" --all-targets --no-run --message-format=json-render-diagnostics`（および `languages` が消費する `mimoid-<lang>` バイナリ生成）を実行する。

### 2. 圧縮アーカイブによる配布と `cargo-nextest archive` の位置づけ

ビルドジョブは、コンパイル済みテストバイナリ群、`target/debug/mimoid-<lang>`（Haskell は `mimoid-hs`）、ターゲット名とバイナリパスの対応表（`executables.tsv`）、およびビルド対象コミットを記録した `COMMIT_SHA` を `.tar.zst` 形式で圧縮し、`actions/upload-artifact` で共有する。
この方式により、`haskell-e2e` は既存の `languages/haskell/e2e-shard.sh` と `languages/haskell/e2e-run.sh` による `alone` 排他と 2 レーン並列をそのまま維持でき、`language-tests` も `languages/<lang>/test-seconds.txt` に基づくテストバイナリ直接実行へ切り替えられる。

なお、`language-tests` の分割管理を `test-seconds.txt` から均等件数分割へ移行する場合は、`cargo nextest archive --archive-file` でアーカイブを生成し下流で `cargo nextest run --archive-file ... --partition count:i/n` を呼ぶ方式へ差し替えられる境界を保つ。
その場合でも、`build-languages` から 1 回ビルドして下流 shard へ配布するジョブ依存関係とコミット一致検証および保持期限の規則は同一とする。

### 3. `libpeghs` 動的ライブラリ経路とワークスペース配置の整合

ビルドジョブと全消費ジョブ（`languages`、`haskell-e2e`、`language-tests`）は、すべて `Cache libpeghs` ステップにより同一のワークスペース相対パス `languages/.libpeghs/b4d5179` へライブラリを復元する。
消費ジョブではテストバイナリの展開先を `languages/<lang>/target/debug/` に固定し、実行前に `LIBPEGHS_DIR="$PWD/languages/.libpeghs/b4d5179"` とともに `LD_LIBRARY_PATH`（Linux）および `DYLD_FALLBACK_LIBRARY_PATH`（macOS）を `$LIBPEGHS_DIR/lib/shared` へ設定する。

これにより、テストバイナリに埋め込まれた `env!("CARGO_BIN_EXE_mimoid-<lang>")` のパスと `-Wl,-rpath` が指す `libpeghs` 共有ライブラリの双方が、再コンパイルや再リンクなしで解決される。
展開時または `libpeghs` 未取得時には明示的に非ゼロ終了し、暗黙の再ビルドへフォールバックしない。

### 4. 厳密なコミット一致とアーカイブ保持期限

ビルドジョブとすべての下流ジョブは `actions/checkout` で明示的に `ref: ${{ github.sha }}`（ワークフロー開始時の同一コミット）を取得する。
ビルドジョブは `git rev-parse HEAD` をアーカイブ内の `COMMIT_SHA` ファイルに保存し、下流ジョブは展開直後に現在の `git rev-parse HEAD` と `COMMIT_SHA` を比較し、不一致であればテストを実行せず即座に失敗させる。

ビルドジョブの `actions/upload-artifact` には `retention-days: 1` を設定し、一時的なテストバイナリ群が GitHub Actions のアーティファクト保存容量を圧迫しないようにする。
`ci` ゲートジョブ（`ci.yml` 716 行目から 729 行目）の `needs` と `GATE_NAMES` には `build-languages` を追加し、ビルドジョブの失敗やキャンセルを見逃さないようにする。

## 実装しないこと

- ルートの `rust`、`rc-balance`、`small-first-arena` 各ジョブ間のビルド成果物共有。
- `Swatinem/rust-cache` による `languages/*/target` の恒久キャッシュ（キャッシュ容量 10 GB 上限の評価が必要なため別 ADR とする）。
- `macos-15` と `ubuntu-latest` の OS 間または異なる CPU アーキテクチャ間でのバイナリ共有。

## 不変条件

- I1: 変更された言語について、テストバイナリおよび `mimoid-<lang>` のコンパイルは同一ワークフロー実行内で OS と言語の組ごとに高々 1 回（`build-languages` のみ）だけ実行され、`haskell-e2e` と `language-tests` の各 shard ジョブは `cargo test` によるビルドを行わない。
- I2: テストバイナリのアーカイブに含まれる `COMMIT_SHA` は全下流ジョブの `git rev-parse HEAD` と一致し、不一致の入力に対して下流ランナーはテストを実行せず終了コード 1 で失敗する。
- I3: 下流ジョブの実行環境は `LIBPEGHS_DIR="$PWD/languages/.libpeghs/b4d5179"` と `LD_LIBRARY_PATH`（Linux）および `DYLD_FALLBACK_LIBRARY_PATH`（macOS）を設定して `languages/<lang>/target/debug/` へバイナリを展開し、`libpeghs` 動的ライブラリと `mimoid-<lang>` を解決できない場合は非ゼロで終了する。
- I4: テストバイナリ配布用の `actions/upload-artifact` 定義はすべて `retention-days: 1` を持ち、ゲートジョブ `ci` は `build-languages` を必須対象に含める。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 同一コミット `sha` のアーカイブを受信した shard | `COMMIT_SHA` 照合に成功し再ビルドなしでテストを実行する | I1, I2 |
| 異なるコミット `sha2` の `COMMIT_SHA` を持つアーカイブ | 照合失敗によりテストを実行せず終了コード 1 で停止する | I2 |
| `languages/.libpeghs/b4d5179/lib/shared` が欠落した状態 | `libpeghs` 経路検証が非ゼロ終了する | I3 |
| アーカイブと `libpeghs` が揃った `haskell-e2e` と `language-tests` | `cargo` を起動せず `CARGO_BIN_EXE` と `libpeghs` を解決して完了する | I1, I3 |
| `ci.yml` の `upload-artifact` と `ci` ゲート設定 | `retention-days: 1` が設定され `GATE_NAMES` に `build-languages` が含まれる | I4 |

## 受けいれ条件

- A1: `haskell-e2e` と `language-tests` の各 shard ログに `Compiling` 出力および `cargo` によるコンパイル実行が存在せず、`build-languages` のみがコンパイルを実行する。
- A2: `COMMIT_SHA` 不一致と `libpeghs` 欠落を模したテストケースで、検証スクリプトが終了コード 1 で失敗する。
- A3: `build-languages` のアーティファクト定義に `retention-days: 1` が設定され、`ci` ゲートが `build-languages` の失敗時に非ゼロ終了する。

## テスト設計

- `adr0479_i1_shard_runner_executes_without_cargo_rebuild`: ダミーの `PATH`（`cargo` が呼ばれると即座に異常終了するラッパー）を置いた状態で共有アーカイブを展開して shard 実行スクリプトを呼び出し、`cargo` を一度も起動せずにテストバイナリと `mimoid-<lang>` を実行できることを検証する。
- `adr0479_i2_archive_rejects_commit_mismatch`: アーカイブ内の `COMMIT_SHA` を別コミット値へ書き換えた入力で shard 検証スクリプトを実行し、テスト本体を起動せずに終了コード 1 で失敗することを確かめる。
- `adr0479_i3_libpeghs_env_and_missing_shared_dir`: `LIBPEGHS_DIR` 未設定または `lib/shared` 欠落状態で起動前検査が非ゼロ終了し、正しい `languages/.libpeghs/b4d5179` 配置下では `LD_LIBRARY_PATH` と `DYLD_FALLBACK_LIBRARY_PATH` が設定されることを検証する。
- `adr0479_i4_ci_workflow_retention_and_gate`: `scripts/ci/test.sh` で `.github/workflows/ci.yml` のビルド成果物アップロード定義が `retention-days: 1` を持つこと、`actions/checkout` に `ref: ${{ github.sha }}` が指定されていること、および `GATE_NAMES` に `build-languages` が含まれることを検査する。

## トレードオフ

`build-languages` ジョブを上流へ置くことで、単一の言語テストしか走らない変更では「チェックアウト、Rust セットアップ、圧縮アップロード、各 shard での展開」という直列の段が増え、小規模言語ではアーティファクト転送の数秒が上乗せされる。
しかし、28 shard 以上の並列実行を持つ `haskell-e2e` や複数 shard を持つ `koka` と `ocaml` では、全 shard での重複ビルド（`macos-15` の `haskell-e2e` だけで 114.2 秒 × 27 回 = 約 3,083 秒の試算、未実測）が消えるため、総計算時間と `macos-15` キュー占有時間の大幅な削減が見込める。

また、`cargo-nextest archive` の `--partition` に完全移行せず `.tar.zst` アーカイブを標準としたことで、圧縮と展開および `executables.tsv` 管理のスクリプト保守が残る一方、全 shard への `cargo-nextest` 導入コストを省きつつ `e2e-shard.sh` の重み付き 2 レーン並列を保てる。

## 参考文献

- `docs/research/2027-01-02-ci-speedup-options.md`（PR #364、コミット `13e97e39`、`origin/main` 未マージ）
- `cargo-nextest` 公式ドキュメント, *Archiving and reusing builds*, https://nexte.st/docs/ci-features/archiving （`docs/research/2027-01-02-ci-speedup-options.md` `[P5]` 経由、参照日: 2027-01-02）
- [root ADR 0023: peg-hs v0.1.0-rc10（libpeghs）組み込みによる Emet 外 6 言語フロントエンドの再現可能 Rust ビルド基盤](0023-peghs-libpeghs-language-frontends.md)
- [root ADR 0025: 言語別独立プロジェクトに対応した CI の差分ビルド最適化](0025-per-language-independent-ci-filtering.md)
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)（340 行目から 729 行目、コミット `016eac10`）
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml) 以外の参照先（いずれもコミット `016eac10`）: [languages/common/link.rs](../../languages/common/link.rs)（5 行目から 79 行目）、`languages/haskell/e2e-run.sh`（1 行目から 84 行目）、[languages/haskell/Cargo.toml](../../languages/haskell/Cargo.toml)（1 行目から 37 行目）
