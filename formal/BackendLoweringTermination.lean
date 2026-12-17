/-
  Termination model and proof skeleton for Wasm and Native (AArch64, x86_64)
  backend lowering passes (`src/wasm.rs`, `src/native/mod.rs`,
  `src/native/aarch64.rs`, `src/native/x86_64.rs`, `src/lib.rs`, ADR 0102).

  This module is self-contained and compiles directly with `lean` (v4.7.0)
  without requiring `LEAN_PATH` or external packages.
-/

namespace Mimoid.BackendLowering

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

/-- Target backend kind matching `TargetTriple` (`src/lib.rs:889-903`). -/
inductive BackendTarget where
  | wasm32
  | wasmComponent
  | aarch64
  | x86_64
  deriving DecidableEq, Repr

/-- Abstract CFG summary for backend lowering. -/
structure BackendFunc where
  numBlocks : Nat
  totalInsts : Nat
  numVregs : Nat
  numFixups : Nat

/-- Abstract backend program summary. -/
structure BackendProgram where
  funcs : List BackendFunc

/-- Parallel register-to-register move state in `resolve_parallel_copies`
    (`src/native/mod.rs:528-555`). -/
structure ParallelCopyState where
  remainingMoves : Nat

/-- Maximum LEB128 bytes for a 64-bit value (`ceil(64 / 7) = 10`,
    `src/wasm.rs:1330-1366`). -/
def leb128MaxBytes : Nat := 10

/-- Maximum liveness `BitSet` iterations (`2 * nb * numVregs` bits,
    `src/native/mod.rs:271-290`). -/
def livenessBitCap (f : BackendFunc) : Nat :=
  2 * f.numBlocks * f.numVregs

/-- Leaf lemma (ADR 0102 I5): `write_u32_leb`, `write_i32_leb`, and
    `write_i64_leb` (`src/wasm.rs:1330-1366`) shift by 7 bits per iteration and
    reach `none` within `leb128MaxBytes` steps for any 64-bit integer. -/
