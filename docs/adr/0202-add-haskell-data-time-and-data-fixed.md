# ADR 0202: Haskell の `Data.Time` と `Data.Fixed` を、time 1.12.2 と base のソースから作る

Status: accepted-pending

## 文脈

mimoid は、日付と時刻のモジュールを持たない。
golem は、`modules/` の 5 つのパッケージで `Data.Time` を使う。
使うのは、暦（`fromGregorian`、`toGregorian`、`showGregorian`）と、`parseTimeM` による読み取りである。
golem-layout が使う toml-parser も、`Data.Time` の型を値に持ち、`formatTime` と `parseTimeM` を使う。

この ADR は、GHC 9.10.3 が持つ time 1.12.2 の、暦、時刻の計算、書式、読み取りを足す。
現在の時刻と、機械の時間帯の取得は、別の ADR で決める。
time が使う `Data.Fixed` も足す。

time のソースには、今の mimoid が読めない書きかたが四つある。
どれも時刻に限らない Haskell の機能なので、あわせて直す。

`Text.Printf` は、別の ADR で決める。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルドと、GHC 9.10.3（base 4.20.2.0、time 1.12.2）である。
コードの場所は、main `d38130c` の中のものである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、試験も含むソースで `Data.Time` で始まるモジュールを import するのは 16 である。

| モジュール | パッケージ |
| --- | ---: |
| `Data.Time.Clock` | 12 |
| `Data.Fixed` | 11 |
| `Data.Time` | 10 |
| `Data.Time.Calendar` | 7 |
| `Data.Time.Clock.POSIX` | 6 |
| `Data.Time.Format` | 5 |
| `Data.Time.LocalTime` | 4 |

現在の時刻か時間帯を読む関数（`getCurrentTime`、`getPOSIXTime`、`getTimeZone` など）を使うのは、試験も含めて 14 パッケージである。
golem では、`docs/audits/` の 2 個の計測のプログラムだけが使い、製品と試験は使わない。
toml-parser では、ベンチマークのプログラムだけが使う。
peg-hs は使わない。

### 結果の違い

小さなプログラムを 13 本作り、GHC と比べた。
今の mimoid で出力が同じものは 2 本だった。
8 本は、`Data.Time` か `Data.Fixed` のモジュールが無い誤りになる。
残りの 3 本は、次の読めない書きかたである。

| 書きかた | mimoid |
| --- | --- |
| 小数点の無い指数の定数（`1e3`、`2e-3`、`5E+2`） | `unknown function 'e3'`、`unknown function 'e'` |
| パターンシノニムの組み立ての定義で、引数を省く（`where P = add2`） | `builder for pattern synonym 'P' takes 0 arguments, expected 2` |
| `deriving Ix` | `deriving Ix for 'C' is not supported (ADR 0049)` |

指数の定数は、`2e3` を `2` と `e3` の二つの字句に分けて読む。
字句の規則 `FloatTok` が、小数点を必ず求めるためである。

このほかに、公開と import の一覧の `pattern YearMonthDay` も、構文の誤りになる。
[ADR 0226](0226-export-haskell-names-written-with-a-qualifier.md) は、この形を足さないものに挙げている。

157 パッケージのうち、一覧に `pattern` を書くものは 14、小数点の無い指数の定数を使うものは 7、`Ix` を導くものは 7 である。
golem も、`modules/golem-tikz/src/Golem/Tikz.hs:1076` などで `1e-9` を使う。

### time のソース

公開のモジュールは 17 個である。
前処理してコメントを除いた `.hs` のファイルは 45 個、3,527 行である。
ライセンスは、GHC と同じ BSD-3 の形のものである。

C の関数を使うのは、時計の `gettimeofday`、`clock_gettime`、`clock_getres` と、時間帯の `get_current_timezone_seconds` だけである。
最後のものは、time の `cbits/HsTime.c` にある 51 行の関数である。

45 個のうち 37 個は、そのまま mimoid の構文解析を通る。
通らない 8 個の原因は、一覧の `pattern` が 6 個、`foreign import` が 2 個である。

`Data.Time.Calendar` は、`import Data.Time.Format ()` で、書式のインスタンスを読む。
このため、暦だけを使うプログラムも、ほとんどのモジュールを読み込む。

### 型検査と実行

無い名前を書き足した写しを作り、コンパイルして実行した。

| プログラムが使うモジュール | GHC と比べた結果 |
| --- | --- |
| `Data.Fixed` | 同じ |
| `Data.Time.Calendar` | 同じ |
| `Data.Time.Format`、`Data.Time.LocalTime`（日付と、時と分の書式と読み取り） | 同じ |
| `Data.Time.Clock`、`.Clock.POSIX`、`Data.Time.LocalTime` の計算 | 型検査は通る。秒の値が違う（`3660.00000-574837s`） |

