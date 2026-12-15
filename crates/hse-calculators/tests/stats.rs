//! Rate statistics (plan A5): exact Poisson intervals against scipy.stats.chi2, and u-chart limits.
use hse_calculators::stats::*;

#[test]
fn garwood_against_scipy() {
    // scipy: chi2.ppf(0.025, 2k)/2, chi2.ppf(0.975, 2k+2)/2
    for (k, lo, hi) in [
        (0_u64, 0.0, 3.6889),
        (1, 0.0253, 5.5716),
        (3, 0.6187, 8.7673),
        (5, 1.6235, 11.6683),
        (10, 4.7954, 18.3904),
        (50, 37.111, 65.9188),
    ] {
        let (l, h) = poisson_ci(k, 0.95).unwrap();
        assert!(
            (l - lo).abs() < 6e-5 && (h - hi).abs() < 6e-5,
            "k={k}: {l} {h}"
        );
    }
    let (l, h) = poisson_ci(3, 0.90).unwrap();
    assert!((l - 0.8177).abs() < 6e-5 && (h - 7.7537).abs() < 6e-5);
    assert!(poisson_ci(3, 1.0).is_err());
    assert!(poisson_ci(3, 0.0).is_err());
}

#[test]
fn trir_and_ltifr_intervals() {
    // 3 recordables in 500,000 h: TRIR 1.2, 95 % CI 0.247 to 3.507
    let t = trir_ci(3, 500_000.0).unwrap();
    assert_eq!((t.rate, t.lower, t.upper), (1.2, 0.247, 3.507));
    // 0 LTIs in 2,000,000 h: LTIFR 0, but up to 1.844 is consistent with the data
    let z = ltifr_ci(0, 2_000_000.0).unwrap();
    assert_eq!((z.rate, z.lower, z.upper), (0.0, 0.0, 1.844));
    assert!(trir_ci(1, 0.0).is_err());
}

#[test]
fn u_chart_limits_and_signals() {
    // twelve months of 100,000 h each, 2 recordables a month, then a spike
    let mut periods = vec![
        Period {
            count: 2,
            hours: 100_000.0
        };
        11
    ];
    periods.push(Period {
        count: 9,
        hours: 100_000.0,
    });
    let u = u_chart(&periods, 200_000.0).unwrap();
    // u-bar = 31 / (12 x 0.5) = 5.167; limits 5.167 +- 3 sqrt(5.167 / 0.5)
    assert_eq!(u.centre, 5.167);
    let p = u.points[0];
    assert_eq!((p.rate, p.lcl, p.ucl), (4.0, 0.0, 14.81));
    assert_eq!(u.points[11].rate, 18.0);
    assert_eq!(u.points[11].signal, Some(USignal::AboveUcl));
    // the 11 quiet months are each below the centre: from the 8th a run
    assert_eq!(u.points[6].signal, None);
    assert_eq!(u.points[7].signal, Some(USignal::Run));
    // limits widen for a short month
    let v = u_chart(
        &[
            Period {
                count: 1,
                hours: 10_000.0,
            },
            Period {
                count: 10,
                hours: 400_000.0,
            },
        ],
        200_000.0,
    )
    .unwrap();
    assert!(v.points[0].ucl > v.points[1].ucl);
    assert!(u_chart(&[], 200_000.0).is_err());
    assert_eq!(
        u_chart(
            &[Period {
                count: 1,
                hours: 0.0
            }],
            200_000.0
        )
        .unwrap_err()
        .field(),
        "periods[0].hours"
    );
}

#[test]
fn below_lcl_on_a_large_site() {
    let mut periods = vec![
        Period {
            count: 40,
            hours: 2_000_000.0
        };
        6
    ];
    periods.push(Period {
        count: 5,
        hours: 2_000_000.0,
    });
    let u = u_chart(&periods, 200_000.0).unwrap();
    assert!(u.points[6].lcl > 0.0);
    assert_eq!(u.points[6].signal, Some(USignal::BelowLcl));
}
