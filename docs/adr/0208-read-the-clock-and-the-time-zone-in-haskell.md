# ADR 0208: Haskell の `getCurrentTime`、`getPOSIXTime`、`getTimeZone` を足す

Status: accepted-pending {"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0196-write-haskell-handles-to-their-own-files.md","docs/adr/0202-add-haskell-data-time-and-data-fixed.md","docs/adr/0220-evaluate-haskell-top-level-values-once.md"]}

## 文脈

[ADR 0202](0202-add-haskell-data-time-and-data-fixed.md) は、time 1.12.2 を足す。
ただし、現在の時刻と、機械の時間帯を読む関数は、別の ADR で決めるとした。

時計を読むには、OS に尋ねる仕組みが要る。
mimoid には、実行形式の作りかたが複数あり、それぞれで OS の呼びかたが違う。
一つだけを直すと、ほかの作りかたのプログラムが、動かしたときに止まる。
この ADR は、作りかたと OS の全ての組について、動きを決める。

golem の製品と試験は、これらの関数を使わない。
そのため、外部のパッケージが実際に呼ぶ三つの関数だけを足す。

## 調査した事項

調べた版は、mimoid main `d38130c` のリリースビルド、GHC 9.10.3、time 1.12.2 である。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使われかた

golem の全体が固定する外部の 157 パッケージのうち、時計か時間帯の関数の名前がソースにあるのは、0202 の数えかたで 14 個である。
注釈の中だけのものを除いて、呼び出しを数え直した。

| 関数 | 製品のコードで呼ぶ | 試験とベンチマークだけで呼ぶ |
| --- | --- | --- |
| `getCurrentTime` | extra、http-client、uuid | blaze-builder、random、serialise、toml-parser |
| `getPOSIXTime` | splitmix | 無し |
| `getTimeZone` | zip-archive | unix-time |

ほかの、0202 が外した名前（`getSystemTime`、`getTime_resolution`、`taiClock`、`getCurrentTimeZone`、`getZonedTime`、`utcToLocalZonedTime`）を呼ぶパッケージは無い。

### time の読みかた

time は、時計を `clock_gettime` で読む。
Windows では `GetSystemTimeAsFileTime` を使う。
時間帯は、C の `localtime_r` で読む。
`localtime_r` は、環境変数 `TZ` と `/etc/localtime` から時間帯を決め、その地域の決まりをファイルから読む。

### 実行形式の作りかた

| 作りかた | OS の呼びかた | 知らない操作 |
| --- | --- | --- |
| `mimoid-hs` の実行形式 | C の `shim.c`（`languages/common/src/cli.rs`） | 黙って `0` を返す（`cli.rs:343`） |
| `EmitKind::Exe` | `__mimoid_standalone_host_dispatch`。Linux は直接のシステムコール、macOS は `libSystem` の関数、Windows は非対応の値を返すだけ | `NATIVE_ERR_HOST_EFFECT` で止まる |
| wasm32 | `golem_host` から読み込む | 読み込みの誤り |

emet は、`EmitKind::Exe` を使う（emet の `src/compiler/mod.rs:131`）。
Linux の `EmitKind::Exe` は C のライブラリを使わないので、`localtime_r` を呼べない。

[ADR 0196](0196-write-haskell-handles-to-their-own-files.md) は、環境変数を読む `lookupEnv` と、wasm で WASI の関数を使う設定 `Wasi` を足す。
0196 の新しい操作は、`EmitKind::Exe` ではビルドの誤りになる。

### 時間帯のファイルを自分で読む試作

時間帯のファイルの形式は、RFC 9636 が決めている。
これを読む約 100 行の Haskell を書き、今の mimoid でコンパイルした。
ファイルは、`Data.ByteString.readFile` で読んだ。

`/usr/share/zoneinfo` の 599 個の全てについて、1874 年から 2087 年の 28 の時刻で、時差、夏時間、名前を `getTimeZone` と比べた。

| 結果 | 個数 |
| --- | ---: |
| 一致 | 16,766 |
| 違う | 6 |

違ったのは、`America/Nuuk` など 3 個の、2039 年と 2087 年だけである。
これらのファイルの決まりは `<-02>2<-01>,M3.5.0/-1,M10.5.0/0` で、切り替えの時刻に負の数を使う。
Python の `zoneinfo` は、試作と同じ答えを返した。
macOS の `localtime_r` が、負の時刻を正しく扱わないためと見られる（推測）。

