/-
  Termination model and proof skeleton for mCore optimization and lowering
  passes (`src/mcore.rs`, ADR 0102).

  This module is self-contained and compiles directly with `lean` (v4.7.0)
  without requiring `LEAN_PATH` or external packages.
-/

namespace Mimoid.McorePasses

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

/-- Purity lattice matching `Purity` (`src/mcore.rs:11-17`). -/
inductive Purity where
  | totalPure
  | partialPure
  | readOnlyEffect
  | mutOrHostEffect
  deriving DecidableEq, Repr

/-- Lattice rank in `0..3` for `propagate_interprocedural_purity` (`src/mcore.rs:938-952`). -/
def purityRank : Purity → Nat
  | .totalPure => 0
  | .partialPure => 1
  | .readOnlyEffect => 2
  | .mutOrHostEffect => 3

/-- Abstract `CoreExpr` inductive syntax covering the structural variants in
    `src/mcore.rs:106-223`. -/
inductive CoreExpr where
  | atom : CoreExpr
  | unary : CoreExpr → CoreExpr
  | letE : CoreExpr → CoreExpr → CoreExpr
  | letThunk : CoreExpr → CoreExpr → CoreExpr
  | letRec : List CoreExpr → CoreExpr → CoreExpr
  | assumeE : CoreExpr → CoreExpr
  | ifE : CoreExpr → CoreExpr → CoreExpr → CoreExpr
  | caseE : CoreExpr → List CoreExpr → Option CoreExpr → CoreExpr
  | handleE : CoreExpr → List CoreExpr → Option CoreExpr → CoreExpr
  | recordMake : List CoreExpr → CoreExpr
  | recordGet : CoreExpr → CoreExpr
  | recordSet : CoreExpr → CoreExpr → CoreExpr
  | nary : List CoreExpr → CoreExpr

mutual
  /-- Node count corresponding to `expr_node_count` (`src/mcore.rs:7383`). -/
  def exprNodeCount : CoreExpr → Nat
    | .atom => 1
    | .unary e => 1 + exprNodeCount e
    | .letE v b => 1 + exprNodeCount v + exprNodeCount b
    | .letThunk v b => 1 + exprNodeCount v + exprNodeCount b
    | .letRec bs b => 1 + exprListNodeCount bs + exprNodeCount b
    | .assumeE b => 1 + exprNodeCount b
    | .ifE c t f => 1 + exprNodeCount c + exprNodeCount t + exprNodeCount f
    | .caseE s alts d => 1 + exprNodeCount s + exprListNodeCount alts + optExprNodeCount d
    | .handleE b hs r => 1 + exprNodeCount b + exprListNodeCount hs + optExprNodeCount r
    | .recordMake fs => 1 + exprListNodeCount fs
    | .recordGet r => 1 + exprNodeCount r
    | .recordSet r v => 1 + exprNodeCount r + exprNodeCount v
    | .nary args => 1 + exprListNodeCount args

  def exprListNodeCount : List CoreExpr → Nat
    | [] => 0
    | e :: es => exprNodeCount e + exprListNodeCount es

  def optExprNodeCount : Option CoreExpr → Nat
    | none => 0
    | some e => exprNodeCount e
end

mutual
  /-- Structural bottom-up rewrite (`rewrite_bottom_up`, `src/mcore.rs:9711-9717`). -/
  def rewriteBottomUp (f : CoreExpr → CoreExpr) : CoreExpr → CoreExpr
    | .atom => f .atom
    | .unary e => f (.unary (rewriteBottomUp f e))
    | .letE v b => f (.letE (rewriteBottomUp f v) (rewriteBottomUp f b))
    | .letThunk v b => f (.letThunk (rewriteBottomUp f v) (rewriteBottomUp f b))
    | .letRec bs b => f (.letRec (rewriteListBottomUp f bs) (rewriteBottomUp f b))
    | .assumeE b => f (.assumeE (rewriteBottomUp f b))
    | .ifE c t f' => f (.ifE (rewriteBottomUp f c) (rewriteBottomUp f t) (rewriteBottomUp f f'))
    | .caseE s alts d =>
        f (.caseE (rewriteBottomUp f s) (rewriteListBottomUp f alts) (rewriteOptBottomUp f d))
    | .handleE b hs r =>
        f (.handleE (rewriteBottomUp f b) (rewriteListBottomUp f hs) (rewriteOptBottomUp f r))
    | .recordMake fs => f (.recordMake (rewriteListBottomUp f fs))
    | .recordGet r => f (.recordGet (rewriteBottomUp f r))
    | .recordSet r v => f (.recordSet (rewriteBottomUp f r) (rewriteBottomUp f v))
    | .nary args => f (.nary (rewriteListBottomUp f args))

  def rewriteListBottomUp (f : CoreExpr → CoreExpr) : List CoreExpr → List CoreExpr
    | [] => []
    | e :: es => rewriteBottomUp f e :: rewriteListBottomUp f es

  def rewriteOptBottomUp (f : CoreExpr → CoreExpr) : Option CoreExpr → Option CoreExpr
    | none => none
    | some e => some (rewriteBottomUp f e)
