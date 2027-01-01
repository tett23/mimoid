import Mimoid.Spec
/-!
# Facts for proofs about programs (ADR 0471)

`Stops P ρ J e Q` says that `e` stops with a value that meets `Q`. There is one rule for each
expression, which goes from the proposition to the parts, so that a proof does not name the
variables, the functions, or the delayed expressions of the program. The tactic `mcore` applies
these rules as far as the program decides them.
-/
namespace Mimoid

variable {P : Program}

/-! ## Computations that stop with a property -/

/-- `e` stops with a value that meets `Q`. -/
def Stops (P : Program) (ρ : Env) (J : Joins) (e : Expr) (Q : Val → Prop) : Prop :=
  ∃ v, Eval P ρ J e v ∧ Q v

/-- The expressions stop with values that meet `Q`. -/
def AllStop (P : Program) (ρ : Env) (es : List Expr) (Q : List Val → Prop) : Prop :=
  ∃ vs, Evals P ρ es vs ∧ Q vs

/-- The call of `f` stops with a value that meets `Q`. This is the form of `Computes`. -/
abbrev CallStops (P : Program) (f : FnName) (vs : List Val) (Q : Val → Prop) : Prop :=
  ∃ r, Calls P f vs r ∧ Q r

/-- `v`, when it is needed, stops with a value that meets `Q`. -/
def ForceStops (P : Program) (v : Val) (Q : Val → Prop) : Prop :=
  ∃ w, Forces P v w ∧ Q w

/-- The closure `w`, called with one or more values, stops with a value that meets `Q`. -/
def CloStops (P : Program) (w : Val) (vs : List Val) (Q : Val → Prop) : Prop :=
  ∃ g cs, w = .clo g cs ∧ CallStops P g (cs ++ vs) Q

/-- The delayed function `f`, called with one or more values, stops with a value that meets
`Q`. -/
abbrev ApplyStops (P : Program) (f : Val) (vs : List Val) (Q : Val → Prop) : Prop :=
  ForceStops P f fun w => CloStops P w vs Q

theorem CallStops.mono (h : CallStops P f vs Q) (hq : ∀ r, Q r → R r) : CallStops P f vs R :=
  let ⟨r, hr, h⟩ := h; ⟨r, hr, hq r h⟩
theorem Stops.mono (h : Stops P ρ J e Q) (hq : ∀ r, Q r → R r) : Stops P ρ J e R :=
  let ⟨r, hr, h⟩ := h; ⟨r, hr, hq r h⟩
theorem ForceStops.mono (h : ForceStops P v Q) (hq : ∀ r, Q r → R r) : ForceStops P v R :=
  let ⟨r, hr, h⟩ := h; ⟨r, hr, hq r h⟩
theorem CloStops.mono (h : CloStops P w vs Q) (hq : ∀ r, Q r → R r) : CloStops P w vs R :=
  let ⟨g, cs, e, h⟩ := h; ⟨g, cs, e, h.mono hq⟩
theorem ApplyStops.mono (h : ApplyStops P f vs Q) (hq : ∀ r, Q r → R r) : ApplyStops P f vs R :=
  ForceStops.mono h fun _ h => h.mono hq

/-! ### One rule for each expression -/

theorem Stops.var (h : ρ.get x = some v) (q : Q v) : Stops P ρ J (.var x) Q := ⟨v, .var h, q⟩
theorem Stops.int (q : Q (.raw (.ofInt 64 n))) : Stops P ρ J (.int n) Q := ⟨_, .int, q⟩
theorem Stops.big (q : Q (.exact n)) : Stops P ρ J (.big n) Q := ⟨_, .big, q⟩
theorem Stops.bool (q : Q (.bool b)) : Stops P ρ J (.bool b) Q := ⟨_, .bool, q⟩
theorem Stops.str (q : Q (.str s)) : Stops P ρ J (.str s) Q := ⟨_, .str, q⟩
theorem Stops.unit (q : Q .unit) : Stops P ρ J .unit Q := ⟨_, .unit, q⟩

theorem Stops.let_ (h : Stops P ρ .nil e fun v => Stops P ((x, v) :: ρ) J b Q) :
    Stops P ρ J (.let_ x e b) Q :=
  let ⟨_, he, w, hb, q⟩ := h; ⟨w, .let_ he hb, q⟩

theorem Stops.thunk (h : Stops P ((x, .thunk ρ e) :: ρ) J b Q) : Stops P ρ J (.thunk x e b) Q :=
  let ⟨w, hb, q⟩ := h; ⟨w, .thunk hb, q⟩

