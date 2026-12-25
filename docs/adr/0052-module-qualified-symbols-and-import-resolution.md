# ADR 0052: 言語のフロントエンドで、記号をモジュールで修飾し、`import` と `open` を解決する

Status: superseded [{"part":"`std` で始まるモジュールの `import` を、入力に定義が無ければ読み飛ばす決まりのうち、Koka について","by":["docs/adr/0058-koka-standard-library-from-source-and-top-level-values.md"],"kind":"replace"},{"part":"同じ解決の段で複数のモジュールに見つかった修飾しない名前を `ambiguous name` にする決まりのうち、Koka の関数について","by":["docs/adr/0061-koka-type-directed-overloads-and-implicit-parameters.md"],"kind":"replace"},{"part":"`STDLIB_MODULES` に並べた OCaml の標準のライブラリのモジュールを、入力に定義が無ければ読み飛ばす決まりのうち、埋め込んだソースにあるモジュールについて","by":["docs/adr/0064-ocaml-standard-library-from-source-and-local-opens.md"],"kind":"replace"},{"part":"`STDLIB_MODULES` に並べた F# の標準のライブラリのモジュールを、入力に定義が無ければ読み飛ばす決まりのうち、埋め込んだソースにあるモジュールについて","by":["docs/adr/0079-fsharp-core-stdlib-and-dotnet-boundary.md"],"kind":"replace"},{"part":"「実装しないこと」のうち、同じモジュールに同じ名前の定義が二つあるときに後の定義を使う決定","by":["docs/adr/0272-reject-duplicate-haskell-definitions.md"],"kind":"replace"},{"part":"「記号の付け方」の `clean_sym` を通す決まりと、「実装しないこと」の `clean_sym` による衝突を避けない決まり","by":["docs/adr/0281-give-every-source-name-its-own-symbol.md"],"kind":"replace"},{"part":"名前の表の種類に、OCaml のレコードのフィールドを足すこと","by":["docs/adr/0287-use-ocaml-records-from-other-files.md"],"kind":"supplement"},{"part":"公開の名前の表の関数の種類に、ラベルの並びを足すこと（OCaml だけ）","by":["docs/adr/0314-match-ocaml-arguments-by-label.md"],"kind":"supplement"},{"part":"OCaml の型の構築子の記号と札に、モジュールの名前を含めること","by":["docs/adr/0311-share-ocaml-constructors-by-name.md"],"kind":"replace"},{"part":"記号をモジュールの名前と定義の名前から作る決定のうち、F# の型で型引数の数も使うこと","by":["docs/adr/0324-tell-fsharp-types-apart-by-type-parameters.md"],"kind":"supplement"},{"part":"名前を探す順のうち、F# について。書いた位置を見る","by":["docs/adr/0325-run-fsharp-top-level-expressions-in-order.md"],"kind":"replace"}]

## 文脈

[6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)では、ファイルを一つずつコンパイルし、下ろしのエラーの 96% が解決できない名前だった。
ライブラリは複数のファイルからなり、ほかのファイルの定義を `import` や `open` で使うので、ファイルを一つずつコンパイルしても通らない。
ライブラリを通すには、ライブラリの全てのファイルを一つのプログラムとしてコンパイルできる必要がある。

[ADR 0023](0023-peghs-libpeghs-language-frontends.md) の CLI は、複数のソースをファイルごとに下ろし、[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md) の `link_frontend_modules` で一つにまとめる。
`link_frontend_modules` は、同じ名前で中身の違う関数と構築子を拒む。
しかし、選んだライブラリの全てのファイルをまとめてコンパイルすると、多くのライブラリで、別のファイルの同じ名前の定義がぶつかって止まる。
また、`open` や `import` で持ち込んだ修飾なしの名前は、Scala 3、F#、OCaml で解決しない。

この ADR は、Scala 3、F#、OCaml、Idris 2、Koka のフロントエンドで、全ての記号をモジュールの完全な名前で修飾し、名前の解決を、全ての入力ファイルの公開の名前の表を作ってから行う形に変える。
これは、[ADR 0023](0023-peghs-libpeghs-language-frontends.md) の CLI 契約のうち、複数の入力を一つずつ独立に下ろす部分を置き換える。
解決できない名前をエラーにする方針は、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) が Haskell について決めたものを、5 言語に広げる。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と同じく、Haskell はこの ADR の対象にしない。

