/-
  Termination model and proof skeleton for mSSA lowering, optimization,
  type inference, uniqueness analysis, and CFG compaction (`src/mssa.rs`,
  `src/mssa/cfg.rs`, `src/mssa/dce.rs`, ADR 0102).

  This module is self-contained and compiles directly with `lean` (v4.7.0)
  without requiring `LEAN_PATH` or external packages.
-/

namespace Mimoid.MssaPasses

/-- Bounded execution helper matching `TerminationCore.iterWithFuel`. -/
def iterWithFuel {α : Type} (step : α → Option α) : Nat → α → α
  | 0, x => x
  | n + 1, x =>
    match step x with
    | none => x
    | some x' => iterWithFuel step n x'

/-- Bounded-iteration predicate for explicit `for _ in 0..fuel` loops. -/
def TerminatesWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, (iterWithFuel step k x = iterWithFuel step fuel x) ∧
    (k = fuel ∨ step (iterWithFuel step k x) = none)

/-- Fixpoint-termination predicate for `while`/`loop` passes. -/
def ReachesFixpointWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, step (iterWithFuel step k x) = none

/-- Value representation lattice matching `ValType` (`src/builtins.rs`, `src/lib.rs:1024-1036`). -/
inductive ValType where
  | unknown
  | scalar
  | heapPtr
  | smallInt
  | hostOpaque
  | float64
  | bytes
  | simd128
  | simd256
  deriving DecidableEq, Repr

/-- Abstract SSA block matching `SsaBlock` (`src/mssa.rs:67-72`). -/
structure SsaBlock where
  id : Nat
  paramCount : Nat
  instCount : Nat
  isTerminal : Bool
  targets : List Nat

/-- Abstract SSA function matching `SsaFunc` (`src/mssa.rs:51-64`). -/
structure SsaFunc where
  name : String
  blocks : List SsaBlock
  numVregs : Nat

/-- Abstract SSA program matching `SsaProgram` (`src/mssa.rs:43-48`). -/
structure SsaProgram where
  funcs : List SsaFunc

/-- Total instruction count across all blocks of an `SsaFunc`. -/
def funcInstCount (f : SsaFunc) : Nat :=
  f.blocks.foldl (fun acc b => acc + b.instCount) 0

/-- Total instruction count in blocks `1..n` (`licm_ssa` `src/mssa.rs:3105-3134`). -/
def loopBodyInstCount (f : SsaFunc) : Nat :=
  (f.blocks.drop 1).foldl (fun acc b => acc + b.instCount) 0

/-- Total block parameters across all blocks (`prune_loop_block_args_and_dce`
    `src/mssa.rs:3977-3994`). -/
def funcBlockParamCount (f : SsaFunc) : Nat :=
  f.blocks.foldl (fun acc b => acc + b.paramCount) 0

/-- Measure for `dce_ssa` and `prune_loop_block_args_and_dce`: strictly shrinks
    whenever an instruction or block parameter is eliminated. -/
def dcePruneMeasure (f : SsaFunc) : Nat :=
  funcInstCount f + funcBlockParamCount f

/-- Iteration bound `max_iters = program.funcs.len() * 2 + 4` in
    `infer_vreg_types` (`src/mssa.rs:5204-5205`). -/
def inferTypesMaxIters (p : SsaProgram) : Nat :=
  p.funcs.length * 2 + 4

/-- `Forward` state tags from `forwarding_targets` (`src/mssa/cfg.rs:7-13`). -/
inductive ForwardState where
  | keep
  | pending (target : Nat)
  | visiting
  | cycle
  | redirect (dest : Nat)
  deriving DecidableEq, Repr

/-- Merge-chain invariant from `compact_func` (`src/mssa/cfg.rs:51`):
    every merge edge strictly increases block index (`target > id`). -/
def StrictForwardMerge (mergeNext : Nat → Option Nat) (numBlocks : Nat) : Prop :=
  ∀ id tgt, id < numBlocks → mergeNext id = some tgt → id < tgt ∧ tgt < numBlocks

/-- Acyclic alias forest invariant for `resolve_alias` (`src/mssa/cfg.rs:208-219`). -/
def AcyclicAliases (aliases : Nat → Nat) (n : Nat) : Prop :=
  ∃ rank : Nat → Nat, ∀ r < n, aliases r ≠ r → rank (aliases r) < rank r

/-- State of thunk lifting in `lower_to_ssa_profiled_with_worklist_and_simd`
    (`src/mssa.rs:544-580`). -/
structure ThunkQueueState where
  idx : Nat
  liftedLen : Nat
  maxThunks : Nat
  h_idx : idx ≤ liftedLen
  h_cap : liftedLen ≤ maxThunks

