//! SYNTHETIC: simulated people and radars (`sim`), through the real byte parser. These tests check the logic
//! and compare one radar with two under the simulator's assumptions; they are not site accuracy.
use vg360_radar::calib;
use vg360_radar::config::Config;
use vg360_radar::fuse::{assign, fate, Event, Fate, Room, RoomTracker, Status, What};
use vg360_radar::geom::Pose;
use vg360_radar::sim::{room, Rng, SimRadar, Walker};
use vg360_radar::tlv::Parser;

struct Step {
    truth: Vec<Option<[f64; 2]>>,
    room: Room,
}

/// 10 Hz per radar, offset by half a period. `on(radar, t)`: whether that radar works.
fn play(cfg: &Config, people: &[Walker], secs: f64, seed: u64, on: impl Fn(usize, f64) -> bool) -> (Vec<Step>, Vec<Event>) {
    let mut rng = Rng(seed);
    let mut radars: Vec<SimRadar> = cfg.radars.iter().map(|r| SimRadar::new(r, people.len())).collect();
    let mut parsers: Vec<Parser> = radars.iter().map(|_| Parser::default()).collect();
    let mut tr = RoomTracker::new(cfg.clone());
    let (mut steps, mut events) = (Vec::new(), Vec::new());
    for k in 0..(secs * 20.0) as usize {
        let t = k as f64 * 0.05;
        let truth: Vec<_> = people.iter().map(|p| p.at(t)).collect();
        let i = k % 2;
        if i < radars.len() && on(i, t) {
            let bytes = radars[i].frame(t, &truth, &mut rng);
            for f in parsers[i].push(&bytes) {
                tr.push(i, t, &f.targets);
            }
        }
        tr.tick(t);
        events.extend(tr.events());
        if k % 4 == 3 {
            steps.push(Step { truth, room: tr.room() });
        }
    }
    (steps, events)
}

#[derive(Default, Debug)]
struct Score {
    tp: f64,
    fp: f64,
    fn_: f64,
    tn: f64,
    switches: usize,
    /// id changes while the track still claimed to be certain
    silent: usize,
    count_ok: usize,
    count_low: usize,
    steps: usize,
}
impl Score {
    /// People matched to active tracks within 0.6 m; MCC over the 1 m floor cells (occupied or not).
    fn add(&mut self, cfg: &Config, steps: &[Step]) {
        let mut id_of: Vec<Option<u32>> = vec![None; steps[0].truth.len()];
        for s in steps {
            let ps: Vec<_> = s.room.people.iter().filter(|p| p.status == Status::Active).collect();
            let who: Vec<usize> = (0..s.truth.len()).filter(|i| s.truth[*i].is_some()).collect();
            let mut m = 0.0;
            if !who.is_empty() {
                let cost: Vec<Vec<f64>> = who
                    .iter()
                    .map(|i| {
                        let q = s.truth[*i].unwrap();
                        ps.iter()
                            .map(|p| {
                                let d = (p.x - q[0]).hypot(p.y - q[1]);
                                if d < 0.6 {
                                    d
                                } else {
                                    1e6
                                }
                            })
                            .chain(std::iter::repeat_n(1.0, who.len()))
                            .collect()
                    })
                    .collect();
                for (r, c) in assign(&cost).into_iter().enumerate() {
                    if c < ps.len() && cost[r][c] < 0.6 {
                        m += 1.0;
                        let last = &mut id_of[who[r]];
                        if last.is_some_and(|l| l != ps[c].id) {
                            self.switches += 1;
                            self.silent += usize::from(ps[c].id_certain);
                        }
                        *last = Some(ps[c].id);
                    }
                }
            }
            self.tp += m;
            self.fn_ += who.len() as f64 - m;
            self.fp += ps.len() as f64 - m;
            self.tn += cfg.width * cfg.depth - (who.len() as f64 + ps.len() as f64 - m);
            self.count_ok += usize::from(s.room.occupancy == who.len());
            self.count_low += usize::from(s.room.occupancy < who.len());
            self.steps += 1;
        }
    }
    fn mcc(&self) -> f64 {
        let (tp, fp, f, tn) = (self.tp, self.fp, self.fn_, self.tn);
        (tp * tn - fp * f) / ((tp + fp) * (tp + f) * (tn + fp) * (tn + f)).sqrt().max(1e-9)
    }
}

