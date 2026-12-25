# [ADR 0212](../adr/0212-complete-haskell-directory-and-filepath.md) の A5: 1 万個のファイルの `listDirectory`

- **日付**: `2026-12-25`
- **実行環境**: `macOS 27.0`、`Apple M1 Max`。ほかの作業が動いていて、負荷平均（1 分）は `65` だった
- **比べるもの**: GHC 9.10.3 の `-O2` と directory 1.3.8.5

A5 は、1 万個のファイルがあるディレクトリの `listDirectory` が、GHC の 10 倍以内の時間で終わることを求める。
経過時間の中央値の比は `3.3` 倍で、A5 を満たす。

## 測りかた

`f0` から `f9999` までの空のファイルを置いたディレクトリ `dir` を読む、次のプログラムを使った。
どちらも `(10000,48890)` を書いた。
`/usr/bin/time -l` で、二つを交互に 5 回ずつ測った。

```haskell
import System.Directory
main :: IO ()
main = do
  names <- listDirectory "dir"
  print (length names, sum (map length names))
```

## 結果

| 値（中央値） | GHC | mimoid | 比 |
| --- | ---: | ---: | ---: |
| 経過時間（秒） | 0.04 | 0.13 | 3.3 |
| `instructions retired` | 162,734,983 | 655,517,641 | 4.0 |
| 最大の常駐メモリ（バイト） | 13,418,496 | 27,099,136 | 2.0 |

経過時間は 0.01 秒の単位で読んだので、比は大まかな値である。
