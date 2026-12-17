# Lean 公理および定理の依存関係（コンパイラ停止性証明）

- 調べたコミット: `b7bca97a9ad043aeb25667c784256491f020397d`（未コミットの骨格設計を含む）
- Lean のバージョン: `Lean (version 4.7.0, aarch64-apple-darwin, commit 6fce8f7d5cd1, Release)`
- 範囲: `formal/TerminationCore.lean`, `formal/McorePassesTermination.lean`, `formal/MssaPassesTermination.lean`, `formal/BackendLoweringTermination.lean`（[ADR 0102](adr/0102-lean-compiler-termination-proofs.md)）
- 更新した日付: `2026-12-17`

本設計は、すべての補題と結論定理を `by sorry` で仮置きしたレビュー用の設計文書である。
以下の図に示す定理間の実線矢印は、証明の実装時に利用する**予定の依存関係**であり、現在は `by sorry` のため全定理が一時的に `sorryAx` へ直接依存している。

## 公理の一覧

停止性の証明は構成的帰納、明示的燃料上限、有限束上の単調反復、および辞書式整礎順序のみで閉じる設計とし、独自の `axiom` は一切宣言しない。

| 公理 | 概要 | なぜ必要か | 由来 | 依存する定理の数 |
| --- | --- | --- | --- | --- |
| 独自公理なし | 仮定として導入する独自公理は 0 個である。 | 各パスの停止条件は有限入力、燃料上限、単調束、および厳密減少測度から構成的に導出できる。 | 該当なし | 0 |
| `sorryAx` | 任意の型の項を仮定する Lean 組み込み公理である。 | 設計承認前の骨格段階における `by sorry` 仮置きのために一時的に導入されている。承認後の証明実装で全廃する。 | Lean の組み込み | 46（全定理） |

なお、本設計では `Classical.choice` を要する非構成的公理を避け、`Nat` 上の整礎帰納と決定可能述語に基づく証明を予定している。

## モジュールの依存図

実体ファイルは `lean <file>` 単体で `LEAN_PATH` なしに型検査できるよう自己完結構造をとるが、論理設計および証明統合上のモジュール依存関係は次のとおりである。
点線は公理依存、実線はモジュール間の論理的利用関係（予定）を表し、「(sorry)」を付けたノードは仮置き `sorry` を含む。

```mermaid
flowchart TB
  subgraph axioms["公理"]
    sorryAx["sorryAx"]
  end
  TerminationCore["TerminationCore (sorry)"]
  McorePassesTermination["McorePassesTermination (sorry)"]
  MssaPassesTermination["MssaPassesTermination (sorry)"]
  BackendLoweringTermination["BackendLoweringTermination (sorry)"]
  sorryAx -.-> TerminationCore
  TerminationCore --> McorePassesTermination
  TerminationCore --> MssaPassesTermination
  TerminationCore --> BackendLoweringTermination
  McorePassesTermination --> BackendLoweringTermination
  MssaPassesTermination --> BackendLoweringTermination
  classDef sorry fill:#fde2e2,stroke:#c0392b,color:#7b1d1d
  class TerminationCore,McorePassesTermination,MssaPassesTermination,BackendLoweringTermination sorry
```

## 命題を読むための主要定義

各モジュールで共通または中核となる型と述語の Lean 4 定義および意味は次のとおりである。

```lean
def iterWithFuel {α : Type} (step : α → Option α) : Nat → α → α
  | 0, x => x
  | n + 1, x =>
    match step x with
    | none => x
    | some x' => iterWithFuel step n x'

def TerminatesWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, (iterWithFuel step k x = iterWithFuel step fuel x) ∧
    (k = fuel ∨ step (iterWithFuel step k x) = none)

def ReachesFixpointWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, step (iterWithFuel step k x) = none
```

- `iterWithFuel step n x` は、遷移関数 `step` が `none`（停止）を返すまで最大 `n` ステップ進める実行関数である。
- `TerminatesWithin step fuel x` は、明示的な回数上限ループ（`for _ in 0..fuel`）が `fuel` ステップ以内に終了することを表す。
- `ReachesFixpointWithin step fuel x` は、`while` や `loop` の不動点反復が `fuel` ステップ以内に必ず停止状態 `none` へ到達することを表す。
- `LexLt` は `(scrutNodes, totalNodes)` 上の辞書式順序、`StrictForwardMerge` は `compact_cfg` の `*target > id` 結合条件、`AcyclicAliases` は非循環エイリアス森のランク条件を表す。

