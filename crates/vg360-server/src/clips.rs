//! Evidence packs (plan C2): a short clip for every raised alert, sealed raw, blurred only on export.
//!
//! * **Ring buffer.** Every camera keeps the frames the analytics actually saw over the last few seconds
//!   (raw RGB in memory, with the person boxes of that frame). Nothing is encoded until an alert fires.
//! * **Clip per alert.** A raised alert writes `<state>/evidence/clips/<clip>.zip`, created once and never
//!   rewritten: the frames of the rule's clip window (`[clips] seconds`, 2 s by default, per rule in
//!   `[clips.rules]`) ending at the alert frame, as JPEGs, the alert frame at full quality (`key.jpg`), and
//!   `manifest.json` (camera, rule and its version, alert, zone, every frame's time, person boxes and
//!   SHA-256). Alerts of the same rule on the same camera within one window share the clip.
//! * **Sealed raw.** The pack's SHA-256 is written create-only to vesdb (`/rigs/<rig>/clips/<clip>`,
//!   `clip-sealed`, `isSubjectPristine`) and to `events.jsonl`. The pack is never blurred or edited:
//!   `verify` recomputes its hash against the sealed one.
//! * **Exports.** Only operators and above export. An export decodes the sealed frames, blurs every person's
//!   **head band** (`vg360_engine::vg360_core::geometry::head_band`, the region `head_of` accepts a hard hat in) with a
//!   coarse mosaic, and returns a zip with the blurred frames, a player page and a manifest naming the sealed
//!   hash. Each export is logged (`clip-exported`, with who, when and the export's own SHA-256).
//! * **Retention.** Packs are deleted after `[clips] retention_days` (61, "2 months"), except while an
//!   incident that cites the clip is still open. After deletion the sealed record and hash remain.
use crate::{lk, App};
use axum::extract::Path;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use vg360_engine::vg360_core::imageops::Rgb;
use vg360_evidence::sha256_hex;

/// `[clips]` in site.toml.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct ClipsSection {
    /// clip length before and including the alert frame, seconds (decision: 2 s)
    pub seconds: f64,
    /// per-rule clip lengths, seconds
    pub rules: BTreeMap<String, f64>,
    /// days a pack is kept (decision: 2 months); packs cited by an open incident are held until it closes
    pub retention_days: f64,
    /// JPEG quality of the clip frames (the key frame is 95)
    pub quality: u8,
}

impl Default for ClipsSection {
    fn default() -> Self {
        ClipsSection { seconds: 2.0, rules: BTreeMap::new(), retention_days: 61.0, quality: 85 }
    }
}

impl ClipsSection {
    pub fn check(&self) -> Result<(), String> {
        let ok = |s: f64| s.is_finite() && (0.2..=30.0).contains(&s);
        if !ok(self.seconds) {
            return Err(format!("[clips] seconds = {}: use 0.2 to 30", self.seconds));
        }
        if let Some((r, s)) = self.rules.iter().find(|(_, s)| !ok(**s)) {
            return Err(format!("[clips.rules] {r} = {s}: use 0.2 to 30"));
        }
        if !(self.retention_days.is_finite() && self.retention_days >= 1.0) {
            return Err(format!("[clips] retention_days = {}: at least 1", self.retention_days));
        }
        if !(30..=100).contains(&self.quality) {
            return Err(format!("[clips] quality = {}: use 30 to 100", self.quality));
        }
        Ok(())
    }
    fn seconds_for(&self, rule: &str) -> f64 {
        self.rules.get(rule).copied().unwrap_or(self.seconds)
    }
    fn longest(&self) -> f64 {
        self.rules.values().copied().fold(self.seconds, f64::max)
    }
}

struct Frame {
    t: f64,
    rgb: Arc<Rgb>,
    persons: Vec<[i64; 4]>,
    /// hard hats (their wearer's face is blurred too, even when the person box was missed)
    hats: Vec<[i64; 4]>,
    /// the ship data shown on this frame
    ship: Option<vg360_nmea::View>,
}

