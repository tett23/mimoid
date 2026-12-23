# ADR 0158: ネイティブ `__mimoid_thunk_id` による子サンク返却前の参照カウント増加

Status: superseded [{"part":"`__mimoid_dup` と `__mimoid_drop` が `rc <= 0` のセルに何もしないという前提","by":["docs/adr/0209-reclaim-cyclic-lazy-values.md"],"kind":"replace"}]

## 文脈

[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md) では、Wasm バックエンドのシングルスレッド版 `build_rt_force` に反復 `pending_head` ループとエラー時のロールバック機構が導入された。
この際、Wasm 側の恒等サンク関数 `build_rt_thunk_id`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1151-1173`）には、捕捉スロット 0 に預けた子サンクを返す前に `dup_fn` を呼ぶ処理が組み込まれている。

これに対し、ネイティブバックエンド（`aarch64.rs` と `x86_64.rs`）で同じロールバック経路を担う `__mimoid_thunk_id` には、返却前の `__mimoid_dup` 呼び出しが欠落している。
`__mimoid_force` はサンク評価関数の返り値を受け取った直後にそのサンクの捕捉スロットを `__mimoid_drop` するため、`__mimoid_thunk_id` が参照カウントを増やさずに子サンクを返すと、子サンクの参照カウントが 0 になる。

ライブラリモード（`!as_exe`、すなわち `EmitKind::StaticLib` や macOS の `EmitKind::SharedLib`）では、参照カウントが 0 に達した時点で `__mimoid_drop` が子サンクを即座にフリーリストまたはアロケータへ解放する。
その結果、直後の `TAG_THUNK` 検査や再強制が解放済みメモリを読む Use-After-Free と二重解放を引き起こし、フリーリストを破壊する。
一方、実行形式モード（`as_exe == true`）ではセル解放が走らないためこの不具合が覆い隠されており、既存のネイティブテスト群にも `unwind_error_pending` と `__mimoid_thunk_id` を通過するテストが存在しない。

そこで本 ADR（ベースコミット `c5ebc2cf3b55b995f41cc0879801c078f1d4a6db`）は、`aarch64.rs` と `x86_64.rs` の `__mimoid_thunk_id` へ適切なスタックフレーム管理と `__mimoid_dup` 呼び出しを追加し、ライブラリモードでの再強制と解放のバランスを検証する回帰テストの追加を定める。

## 調査した事項

`tett23/mimoid` `c5ebc2cf3b55b995f41cc0879801c078f1d4a6db` の `crates/mimoid-native/src/`、`crates/mimoid-wasm/src/wasm/`、およびテスト群を調査した事実は次のとおりである。

### 1. ネイティブ `__mimoid_thunk_id` の実装とフレーム欠如

`crates/mimoid-native/src/aarch64.rs:2134-2141` の `__mimoid_thunk_id` は、引数のサンクポインタ `x0` からオフセット `+24`（捕捉スロット 0）を読み出すだけで即座に復帰する。
リンクレジスタ `x30` とフレームポインタ `x29` の退避も、返却値への `__mimoid_dup` 呼び出しも持たない。

```rust
// crates/mimoid-native/src/aarch64.rs:2134-2141
symbols.push(NativeSymbol {
    name: "__mimoid_thunk_id".to_owned(),
    offset: asm.pos(),
    is_global: false,
});
asm.ldr_base(0, 0, 24);
asm.ret();
```

`crates/mimoid-native/src/x86_64.rs:2233-2241` の `__mimoid_thunk_id` も同様に、`RAX` へ `[RDI + 24]` を読み出すだけで `__mimoid_dup` を呼ばない。
`rt_enter(is_win)` と `rt_ret(is_win)`（`x86_64.rs:602-619`）はあるが、`rt_prologue` と `epilogue` が無いため外部関数呼び出し用のフレームと Win64 シャドウ領域も確保していない。

```rust
// crates/mimoid-native/src/x86_64.rs:2233-2241
symbols.push(NativeSymbol {
    name: "__mimoid_thunk_id".to_owned(),
    offset: asm.pos(),
    is_global: false,
});
asm.rt_enter(is_win);
asm.load_m64(RAX, RDI, 24);
asm.rt_ret(is_win);
```

一方、`__mimoid_dup` 自体は双方のアーキテクチャで非ポインタ入力と境界値をすでに保護している。
`aarch64.rs:1478-1510` および `x86_64.rs:1526-1559` の `__mimoid_dup` は、値が `<= 0xFFF` である場合、下位 3 ビット `(val & 7) != 0` のタグ付き即値である場合、参照カウントが `<= 0` である場合、および `i32::MAX`（不滅セル）である場合に何もせず復帰する。

### 2. シングルスレッド `__mimoid_force` のロールバックと RC 破綻の経路

シングルスレッド版 `__mimoid_force`（`aarch64.rs:2366-2532`、`x86_64.rs:2438-2626`）で、親サンク `A`（`result_traced = 1`）が子サンク `B` を返し、`B` の強制中に例外または `StructuredError` モードのメータリングエラーが発生したときの参照カウント遷移は次のとおりである。

1. 1 回目の強制では、`A` が通常評価（`aarch64.rs:2407-2414`、`x86_64.rs:2478-2488`）で `B`（`rc = 1`）を返し、`A` の元々の捕捉要素が解放されて `A.meta` の `cap_count` が `0` になる（`aarch64.rs:2428-2454`、`x86_64.rs:2504-2541`）。
2. `B` が `TAG_THUNK` であるため、`A` は `pending_head` に積まれ、ループは次の反復で `cur = B` を評価する（`aarch64.rs:2457-2471`、`x86_64.rs:2544-2561`）。
3. `B` の評価が例外またはメータリングエラーを起こすと、`unwind_error_cur` が `B` の状態を `THUNK_STATE_UNFORCED` へ戻し、`unwind_error_pending` が `A` を `pending_head` から外す（`aarch64.rs:2506-2521`、`x86_64.rs:2601-2620`）。
4. `unwind_error_pending` は `[A + 24] = B`、`[A + 16] = __mimoid_thunk_id`、`[A + 12] = 0x8000_0001`（`result_traced = 1`、`cap_count = 1`）、`[A + 8] = THUNK_STATE_UNFORCED` を書き込み、この時点で `B` の唯一の所有者は `A` の捕捉スロット 0 である（`B.rc == 1`）。
5. 例外捕捉後に `A` を 2 回目に強制すると、`eval_cur` が `__mimoid_thunk_id(A)` を直接呼び出し、`B`（`rc = 1` のまま）が返る。
6. 直後の捕捉解放ループ（`aarch64.rs:2428-2450`、`x86_64.rs:2504-2533`）が `[A + 24]` の `B` に対して `__mimoid_drop` を呼ぶため、`B.rc` が `1` から `0` へ減少し、返却されたはずの `B` が所有権を失う。

この先の挙動は `!as_exe` と `as_exe` の切り替え（`crates/mimoid-native/src/lib.rs:1302,1310,1333,1371,1401`）によって大きく異なる。
`EmitKind::StaticLib`（全ターゲット）および `EmitKind::SharedLib`（Darwin）では `as_exe == false` となるため、`__mimoid_drop`（`aarch64.rs:1548-1600,1741-1790`、`x86_64.rs:1598-1651,1807-1930`）が `B` の捕捉要素を解放したうえで `B` 自体をフリーリスト、`munmap`、または `free` へ返却する。
その結果、直後の `TAG_THUNK` 判定（`aarch64.rs:2463`、`x86_64.rs:2551`）が解放済みセルの `[B + 4]`（フリーリスト挿入で `next` ポインタに上書き済みの場合がある）を読み取る Use-After-Free となる。
さらに、この後に別の領域確保で `B` が再利用されるか、解放済みの `B` が再度ドロップされると、二重解放とフリーリスト破壊が起きる。

これに対し、`EmitKind::Exe`（`as_exe == true`）では `__mimoid_drop` が `B.rc` を `0` に減らした後に `if !as_exe` ブロックへ入らずセルを解放しない（`aarch64.rs:1536-1548`、`x86_64.rs:1587-1598`）。
以降の `__mimoid_dup` と `__mimoid_drop` は `rc <= 0` をスキップするため解放時クラッシュは覆い隠されるが、`B.rc == 0` の不整合自体は残存し、成功値としてキャッシュされた後の `result_traced` による `__mimoid_dup` までも無効化される。

### 3. Wasm `build_rt_thunk_id` との対比とテストの空白

Wasm バックエンドの `build_rt_thunk_id`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1151-1173`）には、`[ptr + 24]` をローカル変数 1 へ退避したうえで `call dup_fn` を実行してからローカル変数 1 を返す実装がすでにある。
同関数のコメント（1153–1154 行目）は、`build_rt_force` が復帰後に捕捉スロットをドロップするため所有参照を保持する目的で `dup_fn` を呼ぶと明記している。

