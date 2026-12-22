# ADR 0175: Haskell の `Integer` と `Natural` を `Int` から独立させ、正確な整数で計算する

Status: superseded-pending [{"part":"除算と `show` の手順、`2^4096` での停止、`2^4096` 以上の定数を誤りにすること、`shiftR` が `4096` 以上の量で `0` か `-1` を返すこと","by":["docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"],"kind":"replace"},{"part":"`round` を `Double -> b` の関数とする型と、`toRational` を `Double` にする決まり（値の決まりは変えない）","by":["docs/adr/0188-make-haskell-rational-exact.md"],"kind":"replace"},{"part":"除数が `0`、負の量のシフトと負の位置、`Natural` が負になる失敗を `ErrorCall` で投げる部分（文面と条件は変えない）","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"replace"}]

## 文脈

mimoid の Haskell は、`Integer` を 64 ビットの `Int` の別名として定義する。
そのため、`2 ^ 64 :: Integer` は `0` になり、`product [1..21]` は負の数になる。
検査とビルドは成功するので、利用者は誤りに気づけない。

型を書いていない整数も、この誤りの影響を受ける。
Haskell は、型の決まらない整数の式を `Integer` とみなす（defaulting）が、mimoid は `Int` にする。

mimoid で動かしたい peg-hs と golem は、`Integer` があふれないことに頼る。
peg-hs は文字の番号の範囲を、golem は寸法と分数を、`Integer` で計算する。

この ADR は、`Integer` を独立した型にし、mimoid が Koka のために持つ正確な整数で計算する。
`Natural` は、その `Integer` を包む型にする。

[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)は、`Word8` などの固定幅の型を `Int` から分け、`Integer` を別の ADR に残した。
この ADR は、次の三つの ADR の後に実装する。

| ADR | この ADR が使うもの |
| --- | --- |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | 固定幅の型、`Bits` の型クラス、`Enum` のメソッド、`read`、広げた `round` の型 |
| [ADR 0170](0170-report-numeric-failures.md) | 上限の超過の止めかたと、実行しない計算を先に動かさない決まり |
| [ADR 0172](0172-fix-koka-exact-integer-edges.md) | 範囲の端でも正しい除算と、`Double` への変換の手順 |

[ADR 0169](0169-make-haskell-float-binary32.md)の `Float` とは、どちらを先に実装してもよい。
`Float` に関わる部分は、後に実装する変更に含める。

## 調査した事項

調査は 2026-12-22 に行った。
行番号は mimoid `d1692b9` のものである。
mimoid の結果は、`3f28ecf` のリリースビルドで、aarch64-apple-darwin のネイティブを動かして得た。
GHC の結果は 9.14.1 のものである。

### 値の違い

次の結果は、既定の最適化と `--no-opt` で同じだった。

| 式 | GHC | mimoid |
| --- | --- | --- |
| `2 ^ 63`、`2 ^ 64`（`Integer`） | `9223372036854775808`、`18446744073709551616` | `-9223372036854775808`、`0` |
| `product [1..21]`（`Integer`） | `51090942171709440000` | `-4249290049419214848` |
| `toInteger (maxBound :: Int) + 1` | `9223372036854775808` | `-9223372036854775808` |
| `2^70` を `2^60` で `div` | `1024` | `0` |
| `gcd (2^70) (6^30)` | `1073741824` | `8138741398091333632` |
| `read "123456789012345678901234567890" :: Integer` | その値 | `-4362896299872285998` |
| `fromInteger (2^64) :: Double` | `1.8446744073709552e19` | `0.0` |
| 型を書かない `2 ^ 64`、`9223372036854775807 + 1` | `18446744073709551616`、`9223372036854775808` | `0`、`-9223372036854775808` |
| `shiftL 1 70`、`popCount (-1)`（`Integer`） | `1180591620717411303424`、`-1` | `0`、`64` |
| `2 ^ 64 :: Natural` | `18446744073709551616` | `0` |

次のプログラムは、ビルドできない。

| プログラム | 誤り |
| --- | --- |
| `12345678901234567890 :: Integer` | `bad integer literal` |
| `Int` と `Integer` に別々のインスタンスを書く | `duplicate instance` |
| `lcm`、`truncate`、`Data.Ratio` を使う | 関数やモジュールが無い |

### 原因

別名は `languages/haskell/lib/Prelude.hs:21` にある。
型の別名は、型を読むときに右辺へ展開される（`languages/haskell/src/infer.rs:865-876`）。
展開の後は、どの式が `Integer` だったかを知る方法が無い。
`Natural` は、`Int` を包む `newtype` である（`languages/haskell/lib/Numeric/Natural.hs:8`）。

別名を前提にする箇所は、ほかに次のとおりである。

| 箇所 | 今の動作 |
| --- | --- |
| `infer.rs:1156-1186` | defaulting の候補は `Prelude.Int`、`Prelude.Double` の順である |
| `lower.rs:1142-1155`、`1325-1337` | 整数の定数を `i64` で持つ |
| `lower.rs:2580`、`3594`、`4065` | 定数を `fromInteger` に渡すとき、生の 64 ビット整数を渡す |
| `Prelude.hs:409`、`421` | `Int` の `fromInteger` と `toInteger` は、引数をそのまま返す |
| `Prelude.hs:470` | `Double` の `fromInteger` は、`Int` の変換を使う |
| `Prelude.hs:1069` | `fromIntegral` は、`fromInteger` と `toInteger` を続けて呼ぶ |
| `Prelude.hs:1187-1188` | `x ^ n` は、`x` を `n` 回掛ける。負の `n` では終わらない（コードを読んだだけ） |
| `Prelude.hs:1198-1220` | 列挙は、`fromEnum` で `Int` にしてから増やす |
| `Numeric.hs:9` | `showHex` は、`toInteger` の結果を `Int` として扱う |

### 正確な整数

mimoid の中間表現は、正確な整数（`SmallInt`）を持つ。
63 ビットに入る値は即値 `(n << 1) | 1`、入らない値はヒープの値（`TAG_BIGINT`）で表す（[仕様](../specifications.md) 86 行）。

バックエンドが計算するのは、`Add`、`Sub`、`Mul`、`Neg` と比較である。
除算、文字列への変換、冪、`Double` との変換は、Koka のフロントエンドがこれらを組み合わせて作る（`languages/koka/src/exact.rs`）。
この組み合わせは範囲の端で誤りを持ち、[ADR 0172](0172-fix-koka-exact-integer-edges.md)が直す。

正確な整数の絶対値は、`2^4096` 未満に限られる。
上限は、計算の結果をまとめる関数が、64 語を超えるかどうかで調べる（`crates/mimoid-native/src/aarch64.rs:4181`、`crates/mimoid-wasm/src/wasm_embed.rs:1306`）。
計算に使う領域も、この上限に合わせた固定の大きさで、aarch64 ではスタックに置く。
GHC の `Integer` に、このような上限は無い。
`2 ^ 5000` は、1506 桁の値になる。

### 速さの目安

Haskell のフロントエンドは正確な整数を扱えないので、Koka の同じ形のループで比べた。
`n` と合計を持つ 3 億回の末尾再帰で、ビルドは既存の `mimoid-koka` のリリース版（2026-12-18）である。
機械の負荷が高かったので、ユーザー時間だけを示す。

| 型 | ユーザー時間 |
| --- | --- |
| `int`（正確な整数、値は全て即値） | 1.10 秒、1.03 秒 |
| `int64`（生の 64 ビット） | 0.99 秒 |

Haskell では、サンクや辞書の扱いが加わるので、同じ比になるとは限らない。

### peg-hs と golem での使用

`packages/` と `modules/` の `.hs` を検索した。
試験のファイルは含み、生成した `Embedded.hs` は除く。

| 名前 | peg-hs のファイル数 | golem のファイル数 |
| --- | --- | --- |
| `Integer` | 6 | 183 |
| `Natural` | 1 | 25 |
| `toInteger` | 3 | 126 |
| `fromIntegral` | 15 | 226 |
| `Rational` | 0 | 154 |
| `truncate`、`round`、`floor`、`ceiling`、`properFraction` | 5 | 165 |

あふれないことに頼る箇所の例は、次のとおりである。

- peg-hs の `validHex`（`packages/peg-grammar/src/Peg/Grammar/SelfHostedSupport.hs:57-58`）は、16 進の桁を `Integer` に畳み込み、`0x10FFFF` 以下かを調べる。この式に `10000000000000041` を渡すと、GHC は `False`、mimoid は `True` を返した。
- golem の `Sp` は、長さを `Integer` で持つ（`modules/golem-length/src/Golem/Length.hs:31`）。
- golem の `isqrt` は、`shiftL` と `div` と `integerLog2` で、整数の平方根を求める（`modules/golem-numerals/src/Golem/Numerals/Number.hs:88-97`）。

`GHC.Num.Integer` を直接 import するのは、golem の 2 つのモジュールで、使う名前は `integerLog2` だけである。
import をたどると、golem の `src`、`app`、`shared` の 368 モジュールのうち 72 が、この二つに届く（二つを含む）。

golem は、`2^4096` 以上の値も使う。
式の評価器は、数の上限を `intLimit = 2 ^ 4096` という値で持ち、計算の結果と比べる（`modules/golem-eval/src/Golem/Eval/Expr.hs:109-114`）。
冪は、`(底のビット数 - 1) * 指数` が 4096 未満なら計算してから、上限と比べる（同 368-372 行）。
`3 ^ 4095` は 6491 ビットである。

## 実装すること

### 型と表現

`Prelude` の `type Integer = Int` を、構築子を公開しない独立した型 `data Integer` に変える。
`HaskellInterface` には、`Prelude.Integer` として現れる。

`Integer` の値は、いつも mimoid の正確な整数で表す。
即値になる値は、必ず即値にする。
`Int` の値は、今と同じ生の 64 ビットである。
二つの表現は、`toInteger`、`fromInteger`、`fromIntegral` だけで移り変わる。

`Natural` は、`newtype Natural = Natural Integer` に変える。
これは、[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) が決めた `newtype Natural = Natural Int` を置き換える。
結果が負になる計算は、今と同じく例外にする。
文面は GHC に合わせ、`arithmetic underflow` とする。
ただし、`toEnum` に負の値を渡すと `toEnum: unexpected negative Int`、`read "-1"` は `Prelude.read: no parse` になる。

### 演算の置き場所

`exact.rs` のうち、Koka に固有でない部分を `languages/common/src/exact.rs` に移す。
移すのは、定数、生の整数から正確な整数への変換、加減乗、符号の反転、比較である。
正確な整数から生の整数への変換（`untag`）は移さない。
Koka の `untag` は、64 ビットに入らない値を範囲の端の値にし（`languages/koka/src/exact.rs:110-132`）、Haskell の折り返しと違うためである。
Koka の `int` の動作と生成するコードは変えない。

Haskell のフロントエンドは、これらを `prim'addInteger` などの名前の組み込みとして使う。
残りの演算は、`Prelude.hs` に Haskell で書く。
Koka の除算は Koka のリストの構築子を使うので、そのままでは移せないためである。

### 演算

結果は GHC に合わせる。

| 演算 | 計算 |
| --- | --- |
| `+`、`-`、`*`、`negate`、`abs`、`signum`、比較 | 値が即値で結果も即値に入るなら 64 ビットの命令、ほかは正確な計算 |
| `quot`、`rem`、`div`、`mod`、`quotRem`、`divMod` | 両方が即値なら 64 ビットの命令。ほかは、絶対値を [ADR 0172](0172-fix-koka-exact-integer-edges.md) の「除算」の手順で割り、符号を合わせる。`-2^62` を `-1` で割った商は即値に入らないので、64 ビットの命令の結果も、即値に入るかを調べてから正確な整数にする |
| `gcd`、`lcm` | ユークリッドの互除法。`lcm` は、先に `gcd` で割ってから掛ける。`Integral` の全ての型で使えるようにする。`Int` の `minBound` を渡した `gcd` は GHC でも最適化で値が変わるので、GHC とは合わせない |
| `x ^ n` | 下の手順の繰り返しの 2 乗。負の `n` は例外 `Negative exponent` |
| `show` | `10^18` ずつ割り、桁を並べる |
| `read` | 桁を `10^18` ごとにまとめて読む。受けいれる書き方は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の「`read`」と同じ。折り返さない |

除数が `0` のときは、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の `Int` と同じ `divide by zero` の例外にする。

`x ^ n` は、GHC と同じ順で掛ける。
`Double` では、掛ける順で最後の桁が変わるためである。

```haskell
x ^ n
  | n < 0 = error "Negative exponent"
  | n == 0 = 1
  | otherwise = pow x n

pow x n
  | even n = pow (x * x) (n `quot` 2)
  | n == 1 = x
  | otherwise = powAcc (x * x) (n `quot` 2) x

powAcc x n acc
  | even n = powAcc (x * x) (n `quot` 2) acc
  | n == 1 = x * acc
  | otherwise = powAcc (x * x) (n `quot` 2) (x * acc)
```

この手順は、最後の桁を掛けた後に余分な 2 乗をしない。
そのため、結果が上限の内なら、途中の値も上限の内である。

この変更は、全ての型の `^` に効く。
`Int` の値は変わらないが、`Double` の値は最後の桁が変わることがある。
`1.1 ^ 7` は、今の `1.9487171000000014` から、GHC と同じ `1.9487171000000012` になる。

`Numeric.showHex` は、引数の型の `quotRem` で桁を求める（[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)）ので、大きな `Integer` も書ける。

### 上限の超過

結果の絶対値が `2^4096` 以上になる計算は、実行を止める。
止めかたは、[ADR 0170](0170-report-numeric-failures.md)の「上限の超過の報告」のとおりである。
実行形式は、`mimoid: runtime error 6: numeric overflow` を書き、終了コード `70` で終わる。
この失敗は、Haskell の例外ではないので、`catch` では捕まえられない。

使わない値の計算では止めない。
フロントエンドとバックエンドの両方で、使うと決まる前の計算を避ける。

- フロントエンドは、`is_pure_scalar_primop`（`languages/haskell/src/lower.rs:999-1022`）が真の命令を、サンクにせずに先に実行することがある。この関数は `PrimOp::Add`、`Sub`、`Mul` を真とするので、`Integer` の加減乗と除算の組み込みは、この判定の対象から外す。必ず使うと分からない計算は、サンクで包む。
- バックエンドは、[ADR 0170](0170-report-numeric-failures.md) の「実行しない式の計算をしない」に従う。

上限のために GHC と違う結果になることを、[仕様](../specifications.md)に書く。
上限を上げるかは、別の ADR で決める（「実装しないこと」）。

### 定数

整数の定数は、型が決まるまで、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の `IntConst` で書かれた桁のまま持つ。
基数と符号によらず、決まった型に応じて次の値にする。

| 決まった型 | 値 |
| --- | --- |
| `Integer` | 正確な整数の定数（`BigIntLit`）。63 ビットに入れば即値になる |
| `Int` と固定幅の型 | 型の幅で折り返した値。桁数に上限は無い |
| `Double`、`Float` | 書かれた値に最も近い値。64 ビットの整数も `Double` も途中で通さない |
| コンパイル時に決まらない型、`Natural`、利用者が定義した型 | 正確な整数の定数を `fromInteger` に渡す |

この表は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の「定数」の表と、その後の `2^64` 以上の定数の扱いを置き換える。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) は、`Int` と、コンパイル時に決まらない型で、`2^63` 以上の 10 進の定数をビルドの誤りにする。
これは、`Integer` を `Int` と区別できない間の決まりなので、この ADR で無くす。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の I5 のうち、ビルドの誤りを求める部分と、その試験 `adr0173_i5_large_decimal_int_literals_are_rejected` も置き換える。

正確な整数にする定数の絶対値が `2^4096` 以上なら、ビルドの誤りにする。
誤りの文面には、定数の位置と上限を書く。

定数のパターンも、同じ値と比べる。

### 型の決まらない整数

defaulting の候補を、Haskell 2010 と同じ `Integer`、`Double` の順にする。
`Int` は候補から外す。
`2 ^ 64` や `sum [1..n]` のように型を書いていない計算は、`Integer` で計算される。
`length` などで `Int` に決まる式は変わらない。

### 変換

`toInteger` は、値をそのまま正確な整数にする。
`Word` と `Word64` では、`2^63` 以上の値も正の値になる。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) が残した違いは、これで無くなる。