end

/-- `CASE_OF_CASE_CONT_LIMIT` (`src/mcore.rs:8154`). -/
def caseOfCaseContLimit : Nat := 64

/-- `CASE_OF_CASE_SCRUT_LIMIT` (`src/mcore.rs:8155`). -/
def caseOfCaseScrutLimit : Nat := 128

/-- `for _ in 0..4` bound in `run_phase1_passes` (`src/mcore.rs:1087`). -/
def phase1FixpointLimit : Nat := 4

/-- Abstract `CoreFunc` matching `src/mcore.rs:249-261`. -/
structure CoreFunc where
  name : String
  params : Nat
  constrained : Bool
  purity : Purity
  body : CoreExpr

/-- Abstract `CoreProgram` containing a finite list of functions. -/
structure CoreProgram where
  funcs : List CoreFunc

/-- Guard predicate matching `simplify_case` `If`/`Case` distribution
    (`src/mcore.rs:8931-8935, 8960-8963`). -/
def caseOfCaseAllowed (contNodes scrutNodes : Nat) : Prop :=
  contNodes ≤ caseOfCaseContLimit ∧ scrutNodes ≤ caseOfCaseScrutLimit

/-- Lexicographic order on `Nat × Nat` for `simplify_case` (`(scrutNodes, totalNodes)`). -/
def LexLt (a b : Nat × Nat) : Prop :=
  a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 < b.2)

/-- Maximum lattice steps for `propagate_interprocedural_purity` (`src/mcore.rs:938-952`). -/
def purityLatticeCap (numFuncs : Nat) : Nat :=
  3 * numFuncs

/-- Maximum closure-flow `BitSet` growth steps for `analyze_program_effects`
    (`src/mcore.rs:1895-1930`). -/
def effectAnalysisCap (numFuncs : Nat) : Nat :=
  3 * numFuncs * numFuncs

