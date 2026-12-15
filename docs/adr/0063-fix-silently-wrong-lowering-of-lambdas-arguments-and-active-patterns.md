# ADR 0063: Koka の後置の引数、Scala 3 の複数の引数の並び、F# の能動パターンの下ろしの不具合を直す

Status: accepted-pending

## 文脈

[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の実装で、足した構文と、同じ意味の今ある構文の出力を比べようとしたところ、今ある構文の下ろしが誤っていることが分かった。
Koka と Scala 3 の二つは、エラーを出さずに誤った値を出す。
F# の一つは、正しいプログラムをエラーにする。

[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) は、下ろせない宣言と解決できない名前を、捨てたり推測したりせずにエラーにすると決めた。
誤った値を黙って出す下ろしは、この方針に反し、ライブラリの検査を通っても、正しく動くかを保証しない。

この ADR は、見つかった三つの不具合を直し、同じ種類の式で、直せないものをエラーにする。

## 調査した事項

`mimoid` の main（`01bce62`）に [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の文法を足したコンパイラ（ブランチ `impl/adr-0060`）で、次のプログラムを動かした。

Koka の後置の引数は、関数の値を受け取る関数に、後置のラムダ `fn() 21` と中括弧の塊 `{ 21 }` を渡す。

```koka
fun twice(f : () -> int) : int
  f() + f()
fun main()
  println(twice fn() 21)
  println(twice { 21 })
```

期待する出力は `42` と `42` だが、`0` と `0` を出した。
`languages/koka/src/lower.rs` の `lower_app_expr` は、呼び出しの後に続く `Block` と `Lambda` を集める（1547 行）が、それを処理する `match` の `_ => {}`（1611 行）で読み飛ばしている。

Scala 3 の複数の引数の並びは、二つ目の並びに関数を渡す。

```scala
object Main:
  def f(x: Int)(g: Int => Int): Int = g(x)
  def main(args: Array[String]): Unit =
    println(f(41) { y => y + 1 })
    println(f(41)(y => y + 1))
```

期待する出力は `42` と `42` だが、`0` と、実行ごとに変わる大きな整数（`4344796944`、`4381043776` など）を出した。
`languages/scala3/src/lower.rs` の `extract_def_params`（3124 行）は、定義の全ての並びの引数を一つの並びに集める。
一方、呼び出しの下ろし（1988 行から）は、引数の並びを一つずつ下ろし、最初の並びで定義を呼んだ結果に、二つ目の並びを関数の値の呼び出しとして当てる。
また、`extract_arg_exprs`（2439 行）は括弧の引数だけを読み、中括弧の塊の引数を空の並びとして返す。

F# の能動パターンは、`let (|Even|Odd|) n = ...` を定義し、`match 3 with | Even -> ... | Odd -> ...` で使う。

```fsharp
module Main
let (|Even|Odd|) n = if n % 2 = 0 then Even else Odd
[<EntryPoint>]
let main _ =
  match 3 with
  | Even -> printfn "even"
  | Odd -> printfn "odd"
  0
```

期待する出力は `odd` だが、``ap.fs:2:40: unresolved name `Even` `` のエラーで止まった。
文法は能動パターンの名前を `ActivePatternName` として読む（`languages/fsharp/grammar/FSharp.hpeg` の 509 行）が、`languages/fsharp/src/lower.rs` にこの規則を扱う箇所が無い。
そのため、定義の本体の `Even` を、構築子として解決できていない。

## 実装すること

### Koka の後置の引数

関数の呼び出しの後に続く後置のラムダ（`fn(...) ...`）と中括弧の塊（`{ ... }`、引数の無いラムダ）を、呼び出しの最後の引数として下ろす。
括弧の引数と後置の引数を両方持つ呼び出し（`f(x) fn(y) ...`）は、括弧の引数の後に後置の引数を足す。

### Scala 3 の複数の引数の並び

複数の引数の並びを持つ関数の定義（`def f(x: Int)(g: Int => Int)`）は、今と同じく、全ての並びの引数を一つの並びにした関数として下ろす。
全ての並びを渡す呼び出し（`f(41)(g)`、`f(41) { g }`）は、一つの呼び出しとして下ろす。
一部の並びだけを渡す呼び出し（`f(41)`）は、残りの並びの引数を受け取る関数の値として下ろす。
中括弧の塊の引数は、括弧の引数と同じに扱う。

### F# の能動パターン

`let (|A|B|) x = ...` の定義は、`A` と `B` を構築子とする、この定義に固有の型を宣言したものとして扱い、本体の `A` と `B` をその構築子に解決する。
`match e with | A -> ... | B -> ...` は、定義を `e` に当てた値に対する、その構築子のパターンの照合として下ろす。
引数を持つ構築子（`| A of int` に当たる `A x`）も同じに扱う。
部分の能動パターン（`(|A|_|)`）は、`Some` と `None` を返す関数として下ろし、照合は `Some` のパターンにする。

### 同じ種類の式で直せないもの

Koka の呼び出しの引数を集める処理（`languages/koka/src/lower.rs` 1611 行の既定の分岐）と、Scala 3 の引数の並びを読む処理（`extract_arg_exprs`）は、知らない種類の構文木の節に出会ったときに、黙って読み飛ばさず、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` のエラーにする。

## 実装しないこと

- 三つのほかの、誤った値を出す下ろしの網羅的な調査。見つけたものは、この ADR と同じく ADR にして直す。
- F# の引数を持つ能動パターンの定義（`let (|Div|_|) d n = ...` の `d`）の型の検査。引数は値として渡す。

## 不変条件

- `I1`: Koka の後置のラムダと中括弧の塊は、呼び出しの最後の引数として渡される。
- `I2`: Scala 3 の複数の引数の並びを持つ関数は、全ての並びを渡す呼び出しで正しい値を返し、一部の並びを渡す呼び出しは関数の値になる。
- `I3`: F# の能動パターンの定義と照合は、定義が返した構築子の腕を選ぶ。
- `I4`: Koka の呼び出しの引数と Scala 3 の引数の並びで、知らない種類の構文木の節は、読み飛ばされずに `unsupported expression` のエラーになる。
- `I5`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 調査した事項の Koka のプログラム | `42`、`42` | `I1` |
| Koka の `println(f(1) fn(y) y + 41)`（`f` は `fun f(x : int, g : int -> int) : int` で、本体は `g(x)`） | `42` | `I1` |
| 調査した事項の Scala 3 のプログラム | `42`、`42` | `I2` |
| Scala 3 の `val h = f(41)` と `println(h(y => y + 1))` | `42` | `I2` |
| 調査した事項の F# のプログラム | `odd` | `I3` |
| F# の `let (\|Pos\|_\|) n = if n > 0 then Some n else None` と `printfn "%d" (match 5 with Pos x -> x \| _ -> 0)` | `5` | `I3` |

`I4` は、知らない種類の節を持つ構文木を作って下ろしの関数に渡す、単体のテストで確かめる。

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) のテストのうち、同じ中間表現かどうかだけを比べた行（Koka の `adr0060_i2_koka_lambda_after_an_indented_block_lowers_like_braces`、Scala 3 の `adr0060_i1_scala3_block_argument_on_the_next_line_in_parentheses`、F# の `adr0060_i1_fsharp_active_pattern_name_with_spaces`）を、出力を比べるテストに直す。

## テスト設計

`languages/koka/tests/`、`languages/scala3/tests/`、`languages/fsharp/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0063_i1_koka_trailing_lambda_is_the_last_argument` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。

## トレードオフ

三つの不具合を一つの ADR にまとめるのは、どれも [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の確かめの中で同じ時に見つかり、どれも引数とパターンの下ろしの抜けだからである。
言語ごとに分けると、[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) のテストを出力の比較に直す作業も三つに分かれる。

扱えない形をエラーにする選択は、今まで誤った値で動いていたプログラムを止める。
誤った値は正しいプログラムの意味を変えるので、止めるほうが [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の方針に合う。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- 確かめに使ったプログラムと出力: 2026-12-15、ブランチ `impl/adr-0060` のリリースのビルド
