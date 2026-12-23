# ADR 0226: Haskell の公開の一覧に修飾した名前で書いたものを、修飾しない名前で公開する

Status: accepted-pending

## 文脈

Haskell では、公開の一覧に、修飾した名前を書ける。
次の `R` を取り込むと、GHC では `f` と `Pretty` を使える。

```haskell
module R (M.Pretty(..), M.f) where

import qualified M
```

mimoid の Haskell フロントエンドは `R` を受けいれるが、`R` を取り込む側で `unknown function 'f'` や `unknown class 'Pretty'` の誤りになる。
`M` を修飾して取り込み、一部だけを公開し直すモジュールは、この誤りのために使えない。

この ADR は、公開の一覧の名前をスコープから引いて、修飾しない名前で公開する。
同じ処理にある、構築子とフィールドの選びかたの誤りも直し、型にパターンシノニムを添える `T(.., P)` の形も読む。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) を実装したブランチの `bc328a6` で、行番号もこの版のものである。
GHC は 9.14.1 である。
mimoid の結果は、ネイティブの実行形式のものである。
別の版を使った結果は、その場所に版を書く。

### GHC との比較

次の表の `M` は、`f`、`<+>`、データ型 `T`（構築子 `C`、`D` と、`D` のフィールド `fld`）、`newtype` の `N`、型シノニム `Syn`、クラス `Pretty` を公開する。
断りが無ければ、`R` は `import qualified M` と書く。

| 公開の一覧 | GHC | mimoid |
| --- | --- | --- |
| 関数 `M.f`（`import M`、`import qualified M as X` と `X.f` も同じ） | `f` を公開 | 取り込む側で `unknown function 'f'` |
| 演算子 `(M.<+>)` | `<+>` を、優先順位とともに公開 | `unknown function '<+>'` |
| 型 `M.T`、型シノニム `M.Syn` | 公開 | `unknown type 'T'`、`unknown type 'Syn'` |
| 構築子とフィールド `M.T(..)`、`M.T(C)`、`M.T(D, fld)`、`M.N(..)` | 公開 | `unknown constructor 'C'`、`unknown function 'fld'` など |
| フィールドだけの `M.fld` | 公開 | `unknown function 'fld'` |
| クラス `M.Pretty(..)`、`M.Pretty` | 公開 | `unknown class 'Pretty'` |
| メソッド `M.Pretty(pretty)`、`M.pretty` | 公開 | `unknown function 'pretty'` |
| 構築子だけの `M.C` | 誤り | 誤り |
| `R` が自分の `f` も定義するときの `M.f` | `M` の `f` を公開 | `unknown function 'f'` |
| `R` が自分の名前で修飾した `R.f`、`R.V(..)`、`(R.<+>)` | 自分の定義を公開 | `exported name 'R.f' is not in scope` |
| `M.f, X.f`（同じ `M` を二つの名前で取り込む） | `f` を一つ公開 | `unknown function 'f'` |

`import M` と `M.T(..)` の組だけは、構築子とフィールドを使えた。
構築子とフィールドは修飾しない名前で公開されるからである。

同じ処理に、修飾した名前とは別の食い違いもある。

| 公開の一覧 | GHC | mimoid |
| --- | --- | --- |
| `T(..)`。`import M (T)` と `import qualified M as X` があり、`C` は `X.C` としてだけスコープにある | `C` も公開 | `unknown constructor 'C'` |
| `T(..)`。`R` が、フィールドと同じ名前の関数 `fld` も定義する | `M` のフィールドを公開 | `R` の関数 `fld` を公開 |
| `T(Nope)`。`T` に無い名前、またはスコープに無い構築子 | 誤り | 受けいれる |
| `M.f, M2.f`、`M.T, M2.T`、`module M, module M2`（別のものが同じ名前になる） | 誤り | 受けいれる |
| `M.Syn, M2.Syn`（二つのモジュールが、別々に `type Syn = Int` を定義する） | 誤り | 受けいれる |
| `Z.f`（`Z` が二つのモジュールの別名で、どちらにも `f` がある） | 誤り | 受けいれる |
| `R.f`（`import qualified M as R` と書き、`M` と `R` の両方が `f` を定義する） | あいまいの誤り | `M` の `f` を選び、`R.f` の名前で公開する |
| `M.T(M.C)`、`M.T(M.D, M.fld)`（括弧の中も修飾する） | 公開 | 取り込む側で `unknown constructor 'C'` |

