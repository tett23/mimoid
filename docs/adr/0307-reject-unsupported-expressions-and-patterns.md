# ADR 0307: 下ろしかたの無い式、演算子、パターンを、コンパイルの誤りにする

Status: superseded-pending {"depends":["docs/adr/0277-assign-ocaml-mutable-fields.md"],"changes":[{"part":"`for x in e do` を `List.iter` か `Array.iter` にすること（3 節）","by":["docs/adr/0317-lower-fsharp-ranges-use-and-type-tests.md"],"kind":"replace"},{"part":"実装しないことの、Idris 2 の `[| … |]` と引用を下ろすこと","by":["docs/adr/0323-lower-remaining-idris-forms.md"],"kind":"supplement"},{"part":"Koka の下ろせない式とパターンのうち、`with e`、`ctx`、リストのパターンなど、残った形を下ろすこと","by":["docs/adr/0327-read-remaining-koka-expression-forms.md"],"kind":"supplement"},{"part":"Koka の下ろせない形のうち、ハンドラーの値と節を下ろすこと","by":["docs/adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md"],"kind":"supplement"}]}

## 文脈

OCaml、Koka、F#、Scala 3、Idris 2 のフロントエンドは、下ろしかたの無い式を `()` に、パターンをどの値にも合うものに、演算子を別の演算に変える。
コンパイルは成功し、プログラムは誤った結果のまま続く。

[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) は、宣言について同じ読み飛ばしを誤りにした。
式の中の読み飛ばしは、その対象から外していた。

OCaml については、[ADR 0277](0277-assign-ocaml-mutable-fields.md) が、利用者のソースの下ろせない式とパターンを誤りにすると決めた。
ほかの四つの言語と、OCaml の埋め込んだ標準ライブラリには、その決まりが無い。

メンテナーは、2026-12-24 に「黙って変なことをしないほうが重要」と決めた。
この ADR は、残る四つの言語で、式、演算子、パターンの残りの形を全て誤りにする。
OCaml の標準ライブラリでは、下ろせない形を実行したときに止める。
今コンパイルできるライブラリに現れ、小さく直せる形は、同じ ADR で正しく下ろす。

## 調査した事項

コードは mimoid の `1782f9b0` で読んだ。
動かした `mimoid-<言語>` は、2026-12-24 00:59 に入れた、それより古い版である。
ネイティブだけを動かした。
正しい結果は、OCaml 5.5.2、Koka 3.2.9、.NET SDK 8.0.428（`dotnet fsi`）、Scala 3.5.0、Idris 2 0.8.0 の出力である。

### 今の結果

| 言語 | プログラム | 正しい結果 | mimoid |
| --- | --- | --- | --- |
| 五つの言語 | `1.5` ではない小数を、`1.5` か `2.5` の枝と `_` の枝に渡す | `_` の枝 | 小数の枝 |
| OCaml | `String.uppercase_ascii "abc"`（標準ライブラリの中の `'a' .. 'z'`） | `ABC` | `Abc` |
| F# | `6 &&& 3`、`6 \|\|\| 1`、`1 <<< 4` | `2`、`7`、`16` | 全て `0` |
| F# | `try … finally`、`use d = …` | 後始末を実行する | 実行しない |
| F# | `for i in [1; 2; 3] do s <- s + i`。`List` の関数をほかで使わないプログラム | `s` が `6` | `0` |
| F# | `for i in 1 .. 3 do s <- s + i` | `s` が `6` | `0`。`List` の関数をほかで使うと、`139` で落ちる |
| F# | `List.length [1 .. 3]` | `3` | `1` |
| F# | `function 1 -> "a" \| _ -> "b"` に `1` を渡す | `a` | 空の文字列 |
| F# | `[\|1;2\|]` を `[\|a\|]` の枝に、`{ A = 1; B = 2 }` を `{ A = 9 }` の枝に渡す | 次の枝 | 合う |
| Scala 3 | `x %= 4`、`y \|= 1` | 代入する | 何もしない |
| Scala 3 | `5 max 7`、`a plus b`（`plus` は利用者のメソッド） | `7`、和 | `5`、番地 |
| Scala 3 | `try … finally` | 後始末を実行する | 実行しない |
| Scala 3 | `1` を `case s: String` の枝に渡す | 次の枝 | 合う |
| Scala 3 | `for i <- 1 to 3 do s += i` | `s` が `6` | `0` |
| Idris 2 | ``7 `div` 2`` | `3` | `7` |
| Idris 2 | `length [<1, 2]`、`[\| (+) (Just 1) (Just 2) \|]` | `2`、`Just 3` | `0`、`0` |
| Idris 2 | `sum [1, 2, 3]`、`reverse [1, 2] == [2, 1]` | `6`、`True` | `1`、`0` |
| Idris 2 | ``(0 - 7) `mod` 2`` | `1` | `-1` |
| Idris 2 | `id add 1 2`（`add` は利用者の足し算）、`map (const 1) [5, 6]` | `3`、`[1, 1]` | 番地、`139` で落ちる |

