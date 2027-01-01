import Mimoid.Eval
/-!
# An interpreter for mCore (ADR 0471)

`evalN n` takes at most `n` nested steps. When it gives a value, `Eval` gives the same one, so
that a run is a proof, and tests can compare runs with compiled programs.
-/
namespace Mimoid

/-- How a run ends: with a value, without a rule for the next step, or out of steps. -/
inductive Out where
  | ok (v : Val)
  | stuck (why : String)
  | more

def Out.bind : Out → (Val → Out) → Out
  | .ok v, k => k v
  | .stuck why, _ => .stuck why
  | .more, _ => .more

/-- What a run computes. -/
inductive Task where
  | eval (ρ : Env) (J : Joins) (e : Expr)
  | call (f : FnName) (vs : List Val)
  | force (v : Val)

/-- Runs the expressions from left to right, and then goes on with their values. -/
def runArgs (go : Task → Out) (ρ : Env) : List Expr → (List Val → Out) → Out
  | [], k => k []
  | e :: es, k => (go (.eval ρ .nil e)).bind fun v => runArgs go ρ es fun vs => k (v :: vs)

/-- One step, with `go` for the parts. -/
def step (P : Program) (go : Task → Out) : Task → Out
  | .eval ρ J e => match e with
    | .var x => match ρ.get x with
      | some v => .ok v
      | none => .stuck "variable"
    | .int n => .ok (.raw (.ofInt 64 n))
    | .big n => .ok (.exact n)
    | .bool b => .ok (.bool b)
    | .str s => .ok (.str s)
    | .unit => .ok .unit
    | .let_ x e b => (go (.eval ρ .nil e)).bind fun v => go (.eval ((x, v) :: ρ) J b)
    | .thunk x e b => go (.eval ((x, .thunk ρ e) :: ρ) J b)
    | .letrec bs b => go (.eval (recEnv ρ bs) J b)
    | .force e => (go (.eval ρ .nil e)).bind fun v => go (.force v)
    | .join j ps b k => go (.eval ρ (.cons j ps b ρ J) k)
    | .jump j as => match J.find j with
      | none => .stuck "join"
      | some (ps, b, ρ', J') => runArgs go ρ as fun vs => match bindAll ps vs ρ' with
        | some ρ'' => go (.eval ρ'' J' b)
        | none => .stuck "arguments of a jump"
    | .prim op kind as => runArgs go ρ as fun vs => match op.eval kind vs with
      | some v => .ok v
      | none => .stuck (toString (repr op) ++ " " ++ toString (repr kind))
    | .con t as => runArgs go ρ as fun vs => .ok (.con t vs)
    | .case s alts d => (go (.eval ρ .nil s)).bind fun
      | .con t fs => match pick ρ t fs d alts with
        | some (ρ', b) => go (.eval ρ' J b)
        | none => .stuck "branch"
      | _ => .stuck "case of something else than a constructor"
    | .ite c t e => (go (.eval ρ .nil c)).bind fun
      | .bool b => go (.eval ρ J (cond b t e))
      | _ => .stuck "condition"
    | .app f as => runArgs go ρ as fun vs => go (.call f vs)
    | .clo f as => runArgs go ρ as fun vs => .ok (.clo f vs)
    | .call _ [] => .stuck "call without arguments"
    | .call f (a :: as) => (go (.eval ρ .nil f)).bind fun
      | .clo g cs => runArgs go ρ (a :: as) fun vs => match P.find g with
        | none => .stuck "function"
        | some fn =>
          if (cs ++ vs).length < fn.params.length then .ok (.clo g (cs ++ vs))
          else go (.call g (cs ++ vs))
      | _ => .stuck "call of something else than a closure"
    | .assume p b => bif p.holds ρ then go (.eval ρ J b) else .stuck "assumption"
    | .unsupported what => .stuck what
  | .call f vs => match P.find f with
    | none => .stuck "function"
    | some fn => match bindAll fn.params vs [] with
      | some ρ => go (.eval ρ .nil fn.body)
      | none => .stuck "arguments of a function"
  | .force v => match v with
    | .thunk ρ e => (go (.eval ρ .nil e)).bind fun v => go (.force v)
    | .recs ρ bs e => (go (.eval (recEnv ρ bs) .nil e)).bind fun v => go (.force v)
    | v => .ok v

def run (P : Program) : Nat → Task → Out
  | 0, _ => .more
  | n + 1, t => step P (run P n) t

/-- Evaluates an expression with at most `n` nested steps. -/
def evalN (P : Program) (n : Nat) (ρ : Env) (J : Joins) (e : Expr) : Out := run P n (.eval ρ J e)
/-- Calls a function with at most `n` nested steps. -/
def callN (P : Program) (n : Nat) (f : FnName) (vs : List Val) : Out := run P n (.call f vs)
/-- Evaluates a delayed value with at most `n` nested steps. -/
def forceN (P : Program) (n : Nat) (v : Val) : Out := run P n (.force v)

/-! ## The interpreter is right (I7) -/

/-- What a value of a task means. -/
def Task.Gives (P : Program) : Task → Val → Prop
  | .eval ρ J e => Eval P ρ J e
  | .call f vs => Calls P f vs
  | .force v => Forces P v

theorem Out.bind_ok {o : Out} (h : o.bind k = .ok w) : ∃ v, o = .ok v ∧ k v = .ok w := by
  cases o with
  | ok v => exact ⟨v, rfl, h⟩
  | stuck => cases h
  | more => cases h

theorem runArgs_ok {go : Task → Out} (hg : ∀ t v, go t = .ok v → t.Gives P v) :
    ∀ {es : List Expr} {k : List Val → Out}, runArgs go ρ es k = .ok w →
      ∃ vs, Evals P ρ es vs ∧ k vs = .ok w
  | [], _, h => ⟨[], .nil, h⟩
  | _ :: _, _, h => by
    obtain ⟨v, hv, h⟩ := Out.bind_ok h
    obtain ⟨vs, hs, h⟩ := runArgs_ok hg h
    exact ⟨v :: vs, .cons (hg _ _ hv) hs, h⟩

theorem step_sound {go : Task → Out} (hg : ∀ t v, go t = .ok v → t.Gives P v) :
    ∀ t v, step P go t = .ok v → t.Gives P v := by
  intro t w h
  cases t with
  | eval ρ J e =>
    cases e with
    | var x =>
      simp only [step] at h
      split at h
      · cases h; exact .var ‹_›
      · cases h
    | int => cases h; exact .int
    | big => cases h; exact .big
    | bool => cases h; exact .bool
    | str => cases h; exact .str
    | unit => cases h; exact .unit
    | let_ => obtain ⟨_, he, h⟩ := Out.bind_ok h; exact .let_ (hg _ _ he) (hg _ _ h)
    | thunk => exact .thunk (hg _ _ h)
    | letrec => exact .letrec (hg _ _ h)
    | force => obtain ⟨_, he, h⟩ := Out.bind_ok h; exact .force (hg _ _ he) (hg _ _ h)
    | join => exact .join (hg _ _ h)
    | jump =>
      simp only [step] at h
      split at h
      · cases h
      · obtain ⟨_, hs, h⟩ := runArgs_ok hg h
        split at h
        · exact .jump ‹_› hs ‹_› (hg _ _ h)
        · cases h
    | prim =>
      obtain ⟨_, hs, h⟩ := runArgs_ok hg h
      split at h
      · cases h; exact .prim hs ‹_›
      · cases h
    | con => obtain ⟨_, hs, h⟩ := runArgs_ok hg h; cases h; exact .con hs
    | case =>
      obtain ⟨_, he, h⟩ := Out.bind_ok h
      split at h
      · split at h
        · exact .case (hg _ _ he) ‹_› (hg _ _ h)
        · cases h
      · cases h
    | ite =>
      obtain ⟨_, he, h⟩ := Out.bind_ok h
      split at h
      · exact .ite (hg _ _ he) (hg _ _ h)
      · cases h
    | app => obtain ⟨_, hs, h⟩ := runArgs_ok hg h; exact .app hs (hg _ _ h)
    | clo => obtain ⟨_, hs, h⟩ := runArgs_ok hg h; cases h; exact .clo hs
    | call f as =>
      cases as with
      | nil => cases h
      | cons a as =>
        obtain ⟨_, hf, h⟩ := Out.bind_ok h
        split at h
        · obtain ⟨_, hs, h⟩ := runArgs_ok hg h
          split at h
          · cases h
          · split at h
            · cases h; exact .callPartial (hg _ _ hf) hs ‹_› ‹_›
            · exact .call (hg _ _ hf) hs (hg _ _ h)
        · cases h
    | assume p b =>
      simp only [step] at h
      cases hp : p.holds ρ with
      | true => rw [hp] at h; exact .assume hp (hg _ _ h)
      | false => rw [hp] at h; cases h
    | unsupported => cases h
  | call =>
    simp only [step] at h
    split at h
    · cases h
    · split at h
      · exact .mk ‹_› ‹_› (hg _ _ h)
      · cases h
  | force v =>
    cases v with
    | thunk => obtain ⟨_, he, h⟩ := Out.bind_ok h; exact .thunk (hg _ _ he) (hg _ _ h)
    | recs => obtain ⟨_, he, h⟩ := Out.bind_ok h; exact .recs (hg _ _ he) (hg _ _ h)
    | _ => cases h; exact .done rfl

theorem run_sound : ∀ (n : Nat) (t : Task) (v : Val), run P n t = .ok v → t.Gives P v
  | 0, _, _, h => nomatch h
  | n + 1, t, v, h => step_sound (run_sound n) t v h

/-- I7: a value of the interpreter is the value of `Eval`. -/
theorem evalN_sound (h : evalN P n ρ J e = .ok v) : Eval P ρ J e v := run_sound n _ _ h
theorem callN_sound (h : callN P n f vs = .ok v) : Calls P f vs v := run_sound n _ _ h
theorem forceN_sound (h : forceN P n u = .ok v) : Forces P u v := run_sound n _ _ h

end Mimoid