Haskell 2010 Report の 5.2 節も同じ決まりを書いている。
型とクラスの名前は修飾してよく、括弧の中の名前は修飾しない。
括弧の中の修飾は GHC の拡張で、`M.T(M2.C)` のように、修飾した名前が `T` の構築子を指さなければ誤りになる。
`T(..)` は、修飾の有無によらず、スコープにある構築子とフィールドを全て公開する。
公開する名前は、修飾しない形で互いに異ならなければならない。

### パターンシノニムとの組

`PatternSynonyms` を使うと、パターンシノニムを型に添えて公開できる。
取り込む側が `T(..)` と書けば、添えたものも取り込まれる。
次の表の `P` は、`T` の値に当たるパターンシノニムである。
mimoid の結果は、`e710abd` の実行形式と、`bc328a6` のコードを読んで確かめた。

| 公開の一覧 | GHC | mimoid |
| --- | --- | --- |
| `T(P)`、`T(C, P)` | 公開 | 公開 |
| `T(.., P)`、`T(P, ..)` | 公開 | 構文の誤り（`ExportItem` が読まない） |
| 結果の型が型変数のパターンシノニムを添える | 公開 | 型を確かめない |
| 結果の型が `Bool` のパターンシノニムを添える | 誤り（GHC-66025） | 型を確かめない |
| クラス `K(.., P)` と型シノニム `S(P)` に添える | 誤り（GHC-66775） | 確かめない |
| レコードのパターンシノニムのフィールド `T(P, pf)`、`T(pf)` | 公開 | 確かめない |
| 添えて公開された `T` を取り込み、`T(..)` で公開し直す | `P` も公開 | `P` を公開しない |
| 自分の `P` があり、`T(..)` とだけ書く | `P` を公開しない | `P` を公開しない |

conduit の `Data.Acquire.Internal` は、`ReleaseType (.., ReleaseException)` と書く。
`Data.Acquire` は、それを取り込み、`ReleaseType (..)` で公開し直す。

### 同じ名前のフィールド

`DuplicateRecordFields` を有効にすると、一つのモジュールが、別の型の同じ名前のフィールドを公開できる。
次の `R` は、GHC も mimoid（`e710abd`）も受けいれる。

```haskell
{-# LANGUAGE DuplicateRecordFields #-}
module R (A(..), B(..)) where

data A = A { x :: Int }
data B = B { x :: Int }
```

取り込む側で、GHC はフィールドの関数 `x` をあいまいの誤りにする。
取り込む側でも拡張を有効にすれば、`B { x = 2 }` の形の構築とパターンでは使える。
拡張が無い `R` は、重なりの誤り（GHC-97219）になる。
フィールドと、同じ名前の関数を並べて公開することは、拡張が無くても受けいれる。

mimoid の公開の表は、値の名前ごとに一つだけを持つ。
このため、`x` は後に書いた型のものだけが残る。
自分のモジュールの値の表（`own_top`）も同じで、`R` の中で引ける `x` は `B` のものだけである。
構築子は、自分のフィールドの一覧（`CtorInfo` の `fields`）を別に持つ。

### `HaskellInterface` の構築子の取り違え

`HaskellInterface` の `data_types` は、型の構築子を、公開の表から名前だけで引く。
main `df0fd34` に [ADR 0184](0184-call-c-functions-from-haskell.md) と [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) を実装したブランチの `bffc347` で、次の `X` と `Y` を公開し直す `R` の `data_types` を出力した。

```haskell
module X (T) where
data T = A Int | C Int

module Y (U(..)) where
data U = N | A Bool Int
```

