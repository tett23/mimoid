# ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック

Status: superseded [{"part":"空になったネイティブのチャンクをすぐに返すこと","by":["docs/adr/0222-allocate-large-blocks-from-spans.md"],"kind":"replace"}]

## 文脈

[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) は、Wasm バックエンドのシングルスレッド版 `build_rt_force` に `pending_head` 反復ループを導入し、末尾で `TAG_THUNK` を返すサンク連鎖のコールスタック消費を `O(1)` へ削減した。
しかし、`strictLen` のアキュムレータ `acc' = acc + 1` を `seq` で強制しない場合は、長さ `20,000` のリストで構築される `Add(Force(acc), 1)` のサンク連鎖が、`main` `d05d60e` でも Wasm（Node.js）で `RangeError: Maximum call stack size exceeded` になる。
この種の連鎖は、蓄積引数を `seq` で強制し忘れた再帰関数で広く生じるため、利用者のコードへの `seq` の追記だけでは解消しない。

そこで本 ADR（ベースコミット `d05d60e8f9ce9194eab6a6629bc072913d4d154d`）は、シングルスレッドの `build_rt_force_iter`（Wasm）と `__mimoid_force`（ネイティブ）において、サンク先頭の `Force(child)` を呼び出しスタックへ積まずに評価するための、明示的な継続スタックと `yield` 復帰プロトコルを定める。
この仕組みは既存の末尾返却型 `pending_head` ループを保ったまま、サンク本体の先頭の `Force` と末尾返却が任意に混在する深いサンク連鎖を `O(1)` コールスタックで評価する。

## 調査した事項

`tett23/mimoid` `d05d60e8f9ce9194eab6a6629bc072913d4d154d` を調査して確かめた事実は次のとおりである。
実行して確かめた結果（1 の後半、4、5、6、7）は、`main` `d05d60e` と、その上に本 ADR の実装を載せたものを `aarch64-apple-darwin` で動かして得た。

### 1. `ADR 0157` の `pending_head` ループが平坦化できない構造

Wasm の `build_rt_force_iter`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1791` から）およびネイティブの `__mimoid_force`（`crates/mimoid-native/src/aarch64.rs:2204-2605`、`crates/mimoid-native/src/x86_64.rs:2302-2696`。シングルスレッド部は `aarch64.rs:2393-2605`、`x86_64.rs:2495-2696`）は、`thunk_fn(cur)` を通常の呼び出し（Wasm は `call_indirect`、ネイティブは `blr_reg` または `call_r`）で起動する。
`pending_head` が平坦化できるのは、`thunk_fn(cur)` が復帰値として別の `TAG_THUNK` を直接返した場合だけである（`aarch64.rs:2515`、`x86_64.rs:2600` の分岐）。

これに対し、`Add(Force(acc), 1)` のようなサンク本体では、`Force(acc)` が `PrimOp::Add` のオペランド位置にあり、末尾位置にない。
そのため、`thunk_fn(t_k)` が `Add` の実行前に `__mimoid_force(t_{k-1})` を再帰的に呼び出す。
結果として、Wasm とネイティブの双方で `force -> thunk_fn -> force -> thunk_fn` と 1 段あたり 2 フレームのコールスタックを消費する。
`acc'` を `seq` で強制しない `strictLen 0 (map (+1) (replicate 20000 1))` は、`main` `d05d60e` では Wasm（Node.js）で `RangeError: Maximum call stack size exceeded` になる。
ネイティブ `aarch64-apple-darwin`（既定スタック `8 MiB`）では、`main` `d05d60e` のままでも同じ式は終了コード `0` で `20000` を出力する。
したがって、深さ `20,000` で落ちるのは Wasm だけであり、ネイティブは連鎖がさらに深いときに同じ問題を持つ。

### 2. 正格性解析（`compute_strict_params`）の限界

`crates/mimoid-ir/src/mcore/thunk.rs:712-743` の `compute_strict_params` は、空集合から開始して `demand_of_var`（`thunk.rs:464-710`）が `Demand::Strict` を返す引数を追加する最小不動点計算である。
しかし、`demand_of_var` は `CoreExpr::Var(target)` に対して `Demand::Lazy` を返す（`thunk.rs:471-476`）。
そのため、`strictLen acc [] = acc; strictLen acc (x:xs) = x \`seq\` strictLen (acc + 1) xs` のように基底ケースが `acc` をそのまま返す関数では、仮引数 `acc` が `strict_params` に入らない。

