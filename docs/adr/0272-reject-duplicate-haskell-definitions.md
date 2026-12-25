# ADR 0272: Haskell で、同じ名前の二重の定義を誤りにする

Status: superseded-pending [{"part":"Mcor の検証に、直接の呼び出しの引数の数の検査を足すこと","by":["docs/adr/0294-check-argument-counts-of-direct-calls.md"],"kind":"supplement"}]

## 文脈

次のプログラムは、GHC では `Conflicting definitions for 'toEnum'` の誤りになる。
mimoid では、コンパイルが終わらない。

```haskell
data C = X | Y deriving Show
instance Enum C where
  toEnum 0 = X
  fromEnum _ = 0
  toEnum _ = Y
main = print (toEnum 0 :: C)
```

`toEnum` の二つの節の間に、`fromEnum` の節がある。
[Haskell 2010 の言語仕様](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html)の 4.4.3 節は、一つの関数の節を続けて書き、引数の数をそろえることを求める。
[3.17 節](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)は、一つのパターンの列に同じ変数を二度書くことを禁じる。

mimoid は、離れた節を別の関数として扱い、同じ名前の関数を二つ作る。
その結果は、コンパイルが終わらないほか、リンクの失敗、内部の誤り、誤った値にもなる。
標準ライブラリにも二重の定義が一つあり、利用者のプログラムの出力を変えている。

この ADR は、Haskell のフロントエンドで二重の定義を誤りにする。
加えて、同じ名前の関数を二つ持つ中間表現を、どの言語から来ても検証で誤りにする。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
GHC は 9.10.3 である。
行番号と、変更の前の mimoid の結果は、[ADR 0261](0261-derive-bounded-for-single-constructor-haskell-types.md) から [ADR 0263](0263-end-haskell-enumerations-at-the-last-constructor.md) までを実装する枝の `83e6d26d` のものである。

### GHC と mimoid の違い

GHC は、次の全てをコンパイルの誤りにする。
「終わらない」は、10 秒で止めたことを示す。

| 形 | 例 | mimoid |
| --- | --- | --- |
| 離れた節: トップレベル | `f 0 = 1; g n = n; f n = 2` | 終わらない |
| 離れた節: インスタンス | 上の `toEnum` | 終わらない |
| 離れた節: インスタンス | `show X = …; showsPrec …; show Y = …` | リンクの失敗 |
| 離れた節: クラスの既定 | `m _ 0 = 1; k _ = 5; m _ _ = 2` | 終わらない |
| 離れた節: `let`、`where` | `f 0 = 1; g = 2; f _ = 3` | `internal: no type for an integer literal` |
| 二つの定義: 関数でない名前 | 続けて書いた `f = 1; f = 2` | `f` は `1` |
| 二つの定義: 離れた名前 | `f = 1; g = 2; f = 3` | 内部の誤り |
| パターンの束縛と関数 | `(a, b) = (1, 2); a = 3` | リンクの失敗（トップレベル）、内部の誤り（`let`） |
| 節の間の型注釈 | `f 0 = 1; f :: Int -> Int; f n = n` | 通る。値は正しい |
| 節の引数の数の違い（関数） | `f 0 = \y -> y; f x y = x + y` | `internal: local 'y' is not in scope` |
| 節の引数の数の違い（メソッド） | `m True = \y -> y; m False y = 2` | 通る |

次の形も、GHC では誤りになる。
mimoid では、誤った意味のまま通るか、別の誤りになるか、終わらない。

