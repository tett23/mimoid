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
    TerminatesWithin step fuel x :=
  ⟨fuel, Nat.le_refl fuel, rfl, Or.inl rfl⟩

private theorem reaches_fixpoint_of_le {α : Type} (measure : α → Nat)
    (step : α → Option α) (h_dec : StrictlyDecreasing measure step) :
    ∀ (n : Nat) (x : α), measure x ≤ n → ReachesFixpointWithin step n x
  | 0, x, hx => by
    cases hstep : step x with
    | none => exact ⟨0, Nat.le_refl 0, hstep⟩
    | some x' =>
      have hlt : measure x' < measure x := h_dec x x' hstep
      exact False.elim (Nat.not_lt_zero _ (Nat.lt_of_lt_of_le hlt hx))
  | n + 1, x, hx => by
    cases hstep : step x with
    | none => exact ⟨0, Nat.zero_le (n + 1), hstep⟩
    | some x' =>
      have hlt : measure x' < measure x := h_dec x x' hstep
      have hle : measure x' ≤ n := Nat.le_of_lt_succ (Nat.lt_of_lt_of_le hlt hx)
      obtain ⟨k, hk, hnone⟩ := reaches_fixpoint_of_le measure step h_dec n x' hle
      refine ⟨k + 1, Nat.succ_le_succ hk, ?_⟩
      simpa [iterWithFuel, hstep] using hnone

/-- Leaf lemma (ADR 0102 I2): a transition system with a strictly decreasing
    `Nat` measure reaches a fixpoint within `measure x` steps. -/
theorem measure_decreasing_terminates {α : Type} (measure : α → Nat)
    (step : α → Option α) (h_dec : StrictlyDecreasing measure step) (x : α) :
    ReachesFixpointWithin step (measure x) x :=
  reaches_fixpoint_of_le measure step h_dec (measure x) x (Nat.le_refl (measure x))

