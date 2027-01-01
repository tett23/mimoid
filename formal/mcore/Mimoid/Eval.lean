import Mimoid.Syntax
/-!
# The meaning of mCore (ADR 0471)

`Eval P ρ J e v` says that `e` stops with the value `v`. A computation that does not stop, that
fails, or that uses something without a meaning here has no value.

The meaning of each operation follows the constant folding
(`crates/mimoid-ir/src/mcore/simplify.rs`, `crates/mimoid-ir/src/mssa/cfg.rs`) and the code for
Wasm, aarch64, and x86-64. `docs/lean-dependencies-mcore.md` lists the places.
-/
namespace Mimoid

/-! ## Operations -/

/-! A value is taken apart by one function for each kind, and not by patterns in a list: nested
patterns over `Val` become long terms, which every check of a proof would repeat. -/

def Val.raw? : Val → Option (BitVec 64)
  | .raw n => some n
  | _ => none
def Val.exact? : Val → Option Int
  | .exact n => some n
  | _ => none
def Val.bool? : Val → Option Bool
  | .bool b => some b
  | _ => none
def Val.str? : Val → Option String
  | .str s => some s
  | _ => none

/-- An operation on one value, which `take` reads. -/
def op1 (take : Val → Option α) (f : α → Option Val) : List Val → Option Val
  | [a] => (take a).bind f
  | _ => none

