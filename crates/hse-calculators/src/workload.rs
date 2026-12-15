//! Workload: manhours and full-time equivalents.
use crate::util::{ge, gt, round_to, within};
use crate::Result;

/// Exposure hours.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct ManhoursResult {
    pub regular: f64,
    pub overtime: f64,
    pub total: f64,
}

/// Regular + overtime exposure hours.
pub fn manhours(
    workers: u32,
    hours_per_day: f64,
    days: u32,
    overtime_pct: f64,
) -> Result<ManhoursResult> {
    let reg =
        f64::from(workers) * within("hours_per_day", hours_per_day, 0.0, 24.0)? * f64::from(days);
    let ot = reg * within("overtime_pct", overtime_pct, 0.0, 200.0)? / 100.0;
    Ok(ManhoursResult {
        regular: round_to(reg, 1),
        overtime: round_to(ot, 1),
        total: round_to(reg + ot, 1),
    })
}

/// Full-time equivalents (2 decimals). 2,000 h/FTE matches the OSHA 200,000-hour base.
pub fn fte(total_annual_hours: f64, standard_fte_hours: f64) -> Result<f64> {
    Ok(round_to(
        ge("total_annual_hours", total_annual_hours, 0.0)?
            / gt("standard_fte_hours", standard_fte_hours, 0.0)?,
        2,
    ))
}
