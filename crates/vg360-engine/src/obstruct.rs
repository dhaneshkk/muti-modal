//! Blocked exits and kit (plan B2): a `keep-clear` zone (an exit, a safety shower, an extinguisher, a muster
//! path) is **obstructed** when something that is not a person has changed it against the camera guard's
//! reference view, and stayed for `hold_s`.
//!
//! * **Sample.** Each frame, every keep-clear zone is compared with the guard's reference (through the guard's
//!   homography, after matching the zone's brightness and contrast to the reference). Pixels under a person box
//!   (with a margin) are left out. The share of changed pixels gives a [`Sample`]: `Blocked` at or above
//!   `on_frac`, `Clear` at or below `off_frac`, and `Unknown` when people cover most of the zone, the guard
//!   cannot vouch for the view, or the share is between the two thresholds while the zone is clear.
//! * **Debounce.** [`step`] is the state machine `proofs/Obstruct.lean` models: `Unknown` changes nothing; the
//!   zone is raised only after `hold` ms of `Blocked` samples with no `Clear` among them; it is raised once and
//!   released only after `release` ms of `Clear` samples. So a person passing through (their own pixels left
//!   out, any brief change shorter than `hold`) never raises.
//! * The rule OBSTRUCT (`rules/obstruct.json`, high, enters in shadow) sees each obstructed zone as an
//!   `obstruction` object in that zone.
use serde::{Deserialize, Serialize};

/// Thresholds (`[obstruct]` in site.toml).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ObstructCfg {
    /// share of the zone's visible pixels that must differ from the reference to count as blocked
    pub on_frac: f64,
    /// at or below this share the zone counts as clear (hysteresis)
    pub off_frac: f64,
    /// grey-level difference (0-255) that counts a pixel as changed, after brightness matching
    pub pixel_diff: u8,
    /// seconds of blocked samples before the zone is raised
    pub hold_s: f64,
    /// seconds of clear samples before a raised zone is released
    pub release_s: f64,
    /// a sample is Unknown when person boxes cover more than this share of the zone
    pub max_person_cover: f64,
    /// person boxes grow by this share of their size before their pixels are left out
    pub person_margin: f64,
    /// a gap between frames longer than this counts as this much (a stalled stream is not blocked time)
    pub max_dt_s: f64,
}

impl Default for ObstructCfg {
    fn default() -> Self {
        ObstructCfg {
            on_frac: 0.25,
            off_frac: 0.10,
            pixel_diff: 30,
            hold_s: 30.0,
            release_s: 10.0,
            max_person_cover: 0.5,
            person_margin: 0.15,
            max_dt_s: 2.0,
        }
    }
}

impl ObstructCfg {
    pub fn check(&self) -> Result<(), String> {
        let ok = |x: f64, lo: f64, hi: f64| x.is_finite() && x >= lo && x <= hi;
        if !(ok(self.off_frac, 0.0, 1.0) && ok(self.on_frac, 0.0, 1.0) && self.off_frac < self.on_frac) {
            return Err("[obstruct] needs 0 <= off_frac < on_frac <= 1".into());
        }
        if !(ok(self.hold_s, 1.0, 3600.0) && ok(self.release_s, 0.0, 3600.0) && ok(self.max_dt_s, 0.1, 60.0)) {
            return Err("[obstruct] hold_s 1 to 3600, release_s 0 to 3600, max_dt_s 0.1 to 60".into());
        }
        if !(ok(self.max_person_cover, 0.0, 1.0) && ok(self.person_margin, 0.0, 1.0)) {
            return Err("[obstruct] max_person_cover and person_margin: 0 to 1".into());
        }
        Ok(())
    }
}

/// One frame's verdict on one zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Sample {
    Blocked,
    Clear,
    Unknown,
}

/// The debounce state (times in ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Phase {
    Clear,
    /// blocked samples seen for `acc` ms, no clear sample since
    Suspect {
        acc: u64,
    },
    /// raised
    Obstructed,
    /// raised, clear samples seen for `acc` ms, no blocked sample since
    Clearing {
        acc: u64,
    },
}

