# ADR 0298: 正格な言語の遅延の値を、サンクとクロージャに下ろす

Status: accepted-pending

## 文脈

Idris 2、Scala 3、OCaml、F#、Koka は、式をすぐに求める正格な言語である。
どの言語も、求めるのを後に延ばす書きかたを別に持つ。
mimoid のフロントエンドは、その多くを、延ばさずに求めるか、エラーにするか、`0` にしている。

そのため、使わない値のために、副作用が起きるか、プログラムが止まらなくなる。
終わらない列は作れない。
Idris 2 の `Force x` のように、黙って `0` になるものもある。

mimoid は、Haskell のために、求めた値を覚える値（サンク）を既に持つ。
この ADR は、五つの言語の遅延の書きかたを、サンクか、引数の無いクロージャに下ろすことを決める。
言語ごとに分けて実装できるようにする。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
mimoid は main の `be3b1752` を手元でビルドし、ネイティブの実行ファイルを動かした。
行番号もこの版のものである。
本物の処理系は、Idris 2 0.8.0、Scala 3.5.0、OCaml 5.5.2、.NET SDK 8.0.428、Koka 3.2.9 である。

### 今の動き

求めたときに `ev` と書き出す式を、遅延の値にして動かした。

| 言語 | 形 | 本物の処理系 | 今の mimoid |
| --- | --- | --- | --- |
| Idris 2 | `Lazy` の引数を使わない | 求めない | 先に求める |
| Idris 2 | `Force x + Force x` | `2`。二度求める | `0` |
| Idris 2 | `False && l 0`（`l` は終わらない） | `False` | 求めない（正しい） |
| Idris 2 | `Lazy` の引数二つから選ぶ関数 | 選んだほうだけ求める | 選ばないほうも求める |
| Idris 2 | `Inf` で作った終わらない列の五つめ | `5` | 止まらない |
| Scala 3 | 名前渡し（`x: => Int`）の引数を使わない | 求めない | 先に求める |
| Scala 3 | 名前渡しの引数を `try` の中で使い、例外を受ける | 受けた結果 | 呼ぶ前に例外が起き、受けられない |
| Scala 3 | `lazy val`（局所、`object`、クラス） | 初めて使うときに一度だけ求める | 正しい |
| OCaml | `lazy e` を使わない | 求めない | 先に求める |
| OCaml | `Lazy.force x` | 一度だけ求める | `` unsupported external `%lazy_force` `` で止まる |
| OCaml | `Lazy.from_fun f` | 一度だけ求める | `` unsupported external `caml_obj_block` `` で止まる |
| F# | `lazy e` を使わない | 求めない | 求めない（正しい） |
| F# | `x.Force()`、`Lazy n` のパターン、`Lazy<int>.Create` | 一度だけ求める | `unresolved name` のコンパイルのエラー |
| Koka | `delay(f)` を使わない | 求めない | 求めない（正しい） |
| Koka | `delay(f)` の `force`、`once(f)` | 一度だけ求める | 求めずに `0` になる |
| Koka | `lazy type` の遅延の構築子を照合する | 照合するときに一度だけ求める | `0` になる |

F# の `lazy e` が正しいのは、`e` を捨てて `()` にしているからである。
`lower_app_head` は、`lazy` の形を知らず、`()` を返す（`languages/fsharp/src/lower.rs:4116`）。

Koka の `force` は、標準ライブラリの `std/core/delayed` のソースを下ろしたものである。
中の `mask` と `mask-st` を単独で使うプログラムは、mSSA の検査に失敗してコンパイルが止まる。
`force` が `0` になる原因もここにあると推測するが、確かめていない。

### 例外と、自分を求める値