| 形 | 例 | mimoid |
| --- | --- | --- |
| 一つのパターンの列に同じ変数 | `f x x = x`、`\x x -> x`、`case … of (x, x) -> x`、`(x, x) <- …`、`(a, a) = …` | 通る。後の変数を使う |
| 同じ変数（型が違う） | `f x@(x : _) = x` | 型の誤り |
| クラスのメソッドと関数 | `class A a where m :: …; m = 1` | 通る |
| フィールドと関数 | `data R = R { f :: Int }; f = 1` | 型の誤りか、終わらない（使いかたによる） |
| 二つのクラスの同じメソッド、二つの型の同じフィールド | `class A a where m :: …; class B a where m :: …` | 通る |
| 二つの型の同じ構築子 | `data A = X \| Y; data B = X \| Z` | 通る |
| 同じ名前の型、クラス、型シノニム | `data A = X; type A = Int` | 通る。型シノニムどうしだけは、[ADR 0230](0230-resolve-haskell-type-synonyms-in-any-order.md) が `type 'A' is defined twice` の誤りにする |
| 同じ名前のパターンシノニム | `pattern P = 1; pattern P = 2` | リンクの失敗 |
| 同じ名前のパターンシノニムと構築子 | `data A = X \| Y; pattern X = Y` | `conflicting exports for 'X'` |
| パターンシノニムの同じ引数、同じフィールド | `pattern P x x = (x, x)`、`pattern P {f, f} = (f, f)` | 引数は通る。フィールドはリンクの失敗 |
| パターンシノニムのフィールドと関数 | `pattern P {fld} = Just fld; fld = 1` | 終わらない |
| 一つの構築子の中の同じフィールド | `P { f :: Int, f :: Int }` | 通る |
| 型の引数の重複 | `data A a a`、`newtype N a a`、`type T a a`、`class C a a` | 通る |
| 二つの型注釈 | `f :: Int; f :: Int; f = 1`、`pattern P :: Int; pattern P :: Int` | 通る |

次の形は、GHC も mimoid も通し、同じ結果になった。

- 節を続けて書いた、前置と中置の混ざった定義（`g 0 y = y` と ``x `g` y = x * y``）。
- 内側の `let` が、外側の引数と同じ名前を定義すること。
- 一つの型の二つの構築子が、同じ名前と型のフィールドを持つこと。
- `_` を二つ書いたパターン。
- 型と構築子が同じ名前であること。

節の間に `{-# INLINE f #-}` を書いた関数は、GHC では誤り、mimoid では通る。
値は正しい。

`foreign import` と同じ名前の定義は、今も `'f' is defined twice` の誤りになる。

### 標準ライブラリの二重の定義

`Prelude.hs` は、`<$` を、`Functor` のメソッド（441 行）とトップレベルの関数（1586 行）の両方で定義している。
使う側では関数が選ばれるので、利用者がインスタンスに書いた `<$` は使われない。
次のプログラムは、GHC では `ownx`、mimoid では `fmapx` を出力する。

```haskell
data B a = B String a
instance Functor B where
  fmap f (B s a) = B (s ++ "fmap") (f a)
  x <$ B s _ = B (s ++ "own") x
main = case 'x' <$ B "" (1 :: Int) of B s c -> putStrLn (s ++ [c])
```

関数を消して、下の検査を入れた試作では、公開する 60 個の標準モジュールを全て取り込むプログラムが通った。
標準ライブラリの二重の定義は、この一つだけである。

### 原因

`group_decls`（`languages/haskell/src/infer.rs:3306`）は、続いた節だけを一つの関数にまとめる。
同じ名前が離れて現れると、二つ目の組を作り、誤りにしない。
インスタンスのメソッドの表は、二つ目の組を捨てる（同 5319 行）が、下ろしは両方の組から関数を作る。
記号はメソッドの名前から決めるので、同じ名前の関数が二つできる。

パターンの変数は、`mono_binds`（同 2787 行）が名前と型の表に入れる。
同じ名前は、後のものが前のものを上書きする。

### コンパイルが終わらない理由

コンパイラを 2 秒間調べると、どの例でも `propagate_interprocedural_purity`（`crates/mimoid-ir/src/mcore/purity.rs:265`）の中にいた。
この関数は、全ての関数の純粋さを、変わらなくなるまで計算し直す。
結果の欄は、関数の名前から決まる番号で選ぶ。
同じ名前の関数が二つあると、二つの関数が一つの欄を書き合う。
二つの純粋さが違えば、欄は一周ごとに必ず変わり、計算が終わらない。
純粋さが同じなら計算は終わり、二つの関数がそのままオブジェクトに書かれて、リンクが失敗する。