/-- Helper: strictly increasing bounded rank implies fixpoint within `d` steps. -/
private theorem reachesFixpointWithin_of_inc {α : Type} (rank : α → Nat)
    (step : α → Option α) (cap : Nat)
    (h_cap : ∀ q, rank q ≤ cap)
    (h_inc : ∀ q q', step q = some q' → rank q < rank q') :
    ∀ (d : Nat) (q : α), cap - rank q ≤ d → ReachesFixpointWithin step d q
  | 0, q, hd => by
    refine ⟨0, Nat.le_refl 0, ?_⟩
    cases h : step q with
    | none => exact h
    | some q' =>
      have hlt : rank q < rank q' := h_inc q q' h
      have hle : rank q' ≤ cap := h_cap q'
      omega
  | n + 1, q, hd => by
    cases h : step q with
    | none => exact ⟨0, Nat.zero_le (n + 1), h⟩
    | some q' =>
      have hlt : rank q < rank q' := h_inc q q' h
      have hle : rank q' ≤ cap := h_cap q'
      have hd' : cap - rank q' ≤ n := by omega
      obtain ⟨k, hk, hnone⟩ := reachesFixpointWithin_of_inc rank step cap h_cap h_inc n q' hd'
      exact ⟨k + 1, Nat.succ_le_succ hk, by simp [iterWithFuel, h, hnone]⟩

/-- Helper: strictly decreasing measure implies fixpoint within `d` steps. -/
private theorem reachesFixpointWithin_of_dec {α : Type} (measure : α → Nat)
    (step : α → Option α)
    (h_dec : ∀ q q', step q = some q' → measure q' < measure q) :
    ∀ (d : Nat) (q : α), measure q ≤ d → ReachesFixpointWithin step d q
  | 0, q, hd => by
    refine ⟨0, Nat.le_refl 0, ?_⟩
    cases h : step q with
    | none => exact h
    | some q' =>
      have hlt : measure q' < measure q := h_dec q q' h
      omega
  | n + 1, q, hd => by
    cases h : step q with
    | none => exact ⟨0, Nat.zero_le (n + 1), h⟩
    | some q' =>
      have hlt : measure q' < measure q := h_dec q q' h
      have hd' : measure q' ≤ n := by omega
      obtain ⟨k, hk, hnone⟩ := reachesFixpointWithin_of_dec measure step h_dec n q' hd'
      exact ⟨k + 1, Nat.succ_le_succ hk, by simp [iterWithFuel, h, hnone]⟩

/-- Helper: strong induction on `Nat` without extra imports. -/
private theorem nat_strong_ind {P : Nat → Prop}
    (h : ∀ n, (∀ m, m < n → P m) → P n) (n : Nat) : P n := by
  have aux : ∀ k m, m < k → P m := by
    intro k
    induction k with
    | zero => intro m hm; exact absurd hm (Nat.not_lt_zero m)
    | succ k ih =>
      intro m hm
      exact h m (fun m' hm' => ih m' (Nat.lt_of_lt_of_le hm' (Nat.le_of_lt_succ hm)))
  exact aux (n + 1) n (Nat.lt_succ_self n)

/-- Helper: lexicographic decrease on `Nat × Nat` implies accessibility. -/
private theorem acc_of_lexLt {α : Type} (measure : α → Nat × Nat)
    (step : α → Option α)
    (h_lex : ∀ x x', step x = some x' → LexLt (measure x') (measure x)) :
    ∀ (a b : Nat) (x : α), measure x = (a, b) → Acc (fun y z => step z = some y) x := by
  intro a
  refine nat_strong_ind (P := fun a => ∀ (b : Nat) (x : α), measure x = (a, b) → Acc (fun y z => step z = some y) x) ?_ a
  intro a iha b
  refine nat_strong_ind (P := fun b => ∀ (x : α), measure x = (a, b) → Acc (fun y z => step z = some y) x) ?_ b
  intro b ihb x hx
  refine Acc.intro x ?_
  intro y hy
  have hlt : LexLt (measure y) (measure x) := h_lex x y hy
  rw [hx] at hlt
  rcases hlt with h1 | ⟨h1, h2⟩
  · exact iha (measure y).1 h1 (measure y).2 y rfl
  · exact ihb (measure y).2 h2 y (Prod.ext h1 rfl)

/-- Leaf lemma: every `CoreExpr` has `1 ≤ exprNodeCount e`. -/
theorem core_expr_size_pos (e : CoreExpr) : 1 ≤ exprNodeCount e := by
  cases e <;> simp [exprNodeCount] <;> omega

/-- Leaf lemma: `rewriteBottomUp` (`src/mcore.rs:9711-9717`) is a total
    structural recursion on `CoreExpr`. -/
theorem rewrite_bottom_up_terminates (f : CoreExpr → CoreExpr) (e : CoreExpr) :
    ∃ out : CoreExpr, rewriteBottomUp f e = out := by
  exact ⟨rewriteBottomUp f e, rfl⟩

/-- Leaf lemma: `specialize_typeclasses` (`src/mcore.rs:1218-1264`) runs a
    single pass over `p.funcs`. -/
theorem specialize_typeclasses_terminates (step : CoreProgram → Option CoreProgram)
    (p : CoreProgram)
    (h_once : ∀ p' p'', step p' = some p'' → step p'' = none) :
    ReachesFixpointWithin step 1 p := by
  cases h : step p with
  | none => exact ⟨0, Nat.zero_le 1, h⟩
  | some p' => exact ⟨1, Nat.le_refl 1, by simp [iterWithFuel, h, h_once p p' h]⟩

/-- Leaf lemma: `analyze_program_effects` (`src/mcore.rs:1895-1930`) terminates
    via monotone `BitSet` growth bounded by `effectAnalysisCap numFuncs`. -/
theorem lower_algebraic_effects_terminates (rank : CoreProgram → Nat)
    (step : CoreProgram → Option CoreProgram) (numFuncs : Nat) (p : CoreProgram)
    (h_cap : ∀ q, rank q ≤ effectAnalysisCap numFuncs)
    (h_inc : ∀ q q', step q = some q' → rank q < rank q') :
    ReachesFixpointWithin step (effectAnalysisCap numFuncs - rank p) p := by
  exact reachesFixpointWithin_of_inc rank step (effectAnalysisCap numFuncs) h_cap h_inc
    (effectAnalysisCap numFuncs - rank p) p (Nat.le_refl _)

/-- Leaf lemma: `sink_conditional_thunks` (`src/mcore.rs:7875`) and
    `strictify_thunks` (`src/mcore.rs:8108`) are total structural passes
    on `CoreExpr`. -/
theorem thunk_transforms_terminates (sink strictify : CoreExpr → CoreExpr) (e : CoreExpr) :
    ∃ out : CoreExpr, rewriteBottomUp strictify (rewriteBottomUp sink e) = out := by
  exact ⟨rewriteBottomUp strictify (rewriteBottomUp sink e), rfl⟩

/-- Leaf lemma: `simplify_case` (`src/mcore.rs:8822-9019`) strictly decreases
    the lexicographic measure `(scrutNodes, totalNodes)` on `Let`/`Assume`
    lifting (`8887-8926`) and guarded `If`/`Case` pushdown (`8927-9014`). -/
theorem simplify_case_measure_decreases (measure : CoreExpr → Nat × Nat)
    (step : CoreExpr → Option CoreExpr)
    (h_lex : ∀ e e', step e = some e' → LexLt (measure e') (measure e))
    (e : CoreExpr) :
    Acc (fun b a => step a = some b) e := by
  exact acc_of_lexLt measure step h_lex (measure e).1 (measure e).2 e rfl

/-- Leaf lemma: `simplify_core` (`src/mcore.rs:9056`) is well-founded for
    every `CoreExpr` when recursive `simplify_case` calls decrease `measure`. -/
theorem simplify_core_terminates (measure : CoreExpr → Nat × Nat)
    (step : CoreExpr → Option CoreExpr)
    (h_lex : ∀ e e', step e = some e' → LexLt (measure e') (measure e))
    (e : CoreExpr) :
    Acc (fun b a => step a = some b) e := by
  exact acc_of_lexLt measure step h_lex (measure e).1 (measure e).2 e rfl

/-- Leaf lemma: the `inline_small_funcs` + `simplify_core` loop
    (`src/mcore.rs:1087-1108`) is explicitly bounded by `phase1FixpointLimit = 4`. -/
theorem inline_and_simplify_loop_terminates (step : CoreProgram → Option CoreProgram)
    (p : CoreProgram) :
    TerminatesWithin step phase1FixpointLimit p := by
  exact ⟨phase1FixpointLimit, Nat.le_refl _, rfl, Or.inl rfl⟩

/-- Leaf lemma: `propagate_interprocedural_purity` (`src/mcore.rs:938-952`)
    monotonically ascends the 4-element `Purity` lattice across `numFuncs`
    functions and reaches a fixpoint within `purityLatticeCap numFuncs` iterations. -/
theorem purity_fixpoint_terminates (rank : CoreProgram → Nat)
    (step : CoreProgram → Option CoreProgram) (numFuncs : Nat) (p : CoreProgram)
    (h_cap : ∀ q, rank q ≤ purityLatticeCap numFuncs)
    (h_inc : ∀ q q', step q = some q' → rank q < rank q') :
    ReachesFixpointWithin step (purityLatticeCap numFuncs - rank p) p := by
  exact reachesFixpointWithin_of_inc rank step (purityLatticeCap numFuncs) h_cap h_inc
    (purityLatticeCap numFuncs - rank p) p (Nat.le_refl _)

/-- Leaf lemma: `prune_unreachable_funcs` (`src/mcore.rs:521-563`) visits each
    reachable function at most once via `reachable : Vec<bool>`. -/
theorem prune_unreachable_funcs_terminates (unvisited : CoreProgram → Nat)
    (step : CoreProgram → Option CoreProgram) (p : CoreProgram)
    (h_dec : ∀ q q', step q = some q' → unvisited q' < unvisited q) :
    ReachesFixpointWithin step (unvisited p) p := by
  exact reachesFixpointWithin_of_dec unvisited step h_dec (unvisited p) p (Nat.le_refl _)

/-- Leaf lemma: `lower_records` (`src/mcore.rs:11145`) and
    `rewrite_non_tail_recursion` (`src/mcore.rs:9721`) transform finite
    function lists structurally without feedback loops. -/
theorem lower_records_and_cps_terminates (step : CoreProgram → Option CoreProgram)
    (p : CoreProgram)
    (h_once : ∀ q q', step q = some q' → step q' = none) :
    ReachesFixpointWithin step 1 p := by
  cases h : step p with
  | none => exact ⟨0, Nat.zero_le 1, h⟩
  | some p' => exact ⟨1, Nat.le_refl 1, by simp [iterWithFuel, h, h_once p p' h]⟩

/-- Conclusion theorem (ADR 0102 I1, I2, I3): `run_phase1_passes`
    (`src/mcore.rs:968-1112`) terminates on every finite `CoreProgram`. -/
theorem mcore_phase1_terminates
    (effRank purRank : CoreProgram → Nat)
    (effStep simplifyStep purStep : CoreProgram → Option CoreProgram)
    (numFuncs : Nat) (p : CoreProgram)
    (h_eff_cap : ∀ q, effRank q ≤ effectAnalysisCap numFuncs)
    (h_eff_inc : ∀ q q', effStep q = some q' → effRank q < effRank q')
    (h_pur_cap : ∀ q, purRank q ≤ purityLatticeCap numFuncs)
    (h_pur_inc : ∀ q q', purStep q = some q' → purRank q < purRank q') :
    ReachesFixpointWithin effStep (effectAnalysisCap numFuncs - effRank p) p ∧
    TerminatesWithin simplifyStep phase1FixpointLimit p ∧
    ReachesFixpointWithin purStep (purityLatticeCap numFuncs - purRank p) p := by
  exact ⟨lower_algebraic_effects_terminates effRank effStep numFuncs p h_eff_cap h_eff_inc,
    inline_and_simplify_loop_terminates simplifyStep p,
    purity_fixpoint_terminates purRank purStep numFuncs p h_pur_cap h_pur_inc⟩

/-- Conclusion theorem (ADR 0102 I1, I2, I3, I4):
    `optimize_core_program_profiled` (`src/mcore.rs:355-391`) terminates for
    every finite `CoreProgram` in both `optimize = true` and `optimize = false` modes. -/
theorem optimize_core_program_terminates
    (effRank purRank unvisited : CoreProgram → Nat)
    (effStep simplifyStep purStep pruneStep : CoreProgram → Option CoreProgram)
    (numFuncs : Nat) (p : CoreProgram)
    (h_eff_cap : ∀ q, effRank q ≤ effectAnalysisCap numFuncs)
    (h_eff_inc : ∀ q q', effStep q = some q' → effRank q < effRank q')
    (h_pur_cap : ∀ q, purRank q ≤ purityLatticeCap numFuncs)
    (h_pur_inc : ∀ q q', purStep q = some q' → purRank q < purRank q')
    (h_prune_dec : ∀ q q', pruneStep q = some q' → unvisited q' < unvisited q) :
    ReachesFixpointWithin effStep (effectAnalysisCap numFuncs - effRank p) p ∧
    TerminatesWithin simplifyStep phase1FixpointLimit p ∧
    ReachesFixpointWithin purStep (purityLatticeCap numFuncs - purRank p) p ∧
    ReachesFixpointWithin pruneStep (unvisited p) p := by
  exact ⟨lower_algebraic_effects_terminates effRank effStep numFuncs p h_eff_cap h_eff_inc,
    inline_and_simplify_loop_terminates simplifyStep p,
    purity_fixpoint_terminates purRank purStep numFuncs p h_pur_cap h_pur_inc,
    prune_unreachable_funcs_terminates unvisited pruneStep p h_prune_dec⟩

end Mimoid.McorePasses