theorem Stops.letrec (h : Stops P (recEnv ρ bs) J b Q) : Stops P ρ J (.letrec bs b) Q :=
  let ⟨w, hb, q⟩ := h; ⟨w, .letrec hb, q⟩

theorem Stops.force (h : Stops P ρ .nil e fun v => ForceStops P v Q) : Stops P ρ J (.force e) Q :=
  let ⟨_, he, w, hf, q⟩ := h; ⟨w, .force he hf, q⟩

theorem Stops.join (h : Stops P ρ (.cons j ps b ρ J) k Q) : Stops P ρ J (.join j ps b k) Q :=
  let ⟨w, hk, q⟩ := h; ⟨w, .join hk, q⟩

/-- What is left of `jump` when the arguments are known. -/
def JumpStops (P : Program) (ps : List Var) (b : Expr) (ρ : Env) (J : Joins) (Q : Val → Prop)
    (vs : List Val) : Prop :=
  ∃ ρ', bindAll ps vs ρ = some ρ' ∧ Stops P ρ' J b Q

theorem JumpStops.of (hp : bindAll ps vs ρ = some ρ') (h : Stops P ρ' J b Q) :
    JumpStops P ps b ρ J Q vs := ⟨_, hp, h⟩

theorem Stops.jump (hj : J.find j = some (ps, b, ρ', J'))
    (h : AllStop P ρ as (JumpStops P ps b ρ' J' Q)) :
    Stops P ρ J (.jump j as) Q :=
  let ⟨_, hs, _, hp, w, hb, q⟩ := h; ⟨w, .jump hj hs hp hb, q⟩

/-- What is left of an operation when the operands are known. -/
def PrimStops (op : Op) (kind : IntKind) (Q : Val → Prop) (vs : List Val) : Prop :=
  ∃ w, op.eval kind vs = some w ∧ Q w

theorem PrimStops.of {op : Op} (h : op.eval kind vs = some w) (q : Q w) :
    PrimStops op kind Q vs := ⟨_, h, q⟩

theorem Stops.prim (h : AllStop P ρ as (PrimStops op kind Q)) :
    Stops P ρ J (.prim op kind as) Q :=
  let ⟨_, hs, w, ho, q⟩ := h; ⟨w, .prim hs ho, q⟩

theorem Stops.con (h : AllStop P ρ as fun vs => Q (.con t vs)) : Stops P ρ J (.con t as) Q :=
  let ⟨_, hs, q⟩ := h; ⟨_, .con hs, q⟩

theorem Stops.clo (h : AllStop P ρ as fun vs => Q (.clo f vs)) : Stops P ρ J (.clo f as) Q :=
  let ⟨_, hs, q⟩ := h; ⟨_, .clo hs, q⟩

/-- What is left of `case` when the value is known. -/
def CaseStops (P : Program) (ρ : Env) (J : Joins) (alts : List (Nat × List Var × Expr))
    (d : Option Expr) (Q : Val → Prop) (v : Val) : Prop :=
  ∃ t fs ρ' b, v = .con t fs ∧ pick ρ t fs d alts = some (ρ', b) ∧ Stops P ρ' J b Q

theorem Stops.case (h : Stops P ρ .nil s (CaseStops P ρ J alts d Q)) :
    Stops P ρ J (.case s alts d) Q :=
  let ⟨_, hs, _, _, _, _, e, hp, w, hb, q⟩ := h; ⟨w, .case (e ▸ hs) hp hb, q⟩