`fromInteger` は、次のとおりである。

| 変換先 | 結果 |
| --- | --- |
| `Int` と固定幅の型 | 下位の 64 ビットを取り、型の幅で折り返す |
| `Double` | 最も近い値。二つの値の真ん中なら偶数の側。絶対値が `2^1024 - 2^970` 以上なら、符号に合う無限大 |
| `Float` | 最も近い値。二つの値の真ん中なら偶数の側。`Double` を通さず、一度だけ丸める |
| `Natural` | 負の値は `arithmetic underflow` の例外 |

`fromInteger` は、上限の超過では止まらない。

下位の 64 ビットは、組み込み `prim'integerToIntWrap` で取る。
値 `x` を、次の順で調べる。

1. `x` が即値なら、その値を返す。
2. `x` が `-2^63` 以上 `2^64` 未満でなければ、`x` を、`x` を `2^64` で割った負でない剰余に置き換える。
3. `x` が `2^63` 以上なら、`2^64` を引く。
4. `-2^63` 以上 `2^63` 未満になった `x` を、`2^62` の足し引きで即値の範囲に移し、生の整数に直してから戻す。

`Word64` の値は、2 の除算を通らない。

逆に、`Word` と `Word64` の `toInteger` は、生の値が負なら `2^64` を足す。

