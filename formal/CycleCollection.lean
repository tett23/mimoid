/-
  Trial deletion that starts from the cycle candidates only (ADR 0209).
  Self-contained; compiles with `lean` v4.7.0.
-/

namespace Mimoid.CycleCollection

abbrev Cell := Nat

/-- What a collection sees at the moment it starts. -/
structure Snapshot where
  cells : List Cell
  /-- How many fields of `x` point to `y`, among the fields that the collector reads. -/
  edge : Cell → Cell → Nat
  /-- The reference count. -/
  count : Cell → Nat
  /-- The counted references that are not such fields: registers, stack slots, and the captures
      of a thunk under evaluation. -/
  extern : Cell → Nat
  /-- A thunk under evaluation. -/
  busy : Cell → Prop
  candidate : Cell → Prop

def total (xs : List Cell) (f : Cell → Nat) : Nat := (xs.map f).foldr (· + ·) 0

inductive Reach (e : Cell → Cell → Prop) : Cell → Cell → Prop
  | refl (x : Cell) : Reach e x x
  | tail {x y z : Cell} : Reach e x y → e y z → Reach e x z

theorem Reach.trans {e : Cell → Cell → Prop} {x y z : Cell} (h₁ : Reach e x y)
    (h₂ : Reach e y z) : Reach e x z := by
  induction h₂ with
  | refl => exact h₁
  | tail _ hs ih => exact .tail ih hs

theorem Reach.head {e : Cell → Cell → Prop} {x y z : Cell} (hs : e x y) (h : Reach e y z) :
    Reach e x z := Reach.trans (.tail (.refl x) hs) h

theorem Reach.mono {e e' : Cell → Cell → Prop} (hm : ∀ a b, e a b → e' a b) {x y : Cell}
    (h : Reach e x y) : Reach e' x y := by
  induction h with
  | refl => exact .refl _
  | tail _ hs ih => exact .tail ih (hm _ _ hs)

theorem Reach.cases_head {e : Cell → Cell → Prop} {x y : Cell} (h : Reach e x y) :
    x = y ∨ ∃ z, e x z ∧ Reach e z y := by
  induction h with
  | refl => exact .inl rfl
  | tail _ hs ih =>
    refine .inr ?_
    cases ih with
    | inl hxy => subst hxy; exact ⟨_, hs, .refl _⟩
    | inr hz => obtain ⟨z, h₁, h₂⟩ := hz; exact ⟨z, h₁, .tail h₂ hs⟩

theorem total_cons (x : Cell) (xs : List Cell) (f : Cell → Nat) :
    total (x :: xs) f = f x + total xs f := rfl

theorem total_le (xs : List Cell) (f g : Cell → Nat) (h : ∀ x, x ∈ xs → f x ≤ g x) :
    total xs f ≤ total xs g := by
  induction xs with
  | nil => exact Nat.le_refl _
  | cons x xs ih =>
    rw [total_cons, total_cons]
    exact Nat.add_le_add (h x (.head _)) (ih fun y hy => h y (.tail _ hy))

theorem total_lt (xs : List Cell) (f g : Cell → Nat) (h : ∀ x, x ∈ xs → f x ≤ g x)
    (x : Cell) (hx : x ∈ xs) (hlt : f x < g x) : total xs f < total xs g := by
  induction xs with
  | nil => cases hx
  | cons a xs ih =>
    rw [total_cons, total_cons]
    have ha := h a (.head _)
    have hr := total_le xs f g fun y hy => h y (.tail _ hy)
    cases hx with
    | head => omega
    | tail _ hx =>
      have := ih (fun y hy => h y (.tail _ hy)) hx
      omega

theorem exists_of_total_lt (xs : List Cell) (f g : Cell → Nat)
    (h : total xs f < total xs g) : ∃ x, x ∈ xs ∧ f x < g x := by
  induction xs with
  | nil => exact absurd h (Nat.lt_irrefl _)
  | cons a xs ih =>
    rw [total_cons, total_cons] at h
    by_cases ha : f a < g a
    · exact ⟨a, .head _, ha⟩
    · obtain ⟨x, hx, hlt⟩ := ih (by omega)
      exact ⟨x, .tail _ hx, hlt⟩

