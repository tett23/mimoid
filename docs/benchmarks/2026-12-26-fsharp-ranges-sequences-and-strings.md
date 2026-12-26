# F# の範囲、`seq`、文字列の計測記録

[ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md)、[ADR 0319](../adr/0319-delay-fsharp-sequences.md)、[ADR 0321](../adr/0321-count-strings-in-each-languages-units.md) の実装の前後で、F# のプログラムの速さ、メモリ、大きさを計った。
あわせて、[ADR 0315](../adr/0315-run-scala-for-loops-and-keep-record-updates.md) と [ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md) の `A3` のために、公開されたライブラリのうちコンパイルできるファイルを数えた。

- 範囲の `for` は、命令数が半分以下になった。
- 要素を最後まで読む `seq` は、リストで作っていた版の 1.8 倍から 3.5 倍の命令を使う。途中でやめる `seq` は 100 分の 1 になり、長い `seq` のメモリは増えなくなった。
- たくさんの行を書くプログラムは、文字列を UTF-16 で持つようになって、1.5 倍から 17 倍の命令を使う。
- 前にコンパイルできて、後でできなくなったファイルは、一つだけだった。

どの ADR も、速さの上限は決めていない。

## 計測条件

計測は 2026-12-26 に、Apple M1 Max、macOS 27.0 で行った。
ほかの作業が動いていて、1 分間のロードアベレージは 170 から 250 だった。
経過時間は当てにならないので、`/usr/bin/time -l` の命令数を取った。

プログラムは、`cargo build --release` で作った `mimoid-fsharp` で、aarch64 の実行ファイルにした。
実行の命令数とメモリは 5 回、コンパイルの命令数は 3 回のうち、命令数の最も少ない回の値である。
どのプログラムも、前と後で同じ出力になった。

wasm と Linux の速さは計っていない。

| 節 | 前 | 後 |
| --- | --- | --- |
| 範囲と例外 | `8ad2c934` | `3a24c43e`（[ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md) の段 4 まで） |
| `seq` | `55647197`（`seq` はリスト） | `1a4cc6e2`（[ADR 0319](../adr/0319-delay-fsharp-sequences.md) の段 2 まで） |
| 文字列 | `353b92be`（UTF-8） | `cba897ff`（[ADR 0321](../adr/0321-count-strings-in-each-languages-units.md) の段 2） |

`seq` の節の後の版は、[ADR 0321](../adr/0321-count-strings-in-each-languages-units.md) の段 2 も含む。
計ったプログラムが書くのは一行だけなので、その費用は `hello` の差の 20 万命令ほどである（推測）。

## 範囲と例外（[ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md)）

| プログラム | 内容 | 前（百万命令） | 後（百万命令） | 比 | 最大のメモリ（MiB） | 実行ファイル（バイト） | コンパイル（百万命令） |
| --- | --- | ---: | ---: | ---: | --- | --- | --- |
| `loops` | `for i in 1 .. 1000` を 3,000 回 | 1,194 | 562 | 0.47 | 1.8 → 1.6 | 69,680 → 69,888 | 18,214 → 19,011 |
| `downto` | `for i in 3000 .. -1 .. 1` と `1 .. 2 .. 1000` の入れ子 | 604 | 287 | 0.48 | 1.8 → 1.6 | 69,680 → 69,888 | 17,942 → 18,980 |
| `comprehension` | 1 万個を読む内包の和を 30 回 | 361 | 895 | 2.48 | 3.2 → 2.3 | 70,160 → 87,872 | 18,342 → 19,803 |
| `exceptions` | 例外を 5 万回投げて捕まえる | （前は誤り） | 70 | — | 1.6 | 70,032 | 18,936 |

`comprehension` は、段 2 までの `55647197` では 421 百万命令で、[ADR 0319](../adr/0319-delay-fsharp-sequences.md) の段 1 を含む `cc7465e2` で 894 百万命令になった。
増えた原因は調べていない。
段 3 と段 4 の前（`cc7465e2`）と後（`3a24c43e`）では、四つとも命令数の差が 0.2% に満たない。

## `seq`（[ADR 0319](../adr/0319-delay-fsharp-sequences.md)）

