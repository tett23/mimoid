# ADR 0182: 深い再帰を持つプログラムを、コードを変換せずに大きなスタックの上で動かす

Status: superseded [{"part":"実装しないこと","by":["docs/adr/0193-report-exceptions-that-leave-library-functions.md"],"kind":"replace"},{"part":"トレードオフの第二の代替案のうち JSPI を採らないことと、「実装しないこと」のうち、Wasm のスタック切り替えとブラウザで深い再帰を動かすための変換を入れないこと、Wasm の JS のグルーを成果物として出さないこと","by":["docs/adr/0296-chain-wasm-stacks-for-deep-evaluation.md"],"kind":"replace"},{"part":"「実装すること」の 5 と 9 の表のブラウザと Aleph の webview の行と、7 の上限","by":["docs/adr/0296-chain-wasm-stacks-for-deep-evaluation.md"],"kind":"supplement"},{"part":"「実装しないこと」の、生成するコードの本体を変えないこと、Force の分割と継続のクロージャを入れないこと、ブラウザで深い再帰を動かすための変換を入れないことと、トレードオフの第一の代替案を採らないこと（--wasm-stack heap を指定した Wasm について）","by":["docs/adr/0301-suspend-deep-wasm-evaluation-to-the-heap.md"],"kind":"replace"},{"part":"「実装すること」の 5 と 9 の表のブラウザと Aleph の webview の行と、7 の上限","by":["docs/adr/0301-suspend-deep-wasm-evaluation-to-the-heap.md"],"kind":"supplement"}]

## 文脈

`foldr (+) 0 (replicate 20000 1)` と `foldl (+) 0 (replicate 20000 1)` は、今の `main` の Wasm でスタックが溢れて終わり、ネイティブでも `foldr` が溢れる（「調査した事項」の 1）。
[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) と [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) は、末尾で返されるサンクの連鎖とサンク本体の先頭の `Force` を反復で評価するようにしたが、この二つが入った今の `main` でも `foldr` と `foldl` の深さ `20,000` は通らない。

