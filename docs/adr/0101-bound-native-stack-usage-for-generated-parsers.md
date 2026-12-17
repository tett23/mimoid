# ADR 0101: 生成パーサーのネイティブ実行時スタック消費量を抑制する

Status: accepted-pending

## 文脈

[tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)において、`peg-hs` が生成した `Emet.mcor`（入口関数 `peghs_parse_cbor_cst`）を `mimoid` でネイティブ静的ライブラリへコンパイルし、Emet のフィクスチャ群を解析した際、64 MiB の専用スタックを割り当てたワーカースレッド `emet-builtin-parser` でも `fatal runtime error: stack overflow, aborting`（`SIGABRT`）が発生した。
同じ `Emet.hpeg` 文法に基づく GHC ビルドの `libpeghs` は標準のスレッドスタックで全フィクスチャを完了できるため、このスタック枯渇は `mimoid` が生成するネイティブコードおよび Haskell 標準ライブラリのスタック消費構造に起因する。

パーサーのような深い再帰、相互再帰、および高階コンビネータ呼び出しを含む Haskell プログラムをネイティブ静的ライブラリとして組み込むには、入力サイズやノード数に比例してコールスタックが線形に伸びる経路を断つ必要がある。
そこで本 ADR は、`mimoid` のフロントエンド、Core、mSSA、ネイティブバックエンド（AArch64 および x86_64）、および `Data.ByteString.Builder` に存在するスタック消費の要因を整理し、ネイティブ実行時のスタック使用量を一定範囲へ抑える具体的な改善策と不変条件を定める。

## 調査した事項

`mimoid` リポジトリの関連モジュールを調査し、スタック消費が線形に増大する以下の一次事実を確認した。

### 1. Haskell フロントエンドおよび Core IR における `is_tail` の欠落

`languages/common/src/ir.rs` のヘルパ `app`（215–221 行目）および `call_closure`（241–247 行目）は、いずれも `is_tail: false` を固定で設定している。
`languages/haskell/src/lower.rs` は `call_value`（749–758 行目）や `call_known`（762–789 行目）をはじめ全ての関数適用とクロージャ適用でこれらを呼び出しており、`is_tail: true` を設定する箇所が一つも存在しない。
さらに `runtime_funcs()`（524–539 行目）内の `_hs_io_bind` や `_hs_io_then` でも末尾の継続実行に `is_tail: false` が使われている。

`src/frontend_ir.rs`（1194–1238 行目）はフロントエンドの `is_tail` フラグをそのまま `CoreExpr` へ写し、`src/mcore.rs` にも式の末尾位置（`Let` 本体、`If` と `Case` の各分岐末端、`TryCatch` の `handler` 末端等）を走査して `is_tail: true` を自動付与するパスが無い。
その結果、`src/mssa.rs` の `lower_tail_expr`（805–1047 行目）は `is_tail: true` の分岐（812–855 行目）に入れず、Haskell 由来の末尾呼び出しの大部分が非末尾の `SsaInst::Call` / `SsaInst::ApplyClosure` と `SsaTerm::Return` として降下する。

### 2. `rewrite_non_tail_recursion` と `DIRECT_DEPTH_LIMIT` および均一表現変換

`src/mcore.rs` の `optimize_core_program_profiled`（355–391 行目）は `optimize` の真偽にかかわらず `lower_records` の後に `rewrite_non_tail_recursion`（9721–9899 行目）を実行する。
このとき `has_non_tail_recursive_call`（10253–10348 行目）は、`is_tail == false` のまま残った再帰呼び出しをすべて非末尾再帰とみなし、`rewrite_non_tail_recursion` によって `__direct` 関数と `__cps` 関数へ書き換える。
この際 `__direct` 関数は `DIRECT_DEPTH_LIMIT = 512`（9719 行目）を上限としてネイティブコールスタックを最大 512 段積んでから CPS トランポリンへ切り替わるため、大きいフレームを持つパーサー規則群が再帰や相互再帰すると 1 回の折り返しだけでも大量のスタックを消費する。

