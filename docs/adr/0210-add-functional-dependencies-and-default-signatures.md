# ADR 0210: Haskell の `FunctionalDependencies` と `DefaultSignatures` を足す

Status: accepted-pending {"depends":["docs/adr/0207-add-haskell-data-binary.md","docs/adr/0221-support-the-rest-of-ghc2021.md"]}

## 文脈

mimoid の Haskell フロントエンドは、一般のパッケージのソースを、変えずに動かすことを目指す。
[ADR 0221](0221-support-the-rest-of-ghc2021.md) は、多引数のクラスと、制約を持ち越して解く仕組みを足す。
しかし、GHC2021 に入っていない `FunctionalDependencies` と `DefaultSignatures` は、次の ADR に回した。

`FunctionalDependencies` は、多引数のクラスの引数の一部から、残りの引数が決まることを宣言する拡張である。
`DefaultSignatures` は、メソッドの既定の本体に、メソッドの型より強い制約を付ける拡張である。

golem が固定する外部の 157 パッケージのうち、35 が、二つのどちらかをクラスの宣言に使う。
その 35 か、同じ拡張を使う GHC 付属の mtl、deepseq、binary に、直接か間接に依存するものは、136 ある。
二つが無いと、これらのパッケージを、ソースを変えずに読めないことが多い。

この ADR は、二つの拡張を、GHC 9.10.3 と同じ振る舞いで足す。
`GHC.Generics` は、0221 の段 7 が足すものを使い、ここでは決めない。

## 調査した事項

調べた版は、mimoid main `db5027a`、golem `d28157602`、peg-hs `758ba17`、GHC 9.10.3 である。
調査は 2026-12-23 に、macOS の aarch64 で行った。
GHC のソースの場所は、タグ `ghc-9.10.3-release` のものである。

### 使われかた

157 パッケージのソースから、試験、ベンチマーク、例のディレクトリーを除き、コメントを消して数えた。
正規表現で数えたので、書きかたによる漏れと余分がありうる。
0221 は、同じパッケージの集まりで、`DefaultSignatures` を 21、どちらかを使うものを 34 と数えた。
この ADR の 22 と 35 を正とする。
lens-aeson の既定の型注釈は `_Number` の一つだけで、関数従属は無い。
0221 の数えかたが、`_` で始まる名前を漏らしていれば、差の一つずつに合う（推測）。

| 使う形 | パッケージ | ファイル | 数 |
| --- | ---: | ---: | ---: |
| 関数従属を持つクラスの宣言 | 22 | 50 | 102 クラス |
| 既定の型注釈 | 22 | 34 | 96 個 |
| 両方 | 9 | | |
| どちらか | 35 | | |

関数従属を持つ 102 クラスのうち、54 は、`s -> a, t -> b` のように二つ以上の従属を持つ。

既定の型注釈を、`Generic` を使うかで分けると、次のとおりである。

| 既定の型注釈 | パッケージ | 個数 |
| --- | --- | ---: |
| `Generic` か `Generic1` を含まない | 含まないものだけを持つのは 11: StateVar、basement、comonad、free、indexed-profunctors、indexed-traversable、lens-aeson、lsp-types、mono-traversable、prettyprinter、semirings | 51 |
| `Generic` か `Generic1` を含む | 11: adjunctions、aeson、boring、cereal、data-default、hashable、invariant、lens、random、serialise、vector | 45 |

後の 11 のうち、adjunctions と invariant は、`Generic1` だけを使う。
aeson と hashable は、`Generic1` も使う。
0221 は `Generic1` を足さないので、`Generic1` を含む既定の型注釈は、この ADR と 0221 の後も読めない。

golem の 492 ファイルと peg-hs では、次のとおりである。

| 項目 | golem | peg-hs |
| --- | --- | --- |
| 二つの拡張を使うクラスの宣言 | 無い | `verification/TemplatesTranslatedProbe.hs` の `ToLean` の一つ。`Generic` を使う |
| mtl のクラス（`MonadState` など）の名前 | 無い | 無い |
| mtl のモジュールの import | 13 | 有る。`Control.Monad.State.Strict` だけ |
| 既定のメソッドに頼る空のインスタンス（`NFData`、`Binary` など） | 無い | 無い（`ToLean` を除く） |

golem の 13 の import は、[ADR 0201](0201-add-haskell-monad-transformers.md) の、クラスを使わないモジュールで通る見込みである（推測）。

### 通るようになる数

「通るようになる」を、次の二つに分けて数えた。
どちらもソースの文字列からの見積もりで、コンパイルして確かめていない。

| 数えたもの | 数 |
| --- | ---: |
| 二つの拡張を使う 35 パッケージか、mtl、deepseq、binary に依存するパッケージ（自分を含む） | 157 のうち 136 |
| 35 パッケージだけで数えたもの | 157 のうち 96 |
| 35 のうち、自分のソースに、ほかに読めない機能が見つからないもの | 7 |
| 自分と、157 の中の依存先の全てに、ほかに読めない機能が見つからず、二つの拡張を要るもの | 5 |

一つ目と二つ目は、この ADR が無いことが妨げになりうる数の、上の見積もりである。
依存先のうち、二つの拡張を使わないモジュールだけを import するパッケージも含む。
四つ目は、この ADR と 0221 の後に新しく読める数の、上の見積もりである。

