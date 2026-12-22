# ADR 0191: 文字でない符号を文字にしようとしたときに、実行を止める組み込みを足す

Status: accepted-pending

## 文脈

Unicode のスカラー値は、`0` から `0xD7FF` と `0xE000` から `0x10FFFF` の整数である。
サロゲート（`0xD800` から `0xDFFF`）、負の数、`0x10FFFF` より大きい数は、スカラー値ではない。
mimoid の中間表現では、文字は整数のままであり、どの整数も文字として渡せる。

しかし、フロントエンドの言語には、スカラー値だけを文字とするものがある。
`tett23/emet ADR 0153`（指示者が 2026-12-22 に採択）は、Haskell の `Char` を emet の `Char` に変える `toChar` と `toString` を足し、サロゲートに出会うと実行を止めると決めた。
Haskell の `Char` はサロゲートを持てるが、emet の `Char` は持てないためである。

mimoid には、この失敗を文字の誤りと分かる文面で知らせる方法が無い。
[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の後は、mimoid が知らない名前の組み込みを拒むので、emet だけでは足せない。
そこで、この ADR は、組み込み `__invalid_char` と、失敗の値 `13` を足す。

## 調査した事項

調査は 2026-12-22 に行った。
mimoid の行番号は、main の `4cd4380` のものである。
mimoid と emet の挙動はコードを読んで確かめ、動かしていない。

### 失敗の値と名前

値 `1` から `9` は、main の定数が使っている（`crates/mimoid-native/src/lib.rs:1032-1040`、`crates/mimoid-wasm/src/wasm_embed.rs:30-38`）。
値 `10` から `12` は、[ADR 0170](0170-report-numeric-failures.md)（`accepted-pending`、未実装）が使う。
したがって、空いている最小の値は `13` である。

失敗の組み込みの名前には、二つの形がある。

| 形 | 名前 |
| --- | --- |
| 失敗した操作に `fail` を付ける | `__match_fail`、`__assume_fail`（[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)） |
| 誤りの内容を書く | `__numeric_overflow`、`__division_by_zero`、`__integer_out_of_range`、`__fixed_width_overflow`（[ADR 0170](0170-report-numeric-failures.md)） |

`__invalid_char` は、二つめの形に合う。

### 失敗の組み込みが通る経路

足す場所は、次の 14 か所である。

| 番号 | 場所 | 足すもの |
| --- | --- | --- |
| 1 | `crates/mimoid-ir/src/builtins/backend.rs:8` | `BACKEND_BUILTINS` の組 |
| 2 | `crates/mimoid-ir/src/builtins/backend.rs:29` の後 | 名前の定数 |
| 3 | `crates/mimoid-ir/src/builtins.rs:4` | 名前の定数の再公開 |
| 4 | `crates/mimoid-ir/src/mssa/llir.rs:423` | `RuntimeFailure` の種類 |
| 5 | `crates/mimoid-ir/src/mssa/llir.rs:433` | `error_code` の値 |
| 6 | `crates/mimoid-ir/src/mssa/llir.rs:442` | `message` の文面 |
| 7 | `crates/mimoid-ir/src/mssa/llir.rs:450` | `ALL` の要素 |
| 8 | `crates/mimoid-ir/src/mssa/lower.rs:3549` | 名前から種類への対応 |
| 9 | `crates/mimoid-native/src/lib.rs:1040` の後 | ネイティブの定数 |
| 10 | `crates/mimoid-native/src/lib.rs:1043` | `native_runtime_fail_code` の対応 |
| 11 | `crates/mimoid-wasm/src/wasm_embed.rs:38` の後 | wasm の定数 |
| 12 | `crates/mimoid-wasm/src/wasm_embed.rs:41` | `wasm_runtime_fail_code` の対応 |
| 13 | `crates/mimoid-wasm/src/wasm_embed.rs:54,59` | `iovs` の要素の数と、`iov` の対応 |
| 14 | `crates/mimoid-wasm/src/wasm/mod.rs:849` | `iovs` の始めの値の要素の数 |

次の処理は、失敗の種類を区別しないので、変えない。

- 三つのコード生成の `RuntimeFail`（`crates/mimoid-native/src/aarch64.rs:8057`、`crates/mimoid-native/src/x86_64.rs:8318`、`crates/mimoid-wasm/src/wasm/codegen.rs:2749`）。ネイティブが文面を選ぶ処理も、`ALL` から作った表をたどるだけである（`aarch64.rs:4977`、`x86_64.rs:5311`）。
- 純粋さの推論。引数の無い組み込みを、名前によらず `PartialPure` とする（`crates/mimoid-ir/src/mcore/purity.rs:142`）。すぐ上の注釈は、組み込みを二つだけと書いているので直す。
- サンクを先に計算する変換。`TotalPure` の式だけを選ぶので、失敗の組み込みを含む式を先に動かさない（`crates/mimoid-ir/src/mcore/thunk.rs:458`）。
- 例外の解析。全ての組み込みを、例外を投げうるものとして扱う（`crates/mimoid-ir/src/mssa/lower.rs:887`）。余分な検査が入ることはあるが、誤った値にはならない。
- 共通部分式の除去と、使わない命令の削除。`RuntimeFail` は命令ではなく終端なので、対象にならない。関数の呼び出しの共通化は、`TotalPure` の関数だけを選ぶ（`crates/mimoid-ir/src/mssa/cfg.rs:1007`）。
- mcore-ir のバイナリ形式。組み込みは名前で書かれる。

C のソースを出力する経路と、mCore や mSSA を直接実行するインタプリタは、mimoid には無い。

### 言語ごとの、範囲の外の数の扱い

「言語」の列は、Haskell だけを GHC 9.14.1 で動かして確かめ、ほかは標準ライブラリのソースを読んだ。

| 言語 | 言語の挙動 | 今の mimoid の挙動 |
| --- | --- | --- |
| Haskell の `chr` | `-1` と `0x110000` は、捕まえられる例外。サロゲートは許す | 調べずに同じ整数を返す（`languages/haskell/lib/Data/Char.hs:63`、`languages/haskell/src/lower.rs:2196`） |
| Koka の `int/char` | 32 ビットの範囲に丸める（`lib/std/core/char.kk:66`） | 同じ（`languages/koka/src/externs.rs:1009`） |
| OCaml の `Char.chr` | `0` から `255` の外は、例外 `Invalid_argument`（`stdlib/char.ml:21-22`） | 名前で照合する経路は、調べずに同じ整数を返す（`languages/ocaml/src/lower.rs:3549`）。標準ライブラリの定義に解決したときは、その定義に従う |
| OCaml の `Uchar.of_int` | スカラー値でなければ、例外 `Invalid_argument`（`stdlib/uchar.ml:44-45`） | 標準ライブラリの定義に従う |
| F# の `char` | 下位 16 ビットを取る（`prim-types.fs:5283`）。サロゲートは許す | 調べずに同じ整数を返す（`languages/fsharp/src/lower.rs:5196`） |
| Scala 3 の `toChar` | 下位 16 ビットを取る（JVM の仕様からの判断）。サロゲートは許す | 名前の照合に `toChar` が無い |
| Idris 2 の `cast` | Chez の実装は、スカラー値でなければ `'\0'` にする（`support/chez/support.ss:152-158`） | 調べずに同じ整数を返す（`languages/idris2/src/lower.rs:2053`） |
| emet の `Char.chr` | 型が `Int -> Maybe Char` で、スカラー値でなければ `Nothing`（emet `4d3ab5a` の `src/eval.rs:13609-13617`） | 確かめていない |

範囲の外の数で、捕まえられない失敗としてプログラムを止める言語は、この中に無い。
今この組み込みを必要とするのは、`tett23/emet ADR 0153` の `toChar` と `toString` だけである。

文字を文字列に変える `PrimOp::CharToStr` は、スカラー値でない数を U+FFFD に置き換える（`aarch64.rs:3781`、`x86_64.rs:4018`、`crates/mimoid-wasm/src/wasm/runtime_emit.rs:3205`）。
この置き換えは、止まらない言語の出力に使われている。

## 実装すること

### 組み込み `__invalid_char`

`BACKEND_BUILTINS` に、引数の無い組み込み `__invalid_char` を足す。
この組み込みは、値を返さずに実行を止める。

| 組み込み | 値 | 文面 |
| --- | --- | --- |
| `__invalid_char` | `13` | `mimoid: runtime error 13: character is not a Unicode scalar value\n` |

`__match_fail` と同じ形で、`SsaTerm::RuntimeFail` に下ろす。
出力の種類ごとの終わり方は、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) が `RuntimeFail` に定めたとおりとする。
実行形式は終了コード `70` で終わる。
純粋さは、ほかの失敗の組み込みと同じ `PartialPure` とする。
したがって、使わない値の計算の中では、消えてよい。

