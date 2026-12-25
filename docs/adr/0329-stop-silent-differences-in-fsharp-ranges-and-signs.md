# ADR 0329: F# の範囲の外の引数と、行の始めの符号を、.NET と同じに扱う

Status: accepted-pending {"depends":["docs/adr/0312-follow-each-languages-numbers-and-bounds.md","docs/adr/0317-lower-fsharp-ranges-use-and-type-tests.md"]}

## 文脈

F# の `Array.sub [| 1; 2; 3 |] 1 5` は、配列の外を読むので、.NET では例外になる。
`mimoid-fsharp` は例外にせず、足りない要素を `0` で埋めた `[|2; 3; 0; 0; 0|]` を返す。
`Array.blit` と `Array.fill` も、配列の外への書き込みを黙って捨てる。

[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) は、範囲外の添字を例外にすると決めた。
しかし、その決まりは「配列、文字列、リストの添字を言う」とあり、位置と個数を受け取るほかの関数を含まない。
[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) は、ライブラリが今も例外を投げている所を、.NET と同じ型と文面に直すと決めた。
この決まりも、例外を投げずに続く所を含まない。
この ADR は、残りの配列とリストの関数も、違う値で続けずに失敗させる。

黙って違う値になる所は、構文にもある。
リストの要素を行ごとに書き、二行めを `-0.5` で始めると、.NET は二つの要素と読み、`mimoid-fsharp` は引き算と読む。
値が黙って変わる点は同じなので、この ADR で一緒に直す。

## 調査した事項

調査は 2026-12-25 に行った。
正しい結果は、.NET SDK 8.0.428 で `net8.0` 向けにビルドした実行形式を、aarch64 の macOS で動かした出力である。
今の結果は、[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) の F# の分を載せた `00503af4` の `mimoid-fsharp` が作った、ネイティブの実行形式の出力である。

### 今の動き

範囲の外の引数や空の集まりを渡す式を、`Array`、`List`、`String`、`Map`、`Set`、`Option` の関数から 57 個選んで比べた。

| 結果 | 数 |
| --- | --- |
| .NET と同じ | 8 |
| .NET は例外を投げ、mimoid は値を返して続く | 22 |
| どちらも例外を投げるが、文面が違う | 25 |
| .NET は値を返し、mimoid は違う値を返すか、例外を投げる | 2 |

文面だけが違う 25 個は、空のリストの `List.head` などで、[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) の 5 節が直す。
値を返して続く 22 個と、値を返すはずの 2 個から、関数ごとに例を挙げる。

| 式 | .NET | mimoid |
| --- | --- | --- |
| `Array.sub [\| 1; 2; 3 \|] -1 2` | 例外 | `[\|0; 1\|]` |
| `Array.take 5 [\| 1; 2 \|]` | 例外 | `[\|1; 2; 0; 0; 0\|]` |
| `Array.skip -1 [\| 1; 2 \|]` | `[\|1; 2\|]` | `[\|0; 1; 2\|]` |
| `Array.truncate -1 [\| 1; 2 \|]` | `[\|\|]` | 例外 |
| `Array.map2 (+) [\| 1; 2 \|] [\| 1 \|]` | 例外 | `[\|2; 2\|]` |
| `Array.zip [\| 1; 2 \|] [\| 1 \|]` | 例外 | `[\|(1, 1); (2, 0)\|]` |
| `a` が `[\| 1; 2; 3 \|]` のときの `Array.fill a -1 2 9` | 例外 | `a` は `[\|9; 2; 3\|]` |
| 同じ `a` への `Array.blit [\| 7; 8 \|] 0 a 0 5` | 例外 | `a` は `[\|7; 8; 0\|]` |
| `List.take -1 [ 1; 2 ]` | 例外 | `[]` |
| `List.init -1 id`、`List.replicate -1 0` | 例外 | `[]` |
| `List.chunkBySize 0 [ 1; 2 ]` | 例外 | `[[1; 2]]` |
| `List.windowed 0 [ 1; 2 ]` | 例外 | `[[]; []]` |
| `String.replicate -1 "a"`、`String.init -1 string` | 例外 | `""` |

57 個とは別に、範囲の中の `Array.blit` でも、違う結果を一つ見つけた。
`a` が `[| 1; 2; 3 |]` のとき、`Array.blit a 0 a 1 2` の後の `a` は、.NET では `[|1; 1; 2|]`、mimoid では `[|1; 1; 1|]` になる。
mimoid は前から順に写すので、同じ配列の重なる範囲では、写した後の値をもう一度読む。

### 原因

埋め込みのライブラリ `languages/fsharp/lib/FSharpCore.fs` が、引数を調べずに配列を読み書きする。
配列の外の読み出しは `0` になり、書き込みは何もしない（[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)）。

