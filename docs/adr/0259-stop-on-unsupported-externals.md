# ADR 0259: 実装の無い `external` と `extern` の呼び出しを、プログラムが捕まえられない失敗にする

Status: accepted

## 文脈

mimoid の OCaml と Koka は、標準ライブラリを元のソースから作る。
そのソースは、C で書かれた関数を、OCaml では `external`、Koka では `extern` という宣言で呼ぶ。
mimoid は、よく使う宣言だけを自分の表に持ち、表に無い宣言を「実装の無い宣言」として扱う。

[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) は、実装の無い宣言を呼んだときに例外を投げると決めた。
呼ばなければ何も起きないので、一部だけを使うプログラムを動かせる。

しかし、その例外は、プログラムの `try` が捕まえる。
OCaml の `try float_of_string s with _ -> …` のように、失敗を別の値に変える書きかたは多い。
このとき、mimoid に実装が無いことが、「入力が誤っていた」という普通の結果に見えてしまう。
例外の種類を選ぶ `try` では、ネイティブのプロセスが不正な番地を読んで落ちる。

この ADR は、実装の無い宣言の呼び出しを、プログラムが捕まえられない失敗に変える。
呼ばなければ何も起きないことは、変えない。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は main の `fcb778f` で、行番号もこの版のものである。
OCaml は、同じ版のソース（`c7b6787`）から作った 5.5.2 のバイトコード版である。

### 今の結果

`string_of_float` は `caml_format_float` を、`float_of_string` は `caml_float_of_string` を呼ぶ。
どちらも表に無い。

| OCaml のプログラム | OCaml 5.5.2 | mimoid |
| --- | --- | --- |
| `try string_of_float 1.5 with _ -> "caught"` | `1.5` | `caught`、終了コード `0` |
| `try Some (float_of_string "1.5") with _ -> None` を表示する | `some` | `none`、終了コード `0` |
| `try string_of_float 1.5 with Not_found -> "NF" \| Failure m -> "F:" ^ m` | `1.5` | ネイティブは出力なし、`139`（`SIGSEGV`）。wasm は出力なしで、正常に終わる |
| `string_of_float 1.5` を `try` の外で呼ぶ | `1.5` | `` unsupported external `caml_format_float` ``。ネイティブの終了コードは `1` |

全ての行を、ネイティブと wasm の両方で動かした。
wasm は、`rt_putstr` を渡した node で動かした。

Koka でも同じである。
この環境には Koka の処理系が無いので、mimoid だけを動かした。
`g` は、表に無い `extern` である。

| Koka のプログラム | mimoid（ネイティブと wasm） |
| --- | --- |
| `try(fn(e) { println("caught") }) { println(g(1)) }` | `caught` を書いて、正常に終わる |
| 上の本体を `finally({ println("fin") })` で包む | `fin`、`caught` を書いて、正常に終わる |
| `println(g(1))` | `` unsupported extern `k3/g` ``。ネイティブの終了コードは `1` |

### 原因

実装の無い宣言は、共通の関数 `stub_extern_func`（`languages/common/src/ir.rs:501-506`）が、文字列を投げる関数にする。
OCaml は `languages/ocaml/src/lower.rs:2270`、Koka は `languages/koka/src/lower.rs:1230` から、これを呼ぶ。

投げる値が文字列であることが、`139` の原因と見られる（推測）。
OCaml の例外は構築子の値であり、`try` の各節は、投げられた値を構築子として読む。
文字列には構築子の番号が無い。

### 影響する宣言の数

OCaml の標準ライブラリの 60 ファイルには、`external` が 599 ある。
そのうち、表に無いものは 241（187 種類）である。
193 は、呼ぶだけのプログラムを一つずつ作って動かし、自分の名前の文面で終わることを確かめた。
残りの 48 は、モジュールの外から呼べないか、同じ名前の別の定義に隠れているので、表に無いことだけを確かめた。

使わなければ止まらないことも確かめた。
`infinity` を、使わない最上位の値と、呼ばない関数に書いたプログラムは、OCaml と同じ出力で終わる。

### 捕まえられない失敗の仕組み

中間表現には、文面を書いて止まり、`TryCatch` が捕まえない組み込みがある。
[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) が仕組みを作り、[ADR 0170](0170-report-numeric-failures.md) と [ADR 0191](0191-stop-on-invalid-characters.md) が組み込みを足した。
失敗の値は `13` まで使っている（`crates/mimoid-native/src/lib.rs:1133-1145`）。