/// One export of a clip.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Export {
    pub by: String,
    pub at: String,
    pub sha256: String,
}

/// What the index keeps about a pack (the pack itself holds the frames and the manifest).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClipMeta {
    pub id: String,
    pub camera: String,
    pub rule: String,
    pub alert_id: String,
    pub t: f64,
    pub seconds: f64,
    pub frames: usize,
    pub bytes: usize,
    pub sha256: String,
    pub created_at: String,
    pub created_unix: f64,
    #[serde(default)]
    pub exports: Vec<Export>,
    #[serde(default)]
    pub deleted_at: Option<String>,
}

pub struct Clips {
    pub cfg: ClipsSection,
    pub dir: PathBuf,
    rings: Mutex<HashMap<String, VecDeque<Frame>>>,
    index: Mutex<BTreeMap<String, ClipMeta>>,
    /// (camera, rule) -> (alert time, clip id, sha) of the last clip, to share it within one window
    last: Mutex<HashMap<(String, String), (f64, String, String)>>,
}

fn now_unix() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn safe_id(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
}

impl Clips {
    /// `dir`: `<state>/evidence/clips`; the index of earlier packs is read from it.
    pub fn new(dir: PathBuf, cfg: ClipsSection) -> Clips {
        let _ = std::fs::create_dir_all(&dir);
        let index: BTreeMap<String, ClipMeta> =
            std::fs::read_to_string(dir.join("index.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Clips { cfg, dir, rings: Mutex::new(HashMap::new()), index: Mutex::new(index), last: Mutex::new(HashMap::new()) }
    }

    fn save_index(&self, index: &BTreeMap<String, ClipMeta>) {
        let tmp = self.dir.join("index.json.tmp");
        if let Ok(s) = serde_json::to_string_pretty(index) {
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join("index.json"));
            }
        }
    }

    pub fn path(&self, id: &str) -> Option<PathBuf> {
        (id == safe_id(id) && !id.is_empty()).then(|| self.dir.join(format!("{id}.zip")))
    }

    pub fn meta(&self, id: &str) -> Option<ClipMeta> {
        lk(&self.index).get(id).cloned()
    }

    pub fn list(&self) -> Vec<ClipMeta> {
        let mut v: Vec<ClipMeta> = lk(&self.index).values().cloned().collect();
        v.sort_by(|a, b| b.t.total_cmp(&a.t));
        v
    }

    /// Keep this analysed frame (and its person and hard-hat boxes) in the camera's ring.
    pub fn record(&self, camera: &str, t: f64, rgb: &Rgb, tracks: &Value, ship: Option<vg360_nmea::View>) {
        let boxes = |cls: &str| -> Vec<[i64; 4]> {
            tracks
                .as_array()
                .into_iter()
                .flatten()
                .filter(|o| o["cls"].as_str().is_some_and(|c| c.eq_ignore_ascii_case(cls)))
                .filter_map(|o| serde_json::from_value::<[i64; 4]>(o["box"].clone()).ok())
                .collect()
        };
        let persons = boxes("person");
        let hats = boxes("hardhat");
        let keep = self.cfg.longest() + 0.5;
        let mut rings = lk(&self.rings);
        let r = rings.entry(camera.to_string()).or_default();
        // a jump back in time (a restarted file source, a camera clock reset) starts a new ring
        if r.back().is_some_and(|f| t < f.t) {
            r.clear();
        }
        r.push_back(Frame { t, rgb: Arc::new(Rgb { w: rgb.w, h: rgb.h, data: rgb.data.clone() }), persons, hats, ship });
        while r.front().is_some_and(|f| t - f.t > keep) || r.len() > 240 {
            r.pop_front();
        }
    }