`Double` への変換は、[ADR 0172](0172-fix-koka-exact-integer-edges.md) の「浮動小数点数への変換」と同じ手順で計算する。
この手順は、絶対値を `2^62` 未満の商に直し、割り切れなければ最下位の桁に印をつけてから、一度だけ丸める。
`Float` への変換は、同じ商を直接 `Float` に丸める。

`Integer` の `fromEnum` は、GHC と同じく `Int` に折り返す。
`Natural` の `fromEnum` は、`2^63` 以上の値で例外 `fromEnum: out of Int range` になる。

`fromIntegral` は、変換元と変換先の型がどちらも組み込みの数の型だと分かる場所では、`Integer` を作らずに直接変換する。
対象は、`Int`、固定幅の型、`Integer`、`Natural`、`Double`、`Float` である。
結果は、`fromInteger (toInteger x)` と同じにする。
型が分からない場所では、`fromInteger (toInteger x)` を計算する。

[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) が `Integral` と `Num` に加える内部のメソッド `integralToNum` と `fromWordBits` は、廃止する。
この二つは、`Integer` が 64 ビットの間、`Word64` の符号を失わないためのものである。
残すと、`fromWordBits` の既定の実装 `fromInteger` に、符号を失った値が渡る経路が残る。

`Integer` の `toRational` は、`fromInteger` と同じ規則で `Double` にする。
`Rational` は、まだ `Double` の別名だからである。
`Word` と `Word64` の `toRational` は、`toInteger` を通して同じ値にする。