theorem total_zero (xs : List Cell) : total xs (fun _ => 0) = 0 := by
  induction xs with
  | nil => rfl
  | cons a xs ih => rw [total_cons, ih]

/-- Going back forever among finitely many cells meets a cycle. -/
theorem back_forever_has_cycle (e : Cell → Cell → Prop) (P : Cell → Prop)
    (hback : ∀ y, P y → ∃ x, P x ∧ e x y) (xs : List Cell) :
    ∀ y, P y → (∃ a b, P a ∧ e a b ∧ Reach e b a) ∨ ∃ z, P z ∧ z ∉ xs ∧ Reach e z y := by
  induction xs with
  | nil => exact fun y hy => .inr ⟨y, hy, (fun h => nomatch h), .refl y⟩
  | cons a xs ih =>
    intro y hy
    cases ih y hy with
    | inl h => exact .inl h
    | inr h =>
      obtain ⟨z, hz, hzx, hzy⟩ := h
      by_cases hza : z = a
      · subst hza
        obtain ⟨x, hx, hxz⟩ := hback z hz
        cases ih x hx with
        | inl h => exact .inl h
        | inr h =>
          obtain ⟨w, hw, hwx, hwr⟩ := h
          by_cases hwz : w = z
          · subst hwz; exact .inl ⟨x, w, hx, hxz, hwr⟩
          · refine .inr ⟨w, hw, fun hm => ?_, (Reach.tail hwr hxz).trans hzy⟩
            cases hm with
            | head => exact hwz rfl
            | tail _ hm => exact hwx hm
      · refine .inr ⟨z, hz, fun hm => ?_, hzy⟩
        cases hm with
        | head => exact hza rfl
        | tail _ hm => exact hzx hm

namespace Snapshot

def Edge (s : Snapshot) (x y : Cell) : Prop := 0 < s.edge x y

/-- Every reference is counted, and only cells are counted. -/
structure WellCounted (s : Snapshot) : Prop where
  edge_cells : ∀ x y, s.Edge x y → x ∈ s.cells ∧ y ∈ s.cells
  candidate_cells : ∀ c, s.candidate c → c ∈ s.cells
  balanced : ∀ y, y ∈ s.cells →
    s.count y = total s.cells (fun x => s.edge x y) + s.extern y

/-- Something other than a field that the collector reads holds `r`. -/
def Root (s : Snapshot) (r : Cell) : Prop := r ∈ s.cells ∧ (0 < s.extern r ∨ s.busy r)

/-- Invariant I9: whatever the program uses later is reachable from a counted reference. -/
def SafeStart (s : Snapshot) (used : Cell → Prop) : Prop :=
  ∀ y, used y → ∃ r, s.Root r ∧ Reach s.Edge r y

/-- Step 1: the recorded cells, and the edges that the collector counts. -/
def Recorded (s : Snapshot) (y : Cell) : Prop := ∃ c, s.candidate c ∧ Reach s.Edge c y

open Classical in
noncomputable def arrived (s : Snapshot) (y : Cell) : Nat :=
  total s.cells (fun x => if s.Recorded x then s.edge x y else 0)

/-- Step 2. -/
inductive Live (s : Snapshot) : Cell → Prop
  | root {y : Cell} : s.Recorded y → (s.arrived y < s.count y ∨ s.busy y) → Live s y
  | step {x y : Cell} : Live s x → s.Edge x y → Live s y

/-- Step 3 frees these cells. -/
def Freed (s : Snapshot) (y : Cell) : Prop := s.Recorded y ∧ ¬ s.Live y

def Garbage (s : Snapshot) (y : Cell) : Prop :=
  y ∈ s.cells ∧ ∀ r, s.Root r → ¬ Reach s.Edge r y

/-- Every cycle is reachable from a candidate. -/
def CyclesCovered (s : Snapshot) : Prop :=
  ∀ x y, s.Edge x y → Reach s.Edge y x → s.Recorded x

/-- I2: the count that the checking build verifies. -/
theorem arrived_le_count (s : Snapshot) (h : s.WellCounted) (y : Cell) (hy : y ∈ s.cells) :
    s.arrived y ≤ s.count y := by
  rw [h.balanced y hy]
  refine Nat.le_trans (total_le _ _ _ fun x _ => ?_) (Nat.le_add_right _ _)
  split
  · exact Nat.le_refl _
  · exact Nat.zero_le _

