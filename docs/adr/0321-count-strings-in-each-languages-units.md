# ADR 0321: 文字列の長さと添字を、言語ごとの単位で数える

Status: accepted-pending {"depends":["docs/adr/0303-infer-types-in-the-fsharp-frontend.md","docs/adr/0305-infer-types-in-the-scala-frontend.md","docs/adr/0312-follow-each-languages-numbers-and-bounds.md","docs/adr/0313-read-every-string-escape-and-format.md"]}

## 文脈

文字列の長さと添字の単位は、言語で違う。
mimoid の F#、Scala 3、Idris 2 のフロントエンドは、どれも UTF-8 のバイトで数える。
`"é".length` は、三つの言語の処理系では `1` だが、mimoid では `2` になる。
コンパイルは成功し、文面も出ない。

添字も同じである。
`"aé😀b"` の二つめの文字の番号は `233` だが、mimoid は UTF-8 の一バイトめの `195` を返す。
そのバイトを一つの文字として書き出すと、`Ã` になる。
F# の `String.map (fun c -> c) "aé"` は、`aé` でなく `aÃ©` を返す。

ASCII だけの文字列では、どの単位でも結果が同じなので、今のテストはこの誤りを見つけない。
日本語を読むプログラムは、必ず当たる。

[ADR 0313](0313-read-every-string-escape-and-format.md) は、リテラルの読みかただけを決め、長さの単位を残した。
この ADR は、五つの言語の単位と、F# と Scala 3 の文字列の持ちかたを決める。

## 調査した事項

調査は 2026-12-25 に、macOS の aarch64 で行った。
正しい結果は、.NET SDK 8.0.428、Scala 3.5.0（Java 14.0.2）、Idris 2 0.8.0、Koka 3.2.9、OCaml 5.5.2 で、同じ式を動かした出力である。
今の結果は、main の `92862c7d` から作った `mimoid-*` で、ネイティブの実行ファイルを動かした出力である。
行番号も、`92862c7d` のものである。

表の `s` は `"aé😀b"` である。
UTF-8 で 8 バイト、UTF-16 で 5 単位、符号位置で 4 個になる。
`😀` は、UTF-16 では `55357` と `56832` の二つの単位（代理対）で表す。

### 言語ごとの単位

| 言語 | 長さと添字の単位 | `s` の長さ | 今の長さ | 今の単位は正しいか |
| --- | --- | --- | --- | --- |
| F# | UTF-16 の単位 | `5` | `8` | 誤り |
| Scala 3 | UTF-16 の単位 | `5` | `8` | 誤り |
| Idris 2 | 符号位置 | `4` | `8` | 誤り |
| Koka | 符号位置 | `4` | `4` | 正しい |
| OCaml | バイト | `8` | `8` | 正しい |

Koka は 30 の式、OCaml は 29 の式を比べた。
長さ、添字、部分文字列、検索の位置、逆順、大文字と小文字のうち、動いたものは全て処理系と同じだった。

違ったのは次の五つで、どれも単位の誤りではない。

- Koka の `find-last`、`replace-all`、`split` は、下ろしかたの無い `extern` なので、文面を出して止まる。
- OCaml の `compare "😀" "｡"` は、符号が逆になる。[ADR 0286](0286-compare-ocaml-values-by-structure.md) の範囲である。
- OCaml の `sprintf "%4s"` は、書式を読まない。[ADR 0256](0256-follow-ocaml-printf-formats.md) の範囲である。

### F#

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `s.Length`、`String.length s` | `5` | `8` |
| `int s.[1]`、`s.[2]`、`s.[3]`、`s.[4]` | `233`、`55357`、`56832`、`98` | `195`、`169`、`240`、`159` |
| `s.[1..1]`、`s.[4..]` | `é`、`b` | 異常終了 |
| `Seq.length s` | `5` | `0` |
| `(string 'é').Length` | `1` | `3` |
| `String.map (fun c -> c) s` | `aé😀b` | 一バイトずつを文字にした列 |
| `if "😀" < "｡" then 1 else 0` | `1` | `1` |
| `if "b" < "a" then 1 else 0` | `0` | `1` |
| `s.Substring(2, 1).Length` | `1` | コンパイルの誤り |
| `s.Substring(2, 1) + s.Substring(3, 1)` | `😀` | コンパイルの誤り |
| `s.IndexOf("b")` | `4` | コンパイルの誤り |
| `s.ToUpper()`、`"ß".ToUpper()`、`"ÀÉ".ToLower()` | `AÉ😀B`、`ß`、`àé` | コンパイルの誤り |

