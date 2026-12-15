# 同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査

## 概要

この調査は、[6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)で選んだ 60 個のライブラリを、新しい通過の基準でコンパイルした記録である。
問いは三つある。
一つ目は、新しい基準でライブラリごとに何をコンパイルの対象にし、何を除いたかである。
二つ目は、`mimoid` の main（`3bd3627`）が、その対象をどこまでコンパイルできるかである。
三つ目は、止まった原因と、コンパイルにかかる時間の内訳である。

新しい基準は、ライブラリの本体のパッケージを、版を固定した同じ言語の依存のソースと一緒にコンパイルできることである。
この基準では、Scala 3 の 5 個と F# の 4 個の、合わせて 9 個のライブラリで、本体のパッケージがすべて除かれた。
本体が別の言語のライブラリに依存するからである。
OCaml と Haskell は、厳格に除くと 20 個のうち 19 個で本体がすべて除かれるので、試しに緩い除外の一覧でコンパイルした。

残る 51 個のうち、通過したものは一つも無い。
最初のエラーは、構文解析のエラーが 16 個、名前が解決できないものが 13 個、下ろせない宣言が 11 個、入力を読めないものが 11 個だった。
入力を読めない 11 個の内訳は、構文木の JSON の入れ子が 512 段を超えた OCaml の 6 個と、UTF-8 でないソースの 5 個である。

時間の大半は構文解析にかかり、標本をとった実行では CPU の標本の約 6 割が GHC のランタイムのガベージコレクションだった。
一つの生成された 405 KB の Scala のファイルの構文解析だけで、約 56 秒の CPU 時間と約 6.7 GB の RSS を使った。

