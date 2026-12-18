//! Lifting: sling leg tension and crane load-chart utilisation.
//!
//! Loads and capacities are typed ([`Mass`]) and radii are [`Length`]s: mix kg, t
//! and lb, m and ft. Results come back in the unit of the load, unrounded; round when
//! you display them.
use crate::units::{Length, Mass};
use crate::util::{ge, gt, gt_le, round_to};
use crate::{HseError, Result};

/// How a sling angle is measured.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SlingAngle {
    /// Angle of each leg from the vertical, degrees (0 = straight up).
    FromVertical(f64),
    /// Angle of each leg from the horizontal, degrees (90 = straight up), as on
    /// most rigging charts.
    FromHorizontal(f64),
}

/// Input to [`sling_tension`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SlingInput {
    /// Load on the hook below the master link.
    pub load: Mass,
    /// Number of legs, 1–4.
    pub legs: u8,
    /// Leg angle (all legs at the same angle).
    pub angle: SlingAngle,
    /// For 3- and 4-leg slings: count only two legs as carrying the load
    /// (ASME B30.9 / LEEA practice, since a rigid load rarely shares evenly).
    /// Set `false` only for a load proven to share between all legs.
    pub assume_two_legs_carry: bool,
    /// Working load limit of one leg at 0° from vertical, when known.
    pub leg_wll: Option<Mass>,
    /// Lowest permitted leg angle from horizontal, degrees (ASME B30.9: 30; from the rule pack).
    pub min_angle_from_horizontal_deg: f64,
}

/// Result of [`sling_tension`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SlingResult {
    /// Legs counted as carrying the load.
    pub bearing_legs: u8,
    /// Angle of each leg from the vertical, degrees.
    pub angle_from_vertical_deg: f64,
    /// Load factor 1 / cos(angle from vertical).
    pub load_factor: f64,
    /// Tension in each bearing leg (load × load factor / bearing legs), in the load's unit.
    pub leg_tension: Mass,
    /// `Some(leg tension / leg WLL × 100)` when the WLL was given.
    pub utilisation_pct: Option<f64>,
    /// Leg is at least `min_angle_from_horizontal_deg` from the horizontal.
    pub angle_permitted: bool,
    /// Findings to show the user.
    pub warnings: Vec<String>,
}

/// Tension in each leg of a multi-leg sling: T = W / (n · cos θ), θ from vertical.
///
/// Because cos θ ≤ 1, T ≥ W / n for every angle (proved in
/// `proofs/HseLifting.lean`, theorem `tension_ge_share`).
pub fn sling_tension(i: &SlingInput) -> Result<SlingResult> {
    let unit = i.load.unit();
    let load = gt("load", i.load.value(), 0.0)?;
    if !(1..=4).contains(&i.legs) {
        return Err(HseError::new(
            "legs",
            format!("must be an integer in [1, 4], got {}", i.legs),
        ));
    }
    let from_vertical = match i.angle {
        SlingAngle::FromVertical(a) => ge("angle", a, 0.0)?,
        SlingAngle::FromHorizontal(a) => 90.0 - gt_le("angle", a, 0.0, 90.0)?,
    };
    if !(0.0..90.0).contains(&from_vertical) {
        return Err(HseError::new(
            "angle",
            "leg must be above the horizontal (0–90° from vertical, exclusive)",
        ));
    }
    if i.legs == 1 && from_vertical > 0.0 {
        return Err(HseError::new(
            "angle",
            "a single leg hangs vertically: angle must be 0 from vertical",
        ));
    }
    let bearing = if i.legs >= 3 && i.assume_two_legs_carry {
        2
    } else {
        i.legs
    };
    let factor = 1.0 / from_vertical.to_radians().cos();
    let tension = load * factor / f64::from(bearing);
    let utilisation = match i.leg_wll {
        Some(w) => Some(round_to(
            100.0 * tension / gt("leg_wll", w.in_unit(unit), 0.0)?,
            1,
        )),
        None => None,
    };
    let min_h = gt_le(
        "min_angle_from_horizontal_deg",
        i.min_angle_from_horizontal_deg,
        0.0,
        90.0,
    )?;
    let angle_permitted = from_vertical <= 90.0 - min_h + 1e-9;
    let mut warnings = Vec::new();
    if !angle_permitted {
        warnings.push(format!(
            "legs at {}° from horizontal: below the {min_h}° minimum; use longer legs or a spreader beam",
            round_to(90.0 - from_vertical, 1)
        ));
    }
    if utilisation.is_some_and(|u| u > 100.0) {
        warnings.push("leg tension exceeds the leg WLL".to_owned());
    }
    if i.legs >= 3 && !i.assume_two_legs_carry {
        warnings.push("tension assumes the load shares evenly between all legs".to_owned());
    }
    Ok(SlingResult {
        bearing_legs: bearing,
        angle_from_vertical_deg: round_to(from_vertical, 2),
        load_factor: round_to(factor, 3),
        leg_tension: Mass::new(tension, unit),
        utilisation_pct: utilisation,
        angle_permitted,
        warnings,
    })
}