最後の違いは、写しで使った `RealFrac` が、今の `Double` の `Rational` と、64 ビットの `Integer` で動くためと見られる（推測）。
1 日は 8.64 × 10^16 ピコ秒で、`Double` では正確に表せない。
[ADR 0175](0175-make-haskell-integer-exact.md) と [ADR 0188](0188-make-haskell-rational-exact.md) が、正確な `Integer` と `Rational` を足す。

写しで書き換えたのは、次の所である。

- `Read`、`Ix`、`NFData`、`Data` のインスタンスと、`Enum` の範囲のメソッドを除く。
- 一覧の `pattern` の字を除き、組み立ての定義に引数を足し、指数の定数に小数点を足す。
- クラスの文脈を持つ局所の型の注釈を除く。
- `RealFrac`、`Data.Ratio`、関数の `Functor` を、自分で書いて足す。
- `newtype Fixed (a :: k)` の種の注釈を除く。
- 時計と時間帯は、決まった値を返す関数に変える。

time が使う `Text.ParserCombinators.ReadP` は、base のソースを小さく書き換えたものが、GHC と同じ結果になった。
[ADR 0197](0197-complete-the-general-haskell-modules.md) の段 4 が、このモジュールを足す。

書式のプログラムのコンパイルの CPU 時間（`--emit mcor`）は、4.20 秒と 4.52 秒だった。
`main = print 1` は 1.75 秒である。

### 時計を読む仕組み

`mimoid-hs` が作る単独の実行形式は、C の `shim.c` を使わず、決まった 7 個の外の操作だけを知っている（[仕様](../specifications.md)、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)）。
時計と時間帯の操作は、その中に無い。
足すには、macOS、Linux、Windows、wasm のそれぞれで、読みかたと、読めないときの扱いを決める必要がある。
時間帯は、Linux の実行形式が C のライブラリを使わないので、`localtime_r` を呼べない。

## 実装すること

### 1. 読めない書きかたを直す

**指数の定数。**
字句の規則を、Haskell 2010 の `decimal exponent` の形に広げる。
`1e3`、`1E3`、`2e-3`、`5E+2` を、`1.0e3` と同じ、`Fractional` の定数として読む。
`e` の後に数字が続かないときは、今と同じく整数と名前に分ける。
`0x1e3` は、今と同じく 16 進の整数である。
パターンの中の定数にも使う。

**一覧の `pattern`。**
公開の一覧と import の一覧で、`pattern P` を読む。
一覧に `pattern P` を書いた名前は、パターンシノニムか、データの構築子でなければならない。
無い名前は、今の無い名前の誤りにする。
演算子の `pattern (:<|)` は、[ADR 0199](0199-complete-haskell-containers.md) の 6 節が足す。
同じ文法の規則に入れる。
`pattern` は、予約語にしない。

**パターンシノニムの組み立ての定義。**
`where` の中の組み立ての定義は、パターンシノニムと引数の数が違ってもよい。
型が合えばよく、余りの引数は結果の関数に渡す。
全ての等式で、引数の数は同じでなければならない。

**`deriving Ix`。**
構築子が引数を持たない型と、構築子が一つだけの型に、`range`、`index`、`inRange` を導く。
Haskell 2010 の 11 章の定義に従う。
それ以外の型は、誤りにする。

### 2. `Data.Fixed`

base 4.20 のソースから作り、公開の名前を全て持つ。

次のものは持たない。

- `KnownNat n => HasResolution n` のインスタンス。
  `Fixed 1000` のように、型の数で分解能を書くプログラムは、型の誤りになる。
- `Data` のインスタンス。

`Fixed` と `HasResolution` の引数の種は、`Type` だけとする。
この違いを、[仕様](../specifications.md)に書く。

0197 は、`Data.Fixed` を足さないものに挙げている。
この ADR は、time が使うので足す。

### 3. time のソースを取り込む

time 1.12.2 の公開の 17 のモジュールと、その中のモジュールを、`languages/haskell/lib/` に置く。

`scripts/import-time.sh` が、0199 の 1 節と同じ手順で作る。
配布物の SHA-256 は `dba0b047a230e823ce08007b4a6c2cd0a1e9e899c148b72019511c0b71ebaf1e` である。
`__GLASGOW_HASKELL__` は定義しない。
`Data.Fixed` も、同じスクリプトで base のソースから作る。

`scripts/time.patch` に入れてよい変更は、次のものだけである。

- `NFData`、`Data`、`Lift` のインスタンスと、書き換えの規則を除くこと。
- 種の注釈を除くこと。
- `Data.Time.Clock.Internal.CTimeval`、`.CTimespec` と、`foreign import` の宣言と、4 節の関数を除くこと。
- 先に要る ADR が無い間、その名前とインスタンスを除くこと。
- 計測で遅いと分かった関数を、結果を変えずに書き直すこと。

