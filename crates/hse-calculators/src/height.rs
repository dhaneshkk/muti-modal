//! Work at height: fall clearance and swing fall.
//!
//! Lengths are typed ([`Length`]): mix metres and feet freely. Results come back in
//! the unit of the lanyard length (fall clearance) or of the horizontal offset (swing
//! fall), unrounded; round when you display them. All heights are measured from the
//! working surface the worker stands on.
//!
//! The clearance model is the usual one for a lanyard with an energy absorber
//! (ANSI/ASSP Z359 practice, OSHA 1926.502(d)(16)): the D-ring falls freely until
//! the lanyard is taut, then by the absorber's deceleration distance and the
//! harness stretch; a safety margin is added below the feet.
use crate::units::Length;
use crate::util::{ge, gt, round_to};
use crate::{HseError, Result};

/// Input to [`fall_clearance`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FallClearanceInput {
    /// Anchor height above the working surface (0 for an anchor at foot level).
    pub anchor_height: Length,
    /// Lanyard length.
    pub lanyard_length: Length,
    /// Energy absorber's maximum deceleration distance (from its label).
    pub deceleration_distance: Length,
    /// D-ring height above the feet (about 1.5 m / 5 ft).
    pub d_ring_height: Length,
    /// Harness stretch and D-ring slide (about 0.3 m / 1 ft).
    pub harness_stretch: Length,
    /// Margin kept below the feet after arrest (often 0.6–1 m / 2–3 ft; from the rule pack).
    pub safety_margin: Length,
    /// Free fall allowed (OSHA 1926.502(d)(16)(iii): 6 ft).
    pub max_free_fall: Length,
    /// Distance from the working surface down to the nearest obstruction, when known.
    pub available_clearance: Option<Length>,
}

/// Result of [`fall_clearance`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FallClearanceResult {
    /// Distance the D-ring falls before the lanyard is taut.
    pub free_fall: Length,
    /// Free fall + deceleration + stretch: how far the feet drop.
    pub total_fall: Length,
    /// Total fall + margin: clearance needed below the working surface.
    pub required_clearance: Length,
    /// Free fall is within `max_free_fall`.
    pub free_fall_ok: bool,
    /// `Some(available ≥ required)` when the available clearance was given.
    pub clearance_ok: Option<bool>,
    /// Findings to show the user.
    pub warnings: Vec<String>,
}

/// Clearance needed below the working surface for a fall arrested by a lanyard.
///
/// Free fall = D-ring height + lanyard − anchor height (0 when the anchor is
/// high enough that the lanyard is already taut).
pub fn fall_clearance(i: &FallClearanceInput) -> Result<FallClearanceResult> {
    let u = i.lanyard_length.unit();
    let anchor = ge("anchor_height", i.anchor_height.in_unit(u), 0.0)?;
    let lanyard = gt("lanyard_length", i.lanyard_length.value(), 0.0)?;
    let decel = ge(
        "deceleration_distance",
        i.deceleration_distance.in_unit(u),
        0.0,
    )?;
    let d_ring = gt("d_ring_height", i.d_ring_height.in_unit(u), 0.0)?;
    let stretch = ge("harness_stretch", i.harness_stretch.in_unit(u), 0.0)?;
    let margin = ge("safety_margin", i.safety_margin.in_unit(u), 0.0)?;
    let max_ff = gt("max_free_fall", i.max_free_fall.in_unit(u), 0.0)?;
    let available = match i.available_clearance {
        Some(a) => Some(ge("available_clearance", a.in_unit(u), 0.0)?),
        None => None,
    };
    let free_fall = (d_ring + lanyard - anchor).max(0.0);
    let total_fall = free_fall + decel + stretch;
    let required = total_fall + margin;
    // a relative tolerance: inputs in feet converted to metres must not fail an exact limit
    let tol = 1e-9 * required.max(1.0);
    let free_fall_ok = free_fall <= max_ff + tol;
    let clearance_ok = available.map(|a| a + tol >= required);
    let len = |v: f64| Length::new(v, u);
    let mut warnings = Vec::new();
    if !free_fall_ok {
        warnings.push(format!(
            "free fall {:.2} exceeds {:.2}: raise the anchor or use a shorter lanyard or a self-retracting lifeline",
            len(free_fall),
            len(max_ff)
        ));
    }
    if clearance_ok == Some(false) {
        warnings.push(format!(
            "clearance {:.2} is less than the {:.2} needed: the worker would strike the level below",
            len(available.unwrap_or_default()),
            len(required)
        ));
    }
    if anchor < d_ring {
        warnings.push("anchor below D-ring height: anchor overhead where possible".to_owned());
    }
    Ok(FallClearanceResult {
        free_fall: len(free_fall),
        total_fall: len(total_fall),
        required_clearance: len(required),
        free_fall_ok,
        clearance_ok,
        warnings,
    })
}

/// Result of [`swing_fall`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SwingFallResult {
    /// Line length from the anchor to the D-ring when the fall starts, √(d² + h²).
    pub line_length: Length,
    /// Extra drop as the worker swings under the anchor: line length − h.
    /// Add it to the fall clearance.
    pub extra_drop: Length,
    /// Angle of the line from vertical, degrees.
    pub angle_deg: f64,
    /// `Some(angle ≤ max)` when the lifeline's maximum swing angle was given.
    pub angle_ok: Option<bool>,
}

/// Swing fall for a taut line (self-retracting lifeline) anchored `horizontal_offset`
/// to the side of the worker and `anchor_above_d_ring` above the D-ring.
pub fn swing_fall(
    horizontal_offset: Length,
    anchor_above_d_ring: Length,
    max_angle_deg: Option<f64>,
) -> Result<SwingFallResult> {
    let u = horizontal_offset.unit();
    let d = ge("horizontal_offset", horizontal_offset.value(), 0.0)?;
    let h = gt("anchor_above_d_ring", anchor_above_d_ring.in_unit(u), 0.0)?;
    let max = match max_angle_deg {
        Some(m) => {
            let m = gt("max_angle_deg", m, 0.0)?;
            if m >= 90.0 {
                return Err(HseError::new("max_angle_deg", "must be < 90"));
            }
            Some(m)
        }
        None => None,
    };
    let line = d.hypot(h);
    let angle = d.atan2(h).to_degrees();
    Ok(SwingFallResult {
        line_length: Length::new(line, u),
        extra_drop: Length::new(line - h, u),
        angle_deg: round_to(angle, 2),
        angle_ok: max.map(|m| angle <= m + 1e-9),
    })
}
