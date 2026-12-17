# ADR 0094: tett23/peg-hs HEAD (5c9e704) への更新と emet HEAD ビルド互換確認

Status: proposed

## 文脈

[ADR 0086](0086-integrate-peg-hs-head.md) で組み込んだ `tett23/peg-hs`（`cd37a7c`）のその後、上流の `origin/main` は `5c9e7040092eca6a0a7844a957aa81eaf4e2c44d`（PR #236、`peg-hs ADR 0144` の direct CBOR エンコードおよび `peg-hs ADR 0146` の nonmoving GC 有効化を含む）へ進んだ。
また `tett23/emet` の HEAD（`3591059`）も `scripts/setup-peg-hs.sh` で `peg-hs` リビジョン `5c9e7040092eca6a0a7844a957aa81eaf4e2c44d` をピン留めしている。
`mimoid` の `libpeghs` 参照も `5c9e704` に揃えることで、最新の `peg-hs` 改善を取り込みつつ、`emet` HEAD と同一の `libpeghs` ビルド成果物を共有してビルドおよび検証を行えるようにする必要がある。

## 調査した事項

`tett23/peg-hs` の `cd37a7c` から `5c9e704` までの `packages/peg-clib/` および `scripts/` の差分を調べた結果、変更は `packages/peg-clib/cbits/peghs.c` の GHC ランタイム起動オプションへの `--nonmoving-gc` 追加（`peg-hs ADR 0146`）、テスト、および文書のみであり、`include/peghs.h` と公開 C API には非互換な変更がないことを確かめた。

また、`tett23/emet` HEAD（`3591059`）は `Cargo.toml` の `peghs` 機能有効化時に `PEGHS_LIB_DIR` から `libpeghs` をリンクしてビルド・テストできることを確かめた。

## 実装すること

1. `scripts/fetch-libpeghs.sh` の `PEG_HS_REV` を `5c9e7040092eca6a0a7844a957aa81eaf4e2c44d`、`VERSION` を `5c9e704` に更新する。
2. `scripts/build-languages.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、および `scripts/package-compilers.sh` の `libpeghs` キャッシュと参照パスを `5c9e704` へ更新する。
3. `docs/specifications.md`、`README.md`、`README.ja.md` の `libpeghs` リビジョン記述を更新する。

## 実装しないこと

- `scripts/fetch-release-parser.sh` が参照する固定リリースツール（`peg-hs v0.1.0-rc10` と `peg-runtime 0.1.0.0`）自体の配布方式変更は対象外とする。

## 不変条件

- `I1`: `scripts/fetch-libpeghs.sh` は `PEG_HS_REV=5c9e7040092eca6a0a7844a957aa81eaf4e2c44d` をピン留めし、`languages/.libpeghs/5c9e704`（または `LIBPEGHS_CACHE_DIR`）へ `include/peghs.h` と `lib/libpeghs.a` を含む `libpeghs` を再現可能に構築する。
- `I2`: `languages/common` および全 6 言語クレートは `libpeghs 5c9e704` をリンクしてビルドおよびテストを通過する。
- `I3`: `tett23/emet` HEAD は `PEGHS_LIB_DIR` に `libpeghs 5c9e704` を指定した `--features peghs` ビルドおよびテストを通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `PEG_HS_SRC` に `5c9e704` の `peg-hs` を渡して `sh scripts/fetch-libpeghs.sh` を実行 | `languages/.libpeghs/5c9e704/{include/peghs.h,lib/libpeghs.a}` が生成される | I1 |
| `languages/common` および 6 言語クレートで `cargo test` を実行 | `libpeghs 5c9e704` をリンクして全件通過する | I2 |
| `emet` HEAD で `PEGHS_LIB_DIR=.../5c9e704` を指定して `cargo build --features peghs` を実行 | ビルドに成功する | I3 |

## 受けいれ条件

- `A1`: `sh scripts/fetch-libpeghs.sh` で `libpeghs 5c9e704` を構築でき、`languages/common` と全 6 言語クレートの `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、および `cargo test --all-targets` が通過する。
- `A2`: `tett23/emet` HEAD が `libpeghs 5c9e704` を用いて `--features peghs` でビルドできる。
- `A3`: `adr-guard check-status && adr-guard check-numbers && adr-guard links && sh scripts/ci/docs-refs.sh` が通過する。

## テスト設計

- `sh scripts/fetch-libpeghs.sh` 実行後、`languages/common` および全 6 言語クレートのテストを実行して `I1`、`I2`、および `A1` を確かめる。
- `tett23/emet` リポジトリで `PEGHS_LIB_DIR` に `languages/.libpeghs/5c9e704` を渡して `cargo build --features peghs` と `cargo test --features peghs --lib` を実行して `I3` と `A2` を確かめる。
- `adr-guard` と `scripts/ci/docs-refs.sh` で `A3` を確かめる。

## トレードオフ

[ADR 0086](0086-integrate-peg-hs-head.md) と同様、初回ビルド時に `ghc` と `cabal` によるソースビルドを要するが、CI キャッシュおよびローカル `ghq` クローン経由の構築により決定論的なリビジョン同期を維持する。

## 参考文献

- [ADR 0086](0086-integrate-peg-hs-head.md)
- `tett23/peg-hs` ADR 0146: `docs/adr/0146-threaded-rts-and-nonmoving-gc.md`
