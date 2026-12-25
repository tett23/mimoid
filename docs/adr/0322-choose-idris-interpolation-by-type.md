# ADR 0322: Idris 2 の文字列に埋め込む値を `Interpolation` の実装で文字列にし、Scala 3 の知らない補間を止める

Status: accepted-pending {"depends":["docs/adr/0305-infer-types-in-the-scala-frontend.md","docs/adr/0307-reject-unsupported-expressions-and-patterns.md","docs/adr/0313-read-every-string-escape-and-format.md"]}

## 文脈

Idris 2 の `"x\{e}y"` は、式 `e` の値を文字列に埋め込む。
値は、型ごとの `Interpolation` の実装で文字列になる。
main の `mimoid-idris2` は、`\{e}` を `{e}` という文字にし、`"""` で囲んだ文字列に、引用符と字下げを残す。
コンパイルは成功し、文面は出ない。

PR 275（枝 `fix/idris2-remaining-values`）が、この誤りの多くを直す。
`"""` の文字列を処理系と同じに読み、`String` の値を埋め込む。
`String` でない値と、型が決まらない値は、代わりの値を作らずに止める。
処理系と同じにするだけなので、そこまでは新しい決まりが要らない。

残るのは、`String` でない値の埋め込みである。
利用者が `Interpolation` の実装を書いた型、数、制約 `Interpolation a =>` のある型の変数は、処理系では埋め込める。
これには、実装を選ぶ決まりが要る。
この ADR は、その決まりを決める。

[ADR 0313](0313-read-every-string-escape-and-format.md) は、逃がしと書式を受け持ち、値の埋め込みをこの ADR に任せる。

ほかの四つの言語の同じ種類の形も、処理系と比べた。
ほかの ADR が受け持たない抜けは、Scala 3 の二つだった。
この二つも、この ADR で決める。

## 調査した事項

調査は 2026-12-25 に、macOS の aarch64 で行った。
今の結果は、main の `25278fe5` に PR 271（枝 `fix/literal-escapes`）の変更を足したビルドの、ネイティブの出力である。
Idris 2 の埋め込みと `"""` の行だけは、PR 275 を PR 271 に載せたコミット `4901793a` のソースを読んだもので、動かしていない。
Koka の行の、直した後の動きも、動かしていない。
正しい結果は、Idris 2 0.8.0、Scala 3.5.0、.NET SDK 8.0.428、Koka 3.2.9、OCaml `5.7.0+dev0-2026-10-06` の出力である。

### 五つの言語の文字列の形

| 言語 | 形 | 今の結果 | 受け持ち |
| --- | --- | --- | --- |
| Idris 2 | `"…\{e}…"` | `String` の値は正しい。ほかの値は止まる | この ADR |
| Idris 2 | `"""…"""` | 正しい | PR 275 で直した |
| Idris 2 | `#"…"#`、`##"…"##`（埋め込みの無いもの） | 正しい | PR 271 で直した |
| Scala 3 | `s"…"`、`raw"…"`、`s"""…"""` の形と逃がし | 正しい | PR 271 で直した |
| Scala 3 | `s"$x"` の、`Boolean`、`Char`、`Double`、入れ物の値 | 黙って違う。`s"$b $c"` の `true z` が `1 122` | [ADR 0305](0305-infer-types-in-the-scala-frontend.md) |
| Scala 3 | `"""…""".stripMargin` | 黙って違う。数を出す | [ADR 0305](0305-infer-types-in-the-scala-frontend.md) の知らないメンバー |
| Scala 3 | `f"…"` | 黙って違う。`%03d` が残る | [ADR 0313](0313-read-every-string-escape-and-format.md) |
| Scala 3 | 利用者が定義した `tag"…"` | 黙って違う。`s` と同じ文字列 | この ADR |
| Scala 3 | `'''` で囲んだ文字列 | 黙って違う。引用符と字下げが残る。3.5.0 ではコンパイルのエラー | この ADR |
| Scala 3 | パターンの `s"$a-$b"` | コンパイルのエラー | [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) |
| F# | `@"…"`、`"""…"""`、`"…"B` | 正しい | なし |
| F# | `$"…"` | コンパイルのエラー。文面は `bad F# int` | [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) |
| Koka | `r"…"`、`r#"…"#` | 式として書くと異常終了（139）だった | PR 271 で直した |
| OCaml | `{\|…\|}`、`{x\|…\|x}`（パターンと書式を含む） | 正しい | なし |

Scala 3 の `'''` は、新しい版の実験的な機能で、`import scala.language.experimental.dedentedStringLiterals` が要る。[^dedent]
mimoid の文法は、この import が無くても読む。

### Idris 2 の埋め込み

埋め込んだ式は、`Prelude.Interpolation` の `interpolate : a -> String` を通して文字列になる。
実装は、普通の `interface` と同じく、型で選ばれる。