## `TerminationCore`

- ファイル: `formal/TerminationCore.lean`
- 定理: 9 個（結論 2 個、補題 7 個）

目的: コンパイラ全体で繰り返し現れる 4 種類の停止パターン（有界反復、厳密減少測度および辞書式測度、有限束の単調および反単調不動点、訪問済マーク付きグラフ走査）の汎用補題を提供する。

### 結論の定理

| 定理 | 概要 | なぜ必要か | 行 |
| --- | --- | --- | --- |
| `termination_core_bounded_and_measured` (sorry) | 有界反復と厳密減少測度の停止性をまとめて保証する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I1` および `I2` の中核帰結として、各パスモジュールが参照する基礎定理である。 | 108 |
| `termination_core_fixpoint_and_graph` (sorry) | 有界単調束の不動点到達と訪問済グラフ走査の停止性を保証する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I3` および `I4` の中核帰結として、解析系パスと CFG 縮約パスの基礎となる。 | 116 |

### 補題

| 補題 | 命題 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `bounded_iter_terminates` (sorry) | `TerminatesWithin step fuel x` | `termination_core_bounded_and_measured` | 63 |
| `measure_decreasing_terminates` (sorry) | `StrictlyDecreasing measure step → ReachesFixpointWithin step (measure x) x` | `termination_core_bounded_and_measured` | 69 |
| `lex_measure_wf` (sorry) | `WellFounded LexLt` | `lex_decreasing_terminates` | 75 |
| `lex_decreasing_terminates` (sorry) | `LexDecreasing measure step → Acc (fun b a => step a = some b) x` | 下位モジュールでの辞書式書換え停止性 | 80 |
| `monotone_lattice_terminates` (sorry) | `MonotoneBounded rank cap step → ReachesFixpointWithin step (cap - rank x) x` | `termination_core_fixpoint_and_graph` | 87 |
| `antitone_lattice_terminates` (sorry) | `AntitoneBounded rank step → ReachesFixpointWithin step (rank x) x` | 下位モジュールでの縮小束反復 | 94 |
| `visited_walk_terminates` (sorry) | `WalkProgress step → ReachesFixpointWithin step (s.numNodes - s.visitedCount) s` | `termination_core_fixpoint_and_graph` | 101 |

### 定理の図

点線は公理依存、実線は定理間の予定参照である。
「(sorry)」の付いた定理は、`sorry` に感染している。

```mermaid
flowchart TB
  subgraph axioms["公理"]
    sorryAx["sorryAx"]
  end
  bounded_iter_terminates["bounded_iter_terminates (sorry)"]
  measure_decreasing_terminates["measure_decreasing_terminates (sorry)"]
  lex_measure_wf["lex_measure_wf (sorry)"]
  lex_decreasing_terminates["lex_decreasing_terminates (sorry)"]
  monotone_lattice_terminates["monotone_lattice_terminates (sorry)"]
  antitone_lattice_terminates["antitone_lattice_terminates (sorry)"]
  visited_walk_terminates["visited_walk_terminates (sorry)"]
  termination_core_bounded_and_measured["termination_core_bounded_and_measured (sorry)"]
  termination_core_fixpoint_and_graph["termination_core_fixpoint_and_graph (sorry)"]
  sorryAx -.-> bounded_iter_terminates
  sorryAx -.-> measure_decreasing_terminates
  sorryAx -.-> lex_measure_wf
  sorryAx -.-> monotone_lattice_terminates
  sorryAx -.-> antitone_lattice_terminates
  sorryAx -.-> visited_walk_terminates
  lex_measure_wf --> lex_decreasing_terminates
  bounded_iter_terminates --> termination_core_bounded_and_measured
  measure_decreasing_terminates --> termination_core_bounded_and_measured
  monotone_lattice_terminates --> termination_core_fixpoint_and_graph
  visited_walk_terminates --> termination_core_fixpoint_and_graph
  classDef sorry fill:#fde2e2,stroke:#c0392b,color:#7b1d1d
  class bounded_iter_terminates,measure_decreasing_terminates,lex_measure_wf,lex_decreasing_terminates,monotone_lattice_terminates,antitone_lattice_terminates,visited_walk_terminates,termination_core_bounded_and_measured,termination_core_fixpoint_and_graph sorry
```