mimoid は、一般の Haskell のコードを書き換えずに動かさなければならない。
一般のコードには、末尾でない自前の再帰、相互再帰、自前のモナドの上の `mapM_`、`seq` の無いアキュムレータによる遅延の累積、深い構造に対する導出した `Show` と `(==)` が、入力の大きさに比例する深さで現れる。
スタックを切り替えないネイティブのライブラリでは、これらの多くが深さ 1,000,000 で溢れる（「調査した事項」の 9）。
最初に動かす対象は golem と peg-hs であり、本 ADR はこの二つを、一般のコードが動くかを確かめる例として使う。
peg-hs が作るパーサーは、ホストのプログラムから呼ばれるライブラリとして動く。
peg-hs の `scripts/build-mimoid-parser.sh` は、文法から作ったパーサーを `mimoid-hs --emit mcor` で MCOR にし（[`build-mimoid-parser.sh:59`](https://github.com/tett23/peg-hs/blob/758ba17ac10421e1ed44ac19466b00e566a635e8/scripts/build-mimoid-parser.sh#L59)）、ホストがそれを mimoid でネイティブのライブラリにして組み込む。
[ADR 0101](0101-bound-native-stack-usage-for-generated-parsers.md) の文脈（7 行）では、emet がそのライブラリを 64 MiB のスタックのワーカースレッド `emet-builtin-parser` から呼んでも、スタックが溢れた。
peg-hs が作った TOML のパーサーは、今の `main` のネイティブで 10,000 行の入力を 8 MiB のスタックで解析できず、Wasm では Node.js の既定のスタックで 200 行の入力を解析できない（「調査した事項」の 6）。
golem も、入力の大きさに比例して深くなりうる再帰を自前で持つ（[`Paginate.hs:432`](https://github.com/tett23/golem/blob/22a95e26a28d63637f7709bf3b1bc9136aaeb898/modules/golem-layout/src/Golem/Layout/Paginate.hs#L432) の `placeAll` は、状態を `step ...` の式のまま次の呼び出しの引数に渡す）。
したがって、`Prelude` の関数だけを直しても目標には届かず、利用者のコードの深い再帰を、形によらずそのまま動かす仕組みが要る。

mimoid の出力を動かすホストは次のとおりである。
ネイティブでは、emet が mimoid の出力をライブラリとして組み込み、Aleph は emet を子のプロセスとして動かす（[`emet_wasm.rs:471`](https://github.com/tett23/aleph/blob/main/src-tauri/src/emet_wasm.rs#L471)）。
Wasm では、mimoid のテストの実行器が Node.js で動かし、Aleph の webview（Tauri）は Wasm を Web Worker の中で動かす（[`view.ts:60`](https://github.com/tett23/aleph/blob/main/app/preview/proof/view.ts#L60)）。
mimoid の Wasm を wasmtime に埋め込むホストもありうる。

これより前に、サンクの `Force` を分割して残りの計算を継続のクロージャとしてヒープに置き、Wasm でもネイティブでもスタックの深さを入力によらず抑える案を起案した（採択していない）。
指示者が伝えた実装の途中の計測では、peg-hs `758ba17` の TOML パーサー（12 モジュール、6,411 行、`--export peghs_parse_cbor_cst --emit staticlib`）の Wasm が、mimoid `main` の `df9b3ed` で `3,694,384` バイトから `6,564,656` バイト（`1.78` 倍。分割した地点は約 `10,300`、関数は `9,863` から `28,019`）に、小さな `foldr` の例が `1.32` 倍になり、その案の予算の `1.10` 倍を超えた。
この計測は、本 ADR では確かめ直していない。
指示者はその案を取り下げ、コードを変換せずに大きなスタックで動かす方式を選んだ。

そこで本 ADR（ベースコミット `469abcf`）は、生成するコードの本体を変えずに、Haskell の実行を大きなスタックの上で動かす。
Darwin と Linux のネイティブでは、実行形式の入口と、ライブラリの公開の関数の入口で、mimoid がスレッドごとに大きなスタックを予約し、そこへ切り替えて動かす。
Windows のネイティブと Wasm では、スタックを大きくすることをホストの責任とし、ホストごとに要る設定を表にする。
ホストが大きなスタックを取れない環境（ブラウザや Aleph の webview の Web Worker など）では、一般のコードが動かない深さが残るため、その上限と失敗の仕方と、そこで動かすのに要るものを定める。
[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) と [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の仕組みはそのまま残し、既定のスタックで通る深さを保つ。

## 調査した事項

`tett23/mimoid` の `origin/main` の `469abcf` を調査して確かめた事実は次のとおりである（「9」の試作だけは `4cd4380` で行った）。
`469abcf` から `4cd4380` までの間に、本 ADR が引くファイルのうち変わったのは `.github/workflows/ci.yml` と `languages/common/src/harness.rs` だけであり（`git diff --stat 469abcf 4cd4380`）、引いた行の番号は `4cd4380` でも同じである。
実行環境は `aarch64-apple-darwin`、Node.js `v26.15.0`、wasmtime `50.0.1`、Google Chrome `159.0.8154.113` である。
Linux、x86_64、および Windows では動かしていない。

### 0. 計測の方法と用語

計測は、調べ用のテスト（`languages/haskell/tests/` に置き、調べた後に消した）で Haskell のプログラムを下ろして行った。
ビルドは `LIBPEGHS_DIR=$PWD/languages/.libpeghs/758ba17 CARGO_INCREMENTAL=0 cargo +stable test --manifest-path languages/haskell/Cargo.toml --test <名前>` で行った。
どの式も、リストの要素の型を `(1 :: Int)` と注釈した。

本 ADR では、次の語を次の意味で使う。

- C のシム: `compile_to_host_native_exe`（`languages/common/src/cli.rs:53`）が書く C のソースである。静的ライブラリにした Haskell のプログラムとリンクされ、その `main` がホストの関数の表を渡してから利用者の入口の関数を呼ぶ（`cli.rs:345-347`）。
- 利用者の入口の関数: `mimoid_entry`、なければ `main` である（`crates/mimoid-native/src/aarch64.rs:882-894`）。
- 実行形式の入口: `EmitKind::Exe` で mimoid が出す `_main`（Darwin）か `_start`（Linux と Windows）のコードである（`aarch64.rs:868-881`）。
- 公開の関数: ライブラリの出力で大域のシンボルにする利用者の関数（`func.is_pub` か名前が `main` のもの、`aarch64.rs:809-814`）である。
- `strictLen`: [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の例で、`strictLen acc [] = acc; strictLen acc (x:xs) = x `seq` strictLen (acc + 1) xs` を `strictLen 0 (map (+1) (replicate n 1))` で呼ぶものである。蓄積する値 `acc + 1` を強制しないため、深さ `n` のサンクの連鎖を作る。
- 計量: `CompileOptions::limits` の `metering`（`crates/mimoid-ir/src/options.rs:176`）を `MeteringMode::Disabled` 以外にしたときに入る、手順の数と呼び出しの深さの数え上げである（`options.rs:141-151`）。
- 深さ `n` のプログラム: 長さ `n` のファイル `n.bin` を `Data.ByteString.readFile` で読み、`foldr (+) 0 (replicate (BS.length b) 1)`（`foldl` の版もある）を出力するプログラムである。
  一つのビルドを入力の長さだけ変えて動かすために使った。
  Wasm では、ホストの関数 `rt_file_size` が `n` を返し、`rt_read_file_into` が求められた長さを返す。

### 1. 今の `main` での再現

`main = print (<式>)` を既定のスタックで動かした結果は次のとおりである。
Node.js はメインスレッドで、フラグを付けずに動かした。
wasmtime は `wasmtime run --preload golem_host=stub.wat --invoke mimoid_entry <wasm>` で動かした（`stub.wat` はホストの関数を定数を返すだけの関数として持つため、値は確かめず、終了の仕方だけを確かめた）。

| 式 | Wasm（Node.js） | Wasm（wasmtime） | ネイティブ（C のシム） | ネイティブ（`EmitKind::Exe`） |
| --- | --- | --- | --- | --- |
| `foldr (+) 0 (replicate 20000 1)` | 終了コード `1`、`RangeError: Maximum call stack size exceeded` | `wasm trap: call stack exhausted` | 終了コード `139`（`SIGSEGV`） | 終了コード `139` |
| `foldl (+) 0 (replicate 20000 1)` | 終了コード `1`、`RangeError` | `wasm trap: call stack exhausted` | `20000` | `20000` |
| `strictLen` の深さ `20,000` | `20000` | 未計測 | `20000` | 未計測 |

通る深さの上限を、深さ `n` のプログラムを二分探索で動かして測った。
Node.js、wasmtime、ネイティブは、同じ測り方を 3 回行い、どれも同じ値になった。

| 場 | `foldr` | `foldl` |
| --- | --- | --- |
| Node.js のメインスレッド（既定のスタック） | `477` まで通り、`485` で `RangeError` | `1,084` まで通り、`1,094` で `RangeError` |
| wasmtime の CLI（既定） | `788` まで通り、`797` で `call stack exhausted` | `1,084` まで通り、`1,094` で同上 |
| ネイティブの C のシム（メインスレッド、`ulimit -s` は `8176` KiB） | `18,612` まで通り、`18,671` で `SIGSEGV` | `26,093` まで通り、`26,171` で `SIGSEGV` |
| ネイティブの `EmitKind::Exe`（同上） | `18,612` まで通り、`18,671` で `SIGSEGV` | 未計測 |

### 2. Node.js と wasmtime のスタック

`node --v8-options` の出力では、`--stack-size` の既定値は `984`（KiB）である。
メインスレッドで `--stack-size` を上げた `foldr` の深さ `20,000` は、`4000` と `7000` で `RangeError`、`16000`、`30000`、`60000` で終了コード `139` になった。
このときのシェルの `ulimit -s` は `8176`（KiB）、`ulimit -Hs` は `65520` であり、`ulimit -s 65520` の後に `--stack-size=60000` で動かすと `20000` を出力した。
したがって、メインスレッドの `--stack-size` は、OS のスレッドのスタックより大きくすると `SIGSEGV` で落ちる。

`worker_threads` の `Worker` を `resourceLimits: { stackSizeMb }` で作り、その中で同じ JS を動かした。
`foldr` の深さ `20,000` は、`stackSizeMb` が `4`、`8`、`16` で `RangeError`、`24` から `4096` までの 8 通りで `20000` を出力した。
`stackSizeMb: 64` の二分探索では、`foldr` が `63,476`、`foldl` が `85,078` まで通った。
`stackSizeMb: 1024` では、`foldr` の深さ `1,000,000` が `1000000` を出力し、最大常駐メモリは `1,160,445,952` バイトだった。
`Worker` の中で `RangeError` が起きると、`Worker` の `error` イベントに `RangeError` が届く。

Node.js `v26.15.0` では `typeof WebAssembly.Suspending` と `typeof WebAssembly.promising` がどちらも `function` である。
しかし、`--wasm-stack-switching-stack-size` の既定値は `984`（KiB）、`--experimental-wasm-growable-stacks` の既定値は偽である。

wasmtime の CLI に `-W max-wasm-stack=<バイト>` を付けた `foldr` は、256 MiB で深さ `200,000` が通り `1,000,000` が終了コード `134` で終わり、1 GiB で深さ `1,000,000` が通り `2,000,000` が `wasm trap: call stack exhausted` になった。

### 3. ブラウザ

Google Chrome `159.0.8154.113` を `--headless=new --virtual-time-budget=120000 --dump-dom` で動かし、深さ `n` のプログラムの Wasm を埋め込んだページで、`n` を二分探索した（1 回）。

| 場 | `foldr` | `foldl` |
| --- | --- | --- |
| メインスレッド | `1,019` まで通り、`1,026` で `RangeError` | `1,330` まで通り、`1,336` で `RangeError` |
| Web Worker（`Blob` の URL から作った classic worker） | `520` まで通り、`526` で `RangeError` | `678` まで通り、`685` で `RangeError` |

Web Worker の上限は、メインスレッドの約半分だった。
Firefox は手元の版が `89.0.2` と古く、ヘッドレスの画面の取り込みにページの結果が出なかったため、測れていない。
Safari と、Aleph の webview（Tauri の WKWebView）は測っていない。

### 4. ネイティブのスタックの切り替え

C のシムを次の形に変えて動かした（調べ用の変更で、調べた後に戻した）。

- pthread の版: `pthread_attr_setstacksize` で大きさを決めたスレッドで、利用者の入口の関数を呼ぶ。
- 切り替えの試作: `mmap` で予約した領域の下端 1 MiB を、`MAP_FIXED` と `PROT_NONE` の `mmap` で番兵のページにし、7 命令のアセンブリの関数でスタックポインタを予約の上端に切り替えて、利用者の入口の関数を呼ぶ。
  ホストの関数（`rt_putstr` と `rt_read_file_into`）は、切り替えたスタックの上で呼ばれる。
- `EmitKind::Exe` の試作: `emit_exe_entry`（`aarch64.rs:4723`）に同じ予約と切り替えを足す（Darwin の aarch64 だけ）。

| 形と予約の大きさ | 入力 | 結果 |
| --- | --- | --- |
| pthread の版、256 MiB | `foldr` の深さ `500,000`、出力ファイルを分けて 25 回 | 25 回とも `500000`、終了コード `0` |
| pthread の版、1 GiB | `foldr` の深さ `1,000,000`、同上 25 回 | 25 回とも `1000000`、終了コード `0` |
| pthread の版、64 MiB | `foldr` の深さ `200,000` | 終了コード `138`（`SIGBUS`） |
| 切り替えの試作、1 GiB | `foldr` の深さ `100`、`20,000`、`100,000`、`1,000,000` | それぞれの値を出力し、終了コード `0` |
| 切り替えの試作、64 MiB | `foldr` の深さ `200,000` | 終了コード `138`（`SIGBUS`） |
| `EmitKind::Exe` の試作、64 MiB | `foldr` の深さ `100,000` と `200,000` | `100000` と、終了コード `138`（`SIGBUS`） |
| `EmitKind::Exe`（切り替えなし） | `foldr` の深さ `200,000` | 終了コード `139`（`SIGSEGV`） |

この草稿の前の版に書いた「256 MiB で 3 回のうち 1 回が `20000` で `SIGBUS`」は、別の実行と同じ出力ファイルを使い回した計測であり、出力ファイルを分けた上の 25 回では再現しなかった。
したがって、その 1 回を事実として扱わない。

予約したスタックは、触れたページだけが実メモリを使う。
pthread の版で `foldr` の深さ `20,000` を動かすと、最大常駐メモリはスタックが 64 MiB、1 GiB、4 GiB のどれでも `15,777,792` バイトだった。
切り替えの試作の 1 GiB で深さ `1,000,000` を動かすと、最大常駐メモリは `691,044,352` バイト、時間は実時間 `12.98` 秒、システム `2.76` 秒だった（負荷のある手元の計測）。
pthread の版の 64 MiB で深さ `140,000`、256 MiB で深さ `590,000` まで通った計測から、ネイティブの `foldr` は 1 段あたりおよそ 450 バイトから 480 バイトのスタックを使うと見積もる（推測）。

触れたページを戻す費用を、1 GiB を予約して下から触れる C のプログラムで測った（macOS、`mach_task_basic_info` の `resident_size`）。
`madvise` の `MADV_DONTNEED`、`MADV_FREE`、`MADV_FREE_REUSABLE` は、512 MiB に触れた後に予約の全体へかけても常駐の大きさを減らさず、1 回に 6 ミリ秒から 8 ミリ秒かかった。
`munmap` して予約し直すと、常駐の大きさは 513 MiB から 1 MiB に減り、9.4 ミリ秒かかった。
触れていない予約の `munmap` と予約し直し（番兵の `mmap` を含む）は、1,000 回の平均で 4.17 マイクロ秒だった。

### 5. 実行形式の入口、ライブラリ、リンカー

実行形式の入口は、OS が渡したスタックの上で利用者の入口の関数を呼ぶ（`aarch64.rs:4744`、`crates/mimoid-native/src/x86_64.rs:5114`、Windows は `x86_64.rs:5379`）。
Mach-O の `LC_MAIN` は入口のオフセットだけを書き、スタックの大きさの欄を `0` のままにする（`crates/mimoid-native/src/linker/macho_link.rs:584-586`）。
Darwin の実行形式はすでに `_mmap` を取り込み（`aarch64.rs:906`）、Linux はヒープの確保に `mmap` のシステムコールを使う（`aarch64.rs:1172`）。

ライブラリの出力では、公開の関数は本体がそのまま大域のシンボルになり（`aarch64.rs:809-816`）、mimoid の中の呼び出しも同じシンボルを呼ぶ。
ランタイムの `__mimoid_force` と `__mimoid_apply1` は大域にしない（`aarch64.rs:1909-1913`、`aarch64.rs:2059-2063`）。
マルチスレッドモードのネイティブのランタイムは、スレッドを区別するのにスレッドポインタのレジスタを読むだけであり（`aarch64.rs:182-195` の `emit_read_thread_id`）、スレッドごとの記憶域を持たない。

Windows の実行形式は外部のリンカーで作り、引数にスタックの大きさを渡さない（`crates/mimoid-native/src/lib.rs:1837-1838`、`lib.rs:1876-1877`）。
CI の `rust` の系統は `windows-latest` でも動く（`.github/workflows/ci.yml:110`）が、Windows の `EmitKind::Exe` をリンクして動かすテストは無い（`crates/mimoid-native/tests/adr0162.rs:872-876` は Windows では `EmitKind::Obj` だけを出す）。
一方、`crates/mimoid-native/tests/boxed_alloc_argument.rs:106-125` は、Windows で `cl` か `clang` を使って C のホストと mimoid のオブジェクトをリンクして動かす。

`CompileOptions` は `#[non_exhaustive]` を付けない公開の構造体である（`crates/mimoid-ir/src/options.rs:223-224`）。
emet は `..mimoid::CompileOptions::default()` で作る（[`emet/src/compiler/mod.rs:324-336`](https://github.com/tett23/emet/blob/main/src/compiler/mod.rs#L324-L336)、[`emet/src/embed.rs:793-808`](https://github.com/tett23/emet/blob/main/src/embed.rs#L793-L808)）ため、欄を足しても emet のビルドは壊れない。
`compile_to_host_native_exe` はコンパイルのオプションを引数に取らず、中で `..CompileOptions::default()` を使う（`cli.rs:53-88`）。

### 6. peg-hs の TOML パーサー

peg-hs `758ba17` の `peg-hs gen --export parseSyntaxRecover --export nameOfSyntaxKind conformance/toml/Toml.hpeg` の出力、`scripts/gen-entry-binding.sh` の `PegHsEntry`、`peg-runtime` の 9 モジュール、`conformance/toml/Conformance/Toml/Types.hs`、および `input.toml` を読んで `peghs_parse_cbor_cst` の符号と出力の長さを出力する `Main` を、Wasm と C のシムに下ろした。
二つの出力のコンパイルは `401.3` 秒かかり（負荷のある手元の計測）、Wasm は `7,331,198` バイトだった。

入力は、`k<i> = <i>` の行を `N` 行並べたもの（flat）、`a = [0, 1, ...]` の要素を `N` 個並べたもの（arr）、`a = [[...[1]...]]` の入れ子を深さ `D` にしたもの（nest）である。
出力の欄は、`peghs_parse_cbor_cst` の符号と、CBOR の出力の長さ（バイト）である。

| 入力 | C のシム（8 MiB のメインスレッド） | 切り替えの試作（1 GiB） | Node.js のメインスレッド（既定） | `stackSizeMb: 1024` の `Worker` |
| --- | --- | --- | --- | --- |
| flat 100 行 | 未計測 | 未計測 | `0`、`151,841` | 未計測 |
| flat 200 行 | 未計測 | 未計測 | `RangeError` | 未計測 |
| flat 1,000 行 | `0`、`1,552,409` | `0`、`1,552,409` | `RangeError` | `0`、`1,552,409` |
| flat 10,000 行 | 終了コード `139` | `0`、`15,887,551` | 未計測 | `0`、`15,887,551` |
| arr 1,000 個 | `0`、`437,678` | `0`、`437,678` | 未計測 | 未計測 |
| arr 10,000 個 | `0`、`4,379,678` | `0`、`4,379,678` | 未計測 | `0`、`4,379,678` |
| nest 深さ 5 | 未計測 | 未計測 | `0`、`4,317` | 未計測 |
| nest 深さ 10 | 未計測 | 未計測 | `RangeError` | `0`、`6,897` |
| nest 深さ 1,000 | `0`、`547,129` | `0`、`547,129` | `RangeError` | `0`、`547,129` |
| nest 深さ 10,000 | 終了コード `139` | `0`、`5,479,129` | 未計測 | `0`、`5,479,129` |

`Worker` の最大常駐メモリは、flat 10,000 行で `585,875,456` バイト、深さ 10,000 の入れ子で `783,335,424` バイトだった。
`stackSizeMb: 64` の `Worker` でも、flat 1,000 行は `0`、`1,552,409`、深さ 100 の入れ子は `0`、`54,413` を返した。
flat は行の数が、nest は入れ子の深さが増えると 8 MiB で溢れ、arr は 10,000 個でも 8 MiB に収まった。
flat 100,000 行は、負荷のある手元で C のシムが 10 分を過ぎても終わらなかったため、止めて測っていない。

### 7. 遅延性と計量

次の式は、Node.js の既定のスタック、`stackSizeMb: 1024` の `Worker`、ネイティブの C のシム（メインスレッド）、スタックが 1 GiB のスレッドの C のシムの四つで、同じ値を出力した。

| 式 | 出力 |
| --- | --- |
| `foldr (\x acc -> x > 10 \|\| acc) False [1 ..]` | `True` |
| `take 3 (foldr (:) [] [1 ..])` | `[1,2,3]` |
| `foldl (\_ x -> x) 0 [error "boom", 1]` | `1` |

計量を有効にした Wasm では、`build_rt_enter_call` が深さのグローバルを 1 増やし、`default_depth_limit` を超えるとエラーの値 `ERR_DEPTH_LIMIT`（`2`）を書いてトラップする（`crates/mimoid-wasm/src/wasm_embed.rs:31`、`wasm_embed.rs:1069-1097`）。
`foldr` の範囲 `[100, 200 .. 3000]` を計量つきで Node.js の既定のスタックで動かすと、`default_depth_limit` が `1000` では `300` まで、`2000` では `600` まで出力して `RuntimeError: unreachable` で終わり、`__mimoid_last_error()` が `2` を返した。
`4000` では `400` まで出力して `RangeError` で終わり、`__mimoid_last_error()` は `0` を返した。

### 8. CI と、コンパイルの時間

CI の `haskell-e2e` は `ubuntu-latest`（x86_64 の Linux）と `macos-15`（aarch64 の Darwin）で動き（`ci.yml:383`）、`e2e` と `adr012[4-9]*`、`adr013*` から `adr016*` までのテストを 12 個のシャードに分け（`4cd4380` の `ci.yml:384`、`ci.yml:414`、`ci.yml:423`、`ci.yml:434`）、時間の上限は 5 分である（`ci.yml:386`）。
ほかの Haskell のテストは `languages` の系統で動く（`ci.yml:288-299`、除く対象は `ci.yml:294`）。
ワークフローには wasmtime を入れる手順が無い（`grep -rn -i wasmtime .github` の結果は空）。

手元（`top` の空き時間が `0.0%` の負荷のもと）で、6 個の式を出力する 1 個のプログラムを Wasm と C のシムに下ろすと `57.7` 秒、深さ `n` のプログラムを Wasm、C のシム、`EmitKind::Exe` に下ろすと `76.4` 秒、Wasm と C のシムだけでは `66.6` 秒かかった。
ここから、フロントエンドと最初の出力に約 40 秒から 50 秒、出力を一つ増やすごとに約 10 秒から 20 秒かかると見積もる（推測）。

### 9. ライブラリの公開の関数での切り替えの試作

`4cd4380` の aarch64 のバックエンドに、「実装すること」の 2 と 4 と 6 のとおりの切り替えの関数を生成させる試作を足し（Darwin だけを動かした。x86_64 は作っていない）、Haskell のモジュールを `EmitKind::StaticLib` に下ろして C のホストから呼んだ。
試作は、大きさを環境変数で決め、公開の関数（`is_pub` か名前が `main` の関数）ごとに切り替えの関数を作り、本体を内部の名前にした。
モジュールは peg-hs と golem に頼らない一般のコードであり、公開の関数は `Int` を `(n << 1) | 1` の形で受け渡す。
結果を比べたのは、`run_stack_bytes` が 1 GiB の版（切り替えあり）と `0` の版（切り替えなし）である。
`Double` の受け渡しは、C の側で表現が分からず、切り替えの有無によらず終了コード `139` になったため、確かめていない。

| 場合 | 切り替えあり | 切り替えなし |
| --- | --- | --- |
| 末尾でない再帰 `poly n = mod (poly (n - 1) * 7 + n) 1000003` の深さ 1,000,000 | 正しい値、3.49 秒、最大常駐 `916,979,712` バイト | 終了コード `139` |
| 相互再帰（`polyE` と `polyO`）の深さ 1,000,000 | 正しい値 | 終了コード `139` |
| 自前の `State` モナドの上の `mapM_ (\i -> modify (+ i)) [1 .. n]`、`n` は 1,000,000 | 正しい値（33.24 秒） | 終了コード `139` |
| `foldl (+) 0 [1 .. n]` と、`seq` の無いアキュムレータの再帰、`n` は 1,000,000 | 正しい値 | 終了コード `139` |
| 導出した `(==)` で深さ 1,000,000 の木を比べる | 正しい値 | 終了コード `139` |
| 導出した `show` の長さ、深さ 200,000 | 正しい値 | 正しい値（溢れない） |
| 引数 10 個と 12 個（9 個目から後はスタックで渡る）、最後の引数で深さ 200,000 の `poly` | 正しい値 | 終了コード `139`（深さ 10 では正しい値） |
| タプルを返す関数の結果を、別の公開の関数に渡す（深さ 200,000） | 正しい値 | 終了コード `139` |
| `mimoid_entry` の `putStrLn` から呼ばれたホストの C の関数が、同じライブラリの公開の関数へ再入し、深さ 200,000 を評価する | 正しい値。C の関数の局所変数は、C の `main` の局所変数から 453,891 MiB 離れた番地にあり、予約したスタックの上で動いた | 終了コード `139` |
| 上の再入の後に `__mimoid_release_run_stack()` を呼ぶ | 仮想の大きさが 1,024 MiB 減り（`nest` が `0` に戻った）、次の呼び出しも正しい値 | なし |
| `error` を投げる関数、照合に失敗する関数、計量の深さの上限（`StructuredError`、上限 2000）で抜けた後に `__mimoid_release_run_stack()` を呼ぶ | 三つとも終了コード `0` で戻り、解放で仮想の大きさが 1,024 MiB 減った | `error` は終了コード `0` で戻る（ほかの二つは未計測） |
| マルチスレッドモードで、スタックが 512 KiB のスレッドを 8 個作って深さ 20,000 を評価し、合流する、を 100 回 | 800 回とも正しい値。仮想の大きさは 1 回目の後に 32 MiB 増え、100 回目の後も同じ（後始末の関数が予約を戻した） | 1 個のスレッドで終了コード `138` |
| シングルスレッドモードを、別のスレッドから順に 20 回呼ぶ | 20 回とも正しい値、仮想の大きさは 1 回目の後から増えない | なし |
| シングルスレッドモードを、2 個のスレッドから同時に呼ぶ（深さ 2,000） | 3 回とも終了コード `133` か `139` | 3 回とも終了コード `133` か `138` |
| 小さな公開の関数 `inc` を 1,000,000 回呼ぶ（負荷のある手元で 3 回） | シングルスレッド 14.3〜21.5 ns、マルチスレッド 13.4〜14.0 ns | シングルスレッド 7.1〜9.6 ns、マルチスレッド 5.5〜10.5 ns |

`error` と照合の失敗と計量の上限は、どれも公開の関数から普通に戻り、`longjmp` のようにフレームを飛ばす経路は無かった。
ただし、どれの後も、同じライブラリの次の呼び出しは `0` を返し、`__mimoid_reset_heap()` を呼んだ後も `0` を返した（`error` は切り替えの有無によらない）。
計量の上限の後は `__mimoid_last_error()` が `2` のまま残ったため、例外の印（`DATA_OFF_EXC_ACTIVE`、`crates/mimoid-native/src/lib.rs:1015`）とエラーの値が残ることが原因だと推測する。
照合の失敗は、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)（`accepted-pending`）の止め方ではなく、`error` と同じ形で戻った。
シングルスレッドモードの同時の呼び出しは、切り替えの無い版でも落ちるため、今の制約である。

ライブラリの大きさは、シングルスレッドモードで `4,176,352` バイトから `4,304,608` バイト（`3.1` %）、マルチスレッドモードで `2,345,992` バイトから `2,474,616` バイト（`5.5` %）に増えた。
最初に組んだ版のライブラリでは、大域のシンボル 602 個のうち 590 個が切り替えの関数を持ち、その多くは `Prelude` の関数とインスタンスの辞書だった（`nm -g` と `nm` で数えた）。

試作では、二つの実装上の誤りが見つかった。
一つ目は、ライブラリが libc の関数（`pthread_key_create` など）を `bl` で呼ぶだけでは、オブジェクトに未定義のシンボルとして載らず、`bl` が自分を指したまま止まったことである。
ライブラリが外の関数を呼ぶときは、取り込む名前の一覧（`aarch64.rs:930-935` の `push_import`）に足さなければならない。
二つ目は、公開の関数の結果を `if` で比べずに返すと、遅延した値が評価前のサンクのまま返ることである（`languages/haskell/src/lower.rs:580-583` は、`mimoid_entry` があると公開の関数の型に合わせた包みを作らない）。
これは切り替えとは関係しない、今の公開の関数の性質である。

## 実装すること

### 1. 実行用のスタックの大きさ

`CompileOptions` に、実行用のスタックの大きさ `run_stack_bytes: u64` を足す。
既定値は、新しい公開の定数 `DEFAULT_RUN_STACK_BYTES`（`1 << 30`、1 GiB）とする。
`0` はスタックを切り替えないことを表す。
`0` でない値は、2 MiB 以上で 64 KiB の倍数でなければならず、ほかの値はコンパイルのエラーにする。
64 KiB は、対象の OS のページの大きさ（4 KiB、16 KiB、64 KiB）のどれでも割り切れる。

切り替えを行う対象は、`TargetTriple`（`options.rs:12-23`）のうち `Aarch64AppleDarwin`、`Aarch64UnknownLinuxGnu`、`X86_64UnknownLinuxGnu`、`X86_64UnknownLinuxMusl` である。
`X86_64PcWindowsGnu`、`X86_64PcWindowsMsvc`、および Wasm の三つの対象では、`run_stack_bytes` は出力を変えない。

### 2. 予約と切り替え

切り替えの関数（「3」と「4」）は、スレッドごとに次の状態を持つ。

- `base`: 予約した領域の下端（予約していなければ `0`）。
- `nest`: そのスレッドで、予約したスタックの上で動いている切り替えの関数の入れ子の数。

切り替えの関数は、呼ばれると次を行う。

1. `nest` が `0` でなければ、`nest` を 1 増やして切り替えずに本体を呼び、戻ったら 1 減らして返す。
   ホストの関数から公開の関数へ再入した呼び出しと、公開の関数の中から別の公開の関数を呼んだ呼び出しは、この経路を通る。
2. `base` が `0` なら、大きさ `S = run_stack_bytes` の領域を、読み書きできる無名の私有の写像として `mmap` で予約する（Linux では `MAP_NORESERVE` を付ける）。
   続けて、下端の `G = 1 MiB` を `MAP_FIXED` と `PROT_NONE` の `mmap` で番兵のページに置き換える。
   どちらかが失敗したら、得た写像を `munmap` で戻し、`base` を `0` のまま、切り替えずに本体を呼んで返す。
3. `nest` を `1` にし、スタックポインタを予約の上端（16 バイト境界）に切り替えて本体を呼ぶ。
   mimoid の関数は、引数をすべて整数のレジスタ（aarch64 では `x0` から `x7`）とスタックで受け取り（`aarch64.rs:5944-5952`）、戻り値を `x0` で返す（`aarch64.rs:7891-7897`）。
   切り替えの関数は、引数のレジスタを保ち、スタックで渡る引数（aarch64 では 9 個目から。x86_64 は試作していない）を、切り替えの前のスタックから予約したスタックへ写す。
4. 本体から戻ったら、元のスタックポインタを切り替えの関数のフレームポインタから戻し、`nest` を 1 減らして、本体の戻り値を返す。

mimoid の `error`、照合の失敗、計量の上限は、どれも関数から普通に戻る（「調査した事項」の 9）。
したがって、4 は例外のときも通り、`nest` とスタックポインタは呼ぶ前に戻る。
ライブラリの外の関数（`mmap`、`munmap`、`pthread_key_create`、`pthread_getspecific`、`pthread_setspecific`、`calloc`、`free`）は、取り込む名前の一覧に足す（「調査した事項」の 9）。

予約は、スレッドが終わるか、ホストが「6」の関数を呼ぶまで残す。
2 回目以降の呼び出しは予約を使い回すため、最も外側の呼び出しで増える費用は、状態の読み書きとスタックポインタの切り替えだけである。

状態の置き場所は、並行の形で分ける。
シングルスレッドモードでは、ランタイムのデータ領域に `base` と `nest` を置き、一つの予約を使う。
シングルスレッドモードは、今も同時に一つのスレッドからだけ呼べる（2 個のスレッドから同時に呼ぶと、切り替えの無い版でも落ちる。「調査した事項」の 9）。
別のスレッドから順に呼ばれたときは、予約を共有する。
マルチスレッドモード（[ADR 0095](0095-multithreaded-concurrent-runtime.md)）では、スレッドごとの記憶域が無い（「調査した事項」の 5）ため、POSIX のスレッド固有データを使う。
最初の呼び出しで、比較と交換で選ばれた一つのスレッドが `pthread_key_create` を一度だけ呼び、ほかのスレッドはキーができるまで待つ。
キーを作れなかったとき、またはスレッド固有データを置けなかったときは、切り替えずに本体を呼ぶ。
状態は `pthread_getspecific` と `pthread_setspecific` で読み書きし、キーの後始末の関数は、スレッドが終わるときにそのスレッドの予約を `munmap` で戻す。
このため、マルチスレッドモードのライブラリは、Linux でもホストの libc の `pthread_key_create`、`pthread_getspecific`、`pthread_setspecific` を取り込む。

マルチスレッドモードの予約の費用は、スレッドの数に比例する。
試作では、スレッドを 800 回作って終えても仮想の大きさは増えず、後始末の関数が予約を戻した（「調査した事項」の 9）。
公開の関数を呼んだスレッドごとに `S` の仮想アドレス空間を予約し、触れたページはそのスレッドが終わるか「6」の関数を呼ぶまで残る。
1 GiB の予約は、x86_64 と aarch64 の利用者の仮想アドレス空間（128 TiB 程度、推測）に比べて小さいが、同時に生きるスレッドが多いホストは `run_stack_bytes` を小さくする。

### 3. 実行形式の入口

`EmitKind::Exe` では、実行形式の入口が利用者の入口の関数を切り替えの関数として呼ぶ。
入口の関数から戻った後の処理（例外の報告、結果の出力、終了）は、元のスタックの上で動く。

### 4. ライブラリの公開の関数

`EmitKind::StaticLib`、`EmitKind::SharedLib`、`EmitKind::Obj` では、公開の関数（`is_pub` か名前が `main` の関数）ごとに切り替えの関数を作り、公開の名前の大域のシンボルにする。
本体は内部の名前のシンボルにし、mimoid の中の呼び出しは本体を直接呼ぶ。
ホストはどの大域のシンボルも呼べるため、`Prelude` の関数やインスタンスの辞書も含めて、公開の関数をすべて包む。
その費用は、ライブラリの大きさで 3.1 %（シングルスレッドモード）と 5.5 %（マルチスレッドモード）、呼び出し 1 回あたり数ナノ秒である（「調査した事項」の 9）。
大域にするランタイムの関数（`__mimoid_drop` など）は切り替えない。
これらは利用者のコードを動かさず、`__mimoid_drop` の深さは [ADR 0165](0165-drop-thunk-results-with-pointer-reversal.md) で入力によらなくなったためである。

ホストが MCOR を mimoid でライブラリにして組み込む形（peg-hs の `build-mimoid-parser.sh` と emet）も、同じバックエンドを通るため、この切り替えを持つ。
C のシムは静的ライブラリの公開の関数を呼ぶため、C のシムを変えずに既定の `run_stack_bytes` で切り替わる。
`compile_to_host_native_exe` はオプションを取らないため、C のシムで使う大きさは `DEFAULT_RUN_STACK_BYTES` に決まる。
テストのために、`CompileOptions` を受け取る `compile_to_host_native_exe_with_options` を足し、`compile_to_host_native_exe` はそれを既定のオプションで呼ぶ。

### 5. ホストの責任とする範囲

Windows のネイティブと Wasm では、mimoid はスタックを切り替えず、ホストがスタックを大きくする。
したがって、これらの場では、ホストが表の設定をしない限り、一般のコードの深い再帰はホストの既定のスタックで溢れる。
Wasm で切り替えないのは、Wasm のコードがスタックポインタを持たず、実行のスタックの大きさを決められるのがホストの実行環境だけだからである。
Windows で切り替えないのは、Windows で実行形式を動かして確かめる手段が CI に無い（「調査した事項」の 5）ためである。
加えて、Windows はスレッドの情報ブロックにスタックの範囲を持つため、スタックポインタだけを替えると OS の検査と食い違うおそれがある（推測。本 ADR では確かめていない）。

| ホスト | 要る設定 | 受け持つリポジトリ | 追い先 |
| --- | --- | --- | --- |
| emet のネイティブ（Darwin と Linux） | 無い。mimoid が公開の関数で切り替える。`emet-builtin-parser` の 64 MiB のスレッドと、`src/cst.rs:4217,4327` の 2 MiB のテストのスレッドはそのままでよい | mimoid | 本 ADR |
| emet のネイティブ（Windows） | mimoid の公開の関数を、`run_stack_bytes` 以上のスタックのスレッドから呼ぶ | emet | emet の issue |
| Aleph のネイティブ | emet を子のプロセスとして動かす（`emet_wasm.rs:471`）ため、emet の行に従う | emet | emet の行と同じ |
| Aleph の webview（Tauri の Web Worker） | スタックを大きくする API が無い。「7」の上限が残る | Aleph | Aleph の issue（深い入力を webview に渡さないか、ネイティブで動かすか） |
| Node.js | `worker_threads` の `Worker` の中で動かし、`resourceLimits.stackSizeMb` を `1024` にする。メインスレッドの `--stack-size` は使わない | ホストのリポジトリ（mimoid のテストの実行器は mimoid） | 本 ADR（実行器）、ほかは各ホスト |
| wasmtime の埋め込み | `Config::max_wasm_stack` を `1 << 30` にし、Wasm を呼ぶスレッドのスタックを `max_wasm_stack` に 8 MiB を足した大きさ以上にする（非同期の実行では `async_stack_size` を同じだけにする） | ホストのリポジトリ | 各ホスト |
| ブラウザ | スタックを大きくする API が無い。「7」の上限が残る | ホストのリポジトリ | mimoid の issue（ブラウザでの上限の計測） |

wasmtime の行の 1 GiB は、wasmtime の CLI が `-W max-wasm-stack=1073741824` で深さ `1,000,000` の `foldr` を通し、`2,000,000` で `call stack exhausted` になった計測（「調査した事項」の 2）による。
8 MiB は、wasmtime の説明（`max_wasm_stack` は Wasm が使ってよい量であり、それを呼ぶスレッドのスタックはホストのコードの分も含めて大きくなければならない）に沿って、ホストのコードのために残す量として決めた値であり、計測で決めたものではない。

### 6. 触れたページを戻す関数

ライブラリに、大域のランタイムの関数 `__mimoid_release_run_stack()` を足す。
この関数は、呼んだスレッドの `nest` が `0` で `base` が `0` でなければ、予約を `munmap` で戻して `base` を `0` にする。
`nest` が `0` でないとき（予約したスタックの上から呼ばれたとき）は、何もしない。
次の公開の関数の呼び出しは、予約し直す。

切り替えの関数は、戻るたびには触れたページを戻さない。
macOS の `madvise` は常駐の大きさを減らさず、1 回に数ミリ秒かかった（「調査した事項」の 4）ためである。
長く動くホスト（エディターや言語サーバーなど）は、深い入力を処理した後に、手の空いたときに `__mimoid_release_run_stack()` を呼ぶ。

### 7. 大きなスタックを取れないホスト

Aleph の webview の Web Worker やブラウザのように、ホストがスタックを大きくできない環境では、生成したコードのスタックの使い方で上限が決まり、本 ADR はその上限を変えない。
計測した上限は「調査した事項」の 1、3、6 のとおりであり、Chrome の Web Worker では `foldr` が深さ `520`、`foldl` が `678` までである。
TOML のパーサーは、Node.js のメインスレッドの既定のスタックで、flat の 200 行と深さ 10 の入れ子で溢れる。
Aleph の webview（WKWebView）、Safari、Firefox の上限は測っておらず、mimoid の issue で計測を追う。

この環境でスタックが溢れたときは、ホストの機構で失敗する。
V8 では公開の関数の呼び出しから `RangeError: Maximum call stack size exceeded` が投げられ、wasmtime では `call stack exhausted` のトラップになる（どちらも計測した）。
スタックが溢れたインスタンスには、評価の途中のサンクの状態や [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の継続スタックが残りうるため、本 ADR はそのインスタンスを続けて使えるとは定めず、ホストは捨てて作り直す。

mimoid の診断として報告したいホストは、計量を有効にし、`default_depth_limit` をホストのスタックに収まる深さより小さく決める。
そうすれば、スタックが溢れる前に `ERR_DEPTH_LIMIT` で止まり、`__mimoid_last_error()` が `2` を返す（「調査した事項」の 7 では、上限が `1000` と `2000` で止まり、`4000` では先に `RangeError` になった）。
どの値なら溢れる前に止まるかはプログラムとホストで変わるため、本 ADR は値を決めない。

### 8. ネイティブで予約を使い切ったとき

ネイティブで予約を使い切ると、番兵のページに触れてシグナルで終わる。
計測した形は、macOS の aarch64 で、予約した領域（切り替えの試作、`EmitKind::Exe` の試作、pthread の版）では `SIGBUS`（終了コード `138`）、OS のメインスレッドでは `SIGSEGV`（終了コード `139`）である（「調査した事項」の 1 と 4）。
Linux と x86_64 での番兵のページのシグナルは測っていない（推測では `SIGSEGV`）。
予約に失敗して切り替えなかったときは、呼ばれたスレッドのスタックで動き、その上限で同じように終わる。
Windows はホストの責任であり、本 ADR の範囲では失敗の仕方を定めない（Windows のスタックの溢れは例外 `STATUS_STACK_OVERFLOW` で終わる、と推測する。本 ADR では確かめていない）。

### 9. この設計で一般のコードが動かない場所

次の場では、本 ADR を入れても、一般のコードの深い再帰が動かない。
それぞれで動かすのに要るものを併せて書き、本 ADR ではどれも実装しない。

| 場 | 動かない範囲 | 動かすのに要るもの |
| --- | --- | --- |
| ブラウザと Aleph の webview の Wasm | Chrome の Web Worker で `foldr` の深さ 520 を超えるもの（「調査した事項」の 3） | 大きさを決められる Wasm のスタック切り替え（stack switching の提案）か、伸びるスタックが既定で使えるようになること、または `Force` を分割して継続をヒープに置く変換（トレードオフの第一の代替案） |
| Node.js と wasmtime で、ホストが表の設定をしないとき | 既定のスタックで溢れる深さ（「調査した事項」の 1） | ホストの設定（「5」の表） |
| Windows のネイティブ | ホストのスレッドのスタックで溢れる深さ | Windows での切り替えの実装（ファイバーの `CreateFiberEx` で大きなスタックを作るか、スレッドの情報ブロックのスタックの範囲を合わせて替える）と、Windows で実行形式を動かす CI のテスト |
| 予約の大きさを超える深さ | 1 GiB を使い切る深さ（`poly` の深さ 1,000,000 で最大常駐が約 0.9 GB だったため、その少し上で尽きる。推測） | `run_stack_bytes` を大きくすること。診断を出すには、シグナルのハンドラー（「実装しないこと」） |
| シングルスレッドモードを、複数のスレッドから同時に呼ぶホスト | すべての深さ（切り替えの無い今も落ちる） | マルチスレッドモードを使うこと |
| 予約したスタックの上で動くホストのコールバックが、自分のスタックの範囲を前提にするとき | Rust の溢れの検出や、Go の実行時のように、スレッドのスタックの範囲を調べる実行環境（推測。確かめていない） | コールバックを元のスタックに戻して呼ぶ仕組み（後続の ADR） |
| Linux と x86_64 | 動かしていないため未確認 | 実装の PR の CI の初回で確かめる |

### 10. テストの実行器と文書

Haskell の E2E テストの実行器（`languages/common/src/harness.rs`）の今の関数は変えず、Wasm を Node.js のメインスレッドの既定のスタックで動かし続ける（[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) と [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) のテストは、既定のスタックの確かめとして残る）。
新しく、Wasm を `resourceLimits.stackSizeMb` を `1024` にした `Worker` の中で動かす関数を足す。
`Worker` の中の例外は、メッセージを標準エラーに書き、終了コード `1` で終える。

`docs/specifications.md` の [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) を引く段落の後に、`run_stack_bytes` と `DEFAULT_RUN_STACK_BYTES`、切り替えの対象と規則、`__mimoid_release_run_stack()`、ホストの責任とする範囲の表、大きなスタックを取れないホストでの上限と失敗の仕方、一般のコードが動かない場所の表を、本 ADR へのリンクつきで書く。
README にはスタックの記述が無いため、変えない。
`.github/workflows/ci.yml` の `haskell-e2e` のシャードの対象に `adr018*` を足し、`languages` の系統の対象から除く。

## 実装しないこと

- 生成するコードの本体（mSSA、Wasm、ネイティブの関数の本体）は変えない。
  `Force` の分割と継続のクロージャは入れない。
- `Prelude` の `foldr`、`foldl`、`listFoldr`、`listFoldl` の定義は変えない。
- Windows のネイティブでは切り替えず、実行形式のヘッダーのスタックの大きさも変えない。
  Windows の振る舞いは本 ADR の前と同じであり、確かめていない（未確認）。
- Wasm のスタック切り替えと、ブラウザで深い再帰を動かすための変換は入れない（「実装すること」の 9）。
- シングルスレッドモードを複数のスレッドから同時に呼べるようにはしない。
- 例外と計量の上限の後に、ライブラリの次の呼び出しが `0` を返す今の性質（「調査した事項」の 9）は変えない。
- ネイティブで予約を使い切ったときに、シグナルのハンドラーで mimoid の診断を出すことはしない。
  `sigaltstack` と `sigaction` の取り込みと、Linux の libc を使わない実行形式の入口でのハンドラーの登録が要るため、後続の ADR で扱う。
- 番兵のページ `G` より大きいフレームを持つ関数に対するスタックの探り（stack probe）は足さない。
- 切り替えの関数が戻るたびに、触れたページを戻すことはしない（「実装すること」の 6）。
- Wasm の JS のグルーや、ホスト用の実行器を mimoid の成果物として出すことはしない。
- emet と Aleph の側の変更（Windows のスレッド、Aleph の webview に渡す入力の大きさ、`__mimoid_release_run_stack()` を呼ぶ時機）は、本 ADR では実装しない。
  それぞれのリポジトリの ADR か issue で扱う。
- golem の計測は行わない。
  指示者の伝えたところでは golem は今の mimoid を通らないため、測れない。
- [ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) と [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の仕組みは変えない。

## 型とデータ構造

`crates/mimoid-ir/src/options.rs` に、次を足す。
`mimoid` のクレートは、この定数を再公開する。

```rust
/// Stack bytes a native entry or exported function runs on (ADR 0182): 1 GiB, reserved
/// per thread and committed on touch.
pub const DEFAULT_RUN_STACK_BYTES: u64 = 1 << 30;
/// Inaccessible bytes at the low end of the reserved stack (ADR 0182).
pub const RUN_STACK_GUARD_BYTES: u64 = 1 << 20;

pub struct CompileOptions {
    // ...
    /// Stack bytes native entries and exported functions run on (ADR 0182). `0` keeps the
    /// caller's stack. Nonzero values must be at least 2 MiB and a multiple of 64 KiB.
    pub run_stack_bytes: u64,
}
```

`CompileOptions::default()` の `run_stack_bytes` は `DEFAULT_RUN_STACK_BYTES` とする。
`CompileOptions` は `#[non_exhaustive]` を付けないため、構造体の式で全部の欄を書く利用者はビルドが壊れるが、emet は `..Default::default()` を使うため壊れない（「調査した事項」の 5）。

スレッドごとの状態は次のとおりである。

| 場所 | 名前 | 中身 | 初期値 |
| --- | --- | --- | --- |
| シングルスレッドのデータ領域 | `DATA_OFF_RUN_STACK_BASE` | `u64` | `0` |
| シングルスレッドのデータ領域 | `DATA_OFF_RUN_STACK_NEST` | `u64` | `0` |
| マルチスレッドのデータ領域 | `DATA_OFF_RUN_STACK_KEY` | `pthread_key_t` と、作ったかどうかの印（`u64` を 2 個） | `0` |
| マルチスレッドのスレッド固有データ | なし | `{ base: u64, nest: u64 }` の 16 バイト | 最初の呼び出しで作る |

## 不変条件

- I1: 切り替えの対象で `run_stack_bytes` が `0` でないとき、`EmitKind::Exe` の実行形式は利用者の入口の関数を予約したスタックの上で評価し、深さ `200,000` の `foldr (+) 0 (replicate n 1)` は `200000` を出力して終了コード `0` で終わる。
- I2: 予約か番兵の `mmap` が失敗したとき、プログラムは `run_stack_bytes` が `0` のときと同じ標準出力と終了コードで終わる。
- I3: 切り替えの対象で、C のシム（静的ライブラリの公開の関数）は、`foldr`、`foldl`、`strictLen` の深さ `200,000` をそれぞれ出力し、これを同じ実行形式で 3 回動かしてどれも同じ出力になる。
- I4: ホストの関数から公開の関数へ再入した呼び出しと、ネストした公開の関数の呼び出しは、最も外側の呼び出しだけがスタックを切り替え、内側と外側の両方が正しい値を返す。
- I5: Wasm の三つの対象と Windows の二つの対象の出力のバイト列は、`run_stack_bytes` の値によらず同じである。
- I6: マルチスレッドモードのライブラリで、2 個のスレッドが同時に公開の関数を呼び、それぞれ深さ `200,000` の `foldr` を評価すると、どちらも正しい値を返す。
- I7: `stackSizeMb: 1024` の `Worker` の Node.js で、`foldr` と `foldl` と `strictLen` の深さ `20,000` は、それぞれ `20000` を出力する。
- I8: 「調査した事項」の 7 の三つの式は、Node.js の既定のスタック、`stackSizeMb: 1024` の `Worker`、`EmitKind::Exe`、および C のシムのどれでも、表の値を出力する。
- I9: Node.js の既定のスタックのメインスレッドと、`run_stack_bytes = 0` の C のシムで、`strictLen` の深さ `20,000` は `20000` を、[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) の `T.length (T.concat (replicate 20000 "line"))` は `80000` を出力する。Node.js の既定のスタックの `foldr` の深さ `20,000` は、終了コードが `0` でなく、標準エラーに `RangeError` を含む。
- I10: `run_stack_bytes` が `0` でなく、2 MiB 未満か 64 KiB の倍数でないとき、コンパイルはエラーを返す。
- I11: `__mimoid_release_run_stack()` を最も外側で呼んだ後の公開の関数の呼び出しは、予約し直して正しい値を返す。予約したスタックの上から呼んだ `__mimoid_release_run_stack()` は何もしない。
- I12: 公開の関数が `error`、照合の失敗、計量の上限で戻った後、`nest` は `0` に戻っており、`__mimoid_release_run_stack()` が予約を戻す。
- I13: マルチスレッドモードのライブラリを呼んだスレッドが終わると、そのスレッドの予約は戻る。スレッドを 8 個ずつ 100 回作って終えた後の仮想の大きさは、1 回目の後の大きさから `run_stack_bytes` 以上は増えない。
- I14: 末尾でない再帰、相互再帰、自前のモナドの上の `mapM_`、`foldl`、`seq` の無いアキュムレータ、導出した `(==)` の深さ 300,000 は、切り替えの対象のライブラリの公開の関数から呼んで正しい値を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `run_stack_bytes = 0` の `EmitKind::Exe` で `foldr` の深さ `200,000` | シグナルで終わる（I1 の対照。8 MiB のスタックの上限は深さ `18,612` 前後で、10 倍以上離れている） | I1 |
| `run_stack_bytes = 2 MiB`（最小）の `EmitKind::Exe` で `foldr` の深さ `1` | `1` を出力する | I1 |
| `run_stack_bytes = 2 MiB - 64 KiB`、および `2 MiB + 1` | コンパイルのエラー | I10 |
| 既定の `run_stack_bytes` の `EmitKind::Exe` で `foldr` の深さ `0`、`1`、`200,000` | `0`、`1`、`200000` | I1 |
| `run_stack_bytes = 1 << 56`（予約できない大きさ）の `EmitKind::Exe` で `foldr` の深さ `100` | `100` を出力する | I2 |
| C のシムで `foldr`、`foldl`、`strictLen` の深さ `200,000` を 3 回 | どの回も `200000` | I3 |
| ホストの関数から公開の関数へ再入し、内側で深さ `200,000` の `foldr` を評価する | 内側と外側の値が正しい | I4 |
| 同じプログラムの Wasm と Windows の `EmitKind::Obj` を、`run_stack_bytes` が `0` と既定で出す | バイト列が等しい | I5 |
| マルチスレッドモードで 2 個のスレッドから同時に深さ `200,000` | どちらも `200000` | I6 |
| `stackSizeMb: 1024` の `Worker` で `foldr`、`foldl`、`strictLen` の深さ `20,000` | `20000` | I7 |
| 遅延性の三つの式 | `True`、`[1,2,3]`、`1` | I8 |
| Node.js の既定のスタックと `run_stack_bytes = 0` の C のシムで、`strictLen` の深さ `20,000` と [ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) の例 | `20000` と `80000`。Node.js の `foldr` の深さ `20,000` は `RangeError` | I9 |
| 深い呼び出しの後に `__mimoid_release_run_stack()` を呼び、もう一度深さ `200,000` | `200000` | I11 |
| `error` で戻った後に `__mimoid_release_run_stack()` を呼ぶ | 仮想の大きさが `run_stack_bytes` だけ減る | I12 |
| 引数 12 個の公開の関数（9 個目から後はスタック）で、最後の引数を深さに使う | 正しい値 | I14 |
| マルチスレッドモードで、スタックが 512 KiB のスレッド 8 個 × 100 回、深さ 20,000 | どれも正しい値で、仮想の大きさが増え続けない | I13 |

## 受けいれ条件

- A1: `languages/haskell/tests/adr0182.rs` が、CI の `haskell-e2e` の `macos-15`（`Aarch64AppleDarwin`）と `ubuntu-latest`（`X86_64UnknownLinuxGnu`）で通る。
  このテストは I1、I2、I3、I7、I8、I9 を確かめる。
  `X86_64UnknownLinuxGnu` は手元で動かしていないため、実装の PR の CI の初回で確かめる。
  `Aarch64UnknownLinuxGnu` と `X86_64UnknownLinuxMusl` は CI で動かす環境が無いため、A2 のコード生成のテストだけで確かめる。
- A2: `crates/mimoid-native/tests/adr0182.rs` が、CI の `rust` の系統で通る。
  このテストは I4、I5、I6、I10、I11、I12、I13 を、mSSA で組んだプログラムと C のホストで確かめる。
- A2b: `languages/haskell/tests/adr0182_lib.rs` が、CI の `haskell-e2e` の `macos-15` と `ubuntu-latest` で通る。
  このテストは I14 を、一般のコードの Haskell のモジュールを `EmitKind::StaticLib` に下ろし、C のホストから呼んで確かめる。
  C のホストをリンクして動かす部分は、ホストの OS が切り替えの対象のとき（`macos-15` と `ubuntu-latest`）だけ動かす。
- A3: peg-hs の TOML パーサー（「調査した事項」の 6 の組み立て）で、flat 10,000 行と深さ 10,000 の入れ子の入力を、既定の `run_stack_bytes` の C のシムと `stackSizeMb: 1024` の `Worker` で解析すると、どちらも符号 `0` を返し、CBOR の出力の長さが「調査した事項」の 6 の切り替えの試作の値（`15,887,551` と `5,479,129`）に等しい。
  また、`run_stack_bytes = 0` の C のシムでは、同じ二つの入力がシグナルで終わる。
  この条件は、TOML パーサーのコンパイルに手元で 401 秒かかり、CI の 5 分の上限に入らないため、手で確かめ、結果を `docs/benchmarks/` に記録する。
- A4: 既存のテストと、[`docs/budgets.md`](../budgets.md) と [`docs/budgets-nightly.md`](../budgets-nightly.md) の予算を、変えずに満たす。
  Wasm の出力は変わらない（I5）ため、新しい大きさの予算は足さない。
- A5: wasmtime とブラウザは手で確かめる。
  wasmtime は CI に無く、ブラウザは CI で動かす仕組みが無い。
  ブラウザ（Chrome、Firefox、Safari、Aleph の webview）の上限の計測は mimoid の issue で追い、結果を `docs/benchmarks/` に記録する。
- A6: `docs/specifications.md` が「実装すること」の 10 のとおり更新されている。

## テスト設計

- `languages/haskell/tests/adr0182.rs`:
  深さを `n.bin` の長さで決め、`foldr`、`foldl`、`strictLen`、遅延性の三つの式、[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) の例を順に出力する 1 個のプログラムを、テストごとに一度だけフロントエンドに通し、出力の形だけを変える。
  - `adr0182_i1_i2_i3_native_run_stack`: C のシム（既定と `0`）と `EmitKind::Exe`（既定、`0`、`1 << 56`、2 MiB）を出し、境界の表の I1、I2、I3 の行を確かめる。
    出力は 6 個であり、「調査した事項」の 8 の見積もりから 100 秒から 150 秒かかると見積もる（推測）。
  - `adr0182_i7_i8_i9_wasm_and_default_stacks`: Wasm と、`run_stack_bytes = 0` の C のシムを出し、`Worker` と Node.js の既定のスタックと C のシムで I7、I8、I9 を確かめる。
    出力は 2 個であり、60 秒から 90 秒かかると見積もる（推測）。
  - 二つのテストは `haskell-e2e` の別のシャードに入りうるため、それぞれが 5 分に収まればよい。
- `languages/haskell/tests/adr0182_lib.rs`:
  - `adr0182_i14_general_deep_code_in_library`: 「調査した事項」の 9 のモジュールを一度だけ下ろし、C のホストから深さ 300,000 で呼ぶ。
    試作では、5 個の出力を下ろすのに 116〜144 秒、一つでは 44 秒かかった（負荷のある手元）。
- `crates/mimoid-native/tests/adr0182.rs`（mSSA で組む）:
  - `adr0182_i4_reentry_and_nested_exports`: ホストの関数から公開の関数へ再入する形と、公開の関数が別の公開の関数を呼ぶ形を、C のホストで動かす。
  - `adr0182_i5_wasm_and_windows_ignore_run_stack_bytes`: Wasm の三つの対象と Windows の二つの対象の `EmitKind::Obj` のバイト列を比べる。
  - `adr0182_i6_multithread_per_thread_reservation`: マルチスレッドモードの静的ライブラリを、C のホストの 2 個のスレッドから同時に呼ぶ。
  - `adr0182_i10_rejects_invalid_run_stack_bytes`: 不正な二つの値でコンパイルがエラーを返すことを確かめる。
  - `adr0182_i11_release_run_stack`: 最も外側と、ホストの関数の中（予約したスタックの上）から `__mimoid_release_run_stack()` を呼ぶ。
  - `adr0182_i12_release_after_error`: 例外で戻った後に解放し、仮想の大きさの減りを確かめる。
  - `adr0182_i13_thread_churn`: スレッドを 8 個ずつ 100 回作って終え、仮想の大きさを確かめる。
- 手で確かめるもの:
  - A3: TOML パーサーを「調査した事項」の 6 の手順で組み、入力を変えて動かす。
  - A5: wasmtime は、ホストの関数を定数を返す関数として持つ `stub.wat` で、`wasmtime run -W max-wasm-stack=1073741824 --preload golem_host=stub.wat --invoke mimoid_entry` が深さ `1,000,000` の `foldr` で終了コード `0` になることを確かめる。
    ブラウザは「調査した事項」の 3 の手順で上限を測る。

## トレードオフ

第一の代替案である、`Force` を分割して継続をヒープに置く案は採らない。
この案は、ホストのスタックによらず深い入力を通せるため、Aleph の webview とブラウザでも効く。
しかし、「文脈」の計測のとおり、peg-hs の TOML パーサーの Wasm が `1.78` 倍になり（本 ADR では確かめ直していない）、golem と peg-hs のような大きなプログラムでは、この増分が配布物と読み込みの時間にそのまま乗る。
本 ADR の方式は、生成するコードの本体を変えないため、Wasm の出力は変わらない（I5）。
ネイティブでは公開の関数ごとに切り替えの関数が一つ増え、ライブラリが 3.1〜5.5 % 大きくなり、呼び出しが数ナノ秒遅くなる（「調査した事項」の 9）。
その代わりに、本 ADR では、大きなスタックを取れない Wasm のホストで一般のコードが動かない（「実装すること」の 9）。
そこで一般のコードを動かす必要が出たときは、その案を Wasm の出力に限って入れることを、後続の ADR で検討する。

第二の代替案である Wasm のスタック切り替え（JSPI と stack switching）は採らない。
Node.js `v26.15.0` で JSPI は使えるが、切り替え先のスタックの既定の大きさも `984` KiB であり、伸びるスタックは実験的なフラグの後ろにある（「調査した事項」の 2）。
加えて、ホストの呼び出しを非同期にする変更が要る。

第三の代替案である伸びるスタック（growable stacks）とセグメントスタックは採らない。
V8 の伸びるスタックは既定で切られており、ホストがフラグを付けられない環境では使えない。
ネイティブのセグメントスタックは、すべての関数の入口に残りの検査を足すため、生成するコードの本体を変えない本 ADR の方針と合わない。

第四の代替案である `Prelude` の書き換えは採らない。
`foldl` を `foldl'` に置き換えると、`foldl (\_ x -> x) 0 [error "boom", 1]` の結果が変わる（今は `1` を返す、「調査した事項」の 7）。
`foldr` は遅延性のために正格にも末尾再帰にもできず、一般のコードの深い再帰（末尾でない再帰、相互再帰、モナドのコード）は `Prelude` の外にある。

第五の代替案である、ライブラリの公開の関数を呼ぶスレッドのスタックを、Darwin と Linux でもホストに任せる方式（この草稿の前の版）は採らない。
peg-hs のパーサーはライブラリとして動き、emet は 64 MiB のワーカーでもスタックが溢れた（[ADR 0101](0101-bound-native-stack-usage-for-generated-parsers.md) の文脈）。
ホストごとにスレッドの大きさを合わせる方式では、ホストが増えるたびに同じ取り決めを守らせる必要があり、守られないと入力の大きさで落ちる。
mimoid の公開の関数の入口で切り替えれば、ホストは何も設定せずに深い入力を処理できる。
試作では、スタックが 512 KiB のホストのスレッドからでも深さ 20,000 を処理し、ホストの C の関数は予約したスタックの上で動いて再入もできた（「調査した事項」の 9）。
その代わりに、公開の関数ごとの切り替えの関数、スレッドごとの予約、マルチスレッドモードでの libc のスレッド固有データの取り込みが要る。

第六の代替案である、実行形式のヘッダーや `setrlimit` でメインスレッドのスタックを大きくする方式は採らない。
macOS のメインスレッドのスタックは `ulimit -Hs` の `65520` KiB を超えられず（「調査した事項」の 2）、Linux の ELF にはメインスレッドのスタックの大きさを決める欄が無く（推測）、どちらもライブラリには使えない。

[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の「トレードオフ」の第三の代替案は、Wasm の `max-wasm-stack` を引き上げる案を、入力の長さに比例するスタックの消費が残るとして退けた。
本 ADR も、その消費が残ることは変えない。
本 ADR がそれでも大きなスタックを採るのは、関数の呼び出しを経る深い再帰を変換で消す費用（第一の代替案）が、予約の上限と常駐に残るページの費用より大きいと判断したためである。
[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) と [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の仕組みは残すため、`strictLen` のような連鎖は、既定のスタックでも通る（I9）。

予約したスタックの費用は、深く再帰した分だけ常駐に残ることである。
深さ `1,000,000` の `foldr` では、切り替えの試作の最大常駐メモリが `691,044,352` バイトになり、そのうちおよそ 450 MB から 480 MB がスタックだと見積もる（推測）。
切り替えの関数が戻るたびに戻すと、macOS では `madvise` が効かず、`munmap` と予約し直しは 512 MiB に触れた後で 9.4 ミリ秒かかる（「調査した事項」の 4）。
そこで本 ADR は、戻す時機をホストに任せ、`__mimoid_release_run_stack()` を用意する。
Linux で `vm.overcommit_memory` が `2` のときは `MAP_NORESERVE` が効かず予約に失敗しうる（推測）が、そのときは I2 のとおり呼ばれたスレッドのスタックで動く。

## 参考文献

- [ADR 0095: Wasm 共有メモリおよびネイティブ向けの原子参照カウントとマルチスレッド並行ランタイム](0095-multithreaded-concurrent-runtime.md)
- [ADR 0101: 生成パーサーのネイティブ実行時スタック消費量を抑制する](0101-bound-native-stack-usage-for-generated-parsers.md)
- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0163: 知らない名前の組み込みをビルドで拒み、照合の失敗で実行を止める](0163-reject-unknown-builtins-and-abort-on-match-failure.md)
- [ADR 0165: 評価済みサンクの結果を落とすことと、ポインタ反転による有界スタックの回収](0165-drop-thunk-results-with-pointer-reversal.md)
- `tett23/mimoid` `469abcf`: `languages/common/src/cli.rs:53-88,345-347`、`crates/mimoid-native/src/aarch64.rs:182-195,809-816,868-894,906,1172,1909-1913,2059-2063,4723,4744`、`crates/mimoid-native/src/x86_64.rs:5114,5379`、`crates/mimoid-native/src/linker/macho_link.rs:584-586`、`crates/mimoid-native/src/lib.rs:1837-1838,1876-1877`、`crates/mimoid-native/tests/adr0162.rs:872-876`、`crates/mimoid-native/tests/boxed_alloc_argument.rs:106-125`、`crates/mimoid-ir/src/options.rs:12-23,141-151,176,223-224`、`crates/mimoid-wasm/src/wasm_embed.rs:31,1069-1097`、`.github/workflows/ci.yml:110,288-299,383,386,414,423`
- `tett23/mimoid` `4cd4380`: `crates/mimoid-native/src/aarch64.rs:930-935,5944-5952,7891-7897`、`crates/mimoid-native/src/lib.rs:1015`、`languages/haskell/src/lower.rs:580-583`、`.github/workflows/ci.yml:384,414,423,434`
- [`tett23/peg-hs` `758ba17`: `scripts/build-mimoid-parser.sh`](https://github.com/tett23/peg-hs/blob/758ba17ac10421e1ed44ac19466b00e566a635e8/scripts/build-mimoid-parser.sh)
- [`tett23/golem` `22a95e2`: `modules/golem-layout/src/Golem/Layout/Paginate.hs:420-432`](https://github.com/tett23/golem/blob/22a95e26a28d63637f7709bf3b1bc9136aaeb898/modules/golem-layout/src/Golem/Layout/Paginate.hs#L420-L432)
- [`tett23/emet`: `src/cst.rs`](https://github.com/tett23/emet/blob/main/src/cst.rs)
- [Node.js `worker_threads`: `resourceLimits`](https://nodejs.org/api/worker_threads.html#new-workerfilename-options)
- [wasmtime `Config::max_wasm_stack`](https://docs.rs/wasmtime/latest/wasmtime/struct.Config.html#method.max_wasm_stack)
- [WebAssembly JavaScript Promise Integration（JSPI）の提案](https://github.com/WebAssembly/js-promise-integration)
