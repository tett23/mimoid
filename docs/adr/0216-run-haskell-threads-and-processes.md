# ADR 0216: Haskell の `forkIO` と `MVar` を一つずつ動く OS のスレッドで動かし、`System.Process` を足す

Status: superseded-pending {"changes":[{"part":"「順番を持つスレッドだけが動く」の表に安全点を足し、「読んでから書く関数」の条件を変えること。「GHC と違う所」の、計算だけを続けるスレッドの行を消し、`callProcess` などの間の Ctrl-C の行を変えること","by":["docs/adr/0250-stop-haskell-computation-at-safepoints.md"],"kind":"supplement"},{"part":"「スレッドごとの状態」に四つの語を足し、「評価中のサンクに出会ったとき」の登録した関数が「例外が届いた」を返せるようにすること","by":["docs/adr/0250-stop-haskell-computation-at-safepoints.md"],"kind":"supplement"},{"part":"「実装しないこと」のうち、非同期の例外、`forkOS`、`forkOn`、`threadStatus`、スレッドの弱い参照を実装すること","by":["docs/adr/0250-stop-haskell-computation-at-safepoints.md"],"kind":"supplement"},{"part":"「子スレッドの入口」の表の、何も書かずに終わる例外に `BlockedIndefinitelyOnSTM` を足し、「全てのスレッドが待つとき」の判定に `retry` で待つスレッドを足すこと","by":["docs/adr/0251-add-haskell-stm.md"],"kind":"supplement"},{"part":"「実装しないこと」のうち、`STM` を実装すること","by":["docs/adr/0251-add-haskell-stm.md"],"kind":"supplement"}],"depends":["docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0196-write-haskell-handles-to-their-own-files.md"]}

## 文脈

最初の目標は、golem-layout と peg-hs を mimoid で動かすことである。
この目標に残る穴の一つが、`Control.Concurrent` と `System.Process` である。
[ADR 0190](0190-check-the-type-of-haskell-exceptions.md) と [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) は、どちらも別の ADR に回した。

peg-hs のコマンドは、GHC と、作った構文解析器を子プロセスとして動かす。
標準エラー出力を `forkIO` のスレッドで読み、標準出力を元のスレッドで読む（peg-hs `758ba17` の `packages/peg-cli/app/ProcessBytes.hs:19-27`）。
一つずつ読むと、読んでいない側のパイプが一杯になったときに、子プロセスが止まり、読む側も終わらない。
そのため、一つのスレッドが読むのを待つ間に、ほかのスレッドが動く必要がある。

一方、複数のスレッドが同時に Haskell のコードを動かす必要は無い。
同時に動かすには、参照カウントを原子的に更新する `ConcurrencyMode::MultiThread` で、プログラムの全体を作ることになる。

この ADR は、Haskell のスレッドを OS のスレッドで作り、同時に動くのは一つだけにする。
待つ操作の間だけ、ほかのスレッドに順番を譲る。
`System.Process` は、この譲る仕組みの上に作る。

二つを一つの ADR で決める。
子プロセスの終わりを待つ操作と、パイプを読む操作が、いつ順番を譲るかを、二つに分けて決められないからである。
実装は段に分ける。

## 調査した事項

mimoid は main `06a9de0`、GHC は 9.10.3（`-threaded`）で調べた。
動かしたのは、macOS の aarch64 だけである。
負荷の高い機械（負荷平均が 290 から 420）で計ったので、時間は目安である。

### 使われている関数

試験、ベンチマーク、例を除くソースから、import した名前を文字列で数えた。
「157 パッケージ」は、golem の全体が固定する外部のパッケージである。

| 範囲 | スレッドと `MVar` | プロセス |
| --- | --- | --- |
| peg-hs（`758ba17`） | 1 個のモジュール。`forkIO`、`newEmptyMVar`、`putMVar`、`takeMVar` | 2 個。`createProcess`、`withCreateProcess`、`proc`、`waitForProcess`、`getCurrentPid`、`CreateProcess (..)`、`StdStream (..)` |
| golem-layout | 0 | 0 |
| golem の残り（`d28157602`、試験の部品と `experiments` を除く） | 6 個。`MVar` の関数、`forkIO`、`forkFinally`、`threadDelay`、`rtsSupportsBoundThreads`、`runInBoundThread` | 2 個。peg-hs の関数と、`cwd`、`NoStream` |
| 157 パッケージ | 22 個 | 8 個 |

157 パッケージで使う数の多い関数は、次のとおりである。

- スレッド: `threadDelay` 10、`newMVar` 9、`newEmptyMVar` 8、`forkIO` 8、`timeout` 8、`takeMVar` 7、`putMVar` 7、`modifyMVar_` 7、`readMVar` 6、`modifyMVar` 6、`withMVar` 5。`killThread` と `throwTo` は 3 ずつ。
- プロセス: `waitForProcess` 5、`createProcess` 4、`shell` 3、`proc` 3、`createPipe` 3、`readProcess` 3、`createProcess_` 3。

スレッドを使う 22 個のうち 12 個は、`MVar` などだけを使い、スレッドを作らない。
使う名前が、この ADR の関数だけで足りるのは、22 個のうち 10 個、プロセスでは 8 個のうち 6 個である。
`timeout`、`killThread`、`throwTo`、`forkIOWithUnmask` を足すと、10 個は 16 個になる。

golem の残りのうち、`golem-lsp` は `STM` も使うので、この ADR だけでは動かない。

### 譲る方式の試作

Haskell の側は main のままで、今あるホスト効果を C の側で読み替えて、この ADR の方式を試した。
使った `mimoid-hs` は、`7223089`（main より前の、[ADR 0178](0178-drop-unreachable-haskell-base-library-functions.md) の枝）の `languages/haskell/target/release` にあったバイナリである。