/// What a step emits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Edge {
    Raise,
    Release,
}

/// The debounce state machine (`proofs/Obstruct.lean`, `step`): `dt` ms since the zone's previous sample.
pub fn step(p: Phase, s: Sample, dt: u64, hold: u64, release: u64) -> (Phase, Option<Edge>) {
    match (p, s) {
        (_, Sample::Unknown) => (p, None),
        (Phase::Clear, Sample::Clear) => (Phase::Clear, None),
        (Phase::Clear, Sample::Blocked) => {
            if dt >= hold {
                (Phase::Obstructed, Some(Edge::Raise))
            } else {
                (Phase::Suspect { acc: dt }, None)
            }
        }
        (Phase::Suspect { .. }, Sample::Clear) => (Phase::Clear, None),
        (Phase::Suspect { acc }, Sample::Blocked) => {
            let a = acc.saturating_add(dt);
            if a >= hold {
                (Phase::Obstructed, Some(Edge::Raise))
            } else {
                (Phase::Suspect { acc: a }, None)
            }
        }
        (Phase::Obstructed, Sample::Blocked) => (Phase::Obstructed, None),
        (Phase::Obstructed, Sample::Clear) => {
            if dt >= release {
                (Phase::Clear, Some(Edge::Release))
            } else {
                (Phase::Clearing { acc: dt }, None)
            }
        }
        (Phase::Clearing { .. }, Sample::Blocked) => (Phase::Obstructed, None),
        (Phase::Clearing { acc }, Sample::Clear) => {
            let a = acc.saturating_add(dt);
            if a >= release {
                (Phase::Clear, Some(Edge::Release))
            } else {
                (Phase::Clearing { acc: a }, None)
            }
        }
    }
}

impl Phase {
    /// Raised now (an `obstruction` object goes to the rules).
    pub fn raised(self) -> bool {
        matches!(self, Phase::Obstructed | Phase::Clearing { .. })
    }
}

/// The measurement behind a sample.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Measure {
    /// share of the zone's visible pixels changed against the reference
    pub changed: f64,
    /// share of the zone covered by person boxes
    pub person_cover: f64,
    /// zone pixels measured
    pub pixels: usize,
}

/// Classify a measurement: hysteresis depends on whether the zone is already suspect or raised.
pub fn classify(m: &Measure, phase: Phase, view_ok: bool, cfg: &ObstructCfg) -> Sample {
    if !view_ok || m.pixels < 50 || m.person_cover > cfg.max_person_cover {
        return Sample::Unknown;
    }
    let armed = !matches!(phase, Phase::Clear);
    if m.changed >= cfg.on_frac || (armed && m.changed > cfg.off_frac) {
        Sample::Blocked
    } else if m.changed <= cfg.off_frac {
        Sample::Clear
    } else {
        Sample::Unknown
    }
}

/// Point in polygon (even-odd), polygon in pixels.
fn inside(poly: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[(i + n - 1) % n];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            c = !c;
        }
    }
    c
}

