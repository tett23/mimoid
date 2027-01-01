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

def int1 (f : BitVec 64 → Val) : List Val → Option Val
  | [.raw a] => some (f a)
  | _ => none

def int2 (f : BitVec 64 → BitVec 64 → Val) : List Val → Option Val
  | [.raw a, .raw b] => some (f a b)
  | _ => none

def exact1 (f : Int → Option Val) : List Val → Option Val
  | [.exact a] => f a
  | _ => none

def exact2 (f : Int → Int → Val) : List Val → Option Val
  | [.exact a, .exact b] => some (f a b)
  | _ => none

/-- Two 64-bit integers, or two booleans, which are the integers 0 and 1. -/
def bits2 (f : BitVec 64 → BitVec 64 → BitVec 64) (g : Bool → Bool → Bool) :
    List Val → Option Val
  | [.raw a, .raw b] => some (.raw (f a b))
  | [.bool a, .bool b] => some (.bool (g a b))
  | _ => none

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

/-- The operations that carry no mark. The code keeps the length of a string in 32 bits. -/
def Op.evalPlain : Op → List Val → Option Val
  -- A divisor of 0 and `MIN / -1` follow ADR 0170: `a / 0 = 0`, `a % 0 = a`, `MIN / -1 = MIN`.
  | .div => int2 fun a b => .raw (a.sdiv b)
  | .mod => int2 fun a b => .raw (a.srem b)
  | .uDiv => int2 fun a b => .raw (a / b)
  -- Unlike `mod`, the remainder by 0 is 0.
  | .uMod => int2 fun a b => .raw (if b = 0 then 0 else a % b)
  | .uLt => int2 fun a b => .bool (a.ult b)
  | .uLe => int2 fun a b => .bool (a.ule b)
  | .uGt => int2 fun a b => .bool (b.ult a)
  | .uGe => int2 fun a b => .bool (b.ule a)
  | .bitAnd => bits2 (· &&& ·) and
  | .bitOr => bits2 (· ||| ·) or
  | .bitXor => bits2 (· ^^^ ·) xor
  | .bitNot => int1 fun a => .raw (~~~a)
  -- Only the low 6 bits of the amount count.
  | .shl => int2 fun a b => .raw (a <<< (b.toNat % 64))
  | .ashr => int2 fun a b => .raw (a.sshiftRight (b.toNat % 64))
  | .lshr => int2 fun a b => .raw (a >>> (b.toNat % 64))
  | .exactIsSmall => exact1 fun n => some (.bool (fits63 n))
  -- Without 63 bits the code gives a wrong number or reads a pointer: no meaning.
  | .exactSmallVal => exact1 fun n => if fits63 n then some (.raw (.ofInt 64 n)) else none
  | .exactFromSmall => fun
    | [.raw a] => if fits63 a.toInt then some (.exact a.toInt) else none
    | _ => none
  | .strLen => fun
    | [.str s] => if s.utf8ByteSize < 2 ^ 32 then some (.raw (.ofNat 64 s.utf8ByteSize)) else none
    | _ => none
  | .strByteAt => fun
    | [.str s, .raw i] => if s.utf8ByteSize < 2 ^ 32 then some (.raw (byteAt s i)) else none
    | _ => none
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
  | x :: xs, v :: vs, ρ => (bindAll xs vs ρ).map ((x, v) :: ·)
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
    simp only [bindAll, Option.map_eq_some_iff] at h
    obtain ⟨_, h, _⟩ := h
    simp [bindAll_length h]
  | [], _ :: _, _, _, h => by simp [bindAll] at h
  | _ :: _, [], _, _, h => by simp [bindAll] at h

/-- `Calls` needs exactly the parameters of the function. -/
theorem Calls.length (h : Calls P f vs w) (hf : P.find f = some fn) :
    fn.params.length = vs.length := by
  cases h with
  | mk h hb _ => rw [hf] at h; cases h; exact bindAll_length hb