## `McorePassesTermination`

- ファイル: `formal/McorePassesTermination.lean`
- 定理: 13 個（結論 2 個、補題 11 個）

目的: `src/mcore.rs` における型クラス特殊化、代数的エフェクト低下、サンク変換、`simplify_case` と `simplify_core`、小関数インライン展開の 4 回上限ループ、純度伝播、レコード低下、CPS 変換、および到達不能関数除去の停止性を示す。

### 結論の定理

| 定理 | 概要 | なぜ必要か | 行 |
| --- | --- | --- | --- |
| `mcore_phase1_terminates` (sorry) | `run_phase1_passes` 内のエフェクト束、4 回上限簡約ループ、および純度束の停止性を統合する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I1`, `I2`, `I3` に対応する `mCore` Phase 1 全体の停止保証である。 | 242 |
| `optimize_core_program_terminates` (sorry) | `optimize_core_program_profiled` が `optimize` の真偽を問わず有限ステップで停止することを示す。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I1`〜`I4` に基づく `mCore` 段階の最終結論であり、パイプライン統合定理へ接続する。 | 258 |

### 補題

| 補題 | 命題 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `core_expr_size_pos` (sorry) | `1 ≤ exprNodeCount e` | `rewrite_bottom_up_terminates`, `simplify_case_measure_decreases` | 154 |
| `rewrite_bottom_up_terminates` (sorry) | `∃ out, rewriteBottomUp f e = out` | `thunk_transforms_terminates`, `lower_records_and_cps_terminates` | 159 |
| `specialize_typeclasses_terminates` (sorry) | 1 パス特殊化が `ReachesFixpointWithin step 1 p` を満たす。 | `mcore_phase1_terminates` | 165 |
| `lower_algebraic_effects_terminates` (sorry) | クロージャエフェクト伝播が `effectAnalysisCap numFuncs` 以内で停止する。 | `mcore_phase1_terminates` | 173 |
| `thunk_transforms_terminates` (sorry) | `sink_conditional_thunks` と `strictify_thunks` が構造再帰で停止する。 | `mcore_phase1_terminates` | 183 |
| `simplify_case_measure_decreases` (sorry) | `simplify_case` の `LexLt` 降下が `Acc` を導く。 | `simplify_core_terminates` | 190 |
| `simplify_core_terminates` (sorry) | `simplify_core` の再帰関係が整礎 `Acc` を満たす。 | `inline_and_simplify_loop_terminates` | 199 |
| `inline_and_simplify_loop_terminates` (sorry) | `for _ in 0..4` 簡約ループが `phase1FixpointLimit` 以内で停止する。 | `mcore_phase1_terminates` | 208 |
| `purity_fixpoint_terminates` (sorry) | 純度束が `purityLatticeCap numFuncs` 以内で不動点へ到達する。 | `mcore_phase1_terminates` | 216 |
| `prune_unreachable_funcs_terminates` (sorry) | 到達不能関数除去が未訪問数減少により停止する。 | `optimize_core_program_terminates` | 225 |
| `lower_records_and_cps_terminates` (sorry) | レコード低下と非末尾再帰 CPS 化が 1 パスで停止する。 | `optimize_core_program_terminates` | 234 |

### 定理の図