### `round`

`round` の型は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の `Integral b => Double -> b` のままとする。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) は、丸めた整数の下位の 64 ビットを `fromInteger` に渡す。
そのままでは、`round (1e19 :: Double) :: Integer` が負の値になる。

そこで、丸めた整数を正確な `Integer` で作り、`fromInteger` に渡す。

- 絶対値が `2^62` 未満の値は、今と同じ手順で丸め、即値にする。
- ほかの有限の値は、小数の部分を持たないので、仮数に `2` の冪を掛けて作る。絶対値は `2^1024` 未満で、上限を超えない。
- 無限大は、符号に合わせて `2^1024` か `-2^1024`、NaN は `3 * 2^1023` とする。GHC の `Integer` への `round` と同じ値である。NaN の符号は見ない。

`Int` と固定幅の型の結果は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と変わらない。
無限大と NaN の下位の 64 ビットは、どちらも `0` である。
`Natural` では、負の値は `arithmetic underflow` の例外になる。

[ADR 0169](0169-make-haskell-float-binary32.md) の後は、`Float` を `Double` に直してから同じ手順を使う。
この変換は値を変えない。

### ビットの演算

`Integer` と `Natural` に、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の型クラス `Bits` のインスタンスを作る。
`FiniteBits` のインスタンスは作らない。
負の値は、上の桁に `1` が限りなく続く 2 の補数とみなす。

| 演算 | 結果 |
| --- | --- |
| `shiftL x n`、`shiftR x n` | `x * 2^n`、`x` を `2^n` で割って負の無限大の向きに丸めた値 |
| `.&.`、`.\|.`、`xor`、`testBit` など | 2 の補数の桁ごとの結果 |
| `complement x` | `-x - 1`。`Natural` では例外 `Bits.complement: Natural complement undefined` |
| `popCount x` | `x` が負なら `-(popCount (-x))` |
| `bitSizeMaybe x` | `Nothing` |

`shiftR` は、`n` が `4096` 以上なら、冪を作らずに `0` か `-1` を返す。
`shiftL` は、`x` が `0` なら `n` によらず `0` を返す。
`rotate`、`rotateL`、`rotateR` は、それぞれ `shift`、`shiftL`、`shiftR` と同じ結果を返す。

