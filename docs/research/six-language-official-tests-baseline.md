# 6 言語公式テストスイートの初回全数母数と分類集計

本文書は、[ADR 0097](../adr/0097-six-language-official-test-integration.md) に基づき、`scripts/fetch-lang-tests.sh` で取得した 6 言語の上流公式テストスイート（合計 24,584 件）の初回母数、分類マニフェスト `languages/<lang>/official-tests.tsv` の構成、および `scripts/run-official-tests.sh --mode smoke` の実測結果を記録する。

## ピン留めリビジョンと全数母数

| 言語 | 上流リポジトリ | ピン留めコミット | 対象総数 | `supported` (`smoke`) | `xfail` | `unsupported` |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Haskell | `ghc/ghc` | `9c726e1797e566a70ee889a72b36c94324b3709e` | 10,515 | 7 (5) | 6,469 | 4,039 |
| Scala 3 | `scala/scala3` | `7cb8343631e0671d486bd770c4fdd8ae34a290c2` | 6,396 | 5 (5) | 6,246 | 145 |
| OCaml 5 | `ocaml/ocaml` | `fa9d1970bd42b27a9ea42f36fc6582e9ff631d79` | 1,936 | 1 (1) | 1,738 | 197 |
| F# 8 | `dotnet/fsharp` | `775aac53dbbfbb6f3a3bc7281696d4bf83e4617b` | 3,645 | 3 (3) | 2,314 | 1,328 |
| Koka 3 | `koka-lang/koka` | `a73c1c107e6371bcc7afa1167e0c50a75bc1df40` | 754 | 5 (3) | 602 | 147 |
| Idris 2 | `idris-lang/Idris2` | `cecc1d5d9dfda1c976385da7a61c38da631f7b18` | 1,338 | 3 (3) | 1,320 | 15 |
| 合計 | — | — | 24,584 | 24 (20) | 18,689 | 5,871 |

## `unsupported` 分類の内訳

| 分類タグ | 件数 | 主な対象 |
| --- | ---: | --- |
| `unsupported:negative_test` | 2,775 | GHC `should_fail`（1,968 件）、F# `E_*` / `Error` / `Fail`（807 件） |
| `unsupported:ghc_harness_or_rts` | 2,071 | GHC `Win32/`、`ffi/`、`rts/`、`concurrent/`、`ghci*`、`plugins/`、`th/`、`backpack/`、`driver/`、`cabal/` |
| `unsupported:xunit_harness` | 521 | F# `Xunit` / `[<Fact>]` / `[<Theory>]` 依存テスト |
| `unsupported:c_or_unix_ffi` | 197 | OCaml `afl-instrumentation/`、`asmgen/`、`lib-unix/`、`lib-threads/`、`lib-dynlink*`、`unwind/`、`runtime-errors/` |
| `unsupported:extern_or_c_backend` | 147 | Koka `test/cgen/`、`test/ffi/`、および `extern` 宣言を含むテスト |
| `unsupported:jvm_or_macro` | 145 | Scala 3 `import java.*`、`import javax.*`、`scala.quoted` を含むテスト |
| `unsupported:golden_harness` | 15 | Idris 2 `Test.Golden` または `%foreign` を含むテスト |

## `smoke` モード実測結果

各言語の `mimoid-<lang>`（release ビルド、`--timeout 30` または `--timeout 60`）に対して `sh scripts/run-official-tests.sh --mode smoke --lang <lang>` を実行した結果は次のとおりである。

| 言語 | `total` | `supported_pass` | `supported_fail` | `unclassified` | 経過時間 (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `haskell` | 5 | 5 | 0 | 0 | 19 |
| `scala3` | 5 | 5 | 0 | 0 | 11 |
| `ocaml` | 1 | 1 | 0 | 0 | 55 |
| `fsharp` | 3 | 3 | 0 | 0 | 3 |
| `koka` | 3 | 3 | 0 | 0 | 33 |
| `idris2` | 3 | 3 | 0 | 0 | 2 |

`smoke` モードは全 6 言語で `supported_fail=0` および `unclassified=0` で通過し、最長言語（`ocaml` の 55 秒）でも CI の 300 秒時間予算内に収まることを確認した。
なお、`xfail` に分類した残り 18,689 件の全数バッチ実行は定期・手動ワークフロー（`.github/workflows/official-tests.yml`）で継続的に計測する。
