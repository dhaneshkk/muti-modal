//! SYNTHETIC people and radars, for tests and `vg360-radar demo`. It models range and bearing noise, people
//! hiding behind each other, two close people reported as one (and
//! coming apart with their target ids swapped), dropped detections and new target ids after a gap. It does not model reflections off metal, dust, fans or tools: it says nothing about a real site.
use crate::config::{Config, Door, Radar, Tuning};
use crate::geom::Pose;
use crate::tlv::{encode, Frame, Target};

pub struct Rng(pub u64);
impl Rng {
    pub fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        (-2.0 * (1.0 - self.unit()).ln()).sqrt() * (std::f64::consts::TAU * self.unit()).cos()
    }
}

/// An 8 x 6 m room, door in the middle of the south wall, radars in opposite corners.
pub fn room() -> Config {
    let radar = |name: &str, x, y, yaw_deg| Radar {
        name: name.into(),
        data_port: String::new(),
        command_port: String::new(),
        cfg_file: String::new(),
        max_range_m: 10.0,
        half_fov_deg: 60.0,
        pose: Pose { x, y, height: 2.3, yaw_deg, tilt_deg: 30.0, mirror_x: false },
    };
    Config {
        width: 8.0,
        depth: 6.0,
        doors: vec![Door { name: "door".into(), x: 4.0, y: 0.0, radius: 1.0, camera: None, doorway: vec![] }],
        radars: vec![radar("sw", 0.1, 0.1, 37.0), radar("ne", 7.9, 5.9, -143.0)],
        tuning: Tuning::default(),
    }
}

/// A person walks through `points` (time, x, y) in straight lines and exists from the first to the last.
pub struct Walker(pub Vec<(f64, f64, f64)>);
impl Walker {
    pub fn at(&self, t: f64) -> Option<[f64; 2]> {
        self.0.windows(2).find(|w| (w[0].0..=w[1].0).contains(&t)).map(|w| {
            let k = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
            [w[0].1 + k * (w[1].1 - w[0].1), w[0].2 + k * (w[1].2 - w[0].2)]
        })
    }
    /// In through the door at `t0`, `n` random places with pauses, and out again.
    pub fn random(r: &mut Rng, t0: f64, n: usize) -> Walker {
        let mut p = vec![(t0, 4.0, 0.0)];
        let go = |p: &mut Vec<(f64, f64, f64)>, x: f64, y: f64, r: &mut Rng| {
            let (t, a, b) = *p.last().expect("starts at the door");
            let t = t + (x - a).hypot(y - b).max(0.2) / (0.7 + 0.7 * r.unit());
            p.push((t, x, y));
        };
        for _ in 0..n {
            let (x, y) = (0.6 + 6.8 * r.unit(), 1.2 + 4.2 * r.unit());
            go(&mut p, x, y, r);
            p.push((p[p.len() - 1].0 + 0.5 + 4.0 * r.unit(), x, y));
        }
        go(&mut p, 4.0, 0.0, r);
        Walker(p)
    }
}

/// One radar's view, as the bytes its data port would send.
pub struct SimRadar {
    pub pose: Pose,
    half_fov: f64,
    max_range: f64,
    number: u32,
    next_tid: u32,
    ids: Vec<Option<(u32, f64)>>,
    /// pairs now reported as one target
    joined: std::collections::BTreeSet<(usize, usize)>,
}

impl SimRadar {
    pub fn new(r: &Radar, people: usize) -> Self {
        SimRadar {
            pose: r.pose,
            half_fov: r.half_fov_deg.to_radians(),
            max_range: r.max_range_m,
            number: 0,
            next_tid: 0,
            ids: vec![None; people],
            joined: Default::default(),
        }
    }
    pub fn frame(&mut self, t: f64, people: &[Option<[f64; 2]>], rng: &mut Rng) -> Vec<u8> {
        let rb: Vec<Option<(f64, f64)>> = people.iter().map(|p| p.map(|p| self.pose.range_bearing(p))).collect();
        let mut hits: Vec<(usize, [f64; 2])> = Vec::new();
        for (i, me) in rb.iter().enumerate() {
            let Some((d, b)) = *me else { continue };
            let hidden = rb.iter().flatten().any(|(e, c)| e + 0.4 < d && (c - b).abs() * d < 0.35);
            if d > self.max_range || d < 0.3 || b.abs() > self.half_fov || rng.unit() < if hidden { 0.9 } else { 0.05 } {
                continue;
            }
            let (d, b) = (d + 0.08 * rng.normal(), b + 2.5f64.to_radians() * rng.normal());
            let (s, c) = (b + self.pose.yaw_deg.to_radians()).sin_cos();
            hits.push((i, [self.pose.x + d * c, self.pose.y + d * s]));
        }
        // two people closer than half a metre come out as one target, and part again in either order
        for i in 0..people.len() {
            for j in i + 1..people.len() {
                let near = matches!((people[i], people[j]), (Some(a), Some(b)) if (a[0] - b[0]).hypot(a[1] - b[1]) < 0.5);
                if near {
                    self.joined.insert((i, j));
                } else if self.joined.remove(&(i, j)) && rng.unit() < 0.5 {
                    self.ids.swap(i, j);
                }
            }
        }
        let mut out: Vec<(usize, [f64; 2])> = Vec::new();
        for (i, p) in hits {
            match out.iter_mut().find(|(j, _)| {
                let (a, b) = (people[*j].expect("seen"), people[i].expect("seen"));
                (a[0] - b[0]).hypot(a[1] - b[1]) < 0.5
            }) {
                Some((_, q)) => *q = [(q[0] + p[0]) / 2.0, (q[1] + p[1]) / 2.0],
                None => out.push((i, p)),
            }
        }
        let targets = out
            .into_iter()
            .map(|(i, p)| {
                let tid = match self.ids[i] {
                    Some((id, last)) if t - last < 1.0 => id,
                    _ => {
                        self.next_tid += 1;
                        self.next_tid % 250
                    }
                };
                self.ids[i] = Some((tid, t));
                Target { tid, pos: self.pose.sensor(p, 1.1), vel: [0.0; 3] }
            })
            .collect();
        self.number += 1;
        encode(&Frame { number: self.number, targets })
    }
}