### フロントエンドの分担

範囲は、フロントエンドが調べる。
mimoid は、組み込みに達したら止めるだけである。
スカラー値だけを文字とする言語は、`n < 0`、`n > 0x10FFFF`、`0xD800 <= n <= 0xDFFF` のどれかが成り立つときに、この組み込みに分岐する。
今の mimoid の `chr` は範囲を調べないので、Haskell の `Char` にはサロゲートのほかに、負の数と `0x10FFFF` より大きい数も入りうる。
したがって、emet の `toChar` と `toString` も、三つの条件を全て調べる。

範囲の外の数を例外にする言語は、この組み込みではなく `Throw` を使う。
[ADR 0170](0170-report-numeric-failures.md) が数の失敗に定めた分担と同じである。

Haskell の `chr` にも、この組み込みを使わない。
理由は二つある。

- GHC の `chr` はサロゲートを許す。この組み込みの文面は、サロゲートも誤りとする言語のものである。
- GHC の `chr` の範囲の失敗は、`catch` で捕まえられる例外である。この組み込みの失敗は、捕まえられない。

### ほかの ADR との順序

[ADR 0170](0170-report-numeric-failures.md) と、どちらを先に実装してもよい。
先に実装しても、値は `13` とし、`10` から `12` を空けておく。
[ADR 0170](0170-report-numeric-failures.md) は `ALL` の要素を 6 個と書くが、この ADR の実装の後は、1 個増える。
wasm の `iovs` の要素の数は、数字で書かずに `RuntimeFailure::ALL.len()` から決める。

