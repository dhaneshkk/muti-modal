//! Cross-implementation conformance: replays the cases in
//! `tests/fixtures/python_reference.tsv` (generated from the Python 0.2.0
//! package by `tools/gen_conformance.py`) and requires the Rust results to
//! match exactly — including which inputs are rejected. Rounding follows
//! Python's `round()` (correctly rounded, ties to even), so no tolerance is used.
#![allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use hse_calculators::{
    environmental as env, ergonomics as erg, exposure as exp, fire, incident_rates as ir, risk,
    workload, Result,
};

const FIXTURE: &str = include_str!("fixtures/python_reference.tsv");

fn b(x: bool) -> f64 {
    f64::from(u8::from(x))
}
fn o(x: Option<f64>) -> f64 {
    x.unwrap_or(f64::NAN) // "none" in the fixture
}

/// Exact match (NaN stands for "none" on both sides).
fn same(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

fn parse(s: &str) -> f64 {
    match s {
        "none" => f64::NAN,
        "inf" => f64::INFINITY,
        _ => s.parse().unwrap_or_else(|_| panic!("bad number {s:?}")),
    }
}

fn run(case: &str, a: &[f64]) -> Option<Result<Vec<f64>>> {
    let u = |i: usize| a[i] as u32;
    let r: Result<Vec<f64>> =
        match case {
            "trir" => ir::trir(a[0] as u64, a[1]).map(|r| vec![r.rate]),
            "ltifr" => ir::ltifr(a[0] as u64, a[1]).map(|r| vec![r.rate]),
            "emr" => ir::emr(&ir::EmrInput {
                actual_primary: a[0],
                actual_excess: a[1],
                expected_losses: a[2],
                expected_primary: a[3],
                weight: a[4],
                ballast: a[5],
            })
            .map(|r| vec![r.emr]),
            "incident_cost" => ir::incident_cost(a[0], a[1])
                .map(|r| vec![r.indirect_multiplier, r.indirect, r.total, r.revenue_needed]),
            c if c.starts_with("noise_") => {
                let n = a[0] as usize;
                let segs: Vec<exp::NoiseSegment> = (0..n)
                    .map(|k| exp::NoiseSegment {
                        leq: a[1 + 2 * k],
                        hours: a[2 + 2 * k],
                    })
                    .collect();
                let std = match c {
                    "noise_osha" => exp::NoiseStandard::Osha,
                    "noise_acgih" => exp::NoiseStandard::Acgih,
                    _ => exp::NoiseStandard::Eu,
                };
                exp::noise_exposure(&segs, std).map(|r| match r {
                    exp::NoiseResult::Osha {
                        dose_pel_pct,
                        dose_action_pct,
                        twa_pel_db,
                        twa_action_db,
                        action_level_exceeded,
                        limit_exceeded,
                        ceiling_115dba_exceeded,
                    } => vec![
                        dose_pel_pct,
                        dose_action_pct,
                        o(twa_pel_db),
                        o(twa_action_db),
                        b(action_level_exceeded),
                        b(limit_exceeded),
                        b(ceiling_115dba_exceeded),
                    ],
                    exp::NoiseResult::Acgih {
                        dose_pct,
                        twa_db,
                        limit_exceeded,
                    } => vec![dose_pct, o(twa_db), b(limit_exceeded)],
                    exp::NoiseResult::Eu {
                        lex_8h_db,
                        lower_action_exceeded,
                        upper_action_exceeded,
                        elv_exceeded_unprotected,
                    } => {
                        vec![
                            lex_8h_db,
                            b(lower_action_exceeded),
                            b(upper_action_exceeded),
                            b(elv_exceeded_unprotected),
                        ]
                    }
                })
            }
            "hav" => exp::hav(a[0], a[1])
                .map(|r| vec![r.a8, b(r.action_value_exceeded), b(r.limit_value_exceeded)]),
            "wbv" => {
                let ax = [exp::Axis::X, exp::Axis::Y, exp::Axis::Z][a[2] as usize];
                exp::wbv(a[0], a[1], ax)
                    .map(|r| vec![r.a8, b(r.action_value_exceeded), b(r.limit_value_exceeded)])
            }
            "coshh" => {
                use exp::{Airborne, Form, HazardGroup as H, Quantity};
                let g = [H::A, H::B, H::C, H::D, H::E][a[0] as usize];
                let q = [Quantity::Small, Quantity::Medium, Quantity::Large][a[1] as usize];
                let v = [Airborne::Low, Airborne::Medium, Airborne::High][a[2] as usize];
                let f = [Form::Solid, Form::Liquid][a[3] as usize];
                Ok(vec![f64::from(
                    exp::coshh(g, q, v, f, false).control_approach,
                )])
            }
            "wbgt" => {
                let wet = if a[2] == 0.0 {
                    env::WetBulb::Natural(a[3])
                } else {
                    env::WetBulb::FromHumidity(a[3])
                };
                let cat = [
                    env::WorkCategory::Light,
                    env::WorkCategory::Moderate,
                    env::WorkCategory::Heavy,
                    env::WorkCategory::VeryHeavy,
                ][a[5] as usize];
                env::wbgt(&env::WbgtInput {
                    dry_bulb_c: a[0],
                    globe_temp_c: a[1],
                    wet_bulb: wet,
                    outdoor_solar: a[4] != 0.0,
                    work_category: cat,
                    acclimatized: a[6] != 0.0,
                    clothing_adjustment_c: a[7],
                })
                .map(|r| {
                    vec![
                        r.wbgt,
                        r.wbgt_eff,
                        r.max_work_fraction.map_or(-1.0, |f| f64::from(f as u8)),
                        f64::from(r.risk_level as u8),
                    ]
                })
            }
            "heat_index" => env::heat_index(a[0], a[1])
                .map(|r| vec![r.heat_index_c, f64::from(r.caution as u8)]),
            "niosh" => erg::niosh_lift(&erg::NioshInput {
                horizontal_cm: a[0],
                vertical_cm: a[1],
                vertical_travel_cm: a[2],
                angle_degrees: a[3],
                frequency_per_min: a[4],
                duration_hours: a[5],
                coupling: [
                    erg::Coupling::Good,
                    erg::Coupling::Fair,
                    erg::Coupling::Poor,
                ][a[6] as usize],
                load_kg: a[7],
            })
            .map(|r| {
                let m = r.multipliers;
                vec![
                    m.hm,
                    m.vm,
                    m.dm,
                    m.am,
                    m.fm,
                    m.cm,
                    r.rwl,
                    r.li,
                    f64::from(r.risk as u8),
                ]
            }),
            "evacuation" => fire::evacuation_time(&fire::EvacuationInput::new(u(0), a[1], a[2]))
                .map(|r| {
                    vec![
                        r.effective_width_m,
                        r.travel_s,
                        r.flow_s,
                        r.rset_s,
                        r.rset_minutes,
                    ]
                }),
            "extinguisher" => {
                let hz = [
                    fire::HazardClass::Light,
                    fire::HazardClass::Ordinary,
                    fire::HazardClass::Extra,
                ][a[1] as usize];
                let rating = (a[2] >= 0.0).then(|| u(2));
                fire::fire_extinguisher_size(a[0], hz, rating)
                    .map(|r| vec![r.area_per_extinguisher_m2, f64::from(r.count_minimum)])
            }
            "fire_load_wood_office" => fire::fire_load(
                &[fire::FireLoadItem {
                    material: fire::Material::Wood,
                    kg: a[0],
                }],
                a[1],
                Some(fire::Occupancy::Office),
            )
            .map(|r| {
                vec![
                    r.fire_load_mj_per_m2,
                    b(r.exceeds_reference.unwrap_or(false)),
                ]
            }),
            "ventilation_office" => env::ventilation(&env::VentilationInput {
                floor_area_m2: a[0],
                ceiling_height_m: a[1],
                occupancy: u(2),
                zone: env::ZoneRates::Office,
                ez: a[3],
            })
            .map(|r| {
                vec![
                    r.breathing_zone_cfm,
                    r.outdoor_air_cfm,
                    r.outdoor_air_lps,
                    r.outdoor_air_ach,
                ]
            }),
            "manhours" => workload::manhours(u(0), a[1], u(2), a[3])
                .map(|r| vec![r.regular, r.overtime, r.total]),
            "safety_score" => risk::safety_score(&risk::SafetyScoreInput {
                trir: Some(a[0]),
                ltifr: Some(a[1]),
                near_miss_per_recordable: Some(a[2]),
                training_complete_pct: Some(a[3]),
                audit_compliance_pct: Some(a[4]),
                ..Default::default()
            })
            .map(|r| vec![r.score, f64::from(r.grade as u8)]),
            "stress" => risk::stress_risk(&risk::StressAreas {
                demands: a[0],
                control: a[1],
                manager_support: a[2],
                peer_support: a[3],
                relationships: a[4],
                role: a[5],
                change: a[6],
            })
            .map(|r| vec![r.average_score, f64::from(r.rating as u8)]),
            "risk_matrix" => {
                let size = if a[0] == 4.0 {
                    risk::MatrixSize::FourByFour
                } else {
                    risk::MatrixSize::FiveByFive
                };
                risk::risk_matrix(a[1] as u8, a[2] as u8, size)
                    .map(|r| vec![f64::from(r.score), f64::from(r.band as u8)])
            }
            _ => return None,
        };
    Some(r)
}

fn reba_sweep(variant: usize) -> String {
    let mut s = String::new();
    for n in 1..=3 {
        for t in 1..=5 {
            for lg in 1..=4 {
                for ua in 1..=6 {
                    for la in 1..=2 {
                        for wr in 1..=3 {
                            let p = erg::RebaInput::posture(n, t, lg, ua, la, wr);
                            let i = match variant {
                                0 => p,
                                1 => erg::RebaInput { load_kg: 7.0, ..p },
                                2 => erg::RebaInput {
                                    load_kg: 12.0,
                                    shock_or_rapid_force: true,
                                    coupling: erg::RebaCoupling::Unacceptable,
                                    static_posture: true,
                                    repeated_actions: true,
                                    rapid_large_changes: true,
                                    ..p
                                },
                                _ => erg::RebaInput {
                                    coupling: erg::RebaCoupling::Fair,
                                    static_posture: true,
                                    ..p
                                },
                            };
                            s.push(char::from(b'A' + erg::reba(&i).unwrap().score));
                        }
                    }
                }
            }
        }
    }
    s
}

fn rula_sweep(f: u8) -> String {
    let mut s = String::new();
    for ua in 1..=6 {
        for la in 1..=3 {
            for wr in 1..=4 {
                for tw in 1..=2 {
                    for nk in 1..=6 {
                        for tr in 1..=6 {
                            for lg in 1..=2 {
                                let i = erg::RulaInput {
                                    muscle_use_a: f > 0,
                                    muscle_use_b: f == 1,
                                    force_a: f,
                                    force_b: f,
                                    ..erg::RulaInput::posture(ua, la, wr, tw, nk, tr, lg)
                                };
                                s.push(char::from(b'0' + erg::rula(&i).unwrap().score));
                            }
                        }
                    }
                }
            }
        }
    }
    s
}

#[test]
fn rust_matches_python_reference() {
    let mut checked = 0;
    let mut failures = Vec::new();
    for (ln, line) in FIXTURE.lines().enumerate() {
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 3, "line {}", ln + 1);
        let (case, inputs, expected) = (cols[0], cols[1], cols[2]);
        match case {
            "reba_sweep" => {
                if reba_sweep(inputs.parse().unwrap()) != expected {
                    failures.push(format!("{case} variant {inputs}"));
                }
            }
            "rula_sweep" => {
                if rula_sweep(inputs.parse().unwrap()) != expected {
                    failures.push(format!("{case} force {inputs}"));
                }
            }
            _ => {
                let a: Vec<f64> = inputs.split(',').map(parse).collect();
                let got = run(case, &a).unwrap_or_else(|| panic!("unknown case {case}"));
                match (got, expected) {
                    (Err(_), "err") => {}
                    (Ok(v), "err") => failures.push(format!(
                        "{case}({inputs}): Rust accepted {v:?}, Python rejected"
                    )),
                    (Err(e), _) => failures.push(format!(
                        "{case}({inputs}): Rust rejected ({e}), Python gave {expected}"
                    )),
                    (Ok(v), exp) => {
                        let want: Vec<f64> = exp.split(',').map(parse).collect();
                        if v.len() != want.len() || !v.iter().zip(&want).all(|(x, y)| same(*x, *y))
                        {
                            failures
                                .push(format!("{case}({inputs}): Rust {v:?} vs Python {want:?}"));
                        }
                    }
                }
            }
        }
        checked += 1;
    }
    println!("checked {checked} cases against Python 0.2.0");
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(checked > 4000);
}
