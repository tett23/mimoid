import Mimoid.Lib
/-!
# What `solve` and `movedBy` of `Totals.hs` compute

```haskell
solve :: Int -> [Int] -> [Int]
solve _ [] = []
solve s (x : xs) = let t = s + x in t : solve t xs

movedBy :: Int -> [Int] -> [Int]
movedBy d ys = map (+ d) ys
```
-/
namespace TotalsSpec
open Mimoid

/-- The model: the running totals from the start `s`. -/
def totals (s : BitVec 64) : List (BitVec 64) → List (BitVec 64)
  | [] => []
  | x :: xs => (s + x) :: totals (s + x) xs

/-- For every start and every finite list, `f` stops and computes the model. -/
def Solve (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (n, xs) => ∃ s v, args = [s, v] ∧ IsInt P s n ∧ IsList P (IsInt P) v xs)
    (fun (n, xs) r => IsList P (IsInt P) r (totals n xs))

/-- For every distance and every finite list, `f` stops and adds the distance to each element. -/
def MovedBy (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (n, xs) => ∃ d v, args = [d, v] ∧ IsInt P d n ∧ IsList P (IsInt P) v xs)
    (fun (n, xs) r => IsList P (IsInt P) r (xs.map (· + n)))

/-- `movedBy d (solve s xs)` and `solve e xs`, where `e` is `s + d`, stop with the same list. -/
def Reuse (P : Program) (solve movedBy : FnName) : Prop :=
  ComputesSeq P [(solve, [0, 1]), (movedBy, [2, 4]), (solve, [3, 1])]
    (fun args (n, m, xs) => ∃ s v d e, args = [s, v, d, e] ∧
      IsInt P s n ∧ IsList P (IsInt P) v xs ∧ IsInt P d m ∧ IsInt P e (n + m))
    (fun _ results => ∃ kept moved solved ys, results = [kept, moved, solved] ∧
      IsList P (IsInt P) moved ys ∧ IsList P (IsInt P) solved ys)

end TotalsSpec
