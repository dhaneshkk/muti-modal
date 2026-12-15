//! Environmental: WBGT (ISO 7243 + ACGIH screening), NWS heat index, lighting,
//! ASHRAE 62.1 ventilation, GHG Protocol carbon footprint.
use crate::units::{Area, Length, Mass, Temperature, TemperatureDifference};
use crate::util::{ge, gt, gt_le, round_to, within};
use crate::{HseError, Result};

// ---------------------------------------------------------------------------
// WBGT
// ---------------------------------------------------------------------------

/// Metabolic work category (ACGIH).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum WorkCategory {
    Light,
    Moderate,
    Heavy,
    VeryHeavy,
}

/// Work share of each hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum WorkFraction {
    Work75To100,
    Work50To75,
    Work25To50,
    Work0To25,
}

impl WorkFraction {
    const ALL: [Self; 4] = [
        Self::Work75To100,
        Self::Work50To75,
        Self::Work25To50,
        Self::Work0To25,
    ];

    /// Label as in the ACGIH table.
    pub fn label(self) -> &'static str {
        match self {
            Self::Work75To100 => "75-100% work",
            Self::Work50To75 => "50-75% work",
            Self::Work25To50 => "25-50% work",
            Self::Work0To25 => "0-25% work",
        }
    }
}

/// ACGIH screening TLV (acclimatized), °C WBGT_eff.
/// Rows: light, moderate, heavy, very heavy; columns: [`WorkFraction`] order.
/// `None` = not specified by ACGIH (detailed analysis required).
pub const ACGIH_TLV: [[Option<f64>; 4]; 4] = [
    [Some(31.0), Some(31.0), Some(32.0), Some(32.5)],
    [Some(28.0), Some(29.0), Some(30.0), Some(31.5)],
    [None, Some(27.5), Some(29.0), Some(30.5)],
    [None, None, Some(28.0), Some(30.0)],
];
/// ACGIH screening Action Limit (unacclimatized), °C WBGT_eff.
pub const ACGIH_AL: [[Option<f64>; 4]; 4] = [
    [Some(28.0), Some(28.5), Some(29.5), Some(30.0)],
    [Some(25.0), Some(26.0), Some(27.0), Some(29.0)],
    [None, Some(24.0), Some(25.5), Some(28.0)],
    [None, None, Some(24.5), Some(27.0)],
];

/// Source of the natural wet-bulb temperature.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WetBulb {
    /// Measured natural wet bulb (preferred).
    Natural(Temperature),
    /// Estimate from relative humidity (%) with Stull 2011. Psychrometric, so it
    /// reads LOW in sun / low wind; the result is flagged.
    FromHumidity(f64),
}

/// WBGT assessment input.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WbgtInput {
    /// Dry-bulb air temperature.
    pub dry_bulb: Temperature,
    /// Globe temperature (measured).
    pub globe_temp: Temperature,
    /// Natural wet bulb, measured or estimated.
    pub wet_bulb: WetBulb,
    /// Outdoors with solar load (uses the 0.7/0.2/0.1 formula).
    pub outdoor_solar: bool,
    /// Metabolic work category.
    pub work_category: WorkCategory,
    /// TLV if acclimatized, Action Limit otherwise.
    pub acclimatized: bool,
    /// Clothing adjustment factor (a temperature difference).
    pub clothing_adjustment: TemperatureDifference,
}

/// Which ACGIH limit was applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum LimitType {
    /// Threshold Limit Value (acclimatized workers).
    TlvAcclimatized,
    /// Action Limit (unacclimatized workers).
    ActionLimitUnacclimatized,
}

/// Heat-stress risk band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum HeatRisk {
    Low,
    Moderate,
    High,
    Extreme,
}

/// WBGT assessment.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct WbgtResult {
    /// WBGT (°C, rounded to 0.1).
    pub wbgt: Temperature,
    /// WBGT + clothing adjustment (°C, rounded to 0.1).
    pub wbgt_eff: Temperature,
    /// True when Tnwb came from humidity.
    pub tnwb_estimated: bool,
    /// Limit applied.
    pub limit_type: LimitType,
    /// Highest allowed work share; `None` = beyond the table: stop work /
    /// detailed analysis and physiological monitoring.
    pub max_work_fraction: Option<WorkFraction>,
    /// Risk band.
    pub risk_level: HeatRisk,
    /// Caveats.
    pub warnings: Vec<String>,
}

fn stull_wet_bulb(t: f64, rh: f64) -> Result<f64> {
    within("dry_bulb_c (Stull range)", t, -20.0, 50.0)?;
    within("relative_humidity_pct (Stull range)", rh, 5.0, 99.0)?;
    Ok(
        t * (0.151_977 * (rh + 8.313_659).sqrt()).atan() + (t + rh).atan()
            - (rh - 1.676_331).atan()
            + 0.003_918_38 * rh.powf(1.5) * (0.023_101 * rh).atan()
            - 4.686_035,
    )
}

