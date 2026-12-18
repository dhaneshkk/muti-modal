//! Fire: fire-load density (EN 1991-1-2 Annex E), hand-calculation RSET
//! (SFPE hydraulic model), Class A extinguishers (NFPA 10 Table 6.2.1.1).
use crate::units::{Area, Length, Mass};
use crate::util::{ge, gt, gt_le, round_to};
use crate::{HseError, Result};

/// Combustible material. Net calorific values are typical; use
/// [`Material::Custom`] with your own value where it matters.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum Material {
    Wood,
    Paper,
    Cardboard,
    Textile,
    Rubber,
    PlasticGeneric,
    PetroleumProducts,
    NaturalGas,
    /// Net calorific value, MJ/kg.
    Custom(f64),
}

impl Material {
    /// Net calorific value, MJ/kg.
    pub fn mj_per_kg(self) -> f64 {
        match self {
            Self::Wood => 17.5,
            Self::Paper => 16.0,
            Self::Cardboard => 15.0,
            Self::Textile => 20.0,
            Self::Rubber => 32.0,
            Self::PlasticGeneric => 35.0,
            Self::PetroleumProducts => 44.0,
            Self::NaturalGas => 50.0,
            Self::Custom(v) => v,
        }
    }
}

/// Occupancy with an EN 1991-1-2 Annex E (Table E.4) 80 % fractile, MJ/m².
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum Occupancy {
    Dwelling,
    HospitalRoom,
    HotelRoom,
    Library,
    Office,
    SchoolClassroom,
    ShoppingCentre,
    TheatreCinema,
    TransportPublicSpace,
}

impl Occupancy {
    /// 80 % fractile fire load density, MJ/m².
    pub fn fractile_80(self) -> u32 {
        match self {
            Self::Dwelling => 948,
            Self::HospitalRoom => 280,
            Self::HotelRoom => 377,
            Self::Library => 1824,
            Self::Office => 511,
            Self::SchoolClassroom => 347,
            Self::ShoppingCentre => 730,
            Self::TheatreCinema => 365,
            Self::TransportPublicSpace => 122,
        }
    }
}

/// One combustible item.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub struct FireLoadItem {
    pub material: Material,
    pub mass: Mass,
}

/// Fire-load result.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FireLoadResult {
    /// q_f, MJ/m².
    pub fire_load_mj_per_m2: f64,
    /// EN 1991-1-2 80 % fractile for the occupancy.
    pub reference_80pct_fractile: Option<u32>,
    /// q_f > reference.
    pub exceeds_reference: Option<bool>,
}

/// `q_f = Σ m·H_u / A`, optionally compared with the occupancy's 80 % fractile.
pub fn fire_load(
    items: &[FireLoadItem],
    floor_area: Area,
    occupancy: Option<Occupancy>,
) -> Result<FireLoadResult> {
    let area = gt("floor_area", floor_area.to_m2(), 0.0)?;
    let mut total = 0.0;
    for (k, it) in items.iter().enumerate() {
        let cv = gt(
            &format!("items[{k}].material"),
            it.material.mj_per_kg(),
            0.0,
        )?;
        total += ge(&format!("items[{k}].mass"), it.mass.to_kg(), 0.0)? * cv;
    }
    let q = total / area;
    let reference = occupancy.map(Occupancy::fractile_80);
    Ok(FireLoadResult {
        fire_load_mj_per_m2: round_to(q, 1),
        reference_80pct_fractile: reference,
        exceeds_reference: reference.map(|r| q > f64::from(r)),
    })
}

/// Evacuation input. [`EvacuationInput::new`] fills the SFPE defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EvacuationInput {
    /// Number of occupants.
    pub occupants: u32,
    /// Longest travel distance.
    pub travel_distance: Length,
    /// Clear exit width.
    pub exit_width: Length,
    /// Walking speed, m/s (default 1.2).
    pub walking_speed_ms: f64,
    /// Specific flow per effective width, persons/m/s (default 1.3).
    pub specific_flow_p_per_m_s: f64,
    /// Boundary layer each side (default 0.15 m).
    pub boundary_layer: Length,
    /// Pre-movement time, s (default 60).
    pub pre_movement_time_s: f64,
}