fn only(cfg: &Config, i: usize) -> Config {
    Config { radars: vec![cfg.radars[i].clone()], ..cfg.clone() }
}

#[test]
fn two_radars_beat_either_alone() {
    let cfg = room();
    let mut res = Vec::new();
    for n in [1usize, 3, 5, 8] {
        let mut sc = [Score::default(), Score::default(), Score::default()];
        for seed in 0..20u64 {
            let mut rng = Rng(1000 * n as u64 + seed);
            let people: Vec<Walker> = (0..n).map(|i| Walker::random(&mut rng, 1.0 + 2.5 * i as f64, 6)).collect();
            for (k, c) in [only(&cfg, 0), only(&cfg, 1), cfg.clone()].iter().enumerate() {
                sc[k].add(c, &play(c, &people, 60.0, seed, |_, _| true).0);
            }
        }
        for (k, name) in ["sw only", "ne only", "both"].iter().enumerate() {
            let s = &sc[k];
            println!("SYNTHETIC {n} people, {name:8}: MCC {:.3}  recall {:.3}  precision {:.3}  id changes {:4} ({} unflagged)  count right {:.0} %, too low {:.1} %",
                s.mcc(), s.tp / (s.tp + s.fn_), s.tp / (s.tp + s.fp), s.switches, s.silent, 100.0 * s.count_ok as f64 / s.steps as f64, 100.0 * s.count_low as f64 / s.steps as f64);
        }
        res.push(sc);
    }
    for sc in &res {
        assert!(sc[2].mcc() > 0.9 || sc[2].mcc() > sc[0].mcc().max(sc[1].mcc()));
    }
    // 1, 3 and 5 people
    for (sc, floor) in res.iter().zip([0.95, 0.9, 0.85]) {
        assert!(sc[2].mcc() >= floor, "{:?}", sc[2]);
        assert!(sc[2].silent <= sc[0].silent.min(sc[1].silent));
    }
}

#[test]
fn one_person_is_one_person_in_and_out() {
    for seed in 0..50 {
        let mut rng = Rng(seed);
        let w = Walker::random(&mut rng, 1.0, 4);
        let end = w.0.last().unwrap().0;
        let (steps, ev) = play(&room(), &[w], end + 4.0, seed, |_, _| true);
        assert!(steps.iter().all(|s| s.room.occupancy <= 1), "seed {seed}: doubled {ev:?}");
        assert_eq!(ev.first().map(|e| e.what), Some(What::Entered), "seed {seed}");
        assert_eq!(ev.last().map(|e| (e.id, e.what)), Some((1, What::Exited)), "seed {seed}: {ev:?}");
        assert_eq!(steps.last().unwrap().room.occupancy, 0);
    }
}

#[test]
fn a_radar_dropping_out_keeps_the_ids() {
    // both in place for the whole outage, 2.5 m apart
    let a = Walker(vec![(1.0, 4.0, 0.0), (5.0, 3.0, 3.0), (30.0, 3.0, 3.2), (34.0, 4.0, 0.0)]);
    let b = Walker(vec![(2.0, 4.0, 0.0), (7.0, 5.5, 4.0), (32.0, 5.5, 3.8), (37.0, 4.0, 0.0)]);
    for dead in [0, 1] {
        for seed in 0..20 {
            let people = [Walker(a.0.clone()), Walker(b.0.clone())];
            let (steps, ev) = play(&room(), &people, 29.0, seed, |i, t| i != dead || !(12.0..22.0).contains(&t));
            let ids = |t: f64| -> Vec<u32> { steps[(t * 5.0) as usize].room.people.iter().map(|p| p.id).collect() };
            assert_eq!(ids(11.0), ids(28.0), "seed {seed}: {ev:?}");
            let mid = &steps[(17.0 * 5.0) as usize].room;
            assert!(mid.valid && mid.radars_down.len() == 1);
            assert_eq!(mid.occupancy, 2, "dead {dead} seed {seed}: {ev:?}");
        }
    }
}

