//! Client rule packs (plan A6): the limits, thresholds and risk-matrix bands a
//! client sets, versioned in `rules/packs/*.toml`, every value with its source.
//!
//! A pack is loaded from its file bytes; [`LoadedPack::sha256`] is the SHA-256 of
//! those bytes, which the server writes to the evidence log at start-up, so
//! every later alert and assessment can be traced to the exact pack in force.
//!
//! ```toml
//! [pack]
//! id = "generic"
//! name = "Generic fallback"
//! version = "1.0.0"
//! client = "none"
//! effective = "2026-12-15"
//! document = "hse-calculators fallback values"
//! status = "draft"            # draft | approved
//! approved_by = []            # names; an approved pack needs two
//!
//! [gas]
//! o2_min_pct = { value = 19.5, source = "OSHA 29 CFR 1910.146(b)" }
//! ...
//! ```
use crate::exposure::DeratingMethod;
use crate::gas::GasLimits;
use crate::risk::RiskBand;
use crate::{HseError, Result};
use serde::{Deserialize, Serialize};

/// A value and where it comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sourced {
    /// The value.
    pub value: f64,
    /// Document, clause, page.
    pub source: String,
}

/// Whether a pack may be used for decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackStatus {
    /// Being written or checked: the server runs it but warns on every page.
    Draft,
    /// Signed off by two people.
    Approved,
}

/// `[pack]`: identity and sign-off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackInfo {
    /// Stable id (file stem), e.g. `aramco`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Semantic version of the pack.
    pub version: String,
    /// Client the pack belongs to.
    pub client: String,
    /// Date the pack takes effect (YYYY-MM-DD).
    pub effective: String,
    /// Client document(s) the values come from, with revision.
    pub document: String,
    /// Draft or approved.
    pub status: PackStatus,
    /// People who approved this version (two for an approved pack).
    #[serde(default)]
    pub approved_by: Vec<String>,
}

/// `[gas]`: four-gas acceptance limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct GasSection {
    pub o2_min_pct: Sourced,
    pub o2_max_pct: Sourced,
    pub lel_max_pct: Sourced,
    pub h2s_max_ppm: Sourced,
    pub co_max_ppm: Sourced,
}

/// `[height]`: fall-arrest planning values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct HeightSection {
    pub max_free_fall_m: Sourced,
    pub safety_margin_m: Sourced,
}

/// `[lifting]`: lift categorisation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct LiftingSection {
    /// Utilisation of rated capacity above which a lift is critical, %.
    pub critical_threshold_pct: Sourced,
    /// Lowest sling leg angle from horizontal, degrees.
    pub min_sling_angle_deg: Sourced,
}

/// `[noise]`: hearing-protection assessment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseSection {
    /// Level hearing protection must bring the ear down to, dB(A).
    pub target_dba: Sourced,
    /// `osha-appendix-b`, `osha-field-estimate`, `niosh` or `snr`.
    pub derating: String,
    /// For `snr`: real-world allowance, dB.
    #[serde(default)]
    pub snr_real_world_db: Option<f64>,
    /// Where the derating rule comes from.
    pub derating_source: String,
}

/// Incident severity a risk band maps to (the incident lifecycle's levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

/// One band of the risk matrix: scores up to `max_score` (inclusive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    /// Highest likelihood × severity score in the band.
    pub max_score: u8,
    /// Band name as the client writes it.
    pub name: String,
    /// The generic band it corresponds to.
    pub band: RiskBand,
    /// What the client requires at this level.
    pub action: String,
    /// Incident severity for the incident lifecycle (C4).
    pub incident_severity: Severity,
}

/// `[risk_matrix]`: the client's likelihood × severity matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiskMatrixSection {
    /// 4 or 5 (rows and columns).
    pub size: u8,
    /// Where the bands come from.
    pub source: String,
    /// Bands in increasing order of `max_score`; the last ends at size².
    pub bands: Vec<Band>,
}

