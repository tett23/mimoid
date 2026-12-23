# ADR 0217: Haskell の `Data.Complex` を、base のソースから作る

Status: accepted-pending {"depends":["docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md","docs/adr/0181-match-ghc-floating-point-functions.md","docs/adr/0197-complete-the-general-haskell-modules.md","docs/adr/0223-read-the-rest-of-haskell-2010-patterns.md"]}

## 文脈

`Data.Complex` は、複素数の型 `Complex a` を定める、Haskell 2010 の標準のモジュールである。
mimoid には無い。
[ADR 0197](0197-complete-the-general-haskell-modules.md) は、golem-layout に要らないので分けるとした。
[ADR 0214](0214-add-the-remaining-base-instances-and-ghc-clock.md) も、`RealFloat` のメソッドが先に要るので、別の ADR に任せた。

[ADR 0200](0200-add-nonempty-and-foldable1.md)、[ADR 0206](0206-add-haskell-data-vector.md)、[ADR 0207](0207-add-haskell-data-binary.md)、[ADR 0211](0211-add-mtl-classes-and-control-deepseq.md) は、この型が入った後に足すインスタンスを残している。

## 調査した事項

調べた版は、mimoid main `e123a64` のリリースビルドと、GHC 9.10.3（base 4.20.2.0）である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージの、試験、ベンチマーク、例を除いたソースを数えた。
`Data.Complex` を import するのは 15 個である。

| 使いかた | パッケージ |
| --- | --- |
| 自分のクラスのインスタンスを `Complex` に与える | 13 個。hashable、lens、primitive、serialise、vector など |
| 関数を使う | 2 個。colour（`magnitude`、`mkPolar`、`phase`）と、一つ目の行にも入る lens |
| 型だけを import する | 1 個。base-orphans。`Complex` のインスタンスは、base 4.15 か 4.16 より古いときだけ有効になる |

多くは、計算ではなく、型の名前だけのために import する。
モジュールが無いと、複素数を使わないプログラムも、これらのパッケージごと通らない。

golem と peg-hs のソースは使わない。

### ソース

base の `Data/Complex.hs` は、注釈と空行を除いて 176 行である。
C の関数も、GHC の配列の表現も使わない。

