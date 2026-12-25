# ADR 0315: Scala 3 の `for` を反復として動かし、F# のレコードの一部を変える式で変更を残す

Status: accepted-pending

## 文脈

`mimoid-scala3` は、`for` を実行しない。
`for i <- 1 to 3 do s += i` の本体は一度も動かず、`for x <- xs yield x * 2` の値は `0` になる。
`mimoid-fsharp` は、`{ r with A = 7 }` の `A = 7` を捨てて、`r` をそのまま返す。
どちらもコンパイルは成功し、文面は出ない。

メンテナーは、黙って誤った動きをしないことを、最も重く見ると決めた。
この二つは、入門書の始めに出る構文なので、多くのプログラムが当たる。

二つの原因は同じ形をしている。
下ろしが、知らない構文木を、近くにある別の値に置き換えることである。
Scala 3 の中置の演算子と、両方の言語の代入にも、同じ原因の誤りがある。
この ADR は、`for` とレコードの式を実装し、同じ所を通る演算子と代入を、動かすかエラーにする。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
今の結果は、main の `9053a1a7` に枝 `fix/scala-string-concat` を足したビルドの、ネイティブの実行ファイルの出力である。
正しい結果は、Scala 3.5.0（Java 17）と .NET SDK 8.0.428 の出力である。
行番号は、main の `e321ea6f` のものである。

### Scala 3 の今の動き

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `for i <- 1 to 3 do s += i` の後の `s` | `6` | `0` |
| `for x <- List(4, 5) do println(x)` | `4`、`5` | 何も出さない |
| `5 max 7`、`6 min 2` | `7`、`2` | `5`、`6` |
| `x %= 4`（`x` は `7`）の後の `x` | `3` | `7` |
| `a(0) += 1`（`a(0)` は `5`）の後の `a(0)` | `6` | `5` |
| `c.n += 1`（`c.n` は `4`）の後の `c.n` | `5` | `4` |

原因は、`languages/scala3/src/lower.rs` の四か所にある。