/// A whole pack. Every section is optional: a missing one falls back to the
/// calculators' generic values, and the server says so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct RulePack {
    pub pack: PackInfo,
    pub gas: Option<GasSection>,
    pub height: Option<HeightSection>,
    pub lifting: Option<LiftingSection>,
    pub noise: Option<NoiseSection>,
    pub risk_matrix: Option<RiskMatrixSection>,
}

/// A validated pack and the SHA-256 of the file it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoadedPack {
    /// The pack.
    pub pack: RulePack,
    /// SHA-256 of the file bytes, lowercase hex.
    pub sha256: String,
}

/// The generic fallback pack shipped in `rules/packs/generic.toml`.
pub const GENERIC_TOML: &str = include_str!("../../../rules/packs/generic.toml");

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn need_source(field: &str, s: &Sourced) -> Result<f64> {
    if s.source.trim().is_empty() {
        return Err(HseError::new(field, "needs a source"));
    }
    crate::util::finite(field, s.value)
}

impl LoadedPack {
    /// Parse and validate a pack from its file bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(bytes)
            .map_err(|e| HseError::new("pack", format!("not UTF-8: {e}")))?;
        let pack: RulePack =
            toml::from_str(text).map_err(|e| HseError::new("pack", e.to_string()))?;
        pack.validate()?;
        Ok(Self {
            pack,
            sha256: sha256_hex(bytes),
        })
    }

    /// The generic fallback pack.
    pub fn generic() -> Self {
        Self::from_bytes(GENERIC_TOML.as_bytes())
            .unwrap_or_else(|e| panic!("rules/packs/generic.toml: {e}"))
    }
}

impl RulePack {
    /// Check the pack is internally consistent; the calculators re-validate each value on use.
    pub fn validate(&self) -> Result<()> {
        let p = &self.pack;
        let ok_id = !p.id.is_empty()
            && p.id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok_id {
            return Err(HseError::new(
                "pack.id",
                "lowercase letters, digits and '-' only",
            ));
        }
        if p.version.split('.').count() != 3
            || p.version.split('.').any(|n| n.parse::<u32>().is_err())
        {
            return Err(HseError::new("pack.version", "must be MAJOR.MINOR.PATCH"));
        }
        crate::Date::parse_iso(&p.effective)
            .map_err(|_| HseError::new("pack.effective", "must be YYYY-MM-DD"))?;
        if p.document.trim().is_empty() {
            return Err(HseError::new(
                "pack.document",
                "name the client document and its revision",
            ));
        }
        if p.status == PackStatus::Approved {
            let mut names: Vec<&str> = p
                .approved_by
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            names.sort_unstable();
            names.dedup();
            if names.len() < 2 {
                return Err(HseError::new(
                    "pack.approved_by",
                    "an approved pack needs two different approvers",
                ));
            }
        }
        if self.gas.is_some() {
            self.gas_limits()?;
        }
        if let Some(h) = &self.height {
            crate::util::gt(
                "height.max_free_fall_m",
                need_source("height.max_free_fall_m", &h.max_free_fall_m)?,
                0.0,
            )?;
            crate::util::ge(
                "height.safety_margin_m",
                need_source("height.safety_margin_m", &h.safety_margin_m)?,
                0.0,
            )?;
        }
        if let Some(l) = &self.lifting {
            let c = need_source("lifting.critical_threshold_pct", &l.critical_threshold_pct)?;
            crate::util::gt_le("lifting.critical_threshold_pct", c, 0.0, 100.0)?;
            let a = need_source("lifting.min_sling_angle_deg", &l.min_sling_angle_deg)?;
            crate::util::gt_le("lifting.min_sling_angle_deg", a, 0.0, 90.0)?;
        }
        if self.noise.is_some() {
            self.noise_method()?;
        }
        if let Some(m) = &self.risk_matrix {
            validate_matrix(m)?;
        }
        Ok(())
    }