また、`src/lib.rs`（840–851 行目）は `mssa::lower_to_ssa_profiled_with_worklist` の内部で `infer_vreg_types` と `insert_uniform_boxing`（`src/mssa.rs` 491–494 行目）を実行した**後**に `mssa::lower_trampolines`（`src/lib.rs` 850 行目、`src/mssa.rs` 4392–4974 行目）を呼んでいる。
この順序のため、`insert_uniform_boxing`（`src/mssa.rs` 6338–6370 行目）は関数の戻り値型が `Scalar` または `Float64` のときに `SsaTerm::TailApplyClosure` を非末尾の `SsaInst::ApplyClosure`、`SsaInst::Drop`、`SsaInst::UnboxInt` / `SsaInst::UnboxF64`（`ensure_raw_vreg` 5609・5619 行目）、および `SsaTerm::Return` へ事前に書き戻してしまい、`lower_trampolines` がトランポリン化すべき `TailApplyClosure` までも非末尾化する。
加えて、`lower_trampolines`（`src/mssa.rs` 4392–4422 行目）は `target` と `tail_mode` のみを受け取り `metering_active` を受け取らないため、ネイティブ非計測かつ均一戻り値型の `TailApplyClosure` をネイティブ末尾分岐向けに温存する判定も行えない。

### 3. ネイティブバックエンドの末尾呼び出し、サンク強制、およびフレーム配置

`src/native/aarch64.rs`（5087–5118 行目）および `src/native/x86_64.rs`（4963–4995 行目）では、命令列生成に次のスタック増加要因がある。

- `SsaTerm::TailCall` はレジスタ引数上限以下（AArch64 は `args.len() <= 8`、x86_64 は `args.len() <= 6`）のときのみフレームを解放して `b_sym` / `jmp_sym` で末尾分岐し、上限超過時は通常の `bl_sym` / `call_sym` を発行する。
- `SsaTerm::TailApplyClosure` は両アーキテクチャとも常に引数ごとに `bl __mimoid_apply1` / `call __mimoid_apply1` を呼んだ後にエピローグを実行しており、末尾ジャンプを行わない。
- `emit_closure_adapter`（`aarch64.rs:3014-3046`、`x86_64.rs:3086-3117`）および `emit_bounce_adapter`（`aarch64.rs:3048-3076`、`x86_64.rs:3119-3146`）は、`arity <= 8`（AArch64）または `arity <= 6`（x86_64）なら末尾分岐するが、引数がレジスタ数を超えると独自フレームを積んで `bl_sym` / `call_sym` する。
- `__mimoid_force`（`aarch64.rs:1380-1546`、`x86_64.rs:1355-1520`）はサンク評価が別のサンクを返した際、WHNF へ到達するまで `bl_sym("__mimoid_force")` / `call_sym("__mimoid_force")`（`aarch64.rs:1490`、`x86_64.rs:1462`）で再帰し、サンク連鎖ごとに 48 バイト以上のフレームを積む。
- 関数プロローグ（`aarch64.rs:3601-3653`、`x86_64.rs:3400-3455`）のフレームサイズは `outgoing_bytes`、線形スキャン割付（`src/native/mod.rs:213-481`）による `spill_count * 8`、および `used_callee.len() * 8` によって決まり、呼び出しを跨がない一時値向けの caller-saved レジスタが両アーキテクチャとも 2 本（AArch64 は `T4` と `T5`、x86_64 は `R10` と `R11`）に限られることに加え、ローカル配置された `AllocCon { is_local: true }`（`aarch64.rs:3621-3634`、`x86_64.rs:3418-3434`）も生存区間の重なりに関係なく加算される。

### 4. `Data.ByteString.Builder` の差リストと非末尾再帰