7 は、StateVar、comonad、data-default、indexed-profunctors、lens-aeson、semialign、witherable である。
5 は、StateVar、cookie、data-default、data-default-class、indexed-profunctors である。
cookie と data-default-class は、自分では使わず、依存先が使う。

「ほかに読めない機能」には、次のものを数えた。
`GADTs`、`TemplateHaskell`、`QuasiQuotes`、`DerivingVia`、`DeriveAnyClass`、`QuantifiedConstraints`、`ImplicitParams`、箱に入れない値の拡張、`Lift` と `Data` の導出、`Generic1`、C の関数、`GHC.Exts` などの GHC の内部のモジュールである。
拡張の宣言だけがあり、その構文を使わないファイルも数えたので、数え過ぎがある。
基本ライブラリに無いモジュールは数えていないので、5 より少なくなりうる。

golem と peg-hs のファイルでは、次の二つが変わる。

- golem で、自分のソースのためにこの ADR が要るファイルは無い。
  golem-layout が使う prettyprinter は、`Pretty` の宣言に `default pretty :: Show a => a -> Doc ann` を持つ（`src/Prettyprinter/Internal.hs:267`）。
  このため、ソースを変えずに prettyprinter を読むには、この ADR が要る。
- peg-hs の `TemplatesTranslatedProbe.hs` は、0221 の段 7 とこの ADR の後に読める見込みである（推測）。

### 今の mimoid

二つの拡張は、「使うと拒む」に分類されている（`languages/haskell/src/extensions.rs:89`、`:131`）。
文法は、クラスの型変数の後に `|` を読まない（`languages/haskell/grammar/Haskell.hpeg:134`）。

既定の本体は、クラスごとに一度だけ検査する（`languages/haskell/src/infer.rs:4377`）。
検査する型は、メソッドの型に、そのクラスの制約を足したものである。
下ろした関数は、クラスの辞書、メソッドの制約の辞書、引数の順に受け取る。
この関数を呼ぶ所は二つある。
インスタンスの辞書を作る所（`languages/haskell/src/lower.rs:4583`）と、インスタンスが分かっているメソッドを直接に呼ぶ所（同 `:2546-2550`）である。

`resolve_instance` は、型変数を含まない制約だけを受け取る（`languages/haskell/src/program.rs:109`）。

### GHC の関数従属

79 本のプログラムを、GHC 9.10.3 で動かした。
45 本が動き、34 本が誤りになった。
このほかに、7 本を `multi.sh` で動かした。
そのうち 5 本は、二つ以上のモジュールからなる。

| プログラム | GHC |
| --- | --- |
| `class C a b \| a -> b` と `instance C Int Bool` の `print (op (1 :: Int))` | 動く。従属が無ければ曖昧な型の誤り |
| `instance C Int Bool` と `instance C Int Char` | GHC-46208。従属に矛盾がある |
| `OVERLAPPABLE` の `C [a] Bool` と、`OVERLAPPING` の `C [Int] Char` | GHC-46208。重なりの指定では許されない |
| 同じ形で、後のものを `C [Int] Bool` にしたもの | 動く |
| `D a b => C (Maybe a) b` と `C (Maybe Int) Bool` | 動く。`b` を `Bool` にすれば合うので、矛盾とみなさない |
| 矛盾する二つを別のモジュールに書き、両方を import する | 動く。import したものどうしは検査しない |
| 同じ二つを import し、注釈なしで `print (op (1 :: Int))` と書く | GHC-18872。import の順を入れ替えても同じ誤り |
| `instance C [a] b` | GHC-21572。`UndecidableInstances` があっても誤り |
| `instance C a b => C [a] [b]` | `UndecidableInstances` があれば動き、無ければ GHC-21572 |
| `instance b ~ Bool => C [a] b` | 同じ条件で動く |
| `instance (F a ~ b, b ~ Bool) => C [a] b`。`F` は型族 | 同じ条件で動く |
| `instance (F b ~ a, Show b) => C [a] b` | GHC-21572。`F b` から `b` は決まらない |
| `f :: (F b ~ a, Show b) => a -> Int` | GHC-25897。同じ理由で `b` が曖昧である |
| `instance D a b => E [a] b`。`D` の上位のクラスが従属を持つ | 同じ条件で動く |
| 多引数のクラスを、`newtype` から文脈つきで導く | `UndecidableInstances` が無くても動く |
| `class E a \| -> a` | 動く。二つ目のインスタンスは GHC-46208 |
| `class E a b \| a ->` | 動く |
| `f :: (C a b, Show b) => a -> String` | 動く。`b` は `a` から決まるので、曖昧でない |
| 仮定 `C a b` の下で `un (op x) x` を使う | 動く。上位のクラスの従属でも動く |
| `f :: C Int b => b -> Bool; f x = x` | GHC-25897。仮定とインスタンスから `b` を `Bool` としない |
| `f :: (C a b, C a c) => a -> b -> c; f _ x = x` | GHC-25897。仮定どうしから `b` と `c` を同じとしない |
| `let h () = op x in (h () :: Int, h () :: Bool)` | GHC-83865。`x` の型から決まる型変数は一般化しない |
| `class C a b => E a b`、`instance C a Bool => E a Bool`、`instance E a c => Z (Maybe a)` | 動く。従属の無い `E` の制約の `c` を、上位の `C` の従属とインスタンスから決める |
| `C a b => C [a] [b]` を 190 段使う | 動く。1 段の改善と降下で、深さは 1 しか増えない |
| `op 3` | GHC-39999。多引数のクラスの制約があるので、既定化しない |
| `C a b => C [a] [b]` の下の `f x = [op [x], x]` | GHC-40404。改善が終わらず、深さの上限で止まる |
| 当てはまるインスタンスと、従属だけが当てはまるインスタンスの両方がある | 当てはまるほうを使い、もう一方との違いを誤りにしない |