OCaml の、利用者のソースの同じ誤りは、[ADR 0277](0277-assign-ocaml-mutable-fields.md) の調査の表にある。

### 原因

どれも、構文木の形を順に調べ、残りを既定の値にする所から出る。

| 既定の動き | 例（`languages/` の下） |
| --- | --- |
| 式を `()` か `0` にする | `scala3/src/lower.rs:5082`（`for` はここに来る）、`ocaml/src/lower.rs:3053`（欄への代入）、`fsharp/src/lower.rs:3317`、`koka/src/lower.rs:2782`、`idris2/src/lower.rs:3168` |
| パターンを、どの値にも合うものにする | `scala3/src/lower.rs:7409`、`ocaml/src/lower.rs:5355`、`fsharp/src/lower.rs:5067`、`koka/src/lower.rs:3027`、`idris2/src/lower.rs:3471` |
| 演算子を別の演算にする | `fsharp/src/lower.rs:2877`（`Eq`）、`:3010`（`Add`）、`:3045`（`Mul`）、`ocaml/src/lower.rs:3167`（`Eq`）、`scala3/src/lower.rs:3172`、`:3180` |
| 演算子の左の値を返す | `scala3/src/lower.rs:7651`、`idris2/src/lower.rs:1730` |
| 知っている名前だが、下ろしかたが無い | `idris2/src/lower.rs:3100-3147` は、値として使った `sum` や `reverse` を `()` にする。`:2184-2197` は、`sum`、`reverse`、`compare`、`either` の呼び出しを、引数の一つにする。引数の数が多くても少なくても、同じにする |
| 構文の一部を読まない | `scala3/src/lower.rs` の `lower_expr1`（`finally`）、`lower_infix_pattern`（`::` のほかの演算子も `::` とみなす）、`lower_pattern1`（型）、`fsharp/src/lower.rs` の `use` と `[a .. b]` |

表の `ocaml/src/lower.rs` の三か所は、利用者のソースについては 0277 が直す。
下ろした式が使う標準の関数が、読み込まれていないこともある。
F# の `for x in e do` は `List.iter` か `Array.iter` を呼ぶが、プログラムがほかで `List` や `Array` を使わなければ見つからず、`()` になる（`fsharp/src/lower.rs:3219-3223`）。

空の塊や `()` そのもののように、`()` が正しい所もある。

### 人気ライブラリへの影響

main の `1782f9b0` の、既定の動きに落ちる 113 か所に印を付け、届いたら知らせるようにして数えた。
`popular-libs.tsv` のライブラリのうち、手元にあるものから、決まった乱数の種でファイルを選び、言語ごとに 4 分ほど `--emit mcor` を試した。
手元の版は、`popular-libs.tsv` が固定した版と同じとは限らない。

| 言語 | 試した数 | 今コンパイルできる数 | そのうち、既定の動きに届いた数 |
| --- | --- | --- | --- |
| Idris 2 | 134 | 37 | 24 |
| Koka（`lib/std`） | 81 | 71 | 18 |
| Scala 3 | 62 | 13 | 0 |
| F# | 114 | 11 | 1 |

届いた所で多いのは、次のものである。
一つのファイルが、いくつもの所に届くことがある。

