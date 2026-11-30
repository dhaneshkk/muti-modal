//! Camera calibration inside the app (the Rust port of the rig-calibration notebook, `vg360-calib`).
//!
//! * **Calibrate from the console**: an engineer presses *Calibrate now* on `/calibration`; the server
//!   takes `snapshots` frames from every calibration camera (`snapshot_every_s` apart, so people drop out
//!   of the median), runs the whole calibration (vanishing points, AprilTag bundle adjustment, GA
//!   alignment, coverage) in a background thread, writes the results to `dir` (the previous ones and the
//!   snapshots are kept under `dir/history/<time>/`) and loads them without a restart. Offline:
//!   `vg360-server calibrate --ga … --frames … --out …`.
//! * **Lifecycle** (the Lean model, `proofs/Calibration.lean`): a new calibration is PROPOSED; an engineer
//!   who did not propose it CONFIRMS it after checking its overlay; a camera that moves becomes INVALID
//!   until a new proposal is confirmed. Until then its geometric alerts (rules with a zone or a distance)
//!   are recorded but not sounded.
//! * **Calibration guard**: every `every_s`, each calibrated camera's frame goes through the tamper
//!   monitor (5-class tamper, metric deck shift from the measured rotation, k-consecutive debounce).
//!
//! ```toml
//! [calibration]
//! dir = "calib"                      # results (twin_cameras.json, overlays, references, deck SVG)
//! ga = "ga_deck.json"                # the GA drawing as vg360.ga-deck/v1 (with the AprilTag list)
//! tamper_model = "calib/tamper_model.json"   # optional: the notebook's SAM-trained classifier
//! snapshots = 9                      # frames per camera for a calibration run
//! snapshot_every_s = 2.0
//! every_s = 1.0                      # tamper check interval per camera
//! tol_m = 0.10                       # deck shift that invalidates a calibration
//!
//! [[camera]]
//! name = "RIG7-CAM03"
//! calibration = "CAM-01"             # this camera's id in the GA drawing (camera_mounts) and the results
//! ```
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use vg360_calib::calibrate::Frames;
use vg360_calib::geom::{Cam, M3, V3};
use vg360_calib::guard::{may_emit_zone_alert, CalState, Ev, Gray, Lifecycle, TamperModel, TamperMonitor};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Persisted {
    pub lifecycle: Option<Lifecycle>,
    pub proposed_by: Option<String>,
    pub proposed_at: Option<String>,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<String>,
    /// SHA-256 of the record that was proposed / confirmed
    pub record_sha256: Option<String>,
}

pub struct CalCamera {
    /// id in the GA drawing and in twin_cameras.json
    pub id: String,
    /// the calibration record (Null until the camera has been calibrated)
    pub record: Value,
    pub cam: Option<Cam>,
    pub p: Persisted,
    pub last: Option<Value>,
    monitor: Option<TamperMonitor>,
    next_check: f64,
}

pub struct Settings {
    pub dir: PathBuf,
    pub ga: Option<PathBuf>,
    pub tamper_model: Option<PathBuf>,
    pub snapshots: usize,
    pub snapshot_every_s: f64,
    pub every_s: f64,
    pub tol_m: f64,
}

/// A calibration run started from the console.
#[derive(Clone, Debug, Serialize)]
pub struct Run {
    pub started_by: String,
    pub started_at: String,
    /// capturing | calibrating | done | failed
    pub phase: String,
    /// frames captured per site camera
    pub captured: BTreeMap<String, usize>,
    pub message: String,
    pub finished_at: Option<String>,
}

struct Capture {
    frames: BTreeMap<String, Vec<Vec<u8>>>,
    size: BTreeMap<String, (usize, usize)>,
    next: BTreeMap<String, f64>,
}

