//! NMEA 0183 sentences: framing, checksum, and the values the overlay shows.
use crate::config::ShipCfg;
use crate::time::{days_in_month, unix_ms};
use serde::{Deserialize, Serialize};

/// One value of the ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// GPS time, Unix milliseconds (UTC)
    Utc,
    /// degrees
    Roll,
    Pitch,
    Yaw,
    /// metres
    Heave,
    /// degrees true
    Heading,
    /// speed over ground, knots
    Sog,
    /// speed through the water, knots
    Stw,
    /// wind as felt on deck: knots, and degrees clockwise from the bow it comes from
    RelWindSpeed,
    RelWindAngle,
    /// wind over the sea: knots, and degrees true it comes from
    TrueWindSpeed,
    TrueWindDir,
    /// hectopascal
    Pressure,
    /// degrees Celsius
    AirTemp,
}

impl Key {
    pub const ALL: [Key; 14] = [
        Key::Utc,
        Key::Roll,
        Key::Pitch,
        Key::Yaw,
        Key::Heave,
        Key::Heading,
        Key::Sog,
        Key::Stw,
        Key::RelWindSpeed,
        Key::RelWindAngle,
        Key::TrueWindSpeed,
        Key::TrueWindDir,
        Key::Pressure,
        Key::AirTemp,
    ];

    /// Values outside these limits are a faulty sensor or a damaged sentence, never a reading.
    fn range(self) -> (f64, f64) {
        match self {
            Key::Utc => (946_684_800_000.0, 4_102_444_800_000.0), // 2000 to 2100
            Key::Roll => (-90.0, 90.0),
            Key::Pitch => (-60.0, 60.0),
            Key::Yaw => (-360.0, 360.0),
            Key::Heave => (-30.0, 30.0),
            Key::Heading | Key::RelWindAngle | Key::TrueWindDir => (0.0, 360.0),
            Key::Sog => (0.0, 80.0),
            Key::Stw => (-20.0, 80.0),
            Key::RelWindSpeed | Key::TrueWindSpeed => (0.0, 200.0),
            Key::Pressure => (850.0, 1100.0),
            Key::AirTemp => (-60.0, 70.0),
        }
    }

    /// Motion changes within a second; the rest is slower.
    pub fn is_motion(self) -> bool {
        matches!(self, Key::Roll | Key::Pitch | Key::Yaw | Key::Heave | Key::Heading)
    }
}

/// What one line gave.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// a good sentence with readings: its identifier (`HEHDT`) and values
    Values(String, Vec<(Key, f64)>),
    /// a good sentence that carries nothing to show (another type, or empty or invalid-flagged fields)
    Unused(String),
}

/// XOR of the characters between `$` and `*`.
pub fn checksum(body: &[u8]) -> u8 {
    body.iter().fold(0, |c, b| c ^ b)
}

/// `$BODY*HH\r\n`
pub fn encode(body: &str) -> String {
    format!("${body}*{:02X}\r\n", checksum(body.as_bytes()))
}

/// Skip an IEC 61162-450 datagram header (`UdPbC\0`).
pub fn strip_datagram(d: &[u8]) -> &[u8] {
    match d.strip_prefix(b"UdPbC") {
        Some(r) => r.strip_prefix(b"\0").unwrap_or(r),
        None => d,
    }
}

/// The sentence's start character and body after every framing check: `$` or `!`, printable characters, `*` and a matching checksum.
fn body(line: &[u8]) -> Result<(u8, &str), String> {
    let mut l = line.trim_ascii();
    // a tag block (\s:GP0001,n:12*hh\) in front of the sentence
    if let Some(r) = l.strip_prefix(b"\\") {
        let end = r.iter().position(|&b| b == b'\\').ok_or("tag block without an end")?;
        l = &r[end + 1..];
    }
    let (&start, l) = l.split_first().filter(|(c, _)| b"$!".contains(c)).ok_or("does not start with $")?;
    if l.len() < 8 || l[l.len() - 3] != b'*' {
        return Err("no *checksum at the end".into());
    }
    let (b, cs) = l.split_at(l.len() - 3);
    if b.iter().any(|&c| !(32..127).contains(&c) || b"$*!\\".contains(&c)) {
        return Err("a character that no sentence may contain".into());
    }
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let want = match (hex(cs[1]), hex(cs[2])) {
        (Some(h), Some(l)) => h << 4 | l,
        _ => return Err("checksum is not two hex digits".into()),
    };
    let got = checksum(b);
    if got != want {
        return Err(format!("checksum says {want:02X}, worked out {got:02X}"));
    }
    std::str::from_utf8(b).map(|b| (start, b)).map_err(|_| "not text".into())
}