`TZ` の値の扱いを、GHC で確かめた。

| `TZ` | `getTimeZone` の結果 |
| --- | --- |
| 無い | `/etc/localtime` の時間帯 |
| 空の文字列、`:` | `UTC` |
| `Europe/Berlin`、`:Europe/Berlin` | その地域 |
| `/usr/share/zoneinfo/Asia/Kolkata` | そのファイル |
| `JST-9`、`EST5EDT,M3.2.0,M11.1.0` | 書かれた決まり |
| `Nope/Zone` | `UTC` |

試作を、ファイルを一度だけ読んで表に直す形に書き直し、もう一度比べた。
599 個のファイルの全ての切り替えの、直前と直後の 81,576 個の時刻で、GHC との違いは無かった。
この比べは、試作を GHC でコンパイルして行った。
mimoid でコンパイルした試作は、599 個のファイルのそれぞれ 539 個の時刻で、GHC でコンパイルした試作と同じ結果になった。

`TZ` に決まりを書いた値では、次が GHC と違う。
macOS の列は動かした結果である。
Linux の列は glibc 2.39 のソース（`time/tzset.c`）を読んだだけで、動かしていない。

| `TZ` | この ADR | macOS の GHC | Linux の GHC（推測） |
| --- | --- | --- | --- |
| `:JST-9` | `JST`、540 分 | `UTC` | `JST`、540 分 |
| `XXX5YYY`（夏時間の決まりが無い） | 米国の今の決まりを、全ての年に使う | 2037 年までは米国のその年の決まり、後は標準時だけ | `posixrules` のファイルがあればそれ、無ければこの ADR と同じ |
| `AB3`、` JST-9`、`JST-9 `（形に合わない） | `UTC` | `AB`、` JST`、`JST` | 未確認 |
| `XST5XDT,M3.2.0/-30,M11.1.0/16`（負の時刻） | 決まりのとおり | `UTC` | 未確認 |
| 1970 年 1 月 1 日までの夏時間 | 使う | 使わない | 未確認 |
| `Nope/Zone`、`PDT` | `UTC` | `UTC` | 時差は 0、名前は `Nope`、`PDT` |

## 実装すること

### 1. 時計を読む操作

ホスト効果 `rt_clock_now` を足す。
引数は無く、1970 年 1 月 1 日の UTC からのナノ秒を、`i64` で返す。
読めないときは、`i64` の最小の値を返す。
この値は 1677 年に当たるので、本当の時刻とは重ならない。
`0` は 1970 年の時刻なので、読めない印には使わない。
`shim.c` は、知らない操作に `0` を返すので、`rt_clock_now` の行を書き忘れると、1970 年の時刻になる。
A1 の試験が、2023 年より後の時刻であることを確かめる。

`languages/common/src/ir.rs` に、`rt_file_size_host_effect` と同じ形の宣言を足す。
`purity` は `MutOrHostEffect` とし、二度の読み取りを一つにまとめない。
使わないプログラムには、宣言も読み込みも出さない。

| 作りかた | 対象 | 読みかた |
| --- | --- | --- |
| `mimoid-hs` の `shim.c` | macOS、Linux | `clock_gettime(CLOCK_REALTIME)` |
| 同じ | Windows | `GetSystemTimeAsFileTime`。1601 年からの 100 ナノ秒の数を直す |
| `EmitKind::Exe` | Linux AArch64 | システムコール `clock_gettime`（113） |
| 同じ | Linux x86_64 | システムコール `clock_gettime`（228） |
| 同じ | macOS AArch64 | `libSystem.B.dylib` の `_clock_gettime` を、使うときだけ読み込む |
| 同じ | Windows x86_64 | 非対応。読めないときの値を返す |
| wasm32、0196 の `Wasi` | wasm32-wasip1 の実行形式 | `clock_time_get`（時計の番号 0） |
| wasm32、0196 の `Import` | ほかの wasm32 | `golem_host.rt_clock_now` を読み込む |

Linux の `EmitKind::Exe` は、vDSO を使わず、毎回システムコールを呼ぶ。
理由と費用は「トレードオフ」に書く。

