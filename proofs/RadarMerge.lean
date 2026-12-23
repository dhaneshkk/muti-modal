/-!
# Radar merge (vg360-radar `fuse.rs`, `tlv.rs`)

Checked with the Lean kernel, core tactics only (no Mathlib).

* `fate` is `vg360_radar::fuse::fate`, the only place where a person who is not being seen can leave the
  list. `unwatched_stays`: while no working radar covers the last position, nobody is removed, whatever else
  is true, so a dead radar never empties the room. `removed_only`: a removal means a door, or expiry.
* `walk` is the loop of `vg360_radar::tlv::decode`: `walk_in_bounds` shows every payload it accepts lies
  inside the packet.

* `entry` is `vg360_radar::door::entry`: `named_only` shows a badge's name is given only to one person, alone,
  watched by the camera, with one badge.
* `Who` is `vg360_radar::fuse::Who`, the names a track may have. `mix_sound`: after two people may have
  swapped, whoever each now is, is still among their candidates. `rule_out_sound`: confirming one person never
  strikes out another's true name. `sure_right`: a single remaining candidate is the right one. All three
  assume that the names given were right and that every possible swap was noticed.

These are properties of the bookkeeping. They say nothing about how well a radar sees people.
-/

inductive Fate where
  | keep | exit | expire | lost
deriving DecidableEq, Repr

def fate (lost expired wasActive covered atDoor : Bool) : Fate :=
  if !lost then .keep
  else if wasActive && covered && atDoor then .exit
  else if expired && covered then .expire
  else .lost

def removed (f : Fate) : Prop := f = .exit ∨ f = .expire

theorem unwatched_stays (l e w d : Bool) : ¬ removed (fate l e w false d) := by
  revert l e w d; unfold removed; decide

theorem removed_only (l e w c d : Bool) (h : removed (fate l e w c d)) :
    l = true ∧ c = true ∧ ((w = true ∧ d = true) ∨ e = true) := by
  revert l e w c d; unfold removed; decide

/-- Someone lost away from a door stays on the list until expiry. -/
theorem inside_stays (l w c : Bool) : ¬ removed (fate l false w c false) := by
  revert l w c; unfold removed; decide

/-- Walk TLVs with the given payload lengths from `pos` in a packet of `len` bytes; the payload ranges. -/
def walk (len : Nat) : Nat → List Nat → Option (List (Nat × Nat))
  | _, [] => some []
  | pos, n :: ns =>
    if pos + 8 + n ≤ len then
      (walk len (pos + 8 + n) ns).map ((pos + 8, pos + 8 + n) :: ·)
    else none

theorem walk_in_bounds (len : Nat) (ns : List Nat) :
    ∀ pos out, walk len pos ns = some out → ∀ r ∈ out, pos + 8 ≤ r.1 ∧ r.1 ≤ r.2 ∧ r.2 ≤ len := by
  induction ns with
  | nil => intro pos out h r hr; simp [walk] at h; subst h; simp at hr
  | cons n ns ih =>
    intro pos out h r hr
    simp only [walk] at h
    split at h
    · rename_i hle
      simp only [Option.map_eq_some_iff] at h
      obtain ⟨rest, hw, rfl⟩ := h
      rcases List.mem_cons.mp hr with rfl | hr
      · simp only; omega
      · have := ih _ rest hw r hr
        omega
    · simp at h

inductive Entry where
  | named | seen | unsure
deriving DecidableEq, Repr

def entry (watched : Bool) (cameras radars badges : Nat) : Entry :=
  if watched = true ∧ cameras = 1 ∧ radars = 1 then
    if badges = 1 then .named else .seen
  else .unsure

theorem named_only (w : Bool) (c r b : Nat) (h : entry w c r b = .named) :
    w = true ∧ c = 1 ∧ r = 1 ∧ b = 1 := by
  unfold entry at h
  split at h
  · split at h
    · rename_i h1 h2; exact ⟨h1.1, h1.2.1, h1.2.2, h2⟩
    · simp at h
  · simp at h

/-- Candidate names (as numbers), and whether it may be somebody else. -/
structure Who where
  names : List Nat
  other : Bool

/-- The person called `p` is among the candidates. -/
def Who.holds (w : Who) (p : Nat) : Prop := p ∈ w.names ∨ w.other = true

def Who.mix (a b : Who) : Who := ⟨a.names ++ b.names, a.other || b.other⟩

/-- Somebody else is confirmed as `n`; a track left without candidates is somebody else. -/
def Who.ruleOut (w : Who) (n : Nat) : Who :=
  let left := w.names.filter (· ≠ n)
  ⟨left, w.other || left.isEmpty⟩

theorem mix_sound (a b : Who) (p q : Nat) (ha : a.holds p) (hb : b.holds q) :
    (a.mix b).holds p ∧ (a.mix b).holds q := by
  simp only [Who.holds, Who.mix, List.mem_append, Bool.or_eq_true] at *
  constructor
  · rcases ha with h | h
    · exact .inl (.inl h)
    · exact .inr (.inl h)
  · rcases hb with h | h
    · exact .inl (.inr h)
    · exact .inr (.inr h)

theorem rule_out_sound (w : Who) (p n : Nat) (hp : w.holds p) (hne : p ≠ n) : (w.ruleOut n).holds p := by
  simp only [Who.holds, Who.ruleOut, List.mem_filter, Bool.or_eq_true] at *
  rcases hp with h | h
  · exact .inl ⟨h, by simpa using hne⟩
  · exact .inr (.inl h)

theorem sure_right (w : Who) (n p : Nat) (h1 : w.names = [n]) (h2 : w.other = false) (hp : w.holds p) : p = n := by
  simp only [Who.holds, h1, h2, List.mem_singleton] at hp
  simpa using hp
