# ADR 0317: F# の範囲、内包、`use`、`**`、型の照合を下ろし、例外に型を持たせる

Status: superseded-pending {"depends":["docs/adr/0307-reject-unsupported-expressions-and-patterns.md","docs/adr/0308-stop-when-no-pattern-matches.md"],"changes":[{"part":"`seq { a .. b }` がリストを作ること","by":["docs/adr/0319-delay-fsharp-sequences.md"],"kind":"replace"},{"part":"5 節の例外の型に `TypeInitializationException` を足すこと","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"supplement"},{"part":"5 節の、ライブラリの例外の型と文面に、今は例外を投げない所を足すこと","by":["docs/adr/0329-stop-silent-differences-in-fsharp-ranges-and-signs.md"],"kind":"supplement"}]}

## 文脈

`mimoid-fsharp` は、よく使う五つの形を読み違える。
`1 .. 3` は `1` に、`2.0 ** 3.0` は `2.0` になる。
`use` は `let` と同じで、後始末を呼ばない。
`:? T` は、どの値にも合う。
どれもコンパイルは成功し、文面は出ない。

[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) は、これらをコンパイルの誤りにする。
誤りにするだけでは、多くのプログラムが作れない。
この ADR は、これらを正しく下ろす。

`with :? E as e` には、例外に型が要る。
今の F# の例外は `failwith` に渡した文字列そのもので、`e.Message` も `exception E of int` も使えない。
そのため、例外の型もここで足す。

型が分からないと下ろせない所がある。
[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の推論を待つ所と、待たずに入る所を、段に分ける。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
正しい結果は、.NET SDK 8.0.428 の出力である。
捕まえない例外は `dotnet build` した実行形式で、ほかは `dotnet fsi` で確かめた。
今の結果は、同じ日の 00:59 に入れた `mimoid-fsharp` の、ネイティブの出力である。
行番号は、main の `e321ea6f` のものである。

### 今の動き

「`List` を使う」は、プログラムがほかで `List` の関数を使うことを指す。

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `List.sum [1 .. 2 .. 9]` | `25` | `1` |
| `Array.length [\|1 .. 4\|]` | `4` | `1` |
| `Seq.sum (seq { 1 .. 3 })` | `6` | `139` で落ちる |
| `for i in 1 .. 3 do s <- s + i` の後の `s` | `6` | `0`。`List` を使うと `139` で落ちる |
| `List.length [for i in [1; 2; 3] -> i * i]` | `3` | `1` |
| `use d = new D("a") in printfn "b"` | `b`、`dispose a` | `b` |
| `printfn "%f" (2.0 ** 3.0)` | `8.000000` | `2` |
| `printfn "%b" (box "a" :? int)` | `false` | `true` |
| `match box "a" with :? int as i -> i \| :? string as s -> 100 \| _ -> 7` | `100` | `97` |
| `printfn "%b" (box (A ()) :? B)`（`B` は `A` を継ぐ） | `false` | `true` |
| `e.Message`、`System.ArgumentException "x"`、`using` | 動く | `unresolved name` の誤り |

### 原因

| 場所（`languages/fsharp/`） | 今の動き |
| --- | --- |
| `lower_range_expr`（`src/lower.rs:2750`） | 初めの式だけを下ろし、`..` の後を読まない |
| `lower_type_test_expr`（`src/lower.rs:2973`） | 左の式だけを下ろし、型を読まない |
| `lower_pow_expr` | 左の式だけを下ろす |
| `LetKw`（`grammar/FSharp.hpeg:109`） | `use` を `let` と同じ規則で読み、下ろしが見分けない |
| `[` と `[\|` の中の式 | `for` を、値を集めない文として下ろす |
| `seq { … }` の `for` の、変数でないパターン | パターンを読まず、中の変数を束縛しない |

文法は、どの形も正しく読んでいる。
`**` は、`PowExpr`（`grammar/FSharp.hpeg:317`）が右に結び、前置の `-` より弱く読む。

### 範囲の決まり

仕様書は、範囲を演算子 `(..)` と `(.. ..)` の呼び出しとする。[^range]
次は `dotnet` の出力である。

| 式 | 結果 |
| --- | --- |
| `[1 .. 3]`、`[1 .. 2 .. 9]`、`[10 .. -3 .. 1]` | `[1; 2; 3]`、`[1; 3; 5; 7; 9]`、`[10; 7; 4; 1]` |
| `[3 .. 1]`、`[1 .. 3 .. 1]` | `[]`、`[1]` |
| `['a' .. 'e']`、`['c' .. 'a']` | `['a'; 'b'; 'c'; 'd'; 'e']`、`[]` |
| `[1.5 .. 4.0]`、`[5.0 .. -1.5 .. 0.0]` | `[1.5; 2.5; 3.5]`、`[5.0; 3.5; 2.0; 0.5]` |
| `[0.0 .. 0.1 .. 0.3]` | `[0.0; 0.1; 0.2]` |
| `[0.0 .. 0.1 .. 1.0]` | 11 個。4 個めは `0.30000000000000004`、終わりは `1` |
| `for i in 2147483646 .. 2147483647 do` | 2 回 |
| 間隔が `0` | `ArgumentException`: `The step of a range cannot be zero. (Parameter 'step')` |
| 間隔が `nan` | `ArgumentException`: `The step of a range cannot be NaN. (Parameter 'step')` |

端と間隔は、書いた順（始め、間隔、終わり）に一度ずつ計算した。

小数の範囲には、二つの計算がある。
端の差を間隔で割った値が、ちょうど 32 ビットの整数なら、`始め + 番号 * 間隔` で要素を作る。
そうでなければ、間隔を足していく（`src/FSharp.Core/prim-types.fs:6167-6197`）。[^core]
上の表の二つの `0.1` の行は、この違いから出る。

### `for` と内包の決まり

文の `for p in e do` は、`p` に合わない要素を飛ばす。[^for]
リスト、配列、`seq` の中の `for` は、合わない要素で `MatchFailureException` を投げた。

| 式 | 結果 |
| --- | --- |
| `for Some x in [Some 1; None; Some 3] do printf "%d " x` | `1 3` |
| `[for Some x in [Some 1; None; Some 3] -> x]` | `MatchFailureException` |
| `[\|for i in 1 .. 2 do for j in 1 .. 2 -> i * 10 + j\|]` | `[\|11; 12; 21; 22\|]` |
| `[for i in 1 .. 3 do if i <> 2 then yield i]` | `[1; 3]` |
| `[for i in 1 .. 2 do yield! [i; i * 10]]` | `[1; 10; 2; 20]` |
| `[for i in 1 .. 3 do i * i]`、`[1; if true then 2; 3]` | `[1; 4; 9]`、`[1; 2; 3]` |

### `use` の決まり

`use x = e1 in e2` は、`e2` を `try … finally` で囲み、終わりに `x` が `null` でなければ `Dispose` を呼ぶ。[^use]

| 場面 | 結果 |
| --- | --- |
| `use a`、`use b` の順に書く | `b`、`a` の順に後始末する |
| 本体が例外を投げる | 後始末をしてから、例外が外へ出る |
| 本体と `a` の後始末の両方が例外を投げる | `a` の後始末の例外が外へ出る |
| `for` の本体に書く | 反復ごとに後始末する |
| `null` を束縛する | 何も呼ばない |
| `D` を継ぐ `E` の値を束縛する | `D` の後始末を呼ぶ |

### 例外と型の照合の決まり

| 式 | 結果 |
| --- | --- |
| `try failwith "a" with :? System.ArgumentException -> 1 \| :? System.Exception as e -> …` | 後の枝。`e.Message` は `a` |
| `try invalidArg "x" "m" with :? System.ArgumentException as e -> e.Message` | `m (Parameter 'x')` |
| `try invalidArg "x" "m" with Failure m -> … \| _ -> "other"` | `other`。`Failure` は、ちょうど `System.Exception` の値だけに合う（`prim-types.fs:4516`）[^core] |
| `exception E2 of string * int` の `E2 ("a", 3)` の `Message` | `E2 ("a", 3)` |
| `with _ -> reraise ()` | 同じ例外が外へ出る |
| `box [1] :? int list`、`box [1] :? string list` | `true`、`false` |
| `box (A ()) :?> B` | `InvalidCastException` |

捕まえない例外では、標準エラー出力に `Unhandled exception. System.Exception: boom` と呼び出しの跡を書き、終了コード `134` で終わった。
ファイル `p.fs` の `exception E1 of int` の `E1 4` では、`P+E1: E1 4` だった。

### `**` の決まり

`**` の左は `float` で、整数では型の誤りになる。
`2.0 ** 3.0 ** 2.0` は `512`、`-x ** 2.0`（`x` は `3.0`）は `9` だった。

| 式 | 結果 |
| --- | --- |
| `nan ** 0.0`、`1.0 ** nan`、`-1.0 ** infinity` | `1` |
| `0.0 ** -1.0`、`-0.0 ** -1.0`、`-0.0 ** -2.0` | `∞`、`-∞`、`∞` |
| `-8.0 ** 3.0`、`-8.0 ** 0.5` | `-512`、`NaN` |
| `2.0 ** 1024.0`、`2.0 ** -1080.0` | `∞`、`0` |
| `0.1 ** 3.0`、`2.0 ** 0.5` | `0.0010000000000000002`、`1.4142135623730951` |

mimoid の中間表現に、小数の冪の演算は無い。
Haskell には、[ADR 0181](0181-match-ghc-floating-point-functions.md) が、真の値に最も近い `Double` を返す計算を決めている。

## 実装すること

### 1. 範囲

範囲の三つの式は、書いた順に一度ずつ計算する。
要素の数を先に求め、その回数だけ動かす。
`Int32` の端の値でも、数があふれて止まらなくなることは無い。

| 書く所 | 下ろしかた |
| --- | --- |
| `for i in a .. b do`、`for i in seq { a .. b } do` | リストを作らず、数えるループにする |
| `[a .. b]`、`[\|a .. b\|]` | リストと配列を作る |
| `seq { a .. b }` | 今の `seq` と同じく、リストを作る。0319 が入れば、読むたびに一つずつ作る |

小数の範囲は、調査の二つの計算をそのまま使う。
間隔が `0` か `nan` のときと、小数の端が `nan` のときは、.NET と同じ文面の例外を投げる。

要素の型は、三つの式のどれかで決まる。
F# は三つを同じ型にするので、一つが分かれば足りる。

| 分かること | 段 |
| --- | --- |
| 数か文字のリテラル、それを含む `+`、`-`、`*` の式、型を書いた名前、`Length` がある | 1 |
| 推論の表で分かる | 3 |
| どちらでも分からない | 3 で、0303 の 5 節に従い、実行すると止まるコードにする。それまではコンパイルの誤り |

### 2. `for` と内包

文の `for p in e do` は、`p` に合わない要素を飛ばす。
内包の `for` は、合わない要素で、[ADR 0308](0308-stop-when-no-pattern-matches.md) の F# の例外を投げる。

`[ … ]` と `[| … |]` の中の `for`、`while`、`if`、`match`、`let`、`yield`、`yield!`、`->` は、要素を書いた順に集める式として下ろす。
`seq { … }` の `for` も、変数でないパターンを束縛する。

`yield` を書かない内包では、値が `unit` でない式が要素になる。
`unit` かどうかが式の形で分かるもの（リテラル、計算、構築子、組、`printfn`、代入）は、段 1 で下ろす。
分からないものは、段 3 まで誤りにする。

反復する値の選びかたは、次のとおりにする。

| 値 | 動き |
| --- | --- |
| 範囲 | 1 節 |
| 文字列と分かる値 | UTF-16 の単位で、前から読む。`aあ😀` は四つになる |
| 配列と分かる値 | 番号の順に、そのつど読む |
| 式の形で分からない値 | 動かしたときに、値のヘッダーの印で、リスト、配列、文字列を見分け、上の行と同じに読む。どれでもなければ、文面を書いて値 `14` で止まる |

ヘッダーの印は、リストの構築子、配列、文字列で違う（`crates/mimoid-ir/src/mssa/mod.rs:76-85`、`cycle_rt.rs:17`）。
そのため、推論を待たずに、読み違えずに選べる。
見分ける部品は、[ADR 0286](0286-compare-ocaml-values-by-structure.md) の「値の種類」と共通にし、先に実装するほうが作る。
[ADR 0319](0319-delay-fsharp-sequences.md) が入れば、`seq` の値の印も見分ける。
この見分けかたは、試作していない。
`Map` と `Set` は、今の埋め込みではリストで持つので、リストとして読む。

```text
main.fs:3:10: cannot iterate over this value
```

### 3. `use`

`use x = e1` の後の部分を、0307 の `try … finally` で囲む。
後始末は、`x` の値の構築子の印で、`System.IDisposable` を実装したクラスとオブジェクト式の `Dispose` を選ぶ。
親のクラスの実装も含める。
印は値のクラスを必ず表すので、推論は要らない。
`null` なら何もしない。
どの実装にも当たらない値は、文面を書いて値 `14` で止まる。

関数 `using r f` は、`use x = r in f x` と同じにする。

ファイルとモジュールの最上位の `use`、`async` などの式の中の `use` と `use!` は、誤りのままにする。

### 4. `**`

`x ** y` は、右に結び、`float` を返す。
計算は 0181 と同じ方法で、真の値に最も近い `Double` を求める。
無限大、`nan`、負の底は、調査の表に合わせる。
共通の部品 `languages/common/src/pow.rs` に置く。
OCaml の `**` も `unsupported external` で止まるので、後で同じ部品を使える。

### 5. 例外の型

埋め込みの `FSharpCore.fs` に、`System.Exception` と、それを継ぐクラスを足す。

| 投げる所 | 例外 | 文面 |
| --- | --- | --- |
| `failwith s` | `System.Exception` | `s` |
| `invalidArg p s` | `System.ArgumentException` | `s (Parameter 'p')` |
| `invalidOp s` | `System.InvalidOperationException` | `s` |
| 合わない照合（0308） | `Microsoft.FSharp.Core.MatchFailureException` | `The match cases were incomplete` |
| 無いキーで `Map` を引く | `System.Collections.Generic.KeyNotFoundException` | `The given key was not present in the dictionary.` |
| `List.head []` | `System.ArgumentException` | `The input list was empty. (Parameter 'list')` |

`FSharpCore.fs` が今は文字列で投げている所は、全て .NET と同じ型と文面に直す。

`exception E of …` は、`System.Exception` を継ぐ型と、同じ名前の構築子とパターンにする。
`Message` は、`E1 4` のように、宣言の型で値を書いたものにする。

`raise` は、例外の値を投げる。
`reraise ()` は、`with` の枝の中で、捕まえた例外を投げなおす。
`Failure m` は、ちょうど `System.Exception` の値だけに合う。

捕まえない例外では、`Unhandled exception. <型の名前>: <文面>` と改行を標準エラー出力に書き、`134` で終わる。
呼び出しの跡は書かない。

### 6. 型の照合

`e :? T`、`:? T as x` のパターン、`e :?> T` は、`e` の型で分ける。

| `e` | 動き | 段 |
| --- | --- | --- |
| `with` で捕まえた例外、クラスのインスタンス | 値の印が、`T` か、`T` を継ぐか実装したクラスのものなら合う | 2 |
| 推論の表で、型が一つに決まる値 | 型の比較で決める | 3 |
| `obj` の値 | 値と型の情報の組を作り、実行時に比べる | 4 |

段 2 で、`e` がこのどちらかだと分かるのは、`with` の枝の値、クラスか例外の型を書いた名前、構築子の呼び出しのときだけである。
ほかの `e` は、段 3 か段 4 まで誤りにする。

クラスの親子の表は、入力の全てのファイルを読んでから作る。
後のファイルで継いだクラスも、前のファイルの `:?` に合う。

段 4 では、`box e`、`e :> obj`、`obj` を期待する所に渡す値を、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 4 節の `Any` と同じく、値と型の情報の組にする。
型の情報は、`int list` と `string list` を見分ける。
`null` は、`null` を持つ型のパターンのほかには合わない。
今の `box` は値をそのまま返すので、0303 の推論と辞書が入る前には、正しい組を作れない。

`:?>` で型が合わなければ、`System.InvalidCastException` を投げる。
文面は `Unable to cast object of type 'A' to type 'B'.` である。

段に届いていない照合は、0307 の誤りのままにする。

### 7. 段の分けかた

| 段 | 内容 | 待つもの |
| --- | --- | --- |
| 1 | 端の型が式の形で分かる範囲、`for`、内包、`use`、`**` | 0307 の `try … finally` と、[ADR 0308](0308-stop-when-no-pattern-matches.md) の段 1 |
| 2 | 例外の型、捕まえない例外の終わりかた、クラスと例外の `:?` と `:?>` | 0308 の段 1 |
| 3 | 推論の表で型が決まる範囲、内包の `unit` の見分け、`:?` | 0303 の段 2 |
| 4 | `obj` の値の `:?` と `:?>` | 0303 の段 3 |

段 1 と段 2 に、推論は要らない。

### 8. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) | 6 節の段 2 の、型が分からない所を今の動きのままにすること | `for … in` の反復について置き換える。段 1 から値の種類を見て選び、どれでもなければ止める。0303 の 3 節の表の演算は変えない |
| [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) | 3 節の、`for x in e do` を `List.iter` か `Array.iter` にすること | 置き換える。値の種類で選ぶ |

前の ADR の本文は変えない。
この ADR を採択するときに、ステータスの行へ関係を書く。

### 9. 文書

[仕様](../specifications.md)の F# の節に、五つの形の動き、例外の型の一覧、捕まえない例外の終わりかた、段に届いていない形を書く。

## 実装しないこと

- `seq { … }` を、要素を求められるまで計算しないものにすること。[ADR 0319](0319-delay-fsharp-sequences.md) が扱う。
- 文字列の `s.[i]` と `Length` の単位。
- `s.[1 .. 3]` などの、範囲での切り出し。0307 の誤りのままにする。
- `mutable` の欄への代入。[ADR 0316](0316-assign-through-mutable-fields.md) が扱う。
- `0` での除算と、範囲外の添字の例外。[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) が扱う。
- 整数の幅。`1u`、`1L` の範囲は、今の 64 ビットの整数で数える。
- .NET の基本クラスライブラリの、5 節の表に無い例外の型。
- 利用者の型に定義した `Pow` と、範囲の演算子。
- 呼び出しの跡と `StackTrace`、`InnerException`。

## 不変条件

- `I1`: 範囲の要素と数は、.NET 8 と同じである。端の値でも終わる。
- `I2`: 範囲の三つの式は、書いた順に一度ずつ計算する。
- `I3`: 内包の要素と副作用の順は、書いた順である。
- `I4`: `use` で束縛した値の `Dispose` は、値が返っても例外が出ても、束縛の範囲の終わりに一度だけ動く。
- `I5`: `**` は、真の値に最も近い `Double` か、調査の表の特別な値を返す。
- `I6`: 例外は、型と文面を保って `with` に届く。型の合わない枝は選ばれない。
- `I7`: 型の照合の結果と、反復する値の種類が決められない所は、真にも偽にもせず、コンパイルの誤りにするか、実行すると止まるコードにする。

| 入力 | 期待 | 不変条件 | 段 |
| --- | --- | --- | --- |
| 「範囲の決まり」の表の全ての行 | 表のとおり | `I1` | 1 |
| `for i in -2147483647 .. -1 .. -2147483648 do c <- c + 1` | `c` は `2` | `I1` | 1 |
| `for i in tick "a" 1 .. tick "b" 2 .. tick "c" 5 do …` | `a`、`b`、`c` の順に一度ずつ。要素は `1`、`3`、`5` | `I2` | 1 |
| 「`for` と内包の決まり」の表の全ての行 | 表のとおり | `I3` | 1 |
| `[while n < 3 do …]` で、`n` を増やして `yield n` する | `[1; 2; 3]` | `I3` | 1 |
| `let f xs = for x in xs do printfn "%A" x` に、リスト、配列、文字列を渡す | 要素を順に書く | `I3`, `I7` | 1 |
| 同じ関数に、`Some 1` を渡す | 位置つきの文面を書いて、値 `14` で止まる | `I7` | 1 |
| `for c in "aあ😀" do printf "%d " (int c)` | `97 12354 55357 56832` | `I3` | 1 |
| 「`use` の決まり」の表の全ての行 | 表のとおり | `I4` | 1 |
| 「`**` の決まり」の表と、右に結ぶ二つの式 | 表のとおり | `I5` | 1 |
| 「例外と型の照合の決まり」の、例外の行 | 表のとおり | `I6` | 2 |
| 捕まえない `failwith "boom"`、`E1 4` | 調査の文面の初めの行。終了コード `134` | `I6` | 2 |
| `(A () :> A)` を、`:? B as b` と `_` の枝に渡す | `_` の枝 | `I7` | 2 |
| 後のファイルで `A` を継いだクラスの値を、前のファイルの `:? A` に渡す | 合う | `I7` | 2 |
| `let inline f a b = [a .. b]` の `f 1 3`、`f 1.5 3.5` | `[1; 2; 3]`、`[1.5; 2.5; 3.5]` | `I1` | 3 |
| 段 3 の前の、型の分からない `[a .. b]` | 位置つきの誤り | `I7` | 1 |
| `box` した `1`、`"a"`、`1.5`、`true`、`null`、`'c'` を、`int`、`string`、`float`、`bool`、`null`、`_` の枝に渡す | 初めの五つは自分の枝、`'c'` は `_` | `I7` | 4 |

## 受けいれ条件

- `A1`: 段ごとに、境界の表の行が、ネイティブと wasm で .NET 8 と同じになる。
- `A2`: 今ある F# のテストが通る。誤った結果を正しいとしていたテストは、理由を書いて直す。
- `A3`: `languages/fsharp/popular-libs.tsv` のライブラリで、0307 の後に比べて、コンパイルできるファイルが減らない。

速さとコンパイルの時間は、記録するが、合否にしない。

## テスト設計

`languages/fsharp/tests/adr0317.rs` に、不変条件ごとに一つ以上のテストを置く。

- `adr0317_i1_ranges_have_the_elements_of_dotnet`
- `adr0317_i2_range_operands_are_evaluated_once_in_order`
- `adr0317_i3_comprehensions_collect_in_source_order`
- `adr0317_i4_use_disposes_once_at_the_end_of_its_scope`
- `adr0317_i5_powers_match_dotnet`
- `adr0317_i6_exceptions_keep_their_type_and_message`
- `adr0317_i7_type_tests_do_not_guess`

期待値は、.NET 8 の出力から取る。

## トレードオフ

### 全てを 0303 の後にする案

型の選びかたが一つで済む。
しかし、`use` と例外の型と `**` は推論に関わらず、範囲の多くは端がリテラルである。
待つ間、これらは全て誤りのままになるので、分ける。

### 端の型が分からない範囲を、整数とみなす案

整数の範囲が最も多いので、多くのプログラムが早く動く。
小数の端を渡すと、誤った要素を黙って作る。
黙って誤った動きをしないという方針に反するので、採らない。

### 例外を文字列のままにする案

`with _` と `Failure m` の一部は動く。
`:? E as e` は、どの例外も同じ文字列なので、見分けられない。

### `**` を C の `pow` に任せる案

.NET は C のライブラリの `pow` を使うので、末尾の桁まで同じになりやすい。
wasm には C のライブラリが無く、ターゲットごとに値が変わる。
0181 と同じ計算なら、どこでも同じ値になる。
代わりに、.NET と最後の桁が違う組が残る。

## 参考文献

- [ADR 0181: GHC の小数の関数](0181-match-ghc-floating-point-functions.md)
- [ADR 0286: 値の種類の見分け](0286-compare-ocaml-values-by-structure.md)
- [ADR 0303: F# の型の推論](0303-infer-types-in-the-fsharp-frontend.md)
- [ADR 0305: Scala 3 の型の推論](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0307: 下ろしかたの無い形を誤りにする](0307-reject-unsupported-expressions-and-patterns.md)
- [ADR 0308: 合わない照合](0308-stop-when-no-pattern-matches.md)
- [ADR 0319: `seq` の遅延](0319-delay-fsharp-sequences.md)

[^range]: fsharp/fslang-spec `79b7053` の `spec/expressions.md:1441-1475`。
[^for]: 同じ版の `spec/expressions.md:2265-2300`。
[^use]: 同じ版の `spec/expressions.md:2644-2680`。
[^core]: dotnet/fsharp `775aac5`。小数の範囲の `0.1` の二つの行が、この計算と合うことを .NET 8 で確かめた。
