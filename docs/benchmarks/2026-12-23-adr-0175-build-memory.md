# [ADR 0175](../adr/0175-make-haskell-integer-exact.md) `mimoid-hs` のビルドのメモリーの計測記録

命令数は、[別の記録](2026-12-23-adr-0175-haskell-integer.md)にある。

## 結果

`main = print (3 :: Int)` だけのプログラムを実行形式にするときの、`mimoid-hs` の常駐メモリーの最大値（MB）を、3 回の中央値で示す。

| 版 | 既定 | `GHCRTS=--copying-gc` |
| --- | --- | --- |
| [ADR 0174](../adr/0174-keep-local-constructor-fields-alive.md) まで | 587 | 460 |
| 変更前 | 639 | 447 |
| 変更後 | 879 | 461 |

`--copying-gc` では 3% しか増えないので、既定で増えた 240 MB のほとんどは、`libpeghs` のヒープと考えられる。

試験の `adr0175` を既定の設定で並列に動かすと、一つのプロセスのメモリーが最大で 7.0 GB になった。
止める前の 4.8 GB のうち 4.6 GB は、Rust の割り当て器が管理しない領域だった。
試験ごとのコンパイルが同じプロセスで同時に動き、それぞれが標準のライブラリを構文解析する。
CI は試験を一つずつ動かし、`--copying-gc` を使う。

## 計測の条件

- 日付: 2026-12-23
- 機械: Apple M1 Max、macOS 27.0、aarch64-apple-darwin
- 版と `libpeghs` は、命令数の記録と同じである。
- 測りかた: ビルドは `/usr/bin/time -l` の `maximum resident set size`、試験は `vmmap -summary` の `Physical footprint` を使った。領域の内訳は `footprint` による。