/// ISO 7243: outdoor `0.7·Tnwb + 0.2·Tg + 0.1·Ta`, indoor `0.7·Tnwb + 0.3·Tg`;
/// compared with the ACGIH screening table for the work category.
pub fn wbgt(i: &WbgtInput) -> Result<WbgtResult> {
    let ta = within("dry_bulb", i.dry_bulb.to_c(), -40.0, 70.0)?;
    let tg = within("globe_temp", i.globe_temp.to_c(), -40.0, 100.0)?;
    let caf = within(
        "clothing_adjustment",
        i.clothing_adjustment.to_kelvin(),
        0.0,
        15.0,
    )?;
    let mut warnings = Vec::new();
    let (tnwb, est) = match i.wet_bulb {
        WetBulb::Natural(t) => (within("natural_wet_bulb", t.to_c(), -40.0, ta)?, false),
        WetBulb::FromHumidity(rh) => {
            warnings.push("Tnwb estimated from RH (psychrometric) — likely underestimates WBGT; measure Tnwb.".to_owned());
            (stull_wet_bulb(ta, rh)?, true)
        }
    };
    let w = if i.outdoor_solar {
        0.7 * tnwb + 0.2 * tg + 0.1 * ta
    } else {
        0.7 * tnwb + 0.3 * tg
    };
    let eff = w + caf;
    let table = if i.acclimatized {
        &ACGIH_TLV
    } else {
        &ACGIH_AL
    };
    let row = &table[i.work_category as usize];
    let allowed = WorkFraction::ALL
        .iter()
        .zip(row)
        .find(|(_, lim)| lim.is_some_and(|l| eff <= l))
        .map(|(f, _)| *f);
    let risk_level = match allowed {
        Some(WorkFraction::Work75To100) => HeatRisk::Low,
        Some(WorkFraction::Work50To75) => HeatRisk::Moderate,
        Some(_) => HeatRisk::High,
        None => HeatRisk::Extreme,
    };
    Ok(WbgtResult {
        wbgt: Temperature::celsius(round_to(w, 1)),
        wbgt_eff: Temperature::celsius(round_to(eff, 1)),
        tnwb_estimated: est,
        limit_type: if i.acclimatized {
            LimitType::TlvAcclimatized
        } else {
            LimitType::ActionLimitUnacclimatized
        },
        max_work_fraction: allowed,
        risk_level,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// Heat index
// ---------------------------------------------------------------------------

/// NWS caution band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub enum HeatCaution {
    None,
    Caution,
    ExtremeCaution,
    Danger,
    ExtremeDanger,
}

/// Heat index.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct HeatIndexResult {
    /// Heat index (°C, rounded to 0.1).
    pub heat_index: Temperature,
    /// Band.
    pub caution: HeatCaution,
}

/// NWS procedure: simple formula first; if that is ≥ 80 °F use the Rothfusz
/// regression with its low/high-humidity adjustments.
pub fn heat_index(air: Temperature, humidity: f64) -> Result<HeatIndexResult> {
    let f = within("air", air.to_c(), -50.0, 60.0)? * 9.0 / 5.0 + 32.0;
    let r = within("humidity", humidity, 0.0, 100.0)?;
    let mut hi = 0.5 * (f + 61.0 + (f - 68.0) * 1.2 + r * 0.094);
    if hi >= 80.0 {
        hi = -42.379 + 2.049_015_23 * f + 10.143_331_27 * r
            - 0.224_755_41 * f * r
            - 0.006_837_83 * f * f
            - 0.054_817_17 * r * r
            + 0.001_228_74 * f * f * r
            + 0.000_852_82 * f * r * r
            - 0.000_001_99 * f * f * r * r;
        if r < 13.0 && (80.0..=112.0).contains(&f) {
            hi -= ((13.0 - r) / 4.0) * ((17.0 - (f - 95.0).abs()) / 17.0).sqrt();
        } else if r > 85.0 && (80.0..=87.0).contains(&f) {
            hi += ((r - 85.0) / 10.0) * ((87.0 - f) / 5.0);
        }
    }
    let caution = if hi < 80.0 {
        HeatCaution::None
    } else if hi < 90.0 {
        HeatCaution::Caution
    } else if hi < 103.0 {
        HeatCaution::ExtremeCaution
    } else if hi < 125.0 {
        HeatCaution::Danger
    } else {
        HeatCaution::ExtremeDanger
    };
    Ok(HeatIndexResult {
        heat_index: Temperature::celsius(round_to((hi - 32.0) * 5.0 / 9.0, 1)),
        caution,
    })
}

// ---------------------------------------------------------------------------
// Lighting
// ---------------------------------------------------------------------------

/// Task for maintained illuminance. Built-in values are typical EN 12464-1
/// figures; use [`LuxTask::Custom`] with the exact table row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum LuxTask {
    Circulation,
    WarehouseStorage,
    OccasionalReading,
    OfficeWritingReading,
    TechnicalDrawing,
    PrecisionAssembly,
    VeryFineWork,
    /// Required lux from EN 12464-1 for your task.
    Custom(u32),
}

