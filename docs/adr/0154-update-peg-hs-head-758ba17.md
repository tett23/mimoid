# ADR 0154: tett23/peg-hs HEAD (758ba17) への更新

Status: superseded [{"part":null,"by":["docs/adr/0254-update-peg-hs-head-b4d5179.md"],"kind":"replace"}]

## 文脈

[ADR 0141](0141-update-peg-hs-head-4ced2f0.md) で組み込んだ `tett23/peg-hs`（`4ced2f0`）から上流 `origin/main` は `758ba17ac10421e1ed44ac19466b00e566a635e8`（PR #264）へ進んだ。
この間には `Entry.hs` の Direct CBOR への切り替えと `mimoid` ピン留めの `1a5382d` への更新（`3ab4819`、PR #262、`tett23/peg-hs ADR 0153` および `tett23/peg-hs ADR 0155`）、`SyntaxError` と `Ctx` の参照循環解消および `evalBody#` 深さ 0 経路の特殊化（`0cb3b4e`、PR #263、`tett23/peg-hs ADR 0156`）、ならびに任意選択のアリーナ方式 Rust バックエンド `Peg.Codegen.Rust` の追加（`d785109` および `efbfcfd`、PR #264、`tett23/peg-hs ADR 0154`）が含まれる。

そのため、最新の `peg-hs` ランタイム改善を `mimoid` の `libpeghs` 利用側（`languages/common` および全言語クレート）へ取り込むため、ピン留めリビジョンを `758ba17` へ更新する。

## 調査した事項

`tett23/peg-hs` の `4ced2f0..758ba17` をローカルクローンで確認した。
`packages/` および関連スクリプト配下で変更があったファイルは次の 13 件（3151 行追加、62 行削除）である。

- `packages/peg-runtime/src/Peg/Runtime/Entry.hs`（`renderParseResultCborPure` の呼び出しを `Peg.Runtime.Cbor.Direct` の `renderParseResultCbor` へ切り替え）
- `packages/peg-runtime/src/Peg/Runtime/Internal.hs`（`SyntaxError` と `Ctx` の参照循環解消および `evalBody#` の `depth == 0` 経路特殊化）
- `packages/peg-runtime/test/Main.hs`
- `packages/peg-cli/app/Embedded.hs`
- `packages/peg-cli/app/Command/Gen.hs`、`packages/peg-cli/test/Main.hs`、`packages/peg-cli/test/golden/help-gen.txt`
- `packages/peg-codegen/peg-codegen.cabal`、`packages/peg-codegen/src/Peg/Codegen/Rust.hs`、`packages/peg-codegen/test/Main.hs`、`packages/peg-codegen/test/Rust.hs`
- `scripts/build-mimoid-parser.sh`、`scripts/test-entry-parity.sh`

一方、`packages/peg-clib/` および `scripts/build-peghs.sh` には差分がなく（`git diff --stat 4ced2f0..758ba17 -- packages/peg-clib/ scripts/build-peghs.sh` が空出力）、公開 C ABI およびビルドスクリプトは変更されていないことを確かめた。

また、`mimoid` 内で `4ced2f0` を参照している更新対象箇所を `rg -n "4ced2f0" scripts/ languages/ .github/ docs/specifications.md README.md README.ja.md` で確認した。
対象は `scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`.github/workflows/compiler-release.yml`、`.github/workflows/official-tests.yml`、`.github/workflows/nightly.yml`、`docs/specifications.md`、`README.md`、および `README.ja.md` である。
なお、`docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md` は時点記録の調査文書であるため更新対象に含めない。

## 実装すること

1. `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` を `758ba17ac10421e1ed44ac19466b00e566a635e8`、`VERSION` を `758ba17` に更新し、コメントに `ADR 0154` を追記する。
2. `scripts/build-languages.sh`、`scripts/package-compilers.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`.github/workflows/compiler-release.yml`、`.github/workflows/official-tests.yml`、および `.github/workflows/nightly.yml` の `libpeghs` キャッシュと参照パス（および `ci.yml` のコメント）を `758ba17` へ更新する。
3. `docs/specifications.md`、`README.md`、および `README.ja.md` の `libpeghs` リビジョン記述を更新し、本 ADR へのリンクを追加する。

## 実装しないこと

- `scripts/fetch-release-parser.sh` が参照する固定リリースツール（`peg-hs v0.1.0-rc10` と `peg-runtime 0.1.0.0`）の配布方式変更は対象外とする。
- `tett23/peg-hs` で追加された Rust アリーナコード生成バックエンド（`Peg.Codegen.Rust`）の `mimoid` 側フロントエンドへの導入は対象外とする。
- `docs/research/` 配下の既存の調査記録は書き換えない。

