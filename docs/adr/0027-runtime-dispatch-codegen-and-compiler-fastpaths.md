# ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化

Status: accepted

## 文脈

`mimoid` はこれまでの最適化パス群（[ADR 0007](0007-native-linear-scan-regalloc.md)、[ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、[ADR 0014](0014-bounded-direct-recursion-with-trampoline-fallback.md)、および [ADR 0015](0015-known-closure-and-constructor-unboxing.md)）により、浅い木構造再帰や静的既知クロージャの実行速度を大きく改善した。
しかし、Emet ワークロード全体のプロファイリングを実施した結果（[emet-and-mimoid-profiler-optimization-candidates.md](../research/emet-and-mimoid-profiler-optimization-candidates.md)）、実行時ランタイム、ネイティブ分岐コード生成、Wasm メモリ管理、および CLI コンパイル経路に顕著なボトルネックが残っていることが判明した。

本 ADR は、既存の言語意味論、外部バイナリ ABI（[ADR 0018](0018-host-effects-metering-and-embed-abi.md)）、可変と例外検査の安全契約（[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)）、およびライブラリ既定互換（`CompileOptions::default().emit_ir_dumps`）を崩さずに、プロファイラで特定した `mimoid` 側のボトルネックを解消する設計と不変条件を定める。

## 調査した事項

Apple Silicon ARM64（macOS 27.0）環境で `./scripts/run-benchmarks.sh`、macOS `/usr/bin/sample`、`otool -tvV`、`node --cpu-prof`、および `wasmtime --profile=guest` を実行し、次の一次事実を確認した。

1. **Native `__mimoid_dispatch` の線形探索（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L2909-L2923)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L3013-L3026)）**：`emit_closure_dispatch` は AArch64 と x86_64 の双方で `fn_id == 0 .. count - 1` を線形に比較・分岐しており、`non_tail(50000)` のネイティブ `sample` では `_mimoid_dispatch` 単体が `637` サンプル（約 47%）を占めた。また `ArmAsm`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L50-L466)）の `cmp_imm12`（330 行）は `imm12 & 0xFFF` で切り捨てる実装であり、現時点では `adr`、`br`、および `sub_imm12` 命令を持たない。
2. **AArch64 条件分岐と即値演算の冗長生成（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L3247-L3252)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L3565-L3596)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L4299-L4332)）**：`sum_loop(5000000)`（ARM64 で `8.2714` ms）の `otool -tvV` 逆アセンブリは、比較（3573–3596 行）で `cset` により汎用レジスタへ書き戻し、`CondBr`（4299–4332 行）で `cbz` と 2 つの `b` 命令を出力し、さらにプロローグ別ブロックでロードした `ConstInt`（`0` と `1`）をレジスタ経由で `sub` していた（ループ本体 8 命令と 3 分岐）。なお、`ValType::SmallInt` 演算（3460–3516 行の `is_exact` 経路）は `__mimoid_exact_arith` と `__mimoid_exact_cmp` を呼ぶ別経路である。
3. **Wasm バンプ専用アロケータと `memory.size` 反復（[src/wasm.rs](../../src/wasm.rs#L35-L427)、[src/wasm.rs](../../src/wasm.rs#L1046-L1315)、[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs#L238-L382)）**：`build_rt_alloc`（[wasm.rs](../../src/wasm.rs#L1046)）と `build_rt_alloc_checked`（[wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs#L238)）はフリーリストを持たず、`non_tail(50000)` で線形メモリが `35,586,048` B（35.59 MB）増加し、`wasmtime --profile=guest` で `wasm-function[0]`（`__mimoid_alloc`）が `50.0%` を占めた。また `alloc_cookie` 有効時は `[ptr - 8]` 全体へ `0x4D49_4D4F_0000_0001` を書き込んで一致比較しており、`DATA_BASE = 1024`（[wasm.rs](../../src/wasm.rs#L35)）は計量有効時に `SCRATCH_HOST_COST_ADDR`（[wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs#L9)）と共有されている。さらに `build_rt_rc_adjust`（[wasm.rs](../../src/wasm.rs#L1211-L1258)）は `$heap_ptr` 比較の直後にも毎回 `memory.size` を呼び出している。
4. **FBIP `DropReuse` の外部呼出し費用（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L3711-L3718)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L3912-L3919)、[src/wasm.rs](../../src/wasm.rs#L1128-L1190)）**：`list_fbip`（`sample` で `__mimoid_drop_reuse` が `447` サンプル・約 27%、`wasmtime` でも `29.4%`）および `tree_fbip`（`sample` で `159` サンプル）は、`rc == 1` が支配的な場面でも毎回外部関数呼び出しを経由している。
5. **CLI 既定オプションの無用な IR ダンプ生成（[src/lib.rs](../../src/lib.rs#L208-L222)、[src/main.rs](../../src/main.rs#L266-L270)）**：[src/main.rs](../../src/main.rs#L269) は `--dump-mcore` や `--dump-mssa` が未指定のときも `CompileOptions::default()` の `emit_ir_dumps: true` をそのまま使用しており、300 倍拡大 `workloads.json`（`5.9` MB）の `mimoid compile` では `compile_frontend_core`（`163 / 357` サンプル）の `72` サンプル（44.2%）が未出力の IR 文字列整形に費やされていた。

## 実装すること

### 1. CLI コンパイルでの不要 IR 文字列整形の抑止（[src/main.rs](../../src/main.rs)）

- [src/main.rs](../../src/main.rs) の `mimoid compile` において、`opts.emit_ir_dumps = dump_mcore || dump_mssa;` を設定し、ダンプ出力が要求されない通常 CLI 実行では `mcore_ir` および `mssa_ir` の文字列整形をスキップする。
- ライブラリ公開関数 `CompileOptions::default()`（[src/lib.rs](../../src/lib.rs#L219)）の `emit_ir_dumps: true` は既存統合テスト互換のため変更しない。

### 2. Native `__mimoid_dispatch` の $O(1)$ PC 相対ジャンプテーブル化（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）

- `ArmAsm` に `adr`、`br_reg`、および `sub_imm12` 命令エンコーダを追加する。`emit_closure_dispatch(asm, count)` はまず `count` が `0..=4095` のとき `cmp_imm12`、それ以上のときは `mov_imm64 + cmp_reg` で `fn_id >= count` を検査して範囲外なら `0` を返す。有効な場合は引数を詰め替えたうえで `.text` 末尾の 4 バイト単位ジャンプテーブル（各スロットは内部 `B26` 分岐 `b __mimoid_adapter_{idx}`）へ `adr + add x10, x10, x9, lsl #2; br x10` で $O(1)$ 分岐する。
- x86_64 の `emit_closure_dispatch(asm, count)` も同様に `cmp rdi, count; jae invalid` の境界検査後、`lea r8, [rip + table]; shl rdi, 3; add r8, rdi; mov rdi, rsi; mov rsi, rdx; jmp r8` によって各 8 バイト固定幅スロット（5 バイト `jmp __mimoid_adapter_{idx}` + 3 バイトパディング）へ分岐し、外部データ再配置を増やさずに PIC を維持する。

### 3. AArch64 条件分岐融合・フォールスルー整理・小即値演算（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)）

- `SsaFunc` 全体の `ConstInt` 定義を事前に収集し、小即値（`0..=4095`）を片側オペランドに取る通常整数の `Add` と `Sub`（`is_exact` すなわち `ValType::SmallInt` 経路を除く）では `add_imm12` と `sub_imm12` を発行して冗長な定数ロードとループ内レジスタコピーを削減する（ただし定数側が左辺の非可換 `Sub` は既存どおりレジスタ演算とする）。
- 同一ブロック内の `SsaTerm::CondBr` 直前にある通常整数比較 `BinOp`（`Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`, `ULt`, `ULe`, `UGt`, `UGe` であり、`is_exact` 経路を除き、比較結果仮想レジスタの用途がその `CondBr` のみに限られる場合）を、汎用レジスタへの `cset` 書き戻しを介さず直接 `cmp`（相手が `0..=4095` 定数なら `cmp_imm12`）と逆条件 `b.cond`（`0` との `Eq`/`Ne` は `cbz`/`cbnz`）へ融合する。
- `SsaTerm::CondBr` および `SsaTerm::Br` において、分岐先ブロックがコード配置上の直後ブロックと一致し、かつブロック引数代入とエッジ燃料命令を挟まない場合は、冗長な無条件分岐 `b` を省略してフォールスルーさせる。

### 4. FBIP `DropReuse` Fast-path のインライン化（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)、[src/wasm.rs](../../src/wasm.rs)）

- AArch64、x86_64、および Wasm のいずれにおいても、`SsaInst::DropReuse { dst_token, src, .. }` の発行地点で `src` が非ゼロ（Wasm では `ptr = i32.wrap(src) != 0`）かつヘッダ先頭 `[ptr + 0]` の参照カウント `rc == 1` であるかをインライン判定する。`rc == 1` が成立すれば関数呼び出しなしでそのまま `dst_token = src` を得て継続し、不成立時（`src == 0`、`rc != 1`、または不死定数 `i32::MAX`）のみ既存の `__mimoid_drop_reuse` または `$rt_drop_reuse` ヘルパへ分岐する。

### 5. Wasm サイズクラス別フリーリストと冗長 `memory.size` 除去（[src/wasm.rs](../../src/wasm.rs)、[src/wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs)）

- Wasm データ領域の静的リテラル（`static_data`、[src/wasm.rs](../../src/wasm.rs#L373-L426)）末尾に `32` バイトの 8 サイズクラス（上限 `16, 24, 32, 48, 64, 96, 128, 256` バイト、要素各 4 バイト）のフリーリストヘッド表 `freelist_base` を配置し、その直後に `heap_init` を設定する（`SCRATCH_HOST_COST_ADDR` や静的定数領域とは競合しない）。
- `build_rt_alloc`（[wasm.rs](../../src/wasm.rs#L1046)）と `build_rt_alloc_checked`（[wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs#L238-L367)）はまず要求サイズから `aligned = ((size + 7) & -8) + 8`（前置 8 バイト分を含む）を算出し、計量有効時は従来どおりこの `aligned` 値に基づく `cost = max(1, aligned >> 3)` をインラインで `GL_FUEL` から減算する（フリーリスト再利用の有無で燃料消費量が変わらない契約を維持する）。そのうえで、要求ペイロード `(size + 7) & -8` が `<= 256` ならサイズクラス番号 `bin_tag`（`0..=7`、実確保サイズは `8 + BIN_SIZES[bin_tag]`）、`256` 超過なら `bin_tag = 0xFFFF_FFFF`（実確保サイズは `aligned`）とし、すべての確保へ統一 8 バイト前置ヘッダ `[ptr - 8] = (0x4D49_4D4F_u64 << 32) | (bin_tag as u64)` を付けて返却アドレスを常時 `+ 8` とする。フリーリストヒット時は該当クラス先頭ブロックを取り出してクラスサイズ分をゼロ初期化し、`memory.grow` および `heap_limit` 増加判定を経ずに返す。`build_rt_reset_heap`（[wasm_embed.rs](../../crates/mimoid-wasm/src/wasm_embed.rs#L369-L382)）は `$heap_ptr` 復元と同時に `freelist_base` の `32` バイトも `0` へ戻す。
- `build_rt_rc_adjust`（[wasm.rs](../../src/wasm.rs#L1192-L1315)）の下限検査は常に `heap_init + 8` とし、`alloc_cookie` 有効時は `[ptr - 8]` の上位 32 ビットが `0x4D49_4D4F` であることで判定する。解放経路（`is_dup == false`、デクリメントの結果 `rc` が `1` から `0` になった場合）では、`[ptr - 8]` 下位 32 ビットの `bin_tag` を符号なし比較 `i32.lt_u 8` で検査し（`0xFFFF_FFFF` を誤って負数扱いしない）、範囲内のブロックは `rc = 0` を保持したまま `[ptr + 8]` へ前ヘッドを保存し `freelist[bin_tag] = ptr` として回収する（最小クラスが `16` B のため `[ptr + 8]` は常に有効領域内であり、`rc == 0` によって既存の重複解放や `dup` 側の `rc <= 0` 検査で安全に無視される）。さらに、既に確認済みの `ptr < $heap_ptr <= (memory.size << 16)` 不変条件に基づき、`build_rt_rc_adjust` 内の毎回 `memory.size`（`0x3F 0x00`）呼び出しを削除する（[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md) の境界保護契約を維持）。

## 実装しないこと

- ライブラリ既定値 `CompileOptions::default().emit_ir_dumps = true` の変更。
- 非末尾 CPS トランポリンの継続表現統合（候補 M5）およびコンパイラ内部の全 `BTreeMap<String, _>` 置換（候補 C2）。
- `tett23/emet` リポジトリ側の評価器、型検査器、および境界の高速化（候補 E1–E4）。

## 不変条件

- I1: `mimoid compile` CLI は `--dump-mcore` および `--dump-mssa` のいずれも指定されないとき `emit_ir_dumps = false` で実行され、出力バイナリ、終了コード、および統計がダンプ生成有無で変化しない。
- I2: AArch64 および x86_64 の `__mimoid_dispatch` は、任意のクロージャおよびトランポリン適用結果と範囲外 `fn_id >= count`（戻り値 `0`）の振る舞いを保持したまま、分岐経路が関数数 $N$ に依らない $O(1)$ ジャンプテーブルで構成される。
- I3: AArch64 の分岐融合、フォールスルー、および即値命令化は、`SmallInt` 経路を含む全 `PrimOp`、燃料計量、および並列ブロック代入の値を変えず、境界整数（`0`, `4095`, `4096`, 負数）で正しい結果を返す。
- I4: ネイティブおよび Wasm の `DropReuse` インライン高速経路は、`src == 0`、`rc > 1`、および不死定数 `i32::MAX` に対して `0` を返し（非不死はデクリメント維持）、`rc == 1` のみ元ポインタを返して既存の FBIP 挙動を保つ。
- I5: Wasm の 8 サイズクラスフリーリストと `__mimoid_reset_heap` は、解放後に再利用したブロックがゼロ初期化された有効ヘッダを持ち、`non_tail` 反復での線形メモリ増分をバンプ専用実装より低減したうえで `heap_limit` と燃料制限および範囲外ポインタ防御と両立する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `mimoid compile` をダンプフラグ無しと `--dump-mcore --dump-mssa` 付きで実行 | 両者の出力バイナリと終了コードが完全一致し、無印時 `CompileOptions` に `emit_ir_dumps == false` が選ばれる | I1 |
| 0 個、1 個、多数、または `4096` 境界付近の関数および範囲外 `fn_id` に対する Native ディスパッチ | 正当 `fn_id` は $O(1)$ で正しいアダプタへ遷移し、範囲外 `fn_id` と `count == 0` は `0` を返す | I2 |
| `0`、負数、`4095`、または `4096` 即値、`SmallInt` 比較、および比較直後 `CondBr` を含む AArch64 モジュール | すべての境界値で計算結果とオーバーフローと燃料計量が仕様と一致し、通常ループから冗長 `cset` と二重分岐が除かれる | I3 |
| `DropReuse` へ `0`、`rc=1`、`rc=2`、または `i32::MAX` の値を渡す場合 | `rc=1` のみ元ポインタが返り、`rc=2` は `1` へ減って `0`、`0` と `i32::MAX` は不変で `0` が返る | I4 |
| `non_tail(50000)` 反復、16 B と 256 B 超混在、および `__mimoid_reset_heap` 後の再確保 | 反復時の線形メモリ増分 `mem_all` がバンプ専用より小さく抑えられ、ゼロ化と範囲外 `dup` や `drop` の無視が保たれる | I5 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` の対象テストすべてがパスし、既存機能（エフェクト、燃料とメモリ計量、FBIP、多倍長整数、`MCOR` v1/v2、C ABI）に退行がない。
- A2: 新設する統合テスト群 `tests/runtime_and_codegen_speed_adr0027.rs` が I1–I5 と上記境界入力をすべて自動検証する。
- A3: `./scripts/run-benchmarks.sh`（リリースビルド）の計測で、導入前（[research 文書](../research/emet-and-mimoid-profiler-optimization-candidates.md) のベースライン）と比較して `non_tail`（Wasm `mem_all` と時間・Native 時間）、`sum_loop`、`list_fbip`、`tree_fbip`、および `mimoid compile` 大規模入力時間が改善している。

## テスト設計

- 統合テスト `tests/runtime_and_codegen_speed_adr0027.rs` を実装前に書いて失敗を確かめたうえで実装する。テスト識別子名は次のとおりとする。
  - `adr0027_i1_cli_skips_ir_dump_without_flags_and_matches_output`（CLI オプション選択関数とバイナリ・終了コード一致を検証）
  - `adr0027_i2_native_dispatch_jump_table_o1_and_oob_returns_zero`（AArch64 と x86_64 出力での線形 `cmp` 鎖非存在、`count == 0`、`>= 4096` 境界想定サイズまたは多関数実行、および範囲外 `fn_id` 戻り値 `0` を検証）
  - `adr0027_i3_aarch64_fused_branch_fallthrough_and_imm_arithmetic`（比較+`CondBr` 融合、`0`/`4095`/`4096` 境界計算、`SmallInt` 共存、および実機 AArch64 実行結果を検証）
  - `adr0027_i4_drop_reuse_inline_fastpath_preserves_rc_and_immortal`（`0`、`rc=1`、`rc=2`、`i32::MAX` に対する Native と Wasm の動作を検証）
  - `adr0027_i5_wasm_freelist_reclaims_non_tail_and_respects_reset_heap`（`non_tail` 反復でのメモリ成長抑制、16 B と 256 B 超混在、`__mimoid_reset_heap` 後の再利用整合、および計量制限両立を検証）
- 手動ベンチマーク確認（A3）：実装後に `./scripts/run-benchmarks.sh` と 300 倍拡大 `huge_workloads.json` を再計測し、改善結果を記録する。

## トレードオフ

- Wasm で常時 `8` バイトの前置ヘッダを付与する設計により、動的オブジェクト 1 件あたり `8` バイトのヘッダ増が生じるが、`non_tail` 等で生じる数十 MB のバンプ膨張と `memory.grow` を防ぐ効果が大きく上回る。
- Native `__mimoid_dispatch` の `.text` 内ジャンプテーブルは 1 エントリ `4` から `8` バイトで済み、従来の線形比較分岐列（1 エントリ最小 `24` バイト）よりサイズも速度も有利になる。
- CLI のみ `emit_ir_dumps = false` とし `CompileOptions::default()` を維持したため既存ライブラリ利用者の互換は保たれる一方、ライブラリ利用者が高速化する場合は引き続き `CompileOptions::for_embedding()` または `emit_ir_dumps: false` の指定が必要となる。

## 参考文献

- [emet-and-mimoid-profiler-optimization-candidates.md](../research/emet-and-mimoid-profiler-optimization-candidates.md)
- [ADR 0007: ネイティブバックエンドの線形スキャンレジスタ割付とメモリ命令削減](0007-native-linear-scan-regalloc.md)
- [ADR 0008: インライン化・サンク沈降・SSA ループ不変式移動と共通部分式除去](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- [ADR 0009: 循環 letrec/thunk・Perceus 型情報付き参照カウント・FBIP 導入](0009-cyclic-letthunk-and-perceus-drop.md)
- [ADR 0014: 有限深さの直接再帰とトランポリンフォールバック](0014-bounded-direct-recursion-with-trampoline-fallback.md)
- [ADR 0015: 既知クロージャ直接化とコンストラクタアンボクシング](0015-known-closure-and-constructor-unboxing.md)
- [ADR 0018: 外部ホストエフェクト・燃料計量・埋め込みライブラリ ABI](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0021: 可変セル・配列・バイト配列・反復ループおよび同期例外](0021-mutable-arrays-loops-and-exceptions.md)