`Substring` などのメソッドは、今は一つも無い。
どれも `unresolved name` のエラーになり、黙って誤らない。

### Scala 3

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `s.length` | `5` | `8` |
| `s.charAt(2).toInt`、`s.charAt(4).toInt` | `55357`、`98` | `169`、`159` |
| `s(1).toInt`、`s.substring(1, 2)`、`s.indexOf("b")` | `233`、`é`、`4` | どれも `7097840825440781153` |
| `s.size`、`s.take(2)` | `5`、`aé` | `0` |
| `s.substring(2, 3).length` | `1` | `8` |
| `'é'.toString.length` | `1` | `3` |
| `s.toUpperCase`、`"ß".toUpperCase` | `AÉ😀B`、`SS` | 大きな整数 |
| `'é'.toUpper.toInt` | `201` | `233` |
| `"éb".reverse` | `bé` | `6465987` |
| `s.reverse.length`、`s.toList.length` | `5`、`5` | 異常終了 |
| `if "b" < "a" then 1 else 0` | `0` | `1` |
| `s.hashCode` | `151482807` | 大きな整数 |

大きな整数は、文字列の値の表現をそのまま読んだものである。
知らないメソッドが受け手を返すことが原因で、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節がコンパイルのエラーにする。

### Idris 2

| 式 | 正しい結果 | 今の結果 |
| --- | --- | --- |
| `length s` | `4` | `8` |
| `ord (strIndex "aé" 1)` | `233` | `195` |
| `reverse "éb"` | `bé` | `éb` |
| `prim__strLength s` | `4` | `0` |
| `substr 2 1 s`、`strSubstr 2 1 s` | `😀` | コンパイルの誤り |
| `toUpper s`、`toUpper "ß"`、`toLower "ÀÉ"` | `Aé😀B`、`ß`、`ÀÉ` | コンパイルの誤り |
| `ord (chr 55357)`、`ord (chr 1114112)` | `0`、`0` | コンパイルの誤り |
| `if "😀" < "｡" then 1 else 0` | `0` | `0` |

`reverse` は、引数をそのまま返す（`languages/idris2/src/lower.rs:2205`）。
Idris 2 の大文字と小文字は、ASCII の文字だけを変える。

### 代理対の片方

F# と Scala 3 では、代理対の片方だけを持つ文字列が作れる。
`s.Substring(2, 1)` の長さは `1` で、もう片方とつなぐと、元の `😀` に戻る。

書き出すと、片方だけの単位は別の文字に変わる。

| 動き | F#（.NET） | Scala 3（Java） |
| --- | --- | --- |
| 片方だけを書き出す | U+FFFD | `?` |
| 上位と下位を、続く二回の出力で書き出す | `😀` | `😀` |
| `reverse` | 関数が無い。`Array.rev` は単位ごとに逆にし、代理対を壊す | 代理対の順を保つ |

二行めは、出力の側が、書き終えていない上位の単位を覚えているからである。

Idris 2 の `Char` は符号位置で、代理対の番号から作ると、番号 `0` の文字になる。
Koka の `char` は代理対の番号も持てる。mimoid も同じ結果になる。

### 比較の順

F# と Scala 3 の文字列の `<` は、UTF-16 の単位の番号で比べる。
Idris 2 と Koka は、符号位置で比べる。
二つの順は、`😀`（U+1F600）と `｡`（U+FF61）のように、代理対と U+E000 から U+FFFF の文字を比べるときに逆になる。
UTF-8 のバイトの順は、符号位置の順と同じである。

### 大文字と小文字

F# と Scala 3 は、ASCII でない文字も変える。
対応の広さは違う。

