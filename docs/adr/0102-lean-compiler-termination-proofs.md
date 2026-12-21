# ADR 0102: Lean 4 によるコンパイラ停止性証明の骨格設計と依存関係

Status: accepted

## 文脈

[ロードマップ](../roadmap.md#L19-L20)は、`mCore` と `mSSA` における最適化変換および WebAssembly とネイティブ各ターゲットへの低下パスが、任意の有限 AST 入力に対して有限ステップで必ず停止することを Lean 4 で形式化して証明する課題を掲げている。
同節は、着手時に形式化対象 IR と停止測度を定める ADR を作成し、定理と公理の依存関係を記録することを求めている。

現在 `mimoid` のコンパイラパイプラインは、固定反復回数上限、有限束上の単調不動点、構造的 AST 再帰、および単調減少測度によって停止性を担保している。
しかし、各パスの停止測度と依存構造が文書および形式仕様として固定されていないため、今後の最適化追加やバックエンド拡張で無限ループや非停止再帰が混入しても機械的に検出できない。

そこで本 ADR は、Lean 4（v4.7.0）を用いた停止性証明の形式化対象 IR、停止測度、モジュール階層、公理と定理の依存設計、および仮置き骨格（`by sorry`）を定める。
なお、依存関係の記録先は範囲を限定した設計文書として [docs/lean-dependencies-termination.md](../lean-dependencies-termination.md) に配置し、証明実装の完了後に [docs/roadmap.md](../roadmap.md#L19-L20) との整合を確定する。

## 調査した事項

コンパイラパイプラインおよび関連文書を調査し、停止条件と反復上限に関する以下の一次事実を確認した。

### 1. パイプライン全体の駆動構造（`src/lib.rs`）

`compile_core_program_with_profile`（[src/lib.rs](../../src/lib.rs#L824-L963)）は、再帰的でない固定順パイプラインとして各段階を順に呼び出す。
具体的には、`mcore::optimize_core_program_profiled`（[src/lib.rs](../../src/lib.rs#L836-L840)）、`mssa::lower_to_ssa_profiled_with_worklist_and_simd`（[src/lib.rs](../../src/lib.rs#L858-L866)）、`mssa::lower_trampolines`（[src/lib.rs](../../src/lib.rs#L869)）、`mssa::analyze_local_allocs`（[src/lib.rs](../../src/lib.rs#L872)）、`prepare_codegen_ir` 内の `mssa::compact_cfg`（[src/lib.rs](../../src/lib.rs#L820), [src/lib.rs](../../src/lib.rs#L874-L878)）、およびバックエンド出力（[src/lib.rs](../../src/lib.rs#L889-L903)）をこの順で 1 回ずつ実行する。

また、メタデータ符号化の補助ループである `abi_write_uleb`（[src/lib.rs](../../src/lib.rs#L1053-L1063)）は 64 ビット符号なし整数を反復ごとに 7 ビット右シフトし、`abi_read_uleb`（[src/lib.rs](../../src/lib.rs#L1088-L1102)）は `shift >= 64` の検査で最大 10 バイトに制限している。

### 2. `mCore` パスの停止条件と上限（`src/mcore.rs`）

`optimize_core_program_profiled`（[src/mcore.rs](../../src/mcore.rs#L355-L391)）は、`optimize` フラグに応じて `run_phase1_passes`（[src/mcore.rs](../../src/mcore.rs#L968-L1112)）および `prune_unreachable_funcs`（[src/mcore.rs](../../src/mcore.rs#L521-L563)）を実行し、続いて `lower_records`（[src/mcore.rs](../../src/mcore.rs#L11145)）と `rewrite_non_tail_recursion`（[src/mcore.rs](../../src/mcore.rs#L9721)）を実行する。
各サブパスが持つ停止機構は次のとおりである。

- **純度およびエフェクトの有限束不動点**：`propagate_interprocedural_purity`（[src/mcore.rs](../../src/mcore.rs#L938-L952)）は 4 値の全順序束 `Purity`（`TotalPure < PartialPure < ReadOnlyEffect < MutOrHostEffect`、[src/mcore.rs](../../src/mcore.rs#L11-L17)）上で `changed` が偽になるまで反復する。`analyze_program_effects` 内のクロージャ伝播ループ（[src/mcore.rs](../../src/mcore.rs#L1895-L1930)）は関数数 `n` の有限 `BitSet` を単調拡大する。
- **インライン展開と簡約の明示的反復上限**：`run_phase1_passes` 内の `inline_small_funcs`（[src/mcore.rs](../../src/mcore.rs#L7686-L7774)）と `simplify_core` の組み合わせは `for _ in 0..4`（[src/mcore.rs](../../src/mcore.rs#L1087-L1108)）で最大 4 周に制限されている。`inline_small_funcs` 自体は非再帰かつ `expr_node_count <= 32` の候補（[src/mcore.rs](../../src/mcore.rs#L7715-L7722)）に対して 1 回のボトムアップ走査を行う。
- **`simplify_case` の項書換えとサイズ上限**：`simplify_core`（[src/mcore.rs](../../src/mcore.rs#L9056)）は構造的再帰で式を走査し、`simplify_case`（[src/mcore.rs](../../src/mcore.rs#L8822-L9019)）のみが `Let` 持ち上げ（[src/mcore.rs](../../src/mcore.rs#L8887-L8914)）、`Assume` 持ち上げ（[src/mcore.rs](../../src/mcore.rs#L8915-L8926)）、`If` 分配（[src/mcore.rs](../../src/mcore.rs#L8927-L8954)）、および `Case` 分配（[src/mcore.rs](../../src/mcore.rs#L8955-L9014)）で再帰呼び出しを行う。後二者は定数上限 `CASE_OF_CASE_CONT_LIMIT = 64`（[src/mcore.rs](../../src/mcore.rs#L8154)）および `CASE_OF_CASE_SCRUT_LIMIT = 128`（[src/mcore.rs](../../src/mcore.rs#L8155)）で構文サイズを制限しつつ、`scrutinee` を真部分式へ押し下げる。
- **構造走査およびグラフ到達性**：`rewrite_bottom_up`（[src/mcore.rs](../../src/mcore.rs#L9711-L9717)）、`specialize_typeclasses`（[src/mcore.rs](../../src/mcore.rs#L1218-L1264)）、`sink_conditional_thunks`（[src/mcore.rs](../../src/mcore.rs#L7875)）、`strictify_thunks`（[src/mcore.rs](../../src/mcore.rs#L8108)）、および `lower_records`（[src/mcore.rs](../../src/mcore.rs#L11145)）は有限木または有限関数列の 1 パス走査である。`prune_unreachable_funcs`（[src/mcore.rs](../../src/mcore.rs#L521-L563)）は `reachable : Vec<bool>` により各関数を最大 1 回のみ訪問する。
- **実行時深さ上限との区別**：`DIRECT_DEPTH_LIMIT = 512`（[src/mcore.rs](../../src/mcore.rs#L9719)）は生成コードが CPS トランポリンへ切り替わる実行時再帰深さの上限であり、コンパイル時の停止条件ではない。

### 3. `mSSA` パスの停止条件と上限（`src/mssa.rs`, `src/mssa/cfg.rs`, `src/mssa/dce.rs`）

`lower_to_ssa_profiled_with_worklist_and_simd`（[src/mssa.rs](../../src/mssa.rs#L491-L602)）から `compact_cfg`（[src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L15-L121)）までの各変換は、次のいずれかの停止根拠を持つ。

- **サンク持ち上げキューの単調消費**：`lower_to_ssa_profiled_with_worklist_and_simd` は全関数を降下した後、`while idx < lifted_thunks.len()`（[src/mssa.rs](../../src/mssa.rs#L545-L580)）を回す。ここでサンク生成は元の `CoreExpr` の `LetThunk` と `LetRec` の部分式のみを切り出すため、生成関数数は元 AST のノード数で上から抑えられる。
- **命令数および引数数の厳密減少**：`licm_ssa`（[src/mssa.rs](../../src/mssa.rs#L3022-L3146)）の `while changed` ループ（[src/mssa.rs](../../src/mssa.rs#L3105-L3134)）は各反復で必ず 1 個以上の命令を `blocks[1..]` から `blocks[0]` へ移動するため、`blocks[1..]` の残余命令数が真に減少する。`dce_ssa`（[src/mssa.rs](../../src/mssa.rs#L3702-L3726)）、`dce::eliminate_with_worklist`（[src/mssa/dce.rs](../../crates/mimoid-ir/src/mssa/dce.rs#L21-L74)）、および `prune_loop_block_args_and_dce`（[src/mssa.rs](../../src/mssa.rs#L3977-L3994)）は、各反復で命令数とブロック引数数の和を真に減らす。
- **有限束と明示的反復上限**：`compute_small_int_taint`（[src/mssa.rs](../../src/mssa.rs#L4044)）は `num_vregs` 長の `Vec<bool>` 上の単調拡大であり、`lower_trampolines`（[src/mssa.rs](../../src/mssa.rs#L4545-L4610)）の `loop`（[src/mssa.rs](../../src/mssa.rs#L4587-L4610)）は `BitSet` `participants` を単調拡大する。`analyze_uniqueness_and_branchless_reuse`（[src/mssa.rs](../../src/mssa.rs#L7242-L7330)）の `while changed`（[src/mssa.rs](../../src/mssa.rs#L7300)）は各ブロックの集合 `Option<BTreeSet<VReg>>` を集合積で単調縮小する。`infer_vreg_types`（[src/mssa.rs](../../src/mssa.rs#L5159-L5250)）の外側ループは `max_iters = program.funcs.len() * 2 + 4`（[src/mssa.rs](../../src/mssa.rs#L5204-L5205)）で明示的に打ち切られ、内側の `infer_func_vreg_types`（[src/mssa.rs](../../src/mssa.rs#L5394-L5453)）は高さ 2 の `Option<ValType>` 束を単調上昇する。`analyze_local_allocs`（[src/mssa.rs](../../src/mssa.rs#L7643-L7705)）は非脱出集合 `non_escaping_map` の単調縮小と `local_regs` の単調拡大を行う。
- **単一パス最適化**：`if_convert_diamonds`（[src/mssa.rs](../../src/mssa.rs#L2582-L2642)）、`cse_ssa_impl`（[src/mssa.rs](../../src/mssa.rs#L3271-L3320)）、`reassociate_int_ops_impl`（[src/mssa.rs](../../src/mssa.rs#L4131-L4200)）、および `vectorize_loops_ssa`（[src/mssa.rs](../../src/mssa.rs#L7708-L7759)）は有限ブロック列または既約構造に対する 1 パス走査である。
- **CFG 縮約とサイクル検出**：`compact_cfg` 内の `forwarding_targets`（[src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L138-L206)）は `Forward::Visiting` 標記により循環を検出して `Forward::Cycle` へ確定し、各 `Pending` ブロックを最大 1 回のみ通過する。また、`merge_next`（[src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L51), [src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L83-L101)）は `*target > id` の単調増加ブロック番号のみを結合し、`resolve_alias`（[src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L208-L219)）は単一先行結合で張られた非循環エイリアス森を辿る。

### 4. Wasm およびネイティブバックエンド（`src/wasm.rs`, `src/native/{mod,aarch64,x86_64}.rs`）

バックエンド低下パスでは、実行時メータリング定数とは別にコンパイル時の有界反復が確認された。

- **WebAssembly 低下（`src/wasm.rs`）**：`write_u32_leb`、`write_i32_leb`、および `write_i64_leb`（[src/wasm.rs](../../src/wasm.rs#L1330-L1366)）は反復ごとに 7 ビットずつ右シフトするため最大 10 バイトで停止する。`build_ssa_func_body`（[src/wasm.rs](../../src/wasm.rs#L5126-L5328)）は `emit_structured_control_flow`（[src/wasm.rs](../../src/wasm.rs#L5331-L5340)）または `br_table` による `0..func.blocks.len()` の有限ループを出力する。
- **ネイティブレジスタ割付と並列コピー解決（`src/native/mod.rs`）**：`allocate_linear_scan_excluding`（[src/native/mod.rs](../../src/native/mod.rs#L225-L290)）は `nb * num_vregs` ビットの `live_in` と `live_out` を単調拡大する。`resolve_parallel_copies`（[src/native/mod.rs](../../src/native/mod.rs#L528-L555)）は非循環移動の `swap_remove` と循環解消ループ（[src/native/mod.rs](../../src/native/mod.rs#L541-L549)）の双方で `reg_moves` の要素数を毎ステップ真に減らす。なお、`DATA_OFF_FUEL`、`DATA_OFF_DEPTH`、`DATA_OFF_HEAP_LIMIT`（[src/native/mod.rs](../../src/native/mod.rs#L768-L771)）および `NATIVE_ERR_*` 定数（[src/native/mod.rs](../../src/native/mod.rs#L787-L790)）は生成バイナリの実行時制限であり、コンパイラの停止条件ではない。
- **AArch64 および x86_64 エミッタ（`src/native/aarch64.rs`, `src/native/x86_64.rs`）**：`emit_aarch64_program_with_options`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L679)）と `emit_ssa_func`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L4143)）、および `emit_x86_64_program_with_options`（[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L692)）と `emit_ssa_func`（[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L3940)）は関数、ブロック、命令の 1 パス走査であり、`ArmAsm::resolve_fixups`（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L91-L121)）と `X64Asm::resolve_fixups`（[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L87-L97)）も `fixups` ベクタの単一走査である。

## 実装すること

本 ADR では、コンパイラ停止性証明の骨格設計として次の成果物を導入する。

1. **Lean ツールチェーン固定**：リポジトリルートに `lean-toolchain` を置き、`leanprover/lean4:v4.7.0` を固定する。
2. **4 分割の自己完結 Lean 4 骨格ファイル**：`formal/` ディレクトリ配下に `TerminationCore.lean`、`McorePassesTermination.lean`、`MssaPassesTermination.lean`、および `BackendLoweringTermination.lean` を配置する。各ファイルは `LEAN_PATH` 不要で `lean <file>` 単体により型検査できる自己完結構造とし、すべてのリーフ補題および結論定理の証明を `by sorry` で仮置きする。
3. **独自公理ゼロの設計と依存文書**：停止性証明は構成的帰納、明示的燃料上限、有限束反復上界、および辞書式整礎順序のみで閉じる設計とし、独自公理（`axiom`）を一切導入しない。予定の依存関係、各定理と補題の役割、および現在の `sorryAx` 位置を [docs/lean-dependencies-termination.md](../lean-dependencies-termination.md) へ記録する。
4. **承認後の段階的証明（後続作業）**：指示者が [docs/lean-dependencies-termination.md](../lean-dependencies-termination.md) の設計を承認した後、各モジュールのリーフ補題から順に `by sorry` を実証明へ置き換え、最終的に `sorryAx` 依存をすべて除去して `docs/lean-dependencies.md` への統合または確定更新を行う。

## 実装しないこと

本 ADR の範囲では、以下の項目を実施しない。

- **実際の `by sorry` 除去と証明本体の記述**：設計承認前の段階では `lean-dependencies` スキルの手順に従い、証明本体は書かない。
- **Rust ソースコードおよび意味論の機械的抽出**：`src/` 配下の Rust コードの変更や、Rust MIR から Lean への自動トランスレーション基盤の導入は行わない。本形式化は各パスの停止構造と抽象状態遷移を Lean 4 でモデル化する。
- **実行時停止性およびマルチスレッド動作保障**：生成プログラム自体の実行時停止性（メータリング以外の停止）や、Perceus 参照カウントのマルチスレッド安全性（[docs/roadmap.md](../roadmap.md#L21-L23)）は別 ADR の対象とする。
- **ネイティブリンカの詳細モデル化**：`src/native/linker/` 配下の外部オブジェクト入力や ELF/Mach-O 出力パスの細部は本骨格の対象外とし、コード生成器 `emit_aarch64_program_with_options` および `emit_x86_64_program_with_options` までを扱う。

## 型とデータ構造

Lean 4 形式化における中核の型と停止述語は次のとおり定義する。

1. **有界反復と不動点到達の述語（`formal/TerminationCore.lean`）**
   - `iterWithFuel {α} (step : α → Option α) : Nat → α → α`：最大 `fuel` 回だけ `step` を適用する補助関数。
   - `TerminatesWithin step fuel x`：`for _ in 0..fuel` 型の上限付きループが `fuel` ステップ以内に停止することを示す述語。
   - `ReachesFixpointWithin step fuel x`：`while` 型および `loop` 型の不動点反復が `fuel` ステップ以内に `step _ = none` へ到達することを示す述語。
   - `LexLt`、`StrictlyDecreasing`、`MonotoneBounded`、`AntitoneBounded`、`WalkState`、`WalkProgress`：辞書式下降、厳密減少測度、有界単調束、反単調束、および訪問済マーク付きグラフ走査を表す述語と状態型。
2. **`mCore` 抽象構文と上限（`formal/McorePassesTermination.lean`）**
   - `Purity`（`purityRank : 0..3`）、相互再帰型 `CoreExpr` と `exprNodeCount`、`CoreFunc`、`CoreProgram`、`rewriteBottomUp`。
   - Rust 実装と一致する定数 `caseOfCaseContLimit = 64`、`caseOfCaseScrutLimit = 128`、`phase1FixpointLimit = 4`、`purityLatticeCap`、`effectAnalysisCap`。
3. **`mSSA` 抽象 CFG と縮約不変条件（`formal/MssaPassesTermination.lean`）**
   - `ValType`、`SsaBlock`、`SsaFunc`、`SsaProgram`、`ThunkQueueState`。
   - 測度 `loopBodyInstCount`（`licm_ssa` 用）、`dcePruneMeasure = funcInstCount + funcBlockParamCount`（`dce_ssa` および `prune_loop_block_args_and_dce` 用）、`inferTypesMaxIters p = p.funcs.length * 2 + 4`。
   - CFG 縮約用の述語 `StrictForwardMerge`（`*target > id`）および `AcyclicAliases`。
4. **バックエンド低下状態（`formal/BackendLoweringTermination.lean`）**
   - `BackendTarget`（`wasm32`、`wasmComponent`、`aarch64`、`x86_64`）、`BackendFunc`、`BackendProgram`、`ParallelCopyState`。
   - 定数 `leb128MaxBytes = 10` および `livenessBitCap f = 2 * f.numBlocks * f.numVregs`。

## 不変条件

形式化する停止性保証およびモデルと実装の対応不変条件を次のとおり定める。

- `I1`: 明示的回数上限を持つすべてのコンパイラループ（`run_phase1_passes` の `0..4` 上限、`infer_vreg_types` の `funcs.len() * 2 + 4` 上限、および単一走査パス）は、対応する `TerminatesWithin` 述語により有限ステップで必ず終了する。
- `I2`: 命令数、ブロック引数数、未解決コピー数、または `(scrutineeNodeCount, totalNodeCount)` の辞書式組を真に減少させるすべての書換えループ（`simplify_case`、`licm_ssa`、`dce_ssa`、`prune_loop_block_args_and_dce`、`resolve_parallel_copies`、`lower_to_ssa` のサンクキュー）は、初期測度以下の有限ステップで必ず不動点 `none` に到達する。
- `I3`: 有限集合または有限高さ束上の単調拡大と単調縮小を行うすべての解析ループ（`propagate_interprocedural_purity`、`analyze_program_effects`、`compute_small_int_taint`、`lower_trampolines`、`analyze_uniqueness_and_branchless_reuse`、`infer_func_vreg_types`、`analyze_local_allocs`、生存区間解析 `liveness`）は、状態空間の上界ステップ数以内に必ず不動点へ収束する。
- `I4`: グラフ走査および CFG 縮約パス（`prune_unreachable_funcs`、`compact_cfg` 内の `forwarding_targets`、`merge_next`、`resolve_alias`）は、訪問済標記、単調増加ブロック番号（`target > id`）、および非循環エイリアス不変条件の下で循環に陥らず有限ステップで停止する。
- `I5`: Wasm バックエンドの LEB128 符号化は 64 ビット値に対し最大 10 バイトで停止し、Wasm およびネイティブ（AArch64、x86_64）の両バックエンドは関数、ブロック、命令、および fixup の有限列に対して必ず停止する。
- `I6`: すべての停止性証明は独自 `axiom` を導入せずに構成され、設計承認後の完成状態ではすべての結論定理の `#print axioms` に `sorryAx` が含まれない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の `CoreProgram`（関数 0 個） | 全パスが 0 または定数ステップ上界以内で停止する | I1, I2, I3, I4, I5 |
| 単一自己再帰関数かつ `CASE_OF_CASE_CONT_LIMIT`（64）または `CASE_OF_CASE_SCRUT_LIMIT`（128）を 1 超過する `Case` | `If`/`Case` 分配を発火せず、`simplify_case` が無限展開を起こさず停止する | I2 |
| `CASE_OF_CASE_CONT_LIMIT`（64）および `CASE_OF_CASE_SCRUT_LIMIT`（128）にちょうど収まる入れ子 `Case` | 真部分式への押し下げにより辞書式測度が減少し停止する | I2 |
| 循環する空転送ブロック列を含む `SsaFunc` | `forwarding_targets` が `Forward::Visiting` により `Forward::Cycle` を検出し停止する | I4 |
| 相互に依存する `infer_vreg_types` 関数群（反復回数 `funcs.len() * 2 + 4` に達する場合） | 外側反復上限で強制打ち切りされ停止する | I1, I3 |
| 64 ビット最大整数 `u64::MAX` の LEB128 符号化および並列レジスタ交換サイクル | LEB128 は 10 バイトで終了し、`resolve_parallel_copies` は各ステップで残数減少により停止する | I2, I5 |

## 受けいれ条件

- `A1`: `lean-toolchain`（`leanprover/lean4:v4.7.0`）および `formal/` 配下の 4 つの `.lean` ファイルが `lean <file>` 単体実行でエラーなく受理されること。
- `A2`: [docs/lean-dependencies-termination.md](../lean-dependencies-termination.md) に、公理一覧、モジュール依存図、各モジュールの結論定理と補題の一覧、定理の図（`flowchart TB`）、および `sorry` の位置と感染が `lean-dependencies` スキルの形式で記録されていること。
- `A3`: 設計承認後の実装段階で、全 4 ファイルから `sorry` が完全に除去され、すべての結論定理について `sorryAx` への直接および間接の依存が存在しないこと。
- `A4`: `adr-guard check-status` および `adr-guard check-numbers` が通過すること。

## テスト設計

本 ADR の骨格段階および証明完了段階で次の検証を実施する。

1. **`ADR 0102 A1: Lean 4 骨格ファイル単体コンパイル検査`**（自動コマンド）：`lean formal/TerminationCore.lean`、`lean formal/McorePassesTermination.lean`、`lean formal/MssaPassesTermination.lean`、`lean formal/BackendLoweringTermination.lean` を実行し、すべて終了コード 0 で型検査を通過することを確認する。
2. **`ADR 0102 A2, A4: ADR 整合および依存図検証`**（自動コマンドおよび精読）：`adr-guard check-status && adr-guard check-numbers` の通過と、[docs/lean-dependencies-termination.md](../lean-dependencies-termination.md) の図、表、および `sorry` 感染記載の一致を確認する。
3. **`ADR 0102 I1, I2, I3, I4, I5, I6, A3: `sorry` 除去および公理依存ゼロ検証`**（証明実装後の自動コマンド）：各ファイルで `sorry` を実証明へ置換した後、`rg -n '\b(sorry|admit|sorryAx)\b' formal/` が空であり、`Lean.CollectAxioms.collect` による検証スクリプトが全結論定理から `sorryAx` を報告しないことを確認する。なお、`ADR 0102 I1`〜`I6` に直接対応する単体補題と結論定理の証明完了をもって各不変条件の検証とする。

## トレードオフ

`formal/` の 4 ファイルを `import` で相互連結して `lakefile.lean` を導入する案と、各ファイルを `LEAN_PATH` 不要の自己完結構造にする案を比較した。
骨格設計および並列実装の段階では、環境構築や `.olean` ビルド順序に依存せず `lean <file>` だけで個別のファイルとリーフ補題を検証できる後者を採用した。
`iterWithFuel`、`TerminatesWithin`、`ReachesFixpointWithin` の短い定義は各ファイルで重複するが、証明本体を実装する段階で `lakefile.lean` によるモジュール共有へ統合することも、自己完結性を保ったまま証明を並列投入することも容易である。

また、Rust 実装そのものを Lean 上の操作意味論として抽出するのではなく、各パスの停止構造と抽象状態遷移をモデル化する方針を選んだ。
Rust コンパイラ全体の形式的抽出はコストが過大である一方、抽象遷移モデルの停止測度と上限定数を Rust 側の一次事実と 1 対 1 で対応づけることにより、実装変更時のレビュー対象と形式検証範囲を現実的な規模に抑えられる。

## 参考文献

- [docs/roadmap.md](../roadmap.md#L19-L20)
- [src/lib.rs](../../src/lib.rs#L820-L1102)
- [src/mcore.rs](../../src/mcore.rs#L11-L17)
- [src/mssa.rs](../../src/mssa.rs#L491-L632)
- [src/mssa/cfg.rs](../../crates/mimoid-ir/src/mssa/cfg.rs#L15-L219)
- [src/mssa/dce.rs](../../crates/mimoid-ir/src/mssa/dce.rs#L21-L74)
- [src/wasm.rs](../../src/wasm.rs#L1330-L1366)
- [src/native/mod.rs](../../src/native/mod.rs#L225-L555)
- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L91-L121)
- [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs#L87-L97)
