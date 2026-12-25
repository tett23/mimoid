# ADR 0310: Koka と Scala の早い `return` を、関数からの脱出として下げる

Status: accepted-pending

## 文脈

Koka と Scala の `return e` は、囲む関数の残りを飛ばし、`e` を関数の結果にする。
`mimoid-koka` と `mimoid-scala3` は、`return e` を `e` と同じ式として下げる。
その値は捨てられ、`return` の後の式がそのまま動く。

そのため、正しいプログラムが、誤った値を黙って出す。
`if x > 3 then return 100` の後に `x + 1` と書いた関数は、`5` を渡すと `100` でなく `6` を返す。
コンパイルは成功し、文面は出ない。

メンテナーは、黙って別の動きをすることを認めないと決めた。
この ADR は、`return` を言語の決まりどおりに動かし、下げられない形はコンパイルのエラーにする。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
正しい結果は、Koka 3.2.9 と Scala 3.5.0 の出力である。
行番号は、main の `1782f9b0` のものである。

### 今の動き

| 言語 | 関数の中の形 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| Koka | `if x > 3 then return 100` の後に `x + 1`。`x` は `5` | `100` | `6` |
| Koka | `match m { Just(v) -> { if v > 3 then return v }; Nothing -> return 0 }` の後に `-1`。`m` は `Just(9)`、`Just(1)`、`Nothing` | `9`、`-1`、`0` | `-1`、`-1`、`-1` |
| Koka | `val v = match m { Nothing -> return 7; Just(x) -> x }` の後に `v * 2`。`m` は `Nothing` | `7` | `14` |
| Koka | `val r = if x > 3 then (return 1) else 2` の後に `r + 1`。`x` は `5` | `1` | `2` |
| Koka | `[1,2].map fn(x) { if x > 1 then return 50; x }` | `[1,50]` | `[1,2]` |
| Koka | `with fun ask() 7` の後に `if x > 3 then return ask()` と `ask() + 1`。`x` は `5` | `7` | `8` |
| Scala | `if (x > 3) return 100; x + 1`。`x` は `5` | `100` | `6` |
| Scala | `while (i < 10) { i += 1; if (i > n) return i * 100 }` の後に `-1`。`n` は `3` | `400` | `-1` |
| Scala | `val v = o match { case Some(x) => x; case None => return 7 }` の後に `v * 2`。`o` は `None` | `7` | `14` |
| Scala | `try { if (x > 0) return 1; println("t") } finally { println("f") }` の後に `3`。`x` は `1` | `f` を出して `1` | `t` を出して `3`。`f` は出ない |
| Scala | `if (x > 0) return; println("u")`。`x` は `1` | 何も出さない | `u` を出す |
| Scala | `1 + (if (x > 0) return 5 else 2)`。`x` は `1` | `5` | `6` |
| Scala | `for (x <- xs) { if (x > 1) return x }` の後に `0`。`xs` は `List(1, 2, 3)` | `2` | `0` |

二つの行には、`return` のほかの原因もある。
`finally` を持つ行で `f` が出ないのは、Scala の下ろしが `finally` を読まないからである。
[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) が直す。
最後の行は、`for` が本体を動かさないことにもよる。
[ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) が直す。

### 原因の場所

| 場所（`languages/`） | 今の動き |
| --- | --- |
| `koka/src/lower.rs:1674`、`:1878` | 文や式の `return e` を、`e` に下げる |
| `koka/src/lower.rs:1914` | `if c then return e` を、`c` が偽なら `()` になる `if` に下げる |
| `koka/src/typeck.rs:2292`、`:2405`、`:2524` | `e` の型を求めて捨てる。関数の戻り値の型と照らさない |
| `scala3/src/lower.rs:5066` | `return e` を `e` に、`return` だけなら `()` に下げる |

中間表現には、関数の途中の合流を表す `Join` と `Jump` がある。
共通の `ast_kit.rs` は、`match` の失敗した枝の行き先に、これを使っている。
関数からの脱出を表す式は無い。

### Koka の `return` の決まり

`return` は、最も内側の関数か無名関数から抜ける。
波かっこの塊も無名関数なので、`while` の本体や `foreach` に渡した塊の `return` は、その回だけを終える。
繰り返しそのものは続く。
`with` の文の後の部分も無名関数になるので、そこでの `return` は、`with` に渡した部分だけから抜ける。
そのため、Koka の `return` は、関数の境を越えない。

