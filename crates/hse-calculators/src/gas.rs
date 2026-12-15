//! Gas tests: four-gas readings against limits, mixtures, TWA, STEL and
//! ppm ↔ mg/m³.
//!
//! * [`gas_test`] checks an O₂ / LEL / H₂S / CO reading against [`GasLimits`].
//!   The limits come from the client's rule pack (plan task A6);
//!   [`GasLimits::GENERIC`] is a labelled fallback, not a client value.
//! * [`mixture`] is the ACGIH additive-effects index Σ Cᵢ/TLVᵢ. It never falls
//!   when a concentration rises (proved in `proofs/HseGas.lean`,
//!   theorem `mix_mono`; property-tested on the `f64` code).
//! * [`twa_8h`] (OSHA 29 CFR 1910.1000(d): Σ C·t / 8) and [`stel`]
//!   (15-minute TWA).
//! * [`ppm_to_mg_m3`] / [`mg_m3_to_ppm`] at 25 °C, 1 atm (24.45 L/mol, the
//!   ACGIH convention) or at measured conditions.
use crate::units::{Pressure, Temperature};
use crate::util::{ge, gt, round_to, within};
use crate::{HseError, Result};

/// One four-gas monitor reading.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GasReading {
    /// Oxygen, % by volume.
    pub o2_pct: f64,
    /// Flammable gas, % of the lower explosive limit.
    pub lel_pct: f64,
    /// Hydrogen sulphide, ppm.
    pub h2s_ppm: f64,
    /// Carbon monoxide, ppm.
    pub co_ppm: f64,
}

/// Acceptance limits for a [`GasReading`]. A reading passes when
/// `o2_min_pct ≤ O₂ ≤ o2_max_pct` and each other gas is `≤` its maximum.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GasLimits {
    /// Lowest acceptable O₂, % vol.
    pub o2_min_pct: f64,
    /// Highest acceptable O₂, % vol.
    pub o2_max_pct: f64,
    /// Highest acceptable flammable gas, % LEL.
    pub lel_max_pct: f64,
    /// Highest acceptable H₂S, ppm.
    pub h2s_max_ppm: f64,
    /// Highest acceptable CO, ppm.
    pub co_max_ppm: f64,
}

impl GasLimits {
    /// Fallback when no rule pack is loaded: O₂ 19.5–23.5 % and LEL 10 % from
    /// OSHA 29 CFR 1910.146 (definitions of a hazardous atmosphere), H₂S 1 ppm
    /// and CO 25 ppm from the ACGIH TLV-TWA. Client limits (Aramco first) come
    /// from the rule pack and take precedence.
    pub const GENERIC: Self = Self {
        o2_min_pct: 19.5,
        o2_max_pct: 23.5,
        lel_max_pct: 10.0,
        h2s_max_ppm: 1.0,
        co_max_ppm: 25.0,
    };

    fn validate(&self) -> Result<()> {
        within("limits.o2_min_pct", self.o2_min_pct, 0.0, 100.0)?;
        within("limits.o2_max_pct", self.o2_max_pct, 0.0, 100.0)?;
        if self.o2_min_pct > self.o2_max_pct {
            return Err(HseError::new("limits.o2_min_pct", "must be <= o2_max_pct"));
        }
        within("limits.lel_max_pct", self.lel_max_pct, 0.0, 100.0)?;
        ge("limits.h2s_max_ppm", self.h2s_max_ppm, 0.0)?;
        ge("limits.co_max_ppm", self.co_max_ppm, 0.0)?;
        Ok(())
    }
}

/// The gas a check is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum Gas {
    O2,
    Lel,
    H2s,
    Co,
}

/// Why a check failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum GasFault {
    /// O₂ below the minimum.
    Deficient,
    /// O₂ above the maximum.
    Enriched,
    /// Above the maximum (LEL, H₂S, CO).
    AboveLimit,
}

/// One gas compared with its limit.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct GasCheck {
    /// Which gas.
    pub gas: Gas,
    /// The reading.
    pub value: f64,
    /// The limit it was compared with (the violated bound for O₂, else the maximum).
    pub limit: f64,
    /// `None` when the reading is acceptable.
    pub fault: Option<GasFault>,
}

/// Result of [`gas_test`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct GasTestResult {
    /// Every gas is within its limit.
    pub pass: bool,
    /// One check per gas, in the order O₂, LEL, H₂S, CO.
    pub checks: Vec<GasCheck>,
}

/// Check a four-gas reading against limits. A reading exactly at a limit passes.
pub fn gas_test(reading: &GasReading, limits: &GasLimits) -> Result<GasTestResult> {
    limits.validate()?;
    let o2 = within("o2_pct", reading.o2_pct, 0.0, 100.0)?;
    let lel = within("lel_pct", reading.lel_pct, 0.0, 100.0)?;
    let h2s = ge("h2s_ppm", reading.h2s_ppm, 0.0)?;
    let co = ge("co_ppm", reading.co_ppm, 0.0)?;
    let o2_check = if o2 < limits.o2_min_pct {
        GasCheck {
            gas: Gas::O2,
            value: o2,
            limit: limits.o2_min_pct,
            fault: Some(GasFault::Deficient),
        }
    } else if o2 > limits.o2_max_pct {
        GasCheck {
            gas: Gas::O2,
            value: o2,
            limit: limits.o2_max_pct,
            fault: Some(GasFault::Enriched),
        }
    } else {
        GasCheck {
            gas: Gas::O2,
            value: o2,
            limit: limits.o2_min_pct,
            fault: None,
        }
    };
    let max = |gas, value: f64, limit: f64| GasCheck {
        gas,
        value,
        limit,
        fault: (value > limit).then_some(GasFault::AboveLimit),
    };
    let checks = vec![
        o2_check,
        max(Gas::Lel, lel, limits.lel_max_pct),
        max(Gas::H2s, h2s, limits.h2s_max_ppm),
        max(Gas::Co, co, limits.co_max_ppm),
    ];
    Ok(GasTestResult {
        pass: checks.iter().all(|c| c.fault.is_none()),
        checks,
    })
}

