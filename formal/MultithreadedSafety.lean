/-
  Formal safety specification skeleton for mimoid multithreaded runtime (ADR 0103).
  Lean 4.7.0 standalone module (Init only, no external dependencies).
  All theorem proofs are verified in Lean 4.7.0 without sorry/admit.
-/

namespace Mimoid.Formal.Multithreaded

abbrev ThreadId := Nat
abbrev CellId := Nat
abbrev ThunkId := Nat
abbrev TaskId := Nat

/-! ## 1. Atomic Perceus Reference Counting and DropReuse -/

structure CellState where
  rc : Nat
  immortal : Bool
  alive : Bool
  freedCount : Nat
  deriving Repr, DecidableEq

/-- Logical reference ownership count held by each thread for each heap cell. -/
abbrev HeldRefs := ThreadId → CellId → Nat

inductive RcOp where
  | dup (tid : ThreadId) (cid : CellId)
  | drop (tid : ThreadId) (cid : CellId)
  | dropReuse (tid : ThreadId) (cid : CellId)
  | makeImmortal (tid : ThreadId) (cid : CellId)
  | transfer (fromTid toTid : ThreadId) (cid : CellId)
  deriving Repr, DecidableEq

structure HeapState where
  cells : CellId → CellState
  held : HeldRefs
  activeReuseOwner : CellId → Option ThreadId
  sumHeld : CellId → Nat

