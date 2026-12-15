//! Gas tests (plan A2): golden values from the worked examples in OSHA 29 CFR
//! 1910.1000(d), and a property test that the mixture index never falls when a
//! concentration rises (the Lean theorem `mix_mono`, on the f64 code).
use hse_calculators::gas::*;
use hse_calculators::units::{Pressure, Temperature};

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

fn reading(o2: f64, lel: f64, h2s: f64, co: f64) -> GasReading {
    GasReading {
        o2_pct: o2,
        lel_pct: lel,
        h2s_ppm: h2s,
        co_ppm: co,
    }
}

#[test]
fn four_gas_against_limits() {
    let g = GasLimits::GENERIC;
    let clean = gas_test(&reading(20.9, 0.0, 0.0, 0.0), &g).unwrap();
    assert!(clean.pass);
    assert_eq!(clean.checks.len(), 4);
    // limits are inclusive
    assert!(gas_test(&reading(19.5, 10.0, 1.0, 25.0), &g).unwrap().pass);
    assert!(gas_test(&reading(23.5, 0.0, 0.0, 0.0), &g).unwrap().pass);
    let low = gas_test(&reading(19.4, 0.0, 0.0, 0.0), &g).unwrap();
    assert!(!low.pass);
    assert_eq!(low.checks[0].fault, Some(GasFault::Deficient));
    assert_eq!(low.checks[0].limit, 19.5);
    let high = gas_test(&reading(23.6, 0.0, 0.0, 0.0), &g).unwrap();
    assert_eq!(high.checks[0].fault, Some(GasFault::Enriched));
    let bad = gas_test(&reading(20.9, 10.1, 1.5, 30.0), &g).unwrap();
    assert!(!bad.pass);
    let faults: Vec<_> = bad.checks.iter().map(|c| (c.gas, c.fault)).collect();
    assert_eq!(
        faults,
        vec![
            (Gas::O2, None),
            (Gas::Lel, Some(GasFault::AboveLimit)),
            (Gas::H2s, Some(GasFault::AboveLimit)),
            (Gas::Co, Some(GasFault::AboveLimit)),
        ]
    );
    // a rule pack's own limits replace the fallback
    let pack = GasLimits {
        h2s_max_ppm: 10.0,
        ..GasLimits::GENERIC
    };
    assert!(gas_test(&reading(20.9, 0.0, 5.0, 0.0), &pack).unwrap().pass);
}

#[test]
fn gas_test_rejects_bad_input() {
    let g = GasLimits::GENERIC;
    assert_eq!(
        gas_test(&reading(-1.0, 0.0, 0.0, 0.0), &g)
            .unwrap_err()
            .field(),
        "o2_pct"
    );
    assert_eq!(
        gas_test(&reading(20.9, 101.0, 0.0, 0.0), &g)
            .unwrap_err()
            .field(),
        "lel_pct"
    );
    assert_eq!(
        gas_test(&reading(20.9, 0.0, f64::NAN, 0.0), &g)
            .unwrap_err()
            .field(),
        "h2s_ppm"
    );
    assert_eq!(
        gas_test(&reading(20.9, 0.0, 0.0, -2.0), &g)
            .unwrap_err()
            .field(),
        "co_ppm"
    );
    let swapped = GasLimits {
        o2_min_pct: 24.0,
        ..g
    };
    assert_eq!(
        gas_test(&reading(20.9, 0.0, 0.0, 0.0), &swapped)
            .unwrap_err()
            .field(),
        "limits.o2_min_pct"
    );
}

#[test]
fn mixture_osha_example() {
    // 29 CFR 1910.1000(d)(2)(ii): A 500/1000, B 45/200, C 40/200 -> Em = 0.925, within limits
    let c = |concentration, limit| MixtureComponent {
        concentration,
        limit,
    };
    let m = mixture(&[c(500.0, 1000.0), c(45.0, 200.0), c(40.0, 200.0)]).unwrap();
    assert_eq!(m.index, 0.925);
    assert_eq!(m.fractions, vec![0.5, 0.225, 0.2]);
    assert!(!m.exceeds);
    assert!(
        mixture(&[c(500.0, 1000.0), c(45.0, 200.0), c(60.0, 200.0)])
            .unwrap()
            .exceeds
    );
    assert!(!mixture(&[c(1.0, 1.0)]).unwrap().exceeds); // exactly 1 is at the limit, not over
    assert!(mixture(&[]).is_err());
    assert_eq!(
        mixture(&[c(1.0, 0.0)]).unwrap_err().field(),
        "components[0].limit"
    );
    assert_eq!(
        mixture(&[c(1.0, 1.0), c(-1.0, 1.0)]).unwrap_err().field(),
        "components[1].concentration"
    );
}