時計は、利用者や時刻の同期で、後ろに戻ることがある。
`getCurrentTime` は読んだ値をそのまま返し、戻らないようには直さない。
これは time と同じである。

wasm の試験の道具（`languages/common/src/harness.rs`）は、`BigInt(Date.now()) * 1000000n` を返す。

### 2. `getCurrentTime` と `getPOSIXTime`

0202 が取り込む time のソースの `getSystemTime` を、`rt_clock_now` で書く。
`getCurrentTime` と `getPOSIXTime` は、time のソースのままとする。
`getSystemTime` は、内部のモジュールだけに置き、`Data.Time.Clock.System` からは公開しない。

読めないときは、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の `IOException` を投げる。
種類は、0196 の番号 `-3` と同じ `unsupported operation` とする。
ある決まった時刻を返して、続けることはしない。

### 3. `getTimeZone`

`getTimeZone` は、時間帯のファイルを Haskell で読んで求める。
`localtime_r` は、どの対象でも使わない。
新しいホスト効果も足さない。

次の順で決める。

1. `lookupEnv "TZ"` を読む。
2. 無ければ、`/etc/localtime` を読む。
3. あれば、先頭の `:` を除く。
   空なら `UTC` とする。
4. `/` で始まればそのファイルを、ほかなら `/usr/share/zoneinfo/` の下のファイルを読む。
5. そのファイルが無いか、ディレクトリか、形式が違うときは、`TZ` の値を、下の表の決まりとして読む。
6. どれでもなければ、`UTC` とする。`TZ` が無く、`/etc/localtime` も無いか、形式が違うときも、`UTC` とする。

ファイルは、RFC 9636 のとおりに読む。
版が 2 以上なら、64 ビットの表と、終わりの決まりを使う。
ファイルの長さと個数が合わないときは、形式が違うものとして扱う。
秒の付く時差は、time と同じく、分へ切り下げる（`div`）。

`TZ` とファイルの終わりの決まりは、次の文法で読む。
形に合わない値、範囲の外の値、後ろに文字が余る値は、決まりでないとする。

| 部分 | 形 |
| --- | --- |
| 全体 | `標準時の名前 時差 [夏時間の名前 [時差] [,始まり,終わり]]` |
| 名前 | 英字 3 文字以上か、`<` と `>` で囲んだ、英数字と `+`、`-` の 1 文字以上 |
| 時差 | `[+-]時[:分[:秒]]`。時は 0〜167、分と秒は 0〜59。正の数は西。夏時間の時差が無ければ、標準時より 1 時間進める |
| 始まり、終わり | `Mm.w.d`（月 1〜12、週 1〜5、曜日 0〜6）、`Jn`（1〜365、2 月 29 日を数えない）、`n`（0〜365）。どちらも無ければ `M3.2.0,M11.1.0` |
| 切り替えの時刻 | `/` の後に、時差と同じ形。無ければ 2 時 |

読んだ結果は、`TZ` の値と一緒に、プログラムに一つだけ持つ。
呼ぶたびに `TZ` を読み、前と同じなら、ファイルを読み直さない。
`TZ` が変われば読み直す。
動いている間に `/etc/localtime` やファイルが変わっても、気付かない。
例外になったときは、結果を持たない。
置き場所は、内部のモジュールの一番上の `IORef` とするので、[ADR 0220](0220-evaluate-haskell-top-level-values-once.md) が先に要る。

ファイルを読む許可が無いときは、`permission denied` の `IOException` を投げる。
ファイルか環境変数を読む操作が `unsupported operation` で失敗したときも、その `IOException` をそのまま投げ、`UTC` にはしない。
ただし、`TZ` の値が決まりの形なら、ファイルを読めない環境でも、その決まりを使う。
機械の時間帯が分からないことと、時間帯が `UTC` であることを、分けるためである。

| 作りかた | `getTimeZone` の動き |
| --- | --- |
| `mimoid-hs` の、macOS と Linux の実行形式 | 上の順で求める |
| `EmitKind::Exe` の全ての対象 | `lookupEnv` と同じく、ビルドの誤り。文面に `getTimeZone` を含める |
| Windows | `IOException` |
| wasm32、0196 の `Wasi` | `TZ` が空か、決まりの形なら求める。ほかは `IOException` |
| wasm32、0196 の `Import` | 0196 の `lookupEnv` と同じ扱い |