| `R` | `T` の構築子 | `U` の構築子 |
| --- | --- | --- |
| `(T, U(..))`、`import X`、`import Y` | **`U` の `A`** | `N`、`A` |
| `(X.T, Y.U(..))`、`import X`、`import Y` | **`U` の `A`** | `N`、`A` |
| `(X.T, Y.U(..))`、`import qualified X`、`import qualified Y` | 無し | 無し |

正しい `T` の構築子は、どの行でも「無し」である。
取り違えは、修飾しない一覧でも今起きる。
[ADR 0179](0179-report-unexported-constructors-in-haskell-interface.md) が同じ誤りを調べ、型の照合で直すと決めている（未実装）。
公開の処理だけを直すと、三つ目の行も `U` の `A` を取り違えるようになる。

### `module M` の形との関係

`module M` は、修飾しない名前 `e` と修飾した名前 `M.e` の両方でスコープにあるものを公開する。
そのため、`import qualified M` だけのときの `module M` は、何も公開しない。
修飾して取り込んだものを公開し直すには、修飾した名前を書くか、`import M` も書くしかない。

mimoid の `module M` は、`import M` でも `import qualified M` でも GHC と同じ結果になった。
この形は、`M.` を除いた名前で公開するので、この不具合を持たない（`infer.rs:4655-4668`）。
`module M, M.f` は、`import M` のときだけ正しく動く。
`f` を `module M` のほうが公開するからである。

### 原因

場所は `languages/haskell/src/infer.rs` である。

| 番号 | 行 | 内容 |
| --- | --- | --- |
| 1 | 4827、4836、4894、4895 | 公開の表のキーに、一覧に書いた `M.f` をそのまま使う。取り込む側は `f` と `R.f` を作るはずの所で、`M.f` と `R.M.f` を作る（3503-3511） |
| 2 | 4603-4618、4863、4883-4889 | 構築子とフィールドを、修飾しない名前だけで探す |
| 3 | 4883-4889 | 自分のモジュールの同じ名前の値を先に選び、型のフィールドかどうかを確かめない |
| 4 | 4861-4893 | 括弧の中の名前が見つからなくても、誤りにしない |
| 5 | 4827 ほか | 公開の表に同じ名前が二度入ると、後のものだけが残る |
| 6 | 4821-4824 | 値の候補が二つ以上あっても、先頭のものを選ぶ |
| 7 | 3548-3562、3634-3660 | 自分の定義を、クラスを除き、`R.f` の形でスコープに入れない。このため、式に書いた `R.f` も `unknown function 'R.f'` になる |
| 8 | 400-406 | 型シノニムを、定義した場所ではなく、引数の数と右辺で見分ける |
| 9 | `languages/haskell/grammar/Haskell.hpeg` の 35-38 | 括弧の中に、`..` とほかの名前を並べて書けない |

`HaskellInterface::exports` の `name` も、同じ表のキーから作る（`program.rs:1113-1124`）。
`HaskellInterface::data_types` の `name` も同じで、`M.T` になる。
このため、emet などの呼び出し元が見る名前も `M.f` や `M.T` になる。

### 使われる度合い

`languages/haskell/popular-libs.tsv` の 20 個のリポジトリの 2669 ファイルのうち、54 ファイルが公開の一覧に修飾した名前を書いている。
hakyll の `Hakyll.Core.Compiler` は、その例である。
golem と peg-hs には無かった。
どちらも、注釈を除いた公開の一覧を正規表現で調べた数である。

## 実装すること

公開の一覧の項目を、次の順で処理する。

1. 書いた名前を、修飾も含めてスコープから引く。`R` 自身の名前で修飾した名前は、`R` の定義も候補にする。
2. 見つかったものを、修飾を除いた名前で公開の表に入れる。
3. 括弧の中の名前は、1 で見つけた型かクラスに属するものを、スコープから探す。修飾しない名前は、修飾した形でだけスコープにあるものにも当たる。修飾した名前は、書いたとおりの修飾で引く。

