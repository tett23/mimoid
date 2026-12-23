# ADR 0261: 構築子が一つの Haskell の型で、引数があっても `Bounded` を導出する

Status: accepted-pending

## 文脈

次の Haskell のプログラムは、GHC では `Pt (-9223372036854775808) False` を出力する。
mimoid は、コンパイルの誤りにする。

```haskell
data Pt = Pt Int Bool deriving (Show, Bounded)
main = print (minBound :: Pt)
```

```
deriving Bounded for 'Pt' is not supported (ADR 0049)
```

[Haskell 2010 の言語仕様](https://www.haskell.org/onlinereport/haskell2010/haskellch11.html)の 11.3 節は、`Bounded` を導出できる型を二つ決めている。
一つは、全ての構築子に引数が無い型である。
もう一つは、構築子が一つだけの型で、引数があってもよい。
[ADR 0069](0069-haskell-base-library-expansion-and-deriving.md) は、一つ目だけを実装し、引数を持つ構築子がある型は誤りにすると決めた（「Enum と Bounded の自動導出」と I3）。

[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の受けいれ条件 A4 は、中置の構築子を使う 22 本のプログラムの出力が GHC と一致することを求める。
そのうちの `infix con enum bounded` は、`data T = Bool :+ Bool deriving (Show, Eq, Ord, Bounded)` の `minBound` を表示する。
0069 の決定が残る間は、この条件を満たせない。

この ADR は、0069 のうち、この場合を誤りにする部分だけを置き換える。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
GHC は 9.10.3 である。
行番号は、mimoid main の `670035b` のものである。
mimoid の実行には、`eed9f81` のビルドを使った。
`derive.rs` と `lower.rs` は、二つの版で同じである。

### GHC と mimoid の違い

どの行も、両方で動かした。
「誤り」は、コンパイルの誤りである。

| 宣言 | GHC | mimoid |
| --- | --- | --- |
| `data Pt = Pt Int Bool` | `Pt (-9223372036854775808) False` から `Pt 9223372036854775807 True` | 誤り |
| `data B = B { x :: Int }` の `maxBound` | `B {x = 9223372036854775807}` | 誤り |
| `data B = B !Int Int` | 動く | 誤り |
| `newtype B a = B a` | 通る | 誤り |
| `data B = B (Bool, Ordering)` の `maxBound` | `B (True,GT)` | 誤り |
| `data B = B B` の `minBound` を `B _` と照合する | 照合に成功する | 誤り |
| `data B a = B`（引数が無い） | 通る | 通る |
| `data B = B Integer`、`data B a = B [a]` | 誤り。フィールドの型に `Bounded` が無い | 誤り。理由は、上の `not supported` |
| `data B = B Int \| C`、`data B = B Bool \| C Bool` | 誤り | 誤り |
| 構築子の無い `data B` | 誤り | 誤り |
| `data B = B Int deriving Enum` | 誤り | 誤り |

構築子が二つ以上の型と `Enum` では、GHC も誤りにする。
違うのは、構築子が一つで、引数がある型だけである。

### 原因

`derive_bounded`（`languages/haskell/src/derive.rs:187`）は、引数を持つ構築子が一つでもあれば、構築子の数を見ずに誤りを返す。

導出は、インスタンスの宣言を Haskell のソースとして作り、型検査に渡す。
そのため、手で書いたインスタンスが動けば、同じ宣言を作るだけで足りる。
次の三つのインスタンスを手で書くと、今の mimoid でも GHC の導出と同じ値になった。

- `Pt Int Bool`
- 型の引数を持つ `Two a b`
- `newtype W = W Bool`

`data B = B B` に同じ形のインスタンスを書いても、`B _` との照合に成功した。
構築子の引数は遅延なので、自分を参照しても止まらない。
`data B = B Integer` に書くと、`no instance for 'Bounded Integer' (in 'Bounded B.minBound')` の誤りになった。

### 実装の試し

[ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) を実装する枝の `0bd589e` は、`derive_bounded` に、この場合の分岐を 11 行で足した。
その版の試験は、`infix con enum bounded` を除いていない。
0069 と食い違うので、次の版からは外し、この一本を試験から除いた。

## 実装すること

### 導出の規則

構築子が一つだけで、引数が一つ以上ある型の `deriving Bounded` は、次のインスタンスを作る。

- `minBound` は、構築子を、全ての引数を `minBound` にして呼んだ値である。
- `maxBound` は、構築子を、全ての引数を `maxBound` にして呼んだ値である。

たとえば `data Two a b = Two a b` からは、次の宣言を作る。

```haskell
instance (Bounded a, Bounded b) => Bounded (Two a b) where
  minBound = Two minBound minBound
  maxBound = Two maxBound maxBound
```

レコード、正格なフィールド、`newtype`、中置の構築子も、同じ規則で導く。
中置の構築子は、`(:+) minBound minBound` のように、括弧で囲んで前に置く。

インスタンスの文脈は、`Eq` や `Show` の導出と同じ関数（`head`、`derive.rs:55`）で作る。
今の `head` は、型の引数の全部に制約を求める。
GHC は、フィールドの型から文脈を求める。
[ADR 0221](0221-support-the-rest-of-ghc2021.md) の「導出」が、全てのクラスの文脈を GHC に合わせるので、この ADR では `Bounded` だけを変えない。

### 誤り

- フィールドの型に `Bounded` のインスタンスが無ければ、作ったインスタンスの型検査が、`no instance` の誤りにする。
- 引数を持つ構築子があり、構築子が二つ以上ある型と、構築子の無い型は、今と同じ誤りにする。

### ほかの変更

- `languages/haskell/tests/e2e.rs` の `adr0069_i3_deriving_enum_and_bounded` は、`data Bad = Bad Int deriving Bounded` が誤りになることを確かめている。この入力を、`data Bad = Bad Int | Other` に変える。`Enum` の入力は変えない。
- `docs/specifications.md` の `deriving` の段落に、構築子が一つの型の規則を足す。
- [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の実装が先に入っていれば、その試験から外した `infix con enum bounded` を戻す。

### ほかの ADR との関係

| ADR | 扱い |
| --- | --- |
| [ADR 0069](0069-haskell-base-library-expansion-and-deriving.md) の「Enum と Bounded の自動導出」と I3 | 引数を持つ構築子がある型の `deriving Bounded` を誤りにする部分のうち、構築子が一つの型を、この ADR が置き換える。`Enum` と、構築子が二つ以上の型の決定は残る |
| [ADR 0221](0221-support-the-rest-of-ghc2021.md) の「導出」 | 変えない。文脈の求めかたと `deriving instance` は、0221 に従う |
| [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の A4 | 変えない。この ADR の実装で、`infix con enum bounded` が動くようになる |

この ADR は、0221 と 0223 のどちらよりも先に実装できる。
中置の構築子の宣言だけは、0223 が構文を足した後に動く。
採択するときは、0069 のステータスに、置き換えた部分を記録する。

## 実装しないこと

- `Enum` の導出を広げること。GHC も、引数を持つ構築子がある型を誤りにする。
- 構築子が二つ以上で、引数がある型の `Bounded`。GHC も誤りにする。
- `Bounded` のインスタンスを標準ライブラリに足すこと。
- 導出の誤りの文面を変えること。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 構築子が一つで引数がある型の、導出した `minBound` と `maxBound` は、全ての引数がそれぞれ `minBound` と `maxBound` の値である。
- I2: 引数を持つ構築子がある型のうち、構築子が二つ以上のものの `deriving Bounded` と、全ての `deriving Enum` は、コンパイルの誤りになる。
- I3: 全ての構築子に引数が無い型の導出は、今と同じ値を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `data Pt = Pt Int Bool` の `(minBound, maxBound)` | `(Pt (-9223372036854775808) False,Pt 9223372036854775807 True)` | I1 |
| `data Two a b = Two a b` と `newtype W = W Bool` の `maxBound :: Two Pt W` | `Two (Pt 9223372036854775807 True) (W True)` | I1 |
| `data R = R { rx :: Char, ry :: () }` の `maxBound` | `R {rx = '\1114111', ry = ()}` | I1 |
| `data S = S !Bool` の `minBound` | `S False` | I1 |
| `data B = B B` の `minBound` を `B _` と照合する | 照合に成功し、止まらない | I1 |
| `data T = Bool :+ Bool` の `minBound`（0223 の後） | `False :+ False` | I1 |
| `data B = B Integer deriving Bounded` | `no instance for 'Bounded Integer'` を含むコンパイルの誤り | I1 |
| `data B = B Int \| C deriving Bounded`、`data B = B Bool \| C Bool deriving Bounded` | コンパイルの誤り | I2 |
| `data B = B Int deriving Enum` | コンパイルの誤り | I2 |
| `data Color = Red \| Green \| Blue` の `[minBound .. maxBound]` | `[Red,Green,Blue]` | I3 |
| `data Z = Z` の `(minBound, maxBound)` | `(Z,Z)` | I3 |

## 受けいれ条件

- A1: 新しい試験が、CI の macOS と Linux で通る。
- A2: 書きかえた `adr0069_i3_deriving_enum_and_bounded` が通る。

## テスト設計

`languages/haskell/tests/adr0261.rs` に置く。
期待する値は、GHC 9.10.3 で動かした結果を使う。

- `adr0261_i1_single_constructor`: 中置の構築子と `Integer` の行を除いた I1 の行を、一つのプログラムにまとめて動かす。
- `adr0261_i1_missing_instance`: `data B = B Integer` の誤り。
- `adr0261_i2_still_rejected`: I2 の行。
- `adr0261_i3_enumerations`: I3 の行。

中置の構築子の行は、0223 の試験 `infix con enum bounded` が確かめる。

## トレードオフ

- 0221 を実装するまでは、フィールドに現れない型の引数にも `Bounded` を求める。`data P a = P Int deriving (Show, Bounded)` の `minBound :: P F` は、`F` に `Bounded` が無ければ、GHC で動き、mimoid では誤りになる。`Eq` の導出にも、同じ違いが今ある。
- 誤りの場所は、`deriving` の行ではなく、作ったインスタンスの名前（`Bounded B.minBound`）で示される。

選ばなかった案は、次のとおりである。

- 0069 を残し、0223 の A4 から `infix con enum bounded` を外す案。Haskell 2010 の機能が欠けたままになる。
- 文脈をフィールドの型から求めることを、`Bounded` だけ先に行う案。0221 が、同じ処理を全てのクラスに入れるので、二度作ることになる。

## 参考文献

- [Haskell 2010 Language Report, 11.3 Derived instances of class Bounded](https://www.haskell.org/onlinereport/haskell2010/haskellch11.html)
- [ADR 0069: Haskell ベースライブラリの拡充と Enum と Bounded の導出](0069-haskell-base-library-expansion-and-deriving.md)
- [ADR 0221](0221-support-the-rest-of-ghc2021.md)
- [ADR 0223: Haskell 2010 の遅延パターン、中置の構築子、残りのパターンの構文を読む](0223-read-the-rest-of-haskell-2010-patterns.md)
