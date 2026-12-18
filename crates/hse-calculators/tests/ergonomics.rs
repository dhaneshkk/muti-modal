//! Integration tests: ergonomics (ported from the Python 0.2.0 pytest suite).
#![allow(clippy::needless_range_loop)]

use hse_calculators::ergonomics::*;
use hse_calculators::units::{Length, Mass};

const IDEAL: NioshInput = NioshInput {
    horizontal: Length::cm(25.0),
    vertical: Length::cm(75.0),
    vertical_travel: Length::cm(25.0),
    angle_degrees: 0.0,
    frequency_per_min: 0.2,
    duration_hours: 1.0,
    coupling: Coupling::Good,
    load: Mass::kg(23.0),
};

/// Small deterministic PRNG (no dev-dependencies).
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

#[test]
fn niosh_ideal_lift() {
    let r = niosh_lift(&IDEAL).unwrap();
    assert_eq!((r.rwl, r.li), (23.0, 1.0));
}

#[test]
fn niosh_cutoffs() {
    let cases: [(NioshInput, &str); 4] = [
        (
            NioshInput {
                horizontal: Length::cm(100.0),
                ..IDEAL
            },
            "H > 63 cm",
        ),
        (
            NioshInput {
                vertical: Length::cm(180.0),
                ..IDEAL
            },
            "V > 175 cm",
        ),
        (
            NioshInput {
                vertical_travel: Length::cm(180.0),
                ..IDEAL
            },
            "D > 175 cm",
        ),
        (
            NioshInput {
                angle_degrees: 150.0,
                ..IDEAL
            },
            "A > 135°",
        ),
    ];
    for (i, reason) in cases {
        let r = niosh_lift(&NioshInput {
            load: Mass::kg(5.0),
            ..i
        })
        .unwrap();
        assert!(
            r.rwl == 0.0 && r.risk == LiftRisk::High && r.outside_limits.contains(&reason),
            "{reason}"
        );
        assert!(r.li.is_infinite());
    }
}

#[test]
fn niosh_fm_columns() {
    let fm = |f, d, v| {
        niosh_lift(&NioshInput {
            frequency_per_min: f,
            duration_hours: d,
            vertical: Length::cm(v),
            ..IDEAL
        })
        .unwrap()
        .multipliers
        .fm
    };
    assert_eq!(fm(4.0, 2.0, 75.0), 0.72);
    assert_eq!(fm(10.0, 0.5, 80.0), 0.45);
    assert_eq!(fm(9.0, 8.0, 80.0), 0.15);
    assert_eq!(fm(9.0, 8.0, 50.0), 0.0);
    assert!(niosh_lift(&NioshInput {
        duration_hours: 9.0,
        ..IDEAL
    })
    .is_err());
}

#[test]
fn fm_non_increasing() {
    for c in 0..6 {
        for r in 0..FM.len() - 1 {
            assert!(FM[r + 1][c] <= FM[r][c]);
        }
    }
}

#[test]
fn niosh_rwl_bounds_random() {
    let mut g = Lcg(0);
    let couplings = [Coupling::Good, Coupling::Fair, Coupling::Poor];
    for _ in 0..20_000 {
        let i = NioshInput {
            horizontal: Length::cm(g.range(1.0, 90.0)),
            vertical: Length::cm(g.range(0.0, 200.0)),
            vertical_travel: Length::cm(g.range(0.0, 200.0)),
            angle_degrees: g.range(0.0, 180.0),
            frequency_per_min: g.range(0.0, 18.0),
            duration_hours: g.range(0.1, 8.0),
            coupling: couplings[(g.next() * 3.0) as usize % 3],
            load: Mass::kg(g.range(0.0, 40.0)),
        };
        let r = niosh_lift(&i).unwrap();
        assert!((0.0..=23.0).contains(&r.rwl), "{i:?} → {}", r.rwl);
    }
}

#[test]
fn reba_minimum_and_activity() {
    let r = reba(&RebaInput::posture(1, 1, 1, 1, 1, 1)).unwrap();
    assert_eq!((r.score, r.risk), (1, RebaRisk::Negligible));
    let r = reba(&RebaInput {
        static_posture: true,
        repeated_actions: true,
        rapid_large_changes: true,
        ..RebaInput::posture(1, 1, 1, 1, 1, 1)
    })
    .unwrap();
    assert_eq!(r.score, 4);
}

#[test]
fn reba_exhaustive_range_and_monotone_in_adjustments() {
    for n in 1..=3 {
        for t in 1..=5 {
            for lg in 1..=4 {
                for ua in 1..=6 {
                    for la in 1..=2 {
                        for wr in 1..=3 {
                            let p = RebaInput::posture(n, t, lg, ua, la, wr);
                            let lo = reba(&p).unwrap().score;
                            let hi = reba(&RebaInput {
                                load: Mass::kg(12.0),
                                shock_or_rapid_force: true,
                                coupling: RebaCoupling::Unacceptable,
                                static_posture: true,
                                repeated_actions: true,
                                rapid_large_changes: true,
                                ..p
                            })
                            .unwrap()
                            .score;
                            assert!(1 <= lo && lo <= hi && hi <= 15);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn rula_minimum_and_exhaustive_range() {
    assert_eq!(
        rula(&RulaInput::posture(1, 1, 1, 1, 1, 1, 1))
            .unwrap()
            .score,
        1
    );
    for ua in 1..=6 {
        for la in 1..=3 {
            for wr in 1..=4 {
                for tw in 1..=2 {
                    for nk in 1..=6 {
                        for tr in 1..=6 {
                            for lg in 1..=2 {
                                for f in [0, 3] {
                                    let i = RulaInput {
                                        muscle_use_a: f > 0,
                                        muscle_use_b: f > 0,
                                        force_a: f,
                                        force_b: f,
                                        ..RulaInput::posture(ua, la, wr, tw, nk, tr, lg)
                                    };
                                    let s = rula(&i).unwrap().score;
                                    assert!((1..=7).contains(&s));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn rula_rejects_out_of_range() {
    for bad in [0, 7] {
        assert_eq!(
            rula(&RulaInput::posture(bad, 1, 1, 1, 1, 1, 1))
                .unwrap_err()
                .field(),
            "upper_arm"
        );
    }
    assert!(rula(&RulaInput {
        force_a: 4,
        ..RulaInput::posture(1, 1, 1, 1, 1, 1, 1)
    })
    .is_err());
}

#[test]
fn manual_handling_screen_labelled() {
    let r = manual_handling_screen(&ManualHandlingInput {
        load: Mass::kg(40.0),
        distance: Length::m(15.0),
        frequency_per_hour: 40.0,
        twisted: true,
        awkward_posture: true,
        two_person: false,
    })
    .unwrap();
    assert_eq!(
        (r.color, r.method),
        (TrafficLight::Red, "non-standard screening")
    );
}