加えて、`strictify_thunks_with_demand`（`thunk.rs:750-796`）が `LetThunk` を `Let` へ変換する条件は `demand_strict || is_terminating_small_pure(&value)` である。
`is_terminating_small_pure`（`thunk.rs:458-462`）は `expr_may_effect_or_force`（`thunk.rs:388`）によって `CoreExpr::Force(_)` を含む式を除外する。
したがって、`Add(Force(acc), 1)` の `LetThunk` は正格化されずにそのまま残る。

なお、仮に結果が WHNF で要求される文脈での正格性解析を導入しても、値として構築した後に別途強制する遅延サンク連鎖（たとえば `let t = go 0 xs in ...` の `go` が蓄積引数を強制しない場合）はコンパイル時に消去できない。

### 3. サンクセルの表現と `meta` のビット利用

`TAG_THUNK` セルのレイアウトは Wasm とネイティブで共通である（`runtime_emit.rs:755-771,2013-2029`、`aarch64.rs:6407-6437`、`x86_64.rs:6611` から）。
オフセット `+0` が参照カウント、`+4` が `TAG_THUNK`、`+8` が `state`（`UNFORCED`、`BLACKHOLE`、`EVALUATED`）、`+12` が `meta`（上位 1 ビット `0x8000_0000` が `result_traced`、下位 31 ビット `0x7FFF_FFFF` が `cap_count`）、`+16` が `code_idx`（Wasm）または `code_ptr`（ネイティブ）、`+24 + i * 8` が捕捉スロットである。
`0x7FFF_FFFF` を含む行は `x86_64.rs` に 10 行、`aarch64.rs` に 10 行、`runtime_emit.rs` に 7 行ある。

また、`crates/mimoid-ir/src/mssa/boxing.rs:842-850,1338-1342` が示すとおり、`AllocThunk` の捕捉値はすべて統一表現（`TaggedImm63` またはヒープポインタなど）に揃えられる。
さらに、Wasm のグローバル定義は `crates/mimoid-wasm/src/wasm/mod.rs` と `crates/mimoid-wasm/src/wasm_embed.rs:22-28` で管理されており、ネイティブのデータ領域は `crates/mimoid-native/src/lib.rs:970`（`NATIVE_DATA_SIZE = 200`）で管理されている。

### 4. `foldl` と `foldr` の再帰はサンク本体の外にある

`foldr (+) 0 (replicate 20000 1)` は、`main` `d05d60e` で Wasm（Node.js）とネイティブの双方がスタック枯渇で落ちる（ネイティブは深さ `10,000` で通り、`20,000` で `SIGSEGV`）。
`foldl (+) 0 (replicate 20000 1)` は、ネイティブでは通るが、Wasm（Node.js）では本 ADR のサンク分割を入れた後も `RangeError: Maximum call stack size exceeded` で落ちる。
mSSA の出力では、`foldl` と `foldr` は `Prelude__dm_Foldable_foldr` などの `Foldable` 辞書のクロージャを経由する通常の関数呼び出しとして下ろされ、`(+)` の引数の `Force` はサンク本体の先頭ではなく `ApplyClosure` と `Call` の先で起きる。
そのため、本 ADR のサンク分割では `foldl` と `foldr` の再帰は浅くならない。

### 5. 継続関数の戻り値の表現

`__mimoid_force` は、分割した継続関数を `AllocThunk` の対象関数と同じ統一表現の呼び出し規約で呼ぶ。
しかし、型推論は継続関数の戻り値を `Scalar` などの生の型と推論することがあり、そのまま呼ぶとネイティブで生の整数をヒープポインタとして読んで `SIGSEGV` になる（ラッパーを作らない実装では、`strictLen` の深さ `1` が `aarch64` で落ちた）。
`crates/mimoid-ir/src/mssa/boxing.rs` は、生の型を持つ `AllocThunk` と `MakeClosure` の対象関数に対して統一表現のラッパー（`build_closure_wrapper`）を作っており、継続関数にも同じ扱いが要る。

### 6. `ThunkYield` の後の命令

