import Mimoid.Lib
/-! Small functions for the rules that no function of `Folds.lean` uses. -/
namespace Library
open Mimoid

def abs : FnName := 0
def twice : FnName := 1
def plus : FnName := 2
def half : FnName := 3
def program : Program := .ofList [
  ⟨[0], .let_ 1 (.force (.var 0)) (.ite (.prim .lt .wrap64 [.var 1, .int 0])
    (.prim .neg .wrap64 [.var 1]) (.var 1))⟩,
  ⟨[0], .let_ 1 (.call (.clo 2 []) [.var 0]) (.call (.var 1) [.var 0])⟩,
  ⟨[0, 1], .prim .add .wrap64 [.force (.var 0), .force (.var 1)]⟩,
  ⟨[0], .let_ 1 (.force (.var 0)) (.assume (.gtZero 1)
    (.prim .bitAnd .unresolved [.prim .div .unresolved [.var 1, .int 2],
      .prim .bitNot .unresolved [.int 0]]))⟩]

/-- `mcore` splits a condition that it does not know. -/
theorem abs_ok (h : IsInt program v n) :
    CallStops program abs [v] (IsInt program · (if n.slt 0 then -n else n)) := by
  mcore_call <;> simp_all

/-- A closure that waits for a second argument. -/
theorem twice_ok (h : IsInt program v n) :
    CallStops program twice [v] (IsInt program · (n + n)) := by
  refine CallStops.enter rfl rfl (Stops.let_ (Stops.callPartial ?_))
  mcore
  refine ⟨_, _, _, rfl, rfl, Nat.lt_add_one 1, ?_⟩
  mcore
  mcore_call

/-- An assumption is a part of the proof. -/
theorem half_ok (h : IsInt program v n) (hn : (0#64).slt n = true) :
    CallStops program half [v] (IsInt program · (n.sdiv 2)) := by
  mcore_call
  rw [ofInt_tdiv, ofNat_land, neg_sub_one]
  exact BitVec.and_allOnes

/-- `Computes` gives `PartiallyComputes`, here for a function that always stops. -/
theorem abs_partially : PartiallyComputes program abs
    (fun args n => ∃ v, args = [v] ∧ IsInt program v n)
    (fun n r => IsInt program r (if n.slt 0 then -n else n)) :=
  Computes.partially fun _ _ ⟨_, e, h⟩ => e ▸ abs_ok h

end Library