値、型、型シノニム、クラス、メソッド、フィールド、パターンシノニムは、全てこの順で処理する。
`T(..)` は、属するもののうち、スコープにあるものだけを公開する。

### 属するものの決めかた

属するかどうかは、同じ名前かではなく、次のとおりに決める。

| 種類 | 属する条件 |
| --- | --- |
| 構築子 | 構築子の型が、その型である |
| フィールド | その型の構築子のフィールドの一覧にある |
| メソッド | メソッドのクラスが、そのクラスである |
| パターンシノニムと、そのフィールド | 親がデータ型で、パターンシノニムの結果の型が、その型か型変数である |

パターンシノニムは、名前を書いたときだけ型に添える。
ただし、取り込み元が型に添えて公開したパターンシノニムは、スコープにあれば `T(..)` に含める。

文法は、括弧の中に `..` とほかの名前を、どの順でも並べられるようにする。
`T(.., P)` は、`T(..)` が公開するものに `P` を加える。
`PatternSynonyms` の指定が無くても受けいれる。
[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) が、構文を足す拡張を、指定に関わらず受けいれると決めたからである。

型シノニムは、定義したモジュールと名前で見分ける。
右辺が等しくても、別々に定義したものは別のものとする。
このため、別々に定義した同じ名前のシノニムを二つ取り込み、修飾せずに使う型も、`ambiguous type` の誤りになる。
GHC も誤りにする。

### 誤り

次のものは誤りにする。
文面の `<名前>` は、一覧に書いたとおりに示す。

| 条件 | 誤り |
| --- | --- |
| 名前がスコープに無い | `exported name '<名前>' is not in scope`（今と同じ） |
| 括弧の中の名前が、その型かクラスに属さないか、スコープに無い | `exported name '<型>(<名前>)' is not in scope` |
| 添えられないパターンシノニム（表の条件を満たさない） | `pattern synonym '<名前>' cannot be exported with '<型>'` |
| 修飾した名前が、二つ以上の別のものに当たる | `ambiguous exported name '<名前>'`。クラスを含むときは、[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) の文面のまま |
| 別のものが、同じ種類の同じ名前で公開される | `conflicting exports for '<修飾しない名前>'` |

重なりは、値、型とクラス、構築子とパターンシノニムの三つの種類ごとに調べる。
`module M` が公開するものとの重なりも調べる。
同じものを二度書くことは、誤りにしない。

値の重なりは、片方でも型のフィールドなら、誤りにしない。
公開の表には、今と同じく、後に書いた項目の値だけを残す。
フィールドどうしの重なりは、`DuplicateRecordFields` の指定が無くても受けいれる。
理由は `T(.., P)` と同じである。
括弧の中のフィールドの名前がその型に属し、その名前でスコープにある値が別の型のフィールドだけのときは、値を公開せず、誤りにもしない。
先のフィールドが値の表に残っていないためで、構築とパターンでは、構築子の一覧から使える。

### 自分のモジュールの名前

自分のモジュールの定義は、`R.f`、`R.T`、`R.C` の形でも引けるようにする。
式、パターン、型でも同じとする。
取り込みの別名が自分のモジュールの名前と同じで、同じ名前の別のものがあれば、あいまいの誤りにする。

### `HaskellInterface`

`exports` と `data_types` の `name` は、修飾を除いた名前になる。
`data_types` の構築子は、`type_name` が型の `qualified_name` と等しいものだけを入れる。
この照合は、[ADR 0179](0179-report-unexported-constructors-in-haskell-interface.md) の「型の照合」と同じものである。
0179 を先に実装したときは、そのまま使う。
この ADR を先に実装するときは、照合だけをこの変更に入れ、`declared_constructors` は 0179 に残す。

### 仕様書

[仕様](../specifications.md)の Haskell の節に、公開の一覧の決まりを書く。

## 実装しないこと