/// Measure a zone (`poly` in current-frame pixels) on grey images: `cur` the frame, `reference` the guard's
/// reference, `to_ref` maps a current pixel into the reference. `persons`: boxes in the current frame.
#[allow(clippy::too_many_arguments)]
pub fn measure(
    cur: (&[u8], usize, usize),
    reference: (&[u8], usize, usize),
    to_ref: &dyn Fn(f64, f64) -> (f64, f64),
    poly: &[(f64, f64)],
    persons: &[[i64; 4]],
    cfg: &ObstructCfg,
) -> Measure {
    let (cd, cw, ch) = cur;
    let (rd, rw, rh) = reference;
    let (bx0, bx1) =
        (poly.iter().map(|p| p.0).fold(f64::INFINITY, f64::min), poly.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max));
    let (by0, by1) =
        (poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min), poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max));
    // the ring around the zone (a quarter of its size each side) sets the lighting change: an object inside the
    // zone cannot disturb it, so a pallet covering half the exit is not normalised away
    let (mx, my) = (((bx1 - bx0) * 0.25).max(8.0), ((by1 - by0) * 0.25).max(8.0));
    let x0 = (bx0 - mx).floor().max(0.0) as usize;
    let x1 = ((bx1 + mx).ceil().max(0.0) as usize).min(cw);
    let y0 = (by0 - my).floor().max(0.0) as usize;
    let y1 = ((by1 + my).ceil().max(0.0) as usize).min(ch);
    let grown: Vec<[f64; 4]> = persons
        .iter()
        .map(|b| {
            let (mx, my) = ((b[2] - b[0]) as f64 * cfg.person_margin, (b[3] - b[1]) as f64 * cfg.person_margin);
            [b[0] as f64 - mx, b[1] as f64 - my, b[2] as f64 + mx, b[3] as f64 + my]
        })
        .collect();
    // every second pixel each way: enough for a zone, a quarter of the work
    let (mut zone, mut ring): (Vec<(f64, f64)>, Vec<(f64, f64)>) = (Vec::new(), Vec::new());
    let (mut total, mut covered) = (0usize, 0usize);
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
            let in_zone = inside(poly, fx, fy);
            let person = grown.iter().any(|g| fx >= g[0] && fx <= g[2] && fy >= g[1] && fy <= g[3]);
            if in_zone {
                total += 1;
                covered += usize::from(person);
            }
            if person {
                continue;
            }
            let (rx, ry) = to_ref(fx, fy);
            if rx < 0.0 || ry < 0.0 || rx >= rw as f64 || ry >= rh as f64 {
                continue;
            }
            let pair = (f64::from(cd[y * cw + x]), f64::from(rd[ry as usize * rw + rx as usize]));
            if in_zone {
                zone.push(pair);
            } else {
                ring.push(pair);
            }
        }
    }
    let n = zone.len();
    let person_cover = if total == 0 { 0.0 } else { covered as f64 / total as f64 };
    if n == 0 {
        return Measure { changed: 0.0, person_cover, pixels: 0 };
    }
    // lighting: current -> reference as gain and offset from the ring (none when the ring is too small)
    let (gain, mc, mr) = if ring.len() >= 50 {
        let k = ring.len() as f64;
        let (mc, mr) = (ring.iter().map(|p| p.0).sum::<f64>() / k, ring.iter().map(|p| p.1).sum::<f64>() / k);
        let sc = (ring.iter().map(|p| (p.0 - mc).powi(2)).sum::<f64>() / k).sqrt();
        let sr = (ring.iter().map(|p| (p.1 - mr).powi(2)).sum::<f64>() / k).sqrt();
        // a flat ring keeps the gain at 1 (scaling noise up would invent change)
        let gain = if sc > 4.0 && sr > 4.0 { (sr / sc).clamp(0.5, 2.0) } else { 1.0 };
        (gain, mc, mr)
    } else {
        (1.0, 0.0, 0.0)
    };
    let thr = f64::from(cfg.pixel_diff);
    let changed = zone.iter().filter(|(c, r)| ((c - mc) * gain + mr - r).abs() > thr).count();
    Measure { changed: changed as f64 / n as f64, person_cover, pixels: n }
}

/// One zone's watch.
#[derive(Clone, Debug, Serialize)]
pub struct Watch {
    pub phase: Phase,
    pub last_t: Option<f64>,
    pub last: Option<Measure>,
    pub sample: Option<Sample>,
    /// when the current obstruction was raised
    pub since: Option<f64>,
}

impl Default for Watch {
    fn default() -> Self {
        Watch { phase: Phase::Clear, last_t: None, last: None, sample: None, since: None }
    }
}