一方、ネイティブ側のテストを `rg -n "unwind_error|thunk_id|force_unwind" crates/mimoid-native/ tests/` で検索したところ、テストファイルからのヒットは 0 件であった。
既存の例外ロールバックテストである `crates/mimoid-native/tests/adr0145.rs:480-550`（`adr0145_i3_multithread_single_cell_thunk_race`）は、単一サンクの例外ロールバックを `EmitKind::Exe` のみで検証しているため、`pending_head` 巻き戻しと `__mimoid_thunk_id` も `!as_exe` のフリーリスト解放も一切通過していない。

## 実装すること

### 1. `aarch64.rs` の `__mimoid_thunk_id` 修正

`crates/mimoid-native/src/aarch64.rs:2134-2141` の `__mimoid_thunk_id` を、呼び出し元フレームを保存して `__mimoid_dup` を呼ぶ実装へ変更する。
実装は次の手順に従い、`force_ret_dup`（`aarch64.rs:2537-2545`）と同じフレーム規約を用いる。

1. `asm.stp_fp_lr_pre()` と `asm.sub_sp_imm(16)` で 16 バイト境界に整列したフレームを確保する。
2. `asm.ldr_base(0, 0, 24)` で捕捉スロット 0 の値（子サンク）を `x0` へ読み込み、`asm.str_sp_off(0, 0)` でスタックへ退避する。
3. `asm.bl_sym("__mimoid_dup")` を呼び出して子サンクの参照カウントを増やす（即値 `<= 0xFFF` とタグ付き値 `(val & 7) != 0` の除外は `__mimoid_dup` 側で行う）。
4. `asm.ldr_sp_off(0, 0)` で退避した値を `x0` へ戻し、`asm.add_sp_imm(16)`、`asm.ldp_fp_lr_post()`、および `asm.ret()` で復帰する。

