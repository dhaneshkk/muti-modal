//! Radar tracks to people: one constant-velocity Kalman filter per person, fed by every radar.
//!
//! Each radar frame is matched to the current people as a whole (minimum total distance, one target per
//! person), so two targets in one frame are always two people. The other way round, two tracks that sit on
//! top of each other and that no radar ever reported side by side are one person seen by two radars.
use crate::config::{Config, Tuning};
use crate::tlv::Target;
use nalgebra::{Matrix2, Matrix2x4, Matrix4, Vector2, Vector4};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// a radar sees the person now
    Active,
    /// a working radar covers the last position and sees nobody there: check on this person
    Missing,
    /// no working radar covers the last position
    Unseen,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Person {
    pub id: u32,
    /// set by [`RoomTracker::confirm_identity`]; trust it only while `id_certain`
    pub name: Option<String>,
    pub id_certain: bool,
    pub status: Status,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    /// seconds since a radar last saw the person
    pub age_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Room {
    pub t: f64,
    /// false while no radar works: the list is only what was last known
    pub valid: bool,
    pub radars_down: Vec<String>,
    /// everyone who came in and was not seen leaving, whatever their status
    pub occupancy: usize,
    pub people: Vec<Person>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    Entered,
    /// first seen away from every door: an entry was missed, or a reflection
    AppearedInside,
    Exited,
    Missing,
    Unseen,
    Found,
    /// turned out to be the same person as `other`
    MergedInto {
        other: u32,
    },
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Event {
    pub t: f64,
    pub id: u32,
    pub what: What,
}

struct Track {
    key: u32,
    id: Option<u32>,
    name: Option<String>,
    certain: bool,
    status: Status,
    x: Vector4<f64>,
    p: Matrix4<f64>,
    t: f64,
    seen: f64,
    /// where a radar last saw the person: doors are judged by this, never by a prediction
    last: [f64; 2],
    hits: u32,
    /// the last target id each radar gave this person
    tids: BTreeMap<usize, u32>,
    /// since when this track has sat on another one it was never seen apart from
    overlap: Option<(u32, f64)>,
}

impl Track {
    fn pos(&self) -> [f64; 2] {
        [self.x[0], self.x[1]]
    }
    fn predict(&mut self, t: f64) {
        let dt = (t - self.t).max(0.0);
        if dt == 0.0 {
            return;
        }
        self.t = t;
        // an unseen person is not assumed to keep walking
        if t - self.seen > 0.5 {
            self.x[2] = 0.0;
            self.x[3] = 0.0;
        }
        let mut f = Matrix4::identity();
        f[(0, 2)] = dt;
        f[(1, 3)] = dt;
        self.x = f * self.x;
        // white acceleration, 1.5 m/s^2: people stop and turn abruptly
        let q = 1.5f64.powi(2);
        let (a, b, c) = (q * dt.powi(4) / 4.0, q * dt.powi(3) / 2.0, q * dt * dt);
        #[rustfmt::skip]
        let qm = Matrix4::new(a, 0.0, b, 0.0,  0.0, a, 0.0, b,  b, 0.0, c, 0.0,  0.0, b, 0.0, c);
        self.p = f * self.p * f.transpose() + qm;
    }
    /// Close enough to be this person: within `gate`, or within what the radar's blur at that distance and the
    /// track's own uncertainty allow (99.7 %).
    fn may_be(&self, p: [f64; 2], r: &Matrix2<f64>, gate: f64) -> bool {
        let e = Vector2::new(p[0] - self.x[0], p[1] - self.x[1]);
        let s: Matrix2<f64> = self.p.fixed_view::<2, 2>(0, 0) + r;
        let d = e.norm();
        d <= gate || d <= FAR_GATE_M && s.try_inverse().is_some_and(|i| (e.transpose() * i * e)[0] <= 11.6)
    }
    fn update(&mut self, z: Vector2<f64>, r: Matrix2<f64>) {
        let h = Matrix2x4::<f64>::identity();
        let s: Matrix2<f64> = h * self.p * h.transpose() + r;
        let Some(si) = s.try_inverse() else { return };
        let k = self.p * h.transpose() * si;
        self.x += k * (z - h * self.x);
        let i = Matrix4::identity() - k * h;
        self.p = i * self.p * i.transpose() + k * r * k.transpose();
    }
}

/// No match further than this, however uncertain the track, m.
const FAR_GATE_M: f64 = 1.5;

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub struct RoomTracker {
    cfg: Config,
    tracks: Vec<Track>,
    next_key: u32,
    next_id: u32,
    last_frame: Vec<Option<f64>>,
    /// when one radar last reported this pair of tracks side by side
    apart: BTreeMap<(u32, u32), f64>,
    events: Vec<Event>,
    now: f64,
}

impl RoomTracker {
    /// `cfg` must have passed [`Config::check`].
    pub fn new(cfg: Config) -> Self {
        let n = cfg.radars.len();
        RoomTracker {
            cfg,
            tracks: Vec::new(),
            next_key: 0,
            next_id: 1,
            last_frame: vec![None; n],
            apart: BTreeMap::new(),
            events: Vec::new(),
            now: f64::NEG_INFINITY,
        }
    }

    pub fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// A camera, badge or face match says who `id` is.
    pub fn confirm_identity(&mut self, id: u32, name: &str) -> bool {
        match self.tracks.iter_mut().find(|t| t.id == Some(id)) {
            Some(t) => {
                t.name = Some(name.into());
                t.certain = true;
                true
            }
            None => false,
        }
    }

    fn at_door(&self, p: [f64; 2]) -> bool {
        self.cfg.doors.iter().any(|d| dist([d.x, d.y], p) <= d.radius)
    }
    fn live(&self, radar: usize) -> bool {
        self.last_frame[radar].is_some_and(|t| self.now - t <= self.cfg.tuning.radar_timeout_s)
    }
    fn covered(&self, p: [f64; 2]) -> bool {
        self.cfg.radars.iter().enumerate().any(|(i, r)| {
            let (d, b) = r.pose.range_bearing(p);
            self.live(i) && d <= r.max_range_m && b.abs() <= r.half_fov_deg.to_radians()
        })
    }
    fn event(&mut self, id: Option<u32>, what: What) {
        if let Some(id) = id {
            self.events.push(Event { t: self.now, id, what });
        }
    }

    /// One frame of `radar` (its index in the config), received at `t`. An empty frame counts: the radar
    /// works and sees nobody.
    pub fn push(&mut self, radar: usize, t: f64, targets: &[Target]) {
        if radar >= self.last_frame.len() || !t.is_finite() {
            return;
        }
        self.now = self.now.max(t);
        self.last_frame[radar] = Some(self.now);
        let tn = self.cfg.tuning.clone();
        let pose = self.cfg.radars[radar].pose;
        let (w, d) = (self.cfg.width, self.cfg.depth);
        // reflections often lie behind a wall
        let seen: Vec<(u32, [f64; 2], [f64; 2])> = targets
            .iter()
            .map(|g| (g.tid, pose.point(g.pos), pose.velocity(g.vel)))
            .filter(|(_, p, _)| (-0.3..=w + 0.3).contains(&p[0]) && (-0.3..=d + 0.3).contains(&p[1]))
            .collect();

        let active: Vec<usize> = (0..self.tracks.len()).filter(|i| self.tracks[*i].status == Status::Active).collect();
        for i in &active {
            self.tracks[*i].predict(self.now);
        }
        // staying with the radar's own target id is worth 25 cm; any allowed match beats a new track
        let miss = FAR_GATE_M + 0.5;
        let cost: Vec<Vec<f64>> = seen
            .iter()
            .map(|(tid, p, _)| {
                let r = noise(&tn, &pose, *p);
                let mut row: Vec<f64> = active
                    .iter()
                    .map(|i| {
                        let k = &self.tracks[*i];
                        let e = dist(k.pos(), *p);
                        let known = k.tids.get(&radar) == Some(tid);
                        if !k.may_be(*p, &r, tn.gate_m) {
                            1e6
                        } else {
                            e + if known { 0.0 } else { 0.25 }
                        }
                    })
                    .collect();
                row.extend(std::iter::repeat_n(miss, seen.len()));
                row
            })
            .collect();
        let mut keys = Vec::new();
        for ((tid, p, v), col) in seen.iter().zip(assign(&cost)) {
            let r = noise(&tn, &pose, *p);
            let i = match active.get(col) {
                Some(i) if self.tracks[*i].may_be(*p, &r, tn.gate_m) => *i,
                _ => {
                    self.tracks.push(Track {
                        key: self.next_key,
                        id: None,
                        name: None,
                        certain: true,
                        status: Status::Active,
                        x: Vector4::new(p[0], p[1], v[0].clamp(-3.0, 3.0), v[1].clamp(-3.0, 3.0)),
                        p: Matrix4::from_diagonal(&Vector4::new(0.1, 0.1, 1.0, 1.0)),
                        t: self.now,
                        seen: self.now,
                        last: *p,
                        hits: 0,
                        tids: BTreeMap::new(),
                        overlap: None,
                    });
                    self.next_key += 1;
                    self.tracks.len() - 1
                }
            };
            let k = &mut self.tracks[i];
            k.update(Vector2::new(p[0], p[1]), r);
            k.seen = self.now;
            k.last = k.pos();
            k.hits += 1;
            k.tids.insert(radar, *tid);
            keys.push(k.key);
        }
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                self.apart.insert((*a.min(b), *a.max(b)), self.now);
            }
        }
        self.tick(self.now);
    }

    /// Two tracks one radar reported side by side within the last 2 s are two people.
    fn seen_apart(&self, a: u32, b: u32) -> bool {
        self.apart.get(&(a.min(b), a.max(b))).is_some_and(|t| self.now - t < 2.0)
    }

    /// Advance the clock to `t` without a frame (call it when the radars are quiet).
    pub fn tick(&mut self, t: f64) {
        self.now = self.now.max(t);
        self.merge_doubles();
        self.confirm();
        self.lose();
        // people within arm's reach may have swapped ids
        for i in 0..self.tracks.len() {
            for j in i + 1..self.tracks.len() {
                let (a, b) = (&self.tracks[i], &self.tracks[j]);
                let both = a.id.is_some() && b.id.is_some() && a.status == Status::Active && b.status == Status::Active;
                if both && dist(a.pos(), b.pos()) < self.cfg.tuning.same_person_m {
                    self.tracks[i].certain = false;
                    self.tracks[j].certain = false;
                }
            }
        }
        let now = self.now;
        self.apart.retain(|_, t| now - *t < 2.0);
    }

    fn merge_doubles(&mut self) {
        let near = self.cfg.tuning.same_person_m;
        let mut j = 0;
        while j < self.tracks.len() {
            let b = &self.tracks[j];
            // the newer track of a pair is the double
            let twin = (b.status == Status::Active)
                .then(|| {
                    self.tracks[..j].iter().position(|a| {
                        a.status == Status::Active && dist(a.pos(), b.pos()) < near && !self.seen_apart(a.key, b.key)
                    })
                })
                .flatten();
            let Some(i) = twin else {
                self.tracks[j].overlap = None;
                j += 1;
                continue;
            };
            let key = self.tracks[i].key;
            let since = match self.tracks[j].overlap {
                Some((k, t)) if k == key => t,
                _ => self.now,
            };
            self.tracks[j].overlap = Some((key, since));
            if self.now - since < 1.0 {
                j += 1;
                continue;
            }
            let b = self.tracks.remove(j);
            if b.id.is_some() {
                let other = self.tracks[i].id;
                if let Some(other) = other {
                    self.event(b.id, What::MergedInto { other });
                    self.tracks[i].certain = false;
                } else {
                    self.tracks[i].id = b.id;
                    self.tracks[i].name = b.name;
                    self.tracks[i].certain = b.certain;
                }
            }
            let a = &mut self.tracks[i];
            a.hits += b.hits;
            if b.seen > a.seen {
                (a.x, a.p, a.t, a.seen, a.last) = (b.x, b.p, b.t, b.seen, b.last);
            }
            a.tids.extend(b.tids);
        }
    }

    fn confirm(&mut self) {
        for i in 0..self.tracks.len() {
            let k = &self.tracks[i];
            // a track on top of another waits until it is known to be a second person
            if k.id.is_some() || k.hits < self.cfg.tuning.confirm_hits || k.overlap.is_some() {
                continue;
            }
            let p = k.pos();
            // someone lost nearby comes first; walking speed bounds how far they can have gone
            let lost = |j: &usize| {
                let l = &self.tracks[*j];
                let gap = self.now - l.seen;
                l.id.is_some() && gap > 0.4 && dist(l.last, p) <= (1.0 + 1.5 * gap).min(3.0)
            };
            let found: Vec<usize> = (0..self.tracks.len()).filter(lost).collect();
            let best =
                found.iter().copied().min_by(|a, b| dist(self.tracks[*a].last, p).total_cmp(&dist(self.tracks[*b].last, p)));
            match best {
                Some(j) => {
                    let quick = self.now - self.tracks[j].seen < 1.5;
                    let (id, name) = (self.tracks[j].id.take(), self.tracks[j].name.take());
                    let certain = self.tracks[j].certain && quick && found.len() == 1 && !self.at_door(p);
                    let k = &mut self.tracks[i];
                    (k.id, k.name, k.certain) = (id, name, certain);
                    if self.tracks[j].status != Status::Active {
                        self.event(id, What::Found);
                    }
                }
                None => {
                    self.tracks[i].id = Some(self.next_id);
                    self.next_id += 1;
                    let what = if self.at_door(p) { What::Entered } else { What::AppearedInside };
                    self.event(self.tracks[i].id, what);
                }
            }
        }
        // entries whose id moved to a new track
        let now = self.now;
        self.tracks.retain(|k| k.id.is_some() || now - k.seen <= 0.4);
    }

    fn lose(&mut self) {
        let tn = self.cfg.tuning.clone();
        let mut i = 0;
        while i < self.tracks.len() {
            let k = &self.tracks[i];
            let (id, p, gone, was) = (k.id, k.last, self.now - k.seen, k.status);
            if id.is_none() {
                i += 1;
                continue;
            }
            let covered = self.covered(p);
            let was_active = was == Status::Active;
            match fate(gone > tn.lost_s, gone > tn.expire_s, was_active, covered, self.at_door(p)) {
                Fate::Keep => {
                    i += 1;
                    continue;
                }
                Fate::Exit => {
                    self.tracks.remove(i);
                    self.event(id, What::Exited);
                    continue;
                }
                Fate::Expire => {
                    self.tracks.remove(i);
                    self.event(id, What::Expired);
                    continue;
                }
                Fate::Lost => {}
            }
            let is = if covered { Status::Missing } else { Status::Unseen };
            if is != was {
                let k = &mut self.tracks[i];
                k.status = is;
                k.x[2] = 0.0;
                k.x[3] = 0.0;
                k.x[0] = p[0].clamp(0.0, self.cfg.width);
                k.x[1] = p[1].clamp(0.0, self.cfg.depth);
                self.event(id, if covered { What::Missing } else { What::Unseen });
            }
            i += 1;
        }
    }

    /// The room now. Tracks that are not yet people are left out.
    pub fn room(&self) -> Room {
        let people: Vec<Person> = self
            .tracks
            .iter()
            .filter_map(|k| {
                Some(Person {
                    id: k.id?,
                    name: k.name.clone(),
                    id_certain: k.certain,
                    status: k.status,
                    x: k.x[0],
                    y: k.x[1],
                    vx: k.x[2],
                    vy: k.x[3],
                    age_s: self.now - k.seen,
                })
            })
            .collect();
        let down = |i: &usize| !self.live(*i);
        let radars_down: Vec<String> = (0..self.cfg.radars.len()).filter(down).map(|i| self.cfg.radars[i].name.clone()).collect();
        Room { t: self.now, valid: radars_down.len() < self.cfg.radars.len(), radars_down, occupancy: people.len(), people }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Keep,
    Exit,
    Expire,
    /// stays on the list, missing or unseen
    Lost,
}

/// What happens to a person no radar reported just now. Mirrored in `proofs/RadarMerge.lean`: nobody is
/// removed while no working radar covers their last position, and before `expired` only through a door.
pub fn fate(lost: bool, expired: bool, was_active: bool, covered: bool, at_door: bool) -> Fate {
    if !lost {
        Fate::Keep
    } else if was_active && covered && at_door {
        Fate::Exit
    } else if expired && covered {
        Fate::Expire
    } else {
        Fate::Lost
    }
}

/// A radar is sharp in range and blurred in bearing, more so far away.
fn noise(t: &Tuning, pose: &crate::geom::Pose, p: [f64; 2]) -> Matrix2<f64> {
    let (d, b) = pose.range_bearing(p);
    let (s, c) = (b + pose.yaw_deg.to_radians()).sin_cos();
    let rot = Matrix2::new(c, -s, s, c);
    let lateral = (d * t.sigma_bearing_deg.to_radians()).max(0.05);
    rot * Matrix2::new(t.sigma_range_m.powi(2), 0.0, 0.0, lateral * lateral) * rot.transpose()
}

/// Minimum-cost assignment of every row to its own column (rows <= columns), the Hungarian algorithm.
pub fn assign(cost: &[Vec<f64>]) -> Vec<usize> {
    let n = cost.len();
    let m = cost.first().map_or(0, Vec::len);
    debug_assert!(n <= m);
    let (mut u, mut v) = (vec![0.0; n + 1], vec![0.0; m + 1]);
    let mut row = vec![0usize; m + 1];
    let mut way = vec![0usize; m + 1];
    for i in 1..=n {
        row[0] = i;
        let mut j0 = 0;
        let mut min = vec![f64::INFINITY; m + 1];
        let mut used = vec![false; m + 1];
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (row[j0], f64::INFINITY, 0);
            for j in 1..=m {
                if used[j] {
                    continue;
                }
                let c = cost[i0 - 1][j - 1] - u[i0] - v[j];
                if c < min[j] {
                    (min[j], way[j]) = (c, j0);
                }
                if min[j] < delta {
                    (delta, j1) = (min[j], j);
                }
            }
            for j in 0..=m {
                if used[j] {
                    u[row[j]] += delta;
                    v[j] -= delta;
                } else {
                    min[j] -= delta;
                }
            }
            j0 = j1;
            if row[j0] == 0 {
                break;
            }
        }
        while j0 != 0 {
            row[j0] = row[way[j0]];
            j0 = way[j0];
        }
    }
    let mut out = vec![0; n];
    for j in 1..=m {
        if row[j] > 0 {
            out[row[j] - 1] = j - 1;
        }
    }
    out
}
