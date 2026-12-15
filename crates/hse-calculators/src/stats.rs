//! Rate statistics (plan A5): confidence intervals for incident rates and
//! u-chart limits, for the KPI pack.
//!
//! A TRIR of 1.2 from 3 recordables is not a different safety performance from
//! a TRIR of 0.8 from 2: the counts are small and Poisson. [`rate_ci`] gives the
//! exact (Garwood) interval, and [`u_chart`] tells a real change from noise
//! month by month.
use crate::util::{gt, round_to};
use crate::{HseError, Result};

/// ln Γ(x), Lanczos (g = 7, n = 9), for x > 0.
fn ln_gamma(x: f64) -> f64 {
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        // reflection
        let pi = std::f64::consts::PI;
        return (pi / (pi * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = C[0];
    let t = x + 7.5;
    for (i, c) in C.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Regularised lower incomplete gamma P(a, x), a > 0, x ≥ 0.
fn gamma_p(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let lead = a * x.ln() - x - ln_gamma(a);
    if x < a + 1.0 {
        // series
        let (mut sum, mut term, mut n) = (1.0 / a, 1.0 / a, a);
        for _ in 0..1000 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term.abs() < sum.abs() * 1e-16 {
                break;
            }
        }
        (sum.ln() + lead).exp()
    } else {
        // continued fraction for Q, Lentz
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..1000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < tiny {
                d = tiny;
            }
            c = b + an / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        1.0 - (lead.exp() * h)
    }
}

/// x with P(a, x) = p (Gamma(a, 1) quantile), by bisection.
fn gamma_quantile(p: f64, a: f64) -> f64 {
    let mut hi = a.max(1.0);
    while gamma_p(a, hi) < p {
        hi *= 2.0;
    }
    let mut lo = 0.0;
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if gamma_p(a, mid) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Exact (Garwood) confidence interval for a Poisson mean given `count` events:
/// lower = χ²(α/2; 2k)/2, upper = χ²(1 − α/2; 2k + 2)/2.
pub fn poisson_ci(count: u64, confidence: f64) -> Result<(f64, f64)> {
    let c = gt("confidence", confidence, 0.0)?;
    if c >= 1.0 {
        return Err(HseError::new("confidence", format!("must be < 1, got {c}")));
    }
    let alpha = 1.0 - c;
    #[allow(clippy::cast_precision_loss)]
    let k = count as f64;
    let lower = if count == 0 {
        0.0
    } else {
        gamma_quantile(alpha / 2.0, k)
    };
    let upper = gamma_quantile(1.0 - alpha / 2.0, k + 1.0);
    Ok((lower, upper))
}

/// A rate with its confidence interval.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RateCi {
    /// Events per `base` hours.
    pub rate: f64,
    /// Lower bound.
    pub lower: f64,
    /// Upper bound.
    pub upper: f64,
    /// Confidence level used.
    pub confidence: f64,
}

/// Rate per `base_hours` with an exact Poisson interval.
pub fn rate_ci(count: u64, hours_worked: f64, base_hours: f64, confidence: f64) -> Result<RateCi> {
    let h = gt("hours_worked", hours_worked, 0.0)?;
    let base = gt("base_hours", base_hours, 0.0)?;
    let (lo, hi) = poisson_ci(count, confidence)?;
    let scale = base / h;
    #[allow(clippy::cast_precision_loss)]
    let rate = count as f64 * scale;
    Ok(RateCi {
        rate: round_to(rate, 3),
        lower: round_to(lo * scale, 3),
        upper: round_to(hi * scale, 3),
        confidence,
    })
}

/// TRIR (per 200,000 h) with a 95 % exact interval.
pub fn trir_ci(recordables: u64, hours_worked: f64) -> Result<RateCi> {
    rate_ci(recordables, hours_worked, 200_000.0, 0.95)
}

/// LTIFR (per 1,000,000 h) with a 95 % exact interval.
pub fn ltifr_ci(lost_time_injuries: u64, hours_worked: f64) -> Result<RateCi> {
    rate_ci(lost_time_injuries, hours_worked, 1_000_000.0, 0.95)
}

/// One reporting period (a month, say).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Period {
    /// Events in the period.
    pub count: u64,
    /// Hours worked in the period.
    pub hours: f64,
}

/// Why a period stands out on the u-chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum USignal {
    /// Above the upper control limit: a real rise, investigate.
    AboveUcl,
    /// Below a non-zero lower control limit: a real fall (or under-reporting).
    BelowLcl,
    /// Eighth or later period in a row on the same side of the centre line: a shift.
    Run,
}

/// One period on the u-chart.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct UPoint {
    /// The period's rate per `base_hours`.
    pub rate: f64,
    /// Lower control limit (≥ 0).
    pub lcl: f64,
    /// Upper control limit.
    pub ucl: f64,
    /// `None` when the period is within limits.
    pub signal: Option<USignal>,
}

/// Result of [`u_chart`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct UChart {
    /// Centre line ū = Σ counts / Σ exposure, per `base_hours`.
    pub centre: f64,
    /// One point per period, in input order.
    pub points: Vec<UPoint>,
}

/// u-chart with 3-sigma limits that vary with each period's hours:
/// ū ± 3·√(ū / nᵢ), nᵢ = hoursᵢ / base. Flags points outside the limits and
/// runs of 8 on one side of the centre.
pub fn u_chart(periods: &[Period], base_hours: f64) -> Result<UChart> {
    if periods.is_empty() {
        return Err(HseError::new("periods", "needs at least one period"));
    }
    let base = gt("base_hours", base_hours, 0.0)?;
    let mut n = Vec::with_capacity(periods.len());
    let (mut total_c, mut total_n) = (0.0, 0.0);
    for (k, p) in periods.iter().enumerate() {
        let ni = gt(&format!("periods[{k}].hours"), p.hours, 0.0)? / base;
        n.push(ni);
        #[allow(clippy::cast_precision_loss)]
        let c = p.count as f64;
        total_c += c;
        total_n += ni;
    }
    let ubar = total_c / total_n;
    let mut points = Vec::with_capacity(periods.len());
    let (mut side, mut run) = (0_i8, 0_usize);
    for (p, ni) in periods.iter().zip(&n) {
        #[allow(clippy::cast_precision_loss)]
        let u = p.count as f64 / ni;
        let s = 3.0 * (ubar / ni).sqrt();
        let (lcl, ucl) = ((ubar - s).max(0.0), ubar + s);
        let this = if u > ubar {
            1
        } else if u < ubar {
            -1
        } else {
            0
        };
        if this != 0 && this == side {
            run += 1;
        } else {
            side = this;
            run = usize::from(this != 0);
        }
        let signal = if u > ucl {
            Some(USignal::AboveUcl)
        } else if lcl > 0.0 && u < lcl {
            Some(USignal::BelowLcl)
        } else if run >= 8 {
            Some(USignal::Run)
        } else {
            None
        };
        points.push(UPoint {
            rate: round_to(u, 3),
            lcl: round_to(lcl, 3),
            ucl: round_to(ucl, 3),
            signal,
        });
    }
    Ok(UChart {
        centre: round_to(ubar, 3),
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_p_known_values() {
        // P(1, x) = 1 - e^-x
        for x in [0.1_f64, 1.0, 3.0, 10.0] {
            assert!((gamma_p(1.0, x) - (1.0 - (-x).exp())).abs() < 1e-12);
        }
        assert!((ln_gamma(5.0) - 24f64.ln()).abs() < 1e-12);
        assert!((ln_gamma(0.5) - std::f64::consts::PI.sqrt().ln()).abs() < 1e-12);
    }
}