### 中間表現の検証

複数のモジュールをつなぐ `link_frontend_modules`（`src/lib.rs:210`）は、同じ名前で中身の違う関数を誤りにし、中身の同じ関数を一つにまとめる。
モジュールが一つのときは、この処理を通らない。

全ての入力は、最適化の前に `lower_frontend_core` を通り、`FrontendCoreModule::validate`（`crates/mimoid-ir/src/frontend_ir.rs:1744`）で検証される。
`validate` は、`LetRec` の中の名前と、CAF の宣言の重複を誤りにする。
関数の名前の重複は見ていない。

### ほかの言語

Scala 3 と F# は、引数の違う同じ名前のメソッドを許す。
mimoid は、この多重定義に対応していない（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の「実装しないこと」）。
0052 は、後の定義を使うと書いている。
今の版では、使わないメソッドでも、コンパイルが終わらないか、リンクが失敗する。
次の例は、10 秒を超えて終わらない。

```scala
def f(x: Int): Int = x + 1
def f(x: String): Int = 2
@main def run(): Unit = println(f(1))
```

OCaml は、同じ名前のトップレベルの定義を許す。
OCaml のフロントエンドは、前の定義の記号を `<名前>__shadowed<番号>` に変える（`languages/ocaml/src/lower.rs:1837`）ので、記号は重ならない。

### 試作

「実装すること」の変更を、次の検査を除いて試作した。
除いた検査を必要とする例が GHC で誤りになることは、GHC 9.10.3 で確かめた。

- パターンシノニムの重複（構築子との重複、引数、フィールド、型注釈を含む）
- 一つの構築子の中の同じフィールド
- 型の引数の重複

試作の結果は、次のとおりである。

- 二つの表のうち、試作に入れた形は、全て誤りになった。止まらない例も、リンクの失敗も無くなった。
- 検査を除いたパターンシノニムの重複は、中間表現の検証が `func 'syndup__ps_match_P' is defined twice` の誤りにした。
- Scala 3 と F# の多重定義は、中間表現の検証が `func 'f' is defined twice` などの誤りにした。
- `let { (x :: a, _) = p; (_, y :: a) = p }` は、最初の試作では `'a' is defined twice` の誤りになった。名前を集める処理（`pattern_binders`）が、型注釈の中の型変数も変数に数えるためである。数えないように直すと、GHC と同じ `(2,1)` を出力した。変更の前は `duplicate binding 'a_…' in LetRec` の内部の誤りになる。
- GHC が通す形は、同じ結果のまま通った。
- 上の `<$` のプログラムは、`ownx` を出力した。
- 中間表現の検証を入れた版で、`mimoid-ir` の 90 個、Scala 3 の 96 個、F# の 86 個、Idris 2 の 118 個、emet の 8 個の試験が、全て通った。
- OCaml と Koka の試験は、標準ライブラリのソースが手元に無く、動かしていない。CI で確かめる。
- Haskell の既存の試験は、28 ファイルの 125 個を動かした。通ったのは 124 個で、失敗した `adr0221_i11` は、出力するコードのハッシュが変わったためである。
- 上の三つの試験の結果は、`pattern_binders` を直す前の版のものである。直した後の版では、二つの表の例だけを動かした。

### 今あるソースへの影響

golem と peg-hs と、golem が使うパッケージのソースに、「名前の規則」と「一つの関数の定義」の検査を当てた。
多くのパッケージは、対応しない機能のために最後までコンパイルできないので、構文木だけを調べる道具で確かめた。
道具は、試作で除いた検査も行う。
パターンシノニムのフィールドと型注釈の重複だけは、文字列の検索で確かめた。

| ソース | ファイル | 構文を読めたもの | 新しい誤り |
| --- | ---: | ---: | ---: |
| golem（`90adf9c08`） | 1141 | 1132 | 0 |
| peg-hs（`758ba17`） | 256 | 250 | 0 |
| パッケージ 157 個 | 3098 | 2107 | 0 |

