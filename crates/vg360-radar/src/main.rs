//! `vg360-radar` — see `docs/user-guide/radar.md`.
use std::io::Write;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use vg360_radar::config::Config;
use vg360_radar::fuse::RoomTracker;
use vg360_radar::readers::{start, Bytes};
use vg360_radar::tlv::{Frame, Parser};
use vg360_radar::{calib, capture, sim};

const USAGE: &str = "usage: vg360-radar record --config radar.toml --out DIR [--seconds N]    (one DIR/<radar>.cap per radar)
       vg360-radar calibrate --config radar.toml --captures DIR              (prints the other radars' poses)
       vg360-radar run --config radar.toml                                  (one JSON line per 100 ms, and per event)
       vg360-radar replay --config radar.toml --captures DIR                (the same, from recordings)
       vg360-radar demo                                                     (the same, SYNTHETIC people)";

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Every radar's recording, by time.
fn load(cfg: &Config, dir: &str) -> Result<Vec<Bytes>, String> {
    let mut all = Vec::new();
    for (i, r) in cfg.radars.iter().enumerate() {
        let path = std::path::Path::new(dir).join(format!("{}.cap", r.name));
        let f = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let recs = capture::read(&mut std::io::BufReader::new(f)).map_err(|e| format!("{}: {e}", path.display()))?;
        all.extend(recs.into_iter().map(|(t, b)| (i, t, b)));
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok(all)
}

struct Out {
    tracker: RoomTracker,
    parsers: Vec<Parser>,
    next: f64,
}
impl Out {
    fn new(cfg: Config) -> Self {
        Out { parsers: cfg.radars.iter().map(|_| Parser::default()).collect(), tracker: RoomTracker::new(cfg), next: 0.0 }
    }
    /// `Err`: nobody reads the output any more.
    fn step(&mut self, t: f64, input: Option<(usize, &[u8])>) -> std::io::Result<()> {
        if let Some((i, b)) = input {
            for f in self.parsers[i].push(b) {
                self.tracker.push(i, t, &f.targets);
            }
        }
        self.tracker.tick(t);
        let mut o = std::io::stdout().lock();
        for e in self.tracker.events() {
            writeln!(o, "{}", serde_json::json!({ "event": e }))?;
        }
        if t >= self.next {
            self.next = t + 0.1;
            writeln!(o, "{}", serde_json::json!({ "room": self.tracker.room() }))?;
        }
        o.flush()
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    if cmd == "demo" {
        return demo();
    }
    if !["record", "calibrate", "run", "replay"].contains(&cmd) {
        return Err(USAGE.into());
    }
    let path = arg(&args, "--config").ok_or(USAGE)?;
    let cfg = Config::load(std::path::Path::new(&path))?;
    match cmd {
        "record" => {
            let dir = arg(&args, "--out").ok_or(USAGE)?;
            let secs: f64 = arg(&args, "--seconds").unwrap_or("120".into()).parse().map_err(|_| "--seconds: a number")?;
            std::fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
            let mut files = Vec::new();
            for r in &cfg.radars {
                let p = std::path::Path::new(&dir).join(format!("{}.cap", r.name));
                files.push(std::fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?);
            }
            let t0 = Instant::now();
            let rx = start(&cfg, move || t0.elapsed().as_secs_f64());
            let (t0, mut got) = (Instant::now(), vec![0usize; files.len()]);
            while t0.elapsed().as_secs_f64() < secs {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok((i, t, b)) => {
                        capture::write(&mut files[i], t, &b).map_err(|e| e.to_string())?;
                        got[i] += b.len();
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err("every radar stopped".into()),
                }
            }
            for (r, n) in cfg.radars.iter().zip(got) {
                eprintln!("{}: {n} bytes{}", r.name, if n == 0 { " — SILENT" } else { "" });
            }
            Ok(())
        }
        "calibrate" => {
            let mut walks = vec![calib::Walk::new(); cfg.radars.len()];
            let mut parsers: Vec<Parser> = cfg.radars.iter().map(|_| Parser::default()).collect();
            for (i, t, b) in load(&cfg, &arg(&args, "--captures").ok_or(USAGE)?)? {
                let frames: Vec<Frame> = parsers[i].push(&b);
                walks[i].extend(frames.iter().filter(|f| f.targets.len() == 1).map(|f| (t, f.targets[0].pos)));
            }
            let a = &cfg.radars[0];
            for (r, w) in cfg.radars.iter().zip(&walks).skip(1) {
                let f = calib::fit(&a.pose, &walks[0], &r.pose, w).map_err(|e| format!("{}: {e}", r.name))?;
                eprintln!("{}: paths agree to {:.2} m over {} moments, delay {:+.2} s", r.name, f.rms_m, f.pairs, f.delay_s);
                if f.pose.mirror_x != a.pose.mirror_x {
                    eprintln!("  left and right are swapped relative to {:?}: one of the two boards is upside down. Walk to a known corner to see which, and set mirror_x on that one.", a.name);
                }
                println!(
                    "# {}\npose = {{ x = {:.2}, y = {:.2}, height = {:.2}, yaw_deg = {:.1}, tilt_deg = {:.1}, mirror_x = {} }}",
                    r.name, f.pose.x, f.pose.y, f.pose.height, f.pose.yaw_deg, f.pose.tilt_deg, f.pose.mirror_x
                );
            }
            Ok(())
        }
        "run" => {
            let t0 = Instant::now();
            let rx = start(&cfg, move || t0.elapsed().as_secs_f64());
            let mut out = Out::new(cfg);
            loop {
                let r = match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok((i, t, b)) => out.step(t, Some((i, &b))),
                    Err(mpsc::RecvTimeoutError::Timeout) => out.step(t0.elapsed().as_secs_f64(), None),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the radar readers stopped".into()),
                };
                if r.is_err() {
                    return Ok(());
                }
            }
        }
        _ => {
            let all = load(&cfg, &arg(&args, "--captures").ok_or(USAGE)?)?;
            let mut out = Out::new(cfg);
            for (i, t, b) in all {
                if out.step(t, Some((i, &b))).is_err() {
                    break;
                }
            }
            Ok(())
        }
    }
}

fn demo() -> Result<(), String> {
    eprintln!("SYNTHETIC people and radars");
    let cfg = sim::room();
    let mut rng = sim::Rng(7);
    let people: Vec<sim::Walker> = (0..3).map(|i| sim::Walker::random(&mut rng, 1.0 + 4.0 * i as f64, 4)).collect();
    let mut radars: Vec<sim::SimRadar> = cfg.radars.iter().map(|r| sim::SimRadar::new(r, people.len())).collect();
    let mut out = Out::new(cfg);
    for k in 0..1200 {
        let t = f64::from(k) * 0.05;
        let now: Vec<_> = people.iter().map(|p| p.at(t)).collect();
        let i = (k % 2) as usize;
        let b = radars[i].frame(t, &now, &mut rng);
        if out.step(t, Some((i, &b))).is_err() {
            break;
        }
    }
    Ok(())
}
