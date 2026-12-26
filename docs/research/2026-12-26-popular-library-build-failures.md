# 人気ライブラリ各 20 本のコンパイルで止まる箇所

## 概要

3 件の PR をマージした `main` で、選定済みの 120 ライブラリの 12,402 ファイルをコンパイルした。
1,479 ファイルで MCOR を生成でき、そのうち 1,323 ファイルはオブジェクトまで生成できた。
選定された全ファイルがオブジェクトまで到達したライブラリは 0 本だった。

MCOR 生成前の拒否で最も多かった最初の診断は `unknown module` の 7,205 件である。
依存ソースを明示した代表例では、その診断の先で未対応の言語機能や標準ライブラリの名前解決に当たった。
また、MCOR を生成できたファイルのうち 136 件は、オブジェクト生成時に二重定義や引数個数の不一致などを報告した。
全パッケージの実行時動作はこの試験の対象外である。

## 範囲と方法

対象は [ADR 0133](../adr/0133-twenty-popular-libraries-and-sampling-ci.md) が選定した Haskell、Scala 3、OCaml、F#、Koka、Idris 2 の各 20 リポジトリである。
各言語の `popular-libs.tsv` から選定済みのコミットを使った。
取得時のコミット印が一致したキャッシュから 40 本、ghq の Git オブジェクトから 3 本、固定コミットの浅い取得から 77 本を揃えた。
ファイルの選択条件は `scripts/run-popular-libs.sh` の `list_lib_sources` をそのまま使った。
6 言語で 12,402 ファイルを選んだ。
`test`、`bench`、`sample` など、既定の除外規則に一致するパスは対象から外れる。

コンパイラは PR #311、#308、#309 のマージを含む `main` の `1726b9d46b54f0a10393ddb0f71582c25d02cdf0` と同じ Git ツリーから、Rust 1.100.1 で release ビルドした。
計測環境は arm64 macOS 27.0（26A428）、`libpeghs` は `b4d5179` である。
各ファイルを `--emit mcor` に単独で渡し、成功したファイルは `--emit obj --no-opt` でも生成を試した。
各コマンドの制限は 10 秒で、最大 6 コマンドを同時に実行した。
生成の成功は終了コード 0 と空でない成果物で判定した。

単独コンパイルでは、同一パッケージの別ファイルも外部パッケージも入力に追加しない。
そのため、単独コンパイルでの未解決名と、依存を与えても残るコンパイラの制約を区別するために、代表例では依存ソースや upstream テストの入口も指定した。

## 全件結果

オブジェクト生成は MCOR 生成に成功したファイルだけを分母とする。
時間切れは正常なコンパイル拒否と分けて数えた。
どちらの段にも panic、シグナルによる異常終了、終了コード 0 で成果物が空の事例は無かった。

| 言語 | ファイル | MCOR 生成 | MCOR 拒否 | MCOR 時間切れ | オブジェクト生成 | オブジェクト拒否 | オブジェクト時間切れ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Haskell | 1,574 | 88 | 1,457 | 29 | 68 | 0 | 20 |
| Scala 3 | 5,531 | 633 | 4,871 | 27 | 517 | 116 | 0 |
| OCaml | 1,966 | 367 | 1,595 | 4 | 367 | 0 | 0 |
| F# | 2,307 | 102 | 2,203 | 2 | 102 | 0 | 0 |
| Koka | 329 | 143 | 186 | 0 | 141 | 2 | 0 |
| Idris 2 | 695 | 146 | 548 | 1 | 128 | 18 | 0 |
| **計** | **12,402** | **1,479** | **10,860** | **63** | **1,323** | **136** | **20** |

以下は MCOR 生成前に出た最初の診断のうち、件数の多いものを抜き出した表である。
同じファイルで後続の診断が出た場合は重複して数えていない。

| 言語 | 未解決モジュール | ほかに多かった診断 |
| --- | ---: | --- |
| Haskell | 1,007 | 構文解析エラー 268、Template Haskell の構文 74、準引用 34 |
| Scala 3 | 3,526 | 未解決名 566、非対応の式 465、非対応の標準ライブラリ・JDK シンボル 139 |
| OCaml | 643 | 非対応の多相バリアント 357、非対応の拡張 248、未解決名 145 |
| F# | 1,476 | 未解決名 299、構文解析エラー 149、型の基底クラスへの非対応 129 |
| Koka | 132 | 一致するオーバーロードがない 29、未解決名 6 |
| Idris 2 | 421 | 型の不一致 43、値を決定できない 32、型を決定できない 23 |

## Haskell の未解決モジュール

Haskell では、1,574 ファイルのうち 1,007 ファイルが最初の診断として `unknown module` を報告した。
選定ソースの行頭の `module` 宣言と名前を照合すると、うち 710 件は同じリポジトリ内に同名の宣言があり、297 件は選定ソースに同名の宣言が見つからなかった。
名前の一致は依存の探索先を示す。たとえば、CPP の条件や Cabal のコンポーネントまで解決した結果ではない。

## 依存を明示した Haskell の再現

ライブラリの入口を単独でコンパイルしたときは、3 件とも同一パッケージ内のモジュールの未解決で止まった。
入口から import で到達できる同梱ソースを入力に加えると、その未解決を越えた。
ライブラリ入口には `--emit mcor`、upstream テストの入口には `--emit exe --target aarch64-apple-darwin` を指定した。
Cabal の外部依存は追加しておらず、表の失敗はいずれも終了コード 1 である。

| ライブラリ | 単独入力の最初の診断 | 関連ファイル込みの最初の診断 | upstream テストのビルド |
| --- | --- | --- | --- |
| `haskell/parsec` `6845fdd1` | `src/Text/Parsec.hs` で `Text.Parsec.Combinator` が未解決 | 6 ファイル。 `src/Text/Parsec/Pos.hs:44` で `deriving Data` が非対応 | `test/issue127.hs` も同じ deriving エラー。 `test/Main.hs` では先に `src/Text/Parsec/Token.hs` の構文エラー |
| `meta/Haxl` `b33c1c1f` | `Haxl/Core.hs` で `Haxl.Core.StateStore` が未解決 | Cabal の設定に合わせて `-XTypeOperators` を指定。17 ファイルで `Haxl/Core/Memo.hs:381` の GADT に対する `Eq` の standalone deriving が非対応 | `tests/TestMain.hs` から `tests/TestExampleDataSource.hs:9` の `RebindableSyntax` で停止 |
| `pcapriotti/optparse-applicative` `a6ca1a25` | `src/Options/Applicative.hs` で `Options.Applicative.Types` が未解決 | 15 ファイル。 `src/Options/Applicative/Help/Pretty.hs:25` で外部の `Prettyprinter.Render.Terminal` が未解決 | `tests/test.hs:1250` の `$(quickCheckAll)` を含む Template Haskell で停止 |

parsec の `test/issue127.hs` は GHC 9.14.1 で `ghc --make -hide-package parsec -isrc -outputdir <作業先> -o <実行ファイル> test/issue127.hs` を使い、選定ソースから実行形式を作れた。
引数を渡さずに起動した出力は `Right ()` で、終了コードは 0 だった。

