import Mimoid.Lib
/-!
# Proofs about small functions, which use the rest of `Mimoid.Lib`

The functions are the output of `mimoid-hs --emit mcor` for the Haskell code beside them, without
the functions that only a failed match reaches.
-/
namespace Folds
open Mimoid

def Main__hsum : FnName := 0
def Main__total : FnName := 1
def Main__keep : FnName := 2
def Main__sumUp : FnName := 3
def Main__1lam4 : FnName := 4
def Main__1lam3 : FnName := 5
def Prelude__foldr : FnName := 6
def Prelude__listFoldr__1pap0 : FnName := 7
def Prelude__listFoldr__1pap1 : FnName := 8
def Prelude__listFoldr__1pap2 : FnName := 9
def Prelude__listFoldr : FnName := 10

/-- `hsum (x : xs) = case hsum xs of (a, b) -> (a + x, b + 1)` -/
def f0 : Fn := ⟨[0], .join 1 [] (.case (.force (.var 0)) [(101, [2, 3], .let_ 4 (.force (.app 0 [.var 3])) (.case (.force (.var 4)) [(105, [5, 6], .thunk 7 (.force (.prim .add .wrap64 [.force (.var 5), .force (.var 2)])) (.thunk 8 (.force (.prim .add .wrap64 [.force (.var 6), .int 1])) (.con 105 [.var 7, .var 8])))] none))] (some (.unsupported "Throw"))) (.case (.force (.var 0)) [(100, [], .con 105 [.int 0, .int 0])] (some (.jump 1 [])))⟩
/-- `total (x : xs) = x + total xs`, for `Integer` -/
def f1 : Fn := ⟨[0], .join 1 [] (.case (.force (.var 0)) [(101, [2, 3], .prim .add .exact [.prim .add .exact [.force (.var 2), .big 0], .force (.app 1 [.var 3])])] (some (.unsupported "Throw"))) (.case (.force (.var 0)) [(100, [], .big 0)] (some (.jump 1 [])))⟩
/-- `keep k (x : xs) = if x > k then Just x else keep k xs` -/
def f2 : Fn := ⟨[0, 1], .join 2 [] (.case (.force (.var 1)) [(101, [3, 4], .ite (.force (.prim .gt .wrap64 [.force (.var 3), .force (.var 0)])) (.con 2452327 [.var 3]) (.app 2 [.var 0, .var 4]))] (some (.unsupported "Throw"))) (.case (.force (.var 1)) [(100, [], .con 6758062 [])] (some (.jump 2 [])))⟩
/-- `sumUp z xs = foldr (\x acc -> x + acc) z xs` -/
def f3 : Fn := ⟨[0, 1], .call (.force (.call (.force (.call (.force (.app 6 [])) [.clo 4 []])) [.var 0])) [.var 1]⟩
def f4 : Fn := ⟨[0], .clo 5 [.var 0]⟩
def f5 : Fn := ⟨[0, 1], .prim .add .wrap64 [.force (.var 0), .force (.var 1)]⟩
def f6 : Fn := ⟨[], .clo 7 []⟩
def f7 : Fn := ⟨[0], .clo 8 [.var 0]⟩
def f8 : Fn := ⟨[0, 1], .clo 9 [.var 0, .var 1]⟩
def f9 : Fn := ⟨[0, 1, 2], .app 10 [.var 0, .var 1, .var 2]⟩
def f10 : Fn := ⟨[0, 1, 2], .join 3 [] (.case (.force (.var 2)) [(101, [4, 5], .thunk 6 (.force (.app 10 [.var 0, .var 1, .var 5])) (.call (.force (.call (.force (.var 0)) [.var 4])) [.var 6]))] (some (.unsupported "Throw"))) (.case (.force (.var 2)) [(100, [], .var 1)] (some (.jump 3 [])))⟩
def program : Program := .ofList [f0, f1, f2, f3, f4, f5, f6, f7, f8, f9, f10]

/-! ## The propositions -/

def Hsum (P : Program) (f : FnName) : Prop :=
  Computes P f (fun args xs => ∃ v, args = [v] ∧ IsList P (IsInt P) v xs)
    (fun xs r => IsPair P 105 (IsInt P) (IsInt P) r
      (xs.foldr (fun x (a, b) => (a + x, b + 1)) (0, 0)))

def Total (P : Program) (f : FnName) : Prop :=
  Computes P f (fun args xs => ∃ v, args = [v] ∧ IsList P (IsExact P) v xs)
    (fun xs r => IsExact P r (xs.foldr (· + ·) 0))

def Keep (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (k, xs) => ∃ u v, args = [u, v] ∧ IsInt P u k ∧ IsList P (IsInt P) v xs)
    (fun (k, xs) r => IsMaybe P 6758062 2452327 (IsInt P) r (xs.find? fun x => k.slt x))

def SumUp (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (n, xs) => ∃ z v, args = [z, v] ∧ IsInt P z n ∧ IsList P (IsInt P) v xs)
    (fun (n, xs) r => IsInt P r (xs.foldr (· + ·) n))

/-! ## The proofs -/

theorem hsum_ok : Hsum program Main__hsum := by
  rintro _ xs ⟨v, rfl, hx⟩
  induction hx with
  | nil h => mcore_call
  | cons h hh _ ih =>
    mcore_call
    refine CallStops.mono ih fun r hr => ?_
    cases hr with
    | mk hr ha hb => mcore

theorem total_ok : Total program Main__total := by
  rintro _ xs ⟨v, rfl, hx⟩
  induction hx with
  | nil h => mcore_call
  | @cons h' t v x xs h hh _ ih =>
    mcore_call
    refine CallStops.mono ih fun r hr => ?_
    mcore
    simp

theorem keep_ok : Keep program Main__keep := by
  rintro _ ⟨k, xs⟩ ⟨u, v, rfl, hk, hx⟩
  induction hx with
  | nil h => mcore_call
  | @cons h' t v x xs h hh _ ih =>
    dsimp only at ih ⊢
    cases hc : k.slt x with
    | true => rw [List.find?_cons_of_pos (by exact hc)]; mcore_call
    | false => rw [List.find?_cons_of_neg (by simp [hc])]; mcore_call

theorem foldr_ok : IsFoldr program Prelude__listFoldr where
  nil h hz := by mcore_call
  cons h hf ih := by
    mcore_call
    exact hf _ (by mcore)

theorem sumUp_ok : SumUp program Main__sumUp := by
  rintro _ ⟨n, xs⟩ ⟨z, v, rfl, hz, hx⟩
  mcore_call
  iterate 4 mcore_call
  refine foldr_ok.stops (fun h x acc y hh ha => ?_) hz hx
  mcore
  mcore_call
  mcore_call

end Folds
