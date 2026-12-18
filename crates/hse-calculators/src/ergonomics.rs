//! Ergonomics: revised NIOSH lifting equation (NIOSH 94-110), REBA
//! (Hignett & McAtamney 2000), RULA (McAtamney & Corlett 1993), and a
//! non-standard manual-handling screen.
use crate::units::{Length, Mass};
use crate::util::{ge, gt_le, round_to, score, within};
use crate::Result;

// ---------------------------------------------------------------------------
// NIOSH
// ---------------------------------------------------------------------------

/// Tabulated lifting frequencies, lifts/min (NIOSH 94-110 Table 5 rows).
pub const FM_FREQ: [f64; 17] = [
    0.2, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0,
];

/// Frequency multiplier × 100. Columns: (≤1 h V<75, ≤1 h V≥75, 1–2 h V<75,
/// 1–2 h V≥75, 2–8 h V<75, 2–8 h V≥75).
pub const FM: [[u8; 6]; 17] = [
    [100, 100, 95, 95, 85, 85],
    [97, 97, 92, 92, 81, 81],
    [94, 94, 88, 88, 75, 75],
    [91, 91, 84, 84, 65, 65],
    [88, 88, 79, 79, 55, 55],
    [84, 84, 72, 72, 45, 45],
    [80, 80, 60, 60, 35, 35],
    [75, 75, 50, 50, 27, 27],
    [70, 70, 42, 42, 22, 22],
    [60, 60, 35, 35, 18, 18],
    [52, 52, 30, 30, 0, 15],
    [45, 45, 26, 26, 0, 13],
    [41, 41, 0, 23, 0, 0],
    [37, 37, 0, 21, 0, 0],
    [0, 34, 0, 0, 0, 0],
    [0, 31, 0, 0, 0, 0],
    [0, 28, 0, 0, 0, 0],
];

/// Hand-to-object coupling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum Coupling {
    Good,
    Fair,
    Poor,
}

/// Lifting task (metric).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NioshInput {
    /// H: hand distance in front of the ankles.
    pub horizontal: Length,
    /// V: hand height at the origin.
    pub vertical: Length,
    /// D: vertical travel.
    pub vertical_travel: Length,
    /// A, degrees.
    pub angle_degrees: f64,
    /// F, lifts/min.
    pub frequency_per_min: f64,
    /// Work duration, hours (≤ 8).
    pub duration_hours: f64,
    /// Coupling quality.
    pub coupling: Coupling,
    /// Object weight.
    pub load: Mass,
}

/// The six multipliers.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct NioshMultipliers {
    pub hm: f64,
    pub vm: f64,
    pub dm: f64,
    pub am: f64,
    pub fm: f64,
    pub cm: f64,
}

/// Lifting-index band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LiftRisk {
    /// LI ≤ 1.
    Acceptable,
    /// 1 < LI ≤ 3.
    Increased,
    /// LI > 3.
    High,
}

/// NIOSH result.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct NioshResult {
    /// Multipliers, 3 decimals.
    pub multipliers: NioshMultipliers,
    /// Recommended weight limit, kg.
    pub rwl: f64,
    /// Lifting index (infinite when RWL = 0).
    pub li: f64,
    /// Band.
    pub risk: LiftRisk,
    /// Which equation limits were exceeded.
    pub outside_limits: Vec<&'static str>,
}

fn niosh_fm(f: f64, duration_h: f64, v_cm: f64) -> f64 {
    if f > 15.0 {
        return 0.0;
    }
    // Conservative: first tabulated frequency ≥ f (FM is non-increasing in f —
    // proven for this table in proofs/HseTables.lean, theorem fm_antitone).
    let row = FM_FREQ
        .iter()
        .position(|&fr| f <= fr)
        .unwrap_or(FM_FREQ.len() - 1);
    let dcol = if duration_h <= 1.0 {
        0
    } else if duration_h <= 2.0 {
        2
    } else {
        4
    };
    f64::from(FM[row][dcol + usize::from(v_cm >= 75.0)]) / 100.0
}