`languages/haskell/lib/Data/ByteString/Builder.hs`（18–45 行目）は、`newtype Builder = Builder ([Int] -> [Int])` によるバイト単位の差リストとして実装されている。
`Builder f <> Builder g = Builder (\rest -> f (g rest))`（21 行目）は結合ごとにクロージャとサンクを積み上げ、特に右辺 `g rest` の強制を挟むため結合数 `N` に比例する評価深度を生む。
さらに `byteString`（27 行目）は `Data/ByteString/Internal.hs`（54–58 行目）の非末尾再帰 `toBytes` と `Prelude.hs`（70–72 行目）の非末尾再帰 `(++)` でバイト列を `[Int]` リストへ展開し、`bigEndian`（42 行目）は `reverse [0 .. n - 1]` に対して `Prelude.hs`（111–113 行目）の非末尾再帰 `foldr` を呼び、`toLazyByteString`（45 行目）は `Internal.hs`（48–52 行目）の `fromBytes` 内で `P.length` と再帰的な `pokeAll` を行って全体を走査する。
`Peg.Runtime.Cbor`（`tett23/peg-hs` `packages/peg-runtime/src/Peg/Runtime/Cbor.hs`）は `renderParseResultCbor` 経路（134–145 行目・213–234 行目）および `parseResultCbor` 経路（259–399 行目）で `kindCache`、AST（`item`）、エラー一覧（`syntaxErrorCborWith`）、ならびにエラー用ビルダー定数群（`keyMessage` や `valName` 等）の直列化に `Builder` と `toLazyByteString` を呼んでいる（一方、`keyCstBS`〜`keyEndBS` は厳格な `ByteString` として事前構築されている）。

## 実装すること

### 1. Core IR での末尾位置マーキング (`mark_tail_positions`)

`src/mcore.rs` の `optimize_core_program_profiled`（355–391 行目）において、関数本体の末尾位置にある `CoreExpr::App` と `CoreExpr::CallClosure` へ `is_tail = true` を設定するパス `mark_tail_positions` を導入する。
末尾位置とは、関数本体ルート、および末尾位置にある `Let`、`LetThunk`、`LetRec` の `body`、`If` の `then_br` と `else_br`、`Case` の各 `alt.body` と `default`、`Join` の `body` と `cont`、`Assume` の `body`、ならびに `TryCatch` の `handler`（`src/mcore.rs:10342-10345` および `src/mssa.rs:1023-1040` と整合）である。
なお `TryCatch` の `body` や `Handle` の `body` のようにハンドラ文脈を伴う位置、および `Let` の `value` や引数の位置は末尾位置とみなさず `is_tail = false` を維持する。
このパスは `optimize == false`（`--opt=0` や `MeteringMode::Exact`）の場合を含め、`optimize_core_program_profiled` 内で `lower_records` の後かつ `rewrite_non_tail_recursion` の直前に常に実行し、Haskell の末尾再帰（`many`、`choice`、`Prelude.reverseOnto`、`_hs_io_then` 等）が不必要な CPS 変換や `__direct` 呼び出しに落ちることを防ぐ。

### 2. ネイティブバックエンドにおける `CallClosure` 末尾呼び出し最適化と `__mimoid_force` の反復化

`src/native/aarch64.rs` と `src/native/x86_64.rs` における `SsaTerm::TailApplyClosure`、`src/lib.rs`（840–851 行目）のパス連携、および `src/mssa.rs` の `insert_uniform_boxing` と `lower_trampolines` を次のように改める。

- `src/mssa.rs` の `insert_uniform_boxing`（6338–6370 行目）は、`SsaTerm::TailApplyClosure` の引数のみを `ensure_uniform_vreg` で均一表現へ揃える一方、`is_raw_val_type(fn_ret_type)`（`Scalar` / `Float64`）の場合でも `TailApplyClosure` を `ApplyClosure` + `Drop` + `UnboxInt` / `UnboxF64` + `Return` へ事前破壊せず `SsaTerm::TailApplyClosure` のまま残す。
- `mssa::lower_trampolines`（`src/mssa.rs:4392-4422`、呼び出し元 `src/lib.rs:850`）に `metering_active: bool`（`opts.limits.metering != MeteringMode::Disabled`）を追加し、各関数の `SsaTerm::TailApplyClosure` を次のように振り分ける。
  1. `target.is_native() && !metering_active && !is_raw_val_type(f.ret_type)` の場合（ネイティブ非計測かつ均一戻り値で、`lower_tail_expr` により `catch_stack` も空であるため例外・アンボックス後処理が不要な場合）は、トランポリン変換の対象外（`is_seed = false`）として `SsaTerm::TailApplyClosure` をそのまま保持する。
  2. それ以外の場合（`is_raw_val_type(f.ret_type)` により出口で `UnboxInt` / `UnboxF64` が必要な場合、`metering_active` が有効な場合、または Wasm ターゲットでトランポリン化が必要な場合）は、従来どおり `is_seed = true` として `lower_trampolines` が `__tramp_step` / `__tramp_apply_step` へ降下し、`bb3`（`mssa.rs:4714-4726`）で `UnboxInt` / `UnboxF64` を実行して定数スタックを保つ。
