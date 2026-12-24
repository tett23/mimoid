# ADR 0258: 表せない長さの配列とバイト列を、作らずに失敗にする

Status: accepted-pending

## 文脈

mimoid の配列は、長さによっては、長さより小さい領域を取り、その外へ書く。
`ArrayNew` は、長さを 8 倍して大きさを決める。
長さが 2^61 以上だと 8 倍が 64 ビットを一周し、小さい塊が返る。
その塊に長さの分だけ初期値を書くので、隣の値を壊した後に落ちる。
言語のプログラムからも起きる。
OCaml の `Array.make` に 2^61 + 4 を渡した実行形式は、`SIGSEGV` で終わった。

wasm では、もっと短い長さで起きる。
大きさを 32 ビットで計算するので、`ArrayNew` は 2^29 - 2 から、`BytesNew` は 2^32 - 23 から一周する。
`BytesNew` は落ちもせず、大きい長さを持つ 16 バイトの塊を返す。
その後の `BytesSet` は、隣の値を静かに書き換える。

[ADR 0222](0222-allocate-large-blocks-from-spans.md) の実装は、割り当ての関数の中の一周を直した。
しかし、この誤りでは、割り当ての関数を呼ぶ前に大きさが小さくなっている。
割り当ての関数は、もとの長さを知らないので、見つけられない。

負の長さの扱いも、言語と合わない。
[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) は、`0` 以下の長さを `0` に丸めると決めた。
Scala 3 の `new Array[Int](-1)` と F# の `Array.zeroCreate -1` は例外になるはずだが、mimoid は長さ `0` の配列を返す。

この ADR は、表せない長さを、値を書く前に失敗にする。
負の長さも、表せない長さとして同じ失敗にする。
言語が例外を決めている場合は、フロントエンドが先に長さを調べる。

この ADR の「失敗 `4`」は、メモリが足りないときの失敗（`HEAP_LIMIT`）を指す。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は、[ADR 0222](0222-allocate-large-blocks-from-spans.md) の実装のブランチの `0e20b33` で、行番号もこの版のものである。
再現のプログラム、試作のパッチ、試験の道具は、リポジトリに入れていない。

大きすぎる長さのプログラムは、メモリを使い切るおそれがある。
そのため、native と wasm の再現は、使うメモリを 20 ミリ秒ごとに見て、上限を超えたら止める道具（`cap.c`）の中で動かした。
上限は native が 1 GiB、Node.js が約 3 GB で、上限に達したものは無かった。

### 大きさの計算

長さから大きさを計算する所を、二つのバックエンドのランタイムで調べた。

