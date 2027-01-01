/-!
# The expressions and the values of mCore (ADR 0471)

These types mirror `FrontendExpr`, `PrimOp`, and `ConstraintPred` of
`crates/mimoid-ir/src/expr.rs` and `crates/mimoid-ir/src/mcore/ir.rs`.
Variables and joins are numbered inside one function, and functions inside one program.
Within a function, a number names one variable and one join only.
-/
namespace Mimoid

/-- A variable, numbered inside its function. -/
abbrev Var := Nat
/-- A join point, numbered inside its function. -/
abbrev Label := Nat
/-- A function, numbered inside the program. -/
abbrev FnName := Nat

/-- Whether an integer operation wraps at 64 bits or is exact. `unresolved` has no meaning. -/
inductive IntKind where
  | wrap64 | exact | unresolved
  deriving DecidableEq, Repr

/-- The primitive operations, in the order of `PrimOp`. `Op.eval` says which have a meaning. -/
inductive Op where
  | add | sub | mul | div | mod | neg
  | eq | ne | lt | le | gt | ge
  | append | strEq
  | bitAnd | bitOr | bitXor | bitNot | shl | ashr | lshr
  | uDiv | uMod | uLt | uLe | uGt | uGe
  | fAdd | fSub | fMul | fDiv | fNeg | fSqrt | fAbs | fEq | fNe | fLt | fLe | fGt | fGe
  | intToFloat | floatToInt | fRound32 | floatToBits | bitsToFloat
  | strLen | strByteAt | charToStr | intToStr | strSlice
  | refNew | refGet | refSet
  | arrayNew | arrayLen | arrayGet | arraySet | arrayUnshare
  | bytesNew | bytesLen | bytesGet | bytesSet | bytesCopy | bytesGetU32 | bytesSetU32 | bytesFill
  | exactIsSmall | exactSmallVal | exactFromSmall
  | uMulHi | exactLen | exactNeg | exactWord | exactNew | exactSetWord | exactFinish | exactToStr
  | exactIsNull | exactFailed
  | closureArity
  deriving DecidableEq, Repr

/-- What `assume` takes for granted about a variable. -/
inductive Pred where
  | gtZero (x : Var) | geZero (x : Var) | neZero (x : Var)
  deriving DecidableEq, Repr

inductive Expr where
  | var (x : Var)
  /-- `IntLit`: a 64-bit integer. -/
  | int (n : Int)
  /-- `BigIntLit`: an exact integer. -/
  | big (n : Int)
  | bool (b : Bool)
  | str (s : String)
  | unit
  /-- `Let`: evaluates `e` first. -/
  | let_ (x : Var) (e b : Expr)
  /-- `LetThunk`: binds `x` to the delayed `e`. -/
  | thunk (x : Var) (e b : Expr)
  /-- `LetRec`: binds delayed expressions that can use one another. -/
  | letrec (bs : List (Var × Expr)) (b : Expr)
  | force (e : Expr)
  /-- Evaluates `k`, in which a `jump` to `j` goes on with `b`. -/
  | join (j : Label) (ps : List Var) (b k : Expr)
  | jump (j : Label) (as : List Expr)
  | prim (op : Op) (kind : IntKind) (as : List Expr)
  | con (t : Nat) (as : List Expr)
  | case (s : Expr) (alts : List (Nat × List Var × Expr)) (d : Option Expr)
  | ite (c t e : Expr)
  | app (f : FnName) (as : List Expr)
  | clo (f : FnName) (as : List Expr)
  | call (f : Expr) (as : List Expr)
  | assume (p : Pred) (b : Expr)
  /-- Any expression that the other constructors do not describe. It has no meaning. -/
  | unsupported (what : String)

structure Fn where
  params : List Var
  body : Expr

/-- A value. Only `thunk` and `recs` are delayed. -/
inductive Val where
  | raw (n : BitVec 64)
  | exact (n : Int)
  | str (s : String)
  | bool (b : Bool)
  | unit
  | con (tag : Nat) (fields : List Val)
  | clo (f : FnName) (captured : List Val)
  | thunk (ρ : List (Var × Val)) (e : Expr)
  | recs (ρ : List (Var × Val)) (bindings : List (Var × Expr)) (e : Expr)

/-- The values of the variables. The first binding of a variable counts. -/
abbrev Env := List (Var × Val)

/-- The value of `x`. -/
def Env.get : Env → Var → Option Val
  | [], _ => none
  | (y, v) :: ρ, x => bif Nat.beq y x then some v else Env.get ρ x

structure Program where
  find : FnName → Option Fn

/-- The function with a number. Written with the recursors, so that a proof of
`find n = some f` by `rfl` takes one step of the kernel for each function before `f`. -/
noncomputable def nthFn (fs : List Fn) : Nat → Option Fn :=
  List.rec (motive := fun _ => Nat → Option Fn) (fun _ => none)
    (fun f _ rest n => Nat.rec (some f) (fun m _ => rest m) n) fs

/-- `nthFn` for running: Lean does not compile recursors. -/
def nthFnRun (fs : List Fn) (n : Nat) : Option Fn := fs[n]?

@[csimp] theorem nthFn_eq_nthFnRun : @nthFn = @nthFnRun := by
  funext fs n
  induction fs generalizing n with
  | nil => rfl
  | cons f fs ih => cases n with
    | zero => rfl
    | succ n => exact ih n

/-- The program whose functions are numbered by their places in the list. -/
def Program.ofList (fs : List Fn) : Program := ⟨nthFn fs⟩

end Mimoid