読めないファイルは、今も構文か CPP の誤りになるので、この変更では変わらない。
誤りの条件に当たったファイルは、aeson の試験の `tests/UnitTests/OptionalFields/Common.hs` の一つだけである。
二つの型が同じフィールドを持つファイルで、`DuplicateRecordFields` を有効にしているので、今も対応しない拡張の誤りになる。
検査の道具は、GHC が誤りにする例を見つけることを、上の表の例で確かめた。

### 命令数

コンパイルの命令数を、9 個の小さなプログラムと、構文解析器、CBOR の書き出しのビルドで測った。
試作には、[ADR 0271](0271-evaluate-values-matched-by-haskell-unit-and-boxed-patterns.md) の試作も入れてある。
差は -0.76 % から +0.14 % だった。

試作の差分と試したプログラムは、リポジトリに入れていない。
読み直しで足した例と、構文木を調べる道具は、その中の `reread/` にある。

## 実装すること

### 名前の規則

次の範囲ごとに、一つの名前を一度だけ定義できる。

| 範囲 | 名前 |
| --- | --- |
| モジュールの値 | トップレベルの関数とパターンの変数、クラスのメソッド、`data` と `newtype` とパターンシノニムのフィールド、`foreign import` |
| モジュールの構築子 | `data` と `newtype` の構築子、パターンシノニム |
| モジュールの型 | `data`、`newtype`、型シノニム、クラス |
| 一つの `let` か `where` | 関数とパターンの変数 |
| 一つのインスタンス、一つのクラスの既定の定義 | メソッド |
| 一組のパターン | 変数。一組は、関数の節かラムダの全ての引数、`case` の一つの枝、`<-` の左、パターンの束縛の左、パターンシノニムの引数である |
| 一つの型かクラスの宣言 | 型の引数 |

一つの型の複数の構築子が、同じフィールドを持つことは許す。
一つの構築子の中では許さない。

パターンの中の型注釈 `(x :: a)` の型変数 `a` は、パターンの変数に数えない。
二つのパターンが同じ型変数を書いてもよい。

後の ADR が足す次の宣言は、定義にも型注釈にも数えない。

- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の `type instance`
- [ADR 0210](0210-add-functional-dependencies-and-default-signatures.md) の `default 名前 :: 型`

### 一つの関数の定義

引数を一つ以上取る節が続くとき、その全体を一つの定義とする。
次のどれかがあると、そこで定義が終わる。

- ほかの名前の定義か、型注釈
- 型、クラス、インスタンス、優先順位（`infixl` など）の宣言

続いた節の引数の数が違えば、誤りにする。
引数の無い定義は、続けて書いても二つの定義である。

`{-# INLINE f #-}` のように、mimoid が読み捨てるプラグマは、定義を終わらせない。
この点は GHC より広く受け入れる。

型注釈も、一つの範囲で一つの名前に一つだけ書ける。
パターンシノニムの型注釈も同じである。
クラスのメソッドの型は、メソッドの定義に数える。

### 誤りの文面

| 誤り | 文面 |
| --- | --- |
| 二重の定義（値、構築子、型の引数） | `<行>:<列>: '<名前>' is defined twice` |
| 二重の定義（型） | `<行>:<列>: type '<名前>' is defined twice` |
| 引数の数の違い | `<行>:<列>: the equations of '<名前>' have different numbers of arguments` |
| 二つの型注釈 | `<行>:<列>: '<名前>' has two type signatures` |
| パターンの変数の重複 | `the patterns bind '<名前>' twice` |

型の文面は、[ADR 0230](0230-resolve-haskell-type-synonyms-in-any-order.md) が型シノニムに決めたものに、行と列を足したものである。
行と列は、二つ目に現れた場所である。
パターンの変数の誤りには、型の誤りと同じ条件で、`(in '<関数>')` が付く。

