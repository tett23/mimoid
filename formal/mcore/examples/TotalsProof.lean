import TotalsSpec
import Prog
/-! The proofs for `TotalsSpec.lean`. They name functions of the program, and no number. -/
namespace TotalsProof
open Mimoid

theorem solve_stops (hs : IsInt Prog.program s n)
    (hx : IsList Prog.program (IsInt Prog.program) v xs) :
    CallStops Prog.program Prog.Main__solve [s, v]
      (IsList Prog.program (IsInt Prog.program) · (TotalsSpec.totals n xs)) := by
  induction hx generalizing s n with
  | nil h => mcore_call
  | cons h hh _ ih => mcore_call; exact ih (by mcore)

theorem solve_ok : TotalsSpec.Solve Prog.program Prog.Main__solve := by
  rintro _ ⟨n, xs⟩ ⟨s, v, rfl, hs, hx⟩
  exact solve_stops hs hx

theorem map_ok : IsMap Prog.program Prog.Prelude__map where
  nil h := by mcore_call
  cons h hf ih := by mcore_call

theorem movedBy_stops (hd : IsInt Prog.program d n)
    (hx : IsList Prog.program (IsInt Prog.program) v xs) :
    CallStops Prog.program Prog.Main__movedBy [d, v]
      (IsList Prog.program (IsInt Prog.program) · (xs.map (· + n))) := by
  mcore_call
  refine map_ok.stops (fun h x hh => ?_) hx
  refine ForceStops.done rfl (CloStops.clo ?_)
  mcore_call

theorem movedBy_ok : TotalsSpec.MovedBy Prog.program Prog.Main__movedBy := by
  rintro _ ⟨n, xs⟩ ⟨d, v, rfl, hd, hx⟩
  exact movedBy_stops hd hx

/-- The model: moving the totals gives the totals from the moved start. -/
theorem totals_moved (d s : BitVec 64) (xs : List (BitVec 64)) :
    (TotalsSpec.totals s xs).map (· + d) = TotalsSpec.totals (s + d) xs := by
  induction xs generalizing s with
  | nil => rfl
  | cons x xs ih =>
    have h : s + d + x = s + x + d := by ac_rfl
    simp [TotalsSpec.totals, ih, h]

theorem reuse_ok : TotalsSpec.Reuse Prog.program Prog.Main__solve Prog.Main__movedBy := by
  rintro _ ⟨n, m, xs⟩ ⟨s, v, d, e, rfl, hs, hx, hd, he⟩
  refine SeqStops.cons rfl ((solve_stops hs hx).mono fun kept hk => ?_)
  refine SeqStops.cons rfl ((movedBy_stops hd hk).mono fun moved hm => ?_)
  refine SeqStops.cons rfl ((solve_stops he hx).mono fun solved hr => SeqStops.nil ?_)
  exact ⟨kept, moved, solved, _, rfl, totals_moved m n xs ▸ hm, hr⟩

end TotalsProof