| 埋め込む値 | Idris 2 0.8.0 |
| --- | --- |
| `String` | そのまま |
| 利用者が `Interpolation C` を書いた型 `C` | その実装の結果 |
| 制約 `Interpolation a =>` のある変数 | 渡された辞書の結果。`f @{loud} Red` は、名前の付いた実装を使う |
| `3`、`the Nat 4` | `Data.Primitives.Interpolation` を取り込めば `3`、`4`。取り込まなければコンパイルのエラー |
| `Just 3`、制約の無い型の変数 | コンパイルのエラー |

`Interpolation` の実装は、`Prelude` には `String` と `Void` の二つしかない。
数の 11 の型の実装は、`Data.Primitives.Interpolation` にあり、どれも `show` である。
`show` で数を埋め込む `"\{show n}"` は、取り込まなくても通る。

埋め込みのある `"…"` の型は、必ず `String` になる。
`"…"` の形では、埋め込みの無いものだけが、`FromString` の `fromString` を通る。[^desugar]
`"""…"""` は、埋め込みがあっても `fromString` を通る。
PR 275 は、このとおりに型を付ける。

### 型がどれだけ分かるか

main の `25278fe5` に PR 271 の変更と試作を足したビルドで、Idris 2 の `libs/prelude` と `libs/base` にある埋め込みを数えた。
ファイルは、[ADR 0116](0116-idris2-stdlib-100-percent-compilation.md) の試験と同じく、一つずつコンパイルした。

| 型の検査の結果 | 数 |
| --- | --- |
| `String` に決まる | 115 |
| `String` でない型に決まる | 0 |
| 決まらない | 31 |
| 検査が式に届かない | 19 |

決まらない 31 個のうち 25 個は、`joinBy` や `showPrefix` のように、ほかのモジュールの関数を呼ぶ式である。
一つずつコンパイルするので、その関数の型が見えない。
残りの 6 個は、`assert_total` を通す式が 2 個と、`{default True b : Bool}` の形の引数を持つ関数の、引数の変数が 4 個である。
関数と引数の宣言を読むと、31 個の値は全て `String` である。

検査が届かない 19 個のうち 14 個は、`do` の `パターン <- 式 | 選択肢` の、選択肢の中にある。
mimoid は、この選択肢を検査も下ろしもしない（`4901793a` の `languages/idris2/src/lower.rs` の `lower_io_do` を読んだもの）。

## 実装すること

### 1. 実装の選択

型の検査は、埋め込んだ式の型を推論し、制約 `Interpolation` の引数にする。
その制約を、今ある `interface` の解決に渡す。
利用者の実装、制約の辞書、名前の付いた実装は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の解決がそのまま扱う。

`Interpolation` を、`Show` と同じ組み込みの `interface` に足す。
組み込みの実装は、`String` のものと、数の 11 の型のものである。
数の実装は、ソースが `Data.Primitives.Interpolation` を取り込むときだけ候補にする。
標準ライブラリのソースを入力に渡したときは、そのソースの宣言を使う。

選んだ実装は、`\{` の位置で引く。
式の始まりの位置で引くと、`"\{Red}"` では名前 `Red` の位置と同じになり、取り違えるからである。

`String` の値は、`interpolate` を呼ばずにそのまま使う。
ほかの値は、選んだ実装の `interpolate` を呼んだ結果を使う。
部品を左から順に評価してつなぐことは、PR 275 から変えない。

### 2. 選べないとき

型が決まらない値と、実装の無い型の値は、PR 275 と同じ扱いにする。
利用者のソースでは、コンパイルのエラーにする。
標準ライブラリの名前空間（`Data` など）のモジュールでは、実行した所で、文面を書いて止まる（[ADR 0259](0259-stop-on-unsupported-externals.md)）。

| 場面 | 文面 |
| --- | --- |
| 型が決まらない | `` <ファイル>:<行>:<列>: cannot determine the type for `interpolate` `` |
| 型は決まり、実装が無い | `` <ファイル>:<行>:<列>: no implementation of `Interpolation` for `<型>` `` |

どちらの文面も、0057 が決めたものである。
PR 275 の `` `interpolate` is not supported for … `` は、二つ目の文面に変える。

### 3. Scala 3 の残り

`s`、`f`、`raw` のほかの名前の補間は、`StringContext` のメソッドの呼び出しである。
`StringContext` は mimoid に無いので、正しく下ろせない。
利用者の定義があるときは、実行すると止まるコードにし、`` <ファイル>:<行>:<列>: unsupported interpolator `<名前>` `` と書く。
定義が無いときは、0313 の 5 節のとおり、コンパイルのエラーにする。

`'''` で囲んだ文字列は、補間したものも含めて、コンパイルのエラーにする。
文面は、0313 の 6 節の `` unsupported literal `DedentedString` `` である。
Scala 3.5.0 も、この形を受け付けない。

### 4. 文書

[仕様](../specifications.md)の Idris 2 の節の「利用者の `Interpolation` の実装は使わない」を、1 節と 2 節の動きに変える。
Scala 3 の節に、3 節の動きを書く。

## 実装しないこと

