import Mimoid.Eval
/-!
# The forms of a proposition about a program (ADR 0471)

Read `pre` with care: a proposition whose `pre` no argument meets holds for every program.
-/
namespace Mimoid

/-- `P` has every function of `Q`, with the same number. `mimoid-proof` asks for each proposition
for all programs that have the functions of `Prog.program`, so that a proof does not depend on
which other functions there are. -/
def Program.Has (P Q : Program) : Prop := ∀ k fn, Q.find k = some fn → P.find k = some fn

/-- For all arguments that meet `pre args x`, `f` stops with a value that meets `post x`. -/
def Computes (P : Program) (f : FnName) (pre : List Val → ι → Prop) (post : ι → Val → Prop) :
    Prop :=
  ∀ args x, pre args x → ∃ r, Calls P f args r ∧ post x r

/-- If `f` gives a value, the value meets `post x`. This does not say that `f` stops, or that it
uses only what has a meaning. -/
def PartiallyComputes (P : Program) (f : FnName) (pre : List Val → ι → Prop)
    (post : ι → Val → Prop) : Prop :=
  ∀ args x r, pre args x → Calls P f args r → post x r

/-- The values at the given places of a list, or `none` when a place is outside of it. -/
def valuesAt (vs : List Val) : List Nat → Option (List Val)
  | [] => some []
  | i :: is => match vs[i]?, valuesAt vs is with
    | some v, some us => some (v :: us)
    | _, _ => none

/-- The calls stop one after another, and `rs` are their results. A call is a function and the
places of its arguments in `vs`, and each result is put at the end of `vs` for the next calls. -/
def CallsSeq (P : Program) : List (FnName × List Nat) → List Val → List Val → Prop
  | [], _, rs => rs = []
  | (f, places) :: calls, vs, rs =>
    ∃ args r rest, valuesAt vs places = some args ∧ Calls P f args r ∧
      CallsSeq P calls (vs ++ [r]) rest ∧ rs = r :: rest

/-- For all values `args` that meet `pre args x`, the calls stop, and their results, in order,
meet `post x`. The places `0, 1, …` of a call are first the values `args` and then the results of
the calls before it: with two `args`, `[(f, [0, 1]), (g, [2])]` calls `g` on the result of `f`. -/
def ComputesSeq (P : Program) (calls : List (FnName × List Nat)) (pre : List Val → ι → Prop)
    (post : ι → List Val → Prop) : Prop :=
  ∀ args x, pre args x → ∃ rs, CallsSeq P calls args rs ∧ post x rs

/-- `Computes` says more than `PartiallyComputes`, because a call has one value. -/
theorem Computes.partially (h : Computes P f pre post) : PartiallyComputes P f pre post := by
  intro args x r hp hr
  obtain ⟨r', hr', hq⟩ := h args x hp
  exact hr.det hr' ▸ hq

end Mimoid