## 調査した事項

調べたのは mimoid `13e3d67c2c9665a23014fd10e7ae1df485751fe6` の `languages/` である。
コンパイラは `sh scripts/build-languages.sh` でビルドし、aarch64-apple-darwin で動かした。

### ライブラリの全てのファイルをまとめたとき

選んだ 60 個のライブラリについて、ファイルごとの検査で構文解析を通ったファイル（テストなどのディレクトリを除く）を全て一度に渡し、`mimoid-<言語> <ファイル>... -o w.o --emit obj --no-opt` を動かした。
最初に止まった原因は次のとおりだった（ライブラリの数）。

| 言語 | 定義の衝突 | 解決できない名前 | リテラル | パニック | エラー無し | その他 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Scala 3 | 10 | 0 | 0 | 0 | 0 | 0 |
| Idris 2 | 7 | 0 | 3 | 0 | 0 | 0 |
| Koka | 6 | 2 | 1 | 0 | 0 | 1 |
| OCaml | 2 | 0 | 7 | 0 | 1 | 0 |
| F# | 0 | 2 | 3 | 2 | 2 | 1 |
| Haskell | 5 | 4 | 0 | 0 | 0 | 1 |

「その他」の F# と Haskell の各 1 件は、空白を含むパスを検査の作業用のスクリプトが分けたことによる読み込みの失敗で、コンパイラの不足ではない。
F# の「エラー無し」の 2 件は、全てのファイルが `namespace` で始まり、宣言が捨てられた結果である（[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の対象）。

衝突した名前は、次の四つの形に分かれた。

| 形 | 例 | 原因 |
| --- | --- | --- |
| 下ろしが作る名前 | `_lam_53`（OCaml、Idris 2、Koka） | `Fresh`（`languages/common/src/ir.rs` の 118〜129 行）がモジュールごとに 0 から番号を振る |
| 構築子 | `None`、`MkModel`、`Exception`、`Component` | 構築子の名前を修飾しない（Scala 3 の 264 行、F# の 248 行、OCaml の 1725〜1733 行、Idris 2 の 250 行、Koka の 207 行） |
| 別のパッケージの同じ名前のオブジェクト | `Configuration__load`、`Empty__apply`（Scala 3） | オブジェクトの関数を `<オブジェクト>__<名前>` とし、パッケージを含めない（Scala 3 の 310 行と 368 行） |
| 修飾しない公開の関数 | `show`、`add`、`fromJsonClaim`（Koka、Idris 2） | 公開の関数を修飾しない（Idris 2 の `fn_sym`、234〜240 行。Koka の 222〜226 行） |

構築子のタグは、構築子の名前の FNV-1a のハッシュである（`ctor_hash`、`ir.rs` の 12〜19 行）。
名前を修飾しないので、別のモジュールの同じ名前の構築子は、引数の数が違っても同じ名前と同じタグになる。

### 名前の解決の今の作り

5 言語の下ろしは、参照を、局所の変数、同じモジュールの関数、構築子の順に探し、見つからなければ、推測した記号をそのまま出す。
Scala 3 は `var(clean_sym(&id))`（1269 行）または `app(clean_sym(full), ..)`（1468 行）を、F# は `clean_sym(path.join("__"))`（1318〜1319 行）を、Idris 2 は `app(clean_sym(raw), args)`（1317〜1320 行）を、Koka は `app(clean_sym(raw), ..)`（1373〜1374 行）を出す。
OCaml は、修飾した参照を `path.join("__")` の記号に（1005〜1011 行）、修飾しない参照を局所の変数の呼び出しに（997〜1001 行）する。
推測した記号が別のファイルの定義の記号と一致すれば、リンクで解決する。
一致しなければ、mimoid の本体が `unknown function` か `unbound variable` で止まる。

