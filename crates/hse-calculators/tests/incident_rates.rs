//! Integration tests: incident_rates (ported from the Python 0.2.0 pytest suite).
#![allow(clippy::needless_range_loop)]

use hse_calculators::incident_rates::*;
use hse_calculators::Date;

#[test]
fn trir_osha_base() {
    let r = trir(3, 500_000.0).unwrap();
    assert_eq!((r.rate, r.base), (1.2, 200_000));
    assert_eq!(r.formula, "(3 × 200,000) ÷ 500,000");
}

#[test]
fn other_rates() {
    assert_eq!(ltir(1, 200_000.0).unwrap().rate, 1.0);
    assert_eq!(dart(2, 200_000.0).unwrap().rate, 2.0);
    assert_eq!(ltifr(3, 500_000.0).unwrap().rate, 6.0);
    assert_eq!(frequency_rate(1, 1_000_000.0).unwrap().rate, 1.0);
    assert_eq!(
        severity_rate(10, 1_000_000.0, RateBase::Ilo).unwrap().rate,
        10.0
    );
}

#[test]
fn rates_reject_bad_hours() {
    for h in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        let e = trir(5, h).unwrap_err();
        assert_eq!(e.field(), "hours_worked");
    }
}

fn emr_in(ap: f64, ae: f64, e: f64, ep: f64, w: f64, b: f64) -> EmrInput {
    EmrInput {
        actual_primary: ap,
        actual_excess: ae,
        expected_losses: e,
        expected_primary: ep,
        weight: w,
        ballast: b,
    }
}

#[test]
fn emr_ncci_formula() {
    assert_eq!(
        emr(&emr_in(0.0, 0.0, 100.0, 30.0, 0.0, 0.0)).unwrap().emr,
        0.7
    );
    let r = emr(&emr_in(30.0, 70.0, 100.0, 30.0, 0.5, 50.0)).unwrap();
    assert_eq!((r.emr, r.band), (1.0, EmrBand::Neutral));
    assert!(emr(&emr_in(0.0, 0.0, 100.0, 150.0, 0.5, 0.0)).is_err());
}

#[test]
fn safety_pays_bands() {
    for (d, m) in [
        (0.0, 4.5),
        (2999.0, 4.5),
        (3000.0, 1.6),
        (5000.0, 1.2),
        (9999.0, 1.2),
        (10_000.0, 1.1),
    ] {
        assert_eq!(
            incident_cost(d, 10.0).unwrap().indirect_multiplier,
            m,
            "direct {d}"
        );
    }
    assert!(incident_cost(1000.0, 0.0).is_err());
}

#[test]
fn bird_and_heinrich() {
    let b = pyramid(1, 10, 600, PyramidModel::Bird);
    assert_eq!(
        (b.expected_near_miss, b.reporting_gap),
        (600, ReportingGap::Good)
    );
    let z = pyramid(0, 9, 0, PyramidModel::Heinrich);
    assert_eq!(
        (z.reporting_gap, z.near_miss_ratio),
        (ReportingGap::NotApplicable, None)
    );
    assert_eq!(
        pyramid(2, 0, 300, PyramidModel::Heinrich).reporting_gap,
        ReportingGap::Moderate
    );
}

#[test]
fn safe_days_counts() {
    let r = safe_days(
        Date::parse_iso("2026-01-01").unwrap(),
        Some(Date::new(2026, 1, 15).unwrap()),
    )
    .unwrap();
    assert_eq!(r.days, 14);
    let r = safe_days(
        Date::parse_iso("2024-02-28").unwrap(),
        Some(Date::parse_iso("2025-02-28").unwrap()),
    )
    .unwrap();
    assert_eq!(r.days, 366);
    assert!(safe_days(
        Date::parse_iso("2026-02-01").unwrap(),
        Some(Date::parse_iso("2026-01-01").unwrap())
    )
    .is_err());
}

#[test]
fn working_days() {
    let r = working_days_lost(
        &[
            LostDaysIncident {
                days_away: 4,
                days_restricted: 2,
            },
            LostDaysIncident {
                days_away: 1,
                days_restricted: 0,
            },
        ],
        0.5,
    )
    .unwrap();
    assert_eq!((r.total_lost, r.full_day_equivalents), (7, 6.0));
    assert!(working_days_lost(&[], 1.5).is_err());
}