`x + (if x > 0 then return 5 else 2)` のように、引数の中に `return` を書くと、Koka 3.2.9 は内部エラーで止まる。
決まりの上では、これも囲む関数から抜ける。

### Scala の `return` の決まり

`return` は、最も内側の `def` から抜ける。
`while`、`match`、`try` の中からも抜ける。
`try` から抜けるときは、`finally` が先に動く。
その `finally` が例外を投げれば、`return` は取り消され、例外が外へ伝わる。
`finally` の中の `return` は、先に起きた例外や `return` を捨てて、自分の値を結果にする。

無名関数の中の `return` は、囲む `def` から抜ける。
Scala 3.5.0 は、この形に「Non local returns are no longer supported」の警告を出すが、プログラムは動く。
本体が `return` を持つ `for` は、無名関数を使うので、これに当たる。
この脱出は、例外 `NonLocalReturnControl` で行われる。
`catch` の `case e: Exception` は、これを捕まえない。
`NonFatal` と `scala.util.Try` も捕まえない。
`case e: Throwable` と `case _` は捕まえる。
捕まえた後は、`return` は無かったことになり、`catch` の後の式が動く。
再帰する関数では、無名関数を作った回の `def` だけが終わる。
囲む `def` が終わった後に無名関数を呼ぶと、この例外がそのまま外へ出る。

## 実装すること

### 1. 脱出の印

フロントエンドは、`return e` を、`e` を持つ印の付いた式に下げる。
印は、共通の `languages/common/src/early_return.rs` に置く関数で作る。
中間表現に新しい種類の式は足さない。
既存の `BuiltinCall` に、この目的だけの名前を付けて使う。

関数か無名関数の本体を作り終えたところで、同じファイルの変換を本体に通す。
変換の後には、印は残らない。
印の無い本体は、変換の前と同じ式のままにする。

### 2. 印を無くす変換

変換は、「値が決まった後に何をするか」を受け取り、本体を上からたどる。
印に着いたら、後の処理を使わず、`e` を関数の結果にする。

| 式 | 変換 |
| --- | --- |
| 印の付いた `e` | `e` を関数の結果にする。`e` の中の印は、先に扱う |
| `let x = v in b` の `v` に印がある | `b` を `x` を引数に取る `Join` にする。`v` の値が決まる所は、そこへの `Jump` にする |
| `if`、`Case`、`Join` | 枝ごとに変換する。条件か、調べる値に印があれば、先に `let` で束縛する |
| 呼び出し、演算、構築子の引数に印がある | 左から順に `let` で束縛し、上の `let` の行に従う |
| `While` と `TryCatch` | 3 節に従う |
| ほかの式の中に印がある | コンパイルのエラーにする |

最後の行の文面は、`` <ファイル>:<行>:<列>: unsupported return in this position `` である。

Koka の引数の中の `return` も、この表のとおりに動かす。
比べる相手の Koka 3.2.9 が動かないので、期待する値は決まりから決める。

`def` の外の `return` は、コンパイルのエラーにする。
内側の `def` の中の `return` は、内側の `def` だけの変換で扱う。

`return f(x)` は、変換の後も関数の末尾にある。
末尾の呼び出しは、末尾のまま残る。

### 3. 繰り返しと `try`（Scala）

`while` と `try` の本体は、式の途中から外へ飛べない。
そこで、`return` の値を入れる変数を、関数の呼び出しごとに一つ作る。
初めの中身は `None` で、`return e` は `Some(e)` を入れる。

- `while` の本体の中の印は、`Some(e)` を入れてその回を終える。
  条件を調べる前に変数を見て、`None` でなければ、条件を調べずに繰り返しを終える。
- `while` の条件の中の印は、`Some(e)` を入れて、条件を偽にする。
- `try` と `catch` の本体の中の印は、`Some(e)` を入れてその本体を終える。
  `finally` は、その後に動く。
- `catch` に入るときは、変数を `None` に戻す。
  `return` の後に `finally` が例外を投げ、外側の `catch` がそれを捕まえたときに、取り消された `return` の値を結果にしないためである。
- `finally` の中の印は、コンパイルのエラーにする。
- `while` と `try` の後で変数を見る。
  `Some(v)` なら `v` を関数の結果にし、`None` なら残りへ進む。