theorem recorded_cell (s : Snapshot) (h : s.WellCounted) {y : Cell} (hy : s.Recorded y) :
    y ∈ s.cells := by
  obtain ⟨c, hc, hr⟩ := hy
  cases hr with
  | refl => exact h.candidate_cells _ hc
  | tail _ he => exact (h.edge_cells _ _ he).2

open Classical in
/-- A reference from outside the recorded cells makes the count larger than the edges. -/
theorem outside_reference_is_live (s : Snapshot) (h : s.WellCounted) (y : Cell)
    (hy : s.Recorded y)
    (hout : 0 < s.extern y ∨ ∃ x, s.Edge x y ∧ ¬ s.Recorded x) : s.Live y := by
  refine .root hy (.inl ?_)
  rw [h.balanced y (s.recorded_cell h hy)]
  have hle : ∀ x, x ∈ s.cells → (fun x => if s.Recorded x then s.edge x y else 0) x ≤ s.edge x y := by
    intro x _
    show (if s.Recorded x then s.edge x y else 0) ≤ _
    split
    · exact Nat.le_refl _
    · exact Nat.zero_le _
  cases hout with
  | inl he =>
    exact Nat.lt_of_le_of_lt (total_le _ _ (fun x => s.edge x y) hle)
      (Nat.lt_add_of_pos_right he)
  | inr hx =>
    obtain ⟨x, hxy, hnr⟩ := hx
    refine Nat.lt_of_lt_of_le
      (total_lt _ _ (fun x => s.edge x y) hle x (h.edge_cells _ _ hxy).1 ?_) (Nat.le_add_right _ _)
    show (if s.Recorded x then s.edge x y else 0) < _
    rw [if_neg hnr]
    exact hxy

theorem reachable_from_root_is_live (s : Snapshot) (h : s.WellCounted) (r y : Cell)
    (hr : s.Root r) (hry : Reach s.Edge r y) (hy : s.Recorded y) : s.Live y := by
  induction hry with
  | refl =>
    cases hr.2 with
    | inl he => exact s.outside_reference_is_live h _ hy (.inl he)
    | inr hb => exact .root hy (.inr hb)
  | @tail a b _ hab ih =>
    by_cases ha : s.Recorded a
    · exact .step (ih ha) hab
    · exact s.outside_reference_is_live h _ hy (.inr ⟨a, hab, ha⟩)

/-- Soundness: no value that the program uses later is freed. -/
theorem freed_is_unused (s : Snapshot) (h : s.WellCounted) (used : Cell → Prop)
    (hs : s.SafeStart used) (y : Cell) (hy : s.Freed y) : ¬ used y := by
  intro hu
  obtain ⟨r, hr, hry⟩ := hs y hu
  exact hy.2 (s.reachable_from_root_is_live h r y hr hry hy.1)

/-- No cell that stays points to a freed cell. -/
theorem freed_is_closed (s : Snapshot) (h : s.WellCounted) (x y : Cell)
    (hxy : s.Edge x y) (hy : s.Freed y) : s.Freed x := by
  refine ⟨Classical.byContradiction fun hx => ?_, fun hl => hy.2 (.step hl hxy)⟩
  exact hy.2 (s.outside_reference_is_live h y hy.1 (.inr ⟨x, hxy, hx⟩))

theorem garbage_back (s : Snapshot) (h : s.WellCounted) {x y : Cell} (hy : s.Garbage y)
    (hxy : s.Edge x y) : s.Garbage x :=
  ⟨(h.edge_cells _ _ hxy).1, fun r hr hrx => hy.2 r hr (.tail hrx hxy)⟩

theorem garbage_extern (s : Snapshot) {y : Cell} (hy : s.Garbage y) : s.extern y = 0 :=
  Nat.eq_zero_of_not_pos fun he => hy.2 y ⟨hy.1, .inl he⟩ (.refl y)