#[test]
fn no_radar_means_unseen_not_empty() {
    let w = Walker(vec![(1.0, 4.0, 0.0), (4.0, 3.0, 3.0), (60.0, 3.0, 3.0)]);
    let (steps, ev) = play(&room(), &[w], 25.0, 3, |_, t| t < 10.0);
    let last = &steps.last().unwrap().room;
    assert!(!last.valid);
    assert_eq!((last.occupancy, last.people[0].status), (1, Status::Unseen));
    assert!(!ev.iter().any(|e| matches!(e.what, What::Missing | What::Exited)), "{ev:?}");
}

#[test]
fn vanishing_inside_is_missing_not_gone() {
    // still for so long that the radars lose them: they stop reporting at t = 12
    let w = Walker(vec![(1.0, 4.0, 0.0), (4.0, 2.0, 4.0), (12.0, 2.0, 4.0)]);
    let (steps, ev) = play(&room(), &[w], 40.0, 5, |_, _| true);
    let last = &steps.last().unwrap().room;
    assert_eq!((last.occupancy, last.people[0].status), (1, Status::Missing));
    assert_eq!(ev.last().map(|e| e.what), Some(What::Missing));
}

#[test]
fn crossing_paths_mark_the_ids_uncertain() {
    let a = Walker(vec![(1.0, 4.0, 0.0), (5.0, 1.5, 3.0), (10.0, 1.5, 3.0), (16.0, 6.5, 3.0), (40.0, 6.5, 3.0)]);
    let b = Walker(vec![(1.8, 4.0, 0.0), (6.0, 6.5, 3.0), (10.0, 6.5, 3.0), (16.0, 1.5, 3.0), (40.0, 1.5, 3.0)]);
    for seed in 0..20 {
        let (steps, ev) = play(&room(), &[Walker(a.0.clone()), Walker(b.0.clone())], 25.0, seed, |_, _| true);
        let last = &steps.last().unwrap().room;
        assert_eq!(last.occupancy, 2, "seed {seed}: {ev:?}");
        assert!(last.people.iter().all(|p| !p.id_certain), "seed {seed}: {last:?}");
    }
}

#[test]
fn a_name_holds_until_it_is_in_doubt() {
    let mut cfg = room();
    cfg.radars.truncate(1);
    let mut tr = RoomTracker::new(cfg.clone());
    let p = cfg.radars[0].pose;
    let see = |tr: &mut RoomTracker, t: f64, at: &[[f64; 2]]| {
        let ts: Vec<_> = at
            .iter()
            .enumerate()
            .map(|(i, q)| vg360_radar::tlv::Target { tid: i as u32, pos: p.sensor(*q, 1.1), vel: [0.0; 3] })
            .collect();
        tr.push(0, t, &ts);
    };
    for k in 0..10 {
        see(&mut tr, f64::from(k) * 0.1, &[[4.0, 0.5], [2.0, 3.0]]);
    }
    assert!(tr.confirm_identity(1, "badge 17") && !tr.confirm_identity(9, "nobody"));
    assert!(tr.room().people[0].id_certain);
    // the second person comes within arm's reach
    for k in 10..60 {
        let s = f64::from(k - 10) / 50.0;
        see(&mut tr, f64::from(k) * 0.1, &[[4.0, 0.5], [2.0 + 1.8 * s, 3.0 - 2.5 * s]]);
    }
    let r = tr.room();
    assert_eq!(r.occupancy, 2);
    assert!(r.people.iter().all(|p| p.name.is_none() && p.maybe == ["badge 17"] && p.maybe_other && !p.id_certain));
    // someone looks: the one is badge 17, so the other is not
    assert!(tr.confirm_identity(2, "badge 17"));
    let r = tr.room();
    assert_eq!((r.people[1].name.as_deref(), &r.people[0].maybe[..]), (Some("badge 17"), &[][..]));
}

