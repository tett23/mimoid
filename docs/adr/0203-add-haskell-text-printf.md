# ADR 0203: Haskell の `Text.Printf` を、base のソースから作る

Status: accepted-pending

## 文脈

mimoid は、`Text.Printf` を持たない。
`printf` は、引数の数が決まっていない関数を、型クラスだけで作ったものである。
デバッグの表示や、桁をそろえた出力に広く使われる。

golem は、試験のほかの 12 個のファイルで `printf` を使う。
その多くは、`%02x`、`%04X`、`%010d` のような、PDF の数の表記である。
golem-layout が使う toml-parser も、`printf` を使う。

この ADR は、base 4.20 の `Text.Printf` を足す。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（base 4.20.2.0、text 2.1.3）である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、試験も含むソースで `Text.Printf` を import するのは 24 である。
書式の文字列を `printf` の直後に書いた所から、書式の指定を数えた。
試験の中のものも含む。

| 指定 | golem | 157 パッケージ |
| --- | ---: | ---: |
| `%x`、`%X`（幅と 0 埋めを含む） | 34 | 27 |
| `%d`、`%i`（同じ） | 16 | 19 |
| `%s`（幅を含む） | 2 | 60 |
| `%f`（桁の指定を含む） | 1 | 15 |
| `%c`、`%%` | 2 | 1 |

`PrintfArg` のインスタンスか `formatArg`、`formatString` を使うパッケージもある。

### ソース

base の `Text.Printf` は 919 行で、コメントを除くと 442 行である。
`Generic` も、GHC の内部の表現も使わない。
ライセンスは BSD-3 の形のものである。

今の mimoid に無いのは、次のものである。

| 使うもの | 足す ADR |
| --- | --- |
| `instance (a ~ ()) => PrintfType (IO a)` の `~` | [ADR 0221](0221-support-the-rest-of-ghc2021.md) |
| `Int8` から `Word64`、`Word` の別々のインスタンス | [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) |
| `Integer` と `Natural` の別々のインスタンス、64 ビットを超える計算 | [ADR 0175](0175-make-haskell-integer-exact.md) |
| `showEFloat`、`showFFloat`、`showGFloat` と、その `Alt` | [ADR 0181](0181-match-ghc-floating-point-functions.md) |
| `showIntAtBase`、`intToDigit`、`stripPrefix` | [ADR 0197](0197-complete-the-general-haskell-modules.md) |
| `errorWithoutStackTrace`、`ErrorCall` | [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) |

### 型検査と実行

無いものを自分で書いて補った写しを作り、コンパイルして実行した。

- `%d`、`%5d`、`%-5d`、`%05d`、`%+d`、`% d`、`%02x`、`%04X`、`%#x`、`%o`、`%b`、`%c`、`%s`、`%10s`、`%.2s` は、GHC と同じ結果になった。
- `IO` の中の `printf` と `hPrintf`、`String` を返す `printf` も、同じ結果になった。
- 負の `Int` の `%x` は、終了コード 133 になった。
  `Int` の最小の値の 2 倍を足す計算が、64 ビットの `Integer` で溢れるためと見られる（推測）。
- 小数は、写しで表示の関数を仮のものにしたので、比べていない。

`IO` のインスタンスの `~` は、写しでは使えず、`IO a` のまま、結果に例外を起こす値を返す形にした。
`~` を外して `IO ()` のインスタンスにすると、`do` の途中の `printf` が `no instance for 'PrintfType (IO t16)'` の誤りになる。

引数の数が決まっていない関数を作る型クラスは、`Text.Printf` を使わない小さな例で、今の mimoid でも GHC と同じ結果になる。

コンパイルの CPU 時間（`--emit mcor`）は、2.36 秒だった。

比較のプログラムは 12 本作った。
今の mimoid で出力が同じものは、上の型クラスの例の 1 本だけである。
残りの 11 本は、モジュールが無い誤りになる。

### `Text` の引数

text 2.1.3 は、`Data.Text` と `Data.Text.Lazy` に、`PrintfArg Text` のインスタンスを置く。
`Data.Text` を import すると、`Text.Printf` も読み込まれる。

## 実装すること

### 1. base のソースを取り込む

`Text.Printf` を、base 4.20 のソースから作り、`languages/haskell/lib/Text/Printf.hs` に置く。
公開の名前とインスタンスを、全て持つ。

手順は、[ADR 0199](0199-complete-haskell-containers.md) の 1 節と同じである。
`scripts/import-time.sh`（[ADR 0202](0202-add-haskell-data-time-and-data-fixed.md)）が base の `Data.Fixed` を作るので、base から取り込むモジュールの一覧に、このモジュールを足す。
0202 より先に入れるときは、base だけを扱う `scripts/import-base.sh` を作り、0202 がそれを使う。

変えてよいのは、次の二つだけである。

- `GHC.Internal.` で始まる import を、公開のモジュールの名前に変えること。
- 2 節の二つのインスタンスと、それに要る `Data.Text` と `Data.Text.Lazy` の import を足すこと。

二つとも、`scripts/base-text-printf.patch` に書き、スクリプトが当てる。

### 2. `Text` のインスタンス

正格と遅延の `Text` の `PrintfArg` のインスタンスは、`Text.Printf` の側に置く。
`formatArg txt = formatString (unpack txt)` である。