main で写しをコンパイルすると、構文の誤りになる。
`data Complex a = !a :+ !a` の、中置の構築子の宣言を読めないためである。
[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の 6 節が直す。
`magnitude` と `/` が使う `scaleFloat` と `exponent`、`phase` が使う `atan2` も、main に無い。
[ADR 0181](0181-match-ghc-floating-point-functions.md) が足す。
このため、mimoid で動かした試作は無い。

### GHC の結果

| 式（`Complex Double`） | GHC の結果 |
| --- | --- |
| `(3 :+ 4) * (3 :+ 4)` | `(-7.0) :+ 24.0` |
| `(3 :+ 4) / (1 :+ 1)` | `3.5 :+ 0.5` |
| `magnitude (3e200 :+ 4e200)` | `4.9999999999999995e200`。途中であふれない |
| `phase ((-1) :+ 0)`、`phase ((-1) :+ (-0.0))` | `3.141592653589793`、`-3.141592653589793` |
| `phase (0 :+ (-0.0))` | `0.0` |
| `sqrt ((-4) :+ 0)`、`sqrt ((-4) :+ (-0.0))` | どちらも `0.0 :+ 2.0` |
| `0 ** 0`、`0 ** 2`、`0 ** (-1)` | `1.0 :+ 0.0`、`0.0 :+ 0.0`、`Infinity :+ 0.0` |

ほかの型では、次のとおりである。

| 式 | GHC の結果 |
| --- | --- |
| `show (2 :+ (-3) :: Complex Int)` | `2 :+ (-3)` |
| `show (Just (1 :+ 2 :: Complex Int))` | `Just (1 :+ 2)` |
| `read "1.5 :+ 2.0" :: Complex Double` | `1.5 :+ 2.0` |
| `sum (1 :+ 2)` | `3` |
| `(1 :+ 2) >>= \x -> (x * 10) :+ (x * 100)` | `10 :+ 200` |
| ``(1 :+ undefined) `seq` 'x'`` | `undefined` の例外。二つのフィールドは正格である |
| `sizeOf`、`alignment`（`Complex Double`） | 16、8 |

三角関数や対数を通る関数の結果は、次のとおりである。
`polar` は `magnitude` と `phase` の組である。

| 式（`Complex Double`） | GHC の結果 |
| --- | --- |
| `polar (3 :+ 4)` | `(5.0,0.9272952180016122)` |
| `mkPolar 2 (pi / 2)` | `1.2246467991473532e-16 :+ 2.0` |
| `cis pi` | `(-1.0) :+ 1.2246467991473532e-16` |
| `log1p ((-0.1) :+ 0.2)` | `(-8.125946474888746e-2) :+ 1.3521273809209546` |
| `log (1 + ((-0.1) :+ 0.2))` | `(-8.125946474888743e-2) :+ 0.21866894587394198` |

下の二つは、数学では同じ値である。
虚部が違うのは、base の `log1p` が `atan2 (1 + a) b` と、引数を逆に書いているためである。
`log1p` のこの枝は、実部と虚部の絶対値がどちらも 0.5 より小さいときに使う。

## 実装すること

### 1. モジュール

base 4.20.2.0 の `Data/Complex.hs` を写し、`languages/haskell/lib/Data/Complex.hs` に置く。
公開の名前は、GHC と同じ次のものである。

- 型 `Complex((:+))`
- `realPart`、`imagPart`、`mkPolar`、`cis`、`polar`、`magnitude`、`phase`、`conjugate`

式は変えない。
計算の順が変わると、最後の桁が変わるためである。
`log1p` の本体も、虚部の誤りを含めて、GHC の式のまま写す。

変えてよいのは、次の所だけである。

- import を、mimoid のモジュールの名前に直す。
- `Generic1` と `Data` の導出を除く。
- 先に要る ADR が無い間、そのインスタンスを除く。

`NOTICE` は、0197 の 9 節に従って書く。

### 2. インスタンス

| クラス | 前に要るもの |
| --- | --- |
| `Eq`、`Show`、`Functor`、`Foldable`、`Traversable`、`Applicative`、`Monad` | 型の宣言を読むための 0223 だけ |
| `Num`、`Fractional`、`Floating` | 0181 |
| `MonadFix`、`MonadZip`、`Eq1`、`Show1` | 0197 の段 3 |
| `Read`、`Read1` | 0197 の段 4 |
| `Storable` | [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) |
| `Foldable1` | 0200 |
| `Generic` | [ADR 0221](0221-support-the-rest-of-ghc2021.md) の「`DeriveGeneric`」 |

`Eq1`、`Show1`、`Read1` のインスタンスは、GHC と同じく `Data.Functor.Classes` に置く。
`Data.Functor.Classes` は、`Data.Complex` を import する。
`Foldable1` のインスタンスも、GHC と同じく `Data.Foldable1` に置く。

ほかの ADR が残したものは、その ADR と、この ADR のうち、後に実装するほうが足す。

| インスタンス | ADR |
| --- | --- |
| vector の `Unbox` | 0206 |
| `Binary` | 0207 |
| `NFData` | 0211 |

### 段

段は分けない。
0173、0181、0223、0197 の段 3 の後に実装する。
それより後に入るクラスのインスタンスは、そのクラスを足す PR で足す。
`deriving Read` は 0197 の段 4 が足すので、`Read` と `Read1` は、ふつうこの後の PR になる。
`read` の試験も、その PR で足す。

### 仕様書

[仕様](../specifications.md)の標準のライブラリの一覧に、`Data.Complex` を足す。
0214 の一覧の `Complex` の行のうち、インスタンスを足したものを、`excluded` から `have` に変える。

## 実装しないこと

- `Data` と `Generic1` のインスタンス。
- `Complex` の計算を、専用の命令や C の関数に下ろすこと。
- GHC の `RULES` と `SPECIALISE` の指定。

## 型とデータ構造

```haskell
infix 6 :+
data Complex a = !a :+ !a
```

## 不変条件

- I1: 四則、`magnitude`、`sqrt` は、`Double` で GHC と同じ値を返す。
- I2: `phase`、`polar`、`mkPolar`、`cis` と、`sqrt` を除く `Floating` の関数は、base と同じ式を、0181 の `Double` の関数で計算した値を返す。
  0181 の関数が GHC と違う値を返す所では、最後の桁が GHC と違ってよい。
- I3: `:+` は、二つの引数を求める。
- I4: `show` と、`Read` のインスタンスを足した後の `read` は、GHC と同じ形を使う。
- I5: `Data.Complex` を使わないプログラムの出力は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「GHC の結果」の一つ目の表の全ての行 | 表のとおり | I1、I2 |
| 「GHC の結果」の三つ目の表の全ての行 | 表の値と、最後の桁の違いの中で一致 | I2 |
| `exp (0 :+ pi)`、`log (0 :+ 1)`、`sin (1 :+ 1)`、`2 ** (0.5 :+ 0)` | base の式を GHC で計算した値と、最後の桁の違いの中で一致 | I2 |
| `expm1 (0.1 :+ 0.2)` | 同じ | I2 |
| ``(1 :+ undefined) `seq` 'x'`` | 例外 | I3 |
| `show (Just (2 :+ (-3)))` | `Just (2 :+ (-3))` | I4 |
| `read " ( 1 :+ 2 )" :: Complex Int` | `1 :+ 2` | I4 |
| `main = print 1` | mCore が変わらない | I5 |

## 受けいれ条件

- A1: 「GHC の結果」の一つ目と二つ目の表の全ての行が一致し、三つ目の表の全ての行が「テスト設計」の幅の中で一致する。
  `read` の行は、`Read` のインスタンスを足す PR で確かめる。
- A2: 公開の名前が、GHC と全て一致する。
- A3: 0214 の一覧の `Complex` の行のうち、実装の時点でクラスがあるものは全て `have` になる。
  `Data` と `Generic1` は `excluded` のままとし、クラスがまだ無いものは、そのクラスを足す PR で `have` にする。

## テスト設計

`languages/haskell/tests/adr0217.rs` に、次の試験を置く。

- `adr0217_i1_arithmetic_matches_ghc`
- `adr0217_i2_functions_are_close_to_ghc`
- `adr0217_i3_fields_are_strict`
- `adr0217_i4_show_and_read`

GHC の出力は、試験のデータとしてコミットする。
I2 の試験は、実部と虚部のそれぞれで、GHC の値との差が、値の `2^-50` 倍と `2^-50` の大きいほうより小さいことを見る。
この幅は、測った値ではなく、式の途中で桁が落ちることを見込んで決めた。

## トレードオフ

### `Data.Complex` を足さず、要るパッケージに任せる案

golem と peg-hs は使わない。
しかし、hashable、primitive、vector のように、多くのパッケージが依存するものが import する。
足す量は 176 行で、ほかの ADR が残したインスタンスも片付く。

### 型だけを足し、計算の関数を後に回す案

インスタンスを与えるだけの 13 個のうち、`Num` を使わないものは通る。
0181 を待たずに入れられる利点がある。
しかし、`Complex` があるのに `*` が使えない間、利用者は原因の分からない誤りを見る。
0181 は採択済みなので、待つ。

### 一般のコードに役立つか

一般のコードに役立つ。
複素数の計算をするプログラムは多くないが、標準の型なので、多くのライブラリがインスタンスを与える。
優先順位は低い。

## 参考文献

- [base 4.20.2.0 の `Data.Complex`](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Complex.html)
- [Haskell 2010 Language Report](https://www.haskell.org/onlinereport/haskell2010/)