/// Revised NIOSH lifting equation. Multipliers fall to 0 outside the
/// equation's limits (H > 63, V > 175, D > 175, A > 135, F beyond table).
pub fn niosh_lift(i: &NioshInput) -> Result<NioshResult> {
    let h = gt_le("horizontal", i.horizontal.to_cm(), 0.0, f64::MAX)?;
    let v = ge("vertical", i.vertical.to_cm(), 0.0)?;
    let d = ge("vertical_travel", i.vertical_travel.to_cm(), 0.0)?;
    let a = within("angle_degrees", i.angle_degrees, 0.0, 180.0)?;
    let f = ge("frequency_per_min", i.frequency_per_min, 0.0)?;
    let dur = gt_le("duration_hours", i.duration_hours, 0.0, 8.0)?;
    let load = ge("load", i.load.to_kg(), 0.0)?;
    let mut out = Vec::new();
    let mut hm = if h <= 25.0 { 1.0 } else { 25.0 / h };
    if h > 63.0 {
        hm = 0.0;
        out.push("H > 63 cm");
    }
    let mut vm = 1.0 - 0.003 * (v - 75.0).abs();
    if v > 175.0 {
        vm = 0.0;
        out.push("V > 175 cm");
    }
    let mut dm = if d <= 25.0 { 1.0 } else { 0.82 + 4.5 / d };
    if d > 175.0 {
        dm = 0.0;
        out.push("D > 175 cm");
    }
    let mut am = 1.0 - 0.0032 * a;
    if a > 135.0 {
        am = 0.0;
        out.push("A > 135°");
    }
    let fm = niosh_fm(f, dur, v);
    if fm == 0.0 {
        out.push("frequency beyond table for this duration/height");
    }
    let cm = match i.coupling {
        Coupling::Good => 1.0,
        Coupling::Fair if v < 75.0 => 0.95,
        Coupling::Fair => 1.0,
        Coupling::Poor => 0.90,
    };
    let m = [hm, vm, dm, am, fm, cm];
    debug_assert!(
        m.iter().all(|x| (0.0..=1.0).contains(x)),
        "multiplier out of [0,1]: {m:?}"
    );
    let rwl = 23.0 * hm * vm * dm * am * fm * cm;
    let li = if rwl > 0.0 { load / rwl } else { f64::INFINITY };
    let risk = if li <= 1.0 {
        LiftRisk::Acceptable
    } else if li <= 3.0 {
        LiftRisk::Increased
    } else {
        LiftRisk::High
    };
    Ok(NioshResult {
        multipliers: NioshMultipliers {
            hm: round_to(hm, 3),
            vm: round_to(vm, 3),
            dm: round_to(dm, 3),
            am: round_to(am, 3),
            fm: round_to(fm, 3),
            cm: round_to(cm, 3),
        },
        rwl: round_to(rwl, 2),
        li: round_to(li, 2),
        risk,
        outside_limits: out,
    })
}

// ---------------------------------------------------------------------------
// REBA
// ---------------------------------------------------------------------------

/// REBA Table A `[neck 1-3][trunk 1-5][legs 1-4]`.
pub const REBA_A: [[[u8; 4]; 5]; 3] = [
    [
        [1, 2, 3, 4],
        [2, 3, 4, 5],
        [2, 4, 5, 6],
        [3, 5, 6, 7],
        [4, 6, 7, 8],
    ],
    [
        [1, 2, 3, 4],
        [3, 4, 5, 6],
        [4, 5, 6, 7],
        [5, 6, 7, 8],
        [6, 7, 8, 9],
    ],
    [
        [3, 3, 5, 6],
        [4, 5, 6, 7],
        [5, 6, 7, 8],
        [6, 7, 8, 9],
        [7, 8, 9, 9],
    ],
];
/// REBA Table B `[lower arm 1-2][upper arm 1-6][wrist 1-3]`.
pub const REBA_B: [[[u8; 3]; 6]; 2] = [
    [
        [1, 2, 2],
        [1, 2, 3],
        [3, 4, 5],
        [4, 5, 5],
        [6, 7, 8],
        [7, 8, 8],
    ],
    [
        [1, 2, 3],
        [2, 3, 4],
        [4, 5, 5],
        [5, 6, 7],
        [7, 8, 8],
        [8, 9, 9],
    ],
];
/// REBA Table C `[score A 1-12][score B 1-12]`.
pub const REBA_C: [[u8; 12]; 12] = [
    [1, 1, 1, 2, 3, 3, 4, 5, 6, 7, 7, 7],
    [1, 2, 2, 3, 4, 4, 5, 6, 6, 7, 7, 8],
    [2, 3, 3, 3, 4, 5, 6, 7, 7, 8, 8, 8],
    [3, 4, 4, 4, 5, 6, 7, 8, 8, 9, 9, 9],
    [4, 4, 4, 5, 6, 7, 8, 8, 9, 9, 9, 9],
    [6, 6, 6, 7, 8, 8, 9, 9, 10, 10, 10, 10],
    [7, 7, 7, 8, 9, 9, 9, 10, 10, 11, 11, 11],
    [8, 8, 8, 9, 10, 10, 10, 10, 10, 11, 11, 11],
    [9, 9, 9, 10, 10, 10, 11, 11, 11, 12, 12, 12],
    [10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 12],
    [11, 11, 11, 11, 12, 12, 12, 12, 12, 12, 12, 12],
    [12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12],
];