C の側は、錠を一つ持ち、錠を持つスレッドだけが mimoid のコードを動かす。
読む前に錠を放し、読んだ後に取り直す。
錠を渡すときは、ランタイムのデータ領域のうち、スレッドごとに要る 9 個の語を入れ替える。

| 試したこと | 結果 |
| --- | --- |
| 標準エラー出力へ 3,000,000 バイト、続けて標準出力へ 2,000,000 バイトを書く子プロセスを、二つのスレッドで読む | 両方の全てを読めた |
| 子スレッドで `error` を投げて捕まえる | 正しい文面。元のスレッドに影響しない |
| 二つのスレッドが、値を 100,000 往復渡し合う | 正しい値。12.2 秒。スレッドの切り替え 1 回で約 57 マイクロ秒 |
| 子スレッドで、末尾でない再帰を 100,000 段動かす | 正しい値 |
| 同じ再帰を、9 個の語を入れ替えずに動かす | 終了コード `132` で落ちる |
| 一つのスレッドが評価の途中で待つサンクを、別のスレッドが使う | 終了コード `133` で止まる |

最後の行は、`t = unsafePerformIO (takeMVar c)` の形である。
今のランタイムは、評価中のサンクに出会うと、自分の値を使う循環とみなして止める（`crates/mimoid-native/src/aarch64.rs` の `check_bh` の枝）。
同じ形のプログラムは、GHC では正しく終わる（`7` と `6`）。

### 原子的な参照カウントの費用

`Int` の二分木に 100,000 回足すことを 6 回繰り返すプログラムを、同じ中間表現から、二つの形で作って比べた。
使ったのは、別の作業でビルドした `mimoid` のライブラリで、`aarch64.rs` は main と同じである。
CPU 時間の中央値（5 回）は、`SingleThread` が 3.95 秒、`MultiThread` が 3.30 秒で、原子的な方が速かった。
速い理由は調べていない。
x86_64 では計っていない。
この結果からは、原子的な更新が遅いとは言えないので、方式を選ぶ理由には使わない。

### GHC の動作

| 操作 | 結果 |
| --- | --- |
| `main` が先に終わる | 子スレッドは、途中で消える。終了コード `0` |
| 子スレッドの、捕まえない `error` | 標準エラー出力に文面を書き、`main` は続く。終了コード `0` |
| 子スレッドの `exitWith (ExitFailure 3)` | 同じく文面を書くだけで、プログラムは終わらない |
| 誰も入れない `MVar` を `main` が待つ | `thread blocked indefinitely in an MVar operation` の例外 |
| `threadDelay (-5)` | すぐに戻る |
| `putMVar` を、`readMVar` と `takeMVar` が待つ `MVar` に行う | 両方に届く。その後の `tryPutMVar` は `True` |
| 別のスレッドが読んでいる `Handle` を `hClose` する | 読み終わるのを待ってから閉じる |
| 無いコマンド | `nope-xyz: createProcess: posix_spawnp: does not exist (No such file or directory)` |
| 無い `cwd` | 同じ形で、コマンドの名前を書く |
| 終了コード `300`、`kill -9`、`terminateProcess` | `ExitFailure 44`、`ExitFailure (-9)`、`ExitFailure (-15)` |
| `waitForProcess` を二度呼ぶ | 同じ値 |
| 子プロセスの `SIGPIPE` | 既定の動作に戻る（`yes \| head -1` の `yes` は `141`） |
| `UseHandle h` で渡した `h` | `createProcess` の後に閉じている |
| `callProcess "sh" ["-c", "exit 2"]` | `callProcess: sh "-c" "exit 2" (exit 2): failed` の例外 |
| パイプの `Handle` の `show` | `{handle: fd:12}` |
| `createPipe` の `Handle` の `show` | `{handle: <file descriptor: 12>}` |
| 評価中のサンク `t` を使う `atomicModifyIORef' r (\n -> (n + t, ()))` が待つ間に、別のスレッドが `r` に 100 を足す。`t` は `1` になる | `101`。どちらの足し算も残る |
| `atomicModifyIORef'` の関数が、新しい値か結果で例外を投げる | 例外になる。新しい値で投げたときは、`IORef` の中身も例外を投げる値になる |
| 一部のスレッドだけが、誰も入れない `MVar` を待つ | そのスレッドに例外 |
| `threadDelay` で眠るスレッドがあるときに、`main` が誰も入れない `MVar` を待つ | `main` に例外 |
| ほかのスレッドがパイプを読んで待つ間に、自分の値を使うサンクを評価する | `<<loop>>` の例外 |
| 子プロセスが `SIGINT` で終わる | `spawnCommand` と `waitForProcess` は `ExitFailure (-2)`。`callCommand` と `system` は `user interrupt` の例外 |
| 引数 `"a\0b"` を `echo` に渡す | `a` だけが渡り、成功する |

C だけの試しで、次も確かめた。

- `SIGPIPE` を無視したまま子プロセスを作ると、`yes` は `141` でなく `1` で終わる。`posix_spawnattr_setsigdefault` を使うと `141` になる。0196 は `SIGPIPE` を無視すると決めているので、この指定が要る。
- `waitid` に `WNOWAIT` を付けると、終わりを待った後に、`waitpid` でもう一度状態を取れる。
- パイプの子の側の、元の記述子を閉じずに `sh -c 'exec >&-; sleep 3'` を動かすと、親に出力の終わりが届くまで 3.05 秒かかった。`posix_spawn_file_actions_addclose` で閉じると 0.04 秒だった。GHC が使う process 1.6.26.1 も閉じる（`cbits/posix/posix_spawn.c:76`）。
- 一つのプロセスで作れたスレッドは 16,383 個だった。1 GiB の予約は 130,597 個できた。

### 待つ規則のモデル検査

