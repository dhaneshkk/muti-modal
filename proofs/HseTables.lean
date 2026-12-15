-- AUTO-GENERATED from the Python tables in the notebook cell. Do not edit.
-- Core Lean 4 only (no Mathlib). Checks: table ranges, final-score bounds,
-- NIOSH FM monotonicity (justifies rounding frequency UP), COSHH monotonicity.
set_option maxRecDepth 100000
set_option maxHeartbeats 4000000

def g1 (t : List Nat) (i : Nat) : Nat := t.getD i 0
def g2 (t : List (List Nat)) (i j : Nat) : Nat := g1 (t.getD i []) j
def g3 (t : List (List (List Nat))) (i j k : Nat) : Nat := g2 (t.getD i []) j k
def g4 (t : List (List (List (List Nat)))) (i j k l : Nat) : Nat := g3 (t.getD i []) j k l

def rebaA : List (List (List Nat)) :=
  [[[1, 2, 3, 4], [2, 3, 4, 5], [2, 4, 5, 6], [3, 5, 6, 7], [4, 6, 7, 8]], [[1, 2, 3, 4], [3, 4, 5, 6], [4, 5, 6, 7], [5, 6, 7, 8], [6, 7, 8, 9]], [[3, 3, 5, 6], [4, 5, 6, 7], [5, 6, 7, 8], [6, 7, 8, 9], [7, 8, 9, 9]]]

def rebaB : List (List (List Nat)) :=
  [[[1, 2, 2], [1, 2, 3], [3, 4, 5], [4, 5, 5], [6, 7, 8], [7, 8, 8]], [[1, 2, 3], [2, 3, 4], [4, 5, 5], [5, 6, 7], [7, 8, 8], [8, 9, 9]]]

def rebaC : List (List Nat) :=
  [[1, 1, 1, 2, 3, 3, 4, 5, 6, 7, 7, 7], [1, 2, 2, 3, 4, 4, 5, 6, 6, 7, 7, 8], [2, 3, 3, 3, 4, 5, 6, 7, 7, 8, 8, 8], [3, 4, 4, 4, 5, 6, 7, 8, 8, 9, 9, 9], [4, 4, 4, 5, 6, 7, 8, 8, 9, 9, 9, 9], [6, 6, 6, 7, 8, 8, 9, 9, 10, 10, 10, 10], [7, 7, 7, 8, 9, 9, 9, 10, 10, 11, 11, 11], [8, 8, 8, 9, 10, 10, 10, 10, 10, 11, 11, 11], [9, 9, 9, 10, 10, 10, 11, 11, 11, 12, 12, 12], [10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 12], [11, 11, 11, 11, 12, 12, 12, 12, 12, 12, 12, 12], [12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12]]

def rulaA : List (List (List (List Nat))) :=
  [[[[1, 2], [2, 2], [2, 3], [3, 3]], [[2, 2], [2, 2], [3, 3], [3, 3]], [[2, 3], [3, 3], [3, 3], [4, 4]]], [[[2, 3], [3, 3], [3, 3], [4, 4]], [[3, 3], [3, 3], [3, 4], [4, 4]], [[3, 4], [4, 4], [4, 4], [5, 5]]], [[[3, 3], [4, 4], [4, 4], [5, 5]], [[3, 4], [4, 4], [4, 4], [5, 5]], [[4, 4], [4, 4], [4, 5], [5, 5]]], [[[4, 4], [4, 4], [4, 5], [5, 5]], [[4, 4], [4, 4], [4, 5], [5, 5]], [[4, 4], [4, 5], [5, 5], [6, 6]]], [[[5, 5], [5, 5], [5, 6], [6, 7]], [[5, 6], [6, 6], [6, 7], [7, 7]], [[6, 6], [6, 7], [7, 7], [7, 8]]], [[[7, 7], [7, 7], [7, 8], [8, 9]], [[8, 8], [8, 8], [8, 9], [9, 9]], [[9, 9], [9, 9], [9, 9], [9, 9]]]]

def rulaB : List (List (List Nat)) :=
  [[[1, 3], [2, 3], [3, 4], [5, 5], [6, 6], [7, 7]], [[2, 3], [2, 3], [4, 5], [5, 5], [6, 7], [7, 7]], [[3, 3], [3, 4], [4, 5], [5, 6], [6, 7], [7, 7]], [[5, 5], [5, 6], [6, 7], [7, 7], [7, 7], [8, 8]], [[7, 7], [7, 7], [7, 8], [8, 8], [8, 8], [8, 8]], [[8, 8], [8, 8], [8, 8], [8, 9], [9, 9], [9, 9]]]

def rulaC : List (List Nat) :=
  [[1, 2, 3, 3, 4, 5, 5], [2, 2, 3, 4, 4, 5, 5], [3, 3, 3, 4, 4, 5, 6], [3, 3, 3, 4, 5, 6, 6], [4, 4, 4, 5, 6, 7, 7], [4, 4, 5, 6, 6, 7, 7], [5, 5, 6, 6, 7, 7, 7], [5, 5, 6, 7, 7, 7, 7]]

def fmCols : List (List Nat) :=
  [[100, 97, 94, 91, 88, 84, 80, 75, 70, 60, 52, 45, 41, 37, 0, 0, 0], [100, 97, 94, 91, 88, 84, 80, 75, 70, 60, 52, 45, 41, 37, 34, 31, 28], [95, 92, 88, 84, 79, 72, 60, 50, 42, 35, 30, 26, 0, 0, 0, 0, 0], [95, 92, 88, 84, 79, 72, 60, 50, 42, 35, 30, 26, 23, 21, 0, 0, 0], [85, 81, 75, 65, 55, 45, 35, 27, 22, 18, 0, 0, 0, 0, 0, 0, 0], [85, 81, 75, 65, 55, 45, 35, 27, 22, 18, 15, 13, 0, 0, 0, 0, 0]]