/// REBA coupling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum RebaCoupling {
    #[default]
    Good,
    Fair,
    Poor,
    Unacceptable,
}

/// REBA input. Body-part scores INCLUDE their adjustments: neck 1–3, trunk 1–5,
/// legs 1–4, upper arm 1–6, lower arm 1–2, wrist 1–3.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct RebaInput {
    pub neck: u8,
    pub trunk: u8,
    pub legs: u8,
    pub upper_arm: u8,
    pub lower_arm: u8,
    pub wrist: u8,
    /// Load/force (< 5 kg → 0, 5–10 kg → +1, > 10 kg → +2).
    pub load: Mass,
    /// Shock or rapid build-up of force (+1).
    pub shock_or_rapid_force: bool,
    pub coupling: RebaCoupling,
    /// One or more body parts static > 1 min (+1).
    pub static_posture: bool,
    /// Small-range actions repeated > 4×/min (+1).
    pub repeated_actions: bool,
    /// Rapid large changes in posture or unstable base (+1).
    pub rapid_large_changes: bool,
}

impl RebaInput {
    /// Posture only: no load, good coupling, no activity adjustments.
    pub fn posture(neck: u8, trunk: u8, legs: u8, upper_arm: u8, lower_arm: u8, wrist: u8) -> Self {
        Self {
            neck,
            trunk,
            legs,
            upper_arm,
            lower_arm,
            wrist,
            load: Mass::kg(0.0),
            shock_or_rapid_force: false,
            coupling: RebaCoupling::Good,
            static_posture: false,
            repeated_actions: false,
            rapid_large_changes: false,
        }
    }
}

/// REBA risk band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum RebaRisk {
    Negligible,
    Low,
    Medium,
    High,
    VeryHigh,
}

/// REBA result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RebaResult {
    /// Table A + load/force.
    pub score_a: u8,
    /// Table B + coupling.
    pub score_b: u8,
    /// Table C.
    pub table_c: u8,
    /// Final score 1–15.
    pub score: u8,
    /// Band.
    pub risk: RebaRisk,
    /// Action.
    pub action: &'static str,
}

/// REBA.
pub fn reba(i: &RebaInput) -> Result<RebaResult> {
    let n = score("neck", i.neck, 1, 3)?;
    let t = score("trunk", i.trunk, 1, 5)?;
    let lg = score("legs", i.legs, 1, 4)?;
    let ua = score("upper_arm", i.upper_arm, 1, 6)?;
    let la = score("lower_arm", i.lower_arm, 1, 2)?;
    let wr = score("wrist", i.wrist, 1, 3)?;
    let kg = ge("load", i.load.to_kg(), 0.0)?;
    let load_score = u8::from(kg >= 5.0) + u8::from(kg > 10.0) + u8::from(i.shock_or_rapid_force);
    let score_a = REBA_A[n - 1][t - 1][lg - 1] + load_score;
    let score_b = REBA_B[la - 1][ua - 1][wr - 1] + i.coupling as u8;
    let c = REBA_C[usize::from(score_a.min(12)) - 1][usize::from(score_b.min(12)) - 1];
    let final_score = c
        + u8::from(i.static_posture)
        + u8::from(i.repeated_actions)
        + u8::from(i.rapid_large_changes);
    debug_assert!((1..=15).contains(&final_score)); // proven: theorem rebaFinal_range
    let (risk, action) = match final_score {
        1 => (RebaRisk::Negligible, "No action necessary"),
        2..=3 => (RebaRisk::Low, "Action may be necessary"),
        4..=7 => (RebaRisk::Medium, "Action necessary"),
        8..=10 => (RebaRisk::High, "Action necessary soon"),
        _ => (RebaRisk::VeryHigh, "Action necessary now"),
    };
    Ok(RebaResult {
        score_a,
        score_b,
        table_c: c,
        score: final_score,
        risk,
        action,
    })
}