/-- Leaf lemma (ADR 0102 I2): `lower_to_ssa_profiled_with_worklist_and_simd`
    (`src/mssa.rs:545-580`) drains `while idx < lifted_thunks.len()` in at
    most `maxThunks - idx` steps because `liftedLen ≤ maxThunks`. -/
theorem lower_func_and_lifted_thunks_terminates
    (step : ThunkQueueState → Option ThunkQueueState) (st : ThunkQueueState)
    (h_prog : ∀ s s', step s = some s' →
      s'.maxThunks = s.maxThunks ∧ s.idx < s'.idx) :
    ReachesFixpointWithin step (st.maxThunks - st.idx) st := by
  sorry

/-- Leaf lemma (ADR 0102 I1): `if_convert_diamonds` (`src/mssa.rs:2582-2642`)
    performs a single bounded pass over `0..f.blocks.length`. -/
theorem if_convert_diamonds_terminates (step : SsaFunc → Option SsaFunc) (f : SsaFunc) :
    TerminatesWithin step f.blocks.length f := by
  sorry

/-- Leaf lemma (ADR 0102 I2): `licm_ssa` (`src/mssa.rs:3022-3146`) strictly
    decreases `loopBodyInstCount` on every `while changed` iteration (`3105-3134`). -/
theorem licm_ssa_terminates (step : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_dec : ∀ g g', step g = some g' → loopBodyInstCount g' < loopBodyInstCount g) :
    ReachesFixpointWithin step (loopBodyInstCount f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I1, I3): `cse_ssa_impl` (`src/mssa.rs:3271`),
    `compute_small_int_taint` (`src/mssa.rs:4044`), and
    `reassociate_int_ops_impl` (`src/mssa.rs:4131`) reach a taint fixpoint
    within `f.numVregs` steps followed by single CFG passes. -/
theorem cse_and_reassociate_terminates (taintRank : SsaFunc → Nat)
    (taintStep : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_cap : ∀ g, taintRank g ≤ f.numVregs)
    (h_inc : ∀ g g', taintStep g = some g' → taintRank g < taintRank g') :
    ReachesFixpointWithin taintStep (f.numVregs - taintRank f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I2): `dce_ssa` (`src/mssa.rs:3702-3726`),
    `dce::eliminate_with_worklist` (`src/mssa/dce.rs:21-74`), and
    `prune_loop_block_args_and_dce` (`src/mssa.rs:3977-3994`) strictly decrease
    `dcePruneMeasure` on every iteration. -/
theorem dce_and_prune_loop_terminates (step : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_dec : ∀ g g', step g = some g' → dcePruneMeasure g' < dcePruneMeasure g) :
    ReachesFixpointWithin step (dcePruneMeasure f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I1): `vectorize_loops_ssa` (`src/mssa.rs:7708-7759`)
    is a single structural check and rewrite on `bb0 -> bb1 -> body -> bb1`. -/
theorem vectorize_loops_ssa_terminates (step : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_once : ∀ g g', step g = some g' → step g' = none) :
    ReachesFixpointWithin step 1 f := by
  sorry

/-- Leaf lemma (ADR 0102 I3): `lower_trampolines` (`src/mssa.rs:4545-4610`)
    monotonically grows `participants : BitSet` up to `p.funcs.length`. -/
theorem lower_trampolines_terminates (partCount : SsaProgram → Nat)
    (step : SsaProgram → Option SsaProgram) (p : SsaProgram)
    (h_cap : ∀ q, partCount q ≤ p.funcs.length)
    (h_inc : ∀ q q', step q = some q' → partCount q < partCount q') :
    ReachesFixpointWithin step (p.funcs.length - partCount p) p := by
  sorry

/-- Leaf lemma (ADR 0102 I3): `analyze_uniqueness_and_branchless_reuse`
    (`src/mssa.rs:7242-7330`) descends monotonically over per-block
    `Option<BTreeSet VReg>` lattice states within `f.blocks.length * (f.numVregs + 1)` steps. -/
theorem analyze_uniqueness_terminates (rank : SsaFunc → Nat)
    (step : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_dec : ∀ g g', step g = some g' → rank g' < rank g)
    (h_bound : rank f ≤ f.blocks.length * (f.numVregs + 1)) :
    ReachesFixpointWithin step (f.blocks.length * (f.numVregs + 1)) f := by
  sorry

/-- Leaf lemma (ADR 0102 I1, I3): `infer_vreg_types` (`src/mssa.rs:5159-5205`)
    terminates within `inferTypesMaxIters p` outer iterations, and
    `infer_func_vreg_types` (`5394-5405`) ascends a height-2 `ValType` lattice. -/
theorem infer_vreg_types_and_boxing_terminates
    (outerStep : SsaProgram → Option SsaProgram) (typeRank : SsaFunc → Nat)
    (innerStep : SsaFunc → Option SsaFunc) (p : SsaProgram) (f : SsaFunc)
    (h_cap : ∀ g, typeRank g ≤ 2 * f.numVregs)
    (h_inc : ∀ g g', innerStep g = some g' → typeRank g < typeRank g') :
    TerminatesWithin outerStep (inferTypesMaxIters p) p ∧
    ReachesFixpointWithin innerStep (2 * f.numVregs - typeRank f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I3): `analyze_local_allocs` (`src/mssa.rs:7643-7705`)
    monotonically shrinks `non_escaping_map` (`escapeRank`) and grows
    `local_regs` (`localCount`) up to `f.numVregs`. -/
theorem analyze_local_allocs_terminates (escapeRank : SsaProgram → Nat)
    (escapeStep : SsaProgram → Option SsaProgram) (localCount : SsaFunc → Nat)
    (copyStep : SsaFunc → Option SsaFunc) (p : SsaProgram) (f : SsaFunc)
    (h_esc_dec : ∀ q q', escapeStep q = some q' → escapeRank q' < escapeRank q)
    (h_loc_cap : ∀ g, localCount g ≤ f.numVregs)
    (h_loc_inc : ∀ g g', copyStep g = some g' → localCount g < localCount g') :
    ReachesFixpointWithin escapeStep (escapeRank p) p ∧
    ReachesFixpointWithin copyStep (f.numVregs - localCount f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I4): `compact_cfg` (`src/mssa/cfg.rs:15-219`)
    terminates via `Forward.visiting` cycle detection (`182-197`), strictly
    increasing merge chain indices (`51`, `83-101`), and acyclic
    `resolve_alias` (`208-219`). -/
theorem compact_cfg_terminates (f : SsaFunc) (mergeNext : Nat → Option Nat)
    (aliases : Nat → Nat)
    (h_merge : StrictForwardMerge mergeNext f.blocks.length)
    (h_alias : AcyclicAliases aliases f.numVregs) :
    (∀ id, id < f.blocks.length →
      Acc (fun next cur => mergeNext cur = some next) id) ∧
    (∀ r, r < f.numVregs →
      Acc (fun p c => aliases c ≠ c ∧ aliases c = p) r) := by
  sorry

/-- Conclusion theorem (ADR 0102 I1, I2, I3): `optimize_ssa_func`
    (`src/mssa.rs:604-632`) terminates on every finite `SsaFunc`. -/
theorem optimize_ssa_func_terminates
    (licmStep dceStep : SsaFunc → Option SsaFunc)
    (taintRank : SsaFunc → Nat) (taintStep : SsaFunc → Option SsaFunc) (f : SsaFunc)
    (h_licm : ∀ g g', licmStep g = some g' → loopBodyInstCount g' < loopBodyInstCount g)
    (h_dce : ∀ g g', dceStep g = some g' → dcePruneMeasure g' < dcePruneMeasure g)
    (h_taint_cap : ∀ g, taintRank g ≤ f.numVregs)
    (h_taint_inc : ∀ g g', taintStep g = some g' → taintRank g < taintRank g') :
    ReachesFixpointWithin licmStep (loopBodyInstCount f) f ∧
    ReachesFixpointWithin dceStep (dcePruneMeasure f) f ∧
    ReachesFixpointWithin taintStep (f.numVregs - taintRank f) f := by
  sorry

/-- Conclusion theorem (ADR 0102 I1, I2, I3, I4): the full mSSA pipeline
    (`lower_to_ssa`, `lower_trampolines`, `analyze_local_allocs`, `compact_cfg`
    in `src/lib.rs:858-878`) terminates on every finite `SsaProgram`. -/
theorem mssa_pipeline_terminates
    (partCount escapeRank : SsaProgram → Nat)
    (trampStep typeOuterStep escapeStep : SsaProgram → Option SsaProgram)
    (p : SsaProgram)
    (h_tramp_cap : ∀ q, partCount q ≤ p.funcs.length)
    (h_tramp_inc : ∀ q q', trampStep q = some q' → partCount q < partCount q')
    (h_esc_dec : ∀ q q', escapeStep q = some q' → escapeRank q' < escapeRank q) :
    ReachesFixpointWithin trampStep (p.funcs.length - partCount p) p ∧
    TerminatesWithin typeOuterStep (inferTypesMaxIters p) p ∧
    ReachesFixpointWithin escapeStep (escapeRank p) p := by
  sorry

end Mimoid.MssaPasses