- 上記 1 で温存された `SsaTerm::TailApplyClosure { closure, args }` について、`src/native/aarch64.rs` と `src/native/x86_64.rs` では、`args` が空なら `closure` を返してエピローグ＋`ret` を行い、`args.len() >= 1` なら先頭 `args.len() - 1` 個の引数だけを `bl __mimoid_apply1` / `call __mimoid_apply1` で順次適用し、最後の 1 個の適用は現在関数の callee-saved レジスタ復元とスタックフレーム解放（`ldp_fp_lr_post` / `epilogue`）を行ったうえで `b_sym("__mimoid_apply1")` / `jmp_sym("__mimoid_apply1")` による末尾分岐を実行する。
- この末尾分岐により、すでに `__mimoid_apply1` が飽和時に行っている `__mimoid_dispatch` への末尾分岐および `emit_closure_adapter`（レジスタ引数範囲）の末尾分岐と連続し、末尾位置の `CallClosure` 連鎖がネイティブスタックを 1 フレームも増やさず実行される。
- `__mimoid_force`（`aarch64.rs:1380-1546`、`x86_64.rs:1355-1520`）における WHNF 解決は、再帰的な `bl __mimoid_force` / `call __mimoid_force` を廃し、**侵入型 `pending_head` 連鎖リストを用いた単一の反復ループ**へ改める。
  - 各未評価サンクは `TAG_THUNK` かつ 32 バイト配置（`[+8]=state`, `[+12]=ptr_mask`, `[+16]=closure`, `[+24]=eval_mask` (`0` または `2`)）を持ち、8 バイト境界整列された `pending_head` ポインタの下位 3 ビットは常に `0` である。
  - `pending_head = 0` で開始し、現在サンク `cur` を `THUNK_STATE_BLACKHOLE`（`[cur+12]=0`）へ遷移させて `[cur+16]`（`closure`）を保持したまま `__mimoid_apply1(closure, 0)` を実行する。
  - 戻り値 `res` が未評価の `TAG_THUNK` であれば、`[cur+24]` に `pending_head | (eval_mask & 2)` を格納して `pending_head = cur` と積み、`cur = res` へ移って評価ループの先頭へ戻る（`cur` は `BLACKHOLE` のまま連鎖を辿るため真の自己循環も検出できる）。
  - `res` が WHNF（非サンク）または既評価サンク（`EVALUATED` から `cached_val` を取り出して重複カウント調整後に `res` を解放）に到達したら、`cur` および `pending_head` 連鎖（`prev = [p+24] & !7`、`eval_mask = [p+24] & 2`）を順に巻き戻して**すべての**サンクを `THUNK_STATE_EVALUATED`（`[p+24]=res`, `[p+12]=eval_mask`）へ更新し、各サンクの `closure` と中間戻りサンク（`prev != 0` の `res`）を `__mimoid_drop` したうえで `res` を返す。例外発生時または計測エラー時は、同様に `pending_head` 連鎖を巻き戻して全サンクを `THUNK_STATE_UNFORCED` と元の `closure` へ復元する。

### 3. スタックフレーム縮小と `DIRECT_DEPTH_LIMIT` の見直し

