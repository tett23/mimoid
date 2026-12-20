# ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減

Status: accepted-pending

## 文脈

`tett23/emet` の `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合）では、`tett23/mimoid` `af958d02e85949973180b9a657d05c744cbb6edf` と `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` の組み合わせで、`parseGrammar`、`check`、`Peg.Lsp.Interpret.interpreted`、`Peg.Lsp.Json.renderJson`、`Peg.Runtime.Json.renderJson`、`Peg.Lsp.Rpc.maxContentLength`、および生成パーサ（`CalcSample.hs`）がネイティブ既定 `8 MiB` スタックおよび `wasmtime` 既定スタックで通過している。
一方、`tett23/emet` の `docs/specifications.md:437` に記録されたとおり、長い出力テキストを生成するコード生成経路だけは大きな呼び出しスタックを必要としている。
具体的には、`Peg.Codegen.generateFromSource` が `wasmtime` で `--wasm max-wasm-stack=16777216`（`16 MiB`、ネイティブは既定 `8 MiB` で通過）を必要とし、`Peg.Codegen.Rust.generateRustFromSource`（`58,349` バイト出力）が `aarch64-apple-darwin` で `12 MiB` 以上（`ulimit -s 12288`、既定 `8 MiB` は `SIGSEGV`）および `wasmtime` で `--wasm max-wasm-stack=33554432`（`32 MiB`）以上を必要とする。

この問題の背景を `tett23/mimoid` `af958d02e85949973180b9a657d05c744cbb6edf`、`tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`、および合成再現コードで調査した結果、単一の原因ではなく三つの独立した原因が重なっていることを確かめた。
第一は、Wasm バックエンドの `build_rt_force` がネイティブ側と異なり再帰実装のままであることである。
第二は、`Prelude.seq` のような厳格評価の第二引数が冗長な `LetThunk` で包まれ、`demand_of_var` が `Var(target)` を `Demand::Lazy` とみなすため末尾呼び出しがサンク連鎖に化けることである。
第三は、`Data.Text.Internal.concatTexts`、`Data.Text.unlines`、`Data.Text.intercalate`、および `Prelude.lengthFrom` が右再帰または遅延累積を使っており、ネイティブ版 `__mimoid_force` が持つ反復ループ（`pending_head` ループ）で平坦化できない呼び出しスタックを積むことである。

そこで本 ADR（ベースコミット `af958d02e85949973180b9a657d05c744cbb6edf`）は、Wasm `build_rt_force` の反復化、冗長な `LetThunk` 経由 `seq` 連鎖の除去、および `Data.Text` と `Prelude` のホット経路の正格反復化を定める。
これにより、`Peg.Codegen.generateFromSource` および `Peg.Codegen.Rust.generateRustFromSource` が、ネイティブ既定 `8 MiB` スタックと `wasmtime` 既定スタックで動作する状態を目指す。

## 調査した事項

`tett23/mimoid` `af958d02e85949973180b9a657d05c744cbb6edf`、`tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`、および `tett23/emet` `7ffa95577ee226a2de9a5c1ac556698e6c6f4a4b` のソースコード、mCore ダンプ、ならびに実行結果を調査した事実は次のとおりである。

### 1. ランタイム `__mimoid_force` と `__mimoid_drop` の実装差

シングルスレッドのネイティブバックエンドは、`__mimoid_force` に `pending_head` を用いた反復ループをすでに実装している。
`crates/mimoid-native/src/aarch64.rs:2366-2532` および `crates/mimoid-native/src/x86_64.rs:2455-2625` は、評価結果が別の `TAG_THUNK` である場合に `[cur + 24]` を連結リストの次ポインタとして再利用し、コールスタックを消費せずに連鎖をたどる。
また、例外またはメータリングエラー発生時の巻き戻し（`aarch64.rs:2506-2521`、`x86_64.rs:2601-2620`）では、親サンクのコードポインタを `__mimoid_thunk_id` へ差し替えて子サンクをスロット 0 に預ける。

これに対し、Wasm バックエンドの `build_rt_force`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1152-1752`）は反復ループを持たない。
`result_traced` が立ったサンクが別の `TAG_THUNK` を返したとき、`runtime_emit.rs:1508-1571`（特に `1564` 行目の `call force_fn`）は `build_rt_force` を再帰呼び出しする。
なお、マルチスレッド（`is_mt == true`）時の `__mimoid_force`（`aarch64.rs:2256`、`x86_64.rs:2357`、`runtime_emit.rs:1564`）も同様に再帰呼び出しである。

