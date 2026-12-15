//! Incident rates: OSHA 29 CFR 1904 (per 200,000 h), ILO (per 1,000,000 h),
//! NCCI experience modification, OSHA $afety Pays, Heinrich/Bird pyramids.
use crate::util::{ge, gt, gt_le, round_to, thousands, within};
use crate::{Date, HseError, Result};

/// 100 FTE × 40 h × 50 weeks (OSHA 300A rates).
pub const OSHA_BASE: u32 = 200_000;
/// ILO frequency-rate base (per million hours worked).
pub const ILO_BASE: u32 = 1_000_000;

/// A rate per exposure base.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RateResult {
    /// Rate, rounded to 3 decimals.
    pub rate: f64,
    /// Exposure base (hours).
    pub base: u32,
    /// Human-readable formula with the inputs substituted.
    pub formula: String,
}

fn rate(count: u64, hours_worked: f64, base: u32) -> Result<RateResult> {
    let h = gt("hours_worked", hours_worked, 0.0)?; // 0 hours is an error, not a perfect score
    #[allow(clippy::cast_precision_loss)]
    let r = count as f64 * f64::from(base) / h;
    Ok(RateResult {
        rate: round_to(r, 3),
        base,
        formula: format!(
            "({count} × {}) ÷ {}",
            thousands(f64::from(base)),
            thousands(h)
        ),
    })
}

/// TRIR — OSHA recordable cases per 200,000 h.
pub fn trir(recordable_incidents: u64, hours_worked: f64) -> Result<RateResult> {
    rate(recordable_incidents, hours_worked, OSHA_BASE)
}

/// LTIR — days-away cases (29 CFR 1904.7(b)(3)) per 200,000 h.
pub fn ltir(lost_time_incidents: u64, hours_worked: f64) -> Result<RateResult> {
    rate(lost_time_incidents, hours_worked, OSHA_BASE)
}

/// DART — days away / restricted / transferred cases per 200,000 h.
pub fn dart(dart_cases: u64, hours_worked: f64) -> Result<RateResult> {
    rate(dart_cases, hours_worked, OSHA_BASE)
}

/// LTIFR — lost-time injuries per 1,000,000 h (ILO base; ISO 45001 does not define it).
pub fn ltifr(lost_time_injuries: u64, hours_worked: f64) -> Result<RateResult> {
    rate(lost_time_injuries, hours_worked, ILO_BASE)
}

/// Accident frequency rate per 1,000,000 h (ILO / IOGP convention).
pub fn frequency_rate(accidents: u64, hours_worked: f64) -> Result<RateResult> {
    rate(accidents, hours_worked, ILO_BASE)
}

/// Exposure base for [`severity_rate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RateBase {
    /// 200,000 h.
    Osha,
    /// 1,000,000 h.
    Ilo,
}

/// Days lost per exposure base.
pub fn severity_rate(days_lost: u64, hours_worked: f64, base: RateBase) -> Result<RateResult> {
    rate(
        days_lost,
        hours_worked,
        if base == RateBase::Ilo {
            ILO_BASE
        } else {
            OSHA_BASE
        },
    )
}

/// NCCI experience-rating inputs. `weight` (W) and `ballast` (B) come from the
/// NCCI tables for the employer's expected losses and state.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EmrInput {
    /// Ap — actual primary losses.
    pub actual_primary: f64,
    /// Ae — actual excess losses.
    pub actual_excess: f64,
    /// E — total expected losses.
    pub expected_losses: f64,
    /// Ep — expected primary losses (≤ E).
    pub expected_primary: f64,
    /// W — weighting value, 0–1.
    pub weight: f64,
    /// B — ballast value.
    pub ballast: f64,
}

/// EMR band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum EmrBand {
    /// ≤ 0.75
    Excellent,
    /// ≤ 0.95
    Good,
    /// ≤ 1.05
    Neutral,
    /// > 1.05
    Poor,
}

/// Experience modification result.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct EmrResult {
    /// Experience mod, 2 decimals.
    pub emr: f64,
    /// Band.
    pub band: EmrBand,
}

/// NCCI: `Mod = (Ap + W·Ae + (1−W)·Ee + B) / (E + B)`, `Ee = E − Ep`.
pub fn emr(i: &EmrInput) -> Result<EmrResult> {
    let ap = ge("actual_primary", i.actual_primary, 0.0)?;
    let ae = ge("actual_excess", i.actual_excess, 0.0)?;
    let e = gt("expected_losses", i.expected_losses, 0.0)?;
    let ep = within("expected_primary", i.expected_primary, 0.0, e)?;
    let w = within("weight", i.weight, 0.0, 1.0)?;
    let b = ge("ballast", i.ballast, 0.0)?;
    let ee = e - ep;
    let emr = round_to((ap + w * ae + (1.0 - w) * ee + b) / (e + b), 2);
    let band = if emr <= 0.75 {
        EmrBand::Excellent
    } else if emr <= 0.95 {
        EmrBand::Good
    } else if emr <= 1.05 {
        EmrBand::Neutral
    } else {
        EmrBand::Poor
    };
    Ok(EmrResult { emr, band })
}

/// OSHA $afety Pays cost estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct IncidentCostResult {
    /// Direct cost.
    pub direct: f64,
    /// Indirect-cost multiplier for the direct-cost band.
    pub indirect_multiplier: f64,
    /// Indirect cost.
    pub indirect: f64,
    /// Direct + indirect.
    pub total: f64,
    /// Sales needed to cover the total at the given margin.
    pub revenue_needed: f64,
}