「評価中のサンクに出会ったとき」と「全てのスレッドが待つとき」の規則を TLA+ のモデルに書き、TLC 2.19（tla2tools v1.7.4）で調べた。
スレッド 3 個、`MVar` 2 個、サンク 2 個で、一つのスレッドが順番を譲るか、`MVar` かサンクを使う操作は 2 回までとした。
`MVar` を 1 個にし、操作を 3 回までに増やした範囲（492,148 個の状態）でも、下の表の一行目は同じ結果だった。
公平さは、動ける遷移があればいつか進むことと、OS の中の待ちがいつか終わることだけを仮定した。

| サンクを待つスレッドの起こしかた | 結果 |
| --- | --- |
| この ADR の規則 | 96,292 個の状態の全てで、違反は無い |
| 調べ直して待ちに戻るスレッドも、ほかを起こす | 反例がある。`main` が `MVar` を待ち、別のスレッドが、`MVar` を待つスレッドの評価中のサンクを待つと、調べ直しを繰り返し、例外がいつまでも届かない |

調べた性質は、次の四つである。

- 動けるスレッドは、待ち行列にちょうど一度だけ並ぶ。`MVar` を待つスレッドは、その `MVar` の並びにいる。
- 何も動けないとき、サンクを待つスレッドの待つ相手は、評価中のサンクである。
- 循環と報告するとき、サンクを待つスレッドの間に、待つ相手の輪がある。
- プログラムは、`main` が終わるか、循環の報告で必ず終わる。

例外で巻き戻す処理は、一つの遷移にまとめた。
値の中身と渡す順、`Handle`、子プロセスは、モデルに入れていない。

## 実装すること

### 段

| 段 | 内容 | 前提 |
| --- | --- | --- |
| 1 | スレッド、`MVar`、`threadDelay` | 0190、0196 の段 2 |
| 2 | `System.Process` | 段 1 |

### 順番を持つスレッドだけが動く

`forkIO` は、OS のスレッド（pthread）を一つ作る。
mimoid のコードを動かし、ヒープに触れてよいのは、「順番」を持つスレッドだけとする。
順番は、`shim.c` が錠と待ち行列で管理し、待ち始めた順に渡す。

順番を渡すのは、次のときだけとする。

| 操作 | 渡しかた |
| --- | --- |
| `Handle` の読み書きと `hWaitForInput`（`rt_hget_some_into`、`rt_hput_bytes`、`rt_hwait`） | OS を呼ぶ前に放し、戻ってから待ち行列に並ぶ |
| `threadDelay` | 眠る前に放し、起きてから並ぶ。`0` 以下なら `yield` と同じ |
| `waitForProcess` | 待つ前に放し、終わってから並ぶ |
| 値の無い `MVar` の `takeMVar` など | 起こされるまで並ばない |
| `yield` | 放して、すぐに並ぶ |
| スレッドの終わり | 放す |
| 使用中の `Handle` への操作と `hClose` | 先の操作が終わるまで並ばない |
| ほかのスレッドが評価中のサンクを使う | 「評価中のサンクに出会ったとき」のとおり |

最後の行のため、値を評価する所では、どこでも順番が渡りうる。
読んでから書くまでを一度に行う関数は、「読んでから書く関数」の節の決まりに従う。

錠の受け渡しがメモリの順序を保証するので、参照カウントは今の原子的でない形のままでよい。
コンパイルは `ConcurrencyMode::SingleThread` で行う。

順番を渡すコードは、`rt_thread_fork` に届くプログラムの `shim.c` にだけ書き出す。
ほかのプログラムの命令とホスト効果の動作は変わらない。

読み書きの途中のバイト列は、呼んだスレッドが参照を持つので、ほかのスレッドが動いても解放されない。
順番を放している間に、OS は、このバイト列の中身だけを読み書きする。
参照の数とヘッダーには触れない。

OS から戻ったら、`errno` を写してから、順番を取り直す。
0196 の表は、待つ間に広がって場所が変わりうるので、取り直した後に、番号で要素を引き直す。

同じ `Handle` への操作は、0196 の表に「使用中」の印を付け、先の操作が終わるまで待たせる。
`hClose` も待つ。

### スレッドごとの状態

ランタイムのデータ領域（`crates/mimoid-native/src/lib.rs:1066-1099`）のうち、次の 9 個の語をスレッドごとに持つ。

| 語 | 理由 |
| --- | --- |
| `DEPTH` | 呼び出しの深さ |
| `EXC_ACTIVE`、`EXC_VAL` | 投げている途中の例外 |
| `FORCE_YIELD_CHILD`、`FORCE_YIELD_CONT`、`FORCE_CONT_HEAD`、`FORCE_CONT_LEN` | サンクを評価する途中の、続きの積み重ね |
| `RUN_STACK_BASE`、`RUN_STACK_NEST` | [ADR 0182](0182-run-haskell-on-large-stacks.md) の実行用のスタック |

ライブラリの出力に、この語を入れ替える関数 `__mimoid_swap_thread_state(save, load)` を足す。
`rt_thread_fork` を `host_effects` に持つモジュールだけに書き出す。
新しいスレッドは、`DEPTH` に初めの値を、ほかに `0` を入れて始める。
`EXC_ACTIVE`、`EXC_VAL`、`FORCE_YIELD_CHILD`、`FORCE_YIELD_CONT` は、順番を渡すときには普通 `0` と見られる（推測）が、分けずに入れ替える。

ほかの語は全てのスレッドで共有する。
`ERR` は、ヒープの上限などの、続けられない失敗を表す。
子スレッドの入口から戻ったときに `ERR` が立っていれば、`main` で起きたときと同じ終わりかたで、プログラムを終える。

実行用のスタックは、スレッドごとに 0182 の大きさで予約し、スレッドの終わりに `__mimoid_release_run_stack` で返す。

### 子スレッドの入口

`rt_thread_fork` は、動作の閉包を受け取る。
C の側は `__mimoid_dup` で参照を一つ増やし、新しいスレッドから、`_hs_run_thread` に渡して呼ぶ。
`_hs_run_thread` は、`Handle` の書き出しも含めて Haskell の側に書き、次のとおりに例外を終える。