/-- An operation on two values, which `take` and `take'` read. -/
def op2 (take : Val → Option α) (take' : Val → Option β) (f : α → β → Option Val) :
    List Val → Option Val
  | [a, b] => (take a).bind fun a => (take' b).bind (f a)
  | _ => none

def int1 (f : BitVec 64 → Val) : List Val → Option Val := op1 Val.raw? fun a => some (f a)
def int2 (f : BitVec 64 → BitVec 64 → Val) : List Val → Option Val :=
  op2 Val.raw? Val.raw? fun a b => some (f a b)
def exact1 (f : Int → Option Val) : List Val → Option Val := op1 Val.exact? f
def exact2 (f : Int → Int → Val) : List Val → Option Val :=
  op2 Val.exact? Val.exact? fun a b => some (f a b)

/-- Two 64-bit integers, by their unsigned values, or two booleans, which are the integers 0
and 1. -/
def bits2 (f : Nat → Nat → Nat) (g : Bool → Bool → Bool) (vs : List Val) : Option Val :=
  (int2 (fun a b => .raw (.ofNat 64 (f a.toNat b.toNat))) vs).or
    (op2 Val.bool? Val.bool? (fun a b => some (.bool (g a b))) vs)

/-- Whether an exact integer is an immediate, which has 63 bits. -/
def fits63 (n : Int) : Bool := decide (-4611686018427387904 ≤ n) && decide (n < 4611686018427387904)

/-- The operations marked `wrap64`: on two 64-bit integers, modulo `2^64`. -/
def Op.evalWrap : Op → List Val → Option Val
  | .add => int2 fun a b => .raw (a + b)
  | .sub => int2 fun a b => .raw (a - b)
  | .mul => int2 fun a b => .raw (a * b)
  | .neg => int1 fun a => .raw (-a)
  | .eq => int2 fun a b => .bool (decide (a = b))
  | .ne => int2 fun a b => .bool (!decide (a = b))
  | .lt => int2 fun a b => .bool (a.slt b)
  | .le => int2 fun a b => .bool (a.sle b)
  | .gt => int2 fun a b => .bool (b.slt a)
  | .ge => int2 fun a b => .bool (b.sle a)
  | _ => fun _ => none

/-- The operations marked `exact`: on two exact integers, without a limit. -/
def Op.evalExact : Op → List Val → Option Val
  | .add => exact2 fun a b => .exact (a + b)
  | .sub => exact2 fun a b => .exact (a - b)
  | .mul => exact2 fun a b => .exact (a * b)
  | .neg => exact1 fun a => some (.exact (-a))
  | .eq => exact2 fun a b => .bool (decide (a = b))
  | .ne => exact2 fun a b => .bool (!decide (a = b))
  | .lt => exact2 fun a b => .bool (decide (a < b))
  | .le => exact2 fun a b => .bool (decide (a ≤ b))
  | .gt => exact2 fun a b => .bool (decide (b < a))
  | .ge => exact2 fun a b => .bool (decide (b ≤ a))
  | _ => fun _ => none

/-- The byte of a string at a signed index, or -1 outside of the string. -/
def byteAt (s : String) (i : BitVec 64) : BitVec 64 :=
  if i.slt 0 then -1
  else match s.toByteArray.data[i.toNat]? with
    | some b => .ofNat 64 b.toNat
    | none => -1

/-- The operations that carry no mark. The code keeps the length of a string in 32 bits.
Some operations go through `Int` or `Nat`, because the definitions in `BitVec` bring long proofs
with them, which every check of a proof would repeat. `Mimoid.Lib` has the equalities. -/
def Op.evalPlain : Op → List Val → Option Val
  -- A divisor of 0 and `MIN / -1` follow ADR 0170: `a / 0 = 0`, `a % 0 = a`, `MIN / -1 = MIN`.
  | .div => int2 fun a b => .raw (.ofInt 64 (a.toInt.tdiv b.toInt))
  | .mod => int2 fun a b => .raw (.ofInt 64 (a.toInt.tmod b.toInt))
  | .uDiv => int2 fun a b => .raw (a / b)
  -- Unlike `mod`, the remainder by 0 is 0.
  | .uMod => int2 fun a b => .raw (if b = 0 then 0 else a % b)
  | .uLt => int2 fun a b => .bool (a.ult b)
  | .uLe => int2 fun a b => .bool (a.ule b)
  | .uGt => int2 fun a b => .bool (b.ult a)
  | .uGe => int2 fun a b => .bool (b.ule a)
  | .bitAnd => bits2 Nat.land and
  | .bitOr => bits2 Nat.lor or
  | .bitXor => bits2 Nat.xor xor
  | .bitNot => int1 fun a => .raw (-a - 1)
  -- Only the low 6 bits of the amount count.
  | .shl => int2 fun a b => .raw (a <<< (b.toNat % 64))
  | .ashr => int2 fun a b => .raw (a.sshiftRight (b.toNat % 64))
  | .lshr => int2 fun a b => .raw (a >>> (b.toNat % 64))
  | .exactIsSmall => exact1 fun n => some (.bool (fits63 n))
  -- Without 63 bits the code gives a wrong number or reads a pointer: no meaning.
  | .exactSmallVal => exact1 fun n => if fits63 n then some (.raw (.ofInt 64 n)) else none
  | .exactFromSmall => op1 Val.raw? fun a =>
    if fits63 a.toInt then some (.exact a.toInt) else none
  | .strLen => op1 Val.str? fun s =>
    if s.utf8ByteSize < 4294967296 then some (.raw (.ofNat 64 s.utf8ByteSize)) else none
  | .strByteAt => op2 Val.str? Val.raw? fun s i =>
    if s.utf8ByteSize < 4294967296 then some (.raw (byteAt s i)) else none
  | _ => fun _ => none

/-- The value of an operation, or `none` when it has no meaning. An operation whose mark does not
match its operands has none, and neither has an unmarked operation that needs a mark. -/
def Op.eval (op : Op) : IntKind → List Val → Option Val
  | .wrap64 => op.evalWrap
  | .exact => op.evalExact
  | .unresolved => op.evalPlain

/-- The operations that need a mark. -/
def Op.marked : Op → Bool
  | .add | .sub | .mul | .neg | .eq | .ne | .lt | .le | .gt | .ge => true
  | _ => false

/-- Whether an assumption holds: it is about a 64-bit integer, taken as signed. -/
def Pred.holds (ρ : Env) : Pred → Bool
  | .gtZero x => test x fun n => (0#64).slt n
  | .geZero x => test x fun n => (0#64).sle n
  | .neZero x => test x fun n => !decide (n = 0#64)
where
  test (x : Var) (f : BitVec 64 → Bool) : Bool :=
    match ρ.get x with
    | some (.raw n) => f n
    | _ => false

/-! ## Joins and branches -/

/-- The joins in scope, each with the variables and the joins of its own place. -/
inductive Joins where
  | nil
  | cons (j : Label) (ps : List Var) (b : Expr) (ρ : Env) (outer : Joins)

def Joins.find : Joins → Label → Option (List Var × Expr × Env × Joins)
  | .nil, _ => none
  | .cons i ps b ρ outer, j => bif Nat.beq i j then some (ps, b, ρ, outer) else outer.find j

/-- The bindings of a `letrec`, each delayed with all of them, before the variables `ρ`. -/
def recEnv (ρ : Env) (bs : List (Var × Expr)) : Env :=
  go bs
where
  go : List (Var × Expr) → Env
    | [] => ρ
    | (x, e) :: rest => (x, .recs ρ bs e) :: go rest

/-- Binds parameters to as many values. -/
def bindAll : List Var → List Val → Env → Option Env
  | [], [], ρ => some ρ
  | x :: xs, v :: vs, ρ => match bindAll xs vs ρ with
    | some ρ' => some ((x, v) :: ρ')
    | none => none
  | _, _, _ => none

/-- The branch for a constructor, with its variables. -/
def pick (ρ : Env) (t : Nat) (fs : List Val) (d : Option Expr) :
    List (Nat × List Var × Expr) → Option (Env × Expr)
  | [] => match d with
    | some b => some (ρ, b)
    | none => none
  | (u, xs, b) :: alts => bif Nat.beq u t then
      match bindAll xs fs ρ with
      | some ρ' => some (ρ', b)
      | none => none
    else pick ρ t fs d alts

/-- Whether a value is delayed. -/
def Val.delayed : Val → Bool
  | .thunk .. | .recs .. => true
  | _ => false

/-! ## The relation -/

variable (P : Program)
mutual
/-- `e` stops with the value `v`. Without a derivation it does not stop, fails, or has no
meaning. -/
inductive Eval : Env → Joins → Expr → Val → Prop
  | var : ρ.get x = some v → Eval ρ J (.var x) v
  | int : Eval ρ J (.int n) (.raw (.ofInt 64 n))
  | big : Eval ρ J (.big n) (.exact n)
  | bool : Eval ρ J (.bool b) (.bool b)
  | str : Eval ρ J (.str s) (.str s)
  | unit : Eval ρ J .unit .unit
  | let_ : Eval ρ .nil e v → Eval ((x, v) :: ρ) J b w → Eval ρ J (.let_ x e b) w
  | thunk : Eval ((x, .thunk ρ e) :: ρ) J b w → Eval ρ J (.thunk x e b) w
  | letrec : Eval (recEnv ρ bs) J b w → Eval ρ J (.letrec bs b) w
  | force : Eval ρ .nil e v → Forces v w → Eval ρ J (.force e) w
  | join : Eval ρ (.cons j ps b ρ J) k w → Eval ρ J (.join j ps b k) w
  | jump : J.find j = some (ps, b, ρ', J') → Evals ρ as vs → bindAll ps vs ρ' = some ρ'' →
      Eval ρ'' J' b w → Eval ρ J (.jump j as) w
  | prim : Evals ρ as vs → op.eval kind vs = some w → Eval ρ J (.prim op kind as) w
  | con : Evals ρ as vs → Eval ρ J (.con t as) (.con t vs)
  | case : Eval ρ .nil s (.con t fs) → pick ρ t fs d alts = some (ρ', b) → Eval ρ' J b w →
      Eval ρ J (.case s alts d) w
  | ite : Eval ρ .nil c (.bool b) → Eval ρ J (cond b t e) w → Eval ρ J (.ite c t e) w
  | app : Evals ρ as vs → Calls f vs w → Eval ρ J (.app f as) w
  | clo : Evals ρ as vs → Eval ρ J (.clo f as) (.clo f vs)
  /-- All the arguments are there. A call without arguments has no meaning: the code gives the
  closure back. Neither has a call with too many. -/
  | call : Eval ρ .nil f (.clo g cs) → Evals ρ (a :: as) vs → Calls g (cs ++ vs) w →
      Eval ρ J (.call f (a :: as)) w
  /-- Some arguments are still missing. -/
  | callPartial : Eval ρ .nil f (.clo g cs) → Evals ρ (a :: as) vs → P.find g = some fn →
      (cs ++ vs).length < fn.params.length → Eval ρ J (.call f (a :: as)) (.clo g (cs ++ vs))
  | assume : p.holds ρ = true → Eval ρ J b w → Eval ρ J (.assume p b) w
/-- The expressions stop with the values, from left to right. -/
inductive Evals : Env → List Expr → List Val → Prop
  | nil : Evals ρ [] []
  | cons : Eval ρ .nil e v → Evals ρ es vs → Evals ρ (e :: es) (v :: vs)
/-- The function, called with the values, stops with `w`. -/
inductive Calls : FnName → List Val → Val → Prop
  | mk : P.find f = some fn → bindAll fn.params vs [] = some ρ → Eval ρ .nil fn.body w →
      Calls f vs w
/-- `v`, when it is needed, stops with `w`, which is not delayed. -/
inductive Forces : Val → Val → Prop
  | done : v.delayed = false → Forces v v
  | thunk : Eval ρ .nil e v → Forces v w → Forces (.thunk ρ e) w
  | recs : Eval (recEnv ρ bs) .nil e v → Forces v w → Forces (.recs ρ bs e) w
end

/-! ## A computation has one value (I13) -/

variable {P}

theorem bindAll_length : ∀ {ps : List Var} {vs : List Val} {ρ ρ' : Env},
    bindAll ps vs ρ = some ρ' → ps.length = vs.length
  | [], [], _, _, _ => rfl
  | _ :: ps, _ :: vs, ρ, ρ', h => by
    simp only [bindAll] at h
    split at h
    · simp [bindAll_length ‹_›]
    · cases h
  | [], _ :: _, _, _, h => by simp [bindAll] at h
  | _ :: _, [], _, _, h => by simp [bindAll] at h

/-- `Calls` needs exactly the parameters of the function. -/
theorem Calls.length (h : Calls P f vs w) (hf : P.find f = some fn) :
    fn.params.length = vs.length := by
  let .mk h hb _ := h; cases hf.symm.trans h; exact bindAll_length hb

/-- What a value of an expression comes from: the premises of its rule. A proof about `Eval` reads
them from here, because a case analysis of `Eval` itself makes terms that take long to check. -/
def Eval.Inv (P : Program) (ρ : Env) (J : Joins) (w : Val) : Expr → Prop
  | .var x => ρ.get x = some w
  | .int n => w = .raw (.ofInt 64 n)
  | .big n => w = .exact n
  | .bool b => w = .bool b
  | .str s => w = .str s
  | .unit => w = .unit
  | .let_ x e b => ∃ v, Eval P ρ .nil e v ∧ Eval P ((x, v) :: ρ) J b w
  | .thunk x e b => Eval P ((x, .thunk ρ e) :: ρ) J b w
  | .letrec bs b => Eval P (recEnv ρ bs) J b w
  | .force e => ∃ v, Eval P ρ .nil e v ∧ Forces P v w
  | .join j ps b k => Eval P ρ (.cons j ps b ρ J) k w
  | .jump j as => ∃ ps b ρ' J' vs ρ'', J.find j = some (ps, b, ρ', J') ∧ Evals P ρ as vs ∧
      bindAll ps vs ρ' = some ρ'' ∧ Eval P ρ'' J' b w
  | .prim op kind as => ∃ vs, Evals P ρ as vs ∧ op.eval kind vs = some w
  | .con t as => ∃ vs, Evals P ρ as vs ∧ w = .con t vs
  | .case s alts d => ∃ t fs ρ' b, Eval P ρ .nil s (.con t fs) ∧
      pick ρ t fs d alts = some (ρ', b) ∧ Eval P ρ' J b w
  | .ite c t e => ∃ b, Eval P ρ .nil c (.bool b) ∧ Eval P ρ J (cond b t e) w
  | .app f as => ∃ vs, Evals P ρ as vs ∧ Calls P f vs w
  | .clo f as => ∃ vs, Evals P ρ as vs ∧ w = .clo f vs
  | .call _ [] => False
  | .call f (a :: as) => ∃ g cs vs, Eval P ρ .nil f (.clo g cs) ∧ Evals P ρ (a :: as) vs ∧
      (Calls P g (cs ++ vs) w ∨ ∃ fn, P.find g = some fn ∧
        (cs ++ vs).length < fn.params.length ∧ w = .clo g (cs ++ vs))
  | .assume p b => p.holds ρ = true ∧ Eval P ρ J b w
  | .unsupported _ => False

theorem Eval.inv (h : Eval P ρ J e w) : Eval.Inv P ρ J w e := by
  cases h with
  | var h => exact h
  | int | big | bool | str | unit => rfl
  | let_ he hb => exact ⟨_, he, hb⟩
  | thunk h | letrec h | join h => exact h
  | force he hf => exact ⟨_, he, hf⟩
  | jump hj hs hp hb => exact ⟨_, _, _, _, _, _, hj, hs, hp, hb⟩
  | prim hs ho => exact ⟨_, hs, ho⟩
  | con hs | clo hs => exact ⟨_, hs, rfl⟩
  | case hs hp hb => exact ⟨_, _, _, _, hs, hp, hb⟩
  | ite hc hb => exact ⟨_, hc, hb⟩
  | app hs hc => exact ⟨_, hs, hc⟩
  | call hf hs hc => exact ⟨_, _, _, hf, hs, .inl hc⟩
  | callPartial hf hs hg hl => exact ⟨_, _, _, hf, hs, .inr ⟨_, hg, hl, rfl⟩⟩
  | assume hp hb => exact ⟨hp, hb⟩

/-- The same for the values of expressions. -/
theorem Evals.inv (h : Evals P ρ es ws) :
    match es with
    | [] => ws = []
    | e :: es => ∃ v vs, Eval P ρ .nil e v ∧ Evals P ρ es vs ∧ ws = v :: vs := by
  cases h with
  | nil => rfl
  | cons he hs => exact ⟨_, _, he, hs, rfl⟩

/-- The same for a call. -/
theorem Calls.inv (h : Calls P f vs w) :
    ∃ fn ρ, P.find f = some fn ∧ bindAll fn.params vs [] = some ρ ∧ Eval P ρ .nil fn.body w :=
  let .mk hf hp hb := h; ⟨_, _, hf, hp, hb⟩

/-- The same for a value that is needed. -/
theorem Forces.inv (h : Forces P u w) :
    match u with
    | .thunk ρ e => ∃ v, Eval P ρ .nil e v ∧ Forces P v w
    | .recs ρ bs e => ∃ v, Eval P (recEnv ρ bs) .nil e v ∧ Forces P v w
    | u => w = u := by
  cases h with
  | done h => cases u with
    | thunk | recs => cases h
    | _ => rfl
  | thunk he hf => exact ⟨_, he, hf⟩
  | recs he hf => exact ⟨_, he, hf⟩

/-- I13: an expression has at most one value. -/
theorem Eval.det (h : Eval P ρ J e v) (h' : Eval P ρ J e w) : v = w := by
  revert w
  induction h using Eval.rec
    (motive_2 := fun ρ es vs _ => ∀ {ws}, Evals P ρ es ws → vs = ws)
    (motive_3 := fun f vs v _ => ∀ {w}, Calls P f vs w → v = w)
    (motive_4 := fun u v _ => ∀ {w}, Forces P u w → v = w) with
  | var h => intro _ h'; exact Option.some.inj (h.symm.trans h'.inv)
  | int | big | bool | str | unit => intro _ h'; exact h'.inv.symm
  | let_ _ _ ihe ihb => intro _ h'; obtain ⟨_, he, hb⟩ := h'.inv; cases ihe he; exact ihb hb
  | thunk _ ih | letrec _ ih | join _ ih => intro _ h'; exact ih h'.inv
  | force _ _ ihe ihf => intro _ h'; obtain ⟨_, he, hf⟩ := h'.inv; cases ihe he; exact ihf hf
  | jump hj _ hp _ ihs ihb =>
    intro _ h'
    obtain ⟨_, _, _, _, _, _, hj', hs, hp', hb⟩ := h'.inv
    cases hj.symm.trans hj'; cases ihs hs; cases hp.symm.trans hp'; exact ihb hb
  | prim _ ho ihs =>
    intro _ h'; obtain ⟨_, hs, ho'⟩ := h'.inv; cases ihs hs; exact Option.some.inj (ho.symm.trans ho')
  | con _ ihs | clo _ ihs => intro _ h'; obtain ⟨_, hs, rfl⟩ := h'.inv; rw [ihs hs]
  | case _ hp _ ihs ihb =>
    intro _ h'
    obtain ⟨_, _, _, _, hs, hp', hb⟩ := h'.inv
    cases ihs hs; cases hp.symm.trans hp'; exact ihb hb
  | ite _ _ ihc ihb => intro _ h'; obtain ⟨_, hc, hb⟩ := h'.inv; cases ihc hc; exact ihb hb
  | app _ _ ihs ihc => intro _ h'; obtain ⟨_, hs, hc⟩ := h'.inv; cases ihs hs; exact ihc hc
  | call _ _ hc ihf ihs ihc =>
    intro _ h'
    obtain ⟨_, _, _, hf, hs, h'⟩ := h'.inv
    cases ihf hf; cases ihs hs
    cases h' with
    | inl hc' => exact ihc hc'
    | inr h' => obtain ⟨_, hg, hl, _⟩ := h'; exact absurd (hc.length hg) (Nat.ne_of_gt hl)
  | callPartial _ _ hg hl ihf ihs =>
    intro _ h'
    obtain ⟨_, _, _, hf, hs, h'⟩ := h'.inv
    cases ihf hf; cases ihs hs
    cases h' with
    | inl hc' => exact absurd (hc'.length hg) (Nat.ne_of_gt hl)
    | inr h' => obtain ⟨_, _, _, h'⟩ := h'; exact h'.symm
  | assume _ _ ih => intro _ h'; exact ih h'.inv.2
  | nil => rename_i h'; exact h'.inv.symm
  | cons _ _ ihe ihs => rename_i h'; obtain ⟨_, _, he, hs, rfl⟩ := h'.inv; rw [ihe he, ihs hs]
  | mk hf hp _ ih =>
    rename_i h'
    obtain ⟨_, _, hf', hp', hb⟩ := h'.inv
    cases hf.symm.trans hf'; cases hp.symm.trans hp'; exact ih hb
  | done hd =>
    rename_i v w h'
    cases v with
    | thunk | recs => cases hd
    | _ => exact h'.inv.symm
  | recs _ _ ihe ihf => rename_i h'; obtain ⟨_, he, hf⟩ := h'.inv; cases ihe he; exact ihf hf
  -- `Forces.thunk`: `Eval` has a rule with this name too.
  | _ =>
    rename_i ihe ihf; intro _ h'; obtain ⟨_, he, hf⟩ := h'.inv; cases ihe he; exact ihf hf

theorem Evals.det (h : Evals P ρ es vs) (h' : Evals P ρ es ws) : vs = ws := by
  have := Eval.det (J := .nil) (.con (t := 0) h) (.con h')
  exact (Val.con.inj this).2

theorem Calls.det (h : Calls P f vs v) (h' : Calls P f vs w) : v = w := by
  obtain ⟨_, _, hf, hp, hb⟩ := h.inv
  obtain ⟨_, _, hf', hp', hb'⟩ := h'.inv
  cases hf.symm.trans hf'; cases hp.symm.trans hp'; exact hb.det hb'

theorem Forces.det (h : Forces P u v) (h' : Forces P u w) : v = w :=
  Eval.det (ρ := [(0, u)]) (J := .nil) (.force (.var (x := 0) rfl) h) (.force (.var rfl) h')

/-! ## What has no meaning has no value (I6) -/

/-- An expression outside the meaning has no value. -/
theorem Eval.not_unsupported : ¬ Eval P ρ J (.unsupported what) v :=
  fun h => h.inv

theorem Op.eval_unresolved {op : Op} (h : op.marked = true) (vs : List Val) :
    op.eval .unresolved vs = none := by
  cases op <;> first | rfl | exact nomatch h

/-- An operation that needs a mark and has none has no value. -/
theorem Eval.not_unresolved {op : Op} (h : op.marked = true) : ¬ Eval P ρ J (.prim op .unresolved as) v := by
  intro h'; obtain ⟨_, _, ho⟩ := h'.inv; rw [Op.eval_unresolved h] at ho; cases ho

/-- The operations without a meaning under any mark. -/
def Op.meaningless (op : Op) : Bool :=
  match op with
  | .append | .strEq
  | .fAdd | .fSub | .fMul | .fDiv | .fNeg | .fSqrt | .fAbs | .fEq | .fNe | .fLt | .fLe | .fGt | .fGe
  | .intToFloat | .floatToInt | .fRound32 | .floatToBits | .bitsToFloat
  | .charToStr | .intToStr | .strSlice
  | .refNew | .refGet | .refSet
  | .arrayNew | .arrayLen | .arrayGet | .arraySet | .arrayUnshare
  | .bytesNew | .bytesLen | .bytesGet | .bytesSet | .bytesCopy | .bytesGetU32 | .bytesSetU32
  | .bytesFill
  | .uMulHi | .exactLen | .exactNeg | .exactWord | .exactNew | .exactSetWord | .exactFinish
  | .exactToStr | .exactIsNull | .exactFailed
  | .closureArity => true
  | _ => false

theorem Op.eval_meaningless {op : Op} (h : op.meaningless = true) (kind : IntKind) (vs : List Val) :
    op.eval kind vs = none := by
  cases op <;> first | (cases kind <;> rfl) | exact nomatch h

/-- An operation without a meaning has no value. -/
theorem Eval.not_meaningless {op : Op} (h : op.meaningless = true) :
    ¬ Eval P ρ J (.prim op kind as) v := by
  intro h'; obtain ⟨_, _, ho⟩ := h'.inv; rw [Op.eval_meaningless h] at ho; cases ho

/-- A part without a value leaves the whole without one: here for the evaluated part of each
expression that goes on with another one. -/
theorem Eval.stuck_let (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Eval P ρ J (.let_ x e b) w := by
  intro h'; obtain ⟨_, he, _⟩ := h'.inv; exact h _ he

theorem Eval.stuck_force (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Eval P ρ J (.force e) w := by
  intro h'; obtain ⟨_, he, _⟩ := h'.inv; exact h _ he

theorem Eval.stuck_case (h : ∀ v, ¬ Eval P ρ .nil s v) : ¬ Eval P ρ J (.case s alts d) w := by
  intro h'; obtain ⟨_, _, _, _, he, _⟩ := h'.inv; exact h _ he

theorem Eval.stuck_ite (h : ∀ v, ¬ Eval P ρ .nil c v) : ¬ Eval P ρ J (.ite c t e) w := by
  intro h'; obtain ⟨_, he, _⟩ := h'.inv; exact h _ he

theorem Evals.stuck (hm : e ∈ es) (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Evals P ρ es vs := by
  intro h'
  induction es generalizing vs with
  | nil => cases hm
  | cons e' es ih =>
    obtain ⟨_, _, he, hs, _⟩ := h'.inv
    cases hm with
    | head => exact h _ he
    | tail _ hm => exact ih hm hs

end Mimoid