theorem garbage_is_recorded (s : Snapshot) (h : s.WellCounted) (hc : s.CyclesCovered)
    (hpos : ∀ y, y ∈ s.cells → ¬ s.candidate y → 0 < s.count y)
    (y : Cell) (hy : s.Garbage y) : s.Recorded y := by
  refine Classical.byContradiction fun hnr => ?_
  have hback : ∀ y, (s.Garbage y ∧ ¬ s.Recorded y) →
      ∃ x, (s.Garbage x ∧ ¬ s.Recorded x) ∧ s.Edge x y := by
    intro y ⟨hg, hn⟩
    have hp := hpos y hg.1 fun hcy => hn ⟨y, hcy, .refl y⟩
    rw [h.balanced y hg.1, s.garbage_extern hg, Nat.add_zero, ← total_zero s.cells] at hp
    obtain ⟨x, _, hxy⟩ := exists_of_total_lt _ _ _ hp
    refine ⟨x, ⟨s.garbage_back h hg hxy, fun hrx => hn ?_⟩, hxy⟩
    obtain ⟨c, hcc, hcx⟩ := hrx
    exact ⟨c, hcc, .tail hcx hxy⟩
  cases back_forever_has_cycle s.Edge _ hback s.cells y ⟨hy, hnr⟩ with
  | inl hcyc =>
    obtain ⟨a, b, ha, hab, hba⟩ := hcyc
    exact ha.2 (hc a b hab hba)
  | inr hz =>
    obtain ⟨z, hz, hzc, _⟩ := hz
    exact hzc hz.1.1

open Classical in
/-- Completeness: one collection frees all the garbage. -/
theorem garbage_is_freed (s : Snapshot) (h : s.WellCounted) (hc : s.CyclesCovered)
    (hpos : ∀ y, y ∈ s.cells → ¬ s.candidate y → 0 < s.count y)
    (y : Cell) (hy : s.Garbage y) : s.Freed y := by
  refine ⟨s.garbage_is_recorded h hc hpos y hy, fun hl => ?_⟩
  induction hl with
  | @root y _ hroot =>
    cases hroot with
    | inr hb => exact hy.2 y ⟨hy.1, .inr hb⟩ (.refl y)
    | inl hlt =>
      rw [h.balanced y hy.1, s.garbage_extern hy, Nat.add_zero] at hlt
      obtain ⟨x, _, hx⟩ := exists_of_total_lt _ _ _ hlt
      have hx : (if s.Recorded x then s.edge x y else 0) < s.edge x y := hx
      by_cases hr : s.Recorded x
      · rw [if_pos hr] at hx; exact Nat.lt_irrefl _ hx
      · rw [if_neg hr] at hx
        exact hr (s.garbage_is_recorded h hc hpos x (s.garbage_back h hy hx))
  | step _ hxy ih => exact ih (s.garbage_back h hy hxy)

end Snapshot

/-- The shape of the heap while the program runs. A stable edge never changes while its source
    exists: a field of a constructor, a capture of a closure, or the result of a thunk. -/
structure Heap where
  edge : Cell → Cell → Prop
  stable : Cell → Cell → Prop
  candidate : Cell → Prop
  stable_edge : ∀ x y, stable x y → edge x y

namespace Heap

/-- A closed walk, as the list of its cells. -/
def Walk (e : Cell → Cell → Prop) : Cell → List Cell → Cell → Prop
  | x, [], y => e x y
  | x, z :: zs, y => e x z ∧ Walk e z zs y

/-- `e` between the cells of `S`. -/
def Within (e : Cell → Cell → Prop) (S : Cell → Prop) (a b : Cell) : Prop := e a b ∧ S a ∧ S b

theorem mem_snoc {b v : Cell} : ∀ {zs : List Cell}, v ∈ zs ++ [b] → v ∈ zs ∨ v = b
  | [], h => by
    cases h with
    | head => exact .inr rfl
    | tail _ h => cases h
  | _ :: _, h => by
    cases h with
    | head => exact .inl (.head _)
    | tail _ h => exact (mem_snoc h).imp (.tail _) id

theorem walk_append {e : Cell → Cell → Prop} {b c : Cell} (hbc : e b c) :
    ∀ (zs : List Cell) (a : Cell), Walk e a zs b → Walk e a (zs ++ [b]) c
  | [], _, h => ⟨h, hbc⟩
  | z :: zs, _, h => ⟨h.1, walk_append hbc zs z h.2⟩