/// One row of a crane load chart.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ChartRow {
    /// Load radius.
    pub radius: Length,
    /// Rated capacity at that radius for this configuration (boom, counterweight, outriggers).
    pub capacity: Mass,
}

/// Input to [`crane_utilisation`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CraneLiftInput {
    /// The load itself.
    pub load: Mass,
    /// Slings, shackles, spreader beam.
    pub rigging: Mass,
    /// Hook block and anything else the chart says to deduct (stowed jib, ...).
    pub hook_block_and_deductions: Mass,
    /// Planned radius (the largest radius in the lift).
    pub radius: Length,
    /// The chart for this configuration: radii strictly increasing, capacities not increasing.
    pub chart: Vec<ChartRow>,
    /// Utilisation above which the lift is critical (from the rule pack; 75 % is common).
    pub critical_threshold_pct: f64,
}

/// Lift category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LiftCategory {
    /// At or below the critical threshold.
    Routine,
    /// Above the critical threshold, within capacity: needs a critical lift plan.
    Critical,
    /// Above 100 % of rated capacity: do not lift.
    Overload,
}

/// Result of [`crane_utilisation`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct CraneLiftResult {
    /// Load + rigging + hook block and deductions, in the load's unit.
    pub gross_load: Mass,
    /// Chart radius used: the smallest chart radius at or beyond the planned radius.
    pub chart_radius: Length,
    /// Rated capacity at `chart_radius`.
    pub capacity: Mass,
    /// Gross load / capacity × 100.
    pub utilisation_pct: f64,
    /// Category from the threshold.
    pub category: LiftCategory,
}

/// Utilisation of a crane's rated capacity. Between chart radii the capacity of
/// the next larger radius is used (no interpolation), as chart notes require.
pub fn crane_utilisation(i: &CraneLiftInput) -> Result<CraneLiftResult> {
    let unit = i.load.unit();
    let load = gt("load", i.load.value(), 0.0)?;
    let rigging = ge("rigging", i.rigging.in_unit(unit), 0.0)?;
    let hook = ge(
        "hook_block_and_deductions",
        i.hook_block_and_deductions.in_unit(unit),
        0.0,
    )?;
    gt("radius", i.radius.si(), 0.0)?;
    let radius = i.radius;
    let threshold = gt("critical_threshold_pct", i.critical_threshold_pct, 0.0)?;
    if threshold > 100.0 {
        return Err(HseError::new("critical_threshold_pct", "must be <= 100"));
    }
    if i.chart.is_empty() {
        return Err(HseError::new("chart", "needs at least one row"));
    }
    for (k, r) in i.chart.iter().enumerate() {
        gt(&format!("chart[{k}].radius"), r.radius.si(), 0.0)?;
        gt(&format!("chart[{k}].capacity"), r.capacity.si(), 0.0)?;
        if k > 0 {
            let p = i.chart[k - 1];
            if r.radius <= p.radius {
                return Err(HseError::new(
                    format!("chart[{k}].radius"),
                    "radii must be strictly increasing",
                ));
            }
            if r.capacity > p.capacity {
                return Err(HseError::new(
                    format!("chart[{k}].capacity"),
                    "capacity must not increase with radius",
                ));
            }
        }
    }
    let first = i.chart[0];
    if radius < first.radius {
        return Err(HseError::new(
            "radius",
            format!("inside the chart's minimum radius {:.2}", first.radius),
        ));
    }
    let Some(row) = i.chart.iter().find(|r| r.radius >= radius) else {
        return Err(HseError::new(
            "radius",
            "beyond the chart's maximum radius: lift not permitted",
        ));
    };
    let gross = load + rigging + hook;
    let u = 100.0 * gross / row.capacity.in_unit(unit);
    let category = if u > 100.0 {
        LiftCategory::Overload
    } else if u > threshold {
        LiftCategory::Critical
    } else {
        LiftCategory::Routine
    };
    Ok(CraneLiftResult {
        gross_load: Mass::new(gross, unit),
        chart_radius: row.radius,
        capacity: row.capacity,
        utilisation_pct: round_to(u, 1),
        category,
    })
}
