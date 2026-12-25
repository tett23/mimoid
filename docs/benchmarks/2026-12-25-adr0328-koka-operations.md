# [ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) Koka の操作の費用の計測記録

`ctl` の操作は、一回あたり約 130 命令から約 340 命令に増え、命令数は 2.65 倍になった。
`final ctl` で 10 段を抜ける形は 2.23 倍、`resume` の後に計算が続く形は 1.31 倍だった。
`fun` の操作と例外の費用は、変わらなかった。

## 計測条件

計測は 2026-12-25 に、Apple M1 Max、macOS 27.0 で行った。
「前」は `f17fe776`、「後」は [ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) を入れた版の `mimoid-koka` の、最適化した aarch64 の実行ファイルである。
命令数と最大のメモリは `proc_pid_rusage` で数え、5 回のうち命令数の最も少ない回の値を取った。
どのプログラムも、前と後で同じ出力になった。

wasm と Linux では計っていない。

## 結果

| プログラム | 内容 | 前（百万命令） | 後（百万命令） | 比 | 最大のメモリ（MiB） | 実行ファイル（バイト） |
| --- | --- | ---: | ---: | ---: | --- | --- |
| `fun` | `fun` の操作を 300 万回 | 388 | 388 | 1.00 | 1.2 → 1.2 | 106,152 → 106,168 |
| `ctl` | 末尾で再開する `ctl` の操作を 300 万回 | 388 | 1030 | 2.65 | 1.2 → 1.2 | 106,152 → 122,968 |
| `after` | `resume` の後に計算が続く `ctl` を 10 万回重ねる | 344 | 449 | 1.31 | 7.3 → 31.7 | 107,096 → 124,120 |
| `final` | 関数を 10 段呼んで `final ctl` で抜けることを 30 万回 | 1147 | 2556 | 2.23 | 1.2 → 1.2 | 106,456 → 123,848 |
| `try` | 関数を 10 段呼んで例外で抜けることを 30 万回 | 513 | 514 | 1.00 | 1.2 → 1.2 | 106,616 → 106,616 |

## プログラム

### `fun`

```koka
effect ask
  fun ask(n : int) : int
fun go(n : int, acc : int) : <div,ask> int
  if n == 0 then acc else go(n - 1, acc + ask(n))
fun main()
  with fun ask(n) n + 1
  println(go(3000000, 0))
```

### `ctl`

```koka
effect ask
  ctl ask(n : int) : int
fun go(n : int, acc : int) : <div,ask> int
  if n == 0 then acc else go(n - 1, acc + ask(n))
fun main()
  with ctl ask(n) resume(n + 1)
  println(go(3000000, 0))
```

### `after`

```koka
effect ask
  ctl ask(n : int) : int
fun go(n : int, acc : int) : <div,ask> int
  if n == 0 then acc else go(n - 1, acc + ask(n))
fun main()
  val t =
    with ctl ask(n) { val r : int = resume(n); r + 1 }
    go(100000, 0)
  println(t)
```

### `final`

```koka
effect ask
  final ctl leave(n : int) : a
fun go(n : int) : <div,ask> int
  if n == 0 then leave(7) else 1 + go(n - 1)
fun one(k : int) : div int
  with final ctl leave(n) n + k
  go(10)
fun loop(k : int, acc : int) : div int
  if k == 0 then acc else loop(k - 1, acc + one(k))
fun main()
  println(loop(300000, 0))
```

### `try`

```koka
fun go(n : int) : <div,exn> int
  if n == 0 then throw("x") else 1 + go(n - 1)
fun loop(k : int, acc : int) : div int
  if k == 0 then acc else loop(k - 1, acc + try(fn(e) k, { go(10) }))
fun main()
  println(loop(300000, 0))
```