    /// The clip for a raised alert at `t` on `camera`: written and sealed now, or the clip of the same rule
    /// on the same camera that already covers this moment. Returns (clip id, pack SHA-256).
    #[allow(clippy::too_many_arguments)]
    pub fn for_alert(
        &self,
        app: &App,
        camera: &str,
        rule: &str,
        alert_id: &str,
        t: f64,
        zone: &str,
        inside: &Value,
    ) -> Option<(String, String)> {
        let secs = self.cfg.seconds_for(rule);
        let key = (camera.to_string(), rule.to_string());
        if let Some((t0, id, sha)) = lk(&self.last).get(&key) {
            if t >= *t0 && t - *t0 < secs {
                return Some((id.clone(), sha.clone()));
            }
        }
        type Kept = (f64, Arc<Rgb>, Vec<[i64; 4]>, Vec<[i64; 4]>, Option<vg360_nmea::View>);
        let frames: Vec<Kept> = lk(&self.rings)
            .get(camera)?
            .iter()
            .filter(|f| f.t <= t + 1e-6 && t - f.t <= secs + 1e-6)
            .map(|f| (f.t, f.rgb.clone(), f.persons.clone(), f.hats.clone(), f.ship.clone()))
            .collect();
        let (_, key_rgb, ..) = frames.last()?.clone();
        let id = safe_id(&format!("clip-{camera}-{rule}-{}", (t * 1000.0).round() as i64));
        let row = app.gate.rows.iter().find(|r| r.id == rule);
        let mut zip = ZipWriter::default();
        let mut listed = Vec::with_capacity(frames.len());
        for (n, (ft, rgb, persons, hats, ship)) in frames.iter().enumerate() {
            let jpg = crate::live::jpeg(rgb, self.cfg.quality);
            let name = format!("frames/{n:03}.jpg");
            let mut f = json!({"file": name, "t": ft, "width": rgb.w, "height": rgb.h, "persons": persons,
                               "hardhats": hats, "sha256": sha256_hex(&jpg)});
            if let Some(s) = ship {
                f["ship"] = json!(s);
                f["ship_text"] = json!(s.caption());
            }
            listed.push(f);
            zip.add(&name, &jpg);
        }
        let key_jpg = crate::live::jpeg(&key_rgb, 95);
        zip.add("key.jpg", &key_jpg);
        let manifest = json!({
            "clip": id, "camera": camera, "rule": rule, "alert": alert_id, "t": t, "seconds": secs,
            "rule_version": row.and_then(|r| r.version), "rule_config_sha256": app.gate.config_sha256,
            "rule_armed": row.map(|r| r.armed), "zone": zone, "inside": inside,
            "frames": listed, "key_frame": {"file": "key.jpg", "sha256": sha256_hex(&key_jpg)},
            "sealed": "raw: no blur; exports blur the head band of every person",
        });
        zip.add("manifest.json", serde_json::to_string_pretty(&manifest).unwrap_or_default().as_bytes());
        let bytes = zip.finish();
        let sha = sha256_hex(&bytes);
        let path = self.path(&id)?;
        // created once: an existing pack is never overwritten
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes));
        if let Err(e) = written {
            eprintln!("clip {id}: not written ({e})");
            return None;
        }
        let meta = ClipMeta {
            id: id.clone(),
            camera: camera.into(),
            rule: rule.into(),
            alert_id: alert_id.into(),
            t,
            seconds: secs,
            frames: frames.len(),
            bytes: bytes.len(),
            sha256: sha.clone(),
            created_at: crate::incidents::now_iso(),
            created_unix: now_unix(),
            exports: vec![],
            deleted_at: None,
        };
        app.evidence.seal(
            "clips",
            &id,
            camera,
            "clip-sealed",
            json!({"clip": id, "sha256": sha, "bytes": bytes.len(), "frames": frames.len(), "seconds": secs,
                   "camera": camera, "rule": rule, "alert": alert_id, "t": t,
                   "rule_version": row.and_then(|r| r.version), "zone": zone}),
            true,
        );
        {
            let mut ix = lk(&self.index);
            ix.insert(id.clone(), meta);
            self.save_index(&ix);
        }
        lk(&self.last).insert(key, (t, id.clone(), sha.clone()));
        Some((id, sha))
    }

    /// Recompute the pack's SHA-256 against the sealed one.
    pub fn verify(&self, id: &str) -> Value {
        let Some(m) = self.meta(id) else { return json!({"clip": id, "known": false}) };
        if m.deleted_at.is_some() {
            return json!({"clip": id, "known": true, "deleted_at": m.deleted_at, "sealed_sha256": m.sha256,
                          "verified": Value::Null, "note": "pack deleted under the retention policy; the sealed record remains"});
        }
        let Some(p) = self.path(id) else { return json!({"clip": id, "known": false}) };
        match std::fs::read(&p) {
            Ok(b) => {
                let now = sha256_hex(&b);
                json!({"clip": id, "known": true, "sealed_sha256": m.sha256, "sha256_now": now, "verified": now == m.sha256})
            }
            Err(e) => json!({"clip": id, "known": true, "sealed_sha256": m.sha256, "verified": false, "error": e.to_string()}),
        }
    }

    /// The sealed pack's entries (name -> bytes), after checking its hash.
    fn open(&self, id: &str) -> Result<(ClipMeta, BTreeMap<String, Vec<u8>>), (StatusCode, String)> {
        let m = self.meta(id).ok_or((StatusCode::NOT_FOUND, format!("no clip {id}")))?;
        if m.deleted_at.is_some() {
            return Err((StatusCode::GONE, format!("clip {id} was deleted under the retention policy")));
        }
        let p = self.path(id).ok_or((StatusCode::NOT_FOUND, format!("no clip {id}")))?;
        let b = std::fs::read(&p).map_err(|e| (StatusCode::NOT_FOUND, e.to_string()))?;
        if sha256_hex(&b) != m.sha256 {
            return Err((StatusCode::CONFLICT, format!("clip {id} does not match its sealed hash")));
        }
        Ok((m, read_zip(&b).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?))
    }

    pub fn frame(&self, id: &str, n: usize) -> Result<Vec<u8>, (StatusCode, String)> {
        let (_, files) = self.open(id)?;
        files.get(&format!("frames/{n:03}.jpg")).cloned().ok_or((StatusCode::NOT_FOUND, format!("no frame {n}")))
    }

    pub fn manifest(&self, id: &str) -> Result<Value, (StatusCode, String)> {
        let (_, files) = self.open(id)?;
        serde_json::from_slice(files.get("manifest.json").map(Vec::as_slice).unwrap_or_default())
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
    }

    /// An export: the frames with every person's head band blurred, logged with who and the export's hash.
    pub fn export(&self, app: &App, id: &str, who: &str) -> Result<(String, Vec<u8>), (StatusCode, String)> {
        let (m, files) = self.open(id)?;
        let manifest: Value = serde_json::from_slice(files.get("manifest.json").map(Vec::as_slice).unwrap_or_default())
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut zip = ZipWriter::default();
        let mut listed = vec![];
        let mut blurred_regions = 0;
        for f in manifest["frames"].as_array().into_iter().flatten() {
            let name = f["file"].as_str().unwrap_or("");
            let jpg = files.get(name).ok_or((StatusCode::INTERNAL_SERVER_ERROR, format!("pack lacks {name}")))?;
            let img = image::load_from_memory(jpg).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?.to_rgb8();
            let (w, h) = (img.width() as usize, img.height() as usize);
            let mut rgb = Rgb { w, h, data: img.into_raw() };
            let persons: Vec<[i64; 4]> = serde_json::from_value(f["persons"].clone()).unwrap_or_default();
            let hats: Vec<[i64; 4]> = serde_json::from_value(f["hardhats"].clone()).unwrap_or_default();
            for p in &persons {
                blurred_regions += usize::from(blur_head(&mut rgb, p));
            }
            for h in &hats {
                blurred_regions += usize::from(blur_box(&mut rgb, &under_hat(h)));
            }
            let out = crate::live::jpeg(&rgb, self.cfg.quality);
            let mut e = json!({"file": name, "t": f["t"], "persons": persons, "hardhats": hats, "sha256": sha256_hex(&out)});
            for k in ["ship", "ship_text"] {
                if !f[k].is_null() {
                    e[k] = f[k].clone();
                }
            }
            listed.push(e);
            zip.add(name, &out);
        }
        let at = crate::incidents::now_iso();
        let export_manifest = json!({
            "clip": id, "camera": m.camera, "rule": m.rule, "alert": m.alert_id, "t": m.t,
            "sealed_sha256": m.sha256, "exported_by": who, "exported_at": at,
            "blur": "mosaic over every person's head band (vg360_core::geometry::head_band) and every hard hat with the face below it, 10 % margin",
            "blurred_regions": blurred_regions, "frames": listed,
            "note": "derived from the sealed pack; the sealed pack itself is unblurred and unchanged",
        });
        zip.add("manifest.json", serde_json::to_string_pretty(&export_manifest).unwrap_or_default().as_bytes());
        zip.add("play.html", player_html(id, &listed).as_bytes());
        let bytes = zip.finish();
        let sha = sha256_hex(&bytes);
        {
            let mut ix = lk(&self.index);
            if let Some(e) = ix.get_mut(id) {
                e.exports.push(Export { by: who.into(), at: at.clone(), sha256: sha.clone() });
            }
            self.save_index(&ix);
        }
        app.evidence.seal(
            "clips",
            id,
            &m.camera,
            "clip-exported",
            json!({"clip": id, "by": who, "at": at, "export_sha256": sha, "sealed_sha256": m.sha256,
                   "blurred_regions": blurred_regions}),
            false,
        );
        Ok((format!("{id}-export.zip"), bytes))
    }

    /// Delete packs past retention that no open incident cites. Returns the deleted ids.
    pub fn sweep(&self, app: &App, now: f64) -> Vec<String> {
        let held: std::collections::BTreeSet<String> = lk(&app.incidents.store)
            .values()
            .filter(|i| !i.state.terminal())
            .flat_map(|i| i.alerts.iter().filter_map(|a| a.clip.clone()))
            .collect();
        let limit = self.cfg.retention_days * 86_400.0;
        let mut gone = vec![];
        let mut ix = lk(&self.index);
        for m in ix.values_mut() {
            if m.deleted_at.is_none() && now - m.created_unix > limit && !held.contains(&m.id) {
                if let Some(p) = self.path(&m.id) {
                    let _ = std::fs::remove_file(p);
                }
                m.deleted_at = Some(crate::incidents::now_iso());
                gone.push((m.id.clone(), m.camera.clone(), m.sha256.clone()));
            }
        }
        if !gone.is_empty() {
            self.save_index(&ix);
        }
        drop(ix);
        for (id, camera, sha) in &gone {
            app.evidence.seal(
                "clips",
                id,
                camera,
                "clip-deleted",
                json!({"clip": id, "sealed_sha256": sha, "reason": format!("retention: older than {} days, no open incident", self.cfg.retention_days)}),
                false,
            );
        }
        gone.into_iter().map(|(id, _, _)| id).collect()
    }

    /// When a pack is due for deletion, or why it is held.
    pub fn retention(&self, app: &App, m: &ClipMeta) -> String {
        if let Some(d) = &m.deleted_at {
            return format!("deleted {d} (retention); the sealed record and hash remain");
        }
        let open: Vec<String> = lk(&app.incidents.store)
            .values()
            .filter(|i| !i.state.terminal() && i.alerts.iter().any(|a| a.clip.as_deref() == Some(&m.id)))
            .map(|i| i.id.clone())
            .collect();
        let days_left = self.cfg.retention_days - (now_unix() - m.created_unix) / 86_400.0;
        if !open.is_empty() {
            format!("held while incident {} is open ({:.0} days of retention left)", open.join(", "), days_left.max(0.0))
        } else {
            format!("kept {:.0} more days ({} days retention)", days_left.max(0.0), self.cfg.retention_days)
        }
    }
}