| 式 | F# | Scala 3 |
| --- | --- | --- |
| `é` の大文字 | `É` | `É` |
| `ß` の大文字 | `ß` | 文字列は `SS`、`"aß".map(_.toUpper)` は `Aß` |
| `ŉ` の大文字 | `ŉ` | 文字列は二文字の `ʼN` |
| `ΑΣ` の小文字 | `ασ` | `ας` |
| `İ` の小文字の長さ | `1` | `2` |
| `𐐨`（U+10428）の大文字の番号 | `66560` | `66560` |
| U+A7D1 の大文字の番号 | `42960`（変わる） | `42961`（変わらない） |

F# は、一文字を一文字に変える。
Scala 3 の文字列のメソッドは、文字の数が変わる対応と、語の終わりの `Σ` の対応も使う。
U+A7D1 の違いは、実行環境の Unicode の版による。

### .NET の文化による違い

.NET の文字列のメソッドの一部は、文化の設定で結果が変わる。
次の表の左は macOS の既定の設定、右は .NET が持つ「不変グローバリゼーション」の設定（`DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1`）での結果である。

| 式 | 既定 | 不変 |
| --- | --- | --- |
| `"e\u0301".IndexOf("é")` | `0` | `-1` |
| `"ab\u00ADc".IndexOf("bc")` | `1` | `-1` |
| `"ab".IndexOf("\000")` | `0` | `-1` |
| `"e\u0301x".StartsWith("e")` | 偽 | 真 |
| `"😀".IndexOf("😀".Substring(1, 1))` | `-1` | `1` |
| `String.Compare("a", "B")` の符号 | `-1` | `1` |

`Contains`、`Replace`、文字を渡す `IndexOf`、F# の `compare` は、二つの設定で同じ結果になった。
「F#」の節の表と、同じプログラムで動かしたほかの式も、二つの設定で同じだった。

### 今の持ちかたと速さ

五つの言語の文字列は、中間表現では UTF-8 のバイトの列である。
`StrLen` はバイトの数を、`StrByteAt` は一つのバイトを、どちらも一定の時間で返す。

UTF-8 のまま UTF-16 の単位で数えるには、前から読む必要がある。
費用を見るため、単位の数と位置を前から数える関数を OCaml で書き、`mimoid-ocaml` で動かした。
`while i < s.length` の形で、ASCII だけの文字列の全ての文字を一つずつ読むプログラムである。
値は、三回のうち二回め以降の `user` の時間である。

| 持ちかた | 文字の数 | 時間 |
| --- | --- | --- |
| UTF-8 を前から数える | 10,000 | 0.29 秒 |
| UTF-8 を前から数える | 20,000 | 1.17 から 1.18 秒 |
| 一単位を 2 バイトで持つ | 100,000 | 0.01 秒未満 |

前から数えると、時間は文字の数の二乗で増える。
100,000 文字では、約 30 秒になる（二乗で増えるとした推測）。
添字で文字を読む形は、F# と Scala 3 の字句解析で多い（推測）。

## 実装すること

### 1. 単位

| 言語 | 長さ、添字、部分文字列、検索の位置 | 文字の型 |
| --- | --- | --- |
| F#、Scala 3 | UTF-16 の単位 | `0` から `65535` の番号。代理対の片方も持つ |
| Idris 2 | 符号位置 | Unicode のスカラー値 |
| Koka、OCaml | 変えない | 変えない |

### 2. F# と Scala 3 の文字列の持ちかた

F# と Scala 3 の文字列を、UTF-16 の単位を 2 バイトずつ、下の桁を先に並べたバイトの列で持つ。
バイトの列には、今の文字列の値と `Bytes*` の演算を使い、中間表現とバックエンドを変えない。

| 操作 | 作りかた |
| --- | --- |
| 長さ | `StrLen` の半分 |
| 添字 | `StrByteAt` を二回 |
| 部分文字列 | `StrSlice` の位置と長さを二倍にする |
| つなぐ、等しいか | `Append` と `StrEq` のまま |
| 大小 | 単位を前から比べる |

代理対の片方も、そのまま持てる。
切り出した片方どうしをつなぐと、手を加えずに元の文字に戻る。
値のヘッダーの印は文字列のままなので、値の種類を印で見分ける [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) は、変わらない。

言語の中の文字列は、型が分かるかどうかによらず、全てこの形にする。
UTF-8 と混ざる所を作らないためである。

### 3. UTF-8 との境

形を変えるのは、次の境だけにする。
変える関数は `languages/common/src/utf16.rs` に置き、F# と Scala 3 が共に使う。

