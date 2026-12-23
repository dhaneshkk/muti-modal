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
    /// set only while nobody else is possible
    pub name: Option<String>,
    /// who it may be, when that is more than one person
    pub maybe: Vec<String>,
    /// it may also be somebody unnamed
    pub maybe_other: bool,
    /// false once this id may have been swapped with another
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

/// Who a track may be: one of `names`, or, if `other`, somebody else. The person is always among them as long
/// as the names given were right (`proofs/RadarMerge.lean`, `mix_sound` and `rule_out_sound`).
#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub names: std::collections::BTreeSet<String>,
    pub other: bool,
}

impl Who {
    fn unknown() -> Self {
        Who { names: Default::default(), other: true }
    }
    fn is(name: &str) -> Self {
        Who { names: [name.to_string()].into(), other: false }
    }
    /// After a possible swap each of the two may be either.
    fn mix(&self, o: &Who) -> Who {
        Who { names: self.names.union(&o.names).cloned().collect(), other: self.other || o.other }
    }
    fn sure(&self) -> Option<&String> {
        self.names.first().filter(|_| self.names.len() == 1 && !self.other)
    }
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
    /// taken off the list by a person ([`RoomTracker::remove`])
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Event {
    pub t: f64,
    pub id: u32,
    pub what: What,
    /// when and where it happened: first seen for an entry, last seen for an exit or a loss
    pub at: f64,
    pub x: f64,
    pub y: f64,
}

struct Track {
    key: u32,
    id: Option<u32>,
    who: Who,
    certain: bool,
    status: Status,
    x: Vector4<f64>,
    p: Matrix4<f64>,
    t: f64,
    born: ([f64; 2], f64),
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

    /// A camera, badge or face match says who `id` is. Nobody else can then be that person, which may settle
    /// who the others are.
    pub fn confirm_identity(&mut self, id: u32, name: &str) -> bool {
        let Some(i) = self.tracks.iter().position(|t| t.id == Some(id)) else { return false };
        self.tracks[i].who = Who::is(name);
        self.tracks[i].certain = true;
        let mut settled = vec![(i, name.to_string())];
        while let Some((i, name)) = settled.pop() {
            for (j, k) in self.tracks.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                if k.who.names.remove(&name) {
                    if k.who.names.is_empty() {
                        // contradicts what was believed: this one is somebody else
                        k.who.other = true;
                    } else if let Some(n) = k.who.sure() {
                        settled.push((j, n.clone()));
                    }
                }
            }
        }
        true
    }

    /// `id` may by now be one of `names`, or anybody.
    pub fn doubt(&mut self, id: u32, names: &[String]) {
        if let Some(k) = self.tracks.iter_mut().find(|t| t.id == Some(id)) {
            k.who.names.extend(names.iter().cloned());
            k.who.other = true;
            k.certain = false;
        }
    }

    /// `id` is one of `names` (a group whose order is not known), or also somebody else if `other`. Ignored if
    /// the id is no longer the one that came in.
    pub fn suggest(&mut self, id: u32, names: &[String], other: bool) {
        if let Some(k) = self.tracks.iter_mut().find(|t| t.id == Some(id)) {
            k.who = Who { names: names.iter().cloned().collect(), other: other || !k.certain || names.is_empty() };
        }
    }

    fn at_door(&self, p: [f64; 2]) -> bool {
        self.door(p).is_some()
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
    fn event(&mut self, id: Option<u32>, what: What, ([x, y], at): ([f64; 2], f64)) {
        if let Some(id) = id {
            self.events.push(Event { t: self.now, id, what, at, x, y });
        }
    }

    /// Take someone off the list who is known to have left. False: no such person, or a radar sees them now.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(i) = self.tracks.iter().position(|k| k.id == Some(id) && k.status != Status::Active) else { return false };
        let k = self.tracks.remove(i);
        self.event(k.id, What::Removed, (k.last, k.seen));
        true
    }