## 不変条件

- `I1`: `scripts/fetch-libpeghs.sh` は `PEG_HS_REV=758ba17ac10421e1ed44ac19466b00e566a635e8` をピン留めし、`languages/.libpeghs/758ba17`（または `LIBPEGHS_CACHE_DIR`）へ `include/peghs.h` と `lib/libpeghs.a` を含む `libpeghs` を再現可能に構築する。
- `I2`: `languages/common` および言語クレート群は `libpeghs 758ba17` をリンクしてビルドおよび対象テストを通過する。
- `I3`: `scripts/`、`languages/`、`.github/`、`docs/specifications.md`、`README.md`、および `README.ja.md` に `4ced2f0` への古い参照が残らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `PEG_HS_SRC` に `758ba17` の `peg-hs` を渡して `sh scripts/fetch-libpeghs.sh` を実行 | 指定先に `include/peghs.h` と `lib/libpeghs.a` が生成される | I1 |
| `LIBPEGHS_DIR` に `libpeghs 758ba17` を指定して対象クレートの検査およびテストを実行 | リンクして全件通過する | I2 |
| `rg -n "4ced2f0" scripts/ languages/ .github/ docs/specifications.md README.md README.ja.md` を実行 | 一致が 0 件である | I3 |

## 受けいれ条件

- `A1`: `sh scripts/fetch-libpeghs.sh` で `libpeghs 758ba17` を構築でき、`LIBPEGHS_DIR` に `758ba17` を指定した状態で対象言語クレートの `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、および対象テストが通過する。
- `A2`: `sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、`sh scripts/test-ci-docs-only.sh`、`sh scripts/test-ci-budget.sh`、および `./bin/skipped-tests-count`（0 件）が通過する。
- `A3`: `adr-guard links`、`adr-guard check-status`、`adr-guard check-numbers`、および `adr-guard check-range --allow-status origin/main HEAD` が通過する。

## テスト設計

- `PEG_HS_SRC=/Users/tett23/repositories/src/github.com/tett23/peg-hs` と `LIBPEGHS_CACHE_DIR="$HOME/.local/share/libpeghs/758ba17"` を指定して `sh scripts/fetch-libpeghs.sh` を実行し、`include/peghs.h` と `lib/libpeghs.a` の生成で `I1` を確かめる。
- `LIBPEGHS_DIR="$HOME/.local/share/libpeghs/758ba17"` を指定し、`common`、`scala3`、`fsharp`、`idris2`、`emet`（`.gitignore` 対象の外部標準ライブラリが無い `ocaml` と `koka` は除く）、および `haskell`（`adr0135`、`adr0136`、`adr0137`、`adr0139`、`adr0140`、`adr0152`）の検査とテストを実行して `I2` と `A1` を確かめる。
- `rg` 検索で `I3` を確かめ、文書と CI スクリプト群および `adr-guard` と `./bin/skipped-tests-count` で `A2` と `A3` を確かめる。

## トレードオフ

[ADR 0141](0141-update-peg-hs-head-4ced2f0.md) と同様、初回ビルド時に `ghc` と `cabal` によるソースビルドを要するが、CI キャッシュおよびローカル `ghq` クローン経由の構築により決定論的なリビジョン同期を維持する。

## 参考文献

- [ADR 0086](0086-integrate-peg-hs-head.md)
- [ADR 0094](0094-update-peg-hs-head-5c9e704.md)
- [ADR 0123](0123-update-peg-hs-head-7b924e0.md)
- [ADR 0141](0141-update-peg-hs-head-4ced2f0.md)
- `tett23/peg-hs` コミット `758ba17ac10421e1ed44ac19466b00e566a635e8`
- `tett23/peg-hs` コミット `3ab4819c45f226ae5bbe1f5a1f159982b206c37e`（`tett23/peg-hs ADR 0153`、`tett23/peg-hs ADR 0155`）
- `tett23/peg-hs` コミット `0cb3b4e6d2300d3a2b9d646e863d577dfe55b26f`（`tett23/peg-hs ADR 0156`）
- `tett23/peg-hs` コミット `d785109ce96b8bb5c1739a54990f4b4065c8eef7` および `efbfcfdb5d4b1ebe98c69144415fb37588520f10`（`tett23/peg-hs ADR 0154`）