theorem CaseStops.con (hp : pick ρ t fs d alts = some (ρ', b)) (h : Stops P ρ' J b Q) :
    CaseStops P ρ J alts d Q (.con t fs) :=
  ⟨_, _, _, _, rfl, hp, h⟩

/-- What is left of `ite` when the condition is known. -/
def IteStops (P : Program) (ρ : Env) (J : Joins) (t e : Expr) (Q : Val → Prop) (v : Val) : Prop :=
  ∃ b, v = .bool b ∧ Stops P ρ J (cond b t e) Q

theorem Stops.ite (h : Stops P ρ .nil c (IteStops P ρ J t e Q)) : Stops P ρ J (.ite c t e) Q :=
  let ⟨_, hc, _, e, w, hb, q⟩ := h; ⟨w, .ite (e ▸ hc) hb, q⟩

theorem IteStops.true (h : Stops P ρ J t Q) : IteStops P ρ J t e Q (.bool .true) := ⟨_, rfl, h⟩
theorem IteStops.false (h : Stops P ρ J e Q) : IteStops P ρ J t e Q (.bool .false) := ⟨_, rfl, h⟩
theorem IteStops.known (hb : b = c) (h : Stops P ρ J (cond c t e) Q) :
    IteStops P ρ J t e Q (.bool b) := ⟨_, rfl, hb ▸ h⟩
theorem IteStops.split (ht : b = .true → Stops P ρ J t Q) (hf : b = .false → Stops P ρ J e Q) :
    IteStops P ρ J t e Q (.bool b) := by
  cases b with
  | true => exact ⟨_, rfl, ht rfl⟩
  | false => exact ⟨_, rfl, hf rfl⟩

theorem Stops.app (h : AllStop P ρ as fun vs => CallStops P f vs Q) : Stops P ρ J (.app f as) Q :=
  let ⟨_, hs, w, hc, q⟩ := h; ⟨w, .app hs hc, q⟩

/-- The arguments come first here, so that what is left is a goal `ApplyStops`. -/
theorem Stops.call (h : AllStop P ρ (a :: as) fun vs => Stops P ρ .nil f fun w => CloStops P w vs Q) :
    Stops P ρ J (.call f (a :: as)) Q :=
  let ⟨_, hs, _, hf, _, _, e, w, hc, q⟩ := h; ⟨w, .call (e ▸ hf) hs hc, q⟩

theorem CloStops.clo (h : CallStops P g (cs ++ vs) Q) : CloStops P (.clo g cs) vs Q :=
  ⟨g, cs, rfl, h⟩

/-- A call that leaves parameters open. `mcore` does not choose it over `Stops.call`. -/
theorem Stops.callPartial (h : Stops P ρ .nil f fun w => AllStop P ρ (a :: as) fun vs =>
      ∃ g cs fn, w = .clo g cs ∧ P.find g = some fn ∧ (cs ++ vs).length < fn.params.length ∧
        Q (.clo g (cs ++ vs))) :
    Stops P ρ J (.call f (a :: as)) Q :=
  let ⟨_, hf, _, hs, _, _, _, e, hg, hl, q⟩ := h; ⟨_, .callPartial (e ▸ hf) hs hg hl, q⟩

theorem Stops.assume (hp : p.holds ρ = true) (h : Stops P ρ J b Q) : Stops P ρ J (.assume p b) Q :=
  let ⟨w, hb, q⟩ := h; ⟨w, .assume hp hb, q⟩

theorem AllStop.nil (q : Q []) : AllStop P ρ [] Q := ⟨_, .nil, q⟩
theorem AllStop.cons (h : Stops P ρ .nil e fun v => AllStop P ρ es fun vs => Q (v :: vs)) :
    AllStop P ρ (e :: es) Q :=
  let ⟨_, he, _, hs, q⟩ := h; ⟨_, .cons he hs, q⟩

/-- Goes into the function `f`. -/
theorem CallStops.enter (hf : P.find f = some fn) (hp : bindAll fn.params vs [] = some ρ)
    (h : Stops P ρ .nil fn.body Q) : CallStops P f vs Q :=
  let ⟨w, hb, q⟩ := h; ⟨w, .mk hf hp hb, q⟩

/-- `CallStops.enter` for a function of `Q`, in any program that has the functions of `Q`. -/
theorem CallStops.enterOf (h : P.Has Q) (hf : Q.find f = some fn)
    (hp : bindAll fn.params vs [] = some ρ) (hs : Stops P ρ .nil fn.body R) : CallStops P f vs R :=
  CallStops.enter (h _ _ hf) hp hs

theorem ForceStops.done (h : v.delayed = false) (q : Q v) : ForceStops P v Q := ⟨v, .done h, q⟩
theorem ForceStops.of (h : Forces P v w) (q : Q w) : ForceStops P v Q := ⟨w, h, q⟩
theorem ForceStops.thunk (h : Stops P ρ .nil e fun v => ForceStops P v Q) :
    ForceStops P (.thunk ρ e) Q :=
  let ⟨_, he, w, hf, q⟩ := h; ⟨w, .thunk he hf, q⟩
theorem ForceStops.recs (h : Stops P (recEnv ρ bs) .nil e fun v => ForceStops P v Q) :
    ForceStops P (.recs ρ bs e) Q :=
  let ⟨_, he, w, hf, q⟩ := h; ⟨w, .recs he hf, q⟩

/-! ## Delayed values -/

theorem Forces.not_delayed (h : Forces P v w) : w.delayed = false := by
  induction h using Forces.rec (motive_1 := fun _ _ _ _ _ => True) (motive_2 := fun _ _ _ _ => True)
    (motive_3 := fun _ _ _ _ => True) <;> first | trivial | assumption

theorem Forces.iff (h : Forces P v w) (u : Val) : Forces P v u ↔ Forces P w u := by
  constructor
  · intro h'; exact h.det h' ▸ .done h.not_delayed
  · intro h'; exact Forces.det (.done h.not_delayed) h' ▸ h

/-- A relation that depends only on what a value gives when it is needed. The relations of this
file are such relations, and so a delayed expression is related to what its value is related
to. -/
class Lazy (P : outParam Program) (R : Val → α → Prop) : Prop where
  same : (∀ w, Forces P v w ↔ Forces P u w) → R u x → R v x

theorem Lazy.forces [Lazy P R] (h : Forces P v w) : R v x ↔ R w x :=
  ⟨same fun u => (h.iff u).symm, same h.iff⟩

theorem Lazy.of_force [Lazy P R] (h : ForceStops P v (R · x)) : R v x :=
  let ⟨_, hf, h⟩ := h; (Lazy.forces hf).2 h

theorem Lazy.delay [Lazy P R] (h : Stops P ρ .nil e (R · x)) : R (.thunk ρ e) x := by
  obtain ⟨v, he, h⟩ := h
  refine same (fun w => ⟨?_, .thunk he⟩) h
  intro h'
  cases h' with
  | done h => cases h
  | thunk he' hf => cases he.det he'; exact hf

theorem Lazy.delayRec [Lazy P R] (h : Stops P (recEnv ρ bs) .nil e (R · x)) :
    R (.recs ρ bs e) x := by
  obtain ⟨v, he, h⟩ := h
  refine same (fun w => ⟨?_, .recs he⟩) h
  intro h'
  cases h' with
  | done h => cases h
  | recs he' hf => cases he.det he'; exact hf

private theorem force_same (he : Eval P ρ .nil e v) (w : Val) :
    (∃ u, Eval P ρ .nil (.force e) u ∧ Forces P u w) ↔ Forces P v w := by
  constructor
  · rintro ⟨_, h, hw⟩
    cases h with
    | force he' hf => cases he.det he'; exact (hf.iff w).2 hw
  · exact fun h => ⟨w, .force he h, .done h.not_delayed⟩

/-- A delayed `force e` is related to what the value of `e` is related to, even when that value would
not stop: nobody has needed it yet. -/
theorem Lazy.delayForce [Lazy P R] (h : Stops P ρ .nil e (R · x)) :
    R (.thunk ρ (.force e)) x := by
  obtain ⟨v, he, h⟩ := h
  refine same (fun w => .trans ⟨?_, fun ⟨_, h, h'⟩ => .thunk h h'⟩ (force_same he w)) h
  intro h'
  cases h' with
  | done h => cases h
  | thunk he' hf => exact ⟨_, he', hf⟩

theorem Lazy.delayRecForce [Lazy P R] (h : Stops P (recEnv ρ bs) .nil e (R · x)) :
    R (.recs ρ bs (.force e)) x := by
  obtain ⟨v, he, h⟩ := h
  refine same (fun w => .trans ⟨?_, fun ⟨_, h, h'⟩ => .recs h h'⟩ (force_same he w)) h
  intro h'
  cases h' with
  | done h => cases h
  | recs he' hf => exact ⟨_, he', hf⟩

/-- What a value stops with is not delayed: to need it again changes nothing. -/
theorem ForceStops.again (h : ForceStops P v Q) : ForceStops P v (ForceStops P · Q) :=
  let ⟨w, hf, q⟩ := h; ⟨w, hf, w, .done hf.not_delayed, q⟩

/-! ## Values that stand for values of Lean -/

/-- The constructors of a list, which all the frontends use. -/
def Tag.nil : Nat := 100
def Tag.cons : Nat := 101

/-- `v` stops with the 64-bit integer `n`. -/
def IsInt (P : Program) (v : Val) (n : BitVec 64) : Prop := Forces P v (.raw n)
/-- `v` stops with the exact integer `n`. -/
def IsExact (P : Program) (v : Val) (n : Int) : Prop := Forces P v (.exact n)
/-- `v` stops with the boolean `b`. -/
def IsBool (P : Program) (v : Val) (b : Bool) : Prop := Forces P v (.bool b)

/-- `v` stops with the character `c`, which the program keeps as the number of its code point.
A surrogate code point is not a `Char` of Lean. -/
def IsChar (P : Program) (v : Val) (c : Char) : Prop := Forces P v (.raw (.ofNat 64 c.toNat))

/-- `v` is a finite list, and its elements match the elements of `xs` by `R`, in order. -/
inductive IsList (P : Program) (R : Val → α → Prop) : Val → List α → Prop
  | nil : Forces P v (.con Tag.nil []) → IsList P R v []
  | cons : Forces P v (.con Tag.cons [h, t]) → R h x → IsList P R t xs → IsList P R v (x :: xs)

/-- `v` stops with `nothing` or with `just` and a value that matches by `R`. The tags depend on
the frontend. -/
inductive IsMaybe (P : Program) (nothing just : Nat) (R : Val → α → Prop) : Val → Option α → Prop
  | none : Forces P v (.con nothing []) → IsMaybe P nothing just R v .none
  | some : Forces P v (.con just [u]) → R u x → IsMaybe P nothing just R v (.some x)

/-- `v` stops with a pair whose parts match by `R` and `S`. The tag depends on the frontend. -/
inductive IsPair (P : Program) (tag : Nat) (R : Val → α → Prop) (S : Val → β → Prop) :
    Val → α × β → Prop
  | mk : Forces P v (.con tag [a, b]) → R a p.1 → S b p.2 → IsPair P tag R S v p

instance : Lazy P (Forces P) := ⟨fun h h' => (h _).2 h'⟩
instance : Lazy P (IsInt P) := ⟨fun h h' => (h _).2 h'⟩
instance : Lazy P (IsExact P) := ⟨fun h h' => (h _).2 h'⟩
instance : Lazy P (IsBool P) := ⟨fun h h' => (h _).2 h'⟩
instance : Lazy P (IsChar P) := ⟨fun h h' => (h _).2 h'⟩
instance {R : Val → α → Prop} : Lazy P (IsList P R) := ⟨fun h h' => by
  cases h' with
  | nil h' => exact .nil ((h _).2 h')
  | cons h' r t => exact .cons ((h _).2 h') r t⟩