GHC は、一つの制約を、仮定、インスタンス、ほかの制約との従属、インスタンスとの従属の順に試す（`compiler/GHC/Tc/Solver/Dict.hs:90-99`）。
従属を後にするのは、解ける制約から、要らない型の不一致を作らないためである。
矛盾の検査は、左の引数を単一化し、右の引数が単一化できないときだけ誤りにする（`compiler/GHC/Tc/Instance/FunDeps.hs:668-673`）。

### GHC の既定の型注釈

| プログラム | GHC |
| --- | --- |
| `default p :: Show a => a -> String` と、`Show` のある `T` の `instance P T` | 動く |
| `Show` の無い `T` の `instance P T` | インスタンスの所で GHC-39999 |
| `Show` の無い `T` で、`p` を自分で定義したもの | 動く |
| `instance Show a => P [a]` | 動く。文脈の `Show a` を使う |
| `instance P [a]` | インスタンスの所で GHC-39999 |
| 既定の型の `=>` の右が、メソッドの型と違う（`a -> Int`） | クラスの所で GHC-72771 |
| 既定の型が、メソッドの型より一般（`a -> [b]`） | GHC-72771 |
| `(f ~ g, Foldable g) => g Int -> Int` | GHC-72771。等しさで同じになる型でも、書いた形が違えば誤り |
| 型変数の名前だけが違う | 動く |
| `default p :: a ~ Int => a -> Int` | 動く。`instance P Bool` は、インスタンスの所で GHC-18872 |
| `(m ~ t n, Tr t, L n) => String -> m ()` | 動く。変換子を通す既定の本体に使われる形 |
| 本体が、既定の型に無い制約を要る | クラスの所で誤り。インスタンスが無くても同じ |
| 既定の型注釈だけで、本体が無い | GHC-59794 |
| メソッドでない名前、同じ名前の二度の注釈 | GHC-54721、GHC-31744 |
| `default p, r :: …` | 構文の誤り |
| `q :: Ord b => …` に対する `default q :: (Eq b, Show a) => …` | 動く。`Eq b` は、メソッドの `Ord b` から導く |
| `Generic` を使う既定の本体と、再帰する型の空のインスタンス | 動く |

本体が使う名前がクラスのモジュールから公開されていなくても、ほかのモジュールの空のインスタンスは動く。
このため、GHC は、本体をインスタンスごとに検査し直していない。
インスタンスの所で検査するのは、既定の関数の型が、そのメソッドの型に合うかである。

## 実装すること

### 1. 関数従属の構文

クラスの宣言の、型変数の後に、`| 従属, 従属, …` を読む。
一つの従属は、`型変数の列 -> 型変数の列` である。
どちらの列も空でよい。
クラスの引数でない型変数を書けば、誤りにする。

`ClassInfo` は、従属を、引数の番号の組の列で持つ。
[ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) の分類では、`FunctionalDependencies` を「使うと拒む」から「構文を足す」へ移す。
このため、宣言が無くても受け付ける。

### 2. インスタンスの検査

インスタンスを宣言するとき、次の二つを検査する。
どちらも、クラスの従属の一つずつについて行う。

**矛盾の検査。**
見えている同じクラスのインスタンスの一つずつと比べる。
左の引数を単一化し、できなければ矛盾は無い。
できれば、その代入の下で右の引数を単一化し、できなければ誤りにする。
重なりの指定は、この検査に影響しない。
import した二つのインスタンスどうしは比べない。

**決まる範囲の検査。**
右の引数に現れる型変数が、左の引数に現れる型変数から決まることを確かめる。

- `UndecidableInstances` が無効なら、左の引数に現れる型変数だけを、決まるものとする。
- 有効なら、インスタンスの文脈の従属と `~` をたどって決まる型変数も加える。
  文脈の制約の、上位のクラスの従属と `~` もたどる。
  `~` は、一方の辺の型変数が全て決まれば、もう一方の辺の型変数を決める。
  ただし、型族の引数だけに現れる型変数は、決まるものとしない。
- `newtype` による導出で作ったインスタンスは、いつも後の規則で検査する。

0221 は、停止の条件を検査しないので、`UndecidableInstances` を「構文を足す」に分類した。
この ADR では、この検査だけが、その有効と無効を見る。
このため、`UndecidableInstances` を「意味を切り替える」へ移す。

### 3. 推論での改善

改善とは、従属によって、まだ決まっていない型変数を決めることである。

0221 の「制約の解決」の規則で、仮定からもインスタンスからも解けず、持ち越すか誤りの候補になる制約に、次の順で改善を試す。

1. 同じクラスの、使える仮定と、同じ範囲か外側の範囲で持ち越している制約。
   左の引数が同じ型なら、右の引数を単一化する。
