# 6 言語の人気ライブラリを用いたコンパイル検査

## 概要

`languages/` の 6 言語のコンパイラ（Haskell、Scala 3、OCaml、F#、Idris 2、Koka）で、GitHub のスター数が多く、それなりの規模を持つライブラリを言語ごとに 10 個ずつ選び、ソースのファイルを一つずつコンパイルした。
問いは二つある。
一つは、実際のライブラリのソースを `mimoid` がどこまでコンパイルできるかである。
もう一つは、コンパイルできないときに何が足りないかであり、その答えを今後の ADR の材料になる不足の一覧にまとめる。

結果として、60 個のライブラリのうち通過したものは一つも無い。
検査した 7,416 ファイル（1,551,120 行）のうち、オブジェクトファイルまで出たものは 4,282 ファイル（57.7%）である。
残りは、構文エラーが 940 ファイル、下ろし（lowering）のエラーが 2,054 ファイル、時間の打ち切りが 133 ファイル、パニックが 7 ファイルだった。

ただし、オブジェクトファイルが出たことは、ソースをコンパイルできたことを意味しない。
Scala 3、OCaml、F# のフロントエンドは、扱えない宣言（クラスやトレイトのメソッド、入れ子のモジュール、`namespace` の中の宣言など）をエラーにせず黙って捨てる。
オブジェクトファイルが出たファイルで、本体を持つ定義のうち中間表現に取り込まれた割合は、Scala 3 で 8%、OCaml で 4%、F# で 0% だった。