### 4. emet

emet の `EmitKind::Exe` では、1 節の実装で、`getCurrentTime` に届くモジュールも動く。
emet の wasm32-wasip1 の成果物は、`golem_host.rt_clock_now` を読み込む。

emet の仕様は、`golem_host` から読み込む関数を並べ、成功を偽る代わりの関数を emet の側に置かないと決めている。
その一覧に、`rt_clock_now` と、読めないときの値を足す。
この変更は、emet が mimoid の版を上げる PR で行う。
emet の側に、代わりの時計は置かない。

### 段

| 段 | 入れるもの | 先に要るもの |
| --- | --- | --- |
| 1 | 1 節と 2 節。`Wasi` の行を除く | 0202 の段 2、0190 |
| 2 | 3 節と、1 節の `Wasi` の行 | 段 1、0196 の段 2、0220 |

ステータスの `depends` は四つの ADR の全体を指すが、上の段が入れば始められる。
`Wasi` の行は、0196 の段 1 が入っていれば、段 1 と一緒に入れてよい。

### 仕様書

[仕様](../specifications.md)に、次を書く。

- `EmitKind::Exe` が知る操作の一覧に、`rt_clock_now` と、OS ごとの読みかた
- 時計が後ろに戻りうること
- `getTimeZone` が読むものの順、決まりの文法、結果を持つこと、作りかたごとの動き、GHC と違う値
- 0202 の足さない名前の一覧から、三つの名前を除くこと

### ほかの ADR との関係

- 0202 の 4 節が外した名前のうち、三つを足す。
  残りは、外したままにする。
- [ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) の表に、一つの操作を足す。
  Windows が非対応であることは、変えない。

## 実装しないこと

- `getSystemTime`、`getTime_resolution`、`taiClock`、`getCurrentTimeZone`、`getZonedTime`、`utcToLocalZonedTime` の公開。
  157 パッケージに、呼ぶものが無い。
  `getCurrentTimeZone`、`getZonedTime`、`utcToLocalZonedTime` は、この ADR の関数だけで書けるので、要るときに足せる。
- `System.CPUTime` と、単調に進む時計（`GHC.Clock`）。
  splitmix は `getCPUTime` も使うので、この ADR だけでは通らない。
- Windows の `EmitKind::Exe` の時計と、Windows の時間帯。
- うるう秒の表。
  時間帯のファイルにあっても、読み飛ばす。
- 環境変数 `TZDIR`。

## 型とデータ構造

```rust
// languages/common/src/ir.rs
/// Optional `golem_host.rt_clock_now`: nanoseconds since the Unix epoch, or `i64::MIN`.
pub fn rt_clock_now_host_effect() -> FrontendHostEffect;
```

```haskell
-- languages/haskell/lib/Data/Time/LocalTime/Internal/TZif.hs (not exposed)
type Zone = (Int, Bool, String)                    -- offset in seconds, summer time, name
data Table                                         -- the switches of a TZif file, and the rule after them
data Rule                                          -- a POSIX rule
table :: ByteString -> Maybe Table                 -- Nothing: not a TZif file
posixRule :: String -> Maybe Rule                  -- Nothing: not a POSIX rule
lookTable :: Table -> Int -> Zone
lookRule :: Rule -> Int -> Zone
```

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: `getCurrentTime` と `getPOSIXTime` は、呼ぶたびに時計を読む。
- I2: 時計を読めない環境では `IOException` になり、作った時刻を返さない。
- I3: 時間帯のファイルを使うときの `getTimeZone` の結果は、time 1.12.2 と一致する。
  ただし、切り替えの時刻が負の決まりは RFC 9636 に従い、macOS の GHC と違ってよい。
  `TZ` に決まりを書いたときは、OS によらず、3 節の文法のとおりの結果になる。