private theorem lex_acc_aux : ∀ (a : Nat) (a' : Nat), a' ≤ a → ∀ (b : Nat), Acc LexLt (a', b)
  | 0, a', ha', b => by
    have ha0 : a' = 0 := Nat.eq_zero_of_le_zero ha'
    subst ha0
    induction b with
    | zero =>
      refine Acc.intro (0, 0) ?_
      intro y hy
      rcases hy with h1 | ⟨_, h2⟩
      · exact False.elim (Nat.not_lt_zero _ h1)
      · exact False.elim (Nat.not_lt_zero _ h2)
    | succ b ihb =>
      refine Acc.intro (0, b + 1) ?_
      intro y hy
      rcases hy with h1 | ⟨h1, h2⟩
      · exact False.elim (Nat.not_lt_zero _ h1)
      · have hle : y.2 ≤ b := Nat.le_of_lt_succ h2
        have h_acc : Acc LexLt (0, b) := ihb
        rcases Nat.eq_or_lt_of_le hle with heq | hlt
        · rw [show y = (0, b) from Prod.ext h1 heq]
          exact h_acc
        · exact Acc.inv h_acc (Or.inr ⟨h1, hlt⟩)
  | a + 1, a', ha', b => by
    rcases Nat.eq_or_lt_of_le ha' with rfl | hlt
    · induction b with
      | zero =>
        refine Acc.intro (a + 1, 0) ?_
        intro y hy
        rcases hy with h1 | ⟨_, h2⟩
        · exact lex_acc_aux a y.1 (Nat.le_of_lt_succ h1) y.2
        · exact False.elim (Nat.not_lt_zero _ h2)
      | succ b ihb =>
        refine Acc.intro (a + 1, b + 1) ?_
        intro y hy
        rcases hy with h1 | ⟨h1, h2⟩
        · exact lex_acc_aux a y.1 (Nat.le_of_lt_succ h1) y.2
        · have hle : y.2 ≤ b := Nat.le_of_lt_succ h2
          rcases Nat.eq_or_lt_of_le hle with heq | hlt2
          · rw [show y = (a + 1, b) from Prod.ext h1 heq]
            exact ihb
          · exact Acc.inv ihb (Or.inr ⟨h1, hlt2⟩)
    · exact lex_acc_aux a a' (Nat.le_of_lt_succ hlt) b

/-- Leaf lemma (ADR 0102 I2): `LexLt` on `Nat × Nat` is well-founded. -/
theorem lex_measure_wf : WellFounded LexLt :=
  WellFounded.intro (fun p => lex_acc_aux p.1 p.1 (Nat.le_refl p.1) p.2)

/-- Leaf lemma (ADR 0102 I2): any `LexDecreasing` transition relation is
    well-founded and terminates from every initial state. -/
theorem lex_decreasing_terminates {α : Type} (measure : α → Nat × Nat)
    (step : α → Option α) (h_lex : LexDecreasing measure step) (x : α) :
    Acc (fun b a => step a = some b) x := by
  have h_inv : Acc (InvImage LexLt measure) x := (InvImage.wf measure lex_measure_wf).apply x
  induction h_inv with
  | intro a _ ih =>
    refine Acc.intro a ?_
    intro b hb
    exact ih b (h_lex a b hb)

/-- Leaf lemma (ADR 0102 I3): a monotone fixpoint loop with `rank ≤ cap`
    reaches a fixpoint within `cap - rank x` steps. -/
theorem monotone_lattice_terminates {α : Type} (rank : α → Nat) (cap : Nat)
    (step : α → Option α) (h_mono : MonotoneBounded rank cap step) (x : α) :
    ReachesFixpointWithin step (cap - rank x) x := by
  apply measure_decreasing_terminates (fun y => cap - rank y) step
  intro y y' hstep
  have h_cap : rank y' ≤ cap := h_mono.1 y'
  have h_lt : rank y < rank y' := h_mono.2 y y' hstep
  exact Nat.sub_lt_sub_left (Nat.lt_of_lt_of_le h_lt h_cap) h_lt

/-- Leaf lemma (ADR 0102 I3): an antitone fixpoint loop reaches a fixpoint
    within `rank x` steps. -/
theorem antitone_lattice_terminates {α : Type} (rank : α → Nat)
    (step : α → Option α) (h_anti : AntitoneBounded rank step) (x : α) :
    ReachesFixpointWithin step (rank x) x :=
  measure_decreasing_terminates rank step h_anti x

/-- Leaf lemma (ADR 0102 I4): a graph walk with visited marks reaches a
    fixpoint within `s.numNodes - s.visitedCount` steps. -/
theorem visited_walk_terminates (step : WalkState → Option WalkState)
    (h_prog : WalkProgress step) (s : WalkState) :
    ReachesFixpointWithin step (s.numNodes - s.visitedCount) s := by
  apply measure_decreasing_terminates (fun w => w.numNodes - w.visitedCount) step
  intro w w' hstep
  obtain ⟨h_eq, h_lt⟩ := h_prog w w' hstep
  have h_bound : w'.visitedCount ≤ w.numNodes := h_eq ▸ w'.h_bound
  dsimp only
  rw [h_eq]
  exact Nat.sub_lt_sub_left (Nat.lt_of_lt_of_le h_lt h_bound) h_lt

/-- Conclusion theorem: bounded iteration and measure descent both guarantee
    finite-step termination. -/
theorem termination_core_bounded_and_measured {α : Type} (measure : α → Nat)
    (step : α → Option α) (fuel : Nat) (x : α)
    (h_dec : StrictlyDecreasing measure step) :
    TerminatesWithin step fuel x ∧ ReachesFixpointWithin step (measure x) x :=
  ⟨bounded_iter_terminates step fuel x, measure_decreasing_terminates measure step h_dec x⟩

/-- Conclusion theorem: monotone lattice fixpoints and visited graph walks
    reach fixpoints in finite steps. -/
theorem termination_core_fixpoint_and_graph {α : Type} (rank : α → Nat) (cap : Nat)
    (stepA : α → Option α) (stepW : WalkState → Option WalkState)
    (h_mono : MonotoneBounded rank cap stepA) (h_prog : WalkProgress stepW)
    (x : α) (s : WalkState) :
    ReachesFixpointWithin stepA (cap - rank x) x ∧
    ReachesFixpointWithin stepW (s.numNodes - s.visitedCount) s :=
  ⟨monotone_lattice_terminates rank cap stepA h_mono x, visited_walk_terminates stepW h_prog s⟩

end Mimoid.TerminationCore
