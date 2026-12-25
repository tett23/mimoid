# ADR 0319: F# の `seq` を、要素を読むたびに計算する

Status: accepted-pending {"depends":["docs/adr/0307-reject-unsupported-expressions-and-patterns.md","docs/adr/0317-lower-fsharp-ranges-use-and-type-tests.md"]}

## 文脈

F# の `seq { … }` は、要素を読むときに初めて中を計算する。
途中で読むのをやめれば、残りは計算しない。
もう一度読めば、もう一度計算する。

`mimoid-fsharp` の `seq` はリストである。
`seq { … }` を書いた所で、中を最後まで計算する。
副作用の順と回数が変わり、終わりの無い `seq` は止まらない。
コンパイルは成功し、文面は出ない。

この ADR は、`seq` を読むたびに計算する値にし、`Seq` の関数を遅らせる。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
正しい結果は、.NET SDK 8.0.428 の `dotnet fsi` の出力である。
今の結果は、同じ日の 00:59 に入れた `mimoid-fsharp` の、ネイティブの出力である。

次の `src n` は、`1` から `n` までを `yield` し、その前に `<1>` のように番号を書く `seq` である。

### 今の動き

| 式 | 正しい出力 | 今の出力 |
| --- | --- | --- |
| `let s = src 2 in printfn "made"` | `made` | `<1>`、`<2>`、`made` |
| `Seq.head (src 3)` | `<1>`、`1` | `<1>`、`<2>`、`<3>`、`1` |
| `Seq.sum s + Seq.sum s`（`s` は `src 2`） | `<1>`、`<2>` を二度書き、`6` | 一度だけ書き、`6` |
| `Seq.take 2 (src 3)` の和 | `<1>`、`<2>`、`3` | `<1>`、`<2>`、`<3>`、`3` |

`Seq.initInfinite` は無い。
`Seq.delay` はその場で関数を呼び、`Seq.cache` と `Seq.ofList` は引数をそのまま返す（`languages/fsharp/lib/FSharpCore.fs` の `module Seq`）。

### 読む順

| 式 | .NET の出力 |
| --- | --- |
| `src 3` を `map`（`m1` と書く）と `filter`（`f2` と書く）に通して読む | `<1>m1 f2 <2>m2 f4 [4] <3>m3 f6 [6]` |
| `Seq.take 2 (src 5)`、`Seq.take 0 (src 5)` | `<1><2>` で終わる、何も書かない |
| `Seq.takeWhile (fun i -> i < 2) (src 4)` | `<1>[1] <2>` |
| `Seq.collect src (src 2)` | `<1><1>[1] <2><1>[1] <2>[2]` |
| `Seq.zip (src 2) (src 3)` | 二つを交互に読む。初めが終わっても、後の `<3>` までは読む |
| `Seq.append (src 1) (src 2)` | `<1>[1] <1>[1] <2>[2]` |
| `Seq.pairwise (src 3)`、`Seq.windowed 2 (src 3)` | 二つ読んでから初めの組を出す |
| `Seq.sortBy`、`Seq.rev`、`Seq.groupBy` | 作った所では読まない。初めの要素を求めた所で、全て読む |
| `Seq.isEmpty`、`Seq.item 1`、`Seq.exists`、`Seq.forall`、`Seq.tryFind` | 答えが決まった所で読むのをやめる |
| `Seq.initInfinite f` を三つ読む | `f` を三度呼ぶ |
| `Seq.initInfinite f` に `Seq.skip 2`、`Seq.head` | 読み飛ばした要素では `f` を呼ばず、`f 2` だけを呼ぶ |
| `Seq.length (Seq.init 3 f)` | `f` を一度も呼ばない |
| `Seq.unfold f` | 要素を求めるたびに `f` を一度呼ぶ |

自分を `yield!` で呼ぶ `seq` を 10 万段つないでも、最後まで読めた。

### 後始末と例外

次の `u2` は、`use` で `a` と `b` を束縛し、`1` と `2` を `yield` する。
`Dispose` は `~a` のように書く。
`tf` は、`try` の中で `1` と `2` を `yield` し、`finally` で `fin` と書く。

