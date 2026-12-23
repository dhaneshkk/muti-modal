//! SYNTHETIC: people walk along a corridor, tap a badge, go through the door, move about inside and leave. A
//! simulated corridor camera (tracks, not pictures) and two simulated radars feed the room service. This tests
//! the linking under the simulator's assumptions; it is not site accuracy.
use vg360_radar::config::Config;
use vg360_radar::door::{entry, Entry};
use vg360_radar::fuse::Status;
use vg360_radar::service::{Check, RoomService, View};
use vg360_radar::sim::{room, Rng, SimRadar, Walker};
use vg360_radar::tlv::Parser;

/// Camera pixels: 100 per metre, the door wall at y = 400. It sees 0.35 m past the door.
fn config() -> Config {
    let mut c = room();
    c.doors[0].camera = Some("CAM-DOOR".into());
    c.doors[0].doorway = vec![[340.0, 340.0], [460.0, 340.0], [460.0, 460.0], [340.0, 460.0]];
    c.check().unwrap();
    c
}

struct Person {
    walk: Walker,
    badge: Option<f64>,
}

/// From one end of the corridor, in, `n` places inside, out and away.
fn visitor(r: &mut Rng, t0: f64, n: usize, taps: bool) -> Person {
    let inside = Walker::random(r, t0, n).0;
    let side = |r: &mut Rng| if r.unit() < 0.5 { 0.5 } else { 7.5 };
    let (a, b) = (side(r), side(r));
    let mut p = vec![(t0 - 4.5, a, -2.0), (t0 - 1.5, 4.0, -1.2)];
    p.extend(&inside);
    let end = inside.last().unwrap().0;
    p.extend([(end + 1.2, 4.0, -1.2), (end + 4.2, b, -2.0)]);
    Person { walk: Walker(p), badge: taps.then_some(t0 - 1.0) }
}

struct Camera {
    ids: Vec<Option<(u32, f64)>>,
    next: u32,
}
impl Camera {
    fn frame(&mut self, t: f64, at: &[Option<[f64; 2]>], r: &mut Rng) -> Vec<(String, [f64; 4])> {
        let mut out = Vec::new();
        for (i, p) in at.iter().enumerate() {
            let Some(p) = p.filter(|p| p[1] < 0.0 || p[1] < 0.35 && (p[0] - 4.0).abs() < 0.5) else { continue };
            // the camera stands in the corridor: someone nearer and in line hides the person behind
            let hidden = at.iter().flatten().any(|q| q[1] < p[1] - 0.2 && (q[0] - p[0]).abs() < 0.25);
            if r.unit() < if hidden { 0.8 } else { 0.04 } {
                continue;
            }
            let id = match self.ids[i] {
                Some((id, last)) if t - last < 1.0 => id,
                _ => {
                    self.next += 1;
                    self.next
                }
            };
            self.ids[i] = Some((id, t));
            let j = |r: &mut Rng| 10.0 * (r.unit() - 0.5);
            let (x, y) = (100.0 * p[0] + j(r), 400.0 + 100.0 * p[1] + j(r));
            out.push((format!("P{id}"), [x - 25.0, y - 170.0, x + 25.0, y]));
        }
        out
    }
}

/// `camera(t)`: Some(false) the camera reports it cannot be trusted, None no frames at all.
fn play(
    people: &[Person],
    secs: f64,
    seed: u64,
    camera: impl Fn(f64) -> Option<bool>,
    mut each: impl FnMut(f64, &[Option<[f64; 2]>], &View),
) -> RoomService {
    let cfg = config();
    let mut rng = Rng(seed ^ 0xABCD);
    let mut radars: Vec<SimRadar> = cfg.radars.iter().map(|r| SimRadar::new(r, people.len())).collect();
    let mut parsers: Vec<Parser> = radars.iter().map(|_| Parser::default()).collect();
    let mut cam = Camera { ids: vec![None; people.len()], next: 0 };
    let mut s = RoomService::new("R1", cfg);
    for k in 0..(secs * 20.0) as usize {
        let t = k as f64 * 0.05;
        let at: Vec<_> = people.iter().map(|p| p.walk.at(t)).collect();
        for (i, p) in people.iter().enumerate() {
            if p.badge.is_some_and(|b| (b..b + 0.05).contains(&t)) {
                s.badge("door", t, &format!("worker {i}")).unwrap();
            }
        }
        // walls: the radars see only the room
        let indoors: Vec<_> = at.iter().map(|p| p.filter(|p| p[1] > -0.1)).collect();
        for f in parsers[k % 2].push(&radars[k % 2].frame(t, &indoors, &mut rng)) {
            s.radar_frame(k % 2, t, &f.targets);
        }
        if k % 4 == 0 {
            match camera(t) {
                Some(true) => s.camera_frame("CAM-DOOR", t, Some(&cam.frame(t, &at, &mut rng))),
                Some(false) => s.camera_frame("CAM-DOOR", t, None),
                None => {}
            }
        }
        s.tick(t);
        if k % 10 == 0 {
            each(t, &at, &s.view());
        }
    }
    s
}