`return` を持たない `while` と `try` は、今のままにする。

`finally` を動かすことは、[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) の 3 節が受け持つ。
それが入るまで、`return` と `finally` を両方持つ `try` は、コンパイルのエラーにする。

### 4. 無名関数の中の `return`（Scala）

無名関数、名前渡しの引数、`lazy val` の中の印は、専用の値を投げる。
専用の値は、`e` と、囲む `def` のどの呼び出しのものかを表す印を持つ。
囲む `def` は、本体の全体でこれを受ける。
投げた値の印が、今の呼び出しのものなら、`e` を結果にする。
ほかの呼び出しのものと、ほかの例外は、そのまま投げなおす。
`def` が終わった後に投げられた値は、どの呼び出しのものでもないので、ふつうの例外として外へ伝わる。

3 節の変数には、`e` を入れない。
利用者の `catch` がこの値を捕まえれば、`return` は取り消され、残りの式が動くからである。

利用者の書いた `catch` は、Scala と同じく、`Throwable` と、型の無い `case` のときだけ、この値を捕まえる。
`Exception`、`NonFatal`、`Try` は捕まえない。

名前渡しの引数を遅らせることは、[ADR 0298](0298-delay-lazy-values-in-the-strict-frontends.md) が受け持つ。
それが入るまで、名前渡しの引数の中の `return` は、コンパイルのエラーにする。

`for` を無名関数に開くことは、[ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) が受け持つ。
開いた後は、この節がそのまま当てはまる。
0315 が先に入れば、`for` の中の `return` は、この節が入るまでコンパイルのエラーである。

### 5. 型

Koka の型検査は、`return e` の `e` の型を、最も内側の関数か無名関数の戻り値の型と単一化する。
`return` の式そのものの型は、今と同じく、どの型とも合うものとする。

Scala の `return e` は、`def` に書いた戻り値の型へ、本体の最後の式と同じ変換をする。

### 6. 段の分けかた

| 段 | 内容 |
| --- | --- |
| 1 | 1 節、2 節、5 節。Koka の全てと、Scala の `while`、`try`、無名関数の外の `return`。残る形はコンパイルのエラーにする |
| 2 | 3 節 |
| 3 | 4 節。`catch` が例外の型を見分けることが要るので、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の段 2 の後に入れる |

### 7. 文書

[仕様](../specifications.md)の Koka と Scala 3 の節に、`return` の動きと、段ごとに残る制限を書く。

## 実装しないこと

- `for` を `foreach`、`map`、`flatMap`、`withFilter` に開くこと。[ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) が扱う。
- `finally` の中の `return`。コンパイルのエラーにするだけにする。
- `scala.util.boundary` と `break`。
- 無名関数の中の `return` への警告。

## 不変条件

- `I1`: `return e` を通った関数の結果は `e` であり、関数の残りは動かない。`return` が取り消されたとき（`I7`）を除く。
- `I2`: `return` の前の計算と出力は、書いた順に一度だけ動く。
- `I3`: Koka の `return` は、最も内側の関数か無名関数だけを終える。
- `I4`: `return` で抜ける `try` の `finally` は、一度だけ動く。
- `I5`: 下げられない `return` は、コンパイルのエラーになる。別の動きに代えない。
- `I6`: `return` を持たない関数の中間表現は、変わらない。
- `I7`: Scala で、`finally` の例外か、利用者の `catch` が `return` を取り消したら、その値は関数の結果にならない。

境界の例を示す。

