//! Integration tests: exposure (ported from the Python 0.2.0 pytest suite).
#![allow(clippy::needless_range_loop)]

use hse_calculators::exposure::*;

#[test]
fn osha_pel_point_and_exchange_rate() {
    let NoiseResult::Osha {
        dose_pel_pct,
        twa_pel_db,
        limit_exceeded,
        ..
    } = noise_dose(90.0, 8.0, NoiseStandard::Osha).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (dose_pel_pct, twa_pel_db, limit_exceeded),
        (100.0, Some(90.0), false)
    );
    let NoiseResult::Osha { dose_pel_pct, .. } =
        noise_dose(95.0, 4.0, NoiseStandard::Osha).unwrap()
    else {
        panic!()
    };
    assert_eq!(dose_pel_pct, 100.0);
}

#[test]
fn osha_separate_thresholds_and_ceiling() {
    let NoiseResult::Osha {
        dose_pel_pct,
        action_level_exceeded,
        ..
    } = noise_dose(85.0, 8.0, NoiseStandard::Osha).unwrap()
    else {
        panic!()
    };
    assert_eq!(dose_pel_pct, 0.0);
    assert!(action_level_exceeded);
    let NoiseResult::Osha {
        ceiling_115dba_exceeded,
        ..
    } = noise_dose(116.0, 0.1, NoiseStandard::Osha).unwrap()
    else {
        panic!()
    };
    assert!(ceiling_115dba_exceeded);
}

#[test]
fn acgih_85_criterion() {
    let NoiseResult::Acgih {
        dose_pct, twa_db, ..
    } = noise_dose(85.0, 8.0, NoiseStandard::Acgih).unwrap()
    else {
        panic!()
    };
    assert_eq!((dose_pct, twa_db), (100.0, Some(85.0)));
    let NoiseResult::Acgih { limit_exceeded, .. } =
        noise_dose(88.0, 8.0, NoiseStandard::Acgih).unwrap()
    else {
        panic!()
    };
    assert!(limit_exceeded);
}

#[test]
fn eu_lex() {
    let segs = [
        NoiseSegment {
            leq: 88.0,
            hours: 4.0,
        },
        NoiseSegment {
            leq: 82.0,
            hours: 4.0,
        },
    ];
    let NoiseResult::Eu {
        lex_8h_db,
        upper_action_exceeded,
        ..
    } = noise_exposure(&segs, NoiseStandard::Eu).unwrap()
    else {
        panic!()
    };
    let expected = 10.0 * (0.5 * 10f64.powf(8.8) + 0.5 * 10f64.powf(8.2)).log10();
    assert!((lex_8h_db - expected).abs() < 0.06 && upper_action_exceeded);
}

#[test]
fn noise_validation() {
    assert_eq!(
        noise_exposure(&[], NoiseStandard::Osha)
            .unwrap_err()
            .field(),
        "segments"
    );
    let e = noise_exposure(
        &[
            NoiseSegment {
                leq: 90.0,
                hours: 8.0,
            },
            NoiseSegment {
                leq: 90.0,
                hours: -1.0,
            },
        ],
        NoiseStandard::Osha,
    )
    .unwrap_err();
    assert_eq!(e.field(), "segments[1].hours");
}

#[test]
fn vibration() {
    assert_eq!(hav(5.0, 2.0).unwrap().a8, 2.5);
    let r = wbv(1.0, 8.0, Axis::X).unwrap();
    assert!(r.a8 == 1.4 && r.limit_value_exceeded);
}

#[test]
fn coshh_spot_checks() {
    use Airborne::{High, Low, Medium as Med};
    use Form::*;
    use HazardGroup::*;
    use Quantity::{Large, Medium, Small};
    for (h, q, v, f, want) in [
        (A, Large, High, Liquid, 2),
        (A, Medium, High, Liquid, 2),
        (A, Medium, Med, Solid, 1),
        (B, Large, High, Solid, 3),
        (C, Large, Med, Solid, 4),
        (D, Small, Low, Liquid, 2),
        (E, Small, Low, Solid, 4),
    ] {
        assert_eq!(
            coshh(h, q, v, f, false).control_approach,
            want,
            "{h:?} {q:?} {v:?} {f:?}"
        );
    }
    assert!(coshh(A, Small, Low, Solid, true).skin_hazard_note.is_some());
}

#[test]
fn coshh_monotone() {
    for t in [&COSHH_SOLID, &COSHH_LIQUID] {
        for h in 0..4 {
            for q in 0..3 {
                for v in 0..3 {
                    let x = t[h][q][v];
                    assert!((1..=4).contains(&x));
                    if h < 3 {
                        assert!(x <= t[h + 1][q][v]);
                    }
                    if q < 2 {
                        assert!(x <= t[h][q + 1][v]);
                    }
                    if v < 2 {
                        assert!(x <= t[h][q][v + 1]);
                    }
                }
            }
        }
    }
}
