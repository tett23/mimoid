# [ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) Scala 3 の型が分からない所の数の記録

人気のライブラリ 20 個の 5,531 ファイルのうち、段 6 の版でコンパイルできたのは 625 ファイルで、型が分からずに止まる演算は、その 21 ファイルに 52 か所あった。
[ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) を入れる前にコンパイルできた 744 ファイルのうち、119 ファイルがコンパイルできなくなった。
119 ファイルは、どれも段 5 の版で既にコンパイルできず、段 6 で増えた分は無い。

## 計測条件

計測は 2026-12-26 に、Apple M1 Max、macOS 27.0 で行った。
対象は `languages/scala3/popular-libs.tsv` の 20 個のリポジトリの Scala のファイルで、`scripts/fetch-popular-libs.sh` で取得した。
「前」は `4c3a63f6` の親、「段 5」は `15af9006`、「段 6」は段 6 を入れた版の `mimoid-scala3` である。

各ファイルを、ほかのファイルを渡さずに一つだけでコンパイルした。
このため、ほかのファイルで定義した名前の型は分からない。
複数のファイルを一緒に渡すプログラムより、分からない所は多く数える（推測）。

コマンドは `mimoid-scala3 <ファイル> -o <出力> --emit mcor` で、一つのファイルを 60 秒で打ち切った。
打ち切ったのは、「前」の版の http4s の `MimeDB.scala` 一つである。
段 6 の版は、「前」の版でコンパイルできた 744 ファイルだけで動かした。
分からない所の数は、出力に残った、止まるときの文面を数えた。

## 型が分からない所

コンパイルできた 625 ファイルの数である。

| 種類 | 所の数 | ファイルの数 |
| --- | ---: | ---: |
| 型で選ぶ演算（算術、比較、`==`、表示、変換、数の関数） | 52 | 21 |
| 受け手の型が分からないメンバー | 732 | 87 |
| 型の引数の情報を使う所（`cannot determine the type of a value`） | 413 | 382 |
| 例外の `getMessage` | 141 | 45 |

演算の内訳は、`==` が 10、`toString` が 10、`+` が 6、`-` が 4、`>=` と `|` が 3、`*`、`!=`、`<=` が 2、`<<`、`>>`、`>`、`<`、`^`、`toInt`、`max`、`min`、`sqrt`、`abs` が 1 である。

数えたのはコードの中の文面で、実行がそこを通るかは調べていない。

## コンパイルできなくなったファイル

| 理由 | ファイルの数 |
| --- | ---: |
| `unsupported expression`（`NewBody` 51、`FunArgType` 7、`ConstrApp` 7、`Expr` 6、`Expr1` 4、`ExprInParens` 3、`SimpleExprTail` 1、`ParArgumentExprs` 1） | 80 |
| `unsupported operator`（`<->` 19、`->` 4、`++` 2） | 25 |
| `unsupported pattern`（`Pattern1`） | 4 |
| `unresolved name` | 5 |
| 同じシンボルの関数が二つできる（`conflicting function definition`） | 4 |
| `unsupported stdlib or jdk symbol` | 1 |

式とパターンの 84 ファイルは、[ADR 0305](../adr/0305-infer-types-in-the-scala-frontend.md) の 6 節の「下ろしかたの無い形」が理由である。
演算子の 25 ファイルは、[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) が、その形に含めてエラーにした。
残る 10 ファイルは、6 節の理由に当たらない。