| 言語 | 所 |
| --- | --- |
| Idris 2 | `(*>)` や `(==)` のような括弧の中の演算子 22、`$>` のような中置の記号 16 |
| Koka | `return` の節を持つ `handle` の式 14、`ctx` の式 13、`[]` のパターン 11、`val x = p() in …` の式 11 |
| F# | メンバーの制約を使う呼び出し 1 |

印は `()` に変わる所の全てに付けたので、`()` や `_` のように、正しいと分かるものは除いた。
ほかに正しいものが混じっているかは、一件ずつは確かめていない。
読み込んだ標準ライブラリの中で届いた分も、読み込んだ側のファイルに数えている。
OCaml のライブラリは手元に無く、数えていない。

元のファイル全体では、次の形が多い。
多くのファイルは別の理由で今もコンパイルできないので、この数がそのまま減るわけではない。

| 言語 | 全ファイル | 形を持つファイル |
| --- | --- | --- |
| Scala 3 | 2617 | `for` 381、文字の名前の中置 330、型のパターン 288、`finally` 18 |
| F# | 1655 | `{ … with … }` 307、`finally` と `use` 172、欄への代入 169、`function` 127、`:?` 123、ビットの演算 118 |

OCaml の埋め込んだ標準ライブラリでは、60 ファイルのうち 21 に、0277 の後も下ろせない形が残る（[ADR 0277](0277-assign-ocaml-mutable-fields.md) の調査）。
名前だけのラベル引数が 88、範囲のパターンが 49、`exception` のパターンが 16、`lazy` が 4、多相ヴァリアントが 2 である。
このうち `exception` のパターンは、[ADR 0278](0278-match-exceptions-in-ocaml.md) が下ろす。

## 実装すること

### 1. 残りの形を誤りにする

Koka、F#、Scala 3、Idris 2 のフロントエンドで、式、文、演算子、パターンを調べる関数は、扱う形を列挙し、残りを誤りにする。
`()` が正しい形は、残りに含めず、一つの枝として書く。
扱わない形を列挙しないので、文法に形を足したときも、下ろしかたを書くまでは誤りになる。

構文の一部だけを読む所も、読まない部分があれば誤りにする。
下ろした式が使う標準の関数が見つからないときも、`()` にせず、誤りにする。
意味を変えない部分（`:` の後の型の注釈など）は、読まないと決めたことをコードに書く。

文面は、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と同じ形にする。

```text
<ファイル>:<行>:<列>: unsupported expression `<規則の名前>`
<ファイル>:<行>:<列>: unsupported pattern `<規則の名前>`
<ファイル>:<行>:<列>: unsupported operator `<演算子>`
```

OCaml の利用者のソースは、[ADR 0277](0277-assign-ocaml-mutable-fields.md) の 6 節のままにし、その文面も変えない。

Scala 3 の知らないメンバーと、中置の演算子の名前が解決できないときは、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節と [ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) の 3 節に従い、実行すると止まるコードにする。
二つの ADR が入るまでは、この節の誤りにする。

