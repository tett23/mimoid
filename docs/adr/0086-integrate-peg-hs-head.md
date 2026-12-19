# ADR 0086: tett23/peg-hs HEAD (cd37a7c) の組み込みとソースビルド対応

Status: accepted

## 文脈

`mimoid` の Emet 外 6 言語フロントエンド（`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}`）および共通ラッパー `languages/common` は、[ADR 0023](0023-peghs-libpeghs-language-frontends.md) に基づき `tett23/peg-hs` の `libpeghs`（従来は `v0.1.0-rc10`）をリンクして動作している。
`tett23/peg-hs` の `HEAD`（`cd37a7cb4eae498d3a05cc8a9c91c4b210ad9582`）には、AST 生成を省略して CST とエラーのみを返す `PEGHS_JSON_CST` / `PEGHS_CBOR_CST`（`tett23/peg-hs ADR 0135`）や GHC ランタイムの初期割り当て領域拡大（`-A64m`）、分割メタ文法、`peg-grammar` 改善などが含まれる。
しかし、`cd37a7c` には GitHub Releases のビルド済みアーカイブが存在しないため、従来のリリースバイナリ取得前提の `scripts/fetch-libpeghs.sh` では取得できず、ローカルおよび CI で再現可能にソースビルドできる仕組みが必要である。

## 調査した事項

`tett23/peg-hs` の `v0.1.0-rc10` から `cd37a7cb4eae498d3a05cc8a9c91c4b210ad9582` までの差分を調査した結果、`packages/peg-clib/` の公開 C API には後方互換な拡張のみが加わっていた。
具体的には、`include/peghs.h` と `src/Peg/CLib.hs` で `enum` に `PEGHS_JSON_CST = 2` と `PEGHS_CBOR_CST = 3` が追加され、未知の `format` 値に対して `peghs_parse` が `-1` を返すようになった。
また、`cbits/peghs.c` の GHC ランタイム起動オプションが `--install-signal-handlers=no -A64m` となり、`scripts/build-peghs.sh` の出力レイアウト（`include/peghs.h`、`lib/libpeghs.a`、`lib/shared/libpeghs.{dylib,so}`、`LICENSE`、`licenses/`）には変更がなかった。

`mimoid` 側の参照箇所を調査した結果、`0.1.0-rc10` のバージョン文字列は `scripts/fetch-libpeghs.sh`、`scripts/build-languages.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml`、`scripts/package-compilers.sh`、`docs/specifications.md` に存在した。
`languages/common/src/peghs.rs` は `PEGHS_JSON` (0) を用いて `peghs_grammar_load`、`peghs_parse`、`peghs_free`、`peghs_version` を呼び出しており、CST のみを読む `parse_cst` では `PEGHS_JSON_CST` (2) を利用することで不要な AST パースを回避できる。

## 実装すること

1. `tett23/peg-hs` のピン留め先をフル 40 桁 SHA `cd37a7cb4eae498d3a05cc8a9c91c4b210ad9582`（キャッシュキー `cd37a7c`）へ更新する。
2. `scripts/fetch-libpeghs.sh` を更新し、既存キャッシュ（`languages/.libpeghs/cd37a7c` または `$HOME/.local/share/libpeghs/cd37a7c`）、`PEG_HS_SRC` からのソースビルド、`ghq` ローカルクローンからの一時 worktree ビルド、または `git fetch --depth 1` によるソース取得と `scripts/build-peghs.sh` 実行により、ローカルおよび CI で再現可能に `libpeghs` を構築できるようにする。
3. `scripts/build-languages.sh`、`languages/common/link.rs`、`.github/workflows/ci.yml` のキャッシュパス参照を `cd37a7c` へ更新し、CI の `languages` ジョブでソースビルドに必要な GHC/Cabal 環境とキャッシュを利用できるようにする。
4. `languages/common/src/peghs.rs` に `PEGHS_JSON_CST` を導入し、CST 解析専用の `parse_cst` で利用する（`parse_raw_json_bytes` は互換のため `PEGHS_JSON` を維持）。
5. `docs/specifications.md`、`README.md`、`README.ja.md` を最新化する。