| 子スレッドの捕まえない例外 | 動作 |
| --- | --- |
| `BlockedIndefinitelyOnMVar`、`ThreadKilled` | 何も書かずに、そのスレッドを終える |
| ほか（`ExitCode` も含む） | 0190 の形の文面を標準エラー出力に書き、そのスレッドを終える |

`main` の終了コードは変わらない。
`main` が終わると、順番を持ったままプロセスを終える。
ほかのスレッドは、後始末を動かさずに消える。

[ADR 0184](0184-call-c-functions-from-haskell.md) は、C から Haskell への呼び返しを、`HostCall` を始めたのと同じスレッドだけに許す。
`_hs_run_thread` は、中間表現では公開の関数（`is_pub`）にする。
0182 の実行用のスタックに切り替わり、`shim.c` からリンクできるのは、公開の関数だけだからである（`crates/mimoid-native/src/aarch64.rs:831-845`、`lib.rs:887-892`）。
利用者の `foreign export` ではなく、`shim.c` だけが呼ぶので、0184 の検査を通さない。
0184 の検査は、「順番を持つスレッドか」に変えず、そのまま残す。
子スレッドの中で始めた `HostCall` への呼び返しは、同じスレッドなので許される。
「`HostCall` を始めたスレッド」の記録は、C の側のスレッドごとの場所に置き、入れ子の呼び出しから戻るときに前の値に戻す。
一つの大域の場所に置くと、呼び返しの中で順番を譲った後に、別のスレッドの `HostCall` が上書きし、正しい呼び返しを止めるからである。

### 評価中のサンクに出会ったとき

ほかのスレッドが評価している途中のサンクは、循環ではないので、待つ必要がある。
評価済みか、評価前のサンクを使う速い経路は変えない。
評価中のサンクに出会い、循環の失敗を報告する直前にだけ、ホストが登録した関数を呼ぶ。
[ADR 0220](0220-evaluate-haskell-top-level-values-once.md) の、一番上の値のセルも同じに扱う。

登録した関数は、そのスレッドを「サンク待ち」にして、順番を放す。
サンク待ちのスレッドは、待ち行列に並ばず、進めるスレッドに数えない。

サンク待ちのスレッドは、次の規則で起こす。

1. サンク待ちでないスレッドが順番を放すたびに、サンク待ちの全てを待ち行列に並べる。
2. 順番が来たら、関数から戻り、ランタイムがサンクの状態を調べ直す。
3. まだ評価中なら、サンク待ちに戻る。このときに順番を放しても、ほかのサンク待ちは起こさない。

3 の制限が無いと、二つのスレッドが互いを起こし続ける。
サンクの評価の終わりを知らせる命令は足さない。
評価を終えたスレッドも、いつか順番を放すので、1 で起きる。

動けるスレッドが無くなったときの扱いは、「全てのスレッドが待つとき」の節で決める。
関数が `0` を返すと、ランタイムは今と同じに循環を報告する。
登録が無いプログラムでは、今と同じに、すぐ報告する。
この変更は、aarch64 と x86_64 の両方の生成に入れる。

### 読んでから書く関数

GHC が一度に行うと決めている関数は、読んでから書くまでの間に、利用者の値を評価しない。
評価の途中で順番が渡ると、その間に別のスレッドが書いた値を、上書きして失うからである。
`IORef`、`STRef`、可変の配列の関数を調べた結果は、次のとおりである。

| 関数 | 読んでから書くまでに評価するか | 扱い |
| --- | --- | --- |
| `atomicModifyIORef'`（`languages/haskell/lib/Data/IORef.hs:41-45`） | する。`f a` と新しい値 | 直す |
| `atomicModifyIORef`（同 34 行から） | しない。`f a` を遅延したまま書く | 変えない。試験で確かめる |
| `modifyIORef'`、`modifySTRef'`（`Data/STRef.hs:22-23`） | する | 変えない。GHC も同じ順で、一度には行わない |
| `modifyIORef`、`modifySTRef` | しない | 変えない |
| [ADR 0205](0205-add-haskell-arrays.md) の `modifyArray'` | する | 変えない。array 0.5.8.0 も同じ順である（`Data/Array/Base.hs:1063-1070`） |
| 0205 の `modifyArray` | しない | 変えない |
| [ADR 0206](0206-add-haskell-data-vector.md) の可変の列の `modify`、`unsafeModify` | しない | 変えない |
| 0206 の `modifyM`、`unsafeModifyM` | する。渡された動作を実行する | 変えない。vector 0.13.2.0 も同じ順である（`Data/Vector/Generic/Mutable.hs:735-736`） |
| この ADR の `MVar` の関数 | しない | 「`MVar`」の節の決まりに従う |

`atomicModifyIORef'` は、遅延した結果を先に書き、その後で評価する。

```haskell
atomicModifyIORef' r f = do
  a <- readIORef r
  let p = case f a of q@(a', _) -> a' `seq` q
  writeIORef r (fst p)
  case p of (_, b) -> b `seq` return b
```

この形は、結果 `b` も評価し、例外のときに `IORef` に例外を投げる値を残すので、GHC と同じになる。
今の mimoid は、`b` を評価せず、例外のときに `IORef` を変えない。
手元の `mimoid-hs`（コミットは確かめていない）と GHC で、更新、結果、例外の後の中身が一致した。
スレッドと組み合わせては、動かしていない。

`atomicWriteIORef`、`atomicModifyMutVar2#`、`casMutVar#`、`casArray#` は、main に無い。
後の ADR で足すときも、同じ決まりに従う。

### `MVar`

`MVar` は Haskell の側に書く。
`IORef` の状態を読んでから書くまでの間は、順番を渡す操作を呼ばず、利用者の値も評価しない。
並びは、書く前に評価し終える。
このため、読み書きの間に、ほかのスレッドは入らない。