theorem leb128_encode_terminates (step : Nat → Option Nat) (v : Nat)
    (h_shift : ∀ x x', step x = some x' → x' = x / 128 ∧ 0 < x)
    (h_u64 : v < 2 ^ 64) :
    ReachesFixpointWithin step leb128MaxBytes v := by
  sorry

/-- Leaf lemma (ADR 0102 I5): `build_ssa_func_body` and
    `emit_structured_control_flow` (`src/wasm.rs:5126-5335`) emit either a
    recognized structured CFG or a `br_table` loop over `0..f.numBlocks`. -/
theorem wasm_build_ssa_func_body_terminates (step : Nat → Option Nat) (f : BackendFunc)
    (h_step : ∀ i i', step i = some i' → i' < i) :
    ReachesFixpointWithin step f.numBlocks f.numBlocks := by
  sorry

/-- Leaf lemma (ADR 0102 I5): `emit_wasm_with_imports` (`src/wasm.rs:155`)
    emits all functions, static pools, and sections within `p.funcs.length` steps. -/
theorem wasm_emit_program_terminates (step : Nat → Option Nat) (p : BackendProgram) :
    TerminatesWithin step p.funcs.length p.funcs.length := by
  sorry

/-- Leaf lemma (ADR 0102 I3, I5): backward CFG liveness in
    `allocate_linear_scan_excluding` (`src/native/mod.rs:271-290`) grows
    `live_in`/`live_out` monotonically within `livenessBitCap f` updates. -/
theorem liveness_fixpoint_terminates (bitRank : BackendFunc → Nat)
    (step : BackendFunc → Option BackendFunc) (f : BackendFunc)
    (h_cap : ∀ g, bitRank g ≤ livenessBitCap f)
    (h_inc : ∀ g g', step g = some g' → bitRank g < bitRank g') :
    ReachesFixpointWithin step (livenessBitCap f - bitRank f) f := by
  sorry

/-- Leaf lemma (ADR 0102 I5): linear scan interval assignment
    (`src/native/mod.rs:292-481`) terminates in a single pass over live
    intervals (`≤ f.numVregs`). -/
theorem linear_scan_intervals_terminates (step : Nat → Option Nat) (f : BackendFunc) :
    TerminatesWithin step f.numVregs f.numVregs := by
  sorry

/-- Leaf lemma (ADR 0102 I2, I5): `resolve_parallel_copies`
    (`src/native/mod.rs:528-555`) strictly reduces `remainingMoves` on every
    acyclic removal (`532`) or cycle-breaking traversal (`541-549`). -/
theorem resolve_parallel_copies_terminates
    (step : ParallelCopyState → Option ParallelCopyState) (st : ParallelCopyState)
    (h_dec : ∀ s s', step s = some s' → s'.remainingMoves < s.remainingMoves) :
    ReachesFixpointWithin step st.remainingMoves st := by
  sorry

/-- Leaf lemma (ADR 0102 I5): `emit_aarch64_program_with_options`
    (`src/native/aarch64.rs:679`), `emit_ssa_func` (`4143`), and
    `ArmAsm::resolve_fixups` (`91-121`) terminate within `f.numBlocks` and
    `f.numFixups` emitter steps. -/
theorem aarch64_emit_and_fixups_terminates (blockStep fixupStep : Nat → Option Nat)
    (f : BackendFunc) :
    TerminatesWithin blockStep f.numBlocks f.numBlocks ∧
    TerminatesWithin fixupStep f.numFixups f.numFixups := by
  sorry

/-- Leaf lemma (ADR 0102 I5): `emit_x86_64_program_with_options`
    (`src/native/x86_64.rs:692`), `emit_ssa_func` (`3940`), and
    `X64Asm::resolve_fixups` (`87-97`) terminate within `f.numBlocks` and
    `f.numFixups` emitter steps. -/
theorem x86_64_emit_and_fixups_terminates (blockStep fixupStep : Nat → Option Nat)
    (f : BackendFunc) :
    TerminatesWithin blockStep f.numBlocks f.numBlocks ∧
    TerminatesWithin fixupStep f.numFixups f.numFixups := by
  sorry

/-- Conclusion theorem (ADR 0102 I5): WebAssembly lowering (`src/wasm.rs`)
    terminates for every finite `BackendProgram` and 64-bit immediate. -/
theorem wasm_backend_lowering_terminates
    (lebStep funcStep progStep : Nat → Option Nat) (p : BackendProgram) (v : Nat)
    (h_shift : ∀ x x', lebStep x = some x' → x' = x / 128 ∧ 0 < x)
    (h_u64 : v < 2 ^ 64)
    (h_func : ∀ i i', funcStep i = some i' → i' < i) :
    ReachesFixpointWithin lebStep leb128MaxBytes v ∧
    TerminatesWithin progStep p.funcs.length p.funcs.length ∧
    (∀ f ∈ p.funcs, ReachesFixpointWithin funcStep f.numBlocks f.numBlocks) := by
  sorry

/-- Conclusion theorem (ADR 0102 I5): Native lowering for AArch64 and x86_64
    (`src/native/{mod,aarch64,x86_64}.rs`) terminates for every finite
    `BackendProgram`. -/
theorem native_backend_lowering_terminates
    (bitRank : BackendFunc → Nat) (liveStep : BackendFunc → Option BackendFunc)
    (copyStep : ParallelCopyState → Option ParallelCopyState)
    (emitStep fixupStep : Nat → Option Nat)
    (f : BackendFunc) (st : ParallelCopyState) (_target : BackendTarget)
    (h_cap : ∀ g, bitRank g ≤ livenessBitCap f)
    (h_inc : ∀ g g', liveStep g = some g' → bitRank g < bitRank g')
    (h_dec : ∀ s s', copyStep s = some s' → s'.remainingMoves < s.remainingMoves) :
    ReachesFixpointWithin liveStep (livenessBitCap f - bitRank f) f ∧
    ReachesFixpointWithin copyStep st.remainingMoves st ∧
    TerminatesWithin emitStep f.numBlocks f.numBlocks ∧
    TerminatesWithin fixupStep f.numFixups f.numFixups := by
  sorry

/-- Conclusion theorem (ADR 0102 I6): the end-to-end compilation pipeline
    `compile_core_program_with_profile` (`src/lib.rs:824-963`) terminates for
    every finite input program across all supported targets. -/
theorem full_compiler_pipeline_terminates
    (mcoreStep mssaStep backendStep : BackendProgram → Option BackendProgram)
    (mCoreMeasure mSsaMeasure mBackMeasure : BackendProgram → Nat)
    (p : BackendProgram) (_target : BackendTarget)
    (h_core : ∀ q q', mcoreStep q = some q' → mCoreMeasure q' < mCoreMeasure q)
    (h_mssa : ∀ q q', mssaStep q = some q' → mSsaMeasure q' < mSsaMeasure q)
    (h_back : ∀ q q', backendStep q = some q' → mBackMeasure q' < mBackMeasure q) :
    ReachesFixpointWithin mcoreStep (mCoreMeasure p) p ∧
    ReachesFixpointWithin mssaStep (mSsaMeasure p) p ∧
    ReachesFixpointWithin backendStep (mBackMeasure p) p := by
  sorry

end Mimoid.BackendLowering
