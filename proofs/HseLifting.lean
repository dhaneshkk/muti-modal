/-
  Sling leg tension (plan A3) for hse-calculators::lifting::sling_tension.
  Core Lean 4 only (no Mathlib), checked on v4.31.0.

  Model. The leg tension T of an n-leg sling carrying W with each leg at angle θ
  from vertical balances the load vertically: n · T · cos θ = W. With cos θ
  written as k / S (0 ≤ k ≤ S, S the fixed-point scale, e.g. 1000) and every
  quantity a natural number, any tension the calculation can return satisfies
  n · T · k ≥ W · S (the leg must carry at least its vertical share).

  Proved:
  * tension_ge_share   n · T ≥ W: no leg carries less than load / legs
  * tension_ge_div     T ≥ W / n (natural division)
  * tension_angle_mono a steeper angle (larger k) never needs more tension:
                       with the same T, if the flatter sling balances, the
                       steeper one does too
  The Rust code (f64, T = W / (n cos θ)) is property-tested for T ≥ W / n in
  tests/height_lifting.rs.
-/
namespace VG360.HseLifting

theorem tension_ge_share (W T n k S : Nat) (hk : k ≤ S) (hS : 0 < S)
    (h : W * S ≤ n * T * k) : W ≤ n * T := by
  have h1 : n * T * k ≤ n * T * S := Nat.mul_le_mul_left _ hk
  have h2 : W * S ≤ n * T * S := Nat.le_trans h h1
  exact Nat.le_of_mul_le_mul_right h2 hS

theorem tension_ge_div (W T n k S : Nat) (hk : k ≤ S) (hS : 0 < S)
    (h : W * S ≤ n * T * k) : W / n ≤ T := by
  exact Nat.div_le_of_le_mul (tension_ge_share W T n k S hk hS h)

theorem tension_angle_mono (W T n k k' S : Nat) (hk : k ≤ k')
    (h : W * S ≤ n * T * k) : W * S ≤ n * T * k' :=
  Nat.le_trans h (Nat.mul_le_mul_left _ hk)

-- 2 legs at 60° from horizontal (cos 30° ≈ 866/1000): 1000 kg needs 578 kg per leg, not 577
example : 1000 * 1000 ≤ 2 * 578 * 866 := by decide
example : ¬ (1000 * 1000 ≤ 2 * 577 * 866) := by decide

end VG360.HseLifting