/// OSHA $afety Pays: multiplier by size of the DIRECT cost
/// ($0–2,999 → 4.5; 3,000–4,999 → 1.6; 5,000–9,999 → 1.2; ≥10,000 → 1.1).
pub fn incident_cost(direct_cost: f64, profit_margin_pct: f64) -> Result<IncidentCostResult> {
    let d = ge("direct_cost", direct_cost, 0.0)?;
    let m = gt_le("profit_margin_pct", profit_margin_pct, 0.0, 100.0)? / 100.0;
    let mult = if d < 3000.0 {
        4.5
    } else if d < 5000.0 {
        1.6
    } else if d < 10_000.0 {
        1.2
    } else {
        1.1
    };
    let indirect = d * mult;
    let total = d + indirect;
    Ok(IncidentCostResult {
        direct: round_to(d, 2),
        indirect_multiplier: mult,
        indirect: round_to(indirect, 2),
        total: round_to(total, 2),
        revenue_needed: round_to(total / m, 2),
    })
}

/// Accident-pyramid model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PyramidModel {
    /// 1 : 29 : 300 (major : minor : no-injury).
    Heinrich,
    /// 1 : 10 : 30 : 600 (serious : minor : property damage : near miss).
    Bird,
}

/// Near-miss reporting gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum ReportingGap {
    /// ≥ 80 % of expected near misses reported.
    Good,
    /// 40–80 %.
    Moderate,
    /// < 40 %.
    Poor,
    /// No serious events — ratio undefined.
    NotApplicable,
}

/// Pyramid comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PyramidResult {
    /// Model used.
    pub model: PyramidModel,
    /// Expected minor injuries.
    pub expected_minor: u64,
    /// Expected near misses.
    pub expected_near_miss: u64,
    /// Reported ÷ expected near misses (None when undefined).
    pub near_miss_ratio: Option<f64>,
    /// Gap band.
    pub reporting_gap: ReportingGap,
}

/// Heinrich or Bird pyramid comparison of near-miss reporting.
pub fn pyramid(
    serious_injuries: u64,
    minor_injuries: u64,
    near_misses: u64,
    model: PyramidModel,
) -> PyramidResult {
    let _ = minor_injuries; // part of the record; the gap is judged on near misses
    let (minor_k, nm_k) = match model {
        PyramidModel::Bird => (10, 600),
        PyramidModel::Heinrich => (29, 300),
    };
    if serious_injuries == 0 {
        return PyramidResult {
            model,
            expected_minor: 0,
            expected_near_miss: 0,
            near_miss_ratio: None,
            reporting_gap: ReportingGap::NotApplicable,
        };
    }
    #[allow(clippy::cast_precision_loss)]
    let ratio = near_misses as f64 / (serious_injuries * nm_k) as f64;
    let reporting_gap = if ratio >= 0.8 {
        ReportingGap::Good
    } else if ratio >= 0.4 {
        ReportingGap::Moderate
    } else {
        ReportingGap::Poor
    };
    PyramidResult {
        model,
        expected_minor: serious_injuries * minor_k,
        expected_near_miss: serious_injuries * nm_k,
        near_miss_ratio: Some(round_to(ratio, 3)),
        reporting_gap,
    }
}

/// Time since the last incident.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SafeDaysResult {
    /// Whole days.
    pub days: u64,
    /// Whole weeks.
    pub weeks: u64,
    /// Whole months (30.44-day).
    pub months: u64,
    /// Years, 2 decimals.
    pub years: f64,
}

/// Days since the last recordable incident. `as_of = None` uses today (UTC).
pub fn safe_days(last_incident: Date, as_of: Option<Date>) -> Result<SafeDaysResult> {
    let now = as_of.unwrap_or_else(Date::today_utc);
    let diff = now.to_days() - last_incident.to_days();
    let days =
        u64::try_from(diff).map_err(|_| HseError::new("as_of", "is before last_incident"))?;
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    Ok(SafeDaysResult {
        days,
        weeks: days / 7,
        months: (days as f64 / 30.44) as u64,
        years: round_to(days as f64 / 365.25, 2),
    })
}

/// One incident's lost and restricted days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LostDaysIncident {
    /// Days away from work.
    pub days_away: u32,
    /// Days on restricted duty.
    pub days_restricted: u32,
}

/// Working days lost.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LostDaysResult {
    /// Away + restricted days.
    pub total_lost: u64,
    /// Away + restricted × multiplier, 1 decimal.
    pub full_day_equivalents: f64,
}

/// Working days lost; restricted days weighted by `restricted_multiplier` (0–1).
pub fn working_days_lost(
    incidents: &[LostDaysIncident],
    restricted_multiplier: f64,
) -> Result<LostDaysResult> {
    let rm = within("restricted_multiplier", restricted_multiplier, 0.0, 1.0)?;
    let mut total = 0_u64;
    let mut fde = 0.0;
    for i in incidents {
        total += u64::from(i.days_away) + u64::from(i.days_restricted);
        fde += f64::from(i.days_away) + f64::from(i.days_restricted) * rm;
    }
    Ok(LostDaysResult {
        total_lost: total,
        full_day_equivalents: round_to(fde, 1),
    })
}
