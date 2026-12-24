# [ADR 0188](../adr/0188-make-haskell-rational-exact.md) の、正確な `Rational` の速さの記録（2026-12-24）

`Rational` の `+` と `*` は、GHC の手順で書いた同じプログラムより少ない命令数で動く。
受けいれ条件 A6 の、30 ビットで 1.1 倍以下、500 ビットと `2^4096` の `+` で 1 倍以下を満たす。
一方、`Double` の別名だった前と比べると、`Rational` のフィールドを持つレコードを並べるプログラムの命令数は 1.47 倍になった。

## 条件

- 機械: Apple M1 Max、macOS 27.0（arm64）。計測の間、ほかの作業も動いており、初めのロードアベレージは 16.9 だった。
- 前: main `be3b1752`。`Rational` は `Double` の別名である。
- 後: その上にこの ADR を実装した、この記録と同じコミットの `languages/`。
- `mimoid-hs` でネイティブの実行ファイルを作り、`/usr/bin/time -l` の命令数と user 時間を読んだ。
- A6 の表は 5 回ずつ交互に動かした中央値、ほかの表は 1 回ずつの値である。

## A6: `Rational` の演算

「演算の分」は、同じ組を作って演算をしないプログラムの命令数を引いた値である。
比は、演算の分どうしの比である。

| 演算 | 回数 | この ADR（百万） | 演算の分 | GHC の手順（百万） | 演算の分 | 比 | 時間（秒） |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 30 ビットの `+` | 100,000 | 448.5 | 319.3 | 664.6 | 536.8 | 0.59 | 0.05 |
| 30 ビットの `*` | 100,000 | 500.4 | 371.2 | 556.6 | 428.8 | 0.87 | 0.06 |
| 500 ビットの `+` | 1,000 | 787.0 | 685.4 | 1,643.4 | 1,541.2 | 0.44 | 0.07 |
| `2^4096` に近い `+` | 10 | 359.5 | 219.6 | 578.2 | 438.4 | 0.50 | 0.03 |

`Double` の別名の版の演算の分は、`+` が 34.3、`*` が 34.8（百万）だった。
30 ビットの `+` は、その 9.3 倍、`*` は 10.7 倍である。

`Double` の `floor` の 100 万回は、2,758.3（百万）、0.26 秒だった。
前には `floor` が無かったので、比は無い。
`round` の 100 万回は、前の 6,840.4 から 2,831.4（百万）に、0.70 秒から 0.30 秒に減った。

## レコード

20,000 個のレコードを順に置き（位置を足していく）、高さで並べ替えるプログラムの、全体と部分を比べた。

| プログラム | 前（百万） | 後（百万） | 比 |
| --- | ---: | ---: | ---: |
| 作るだけ | 147 | 151 | 1.03 |
| 作って、位置を決める | 293 | 660 | 2.25 |
| 作って、並べ替える | 1,764 | 2,295 | 1.30 |
| 作って、位置を決め、並べ替える | 1,905 | 2,790 | 1.46 |
| 最後のものの `Rational` を `Double` にしたもの | 1,906 | 1,905 | 1.00 |
| `Int` と `Double` のフィールドを持つ 100,000 個の並べ替え（2 回） | 18,963 | 18,965 | 1.00 |

増えた分は、`Rational` の計算である。
前は `Double` の 1 回の演算だったものが、分子と分母の積、`gcd`、新しいヒープの値になる。
`Rational` を使わないレコードは変わらない。
同じプログラムを GHC 9.14.1（`-O`）で作ると、`Rational` の版は 352.5、`Double` の版は 159.9（百万）で、2.2 倍だった。

初めの実装では、並べ替えの比が 1.71 だった。
`Ratio` の `compare` が、`Ord` の既定の実装で `==` と `<=` を辞書から順に呼んでいたためである。
`compare` を直接書いて減らした。

## ほかの関数

| プログラム | 前（百万） | 後（百万） | 比 |
| --- | ---: | ---: | ---: |
| `realToFrac` で `Int` を `Double` に、300,000 回 | 867 | 980 | 1.13 |
| `realToFrac` で `Float` を `Double` に | 855 | 926 | 1.08 |
| `Integer` の `gcd` | 10,962 | 771 | 0.07 |
| `read` で `Double` を読む | 35,327 | 36,221 | 1.03 |
| `x ^ n`、`x ^^ n`、`even` | | | 1.00 |

`Int` の `realToFrac` は、初めの実装では 1.45 倍だった。
`Int` を分数にしてから `Double` に直していたためである。
絶対値が `2^53` 以下の値を、そのまま `Double` にするようにして減らした。

