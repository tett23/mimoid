# ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす

Status: accepted-pending

## 文脈

Koka のフロントエンドは、`std/` で始まるモジュールの `import` を読み飛ばし、下ろしが名前で照合する 15 個の組み込みの関数（`println`、`show`、`throw` など）だけを持つ（`languages/koka/src/lower.rs` 44-60 行、75-77 行）。
選んだ Koka のライブラリは、標準のライブラリの多くの関数を使うので、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `unresolved name` で止まる。
また、最上位の `val`（`ValDecl`）と `extern`（`ExternDecl`）は、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言である（`lower.rs` 699-715 行）。

Koka の標準のライブラリは、Koka のソースで書かれている。
ただし、整数、文字列、ベクタ、参照などの演算は、C、C#、JavaScript の実装を名指す `extern` で書かれている。
Haskell のフロントエンドは、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) で、標準のライブラリを Haskell のソースで持ち、組み込みの演算を予約した名前で呼ぶ作りを決めた。

この ADR は、Koka の標準のライブラリを、Koka のリポジトリのソースから下ろし、`extern` を mimoid の組み込みの演算に置き換える。
あわせて、最上位の `val` を下ろす。

## 調査した事項

選んだ Koka のライブラリのうち、標準のライブラリそのものである koka-lang/koka を除く 9 個の 174 個の `.kk` ファイルと、koka-lang/koka（`6ae3355`）の `lib/std` を調べた。
関数の使用の数は、`name(` と `.name` の形の grep による推定である。

ライブラリが `import` する標準のモジュールは、多い順に、`std/core/undiv`（50）、`std/core/unsafe`（22）、`std/num/int64`（13）、`std/num/float64`（8）、`std/num/ddouble`（7）、`std/os/path`（6）、`std/num/int32`（6）である。
暗黙に読み込まれる `std/core` の関数のうち、mimoid に無くて多く使われるものは、`finally`（48）、`force`（24）、`take`（19 と 11）、`untry`（14）、`prepend`（11 と 8）、`unjust`（11）、`vector-init`（10）である。

標準のモジュールの `extern` の数は次のとおりである（`extern` の行、`extern` を持たない `fun`）。

| モジュール | `extern` | `extern` を持たない `fun` |
| --- | --- | --- |
| `std/core/types` | 34 | 7 |
| `std/core/hnd` | 43 | 92 |
| `std/core/int` | 36 | 24 |
| `std/core/string` | 22 | 17 |
| `std/core/vector` | 22 | 19 |
| `std/core/list` | 0 | 93 |
| `std/num/int64` | 48 | 53 |
| `std/num/int32` | 45 | 48 |
| `std/num/float64` | 61 | 59 |
| `std/num/ddouble` | 0 | 119 |

`list`、`maybe`、`either`、`tuple`、`ddouble`、`order` は `extern` を持たず、Koka のソースだけで書かれている。
`types`、`int`、`string`、`vector`、`float64` などは、`extern` の演算に薄い Koka の包みをかぶせたものである。
ライブラリ自身も 314 行の `extern` を持つ（C 115、C# 9、JavaScript 210）。

最上位の `val` は、9 個のライブラリに 72 個、標準のライブラリに 212 個ある。
そのうち、右辺が `unsafe-total { ref(...) }`、`delay { ... }` など、評価に副作用を持つものは、ライブラリに 12 個、標準のライブラリに 10 個である（grep による推定）。
残りは、`pub val pi = 0x1.921FB...` のような定数である。

koka-lang/koka は Apache License 2.0 で配布されている（`LICENSE`）。

## 実装すること

### 標準のライブラリのソース

