//! Integration tests: environmental (ported from the Python 0.2.0 pytest suite).
#![allow(clippy::needless_range_loop)]

use hse_calculators::environmental::*;
use hse_calculators::units::{Area, Length, Temperature as T, TemperatureDifference};

fn wb(
    ta: f64,
    wet: WetBulb,
    tg: f64,
    outdoor: bool,
    cat: WorkCategory,
    accl: bool,
    caf: f64,
) -> WbgtInput {
    WbgtInput {
        dry_bulb: T::celsius(ta),
        globe_temp: T::celsius(tg),
        wet_bulb: wet,
        outdoor_solar: outdoor,
        work_category: cat,
        acclimatized: accl,
        clothing_adjustment: TemperatureDifference::kelvin(caf),
    }
}

#[test]
fn wbgt_outdoor_beyond_table() {
    let r = wbgt(&wb(
        35.0,
        WetBulb::Natural(T::celsius(27.0)),
        50.0,
        true,
        WorkCategory::Moderate,
        true,
        0.0,
    ))
    .unwrap();
    assert_eq!(r.wbgt, T::celsius(32.4));
    assert_eq!(
        (r.max_work_fraction, r.risk_level),
        (None, HeatRisk::Extreme)
    );
}

#[test]
fn wbgt_tlv_vs_action_limit_and_clothing() {
    let tlv = wbgt(&wb(
        30.0,
        WetBulb::Natural(T::celsius(24.0)),
        35.0,
        false,
        WorkCategory::Moderate,
        true,
        0.0,
    ))
    .unwrap();
    assert_eq!(tlv.max_work_fraction, Some(WorkFraction::Work75To100));
    let al = wbgt(&wb(
        30.0,
        WetBulb::Natural(T::celsius(24.0)),
        35.0,
        false,
        WorkCategory::Moderate,
        false,
        0.0,
    ))
    .unwrap();
    assert_eq!(al.max_work_fraction, Some(WorkFraction::Work0To25));
    let caf = wbgt(&wb(
        30.0,
        WetBulb::Natural(T::celsius(24.0)),
        35.0,
        false,
        WorkCategory::Moderate,
        true,
        3.0,
    ))
    .unwrap();
    assert_eq!(
        (caf.wbgt_eff, caf.max_work_fraction),
        (T::celsius(30.3), Some(WorkFraction::Work0To25))
    );
}

#[test]
fn wbgt_estimate_flagged_and_range_checked() {
    let r = wbgt(&wb(
        42.0,
        WetBulb::FromHumidity(35.0),
        55.0,
        true,
        WorkCategory::Moderate,
        true,
        0.0,
    ))
    .unwrap();
    assert!(r.tnwb_estimated && !r.warnings.is_empty());
    assert!(wbgt(&wb(
        45.0,
        WetBulb::FromHumidity(0.0),
        55.0,
        true,
        WorkCategory::Light,
        true,
        0.0
    ))
    .is_err());
    assert!(wbgt(&wb(
        30.0,
        WetBulb::Natural(T::celsius(31.0)),
        35.0,
        false,
        WorkCategory::Light,
        true,
        0.0
    ))
    .is_err());
}

#[test]
fn heat_index_nws() {
    let r = heat_index(T::celsius((90.0 - 32.0) * 5.0 / 9.0), 50.0).unwrap();
    assert!((r.heat_index.to_c() - (94.6 - 32.0) * 5.0 / 9.0).abs() < 0.3);
    // the same air in °F gives the same answer
    assert!(
        (heat_index(T::fahrenheit(90.0), 50.0)
            .unwrap()
            .heat_index
            .to_f()
            - 94.6)
            .abs()
            < 0.5
    );
    assert_eq!(r.caution, HeatCaution::ExtremeCaution);
    assert_eq!(
        heat_index(T::celsius(20.0), 50.0).unwrap().caution,
        HeatCaution::None
    );
}

#[test]
fn lux() {
    assert_eq!(
        lux_level(LuxTask::OfficeWritingReading, Some(450.0))
            .unwrap()
            .compliant,
        Some(false)
    );
    assert!(lux_level(LuxTask::Custom(0), None).is_err());
}

#[test]
fn ventilation_office_and_custom() {
    let r = ventilation(&VentilationInput {
        floor_area: Area::m2(100.0),
        ceiling_height: Length::m(3.0),
        occupancy: 10,
        zone: ZoneRates::Office,
        ez: 1.0,
    })
    .unwrap();
    assert_eq!(
        r.breathing_zone_cfm,
        ((5.0 * 10.0 + 0.06 * 100.0 * 10.7639) * 10.0_f64).round() / 10.0
    );
    let c = ZoneRates::Custom {
        rp_cfm_per_person: 10.0,
        ra_cfm_per_ft2: 0.06,
    };
    assert!(
        ventilation(&VentilationInput {
            floor_area: Area::m2(100.0),
            ceiling_height: Length::m(8.0),
            occupancy: 2,
            zone: c,
            ez: 0.8
        })
        .unwrap()
        .outdoor_air_cfm
            > 0.0
    );
    assert!(ventilation(&VentilationInput {
        floor_area: Area::m2(100.0),
        ceiling_height: Length::m(3.0),
        occupancy: 2,
        zone: ZoneRates::Office,
        ez: 0.0
    })
    .is_err());
}

#[test]
fn carbon() {
    let r = carbon_footprint(
        &Scope1::default(),
        &Scope2 {
            electricity_kwh: 1000.0,
            region: GridRegion::Uae,
        },
        &Scope3::default(),
        None,
    )
    .unwrap();
    assert!(r.scope2.to_kg() == 411.0 && r.factors_are_defaults);
    let f = EmissionFactors {
        diesel_l: 2.5,
        ..EmissionFactors::ILLUSTRATIVE
    };
    let r = carbon_footprint(
        &Scope1 {
            diesel_l: 10.0,
            ..Default::default()
        },
        &Scope2::default(),
        &Scope3::default(),
        Some(&f),
    )
    .unwrap();
    assert!(r.scope1.to_kg() == 25.0 && !r.factors_are_defaults);
    assert!(carbon_footprint(
        &Scope1 {
            lpg_l: -1.0,
            ..Default::default()
        },
        &Scope2::default(),
        &Scope3::default(),
        None
    )
    .is_err());
}