fn always(_: f64) -> Option<bool> {
    Some(true)
}

#[derive(Default)]
struct Names {
    right: f64,
    wrong: f64,
    /// a person followed by the radars whose name is not shown, or shown as doubtful
    open: f64,
    /// ... but known to be one of two people, rightly
    one_of_two: f64,
    /// ... and the true name ruled out
    excluded: f64,
    pairs: f64,
}
impl Names {
    fn add(&mut self, at: &[Option<[f64; 2]>], v: &View) {
        for p in v.room.people.iter().filter(|p| p.status == Status::Active) {
            let near = |q: &[f64; 2]| (q[0] - p.x).hypot(q[1] - p.y);
            let Some((i, _)) = at
                .iter()
                .enumerate()
                .filter_map(|(i, q)| Some((i, near(q.as_ref()?))))
                .filter(|q| q.1 < 0.6)
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            self.pairs += at.len() as f64;
            let me = format!("worker {i}");
            match &p.name {
                Some(n) if *n == me => self.right += 1.0,
                Some(_) => self.wrong += 1.0,
                None => {
                    self.open += 1.0;
                    if p.maybe.contains(&me) && !p.maybe_other && p.maybe.len() <= 2 {
                        self.one_of_two += 1.0;
                    }
                    self.excluded += f64::from(u8::from(!p.maybe.contains(&me) && !p.maybe_other));
                }
            }
        }
    }
    /// Over (person, name) pairs: is this person shown under this name with certainty?
    fn mcc(&self) -> f64 {
        let (tp, fp, f) = (self.right, self.wrong, self.wrong + self.open);
        let tn = self.pairs - tp - fp - f;
        (tp * tn - fp * f) / ((tp + fp) * (tp + f) * (tn + fp) * (tn + f)).sqrt().max(1e-9)
    }
}

#[test]
fn names_follow_people_inside_and_are_hardly_ever_wrong() {
    for (workers, gap, label) in [
        (1, 20.0, "alone"),
        (2, 20.0, "one at a time"),
        (3, 20.0, "one at a time"),
        (5, 20.0, "one at a time"),
        (5, 6.0, "every 6 s"),
        (5, 2.0, "every 2 s"),
    ] {
        let mut n = Names::default();
        for seed in 0..40 {
            let mut r = Rng(seed);
            let people: Vec<Person> = (0..workers)
                .map(|i| {
                    let taps = r.unit() > 0.05;
                    let t0 = 6.0 + gap * i as f64 * (0.7 + 0.6 * r.unit());
                    visitor(&mut r, t0, 5, taps)
                })
                .collect();
            play(&people, 120.0, seed, always, |_, at, v| n.add(at, v));
        }
        let all = n.right + n.wrong + n.open;
        println!(
            "SYNTHETIC {workers} workers, {label:13}: named right {:.1} %, one of two {:.1} %, less {:.1} %, wrong {:.2} %, MCC {:.3}",
            100.0 * n.right / all, 100.0 * n.one_of_two / all, 100.0 * (n.open - n.one_of_two - n.excluded) / all,
            100.0 * (n.wrong + n.excluded) / all, n.mcc()
        );
        assert!((n.wrong + n.excluded) / all < 0.01, "{label}");
    }
}

#[test]
fn one_visitor_is_named_and_leaves() {
    let mut wrong = 0;
    for seed in 0..40 {
        let mut r = Rng(100 + seed);
        let p = visitor(&mut r, 6.0, 4, true);
        let (into, out) = (6.0, p.walk.0[p.walk.0.len() - 3].0);
        let mut named = false;
        let s = play(&[p], out + 15.0, seed, always, |t, _, v| {
            if t > into + 8.0 && t < out - 1.0 {
                named |= v.room.people.iter().any(|p| p.name.as_deref() == Some("worker 0"));
            }
        });
        let v = s.view();
        if !named || v.room.occupancy != 0 || !v.checks.is_empty() {
            println!("  seed {seed}: named {named}, left inside {}, checks {:?}", v.room.occupancy, v.checks);
            wrong += 1;
        }
    }
    // the simulated detectors miss at random: a clean visit may fail now and then, and must then say so
    println!("SYNTHETIC single visits not perfectly clean: {wrong} of 40");
    assert!(wrong <= 4);
}