| 計算 | native | wasm |
| --- | --- | --- |
| `ArrayNew`: `16 + 長さ * 8` | 64 ビット。長さ 2^61 から一周する（`crates/mimoid-native/src/aarch64.rs:3443`） | 長さの下位 32 ビットだけを使い、32 ビットで計算する。2^29 - 2 から一周する（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:2441`） |
| `BytesNew`: `16 + 8 の倍数への切り上げ` | 一周しても 2^63 以上になり、割り当てが失敗する | 同じく 32 ビット。2^32 - 23 から 2^32 - 1 で一周する（同 2691） |
| 文字列の連結: `16 + 二つの長さの和` | 一周しない。ただし、和が 2^32 以上だと、長さの欄に下位 32 ビットだけが入る（`aarch64.rs:2022`） | 一つの文字列が 2 GiB 未満なので、一周する前に割り当てが失敗する |
| `StrSlice`、整数の変換、正確な整数、閉包への適用 | 元の値の大きさか、小さい定数で決まり、一周しない | 同じ |

長さの欄は、どのバックエンドでも 32 ビットである（値の先頭から 8 バイト目）。
そのため、2^32 以上の長さは、大きさが一周しなくても正しく表せない。
wasm で長さ 2^32 + 1 の配列を作ると、長さ `1` の配列が返った。

`BytesCopy`、`BytesFill`、`BytesSetU32` は、範囲を長さの欄と比べてから書く。
長さの欄が塊の大きさと合っていれば、これらは外へ書かない。

### 再現

48 バイトの塊を二つ並べ、前の塊を解放してから配列を作り、後ろの塊が書き換わるかを見た。
「試作」は、「実装すること」の「IR とランタイム」を入れたものである。
x86_64 は、Linux のライブラリの命令列を macOS 向けに書き換え、Rosetta で動かした。
Linux と Windows の実機では動かしていない。

| 入力 | aarch64 | x86_64 | wasm | 試作 |
| --- | --- | --- | --- | --- |
| `ArrayNew` 2^61 + 4（wasm は 2^29 + 4） | 隣の 4 語を全て書き換え、`SIGSEGV` か `SIGBUS` | 同じ | 隣の 6 語を全て書き換え、`memory access out of bounds` | 書き換えずに失敗 |
| `ArrayNew` 2^61 - 1（wasm は 2^29 - 1） | 見た 4 語は変わらず、`SIGSEGV` か `SIGBUS` | 同じ | 見た 6 語は変わらず、`memory access out of bounds` | 書き換えずに失敗 |
| `ArrayNew` 2^60（wasm は 2^28） | 失敗 | 失敗 | 失敗 | 失敗 |
| `ArrayNew` 2^32 + 1 | 動かしていない | 動かしていない | 長さ `1` の配列 | 失敗（wasm） |
| `BytesNew` 2^32 - 1、2^32 - 23 | 動かしていない | 動かしていない | 長さの欄が大きい 16 バイトの塊。`BytesSet` が次の塊を書き換えた | 失敗（wasm） |
| `BytesNew` 2^63 - 1 | 失敗 | 失敗 | 動かしていない | 失敗 |
| `ArrayNew` -1、`BytesNew` -1 | 長さ `0` | 長さ `0` | 長さ `0` | 失敗 |
| `ArrayNew` 0、4 | 長さ `0`、`4` | 同じ | `4` は同じ。`0` は動かしていない | 変わらない |

「動かしていない」の native の行は、数 GiB の領域を実際に書くので避けた。

失敗の形は、ビルドの設定で分かれる。
`TrapMode::WasmTrap` では、native は停止命令で、wasm は `unreachable` で止まる。
`TrapMode::StructuredError` では、native の関数は `0` を返し、`__mimoid_last_error()` が `4` になる。

native の文字列の連結は、割り当ての失敗を調べない。
`StructuredError` のライブラリで、メモリの上限を超える連結をすると、番地 `0` へ書いて `SIGSEGV` か `SIGBUS` になった。
試作は、`0` を返して `4` を報告した。

### 試作の影響

試作で、mimoid 本体のワークスペースの試験を全て動かした。
553 件が通り、2 件が落ちた。
落ちた一つは、`adr0021_i1_i2_i3_refs_arrays_bytes_and_while` で、負の長さが `0` に丸まることを確かめている（`tests/mutable_loops_and_exceptions_adr0021.rs`）。
もう一つの `adr0010_i5_cross_elf64_link_and_cli_rejection_boundaries` は、試作の無い版でも落ちる。
言語のフロントエンドの試験は、動かしていない。

再現に使った、関数が四つの小さいライブラリの大きさは、wasm で 2 バイト、aarch64 で 40 バイト増えた。
時間は測っていない。
増える計算は、配列かバイト列を作るたびに比較が一つである。

### ほかの処理系の動き

本物の処理系を、GHC 9.10.3 と OpenJDK 27 は動かして、ほかはソースを読んで調べた。

| 言語 | 負の長さ | 大きすぎる長さ | 根拠 |
| --- | --- | --- | --- |
| Haskell の `newArray#`、`newByteArray#` | 決まりが無い。`newArray# -1` は止まらずにメモリを埋め、強制終了された。`newByteArray# -1` は、長さ `-1` の値を返した | 例外 `heap overflow` | 実行 |
| Haskell の `newArray (0, 2^61 + 3)`（`IOArray`） | 上端が下端より小さければ、長さ `0` | 例外 `heap overflow` | 実行 |
| OCaml の `Array.make`、`Bytes.create` | `Invalid_argument` | 2^54 - 1（`Bytes` は 2^57 - 9）を超えると `Invalid_argument`。それ以下で確保できなければ `Out_of_memory` | `runtime/array.c:244`、`runtime/str.c:72-79`、`stdlib/sys.ml.in:50-52` |
| OCaml の `Bigarray` | `Invalid_argument` | 要素の数の積があふれると `Out_of_memory` | `runtime/bigarray.c:234-243` |
| Scala 3（JVM） | `NegativeArraySizeException: -1` | `OutOfMemoryError` | Java の配列で実行 |
| F# の `Array.zeroCreate` | `ArgumentException` | 未確認 | `src/FSharp.Core/array.fs:63-67` |
| Koka の `vector` | 長さ `0` | 大きさを調べずに計算する | `kklib/include/kklib/vector.h:44-52` |
| Idris 2 の `newArray` | Scheme の `make-vector` に渡す。その動きは未確認 | 同じ | `src/Compiler/Scheme/Common.idr:647` |

