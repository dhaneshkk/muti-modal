/-! Integer facts behind crates/vg360-calib/src/pano.rs. Core Lean 4 only (no Mathlib).

  Proved:
    1. neighbours_in_range — the four source pixels of every lookup entry lie inside the panorama
    2. weights_sum         — the bilinear weights sum to 65536
       blend_le_255, blend_fits_u32 — a blended pixel is a gray level and the sum fits in 32 bits
    3. ring_covers         — a row of views whose spacing is at most their field of view has no gap
  NOT proved (tested numerically in the crate instead): the trigonometric mapping, the projection check,
  LSD, tag corners and the least-squares pose. That a camera really writes an equirect or cylindrical
  image is an assumption about the camera, checked on its own frames. -/

namespace VG360.Pano

/-- `x0 = min(⌊u⌋, w-2)`, `y0 = min(⌊v⌋, h-2)`; the largest index read is `y0*w + x0 + w + 1`. -/
theorem neighbours_in_range (w h u v : Nat) (hw : 2 ≤ w) (hh : 2 ≤ h) :
    (min v (h - 2)) * w + min u (w - 2) + w + 1 < w * h := by
  have hy : min v (h - 2) + 2 ≤ h := by omega
  have hx : min u (w - 2) + 2 ≤ w := by omega
  have hm : (min v (h - 2) + 2) * w ≤ h * w := Nat.mul_le_mul_right w hy
  rw [Nat.add_mul] at hm
  rw [Nat.mul_comm w h]
  omega

/-- fx, fy are 0..256; `a = 256 - fx`, `b = 256 - fy`. -/
theorem weights_sum (a fx b fy : Nat) (hx : a + fx = 256) (hy : b + fy = 256) :
    a * b + fx * b + a * fy + fx * fy = 65536 := by
  have h : (a + fx) * (b + fy) = 65536 := by rw [hx, hy]
  rw [Nat.add_mul, Nat.mul_add, Nat.mul_add] at h
  omega

/-- The value the code computes before the shift is at most 255 * 65536 + 32768. -/
theorem blend_bound (p00 p10 p01 p11 a fx b fy : Nat)
    (h0 : p00 ≤ 255) (h1 : p10 ≤ 255) (h2 : p01 ≤ 255) (h3 : p11 ≤ 255)
    (hx : a + fx = 256) (hy : b + fy = 256) :
    (p00 * a + p10 * fx) * b + (p01 * a + p11 * fx) * fy + 32768 ≤ 255 * 65536 + 32768 := by
  have top : p00 * a + p10 * fx ≤ 255 * 256 := by
    have := Nat.mul_le_mul_right a h0
    have := Nat.mul_le_mul_right fx h1
    omega
  have bot : p01 * a + p11 * fx ≤ 255 * 256 := by
    have := Nat.mul_le_mul_right a h2
    have := Nat.mul_le_mul_right fx h3
    omega
  have t := Nat.mul_le_mul_right b top
  have u := Nat.mul_le_mul_right fy bot
  omega

theorem blend_le_255 (s : Nat) (h : s ≤ 255 * 65536 + 32768) : s / 65536 ≤ 255 := by omega

theorem blend_fits_u32 (s : Nat) (h : s ≤ 255 * 65536 + 32768) : s < 2 ^ 32 := by omega

/-- Angles in any integer unit. View `k` of `n + 1` spans `[k*step, k*step + fov]` from the row's left
edge. If `step ≤ fov`, every angle up to the last view's right edge lies in some view. -/
theorem ring_covers (n step fov x : Nat) (hs : step ≤ fov) (hx : x ≤ n * step + fov) :
    ∃ k, k ≤ n ∧ k * step ≤ x ∧ x ≤ k * step + fov := by
  induction n with
  | zero => exact ⟨0, Nat.le_refl 0, by omega, by omega⟩
  | succ n ih =>
    by_cases h : x ≤ n * step + fov
    · obtain ⟨k, hk, h1, h2⟩ := ih h
      exact ⟨k, by omega, h1, h2⟩
    · refine ⟨n + 1, Nat.le_refl _, ?_, hx⟩
      rw [Nat.add_mul, Nat.one_mul]
      omega

/-- The default row: four 60° views 40° apart reach exactly 180°. -/
example : 3 * 40 + 60 = 180 := by decide

end VG360.Pano

#print axioms VG360.Pano.neighbours_in_range
#print axioms VG360.Pano.weights_sum
#print axioms VG360.Pano.blend_bound
#print axioms VG360.Pano.ring_covers