#[test]
fn two_together_get_no_names_but_both_candidates() {
    for seed in 0..20 {
        let mut r = Rng(200 + seed);
        let people = [visitor(&mut r, 6.0, 5, true), visitor(&mut r, 7.2, 5, true)];
        play(&people, 24.0, seed, always, |_, _, v| {
            assert!(v.room.people.iter().all(|p| p.name.is_none()), "seed {seed}");
            if v.came_in.len() == 2 {
                assert!(v.came_in.values().all(|c| c.track.is_none()));
            }
        });
    }
}

#[test]
fn a_tailgater_costs_the_badge_holder_the_name() {
    let mut told = 0;
    for seed in 0..20 {
        let mut r = Rng(300 + seed);
        let people = [visitor(&mut r, 6.0, 5, true), visitor(&mut r, 7.5, 5, false)];
        let s = play(&people, 24.0, seed, always, |_, _, v| {
            assert!(v.room.people.iter().all(|p| p.name.is_none()), "seed {seed}");
        });
        told += usize::from(s.view().checks.iter().any(|c| matches!(c, Check::MorePeopleThanBadges { badges: 1, .. })));
    }
    assert!(told >= 19, "{told} of 20");
}

#[test]
fn no_names_from_a_camera_that_was_not_watching() {
    for (seed, cam) in [(1, None), (2, Some(false))] {
        let mut r = Rng(400);
        // blind from 2 s before the entry until after it
        let p = visitor(&mut r, 6.0, 5, true);
        let s = play(
            &[p],
            22.0,
            seed,
            |t| if (4.0..7.5).contains(&t) { cam } else { Some(true) },
            |_, _, v| {
                assert!(v.room.people.iter().all(|p| p.name.is_none()));
            },
        );
        let v = s.view();
        assert_eq!(v.room.occupancy, 1);
        let p = &v.room.people[0];
        assert!(p.maybe == ["worker 0"] && p.maybe_other, "{p:?}");
    }
}

#[test]
fn collapsing_at_the_door_is_not_a_quiet_exit() {
    // walks in, comes back to half a metre inside the door and drops out of the radars' sight there
    let walk =
        Walker(vec![(1.5, 0.5, -2.0), (4.5, 4.0, -1.2), (6.0, 4.0, 0.0), (10.0, 5.0, 3.0), (20.0, 5.0, 3.0), (23.0, 4.0, 0.6)]);
    let s = play(&[Person { walk, badge: Some(5.0) }], 40.0, 9, always, |_, _, _| {});
    let v = s.view();
    assert!(
        matches!(v.checks[..], [Check::ExitNotOnCamera { ref people, camera_worked: true, .. }] if people[..] == [1]),
        "{:?}",
        v.checks
    );
}

#[test]
fn people_set_names_and_clear_the_list() {
    // vanishes in the middle of the room
    let walk = Walker(vec![(1.5, 0.5, -2.0), (4.5, 4.0, -1.2), (6.0, 4.0, 0.0), (10.0, 5.0, 3.0), (20.0, 5.0, 3.0)]);
    let mut s = play(&[Person { walk, badge: None }], 40.0, 9, always, |_, _, _| {});
    assert_eq!(s.view().room.people[0].status, Status::Missing);
    assert!(s.set_name(1, "ana") && !s.set_name(2, "ana"));
    assert!(s.remove(1) && !s.remove(1));
    s.tick(41.0);
    assert_eq!(s.view().room.occupancy, 0);
    assert!(s.badge("no such door", 41.0, "x").is_err() && s.badge("door", 41.0, "  ").is_err());
}

/// `entry` against `proofs/RadarMerge.lean`.
#[test]
fn entry_matches_the_proof() {
    for w in [false, true] {
        for c in 0..4 {
            for r in 0..4 {
                for b in 0..4 {
                    let want = match (w, c, r, b) {
                        (true, 1, 1, 1) => Entry::Named,
                        (true, 1, 1, _) => Entry::Seen,
                        _ => Entry::Unsure,
                    };
                    assert_eq!(entry(w, c, r, b), want);
                }
            }
        }
    }
}

/// Two enter together with two badges; someone then confirms one of them.
#[test]
fn confirming_one_of_two_names_the_other() {
    let mut done = 0;
    for seed in 0..20 {
        let mut r = Rng(200 + seed);
        let people = [visitor(&mut r, 6.0, 5, true), visitor(&mut r, 7.2, 5, true)];
        let mut s = play(&people, 18.0, seed, always, |_, _, _| {});
        let ps = s.view().room.people;
        if ps.len() == 2 && ps.iter().all(|p| p.maybe.len() == 2 && !p.maybe_other) {
            s.set_name(ps[0].id, "worker 1");
            assert_eq!(s.view().room.people[1].name.as_deref(), Some("worker 0"));
            done += 1;
        }
    }
    println!("SYNTHETIC pairs with exactly two candidates each: {done} of 20");
    assert!(done >= 10);
}