impl Watch {
    /// Feed one measurement taken at `t` (seconds). Returns the edge, if any.
    pub fn feed(&mut self, m: Measure, view_ok: bool, t: f64, cfg: &ObstructCfg) -> Option<Edge> {
        let dt_s = self.last_t.map_or(0.0, |l| (t - l).clamp(0.0, cfg.max_dt_s));
        self.last_t = Some(t);
        let s = classify(&m, self.phase, view_ok, cfg);
        let (p, e) =
            step(self.phase, s, (dt_s * 1000.0).round() as u64, (cfg.hold_s * 1000.0) as u64, (cfg.release_s * 1000.0) as u64);
        self.phase = p;
        self.last = Some(m);
        self.sample = Some(s);
        match e {
            Some(Edge::Raise) => self.since = Some(t),
            Some(Edge::Release) => self.since = None,
            None => {}
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: u64 = 30_000;
    const R: u64 = 10_000;

    fn run(xs: &[(Sample, u64)]) -> (Phase, Vec<Edge>) {
        let mut p = Phase::Clear;
        let mut out = vec![];
        for &(s, dt) in xs {
            let (q, e) = step(p, s, dt, H, R);
            p = q;
            out.extend(e);
        }
        (p, out)
    }

    #[test]
    fn a_person_passing_through_never_raises() {
        use Sample::*;
        // a person crosses the exit in 4 s: Unknown while they cover it, a short Blocked flicker at the edges
        let pass: Vec<(Sample, u64)> = [(Clear, 200), (Blocked, 200), (Unknown, 200)].into_iter().cycle().take(60).collect();
        // repeated all day, with clear frames between people
        let day: Vec<(Sample, u64)> = (0..500).flat_map(|_| pass.iter().copied().chain([(Clear, 200)])).collect();
        assert_eq!(run(&day).1, vec![]);
    }

    #[test]
    fn a_pallet_left_in_the_exit_raises_once_and_releases() {
        use Sample::*;
        let mut xs: Vec<(Sample, u64)> = vec![(Blocked, 200); 149]; // 29.8 s
        assert_eq!(run(&xs).1, vec![]);
        xs.push((Blocked, 200)); // 30 s
        assert_eq!(run(&xs).1, vec![Edge::Raise]);
        // people walk past it (Unknown) and it stays: no second raise
        xs.extend([(Unknown, 200); 50]);
        xs.extend([(Blocked, 200); 500]);
        assert_eq!(run(&xs).1, vec![Edge::Raise]);
        // removed: 10 s of clear frames release it
        xs.extend([(Clear, 200); 50]);
        let (p, e) = run(&xs);
        assert_eq!((p, e), (Phase::Clear, vec![Edge::Raise, Edge::Release]));
    }

    #[test]
    fn unknown_changes_nothing_and_clear_resets_suspicion() {
        for p in [Phase::Clear, Phase::Suspect { acc: 5 }, Phase::Obstructed, Phase::Clearing { acc: 7 }] {
            assert_eq!(step(p, Sample::Unknown, 9_999, H, R), (p, None));
        }
        assert_eq!(step(Phase::Suspect { acc: H - 1 }, Sample::Clear, 1, H, R), (Phase::Clear, None));
        assert_eq!(step(Phase::Clearing { acc: R - 1 }, Sample::Blocked, 1, H, R), (Phase::Obstructed, None));
    }

    #[test]
    fn exhaustive_against_the_lean_model() {
        // the Lean `step` restated over naturals; every state, sample and dt on a grid agrees
        fn lean(p: Phase, s: Sample, dt: u64, h: u64, r: u64) -> (Phase, Option<Edge>) {
            use Phase as P;
            match s {
                Sample::Unknown => (p, None),
                Sample::Blocked => match p {
                    P::Clear if h <= dt => (P::Obstructed, Some(Edge::Raise)),
                    P::Clear => (P::Suspect { acc: dt }, None),
                    P::Suspect { acc } if h <= acc + dt => (P::Obstructed, Some(Edge::Raise)),
                    P::Suspect { acc } => (P::Suspect { acc: acc + dt }, None),
                    P::Obstructed | P::Clearing { .. } => (P::Obstructed, None),
                },
                Sample::Clear => match p {
                    P::Clear | P::Suspect { .. } => (P::Clear, None),
                    P::Obstructed if r <= dt => (P::Clear, Some(Edge::Release)),
                    P::Obstructed => (P::Clearing { acc: dt }, None),
                    P::Clearing { acc } if r <= acc + dt => (P::Clear, Some(Edge::Release)),
                    P::Clearing { acc } => (P::Clearing { acc: acc + dt }, None),
                },
            }
        }
        let mut n = 0;
        for h in [1, 5, 9] {
            for r in [0, 1, 4] {
                for a in 0..10 {
                    for p in [Phase::Clear, Phase::Suspect { acc: a }, Phase::Obstructed, Phase::Clearing { acc: a }] {
                        for s in [Sample::Blocked, Sample::Clear, Sample::Unknown] {
                            for dt in 0..12 {
                                assert_eq!(step(p, s, dt, h, r), lean(p, s, dt, h, r), "{p:?} {s:?} {dt} {h} {r}");
                                n += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(n > 10_000);
    }

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    #[test]
    fn measuring_change_people_and_light() {
        let (w, h) = (160usize, 120usize);
        // a textured floor
        let reference: Vec<u8> = (0..w * h).map(|i| (60 + (i % 7) * 10 + (i / w % 5) * 6) as u8).collect();
        let id = |x: f64, y: f64| (x, y);
        let cfg = ObstructCfg::default();
        let zone = square(40.0, 30.0, 120.0, 90.0);
        // unchanged
        let m = measure((&reference, w, h), (&reference, w, h), &id, &zone, &[], &cfg);
        assert!(m.changed < 0.01 && m.pixels > 500);
        // the lights dim by a third: brightness matching keeps it clear
        let dim: Vec<u8> = reference.iter().map(|&v| (f64::from(v) * 0.66) as u8).collect();
        assert!(measure((&dim, w, h), (&reference, w, h), &id, &zone, &[], &cfg).changed < cfg.off_frac);
        // a box covering the left half of the zone: blocked
        let mut boxed = reference.clone();
        for y in 30..90 {
            for x in 40..80 {
                boxed[y * w + x] = 230;
            }
        }
        let b = measure((&boxed, w, h), (&reference, w, h), &id, &zone, &[], &cfg);
        assert!(b.changed > cfg.on_frac, "{b:?}");
        // a mid-grey pallet over 80 % of the zone: the ring, not the zone, sets the lighting, so it is not
        // normalised away
        let mut pallet = reference.clone();
        for y in 32..88 {
            for x in 42..114 {
                pallet[y * w + x] = 140;
            }
        }
        let pm = measure((&pallet, w, h), (&reference, w, h), &id, &zone, &[], &cfg);
        // (some floor pixels are close to its grey, so about half the zone reads as changed)
        assert!(pm.changed > 2.0 * cfg.on_frac, "{pm:?}");
        // and the same pallet with the lights dimmed by a third
        let pallet_dim: Vec<u8> = pallet.iter().map(|&v| (f64::from(v) * 0.66) as u8).collect();
        assert!(measure((&pallet_dim, w, h), (&reference, w, h), &id, &zone, &[], &cfg).changed > 2.0 * cfg.on_frac);
        assert_eq!(classify(&b, Phase::Clear, true, &cfg), Sample::Blocked);
        // the same change under a person box is left out, and a person covering most of the zone is Unknown
        let p = measure((&boxed, w, h), (&reference, w, h), &id, &zone, &[[40, 30, 80, 90]], &cfg);
        assert!(p.changed < cfg.off_frac, "{p:?}");
        let big = measure((&boxed, w, h), (&reference, w, h), &id, &zone, &[[35, 20, 125, 100]], &cfg);
        assert_eq!(classify(&big, Phase::Clear, true, &cfg), Sample::Unknown);
        // the guard cannot vouch for the view: Unknown
        assert_eq!(classify(&b, Phase::Clear, false, &cfg), Sample::Unknown);
        // hysteresis: between the thresholds a clear zone stays undecided, a suspect one stays blocked
        let mid = Measure { changed: 0.18, person_cover: 0.0, pixels: 1000 };
        assert_eq!(classify(&mid, Phase::Clear, true, &cfg), Sample::Unknown);
        assert_eq!(classify(&mid, Phase::Suspect { acc: 1 }, true, &cfg), Sample::Blocked);
    }
}