2. 同じクラスのインスタンス。
   インスタンスの左の引数が、制約の左の引数に、片方向の照合で合えば、右の引数を単一化する。
   照合で決まらないインスタンスの型変数は、新しい型変数にする。
   残りの引数も照合で合うなら、新しく決まることが無いので、何もしない。

改善する制約、持ち越している制約、仮定には、それぞれの上位のクラスの制約も加える。
このため、従属の無いクラスの制約も、上位のクラスの従属とインスタンスから決まる。

1 では当てはまる相手の全て、2 では左の引数が合うインスタンスの全てについて単一化する。
一つで型変数が決まっても、残りを省かない。
それぞれの全てを終えてから、型変数が決まっていれば、その制約を最初の規則から解き直す。
途中で解き直すと、食い違う二つのインスタンスのうち、先に見たほうで決まってしまうからである。

改善で単一化できないときは、型の不一致の誤りにする。
誤りの位置は、制約を生んだ式である。

次の場合は、改善しない。

- 仮定どうしと、仮定とインスタンスの組。
  従属から等しさの証拠は作れないので、固定の型変数を決めない。
- 0221 が、範囲の外の型変数を決めないとする場合。

改善が 1 回進むごとに、0221 の「解決の上限」の、解いた制約の数に 1 を足す。
深さには足さない。
足すと、`C a b => C [a] [b]` の 1 段で深さが 2 進み、GHC が受け付ける深さの半分で止まるからである。
`UndecidableInstances` の下で改善が終わらないプログラムは、改善のたびにインスタンスの文脈を降りるので、深さの上限で止まる。

結果は、インスタンスの宣言の順と、制約が生まれた順によらない。

### 4. 一般化、曖昧さ、既定化

一般化しない型変数から、持ち越した制約の従属で決まる型変数も、一般化しない。
対象は、0221 の「局所の束縛」の規則で一般化する全ての束縛である。

型注釈の曖昧さの検査では、型に現れる型変数から、文脈の従属と `~` をたどって決まる型変数を、決まるものとする。
`~` のたどりかたと、型族の引数の扱いは、2 節と同じである。
クラスのメソッドの型も同じである。
インスタンスの宣言では、頭に現れる型変数から決まらない文脈の型変数があれば、宣言の所で誤りにする。
`AllowAmbiguousTypes` が有効なら、これらを検査しない。

既定化の規則は変えない。
`op 3` のように、多引数のクラスの制約に現れる型変数は、従属があっても既定化しない。

### 5. 辞書

従属は、型推論だけが使う。
辞書の形、辞書を渡す順、下ろした関数の引数は変わらない。

### 6. emet の側

`HaskellInterface` に、従属を持つクラスの表 `class_fundeps` と、上位のクラスの表 `class_supers` を加える。
`class_supers` には、上位をたどると従属を持つクラスに着くクラスだけを入れる。
使うのは `resolve_instance` だけである。
`instance (C a c, Show c) => S [a]` の `c` のように、文脈だけに現れる型変数を、3 節の 2 の規則で決めるためである。
`instance E a c => Z (Maybe a)` の `c` のように、上位のクラスの従属で決まる型変数もある。
文脈の制約は、書いた順に解かず、型変数が残るものを後に回す。

emet が Haskell のクラスを取り込むとき、このクラスに従属があることは、Emet の側に公開しない。
Emet の型推論は、従属で型変数を決めない。
制約の引数の全てを Emet の側で決められない呼び出しは、これまでと同じ誤りになる。
`HaskellInterface` を分解する emet の所は、二つの新しいフィールドを読み飛ばすように直す。

### 7. 既定の型注釈の構文と検査

クラスの宣言の中の `default 名前 :: 型` を読む。
名前は一つで、括弧に入れた演算子でもよい。
`DefaultSignatures` を、「使うと拒む」から「構文を足す」へ移す。

クラスの宣言で、次のものを誤りにする。

- 名前が、そのクラスのメソッドでない。
- 同じ名前に、注釈が二つ以上ある。
- 注釈があるのに、既定の本体が無い。
- 注釈の型から文脈を除いた形が、メソッドの型から文脈を除いた形と、量化した型変数の名前を除いて同じでない。
  クラスの型変数は、同じものどうしでなければならない。
  型の別名は、比べる前に展開する。
  文脈の `~` は使わない。
- 注釈の型が曖昧である。4 節の規則で決める。

### 8. 既定の本体を検査する時点

既定の本体は、今と同じく、クラスの宣言で一度だけ検査する。
注釈があれば、メソッドの型の代わりに、注釈の型で検査する。
仮定には、クラスの制約と、注釈の文脈を使う。
本体が、これらから導けない制約を要れば、インスタンスが無くても誤りにする。

本体は、一つの関数に下ろす。
引数の順は、クラスの辞書、注釈の文脈の辞書、値の引数である。

インスタンスの宣言では、注釈のある既定の本体を使うメソッドごとに、次のことをする。

1. 注釈の型の、クラスの引数に、インスタンスの頭の型を入れる。
2. 注釈の文脈の制約を解く。
   仮定には、インスタンスの文脈、そのインスタンス自身、メソッドの型の文脈を使う。
   文脈の `~` は単一化する。
3. 解けなければ、インスタンスの宣言の位置で誤りにする。
   文面に、メソッドの名前と、既定の型注釈が要る制約であることを書く。