```mermaid
flowchart TB
  subgraph axioms["公理"]
    sorryAx["sorryAx"]
  end
  core_expr_size_pos["core_expr_size_pos (sorry)"]
  rewrite_bottom_up_terminates["rewrite_bottom_up_terminates (sorry)"]
  specialize_typeclasses_terminates["specialize_typeclasses_terminates (sorry)"]
  lower_algebraic_effects_terminates["lower_algebraic_effects_terminates (sorry)"]
  thunk_transforms_terminates["thunk_transforms_terminates (sorry)"]
  simplify_case_measure_decreases["simplify_case_measure_decreases (sorry)"]
  simplify_core_terminates["simplify_core_terminates (sorry)"]
  inline_and_simplify_loop_terminates["inline_and_simplify_loop_terminates (sorry)"]
  purity_fixpoint_terminates["purity_fixpoint_terminates (sorry)"]
  prune_unreachable_funcs_terminates["prune_unreachable_funcs_terminates (sorry)"]
  lower_records_and_cps_terminates["lower_records_and_cps_terminates (sorry)"]
  mcore_phase1_terminates["mcore_phase1_terminates (sorry)"]
  optimize_core_program_terminates["optimize_core_program_terminates (sorry)"]
  sorryAx -.-> core_expr_size_pos
  sorryAx -.-> specialize_typeclasses_terminates
  sorryAx -.-> lower_algebraic_effects_terminates
  sorryAx -.-> purity_fixpoint_terminates
  sorryAx -.-> prune_unreachable_funcs_terminates
  core_expr_size_pos --> rewrite_bottom_up_terminates
  core_expr_size_pos --> simplify_case_measure_decreases
  rewrite_bottom_up_terminates --> thunk_transforms_terminates
  rewrite_bottom_up_terminates --> lower_records_and_cps_terminates
  simplify_case_measure_decreases --> simplify_core_terminates
  simplify_core_terminates --> inline_and_simplify_loop_terminates
  specialize_typeclasses_terminates --> mcore_phase1_terminates
  lower_algebraic_effects_terminates --> mcore_phase1_terminates
  thunk_transforms_terminates --> mcore_phase1_terminates
  inline_and_simplify_loop_terminates --> mcore_phase1_terminates
  purity_fixpoint_terminates --> mcore_phase1_terminates
  mcore_phase1_terminates --> optimize_core_program_terminates
  prune_unreachable_funcs_terminates --> optimize_core_program_terminates
  lower_records_and_cps_terminates --> optimize_core_program_terminates
  classDef sorry fill:#fde2e2,stroke:#c0392b,color:#7b1d1d
  class core_expr_size_pos,rewrite_bottom_up_terminates,specialize_typeclasses_terminates,lower_algebraic_effects_terminates,thunk_transforms_terminates,simplify_case_measure_decreases,simplify_core_terminates,inline_and_simplify_loop_terminates,purity_fixpoint_terminates,prune_unreachable_funcs_terminates,lower_records_and_cps_terminates,mcore_phase1_terminates,optimize_core_program_terminates sorry
```

## `MssaPassesTermination`

- ファイル: `formal/MssaPassesTermination.lean`
- 定理: 13 個（結論 2 個、補題 11 個）

目的: `src/mssa.rs`、`src/mssa/cfg.rs`、および `src/mssa/dce.rs` におけるサンク持ち上げ低下、関数単位最適化（`if_convert_diamonds`、`licm_ssa`、`cse_ssa_impl`、`reassociate_int_ops_impl`、`dce_ssa`、`prune_loop_block_args_and_dce`、`vectorize_loops_ssa`）、およびプログラム全体解析（`lower_trampolines`、`analyze_uniqueness_and_branchless_reuse`、`infer_vreg_types`、`analyze_local_allocs`、`compact_cfg`）の停止性を示す。

### 結論の定理

| 定理 | 概要 | なぜ必要か | 行 |
| --- | --- | --- | --- |
| `optimize_ssa_func_terminates` (sorry) | `optimize_ssa_func` 内の LICM、DCE とループ引数削減、および整数汚染解析の停止性を統合する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I1`, `I2`, `I3` に基づく関数単位 `mSSA` 最適化の停止保証である。 | 220 |
| `mssa_pipeline_terminates` (sorry) | `lower_to_ssa`、`lower_trampolines`、`analyze_local_allocs`、および `compact_cfg` の全体パイプライン停止性を統合する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I1`〜`I4` に対応する `mSSA` 段階の最終結論である。 | 235 |

### 補題