// ---------------------------------------------------------------------------
// RULA
// ---------------------------------------------------------------------------

/// RULA Table A `[upper arm 1-6][lower arm 1-3][wrist 1-4][twist 1-2]`.
pub const RULA_A: [[[[u8; 2]; 4]; 3]; 6] = [
    [
        [[1, 2], [2, 2], [2, 3], [3, 3]],
        [[2, 2], [2, 2], [3, 3], [3, 3]],
        [[2, 3], [3, 3], [3, 3], [4, 4]],
    ],
    [
        [[2, 3], [3, 3], [3, 3], [4, 4]],
        [[3, 3], [3, 3], [3, 4], [4, 4]],
        [[3, 4], [4, 4], [4, 4], [5, 5]],
    ],
    [
        [[3, 3], [4, 4], [4, 4], [5, 5]],
        [[3, 4], [4, 4], [4, 4], [5, 5]],
        [[4, 4], [4, 4], [4, 5], [5, 5]],
    ],
    [
        [[4, 4], [4, 4], [4, 5], [5, 5]],
        [[4, 4], [4, 4], [4, 5], [5, 5]],
        [[4, 4], [4, 5], [5, 5], [6, 6]],
    ],
    [
        [[5, 5], [5, 5], [5, 6], [6, 7]],
        [[5, 6], [6, 6], [6, 7], [7, 7]],
        [[6, 6], [6, 7], [7, 7], [7, 8]],
    ],
    [
        [[7, 7], [7, 7], [7, 8], [8, 9]],
        [[8, 8], [8, 8], [8, 9], [9, 9]],
        [[9, 9], [9, 9], [9, 9], [9, 9]],
    ],
];
/// RULA Table B `[neck 1-6][trunk 1-6][legs 1-2]`.
pub const RULA_B: [[[u8; 2]; 6]; 6] = [
    [[1, 3], [2, 3], [3, 4], [5, 5], [6, 6], [7, 7]],
    [[2, 3], [2, 3], [4, 5], [5, 5], [6, 7], [7, 7]],
    [[3, 3], [3, 4], [4, 5], [5, 6], [6, 7], [7, 7]],
    [[5, 5], [5, 6], [6, 7], [7, 7], [7, 7], [8, 8]],
    [[7, 7], [7, 7], [7, 8], [8, 8], [8, 8], [8, 8]],
    [[8, 8], [8, 8], [8, 8], [8, 9], [9, 9], [9, 9]],
];
/// RULA Table C `[score C 1-8+][score D 1-7+]`.
pub const RULA_C: [[u8; 7]; 8] = [
    [1, 2, 3, 3, 4, 5, 5],
    [2, 2, 3, 4, 4, 5, 5],
    [3, 3, 3, 4, 4, 5, 6],
    [3, 3, 3, 4, 5, 6, 6],
    [4, 4, 4, 5, 6, 7, 7],
    [4, 4, 5, 6, 6, 7, 7],
    [5, 5, 6, 6, 7, 7, 7],
    [5, 5, 6, 7, 7, 7, 7],
];

/// RULA input. Posture scores INCLUDE adjustments: upper arm 1–6, lower arm 1–3,
/// wrist 1–4, wrist twist 1–2, neck 1–6, trunk 1–6, legs 1–2; force/load 0–3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct RulaInput {
    pub upper_arm: u8,
    pub lower_arm: u8,
    pub wrist: u8,
    pub wrist_twist: u8,
    pub neck: u8,
    pub trunk: u8,
    pub legs: u8,
    pub muscle_use_a: bool,
    pub muscle_use_b: bool,
    pub force_a: u8,
    pub force_b: u8,
}

