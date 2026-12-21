# ADR 0032: CPS トランポリン継続表現と引数パックの統合による確保回数とコードサイズ削減

Status: accepted

## 文脈

[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) によって Native `__mimoid_dispatch` が $O(1)$ ジャンプテーブル化され、Wasm 側にもフリーリストが導入された後も、非末尾再帰ワークロード `non_tail(50000)` のボトルネックは解決していない。
最新の実測調査（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）では、`non_tail` 実行時の ARM64 サンプルのうち確保解放処理が合計 `1,086 / 1,140`（表示計の `95.3%`、`197,957` 回の `calloc`）を占め、生成コードサイズ面でも CPS トランポリン関数群（`__cps` または `__tramp_` を含む `29` 関数）が ARM64 `.text` の `56.3%`（`7,484` B）および `mSSA` 全命令の `61.7%`（`379 / 614`）を占有していた。

本 ADR は、非末尾再帰と高階継続で重複しているトランポリン引数の多重ヒープ包装（`__TrampEnv`、`TAG_TRAMP_PACK`、`{callee}__tramp_thunk`、および `TAG_TRAMP_MORE`）を単一表現へ統合し、1 ステップあたりのヒープ確保回数と補助関数数を抜本的に削減する方針と不変条件を定める。

## 調査した事項

現行コードベース（`main` `d3ac8e3`）の `mcore::rewrite_non_tail_recursion` と `mssa::lower_trampolines` を調査し、以下の 3 点を一次事実として確認した。