## 実装しないこと

- `scripts/fetch-release-parser.sh` および `.github/workflows/compiler-release.yml` が参照する Emet 用の固定リリースツール（`peg-hs v0.1.0-rc10` CLI と `peg-runtime 0.1.0.0`）の配布アーカイブ取得方式自体の置き換えは、本 ADR の範囲外とする（`scripts/build-compiler.sh` のローカル動作確認は行う）。
- 各言語の `.hpeg` 文法自体の拡張や `PEGHS_CBOR_CST` への全面移行は行わない。

## 不変条件

- `I1`: `scripts/fetch-libpeghs.sh` は `PEG_HS_REV=cd37a7cb4eae498d3a05cc8a9c91c4b210ad9582` をピン留めし、`PEG_HS_SRC` 指定時および未指定時のいずれでも `include/peghs.h` と `lib/libpeghs.a` を含む `libpeghs` を `languages/.libpeghs/cd37a7c`（または `LIBPEGHS_CACHE_DIR`）へ再現可能に構築する。
- `I2`: `languages/common/src/peghs.rs` の `parse_cst` は `PEGHS_JSON_CST` (2) を用いて `peghs_parse` を呼び出し、既存の CST 解析およびエラー検出の振る舞いを維持する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 既存キャッシュ無しの状態で `PEG_HS_SRC` に `cd37a7c` を渡して `fetch-libpeghs.sh` を実行 | `languages/.libpeghs/cd37a7c/include/peghs.h` と `lib/libpeghs.a` が生成される | I1 |
| 空のソース文字列を `PeghsGrammar::parse_cst` に渡す | `syntax error` を返し、内部エラー（`rc < 0`）にならない | I2 |
| 有効な各言語ソースを `PeghsGrammar::parse_cst` に渡す | `PEGHS_JSON_CST` で CST が取得でき、`errors` が空で `Ok` を返す | I2 |

## 受けいれ条件

- `A1`: `PEG_HS_SRC=/Users/tett23/repositories/src/github.com/tett23/peg-hs sh scripts/fetch-libpeghs.sh` で `libpeghs` が構築でき、`languages/common` および全 6 言語クレート（`haskell`、`scala3`、`ocaml`、`fsharp`、`koka`、`idris2`）の `cargo test --locked` と `cargo clippy --locked --all-targets -- -D warnings` がすべて通る。
- `A2`: `adr-guard check-status && adr-guard check-numbers && adr-guard links && sh scripts/ci/docs-refs.sh` がすべてエラーなく通る。

## テスト設計

- `languages/common/tests/peghs_smoke.rs` に、`ADR 0086 I2` として `parse_cst` が `PEGHS_JSON_CST` 経路で正常入力を受理し、構文エラー入力を拒否することを検証するテストを追加する。
- `sh scripts/fetch-libpeghs.sh` 実行後、`languages/common` および全 6 言語クレートで `cargo test --locked` と `cargo clippy --locked --all-targets -- -D warnings` を実行して `A1` を検証する。
- `adr-guard` と `scripts/ci/docs-refs.sh` で `A2` を検証する。

## トレードオフ

`v0.1.0-rc10` のようにビルド済み tarball が GitHub Releases に存在しないため、キャッシュが無い初回環境では `ghc` と `cabal` によるソースビルド時間が必要になる。
その代わり、ローカルの `ghq` クローンまたは `git fetch --depth 1` による正確なコミット固定とキャッシュ再利用により、未リリースの `peg-hs` HEAD を決定論的に組み込める。

## 参考文献

- `tett23/peg-hs` [ADR 0113](0113-zero-skipped-tests-budget.md): `docs/adr/0113-c-library-of-the-grammar-interpreter.md`
- `tett23/peg-hs` [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md): `docs/adr/0135-parse-without-the-ast-and-widen-the-allocation-area-in-libpeghs.md`
- [ADR 0023](0023-peghs-libpeghs-language-frontends.md)