## Scala 3 の依存解決と補助コンストラクタ

Scala 3 では、MCOR が生成された 633 ファイルのうち 116 ファイルがオブジェクト生成に失敗した。
診断の内訳は関数名の二重定義が 108 件、呼び出しの引数個数の不一致が 8 件である。

cats-effect の `ArrayStack.scala` は単独では 19 行目の `PlatformStatics` が未解決だった。
同じパッケージの `PlatformStatics.scala` と JVM 用の `Platform.scala` を同梱すると、87 行目の `System.arraycopy` が未解決となった。
Cats の upstream テスト `EqSuite.scala` は単独では 25 行目の `cats.kernel` が未解決となり、`CatsSuite.scala`、`Eq.scala`、`scalaVersionSpecific.scala` を同梱すると 26 行目の `cats.kernel.laws.discipline` まで進んだ。
どちらも指定した入力では終了コード 1 だった。

補助コンストラクタの定義が省かれた場合も MCOR は生成される。
`class Aux(val number: Int) { def this() = this(37) }` と、補助コンストラクタを除いた同名ファイルを同じ条件でそれぞれ `--emit mcor` に渡すと、両方の成果物は 1,609 バイトで `cmp` が一致した。
`new Aux().number` を表示する呼び出し元を同梱しても MCOR 生成は成功したが、同じ入力の実行形式は `Aux__new` の引数が 0 個と 1 個で食い違い、生成できなかった。
Scala 3.5.0 で同じソースを実行すると `37` を表示して終了コード 0 だった。
`languages/scala3/src/lower.rs:4893` では `this` の定義をスキップしている。

Play Framework の `RequestExtractors.scala` では MCOR 生成が成功し、オブジェクト生成で `play__api__mvc__Accepting__unapply` の二重定義が報告された。
同ファイルの `Accepting` には引数型の異なる `unapply` が二つある。
同様に `String` と `Int` を取る二つの `unapply` を持つクラスだけで再現すると、MCOR 生成は終了コード 0、オブジェクト生成は `Overloaded__unapply` の二重定義で終了コード 1 だった。
Scala 3.5.0 で引数を変えて両方を呼ぶと `true` と `false` を出力した。

## F#、OCaml、Koka の複数ファイル入力

いずれの例でも、最初に未解決と報告された同梱モジュールを入力に加えると、異なる箇所までコンパイルが進んだ。
表の入力は `--emit mcor` で検査し、すべて終了コード 1 だった。

| ライブラリ | 単独ファイルの最初の診断 | 入力を追加したときの最初の診断 |
| --- | --- | --- |
| F# `demystifyfp/FsToolkit.ErrorHandling` `d53b4324` | テスト用 `TestData.fs:3:1` で `SampleDomain` が未解決 | `SampleDomain.fs` の追加で同ファイルの `FsToolkit.ErrorHandling` が未解決。さらにライブラリの `Result.fs`、`Option.fs`、`Validation.fs` を同梱すると `SampleDomain.fs:10:18` の `failwithf` が未解決 |
| OCaml `c-cube/ocaml-containers` `89c581be` | `CCStringLabels.ml:3:1` で `CCString` が未解決 | `CCString.ml`、`CCChar.ml`、`CCFormat.ml` を同梱すると `CCString.ml:315:23` の多相バリアント `` `All `` が非対応 |
| Koka `koka-community/parsing` `4920721b` | `ast-parser.kk:10:1` で `tokens/range` が未解決 | `tokens/range.kk` を同梱すると `ast-parser.kk:98:200` の `map` が曖昧。標準ライブラリの 7 モジュールが候補に挙がった |

## Idris 2 の公開インポート

`stefan-hoeck/idris2-sop` の `1e01b67a` では、公開インポートを並べた `Data/SOP.idr` の単独入力で 1,584 バイトの MCOR が生成された。
`Data/Lazy.idr` と `Data/SOP/{Interfaces,NP,NS,POP,SOP,Utils}.idr` を入力に追加すると、`Data/SOP/Interfaces.idr:196:38` で `cs` の値を決定できず、終了コード 1 になった。
単独入力での成功は、公開先に含めた定義のコンパイルまで通過したことを示さない。

## Koka と Idris 2 のオブジェクト生成

Koka では、`koka-lang/koka` `480c8e8e` の `lib/std/core.kk` と `lib/std/os/path.kk` で MCOR の後に停止した。
前者は `std__core__result__show` の引数が 1 個と 3 個で食い違った。
後者は `xhomedir` の lowering でホストエフェクト `rt_env_into` の宣言を解決できなかった。

Idris 2 のオブジェクト生成の拒否 18 件は、引数個数の不一致 12 件、未解決の関数 4 件、束縛されていない変数 2 件だった。
たとえば `frex-project/idris-frex` `eca5f3d7` の `src/Data/Relation/Closure/Symmetric.idr:26` では `map = gmap id` がある。
このファイルは MCOR を生成したが、オブジェクト生成は `gmap` の引数が 2 個と 3 個で食い違うと報告した。

## 時間切れの再確認

10 秒で打ち切った例を各段から 1 件選び、同じ release バイナリと引数で 60 秒まで待った。
Haxl の `Haxl/Core/CallGraph.hs` は `--emit obj --no-opt` が 19.49 秒、Hakyll の `lib/Hakyll/Core/Identifier.hs` は `--emit mcor` が 13.77 秒で成功した。
この 2 件の 10 秒での結果は速度の制約を示しており、再試行の結果を全件集計に繰り入れていない。

## 再現と残る問い

調査コミットをチェックアウトし、標準のスクリプトでコンパイラと固定入力を用意する。
`--mode full` はマニフェストの 20 本をすべて選ぶ。
標準スクリプトは MCOR だけを逐次生成して集計する。調査で追加したオブジェクト生成と診断記録は下の手順で再試行する。

```sh
sh scripts/build-languages.sh haskell scala3 ocaml fsharp koka idris2
sh scripts/fetch-popular-libs.sh --mode full
for lang in haskell scala3 ocaml fsharp koka idris2; do
  sh scripts/run-popular-libs.sh --lang "$lang" --mode full --timeout 10
done
```

ファイルを一つ再試行するには、`list_lib_sources` が選んだファイルと、対応する release バイナリを以下の手順に渡す。
全件の調査では同じ判定で、同時に動くプロセス間で出力先を分け、各プロセスを 10 秒で打ち切る実行器を最大 6 並行で動かした。
同じ 10 秒の制限でも、ランナーの性能や同時実行数により時間切れの件数は変わる。

```sh
. scripts/popular-libs-common.sh
work=$(mktemp -d)
if run_with_timeout 10 "$compiler" "$source" --emit mcor -o "$work/file.mcor" &&
   test -s "$work/file.mcor"; then
  run_with_timeout 10 "$compiler" "$source" --emit obj --no-opt -o "$work/file.o"
