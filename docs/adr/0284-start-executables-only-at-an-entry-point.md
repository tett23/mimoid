# ADR 0284: 実行形式は入口の関数だけから始め、Scala 3 の `@main` を入口にする

Status: superseded [{"part":"不変条件 I2 の表の、`main` の無い OCaml のソースを `no entry point: …` の誤りにする部分と、`tests/adr0284.rs` の OCaml の試験","by":["docs/adr/0285-run-ocaml-top-level-bindings-once.md"],"kind":"replace"},{"part":"不変条件 I2 の表の、`main` の無い F# のソースを誤りにする部分","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"replace"}]

## 文脈

Scala 3 の CLI（`mimoid-scala3`）は、`@main` の関数を持つプログラムの実行形式を作れない。
次の 1 行のプログラムは `scala-cli` では `2` を出すが、mimoid では C のコンパイラの誤り `conflicting types for 'main'` で止まる。

```scala
@main def run(): Unit = println(2)
```

`@main` は Scala 3 のプログラムの標準の入口である。
フロントエンドは `object` の中の `main` しか入口にしない。
これまでの ADR と仕様書は `@main` に触れていないので、扱いをここで決める。

同じ C の誤りは、入口を持たないソースを渡すと、六つの言語の全てで出る。
利用者には、`main` が足りないことが伝わらない。

この ADR は、Scala 3 の入口の決めかたと、入口が無いときの誤りを決める。

## 調査した事項

調査は 2026-12-24 に行った。
mimoid は、[ADR 0181](0181-match-ghc-floating-point-functions.md) を実装する枝の `717d95b2` である。
比べた Scala は、Scala CLI 1.5.0 の Scala 3.5.0 である。

### C の誤りの原因

`languages/common/src/cli.rs:113-117` は、実行形式の入口を `mimoid_entry` とし、無ければ `main` にする。
その後の `cli.rs:386-390` は、次の C を作る。

```c
extern int64_t main(void);
int main(void) { … }
```

`main` の戻り値の型が二つになるので、この C は必ず誤りになる。
つまり、`mimoid_entry` が無いときの代わりの道は、一度も動かない。

Scala 3 の下ろしは、`object` の中の `main` を見つけたときだけ `mimoid_entry` を作る（`languages/scala3/src/lower.rs:2544-2588`、`1780-1785`）。
パッケージの直下の関数は見ず（`lower.rs:1855-1859`）、`@main` の注釈も読まない。

### Scala との違い

| プログラム | Scala | mimoid |
| --- | --- | --- |
| `@main def run()`（パッケージの有無によらない） | 動く | C の誤り |
| `object A { @main def go() }` | 動く | C の誤り |
| パッケージの直下の `def main(args: Array[String])` | 動く | C の誤り |
| `@main def main()` | 動く | C の誤り |
| パッケージの直下の `def main()` | `No main class found` | C の誤り |
| 入口が無い | `No main class found` | C の誤り |
| `@main` が二つ | `Found several main classes: a, b` | C の誤り |
| `main(args)` を持つ `object` が二つ | 動かさず、`--main-class` で選ばせる | 後に書いたほうを動かす |
| `@main def run(n: Int, xs: String*)` | コマンドラインの引数を読む | C の誤り |
| `object A { def main() }` | `No main class found` | 動く |
| `object A { object B { def main(args: Array[String]) } }` | `No main class found` | 動く |

`@main` の関数の戻り値は、`Int` でも終了コードにならない。
`@main def run(): Int = { println(6); 7 }` の終了コードは `0` だった。

### C の名前との衝突

パッケージの無いファイルの直下の関数は、ソースの名前がそのまま記号になる（`languages/common/src/names.rs:484-490`）。
実行形式を作るときは、この記号が C から見える名前として残る。

次のプログラムは、macOS では `6` を出すが、Linux（aarch64、`gcc:14` のコンテナ）では Segmentation fault で止まる。

```scala
def malloc(n: Int): Int = n + 1
def write(n: Int): Int = n + 2
object M { def main(args: Array[String]): Unit = println(malloc(1) + write(2)) }
```

C のライブラリの `malloc` が、利用者の関数に置き換わったためと推測する。
下の試作で記号を公開しないようにすると、Linux でも `6` を出した。

直下に `def main()` があり、`object` にも `main` があるプログラムは、`duplicate symbol '_main'` のリンクの誤りになる。
`@main def main()` を入口にするだけでは、同じ衝突が起きる。

### 試作

「実装すること」を試作し、上の表のプログラムと、`malloc` と `write` のプログラムを動かした。
Scala で動くものは、引数を持つ `@main` を除いて、全て同じ出力になった。
入口が無いものと、二つあるものは、下に決めた誤りになった。

試作で、次の試験を動かした。

| クレート | 通った数 | 落ちた数 |
| --- | ---: | ---: |
| `languages/scala3` | 96 | 0 |
| `languages/koka` | 154 | 0 |
| `languages/ocaml` | 118 | 1（`adr0067_i6_unknown_land_asr`） |
| `languages/haskell` の `adr0184`、`adr0190`、`adr0196` | 24 | 0 |

OCaml の数は、落ちた `e2e` で `cargo test` が止まるまでのものである。
`languages/common`、`languages/fsharp`、`languages/idris2` は、`link_with_c` の公開の規則を少し広くした前の試作で動かし、全て通った。

### OCaml の試験が落ちる理由

落ちた試験は、この変更が持つ誤りではなく、mSSA の今の誤りを表に出した。
次のプログラムは、変更の前の `mimoid-ocaml` でも Segmentation fault で止まり、`--no-opt` では `0 1` を出す。

```ocaml
let () = let f x = (x land 1, x asr 1) in
  let (a, _) = f (1 lsl 62) in
  let (_, d) = f 2 in
  print_int a; print_char ' '; print_int d; print_newline ()
```

構築子のメモリを使い回す処理は、使わないフィールドを読んで `Drop` する。
その読み出しを足す所（`crates/mimoid-ir/src/mssa/uniqueness.rs:213-216`）は、値の種類をいつも `ValType::Unknown` にする。
フィールドが生の整数のとき、`Drop` は整数を番地として読む。
関数を公開しないとインライン展開が増えて、この形が現れやすくなる。
同じ関数で作った構築子のフィールドの種類を使うように試しに直すと、上のプログラムも、OCaml の `e2e` の 59 個の試験も通った。

## 実装すること

### Scala 3 の入口

最初に渡したソースの中で、次のものを入口の候補にする。

| 候補 | 置き場所 |
| --- | --- |
| `@main`（`@scala.main` も同じ）の付いた関数 | パッケージの直下か、`object` の中 |
| 引数を一つ以上持つ `main` | パッケージの直下か、`object` の中 |
| 引数の無い `main` | `object` の中 |

最後の行は、Scala では入口にならないが、今動いているので残す。

候補が一つなら、それを呼ぶ `mimoid_entry` を作る。
候補が二つ以上なら、`several main functions: a, B.main` のように、候補の名前をソースの順に並べた誤りにする。
候補が無ければ、`mimoid_entry` を作らない。

`@main` の関数が引数を持つときは、``unsupported: the @main function `run` has parameters`` の誤りにする。
`main(args)` には、今と同じ仮の値を渡す。

`@main` の関数の戻り値は捨て、終了コードは `0` にする。
捕まえられない例外の扱いは、`object` の `main` と同じである。

### 入口の無い実行形式

`languages/common/src/cli.rs` の `link_with_c` は、実行形式を作るときに `mimoid_entry` が無ければ、C を作る前に、次の誤りで止まる。

```text
no entry point: the first source file has no main function
```

`main` を代わりの入口にする道は消す。
この誤りは、六つの言語で同じである。
ライブラリ（`--emit obj`、`staticlib`、`sharedlib`、`mcor`）と Wasm には、入口が無くてもよい。

### 公開する記号

`link_with_c` は、C のソースも C の引数も使わない実行形式（`CLink` が既定の値のとき）では、`mimoid_entry` のほかの関数を公開しない。
C を使う Haskell の実行形式は、C から呼ばれる関数があるので、今のままにする。

パッケージの無いモジュールの `main` の記号は、`_0main` にする。
ネイティブのコード生成は、`main` という名前の関数を、公開しない指定でも C に見せる（`crates/mimoid-native/src/x86_64.rs:1008`）ので、公開をやめるだけでは衝突が残る。
`_0` で始まる綴りは、[ADR 0281](0281-give-every-source-name-its-own-symbol.md) が、直した名前だけに使う。
`main` は直さない名前なので、`_0main` がほかの名前と重なることは無い。
この ADR を先に実装するときは、ソースの名前が `_0main` そのものである場合だけが重なる。

### 先に直すもの

「調査した事項」の、使わないフィールドの `Drop` の誤りを、公開する記号を変える前に直す。
どの言語にも起きる誤りなので、この ADR とは別の変更にする。

### 仕様書

`docs/specifications.md` の `mimoid_entry` の段落に、Scala 3 の入口の表、入口が無いときと二つあるときの誤り、公開する記号を書き足す。

### ほかの ADR との関係

置き換える決定は無い。
[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) が決めた、`mimoid_entry` の値を終了コードにする規則は変えない。

## 実装しないこと

- コマンドラインの引数を渡すこと。`main(args)` の `args` は仮の値で、`println(args(0))` は Segmentation fault で止まるか、`0` を出す。Scala 3 のフロントエンドは `Array` の値をまだ作れない（``unresolved name `Array` ``）ので、配列と一緒に決める。
- `extends App` の `object`。本体の式が ``unsupported declaration `Expr` `` になり、理由は伝わる。
- 入口を選ぶ CLI の引数。
- ライブラリの記号と、C の名前との衝突。ライブラリの名前は、使う側が選んだものである。

## 不変条件

- I1: Scala 3 で入口になる引数の無い関数を一つ持つプログラムは、Scala と同じ出力と終了コードになる。
- I2: 入口が無いか、二つ以上あるときは、C のコンパイラを呼ばずに、理由を示す誤りになる。
- I3: C を使わない実行形式では、ソースの名前が C の名前と重なっても、結果が変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `@main def run(): Unit = println(2)` | `2`、終了コード `0` | I1 |
| `package a.b` の `object O { @main def go(): Unit = println(3) }` | `3` | I1 |
| `@main def main(): Unit = println(8)` | `8` | I1, I3 |
| `@main def run(): Int = { println(6); 7 }` | `6`、終了コード `0` | I1 |
| `@main def run(): Unit = println(main())` と `def main(): Int = 7` | `7` | I1, I3 |
| 直下の `def main(args: Array[String]): Unit = println(2)` | `2` | I1 |
| `@main def a()` と `@main def b()` | `several main functions: a, b` | I2 |
| `main(args)` を持つ `object A` と `object B` | `several main functions: A.main, B.main` | I2 |
| 直下の `def main(): Unit` だけ | `no entry point: …` | I2 |
| `main` の無い Haskell、OCaml、F#、Koka、Idris 2 のソース | `no entry point: …` | I2 |
| `@main def run(n: Int)` | `unsupported: the @main function …` | I2 |
| 上の `malloc` と `write` のプログラム | `6` | I3 |

## 受けいれ条件

- A1: 新しい試験が CI の macOS と Linux で通る。I3 の行は、Linux で動かしたときだけ意味を持つ。
- A2: 六つの言語の今の試験が、期待値を変えずに通る。

## テスト設計

`languages/scala3/tests/adr0284.rs` に置く。
今の試験は中間表現か `object` の `main` だけを見ていたので、この誤りを見つけられなかった。
新しい試験は、CLI で実行形式を作り、それを動かして出力と終了コードを比べる。

- `adr0284_i1_main_functions_run`: 表の I1 の行。期待する出力は `scala-cli` で確かめた値を書く。
- `adr0284_i2_entry_errors_name_the_reason`: 表の I2 の行のうち、Scala のもの。誤りに `shim.c` が含まれないことも確かめる。
- `adr0284_i3_source_names_do_not_replace_c_functions`: `malloc` と `write` のプログラム。

ほかの五つの言語は、それぞれの `tests/adr0284.rs` に、入口の無いソースの試験 `adr0284_i2_missing_entry_is_reported` を一つ置く。

## トレードオフ

`main(args)` を持つ `object` を二つ以上持つプログラムは、今は動くが、誤りになる。
今は後に書いたほうを黙って選ぶので、書いた人の意図と違うものを動かしうる。
Scala も、この場合は選ばせる。

選ばなかった案は、次のとおりである。

- C の側で `main` を別の名前にして、`mimoid_entry` が無いときも動かす案。Scala の `@main` は関数の名前が自由なので、入口を見つける処理は要る。そのほかの言語では、入口が無いのに動くものは無い。
- 引数の無い `main` を Scala と同じく入口から外す案。Scala には合うが、今動くプログラムが動かなくなり、得るものが無い。
- `@main` の引数を、この ADR で読む案。文字列から値への変換（`scala.util.CommandLineParser`）と配列が要り、入口の誤りを直すより大きい。
- パッケージの無いモジュールの全ての記号に接頭辞を付ける案。`main` のほかは公開をやめれば足りる。ライブラリとして使う側の名前も変わる。

## 参考文献

- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md)、[ADR 0281](0281-give-every-source-name-its-own-symbol.md)
- Scala 3 Reference, Main Methods: `https://docs.scala-lang.org/scala3/reference/changed-features/main-functions.html`