theorem walk_mono {e e' : Cell → Cell → Prop} {y : Cell} :
    ∀ (zs : List Cell) (x : Cell), (∀ a b, a ∈ x :: zs → e a b → e' a b) →
      Walk e x zs y → Walk e' x zs y
  | [], x, hm, h => hm x y (.head _) h
  | z :: zs, x, hm, h =>
    ⟨hm x z (.head _) h.1, walk_mono zs z (fun a b ha => hm a b (.tail _ ha)) h.2⟩

/-- Around a cell of a walk. -/
theorem walk_split {e : Cell → Cell → Prop} {S : Cell → Prop} {y v : Cell} (hy : S y) :
    ∀ (zs : List Cell) (x : Cell), (∀ a, a ∈ x :: zs → S a) → Walk e x zs y → v ∈ x :: zs →
      Reach (Within e S) x v ∧ ∃ b, S b ∧ e v b ∧ Reach (Within e S) b y
  | [], x, _, h, hv => by
    cases hv with
    | head => exact ⟨.refl _, y, hy, h, .refl _⟩
    | tail _ hv => cases hv
  | z :: zs, x, hS, h, hv => by
    have hS' : ∀ a, a ∈ z :: zs → S a := fun a ha => hS a (.tail _ ha)
    have hz : S z := hS' z (.head _)
    cases hv with
    | head =>
      obtain ⟨_, b, hb, hzb, hby⟩ := walk_split (v := z) hy zs z hS' h.2 (.head _)
      exact ⟨.refl _, z, hz, h.1, .head ⟨hzb, hz, hb⟩ hby⟩
    | tail _ hv =>
      obtain ⟨hzv, hb⟩ := walk_split hy zs z hS' h.2 hv
      exact ⟨.head ⟨h.1, hS x (.head _), hz⟩ hzv, hb⟩

/-- An edge and a path make a walk. -/
theorem walk_of_reach {e : Cell → Cell → Prop} {S : Cell → Prop} {x y z : Cell} (hxy : e x y)
    (h : Reach (Within e S) y z) : ∃ zs, Walk e x zs z ∧ ∀ v, v ∈ zs → S v := by
  induction h with
  | refl => exact ⟨[], hxy, fun _ h => nomatch h⟩
  | @tail b c _ hbc ih =>
    obtain ⟨zs, hw, hS⟩ := ih
    refine ⟨zs ++ [b], walk_append hbc.1 zs x hw, fun v hv => ?_⟩
    cases mem_snoc hv with
    | inl hv => exact hS v hv
    | inr hv => rw [hv]; exact hbc.2.1

/-- A cell of a closed walk has an edge that enters it. -/
theorem closed_walk_enters {e : Cell → Cell → Prop} {x v : Cell} {zs : List Cell}
    (hw : Walk e x zs x) (hv : v ∈ x :: zs) : ∃ a, e a v := by
  obtain ⟨hxv, b, _, hvb, hbx⟩ :=
    walk_split (S := fun _ => True) trivial zs x (fun _ _ => trivial) hw hv
  have hr : Reach (Within e fun _ => True) b v := hbx.trans hxv
  cases hr with
  | refl => exact ⟨_, hvb⟩
  | tail _ h => exact ⟨_, h.1⟩

/-- Every cycle has a cell that a candidate reaches over stable edges. This is stronger than
    `CyclesCovered`, and evaluation keeps it. -/
def Covered (h : Heap) : Prop :=
  ∀ x zs, Walk h.edge x zs x →
    ∃ u, u ∈ x :: zs ∧ ∃ c, h.candidate c ∧ Reach h.stable c u

/-- The values that the evaluation of the thunk `x` can hold: its captures, what they reach over
    stable edges, and new cells made of such values. -/
inductive Held (h : Heap) (x : Cell) : Cell → Prop
  | capture {y : Cell} : h.edge x y → Held h x y
  | field {y z : Cell} : Held h x y → h.stable y z → Held h x z
  | make {n : Cell} : n ≠ x → (∀ z, h.edge n z → Held h x z) → Held h x n

/-- `h'` is `h` with the fields of `x` replaced by the one edge to `y`. -/
def Updates (h h' : Heap) (x y : Cell) : Prop :=
  (∀ a b, h'.edge a b ↔ (a ≠ x ∧ h.edge a b) ∨ (a = x ∧ b = y)) ∧
  (∀ a b, a ≠ x → (h'.stable a b ↔ h.stable a b)) ∧
  (∀ c, h'.candidate c ↔ h.candidate c)

/-- A new cell points only to older cells, and nothing points to it. -/
theorem make_keeps_covered (h h' : Heap) (n : Cell) (hc : h.Covered)
    (hnew : ∀ a, ¬ h'.edge a n)
    (hold : ∀ a b, a ≠ n → (h'.edge a b ↔ h.edge a b) ∧ (h'.stable a b ↔ h.stable a b))
    (hcand : ∀ c, h.candidate c → c ≠ n ∧ h'.candidate c) : h'.Covered := by
  intro x zs hw
  have hne : ∀ a, a ∈ x :: zs → a ≠ n := by
    intro a ha han
    obtain ⟨b, hb⟩ := closed_walk_enters hw ha
    exact hnew b (han ▸ hb)
  have hw' : Walk h.edge x zs x :=
    walk_mono zs x (fun a b ha hab => (hold a b (hne a ha)).1.mp hab) hw
  obtain ⟨u, hu, c, hcc, hcu⟩ := hc x zs hw'
  refine ⟨u, hu, c, (hcand c hcc).2, ?_⟩
  have key : u ≠ n ∧ Reach h'.stable c u := by
    clear hu
    induction hcu with
    | refl => exact ⟨(hcand _ hcc).1, .refl _⟩
    | @tail a b _ hab ih =>
      refine ⟨fun hbn => ?_, .tail ih.2 ((hold a b ih.1).2.mpr hab)⟩
      exact hnew a (hbn ▸ (hold a b ih.1).1.mpr (h.stable_edge a b hab))
  exact key.2

/-- `StoreField` writes only to a candidate. -/
theorem patch_keeps_covered (h h' : Heap) (c : Cell) (hc : h.Covered) (hcc : h.candidate c)
    (hsame : ∀ a b, a ≠ c → (h'.edge a b ↔ h.edge a b))
    (hstable : ∀ a b, h.stable a b → h'.stable a b)
    (hcand : ∀ d, h.candidate d → h'.candidate d) : h'.Covered := by
  intro x zs hw
  by_cases hmem : c ∈ x :: zs
  · exact ⟨c, hmem, c, hcand c hcc, .refl c⟩
  · have hw' : Walk h.edge x zs x :=
      walk_mono zs x (fun a b ha hab => (hsame a b fun hac => hmem (hac ▸ ha)).mp hab) hw
    obtain ⟨u, hu, d, hd, hdu⟩ := hc x zs hw'
    exact ⟨u, hu, d, hcand d hd, hdu.mono hstable⟩

/-- When the evaluation of `x` holds `y`, and `y` reaches `x`, a candidate covers a cell on the
    way. -/
theorem held_is_covered (h : Heap) (hc : h.Covered) {x y : Cell} (hy : Held h x y) :
    ∀ S : Cell → Prop, S x → S y → Reach (Within h.edge S) y x →
      ∃ u, S u ∧ ∃ c, h.candidate c ∧ Reach h.stable c u := by
  induction hy with
  | capture hxy =>
    intro S hx _ hr
    obtain ⟨zs, hw, hS⟩ := walk_of_reach hxy hr
    obtain ⟨u, hu, hcu⟩ := hc x zs hw
    refine ⟨u, ?_, hcu⟩
    cases hu with
    | head => exact hx
    | tail _ hu => exact hS u hu
  | @field y z _ hyz ih =>
    intro S hx hz hr
    have hr' : Reach (Within h.edge fun v => S v ∨ v = y) z x :=
      hr.mono fun a b hab => ⟨hab.1, Or.inl hab.2.1, Or.inl hab.2.2⟩
    obtain ⟨u, hu, c, hcc, hcu⟩ := ih (fun v => S v ∨ v = y) (Or.inl hx) (Or.inr rfl)
      (.head ⟨h.stable_edge _ _ hyz, Or.inr rfl, Or.inl hz⟩ hr')
    cases hu with
    | inl hu => exact ⟨u, hu, c, hcc, hcu⟩
    | inr hu => subst hu; exact ⟨z, hz, c, hcc, .tail hcu hyz⟩
  | make hne _ ih =>
    intro S hx _ hr
    cases hr.cases_head with
    | inl h => exact absurd h hne
    | inr h =>
      obtain ⟨z, hnz, hzx⟩ := h
      exact ih z hnz.1 S hx hnz.2.2 hzx

/-- The result of a thunk. -/
theorem update_keeps_covered (h h' : Heap) (x y : Cell) (hc : h.Covered)
    (hthunk : ∀ b, ¬ h.stable x b) (hy : Held h x y) (hu : Updates h h' x y) :
    h'.Covered := by
  obtain ⟨hedge, hstable, hcand⟩ := hu
  intro w zs hw
  suffices hs : ∃ u, u ∈ w :: zs ∧ ∃ c, h.candidate c ∧ Reach h.stable c u by
    obtain ⟨u, hu, c, hcc, hcu⟩ := hs
    refine ⟨u, hu, c, (hcand c).mpr hcc, hcu.mono fun a b hab => ?_⟩
    exact (hstable a b fun hax => hthunk b (hax ▸ hab)).mpr hab
  have hother : ∀ a b, a ≠ x → h'.edge a b → h.edge a b := by
    intro a b hax hab
    cases (hedge a b).mp hab with
    | inl h => exact h.2
    | inr h => exact absurd h.1 hax
  by_cases hmem : x ∈ w :: zs
  · obtain ⟨hwx, b, hb, hxb, hbw⟩ :=
      walk_split (S := fun v => v ∈ w :: zs) (List.Mem.head _) zs w (fun _ ha => ha) hw hmem
    have hby : b = y := by
      cases (hedge x b).mp hxb with
      | inl h => exact absurd rfl h.1
      | inr h => exact h.2
    subst hby
    have cut : ∀ v, Reach (Within h'.edge fun v => v ∈ w :: zs) b v →
        Reach (Within h.edge fun v => v ∈ w :: zs) b x ∨
          Reach (Within h.edge fun v => v ∈ w :: zs) b v := by
      intro v hv
      induction hv with
      | refl => exact .inr (.refl _)
      | @tail p q _ hpq ih =>
        cases ih with
        | inl h => exact .inl h
        | inr h =>
          by_cases hpx : p = x
          · exact .inl (hpx ▸ h)
          · exact .inr (.tail h ⟨hother p q hpx hpq.1, hpq.2⟩)
    have hbx : Reach (Within h.edge fun v => v ∈ w :: zs) b x :=
      (cut x (hbw.trans hwx)).elim id id
    exact held_is_covered h hc hy _ hmem hb hbx
  · exact hc w zs
      (walk_mono zs w (fun a b ha hab => hother a b (fun hax => hmem (hax ▸ ha)) hab) hw)

/-- An edge that does not enter a candidate. -/
def Plain (h : Heap) (a b : Cell) : Prop := h.edge a b ∧ ¬ h.candidate b

/-- A collection frees the backward closed set `dead`. A live cell that a dead cell points to
    becomes a candidate when it reaches a cycle that has no candidate. -/
theorem collect_keeps_covered (h h' : Heap) (dead : Cell → Prop) (hc : h.Covered)
    (hedge : ∀ a b, h'.edge a b ↔ h.edge a b ∧ ¬ dead a)
    (hstable : ∀ a b, h'.stable a b ↔ h.stable a b ∧ ¬ dead a)
    (hkeep : ∀ c, h.candidate c → ¬ dead c → h'.candidate c)
    (hpromote : ∀ a t, dead a → ¬ dead t → h.stable a t → ¬ h.candidate t →
      (∃ u v, Reach h.Plain t u ∧ h.Plain u v ∧ Reach h.Plain v u) → h'.candidate t) :
    h'.Covered := by
  intro x zs hw
  have hlive : ∀ a, a ∈ x :: zs → ¬ dead a := by
    intro a ha
    obtain ⟨_, b, _, hab, _⟩ :=
      walk_split (S := fun _ => True) trivial zs x (fun _ _ => trivial) hw ha
    exact ((hedge a b).mp hab).2
  by_cases hon : ∃ d, d ∈ x :: zs ∧ h.candidate d
  · obtain ⟨d, hd, hdc⟩ := hon
    exact ⟨d, hd, d, hkeep d hdc (hlive d hd), .refl d⟩
  have hw' : Walk h.edge x zs x :=
    walk_mono zs x (fun a b _ hab => ((hedge a b).mp hab).1) hw
  obtain ⟨u, hu, c, hcc, hcu⟩ := hc x zs hw'
  refine ⟨u, hu, ?_⟩
  -- The last candidate on the way that stays, or the last step out of the dead cells.
  have key : ∀ v, Reach h.stable c v → ¬ dead v →
      (∃ d, h.candidate d ∧ ¬ dead d ∧ Reach h'.stable d v) ∨
      ∃ a t, dead a ∧ ¬ dead t ∧ h.stable a t ∧ ¬ h.candidate t ∧
        Reach h.Plain t v ∧ Reach h'.stable t v := by
    intro v hv
    induction hv with
    | refl => exact fun hd => .inl ⟨c, hcc, hd, .refl c⟩
    | @tail b v _ hbv ih =>
      intro hd
      by_cases hvc : h.candidate v
      · exact .inl ⟨v, hvc, hd, .refl v⟩
      by_cases hb : dead b
      · exact .inr ⟨b, v, hb, hd, hbv, hvc, .refl v, .refl v⟩
      have hbv' : h'.stable b v := (hstable b v).mpr ⟨hbv, hb⟩
      cases ih hb with
      | inl h =>
        obtain ⟨d, h₁, h₂, h₃⟩ := h
        exact .inl ⟨d, h₁, h₂, .tail h₃ hbv'⟩
      | inr hh =>
        obtain ⟨a, t, h₁, h₂, h₃, h₄, h₅, h₆⟩ := hh
        exact .inr ⟨a, t, h₁, h₂, h₃, h₄, .tail h₅ ⟨h.stable_edge _ _ hbv, hvc⟩, .tail h₆ hbv'⟩
  cases key u hcu (hlive u hu) with
  | inl hh =>
    obtain ⟨d, h₁, h₂, h₃⟩ := hh
    exact ⟨d, hkeep d h₁ h₂, h₃⟩
  | inr hh =>
    obtain ⟨a, t, h₁, h₂, h₃, h₄, h₅, h₆⟩ := hh
    refine ⟨t, hpromote a t h₁ h₂ h₃ h₄ ?_, h₆⟩
    obtain ⟨hxu, b, hb, hub, hbx⟩ :=
      walk_split (S := fun v => v ∈ x :: zs) (List.Mem.head _) zs x (fun _ ha => ha) hw' hu
    refine ⟨u, b, h₅, ⟨hub, fun hbc => hon ⟨b, hb, hbc⟩⟩, ?_⟩
    exact (hbx.trans hxu).mono fun p q hpq => ⟨hpq.1, fun hqc => hon ⟨q, hpq.2.2, hqc⟩⟩

/-- The strong form gives what completeness needs. The collector does not read the captures of a
    thunk under evaluation, and those edges are not stable. -/
theorem covered_gives_cycles_covered (s : Snapshot) (h : Heap) (hc : h.Covered)
    (he : ∀ x y, s.Edge x y → h.edge x y) (hstable : ∀ x y, h.stable x y → s.Edge x y)
    (hcand : ∀ c, h.candidate c ↔ s.candidate c) :
    s.CyclesCovered := by
  intro x y hxy hyx
  obtain ⟨zs, hw, _⟩ := walk_of_reach (S := fun _ => True) hxy
    (hyx.mono fun _ _ h => ⟨h, trivial, trivial⟩)
  obtain ⟨u, hu, c, hcc, hcu⟩ := hc x zs (walk_mono zs x (fun a b _ => he a b) hw)
  obtain ⟨_, b, _, hub, hbx⟩ :=
    walk_split (S := fun _ => True) trivial zs x (fun _ _ => trivial) hw hu
  exact ⟨c, (hcand c).mp hcc,
    (hcu.mono hstable).trans (.head hub (hbx.mono fun _ _ h => h.1))⟩

end Heap

end Mimoid.CycleCollection