| 関数 | 行 | 今の作り |
| --- | --- | --- |
| `Array.map2` | 1135 | 初めの配列の長さだけ、両方を読む |
| `Array.sub` | 1218 | 個数が負のときだけ例外にする |
| `Array.blit` | 1219 | 調べない |
| `Array.fill` | 1225 | 調べない |
| `Array.take`、`Array.skip` | 1243、1244 | `sub` を呼ぶ |

### 失敗する前に起きること

`Array.fill` は、位置が負かどうかと個数が負かどうかだけを先に調べ、書きながら配列の終わりを越えた所で失敗する。
`a` が `[| 1; 2; 3 |]` のとき、`Array.fill a 1 5 9` の例外を捕まえると、`a` は `[|1; 9; 9|]` になっている。
個数が 0 なら、位置が配列の外の `Array.fill a 7 0 9` も成功する。

`List.map2` は、長さの違いに気付く前に、渡した関数を呼ぶ。
渡した関数で文字を書くと、例外の前に、その文字が出る。

### 行の始めの符号

項目の並びでは、行の始めの `+` と `-` の読みかたが、位置と、後の空白の有無で決まる。
`x` は `10`、`y` は `3` である。
`⏎` は改行で、その後の空白は、二行めの始まる桁を表す。

| 書きかた | .NET | mimoid |
| --- | --- | --- |
| `[ 1.5⏎  -0.5 ]` | `[1.5; -0.5]` | `[1.0]` |
| `[ x⏎  -y ]` | `[10; -3]` | `[7]` |
| `[ x⏎  +y ]` | `[10; 3]` | `[13]` |
| `[ x⏎  -y; 5 ]` | `[10; -3; 5]` | `[7; 5]` |
| `[ 1⏎  -2 + 3 ]` | `[1; 1]` | `[2]` |
| `(x⏎ -y)` | `-3`（`x` を捨てる警告が出る） | `7` |
| `[ x⏎  - y ]` | `[7]` | `[7]` |
| `(x⏎ - y)` | `7` | `7` |
| `[ x⏎    - y ]`（`x` より右） | `[7]` | `[7]` |

.NET の字句の段は、前に空白があり、後ろに空白の無い `+` と `-` を、前置の演算子か、数の一部にする（`LexFilter.fs:2715-2765`）[^lex]。
前置の演算子は、並びの桁から始まると、新しい項目になる。
`mimoid-fsharp` の文法は、`AddExpr`（`grammar/FSharp.hpeg:311`）で、桁も空白も見分けずに、中置の演算子として読む。

## 実装すること

### 1. 引数を調べる関数

次の関数は、表の順に引数を調べ、初めに合った行の例外を投げる。
`len` は配列の長さ、`n` は渡した個数である。
文面の `⏎` は改行を表し、`<…>` は値で置き換える。

| 関数 | 条件 | 文面 |
| --- | --- | --- |
| `Array.sub a s n` | `s < 0` | `The input must be non-negative.⏎startIndex = <s> (Parameter 'startIndex')` |
| | `n < 0` | `The input must be non-negative.⏎count = <n> (Parameter 'count')` |
| | `n > len - s` | `The index is outside the legal range.⏎count = <n>, array.Length = <len> (Parameter 'count')` |
| `Array.take n a` | `n < 0` | `Array.sub` の `n < 0` と同じ |
| | `n > len` | `The input sequence has an insufficient number of elements.` |
| `Array.skip n a` | `n > len` | `The index is outside the legal range.⏎count = <n>, array.Length = <len> (Parameter 'count')` |
| `Array.fill a s n v` | `s < 0` | `The input must be non-negative.⏎targetIndex = <s> (Parameter 'targetIndex')` |
| | `n < 0` | `Array.sub` の `n < 0` と同じ |
| | 書く位置が配列の外 | `Index was outside the bounds of the array.` |
| `Array.map2`、`Array.zip` | 長さが違う | `The arrays have different lengths.⏎array1.Length = <len1>, array2.Length = <len2> (Parameter 'array1')` |
| `List.take n xs` | `n < 0` | `Array.sub` の `n < 0` と同じ |
| | `k` 個足りない | `The input sequence has an insufficient number of elements.⏎The list was <k> elements shorter than the index` |
| `List.skip n xs` | `k` 個足りない | `The index is outside the legal range.⏎count = <n>, distance past the list = <k> (Parameter 'count')` |
| `List.map2`、`List.zip` | 初めのリストが `k` 個短い | `The lists had different lengths.⏎list1 is <k> elements shorter than list2 (Parameter 'list1')` |
| | 後のリストが `k` 個短い | `The lists had different lengths.⏎list2 is <k> elements shorter than list1 (Parameter 'list2')` |
| `List.init`、`String.init`、`String.replicate` | `n < 0` | `Array.sub` の `n < 0` と同じ |
| `List.replicate` | `n < 0` | `The input must be non-negative. (Parameter 'count')` |
| `List.chunkBySize n` | `n <= 0` | `The input must be positive.⏎chunkSize = <n> (Parameter 'chunkSize')` |
| `List.windowed n` | `n <= 0` | `The input must be positive.⏎windowSize = <n> (Parameter 'windowSize')` |