mutual
/-- I13: an expression has at most one value. -/
theorem Eval.det (h : Eval P ρ J e v) (h' : Eval P ρ J e w) : v = w := by
  match h with
  | .var h => cases h' with | var h' => exact Option.some.inj (h.symm.trans h')
  | .int => cases h'; rfl
  | .big => cases h'; rfl
  | .bool => cases h'; rfl
  | .str => cases h'; rfl
  | .unit => cases h'; rfl
  | .let_ he hb => cases h' with | let_ he' hb' => cases he.det he'; exact hb.det hb'
  | .thunk hb => cases h' with | thunk hb' => exact hb.det hb'
  | .letrec hb => cases h' with | letrec hb' => exact hb.det hb'
  | .force he hf => cases h' with | force he' hf' => cases he.det he'; exact hf.det hf'
  | .join hk => cases h' with | join hk' => exact hk.det hk'
  | .jump hj hs hp hb => cases h' with
    | jump hj' hs' hp' hb' =>
      cases hj.symm.trans hj'; cases hs.det hs'; cases hp.symm.trans hp'; exact hb.det hb'
  | .prim hs ho => cases h' with
    | prim hs' ho' => cases hs.det hs'; exact Option.some.inj (ho.symm.trans ho')
  | .con hs => cases h' with | con hs' => cases hs.det hs'; rfl
  | .case hs hp hb => cases h' with
    | case hs' hp' hb' => cases hs.det hs'; cases hp.symm.trans hp'; exact hb.det hb'
  | .ite hc hb => cases h' with | ite hc' hb' => cases hc.det hc'; exact hb.det hb'
  | .app hs hc => cases h' with | app hs' hc' => cases hs.det hs'; exact hc.det hc'
  | .clo hs => cases h' with | clo hs' => cases hs.det hs'; rfl
  | .call hf hs hc => cases h' with
    | call hf' hs' hc' => cases hf.det hf'; cases hs.det hs'; exact hc.det hc'
    | callPartial hf' hs' hg hl =>
      cases hf.det hf'; cases hs.det hs'
      exact absurd (hc.length hg) (Nat.ne_of_gt hl)
  | .callPartial hf hs hg hl => cases h' with
    | call hf' hs' hc' =>
      cases hf.det hf'; cases hs.det hs'
      exact absurd (hc'.length hg) (Nat.ne_of_gt hl)
    | callPartial hf' hs' _ _ => cases hf.det hf'; cases hs.det hs'; rfl
  | .assume _ hb => cases h' with | assume _ hb' => exact hb.det hb'
termination_by structural h
theorem Evals.det (h : Evals P ρ es vs) (h' : Evals P ρ es ws) : vs = ws := by
  match h with
  | .nil => cases h'; rfl
  | .cons he hs => cases h' with | cons he' hs' => cases he.det he'; cases hs.det hs'; rfl
termination_by structural h
theorem Calls.det (h : Calls P f vs v) (h' : Calls P f vs w) : v = w := by
  match h with
  | .mk hf hp hb => cases h' with
    | mk hf' hp' hb' => cases hf.symm.trans hf'; cases hp.symm.trans hp'; exact hb.det hb'
termination_by structural h
theorem Forces.det (h : Forces P u v) (h' : Forces P u w) : v = w := by
  match h with
  | .done hd => cases h' with
    | done => rfl
    | thunk => cases hd
    | recs => cases hd
  | .thunk he hf => cases h' with
    | done hd => cases hd
    | thunk he' hf' => cases he.det he'; exact hf.det hf'
  | .recs he hf => cases h' with
    | done hd => cases hd
    | recs he' hf' => cases he.det he'; exact hf.det hf'
termination_by structural h
end

/-! ## What has no meaning has no value (I6) -/

/-- An expression outside the meaning has no value. -/
theorem Eval.not_unsupported : ¬ Eval P ρ J (.unsupported what) v := nofun

theorem Op.eval_unresolved {op : Op} (h : op.marked = true) (vs : List Val) :
    op.eval .unresolved vs = none := by
  cases op <;> first | rfl | exact nomatch h

/-- An operation that needs a mark and has none has no value. -/
theorem Eval.not_unresolved {op : Op} (h : op.marked = true) : ¬ Eval P ρ J (.prim op .unresolved as) v := by
  intro h'
  cases h' with
  | prim _ ho => rw [Op.eval_unresolved h] at ho; cases ho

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
  intro h'
  cases h' with
  | prim _ ho => rw [Op.eval_meaningless h] at ho; cases ho

/-- A part without a value leaves the whole without one: here for the evaluated part of each
expression that goes on with another one. -/
theorem Eval.stuck_let (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Eval P ρ J (.let_ x e b) w := by
  intro h'; cases h' with | let_ he _ => exact h _ he

theorem Eval.stuck_force (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Eval P ρ J (.force e) w := by
  intro h'; cases h' with | force he _ => exact h _ he

theorem Eval.stuck_case (h : ∀ v, ¬ Eval P ρ .nil s v) : ¬ Eval P ρ J (.case s alts d) w := by
  intro h'; cases h' with | case he _ _ => exact h _ he

theorem Eval.stuck_ite (h : ∀ v, ¬ Eval P ρ .nil c v) : ¬ Eval P ρ J (.ite c t e) w := by
  intro h'; cases h' with | ite he _ => exact h _ he

theorem Evals.stuck (hm : e ∈ es) (h : ∀ v, ¬ Eval P ρ .nil e v) : ¬ Evals P ρ es vs := by
  intro h'
  induction es generalizing vs with
  | nil => cases hm
  | cons e' es ih => cases h' with
    | cons he hs => cases hm with
      | head => exact h _ he
      | tail _ hm => exact ih hm hs

end Mimoid
