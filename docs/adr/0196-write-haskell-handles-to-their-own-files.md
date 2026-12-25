# ADR 0196: Haskell の `Handle` への入出力を、その `Handle` のファイルで行う

Status: superseded-pending [{"part":"失敗の番号に `-12` を、`Handle` の表に「使用中」の印を足し、`hClose` を待たせること","by":["docs/adr/0216-run-haskell-threads-and-processes.md"],"kind":"supplement"},{"part":"受けいれ条件 A6 のうち、1 文字の `putStr` が 10% を超えて遅くならないこと","by":["docs/adr/0318-record-the-cost-of-haskell-output.md"],"kind":"replace"}]

## 文脈

mimoid の Haskell では、`hPutStr stderr` が標準出力へ書く。
`hPutStr` が `Handle` を見ずに `putStr` を呼ぶためである（`languages/haskell/lib/System/IO.hs:28-32`）。
`Data.Text.IO` の `hPutStr` も、この関数を呼ぶ（`languages/haskell/lib/Data/Text/IO.hs:21-25`）。
検査とビルドは成功するので、利用者は、標準出力の結果に警告が混ざるまで気づけない。

`hPutBuilder` は、何も書かずに成功する（`languages/haskell/lib/Data/ByteString/Builder.hs:52-53`）。
wasm32-wasip1 の実行形式は、`main` を実行せずに終了コード `0` で終わる。

これらは、暫定の実装が残ったものである。
[ADR 0135](0135-expand-hs-base-library-for-peg-hs.md) は、標準エラー出力へ書く組み込みを足すまで、`stderr` を型だけ用意すると決めた。
その後、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) がバイト列を書く `rt_hput_bytes` を足したが、文字列の関数は変えなかった。

一方、`openFile`、`withFile`、`getArgs` などは無く、使うとビルドの誤りになる。
peg-hs のコマンドと言語サーバーは、これらを使う。