不足は、言語をまたぐものと言語ごとのものに分かれる。
言語をまたぐ最大の不足は、ファイルをまたぐ名前解決と標準のライブラリが無いことで、下ろしのエラーの 96%（2,054 ファイル中 1,972 ファイル）がこれである。
次に大きいのは、上に書いた定義の黙った取りこぼしである。
言語ごとの不足では、Haskell の構文（CPP、`module` の再輸出、レコード構文など）が最も多く、Haskell のファイルの 72% が構文エラーで止まった。
未確認の範囲は、[限界と確信度](#限界と確信度)にまとめた。

## 範囲と方法

### 対象の版

コンパイラは、`mimoid` の `main`（`b620a21008682af91256ec03840c0c4cfae5c5f0`）を `sh scripts/build-languages.sh` でビルドした `mimoid-hs`、`mimoid-scala3`、`mimoid-ocaml`、`mimoid-fsharp`、`mimoid-idris2`、`mimoid-koka` である。
`libpeghs` は `0.1.0-rc10` を使った。
環境は aarch64-apple-darwin（macOS）である。
Haskell のフロントエンドは、[ADR 0048](https://github.com/tett23/mimoid/blob/docs/propose-adr-0048-0050-haskell-peg/docs/adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md) と [ADR 0049](https://github.com/tett23/mimoid/blob/docs/propose-adr-0048-0050-haskell-peg/docs/adr/0049-haskell-base-library-for-peg-runtime.md) の実装（[PR 46](https://github.com/tett23/mimoid/pull/46)、[PR 45](https://github.com/tett23/mimoid/pull/45)）で変わる途中であり、この調査の結果はその前の状態を表す。

### ライブラリの選び方

ライブラリは、次の手順で言語ごとに 10 個選んだ。
データ源は GitHub の検索 API（`search/repositories?q=language:<言語>&sort=stars&order=desc&per_page=100`）で、2026-12-14（UTC）に取得した。
Koka と Idris 2 は言語の検索だけでは候補が足りないので、名前、説明、トピックの検索（`q=koka in:name,description,topics`、`q=idris2 in:name,description,topics`）の結果を合わせた。

1. スター数の多い順に並べる。
2. 次の条件をすべて満たすものだけを残す。
   - ライブラリである。再利用のためのパッケージを主な成果物とし、アプリケーション、ツール、コンパイラ、言語処理系、学習用の教材、リンク集は外す。
   - アーカイブされておらず、取得日から 2 年以内（2024-12-14 以降）に push がある。
   - 対象の言語で書かれている。Scala は Scala 3 のビルドを公式に持つもの、Idris は Idris 2 のもの、OCaml は OCaml の構文（Reason や ReScript でない）のものに限る。
   - 規模が、テストなどを除いたソースで 1,000 行以上 150,000 行以下である。Koka は該当するライブラリが少ないので下限を 400 行に下げた。
3. 残ったものを上から 10 個取る。

行数は、各リポジトリを `git clone --depth 1` で取得し、次のファイルを数えた。
拡張子は Haskell が `.hs`、Scala が `.scala`、OCaml が `.ml`、F# が `.fs`、Idris 2 が `.idr`、Koka が `.kk` である。
パスの要素が `test`、`tests`、`spec`、`bench`、`benchmark`、`example`、`sample`、`doc`、`demo` や、`-test`、`.Tests` などで終わるディレクトリの下のファイルは除いた。
Scala は、Scala 2 専用のディレクトリ（`scala-2*`）、sbt の定義（`project/`、`sbt-plugin`）、Scala.js と Scala Native 専用のディレクトリ（`js/`、`native/`）も除いた。
`twitter/util` は、Scala 3 のビルドを持つ 17 のサブプロジェクト（`util-core` など）だけを対象にした。
`koka-lang/koka` はコンパイラ（Haskell）を除き、標準のライブラリ（`lib/std`）だけを対象にした。
古い版の標準のライブラリ（`lib/v1`）は、今の Koka の構文で書かれていないので除いた。

### 選んだライブラリ

| 言語 | ライブラリ | スター | 最後の push | 検査したコミット | ファイル | 行 |
| --- | --- | ---: | --- | --- | ---: | ---: |
| Haskell | [meta/Haxl](https://github.com/meta/Haxl) | 4,369 | 2026-03-15 | `b33c1c1f13` | 19 | 5,471 |
| Haskell | [jaspervdj/hakyll](https://github.com/jaspervdj/hakyll) | 2,880 | 2026-11-17 | `0bdf83cb3c` | 58 | 9,666 |
| Haskell | [yesodweb/yesod](https://github.com/yesodweb/yesod) | 2,730 | 2026-12-09 | `3d77fe50e4` | 116 | 24,925 |
| Haskell | [dmjio/miso](https://github.com/dmjio/miso) | 2,454 | 2026-12-13 | `9d99123932` | 154 | 50,458 |
| Haskell | [ekmett/lens](https://github.com/ekmett/lens) | 2,108 | 2026-11-28 | `01b5b68453` | 93 | 34,067 |
| Haskell | [haskell-servant/servant](https://github.com/haskell-servant/servant) | 1,972 | 2026-12-06 | `154f2c0c12` | 135 | 19,867 |
| Haskell | [scotty-web/scotty](https://github.com/scotty-web/scotty) | 1,775 | 2026-06-26 | `b5f4dfbdbd` | 11 | 2,837 |
| Haskell | [jtdaugherty/brick](https://github.com/jtdaugherty/brick) | 1,745 | 2026-12-02 | `d510258e7d` | 71 | 16,036 |
| Haskell | [reanimate/reanimate](https://github.com/reanimate/reanimate) | 1,503 | 2025-02-06 | `583ee9f426` | 108 | 21,328 |
| Haskell | [haskell/aeson](https://github.com/haskell/aeson) | 1,308 | 2026-12-13 | `f8e9b7a11a` | 40 | 16,120 |
| Scala 3 | [playframework/playframework](https://github.com/playframework/playframework) | 12,629 | 2026-12-13 | `63f5a2f091` | 419 | 64,578 |
| Scala 3 | [typelevel/cats](https://github.com/typelevel/cats) | 5,479 | 2026-12-07 | `f5b36d257b` | 579 | 65,356 |
| Scala 3 | [chipsalliance/chisel](https://github.com/chipsalliance/chisel) | 4,851 | 2026-12-13 | `9ce1c97105` | 347 | 56,414 |
| Scala 3 | [scalaz/scalaz](https://github.com/scalaz/scalaz) | 4,671 | 2026-12-10 | `c01f80dde8` | 339 | 47,773 |
| Scala 3 | [zio/zio](https://github.com/zio/zio) | 4,443 | 2026-12-14 | `e6f7c7aa1a` | 290 | 107,975 |
| Scala 3 | [scalanlp/breeze](https://github.com/scalanlp/breeze) | 3,467 | 2025-10-04 | `fd73d09976` | 374 | 54,676 |
| Scala 3 | [twitter/util](https://github.com/twitter/util) | 2,716 | 2025-12-08 | `8ea6954b5f` | 252 | 42,735 |
| Scala 3 | [slick/slick](https://github.com/slick/slick) | 2,667 | 2026-12-10 | `490dff1487` | 196 | 27,024 |
| Scala 3 | [scalatra/scalatra](https://github.com/scalatra/scalatra) | 2,650 | 2026-12-04 | `96adc7ab5a` | 125 | 11,908 |
| Scala 3 | [http4s/http4s](https://github.com/http4s/http4s) | 2,630 | 2026-12-12 | `af91937290` | 387 | 56,427 |
| OCaml | [mirage/irmin](https://github.com/mirage/irmin) | 1,974 | 2026-12-11 | `25e1fa603b` | 258 | 47,297 |
| OCaml | [camlworks/dream](https://github.com/camlworks/dream) | 1,902 | 2026-12-10 | `88135d3c37` | 41 | 9,842 |
| OCaml | [janestreet/incremental](https://github.com/janestreet/incremental) | 1,562 | 2026-11-03 | `371fc83a75` | 48 | 9,333 |
| OCaml | [janestreet/bonsai](https://github.com/janestreet/bonsai) | 1,471 | 2026-11-03 | `3a02b5736f` | 106 | 21,413 |
| OCaml | [janestreet/core](https://github.com/janestreet/core) | 1,419 | 2026-11-03 | `c1742bb207` | 205 | 41,194 |
| OCaml | [owlbarn/owl](https://github.com/owlbarn/owl) | 1,363 | 2026-11-18 | `436f964b7b` | 204 | 122,958 |
| OCaml | [janestreet/hardcaml](https://github.com/janestreet/hardcaml) | 1,234 | 2026-11-03 | `d9da179ea1` | 157 | 34,934 |
| OCaml | [janestreet/base](https://github.com/janestreet/base) | 1,123 | 2026-11-03 | `49a861eb32` | 171 | 47,029 |
| OCaml | [ocsigen/lwt](https://github.com/ocsigen/lwt) | 795 | 2026-12-11 | `d4938b14a5` | 37 | 14,760 |
| OCaml | [mirage/ocaml-cohttp](https://github.com/mirage/ocaml-cohttp) | 787 | 2026-12-08 | `7237b39115` | 74 | 9,667 |
| F# | [giraffe-fsharp/Giraffe](https://github.com/giraffe-fsharp/Giraffe) | 2,259 | 2026-12-08 | `9cc0ae3d3a` | 22 | 4,518 |
| F# | [bryanedds/Nu](https://github.com/bryanedds/Nu) | 1,381 | 2026-12-14 | `aab068ef85` | 222 | 99,006 |
| F# | [SuaveIO/suave](https://github.com/SuaveIO/suave) | 1,350 | 2026-12-14 | `3b3df15883` | 74 | 21,089 |
| F# | [fabulous-dev/Fabulous](https://github.com/fabulous-dev/Fabulous) | 1,312 | 2026-12-06 | `8187a66381` | 558 | 39,245 |
| F# | [fsprojects/Avalonia.FuncUI](https://github.com/fsprojects/Avalonia.FuncUI) | 1,274 | 2026-08-23 | `e2757a4216` | 211 | 15,737 |
| F# | [fscheck/FsCheck](https://github.com/fscheck/FsCheck) | 1,264 | 2026-10-21 | `1ef52cfc65` | 36 | 8,545 |
| F# | [fsbolero/Bolero](https://github.com/fsbolero/Bolero) | 1,138 | 2026-09-06 | `b138eda0fb` | 35 | 9,526 |
| F# | [fslaborg/Deedle](https://github.com/fslaborg/Deedle) | 1,007 | 2026-11-08 | `eaa64bdc86` | 60 | 30,165 |
| F# | [fsprojects/FSharpPlus](https://github.com/fsprojects/FSharpPlus) | 942 | 2026-12-13 | `f295f01fc9` | 100 | 23,873 |
| F# | [fsprojects/FSharp.Data](https://github.com/fsprojects/FSharp.Data) | 877 | 2026-12-09 | `639c9c37cb` | 59 | 21,510 |
| Idris 2 | [stefan-hoeck/idris2-elab-util](https://github.com/stefan-hoeck/idris2-elab-util) | 95 | 2026-01-26 | `90a2363256` | 23 | 4,170 |
| Idris 2 | [stefan-hoeck/idris2-dom](https://github.com/stefan-hoeck/idris2-dom) | 54 | 2026-03-10 | `2bb2071a84` | 90 | 89,750 |
| Idris 2 | [bgavran/TensorType](https://github.com/bgavran/TensorType) | 52 | 2026-12-05 | `9f9127306a` | 85 | 12,721 |
| Idris 2 | [stefan-hoeck/idris2-hedgehog](https://github.com/stefan-hoeck/idris2-hedgehog) | 40 | 2026-11-26 | `e817b9c5c7` | 18 | 9,091 |
| Idris 2 | [stefan-hoeck/idris2-sop](https://github.com/stefan-hoeck/idris2-sop) | 38 | 2025-08-14 | `1e01b67a11` | 11 | 2,549 |
| Idris 2 | [buzden/deptycheck](https://github.com/buzden/deptycheck) | 36 | 2026-12-13 | `db26f71c27` | 26 | 4,337 |
| Idris 2 | [idris-community/idris2-tls](https://github.com/idris-community/idris2-tls) | 33 | 2026-11-15 | `1cdb339954` | 50 | 7,413 |
| Idris 2 | [stefan-hoeck/idris2-async](https://github.com/stefan-hoeck/idris2-async) | 31 | 2026-05-09 | `b5d7caa9f7` | 26 | 3,646 |
| Idris 2 | [stefan-hoeck/idris2-dom-mvc](https://github.com/stefan-hoeck/idris2-dom-mvc) | 29 | 2026-04-22 | `de2c2b37e0` | 31 | 3,682 |
| Idris 2 | [stefan-hoeck/idris2-json](https://github.com/stefan-hoeck/idris2-json) | 21 | 2026-09-28 | `8b8fdfbd5d` | 15 | 2,792 |
| Koka | [koka-lang/koka](https://github.com/koka-lang/koka) | 4,162 | 2026-12-11 | `6ae33558b7` | 82 | 19,077 |
| Koka | [koka-community/std](https://github.com/koka-community/std) | 15 | 2026-09-20 | `f79a7cadd9` | 59 | 7,618 |
| Koka | [Eric-Song-Nop/kokaine](https://github.com/Eric-Song-Nop/kokaine) | 11 | 2026-12-01 | `138c09175c` | 46 | 11,377 |
| Koka | [koka-community/html](https://github.com/koka-community/html) | 7 | 2026-03-07 | `c0f682b961` | 6 | 567 |
| Koka | [koka-community/reactives](https://github.com/koka-community/reactives) | 5 | 2025-12-19 | `a760a9b943` | 1 | 647 |
| Koka | [cladam/klap](https://github.com/cladam/klap) | 4 | 2026-05-04 | `064b3345a7` | 7 | 671 |
| Koka | [HeikoRibberink/koka-hlib](https://github.com/HeikoRibberink/koka-hlib) | 3 | 2026-03-24 | `35a2be1f76` | 18 | 1,051 |
| Koka | [HeikoRibberink/koka-ui](https://github.com/HeikoRibberink/koka-ui) | 3 | 2025-08-27 | `e8ffee469f` | 14 | 422 |
| Koka | [samosica/compkoka](https://github.com/samosica/compkoka) | 3 | 2026-12-10 | `82ccd91bfd` | 13 | 1,389 |
| Koka | [syaiful6/yaml.kk](https://github.com/syaiful6/yaml.kk) | 2 | 2025-12-14 | `12a9d0b12e` | 4 | 868 |

### 外した候補

次の表は、採用した 10 個目より上位にあり、ライブラリに見えるが外した候補と、その理由である。
アプリケーション、ツール、コンパイラ、教材は数が多いので、表の後に例だけを挙げる。

| 言語 | 候補 | スター | 外した理由 |
| --- | --- | ---: | --- |
| Haskell | meta/duckling | 4,329 | 規模の上限を超える（254,416 行） |
| Haskell | xmonad/xmonad | 3,621 | ウィンドウマネージャーというアプリケーションが主な成果物である |
| Haskell | mikeizbicki/HLearn | 1,645 | 最後の push が 2016-05-29 である |
| Haskell | tensorflow/haskell、github/semantic、tidalcycles/Tidal | 1,600〜9,039 | アーカイブ済みである |
| Scala | akka/akka-core | 13,296 | 規模の上限を超える（274,645 行） |
| Scala | apache/spark | 44,782 | 規模の上限を大きく超える（リポジトリ 662MB）。分析基盤のアプリケーションでもある |
| Scala | twitter/finagle | 8,868 | Scala 3 のビルドが無い（2.12 と 2.13 だけ） |
| Scala | delta-io/delta | 9,105 | Scala 3 のビルドが無い（2.13 だけ） |
| Scala | gatling/gatling | 6,974 | 負荷試験のツールが主な成果物である。Scala 3 のビルドも無い（2.13 だけ） |
| Scala | microsoft/SynapseML | 5,265 | Scala 3 のビルドが無い（2.12 だけ） |
| Scala | airbnb/aerosolve | 4,807 | Scala 3 のビルドの設定が見当たらない（`build.sbt` が無い） |
| Scala | milessabin/shapeless | 3,402 | Scala 3 のビルドが無い（2.12 と 2.13 だけ） |
| Scala | twitter/scalding | 3,519 | Scala 3 のビルドが無い（2.11 など） |
| Scala | typelevel/fs2、typelevel/cats-effect、circe/circe | 2,254〜2,540 | 条件を満たすが、11 位以下である |
| OCaml | mirage/mirage | 3,049 | ユニカーネルを組み立てる CLI が主な成果物である |
| OCaml | BinaryAnalysisPlatform/bap | 2,264 | 解析のプラットフォームと CLI が主な成果物である |
| OCaml | ocaml-multicore/eio | 746 | 条件を満たすが、11 位以下である |
| F# | elmish/elmish | 914 | 規模の下限に満たない（822 行） |
| F# | fsprojects/FAKE、fsprojects/Paket | 1,328〜2,095 | ビルドツールと依存の管理ツールである |
| F# | haf/expecto | 742 | 条件を満たすが、11 位以下である |
| Idris 2 | typedefs/typedefs | 372 | 最後の push が 2024-05-29 である。本体は Idris 1 で書かれている |
| Idris 2 | ECburx/Idris2GL | 75 | 最後の push が 2023-11-06 である |
| Idris 2 | Russoul/Idris2-Effect | 46 | 最後の push が 2022-05-13 である |
| Idris 2 | idris-community/idris2-http | 28 | 最後の push が 2024-12-11 で、期限の 3 日前である |
| Koka | cladam/hica | 23 | Koka に変換する別の言語の処理系である |
| Koka | TimWhiting/koka-code | 5 | 未完成のプログラムを集めたリポジトリで、ライブラリではない |
| Koka | ov7a/klava | 3 | ブログの検索エンジンというアプリケーションである |

アプリケーション、ツール、コンパイラ、教材として外した例は次のとおりである。
Haskell では pandoc、shellcheck、postgrest、hadolint、purescript、elm/compiler、stack、cabal、ghc、agda、haskell-language-server を外した。
Scala では twitter/the-algorithm、lichess-org/lila、scala/scala、sbt、scala-native、scala-js、bfg-repo-cleaner、gitbucket を外した。
OCaml では infer、reason、rescript、ocaml、rocq、unison、dune、merlin、opam、utop を外した。
F# では dotnet/fsharp、Fable、marksman、darklang/dark、fvim を外した。
Idris 2 では Idris2（コンパイラ）、idris2-lsp、idris2-pack、Idris2-Erlang などのバックエンドを外した。

### 検査の手順

各ファイルを、そのファイルだけを入力にして次の順に処理した。
ライブラリの全ファイルをまとめて一つのプログラムにする検査はしていない（理由は[限界と確信度](#限界と確信度)に書いた）。

1. 構文解析: `mimoid-<言語> --dump-cst <ファイル>` が 0 で終わるかを見た。打ち切りは 30 秒である。
2. オブジェクトの生成: `mimoid-<言語> <ファイル> -o <出力> --emit obj` が 0 で終わるかを見た。打ち切りは 60 秒である。
3. 取り込み率: オブジェクトが出たファイルについて、`--no-opt --dump-mcore` で中間表現の関数の一覧を出し、ソースの定義の名前がその中にあるかを数えた。

取り込み率の分母は、ソースから正規表現で拾った「本体を持つ定義の名前」である。
Scala は `=` を含む行の `def`、OCaml は字下げ 4 以下の `let` と `and`、F# は字下げ 8 以下の `let` と `member`、Haskell は 1 列目から始まる束縛、Idris 2 は 1 列目の型の宣言、Koka は 1 列目の `fun` と `val` を数えた。
分子は、そのうち、`_` で始まらない中間表現の関数の名前に、区切り（`_`）で囲まれて現れたものの数である。
この数え方は近似であり、局所の定義や名前の衝突で上下にずれる。

ファイルを分類した区分は次のとおりである。

- 構文エラー: 手順 1 が失敗した。
- 下ろしのエラー: 手順 1 は通り、手順 2 が `mimoid compile error` などのエラーで失敗した。
- 打ち切り: 手順 1 か 2 が時間内に終わらなかった。
- パニック: 手順 2 で Rust のパニック（終了コード 101）が起きた。
- オブジェクト生成: 手順 2 まで通った。

ライブラリは、全ファイルがオブジェクト生成まで通り、かつ取り込み率が 90% 以上のときだけ「通過」とした。

### 構文エラーの原因の切り分け

構文エラーは、ファイルの全体を範囲とし、1 行 1 列の位置で報告される。
そのため、エラーの出力からは原因の構文が分からない。
原因の候補は、次の二段で絞った。

まず、ファイルを 1 列目から始まる行で塊に分け、先頭から何個の塊までなら構文解析が通るかを二分探索した。
通らなくなる最初の塊を「失敗した塊」とした。
`where`、`deriving`、閉じ括弧などで始まる 1 列目の行は、前の塊の続きとして扱った。

次に、失敗した塊の中身に正規表現の規則を当て、原因の構文の種類を決めた。
規則は、構文ごとに数行の試験プログラムを書いて構文エラーになることを確かめたものだけを使った。
どの規則にも当たらない塊は「未分類」とした。
規則による分類は Haskell だけで行った。
他の言語は構文エラーの割合が小さく、塊が大きい（クラスやモジュールの全体）ので、規則を作れなかった。

## 結果

### 言語ごとの集計

| 言語 | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Haskell | 805 | 200,775 | 582 | 153 | 4 | 0 | 66 | 42/171 (25%) |
| Scala 3 | 3,308 | 534,866 | 100 | 892 | 88 | 0 | 2,228 | 1,241/15,615 (8%) |
| OCaml | 1,301 | 358,427 | 147 | 524 | 30 | 0 | 600 | 94/2,591 (4%) |
| F# | 1,377 | 273,214 | 108 | 50 | 5 | 7 | 1,207 | 9/18,318 (0%) |
| Idris 2 | 375 | 140,151 | 1 | 221 | 5 | 0 | 148 | 10/30 (33%) |
| Koka | 250 | 43,687 | 2 | 214 | 1 | 0 | 33 | 11/16 (69%) |
| 合計 | 7,416 | 1,551,120 | 940 | 2,054 | 133 | 7 | 4,282 | 1,407/36,741 (4%) |

構文エラーの割合は、言語でまったく違う。
Haskell は 72% のファイルが構文エラーで止まった。
Idris 2（0.3%）、Koka（0.8%）、Scala 3（3.0%）、F#（7.8%）、OCaml（11.3%）は、構文解析をおおむね通る。

構文解析を通ったファイルの多くは、下ろしのエラーで止まった。
下ろしのエラーの 96%（2,054 ファイル中 1,972 ファイル）は、`unbound variable` か `unknown function` である。
これらは、ほかのファイルや標準のライブラリ、依存するパッケージで定義された名前を解決できないことによる。

オブジェクトが出たファイルでも、取り込み率は低い。
F# は 18,318 個の定義のうち 9 個、Scala 3 は 15,615 個のうち 1,241 個、OCaml は 2,591 個のうち 94 個だけが中間表現に現れた。
Haskell、Idris 2、Koka は、オブジェクトが出たファイルが少なく、分母も小さい（171、30、16 個）ので、割合は参考にとどめる。

### ライブラリごとの結果

「最も多い失敗」は、そのライブラリのファイルで最も多かった失敗の区分と、そのファイル数である。
構文エラーは、Haskell では原因の種類を、他の言語では「未分類」を示す。

#### Haskell

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| dmjio/miso | 154 | 50,458 | 94 | 53 | 0 | 0 | 7 | 2/4 (50%) | 不通過 | 名前の未解決 (53) |
| ekmett/lens | 93 | 34,067 | 74 | 12 | 3 | 0 | 4 | 2/2 (100%) | 不通過 | 構文: CPP (41) |
| haskell-servant/servant | 135 | 19,867 | 102 | 8 | 0 | 0 | 25 | - | 不通過 | 構文: `module` の再輸出 (21) |
| haskell/aeson | 40 | 16,120 | 34 | 1 | 0 | 0 | 5 | 5/126 (4%) | 不通過 | 構文: 未分類 (8) |
| jaspervdj/hakyll | 58 | 9,666 | 39 | 17 | 1 | 0 | 1 | - | 不通過 | 名前の未解決 (17) |
| jtdaugherty/brick | 71 | 16,036 | 63 | 8 | 0 | 0 | 0 | - | 不通過 | 構文: CPP (44) |
| meta/Haxl | 19 | 5,471 | 16 | 2 | 0 | 0 | 1 | - | 不通過 | 構文: CPP (6) |
| reanimate/reanimate | 108 | 21,328 | 62 | 41 | 0 | 0 | 5 | 19/19 (100%) | 不通過 | 名前の未解決 (41) |
| scotty-web/scotty | 11 | 2,837 | 7 | 2 | 0 | 0 | 2 | 0/6 (0%) | 不通過 | 名前の未解決 (2) |
| yesodweb/yesod | 116 | 24,925 | 91 | 9 | 0 | 0 | 16 | 14/14 (100%) | 不通過 | 構文: CPP (21) |
| 合計 | 805 | 200,775 | 582 | 153 | 4 | 0 | 66 | 42/171 (25%) | | |

#### Scala 3

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| chipsalliance/chisel | 347 | 56,414 | 22 | 118 | 21 | 0 | 186 | 64/722 (9%) | 不通過 | 名前の未解決 (118) |
| http4s/http4s | 387 | 56,427 | 13 | 196 | 18 | 0 | 160 | 47/521 (9%) | 不通過 | 名前の未解決 (196) |
| playframework/playframework | 419 | 64,578 | 5 | 127 | 11 | 0 | 276 | 91/1,253 (7%) | 不通過 | 名前の未解決 (126) |
| scalanlp/breeze | 374 | 54,676 | 4 | 84 | 10 | 0 | 276 | 223/1,538 (14%) | 不通過 | 名前の未解決 (84) |
| scalatra/scalatra | 125 | 11,908 | 0 | 24 | 3 | 0 | 98 | 36/651 (6%) | 不通過 | 名前の未解決 (24) |
| scalaz/scalaz | 339 | 47,773 | 1 | 57 | 4 | 0 | 277 | 301/4,075 (7%) | 不通過 | 名前の未解決 (57) |
| slick/slick | 196 | 27,024 | 7 | 53 | 0 | 0 | 136 | 31/1,513 (2%) | 不通過 | 名前の未解決 (52) |
| twitter/util | 252 | 42,735 | 7 | 76 | 12 | 0 | 157 | 84/788 (11%) | 不通過 | 名前の未解決 (75) |
| typelevel/cats | 579 | 65,356 | 4 | 62 | 4 | 0 | 509 | 297/3,999 (7%) | 不通過 | 名前の未解決 (60) |
| zio/zio | 290 | 107,975 | 37 | 95 | 5 | 0 | 153 | 67/555 (12%) | 不通過 | 名前の未解決 (95) |
| 合計 | 3,308 | 534,866 | 100 | 892 | 88 | 0 | 2,228 | 1,241/15,615 (8%) | | |

#### OCaml

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| camlworks/dream | 41 | 9,842 | 9 | 31 | 0 | 0 | 1 | 4/4 (100%) | 不通過 | 名前の未解決 (30) |
| janestreet/base | 171 | 47,029 | 5 | 83 | 7 | 0 | 76 | 25/183 (14%) | 不通過 | 名前の未解決 (73) |
| janestreet/bonsai | 106 | 21,413 | 18 | 45 | 6 | 0 | 37 | 8/230 (3%) | 不通過 | 名前の未解決 (45) |
| janestreet/core | 205 | 41,194 | 18 | 75 | 0 | 0 | 112 | 6/300 (2%) | 不通過 | 名前の未解決 (71) |
| janestreet/hardcaml | 157 | 34,934 | 25 | 57 | 0 | 0 | 75 | 21/399 (5%) | 不通過 | 名前の未解決 (54) |
| janestreet/incremental | 48 | 9,333 | 1 | 33 | 0 | 0 | 14 | 8/42 (19%) | 不通過 | 名前の未解決 (33) |
| mirage/irmin | 258 | 47,297 | 24 | 63 | 3 | 0 | 168 | 7/746 (1%) | 不通過 | 名前の未解決 (62) |
| mirage/ocaml-cohttp | 74 | 9,667 | 11 | 38 | 2 | 0 | 23 | 0/101 (0%) | 不通過 | 名前の未解決 (37) |
| ocsigen/lwt | 37 | 14,760 | 4 | 25 | 4 | 0 | 4 | 6/34 (18%) | 不通過 | 名前の未解決 (25) |
| owlbarn/owl | 204 | 122,958 | 32 | 74 | 8 | 0 | 90 | 9/552 (2%) | 不通過 | 名前の未解決 (72) |
| 合計 | 1,301 | 358,427 | 147 | 524 | 30 | 0 | 600 | 94/2,591 (4%) | | |

#### F#

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| SuaveIO/suave | 74 | 21,089 | 8 | 23 | 0 | 0 | 43 | 6/1,157 (1%) | 不通過 | 名前の未解決 (20) |
| bryanedds/Nu | 222 | 99,006 | 25 | 1 | 5 | 0 | 191 | 0/5,093 (0%) | 不通過 | 構文: 未分類 (25) |
| fabulous-dev/Fabulous | 558 | 39,245 | 1 | 0 | 0 | 0 | 557 | 0/4,700 (0%) | 不通過 | 構文: 未分類 (1) |
| fsbolero/Bolero | 35 | 9,526 | 7 | 7 | 0 | 1 | 20 | 0/305 (0%) | 不通過 | 構文: 未分類 (7) |
| fscheck/FsCheck | 36 | 8,545 | 6 | 0 | 0 | 0 | 30 | 0/621 (0%) | 不通過 | 構文: 未分類 (6) |
| fslaborg/Deedle | 60 | 30,165 | 9 | 5 | 0 | 2 | 44 | 0/2,262 (0%) | 不通過 | 構文: 未分類 (8) |
| fsprojects/Avalonia.FuncUI | 211 | 15,737 | 25 | 0 | 0 | 0 | 186 | 1/1,283 (0%) | 不通過 | 構文: 未分類 (25) |
| fsprojects/FSharp.Data | 59 | 21,510 | 12 | 9 | 0 | 3 | 35 | 0/854 (0%) | 不通過 | 構文: 未分類 (12) |
| fsprojects/FSharpPlus | 100 | 23,873 | 14 | 1 | 0 | 1 | 84 | 0/1,744 (0%) | 不通過 | 構文: 未分類 (14) |
| giraffe-fsharp/Giraffe | 22 | 4,518 | 1 | 4 | 0 | 0 | 17 | 2/299 (1%) | 不通過 | 名前の未解決 (4) |
| 合計 | 1,377 | 273,214 | 108 | 50 | 5 | 7 | 1,207 | 9/18,318 (0%) | | |

#### Idris 2

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| bgavran/TensorType | 85 | 12,721 | 0 | 48 | 0 | 0 | 37 | 6/13 (46%) | 不通過 | 名前の未解決 (48) |
| buzden/deptycheck | 26 | 4,337 | 1 | 18 | 1 | 0 | 6 | 1/1 (100%) | 不通過 | 名前の未解決 (18) |
| idris-community/idris2-tls | 50 | 7,413 | 0 | 45 | 1 | 0 | 4 | 0/2 (0%) | 不通過 | 名前の未解決 (28) |
| stefan-hoeck/idris2-async | 26 | 3,646 | 0 | 17 | 0 | 0 | 9 | 2/2 (100%) | 不通過 | 名前の未解決 (17) |
| stefan-hoeck/idris2-dom | 90 | 89,750 | 0 | 13 | 3 | 0 | 74 | 0/11 (0%) | 不通過 | 名前の未解決 (13) |
| stefan-hoeck/idris2-dom-mvc | 31 | 3,682 | 0 | 23 | 0 | 0 | 8 | 1/1 (100%) | 不通過 | 名前の未解決 (23) |
| stefan-hoeck/idris2-elab-util | 23 | 4,170 | 0 | 21 | 0 | 0 | 2 | - | 不通過 | 名前の未解決 (20) |
| stefan-hoeck/idris2-hedgehog | 18 | 9,091 | 0 | 16 | 0 | 0 | 2 | - | 不通過 | 名前の未解決 (15) |
| stefan-hoeck/idris2-json | 15 | 2,792 | 0 | 11 | 0 | 0 | 4 | - | 不通過 | 名前の未解決 (11) |
| stefan-hoeck/idris2-sop | 11 | 2,549 | 0 | 9 | 0 | 0 | 2 | - | 不通過 | 名前の未解決 (9) |
| 合計 | 375 | 140,151 | 1 | 221 | 5 | 0 | 148 | 10/30 (33%) | | |

#### Koka

| ライブラリ | ファイル | 行 | 構文エラー | 下ろしのエラー | 打ち切り | パニック | オブジェクト生成 | 取り込み率 | 判定 | 最も多い失敗 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |
| Eric-Song-Nop/kokaine | 46 | 11,377 | 0 | 43 | 0 | 0 | 3 | - | 不通過 | 名前の未解決 (38) |
| HeikoRibberink/koka-hlib | 18 | 1,051 | 0 | 15 | 0 | 0 | 3 | 2/2 (100%) | 不通過 | 名前の未解決 (14) |
| HeikoRibberink/koka-ui | 14 | 422 | 0 | 14 | 0 | 0 | 0 | - | 不通過 | 名前の未解決 (14) |
| cladam/klap | 7 | 671 | 0 | 6 | 0 | 0 | 1 | 0/1 (0%) | 不通過 | 名前の未解決 (6) |
| koka-community/html | 6 | 567 | 0 | 5 | 0 | 0 | 1 | - | 不通過 | 名前の未解決 (4) |
| koka-community/reactives | 1 | 647 | 0 | 1 | 0 | 0 | 0 | - | 不通過 | エフェクトの下ろし (1) |
| koka-community/std | 59 | 7,618 | 0 | 52 | 1 | 0 | 6 | 1/1 (100%) | 不通過 | 名前の未解決 (41) |
| koka-lang/koka | 82 | 19,077 | 2 | 64 | 0 | 0 | 16 | 8/12 (67%) | 不通過 | 名前の未解決 (60) |
| samosica/compkoka | 13 | 1,389 | 0 | 12 | 0 | 0 | 1 | - | 不通過 | 名前の未解決 (12) |
| syaiful6/yaml.kk | 4 | 868 | 0 | 2 | 0 | 0 | 2 | - | 不通過 | 名前の未解決 (2) |
| 合計 | 250 | 43,687 | 2 | 214 | 1 | 0 | 33 | 11/16 (69%) | | |

## 不足の一覧

この節は、結果を今後の ADR の材料になる不足にまとめたものである。
各項目に、影響の大きさ（ファイル数）、確かめた方法、確信度を書く。
確信度は、試験プログラムで再現し、件数も数えたものを「高」、件数は数えたが原因の特定に推測を含むものを「中」、例を数件見ただけのものを「低」とした。

### G1: ファイルをまたぐ名前解決と標準のライブラリ（全言語、確信度: 高）

下ろしのエラーのうち 1,972 ファイルは、名前を解決できずに止まった（`unbound variable` か `unknown function`）。
内訳は Scala 3 が 887、OCaml が 502、Idris 2 が 202、Koka が 191、Haskell が 153、F# が 37 である。
試験プログラムでは、OCaml の `succ`（`x |> succ`）、F# の `List.map` と `sprintf`、Idris 2 の `map`、Koka の `map` と `fst` が、標準のライブラリの名前として解決できなかった。

各コンパイラは、一つのファイルを一つのモジュールとして下ろし、`import` や `open` の先を読まない。
解決できない名前を、ライブラリの他のファイルに定義があるもの、同じファイルに定義があるもの、どちらにも無いものに分けると、どの言語でも三つが混ざる。[^names]
ライブラリの全体をコンパイルするには、モジュールの探索、`import` の解決、各言語の標準のライブラリの三つが要る。
Haskell の標準のライブラリと解決できない名前のエラーは、[ADR 0049](https://github.com/tett23/mimoid/blob/docs/propose-adr-0048-0050-haskell-peg/docs/adr/0049-haskell-base-library-for-peg-runtime.md) が peg-runtime の使う範囲で扱っている。

[^names]: 分け方は、名前の定義らしい行（`def x`、`let x`、`x =` など）を正規表現で探す近似である。標準のライブラリの名前でも、`instance` の中で同じ名前を定義していれば「同じファイルに定義がある」に入る。そのため内訳の数は示さない。

### G2: 扱えない宣言を黙って捨てる（Scala 3、F#、OCaml、Idris 2、Koka、確信度: 高）

Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドは、下ろし方を持たない宣言をエラーにせず捨てる。
捨てた宣言を呼ぶ側が同じファイルに無ければ、オブジェクトファイルは出る。
そのため、オブジェクト生成の数は、コンパイルできた量を大きく見せる。

試験プログラムで、次の宣言の中の関数が中間表現に現れないことを確かめた（`--no-opt --dump-mcore` で関数が無く、終了コードは 0）。

| 言語 | 捨てられる宣言 |
| --- | --- |
| Scala 3 | `class`、`trait`、`case class` の本体の `def`、`object` の `val`、`given`、`extension`、`implicit class` |
| F# | `namespace` の中の全ての宣言、入れ子の `module`、型の `member`、`static member`、`abstract`、型の拡張、型引数を明示した `let f<'a>` |
| OCaml | `module ... = struct ... end` の中の宣言（ファンクターを含む）、`.mli` と同じ形の `val` |
| Idris 2 | `namespace` と `parameters` の中の宣言 |
| Koka | 1 列目の `val`、`extern` |

Scala 3 の下ろし（`languages/scala3/src/lower.rs` の `lower_compilation_unit`）は、トップレベルの `def`、`object` の `def`、`enum` と `case class` の登録だけを見て、他の `Def` を読み飛ばす。
F# のライブラリのファイルは約 9 割が `namespace` で始まる（集計で除く前の 1,454 ファイルのうち 1,330 ファイル）ので、取り込み率は 0% になった。
この不足は、捨てる代わりにエラーを出せば、まず見えるようになる。
Haskell の解決できない名前について [ADR 0049](https://github.com/tett23/mimoid/blob/docs/propose-adr-0048-0050-haskell-peg/docs/adr/0049-haskell-base-library-for-peg-runtime.md) が同じ方針を取っている。

### G3: Haskell の構文（確信度: 高）

Haskell の構文エラーの 582 ファイルを、失敗した塊の構文で分けると次のとおりである。
一つのファイルには、最初に失敗した塊の構文だけを数えた。
そのため、後ろの構文の件数は、その構文を使うファイルの数より少ない。

| 構文 | ファイル | 試験プログラムの例 | ADR 0,048 で扱うか |
| --- | ---: | --- | --- |
| CPP（`#if`、`#ifdef`、`#include`） | 182 | `{-# LANGUAGE CPP #-}` と `#if 1` | 扱わない |
| `module` の書き出しでの再輸出 | 73 | `module M (module Data.List, f) where` | 扱わない |
| レコードの構築、更新、パターン、`C {..}`、`C {}` | 70 | `f r = r { x = 1 }`、`f P{..} = x` | 構築、更新、パターンを扱う。`{..}` と `{}` は書かれていない |
| 未分類 | 62 | | |
| `forall` | 31 | `f :: forall a. a -> a`、`data T = forall a. T a` | 型の中の量化を扱う |
| Template Haskell と QuasiQuote | 21 | `mkYesod "App" [parseRoutes| ... |]` | 扱わない |
| 型演算子 | 19 | `type a :+: b = Either a b` | 扱わない |
| `deriving` の無い `data` か `newtype` の後の宣言 | 16 | `data T = A Int` の次の行に `g = 1` | 扱う |
| パターンシノニム | 16 | `module M (pattern P) where` | 扱わない |
| shebang | 15 | `#!/usr/bin/env stack` | 扱わない |
| standalone deriving、deriving strategies | 13 | `deriving instance Show T`、`deriving newtype (Show)` | 扱わない |
| `case` の選択肢より浅い `where` | 12 | 選択肢を 4 桁、`where` を 2 桁に字下げ | 扱わない |
| as パターン | 10 | `f xs@(x:_) = x` | 扱う |
| 正格フィールド | 7 | `data T = T !Int` | 扱う |
| 型適用 | 6 | `show @Int 1` | 扱わない |
| タプルセクション | 5 | `(,1)` | 扱わない |
| その他（関連型、関数従属、型族、GADT、MagicHash、`let` の正格束縛、後置 `qualified`、typed TH、修飾演算子） | 24 | `class C a where type T a :: Type` など | 修飾演算子だけを扱う |

CPP は Haskell の構文エラーの 31% を占める最大の原因で、`lens`、`brick`、`yesod`、`Haxl` で最も多い失敗だった。
CPP は言語の構文ではなく前処理なので、文法を広げるのではなく、フロントエンドの前に前処理の段を置くかを決める必要がある。
`module` の再輸出、レコード構文の `{..}`、型演算子、パターンシノニムは、[ADR 0048](../adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md) の範囲の外で件数が多い。

試験プログラムでは、次の構文も構文エラーになったが、塊の分類では件数が出なかった。
view パターン（`f (g -> y) = y`）、`default` シグネチャ、暗黙の引数（`?x`）、`deriving` 節の複数行である。

### G4: 最適化の段が終わらない（Scala 3、OCaml、確信度: 中）

オブジェクトの生成の 60 秒の打ち切りは 110 ファイルで起き、Scala 3 が 86、OCaml が 17、Haskell が 4、Idris 2 が 2、Koka が 1 である。
検査は 8 並列で動かしたので、打ち切りの一部は計算機の混雑による。
単独で動かした例では、`chipsalliance/chisel` の `src/main/scala/chisel3/util/MixedVec.scala`（134 行）は、`--emit mcor` が 1.24 秒、`--no-opt --emit obj` が 1.14 秒で終わり、最適化を有効にした `--emit obj` は 150 秒で終わらなかった。
同じ条件の他の Scala 3 の 2 ファイル（292 行、231 行）も 150 秒で終わらなかった。
最適化のどの段が時間を使うか、止まらないのか遅いだけなのかは未確認である。

### G5: 数値と文字列のリテラルの下ろし（OCaml、Idris 2、F#、Koka、確信度: 高）

構文解析を通ったリテラルを、下ろしで数値にできずに止まるファイルが 56 ある（OCaml が 22、Idris 2 が 19、F# が 13、Koka が 2）。
エラーは `bad OCaml int '1L': invalid digit found in string` の形である。

- OCaml: 整数の接尾辞（`1L`、`32l`、`1n`）、16 進、8 進、2 進の整数（`0x80`、`0o755`、`0b11_1111`）、16 進の浮動小数点数（`0x1.fffffffffffffp-1`）。
- Idris 2: 16 進の整数（`0xff`、`0xC3D2E1F0`）。
- Koka: 16 進の浮動小数点数（`0x1.0p54`）。
- F#: 文字列のリテラルを数値として下ろそうとする（`bad F# int '""'`、`bad F# float '"dummyValue"'`）。どの構文で起きるかは未確認である。

### G6: F# の `for ... in` の下ろしでのパニック（確信度: 中）

F# の 12 ファイル（テストのディレクトリを除くと 7 ファイル）が、`languages/fsharp/src/lower.rs` の 1025 行で `index out of bounds: the len is 0 but the index is 0` のパニックを起こした。
その行は `for` の式の下ろしで、範囲の二つの式（`tes[0]`、`tes[1]`）があると決めて取り出している。
コレクションをたどる `for x in xs do` では範囲の式が無いので、パニックになると推測する（パニックした各ファイルの該当の式は未確認）。

### G7: Koka の関数の引数の呼び出しとフィールドの参照（確信度: 中）

試験プログラムでは、関数の型の引数を呼ぶ `fun target(f : () -> int) : int { f() }` が `unknown function 'f'` で失敗した。
構造体のフィールドの参照（`struct point(x : int, y : int)` に対する `v.x`）も `unknown function 'x'` で失敗した。
ライブラリの検査では、ほかに `unhandled algebraic effect operation` が 17 ファイル、`unlowered algebraic effect handle/resume reached mSSA` が 4 ファイルで起きた。
これらが Koka の下ろしの不足か、名前解決の不足（G1）の結果かは切り分けていない。

### G8: 構文エラーの位置（全言語、確信度: 高）

`libpeghs` の構文エラーは、範囲がファイルの全体で、位置が 1 行 1 列である（例: `"range":{"start":{"offset":0,"line":1,"column":1}, ...}`）。
この調査で原因を絞るのに二分探索を使ったのは、このためである。
同じことは [ADR 0048](https://github.com/tett23/mimoid/blob/docs/propose-adr-0048-0050-haskell-peg/docs/adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md) の調査でも書かれている。
最も遠くまで読めた位置を報告すれば、ライブラリを試す人が原因を自分で絞れる。

### G9: OCaml、F#、Scala 3 の残りの構文エラー（確信度: 低）

OCaml の 147 ファイル、F# の 108 ファイル、Scala 3 の 100 ファイルの構文エラーは、原因を分類できていない。
試験プログラムでは、OCaml の 49 個、F# の 32 個、Scala 3 の 30 個の構文のうち、構文エラーになったのは F# のインライン IL（`(# "" x : 'U #)`）だけだった。
失敗した塊は、ファンクターや型の定義の全体のように大きく、その中の一つの宣言まで絞れなかった。
構文解析の 30 秒の打ち切りも、OCaml で 13、F# で 5、Idris 2 で 3、Scala 3 で 2 ファイル起きた。

## 限界と確信度

ライブラリの全ファイルをまとめて一つのプログラムにする検査はしていない。
各コンパイラは複数のソースを `link_frontend_modules` で結ぶが、構文エラーのファイルがあるとその時点で止まるので、どのライブラリでも結果は構文エラーか G1 の名前解決のエラーになると見込んだ。
この見込みは確かめていない。

取り込み率の分母と分子は正規表現による近似である（[検査の手順](#検査の手順)）。
F# の 0% と Scala 3 の 8% は、G2 の試験プログラムの結果と合うので、傾向は確かだと考える。
一方、個々の割合の数値は数ポイント上下しうる。

Haskell の構文の分類は、最初に失敗した塊だけを見ている。
規則の順番で先に当たった種類に数えるので、一つの塊に複数の不足があるとき、後ろの種類は数えられない。
「未分類」の 62 ファイルには、昇格した型（`'False`）や、関連型を使う `class` の本体などが含まれていた。

打ち切りの件数は、8 並列での計測なので、単独での件数より多い可能性がある（G4）。

テストのディレクトリの除外は、パスの名前による。
`Suave.Tests` や `zio-examples` のように、名前の途中に区切りを持つディレクトリは最初の検査で除けず、集計のときに除いた。
除いたのは、F# の 77、OCaml の 11、Haskell の 7、`zio-examples` の 154 ファイルである。
Koka の `lib/v1` の 267 ファイルも、集計のときに除いた。

[既存の OSS ライブラリの検証](oss-libraries-compilation-trial.md)とは、方法が違うので数値を比べられない。
既存の検証は GHC Core と Scala 3 の TASTy を入力にした PoC の変換器を使い、この調査は `languages/` のソースを直接読むフロントエンドを使った。

## 再現

検査の手順は次のとおりである。
取得したライブラリのソースと、検査に使った作業用のスクリプトは、リポジトリの外に置き、コミットしていない。

```sh
sh scripts/build-languages.sh
git clone --depth 1 https://github.com/<owner>/<repo> <作業用のディレクトリ>/<言語>/<owner>_<repo>
mimoid-hs --dump-cst <ファイル>
mimoid-hs <ファイル> -o out.o --emit obj
mimoid-hs <ファイル> -o out.o --emit obj --no-opt --dump-mcore
```

各ライブラリのコミットは[選んだライブラリ](#選んだライブラリ)の表に書いた。
構文の試験プログラムは、本文の表に例として書いた数行のプログラムである。

## 参考文献

- [P1] GitHub、REST API の `search/repositories`、言語ごとのスター順の上位 100 件、取得 2026-12-14。https://docs.github.com/en/rest/search/search#search-repositories
- [P2] tett23/mimoid、`b620a21008682af91256ec03840c0c4cfae5c5f0`、`languages/scala3/src/lower.rs`（`lower_compilation_unit`）、`languages/fsharp/src/lower.rs` の 1018〜1030 行、`languages/koka/grammar/Koka.hpeg`、`languages/common/src/cli.rs`。
- [P3] tett23/mimoid、[ADR 0048](../adr/0048-haskell-syntax-for-peg-hs-generated-parsers.md)、[ADR 0049](../adr/0049-haskell-base-library-for-peg-runtime.md)（`docs/propose-adr-0048-0050-haskell-peg` ブランチ、Status: accepted-pending）。
- [P4] 各ライブラリのリポジトリの、表に示したコミットのソース。Scala 3 の対応は各リポジトリの `build.sbt`、`build.mill`、`project/Build.scala` の `scalaVersion` と `crossScalaVersions` で確かめた。
