//! UTC dates without a calendar crate (Howard Hinnant's `days_from_civil`, proleptic Gregorian).

pub fn unix_ms(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: f64) -> i64 {
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let doy = (153 * (i64::from(mo) + if mo > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(d) - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60) * 1000 + (s * 1000.0).round() as i64
}

/// (year, month, day, hour, minute, second, millisecond)
pub fn civil(ms: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let r = rem as u32;
    (y, m as u32, d as u32, r / 3_600_000, r / 60_000 % 60, r / 1000 % 60, r % 1000)
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(unix_ms(1970, 1, 1, 0, 0, 0.0), 0);
        assert_eq!(unix_ms(2027, 1, 4, 6, 30, 2.25), 1_799_044_202_250);
        // every day from 1999 to 2101 round-trips
        let mut ms = unix_ms(1999, 1, 1, 12, 34, 56.789);
        while ms < unix_ms(2101, 1, 1, 0, 0, 0.0) {
            let (y, mo, d, h, mi, s, f) = civil(ms);
            assert!((1..=days_in_month(y, mo)).contains(&d));
            assert_eq!(unix_ms(y, mo, d, h, mi, f64::from(s) + f64::from(f) / 1000.0), ms);
            ms += 86_400_000;
        }
    }
}