#[test]
fn mixture_never_falls_when_a_concentration_rises() {
    let mut r = Lcg(7);
    for _ in 0..20_000 {
        let n = 1 + (r.next() * 6.0) as usize;
        let xs: Vec<MixtureComponent> = (0..n)
            .map(|_| MixtureComponent {
                concentration: r.range(0.0, 500.0),
                limit: r.range(0.1, 1000.0),
            })
            .collect();
        let mut ys = xs.clone();
        let k = (r.next() * n as f64) as usize % n;
        ys[k].concentration += r.range(0.0, 50.0);
        let (a, b) = (mixture(&xs).unwrap(), mixture(&ys).unwrap());
        assert!(b.index >= a.index, "{xs:?} -> {ys:?}");
        assert!(!a.exceeds || b.exceeds);
    }
}

#[test]
fn twa_osha_example() {
    // 29 CFR 1910.1000(d)(1)(ii): 2 h at 150, 2 h at 75, 4 h at 50 -> 81.25 ppm, below a 100 ppm PEL
    let s = |concentration, duration| Sample {
        concentration,
        duration,
    };
    let t = twa_8h(&[s(150.0, 2.0), s(75.0, 2.0), s(50.0, 4.0)], Some(100.0)).unwrap();
    assert_eq!(t.average, 81.25);
    assert_eq!(t.exceeds, Some(false));
    // a 12 h shift is still divided by 8
    assert_eq!(twa_8h(&[s(10.0, 12.0)], None).unwrap().average, 15.0);
    // unsampled time counts as zero
    assert_eq!(twa_8h(&[s(80.0, 4.0)], None).unwrap().average, 40.0);
    assert!(twa_8h(&[s(1.0, 25.0)], None).is_err());
    assert!(twa_8h(&[], None).is_err());
    assert_eq!(
        twa_8h(&[s(1.0, 1.0)], Some(0.0)).unwrap_err().field(),
        "limit"
    );
}

#[test]
fn stel_fifteen_minutes() {
    let s = |concentration, duration| Sample {
        concentration,
        duration,
    };
    let st = stel(&[s(6.0, 10.0), s(3.0, 5.0)], Some(5.0)).unwrap();
    assert_eq!(st.average, 5.0);
    assert_eq!(st.exceeds, Some(false)); // at the limit
    assert_eq!(
        stel(&[s(6.0, 15.0)], Some(5.0)).unwrap().exceeds,
        Some(true)
    );
    assert!(stel(&[s(1.0, 10.0), s(1.0, 6.0)], None).is_err());
}

#[test]
fn ppm_mg_conversions() {
    // H2S M = 34.08: 1 ppm = 1.39 mg/m3 at 25 C; CO M = 28.01: 25 ppm = 28.6 mg/m3 (ACGIH lists 29)
    assert_eq!(
        ppm_to_mg_m3(1.0, 34.08, Conditions::Standard25C).unwrap(),
        1.3939
    );
    assert_eq!(
        ppm_to_mg_m3(25.0, 28.01, Conditions::Standard25C).unwrap(),
        28.6401
    );
    assert_eq!(
        mg_m3_to_ppm(28.6401, 28.01, Conditions::Standard25C).unwrap(),
        25.0
    );
    let ideal = Conditions::Measured {
        temp: Temperature::celsius(25.0),
        pressure: Pressure::kpa(101.325),
    };
    assert_eq!((ideal.molar_volume().unwrap() * 1e4).round() / 1e4, 24.4654);
    // hot and at altitude: the same ppm is fewer mg/m3
    let hot = Conditions::Measured {
        temp: Temperature::celsius(45.0),
        pressure: Pressure::kpa(95.0),
    };
    assert!(
        ppm_to_mg_m3(10.0, 34.08, hot).unwrap()
            < ppm_to_mg_m3(10.0, 34.08, Conditions::Standard25C).unwrap()
    );
    assert!(ppm_to_mg_m3(1.0, 0.0, Conditions::Standard25C).is_err());
    // the same air given in °F and psi
    let imperial = Conditions::Measured {
        temp: Temperature::fahrenheit(77.0),
        pressure: Pressure::psi(14.695_948_775_5),
    };
    assert!((imperial.molar_volume().unwrap() - 24.4654).abs() < 1e-3);
    assert!(Conditions::Measured {
        temp: Temperature::celsius(25.0),
        pressure: Pressure::kpa(10.0)
    }
    .molar_volume()
    .is_err());
}