参照カウントの挿入は、分割後の初期関数を `LoadField child; Dup child; ThunkYield; Drop child; Return` の形にする。
`ThunkYield` で関数から直ちに復帰する実装では、後ろの `Drop child` が実行されず、分割したサンクを評価するたびに `child` への参照が 1 個残る。
この実装では、`!as_exe` ライブラリモードの既存テストが `__mimoid_heap_in_use()` の残りで落ちた（`languages/haskell/tests/adr0129.rs` の i2 で `280` バイト、`languages/haskell/tests/adr0146.rs` の i4 で `12800` バイト）。
同じテストは、サンクの分割を止めると通った。

### 7. Wasm の評価済みサンクの結果の回収

`crates/mimoid-wasm/src/wasm/runtime_emit.rs` の `emit_rc_zero_reclaim` は、評価済みのサンクを回収するときに、`meta & 0x8000_0000`（`result_traced`）とブロックの大きさの判定（`0` か `1`）を `i32.and` で組み合わせている（`runtime_emit.rs:721-739`）。
前者は `0` か `0x8000_0000` なので積は常に `0` になり、`result_traced` のサンクがキャッシュしたヒープ上の結果 `[ptr + 24]` は落とされずに残る。
これは本 ADR より前からある不具合である。
`0` か `1` に直して結果を落とすようにすると、`languages/haskell/tests/adr0121.rs` の長い連鎖の解放が再帰で深くなって Wasm のスタックが溢れ、Wasm の出力の期待値（`tests/symbol_interning_speed_adr0031.rs`）も変わった。

## 実装すること

### 1. 単一先頭 `Force` を持つサンクの分割（`yield` 継続）

`crates/mimoid-ir/src/mssa/thunk_split.rs` に、サンク本体の分割を置く。
分割するのは、次の条件をすべて満たすサンク関数である。

- 非公開であり、`AllocThunk` の対象であり、`Call`、`MakeClosure`、`MakeBounceClosure`、`TailCall`、および `ThunkYield` の `cont_func` のどれからも参照されない（これらから参照される関数は、サンクの呼び出し規約以外で呼ばれる）。
- 引数が 1 個（サンク自身）である。
- 入口のブロックが、純粋な前置き（`ConstInt`、`ConstBool`、`ConstFloat`、`ConstTaggedInt`、`Copy`、および自身からの `LoadField`）だけに続いて、自身でない値への `Force(child)` を持つ。

`Force` の結果を何に使うかは問わない。
たとえば `Add(Force(acc), 1)` や `Case(Force(x), ...)` は、どちらも条件を満たす。
分割したサンクは、新しい命令 `SsaInst::ThunkYield { dst, thunk_self, child, cont_func }` を使う次の二つの関数になる。

- 初期関数 `thunk_fn(cur: i64) -> i64`: 前置きのうち `child` の計算に要る命令と `ThunkYield` を実行し、`dst` を返す。
  シングルスレッド経路では、`ThunkYield` は `child` と `cont_fn` を `yield` 情報としてセットし、`dst` をタグ付きの `0` にする。
  マルチスレッド経路（`is_mt == true`）では、`ThunkYield` は `Force(child)` を直接呼んでから `dst = cont_fn(cur, forced_child)` とする（強制が例外かメータリングエラーで終わったときは、タグ付きの `0`）。
  どちらの経路でも、`ThunkYield` で関数から復帰せず、後ろの命令（参照カウントの挿入が置く `Drop child` など）を実行する（「調査した事項」の 6）。
- 継続関数 `cont_fn(cur: i64, forced_child: i64) -> i64`: `forced_child` を既存の `SsaInst::Force` と同じ所有権契約（`child.result_traced != 0` なら所有参照）で受け取り、残りの計算を行って統一表現の戻り値を返す。
  継続関数の引数か戻り値の型が生の型のときは、統一表現の境界（`boxing.rs`）が `AllocThunk` の対象関数と同じラッパーを作り、`ThunkYield` の `cont_func` をそのラッパーに差し替える。

`meta` の `0x7FFF_FFFF` マスク箇所や `TAG_THUNK` のセルレイアウトは変更しない。
また、`thunk_fn` と `cont_fn` の捕捉スロットは同一であり、`child` を含む元の捕捉スロットは `cont_fn` が完了するまで保持する。