`src/native/mod.rs` の `RegAllocPlan`（28–32 行目）および `allocate_linear_scan_excluding`（213–481 行目、ならびに `x86_64.rs:3411` が呼ぶ `allocate_linear_scan`）を拡張し、関数内の各仮想レジスタの生存区間 `(start, end)`（`live_in` / `live_out` 反映済み）を計画に含めて `aarch64.rs` と `x86_64.rs` へ公開する。
`emit_ssa_func`（`aarch64.rs:3601-3653`、`x86_64.rs:3400-3455`）はこの生存区間に加え、`SsaInst::Copy` による別名伝播および `SsaInst::LoadField` / `SsaInst::LoadTag` / `SsaInst::StoreField` による内部参照の最終使用位置を統合したうえで、生存区間が重ならない `AllocCon { is_local: true }` スロット同士でスタックオフセットを再利用し、1 関数あたりの `frame_size` を縮小する。
あわせて `src/mcore.rs:9719` の `DIRECT_DEPTH_LIMIT` を一律 `512` から **`64`** へ引き下げ（[ADR 0014](0014-bounded-direct-recursion-with-trampoline-fallback.md) の閾値を上書き）、`tests/bounded_direct_recursion_adr0014.rs:13` の定数も `64` へ更新する。これにより、フレームが大きいパーサー規則群が相互再帰しても浅い段数で確実に CPS トランポリンへ切り替わる。

### 4. `Data.ByteString.Builder` の非再帰かつ反復的なチャンク表現への置換

`languages/haskell/lib/Data/ByteString/Builder.hs` の差リスト表現を廃止し、非再帰的に長さを集計して単一バッファへ反復コピーするチャンク木構造へ置き換える。
`toLazyByteString` は明示的なワークリスト `[Builder]` を用いた末尾再帰ループで合計バイト数を計算し、1 回の `S.unsafeCreate total` 内で同じく末尾再帰ループによって各要素（単一バイト、ビッグエンディアン整数、`ByteString` チャンク）を順番に書き込む。
これにより `S.toBytes`、`Prelude.(++)`、`Prelude.foldr`、および `reverse [0 .. n - 1]` を完全に除去し、10,000 個以上の `<>` 連結でもコールスタックを定数段数に保つ。
あわせて `docs/specifications.md`（193 行目）の `Builder` の記述を差分リストからチャンク木表現へ更新する。

## 実装しないこと

- WebAssembly バックエンド（`src/wasm.rs`、`src/component.rs`）のコード生成および `TailCallMode` の変更は行わない。
- `tett23/emet` 側のワーカースレッドスタック拡張や、`tett23/peg-hs` 側の文法書き換えによる回避は本 ADR に含めない。
- `SsaTerm::TailCall` で引数がレジスタ上限を超える場合（AArch64 で 9 引数以上、x86_64 で 7 引数以上）の呼び出し元スタック引数領域のインプレース書き換えは行わず、既存どおり `lower_trampolines` のトランポリン経路に委ねる。
- `Data.ByteString.Internal.copyBytes` や `Prelude` の既存リスト関数全体の C プリミティブ化は本 ADR の必須範囲に含めない（`Builder.hs` 内でバイトコピーを末尾再帰化する場合は `IO` の末尾適用最適化と組み合わせて安全化する）。

## 型とデータ構造

`languages/haskell/lib/Data/ByteString/Builder.hs` の `Builder` 型を次の代数的データ型へ変更する。

```haskell
data Builder
  = BEmpty
  | BByte Int
  | BWord16BE Int
  | BWord32BE Int
  | BWord64BE Int
  | BBytes S.ByteString
  | BAppend Builder Builder
```

`instance Semigroup Builder` では、片側が `BEmpty` のときは他方をそのまま返し、それ以外は `BAppend a b` を構築する。`instance Monoid Builder` では `mempty = BEmpty` と定義する。
各構成関数は次のとおり実装する。

```haskell
byteString :: S.ByteString -> Builder
byteString b = if S.length b == 0 then BEmpty else BBytes b

word8 :: Word8 -> Builder
word8 w = BByte (w .&. 255)

word16BE :: Word16 -> Builder
word16BE = BWord16BE

word32BE :: Word32 -> Builder
word32BE = BWord32BE

word64BE :: Word64 -> Builder
word64BE = BWord64BE
```