### 2. `x86_64.rs` の `__mimoid_thunk_id` 修正

`crates/mimoid-native/src/x86_64.rs:2233-2241` の `__mimoid_thunk_id` を、SysV AMD64 と Win64 の双方の ABI を保ったまま `__mimoid_dup` を呼ぶ実装へ変更する。
実装は次の手順に従う。

1. `asm.rt_enter(is_win)` で Win64 の第 1 引数 `RCX` を `RDI` へ移し、`RDI` と `RSI` を保存する。
2. `asm.rt_prologue(16, is_win)` でローカル領域（Win64 では加えて 32 バイトのシャドウ領域）と 16 バイトスタック整列を確保する。
3. `asm.load_m64(RDI, RDI, 24)` で `[thunk_ptr + 24]` を `RDI` へ読み込み、`asm.store_m64(RBP, -8, RDI)` でスタックへ退避する。
4. `asm.rt_call_sym("__mimoid_dup", is_win)` を呼び出して参照カウントを増やす（即値とタグ付き値の除外は `__mimoid_dup` 側で行う）。
5. `asm.load_m64(RAX, RBP, -8)` で退避した値を返り値レジスタ `RAX` へ戻し、`asm.epilogue()` と `asm.rt_ret(is_win)` で復帰する。

### 3. 回帰テストの追加

`crates/mimoid-native/tests/adr0158.rs` を新規作成し、`#[ignore]` を付けずに次の 3 件のテストを追加する。
`adr0158_i1_i2_native_thunk_id_dups_child_on_reforce` と `adr0158_i3_native_thunk_id_handles_success_after_caught_error` は `EmitKind::StaticLib`（`!as_exe`、Perceus RC とフリーリストまたは `free` による解放経路が有効なライブラリモード）を C テストハーネスとリンクして実行し、対象ターゲットを `aarch64`（macOS と Linux CI）および `x86_64`（Linux と Windows CI）と整合させる。