    /// The door within reach of `p`, the nearest one first.
    pub fn door(&self, p: [f64; 2]) -> Option<usize> {
        let d = |i: &usize| dist([self.cfg.doors[*i].x, self.cfg.doors[*i].y], p);
        (0..self.cfg.doors.len()).filter(|i| d(i) <= self.cfg.doors[*i].radius).min_by(|a, b| d(a).total_cmp(&d(b)))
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
                        who: Who::unknown(),
                        certain: true,
                        status: Status::Active,
                        x: Vector4::new(p[0], p[1], v[0].clamp(-3.0, 3.0), v[1].clamp(-3.0, 3.0)),
                        p: Matrix4::from_diagonal(&Vector4::new(0.1, 0.1, 1.0, 1.0)),
                        t: self.now,
                        born: (*p, self.now),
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

    fn may_swap(&self, a: &Track, b: &Track) -> bool {
        let d = dist(a.pos(), b.pos());
        let told_apart = self.apart.get(&(a.key.min(b.key), a.key.max(b.key))).is_some_and(|t| self.now - t < 0.35);
        d < 0.45 || d < self.cfg.tuning.doubt_m && !told_apart
    }

    /// Advance the clock to `t` without a frame (call it when the radars are quiet).
    pub fn tick(&mut self, t: f64) {
        self.now = self.now.max(t);
        self.merge_doubles();
        self.confirm();
        self.lose();
        // two people close together may have swapped ids, unless a radar keeps telling them apart
        for i in 0..self.tracks.len() {
            for j in i + 1..self.tracks.len() {
                let (a, b) = (&self.tracks[i], &self.tracks[j]);
                let both = a.id.is_some() && b.id.is_some() && a.status == Status::Active && b.status == Status::Active;
                if both && self.may_swap(a, b) {
                    let who = a.who.mix(&b.who);
                    self.tracks[i].who = who.clone();
                    self.tracks[j].who = who;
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
                    self.event(b.id, What::MergedInto { other }, (b.last, b.seen));
                    self.tracks[i].certain = false;
                    self.tracks[i].who = self.tracks[i].who.mix(&b.who);
                } else {
                    self.tracks[i].id = b.id;
                    self.tracks[i].who = b.who;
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
                    // any of those lost nearby may be the one now seen, and after a while so may a newcomer
                    let mut who = found.iter().map(|f| self.tracks[*f].who.clone()).reduce(|a, b| a.mix(&b)).expect("one found");
                    let same = quick && !self.at_door(p);
                    who.other |= !same;
                    for f in &found {
                        if found.len() > 1 || !same {
                            self.tracks[*f].who = who.clone();
                            self.tracks[*f].certain = false;
                        }
                    }
                    let (id, certain) = (self.tracks[j].id.take(), self.tracks[j].certain);
                    let k = &mut self.tracks[i];
                    (k.id, k.who, k.certain) = (id, who, certain);
                    if self.tracks[j].status != Status::Active {
                        self.event(id, What::Found, (p, self.now));
                    }
                }
                None => {
                    self.tracks[i].id = Some(self.next_id);
                    self.next_id += 1;
                    let what =
                        if self.at_door(p) || self.at_door(self.tracks[i].born.0) { What::Entered } else { What::AppearedInside };
                    self.event(self.tracks[i].id, what, self.tracks[i].born);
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
            let (id, p, gone, was, at) = (k.id, k.last, self.now - k.seen, k.status, (k.last, k.seen));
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
                    self.event(id, What::Exited, at);
                    continue;
                }
                Fate::Expire => {
                    self.tracks.remove(i);
                    self.event(id, What::Expired, at);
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
                self.event(id, if covered { What::Missing } else { What::Unseen }, at);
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
                    name: k.who.sure().cloned(),
                    maybe: k.who.names.iter().filter(|_| k.who.sure().is_none()).cloned().collect(),
                    maybe_other: k.who.other,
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