| 式 | .NET の出力 |
| --- | --- |
| `u2` を最後まで読む | `1 2 ~b ~a` |
| `Seq.take 1 u2` を読む | `1 ~b ~a` |
| `for x in u2 do failwith "body"` | `~b ~a` の後に、例外が外へ出る |
| `Seq.exists (fun x -> x = 1) tf` | `fin` を書いて `true` |
| `yield 1` の後に例外を投げる `try … finally` | `1 fin` の後に、例外が外へ出る |
| `use` を持つ `seq` の中で、`use` を持つ別の `seq` を `yield!` し、初めの要素でやめる | 内側、外側の順に後始末する |
| 上の `seq` を `Seq.map`、`Seq.filter`、`Seq.take 1` に通す | 同じ |
| `Seq.map` の関数が途中で例外を投げる | それまでの要素を書いた後に、例外が外へ出る |
| `seq { try … with _ -> yield 9 }` の中で例外を投げる | `[1; 9]` |
| 関数の中で `use d` を書き、`seq { yield 1 }` を返す | 返す前に `d` を後始末する |

### `Seq.cache`、変換、比較

| 式 | .NET の結果 |
| --- | --- |
| `Seq.cache (src 3)` の `Seq.head`、`Seq.sum`、`Seq.sum` | `<1>1 <2><3>6 6` |
| `Seq.cache` の元が例外を投げ、もう一度読む | 元を初めから読みなおす。文面に回数を入れると `x1`、`x2` になった |
| `use` を持つ元の `Seq.cache` を、途中まで読む | 後始末しない。最後まで読んだときに、一度だけする |
| 配列に `Seq.map id` を通し、配列を書き換えてから読む | 書き換えた値 |
| `for` の本体で、反復している配列の先の要素を書き換える | 書き換えた値を読む |
| `List.ofSeq`、`Array.ofSeq` | その場で最後まで読む |
| `box [1] :? seq<int>`、配列と文字列も | 真 |
| `seq { 1 .. 2 } = seq { 1 .. 2 }` | 偽 |
| `%A` に `seq { 1 .. 10 }`、`src 2`、`Seq.empty<int>` | `seq [1; 2; 3; 4; ...]`、`seq [1; 2]`、`seq []` |
| 足りない `Seq.take`、`Seq.skip` | 読んだ所で `InvalidOperationException` |
| 空の `Seq.head`、`Seq.max` | `ArgumentException`。文面は `The input sequence was empty. (Parameter 'source')` |

FSharp.Core のソース（dotnet/fsharp `775aac5`）では、次のことも分かった。

- `=` は、`seq` 型の値でも、中がリスト、配列、文字列なら、中身で比べる（`src/FSharp.Core/prim-types.fs:1610-1631`）。
- `Seq.init` の要素の計算は、一度読むあいだ、要素ごとに多くて一度である。読みなおすと、また計算する（`seq.fs:309-348`）。
- `Seq.take` に負の数を渡すと、読む前に、呼んだ所で例外を投げる（`seq.fs:842-846`）。

### 試作

「実装すること」の 1 節と 2 節の形を、F# で書いて `dotnet fsi` で動かした。
`map`、`filter`、`take`、`append`、`collect`、`use`、`try … finally` を組み合わせた 15 本の出力は、本物の `seq` と同じ順だった。
自分を呼ぶ `seq` を 100 万段つないでも、スタックを使い切らなかった。
mimoid では動かしていない。

## 実装すること

### 1. 値の形

`seq` の値は、引数の無い関数を一つ持つ構築子 `_Seq` にする。
関数を呼ぶたびに、初めから読む。

関数は、次の三つのどれかを返す。

| 返す値 | 意味 |
| --- | --- |
| `_SeqDone` | 要素が無い。後始末は済んでいる |
| `_SeqYield(x, rest, stop)` | 要素 `x`、次を求める関数 `rest`、読むのをやめるときに呼ぶ関数 `stop` |
| `_SeqYieldDelayed(f, rest, stop)` | 上と同じ。ただし、要素は、引数の無い関数 `f` を呼んで求める。`init` と `initInfinite` だけが作る |

読む側は、最後まで読むか、`stop` を一度だけ呼ぶ。
`rest` が例外を投げたときは、中の後始末は済んでいるので、`stop` を呼ばない。

要素を使う関数は、`f` を一度だけ呼び、結果を束縛して使う。
`length` のように数えるだけの関数と、`skip` が読み飛ばす要素では、`f` を呼ばない。
要素の値と別の構築子にするので、利用者が要素にした `lazy e` や関数を、間違えて求めることは無い。