- `adr0158_i1_i2_native_thunk_id_dups_child_on_reforce`: `A -> B` のサンク連鎖（`B` が常に例外を投げる）を作成し、初回強制で例外捕捉（`SsaInst::ExcTake`）した後、同じ `A` を複数回再強制して毎回同一の例外値が返ること、途中で Use-After-Free やフリーリスト破壊が起きないこと、および `A` の解放後に `__mimoid_heap_in_use() == 0` であることを検証する。
- `adr0158_i3_native_thunk_id_handles_success_after_caught_error`: 可変参照（`PrimOp::RefNew`、`RefGet`、`RefSet`）で制御した条件付き失敗サンク `B` を含む `A -> B` 連鎖を作成し、1 回目の強制で例外捕捉した後にフラグを切り替えて 2 回目に強制すると期待値 `V`（ヒープ確保されたコンストラクタセル）を返し、3 回目の強制でもキャッシュから同一値 `V` を返し、全参照解放後に `__mimoid_heap_in_use() == 0` であることを検証する。
- `adr0158_i4_a3_native_thunk_id_abi_and_immediate_guard`: `aarch64` と `x86_64`（SysV および Win64）向けに生成した `__mimoid_thunk_id` のコード列、およびホスト実行での即値とタグ付き値（`0` と小整数）の返却がスタック整列と不揮発性レジスタ保存を満たすことを検証する。

## 実装しないこと

- マルチスレッドモード（`is_mt == true`）の `__mimoid_force`（`aarch64.rs:2163-2333`、`x86_64.rs:2264-2437`）は再帰呼び出しであり `unwind_error_pending` と `__mimoid_thunk_id` を使用しないため変更しない。
- Wasm バックエンドの `build_rt_thunk_id`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:1151-1173`）はすでに `dup_fn` を呼んでいるため変更しない。
- `check_bh` が `StructuredError` モードで `unwind_error_pending` へ分岐する処理（`aarch64.rs:2404`、`x86_64.rs:2475`）の循環検出意味論そのものは本 ADR の範囲外とし変更しない。
- 外部クレートへの依存は追加しない。

## 不変条件

- I1: ライブラリモード（`!as_exe`、`EmitKind::StaticLib`）かつシングルスレッドのネイティブ実行で、サンク連鎖 `A -> B` の強制中に例外または `StructuredError` モードのメータリングエラーにより `unwind_error_pending` でロールバックされた後、`A` を再強制しても子サンク `B` が Use-After-Free または二重解放を起こさず、フリーリストが破損しない。
- I2: ロールバック済みのサンク `A` を例外捕捉後に複数回再強制したとき、すべての再強制が初回と同じ例外値またはエラーを返し、`A` と返却値の解放後に `__mimoid_heap_in_use()` が `0` になる。
- I3: ロールバック済みのサンク連鎖 `A -> B` が再強制時にエラーを解消して値 `V` を返したとき、`A` は `V` をキャッシュして 3 回目以降の再強制でも `V` を返し、全所有参照の解放後に `__mimoid_heap_in_use()` が `0` になる。
- I4: `__mimoid_thunk_id` は `[thunk_ptr + 24]` の値が即値（`<= 0xFFF`）またはタグ付き値（`(val & 7) != 0`）であっても安全にそのまま返し、AArch64、x86_64 SysV、および x86_64 Win64 の呼び出し規約を満たす。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| ライブラリモード（`StaticLib`）で `A -> B`（`B` が例外送出）を強制して捕捉し、`A` を 2 回再強制して全参照を解放する | 3 回の強制すべてで同じ例外値を取得し、クラッシュせず `__mimoid_heap_in_use() == 0` となる | I1, I2 |
| ライブラリモードで `A -> B`（1 回目のみ失敗し 2 回目以降はヒープ値を返す）を強制して捕捉後、2 回目と 3 回目を強制して全参照を解放する | 2 回目と 3 回目の双方で同一のヒープ値 `V` を返し、`__mimoid_heap_in_use() == 0` となる | I1, I3 |
| `[thunk_ptr + 24]` にタグ付き即値または `0` が入った状態で `__mimoid_thunk_id` を呼ぶ | 元の値が破壊されず戻り値レジスタに返り、呼び出し元スタックと不揮発性レジスタが保存される | I4 |

## 受けいれ条件

- A1: `cargo test --locked -p mimoid-native --test adr0158` が `#[ignore]` なしで通過し、実行ホスト（`aarch64-apple-darwin`、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、および `x86_64-pc-windows-msvc` または `x86_64-pc-windows-gnu`）で C ハーネス経由の実行と `__mimoid_heap_in_use() == 0` が成功する。
- A2: `cargo test --locked --all-targets` が全プラットフォーム CI で退行なく通過する。
- A3: `aarch64.rs` と `x86_64.rs` の `__mimoid_thunk_id` がフレーム退避、16 バイトスタック整列、および Win64 シャドウ領域の規約を満たすことを、`adr0158_i4_a3_native_thunk_id_abi_and_immediate_guard` で確認できる。