| 境 | 向き | 扱い |
| --- | --- | --- |
| 文字列のリテラル | UTF-16 にする | ASCII だけなら、`"ab"` を `"a\0b\0"` の `StrLit` にする。ほかは、`StrLit` を動かしたときに変える |
| 代理対の片方を含むリテラル | UTF-16 にする | バイトを一つずつ書く式で作る |
| `IntToStr`、浮動小数点数の書式、`CharToStr` など、文字列を作る共通の部品 | UTF-16 にする | 部品の結果をすぐに変える |
| 標準出力と標準エラー出力 | UTF-8 にする | 4 節 |
| 標準入力など、外から読む文字列 | UTF-16 にする | 読んだ後に変える |
| 捕まえない例外の文面 | UTF-8 にする | 入口の関数で捕まえ、変えてから投げ直す |
| `--export` で公開する関数の引数と結果 | 両方 | 外から見た文字列は UTF-8 のままにする。型が分からず、変えるかどうかを決められない関数は、公開をコンパイルのエラーにする |

`StrLit` の `"a\0b\0"` は UTF-8 としても正しいので、中間表現を変えずに書ける。

### 4. 代理対の片方の出力

書き出すときは、代理対を一つの文字にまとめる。
片方だけの単位は、F# では U+FFFD に、Scala 3 では `?` に変える。

出力の終わりが上位の単位なら、書かずに覚え、同じ出力先への次の出力の始めにつなぐ。
次の始めが下位の単位でなければ、上の置き換えをする。
プログラムが終わるときに残った単位は、どちらの言語でも書かない。処理系も、何も書かずに終わる。

### 5. Idris 2

Idris 2 の文字列は、UTF-8 のままにする。
長さ、添字、部分文字列は、符号位置を前から数える。
Koka の `for_chars` と `utf8_decode`（`languages/koka/src/externs.rs:346-420`）を `languages/common` に移し、共に使う。

次の関数を、この単位で動かす。

- 直す関数: `length`、`prim__strLength`、`strIndex`、`prim__strHead`、`unpack`、`reverse`。
- 足す関数: `strHead`、`strTail`、`strCons`、`strSubstr`、`substr`、`pack`、`fastPack`、`fastUnpack`、`singleton`、`toUpper`、`toLower`、`ord`、`chr`。

`chr` と、整数から `Char` への `cast` は、スカラー値でない番号を `0` の文字にする。

`length` と `reverse` は、リストにも同じ名前の関数がある。
引数の型で選び、型が決まらなければコンパイルのエラーにする。

Idris 2 の処理系は、添字を一定の時間で読む。
mimoid では、`strIndex` を繰り返す形が、文字の数の二乗の時間になる。
Idris 2 では `unpack` でリストにする形が多い（推測）ので、速くするのは、測ってから別に決める。

### 6. F# と Scala 3 のメソッド

段 4 で、次のメソッドを足す。

| 言語 | メソッド |
| --- | --- |
| F# | `Substring`、`IndexOf`、`LastIndexOf`、`Contains`、`StartsWith`、`EndsWith`、`Replace`、`Split`、`Remove`、`Insert`、`PadLeft`、`PadRight`、`Trim`、`ToUpper`、`ToLower`、`ToUpperInvariant`、`ToLowerInvariant`、`ToCharArray`、`System.String(char[])`、`String.CompareOrdinal`、`String.Compare`、`System.Char.ToUpper`、`System.Char.ToLower` |
| Scala 3 | `apply`、`size`、`substring`、`indexOf`、`lastIndexOf`、`contains`、`startsWith`、`endsWith`、`replace`、`split`（文字の区切り）、`take`、`drop`、`slice`、`head`、`last`、`tail`、`init`、`reverse`、`toList`、`map`、`filter`、`count`、`compareTo`、`codePointAt`、`codePointCount`、`toUpperCase`、`toLowerCase`、`capitalize`、`trim`、`hashCode`、`Char` の `toUpper` と `toLower` |

F# のソース `FSharpCore.fs` と、Scala 3 の埋め込みのソースに、単位の関数だけを使って書く。
表に無いメソッドは、コンパイルのエラーのままにする。

