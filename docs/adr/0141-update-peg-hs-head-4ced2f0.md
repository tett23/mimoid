# ADR 0141: tett23/peg-hs HEAD (4ced2f0) への更新

Status: accepted

## 文脈

[ADR 0123](0123-update-peg-hs-head-7b924e0.md) で組み込んだ `tett23/peg-hs`（`7b924e0`）から上流 `origin/main` は `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`（PR #258）へ進んだ。
この間には `peg-hs ADR 0152` の実装（`53e7d6d`、PR #255）によるグリーンツリーからの純粋 CBOR 直接エンコードが含まれ、加えて調査と再ベンチマークの記録（PR #252、PR #253、PR #254、PR #256、PR #258、`475b863`、`abfdf09`）が追加された。

最新の `peg-hs` ランタイム改善を `mimoid` の `libpeghs` 利用側（`languages/common` および全言語クレート）へ取り込むため、ピン留めリビジョンを `4ced2f0` へ更新する。

## 調査した事項

`tett23/peg-hs` の `7b924e0..4ced2f0` をローカルクローンで確認した。
`packages/` 配下で変更があったファイルは次の 4 件（371 行追加、45 行削除）のみである。

- `packages/peg-cli/app/Embedded.hs`
- `packages/peg-runtime/src/Peg/Runtime/Cbor.hs`（`renderParseResultCborPure` と `renderInvalidUtf8ErrorCbor` の追加）
- `packages/peg-runtime/src/Peg/Runtime/Entry.hs`（`Peg.Runtime.Json` を経由せず `renderParseResultCborPure` と `renderInvalidUtf8ErrorCbor` を呼ぶよう変更）
- `packages/peg-runtime/test/Main.hs`

`packages/peg-clib/` および `scripts/build-peghs.sh` には差分がなく、公開 C ABI は後方互換であることを確かめた。

`mimoid` 内で `7b924e0` を参照している更新対象箇所を `rg -n "7b924e0" scripts/ languages/ .github/ docs/specifications.md README.md README.ja.md` で確認した。
対象は `scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`.github/workflows/official-tests.yml`、`.github/workflows/nightly.yml`、`docs/specifications.md`、`README.md`、および `README.ja.md` である。

## 実装すること

1. `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` を `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`、`VERSION` を `4ced2f0` に更新し、コメントに `ADR 0141` を追記する。
2. `scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`.github/workflows/official-tests.yml`、および `.github/workflows/nightly.yml` の `libpeghs` キャッシュと参照パス（および `ci.yml` のコメント）を `4ced2f0` へ更新する。
3. `docs/specifications.md`、`README.md`、および `README.ja.md` の `libpeghs` リビジョン記述を更新し、本 ADR へのリンクを追加する。

## 実装しないこと

- `scripts/fetch-release-parser.sh` が参照する固定リリースツール（`peg-hs v0.1.0-rc10` と `peg-runtime 0.1.0.0`）の配布方式変更は対象外とする。
- `.github/workflows/nightly.yml` の入力パラメータ追加など、リビジョン更新以外の変更は行わない。

## 不変条件

- `I1`: `scripts/fetch-libpeghs.sh` は `PEG_HS_REV=4ced2f077a70662ae7c5ee6ae9340bb416e0f51a` をピン留めし、`languages/.libpeghs/4ced2f0`（または `LIBPEGHS_CACHE_DIR`）へ `include/peghs.h` と `lib/libpeghs.a` を含む `libpeghs` を再現可能に構築する。
- `I2`: `languages/common` および言語クレート群は `libpeghs 4ced2f0` をリンクしてビルドおよび対象テストを通過する。
- `I3`: `scripts/`、`languages/`、`.github/`、`docs/specifications.md`、`README.md`、および `README.ja.md` に `7b924e0` への古い参照が残らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `PEG_HS_SRC` に `4ced2f0` の `peg-hs` を渡して `sh scripts/fetch-libpeghs.sh` を実行 | 指定先に `include/peghs.h` と `lib/libpeghs.a` が生成される | I1 |
| `LIBPEGHS_DIR` に `libpeghs 4ced2f0` を指定して対象クレートの検査およびテストを実行 | リンクして全件通過する | I2 |
| `rg -n "7b924e0" scripts/ languages/ .github/ docs/specifications.md README.md README.ja.md` を実行 | 一致が 0 件である | I3 |

## 受けいれ条件

- `A1`: `sh scripts/fetch-libpeghs.sh` で `libpeghs 4ced2f0` を構築でき、`LIBPEGHS_DIR` に `4ced2f0` を指定した状態で対象言語クレートの `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、および対象テストが通過する。
- `A2`: `sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、`sh scripts/test-ci-docs-only.sh`、`sh scripts/test-ci-budget.sh`、および `./bin/skipped-tests-count`（0 件）が通過する。
- `A3`: `adr-guard links --fix`、`adr-guard check-status`、`adr-guard check-numbers`、および `adr-guard check-range --allow-status origin/main HEAD` が通過する。

## テスト設計

- `PEG_HS_SRC=/Users/tett23/repositories/src/github.com/tett23/peg-hs` と `LIBPEGHS_CACHE_DIR` を指定して `sh scripts/fetch-libpeghs.sh` を実行し、`I1` を確かめる。
- `LIBPEGHS_DIR` に構築した `4ced2f0` を指定し、`common`、`scala3`、`ocaml`、`fsharp`、`idris2`、`emet`、`koka`（`adr0066` から `adr0107`）、および `haskell`（`adr0135`、`adr0136`、`adr0137`、`adr0139`、`adr0140`）の検査とテストを実行して `I2` と `A1` を確かめる。
- `rg` 検索で `I3` を確かめ、文書と CI スクリプト群および `adr-guard` と `./bin/skipped-tests-count` で `A2` と `A3` を確かめる。

## トレードオフ

[ADR 0123](0123-update-peg-hs-head-7b924e0.md) と同様、初回ビルド時に `ghc` と `cabal` によるソースビルドを要するが、CI キャッシュおよびローカル `ghq` クローン経由の構築により決定論的なリビジョン同期を維持する。

## 参考文献

- [ADR 0086](0086-integrate-peg-hs-head.md)
- [ADR 0094](0094-update-peg-hs-head-5c9e704.md)
- [ADR 0123](0123-update-peg-hs-head-7b924e0.md)
- `tett23/peg-hs` コミット `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`
- `tett23/peg-hs` コミット `53e7d6dadaf531c9e69d386f72d1db3b60253a18`（`peg-hs ADR 0152`）
