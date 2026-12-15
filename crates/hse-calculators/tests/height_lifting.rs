//! Height and lifting (plan A3, typed units since A7): golden values from the usual worked
//! examples, mixed-unit cases, and a property test that sling leg tension is never below
//! load / legs (the Lean theorem `tension_ge_share`, on the f64 code).
use hse_calculators::units::{Length, LengthUnit, Mass, MassUnit};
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

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * b.abs().max(1.0)
}

fn clearance(anchor_ft: f64, available_ft: Option<f64>) -> FallClearanceInput {
    // the textbook case in feet: 6 ft lanyard, 3.5 ft deceleration, 5 ft D-ring,
    // 1 ft stretch, 3 ft margin, 6 ft free-fall limit
    FallClearanceInput {
        anchor_height: Length::ft(anchor_ft),
        lanyard_length: Length::ft(6.0),
        deceleration_distance: Length::ft(3.5),
        d_ring_height: Length::ft(5.0),
        harness_stretch: Length::ft(1.0),
        safety_margin: Length::ft(3.0),
        max_free_fall: Length::ft(6.0),
        available_clearance: available_ft.map(Length::ft),
    }
}

#[test]
fn fall_clearance_worked_examples() {
    // anchor at D-ring height: 6 ft free fall, 13.5 ft clearance below the working surface
    let r = fall_clearance(&clearance(5.0, Some(15.0))).unwrap();
    assert_eq!(r.required_clearance.unit(), LengthUnit::Foot);
    assert_eq!(
        (
            r.free_fall.to_ft(),
            r.total_fall.to_ft(),
            r.required_clearance.to_ft()
        ),
        (6.0, 10.5, 13.5)
    );
    assert!(r.free_fall_ok);
    assert_eq!(r.clearance_ok, Some(true));
    assert!(r.warnings.is_empty());
    // anchor at foot level: 11 ft free fall, 18.5 ft clearance, over the 6 ft limit
    let r = fall_clearance(&clearance(0.0, Some(12.0))).unwrap();
    assert_eq!(
        (r.free_fall.to_ft(), r.required_clearance.to_ft()),
        (11.0, 18.5)
    );
    assert!(!r.free_fall_ok);
    assert_eq!(r.clearance_ok, Some(false));
    assert_eq!(r.warnings.len(), 3);
    assert!(r.warnings[0].contains("11.00 ft"), "{}", r.warnings[0]);
    // anchor well overhead: lanyard already taut, no free fall
    let r = fall_clearance(&clearance(12.0, None)).unwrap();
    assert_eq!(
        (r.free_fall.to_ft(), r.required_clearance.to_ft()),
        (0.0, 7.5)
    );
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
fn fall_clearance_mixed_units() {
    // a metric harness spec with an imperial anchor survey: same answer as all-feet
    let mut i = clearance(5.0, None);
    i.anchor_height = Length::inches(60.0);
    i.deceleration_distance = Length::m(3.5 * 0.3048);
    i.safety_margin = Length::cm(3.0 * 30.48);
    i.available_clearance = Some(Length::m(4.1148)); // exactly 13.5 ft
    let r = fall_clearance(&i).unwrap();
    assert!(close(r.required_clearance.to_ft(), 13.5));
    assert!(close(r.required_clearance.to_m(), 4.1148));
    assert_eq!(r.clearance_ok, Some(true));
    // a 1.8 m free-fall limit is a little under 6 ft: a 6 ft free fall now fails it
    i.max_free_fall = Length::m(1.8);
    assert!(!fall_clearance(&i).unwrap().free_fall_ok);
}

#[test]
fn fall_clearance_rejects_bad_input() {
    let mut i = clearance(5.0, None);
    i.lanyard_length = Length::ft(0.0);
    assert_eq!(fall_clearance(&i).unwrap_err().field(), "lanyard_length");
    let i = clearance(-1.0, None);
    assert_eq!(fall_clearance(&i).unwrap_err().field(), "anchor_height");
    let i = clearance(5.0, Some(f64::NAN));
    assert_eq!(
        fall_clearance(&i).unwrap_err().field(),
        "available_clearance"
    );
}

#[test]
fn swing_fall_three_four_five() {
    let s = swing_fall(Length::m(3.0), Length::m(4.0), Some(30.0)).unwrap();
    assert_eq!(
        (s.line_length, s.extra_drop, s.angle_deg),
        (Length::m(5.0), Length::m(1.0), 36.87)
    );
    assert_eq!(s.angle_ok, Some(false));
    // offset in feet, anchor height in metres: result in feet
    let mixed = swing_fall(Length::ft(3.0), Length::m(4.0 * 0.3048), None).unwrap();
    assert_eq!(mixed.extra_drop.unit(), LengthUnit::Foot);
    assert!(close(mixed.extra_drop.to_ft(), 1.0));
    let plumb = swing_fall(Length::m(0.0), Length::m(4.0), None).unwrap();
    assert_eq!(
        (plumb.extra_drop, plumb.angle_deg, plumb.angle_ok),
        (Length::m(0.0), 0.0, None)
    );
    assert!(swing_fall(Length::m(1.0), Length::m(0.0), None).is_err());
    assert!(swing_fall(Length::m(1.0), Length::m(1.0), Some(90.0)).is_err());
}

fn two_leg(load_kg: f64, from_horizontal: f64) -> SlingInput {
    SlingInput {
        load: Mass::kg(load_kg),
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
            (r.load_factor, r.leg_tension.round(2).to_kg()),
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
    assert_eq!(
        sling_tension(&v).unwrap().leg_tension.round(2),
        Mass::kg(577.35)
    );
}

#[test]
fn sling_legs_and_wll() {
    let four = SlingInput {
        legs: 4,
        leg_wll: Some(Mass::kg(500.0)),
        ..two_leg(1000.0, 60.0)
    };
    let r = sling_tension(&four).unwrap();
    assert_eq!(
        (
            r.bearing_legs,
            r.leg_tension.round(2).to_kg(),
            r.utilisation_pct
        ),
        (2, 577.35, Some(115.5))
    );
    assert!(r.warnings.iter().any(|w| w.contains("WLL")));
    let shared = sling_tension(&SlingInput {
        assume_two_legs_carry: false,
        ..four
    })
    .unwrap();
    assert_eq!(
        (shared.bearing_legs, shared.leg_tension.round(2).to_kg()),
        (4, 288.68)
    );
    // a load in lb against a WLL in tonnes: tension comes back in lb
    let lb = SlingInput {
        load: Mass::lb(2_000.0),
        leg_wll: Some(Mass::tonnes(0.5)),
        ..four
    };
    let r = sling_tension(&lb).unwrap();
    assert_eq!(r.leg_tension.unit(), MassUnit::Pound);
    assert_eq!(r.leg_tension.round(1).to_lb(), 1154.7);
    assert_eq!(r.utilisation_pct, Some(104.8));
    let single = SlingInput {
        legs: 1,
        angle: SlingAngle::FromVertical(0.0),
        ..two_leg(800.0, 90.0)
    };
    assert_eq!(sling_tension(&single).unwrap().leg_tension, Mass::kg(800.0));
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
            load: if r.next() < 0.5 {
                Mass::kg(r.range(1.0, 50_000.0))
            } else {
                Mass::lb(r.range(1.0, 100_000.0))
            },
            legs,
            angle: SlingAngle::FromVertical(angle),
            assume_two_legs_carry: r.next() < 0.5,
            leg_wll: None,
            min_angle_from_horizontal_deg: 30.0,
        };
        let out = sling_tension(&i).unwrap();
        let share = i.load / f64::from(out.bearing_legs);
        assert!(out.leg_tension >= share, "{i:?} -> {out:?}");
        assert!(out.load_factor >= 1.0);
    }
}