今ある失敗の組み込みは、値を使わない計算の中では消えてよい（[ADR 0170](0170-report-numeric-failures.md) の「実装すること」）。
一方、`Throw` と `TryCatch` は、値を使わなくても消えない（`crates/mimoid-ir/src/mcore/purity.rs`）。

## 実装すること

### 1. 組み込みと失敗の値

中間表現に、引数を取らない組み込み `__unsupported` と、失敗の値 `14`（`Unsupported`）を足す。

| 項目 | 内容 |
| --- | --- |
| 文面 | `mimoid: runtime error 14: unsupported operation\n` |
| 終わりかた | [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)、[ADR 0170](0170-report-numeric-failures.md) のほかの失敗と同じ |
| 純粋さ | `MutOrHostEffect`。`Throw` と同じく、値を使わなくても消さず、ほかの副作用との順も変えない |

純粋さを、今ある失敗の組み込みと変えるのは、OCaml と Koka が正格な言語だからである。
`ignore (floor 2.5)` を消すと、実装が無いことを知らせずに先へ進む。

### 2. 実装の無い宣言の関数

`stub_extern_func` は、例外を投げる代わりに、次の順に行う関数を作る。

1. 今と同じ文面（`` unsupported external `caml_format_float` `` など）を、改行を付けて `rt_putstr` で書く。
2. `__unsupported` で止まる。

どの宣言かを知らせる文面は、今と同じく標準出力に出る。
`mimoid: runtime error 14` の文面は、ほかの失敗と同じ条件で、標準エラー出力に出る。

OCaml と Koka は、同じ関数を使うので、両方が変わる。

### 3. Koka の、読み飛ばした名前

Koka のフロントエンドは、標準ライブラリの中で、読み飛ばしたモジュールの名前を見つけると、`` unresolved `<名前>` `` という文字列を投げる（`languages/koka/src/lower.rs` の 2 か所）。
`std/core/hnd` の `yield-extend` などの五つの宣言も、`yielding is not supported` という文字列を投げる（`languages/koka/src/externs.rs:1373-1380`）。
この五つは、mimoid では呼ばれない想定の宣言である。
どちらも「mimoid に実装が無い」という知らせなので、名前の文面を書いて `__unsupported` で止まる形に変える。

Koka の `throw` と、処理されない代数的エフェクトの文面は変えない。
どちらも、プログラムの振る舞いとしての例外である。

### 4. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0107](0107-ocaml-koka-external-decl-lowering.md) | 実装の無い宣言の呼び出しが `FrontendExpr::Throw` で例外を投げること（`I3` の手段） | 置き換える。呼んだときだけ止まり、名前を知らせることは変えない |
| [ADR 0170](0170-report-numeric-failures.md) | 失敗の組み込みを、値を使わない計算の中で消してよいこと | `__unsupported` を例外として足す |

これらの ADR の本文は変えない。
この ADR を採択するときに、ステータスの行へ関係を書く。

### 5. 文書

[仕様](../specifications.md)の失敗の表に、値 `14` を足す。
OCaml と Koka の節には、表に無い宣言を呼ぶ式が「エラーになる」とあり、コンパイルのエラーと読める。
実際には、[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) から、コンパイルは通り、呼んだときに止まる。
この二つの文（`docs/specifications.md:799`、`851`）を、この ADR の振る舞いに直す。

## 実装しないこと