```haskell
newtype MVar a = Prim'MVar (IORef (MVarState a))

data MVarState a
  = Full a [(ThreadId, a, IORef Wake)]            -- 値と、入れるのを待つスレッド
  | Empty [(ThreadId, Bool, IORef (Maybe a))]     -- 読むか取るのを待つスレッド。Bool は取る方

data Wake = Waiting | Done | Cancelled
```

並びは、待ち始めた順に取り出せる形なら、リストでなくてよい。
値を入れるときは、まず `readMVar` で待つ全てに渡し、次に、先頭の `takeMVar` に渡す。
値は、待つスレッドの `IORef` へ直に渡すので、起きる前に別のスレッドが取ることは無い。
`Eq` は、中の `IORef` が同じ場所かで決める。
比べる組み込みを一つ足す。

足す関数は、次のとおりとする。型と意味は GHC に合わせる。

| モジュール | 名前 |
| --- | --- |
| `Control.Concurrent.MVar` | `MVar`、`newMVar`、`newEmptyMVar`、`takeMVar`、`putMVar`、`readMVar`、`swapMVar`、`tryTakeMVar`、`tryPutMVar`、`tryReadMVar`、`isEmptyMVar`、`withMVar`、`withMVarMasked`、`modifyMVar`、`modifyMVar_`、`modifyMVarMasked`、`modifyMVarMasked_` |
| `Control.Concurrent` | 上の全て、`ThreadId`、`forkIO`、`forkFinally`、`myThreadId`、`yield`、`threadDelay`、`getNumCapabilities`（いつも `1`）、`rtsSupportsBoundThreads`（いつも `False`）、`runInBoundThread` |
| `Control.Exception` | `BlockedIndefinitelyOnMVar` |

`runInBoundThread` は、`-threaded` を付けない GHC と同じく例外にする。
golem は、`rtsSupportsBoundThreads` が `True` のときだけ呼ぶ。

### 全てのスレッドが待つとき

順番を持つスレッドも、並ぶスレッドも、OS の中で待つスレッドも無くなったら、`MVar` を待つ全てのスレッドに `BlockedIndefinitelyOnMVar` を投げる。
順番は、`main` に先に渡す。
投げられたスレッドは、`MVar` の並びから外す。

サンク待ちのスレッドは、この判定で、動けるスレッドに数えない。
`MVar` を待つスレッドとサンク待ちのスレッドの両方が残ったら、先に `MVar` の例外を投げる。
例外で評価が巻き戻ると、サンク待ちのスレッドが進めるようになりうるからである。

`MVar` を待つスレッドが無く、サンク待ちのスレッドだけが残ったら、「評価中のサンクに出会ったとき」の関数が `0` を返す。
このとき、待つ相手は必ず輪になっている。

### `System.Process`

`shim.c` は `posix_spawnp` で子プロセスを作る。

- パイプの親の側には `FD_CLOEXEC` を付ける。作ってから付けるまで順番を放さないので、別の子プロセスに漏れない。
- パイプの子の側は、`0` から `2` に写した後、写した先と違うなら、元の記述子を `posix_spawn_file_actions_addclose` で閉じる。閉じないと、子が標準出力を閉じても、親に終わりが届かない。
- `createPipe` は、両方の側に `FD_CLOEXEC` を付ける。
- 子プロセスの `SIGPIPE` は、既定の動作に戻す。
- `cwd` は `posix_spawn_file_actions_addchdir_np` で変える。
  この関数は、glibc では 2.29 から、macOS では 10.15 からある。それより古い glibc では、`System.Process` を使うプログラムのビルドが失敗する。musl の下限は未確認である。
- 引数、環境変数、パスは、0196 の `UTF-8//ROUNDTRIP` で変換する。途中に `U+0000` があれば `invalid argument` の例外にする。

パイプの親の側は、0196 の表に入れて `Handle` にする。
初めの符号は `utf8` とし、名前は `fd:<記述子>` とする。
`createPipe` の `Handle` の名前は、GHC と同じ `<file descriptor: <記述子>>` とする。
`UseHandle` で渡した、標準の三つでない `Handle` は、`createProcess` が閉じる。`createProcess_` は閉じない。

終わりは `waitid` の `WNOWAIT` で待ち、順番を取り直してから `waitpid` で状態を取って、`ProcessHandle` に覚える。
二つのスレッドが同じ子を待つときは、後から順番を取ったスレッドが、覚えた状態を先に調べて返す。
待つ間に別のスレッドが状態を取り、`waitid` が `ECHILD` で戻ったときも、同じに覚えた状態を返す。
状態を取るまでプロセスの番号は使い回されないので、`terminateProcess` が別のプロセスに信号を送ることは無い。
信号で終わった子は、GHC と同じく `ExitFailure` の負の値にする。

`withCreateProcess` は `bracket` で書く。
後始末は、`terminateProcess` を呼び、パイプを閉じ、別のスレッドで終わりを待つ。

| 種類 | 名前 |
| --- | --- |
| 型 | `CreateProcess (..)`、`CmdSpec (..)`、`StdStream (..)`、`ProcessHandle`、`Pid` |
| 作る | `proc`、`shell`、`createProcess`、`createProcess_`、`withCreateProcess`、`spawnProcess`、`spawnCommand`、`createPipe` |
| 待つ、止める | `waitForProcess`、`getProcessExitCode`、`terminateProcess`、`cleanupProcess`、`getPid`、`getCurrentPid` |
| まとめて行う | `callProcess`、`callCommand`、`readProcess`、`readProcessWithExitCode`、`readCreateProcess`、`readCreateProcessWithExitCode`、`system`、`rawSystem`、`showCommandForUser` |