負の位置と量は、次のとおり扱う。

| 演算 | 結果 |
| --- | --- |
| `testBit x n` | `False` |
| `shiftL`、`shiftR`、`rotateL`、`rotateR` | 例外 `arithmetic overflow` |
| `bit`、`setBit`、`clearBit`、`complementBit` | 例外 `arithmetic overflow` |
| `shift x n`、`rotate x n` | `shiftR x (-n)` と同じ |

固定幅の型の `testBit` は、負の位置で例外になる（[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)）ので、その実装は使い回さない。
GHC の `bit`、`setBit`、`clearBit`、`complementBit` は、`heap overflow` の例外になる。
ここでは文面だけが GHC と違う。

### 列挙と、そのほかのインスタンス

`Enum` のメソッドは、`Int` を通さずに `Integer` で計算する。
`[a ..]` は、終わらない列になる。
`Natural` の `[a, b ..]` は、減るときは `0` で終わる。

`Natural` の `succ`、`pred`、`toEnum`、`fromEnum` は、「型と表現」と「変換」の例外のとおりにする。

`Integer` と `Natural` に、`Eq`、`Ord`、`Show`、`Read`、`Num`、`Real`、`Integral`、`Enum`、`Ix`、`Bits` のインスタンスを作る。

### `GHC.Num.Integer`

モジュール `GHC.Num.Integer` を足し、`Integer` と `integerLog2 :: Integer -> Word` を公開する。
`integerLog2` は、`1` 以上の値では 2 を底とする対数の切り捨て、`0` 以下の値では `0` を返す。

### 文書

[仕様](../specifications.md)の Haskell の節に、`Integer` と `Natural` の表現、上限、defaulting の順、大きな定数の扱いを書く。
[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) が書く「`Integer` は `Int` の別名」と、大きな定数の扱いの表は、書き換える。

## 実装しないこと

- `2^4096` の上限の変更。このため、golem の `intLimit = 2 ^ 4096` は、この ADR を実装しただけでは、実行時に失敗 `6` で止まる。上限を上げる ADR が、golem を動かす前に要る（「トレードオフ」）。
- `Rational` と `Data.Ratio`、`RealFrac` の型クラスと、そのメソッドのうち `truncate`、`floor`、`ceiling`、`properFraction`、`^^`。`round` は関数のまま、上の範囲だけを直す。`Rational` を正しい分数にするには、`Fractional` と `Real` の型を変える必要がある。この ADR の `Integer` を前提に、別の ADR で決める。
- バックエンドに、除算や文字列への変換の命令を足すこと。
- `ArithException` の型。[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) と同じく、例外は `ErrorCall` で投げる。
- `GHC.Num.Integer` の `integerLog2` 以外の関数と、`GHC.Num`、`GHC.Integer`。
- `Data.ByteString.Char8` の `readInteger` と、`Data.ByteString.Builder` の `integerDec`。
- `default` 宣言。
- emet の変更。「トレードオフ」に、必要な変更を書く。

## 型とデータ構造

```rust
// languages/haskell/src/infer.rs
pub enum LitTy {
    Int,
    /// 正確な整数。
    Integer,
    Double,
    // `Float` は ADR 0169 が加える。
    Fixed(FixedInt), // ADR 0173
    Dict(Dict),
}

// languages/haskell/src/lower.rs
enum NumLit {
    Int(IntConst), // ADR 0173
    Float(f64),
}

impl IntConst {
    /// 下位の 64 ビット。桁数によらない。
    fn wrapping_u64(&self) -> u64;
    /// `BigIntLit` の符号と、下の桁が先の絶対値。64 語を超えたら誤り。
    fn to_exact(&self) -> Result<(bool, Vec<u64>), String>;
}
```

```haskell
-- languages/haskell/lib/Prelude.hs
data Integer

prim'addInteger, prim'subInteger, prim'mulInteger :: Integer -> Integer -> Integer
prim'negInteger :: Integer -> Integer
prim'eqInteger, prim'ltInteger, prim'leInteger :: Integer -> Integer -> Bool
prim'integerIsSmall :: Integer -> Bool   -- 即値か
prim'integerSmallVal :: Integer -> Int   -- 即値の値
prim'intToInteger :: Int -> Integer
prim'integerToIntWrap :: Integer -> Int  -- 下位の 64 ビット
prim'integerToDouble :: Integer -> Double
prim'integerToFloat :: Integer -> Float  -- ADR 0169 の後

round :: Integral b => Double -> b       -- ADR 0173 と同じ型

-- languages/haskell/lib/Numeric/Natural.hs
newtype Natural = Natural Integer
```

## 不変条件

「上限の内」は、引数と結果の絶対値が、どれも `2^4096` 未満であることを指す。