impl EvacuationInput {
    /// Inputs with SFPE defaults for speed, flow, boundary layer and pre-movement.
    pub fn new(occupants: u32, travel_distance: Length, exit_width: Length) -> Self {
        Self {
            occupants,
            travel_distance,
            exit_width,
            walking_speed_ms: 1.2,
            specific_flow_p_per_m_s: 1.3,
            boundary_layer: Length::m(0.15),
            pre_movement_time_s: 60.0,
        }
    }
}

/// RSET breakdown, seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[allow(missing_docs)]
pub struct EvacuationResult {
    pub effective_width: Length,
    pub pre_movement_s: f64,
    pub travel_s: f64,
    pub flow_s: f64,
    pub rset_s: f64,
    pub rset_minutes: f64,
}

/// Hand-calc RSET = pre-movement + travel + queuing flow (additive, conservative).
/// Flow uses effective width = clear width − 2 × boundary layer.
pub fn evacuation_time(i: &EvacuationInput) -> Result<EvacuationResult> {
    let dist = ge("travel_distance", i.travel_distance.to_m(), 0.0)?;
    let w = gt("exit_width", i.exit_width.to_m(), 0.0)?;
    let v = gt_le("walking_speed_ms", i.walking_speed_ms, 0.0, 3.0)?;
    let fs = gt_le(
        "specific_flow_p_per_m_s",
        i.specific_flow_p_per_m_s,
        0.0,
        2.0,
    )?;
    let bl = ge("boundary_layer", i.boundary_layer.to_m(), 0.0)?;
    let pre = ge("pre_movement_time_s", i.pre_movement_time_s, 0.0)?;
    let we = w - 2.0 * bl;
    if we <= 0.0 {
        return Err(HseError::new(
            "exit_width",
            "effective width ≤ 0 after boundary layers",
        ));
    }
    let travel = dist / v;
    let flow = f64::from(i.occupants) / (we * fs);
    let rset = pre + travel + flow;
    Ok(EvacuationResult {
        effective_width: Length::m(round_to(we, 2)),
        pre_movement_s: round_to(pre, 0),
        travel_s: round_to(travel, 0),
        flow_s: round_to(flow, 0),
        rset_s: round_to(rset, 0),
        rset_minutes: round_to(rset / 60.0, 1),
    })
}

/// NFPA 10 occupancy hazard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[allow(missing_docs)]
pub enum HazardClass {
    Light,
    Ordinary,
    Extra,
}

impl HazardClass {
    /// (minimum rating in A units, max ft² per unit of A).
    fn nfpa10(self) -> (u32, f64) {
        match self {
            Self::Light => (2, 3000.0),
            Self::Ordinary => (2, 1500.0),
            Self::Extra => (4, 1000.0),
        }
    }
}

const FT2_TO_M2: f64 = 0.092_903_04;

/// Extinguisher plan.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FireExtinguisherResult {
    /// Rating used, e.g. `"2-A"`.
    pub extinguisher_rating: String,
    /// Floor area one extinguisher may protect.
    pub area_per_extinguisher: Area,
    /// Minimum count by area (travel distance must still be checked on plan).
    pub count_minimum: u32,
    /// NFPA 10 maximum travel distance to a Class A extinguisher (75 ft).
    pub max_travel_distance: Length,
}

/// Count of Class A extinguishers of a chosen rating (default: minimum for the hazard).
pub fn fire_extinguisher_size(
    floor_area: Area,
    hazard: HazardClass,
    rating_a: Option<u32>,
) -> Result<FireExtinguisherResult> {
    let area = gt("floor_area", floor_area.to_m2(), 0.0)?;
    let (min_rating, ft2_per_a) = hazard.nfpa10();
    let r = rating_a.unwrap_or(min_rating);
    if !(min_rating..=40).contains(&r) {
        return Err(HseError::new(
            "rating_a",
            format!("must be an integer in [{min_rating}, 40], got {r}"),
        ));
    }
    let per_ext_m2 = (f64::from(r) * ft2_per_a).min(11_250.0) * FT2_TO_M2;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = ((area / per_ext_m2 - 1e-9).ceil() as u32).max(1);
    Ok(FireExtinguisherResult {
        extinguisher_rating: format!("{r}-A"),
        area_per_extinguisher: Area::m2(round_to(per_ext_m2, 1)),
        count_minimum: count,
        max_travel_distance: Length::ft(75.0),
    })
}