### 2. シングルスレッド `__mimoid_force` の明示的継続スタック

シングルスレッド版の `build_rt_force_iter`（`runtime_emit.rs:1791-2312`）およびネイティブ `__mimoid_force` のシングルスレッド部（`aarch64.rs:2393-2605`、`x86_64.rs:2495-2696`）に、次の状態領域と明示的継続スタック（`ForceContFrame` の配列、下の「型とデータ構造」を参照）を追加する。

- Wasm（`!is_mt`）: プログラムに `ThunkYield` があるときだけ、`crates/mimoid-wasm/src/wasm/mod.rs` に `yield_child`、`yield_cont`、`cont_head`、`cont_len`、および `cont_free` の 5 個のグローバルを追加し、`build_rt_force_iter` の代わりに継続スタックを持つ `build_rt_force_iter_cont` を使う。
  継続スタックは `4096` バイトの固定長チャンク（`168` フレーム）の連結リストで、チャンクは `GL_HEAP_PTR` から切り出す。
  空になったチャンクは `cont_free` のフリーリストに残して再利用し、`__mimoid_reset_heap` で手放す。
  チャンクは `__mimoid_heap_in_use()` に数えない。
- ネイティブ（`!is_mt`）: `crates/mimoid-native/src/lib.rs` の `NATIVE_DATA_SIZE` を拡張し、`DATA_OFF_FORCE_YIELD_CHILD`、`DATA_OFF_FORCE_YIELD_CONT`、`DATA_OFF_FORCE_CONT_HEAD`、および `DATA_OFF_FORCE_CONT_LEN` を追加する。
  継続スタックのチャンクは `HEAP_USED` の計測から独立した OS 領域（Linux `__NR_mmap`、Darwin `_mmap`、Windows `VirtualAlloc`）で必要に応じて確保し、`!as_exe` ライブラリモードで全ルートを解放した後も `__mimoid_heap_in_use() == 0` を保つ。
  チャンクは空になった時点で解放する（Linux と Darwin は `munmap`、Windows は `VirtualFree`）。
  `__mimoid_reset_heap` も、残ったチャンクをすべて解放する。
  このため、深さが `168` の倍数の前後で増減を繰り返す連鎖では確保と解放が繰り返されるが、予備のチャンクを残す最適化は本 ADR では行わない。

ネイティブの `__mimoid_force` は、`ThunkYield` が無いプログラムでも、継続スタックのためのレジスタの退避の分だけ大きくなる。
このため、`tests/symbol_interning_speed_adr0031.rs` のネイティブのオブジェクトの期待値を更新する（Wasm の期待値は変わらない）。

`__mimoid_force` の呼び出し開始時には現在の継続スタック深さ `base_cont_len` をローカル変数へ保存する。
これにより、未分割のサンクやホストコールバックから `__mimoid_force` が再入しても、各呼び出しが自分の区間 `[base_cont_len, ...)` だけを巻き戻す。

### 3. 反復ループの状態遷移とエラーロールバック

評価ループは次の手順で動作する。