- I1: `Integer` の `Num`、`Integral`、`Eq`、`Ord`、`Enum`、`Ix` の演算と、`^`、`gcd`、`lcm` は、上限の内で GHC と同じ値を返す。
- I2: `Integer` と `Natural` の `show`、`showsPrec`、`showHex`、`read` は、上限の内で GHC と同じ結果を返す。
- I3: `Integer` の値は、`-2^62` 以上 `2^62 - 1` 以下なら即値、ほかはヒープの値である。
- I4: 整数の定数とパターンは、桁数によらず、型に応じた GHC と同じ値になる。正確な整数にする `2^4096` 以上の定数は、ビルドの誤りになる。
- I5: 型の決まらない整数の式は、`Integer` で計算される。
- I6: 組み込みの数の型の `fromIntegral` と、`Double` から整数の型への `round` は、最適化しない GHC と同じ値を返す。NaN を `Integer` に丸めるときの符号は除く。直接の変換と、`fromInteger (toInteger x)` の結果は等しい。
- I7: `Integer` の `Bits` の演算は、上限の内で GHC と同じ値を返す。負の位置の例外は、文面だけが違うことがある。
- I8: 結果が上限を超える計算の値を使うと、[ADR 0170](0170-report-numeric-failures.md) の失敗 `6` で止まる。使わなければ止まらない。
- I9: `Natural` は、`0` 以上の値だけを持つ。結果が負になる計算は例外になる。
- I10: `Double` の `^` は、GHC と同じ順で掛けた値を返す。
- I11: 除数が `0` の除算と、負の指数の `^` は、例外になる。
- I12: `Integer` と `Int` は別の型である。別々のインスタンスを持て、変換せずに混ぜた式は型の誤りになる。`HaskellInterface` は、二つを別の名前で示す。
- I13: Koka の `int` を使うプログラムの結果は変わらない。

