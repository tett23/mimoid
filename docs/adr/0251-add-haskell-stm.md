# ADR 0251: Haskell の `STM` を、読んだ値を確かめる記録で実装する

Status: accepted-pending {"depends":["docs/adr/0216-run-haskell-threads-and-processes.md"]}

## 文脈

`STM` は、複数の変数の読み書きを、ほかのスレッドから一度に見えるようにする仕組みである。
待つ条件を `retry` で書け、`orElse` で組み合わせられる。
一般の Haskell では、スレッドの間の受け渡しに `MVar` と並んで使う。

golem の `golem-lsp` は `STM` を使う。
golem が固定する 157 パッケージでは、10 個が `STM` か `atomically` の名前を使う。
[ADR 0216](0216-run-haskell-threads-and-processes.md) は、`STM` を範囲の外とした。

0216 のスレッドは、一つずつ動く。
このため、複数のコアのための仕組みは要らない。
ただし、取引の途中で順番が渡ることはある。
評価中のサンクを待つときと、[ADR 0250](0250-stop-haskell-computation-at-safepoints.md) の安全点を通るときである。
途中で渡っても、途中の書き込みがほかのスレッドに見えてはならない。

この ADR は、取引の読み書きを記録に取り、終わりに確かめてから書く方式を採る。

## 用語

- 取引: 一つの `atomically` の実行。
- 記録: 取引が読んだ変数と値、書く変数と値。
- 時計: 取引が書き込みを終えるたびに一つ増える、全体で一つの数。

## 調査した事項

### 使われかた

数えかたは 0250 と同じである。

| 名前 | 157 パッケージのうち |
| --- | --- |
| `STM`、`atomically` | 10 個。StateVar、async、http-client、invariant、lsp、network、random、streaming-commons、typed-process、unliftio |
| `TVar`、`newTVarIO` | 6 個 |
| `retry`、`orElse` | 5 個。別の意味の `retry` を含みうる |
| `TMVar`、`TChan`、`TQueue`、`TBQueue`、`TSem` | 4 個。lsp、streaming-commons、typed-process、unliftio |
| `registerDelay` | 2 個。network、unliftio |
| `mkWeakTVar` | 1 個。unliftio |

golem の製品のコードでは、`golem-lsp` だけが、`TVar`、`atomically`、`orElse`、`newTVarIO`、`readTVarIO`、`modifyTVar'` を使う。
peg-hs は使わない。

### GHC の動作

GHC 9.10.3 と、付属の stm 2.5.3.1 で、動かして確かめた。

| 操作 | 結果 |
| --- | --- |
| ``(writeTVar a 1 >> retry) `orElse` readTVar a`` | 左の書き込みは消える。`0` |
| `atomically` の中の `throwSTM` | 書き込みは消え、例外が外に出る |
| `catchSTM` の本体が、書いてから投げる | 本体の書き込みだけが消える。後始末の書き込みは残る |
| `orElse` の左が投げる | 右を試さず、例外が外に出る |
| `catchSTM` の本体が `retry` する | 後始末を動かさず、外の `orElse` の右に移る |
| `orElse` の両方が `retry` し、左だけが読んだ変数が変わる | 起きて、左の結果を返す |
| 変数を読まない `retry` | `BlockedIndefinitelyOnSTM`。文面は `thread blocked indefinitely in an STM transaction` |
| `retry` で待つ間の `timeout`、`mask_` の中の `killThread` | 割り込める |
| 10 個のスレッドが、1,000 回ずつ `modifyTVar'` で足す | `10000` |
| `unsafePerformIO` で `atomically` を入れ子にする | `Control.Concurrent.STM.atomically was nested` の例外 |
| `atomically (forever (readTVar a))` を `timeout 100000` で囲む | 止まらない。6 秒で打ち切った |

一つ目、二つ目、三つ目と、`retry` の例外、足し算は、`-threaded` の有無の両方で確かめた。
ほかは `-threaded` だけで確かめた。

### 試作

記録の方式を、Haskell の `IORef` と `IntMap` だけで書き、一つのスレッドで動かした。
GHC 9.10.3 では、`orElse` の書き込みの取り消しと、二つの変数を更新する取引の 100,000 回の結果が正しかった。
main `87f8e0e` の mimoid では、存在型の宣言を読めず、コンパイルできなかった。費用は分からない。
スレッドと組み合わせては、動かしていない。
待つ処理と起こす処理も、試作に入れていない。