```text
base_cont_len = cont_len
pending_head = 0
cur = val

$force_loop:
  if !is_thunk(cur):
    if is_heap_ptr(cur): dup(cur)
    res = cur
    goto $dispatch_after_value
  if cur.state == EVALUATED:
    res = cur.cached_val; meta = cur.meta; goto $after_cur_evaluated
  if cur.state == BLACKHOLE:
    set_err(ERR_CYCLIC_THUNK); goto $err_unwind

  meta = cur.meta; code = cur.code; cur.state = BLACKHOLE
  res = call thunk_fn(cur)
  if exc_active || metering_err:
    cur.state = UNFORCED; goto $err_unwind
  if yield_cont != 0:
    child = yield_child; cont = yield_cont
    yield_child = 0; yield_cont = 0
    push ForceContFrame { thunk_ptr: cur, cont_fn: cont, saved_pending_head: pending_head }
    pending_head = 0
    cur = child
    goto $force_loop

  goto $after_thunk_returned

$resume_cont:
  frame = pop ForceContFrame
  pending_head = frame.saved_pending_head
  cur = frame.thunk_ptr
  meta = cur.meta
  res = call frame.cont_fn(cur, res)
  if exc_active || metering_err:
    cur.state = UNFORCED; goto $err_unwind
  if yield_cont != 0:
    child = yield_child; cont = yield_cont
    yield_child = 0; yield_cont = 0
    push ForceContFrame { thunk_ptr: cur, cont_fn: cont, saved_pending_head: pending_head }
    pending_head = 0
    cur = child
    goto $force_loop

$after_thunk_returned:
  drop_captures(cur, meta & 0x7FFF_FFFF)
  meta = meta & 0x8000_0000; cur.meta = meta
  if meta != 0 && is_thunk(res):
    [cur + 24] = pending_head; pending_head = cur; cur = res; goto $force_loop

$unwind_cache:
  [cur + 24] = res; cur.meta = meta; cur.code = 0; cur.state = EVALUATED

$after_cur_evaluated:
  if meta != 0: dup(res)
  if pending_head != 0:
    drop(cur)
    cur = pending_head; pending_head = [cur + 24]; meta = cur.meta
    goto $unwind_cache

$dispatch_after_value:
  if cont_len > base_cont_len:
    goto $resume_cont
  return res

$err_unwind:
  unwind pending_head using __mimoid_thunk_id (ADR 0157 / ADR 0158)
  while cont_len > base_cont_len:
    frame = pop ForceContFrame
    cur = frame.thunk_ptr
    cur.state = UNFORCED  // captures, meta, and code are untouched
    pending_head = frame.saved_pending_head
    unwind pending_head using __mimoid_thunk_id (ADR 0157 / ADR 0158)
  return 0
```

`cont_len` が変化しない通常の末尾返却サンク連鎖では、チャンクの確保も参照も行われないため、[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) の高速経路が維持される。
また、`$resume_cont` へ渡す `res` は `$after_cur_evaluated` において `child.result_traced != 0` のときに `dup(res)` 済みであるため、`cont_fn` が受け取る値は通常の `SsaInst::Force` の戻り値と完全に同じ所有権契約を満たす。

エラー発生時（循環サンク、例外、および `StructuredError` モードのメータリングエラー）には、`pending_head` の巻き戻しに続いて `cont_stack` を `base_cont_len` まで戻す。
`yield` 済みの親サンク `cur = frame.thunk_ptr` はまだ捕捉スロットを解放していないため、`state = UNFORCED` へ戻すだけで元の `code`、`meta`、および捕捉スロットを再強制可能な状態へ復元できる。
また、その `cur` を次の `unwind pending_head` の子サンクとして渡すため、`saved_pending_head` 上の親サンクは `__mimoid_thunk_id` を経由して `frame.thunk_ptr` 自身を採用する。
加えて、`yield` された `child` が非サンク（即値または評価済みヒープ値）の場合は、`$force_loop` 先頭の `!is_thunk(cur)` 分岐が `pending_head == 0` の前提で `$dispatch_after_value` へ進み、即座に `$resume_cont` へ渡す。

## 実装しないこと

- `foldl (+) 0` や `foldr (+) 0` のように、深い再帰がサンク本体の外（`Foldable` 辞書のクロージャや通常の関数の呼び出し）で生じる連鎖は、本 ADR の範囲外とする（「調査した事項」の 4）。
  関数呼び出しを含む再帰のスタック消費は、後続の ADR で扱う。
- 1 つのサンク内で 2 個以上の深い `Force` が並ぶ場合（たとえば `Add(Force(a), Force(b))` で `a` と `b` の両方が深さ `20,000` のサンクである場合）に対する、任意個の中間値を退避する汎用フレーム保存（Asyncify 相当や CPS 全体変換）は本 ADR の範囲外とする。
  先頭の 1 個の `Force`（`a`）は継続スタックで平坦化されるため、`Add(Force(acc), 1)` のように先頭の `Force` だけが深い連鎖は解消される。
  対称な 2 重 `Force`（`b` も深い場合）への拡張は、`ForceContFrame` へトレース対象のスロット `saved_val` を足す後続 ADR で扱う。