| 形 | Idris 2 | Scala 3 の `lazy val` | OCaml | F# | Koka の `delay` |
| --- | --- | --- | --- | --- | --- |
| 二度めに使う | 求めなおす | 覚えた値 | 覚えた値 | 覚えた値 | 覚えた値 |
| 求める途中で例外が起き、もう一度使う | 例外の値が無い | 求めなおす | 覚えた例外を投げる | 覚えた例外を投げる | 止まらない |
| 求める途中で自分を求める | 未確認 | 未確認 | `Lazy.Undefined` を投げる | `InvalidOperationException` を投げる | 未確認 |

Scala 3 の名前渡しの引数は、覚えない。
使うたびに求めなおし、`x + x` では `ev` を二度書き出す。

### 今あるサンク

サンクは、中間表現の `LetThunk` で作り、`Force` で求める。
性質は次のとおりである。

- 値を一度だけ求め、覚える。
  覚えた後は、式が使っていた値を手放す。
- 求める途中で例外が起きると、まだ求めていない状態に戻す（`crates/mimoid-native/src/aarch64.rs` の `unwind_error_cur`）。
  もう一度 `Force` すると、求めなおす。
- 求める途中で自分を求めると、プログラムを終了コード `70` で止める。
  文面はフロントエンドが決められる（[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md)）。
  例外ではないので、プログラムは受けられない。
- 求めた結果がサンクなら、続けて求める。
  サンクをそのまま `Lazy` の値にすると、`lazy (lazy e)` の外側を求めたとき、内側まで求めてしまう。

## 実装すること

### 1. 遅延の値の形

共通の部品 `languages/common/src/lazy_value.rs` を足す。
遅延の値は、サンクを一つ持つ構築子 `_Lazy` の値にする。
構築子で包むのは、入れ子の遅延の値を、一段ずつ求めるためである。
OCaml と F# の `_Lazy` は、求め終えたかどうかの印のセルも持つ。
印は、値を求め終えたときに付け、例外で終わったときは付けない。

| 部品 | 下ろした形 |
| --- | --- |
| `delay(e)` | `LetThunk t = e` を作り、`_Lazy(t)` を返す |
| `force(x)` | `x` を `_Lazy(t)` と照合し、`Force(t)` を返す |
| `delay_keeping_errors(e)` | `e` の例外を捕まえ、値か例外のどちらかを持つ値を覚えるサンクを作る |
| `force_keeping_errors(x)` | 覚えたものが例外なら、投げなおす |

循環の文面は、言語ごとに出自の表へ書く。

### 2. 言語ごとの下ろしかた

五つは互いに独立しており、どの順に実装してもよい。

| 言語 | 書きかた | 下ろしかた |
| --- | --- | --- |
| OCaml | `lazy e`、`Lazy.from_fun` | `delay_keeping_errors`。`lazy e` の `e` が定数、変数、関数なら、`Lazy.from_val e` と同じにする |
| OCaml | `Lazy.force`、`Lazy.force_val`、パターン `lazy p` | `force_keeping_errors` |
| OCaml | `Lazy.from_val` | 求めた値を持つ `_Lazy` |
| OCaml | `Lazy.is_val` | 印のセルを読む |
| F# | `lazy e`、`Lazy<T>.Create` | `delay_keeping_errors` |
| F# | `Force()`、`Value`、パターン `Lazy p` | `force_keeping_errors` |
| F# | `IsValueCreated` | OCaml の `is_val` と同じ |
| Idris 2 | `Lazy t`、`Inf t` の値、`Delay` | `delay` |
| Idris 2 | `Force` | `force` |
| Scala 3 | 名前渡しの引数 `x: => T` | 引数の無いクロージャ。使う所で呼ぶ |
| Koka | `lazy type` の遅延の構築子 | `delay` と、照合の前の `force` |

OCaml の `CamlinternalLazy` と `Obj` を使う埋め込みのソースは使わず、`Lazy` モジュールの宣言を上の部品で置き換える。

OCaml の `e` が定数や変数のとき、本物の処理系は、すぐに求めた値にする（`ocaml/ocaml` の `fa9d1970` の `typing/typeopt.ml` の `classify_lazy_argument`）。
本物の処理系は、小さな組や構築子もそうする。
この ADR はそこまで合わせないので、その場合に `Lazy.is_val` の結果が違う。

