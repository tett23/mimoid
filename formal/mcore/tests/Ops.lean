import Mimoid.Run
import Mimoid.Spec
/-!
# The values of single operations (ADR 0471)

Each value of an operation is a run of the interpreter, and so, by I7, a value of `Eval`. The
values for a divisor of 0, `MIN / -1`, and the amount of a shift are those of the table of ADR 0170.
-/
namespace Ops
open Mimoid

def none : Program := ⟨fun _ => .none⟩
def min : Int := -9223372036854775808
def max : Int := 9223372036854775807

/-- The run of an operation on literals gives `v`. -/
abbrev Runs (op : Op) (kind : IntKind) (as : List Expr) (v : Val) : Prop :=
  evalN none 2 [] .nil (.prim op kind as) = .ok v
abbrev int (n : Int) : Val := .raw (.ofInt 64 n)

/-- A run of the interpreter is a proof about `Eval`. -/
theorem adr0471_i7_a_run_is_a_proof (h : Runs op kind as v) :
    Eval none [] .nil (.prim op kind as) v := evalN_sound h

theorem adr0471_i7_wrap64_add_wraps : Runs .add .wrap64 [.int max, .int 1] (int min) := rfl
theorem adr0471_i7_exact_add_does_not_wrap :
    Runs .add .exact [.big max, .big 1] (.exact 9223372036854775808) := rfl
theorem adr0471_i7_neg_min : Runs .neg .wrap64 [.int min] (int min) := rfl
theorem adr0471_i7_neg_exact_min : Runs .neg .exact [.big min] (.exact 9223372036854775808) := rfl
theorem adr0471_i7_lt_is_signed : Runs .lt .wrap64 [.int (-1), .int 0] (.bool true) := rfl
theorem adr0471_i7_uLt_is_unsigned : Runs .uLt .unresolved [.int (-1), .int 0] (.bool false) := rfl
theorem adr0471_i7_div_truncates : Runs .div .unresolved [.int (-7), .int 2] (int (-3)) := rfl
theorem adr0471_i7_mod_truncates : Runs .mod .unresolved [.int (-7), .int 2] (int (-1)) := rfl
theorem adr0471_i7_div_by_zero : Runs .div .unresolved [.int 7, .int 0] (int 0) := rfl
theorem adr0471_i7_mod_by_zero : Runs .mod .unresolved [.int 7, .int 0] (int 7) := rfl
theorem adr0471_i7_div_min_by_minus_one : Runs .div .unresolved [.int min, .int (-1)] (int min) := rfl
theorem adr0471_i7_mod_min_by_minus_one : Runs .mod .unresolved [.int min, .int (-1)] (int 0) := rfl
theorem adr0471_i7_uDiv_by_zero : Runs .uDiv .unresolved [.int 7, .int 0] (int 0) := rfl
theorem adr0471_i7_uMod_by_zero : Runs .uMod .unresolved [.int 7, .int 0] (int 0) := rfl
theorem adr0471_i7_shl_by_64 : Runs .shl .unresolved [.int 1, .int 64] (int 1) := rfl
theorem adr0471_i7_shl_by_minus_one : Runs .shl .unresolved [.int 1, .int (-1)] (int min) := rfl
theorem adr0471_i7_ashr_by_65 : Runs .ashr .unresolved [.int (-8), .int 65] (int (-4)) := rfl
theorem adr0471_i7_lshr_of_minus_one : Runs .lshr .unresolved [.int (-1), .int 63] (int 1) := rfl
theorem adr0471_i7_bitAnd_of_booleans :
    Runs .bitAnd .unresolved [.bool true, .bool false] (.bool false) := rfl
theorem adr0471_i7_largest_immediate :
    Runs .exactFromSmall .unresolved [.int 4611686018427387903] (.exact 4611686018427387903) := rfl
theorem adr0471_i7_strLen_counts_bytes : Runs .strLen .unresolved [.str "aé"] (int 3) := rfl
theorem adr0471_i7_strByteAt_outside :
    Runs .strByteAt .unresolved [.str "a", .int 1] (int (-1)) := rfl

/-- These have no value under `Eval`, whatever the value. -/
theorem adr0471_i6_mark_and_operands_must_match :
    ¬ Eval none [] .nil (.prim .add .exact [.int 1, .int 2]) v := by
  intro h
  cases h with
  | prim hs ho =>
    cases hs with
    | cons h1 hs => cases hs with
      | cons h2 hs => cases h1; cases h2; cases hs; cases ho

theorem adr0471_i6_unresolved_has_no_value : ¬ Eval P ρ J (.prim .add .unresolved as) v :=
  Eval.not_unresolved rfl
theorem adr0471_i6_unsupported_has_no_value : ¬ Eval P ρ J (.unsupported what) v :=
  Eval.not_unsupported
theorem adr0471_i6_effects_have_no_value : ¬ Eval P ρ J (.prim .refGet kind as) v :=
  Eval.not_meaningless rfl
theorem adr0471_i6_used_unsupported_has_no_value :
    ¬ Eval P ρ J (.let_ x (.unsupported what) b) v :=
  Eval.stuck_let fun _ => Eval.not_unsupported

/-- The code gives the closure back, so a call without arguments is not a call. -/
theorem adr0471_i6_call_without_arguments_has_no_value : ¬ Eval P ρ J (.call f []) v := nofun

theorem adr0471_i13_one_value (h : Eval P ρ J e v) (h' : Eval P ρ J e w) : v = w := h.det h'

/-- A function that does not stop meets every `PartiallyComputes`, and no `Computes`. -/
def loop : Program := .ofList [⟨[], .app 0 []⟩]

theorem loop_body (h : loop.find f = some fn) : fn.body = .app 0 [] := by
  cases f <;> cases h
  rfl

mutual
theorem loop_has_no_value (h : Calls loop f vs r) : False := by
  match h with
  | .mk h _ he => exact loop_body_has_no_value he (loop_body h)
termination_by structural h
theorem loop_body_has_no_value (h : Eval loop ρ J e r) (he : e = .app 0 []) : False := by
  match h with
  | .app _ hc => exact loop_has_no_value hc
termination_by structural h
end

theorem adr0471_i14_partial_says_nothing_of_stopping :
    PartiallyComputes loop 0 (fun args (_ : Unit) => args = []) (fun _ _ => False) := by
  rintro _ _ r rfl h; exact loop_has_no_value h
theorem adr0471_i6_a_loop_computes_nothing :
    ¬ Computes loop 0 (fun args (_ : Unit) => args = []) (fun _ _ => True) := by
  intro h
  obtain ⟨_, h, _⟩ := h [] () rfl
  exact loop_has_no_value h

end Ops