    /// Gas limits from the pack, or the generic fallback when the pack has no `[gas]`.
    pub fn gas_limits(&self) -> Result<GasLimits> {
        let Some(g) = &self.gas else {
            return Ok(GasLimits::GENERIC);
        };
        let l = GasLimits {
            o2_min_pct: need_source("gas.o2_min_pct", &g.o2_min_pct)?,
            o2_max_pct: need_source("gas.o2_max_pct", &g.o2_max_pct)?,
            lel_max_pct: need_source("gas.lel_max_pct", &g.lel_max_pct)?,
            h2s_max_ppm: need_source("gas.h2s_max_ppm", &g.h2s_max_ppm)?,
            co_max_ppm: need_source("gas.co_max_ppm", &g.co_max_ppm)?,
        };
        // validate through a clean reading so the limits obey gas_test's rules
        crate::gas::gas_test(
            &crate::gas::GasReading {
                o2_pct: 20.9,
                lel_pct: 0.0,
                h2s_ppm: 0.0,
                co_ppm: 0.0,
            },
            &l,
        )?;
        Ok(l)
    }

    /// Hearing-protection derating method and target level, if the pack sets them.
    pub fn noise_method(&self) -> Result<Option<(DeratingMethod, f64)>> {
        let Some(n) = &self.noise else {
            return Ok(None);
        };
        let target = crate::util::within(
            "noise.target_dba",
            need_source("noise.target_dba", &n.target_dba)?,
            60.0,
            100.0,
        )?;
        if n.derating_source.trim().is_empty() {
            return Err(HseError::new("noise.derating_source", "needs a source"));
        }
        let m = match n.derating.as_str() {
            "osha-appendix-b" => DeratingMethod::OshaAppendixB,
            "osha-field-estimate" => DeratingMethod::OshaFieldEstimate,
            "niosh" => DeratingMethod::Niosh,
            "snr" => DeratingMethod::Snr {
                real_world_db: n
                    .snr_real_world_db
                    .ok_or_else(|| HseError::new("noise.snr_real_world_db", "required for snr"))?,
            },
            other => {
                return Err(HseError::new(
                    "noise.derating",
                    format!(
                    "unknown method {other:?}: osha-appendix-b, osha-field-estimate, niosh or snr"
                ),
                ))
            }
        };
        Ok(Some((m, target)))
    }

    /// The band for likelihood × severity, if the pack has a matrix.
    pub fn risk_band(&self, likelihood: u8, severity: u8) -> Result<Option<&Band>> {
        let Some(m) = &self.risk_matrix else {
            return Ok(None);
        };
        for (name, v) in [("likelihood", likelihood), ("severity", severity)] {
            if !(1..=m.size).contains(&v) {
                return Err(HseError::new(
                    name,
                    format!("must be an integer in [1, {}], got {v}", m.size),
                ));
            }
        }
        let s = likelihood * severity;
        Ok(m.bands.iter().find(|b| s <= b.max_score))
    }
}

fn validate_matrix(m: &RiskMatrixSection) -> Result<()> {
    if !(m.size == 4 || m.size == 5) {
        return Err(HseError::new("risk_matrix.size", "must be 4 or 5"));
    }
    if m.source.trim().is_empty() {
        return Err(HseError::new("risk_matrix.source", "needs a source"));
    }
    if m.bands.is_empty() {
        return Err(HseError::new(
            "risk_matrix.bands",
            "needs at least one band",
        ));
    }
    let mut prev: Option<&Band> = None;
    for (k, b) in m.bands.iter().enumerate() {
        let f = |x: &str| format!("risk_matrix.bands[{k}].{x}");
        if b.name.trim().is_empty() || b.action.trim().is_empty() {
            return Err(HseError::new(f("name"), "name and action are required"));
        }
        if let Some(p) = prev {
            if b.max_score <= p.max_score {
                return Err(HseError::new(
                    f("max_score"),
                    "must increase from band to band",
                ));
            }
            if b.band < p.band || b.incident_severity < p.incident_severity {
                return Err(HseError::new(
                    f("band"),
                    "band and incident severity must not decrease as the score rises",
                ));
            }
        } else if b.max_score < 1 {
            return Err(HseError::new(f("max_score"), "must be >= 1"));
        }
        prev = Some(b);
    }
    if prev.map(|b| b.max_score) != Some(m.size * m.size) {
        return Err(HseError::new(
            "risk_matrix.bands",
            format!("the last band must end at {}", m.size * m.size),
        ));
    }
    Ok(())
}