`NFData` のインスタンスは、`Control.DeepSeq` を足す ADR の後に戻す。

### 4. 時計と時間帯の関数は公開しない

次の名前は、足さない。
使うと、名前が無い誤りになる。

- `getCurrentTime`、`getPOSIXTime`、`getSystemTime`、`getTime_resolution`、`taiClock`
- `getTimeZone`、`getCurrentTimeZone`、`getZonedTime`、`utcToLocalZonedTime`

`UTCTime`、`SystemTime`、`TimeZone`、`ZonedTime` の型と、値を渡して計算する関数は、全て足す。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節 | 無し |
| 2 | 2 節から 4 節 | 段 1 と、下の表の全て |

| 先に要る ADR | 理由 |
| --- | --- |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) | `Enum` の範囲のメソッド、`Int64` と `Word32` |
| [ADR 0175](0175-make-haskell-integer-exact.md) | ピコ秒の計算、`Int` と `Integer` の別々のインスタンス |
| [ADR 0181](0181-match-ghc-floating-point-functions.md) | `recip` |
| [ADR 0188](0188-make-haskell-rational-exact.md) | `Rational`、`Data.Ratio`、`RealFrac` |
| [ADR 0197](0197-complete-the-general-haskell-modules.md) の段 4 | `ReadP`、`deriving Read`、関数の `Functor` |
| [ADR 0221](0221-support-the-rest-of-ghc2021.md) の段 2b | クラスの文脈を持つ局所の型の注釈、型引数を使わない型の導出の文脈 |

### 仕様書

[仕様](../specifications.md)の Haskell の基本ライブラリの節に、次を書く。

- 足したモジュールと、time の版
- `Data.Fixed` の、型の数による分解能が無いこと
- 4 節の、足さない名前

### ほかの ADR との関係

- 0226 の「実装しないこと」の、`pattern` を書く形を、この ADR が足す。
  `type` を書く形は、0221 が足す。
- [ADR 0136](0136-haskell-pattern-guards-pattern-synonyms-and-view-patterns.md) の、組み立ての定義の引数の数の検査を緩める。
- 0197 の「実装しないこと」の `Data.Fixed` を、この ADR が足す。
- 0199 と、取り込みの手順と `NOTICE` を共有する。
- [ADR 0184](0184-call-c-functions-from-haskell.md) の `foreign import` は使わない。
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 11 節（`NumericUnderscores`）は、指数の `e` の直前にも `_` を許す。
  同じ `FloatTok` を変えるので、後に実装する側が、`1_e3` も指数の定数として読む。

## 実装しないこと

- time 1.14 の名前。
  GHC 9.10.3 の版だけを持つ。
- 現在の時刻と、機械の時間帯を読むこと。
  対象ごとの読みかたを、別の ADR で決める。
  emet のホストの関数の一覧も、その ADR で変える。
- 時間帯のデータベース（tz）を読むこと。
  time も持たない。
- `System.CPUTime` と、単調に進む時計（`GHC.Clock`）。
- `Fixed` の、型の数による分解能。
- `NumDecimals`。
  `1e3 :: Int` は、GHC の既定と同じく型の誤りである。

## 型とデータ構造

```haskell
-- languages/haskell/lib/Data/Fixed.hs (from base 4.20)
newtype Fixed a = MkFixed Integer

-- languages/haskell/lib/Data/Time/Calendar/Days.hs (from time 1.12.2)
newtype Day = ModifiedJulianDay { toModifiedJulianDay :: Integer }
```

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 小数点の無い指数の定数は、小数点を足した定数と同じ値である。
- I2: `pattern` という名前の変数を使うプログラムは、今と同じに動く。
- I3: 導いた `Ix` は、`index r i` が `range r` の中の `i` の位置と等しい。
- I4: 足したモジュールの公開の関数の結果は、base 4.20 と time 1.12.2 と一致する。
- I5: 足したモジュールは、ホストエフェクトを足さない。
- I6: `scripts/import-time.sh` をもう一度動かすと、コミットしたファイルと同じものができる。
- I7: 1 節の書きかたも、足したモジュールも使わないプログラムの出力は、変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `(1e3, 2e-3, 5E+2) :: (Double, Double, Double)` | `(1000.0,2.0e-3,500.0)` | I1 |
| `f 2 e`、`0x1e3`、`e3` という変数 | 今と同じ | I1、I7 |
| `1_e3`（0183 の 11 節の後、`NumericUnderscores` が有効なとき） | `1000.0` | I1 |
| `f pattern = pattern + 1` | 今と同じ | I2 |
| `import Data.Time.Calendar (pattern YearMonthDay)` と、パターンと式での使用 | GHC と同じ | I4 |
| `range`、`index`、`inRange` を、列挙の型と、二つのフィールドの型に | GHC と同じ | I3 |
| `fromGregorian 2023 2 31`、`fromGregorian (-5) 1 1` | `2023-02-28`、`-0005-01-01` | I4 |
| `UTCTime d 86400.5` の表示 | `23:59:60.5` | I4 |
| `%Q` で 12 桁の小数の秒を読む | 桁を落とさない | I4 |
| `parseTimeM` に `2026-02-29` | `Nothing` | I4 |
| `(-7.25) `div'` 2`、負の `Fixed` の表示 | GHC と同じ | I4 |
| 暦、書式、`UTCTime` の計算を使うプログラムを wasm にする | import が、`print` だけのプログラムと同じ | I5 |
| `getCurrentTime` を使う | 名前が無い誤り | I5 |

