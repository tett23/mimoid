# ADR 0312: 整数の幅、0 での除算、範囲外の添字、文字列から数への変換を、言語ごとの決まりに合わせる

Status: superseded-pending {"depends":["docs/adr/0303-infer-types-in-the-fsharp-frontend.md","docs/adr/0305-infer-types-in-the-scala-frontend.md","docs/adr/0307-reject-unsupported-expressions-and-patterns.md"],"changes":[{"part":"F# の範囲外の添字を例外にする決定に、位置と個数を受け取る配列とリストの関数を足すこと","by":["docs/adr/0329-stop-silent-differences-in-fsharp-ranges-and-signs.md"],"kind":"supplement"}]}

## 文脈

OCaml、F#、Scala 3、Idris 2 のフロントエンドは、整数を全て 64 ビットの生の整数で計算する。
Scala 3 の `100000 * 100000` は、`1410065408` ではなく `10000000000` になる。
OCaml の `7 / 0` は、例外にならずに `0` になる。
どれも、コンパイルは成功し、文面も出ない。

共通の部品の意味は、既に決まっている。
[ADR 0170](0170-report-numeric-failures.md) は、生の `Div` を止まらない演算とし、言語の挙動は、フロントエンドが部品を選んで作ると決めた。
[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) は、範囲外の `ArrayGet` を `0` と決めた。
足りないのは、フロントエンドの側の選択である。

この ADR は、IR とバックエンドを変えずに、上の四つと Koka のフロントエンドを、それぞれの言語の決まりに合わせる。
Koka で直すのは、文字列から整数への変換だけである。

## 調査した事項

調査は 2026-12-24 と 2026-12-25 に、macOS の aarch64 で行った。
正しい結果は、OCaml 5.5.2、.NET SDK 8.0.428、Scala 3.5.0（scala-cli）、Idris 2 0.8.0、Koka 3.2.9 で、同じ式を動かした出力である。
今の結果は、2026-12-24 の 00:59 に手元に入れた `mimoid-*` で、ネイティブの実行ファイルを動かした出力である。
この版は、main の `a9bd62c6` より古い。
コードの場所は、main の `a9bd62c6` で示す。

### 整数の幅

| 言語 | 式 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| OCaml | `max_int` | `4611686018427387903` | `9223372036854775807` |
| OCaml | `max_int + 1` | `-4611686018427387904` | `-9223372036854775808` |
| OCaml | `3037000500 * 3037000500` | `145474192` | `-9223372036709301616` |
| OCaml | `1 lsl 62` | `-4611686018427387904` | `4611686018427387904` |
| OCaml | `Int32.add Int32.max_int 1l` | `-2147483648` | 同じ |
| F# | `2147483647 + 1` | `-2147483648` | `2147483648` |
| F# | `1 <<< 32` | `1` | `0` |
| F# | `1uy <<< 8`、`1L <<< 64` | `1`、`1` | `0`、`0` |
| F# | `200uy + 100uy` | `44` | `300` |
| F# | `0u - 1u` | `4294967295` | `-1` |
| Scala 3 | `100000 * 100000` | `1410065408` | `10000000000` |
| Scala 3 | `1 << 32` | `1` | `4294967296` |
| Scala 3 | `200.toByte.toInt` | `-56` | `200` |
| Scala 3 | `3e10.toInt` | `2147483647` | `30000000000` |
| Idris 2 | `the Int8 127 + 1` | `-128` | `128` |
| Idris 2 | `the Bits8 200 + 100` | `44` | `300` |
| Idris 2 | `the Bits64 0 - 1` | `18446744073709551615` | `-1` |
| Koka | `2147483647.int32 + 1.int32` | `-2147483648` | 同じ |

Koka は、`int32` と `int64` の幅も、`int` の多倍長も正しい。