## コンパイル

`print 1` と、上のレコードのプログラムのコンパイルの命令数（3 回の中央値）と、実行ファイルの大きさは次のとおりである。

| プログラム | 指標 | 前 | 後 | 比 |
| --- | --- | ---: | ---: | ---: |
| `print 1` | 命令数（百万） | 1,313.7 | 1,350.6 | 1.03 |
| `print 1` | 実行ファイル（バイト） | 123,224 | 123,224 | 1.00 |
| レコード | 命令数（百万） | 2,297.5 | 2,977.0 | 1.30 |
| レコード | 実行ファイル（バイト） | 729,352 | 1,161,768 | 1.59 |

## 使ったプログラム

30 ビットの `+` のプログラムは次のとおりである。

```haskell
module Main where
import Data.Ratio
type R = Rational
make :: Integer -> Integer -> R
make a b = fromInteger a / fromInteger b
isZero :: R -> Bool
isZero x = numerator x == 0
add, mul :: R -> R -> R
add x y = x + y
mul x y = x * y

next :: Integer -> Integer
next s = (s * 1103515245 + 12345) `mod` 2147483648

numbers :: [Integer]
numbers = tail (iterate next 188)

-- A number of n steps of 30 bits.
wide :: Int -> [Integer] -> (Integer, [Integer])
wide n xs = go n 1 xs
  where
    go k acc ys
      | k == 0 = (acc, ys)
      | otherwise = go (k - 1) (acc * 1073741824 + head ys `div` 2) (tail ys)

pairs :: Int -> Int -> [Integer] -> [(R, R)]
pairs count n xs
  | count == 0 = []
  | otherwise =
      let (a, r1) = wide n xs
          (b, r2) = wide n r1
          (c, r3) = wide n r2
          (d, r4) = wide n r3
      in (make a b, make c d) : pairs (count - 1) n r4

run :: (R -> R -> R) -> Int -> [(R, R)] -> Int
run f rounds ps = go rounds 0
  where
    go k acc
      | k == 0 = acc
      | otherwise = go (k - 1) (each ps acc)
    each [] acc = acc
    each ((x, y) : rest) acc = let acc2 = if isZero (f x y) then acc + 1 else acc in acc2 `seq` each rest acc2

main :: IO ()
main = print (run add 100 (pairs 1000 1 numbers))
```

GHC の手順の版は、`run` より前の定義を次のものに置き換える。

```haskell
data R = R !Integer !Integer
reduce :: Integer -> Integer -> R
reduce x y = if y == 0 then error "zero" else let d = gcd x y in R (x `quot` d) (y `quot` d)
make :: Integer -> Integer -> R
make a b = reduce (a * signum b) (abs b)
isZero :: R -> Bool
isZero (R a _) = a == 0
add, mul :: R -> R -> R
add (R a b) (R c d) = reduce (a * d + c * b) (b * d)
mul (R a b) (R c d) = reduce (a * c) (b * d)
```

`*` は `add` を `mul` に、演算をしない版は `const` に変える。
500 ビットは `run add 10 (pairs 100 17 numbers)`、`2^4096` は `run add 1 (pairs 10 136 numbers)` である。

レコードのプログラムは次のとおりである。

```haskell
module Main where
import Data.List (sortBy)
import Data.Ord (comparing)
data Box = Box { x :: Rational, w :: Rational, h :: Rational, name :: Int }
boxes :: Int -> Int -> [Box]
boxes 0 _ = []
boxes n s = let s2 = (s * 1103515245 + 12345) `mod` 2147483648 in Box { x = 0, w = fromIntegral (s2 `mod` 1000) / 8, h = fromIntegral (s2 `mod` 77) / 4, name = n } : boxes (n - 1) s2
place :: Rational -> [Box] -> [Box]
place _ [] = []
place at (b : bs) = b { x = at } : place (at + w b * 3 / 2) bs
main :: IO ()
main = do
  let ps = place 0 (boxes 20000 188)
      ys = sortBy (comparing h) ps
      top = maximum (map (\b -> x b + w b) ps)
  print (fromRational top :: Double, sum (zipWith (\i b -> i * (name b `mod` 7)) [1 ..] ys))
```

`realToFrac` のプログラムは次のとおりである。

```haskell
module Main where
loop :: Int -> Int -> Int -> Int
loop n x acc
  | n == 0 = acc
  | otherwise = let acc2 = acc + (if (realToFrac x :: Double) > 3 then 1 else 2) in acc2 `seq` loop (n - 1) (x + 1) acc2
main :: IO ()
main = print (loop 300000 1 0)
```