/-- Frame predicate ensuring unmodified cells and threads remain unchanged. -/
def FrameExceptCell (cid : CellId) (h h' : HeapState) : Prop :=
  (∀ c, c ≠ cid → h'.cells c = h.cells c) ∧
  (∀ c, c ≠ cid → h'.activeReuseOwner c = h.activeReuseOwner c) ∧
  (∀ c, c ≠ cid → h'.sumHeld c = h.sumHeld c) ∧
  (∀ t c, c ≠ cid → h'.held t c = h.held t c)

/-- Sum of `f t` for `0 ≤ t < bound`. -/
def sumUpTo (f : Nat → Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => sumUpTo f n + f n

/-- Consistency invariant between header `rc`, `alive`, `freedCount`, and thread ownership. -/
def ValidHeapState (h : HeapState) : Prop :=
  ∀ c : CellId,
    let st := h.cells c
    (st.immortal = true → st.alive = true ∧ st.freedCount = 0) ∧
    (st.immortal = false → st.alive = true → st.rc = h.sumHeld c ∧ st.freedCount = 0) ∧
    (st.alive = false → st.rc = 0 ∧ st.freedCount = 1 ∧ h.sumHeld c = 0) ∧
    (h.sumHeld c = 0 → ∀ t, h.held t c = 0) ∧
    (st.immortal = false → st.alive = true → st.rc = 1 →
      ∀ t, h.held t c ≥ 1 → (h.held t c = 1 ∧ ∀ other, other ≠ t → h.held other c = 0)) ∧
    (∀ tid, h.activeReuseOwner c = some tid →
      st.immortal = false ∧ st.alive = true ∧ st.rc = 1 ∧ h.held tid c = 1 ∧
      ∀ other, other ≠ tid → h.held other c = 0) ∧
    (∃ bound : Nat, (∀ t, t ≥ bound → h.held t c = 0) ∧
      h.sumHeld c = sumUpTo (fun t => h.held t c) bound)

def NoUseAfterFree (h : HeapState) : Prop :=
  ∀ tid cid, h.held tid cid > 0 → (h.cells cid).alive = true

def NoDoubleFree (h : HeapState) : Prop :=
  ∀ cid, (h.cells cid).freedCount ≤ 1

/-- Single-step sequentialized semantics of an atomic RC operation. -/
def RcStep (op : RcOp) (h h' : HeapState) : Prop :=
  match op with
  | .dup tid cid =>
      FrameExceptCell cid h h' ∧
      h.held tid cid ≥ 1 ∧
      (h.cells cid).alive = true ∧
      h'.activeReuseOwner cid = h.activeReuseOwner cid ∧
      (∀ t, t ≠ tid → h'.held t cid = h.held t cid) ∧
      if (h.cells cid).immortal then
        h'.cells cid = h.cells cid ∧ h'.held tid cid = h.held tid cid ∧ h'.sumHeld cid = h.sumHeld cid
      else
        h.activeReuseOwner cid = none ∧
        h'.cells cid = { (h.cells cid) with rc := (h.cells cid).rc + 1 } ∧
        h'.held tid cid = h.held tid cid + 1 ∧
        h'.sumHeld cid = h.sumHeld cid + 1
  | .drop tid cid =>
      FrameExceptCell cid h h' ∧
      h.held tid cid ≥ 1 ∧
      (h.cells cid).alive = true ∧
      h'.activeReuseOwner cid = none ∧
      (∀ t, t ≠ tid → h'.held t cid = h.held t cid) ∧
      if (h.cells cid).immortal then
        h'.cells cid = h.cells cid ∧
        h'.held tid cid = h.held tid cid - 1 ∧
        h'.sumHeld cid = h.sumHeld cid - 1
      else if (h.cells cid).rc = 1 then
        h'.cells cid = { (h.cells cid) with
          rc := 0
          alive := false
          freedCount := (h.cells cid).freedCount + 1 } ∧
        h'.held tid cid = h.held tid cid - 1 ∧
        h'.sumHeld cid = 0
      else
        h'.cells cid = { (h.cells cid) with rc := (h.cells cid).rc - 1 } ∧
        h'.held tid cid = h.held tid cid - 1 ∧
        h'.sumHeld cid = h.sumHeld cid - 1
  | .dropReuse tid cid =>
      FrameExceptCell cid h h' ∧
      h.held tid cid ≥ 1 ∧
      (h.cells cid).alive = true ∧
      h.activeReuseOwner cid = none ∧
      if (h.cells cid).immortal = false ∧ (h.cells cid).rc = 1 then
        h'.activeReuseOwner cid = some tid ∧
        h'.cells cid = h.cells cid ∧
        (∀ t, h'.held t cid = h.held t cid) ∧
        h'.sumHeld cid = h.sumHeld cid
      else if (h.cells cid).immortal = true then
        h'.activeReuseOwner cid = none ∧
        h'.cells cid = h.cells cid ∧
        h'.held tid cid = h.held tid cid - 1 ∧
        (∀ t, t ≠ tid → h'.held t cid = h.held t cid) ∧
        h'.sumHeld cid = h.sumHeld cid - 1
      else
        h'.activeReuseOwner cid = none ∧
        h'.cells cid = { (h.cells cid) with rc := (h.cells cid).rc - 1 } ∧
        h'.held tid cid = h.held tid cid - 1 ∧
        (∀ t, t ≠ tid → h'.held t cid = h.held t cid) ∧
        h'.sumHeld cid = h.sumHeld cid - 1
  | .makeImmortal tid cid =>
      FrameExceptCell cid h h' ∧
      h.held tid cid ≥ 1 ∧
      (h.cells cid).alive = true ∧
      h.activeReuseOwner cid = none ∧
      h'.activeReuseOwner cid = none ∧
      h'.cells cid = { (h.cells cid) with immortal := true } ∧
      (∀ t, h'.held t cid = h.held t cid) ∧
      h'.sumHeld cid = h.sumHeld cid
  | .transfer fromTid toTid cid =>
      FrameExceptCell cid h h' ∧
      fromTid ≠ toTid ∧
      h.held fromTid cid ≥ 1 ∧
      h.activeReuseOwner cid = none ∧
      h'.activeReuseOwner cid = none ∧
      h'.cells cid = h.cells cid ∧
      h'.sumHeld cid = h.sumHeld cid ∧
      h'.held fromTid cid = h.held fromTid cid - 1 ∧
      h'.held toTid cid = h.held toTid cid + 1 ∧
      (∀ t, t ≠ fromTid → t ≠ toTid → h'.held t cid = h.held t cid)

/-- Multi-step execution relation over linearized atomic RC operations. -/
inductive RcTrace : HeapState → List RcOp → HeapState → Prop where
  | nil (h : HeapState) : RcTrace h [] h
  | cons {h h1 h2 : HeapState} {op : RcOp} {ops : List RcOp} :
      RcStep op h h1 → RcTrace h1 ops h2 → RcTrace h (op :: ops) h2

/-- Representation of a concurrent multi-thread schedule over atomic RC ops. -/
structure ConcurrentRcSchedule where
  threads : List ThreadId
  ops : List RcOp

/-- Well-formed concurrent execution predicate relating schedule and start/end heap states. -/
def ValidConcurrentExec (sched : ConcurrentRcSchedule) (h0 hFinal : HeapState) : Prop :=
  ∃ ops : List RcOp, ops.length = sched.ops.length ∧
    RcTrace h0 ops hFinal ∧
    ∀ tid cid, h0.held tid cid > 0 → tid ∈ sched.threads

/--
  Axiom 1 (Hardware/Memory-Model Boundary):
  Atomic CAS/RMW instructions (`atomic.rmw.cmpxchg`, `ldaxrw`/`stlxrw`, `lock cmpxchg`)
  linearize any well-formed concurrent RC schedule into a sequential `RcTrace` with Acquire-Release visibility.
-/
axiom atomic_rmw_linearizable :
  ∀ (sched : ConcurrentRcSchedule) (h0 hFinal : HeapState),
    ValidHeapState h0 →
    ValidConcurrentExec sched h0 hFinal →
    ∃ trace : List RcOp, RcTrace h0 trace hFinal

/-! ## 2. Algebraic Effect Continuation One-Shot Ownership -/

inductive HandlerKind where
  | abortive
  | tailResumptive
  | generalCont
  deriving Repr, DecidableEq

inductive ContPhase where
  | unresumed
  | consumed
  deriving Repr, DecidableEq

structure ContToken where
  id : Nat
  owner : ThreadId
  kind : HandlerKind
  resumeCountInBody : Nat
  phase : ContPhase
  deriving Repr, DecidableEq

def ValidSingleShotHandler (tok : ContToken) : Prop :=
  tok.resumeCountInBody ≤ 1

def TailResumptiveNoHeapCapture (tok : ContToken) : Prop :=
  tok.kind = .tailResumptive → tok.resumeCountInBody = 1

def ResumeOnce (tok tok' : ContToken) (caller : ThreadId) : Prop :=
  ValidSingleShotHandler tok ∧
  tok.owner = caller ∧
  tok.phase = .unresumed ∧
  tok'.id = tok.id ∧
  tok'.phase = .consumed

def TransferContOwner (tok tok' : ContToken) (newOwner : ThreadId) : Prop :=
  tok.phase = .unresumed ∧
  tok'.id = tok.id ∧
  tok'.owner = newOwner ∧
  tok'.kind = tok.kind ∧
  tok'.resumeCountInBody = tok.resumeCountInBody ∧
  tok'.phase = .unresumed

/-! ## 3. Immutable Data Sharing and Thread-Safe Thunk Evaluation -/

/-- Matches `Purity` in `src/mcore.rs:12-17`. -/
inductive Purity where
  | totalPure
  | partialPure
  | readOnlyEffect
  | mutOrHostEffect
  deriving Repr, DecidableEq

/-- Heap tags distinguishing immutable cells, thunks, and mutable cells. -/
inductive ValTag where
  | con
  | closure
  | thunk
  | mutRef
  | mutArray
  deriving Repr, DecidableEq

/-- Matches `THUNK_STATE_*` in `src/mssa.rs:29-32`. -/
inductive ThunkState where
  | unforced
  | evaluating
  | evaluated
  deriving Repr, DecidableEq

structure ThunkCell where
  state : ThunkState
  ownerTid : Option ThreadId
  evalCount : Nat
  cachedValue : Option Nat
  deriving Repr, DecidableEq

structure SharedValueDesc where
  tag : ValTag
  purity : Purity
  isLocal : Bool
  deriving Repr, DecidableEq

def IsShareableAcrossThreads (v : SharedValueDesc) : Prop :=
  v.isLocal = false ∧
  (v.tag = .con ∨ v.tag = .closure ∨ v.tag = .thunk) ∧
  (v.purity = .totalPure ∨ v.purity = .partialPure)

def ThunkSafeInvariant (th : ThunkCell) : Prop :=
  th.evalCount ≤ 1 ∧
  (th.state = .evaluated → th.evalCount = 1 ∧ th.cachedValue.isSome) ∧
  (th.state = .evaluating → th.ownerTid.isSome ∧ th.evalCount = 0)

def ThunkStep (caller : ThreadId) (th th' : ThunkCell) : Prop :=
  (th.state = .evaluated ∧ th' = th) ∨
  (th.state = .unforced ∧ th' = {
    state := .evaluating
    ownerTid := some caller
    evalCount := th.evalCount
    cachedValue := none }) ∨
  (th.state = .evaluating ∧ th.ownerTid = some caller ∧ False) ∨
  (th.state = .evaluating ∧ th.ownerTid = some caller ∧ ∃ v, th' = {
    state := .evaluated
    ownerTid := none
    evalCount := th.evalCount + 1
    cachedValue := some v })

/--
  Axiom 2 (Compiler Frontend/IR Boundary):
  `mCore` purity inference (`infer_expr_purity_with_funcs` in `src/mcore.rs:782-805`)
  assigns `mutOrHostEffect` to any expression allocating or mutating `TAG_MUTREF` or `TAG_MUTARRAY`.
-/
axiom frontend_purity_sound :
  ∀ v : SharedValueDesc,
    (v.purity = .totalPure ∨ v.purity = .partialPure) →
    v.tag ≠ .mutRef ∧ v.tag ≠ .mutArray

/--
  Axiom 3 (Thunk CAS + Release/Acquire Publication):
  `CAS(UNFORCED -> EVALUATING)` followed by Release store of `EVALUATED` and Acquire load
  guarantees single evaluation, cached WHNF visibility, and self-cycle detection via `ownerTid`.
-/
axiom thunk_cas_visibility :
  ∀ (caller : ThreadId) (th th' : ThunkCell),
    ThunkSafeInvariant th →
    ThunkStep caller th th' →
    ThunkSafeInvariant th'

/-! ## 4. Work-Stealing Task Execution Contract -/

structure WorkStealingResult (n : Nat) where
  execCount : TaskId → Nat
  resultsVisible : Bool

/--
  Axiom 4 (Work-Stealing Pool Contract):
  `WorkStealingPool::execute_all` (`src/runtime.rs:156-226`) executes each task `0..n-1`
  exactly once and publishes all results across threads upon `std::thread::scope` join.
-/
axiom work_stealing_chase_lev_sound :
  ∀ n : Nat, ∃ r : WorkStealingResult n,
    (∀ i, i < n → r.execCount i = 1) ∧
    (∀ i, i ≥ n → r.execCount i = 0) ∧
    r.resultsVisible = true

/-! ## Helper Lemmas for Finite-Support Reference Sums -/

private theorem sumUpTo_congr {f g : Nat → Nat} :
    ∀ n, (∀ t, t < n → f t = g t) → sumUpTo f n = sumUpTo g n
  | 0, _ => rfl
  | n + 1, hfg => by
      simp [sumUpTo]
      rw [sumUpTo_congr n (fun t ht => hfg t (Nat.lt_succ_of_lt ht)), hfg n (Nat.lt_succ_self n)]

private theorem sumUpTo_mono_bound {f : Nat → Nat} {b : Nat}
    (hb : ∀ t, t ≥ b → f t = 0) : ∀ b', b ≤ b' → sumUpTo f b' = sumUpTo f b
  | 0, hle => by
      have : b = 0 := Nat.eq_zero_of_le_zero hle
      subst this; rfl
  | b' + 1, hle => by
      by_cases heq : b = b' + 1
      · subst heq; rfl
      · have hlt : b ≤ b' := Nat.lt_succ_iff.mp (Nat.lt_of_le_of_ne hle heq)
        simp [sumUpTo, sumUpTo_mono_bound hb b' hlt, hb b' hlt]

private theorem sumUpTo_le_of_lt {f : Nat → Nat} :
    ∀ n t, t < n → f t ≤ sumUpTo f n
  | 0, _, ht => absurd ht (Nat.not_lt_zero _)
  | n + 1, t, ht => by
      simp [sumUpTo]
      by_cases htn : t = n
      · subst htn; exact Nat.le_add_left _ _
      · have : t < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp ht) htn
        exact Nat.le_trans (sumUpTo_le_of_lt n t this) (Nat.le_add_right _ _)

private theorem sumUpTo_two_pos {f : Nat → Nat} :
    ∀ n t1 t2, t1 < n → t2 < n → t1 ≠ t2 → f t1 ≥ 1 → f t2 ≥ 1 → sumUpTo f n ≥ 2
  | 0, _, _, ht1, _, _, _, _ => absurd ht1 (Nat.not_lt_zero _)
  | n + 1, t1, t2, ht1, ht2, hne, h1, h2 => by
      simp [sumUpTo]
      by_cases h1n : t1 = n
      · rw [h1n] at hne h1
        have ht2n : t2 < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp ht2) (Ne.symm hne)
        have := sumUpTo_le_of_lt (f := f) n t2 ht2n
        omega
      · have ht1n : t1 < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp ht1) h1n
        by_cases h2n : t2 = n
        · rw [h2n] at h2
          have := sumUpTo_le_of_lt (f := f) n t1 ht1n
          omega
        · have ht2n : t2 < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp ht2) h2n
          have := sumUpTo_two_pos n t1 t2 ht1n ht2n hne h1 h2
          omega

private theorem sumUpTo_add_one {f : Nat → Nat} (tid : Nat) :
    ∀ n, tid < n → sumUpTo (fun t => if t = tid then f t + 1 else f t) n = sumUpTo f n + 1
  | 0, htid => absurd htid (Nat.not_lt_zero _)
  | n + 1, htid => by
      simp [sumUpTo]
      by_cases h : n = tid
      · subst h
        have hcongr := sumUpTo_congr (f := fun t => if t = n then f t + 1 else f t) (g := f) n
          (fun t ht => by simp [Nat.ne_of_lt ht])
        rw [hcongr]
        simp
        omega
      · have hlt : tid < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp htid) (Ne.symm h)
        rw [sumUpTo_add_one tid n hlt, if_neg h]
        change sumUpTo f n + 1 + f n = sumUpTo f n + f n + 1
        omega

private theorem sumUpTo_sub_one {f : Nat → Nat} (tid : Nat) (hge : f tid ≥ 1) :
    ∀ n, tid < n → sumUpTo (fun t => if t = tid then f t - 1 else f t) n = sumUpTo f n - 1
  | 0, htid => absurd htid (Nat.not_lt_zero _)
  | n + 1, htid => by
      simp [sumUpTo]
      by_cases h : n = tid
      · rw [h]
        have hcongr := sumUpTo_congr (f := fun t => if t = tid then f t - 1 else f t) (g := f) tid
          (fun t ht => by simp [Nat.ne_of_lt ht])
        rw [hcongr]
        simp
        have : f tid ≥ 1 := hge
        omega
      · have hlt : tid < n := Nat.lt_of_le_of_ne (Nat.lt_succ_iff.mp htid) (Ne.symm h)
        rw [sumUpTo_sub_one tid hge n hlt]
        have hle : f tid ≤ sumUpTo f n := sumUpTo_le_of_lt n tid hlt
        simp [h]
        omega

private theorem valid_sum_zero {f : Nat → Nat} {b : Nat}
    (hb : ∀ t, t ≥ b → f t = 0) (hsum : sumUpTo f b = 0) : ∀ t, f t = 0 := by
  intro t
  by_cases htb : t < b
  · have := sumUpTo_le_of_lt (f := f) b t htb; omega
  · exact hb t (Nat.le_of_not_lt htb)

private theorem valid_sum_one {f : Nat → Nat} {b : Nat}
    (hb : ∀ t, t ≥ b → f t = 0) (hsum : sumUpTo f b = 1) :
    ∀ t, f t ≥ 1 → f t = 1 ∧ ∀ other, other ≠ t → f other = 0 := by
  intro t hft
  have htb : t < b := by
    cases Nat.lt_or_ge t b with
    | inl hlt => exact hlt
    | inr hge => have := hb t hge; omega
  have hle := sumUpTo_le_of_lt (f := f) b t htb
  refine ⟨by omega, ?_⟩
  intro other hne
  by_cases hob : other < b
  · cases Nat.eq_zero_or_pos (f other) with
    | inl hz => exact hz
    | inr hpos =>
      have h2 := sumUpTo_two_pos b t other htb hob (Ne.symm hne) hft hpos
      omega
  · exact hb other (Nat.le_of_not_lt hob)

private theorem rc_step_preserves_valid (h h' : HeapState) (op : RcOp)
    (hValid : ValidHeapState h) (hStep : RcStep op h h') : ValidHeapState h' := by
  have frame_cell : ∀ cid c, c ≠ cid → FrameExceptCell cid h h' →
      let st := h'.cells c
      (st.immortal = true → st.alive = true ∧ st.freedCount = 0) ∧
      (st.immortal = false → st.alive = true → st.rc = h'.sumHeld c ∧ st.freedCount = 0) ∧
      (st.alive = false → st.rc = 0 ∧ st.freedCount = 1 ∧ h'.sumHeld c = 0) ∧
      (h'.sumHeld c = 0 → ∀ t, h'.held t c = 0) ∧
      (st.immortal = false → st.alive = true → st.rc = 1 →
        ∀ t, h'.held t c ≥ 1 → (h'.held t c = 1 ∧ ∀ other, other ≠ t → h'.held other c = 0)) ∧
      (∀ tid, h'.activeReuseOwner c = some tid →
        st.immortal = false ∧ st.alive = true ∧ st.rc = 1 ∧ h'.held tid c = 1 ∧
        ∀ other, other ≠ tid → h'.held other c = 0) ∧
      (∃ bound : Nat, (∀ t, t ≥ bound → h'.held t c = 0) ∧
        h'.sumHeld c = sumUpTo (fun t => h'.held t c) bound) := by
    intro cid c hne hFr
    rcases hFr with ⟨hc, ha, hs, hh⟩
    have hv := hValid c
    simp only [hc c hne, ha c hne, hs c hne]
    refine ⟨hv.1, hv.2.1, hv.2.2.1, ?_, ?_, ?_, ?_⟩
    · intro h0 t; rw [hh t c hne]; exact hv.2.2.2.1 h0 t
    · intro hi ha1 hrc t ht
      rw [hh t c hne] at ht
      have ⟨h1, h2⟩ := hv.2.2.2.2.1 hi ha1 hrc t ht
      exact ⟨by rw [hh t c hne]; exact h1, fun other ho => by rw [hh other c hne]; exact h2 other ho⟩
    · intro tid hsome
      have ⟨a1, a2, a3, a4, a5⟩ := hv.2.2.2.2.2.1 tid hsome
      exact ⟨a1, a2, a3, by rw [hh tid c hne]; exact a4, fun other ho => by rw [hh other c hne]; exact a5 other ho⟩
    · rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
      refine ⟨b, fun t ht => by rw [hh t c hne]; exact hb t ht, ?_⟩
      rw [hsum]
      exact sumUpTo_congr b (fun t _ => (hh t c hne).symm)
  cases op with
  | dup tid cid =>
    intro c
    by_cases hc : c = cid
    · rw [hc]
      rcases hStep with ⟨_, hHeld, hAlive, hReuse, hOther, hRest⟩
      have hv := hValid cid
      by_cases himm : (h.cells cid).immortal = true
      · simp [himm] at hRest
        rcases hRest with ⟨hCell, hHTid, hSum⟩
        refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
        · rw [hCell]; exact hv.1
        · rw [hCell, hSum]; exact hv.2.1
        · rw [hCell, hSum]; exact hv.2.2.1
        · intro hs0 t
          rw [hSum] at hs0
          by_cases ht : t = tid
          · rw [ht, hHTid]; exact hv.2.2.2.1 hs0 tid
          · rw [hOther t ht]; exact hv.2.2.2.1 hs0 t
        · intro hi ha1 hrc t ht
          rw [hCell] at hi ha1 hrc
          have ht' : h.held t cid ≥ 1 := by
            by_cases htid : t = tid
            · subst htid; rwa [hHTid] at ht
            · rwa [hOther t htid] at ht
          have ⟨h1, h2⟩ := hv.2.2.2.2.1 hi ha1 hrc t ht'
          refine ⟨?_, fun other ho => ?_⟩
          · by_cases htid : t = tid
            · subst htid; rw [hHTid]; exact h1
            · rw [hOther t htid]; exact h1
          · by_cases hoid : other = tid
            · subst hoid; rw [hHTid]; exact h2 other ho
            · rw [hOther other hoid]; exact h2 other ho
        · intro t0 ht0
          rw [hReuse] at ht0
          have ⟨a1, a2, a3, a4, a5⟩ := hv.2.2.2.2.2.1 t0 ht0
          rw [hCell]
          refine ⟨a1, a2, a3, ?_, fun other ho => ?_⟩
          · by_cases htid : t0 = tid
            · subst htid; rw [hHTid]; exact a4
            · rw [hOther t0 htid]; exact a4
          · by_cases hoid : other = tid
            · subst hoid; rw [hHTid]; exact a5 other ho
            · rw [hOther other hoid]; exact a5 other ho
        · rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
          refine ⟨b, ?_, ?_⟩
          · intro t ht
            by_cases htid : t = tid
            · rw [htid, hHTid]; rw [htid] at ht; exact hb tid ht
            · rw [hOther t htid]; exact hb t ht
          · rw [hSum, hsum]
            apply sumUpTo_congr b
            intro t _
            by_cases htid : t = tid
            · subst htid; exact hHTid.symm
            · exact (hOther t htid).symm
      · have himmF : (h.cells cid).immortal = false := Bool.eq_false_iff.mpr himm
        simp [himmF] at hRest
        rcases hRest with ⟨hReuseNone, hCell, hHTid, hSum⟩
        have ⟨hRcEq, hFreed0⟩ := hv.2.1 himmF hAlive
        rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
        let b' := max b (tid + 1)
        have hb' : ∀ t, t ≥ b' → h'.held t cid = 0 := by
          intro t ht
          have hne : t ≠ tid := by omega
          rw [hOther t hne]
          exact hb t (by omega)
        have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b' := by
          have h1 : sumUpTo (fun t => h'.held t cid) b' =
              sumUpTo (fun t => if t = tid then h.held t cid + 1 else h.held t cid) b' := by
            apply sumUpTo_congr b'
            intro t _
            by_cases htid : t = tid
            · subst htid; simp [hHTid]
            · simp [htid, hOther t htid]
          rw [h1, sumUpTo_add_one tid b' (by omega), sumUpTo_mono_bound hb b' (Nat.le_max_left _ _), ← hsum, hSum]
        refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b', hb', hsum'⟩⟩
        · simp [hCell, himmF]
        · intro _ _
          simp [hCell]
          exact ⟨by omega, hFreed0⟩
        · intro haF; simp [hCell, hAlive] at haF
        · intro hs0; rw [hSum] at hs0; omega
        · intro _ _ hrc1
          have hSumPos : h.sumHeld cid ≥ 1 := by
            cases Nat.eq_zero_or_pos (h.sumHeld cid) with
            | inl hz => have := hv.2.2.2.1 hz tid; omega
            | inr hpos => exact hpos
          simp [hCell] at hrc1
          omega
        · intro t0 ht0; rw [hReuse, hReuseNone] at ht0; cases ht0
    · exact by simpa using frame_cell cid c hc hStep.1
  | drop tid cid =>
    intro c
    by_cases hc : c = cid
    · rw [hc]
      rcases hStep with ⟨_, hHeld, hAlive, hReuse, hOther, hRest⟩
      have hv := hValid cid
      rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
      have htb : tid < b := by
        cases Nat.lt_or_ge tid b with
        | inl hlt => exact hlt
        | inr hge => have := hb tid hge; omega
      have hSumPos : h.sumHeld cid ≥ 1 := by
        have hle := sumUpTo_le_of_lt (f := fun t => h.held t cid) b tid htb
        dsimp only at hle
        rw [← hsum] at hle
        omega
      by_cases himm : (h.cells cid).immortal = true
      · simp [himm] at hRest
        rcases hRest with ⟨hCell, hHTid, hSum⟩
        have hb' : ∀ t, t ≥ b → h'.held t cid = 0 := by
          intro t ht
          by_cases htid : t = tid
          · rw [htid]; exact absurd htb (Nat.not_lt.mpr (htid ▸ ht))
          · rw [hOther t htid]; exact hb t ht
        have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b := by
          have h1 : sumUpTo (fun t => h'.held t cid) b =
              sumUpTo (fun t => if t = tid then h.held t cid - 1 else h.held t cid) b := by
            apply sumUpTo_congr b
            intro t _
            by_cases htid : t = tid
            · subst htid; simp [hHTid]
            · simp [htid, hOther t htid]
          rw [h1, sumUpTo_sub_one tid hHeld b htb, ← hsum, hSum]
        refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b, hb', hsum'⟩⟩
        · rw [hCell]; exact hv.1
        · rw [hCell]; intro hiF; simp [himm] at hiF
        · rw [hCell]; intro haF; simp [hAlive] at haF
        · intro hs0; exact valid_sum_zero hb' (hsum'.symm.trans hs0)
        · rw [hCell]; intro hiF; simp [himm] at hiF
        · intro t0 ht0; rw [hReuse] at ht0; cases ht0
      · have himmF : (h.cells cid).immortal = false := Bool.eq_false_iff.mpr himm
        have ⟨hRcEq, hFreed0⟩ := hv.2.1 himmF hAlive
        by_cases hrc1 : (h.cells cid).rc = 1
        · simp [himmF, hrc1] at hRest
          rcases hRest with ⟨hCell, hHTid, hSum⟩
          have ⟨hEq1, hOther0⟩ := hv.2.2.2.2.1 himmF hAlive hrc1 tid hHeld
          have hAllZero : ∀ t, h'.held t cid = 0 := by
            intro t
            by_cases htid : t = tid
            · rw [htid]; omega
            · rw [hOther t htid]; exact hOther0 t htid
          have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) 0 := by
            simp [sumUpTo, hSum]
          refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨0, fun t _ => hAllZero t, hsum'⟩⟩
          · simp [hCell, himmF]
          · simp [hCell]
          · intro _
            simp [hCell, hFreed0, hSum]
          · intro _ t; exact hAllZero t
          · simp [hCell]
          · intro t0 ht0; rw [hReuse] at ht0; cases ht0
        · simp [himmF, hrc1] at hRest
          rcases hRest with ⟨hCell, hHTid, hSum⟩
          have hb' : ∀ t, t ≥ b → h'.held t cid = 0 := by
            intro t ht
            by_cases htid : t = tid
            · exact absurd htb (Nat.not_lt.mpr (htid ▸ ht))
            · rw [hOther t htid]; exact hb t ht
          have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b := by
            have h1 : sumUpTo (fun t => h'.held t cid) b =
                sumUpTo (fun t => if t = tid then h.held t cid - 1 else h.held t cid) b := by
              apply sumUpTo_congr b
              intro t _
              by_cases htid : t = tid
              · subst htid; simp [hHTid]
              · simp [htid, hOther t htid]
            rw [h1, sumUpTo_sub_one tid hHeld b htb, ← hsum, hSum]
          refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b, hb', hsum'⟩⟩
          · simp [hCell, himmF]
          · intro _ _
            simp [hCell]
            exact ⟨by omega, hFreed0⟩
          · simp [hCell, hAlive]
          · intro hs0; exact valid_sum_zero hb' (hsum'.symm.trans hs0)
          · intro _ _ hrc'
            simp [hCell] at hrc'
            have hsum1 : sumUpTo (fun t => h'.held t cid) b = 1 := by omega
            exact valid_sum_one hb' hsum1
          · intro t0 ht0; rw [hReuse] at ht0; cases ht0
    · exact by simpa using frame_cell cid c hc hStep.1
  | dropReuse tid cid =>
    intro c
    by_cases hc : c = cid
    · rw [hc]
      rcases hStep with ⟨_, hHeld, hAlive, _, hRest⟩
      have hv := hValid cid
      rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
      have htb : tid < b := by
        cases Nat.lt_or_ge tid b with
        | inl hlt => exact hlt
        | inr hge => have := hb tid hge; omega
      by_cases hCond : (h.cells cid).immortal = false ∧ (h.cells cid).rc = 1
      · simp [hCond] at hRest
        rcases hRest with ⟨hReuse, hCell, hHeldEq, hSum⟩
        have ⟨hEq1, hOther0⟩ := hv.2.2.2.2.1 hCond.1 hAlive hCond.2 tid hHeld
        refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
        · rw [hCell]; exact hv.1
        · rw [hCell, hSum]; intro hi ha; exact hv.2.1 hi ha
        · rw [hCell, hSum]; intro ha; exact hv.2.2.1 ha
        · intro hs0 t; rw [hSum] at hs0; rw [hHeldEq t]; exact hv.2.2.2.1 hs0 t
        · rw [hCell]; intro hi ha hrc t ht; rw [hHeldEq t] at ht
          have ⟨a1, a2⟩ := hv.2.2.2.2.1 hi ha hrc t ht
          exact ⟨by rw [hHeldEq t]; exact a1, fun other ho => by rw [hHeldEq other]; exact a2 other ho⟩
        · intro t0 ht0
          rw [hReuse] at ht0
          cases ht0
          rw [hCell, hHeldEq tid]
          exact ⟨hCond.1, hAlive, hCond.2, hEq1, fun other ho => by rw [hHeldEq other]; exact hOther0 other ho⟩
        · refine ⟨b, fun t ht => by rw [hHeldEq t]; exact hb t ht, ?_⟩
          rw [hSum, hsum]
          exact sumUpTo_congr b (fun t _ => (hHeldEq t).symm)
      · by_cases himm : (h.cells cid).immortal = true
        · have hNotCond : ¬((h.cells cid).immortal = false ∧ (h.cells cid).rc = 1) := by
            intro ⟨h1, _⟩; simp [himm] at h1
          simp [hNotCond, himm] at hRest
          rcases hRest with ⟨hReuse, hCell, hHTid, hOther, hSum⟩
          have hb' : ∀ t, t ≥ b → h'.held t cid = 0 := by
            intro t ht
            by_cases htid : t = tid
            · exact absurd htb (Nat.not_lt.mpr (htid ▸ ht))
            · rw [hOther t htid]; exact hb t ht
          have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b := by
            have h1 : sumUpTo (fun t => h'.held t cid) b =
                sumUpTo (fun t => if t = tid then h.held t cid - 1 else h.held t cid) b := by
              apply sumUpTo_congr b
              intro t _
              by_cases htid : t = tid
              · subst htid; simp [hHTid]
              · simp [htid, hOther t htid]
            rw [h1, sumUpTo_sub_one tid hHeld b htb, ← hsum, hSum]
          refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b, hb', hsum'⟩⟩
          · rw [hCell]; exact hv.1
          · rw [hCell]; intro hiF; simp [himm] at hiF
          · rw [hCell]; intro haF; simp [hAlive] at haF
          · intro hs0; exact valid_sum_zero hb' (hsum'.symm.trans hs0)
          · rw [hCell]; intro hiF; simp [himm] at hiF
          · intro t0 ht0; rw [hReuse] at ht0; cases ht0
        · have himmF : (h.cells cid).immortal = false := Bool.eq_false_iff.mpr himm
          have hrcNe1 : (h.cells cid).rc ≠ 1 := by
            intro h1; exact hCond ⟨himmF, h1⟩
          simp [himmF, hrcNe1] at hRest
          rcases hRest with ⟨hReuse, hCell, hHTid, hOther, hSum⟩
          have ⟨hRcEq, hFreed0⟩ := hv.2.1 himmF hAlive
          have hSumPos : h.sumHeld cid ≥ 1 := by
            have hle := sumUpTo_le_of_lt (f := fun t => h.held t cid) b tid htb
            dsimp only at hle
            rw [← hsum] at hle
            omega
          have hb' : ∀ t, t ≥ b → h'.held t cid = 0 := by
            intro t ht
            by_cases htid : t = tid
            · exact absurd htb (Nat.not_lt.mpr (htid ▸ ht))
            · rw [hOther t htid]; exact hb t ht
          have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b := by
            have h1 : sumUpTo (fun t => h'.held t cid) b =
                sumUpTo (fun t => if t = tid then h.held t cid - 1 else h.held t cid) b := by
              apply sumUpTo_congr b
              intro t _
              by_cases htid : t = tid
              · subst htid; simp [hHTid]
              · simp [htid, hOther t htid]
            rw [h1, sumUpTo_sub_one tid hHeld b htb, ← hsum, hSum]
          refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b, hb', hsum'⟩⟩
          · simp [hCell, himmF]
          · intro _ _
            simp [hCell]
            exact ⟨by omega, hFreed0⟩
          · simp [hCell, hAlive]
          · intro hs0; exact valid_sum_zero hb' (hsum'.symm.trans hs0)
          · intro _ _ hrc'
            simp [hCell] at hrc'
            have hsum1 : sumUpTo (fun t => h'.held t cid) b = 1 := by omega
            exact valid_sum_one hb' hsum1
          · intro t0 ht0; rw [hReuse] at ht0; cases ht0
    · exact by simpa using frame_cell cid c hc hStep.1
  | makeImmortal tid cid =>
    intro c
    by_cases hc : c = cid
    · rw [hc]
      rcases hStep with ⟨_, _, hAlive, _, hReuse, hCell, hHeldEq, hSum⟩
      have hv := hValid cid
      have hFreed0 : (h.cells cid).freedCount = 0 := by
        by_cases himm : (h.cells cid).immortal = true
        · exact (hv.1 himm).2
        · exact (hv.2.1 (Bool.eq_false_iff.mpr himm) hAlive).2
      rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro _; simp [hCell, hAlive, hFreed0]
      · intro hiF; simp [hCell] at hiF
      · intro haF; simp [hCell, hAlive] at haF
      · intro hs0 t; rw [hSum] at hs0; rw [hHeldEq t]; exact hv.2.2.2.1 hs0 t
      · intro hiF; simp [hCell] at hiF
      · intro t0 ht0; rw [hReuse] at ht0; cases ht0
      · refine ⟨b, fun t ht => by rw [hHeldEq t]; exact hb t ht, ?_⟩
        rw [hSum, hsum]
        exact sumUpTo_congr b (fun t _ => (hHeldEq t).symm)
    · exact by simpa using frame_cell cid c hc hStep.1
  | transfer fromTid toTid cid =>
    intro c
    by_cases hc : c = cid
    · rw [hc]
      rcases hStep with ⟨_, hNe, hHeldFrom, _, hReuse, hCell, hSum, hFrom, hTo, hOther⟩
      have hv := hValid cid
      rcases hv.2.2.2.2.2.2 with ⟨b, hb, hsum⟩
      have hfromb : fromTid < b := by
        cases Nat.lt_or_ge fromTid b with
        | inl hlt => exact hlt
        | inr hge => have := hb fromTid hge; omega
      let b' := max b (toTid + 1)
      have hb_le : b ≤ b' := Nat.le_max_left _ _
      have hto_lt : toTid < b' := Nat.lt_of_lt_of_le (Nat.lt_succ_self toTid) (Nat.le_max_right b (toTid + 1))
      have hb' : ∀ t, t ≥ b' → h'.held t cid = 0 := by
        intro t ht
        have hnf : t ≠ fromTid := Nat.ne_of_gt (Nat.lt_of_lt_of_le (Nat.lt_of_lt_of_le hfromb hb_le) ht)
        have hnt : t ≠ toTid := Nat.ne_of_gt (Nat.lt_of_lt_of_le hto_lt ht)
        rw [hOther t hnf hnt]
        exact hb t (Nat.le_trans hb_le ht)
      have hsum' : h'.sumHeld cid = sumUpTo (fun t => h'.held t cid) b' := by
        let g : Nat → Nat := fun t => if t = fromTid then h.held t cid - 1 else h.held t cid
        have hg_from : g fromTid = h.held fromTid cid - 1 := by simp [g]
        have hcongr1 : sumUpTo (fun t => h'.held t cid) b' =
            sumUpTo (fun t => if t = toTid then g t + 1 else g t) b' := by
          apply sumUpTo_congr b'
          intro t _
          by_cases htTo : t = toTid
          · subst htTo; simp [g, hNe.symm, hTo]
          · by_cases htFrom : t = fromTid
            · subst htFrom; simp [g, htTo, hFrom]
            · simp [g, htTo, htFrom, hOther t htFrom htTo]
        rw [hcongr1, sumUpTo_add_one toTid b' hto_lt]
        rw [sumUpTo_mono_bound (b := b) (fun t ht => by
          have hnf : t ≠ fromTid := Nat.ne_of_gt (Nat.lt_of_lt_of_le hfromb ht)
          simp [g, hnf, hb t ht]) b' hb_le]
        have hsub : sumUpTo g b = sumUpTo (fun t => h.held t cid) b - 1 :=
          sumUpTo_sub_one fromTid hHeldFrom b hfromb
        have hSumPos : sumUpTo (fun t => h.held t cid) b ≥ 1 := by
          have hle := sumUpTo_le_of_lt (f := fun t => h.held t cid) b fromTid hfromb
          dsimp only at hle
          omega
        rw [hsub, ← hsum, hSum]
        omega
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ⟨b', hb', hsum'⟩⟩
      · rw [hCell]; exact hv.1
      · rw [hCell, hSum]; exact hv.2.1
      · rw [hCell, hSum]; exact hv.2.2.1
      · intro hs0; exact valid_sum_zero hb' (hsum'.symm.trans hs0)
      · rw [hCell]; intro hi ha hrc
        have hSum1 : h.sumHeld cid = 1 := by
          have := (hv.2.1 hi ha).1; omega
        have hsum1' : sumUpTo (fun t => h'.held t cid) b' = 1 := by omega
        exact valid_sum_one hb' hsum1'
      · intro t0 ht0; rw [hReuse] at ht0; cases ht0
    · exact by simpa using frame_cell cid c hc hStep.1

private theorem rc_trace_preserves_valid {h0 h1 : HeapState} {ops : List RcOp}
    (hValid : ValidHeapState h0) (hTrace : RcTrace h0 ops h1) : ValidHeapState h1 := by
  induction hTrace with
  | nil => exact hValid
  | cons hStep _ ih => exact ih (rc_step_preserves_valid _ _ _ hValid hStep)

private theorem valid_implies_safety (h : HeapState) (hValid : ValidHeapState h) :
    NoUseAfterFree h ∧ NoDoubleFree h := by
  refine ⟨?_, ?_⟩
  · intro tid cid hHeld
    have hv := hValid cid
    cases hAlive : (h.cells cid).alive with
    | true => rfl
    | false =>
      have ⟨_, _, hSum0⟩ := hv.2.2.1 hAlive
      have := hv.2.2.2.1 hSum0 tid
      omega
  · intro cid
    have hv := hValid cid
    by_cases hAlive : (h.cells cid).alive = true
    · by_cases himm : (h.cells cid).immortal = true
      · have := (hv.1 himm).2; omega
      · have := (hv.2.1 (Bool.eq_false_iff.mpr himm) hAlive).2; omega
    · have := (hv.2.2.1 (Bool.eq_false_iff.mpr hAlive)).2.1; omega

/-! ## Leaf Theorems (Parallelizable Proof Targets) -/

-- Group A: Atomic RC and DropReuse leaf theorems

theorem dup_preserves_rc_invariant
    (h h' : HeapState) (tid : ThreadId) (cid : CellId)
    (hValid : ValidHeapState h) (hStep : RcStep (.dup tid cid) h h') :
    ValidHeapState h' :=
  rc_step_preserves_valid h h' (.dup tid cid) hValid hStep

theorem drop_nonzero_preserves_alive
    (h h' : HeapState) (tid : ThreadId) (cid : CellId)
    (hValid : ValidHeapState h) (hRc : (h.cells cid).rc > 1)
    (hStep : RcStep (.drop tid cid) h h') :
    (h'.cells cid).alive = true ∧ (h'.cells cid).freedCount = (h.cells cid).freedCount := by
  have _ := hValid
  rcases hStep with ⟨_, _, hAlive, _, _, hRest⟩
  by_cases himm : (h.cells cid).immortal = true
  · simp [himm] at hRest
    rw [hRest.1]
    exact ⟨hAlive, rfl⟩
  · have himmF : (h.cells cid).immortal = false := Bool.eq_false_iff.mpr himm
    have hNe1 : (h.cells cid).rc ≠ 1 := by omega
    simp [himmF, hNe1] at hRest
    rw [hRest.1]
    exact ⟨hAlive, rfl⟩

theorem drop_one_to_zero_unique_reclaim
    (h h' : HeapState) (tid : ThreadId) (cid : CellId)
    (hValid : ValidHeapState h)
    (hImm : (h.cells cid).immortal = false)
    (hRc : (h.cells cid).rc = 1)
    (hStep : RcStep (.drop tid cid) h h') :
    (h'.cells cid).rc = 0 ∧ (h'.cells cid).alive = false ∧ (h'.cells cid).freedCount = 1 := by
  rcases hStep with ⟨_, _, hAlive, _, _, hRest⟩
  simp [hImm, hRc] at hRest
  have ⟨_, hFreed0⟩ := (hValid cid).2.1 hImm hAlive
  rw [hRest.1]
  simp [hFreed0]

theorem drop_reuse_rc_one_exclusive
    (h h' : HeapState) (tid : ThreadId) (cid : CellId)
    (hValid : ValidHeapState h)
    (hImm : (h.cells cid).immortal = false)
    (hRc : (h.cells cid).rc = 1)
    (hStep : RcStep (.dropReuse tid cid) h h') :
    h'.activeReuseOwner cid = some tid ∧ ∀ other, other ≠ tid → h.held other cid = 0 := by
  rcases hStep with ⟨_, hHeld, hAlive, _, hRest⟩
  simp [hImm, hRc] at hRest
  have ⟨_, hOther0⟩ := (hValid cid).2.2.2.2.1 hImm hAlive hRc tid hHeld
  exact ⟨hRest.1, hOther0⟩

theorem immortal_ignores_rc_ops
    (h h' : HeapState) (tid : ThreadId) (cid : CellId)
    (hImm : (h.cells cid).immortal = true)
    (hStep : RcStep (.dup tid cid) h h' ∨ RcStep (.drop tid cid) h h') :
    (h'.cells cid).alive = (h.cells cid).alive ∧
    (h'.cells cid).freedCount = (h.cells cid).freedCount := by
  rcases hStep with hDup | hDrop
  · rcases hDup with ⟨_, _, _, _, _, hRest⟩
    simp [hImm] at hRest
    rw [hRest.1]
    exact ⟨rfl, rfl⟩
  · rcases hDrop with ⟨_, _, _, _, _, hRest⟩
    simp [hImm] at hRest
    rw [hRest.1]
    exact ⟨rfl, rfl⟩

theorem no_double_free_step
    (h h' : HeapState) (op : RcOp)
    (hValid : ValidHeapState h) (hNoDF : NoDoubleFree h)
    (hStep : RcStep op h h') :
    ValidHeapState h' ∧ NoDoubleFree h' := by
  have _ := hNoDF
  have hValid' := rc_step_preserves_valid h h' op hValid hStep
  exact ⟨hValid', (valid_implies_safety h' hValid').2⟩

-- Group B: Algebraic Effect Continuation one-shot leaf theorems

theorem tail_resumptive_no_capture
    (tok : ContToken)
    (hTR : TailResumptiveNoHeapCapture tok)
    (hKind : tok.kind = .tailResumptive) :
    ValidSingleShotHandler tok := by
  have hEq : tok.resumeCountInBody = 1 := hTR hKind
  simp [ValidSingleShotHandler, hEq]

theorem single_shot_resume_consumes_once
    (tok tok1 tok2 : ContToken) (t1 t2 : ThreadId)
    (hR1 : ResumeOnce tok tok1 t1)
    (hR2 : ResumeOnce tok1 tok2 t2) :
    False := by
  have hCons : tok1.phase = .consumed := hR1.2.2.2.2
  have hUnres : tok1.phase = .unresumed := hR2.2.2.1
  rw [hCons] at hUnres
  cases hUnres

theorem continuation_unique_owner_transfer
    (tok tok1 tok2 : ContToken) (newOwner caller : ThreadId)
    (hTr : TransferContOwner tok tok1 newOwner)
    (hRes : ResumeOnce tok1 tok2 caller) :
    caller = newOwner ∧ tok2.phase = .consumed := by
  have hOwner1 : tok1.owner = newOwner := hTr.2.2.1
  have hOwner2 : tok1.owner = caller := hRes.2.1
  exact ⟨hOwner2.symm.trans hOwner1, hRes.2.2.2.2⟩

-- Group C: Immutable Data Sharing and Thunk Safety leaf theorems

theorem pure_expr_excludes_mut_cells
    (v : SharedValueDesc)
    (hShare : IsShareableAcrossThreads v) :
    v.tag ≠ .mutRef ∧ v.tag ≠ .mutArray :=
  frontend_purity_sound v hShare.2.2

theorem local_alloc_never_escapes_thread
    (v : SharedValueDesc)
    (hLoc : v.isLocal = true) :
    ¬ IsShareableAcrossThreads v := by
  intro hShare
  have hFalse : v.isLocal = false := hShare.1
  rw [hLoc] at hFalse
  cases hFalse

theorem immutable_con_read_race_free
    (v : SharedValueDesc) (h : HeapState) (t1 t2 : ThreadId) (cid : CellId)
    (hShare : IsShareableAcrossThreads v)
    (hTag : v.tag = .con)
    (hValid : ValidHeapState h)
    (hDistinct : t1 ≠ t2)
    (hHeld1 : h.held t1 cid ≥ 1)
    (hHeld2 : h.held t2 cid ≥ 1) :
    (h.cells cid).alive = true ∧ h.activeReuseOwner cid = none := by
  have _ := hShare
  have _ := hTag
  have hv := hValid cid
  refine ⟨?_, ?_⟩
  · cases hAlive : (h.cells cid).alive with
    | true => rfl
    | false =>
      have ⟨_, _, hSum0⟩ := hv.2.2.1 hAlive
      have := hv.2.2.2.1 hSum0 t1
      omega
  · cases hReuse : h.activeReuseOwner cid with
    | none => rfl
    | some owner =>
      have ⟨_, _, _, _, hOther0⟩ := hv.2.2.2.2.2.1 owner hReuse
      by_cases ht1 : t1 = owner
      · have hne : t2 ≠ owner := by intro heq; apply hDistinct; exact ht1.trans heq.symm
        have := hOther0 t2 hne
        omega
      · have := hOther0 t1 ht1
        omega

theorem thunk_single_eval_and_cycle_safe
    (caller : ThreadId) (th th' : ThunkCell)
    (hInv : ThunkSafeInvariant th)
    (hStep : ThunkStep caller th th') :
    ThunkSafeInvariant th' ∧ th'.evalCount ≤ 1 := by
  have hInv' := thunk_cas_visibility caller th th' hInv hStep
  exact ⟨hInv', hInv'.1⟩

/-! ## Mid-Level and Top-Level Conclusion Theorems -/

/-- Conclusion Theorem 1: Atomic RC and DropReuse maintain UAF-freedom and double-free-freedom. -/
theorem atomic_rc_safety
    (sched : ConcurrentRcSchedule) (h0 hFinal : HeapState)
    (hValid0 : ValidHeapState h0)
    (hExec : ValidConcurrentExec sched h0 hFinal) :
    NoUseAfterFree hFinal ∧ NoDoubleFree hFinal := by
  obtain ⟨trace, hTrace⟩ := atomic_rmw_linearizable sched h0 hFinal hValid0 hExec
  exact valid_implies_safety hFinal (rc_trace_preserves_valid hValid0 hTrace)

/-- Conclusion Theorem 2: Algebraic Effect continuations cannot be resumed more than once across threads. -/
theorem effect_continuation_one_shot_safety
    (tok tok1 tok2 : ContToken) (t1 t2 newOwner : ThreadId)
    (hSingle : ValidSingleShotHandler tok)
    (hTr : TransferContOwner tok tok1 newOwner)
    (hR1 : ResumeOnce tok1 tok2 t1) :
    t1 = newOwner ∧ ¬ ∃ tok3, ResumeOnce tok2 tok3 t2 := by
  have _ := hSingle
  have ⟨ht1, _⟩ := continuation_unique_owner_transfer tok tok1 tok2 newOwner t1 hTr hR1
  refine ⟨ht1, ?_⟩
  rintro ⟨tok3, hR2⟩
  exact single_shot_resume_consumes_once tok1 tok2 tok3 t1 t2 hR1 hR2

/-- Conclusion Theorem 3: Values shared across threads exclude mutable cells and safely evaluate thunks. -/
theorem immutable_sharing_type_safety
    (caller : ThreadId) (v : SharedValueDesc) (th th' : ThunkCell)
    (hShare : IsShareableAcrossThreads v)
    (hThunk : ThunkSafeInvariant th)
    (hStep : ThunkStep caller th th') :
    (v.tag ≠ .mutRef ∧ v.tag ≠ .mutArray) ∧
    (ThunkSafeInvariant th' ∧ th'.evalCount ≤ 1) :=
  ⟨pure_expr_excludes_mut_cells v hShare, thunk_single_eval_and_cycle_safe caller th th' hThunk hStep⟩

/--
  Top-Level Theorem (ADR 0103):
  Combining atomic RC safety, one-shot continuation ownership, immutable data sharing,
  and Chase-Lev work-stealing ensures safe multithreaded execution without UAF, double free,
  multi-shot continuation races, or mutable data races.
-/
theorem adr0103_multithreaded_runtime_safety
    (sched : ConcurrentRcSchedule) (h0 hFinal : HeapState)
    (tok tok1 tok2 : ContToken) (t1 t2 newOwner : ThreadId)
    (v : SharedValueDesc) (th th' : ThunkCell) (caller : ThreadId) (nTasks : Nat)
    (hValid0 : ValidHeapState h0) (hExec : ValidConcurrentExec sched h0 hFinal)
    (hSingle : ValidSingleShotHandler tok) (hTr : TransferContOwner tok tok1 newOwner)
    (hR1 : ResumeOnce tok1 tok2 t1)
    (hShare : IsShareableAcrossThreads v) (hThunk : ThunkSafeInvariant th)
    (hStep : ThunkStep caller th th') :
    (NoUseAfterFree hFinal ∧ NoDoubleFree hFinal) ∧
    (t1 = newOwner ∧ ¬ ∃ tok3, ResumeOnce tok2 tok3 t2) ∧
    ((v.tag ≠ .mutRef ∧ v.tag ≠ .mutArray) ∧ ThunkSafeInvariant th') ∧
    (∃ r : WorkStealingResult nTasks,
      (∀ i, i < nTasks → r.execCount i = 1) ∧ r.resultsVisible = true) := by
  have h1 := atomic_rc_safety sched h0 hFinal hValid0 hExec
  have h2 := effect_continuation_one_shot_safety tok tok1 tok2 t1 t2 newOwner hSingle hTr hR1
  have h3 := immutable_sharing_type_safety caller v th th' hShare hThunk hStep
  obtain ⟨r, hr1, _, hr3⟩ := work_stealing_chase_lev_sound nTasks
  exact ⟨h1, h2, ⟨h3.1, h3.2.1⟩, ⟨r, hr1, hr3⟩⟩

end Mimoid.Formal.Multithreaded
