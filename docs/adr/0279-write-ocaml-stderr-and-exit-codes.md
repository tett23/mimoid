# ADR 0279: OCaml の標準エラー出力と `exit`、捕まえない例外の終わりかたを決める

Status: superseded [{"part":"位置の組を持つ三つの例外の、引数の書きかた（3 節）","by":["docs/adr/0308-stop-when-no-pattern-matches.md"],"kind":"supplement"}]

## 文脈

`mimoid-ocaml` で作ったプログラムは、標準エラー出力に何も書かない。
`prerr_endline` や `Printf.eprintf` の文字は、標準出力に混ざる。
シェルでエラーの文面だけを分けることも、出力を次のコマンドに渡すこともできない。

`exit` を呼ぶと、指定した終了コードではなく、対応していない `external` の失敗で止まる。
捕まえない例外で終わるときは、壊れた文字を標準出力に書き、終了コードは `1` になる。
OCaml では、文面を標準エラー出力に書き、終了コードは `2` である。

この三つは、どれもプログラムの外から見える終わりかたである。
この ADR は、これらを OCaml に合わせる。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
mimoid は main の `aec5f0a2` に、浮動小数点数のビットの演算を足した `94357e4d` で、行番号もこの版のものである。
OCaml の動きは、OCaml 5.5 の手引きと、ocaml/ocaml の `fa9d1970` のソースと試験の期待値を根拠にする。
境界の表の期待は、この版（5.7.0+dev0）を手元でビルドした `ocamlopt` で確かめた。

### OCaml の決まり

| 事柄 | 決まり | 根拠 |
| --- | --- | --- |
| `prerr_string` など | 標準エラー出力に書く | 手引きの `Stdlib`[^stdlib] |
| `exit n` | `at_exit` で登録した関数を呼び、出力を書き切り、`n` を OS に返して終わる | 同じ |
| 普通に終わる | `exit 0` と同じ | 同じ |
| 捕まえない例外で終わる | `exit 2` と同じ | 同じ |
| `at_exit` | 後に登録したものから先に呼ぶ | 同じ |
| 捕まえない例外の文面 | `at_exit` の関数の後に、`Fatal error: exception <例外>` を標準エラー出力に書く | `runtime/printexc.c:112-135`[^printexc] |

例外の文面は、宣言したモジュールの名前を、外側から順に付ける。
`main.ml` の `M` の中で宣言した `Q` は、`Main.M.Q` になる。
関数の中で `let exception` で宣言した例外には、付かない。
試験の期待値には、`Stdlib.Exit`、`Backtrace.Error("b")`、`Assert_failure("assert_location.ml", 6, 4)` がある（`testsuite/tests/backtrace/backtrace.reference:3`、`parsing/assert_location.reference:1`）。
OCaml が組み込みで持つ `Not_found` や `Failure` には、モジュールの名前が付かない。

引数は、文字列と、整数として持つ値（`int`、`char`、`bool` など）だけを書き、ほかの値は `_` にする（`runtime/printexc.c:53-103` の `caml_format_exception`）。
ただし、`Printexc` を使うプログラムでは、`Printexc.to_string` の文面になる。

`exit` は例外ではないので、`try exit 3 with _ -> …` の腕には届かない。

### 今の下ろしかた

出力の `external`（`caml_ml_output` など）は、書く先の番号を捨て、ホスト効果 `rt_putstr` で標準出力に書く。
注釈にも、標準エラー出力のホスト効果は無いので同じ所に書く、とある（`languages/ocaml/src/externs.rs:1248`）。
`Printf.eprintf` と `Format.eprintf` は、`printf` と同じ腕で下ろす（`languages/ocaml/src/lower.rs`）。
`Format` の最小の実装も、`err_formatter` を標準出力に書く（`languages/ocaml/src/stdlib.rs`）。

標準エラー出力に書けるホスト効果は、今はある。
[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) の `rt_hput_bytes` は、番号、バイト列、長さを取る。
Haskell の出力が使っている（[ADR 0196](0196-write-haskell-handles-to-their-own-files.md)）。

`exit` は、`%atomic_load` で止まる。
`exit` が呼ぶ `at_exit` の表を、`stdlib.ml` が `%atomic_load` と `%atomic_cas` で読み書きするためである（`stdlib.ml:553-580`）。
その先の `caml_sys_exit` も、表に無い。

入口の関数 `mimoid_entry` は、例外を受け取ると、その値を文字列として `rt_putstr` に渡し、`1` を返す（`languages/common/src/ir.rs` の `make_mimoid_entry`）。
OCaml の例外は構築子なので、壊れた文字が出る。
`mimoid_entry` の値は、実行形式の終了コードになる。