- マルチスレッドモード（`is_mt == true`）での継続スタック化は、`memory.atomic` 同期と待機スレッドの起床契約の再設計を伴うため本 ADR の範囲外とする。
- `compute_strict_params` の結果 WHNF 正格性解析（最大不動点ベース）への変更は、遅延サンク連鎖を根本解消する本 ADR とは直交するコンパイル時最適化であるため、本 ADR では行わない。
- `SsaInst::Force` の呼び出し規約や `TAG_THUNK` のセルレイアウト、`meta` のビット割り当ての変更は行わない。
- Wasm の評価済みサンクがキャッシュしたヒープ上の結果を回収しない不具合（「調査した事項」の 7）は、本 ADR より前からあり、直すと長い連鎖の解放が再帰で深くなるため、本 ADR では直さない。
  このため、Wasm の I5 のテストは、ヒープ上の結果ではなく即値の結果を返す連鎖で確かめる。

## 型とデータ構造

継続スタックのフレームおよびチャンクヘッダの定義は次のとおりである。

```text
ForceContFrame (24 bytes):
  +0  thunk_ptr:          u64   // yield した親サンクのアドレス（state == BLACKHOLE、捕捉は未解放）
  +8  cont_fn:            u64   // Wasm は table 0 のインデックス、ネイティブは関数ポインタ
                                // （Wasm の yield_cont は table_idx + 1 を持ち、0 は yield なしを表す。積むときに 1 を引く）
  +16 saved_pending_head: u64   // yield 前の pending_head（ADR 0157 連鎖との混在を保持）

ForceContChunk (4096 bytes):
  +0  prev_chunk:         u64   // 1 つ前のチャンク（先頭では 0）
  +8  capacity:           u64   // このチャンク内の最大フレーム数（168）
  +16 frames[0..168]:     ForceContFrame   // 16 + 168 * 24 = 4048 bytes（残り 48 bytes は未使用）
```

Wasm では、`cont_fn` の型に既存の `(i64, i64) -> i64` の型（`ty_i64_i64_to_i64`）を使い、分割された `cont_fn` を `table 0` に登録する。
ネイティブでは通常の 2 引数関数（SysV は `(RDI, RSI) -> RAX`、Windows は `(RCX, RDX) -> RAX`、AArch64 は `(x0, x1) -> x0`）として `cont_fn` を生成する。

## 不変条件