text と同じく `Data.Text` の側に置くと、`printf` を使わない多くのプログラムも、このモジュールを読み込む。
`printf` を呼ぶプログラムは必ず `Text.Printf` を import するので、見える範囲は変わらない。
`Text.Printf` を import しないプログラムが、このインスタンスを使うことはない。

[ADR 0198](0198-complete-haskell-text-and-bytestring.md) が `Data.Text.Lazy` を直す前でも、今の `Data.Text.Lazy` で足せる。

### 3. 段

段は一つで、調査の表の六つの ADR の後に入れる。
0197 は、段 3 まで入っていればよい。
0221 は、インスタンスの文脈の `~` を足す段まで入っていればよい。

### 仕様書

[仕様](../specifications.md)の Haskell の基本ライブラリの表に、`Text.Printf` と、`Text` のインスタンスの場所を書く。

### ほかの ADR との関係

- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が決める `ErrorCall` を、書式の誤りで投げる。
- [ADR 0181](0181-match-ghc-floating-point-functions.md) の小数の表示をそのまま使う。
  この ADR では、小数の表示を作らない。

## 実装しないこと

- 書式の文字列を、コンパイルのときに調べること。
  GHC もしない。
- 書式の文字列が定数のときに、専用の関数に展開すること。
  遅いと分かったときに、別に決める。
- `Text` を直接に返す `printf`。
  base にも text にも無い。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Text/Printf.hs (from base 4.20)
class PrintfType t where
  spr :: String -> [UPrintf] -> t
class PrintfArg a where
  formatArg :: a -> FieldFormatter
  parseFormat :: a -> ModifierParser
```

`PrintfType` と `HPrintfType` のメソッドは、base と同じく公開しない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 全ての書式の指定、幅、桁、符号、`#`、長さの指定の結果は、base 4.20 と一致する。
- I2: `do` の途中の `printf` は、型の注釈なしで `IO ()` として動く。
- I3: 引数が足りない、多すぎる、書式の文字が誤っているときは、base と同じ文面の `ErrorCall` を投げる。
- I4: `Text.Printf` を import しないプログラムは、このモジュールを読み込まない。
- I5: 取り込みのスクリプトをもう一度動かすと、コミットしたファイルと同じものができる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `printf "[%06d][%+06d][%.3d]" (-42) 42 7` | `[-00042][+00042][007]` | I1 |
| `printf "%x %u" (-1 :: Int) (-1 :: Int)` | `ffffffffffffffff 18446744073709551615` | I1 |
| `printf "%x" (-1 :: Int16)`、`printf "%hhx" (-1 :: Int)` | `ffff`、`ff` | I1 |
| `printf "%*d" 6 42`、`%-*d`、`%.*f` | GHC と同じ | I1 |
| `0`、`-0.0`、`1/0`、`2.675`、`1.0e22` に、`%f`、`%.2f`、`%e`、`%g` | GHC と同じ | I1 |
| `printf "%V"` と、利用者の `PrintfArg` のインスタンス | GHC と同じ | I1 |
| `printf "%s" (T.pack "ab")` | `ab` | I1 |
| `do { printf "a\n"; printf "%d\n" n; return n }` | 動く | I2 |
| `printf "%d %d" 1`、`printf "%q" 1`、`printf "x" 1` | base の文面の例外 | I3 |

## 受けいれ条件

- A1: 12 本のプログラムの出力が、GHC と一致する。
- A2: 書式の文字 16 個（`c`、`s`、`v`、`d`、`i`、`u`、`x`、`X`、`o`、`b`、`e`、`E`、`f`、`F`、`g`、`G`）、長さの指定 6 通り（無し、`hh`、`h`、`l`、`ll`、`L`）、幅と桁の組 6 通り、フラグの組 8 通りと、整数と小数の境界の値を組み合わせた表の出力が、GHC の出力のファイルと一致する。
- A3: A1 と A2 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: `printf "%02x"` を 10 万回使って文字列を作るプログラムの CPU 時間を、記録する。
  上限は決めない。

A4 は、`docs/benchmarks/` に記録する。

## テスト設計

12 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0203/programs.txt` にある。
`languages/haskell/tests/fixtures/printf/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0203.rs` に、次の試験を置く。

- `adr0203_i1_matches_base`
- `adr0203_i1_text_arguments`
- `adr0203_i2_printf_in_do`
- `adr0203_i3_error_messages`
- `adr0203_i4_not_loaded_without_import`
- `adr0203_i5_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| base のソースを取り込む（この案） | 約 440 行。書き換えは import と、`Text` のインスタンスだけ | base と同じ、文字のリストの計算 | BSD-3 の表示 |
| 自分で書く | 書式の細かい決まりを、自分で試験する | 整数の経路を速くできる | 無し |
| golem の側で、`printf` を使わない形に書き直す | mimoid は変わらない。golem の 12 個のファイルが変わる | 速い | 無し |

写しが、書き換えのほとんど無い形で動いたので、取り込むほうを選ぶ。

### 一般のコードに役立つか

一般のコードに役立つ。
157 パッケージのうち 24 が使い、小さなプログラムでもよく使う関数である。

### 先に要る ADR を待たずに、整数と文字列だけを入れる案

`Int` と `String` だけなら、今の mimoid でも動く。
ただし、`Word8` の `%x` や小数が、違う結果か誤りになる。
正しくない結果を出す間を作らないため、待つ。

## 参考文献

- [Text.Printf（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Text-Printf.html)
- [Data.Text のソース（text 2.1.3）](https://hackage.haskell.org/package/text-2.1.3/docs/src/Data.Text.html)