### 文書

[仕様](../specifications.md)のエラーの値の一覧に `13 = InvalidChar` を、組み込みの説明に `__invalid_char` を足す。
`README.md` と `README.ja.md` の、失敗の組み込みの説明にも足す。

## 実装しないこと

- mimoid の言語のフロントエンドの変更。調査した事項の表にある言語との違いは、言語ごとの ADR で直す。
- 文字の範囲を調べる命令を足すこと。フロントエンドが、今ある比較で調べる。
- `PrimOp::CharToStr` の、U+FFFD への置き換えの変更。
- 誤った数や、ソースの位置を文面に入れること。
- emet の `toChar` と `toString`。`tett23/emet ADR 0153` で実装する。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/builtins/backend.rs
// BACKEND_BUILTINS に加える
("__invalid_char", 0),

/// Builtin reached when a number is not a Unicode scalar value; stops the program.
pub const INVALID_CHAR_BUILTIN: &str = "__invalid_char";

// crates/mimoid-ir/src/mssa/llir.rs の RuntimeFailure に加える
InvalidChar, // 13

// crates/mimoid-native/src/lib.rs
pub(crate) const NATIVE_ERR_INVALID_CHAR: u64 = 13;

// crates/mimoid-wasm/src/wasm_embed.rs
pub(crate) const ERR_INVALID_CHAR: i32 = 13;
// WasmRuntimeFailExe
pub(crate) iovs: [i32; RuntimeFailure::ALL.len()],
```

## 不変条件

- I1: `__invalid_char` に達した macOS と Linux のネイティブと wasm32-wasip1 の実行形式は、`TrapMode` と計量の設定によらず、終了コード `70` で終わり、標準エラー出力に上の文面をちょうど 1 回書き、`main` の値を標準出力に書かない。
- I2: 計量が有効なネイティブのライブラリを `TrapMode::StructuredError` で作ると、`__invalid_char` に達した関数は `0` を返し、その後の `__mimoid_last_error()` は `13` を返す。
- I3: 取らない分岐と、評価しないサンクの中の `__invalid_char` は、最適化の有無によらず、プログラムを止めない。
- I4: `RuntimeFailure::ALL` の全ての種類で、ネイティブと wasm のエラーの値は `error_code` と同じであり、文面はその値を含み、二つの種類が同じ値を使わない。
- I5: `TryCatch` は、`__invalid_char` の失敗を捕まえない。
- I6: `__invalid_char` を含まないプログラムの標準出力、標準エラー出力、終了コードは、この ADR の前と同じである。

次の表の `check n` は、「フロントエンドの分担」の条件が成り立てば `__invalid_char` に分岐し、成り立たなければ `n` を返す関数である。
「停止」は、I1 の文面と終了コードで終わることを表す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `check 0` | `0`、終了コード `0` | I3 |
| `check 0xD7FF`（サロゲートの一つ前） | `55295`、終了コード `0` | I3 |
| `check 0xD800`、`check 0xDFFF` | 停止 | I1 |
| `check 0xE000`（サロゲートの一つ後） | `57344`、終了コード `0` | I3 |
| `check 0x10FFFF`（ちょうど収まる） | `1114111`、終了コード `0` | I3 |
| `check 0x110000`（一つあふれる）、`check (-1)` | 停止 | I1 |
| 評価しないサンクの中の `check 0xD800` | サンクを使わない式の値 | I3 |
| `TryCatch` の本体で正格に計算し、値を使う `check 0xD800` | 停止。捕まえた側の値にならない | I1, I5 |
| ネイティブのライブラリ、`StructuredError`、計量が有効、`check 0xD800` | 戻り値 `0`、`__mimoid_last_error()` が `13` | I2 |
| `__match_fail` に達する `main` | `runtime error 7`、終了コード `70` | I4, I6 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin、x86_64-unknown-linux-gnu、wasm32-wasip1 で期待のとおりになる。ライブラリの行は、ネイティブだけで確かめる。
- A2: 既存の試験が通る。`crates/mimoid-ir/tests/adr0163.rs:106` の、`BACKEND_BUILTINS` の全ての組を書いた試験には、新しい組を足す。
- A3: 「文書」の節の変更が、[仕様](../specifications.md)と二つの README にある。

## テスト設計

- `crates/mimoid-native/tests/adr0191.rs` と `crates/mimoid-wasm/tests/adr0191.rs`
  - `adr0191_i1_invalid_char_reports_and_exits_70`
  - `adr0191_i2_library_sets_last_error`（ネイティブだけ）
  - `adr0191_i3_untaken_invalid_char_does_not_stop`: 最適化の有無の両方で確かめる。
  - `adr0191_i5_try_catch_does_not_catch_invalid_char`
- `crates/mimoid-native/src/lib.rs` と `crates/mimoid-wasm/src/wasm_embed.rs` の単体試験
  - `adr0191_i4_error_values_match_and_are_distinct`
- I6 は、既存の試験（`adr0163.rs`、`adr0167.rs` など）で確かめる。

## トレードオフ

失敗の値を一つ増やす代わりに、利用者は文面だけで文字の誤りと分かる。
ほかの案は、次の理由で採らない。

| 案 | 利点 | 採らない理由 |
| --- | --- | --- |
| 値を受け取る汎用の組み込み `__fail(code)` | 次の失敗を足すとき、組み込みの名前が増えない | 値と文面の対応は、どのみち mimoid に要る。知らない値をビルドで拒む検査も要る。`__match_fail` などの名前の組み込みと、二つの形が並ぶ |
| 文面も受け取る汎用の組み込み | mimoid を変えずに失敗を足せる | 組み込みの引数は値の式なので、定数の文字列を運ぶ新しい形が要る。同じ失敗の文面と値が、フロントエンドごとに分かれうる |
| emet だけで済ませる（`__assume_fail` を使う） | mimoid を変えない | 文面が `assumption failed` になり、文字の誤りと分からない |
| emet だけで済ませる（`Throw` を使う） | mimoid を変えない | 文面が `uncaught exception` になる。Haskell の `catch` で捕まえられる |
| `__integer_out_of_range` を使う | 値を増やさない | 文面が `integer out of 64-bit range` であり、サロゲートの説明にならない |

汎用の組み込みは、失敗の種類が増え続けるときに、もう一度比べる。
この組み込みは引数を持たないので、後で汎用の組み込みに置き換えても、emet の変更は名前だけで済む。

`RuntimeFail` を持つプログラムは、使わない種類の文面も全て持つ。
このため、`__invalid_char` を使わないプログラムでも、`__match_fail` などがあれば、文面のデータ（66 バイトを 8 の倍数にそろえた 72 バイト）と、ネイティブの振り分けの命令か wasm の 8 バイトの表の分だけ大きくなる。
使う種類の文面だけを入れる変更は、この ADR では行わない。

## 参考文献

- [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)、[ADR 0167](0167-report-uncaught-exceptions.md)、[ADR 0170](0170-report-numeric-failures.md)
- `tett23/emet ADR 0153`（`docs/adr/0153-keep-haskell-types-distinct.md`）
- The Unicode Standard, D76 Unicode scalar value. <https://www.unicode.org/versions/latest/core-spec/chapter-3/>
- `koka-lang/koka` `a73c1c10`: `lib/std/core/char.kk:65-69`
- `ocaml/ocaml` `fa9d197`: `stdlib/char.ml:21-22`、`stdlib/uchar.ml:44-46`
- `dotnet/fsharp` `775aac5`: `src/FSharp.Core/prim-types.fs:5277-5283`
- `scala/scala3` `7cb8343631`: `library/src/scala/Int.scala:29`
- `idris-lang/Idris2` `cecc1d5d9d`: `support/chez/support.ss:152-158`、`libs/prelude/Prelude/Cast.idr:192-197`
