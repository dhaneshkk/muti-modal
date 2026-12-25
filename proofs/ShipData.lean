/-
  Ship data over video: which reading a frame shows, and what the NMEA checksum catches. Core Lean 4 only (no
  Mathlib), checked on v4.31.0.

  `shown` is vg360-nmea's `hub::pick`: arrivals newest first, in microseconds; `at` is the frame's time. The Rust
  function is compared with this definition on every small case in `hub::tests::matches_the_lean_model`.

  Proved:
  * shown_sound            - a shown reading was received, had arrived by the frame's time, and is not too old
  * shown_newest           - no other reading that had arrived by then is newer
  * stale_is_no_data       - when every reading that had arrived is too old, nothing is shown (NO DATA)
  * single_change_detected - changing any one character between `$` and `*` changes the checksum
-/
namespace VG360.ShipData

def shown (maxAge at_ : Nat) : List Nat → Option Nat
  | [] => none
  | t :: rest => if t ≤ at_ then (if at_ - t ≤ maxAge then some t else none) else shown maxAge at_ rest

theorem shown_sound (maxAge at_ : Nat) (l : List Nat) (t : Nat) (h : shown maxAge at_ l = some t) :
    t ∈ l ∧ t ≤ at_ ∧ at_ - t ≤ maxAge := by
  induction l with
  | nil => simp [shown] at h
  | cons a rest ih =>
    unfold shown at h
    split at h
    · split at h
      · cases h; exact ⟨by simp, by assumption, by assumption⟩
      · cases h
    · obtain ⟨m, r⟩ := ih h
      exact ⟨List.mem_cons_of_mem _ m, r⟩

theorem shown_newest (maxAge at_ : Nat) (l : List Nat) (sorted : l.Pairwise (· ≥ ·)) (t : Nat)
    (h : shown maxAge at_ l = some t) : ∀ u ∈ l, u ≤ at_ → u ≤ t := by
  induction l with
  | nil => simp [shown] at h
  | cons a rest ih =>
    rw [List.pairwise_cons] at sorted
    unfold shown at h
    intro u hu hle
    split at h
    · split at h
      · cases h
        rcases List.mem_cons.mp hu with rfl | hr
        · exact Nat.le_refl _
        · exact sorted.1 u hr
      · cases h
    · rename_i hn
      rcases List.mem_cons.mp hu with rfl | hr
      · exact absurd hle hn
      · exact ih sorted.2 h u hr hle

theorem stale_is_no_data (maxAge at_ : Nat) (l : List Nat) (old : ∀ t ∈ l, t ≤ at_ → maxAge < at_ - t) :
    shown maxAge at_ l = none := by
  cases h : shown maxAge at_ l with
  | none => rfl
  | some t =>
    obtain ⟨m, le, fresh⟩ := shown_sound maxAge at_ l t h
    exact absurd fresh (Nat.not_le.mpr (old t m le))

def checksum (l : List (BitVec 8)) : BitVec 8 := l.foldl (· ^^^ ·) 0

theorem foldl_xor (l : List (BitVec 8)) (a : BitVec 8) : l.foldl (· ^^^ ·) a = a ^^^ checksum l := by
  induction l generalizing a with
  | nil => simp [checksum]
  | cons x xs ih =>
    have h1 := ih (a ^^^ x)
    have h2 := ih (0 ^^^ x)
    simp only [checksum, List.foldl_cons] at *
    rw [h1, h2]; simp [BitVec.xor_assoc]

theorem checksum_split (p s : List (BitVec 8)) (a : BitVec 8) :
    checksum (p ++ a :: s) = (checksum p ^^^ a) ^^^ checksum s := by
  have h := foldl_xor s (checksum p ^^^ a)
  simpa [checksum, List.foldl_append] using h

theorem single_change_detected (p s : List (BitVec 8)) (a b : BitVec 8) (h : a ≠ b) :
    checksum (p ++ a :: s) ≠ checksum (p ++ b :: s) := by
  rw [checksum_split, checksum_split]
  intro e
  have undo : ∀ x, checksum p ^^^ (((checksum p ^^^ x) ^^^ checksum s) ^^^ checksum s) = x := by
    intro x
    rw [BitVec.xor_assoc (checksum p ^^^ x), BitVec.xor_self, BitVec.xor_zero, ← BitVec.xor_assoc, BitVec.xor_self,
      BitVec.zero_xor]
  exact h (by rw [← undo a, ← undo b, e])

end VG360.ShipData

#print axioms VG360.ShipData.shown_newest
#print axioms VG360.ShipData.stale_is_no_data
#print axioms VG360.ShipData.single_change_detected