/// Mosaic over the head band of person box `p` (with a 10 % margin), clamped to the frame. False if empty.
pub fn blur_head(rgb: &mut Rgb, p: &[i64; 4]) -> bool {
    blur_box(rgb, &vg360_engine::vg360_core::geometry::head_band(p))
}

/// A hard hat's box grown to its wearer's face: half as wide again on each side, and twice its height below it.
pub fn under_hat(h: &[i64; 4]) -> [i64; 4] {
    let (w, ht) = (h[2] - h[0], h[3] - h[1]);
    [h[0] - w / 2, h[1], h[2] + w / 2, h[3] + 2 * ht]
}

/// Mosaic over box `b` (with a 10 % margin), clamped to the frame. False if empty.
pub fn blur_box(rgb: &mut Rgb, b: &[i64; 4]) -> bool {
    let (mx, my) = ((b[2] - b[0]) / 10 + 1, (b[3] - b[1]) / 10 + 1);
    let x0 = (b[0] - mx).clamp(0, rgb.w as i64) as usize;
    let x1 = (b[2] + mx).clamp(0, rgb.w as i64) as usize;
    let y0 = (b[1] - my).clamp(0, rgb.h as i64) as usize;
    let y1 = (b[3] + my).clamp(0, rgb.h as i64) as usize;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    // blocks of at least 8 px and a fifth of the band, so a face is never recognisable
    let block = ((x1 - x0).max(y1 - y0) / 5).max(8);
    for by in (y0..y1).step_by(block) {
        for bx in (x0..x1).step_by(block) {
            let (ey, ex) = ((by + block).min(y1), (bx + block).min(x1));
            let mut sum = [0u64; 3];
            let n = ((ey - by) * (ex - bx)) as u64;
            for y in by..ey {
                for x in bx..ex {
                    let i = (y * rgb.w + x) * 3;
                    for c in 0..3 {
                        sum[c] += u64::from(rgb.data[i + c]);
                    }
                }
            }
            let avg = sum.map(|s| (s / n) as u8);
            for y in by..ey {
                for x in bx..ex {
                    let i = (y * rgb.w + x) * 3;
                    rgb.data[i..i + 3].copy_from_slice(&avg);
                }
            }
        }
    }
    true
}