検査は、名前を集めるときに行う。
一つの範囲の定義は、その中の型を調べる前に確かめるので、内部の誤りや型の誤りより、原因に近い文面になる。
パターンの変数は、パターンの型を調べながら集める。
そのため `f x@(x : _) = x` のような例では、型の誤りが先に出ることがある。

### 標準ライブラリ

`Prelude.hs` の、トップレベルの `<$` を消す。
検査は標準ライブラリにも行い、例外を作らない。

### 中間表現の検証

`FrontendCoreModule::validate` は、`funcs` に同じ名前の関数が二つあれば、`func '<名前>' is defined twice` の誤りを返す。
中身が同じ関数でも誤りにする。

`validate_structural` には入れない。
これはモジュールをつなぐ前の検証で、つなぐ処理は、中身の同じ関数を一つにまとめるからである。

この検査は、フロントエンドの不具合を、終わらないコンパイルやリンクの失敗ではなく、関数の名前を示す誤りに変える。
Haskell の検査が全ての二重の定義を見つければ、Haskell ではこの誤りは出ない。
それでも入れるのは、次の理由による。

- 中間表現は、六つのフロントエンドと emet と、`mcore-ir` のファイルから来る。どれかの不具合で重複ができたときに、同じ止まりかたをする。
- `purity` のほかの最適化も、関数の名前を鍵にした表を使う。名前が一つだけであることは、中間表現の全体の前提である。
- 費用は、名前の集合を一度作るだけである。

`propagate_interprocedural_purity` は変えない。
名前が一つずつなら、欄を書くのは一つの関数だけである。

### 仕様書

[仕様書](../specifications.md)の Haskell の節に、名前の規則と、`INLINE` の違いを足す。
`mcore-ir` の節に、関数の名前が一つずつであることを足す。

### ほかの ADR との関係

| ADR | 扱い |
| --- | --- |
| [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) | 「実装しないこと」のうち、同じモジュールに同じ名前の定義が二つあるときに後の定義を使う決定を、この ADR が置き換える。フロントエンドが同じ記号の関数を二つ作れば、誤りになる |
| [ADR 0230](0230-resolve-haskell-type-synonyms-in-any-order.md) | 変えない。型シノニムの二重の定義の文面を、ほかの型にも使う |
| [ADR 0270](0270-pass-dictionaries-to-haskell-pattern-synonyms.md) | 決定は重ならない。0270 が作り直す `PatternSynonyms` の推論に、この ADR はパターンシノニムの名前の検査を足す。後に実装するほうが、`infer.rs` の近い行を合わせる |

採択するときは、0052 のステータスに、次の部分を `replace` として記録する。

> 「実装しないこと」のうち、同じモジュールに同じ名前の定義が二つあるときに後の定義を使う決定

## 実装しないこと

- 取り込んだ名前と、モジュールの中の定義のぶつかり。使った場所で決める今の規則を変えない。
- `DuplicateRecordFields`。今は、対応しない拡張の誤りになる。
- 使わない定義や、外側の名前を隠す定義への警告。
- 中間表現の検証を、構築子や組み込みの重複に広げること。
- Scala 3 と F# の多重定義に対応すること。この ADR は、止まりかたを、名前を示す誤りに変えるだけである。

## CLI の呼び出しとヘルプ

変えない。
二重の定義があるときの終了コードは、ほかのコンパイルの誤りと同じ `1` である。

## 不変条件