def coshhSolid : List (List (List Nat)) :=
  [[[1, 1, 1], [1, 1, 1], [1, 2, 2]], [[1, 1, 1], [1, 2, 2], [1, 3, 3]], [[1, 1, 2], [2, 3, 3], [2, 4, 4]], [[2, 2, 3], [3, 4, 4], [3, 4, 4]]]

def coshhLiquid : List (List (List Nat)) :=
  [[[1, 1, 1], [1, 1, 2], [1, 1, 2]], [[1, 1, 1], [1, 2, 2], [1, 2, 3]], [[1, 2, 2], [2, 3, 3], [2, 4, 4]], [[2, 3, 3], [3, 4, 4], [3, 4, 4]]]


-- Table ranges (exhaustive, by kernel evaluation)
theorem rebaA_range : ∀ i : Fin 3, ∀ j : Fin 5, ∀ k : Fin 4,
    1 ≤ g3 rebaA i j k ∧ g3 rebaA i j k ≤ 9 := by decide
theorem rebaB_range : ∀ i : Fin 2, ∀ j : Fin 6, ∀ k : Fin 3,
    1 ≤ g3 rebaB i j k ∧ g3 rebaB i j k ≤ 9 := by decide
theorem rebaC_range : ∀ i : Fin 12, ∀ j : Fin 12,
    1 ≤ g2 rebaC i j ∧ g2 rebaC i j ≤ 12 := by decide
theorem rulaA_range : ∀ i : Fin 6, ∀ j : Fin 3, ∀ k : Fin 4, ∀ l : Fin 2,
    1 ≤ g4 rulaA i j k l ∧ g4 rulaA i j k l ≤ 9 := by decide
theorem rulaB_range : ∀ i : Fin 6, ∀ j : Fin 6, ∀ k : Fin 2,
    1 ≤ g3 rulaB i j k ∧ g3 rulaB i j k ≤ 9 := by decide
theorem rulaC_range : ∀ i : Fin 8, ∀ j : Fin 7,
    1 ≤ g2 rulaC i j ∧ g2 rulaC i j ≤ 7 := by decide

-- Final scores, for ANY intermediate scores (the Python code clamps the
-- table-C indices with min exactly like this).
def rulaGrand (c d : Nat) : Nat := g2 rulaC (min c 8 - 1) (min d 7 - 1)

theorem rulaGrand_range (c d : Nat) : 1 ≤ rulaGrand c d ∧ rulaGrand c d ≤ 7 := by
  have hc : min c 8 - 1 < 8 := by have := Nat.min_le_right c 8; omega
  have hd : min d 7 - 1 < 7 := by have := Nat.min_le_right d 7; omega
  exact rulaC_range ⟨min c 8 - 1, hc⟩ ⟨min d 7 - 1, hd⟩

def rebaFinal (a b act : Nat) : Nat := g2 rebaC (min a 12 - 1) (min b 12 - 1) + act

theorem rebaFinal_range (a b act : Nat) (h : act ≤ 3) :
    1 ≤ rebaFinal a b act ∧ rebaFinal a b act ≤ 15 := by
  have ha : min a 12 - 1 < 12 := by have := Nat.min_le_right a 12; omega
  have hb : min b 12 - 1 < 12 := by have := Nat.min_le_right b 12; omega
  have hc : 1 ≤ g2 rebaC (min a 12 - 1) (min b 12 - 1) ∧
      g2 rebaC (min a 12 - 1) (min b 12 - 1) ≤ 12 :=
    rebaC_range ⟨min a 12 - 1, ha⟩ ⟨min b 12 - 1, hb⟩
  unfold rebaFinal
  omega

-- NIOSH FM (×100): every entry in [0,100], and non-increasing in frequency
-- within each duration/height column ⇒ rounding F up is conservative.
theorem fm_range : ∀ c : Fin 6, ∀ r : Fin 17, g2 fmCols c r ≤ 100 := by decide
theorem fm_antitone : ∀ c : Fin 6, ∀ r : Fin 16,
    g2 fmCols c (r.val + 1) ≤ g2 fmCols c r := by decide

-- COSHH Essentials: approach in 1..4 and monotone in hazard, amount, volatility.
theorem coshh_range : ∀ h : Fin 4, ∀ q : Fin 3, ∀ v : Fin 3,
    (1 ≤ g3 coshhSolid h q v ∧ g3 coshhSolid h q v ≤ 4) ∧
    (1 ≤ g3 coshhLiquid h q v ∧ g3 coshhLiquid h q v ≤ 4) := by decide
theorem coshh_mono_hazard : ∀ h : Fin 3, ∀ q : Fin 3, ∀ v : Fin 3,
    g3 coshhSolid h q v ≤ g3 coshhSolid (h.val + 1) q v ∧
    g3 coshhLiquid h q v ≤ g3 coshhLiquid (h.val + 1) q v := by decide
theorem coshh_mono_amount : ∀ h : Fin 4, ∀ q : Fin 2, ∀ v : Fin 3,
    g3 coshhSolid h q v ≤ g3 coshhSolid h (q.val + 1) v ∧
    g3 coshhLiquid h q v ≤ g3 coshhLiquid h (q.val + 1) v := by decide
theorem coshh_mono_volatility : ∀ h : Fin 4, ∀ q : Fin 3, ∀ v : Fin 2,
    g3 coshhSolid h q v ≤ g3 coshhSolid h q (v.val + 1) ∧
    g3 coshhLiquid h q v ≤ g3 coshhLiquid h q (v.val + 1) := by decide