Scala 3 の `reverse` は、逆にした後で、下位、上位の順に並んだ単位を入れ替え、代理対の順を保つ。
F# の `Array.rev` は、単位の順のまま逆にする。

#### 文化による違い

F# の文字列のメソッドは、.NET の「不変グローバリゼーション」の結果に合わせる。
検索と比較は、UTF-16 の単位の番号だけで決まる。

既定の設定に合わせるには、文化ごとの照合の表が要り、結果も OS と利用者の設定で変わる。
不変の設定は .NET が正式に持つ動きで、どの環境でも同じ結果になる。
既定の設定と結果が違う式は、「.NET の文化による違い」の表のとおり、コンパイルできて値が変わる。
この違いは、[仕様](../specifications.md)に書く。

#### 大文字と小文字の表

表は、Unicode 15.0 の `UnicodeData.txt` と `SpecialCasing.txt` から作り、作るスクリプトを `scripts/` に置く。
F# と、Scala 3 の `Char` のメソッドは、一文字を一文字に変える対応だけを使う。
Scala 3 の `toUpperCase` と `toLowerCase` は、`SpecialCasing.txt` の、言語によらない対応も使う。
`"ß".toUpperCase` は `SS` に、語の終わりの `Σ` の小文字は `ς` になる。

Unicode 15.0 は、Java 21 の版である [^java21]。
.NET 8 も同じ版である（推測）。
版の違いと、`İ` のように .NET が変えない文字があるので、作った表を、全てのスカラー値で .NET 8 の不変の設定と比べる。
違う文字は、.NET の結果に合わせる。

### 7. ほかの ADR との境

| ADR | その ADR が決めること | この ADR が決めること |
| --- | --- | --- |
| [0312](0312-follow-each-languages-numbers-and-bounds.md) | 範囲外の添字で、どの例外を投げるか | 範囲を、1 節の単位の長さで調べること。F# の `"ab".[1..9]` と Scala 3 の `slice` は、例外にせず、範囲を文字列に丸める |
| [0313](0313-read-every-string-escape-and-format.md) | リテラルの逃がしを、どの番号に読むか | 番号の列を、どう持つか |
| [0303](0303-infer-types-in-the-fsharp-frontend.md)、[0305](0305-infer-types-in-the-scala-frontend.md) | 文字列の比較を選ぶこと | 比較の順を、UTF-16 の単位の番号にすること |
| [0317](0317-lower-fsharp-ranges-use-and-type-tests.md) | `for c in s` を UTF-16 の単位で回すこと | `s.[i]` と `Length` を、同じ単位にすること |

0313 の 1 節は、代理対の片方だけのリテラルを、Scala 3 の文字列ではコンパイルのエラーにする。
理由は、UTF-8 の文字列がそれを持てないことだった。
2 節の持ちかたでは持てるので、段 3 で、その行を処理系のとおり受け付けるほうに置き換える。
F# の文字列のリテラルは、.NET と同じく、0313 のとおり U+FFFD のままにする。
文字のリテラルと、Koka、OCaml、Idris 2 の代理対のリテラルも、0313 のとおりのままにする。

### 8. 段の分けかた

| 段 | 内容 | 待つもの |
| --- | --- | --- |
| 1 | 5 節の Idris 2 | 無い |
| 2 | 2 節から 4 節を、F# の今ある関数と、範囲の添字 `s.[a..b]` に当てる | 0303 の段 2。代理対の片方のリテラルだけは、0313 の 1 節の後にする |
| 3 | 2 節から 4 節を、Scala 3 の `length`、`charAt`、出力、`+` に当てる | 0305 の段 1 と段 3。知らないメソッドを止めた後にする |
| 4 | 6 節のメソッドと表 | 0303 の段 2、0305 の段 4。受け手の型が要る |

段 2 と段 3 は、それぞれ一度に入れる。
一つの言語の中に UTF-8 と UTF-16 の文字列が混ざると、ASCII だけのプログラムも誤るからである。
大小の比較は、0303 の段 2 と 0305 の段 1 が、UTF-8 の文字列のまま、UTF-16 の単位の順に先に直す。
段 2 と段 3 は、その比べかたを、2 節の、単位を前から比べる関数に置き換える。
Scala 3 の、型を推論しないと文字列と分からない値は、0305 の段 4 で同じ関数を選ぶ。