この ADR は、黙って違う動作を直し、peg-hs が使う入出力の関数を足す。
失敗は、[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の `IOException` にする。

## 調査した事項

GHC は 9.14.1（`-O0`、`LANG=en_US.UTF-8`）、mimoid は手元の実行形式を、aarch64-apple-darwin で使った。
「黙って違うもの」の表の mimoid の欄は、main の `0731243` をビルドした実行形式で動かした。
ほかの結果は、コミットを確かめていない手元の実行形式のものである。
標準出力と標準エラー出力は、別のファイルに受けた。

### 黙って違うもの

| 段 | プログラム | GHC | 今の mimoid |
| --- | --- | --- | --- |
| 1 | `hPutStr stderr "err"`、`hPutStrLn stderr` | 標準エラー出力へ書く | 標準出力へ書く |
| 1 | `TIO.hPutStrLn stderr` | 標準エラー出力へ書く | 標準出力へ書く |
| 2 | `hPutStr stdin "x"` | `IOException` | 標準出力へ書く |
| 1 | `B.hPutBuilder stdout (B.word8 65)` | `A` を書く | 何も書かない |
| 2 | `putStrLn` に `U+D800` を含む文字列を渡す | その前までを書き、`IOException` | `U+FFFD` に変えて書く |
| なし | `putStr ("ab\ncd" ++ error "x")` を `NoBuffering` で書く | `ab`、改行、`cd` を書いてから例外 | 何も書かずに例外 |
| なし | 同じ式を `LineBuffering` で書く | `ab` と改行を書いてから例外 | 何も書かずに例外 |
| 2 | 読む側が先に終わったパイプへ書き続ける | 終了コード `0` | シグナルで終わり、シェルから見て `141` |
| 1 | `print [stdin, stdout, stderr]` | `[{handle: <stdin>},…]` | `[Stdin,Stdout,Stderr]` |
| 1 | wasm32-wasip1 の `main = putStrLn …` | 計っていない | 何も書かず、終了コード `0` |

「段」は、直す段である。
「なし」は、「書くとき」の節のとおり `BlockBuffering` に合わせるので、GHC と違うまま残す行である。

表の最後の行は、`golem_host.rt_putstr` を node で渡して動かした。
`_start` は、引数の無い `main` という名前の関数だけを探す（`crates/mimoid-wasm/src/wasm/mod.rs:1067-1075`）。
Haskell の入口は `mimoid_entry` なので、見つからず、何もしない。
同じ成果物の `mimoid_entry` を直接呼ぶと、文字列を書いた。
`golem_host` を渡さない wasmtime 50.0.1 では、`unknown import: golem_host::rt_putstr` で起動できない。

標準出力を閉じて起動し、`putStrLn "a"` を呼ぶと、GHC も mimoid も、文面を出さず終了コード `0` で終わる。
GHC の `putStrLn` は、バイトをためるだけなので成功する。
その後の `hFlush stdout` は、`<stdout>: hFlush: invalid argument (Bad file descriptor)` の例外になる。

次のものは、GHC と同じだった。

- `BS.hPut` で標準出力と標準エラー出力へ書くこと。`BS.hGetSome` で標準入力を読むこと。
- `putStr` と `BS.hPut` を混ぜたときの、標準出力の中の順。
- `putStr "b"` の後に `error` で止まったとき、`b` が失われないこと。
- 標準出力がファイルのとき（`BlockBuffering`）、`putStrLn ("ab" ++ error "x")` が `ab` を書かないこと。

### ビルドの誤りになるもの

次の名前は、`unknown function` か `unknown module` で止まる。黙って違うことは無い。

- `System.IO` の `hFlush`、`hSetBuffering`、`hClose`、`hSetEncoding`、`hSetBinaryMode`、`hGetLine`、`hGetContents`、`hIsEOF`、`hPrint`、`withFile`、`openFile`
- `Prelude` の `readFile`、`writeFile`、`appendFile`、`getLine`、`getContents`、`interact`
- `System.Environment` の全て
- `Data.ByteString` の `writeFile`、`putStr`、`getContents`、`hGetContents`、`hGet`
- `Data.Text.IO` の `readFile`、`writeFile`、`hGetContents`

### GHC の動作

| 操作 | 結果 |
| --- | --- |
| 無いファイルを開く | `nope.txt: openFile: does not exist (No such file or directory)` |
| ディレクトリを `BS.readFile` で読む | `inappropriate type (is a directory)` |
| 書くために開いているファイルを、もう一度開く | `resource busy (file is locked)`。読む側だけが二つなら開ける |
| 閉じた `Handle` へ書く | `illegal operation (handle is closed)` |
| 読むだけの `Handle` へ書く、書くだけの `Handle` から読む | `illegal operation (handle is not open for writing)`、`(handle is not open for reading)` |
| `hClose` を二度呼ぶ | 二度目は何もしない |
| `bad.txt`（`61 FF 62`）を UTF-8 で読む | `hGetContents: invalid argument (cannot decode byte sequence starting from 255)` |
| `UTF-8//ROUNDTRIP` で `FF` を読む、`U+DCFF` を書く | `U+DCFF` になる、`FF` を書く |
| `hSetBinaryMode h True` の後に `U+3042` を書く | 下位 8 ビットの `42` を書く |
| `mkTextEncoding "NOPE"` | `mkTextEncoding: does not exist (unknown encoding:NOPE)` |
| `hWaitForInput stdin 0` | 読めるなら `True`、入力の終わりでは `end of file` の例外 |
| 引数 `a<FF>b` の `getArgs` | `a`、`U+DCFF`、`b` |
| `withFile f ReadMode hGetContents` の結果を後で読む | `illegal operation (delayed read on closed handle)` |

### 長い文字列を書く時間

今の `putStr` は、文字列の全体を 1 文字ずつつないでから書く（`languages/haskell/src/lower.rs:1562-1590`）。
1 行の文字列を `putStrLn` で書くと、CPU の時間は 5 万文字で 0.68 秒、10 万文字で 2.40 秒だった。
20 万文字は、30 秒の制限までに終わらなかった。
負荷の高い機械で 1 回ずつ計ったので、値は目安である。
時間は、文字の数の 2 乗に近い伸びかたをする。

### 使われている関数

golem `d28157602` と peg-hs `758ba17` の、試験を除くソースを文字列で検索した。

| 部分 | 使う関数 |
| --- | --- |
| peg-runtime | `B.hPutBuilder`（`Cbor/Direct.hs:100`、`362`） |
| peg-grammar | `BS.readFile`、`doesFileExist`、`pathIsSymbolicLink` |
| peg-lsp | `hSetBinaryMode`、`hSetBuffering`、`BS.hGetSome`、`BS.hPut`、`hFlush`、`hWaitForInput`、`TIO.hPutStrLn stderr` |
| peg-hooks | `withFile`、`hSetEncoding h utf8`、`TIO.hGetContents`、`TIO.hPutStr` |
| peg-cli | 上のもの、`mkTextEncoding "UTF-8//ROUNDTRIP"`、`getArgs`、`lookupEnv`、`BS.writeFile`、`BS.getContents` |
| golem-layout | `withFile`、`hSetEncoding`、`hGetContents'`（`Hyphenation/Embed.hs:18`）。`runIO` の中なので、コンパイルのときだけ動く |
| golem の残り | `hTell`、`withBinaryFile`、`openBinaryTempFile`、`hIsTerminalDevice`、`BS.hGet`、`B8.hGetLine`、`mkTextEncoding "SHIFT_JIS"`、`setEnv`、`getExecutablePath` |

golem-layout が使う golem の部品では、`golem-project` だけが入出力を使う。
`BS.readFile`（`Files.hs:36`）のほかは、`getFileSize`、`canonicalizePath` などの `System.Directory` の関数である。
`String` を遅延して読む `getContents`、`interact`、`hGetContents` は、両方の製品のコードに無かった。
`hGetContents` は、どれも `BS.` か `TIO.` の、遅延しない関数である。
`peg-hs` の `wasm/` は、バイト列を受け取って返す関数を公開する形で、`Handle` を使わない。

### `Handle` の状態の置き場所

`Handle` は、開いているか、どの文字の符号かという、変わる状態を持つ。
Haskell の側で `IORef` に置く方法を試した。

`r = unsafePerformIO (newIORef 0)` をモジュールの一番上に書き、二度 `modifyIORef` すると、GHC では `2` になるはずが、mimoid では `0` になった。
一番上の値を、使うたびに計算し直すためである。
[ADR 0220](0220-evaluate-haskell-top-level-values-once.md)（提案中）が、この誤りを扱う。
`stdout` は一番上の値なので、今の mimoid では、状態を `IORef` に置けない。

## 実装すること

### 範囲

最初の目標は、peg-hs と golem-layout である（指示者が 2026-12-23 に認めた）。
この ADR は、この目標に合わせて範囲を決める。

| 段 | 内容 | 0190 との順 |
| --- | --- | --- |
| 1 | 別の所へ書くか、何もしないものを直す。`hPutStr`、`hPutStrLn`、`hPutBuilder`、`show`、wasm32-wasip1 と wasm32-wasip2 の入口、標準の `Handle` を WASI の関数で読み書きすること | 0190 を待たずに実装できる |
| 2 | 残りの黙って違うもの（サロゲート、パイプ）を直し、peg-hs が使う関数と、失敗の種類を足す | 0190 の後に実装する |

golem の残りが使う関数は、「実装しないこと」に置く。

### `Handle`

`Handle` を、番号と名前の組にする。
`0`、`1`、`2` を、標準入力、標準出力、標準エラー出力とする。
開いたファイルには、`3` から順に番号を付け、一度使った番号は使わない。

等しいかは、番号で決める。
`show` は、`{handle: <stdout>}`、`{handle: o2.txt}` の形にする。
今の `Stdin`、`Stdout`、`Stderr` の構築子は、GHC に無いので公開をやめる。

状態は、ホストの表に置く。
表を持つのは「ライブラリ」の節のとおりである。
`Data.ByteString` の `hPut` と `hGetSome` も、記述子の代わりに、この番号を渡す。
標準の三つは番号と記述子が同じなので、ホスト効果の今の意味は変わらない。

### 書くとき

`putStr`、`hPutStr`、`Data.Text.IO` の関数は、文字列をその `Handle` の符号でバイト列にし、`rt_hput_bytes` で書く。
Haskell の `putStr` は、`rt_putstr` を使わない。
失敗を知らせる値が無いためである。

mimoid は、書くバイトをためない。
関数が返る前に、`write` を終える。
そのため、`hFlush` と `hSetBuffering` は、`Handle` が使えるかだけを確かめる。
[ADR 0170](0170-report-numeric-failures.md) の I5 は、失敗の前に書いた標準出力を失わないと決めている。
ためないので、停止命令で止まるときも、この条件を満たす。
標準出力が閉じているとき、GHC は `hFlush` か、ためる量を超えたときに例外にする。
mimoid は、`putStrLn` を呼んだときに例外にするので、ここは GHC と違う。

符号は、`Handle` ごとにホストへ問い合わせる。
ただし、`hSetEncoding` と `hSetBinaryMode` に届かないプログラムでは、問い合わせを定数の `utf8` に置き換える。
今も、届かないホスト効果を定数に置き換えている（`languages/haskell/src/lower.rs` の `optional_effects`）ので、同じ所で決める。
こうすると、符号を変えないプログラムは、`rt_hput_bytes` だけで書ける。

長い文字列は、2047 文字ごとに区切って書く。
終わらない文字列でも、メモリが増え続けない。
書く時間は、文字の数に比例する見込みである（推測）。
区切りの途中で例外が起きたら、その区切りの文字は書かない。
これは GHC の `BlockBuffering` の動作に合わせたもので、`NoBuffering` と `LineBuffering` を選んでも変えない。
符号にできない文字があったら、その前までを書いて例外にする。

`hPutBuilder` は、`toLazyByteString` の結果を、塊ごとに `hPut` で書く。

### 読むとき

`BS.hGetContents`、`BS.getContents`、`TIO.hGetContents`、`hGetContents'` は、終わりまで読んでから返し、`Handle` を閉じる。
`BS.readFile` は、今の `rt_file_size` と `rt_read_file_into` のままにする。
C を使わない実行形式で動くことを、[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md) が決め、emet の仕様も約束しているためである。

`hWaitForInput` は、`poll` で待つ。
読めるときは、1 度だけ読んで、ホストの表に置く。
入力の終わりなら、`end of file` の例外にする。
`BS.hGetSome` は、表に置いたバイトから先に返す。

### 開くとき

`openFile`、`withFile`、`openBinaryFile`、`withBinaryFile`、`hClose` を足す。
モードは、`ReadMode`、`WriteMode`、`AppendMode`、`ReadWriteMode` の四つとする。

`withFile` は、0190 の `bracket` で閉じる。
同じファイルを開いているかは、ホストの表の中を、装置と i ノードの番号で調べる。
`WriteMode` でファイルを空にするのは、この検査の後にする。

`writeFile`、`appendFile`、`BS.writeFile`、`TIO.writeFile`、`TIO.appendFile` は、`withFile` の上に書く。
`readFile` と `TIO.readFile` は、`BS.readFile` の結果を `utf8` で文字に変える。
読む三つの関数はホストの表を使わないので、書くために開いているファイルを読んでも、GHC と違って例外にならない。
`Prelude` の `readFile` は、遅延せず、終わりまで読んでから返す。
ほかに GHC と違うのは、読みながら処理しないことと、不正なバイトの例外が、呼んだときに起きることである。

### 文字の符号

| 名前 | 読むとき | 書くとき |
| --- | --- | --- |
| `utf8` | 不正なバイトは例外 | サロゲートと範囲の外の番号は例外 |
| `UTF-8//ROUNDTRIP` | 不正なバイト `b` は `U+DC00 + b` | `U+DC80` から `U+DCFF` は 1 バイト。ほかのサロゲートと範囲の外の番号は例外 |
| `char8` と、`hSetBinaryMode h True` | バイトをそのまま文字にする | 下位 8 ビットを書く |

範囲の外の番号は、負の数と、`0x10FFFF` より大きい数である。
今の `chr` は範囲を調べないので、0190 の前の `Char` に入りうる。
この例外は捕まえられる `IOException` とし、実行を止める [ADR 0191](0191-stop-on-invalid-characters.md) の組み込みは使わない。

`mkTextEncoding` は、`UTF-8` と `UTF-8//ROUNDTRIP` だけを受け付け、ほかの名前は `IOException` にする。
初めの符号は、ロケールによらず `utf8` とする。
GHC はロケールで変えるが、mimoid は、どの環境でも同じ出力にする。

ファイルの名前、引数、環境変数は、いつも `UTF-8//ROUNDTRIP` で変換する。
UTF-8 でない名前のファイルも、`getArgs` で受けて開ける。
行の終わりは変換しない。

### 引数と環境変数

`System.Environment` を加え、`getArgs`、`getProgName`、`lookupEnv`、`getEnv` を置く。
`getProgName` は、最初の引数の、最後の `/` より後ろとする。
`getEnv` は、変数が無ければ `isDoesNotExistError` の例外にする。

### 失敗

ホスト効果は、失敗を負の番号で返す。
番号は OS によらず、mimoid が決める。

| 番号 | 意味 | 例外の種類の `show` |
| --- | --- | --- |
| `-1` | 無い | `does not exist` |
| `-2` | 許可が無い | `permission denied` |
| `-3` | ほか、またはその環境で使えない | `unsupported operation` |
| `-4` | 既にある | `already exists` |
| `-5` | 使用中 | `resource busy` |
| `-6` | 空きが無い | `resource exhausted` |
| `-7` | ディレクトリである | `inappropriate type` |
| `-8` | 読む側がいない | `resource vanished` |
| `-9` | 閉じている | `illegal operation` |
| `-10` | 読むだけ、または書くだけの `Handle` である | `illegal operation` |
| `-11` | 入力の終わり | `end of file` |

`-1` から `-3` は、今の値のままである。
今は、使えない記述子にも `-1` を返す（`languages/common/src/cli.rs` の `rt_hget_some_into` と `rt_hput_bytes`）。
これは `-9` に変え、C を使わない実行形式の側も同じに変える。
書くバイトが 0 個でも、`Handle` が使えるかを先に確かめる。
不正なバイト、符号にできない文字、知らない符号の名前の例外は、ホストを通さず、Haskell の側で作る。
種類は、GHC と同じ `invalid argument` と、`mkTextEncoding` の `does not exist` とする。
種類を増やすので、`IOErrorType` に、0190 が決めるもののほかに要る構築子を足す。

`SIGPIPE` は、C の `main` の初めに無視し、`-8` で受ける。
この C の `main` は 6 言語が共用する（`languages/common/src/cli.rs:345`）ので、無視する行は、`source_lang` が `haskell` のモジュールのときだけ書き出す。
標準出力への `-8` を捕まえずに終わるときは、GHC と同じく、文面を書かずに終了コード `0` とする。
0190 の「捕まえない例外」の表に、この行を足す。

### macOS と Linux の実行時

`mimoid-hs` の実行形式は、C の `shim.c` をリンクする（`languages/common/src/cli.rs:57-93`）。
新しいホスト効果は、ここに C で書く。
C の `main` は、引数を受け取る形に変える。
macOS と Linux は、同じ C のソースを使う。

C を使わない単独の実行形式（0140 の `__mimoid_standalone_host_dispatch`）には、新しいホスト効果を足さない。
標準の三つの `Handle` に書く、読む、`BS.readFile` を使うプログラムは、今あるホスト効果だけで動く。
開く関数と閉じる関数に届かないプログラムでは、`rt_hcheck` を呼ばず、番号だけで向きを確かめるので、`hFlush` と `hSetBuffering` も動く。
この経路で変えるのは、`0` 番へ書くときに `-10` を、使えない記述子に `-9` を返すことだけである。
開く関数、`hWaitForInput`、`hSetEncoding`、`getArgs` などに届くプログラムは、この経路ではビルドの誤りにする。
誤りの文面には、使えない関数の名前を入れる。

Windows では、`rt_hput_bytes` が `1` 番と `2` 番へ `_write` で書く。
今の `rt_hput_bytes` は、Windows では全て `-3` を返す（`languages/common/src/cli.rs:285-289`）。
一方、今の `rt_putstr` は `fwrite` で書けるので、`-3` のままにすると、`putStr` が後退する。
`0` 番へ書くと、ほかの環境と同じく `-10` を返す。
新しいホスト効果と、番号が `3` 以上の `Handle` は、`-3` を返す。
`mimoid-hs` のコマンドがこの経路で作るのは macOS と Linux の実行形式だけなので、この枝が動くのは、`mimoid-hs` を部品として使う場合に限る（推測）。
Windows では動かしていない。

### ライブラリ

C ABI のライブラリでは、ホスト効果を渡す側が表も持つ。
mimoid が表を持つのは、`mimoid-hs` が作る実行形式だけである。

`Handle` の番号は、同じ表を使う間だけ意味を持つ。
同じホストの関数を渡した二つのライブラリの間では、`Handle` を渡せる。
別の表を持つライブラリに渡すことは、支えない。
標準の三つの番号は、どの表でも同じ意味を持つ。

表は、錠を持たない。
複数のスレッドからライブラリを呼ぶホストは、自分で排他する。

### wasm の実行時

wasm32-wasip1 の `_start` と、wasm32-wasip2 の `run` は、引数の無い `mimoid_entry` があればそれを、無ければ `main` を呼ぶ。
ネイティブの選びかた（`crates/mimoid-native/src/aarch64.rs:882-895`）と同じにする。
`_start` は、`mimoid_entry` の値を `proc_exit` に渡す。
`run` は、値が `0` でなければ失敗を返す（`crates/mimoid-wasm/src/wasm/mod.rs:1643`）。

この直しは、Haskell のほかに、`make_mimoid_entry` を使う F#、OCaml、Koka、Idris 2、Scala 3 にも効く。
今は、どの言語でも `main` という名前の関数が無ければ何もしないと見られる（推測。動かしたのは Haskell だけ）。
言語ごとに、`main` が一度だけ動くことの試験を足す。

`CompileOptions` に、`rt_` で始まるホスト効果を誰が渡すかの設定を足す。

| 設定 | 動作 | 使う所 |
| --- | --- | --- |
| `Import`（既定） | 今と同じく、`golem_host` から読み込む | emet、ライブラリ、wasm32-unknown-unknown |
| `Wasi` | WASI の関数で書いた、中の関数に置き換える | `mimoid-hs` の `--target wasm32-wasip1 --emit exe` |

emet は、wasm32-wasip1 の成果物が `golem_host` を読み込むことを契約とし、試験で確かめている（emet `3859b87` の `tests/adr0117.rs:145`、`tests/adr0120.rs:549`）。
既定を変えないので、この契約は変わらない。
`Wasi` のときの置き換えは、次のとおりとする。

| ホスト効果 | WASI の関数 |
| --- | --- |
| `rt_putstr`、`rt_hput_bytes` | `fd_write` |
| `rt_hget_some_into`、`rt_hwait` | `fd_read`、`poll_oneoff` |
| `rt_arg_into` | `args_sizes_get`、`args_get` |
| `rt_env_into` | `environ_sizes_get`、`environ_get` |
| `rt_hclose`、`rt_hcheck`、`rt_handle_encoding`、`rt_handle_set_encoding` | 使わない。線形メモリの表だけを変える |
| ファイルを開く、調べる | `-3` を返す |

使わない名前は、どちらの設定でも読み込まない。

### emet への影響

emet は、`System.IO.Handle` を含む型を、名前で拒む（emet `3859b87` の `src/haskell_import.rs:2420`）。
この ADR は型を `GHC.Internal.Handle` に移すので、そのままでは拒めなくなりうる。
emet が使う mimoid の版を上げるときに、`GHC.Internal.Handle.Handle` をこの一覧に足す。

### 文書

[仕様](../specifications.md)に、`Handle` の関数の一覧、符号の表、失敗の番号の表、環境ごとに使えるもの、GHC と違う所を書く。

## 実装しないこと

- golem の残りが使う関数。`hTell`、`hSeek`、`hFileSize`、`openTempFile`、`openBinaryTempFile`、`hIsTerminalDevice`、`BS.hGet`、`hGetLine`、`getLine`、`hIsEOF`、`isEOF`、`SHIFT_JIS`、`latin1`、`setEnv`、`getExecutablePath`。最初の目標の後に、別の ADR で扱う。
- `String` を遅延して読む `hGetContents`、`getContents`、`interact`。使うと、今と同じくビルドの誤りになる。
- `System.Directory` の残り、`System.Process`、`Control.Concurrent`、`System.Posix`。peg-cli、peg-hooks、golem-project が、このどれかを使うので、別の ADR が要る。
- コンパイルのときに `runIO` を動かすこと。golem-layout の `Embed.hs` に要る。
- モジュールの一番上に置いた `IORef` を共有すること。[ADR 0220](0220-evaluate-haskell-top-level-values-once.md) で扱う。
- wasm32-wasip1 でファイルを開くことと、wasm32-wasip2 でホスト効果を WASI の関数に置き換えること。
- `BS.readFile` が、大きさを `0` と報告するファイル（Linux の `/proc` など）を空と読みうること（推測。動かしていない）。
- バイトをためて、`write` の回数を減らすこと。
- ほかの言語の `rt_putstr` の動作を変えること。

## 型とデータ構造

```haskell
-- GHC.Internal.Handle。System.IO が再公開する
data Handle = Prim'Handle Int String   -- 番号、名前。構築子は公開しない

data IOMode       = ReadMode | WriteMode | AppendMode | ReadWriteMode
data BufferMode   = NoBuffering | LineBuffering | BlockBuffering (Maybe Int)
data TextEncoding = Prim'TextEncoding Int String
```

0190 の `IOException` は `Handle` を持つので、`GHC.Internal.Handle` は `GHC.Internal.Exception` より先に読む。
0190 も `Handle` を移すと決めているので、先に実装した側が、このモジュールを作る。

新しいホスト効果は、次のとおりとする。
どれも `eff: None`、`import_module: Some("golem_host")`、`purity: Purity::MutOrHostEffect`、`metered: false` とし、`Scalar` を返す。
失敗は、「失敗」の表の番号で返す。

| 名前 | 引数の型 | 返す値 |
| --- | --- | --- |
| `rt_hopen` | `[HeapPtr, Scalar]`（パス、モード） | 番号（`3` 以上） |
| `rt_hclose` | `[Scalar]`（番号） | `0`。閉じた後も `0` |
| `rt_hcheck` | `[Scalar, Scalar]`（番号、向き） | 使えるなら `0` |
| `rt_hwait` | `[Scalar, Scalar]`（番号、ミリ秒。負なら待ち続ける） | 読めれば `1`、時間が切れれば `0` |
| `rt_handle_encoding` | `[Scalar]`（番号） | 符号の番号 |
| `rt_handle_set_encoding` | `[Scalar, Scalar]`（番号、符号の番号） | `0` |
| `rt_arg_into` | `[Scalar, HeapPtr, Scalar]`（何番目か、`TAG_BYTEARRAY` の場所、大きさ） | 要る長さ。無ければ `-1` |
| `rt_env_into` | `[HeapPtr, HeapPtr, Scalar]`（名前、`TAG_BYTEARRAY` の場所、大きさ） | 要る長さ。無ければ `-1` |

パスと名前は、符号に変えた後のバイト列で渡す。
`into` の付くものは、場所が足りなければ、書かずに要る長さを返す。

| 引数 | 番号 |
| --- | --- |
| モード | `0` が `ReadMode`、`1` が `WriteMode`、`2` が `AppendMode`、`3` が `ReadWriteMode` |
| 向き | `0` が読む、`1` が書く、`2` がどちらでも |
| 符号 | `0` が `utf8`、`1` が `UTF-8//ROUNDTRIP`、`2` が `char8` |

```c
/* shim.c の Handle の表 */
struct handle {
    int      fd;
    uint8_t  readable, writable, closed, encoding;
    dev_t    dev;
    ino_t    ino;
    uint8_t *ahead;          /* rt_hwait が先に読んだバイト */
    size_t   ahead_len;
};
```

表は、番号を添え字とし、足りなくなったら広げる。
閉じた要素も残すので、開いた回数だけ伸びる。

## 不変条件

- I1:（段 1）`Handle` へ書いたバイトは、その `Handle` のファイルだけに現れる。
- I2:（段 2）書く関数が返ったとき、渡した内容は全て書き終わっている。書けなかったときは、例外になる。
- I3:（段 1）同じファイルへ書いたバイトは、どの関数で書いても、書いた順に並ぶ。
- I4:（段 1）失敗で止まる前に書いたバイトは、止まりかたによらず失われない。
- I5:（段 2）文字列は「文字の符号」の表のとおりに変換する。表が例外とするものを、別の文字に変えない。
- I6:（段 2）閉じた `Handle` と、向きの違う `Handle` を使うと、例外になる。`hClose` は、何度呼んでもよい。
- I7:（段 2）`withFile` は、本体が例外で終わっても、ファイルを一度だけ閉じる。
- I8:（段 2）失敗は「失敗」の表の種類の `IOException` になり、パスを持つ。
- I9:（段 2）`getArgs` で受けた名前を `openFile` に渡すと、UTF-8 でない名前でも、同じファイルを開く。
- I10:（段 1）`mimoid_entry` を持つモジュールの wasm32-wasip1 の実行形式は、`main` を一度だけ実行し、`mimoid_entry` の値を終了コードにする。wasm32-wasip2 では、値が `0` かどうかを `run` の結果にする。
- I11:（段 1）使わないホスト効果は、`host_effects` にも、wasm の読み込みにも現れない。
- I12:（段 1）ほかの言語では、I10 のほかに、出力も、シグナルの扱いも変わらない。emet の成果物が読み込む名前も変わらない。

期待する値は、GHC 9.14.1 の結果である。
ただし、例外の文面は、種類とパスだけを比べる。

| 段 | 入力 | 期待 | 不変条件 |
| --- | --- | --- | --- |
| 1 | `hPutStr stderr "e" >> putStr "o"` | 標準エラー出力 `e`、標準出力 `o` | I1 |
| 1 | `TIO.hPutStrLn stderr` | 標準エラー出力だけに書く | I1 |
| 1 | `hPutBuilder stdout (word8 65)`、`hPutBuilder stdout mempty` | `A`、空 | I1, I2 |
| 1 | `putStr "a" >> BS.hPut stdout "b" >> putStr "c"` | `abc` | I3 |
| 1 | `putStr "b" >> error "x"`、`putStr "b"` の後に失敗 `6` | 標準出力 `b` | I4 |
| 1 | `putStrLn ("ab" ++ error "x")` | 標準出力は空 | I4 |
| 2 | `putStr (cycle "a")` を、先頭の 1 MiB だけ読むパイプへ書く | 終了コード `0`、文面なし | I2, I8 |
| 2 | 標準出力を閉じて起動し、`putStrLn "a"` を `try` する | `IOException`（GHC は `Right ()`） | I2 |
| 2 | `putStr ""`、`hPutStr stdin ""` | 何も書かない、`IOException` | I2, I6 |
| 2 | `putStrLn "a\xD800z"` を `try` する | 標準出力 `a`、`IOException` | I5 |
| 2 | `UTF-8//ROUNDTRIP` で `U+DCFF`、`U+DC7F` を書く | `FF`、`IOException` | I5 |
| 2 | 番号 `0x110000` と `-1` の文字を `putStr` で書く | `IOException` | I5 |
| 2 | `61 FF 62` を、`utf8`、`UTF-8//ROUNDTRIP`、2 進のモードで読む | `IOException`、`a`、`U+DCFF`、`b`、`a`、`U+00FF`、`b` | I5 |
| 2 | 途中で切れた `E3 81` を `utf8` で読む | `IOException` | I5 |
| 2 | `hClose h >> hClose h`、その後の `hPutStr h "q"` | 例外なし、`IOException` | I6 |
| 2 | `ReadMode` で開いて書く、`WriteMode` で開いて読む | どちらも `IOException` | I6 |
| 2 | `withFile f WriteMode` の本体で `throwIO` し、同じ `f` を開く | 開ける | I7 |
| 2 | 書くために開いた `f` を、もう一度開く | `isAlreadyInUseError`。`f` の中身は変わらない | I6, I8 |
| 2 | 無いパス、空のパス、NUL を含むパス、ディレクトリ、許可の無いファイル | どれも `IOException`。1 番目と 2 番目は `isDoesNotExistError`、最後は `isPermissionError` | I8 |
| 1 | 空のファイル、1 バイトのファイル、70000 バイトのファイルを `BS.readFile` で読む。C を使わない実行形式でも読む | 書いたバイトと同じ | I2, I11 |
| 2 | 引数 `a`、`b c`、空の文字列、`a<FF>b` | `getArgs` が同じ 4 個を返す | I9 |
| 2 | `lookupEnv` に、無い名前、空の値の名前を渡す | `Nothing`、`Just ""` | I8 |
| 2 | `hWaitForInput stdin 0` に、入力があるとき、終わりのとき | `True`、`isEOFError` | I8 |
| 1 | F#、OCaml、Koka、Idris 2、Scala 3 の、`a` を書く `main` を wasm32-wasip1 で動かす | `a` を一度だけ書き、終了コード `0` | I10 |
| 1 | F# の `main` の実行形式で、読む側が先に終わったパイプへ書く | 変更の前と同じく、シグナルで終わる | I12 |
| 1 | emet の `tests/adr0117.rs` と `tests/adr0120.rs` | 通る | I12 |
| 1 | wasm32-wasip1 の `main = putStrLn "a"` を wasmtime で動かす | 標準出力 `a`、終了コード `0` | I10 |
| 2 | wasm32-wasip1 の `exitWith (ExitFailure 3)` | 終了コード `3` | I10 |
| 2 | `main = putStr "a"` の wasm32-unknown-unknown の読み込み | `rt_hopen`、`rt_arg_into` などを含まない | I11 |

## 受けいれ条件

段 1 の後は、段 1 の行だけで A1 から A3 と A5 を確かめる。
A4 と A6 は、段 2 の後に確かめる。

- A1: 不変条件の表の入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu で期待のとおりになる。
- A2: ファイルを開く行のほかは、`Wasi` の設定の wasm32-wasip1 でも、wasmtime で期待のとおりになる。ファイルを開く行は、`-3` の `IOException` になる。
- A3: 「黙って違うもの」の表の、段が `1` か `2` の行が、GHC と同じ結果になる。wasm の行は GHC の結果を計っていないので、`main = putStrLn "a"` が `a` と改行を書いて終了コード `0` で終わることを確かめる。
- A4: peg-lsp の `runServer` と、peg-hooks の `Hooks.hs:129-157` の入出力の部分を取り出したプログラムが、GHC と同じ出力になる。
- A5: 既存の試験が通る。使えない記述子に `-1` を期待する試験があれば、`-9` に直す。
- A6: 1 文字の `putStr` を 10 万回呼ぶ時間と、10 万文字と 100 万文字を一度に書く時間を、`docs/benchmarks/` に記録する。1 文字の `putStr` は、変更の前より 10% を超えて遅くならない。100 万文字の時間は、10 万文字の時間の 15 倍以下とする（どちらも仮の値）。

## テスト設計

`languages/haskell/tests/adr0196.rs` に次の試験を置く。

- `adr0196_i1_each_handle_writes_to_its_own_file`
- `adr0196_i2_writes_finish_or_throw`
- `adr0196_i3_mixed_writes_keep_their_order`
- `adr0196_i4_output_before_a_failure_is_kept`
- `adr0196_i5_encodings_do_not_replace_characters`
- `adr0196_i6_closed_and_wrong_way_handles_throw`
- `adr0196_i7_with_file_closes_once`
- `adr0196_i8_failures_have_ghc_kinds`
- `adr0196_i9_arguments_round_trip_to_paths`
- `adr0196_i10_wasip1_runs_main_once`
- `adr0196_i11_unused_host_effects_are_absent`

F#、OCaml、Koka、Idris 2、Scala 3 の試験のディレクトリにも、`adr0196_i10_wasip1_runs_main_once` を置く。
I12 は、ほかのフロントエンドと emet の既存の試験と、`adr0196_i12_other_languages_keep_sigpipe` で確かめる。

標準出力と標準エラー出力は、別々に受けて、両方を比べる。
まとめて受けると、この ADR が直す誤りを見つけられない。
I8 の許可の試験は、管理者で動かすと失敗しないので、そのときは飛ばしたことを出力に書く。

## トレードオフ

### 書くバイトをためない

小さい `putStr` を多く呼ぶプログラムは、呼ぶたびに `write` を行う。
1 文字の `putStr` を 10 万回呼ぶと、今の mimoid は 2.5 秒、GHC は 0.2 から 0.7 秒かかる（精読した人の計測）。
この差は、残る。
今の `rt_putstr` も、呼ぶたびに `fflush` するので、回数は変わらない。

ためると速くなるが、停止命令で止まるときに、ためたバイトを書く処理が要る。
A6 の計測で足りなければ、別の ADR で扱う。

### 状態をホストに置く

ホスト効果の数が増え、C と WASI の両方に同じ表が要る。
Haskell の側に置けば、ホストは記述子を扱うだけで済む。
しかし、0220 の実装を待つことになる。
ライブラリの `__mimoid_reset_heap` は一番上の値を初めに戻すので、開いているファイルの記述子も失う。

### `putStr` のホスト効果を変える

wasm32-unknown-unknown で Haskell を動かすホストは、`rt_putstr` の代わりに `rt_hput_bytes` を渡すことになる。
この変更で動かなくなるホストは、ビルドではなく、読み込みの誤りで気づける。
`rt_putstr` を残すと、標準出力だけ、失敗を例外にできない。

### 遅延する読み込みを作らない

`interact` を使う小さいプログラムは、動かないままである。
終わりまで読む形で同じ名前を置くと、対話するプログラムが、黙って止まって見える。
名前が無ければ、ビルドの誤りで気づける。

`Prelude` の `readFile` は、同じ理由では外さない。
ふつうのファイルは待たずに終わりまで読めるので、違いは、例外の時期とメモリの量だけである。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0135](0135-expand-hs-base-library-for-peg-hs.md)
- [ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0191](0191-stop-on-invalid-characters.md)
- [ADR 0220](0220-evaluate-haskell-top-level-values-once.md)
- [System.IO](https://hackage.haskell.org/package/base/docs/System-IO.html)（未取得。値は手元の GHC で確かめた）
- [WASI preview 1](https://github.com/WebAssembly/WASI/blob/main/legacy/preview1/docs.md)（未取得）