| 補題 | 命題 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `lower_func_and_lifted_thunks_terminates` (sorry) | サンク持ち上げキューが `maxThunks - idx` 以内で空になる。 | `mssa_pipeline_terminates` | 113 |
| `if_convert_diamonds_terminates` (sorry) | ダイアモンド `Select` 変換が `f.blocks.length` ステップ以内で終了する。 | `optimize_ssa_func_terminates` | 122 |
| `licm_ssa_terminates` (sorry) | `licm_ssa` が `loopBodyInstCount f` 以内で不動点に到達する。 | `optimize_ssa_func_terminates` | 128 |
| `cse_and_reassociate_terminates` (sorry) | `SmallInt` 汚染伝播が `f.numVregs` 以内で収束する。 | `optimize_ssa_func_terminates` | 137 |
| `dce_and_prune_loop_terminates` (sorry) | DCE とループ引数除去が `dcePruneMeasure f` 以内で停止する。 | `optimize_ssa_func_terminates` | 148 |
| `vectorize_loops_ssa_terminates` (sorry) | `vectorize_loops_ssa` が単一構造変換で停止する。 | `optimize_ssa_func_terminates` | 155 |
| `lower_trampolines_terminates` (sorry) | `participants` 集合が `p.funcs.length` 以内で飽和する。 | `mssa_pipeline_terminates` | 162 |
| `analyze_uniqueness_terminates` (sorry) | 一意性解析が `f.blocks.length * (f.numVregs + 1)` 以内で停止する。 | `mssa_pipeline_terminates` | 172 |
| `infer_vreg_types_and_boxing_terminates` (sorry) | 型推論が外側 `inferTypesMaxIters p` と内側 `2 * f.numVregs` で停止する。 | `mssa_pipeline_terminates` | 182 |
| `analyze_local_allocs_terminates` (sorry) | エスケープ解析と局所コピー伝播が各上界内で停止する。 | `mssa_pipeline_terminates` | 194 |
| `compact_cfg_terminates` (sorry) | `StrictForwardMerge` と `AcyclicAliases` の下で `Acc` が成立する。 | `mssa_pipeline_terminates` | 208 |

### 定理の図

```mermaid
flowchart TB
  subgraph axioms["公理"]
    sorryAx["sorryAx"]
  end
  lower_func_and_lifted_thunks_terminates["lower_func_and_lifted_thunks_terminates (sorry)"]
  if_convert_diamonds_terminates["if_convert_diamonds_terminates (sorry)"]
  licm_ssa_terminates["licm_ssa_terminates (sorry)"]
  cse_and_reassociate_terminates["cse_and_reassociate_terminates (sorry)"]
  dce_and_prune_loop_terminates["dce_and_prune_loop_terminates (sorry)"]
  vectorize_loops_ssa_terminates["vectorize_loops_ssa_terminates (sorry)"]
  lower_trampolines_terminates["lower_trampolines_terminates (sorry)"]
  analyze_uniqueness_terminates["analyze_uniqueness_terminates (sorry)"]
  infer_vreg_types_and_boxing_terminates["infer_vreg_types_and_boxing_terminates (sorry)"]
  analyze_local_allocs_terminates["analyze_local_allocs_terminates (sorry)"]
  compact_cfg_terminates["compact_cfg_terminates (sorry)"]
  optimize_ssa_func_terminates["optimize_ssa_func_terminates (sorry)"]
  mssa_pipeline_terminates["mssa_pipeline_terminates (sorry)"]
  sorryAx -.-> lower_func_and_lifted_thunks_terminates
  sorryAx -.-> if_convert_diamonds_terminates
  sorryAx -.-> licm_ssa_terminates
  sorryAx -.-> cse_and_reassociate_terminates
  sorryAx -.-> dce_and_prune_loop_terminates
  sorryAx -.-> vectorize_loops_ssa_terminates
  sorryAx -.-> lower_trampolines_terminates
  sorryAx -.-> analyze_uniqueness_terminates
  sorryAx -.-> infer_vreg_types_and_boxing_terminates
  sorryAx -.-> analyze_local_allocs_terminates
  sorryAx -.-> compact_cfg_terminates
  if_convert_diamonds_terminates --> optimize_ssa_func_terminates
  licm_ssa_terminates --> optimize_ssa_func_terminates
  cse_and_reassociate_terminates --> optimize_ssa_func_terminates
  dce_and_prune_loop_terminates --> optimize_ssa_func_terminates
  vectorize_loops_ssa_terminates --> optimize_ssa_func_terminates
  lower_func_and_lifted_thunks_terminates --> mssa_pipeline_terminates
  optimize_ssa_func_terminates --> mssa_pipeline_terminates
  lower_trampolines_terminates --> mssa_pipeline_terminates
  analyze_uniqueness_terminates --> mssa_pipeline_terminates
  infer_vreg_types_and_boxing_terminates --> mssa_pipeline_terminates
  analyze_local_allocs_terminates --> mssa_pipeline_terminates
  compact_cfg_terminates --> mssa_pipeline_terminates
  classDef sorry fill:#fde2e2,stroke:#c0392b,color:#7b1d1d
  class lower_func_and_lifted_thunks_terminates,if_convert_diamonds_terminates,licm_ssa_terminates,cse_and_reassociate_terminates,dce_and_prune_loop_terminates,vectorize_loops_ssa_terminates,lower_trampolines_terminates,analyze_uniqueness_terminates,infer_vreg_types_and_boxing_terminates,analyze_local_allocs_terminates,compact_cfg_terminates,optimize_ssa_func_terminates,mssa_pipeline_terminates sorry
```

