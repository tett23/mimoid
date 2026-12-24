# [ADR 0280](../adr/0280-compare-the-last-field-with-the-operator-itself.md) の、導出した型の比較の速さの記録（2026-12-24）

導出した型の比較を繰り返す標本の命令数は、変更の前の 0.95 倍になった。
受けいれ条件 A2 の 1.05 倍以下を満たす。

標本は、次のプログラムである。
二つの型と組を、`<`、`<=`、`>` で 5,000,000 回ずつ比べる。

```haskell
module Main where
data P = P Int Int deriving (Eq, Ord)
data V = V1 Int | V2 Int Int | V3 deriving (Eq, Ord)
go :: Int -> Int -> Int
go 0 acc = acc
go n acc = go (n - 1) (acc + (if P (n `rem` 7) n < P (n `rem` 5) 3 then 1 else 0) + (if V2 (n `rem` 7) n <= V2 (n `rem` 5) 3 then 1 else 0) + (if (n `rem` 7, n) > (n `rem` 3, 4) then 1 else 0))
main :: IO ()
main = print (go 5000000 0)
```

変更前は [ADR 0181](../adr/0181-match-ghc-floating-point-functions.md) を実装した枝、変更後はその上にこの ADR を実装したものである。
機械は Apple M1 Max、macOS 27.0 で、ネイティブの実行ファイルを交互に 5 回ずつ動かした。
計測の間、機械ではほかの作業も動いていた。

| 指標 | 前 | 後 | 比 |
| --- | ---: | ---: | ---: |
| 命令数（百万、中央値） | 64,330.2 | 61,312.0 | 0.95 |
| 標本の実行ファイル（バイト） | 254,504 | 288,232 | 1.13 |
| `putStrLn "a"` のコンパイルの命令数（百万、3 回の中央値） | 2,249.3 | 2,252.1 | 1.00 |
| `putStrLn "a"` の実行ファイル（バイト） | 69,576 | 69,576 | 1.00 |

実行ファイルは、導出した型ごとに、最後のフィールドを `<` で比べる関数が増えた分だけ大きい。
