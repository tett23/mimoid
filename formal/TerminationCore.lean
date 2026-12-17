/-
  Core termination measures and generic termination lemmas for the mimoid
  compiler pipeline (ADR 0102).

  This module is self-contained and compiles directly with `lean` (v4.7.0)
  without requiring `LEAN_PATH` or external packages.
-/

namespace Mimoid.TerminationCore

/-- Bounded loop state after running `step` at most `fuel` times. -/
def iterWithFuel {α : Type} (step : α → Option α) : Nat → α → α
  | 0, x => x
  | n + 1, x =>
    match step x with
    | none => x
    | some x' => iterWithFuel step n x'

/-- Bounded-iteration predicate: execution stops at a fixpoint or hits `fuel`. -/
def TerminatesWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, (iterWithFuel step k x = iterWithFuel step fuel x) ∧
    (k = fuel ∨ step (iterWithFuel step k x) = none)

/-- Fixpoint-termination predicate: execution reaches `step _ = none` within
    at most `fuel` steps without exhausting `fuel` prematurely. -/
def ReachesFixpointWithin {α : Type} (step : α → Option α) (fuel : Nat) (x : α) : Prop :=
  ∃ k ≤ fuel, step (iterWithFuel step k x) = none

/-- Abstract strictly decreasing measure condition on a transition function. -/
def StrictlyDecreasing {α : Type} (measure : α → Nat) (step : α → Option α) : Prop :=
  ∀ x x', step x = some x' → measure x' < measure x

/-- Lexicographic order on `Nat × Nat` used for nested AST/CFG transformations. -/
def LexLt (a b : Nat × Nat) : Prop :=
  a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 < b.2)

/-- Strict lexicographic decrease condition on `Nat × Nat`. -/
def LexDecreasing {α : Type} (measure : α → Nat × Nat) (step : α → Option α) : Prop :=
  ∀ x x', step x = some x' → LexLt (measure x') (measure x)

/-- Monotone ascending chain on a bounded `Nat` rank `0..cap`. -/
def MonotoneBounded {α : Type} (rank : α → Nat) (cap : Nat) (step : α → Option α) : Prop :=
  (∀ x, rank x ≤ cap) ∧
  (∀ x x', step x = some x' → rank x < rank x')

/-- Antitone descending chain on a `Nat` rank. -/
def AntitoneBounded {α : Type} (rank : α → Nat) (step : α → Option α) : Prop :=
  ∀ x x', step x = some x' → rank x' < rank x

/-- State of a graph walk over `numNodes` vertices with a visited mask. -/
structure WalkState where
  numNodes : Nat
  visitedCount : Nat
  h_bound : visitedCount ≤ numNodes

/-- Every step strictly increases `visitedCount` while keeping `numNodes` fixed. -/
def WalkProgress (step : WalkState → Option WalkState) : Prop :=
  ∀ s s', step s = some s' →
    s'.numNodes = s.numNodes ∧ s.visitedCount < s'.visitedCount

/-- Leaf lemma (ADR 0102 I1): any explicit `for _ in 0..fuel` loop terminates
    within `fuel` steps. -/
theorem bounded_iter_terminates {α : Type} (step : α → Option α) (fuel : Nat) (x : α) :
    TerminatesWithin step fuel x := by
  sorry

/-- Leaf lemma (ADR 0102 I2): a transition system with a strictly decreasing
    `Nat` measure reaches a fixpoint within `measure x` steps. -/
theorem measure_decreasing_terminates {α : Type} (measure : α → Nat)
    (step : α → Option α) (h_dec : StrictlyDecreasing measure step) (x : α) :
    ReachesFixpointWithin step (measure x) x := by
  sorry

/-- Leaf lemma (ADR 0102 I2): `LexLt` on `Nat × Nat` is well-founded. -/
theorem lex_measure_wf : WellFounded LexLt := by
  sorry

/-- Leaf lemma (ADR 0102 I2): any `LexDecreasing` transition relation is
    well-founded and terminates from every initial state. -/
theorem lex_decreasing_terminates {α : Type} (measure : α → Nat × Nat)
    (step : α → Option α) (h_lex : LexDecreasing measure step) (x : α) :
    Acc (fun b a => step a = some b) x := by
  sorry

/-- Leaf lemma (ADR 0102 I3): a monotone fixpoint loop with `rank ≤ cap`
    reaches a fixpoint within `cap - rank x` steps. -/
theorem monotone_lattice_terminates {α : Type} (rank : α → Nat) (cap : Nat)
    (step : α → Option α) (h_mono : MonotoneBounded rank cap step) (x : α) :
    ReachesFixpointWithin step (cap - rank x) x := by
  sorry

/-- Leaf lemma (ADR 0102 I3): an antitone fixpoint loop reaches a fixpoint
    within `rank x` steps. -/
theorem antitone_lattice_terminates {α : Type} (rank : α → Nat)
    (step : α → Option α) (h_anti : AntitoneBounded rank step) (x : α) :
    ReachesFixpointWithin step (rank x) x := by
  sorry

/-- Leaf lemma (ADR 0102 I4): a graph walk with visited marks reaches a
    fixpoint within `s.numNodes - s.visitedCount` steps. -/
theorem visited_walk_terminates (step : WalkState → Option WalkState)
    (h_prog : WalkProgress step) (s : WalkState) :
    ReachesFixpointWithin step (s.numNodes - s.visitedCount) s := by
  sorry

/-- Conclusion theorem: bounded iteration and measure descent both guarantee
    finite-step termination. -/
theorem termination_core_bounded_and_measured {α : Type} (measure : α → Nat)
    (step : α → Option α) (fuel : Nat) (x : α)
    (h_dec : StrictlyDecreasing measure step) :
    TerminatesWithin step fuel x ∧ ReachesFixpointWithin step (measure x) x := by
  sorry

/-- Conclusion theorem: monotone lattice fixpoints and visited graph walks
    reach fixpoints in finite steps. -/
theorem termination_core_fixpoint_and_graph {α : Type} (rank : α → Nat) (cap : Nat)
    (stepA : α → Option α) (stepW : WalkState → Option WalkState)
    (h_mono : MonotoneBounded rank cap stepA) (h_prog : WalkProgress stepW)
    (x : α) (s : WalkState) :
    ReachesFixpointWithin stepA (cap - rank x) x ∧
    ReachesFixpointWithin stepW (s.numNodes - s.visitedCount) s := by
  sorry

end Mimoid.TerminationCore