instance {R : Val → α → Prop} : Lazy P (IsMaybe P a b R) := ⟨fun h h' => by
  cases h' with
  | none h' => exact .none ((h _).2 h')
  | some h' r => exact .some ((h _).2 h') r⟩
instance {R : Val → α → Prop} {S : Val → β → Prop} : Lazy P (IsPair P a R S) := ⟨fun h h' => by
  cases h' with
  | mk h' r s => exact .mk ((h _).2 h') r s⟩

/-- Nothing is known about the value: it may even not stop. -/
def Anything (_ : Program) (_ : Val) (_ : α) : Prop := True
instance : Lazy P (Anything (α := α) P) := ⟨fun _ _ => trivial⟩

theorem IsInt.raw : IsInt P (.raw n) n := .done rfl
theorem IsExact.exact : IsExact P (.exact n) n := .done rfl
theorem IsBool.bool : IsBool P (.bool b) b := .done rfl
theorem IsInt.of_eq (h : m = n) : IsInt P (.raw m) n := h ▸ .raw
theorem IsExact.of_eq (h : m = n) : IsExact P (.exact m) n := h ▸ .exact
theorem IsBool.of_eq (h : a = b) : IsBool P (.bool a) b := h ▸ .bool
theorem IsList.con_nil {R : Val → α → Prop} : IsList P R (.con 100 []) [] := .nil (.done rfl)
theorem IsList.con_cons {R : Val → α → Prop} (r : R h x) (t : IsList P R t' xs) :
    IsList P R (.con 101 [h, t']) (x :: xs) := .cons (.done rfl) r t
theorem IsMaybe.con_none {R : Val → α → Prop} : IsMaybe P a b R (.con a []) .none := .none (.done rfl)
theorem IsMaybe.con_some {R : Val → α → Prop} (r : R u x) :
    IsMaybe P a b R (.con b [u]) (.some x) := .some (.done rfl) r
theorem IsPair.con {R : Val → α → Prop} {S : Val → β → Prop} (r : R u p.1) (s : S v p.2) :
    IsPair P tag R S (.con tag [u, v]) p := .mk (.done rfl) r s

/-- To need a list gives the same list. -/
theorem IsList.force {R : Val → α → Prop} (h : IsList P R v xs) :
    ForceStops P v (IsList P R · xs) := by
  cases h with
  | nil h => exact .of h (.nil (.done h.not_delayed))
  | cons h r t => exact .of h (.cons (.done h.not_delayed) r t)

/-! ## Operations

The equalities turn the results of `Op.evalPlain` into those of `BitVec`. `mcore` uses them. -/

theorem ofInt_tdiv (a b : BitVec 64) : .ofInt 64 (a.toInt.tdiv b.toInt) = a.sdiv b := by
  apply BitVec.eq_of_toInt_eq; simp [BitVec.toInt_sdiv]
theorem ofInt_tmod (a b : BitVec 64) : .ofInt 64 (a.toInt.tmod b.toInt) = a.srem b := by
  rw [← BitVec.toInt_srem, BitVec.ofInt_toInt]
private theorem ofNat_toNat (a : BitVec 64) : .ofNat 64 a.toNat = a := by
  rw [BitVec.ofNat_toNat, BitVec.setWidth_eq]
theorem ofNat_land (a b : BitVec 64) : .ofNat 64 (Nat.land a.toNat b.toNat) = a &&& b :=
  ofNat_toNat (a &&& b)
theorem ofNat_lor (a b : BitVec 64) : .ofNat 64 (Nat.lor a.toNat b.toNat) = a ||| b :=
  ofNat_toNat (a ||| b)
theorem ofNat_xor (a b : BitVec 64) : .ofNat 64 (Nat.xor a.toNat b.toNat) = a ^^^ b :=
  ofNat_toNat (a ^^^ b)
theorem neg_sub_one (a : BitVec 64) : -a - 1 = ~~~a := by
  rw [BitVec.neg_eq_not_add, show (1 : BitVec 64) = 1#64 from rfl, BitVec.add_sub_cancel]

theorem Op.eval_exactSmallVal (h : fits63 n = true) :
    Op.eval .exactSmallVal .unresolved [.exact n] = some (.raw (.ofInt 64 n)) := by
  simp [Op.eval, Op.evalPlain, exact1, op1, Val.exact?, h]

theorem Op.eval_exactFromSmall {n : BitVec 64} (h : fits63 n.toInt = true) :
    Op.eval .exactFromSmall .unresolved [.raw n] = some (.exact n.toInt) := by
  simp [Op.eval, Op.evalPlain, op1, Val.raw?, h]

/-- The program compares characters by their code points. -/
theorem decide_char_eq (c d : Char) :
    decide (BitVec.ofNat 64 c.toNat = BitVec.ofNat 64 d.toNat) = decide (c = d) := by
  refine decide_eq_decide.2 ⟨fun h => ?_, fun h => h ▸ rfl⟩
  have h := congrArg BitVec.toNat h
  have small (c : Char) : c.toNat < 2 ^ 64 := Nat.lt_trans c.val.toNat_lt (by decide)
  rw [BitVec.toNat_ofNat, BitVec.toNat_ofNat, Nat.mod_eq_of_lt (small c),
    Nat.mod_eq_of_lt (small d)] at h
  exact Char.ext (UInt32.toNat_inj.1 h)

/-! ## Constants -/

/-- `v` stops with what the constant `f` gives. Such a value is a dictionary of a type class, for
example: a proof goes into `f` where the program reads `v`, and does not name the parts of `v`. -/
def IsConst (P : Program) (f : FnName) (v : Val) : Prop :=
  ∀ Q, CallStops P f [] (ForceStops P · Q) → ForceStops P v Q

theorem IsConst.thunk : IsConst P f (.thunk ρ (.force (.app f []))) := fun _ h =>
  .thunk (.force (.app (.nil (h.mono fun _ h => h.again))))

/-! ## Calls in sequence -/

/-- The calls stop, and their results meet `Q`. This is the form of `ComputesSeq`. -/
abbrev SeqStops (P : Program) (calls : List (FnName × List Nat)) (vs : List Val)
    (Q : List Val → Prop) : Prop :=
  ∃ rs, CallsSeq P calls vs rs ∧ Q rs

theorem SeqStops.nil (q : Q []) : SeqStops P [] vs Q := ⟨[], rfl, q⟩
theorem SeqStops.cons (ha : valuesAt vs places = some args)
    (h : CallStops P f args fun r => SeqStops P calls (vs ++ [r]) fun rs => Q (r :: rs)) :
    SeqStops P ((f, places) :: calls) vs Q :=
  let ⟨r, hr, rs, hs, q⟩ := h; ⟨r :: rs, ⟨_, r, rs, ha, hr, hs, rfl⟩, q⟩

/-! ## The functions on lists

A library function of a program is known by what one step of it does, and not by its number or by
the shape of its code. `mcore_call` proves such a step for the code of a program. -/

/-- `m f v` is `map f v`, one element at a time. -/
structure IsMap (P : Program) (m : FnName) : Prop where
  nil : ∀ {β : Type} {S : Val → β → Prop} {f v : Val}, Forces P v (.con Tag.nil []) →
    CallStops P m [f, v] (IsList P S · [])
  cons : ∀ {β : Type} {S : Val → β → Prop} [Lazy P S] {f v h t : Val} {y : β} {ys : List β},
    Forces P v (.con Tag.cons [h, t]) → ApplyStops P f [h] (S · y) →
    CallStops P m [f, t] (IsList P S · ys) → CallStops P m [f, v] (IsList P S · (y :: ys))

/-- `map`, for a function that turns `R` into `S`. -/
theorem IsMap.stops {α β : Type} {xs : List α} {R : Val → α → Prop} {S : Val → β → Prop} [Lazy P S] {g : α → β}
    (hm : IsMap P m) (hf : ∀ h x, R h x → ApplyStops P f [h] (S · (g x)))
    (hx : IsList P R v xs) : CallStops P m [f, v] (IsList P S · (xs.map g)) := by
  induction hx with
  | nil h => exact hm.nil h
  | cons h r _ ih => exact hm.cons h (hf _ _ r) ih

/-- `m f z v` is `foldr f z v`, one element at a time. `f` takes one argument at a time. -/
structure IsFoldr (P : Program) (m : FnName) : Prop where
  nil : ∀ {β : Type} {S : Val → β → Prop} {f z v : Val} {y : β}, Forces P v (.con Tag.nil []) →
    S z y → CallStops P m [f, z, v] (S · y)
  cons : ∀ {β : Type} {S : Val → β → Prop} [Lazy P S] {f z v h t : Val} {y y' : β},
    Forces P v (.con Tag.cons [h, t]) →
    (∀ acc, S acc y → ApplyStops P f [h] fun w => ApplyStops P w [acc] (S · y')) →
    CallStops P m [f, z, t] (S · y) → CallStops P m [f, z, v] (S · y')

/-- `foldr`, for a function that keeps `S`. -/
theorem IsFoldr.stops {α β : Type} {xs : List α} {y : β} {R : Val → α → Prop} {S : Val → β → Prop} [Lazy P S]
    {g : α → β → β} (hm : IsFoldr P m)
    (hf : ∀ h x acc y, R h x → S acc y →
      ApplyStops P f [h] fun w => ApplyStops P w [acc] (S · (g x y)))
    (hz : S z y) (hx : IsList P R v xs) : CallStops P m [f, z, v] (S · (xs.foldr g y)) := by
  induction hx with
  | nil h => exact hm.nil h hz
  | cons h r _ ih => exact hm.cons h (fun _ ha => hf _ _ _ _ r ha) ih

/-- `mapAccumL` of Haskell: goes through the list from the front with a state. -/
def mapAccumL (g : σ → α → σ × β) : σ → List α → σ × List β
  | s, [] => (s, [])
  | s, x :: xs =>
    let r := mapAccumL g (g s x).1 xs
    (r.1, (g s x).2 :: r.2)

/-- `m` is an action on a state, a function from a state to a pair of the next state and a
result, which does what `g` does. -/
def IsAction (P : Program) (tag : Nat) (S : Val → σ → Prop) (R : Val → β → Prop) (m : Val)
    (g : σ → σ × β) : Prop :=
  ∀ v s, S v s → ApplyStops P m [v] (IsPair P tag S R · (g s))

instance {S : Val → σ → Prop} {R : Val → β → Prop} : Lazy P (IsAction P tag S R) :=
  ⟨fun h h' v s hs => let ⟨w, hf, hw⟩ := h' v s hs; ⟨w, (h w).2 hf, hw⟩⟩

/-- Runs an action, whose result may be used part by part. -/
theorem IsAction.run {S : Val → σ → Prop} {R : Val → β → Prop} {g : σ → σ × β}
    (h : IsAction P tag S R m g) (hs : S v s)
    (q : ∀ r a b, Forces P r (.con tag [a, b]) → S a (g s).1 → R b (g s).2 → Q r) :
    ApplyStops P m [v] Q :=
  (h v s hs).mono fun _ hr => by cases hr with | mk hr ha hb => exact q _ _ _ hr ha hb

/-- `m d f v xs` is `mapAccumL f v xs`, where `d` is the constant `dict`. The parts of the pair
may be delayed. -/
def IsMapAccumL (P : Program) (m dict : FnName) (tag : Nat) : Prop :=
  ∀ {σ α β : Type} {S : Val → σ → Prop} {A : Val → α → Prop} {B : Val → β → Prop} [Lazy P S]
    [Lazy P A] [Lazy P B] {d f v u : Val} {g : σ → α → σ × β} {s : σ} {xs : List α},
    IsConst P dict d →
    (∀ v s h x, S v s → A h x →
      ApplyStops P f [v] fun w => ApplyStops P w [h] (IsPair P tag S B · (g s x))) →
    S v s → IsList P A u xs →
    CallStops P m [d, f, v, u] (IsPair P tag S (IsList P B) · (mapAccumL g s xs))

/-! ## The tactics -/

-- A rule for one of these does not look into another one, which makes `mcore` faster.
attribute [irreducible] Stops AllStop ForceStops CloStops JumpStops PrimStops CaseStops IteStops

/-- One step of `mcore`. The form of the goal chooses the rules to try. Where `apply` does, it is
here in place of `refine`, which looks for a coercion each time that a rule does not fit. -/
macro "mcore_step" : tactic => `(tactic| first
  | (guard_target =~ Stops _ _ _ _ _
     first
     | apply Stops.force
     | refine Stops.var rfl ?_
     | apply Stops.app
     | apply Stops.case
     | apply Stops.call
     | apply Stops.con
     | apply Stops.clo
     | apply Stops.thunk
     | apply Stops.prim
     | apply Stops.join
     | refine Stops.jump rfl ?_
     | apply Stops.ite
     | apply Stops.let_
     | apply Stops.letrec
     | apply Stops.int
     | apply Stops.big
     | apply Stops.bool
     | apply Stops.str
     | apply Stops.unit
     | refine Stops.assume (by first | rfl | assumption) ?_)
  | (guard_target =~ ForceStops _ _ _
     first
     | refine ForceStops.of (by assumption) ?_
     | refine ForceStops.done rfl ?_
     | apply ForceStops.again
     | apply ForceStops.thunk
     | apply ForceStops.recs)
  | (guard_target =~ AllStop _ _ _ _
     first
     | apply AllStop.cons
     | apply AllStop.nil)
  | (guard_target =~ CloStops _ _ _ _
     apply CloStops.clo)
  | (guard_target =~ CaseStops _ _ _ _ _ _ _
     refine CaseStops.con rfl ?_)
  | (guard_target =~ IteStops _ _ _ _ _ _ _
     first
     | apply IteStops.true
     | apply IteStops.false
     | refine IteStops.known (by assumption) ?_
     | (refine IteStops.split ?_ ?_ <;> intro _))
  | (guard_target =~ PrimStops _ _ _ _
     refine PrimStops.of rfl ?_)
  | (guard_target =~ JumpStops _ _ _ _ _ _ _
     refine JumpStops.of rfl ?_)
  | apply Lazy.delayForce
  | apply Lazy.delayRecForce
  | apply Lazy.delay
  | apply Lazy.delayRec
  | exact IsList.con_nil
  | refine IsList.con_cons ?_ ?_
  | exact IsInt.raw
  | exact IsExact.exact
  | exact IsBool.bool
  | exact IsInt.of_eq (ofInt_tdiv ..)
  | exact IsInt.of_eq (ofInt_tmod ..)
  | exact IsInt.of_eq (ofNat_land ..)
  | exact IsInt.of_eq (ofNat_lor ..)
  | exact IsInt.of_eq (ofNat_xor ..)
  | exact IsInt.of_eq (neg_sub_one ..)
  | apply IsInt.of_eq
  | apply IsExact.of_eq
  | apply IsBool.of_eq
  | exact IsMaybe.con_none
  | apply IsMaybe.con_some
  | refine IsPair.con ?_ ?_
  | assumption
  | exact True.intro)

/-- Follows the program as far as it decides the next step, from a goal `Stops`, `ForceStops`, or
a relation such as `IsInt` or `IsList` about a delayed or built value. It uses the hypotheses
about values, and it stops at a call of a function, where the goal is `CallStops`, and at a
condition that it does not know, which it splits. -/
macro "mcore" : tactic => `(tactic| repeat' mcore_step)

/-- Goes into the function of a goal `CallStops`, and then does what `mcore` does. The program is
a known one, or a hypothesis `P.Has Q` says that it has the functions of a known one. -/
macro "mcore_call" : tactic => `(tactic| (
  first
  | refine CallStops.enter rfl rfl ?_
  | (apply CallStops.enterOf; assumption; exact rfl; exact rfl)
  mcore))

/-- One step of `mcore_run`. Put the lemmas about the functions that it must not enter before it:
`repeat' first | (my lemma) | mcore_run_step`. -/
macro "mcore_run_step" : tactic => `(tactic| first
  | (guard_target =~ CallStops _ _ _ _
     first
     | refine CallStops.enter rfl rfl ?_
     | (apply CallStops.enterOf; assumption; exact rfl; exact rfl))
  | mcore_step)

/-- Does what `mcore` does, and goes into every function. It does not end for a function that
calls itself on a value that is not known. -/
macro "mcore_run" : tactic => `(tactic| repeat' mcore_run_step)

end Mimoid