impl RulaInput {
    /// Posture only: no muscle-use or force adjustments.
    #[allow(clippy::too_many_arguments)]
    pub fn posture(
        upper_arm: u8,
        lower_arm: u8,
        wrist: u8,
        wrist_twist: u8,
        neck: u8,
        trunk: u8,
        legs: u8,
    ) -> Self {
        Self {
            upper_arm,
            lower_arm,
            wrist,
            wrist_twist,
            neck,
            trunk,
            legs,
            muscle_use_a: false,
            muscle_use_b: false,
            force_a: 0,
            force_b: 0,
        }
    }
}

/// RULA result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RulaResult {
    /// Wrist/arm score C.
    pub score_c: u8,
    /// Neck/trunk/leg score D.
    pub score_d: u8,
    /// Grand score 1–7.
    pub score: u8,
    /// Action level 1–4.
    pub action_level: u8,
    /// Action.
    pub action: &'static str,
}

/// RULA.
pub fn rula(i: &RulaInput) -> Result<RulaResult> {
    let ua = score("upper_arm", i.upper_arm, 1, 6)?;
    let la = score("lower_arm", i.lower_arm, 1, 3)?;
    let wr = score("wrist", i.wrist, 1, 4)?;
    let tw = score("wrist_twist", i.wrist_twist, 1, 2)?;
    let nk = score("neck", i.neck, 1, 6)?;
    let tr = score("trunk", i.trunk, 1, 6)?;
    let lg = score("legs", i.legs, 1, 2)?;
    score("force_a", i.force_a, 0, 3)?;
    score("force_b", i.force_b, 0, 3)?;
    let c = RULA_A[ua - 1][la - 1][wr - 1][tw - 1] + u8::from(i.muscle_use_a) + i.force_a;
    let d = RULA_B[nk - 1][tr - 1][lg - 1] + u8::from(i.muscle_use_b) + i.force_b;
    let g = RULA_C[usize::from(c.min(8)) - 1][usize::from(d.min(7)) - 1];
    debug_assert!((1..=7).contains(&g)); // proven: theorem rulaGrand_range
    let (action_level, action) = match g {
        1..=2 => (1, "Acceptable"),
        3..=4 => (2, "Further investigation; change may be needed"),
        5..=6 => (3, "Investigation and change soon"),
        _ => (4, "Investigate and change immediately"),
    };
    Ok(RulaResult {
        score_c: c,
        score_d: d,
        score: g,
        action_level,
        action,
    })
}

// ---------------------------------------------------------------------------
// Manual handling screen (non-standard)
// ---------------------------------------------------------------------------

/// Traffic-light band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum TrafficLight {
    Green,
    Amber,
    Red,
}

/// Manual-handling screen input.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct ManualHandlingInput {
    pub load: Mass,
    /// Carrying distance.
    pub distance: Length,
    pub frequency_per_hour: f64,
    pub twisted: bool,
    pub awkward_posture: bool,
    pub two_person: bool,
}

/// Screen result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct ManualHandlingResult {
    pub color: TrafficLight,
    pub score: u32,
    pub action: &'static str,
    /// Always `"non-standard screening"`.
    pub method: &'static str,
}

/// Simple screen. This is NOT the HSE MAC tool; use MAC/RAPP for a formal assessment.
pub fn manual_handling_screen(i: &ManualHandlingInput) -> Result<ManualHandlingResult> {
    let kg = ge("load", i.load.to_kg(), 0.0)?;
    let dist = ge("distance", i.distance.to_m(), 0.0)?;
    let freq = ge("frequency_per_hour", i.frequency_per_hour, 0.0)?;
    let mut s: u32 = if kg < 7.0 {
        0
    } else if kg < 15.0 {
        2
    } else if kg < 25.0 {
        4
    } else if kg < 35.0 {
        6
    } else {
        10
    };
    s += 2
        * (u32::from(dist > 10.0)
            + u32::from(freq > 10.0)
            + u32::from(freq > 30.0)
            + u32::from(i.twisted)
            + u32::from(i.awkward_posture));
    if i.two_person {
        s = s.saturating_sub(3);
    }
    let (color, action) = if s <= 4 {
        (TrafficLight::Green, "Low — monitor")
    } else if s <= 9 {
        (TrafficLight::Amber, "Moderate — reduce exposure")
    } else {
        (
            TrafficLight::Red,
            "High — redesign task or provide mechanical aid",
        )
    };
    Ok(ManualHandlingResult {
        color,
        score: s,
        action,
        method: "non-standard screening",
    })
}
