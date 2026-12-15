//! Height and lifting (plan A3): golden values from the usual worked examples,
//! and a property test that sling leg tension is never below load / legs (the
//! Lean theorem `tension_ge_share`, on the f64 code).
use hse_calculators::{height::*, lifting::*};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

fn clearance(anchor_height: f64, available: Option<f64>) -> FallClearanceInput {
    // the textbook case in feet: 6 ft lanyard, 3.5 ft deceleration, 5 ft D-ring,
    // 1 ft stretch, 3 ft margin, 6 ft free-fall limit
    FallClearanceInput {
        anchor_height,
        lanyard_length: 6.0,
        deceleration_distance: 3.5,
        d_ring_height: 5.0,
        harness_stretch: 1.0,
        safety_margin: 3.0,
        max_free_fall: 6.0,
        available_clearance: available,
    }
}

#[test]
fn fall_clearance_worked_examples() {
    // anchor at D-ring height: 6 ft free fall, 13.5 ft clearance below the working surface
    let r = fall_clearance(&clearance(5.0, Some(15.0))).unwrap();
    assert_eq!(
        (r.free_fall, r.total_fall, r.required_clearance),
        (6.0, 10.5, 13.5)
    );
    assert!(r.free_fall_ok);
    assert_eq!(r.clearance_ok, Some(true));
    assert!(r.warnings.is_empty());
    // anchor at foot level: 11 ft free fall, 18.5 ft clearance, over the 6 ft limit
    let r = fall_clearance(&clearance(0.0, Some(12.0))).unwrap();
    assert_eq!((r.free_fall, r.required_clearance), (11.0, 18.5));
    assert!(!r.free_fall_ok);
    assert_eq!(r.clearance_ok, Some(false));
    assert_eq!(r.warnings.len(), 3);
    // anchor well overhead: lanyard already taut, no free fall
    let r = fall_clearance(&clearance(12.0, None)).unwrap();
    assert_eq!((r.free_fall, r.required_clearance), (0.0, 7.5));
    assert_eq!(r.clearance_ok, None);
    // exactly the required clearance is enough
    assert_eq!(
        fall_clearance(&clearance(5.0, Some(13.5)))
            .unwrap()
            .clearance_ok,
        Some(true)
    );
}

#[test]
fn fall_clearance_rejects_bad_input() {
    let mut i = clearance(5.0, None);
    i.lanyard_length = 0.0;
    assert_eq!(fall_clearance(&i).unwrap_err().field(), "lanyard_length");
    let mut i = clearance(-1.0, None);
    assert_eq!(fall_clearance(&i).unwrap_err().field(), "anchor_height");
    i = clearance(5.0, Some(f64::NAN));
    assert_eq!(
        fall_clearance(&i).unwrap_err().field(),
        "available_clearance"
    );
}

#[test]
fn swing_fall_three_four_five() {
    let s = swing_fall(3.0, 4.0, Some(30.0)).unwrap();
    assert_eq!(
        (s.line_length, s.extra_drop, s.angle_deg),
        (5.0, 1.0, 36.87)
    );
    assert_eq!(s.angle_ok, Some(false));
    let plumb = swing_fall(0.0, 4.0, None).unwrap();
    assert_eq!(
        (plumb.extra_drop, plumb.angle_deg, plumb.angle_ok),
        (0.0, 0.0, None)
    );
    assert!(swing_fall(1.0, 0.0, None).is_err());
    assert!(swing_fall(1.0, 1.0, Some(90.0)).is_err());
}

fn two_leg(load: f64, from_horizontal: f64) -> SlingInput {
    SlingInput {
        load,
        legs: 2,
        angle: SlingAngle::FromHorizontal(from_horizontal),
        assume_two_legs_carry: true,
        leg_wll: None,
        min_angle_from_horizontal_deg: 30.0,
    }
}

#[test]
fn sling_rigging_chart() {
    // load factors on rigging charts (ASME B30.9 / LEEA): 90° 1.000, 60° 1.155, 45° 1.414, 30° 2.000
    for (angle, factor, tension) in [
        (90.0, 1.0, 500.0),
        (60.0, 1.155, 577.35),
        (45.0, 1.414, 707.11),
        (30.0, 2.0, 1000.0),
    ] {
        let r = sling_tension(&two_leg(1000.0, angle)).unwrap();
        assert_eq!(
            (r.load_factor, r.leg_tension),
            (factor, tension),
            "{angle}°"
        );
        assert!(r.angle_permitted, "{angle}°");
    }
    // a pack that asks for 45° refuses a 40° leg
    let strict = SlingInput {
        min_angle_from_horizontal_deg: 45.0,
        ..two_leg(1000.0, 40.0)
    };
    assert!(!sling_tension(&strict).unwrap().angle_permitted);
    assert!(
        sling_tension(&SlingInput {
            min_angle_from_horizontal_deg: 45.0,
            ..two_leg(1000.0, 45.0)
        })
        .unwrap()
        .angle_permitted
    );
    let flat = sling_tension(&two_leg(1000.0, 25.0)).unwrap();
    assert!(!flat.angle_permitted);
    assert_eq!(flat.warnings.len(), 1);
    // the same angle measured from vertical
    let v = SlingInput {
        angle: SlingAngle::FromVertical(30.0),
        ..two_leg(1000.0, 0.1)
    };
    assert_eq!(sling_tension(&v).unwrap().leg_tension, 577.35);
}

