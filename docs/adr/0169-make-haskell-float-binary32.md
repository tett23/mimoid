# ADR 0169: Haskell の `Float` を、`Double` の別名から binary32 の独立した型にする

Status: superseded [{"part":"演算とインスタンスのうち、`Read` が `Double` の読み取りの結果を丸める部分と、`RealFloat` の三つのほかのメソッドを加えない部分、および実装しないことのうち、`Double` の関数の精度と `Read` の丸めの改善","by":["docs/adr/0181-match-ghc-floating-point-functions.md"],"kind":"replace"},{"part":"`Rational` を `Double` の別名のままとする決定、型が決まらない小数の定数の決まり、`round` を関数とする型、`RealFloat` の上位のクラスを `Real` とする部分、および実装しないことのうち `RealFrac` と `truncate` などを加えない部分","by":["docs/adr/0188-make-haskell-rational-exact.md"],"kind":"replace"}]

## 文脈

mimoid の Haskell の `Prelude` は、`Float` を `Double` の別名として定義する。
Haskell 2010 Report は、二つを別の型とし、`Float` は IEEE の単精度に相当することが望ましいとする。
今の mimoid では、`Float` の計算が倍精度で行われ、GHC と違う結果になる。
`Float` と `Double` に別々のインスタンスを書くプログラムも、同じ型への重複になる。

Emet は、binary32 の `Float` と binary64 の `Double` を別の型として加える（`tett23/emet ADR 0146`、提案中）。
Emet は、Haskell のモジュールの型を `HaskellInterface` から読む。
別名は読む前に展開されるので、Emet は Haskell の `Float` を自分の `Float` に対応させられない。

この ADR は、Haskell の `Float` を binary32 の独立した型にする。

## 調査した事項

調査は 2026-12-22 に、mimoid `68d88ab` のコードを読んで行った。
mimoid のビルドと実行はしていない。

1. `languages/haskell/lib/Prelude.hs` は、22 行で `type Float = Double`、24 行で `type Rational = Double` と定義する。
2. 型の別名は、型を読むときに右辺へ展開される（`languages/haskell/src/infer.rs:865-876`）。
3. 数のリテラルは、`Int` と `Double` では直接の値になり、ほかの型では `fromInteger` か `fromRational` の呼び出しになる（`languages/haskell/src/infer.rs:4400-4410`、`languages/haskell/src/lower.rs:2565-2592`）。
4. `Double` の `Eq`、`Ord`、`Num`、`Fractional`、`Real`、`Floating`、`Read`、`Show` のインスタンスは、`Prelude.hs` にある（452-512、621 行）。`round` は `Double -> Int` の関数で、`truncate`、`floor`、`ceiling` は無い。
5. `realToFrac x` は `fromRational (toRational x)` である（1058-1059 行）。
6. `PrimOp::FRound32` は、binary64 の値を binary32 に丸めて binary64 に戻す。aarch64、x86_64、wasm に実装がある（`crates/mimoid-native/src/aarch64.rs:5924-5929`、`crates/mimoid-native/src/x86_64.rs:6162-6167`、`crates/mimoid-wasm/src/wasm/codegen.rs:555-575`）。Haskell のフロントエンドは、これを使う組み込みの名前を持たない（`languages/haskell/src/lower.rs:1415-1424`）。
7. binary32 の四則と平方根を binary64 で計算し、最後に binary32 へ丸めた値は、直接計算した値と一致した。C のプログラムで乱数の 3 億組を比べ、不一致は 0 件だった。
8. 整数の `9007199791611905` は、binary32 に直接変換すると `9007200328482816`、binary64 を経由すると `9007199254740992` になった。
9. 数のリテラルのパターンは、`Int` と `Double` では直接の値と比べ、ほかの型では `fromInteger` か `fromRational` の結果と比べる（`languages/haskell/src/lower.rs:3585-3605,4063-4075`）。
10. `isNaN`、`isInfinite`、`isNegativeZero` は、`Double -> Bool` の関数である（`languages/haskell/lib/Prelude.hs:1226,1229,1232`）。
11. `1 + 2^-24 + 2^-60` は、binary64 に丸めると `1 + 2^-24` になり、それを binary32 に丸めると `1.0` になる。正確な値を binary32 に一度だけ丸めると `1 + 2^-23` である。
12. GHC で `show (16777216 + 1 :: Float)` は `1.6777216e7`、`realToFrac (0.1 :: Float) :: Double` は `0.10000000149011612` になった。

