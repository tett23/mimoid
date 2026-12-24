# ADR 0291: Haskell に `Debug.Trace` を足す

Status: accepted-pending

## 文脈

`Debug.Trace` は、純粋な式の途中で文字列を標準エラー出力に書く、base のモジュールである。
mimoid にはこのモジュールが無く、import すると `unknown module` の誤りになる。
一般のモジュールを揃える [ADR 0197](0197-complete-the-general-haskell-modules.md) の一覧にも入っていない。

golem と peg-hs は、このモジュールを使わない。
それでも足すのは、次の二つに要るためである。

- 式を求める順と回数を、GHC と比べる試験。
  [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の受けいれ条件 A1 のうち、`lazy binds share` のプログラムがこのモジュールを待っている。
- golem の全体が固定する外部の 157 パッケージのうち、8 個のソースがこのモジュールを import している（試験を含む）。

この ADR は、公開の名前、書く先、書く回数と順、書けないときの動作を決める。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
比べる相手は GHC 9.10.3（base 4.20.2.0）で、mimoid は `626aad6` のリリースビルドである。
「試作」は、`trace` など 6 個の関数を、今の `System.IO` と `System.IO.Unsafe` の上に Haskell で書いたモジュールである。

### GHC の動作

公開の名前は 17 個である。

| 種類 | 名前 |
| --- | --- |
| 標準エラー出力に書く | `trace`、`traceId`、`traceShow`、`traceShowId`、`traceWith`、`traceShowWith`、`traceStack`、`traceIO`、`traceM`、`traceShowM`、`putTraceMsg` |
| イベントの記録に書く | `traceEvent`、`traceEventWith`、`traceEventIO`、`traceMarker`、`traceMarkerIO`、`flushEventLog` |

`putTraceMsg` は、`traceIO` を使うように勧める警告が付いている。

文字列の扱いは、次のとおりである。

| 入力 | GHC が標準エラー出力に書くもの |
| --- | --- |
| `"あé"`、`"a\nb"`、`""`、`"%d %s"` | そのままの UTF-8 と改行 |
| `"x\xD800y"`、`"x\xDC80y"` | `xy`。サロゲートを捨てる |
| `"\0"` | `\0` を捨てた行と、`WARNING: previous trace message had null bytes` の行 |
| 途中で例外になる文字列（5,000 文字を超えた所） | 何も書かず、例外を投げる |
| `traceStack "st"`（プロファイルを付けないビルド） | `st` だけ |
| `traceEvent` などのイベントの関数 | 何も書かない。文字列は求めるので、`error` なら例外になる |

標準エラー出力を閉じて動かすと、GHC は書くことに失敗しても、値を返して続ける。

### 回数と順

`f n = trace …` を二度呼ぶ式、共有した値、使わない値、トップレベルの値、再帰、短絡、`IO` と `Maybe` の `traceM`、関数を引数で渡す式などを含む 3 本のプログラムを比べた。

| 動かしかた | GHC の `-O0` と比べた結果 |
| --- | --- |
| 試作。最適化ありと `--no-opt`、aarch64-apple-darwin | 3 本とも同じ |
| 試作。最適化あり、wasm32-unknown-unknown。`golem_host.rt_hput_bytes` を Node.js で渡す | 3 本とも同じ |
| 試作。最適化あり、wasm32-wasip1。同じ関数を渡す | 1 本だけを動かし、同じ |
| GHC の `-O1` | 2 本で、同じ引数の呼び出しをまとめ、書く回数が減る |

GHC の `-O1` では、`g 2 + g 2` の `g` が一度しか書かない。
GHC でも、書く回数は最適化で変わる。

mimoid の最適化が、同じ引数の呼び出しを一つにまとめるのは、`TotalPure` と判定した関数だけである（`crates/mimoid-ir/src/mssa/cfg.rs:1159-1167`）。
関数の値を呼ぶ式は、その判定にならない（`crates/mimoid-ir/src/mcore/purity.rs:233-239`）。
`unsafePerformIO` は、動作を表す関数の値を呼ぶ式になる（`languages/haskell/src/lower.rs:2941`）ので、`trace` を使う関数はまとめられない。

### 今の `hPutStr` との違い

| 場合 | 今の `hPutStrLn stderr` | GHC の `trace` |
| --- | --- | --- |
| サロゲート | `U+FFFD` を書く | 捨てる |
| `\0` | 書く | 捨てて警告する |
| 標準エラー出力が閉じている | 例外。捕まえなければ終了コード 133 | 失敗を無視する |

[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) の、まだ実装していない部分は、サロゲートを書く `hPutStr` を例外にし、長い文字列を 2,047 文字ごとに区切って書く。
どちらも、`trace` の動作とは違う。

## 実装すること

### 1. モジュールと名前

基本ライブラリに `Debug.Trace` を足し、上の表の 17 個の名前を全て公開する。
型は GHC と同じにする。
コンパイラと実行時の側は変えない。

### 2. 書く先と中身

`traceIO` は、文字列を終わりまで求めてから、一度の `rt_hput_bytes` で、標準エラー出力（番号 `2`）に、文字列と改行を書く。
ほかの、標準エラー出力に書く関数は、全て `traceIO` を使う。

書く前に、次のとおり変える。

- サロゲートを捨てる。
- `\0` を捨てる。捨てたときは、続けて `WARNING: previous trace message had null bytes` の行を書く。

符号は、いつも UTF-8 とする。
`stderr` に `hSetEncoding` で決めた符号は使わない。
書くことに失敗しても無視し、値を返す。

`traceStack` は、`trace` と同じに書く。
mimoid は、呼び出しの経路を記録しないためである。
プロファイルを付けない GHC と、出力は同じである。

wasm では、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) と 0196 の、`stderr` への `hPutStr` と同じ道で書く。
ホストが `golem_host.rt_hput_bytes` を渡すときは、番号 `2` で呼ぶ。
0196 の `Wasi` の設定では、`fd_write` で書く。
新しいホスト効果は足さない。
wasm32-unknown-unknown のホストは、番号 `2` の行を、ブラウザのコンソールなどの好きな所に出せる。