書き換える状態を持たないので、同じ `seq` を二つの所で同時に読んでも、互いに影響しない。

### 2. `seq { … }` の下ろし

埋め込みの `SeqBuilder` を、次の形に置き換える。

| 書きかた | 形 |
| --- | --- |
| `yield x` | 要素一つの `seq` |
| `yield! e` | `e` を読む。後ろに何も無ければ、`e` の結果をそのまま返し、段を重ねない |
| 並び `a; b` | `a` を読み終えたら `b` を読む |
| `for p in e do …` | `e` の要素ごとに本体の `seq` を読む。やめるときは、本体、`e` の順に `stop` を呼ぶ |
| `while c do …` | 読み進めるたびに `c` を計算する |
| `try … finally h` | 読み終えたとき、中で例外が出たとき、`stop` が呼ばれたときのどれかで、`h` を一度呼ぶ |
| `try … with 枝` | 読む途中の例外を枝に合わせ、合った枝の `seq` を続けて読む。合わなければ投げなおす |
| `use x = e in …` | [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) の 3 節の `Dispose` を、`try … finally` と同じに呼ぶ |
| `let`、`if`、`match`、副作用だけの式 | そこを読む所で計算する |
| `seq { a .. b }`、`seq { a .. s .. b }` | 読むたびに一つずつ作る |

`seq { … }` の全体は、読まれるまで何も計算しない。

`stop` が例外を投げても、外側の後始末は動く。
外へ出る例外は、後に投げたほうである。

### 3. `Seq` の関数

`seq` を受け取る所には、リスト、配列、文字列、`_Seq` のどれも渡せる。
値の種類は、0317 の 2 節と同じ部品で見分ける。
配列は、読むたびに今の中身を見る。
どれでもなければ、文面を書いて値 `14` で止まる。

| 分け | 関数 | 動き |
| --- | --- | --- |
| 一つずつ遅れる | `map`、`mapi`、`map2`、`filter`、`choose`、`collect`、`concat`、`append`、`take`、`truncate`、`skip`、`takeWhile`、`skipWhile`、`zip`、`indexed`、`scan`、`pairwise`、`windowed`、`chunkBySize`、`distinct`、`distinctBy`、`replicate`、`unfold`、`delay`、`cast`、`readonly` | 「読む順」の表のとおり、要るだけ読む |
| 要素の計算も遅れる | `init`、`initInfinite` | 要素を使うまで関数を呼ばない |
| 初めに全て読む | `sort`、`sortBy`、`sortWith`、`rev`、`groupBy` | 初めの要素を求めた所で全て読む |
| 途中でやめる | `head`、`tryHead`、`isEmpty`、`item`、`tryItem`、`find`、`tryFind`、`pick`、`tryPick`、`exists`、`forall`、`contains` | 答えが決まれば `stop` を呼ぶ |
| その場で最後まで読む | `length`、`sum`、`sumBy`、`fold`、`foldBack`、`reduce`、`iter`、`iteri`、`min`、`max`、`last`、`tryLast`、`toList`、`toArray` | 今と同じ値 |

`empty` と `singleton` は、要素の無い `seq` と、要素一つの `seq` を返す。
今の `FSharpCore.fs` に無い `initInfinite`、`takeWhile`、`skipWhile`、`pairwise`、`windowed`、`chunkBySize`、`groupBy` も足す。

要素の足りない `take` と `skip`、空の `head` などは、.NET と同じ型と文面の例外を投げる。
負の数を渡した `take` と `init` は、呼んだ所で例外を投げる。
例外の型は、0317 の段 2 が足す。

### 4. `Seq.cache`

`Seq.cache s` は、読んだ要素の列と、続きの `rest` と `stop` を、書き換えられるセルに持つ `_Seq` を返す。
二度めからは、覚えた要素を先に返し、足りなければ続きを読む。
途中でやめても、元の `stop` は呼ばない。
元が例外を投げたら、覚えたものを捨て、次は元を初めから読む。

### 5. 変換と表示