## 実装すること

### 型と表現

`Prelude.hs` の `type Float = Double` を `data Float` に変える。
`HaskellInterface` には `Prelude.Float` として現れる。

`Float` の値は、binary32 で表せる binary64 の値とし、`Double` と同じ `Float64` と箱で表す。
新しい値型と `PrimOp` は加えない。

### 演算とインスタンス

`Double` を `Float` に丸める組み込み `prim'doubleToFloat` を、`PrimOp::FRound32` として加える。
値を変えずに型だけを変える `prim'floatToDouble` も加える。

`Float` に、`Double` と同じクラスのインスタンスを作る。

- `Num` と `Fractional` の演算と `sqrt` は、`Double` の演算の結果を丸める。
- `fromInteger` は、`Double` を経由した二重の丸めを避け、整数から一度だけ丸める。
- `Eq` と `Ord` は、`Double` の比較をそのまま使う。
- `sqrt` を除く `Floating` の関数は、`Double` の関数の結果を丸める。
- `Show` は、binary32 として読み戻せる最短の桁を、GHC の `floatToDigits` と同じ手順で選ぶ。
- `Read` は、`Double` の読み取りの結果を丸める。丸めが二度になるので、最も近い値から外れることがある。

`round` の型を `Real a => a -> Int` に変え、`Float` にも使えるようにする。
ちょうど半分の値を偶数へ丸める今の決まりは変えない。

型クラス `RealFloat` を加え、`isNaN`、`isInfinite`、`isNegativeZero` をそのメソッドにする。
上位のクラスは `Real` と `Floating` とし、インスタンスは `Float` と `Double` に作る。
Haskell 2010 の `RealFloat` のほかのメソッドは加えない。

### リテラル

`LitTy` に `Float` を加える。
型が `Float` に決まるリテラルは、書かれた十進の値を binary32 へ一度だけ丸めた値にする。
型が `Float` に決まる数のリテラルのパターンも、同じ値と `==` で比べる。
そのため、`f 0.1 = 1` は `f (0.1 :: Float)` に一致する。

`Fractional a =>` の関数の中の、型が決まらない小数のリテラルは、今と同じく `Double` の値を `fromRational` に渡す。
その関数を `Float` で使うと、binary64 と binary32 で二度丸める。
`1 + 2^-24 + 2^-60` の十進の表記は、この経路では `1.0` になり、`Float` のリテラルとして書くと `1 + 2^-23` になる。
`Rational` が `Double` の別名である間は、この差を残す。

## 実装しないこと

- `Rational` を正確な有理数にすること。`Double` の別名のままとする。
- 型クラス `RealFrac`、`RealFloat` の上の三つのほかのメソッド、関数 `truncate`、`floor`、`ceiling` の追加。
- 数の既定の型の変更。今と同じく `Int`、次に `Double` とする。
- `Double` の `exp` や `sin` の精度と、`Double` の `Read` の丸めの改善。
- `Float#` を使う計算。

## 不変条件

