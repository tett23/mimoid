# ADR 0065: Koka の `int`、`finally`、浮動小数点数の `show` を Koka の意味に合わせる

Status: superseded [{"part":"実装すること `int` のうち、正確な整数の上限が `2^4096` であること","by":["docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"],"kind":"replace"},{"part":"再開せずに抜けるときの `fin` を扱わない部分","by":["docs/adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md"],"kind":"replace"}]

## 文脈

[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装は、Koka の標準のライブラリを埋め込んで下ろすときに、三つの点で Koka と違う振る舞いを選んだ（`docs/specifications.md` の Koka の節）。

- `int` を mimoid の 64 ビットの整数とし、64 ビットを超える整数のリテラルがあるときだけ正確な整数にする。
- `finally` の後始末の関数 `fin` は、例外で抜けるときには走らない。
- `float64` の `show` は、整数の値を整数として、ほかの値を有効数字 15 桁までの固定小数点で示す。

Koka の `int` は上限の無い整数である。
`finally` は、例外で抜けるときにも `fin` を走らせる。
`show` は、指数の表記を含む、Koka の決まった形で浮動小数点数を示す。
この三つのために、Koka で正しいプログラムが、mimoid では別の値を出すか、後始末を飛ばす。

[ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) は、誤った値を黙って出す下ろしを直すと決めた。
この ADR は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装が選んだ三つの振る舞いを、Koka の意味に合わせる。

## 調査した事項

`mimoid` の main（`e6e8b12`）の `docs/specifications.md` の Koka の節は、上の三つの振る舞いを書いている。
[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の実装の報告では、次のことを確かめた。

- `int` の正確な整数は、`IntToStr` と参照のネイティブの下ろしで失敗するので、64 ビットを既定にした（実装の報告による。コードでは未確認）。
- `std/core/hnd` の `yielding` を常に偽とし、ハンドラーを [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) のハンドラーに下ろすので、例外で抜けると `finally` の `fin` が走らない。
- `float64` の `show` の書式は、有効数字 15 桁の固定小数点に限った。

koka-lang/koka（`6ae3355`）の `lib/std/core/int.kk` は、`int` を上限の無い整数として定義する。
`lib/std/core/hnd.kk` 485 行の `finally` は、`fin` を、正常に戻るときと、例外などで抜けるときの両方で呼ぶ。
`lib/std/num/float64.kk` 217 行の `show` は、値の絶対値が 0 か、`1.0e-4` 以上 `1.0e+16` 未満なら `show-fixed` を、ほかは `show-exp` を呼ぶ。
二つは `extern` の `show-fixedx` と `show-expx` を呼び、その C の実装（`kklib/src/string.c` の `kk_double_show_fixed` と `kk_double_show_exp`）は、読み戻すと元の値になる最短の桁数で値を示す。
mimoid の main の `languages/koka/src/externs.rs` は、この二つの `extern` を表に持ち、どちらも有効数字 15 桁の固定小数点に下ろす（`show_fixed`）。

mimoid の正確な整数（`ExactInt`）は、63 ビットに収まる値を印付きの即値 `(n << 1) | 1` に、収まらない値をヒープの値にし、`2^4096` を超えると `NumericOverflow` の状態コードで止まる（`docs/specifications.md` 65 行）。
[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) は、型の分からない位置の 64 ビットの整数も、同じ印の即値か箱にすると決めた（`accepted-pending`）。

## 実装すること

### `int`

Koka の `int` は、常に mimoid の正確な整数として下ろす。
正確な整数の上限は、`docs/specifications.md` の `ExactInt` のとおり `2^4096` である。
`IntToStr` と参照の下ろしで正確な整数を扱えない箇所は、正確な整数を扱えるように直す。
小さな値は即値で持つので、64 ビットの整数と比べた遅さは、演算ごとの印の検査とあふれの検査の分にとどまる（推測）。

### `finally`

`finally(fin, action)` は、`action` が正常に戻るときと、例外で抜けるときの両方で、`fin` を一度だけ呼ぶ。
例外で抜けるときは、`fin` を呼んだ後に、同じ例外を投げ直す。
mimoid の例外の下ろしに、後始末の節を足して実装する。

### 浮動小数点数の `show`

`float64` の `show` は、koka-lang/koka の `lib/std/num/float64.kk` の `show` と同じ文字列を返す。
`show` と `show-fixed`、`show-exp` は今のとおり Koka のソースから下ろし、`externs.rs` の表の `show-fixedx` と `show-expx` の下ろしを、`kk_double_show_fixed` と `kk_double_show_exp` と同じ文字列を返すものに替える。

## 実装しないこと

- ハンドラーの操作が再開せずに抜けるときの `finally` の `fin`。
- 正確な整数の上限（`ExactInt`）を超える整数。Koka は上限を持たないが、mimoid の上限のまま残す。
- `std/num/float64` のほかの関数の書式（`show-hex` など）。使われたときに表に足す。

ハンドラーの操作が再開せずに抜けるときの `fin` は、この ADR では扱わない（実装しないこと）。

## 不変条件

- `I1`: Koka の `int` の演算は、`ExactInt` の上限の内で、64 ビットを超えても正しい値を出す。
- `I2`: `finally` の `fin` は、正常に戻るときと例外で抜けるときの両方で、一度だけ呼ばれる。
- `I3`: 例外で抜けた `finally` は、`fin` の後に同じ例外を投げ直す。
- `I4`: `float64` の `show` は、Koka と同じ文字列を返す。
- `I5`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。ただし、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) のテストのうち、ここで変える三つの振る舞いを確かめたものは、Koka の出力に合わせて期待を直す。

浮動小数点数の行のプログラムは、`import std/num/float64` を置く。
浮動小数点数の行の期待は、`kk_double_show_fixed` と `kk_double_show_exp` から読んだ値である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `println(9223372036854775807 + 1)` | `9223372036854775808` | `I1` |
| `println(2.pow(100))` | `1267650600228229401496703205376` | `I1` |
| `finally({ println("fin") }) { println("body") }` | `body`、`fin` | `I2` |
| `try(fn(e) { println("caught") }) { finally({ println("fin") }) { throw("e") } }` | `fin`、`caught` | `I2`、`I3` |
| `println(0.1 + 0.2)` | `0.30000000000000004` | `I4` |
| `println(1.0e300)` | `1e+300` | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。浮動小数点数の行の期待は、koka-lang/koka の `6ae3355` で動かした出力と照らしてから、テストに書いて固定する。
- `A2`: 既存のテストが、`I5` のとおり通る。

## テスト設計

`languages/koka/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0065_i3_finally_rethrows_after_fin` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。

## トレードオフ

`int` を常に正確な整数にすると、整数の演算が遅くなる。
64 ビットのまま残す選択は速いが、あふれたときに Koka と違う値を黙って出す。
[ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の方針に従い、誤った値より遅さを選ぶ。
正確な整数は小さな値を即値で持つので、遅さは演算ごとの検査の分にとどまる。

`finally` の `fin` を例外で走らせるには、mimoid の例外の下ろしに後始末の節が要る。
走らせない今の作りは、ファイルを閉じるなどの後始末を飛ばし、資源を漏らす。

## 参考文献

- [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- koka-lang/koka `6ae3355` の `lib/std/core/int.kk` 181 行の `pow`、`lib/std/core/hnd.kk` 485 行、`lib/std/core/exn.kk` 54 行の `handle/try`、`lib/std/num/float64.kk` 217 行、`kklib/src/string.c` の `kk_double_show_fixed` と `kk_double_show_exp`
- 調べた版: tett23/mimoid `e6e8b12` の `docs/specifications.md`、`languages/koka/src/externs.rs`