- I1: 「名前の規則」の範囲で名前を二度定義したプログラムは、コンパイルの誤りになる。
- I2: 一つの関数の節は、続いていて、引数の数が同じである。ほかの形は誤りになる。
- I3: GHC が通すプログラムは、この変更で誤りにならない。
- I4: 最適化に渡す中間表現の関数の名前は、全て違う。どのフロントエンドから来た入力でも同じである。
- I5: 利用者がインスタンスに書いた `<$` を使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 一つ目の表の、二重の定義と離れた節の行 | `is defined twice` | I1, I2 |
| 一つ目の表の、引数の数が違う二つの行 | `different numbers of arguments` | I2 |
| 二つ目の表の、パターンの変数の行と、パターンシノニムの引数 | `the patterns bind` | I1 |
| 二つ目の表の、型が違う同じ変数の行 | コンパイルの誤り | I1 |
| 二つ目の表の、型、クラス、型シノニムの行 | `type 'A' is defined twice` | I1 |
| `let { (x :: a, _) = p; (_, y :: a) = p }` | 通る | I3 |
| 二つ目の表の、二つの型注釈の行 | `has two type signatures` | I1 |
| 二つ目の表のほかの行 | `is defined twice` | I1 |
| 引数の無い定義を続けて書いた `f = 1; f = 2` | `is defined twice` | I1 |
| 「GHC と mimoid の違い」の、GHC も mimoid も通す五つの形 | 同じ値 | I3 |
| 節の間に `{-# INLINE f #-}` | 通る | I2 |
| 全ての公開する標準モジュールの取り込み | 通る | I3 |
| 同じ名前の関数を二つ持つ中間表現。純粋さが違う組と、中身が同じ組 | `func '…' is defined twice` | I4 |
| 中身の同じ関数を持つ二つのモジュールをつなぐ | 通る | I4 |
| 「標準ライブラリの二重の定義」のプログラム | `ownx` | I5 |

## 受けいれ条件

- A1: 新しい試験が、CI の macOS と Linux で通る。
- A2: 六つのフロントエンドと emet の今ある試験が通る。変えてよい期待値は、Haskell の出力するコードのハッシュ（`adr0180_i7` と `adr0221_i11`）だけである。

## テスト設計

`languages/haskell/tests/adr0272.rs` に置く。
期待する値は、GHC 9.10.3 で動かした結果を使う。

- `adr0272_i1_names_are_defined_once`: 「名前の規則」の表の範囲ごとに、二重の定義の文面を確かめる。
- `adr0272_i2_equations_are_contiguous`: 離れた節と、引数の数の違い。
- `adr0272_i3_valid_programs_still_compile`: 通る形と、全ての標準モジュールの取り込み。
- `adr0272_i5_instances_choose_replace`: `<$` のプログラム。

`crates/mimoid-ir/tests/adr0272.rs` に置く。

- `adr0272_i4_function_names_are_unique`: 中間表現の行。検証だけを呼び、最適化は動かさない。

## トレードオフ

- 今は通る二重の定義が、誤りになる。GHC でも誤りになるので、GHC で動くプログラムには当たらない。調べた golem、peg-hs、157 個のパッケージのソースにも、新しく誤りになるものは無かった。
- 中間表現の検証は、フロントエンドに隠れた不具合があると、今は動いている入力を誤りにする。試した五つの組の試験では、一つも無かった。

選ばなかった案は、次のとおりである。

- 離れた節を一つの関数にまとめる案。コンパイルは通るが、GHC で誤りになるプログラムを受け入れ、間の定義を書き忘れたり、名前を書き間違えたりしたときに気付けない。
- フロントエンドの検査だけを入れる案。ほかの言語の不具合で、コンパイルが終わらない形が残る。
- 中間表現の検証だけを入れる案。誤りに出る名前が、ソースの名前ではなく内部の記号になる。パターンの変数や、型の二重の定義は見つからない。
- `propagate_interprocedural_purity` の周回数に上限を付ける案。計算は終わるが、同じ名前の関数が残り、リンクの失敗か誤ったコードになる。
- `<$` のメソッドのほうを消す案。GHC と違い、インスタンスに `<$` を書けなくなる。

## 参考文献

- [Haskell 2010 Language Report, 4.4.3 Function and Pattern Bindings](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html)
- [Haskell 2010 Language Report, 3.17 Pattern Matching](https://www.haskell.org/onlinereport/haskell2010/haskellch3.html)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)
- [ADR 0210](0210-add-functional-dependencies-and-default-signatures.md)
- [ADR 0230](0230-resolve-haskell-type-synonyms-in-any-order.md)
- [ADR 0270](0270-pass-dictionaries-to-haskell-pattern-synonyms.md)
