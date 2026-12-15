/-
  Gas mixture monotonicity (plan A2) for hse-calculators::gas::mixture.
  Core Lean 4 only (no Mathlib), checked on v4.31.0.

  Model. The ACGIH additive index is Σ Cᵢ / Lᵢ. Scale every component to a
  common denominator D (a multiple of every limit): Cᵢ / Lᵢ = Cᵢ · wᵢ / D with
  wᵢ = D / Lᵢ a natural number. Concentrations are measured in a fixed
  resolution, so they are natural numbers too. The index times D is then
  `mixIndex`, a natural number, and a comparison of the index with 1 is a
  comparison of `mixIndex` with D.

  Proved:
  * mix_mono        raising any concentrations (limits unchanged) never lowers the index
  * mix_raise_one   raising one concentration never lowers the index
  * mix_exceed_mono a mixture over its limit stays over it when concentrations rise
  The Rust code (f64, monotone division and addition) is property-tested for the same
  statement in tests/gas.rs.
-/
namespace VG360.HseGas

/-- Σ cᵢ · wᵢ over (concentration, weight) pairs. -/
def mixIndex : List (Nat × Nat) → Nat
  | [] => 0
  | (c, w) :: xs => c * w + mixIndex xs

/-- `ys` has the same limits as `xs`, and every concentration is at least as high. -/
def Dominates : List (Nat × Nat) → List (Nat × Nat) → Prop
  | [], [] => True
  | (c, w) :: xs, (c', w') :: ys => c ≤ c' ∧ w = w' ∧ Dominates xs ys
  | _, _ => False

theorem mix_mono : ∀ (xs ys : List (Nat × Nat)), Dominates xs ys → mixIndex xs ≤ mixIndex ys
  | [], [], _ => Nat.le_refl _
  | [], _ :: _, h => absurd h (by simp [Dominates])
  | _ :: _, [], h => absurd h (by simp [Dominates])
  | (c, w) :: xs, (c', w') :: ys, h => by
    simp only [Dominates] at h
    obtain ⟨hc, hw, hr⟩ := h
    subst hw
    simp only [mixIndex]
    exact Nat.add_le_add (Nat.mul_le_mul_right w hc) (mix_mono xs ys hr)

theorem dominates_refl : ∀ (xs : List (Nat × Nat)), Dominates xs xs
  | [] => trivial
  | (_, _) :: xs => ⟨Nat.le_refl _, rfl, dominates_refl xs⟩

/-- Raise the concentration of component `i` by `d`. -/
def raise : List (Nat × Nat) → Nat → Nat → List (Nat × Nat)
  | [], _, _ => []
  | (c, w) :: xs, 0, d => (c + d, w) :: xs
  | p :: xs, i + 1, d => p :: raise xs i d

theorem raise_dominates : ∀ (xs : List (Nat × Nat)) (i d : Nat), Dominates xs (raise xs i d)
  | [], _, _ => trivial
  | (_, _) :: xs, 0, _ => ⟨Nat.le_add_right _ _, rfl, dominates_refl xs⟩
  | (_, _) :: xs, _ + 1, d => ⟨Nat.le_refl _, rfl, raise_dominates xs _ d⟩

theorem mix_raise_one (xs : List (Nat × Nat)) (i d : Nat) :
    mixIndex xs ≤ mixIndex (raise xs i d) :=
  mix_mono xs _ (raise_dominates xs i d)

/-- Over the limit (index > 1, i.e. mixIndex > D) stays over the limit. -/
theorem mix_exceed_mono (xs ys : List (Nat × Nat)) (D : Nat) (h : Dominates xs ys)
    (hx : D < mixIndex xs) : D < mixIndex ys :=
  Nat.lt_of_lt_of_le hx (mix_mono xs ys h)

-- the OSHA 1910.1000(d)(2)(ii) example, D = 1000: 500/1000 + 45/200 + 40/200 = 925/1000
example : mixIndex [(500, 1), (45, 5), (40, 5)] = 925 := by decide
example : ¬ (1000 < mixIndex [(500, 1), (45, 5), (40, 5)]) := by decide

end VG360.HseGas