| 場所 | 今の動き |
| --- | --- |
| `lower_expr1`（5016 行から） | 構文木の `ForExpr` を見る枝が無い。終わりの `Ok(TypedExpr::scalar(unit()))`（5082 行）に落ちる |
| `combine_infix` の `_ => TypedExpr::scalar(l.expr)`（7651 行） | 知らない演算子は、左の値になる。`1 to 3` は `1` になる |
| `lower_compound_assign` の終わり（5442 行） | `+=` などの左が変数でなければ、何もせずに `()` を返す。`%=` などはここに来ず、`combine_infix` に落ちる |
| `lower_method_call` の終わり（6692 行） | 知らないメンバーは、受け手の値になる。これは [ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節が受け持つ |

文法は `for` を正しく読んでいる（`languages/scala3/grammar/Scala3.hpeg:717-747`）。
足りないのは、下ろしと標準ライブラリである。
埋め込みの `List` には `foreach` と `withFilter` が無く、`Range` と `Vector` は型そのものが無い（`languages/scala3/lib/scala/`）。

### Scala 3 の `for` の決まり

言語仕様は、`for` を `map`、`withFilter`、`flatMap`、`foreach` の呼び出しに書き換える。[^for]
値の型が違えば、これらの意味も違う。
次は、Scala 3.5.0 の出力である。

| 式 | 結果 |
| --- | --- |
| `for i <- 1 to 3 yield i` | `Vector(1, 2, 3)` |
| `for x <- List(1, 2); y <- 1 to x yield x * 10 + y` | `List(11, 21, 22)` |
| `for x <- 1 to 2; y <- List(5, 6) yield x * 10 + y` | `Vector(15, 16, 25, 26)` |
| `for x <- List(1, 2, 3); y <- (if x == 2 then None else Some(x)) yield y` | `List(1, 3)` |
| `for x <- Option(1) if x > 1 yield x` | `None` |
| `for x <- Some(1); y <- List(2, 3) yield x + y` | 型の誤り |

副作用の順も、書き換えかたで決まる。
条件は要素ごとに調べ、次の要素の条件より先に、今の要素の本体を動かす。
値の定義（`k = f(i)`）は、全ての要素について先に計算する。
次の表の `p` は条件、`f` は計算、`d` は本体が動いた印である。

| 式 | 動いた順 |
| --- | --- |
| `for i <- List(1, 2, 3) if p(i) yield f(i)`（`p` は 2 だけ偽） | `p1 f1 p2 p3 f3` |
| `for i <- 1 to 2; k = f(i) do d(k)`（`f` は 10 倍） | `f1 f2 d10 d20` |

`Range` は、両端に `Int` の端の値を使える。
`for i <- 2147483647 to 2147483647 do` の本体は、一度だけ動いて終わる。
`1 to 3 by 0` は、`IllegalArgumentException: step cannot be 0.` を投げる。
要素の数が `Int` の最大を超える `Range` も反復できるが、`length` は `IllegalArgumentException` を投げる。
表示は、作りかたで変わる。

| 式 | 表示 |
| --- | --- |
| `1 to 3`、`1 until 4` | `Range 1 to 3`、`Range 1 until 4` |
| `1 to 10 by 3` | `Range 1 to 10 by 3` |
| `1 to 0` | `empty Range 1 to 0` |

### F# の今の動き

`r` は `{ A = 1; B = 2 }`、`o` は `{ I = { V = 1; W = 2 }; N = 3 }` である。

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `{ r with A = 7 }` の `A`、`B` | `7`、`2` | `1`、`2` |
| 同じ式で、欄が `A` だけの別のレコードの型もあるとき | `7`、`2` | `7`、`0` |
| `{ mk () with A = 5 }` の `A`、`B`（`mk ()` は `r` と同じ値） | `5`、`2` | `0`、`0` |
| `{ o with I = { o.I with W = 20 } }` の `I.V`、`I.W`、`N` | `1`、`20`、`3` | `1`、`2`、`3` |
| `{ o with I.W = 30; N = 4 }` の `I.V`、`I.W`、`N` | `1`、`30`、`4` | `1`、`2`、`3` |
| `{ B = tick 2; A = tick 1 }` の `tick` の順 | `2`、`1` | `1`、`2` |
| `s.M <- 9`（`M` は `mutable` の欄）の後の `s.M` | `9` | `1` |
| `c.P <- 5`（`member val P = 1 with get, set`）の後の `c.P` | `5` | `1` |

原因は、`languages/fsharp/src/lower.rs` の二か所にある。

| 場所 | 今の動き |
| --- | --- |
| `BraceBody` を扱う所（4388-4418 行） | 書いてある欄の集まりと、欄の全てが一致するレコードだけを作る。`with` の左の式は読まない。一致する型が無ければ次の枝へ落ち、波かっこの中で最初に見つけた名前の値を返す |
| `lower_assign_target` の終わり（2719 行） | 変数と、配列の要素のほかへの代入は、右の値を計算もせずに `()` を返す |

欄を読む `r.A` は、正しく動く。
値の構築子の印を見て、`A` を持つ型の全てから選ぶからである（4315 行）。
レコードの値は、型ごとに違う印を必ず持つ。

F# の仕様では、`with` に書いていない欄を、元の値の欄から取る。[^with]
左の式は、先に一度だけ計算する。
欄の値は、`with` があってもなくても、書いてある順に計算する。[^order]
`I.W` と `I.V` のように同じ欄の中への変更が離れて書いてあれば、最初に書いた所でまとめて計算する。
`{ o with I.W = tick 30; N = tick 4; I.V = tick 5 }` の `tick` の順は、`30`、`5`、`4` である。

## 実装すること

### 1. Scala 3 の `for`

`lower_expr1` に、`ForExpr` の枝を足す。
言語仕様の書き換えの規則のとおりに、メソッドの呼び出しへ下ろす。

| 形 | 下ろす先 |
| --- | --- |
| `for p <- e do b` | `e.foreach { case p => b }` |
| `for p <- e yield b` | `e.map { case p => b }` |
| 後に生成器が続く `yield` | `e.flatMap { case p => for … yield b }` |
| 後に生成器が続く `do` | `e.foreach { case p => for … do b }` |
| `p <- e if g` | `p <- e.withFilter { case p => g }` |
| `case p <- e` | `p <- e.withFilter { case p => true; case _ => false }` |
| `p <- e; q = d` | `(p, q)` の組を作る `map` を挟む |

呼び出しは、`e.map(…)` と書いたときと同じ道で解決する。
利用者のクラスのメソッドと、`extension` のメソッドも、これで選ばれる。

パターンの変数には、`e` の要素の型を付ける。
`j <- i to 3` の `i` が `Int` だと分からないと、`to` を選べないからである。
要素の型は、`e` の型の引数から取り、`Range` では `Int` とする。
型は、今ある変数の型の表（`var_tys`）に入れる。

`e` の型が分からないときは、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節の、実行すると止まるコードにする。
文面の `<演算>` は、`foreach`、`map` などのメソッドの名前にする。
今の下ろしは、`xs.map(ys => …)` の `ys` のような、型を書いていない引数の型を知らない。
それを `for` で回すプログラムは、0305 の推論が入るまで止まる。

`for` の本体、条件、値の定義、二つめからの生成器にある `return` は、コンパイルのエラーにする。
書き換えると、無名関数の中の `return` になるからである。
[ADR 0310](0310-lower-early-returns-as-exits.md) の段 3 が、その `return` を下ろせるようにする。
段 3 が入った後は、このエラーをやめ、0310 の 4 節に従う。

### 2. Scala 3 の標準ライブラリ

`languages/scala3/lib/scala/` に、`for` が使う部分を足す。

| 型 | 足すもの |
| --- | --- |
| `List` | `foreach`、`withFilter`、`last`、`sum`、`toList`、`apply` |
| `Option` | `withFilter` |
| `Either`、`Try` | `foreach`（無ければ） |
| `Range` | 型。`Int` の `to` と `until`、`by`、`foreach`、`map`、`flatMap`、`withFilter`、`length`、`size`、`isEmpty`、`head`、`last`、`sum`、`toList`、`apply` |
| `Vector` | 型。`Range` と同じメンバー。`Range` の `map` と `flatMap` が返す |
| `Array`、`String` | `foreach`、`withFilter` |

`Range` は、始めの値、間隔、要素の数を持つ。
表示のために、書かれた終わりの値と、`to` と `until` のどちらで作ったかも持つ。
繰り返しは要素の数で数え、終わりの値を超える計算をしない。
要素の数は、`Int` の幅に丸めずに持つ。
`length` と `size` は、数が `Int` の最大を超えれば、Scala と同じく `IllegalArgumentException` を投げる。
`by 0` は、Scala と同じ文面の `IllegalArgumentException` を投げる。

空の値の `head` と `last`、範囲の外の `apply` は、Scala と同じ種類の例外を投げる。
`sum` は、要素の型の `+` で足す。
要素の型が分からなければ、1 節と同じく止まるコードにする。
整数とみなして足すことはしない。

`withFilter` は、元の値と条件を持つ値を返す。
条件は、その値の `foreach`、`map`、`flatMap` が、要素ごとに調べる。
先に全ての要素を絞ると、副作用の順が変わる。

`List`、`Range`、`Vector` の `flatMap` に渡す関数は、この三つと `Option` のどれを返してもよい。
関数の結果の型から、`toList` を足すかを決める。
結果の型が分からなければ、1 節と同じく止まるコードにする。

`Vector` と `Range` の表示と `==` は、0305 の 3 節の `List` と同じ道に載せる。
表示は、`Vector` では `Vector(1, 2)`、`Range` では「`for` の決まり」の表の形である。
`==` は三つの型のどの組でも、要素が順に等しいことである。
0305 の段 1 と段 4 が入るまで、型が `Vector` か `Range` と分かる値の表示と `==` は、止まるコードにする。
この ADR が足す型で、誤った結果を新しく増やさないためである。

`Long` と `Char` の `to`、`Map`、`Set`、`zipWithIndex` は足さない。
使えば、知らないメンバーとして止まる。

### 3. Scala 3 の中置の演算子と代入

`combine_infix` が知らない演算子は、メソッドの呼び出しとして解決する。
`l op r` は `l.op(r)`、`:` で終わる演算子は `r.op(l)` である。
どちらも、`l` を `r` より先に計算する。
見つからなければ、0305 の 6 節の `unsupported member` で止まるコードにする。
左の値を返す枝は消す。

`Int` の `max` と `min` を、`scala.math` にある定義を使って足す。
ほかの数の型では、知らないメンバーとして止まる。
`5 max 7` と `5.max(7)` の両方が動く。

`=` で終わる演算子は、比較の演算子（`<=`、`>=`、`!=`、`=` で始まるもの）を除き、代入の演算子として扱う。
左の値がその名前のメンバーを持たなければ、`l op= r` を `l = l op r` に下ろす。

代入の左には、`var` の変数、`c.n`、`a(i)` を書ける。
`c` と `a` と `i` は、一度だけ計算する。
`val` への代入と、ほかの形は、コンパイルのエラーにする。
`val` の左の値の型が分からず、演算子がメンバーかを決められなければ、1 節と同じく止まるコードにする。

### 4. F# のレコードの式

`{ e with … }` は、次の順に下ろす。

1. `e` を一度だけ計算して、変数に入れる。
2. 書いてある欄の値を、書いてある順に計算して、変数に入れる。
3. `e` の値の印で分ける。枝は、書いてある欄を全て持つレコードの型ごとに作る。
4. それぞれの枝で、書いてある欄は新しい値、ほかの欄は元の値にして、同じ型の値を作る。

型の候補は、`r.A` と同じ表（`field_accessors`）から取る。
印は値の型を必ず表すので、型の推論を待たずに、正しい型が選ばれる。
候補が一つも無ければ、コンパイルのエラーにする。

欄の名前の `R.A` と `M.R.A` は、型とモジュールの名前を外して `A` にする。
`I.W` のように欄の名前が続くものは、内側のレコードの `with` に直す。
同じ `I` に続く変更は、一つの内側の `with` にまとめ、最初に書いた所に置く。
この書き直しは、2 の計算より前に行う。

`with` の無い `{ B = …; A = … }` も、書いてある順に計算してから、型の順に並べる。
レコードのどの型とも合わない波かっこの式は、次の枝へ落とさず、コンパイルのエラーにする。

### 5. F# の代入

`lower_assign_target` が知らない左の形は、コンパイルのエラーにする。
`mutable` の欄と、`set` を持つメンバーへの代入が、これに当たる。
この二つを動かすことは、[ADR 0316](0316-assign-through-mutable-fields.md) が決める。
0316 が先に入れば、この節は、0316 が下ろさない形だけに効く。

### 6. エラーの文面

コンパイルのエラーは、`` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` とする。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と 0305 の 6 節の形である。
`return` は `` unsupported `return` in `for` ``、代入は `` unsupported assignment target `<式>` ``、レコードは `` no record type has the fields `<欄>` `` とする。

### 7. 0305、0307 との順

この ADR は、0305 を待たずに実装できる。
止まるコードを作る関数と、その文面は、先に実装するほうが作る。
0305 が後なら、1 節の要素の型は、0305 の推論の表から引くように変える。
`List` の表示と `==` の今の誤りは、0305 の段 1 と段 4 が直す。
それまでの試験は、要素を一つずつ取り出して比べる。

[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) は、`for`、`with`、中置のメソッド、`%=` などの代入を、この ADR に任せる。
0307 が先なら、これらの形は、この ADR が入るまで 0307 に従って止まる。

### 8. 文書

[仕様](../specifications.md)の Scala 3 と F# の節に、`for` の書き換え、`Range` と `Vector` の範囲、`with` の下ろしかた、エラーになる形を書く。

## 実装しないこと

- 途中で関数を抜ける `return`。[ADR 0310](0310-lower-early-returns-as-exits.md) が扱う。
- F# の `mutable` の欄と、`set` を持つメンバーへの代入。0316 が決める。
- F# の匿名レコード（`{| … |}`）と、`{ inherit … }`。コンパイルのエラーにするだけにする。
- `for` を、クロージャーを作らないループに直す最適化。実装を終えてから考える。
- Scala 2 の、`withFilter` の代わりに `filter` を使う書き換え。

## 不変条件

- `I1`: `for` の結果と副作用の順は、言語仕様の書き換えと同じになる。
- `I2`: `Range` の反復は、`Int` の端の値でも、要素の数だけ動いて終わる。
- `I3`: 知らない演算子、代入の左の形、下ろせない `return`、型の分からない演算は、別の値にならず、エラーになるか、実行すると止まる。
- `I4`: `{ e with … }` は、書いた欄だけが違う、`e` と同じ型の値になる。`e` は変わらない。
- `I5`: レコードの式は、`e`、書いてある順の欄の値、の順に、一度ずつ計算する。同じ欄の中への変更は、最初に書いた所でまとめて計算する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `for i <- 1 to 3 do s += i` | `s` は `6` | `I1` |
| `for i <- 10 to 1 by -3 do s = s * 100 + i` | `s` は `10070401` | `I1` |
| `for i <- 1 to 3; j <- i to 3 if (i + j) % 2 == 0; k = i * 10 + j do s = s * 100 + k` | `s` は `11132233` | `I1` |
| `for case Some(x) <- List(Some(1), None, Some(3)) yield x` | 要素は `1`、`3` | `I1` |
| `for (a, b) <- List((1, 2), (3, 4)) yield a * b` | 要素は `2`、`12` | `I1` |
| 「`for` の決まり」の二つの表 | 表のとおり。型の誤りの行は除く | `I1` |
| `for x <- b yield x * 5`（`b` は利用者のクラス。`map` を持つ） | `b.map(x => x * 5)` と同じ | `I1` |
| `for i <- 2147483646 to 2147483647 do c += 1` | `c` は `2` | `I2` |
| `for i <- 1 to 2147483647 by 1000000000 do c += 1` | `c` は `3` | `I2` |
| `for i <- 1 until 1 do …`、`for i <- 3 to 1 do …` | 本体は動かない | `I2` |
| `5 max 7`、`x %= 4`、`a(0) += 1`、`c.n += 1` | 「今の動き」の表の正しい結果 | `I3` |
| `val v = 3` の後の `v += 1` | コンパイルのエラー | `I3` |
| `1 nosuch 2` | 文面を出して止まる | `I3` |
| 型の分からない要素の `sum` | 文面を出して止まる | `I3` |
| `for i <- 1 to 3 do { if i > 1 then return i }` | 0310 の段 3 まで、コンパイルのエラー | `I3` |
| F# の `s.M <- 9` | コンパイルのエラー。0316 の後は `9` | `I3` |
| `{ r with A = 7 }`。欄が `A` だけの型があるときも | `7`、`2`。`r` は `1`、`2` のまま | `I4` |
| `{ r with B = 5 }`（`r` は型を書いていない引数） | `B` は `5` | `I4` |
| `{ o with I.W = 30; N = 4 }` | `1`、`30`、`4` | `I4` |
| `{ mk () with B = tick 2; A = tick 1 }` | `mk`、`tick 2`、`tick 1` の順に一度ずつ | `I5` |
| `{ o with I.W = tick 30; N = tick 4; I.V = tick 5 }` | `tick 30`、`tick 5`、`tick 4` の順に一度ずつ | `I5` |

## 受けいれ条件

- `A1`: 不変条件の表の全ての行が、ネイティブと wasm で期待どおりになる。
- `A2`: 今ある `languages/scala3` と `languages/fsharp` のテストが、出力を変えずに通る。
- `A3`: 両方の言語の `popular-libs.tsv` のライブラリで、コンパイルできなくなったファイルは、6 節のエラーが理由のものだけである。その数を PR に書く。

速さとコンパイルの時間は、記録するが、合否にしない。

## テスト設計

`languages/scala3/tests/adr0315.rs` と `languages/fsharp/tests/adr0315.rs` に置く。

- `adr0315_i1_for_follows_the_specified_translation`: 生成器、条件、値の定義、`case` の組み合わせの値と、副作用の順を確かめる。
- `adr0315_i2_ranges_stop_at_the_int_limits`: 端の値、負の間隔、空の範囲、`by 0` を確かめる。
- `adr0315_i3_unknown_operators_and_targets_are_reported`: 演算子と代入の行を、両方の言語で確かめる。
- `adr0315_i4_record_updates_keep_the_other_fields`: 欄の重なる型、入れ子、型を書いていない引数を確かめる。
- `adr0315_i5_record_fields_are_evaluated_in_source_order`: 計算の順と回数を確かめる。

期待値は、Scala 3.5.0 と .NET 8 の出力から取る。

## トレードオフ

### `for` の下ろしかた

| 案 | 直る範囲 | 弱み |
| --- | --- | --- |
| A: 仕様のとおりにメソッドの呼び出しへ書き換える（この案） | 標準の型、利用者のクラス、`extension` | 値の型が要る。型が分からない所は、0305 の推論まで止まる |
| B: 値の印を見て、`List`、`Range`、`Option` の専用のループを選ぶ | 印を持つ標準の型 | 利用者のクラスの `map` を呼ばない。`Array` と `String` は印を持たない |
| C: `Range` の `do` だけを `while` に直す | 数を数えるループ | `yield` とリストが残る |

案 A を選ぶ。
案 B は、型の推論を待たずに多くの `for` が動く。
しかし、利用者のクラスを通すには、結局は型が要り、二つの道を保つことになる。
案 C は速いが、早すぎる最適化であり、動く範囲も狭い。

### F# の `with` の型の選びかた

[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の推論を待ち、式の型で選ぶ案もある。
値の印で分ける案は、推論が無くても正しく、読む側の `r.A` と同じ道を使う。
候補の型が多いと枝が増えるが、正しさには関わらないので、印で分ける案を選ぶ。

### F# の `mutable` の欄

この ADR で実装する案もある。
欄を参照のセルに変えると、欄を読む所、パターン、比較の全てが変わる。
比較は 0303 が作りなおすので、二つを同時に変えると、互いの変更がぶつかる。
この ADR では、黙って捨てることだけをやめ、欄の表しかたは 0316 に分ける。

## 参考文献

- [ADR 0051: 下ろし方の無い宣言を報告する](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0072: Scala 3 の標準ライブラリと JDK の境界](0072-scala3-standard-library-and-jdk-boundary.md)
- [ADR 0303: F# のフロントエンドの型の推論](0303-infer-types-in-the-fsharp-frontend.md)
- [ADR 0305: Scala 3 のフロントエンドの型の推論](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0316: 可変の欄と要素への代入](0316-assign-through-mutable-fields.md)
- [ADR 0307: 下ろしかたの無い形を誤りにする](0307-reject-unsupported-expressions-and-patterns.md)
- [ADR 0310: Koka と Scala の早い `return`](0310-lower-early-returns-as-exits.md)

[^for]: scala/scala3 `7cb83436` の `docs/_spec/06-expressions.md:728-800`。
[^with]: fsharp/fslang-spec `79b7053` の `spec/expressions.md:503-560`。
[^order]: 同じ版の `spec/expressions.md:476-478`。