| プログラム | 内容 | 前（百万命令） | 後（百万命令） | 比 | 最大のメモリ（MiB） | 実行ファイル（バイト） | コンパイル（百万命令） |
| --- | --- | ---: | ---: | ---: | --- | --- | --- |
| `pipeline` | `map`、`filter`、`sum` | 342 | 917 | 2.68 | 2.1 → 1.7 | 87,072 → 105,232 | 19,539 → 24,058 |
| `yields` | `yield` を二つ持つ `seq` を `for` で読む | 1,078 | 2,393 | 2.22 | 4.2 → 1.7 | 87,232 → 123,424 | 19,025 → 19,974 |
| `collect` | `collect` と `append` | 460 | 938 | 2.04 | 5.2 → 1.7 | 87,024 → 105,440 | 19,542 → 23,623 |
| `tolist` | `Seq.toList` | 251 | 878 | 3.50 | 2.1 → 2.1 | 70,256 → 105,136 | 19,544 → 23,710 |
| `long` | 100 万個を `Seq.fold` で読む | 796 | 1,397 | 1.76 | 47.4 → 1.7 | 70,080 → 104,272 | 14,598 → 18,888 |
| `stop` | 10 万個から `Seq.take 10` だけ読む | 1,198 | 12 | 0.01 | 6.2 → 1.7 | 86,848 → 104,928 | 19,566 → 23,720 |
| `lists` | `List` の関数だけを使う。比べるため | 341 | 351 | 1.03 | 2.1 → 2.1 | 87,072 → 104,896 | 18,980 → 19,642 |

要素ごとに構築子と関数を作るので、最後まで読むプログラムは遅くなった。
リストを作らないので、`collect`、`long`、`yields`、`stop` の最大のメモリは小さくなった。

## 文字列（[ADR 0321](../adr/0321-count-strings-in-each-languages-units.md)）

| プログラム | 内容 | 前（百万命令） | 後（百万命令） | 比 | 最大のメモリ（MiB） | 実行ファイル（バイト） | コンパイル（百万命令） |
| --- | --- | ---: | ---: | ---: | --- | --- | --- |
| `hello` | 一行を書く | 11 | 12 | 1.02 | 1.6 → 1.7 | 52,800 → 86,416 | 10,260 → 9,672 |
| `lines` | ASCII の 10 万行を書く | 2,828 | 5,182 | 1.83 | 1.6 → 1.7 | 53,088 → 86,656 | 19,215 → 18,541 |
| `japanese` | 日本語の 10 万行を書く | 2,796 | 4,289 | 1.53 | 1.6 → 1.7 | 53,088 → 86,736 | 19,320 → 18,534 |
| `large` | 1,000 文字の行を 2,000 行書く | 81 | 1,382 | 17.12 | 1.8 → 1.8 | 69,696 → 86,752 | 19,594 → 19,063 |
| `floats` | `%f` の 2 万行を書く | 735 | 1,078 | 1.47 | 1.7 → 1.7 | 105,776 → 139,344 | 19,408 → 18,957 |
| `append` | 整数を文字列にしてつなぐことを 30 万回 | 247 | 1,779 | 7.20 | 1.6 → 1.7 | 69,776 → 86,688 | 19,229 → 18,761 |
| `index` | 10 万文字を添字で 30 回読む | 744 | 791 | 1.06 | 2.0 → 2.2 | 69,856 → 86,768 | 19,660 → 19,068 |
| `compare` | 1,000 個の文字列を並べ替える | 517 | 508 | 0.98 | 1.9 → 1.9 | 105,792 → 122,528 | 20,070 → 19,656 |

長い行を書く `large` の比が最も大きい。
書く前に、UTF-16 から UTF-8 へ、一文字ずつ変えるからである（推測）。
コンパイルの命令数は、前と後でほとんど変わらない。
実行ファイルは、一行を書くだけのプログラムで 33,616 バイト大きくなった。

### 添字で読む時間（`A3`）

ASCII の文字列を `while` と添字で 300 回読むプログラムを、`cba897ff` で 5 回ずつ動かした。

| 文字の数 | user の時間（秒） | 命令数（百万、最小） |
| ---: | --- | ---: |
| 10,000 | 0.09 | 842 |
| 100,000 | 0.80 から 0.88 | 7,848 |