## 実装すること

### 前提

段 1 は、0216 の段 1 の `rt_thread_park` と `rt_thread_unpark` だけを使う。
0250 が無くても作れる。
「型」の節の存在型は、[ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の後に使える。
割り込みと、計算の途中の交代は、0250 の後に試験する。

### 型

`STM` は Haskell の側に書く。

```haskell
newtype STM a = Prim'STM (Tx -> IO a)

data TVar a = Prim'TVar !Int (IORef a) (IORef [Waiter])   -- 番号、値、待つスレッド

data Tx = Tx
  { txReads  :: IORef (IntMap ReadEntry)    -- 変数の番号ごとに、変数と読んだ値
  , txWrites :: IORef (IntMap WriteEntry)   -- 変数の番号ごとに、変数と書く値
  , txClock  :: IORef Int                   -- 読んだ値が全て正しいと確かめた時計
  }

data ReadEntry  = forall a. ReadEntry (TVar a) a
data WriteEntry = forall a. WriteEntry (TVar a) a

data Waiter = Waiter ThreadId (IORef Bool)  -- 起こされたら True
```

変数の番号は、作るたびに一つ増える `Int` とする。
`TVar` の `Eq` は、番号で比べる。
番号が同じなら型も同じなので、記録から取り出すときの型の変換は安全である。

### 値が同じかの判定

読んだ値が変わっていないかは、値の中身でなく、同じ物かで決める。
即値なら、語が同じかで決める。
この組み込み `prim'sameObject` を一つ足す。
値を評価しない。

記録は、読んだ値の参照を持つ。
このため、その値の場所が解放されて、別の値に使われることは無い。
同じ場所なら、必ず同じ値である。
同じ値を別の場所に作り直した書き込みは、変わったとみなす。
余分にやり直すだけで、結果は正しい。

### 読む、書く

`readTVar` は、次の順に決める。

1. 書く記録にあれば、その値を返す。
2. 読んだ記録にあれば、その値を返す。
3. 時計が `txClock` と違えば、読んだ記録の全てを今の値と比べる。違うものがあれば、取引をやり直す。全て同じなら、`txClock` を今の時計にする。
4. 今の値を読み、記録に足して返す。

3 により、取引の途中の計算は、いつも、ある一つの時点の値だけを見る。
違う時点の値が混ざらないので、混ざった値による無限ループや、起こるはずのない例外は無い。
この方式は、NOrec として知られるものと同じ考えである。

`writeTVar` は、書く記録だけを変える。
値は評価しない。

3 と 4 の間、書き込みの間、待つ登録の間は、順番を渡さない。
0250 の「譲らない区間」で囲む。
0250 が無い間は、区間の中で待つ操作を呼ばず、評価しないことだけで足りる。

区間の中で評価が要らないように、記録、変数の並び、番号と時計は、書く前に評価し終えておく。
変数の値は評価しない。
`Prim'Restart` は、区間を出てから投げる。
変数の番号を作る所も、同じ区間で囲む。

### 終わり

`atomically` は、本体が値を返したら、「譲らない区間」の中で次を行う。

1. 書く記録が空なら、終わる。読んだ値は、どれも `txClock` の時点で正しい。
2. 読んだ記録を確かめる。変わっていれば、初めからやり直す。
3. 書く記録の値を、変数に書く。
4. 時計を一つ増やす。
5. 書いた変数を待つスレッドを、全て起こす。

本体が例外を投げたら、記録を捨てて、同じ例外を投げる。
例外も、一つの時点の値だけから出たものなので、確かめ直さない。
非同期の例外でも同じである。
書き込みを終えた後に非同期の例外が届くと、書き込みは残り、`atomically` は例外で終わる。

### `retry`、`orElse`、`catchSTM`

`retry` とやり直しは、公開しない例外 `Prim'Retry` と `Prim'Restart` で表す。

| 関数 | 動作 |
| --- | --- |
| `orElse a b` | 書く記録を覚えて `a` を動かす。`Prim'Retry` なら、書く記録だけを戻して `b` を動かす。読んだ記録は残す |
| `catchSTM a h` | 書く記録を覚えて `a` を動かす。例外なら、書く記録を戻して `h` を動かす。`Prim'Retry` と `Prim'Restart` は、`SomeException` を受ける `h` にも渡さず、投げ直す。0250 の `EXC_ASYNC` が立つ例外も、`h` に渡さず、投げ直す |
| `throwSTM e` | `throwIO` と同じ |

GHC も、非同期の例外では、`catchSTM` の後始末を動かさず、取引の全体を捨てる（ghc `9c726e1797` の `rts/RaiseAsync.c` の `CATCH_STM_FRAME` の枝。ソースを読んだだけで、動かしていない）。
`EXC_ASYNC` は、`catch` が消す前に読む。
`orElse` と `catchSTM` が捕まえた例外を投げ直すときは、`EXC_ASYNC` を、捕まえる前の値に戻してから投げる。
戻さないと、内側の `orElse` を通った非同期の例外が、外側の `catchSTM` の後始末に渡る。
安全点を置かないプログラムには、非同期の例外が無いので、この検査を入れない。

`orElse` で読んだ記録を残すのは、捨てた枝が読んだ変数の変化でも、起きる必要があるからである。

`atomically` まで `Prim'Retry` が来たら、次のとおりに待つ。

1. 「譲らない区間」の中で、読んだ記録を確かめる。変わっていれば、待たずにやり直す。
2. 読んだ全ての変数の並びに、自分を足す。
3. `rt_thread_park` で待つ。
4. 起きたら、全ての並びから自分を外して、初めからやり直す。

1 と 2 の間に順番は渡らないので、変化を見落とさない。
2 と 3 の間に順番が渡り、その間に起こされても、0216 の `rt_thread_park` はすぐに戻る。

起こす側は、`Waiter` の印が `False` のときだけ `True` にして、`rt_thread_unpark` を呼ぶ。
待つ側は、待つたびに新しい印を作り、3 から戻るたびに印を見て、`False` なら待ち直す。
一つのスレッドが複数の変数を待つと、別の書き込みから何度も起こされうる。
この印が無いと、余った通知が残り、次の `takeMVar` などの待ちを早く戻す。
割り込みと通知が重なると、一つは残りうるので、0216 の待ちも、0250 の「割り込める待ち」の節のとおり、戻るたびに自分の状態を見る。
3 は、0250 の割り込める待ちである。
割り込まれたときと、全てのスレッドが待つと分かったときも、並びから外してから、例外を投げる。

### 全てのスレッドが待つとき

0216 の判定で、`retry` で待つスレッドを、`MVar` を待つスレッドと同じに数える。
投げる例外は、`BlockedIndefinitelyOnSTM` とする。
子スレッドがこの例外を捕まえなければ、`BlockedIndefinitelyOnMVar` と同じく、何も書かずに終わる。
GHC も同じである（`libraries/ghc-internal/src/GHC/Internal/Conc/Sync.hs` の `real_handler`）。

スレッドを作れない所では、`retry` で待つことが、すぐにこの例外になる。

### 入れ子の `atomically`

スレッドごとに、取引の途中かを覚える。
この印は、`atomically` の中から見える Haskell の側の `IORef` の表に、スレッドの番号で置く。
途中で `atomically` を呼んだら、GHC と同じ文面の `ErrorCall` を投げる。
印は、取引が値、例外、非同期の例外のどれで終わっても消す。
`retry` で待つ間は、消しておく。
印を付けてから、消す処理を用意するまでの間は、「譲らない区間」で囲む。

`unsafePerformIO` の中の `atomically` は、0250 の決まりにより、サンクを止めてやり直すと、もう一度動く。

### `registerDelay`

`forkIO` のスレッドが `threadDelay` してから、`TVar` に `True` を書く。

### 足す名前

| モジュール | 名前 |
| --- | --- |
| `GHC.Conc`、`GHC.Conc.Sync` | `STM`、`TVar`、`atomically`、`retry`、`orElse`、`throwSTM`、`catchSTM`、`newTVar`、`newTVarIO`、`readTVar`、`readTVarIO`、`writeTVar`、`registerDelay`、`unsafeIOToSTM` |
| `Control.Monad.STM` | `STM`、`atomically`、`retry`、`orElse`、`check`、`throwSTM`、`catchSTM` |
| `Control.Concurrent.STM.TVar` | 上の変数の関数、`modifyTVar`、`modifyTVar'`、`stateTVar`、`swapTVar`、`mkWeakTVar` |
| `Control.Concurrent.STM.TMVar`、`TChan`、`TQueue`、`TBQueue`、`TSem`、`TArray` | stm 2.5.3.1 と同じ全て |
| `Control.Concurrent.STM` | 上の再公開 |
| `Control.Exception` | `BlockedIndefinitelyOnSTM` |

`STM` は、`Functor`、`Applicative`、`Monad`、`Alternative`、`MonadPlus`、`MonadFix`、`Semigroup`、`Monoid` のインスタンスを持つ。
`TMVar` より下の行は、stm 2.5.3.1 のソースを写し、使えない拡張だけを書き換える。
`TArray` は、[ADR 0205](0205-add-haskell-arrays.md) の `MArray` の後に足す。

`mkWeakTVar` と `mkWeakTMVar` は、弱い参照が無いので足さない。
使うと、名前が無いという誤りになる。
unliftio は、`UnliftIO.STM` がこの名前を再公開するので、そのままでは通らない。

### 動く所

全ての作りかたで動く。
スレッドを作れない所でも、一つのスレッドの取引は動く。

### 文書

[仕様](../specifications.md)に、足した名前と、GHC と違う所を書く。

採択するときに、次の部分を、この ADR が補足したと記録する。

- 0216 の「子スレッドの入口」の表の、何も書かずに終わる例外に、`BlockedIndefinitelyOnSTM` を足すこと。
- 0216 の「全てのスレッドが待つとき」の判定に、`retry` で待つスレッドを足すこと。
- 0216 の「実装しないこと」のうち、`STM` を実装すること。

## GHC と違う所

| 所 | GHC | mimoid |
| --- | --- | --- |
| 割り当てをしない、終わらない取引 | `timeout` で止まらない | 0250 の安全点で止まる |
| 複数のコア | 同時に進む | 一つずつ進む |
| 待つスレッドを起こす順 | 決まっていない（推測） | 待ち始めた順 |
| `STM` の構築子、`TVar#` | 公開する | 公開しない |

## 実装しないこと

- `STM` の構築子と、`atomically#` などの組み込み。
- `mkWeakTVar`、`mkWeakTMVar`。
- 取引が互いに負け続けることを防ぐ仕組み。長い取引は、短い取引に負け続けうる。GHC も同じである（推測）。
- stm-containers などの、GHC の組み込みに頼るパッケージ。

## 不変条件

- I1: 取引の書き込みは、全てが一度に見えるか、一つも見えない。
- I2: 取引の途中の計算は、ある一つの時点の値だけを見る。
- I3: 終わった取引は、順に一つずつ動かしたときと同じ結果になる。
- I4: `retry` で待つスレッドは、読んだ変数のどれかが変わると、必ず起きる。
- I5: 捨てた枝の書き込みは、残らない。
- I6: 例外で終わった取引は、変数を変えず、待つ並びにも残らない。
- I7: `Prim'Retry` と `Prim'Restart` は、利用者のコードに見えない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 「GHC の動作」の表の、最後の行を除く全て | 同じ結果 | I1 から I7 |
| 二つの変数の和を `0` に保つ取引を、4 個のスレッドで 10,000 回ずつ動かし、別のスレッドが和を読む | いつも `0` | I1、I3 |
| 読む二つの変数が違えば無限ループに入る取引を、二つを同時に変えるスレッドと競わせる | 終わる | I2 |
| 取引の途中でほかのスレッドの評価を待ち、その間に、読んだ変数が変わる | やり直して、新しい値から計算した結果 | I2、I3 |
| 1,000 個の値を、`TQueue`、`TBQueue 1`、`TMVar`、`TChan` で受け渡す | 順に、一度ずつ | I3、I4 |
| `retry` で待つスレッド 100 個を、一つの書き込みで起こす | 全てが起きる | I4 |
| 待つスレッドを `killThread` で止め、変数を見る | 並びが空 | I6 |
| `SomeException` を受ける `catchSTM` の本体を、`killThread` で止める | 後始末は動かず、スレッドが例外を受ける。変数は変わらない | I6 |
| 同じ本体の中の `orElse` の左を、`killThread` で止める | 外側の `catchSTM` の後始末は動かない | I6 |
| 二つの変数を `retry` で待つスレッドを、二つの書き込みで続けて起こし、その後に空の `takeMVar` で待たせる | `takeMVar` は、値が入るまで戻らない | I4 |
| 子スレッドの、起きない `retry` | 標準エラー出力に何も書かずに、子だけが終わる | I6 |
| 例外で終わった取引の後に、同じスレッドで `atomically` | 入れ子の例外にならない | I6 |
| `catchSTM` に `SomeException` の後始末を付け、本体で `retry` する | 後始末は動かない | I7 |
| 自分が書いた変数を、同じ取引で読む | 書いた値 | I3 |
| 読むだけの取引を 100,000 回 | 時計が増えない | I3 |
| `writeTVar v undefined` の後に、別の値を書く | 例外にならない | I5 |
| wasm で、変数を読んで書く取引と、起きない `retry` | 正しい値。`BlockedIndefinitelyOnSTM` | I4 |

## 受けいれ条件

- A1: 不変条件の表の入力が、aarch64-apple-darwin と x86_64-unknown-linux-gnu で期待のとおりになる。wasm の行は wasm32-wasip1 で確かめる。
- A2: 0250 の、安全点でいつも順番を渡す設定でも、同じ結果になる。
- A3: 「試作」の取引の命令数を、mimoid と GHC で計り、`docs/benchmarks/` に記録する。
- A4: `atomically` の読み、終わり、待ちの登録、通知、割り込み、起こす順を、`formal/HaskellStm.tla` に書く。スレッド 3 個、変数 2 個で TLC を動かし、I1 から I4 と I6 の違反が無い。読んだ変数が変わったのに眠り続ける状態が無いことも調べる。
- A5: stm 2.5.3.1 の `testsuite/` のうち、使う名前がそろうものの結果が、GHC と一致する。
- A6: `STM` を使わないプログラムの成果物が、変更の前と同じである。

## テスト設計

`languages/haskell/tests/adr0251.rs` に次の試験を置く。
どの試験にも、時間の制限を付ける。

- `adr0251_i1_i3_transactions_are_atomic`
- `adr0251_i2_transactions_see_one_moment`
- `adr0251_i3_queues_deliver_in_order`
- `adr0251_i4_waiters_are_woken`
- `adr0251_i5_discarded_branches_leave_no_writes`
- `adr0251_i6_failed_transactions_leave_nothing`
- `adr0251_i7_control_exceptions_are_hidden`
- `adr0251_i4_stm_works_on_wasm`

## トレードオフ

| 案 | 利点 | 採らない理由 |
| --- | --- | --- |
| 記録を取り、時計が進んだら読んだ値を確かめる（この ADR） | 途中で順番が渡ってよい。いつも一つの時点の値だけを見る | 時計が進むたびに、読んだ数だけ比べる。読む変数が多い取引と、短い書き込みが重なると、比べる回数が、読んだ数の二乗に近づく |
| 変数に直に書き、取り消しの記録を取る | 終わりが速い | 途中で順番が渡ると、書きかけの値が見える。`readTVarIO` にも検査が要る |
| 取引の間、順番を渡さない | 記録が要らず、最も速い | 取引の途中で、ほかのスレッドの評価を待つと、進めない。終わらない取引が、全てのスレッドを止める |
| 取引を一つずつ動かす錠を置く | 確かめる処理が要らない | `retry` の取り消しのために、書く記録は要る。長い取引が、ほかの全ての取引を待たせる |
| GHC と同じく、終わりと交代のときだけ確かめる | 読むたびの検査が無い | 混ざった値による無限ループを、交代の処理から止める仕組みが要る |
| `TVar` ごとに版の番号を持つ | 値が同じかを決める組み込みが要らない | 書くたびに一語増える。参照を持つ記録では、場所の比較で足りる |

## 参考文献

- [仕様](../specifications.md)
- [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md)
- [ADR 0205](0205-add-haskell-arrays.md)
- [ADR 0216](0216-run-haskell-threads-and-processes.md)
- [ADR 0250](0250-stop-haskell-computation-at-safepoints.md)
- [stm 2.5.3.1](https://hackage.haskell.org/package/stm-2.5.3.1)
- T. Harris, S. Marlow, S. Peyton Jones, M. Herlihy, "Composable Memory Transactions", PPoPP 2005（未取得。動作は手元の GHC で確かめた）
- L. Dalessandro, M. F. Spear, M. L. Scott, "NOrec: Streamlining STM by Abolishing Ownership Records", PPoPP 2010（未取得。方式の名前だけを参照した）
