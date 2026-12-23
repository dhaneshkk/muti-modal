//! Who came through a door: the camera outside it, the radars inside and a badge reader, compared.
//!
//! * [`Doorway`] turns one camera's person tracks into crossings of a doorway drawn in the picture. A track
//!   that was in the corridor and ends inside the doorway went in; one that starts inside the doorway and
//!   walks out of it came out. Passing in front of the door is neither.
//! * [`Linker`] gathers crossings, radar entries and exits, and badge reads that happen together, and decides
//!   once nothing more can join them. **A name is given only to one person, alone, with one badge**
//!   ([`entry`], mirrored in `proofs/RadarMerge.lean`). Everything else is reported, never guessed.
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    In,
    Out,
}

/// Even-odd rule.
pub fn inside(area: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut j = area.len().wrapping_sub(1);
    let mut c = false;
    for i in 0..area.len() {
        let (a, b) = (area[i], area[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
        j = i;
    }
    c
}

struct Seen {
    first: f64,
    last: f64,
    began_inside: bool,
    /// consecutive frames out of the doorway
    out_frames: u32,
    /// it has been in the corridor
    corridor: bool,
    came_out: bool,
    inside: bool,
}

/// A track unseen for this long has ended, s.
const ENDED_S: f64 = 1.0;
/// Frames further apart than this lose the thread: people may have crossed unseen, s.
const GAP_S: f64 = 1.5;

pub struct Doorway {
    area: Vec<[f64; 2]>,
    tracks: BTreeMap<String, Seen>,
    last_frame: Option<f64>,
    /// when the camera last started working
    since: Option<f64>,
}

impl Doorway {
    pub fn new(area: Vec<[f64; 2]>) -> Self {
        Doorway { area, tracks: BTreeMap::new(), last_frame: None, since: None }
    }

    /// The camera cannot be trusted now (blocked, moved, stream lost).
    pub fn down(&mut self) {
        self.tracks.clear();
        self.last_frame = None;
        self.since = None;
    }

    /// Did the camera watch without a break from `from` to now?
    pub fn watched(&self, from: f64, now: f64) -> bool {
        self.since.is_some_and(|s| s <= from) && self.last_frame.is_some_and(|l| now - l <= GAP_S)
    }

    /// One frame: every person's track id and box `[x1, y1, x2, y2]`. Returns (track, way, when).
    pub fn frame<'a>(&mut self, t: f64, people: impl Iterator<Item = (&'a str, [f64; 4])>) -> Vec<(String, Way, f64)> {
        if self.last_frame.is_some_and(|l| !(0.0..=GAP_S).contains(&(t - l))) {
            self.down();
        }
        let first_frame = self.since.is_none();
        self.since.get_or_insert(t);
        self.last_frame = Some(t);
        let mut out = Vec::new();
        for (id, b) in people {
            let here = inside(&self.area, [(b[0] + b[2]) / 2.0, b[3]]);
            let s = self.tracks.entry(id.to_string()).or_insert(Seen {
                first: t,
                last: t,
                // on the first frame nobody knows where a person in the doorway came from
                began_inside: here && !first_frame,
                out_frames: 0,
                corridor: false,
                came_out: false,
                inside: here,
            });
            s.last = t;
            s.inside = here;
            s.out_frames = if here { 0 } else { s.out_frames + 1 };
            // one frame outside may be a jumping box
            if s.out_frames == 2 {
                s.corridor = true;
                if s.began_inside && !s.came_out {
                    s.came_out = true;
                    out.push((id.to_string(), Way::Out, s.first));
                }
            }
        }
        self.tracks.retain(|id, s| {
            let ended = t - s.last > ENDED_S;
            if ended && s.inside && s.corridor {
                out.push((id.clone(), Way::In, s.last));
            }
            !ended
        });
        out
    }
}

/// What an entry's evidence supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// one person, one badge: the name is theirs
    Named,
    /// one person, but no badge or several
    Seen,
    /// several people together, or the camera and the radars disagree: who is who is unknown
    Unsure,
}

/// The decision for one group: `watched`: the camera worked throughout; people the camera saw go in; new
/// people on the radars; badges read.
pub fn entry(watched: bool, cameras: usize, radars: usize, badges: usize) -> Entry {
    if !(watched && cameras == 1 && radars == 1) {
        Entry::Unsure
    } else if badges == 1 {
        Entry::Named
    } else {
        Entry::Seen
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Camera(String),
    Radar(u32),
    Badge(String),
}

/// Everything that happened at one door, one way, close together in time.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Group {
    pub door: usize,
    pub from: f64,
    pub to: f64,
    pub watched: bool,
    /// camera track ids
    pub tracks: Vec<String>,
    /// room ids
    pub people: Vec<u32>,
    pub badges: Vec<String>,
}

pub struct Linker {
    /// things this close in time belong together, s
    pub together_s: f64,
    /// how late the radars and the camera report something, s
    pub settle_s: f64,
    waiting: Vec<(usize, Way, f64, Item)>,
}