### 今の動き

| プログラム | 今の標準出力 | 今の終了コード | OCaml の終了コード |
| --- | --- | --- | --- |
| `Printf.eprintf "E"`、`prerr_string "E"`、`output_string stderr "E"` | `E` | `0` | `0` |
| `exit 3` | `` unsupported external `%atomic_load` `` | `1` | `3` |
| `failwith "boom"` | 壊れた文字 | `1` | `2` |

### 試作

1 節と 2 節を試作し、15 本を、最適化したネイティブ、最適化を切ったネイティブ、wasm32-wasip1（Node で実行）で動かした。
どれも、標準出力、標準エラー出力、終了コードが、期待のとおりになった。
`prerr_string`、`output_char stderr`、三つの `eprintf` の形、`exit` の 6 本、捕まえない例外の 4 本を含む。

3 節の文面は、`Failure("boom")` と `Not_found` だけを試作した。
利用者が宣言した例外は `_`、`Assert_failure` は引数の無い形になる。
モジュールの名前と引数を書く処理は、試作していない。

[ADR 0285](0285-run-ocaml-top-level-bindings-once.md) の試作と合わせると、`at_exit` に登録した二つの関数が、`exit 3` で逆の順に呼ばれた。
普通の終わりと、捕まえない例外では、確かめていない。

### 前の ADR が決めたこと

| ADR | 決めたこと |
| --- | --- |
| [0190](0190-check-the-type-of-haskell-exceptions.md) | Haskell の捕まえない例外と `exitWith` の終了コード。`exitWith` は GHC と同じく例外である |
| [0234](0234-report-runtime-failures-from-language-executables.md) | 言語のコマンドが作る実行形式は、中間表現の失敗を、文面と `70` で知らせる |
| [0256](0256-follow-ocaml-printf-formats.md) | OCaml の書式の読みかたと変換。書く先は決めない |
| [0259](0259-stop-on-unsupported-externals.md) | 対応していない `external` を、捕まえられない失敗にする |

## 実装すること

### 1. 標準エラー出力に書く

出力の `external` は、書く先の番号を見る。

| 番号 | 書きかた |
| --- | --- |
| `1` | 今と同じく `rt_putstr` |
| `2` | `rt_hput_bytes` に、番号 `2`、バイト列、長さを渡す |

`Printf.eprintf`、`Format.eprintf`、`Format.err_formatter` も、番号 `2` に書く。
`Printf.fprintf` は、渡された番号に書く。

標準出力を `rt_putstr` のままにするのは、ライブラリを埋め込む利用者が、この関数だけを用意しているためである。
入口の関数を持たないライブラリ（`--export`）では、標準エラー出力に書くものだけが `rt_hput_bytes` を必要とする。
実行するプログラムは、3 節の入口の関数が使うので、いつも必要とする。

書いたバイトはためない。
`flush` は、今と同じく何もしない。
書けなかったときも、今の標準出力と同じく、例外にしない。

### 2. `exit`

`caml_sys_exit n` は、内部の構築子 `Exit(n)` を投げる。
この構築子は、利用者のコードの例外の腕には届かない。

- `try … with` と、`match` の例外の腕は、初めに `Exit` かを調べ、そうなら投げ直す。
- 入口の関数だけが、`Exit(n)` を受け取り、`n` の下位 8 ビットを終了コードにする。

[ADR 0278](0278-match-exceptions-in-ocaml.md) が、合わない例外を投げ直す腕を足す。
この ADR は、その前に、`Exit` を投げ直す腕を一つ足す。

`exit` は、`Fun.protect` の `finally` も呼ばない。
`Fun.protect` は、関数が戻ったときと例外を投げたときにだけ `finally` を呼び（`stdlib/fun.ml`）、OCaml の `exit` はどちらも起こさないからである。

ほかの言語から OCaml の関数を呼ぶとき、`Exit` は、その言語の例外として伝わる。
ライブラリの関数が、埋め込んだプログラムを終えることは無い。

終了コードを下位 8 ビットにするのは、macOS と Linux の `exit` と同じ値にし、wasm でも同じにするためである。

`exit` が使う `%atomic_load` と `%atomic_cas` を、表に足す。
意味は、[ADR 0277](0277-assign-ocaml-mutable-fields.md) の `%atomic_load_loc`、`%atomic_cas_loc` と同じである。

### 3. 捕まえない例外

