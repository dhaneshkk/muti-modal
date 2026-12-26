//! Simulated ship sensors over UDP, for demos and bench tests:
//!
//!     cargo run -p vg360-nmea --bin nmea-sim -- 127.0.0.1:10110 [--damage 0.03] [--no-wind 20:32]
//!
//! `--damage` corrupts that share of the sentences; `--no-wind A:B` unplugs the anemometer from A to B seconds
//! into every minute.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vg360_nmea::sim::{damage, sentences, Rng};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1));
    let to = args.first().filter(|a| a.contains(':')).ok_or("usage: nmea-sim HOST:PORT [--damage SHARE] [--no-wind FROM:TO]")?;
    let bad: f64 = opt("--damage").map_or(Ok(0.0), |v| v.parse()).map_err(|_| "--damage: a share such as 0.03")?;
    let gap = match opt("--no-wind") {
        Some(v) => v.split_once(':').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).ok_or("--no-wind FROM:TO")?,
        None => (0u64, 0u64),
    };
    let s = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    eprintln!("SIMULATED ship data to {to}");
    let (start, mut r) = (Instant::now(), Rng(7));
    let mut tick = 0u64;
    loop {
        std::thread::sleep((start + Duration::from_millis(tick * 100)).saturating_duration_since(Instant::now()));
        let utc = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let sec = tick / 10 % 60;
        for line in sentences(tick, utc, !(gap.0..gap.1).contains(&sec)) {
            let bytes = if r.chance(bad) { damage(&line, 1, &mut r) } else { line.into_bytes() };
            // the receiver may not be up yet
            let _ = s.send_to(&bytes, to.as_str());
        }
        tick += 1;
    }
}
