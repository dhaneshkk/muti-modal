//! Occupational exposure: noise (OSHA / ACGIH / EU), vibration, COSHH Essentials.
use crate::util::{ge, round_to, within};
use crate::{HseError, Result};

// ---------------------------------------------------------------------------
// Noise
// ---------------------------------------------------------------------------

/// One period at a steady level.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct NoiseSegment {
    /// Equivalent level, dBA.
    pub leq: f64,
    /// Duration, hours.
    pub hours: f64,
}

/// Which noise rules to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum NoiseStandard {
    /// OSHA 29 CFR 1910.95: 90 dBA criterion, 5 dB exchange.
    Osha,
    /// ACGIH TLV: 85 dBA criterion, 3 dB exchange.
    Acgih,
    /// EU 2003/10/EC: LEX,8h with action values 80/85 and ELV 87 dB(A).
    Eu,
}

/// Noise result; the fields depend on the standard.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum NoiseResult {
    /// OSHA 29 CFR 1910.95 (Appendix A).
    Osha {
        /// Dose counting levels ≥ 90 dBA, %.
        dose_pel_pct: f64,
        /// Dose counting levels ≥ 80 dBA, %.
        dose_action_pct: f64,
        /// TWA from the PEL dose (None if no level ≥ 90 dBA).
        twa_pel_db: Option<f64>,
        /// TWA from the action-level dose.
        twa_action_db: Option<f64>,
        /// Action-level dose ≥ 50 % (TWA ≥ 85 dBA).
        action_level_exceeded: bool,
        /// PEL dose > 100 % (TWA > 90 dBA).
        limit_exceeded: bool,
        /// Any continuous level above 115 dBA.
        ceiling_115dba_exceeded: bool,
    },
    /// ACGIH TLV.
    Acgih {
        /// Dose counting levels ≥ 80 dBA, %.
        dose_pct: f64,
        /// TWA (None if dose is 0).
        twa_db: Option<f64>,
        /// Dose > 100 %.
        limit_exceeded: bool,
    },
    /// EU 2003/10/EC.
    Eu {
        /// Daily exposure level LEX,8h, dB(A).
        lex_8h_db: f64,
        /// LEX,8h ≥ 80.
        lower_action_exceeded: bool,
        /// LEX,8h ≥ 85.
        upper_action_exceeded: bool,
        /// LEX,8h > 87 before hearing protection (the ELV is judged WITH protection).
        elv_exceeded_unprotected: bool,
    },
}

fn osha_t(level: f64) -> f64 {
    8.0 / 2f64.powf((level - 90.0) / 5.0)
}

fn opt_twa(criterion: f64, q: f64, dose: f64) -> Option<f64> {
    (dose > 0.0).then(|| round_to(criterion + q * dose.log2(), 1))
}

/// Daily noise exposure over several segments.
pub fn noise_exposure(segments: &[NoiseSegment], standard: NoiseStandard) -> Result<NoiseResult> {
    if segments.is_empty() {
        return Err(HseError::new("segments", "must not be empty"));
    }
    let mut segs = Vec::with_capacity(segments.len());
    for (k, s) in segments.iter().enumerate() {
        segs.push((
            within(&format!("segments[{k}].leq"), s.leq, 0.0, 160.0)?,
            within(&format!("segments[{k}].hours"), s.hours, 0.0, 24.0)?,
        ));
    }
    Ok(match standard {
        NoiseStandard::Osha => {
            let d_pel: f64 = segs
                .iter()
                .filter(|(l, _)| *l >= 90.0)
                .map(|(l, h)| h / osha_t(*l))
                .sum();
            let d_al: f64 = segs
                .iter()
                .filter(|(l, _)| *l >= 80.0)
                .map(|(l, h)| h / osha_t(*l))
                .sum();
            NoiseResult::Osha {
                dose_pel_pct: round_to(100.0 * d_pel, 1),
                dose_action_pct: round_to(100.0 * d_al, 1),
                twa_pel_db: opt_twa(90.0, 5.0, d_pel),
                twa_action_db: opt_twa(90.0, 5.0, d_al),
                action_level_exceeded: d_al >= 0.5,
                limit_exceeded: d_pel > 1.0,
                ceiling_115dba_exceeded: segs.iter().any(|(l, h)| *l > 115.0 && *h > 0.0),
            }
        }
        NoiseStandard::Acgih => {
            let d: f64 = segs
                .iter()
                .filter(|(l, _)| *l >= 80.0)
                .map(|(l, h)| h / (8.0 / 2f64.powf((l - 85.0) / 3.0)))
                .sum();
            NoiseResult::Acgih {
                dose_pct: round_to(100.0 * d, 1),
                twa_db: opt_twa(85.0, 3.0, d),
                limit_exceeded: d > 1.0,
            }
        }
        NoiseStandard::Eu => {
            let e: f64 = segs
                .iter()
                .map(|(l, h)| (h / 8.0) * 10f64.powf(l / 10.0))
                .sum();
            let lex = if e > 0.0 { 10.0 * e.log10() } else { 0.0 };
            NoiseResult::Eu {
                lex_8h_db: round_to(lex, 1),
                lower_action_exceeded: lex >= 80.0,
                upper_action_exceeded: lex >= 85.0,
                elv_exceeded_unprotected: lex > 87.0,
            }
        }
    })
}