fn player_html(id: &str, frames: &[Value]) -> String {
    let list: Vec<Value> = frames.iter().map(|f| json!({"file": f["file"], "t": f["t"], "ship": f["ship_text"]})).collect();
    format!(
        r#"<!doctype html><meta charset="utf-8"><title>{id}</title>
<style>body{{background:#0e1116;color:#e6edf3;font:14px system-ui;margin:24px}}img{{max-width:100%;border-radius:6px}}</style>
<h1>{id}</h1><p>Exported evidence clip: every person's head band is blurred. The sealed original is unblurred and unchanged.</p>
<img id="f"><p id="s"></p><p id="c"></p>
<script>const F={frames};let i=0;function s(){{const f=F[i];document.getElementById('f').src=f.file;document.getElementById('c').textContent=(i+1)+' / '+F.length+' · t '+f.t;document.getElementById('s').textContent=f.ship||'';const n=F[(i+1)%F.length];const d=i+1<F.length?Math.max(40,(n.t-f.t)*1000):1200;i=(i+1)%F.length;setTimeout(s,d)}}s();</script>"#,
        id = id,
        frames = Value::Array(list)
    )
}

// ------------------------------------------------------------------ a minimal zip (stored entries)

#[derive(Default)]
struct ZipWriter {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl ZipWriter {
    /// Add an entry, stored (JPEGs do not compress further). Fixed timestamp: the pack's bytes depend only on
    /// its content.
    fn add(&mut self, name: &str, data: &[u8]) {
        let crc = crc32fast::hash(data);
        let offset = self.out.len() as u32;
        let (n, len) = (name.len() as u16, data.len() as u32);
        let common = |v: &mut Vec<u8>| {
            v.extend(20u16.to_le_bytes()); // version needed
            v.extend(0x0800u16.to_le_bytes()); // UTF-8 names
            v.extend(0u16.to_le_bytes()); // stored
            v.extend(0u16.to_le_bytes()); // time
            v.extend(0x0021u16.to_le_bytes()); // date 1980-01-01
            v.extend(crc.to_le_bytes());
            v.extend(len.to_le_bytes());
            v.extend(len.to_le_bytes());
            v.extend(n.to_le_bytes());
            v.extend(0u16.to_le_bytes()); // extra
        };
        self.out.extend(0x0403_4b50u32.to_le_bytes());
        common(&mut self.out);
        self.out.extend(name.as_bytes());
        self.out.extend(data);
        self.central.extend(0x0201_4b50u32.to_le_bytes());
        self.central.extend(20u16.to_le_bytes()); // version made by
        common(&mut self.central);
        self.central.extend([0u8; 8]); // comment len, disk, internal attrs, external attrs (part)
        self.central.extend([0u8; 2]);
        self.central.extend(offset.to_le_bytes());
        self.central.extend(name.as_bytes());
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.out.len() as u32;
        let cd_len = self.central.len() as u32;
        self.out.extend(&self.central);
        self.out.extend(0x0605_4b50u32.to_le_bytes());
        self.out.extend([0u8; 4]);
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(cd_len.to_le_bytes());
        self.out.extend(cd_offset.to_le_bytes());
        self.out.extend(0u16.to_le_bytes());
        self.out
    }
}

/// Read a zip of stored entries (the packs this module writes), checking every CRC.
fn read_zip(b: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let u16_at = |i: usize| b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |i: usize| b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let mut files = BTreeMap::new();
    let mut i = 0;
    while u32_at(i) == Some(0x0403_4b50) {
        let bad = || format!("damaged pack at byte {i}");
        if u16_at(i + 8).ok_or_else(bad)? != 0 {
            return Err("compressed entries are not expected in a pack".into());
        }
        let crc = u32_at(i + 14).ok_or_else(bad)?;
        let len = u32_at(i + 18).ok_or_else(bad)? as usize;
        let n = u16_at(i + 26).ok_or_else(bad)? as usize;
        let extra = u16_at(i + 28).ok_or_else(bad)? as usize;
        let name = std::str::from_utf8(b.get(i + 30..i + 30 + n).ok_or_else(bad)?).map_err(|e| e.to_string())?.to_string();
        let start = i + 30 + n + extra;
        let data = b.get(start..start + len).ok_or_else(bad)?;
        if crc32fast::hash(data) != crc {
            return Err(format!("{name}: CRC mismatch"));
        }
        files.insert(name, data.to_vec());
        i = start + len;
    }
    Ok(files)
}

// ------------------------------------------------------------------ HTTP

type AppRef = crate::AppRef;

fn fail((s, m): (StatusCode, String)) -> Response {
    crate::err(s, m)
}

pub async fn api_list(axum::Extension(app): axum::Extension<AppRef>) -> Json<Value> {
    Json(json!({"clips": app.clips.list(), "retention_days": app.clips.cfg.retention_days, "seconds": app.clips.cfg.seconds}))
}

pub async fn api_get(axum::Extension(app): axum::Extension<AppRef>, Path(id): Path<String>) -> Response {
    let Some(m) = app.clips.meta(&id) else { return crate::err(StatusCode::NOT_FOUND, format!("no clip {id}")) };
    let manifest = app.clips.manifest(&id).ok();
    Json(json!({"clip": m, "retention": app.clips.retention(&app, &m), "manifest": manifest})).into_response()
}

pub async fn api_verify(axum::Extension(app): axum::Extension<AppRef>, Path(id): Path<String>) -> Json<Value> {
    Json(app.clips.verify(&id))
}

pub async fn api_frame(axum::Extension(app): axum::Extension<AppRef>, Path((id, n)): Path<(String, usize)>) -> Response {
    match app.clips.frame(&id, n) {
        Ok(b) => ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=3600")], b).into_response(),
        Err(e) => fail(e),
    }
}

/// POST /api/clips/{id}/export (operator and above): a blurred copy, logged.
pub async fn api_export(
    axum::Extension(app): axum::Extension<AppRef>,
    axum::Extension(who): axum::Extension<crate::auth::Identity>,
    Path(id): Path<String>,
) -> Response {
    let app2 = app.clone();
    let name = who.name.clone();
    match tokio::task::spawn_blocking(move || app2.clips.export(&app2, &id, &name)).await {
        Ok(Ok((file, bytes))) => (
            [
                (header::CONTENT_TYPE, "application/zip".to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => crate::err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// The retention sweep: at start and then hourly.
pub fn start_sweeper(app: AppRef) {
    let _ = std::thread::Builder::new().name("vg360 clip retention".into()).spawn(move || loop {
        let gone = app.clips.sweep(&app, now_unix());
        if !gone.is_empty() {
            eprintln!("clips: {} pack(s) past retention deleted; sealed records remain", gone.len());
        }
        std::thread::sleep(std::time::Duration::from_secs(3600));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_round_trip_and_crc() {
        let mut z = ZipWriter::default();
        z.add("a.txt", b"hello");
        z.add("frames/000.jpg", &[0xff, 0xd8, 1, 2, 3]);
        let b = z.finish();
        let f = read_zip(&b).unwrap();
        assert_eq!(f["a.txt"], b"hello");
        assert_eq!(f["frames/000.jpg"], vec![0xff, 0xd8, 1, 2, 3]);
        // deterministic: same content, same bytes
        let mut z2 = ZipWriter::default();
        z2.add("a.txt", b"hello");
        z2.add("frames/000.jpg", &[0xff, 0xd8, 1, 2, 3]);
        assert_eq!(z2.finish(), b);
        // a flipped byte is caught
        let mut bad = b.clone();
        let pos = b.windows(5).position(|w| w == b"hello").unwrap();
        bad[pos] ^= 1;
        assert!(read_zip(&bad).unwrap_err().contains("CRC"));
    }

    #[test]
    fn the_player_shows_each_frames_ship_data() {
        let h = player_html(
            "c",
            &[json!({"file": "frames/000.jpg", "t": 1.0, "ship_text": "Roll +3.8\u{b0}"}), json!({"file": "x", "t": 2.0})],
        );
        assert!(h.contains("Roll +3.8\u{b0}") && h.contains(r#""ship":null"#), "{h}");
    }

    #[test]
    fn the_blur_covers_the_head_band_and_destroys_detail() {
        // a checkerboard frame: high detail everywhere
        let (w, h) = (200usize, 160usize);
        let mut rgb = Rgb { w, h, data: vec![0; w * h * 3] };
        for y in 0..h {
            for x in 0..w {
                let v = if (x + y) % 2 == 0 { 255 } else { 0 };
                rgb.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let person = [60, 40, 110, 150];
        assert!(blur_head(&mut rgb, &person));
        let band = vg360_engine::vg360_core::geometry::head_band(&person);
        // inside the band, neighbouring pixels within a block are now equal (no checkerboard left)
        let mut same = 0;
        let mut total = 0;
        for y in band[1].max(0) as usize..band[3] as usize {
            for x in band[0] as usize..(band[2] as usize - 1) {
                total += 1;
                same += usize::from(rgb.data[(y * w + x) * 3] == rgb.data[(y * w + x + 1) * 3]);
            }
        }
        assert!(same as f64 / total as f64 > 0.85, "{same}/{total}");
        // well below the band (the legs) is untouched
        let y = 140usize;
        assert_ne!(rgb.data[(y * w + 80) * 3], rgb.data[(y * w + 81) * 3]);
        // a person box off the frame blurs nothing
        assert!(!blur_head(&mut rgb, &[500, 500, 600, 700]));
    }
}