- `module M` の形が公開するものの変更。重なりの検査だけを足す。
- 修飾しない `f` が、自分の定義と取り込んだものの両方に当たるときと、二つの取り込みに当たるときの検査。GHC は誤りにし、mimoid は一つを選ぶ。GHC が受けいれるプログラムの意味は変わらない。
- 公開の一覧の名前の前に `pattern` と `type` を書く形。
- 同じ名前のフィールドの関数を、公開の表に二つ以上持つこと。GHC は取り込む側の関数 `x` をあいまいの誤りにし、mimoid は後に書いた型のものを使う。`A(..), B(B)` のように先の型のフィールドだけを公開すると、GHC では関数 `x` を使えるが、mimoid では `unknown function 'x'` になる。今も、`B` の `x` を公開するので動かない。
- 取り込みの一覧の変更。`import R (T(..))` は、`R` が `T` に添えたものを、今と同じ仕組みで取り込む。
- `HaskellDataSig` のフィールドの追加。0179 が決める。
- `GHC.Exts` と `Data.ByteString.Internal` にある、`Int(I#)` などの特別な扱いの変更。

## 不変条件

- I1: 公開の一覧に修飾した名前で書いたものは、取り込む側で、修飾しない名前と、取り込んだモジュールの名前で修飾した名前の両方で引ける。結果は GHC と同じになる。
- I2: 括弧の中の名前と `..` は、その型かクラスに属し、スコープにあるものだけを公開する。
- I3: 前の節の表の条件に当たる一覧は、誤りになる。
- I4: `HaskellInterface` の `exports` と `data_types` の名前は、修飾を含まない。`core_symbol` は、定義したモジュールのシンボルである。`data_types` の構築子は、その型の構築子である。
- I5: 自分のモジュールの名前で修飾した名前は、同じ別名の取り込みに同じ名前の別のものが無ければ、自分の定義を指す。
- I6: 修飾した名前を書かない、GHC が受けいれる一覧の結果は、I2 で変わるものを除いて変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の一覧 `module R () where` | 何も公開しない | I6 |
| `M.f`、`(M.<+>)`、`M.T`、`M.Syn`、`M.T(..)`、`M.T(C)`、`M.fld`、`M.Pretty(..)`、`M.pretty` | GHC と同じ | I1, I4 |
| `import qualified M as X` と `X.f` | `f` を公開 | I1 |
| `R` が `R.f` を公開し、`R2` が `R` を取り込んで `R.f` を公開する | `R2` から `f` を引ける | I1, I5 |
| `f` を定義する `R` の `M.f` | `M` の `f` | I1 |
| `M.T` だけの一覧と、取り込む側の `C` | `unknown constructor 'C'` | I2 |
| `T(..)` と、`X.C` としてだけスコープにある `C` | `C` を公開 | I2 |
| `T(..)` と、`R` が定義した同じ名前の関数 `fld` | `M` のフィールド `fld` | I2 |
| `import qualified M (T)` と `M.T(..)` | `T` だけを公開 | I2 |
| `M.T(M.C)`、`M.T(M.D, M.fld)` | `M.T(C)`、`M.T(D, fld)` と同じ | I1, I2 |
| `M.T(M2.C)`（`M2` の `C` は別の型の構築子） | 誤り | I2, I3 |
| `T(P)`、`T(.., P)`、`T(P, ..)`、`T(P, pf)`、結果の型が型変数の `P` | 公開 | I2 |
| 結果の型が `Bool` の `P` を添える `T(P)`、`K(.., P)`、`S(P)` | 誤り | I3 |
| `P` を添えた `T` を取り込み、`T(..)` で公開し直す | `P` も公開 | I2 |
| 自分の `P` があり、`T(..)` とだけ書く | `P` を公開しない | I2 |
| `M.C`、`M.nope`、`M.T(Nope)` | 誤り | I3 |
| `T(D, fld)` と、`fld` を取り込まない `import M (T(D))` | 誤り | I3 |
| `M.f, M2.f`、`module M, module M2` | 重なりの誤り | I3 |
| 別々に定義した `type Syn = Int` の `M.Syn, M2.Syn` | 重なりの誤り | I3 |
| `M` を二つの名前で取り込んだ `M.Syn, X.Syn` | 一つ公開 | I1 |
| `DuplicateRecordFields` を書いた `A(..), B(..)` と `A(A, x), B(B, x)`（どちらもフィールド `x` を持つ） | 受けいれ、`B { x = 2 }` の構築とパターンが動く | I6 |
| 上の `R` を取り込み、`A(..), B(..)` で公開し直す | 同じ | I6 |
| `M.T(..)` と、`fld` という名前の別の関数 `M3.fld` | 受けいれる | I6 |
| `M.f, X.f`（同じもの）、`module M, M.f` | `f` を一つ公開 | I1 |
| 同じ名前の型と構築子（`data V = V Int` の `M3.V`） | 型だけを公開し、重なりの誤りにしない | I2, I3 |
| 式の `R.f` | 自分の `f` | I5 |
| `import qualified M as R` と、`M` と `R` の両方の `f` があるときの `R.f` | あいまいの誤り | I3, I5 |
| `(X.T, Y.U(..))` の `data_types`（調査の `X`、`Y`） | `T` の構築子は無し、`U` は `N`、`A` | I4 |
| `import qualified M` だけの `module M` | 何も公開しない | I6 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、ネイティブと wasm で期待のとおりになり、受けいれるか拒むかが GHC 9.14.1 と一致する。
  表に無い、`PatternSynonyms` と `DuplicateRecordFields` の指定が無いときの受けいれは、[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) に従い、GHC と違ってよい。