- I1: 単一先頭 `Force` の連鎖（`Add(Force(acc), 1)`、および `pending_head` 型の末尾返却サンクと交互に混在する連鎖）について、深さ `N = 20,000` のサンクを評価すると、シングルスレッドの Wasm（`wasmtime` 既定スタック）とネイティブ（`aarch64` および `x86_64` 既定スタック）の双方でコールスタック消費が `N` に依存せず定数に留まり、期待値を返す。
- I2: 同一サンクへの 2 回目以降の強制（メモ化ヒット）は、`cont_fn` を再実行せずキャッシュ済み値を返し、参照カウントのバランスが保たれる。
- I3: 深い `yield` 連鎖の途中で例外または `StructuredError` モードのメータリングエラーが発生したとき、連鎖上の全サンクが `THUNK_STATE_UNFORCED` に戻り、元の捕捉値と関数参照が失われず、再強制で正常な評価または同一例外の再現が行える。
- I4: 深い `yield` 連鎖が自己循環（`t_N` が `t_0` を `yield` する）を含むとき、`ERR_CYCLIC_THUNK` を検出し、スタックオーバーフローを起こさずにエラーを返す。
- I5: `!as_exe` ライブラリモード（Wasm およびネイティブ）において、深い `yield` 連鎖の評価後に全ルート参照を解放すると、`__mimoid_heap_in_use() == 0` であり、継続スタックのフレームがリークしない。
- I6: 未分割のサンクまたはホストコールバックから `__mimoid_force` が再入した場合、外側の `ForceContFrame` が破壊されず、内側と外側の双方の評価が正しい値を返す。
- I7: マルチスレッドモード（`is_mt == true`）では、`ThunkYield` が `child` を直接強制して継続関数を呼び、シングルスレッドと同一の計算結果を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 深さ `0`（非サンク即値）および深さ `1` の `Add(Force(x), 1)` | 期待値を返す | I1 |
| 深さ `168`（1 チャンクちょうど）および深さ `169`（2 チャンク目へ溢れる）の `Add(Force(acc), 1)` 連鎖 | チャンク境界で破損せず期待値を返し、続く深さの評価も期待値を返す | I1 |
| 深さ `20,000` の `Add(Force(acc), 1)`（`strictLen` の `acc'` 未強制版に相当） | `wasmtime` 既定スタックおよびネイティブ既定スタックで終了コード `0` かつ期待値を返す | I1 |
| 末尾返却サンクと `Add(Force(child), 1)` が交互に `20,000` 段連なる混在連鎖 | 終了コード `0` で期待値を返す | I1 |
| 評価済み `Add(Force(acc), 1)` 連鎖の先頭と中間サンクへの再強制 | 再計算せずにキャッシュ値を返し、`!as_exe` で全解放後に `__mimoid_heap_in_use() == 0`（Wasm は即値の結果の連鎖で確かめる） | I2, I5 |
| `yield` された `child` が非サンクの即値または評価済みヒープ値（例: `Add(Force(42), 1)`） | `is_thunk` 判定で `$resume_cont` へ渡り、ヒープ値は `dup` されて期待値を返す（ネイティブの I2 のテストの連鎖の基底で確かめる） | I1, I5 |
| `A -> B (yield) -> C (条件付き例外)` の混在連鎖で例外捕捉後に条件を切り替えて `A` を再強制する | `A` が `__mimoid_thunk_id` で `B` を採用し、`B` の `cont_fn` が失われずに正しい値を返す | I3, I5 |
| 深さ `1,000` の `Add(Force(acc), 1)` の基底が条件付きで例外を投げ、捕捉後に条件を切り替えて再強制する | 初回は例外捕捉して全サンクが `UNFORCED` へ戻り、2 回目は正しい値を返す | I3, I5 |
| 深さ `1,000` の `Add(Force(acc), 1)` 連鎖が自己循環する | スタック枯渇せず `ERR_CYCLIC_THUNK` を返す | I4 |
| 未分割サンクの中から `__mimoid_force` を再入して深さ `500` の `yield` 連鎖を評価する | 内側と外側の両方が正しい値を返す | I6 |
| `is_mt == true` で `Add(Force(acc), 1)` 連鎖（浅い深さ `100`）を評価する | 期待値を返す | I7 |

## 受けいれ条件

- A1: `mimoid-ir`、`mimoid-wasm`、および `mimoid-native`（`aarch64` と `x86_64`）が本 ADR の `yield` 継続プロトコルと継続スタックを実装し、既存テスト（[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md)、[ADR 0158](0158-native-thunk-id-dup-before-return.md)、および `!as_exe` ライブラリモードのリークのテストを含む）がすべて通過する。
- A2: `crates/mimoid-wasm/tests/adr0160.rs`、`crates/mimoid-native/tests/adr0160.rs`、および `languages/haskell/tests/adr0160.rs` が追加され、`acc'` を `seq` で強制しない `strictLen 0 (map (+1) (replicate 20000 1))` が Node.js とネイティブの既定スタックで終了コード `0` かつ `20000` を返す。
  `wasmtime` 既定スタックでの深さ `20,000` は、`crates/mimoid-wasm/tests/adr0160.rs` の mSSA で組んだ連鎖で確かめる（Haskell の `print` は `wasm32-wasip1` でもホストの `golem_host::rt_putstr` を取り込むため、`wasmtime run` では起動できない）。
  この確かめは `PATH` に `wasmtime` があるときだけ行い、無いときは飛ばす。
- A3: `!as_exe` ライブラリモードのテストで、深い `yield` 連鎖の正常完了後および例外ロールバック後に `__mimoid_heap_in_use() == 0` を満たす。

## テスト設計