## テスト設計

- `crates/mimoid-native/tests/adr0158.rs` に次のテストを配置する（`dotfiles ADR 0124` 命名規則）。
  - `adr0158_i1_i2_native_thunk_id_dups_child_on_reforce`: `SsaProgram` で `A -> B` サンク連鎖（`A` が捕捉値付きで `B` を返し、`B` が捕捉値を例外として送出する）を構築し、`EmitKind::StaticLib` でビルドしたライブラリを C ハーネスとリンクする。C 側からエントリ関数を呼び出して初回および複数回の再強制で同一例外が得られること、別のヒープ確保を挟んでもフリーリストが壊れないこと、および `__mimoid_heap_in_use() == 0` であることを検証する。
  - `adr0158_i3_native_thunk_id_handles_success_after_caught_error`: `PrimOp::RefNew` で状態フラグを持ち、1 回目の強制では例外を送出し、捕捉後にフラグを `RefSet` で更新して 2 回目の強制でヒープ割り当て値（コンストラクタセル）を返す `A -> B` 連鎖を構築する。`EmitKind::StaticLib` と C ハーネスで 1 回目の捕捉、2 回目の正常評価、3 回目のキャッシュ再利用（同一値返却）、および全ドロップ後の `__mimoid_heap_in_use() == 0` を検証する。
  - `adr0158_i4_a3_native_thunk_id_abi_and_immediate_guard`: `Aarch64AppleDarwin`、`X86_64UnknownLinuxGnu`、および `X86_64PcWindowsMsvc` 向けのオブジェクト生成で `__mimoid_thunk_id` のプロローグ、エピローグ、および `__mimoid_dup` 呼び出しを検査し、ホスト実行で `[thunk_ptr + 24]` の即値およびタグ付き値が安全に返ることを検証する。
  - 実行プラットフォームの対応は `aarch64`（macOS と Linux）および `x86_64`（Linux と Windows）を対象とし、クロスプラットフォームで実行できない環境（たとえばホスト上にないターゲット向けリンカ不在など）を避け、CI マトリクス上の各ホストターゲットで実際にコンパイルして実行されるようにする。

## トレードオフ

呼び出し元の `__mimoid_force`（`aarch64.rs:2428-2450`、`x86_64.rs:2504-2533`）側で「`direct_code_ptr == __mimoid_thunk_id` のときだけ捕捉スロット 0 のドロップを省く」分岐を足す案は、高速パスのサンク強制ループへ比較と分岐を増やし、Wasm 版（`runtime_emit.rs:1151-1173`）の設計とも食い違う。
本 ADR が採る `__mimoid_thunk_id` 側での `__mimoid_dup` 呼び出しは、エラー復旧後の再強制経路のみに最小の関数呼び出しコストを限定し、通常のサンク評価経路へ一切のオーバーヘッドを加えず、Wasm バックエンドの設計とも完全に一致する。

## 参考文献

- `tett23/mimoid` `c5ebc2cf3b55b995f41cc0879801c078f1d4a6db`:
  - `crates/mimoid-native/src/aarch64.rs:128-136,248-271,1478-1600,1741-1790,2134-2141,2366-2545`
  - `crates/mimoid-native/src/x86_64.rs:128-140,602-634,1526-1652,1807-1930,2233-2241,2438-2638`
  - `crates/mimoid-native/src/lib.rs:1302,1310,1333,1371,1401`
  - `crates/mimoid-native/tests/adr0145.rs:480-550`
  - `crates/mimoid-wasm/src/wasm/runtime_emit.rs:1151-1173`
- `tett23/mimoid` [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md)、[ADR 0157](0157-reduce-deep-thunk-force-stack-depth.md)
