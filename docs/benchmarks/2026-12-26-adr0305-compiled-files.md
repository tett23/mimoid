# [ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) Scala 3 のコンパイルできなくなったファイルの記録

人気のライブラリ 20 個の 5,531 ファイルのうち、[ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) を入れる前に中間表現までコンパイルできたのは 744 ファイルだった。
段 6 を入れた版では、そのうち 626 ファイルがコンパイルでき、型が分からずに止まる演算は、その 21 ファイルに 52 か所あった。

オブジェクトファイルまで進めて比べると、前にコンパイルできた 610 ファイルのうち、93 ファイルがコンパイルできなくなった。
前にコンパイルできなかった 134 ファイルのうち、51 ファイルがコンパイルできるようになった。
93 ファイルのうち 88 ファイルは、下ろしかたの無い式、パターン、演算子が理由である。
残る 5 ファイルは、前の版では、エラーを出さずに誤ったコードになっていた。

[先の記録](2026-12-26-adr0305-undetermined-types.md) は中間表現までの比較で、前の版がオブジェクトファイルを作れたかを見ていなかった。
この記録は、オブジェクトファイルまでの比較を足し、段 6 の後の直しを入れた版で計り直したものである。

## 計測条件

計測は 2026-12-26 に、Apple M1 Max、macOS 27.0 で行った。
対象は `languages/scala3/popular-libs.tsv` の 20 個のリポジトリの Scala のファイルで、`scripts/fetch-popular-libs.sh` で取得した。
「前」は `4c3a63f6` の親、「段 6」は、`ece6c75f` の後に、この記録と同じコミットの直しを入れた版の `mimoid-scala3` である。

各ファイルを、ほかのファイルを渡さずに一つだけでコンパイルした。
このため、ほかのファイルで定義した名前の型は分からない。
複数のファイルを一緒に渡すプログラムより、分からない所は多く数える（推測）。

コマンドは `mimoid-scala3 <ファイル> -o <出力> --emit mcor` と、`--emit obj` の二つで、一つのファイルを 60 秒で打ち切った。
`mcor` は中間表現まで、`obj` はオブジェクトファイルまでを作る。
前の版の `mcor` は、同じ名前の関数が二つあっても書き出すので、コンパイルできたかは `obj` で比べた。
打ち切ったのは、「前」の版の http4s の `MimeDB.scala` 一つである。
段 6 の版は、「前」の版でコンパイルできた 744 ファイルだけで動かした。
分からない所の数は、`mcor` の出力に残った、止まるときの文面を数えた。

## 型が分からない所

中間表現までコンパイルできた 626 ファイルの数である。

| 種類 | 所の数 | ファイルの数 |
| --- | ---: | ---: |
| 型で選ぶ演算（算術、比較、`==`、表示、変換、数の関数） | 52 | 21 |
| 受け手の型が分からないメンバー | 732 | 87 |
| 型の引数の情報を使う所（`cannot determine the type of a value`） | 405 | 375 |
| 例外の `getMessage` | 143 | 46 |

演算の内訳は、`==` が 10、`toString` が 10、`+` が 6、`-` が 4、`>=` と `|` が 3、`*`、`!=`、`<=` が 2、`<<`、`>>`、`>`、`<`、`^`、`toInt`、`max`、`min`、`sqrt`、`abs` が 1 である。

数えたのはコードの中の文面で、実行がそこを通るかは調べていない。

## コンパイルできなくなったファイル

オブジェクトファイルまでの比較である。

| 前 | 段 6 | ファイルの数 |
| --- | --- | ---: |
| できた | できた | 517 |
| できた | できない | 93 |
| できない | できた | 51 |
| できない | できない | 83 |

できなくなった 93 ファイルの理由は次のとおりである。

| 理由 | ファイルの数 |
| --- | ---: |
| `unsupported expression`（`NewBody` 50、`ConstrApp` 6、`FunArgType` 6、`Expr` 4、`ExprInParens` 3、`Expr1` 3、`SimpleExprTail` 1） | 73 |
| `unsupported pattern`（`Pattern1`） | 4 |
| `unsupported operator`（`<->` 7、`->` 3、`++` 1） | 11 |
| 知らない名前（`Seq`、`Conversions.stringToDate`、`java.io.File`） | 3 |
| `implicit` の引数が足りない呼び出し | 2 |

式とパターンの 77 ファイルは、[ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) の 6 節の「下ろしかたの無い形」が理由である。
演算子の 11 ファイルは、[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) がエラーにした。

### 6 節の理由に当たらない 5 ファイル

どれも、前の版では誤ったコードになっていた。
`UpdateSerializedObjects.scala` は中間表現を読み、ほかは同じ形の小さいプログラムを前の版で動かした。

| ファイル | 今のエラー | 前の版の結果 |
| --- | --- | --- |
| breeze の `UpdateSerializedObjects.scala` | `java.io.File` を知らない | `main` の中身が消え、`()` だけになった |
| scalatra の `extractors.scala` | `Conversions.stringToDate` を知らない | 欄の値の代わりに `0` を表示した |
| twitter/util の `DelegatingStatsReceiver.scala` | `Seq` を知らない | `Seq(leaf)` を使う所で異常終了した（終了コード 139） |
| circe の `syntax/package.scala` | `asJson` の `implicit` の引数が無い | 引数の無い呼び出しになり、異常終了した（終了コード 139） |
| cats の `syntax/partialOrder.scala` | `new PartialOrderOps[A](a)` の `implicit` の引数が無い | 引数の無い呼び出しになり、異常終了した（終了コード 139） |

### 前もオブジェクトファイルを作れなかった 6 ファイル

中間表現までの比較では、次の 6 ファイルもコンパイルできなくなる。
前の版も、`is defined twice` のエラーでオブジェクトファイルを作れなかった。

| ファイル | 今のエラー |
| --- | --- |
| scalatra の `Control.scala` と `NotEmpty.scala`、cats の `syntax/foldable.scala` | 引数の違う同じ名前のメソッドを二つ持つ |
| monix の `BufferOverflowException.scala` と `ExecutionRejectedException.scala` | 親を持つクラスと、親を持つ同じ名前の `object` が、同じシンボルになる |
| http4s の `SizedSeq.scala` | `Seq.empty` を知らない |