OCaml の入口の関数は、`make_mimoid_entry` を使わず、別に作る。
`Exit` でない例外を受け取ると、`at_exit` の関数を呼び、次の文面を標準エラー出力に書き、`2` を返す。

```text
Fatal error: exception <例外>
```

`<例外>` は、次の形にする。

| 例外 | 形 |
| --- | --- |
| 組み込みの例外で、引数が無い | `Not_found` |
| `main.ml` の最上位で宣言した例外で、引数が無い | `Main.E` |
| `main.ml` のモジュール `M` で宣言した例外で、引数が無い | `Main.M.E` |
| 引数がある | `Main.E(1, "b", _)`。区切りは `, ` |

引数は、宣言の型で書きかたを決める。
`int`、`char`、`bool` は整数で、`string` は `"` で囲んで中の文字を変えずに、ほかの型は `_` で書く。
OCaml は値の形で決めるので、型変数や別名の型では、OCaml が値を書くところに `_` を書くことがある。
OCaml は文面を 255 バイトで切るが、mimoid は切らない。

例外の名前は、入口を作るときに見える、全ての入力の公開の例外から引く。
そこに無い例外（関数の中で宣言したものなど）は、`_` と書く。
OCaml は、関数の中の例外も `L(3)` のように名前と引数を書くので、ここは違いが残る。

`Printexc` を使うプログラムの文面には、合わせない。
`Printexc.to_string` は、値の形をたどる `Obj.size` などを要るからである。

### 4. `at_exit`

`at_exit` の表は、`stdlib.ml` の最上位の値 `exit_function` にある。
今の `mimoid-ocaml` は、最上位の値を、参照するたびに作り直す。
そのため、登録した関数は失われる。

この ADR は、二つの段に分ける。

| 段 | 内容 | 前提 |
| --- | --- | --- |
| 1 | 1 節から 3 節。`at_exit` の関数は呼ばれない | 0278 |
| 2 | 普通に終わるときと、捕まえない例外で終わるときに、`do_at_exit` を呼ぶ | [ADR 0285](0285-run-ocaml-top-level-bindings-once.md) |

段 1 の `exit` は、`stdlib.ml` のとおり `do_at_exit` を呼ぶ。
呼んだ先の表が空なので、段 1 では何も起きない。
段 2 の前提の ADR が入れば、`exit` は、変えずに正しく動く。

### 5. 終了コードの一覧

| 終わりかた | 終了コード | 文面 |
| --- | --- | --- |
| 普通に終わる | `0` | なし |
| `exit n` | `n` の下位 8 ビット | なし |
| 捕まえない例外 | `2` | `Fatal error: exception …` |
| 中間表現の失敗（数の超過、メモリー不足など） | 0234 が決める `70` | `mimoid: runtime error …` |
| 対応していない `external` | 0259 と 0234 が決める | 同じ |

`exit 2` と捕まえない例外、`exit 70` と中間表現の失敗は、終了コードだけでは見分けられない。
文面の有無で見分ける。

### 6. 0256 との順

0256 は、書式を文字列に変える所を変える。
この ADR は、できた文字列を書く所を変える。
どちらを先に実装してもよい。
0256 の `%a` が `eprintf` で受け取る出力先は、この ADR の番号 `2` になる。

### 7. 文書

[仕様](../specifications.md)の OCaml の節に、書く先と、5 節の表を書く。

## 実装しないこと

- 標準出力を、終わりまでためること。端末で標準出力と標準エラー出力が混ざる順は、OCaml と違うことがある。
- 書けなかったときに `Sys_error` を投げること。
- ファイルを開いて書くこと（`open_out`）。
- `Printexc.set_uncaught_exception_handler` と、例外の起きた位置を出すこと。
- ほかの言語の入口の関数を変えること。

## 型とデータ構造

```rust
/// 番号 `ch` に `s` を書く式。`ch` が定数なら、片方だけが残る。
fn put_to(f: &mut Fresh, ch: FrontendExpr, s: FrontendExpr) -> FrontendExpr;

/// 例外の文面を作るための、宣言の情報。
struct ExceptionShape {
    /// 文面に書く名前（`Not_found`、`Main.M.E`）。
    printed: String,
    tag: u32,
    args: Vec<ArgShape>,
}

enum ArgShape {
    /// `int`、`char`、`bool`。
    Int,
    Str,
    Other,
}

/// OCaml の入口。値は終了コードになる。
fn ocaml_entry(target: &str, exceptions: &[ExceptionShape]) -> FrontendFunc;
```

## 不変条件