/// Single-segment convenience wrapper for [`noise_exposure`].
pub fn noise_dose(leq: f64, hours: f64, standard: NoiseStandard) -> Result<NoiseResult> {
    noise_exposure(&[NoiseSegment { leq, hours }], standard)
}

// ---------------------------------------------------------------------------
// Vibration
// ---------------------------------------------------------------------------

/// Daily vibration exposure A(8).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct VibrationResult {
    /// A(8), m/s².
    pub a8: f64,
    /// A(8) ≥ exposure action value.
    pub action_value_exceeded: bool,
    /// A(8) ≥ exposure limit value.
    pub limit_value_exceeded: bool,
    /// Exposure action value, m/s².
    pub eav: f64,
    /// Exposure limit value, m/s².
    pub elv: f64,
}

/// Hand-arm A(8) = a_hv·√(T/8); EAV 2.5, ELV 5.0 m/s² (2002/44/EC, ISO 5349-1).
pub fn hav(vibration_ms2: f64, exposure_hours: f64) -> Result<VibrationResult> {
    let a = ge("vibration_ms2", vibration_ms2, 0.0)?;
    let t = within("exposure_hours", exposure_hours, 0.0, 24.0)?;
    let a8 = a * (t / 8.0).sqrt();
    Ok(VibrationResult {
        a8: round_to(a8, 2),
        action_value_exceeded: a8 >= 2.5,
        limit_value_exceeded: a8 >= 5.0,
        eav: 2.5,
        elv: 5.0,
    })
}

/// Whole-body vibration axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Axis {
    /// Fore-aft (k = 1.4).
    X,
    /// Lateral (k = 1.4).
    Y,
    /// Vertical (k = 1.0).
    Z,
}

/// Whole-body A(8) per axis; EAV 0.5, ELV 1.15 m/s² (2002/44/EC, ISO 2631-1).
/// Assess all three axes and use the highest.
pub fn wbv(vibration_ms2: f64, exposure_hours: f64, axis: Axis) -> Result<VibrationResult> {
    let a = ge("vibration_ms2", vibration_ms2, 0.0)?;
    let t = within("exposure_hours", exposure_hours, 0.0, 24.0)?;
    let k = if axis == Axis::Z { 1.0 } else { 1.4 };
    let a8 = k * a * (t / 8.0).sqrt();
    Ok(VibrationResult {
        a8: round_to(a8, 3),
        action_value_exceeded: a8 >= 0.5,
        limit_value_exceeded: a8 >= 1.15,
        eav: 0.5,
        elv: 1.15,
    })
}

// ---------------------------------------------------------------------------
// COSHH Essentials (HSG193; HSE "technical basis", Appendix 2 Table 1)
// ---------------------------------------------------------------------------

/// Control approach for solids: `[hazard A..D][amount S/M/L][dustiness L/M/H]`.
pub const COSHH_SOLID: [[[u8; 3]; 3]; 4] = [
    [[1, 1, 1], [1, 1, 1], [1, 2, 2]],
    [[1, 1, 1], [1, 2, 2], [1, 3, 3]],
    [[1, 1, 2], [2, 3, 3], [2, 4, 4]],
    [[2, 2, 3], [3, 4, 4], [3, 4, 4]],
];
/// Control approach for liquids: `[hazard A..D][amount S/M/L][volatility L/M/H]`.
pub const COSHH_LIQUID: [[[u8; 3]; 3]; 4] = [
    [[1, 1, 1], [1, 1, 2], [1, 1, 2]],
    [[1, 1, 1], [1, 2, 2], [1, 2, 3]],
    [[1, 2, 2], [2, 3, 3], [2, 4, 4]],
    [[2, 3, 3], [3, 4, 4], [3, 4, 4]],
];

/// COSHH hazard group (A lowest … E highest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum HazardGroup {
    A,
    B,
    C,
    D,
    E,
}

/// Amount in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Quantity {
    /// Grams / millilitres.
    Small,
    /// Kilograms / litres.
    Medium,
    /// Tonnes / cubic metres.
    Large,
}

/// Dustiness (solids) or volatility (liquids).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum Airborne {
    Low,
    Medium,
    High,
}

/// Physical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum Form {
    Solid,
    Liquid,
}

/// COSHH Essentials result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CoshhResult {
    /// Control approach 1–4.
    pub control_approach: u8,
    /// What the approach means.
    pub description: &'static str,
    /// Set when the substance is also in group S.
    pub skin_hazard_note: Option<&'static str>,
}

/// COSHH Essentials lookup. Group E is always approach 4.
pub fn coshh(
    hazard: HazardGroup,
    quantity: Quantity,
    airborne: Airborne,
    form: Form,
    skin_hazard_s: bool,
) -> CoshhResult {
    let q = quantity as usize;
    let v = airborne as usize;
    let ca = match hazard {
        HazardGroup::E => 4,
        h => {
            let table = if form == Form::Solid {
                &COSHH_SOLID
            } else {
                &COSHH_LIQUID
            };
            table[h as usize][q][v]
        }
    };
    let description = match ca {
        1 => "Approach 1: General ventilation",
        2 => "Approach 2: Engineering control (LEV)",
        3 => "Approach 3: Containment",
        _ => "Approach 4: Special — seek expert advice",
    };
    CoshhResult {
        control_approach: ca,
        description,
        skin_hazard_note: skin_hazard_s.then_some("Group S: also apply skin/eye protection sheets"),
    }
}