fn walk(cfg: &Config, seed: u64, delay: f64, w: &Walker, mirror: bool) -> [calib::Walk; 2] {
    let mut rng = Rng(seed);
    let mut radars: Vec<SimRadar> = cfg.radars.iter().map(|r| SimRadar::new(r, 1)).collect();
    radars[1].pose.mirror_x = mirror;
    let mut out = [calib::Walk::new(), calib::Walk::new()];
    for k in 0..2400usize {
        let t = k as f64 * 0.05;
        let i = k % 2;
        for f in Parser::default().push(&radars[i].frame(t, &[w.at(t)], &mut rng)) {
            if f.targets.len() == 1 {
                // one radar in fifty follows a reflection
                let mut p = f.targets[0].pos;
                if rng.unit() < 0.02 {
                    p[1] += 2.0;
                }
                out[i].push((t + if i == 1 { delay } else { 0.0 }, p));
            }
        }
    }
    out
}

fn loop_walk() -> Walker {
    let c = [(1.5, 1.5), (6.5, 1.5), (6.5, 4.5), (1.5, 4.5)];
    Walker((0..26).map(|i| (i as f64 * 5.0, c[i % 4].0, c[i % 4].1)).collect())
}

#[test]
fn walking_a_loop_calibrates_the_second_radar() {
    let cfg = room();
    let truth = cfg.radars[1].pose;
    let unknown = Pose { x: 0.0, y: 0.0, yaw_deg: 0.0, ..truth };
    let (mut worst_m, mut worst_deg) = (0.0f64, 0.0f64);
    for seed in 0..20 {
        for mirror in [false, true] {
            let [a, b] = walk(&cfg, seed, 0.12, &loop_walk(), mirror);
            let f = calib::fit(&cfg.radars[0].pose, &a, &unknown, &b).unwrap();
            assert_eq!(f.pose.mirror_x, mirror);
            // what matters is where it puts people, over the whole floor
            for q in [[0.5, 0.5], [7.5, 0.5], [0.5, 5.5], [7.5, 5.5], [4.0, 3.0]] {
                let flat = |p: Pose| Pose { mirror_x: false, ..p };
                let e = flat(f.pose).point(truth.sensor(q, 1.1));
                worst_m = worst_m.max((e[0] - q[0]).hypot(e[1] - q[1]));
            }
            let d = (f.pose.yaw_deg - truth.yaw_deg).rem_euclid(360.0);
            worst_deg = worst_deg.max(d.min(360.0 - d));
            assert!((f.delay_s + 0.12).abs() < 0.2, "{f:?}");
        }
    }
    println!("SYNTHETIC calibration, worst of 40: people misplaced by at most {worst_m:.2} m, yaw {worst_deg:.1} deg");
    assert!(worst_m < 0.3 && worst_deg < 2.5, "{worst_m} m, {worst_deg} deg");
}

#[test]
fn bad_calibration_walks_are_refused() {
    let cfg = room();
    let (a, b) = (cfg.radars[0].pose, cfg.radars[1].pose);
    let line = Walker((0..26).map(|i| (i as f64 * 5.0, if i % 2 == 0 { 1.5 } else { 6.5 }, 3.0)).collect());
    let [wa, wb] = walk(&cfg, 1, 0.0, &line, false);
    assert!(calib::fit(&a, &wa, &b, &wb).unwrap_err().contains("straight line"));
    let [wa, _] = walk(&cfg, 1, 0.0, &loop_walk(), false);
    assert!(calib::fit(&a, &wa, &b, &wa[..50].to_vec()).unwrap_err().contains("fewer than"));
    // two different people: B's path is A's an unrelated walk
    let other = Walker::random(&mut Rng(4), 0.0, 40);
    let [_, wb] = walk(&cfg, 1, 0.0, &other, false);
    assert!(calib::fit(&a, &wa, &b, &wb).unwrap_err().contains("disagree"));
}