4. 解いた辞書を既定の関数に渡す式を、辞書のフィールドに置く。
   フィールドは、これまでと同じく、メソッドの文脈の辞書を先に受け取る関数である。
   インスタンスが分かっているメソッドの直接の呼び出しも、同じ辞書を渡す。

メソッドを自分で定義したインスタンスは、注釈の文脈を満たさなくてよい。
注釈の無い既定の本体の下ろしは変えない。

2 で、そのインスタンス自身の辞書を使うので、`Generic` を使う再帰する型でも、再帰の段ごとに辞書を作り直さない。

### 9. `Generic` を使う既定の本体

この ADR は、`Generic` のための特別な扱いを足さない。
`(Generic a, G (Rep a)) => …` は、7 節と 8 節の規則と、0221 の段 7 の `Generic`、0183 の 10 節の関連型で働く。

### 10. binary の空のインスタンス

[ADR 0207](0207-add-haskell-data-binary.md) は、`put` と `get` に `MIMOID_REQUIRED` を付け、空のインスタンスを誤りにする。
段 3 で、binary のソースの既定の型注釈を戻し、`T` に `Generic` があれば、`instance Binary T` を GHC と同じに通す。
書き出すバイト列も、GHC と同じになる。

既定の型注釈と、それが使う `Data.Binary.Generic` は、プログラムが `GHC.Generics` を読み込むときだけ読む。

1. `Data.Binary.Class` のほかのモジュールの import をたどり終え、`GHC.Generics` が読み込まれるかを決める。
   利用者のモジュールが、ほかのモジュールを通して import するときも数える。
2. 読み込まれるなら、`Data.Binary.Class` を、CPP の名前 `MIMOID_GHC_GENERICS` を定義して前処理し、`Data.Binary.Generic` も読み込む。
   この名前が有効なとき、クラスは binary と同じ既定の型注釈と本体を持ち、`GHC.Generics` を import する。
3. 読み込まれないなら、名前を定義しない。
   クラスは、今の `MIMOID_REQUIRED` を持つ。
   文面は、`no instance for 'Generic T' (needed by the default definition of 'put')` に変え、`GHC.Generics` の import と `deriving Generic` を足せばよいことを示す。

`Generic` の名前は `GHC.Generics` からしか得られないので、読み込まれないプログラムの型は、`Generic` のインスタンスを持てない。
例外は、0221 が `GHC.Generics` の中でインスタンスを足す基本の型である。
それらの型は、binary が自分のインスタンスを持つ。
このため、読み込みを省いても、どのプログラムが通るかは GHC と変わらない。