- F# の `$"…"`。値の書式と型ごとの表示が要り、[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の推論を待つ。今もコンパイルのエラーで、黙って誤らない。
- Scala 3 の `StringContext` と、`'''` の字下げを外す動き。
- Scala 3 の、補間のパターン。
- Idris 2 の型の推論を強くすること。型が決まらない埋め込みを減らすには要るが、埋め込みだけの問題ではない。
- `do` の `パターン <- 式 | 選択肢` の選択肢を下ろすこと。埋め込みと別の誤りである。

## 不変条件

- `I1`: 型が決まる埋め込みは、処理系が選ぶ `Interpolation` の実装の結果になる。
- `I2`: 型が決まらない埋め込みは、コンパイルのエラーか、位置を書いて止まるコードになる。別の値を作らない。
- `I3`: Scala 3 の知らない補間と `'''` は、コンパイルのエラーか、実行すると止まるコードになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `"x\{s}y\{s ++ "q\{s}"}"`（`s` は `"abc"`） | `xabcyabcqabc` | `I1` |
| `"\{Red}-\{f Blue}-\{f "s"}"`（`f x = "<\{x}>"`） | `R-<B>-<s>` | `I1` |
| `f @{loud} Red` | `<LOUD>` | `I1` |
| 取り込みのある `"\{3} \{the Nat 4}"` | `3 4` | `I1` |
| 取り込みの無い `"\{3}"`、`"\{Just 3}"`、制約の無い変数 | コンパイルのエラー | `I1`、`I2` |
| `concat (map (\x => "\{x},") xs)`（`xs : List C`） | `r,r,` か、2 節のコンパイルのエラー | `I1`、`I2` |
| 標準の名前空間のモジュールにある、型の決まらない埋め込み | コンパイルでき、実行した所で止まる | `I2` |
| `"""…"""` の中の `\{Red}` | `R` | `I1` |
| Scala 3 の、定義のある `tag"p${s}q"` | 位置を書いて止まる | `I3` |
| Scala 3 の `'''` | コンパイルのエラー | `I3` |

## 受けいれ条件

- `A1`: 不変条件の表の全ての行が、ネイティブと wasm で期待どおりになる。
- `A2`: Idris 2 の標準ライブラリの 150 個のファイルが、[ADR 0116](0116-idris2-stdlib-100-percent-compilation.md) のとおりコンパイルできる。
- `A3`: 標準ライブラリの埋め込みのうち、型が決まらず止まるコードになった数と、実装が無くて止まるコードになった数を、PR に書く。
- `A4`: Idris 2 と Scala 3 の `popular-libs.tsv` のライブラリで、新しくコンパイルできなくなったファイルは、この ADR のエラーが理由のものだけである。その数を PR に書く。

## テスト設計

- `languages/idris2/tests/adr0322.rs`
  - `adr0322_i1_values_are_interpolated_by_their_type`: `I1` の行を、Idris 2 0.8.0 の出力と比べる。
  - `adr0322_i2_unknown_types_stop_with_a_position`: 推論が決められない式を一つ選び、利用者のソースと標準の名前空間のモジュールの両方で、文面を確かめる。
- `languages/scala3/tests/adr0322.rs`
  - `adr0322_i3_other_interpolators_stop`: `I3` の二行を確かめる。

## トレードオフ

### 利用者のソースでも、型が決まらない埋め込みを実行したときに止める案

mimoid の推論が弱いだけの所で、正しいプログラムがコンパイルできなくなることを避けられる。
使わない埋め込みは、プログラムの邪魔をしない。
しかし、0057 は、型が要る所で型が決まらなければコンパイルのエラーにすると決めている。
PR 275 の四則演算や `show` も同じ動きをする。
埋め込みだけを変えると、同じ原因の誤りが、場所によって違う形で現れる。
揃えるほうを選ぶ。

### 型が決まらない値を、`String` とみなす案

調べた標準ライブラリでは、型の決まった値は全て `String` だった。
みなすだけで、多くの正しいプログラムがそのまま動くと見ている（推測）。
しかし、利用者の型だったときに、値の番地を文字列として読む。
黙って誤ったことをしないという方針に反するので、採らない。

### 埋め込みを `show` で下ろす案

数や真偽の値を、実装を探さずに文字列にできる。
しかし、Idris 2 では `Show` と `Interpolation` は別の `interface` で、利用者の型では結果が違う。
`"\{Just 3}"` のように、処理系が拒む式も通ってしまう。

## 参考文献

- [ADR 0057: Idris 2 の型の検査](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0116: Idris 2 の標準ライブラリのコンパイル](0116-idris2-stdlib-100-percent-compilation.md)
- [ADR 0259: 実装の無い宣言で止まる](0259-stop-on-unsupported-externals.md)
- [ADR 0305: Scala 3 のフロントエンドの型の推論](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0307: 下ろしかたの無い式とパターンを誤りにする](0307-reject-unsupported-expressions-and-patterns.md)
- [ADR 0313: 文字列の逃がしと書式](0313-read-every-string-escape-and-format.md)

[^dedent]: scala/scala3 の `docs/_docs/reference/experimental/dedented-string-literals.md`。
[^desugar]: idris-lang/Idris2 `cecc1d5d9d` の `src/Idris/Desugar.idr:491-505`。
