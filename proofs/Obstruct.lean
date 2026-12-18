/-
  OBSTRUCT debounce (plan B2): the state machine of vg360-engine's `obstruct::step`, modelled on
  Calibration.lean's tamper debounce. Core Lean 4 only (no Mathlib), checked on v4.31.0.

  A keep-clear zone gives one sample per frame: blocked (something that is not a person changed it against the
  guard's reference), clear, or unknown (people cover it, or the guard cannot vouch for the view). `dt` is the
  time since the zone's previous sample (ms, capped upstream); `h` is the hold time, `r` the release time.
  The Rust `step` is compared with this one exhaustively on a grid in `obstruct::tests`.

  Proved:
  * unknown_noop                — an unknown sample changes nothing
  * short_blocked_never_raises  — less than `h` of blocked time (counting every blocked sample, whatever lies
                                  between them) never raises; so a person passing through, whose own pixels are
                                  left out and who makes the zone unknown while covering it, never raises
  * raised_once                 — once raised, the next edge is never another raise (only a release)
  * short_clear_never_releases  — less than `r` of clear time never releases a raised zone
-/
namespace VG360.Obstruct

inductive Sample where
  | blocked | clear | unknown
  deriving DecidableEq, Repr

inductive Phase where
  | clear
  | suspect (acc : Nat)
  | obstructed
  | clearing (acc : Nat)
  deriving DecidableEq, Repr

inductive Edge where
  | raise | release
  deriving DecidableEq, Repr

def step (h r : Nat) : Phase → Sample → Nat → Phase × Option Edge
  | p, .unknown, _ => (p, none)
  | .clear, .blocked, dt => if h ≤ dt then (.obstructed, some .raise) else (.suspect dt, none)
  | .suspect a, .blocked, dt => if h ≤ a + dt then (.obstructed, some .raise) else (.suspect (a + dt), none)
  | .obstructed, .blocked, _ => (.obstructed, none)
  | .clearing _, .blocked, _ => (.obstructed, none)
  | .clear, .clear, _ => (.clear, none)
  | .suspect _, .clear, _ => (.clear, none)
  | .obstructed, .clear, dt => if r ≤ dt then (.clear, some .release) else (.clearing dt, none)
  | .clearing a, .clear, dt => if r ≤ a + dt then (.clear, some .release) else (.clearing (a + dt), none)

/-- Every edge a sequence of samples gives, in order. -/
def run (h r : Nat) : Phase → List (Sample × Nat) → List Edge
  | _, [] => []
  | p, (s, dt) :: xs => (step h r p s dt).2.toList ++ run h r (step h r p s dt).1 xs

def blockedTime : List (Sample × Nat) → Nat
  | [] => 0
  | (.blocked, dt) :: xs => dt + blockedTime xs
  | _ :: xs => blockedTime xs

def clearTime : List (Sample × Nat) → Nat
  | [] => 0
  | (.clear, dt) :: xs => dt + clearTime xs
  | _ :: xs => clearTime xs

/-- What a not-raised phase has accumulated toward a raise. -/
def credit : Phase → Nat
  | .suspect a => a
  | _ => 0

/-- Not raised: clear, or suspect. -/
def calm : Phase → Prop
  | .clear => True
  | .suspect _ => True
  | _ => False

theorem unknown_noop (h r : Nat) (p : Phase) (dt : Nat) : step h r p .unknown dt = (p, none) := by
  cases p <;> rfl

theorem short_blocked_never_raises (h r : Nat) :
    ∀ (xs : List (Sample × Nat)) (p : Phase), calm p → credit p + blockedTime xs < h → Edge.raise ∉ run h r p xs := by
  intro xs
  induction xs with
  | nil => intro p _ _; simp [run]
  | cons x xs ih =>
    intro p hp hlt
    obtain ⟨s, dt⟩ := x
    cases s with
    | unknown =>
      have e : step h r p .unknown dt = (p, none) := unknown_noop h r p dt
      simp only [run, e, Option.toList, List.nil_append]
      exact ih p hp (by simpa [blockedTime] using hlt)
    | clear =>
      cases p with
      | clear =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .clear trivial (by simp [blockedTime, credit] at hlt ⊢; omega)
      | suspect a =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .clear trivial (by simp [blockedTime, credit] at hlt ⊢; omega)
      | obstructed => exact absurd hp id
      | clearing a => exact absurd hp id
    | blocked =>
      cases p with
      | clear =>
        simp only [blockedTime, credit] at hlt
        have hn : ¬ h ≤ dt := by omega
        simp only [run, step, hn, if_false, Option.toList, List.nil_append]
        exact ih (.suspect dt) trivial (by simp only [credit]; omega)
      | suspect a =>
        simp only [blockedTime, credit] at hlt
        have hn : ¬ h ≤ a + dt := by omega
        simp only [run, step, hn, if_false, Option.toList, List.nil_append]
        exact ih (.suspect (a + dt)) trivial (by simp only [credit]; omega)
      | obstructed => exact absurd hp id
      | clearing a => exact absurd hp id

/-- Raised: obstructed, or clearing. -/
def up : Phase → Prop
  | .obstructed => True
  | .clearing _ => True
  | _ => False

theorem raised_once (h r : Nat) :
    ∀ (xs : List (Sample × Nat)) (p : Phase), up p → (run h r p xs).head? ≠ some .raise := by
  intro xs
  induction xs with
  | nil => intro p _; simp [run]
  | cons x xs ih =>
    intro p hp
    obtain ⟨s, dt⟩ := x
    cases s with
    | unknown =>
      have e : step h r p .unknown dt = (p, none) := unknown_noop h r p dt
      simp only [run, e, Option.toList, List.nil_append]
      exact ih p hp
    | blocked =>
      cases p with
      | obstructed =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .obstructed trivial
      | clearing a =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .obstructed trivial
      | clear => exact absurd hp id
      | suspect a => exact absurd hp id
    | clear =>
      cases p with
      | obstructed =>
        by_cases hd : r ≤ dt
        · simp [run, step, hd]
        · simp only [run, step, hd, if_false, Option.toList, List.nil_append]
          exact ih (.clearing dt) trivial
      | clearing a =>
        by_cases hd : r ≤ a + dt
        · simp [run, step, hd]
        · simp only [run, step, hd, if_false, Option.toList, List.nil_append]
          exact ih (.clearing (a + dt)) trivial
      | clear => exact absurd hp id
      | suspect a => exact absurd hp id

/-- What a raised phase has accumulated toward a release. -/
def relief : Phase → Nat
  | .clearing a => a
  | _ => 0

theorem short_clear_never_releases (h r : Nat) :
    ∀ (xs : List (Sample × Nat)) (p : Phase), up p → relief p + clearTime xs < r → Edge.release ∉ run h r p xs := by
  intro xs
  induction xs with
  | nil => intro p _ _; simp [run]
  | cons x xs ih =>
    intro p hp hlt
    obtain ⟨s, dt⟩ := x
    cases s with
    | unknown =>
      have e : step h r p .unknown dt = (p, none) := unknown_noop h r p dt
      simp only [run, e, Option.toList, List.nil_append]
      exact ih p hp (by simpa [clearTime] using hlt)
    | blocked =>
      cases p with
      | obstructed =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .obstructed trivial (by simp [clearTime, relief] at hlt ⊢; omega)
      | clearing a =>
        simp only [run, step, Option.toList, List.nil_append]
        exact ih .obstructed trivial (by simp [clearTime, relief] at hlt ⊢; omega)
      | clear => exact absurd hp id
      | suspect a => exact absurd hp id
    | clear =>
      cases p with
      | obstructed =>
        simp only [clearTime, relief] at hlt
        have hn : ¬ r ≤ dt := by omega
        simp only [run, step, hn, if_false, Option.toList, List.nil_append]
        exact ih (.clearing dt) trivial (by simp only [relief]; omega)
      | clearing a =>
        simp only [clearTime, relief] at hlt
        have hn : ¬ r ≤ a + dt := by omega
        simp only [run, step, hn, if_false, Option.toList, List.nil_append]
        exact ih (.clearing (a + dt)) trivial (by simp only [relief]; omega)
      | clear => exact absurd hp id
      | suspect a => exact absurd hp id

-- a 3 s hold, frames every 200 ms: 14 blocked frames do not raise, the 15th does; unknown frames between
-- them neither count nor reset; a clear frame resets
example : run 3000 1000 .clear (List.replicate 14 (Sample.blocked, 200)) = [] := by decide
example : run 3000 1000 .clear (List.replicate 15 (Sample.blocked, 200)) = [.raise] := by decide
example : run 3000 1000 .clear (List.replicate 7 (Sample.blocked, 200) ++ List.replicate 9 (Sample.unknown, 200)
    ++ List.replicate 8 (Sample.blocked, 200)) = [.raise] := by decide
example : run 3000 1000 .clear (List.replicate 14 (Sample.blocked, 200) ++ [(Sample.clear, 200)]
    ++ List.replicate 14 (Sample.blocked, 200)) = [] := by decide

end VG360.Obstruct