期待する値は、GHC 9.14.1 の `-O0` で確かめた。
ただし、上限の超過、ビルドの誤り、即値かどうか、負の位置の `bit` と `setBit` の行は、この ADR が決める結果である。
例外の文面は、`ErrorCall` の中身で比べる。
`t` は `2^64` である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `product [1..25] :: Integer` | `15511210043330985984000000` | I1 |
| `divMod (-t - 1) 10`、`quotRem (-t - 1) 10` | `(-1844674407370955162,3)`、`(-1844674407370955161,-7)` | I1 |
| `divMod (t + 1) (-10)` | `(-1844674407370955162,-3)` | I1 |
| `(6364136223846793005 ^ 2) mod 1000000007` | `250461885` | I1 |
| `quot (-2^62) (-1)`、`quot (-2^63) (-1)` | `4611686018427387904`、`9223372036854775808` | I1 |
| `gcd 0 0`、`gcd (-t) 6`、`lcm 0 t`、`lcm (-4) 6` | `0`、`2`、`0`、`12` | I1 |
| `0 ^ 0`、`2 ^ 4095 > 0` | `1`、`True` | I1 |
| `[t, t - 1 .. t - 3]` の長さ、`[t .. t - 1]` | `4`、`[]` | I1 |
| `index (t, t + 9) (t + 4)` | `4` | I1 |
| `showsPrec 7 (-t) ""`、`showHex (t * t) ""` | `(-18446744073709551616)`、`1` の後に `0` が 32 個 | I2 |
| `read "0x1F"`、`read "(-5)"`、`read "- 5"`、`reads "1e3"`（`Integer`） | `31`、`-5`、`-5`、`[]` | I2 |
| `2^62 - 1`、`2^62`、`-2^62`、`-2^62 - 1` | 即値、ヒープの値、即値、ヒープの値 | I3 |
| `2^62` を、`2 ^ 62`、定数、`fromInteger`、`read` で作り、`==` で比べる | 全て等しい | I3 |
| `18446744073709551621 :: Int`、`9223372036854775808 :: Int` | `5`、`-9223372036854775808` | I4 |
| `2^128 + 5` を 10 進で書いた `Int` の定数 | `5` | I4 |
| `f :: Num a => a`、`f = 14695981039346656037` を `Integer` で使う | `14695981039346656037` | I4 |
| `case t of { 18446744073709551616 -> "big"; _ -> "other" }` | `big` | I4 |
| `2^4096` を 10 進で書いた `Integer` の定数 | ビルドの誤り | I4 |
| 型を書かない `print (9223372036854775807 + 1)` | `9223372036854775808` | I5 |
| `fromInteger (-t - 3) :: Int`、`fromInteger (2^63) :: Int` | `-3`、`-9223372036854775808` | I6 |
| `fromIntegral (maxBound :: Word)` を `Integer`、`Double` にする | `18446744073709551615`、`1.8446744073709552e19` | I6 |
| `t + 2048`、`t + 2049`、`t + 6144` を `Double` にする | `1.8446744073709552e19`、`1.8446744073709556e19`、`1.844674407370956e19` | I6 |
| `2^1024 - 2^970 - 1`、`2^1024 - 2^970` を `Double` にする | `1.7976931348623157e308`、`Infinity` | I6 |
| `fromInteger (t + 5) :: Int`、`fromInteger (-t - 1) :: Int` | `5`、`-1` | I6 |
| `2^24 + 1` を `fromIntegral` で `Float` にする | `1.6777216e7` | I6 |
| `2^60 + 2^36 + 1` を `fromInteger` で `Float` にする | `1.1529216e18`（`Double` を通すと `1.1529215e18`） | I6 |
| `round (1e19 :: Double) :: Integer`、`round (-1e30 :: Double) :: Integer` | `10000000000000000000`、`-1000000000000000019884624838656` | I6 |
| `round 2.5`、`round 3.5`、`round (-2.5)`（`Integer`） | `2`、`4`、`-2` | I6 |
| `round (1 / 0 :: Double)` を `Integer`、`Int` にする | `2^1024`、`0` | I6 |
| `shiftR (-t) 64`、`shiftR (-1) 5000`、`shiftR t 5000` | `-1`、`-1`、`0` | I7 |
| `(-t - 1) .&. (t - 1)`、`(t + 5) .\|. (-8)`、`xor (t + 5) (-1)` | `18446744073709551615`、`-3`、`-18446744073709551622` | I7 |
| `popCount (t - 1)`、`popCount (-t)`、`testBit (-1) 5000` | `64`、`-1`、`True` | I7 |
| `testBit (5 :: Integer) (-1)`、`testBit (3 :: Natural) (-1)` | `False`、`False` | I7 |
| `rotate (4 :: Integer) (-1)`、`rotateL (4 :: Integer) 1` | `2`、`8` | I7 |
| `bit (-1) :: Integer`、`setBit (0 :: Integer) (-1)` | 例外 `arithmetic overflow`（GHC は `heap overflow`） | I7 |
| `integerLog2` に `0`、`-5`、`1`、`t - 1`、`t` を渡す | `0`、`0`、`0`、`63`、`64` | I1 |
| `2 ^ 4096`、`shiftL 1 4096`、`(2^4096 - 1) + 1` を表示する | 失敗 `6` | I8 |
| `fst (1, 2 ^ 5000)` | `1` | I8 |
| `x = 2 ^ 4000` のとき、選ばない `if` の枝に `x * x` を書く | 選んだ枝の値 | I8 |
| 同じ `x` で、0 回のループの中に `x * x` を書く | ループの始めの値 | I8 |
| `3 - 5`、`pred 0`、`fromInteger (-1)`（`Natural`） | 例外 `arithmetic underflow` | I9 |
| `toEnum (-1) :: Natural` | 例外 `toEnum: unexpected negative Int` | I9 |
| `fromEnum (t :: Natural)`、`fromEnum (t + 5 :: Integer)` | 例外 `fromEnum: out of Int range`、`5` | I6, I9 |
| `read "-1" :: Natural`、`round (-1 :: Double) :: Natural` | 例外 `Prelude.read: no parse`、`arithmetic underflow` | I6, I9 |
| `1.1 ^ 7`、`1.1 ^ 13`（`Double`） | `1.9487171000000012`、`3.452271214393103` | I10 |
| `div t 0`、`2 ^ (-1)` | 例外 `divide by zero`、`Negative exponent` | I11 |
| `instance C Int` と `instance C Integer` を書く | ビルドに成功 | I12 |
| `f :: Int -> Integer`、`f x = x` | 型の誤り | I12 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0175.rs` が、I3 を除く I1 から I12 と、I3 の行のうち値の `==` を、aarch64-apple-darwin のネイティブと wasm32-wasip1 で確かめる。I8 は x86_64 でも確かめる。
- A2: 固定のシード値から値の組を生成し、`+`、`-`、`*`、`quotRem`、`divMod`、`gcd`、`.&.`、`xor`、`shiftR` の結果を、GHC の結果と比べる。
  - 絶対値の長さは、0 ビットから 256 ビットまでを 400 組、257 ビットから 4095 ビットまでを 40 組とし、符号は正と負の両方を含める。結果が上限を超える組は除く。
  - GHC の結果は 16 進の定数として試験のプログラムに書き、`==` で比べる。大きな値の `show` と `showHex` は、1 ビットずつの除算を繰り返して遅いので、比べるために使わない。
  - `show` は、256 ビットまでの全ての組と、4095 ビットの正と負の 2 個だけで比べる。
  - 組の数は仮の値である。実装したときに試験の時間を計り、[予算](../budgets.md)の CI の合計 300 秒に収まるように、長い組の数を決める。
- A3: peg-hs の `validHex` を写したプログラムが、`10000000000000041` に `False`、`10FFFF` に `True`、`110000` に `False` を返す。
- A4: golem の `isqrt` を写したプログラムが、`0` から `1000` までと、`10^40`、`10^40 - 1` で、GHC と同じ値を返す。
- A5: 既存の Haskell と Koka の試験が通る。公式テストの一覧 `languages/haskell/official-tests.tsv` の成功の件数が減らない。変更の前に通っていた試験の一覧と比べ、defaulting の変更で通らなくなった試験があれば、GHC が同じプログラムを拒むことを確かめる。
- A6: 変更の前と後の、次の時間を `docs/benchmarks/` に記録する。peg-hs の生成したパーサーでの構文解析、CBOR の書き出し、型を書かない整数の 1 億回の加算のループ、同じループに `Int` と書いたもの、4000 ビットの値の `show`、4000 ビットの二つの値の `gcd` である。変更の前に正しく動かない最後の二つは、後の時間だけを記録する。

## テスト設計

`languages/haskell/tests/adr0175.rs` に次の試験を置く。

- `adr0175_i1_integer_operations_match_ghc`
- `adr0175_i1_generated_values_match_ghc`
- `adr0175_i2_show_read_and_show_hex`
- `adr0175_i3_equal_values_have_one_representation`
- `adr0175_i4_literals_and_patterns_of_any_size`
- `adr0175_i5_ambiguous_integers_default_to_integer`
- `adr0175_i6_conversions_match_ghc`
- `adr0175_i6_round_to_integer_keeps_large_values`
- `adr0175_i7_bits_use_infinite_twos_complement`
- `adr0175_i8_overflow_stops_only_when_used`
- `adr0175_i9_natural_never_goes_negative`
- `adr0175_i10_double_powers_multiply_in_ghc_order`
- `adr0175_i11_invalid_arguments_throw`
- `adr0175_i12_integer_and_int_are_distinct`

即値かどうかは、Haskell のプログラムからは見えない。
`languages/common/src/exact.rs` の単体試験 `adr0175_i3_values_are_immediate_exactly_when_they_fit` が、移した関数の結果を調べる。
Haskell の側では、同じ値を違う作り方で作り、`==` で比べる。
即値とヒープの値が混ざると、等しくならないためである。
I13 は、既存の Koka の試験で確かめる。

I6 は、直接の変換と、型クラスの多相関数を通した変換の、両方で同じ値になることを確かめる。

## トレードオフ

### 速さ

型を書いていない整数の計算は、遅くなる。
値が即値でも、即値かどうかの検査と、結果が入るかの検査が加わる。
「速さの目安」では差は小さかったが、mimoid の SIMD の最適化は、正確な整数を含む関数を対象から外す（`crates/mimoid-ir/src/mssa/simd.rs:58-63`）。
defaulting を `Int` のまま残せば速いが、GHC と違う値が黙って出るので、採らない。

即値に入らない値の除算と `show` は、1 ビットずつ進むので遅い。
同じ手順の除算を使う Koka で、約 4000 ビットの値を 20 回 `show` すると、ユーザー時間 4.24 秒、システム時間 15.98 秒かかった。
計測のときの負荷平均は 240 で、システム時間には負荷の影響がありうる。
`gcd` は除算を繰り返すので、大きな分数の計算で目立つ見込みである（推測）。
golem は `show` と `gcd` の両方を使う。
バックエンドに除算を足せば速くなるが、aarch64、x86_64、wasm のそれぞれに多倍長の除算を書くことになる。
A6 の結果を見て、別の ADR で決める。

### 上限

GHC と同じく上限を無くす案は、この ADR では採らない。
計算に使う固定の領域を、三つのバックエンドで確保し直す必要がある。
emet の評価器も同じ `2^4096` で止まるので、mimoid だけを変えると、emet の評価器とネイティブの結果が分かれる。

しかし、golem には今の上限では足りない。
golem は、分子と分母が `2^4096` 未満の分数を計算した後で、上限と比べる。
その分数の和の分子は、約分の前に `2^8193` に近づきうる。
上限を `2^16384` に上げれば、この計算は収まる見込みである（推測）。
この変更は、`Integer` の型とは独立に決められるので、別の ADR に分ける。

上限を超えたら折り返す案は採らない。
誤った値が黙って残り、今の誤りと同じことになる。

上限の超過を Haskell の例外にする案もあった。
GHC に対応する例外が無いので、捕まえるプログラムは無い。
バックエンドの失敗を Haskell の例外に変える仕組みも要るので、採らない。

### 表現

`Integer` を、`Int` と桁のリストの二つの構築子を持つデータ型として、全て Haskell で書く案もあった。
上限は無くなり、バックエンドにも頼らない。
しかし、小さな値にも構築子の確保と場合分けが要り、emet の `Int` と表現が変わるので、境界で値の変換が要る。

### 分け方

`Rational` と `RealFrac` も同時に直す案もあった。
golem を動かすには、どちらも要る。
しかし、`fromRational` と `toRational` の型と、小数の定数の扱いが変わり、変更が大きい。
peg-hs の構文解析は `Rational` を使わないので、`Integer` だけを先に直す。

### emet への影響

emet は、Haskell の `Integer` という名前を、すでに `Int` と同じ境界の型として扱う（`tett23/emet` の `src/haskell_import.rs:2065,2171`）。
今は、別名が展開されるので、この枝には届かない。
この変更の後は届くようになり、emet を変えないと、生の 64 ビット整数と正確な整数が混ざる。
63 ビットに入らない値では、表現が合わず、誤った結果になる見込みである（推測）。

そのため、emet が固定する mimoid の版を、この変更を含む版に上げるときは、`Integer` と `Natural` を `Int` と区別する対応を、同じ変更に必ず含める。
対応を足す前に、版だけを上げてはならない。
emet のコードがこの三つの型の値をどう作り、どう渡すかは、emet の ADR で決める。

次の記述も古くなるので、同じ変更で見直す必要がある。

- `tett23/emet ADR 0141` の「実装しないこと」は、`Integer` は `Int` の別名なので、境界では区別できないと書く。
- `tett23/emet ADR 0144` の「実装しないこと」は、Haskell の `Integer` の計算は折り返すと書く。

### ビルドできなくなるプログラム

`Integer` を `Int` として使っていた Haskell のプログラムは、変換を書かないとビルドできなくなる。
defaulting の候補から `Int` が無くなるので、型を書かない数に、`Int` だけのインスタンスを使うプログラムもビルドできなくなる。
`instance C Int` だけがあるときの `c 3` が、その例である。
今の mimoid は `Int` を選ぶが、GHC は曖昧な型として拒む。
どちらも、GHC で動くプログラムには影響しない。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md)
- [ADR 0067](0067-uniform-value-comparisons-and-exactint-ops.md)
- [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md)
- [ADR 0169](0169-make-haskell-float-binary32.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0172](0172-fix-koka-exact-integer-edges.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- `tett23/emet ADR 0141`、`tett23/emet ADR 0144`
- [Haskell 2010 Language Report, 4.3.4 Ambiguous Types, and Defaults for Overloaded Numeric Operations](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html)
- [Haskell 2010 Language Report, 6.4 Numbers](https://www.haskell.org/onlinereport/haskell2010/haskellch6.html)