一方、`__mimoid_drop` は `Cons` 連鎖の主因ではない。
Wasm の `build_rt_rc_adjust`（`runtime_emit.rs:182-188,292-308,372-386,394-413`）は最後のポインタ子要素を `local 8` へ退避する外側ループを持つ。
ネイティブ側（`aarch64.rs:1727-1738`、`x86_64.rs:1785-1797`）もライブラリモード（`!as_exe`）では最後の子要素 `tail_child` を `__mimoid_drop` への末尾ジャンプで処理し、実行形式モード（`aarch64.rs:1548`）では解放分岐自体を省略してバンプアロケーションを行う。

### 2. `Prelude.seq` と `LetThunk` が末尾呼び出しを阻害する構造

`languages/haskell/src/lower.rs:2143-2148` は、`prim'seq a b` を `let_strict(t, force(a), b)` へ直接降下する。
しかし、`languages/haskell/lib/Prelude.hs:987-988` の `seq a b = prim'seq a b` は通常の関数定義であるため、利用側が `seq acc' (strictLen acc' xs)` と書くと、第二引数が遅延引数として `LetThunk` に包まれる。

さらに、`crates/mimoid-ir/src/mcore/thunk.rs:471-476` の `demand_of_var` は `CoreExpr::Var(target)` に対して `Demand::Lazy` を返す。
このため、`strictify_thunks_with_demand`（`thunk.rs:750-795`）は `LetThunk { name: "_t_3761", value: Force(App("strictLen__inner", ...)), body: Var("_t_3761") }` の形の単一参照サンクを解消しない。
実際に合成プログラム `strictLen` の `--dump-mcore` 出力では、`seq` で正格化したはずの末尾再帰呼び出しが `LetThunk { name: "_t_3761", cycle_mode: Blackhole, value: Force(App { func: "__hs_probe__P3__strictLen__inner", args: [Var("acc_p_3760"), Var("_p_3759")], is_tail: false }), body: Var("_t_3761") }` に変換されていた。

この結果、`strictLen` は末尾ジャンプではなく `TAG_THUNK` を返す再帰連鎖になる。
ネイティブ（シングルスレッド）では `pending_head` ループがこの `thunk -> thunk` 連鎖を平坦化できるため `N = 20,000` でも通過するが、Wasm では `build_rt_force` の再帰により `N = 4,000` で `call stack exhausted`（終了コード `134`）に達する。

### 3. `concatTexts`、`unlines`、`intercalate`、および `listFoldr` の右再帰構造

`languages/haskell/lib/Data/Text/Internal.hs:63-70` の `concatTexts` は、合計バイト長の計算とコピーの双方でスタックを線形に消費する。
`concatTexts` の 65 行目は `total = foldr (\(Text _ _ len) acc -> len + acc) 0 ts` と書かれている。
`--dump-mcore` 出力では、`__hs_probe__Prelude__listFoldr__inner` が再帰呼び出しを `_t_35 = LetThunk(Force(listFoldr__inner(...)))` で包み、それを渡された `__hs_probe__Data__Text__Internal__lam3282` が `Prim { op: Add, args: [Force(_p_3281), Force(_lx_3278)] }` を評価していた。
再帰的な `Force` が `Add` のオペランド位置にあるため、評価関数は `TAG_THUNK` を直接返せず、ネイティブの `pending_head` ループでも平坦化できない。