koka-lang/koka の `lib/std` のうち、`std/core` と、ライブラリが使う `std/num`、`std/os`、`std/data`、`std/time` のモジュールを、版を固定して `languages/koka/lib/` に置く。
置いたソースには、Apache License 2.0 の告知を添える。
`mimoid-koka` は、このソースを実行ファイルに埋め込み、入力が `import` したモジュールと、暗黙に読み込む `std/core` を、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の入力に足して下ろす。
入力に同じ名前のモジュールがあれば、入力を使う。
今の下ろしが名前で照合する 15 個の組み込みの関数のうち、`std/core` に定義があるもの（`println`、`show` など）は照合をやめ、`std/core` の定義を使う。
`resume` と `resume-shallow` は、ハンドラーの下ろしの一部として今の照合を残す。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の「`std` で始まるモジュールを読み飛ばす」決まりは、埋め込んだソースに無いモジュールにだけ当てはめる。
これは [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の決まりの一部を置き換えるので、採択のときに [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のステータスに記録する。

### `extern` の置き換え

`extern` の定義は、名前（修飾した名前）で、mimoid の組み込みの演算の表を引いて下ろす。
表は、`languages/koka/src/` に、`extern` の修飾した名前から、中間表現の組み込みの演算か、組み込みの演算を組み合わせた式への対応として置く。
表を作るときは、`extern` の C の節（`c "kk_integer_add"` など）を、意味の拠りどころにする。
表に無い `extern` は、定義では止めず、その `extern` を呼ぶ式を下ろすときに、`` <行>:<列>: unsupported extern `<名前>` `` のエラーにする。
これで、使わない `extern` を持つモジュールも読み込める。

表に入れる演算は、使うモジュールの `extern` の種類から、次の順に足す。

1. `std/core/types` の参照と局所の変数（`ref`、`set`、`modify` など）、`std/core/int` の整数の演算、`std/core/delayed` と `std/core/exn` の演算
2. `std/core/string`、`std/core/char`、`std/core/sslice` の文字列の演算
3. `std/core/vector` のベクタの演算
4. `std/num/int64`、`std/num/int32`、`std/num/float64` の固定幅の数の演算
5. `std/core/hnd` の効果のハンドラーの印と証拠の演算
6. `std/core/console`、`std/os/*` の入出力

入出力は、[ADR 0018](0018-host-effects-metering-and-embed-abi.md) のホストの効果を通す。

表を引くのは、`languages/koka/lib/` に埋め込んだソースの `extern` だけである。
入力のファイルの `extern` は、入力に置いた `std` のモジュールのものも含めて、表を引かない。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言として報告する。
選んだライブラリの検査では、この `extern` を他の言語のコードとして数え、外した割合に含める。

### 最上位の `val`

最上位の `val x = e` は、Koka と同じく、プログラムの開始時に一度だけ `e` を評価し、結果を保つ値として下ろす（koka-lang/koka の `src/Backend/C/FromCore.hs` の初期化）。
副作用を持つ右辺（`unsafe-total { ref(True) }` など）も、使うかどうかに依らず一度だけ評価される。
評価の順は、モジュールの依存の順（`import` されるモジュールが先）と、モジュールの中の宣言の順に従う。

## 実装しないこと

- 入力のファイルの `extern` の実装。他の言語のコードとして扱う。
- `std/async` など、ライブラリが使わないモジュール。後で要るときに足す。
- Koka の C の実行時の再利用。演算は mimoid の組み込みの演算で書き直す。
- 型の推論。Koka の型による曖昧さの解消は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の共通の部品を使う後の ADR に回す。

## 不変条件

- `I1`: `std/core` の関数（`take`、`prepend`、`finally` など）を使うプログラムは、`unresolved name` にならずに下ろせる。
- `I2`: 表にある `extern` を呼ぶ式は、整数の値の絶対値が 2^4096 未満の範囲で、Koka の C の実装と同じ結果を出す（mimoid の整数の上限は `docs/specifications.md` の `ExactInt` のとおり）。
- `I3`: 表に無い `extern` は、定義では止まらず、呼ぶ式でだけ `unsupported extern` のエラーになる。
- `I4`: 入力に同じ名前のモジュールがあると、埋め込んだ標準のライブラリより入力を使う。
- `I5`: 最上位の `val` の右辺は、プログラムの開始時に、モジュールの依存の順と宣言の順で、ちょうど一度だけ評価される。
- `I6`: 入力のファイルの `extern` は、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言として報告される。
- `I7`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。ただし、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち最上位の `val` を下ろせない宣言の例にしたものは、受けいれ条件 `A2` のとおり入力を替える。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `[1,2,3].take(2).show.println` | `[1,2]` | `I1` |
| `finally({ println("b") }) { println("a") }` | `a`、`b` の順 | `I1` |
| `int64` の加算のあふれ | Koka の C の実装と同じ値 | `I2` |
| `int` の加算で、結果の絶対値が 2^4096 以上 | mimoid の `NumericOverflow`（Koka の `int` は上限を持たないので結果が異なる） | `I2` |
| 表に無い `extern` を持つモジュールを `import` し、その `extern` を呼ばない | 下ろせる | `I3` |
| 同じ `extern` を呼ぶ | `unsupported extern` | `I3` |
| 入力に `std/core/list` を置く | 入力の定義を使う | `I4` |
| `val c = unsafe-total { println("x"); 1 }` を二度使う | `x` は一度だけ、`main` の出力より前 | `I5` |
| 使わない `val d = unsafe-total { println("y"); 2 }` | `y` が出る | `I5` |
| 入力のファイルの、改行と字下げで書いた `extern f() : int` と `c "f"` | ``unsupported declaration `ExternDecl` `` | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストで最上位の `val` を下ろせない宣言の例にしたものは、下ろせない宣言のまま残る別の形に入力を替える。
- `A3`: 選んだライブラリの検査を回し直し、標準のライブラリの名前の `unresolved name` と `ValDecl` が最初のエラーになるファイルが無くなったか、残ったものの理由を、`docs/research/` の新しい文書に記録する。

## テスト設計

`languages/koka/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0058_i5_top_level_val_is_evaluated_once` のように、ADR の番号と不変条件の番号で始める。
`I2` は、表に入れた演算ごとに、Koka の C の実装の境界の値（0、負の数、あふれ）の結果と比べる。
`A3` は手で動かして確かめる。

## トレードオフ

標準のライブラリを Koka のソースから下ろす作りは、Koka で書かれた部分（`list` の 93 個の関数など）を書き直さずに済み、Koka の版に合わせて差し替えられる。
代わりに、`extern` の表を mimoid で保ち、Koka の版を上げるたびに表と照らす必要がある。

組み込みの関数を名前で照合して足す今の作りを続けると、足すたびに Koka の意味と食い違う危険があり、使われる関数の数（`std/core` だけで数百）に追いつかない。

表に無い `extern` を呼ぶ式でだけエラーにする選択は、使わない演算を持つモジュールを読み込めるようにする。
代わりに、表の不足は、その演算を使うプログラムを下ろすまで見つからない。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md)
- koka-lang/koka `6ae3355` の `lib/std`、`LICENSE`（Apache License 2.0）
- 調べた版: tett23/mimoid `3bd3627` の `languages/koka/src/lower.rs`、`languages/koka/grammar/Koka.hpeg`