- A2: `languages/haskell/tests/` の今ある試験が通る。
- A3: `languages/haskell/popular-libs.tsv` の検査で、通るファイルが減らない。減るときは、GHC も拒むものに限り、一覧を実装の PR に書く。

## テスト設計

`languages/haskell/tests/adr0226.rs` に置く。

- `adr0226_i1_qualified_exports_are_visible_unqualified`
- `adr0226_i2_subordinate_names_belong_to_the_type`
- `adr0226_i3_invalid_export_lists_are_errors`
- `adr0226_i4_interface_names_have_no_qualifier`: `data_types` の名前と構築子も確かめる。
- `adr0226_i5_own_module_name_qualifies_own_definitions`
- `adr0226_i6_unqualified_and_module_exports_are_unchanged`: 同じ名前のフィールドの例も確かめる。

## トレードオフ

### キーの修飾を除くだけにする

原因の 1 だけを直す案は、数行で済み、`import M` のときの `M.f` は動く。
しかし、`import qualified M` のときの `M.T(..)` は、構築子を探せないので動かない。
`M.f, M2.f` は、今は使えない二つの名前になるだけだが、修飾を除くと、誤りも出ずに片方の `f` だけが残る。
このため、探しかたと重なりの検査も同じ変更で直す。

### 今通る一覧を誤りにする

`T(Nope)`、重なる `module M, module M2`、型の合わないパターンシノニムを添えた `T(P)` は、今は通り、この ADR の後は誤りになる。
どれも GHC が拒む一覧なので、既存の Haskell のプログラムには影響しない。
標準ライブラリのソースに同じ誤りがあれば、A2 の試験で見つかる。

### 同じ名前のフィールドの関数を全て持つ

公開の表が、同じ名前の値をいくつも持てば、取り込む側の `x` を GHC と同じあいまいの誤りにできる。
しかし、`own_top`、公開の表、`HaskellInterface` の形を全て変えることになる。
今動くプログラムの結果は変わらないので、この ADR では持たない。

## 参考文献

- [Haskell 2010 Language Report, 5.2 Export Lists](https://www.haskell.org/onlinereport/haskell2010/haskellch5.html)（2026-12-23 に取得した）
- [ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)
- [GHC User's Guide: Pattern synonyms, Import and export of pattern synonyms](https://downloads.haskell.org/ghc/9.14.1/docs/users_guide/exts/pattern_synonyms.html)
- [ADR 0179](0179-report-unexported-constructors-in-haskell-interface.md)
- [ADR 0180](0180-identify-haskell-classes-by-qualified-name.md)
- [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md)