ライブラリのモジュールを一つだけコンパイルする入り口（[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）では、その import だけで 1 を決める。

`Data.Binary` は、段 3 から、`GBinaryPut` と `GBinaryGet` をいつも公開する。
この二つのクラスは、`Generic` を使わずに宣言できる。

### 誤りの文面

位置と種類を GHC に合わせ、文面は次のとおりとする。

| 種類 | GHC の番号 | mimoid の文面 |
| --- | --- | --- |
| 矛盾するインスタンス | GHC-46208 | `functional dependency 'a -> b' of class 'C' conflicts between instances: C Int Bool, C Int Char` |
| 決まらない型変数 | GHC-21572 | `instance 'C [a] b' does not determine 'b' (functional dependency 'a -> b')`。後の規則なら通るときは `UndecidableInstances` を示す |
| 従属の中の知らない型変数 | GHC-76037 | `type variable 'c' is not a parameter of class 'E'` |
| 改善での不一致 | GHC-18872 | `type mismatch: Bool vs Int (functional dependency 'a -> b' of class 'C')` |
| 既定の型の不一致 | GHC-72771 | `default signature of 'p' does not match the type of the method` |
| 本体の無い注釈 | GHC-59794 | `default signature of 'p' has no default definition` |
| メソッドでない名前 | GHC-54721 | `'q' is not a method of class 'P'` |
| 二度の注釈 | GHC-31744 | `duplicate default signature for 'p'` |
| インスタンスで解けない制約 | GHC-39999 | `no instance for 'Show T' (needed by the default definition of 'p')` |

### 段

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 1 節から 6 節。A3、A6 | 0221 の段 2c |
| 2 | 7 節から 9 節。A3、A6 | 0221 の段 2c |
| 3 | 10 節。A7、A8 | 段 2、0221 の段 7、0207 の段 3 |

段 1 と段 2 は、どちらを先にしてもよい。
`~` と型族を使う試験は、0221 の段 6 の後に、`newtype` の導出を使う試験は段 5 の後に、`Generic` を使う試験は段 7 の後に有効にする。
A1 と A2 は、段ごとに、そのときに有効な試験で確かめ、0221 の段 7 の後に全部で確かめる。
A4 は、0221 の段 7 の後に確かめる。
A5 は、prettyprinter と indexed-profunctors を段 1 と段 2 の後に、`a ~ b` を使う StateVar を 0221 の段 6 の後に、`Generic` を使う data-default を段 7 の後に確かめる。

### 仕様書

[仕様](../specifications.md)の拡張の表から二つを「使うとエラー」の行から除き、2 節、3 節、7 節、8 節の規則を書く。

### ほかの ADR との関係

採択するときに、0221、0207、0189 のステータスに、次の置き換えを記録する。

| ADR | 置き換える所 |
| --- | --- |
| 0221 | 「多引数のクラスと、引数の無いクラス」の、関数従属を足さないとする文。「実装しないこと」の二つの名前。`UndecidableInstances` の分類。受けいれ条件 A1 の例外の `MultiParamTypeClasses fundep` と `generic default` |
| 0207 | 3 節の、空のインスタンスをいつも誤りにする決定。`binary.patch` に入れる変更の、既定の方法を除く項と `MIMOID_REQUIRED` を付ける項。「ほかの ADR との関係」の、`Generic` で作った形の条件。「実装しないこと」の `DefaultSignatures`。I6 と、`deriving Generic` と `instance Binary T` を誤りとする境界の入力 |
| 0189 | 「拡張の四つの分類」の「使うと拒む」の例の `FunctionalDependencies` |

0207 の「`Data.Binary` を import するだけで、`Generic` のコードを読み込むこと」をしない決定は、10 節の読みかたで守る。

0201 の「実装しないこと」は、mtl のクラスを、従属が入った後の別の ADR に任せている。
この ADR も、mtl のクラスは足さない。
`MonadState` などのクラスは、mimoid [ADR 0211](0211-add-mtl-classes-and-control-deepseq.md)（未起案）で足す。

## 実装しないこと

- mtl のクラス。mimoid [ADR 0211](0211-add-mtl-classes-and-control-deepseq.md)（未起案）で決める。
- `Control.DeepSeq`。別の ADR で決める。
  どちらもこの ADR の後に足せる。
  取り込む版、名前、性能の条件を決めることが多いので、この ADR に含めない。
- `Generic1` と、それを使う既定の型注釈。
  使う 4 パッケージは、ほかにも読めない機能を持つ。
- `DeriveAnyClass`。
  157 パッケージで `deriving anyclass` を使うのは、lsp-types だけであった。
  空のインスタンスを書けば、同じ結果になる。
- `DerivingVia` と `QuantifiedConstraints`。
- 従属を使って、仮定から型の等しさを導くこと。GHC もしない。
- 単射の型族（`TypeFamilyDependencies`）。
- 定義の無いメソッドの警告と、`MINIMAL` の検査。

## 型とデータ構造

```rust
// languages/haskell/src/types.rs
/// `lhs -> rhs`, as indices of the class parameters.
pub struct FunDep {
    pub lhs: Vec<u32>,
    pub rhs: Vec<u32>,
}

pub struct ClassInfo {
    // The fields of ADR 0221, with `defaults` changed.
    pub fundeps: Vec<FunDep>,
    pub defaults: Vec<ClassDefault>,
}

pub struct ClassDefault {
    pub method: String,
    pub arity: usize,
    /// The type of `default m :: …`. The class parameters are `Gen(0)`, `Gen(1)`, ….
    /// Its `preds` do not include the class itself.
    pub signature: Option<Scheme>,
}

// languages/haskell/src/program.rs
pub struct HaskellInterface {
    // The fields of ADR 0221.
    /// Only for `resolve_instance`: the classes that have functional dependencies.
    pub class_fundeps: BTreeMap<String, Vec<FunDep>>,
    /// Only for `resolve_instance`: the superclasses of the classes that reach a class in
    /// `class_fundeps` through superclasses. The class parameters are `Gen(0)`, `Gen(1)`, ….
    pub class_supers: BTreeMap<String, Vec<Pred>>,
}
```

`InstInfo` は、注釈のある既定の本体を使うメソッドごとに、解いた辞書の列を持つ。

## 不変条件

- I1: 調査のプログラムで、受けいれ条件 A1 の例外を除き、mimoid の結果が GHC 9.10.3 と一致する。
- I2: インスタンスの宣言の順と、import の順を変えても、結果は変わらない。
- I3: 改善で決まる型を注釈に書いても、結果は変わらない。
- I4: 二つの拡張を使わないプログラムの mCore は、この ADR の前後で同じである。
- I5: 改善が終わらないプログラムも、0221 の上限で止まる。
- I6: 既定の本体の誤りは、インスタンスの有無によらず、クラスの宣言で報告する。
- I7: `resolve_instance` が返す辞書は、型推論が同じ制約に選ぶ辞書と同じである。
- I8: 空のインスタンスと、既定の本体をそのまま書き写したインスタンスは、同じ結果になる。
- I9: `GHC.Generics` を読み込まないプログラムは、`Data.Binary` を import しても、`Data.Binary.Generic` を読み込まない。

境界の入力は、次のとおりである。
`C` は `class C a b | a -> b`、`P` は `default p :: Show a => a -> String` を持つクラスである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `class E a \| -> a` と、インスタンス一つ、二つ | 動く、矛盾の誤り | I1 |
| `class E a b \| a ->` | 動く | I1 |
| `s -> a, t -> b, s b -> t, t a -> s` の四つの従属 | 従属ごとに検査し、改善する | I1、I2 |
| 三段の `C a b => C [a] [b]` | 一段ずつ決まり、`[[[Bool]]]` になる | I1、I3 |
| 当てはまるインスタンスと、従属だけが当てはまるインスタンス | 当てはまるほうを選び、不一致を出さない | I1、I2 |
| 別のモジュールの、矛盾する二つのインスタンス | import だけなら動く。注釈なしの `op (1 :: Int)` は、どの順でも不一致の誤り | I1、I2 |
| `C a b => C [a] [b]` の下の `f x = [op [x], x]` | 上限の誤り | I5 |
| 190 段の `C a b => C [a] [b]` | 動く | I1、I5 |
| `(F b ~ a, Show b) => C [a] b` と `(F a ~ b, b ~ Bool) => C [a] b` | 決まらない型変数の誤り、動く | I1 |
| メソッドの文脈が `Ord b`、注釈の文脈が `(Eq b, Show a)` | 動く。辞書を渡す順は、それぞれの文脈の順 | I1、I8 |
| 仮定 `C Int b` | `b` を `Bool` と決めない | I1 |
| `instance (C a c, Show c) => S [a]` の `S [Int]` を `resolve_instance` で解く | `c` を `Bool` とした辞書 | I7 |
| 従属の無い `E` を文脈に持つ `instance E a c => Z (Maybe a)` の `Z (Maybe Int)` を `resolve_instance` で解く | `c` を `Bool` とした辞書 | I7 |
| `Show` の無い型の空のインスタンス | インスタンスの所で誤り | I1 |
| `Show` の無い型で、`p` を定義したインスタンス | 動く | I1 |
| 注釈の本体の誤りがあり、インスタンスが無い | クラスの所で誤り | I6 |
| `GHC.Generics` を import しない `data T = A` と `instance Binary T` | `Generic T` が無い誤り。`Data.Binary.Generic` は読み込まない | I1、I9 |
| 別のモジュールだけが `GHC.Generics` を import し、`T` に `Generic` を導く `instance Binary T` | 動く | I1、I9 |
| ほかのモジュールの、公開されていない名前を使う既定の本体 | 動く | I8 |
| 長さ 100,000 のリスト型の、`Generic` を使う空のインスタンス | GHC と同じ値 | I1、I8 |

## 受けいれ条件

- A1: `programs.txt` の 79 本と `multi.sh` の 7 本で、下の例外を除き、出力が GHC と一致し、GHC が拒むものは同じ種類の誤りになる。
- A2: A1 のうち動くものが、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A3: 0221 の A4 のモジュールのコンパイルの `user` 時間の中央値の和が、段 1 と段 2 の前の 1.05 倍以下である。
  実装のときに一度だけ確かめる。
- A4: 要素が 10,000 個と 100,000 個の再帰する型を、`Generic` を使う既定の本体で処理する。
  確保する量の比が、9 以上 11 以下である。
- A5: ソースを変えない prettyprinter 1.7.2 の `Prettyprinter.Internal` の `Pretty` のクラスと、StateVar、data-default、indexed-profunctors のソースについて、残る誤りに、二つの拡張によるものが無い。
- A6: 既存の試験が通る。
- A7: `Data.Binary` を import し、`GHC.Generics` を読み込まないプログラムの `--emit mcor` の命令数が、段 3 の前の 1.01 倍以下である。
  mCore は、段 3 の前と同じである。
- A8: `Data.Binary` と `GHC.Generics` を import するプログラムの `--emit mcor` の命令数が、二つを読み込む段 3 の前の 1.10 倍以下である。
  A7 と A8 は、実装のときに一度だけ確かめる。

A1 の例外は、次の 3 本である。

| プログラム | 理由 |
| --- | --- |
| `fd without extension`、`ds without extension` | 拡張の宣言が無くても受け付ける |
| `ds anyclass` | `DeriveAnyClass` を足さない |

## テスト設計

`programs.txt` のプログラムと GHC の結果を、`languages/haskell/tests/fixtures/adr0210/` に置く。
元は、この ADR を起案した作業ツリーの `.wip/mimoid-0210/` にある。
`programs.txt`、`multi.sh`、GHC で動かす `ghc.py`、結果の `ghc-results.txt`、数えるのに使った `count.py`、`count-uses.py`、`count-blockers.py` である。
「binary の既定の型注釈を、いつも読む案」の計測の写しは、`import-cost/` にある。

`languages/haskell/tests/adr0210.rs` に、次の試験を置く。

| 試験 | 見るもの |
| --- | --- |
| `adr0210_i1_programs_match_ghc` | A1 の比較 |
| `adr0210_i2_instance_order_does_not_matter` | 従属を持つプログラムのインスタンスの、全ての並びと、`multi.sh` の import の二つの並び |
| `adr0210_i3_annotations_do_not_change_results` | 改善で決まる型の注釈を足して比べる |
| `adr0210_i4_other_programs_are_unchanged` | 代表のプログラムの mCore を、前に採ったものと比べる |
| `adr0210_i5_improvement_terminates` | `fd improvement does not end` が、10 秒以内に、深さの上限の誤りになること。`fd nested 190 deep` が動くこと |
| `adr0210_i6_default_bodies_are_checked_at_the_class` | インスタンスの有無を変え、同じ位置の誤りになること |
| `adr0210_i7_resolve_matches_inference` | 文脈だけに現れる型変数を持つインスタンス。上位のクラスの従属で決まるものを含む |
| `adr0210_i8_empty_instance_equals_written_body` | 空のインスタンスと、本体を書き写したもの |
| `adr0210_errors_name_the_place` | 「誤りの文面」の表の種類ごとに、行と列 |
| `adr0210_binary_empty_instance_matches_ghc` | 段 3。`instance Binary T` のバイト列を、GHC で採ったものと比べる |
| `adr0210_i9_generic_binary_is_loaded_on_demand` | 段 3。`GHC.Generics` の有無を変え、読み込んだモジュールの一覧と、空のインスタンスの結果を見る |

## トレードオフ

### 型族に書き換えてもらう案

`class C a where type B a` は、多くの場合、従属と同じことを表せる。
0183 の関連型が使えるので、フロントエンドには何も足さなくて済む。
しかし、mtl、lens、indexed-traversable の公開のクラスは、従属で書かれている。
使う側の制約 `MonadState s m` の形も変わるので、パッケージを変えずに動かせない。

### 従属を、読むだけにする案

構文だけを読み、改善をしなければ、変更は小さい。
しかし、`op (1 :: Int)` の結果の型が決まらず、mtl の `get` のように、結果の型だけに現れる引数を持つメソッドが、注釈なしでは使えない。

### 決まる範囲の検査をしない案

0221 が停止の条件を検査しないのと、揃えられる。
しかし、`instance C [a] b` を許すと、同じ `C [Int] t` が、使う所ごとに違う `t` で解ける。
従属の意味が壊れるので、GHC と同じく検査する。

### 矛盾の検査を厳しくする案

GHC の検査は、右の引数が等しいことではなく、単一化できることだけを見る。
GHC のソースも、この検査が論文の条件より緩いことを書いている（`compiler/GHC/Tc/Instance/FunDeps.hs:671`）。
厳しくすると、GHC で動く `D a b => C (Maybe a) b` と `C (Maybe Int) Bool` の組を拒むことになる。
緩いままでも、3 節の順では、当てはまるインスタンスが先に選ばれるので、宣言の順は結果に影響しない。

### 既定の本体を、インスタンスごとに検査し、下ろす案

本体をインスタンスの型で下ろせば、辞書を渡す費用が無くなる。
しかし、クラスの誤りが、使う側のインスタンスの数だけ出る。
公開されていない名前を使う本体を、ほかのモジュールで検査する仕組みも要る。
速さが要るときは、辞書を固定した関数を作る最適化で足せる。

### `Generic` を、この ADR に含めるか、別の ADR に分ける案

既定の型注釈を使う 22 パッケージのうち、11 は `Generic` を使わない。
このため、`DefaultSignatures` だけでも役に立つ。
`Generic` は、0221 の段 7 が既に決めているので、新しい ADR は要らない。

### binary の既定の型注釈を、いつも読む案

binary のソースのとおり、`Data.Binary` がいつも `GHC.Generics` と `Data.Binary.Generic` を読み込む形である。
モジュールの読みかたを変えなくて済む。

費用を、今の mimoid が読める写しで見積もった。
0207 の調査の写しの binary に、`GHC.Generics` と `Data.Binary.Generic` の写しを足し、`--emit mcor` で測った。
写しは、0221 の型とクラスを持つが、型族、種の注釈、型の名前の情報を除いてある。
このため、実際の費用は、この見積もりより大きい見込みである（推測）。
`GHCRTS=--copying-gc` で動かし、使ったのは main `7f84605` に 0233 の試作を足したリリースビルドである。

| 読み込むもの | 命令数 | メモリーの最大 | mCore |
| --- | ---: | ---: | ---: |
| binary だけ | 239 億 | 331 MB | 327 KB |
| `GHC.Generics` を足す | 264 億（+10%） | 452 MB | 359 KB |
| さらに `Data.Binary.Generic` を足す | 270 億（+13%） | 379 MB | 372 KB |

メモリーの最大は、読み込むものと同じ順に並ばないので、GC の時点で揺れている。
増える量は、100 MB 前後までの見込みとする（推測）。

10 節の読みかたなら、`GHC.Generics` を使わないプログラムは、この 13% を払わない。
`GHC.Generics` を使うプログラムは、`GHC.Generics` の費用を既に払っているので、増えるのは `Data.Binary.Generic` の約 2% である。
`Data.Binary` を使っても `Generic` を使わないプログラムのほうが、費用だけを負うことになるので、この案は採らない。
代わりに、読み込みの順が一つ増え、`Data.Binary.Class` は二つの形を持つ。

空のインスタンスを見つけてから読み込む案もある。
`GHC.Generics` を使っても空のインスタンスが無いプログラムで、残りの約 2% も省ける。
しかし、構文木を調べる必要があり、省ける費用が小さいので採らない。

### この案の費用

改善は、解けない制約が残るたびに、同じクラスのインスタンスと持ち越した制約を調べる。
従属の無いクラスでは調べないので、二つの拡張を使わないプログラムの費用は増えない見込みである（推測）。
A3 で確かめる。

`HaskellInterface` に、emet が使わないフィールドが二つ増える。
これらが無いと、`resolve_instance` は、従属で決まる文脈を持つインスタンスを解けない。

## 参考文献

- [GHC 9.10.3 User's Guide: Functional dependencies](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/functional_dependencies.html)
- [GHC 9.10.3 User's Guide: Default method signatures](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/default_signatures.html)
- [GHC 9.10.3 User's Guide: Instance declarations and resolution](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/instances.html)
- GHC のタグ `ghc-9.10.3-release` の `compiler/GHC/Tc/Solver/Dict.hs`、`compiler/GHC/Tc/Instance/FunDeps.hs`、`compiler/GHC/Tc/TyCl.hs`
