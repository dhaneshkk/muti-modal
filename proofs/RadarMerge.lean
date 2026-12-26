/-!
# Radar merge (vg360-radar `fuse.rs`, `tlv.rs`)

Checked with the Lean kernel, core tactics only (no Mathlib).

* `fate` is `vg360_radar::fuse::fate`, the only place where a person who is not being seen can leave the
  list. `unwatched_stays`: while no working radar covers the last position, nobody is removed, whatever else
  is true, so a dead radar never empties the room. `removed_only`: a removal means a door, or expiry.
* `walk` is the loop of `vg360_radar::tlv::decode`: `walk_in_bounds` shows every payload it accepts lies
  inside the packet.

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