文字の数が 10 倍で、命令数は 9.3 倍だった。
読む時間は、文字の数に比例する。

`String.replicate` は、つなぐたびに全体を写すので、個数の二乗の時間がかかる。
10 万文字を `String.replicate 10000 "0123456789"` で作ると、66 億命令ほどを使う。
前の版でも同じ作りで、33 億命令ほどである。
上の表のプログラムは、この費用を避けて、1 万文字を 10 個つないで 10 万文字を作る。

## コンパイルできるファイルの数

対象は、`languages/fsharp/popular-libs.tsv` の 20 個のライブラリの、2,309 個のファイルである。
ファイルを一つずつ、`--emit mcor` でコンパイルした。

### CI で数えた分

Linux の CI の実行 51840550089 で、一つのファイルの上限を 10 秒として数えた。
異常終了したファイルは、どの版にも無い。

| 版 | 含むもの | 成功 | 誤り | 時間切れ |
| --- | --- | ---: | ---: | ---: |
| `adcbf735` | [ADR 0324](../adr/0324-tell-fsharp-types-apart-by-type-parameters.md) の前 | 99 | 2,207 | 3 |
| `527a4650` | [ADR 0324](../adr/0324-tell-fsharp-types-apart-by-type-parameters.md) の後 | 100 | 2,203 | 6 |
| `6b206ee0` | [ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md) の段 2、[ADR 0325](../adr/0325-run-fsharp-top-level-expressions-in-order.md)、[ADR 0329](../adr/0329-stop-silent-differences-in-fsharp-ranges-and-signs.md) の後 | 100 | 2,202 | 7 |
| `04885207` | [ADR 0326](../adr/0326-read-explicit-type-parameters-in-fsharp.md) の後 | 104 | 2,199 | 6 |
| `164c5f5f` | [ADR 0319](../adr/0319-delay-fsharp-sequences.md) の段 1 の後 | 105 | 2,185 | 19 |

どの版でも、前の行の版で成功したファイルは、全て成功した。
`` unsupported declaration `Binding` `` で止まるファイルは、`527a4650` の 17 個から、`04885207` で 0 個になった。

### 手元で数えた分

CI の五つの版より後の版は、計測条件の機械で、上限を 120 秒として数えた。
まず、CI の `527a4650`、`04885207`、`164c5f5f` のどれかで、成功か時間切れになった 124 個だけを比べた。

| 版 | 含むもの | 成功 | 誤り |
| --- | --- | ---: | ---: |
| `cc7465e2` | [ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md) の段 3 の前 | 105 | 19 |
| `3a24c43e` | [ADR 0317](../adr/0317-lower-fsharp-ranges-use-and-type-tests.md) の段 4 の後 | 104 | 20 |
| `db68ea87` | [ADR 0315](../adr/0315-run-scala-for-loops-and-keep-record-updates.md) の後 | 104 | 20 |
| `1a4cc6e2` | [ADR 0319](../adr/0319-delay-fsharp-sequences.md) の段 2 と [ADR 0321](../adr/0321-count-strings-in-each-languages-units.md) の段 2 の後 | 104 | 20 |

成功しなくなったのは、`fable-hub__Feliz/src/Feliz/PropertyHelper/Key.fs` の一つである。
このファイルは、組を `unbox` で、実装する型の無いインターフェースにする。
前の版は型を確かめずに通し、後の版は次の誤りにする。

```text
Key.fs:7:40: unsupported `unbox` for the type `obj -> Feliz.IKeyboardKey`
```

[ADR 0315](../adr/0315-run-scala-for-loops-and-keep-record-updates.md) の前と後（`3a24c43e` と `db68ea87`）で、成功するファイルは同じである。
F# で、[ADR 0315](../adr/0315-run-scala-for-loops-and-keep-record-updates.md) のために成功しなくなったファイルは、0 個だった。

続けて、`1a4cc6e2` で 2,309 個の全てを数えた。
104 個が成功し、2,205 個が誤りになり、異常終了と時間切れは無かった。
CI の `164c5f5f` に比べて、成功しなくなったのは、上の `Key.fs` だけである。
`164c5f5f` で時間切れになった 19 個は、全て誤りになった。
`` unsupported declaration `Binding` `` で止まるファイルは無い。