impl Linker {
    pub fn new(together_s: f64, settle_s: f64) -> Self {
        Linker { together_s, settle_s, waiting: Vec::new() }
    }
    pub fn crossing(&mut self, door: usize, way: Way, at: f64, track: String) {
        self.waiting.push((door, way, at, Item::Camera(track)));
    }
    pub fn person(&mut self, door: usize, way: Way, at: f64, id: u32) {
        self.waiting.push((door, way, at, Item::Radar(id)));
    }
    /// A badge or face match on the way in.
    pub fn badge(&mut self, door: usize, at: f64, name: String) {
        // readers repeat themselves
        if !self.waiting.iter().any(|w| w.0 == door && w.1 == Way::In && w.3 == Item::Badge(name.clone())) {
            self.waiting.push((door, Way::In, at, Item::Badge(name)));
        }
    }

    /// The groups nothing can join any more. `watched(door, from)`: did that door's camera work since `from`?
    pub fn settled(&mut self, now: f64, watched: impl Fn(usize, f64) -> bool) -> Vec<(Way, Group)> {
        self.waiting.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.waiting.len() {
            let (door, way, from, _) = self.waiting[i];
            let mut j = i + 1;
            while j < self.waiting.len()
                && (self.waiting[j].0, self.waiting[j].1) == (door, way)
                && self.waiting[j].2 - self.waiting[j - 1].2 <= self.together_s
            {
                j += 1;
            }
            let to = self.waiting[j - 1].2;
            if now - to <= self.together_s + self.settle_s {
                i = j;
                continue;
            }
            let mut g = Group { door, from, to, watched: watched(door, from), ..Default::default() };
            for (_, _, _, item) in self.waiting.drain(i..j) {
                match item {
                    Item::Camera(t) => g.tracks.push(t),
                    Item::Radar(id) => g.people.push(id),
                    Item::Badge(n) => g.badges.push(n),
                }
            }
            out.push((way, g));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [[f64; 2]; 4] = [[100.0, 100.0], [200.0, 100.0], [200.0, 200.0], [100.0, 200.0]];
    fn at(x: f64, y: f64) -> [f64; 4] {
        [x - 20.0, y - 100.0, x + 20.0, y]
    }
    /// (track, first frame, position per frame)
    type Path = (&'static str, usize, Vec<(f64, f64)>);
    /// 5 fps.
    fn play(tracks: &[Path], frames: usize) -> Vec<(String, Way)> {
        let mut d = Doorway::new(AREA.to_vec());
        let mut out = Vec::new();
        for k in 0..frames {
            let now = tracks.iter().filter_map(|(id, from, p)| Some((*id, p.get(k.checked_sub(*from)?).map(|q| at(q.0, q.1))?)));
            out.extend(d.frame(k as f64 * 0.2, now).into_iter().map(|c| (c.0, c.1)));
        }
        out
    }

    #[test]
    fn in_out_and_past() {
        let inward: Vec<_> = (0..12).map(|i| (150.0, 320.0 - 15.0 * i as f64)).collect();
        assert_eq!(play(&[("p1", 2, inward.clone())], 40), [("p1".into(), Way::In)]);
        let outward: Vec<_> = inward.iter().rev().copied().collect();
        assert_eq!(play(&[("p2", 2, outward)], 40), [("p2".into(), Way::Out)]);
        // across the doorway from left to right, and lost in the corridor
        let past: Vec<_> = (0..20).map(|i| (20.0 + 15.0 * i as f64, 180.0)).collect();
        assert_eq!(play(&[("p3", 2, past)], 40), []);
        // stands in the doorway from the first frame: nobody knows where from
        assert_eq!(play(&[("p4", 0, vec![(150.0, 150.0); 5])], 40), []);
        // a detection that flickers in the doorway is nobody
        assert_eq!(play(&[("p5", 3, vec![(150.0, 150.0); 2])], 40), []);
    }

    #[test]
    fn a_blind_camera_reports_nothing() {
        let mut d = Doorway::new(AREA.to_vec());
        for k in 0..10 {
            d.frame(f64::from(k) * 0.2, [("p1", at(150.0, 260.0 - 10.0 * f64::from(k)))].into_iter());
        }
        assert!(d.watched(0.0, 1.9) && !d.watched(0.0, 4.0));
        // 5 s without frames: the track did not "go in"
        assert!(d.frame(7.0, std::iter::empty()).is_empty());
        assert!(d.frame(9.0, std::iter::empty()).is_empty());
        assert!(!d.watched(1.0, 9.0));
    }

    #[test]
    fn groups_wait_and_split() {
        let mut l = Linker::new(3.0, 2.0);
        l.badge(0, 9.0, "ana".into());
        l.badge(0, 9.5, "ana".into());
        l.crossing(0, Way::In, 10.0, "p1".into());
        l.person(0, Way::In, 10.4, 1);
        // another door and the other way do not mix
        l.person(1, Way::In, 10.2, 2);
        l.person(0, Way::Out, 10.2, 3);
        assert!(l.settled(15.0, |_, _| true).is_empty());
        let g = l.settled(15.5, |_, _| true);
        assert_eq!(g.len(), 3);
        assert_eq!((g[0].1.tracks.len(), &g[0].1.people[..], &g[0].1.badges[..]), (1, &[1][..], &["ana".to_string()][..]));
        // a second person two seconds behind belongs to the same group
        l.crossing(0, Way::In, 20.0, "p2".into());
        l.crossing(0, Way::In, 22.0, "p3".into());
        assert_eq!(l.settled(30.0, |_, _| true)[0].1.tracks.len(), 2);
    }
}
