//! Integration tests: fire_risk_workload (ported from the Python 0.2.0 pytest suite).
#![allow(clippy::needless_range_loop)]

use hse_calculators::units::{Area, Length, Mass};
use hse_calculators::{fire::*, risk::*, workload::*};

#[test]
fn nfpa10() {
    let r = fire_extinguisher_size(Area::m2(1000.0), HazardClass::Ordinary, None).unwrap();
    assert_eq!(
        (r.extinguisher_rating.as_str(), r.count_minimum),
        ("2-A", 4)
    );
    assert_eq!(
        fire_extinguisher_size(Area::m2(1000.0), HazardClass::Ordinary, Some(4))
            .unwrap()
            .count_minimum,
        2
    );
    assert_eq!(
        fire_extinguisher_size(Area::m2(50.0), HazardClass::Extra, None)
            .unwrap()
            .extinguisher_rating,
        "4-A"
    );
    assert!(fire_extinguisher_size(Area::m2(50.0), HazardClass::Extra, Some(2)).is_err());
    let cap = fire_extinguisher_size(Area::m2(5000.0), HazardClass::Light, Some(10)).unwrap();
    assert_eq!(
        cap.area_per_extinguisher.to_m2(),
        ((11_250.0 * 0.092_903_04) * 10.0_f64).round() / 10.0
    );
}

#[test]
fn fire_load_vs_reference() {
    let r = fire_load(
        &[FireLoadItem {
            material: Material::Wood,
            mass: Mass::kg(1000.0),
        }],
        Area::m2(20.0),
        Some(Occupancy::Office),
    )
    .unwrap();
    assert_eq!(
        (r.fire_load_mj_per_m2, r.exceeds_reference),
        (875.0, Some(true))
    );
    assert!(fire_load(
        &[FireLoadItem {
            material: Material::Custom(0.0),
            mass: Mass::kg(1.0)
        }],
        Area::m2(10.0),
        None
    )
    .is_err());
}

#[test]
fn evacuation() {
    let r = evacuation_time(&EvacuationInput::new(130, Length::m(60.0), Length::m(1.3))).unwrap();
    assert_eq!(
        (r.effective_width, r.flow_s, r.travel_s),
        (Length::m(1.0), 100.0, 50.0)
    );
    assert!(evacuation_time(&EvacuationInput {
        walking_speed_ms: 0.0,
        ..EvacuationInput::new(10, Length::m(30.0), Length::m(1.0))
    })
    .is_err());
    assert!(evacuation_time(&EvacuationInput::new(10, Length::m(30.0), Length::m(0.3))).is_err());
    // the same route in feet: 196.85 ft, 4.265 ft exit
    let ft = evacuation_time(&EvacuationInput::new(
        130,
        Length::ft(60.0 / 0.3048),
        Length::ft(1.3 / 0.3048),
    ))
    .unwrap();
    assert_eq!((ft.flow_s, ft.travel_s), (100.0, 50.0));
}

#[test]
fn risk_matrix_bands_and_validation() {
    for (l, s, b) in [
        (1, 4, RiskBand::Low),
        (3, 3, RiskBand::Medium),
        (4, 4, RiskBand::High),
        (5, 4, RiskBand::Extreme),
    ] {
        assert_eq!(risk_matrix(l, s, MatrixSize::FiveByFive).unwrap().band, b);
    }
    assert!(risk_matrix(9, 1, MatrixSize::FiveByFive).is_err());
    assert!(risk_matrix(5, 1, MatrixSize::FourByFour).is_err());
}

#[test]
fn risk_reduction_works() {
    let r = risk_reduction(20.0, 8.0).unwrap();
    assert!(r.reduction_pct == 60.0 && r.effective);
}

#[test]
fn safety_score_validation() {
    assert!(safety_score(&SafetyScoreInput {
        audit_compliance_pct: Some(250.0),
        ..Default::default()
    })
    .is_err());
    assert!(safety_score(&SafetyScoreInput::default()).is_err());
    // (85·20 + 80·15) / 35 = 82.9
    let r = safety_score(&SafetyScoreInput {
        training_complete_pct: Some(85.0),
        audit_compliance_pct: Some(80.0),
        ..Default::default()
    })
    .unwrap();
    assert_eq!((r.score, r.grade), (82.9, Grade::B));
}

#[test]
fn stress_seven_areas() {
    let a = StressAreas {
        demands: 3.0,
        control: 4.0,
        manager_support: 2.0,
        peer_support: 4.0,
        relationships: 4.0,
        role: 4.0,
        change: 3.0,
    };
    assert_eq!(
        stress_risk(&a).unwrap().priority_areas,
        vec!["manager_support"]
    );
    assert!(stress_risk(&StressAreas { change: 6.0, ..a }).is_err());
}

#[test]
fn workload() {
    assert_eq!(manhours(10, 8.0, 5, 10.0).unwrap().total, 440.0);
    assert_eq!(fte(200_000.0, 2000.0).unwrap(), 100.0);
}