| 例 | 結果 | 不変条件 |
| --- | --- | --- |
| Koka: `if x > 3 then return 100` の後に `x + 1`。`x` は `5` と `1` | `100`、`2` | `I1` |
| Koka: `val v = match m { Nothing -> return 7; Just(x) -> x }` の後に `v * 2`。`m` は `Nothing` | `7` | `I1` |
| Koka: `[1,2].map fn(x) { if x > 1 then return 50; x }` | `[1,50]` | `I3` |
| Koka: 本体に `return ()` を持つ `while` | その回だけが終わり、繰り返しは続く | `I3` |
| Koka: `with fun ask() 7` の後の `return ask()` | `7` | `I3` |
| Scala: `1 + (if (x > 0) return 5 else 2)`。`x` は `1` と `0` | `5`、`3` | `I1` |
| Scala: `while` の中の `return i * 100` | 繰り返しを終えて、その値を返す | `I1` |
| Scala: `try { return x } finally { println("g") }` | `g` を一度出してから `x` を返す | `I2`、`I4` |
| Scala: `xs.foreach(x => if (x > 1) return x)` を `case e: Exception` の `try` で囲む。`xs` は `List(1, 2)` | `2` | `I1` |
| Scala: `val r = try { xs.foreach(x => if (x > 1) return x); 0 } catch { case _: Throwable => -5 }` の後に `r * 2` | `-10` | `I7` |
| Scala: `val r = try { try { return 1 } finally { throw new RuntimeException("z") } } catch { case _: RuntimeException => 2 }` の後に `r * 10` | `20` | `I7` |
| Scala: `while` の条件 `{ i += 1; if (i > 3) return i * 7; true }`。`i` は `0` から | `28` | `I1` |
| Scala: 再帰の外側の回が作った、`return` を持つ無名関数を、内側の回が呼ぶ | 外側の回が終わる | `I1` |
| Scala: 囲む `def` が終わった後に、`return` を持つ無名関数を呼ぶ | 例外が外へ伝わる | `I5` |
| Scala: `try { … } finally { return 3 }` | コンパイルのエラー | `I5` |
| Koka: `x + (if x > 0 then return 5 else 2)`。`x` は `1` と `0` | `5`、`2` | `I1` |

## 受けいれ条件

- `A1`: 「今の動き」の表と、境界の例の全ての行が、ネイティブと wasm で正しい結果になる。
  「今の動き」の最後の行は、[ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) が入るまで除く。
- `A2`: `languages/koka/popular-libs.tsv` と `languages/scala3/popular-libs.tsv` のライブラリで、コンパイルできなくなったファイルは、5 節の型の検査か、`I5` のエラーが理由のものだけである。
  その名前と原因を PR に書く。
- `A3`: 百万回の `return f(x)` の末尾の再帰が、スタックを使い切らずに終わる。

## テスト設計

共通の変換の試験は、`languages/common/src/early_return.rs` の中に置く。
`let`、`if`、`Case`、引数のそれぞれについて、印のある式を動かし、出力の順と結果を確かめる。
`I6` は、印の無い式を変換に通し、式が等しいことで確かめる。

言語ごとの試験は、`languages/koka/tests/adr0310.rs` と `languages/scala3/tests/adr0310.rs` に置く。
期待する出力は、Koka 3.2.9 と Scala 3.5.0 で同じソースを動かしたものにする。
Koka 3.2.9 が動かない引数の中の `return` と、コンパイルのエラーにする形は除く。
`A2` は、変更の前と後のコンパイラーで一つずつコンパイルし、通ったファイルの一覧を比べる。

## トレードオフ

### 全ての `return` を例外にする方法

`return` を投げ、関数の全体で受ければ、変換は一つで済む。
この方法は採らない。
利用者の `catch` が横取りしないように、全ての `catch` に確かめを足す必要がある。
末尾の `return f(x)` も、受ける枠の中に入り、末尾の呼び出しでなくなる。
この ADR では、関数の境を越える Scala の無名関数だけに、例外を使う。

### 中間表現に `Return` を足す方法

中間表現に足すと、全ての変換とバックエンドが、新しい制御の流れを扱うことになる。
使う言語は二つだけで、`Join` と `Jump` で表せる。
そのため、フロントエンドの側で無くす。

### 繰り返しを `Join` で表す方法

`while` を自分へ戻る `Join` にすれば、変数は要らない。
今の変換の一部は、[ADR 0229](0229-lift-nested-join-points-in-cps-recursion.md) のとおり、自分の本体から自分へ飛ぶ `Join` を扱わない。
変数を使う方法なら、`return` を持つ `while` だけに、変数を見る一回の比較が増える。

## 参考文献

- [Koka の説明書](https://koka-lang.github.io/koka/doc/book.html)
- [Scala 3 の言語仕様、6.20 節 Return Expressions](https://scala-lang.org/files/archive/spec/3.4/06-expressions.html#return-expressions)
- [Scala 3: Nonlocal Returns](https://docs.scala-lang.org/scala3/reference/dropped-features/nonlocal-returns.html)
- [ADR 0229](0229-lift-nested-join-points-in-cps-recursion.md)、[ADR 0305](0305-infer-types-in-the-scala-frontend.md)、[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md)、[ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md)