`k` が `1` のときは、`elements` を `element` と書く。

負の個数の `Array.skip` と `List.skip` は、個数を `0` とみなす。
負の個数の `Array.truncate` は、空の配列を返す。
`List.map2` は、短いほうのリストが終わるまで関数を呼び、その後に例外を投げる。

`Array.sub` の三つ目の条件は、位置と個数を足さず、引き算で調べる。
.NET の `Array.sub` は足し算が 32 ビットを越えると条件をすり抜け、`Array.sub [| 1; 2; 3 |] 1 2147483647` で別の例外 `Array dimensions exceeded supported range.` を投げる。
mimoid は、このときも表の三つ目の文面の例外にする。

### 2. `Array.blit`

`Array.blit src si dst di n` は、次の順に調べる。
どの条件も、一つ目の要素を書く前に調べる。

| 条件 | 文面 |
| --- | --- |
| `n < 0` | `length ('<n>') must be a non-negative value. (Parameter 'length')⏎Actual value was <n>.` |
| `si < 0` | `sourceIndex ('<si>') must be greater than or equal to '0'. (Parameter 'sourceIndex')⏎Actual value was <si>.` |
| `di < 0` | `destinationIndex ('<di>') must be greater than or equal to '0'. (Parameter 'destinationIndex')⏎Actual value was <di>.` |
| `n > src の長さ - si` | `Source array was not long enough. Check the source index, length, and the array's lower bounds. (Parameter 'sourceArray')` |
| `n > dst の長さ - di` | `Destination array was not long enough. Check the destination index, length, and the array's lower bounds. (Parameter 'destinationArray')` |

`si < di` のときは後ろから、ほかのときは前から写す。
同じ配列の重なる範囲も、写す前の値で写る。

### 3. 行の始めの符号

文法の `AddExpr` は、次の三つを全て満たす `+` と `-` を、中置の演算子として読まない。

- 並びの項目が始まる桁にある。
- 演算子が、`+` か `-` の一文字だけである。
- すぐ後ろに、空白も改行も無い。

このとき、前の項目はそこで終わり、`-` からは、前置の `-` の付いた新しい項目になる。
括弧の中と、関数などの本体の並びも、同じに読む。

### 4. 置く場所と例外の型

検査は、`Array`、`List`、`String` などのモジュールの、利用者が呼ぶ関数に置く。
ライブラリの中から呼ぶ `__CoreList` の関数には置かない。
`Seq` の関数も今は `__CoreList` を使うので、そこを変えると、`Seq` の例外の文面が `List` のものになるからである。

例外の値は、[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) の段 2 が入るまで、今と同じく文面の文字列である。
段 2 の後は、次の型の例外にする。

| 例外 | 投げる所 |
| --- | --- |
| `System.ArgumentException` | 1 節の、次の二行に無い所。`Array.blit` の、配列の長さが足りない所 |
| `System.ArgumentOutOfRangeException` | `Array.sub`、`Array.skip`、`List.skip` の、集まりの終わりを越える所。`Array.blit` の負の引数 |
| `System.InvalidOperationException` | `Array.take` と `List.take` の、要素が足りない所 |
| `System.IndexOutOfRangeException` | `Array.fill` の、配列の外に書く所 |

`Array.skip`、`List.take`、`List.skip`、`List.map2`、`List.zip` の要素が足りない所は、今も例外を投げる。
そこは [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) も直す所で、1 節の表はその文面を示す。

### 5. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) | 範囲外の `ArrayGet` を `0` にすること | 変えない。ライブラリが読む前に調べる |
| [ADR 0258](0258-refuse-unrepresentable-array-lengths.md) | F# の配列を作る関数の、負の長さと大きすぎる長さ | 変えない |
| [ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) | F# の範囲外の添字 | 補う。添字のほかの関数も失敗させる |
| [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) | 5 節の、ライブラリの例外の型と文面 | 補う。今は例外を投げない所を足す |

### 6. 文書

[仕様](../specifications.md)の F# の節に、1 節と 2 節の関数が .NET と同じ文面の例外を投げることと、`Array.sub` の違いを書く。
行の始めの符号の読みかたも書く。

## 実装しないこと

- `Seq` の関数。[ADR 0319](0319-delay-fsharp-sequences.md) が、.NET と同じ例外を投げると決めている。
- `Substring` などの文字列のメソッドと、範囲の添字。[ADR 0321](0321-count-strings-in-each-languages-units.md) が扱う。
- 今のライブラリに無い関数を足すこと。
- 空の集まりや見つからない要素の、例外の文面。[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) の 5 節が直す。
- ほかの言語の、位置と個数を受け取る関数。

