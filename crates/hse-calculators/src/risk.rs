//! Risk: L×S matrix, reduction, composite KPI and stress screen.
use crate::util::{ge, gt, round_to, within};
use crate::{HseError, Result};

/// Matrix size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum MatrixSize {
    FourByFour,
    #[default]
    FiveByFive,
}

/// Risk band, ordered from `Low` to `Extreme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum RiskBand {
    Low,
    Medium,
    High,
    Extreme,
}

/// Matrix result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct RiskMatrixResult {
    pub score: u8,
    pub band: RiskBand,
    pub action: &'static str,
}

/// L × S with generic bands. Company matrices (Aramco, ADNOC, QatarEnergy…)
/// differ — align bands with the client's procedure.
pub fn risk_matrix(likelihood: u8, severity: u8, size: MatrixSize) -> Result<RiskMatrixResult> {
    let (n, cuts) = match size {
        MatrixSize::FiveByFive => (5, (4, 9, 16)),
        MatrixSize::FourByFour => (4, (3, 6, 9)),
    };
    for (name, v) in [("likelihood", likelihood), ("severity", severity)] {
        if !(1..=n).contains(&v) {
            return Err(HseError::new(
                name,
                format!("must be an integer in [1, {n}], got {v}"),
            ));
        }
    }
    let s = likelihood * severity;
    let (band, action) = if s <= cuts.0 {
        (RiskBand::Low, "Acceptable — monitor")
    } else if s <= cuts.1 {
        (RiskBand::Medium, "Tolerable — controls, ALARP")
    } else if s <= cuts.2 {
        (RiskBand::High, "Reduce risk before work proceeds")
    } else {
        (RiskBand::Extreme, "Intolerable — stop work, escalate")
    };
    Ok(RiskMatrixResult {
        score: s,
        band,
        action,
    })
}

/// Residual-risk reduction.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct RiskReductionResult {
    pub reduction_pct: f64,
    /// Reduction ≥ 50 %.
    pub effective: bool,
}

/// Pre- vs post-control reduction.
pub fn risk_reduction(pre_score: f64, post_score: f64) -> Result<RiskReductionResult> {
    let pre = gt("pre_score", pre_score, 0.0)?;
    let post = ge("post_score", post_score, 0.0)?;
    let red = (pre - post) / pre * 100.0;
    Ok(RiskReductionResult {
        reduction_pct: round_to(red, 1),
        effective: red >= 50.0,
    })
}

/// Composite KPI input. Weights are a house choice, not a standard.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct SafetyScoreInput {
    pub trir: Option<f64>,
    pub ltifr: Option<f64>,
    pub ltifr_target: f64,
    pub near_miss_per_recordable: Option<f64>,
    pub near_miss_target: f64,
    pub training_complete_pct: Option<f64>,
    pub audit_compliance_pct: Option<f64>,
}

impl Default for SafetyScoreInput {
    fn default() -> Self {
        Self {
            trir: None,
            ltifr: None,
            ltifr_target: 1.0,
            near_miss_per_recordable: None,
            near_miss_target: 10.0,
            training_complete_pct: None,
            audit_compliance_pct: None,
        }
    }
}

/// Letter grade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum Grade {
    A,
    B,
    C,
    D,
    F,
}

/// Composite KPI.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SafetyScoreResult {
    /// Weighted score 0–100.
    pub score: f64,
    /// Grade.
    pub grade: Grade,
    /// Component scores (name, 0–100).
    pub components: Vec<(&'static str, f64)>,
    /// Always `"non-standard composite KPI"`.
    pub method: &'static str,
}

/// Internal composite KPI with A–F grade.
pub fn safety_score(i: &SafetyScoreInput) -> Result<SafetyScoreResult> {
    let mut comp: Vec<(&'static str, f64, f64)> = Vec::new();
    if let Some(t) = i.trir {
        comp.push(("trir", (100.0 - 20.0 * ge("trir", t, 0.0)?).max(0.0), 25.0));
    }
    if let Some(l) = i.ltifr {
        let over = (ge("ltifr", l, 0.0)? - i.ltifr_target).max(0.0);
        comp.push(("ltifr", (100.0 - 20.0 * over).max(0.0), 20.0));
    }
    if let Some(nm) = i.near_miss_per_recordable {
        let target = gt("near_miss_target", i.near_miss_target, 0.0)?;
        comp.push((
            "near_miss",
            (100.0 * ge("near_miss_per_recordable", nm, 0.0)? / target).min(100.0),
            20.0,
        ));
    }
    if let Some(t) = i.training_complete_pct {
        comp.push((
            "training",
            within("training_complete_pct", t, 0.0, 100.0)?,
            20.0,
        ));
    }
    if let Some(a) = i.audit_compliance_pct {
        comp.push((
            "audit",
            within("audit_compliance_pct", a, 0.0, 100.0)?,
            15.0,
        ));
    }
    if comp.is_empty() {
        return Err(HseError::new("components", "give at least one component"));
    }
    let score = comp.iter().map(|(_, s, w)| s * w).sum::<f64>()
        / comp.iter().map(|(_, _, w)| w).sum::<f64>();
    let grade = if score >= 90.0 {
        Grade::A
    } else if score >= 80.0 {
        Grade::B
    } else if score >= 70.0 {
        Grade::C
    } else if score >= 60.0 {
        Grade::D
    } else {
        Grade::F
    };
    Ok(SafetyScoreResult {
        score: round_to(score, 1),
        grade,
        components: comp.iter().map(|(n, s, _)| (*n, round_to(*s, 1))).collect(),
        method: "non-standard composite KPI",
    })
}

/// Mean item score per HSE Management Standards area (1–5, higher = better).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct StressAreas {
    pub demands: f64,
    pub control: f64,
    pub manager_support: f64,
    pub peer_support: f64,
    pub relationships: f64,
    pub role: f64,
    pub change: f64,
}

/// Stress rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum StressRating {
    Poor,
    NeedsImprovement,
    Good,
    Excellent,
}

/// Stress screen result.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StressResult {
    /// Mean of the 7 areas.
    pub average_score: f64,
    /// Rating.
    pub rating: StressRating,
    /// Areas scoring below 3.
    pub priority_areas: Vec<&'static str>,
    /// Always `"non-standard screening over HSE Management Standards areas"`.
    pub method: &'static str,
}

/// Screen over the 7 HSE Management Standards areas. HSE's own analysis
/// benchmarks against percentiles; these bands are a simple screen.
pub fn stress_risk(a: &StressAreas) -> Result<StressResult> {
    let areas = [
        ("demands", a.demands),
        ("control", a.control),
        ("manager_support", a.manager_support),
        ("peer_support", a.peer_support),
        ("relationships", a.relationships),
        ("role", a.role),
        ("change", a.change),
    ];
    let mut sum = 0.0;
    let mut priority = Vec::new();
    for (name, v) in areas {
        let v = within(name, v, 1.0, 5.0)?;
        sum += v;
        if v < 3.0 {
            priority.push(name);
        }
    }
    let avg = sum / 7.0;
    let rating = if avg < 2.5 {
        StressRating::Poor
    } else if avg < 3.5 {
        StressRating::NeedsImprovement
    } else if avg < 4.5 {
        StressRating::Good
    } else {
        StressRating::Excellent
    };
    Ok(StressResult {
        average_score: round_to(avg, 2),
        rating,
        priority_areas: priority,
        method: "non-standard screening over HSE Management Standards areas",
    })
}