| 所 | 動き |
| --- | --- |
| `List.ofSeq`、`Seq.toList`、`Array.ofSeq`、`Seq.toArray`、`Set.ofSeq`、`Map.ofSeq`、`String.ofSeq`、`String.concat` の引数 | その場で最後まで読む |
| `List.concat`、`Array.concat`、`Set.unionMany` の引数 | その場で最後まで読む。.NET では、どれも `seq` を受け取る |
| リストと配列の内包の `for x in s` と `yield! s` | その場で最後まで読む |
| `Seq.ofList`、`Seq.ofArray`、`List.toSeq`、`Array.toSeq` | 値をそのまま返す |
| `seq<_>` を期待する所に渡すリスト、配列、文字列 | 変えずに渡す |
| `for x in s do` | `s` を読む。本体が例外を投げれば、`stop` を呼んでから投げなおす |
| `=`、`<>` | 片方が `_Seq` なら、同じ値かどうかだけを比べる。両方がリスト、配列、文字列なら、型が `seq` でも、中身で比べる |
| `:? seq<_>` | `_Seq` のほか、リスト、配列、文字列にも合う。`obj` の値では、0317 の段 4 で入る |
| `%A` | 値が `_Seq` なら、`seq [` の後に四つまで書き、続きがあれば `; ...` を付ける。中を読むので、副作用が起きる |

この表に漏れた関数がリストのつもりで `_Seq` を照合すると、[ADR 0308](0308-stop-when-no-pattern-matches.md) の、合わない照合の例外になる。
空のリストとみなして続けることは無い。

`Array.ofSeq` は、配列を渡されても、写しを作る。

### 6. [ADR 0298](0298-delay-lazy-values-in-the-strict-frontends.md) との分担

[ADR 0298](0298-delay-lazy-values-in-the-strict-frontends.md) の `_Lazy` は使わない。
0298 も、`seq` の式を「実装しないこと」に置いている。

`_Lazy` は、一度求めた値と例外を、ずっと覚える。
`seq` は、読むたびに計算するので、全体を `_Lazy` の連なりにすると、二度めの副作用が消える。
`Seq.cache` は、要素を覚えるが、例外は覚えず、元を読みなおす。
`init` の要素は、読む側が一度だけ関数を呼ぶので、覚える部品が要らない。

このため、0298 とこの ADR は、どちらを先に実装してもよい。

### 7. 段の分けかた