## 不変条件

- `I1`: 1 節と 2 節の条件に合う引数を渡した関数は、表の文面の例外を投げ、値を返さない。
- `I2`: 条件に合わない引数では、.NET と同じ値を返す。
- `I3`: `Array.blit` は、例外を投げるときは一つも書かず、投げないときは、重なる範囲でも写す前の値を写す。
- `I4`: 項目の並びの桁から始まり、すぐ後ろに空白の無い `+` と `-` は、新しい項目を始める。ほかの `+` と `-` の読みかたは変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Array.sub [\| 1; 2; 3 \|]` の `3 0`、`4 0`、`1 5`、`-1 2`、`-1 -1` | `[\|\|]`、残りは例外。最後は `startIndex` の文面 | `I1`、`I2` |
| `Array.sub [\| 1; 2; 3 \|] 1 2147483647` | 1 節の三つ目の文面の例外 | `I1` |
| 長さ 2 の配列とリストの `take` と `skip` に、`-1`、`0`、`2`、`3` | 表のとおり。`3` の `List.take` は `1 element` と書く | `I1`、`I2` |
| `Array.truncate -1 [\| 1; 2 \|]` | `[\|\|]` | `I2` |
| 長さ 3 の配列への `Array.fill a 3 0 9`、`Array.fill a 7 0 9` | 何も変わらない | `I2` |
| `Array.fill a 1 5 9` を捕まえた後の `a` | `[\|1; 9; 9\|]` | `I1` |
| 長さが `1` と `3`、`3` と `1`、`1` と `2` の `List.zip` と `List.map2` | 表の文面 | `I1` |
| `List.chunkBySize` と `List.windowed` に、`0`、`1` | 例外、正しい値 | `I1`、`I2` |
| `Array.blit a 0 a 1 2`、`Array.blit a 1 a 0 2` | `[\|1; 1; 2\|]`、`[\|2; 3; 3\|]` | `I3` |
| 終わりを越える `Array.blit` を捕まえた後の配列 | 元のまま | `I3` |
| `Array.blit` の三つの引数が、どれも `-1` | `length` の文面 | `I1` |
| 「行の始めの符号」の表の全ての行 | 表の .NET の列 | `I4` |
| `[\| f 1⏎   -y⏎   -f 2 \|]`（`f` は二倍する関数） | `[\|2; -3; -4\|]` | `I4` |
| `x⏎- y` と書いた `let` の本体 | `7` | `I4` |

## 受けいれ条件

- `A1`: 不変条件の表の式が、ネイティブと wasm で、.NET 8.0.428 と同じ出力になる。`Array.sub` に `2147483647` を渡す式だけは、1 節の文面になる。
- `A2`: 今の F# の試験が、全て通る。例外の文面を期待する試験は、.NET の文面に直す。

## テスト設計

試験は `languages/fsharp/tests/adr0329.rs` に置く。
期待する出力は、同じプログラムを .NET 8.0.428 で動かして取る。

| 名前 | 内容 |
| --- | --- |
| `adr0329_i1_i2_arguments_outside_of_a_collection_are_exceptions` | 表の `I1` と `I2` の行 |
| `adr0329_i3_blit_copies_all_or_nothing` | 表の `I3` の行 |
| `adr0329_i4_a_sign_at_the_column_of_the_items_starts_an_item` | 表の `I4` の行 |

## トレードオフ

`ArrayGet` と `ArraySet` を、範囲の外で止まる演算に変える案もある。
この案では、ライブラリを直さずに、黙って続く所が無くなる。
しかし、[ADR 0312](0312-follow-each-languages-numbers-and-bounds.md) は、IR が言語ごとの例外を知ることになるとして、この案を選ばなかった。
この ADR も同じ理由で、ライブラリの関数で調べる。

検査は、一つの呼び出しに数回の比較を足す。
`Array.blit` と `Array.fill` を除き、比較の回数は要素の数によらない。
`Array.fill` は、終わりを越えるかどうかを一度だけ比べ、書ける所まで書いてから例外を投げれば、要素ごとの比較を足さずに済む。

行の始めの符号は、下ろしの段でも見分けられる。
しかし、構文木が既に一つの引き算になった後では、項目に分けなおす所が、リスト、括弧、本体のそれぞれに要る。
文法で直せば、条件を一か所に書ける。

## 参考文献

- [dotnet/fsharp](https://github.com/dotnet/fsharp) の `775aac53`、`src/FSharp.Core/array.fs`、`src/FSharp.Core/local.fs`

[^lex]: [dotnet/fsharp](https://github.com/dotnet/fsharp) の `775aac53`、`src/Compiler/SyntaxTree/LexFilter.fs`
