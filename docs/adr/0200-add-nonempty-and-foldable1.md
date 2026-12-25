# ADR 0200: Haskell の `NonEmpty`、`Data.List.NonEmpty`、`Data.Foldable1`、`sconcat` を足す

Status: superseded-pending [{"part":"`Data.Semigroup` が `NonEmpty (..)` を公開する決定、`NonEmpty` を入れる `data_types` に `Data.Semigroup` を含めた部分、二つのモジュールの両方から import して曖昧にならないという境界の表の行","by":["docs/adr/0306-keep-nonempty-out-of-haskell-data-semigroup.md"],"kind":"replace"}]

## 文脈

空でないリストの型 `NonEmpty` は、base の基本の型である。
`groupBy` の結果のように、空にならないことを型で示すときに使う。
`Semigroup` のメソッド `sconcat` も、この型を受け取る。

mimoid には、この型が無い。
`Data.List.NonEmpty` を import すると、`unknown module` の誤りになる。
golem の全体が固定する外部の 157 パッケージのうち、35 個がこのモジュールを使う。
golem-layout では、6 個のモジュールが 10 個の名前を使う。

この ADR は、GHC 9.10.3 の `Data.List.NonEmpty`、`Data.Foldable1`、`Data.Bifoldable1` を足す。
構築子 `:|` の宣言の構文は、[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の 6 節が足す。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（base 4.20.2.0）である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 結果の比較

`NonEmpty` と `Foldable1` を使う小さなプログラムを 12 本作り、GHC と比べた。
全て、mimoid では `unknown module` の誤りになった。

GHC の結果のうち、作るときに間違えやすいものは、次のとおりである。

| 式 | GHC |
| --- | --- |
| `print (Just (1 :\| [2]))` | `Just (1 :\| [2])` |
| `N.group [1, 1, 2]` | `[1 :\| [1],2 :\| []]` |
| `(1 :\| [2]) N.!! 5` | `Prelude.!!: index too large` の例外 |
| `N.fromList []` | `NonEmpty.fromList: empty list` の例外 |
| `sconcat ([1] :\| [[2], [3]])` | `[1,2,3]` |
| `stimes 2 (1 :\| [2])` | `1 :\| [2,1,2]` |
| `N.inits [1, 2]`、`N.tails [1, 2]` | `[] :\| [[1],[1,2]]`、`[1,2] :\| [[2],[]]` |
| `Data.Foldable1.foldr1 (-) (5 :\| [2, 1])` | `4` |

### GHC のソース

`Data/List/NonEmpty.hs` は 604 行、`Data/Foldable1.hs` は 603 行である。
どちらも、コメントを含む行数である。

`NonEmpty.hs` は、`CPP`、`MagicHash`、融合の規則を使わない。
import は、`Prelude`、`Data.Foldable`、`Data.List`、`Data.Ord`、`Data.Function`、`Control.Applicative` と、`NonEmpty` の型、`HasCallStack` だけである。

`Foldable1.hs` は、包む型のインスタンスを `coerce` で書く。
`GHC.Generics` の表現の型と、`Data.Complex` のインスタンスも持つ。

ライセンスは BSD-3 である。

### ほかの ADR が残した名前

| 名前 | 残した ADR |
| --- | --- |
| `sconcat`、`Data.Foldable1` | [ADR 0197](0197-complete-the-general-haskell-modules.md) |
| `Data.Text` と `Data.ByteString` の `initsNE`、`tailsNE` など | [ADR 0198](0198-complete-haskell-text-and-bytestring.md) |
| `Set.intersections`、`Data.Graph` の `NECyclicSCC`、`Tree` の `Foldable1` | [ADR 0199](0199-complete-haskell-containers.md) |

## 実装すること

### 1. 型と `Semigroup`

`infixr 5 :|` と `data NonEmpty a = a :| [a]` を、`Prelude` のソースに置く。
`Semigroup` のクラスが `Prelude` にあり、そのメソッドが型を使うためである。
0197 の 2 節の公開の一覧に入れないので、利用者が `import` しなければ見えない。

`Prelude` の `HaskellInterface` にも、同じ公開の一覧を当てる。
`NonEmpty` は、`Data.List.NonEmpty` と `Data.Semigroup` の `data_types` だけに入れる。
このため、emet から `hs::Prelude::NonEmpty` は書けない。
emet では `:|` を書けないので、値は `head` や `toList` などの関数で取り出す（`tett23/emet ADR 0163`、提案中）。

`Data.List.NonEmpty` と `Data.Semigroup` が、`NonEmpty (..)` を公開する。
どちらから import しても、同じ型である。

`Semigroup` に、次のメソッドを足す。

```haskell
sconcat :: NonEmpty a -> a
```

既定の定義は、GHC と同じ、右から結合する形にする。
`<>` か `sconcat` のどちらかを定義すればよい。

### 2. インスタンス

`NonEmpty` に、`Eq`、`Ord`、`Show`、`Read`、`Functor`、`Foldable`、`Traversable`、`Applicative`、`Monad`、`Semigroup`、`MonadFix`、`MonadZip`、`Eq1`、`Ord1`、`Show1`、`Read1` のインスタンスを置く。
`Foldable` の `length`、`foldr`、`toList` などは、GHC と同じく、必要な分だけを求める。

`IsList` は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 13 節、`Generic` は [ADR 0221](0221-support-the-rest-of-ghc2021.md) の `DeriveGeneric` の後に足す。
`NFData` は `Control.DeepSeq` を足す ADR に任せる。

### 3. `Data.List.NonEmpty`

base 4.20.2.0 の公開の名前を全て足す。
本体は、`NonEmpty.hs` をほぼそのまま写す。
変えるのは、次の所だけである。

- import を、mimoid のモジュールの名前に直す。
- `HasCallStack` の制約は、mimoid が持つ範囲に合わせる。

`Data.Functor.unzip` と `Data.List.NonEmpty.unzip` は、GHC と同じく、別の関数のままにする。

### 4. `Data.Foldable1` と `Data.Bifoldable1`

base 4.20.2.0 の公開の名前を全て足す。
`Foldable1` のクラスは、12 個のメソッドと、`foldMap1` か `foldrMap1` のどちらかを定義すればよいという決まりを、GHC と同じに持つ。

インスタンスは、次の型に置く。

- `NonEmpty`、`Down`、`Solo`、`(,) a`、`Identity`
- `Data.Monoid` の `Sum`、`Product`、`Dual`、`Alt f`、`Ap f`
- `Data.Semigroup` の `Min`、`Max`、`First`、`Last`
- `Data.Functor.Product`、`Data.Functor.Sum`、`Data.Functor.Compose`

`Data.Monoid` の `First` と `Last` は、中身が `Maybe` で、空になりうるので、置かない。

`coerce` で書かれたメソッドは、包みを付け外しする式に直す。
結果は同じで、[ADR 0186](0186-erase-haskell-newtype-constructors.md) の後は、包みの費用も無くなる。

`GHC.Generics` の表現の型のインスタンスは、0221 の `DeriveGeneric` が足す。
`Complex` のインスタンスは、`Data.Complex` を足すときに置く。

### 5. ほかの ADR が残した名前

次の名前は、この ADR と、その名前を持つモジュールの ADR のうち、後に実装するほうが足す。

- `Data.Text`、`Data.Text.Lazy`、`Data.ByteString` の、`NonEmpty` を使う名前
- `Data.Set` の `intersections`
- `Data.Graph` の 0.7 の実装と、`NECyclicSCC`
- `Data.Tree` の `Foldable1` のインスタンス

### 仕様書

[仕様](../specifications.md)の標準のライブラリのモジュールの一覧に、三つのモジュールを足す。
`NOTICE` は、0197 の 9 節に従って書く。

### ほかの ADR との関係

先に要るものは、次の二つである。

- 0223 の 6 節。
  `:|` の宣言、パターン、`Show` に使う。
- 0197 の段 3。
  `Foldable` のメソッド、`liftA2`、`Data.Functor.*` のモジュールに使う。
  `Read` と `Read1` のインスタンスは、段 4 と一緒に足す。

[ADR 0180](0180-identify-haskell-classes-by-qualified-name.md) は、`Foldable1` を定義したモジュールで区別する。
同じ名前の利用者のクラスと、ぶつからなくなる。

採択済みの [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) から [ADR 0177](0177-remove-extra-dup-from-call-cse.md)、[ADR 0181](0181-match-ghc-floating-point-functions.md)、[ADR 0184](0184-call-c-functions-from-haskell.md)、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)、[ADR 0187](0187-call-local-haskell-functions-directly.md) から [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) と、草案の [ADR 0222](0222-allocate-large-blocks-from-spans.md) とは、重なる決定が無い。

