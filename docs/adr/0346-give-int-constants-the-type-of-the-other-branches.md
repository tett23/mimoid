# ADR 0346: Scala 3 の枝の整数の定数を、ほかの枝の数の型にそろえる

Status: proposed {"depends":["docs/adr/0305-infer-types-in-the-scala-frontend.md"]}

## 文脈

[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 2 節は、「`if b then 1 else 2.0` の `1` は、`Double` に変えない」と決めた。
実装のときに Scala 3.5.0 で動かすと、`val x = if b then 1 else 2.0` の `x` は `1.0` と表示された。
決まりのとおりに作ると `1` と表示され、Scala と黙って違う。
この ADR は、枝と並びの要素で使う数の型の推論を、Scala 3.5.0 の動きにそろえる。

## 調査した事項

調査は 2026-12-26 に、aarch64 の macOS で行った。
プログラムは、`scala-cli` の `run -S 3.5.0` で動かした。
「出力」は、その値を `println` で書いたものである。
どの式でも、`b` は `true`、`n` は `val n = 1`、`O.N` は `object O` の `final val N = 1` である。

変わるのは、値が `Int` の定数で、ほかの値の型が一つの数の型にそろい、式の置かれた所が型を決めていないときである。

| 式 | 出力 |
| --- | --- |
| `val x = if b then 1 else 2.0` | `1.0` |
| `val x = if b then 1 else 2.0f` | `1.0` |
| `val x = if b then 1 else 2L` | `1` |
| `val x = 1 match { case 1 => 1; case _ => 2.0 }` | `1.0` |
| `val x = try 1 catch { case e: Exception => 2.0 }` | `1.0` |
| `List(1, 2.0)` | `List(1.0, 2.0)` |
| `Array(1, 2.0)` と `Vector(1, 2.0)` の先頭の要素 | `1.0` |
| `val x = if b then 1 else if b then 2.0f else 3.0` | `1` |
| `val x = if b then 1 else if b then "a" else 2.0` | `1` |
| `val x = if b then (if b then 1 else 2) else 2.0` | `1` |

リテラルのほかに、リテラルどうしの計算なども定数になる。
通常の変数とメソッド呼び出しは、定数として扱わない。
この表は、型を書かない `final val` や文字リテラルの `.toInt` を含め、枝か要素に置いた式の出力を示す。

| 枝か要素 | もう一方が `2.0` のときの出力 |
| --- | --- |
| `(1)`、`{ println("x"); 1 }` の値 | `1.0` |
| `1 + 1` | `2.0` |
| `1 << 2` | `4.0` |
| `~1` | `-2.0` |
| `-(1)` | `-1.0` |
| `'a'.toInt` | `97.0` |
| `O.N` | `1.0` |
| `n` | `1` |
| `5 max 3` | `5` |
| `List((1), n, 2.0)` の `(1)` | `1` |

`Any` や合併型が期待される場所では、枝の値の型を保つ。

| 式 | 出力 |
| --- | --- |
| `println(if b then 1 else 2.0)` | `1` |
| `s"${if b then 1 else 2.0}"` | `1` |
| `val y: Any = if b then 1 else 2.0` | `1` |
| `val g: Int \| Double = if b then 1 else 2.0` | `1` |

型の引数の型を受ける所と、並びの要素は、型を決めていない所に入る。

| 式 | 出力 |
| --- | --- |
| `id(if b then 1 else 2.0)`（`def id[A](x: A): A = x`） | `1.0` |
| `List(if b then 1 else 2.0)` | `List(1.0)` |

上の表の式を並べた一つのプログラムを、この ADR の決まりで作った mimoid（`15af9006`）でも動かした。
ネイティブと Wasm の、最適化の有無の四通りの出力が、Scala 3.5.0 の出力と全て一致した。

## 実装すること

[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 2 節の「`if b then 1 else 2.0` の `1` は、`Double` に変えない」と、3 節にある並びの要素の推論を、次の決まりに置き換える。
期待する数の型が明示されている場所では、3 節にある期待する型への変換を適用する。

`if`、`match`、`try` の枝と、`List`、`Array`、`Vector` の要素では、次の三つを満たすとき、`Int` の定数をほかの値の型に変える。

- 式の置かれた所が、型を決めていない。`Any` と合併型は型を決めているものとし、型の引数と並びの要素は決めていないものとする。
- `Int` の定数が一つ以上ある。
- 残りの値が一つ以上あり、すべてが同じ `Int` 以外の数の型を持つ。

`Int` の定数は、次のものである。

- `Int` のリテラルと、括弧に入れた定数。
- 単項と二項の演算子でつないだ定数。`0` で割る計算は除く。
- 最後の式が定数のブロック。
- 型を書かない `final val` で、右辺が定数のもの。
- 文字のリテラルの `.toInt`。

期待する型が決まっていない場合にこれらの条件を満たさないときは、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 2 節の残りの決まりのとおり、合併型か共通の親の型にする。

## 実装しないこと

- `Int` の定数を `Byte`、`Short`、`Char` に変えること。`val x = if b then 1 else 'c'` は、この調査の Scala 3.5.0 では `1` の番号の文字になった。mimoid の出力も同じだったので、今の作りを保つが、受けいれ条件には入れない。
- 上に挙げた形のほかの定数。`inline val` や、定数の文字列の `length` などは調べていない。

## 不変条件

- I1: 枝か要素の値が `Int` の定数と、一つの `Int` でない数の型の値だけで、置かれた所が型を決めていなければ、結果の全ての値はその数の型を持つ。
- I2: 式の置かれた所が型を決めていない場合、定数でない `Int` の値があるか、`Int` でない値の型が無いか二つ以上あれば、この規則による数の型への変換は起きない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `List(1)` | `List(1)` | I2 |
| `List(1, 2.0)` | `List(1.0, 2.0)` | I1 |
| `List((1), n, 2.0)` | `List(1, 1, 2.0)` | I2 |
| `if b then 1 else if b then 2.0f else 3.0` | `1` | I2 |

## 受けいれ条件

- A1: 「調査した事項」の表の式を並べたプログラムの出力が、最適化の有無のどちらでも、ネイティブと Wasm で Scala 3.5.0 と同じになる。

## テスト設計

A1、I1、I2 は [Scala 3 の統合テスト](../../languages/scala3/tests/adr0346.rs) で確かめる。
[標本](../../languages/scala3/tests/adr0346/constants.scala) を、最適化を切った場合と有効にした場合の両方で、ネイティブと Wasm で実行する。
出力を [Scala 3.5.0 の出力](../../languages/scala3/tests/adr0346/constants.out) と比較する。

## トレードオフ

- [ADR 0305](0305-infer-types-in-the-scala-frontend.md) の一文のとおりに作る案は、枝の定数の判定が要らなくなるが、Scala と黙って違う値を出すので採らない。
- リテラルだけを定数とする案は、`1 + 1` や `(1)` で黙って違うので採らない。
- 定数の判定は字句を見るので、Scala の定数の計算の全てとは一致しない。上に無い形では、違いが残りうる。

## 参考文献

- [Scala 3 Reference: Dropped: Weak Conformance](https://docs.scala-lang.org/scala3/reference/dropped-features/weak-conformance.html)。`Int` の定数を、ほかの値の数の型に合わせる決まりだけを残した、と書いている。