### 9. 文書

[仕様](../specifications.md)の五つの言語の節に、単位と、F# と Scala 3 の持ちかたを書く。

## 実装しないこと

- Koka と OCaml の文字列。今の単位が正しい。
- Koka の、下ろしかたの無い `extern`（`find-last`、`replace-all`、`split`）。
- Haskell の `String` と `Text`。
- 文字の分類（`System.Char.IsLetter`、Scala 3 の `isLetter`）。F# はコンパイルのエラーで、Scala 3 は 0305 が決める。
- 文化を指定する比較と変換（`StringComparison`、`CultureInfo`、`Locale`）。コンパイルのエラーのままにする。
- .NET の `GetHashCode`。起動するたびに値が変わり、決まった結果が無い。
- 正規化（`Normalize`）と、書記素での分割。

## 不変条件

- `I1`: 長さ、添字、部分文字列、検索の位置は、その言語の処理系と同じ単位で数える。
- `I2`: F# と Scala 3 の文字列は、代理対の片方を失わない。切ってつなぐと、元の文字列に等しい。
- `I3`: F# と Scala 3 の文字列は、境の外では必ず UTF-8 で、中では必ず UTF-16 である。
- `I4`: 文字列の大小は、F# と Scala 3 では UTF-16 の単位の順、Idris 2 では符号位置の順である。
- `I5`: 片方だけの単位の出力は、F# では U+FFFD、Scala 3 では `?` になる。続く二回の出力に分かれた代理対は、一つの文字になる。
- `I6`: 大文字と小文字は、6 節の表のとおりになる。Idris 2 は ASCII だけを変える。

| 入力 | 期待 | 不変条件 | 段 |
| --- | --- | --- | --- |
| 「Idris 2」の節の表の全ての行 | 正しい結果の列 | `I1`、`I4`、`I6` | 1 |
| Idris 2 の `length [1, 2, 3]`、`reverse [1, 2, 3]` | `3`、`[3, 2, 1]` | `I1` | 1 |
| 「F#」の節の表のうち、`Substring` より上の行 | 正しい結果の列 | `I1`、`I4` | 2 |
| F# の `printfn "%c%c" s.[2] s.[3]`、`printfn "%c" s.[2]` | `😀`、U+FFFD | `I5` | 2 |
| F# の `"\ud83d"` の長さ | `1` | `I2` | 2 |
| 空の文字列と、ASCII だけの文字列の出力 | 変わらない | `I3` | 2、3 |
| 捕まえない `failwith "é"` の文面 | `é` を UTF-8 で書く | `I3` | 2 |
| `string` を受けて返す関数を `--export` で公開し、`é` を渡す | UTF-8 の `é` | `I3` | 2 |
| Scala 3 の `s.length`、`charAt`、`<` の行 | 正しい結果の列 | `I1`、`I4` | 3 |
| Scala 3 の `print(s.charAt(2)); println(s.charAt(3))`、`println(s.charAt(2))` | `😀`、`?` | `I5` | 3 |
| 「F#」と「Scala 3」の節の表の残りの行 | 正しい結果の列 | `I1`、`I2`、`I6` | 4 |
| 「大文字と小文字」の節の表 | 表のとおり。Scala 3 の U+A7D1 は、Java 21 と同じ `42960` | `I6` | 4 |
| 「.NET の文化による違い」の表 | 不変の列 | `I1` | 4 |
| `"x" + s.substring(2, 3) + s.substring(3, 4) == "x😀"` | 真 | `I2` | 4 |

## 受けいれ条件

- `A1`: 段ごとに、境界の表の行が、ネイティブと wasm で処理系と同じになる。
- `A2`: 五つの言語の今のテストが通る。バイトの数を正しいとしていたテストは、理由を書いて直す。
- `A3`: 100,000 文字の ASCII の文字列を `while` と添字で読む時間が、F# と Scala 3 で、文字の数に比例する。10,000 文字の時間と比べて記録する。

出力の多いプログラムの時間とメモリーは、前の版と比べて記録するが、合否にしない。

## テスト設計