/// A number field: None when empty.
fn num(f: &[&str], i: usize) -> Result<Option<f64>, String> {
    let s = f.get(i).copied().unwrap_or("").trim();
    if s.is_empty() {
        return Ok(None);
    }
    if !s.bytes().all(|b| b.is_ascii_digit() || b"+-.".contains(&b)) {
        return Err(format!("field {i} {s:?} is not a number"));
    }
    s.parse().map(Some).map_err(|_| format!("field {i} {s:?} is not a number"))
}

fn unit(f: &[&str], i: usize, want: &str) -> Result<(), String> {
    match f.get(i).copied().unwrap_or("").trim() {
        u if u == want => Ok(()),
        u => Err(format!("field {i}: unit {u:?}, expected {want:?}")),
    }
}

fn hms(s: &str) -> Result<(u32, u32, f64), String> {
    let e = || format!("time {s:?}");
    if s.len() < 6 || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(e());
    }
    let (h, m) = (s[..2].parse().map_err(|_| e())?, s[2..4].parse().map_err(|_| e())?);
    let sec: f64 = s[4..].parse().map_err(|_| e())?;
    if h > 23 || m > 59 || sec >= 61.0 {
        return Err(e());
    }
    Ok((h, m, sec))
}

fn utc(time: &str, d: &str, m: &str, y: i64) -> Result<f64, String> {
    let (h, mi, s) = hms(time)?;
    let (d, m) = (d.parse::<u32>().map_err(|_| "day")?, m.parse::<u32>().map_err(|_| "month")?);
    if !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return Err(format!("date {y}-{m}-{d}"));
    }
    Ok(unix_ms(y, m, d, h, mi, s) as f64)
}

/// Decode one line. `Err` is a damaged or implausible sentence: nothing of it is used.
pub fn decode(line: &[u8], cfg: &ShipCfg) -> Result<Line, String> {
    let (start, b) = body(line)?;
    // AIS and other encapsulated sentences share the wire
    if start == b'!' {
        return Ok(Line::Unused("!".into()));
    }
    let f: Vec<&str> = b.split(',').collect();
    let id = f[0];
    // proprietary sentences ($P...) and anything that is not talker + three letters
    if id.starts_with('P') || id.len() != 5 || !id.is_ascii() {
        return Ok(Line::Unused(id.into()));
    }
    let mut out: Vec<(Key, f64)> = vec![];
    let field = |i: usize| f.get(i).copied().unwrap_or("").trim();
    match &id[2..] {
        "ZDA" if !field(1).is_empty() && !field(4).is_empty() => {
            let y = field(4).parse().map_err(|_| "year".to_string())?;
            out.push((Key::Utc, utc(field(1), field(2), field(3), y)?));
        }
        // V: the receiver warns that its fix is not valid
        "RMC" if field(2) == "A" => {
            let d = field(9);
            if d.len() == 6 && d.is_ascii() && !field(1).is_empty() {
                let y = 2000 + d[4..].parse::<i64>().map_err(|_| "year".to_string())?;
                out.push((Key::Utc, utc(field(1), &d[..2], &d[2..4], y)?));
            }
            out.extend(num(&f, 7)?.map(|v| (Key::Sog, v)));
        }
        "HDT" => {
            if let Some(v) = num(&f, 1)? {
                unit(&f, 2, "T")?;
                out.push((Key::Heading, v));
            }
        }
        // mode N: not valid
        "VTG" if field(9) != "N" => {
            if let Some(v) = num(&f, 5)? {
                unit(&f, 6, "N")?;
                out.push((Key::Sog, v));
            }
        }
        "VBW" if field(3) == "A" => out.extend(num(&f, 1)?.map(|v| (Key::Stw, v))),
        "MWV" if field(2) == "R" && field(5) == "A" => {
            if let (Some(a), Some(s)) = (num(&f, 1)?, num(&f, 3)?) {
                let knots = match field(4) {
                    "N" => s,
                    "M" => s * 3600.0 / 1852.0,
                    "K" => s / 1.852,
                    u => return Err(format!("field 4: speed unit {u:?}")),
                };
                out.extend([(Key::RelWindAngle, a), (Key::RelWindSpeed, knots)]);
            }
        }
        "MWD" => {
            if let (Some(d), Some(s)) = (num(&f, 1)?, num(&f, 5)?) {
                unit(&f, 2, "T")?;
                unit(&f, 6, "N")?;
                out.extend([(Key::TrueWindDir, d), (Key::TrueWindSpeed, s)]);
            }
        }
        "MDA" => {
            if let Some(bar) = num(&f, 3)? {
                unit(&f, 4, "B")?;
                out.push((Key::Pressure, bar * 1000.0));
            }
            if let Some(c) = num(&f, 5)? {
                unit(&f, 6, "C")?;
                out.push((Key::AirTemp, c));
            }
        }
        // groups of type, value, unit, transducer name
        "XDR" => {
            for g in 0..(f.len() - 1) / 4 {
                let i = 1 + 4 * g;
                let Some(key) = cfg.xdr_key(field(i + 3)) else { continue };
                let Some(v) = num(&f, i + 1)? else { continue };
                let v = match (key, field(i + 2)) {
                    (Key::Roll | Key::Pitch | Key::Yaw, "D") | (Key::Heave, "M") | (Key::AirTemp, "C") => v,
                    (Key::Pressure, "B") => v * 1000.0,
                    (Key::Pressure, "P") => v / 100.0,
                    (_, u) => return Err(format!("{}: unit {u:?} not understood", field(i + 3))),
                };
                out.push((key, v));
            }
        }
        _ => {}
    }
    out.retain(|(k, _)| cfg.accepts(*k, id));
    for (k, v) in &mut out {
        let (lo, hi) = k.range();
        if !(lo..=hi).contains(v) {
            return Err(format!("{k:?} = {v}: outside {lo} to {hi}"));
        }
        if cfg.flip.contains(k) {
            *v = -*v;
        }
        // unit changes leave digits no sensor sent (1009.1000000000001)
        *v = (*v * 1e4).round() / 1e4;
    }
    Ok(if out.is_empty() { Line::Unused(id.into()) } else { Line::Values(id.into(), out) })
}