impl LuxTask {
    fn required(self) -> u32 {
        match self {
            Self::Circulation | Self::WarehouseStorage => 100,
            Self::OccasionalReading => 300,
            Self::OfficeWritingReading => 500,
            Self::TechnicalDrawing => 750,
            Self::PrecisionAssembly => 1000,
            Self::VeryFineWork => 1500,
            Self::Custom(l) => l,
        }
    }
}

/// Illuminance check.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LuxResult {
    /// Required maintained illuminance, lux.
    pub required_lux: u32,
    /// Measured ≥ required (None if not measured).
    pub compliant: Option<bool>,
    /// Measured − required.
    pub gap: Option<f64>,
}

/// Maintained illuminance check. Confirm Em against EN 12464-1:2021 for the task.
pub fn lux_level(task: LuxTask, measured_lux: Option<f64>) -> Result<LuxResult> {
    let req = task.required();
    if req == 0 {
        return Err(HseError::new("task", "custom required lux must be > 0"));
    }
    let Some(m) = measured_lux else {
        return Ok(LuxResult {
            required_lux: req,
            compliant: None,
            gap: None,
        });
    };
    let m = ge("measured_lux", m, 0.0)?;
    Ok(LuxResult {
        required_lux: req,
        compliant: Some(m >= f64::from(req)),
        gap: Some(round_to(m - f64::from(req), 1)),
    })
}

// ---------------------------------------------------------------------------
// Ventilation (ASHRAE 62.1 VRP)
// ---------------------------------------------------------------------------

/// Breathing-zone rates. Built-ins are ASHRAE 62.1 Table 6-1 values; for other
/// zones (warehouses, industrial) pass the rates from your edition.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ZoneRates {
    /// Rp 5 cfm/person, Ra 0.06 cfm/ft².
    Office,
    /// Rp 10, Ra 0.12.
    ClassroomAge9Plus,
    /// Rp 5, Ra 0.06.
    ConferenceMeeting,
    /// Rp 10, Ra 0.18.
    ScienceLabEducational,
    /// Rates from your edition of 62.1.
    Custom {
        /// Rp, cfm/person.
        rp_cfm_per_person: f64,
        /// Ra, cfm/ft².
        ra_cfm_per_ft2: f64,
    },
}

/// Ventilation input.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VentilationInput {
    /// Az: zone floor area.
    pub floor_area: Area,
    /// Ceiling height (for ACH only).
    pub ceiling_height: Length,
    /// Pz, people.
    pub occupancy: u32,
    /// Zone rates.
    pub zone: ZoneRates,
    /// Zone air distribution effectiveness Ez (1.0 typical ceiling supply, cooling).
    pub ez: f64,
}

/// Ventilation result.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct VentilationResult {
    /// Vbz, cfm.
    pub breathing_zone_cfm: f64,
    /// Voz = Vbz / Ez, cfm.
    pub outdoor_air_cfm: f64,
    /// Voz, L/s.
    pub outdoor_air_lps: f64,
    /// Outdoor-air changes per hour.
    pub outdoor_air_ach: f64,
}

/// ASHRAE 62.1 VRP: `Vbz = Rp·Pz + Ra·Az`, `Voz = Vbz / Ez`.
pub fn ventilation(i: &VentilationInput) -> Result<VentilationResult> {
    let az = gt("floor_area", i.floor_area.to_m2(), 0.0)?;
    let h = gt_le("ceiling_height", i.ceiling_height.to_m(), 0.0, 50.0)?;
    let e = gt_le("ez", i.ez, 0.0, 1.2)?;
    let (rp, ra) = match i.zone {
        ZoneRates::Office | ZoneRates::ConferenceMeeting => (5.0, 0.06),
        ZoneRates::ClassroomAge9Plus => (10.0, 0.12),
        ZoneRates::ScienceLabEducational => (10.0, 0.18),
        ZoneRates::Custom {
            rp_cfm_per_person,
            ra_cfm_per_ft2,
        } => (
            ge("rp_cfm_per_person", rp_cfm_per_person, 0.0)?,
            ge("ra_cfm_per_ft2", ra_cfm_per_ft2, 0.0)?,
        ),
    };
    let vbz = rp * f64::from(i.occupancy) + ra * az * 10.7639;
    let voz = vbz / e;
    let vol_ft3 = az * h * 35.3147;
    Ok(VentilationResult {
        breathing_zone_cfm: round_to(vbz, 1),
        outdoor_air_cfm: round_to(voz, 1),
        outdoor_air_lps: round_to(voz * 0.471_947, 1),
        outdoor_air_ach: round_to(voz * 60.0 / vol_ft3, 2),
    })
}