- I4: 時間帯を読めない環境と、ファイルを読む許可が無いときは、`IOException` かビルドの誤りになり、`UTC` にしない。
- I5: 壊れた時間帯のファイルでも、異常終了しない。
- I6: 三つの関数を使わないプログラムの出力は、`rt_clock_now` を含まず、変わらない。
- I7: `TZ` が同じ間、`getTimeZone` は時間帯のファイルを一度だけ読む。`TZ` が変われば、次の呼び出しから新しい値を使う。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `getCurrentTime` を二度 | 差の絶対値は 60 秒より短い。後ろに戻ることは誤りにしない | I1 |
| 時刻が変わるまで `getCurrentTime` を繰り返す | 終わる | I1 |
| `rt_clock_now` が `i64` の最小の値を返すホスト | `IOException` | I2 |
| `TZ=America/New_York` と、2021 年の 7 月と 1 月 | `EDT` の -240 分、`EST` の -300 分 | I3 |
| `TZ=Australia/Lord_Howe`、`TZ=Asia/Kolkata` | 30 分の夏時間、330 分 | I3 |
| `TZ=JST-9`、`TZ=`、`TZ=Nope/Zone` | `JST` の 540 分、`UTC`、`UTC` | I3 |
| 2087 年の `America/New_York` | ファイルの終わりの決まりを使う | I3 |
| `TZ=:JST-9`、`TZ=XXX5YYY` の 2050 年 7 月 | `JST` の 540 分、`YYY` の -240 分 | I3 |
| `TZ=AB3`、`TZ=XST5XDT,M13.1.0,M11.1.0`、`TZ=XST5:60` | `UTC` | I3 |
| `TZ` も `/etc/localtime` も無い | `UTC` | I3 |
| 許可の無いファイルを `TZ` で指す | `IOException`（`permission denied`） | I4 |
| `TZ` を `Asia/Tokyo` から `Europe/Berlin` に変えて、二度呼ぶ | それぞれの地域 | I7 |
| `EmitKind::Exe` で `getTimeZone` に届く | ビルドの誤り | I4 |
| 0196 の `Wasi` で、`TZ` が無い | `IOException` | I4 |
| 途中で切れたファイル、個数だけが大きいファイルを `TZ` で指す | `UTC` | I5 |
| `import Data.Time` だけをして、時計を使わない | `rt_clock_now` を読み込まない | I6 |

## 受けいれ条件

段 1 の後に確かめるもの:

- A1: 時計の 2 本のプログラムが、`mimoid-hs` の実行形式と `EmitKind::Exe` の両方で、GHC と同じ出力になる。
  対象は、aarch64-apple-darwin、Linux AArch64、Linux x86_64 とする。
- A2: 同じ 2 本が、`Import` の試験の道具で動く。
- A3: emet で、`getCurrentTime` に届く `lang = "haskell"` のモジュールを、`EmitKind::Exe` と wasm32-wasip1 で動かせる。emet の PR で確かめる。
- A4: Windows の `EmitKind::Exe` で、`getCurrentTime` が `IOException` になる。
- A5: Linux の `EmitKind::Exe` で、`getCurrentTime` の 1 回の時間を計り、記録する。上限は決めない。

段 2 の後に確かめるもの:

- A6: A1 の 2 本が、wasm32-wasip1 の `Wasi` の実行形式で動く。
- A7: macOS の `/usr/share/zoneinfo` の全てのファイルと、その切り替えの直前と直後で、`getTimeZone` が同じ機械の GHC と一致する。I3 の例外を除く。
- A8: `America/New_York` で `getTimeZone` を 10,000 回呼ぶ CPU 時間の平均が、2001 年の時刻でも 2065 年の時刻でも、1 回 0.2 ms を超えない。

## テスト設計

プログラムと試作は、この ADR を起案した作業ツリーの `.wip/mimoid-0208/` にある。
`programs.txt` は比較のプログラム、`Tz.hs` は初めの試作、`TzTable.hs` は表に直す試作、`CompareTable.hs` は切り替えの前後の比較、`TableTime.hs` は時間の計測、`AllM.hs` と `AllG.hs` は全ての時間帯の比較である。

`languages/haskell/tests/adr0208.rs` に、次の試験を置く。

- `adr0208_i1_clock_moves_forward`
- `adr0208_i1_standalone_exe_reads_the_clock`
- `adr0208_i2_unreadable_clock_is_an_exception`
- `adr0208_i3_zones_match_time`
- `adr0208_i3_tz_variable_forms`
- `adr0208_i4_unreadable_zone_is_not_utc`
- `adr0208_i5_broken_zone_files`
- `adr0208_i6_no_import_without_clock`
- `adr0208_i7_changed_tz_is_read_again`