| ファイル | テスト |
| --- | --- |
| `languages/idris2/tests/adr0321.rs` | `adr0321_i1_idris_counts_code_points`、`adr0321_i4_idris_orders_code_points`、`adr0321_i6_idris_changes_only_ascii_case` |
| `languages/fsharp/tests/adr0321.rs` | `adr0321_i1_fsharp_counts_utf16_units`、`adr0321_i2_fsharp_keeps_lone_surrogates`、`adr0321_i3_fsharp_converts_at_the_boundaries`、`adr0321_i4_fsharp_orders_utf16_units`、`adr0321_i5_fsharp_joins_surrogates_between_writes`、`adr0321_i6_fsharp_maps_single_characters` |
| `languages/scala3/tests/adr0321.rs` | F# と同じ不変条件ごとの六つ |
| `languages/common` の単体テスト | 全てのスカラー値を UTF-8 から UTF-16 に変えて戻し、元に等しいこと |

期待値は、処理系の出力から取る。
表の `s` のほかに、`日本語` のような、代理対を含まない文字列も入れる。
バイトで数える誤りと、代理対の誤りを、別々に見分けるためである。

## トレードオフ

### F# と Scala 3 の文字列の持ちかた

| 案 | 添字の時間 | 代理対の片方 | 変える所 | 悪い点 |
| --- | --- | --- | --- | --- |
| A: UTF-16 で持つ（この案） | 一定 | そのまま持てる | F# と Scala 3 のフロントエンド | 境で必ず変える。ASCII の文字列のメモリーが二倍になる |
| B: UTF-8 のまま、前から数える | 文字の数に比例 | 正しくない UTF-8 で持ち、つなぐたびに直す | 同じ | 添字の繰り返しが、文字の数の二乗の時間になる |
| C: UTF-8 のまま、単位の数を文字列の値に覚える | ASCII だけなら一定。ほかは比例 | 案 B と同じ | 五つのフロントエンドの外に、全てのバックエンド | 一文字でも ASCII でなければ、案 B に戻る |

案 A を選ぶ。
案 B と案 C は、日本語を含むソースを添字で読むと、実用にならない時間になる。

案 A で境の変換を忘れると、ASCII だけの出力にも番号 `0` の文字が混ざる。
今のテストの全てが見つけるので、日本語でだけ誤る案 B より、誤りが隠れにくい。

### Idris 2 の文字列も、一文字を一定の幅で持つ案

`strIndex` が一定の時間になる。
しかし、ASCII の文字列のメモリーが四倍になり、境の変換も要る。
添字を繰り返すプログラムがどれだけあるかを、まだ調べていない。
単位を正しくすることを先にする。

### F# を、.NET の既定の文化に合わせる案

macOS で動かした .NET と、全て同じ結果になる。
しかし、照合の表を実行ファイルに入れることになり、`LANG` を変えると結果も変わる。
表にある違いのうち、普通のプログラムで現れやすいのは、合成済みでない `é` の検索と、`String.Compare` の大小である（推測）。
F# の `compare` と `<` は、どちらの設定でも変わらない。

### 代理対の片方を、切り出したときに止める案

0313 のリテラルと同じ扱いになる。
しかし、`s.Substring(2, 1)` は処理系では正しく動き、文字を一つずつ読んでつなぐプログラムは、`😀` で必ず片方を持つ。
正しいプログラムを止めるので、選ばない。

## 参考文献

- [ADR 0313: 文字列の逃がしと書式](0313-read-every-string-escape-and-format.md): リテラルの代理対の扱い。
- `dotnet/fsharp` の `775aac5` の `src/FSharp.Core/prim-types.fs:1330`: 文字列の比較に `String.CompareOrdinal` を使う。
- `idris-lang/Idris2` の `cecc1d5d9d` の `src/Compiler/Scheme/Common.idr:168-173`: `strIndex` と `reverse` を、Scheme の文字列の関数にする。
- 同じ版の `libs/prelude/Prelude/Types.idr:954-958`: `toUpper` は、`isLower` の文字の番号から 32 を引く。
- `koka-lang/koka` の `a73c1c10` の `kklib/src/string.c:75-110`: `count` は、UTF-8 の続きのバイトを除いて数える。

[^java21]: Oracle, "Class Character", Java SE 21 API: "Character information is based on the Unicode Standard, version 15.0." <https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/Character.html>（2026-12-25 に確認）
