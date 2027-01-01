import Mimoid.Eval
/-! A small copy of the forms of a statement, for the tests of `mimoid-proof` only. -/
namespace Mimoid

def Computes (P : Program) (f : FnName) (pre : List Val → ι → Prop) (post : ι → Val → Prop) : Prop :=
  ∀ args x, pre args x → ∃ r, Calls P f args r ∧ post x r

def PartiallyComputes (P : Program) (f : FnName) (pre : List Val → ι → Prop) (post : ι → Val → Prop) : Prop :=
  ∀ args x r, pre args x → Calls P f args r → post x r

end Mimoid