pub struct Calibrations {
    pub cfg: Settings,
    pub state_file: PathBuf,
    pub site: Mutex<Value>,
    pub cameras: Mutex<BTreeMap<String, CalCamera>>,
    pub model_label: String,
    model: Option<TamperModel>,
    pub run: Mutex<Option<Run>>,
    capture: Mutex<Option<Capture>>,
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

pub fn now_iso() -> String {
    let s = crate::now() as i64;
    let (d, r) = (s.div_euclid(86400), s.rem_euclid(86400));
    let (y, m, dd) = civil_from_days(d);
    format!("{y:04}-{m:02}-{dd:02}T{:02}:{:02}:{:02}Z", r / 3600, r % 3600 / 60, r % 60)
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// The calibrated camera of a `vg360.twin-cameras/v1` record.
pub fn cam_from_record(r: &Value) -> Result<Cam, String> {
    let c = &r["calibration"];
    let f = c["intrinsics"]["f_px"].as_f64().ok_or("intrinsics.f_px")?;
    let rr = &c["extrinsics"]["R_world_to_camera"];
    let p = &c["extrinsics"]["position_m"];
    let n = |v: &Value| v.as_f64().ok_or("number");
    Ok(Cam {
        f,
        r: M3::from_fn(|i, j| rr[i][j].as_f64().unwrap_or(f64::NAN)),
        c: V3::new(n(&p[0])?, n(&p[1])?, n(&p[2])?),
        size: (c["image_size"][0].as_u64().ok_or("image_size")? as u32, c["image_size"][1].as_u64().ok_or("image_size")? as u32),
    })
}

const NOT_YET: Lifecycle = Lifecycle { state: CalState::Invalid, pending: false };

fn rgb_to_gray(rgb: &vg360_engine::vg360_core::imageops::Rgb) -> Vec<u8> {
    rgb.data.chunks_exact(3).map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114 + 500) / 1000) as u8).collect()
}

