//! Validation and rounding helpers.
use crate::{HseError, Result};

/// Round to `n` decimal places, correctly rounded with ties to even on the
/// exact binary value — the same result as Python's `round(x, n)`.
pub(crate) fn round_to(x: f64, n: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let r: f64 = format!("{x:.n$}").parse().unwrap_or(x);
    if r == 0.0 {
        0.0 // no negative zero
    } else {
        r
    }
}

pub(crate) fn finite(field: &str, x: f64) -> Result<f64> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(HseError::new(
            field,
            format!("must be a finite number, got {x}"),
        ))
    }
}

/// `x >= lo`
pub(crate) fn ge(field: &str, x: f64, lo: f64) -> Result<f64> {
    let x = finite(field, x)?;
    if x >= lo {
        Ok(x)
    } else {
        Err(HseError::new(field, format!("must be >= {lo}, got {x}")))
    }
}

/// `x > lo`
pub(crate) fn gt(field: &str, x: f64, lo: f64) -> Result<f64> {
    let x = finite(field, x)?;
    if x > lo {
        Ok(x)
    } else {
        Err(HseError::new(field, format!("must be > {lo}, got {x}")))
    }
}

/// `lo <= x <= hi`
pub(crate) fn within(field: &str, x: f64, lo: f64, hi: f64) -> Result<f64> {
    let x = ge(field, x, lo)?;
    if x <= hi {
        Ok(x)
    } else {
        Err(HseError::new(field, format!("must be <= {hi}, got {x}")))
    }
}

/// `lo < x <= hi`
pub(crate) fn gt_le(field: &str, x: f64, lo: f64, hi: f64) -> Result<f64> {
    let x = gt(field, x, lo)?;
    if x <= hi {
        Ok(x)
    } else {
        Err(HseError::new(field, format!("must be <= {hi}, got {x}")))
    }
}

/// Integer score in `lo..=hi`.
pub(crate) fn score(field: &str, x: u8, lo: u8, hi: u8) -> Result<usize> {
    if (lo..=hi).contains(&x) {
        Ok(usize::from(x))
    } else {
        Err(HseError::new(
            field,
            format!("must be an integer in [{lo}, {hi}], got {x}"),
        ))
    }
}

/// Thousands-separated integer rendering, e.g. `1,000,000`.
pub(crate) fn thousands(x: f64) -> String {
    let neg = x < 0.0;
    let digits = format!("{:.0}", x.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_matches_python() {
        // Python: [round(0.25,1), round(0.35,1), round(2.5), round(3.5), round(0.125,2), round(1.005,2), round(-2.5)]
        let got = [
            round_to(0.25, 1),
            round_to(0.35, 1),
            round_to(2.5, 0),
            round_to(3.5, 0),
            round_to(0.125, 2),
            round_to(1.005, 2),
            round_to(-2.5, 0),
        ];
        assert_eq!(got, [0.2, 0.3, 2.0, 4.0, 0.12, 1.0, -2.0]);
        assert_eq!(round_to(-0.04, 1).to_bits(), 0.0_f64.to_bits());
        assert!(round_to(f64::INFINITY, 2).is_infinite());
    }

    #[test]
    fn thousands_formatting() {
        assert_eq!(thousands(200_000.0), "200,000");
        assert_eq!(thousands(999.0), "999");
        assert_eq!(thousands(1_234_567.4), "1,234,567");
    }
}