`toLazyByteString :: Builder -> L.ByteString` は明示的スタック `[Builder]` を取る末尾再帰関数 `calcLen :: Int -> [Builder] -> Int` で全チャンクの合計長 `total` を求めた後、`S.unsafeCreate total (\buf -> writeChunks buf 0 [b])` で末尾再帰関数 `writeChunks :: S.ByteString -> Int -> [Builder] -> IO ()` を実行する。
`BAppend x y` に遭遇したときはスタックの先頭を `x : y : rest` に展開し、コールスタックを深くせず左から順に走査する。
`BWord16BE`、`BWord32BE`、および `BWord64BE` は `reverse [0 .. n - 1]` と `foldr` を使わず、`writeBE :: S.ByteString -> Int -> Int -> Int -> IO ()`（残りバイト数 `k` を減算する末尾再帰）または固定オフセットの `pokeByte` でビッグエンディアン順に書き込む。

## 不変条件

- I1: 任意の入力段数 `N`（`N >= 0`）について、`App` および `CallClosure` の末尾位置呼び出し（直接自己末尾再帰、相互末尾再帰、および 1 引数以上の末尾クロージャ適用）と多段サンク強制をネイティブコード（AArch64 および x86_64）へコンパイルして実行したとき、最大コールスタック消費量 `S(N)` は `N` に依存しない定数上限（`|S(N) - S(1)| <= 1` フレーム）にとどまり、スタックオーバーフローを起こさない。
- I2: `Data.ByteString.Builder` で `word8`、`word16BE`、`word32BE`、`word64BE`、および `byteString` を `<>` で 10,000 個以上左結合または右結合で連結し `toLazyByteString` を実行したとき、スタックオーバーフローを起こさず仕様どおりのビッグエンディアン連結バイト列を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 深さ 0 / 1 / 100,000 の自己および相互末尾再帰 | 正常終了しコールスタック増加が定数範囲 | I1 |
| 深さ 100,000 の末尾 `CallClosure` 適用連鎖 | 正常終了しスタックオーバーフローしない | I1 |
| 10,000 段の連鎖サンクへの `__mimoid_force` | 定数スタックで全段 `EVALUATED` となり WHNF を返す | I1 |
| 空 `mempty` / 単一 `word8` の `toLazyByteString` | 長さ 0 および 1 バイトの `L.ByteString` を返す | I2 |
| 10,001 個の `word8`、`byteString`、および `word32BE` の左結合および右結合 `<>` | スタックオーバーフローせず期待バイト列と一致する | I2 |
| `Emet.mcor`（`peghs_parse_cbor_cst`）による大規模 `.emet` フィクスチャ解析 | 標準 8 MiB スレッドスタックで `SIGABRT` なく完了する | I1, I2 |

## 受けいれ条件

- A1: リポジトリルートの `cargo test --locked --all-targets`（AArch64 および x86_64 ネイティブバックエンドの単体と結合テストを含む）および独立ワークスペース `languages/haskell` の `cargo test --locked --all-targets`（`mimoid-hs` の E2E テストを含む）がすべて通過する。
- A2: `tett23/emet` の `peghs_parse_cbor_cst` 組み込みパーサー経路を標準 8 MiB スレッドスタックで全フィクスチャおよび `stdlib/*.emet` に対して実行し、`SIGABRT` スタックオーバーフローが 0 件となる。

## テスト設計