`CreateProcess` の欄は GHC と同じ全てを置く。
使えるのは、`cmdspec`、`cwd`、`env`、`std_in`、`std_out`、`std_err` とする。
`close_fds`、`create_group`、`delegate_ctlc`、`new_session`、`child_group`、`child_user` を既定の値から変えると、`unsupported operation` の例外にする。
黙って無視しない。
GHC の `callProcess`、`callCommand`、`system`、`rawSystem` は、中で `delegate_ctlc` を `True` にする（process 1.6.26.1 の `System/Process.hs:353`、`371`、`1115`、`1131`）。
mimoid では、この四つも既定の値で作り、例外にしない。
Windows だけの欄は、GHC の macOS と Linux と同じく無視する。

### ホスト効果

次のものを足す。失敗は 0196 の番号で返す。

| 名前 | 引数 | 返す値 |
| --- | --- | --- |
| `rt_thread_fork` | 閉包 | スレッドの番号（`2` 以上） |
| `rt_thread_self` | なし | 番号。`main` は `1` |
| `rt_thread_park` | なし | 起こされたら `0`、全てが待つなら `-1` |
| `rt_thread_unpark` | 番号 | `0`。まだ待っていなければ、次の `park` がすぐ戻る |
| `rt_thread_yield` | なし | `0` |
| `rt_thread_delay` | マイクロ秒 | `0` |
| `rt_proc_spawn` | 引数と環境を並べたバイト列、結果を書くバイト列 | プロセスの番号 |
| `rt_proc_wait` | プロセスの番号、待つか | 終わりの状態。まだなら `-12` |
| `rt_proc_signal` | プロセスの番号、信号 | `0` |
| `rt_pipe` | 結果を書くバイト列 | `0` |
| `rt_getpid` | なし | 番号 |

OS がスレッドを作れないとき、`forkIO` は `resource exhausted` の例外にする。

### 動く所

| 作りかた | スレッド | `MVar` | プロセス |
| --- | --- | --- | --- |
| `mimoid-hs` の実行形式（macOS、Linux） | 動く | 動く | 動く |
| 同じ（Windows） | `forkIO` が例外 | 動く | 例外 |
| C を使わない単独の実行形式（[ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)） | ビルドの誤り | 動く | ビルドの誤り |
| wasm | `forkIO` が例外 | 動く | 例外 |
| C ABI のライブラリ、emet | `forkIO` が例外 | 動く | 例外 |

例外は `unsupported operation` とする。
ビルドの誤りは、0196 と同じく、使えない関数の名前を示す。

例外にする所では、ホスト効果を読み込まず、`forkIO` とプロセスの関数を `-3`、`rt_thread_park` を `-1` の定数に置き換える。
スレッドが一つなら、`MVar` を待つことは、起こす相手がいないことと同じだからである。
このため、`MVar` を使うライブラリも、wasm の読み込みは増えない。
`threadDelay` は、`mimoid-hs` の wasm32-wasip1 の実行形式では `poll_oneoff` で眠り、ライブラリと emet では例外にする。

中間表現から直に作る `EmitKind::Exe` は、ホスト効果を使うプログラムには選ばれない（`languages/common/src/cli.rs` の `needs_host`）。
そのため、この形の実行形式は変わらない。

Linux では、古い glibc のために `-pthread` を付けてリンクする。

### 文書

[仕様](../specifications.md)に、順番を渡す操作の表、足した関数、動く所の表、次の節の違いを書く。
[ADR 0095](0095-multithreaded-concurrent-runtime.md) の `MultiThread` との関係も書く。

### ほかの ADR との関係

採択するときに、次の部分を、この ADR が補足したと記録する。

- [ADR 0184](0184-call-c-functions-from-haskell.md) の「公開した関数」の、呼び返しを許すスレッドの決まりに、記録の置き場所を足すこと。
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) の「捕まえない例外」の表に、子スレッドの扱いを足すこと。
- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md) の失敗の番号に `-12` を、`Handle` の表に「使用中」の印を足し、`hClose` を待たせること。
- [ADR 0220](0220-evaluate-haskell-top-level-values-once.md) の「循環」の節の報告の前に、ほかのスレッドの評価を待つこと。

## GHC と違う所

GHC の欄のうち、動かして確かめたのは「GHC の動作」の表にあるものだけである。
ほかは推測である。

| 所 | GHC | mimoid |
| --- | --- | --- |
| 計算だけを続けるスレッド | 決まった時間で、ほかのスレッドに替わる | 表の操作に着くまで替わらない |
| 複数のコア | `-threaded -N` なら同時に動く | 一つずつ動く |
| `foreign import safe` の C の関数が待つ間 | `-threaded` なら、ほかのスレッドが動く | 動かない |
| 一部のスレッドだけが、誰も起こさない `MVar` を待つ | ガーベジコレクションのときに、そのスレッドへ例外を投げる | 全てが待つまで投げない |
| `threadDelay` で待ち続けるスレッドが残る | 同じく投げる | 投げない |
| 循環した値を、ほかに動けるスレッドがあるときに使う | `<<loop>>` の例外 | ほかのスレッドが全て待つか終わるまで報告しない |
| スレッドの数 | 数十万でも作れる | OS の上限まで（手元の macOS で 16,383） |
| `callProcess`、`callCommand`、`system`、`rawSystem` の間の Ctrl-C | 親は待ち続け、子が `SIGINT` で終わると `user interrupt` の例外 | 親も `SIGINT` で終わる。子だけが `SIGINT` で終わると、`system` と `rawSystem` は `ExitFailure (-2)`、ほかの二つは失敗の例外 |
| 引数、環境変数、パスの途中の `U+0000` | 引数は、その前までを渡す | `invalid argument` の例外 |
| `createPipe` の記述子 | 別に作った子プロセスにも開いたまま残る | 残らない。`UseHandle` で渡したものだけが届く |

peg-hs の使いかたは、どれにも当たらない。
golem の `golem-lsp` は、計算の長い処理の間、ほかの要求に答えるのが遅れうる（推測）。

## 実装しないこと