文面を作る関数は、`languages/common/src/peghs.rs` の `unsupported_declaration` の隣に置き、四つの言語で使う。
[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節も、同じ文面を決めている。
先に実装するほうが関数を作る。

### 2. 埋め込んだ標準ライブラリでは、実行したときに止める

標準ライブラリのソースにある、下ろしかたの無い形は、コンパイルの誤りにしない。
利用者には直せず、使わない関数の中の形で、全てのプログラムが作れなくなるからである。

代わりに、その式を、1 節の文面を書いて止まる式にする。
[ADR 0259](0259-stop-on-unsupported-externals.md) の `unsupported`（失敗の値 `14`）を使う。
パターンは、その枝を調べる所で止まる。
前の枝に合えば止まらない。

OCaml では、0277 の 7 節の、残る形の数の表も続ける。
`String.uppercase_ascii` などの文字の範囲のパターンは、4 節の順で先に下ろすので、止まらない。

この扱いは、埋め込んだソースだけに当てはめる。
利用者のファイルと、利用者が渡したライブラリのファイルは、1 節に従う。

Idris 2 には、埋め込んだ標準ライブラリが無い。
今は、モジュールの名前が `Data` や `Control` などで始まれば、標準ライブラリとみなして誤りを見逃す（`idris2/src/lower.rs:48-68`）。
人気ライブラリの `Data.Functor.Const` のようなモジュールも、これに当たる。
先に小さな標本で試して通った 9 ファイルは、全てこれに当たる。

式とパターンの形は、これらのモジュールでも 1 節に従わせる。
解決できない名前は、名前を書いて止まる式にする。
mimoid が標準ライブラリの名前を全て知っているわけではなく、綴りの誤りか、実装の不足かを区別できないからである。
これで、今通っているファイルを、名前だけを理由に失敗させずに済む。

標準ライブラリの名前と `prim__` で始まる名前を `()` や引数の一つにする所（`idris2/src/lower.rs:2184-2229`、`:3100-3147`、`lower/classes.rs:656`）は、利用者のソースから使ったときも、名前を書いて止まる式にする。
`id`、`const`、`believe_me` のように、引数を返すのが正しい名前は残す。
ただし、引数の数がちょうどのときだけにする。
多ければ、残りの引数を、返した値に渡す。
足りなければ、残りの引数を受け取る関数の値にする。
名前は正しく、足りないのは mimoid の実装だけなので、[ADR 0259](0259-stop-on-unsupported-externals.md) の「実装の無い宣言」と同じである。
名前を関数の値として渡すだけなら止まらず、呼んだときに止まる。

### 3. 同じ ADR で正しく下ろす形

| 言語 | 形 | 下ろしかた |
| --- | --- | --- |
| 五つの言語 | 小数の定数のパターン | `FEq` で比べる。負の数も同じ。共通の `Pat` に小数の種類を足す。OCaml では、0277 の誤りの表からこの形を外す |
| F# | `&&&`、`\|\|\|`、`^^^`、`<<<`、`>>>` | 今ある 64 ビットの整数のビットの演算。幅は [ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) に任せるので、それまで `1 <<< 33` は、.NET の `2` と違う値になる |
| F# | `function` | 引数一つの関数と、`match` と同じ枝 |
| F# | リストと配列の `for x in e do` | 今と同じ `List.iter` か `Array.iter`。書いてあれば、そのモジュールを必ず読み込む |
| F#、Scala 3 | `try … finally` | 本体が普通に終わっても、例外で終わっても、後始末を 1 回実行し、例外は投げなおす。後始末が例外を投げれば、その例外が外へ出る |
| Idris 2 | 中置の名前と記号 | 関数の呼び出しとして名前を解決する。無ければ、名前と同じ扱い（誤りか、2 節の止まる式） |
| Idris 2 | `div`、`mod` | 余りが負にならない除算と、その余り。割る数が `0` なら、`Throw` で包んだ `__division_by_zero` で、結果を使わなくても止まる |
| Idris 2 | `[<a, b]` の式とパターン | `Lin :< a :< b` と同じ |

Idris 2 の `div` と `mod` の決まりは、Chez Scheme のバックエンドの `blodwen-euclidDiv` と `blodwen-euclidMod` と同じである。

`finally` の後始末は、例外でないとき、つまり値 `14` などの捕まえられない失敗で止まるときには動かない。
失敗は、その場でプログラムを終えるからである。

### 4. ほかの ADR が下ろす形

次の形は、担当の ADR が入るまで、1 節と 2 節に従って止まる。

| 形 | 担当 |
| --- | --- |
| Koka と Scala 3 の早い `return` | [ADR 0310](0310-lower-early-returns-as-exits.md) |
| OCaml の、名前だけのラベル引数 | [ADR 0314](0314-match-ocaml-arguments-by-label.md) |
| F# の `{ r with … }`、Scala 3 の `for`、`%=` などの代入の付いた演算子、中置の `a m b` | [ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md) |
| `lazy` と、Scala 3 の名前渡しの引数 | [ADR 0298](0298-delay-lazy-values-in-the-strict-frontends.md) |
| F# の範囲、リストと配列の中の `for`、`use`、`:?`、`**` | [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) |
| F# の小数の `%` | [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) |
| Scala 3 の、型の付いたパターン。`catch` の `case e: Throwable` は、全ての例外に合うので今のまま下ろす | [ADR 0305](0305-infer-types-in-the-scala-frontend.md) |

F# の代入のうち、`mutable` の欄と、`set` を持つメンバーは、[ADR 0316](0316-assign-through-mutable-fields.md) が扱う。
[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) と 0316 は、起案の前である。

OCaml の `String.uppercase_ascii` と `lowercase_ascii` は、文字の範囲のパターンを使う。
文字の範囲のパターンの下ろしを先に入れ、その後に、この ADR の 2 節を OCaml に入れる。
この順にすれば、二つの関数は止まらず、正しい結果になる。

### 5. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) | 「式の中の読み飛ばしは変えない」という、実装しないことの項目 | 置き換える。宣言の扱いは変えない |
| [ADR 0277](0277-assign-ocaml-mutable-fields.md) | 7 節の、標準ライブラリの下ろせない形をそのまま残すこと | 置き換える。実行すると止まるようにする。数の表は残す |
| [ADR 0277](0277-assign-ocaml-mutable-fields.md) | 6 節の、小数のパターンを誤りにすること | 置き換える。下ろせるようにする |
| [ADR 0259](0259-stop-on-unsupported-externals.md) | 実装の無い宣言を呼んだときに止まること | 変えない。同じ止まりかたを、標準ライブラリの式とパターンにも使う |
| [ADR 0272](0272-reject-duplicate-haskell-definitions.md) | Haskell の二重の定義を誤りにすること | 重ならない。Haskell の下ろしは、この ADR の対象ではない |

前の ADR の本文は変えない。
この ADR を採択するときに、ステータスの行へ関係を書く。

### 6. 文書

[仕様](../specifications.md)のフロントエンドの節に、1 節と 2 節の動きと、今は下ろせない主な形を書く。

## 実装しないこと

- 型の印が無い値を整数とみなすこと。型の推論の ADR が直す。
- 範囲外の添字、整数の幅、0 での除算（Idris 2 の `div` と `mod` を除く）、変換。仕様が決めた範囲外の添字の値（`docs/specifications.md:33`）の扱いも、[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) に任せる。
- どの枝にも合わない照合。[ADR 0308](0308-stop-when-no-pattern-matches.md) が扱う。
- 書式の指定と、文字列の逃がし。[ADR 0313](0313-read-every-string-escape-and-format.md) に任せる。
- 4 節の形を、正しく下ろすこと。
- OCaml の引数を、ラベルで合わせること。書いた順に渡すと黙って誤った値になる `f ~b:1 ~a:2` は、[ADR 0314](0314-match-ocaml-arguments-by-label.md) が直す。
- 多相ヴァリアント、オブジェクト、`let*`、Idris 2 の `[| … |]`、引用などを正しく下ろすこと。
- 誤りを警告にして続ける選択肢と、OCaml のほかの言語で、複数の誤りをまとめて出すこと。

## 不変条件

- `I1`: 利用者のソースに下ろしかたの無い形があれば、コンパイルは失敗し、少なくとも最初の一つの位置と種類を示す。1 節で実行時に止めると決めた Scala 3 の名前と、2 節の Idris 2 の名前は除く。
- `I2`: 標準ライブラリに下ろしかたの無い形があっても、そこを実行しないプログラムの出力は変わらない。
- `I3`: 標準ライブラリの、下ろしかたの無い形や名前を実行すると、文面を書いて、失敗の値 `14` で止まる。`try` では捕まえられない。
- `I4`: 3 節の形と、2 節の引数を返す名前は、元の処理系と同じ結果になる。
- `I5`: `()`、空の塊、`_` のパターンは、今と同じ結果になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| Idris 2 の `[\| (+) (Just 1) (Just 2) \|]` | 位置つきの誤り | `I1` |
| F# の `use d = …`、`for i in 1 .. 3 do …`、`[1 .. 3]` | 位置つきの誤り。下ろせるようになれば、その結果 | `I1` |
| F# の `:? T` のパターン | 位置つきの誤り。下ろせるようになれば、その結果 | `I1` |
| 使わない利用者の関数の中の、下ろせない式 | 位置つきの誤り | `I1` |
| `String.length` だけを使い、`uppercase_ascii` を使わない OCaml のプログラム | 今と同じ | `I2` |
| OCaml の `String.uppercase_ascii "abc"` | `ABC`。4 節の順で、範囲のパターンが先に入る | `I2` |
| OCaml の標準ライブラリの、下ろせない形を持つ関数を呼ぶ | 文面を書いて、値 `14` で止まる | `I3` |
| `9.5` を、`1.5` の枝と `_` の枝に渡す（五つの言語） | `_` の枝 | `I4` |
| `try … finally` の本体が、普通に終わるときと、例外で終わるとき | 後始末が 1 回動く。例外は外側へ伝わる | `I4` |
| Idris 2 の ``(-7) `div` 2``、`` 7 `div` (-2) ``、``(-7) `mod` 2``、`` 7 `mod` (-2) `` | `-4`、`-3`、`1`、`1` | `I4` |
| F# の `for i in [1; 2; 3] do s <- s + i`。`List` をほかで使わない | `s` が `6` | `I4` |
| Idris 2 の `id add 1 2`、`map (const 1) [5, 6]` | `3`、`[1, 1]` | `I4` |
| Idris 2 の `sum [1, 2, 3]` | 名前を書いて、値 `14` で止まる。下ろせるようになれば `6` | `I3` |
| 空の関数の本体、空の括弧 | `()` | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが、ネイティブと wasm で通る。
- `A2`: 五つの言語の、今あるテストが通る。誤った結果を正しいとしていたテストは、理由を書いて直す。
- `A3`: 五つの `lower.rs` で、式とパターンの残りの枝と、構文の一部を読まない所が、`()`、`0`、`Pat::Wild`、別の演算のどれかになる所が無い。正しい所には、理由を書く。
- `A4`: 人気ライブラリの検査で、この ADR の前後にコンパイルできた数と、新しく失敗したファイルの文面を記録する。数が減ることは、不合格にしない。

`A4` の失敗したファイルで多い形は、次に下ろす候補にする。

## テスト設計

- `languages/<言語>/tests/adr0307.rs` に、境界の表の行ごとに一つのテストを書く。誤りの文面は、行と列を含む全体を比べる。
- 標準ライブラリの扱いは、実在の関数を使うと、後で下ろせるようになったときに意味を失う。埋め込みのソースとして短いモジュールを渡す、単体のテストにする。
- `A3` は、残りの枝を文字列で探す検査を `scripts/ci/` に足す。正しい所は、行の終わりの印で除く。

## トレードオフ

利用者のソースでも、コンパイルを通し、実行したときに止める案がある。
コンパイルできるライブラリの数は減らない。
しかし、数だけが保たれ、どの形が足りないかは、その行を実行するまで分からない。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の宣言の扱いとも食い違うので、採らない。

代わりに、一部だけを使うライブラリのファイルも、下ろせない形が一つあれば全体が失敗する。
今コンパイルできている、影響するファイルは、その形を実行すれば誤った結果になる。

標準ライブラリもコンパイルの誤りにする案は、埋め込んだソースの一か所で、関係のないプログラムまで作れなくする。
[ADR 0259](0259-stop-on-unsupported-externals.md) が、同じ理由で採らなかった。

全ての形を正しく下ろしてから誤りにする案は、それまで黙った誤りが続く。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0259](0259-stop-on-unsupported-externals.md)
- [ADR 0277](0277-assign-ocaml-mutable-fields.md)
- [ADR 0278](0278-match-exceptions-in-ocaml.md)
- [ADR 0298](0298-delay-lazy-values-in-the-strict-frontends.md)
- [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md)
- [ADR 0305](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0308](0308-stop-when-no-pattern-matches.md)
- [ADR 0310](0310-lower-early-returns-as-exits.md)
- [ADR 0314](0314-match-ocaml-arguments-by-label.md)
- [ADR 0313](0313-read-every-string-escape-and-format.md)
- [ADR 0315](0315-run-scala-for-loops-and-keep-record-updates.md)
- [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md)
- [Idris 2 の `support/chez/support.ss`](https://github.com/idris-lang/Idris2/blob/cecc1d5d9dfda1c976385da7a61c38da631f7b18/support/chez/support.ss)