### 3. 書く回数と順

`trace s e` は、値を求めるときに、`s` を書いてから `e` を求める。
一度求めた値は、もう一度使っても書かない。
使わない値は書かない。

書く回数と順は、GHC の `-O0` と同じにし、最適化の有無と出力の対象で変えない。
GHC は回数を約束しないが、mimoid では、最適化の誤りを探すために `--no-opt` と比べられることを優先する。
今の最適化はこの性質を満たすので、変えない。
後の ADR が最適化を足すときは、試験でこの性質を確かめる。

mimoid は書くバイトをためないので、標準出力と標準エラー出力の行は、書いた順に並ぶ。
GHC は標準出力をためるので、二つを同じ所に出すと、並びが違うことがある。

### 4. イベントの関数

`traceEvent`、`traceMarker` とその仲間は、文字列を終わりまで求め、何も書かない。
`flushEventLog` は、何もしない。
イベントの記録を取らない GHC の実行と同じである。

### 仕様書

[仕様](../specifications.md)の標準のライブラリの表に、`Debug.Trace` の行を足す。
書く先、書く回数、失敗を無視することを書く。

## 実装しないこと

- イベントの記録の形式と、それを読む道具。
- `traceStack` で呼び出しの経路を示すこと。
- GHC の `-O1` に合わせて、書く回数を減らすこと。
- `putTraceMsg` を使ったときの警告。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Debug/Trace.hs
traceIO :: String -> IO ()
trace :: String -> a -> a
trace s e = unsafePerformIO (traceIO s >> return e)
```

公開の Rust の型は変えない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 標準エラー出力に書くバイト列は、GHC 9.10.3 の `-O0` と同じである。
- I2: 書く回数と順は、最適化ありと `--no-opt`、ネイティブと wasm で同じである。
- I3: `traceIO` は、文字列の全てを求めてから書く。途中で例外が起きれば、何も書かない。
- I4: 書くことに失敗しても、例外にせず、値を返す。
- I5: イベントの関数は、何も書かない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `""`、`"a\nb"`、`"あé"`、`"%d %s"` | 文字列と改行 | I1 |
| `"\0"`、`"x\xD800y"` | 空の行と警告の行、`xy` | I1 |
| 共有した値を二度使う、同じ引数で二度呼ぶ | 一度、二度 | I1, I2 |
| 関数を引数で受けて `g 2 + g 2` を求める | 二度 | I1, I2 |
| 使わない値、短絡で求めない値 | 書かない | I1, I2 |
| トップレベルの値を二度使う | 一度 | I1, I2 |
| `trace (trace "inner" "outer") (trace "value" 7)` | `inner`、`outer`、`value` の順 | I1, I2 |
| 5,000 文字の後で例外になる文字列 | 何も書かず、例外 | I3 |
| 標準エラー出力を閉じて動かす | 値を返して、終了コード 0 | I4 |
| `traceEvent "ev" 1`、`traceEvent (error "boom") 1` | 何も書かずに `1`、例外 | I5 |

## 受けいれ条件

- A1: 不変条件の表の結果が、期待のとおりになる。
- A2: [ADR 0223](0223-read-the-rest-of-haskell-2010-patterns.md) の `lazy binds share` が、GHC と一致する。
- A3: 公開の 17 個の名前が、GHC の型を注釈にした参照で、型検査を通る。
- A4: 既存の試験が通る。`Debug.Trace` を import しないプログラムの mCore は変わらない。

## テスト設計

`languages/haskell/tests/adr0291.rs` に、次の試験を置く。
期待の値は GHC 9.10.3 の `-O0` で作り、`languages/haskell/tests/fixtures/trace/` に置く。

- `adr0291_i1_i3_messages_match_ghc`: 文字列の種類ごとに、標準エラー出力のバイト列を比べる。
- `adr0291_i2_number_and_order_do_not_depend_on_optimization`: 「回数と順」の 3 本を、最適化の有無で、ネイティブと wasm で動かす。
- `adr0291_i4_closed_stderr_is_ignored`: 標準エラー出力を閉じたネイティブの実行形式で確かめる。
- `adr0291_i5_events_write_nothing`

A2 は、`adr0223.rs` の除外の一覧から `lazy binds share` を外して確かめる。

## トレードオフ

### 書く回数を GHC の `-O0` に合わせる

| 案 | 良い所 | 悪い所 |
| --- | --- | --- |
| `-O0` に合わせ、最適化で変えない（この案） | 期待が一つに決まる。最適化の誤りを、書く回数の違いで見つけられる | `trace` を使う関数は、まとめられない分だけ遅い |
| 回数を約束しない | 最適化の自由が増える | 試験の期待が、最適化の版で変わる |

`trace` を使わない関数の最適化には影響しない。

### `hPutStrLn stderr` をそのまま使う

試作はこの形で、よくある文字列では GHC と一致した。
しかし、閉じた標準エラー出力で止まり、0196 の残りを実装した後はサロゲートで例外になる。
調べるために足した `trace` が、プログラムの結果を変えることになるので、採らない。

### 一般のコードに役立つか

import するパッケージは 157 個のうち 8 個で、少ない。
モジュール一つで済み、コンパイラを変えないので、費用も小さい。
利用者が自分のプログラムを調べるときにも使える。

## 参考文献

- [Debug.Trace（base 4.20.2.0）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Debug-Trace.html)