- 非同期の例外。`killThread`、`throwTo`、`timeout`、`forkIOWithUnmask`、Ctrl-C を `UserInterrupt` にすること。使うと、名前が無いという誤りになる。157 パッケージの 6 個が、これだけで止まるので、最初の目標の後に別の ADR で決める。`mask` の類は、0190 のとおり、渡された動作をそのまま実行する。
- `Chan`、`QSem`、`forkOS`、`forkOn`、`threadWaitRead`、`threadStatus`、弱い参照。
- `STM`、`async`、`GHC.Conc` の `par` と `pseq`（golem の `golem-pdf` が使う）。
- 複数のスレッドで同時に計算すること。0095 の `MultiThread` で扱う。
- 決まった時間で、スレッドを替えること。
- `interruptProcessGroupOf`、`System.Process.Internals`、`createPipeFd`。
- `WorkDir.hs` が使う `getMonotonicTimeNSec`、`System.Posix.Directory`、`System.Directory` の残り。別の ADR が要る。
- Windows のスレッドとプロセス。

## 不変条件

- I1: 順番を持たないスレッドは、mimoid のコードを動かさず、ヒープに触れない。ただし、参照を持つバイト列の中身を OS が読み書きすることを除く。
- I2: スレッドが OS の中で待つ間、並ぶスレッドがあれば、そのうちの一つが動く。
- I3: `MVar` に入れた値は、ちょうど一つの `takeMVar` に届く。待つスレッドには、待ち始めた順に渡す。
- I4: 一つのスレッドの例外、深い再帰、評価の途中の状態は、ほかのスレッドの結果を変えない。
- I5: ほかのスレッドが評価している途中の値を使っても、循環として報告しない。
- I6: 全てのスレッドが待つと、プログラムは止まり続けず、`main` に例外が届く。
- I7: `waitForProcess` は、何度呼んでも、どのスレッドから呼んでも、同じ値を返す。
- I8: 閉じたパイプは、別の子プロセスにも、パイプを渡した子プロセスの余分な記述子にも、開いたまま残らない。
- I9: `rt_thread_fork` に届かないプログラムでは、`Handle` の読み書きが錠を使わない。
- I10: この ADR の関数に届かないプログラムの成果物は、変わらない。ただし、「評価中のサンクに出会ったとき」の、失敗を報告する枝と、`atomicModifyIORef'` は除く。
- I11: `atomicModifyIORef` と `atomicModifyIORef'` の更新は、ほかのスレッドの更新と重なっても失われない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 標準エラー出力へ 3,000,000 バイト、続けて標準出力へ 2,000,000 バイトを書く子を、`readProcessBytes` で読む | 両方の全てと `ExitSuccess` | I2 |
| 0 バイト、1 バイト、65,536 バイト、65,537 バイトを両方へ書く子 | 同じ長さ | I2 |
| 標準入力に 1,000,000 バイトを渡し、`cat` の出力を読む | 同じ内容 | I2 |
| 二つのスレッドが 10,000 往復、値を渡し合う | `10000` | I3 |
| 三つのスレッドが `takeMVar` で待つ所へ、`1`、`2`、`3` を入れる | 待ち始めた順に `1`、`2`、`3` | I3 |
| `readMVar` と `takeMVar` が待つ所へ `1` を入れ、続けて `tryPutMVar` | 両方が `1`。`True` | I3 |
| 子スレッドで `error`、`exitWith (ExitFailure 3)` | 標準エラー出力に文面。`main` は続き、終了コード `0` | I4 |
| 子スレッドと `main` が、交互に、末尾でない再帰を 100,000 段動かす | 正しい値 | I4 |
| `t = unsafePerformIO (takeMVar c)` を二つのスレッドで使い、片方が先に `c` へ入れる | `7` と `6` | I5 |
| `let x = x + 1` を、子スレッドが終わった後に使う | 循環として止まる | I5 |
| 二つのスレッドが、互いの評価中のサンクを待つ | 10 秒以内に、循環として止まる | I5 |
| `main` が `MVar` を待ち、子が、別の子の評価中のサンクを待つ。別の子は、誰も入れない `MVar` を待つ | 10 秒以内に、`main` に例外 | I6 |
| 評価中のサンク `t` を使う `atomicModifyIORef'` が待つ間に、別のスレッドが 100 を足す。`t` は `1`。`atomicModifyIORef` でも同じ | `101` | I11 |
| `atomicModifyIORef'` の関数が、新しい値で例外を投げる | 例外。`IORef` の中身も例外を投げる値 | I11 |
| C から呼び返した関数が `takeMVar` で待つ間に、別のスレッドも C の関数を呼ぶ。その後、C がもう一度呼び返す | どちらの結果も正しい | I4 |
| 空の `MVar` を `main` だけが待つ | `BlockedIndefinitelyOnMVar` | I6 |
| `main` と子が、互いの `MVar` を待つ | 10 秒以内に、`main` に例外 | I6 |
| 子が `threadDelay` で 1 秒眠り、`main` が先に終わる | 1 秒待たずに終わる | I1 |
| `waitForProcess` を二つのスレッドから呼ぶ | どちらも同じ値 | I7 |
| 終了コード `0`、`2`、`300`、`kill -9` | `ExitSuccess`、`ExitFailure 2`、`ExitFailure 44`、`ExitFailure (-9)` | I7 |
| `cat` の子を作った後に、別の子を作り、先の標準入力を閉じる | `cat` が終わる | I8 |
| `sh -c 'exec >&-; sleep 3'` の標準出力を終わりまで読む | 1 秒以内に終わりが届く | I8 |
| 無いコマンド、無い `cwd` | `isDoesNotExistError` の例外 | I7 |
| 別のスレッドが読んでいる `Handle` を閉じる | 読み終わってから閉じる | I1 |
| `putStrLn "a"` の実行形式の `shim.c` | 錠の関数を含まない | I9, I10 |
| wasm32-wasip1 で `newMVar`、`modifyMVar`、`takeMVar` | 正しい値。`forkIO` は例外 | I10 |

