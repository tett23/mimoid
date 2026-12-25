# ADR 0051: 言語のフロントエンドで、下ろせない宣言を黙って捨てずにエラーにする

Status: superseded [{"part":"下ろせない宣言の表のうち、F# の namespace、見出しの無いファイル、入れ子の module、OCaml の module ... = struct ... end と include、Idris 2 の namespace、Scala 3 の object の中の object と package の塊を下ろせない宣言とする部分","by":["docs/adr/0056-nested-modules-and-namespaces-in-language-frontends.md"],"kind":"replace"},{"part":"下ろせない宣言の表のうち、F# の本文を持つ型定義と最上位の do を下ろせない宣言とする部分","by":["docs/adr/0080-fsharp-types-members-ce-fsi-and-syntax.md"],"kind":"replace"},{"part":"下ろせない宣言を誤りにする決定を、OCaml の下ろせない式とパターンに広げること","by":["docs/adr/0277-assign-ocaml-mutable-fields.md"],"kind":"supplement"},{"part":"OCaml の最上位で下ろせる `let` を、名前と、入口のファイルの `()`、`_` に限る部分","by":["docs/adr/0285-run-ocaml-top-level-bindings-once.md"],"kind":"replace"},{"part":"「式の中の読み飛ばしは変えない」という、実装しないことの項目","by":["docs/adr/0307-reject-unsupported-expressions-and-patterns.md"],"kind":"replace"},{"part":"F# の最上位の式と、名前のほかの左辺を、下ろせない宣言として誤りにする部分","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"replace"},{"part":"頭を読めない F# の `let` を誤りにする決定のうち、型引数を書いた頭を読めるようにすること","by":["docs/adr/0326-read-explicit-type-parameters-in-fsharp.md"],"kind":"supplement"}]

## 文脈

`languages/` の Scala 3、F#、OCaml、Idris 2、Koka のフロントエンド（[ADR 0023](0023-peghs-libpeghs-language-frontends.md)）は、下ろし方を持たない宣言をエラーにせず捨てる。
捨てた宣言を同じファイルの中で呼ばなければ、コンパイルは終了コード 0 で終わり、オブジェクトファイルも出る。
そのため、利用者は、ソースの一部が中間表現に入っていないことに気づけない。

[6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)では、オブジェクトファイルが出たファイルで、本体を持つ定義のうち中間表現に入った割合は、Scala 3 で 8%、OCaml で 4%、F# で 0% だった。
この調査は、選んだ 60 個のライブラリをコンパイルできるまで ADR を足していくための起点である。
足りない宣言の下ろしを一つずつ足すには、まずどの宣言が足りないかが、コンパイラの出力から分かる必要がある。

この ADR は、5 言語のフロントエンドで、宣言を走査する箇所の黙った読み飛ばしを、宣言の位置と種類を示すエラーに替える。
足りない宣言の下ろしそのものは、後の ADR で足す。

## 調査した事項

調べたのは mimoid `13e3d67c2c9665a23014fd10e7ae1df485751fe6` の `languages/` である。
コンパイラは `sh scripts/build-languages.sh` でビルドし、aarch64-apple-darwin で動かした。

### 数行のプログラムでの結果

次のプログラムを `mimoid-<言語> <ファイル> -o o.o --emit obj --no-opt --dump-mcore` でコンパイルした。
どれも終了コード 0 で終わり、捨てた宣言の関数は中間表現の一覧に無かった。

| 言語 | プログラム | 中間表現の関数 |
| --- | --- | --- |
| Scala 3 | `class C` の本体に `def f(x: Int): Int = x + 1`、ほかに `object Main` の `main` | `Main__main`、`Main__main_entry0`、`mimoid_entry`（`f` が無い） |
| F# | `namespace N` の中の `module M` に `let f x = x + 1` | 一つも無い |
| OCaml | `module M = struct let f x = x + 1 end` と `let () = print_int 1` | `A__main_entry`、`mimoid_entry`（`f` が無い） |
| Idris 2 | `namespace N` の中の `f : Int -> Int` と `f x = x + 1`、ほかに `main` | `Main__main`、`mimoid_entry`（`f` が無い） |
| Koka | 最上位の `val answer = 42`、ほかに `fun main()` | `main__main`、`mimoid_entry`（`answer` が無い） |

### 宣言を走査する箇所

各フロントエンドで、宣言を走査して読み飛ばす箇所は次のとおりである。
どの箇所も `if let` の連鎖に `else` が無いか、ループの末尾の `idx += 1` で次の宣言へ進む。

| 言語 | 走査する関数（`languages/<言語>/src/lower.rs`） | 読み飛ばす箇所 | 下ろす宣言 |
| --- | --- | --- | --- |
| Scala 3 | `lower_compilation_unit`（164 行）、`lower_object`（275 行） | 最上位の第 2 パス（184〜199 行）、`object` の本体（321 行付近） | 最上位の `def`、`object`（`package` の中を含む）と、その本体の `def`。`enum` と `case class` は構築子を登録する |
| F# | `lower_file`（162 行）、`lower_top_binding`（284 行） | `FileBody` の `NamedModule` だけを見る（166 行）。第 2 パス（198〜209 行）。束縛の頭を読めない `let`（291〜292 行） | `module X` で始まるファイルの最上位の `let` |
| OCaml | `lower_implementation`（153 行）、`lower_top_let_bindings`（303 行） | 第 2 パス（177〜183 行）。名前でない左辺の `let`（330〜390 行付近） | 最上位の `let`、入口のファイルの `let () =` と `let _ =` |
| Idris 2 | `lower_program`（162 行）、`collect_td_rec`（2592 行） | グループ化のループの `idx += 1`（222 行）。`collect_td_rec` は `mutual` の中だけを平らにする（2593〜2603 行） | 最上位の定義と型の宣言、`mutual` の中。`data` は構築子を登録する |
| Koka | `lower_program`（185 行） | 第 2 パス（236〜242 行） | 最上位の `fun`。`type` と `effect` は構築子と操作の名前を登録する |

文法（`languages/<言語>/grammar/*.hpeg`）で、上の箇所に届くのに下ろされない宣言のうち、本体を持つものは次のとおりである。

| 言語 | 本体を持つのに捨てられる宣言 |
| --- | --- |
| Scala 3 | `class` と `trait` の本体の定義（`ClassDef`）、`val` と `var`（`PatDef`）、`given`（`GivenDef`）、`extension`（`Extension`）、`object` でない `package` の本体、`object` の中の `object`、本体に置いた式 |
| F# | `namespace`（`Namespace`）と、見出しの無いファイル（`ModuleDeclsAt`）の全体、入れ子の `module`（`ModuleDefn`）、`exception`（`ExceptionDefn`）、最上位の `do` と式（`SeqItem`）、型のメンバー |
| OCaml | `module ... = struct ... end` の中の `let`（`ModuleBinding`）、`module rec`、`class`、`include`、`let%ext`、`Structure` の先頭の式 |
| Idris 2 | `namespace`、`parameters`、`using` の中、`implementation`（`ImplDecl`）、`interface` の既定の実装（`IfaceDecl`）、`record` の射影（`RecordDecl`）、`%runElab`、`%transform` |
| Koka | 最上位の `val`、`extern` |

本体を持たず、コードを出さなくてよい宣言もある。
型の別名、型の宣言（シグネチャ）、`import`、`open`、結合の宣言、処理系への指示（`%default` など）、Scala 3 の `end` の印、Koka の `alias` がこれにあたる。
Idris 2 の `failing` の塊は、型検査で失敗するはずのコードを書く場所なので、コードを出さない。

### 下ろしのエラーの作り

Scala 3、F#、Koka の下ろしは `Result<_, String>` を返し、CST の形が想定と違うときに `ok_or("def missing Id")?` のような文字列のエラーを返す（Scala 3 の 366 行、F# の 586 行、Koka の 258 行）。
OCaml と Idris 2 の下ろしには、`Err` を作る箇所が無い（`rg -n 'Err\(|ok_or\(' languages/{ocaml,idris2}/src/lower.rs` で 0 件）。
CLI（`languages/common/src/cli.rs` の `run_compiler_cli`、171 行）は、エラーの文字列を `<言語>: <文字列>` の形で標準エラーに出し、終了コード 1 で終わる。
CST の節点（`languages/common/src/peghs.rs` の `CstNode`）は、`span.start` に 1 から数えた行と列を持つ。

### 今のテストへの影響

各言語の E2E のテスト（`languages/<言語>/tests/e2e.rs`）の、Rust の文字列に埋め込んだソースを grep で調べた。
上の「本体を持つのに捨てられる宣言」を最上位や `object` の直下に持つソースは無かった。
Koka の `effect` の宣言は 5 件あるが、操作の名前の登録だけが要り、本体を持たない。
この確かめは grep によるもので、`cargo test` はまだ動かしていない。

## 実装すること

### 宣言を三つに分ける

5 言語のフロントエンドで、宣言を走査する各箇所は、届いた宣言を次の三つのどれかに分ける。

- 下ろす宣言: 今と同じく下ろす。
- コードを出さない宣言: 型の別名、型の宣言、`import`、`open`、結合の宣言、処理系への指示、登録だけを行う宣言（`data`、`enum`、`effect` など）、Idris 2 の `failing` の塊。今と同じく何も出さない。
- 下ろせない宣言: 上の二つのどちらでもない宣言。エラーにする。

分け方は、下ろす宣言とコードを出さない宣言を列挙し、残りを全て下ろせない宣言にする。
下ろせない宣言を列挙しないので、文法に宣言を足したときも、下ろし方を書くまではエラーになる。

`class`、`trait`、`interface` のように、本体を持つ場合と持たない場合がある宣言は、本体の定義があるときだけ下ろせない宣言にする。
たとえば、本体を持たない Scala 3 の `case class P(x: Int, y: Int)` は、今と同じく構築子を登録するだけである。

### エラーの形

下ろせない宣言のエラーは、次の形の一行にする。

```text
<ファイル>:<行>:<列>: unsupported declaration `<規則の名前>`
```

行と列は、宣言の節点の `span.start` の値で、1 から数える。
規則の名前は、CST の節点の `kind`（`ClassDef`、`Namespace` など）である。
`languages/common` に、節点からこの文字列の `<行>:<列>:` 以降を作る関数を置き、5 言語で共有する。
`<ファイル>:` は、CLI が `compile_source` の返す全てのエラーの頭に付ける。
今の CLI は `compile_source` のエラーにファイルの名前を付けないので、構文エラーなど他のエラーの出力にも、ファイルの名前が付くようになる。
既存のテストはエラーの文字列を `contains("syntax error")` で確かめているので、頭に付けても通る（`languages/*/tests/e2e.rs`）。
CLI の出力は、今と同じく頭に `<言語>: ` を付ける。

一つのファイルに下ろせない宣言が複数あるときは、ソースで最初のものだけを報告する。
最初の一つで止めるのは、今の下ろしのエラーが全て最初の一つで止まるのに合わせるためである。

### 仕様書

`docs/specifications.md` の「`libpeghs` 組み込み 6 言語フロントエンド」の節に、5 言語のフロントエンドは下ろせない宣言を位置つきのエラーにすることを、この ADR へのリンクつきで書く。

## 実装しないこと

- 下ろせない宣言の下ろしは足さない。`class`、`namespace`、ファンクターなどは、後の ADR で一つずつ足す。
- Haskell のフロントエンドは変えない。Haskell は [ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装（型の推論と型クラスの辞書渡し）で `languages/haskell/src/lower.rs` が変わる途中であり、同じファイルを同時に変えると衝突する。Haskell の `class` の既定のメソッドの読み飛ばしは、その実装の後の ADR で扱う。
- 式の中の読み飛ばし（組み込みの関数の名前の照合の末尾の `_ => {}` など）は変えない。これらは次の照合へ進むだけで、宣言を捨てない。
- 下ろせない宣言を警告にして続ける選択肢（`--allow-unsupported` など）は足さない。
- 複数のエラーをまとめて報告する仕組みは足さない。

## 型とデータ構造

`languages/common` に次の関数を足す。

```rust
/// `<line>:<column>: unsupported declaration `<kind>`` を返す。
pub fn unsupported_declaration(node: &CstNode) -> String;
```

下ろしの戻り値の型（`Result<_, String>`）は変えない。
Idris 2 の `collect_td_rec` のように、今は `Result` を返さない走査の関数は、`Result<_, String>` を返すように変える。

## CLI の呼び出しとヘルプ

CLI の引数とヘルプの文面は変えない。
エラーの出力の例は次のとおりである。

```text
$ mimoid-scala3 C.scala -o c.o --emit obj
scala3: C.scala:1:1: unsupported declaration `ClassDef`
$ echo $?
1
```

## 不変条件

- `I1`: 5 言語のどのフロントエンドでも、走査が下ろせない宣言に届いたソースでは、`compile_source` は `Err` を返し、その文字列は `unsupported declaration` と、その宣言の節点の `span.start` の行と列を含む。
- `I2`: 下ろす宣言とコードを出さない宣言だけからなるソースでは、`compile_source` が返す `FrontendCoreModule` は、この ADR の前と同じである。
- `I3`: 下ろせない宣言が複数あるソースでは、報告する位置は、ソースで最初の下ろせない宣言の位置である。
- `I4`: `--dump-cst` の出力と終了コードは、この ADR の前と同じである。
- `I5`: CLI は、下ろせない宣言のエラーで、終了コード 1 で終わり、出力ファイルを作らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空のファイル | 今と同じ結果 | `I2` |
| コードを出さない宣言だけ（型の別名と `import`） | `Ok`、関数は増えない | `I2` |
| 下ろせない宣言が一つだけ（Scala 3 の本体つき `class`） | `Err`、その宣言の行と列 | `I1`, `I5` |
| 下ろす宣言の後に下ろせない宣言が一つ | `Err`、後の宣言の行と列 | `I1`, `I3` |
| 下ろせない宣言が二つ | `Err`、最初の宣言の行と列 | `I3` |
| 入れ子の中の下ろせない宣言（Scala 3 の `object` の中の `val`） | `Err`、入れ子の宣言の行と列 | `I1` |
| 本体を持たない `case class` だけ | `Ok` | `I2` |
| F# の `namespace` で始まるファイル | `Err`、`namespace` の行と列 | `I1` |
| Idris 2 の `failing` の塊 | `Ok` | `I2` |
| 下ろせない宣言を持つソースの `--dump-cst` | 今と同じ CST、終了コード 0 | `I4` |

## 受けいれ条件

- `A1`: 5 言語の既存のテスト（`languages/<言語>/tests/`）が全て通る。
- `A2`: 調査した事項の「数行のプログラムでの結果」の 5 本が、どれも `unsupported declaration` のエラーで、終了コード 1 で終わる。
- `A3`: 6 言語の人気ライブラリの検査を、実装した版で同じ手順で動かし直し、区分ごとのファイル数と、下ろせない宣言の規則ごとのファイル数を、`docs/research/` の新しい文書に記録する。

## テスト設計

各言語の `languages/<言語>/tests/` に、不変条件ごとのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0051_i1_class_body_def_is_reported` のように、ADR の番号と不変条件の番号で始める。

- `I1`: 言語ごとに、「本体を持つのに捨てられる宣言」の表の宣言を一つずつ持つソースを `compile_source` に渡し、エラーの文字列が `unsupported declaration` と期待する行と列を含むことを確かめる。
- `I2`: 言語ごとに、コードを出さない宣言だけを持つソースと、既存の E2E のソースを渡し、`FrontendCoreModule` の関数の名前の一覧が、実装の前に記録した一覧と同じことを確かめる。
- `I3`: 下ろせない宣言を二つ持つソースで、報告する行が最初の宣言の行であることを確かめる。
- `I4`: 下ろせない宣言を持つソースで、`--dump-cst` が終了コード 0 で終わることを、CLI を起動して確かめる。
- `I5`: 下ろせない宣言を持つソースで、CLI の終了コードが 1 で、`-o` のファイルが無いことを確かめる。
- `A2`: 「数行のプログラムでの結果」の 5 本を `I1` のテストに含める。
- `A3`: 手で確かめる。検査の手順は、6 言語の人気ライブラリの検査の「再現」の節に従う。

## トレードオフ

この ADR の後、オブジェクトファイルが出るライブラリのファイルは大きく減る。
F# のライブラリのファイルの約 9 割は `namespace` で始まるので、F# ではほぼ全てのファイルがエラーになる見込みである（推測）。
これは、今まで数に入っていた、中身の無いオブジェクトファイルが数から外れるだけで、コンパイルできる量は変わらない。

下ろせない宣言を警告にして続ける選択肢も考えた。
警告にすると、下ろせない宣言を呼ばないプログラムは今と同じく動く。
しかし、警告は E2E のテストやライブラリの検査で見落とされやすく、捨てた宣言を呼ぶ側が別のファイルにあると、実行時まで誤りが分からない。
後の ADR で宣言の下ろしを一つずつ足していく間、どの宣言が足りないかをコンパイルの失敗として数えられるほうが、進み具合を測りやすい。
そのため、エラーにする。

下ろせない宣言を全て集めて報告する選択肢も考えた。
ライブラリの検査で規則ごとの件数を数えるには、全てを集めるほうが向く。
しかし、今の下ろしは最初のエラーで止まる作りで、全てを集めるには走査を `Result` の連鎖から集める形に変える必要がある。
最初の一つだけでも、検査を動かし直せば規則ごとのファイル数は数えられるので、この ADR では最初の一つにとどめる。

## 参考文献

- [6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)
- tett23/mimoid `13e3d67c2c9665a23014fd10e7ae1df485751fe6` の `languages/{scala3,fsharp,ocaml,idris2,koka}/src/lower.rs`、`languages/*/grammar/*.hpeg`、`languages/common/src/cli.rs`、`languages/common/src/peghs.rs`、`languages/*/tests/e2e.rs`