メンテナーが決める未決事項は二つある。
一つは、OCaml と Haskell で C のスタブを持つ依存をどう扱うかである。
もう一つは、本体が別の言語に依存する Scala と F# のライブラリを、ほかのライブラリに差し替えるかである。
未確認の範囲は、[限界](#限界)にまとめた。

## 範囲と方法

### 通過の基準

通過の基準は、2026-12-14 にメンテナーが決めた。
選んだライブラリの本体のパッケージを、版を固定した同じ言語の依存のソースと一緒にコンパイルできれば、そのライブラリは通過とする。
次のものは、コンパイルの対象から除く。

1. ビルドのスクリプトと、コードの生成器。
2. ベンチマーク、テスト、例、文書の道具。
3. 別の言語のライブラリに依存するサブプロジェクト。

除いたファイルと、ライブラリごとの除いた割合は記録する。
この調査の[除外の割合](#除外の割合)の節が、その記録である。

前の調査は、ソースのファイルを一つずつコンパイルした。
これに対して、この調査は、ライブラリの本体と依存のファイルをまとめて一つのコマンドに渡し、オブジェクトファイルを一つ作る。
そのため、ファイルをまたぐ名前の解決と依存の不足が、そのまま結果に現れる。

### コンパイラ

コンパイラは、`mimoid` の main の `3bd3627` を release でビルドした `mimoid-hs`、`mimoid-scala3`、`mimoid-ocaml`、`mimoid-fsharp`、`mimoid-idris2`、`mimoid-koka` である。
この版は、[ADR 0051](../adr/0051-report-unsupported-declarations-in-language-frontends.md)、[ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md)、[ADR 0054](../adr/0054-ocaml-constructors-from-other-modules-without-qualification.md)、[ADR 0056](../adr/0056-nested-modules-and-namespaces-in-language-frontends.md) の実装を含む。
そのため、フロントエンドは下ろせない宣言を黙って捨てず、`unsupported declaration` のエラーにする。
環境は aarch64-apple-darwin（macOS 27.0）である。

### 対象の一覧の作り方

ライブラリごとに、本体のパッケージ、依存、除いたものを、一覧のファイルに書いた。
一覧は、ライブラリごとの `<ライブラリ>.tsv`（種類、パスかパッケージ、版、取得元、理由）と、コンパイルに渡すファイルの一覧 `<ライブラリ>.files` からなる。
言語ごとの集計は `summary.tsv` にある。
OCaml と Haskell は、緩い除外の一覧 `<ライブラリ>.lenient.files` と、その集計 `summary-lenient.tsv` も持つ。

### 依存の版の固定

依存の版は、言語ごとに次の取得元で固定した。

| 言語 | 依存の版を決めたもの | ソースの取得元 |
| --- | --- | --- |
| Scala 3 | ライブラリのビルド定義が指す Maven の座標 | Maven Central の sources jar（例：`dev.zio:izumi-reflect_3` 3.0.11） |
| F# | NuGet のパッケージの参照と `paket.lock` | `paket.lock` が固定する GitHub のコミット（例：FSharp.TypeProviders.SDK `ffd9bee8e4`） |
| Haskell | GHC 9.10.3 での `cabal` の dry-run が作る計画 | Hackage の tarball（sha256 を記録） |
| OCaml | opam-repository の `0634b8fe` | opam の各パッケージの取得元。Jane Street のパッケージは本体と合わせて GitHub の HEAD |
| Idris 2 | pack-db の `nightly-261214` | pack-db が指す GitHub のコミット |
| Koka | ライブラリの中の取り込みの記述 | GitHub のコミット |

### 標準のライブラリの境界

言語ごとに、標準のライブラリの境界を決めた。
境界の内側は、依存のソースとしてコンパイルに渡さない。

| 言語 | 境界の内側 |
| --- | --- |
| Scala 3 | `scala-library`（2.13）、`scala3-library_3`、JDK |
| F# | FSharp.Core、.NET の基本クラスライブラリ |
| Haskell | `base`、`ghc-prim` |
| OCaml | `Stdlib` |
| Idris 2 | `prelude`、`base` |
| Koka | `std/` で始まるモジュール |

ただし、境界の内側を渡さないことは、境界の外の依存が境界の内側だけに依存することを意味しない。
たとえば、Haskell の依存のソースには `ghc-internal-9.1003.0` と `ghc-boot-th-9.10.3` が含まれる。
また、`koka-lang/koka` は、本体のパッケージが Koka の標準のライブラリ（`lib/std`）そのものである。

## 除外の割合

除外の割合は、除いたファイルの数とバイト数の割合である。
分母は言語によって違う。
Scala 3、F#、Idris 2、Koka では、分母は本体のパッケージと除いたものの和であり、依存を含まない。
OCaml と Haskell の緩い除外では、分母は本体、依存、除いたものの和である。
OCaml と Haskell の厳格な除外では、分母は本体と除いたものの和である。
Idris 2 と Koka では、別の言語のファイルを割合に数えず、件数を備考に書いた。

### Scala 3

| ライブラリ | 本体のファイル | 本体のバイト | 依存のファイル | 除いたファイル | 除いた割合（ファイル／バイト） | 備考 |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| typelevel/cats | 433 | 2,985,799 | 0 | 419 | 49.2% / 34.8% | 生成されるソース 17 ファイルを、HEAD の `project/*Boiler*.scala` を動かして作った |
| scalaz/scalaz | 339 | 1,608,783 | 0 | 233 | 40.7% / 29.1% | |
| zio/zio | 255 | 3,174,371 | 51 | 817 | 76.2% / 60.2% | 本体の Java のファイル 1 個（`MutableQueueFieldsPadding.java`）を除いたので、`RingBuffer.scala` はそれを解決できない |
| twitter/util | 4 | 16,849 | 0 | 621 | 99.4% / 99.5% | 本体の `util-core` は Java に依存するので除き、`util-hashing` だけが残る |
| scalanlp/breeze | 5 | 7,647 | 0 | 548 | 99.1% / 99.7% | 本体の `breeze`（math）は Java に依存するので除き、`breeze-macros` だけが残る |
| http4s/http4s | 0 | 0 | 0 | 682 | 100% / 100% | `http4s-core` が log4s を通じて slf4j（Java）に依存する |
| slick/slick | 0 | 0 | 0 | 333 | 100% / 100% | 本体が slf4j、config、reactive-streams（Java）に依存する |
| scalatra/scalatra | 0 | 0 | 0 | 235 | 100% / 100% | 本体が Java のサーブレットの API と slf4j に依存する |
| playframework/playframework | 0 | 0 | 0 | 861 | 100% / 100% | 本体が slf4j、jackson、guava、config（Java）に依存する |
| chipsalliance/chisel | 0 | 0 | 0 | 705 | 100% / 100% | 公開される `chisel` が firrtl を含み、firrtl が commons-text（Java）に依存する |

### F#

| ライブラリ | 本体のファイル | 本体のバイト | 依存のファイル | 除いたファイル | 除いた割合（ファイル／バイト） | 備考 |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| SuaveIO/suave | 76 | 942,962 | 0 | 70 | 47.9% / 40.3% | |
| fabulous-dev/Fabulous | 33 | 185,643 | 0 | 1,018 | 96.9% / 93.5% | 本体は Fabulous の核だけで、Avalonia と MAUI の束縛は C# に依存するので除いた |
| fscheck/FsCheck | 26 | 302,803 | 0 | 38 | 59.4% / 53.2% | |
| fslaborg/Deedle | 49 | 1,328,817 | 0 | 76 | 60.8% / 42.6% | |
| fsprojects/FSharpPlus | 92 | 1,243,853 | 2 | 125 | 57.6% / 39.4% | |
| fsprojects/FSharp.Data | 58 | 888,445 | 2 | 77 | 57.0% / 50.0% | FSharp.TypeProviders.SDK の `ProvidedTypes.fsi` と `ProvidedTypes.fs` を先にコンパイルする |
| giraffe-fsharp/Giraffe | 0 | 0 | 0 | 49 | 100% / 100% | 本体が ASP.NET Core（C#）に依存する |
| bryanedds/Nu | 0 | 0 | 0 | 239 | 100% / 100% | 本体が C# とネイティブのライブラリに依存する |
| fsprojects/Avalonia.FuncUI | 0 | 0 | 0 | 275 | 100% / 100% | 本体が Avalonia（C#）に依存する |
| fsbolero/Bolero | 0 | 0 | 0 | 57 | 100% / 100% | 本体が Blazor（C#）に依存する |

### Idris 2

| ライブラリ | 本体のファイル | 本体のバイト | 依存のファイル | 除いたファイル | 除いた割合（ファイル／バイト） | 備考 |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| stefan-hoeck/idris2-elab-util | 23 | 135,002 | 4 | 20 | 46.5% / 48.0% | |
| stefan-hoeck/idris2-dom | 89 | 2,034,780 | 22 | 8 | 8.2% / 1.6% | `%foreign` を持つファイルを含む |
| bgavran/TensorType | 87 | 438,146 | 137 | 16 | 15.5% / 10.7% | 別の言語のファイル 1 個を除いた |
| stefan-hoeck/idris2-hedgehog | 18 | 244,602 | 149 | 8 | 30.8% / 11.0% | |
| stefan-hoeck/idris2-sop | 11 | 79,412 | 21 | 4 | 26.7% / 32.6% | |
| buzden/deptycheck | 30 | 230,088 | 200 | 728 | 96.0% / 67.9% | 別の言語のファイル 2 個を除いた |
| idris-community/idris2-tls | 50 | 294,847 | 154 | 5 | 9.1% / 4.3% | 別の言語のファイル 1 個を除いた |
| stefan-hoeck/idris2-async | 19 | 69,202 | 178 | 43 | 69.4% / 62.2% | |
| stefan-hoeck/idris2-dom-mvc | 31 | 103,182 | 345 | 18 | 36.7% / 42.9% | |
| stefan-hoeck/idris2-json | 15 | 83,202 | 167 | 4 | 21.1% / 28.3% | |

Idris 2 の `%foreign` は、別の言語の関数を名指す宣言である。
この調査では、`%foreign` を持つファイルを Idris 2 のソースとして本体に残した。

### Koka

| ライブラリ | 本体のファイル | 本体のバイト | 依存のファイル | 除いたファイル | 除いた割合（ファイル／バイト） | 別の言語のファイル（割合に数えない） |
| --- | ---: | ---: | ---: | ---: | --- | ---: |
| koka-lang/koka | 81 | 735,214 | 0 | 1,077 | 93.0% / 85.6% | 348 |
| koka-community/std | 64 | 307,290 | 0 | 25 | 28.1% / 10.9% | 9 |
| Eric-Song-Nop/kokaine | 40 | 386,151 | 0 | 93 | 69.9% / 62.5% | 174 |
| koka-community/html | 6 | 23,861 | 0 | 2 | 25.0% / 11.0% | 0 |
| koka-community/reactives | 1 | 34,165 | 0 | 3 | 75.0% / 21.5% | 1 |
| cladam/klap | 7 | 24,566 | 0 | 2 | 22.2% / 58.9% | 0 |
| HeikoRibberink/koka-hlib | 18 | 30,344 | 0 | 0 | 0.0% / 0.0% | 0 |
| HeikoRibberink/koka-ui | 13 | 12,609 | 10 | 7 | 35.0% / 20.1% | 0 |
| samosica/compkoka | 12 | 45,459 | 0 | 21 | 63.6% / 32.8% | 34 |
| syaiful6/yaml.kk | 3 | 31,577 | 0 | 2 | 40.0% / 6.0% | 1 |

Koka の `extern` は、C、C#、JavaScript の実装を名指す宣言である。
`koka-lang/koka` の本体は 81 ファイルのうち 39 ファイルが `extern` を持ち、この調査ではそれらを本体に残した。

### OCaml

OCaml は、厳格な除外と緩い除外の二つの一覧を作った。
厳格な除外は、別の言語のファイルを持つライブラリと、それに依存するライブラリを丸ごと除く。
緩い除外は、別の言語のファイル（C のスタブ、JavaScript など）だけを除き、OCaml のソースを残す。

| ライブラリ | 厳格：本体のファイル | 厳格：除いた割合（ファイル／バイト） | 厳格：本体を除いた理由 | 緩い：本体のファイル | 緩い：依存のファイル | 緩い：除いた割合（ファイル／バイト） |
| --- | ---: | --- | --- | ---: | ---: | --- |
| camlworks/dream | 0 | 100% / 100% | 除いた `caqti-lwt` に依存する | 28 | 295 | 24.4% / 14.6% |
| janestreet/base | 0 | 100% / 100% | 除いた `base_stubs` に依存する | 166 | 46 | 3.2% / 1.7% |
| janestreet/bonsai | 0 | 100% / 100% | 除いた `abstract_algebra` に依存する | 106 | 920 | 1.8% / 2.3% |
| janestreet/core | 0 | 100% / 100% | 本体が `foreign_stubs` と js_of_ocaml の JavaScript を持つ | 210 | 347 | 1.4% / 0.7% |
| janestreet/hardcaml | 0 | 100% / 100% | 除いた `bignum.bigint` に依存する | 156 | 713 | 15.0% / 15.0% |
| janestreet/incremental | 0 | 100% / 100% | 除いた `core_kernel.balanced_reducer` に依存する | 48 | 574 | 2.7% / 4.6% |
| mirage/irmin | 0 | 100% / 100% | 除いた `irmin.data` に依存する | 73 | 123 | 60.5% / 54.0% |
| mirage/ocaml-cohttp | 0 | 100% / 100% | 除いた `uri` に依存する | 21 | 54 | 58.3% / 46.9% |
| ocsigen/lwt | 16 | 85.8% / 79.8% | （一部が残る） | 29 | 0 | 74.3% / 57.8% |
| owlbarn/owl | 0 | 100% / 100% | 本体が `foreign_stubs` を持つ | 81 | 152 | 30.7% / 20.3% |

### Haskell

Haskell も、OCaml と同じ二つの一覧を作った。

| ライブラリ | 厳格：本体のファイル | 厳格：本体を除いた理由 | 緩い：本体のファイル | 緩い：依存のファイル | 緩い：除いた割合（ファイル／バイト） |
| --- | ---: | --- | ---: | ---: | --- |
| dmjio/miso | 0 | 本体が `c-sources` を持ち、3 個のモジュールが `foreign import` か `foreign export` を持つ | 73 | 218 | 22.4% / 16.0% |
| ekmett/lens | 0 | 依存の `bytestring-0.12.2.0` が別の言語のファイルを持つ | 86 | 474 | 6.2% / 2.5% |
| haskell/aeson | 0 | 依存の `QuickCheck-2.19.0.0` が別の言語の依存を持つ | 32 | 563 | 14.1% / 4.8% |
| haskell-servant/servant | 0 | 依存の `QuickCheck-2.18.0.0` が別の言語の依存を持つ | 42 | 706 | 23.5% / 12.9% |
| jaspervdj/hakyll | 0 | 依存の `aeson-2.3.2.0` が別の言語の依存を持つ | 55 | 2,795 | 4.9% / 1.9% |
| jtdaugherty/brick | 0 | 依存の `bytestring-0.12.2.0` が別の言語のファイルを持つ | 37 | 531 | 14.3% / 8.8% |
| meta/Haxl | 0 | 依存の `aeson-2.2.5.1` が別の言語の依存を持つ | 19 | 607 | 5.6% / 1.6% |
| reanimate/reanimate | 0 | 依存の `JuicyPixels-3.3.9` が別の言語の依存を持つ | 58 | 1,207 | 20.3% / 8.4% |
| scotty-web/scotty | 0 | 依存の `aeson-2.3.2.0` が別の言語の依存を持つ | 11 | 1,487 | 8.3% / 5.2% |
| yesodweb/yesod | 0 | 依存の `aeson-2.2.5.1` が別の言語の依存を持つ | 6 | 1,997 | 14.5% / 6.6% |

厳格な除外では、Haskell の 10 個のすべてと、OCaml の 10 個のうち 9 個で、本体のファイルが一つも残らない。
`ocsigen/lwt` だけは、本体の 16 ファイルが残る。
この扱いは[未決事項](#未決事項)の一つ目にした。

## 結果

### 実行の仕方

ライブラリごとに、本体と依存のファイルの一覧を、その言語のコンパイラに一度に渡した。
OCaml と Haskell は緩い除外の一覧を、ほかの言語は `summary.tsv` の一覧を使った。
本体のファイルが一つも残らない Scala 3 の 5 個と F# の 4 個は実行していない。
そのため、実行したのは 51 個である。
51 個のすべてが終了コード 1 で止まり、通過したものは無い。

### 分類ごとの数

最初のエラーを、次の四つに分けた。

| 分類 | 数 | 内訳 |
| --- | ---: | --- |
| 構文解析のエラー（`syntax error`） | 16 | F# 4、Haskell 5、Idris 2 2、Koka 2、Scala 3 3 |
| 名前が解決できない（`unresolved name`、`unknown function`） | 13 | F# 1、Haskell 5、Koka 7 |
| 下ろせない宣言（`unsupported declaration`） | 11 | Idris 2 8、Koka 1、Scala 3 2 |
| 入力を読めない | 11 | 構文木の JSON の入れ子が 512 段を超える OCaml 6、UTF-8 でないソース 5（F# 1、OCaml 4） |
| 合計 | 51 | |

構文解析のエラーは、どれもファイルの全体が一つの構文エラーになり、位置は `1:1` で報告された。
そのため、エラーの位置からは、どの構文が足りないかが分からない。

### 言語ごとの最初のエラー

時間は、`time` で測った経過時間（wall）と、ユーザーの CPU 時間（user）で、単位は秒である。
エラーの位置は、スクラッチのディレクトリからの相対のパスで書いた。
`libs/` はライブラリの本体のリポジトリを、`deps/` は依存のソースを表す。

#### Scala 3

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| typelevel/cats | 433 | 65.92 | 42.72 | 構文 | `algebra-core/.../algebra/Priority.scala` |
| scalaz/scalaz | 339 | 107.61 | 74.31 | 構文 | `core/.../scalaz/Tree.scala` |
| zio/zio | 306 | 3.49 | 3.13 | 構文 | `deps/scala/izumi-reflect_3-3.0.11/.../collections/package.scala` |
| twitter/util | 4 | 1.26 | 1.12 | 下ろせない宣言 | `ConsistentHashingDistributor.scala:14:7`、`ClassDef` |
| scalanlp/breeze | 5 | 0.57 | 0.46 | 下ろせない宣言 | `TypeRelations.scala:7:15`、`PatDef` |

#### F#

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| SuaveIO/suave | 76 | 23.40 | 10.39 | 構文 | `src/Suave/Sockets/TcpTransport.fs` |
| fabulous-dev/Fabulous | 33 | 7.94 | 6.99 | 名前 | `Fabulous.Core/Array.fs:20:15`、`size` |
| fscheck/FsCheck | 26 | 2.12 | 1.67 | 構文 | `src/FsCheck/Internals.Reflect.fs` |
| fsprojects/FSharp.Data | 60 | 0.38 | 0.28 | 構文 | `deps/fsharp/FSharp.TypeProviders.SDK-ffd9bee8e4/src/ProvidedTypes.fsi` |
| fsprojects/FSharpPlus | 94 | 0.34 | 0.27 | 構文 | `deps/fsharp/FSharp.TypeProviders.SDK-dc8c662ca2/src/ProvidedTypes.fsi` |
| fslaborg/Deedle | 49 | 0.06 | 0.03 | 入力 | `src/Deedle/Vectors/VirtualVector.fs` が UTF-8 でない |

#### Haskell

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| dmjio/miso | 291 | 0.26 | 0.10 | 構文 | `deps/haskell/array-0.5.8.0/Data/Array.hs` |
| ekmett/lens | 560 | 0.76 | 0.11 | 構文 | `deps/haskell/array-0.5.8.0/Data/Array.hs` |
| haskell-servant/servant | 748 | 0.33 | 0.11 | 構文 | `deps/haskell/array-0.5.8.0/Data/Array.hs` |
| jtdaugherty/brick | 568 | 0.34 | 0.11 | 構文 | `deps/haskell/array-0.5.8.0/Data/Array.hs` |
| reanimate/reanimate | 1,265 | 0.38 | 0.11 | 構文 | `deps/haskell/array-0.5.8.0/Data/Array.hs` |
| haskell/aeson | 595 | 0.53 | 0.17 | 名前 | `deps/haskell/ghc-boot-th-9.10.3/GHC/LanguageExtensions/Type.hs`、`fromEnum` |
| jaspervdj/hakyll | 2,850 | 1.06 | 0.19 | 名前 | 同上 |
| meta/Haxl | 626 | 0.42 | 0.17 | 名前 | 同上 |
| scotty-web/scotty | 1,498 | 0.52 | 0.17 | 名前 | 同上 |
| yesodweb/yesod | 2,003 | 0.69 | 0.17 | 名前 | 同上 |

Haskell の 10 個は、どれも本体に届く前に、依存の二つのファイルのどちらかで止まった。

#### OCaml

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| camlworks/dream | 323 | 20.53 | 6.68 | 入力 | `deps/ocaml/lwt-6.1.4/src/core/lwt.ml`、JSON の入れ子が 512 段を超える |
| janestreet/base | 212 | 103.20 | 31.52 | 入力 | `src/string0.ml`、同上 |
| mirage/irmin | 196 | 12.23 | 3.84 | 入力 | `deps/ocaml/fmt-0.11.0/src/fmt.ml`、同上 |
| mirage/ocaml-cohttp | 75 | 3.03 | 0.92 | 入力 | `deps/ocaml/base64-3.5.2/src/base64.ml`、同上 |
| ocsigen/lwt | 29 | 19.73 | 6.60 | 入力 | `src/core/lwt.ml`、同上 |
| owlbarn/owl | 233 | 27.61 | 10.48 | 入力 | `deps/ocaml/ctypes-0.24.0/src/cstubs/cstubs_generate_c.ml`、同上 |
| janestreet/core | 557 | 0.17 | 0.04 | 入力 | `core/src/bigbuffer.ml` が UTF-8 でない |
| janestreet/bonsai | 1,026 | 0.13 | 0.04 | 入力 | `deps/ocaml/core-git/core/src/bigbuffer.ml` が UTF-8 でない |
| janestreet/hardcaml | 869 | 0.16 | 0.04 | 入力 | 同上 |
| janestreet/incremental | 622 | 0.16 | 0.04 | 入力 | 同上 |

#### Idris 2

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| bgavran/TensorType | 224 | 79.50 | 50.40 | 下ろせない宣言 | `deps/idris2/Idris2-3c872b8/libs/contrib/Control/ANSI.idr:8:1`、`RecordDecl` |
| idris-community/idris2-tls | 204 | 72.39 | 50.69 | 下ろせない宣言 | 同上 |
| stefan-hoeck/idris2-async | 197 | 75.93 | 60.29 | 下ろせない宣言 | `deps/idris2/idris2-algebra-45ebdcd/src/Algebra/Group.idr:112:1`、`RecordDecl` |
| stefan-hoeck/idris2-elab-util | 27 | 104.86 | 17.62 | 下ろせない宣言 | `deps/idris2/prettier-666b4e6/.../Bernardy/Core.idr:40:1`、`RecordDecl` |
| stefan-hoeck/idris2-dom-mvc | 376 | 317.69 | 180.22 | 下ろせない宣言 | `deps/idris2/idris2-elab-util-90a2363/src/Derive/Abs.idr:29:1`、`ParamDecls` |
| stefan-hoeck/idris2-dom | 111 | 113.34 | 80.48 | 下ろせない宣言 | 同上 |
| stefan-hoeck/idris2-json | 182 | 176.18 | 73.87 | 下ろせない宣言 | 同上 |
| stefan-hoeck/idris2-sop | 32 | 38.65 | 16.43 | 下ろせない宣言 | 同上 |
| buzden/deptycheck | 230 | 68.56 | 51.63 | 構文 | `deps/idris2/idris2-random-pure-bfe091b/src/System/Random/Pure.idr` |
| stefan-hoeck/idris2-hedgehog | 167 | 164.53 | 60.97 | 構文 | 同上 |

#### Koka

| ライブラリ | ファイル | wall | user | 分類 | 最初のエラー |
| --- | ---: | ---: | ---: | --- | --- |
| koka-lang/koka | 81 | 24.75 | 17.40 | 構文 | `lib/std/time/timezone.kk` |
| koka-community/std | 64 | 16.01 | 12.44 | 構文 | `std/test/test.kk` |
| cladam/klap | 7 | 1.51 | 1.25 | 下ろせない宣言 | `klap.kk:33:5`、`ValDecl` |
| Eric-Song-Nop/kokaine | 40 | 16.74 | 13.85 | 名前 | `packages/core/src/kokaine/control.kk:59:28`、`foreach` |
| HeikoRibberink/koka-hlib | 18 | 2.17 | 1.74 | 名前 | `hlib/assert.kk:7:23`、`is-empty` |
| HeikoRibberink/koka-ui | 23 | 2.59 | 1.57 | 名前 | `deps/koka/koka-hlib-16c8f25/hlib/assert.kk:7:23`、`is-empty` |
| koka-community/html | 6 | 1.53 | 1.24 | 名前 | `html/core-components.kk:14:18`、`InnerHtml` |
| koka-community/reactives | 1 | 1.51 | 1.21 | 名前 | `reactives/reactives.kk:137:5`、`rref` |
| samosica/compkoka | 12 | 2.06 | 1.95 | 名前 | `src/ck/binsearch.kk:18:28`、`pretend-decreasing` |
| syaiful6/yaml.kk | 3 | 1.19 | 1.09 | 名前 | `yaml/basic.kk:55:15`、`foreach` |

## 原因の分析

最初のエラーの原因は、四つの群に分かれる。
それぞれの群に、調査時点で提案中だった ADR を一つずつ対応させた。
これらの ADR はこの調査の時点では未採択で `3bd3627` の main には無かったが、その後すべて採択され main に取り込まれた。

第一の群は、Idris 2 の `record` と `interface` である。
Idris 2 の 10 個のうち 8 個は、`RecordDecl` か `ParamDecls` の下ろせない宣言で止まった。
`record` の射影と `interface` のメソッドは、型を見ないと実装を選べないものがある。
[ADR 0057](../adr/0057-type-checking-for-idris2-records-and-interfaces.md) は、型の検査を共通の部品にし、Idris 2 の `record` と `interface` を型で下ろす。

第二の群は、Koka の標準のライブラリである。
Koka の名前の解決のエラー 7 個は、どれも標準のライブラリかライブラリの中の関数（`foreach`、`is-empty` など）を解決できずに止まった。
Koka のフロントエンドは、`std/` で始まるモジュールを読み飛ばし、組み込みの関数を少ししか持たない。
最上位の `val`（`ValDecl`）も下ろせない宣言である。
[ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) は、Koka の標準のライブラリを Koka のソースから下ろし、`extern` を `mimoid` の組み込みの演算に置き換え、最上位の `val` を下ろす。

第三の群は、入力を読めない 11 個である。
`mimoid` は、構文木の JSON を読むときに、入れ子を 512 段までに制限している。
長い式の並びは右に入れ子になるので、OCaml の実際のファイルではこの制限を超えると考えられる（推測）。
また、CLI はソースを UTF-8 として読むので、Latin-1 などで書かれたファイルを読めない。
[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) は、構文木の JSON を入れ子の段数に依らずに読み、UTF-8 でないソースを Latin-1 として読み替える。

第四の群は、構文解析のエラー 16 個である。
[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md) は、止まったファイルを短くして通らない最小の構文を特定し、それを 5 言語の文法に足す。

残りの止まり方は、この四つの ADR の外にある。
Scala 3 の `ClassDef` と `PatDef`、F# の `size`、Haskell の `fromEnum` がそれである。
Haskell の `fromEnum` は、`ghc-boot-th` の依存が `base` の型クラスのメソッドを使うことによる（推測）。
四つの ADR を実装した後に、次の最初のエラーがどこに出るかは、この調査の時点では未確認である。

## 性能の観察

### 構文解析が時間の大半を占める

時間の大半は、構文解析にかかる。
`typelevel/cats` の 575 ファイル（2,424,055 バイト）を一度にコンパイルすると、user は 139.73 秒、wall は 383.29 秒だった。
この実行は、構文解析を終えて、下ろしの `ClassDef` で止まった。
したがって、user のほぼすべてが構文解析と構文木の読み込みにかかったと見てよい（推測）。
バイトあたりにすると、約 58 µs である。
この 575 ファイルは、性能を調べるために作った一覧であり、[除外の割合](#scala-3)の 433 ファイルの一覧とは違う。

標本をとった実行では、CPU の標本の約 6 割が GHC のランタイムのガベージコレクションだった。
macOS の `sample` で `mimoid-scala3` を 1 ms ごとに標本にとった（[P5]）。
最上位の関数の集計から待ちの関数（`__psynch_cvwait`、`kevent`、`__semwait_signal`、`poll`）を除いた 6,462 標本のうち、3,837 標本（59.4%）が `evacuate1`、`scavenge_block1`、`alloc_for_copy` などのガベージコレクションの関数だった。
構文解析の本体（`Peg.Grammar.Interpret`）が上に出る標本は、それより一桁少ない。
標本をとったプロセスは 2026-12-14 23:23:44 に起動しているので、575 ファイルではなく 200 ファイルの一覧（`fl200.txt`）の実行だったとみられる（推測）。

小さいファイルでも、一回の起動に約 0.4 秒かかる。
117 バイトのファイルは 0.40 秒、53,064 バイトの `Chain.scala` は 5.20 秒かかった（[P5] の `perfile.txt`）。

### 一つの大きいファイルが全体を左右する

一つの大きいファイルが、構文解析の時間と記憶の大半を占める。
`typelevel/cats` の `kernel/cats/kernel/instances/TupleInstances.scala` は、ビルドの生成器が作る 405,228 バイトのファイルである。
このファイルだけを構文解析すると、CPU 時間は約 56 秒、最大の RSS は約 6.7 GB だった。
バイトあたりの時間は約 140 µs で、575 ファイルの平均の約 58 µs の 2 倍を超える。

このことは、peg-hs の packrat の構文解析器が、入力の長さに対して線形より速く記憶を使うことを示す（推測）。
packrat の構文解析は、規則と位置の組ごとに結果を記憶するので、記憶は本来は入力の長さに比例する。
しかし、405 KB の入力に 6.7 GB を使うのは、1 バイトあたり約 16 KB であり、比例の範囲を超えるように見える。
入力の長さを変えて記憶を測る計測は、まだしていない（未確認）。

### 並列の構文解析はこの試料では wall を約 26% しか縮めない

ファイルを並列に構文解析する試作は、この試料では wall の中央値を最大で約 26% 縮めただけだった。
試作は、`3bd3627` の `languages/common/src/cli.rs` を変え、ファイルごとの構文解析を環境変数 `MIMOID_PARSE_THREADS` の数のスレッドに分ける。
GHC のランタイムには、`GHCRTS` で並列の指定を与えた。
入力は `typelevel/cats` の 100 ファイル（671,920 バイト）で、`TupleInstances.scala`（405,228 バイト）を含む。
条件ごとに 3 回ずつ実行し（[P11]）、15 回のどれも `algebra/Priority.scala` の構文解析のエラーで止まった。

| 条件（スレッド、`GHCRTS`） | wall（3 回、秒） | wall の中央値（秒） | user（3 回、秒） | 開始時の CPU の空き |
| --- | --- | ---: | --- | ---: |
| 1、なし | 185.59 / 47.15 / 38.92 | 47.15 | 68.22 / 41.90 / 37.21 | 49.35% |
| 4、`-N4` | 29.83 / 40.70 / 163.00 | 40.70 | 42.92 / 46.41 / 72.50 | 30.24% |
| 8、`-N8` | 97.22 / 87.96 / 61.61 | 87.96 | 65.99 / 68.21 / 56.79 | 0.0% |
| 4、`-N4 -qg` | 67.50 / 134.32 / 45.06 | 67.50 | 46.55 / 72.71 / 44.89 | 0.0% |
| 4、`-N4 -A16m` | 34.61 / 35.47 / 34.94 | 34.94 | 41.40 / 41.94 / 42.12 | 5.86% |

1 スレッドでは、3 回とも user が wall を下回った。
`-N4` では 3 回のうち 2 回で、`-N4 -A16m` では 3 回とも、user が wall を上回った。
user が wall を上回ることは、複数のコアを使った時間があることを表す。
ただし、`-N4 -A16m` でも user は wall の約 1.2 倍にとどまる。
一つのファイル（`TupleInstances.scala`）の構文解析が時間の大半を占めるので、ほかのファイルを並列にしても終わりの時刻はあまり変わらないと考えられる（推測）。
`-A16m` は GHC の割り当て領域を広げる指定であり、ガベージコレクションの回数を減らしたことが効いたと考えられる（推測）。

計測の間、マシンの負荷は高かった。
計測のスクリプトは、条件ごとに CPU の空きが 5% 以上になるまで最大 5 分待ち、空かなければそのまま実行した。
`-N8` と `-N4 -qg` は空きが 0% のまま始まったので、ほかの条件と比べられない。
同じ条件の 3 回の wall が最大で約 5.5 倍ばらつくことも、負荷の影響と考えられる（推測）。
最大の RSS は、1 スレッドの 3 回でどれも約 6.27 GB、15 回の全体で 5.33 GB から 6.89 GB だった。

## 未決事項

次の二つは、メンテナーが決める未決事項である。
この調査では決めない。

### 厳格な除外で OCaml と Haskell の本体が残らない

厳格な除外では、OCaml と Haskell の 20 個のうち 19 個で、本体がすべて除かれる。
理由は、ほとんどのライブラリが依存する核のパッケージが C のスタブを持つことである。
Haskell では `bytestring`、`text` など、OCaml では Jane Street の `base` などがそれにあたる。
この調査は、仮に緩い除外の一覧を使った。
緩い除外は、別の言語のファイルだけを除き、その言語のソースは残す。

緩い除外で通過したとしても、C のスタブを呼ぶ関数は実行できない（推測）。
厳格な除外を続けるなら、OCaml と Haskell では C のスタブを持たないライブラリを選び直すことになる。
緩い除外を基準にするなら、C のスタブの関数をどう扱うかを別に決めることになる。
どちらを採るかは未決である。

### Scala 3 と F# の本体が別の言語に依存する

Scala 3 と F# の 9 個のライブラリは、本体が Java か C# のライブラリに依存するので、本体がすべて除かれた。
http4s、slick、scalatra、play、chisel、Giraffe、Nu、Avalonia.FuncUI、Bolero がそれである。
また、twitter/util、breeze、Fabulous は、小さいモジュールだけが残った。
これらを差し替えるかは未決である。

差し替えの候補は、次の表のとおりである。
候補は、前の調査と同じ選び方（ライブラリであること、2 年以内の push、規模）に加え、本体が同じ言語のライブラリにだけ依存することを条件にした。
スター数は、候補を調べた時点の GitHub の値である。

| 言語 | 候補 | スター |
| --- | --- | ---: |
| Scala 3 | circe/circe | 2,540 |
| Scala 3 | typelevel/fs2 | 2,459 |
| Scala 3 | typelevel/cats-effect | 2,255 |
| Scala 3 | typelevel/doobie | 2,227 |
| Scala 3 | sangria-graphql/sangria | 1,962 |
| Scala 3 | typelevel/spire | 1,772 |
| Scala 3 | fthomas/refined | 1,732 |
| Scala 3 | optics-dev/Monocle | 1,701 |
| Scala 3 | softwaremill/sttp | 1,507 |
| Scala 3 | softwaremill/tapir | 1,477 |
| F# | fsprojects/FSharpx.Extras | 697 |
| F# | fable-hub/Feliz | 615 |
| F# | demystifyfp/FsToolkit.ErrorHandling | 555 |
| F# | fsprojects/FsHttp | 498 |

F# は、条件を満たす候補が 4 個しか無い。
そのため、F# の 4 個をすべて差し替えると、F# の候補は尽きる。

次の候補は、条件を満たさないので外した。

| 言語 | 候補 | 外した理由 |
| --- | --- | --- |
| Scala 3 | akka | `com.typesafe:config`（Java）に依存する |
| Scala 3 | scalacheck | `test-interface`（Java）に依存する |
| Scala 3 | monix | `reactive-streams`（Java）に依存する |
| Scala 3 | skunk | SCRAM の実装と junit（Java）に依存する |
| Scala 3 | os-lib | `os-zip`（Java）に依存する |
| Scala 3 | shapeless | Scala 3 の成果物（`_3`）が無い |
| Scala 3 | algebird | Scala 3 の成果物（`_3`）が無い |
| Scala 3 | SpinalHDL | Scala 3 の成果物（`_3`）が無い |
| F# | expecto | Mono.Cecil（C#）に依存する |
| F# | Plotly.NET | Newtonsoft.Json（C#）に依存する |
| F# | Thoth.Json.Net | Newtonsoft.Json（C#）に依存する |
| F# | Argu | System.Configuration.ConfigurationManager に依存する |
| F# | FSharp.Data.GraphQL | System.Reactive（C#）に依存する |
| F# | FSharp.Control.Reactive | System.Reactive（C#）に依存する |
| F# | TypeShape | C# のプロジェクトを含む |
| F# | hedgehog | C# のプロジェクトを含む |
| F# | FParsec | C# のプロジェクト FParsecCS を含む（未確認） |
| F# | B2R2 | 約 602,000 行で、規模の上限を超える |
| F# | Falco | ASP.NET Core に依存する |
| F# | Oxpecker | ASP.NET Core に依存する |
| F# | FSharp.Control.TaskSeq | スターが 112 で少ない |
| F# | elmish | 規模の下限に満たない |

## 限界

この調査の限界は次のとおりである。

1. 最初のエラーだけを記録した。そのため、一つのライブラリに複数の不足があっても、最初の一つしか分からない。
2. 構文解析のエラーは位置が `1:1` で報告されるので、足りない構文はまだ特定していない。
3. 51 個の実行に使ったスクリプトは、スクラッチのディレクトリに見つからなかった。実行の仕方は、[再現と残る問い](#再現と残る問い)に書いたコマンドの形で行ったとみられる（未確認）。
4. `TupleInstances.scala` の単独の構文解析の約 56 秒と約 6.7 GB は、計測したセッションの報告による。生ログは見つからなかった（未確認）。このファイルを含む 100 ファイルの 1 スレッドの実行の最大の RSS は約 6.27 GB であり、単独の値と食い違う理由は分かっていない。
5. 並列の構文解析の計測は、開始時の CPU の空きが 0% から 49% のマシンで、条件ごとに 3 回だけ行った。試作の変更はコミットしていない。
6. 差し替えの候補のスター数のうち二つは、`stars_all.tsv` の値と 1 ずつ違う（sangria-graphql/sangria は 1,961、typelevel/cats-effect は 2,254）。取得した時刻の違いによる（推測）。
7. 差し替えの候補が同じ言語にだけ依存することは、候補を調べたセッションの判断による。この文書を書く時点で、候補ごとの依存の木は再確認していない（未確認）。

## 再現と残る問い

スクラッチのディレクトリは `/private/tmp/claude-501/s/969936789140/scratchpad`（以下 `$S`）である。
スクラッチの中のファイルはコミットしていない。

コンパイラは、`mimoid` の `3bd3627` を release でビルドする。

```sh
git -C mimoid checkout 3bd3627
sh scripts/build-languages.sh
```

ライブラリごとの実行は、次の形で行った。
`<lang>` は言語、`<lib>` はライブラリの名前（`owner_repo`）である。
OCaml と Haskell は、`<lib>.files` の代わりに `<lib>.lenient.files` を使う。

```sh
/usr/bin/time -p mimoid-<lang> $(cat $S/manifest/<lang>/<lib>.files) -o out.o --emit obj --no-opt
```

構文解析の時間の内訳は、次の形で測った。
`sample` の引数は記録に無いので、次の行は形を示すだけである（未確認）。

```sh
/usr/bin/time -p mimoid-scala3 $(cat $S/perf/fl575.txt) -o out.o --emit obj --no-opt
sample mimoid-scala3 -mayDie -file $S/perf/sample1.txt
```

並列の構文解析は、`3bd3627` に試作の変更を加えた `mimoid-scala3` で、次の形で測った。
`<n>` はスレッドの数、`<rts>` は表の `GHCRTS` の値である。
入力の一覧は `/tmp/claude-501/files100` である。

```sh
env MIMOID_PARSE_THREADS=<n> GHCRTS='<rts>' /usr/bin/time -l mimoid-scala3 $(cat /tmp/claude-501/files100) --emit obj --no-opt -o p.o
```

残る問いは三つある。
一つ目は、四つの ADR を実装した後に、次にどこで止まるかである（[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の再検査は[深い構文木と UTF-8 でないソースを受け付けた後のライブラリの検査](deep-cst-and-non-utf8-library-recheck.md)にある）。
二つ目は、peg-hs の構文解析器の記憶が、入力の長さに対してどう増えるかである。
三つ目は、[未決事項](#未決事項)の二つの決定である。

## 参考文献

- [P1] tett23/mimoid、6 言語の人気ライブラリを用いたコンパイル検査、`docs/research/six-language-popular-library-compilation-trial.md`、main。
- [P2] tett23/mimoid、`main` のコミット `3bd3627`（PR 55 のマージ）。[ADR 0051](../adr/0051-report-unsupported-declarations-in-language-frontends.md)、[ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md)、[ADR 0054](../adr/0054-ocaml-constructors-from-other-modules-without-qualification.md)、[ADR 0056](../adr/0056-nested-modules-and-namespaces-in-language-frontends.md) の実装を含む。
- [P3] 一覧と集計（スクラッチ、未コミット）。`$S/manifest/{scala,fsharp,idris2,koka,ocaml,haskell}/summary.tsv`、`$S/manifest/{ocaml,haskell}/summary-lenient.tsv`、ライブラリごとの `<lib>.tsv`、`<lib>.files`、`<lib>.lenient.files`。2026-12-14 から 2026-12-15 に作成。
- [P4] 実行の結果（スクラッチ、未コミット）。`$S/harness/w4.tsv`（51 行、列は言語、ライブラリ、ファイル数、終了コード、wall、user、最初のエラー）。
- [P5] 性能の計測（スクラッチ、未コミット）。`$S/perf/err575.txt`（575 ファイルの `time` と最初のエラー）、`$S/perf/sizes.txt`（575 ファイルの大きさ）、`$S/perf/perfile.txt`（12 ファイルの大きさと wall）、`$S/perf/sample1.txt`（`sample` の出力、2026-12-14 23:27）。
- [P6] opam-repository のコミット `0634b8fecd5318c837aee834619bb623466aee60`（2026-12-14）、`$S/opam-repository`。
- [P7] pack-db の `nightly-261214`、`$S/deps/pack-db`。
- [P8] 差し替えの候補（スクラッチ、未コミット）。`$S/stars_all.tsv`（2026-12-14 取得のスター数）、`$S/subst/` の各リポジトリの clone。
- [P9] 生成された `TupleInstances.scala`、`$S/mf/gen/cats/out/kernel/cats/kernel/instances/TupleInstances.scala`（405,228 バイト）。
- [P10] 一次資料、未取得。`TupleInstances.scala` の単独の構文解析の生ログ。`$S` と `/tmp/claude-501` の下を `TupleInstances` と `maximum resident set size` で検索したが、見つからなかった。値は計測したセッションの報告による。
- [P11] 並列の構文解析の計測（スクラッチ、未コミット）。`/tmp/claude-501/bench.sh`（計測のスクリプト）、`/tmp/claude-501/bench/<条件>.<回>.err`（15 回の `/usr/bin/time -l` の出力と最初のエラー）、`/tmp/claude-501/bench/log`（条件ごとの開始時の CPU の空き）、`/tmp/claude-501/files100`（入力の 100 ファイル）。試作の変更は `/private/tmp/claude-501/clones/mimoid-exp-par` の `languages/common/src/cli.rs` にある。2026-12-15 00:59 から 01:26 に計測。
