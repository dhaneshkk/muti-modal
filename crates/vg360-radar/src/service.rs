//! One room as the server sees it: radar frames, camera tracks and badge reads in; who is inside out.
use crate::config::Config;
use crate::door::{entry, Doorway, Entry, Group, Linker, Way};
use crate::fuse::{Event, Room, RoomTracker, Status, What};
use crate::tlv::Target;
use serde::Serialize;
use std::collections::BTreeMap;

/// How a person came in, from the camera outside.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CameIn {
    pub t: f64,
    pub door: String,
    /// that camera's track id, to find its pictures; only when it was certainly this person
    pub track: Option<String>,
}

/// Something a person should look at. None of these carries a name.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "check")]
pub enum Check {
    /// the camera saw more people go in than the radars picked up: the count inside may be too low
    EntryNotOnRadar { t: f64, door: String, extra: usize },
    /// more new people inside than the camera saw go in
    EntryNotOnCamera { t: f64, door: String, extra: usize },
    /// more people went in than badges were read
    MorePeopleThanBadges { t: f64, door: String, people: usize, badges: usize },
    /// the radars say these people left, the camera did not see it: they may be down near the door
    ExitNotOnCamera { t: f64, door: String, people: Vec<u32>, camera_worked: bool },
    /// the camera saw more people come out than the radars let go
    ExitNotOnRadar { t: f64, door: String, extra: usize },
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    #[serde(flatten)]
    pub room: Room,
    pub came_in: BTreeMap<u32, CameIn>,
    /// newest last, at most 50
    pub checks: Vec<Check>,
}

pub struct RoomService {
    pub name: String,
    cfg: Config,
    tracker: RoomTracker,
    doorways: Vec<Doorway>,
    linker: Linker,
    came_in: BTreeMap<u32, CameIn>,
    /// when each person was last close to a door: (door, id)
    near_door: BTreeMap<(usize, u32), f64>,
    checks: Vec<Check>,
    fresh: Vec<Check>,
    events: Vec<Event>,
}

impl RoomService {
    pub fn new(name: &str, cfg: Config) -> Self {
        let t = &cfg.tuning;
        RoomService {
            name: name.into(),
            doorways: cfg.doors.iter().map(|d| Doorway::new(d.doorway.clone())).collect(),
            // an exit is known `lost_s` after the last sighting, a camera entry 1 s after
            linker: Linker::new(t.together_s, t.lost_s.max(1.0) + 1.0),
            tracker: RoomTracker::new(cfg.clone()),
            cfg,
            came_in: BTreeMap::new(),
            near_door: BTreeMap::new(),
            checks: Vec::new(),
            fresh: Vec::new(),
            events: Vec::new(),
        }
    }
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn radar_frame(&mut self, radar: usize, t: f64, targets: &[Target]) {
        self.tracker.push(radar, t, targets);
        self.tick(t);
    }

    /// One analysed frame of `camera`: its people, or None while it cannot be trusted.
    pub fn camera_frame(&mut self, camera: &str, t: f64, people: Option<&[(String, [f64; 4])]>) {
        for (i, d) in self.cfg.doors.iter().enumerate().filter(|(_, d)| d.camera.as_deref() == Some(camera)) {
            match people {
                Some(p) => {
                    for (track, way, at) in self.doorways[i].frame(t, p.iter().map(|(id, b)| (id.as_str(), *b))) {
                        self.linker.crossing(i, way, at, format!("{}/{track}", d.name));
                    }
                }
                None => self.doorways[i].down(),
            }
        }
    }

    /// A badge read or face match at `door`, on the way in.
    pub fn badge(&mut self, door: &str, t: f64, name: &str) -> Result<(), String> {
        let i = self.cfg.doors.iter().position(|d| d.name == door).ok_or(format!("no door {door:?}"))?;
        if self.cfg.doors[i].camera.is_none() {
            return Err(format!("door {door:?} has no camera: a badge alone cannot show that one person came in"));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("name: 1 to 80 characters".into());
        }
        self.linker.badge(i, t, name.into());
        Ok(())
    }

    /// Someone looked and says who `id` is.
    pub fn set_name(&mut self, id: u32, name: &str) -> bool {
        self.tracker.confirm_identity(id, name)
    }
    /// Someone checked that `id` has left.
    pub fn remove(&mut self, id: u32) -> bool {
        self.tracker.remove(id)
    }