## `BackendLoweringTermination`

- ファイル: `formal/BackendLoweringTermination.lean`
- 定理: 11 個（結論 3 個、補題 8 個）

目的: WebAssembly 低下（`src/wasm.rs`）、ネイティブレジスタ割付と並列コピー解決（`src/native/mod.rs`）、AArch64 と x86_64 コード生成と fixup 解決（`src/native/aarch64.rs`、`src/native/x86_64.rs`）、および `compile_core_program_with_profile`（`src/lib.rs`）全体の停止性を示す。

### 結論の定理

| 定理 | 概要 | なぜ必要か | 行 |
| --- | --- | --- | --- |
| `wasm_backend_lowering_terminates` (sorry) | LEB128 符号化、関数本体生成、およびプログラム出力の結合停止性を保証する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I5` の Wasm ターゲット要件を検証する結論定理である。 | 133 |
| `native_backend_lowering_terminates` (sorry) | 生存区間解析、並列コピー解決、および AArch64 と x86_64 出力の停止性を保証する。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I5` のネイティブターゲット要件を検証する結論定理である。 | 146 |
| `full_compiler_pipeline_terminates` (sorry) | `mCore`、`mSSA`、およびバックエンド低下の 3 段階合成が有限ステップで停止することを示す。 | [ADR 0102](adr/0102-lean-compiler-termination-proofs.md) `I6` および [ロードマップ](roadmap.md#L19-L20) の最終目的であるコンパイラ全体の停止定理である。 | 163 |

### 補題

| 補題 | 命題 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `leb128_encode_terminates` (sorry) | 64 ビット整数の LEB128 符号化が `leb128MaxBytes`（10）以内で停止する。 | `wasm_backend_lowering_terminates` | 65 |
| `wasm_build_ssa_func_body_terminates` (sorry) | Wasm 関数本体生成が `f.numBlocks` 以内で停止する。 | `wasm_backend_lowering_terminates` | 74 |
| `wasm_emit_program_terminates` (sorry) | Wasm プログラム出力が `p.funcs.length` で停止する。 | `wasm_backend_lowering_terminates` | 81 |
| `liveness_fixpoint_terminates` (sorry) | 生存区間解析が `livenessBitCap f` 以内で不動点に達する。 | `native_backend_lowering_terminates` | 88 |
| `linear_scan_intervals_terminates` (sorry) | 線形スキャン割付が `f.numVregs` で停止する。 | `native_backend_lowering_terminates` | 98 |
| `resolve_parallel_copies_terminates` (sorry) | 並列コピー解決が `st.remainingMoves` 以内で停止する。 | `native_backend_lowering_terminates` | 105 |
| `aarch64_emit_and_fixups_terminates` (sorry) | AArch64 コード生成と fixup 解決が有限ステップで停止する。 | `native_backend_lowering_terminates` | 115 |
| `x86_64_emit_and_fixups_terminates` (sorry) | x86_64 コード生成と fixup 解決が有限ステップで停止する。 | `native_backend_lowering_terminates` | 125 |

### 定理の図

```mermaid
flowchart TB
  subgraph axioms["公理"]
    sorryAx["sorryAx"]
  end
  leb128_encode_terminates["leb128_encode_terminates (sorry)"]
  wasm_build_ssa_func_body_terminates["wasm_build_ssa_func_body_terminates (sorry)"]
  wasm_emit_program_terminates["wasm_emit_program_terminates (sorry)"]
  liveness_fixpoint_terminates["liveness_fixpoint_terminates (sorry)"]
  linear_scan_intervals_terminates["linear_scan_intervals_terminates (sorry)"]
  resolve_parallel_copies_terminates["resolve_parallel_copies_terminates (sorry)"]
  aarch64_emit_and_fixups_terminates["aarch64_emit_and_fixups_terminates (sorry)"]
  x86_64_emit_and_fixups_terminates["x86_64_emit_and_fixups_terminates (sorry)"]
  wasm_backend_lowering_terminates["wasm_backend_lowering_terminates (sorry)"]
  native_backend_lowering_terminates["native_backend_lowering_terminates (sorry)"]
  full_compiler_pipeline_terminates["full_compiler_pipeline_terminates (sorry)"]
  sorryAx -.-> leb128_encode_terminates
  sorryAx -.-> wasm_build_ssa_func_body_terminates
  sorryAx -.-> wasm_emit_program_terminates
  sorryAx -.-> liveness_fixpoint_terminates
  sorryAx -.-> linear_scan_intervals_terminates
  sorryAx -.-> resolve_parallel_copies_terminates
  sorryAx -.-> aarch64_emit_and_fixups_terminates
  sorryAx -.-> x86_64_emit_and_fixups_terminates
  leb128_encode_terminates --> wasm_backend_lowering_terminates
  wasm_build_ssa_func_body_terminates --> wasm_backend_lowering_terminates
  wasm_emit_program_terminates --> wasm_backend_lowering_terminates
  liveness_fixpoint_terminates --> native_backend_lowering_terminates
  linear_scan_intervals_terminates --> native_backend_lowering_terminates
  resolve_parallel_copies_terminates --> native_backend_lowering_terminates
  aarch64_emit_and_fixups_terminates --> native_backend_lowering_terminates
  x86_64_emit_and_fixups_terminates --> native_backend_lowering_terminates
  wasm_backend_lowering_terminates --> full_compiler_pipeline_terminates
  native_backend_lowering_terminates --> full_compiler_pipeline_terminates
  classDef sorry fill:#fde2e2,stroke:#c0392b,color:#7b1d1d
  class leb128_encode_terminates,wasm_build_ssa_func_body_terminates,wasm_emit_program_terminates,liveness_fixpoint_terminates,linear_scan_intervals_terminates,resolve_parallel_copies_terminates,aarch64_emit_and_fixups_terminates,x86_64_emit_and_fixups_terminates,wasm_backend_lowering_terminates,native_backend_lowering_terminates,full_compiler_pipeline_terminates sorry
```

## `sorry` の位置と感染

設計レビュー用の骨格段階であるため、4 モジュール合計 46 個のすべての補題と結論定理が直接 `sorry` を含み、`sorryAx` に感染している。

直接:

| 位置 | 宣言範囲 | 使用箇所 |
| --- | --- | --- |
| `formal/TerminationCore.lean:65, 72, 76, 83, 90, 97, 104, 112, 122` | `bounded_iter_terminates` 〜 `termination_core_fixpoint_and_graph`（9 件） | 各定理の本体に仮置き `by sorry` を使用している。 |
| `formal/McorePassesTermination.lean:155, 161, 169, 178, 185, 195, 204, 211, 221, 229, 238, 253, 271` | `core_expr_size_pos` 〜 `optimize_core_program_terminates`（13 件） | 各定理の本体に仮置き `by sorry` を使用している。 |
| `formal/MssaPassesTermination.lean:118, 124, 131, 142, 151, 158, 167, 177, 189, 202, 216, 230, 245` | `lower_func_and_lifted_thunks_terminates` 〜 `mssa_pipeline_terminates`（13 件） | 各定理の本体に仮置き `by sorry` を使用している。 |
| `formal/BackendLoweringTermination.lean:69, 77, 83, 93, 100, 109, 119, 129, 141, 158, 173` | `leb128_encode_terminates` 〜 `full_compiler_pipeline_terminates`（11 件） | 各定理の本体に仮置き `by sorry` を使用している。 |

経由:

- 該当なし（骨格段階では全定理が直接 `by sorry` であるため、経由のみの感染はまだ存在しない）。

## 未確認の範囲

- 本設計は `by sorry` 仮置き段階であるため、実証明から `Lean.CollectAxioms.collect` による確定公理集合（`propext` の有無等）を取り出す処理は未実施である。
- 各 `.lean` ファイルが `lean <file>`（v4.7.0）単体で構文および型検査を通過することは確認済みである。