- `crates/mimoid-wasm/tests/adr0160.rs` および `crates/mimoid-native/tests/adr0160.rs`:
  - `adr0160_i1_chunk_boundary_168_169_and_depth_20000`: 深さ `0`、`1`、`168`、`169`、および `20,000` の `Add(Force(acc), 1)` 連鎖と、末尾返却と交互に混在する連鎖を実行し、期待値と既定スタック通過を検証する。
  - `adr0160_i2_i5_memoized_reforce_and_zero_heap_in_use`: ライブラリモード（`!as_exe`）で評価済み連鎖の先頭と中間サンクを再強制し、全ルート解放後の `__mimoid_heap_in_use() == 0` を検証する。
    ネイティブはヒープ上の結果（`TAG_CON`）を返す連鎖で、Wasm は即値の結果を返す連鎖で確かめる（「実装しないこと」を参照）。
  - `adr0160_i3_error_unwind_and_reforce_after_caught_exception`: 末尾返却サンクを外側に置いた深さ `1,000` の `yield` 連鎖の基底で条件付き例外を発生させ、捕捉とフラグ切り替え後の再強制で正しい値が得られ、全解放後に `__mimoid_heap_in_use() == 0` であることを検証する。
  - `adr0160_i4_cyclic_yield_chain_reports_cyclic_thunk`: 自己循環する `yield` 連鎖が `ERR_CYCLIC_THUNK` を返すことを検証する。
  - `adr0160_i6_reentrant_force_preserves_outer_cont_stack`: 未分割サンクからの再入 `__mimoid_force` が外側の継続フレームを壊さないことを検証する。
  - `adr0160_i7_mt_mode_uses_fallback_thunk_path`: `is_mt == true` で期待値が返ることを検証する。
- `languages/haskell/tests/adr0160.rs`:
  - `adr0160_i1_a2_unforced_acc_strictlen_20000`: `acc'` を `seq` で強制しない `strictLen 0 (map (+1) (replicate 20000 1))` の mSSA に `ThunkYield` が 1 個以上あること、および Node.js とネイティブの既定スタックで `20000` が返ることを検証する。

## トレードオフ

第一の代替案である、`compute_strict_params` の結果 WHNF 正格性解析への置き換えだけは採用しない。
正格性解析は `strictLen` のような再帰関数の最適化として有効だが、値として構築した後で別に強制する遅延サンク連鎖のスタック枯渇を防げないためである。

第二の代替案である、全サンク関数に対する Asyncify 相当または全面的な CPS 変換は採用しない。
コードサイズとコンパイル時間が増大し、Perceus 参照カウントのドロップ点と例外処理のすべてを書き換える必要があるため、コストが高い。

第三の代替案である、Wasm のみ `max-wasm-stack` の既定値を引き上げるか `mimoid` 側で回避する案は採用しない。
入力長 `N` に比例するスタック消費が残るため、より大きな入力で再び破綻する。

本 ADR が採る `yield` 継続プロトコルと固定長チャンクの明示的継続スタックは、既存の `pending_head` 経路とセルレイアウトを壊さず、単一先頭 `Force` を持つ純粋演算連鎖を Wasm とネイティブの双方で `O(1)` コールスタックへ落とせる。
一方で、対称な 2 重 `Force`（`b` も深い場合）、`foldl` と `foldr` のような関数呼び出しを経る再帰、マルチスレッド経路、および Wasm の評価済みサンクの結果の回収は本 ADR では対象外として範囲を絞る。

## 参考文献

- [ADR 0145: 単一セルサンク、直接関数呼び出し、エスケープ限定アダプタ、およびプロファイラ帰属修正](0145-single-cell-thunk-direct-call-and-escape-adapters.md)
- [ADR 0148: `mCore` の需要解析、予算付きインライン展開、および `simplify_core` 拡張](0148-mcore-demand-analysis-inline-budget-and-simplify.md)
- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0158: ネイティブ `__mimoid_thunk_id` による子サンク返却前の参照カウント増加](0158-native-thunk-id-dup-before-return.md)
- `tett23/mimoid` `d05d60e8f9ce9194eab6a6629bc072913d4d154d`: `crates/mimoid-wasm/src/wasm/runtime_emit.rs:417,721-739,1791`、`crates/mimoid-wasm/src/wasm_embed.rs:22-28`、`crates/mimoid-native/src/lib.rs:970`、`crates/mimoid-native/src/aarch64.rs:2204-2605,6407-6437`、`crates/mimoid-native/src/x86_64.rs:2302-2696,6611`、`crates/mimoid-ir/src/mcore/thunk.rs:388,458-476,712-796`、`crates/mimoid-ir/src/mssa/boxing.rs:842-850,1338-1342`
- [`tett23/emet` ADR 0128](https://github.com/tett23/emet/blob/main/docs/adr/0128-mimoid-deep-thunk-force-stack-sync.md)
