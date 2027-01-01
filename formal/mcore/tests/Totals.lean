import Mimoid.Run
import TotalsSpec
import Prog
/-! Runs of the interpreter on `Totals.hs` against the model, with the inputs of ADR 0471. -/
namespace Totals
open Mimoid

def ofList : List Int → Val
  | [] => .con 100 []
  | x :: xs => .con 101 [.raw (.ofInt 64 x), ofList xs]

/-- The integers of a list, or `none` when a part does not stop with one in `n` steps. -/
def toList (P : Program) : Nat → Val → Option (List Int)
  | 0, _ => none
  | n + 1, v => match forceN P 1000 v with
    | .ok (.con 100 []) => some []
    | .ok (.con 101 [h, t]) => match forceN P 1000 h, toList P n t with
      | .ok (.raw x), some xs => some (x.toInt :: xs)
      | _, _ => none
    | _ => none

def call (f : FnName) (d : Int) (v : Val) : Val :=
  match callN Prog.program 1000 f [.raw (.ofInt 64 d), v] with
  | .ok r => r
  | _ => .unit

def agrees (s d : Int) (xs : List Int) : Bool :=
  let b (n : Int) : BitVec 64 := .ofInt 64 n
  let kept := call Prog.Main__solve s (ofList xs)
  let moved := call Prog.Main__movedBy d kept
  let model := TotalsSpec.totals (b s) (xs.map b)
  toList Prog.program 100 kept == some (model.map (·.toInt)) &&
  toList Prog.program 100 moved == some ((model.map (· + b d)).map (·.toInt))

def max : Int := 9223372036854775807
#guard agrees 3 10 [1, 2, 3]
#guard agrees 0 0 []
#guard agrees max 1 [1, 2]
#guard agrees (-max - 1) (-1) [-1, 5, 7]
#guard agrees (-7) 7 [0]
#guard agrees 1 2 [max, max, 3]

end Totals