// ---------------------------------------------------------------------------
// Carbon footprint
// ---------------------------------------------------------------------------

/// Emission factors, kg CO₂e per unit.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct EmissionFactors {
    pub diesel_l: f64,
    pub petrol_l: f64,
    pub natural_gas_m3: f64,
    pub lpg_l: f64,
    pub grid_world_kwh: f64,
    pub grid_uae_kwh: f64,
    pub grid_ksa_kwh: f64,
    pub grid_uk_kwh: f64,
    pub grid_usa_kwh: f64,
    pub flight_km_short: f64,
    pub flight_km_long: f64,
    pub car_km: f64,
    pub waste_kg_landfill: f64,
}

impl EmissionFactors {
    /// Illustrative defaults only — replace with current, sourced factors
    /// (DESNZ/DEFRA, IEA, national grid factors for KSA/UAE) before reporting.
    pub const ILLUSTRATIVE: Self = Self {
        diesel_l: 2.68,
        petrol_l: 2.31,
        natural_gas_m3: 2.03,
        lpg_l: 1.51,
        grid_world_kwh: 0.475,
        grid_uae_kwh: 0.411,
        grid_ksa_kwh: 0.725,
        grid_uk_kwh: 0.233,
        grid_usa_kwh: 0.383,
        flight_km_short: 0.255,
        flight_km_long: 0.195,
        car_km: 0.171,
        waste_kg_landfill: 0.586,
    };
}

/// Electricity grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum GridRegion {
    #[default]
    World,
    Uae,
    Ksa,
    Uk,
    Usa,
}

/// Scope 1 activity data.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct Scope1 {
    pub diesel_l: f64,
    pub petrol_l: f64,
    pub natural_gas_m3: f64,
    pub lpg_l: f64,
}

/// Scope 2 activity data.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct Scope2 {
    pub electricity_kwh: f64,
    pub region: GridRegion,
}

/// Scope 3 activity data.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct Scope3 {
    /// Passenger distance on short-haul flights.
    pub flight_short: Length,
    /// Passenger distance on long-haul flights.
    pub flight_long: Length,
    /// Distance by car.
    pub car: Length,
    /// Waste sent to landfill.
    pub waste_landfill: Mass,
}

/// Carbon footprint: masses of CO₂e (kg, rounded to 0.01).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct CarbonFootprintResult {
    pub scope1: Mass,
    pub scope2: Mass,
    pub scope3: Mass,
    pub total: Mass,
    /// True when [`EmissionFactors::ILLUSTRATIVE`] was used.
    pub factors_are_defaults: bool,
}

/// GHG Protocol activity × factor. `factors = None` uses the illustrative defaults (flagged).
pub fn carbon_footprint(
    s1: &Scope1,
    s2: &Scope2,
    s3: &Scope3,
    factors: Option<&EmissionFactors>,
) -> Result<CarbonFootprintResult> {
    let f = factors.unwrap_or(&EmissionFactors::ILLUSTRATIVE);
    let q = |name: &str, x: f64| ge(name, x, 0.0);
    let scope1 = q("diesel_l", s1.diesel_l)? * f.diesel_l
        + q("petrol_l", s1.petrol_l)? * f.petrol_l
        + q("natural_gas_m3", s1.natural_gas_m3)? * f.natural_gas_m3
        + q("lpg_l", s1.lpg_l)? * f.lpg_l;
    let grid = match s2.region {
        GridRegion::World => f.grid_world_kwh,
        GridRegion::Uae => f.grid_uae_kwh,
        GridRegion::Ksa => f.grid_ksa_kwh,
        GridRegion::Uk => f.grid_uk_kwh,
        GridRegion::Usa => f.grid_usa_kwh,
    };
    let scope2 = q("electricity_kwh", s2.electricity_kwh)? * grid;
    let scope3 = q("flight_short", s3.flight_short.to_km())? * f.flight_km_short
        + q("flight_long", s3.flight_long.to_km())? * f.flight_km_long
        + q("car", s3.car.to_km())? * f.car_km
        + q("waste_landfill", s3.waste_landfill.to_kg())? * f.waste_kg_landfill;
    Ok(CarbonFootprintResult {
        scope1: Mass::kg(round_to(scope1, 2)),
        scope2: Mass::kg(round_to(scope2, 2)),
        scope3: Mass::kg(round_to(scope3, 2)),
        total: Mass::kg(round_to(scope1 + scope2 + scope3, 2)),
        factors_are_defaults: factors.is_none(),
    })
}