同じ `concatTexts` の `copyAll`（`Data/Text/Internal.hs:69-70`）も `B.copyBytes d at (toByteString src) off len >> copyAll d (at + len) rest` となっている。
`--dump-mcore` 出力では、`at + len` が未強制のまま `_t_3268 = Add(Force(_a_3260), Force(_p_3266))` のサンクとして渡され、`copyAll` 本体が `_t_3269`（`bytescopy`）と `_t_3270`（再帰呼び出し）を捕捉した `_hs_io_then`（`languages/haskell/src/lower.rs:1480-1488`）クロージャを返していた。
これにより、各要素で `_t_3268` の遅延加算連鎖と `_hs_io_then` の継続連鎖が同時に積み上がる。

加えて、`Data.Text.unlines`（`languages/haskell/lib/Data/Text.hs:123`）は `concatTexts (P.concatMap (\t -> [t, newline]) ts)` と実装され、`Data.Text.intercalate`（`Data/Text.hs:117`）は `concatTexts (t : P.concatMap (\x -> [sep, x]) ts)` と実装されている。
`Prelude.concatMap`（`languages/haskell/lib/Prelude.hs:1103-1104`）は `listFoldr (\x acc -> f x ++ acc) [] xs` で実装されているため、入力リスト長 `N` に対して中間リストが `2N`（`intercalate` は `2N - 1`）へ倍増し、さらに `listFoldr` の段数が加わる。
また、`Prelude.lengthFrom`（`Prelude.hs:152-154`）も `n + 1` を強制せずに再帰し、`Foldable.foldl'`（`Prelude.hs:368`）の既定定義も `foldr` 経由である。

`tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` のコード生成側は、この経路を大量に通過する。
`packages/peg-codegen/src/Peg/Codegen/Rust.hs:157` の `renderRust` は、`58,349` バイトの Rust コードを単一の `T.unlines` 呼び出しで連結している。
`packages/peg-codegen/src/Peg/Codegen.hs:286` の `finalize` も `T.unlines` を使い、同ファイルの `269` 行目と `332` 行目は `T.concat` と `T.intercalate` を使う。

### 4. 合成再現プログラムでの実測結果

`/tmp/emet_thunk_stack_probe`（調査後に削除）で `tett23/emet` `7ffa95577ee226a2de9a5c1ac556698e6c6f4a4b` の `target/debug/emet`、`peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`、および `wasmtime 50.0.1`（既定 `max-wasm-stack`、既定バイト数は未確認）を用いて計測した結果は次のとおりである。

| 入力 | ネイティブ (`aarch64-apple-darwin`) | `wasm32-wasip1` (`wasmtime 50.0.1` 既定) |
| --- | --- | --- |
| `T.unlines (replicate 200 "line")` | `8 MiB`: `rc=0`, `1000` | `rc=0`, `1000` |
| `T.unlines (replicate 300 "line")` | `8 MiB`: `rc=0`, `1500` | `rc=134`, `call stack exhausted` |
| `T.unlines (replicate 400 "line")` | `8 MiB`: `rc=0`, `2000` | `rc=134`, `call stack exhausted` |
| `T.unlines (replicate 4000 "line")` | `2 MiB`: `rc=139` (`SIGSEGV`) | 未計測 |
| `T.unlines (replicate 10000 "line")` | `8 MiB`: `rc=139` (`SIGSEGV`) | 未計測 |
| `T.concat (replicate 500 "line")` | `8 MiB`: `rc=0`, `2000` | `rc=134`, `call stack exhausted` |
| `foldr (+) 0 (replicate 500 1)` | `8 MiB`: `rc=0`, `500` | `rc=0`, `500` |
| `foldr (+) 0 (replicate 2000 1)` | `8 MiB`: `rc=0`, `2000` | `rc=134`, `call stack exhausted` |
| `foldr (+) 0 (replicate 16000 1)` | `8 MiB`: `rc=0`, `16000` | 未計測 |
| `length (map (+1) (replicate 4000 1))` | `8 MiB`: `rc=0`, `4000` | `rc=134`, `call stack exhausted` |
| `strictLen 0 (map (+1) (replicate 4000 1))`（`Prelude.seq` 使用） | `8 MiB`: `rc=0`, `4000` | `rc=134`, `call stack exhausted` |
| `strictLen 0 (map (+1) (replicate 20000 1))`（`Prelude.seq` 使用） | `8 MiB`: `rc=0`, `20000` | `rc=134`, `call stack exhausted` |
| `strictSum 0 (replicate 4000 "line")`（`Prelude.seq` 使用） | `8 MiB`: `rc=0`, `16000` | `rc=134`, `call stack exhausted` |
| `strictConcatTexts (replicate 2000 "line")`（`Prelude.seq` + `>>` 使用） | `8 MiB`: `rc=0`, `8000` | `rc=134`, `call stack exhausted` |
| `strictUnlines (replicate 2000 "line")`（`Prelude.seq` + `>>` 使用） | `8 MiB`: `rc=0`, `10000` | `rc=134`, `call stack exhausted` |
| `tail-sumLen (replicate 4000 "line")`（`seq` なしの `go (acc + len)`） | `8 MiB`: `rc=0`, `16000` | `rc=134`, `call stack exhausted` |