## 実装しないこと

- `Data.List.NonEmpty` に無い関数。
- `NonEmpty` を、普通のリストと同じ表現にすること。
- emet の側に、`NonEmpty` を分解する方法を足すこと。

## 型とデータ構造

```haskell
infixr 5 :|
data NonEmpty a = a :| [a]

class Semigroup a where
  (<>) :: a -> a -> a
  sconcat :: NonEmpty a -> a
  stimes :: Integral b => b -> a -> a
  {-# MINIMAL (<>) | sconcat #-}
```

`HaskellInterface` の形は変えない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 三つのモジュールの公開の関数の結果と、引数をどこまで求めるかは、GHC と一致する。
- I2: `NonEmpty` の型は一つで、どのモジュールから import しても同じである。
- I3: `import` しないプログラムと、emet の `hs::Prelude` からは、`NonEmpty`、`:|`、`sconcat` が見えない。
- I4: `sconcat` を定義しないインスタンスでは、`sconcat (a :| as)` は、`<>` で右から結合した値に等しい。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「結果の比較」の表の式 | 表のとおり | I1 |
| `N.head (1 :\| undefined)`、`N.take 2 (N.iterate (+ 1) 0)` | `1`、`[0,1]` | I1 |
| `N.group` に無限のリストを渡し、先頭だけを使う | 終わる | I1 |
| `N.fromList []`、`N.toList (N.fromList [1])` | 例外、`[1]` | I1 |
| `Data.Semigroup` と `Data.List.NonEmpty` の両方から `NonEmpty (..)` を import する | 曖昧でない | I2 |
| 利用者が `data NonEmpty = …` と `:\|` を定義する | 利用者の定義を使う | I3 |
| `Prelude` と `Data.List.NonEmpty` の `HaskellInterface` の `data_types` | `NonEmpty` は後者だけにある | I3 |
| `sconcat` だけを定義したインスタンスの `<>` | GHC と同じ | I4 |
| `Foldable1` に `foldMap1` だけ、`foldrMap1` だけを定義した利用者の型 | GHC と同じ | I1 |