ソースの版は、OCaml が `fa9d197`、Koka が `a73c1c10`、Idris 2 が `cecc1d5d9d`、F# が `775aac5` である。

### 今のフロントエンドの動き

長さを調べるのは、OCaml の一部だけである。

| 言語 | 今の動き |
| --- | --- |
| OCaml | `Array.make` と `Bytes.create` は、負の長さで `Invalid_argument` を投げる（`languages/ocaml/src/externs.rs:1770,1810`）。`Array.create_float -1` は長さ `0` を返す（同 1817）。`Array.make` の 2^61 + 4 は `SIGSEGV` |
| Haskell | `newArray# -1` は長さ `0`。2^61 + 4 は `SIGSEGV` |
| Scala 3、F# | `-1` は長さ `0`（`languages/scala3/src/lower.rs:5713`、`languages/fsharp/src/lower.rs:3948`） |
| Koka、Idris 2 | 長さをそのまま `ArrayNew` に渡す（`languages/koka/src/externs.rs:1218-1225`、`languages/idris2/src/lower.rs:2153,2223`）。動かしていない |

OCaml の `Bigarray.create` は、各次元の積を 64 ビットの掛け算で求め、あふれを調べない（`externs.rs:397`）。
[ADR 0081](0081-ocaml-sys-constants-and-bigarray-primitives.md) は、`Sys.max_array_length` と `Sys.max_string_length` を `max_int` とした。
理由は 64 ビットの長さを扱えることだったが、実際の長さの欄は 32 ビットである。

## 実装すること

[ADR 0222](0222-allocate-large-blocks-from-spans.md) と [ADR 0239](0239-reclaim-values-in-native-executables.md) の後に実装する。
0222 は、大きすぎる要求を失敗 `4` にする。
0239 は、native の実行形式でその失敗を文面と終了コード `70` にする。

### IR とランタイム

`ArrayNew` と `BytesNew` は、長さが次の範囲に無ければ、値を作らずに失敗 `4` にする。

| 演算 | native | wasm |
| --- | --- | --- |
| `ArrayNew` | `0` から 2^32 - 1 | `0` から 2^28 - 3 |
| `BytesNew` | `0` から 2^32 - 1 | `0` から 2^31 - 24 |

native の上限は、長さの欄に入る最大の値である。
wasm の上限は、値の大きさが 2^31 - 8 バイトに収まる最大の値で、0222 が受けいれる大きさに合わせる。

検査は、長さを 64 ビットの符号なしの数とみなして、上限と一度だけ比べる。
負の長さは大きな数になるので、同じ比較で外れる。
外れた長さでは、必ず失敗する大きさ（native は 2^63、wasm は `-1`）を割り当ての関数に渡す。
こうすると、上限の報告、`TrapMode`、解放の扱いが、メモリが足りないときと同じ経路を通る。

native の文字列の連結も、和が 2^32 - 1 を超えたら同じ失敗にする。
連結は、割り当てが `0` を返したら、値を書かずに `0` を返す。

`0` は、今までどおり長さ `0` の値を作る。

### フロントエンド

フロントエンドは、言語が例外や値を決めている長さを、`ArrayNew` と `BytesNew` の前に調べる。
例外は、[ADR 0170](0170-report-numeric-failures.md) の数の失敗と同じく `Throw` で投げる。
下の表に無い長さは、IR の失敗 `4` に任せる。

| 言語 | 負の長さ | 大きすぎる長さ |
| --- | --- | --- |
| Haskell | 失敗 `4` | 失敗 `4` |
| OCaml の配列と `Bytes` | `Invalid_argument`。引数の文字列は OCaml の関数ごとの名前にする | `Sys.max_array_length`、`Sys.max_string_length` を超えたら `Invalid_argument`。ほかは失敗 `4` |
| OCaml の `Bigarray` | 今と同じ `Invalid_argument` | 積が 2^32 - 1 を超えたら失敗 `4` |
| Scala 3 | `NegativeArraySizeException`。文面は長さの十進数 | 失敗 `4` |
| F# | `ArgumentException` | 失敗 `4` |
| Koka | 長さ `0` に丸めてから渡す | 失敗 `4` |
| Idris 2 | 失敗 `4` | 失敗 `4` |

OCaml の `Array.create_float`、`Array.make_float`、`Float.Array.create`、`Float.Array.make` にも、同じ検査を入れる。
`Sys.max_array_length` は 2^54 - 1、`Sys.max_string_length` は 2^57 - 9 とし、64 ビットの OCaml に合わせる。