#[test]
fn sling_legs_and_wll() {
    let four = SlingInput {
        legs: 4,
        leg_wll: Some(500.0),
        ..two_leg(1000.0, 60.0)
    };
    let r = sling_tension(&four).unwrap();
    assert_eq!(
        (r.bearing_legs, r.leg_tension, r.utilisation_pct),
        (2, 577.35, Some(115.5))
    );
    assert!(r.warnings.iter().any(|w| w.contains("WLL")));
    let shared = sling_tension(&SlingInput {
        assume_two_legs_carry: false,
        ..four
    })
    .unwrap();
    assert_eq!((shared.bearing_legs, shared.leg_tension), (4, 288.68));
    let single = SlingInput {
        legs: 1,
        angle: SlingAngle::FromVertical(0.0),
        ..two_leg(800.0, 90.0)
    };
    assert_eq!(sling_tension(&single).unwrap().leg_tension, 800.0);
    assert!(sling_tension(&SlingInput {
        angle: SlingAngle::FromVertical(10.0),
        ..single
    })
    .is_err());
    assert_eq!(
        sling_tension(&SlingInput { legs: 5, ..four })
            .unwrap_err()
            .field(),
        "legs"
    );
    assert!(sling_tension(&two_leg(1000.0, 0.0)).is_err());
    assert!(sling_tension(&two_leg(1000.0, 91.0)).is_err());
    assert!(sling_tension(&SlingInput {
        angle: SlingAngle::FromVertical(90.0),
        ..four
    })
    .is_err());
}

#[test]
fn sling_tension_never_below_share() {
    let mut r = Lcg(11);
    for _ in 0..20_000 {
        let legs = 1 + (r.next() * 4.0) as u8 % 4;
        let angle = if legs == 1 { 0.0 } else { r.range(0.0, 89.0) };
        let i = SlingInput {
            load: r.range(1.0, 50_000.0),
            legs,
            angle: SlingAngle::FromVertical(angle),
            assume_two_legs_carry: r.next() < 0.5,
            leg_wll: None,
            min_angle_from_horizontal_deg: 30.0,
        };
        let out = sling_tension(&i).unwrap();
        let share = i.load / f64::from(out.bearing_legs);
        assert!(out.leg_tension + 0.005 >= share, "{i:?} -> {out:?}");
        assert!(out.load_factor >= 1.0);
    }
}

fn lift(load: f64, radius: f64) -> CraneLiftInput {
    let row = |radius, capacity| ChartRow { radius, capacity };
    CraneLiftInput {
        load,
        rigging: 0.8,
        hook_block_and_deductions: 0.7,
        radius,
        chart: vec![
            row(3.0, 50.0),
            row(5.0, 35.0),
            row(8.0, 22.0),
            row(10.0, 17.0),
        ],
        critical_threshold_pct: 75.0,
    }
}

#[test]
fn crane_chart_utilisation() {
    // 7 m is read at the 8 m row (22 t): 16.5 / 22 = 75 %, at the threshold, routine
    let r = crane_utilisation(&lift(15.0, 7.0)).unwrap();
    assert_eq!(
        (r.gross_load, r.chart_radius, r.capacity, r.utilisation_pct),
        (16.5, 8.0, 22.0, 75.0)
    );
    assert_eq!(r.category, LiftCategory::Routine);
    let r = crane_utilisation(&lift(15.0, 9.0)).unwrap();
    assert_eq!(
        (r.capacity, r.utilisation_pct, r.category),
        (17.0, 97.1, LiftCategory::Critical)
    );
    assert_eq!(
        crane_utilisation(&lift(18.0, 9.0)).unwrap().category,
        LiftCategory::Overload
    );
    // on a chart radius exactly
    assert_eq!(crane_utilisation(&lift(15.0, 5.0)).unwrap().capacity, 35.0);
    assert!(crane_utilisation(&lift(15.0, 11.0)).is_err());
    assert!(crane_utilisation(&lift(15.0, 2.0)).is_err());
}

#[test]
fn crane_chart_must_be_sane() {
    let mut i = lift(15.0, 7.0);
    i.chart[2].capacity = 40.0;
    assert_eq!(
        crane_utilisation(&i).unwrap_err().field(),
        "chart[2].capacity"
    );
    let mut i = lift(15.0, 7.0);
    i.chart[1].radius = 3.0;
    assert_eq!(
        crane_utilisation(&i).unwrap_err().field(),
        "chart[1].radius"
    );
    let mut i = lift(15.0, 7.0);
    i.chart.clear();
    assert!(crane_utilisation(&i).is_err());
    let mut i = lift(15.0, 7.0);
    i.critical_threshold_pct = 120.0;
    assert!(crane_utilisation(&i).is_err());
}