fi
```

生データはローカルの `.wip/work/popular-after-308-309-311/` に保存した。
`acquire.tsv` に固定コミットと取得経路、`files.tsv` に入力の一覧、`results.jsonl` にファイルと段ごとの終了コード、経過秒数、成果物サイズ、診断を収めた。
`results.jsonl` の診断は先頭 12 行、最大 2,400 字である。
依存ソースを同梱した Haskell の正確な引数列は `probes/haskell/*.cmd`、Scala 3 のオーバーロードの最小例は `probes/scala-overload/Main.scala` にある。

全件検査の単位はソースファイルである。
パッケージのビルド設定や外部依存まで解決する検査、および全 upstream テストスイートの実行は含まない。
Mimoid でビルドを試した upstream テストの例と、GHC で実行した parsec の 1 件は本文に明記した。

## ライブラリ別の生成件数

生成件数は成功したファイルの数である。各ライブラリの診断とファイル名は同じ固定版の生データに収めた。

### Haskell

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `meta/Haxl` | `b33c1c1f13` | 19 | 3 | 1 |
| `jaspervdj/hakyll` | `cec499d985` | 59 | 2 | 1 |
| `yesodweb/yesod` | `f3ae10c6da` | 121 | 1 | 0 |
| `dmjio/miso` | `80450a85ce` | 155 | 3 | 2 |
| `ekmett/lens` | `7ee4b39c64` | 95 | 4 | 3 |
| `haskell-servant/servant` | `7f1b366830` | 152 | 14 | 13 |
| `scotty-web/scotty` | `b5f4dfbdbd` | 13 | 1 | 1 |
| `jtdaugherty/brick` | `318e7fdc5f` | 72 | 0 | 0 |
| `reanimate/reanimate` | `583ee9f426` | 114 | 7 | 5 |
| `haskell/aeson` | `f8e9b7a11a` | 38 | 1 | 0 |
| `reflex-frp/reflex` | `cfc1442e8e` | 44 | 1 | 0 |
| `polysemy-research/polysemy` | `f0e312d203` | 49 | 6 | 6 |
| `AccelerateHS/accelerate` | `ff192bd7ae` | 128 | 4 | 2 |
| `mrkkrp/megaparsec` | `604d96d3c2` | 19 | 2 | 1 |
| `Gabriella439/turtle` | `b3975531f8` | 11 | 2 | 0 |
| `pcapriotti/optparse-applicative` | `a6ca1a25bf` | 18 | 1 | 1 |
| `composewell/streamly` | `34735c00e3` | 263 | 27 | 26 |
| `snoyberg/conduit` | `6b98f070fe` | 40 | 1 | 1 |
| `haskell/parsec` | `6845fdd1ca` | 26 | 0 | 0 |
| `yesodweb/wai` | `b07048cdc5` | 138 | 8 | 5 |

### Scala 3

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `playframework/playframework` | `5d7c670191` | 420 | 38 | 35 |
| `typelevel/cats` | `f5b36d257b` | 579 | 137 | 95 |
| `chipsalliance/chisel` | `6d2ad5f2b1` | 359 | 26 | 25 |
| `scalaz/scalaz` | `4ef06b453a` | 339 | 33 | 23 |
| `zio/zio` | `38cb6dc850` | 444 | 20 | 16 |
| `scalanlp/breeze` | `fd73d09976` | 374 | 41 | 32 |
| `twitter/util` | `8ea6954b5f` | 366 | 50 | 45 |
| `slick/slick` | `58b5c02565` | 196 | 22 | 21 |
| `scalatra/scalatra` | `582df8e3a3` | 125 | 8 | 8 |
| `http4s/http4s` | `34e50a15d0` | 387 | 31 | 29 |
| `circe/circe` | `7fa7a3711a` | 87 | 11 | 10 |
| `typelevel/fs2` | `f679d5b450` | 231 | 23 | 19 |
| `typelevel/cats-effect` | `afba151302` | 228 | 56 | 49 |
| `typelevel/doobie` | `ebb8602109` | 152 | 19 | 19 |
| `zio/zio-quill` | `dccd2f6e1a` | 302 | 35 | 30 |
| `typelevel/scalacheck` | `0f4e6570ed` | 20 | 0 | 0 |
| `sangria-graphql/sangria` | `e44b2b78ba` | 136 | 10 | 10 |
| `monix/monix` | `e395a512a6` | 500 | 44 | 33 |
| `typelevel/spire` | `0fe5a6a971` | 193 | 18 | 10 |
| `fthomas/refined` | `b3408d52ea` | 93 | 11 | 8 |

### OCaml

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `mirage/irmin` | `25e1fa603b` | 258 | 71 | 71 |
| `camlworks/dream` | `e701552727` | 41 | 0 | 0 |
| `janestreet/incremental` | `371fc83a75` | 49 | 4 | 4 |
| `janestreet/bonsai` | `3a02b5736f` | 106 | 7 | 7 |
| `janestreet/core` | `c1742bb207` | 210 | 41 | 41 |
| `owlbarn/owl` | `436f964b7b` | 211 | 52 | 52 |
| `janestreet/hardcaml` | `d9da179ea1` | 157 | 41 | 41 |
| `janestreet/base` | `49a861eb32` | 171 | 32 | 32 |
| `ocsigen/lwt` | `a4b7439e38` | 37 | 6 | 6 |
| `mirage/ocaml-cohttp` | `7237b39115` | 80 | 7 | 7 |
| `rgrinberg/opium` | `da1b22e2ee` | 41 | 5 | 5 |
| `ocaml-multicore/eio` | `8bf759d926` | 119 | 5 | 5 |
| `c-cube/ocaml-containers` | `89c581be0f` | 102 | 40 | 40 |
| `ocaml-batteries-team/batteries-included` | `f947f66274` | 174 | 12 | 12 |
| `mirage/alcotest` | `304577a7fb` | 30 | 10 | 10 |
| `ocaml-ppx/ppx_deriving` | `9da11008c6` | 26 | 3 | 3 |
| `o1-labs/snarky` | `3d1d68f52d` | 78 | 17 | 17 |
| `leostera/minttea` | `40ee44920b` | 22 | 4 | 4 |
| `yallop/ocaml-ctypes` | `1962085ff4` | 43 | 10 | 10 |
| `c-cube/qcheck` | `77ef95f60e` | 11 | 0 | 0 |

### F#

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `giraffe-fsharp/Giraffe` | `de8e8411b4` | 22 | 1 | 1 |
| `bryanedds/Nu` | `fd03c9a4f6` | 227 | 1 | 1 |
| `SuaveIO/suave` | `3c5bb09355` | 74 | 6 | 6 |
| `fabulous-dev/Fabulous` | `8187a66381` | 559 | 3 | 3 |
| `fsprojects/Avalonia.FuncUI` | `e2757a4216` | 213 | 1 | 1 |
| `fscheck/FsCheck` | `1ef52cfc65` | 36 | 5 | 5 |
| `fsbolero/Bolero` | `b138eda0fb` | 35 | 1 | 1 |
| `fslaborg/Deedle` | `eaa64bdc86` | 60 | 2 | 2 |
| `fsprojects/FSharpPlus` | `69b8603b15` | 100 | 8 | 8 |
| `fsprojects/FSharp.Data` | `639c9c37cb` | 59 | 8 | 8 |
| `plotly/Plotly.NET` | `8f12280e3f` | 163 | 2 | 2 |
| `haf/expecto` | `ead5230dfc` | 28 | 1 | 1 |
| `fsprojects/FSharpx.Extras` | `4a0378a90a` | 33 | 1 | 1 |
| `fsprojects/Rezoom.SQL` | `a4fabf1789` | 121 | 10 | 10 |
| `falcoframework/Falco` | `1908545c8a` | 11 | 0 | 0 |
| `dotnet-websharper/core` | `7cce2a7ea9` | 282 | 11 | 11 |
| `fsprojects/SQLProvider` | `f86902f470` | 49 | 23 | 23 |
| `DiffSharp/DiffSharp` | `afee7e9c5c` | 45 | 6 | 6 |
| `fable-hub/Feliz` | `d65af7b988` | 104 | 5 | 5 |
| `demystifyfp/FsToolkit.ErrorHandling` | `d53b432427` | 86 | 7 | 7 |

### Koka

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `koka-lang/koka` | `480c8e8eb8` | 81 | 71 | 69 |
| `koka-community/std` | `f79a7cadd9` | 59 | 18 | 18 |
| `Eric-Song-Nop/kokaine` | `138c09175c` | 46 | 9 | 9 |
| `koka-community/html` | `c0f682b961` | 6 | 2 | 2 |
| `koka-community/reactives` | `a760a9b943` | 1 | 0 | 0 |
| `cladam/klap` | `064b3345a7` | 7 | 3 | 3 |
| `HeikoRibberink/koka-hlib` | `35a2be1f76` | 18 | 9 | 9 |
| `HeikoRibberink/koka-ui` | `e8ffee469f` | 14 | 1 | 1 |
| `koka-community/parsing` | `4920721bc4` | 8 | 1 | 1 |
| `koka-community/uv` | `5d9cc8aebe` | 12 | 1 | 1 |
| `samosica/compkoka` | `82ccd91bfd` | 13 | 10 | 10 |
| `syaiful6/yaml.kk` | `12a9d0b12e` | 4 | 2 | 2 |
| `cladam/http` | `7f521dd3f8` | 3 | 2 | 2 |
| `cladam/kunit` | `cdbeb5249f` | 2 | 1 | 1 |
| `LitFill/util-kk` | `8bbb4844b8` | 11 | 3 | 3 |
| `pigoz/koka-http` | `137e5d95fa` | 5 | 1 | 1 |
| `siraben/koka-packages` | `198f32d2d0` | 25 | 6 | 6 |
| `Zijie000/Nagare` | `4c431b00a2` | 6 | 1 | 1 |
| `jasigal/koka-choreo` | `9db5ec8ee3` | 5 | 2 | 2 |
| `LitFill/nel-kk` | `4ef3587bf5` | 3 | 0 | 0 |

### Idris 2

| リポジトリ | 固定コミット | 対象 | MCOR | オブジェクト |
| --- | --- | ---: | ---: | ---: |
| `stefan-hoeck/idris2-elab-util` | `90a2363256` | 23 | 4 | 4 |
| `frex-project/idris-frex` | `eca5f3d739` | 86 | 17 | 16 |
| `stefan-hoeck/idris2-dom` | `2bb2071a84` | 90 | 1 | 1 |
| `bgavran/TensorType` | `9f9127306a` | 85 | 26 | 26 |
| `alexhumphreys/idrall` | `36cf8f6dc9` | 22 | 0 | 0 |
| `stefan-hoeck/idris2-hedgehog` | `e817b9c5c7` | 18 | 2 | 2 |
| `stefan-hoeck/idris2-sop` | `1e01b67a11` | 11 | 4 | 4 |
| `buzden/deptycheck` | `353ebbf209` | 27 | 13 | 12 |
| `idris-community/idris2-tls` | `1cdb339954` | 50 | 3 | 2 |
| `stefan-hoeck/idris2-async` | `b5d7caa9f7` | 26 | 1 | 1 |
| `stefan-hoeck/idris2-dom-mvc` | `de2c2b37e0` | 31 | 6 | 4 |
| `kbertalan/tyttp` | `8af0a3d6f3` | 26 | 2 | 2 |
| `stefan-hoeck/idris2-json` | `8b8fdfbd5d` | 15 | 0 | 0 |
| `stefan-hoeck/idris2-parser` | `9decb99fe2` | 54 | 19 | 16 |
| `mattpolzin/pg-idris` | `2f25e02a66` | 17 | 4 | 4 |
| `mattpolzin/ncurses-idris` | `746e33f16f` | 10 | 0 | 0 |
| `stefan-hoeck/idris2-linux` | `e4b91d7f95` | 67 | 37 | 29 |
| `stefan-hoeck/idris2-webidl` | `eaf66e8247` | 9 | 3 | 3 |
| `stefan-hoeck/idris2-array` | `81a943b091` | 13 | 2 | 0 |
| `ohad/paella` | `e0833468a8` | 15 | 2 | 2 |

## 上流テスト再試行の準備と停止箇所

[ADR 0357](../adr/0357-run-pinned-popular-library-test-suites.md) の台帳で、固定キャッシュにある 120 件の `.fetched-rev` とマニフェストの SHA が一致した。キャッシュ印の照合は、キャッシュ内の全ファイルの再検証を含まない。ビルド定義の候補はファイル名から静的に探索した。候補のある件数を次に示す。候補はテストの入口や対象件数の確定には使っていない。

| 言語 | 固定キャッシュ印一致 | ビルド定義候補あり | 参照と Mimoid の上流テスト照合済み |
| --- | ---: | ---: | ---: |
| Haskell | 20 | 20 | 0 |
| Scala 3 | 20 | 19 | 0 |
| OCaml | 20 | 20 | 0 |
| F# | 20 | 20 | 0 |
| Koka | 20 | 2 | 0 |
| Idris 2 | 20 | 20 | 0 |

台帳と候補一覧は `.wip/work/upstream-0357-0367/inventory.tsv` と `build-definitions.tsv` に置いた。Haskell は Cabal と hpack、Scala 3 は sbt、OCaml は Dune と opam、F# は MSBuild、Koka はパッケージ・Make・CMake、Idris 2 は ipkg と Make の定義名を候補にした。候補の無い 19 件も、テストが存在しないとは判定していない。

上流テストを両経路で実行するには、独立したテスト集合、固定依存、実行承認と隔離が必要だった。[ADR 0358](../adr/0358-build-upstream-test-dependency-graphs.md) のロック検証は、入力のダイジェストと依存閉包を検査できる。通常のセッションでは `sandbox-exec` が `sandbox_apply: Operation not permitted` を返した。セッション外の試行では、固定した単一プロセスを Seatbelt で起動し、ファイル・環境・通信の制限を確認した。Mimoid の隔離コンパイルは、libpeghs の実行時ライブラリ 26 件を固定した上で、Rust が guard page の初期化に使う `hw.pagesize_compat` の読み取りを許可すると、自作 2 モジュールの MCOR を 22,908 バイト生成できた。現行の隔離バックエンドはフォークを許可しないため、子プロセスを使う上流ビルドへの対応は残る。OCaml では Dune と OCaml コンパイラを PATH 上で確認できなかった。

Parsec の固定版では、Cabal 定義にある 4 スイートすべての入口を `inspect-cabal` で抽出できた。`parsec-issue127` 以外の 3 スイートは `tasty` と `tasty-hunit` を要求する。GHC 9.14.1 の `ghc-pkg list` には両パッケージの登録が無く、依存を固定して解決する工程が残った。既存の GHC 参照実行形式 `parsec-issue127` を Seatbelt 内で再実行し、`Right ()` と終了コード 0 を得た。Cabal から抽出したテストソース 1 件とライブラリソース 25 件を固定し、変更後の Haskell コンパイラに隔離内で渡したところ、`src/Text/Parsec/Pos.hs` の `deriving Data` が拒否された。この試行は完全な 4 スイートの照合に含めていない。参照実行とビルド診断の生ログは `.wip/work/upstream-0357-0367/parsec/` にある。

自作の Haskell 検証例は GHC 9.14.1 と Mimoid でビルドし、`run-pair` で両方を独立した Seatbelt 隔離内で実行した。双方が終了コード 0 を返し、ID `sum` の出力 `42` が一致した。Mimoid は前回のコンパイル試行で作ったバイナリを用いた。この検証例は上流テストの通過件数に含めていない。

[ADR 0363](../adr/0363-keep-koka-call-plans-and-host-effects.md) の固定版 `std/os/path.kk` をオブジェクト生成で再確認した。修正前は `std__os__path__xhomedir` に `rt_env_into` の宣言が無く終了コード 1 だった。ソースモジュールの組み立てに既存の環境ホストエフェクト宣言を追加すると、同じ入力と `--emit obj --no-opt` で終了コード 0、283,880 バイトのオブジェクトを得た。Koka の `map` 候補選択、引数個数、上流ランナーの実行はこの試験に含めていない。

Idris 2 の固定版 Frex では `map = gmap id` のオブジェクト生成時の拒否を再現した。MCOR は 3,958 バイトで、オブジェクト生成は `gmap` に実引数 2 個、仮引数 3 個と診断して終了コード 1 だった。依存する型の表面だけから引数の個数を決めず、定義の節に現れる明示引数も数えるように修正した。同じ固定入力から終了コード 0 で 13,064 バイトのオブジェクトを生成した。型エイリアスを返す自作の部分適用例は、Mimoid のネイティブ実行で `42` を返した。Idris 2 の固定版参照処理系と上流スイートの実行は未確認である。[ADR 0364](../adr/0364-keep-idris-runtime-implicit-binders-and-call-arity.md)。

OCaml の多相バリアント、Scala 3 の配列コピー、Koka のホストエフェクトの検査では、初回の Rust ビルドが `No space left on device` で止まった。再試行では OCaml の 2 件、Scala 3 の 1 件、Koka の 1 件が通過した。F# の `failwithf` の 1 件、Haskell の `Typeable` の 3 件と既存の 7 件、Idris 2 の今回の 1 件と既存の 33 件、OCaml の既存の 21 件も通過した。これらはコンパイラの回帰テストである。

Template Haskell では GHC 9.14.1 の `runMetaHook` で式・宣言の AST を取得した。名前捕捉の検証例では AST が新しい束縛とトップレベルの `Main.base` を区別したが、GHC の pretty printer が修飾を落とした。単純なテキスト化の結果は GHC と Mimoid の双方で `102` となった。手で修飾を復元すると双方で `42` になった。自動の往復で名前の同一性を維持する方法が残っている。

## ビルド定義の全件再調査と隔離後の再試行

6 言語の実行対象 120 本から固定キャッシュを照合し、候補のビルド定義を読み直した。1 本でも静的アダプターに受理された定義があれば「抽出あり」に数えた。候補があって条件などを確定できなかった場合と、探索条件に合う定義が見つからなかった場合を区別した。

| 言語 | 抽出あり | アダプター拒否 | 対応候補なし |
| --- | ---: | ---: | ---: |
| Haskell | 1 | 12 | 7 |
| Scala 3 | 1 | 18 | 1 |
| OCaml | 7 | 11 | 2 |
| F# | 4 | 16 | 0 |
| Koka | 15 | 0 | 5 |
| Idris 2 | 14 | 5 | 1 |
| **合計** | **42** | **62** | **16** |

集計には `scripts/run-upstream-tests.sh discover SOURCE_ROOT NEW_LOG_DIR` を使った。全行と各定義の出力は `.wip/work/upstream-rerun-0357-0367/adapter-matrix.tsv` と `adapter-logs/` に保存した。Haskell はルートの Cabal スイート、Scala 3 はルートの sbt JVM 構成、OCaml はテストディレクトリの Dune、F# は .NET 10 のテストプロジェクト、Koka はテスト名を含むソース、Idris 2 はルートの ipkg を探索した。ファイル名とビルド構文に基づく探索なので、この結果からスイートの総数やテストの有無は確定できない。

固定サンプルでは、Cats の JVM テストのプロジェクト辺と `BuildInfo` の生成宣言、OCaml Containers の `t` の依存と `cpp.exe` 前処理、FsToolkit.ErrorHandling の `net10.0` と順序付きソース、Koka parsing の `tokens/range` とサブモジュール・Alex の宣言、Idris SOP のライブラリ依存を抽出した。sbt の動的設定、Dune の前処理結果、外部 NuGet・opam パッケージ、Koka の gitlink 内容、Idris の外部パッケージまで固定した閉包は未確定である。拒否された Scala 3 の 18 本は対象の JVM crossProject 定義を認識できなかった。OCaml の 11 本では単一 `test` の形式を認識できず、F# の 16 本では MSBuild の条件またはメタデータに未対応のものがあった。Idris 2 の 5 本では未対応の ipkg フィールドがあった。

隔離を更新したホストでは、承認済みの子・孫の起動と未承認の孫の拒否を確認した。親が先に終了した場合とタイムアウトの双方でプロセスグループ全体を停止した。この構成は子の実行ファイルへの許可を検証する。子ごとの引数は照合しない。`posix_spawn` を拒否するため、その起動方式を使うツールの実行には対応していない。

Parsec の `parsec-issue127` を新しい隔離で再試行した。GHC の参照実行は終了コード 0 で `Right ()`、Mimoid のビルドは終了コード 1 で `src/Text/Parsec/Pos.hs` の `deriving Data` を拒否した。両処理系の照合が完了したライブラリは 0 本である。実行を開始できなかった行は静的診断の段階として記録した。

FsToolkit.ErrorHandling の固定テストプロジェクトが宣言したフレームワークは `net10.0` と `net11.0` だった。見つかった .NET SDK は 6.0.403 と 8.0.428 で、固定定義に対応する SDK ではなかった。8.0.428 の FSI では、ソース定義インターフェースのクラス実装とダイヤモンド継承の自作 fixture がそれぞれ `7 3` と `5` を返し、Mimoid でも一致した。F# の対象テストは 3 件、関連の既存テストは 8 件が通過した。

Scala 3 では、複数ファイルにまたがるクラスメソッドの多重定義、補助コンストラクタの二段委譲、配列コピーの対象テスト 3 件が通過した。トップレベルとオブジェクトの一般の多重定義、パターン抽出構文の全範囲は検証していない。

Koka の `std/core.kk` では、例外ハンドラの明示型注釈を本体の型環境に反映すると、`show` の誤った呼び出しが解消し、終了コード 0 で 69,574 バイトのオブジェクトを生成した。固定版 parsing の `ast-parser.kk:98:200` では、`(h ++. Nil).map(show)` が依然として七候補の曖昧エラーになる。これは `std/core.kk` の呼び出しアリティとは別の残件である。

Template Haskell の採択前検証では、GHC の AST から束縛された `Exact` に新しい名前を割り当て、`Orig Main.base` の修飾を保持して再出力した。捕捉と `reify` の両方の例で、元の GHC、展開後 GHC、Mimoid のネイティブ・Wasm がすべて `42` を返した。宣言境界を外した対照は GHC が終了コード 1 で拒否した。任意の splice と固定版 QuickCheck の展開は未確認である。 [ADR 0365](../adr/0365-prepare-explicit-haskell-splice-expansions.md) · [再現スクリプト](../../scripts/upstream/fixtures/th/replay.sh)。

OCaml の固定 PPX を静的調査した。ppx_expect のランタイムは OCaml の `caml` ABI と `dup2` を使い、ppx_inline_test のランナーは C の `am_testing` と終了処理に依存する。PPX で生成したソースを Mimoid に渡す段階に加え、ランタイム境界と結果収集を検証する必要がある。今回の PATH では Dune と OCaml コンパイラを確認できず、Bonsai の展開と実行は未確認である。 [ppx_expect の C スタブ](https://github.com/janestreet/ppx_expect/blob/49b86d5ac2e11602b2464b9970e569f32c877d9b/runtime/ppx_expect_runtime_stubs.c#L54-L85) · [ppx_inline_test のランナー](https://github.com/janestreet/ppx_inline_test/blob/b0cfd25c/src/dune#L12-L19)。

## 採択後の閉包検証と子ステージ実行

[ADR 0368](../adr/0368-freeze-complete-upstream-test-closures.md) の検証器では、参照処理系と Mimoid の準備済みマニフェストを独立に読み、固定入力とロックのダイジェスト、両経路のテスト選択、共有入力を照合した。作業ディレクトリを変える対照では結果が一致し、引数順の変更や入力の変更は識別できた。全 120 行を `account-closures` で照合した報告は `.wip/work/upstream-adrs-0368-0370/closure-matrix.tsv` に置いた。この表には両経路の固定マニフェストが添付されていないため、閉包確定として数えた行は 0 件だった。

[ADR 0370](../adr/0370-enforce-child-invocation-approvals.md) の信頼ホスト経路は、固定した親承認にある ID とダイジェストで子承認を確かめ、引数や環境を起動前に照合する。固定版 Parsec の参照テスト `issue127` は承認済みの子ステージで `Right ()` を返した。同じ実行物に余分な引数を渡す対照では、出力を生成する前に拒否された。Mimoid 側の同じ固定版入力は `Text/Parsec/Pos.hs` の `deriving Data` で停止した。動的に子を選ぶ上流ビルドおよび `posix_spawn` を必要とするビルドは起動できていない。

Scala 3 の多重定義では、トップレベルと `object` の候補および Boolean 抽出子を再確認した。自作の二つの標本は Scala 3.5.0 と Mimoid で同じ出力だった。一般の複数引数リスト、型辞書付き候補、Boolean 以外の抽出子の組み合わせは未確認である。[ADR 0359](../adr/0359-distinguish-scala-overloads-and-lower-arraycopy.md)。

Koka では検査対象の既存 4 スイートが計 28 件通過した。固定版 parsing のビルド診断とは別に、作業用コピーの `ctx _` と `ctx Cons(l, _)` を `hole` 表記に置き換えた対照を調べた。第 98 行の `map` の診断は消え、第 225 行の `find` の二候補の曖昧さで停止した。この対照は固定版の実行結果に含めていない。[ADR 0327](../adr/0327-read-remaining-koka-expression-forms.md) は `ctx` で `hole` を使う構文を定め、穴のない `ctx Cons(1, _)` を拒否する。

固定した Haskell の捕捉 fixture では、別途用意した期待計画と台帳のダイジェストを `admit-splices` で照合し、検証済みの展開ソースを Mimoid のネイティブ実行形式にしたところ `42` を得た。台帳を 1 バイト以上変えた対照は SHA-256 不一致で拒否され、検証出力のディレクトリは作られなかった。これは事前生成済みソースを受け入れる経路である。[ADR 0365](../adr/0365-prepare-explicit-haskell-splice-expansions.md)。

OCaml では、OCaml 5.4.1、Dune 3.21.1、ppx_expect 0.17.3、ppx_inline_test 0.17.1 を固定した参照環境で、小さな fixture の PPX 展開を確認した。展開物は 10,450 バイトで、元の選択に含まれる三つの試験位置と生成後の登録位置が一致した。Dune のランナーは意図して設けた `expected` と `actual` の不一致一件だけを報告した。Mimoid は展開物の 21 行目で `Ppx_expect_runtime.Current_file.set` の呼び出しに必要なラベルを解決できなかった。C の捕捉操作は別の試験で確認し、Mimoid が生成した二つのネイティブ実行形式の標準出力・標準エラーを順に捕捉すると位置は 3、6 バイトで、内容は `outerr` だった。この試験では PPX ランナーを同一プロセスに接続していない。 [展開と参照実行の検証](../../scripts/upstream/fixtures/ocaml-expect/check-dune.sh) · [捕捉境界の検証](../../scripts/upstream/fixtures/ocaml-expect/check-boundaries.sh)。

## 互換構文、Dune のモジュール解決、ゲスト事前検査後の再試行

固定ソースの 120 件について取得印、ビルド定義候補と閉包を照合した。静的抽出あり 42 件、アダプター拒否 62 件、探索範囲に対応候補が無いもの 16 件だった。各行を `.wip/work/upstream-adrs-0371-0373/rerun.tsv` に保存した。実行に進んだ Parsec 以外の 119 件は、候補拒否 62 件、テスト入口が未確定 16 件、抽出済みだが固定マニフェスト未提出 41 件で止まった。

Parsec の `issue127` は、承認済みの参照実行形式を隔離内で再実行し、終了コード 0 と `Right ()` を得た。同じ入口の Mimoid ビルドは `Text/Parsec/Pos.hs` の `deriving Data` で終了コード 1 だった。両処理系で上流試験の照合を完了したライブラリは 0 本である。自作の結果照合 fixture では、参照側を終了コード 1 にしても Mimoid 側の終了コード 0 と出力がログに保存された。

[ADR 0373](../adr/0373-broker-upstream-build-tool-processes-in-a-linux-guest.md) の事前検査は、承認済み計画のダイジェスト、ゲストの固定物と依存マニフェストを確認する。既存の Colima ゲストには cgroup v2 があったが、`/sys/fs/selinux/enforce` を読めず、Dune も見つからなかった。起動に必要な実行時の強制を確認できないため、この環境で上流ビルドツールを起動していない。根拠は `guest-capabilities.log` に保存した。

Koka 3.1.3 の公式 macOS arm64 配布物のダイジェストを照合し、`ctx _` と `ctx Cons(1, _)` の最小例を実行した。前者は `42`、後者は `[1,2]` と `[1,3]` を返し、Mimoid の明示プロファイルでも一致した。固定版 parsing が使う版を確定できていないため、このプロファイルを parsing の判定には割り当てていない。同じ固定版 parsing の既定構文でのビルドは `ast-parser.kk:98:200` の `map` の曖昧さで止まる。 [ADR 0371](../adr/0371-select-koka-context-hole-syntax-by-version.md) · [Koka 3.1.3 の配布物](https://github.com/koka-lang/koka/releases/tag/v3.1.3)。

固定版 Dream `e7015527` では、`--dune-module-map` に `dream-pure` の所有元と公開パスを指定し、同じ固定版のソースを使ってコンパイルを試した。`Dream_pure.Formats`、`Dream_pure.Message`、`Dream_pure.Stream` の参照を越え、`site_prefix.ml:35` の `Router.path` で止まった。同じ固定版の `router.ml` と所有元内の別名を加えると、`site_prefix.ml:55` の `Lwt.map` で止まった。外部依存の Lwt を閉包に入れていないためである。この試行はライブラリのコンパイル診断として記録し、上流テストの実行件数には含めていない。 [ADR 0372](../adr/0372-resolve-ocaml-dune-wrapped-library-modules.md)。

ネストした OCaml の `.mli` にあるラベルを解決する回帰例は、ネイティブと Wasm の両方で通過した。PPX の展開済みソースだけを与えた試行は、引き続き `Ppx_expect_runtime.Current_file.set` のラベルで止まった。Dune のモジュール対応を自動生成し、固定したランタイム依存を一緒に渡す工程が残っている。 [ADR 0314](../adr/0314-match-ocaml-arguments-by-label.md) · [ADR 0367](../adr/0367-expand-pinned-ocaml-ppx-for-inline-tests.md) · [ADR 0369](../adr/0369-bridge-ocaml-expect-test-output-capture.md)。

## Parsec、Dream、Linux ゲストの残件と依存順

確認した三つの停止箇所には、既存の決定か提案に実装の境界がある。Parsec の導出、Dream の依存固定、Linux ゲストの準備は独立に着手できる。ゲストの実機検証は、子プロセスを使う上流ツールを隔離内で評価する経路の前提になる。

### Parsec の `deriving Data`

固定版 Parsec `6845fdd1` の `SourcePos` は `String`、`Int`、`Int` を持ち、`Data` と `Typeable` を導出する。GHC 9.14.1 で固定ソースの `Data` インスタンスを確認すると、構築子名は `SourcePos`、番号は `1`、型名は `Text.Parsec.Pos.SourcePos`、欄の順は `[Char], Int, Int` だった。Mimoid 側の停止は、`Text/Parsec/Pos.hs:44` の `deriving Data` である。 [固定版 Pos.hs](https://github.com/haskell/parsec/blob/6845fdd1cad92717f6a03cf3975b16c3ec7727cd/src/Text/Parsec/Pos.hs#L28-L44)。

既存草案 `.wip/0341-support-the-haskell-extensions-that-golem-packages-need.md` の採択後に、第 3 節の `Data.Data`、`[Char]` と `Int` のインスタンス、`gfoldl`、`gunfold`、`toConstr`、`dataTypeOf` の導出を先に実装する。[ADR 0361](../adr/0361-derive-typeable-for-constrained-haskell-constructors.md) A2 で固定版 `SourcePos` の巡回と構築子メタデータを照合し、同じソースの `issue127` を再実行する。この経路を対象にした調査では、既存草案 0339 と 0340 を先行させる依存は確認されなかった。ほかの三つの Parsec スイートが要求する `tasty` と `tasty-hunit` の固定は、依存解決として並行に進められる。

### Dream の Lwt 依存

固定版 Dream `e7015527` では、`src/server/site_prefix.ml:55` が `Lwt.map` を呼び出す。Dream のサーバー用 Dune 定義と opam の依存宣言には `lwt` があり、対象入口に使う版の指定は確認できなかった。別コンポーネントの Web ドキュメント用ロックにある版は、サーバー用の固定版を示す根拠から外した。 [呼び出し](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94706afc/src/server/site_prefix.ml#L53-L57) · [依存宣言](https://github.com/camlworks/dream/blob/e701552727dfb7952cbfffae891ea1ad94706afc/src/server/dune#L4-L16)。

ローカルにある選定版 Lwt `a4b7439e`（6.1.3）は比較用候補として使った。この版の `Lwt.map` は OCaml ソースで実装されている。Lwt コアを単独で追加する対照では、入力を補うたびに `Lwt_sequence`、`Lwt_dls`、`Lwt_storage.empty` が未解決になった。コアの Dune 定義には非公開の `lwt_storage`、条件付き前処理、`lwt_rte.ml` の選択がある。候補の `lwt.ml` と `lwt.mli` を Dream のマップに加えた別の試行は、`formats.ml:20` の `Base64.encode_string` のラベルを解決できず止まった。いずれも不完全な閉包でのコンパイル診断である。 [Lwt コア定義](https://github.com/ocsigen/lwt/blob/a4b7439e388732bd8138691610991aab321c119b/src/core/dune#L1-L16) · [`map` の実装](https://github.com/ocsigen/lwt/blob/a4b7439e388732bd8138691610991aab321c119b/src/core/lwt.ml#L2041)。

[ADR 0358](../adr/0358-build-upstream-test-dependency-graphs.md)・[0368](../adr/0368-freeze-complete-upstream-test-closures.md) で Dream の対象入口に対する Lwt、Base64 などの版と生成入力を固定し、[ADR 0372](../adr/0372-resolve-ocaml-dune-wrapped-library-modules.md) のマップに実ソース、公開インターフェース、内部依存を載せる。ラベルは [ADR 0314](../adr/0314-match-ocaml-arguments-by-label.md) の契約で解決する。この入力で再試行し、既存の [ADR 0083](../adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md) が対象外とした Lwt Unix の C 境界に到達した場合は、その診断で必要な追加仕様を絞る。ここまでの試行では、その境界に到達していない。ログは `.wip/work/upstream-next-adrs/logs/` と `dream-lwt/compile.log` に置いた。

### SELinux 対応ゲスト

既存 Colima ゲストの読み取り確認では cgroup v2 を確認できた。稼働中の LSM 一覧には SELinux が無く、`/sys/fs/selinux/enforce` は読めず、Dune は PATH 上に無かった。静的な計画検査のテストは 4 件通過した。ゲストでの起動前照合と隔離の強制は未検証である。

まず [ADR 0368](../adr/0368-freeze-complete-upstream-test-closures.md) の形式で小さい検証入口のイメージ、カーネル、ポリシー、ツール、入力を固定する。[ADR 0373](../adr/0373-broker-upstream-build-tool-processes-in-a-linux-guest.md) の試行専用ゲストとブローカーで、SELinux enforcing、[ADR 0370](../adr/0370-enforce-child-invocation-approvals.md) の起動前照合、承認後の入力差し替えの防止、cgroup v2 全体の停止を確認する。これらが通ってから、固定 Dune・Containers の前処理を許可条件と拒否条件の両方で実行する。小さい入口でこの境界を検証した後に、0368 の全件の動的な依存解決へ広げる。

## Data の先行実装と固定版の再試行

固定コミットの 120 本を照合し、ビルド定義を再調査した。静的メタデータは 42 本で得られ、62 本はアダプターが候補を拒否し、16 本は探索範囲に対応候補が無かった。準備済みの依存閉包は 0 本だった。参照処理系と Mimoid の両方で実行を完了したライブラリは 0 本だった。全行の到達段階と証拠を `.wip/work/upstream-next-run/rerun.tsv` に保存した。

### Parsec

[ADR 0341](../adr/0341-support-the-haskell-extensions-that-golem-packages-need.md) を `accepted-pending` とし、第 3 節の先行実装で固定版の `Pos.hs` の `Data` 導出を確認した。GHC 9.14.1 と Mimoid は構築子名 `SourcePos`、番号 `1`、型名 `Text.Parsec.Pos.SourcePos`、欄の順 `[Char], Int, Int` に一致した。`gmapMp` と `gmapMo` の列挙順と失敗の扱いも独立した標本で確認した。

固定版の `issue127` では、既存の承認済み参照実行形式が `Right ()` を返した。Mimoid は第 3 節の実装を含むコンパイラをダイジェストで固定して実行した。Cabal の展開済み入力 26 ファイルでは、`deriving Data` を越え、`src/Text/Parsec/Token.hs` の構文解析で止まった。入口から到達する Parsec ソース 7 ファイルに絞った対照では、`src/Text/Parsec/Prim.hs` の `Control.Monad.Error.Class` が未解決だった。両方とも終了コード 1 で、Mimoid のテスト実行には達していない。ログは `.wip/work/upstream-next-run/parsec/` に保存した。

### Dream

固定版 Dream `e7015527` の関連パッケージをローカルで pin し、opam 2.5.1 と opam-repository `c3aacf3337902a4739fecb71607e5e7a524aca1d` でインストールを実行せずに解決計画を採った。対象によって Lwt の選択が異なる。

| 対象 | OCaml | 解決結果 | 選択した Lwt と Base64 |
| --- | --- | --- | --- |
| dream-pure | 5.4.1 | 36 件 | Lwt 6.1.4、Base64 3.5.2 |
| dream | 5.4.1 | 118 件 | Lwt 6.1.4、Base64 3.5.2 |
| dream のテスト | 5.4.1 | 終了コード 20。bisect_ppx が要求する ppxlib と OCaml の制約が競合 | 未解決 |
| dream のテスト | 5.3.0 | 175 件 | Lwt 5.10.3、Base64 3.5.2 |

二系統の Lwt と lwt_ppx、および Base64 の取得済み配布物は、固定レジストリの SHA-512 と照合した。版、取得 URL、ハッシュ、解決計画は `.wip/work/upstream-next-run/dream/` に保存した。Mimoid で両版の `Lwt.map` の独立した試行を実行し、どちらも `42` を確認した。Base64 単独では `base64.ml:90:68` の動的な `Format.ksprintf`、固定 Dream の `formats.ml` と Base64 を渡す試行では `formats.ml:61:9` の未提供の `Ptime.of_float_s` で終了コード 1 だった。Dune の生成ノードを含む閉包と上流テストの実行は未確定である。

### SELinux ゲストの固定入力

Fedora Cloud Base 45-1.4 arm64 の配布物を候補にし、公式 OpenPGP 鍵でチェックサムファイルの署名を検証した。取得した 596,705,280 バイトの QCOW2 は、署名済み SHA-256 `1632acc8bc14d45b6c9596a0acc71b070d3748d1abdcf1a519be5c983bb0286c` と一致した。`qemu-img check` のエラー数は 0、仮想容量は 5 GiB で、外部の backing file は無かった。検証済みイメージ、検証ログ、固定情報は `.wip/work/upstream-next-run/guest/` に保存した。ネットワークとホスト共有を無効にし、使い捨てのオーバーレイで OS を起動した。ゲストで SELinux が `Enforcing`、cgroup のファイルシステムが `cgroup2fs` であることを確認し、テスト用 cgroup は `populated 1` から `cgroup.kill` で消滅し、QEMU は終了コード 0 で停止した。Fedora の標準ポリシーは未知のクラスとパーミッションを許可する旨を起動時に記録した。上流ビルドツールの実行に必要な専用 SELinux ポリシー、ブローカー、起動前照合の強制は未確認である。 [Fedora の配布物](https://fedoraproject.org/cloud/download/) · [Fedora の署名鍵](https://fedoraproject.org/security/)。

## 参考文献

- Mimoid、[ADR 0133](../adr/0133-twenty-popular-libraries-and-sampling-ci.md)。全件の選定とビルド検査の定義。2026-12-26 参照。
- Mimoid、コミット `1726b9d46b54f0a10393ddb0f71582c25d02cdf0`。 [ファイル選定スクリプト](../../scripts/run-popular-libs.sh)、[共通 CLI の生成処理](../../languages/common/src/cli.rs)。
- Mimoid、[先行の人気ライブラリ調査](six-language-popular-library-compilation-trial.md)。対象本数と固定コミットの一部が異なる。
- 選定した固定版の出典。 [Haskell](../../languages/haskell/popular-libs.tsv)、[Scala 3](../../languages/scala3/popular-libs.tsv)、[OCaml](../../languages/ocaml/popular-libs.tsv)、[F#](../../languages/fsharp/popular-libs.tsv)、[Koka](../../languages/koka/popular-libs.tsv)、[Idris 2](../../languages/idris2/popular-libs.tsv)。
- Parsec、[コミット `6845fdd1` の `test/issue127.hs`](https://github.com/haskell/parsec/blob/6845fdd1cad92717f6a03cf3975b16c3ec7727cd/test/issue127.hs)。2026-12-26 参照。
- Typelevel、[cats-effect `afba1513` の `ArrayStack.scala`](https://github.com/typelevel/cats-effect/blob/afba15130295eabd94cfebfbbc02471f5416e7f4/core/jvm-native/src/main/scala/cats/effect/ArrayStack.scala) と [Cats `f5b36d25` の `EqSuite.scala`](https://github.com/typelevel/cats/blob/f5b36d257b2e863b144a755ac11332ba394bc1d2/tests/shared/src/test/scala/cats/tests/EqSuite.scala)。2026-12-26 参照。
- Play Framework、[コミット `5d7c6701` の `RequestExtractors.scala` 60 行目](https://github.com/playframework/playframework/blob/5d7c670191790493558459a518dcd285a904398f/core/play/src/main/scala/play/api/mvc/RequestExtractors.scala#L60)。2026-12-26 参照。
