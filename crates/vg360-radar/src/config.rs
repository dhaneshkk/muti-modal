//! `radar.toml`.
use crate::geom::Pose;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radar {
    pub name: String,
    /// the board's data port (921600 baud), e.g. `/dev/serial/by-id/...-if01-port0`
    #[serde(default)]
    pub data_port: String,
    /// the board's command port (115200 baud), used to send `cfg_file`
    #[serde(default)]
    pub command_port: String,
    /// TI's people-tracking chirp configuration; without it the board stays silent
    #[serde(default)]
    pub cfg_file: String,
    #[serde(default = "d_range")]
    pub max_range_m: f64,
    /// half of the horizontal field of view
    #[serde(default = "d_fov")]
    pub half_fov_deg: f64,
    pub pose: Pose,
}
fn d_range() -> f64 {
    8.0
}
fn d_fov() -> f64 {
    60.0
}

/// A doorway: the only place where a person can leave the room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    #[serde(default)]
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    /// the camera outside that watches this door (its name in site.toml)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// the doorway in that camera's picture, in the pixels of the frames the pipeline analyses: people's feet
    /// are inside it while they step through
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doorway: Vec<[f64; 2]>,
}

/// The room is the rectangle from (0, 0) to (width, depth), m.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub width: f64,
    pub depth: f64,
    #[serde(default, rename = "door")]
    pub doors: Vec<Door>,
    #[serde(rename = "radar")]
    pub radars: Vec<Radar>,
    #[serde(default)]
    pub tuning: Tuning,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tuning {
    /// a radar's position this close to a person is always matched to them; far from a radar the gate widens, m
    pub gate_m: f64,
    /// two tracks that no single radar ever separates are one person when this close, m
    pub same_person_m: f64,
    /// two people closer than this whom no radar shows side by side may swap ids, m
    pub doubt_m: f64,
    /// sightings before a new track becomes a person
    pub confirm_hits: u32,
    /// not seen for this long: gone through a door, `missing` or `unseen`, s
    pub lost_s: f64,
    /// a radar silent for this long is down, s
    pub radar_timeout_s: f64,
    /// a missing person is dropped from the list after this long, with an `expired` event, s
    pub expire_s: f64,
    /// camera crossings, radar entries and badge reads this close in time belong together, s
    pub together_s: f64,
    /// 1-sigma range and bearing error of a radar's position
    pub sigma_range_m: f64,
    pub sigma_bearing_deg: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            gate_m: 0.8,
            same_person_m: 0.6,
            doubt_m: 1.0,
            confirm_hits: 6,
            lost_s: 1.5,
            radar_timeout_s: 1.0,
            expire_s: 600.0,
            together_s: 3.0,
            sigma_range_m: 0.12,
            sigma_bearing_deg: 4.0,
        }
    }
}

impl Config {
    /// Read and check `radar.toml`; the radars' `cfg_file` paths are relative to it.
    pub fn load(path: &std::path::Path) -> Result<Config, String> {
        let err = |e: String| format!("{}: {e}", path.display());
        let mut c = Config::parse(&std::fs::read_to_string(path).map_err(|e| err(e.to_string()))?).map_err(err)?;
        for r in c.radars.iter_mut().filter(|r| !r.cfg_file.is_empty()) {
            let p = path.parent().unwrap_or(std::path::Path::new(".")).join(&r.cfg_file);
            r.cfg_file = p.to_string_lossy().into_owned();
        }
        Ok(c)
    }
    pub fn parse(text: &str) -> Result<Config, String> {
        let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        c.check()?;
        Ok(c)
    }
    pub fn check(&self) -> Result<(), String> {
        let pos = |v: f64| v.is_finite() && v > 0.0;
        if !pos(self.width) || !pos(self.depth) {
            return Err("width and depth must be more than 0".into());
        }
        if self.radars.is_empty() {
            return Err("at least one [[radar]] is needed".into());
        }
        if self.doors.is_empty() {
            return Err("at least one [[door]] is needed: without it nobody could ever leave the list".into());
        }
        let near = |x: f64, y: f64| (-1.0..=self.width + 1.0).contains(&x) && (-1.0..=self.depth + 1.0).contains(&y);
        if let Some(d) = self.doors.iter().find(|d| !pos(d.radius) || d.radius > 3.0 || !near(d.x, d.y)) {
            return Err(format!("[[door]] at ({}, {}): on the room's edge, radius 0 to 3 m", d.x, d.y));
        }
        let mut doors = std::collections::BTreeSet::new();
        for d in &self.doors {
            if d.camera.is_some() != (d.doorway.len() >= 3) || d.doorway.iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("[[door]] {:?}: camera and doorway (3 or more points) go together", d.name));
            }
            if (d.camera.is_some() || self.doors.len() > 1) && (d.name.is_empty() || !doors.insert(&d.name)) {
                return Err("[[door]]: doors need different names".into());
            }
        }
        let mut names = std::collections::BTreeSet::new();
        for r in &self.radars {
            let p = &r.pose;
            if !names.insert(&r.name) {
                return Err(format!("[[radar]] {:?} is given twice", r.name));
            }
            if !(near(p.x, p.y) && pos(p.height) && p.yaw_deg.is_finite() && (-10.0..=90.0).contains(&p.tilt_deg)) {
                return Err(format!("[[radar]] {:?}: pose outside the room, or height or tilt_deg (-10 to 90) wrong", r.name));
            }
            if !(pos(r.max_range_m) && pos(r.half_fov_deg)) {
                return Err(format!("[[radar]] {:?}: max_range_m and half_fov_deg must be more than 0", r.name));
            }
        }
        let t = &self.tuning;
        let all = [
            t.gate_m,
            t.same_person_m,
            t.doubt_m,
            t.lost_s,
            t.radar_timeout_s,
            t.expire_s,
            t.together_s,
            t.sigma_range_m,
            t.sigma_bearing_deg,
        ];
        if !all.iter().all(|v| pos(*v)) || t.confirm_hits == 0 {
            return Err("[tuning]: every value must be more than 0".into());
        }
        Ok(())
    }
}
