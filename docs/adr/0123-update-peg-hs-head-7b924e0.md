# ADR 0123: tett23/peg-hs HEAD (7b924e0) への更新

Status: accepted-pending

## 文脈

[ADR 0094](0094-update-peg-hs-head-5c9e704.md) で組み込んだ `tett23/peg-hs`（`5c9e704`）から上流 `origin/main` は `7b924e0cf395b12bd7a2484c07a510199daa4201`（PR #251、`peg-hs ADR 0145` / `0147` / `0149` / `0150` のパックラットランタイム高速化・メモリ常駐改善・`Peg.Runtime.Cbor.Direct` 最適化および `peg-hs ADR 0136` 完了を含む）へ進んだ。

最新の `peg-hs` ランタイム改善を `mimoid` の `libpeghs` 利用側（`languages/common` および全言語クレート）へ取り込むため、ピン留めリビジョンを `7b924e0` へ更新する。

## 調査した事項

`tett23/peg-hs` の `5c9e704` から `7b924e0` までの差分を調べた結果、`packages/peg-clib/`（`include/peghs.h` を含む C ABI 公開境界）および `scripts/build-peghs.sh` には変更がなく、公開 C API は後方互換であることを確かめた。主な変更は `packages/peg-runtime/` 配下の `Peg.Runtime.Internal`、`Peg.Runtime.Cbor`、`Peg.Runtime.Cbor.Direct`、`Peg.Runtime.Syntax`、およびテスト群である。

また、リポジトリ内で `5c9e704` を参照している箇所は `scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/{ci,official-tests,nightly}.yml`、`docs/specifications.md`、`README.md`、および `README.ja.md` であることを確認した。

## 実装すること

1. `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` を `7b924e0cf395b12bd7a2484c07a510199daa4201`、`VERSION` を `7b924e0` に更新する。
2. `scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`.github/workflows/official-tests.yml`、および `.github/workflows/nightly.yml` の `libpeghs` キャッシュと参照パスを `7b924e0` へ更新する。
3. `docs/specifications.md`、`README.md`、および `README.ja.md` の `libpeghs` リビジョン記述を更新する。

## 実装しないこと

- `scripts/fetch-release-parser.sh` が参照する固定リリースツール（`peg-hs v0.1.0-rc10` と `peg-runtime 0.1.0.0`）の配布方式変更は対象外とする。

## 不変条件

- `I1`: `scripts/fetch-libpeghs.sh` は `PEG_HS_REV=7b924e0cf395b12bd7a2484c07a510199daa4201` をピン留めし、`languages/.libpeghs/7b924e0`（または `LIBPEGHS_CACHE_DIR`）へ `include/peghs.h` と `lib/libpeghs.a` を含む `libpeghs` を再現可能に構築する。
- `I2`: `languages/common` および言語クレート群は `libpeghs 7b924e0` をリンクしてビルドおよびテストを通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `PEG_HS_SRC` に `7b924e0` の `peg-hs` を渡して `sh scripts/fetch-libpeghs.sh` を実行 | `languages/.libpeghs/7b924e0/{include/peghs.h,lib/libpeghs.a}` が生成される | I1 |
| `LIBPEGHS_DIR="$PWD/languages/.libpeghs/7b924e0"` で `languages/Cargo.toml` のテストを実行 | `libpeghs 7b924e0` をリンクして全件通過する | I2 |

## 受けいれ条件

- `A1`: `sh scripts/fetch-libpeghs.sh` で `libpeghs 7b924e0` を構築でき、`languages/Cargo.toml` ワークスペースの `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、および `cargo test --all-targets` が通過する。
- `A2`: `adr-guard check-status && adr-guard check-numbers && sh scripts/ci/docs-refs.sh` が通過する。

## テスト設計

- `sh scripts/fetch-libpeghs.sh` 実行後、`LIBPEGHS_DIR="$PWD/languages/.libpeghs/7b924e0"` を指定して `languages/Cargo.toml` のフォーマット・Clippy・全テストを実行し、`I1`、`I2`、および `A1` を確かめる。
- `adr-guard` と `scripts/ci/docs-refs.sh` で `A2` を確かめる。

## トレードオフ

[ADR 0094](0094-update-peg-hs-head-5c9e704.md) と同様、初回ビルド時に `ghc` と `cabal` によるソースビルドを要するが、CI キャッシュおよびローカル `ghq` クローン経由の構築により決定論的なリビジョン同期を維持する。

## 参考文献

- [ADR 0086](0086-integrate-peg-hs-head.md)
- [ADR 0094](0094-update-peg-hs-head-5c9e704.md)
- `tett23/peg-hs` コミット `7b924e0cf395b12bd7a2484c07a510199daa4201`