impl Calibrations {
    /// `links`: (site camera name, calibration id). The results directory may be empty (nothing calibrated
    /// yet): the cameras then wait for a run from the console.
    pub fn load(cfg: Settings, links: &[(String, String)], state_dir: &Path) -> Result<Calibrations, String> {
        let model: Option<TamperModel> = match &cfg.tamper_model {
            Some(m) if m.exists() => Some(
                serde_json::from_str(&std::fs::read_to_string(m).map_err(|e| format!("{}: {e}", m.display()))?)
                    .map_err(|e| format!("{}: {e}", m.display()))?,
            ),
            _ => None,
        };
        let model_label = match &model {
            Some(m) => format!(
                "SAM-trained 5-class classifier from the notebook (its synthetic test: 5-class MCC {}, debounced tamper MCC {}, {} false-alarm episodes)",
                m.report["mcc_5class"], m.report["mcc_tamper_debounced"], m.report["false_alarm_episodes"]
            ),
            None => "rule baseline (no tamper_model.json)".into(),
        };
        let state_file = state_dir.join("calibration.json");
        let saved: BTreeMap<String, Persisted> =
            std::fs::read_to_string(&state_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let cameras = links
            .iter()
            .map(|(name, id)| {
                (
                    name.clone(),
                    CalCamera {
                        id: id.clone(),
                        record: Value::Null,
                        cam: None,
                        p: saved.get(name).cloned().unwrap_or_default(),
                        last: None,
                        monitor: None,
                        next_check: 0.0,
                    },
                )
            })
            .collect();
        let c = Calibrations {
            cfg,
            state_file,
            site: Mutex::new(Value::Null),
            cameras: Mutex::new(cameras),
            model_label,
            model,
            run: Mutex::new(None),
            capture: Mutex::new(None),
        };
        c.reload()?;
        Ok(c)
    }

    /// (Re)read `dir/twin_cameras.json`. A record that differs from the one last proposed is proposed
    /// (Lean `propose`); the lifecycle state itself is kept — only a confirmation clears INVALID.
    pub fn reload(&self) -> Result<Vec<String>, String> {
        self.reload_as("vg360-calib")
    }

    /// As `reload`, with new records proposed by `who` (the engineer who ran the calibration, so that
    /// another engineer must confirm it).
    pub fn reload_as(&self, who: &str) -> Result<Vec<String>, String> {
        let p = self.cfg.dir.join("twin_cameras.json");
        let v: Value = match std::fs::read_to_string(&p) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))?,
            Err(_) => return Ok(vec![]), // nothing calibrated yet
        };
        if v["schema"] != "vg360.twin-cameras/v1" {
            return Err(format!("{}: expected schema vg360.twin-cameras/v1", p.display()));
        }
        let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for c in v["cameras"].as_object().into_iter().flatten().map(|(_, c)| c) {
            for poly in c["coverage"]["fov_polygon_plan_m"]["coordinates"].as_array().into_iter().flatten() {
                for q in poly.as_array().into_iter().flatten().flat_map(|r| r.as_array().into_iter().flatten()) {
                    if let (Some(x), Some(y)) = (q[0].as_f64(), q[1].as_f64()) {
                        bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
                    }
                }
            }
        }
        if !bounds[0].is_finite() {
            bounds = [-30.0, -30.0, 30.0, 30.0];
        }
        let mut proposed = vec![];
        let mut g = self.cameras.lock().unwrap();
        for (name, c) in g.iter_mut() {
            let rec = v["cameras"][&c.id].clone();
            if rec.is_null() {
                // not in the new results (e.g. no tag linked it): no calibration, so its geometric alerts stay muted
                if c.cam.is_some() {
                    c.cam = None;
                    c.record = Value::Null;
                    c.monitor = None;
                    c.last = None;
                    c.p = Persisted::default();
                }
                continue;
            }
            let cam = cam_from_record(&rec).map_err(|e| format!("calibration {}: {e}", c.id))?;
            let sha = sha256_hex(serde_json::to_string(&rec).unwrap().as_bytes());
            if c.p.record_sha256.as_deref() != Some(&sha) {
                let needs_review = rec["calibration"]["state"] == "NEEDS_REVIEW";
                let lc = c.p.lifecycle.unwrap_or(NOT_YET);
                c.p = Persisted {
                    lifecycle: Some(if needs_review { lc } else { lc.step(Ev::Propose) }),
                    proposed_by: (!needs_review).then(|| who.into()),
                    proposed_at: (!needs_review).then(now_iso),
                    confirmed_by: None,
                    confirmed_at: None,
                    record_sha256: Some(sha),
                };
                if !needs_review {
                    proposed.push(name.clone());
                }
            }
            c.monitor = image::open(self.cfg.dir.join(format!("reference_{}.png", c.id))).ok().map(|img| {
                let g = img.to_luma8();
                let range = rec["coverage"]["max_detection_range_m"].as_f64().unwrap_or(60.0);
                TamperMonitor::new(
                    self.model.clone(),
                    cam.clone(),
                    &Gray { w: g.width() as usize, h: g.height() as usize, d: g.into_raw() },
                    bounds,
                    range,
                    self.cfg.tol_m,
                )
            });
            c.record = rec;
            c.cam = Some(cam);
            c.last = None;
        }
        drop(g);
        *self.site.lock().unwrap() = v["site"].clone();
        self.save();
        Ok(proposed)
    }

    pub fn save(&self) {
        let m: BTreeMap<String, Persisted> = self.cameras.lock().unwrap().iter().map(|(k, c)| (k.clone(), c.p.clone())).collect();
        if let Some(d) = self.state_file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&self.state_file, serde_json::to_string_pretty(&m).unwrap());
    }

    pub fn names(&self) -> Vec<String> {
        self.cameras.lock().unwrap().keys().cloned().collect()
    }

    /// The runtime camera model and its image size, for deck grounding (None until calibrated).
    pub fn runtime_camera(&self, name: &str) -> Option<(vg360_geom::camera::Camera, (u32, u32))> {
        self.cameras.lock().unwrap().get(name).and_then(|c| c.cam.as_ref()).map(|c| (c.to_runtime(), c.size))
    }

    /// Whether geometric alerts of this camera may sound: calibrated, confirmed and not INVALID (Lean
    /// `mayEmitZoneAlert`). None: the camera is not under calibration management.
    pub fn zone_ok(&self, name: &str) -> Option<(bool, String)> {
        let g = self.cameras.lock().unwrap();
        let c = g.get(name)?;
        let lc = c.p.lifecycle.unwrap_or(NOT_YET);
        Some(if c.cam.is_none() {
            (false, "camera not calibrated yet".into())
        } else if c.p.confirmed_by.is_none() {
            (false, "calibration not confirmed by an engineer".into())
        } else if !may_emit_zone_alert(lc.state) {
            (false, "calibration INVALID (camera moved): recalibrate and confirm".into())
        } else {
            (true, String::new())
        })
    }

    /// One frame of a calibration camera: snapshot capture for a running calibration, and every `every_s`
    /// a tamper check. Returns the check and, when the lifecycle changed, (from, to).
    pub fn observe(
        &self,
        name: &str,
        rgb: &vg360_engine::vg360_core::imageops::Rgb,
        t: f64,
    ) -> Option<(Value, Option<(Lifecycle, Lifecycle)>)> {
        self.capture_frame(name, rgb, t);
        let mut g = self.cameras.lock().unwrap();
        let c = g.get_mut(name)?;
        if t < c.next_check || c.monitor.is_none() {
            return None;
        }
        c.next_check = t + self.cfg.every_s;
        let size = c.cam.as_ref()?.size;
        let mut full = Gray { w: rgb.w, h: rgb.h, d: rgb_to_gray(rgb) };
        if (rgb.w as u32, rgb.h as u32) != size {
            let g2 = image::imageops::resize(
                &image::GrayImage::from_raw(rgb.w as u32, rgb.h as u32, full.d.clone()).unwrap(),
                size.0,
                size.1,
                image::imageops::FilterType::Triangle,
            );
            full = Gray { w: size.0 as usize, h: size.1 as usize, d: g2.into_raw() };
        }
        let chk = c.monitor.as_mut().unwrap().step(&full);
        let before = c.p.lifecycle.unwrap_or(NOT_YET);
        let after = before.step(Ev::Observe(chk.observation));
        c.p.lifecycle = Some(after);
        let v = json!({"t": t, "check": chk, "state": after.state.label(), "pending": after.pending});
        c.last = Some(v.clone());
        let changed = (after != before).then_some((before, after));
        if after.state == CalState::Invalid && before.state != CalState::Invalid {
            c.p.confirmed_by = None;
            c.p.confirmed_at = None;
        }
        drop(g);
        if changed.is_some() {
            self.save();
        }
        Some((v, changed))
    }

    /// An engineer proposes the current calibration again (the camera was put back and its overlay checked).
    pub fn propose(&self, name: &str, who: &str) -> Result<Value, String> {
        let mut g = self.cameras.lock().unwrap();
        let c = g.get_mut(name).ok_or(format!("no calibration camera {name:?}"))?;
        if c.cam.is_none() {
            return Err(format!("{name}: not calibrated yet: run a calibration first"));
        }
        if c.record["calibration"]["state"] == "NEEDS_REVIEW" {
            return Err(format!(
                "{name}: the calibration needs review ({}); calibrate again",
                c.record["calibration"]["quality"]["review_reasons"]
            ));
        }
        c.p.lifecycle = Some(c.p.lifecycle.unwrap_or(NOT_YET).step(Ev::Propose));
        c.p.proposed_by = Some(who.into());
        c.p.proposed_at = Some(now_iso());
        let v = json!({"camera": name, "calibration": c.id, "proposed_by": who, "record_sha256": c.p.record_sha256});
        drop(g);
        self.save();
        Ok(v)
    }

    /// An engineer confirms a pending proposal (Lean `confirm`). Not the person who proposed it.
    pub fn confirm(&self, name: &str, who: &str) -> Result<Value, String> {
        let mut g = self.cameras.lock().unwrap();
        let c = g.get_mut(name).ok_or(format!("no calibration camera {name:?}"))?;
        let lc = c.p.lifecycle.unwrap_or(NOT_YET);
        if !lc.pending {
            return Err(format!("{name}: no pending calibration proposal to confirm"));
        }
        if c.p.proposed_by.as_deref() == Some(who) {
            return Err(format!("{name}: proposed by {who}; another engineer must confirm (four eyes)"));
        }
        c.p.lifecycle = Some(lc.step(Ev::Confirm));
        c.p.confirmed_by = Some(who.into());
        c.p.confirmed_at = Some(now_iso());
        let overlay = std::fs::read(self.cfg.dir.join(format!("overlay_{}.png", c.id))).ok().map(|b| sha256_hex(&b));
        let v = json!({"camera": name, "calibration": c.id, "engineer": who, "record_sha256": c.p.record_sha256, "overlay_sha256": overlay});
        drop(g);
        self.save();
        Ok(v)
    }

    pub fn file(&self, name: &str) -> Option<PathBuf> {
        let ok = name == "deck_coverage.svg"
            || ((name.starts_with("overlay_") || name.starts_with("reference_"))
                && name.ends_with(".png")
                && !name.contains(['/', '\\'])
                && !name.contains(".."));
        ok.then(|| self.cfg.dir.join(name)).filter(|p| p.exists())
    }

    // ------------------------------------------------------------------ calibration runs

    /// Start taking snapshots from every calibration camera (an engineer pressed *Calibrate now*).
    pub fn start_run(&self, who: &str) -> Result<Value, String> {
        let ga = self
            .cfg
            .ga
            .as_ref()
            .ok_or("[calibration] ga is not set: a run needs the GA drawing (vg360.ga-deck/v1 with the AprilTag list)")?;
        if !ga.exists() {
            return Err(format!("{}: no such file", ga.display()));
        }
        let mut run = self.run.lock().unwrap();
        if run.as_ref().is_some_and(|r| r.phase == "capturing" || r.phase == "calibrating") {
            return Err("a calibration run is already in progress".into());
        }
        let names = self.names();
        *self.capture.lock().unwrap() = Some(Capture {
            frames: names.iter().map(|n| (n.clone(), vec![])).collect(),
            size: BTreeMap::new(),
            next: BTreeMap::new(),
        });
        let r = Run {
            started_by: who.into(),
            started_at: now_iso(),
            phase: "capturing".into(),
            captured: names.iter().map(|n| (n.clone(), 0)).collect(),
            message: format!("taking {} snapshots per camera, {} s apart", self.cfg.snapshots, self.cfg.snapshot_every_s),
            finished_at: None,
        };
        let v = serde_json::to_value(&r).unwrap();
        *run = Some(r);
        Ok(v)
    }

    fn capture_frame(&self, name: &str, rgb: &vg360_engine::vg360_core::imageops::Rgb, t: f64) {
        let mut cap = self.capture.lock().unwrap();
        let Some(c) = cap.as_mut() else { return };
        let Some(fr) = c.frames.get_mut(name) else { return };
        if fr.len() >= self.cfg.snapshots || t < *c.next.get(name).unwrap_or(&0.0) {
            return;
        }
        if c.size.get(name).is_some_and(|s| *s != (rgb.w, rgb.h)) {
            return; // the stream changed size mid-run: skip the odd frame
        }
        c.size.insert(name.into(), (rgb.w, rgb.h));
        fr.push(rgb_to_gray(rgb));
        c.next.insert(name.into(), t + self.cfg.snapshot_every_s);
        let n = fr.len();
        if let Some(r) = self.run.lock().unwrap().as_mut() {
            r.captured.insert(name.into(), n);
        }
    }

    /// When every camera has its snapshots, hand them over for calibration (keyed by calibration id).
    pub fn take_captured(&self) -> Option<BTreeMap<String, Frames>> {
        let mut cap = self.capture.lock().unwrap();
        if !cap.as_ref().is_some_and(|c| c.frames.values().all(|f| f.len() >= self.cfg.snapshots)) {
            return None;
        }
        let c = cap.take().unwrap();
        let ids: BTreeMap<String, String> = self.cameras.lock().unwrap().iter().map(|(n, c)| (n.clone(), c.id.clone())).collect();
        let out = c
            .frames
            .into_iter()
            .map(|(name, frames)| {
                let (w, h) = c.size[&name];
                (ids[&name].clone(), Frames { w, h, frames })
            })
            .collect();
        if let Some(r) = self.run.lock().unwrap().as_mut() {
            r.phase = "calibrating".into();
            r.message = "calibrating: vanishing points, AprilTag bundle adjustment, GA alignment, coverage".into();
        }
        Some(out)
    }

    /// Calibrate captured snapshots: the previous results and these snapshots go to `history/<time>/`, the
    /// new results to `dir`, then reload. Runs in a worker thread.
    pub fn calibrate(&self, mut frames: BTreeMap<String, Frames>) -> Result<(Vec<String>, Vec<String>), String> {
        let ga_p = self.cfg.ga.as_ref().ok_or("no GA")?;
        let ga: Value = serde_json::from_str(&std::fs::read_to_string(ga_p).map_err(|e| format!("{}: {e}", ga_p.display()))?)
            .map_err(|e| format!("{}: {e}", ga_p.display()))?;
        // The decoder may scale the stream ([decode] width/height); the GA's camera_mounts give each camera's
        // native size: scale the snapshots back so focal lengths and tag sizes are in native pixels.
        let mut notes = vec![];
        for m in ga["camera_mounts"].as_array().into_iter().flatten() {
            let (Some(id), Some(w), Some(h)) =
                (m["camera_id"].as_str(), m["image_size"][0].as_u64(), m["image_size"][1].as_u64())
            else {
                continue;
            };
            if let Some(fr) = frames.get_mut(id) {
                if (fr.w as u64, fr.h as u64) != (w, h) {
                    notes.push(format!("{id}: snapshots {}×{} scaled to the GA's {w}×{h}", fr.w, fr.h));
                    for g in fr.frames.iter_mut() {
                        let img =
                            image::GrayImage::from_raw(fr.w as u32, fr.h as u32, std::mem::take(g)).ok_or("bad snapshot")?;
                        *g = image::imageops::resize(&img, w as u32, h as u32, image::imageops::FilterType::Triangle).into_raw();
                    }
                    (fr.w, fr.h) = (w as usize, h as usize);
                }
            }
        }
        // keep the snapshots first, so a failed run can be re-run offline (`vg360-server calibrate --frames ...`)
        let hist = self.cfg.dir.join("history").join(now_iso().replace(':', "-"));
        for (id, fr) in &frames {
            let d = hist.join("snapshots").join(id);
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
            for (i, g) in fr.frames.iter().enumerate() {
                if let Some(img) = image::GrayImage::from_raw(fr.w as u32, fr.h as u32, g.clone()) {
                    let _ = img.save(d.join(format!("frame_{i:02}.png")));
                }
            }
        }
        let t0 = std::time::Instant::now();
        let s = vg360_calib::site::calibrate_site(&ga, &frames, &vg360_calib::site::Options::default()).map_err(|e| {
            format!("{e} (snapshots kept in {}; the current calibration is unchanged)", hist.join("snapshots").display())
        })?;
        for f in std::fs::read_dir(&self.cfg.dir).map_err(|e| e.to_string())?.flatten() {
            let (p, n) = (f.path(), f.file_name().to_string_lossy().to_string());
            if p.is_file()
                && (n == "twin_cameras.json"
                    || n == "report.json"
                    || n == "deck_coverage.svg"
                    || n.starts_with("overlay_")
                    || n.starts_with("reference_"))
            {
                let _ = std::fs::rename(&p, hist.join(&n));
            }
        }
        let mut lines = notes;
        lines.extend(vg360_calib::site::write_outputs(&s, &self.cfg.dir)?);
        lines.push(format!(
            "{:.1} s; previous results and these snapshots kept in {}",
            t0.elapsed().as_secs_f64(),
            hist.display()
        ));
        let who = self.run.lock().unwrap().as_ref().map(|r| r.started_by.clone()).unwrap_or_else(|| "vg360-calib".into());
        let proposed = self.reload_as(&who)?;
        Ok((lines, proposed))
    }

    pub fn finish_run(&self, r: &Result<(Vec<String>, Vec<String>), String>) {
        if let Some(run) = self.run.lock().unwrap().as_mut() {
            run.finished_at = Some(now_iso());
            match r {
                Ok((lines, _)) => {
                    run.phase = "done".into();
                    run.message = lines.join(" | ");
                }
                Err(e) => {
                    run.phase = "failed".into();
                    run.message = e.clone();
                }
            }
        }
    }

    pub fn cancel_run(&self) {
        *self.capture.lock().unwrap() = None;
        if let Some(r) = self.run.lock().unwrap().as_mut() {
            if r.phase == "capturing" {
                r.phase = "failed".into();
                r.message = "cancelled".into();
                r.finished_at = Some(now_iso());
            }
        }
    }
}