`Bigarray` の積は、一度でも上限を超えたら、後の次元によらず失敗にする。
OCaml も、途中の積があふれた時点で例外を投げる。

リテラルや、ほかの配列の長さから決まる `ArrayNew` には、検査を足さない。

### 仕様

[仕様](../specifications.md)に、次の三つを書く。

- `ArrayNew` と `BytesNew` の長さの範囲と、外れたときの失敗。
- 言語ごとの、負の長さの扱い。
- `__mimoid_alloc` を呼ぶホストは、大きさの計算が一周しないことを自分で確かめる。wasm の引数は 32 ビットなので、JavaScript が 2^32 以上の数を渡すと、下位 32 ビットだけが届く。mimoid からは見分けられない。

### 前の決定との関係

この ADR は、次の部分を置き換える。

- [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) の `ArrayNew` と `BytesNew` の「`len <= 0` は長さ `0` に丸める」のうち、負の長さ。境界の表の `len <= 0` の行も同じである。
- [ADR 0081](0081-ocaml-sys-constants-and-bigarray-primitives.md) の `max_string_length` と `max_array_length` の値。

mcore-ir を作る外のフロントエンドにも、負の長さの変更が及ぶ。
負の長さを `0` とみなす言語は、自分で丸める。

## 実装しないこと

- 長さの欄を 64 ビットに広げること。値の先頭の形が変わり、ホストとの約束も変わる。
- 上限の中の長さで、メモリを多く使うことを防ぐこと。長さ 2^32 - 1 の配列は約 32 GiB を使う。プログラムが求めた量なので、メモリの上限（`ResourceLimits`）で止める。
- 失敗 `4` を、`HeapOverflow`、`Out_of_memory`、`OutOfMemoryError` として捕まえられるようにすること。配列のほかの割り当ての失敗と、まとめて決める必要がある。
- `Foreign.Marshal` の `mallocArray` の掛け算を調べること。バイト列への読み書きは範囲を調べるので、外へは書かない。

## 不変条件

- I1: `ArrayNew` と `BytesNew` は、長さが範囲に無ければ失敗 `4` になり、ほかの値を書き換えない。
- I2: 負の長さの `ArrayNew` と `BytesNew` は、必ず失敗で終わる。配列やバイト列を作らず、`__mimoid_heap_in_use()` を増やさず、メモリを埋めない。`StructuredError` の native では、値の代わりに `0` を返す。
- I3: 範囲の中の長さで値が返ったら、長さの欄はその長さと等しく、塊はその長さの要素を全て含む。
- I4: 文字列の連結が値を返したら、長さの欄は二つの長さの和と等しい。割り当てが失敗したら、値を書かずに失敗 `4` になる。
- I5: 各言語は、負の長さと大きすぎる長さで、「フロントエンド」の表のとおりに動く。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `ArrayNew` と `BytesNew` の `0`、`1` | 長さ `0`、`1` の値 | I3 |
| `-1`、-2^63 | 失敗 `4`。使用量は変わらない | I1, I2 |
| native の `ArrayNew` 2^32、2^60、2^61 - 1、2^61、2^61 + 4、2^63 - 1 | 失敗 `4` | I1 |
| native の `BytesNew` 2^32、2^63 - 1 | 失敗 `4` | I1 |
| wasm の `ArrayNew` 2^28 - 2、2^29 - 2、2^29 + 4、2^32、2^32 + 1 | 失敗 `4` | I1 |
| wasm の `BytesNew` 2^31 - 23、2^32 - 23、2^32 - 1、2^32 | 失敗 `4` | I1 |
| wasm の `BytesNew` 2^31 - 24 | 長さ 2^31 - 24 の値か、メモリが足りなければ失敗 `4` | I3 |
| メモリの上限を超える文字列の連結（`StructuredError`） | `0` が返り、`4` を報告する | I4 |
| OCaml の `Array.make`、`Bytes.create`、`Array.create_float` の `-1` | `Invalid_argument` を捕まえられる | I5 |
| OCaml の `Array.make` 2^54 | `Invalid_argument` | I5 |
| OCaml の `Array.make` 2^54 - 1 | 失敗 `4` | I1, I5 |
| OCaml の `Bigarray` の次元 2^32 と 2^32 | 失敗 `4` | I5 |
| Scala 3 の `new Array[Int](-1)`、F# の `Array.zeroCreate -1` | 表の例外 | I5 |
| Koka の長さ `-1` の `vector` | 長さ `0` | I5 |
| Haskell の `newArray# -1`、`newArray#` の 2^61 + 4 | 失敗 `4` | I2, I5 |
| Haskell の `listArray (0, -5) []` | 長さ `0`（今と同じ） | I5 |