| 段 | 内容 | 待つもの |
| --- | --- | --- |
| 1 | 1 節から 5 節のうち、段 2 のほか | 0307 の `try … finally`、0317 の段 1 と段 2、0308 の段 1 |
| 2 | `%A` と、`seq` の `=` | [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の段 3 |

段 2 までの `%A` と `=` では、`seq` と式の形で分かる値を、コンパイルの誤りにする。
分からない値は、動かしたときに `_Seq` の印を見つけたら、文面を書いて値 `14` で止める。
リストの要素など、ほかの値の中にある `_Seq` でも同じである。

### 8. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0079](0079-fsharp-core-stdlib-and-dotnet-boundary.md) | `Seq` の関数をリストで作ること | 置き換える |
| [ADR 0080](0080-fsharp-types-members-ce-fsi-and-syntax.md) | 最小の `seq` ビルダー | 置き換える。`async` と利用者のビルダーは変えない |
| [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) | 6 節の、段 2 では型の分からない所の動きを残すこと | 補う。`_Seq` の値だけは、段 2 でも止める |
| [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) | `seq { a .. b }` がリストを作ること | 置き換える |

前の ADR の本文は変えない。
この ADR を採択するときに、ステータスの行へ関係を書く。

### 9. 文書

[仕様](../specifications.md)の F# の節に、`seq` の値の形、読む順、後始末、段に届いていない関数を書く。

## 実装しないこと

- `GetEnumerator`、`MoveNext`、`Current` を直に呼ぶこと。0307 の誤りのままにする。
- 利用者のクラスが実装した `IEnumerable`。
- `Seq.cache` の値を `Dispose` すること。
- `AsyncSeq` と、並列に読むこと。
- `string` に `seq` を渡したときの、.NET の型の名前。
- 読むたびに作る関数と値を減らす最適化。実装を終えてから、測って決める。

## 不変条件

- `I1`: `seq` の中の計算は、要素を読んだ所で、読んだ分だけ起きる。
- `I2`: 同じ `seq` を二度読むと、中の計算も二度起きる。`Seq.cache` を通したものは、一度だけである。
- `I3`: `use` と `finally` の後始末は、読み終えたとき、途中でやめたとき、例外が出たときのどれでも、内側から順に一度ずつ動く。
- `I4`: リスト、配列、文字列は、`seq` を受け取る所にそのまま渡せ、配列は読むときの中身になる。
- `I5`: 自分を最後に `yield!` で呼ぶ `seq` は、段の数によらず、スタックを積まない。
- `I6`: 種類の分からない値を、空の `seq` やリストとみなさない。

| 入力 | 期待 | 不変条件 | 段 |
| --- | --- | --- | --- |
| 「今の動き」の表の全ての行 | 正しい出力 | `I1`、`I2` | 1 |
| 「読む順」の表の全ての行 | 表のとおり | `I1` | 1 |
| `Seq.init 2 (fun i -> lazy (f i))` を `Seq.length`、`Seq.toList` に渡す | `f` を呼ばない | `I1` | 1 |
| `seq { 1 .. 1000000000 }` の `Seq.take 2` | `1`、`2`。すぐに終わる | `I1` | 1 |
| 「後始末と例外」の表の全ての行 | 表のとおり | `I3` | 1 |
| `Seq.cache` の三つの行 | 表のとおり | `I2`、`I3` | 1 |
| 配列を書き換える二つの行 | 書き換えた値 | `I4` | 1 |
| 自分を `yield!` で呼ぶ `seq` を 100 万段つないで数える | `1000000` | `I5` | 1 |
| 型を書かない引数を通して、`Some 1` を `Seq.length` に渡す | 文面を書いて、値 `14` で止まる | `I6` | 1 |
| `List.concat (seq { yield [1]; yield [2] })`、`[ yield! src 2 ]` | `[1; 2]` | `I6` | 1 |
| 型を書かない引数を通して、`seq` を `%A` と `=` に渡す | 文面を書いて、値 `14` で止まる | `I6` | 1 |
| `%A` の三つの行と、`=` の行 | 表のとおり | `I1` | 2 |
| `seq<int>` と書いた二つのリスト `[1; 2]` の `=` | 真 | `I4` | 2 |

## 受けいれ条件

- `A1`: 段ごとに、境界の表の行が、ネイティブと wasm で .NET 8 と同じになる。
- `A2`: 今ある F# のテストが通る。初めに全て計算することを正しいとしていたテストは、理由を書いて直す。

速さとメモリーは、今のリストの `seq` と比べて記録するが、合否にしない。

## テスト設計

`languages/fsharp/tests/adr0319.rs` に、不変条件ごとに一つ以上のテストを置く。

- `adr0319_i1_elements_are_computed_when_read`
- `adr0319_i2_reading_twice_computes_twice`
- `adr0319_i3_finalizers_run_once_from_the_inside`
- `adr0319_i4_lists_arrays_and_strings_are_sequences`
- `adr0319_i5_tail_yields_do_not_grow_the_stack`
- `adr0319_i6_other_values_stop_the_program`

期待値は、副作用の順を文字で書くプログラムの、.NET 8 の出力から取る。

## トレードオフ

| 案 | 良い点 | 悪い点 |
| --- | --- | --- |
| 次の要素と `stop` を返す関数（この案） | 書き換える状態が無い。`Seq` の関数を F# のソースで短く書ける。最後の `yield!` で段が増えない | 要素ごとに、構築子と関数を作る |
| .NET と同じ、状態を持つ読み手（`MoveNext` と `Current`） | `GetEnumerator` も使える。要素ごとに作る値が少ない | `seq { … }` を状態の番号に分ける変換が要る。`try` と `use` の入れ子で複雑になる |
| サンクでつないだ遅延のリスト | 0298 の `_Lazy` をそのまま使える | 二度めの計算が起きない。読み終えた要素を持ち続ける |
| 今のリスト | 変更が要らない | 副作用の順と回数が黙って違う |

要素を軽く処理する長い `seq` は、今のリストより遅くなりうる。
どれだけ遅いかは、測っていない。

## 参考文献

- [ADR 0286: 値の種類の見分け](0286-compare-ocaml-values-by-structure.md)
- [ADR 0298: 遅延の値](0298-delay-lazy-values-in-the-strict-frontends.md)
- [ADR 0307: 下ろしかたの無い形を誤りにする](0307-reject-unsupported-expressions-and-patterns.md)
- [ADR 0308: 合わない照合](0308-stop-when-no-pattern-matches.md)
- [ADR 0317: F# の範囲、`use`、型の照合](0317-lower-fsharp-ranges-use-and-type-tests.md)
