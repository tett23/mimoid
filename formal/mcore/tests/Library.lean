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

/-! ## A function that gets a closure from the rest of the program (ADR 0474) -/

/-- `map f (x : xs) = f x : map f xs`. This is all that a list with only `map` writes. -/
def onlyMap : Program := .ofList [
  ⟨[0, 1], .case (.force (.var 1)) [(100, [], .con 100 []),
    (101, [2, 3], .thunk 4 (.force (.call (.force (.var 0)) [.var 2]))
      (.thunk 5 (.force (.app 0 [.var 0, .var 3])) (.con 101 [.var 4, .var 5])))] none⟩]

theorem map_ok (h : P.Has onlyMap) : IsMap P 0 where
  nil h := by mcore_call
  cons h hf ih := by mcore_call

/-- `onlyMap` has no function `k`, and `map` still gives the right list for its closure. -/
theorem adr0474_i1_map_takes_a_closure_from_outside (h : P.Has onlyMap) (k : FnName)
    (_outside : onlyMap.find k = none)
    (hk : ∀ u n, IsInt P u n → CallStops P k [u] (IsInt P · (n + 1)))
    (hx : IsList P (IsInt P) v xs) :
    CallStops P 0 [.clo k [], v] (IsList P (IsInt P) · (xs.map (· + 1))) :=
  (map_ok h).stops (fun u n hu => ForceStops.done rfl (CloStops.clo (hk u n hu))) hx

end Library