`adr0208_i3_zones_match_time` は、時間帯のファイルを 11 個だけ試験の置き場所に写し、macOS の GHC 9.10.3 で作った期待の値と比べる。
`adr0208_i3_tz_variable_forms` の期待の値は、3 節の文法から手で決める。GHC の値は OS で違うからである。
機械のファイルの版で結果が変わらないようにするためである。
全てのファイルの比較は、手で動かす。

## トレードオフ

### 時間帯の読みかた

| 案 | 動く範囲 | 保守 |
| --- | --- | --- |
| ファイルを Haskell で読む（この案） | ファイルと環境変数を読める所の全て。OS で結果が変わらない | 約 150 行 |
| `localtime_r` を呼ぶホスト効果を足す | C のライブラリがある所だけ。Linux の `EmitKind::Exe` では使えない | 対象ごとの実装 |
| `getTimeZone` を足さない | 無し | 無し |

試作が全ての時間帯で確かめられたので、ファイルを読む案を選ぶ。
使うのは 2 個のパッケージだけなので、段 2 は、段 1 より後でよい。

### 読んだ結果を持つか

| 形（`America/New_York`） | 1 回の CPU 時間 |
| --- | ---: |
| 呼ぶたびにファイルを読む | 2.8〜3.1 ms |
| 表を持ち、ファイルにある時刻を引く（2001 年） | 0.006 ms |
| 表を持ち、終わりの決まりを使う（2065 年） | 0.09 ms |
| GHC | 0.02 ms 以下 |

mimoid は、[ADR 0233](0233-resolve-haskell-prefix-negation-by-fixity.md) の試作を足したリリースビルドで、負荷の高い手元で計った。

記録の行ごとに `getTimeZone` を呼ぶプログラムでは、読み直す費用が目立つ。
このため、結果を持つ。
代わりに、動いている間のファイルの変更には気付かない。
表は、`ByteString` のまま持たず、切り替えの木に直す。
`ByteString` を持って二分探索する形も試したが、1 回に約 0.4 ms かかった。原因は調べていない。

### Linux で vDSO を使う案

vDSO は、カーネルに入らずに時計を読むための、カーネルが渡すライブラリである。
使えば 1 回が数十ナノ秒、システムコールなら数百ナノ秒と見込む（推測。Linux では計っていない）。

`EmitKind::Exe` は C のライブラリを使わないので、vDSO を使うには、起動のときに渡される表から ELF を読み、関数を探す処理を、二つの CPU の機械語で書くことになる。
emet には Rust で書いたものがある（emet の `src/runtime/os.rs:413`）が、mimoid が出す機械語には使えない。
現在の時刻を短い間隔で読み続けるプログラムは、調べた範囲に見つかっていない。
このため、使わない。
A5 の値が見込みより大きければ、別の ADR で決め直す。

### `EmitKind::Exe` で時間帯も読めるようにする案

環境変数を読む操作を、三つの OS の機械語で書けば、動く。
0196 は、この作りかたに新しい操作を足さないと決めた。
今は、この作りかたで `getTimeZone` を使うものが見つかっていないので、0196 にそろえる。

`TZ` を読まずに `/etc/localtime` だけを見れば、今の操作だけで動く。
しかし、`TZ` を設定した利用者に、黙って違う時間帯を返すので、採らない。

### 一般のコードに役立つか

一般のコードに役立つ。
golem-layout と golem の製品には要らない。
この三つの関数を製品のコードで呼ぶ外部のパッケージは 5 個で、どれもほかの機能も要る。
計測の時間を表示するような、小さなプログラムには役立つ。
優先順位は低い。

## 参考文献

- [time 1.12.2](https://hackage.haskell.org/package/time-1.12.2)
- [RFC 9636: The Time Zone Information Format (TZif)](https://www.rfc-editor.org/rfc/rfc9636)
- [glibc 2.39 の `time/tzset.c`](https://github.com/bminor/glibc/blob/glibc-2.39/time/tzset.c)
- [POSIX.1-2024: Environment Variables, `TZ`](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html)
- [WASI preview 1](https://github.com/WebAssembly/WASI/blob/main/legacy/preview1/docs.md)