- `I1`: 標準エラー出力に書く関数の文字は、標準エラー出力にだけ、書いた順に出る。
- `I2`: 標準エラー出力に書かない関数だけを公開する、`--export` のライブラリは、`rt_hput_bytes` を取り込まない。
- `I3`: `exit n` は、続きの処理を実行せず、`n` の下位 8 ビットを終了コードにして終わる。
- `I4`: `exit` は、OCaml のどの例外の腕にも届かない。
- `I5`: 捕まえない例外で終わるプログラムは、3 節の文面を標準エラー出力に一度だけ書き、`2` で終わる。標準出力には、何も足さない。
- `I6`: 普通に終わるプログラムは、`0` で終わる。
- `I7`（段 2）: `at_exit` の関数は、普通の終わり、`exit`、捕まえない例外のどれでも、後に登録したものから一度ずつ呼ばれる。

どのプログラムも、初めに `print_string "a"` を実行する。

| 入力 | 標準出力 | 標準エラー出力 | 終了コード | 不変条件 |
| --- | --- | --- | --- | --- |
| `prerr_string "E"`、`prerr_int 4`、`output_char stderr 'F'` | `a` | `E4F` | `0` | I1 |
| `Printf.eprintf "E%d" 3`、`Format.eprintf`、`Printf.fprintf stderr` | `a` | `E3` | `0` | I1 |
| `print_string "b"` | `ab` | なし | `0` | I6 |
| `exit 3; print_string "b"` | `a` | なし | `3` | I3 |
| `exit 0`、`exit 256`、`exit (-1)` | `a` | なし | `0`、`0`、`255` | I3 |
| `try exit 3 with _ -> print_string "c"` | `a` | なし | `3` | I4 |
| `match exit 3 with () -> () \| exception _ -> print_string "c"` | `a` | なし | `3` | I4 |
| `failwith "boom"` | `a` | `Fatal error: exception Failure("boom")` | `2` | I5 |
| `raise Not_found` | `a` | `Fatal error: exception Not_found` | `2` | I5 |
| `main.ml` で宣言した `E of int * string * float` の `E (1, "b", 1.5)` | `a` | `Fatal error: exception Main.E(1, "b", _)` | `2` | I5 |
| `at_exit` に `x`、`y` を書く関数を順に登録して、`exit 3`、普通の終わり、`failwith "boom"` | `ayx` | 三つ目だけ `Fatal error: exception Failure("boom")` | `3`、`0`、`2` | I7 |

`I2` は、`let f x = print_int x` を `--export` で公開したライブラリの、取り込みの一覧で確かめる。

## 受けいれ条件

- `A1`: 境界の表の、段 1 の行が、ネイティブと wasm32-wasip1 で、同じ結果になる。
- `A2`: `Assert_failure` の文面が、`testsuite/tests/parsing/assert_location.reference` の 1 行目と同じになる。
- `A3`: 今の OCaml の試験が、全て通る。標準エラー出力の文字を標準出力で待つ試験は、待つ先を直す。

## テスト設計

試験は `languages/ocaml/tests/adr0279.rs` に置く。

- `adr0279_i1_error_output_goes_to_stderr`
- `adr0279_i2_libraries_without_stderr_do_not_import_it`
- `adr0279_i3_exit_sets_the_code`
- `adr0279_i4_handlers_do_not_see_exit`
- `adr0279_i5_uncaught_exceptions_exit_2`
- `adr0279_i6_normal_end_exits_0`
- `adr0279_i7_at_exit_runs_in_reverse_order`（段 2）
- `adr0279_a2_assert_failure_text`

## トレードオフ

`exit` を例外で作るので、`try` の腕ごとに、タグの比較が一つ増える。
プロセスを終えるホスト効果を足せば、この比較は要らない。
しかし、埋め込んだプログラムを終えてしまい、wasm のホストにも新しい関数を求める。

例外を受け取る処理が OCaml のほかの言語にあると、`exit` はそこで止まりうる。
言語をまたいで `exit` を呼ぶ使いかたは、まれだと考える。

## 参考文献

[^stdlib]: The OCaml Manual 5.5, “Module `Stdlib`”, `exit`, `at_exit`, `prerr_string`. <https://ocaml.org/manual/5.5/api/Stdlib.html>（2026-12-24 閲覧）
[^printexc]: ocaml/ocaml `fa9d1970bd42b27a9ea42f36fc6582e9ff631d79`, `runtime/printexc.c`. <https://github.com/ocaml/ocaml/blob/fa9d1970bd42b27a9ea42f36fc6582e9ff631d79/runtime/printexc.c>