1. **継続フレーム生成側の二重確保（[src/mcore.rs](../../src/mcore.rs#L9805-L9840)）**: `rewrite_non_tail_recursion` は捕捉変数が 2 つ以上ある継続クロージャを生成する際、先に `CoreExpr::MakeCon` で `__TrampEnv` コンストラクタ（`captures` 全フィールドを格納）を確保したうえで、その 1 ポインタだけを捕捉する `CoreExpr::Closure`（`MakeClosure`）をもう 1 回確保している。継続関数側では起動時に `Case` で `__TrampEnv` を毎回解体している。
2. **トランポリンバウンス側の三重確保と関数膨張（[src/mssa.rs](../../src/mssa.rs#L2960-L3038)、[src/mssa.rs](../../src/mssa.rs#L3090-L3155)）**: `lower_trampolines` は、既知関数への末尾呼び出し `SsaTerm::TailCall`（`2960-2978` 行）およびクロージャ適用 `SsaTerm::TailApplyClosure`（`3007-3032` 行）の 1 ステップごとに、まず引数群を詰める `AllocCon { tag: TAG_TRAMP_PACK }`、次にそれを捕捉する `MakeClosure`（`{callee}__tramp_thunk` または `__tramp_apply_step_{arity}`）、さらにそのクロージャ 1 個を包む `AllocCon { tag: TAG_TRAMP_MORE }` の計 `3` 回の連続確保を発行している。`workloads.json` 全体では `FrontendCoreModule` の `20` 関数が `mCore` で `35` 関数になり、その後の `mSSA` で `{callee}__tramp_step` と `{callee}__tramp_thunk` が生成されて `51` 関数へ増加していた。
3. **`non_tail(50000)` で約 `198,000` 回確保される内訳（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）**: 直接再帰上限 `512` を超えた `49,488` 段の往復では、往路と復路それぞれのステップで上記の継続クロージャ生成（`1` 回以上）とバウンス遷移（`3` 回）が実行され、1 段あたり約 `4` 回（計 `197,957` 回）の確保が発生している。

## 実装すること

### 1. `__TrampEnv` の廃止と複数キャプチャ直接保持（[src/mcore.rs](../../src/mcore.rs#L9805-L9840)）

- `MakeClosure` 自体が可変長の複数 `captures` をヒープ上のクロージャオブジェクトに直接保持できる既存表現（[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、および [src/native/](../../src/native) が既にサポートしている複数キャプチャクロージャ）をそのまま利用し、`captures >= 2` 時の仲介コンストラクタ `__TrampEnv` の確保と起動時 `Case` アンパックを廃止する。
- これにより、継続クロージャ生成 1 回あたりの確保を `2` 回（`__TrampEnv` と `Closure`）から `1` 回（複数キャプチャ付き `Closure`）へ減らす。

### 2. `TAG_TRAMP_PACK` と `{callee}__tramp_thunk` の廃止および単一バウンスクロージャへの統合（[src/mssa.rs](../../src/mssa.rs)、[src/wasm.rs](../../src/wasm.rs)、[src/native/](../../src/native)）

- `lower_trampolines` の `TailCall` と `TailApplyClosure` の双方において、仲介セル `TAG_TRAMP_PACK`、ラッパ関数 `{callee}__tramp_thunk`、および外側セル `TAG_TRAMP_MORE` の `AllocCon` を廃止し、新設する単一命令 `SsaInst::MakeBounceClosure { dst, func, captures }` と専用実行命令 `SsaInst::ApplyBounce { dst, bounce }` へ統合する。
- `MakeBounceClosure` 自体は既存のクロージャと同一のヒープ表現形式（`rc`、`tag`、`cap_count`、`total_arity`、`fn_id`、`step_fn_id`、および `captures` 配列）で直接引数を捕捉しつつ、ヘッダ `tag` だけを通常クロージャの `TAG_CLOSURE` ではなく `TAG_TRAMP_MORE` に設定して `1` 回だけヒープ確保する（通常の戻り値としての `TAG_CLOSURE` は `TAG_TRAMP_DONE` に包まれるためタグ衝突は起きない）。
- `MakeBounceClosure` の対象関数と捕捉配列は次のように一意に定める。`TailCall { func: callee, args }` では `func` を `{callee}__tramp_step` とし `captures` に `args` 全件を格納する。また `TailApplyClosure { closure, args }` では `func` を捕捉済み引数展開版のステップ実行関数 `__tramp_apply_step_{arity}`（引数として `closure` と `args` の計 `1 + arity` 個を受け取る）とし、`captures` に `[closure, args...]` を格納する。
- 既存の一般 `emit_closure_adapter`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L2936-L2948) 等）は最後の引数を `apply(clo, arg)` の第 2 引数で上書きする規約である。そのためトランポリンドライバ（`bb1` と `bb2`、[src/mssa.rs](../../src/mssa.rs#L3090-L3143)）では通常の `ApplyClosure` ではなく新設の `ApplyBounce { dst, bounce }` を使い、`LoadTag == TAG_TRAMP_MORE` のとき `bounce` に捕捉された `cap_count` 個の引数を末尾上書きせずに全件展開して対象ステップ関数を呼び出し、その後 `bounce` を `Drop` して次ステップへ遷移する。この統合により、1 ステップ遷移あたりのヒープ確保を `3` 回から `1` 回へ削減し、かつ `{callee}__tramp_thunk` 関数群の生成自体を無くす。

### 3. Perceus 参照カウントおよび燃料と例外境界との整合維持（[src/mssa.rs](../../src/mssa.rs)、[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs)）

- 単一バウンスクロージャおよび複数キャプチャクロージャに対して、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) の `ptr_mask` と [ADR 0013](0013-aarch64-obj-trampoline-perceus-crash-fix.md) の所有権解放規則および `__mimoid_drop` での `TAG_TRAMP_MORE` の捕捉ポインタ解放規則が漏れなく適用され、解放漏れと二重解放が起きないことを保証する。
- [ADR 0018](0018-host-effects-metering-and-embed-abi.md) の燃料計量（`MeteringMode::Exact` と `MeteringMode::Aggregated`）および [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) の例外ハンドラ付きトランポリン遷移（`has_exceptions` 経路）ともそのまま動作するようドライバループ境界を維持する。

## 実装しないこと

- 専用の連続確保領域（継続専用セグメントやスタックチェイニング）への全面移行（標準のヒープ確保と Perceus `Drop` モデルを維持し、まず構造的な多重割り当ての除去に集中する）。
- 直接再帰制限 `512` の一律撤廃（スタック溢れ防止のため有界深さ直接再帰 [ADR 0014](0014-bounded-direct-recursion-with-trampoline-fallback.md) は維持する）。

## 不変条件

- I1: キャプチャ数 `0`、`1`、`2`、および多数（`8` 個以上）の継続を含む非末尾再帰関数および相互末尾再帰関数が、従来と完全に同じ計算結果を返し、CPS トランポリン経由（深さ `50,000` 段以上）でもスタックオーバーフローを起こさない。
- I2: 同一入力 `non_tail(50000)` に対し、Native 側のヒープ確保総数（`allocs`）がベースラインの `197,957` 回から `50%` 以下（`<= 98,978` 回）へ減少し、かつ `free_count` とピーク生存メモリが増加せず正常回収（リークや二重解放ゼロ）される。
- I3: `workloads.json` において生成される `__TrampEnv` 定義数と `{callee}__tramp_thunk` 関数数が `0` になり、`mSSA` の総関数数がベースライン `51` から `47` 以下（4 つの `__tramp_thunk` 分の削減）かつ ARM64 `.text` の CPS トランポリン群バイト数がベースライン `7,484` B 未満になる。
- I4: `has_exceptions` 有効モジュール、ホスト燃料計量有効モジュール（`MeteringMode::Exact` および `MeteringMode::Aggregated`）、Wasm アロケータのクッキー検査（[src/wasm.rs](../../src/wasm.rs#L797) の `alloc_cookie` が有効になる `RefNew` または `Force` 併用例）、および `--emit obj` 出力を含む既存のトランポリン回帰テストがすべてパスする。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| キャプチャ数 `0`、`1`、`2`、および `8` の非末尾再帰と相互再帰（深さ `50,000`） | 正しい整数と ADT 構造を返し、`mCore` に `__TrampEnv` を含まず、`mSSA` に `__tramp_thunk` を含まない | I1, I3 |
| `workloads.json` の `non_tail(50000)` を Native と Wasm で実行 | Native `allocs <= 98,978`、`mSSA` 関数数 `<= 47`、リークおよびクラッシュなし | I2, I3 |
| アルジェブライックエフェクト、例外ハンドラ、または `MeteringMode::Exact` と `Aggregated` 付き深層非末尾再帰 | 燃料枯渇トラップおよび例外捕捉が従来どおり機能し、メモリ破壊が起きない | I1, I4 |
| `RefNew` または `Force` を併用して `alloc_cookie` 検査が有効になるモジュールや `--no-opt` での `non_tail` 実行 | 解放時の重複解放やクッキー破壊エラーが一切起きない | I2, I4 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` の対象テストすべてがパスする（特に [ADR 0004](0004-auto-trampoline-fallback.md)、[ADR 0013](0013-aarch64-obj-trampoline-perceus-crash-fix.md)、[ADR 0014](0014-bounded-direct-recursion-with-trampoline-fallback.md)、[ADR 0018](0018-host-effects-metering-and-embed-abi.md)、および [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) の各統合テストに退行がない）。
- A2: 新設テスト `tests/cps_trampoline_consolidation_adr0032.rs` が I1 から I4 を自動検証する。
- A3: `sh scripts/run-benchmarks.sh` およびサイズ集計で、`non_tail` の確保回数、実行時間、および ARM64 `.text` の CPS トランポリン占有サイズがベースライン（`197,957` 回、`2.1270` ms と `1.5093` ms、`7,484` B）から改善したことを手動確認する。

## テスト設計

- 統合テスト `tests/cps_trampoline_consolidation_adr0032.rs` を先に失敗する形で書いてから実装する。テスト名は以下とする。
  - `adr0032_i1_multi_capture_continuations_preserve_deep_recursion_results`
  - `adr0032_i2_i3_consolidated_trampoline_cuts_allocs_and_thunk_functions`
  - `adr0032_i4_exceptions_and_fuel_metering_work_with_consolidated_frames`
- 手動確認（A3）: 実装後に `sh scripts/run-benchmarks.sh` と `nm -n` を実行し、`non_tail` の `allocs`、実行時間、および CPS トランポリン関数数とバイト数の減少を記録する。

## トレードオフ

- `MakeClosure` と `MakeBounceClosure` に複数キャプチャを直接載せることで継続とステップ遷移ごとの仲介セルは消えるが、クロージャ自身の捕捉配列に非スカラー値が含まれる場合の `ptr_mask` と `Drop` 再帰解放（[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) のトレードオフ節で触れられたクロージャ内キャプチャの扱い）を、少なくともバウンスセル解放時に整合させる設計が必要となる。
- しかし、CPS 環境クロージャとバウンスクロージャの所有権は単一ショット消費として追跡できるため、Perceus の通常 `Drop` 規則へ安全に載せることができ、確保回数半減以上の効果を得られる。

## 参考文献

- [ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)
- [ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換](0004-auto-trampoline-fallback.md)
- [ADR 0009: 循環 LetThunk、テール保持 FBIP 再利用、および Perceus 参照カウント解放](0009-cyclic-letthunk-and-perceus-drop.md)
- [ADR 0013: ネイティブ `--emit obj` 出力における CPS トランポリンと Perceus の実行時整合性修正](0013-aarch64-obj-trampoline-perceus-crash-fix.md)
- [ADR 0014: 有界深さ直接再帰と自動 CPS トランポリンフォールバックの併用](0014-bounded-direct-recursion-with-trampoline-fallback.md)
- [ADR 0018: 外部ホストエフェクト境界、決定論的燃料計量、ライブラリ組み込み ABI、および多倍長整数と有理数の接続方針](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0021: 可変セル・配列・バイト配列・反復ループおよび同期例外](0021-mutable-arrays-loops-and-exceptions.md)