## 受けいれ条件

- A1: 13 本のプログラムのうち、その段までに入れたものを使うものの出力が、GHC と一致する。
  時計を読む `clock-io` の 1 本は、名前が無い誤りになる。
- A2: 1900 年から 2100 年の全ての日で、`toGregorian`、`toWeekDate`、`toOrdinalDate` と、逆の関数の結果をまとめた値が、GHC と一致する。
- A3: A1 と A2 が、aarch64-apple-darwin と wasm32-wasip1 で同じ結果になる。
- A4: 暦だけを使うプログラムのコンパイルの CPU 時間は、0197 の段 2 の後で、`main = print 1` の 2 倍を超えない。
  今の写しの 2.6 倍から、構文解析が無くなると見て決めた仮の値である。

A3 の wasm の分と A4 は、結果を待たずに issue に記録する仕組みにつなぐ。

## テスト設計

13 本のプログラムは、この ADR を起案した作業ツリーの `.wip/mimoid-0202/programs.txt` にある。
`languages/haskell/tests/fixtures/time/` に移し、GHC の出力を隣に置く。

`languages/haskell/tests/adr0202.rs` に、次の試験を置く。

- `adr0202_i1_exponent_without_point`
- `adr0202_i2_pattern_keyword_in_lists`
- `adr0202_i3_derived_ix`
- `adr0202_i4_matches_time_and_fixed`
- `adr0202_i4_pattern_builder_with_fewer_arguments`
- `adr0202_i5_no_host_effect`
- `adr0202_i6_import_script_is_reproducible`: 取得が要るので、毎回の CI ではなく、手で動かす。
- `adr0202_i7_no_change_without_time`

## トレードオフ

### 取り込むか、自分で書くか

| 案 | 保守 | 速さ | ライセンス |
| --- | --- | --- | --- |
| 前処理したソースを取り込む（この案） | スクリプトをもう一度動かす。約 3,500 行が増える | time と同じ計算 | BSD-3 の表示 |
| golem と toml-parser が使う 15 個の名前を自分で書く | 小さいが、書式と読み取りの細かい決まりを自分で試験する | 変わらない見込み（推測） | 無し |

書式の文字は多く、読み取りは、曖昧な入力や年の省略に細かい決まりがある。
写しが型検査を通り、暦と書式の結果も合ったので、取り込むほうを選ぶ。

### 一般のコードに役立つか

一般のコードに役立つ。
`Data.Time` は 157 パッケージのうち 16、`Data.Fixed` は 11 が使う。
ただし、14 パッケージは時計か時間帯を読むので、その ADR が入るまで通らない。
1 節の四つは、時刻と関わりなく、Haskell 2010 か GHC の機能の穴である。

### 時計と時間帯も、この ADR で足す案

小さなプログラムの多くは `getCurrentTime` を使うと見られる（推測）ので、無いと分かりにくい。
しかし、四つの対象ごとに読みかたと失敗の扱いを決める必要があり、emet のホストも変わる。
golem と toml-parser の製品のコードは使わないので、先に計算と書式だけを入れる。

### `Data.Time.Calendar` から書式の読み込みを外す案

暦だけのプログラムの読み込みが小さくなる。
しかし、GHC では、`Data.Time.Calendar` だけを import しても、`Day` の `FormatTime` のインスタンスが見える。
0197 の段 2 の構文木で、読み込みの費用の多くは無くなる見込みなので、変えない。

## 参考文献

- [time 1.12.2](https://hackage.haskell.org/package/time-1.12.2)
- [Data.Fixed（base 4.20）](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Fixed.html)
- [Haskell 2010 Report: 2.5 Numeric Literals](https://www.haskell.org/onlinereport/haskell2010/haskellch2.html)
- [Haskell 2010 Report: 11 Specification of Derived Instances](https://www.haskell.org/onlinereport/haskell2010/haskellch11.html)
- [GHC User's Guide: Pattern synonyms](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/pattern_synonyms.html)