この計測から、`strictLen` がネイティブ `8 MiB` で `20,000` まで通る一方 Wasm では `4,000` で落ちる原因が `build_rt_force` の再帰と `LetThunk` 経由の `seq` であること、および `T.unlines` がネイティブ `8 MiB` でも `10,000`（`foldr (+)` は `16,000` で通過）で `SIGSEGV` するほどスタックを消費することが裏付けられた。
なお、実際の `generateRustFromSource` がネイティブ `8 MiB` で `SIGSEGV` した際の正確な最大スタックフレーム内訳は、本環境で `lldb --batch` が停止するため未取得である（推測: `Peg.Codegen.Rust.renderRust` の `T.unlines` と `++` 連結および `concatTexts` の `total` と `copyAll` が主因である）。

## 実装すること

### 1. Wasm `build_rt_force` の反復 `pending_head` ループ化

`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1152-1752` のシングルスレッド版 `build_rt_force` を、`aarch64.rs:2366-2532` および `x86_64.rs:2455-2625` と同じ `pending_head` 反復ループへ書き換える。
サンクが評価結果として別の `TAG_THUNK` を返したときは、捕捉要素を解放したうえで `[cur + 24]` に前段の `pending_head` を保存し、`cur` を返却サンクへ差し替えて外側ループへ戻る。
`TAG_THUNK` 以外の値に到達した時点で、`pending_head` を順にほどきながらキャッシュ値と `THUNK_STATE_EVALUATED` を書き込む。

例外またはメータリングエラー発生時のロールバックでは、ネイティブ版の `__mimoid_thunk_id` に相当する恒等サンク関数を Wasm テーブルに登録し、親サンクを `UNFORCED`（`meta = 0x8000_0001`、スロット 0 に子サンク）へ戻しながら `pending_head` を巻き戻す。
マルチスレッド版（`is_mt == true`）の `build_rt_force` は、`memory.atomic` 同期契約を壊さないため本 ADR では既存動作を維持する。

### 2. `Force(LetThunk { name, value, body: Var(name) })` 簡約と飽和 `Prelude.seq` の直接降下

`crates/mimoid-ir/src/mcore/simplify.rs` において、自己再帰を含まない `Force(LetThunk { name, value, body: Var(name) })` を `Force(value)` へ簡約する。
これにより、既に `Force` がかかる位置での二重サンク生成を取り除ける。

あわせて、`languages/haskell/src/lower.rs` において解決済みシンボルが `Prelude.seq` である飽和呼び出し（`prim'seq` のラッパー）を `let_strict(t, force(a), b)` として直接降下する。
これにより、同名のユーザー定義 `seq` に影響せず、`b` が不要な `LetThunk` で包まれて末尾呼び出しが壊れる問題を解消する。
`Prelude.seq` が部分適用または高階関数として使われる場合は既存の関数定義（`Prelude.hs:987-988`）をそのまま用いる。

### 3. `Data.Text` と `Prelude` の正格反復化