    pub fn tick(&mut self, t: f64) {
        self.tracker.tick(t);
        for e in self.tracker.events() {
            let way = match e.what {
                What::Entered => Some(Way::In),
                What::Exited => Some(Way::Out),
                _ => None,
            };
            if let (Some(way), Some(door)) = (way, self.tracker.door([e.x, e.y])) {
                if self.cfg.doors[door].camera.is_some() {
                    self.linker.person(door, way, e.at, e.id);
                }
            }
            self.events.push(e);
        }
        for p in self.tracker.room().people.iter().filter(|p| p.status == Status::Active) {
            for (i, d) in self.cfg.doors.iter().enumerate() {
                if (p.x - d.x).hypot(p.y - d.y) <= d.radius + 0.5 {
                    self.near_door.insert((i, p.id), t);
                }
            }
        }
        self.near_door.retain(|_, l| t - *l < 60.0);
        let ways = &self.doorways;
        for (way, g) in self.linker.settled(t, |d, from| ways[d].watched(from - 1.0, t)) {
            match way {
                Way::In => self.entered(g),
                Way::Out => self.left(g),
            }
        }
        // someone's entry is kept as long as they are on the list
        let ids: Vec<u32> = self.tracker.room().people.iter().map(|p| p.id).collect();
        self.came_in.retain(|id, _| ids.contains(id));
    }

    /// The camera saw someone pass whom the radars did not start or end: one person may have walked out while
    /// another walked in under the same id. Everyone who was near the door then may be somebody else.
    fn swapped_at_door(&mut self, g: &Group) {
        let span = g.from - 2.0..g.to + 2.0;
        let near: Vec<u32> =
            self.near_door.iter().filter(|((d, _), t)| *d == g.door && **t >= span.start).map(|((_, id), _)| *id).collect();
        for id in near.iter().filter(|id| !g.people.contains(id)) {
            // only those already inside when it happened
            if self.came_in.get(id).is_none_or(|c| c.t < span.end) {
                self.tracker.doubt(*id, &g.badges);
            }
        }
    }

    fn entered(&mut self, g: Group) {
        let (cams, people, badges) = (g.tracks.len(), g.people.len(), g.badges.len());
        let door = self.cfg.doors[g.door].name.clone();
        let is = entry(g.watched, cams, people, badges);
        for id in &g.people {
            let sure = is != Entry::Unsure;
            // the id may have been swapped since the door
            let still_sure = self.tracker.room().people.iter().any(|p| p.id == *id && p.id_certain);
            if is == Entry::Named && still_sure {
                self.tracker.confirm_identity(*id, &g.badges[0]);
            } else {
                self.tracker.suggest(*id, &g.badges, !(g.watched && cams == people && people == badges));
            }
            self.came_in.insert(*id, CameIn { t: g.from, door: door.clone(), track: g.tracks.first().filter(|_| sure).cloned() });
        }
        if !g.watched {
            return;
        }
        if cams > people {
            self.swapped_at_door(&g);
            self.check(Check::EntryNotOnRadar { t: g.from, door: door.clone(), extra: cams - people });
        }
        if people > cams {
            self.check(Check::EntryNotOnCamera { t: g.from, door: door.clone(), extra: people - cams });
        }
        if badges > 0 && cams.max(people) > badges {
            self.check(Check::MorePeopleThanBadges { t: g.from, door, people: cams.max(people), badges });
        }
    }

    fn left(&mut self, g: Group) {
        let door = self.cfg.doors[g.door].name.clone();
        if g.people.len() > g.tracks.len() {
            self.check(Check::ExitNotOnCamera { t: g.from, door, people: g.people, camera_worked: g.watched });
        } else if g.tracks.len() > g.people.len() && g.watched {
            self.swapped_at_door(&g);
            self.check(Check::ExitNotOnRadar { t: g.from, door, extra: g.tracks.len() - g.people.len() });
        }
    }

    fn check(&mut self, c: Check) {
        self.fresh.push(c.clone());
        self.checks.push(c);
        if self.checks.len() > 50 {
            self.checks.remove(0);
        }
    }

    pub fn view(&self) -> View {
        View { room: self.tracker.room(), came_in: self.came_in.clone(), checks: self.checks.clone() }
    }
    /// What happened since the last call.
    pub fn news(&mut self) -> (Vec<Event>, Vec<Check>) {
        (std::mem::take(&mut self.events), std::mem::take(&mut self.fresh))
    }
}