5 言語とも、`import`、`open`、`package` を読む処理が無い（`rg -n '[Ii]mport|[Oo]pen|package' languages/{scala3,fsharp,ocaml,idris2,koka}/src/lower.rs` の一致は、OCaml の式の中の `let open` だけだった）。
モジュールの名前は、OCaml がファイル名の語幹（58〜65 行）、F# が `module` の見出し（166〜170 行）、Idris 2 が `module` の見出しかファイル名の語幹（52〜53 行、163〜167 行）、Koka が `module` の見出しか `main`（180〜190 行）から作る。
Scala 3 にはモジュールの名前が無い（`compile_source` はパスを捨てる。34〜36 行）。

### 数行のプログラムでの結果

`util` に `f x = x + 1` を定義し、別のファイルから `f 41` を呼ぶプログラムを、二つのファイルを渡してコンパイルし、実行した。

| 言語 | 呼び方 | 結果 |
| --- | --- | --- |
| OCaml | `Util.f 41` | `42` |
| OCaml | `open Util` の後に `f 41` | `unbound variable 'f'` |
| F# | `Util.f 41` | `42` |
| F# | `open Util` の後に `f 41` | `unknown function 'f'` |
| Scala 3 | `Util.f(41)` | `42` |
| Scala 3 | `import Util.f` の後に `f(41)` | `unknown function 'f'` |
| Idris 2 | `import Util` の後に `f 41` | `42` |
| Koka | `import util` の後に `f(41)` | `42` |
| Haskell | `import qualified Util as U` の後に `U.f 41` | `4317547792`（誤った値） |

Idris 2 と Koka で修飾しない名前が通るのは、公開の関数を修飾しない記号にしているからである。
同じ作りが、上の表の「修飾しない公開の関数」の衝突を起こす。
ファイルの順を入れ替えても（`util.ml lib2.ml` と `lib2.ml util.ml`）、OCaml のライブラリの `--emit obj` はどちらも通った。

## 実装すること

### モジュールの完全な名前

各ファイルの各定義に、その定義が属するモジュールの完全な名前を決める。
完全な名前は、ドットで区切った名前の列である。

| 言語 | 完全な名前 |
| --- | --- |
| Scala 3 | `package` の節の名前に、囲む `object` の名前を足したもの。`package` の節が無いファイルは空の名前（ルートのパッケージ）から始める |
| F# | `namespace` の名前に、囲む `module` の名前を足したもの。ファイルの先頭の `module A.B` は `A.B` |
| OCaml | ファイル名の語幹の先頭を大文字にしたもの |
| Idris 2 | `module` の見出しの名前。見出しが無ければファイル名の語幹 |
| Koka | `module` の見出しの名前。見出しが無ければファイル名の語幹 |