小数から幅の狭い整数への変換は、二段になる。
F# の `sbyte 300.0` と Scala 3 の `300.0.toByte` は、どちらも `44` である。
どちらの言語でも、`3e10` を 16 ビットの符号つきの型にすると `-1` になる。
32 ビットの最大値にしてから、下の 16 ビットを取るからである。
OCaml の `int_of_float 5e18` は `-4223372036854775808` で、64 ビットの整数にしてから 63 ビットに切った値である。

OCaml の `int` を 64 ビットにすることは、[仕様](../specifications.md)に書いてある（1656 行と 1676 行）。
[ADR 0081](0081-ocaml-sys-constants-and-bigarray-primitives.md) は、それに合わせて `Sys.int_size` を `64` と決めた。
OCaml 5.5.2 の 64 ビットの処理系では、`Sys.int_size` は `63` である。

### 上限の無い整数

| 言語 | 式 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| F# | `2I ** 100` | `1267650600228229401496703205376` | `2` |
| F# | `123456789012345678901234567890I + 1I` | `123456789012345678901234567891` | コンパイルの誤り `number too large to fit in target type` |
| Scala 3 | `BigInt(2).pow(100)` | `1267650600228229401496703205376` | コンパイルの誤り ``unresolved name `BigInt` `` |
| Idris 2 | `the Integer 9223372036854775807 + 1` | `9223372036854775808` | `-9223372036854775808` |
| Idris 2 | `the Integer (cast (the Double 1.0e23))` | `99999999999999991611392` | `9223372036854775807` |
| Idris 2 | `the Integer 100000000000 * 100000000000` | `10000000000000000000000` | `1864712049423024128` |
| Koka | `9223372036854775807 + 1` | `9223372036854775808` | 同じ |

F# の `**` と Idris 2 の計算は、黙って誤る。
Idris 2 の `Integer` は、型を書かない整数のリテラルの型でもある。
Idris 2 の `Nat` も、上限の無い整数である。

### 0 での除算

| 言語 | 式 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| OCaml | `7 / 0`、`7 mod 0` | 例外 `Division_by_zero` | `0`、`7` |
| OCaml | `Int32.div 1l 0l` | 例外 `Division_by_zero` | 例外になる |
| F# | `7 / 0`、`7 % 0` | 例外 `DivideByZeroException` | `0`、`7` |
| F# | `(-2147483647 - 1) / -1` | 例外 `OverflowException` | `2147483648` |
| F# | `(-2147483647 - 1) % -1` | 例外 `OverflowException` | `0` |
| F# | `-128y / -1y` | `-128` | `128` |
| Scala 3 | `7 / 0`、`7 % 0` | 例外 `ArithmeticException`、文面 `/ by zero` | `0`、`7` |
| Idris 2 | ``the Integer 7 `mod` 0`` | 当てはまる節が無く、止まる | `7` |
| Koka | `7 / 0`、`7 % 0` | `0`、`7` | 同じ |

OCaml、F#、Scala 3 の演算子の `/` は、除数を調べずに `PrimOp::Div` に下ろす（`languages/ocaml/src/lower.rs:4038`、`languages/fsharp/src/lower.rs:3043`、`languages/scala3/src/lower.rs:7610`）。
OCaml の標準ライブラリの `external` が使う `%divint` は、除数を調べる（`languages/ocaml/src/externs.rs:1766`）。

### 範囲外の添字

