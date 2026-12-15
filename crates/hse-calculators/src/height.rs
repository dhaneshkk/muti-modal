//! Work at height: fall clearance and swing fall.
//!
//! Lengths are in any one unit (metres or feet); results come back in the same
//! unit. All heights are measured from the working surface the worker stands on.
//!
//! The clearance model is the usual one for a lanyard with an energy absorber
//! (ANSI/ASSP Z359 practice, OSHA 1926.502(d)(16)): the D-ring falls freely until
//! the lanyard is taut, then by the absorber's deceleration distance and the
//! harness stretch; a safety margin is added below the feet.
use crate::util::{ge, gt, round_to};
use crate::{HseError, Result};

/// Input to [`fall_clearance`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FallClearanceInput {
    /// Anchor height above the working surface (0 for an anchor at foot level).
    pub anchor_height: f64,
    /// Lanyard length.
    pub lanyard_length: f64,
    /// Energy absorber's maximum deceleration distance (from its label).
    pub deceleration_distance: f64,
    /// D-ring height above the feet (about 1.5 m / 5 ft).
    pub d_ring_height: f64,
    /// Harness stretch and D-ring slide (about 0.3 m / 1 ft).
    pub harness_stretch: f64,
    /// Margin kept below the feet after arrest (often 0.6–1 m / 2–3 ft; from the rule pack).
    pub safety_margin: f64,
    /// Free fall allowed (OSHA 1926.502(d)(16)(iii): 6 ft / 1.8 m).
    pub max_free_fall: f64,
    /// Distance from the working surface down to the nearest obstruction, when known.
    pub available_clearance: Option<f64>,
}

/// Result of [`fall_clearance`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FallClearanceResult {
    /// Distance the D-ring falls before the lanyard is taut.
    pub free_fall: f64,
    /// Free fall + deceleration + stretch: how far the feet drop.
    pub total_fall: f64,
    /// Total fall + margin: clearance needed below the working surface.
    pub required_clearance: f64,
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
    let anchor = ge("anchor_height", i.anchor_height, 0.0)?;
    let lanyard = gt("lanyard_length", i.lanyard_length, 0.0)?;
    let decel = ge("deceleration_distance", i.deceleration_distance, 0.0)?;
    let d_ring = gt("d_ring_height", i.d_ring_height, 0.0)?;
    let stretch = ge("harness_stretch", i.harness_stretch, 0.0)?;
    let margin = ge("safety_margin", i.safety_margin, 0.0)?;
    let max_ff = gt("max_free_fall", i.max_free_fall, 0.0)?;
    let available = match i.available_clearance {
        Some(a) => Some(ge("available_clearance", a, 0.0)?),
        None => None,
    };
    let free_fall = (d_ring + lanyard - anchor).max(0.0);
    let total_fall = free_fall + decel + stretch;
    let required = total_fall + margin;
    let free_fall_ok = free_fall <= max_ff + 1e-9;
    let clearance_ok = available.map(|a| a + 1e-9 >= required);
    let mut warnings = Vec::new();
    if !free_fall_ok {
        warnings.push(format!(
            "free fall {} exceeds {}: raise the anchor or use a shorter lanyard or a self-retracting lifeline",
            round_to(free_fall, 2),
            max_ff
        ));
    }
    if clearance_ok == Some(false) {
        warnings.push(format!(
            "clearance {} is less than the {} needed: the worker would strike the level below",
            available.unwrap_or_default(),
            round_to(required, 2)
        ));
    }
    if anchor < d_ring {
        warnings.push("anchor below D-ring height: anchor overhead where possible".to_owned());
    }
    Ok(FallClearanceResult {
        free_fall: round_to(free_fall, 3),
        total_fall: round_to(total_fall, 3),
        required_clearance: round_to(required, 3),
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
    pub line_length: f64,
    /// Extra drop as the worker swings under the anchor: line length − h.
    /// Add it to the fall clearance.
    pub extra_drop: f64,
    /// Angle of the line from vertical, degrees.
    pub angle_deg: f64,
    /// `Some(angle ≤ max)` when the lifeline's maximum swing angle was given.
    pub angle_ok: Option<bool>,
}

/// Swing fall for a taut line (self-retracting lifeline) anchored `horizontal_offset`
/// to the side of the worker and `anchor_above_d_ring` above the D-ring.
pub fn swing_fall(
    horizontal_offset: f64,
    anchor_above_d_ring: f64,
    max_angle_deg: Option<f64>,
) -> Result<SwingFallResult> {
    let d = ge("horizontal_offset", horizontal_offset, 0.0)?;
    let h = gt("anchor_above_d_ring", anchor_above_d_ring, 0.0)?;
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
        line_length: round_to(line, 3),
        extra_drop: round_to(line - h, 3),
        angle_deg: round_to(angle, 2),
        angle_ok: max.map(|m| angle <= m + 1e-9),
    })
}