入れ子のモジュール（OCaml の `module M = struct ... end`、F# の入れ子の `module`、Idris 2 の `namespace`）を下ろすようになったときは、外のモジュールの完全な名前に入れ子の名前を足す。
入れ子のモジュールの下ろしは、この ADR では足さない（[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のエラーのまま残す）。

### 記号の付け方

最上位の関数と構築子の記号は、モジュールの完全な名前と定義の名前をドットでつなぎ、`clean_sym`（`ir.rs`）を通したものにする。
たとえば、Scala 3 の `package a.b` の `object C` の `def f` は `a__b__C__f`、Koka の `module std/core/list` の `map` は `std__core__list__map` になる。
公開か非公開かで記号を変えない。
Idris 2 と Koka で公開の関数を修飾しない今の作りは、やめる。

構築子は、型と同じモジュールの完全な名前で修飾する。
構築子のタグは、修飾した名前の `ctor_hash` にする。
組み込みの構築子（`Nil`、`Cons`、`None`、`Some`、`Just`、`Nothing`、`Left`、`Right`、タプル）は、今と同じく修飾しない名前と固定のタグを使う。

下ろしが作る名前（`_lam`、`_pa_fn` などの `Fresh` の名前、局所の関数を持ち上げた名前、入口の包み）は、入力ファイルの番号とモジュールの完全な名前で修飾する。
形は `<モジュールの完全な名前>__f<入力の番号>__<今の名前>` である。
入力の番号を含めるのは、Scala 3 のパッケージと F# の `namespace` は複数のファイルにまたがり、モジュールの完全な名前だけではファイルを区別できないからである。
これらの名前はソースから参照されないので、入力の順で変わっても意味は変わらない。

### 名前の解決を二段にする

`languages/common` の CLI は、全ての入力ファイルを構文解析してから、各ファイルを下ろす。
下ろしの前に、各フロントエンドは、各ファイルから公開の名前の表（モジュールの完全な名前、そのモジュールが定義する名前と記号、名前の種類、公開か非公開か）を作る。
CLI は、全ての表をまとめた名前の環境を、各ファイルの下ろしに渡す。

下ろしは、修飾しない参照を次の順に探す。

1. 局所の変数と局所の関数
2. 同じモジュールの定義（非公開を含む）
3. `import` と `open` で持ち込んだ名前
4. 同じパッケージや `namespace` の、ほかのファイルの定義（Scala 3 と F#）
5. 組み込みの名前（今の下ろしが名前で照合する組み込みの関数と構築子）

修飾した参照 `M.f` は、`M` をモジュールの完全な名前、`import` の別名、`open` した名前からの相対の名前の順に探し、見つかったモジュールの表から `f` を引く。
どこにも見つからない参照は、推測した記号を出さず、`<行>:<列>: unresolved name `<名前>`` のエラーにする。
Haskell のエラーは、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の `unknown function '...'` の形のまま変えない。
エラーの形と、ファイルの名前を CLI が頭に付けることは、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と同じである。

### `import` と `open`

各言語で、次の形を読む。

| 言語 | 読む形 | 持ち込む名前 |
| --- | --- | --- |
| Scala 3 | `import a.b.C`、`import a.b.C.f`、`import a.b.*`、`import a.b.{x, y as z}`、`import a.b.{x => z}` | 名前を挙げた形はその名前、`*` は全ての公開の名前 |
| F# | `open A.B` | そのモジュールか `namespace` の全ての公開の名前 |
| OCaml | `open M`、最上位の `module U = M` | `open` はそのモジュールの全ての名前、`module U = M` は別名 |
| Idris 2 | `import A.B`、`import A.B as C`、`import public A.B` | `export` か `public export` の名前 |
| Koka | `import a/b`、`import a/b = c` | `pub` の名前 |

同じ名前を二つの `import` や `open` が持ち込むときは、言語ごとに次のとおり扱う。
OCaml と F# は、後の `open` が前の `open` を隠す。
Scala 3 は、名前を挙げた `import` が `*` の `import` に勝ち、同じ強さの二つが同じ名前を持ち込んで、その名前を使ったときはエラーにする。
Idris 2 と Koka は、二つのモジュールが同じ名前を持ち込んで、その名前を修飾せずに使ったときはエラーにする。

`import` や `open` が、入力に無いモジュールを指すときは、その宣言の位置で `<行>:<列>: unknown module `<名前>`` のエラーにする。
ただし、各言語の標準のライブラリのモジュール（`scala.*`、`java.*`、`System.*`、`Stdlib`、`Prelude`、`Data.*`、`std/*` など）は、標準のライブラリを足す後の ADR まで、エラーにせず読み飛ばす。
読み飛ばしたモジュールの名前を参照したときは、組み込みの名前に無ければ `unresolved name` のエラーになる。

### CLI と既存の振る舞い

CLI の引数は変えない。
最初の入力を入口とする今の決まりも変えない。
一つのファイルだけを渡したとき、ほかのファイルの名前を参照していれば、これまではリンクの段で止まったが、これからは下ろしの段で `unresolved name` のエラーになる。

### 仕様書

`docs/specifications.md` の「`libpeghs` 組み込み 6 言語フロントエンド」の節に、記号の付け方、名前の解決の順、`import` と `open` の扱いを、この ADR へのリンクつきで書く。

## 実装しないこと

- Haskell のフロントエンドは変えない。理由は [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) と同じで、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装と衝突するからである。調査した事項の `import qualified Util as U` の誤った値は、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装の担当に知らせる。
- 各言語の標準のライブラリは足さない。
- 入れ子のモジュール、OCaml の `include`、F# の `[<AutoOpen>]`、Scala 3 の `given` の `import`、Idris 2 の `parameters` は扱わない。
- 再輸出（Scala 3 の `export`、Idris 2 の `import public` の先の推移、OCaml のモジュール型）は、`import public` の一段だけを扱う。
- 型による多重定義の選び分け（Scala 3 と F# の同じ名前のメソッド）はしない。同じモジュールに同じ名前の定義が二つあるときは、今と同じく後の定義を使う。
- 入力のファイルを、`import` の名前からファイルの場所を探して自動で集める仕組みは足さない。ライブラリの全てのファイルは、呼び出す側が渡す。
- 記号の名前の衝突を `clean_sym` の変換が起こす場合（`a.b_c` と `a_b.c` など）を避ける仕組みは足さない。衝突すれば、今と同じくリンクのエラーで止まる。

## 型とデータ構造

`languages/common` に次の型を足す。

```rust
/// ドットで区切ったモジュールの完全な名前。空はルート。
pub struct ModulePath(pub Vec<String>);

pub enum NameKind {
    Function { arity: usize },
    Value,
    Constructor { tag: u32, arity: usize },
    Module,
}

pub struct ExportedName {
    pub name: String,
    pub symbol: String,
    pub kind: NameKind,
    pub public: bool,
}

/// 一つのファイルが定義するモジュールと名前の表。
pub struct ModuleInterface {
    pub input_index: usize,
    pub modules: Vec<(ModulePath, Vec<ExportedName>)>,
}

/// 全ての入力の表をまとめた環境。
pub struct NameEnv {
    pub modules: BTreeMap<ModulePath, Vec<ExportedName>>,
}
```

各フロントエンドが CLI に渡す関数を、次の二つに分ける。

```rust
fn collect_interface(path: &Path, cst: &CstNode, input_index: usize) -> Result<ModuleInterface, String>;
fn compile_source(path: &Path, cst: &CstNode, input_index: usize, is_entry: bool, env: &NameEnv)
    -> Result<FrontendCoreModule, String>;
```

## CLI の呼び出しとヘルプ

CLI の引数とヘルプの文面は変えない。
エラーの出力の例は次のとおりである。

```text
$ mimoid-ocaml main.ml -o m
ocaml: main.ml:2:20: unresolved name `f`
$ mimoid-ocaml main.ml util.ml -o m && ./m
42
```

## 不変条件

- `I1`: 入力のファイルの集まりがどれでも、違う定義（違うモジュールの同じ名前の定義、違うファイルの下ろしが作る名前を含む）に同じ記号を付けない。
- `I2`: 違うモジュールの、同じ名前の構築子は、違う名前と違うタグを持つ。組み込みの構築子は、どのモジュールでも同じ名前と固定のタグを持つ。
- `I3`: 修飾しない参照も修飾した参照も、解決の順のどこにも見つからなければ、`unresolved name` と参照の行と列を含むエラーになり、推測した記号を出さない。
- `I4`: 入口でない入力ファイルの順を入れ替えても、ソースの名前の解決の結果（参照ごとに選ぶ定義）は変わらない。
- `I5`: `open` や `import` で持ち込んだ名前は、局所の定義と同じモジュールの定義に隠される。
- `I6`: 同じ強さの二つの持ち込みが同じ名前を持ち込み、その名前を使うソースは、Scala 3、Idris 2、Koka でエラーになる。OCaml と F# では後の `open` の名前を使う。
- `I7`: 非公開の名前は、ほかのモジュールからの参照で見つからない。
- `I8`: 既存の E2E のテストのプログラムは、この ADR の前と同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| ファイルが一つで、ほかの名前を参照しない | 今と同じ出力 | `I8` |
| ファイルが一つで、ほかのファイルの名前を参照する | `unresolved name` | `I3` |
| 二つのファイルで、修飾した参照 `Util.f` | `42` | `I4` |
| 二つのファイルで、`open Util` か `import Util.f` の後の `f` | `42` | `I5` |
| 二つのモジュールが同じ名前 `f` と同じ名前の構築子 `T` を定義し、両方をリンクする | 衝突しない | `I1`, `I2` |
| 二つのファイルが、それぞれラムダを一つ持つ | 衝突しない | `I1` |
| 局所の `f` と、`open` で持ち込んだ `f` | 局所の `f` | `I5` |
| Koka で、二つの `import` が同じ `f` を持ち込み、`f` を使う | エラー | `I6` |
| OCaml で、二つの `open` が同じ `f` を持ち込み、`f` を使う | 後の `open` の `f` | `I6` |
| Idris 2 で、`export` の無い `g` をほかのモジュールから使う | `unresolved name` | `I7` |
| 入口でない二つのファイルの順を入れ替える | 同じ出力 | `I4` |

## 受けいれ条件

- `A1`: 5 言語の既存のテストが全て通る。
- `A2`: 調査した事項の「数行のプログラムでの結果」の Scala 3、F#、OCaml、Idris 2、Koka の 8 本が、どれも `42` を出す。
- `A3`: 選んだ 60 個のライブラリのうち Haskell を除く 50 個で、構文解析を通ったファイルを全て渡したとき、違うモジュールの定義の衝突で止まるものが無い。結果を、区分ごとのライブラリの数とともに `docs/research/` の新しい文書に記録する。

## テスト設計

各言語の `languages/<言語>/tests/` に、不変条件ごとのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0052_i1_lambdas_in_two_files_do_not_clash` のように、ADR の番号と不変条件の番号で始める。

- `I1`: 言語ごとに、同じ名前の関数とラムダを持つ二つのモジュールを渡し、リンクが通ることと、二つの関数がそれぞれの値を返すことを確かめる。
- `I2`: 二つのモジュールが同じ名前で引数の数の違う構築子を定義し、両方を使うプログラムで、パターンの照合がそれぞれの構築子を区別することを確かめる。
- `I3`: 定義の無い名前を参照するソースで、エラーの文字列が `unresolved name` と期待する行と列を含むことを確かめる。
- `I4`: 入口でない三つのファイルを、全ての順で渡し、出力が同じことを確かめる。
- `I5`、`I6`、`I7`: 境界の表の行ごとに、一つのテストを書く。
- `I8`: 既存の E2E のテストをそのまま使う。
- `A2`: 調査した事項の 8 本を、`I5` のテストに含める。
- `A3`: 手で確かめる。手順は、6 言語の人気ライブラリの検査の「再現」の節に従い、ファイルを全て一度に渡す。

## トレードオフ

推測した記号を出してリンクに任せる今の作りは、名前の表を作らずに済み、ファイルを一つずつ下ろせる。
しかし、推測した記号は、`open` や `import` を経た名前と一致せず、記号を修飾しない公開の関数どうしは衝突する。
二つの不足は、どちらも記号の付け方と名前の解決が下ろしの中で閉じていることから来るので、全ての入力の名前の表を先に作る形に変える。
代わりに、一つのファイルだけを渡したコンパイルは、ほかのファイルを参照すると、これまでより前の段でエラーになる。

下ろしが作る名前の修飾に、ファイルの内容のハッシュを使う選択肢も考えた。
ハッシュなら入力の順に依らない名前になるが、同じ内容のファイルを二つ渡すと同じ名前になり、記号の長さも増える。
これらの名前はソースから参照されないので、入力の番号で足りる。

Idris 2 と Koka の公開の関数を修飾しない作りは、修飾しない名前を他のファイルから使えるという点で、`import` の解決の代わりになっていた。
`import` を解決すれば、この作りは要らなくなり、衝突の原因だけが残るので、やめる。

## 参考文献

- [6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)
- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- tett23/mimoid `13e3d67c2c9665a23014fd10e7ae1df485751fe6` の `languages/common/src/ir.rs`、`languages/common/src/cli.rs`、`languages/{scala3,fsharp,ocaml,idris2,koka}/src/lower.rs`、`src/lib.rs`