## 受けいれ条件

- A1: 不変条件の表の入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu で期待のとおりになる。wasm の行は wasm32-wasip1 で確かめる。
- A2: peg-hs の `ProcessBytes.hs` を変えずにコンパイルし、二つの関数が GHC と同じ結果を返す。必要なほかの ADR が入った後に確かめる。
- A3: 既存の試験が通る。
- A4: スレッドを使わない `Handle` の読み書きと、サンクの評価のベンチマークを、変更の前後で交互に 5 回ずつ計る。CPU 時間の中央値が、変更の前より 2% を超えて遅くならない（仮の値）。
- A5: 二つのスレッドが値を 100,000 往復渡し合う時間を、`docs/benchmarks/` に記録する。
- A6: C の `shim.c` を ThreadSanitizer 付きで作り、表のスレッドの入力で、データの競合の報告が無い。mimoid の作るコードは検査の対象に入らない。

## テスト設計

`languages/haskell/tests/adr0216.rs` に次の試験を置く。
どの試験にも、止まり続けたときのための時間の制限を付ける。

- `adr0216_i2_child_outputs_are_read_at_once`
- `adr0216_i3_mvar_values_are_delivered_in_order`
- `adr0216_i4_thread_state_is_separate`
- `adr0216_i4_uncaught_exceptions_end_only_their_thread`
- `adr0216_i5_thunks_under_evaluation_are_waited_for`
- `adr0216_i4_callbacks_may_wait`
- `adr0216_i5_cycles_are_still_reported`
- `adr0216_i6_deadlock_raises_in_main`
- `adr0216_i1_main_ends_without_waiting`
- `adr0216_i1_close_waits_for_a_read`
- `adr0216_i7_exit_codes_are_remembered`
- `adr0216_i8_pipes_do_not_leak_to_other_children`
- `adr0216_i9_i10_programs_without_threads_have_no_lock`
- `adr0216_i10_mvar_works_on_wasm`
- `adr0216_i11_atomic_updates_are_not_lost`

I1 は、A6 と、`shim.c` の全ての経路で順番を確かめる検査用の設定でも見る。

「待つ規則のモデル検査」の節のモデルは、`formal/HaskellThreads.tla` に置き、`formal/` のほかのモデルと同じく CI で動かす。
実装の段で、値の中身を足し、I3 の、値がちょうど一つに、待ち始めた順に届くことも調べる。

## トレードオフ

| 案 | 利点 | 採らない理由 |
| --- | --- | --- |
| OS のスレッドを、一つずつ動かす（この ADR） | 参照カウントとサンクが今のままで済む。待つ操作に、OS の普通の呼び出しを使える | 同時に計算できない。切り替えが重い（試作で約 57 マイクロ秒） |
| `MultiThread` で同時に動かす | 複数のコアを使える | プログラムの全体を別の形で作る。`MultiThread` では、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の、深いサンクをスタックに積まずに評価する仕組みが働かない（`crates/mimoid-native/src/lib.rs:1084-1087` の `!is_mt`）。`IORef` と `MVar` を Haskell の側で書けない。最初の目標は、同時の計算を使わない |
| 一つの OS のスレッドの上で、スタックを自分で切り替える | 切り替えが軽い。多くのスレッドを作れる | 待つ操作を全て `poll` などに書き換える必要がある。`waitpid` は `poll` で待てない。切り替えの命令を、対象ごとに書く |
| `forkIO` の動作を、その場で最後まで実行する | 仕組みが要らない | 子が標準出力を一杯にすると、標準エラー出力の終わりが来ないので、終わらない |
| `readProcessBytes` に当たる専用の関数だけを足す | 小さい | peg-hs のソースを変える必要がある。157 パッケージの 22 個には効かない |

決まった時間でスレッドを替えないので、計算だけのスレッドがほかを待たせる害を引き受ける。
替えるには、作るコードの中に検査を足す必要があり、スレッドを使わないプログラムも遅くなる。

「評価中のサンクに出会ったとき」の変更は、失敗を報告する枝だけに入るので、評価の速い経路には命令が増えない。

## 参考文献

- [仕様](../specifications.md)
- [ADR 0095](0095-multithreaded-concurrent-runtime.md)
- [ADR 0140](0140-standalone-native-host-dispatch-bs-io-and-lib-api.md)
- [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0182](0182-run-haskell-on-large-stacks.md)
- [ADR 0184](0184-call-c-functions-from-haskell.md)
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)
- [ADR 0196](0196-write-haskell-handles-to-their-own-files.md)
- [ADR 0205](0205-add-haskell-arrays.md)
- [ADR 0206](0206-add-haskell-data-vector.md)
- [ADR 0220](0220-evaluate-haskell-top-level-values-once.md)
- [Control.Concurrent](https://hackage.haskell.org/package/base/docs/Control-Concurrent.html)（未取得。動作は手元の GHC で確かめた）
- [System.Process](https://hackage.haskell.org/package/process/docs/System-Process.html)（未取得。同じ）
- GHC `9c726e1797` の `rts/posix/Signals.c:721-727`（`SIGPIPE` の扱い）
- GHC `ghc-9.10.3-release` の `libraries/ghc-internal/src/GHC/Internal/IORef.hs:175-181`（`atomicModifyIORef'`）と `Data/IORef.hs:68-72`（`modifyIORef'`）
- [process 1.6.26.1](https://hackage.haskell.org/package/process-1.6.26.1)
- [array 0.5.8.0](https://hackage.haskell.org/package/array-0.5.8.0)
- [vector 0.13.2.0](https://hackage.haskell.org/package/vector-0.13.2.0)
- [glibc 2.29 の告知](https://sourceware.org/legacy-ml/libc-announce/2019/msg00000.html)（`posix_spawn_file_actions_addchdir_np` の追加）
- macOS の SDK の `spawn.h:184-185`（同じ関数の版の範囲）