/// One substance in a mixture.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MixtureComponent {
    /// Measured concentration.
    pub concentration: f64,
    /// Its exposure limit, in the same unit (> 0).
    pub limit: f64,
}

/// Result of [`mixture`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct MixtureResult {
    /// Σ Cᵢ / limitᵢ.
    pub index: f64,
    /// Each component's Cᵢ / limitᵢ, in input order.
    pub fractions: Vec<f64>,
    /// `index > 1`: the mixture exceeds its limit.
    pub exceeds: bool,
}

/// ACGIH additive-effects mixture index Σ Cᵢ/TLVᵢ, for substances that act on
/// the same organ system. Use the components' own limits when they do not.
pub fn mixture(components: &[MixtureComponent]) -> Result<MixtureResult> {
    if components.is_empty() {
        return Err(HseError::new("components", "needs at least one component"));
    }
    let mut fractions = Vec::with_capacity(components.len());
    let mut index = 0.0;
    for (k, c) in components.iter().enumerate() {
        let conc = ge(
            &format!("components[{k}].concentration"),
            c.concentration,
            0.0,
        )?;
        let lim = gt(&format!("components[{k}].limit"), c.limit, 0.0)?;
        let f = conc / lim;
        index += f;
        fractions.push(round_to(f, 4));
    }
    Ok(MixtureResult {
        index: round_to(index, 4),
        fractions,
        exceeds: index > 1.0,
    })
}

/// One sampling period.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Sample {
    /// Concentration over the period.
    pub concentration: f64,
    /// Length of the period (hours for [`twa_8h`], minutes for [`stel`]).
    pub duration: f64,
}

/// Result of [`twa_8h`] and [`stel`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct AverageResult {
    /// The time-weighted average.
    pub average: f64,
    /// `Some(average > limit)` when a limit was given.
    pub exceeds: Option<bool>,
}

fn weighted(samples: &[Sample], max_total: f64, unit: &str) -> Result<f64> {
    if samples.is_empty() {
        return Err(HseError::new("samples", "needs at least one sample"));
    }
    let (mut ct, mut t) = (0.0, 0.0);
    for (k, s) in samples.iter().enumerate() {
        let c = ge(&format!("samples[{k}].concentration"), s.concentration, 0.0)?;
        let d = ge(&format!("samples[{k}].duration"), s.duration, 0.0)?;
        ct += c * d;
        t += d;
    }
    if t > max_total {
        return Err(HseError::new(
            "samples",
            format!("durations add up to {t} {unit}, more than {max_total}"),
        ));
    }
    Ok(ct)
}

fn average(ct: f64, over: f64, limit: Option<f64>) -> Result<AverageResult> {
    let avg = ct / over;
    let exceeds = match limit {
        Some(l) => Some(avg > gt("limit", l, 0.0)?),
        None => None,
    };
    Ok(AverageResult {
        average: round_to(avg, 3),
        exceeds,
    })
}

/// 8-hour TWA, OSHA 29 CFR 1910.1000(d)(1): Σ Cᵢ·tᵢ / 8, durations in hours.
/// Unsampled time counts as zero exposure, and a shift longer than 8 hours is
/// still divided by 8 (durations may add up to 24 h).
pub fn twa_8h(samples: &[Sample], limit: Option<f64>) -> Result<AverageResult> {
    average(weighted(samples, 24.0, "h")?, 8.0, limit)
}

/// 15-minute STEL: Σ Cᵢ·tᵢ / 15, durations in minutes adding up to at most 15.
/// Unsampled minutes count as zero exposure.
pub fn stel(samples: &[Sample], limit: Option<f64>) -> Result<AverageResult> {
    average(weighted(samples, 15.0, "min")?, 15.0, limit)
}

/// Molar volume used for ppm ↔ mg/m³.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Conditions {
    /// 25 °C, 1 atm: 24.45 L/mol, the value ACGIH and OSHA tables use.
    #[default]
    Standard25C,
    /// Measured conditions: V = R·T / P.
    Measured {
        /// Air temperature.
        temp: Temperature,
        /// Absolute air pressure.
        pressure: Pressure,
    },
}

impl Conditions {
    /// Molar volume in L/mol.
    pub fn molar_volume(self) -> Result<f64> {
        match self {
            Self::Standard25C => Ok(24.45),
            Self::Measured { temp, pressure } => {
                let t = within("temp", temp.to_c(), -60.0, 100.0)? + 273.15;
                let p = within("pressure", pressure.to_kpa(), 50.0, 200.0)?;
                Ok(8.314_462_618 * t / p)
            }
        }
    }
}

/// mg/m³ = ppm × M / V.
pub fn ppm_to_mg_m3(ppm: f64, molar_mass_g_mol: f64, at: Conditions) -> Result<f64> {
    let c = ge("ppm", ppm, 0.0)?;
    let m = gt("molar_mass_g_mol", molar_mass_g_mol, 0.0)?;
    Ok(round_to(c * m / at.molar_volume()?, 4))
}

/// ppm = mg/m³ × V / M.
pub fn mg_m3_to_ppm(mg_m3: f64, molar_mass_g_mol: f64, at: Conditions) -> Result<f64> {
    let c = ge("mg_m3", mg_m3, 0.0)?;
    let m = gt("molar_mass_g_mol", molar_mass_g_mol, 0.0)?;
    Ok(round_to(c * at.molar_volume()? / m, 4))
}