/// Cuts a byte stream (TCP, serial) into lines; an endless line is dropped up to its end.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
    skipping: bool,
}

impl Lines {
    const MAX: usize = 1024;

    pub fn push(&mut self, data: &[u8], mut line: impl FnMut(&[u8])) {
        for &b in data {
            if b == b'\n' {
                if !self.skipping && !self.buf.trim_ascii().is_empty() {
                    line(&self.buf);
                }
                self.buf.clear();
                self.skipping = false;
            } else if !self.skipping {
                self.buf.push(b);
                if self.buf.len() > Self::MAX {
                    self.buf.clear();
                    self.skipping = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(body: &str) -> Result<Line, String> {
        decode(encode(body).as_bytes(), &ShipCfg::default())
    }
    fn vals(body: &str) -> Vec<(Key, f64)> {
        match dec(body) {
            Ok(Line::Values(_, v)) => v,
            o => panic!("{body}: {o:?}"),
        }
    }

    #[test]
    fn published_checksums() {
        // widely published example sentences
        let c = ShipCfg::default();
        assert!(decode(b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A\r\n", &c).is_ok());
        assert!(decode(b"$GPVTG,054.7,T,034.4,M,005.5,N,010.2,K*48", &c).is_ok());
        assert!(decode(b"$GPZDA,201530.00,04,07,2002,00,00*60\n", &c).is_ok());
    }

    #[test]
    fn every_sentence() {
        assert_eq!(vals("GPZDA,063002.25,04,01,2027,00,00"), [(Key::Utc, 1_799_044_202_250.0)]);
        assert_eq!(
            vals("GPRMC,063002.00,A,1903.2,N,07218.5,E,12.4,73.5,040127,,,A"),
            [(Key::Utc, 1_799_044_202_000.0), (Key::Sog, 12.4)]
        );
        assert_eq!(vals("HEHDT,073.2,T"), [(Key::Heading, 73.2)]);
        assert_eq!(vals("GPVTG,73.5,T,,M,12.4,N,23.0,K,A"), [(Key::Sog, 12.4)]);
        assert_eq!(vals("VDVBW,-1.5,0.1,A,12.4,0.1,A"), [(Key::Stw, -1.5)]);
        assert_eq!(vals("WIMWV,040.0,R,23.1,N,A"), [(Key::RelWindAngle, 40.0), (Key::RelWindSpeed, 23.1)]);
        assert!((vals("WIMWV,040.0,R,10.0,M,A")[1].1 - 19.438).abs() < 1e-3);
        assert_eq!(vals("WIMWD,128.0,T,,M,21.0,N,10.8,M"), [(Key::TrueWindDir, 128.0), (Key::TrueWindSpeed, 21.0)]);
        let mda = vals("WIMDA,29.80,I,1.0093,B,27.4,C,,C,,,,C,,T,,M,,N,,M");
        assert!((mda[0].1 - 1009.3).abs() < 1e-9 && mda[1] == (Key::AirTemp, 27.4));
        assert_eq!(
            vals("IIXDR,A,3.8,D,ROLL,A,-0.7,D,PTCH,D,0.61,M,HEAV,A,1.2,D,YAW"),
            [(Key::Roll, 3.8), (Key::Pitch, -0.7), (Key::Heave, 0.61), (Key::Yaw, 1.2)]
        );
        assert_eq!(vals("WIXDR,P,100930,P,BARO"), [(Key::Pressure, 1009.3)]);
    }

    #[test]
    fn invalid_flags_and_empty_fields_give_no_value() {
        for s in [
            "GPRMC,063002.00,V,,,,,,,040127,,,N",
            "GPVTG,,T,,M,,N,,K,N",
            "GPVTG,73.5,T,,M,12.4,N,23.0,K,N",
            "WIMWV,040.0,R,23.1,N,V",
            "WIMWV,040.0,T,23.1,N,A", // theoretical wind: not what is felt on deck
            "VDVBW,11.9,0.1,V,,,V",
            "HEHDT,,T",
            "GPZDA,,,,,,",
            "IIXDR,A,,D,ROLL",
            "IIXDR,A,3.0,D,RUDDER",
            "GPGGA,1,2,3",
            "PASHR,1,2,3",
        ] {
            assert!(matches!(dec(s), Ok(Line::Unused(_))), "{s}: {:?}", dec(s));
        }
        assert!(matches!(
            decode(encode("AIVDM,1,1,,A,xx,0").replace('$', "!").as_bytes(), &ShipCfg::default()),
            Ok(Line::Unused(_))
        ));
    }

    #[test]
    fn implausible_or_malformed_values_are_rejected() {
        for s in [
            "HEHDT,361.0,T",
            "HEHDT,73.2,M",
            "HEHDT,nan,T",
            "HEHDT,inf,T",
            "HEHDT,1e2,T",
            "GPZDA,250000.00,04,01,2027,00,00",
            "GPZDA,063002.00,31,02,2027,00,00",
            "GPZDA,063002.00,04,01,1980,00,00",
            "IIXDR,A,95.0,D,ROLL",
            "IIXDR,A,0.05,R,ROLL", // radians
            "WIMDA,29.80,I,10.093,B,27.4,C",
        ] {
            assert!(dec(s).is_err(), "{s}: {:?}", dec(s));
        }
        let c = ShipCfg::default();
        for l in
            [&b"$HEHDT,073.2,T*1B"[..], b"HEHDT,073.2,T*2B", b"$HEHDT,073.2,T", b"$*00", b"", b"$HEHDT,07$3.2,T*00", b"\\s:x"]
        {
            assert!(decode(l, &c).is_err(), "{:?}", String::from_utf8_lossy(l));
        }
    }

    #[test]
    fn iec_61162_450_framing() {
        let s = format!("UdPbC\0\\s:HE0001,n:12*1A\\{}", encode("HEHDT,073.2,T"));
        assert_eq!(
            decode(strip_datagram(s.as_bytes()), &ShipCfg::default()),
            Ok(Line::Values("HEHDT".into(), vec![(Key::Heading, 73.2)]))
        );
    }

    #[test]
    fn lines_across_reads_and_endless_garbage() {
        let (mut l, mut got) = (Lines::default(), vec![]);
        for part in [&b"$A"[..], b"B\r\n$C", b"D\n\r\n"] {
            l.push(part, |x| got.push(x.trim_ascii().to_vec()));
        }
        l.push(&[b'x'; 5000], |x| got.push(x.to_vec()));
        l.push(b"tail\n$E\n", |x| got.push(x.to_vec()));
        assert_eq!(got, [b"$AB".to_vec(), b"$CD".to_vec(), b"$E".to_vec()]);
    }
}
