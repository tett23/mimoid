# ADR 0188: Haskell の `Rational` を正確な分数にし、`RealFrac` を加える

Status: superseded-pending {"changes":[{"part":"`Ratio` の分母が `0` になる計算の例外を `ErrorCall` で投げる部分（文面と条件は変えない）","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"replace"}],"depends":["docs/adr/0170-report-numeric-failures.md","docs/adr/0175-make-haskell-integer-exact.md","docs/adr/0181-match-ghc-floating-point-functions.md","docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"]}

## 文脈

mimoid の Haskell は、`Rational` を `Double` の別名として定義する。
そのため、`0.1 + 0.2 == (0.3 :: Rational)` は `False` になる。
検査とビルドは成功するので、利用者は誤りに気づけない。
`Data.Ratio`、`floor`、`truncate`、`readFloat` は無く、使うとビルドの誤りになる。

golem は、寸法、色、図形の座標を `Rational` で計算し、最後に一度だけ整数に丸める。
`Double` では、丸める前の値がずれ、半分の値の丸めの向きが変わる。
peg-hs は `Rational` を使わない。

[ADR 0175](0175-make-haskell-integer-exact.md) と [ADR 0181](0181-match-ghc-floating-point-functions.md) は、`Rational` と `RealFrac` を別の ADR に残した。
この ADR は、`Rational` を `Integer` の分数にし、GHC と同じ値を返すようにする。

次の三つの ADR の後に実装する。

| ADR | この ADR が使うもの |
| --- | --- |
| [ADR 0170](0170-report-numeric-failures.md) | どのターゲットでも同じ値を返す `FloatToInt` |
| [ADR 0175](0175-make-haskell-integer-exact.md) | 正確な `Integer`、`gcd`、`Integer` から固定幅の型への折り返し |
| [ADR 0181](0181-match-ghc-floating-point-functions.md) | `decodeFloat`、`read` で一度だけ丸める手順、`Double` の列挙、`Ord` の既定の実装 |

[ADR 0181](0181-match-ghc-floating-point-functions.md) が [ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)の後なので、この ADR も [ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) の後になる。
golem の式の評価器を動かすには、両方が要る。

## 調査した事項

調査は 2026-12-22 に行った。
mimoid は main の `9425183` のリリースビルドで、aarch64-apple-darwin のネイティブを動かした。
GHC は 9.14.1（`-O0`）である。
`Prelude.hs` は `languages/haskell/lib/Prelude.hs` を指す。

### 今の実装

- `type Rational = Double`（`Prelude.hs:24`）。
- `fromRational` と `toRational` は、`Double` をそのまま渡す（`Prelude.hs:481-485`）。
- `realToFrac x` は `fromRational (toRational x)` である（`Prelude.hs:1143-1144`）。
- `round` は、`Real a => a -> Int` の関数である（`Prelude.hs:202-203`）。
- 型が決まらない小数の定数は、`Double` の値を `fromRational` に渡す（`languages/haskell/src/lower.rs:2641-2643`）。`Float` で使うと、二度丸める（[仕様](../specifications.md)の `Float` の説明）。

### 値の違い

| 式 | GHC | mimoid |
| --- | --- | --- |
| `1 / 3 :: Rational` | `1 % 3` | `0.3333333333333333` |
| `0.1 :: Rational` | `1 % 10` | `0.1` |
| `0.1 + 0.2 == (0.3 :: Rational)` | `True` | `False` |
| `reads "0.5" :: [(Rational, String)]` | `[]` | `[(0.5,"")]` |
| `fromRational (1 + 2^(-24) + 2^(-60)) :: Float` | `1.0000001` | `1.0` |
| `f :: Fractional a => a`、`f = 1.00000005960464477539062500000001` を `Float` で使う | `1.0000001` | `1.0` |
| `3 % 6`、`numerator x` | `1 % 2` など | ビルドの誤り（`unknown module 'Data.Ratio'`） |
| `floor 2.5`、`truncate 2.5`、`properFraction 2.5` | `2` など | ビルドの誤り（`unknown function`） |

`round` は、調べた 6 個の `Rational` の値で同じだった。
`print (toRational (0.1 :: Double))` は `4.503599627370496e15` になったが、`--no-opt` では `0.1` だった。
これは [ADR 0176](0176-split-thunks-only-on-captured-children.md) が直す誤りで、`Rational` の型とは関係が無い。

### golem での使い方

対象は golem `d28157602` の `.hs` の 1116 ファイルで、このうち試験でないものは 495 である。
注釈と文字列を除き、名前を含む行を数えた。

| 使い方 | 試験でないもの（行、ファイル） | 全体（行、ファイル） |
| --- | --- | --- |
| `Rational` の型 | 511、86 | 748、156 |
| `Data.Ratio` の import | 62、62 | 101、101 |
| `%` | 127、47 | 287、82 |
| `numerator`、`denominator` | 31 ファイル | 35 ファイル |
| `toRational` | 100、35 | 195、65 |
| `fromRational` | 12、7 | 34、19 |
| `realToFrac` | 17、2 | 18、3 |
| `round` | 83、39 | 177、72 |
| `floor` | 50、29 | 68、40 |
| `ceiling` | 23、18 | 28、22 |
| `truncate` | 7、4 | 8、5 |
| `^^` | 7、6 | 8、7 |
| `readFloat` と `readSigned` | 7、2 | 7、2 |
| `properFraction`、`approxRational`、`:%`、`RealFrac` と `Fractional` の制約 | 0 | 0 |

「`%`」は、前後に空白のあるものだけを数えたので、`(% 100)` の形を含まない。

試験でない `Rational` の型の行は、`golem-typeset`、`golem-pdf`、`golem-color`、`golem-doc`、`golem-svg`、`golem-math` の順に多い。
使い方は、次の五つに分かれる。

| 使い方 | 例 | 求められること |
| --- | --- | --- |
| 単位の換算と一度だけの丸め | `Sp (round (r * spPer u))`（`modules/golem-length/src/Golem/Length.hs:49`） | 正確な積と、最近接偶数の `round` |
| 色、座標、数式の寸法 | `golem-color`、`golem-svg`、`golem-math` | 正確な四則と比較 |
| 小数の読み取り | `mant % 1 * 10 ^^ e`（`Golem/Svg/Number.hs:78`）、`readSigned readFloat (show d)`（`Golem/Project/Style/Types.hs:327`） | `^^` と `readFloat` |
| `Double` との行き来 | `realToFrac (shAdvance g) * pt`（`Golem/Typeset/Tikz.hs:411`）、`fromRational v`（`FontProvider.hs`） | 一度だけの丸め |
| 利用者の式の計算 | 分子と分母が `2^4096` 未満か、計算の後で調べる（`Golem/Eval/Expr.hs:112-114`） | 大きな値の速い `gcd` |

`Ratio` の中の型は、試験でないコードでは `Integer` だけである。

### 約分の費用

GHC の `+` と `*` は、分母を掛けてから、一度だけ `gcd` で約分する。
Knuth の本の 4.5.1 節の手順は、先に小さい `gcd` を求め、小さい数どうしを掛ける。
二つの手順を Python で書き、乱数の組で比べた。
結果の分数は、全ての組で一致した。

「回数」は剰余の計算の回数、「語」は各回の被除数の 64 ビットの語の数の合計で、どちらも 1 回の演算の平均である。

| 値 | 演算 | GHC の手順（回数、語） | Knuth の手順（回数、語） |
| --- | --- | --- | --- |
| 分子 30 ビット、分母が `1`、`65536`、`254` など | `+` | 8.8、8.8 | 3.4、3.4 |
| 同じ | `*` | 9.5、9.5 | 10.1、10.1 |
| 60 ビット | `+` | 68.8、101 | 35.5、35.6 |
| 60 ビット | `*` | 68.6、100 | 69.8、69.8 |
| 512 ビット | `+` | 597、5076 | 299、1350 |
| 512 ビット | `*` | 596、5064 | 598、2699 |
| 4096 ビット | `+` | 4785、308673 | 2385、77367 |
| 4096 ビット | `*` | 4785、308499 | 4779、155094 |

Knuth の手順は、`+` では回数が半分になり、大きな値では語の数が 4 分の 1 になる。
`*` でも、語の数が半分になる。
60 ビットの値の計算が 1 語に収まるので、箱を作らない計算も増える。

[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) は、128 語どうしの `gcd` の剰余を 5000 回ほどと見積もり、まず時間を計るとする。
上の 4096 ビット（64 語）どうしの `gcd` は、約 2385 回だった。

## 実装すること

### 型

`Prelude` の `type Rational = Double` を、次の型に置き換える。

```haskell
data Ratio a = !a :% !a
type Rational = Ratio Integer
```

分母はいつも正で、分子と分母は約分されている。
ただし、`Ratio Int` のように幅のある型では、途中の計算があふれると、GHC と同じく、この性質が崩れることがある。
構築子 `:%` は、`Prelude` からも `Data.Ratio` からも公開しない。

モジュール `Data.Ratio` を足し、`Ratio`、`Rational`、`%`、`numerator`、`denominator`、`approxRational` を公開する。

`Ratio` の分母が `0` になる計算は、例外 `Ratio has zero denominator` にする。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と同じく、`ErrorCall` で投げる。
GHC は `ArithException` の `RatioZeroDenominator` を投げるので、例外の型を選んで捕まえるプログラムの動作は GHC と違う。

### 四則と比較

`Ratio Integer` の四則は、Knuth の手順で計算する。
約分した分数の表し方は一つなので、値は GHC と同じになる。

| 演算 | 計算 |
| --- | --- |
| `+`、`-` | 分母のどちらかが `1` なら、`gcd` を求めずに分子だけを計算する。ほかは、分母の `gcd` を `d` とする。`d` が `1` なら、そのまま掛けて足す。ほかは、分子の和と `d` の `gcd` で約分する |
| `*` | 一つ目の分子と二つ目の分母、二つ目の分子と一つ目の分母を、それぞれ `gcd` で割ってから掛ける。分母が `1` なら、その `gcd` を求めない |
| `/` | 割る数を逆数にしてから掛ける。割る数が負なら、分子と分母の符号を反転する |
| `==` | 分子と分母をそれぞれ比べる |
| `<`、`<=` | 分母が同じなら分子を比べる。符号が違えば符号で決める。ほかは、たすき掛けの積を比べる |

`gcd` は、両方の値が即値になったら、64 ビットの剰余で計算する。

`Integer` のほかの型の `Ratio` は、GHC と同じ式のまま計算する。
`Ratio Int` では途中の値があふれるので、手順を変えると GHC と違う値になるためである。
`maxBound % 3 + 1 % 2 :: Ratio Int` は、GHC では `1 % 6` である。
この使い分けのために、`Integral` に内部のメソッド `prim'ratioAdd`、`prim'ratioMul`、`prim'ratioDiv`、`prim'ratioLess` を足す。
既定の実装は GHC と同じ式とし、`Integer` のインスタンスだけを上の表の計算にする。

### インスタンス

`Ratio a` に、`Eq`、`Ord`、`Num`、`Fractional`、`Real`、`RealFrac`、`Enum`、`Show`、`Read` のインスタンスを作る。

- `show` は `1 % 3`、`(-1) % 2` の形で、優先順位 7 より強い所では括弧で囲む。
- `read` は、同じ形だけを読む。`0.5` や `3` は読まない。読んだ値は約分する。
- `Enum` は、[ADR 0181](0181-match-ghc-floating-point-functions.md) の `Double` と同じ式で計算する。`[1/2 .. 3]` は、上限に `1/2` を足した `7 % 2` までを含む。

### `RealFrac`

型クラスを加え、`round` を、関数からこのクラスのメソッドに変える。
`RealFloat` の上位のクラスは、`Real` から `RealFrac` に変える。

`Ratio Integer` では、`truncate` は `quot`、`floor` は `div`、`ceiling` は符号を反転した `div` で求める。
`round` は、`divMod` の余りの 2 倍を分母と比べ、同じなら偶数の側を選ぶ。

`Integer` のほかの型の `Ratio` では、GHC と同じく、五つのメソッドを `properFraction` から求める。
上の式は、符号の反転や 2 倍であふれ、GHC と違う値になるからである。
`x = negate (2^62 + 5) % maxBound :: Ratio Int` では、`round x` は GHC で `0` になるが、上の式では `-1` になる。
`round` の式は、`Ratio` のインスタンスと同じく、`abs` した小数の部分を `1 % 2` と比べる形にする（`Real.hs` の `RealFrac (Ratio a)`）。
この使い分けは、`Integral` の内部のメソッド `prim'ratioRound`、`prim'ratioFloor`、`prim'ratioCeiling` で行う。

`Double` と `Float` では、次のとおりにする。

- 絶対値が `2^62` 未満の値は、`FloatToInt` で小数点より下を捨て、元の値と比べて `1` を足すか引く。
- ほかの有限の値は、小数の部分を持たないので、仮数に `2` の冪を掛けて `Integer` にする。
- 無限大は、符号に合わせて `2^1024` か `-2^1024`、NaN は `3 * 2^1023` とする。`Float` では `2^128` と `3 * 2^127` である。NaN の符号は見ない。
- `properFraction` の小数の部分は、整数、無限大、NaN では `0.0` とする。

この `Integer` を `fromInteger` に渡す。
`Int` と固定幅の型では、下の桁だけが残る。
`truncate 1.0e20 :: Int` は、`7766279631452241920` になる。
これは、[ADR 0175](0175-make-haskell-integer-exact.md) の `round` と同じ決まりである。
結果の型が `Int` と分かり、絶対値が `2^62` 未満なら、`Integer` を作らない。

### 変換

`toRational` は、正確な値を返す。

- 整数の型では、分母を `1` にする。`Word64` の `2^63` 以上の値も正の値になる。
- `Double` と `Float` では、`decodeFloat` の結果から `2` の因数を除く。`gcd` は使わない。`-0.0` は `0 % 1` になる。
- 無限大と NaN では、`RealFrac` の表と同じ整数になる。

`fromRational` は、`Double` と `Float` で、分数に最も近い値に一度だけ丸める。
真ん中の値は偶数の側に丸める。
大きすぎれば無限大、小さすぎれば、分数の符号の付いた `0` にする。
計算は、[ADR 0181](0181-match-ghc-floating-point-functions.md) の `read` と同じ関数で行う。

`realToFrac` は、[ADR 0169](0169-make-haskell-float-binary32.md) の I3 と、GHC の値の両方を保つようにする。
`Double` と `Float` から `Double` と `Float` への変換は、NaN、無限大、`-0.0` を保つ。
ほかは、`fromRational (toRational x)` と同じ値にする。
そのために、`Real` と `Fractional` に、次の内部のメソッドを足す。

```haskell
data Prim'Real = Prim'D !Double | Prim'R Rational

-- Real
prim'toReal :: a -> Prim'Real      -- 既定は Prim'R (toRational x)。Double と Float は Prim'D
-- Fractional
prim'fromReal :: Prim'Real -> a    -- 既定は fromRational。Double と Float は、Prim'D をそのまま丸める

realToFrac x = prim'fromReal (prim'toReal x)
```

`prim'fromReal` の既定の実装は、`Prim'D d` を `fromRational (toRational d)` にする。
[ADR 0184](0184-call-c-functions-from-haskell.md)（提案中）の `CDouble` と `CFloat` のインスタンスも、`Prim'D` を使う。
C から受け取った NaN、無限大、`-0.0` を、`realToFrac` で `Double` にしても保つためである。

型クラスで渡すので、型が決まる場所でも決まらない場所でも、同じ値になる。

`x ^^ n` は、`n` が負なら `recip (x ^ negate n)` とする。
`10 ^^ (-23) :: Double` は、GHC と同じ `1.0000000000000001e-23` になる。

### 小数の定数

小数の定数は、型が決まるまで、書かれた桁と指数のまま持つ。

| 決まった型 | 値 |
| --- | --- |
| `Double`、`Float` | 書かれた値に最も近い値。今と同じ |
| `Rational` | 約分した分子と分母の定数。ビルドのときに作る |
| ほかの型と、決まらない型 | 上の `Rational` の定数を `fromRational` に渡す |

これで、型が決まらない小数の定数を `Float` で使っても、一度だけ丸める。
定数のパターンも、同じ値と比べる。

分子か分母が、[ADR 0175](0175-make-haskell-integer-exact.md) の定数の上限を超えるときは、ビルドの誤りにする。
`Double` と `Float` に決まる定数には、この上限は当てはまらない。

### `readFloat` と `readSigned`

`Numeric` に、GHC と同じ `readFloat :: RealFrac a => ReadS a` と `readSigned :: Real a => ReadS a -> ReadS a` を足す。

- `readFloat` は、前の空白、小数、指数、16 進などの整数を読む。符号、`NaN`、`Infinity` は読まない。
- 数の字句は、[ADR 0181](0181-match-ghc-floating-point-functions.md) の `read` と同じ関数で読む。
- `Rational` では正確な値、`Double` と `Float` では一度だけ丸めた値を返す。

`readFloat` は、`1e1000000000` のような文字列から大きな冪を計算する。
`Rational` では、[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) の限りを超えると、失敗 `6` で止まる。
`Double` では、冪を計算せずに無限大か `0` にする。

### 置き換える決定

- [ADR 0169](0169-make-haskell-float-binary32.md) の、`Rational` を `Double` の別名のままとする決定と、型が決まらない小数の定数の決まり。
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と [ADR 0175](0175-make-haskell-integer-exact.md) の、`round` を `Double -> b` の関数とする型と、`toRational` を `Double` にする決まり。値の決まりは変えない。

[仕様](../specifications.md)の `Rational` の説明を直し、`RealFrac`、`Data.Ratio`、`Numeric` の関数を加える。

## 実装しないこと

- `gcd` を一つの組み込みにすること。[ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md) のとおり、まず剰余を繰り返す時間を計る。
- `GHC.Real` から `:%` や `reduce` を公開すること。golem も peg-hs も使わない。
- `Data.Fixed` と `mod'`。aeson（2.3.2.0）などのライブラリが `Data.Fixed` を使うが、golem と peg-hs のソースは直接使わないので、範囲の外とする。
- `Ratio` の中の型が `Integer` でないときの高速化。
- GHC の `-O1` の書き換えで変わる値に合わせること。`truncate (1 / 0) :: Int` は、`-O0` の `0` に合わせる。
- emet の変更。「トレードオフ」に、必要な対応を書く。

## 型とデータ構造

```haskell
class (Real a, Fractional a) => RealFrac a where
  properFraction :: Integral b => a -> (b, a)
  truncate, round, ceiling, floor :: Integral b => a -> b

(%) :: Integral a => a -> a -> Ratio a
numerator, denominator :: Ratio a -> a
approxRational :: RealFrac a => a -> a -> Rational
(^^) :: (Fractional a, Integral b) => a -> b -> a   -- ADR 0181 が加える
```

`truncate`、`round`、`ceiling`、`floor` の既定の実装は、GHC と同じく `properFraction` から作る。

```rust
// languages/haskell/src/infer.rs
pub enum LitTy {
    // 既存の変種に加える。
    /// 分子と分母の定数。
    Rational,
}

// languages/haskell/src/lower.rs
/// 書かれた小数。値は digits * 10^exponent である。
struct FracConst {
    digits: String,
    exponent: i64,
    negated: bool,
}
```

桁を文字列で持つのは、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の `IntConst` と同じである。
外部の crate は足さない。

## 不変条件

- I1: `Ratio Integer` の値は、分母が正で、約分されている。`Ratio Int` などの値も、計算があふれない限り同じである。
- I2: `Rational` の四則、比較、`recip`、`^`、`^^`、`numerator`、`denominator`、`approxRational` は、GHC と同じ値を返す。`Ratio Int` の値も、あふれる場合を含めて GHC と同じである。
- I3: `RealFrac` のメソッドは、`-O0` の GHC と同じ値を返す。NaN の符号は除く。
- I4: `toRational` は正確な値を返し、`fromRational` は一度だけ丸める。有限の `x` で、`fromRational (toRational x)` は `x` と等しい。
- I5: `realToFrac` は、`Double` と `Float` の間で NaN、無限大、`-0.0` を保つ。ほかの変換は GHC と同じ値を返す。どちらも、型クラスの多相関数を通しても変わらない。
- I6: 小数の定数とパターンは、型によらず、書かれた正確な値から一度だけ作る。
- I7: `Ratio` の `show`、`read`、`Enum` と、`readFloat`、`readSigned` は、GHC と同じ結果を返す。
- I8: 分母が `0` になる計算は、例外 `Ratio has zero denominator` になる。使わなければ、例外にならない。

I2 の `Ratio Int` は、`minBound` を渡した `gcd` を使う値を除く。
[ADR 0175](0175-make-haskell-integer-exact.md) が、この `gcd` を GHC に合わせないとするためである。

期待する値は、「GHC は」と書いた行と I8 の `fst` の行を除いて、GHC 9.14.1（`-O0`）の出力である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `3 % 6`、`3 % (-6)`、`numerator (-0.75)`、`denominator (-0.75)` | `1 % 2`、`(-1) % 2`、`-3`、`4` | I1 |
| `0.1 + 0.2 == (0.3 :: Rational)`、`recip (-2/3)`、`(2/3) ^ 5` | `True`、`(-3) % 2`、`32 % 243` | I1, I2 |
| `sum [1/3, 1/6, 1/2]`、`product [2/3, 3/4]` | `1 % 1`、`1 % 2` | I1, I2 |
| `maxBound % 3 + 1 % 2 :: Ratio Int` | `1 % 6` | I2 |
| `10 ^^ (-2) :: Rational`、`10 ^^ (-23) :: Double`、`0 ^^ (-1) :: Double` | `1 % 100`、`1.0000000000000001e-23`、`Infinity` | I2 |
| `round`、`ceiling`、`floor`、`truncate` の `negate (2^62 + 5) % maxBound`（`Ratio Int`） | `0`、`0`、`-1`、`0` | I2, I3 |
| 同じ四つの `(2^62 + 5) % maxBound`（`Ratio Int`） | `0`、`1`、`0`、`0` | I2, I3 |
| `approxRational 3.14159 0.001`（`Double`） | `201 % 64` | I2 |
| `round` の `0.5`、`1.5`、`2.5`、`-0.5`、`-1.5`、`7/3`（`Rational`） | `0`、`2`、`2`、`0`、`-2`、`2` | I3 |
| `truncate`、`floor`、`ceiling` の `-2.5`（`Rational`） | `-2`、`-3`、`-2` | I3 |
| `properFraction (-7/2) :: (Integer, Rational)` | `(-3,(-1) % 2)` | I3 |
| `truncate` の `1.0e20`、`-2.7`、`0 / 0`、`1 / 0`（`Double` から `Int`） | `7766279631452241920`、`-2`、`0`、`0` | I3 |
| `floor` の `-2.5`、`1.0e20`、`-0.5`（`Double` から `Integer`） | `-3`、`100000000000000000000`、`-1` | I3 |
| `properFraction` の `-2.75`、`-0.5`、`-0.0`、`1 / 0`（`Double` から `Int`） | `(-2,-0.75)`、`(0,-0.5)`、`(0,0.0)`、`(0,0.0)` | I3 |
| `toRational (0.1 :: Double)`、`toRational (0.1 :: Float)` | `3602879701896397 % 36028797018963968`、`13421773 % 134217728` | I4 |
| `toRational (1 / 0 :: Double)`、`toRational (-0.0 :: Double)` | `2^1024 % 1`、`0 % 1` | I4 |
| `fromRational (1/3)` を `Double` と `Float` にする | `0.3333333333333333`、`0.33333334` | I4 |
| `fromRational` の `9007199254740993`、`9007199254740993 + 10^(-30)`（`Double`） | `9.007199254740992e15`、`9.007199254740994e15` | I4 |
| `fromRational (1 + 2^(-24) + 2^(-60)) :: Float` | `1.0000001` | I4 |
| `fromRational` の `2^(-1075)`、`3 * 2^(-1076)`、`-2^(-1080)`、`2^1024`（`Double`） | `0.0`、`5.0e-324`、`-0.0`、`Infinity` | I4 |
| `realToFrac (0.1 :: Float) :: Double`、`realToFrac (1152921573326323713 :: Int) :: Float` | `0.10000000149011612`、`1.1529216e18` | I5 |
| `realToFrac` の `0 / 0`、`-0.0`（`Double` から `Double`） | `NaN`、`-0.0`（GHC は `Infinity`、`0.0`） | I5 |
| `1.0e-2`、`1.5e3`、`123456789012345678901234567890.5`（`Rational`） | `1 % 100`、`1500 % 1`、`246913578024691357802469135781 % 2` | I6 |
| `f :: Fractional a => a`、`f = 1.00000005960464477539062500000001` を `Float` で使う | `1.0000001` | I6 |
| `case (0.5 :: Rational) of { 0.5 -> "half"; _ -> "other" }` | `half` | I6 |
| `show (Just (-1 % 2))`、`showsPrec 7 (1 % 2) ""`、`showsPrec 8 (1 % 2) ""` | `Just ((-1) % 2)`、`1 % 2`、`(1 % 2)` | I7 |
| `reads` の `"3 % 6"`、`"(-3) % 6 x"`、`"0.5"`（`Rational`） | `[(1 % 2,"")]`、`[((-1) % 2," x")]`、`[]` | I7 |
| `[1/2 .. 3]`、`[0, 1/3 .. 1]`、`fromEnum (-7/2)`（`Rational`） | `[1 % 2,3 % 2,5 % 2,7 % 2]`、`[0 % 1,1 % 3,2 % 3,1 % 1]`、`-3` | I7 |
| `readFloat` の `"1.25e-1xyz"`、`" 12"`、`"-1"`、`".5"`、`"1."`（`Rational`） | `[(1 % 8,"xyz")]`、`[(12 % 1,"")]`、`[]`、`[]`、`[(1 % 1,".")]` | I7 |
| `readFloat` の `"NaN"`、`"1e400"`（`Double`）、`"0x1F"`（`Rational`） | `[]`、`[(Infinity,"")]`、`[(31 % 1,"")]` | I7 |
| `readSigned readFloat` の `"-1.5e2 z"`、`"(-1.5)"`、`"-(1.5)"`、`"+1"`（`Rational`） | `[((-150) % 1," z")]`、`[((-3) % 2,"")]`、`[]`、`[]` | I7 |
| `1 % 0`、`1 / 0`、`recip 0`、`0 ^^ (-1)`（`Rational`） | 例外 `Ratio has zero denominator` | I8 |
| `fst (1, 1 % 0 :: Rational)` | `1` | I8 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin、x86_64-unknown-linux-gnu、wasm32-wasip1 で期待のとおりになる。
- A2: 固定のシード値から作った分数の組で、`+`、`-`、`*`、`/`、`compare`、`round`、`floor` の結果が GHC と一致する。分子と分母は、30 ビットと 60 ビットを各 200 組、500 ビットを 40 組とし、分母が `1` の組と、分母に共通の因数がある組を含める。
- A3: 固定のシード値から作った 1000 個の有限の `Double` と 1000 個の有限の `Float` で、`fromRational (toRational x)` が `x` と等しい。
- A4: golem の `Golem/Length.hs` と `Golem/Length/Decimal.hs` を写したプログラムが、全ての単位で、`0.01` から `10.00` までの `0.01` 刻みの長さで、GHC と同じ `sp` と文字列を返す。
- A5: 既存の Haskell の試験が通る。
- A6: 次の時間を `docs/benchmarks/` に記録する。30 ビットの分数の `+` と `*` の 10 万回、500 ビットの分数の `+` の 1000 回、`2^4096` に近い分子と分母を持つ分数の `+` の 10 回、`Double` の `floor` の 100 万回である。30 ビットの `+` と `*` は、GHC の手順（分母を掛けてから一度だけ約分する）で書いた同じプログラムの 1.1 倍以下とする（仮の値）。500 ビットと `2^4096` の `+` は、同じ比較で 1 倍以下とする。30 ビットの `+` と `*` は、変更の前の `Double` の別名の版との比も記録する。この比には合否を付けない。

## テスト設計

`languages/haskell/tests/adr0188.rs` に次の試験を置く。
ネイティブと wasm の両方で動かす。

- `adr0188_i1_ratios_are_reduced`
- `adr0188_i2_arithmetic_matches_ghc`
- `adr0188_i2_ratio_int_overflow_matches_ghc`: 四則、比較、`round`、`ceiling`、`floor` を、`maxBound` と `minBound` の近くの値で比べる。
- `adr0188_i3_real_frac_matches_ghc`
- `adr0188_i4_conversions_round_once`
- `adr0188_i5_real_to_frac_keeps_special_values`
- `adr0188_i6_fractional_literals_are_exact`
- `adr0188_i7_show_read_enum_and_read_float`
- `adr0188_i8_zero_denominator_throws_when_used`

I1 は、構築子が見えないので、`numerator` と `denominator` の結果を、GHC の値と比べて確かめる。
I5 と I6 は、型の決まる場所と、型クラスの多相関数の中の、両方で確かめる。
期待する値は、GHC の出力から作り、版を試験のファイルに記す。

## トレードオフ

### 計算の手順

GHC と同じ手順で約分すれば、実装は `reduce` の一つで済む。
しかし、`+` の `gcd` の回数が 2 倍になり、golem の式の評価器が扱う大きさでは語の数が 4 倍になる。
途中の値も大きくなる。
値は同じなので、Knuth の手順を採る。

約分を遅らせ、比較や表示のときにまとめて行う案は、採らない。
分子と分母が計算のたびに伸び、`numerator` と `==` の結果のために約分が要る。

### 小さな分数の速さ

`Double` の別名をやめるので、`Rational` を使うプログラムは遅くなる。
分数 1 個ごとに箱を作り、四則のたびに `gcd` を計算する。
どれだけ遅いかは計っていない。
分子と分母が `Int` に収まる専用の構築子を足せば速くできるが、場合分けが増える。
A6 の結果を見て、別の ADR で決める。

### `realToFrac`

GHC の `-O0` と同じ値にするなら、`fromRational (toRational x)` だけで済む。
しかし、NaN が `Infinity` に、`-0.0` が `0.0` に変わる。
GHC も `-O1` では値を保つので（emet の `tett23/emet ADR 0146` の調査の 7）、プログラムはこの変化を当てにできない。
golem の `realToFrac` は、`Rational` と C の浮動小数点数からの変換だけなので、どちらでも結果は変わらない。

### 分け方

`RealFrac` だけを先に足せば、`Double` の `floor` などは早く使える。
しかし、`RealFrac` は `Fractional` と `Real` の下にあり、この二つの型が `Rational` を含む。
先に `Double` の別名のまま作ると、型クラスを二度変えることになるので、同時に行う。

### emet への影響

emet は、`Rational` を使う Haskell の関数を、今は `Double` の関数として見る（`tett23/emet ADR 0146` の「Haskell の境界」）。
採択済みの `tett23/emet ADR 0153` は、Haskell の型を emet の型と別の型として扱い、境界で値を変換しない。
その実装の後は、`Ratio Integer` も Haskell の型の一つとして、受け取って Haskell の関数に渡せる。
emet の `Rat` と行き来する関数は、この ADR では足さない。

### ビルドできなくなるプログラム

`Rational` を `Double` として使っていたプログラムは、`fromRational` か `realToFrac` を書かないとビルドできなくなる。
利用者が書いた `Fractional` と `Real` のインスタンスも、型が変わる。
どちらも、GHC で動くプログラムには影響しない。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0169](0169-make-haskell-float-binary32.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- [ADR 0175](0175-make-haskell-integer-exact.md)
- [ADR 0176](0176-split-thunks-only-on-captured-children.md)
- [ADR 0181](0181-match-ghc-floating-point-functions.md)
- [ADR 0184](0184-call-c-functions-from-haskell.md)（提案中）
- [ADR 0185](0185-remove-the-4096-bit-limit-of-exact-integers.md)
- `tett23/emet ADR 0146`
- GHC 9.14.1: `libraries/ghc-internal/src/GHC/Internal/Real.hs`、`Float.hs`、`Numeric.hs`
- Donald E. Knuth, The Art of Computer Programming, Volume 2, 4.5.1（分数の計算）
- [Haskell 2010 Language Report, 6.4 Numbers](https://www.haskell.org/onlinereport/haskell2010/haskellch6.html)