`languages/haskell/lib/Data/Text/Internal.hs:63-70` の `concatTexts` を、次のとおり正格な末尾再帰実装へ変更する。

- `total` の計算を `foldr` から `prim'seq` を用いた末尾再帰アキュムレータ `sumLen acc [] = acc; sumLen acc (Text _ _ len : rest) = let acc' = acc + len in prim'seq acc' (sumLen acc' rest)` へ置き換える。
- `copyAll` は `Data.ByteString.Internal.fromBytes` の `pokeAll`（`languages/haskell/lib/Data/ByteString/Internal.hs:48-54`）と同様に、`at'` を `prim'seq` で強制したうえで `prim'runIO (B.copyBytes ...)` の完了を `prim'seq` で順序付けてから末尾再帰で `copyAll d at' rest` を呼ぶ形へ変更し、`_hs_io_then` クロージャと遅延 `at + len` サンクの連鎖を除去する。

さらに、`languages/haskell/lib/Data/Text.hs:117,123` の `unlines` および `intercalate` を、`P.concatMap`（`listFoldr`）経由で中間リストを `2N` に倍増させないヘルパー（`Data.Text.Internal.concatTextsWith` または `unlinesTexts`）で実装する。
あわせて、`languages/haskell/lib/Prelude.hs:152-154` の `lengthFrom` を `let n' = n + 1 in prim'seq n' (lengthFrom n' xs)` へ変更し、`listFoldr` を不要に呼ぶことなく `O(1)` スタックでリスト長を求められるようにする。

## 実装しないこと

- マルチスレッドモード（`is_mt == true`）における `__mimoid_force`（`aarch64.rs:2256`、`x86_64.rs:2357`、`runtime_emit.rs:1564`）の反復化は、待機スレッドの blackhole 所有権と起床通知の再設計を伴うため本 ADR の範囲外とする。
- `demand_of_var`（`crates/mimoid-ir/src/mcore/thunk.rs:471-476`）が `CoreExpr::Var(target)` に対して `Demand::Lazy` を返す規則そのものは、遅延値をそのまま返す関数の意味論を壊すため変更しない。
- `Prelude.listFoldr` や `Prelude.++` の遅延セマンティクス（無限リスト対応）そのものの変更は行わない。
- `tett23/peg-hs` ソースコード側の変更は行わない。
- `__mimoid_drop` は既に Wasm とネイティブ双方で最後の子要素に対して反復化または末尾ジャンプ化されているため、本 ADR では変更しない。

## アルゴリズム変更の要点

Wasm `build_rt_force` の反復化で追加するローカルと遷移は次のとおりである。

```text
追加ローカル: pending_head (i64, local 7, 初期値 0), cur (local 0/1: i64 値と i32 ptr), res (local 5: i64)
loop $force_loop:
  state = [cur + 8]
  if state == EVALUATED:
    res = [cur + 24]; meta = [cur + 12]; goto $after_eval
  if state == BLACKHOLE:
    set_err(ERR_CYCLIC_THUNK); unwind_pending_error(); return 0 (or unreachable)
  meta = [cur + 12]; code_idx = [cur + 16]; [cur + 8] = BLACKHOLE
  res = call_indirect(ty_thunk, cur, code_idx)
  if exc_active || metering_err:
    [cur + 8] = UNFORCED; unwind_pending_error(); return 0
  drop_captures(cur, meta & 0x7FFF_FFFF)
  meta = meta & 0x8000_0000; [cur + 12] = meta
  if meta != 0 && is_thunk(res):
    [cur + 24] = pending_head; pending_head = cur; cur = res; br $force_loop
  $unwind_cache:
    [cur + 24] = res; [cur + 12] = meta; [cur + 16] = 0; [cur + 8] = EVALUATED
  $after_eval:
    if meta != 0: dup(res)
    if pending_head == 0: return res
    drop(cur)
    cur = pending_head; pending_head = [cur + 24]; meta = [cur + 12]
    goto $unwind_cache
```

## 不変条件