- I1: `Float` の四則、`sqrt`、`fromInteger` と、型が `Float` に決まるリテラルとリテラルのパターンの有限の値は、正確な値を最近接偶数で binary32 に一度だけ丸めた値である。`Fractional a =>` を通る小数のリテラルと `Read` は含まない。
- I2: `Float` の `show` は、GHC の `Float` の `show` と同じ文字列を返す。
- I3: `realToFrac` は、`Float` から `Double` では値を変えず、`Double` から `Float` では一度だけ丸める。
- I4: `HaskellInterface` は、`Float` と書いた型を `Prelude.Float`、`Double` と書いた型を `Prelude.Double` として示す。
- I5: `Float` を使わないプログラムは、この ADR の前と同じ結果を返す。
- I6: `round` は、`Float` と `Double` の、結果が `Int` に入る有限の値を最も近い整数に丸め、ちょうど半分の値を偶数に丸める。
- I7: `isNaN`、`isInfinite`、`isNegativeZero` は、`Float` と `Double` の全ての値で、GHC と同じ結果を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `16777216 + 1 :: Float` の `show` | `1.6777216e7` | I1, I2 |
| `fromIntegral (9007199791611905 :: Int) :: Float` | `9007200328482816` と等しい | I1 |
| `0.1 :: Float` の `show` | `0.1` | I2 |
| `realToFrac (0.1 :: Float) :: Double` の `show` | `0.10000000149011612` | I3 |
| `1 / 0 :: Float`、`0 / 0 :: Float` の `show` | `Infinity`、`NaN` | I1, I2 |
| `f :: Float -> Double` を公開するモジュールの型 | `Prelude.Float -> Prelude.Double` | I4 |
| `class C a` に `instance C Float` と `instance C Double` を書く | 検査に成功 | I4 |
| `round (2.5 :: Double)` と `round (2.5 :: Float)` | どちらも `2` | I5, I6 |
| `round (3.5 :: Float)` と `round (-2.5 :: Float)` | `4` と `-2` | I6 |
| `f 0.1 = 1; f _ = 0` を `f (0.1 :: Float)` で呼ぶ（`f :: Float -> Int`） | `1` | I1 |
| `1 + 2^-24 + 2^-60` の十進の表記を `Float` のリテラルに書く | `1 + 2^-23` と等しい | I1 |
| `isNaN`、`isInfinite`、`isNegativeZero` を、`Float` の NaN、無限大、`-0.0`、`1.0` に使う | 当てはまる値だけ `True` | I7 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0169.rs` が I1 から I7 を、aarch64-apple-darwin のネイティブと wasm32-wasip1 で確かめる。
- A2: 既存の Haskell の試験と、公式テストの一覧 `languages/haskell/official-tests.tsv` の成功の件数が減らない。
- A3: `docs/specifications.md` に、`Float` の表現と `Rational` の扱いを書く。

## テスト設計

`languages/haskell/tests/adr0169.rs` に次の試験を置く。

- `adr0169_i1_float_operations_round_once`
- `adr0169_i2_show_matches_ghc`
- `adr0169_i3_real_to_frac`
- `adr0169_i4_interface_distinguishes_float_and_double`
- `adr0169_i5_programs_without_float_are_unchanged`
- `adr0169_i6_round_half_to_even`
- `adr0169_i7_classify_float_and_double`

期待する値は、GHC で計算した値を定数で書く。

## トレードオフ

`Float` を `Double` の別名のままにすれば、mimoid の変更は要らない。
しかし、結果が GHC と違うままで、Emet は `Float` の関数を `Double` の関数として見せることになる。

binary32 の値型と命令を加える案は、`FRound32` の丸めが要らず、配列などでメモリも減らせる。
一方で、全てのバックエンドと `mcore-ir` の形式の変更が要る。
binary64 で計算して丸める方法でも同じ結果になるので、この ADR では加えない。

`Float` と `Double` を混ぜていたプログラムは、別名でなくなると型の誤りになる。
GHC も、型の変換を書かずに二つを混ぜたプログラムを拒む。
一方で、GHC が `Float` でも受けいれるのに、mimoid の `Prelude` が `Double` だけに定義している関数は、このままでは今まで通ったプログラムを拒む原因になる。
`round`、`isNaN`、`isInfinite`、`isNegativeZero` がこれに当たるので、`Float` でも使えるようにする。

`round` の制約を `Real a` とするので、GHC が拒む `round (1 :: Int)` も受けいれる。
正しい制約の `RealFrac` は、ほかのメソッドとともに別の ADR で加える。

## 参考文献

- [ADR 0020](0020-float64-bitwise-and-string-primops.md)
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md)
- `tett23/emet ADR 0146`（提案中、`docs/adr/0146-add-float-and-double-types.md`）
- Haskell 2010 Language Report, 6.4 Numbers. <https://www.haskell.org/onlinereport/haskell2010/haskellch6.html>