- 表に無い 241 の宣言の実装。[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の一覧にあるものはそれに従って足し、`Atomic` や `exit` のように無いものは別の ADR で決める。
- コンパイルのエラーにすること。理由は「トレードオフ」に書く。
- 言語のコマンドが作るネイティブの実行形式で、値 `14` の文面と終了コード `70` を出すこと。今は、ほかの失敗と同じく停止命令で止まり、`133` になる。[ADR 0234](0234-report-runtime-failures-from-language-executables.md)（起案中）（`proposed`）が、全ての失敗をまとめて直す。
- 名前の文面を標準エラー出力に出すこと。今の `rt_putstr` には、出力先を選ぶ引数が無い。
- OCaml の `match … with exception …`。今の mimoid は、`exception` の節を実行しない。別の不具合である。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/builtins/backend.rs
pub const UNSUPPORTED_BUILTIN: &str = "__unsupported"; // 引数は 0 個

// crates/mimoid-ir/src/mssa/llir.rs
pub enum RuntimeFailure {
    // 今あるものは同じ
    /// `__unsupported`: runtime error value 14 (root ADR 0259).
    Unsupported,
}
```

## 不変条件

- `I1`: 実装の無い宣言を呼んだプログラムは、どの `try` や例外のハンドラーの中でも、その呼び出しで終わる。ハンドラーと、呼び出しより後の計算は、実行しない。
- `I2`: `I1` で終わるとき、宣言の名前を含む文面を 1 回だけ書く。呼び出しより前に書いた出力は失わない。
- `I3`: 呼び出しの結果を使わなくても、`I1` と `I2` が成り立つ。最適化の有無によらない。
- `I4`: 実装の無い宣言を呼ばないプログラムの出力と終了コードは、この ADR の前と同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `try string_of_float 1.5 with _ -> "caught"` を表示する | 名前の文面で止まり、`caught` を書かない | `I1`、`I2` |
| `try string_of_float 1.5 with Not_found -> "NF" \| Failure m -> m` | 同じ文面で止まる。`SIGSEGV` にならない | `I1` |
| 入れ子の二つの `try` の内側で呼ぶ | 同じ文面を 1 回だけ書いて止まる | `I1`、`I2` |
| `print_string "a"` の後に呼ぶ | `a` の後に、文面を書く | `I2` |
| `ignore (string_of_float 1.5); print_string "after"` | 文面で止まり、`after` を書かない | `I3` |
| 実装の無い宣言を、呼ばない関数だけが使う | 今と同じ出力 | `I4` |
| Koka の `try` と `finally` の中で、実装の無い `extern` を呼ぶ | 文面で止まり、どちらのハンドラーも実行しない | `I1`、`I2` |

例の `string_of_float` は、実装が入ると使えなくなる。
テストでは、`external g : int -> string = "caml_unknown_stub"` のように、実在しない名前の宣言を使う。

## 受けいれ条件

- `A1`: 境界の表の各行のテストが、ネイティブと wasm で通る。
- `A2`: 今ある OCaml と Koka のテストが通る。文面と失敗だけを確かめる [ADR 0107](0107-ocaml-koka-external-decl-lowering.md) のテストは、変えずに通る。

## テスト設計

- `crates/mimoid-ir`、`crates/mimoid-native`、`crates/mimoid-wasm` に、[ADR 0191](0191-stop-on-invalid-characters.md) のテストと同じ形で、`__unsupported` のテストを足す。値を使わない `__unsupported` が最適化で消えないこと（`I3`）は、ここで確かめる。
- `languages/ocaml/tests/adr0259.rs` と `languages/koka/tests/adr0259.rs` に、境界の表の行ごとに一つのテストを書く。名前は `adr0259_i1_a_handler_does_not_catch_an_unsupported_external` のように付ける。
- 出力の全体を比べる。文面を含むかだけを見ると、ハンドラーが動いたことを見逃す。

## トレードオフ

コンパイルのエラーにする案は採らない。
標準ライブラリの関数は、実装の無い宣言を、めったに通らない分岐でも使う。
使われるかは実行するまで分からないので、エラーにすると、今動くプログラムまで作れなくなる。
作れるプログラムを増やすという、[ADR 0107](0107-ocaml-koka-external-decl-lowering.md) の目的にも反する。

OCaml の例外（`Failure` など）を投げる案も採らない。
落ちることは無くなるが、`with _` や `with Failure _` が捕まえ、誤った結果になることは残る。

失敗の組み込みに名前を渡し、名前を標準エラー出力の文面に入れる案は、文面が一行にまとまる。
しかし、文面を持つ場所が、ネイティブの二つと wasm のバックエンドのそれぞれにあり、全てに可変の文面を足す必要がある。
名前は今の仕組みで知らせられるので、採らない。

代わりに、名前の文面は標準出力に混ざる。
標準出力を別のプログラムに渡しているときは、最後に文面が付く。
混ざることは、今と同じである。

今は `with _` のおかげで動いているように見えるプログラムが、止まるようになる。
そのプログラムの結果は、もともと OCaml と違う。

## 参考文献

- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [ADR 0107](0107-ocaml-koka-external-decl-lowering.md)
- [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0191](0191-stop-on-invalid-characters.md)
- [ADR 0234](0234-report-runtime-failures-from-language-executables.md)（起案中）
- [ocaml/ocaml `c7b6787` の `stdlib/stdlib.ml`](https://github.com/ocaml/ocaml/blob/c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d/stdlib/stdlib.ml)