- I1: シングルスレッドの `wasm32-wasip1`（および `wasm32-unknown-unknown`）において、`thunk -> thunk -> ... -> val` の長さ `N` のサンク連鎖を `build_rt_force` で強制するとき、Wasm 呼び出しスタック深さは `N` に比例せず `O(1)` であり、結果は各中間サンクと末尾サンクのすべてに正しくキャッシュされる。
- I2: Wasm `build_rt_force` の評価途中で例外またはメータリングエラーが発生したとき、`pending_head` 上のすべての親サンクは `UNFORCED` 状態に戻り、子サンクへの所有権を失わずに再強制できる。
- I3: `simplify_core` による `Force(LetThunk { name, value, body: Var(name) })` 簡約および飽和 `Prelude.seq` の直接降下は、非自己再帰かつ例外またはボトムを含む式でも評価順序と結果を保存する。
- I4: `Data.Text.Internal.concatTexts`、`Data.Text.unlines`、`Data.Text.intercalate`、および `Prelude.lengthFrom` は、空リスト、単一要素、および長大リスト（`N = 20,000`）に対して従来とバイト単位で同一の結果を返し、シングルスレッドのネイティブ既定 `8 MiB` スタックと `wasmtime` 既定スタックの双方でスタックオーバーフローを起こさない。
- I5: `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8` の `Peg.Codegen.generateFromSource` および `Peg.Codegen.Rust.generateRustFromSource` の出力は、本変更前後でバイト一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空のリスト `[]` を `T.concat`、`T.unlines`、`T.intercalate sep`、`Prelude.length` に渡す | 空 `Text` または `0` を返し、例外を起こさない | I4 |
| 1 要素 `[t]` を `T.concat`、`T.unlines`、`T.intercalate sep` に渡す | `t`、`t <> "\n"`、`t` をそれぞれ返す | I4 |
| 長さ `20,000` の `thunk -> thunk` 連鎖（`Prelude.seq` 経由 `strictLen` を含む）を Wasm で強制する | `wasmtime` 既定スタックで `20000` を返す | I1, I3 |
| 連鎖途中で `error` を投げる `thunk -> thunk` 連鎖を `catch` で捕捉し、再強制する | 捕捉後も親サンクが壊れず同じ例外を再送出する | I2 |
| `T.unlines (replicate 20000 "line")` および `T.concat (replicate 20000 "line")` | ネイティブ `8 MiB` と `wasmtime` 既定スタックでそれぞれ `100000`、`80000` を返す | I4 |
| `tett23/peg-hs` の `generateFromSource` および `generateRustFromSource` | ネイティブと Wasm で変更前と同一バイト列を返す | I5 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`（新規 `adr0157` テストを含む）が通過する。
- A2: `wasm32-wasip1` 上で、`N = 20,000` の `thunk -> thunk` 連鎖、`strictLen`、`T.unlines`、`T.concat`、`T.intercalate`、および `Prelude.length` が `wasmtime` 既定スタックで終了コード `0` かつ期待値で完了する。
- A3: `aarch64-apple-darwin`（`ulimit -s 8176`）上で、`T.unlines (replicate 20000 "line")` が `SIGSEGV` せず終了コード `0` かつ `100000` を返す。
- A4: 例外を伴う `thunk -> thunk` 連鎖を `catch` した後に再度強制しても、エラー状態の巻き戻しが正しく機能し、メモリ破壊やブラックホール誤検知が起きない。
- A5: `tett23/emet` 側の追従 ADR（`tett23/emet ADR 0128`）で、`Peg.Codegen.generateFromSource` および `Peg.Codegen.Rust.generateRustFromSource` の既定スタック通過と出力バイト一致を確認できる。

## テスト設計

- `crates/mimoid-wasm/tests/adr0157.rs`（または既存 Wasm テスト群）に次を追加する。
  - `adr0157_i1_a2_wasm_iterative_force_deep_thunk_chain`: 長さ `20,000` の `TAG_THUNK` 連鎖を構築して Wasm で強制し、`wasmtime` 既定スタックでスタックオーバーフローせず期待値を返すことと、キャッシュ再利用が効くことを検証する。
  - `adr0157_i2_a4_wasm_force_unwind_on_exception`: 深い `thunk -> thunk` 連鎖の末尾で例外を発生させ、`catch` で捕捉した後に先頭サンクを再強制して同じ例外が返ることを検証する。
- `crates/mimoid-ir/tests/adr0157.rs`（または `mcore` テスト）に次を追加する。
  - `adr0157_i3_simplify_force_letthunk_var_identity`: `Force(LetThunk { name, value, body: Var(name) })` が `Force(value)` へ簡約されること、および自己再帰サンクは簡約しないことを検証する。
- `languages/haskell/tests/adr0157.rs` に次を追加する。
  - `adr0157_i3_i4_a2_a3_strict_text_and_seq_loops`: `N = 0`、`1`、`20,000` に対する `T.concat`、`T.unlines`、`T.intercalate`、`Prelude.length`、および `Prelude.seq` 経由 `strictLen` をネイティブ（`8 MiB`）と `wasm32-wasip1`（`wasmtime` 既定スタック）で実行し、結果一致と終了コード `0` を検証する。
  - `adr0157_i4_seq_preserves_eval_order_and_bottom`: `seq` の第一引数が例外を投げる場合と、第二引数が未評価である場合の振る舞いが変わらないことを検証する。

## トレードオフ

単に `wasmtime` の `--wasm max-wasm-stack` や OS の `ulimit -s` を引き上げる案は、入力規模に比例して上限を再調整する必要があり、根本原因（再帰 `build_rt_force`、`LetThunk` 経由 `seq`、および `concatTexts` の右再帰）を残すため採らない。
また、汎用的なヒープ継続変換（CPS 化）やトランポリンを全関数へ導入する案は、呼び出し規約の変更範囲が広く、[ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) の直接呼び出し性能を損なう。

本 ADR の 3 点修正は、`aarch64.rs` と `x86_64.rs` で既に運用中の `pending_head` 方式を Wasm に移植し、`simplify_core` と `lower.rs` の局所改善および `Data.Text` と `Prelude` の正格化を組み合わせる最小設計である。
一方、ユーザーコード自身が `foldr (+) 0` のような非末尾の右再帰を書いた場合は依然として呼び出しスタックを消費するため、そのケースが必要になれば別途スタック計測と最適化を検討する。

## 参考文献

- `tett23/mimoid` `af958d02e85949973180b9a657d05c744cbb6edf`:
  - `crates/mimoid-wasm/src/wasm/runtime_emit.rs:182-188,292-308,372-386,394-413,1152-1752`
  - `crates/mimoid-native/src/aarch64.rs:1548,1727-1738,2256,2366-2532`
  - `crates/mimoid-native/src/x86_64.rs:1785-1797,2357,2455-2625`
  - `crates/mimoid-ir/src/mcore/thunk.rs:471-476,750-795`
  - `languages/haskell/src/lower.rs:1480-1488,2143-2148`
  - `languages/haskell/lib/Data/Text/Internal.hs:63-70`
  - `languages/haskell/lib/Data/ByteString/Internal.hs:48-54`
  - `languages/haskell/lib/Data/Text.hs:117,123`
  - `languages/haskell/lib/Prelude.hs:115-117,152-154,368,987-988,1103-1104`
- `tett23/mimoid` [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md)、[ADR 0148](0148-mcore-demand-analysis-inline-budget-and-simplify.md)、[ADR 0156](0156-qualify-exported-haskell-fn-symbols.md)
- `tett23/peg-hs` `758ba17ac10421e1ed44ac19466b00e566a635e8`:
  - `packages/peg-codegen/src/Peg/Codegen/Rust.hs:157`
  - `packages/peg-codegen/src/Peg/Codegen.hs:269,286,332`
- `tett23/emet` `7ffa95577ee226a2de9a5c1ac556698e6c6f4a4b`: `docs/specifications.md:437`、`tests/adr0118.rs:556`、`tett23/emet ADR 0118`