#[test]
fn assignment_is_optimal() {
    let mut r = Rng(1);
    for _ in 0..500 {
        let (n, m) = (1 + (r.unit() * 4.0) as usize, 5);
        let c: Vec<Vec<f64>> = (0..n).map(|_| (0..m).map(|_| r.unit()).collect()).collect();
        fn best(c: &[Vec<f64>], used: u32) -> f64 {
            let Some((row, rest)) = c.split_first() else { return 0.0 };
            (0..row.len())
                .filter(|j| used >> j & 1 == 0)
                .map(|j| row[j] + best(rest, used | 1 << j))
                .fold(f64::INFINITY, f64::min)
        }
        let a = assign(&c);
        let got: f64 = a.iter().enumerate().map(|(i, j)| c[i][*j]).sum();
        assert!((got - best(&c, 0)).abs() < 1e-9);
    }
}

#[test]
fn the_example_config_parses() {
    let c = Config::parse(include_str!("../radar.example.toml")).unwrap();
    assert_eq!(c.radars.len(), 2);
    let no_door = Config { doors: vec![], ..c };
    assert!(no_door.check().unwrap_err().contains("door"));
}

/// `fate` against the definition in proofs/RadarMerge.lean, on all 32 inputs.
#[test]
fn fate_matches_the_proof() {
    for k in 0..32u8 {
        let b = |i: u8| k >> i & 1 == 1;
        let (l, e, w, c, d) = (b(0), b(1), b(2), b(3), b(4));
        let want = match (l, w && c && d, e && c) {
            (false, _, _) => Fate::Keep,
            (_, true, _) => Fate::Exit,
            (_, _, true) => Fate::Expire,
            _ => Fate::Lost,
        };
        assert_eq!(fate(l, e, w, c, d), want);
    }
}

/// The command-line tool on recorded captures: calibrate with an unknown second pose, then replay with it.
#[test]
fn calibrate_and_replay_from_captures() {
    let dir = std::env::temp_dir().join(format!("vg360-radar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = room();
    let mut rng = Rng(11);
    for (i, r) in cfg.radars.iter().enumerate() {
        let mut radar = SimRadar::new(r, 1);
        let mut f = std::fs::File::create(dir.join(format!("{}.cap", r.name))).unwrap();
        for k in 0..1200 {
            let t = f64::from(k) * 0.1 + 0.05 * i as f64;
            vg360_radar::capture::write(&mut f, t, &radar.frame(t, &[loop_walk().at(t)], &mut rng)).unwrap();
        }
    }
    let run = |cmd: &str, cfg: &Config| -> String {
        let path = dir.join("radar.toml");
        std::fs::write(&path, toml::to_string(cfg).unwrap()).unwrap();
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_vg360-radar"))
            .args([cmd, "--config", path.to_str().unwrap(), "--captures", dir.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let mut unknown = cfg.clone();
    unknown.radars[1].pose = Pose { x: 4.0, y: 3.0, yaw_deg: 0.0, ..cfg.radars[1].pose };
    #[derive(serde::Deserialize)]
    struct Printed {
        pose: Pose,
    }
    let got: Printed = toml::from_str(&run("calibrate", &unknown)).unwrap();
    unknown.radars[1].pose = got.pose;
    let out = run("replay", &unknown);
    let rooms: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let most = rooms.iter().filter_map(|v| v["room"]["occupancy"].as_u64()).max();
    assert_eq!(most, Some(1), "one walker, one person");
    std::fs::remove_dir_all(&dir).unwrap();
}