fn lift(load_t: f64, radius_m: f64) -> CraneLiftInput {
    let row = |radius, capacity| ChartRow {
        radius: Length::m(radius),
        capacity: Mass::tonnes(capacity),
    };
    CraneLiftInput {
        load: Mass::tonnes(load_t),
        rigging: Mass::tonnes(0.8),
        hook_block_and_deductions: Mass::kg(700.0),
        radius: Length::m(radius_m),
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
    assert_eq!(r.gross_load.unit(), MassUnit::Tonne);
    assert!(close(r.gross_load.to_tonnes(), 16.5));
    assert_eq!(
        (r.chart_radius, r.capacity, r.utilisation_pct),
        (Length::m(8.0), Mass::tonnes(22.0), 75.0)
    );
    assert_eq!(r.category, LiftCategory::Routine);
    let r = crane_utilisation(&lift(15.0, 9.0)).unwrap();
    assert_eq!(
        (r.capacity, r.utilisation_pct, r.category),
        (Mass::tonnes(17.0), 97.1, LiftCategory::Critical)
    );
    assert_eq!(
        crane_utilisation(&lift(18.0, 9.0)).unwrap().category,
        LiftCategory::Overload
    );
    // on a chart radius exactly, and the same radius in feet
    assert_eq!(
        crane_utilisation(&lift(15.0, 5.0)).unwrap().capacity,
        Mass::tonnes(35.0)
    );
    let ft = CraneLiftInput {
        radius: Length::ft(5.0 / 0.3048),
        ..lift(15.0, 5.0)
    };
    assert_eq!(crane_utilisation(&ft).unwrap().capacity, Mass::tonnes(35.0));
    assert!(crane_utilisation(&lift(15.0, 11.0)).is_err());
    assert!(crane_utilisation(&lift(15.0, 2.0)).is_err());
}

#[test]
fn crane_chart_must_be_sane() {
    let mut i = lift(15.0, 7.0);
    i.chart[2].capacity = Mass::tonnes(40.0);
    assert_eq!(
        crane_utilisation(&i).unwrap_err().field(),
        "chart[2].capacity"
    );
    let mut i = lift(15.0, 7.0);
    i.chart[1].radius = Length::m(3.0);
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