OCaml の `=` と `compare` は、遅延の値を求めない。
印が付いていれば中の値で比べ、付いていなければ、[ADR 0286](0286-compare-ocaml-values-by-structure.md) のとおり `Invalid_argument` を投げる。
0286 とこの ADR の後に実装するほうが、この比べかたを入れる。

Scala 3 の `lazy val` と、Koka の `std/core/delayed` の作りは変えない。
Koka は、`mask` と `mask-st` の下ろしの誤りを直し、標準ライブラリのソースのままで動くようにする。

### 3. Idris 2 の、書かない `Delay` と `Force`

Idris 2 は、`Delay` と `Force` を型から補う。
今ある型の検査（`languages/idris2/src/lower/check.rs`）で、次の二つを補う。

- `Lazy t` か `Inf t` を期待する所に `t` の式があれば、`Delay` を足す。
- `t` を期待する所に `Lazy t` か `Inf t` の値があれば、`Force` を足す。

`Lazy t` を期待する所に `Lazy t` の値があれば、そのまま渡す。
型の検査の後も型が分からず、補うかどうかを決められない所は、推測で決めない。
[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の 5 節と同じく、`` cannot determine the type for `Force` `` か `` `Delay` `` の文面を出して止まるコードにする。
標準の `&&`、`||` などの、今ある特別な下ろしは残す。

### 4. Scala 3 の、呼ぶ相手が分からない所

名前渡しかどうかは、呼ぶ相手の宣言で決まる。
関数、クラスの構築子、受け手の型が分かるメソッドでは、宣言を引いて決める。
引数を名前渡しの関数へそのまま渡すときは、使う所で呼ぶクロージャを新しく作る。

受け手の型が分からないメソッドは、[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の 6 節に従って止める。
先に求めて渡すと、使わない値の副作用を黙って起こすからである。

### 5. 知らない形

`lazy` などの遅延の書きかたのうち、下ろせない形は、`()` や `0` にせず、コンパイルのエラーにする。
文面は `` <ファイル>:<行>:<列>: unsupported expression `<規則の名前>` `` とする。
この節だけは、五つの言語をまとめて、最初に入れる。

### 6. 文書

[仕様](../specifications.md)の各言語の節に、遅延の書きかたと、本物の処理系との違い（循環の扱い、Idris 2 の求める回数、OCaml の `is_val`）を書く。

## 実装しないこと

- Scala 3 の `LazyList`。
- F# の `LazyThreadSafetyMode` の指定と、`seq` の式。
- OCaml の `Lazy.Undefined`、F# の循環の `InvalidOperationException` を、受けられる例外にすること。
- OCaml の `Obj` を使った `Lazy` の値の検査。
- Idris 2 の `%auto_lazy off`。

## 不変条件

- `I1`: 使わない遅延の値の式は、求めない。
- `I2`: Scala 3 の名前渡しの引数のほかの遅延の値は、何度使っても一度だけ求める。名前渡しの引数は、使うたびに求める。
- `I3`: 求める途中の例外は、使った所で起きる。OCaml と F# では、二度めも同じ例外が起き、式は求めなおさない。
- `I4`: 入れ子の遅延の値は、一段ずつ求める。
- `I5`: 求める途中で自分を求めると、言語の名前で書いた文面を出して止まる。
- `I6`: 遅延の書きかたを、黙って `()` や `0` にしない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 遅延の値を作り、使わない | `ev` を書き出さない | `I1` |
| 遅延の値を二度使う | `ev` を一度書き出す | `I2` |
| 名前渡しの引数を `x + x` と使う | `ev` を二度書き出す | `I2` |
| OCaml の `lazy (failwith "b")` を二度求め、どちらも受ける | `b` を二度受け、`ev` は一度 | `I3` |
| `lazy (lazy e)` の外側だけを求める | `ev` を書き出さない | `I4` |
| OCaml の `let rec x = lazy (Lazy.force x + 1)` を求める | 文面を出し、終了コード `70` | `I5` |
| 終わらない列の五つめ（Idris 2） | `5` | `I1` |
| OCaml の `Lazy.is_val` を、求める前、求めた後、例外で終わった後に読む | 偽、真、偽 | `I2`、`I3` |
| OCaml の、求め終えた遅延の値どうしの `=` と、求めていない値どうしの `=` | 中の値の比較、`Invalid_argument` | `I1` |
| 下ろせない遅延の形 | 場所の付いたコンパイルのエラー | `I6` |

## 受けいれ条件

- `A1`: 「今の動き」の表と、境界の表の全ての行が、ネイティブと wasm で期待どおりになる。Idris 2 の `Force x + Force x` は、値だけを合わせ、求める回数は `I2` に従う。言語ごとに、その言語の行だけで確かめる。
- `A2`: 実装した言語の今あるテストが、出力を変えずに通る。
- `A3`: 100 万要素の遅延の列を、先頭から順に読み終える。

速さは記録するが、合否にしない。

## テスト設計

言語ごとに `languages/<言語>/tests/adr0298.rs` を置く。
テストの名前は、どの言語でも次の形にそろえる。

- `adr0298_i1_unused_values_are_not_evaluated`
- `adr0298_i2_values_are_evaluated_once`
- `adr0298_i3_errors_are_raised_where_the_value_is_used`
- `adr0298_i4_nested_values_are_forced_one_by_one`
- `adr0298_i5_a_value_that_needs_itself_stops_the_program`
- `adr0298_i6_unknown_lazy_forms_are_errors`

例外の無い Idris 2 には、`i3` の試験を置かない。

期待する出力は、「調査した事項」の処理系で取ったものを、テストに書く。

## トレードオフ

遅延の値の作りかたには、三つの案がある。

| 案 | 良い点 | 悪い点 |
| --- | --- | --- |
| A: 今あるサンク（この案） | 覚えること、値を手放すこと、深い連なりを求めること、複数のスレッドで一度だけ求めることを、実行時の仕組みが持つ | 循環を、受けられる例外にできない |
| B: 書き換えられるセルに、状態とクロージャを持つ | 循環も例外も、言語のとおりにできる | 深い連なりでスタックを使い、スレッドの排他も言語ごとに書く |
| C: 埋め込みのソースの作りをそのまま下ろす | 本物の処理系と同じになる | OCaml は `Obj` で値のヘッダーを書き換えるので、mimoid の値の形では動かない |

案 A を選ぶ。
悪い点が効くのは、`Lazy.Undefined` か `InvalidOperationException` を受けるプログラムだけである。
そのときも、黙って誤った値を出さず、文面を出して止まる。

Idris 2 は、本物の処理系と、求める回数が違う。
0.8.0 の既定では、`Lazy` の値を使うたびに求めなおす。
この案では一度だけ求める。
違いが見えるのは、`unsafePerformIO` のような、純粋な式の中の副作用だけである。

## 参考文献

- [ADR 0058: Koka の標準ライブラリ](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0064: OCaml の標準ライブラリ](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [ADR 0070: Scala 3 のクラスと `lazy val`](0070-scala3-classes-traits-and-patdef-lowering.md)
- [ADR 0160: 深いサンクの連なりを求める](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0161: 循環したサンクの報告](0161-report-cyclic-thunk-with-frontend-origin.md)
- [ADR 0286: OCaml の値の構造の比較](0286-compare-ocaml-values-by-structure.md)
- [ADR 0303: F# のフロントエンドの型の推論](0303-infer-types-in-the-fsharp-frontend.md)
- [ADR 0305: Scala 3 のフロントエンドの型の推論](0305-infer-types-in-the-scala-frontend.md)