## 受けいれ条件

- A1: 不変条件の表の入力が、aarch64-apple-darwin、x86_64-unknown-linux-gnu、wasm32-unknown-unknown のうち当てはまるもので、期待のとおりになる。
- A2: 既存の試験が通る。`len <= 0` を確かめる試験は、`0` と負の長さに分け、負の長さの期待を失敗に直す。試作で落ちた `adr0021_i1_i2_i3_refs_arrays_bytes_and_while` が当たる。
- A3: [予算](../budgets.md)と夜間の予算を超えない。

## テスト設計

- `crates/mimoid-native/tests/adr0258.rs`
  - `adr0258_i1_i2_unrepresentable_lengths_are_refused`: 二つの塊の間に空きを作り、表の native の長さで配列を作る。隣の塊と使用量が変わらないことを、C の側で確かめる。
  - `adr0258_i3_small_lengths_are_kept`: 長さ `0`、`1`、`31`、`8190` で、長さの欄と全ての要素を確かめる。
  - `adr0258_i4_append_reports_a_failed_allocation`: 小さいメモリの上限で連結する。
- `crates/mimoid-wasm/tests/adr0258.rs`
  - `adr0258_i1_i2_i3_wasm_lengths`: 表の wasm の長さを、一つのスレッドと複数のスレッドの構成で確かめる。
- 各言語の `languages/<言語>/tests/adr0258.rs`
  - `adr0258_i5_negative_and_huge_lengths`: 表の言語の行を確かめる。

native で和が 2^32 以上になる連結は、4 GiB を超えるメモリが要るので、自動の試験に入れない。
出した命令列に長さの検査があることを、`adr0258_i4_append_checks_the_length` で確かめる。

試験のプログラムは、検査が壊れてもメモリを埋めないように、使うメモリに上限を付けて起動する。
macOS では、`taskpolicy -m <MiB>` を起動する実行形式に付ける。
上限は子プロセスに引き継がれないので、C の実行形式と `node` のそれぞれに付ける。
Linux では `ulimit -v` を使う。
本物の GHC に負の長さを渡す比較は、試験に入れない。

## トレードオフ

負の長さを IR で失敗にすると、丸めに頼るフロントエンドは直す必要がある。
丸めを残す方法もあるが、フロントエンドの調べ忘れが長さ `0` の配列に化け、原因から離れた所で誤った値になる。
失敗にすれば、調べ忘れは作った所で止まる。

割り当ての関数に長さと要素の大きさを別々に渡し、そこで一周を調べる方法もある。
公開している `__mimoid_alloc` の引数は変えられないので、関数が一つ増える。
長さから大きさを決める所は三つだけなので、呼ぶ側で調べるほうが小さい。

失敗 `4` は、「長さが誤っている」のか「メモリが足りない」のかを区別しない。
どちらもその長さの配列を作れないという結果は同じで、本物の処理系の多くも同じ例外にまとめている。

## 参考文献

- [ghc/ghc `rts/PrimOps.cmm`](https://github.com/ghc/ghc/blob/9c726e1797/rts/PrimOps.cmm): `newByteArray#` などが、確保の失敗で `heapOverflow` を投げる。
- [ocaml/ocaml `runtime/array.c`](https://github.com/ocaml/ocaml/blob/fa9d197/runtime/array.c)、[`runtime/str.c`](https://github.com/ocaml/ocaml/blob/fa9d197/runtime/str.c)、[`runtime/bigarray.c`](https://github.com/ocaml/ocaml/blob/fa9d197/runtime/bigarray.c)、[`stdlib/sys.ml.in`](https://github.com/ocaml/ocaml/blob/fa9d197/stdlib/sys.ml.in)
- [dotnet/fsharp `src/FSharp.Core/array.fs`](https://github.com/dotnet/fsharp/blob/775aac5/src/FSharp.Core/array.fs)
- [koka-lang/koka `kklib/include/kklib/vector.h`](https://github.com/koka-lang/koka/blob/a73c1c10/kklib/include/kklib/vector.h)
- [idris-lang/Idris2 `src/Compiler/Scheme/Common.idr`](https://github.com/idris-lang/Idris2/blob/cecc1d5d9d/src/Compiler/Scheme/Common.idr)
