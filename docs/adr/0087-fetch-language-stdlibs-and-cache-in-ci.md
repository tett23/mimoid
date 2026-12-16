# ADR 0087: 外部言語標準ライブラリの取得スクリプト分離と CI キャッシュ

Status: accepted

## 文脈

[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) および [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) により、Koka（`languages/koka/lib/std/`）および OCaml（`languages/ocaml/lib/stdlib/`）の標準ライブラリソースをコンパイラへ組み込む構成を導入した。
しかし、外部リポジトリから取得したソースコード一式を本リポジトリへ直接コミットすると、リポジトリサイズが増大し、他言語コードと独自実装コードの境界が曖昧になる。

一方、F# の `languages/fsharp/lib/FSharpCore.fs`、Haskell の `languages/haskell/lib/`、および Scala 3 の `languages/scala3/lib/` は Mimoid 向けに新規記述された最小実装であり、外部リポジトリのコピーではない。
本 ADR は、`koka-lang/koka` および `ocaml/ocaml` から複製した外部標準ライブラリをリポジトリから除外し、取得スクリプトと `.gitignore` と CI キャッシュへ移行する仕様を定める。

## 決定すること

- 新設する `scripts/fetch-lang-libs.sh` により、ピン留めされたコミット（Koka は `6ae33558b7e2d92d7f2799b02a5c0f6daa84f616`、OCaml は `c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d`）から `languages/koka/lib/std/`、`languages/koka/lib/LICENSE`、`languages/ocaml/lib/stdlib/`、および `languages/ocaml/lib/LICENSE` を取得して配置する。
- `.gitignore` に上記取得ファイルと `.fetched-rev` スタンプを追加し、`git` 追跡対象から除外する（各ディレクトリの `NOTICE` ファイルは出典とライセンス記録として追跡を維持する）。
- `.github/workflows/ci.yml` の `languages` ジョブにおいて、`matrix.lang` が `koka` または `ocaml` のときに `actions/cache@v4` でそれぞれの `lib/` 取得結果をキャッシュし、キャッシュミス時のみ `sh scripts/fetch-lang-libs.sh "${{ matrix.lang }}"` を実行する。
- `scripts/build-languages.sh` から `scripts/fetch-lang-libs.sh` を呼び出し、ビルド時に必要な標準ライブラリが自動的に揃うようにする。

## 決定しないこと

- Mimoid 向けに独自記述された言語別コアライブラリ（`languages/fsharp/lib/FSharpCore.fs`、Haskell の `Prelude.hs` 群、Scala 3 の `languages/scala3/lib/`）の外部化。

## 不変条件

- I1: `languages/koka/lib/std/`、`languages/koka/lib/LICENSE`、`languages/ocaml/lib/stdlib/`、`languages/ocaml/lib/LICENSE` が `git ls-files` に含まれず、`.gitignore` により無視される。
- I2: クリーンな状態から `sh scripts/fetch-lang-libs.sh` を実行すると、`languages/koka` および `languages/ocaml` がコンパイルでき、全テストが通過する。
- I3: `sh scripts/fetch-lang-libs.sh` は `.fetched-rev` により冪等であり、既存ファイルが同一リビジョンであれば再取得を行わない。
- I4: `.github/workflows/ci.yml` が `koka` および `ocaml` の標準ライブラリを `actions/cache@v4` でキャッシュし、既存の CI テストと `scripts/test-ci-docs-only.sh` および `scripts/test-ci-budget.sh` が通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `git ls-files languages/koka/lib languages/ocaml/lib` | `NOTICE` のみ追跡され、`.kk`、`.ml`、`LICENSE` が追跡されない | I1 |
| `sh scripts/fetch-lang-libs.sh` 後に Koka と OCaml のテスト実行 | 取得成功後、`languages/koka` と `languages/ocaml` の全テストが通過する | I2 |
| `sh scripts/fetch-lang-libs.sh` の 2 回目実行 | 再クローンせずに即座に終了する | I3 |
| `.github/workflows/ci.yml` の `languages` ジョブ検証 | `actions/cache@v4` 設定と CI スクリプト検査が通過する | I4 |

## 受けいれ条件

- A1: `scripts/fetch-lang-libs.sh` が追加され、I1 から I3 を満たす。
- A2: `.github/workflows/ci.yml` および `scripts/build-languages.sh` が更新され、I4 を満たす。
- A3: [docs/specifications.md](../specifications.md) を更新し、`adr-guard check-status`、`adr-guard check-numbers`、および `adr-guard links` が通過する。

## テスト設計

- `git ls-files languages/koka/lib languages/ocaml/lib` で `NOTICE` 以外のファイルが追跡されていないことを確認する。
- 取得済みディレクトリを削除した状態で `sh scripts/fetch-lang-libs.sh` を実行し、2 回目の実行でスキップされることを確認したうえで `cargo test --locked --manifest-path languages/koka/Cargo.toml` および `cargo test --locked --manifest-path languages/ocaml/Cargo.toml` を実行する。
- `sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、`sh scripts/test-ci-docs-only.sh`、および `sh scripts/test-ci-budget.sh` を実行する。
