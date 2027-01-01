import Prog
import NestedKagiSpec
/-! # The proofs about `shortKagi` of golem -/
namespace NestedKagiProof
open Mimoid NestedKagiSpec Prog

-- A name that the program does not have is an error, and not a new variable.
set_option relaxedAutoImplicit false

-- `P` is a whole program. `program` is the part of it that `shortKagi` reaches.
variable {P : Program}

/-! ## `mapAccumL`, which goes through the applicative functor of a state -/

/-- `traverse` for the actions on a state. -/
theorem traverse_ok (hP : P.Has program) {σ α β : Type} {S : Val → σ → Prop}
    {A : Val → α → Prop} {B : Val → β → Prop} [Lazy P S] [Lazy P A] [Lazy P B] {d f u : Val}
    {g : σ → α → σ × β}
    {xs : List α}
    (hd : IsConst P Data__List__inst_Prelude__Applicative_Data__List__StateL_a d)
    (hf : ∀ h x, A h x →
      ApplyStops P f [h] (IsAction P 105 S B · fun s => g s x))
    (hx : IsList P A u xs) :
    CallStops P Prelude__inst_Prelude__Traversable_ListList__traverse [d, f, u]
      (IsAction P 105 S (IsList P B) · fun s => mapAccumL g s xs) := by
  induction hx with
  | nil h =>
    mcore_call
    refine hd _ ?_
    mcore_run
    intro v s hs
    mcore
    mcore_call
  | cons h hh _ ih =>
    mcore_call
    refine hd _ ?_
    mcore_run
    intro v s hs
    mcore
    repeat' first
      | refine CallStops.mono ih fun _ _ => ?_
      | refine ApplyStops.mono (hf _ _ hh) fun _ _ => ?_
      | apply IsAction.run (by assumption)
      | intro _ _ _ _ _ _
      | mcore_run_step

theorem mapAccumL_ok (hP : P.Has program) :
    IsMapAccumL P Data__List__mapAccumL
    Prelude__inst_Prelude__Traversable_ListList 105 := by
  intro σ α β S A B _ _ _ d f v u g s xs hd hf hs hx
  mcore_call
  mcore_call
  refine hd _ ?_
  repeat' first
    | refine CallStops.mono (traverse_ok hP (S := S) (B := B) (g := g) .thunk ?_ hx) fun _ _ => ?_
    | exact hf _ _ _ _ (by assumption) (by assumption)
    | apply IsAction.run (by assumption)
    | intro _
    | mcore_run_step
  exact .mk (by assumption) (by assumption) (by assumption)

/-! ## The whole function -/

/-- The model is `mapAccumL` of its step. -/
theorem mapAccumL_step (stack cs) : (mapAccumL step stack cs).2 = shortFrom stack cs := by
  induction cs generalizing stack with
  | nil => rfl
  | cons c cs ih => exact congrArg _ (ih _)

/-- What the program finds when it compares `c` with another character, whose code point is `n`. -/
theorem compare_ne {c d : Char} (n : Int) (h : ¬ c = d)
    (hn : BitVec.ofNat 64 d.toNat = .ofInt 64 n := by decide) :
    decide (BitVec.ofNat 64 c.toNat = .ofInt 64 n) = false :=
  hn ▸ (decide_char_eq c d).trans (decide_eq_false h)

-- The step has many cases, and each of them runs through many calls.
set_option maxHeartbeats 1000000 in
theorem shortKagi_ok (P : Program) (hP : P.Has program) :
    ShortKagi P Golem__Layout__NestedKagi__shortKagi := by
  rintro _ _ rfl
  mcore_run
  intro v cs hx
  repeat' first
    | refine CallStops.mono
        (mapAccumL_ok hP (S := IsList P (IsChar P)) (B := IsBool P) (g := step)
          (s := []) .thunk ?_ .con_nil hx) fun _ _ => ?_
    | mcore_run_step
  · intro u stack h c hs hc
    have hs' := hs
    by_cases h1 : c = '「'
    · subst h1
      have hc' : Forces P h (.raw 0x300C) := hc
      cases hs <;> mcore_run
    by_cases h2 : c = '『'
    · subst h2
      have hc' : Forces P h (.raw 0x300E) := hc
      cases hs <;> mcore_run
    by_cases h3 : c = '」'
    · subst h3
      have hc' : Forces P h (.raw 0x300D) := hc
      cases hs with
      | nil hs => mcore_run
      | @cons _ _ _ top rest hs ht hr =>
        by_cases h : top = '「'
        · subst h
          have ht' : Forces P _ (.raw 0x300C) := ht
          have hr' := hr
          cases hr <;> mcore_run
        · have k := compare_ne 0x300C h
          rw [show step (top :: rest) '」' = (top :: rest, false) by simp [step, pair, h]]
          mcore_run
    by_cases h4 : c = '』'
    · subst h4
      have hc' : Forces P h (.raw 0x300F) := hc
      cases hs with
      | nil hs => mcore_run
      | @cons _ _ _ top rest hs ht hr =>
        by_cases h : top = '『'
        · subst h
          have ht' : Forces P _ (.raw 0x300E) := ht
          have hr' := hr
          cases hr <;> mcore_run
        · have k := compare_ne 0x300E h
          rw [show step (top :: rest) '』' = (top :: rest, false) by simp [step, pair, h]]
          mcore_run
    rw [show step stack c = (stack, false) by simp [step, pair, h1, h2]]
    have k1 := compare_ne 0x300C h1
    have k2 := compare_ne 0x300E h2
    have k3 := compare_ne 0x300D h3
    have k4 := compare_ne 0x300F h4
    mcore_run
  · rename_i r hr
    cases hr with
    | mk hr _ hb =>
      mcore
      rw [mapAccumL_step] at hb
      exact hb

/-! ## A property of the model -/

theorem short_is_kagi (stack c) (h : (step stack c).2 = true) : c ∈ ['「', '」', '『', '』'] := by
  by_cases h1 : c = '「'
  · simp [h1]
  by_cases h2 : c = '『'
  · simp [h2]
  by_cases h3 : c = '」'
  · simp [h3]
  by_cases h4 : c = '』'
  · simp [h4]
  simp [step, pair, h1, h2] at h

theorem shortFrom_only_kagi (stack cs) : (shortFrom stack cs).length = cs.length ∧
    ∀ p ∈ cs.zip (shortFrom stack cs), p.2 = true → p.1 ∈ ['「', '」', '『', '』'] := by
  induction cs generalizing stack with
  | nil => exact ⟨rfl, fun _ h => nomatch h⟩
  | cons c cs ih =>
    refine ⟨congrArg (· + 1) (ih _).1, fun p hp => ?_⟩
    rcases List.mem_cons.1 hp with rfl | hp
    · exact short_is_kagi stack c
    · exact (ih _).2 p hp

theorem onlyKagi_ok (P : Program) (hP : P.Has program) :
    OnlyKagi P Golem__Layout__NestedKagi__shortKagi := fun args cs h =>
  CallStops.mono (shortKagi_ok P hP args cs h) fun _ hr v cs hx =>
    ApplyStops.mono (hr v cs hx) fun _ hb => ⟨_, hb, shortFrom_only_kagi [] cs⟩

end NestedKagiProof