- `tests/bounded_native_stack_adr0101.rs` に、100,000 回の末尾 `App` 連鎖、100,000 回の末尾 `CallClosure` 連鎖、および 10,000 段の連鎖サンク強制（再強制での偽サイクル誤検出がないことを含む）をネイティブ実行ファイルとして実行し、終了コードとスタック安全性を検証する `adr0101_i1_native_tail_calls_and_force_bounded_stack` を追加する。
- 同 `tests/bounded_native_stack_adr0101.rs` に、生存区間が重ならない複数の `AllocCon { is_local: true }` スロットが同一オフセットを再利用して `frame_size` が縮小すること、および `rewrite_non_tail_recursion` の `__direct` ラッパーが `DIRECT_DEPTH_LIMIT = 64` を使うことを検証する `adr0101_i1_local_alloc_slot_reuse_and_direct_depth_limit` を追加する。
- `languages/haskell/tests/e2e.rs` に、`Data.ByteString.Builder` を用いて 10,001 個以上のチャンクを左結合および右結合で連結し `toLazyByteString` の結果長と先頭と末尾バイトを検証する `adr0101_i2_bytestring_builder_ten_thousand_chunks` を追加する。
- `tett23/emet` との結合検証（A2）は、[tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md) の実装 worktree（`.worktrees/impl-adr-0071`）において `mimoid-hs` で再コンパイルした `Emet.mcor` を用いて `cargo test --features mimoid-parser --test adr0071 --locked` を実行し、`SIGABRT` なしで終了することを手で確認する。

## トレードオフ

`mark_tail_positions` とネイティブ末尾分岐の導入は、コールスタックを定数化する一方で、`TryCatch` や `Handle` の内側にある呼び出しを誤って末尾化すると例外捕捉やエフェクト捕捉の意味論を壊す危険がある。
そのため末尾位置の判定は例外ハンドラやメータリング境界を跨がない構文位置に厳格に限定し、境界を跨ぐ場合や引数数がレジスタ上限を超える場合は既存の `lower_trampolines` へフォールバックする構成とした。

また、`Builder` を差リストから `BAppend` 木へ変えると `toLazyByteString` 実行時に `Builder` ノードのヒープ確保は残るものの、リスト変換（`toBytes` / `fromBytes`）と再帰評価によるコールスタック消費が解消し、単一バッファへの直接書き込みによってヒープ割り当ても大幅に削減できる。

## 参考文献

- [tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- `tett23/peg-hs` `packages/peg-runtime/src/Peg/Runtime/Cbor.hs`（134–145、213–234、259–399、532–590 行目）
- [ADR 0004](0004-auto-trampoline-fallback.md)
- [ADR 0014](0014-bounded-direct-recursion-with-trampoline-fallback.md)
- [ADR 0049](0049-haskell-base-library-for-peg-runtime.md)
- [ADR 0092](0092-mssa-perceus-uniqueness-and-local-alloc.md)
- `mimoid` `languages/common/src/ir.rs`（215–221 行目 `app`、241–247 行目 `call_closure`）
- `mimoid` `languages/haskell/src/lower.rs`（524–539 行目 `runtime_funcs`、749–758 行目 `call_value`、762–789 行目 `call_known`）
- `mimoid` `src/frontend_ir.rs`（1194–1238 行目）
- `mimoid` `src/lib.rs`（816–870 行目 `compile_core_program_with_profile`）
- `mimoid` `src/mcore.rs`（355–391 行目 `optimize_core_program_profiled`、9719–9899 行目 `rewrite_non_tail_recursion`、10253–10348 行目 `has_non_tail_recursive_call`）
- `mimoid` `src/mssa.rs`（805–1047 行目 `lower_tail_expr`、4392–4974 行目 `lower_trampolines`、6338–6370 行目 `insert_uniform_boxing`）
- `mimoid` `src/native/mod.rs`（28–32 行目 `RegAllocPlan`、213–481 行目 `allocate_linear_scan_excluding`）
- `mimoid` `src/native/aarch64.rs`（1380–1546 行目 `__mimoid_force`、3014–3076 行目、3601–3653 行目、5087–5118 行目）
- `mimoid` `src/native/x86_64.rs`（1355–1520 行目 `__mimoid_force`、3086–3146 行目、3400–3455 行目、4963–4995 行目）
- `mimoid` `languages/haskell/lib/Data/ByteString/Builder.hs`（18–45 行目）
- `mimoid` `languages/haskell/lib/Data/ByteString/Internal.hs`（42–58 行目）
- `mimoid` `languages/haskell/lib/Prelude.hs`（70–72、111–113 行目）
- `mimoid` `docs/specifications.md`（193 行目）