## 受けいれ条件

- A1: 12 本のプログラムの出力が、GHC と一致する。
  `Read` を使う `nonempty of read` は、0197 の段 4 の後で確かめる。
  残りの 11 本は、段 3 の後で確かめる。
- A2: 三つのモジュールの公開の名前の全てについて、GHC の型を注釈にした参照が、型検査を通る。
- A3: A1 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: `main = print 1` の mcor が、変更の前から 1% を超えて増えない。
- A5: 既存の試験が通る。

A4 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

12 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0200/programs.txt` にある（名前が `nonempty` か `foldable1` で始まるもの）。
`languages/haskell/tests/fixtures/nonempty/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0200.rs` に、次の試験を置く。

- `adr0200_i1_matches_ghc`: 関数ごとに、一つの要素、二つ以上の要素、無限のリストを渡す。
- `adr0200_i2_one_type`
- `adr0200_i3_hidden_without_import`
- `adr0200_i4_sconcat_default`

## トレードオフ

### 写すか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| base のソースを写す（この案） | 版を上げるときに、差分を見る。直す行が少ない | GHC と同じ計算の順 | BSD-3 の表示 |
| 自分で書く | 91 個の名前の遅延の違いを、自分で見つける | 同じ見込み（推測） | 無し |

`NonEmpty.hs` は、GHC だけの機能にほとんど頼らない。
写すほうが、安く、確かである。

### 型を `Prelude` に置くこと

`Data.List.NonEmpty` に置けば、`Prelude` は増えない。
しかし、`Semigroup` のメソッドが型を使うので、`Prelude` より前に読む必要がある。
型だけのモジュールを一つ足す案もあるが、`Prelude` の公開の一覧で隠せば足りる。

### 一般のコードに役立つか

golem-layout が使うのは 10 個の名前だけである。
一方、`Data.List.NonEmpty` は 35 個、`Data.Foldable1` は 6 個のパッケージが使う。
ほかの ADR が全部入ったとき、この ADR で通る golem-layout のモジュールは、6 個増える。
`Data.Bifoldable1` は、使うパッケージが少ないが、小さいので一緒に足す。

## 参考文献

- [Data.List.NonEmpty（base 4.20.2.0）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-List-NonEmpty.html)
- [Data.Foldable1（base 4.20.2.0）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Foldable1.html)