## プログラム

### `loops`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for i in 1 .. 3000 do
        for j in 1 .. 1000 do t <- (t + i * j) % 1000003
    printfn "%d" t
    0
```

### `downto`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for i in 3000 .. -1 .. 1 do
        for j in 1 .. 2 .. 1000 do t <- (t + i * j) % 1000003
    printfn "%d" t
    0
```

### `comprehension`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        t <- t + List.sum [ for x in 1 .. 10000 do if x % 3 = 0 then yield x + k ]
    printfn "%d" t
    0
```

### `exceptions`

```fsharp
module Main
exception E of int
let f i = if i % 2 = 0 then raise (E i) else i
[<EntryPoint>]
let main _ =
    let mutable t = 0
    for i in 1 .. 100000 do
        t <- (t + (try f i with E n -> n + 1)) % 1000003
    printfn "%d" t
    0
```

### `pipeline`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        t <- t + Seq.sum (Seq.filter (fun x -> x % 3 = 0) (Seq.map (fun x -> x + k) (seq { 1 .. 10000 })))
    printfn "%d" t
    0
```

### `yields`

```fsharp
module Main
let items n = seq { for i in 1 .. n do
                    if i % 2 = 0 then yield i
                    yield i + 1 }
[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        for x in items 10000 do t <- t + x
    printfn "%d" t
    0
```

### `collect`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 10 do
        t <- t + Seq.length (Seq.collect (fun x -> Seq.append [ x ] [ x; k ]) (seq { 1 .. 10000 }))
    printfn "%d" t
    0
```

### `tolist`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        t <- t + List.length (Seq.toList (Seq.map (fun x -> x * k) (seq { 1 .. 10000 })))
    printfn "%d" t
    0
```

### `long`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    printfn "%d" (Seq.fold (fun a x -> (a + x) % 1000003) 0 (seq { 1 .. 1000000 }))
    0
```

### `stop`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        t <- t + Seq.sum (Seq.take 10 (seq { 1 .. 100000 }))
    printfn "%d" t
    0
```

### `lists`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for k in 1 .. 30 do
        t <- t + List.sum (List.filter (fun x -> x % 3 = 0) (List.map (fun x -> x + k) [ 1 .. 10000 ]))
    printfn "%d" t
    0
```

### `hello`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    printfn "Hello, World!"
    0
```

### `lines`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    for i in 1 .. 100000 do printfn "line %d of the output" i
    0
```

### `japanese`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    for i in 1 .. 100000 do printfn "%d 行めの出力" i
    0
```

### `large`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let s = String.replicate 100 "0123456789"
    for i in 1 .. 2000 do printfn "%s" s
    0
```

### `floats`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    for i in 1 .. 20000 do printfn "%f" (float i / 7.0)
    0
```

### `append`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let mutable t = 0
    for i in 1 .. 300000 do
        let s = "item " + string i
        t <- t + s.Length
    printfn "%d" t
    0
```

### `index`

```fsharp
module Main
let rec grow (s: string) n = if s.Length >= n then s else grow (s + s) n
[<EntryPoint>]
let main _ =
    let s = grow "a" 100000
    let mutable t = 0
    for k in 1 .. 30 do
        let mutable i = 0
        while i < 100000 do
            t <- (t + int s.[i]) % 1000003
            i <- i + 1
    printfn "%d" t
    0
```

### `compare`

```fsharp
module Main

[<EntryPoint>]
let main _ =
    let xs = [ for i in 1 .. 1000 -> string ((i * 7919) % 1009) ]
    printfn "%s" (List.head (List.sort xs))
    0
```

### 添字で読む時間

10 万文字のプログラムである。
1 万文字のプログラムは、`let s = s + …` の行が無く、`100000` が `10000` である。

```fsharp
module Main
[<EntryPoint>]
let main _ =
    let s = String.replicate 1000 "0123456789"
    let s = s + s + s + s + s + s + s + s + s + s
    let mutable t = 0
    for k in 1 .. 300 do
        let mutable i = 0
        while i < 100000 do
            t <- (t + int s.[i]) % 1000003
            i <- i + 1
    printfn "%d %d" s.Length t
    0
```