| 言語 | 式 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| OCaml | <code>[&#124;1; 2&#124;].(5)</code>、`.(-1)` | 例外 `Invalid_argument "index out of bounds"` | `0` |
| OCaml | `a.(5) <- 9` | 同じ例外 | 何もせずに続く |
| OCaml | `"abc".[5]` | 同じ例外 | 1 バイトの文字を返す |
| F# | <code>[&#124; 1; 2 &#124;].[5]</code>、`a.[5] <- 9` | 例外 `IndexOutOfRangeException` | `0`、`1`（何もせずに続く） |
| F# | `"abc".[5]` | 例外 `IndexOutOfRangeException` | `-1` |
| F# | `[1; 2].[5]` | 例外 `ArgumentException` | `-1` |
| Scala 3 | `Array(1, 2)(5)` | 例外 `ArrayIndexOutOfBoundsException` | コンパイルの誤り ``unresolved name `Array` `` |
| Scala 3 | `"abc".charAt(5)` | 例外 `StringIndexOutOfBoundsException` | `-1` |
| Scala 3 | `"abc".substring(1, 5)` | 同じ例外 | `6513249` |
| Scala 3 | `List(1, 2)(5)` | 例外 `IndexOutOfBoundsException` | 終了コード 138 で異常終了 |
| Idris 2 | `strIndex "abc" 5` | 処理系の例外で止まる | `-1` |
| Koka | `[1,2].vector[5]` を `try` で捕まえる | 例外 `index out of bounds` | 同じ |

OCaml の文字列の添字は、main では範囲を調べる `%string_safe_get` を使う（`languages/ocaml/src/lower.rs:5539`）。
表の結果は、その前の版のものである。
配列の添字は、main でも `PrimOp::ArrayGet` のままである（同じファイルの 5549 行）。

Koka の添字は、もう正しい。
捕まえない例外の文面は、添字に限らず、`throw("boom")` でも読めない文字になる。
これは、main に入った [ADR 0234](0234-report-runtime-failures-from-language-executables.md) が扱う範囲で、この ADR では変えない。
Koka の負の添字には、決まった結果が無い。
Koka 3.2.9 は負の添字を調べず、`-1` では関係の無い値を返し、`-100000` ではメモリーの誤りで止まる。

### 文字列から数への変換

| 言語 | 式 | 正しい結果 | 今の結果 |
| --- | --- | --- | --- |
| OCaml | `int_of_string "4611686018427387904"` | 例外 `Failure "int_of_string"` | `4611686018427387904` |
| OCaml | `int_of_string` に `"0x1F"`、`"1_000"`、`" 12"`、`"12abc"` | `31`、`1000`、例外、例外 | 同じ |
| OCaml | `int_of_string "0x7fffffffffffffff"` | `-1` | `9223372036854775807` |
| OCaml | `float_of_string "1.5" = 1.5` | `true` | 例外になる |
| F# | `int` に `"12"`、`" 12 "`、`"0x1F"` | `12`、`12`、`31` | `12849`、`540160288`、`1177647152` |
| F# | `int "12abc"`、`int "2147483648"` | 例外 `FormatException`、`OverflowException` | 大きな整数、大きな整数 |
| Scala 3 | `"12".toInt` | `12` | `12849` |
| Scala 3 | `" 12"`、`"0x1F"`、`"2147483648"` の `.toInt` | 例外 `NumberFormatException` | 大きな整数 |
| Scala 3 | `"1.5".toDouble == 1.5` | `true` | `false` を表す `0` |
| Idris 2 | `the Integer (cast "123456789012345678901234567890")` | `123456789012345678901234567890` | `4050765991979987505` |
| Koka | `"12".parse-int` | `Just(12)` | ``unsupported extern `std/core/int/xparse` `` を出して止まる |

`12849` は、文字列の値の表現を整数として読んだものである。
Scala 3 の `toInt` は、受け手が文字列でも、値をそのまま返す（`languages/scala3/src/lower.rs:6820`）。
OCaml の `float_of_string` の実体 `caml_float_of_string` は、mimoid に実装が無い。

### Idris 2 の数のインターフェース

Idris 2 の `Num a =>` の関数の中の `+` は、呼ぶ所の型の実装を使う。
今のフロントエンドは、`Num` の制約を読み捨て、整数の足し算にする。

| 式（`twice x = x + x`、`sq x = x * x + 1`） | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `twice 4` | `8` | `8` |
| `twice (the Double 1.5)` | `3.0` | `+inf.0` |
| `sq (the Double 1.5)` | `3.25` | 異常終了（139） |
| `Num V` を実装した `V` の `MkV 1 2 + MkV 3 4` | `V4,6` | 異常終了（139） |

枝 `fix/idris2-remaining-values` で作業中の変更は、型の変数の計算をコンパイルの誤りにする。
この変更は、2026-12-25 の時点でコミットされておらず、main に無い。
黙って誤ることは無くなるが、正しかった `twice 4` もコンパイルできない。
[ADR 0085](0085-idris2-fromstring-overloads-and-elab-derivation.md) は、`Eq`、`Ord`、`Show` などのインターフェースを組み込みの表に登録した。
`Num` はその一覧に無く、`FromInteger` の辞書の呼び出しは「実装しないこと」に入っている。

## 実装すること

### 1. 決まりの一覧

各言語のフロントエンドは、次の表のとおりに部品を選ぶ。
IR、バックエンド、範囲外の読み書きの意味は変えない。
「範囲外の添字」の列は、配列、文字列、リストの添字を言う。

| 言語 | 幅のある整数 | 上限の無い整数 | 0 での除算 | 範囲外の添字 |
| --- | --- | --- | --- | --- |
| OCaml | `int` は 63 ビット。`int32` は 32 ビット、`int64` と `nativeint` は 64 ビット | 無い | 例外 `Division_by_zero` | 例外 `Invalid_argument "index out of bounds"` |
| F# | `int` は 32 ビット。`sbyte` から `uint64` まで、型の幅と符号 | `bigint` | 例外 `DivideByZeroException` | 配列と文字列は例外 `IndexOutOfRangeException`、リストは例外 `ArgumentException` |
| Scala 3 | `Int` は 32 ビット。`Byte`、`Short`、`Long`、`Char` は型の幅。`Byte`、`Short`、`Char` の計算の結果は `Int` | `BigInt` | 例外 `ArithmeticException` | 配列は例外 `ArrayIndexOutOfBoundsException`、文字列は `StringIndexOutOfBoundsException`、リストは `IndexOutOfBoundsException` |
| Idris 2 | `Int` は 64 ビット。`Int8` から `Bits64` まで、型の幅と符号 | `Integer`、`Nat` | 失敗 `10` で止まる（[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md)） | 例外を投げ、捕まえずに止まる |
| Koka | 今のまま | 今のまま | 今のまま（商は `0`、余りは割られる数） | 今のまま |

Idris 2 には、範囲外の添字を捕まえる方法が無い。
文字列の例外を投げれば、[ADR 0167](0167-report-uncaught-exceptions.md) の失敗 `9` で、文面を出して止まる。

### 2. 幅のある整数

値は、今と同じく 64 ビットの生の整数で持つ。
幅の狭い型の値は、いつもその型の範囲に入れておく。

範囲を出うる計算の後に、幅に切る。
対象は、足し算、引き算、掛け算、単項のマイナス、左シフト、数の型の変換、最小値を `-1` で割る除算である。
F# の 32 ビットと 64 ビットの符号つきの型では、最小値を `-1` で割る除算と剰余は、切らずに例外 `OverflowException` にする。
符号つきの `n` ビットは、`Shl` と `AShr` を `64 - n` だけ掛けて切る。
符号なしは、`BitAnd` か、`Shl` と `LShr` で切る。
ビットの積、和、排他的論理和と、算術の右シフトは、範囲を出ないので切らない。
符号なしの型のビットの反転は、範囲を出るので切る。
符号つきの値の論理の右シフト（OCaml の `lsr`、Scala 3 の `>>>`）は、値を同じ幅の符号なしに直してからずらし、幅に切る。
64 ビットのまま `LShr` でずらすと、OCaml の `(-1) lsr 1` は `4611686018427387903` でなく `9223372036854775807` になる。
符号なしの 64 ビットは、除算、剰余、比較、右シフト、文字列への変換に、符号なしの演算を使う。

この切る関数は、`languages/common` に一つだけ作る。

シフトの量は、言語の決まりに合わせてから渡す。
F# は、量を型のビット数（8、16、32、64）で割った余りを使う。
Scala 3 は、`Byte`、`Short`、`Char` を `Int` にしてからずらすので、`Long` では 64、ほかでは 32 で割った余りを使う。
OCaml は、量が負か `Sys.int_size` を超えるときの結果を決めていないので、直さない。

F# と Scala 3 の小数から整数への変換は、範囲の外の値を型の最大値か最小値にし、`NaN` を `0` にする。
幅が 32 ビットより狭い型では、先に 32 ビットの符号つきの整数にしてから、型の幅に切る。
F# の決まりは、aarch64 の .NET SDK 8.0.428 の結果に合わせる。
この変換の結果は、.NET 8 では機種で違いうる（x86-64 では確かめていない）。
OCaml の `int_of_float` は、64 ビットの整数にしてから 63 ビットに切る。
Idris 2 では、小数を正確な整数にしてから、型の幅で切る。
`cast` の `1.0e23` は、`Integer` では `99999999999999991611392`、`Int` では `200376420512301056` になる。
無限大と `NaN` の `cast` は、処理系の例外で止まるので、文字列の例外を投げる。

OCaml の `Sys.int_size` は `63` にし、[ADR 0081](0081-ocaml-sys-constants-and-bigarray-primitives.md) の `64` を置き換える。
63 ビットに入らない十進の整数のリテラルは、OCaml と同じくコンパイルの誤りにする。
`0x`、`0o`、`0b`、`0u` の付くリテラルは、符号なしの 63 ビットに入れば読み、63 ビットの符号つきの値にする。
`0x7fffffffffffffff` は `-1` になる。

### 3. 上限の無い整数

F# の `bigint`、Scala 3 の `BigInt`、Idris 2 の `Integer` と `Nat` は、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) の正確な整数にする。
Koka の `int` が使っている部品（`languages/common/src/exact.rs`）を、そのまま使う。
除算は、0 を調べてから行い、商と余りの符号を言語の決まりに直す。

Idris 2 の `Nat` は、`minus` で負になる結果と、負の数からの `cast` の結果を 0 にする。
パターンの `S k` は、0 より大きい数に当たる。

生の整数と正確な整数は、値の形が違う。
Idris 2 のフロントエンドは、`cast`、リテラル、数のパターン、`length` のような組み込みの関数で、型に合う形へ変換する。
型の変数の値は、どちらの形でもそのまま渡せる。

### 4. 0 での除算と範囲外の添字

OCaml、F#、Scala 3、Idris 2 では、除数と添字を演算の前に調べ、表のとおりに失敗させる。
除数がリテラルで `0` でないときは、調べない。
代入の添字も、値を書く前に調べる。
式を評価する順は、言語の決まりを守る。

添字を調べないと決まっている関数（OCaml の `Array.unsafe_get` など）は、調べない。
利用者が定義しなおした演算子と `Array.get` は、今と同じく、利用者の定義を呼ぶ。

F# と Scala 3 の例外は、クラスのインスタンスを投げる。
F# のインスタンスは、クラスが使えるようになるまで、`failwith` と同じ形で、文面だけを合わせる。
文面は、.NET の英語の文面にする。

### 5. 文字列から数への変換

| 言語 | 関数 | 書式 | 読めないとき |
| --- | --- | --- | --- |
| OCaml | `int_of_string`、`float_of_string`、`_opt` の形 | 今の `int_of_string` の書式に、2 節のリテラルと同じ 63 ビットの範囲を足す。`float_of_string` は、前の空白、`_`、`0x` の小数、`nan`、`inf`、`infinity` を読む | 例外 `Failure`。`_opt` は `None` |
| F# | `int`、`int64`、`float` など | 前後の空白と `_` を除く。整数の型は、符号の後の `0x`、`0o`、`0b` を、同じ幅の符号なしの数として読む（`int "0xFFFFFFFF"` は `-1`）。`float` は、これを読まない | 例外 `FormatException`。範囲外は `OverflowException` |
| Scala 3 | `toInt`、`toLong`、`toDouble`、`toIntOption` など | `toInt` は、符号と十進の数字だけ。ASCII のほかの十進の数字（`１２`）も読む。`toDouble` は、前後の空白、末尾の `f` と `d`、`0x` の小数、`NaN`、`Infinity` を読む | 例外 `NumberFormatException`。`Option` の形は `None` |
| Idris 2 | `cast` | 枝 `fix/idris2-remaining-values` の作業中の実装を、`Integer` で切らない形にする | `0` |
| Koka | `parse-int`（`std/core/int/xparse`） | Koka 3.2.9 の書式 | `Nothing` |

小数は、`languages/common/src/read_number.rs` の、正確な値から一度だけ丸める計算を使う。
このファイルは、上の Idris 2 の作業中の変更が足すもので、main に無い。
OCaml の段を先に入れるときは、その段で足す。

### 6. Idris 2 の `Num`

`Num`、`Neg`、`Abs`、`Fractional`、`Integral` を、組み込みのインターフェースとして登録する。
形は、[ADR 0085](0085-idris2-fromstring-overloads-and-elab-derivation.md) の `Eq` と `Ord` と同じである。
0085 が「実装しないこと」とした `FromInteger` の辞書の呼び出しは、この ADR で `Num` の一部として実装する。

- 組み込みの実装は、`Int`、幅のある整数、`Integer`、`Nat`、`Double` に置く。`Nat` は `Num` だけ、`Double` は `Integral` 以外を持つ。`Integral Nat` は、Idris 2 と同じく、`Data.Nat` を import したときだけ使える。
- 型の変数の計算は、制約の辞書のメソッドを呼ぶ。制約が無ければ、今の誤りのままにする。
- 型の変数を期待する整数のリテラルは、辞書の `fromInteger` を呼ぶ。
- 利用者の `Num V` の実装は、宣言したインターフェースの実装と同じに扱う。`MkV 1 2 + 5` の `5` は、`V` の `fromInteger` を通す。
- 型が決まっている計算は、辞書を通さず、今と同じく直接下ろす。

### 7. 段の分けかた

| 段 | 言語 | 先に要るもの |
| --- | --- | --- |
| 1 | OCaml | 無い。定義しなおされていない `int` の演算子は、型を調べなくても `int` だけに使われる |
| 2 | Idris 2 | 枝 `fix/idris2-remaining-values` の作業中の変更と、`div` と `mod` を決める [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) |
| 3 | Koka の `parse-int` | 無い |
| 4 | F# | [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の推論。幅は、型が分からないと選べない |
| 5 | Scala 3 | Scala 3 の型の推論（[ADR 0305](0305-infer-types-in-the-scala-frontend.md)） |

段 4 と 5 で型が分からない所は、幅を推測せず、推論の ADR が決めたとおりに止める。

### 8. 文書

[仕様](../specifications.md)の各言語の節に、幅、除算、添字、変換の決まりを書く。
OCaml の `int` と、接尾辞の無いリテラルを 64 ビットとする文は、63 ビットに直す。

この ADR を採択するときは、置き換える部分を元の ADR のステータスに `replace` として記録する。
0081 では `Sys.int_size` の値、0085 では「実装しないこと」の `FromInteger` の辞書の呼び出しである。

## 実装しないこと

- IR の演算の意味を変えること。
- `checked` の演算（F# の `Checked`、Scala 3 の `Math.addExact`）。
- F# の `decimal`、Scala 3 の `BigDecimal`。
- Idris 2 の `FromDouble` と `FromChar` の、利用者の実装。
- Koka の負の添字を失敗させること。Koka 3.2.9 にも決まった結果が無い。
- Koka の捕まえない例外の文面。[ADR 0234](0234-report-runtime-failures-from-language-executables.md) が扱う。
- Koka の `parse-float64`。今はコンパイルの誤りになり、黙って誤らない。
- Koka の `3.0e30.int` の桁。Koka 3.2.9 は `2999999999999999778180000000000`、mimoid は正確な値の `2999999999999999778178897805312` を出す。
- 調べる分岐を減らす最適化。遅くなった量は記録し、別に扱う。

## 不変条件

- `I1`: 幅のある整数の計算の結果は、いつも型の範囲に入り、基準の処理系と同じ値になる。
- `I2`: 上限の無い整数の計算は、64 ビットを超えても正確である。
- `I3`: OCaml、F#、Scala 3、Idris 2 の 0 での除算と範囲外の添字は、1 節の表のとおりに失敗し、代わりの値で続かない。
- `I4`: 数として読めない文字列は、5 節の表のとおりに失敗する。
- `I5`: `Num a =>` の関数は、呼ぶ所の型の計算をする。
- `I6`: IR とバックエンドの演算の意味は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| OCaml の `max_int + 1` | `-4611686018427387904` | `I1` |
| OCaml の `(-1) lsr 1`、Scala 3 の `-1 >>> 1` | `4611686018427387903`、`2147483647` | `I1` |
| F# の `1 <<< 32`、Scala 3 の `1 << 32` | `1` | `I1` |
| Idris 2 の `the Bits64 0 - 1` | `18446744073709551615` | `I1` |
| Scala 3 の `Int.MinValue / -1`、F# の `-128y / -1y` | `-2147483648`、`-128` | `I1` |
| F# の `(-2147483647 - 1) / -1` | 例外 `OverflowException` | `I1` |
| F# の `sbyte 300.0`、Scala 3 の `3e10.toShort` | `44`、`-1` | `I1` |
| OCaml の `0x7fffffffffffffff` | `-1` | `I1` |
| Idris 2 の `the Integer 9223372036854775807 + 1` | `9223372036854775808` | `I2` |
| `2` の 100 乗（F#、Scala 3、Idris 2） | `1267650600228229401496703205376` | `I2` |
| OCaml の `try 7 / 0 with Division_by_zero -> 1` | `1` | `I3` |
| 使わない `7 / 0`（OCaml、F#、Scala 3） | 例外になる | `I3` |
| OCaml の `a.(Array.length a)`、`a.(-1) <- 0` | 例外 `Invalid_argument` | `I3` |
| 長さ 0 の配列の添字 `0` | 例外 | `I3` |
| `int_of_string "4611686018427387903"` と、それに 1 を足した文字列 | 値と、例外 | `I1`, `I4` |
| F# の `int "-2147483648"` と `int "-2147483649"` | 値と、例外 | `I1`, `I4` |
| Scala 3 の `"".toInt`、`"-".toInt` | 例外 | `I4` |
| Idris 2 の `twice (the Double 1.5)`、`twice 4` | `3.0`、`8` | `I5` |
| Idris 2 の `MkV 1 2 + 5` | `V6,7` | `I5` |

## 受けいれ条件

- `A1`: 「調査した事項」の表の全ての式と、不変条件の表の式が、ネイティブと wasm で正しい結果になる。段に分けて入れるときは、段ごとに、その言語の式で確かめる。
- `A2`: 五つの言語の今あるテストが通る。今の誤った値を期待しているテストは、基準の処理系の出力に直し、直したものを PR に書く。
- `A3`: 各言語の人気ライブラリで、コンパイルできるファイルが減らない。

`A3` は、変更の前と後のコンパイラーで、同じファイルを一つずつコンパイルして比べる。

## テスト設計

各言語の `languages/<言語>/tests/adr0312.rs` に置く。
名前は、`adr0312_i1_integers_wrap_at_their_width` のように、不変条件の番号と内容で付ける。

| 不変条件 | 言語 | 確かめること |
| --- | --- | --- |
| `I1` | OCaml、F#、Scala 3、Idris 2 | 型ごとの最大値と最小値の、足し算、引き算、掛け算、単項のマイナス、シフト、変換 |
| `I2` | F#、Scala 3、Idris 2 | 64 ビットの境の前後と、100 桁の計算。負の数の商と余り |
| `I3` | OCaml、F#、Scala 3、Idris 2 | 捕まえた例外の文面と、捕まえないときの終わりかた。最適化の有りと無しで動かす |
| `I4` | 全て | 5 節の書式の境界。空の文字列、符号だけの文字列、範囲の端 |
| `I5` | Idris 2 | `Int`、`Integer`、`Double`、利用者の型で同じ関数を呼ぶ |

`I6` は、`crates/` を変えないことで満たす。

## トレードオフ

### 例外と停止を作る場所

| 案 | 利点 | 欠点 |
| --- | --- | --- |
| A: フロントエンドで調べる（この案） | IR を変えない。言語ごとの例外を投げられる | 言語の数だけ書く。分岐が増える |
| B: IR に、失敗する除算と添字を足す | 分岐をバックエンドでまとめられる | 例外の形は言語で違い、IR が言語を知ることになる。0170 の分担に反する |
| C: 範囲外の `ArrayGet` で止める | 一か所の変更で済む | 捕まえられる例外にならない。0021 と、`0` を期待する今のプログラムが変わる |

案 A を選ぶ。
共通の意味は、どの言語の部品にも使えるので変えない。

### OCaml の `int` の幅

| 案 | 利点 | 欠点 |
| --- | --- | --- |
| A: 63 ビットに切る（この案） | 溢れる計算、`max_int`、ハッシュの値が OCaml と同じになる | 足し算、引き算、掛け算のたびに、シフトが二つ増える。0081 と仕様の決まりを変える |
| B: 64 ビットのままにする | 速い。今の仕様のまま | 溢れる計算が、文面も無しに違う値になる |

案 A を選ぶ。
ハッシュや乱数は、溢れを使うプログラムが多い（推測）。
違いは黙って現れるので、速さより正しさを取る。

### Idris 2 の型の変数の計算

| 案 | `twice 4` | `twice (the Double 1.5)` | 費用 |
| --- | --- | --- | --- |
| A: 辞書を渡す（この案） | 正しい | 正しい | 組み込みの実装と、リテラルの `fromInteger` |
| B: 関数の中の計算を誤りにする（作業中の枝） | コンパイルできない | コンパイルできない | 無い |
| C: 整数でない型で呼ぶ所だけ誤りにする | 正しい | コンパイルできない | 制約を覚え、呼ぶ所で型を調べる |

案 A を選ぶ。
案 C は、辞書を渡す仕組みの半分を作ることになり、利用者の `Num` の実装を使えない。
案 A の実装までは案 B にする。
人気ライブラリの 4 ファイルごとに 1 つを取った 422 ファイルのうち、今コンパイルできる 47 ファイルには、型の変数の計算で拒まれるものは無かった。

## 参考文献

- [ADR 0170](0170-report-numeric-failures.md): 部品の意味と、言語ごとの整数の挙動の調査。
- [ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md): 正確な整数。
- `idris-lang/Idris2` の `cecc1d5d9d` の `libs/prelude/Prelude/Num.idr`: 数のインターフェースと組み込みの実装。
- `dotnet/fsharp` の `775aac5` の `src/FSharp.Core/prim-types.fs:2635-2663`: `int` と `int64` の文字列の書式。
- `ocaml/ocaml` の `fa9d197` の `stdlib/stdlib.ml:110-111`: `max_int` と `min_int` の定義。
