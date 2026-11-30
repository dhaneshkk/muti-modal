//! A whole site: tag calibration → GA alignment (drawing → tag frame similarity) → cameras in the GA
//! metric frame → per-camera GA refinement (kept only when the camera still agrees with its tags) →
//! coverage → twin camera records (`vg360.twin-cameras/v1`, the notebook's `twin_cameras.json`) and the
//! overlays an HSE engineer checks before confirming each calibration.
use crate::calibrate::{calibrate_with_tags, Frames, SiteResult};
use crate::coverage::{coverage_raster, coverage_summary, round};
use crate::ga::{align_ga_to_tags, refine_on_ga, transform_cam, Model};
use crate::geom::{ground_homography, ypr_from_r, Cam, V2, V3};
use crate::tags::{tag_corners_world, tag_world_axes, GateCfg, Mount, TagMeta, TagPose};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub struct Options {
    pub holdout_frac: f64,
    pub gate: GateCfg,
    pub min_person_px: f64,
    pub coverage_cell_m: f64,
    /// refine each camera on the GA lines after the alignment
    pub ga_refine: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { holdout_frac: 0.25, gate: GateCfg::default(), min_person_px: 48.0, coverage_cell_m: 0.10, ga_refine: true }
    }
}

pub struct CameraOut {
    pub cam: Cam,
    pub record: Value,
    pub median: Vec<u8>,
    pub lines: Vec<[f64; 4]>,
}

pub struct SiteOut {
    pub model: Model,
    pub cameras: BTreeMap<String, CameraOut>,
    pub site: Value,
    pub report: Value,
}

/// `zones` of a GA drawing (drawing units) → metres in the calibrated plan frame. Each zone:
/// `{id, name?, rules: ["red" | "height" | "lift" | …] (twin rule ids) or noun: "restricted-area",
/// cameras?: [GA camera ids], polygon: [[x, y], …] | center: [x, y] + r}`.
pub fn ga_zones_m(ga: &Value, m_per_du: f64) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    for (i, z) in ga["zones"].as_array().into_iter().flatten().enumerate() {
        let id = z["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("GA-Z{:02}", i + 1));
        let poly: Vec<[f64; 2]> = if let Some(p) = z["polygon"].as_array() {
            p.iter()
                .map(|q| Some([q[0].as_f64()? * m_per_du, q[1].as_f64()? * m_per_du]))
                .collect::<Option<_>>()
                .ok_or(format!("GA zone {id}: bad polygon"))?
        } else if let (Some(cx), Some(cy), Some(r)) = (z["center"][0].as_f64(), z["center"][1].as_f64(), z["r"].as_f64()) {
            (0..24)
                .map(|k| {
                    let a = k as f64 * std::f64::consts::TAU / 24.0;
                    [(cx + r * a.cos()) * m_per_du, (cy + r * a.sin()) * m_per_du]
                })
                .collect()
        } else {
            return Err(format!("GA zone {id}: needs polygon or center + r"));
        };
        if poly.len() < 3 {
            return Err(format!("GA zone {id}: fewer than 3 corners"));
        }
        let mut rules: Vec<Value> = z["rules"].as_array().cloned().unwrap_or_default();
        if rules.is_empty() && z["rules"].is_string() {
            rules.push(z["rules"].clone());
        }
        out.push(json!({"id": id, "name": z["name"].as_str().unwrap_or(""), "rules": rules, "noun": z["noun"],
                        "cameras": z["cameras"].as_array().cloned().unwrap_or_default(),
                        "polygon_m": poly.iter().map(|p| [round(p[0], 3), round(p[1], 3)]).collect::<Vec<_>>()}));
    }
    Ok(out)
}

pub fn tag_meta(ga: &Value) -> Result<BTreeMap<u32, TagMeta>, String> {
    let tags = ga["apriltags"]
        .as_array()
        .ok_or("GA JSON: the AprilTag calibration needs an \"apriltags\" list: [{id, size_m, mount: flat|upright}]")?;
    tags.iter()
        .map(|t| {
            let id = t["id"].as_u64().ok_or("apriltags: id")? as u32;
            let size = t["size_m"].as_f64().ok_or("apriltags: size_m")?;
            let mount = match t["mount"].as_str().unwrap_or("flat") {
                "flat" => Mount::Flat,
                "upright" => Mount::Upright,
                m => return Err(format!("apriltags {id}: mount {m:?} (flat | upright)")),
            };
            Ok((id, TagMeta { size, mount }))
        })
        .collect()
}

fn tag_rms(cam: &Cam, tags: &BTreeMap<u32, TagPose>, meta: &BTreeMap<u32, TagMeta>, obs: &BTreeMap<u32, [V2; 4]>) -> f64 {
    let mut e = vec![];
    for (t, cor) in obs {
        if let Some(p) = tags.get(t) {
            for (q, c) in tag_corners_world(&meta[t], p).iter().zip(cor) {
                e.push((cam.project(q).0 - c).norm_squared());
            }
        }
    }
    if e.is_empty() {
        f64::NAN
    } else {
        (e.iter().sum::<f64>() / e.len() as f64).sqrt()
    }
}

fn m3json(m: &crate::geom::M3, d: i32) -> Value {
    json!((0..3).map(|i| (0..3).map(|j| round(m[(i, j)], d)).collect::<Vec<_>>()).collect::<Vec<_>>())
}

/// Run the whole site.
pub fn calibrate_site(ga: &Value, frames: &BTreeMap<String, Frames>, o: &Options) -> Result<SiteOut, String> {
    let meta = tag_meta(ga)?;
    let res: SiteResult = calibrate_with_tags(frames, &meta, o.holdout_frac, &o.gate)?;
    let model_du = Model::from_ga(ga, 1.0)?;
    let use_ga = !model_du.outline.is_empty() && model_du.mounts.len() >= 2;
    let mut cams: BTreeMap<String, Cam> = res.cameras.iter().map(|(c, r)| (c.clone(), r.cam.clone())).collect();
    let mut tags = res.tags.clone();
    let mut report = json!({"reference_tag": res.reference_tag, "holdout_tags": res.holdout, "unlinked_cameras": res.unlinked,
                            "checkpoints": res.checkpoints});
    if use_ga && cams.keys().filter(|c| model_du.mounts.contains_key(*c)).count() < 2 {
        return Err(format!(
            "only {:?} could be placed from the AprilTags (not linked to the reference tag: {:?}); GA alignment needs ≥ 2 placed cameras with mast marks — add tags that two cameras both see, or include the camera that links them",
            cams.keys().collect::<Vec<_>>(),
            res.unlinked
        ));
    }
    let model = if use_ga {
        let lines: BTreeMap<String, Vec<[f64; 4]>> = res.cameras.iter().map(|(c, r)| (c.clone(), r.lines.clone())).collect();
        let al = align_ga_to_tags(&cams, &lines, &model_du)?;
        for c in cams.values_mut() {
            *c = transform_cam(c, &al.r2, &al.t);
        }
        let th = al.r2[(1, 0)].atan2(al.r2[(0, 0)]);
        for (_, p) in tags.iter_mut() {
            let xy = al.r2 * p.c.xy() + al.t;
            *p = TagPose { c: V3::new(xy[0], xy[1], p.c[2]), yaw: p.yaw + th };
        }
        report["ga"] = json!({"scale_m_per_du": al.scale, "alignment_median_px": round(al.median_px, 3), "alignment_match": round(al.match_frac, 3)});
        Model::from_ga(ga, al.scale)?
    } else {
        // no GA drawing: plan frame = reference tag frame turned to the deck axes (ψ)
        let (c, s) = ((-res.deck_yaw).cos(), (-res.deck_yaw).sin());
        let r2 = nalgebra::Matrix2::new(c, -s, s, c);
        for cm in cams.values_mut() {
            *cm = transform_cam(cm, &r2, &V2::zeros());
        }
        for (_, p) in tags.iter_mut() {
            let xy = r2 * p.c.xy();
            *p = TagPose { c: V3::new(xy[0], xy[1], p.c[2]), yaw: p.yaw - res.deck_yaw };
        }
        report["ga"] = Value::Null;
        Model::from_ga(
            &json!({"schema": "vg360.ga-deck/v1", "site": ga["site"], "deck": ga["deck"],
                                "outline": deck_box(&cams), "lines": [], "footprints": [], "camera_mounts": []}),
            1.0,
        )?
    };
    let fit = model.for_fit();
    let mut quality = BTreeMap::new();
    for (cid, cam) in cams.iter_mut() {
        let r = &res.cameras[cid];
        let mut q = json!({"tags_in_fit": r.stats.n_tags, "tag_corner_rms_px": round(r.stats.rms_px, 3), "ga_refined": false,
                           "rms_px": Value::Null, "match_ratio": Value::Null});
        if use_ga && o.ga_refine && !fit.lines.is_empty() {
            let before = tag_rms(cam, &tags, &meta, &res.obs[cid]);
            let rf = refine_on_ga(cam, &r.lines, &fit);
            let after = tag_rms(&rf.cam, &tags, &meta, &res.obs[cid]);
            q["rms_px"] = json!(round(rf.rms_px, 3));
            q["match_ratio"] = json!(round(rf.match_ratio, 3));
            if after <= (1.5 * before).max(before + 0.5) {
                *cam = rf.cam;
                q["ga_refined"] = json!(true);
            }
        }
        quality.insert(cid.clone(), q);
    }
    let cov = coverage_raster(&model, &cams, o.coverage_cell_m, o.min_person_px);
    let sum = coverage_summary(&cov);
    let mut out = BTreeMap::new();
    for (cid, cam) in &cams {
        let r = &res.cameras[cid];
        let k = cam.k();
        let (yaw, pitch, roll) = ypr_from_r(&cam.r);
        let h = ground_homography(&k, &cam.r, &cam.c);
        let hi = h.try_inverse().unwrap_or(h);
        let mut q = quality[cid].clone();
        q["vp_focal_px"] = json!(round(r.vp.f, 1));
        q["vp_pitch_deg"] = json!(round(r.vp.pitch_deg, 2));
        q["vp_roll_deg"] = json!(round(r.vp.roll_deg, 2));
        q["has_vertical_vp"] = json!(r.vp.vertical);
        q["scale_source"] = json!(if use_ga { "apriltags + GA drawing" } else { "apriltags (no GA)" });
        q["ga_scale_m_per_du"] = json!(model.scale_m_per_du);
        q["checkpoints"] = serde_json::to_value(&r.checkpoints).unwrap();
        q["review_reasons"] = json!(r.review_reasons);
        let mut sl = r.lines.clone();
        sl.sort_by(|a, b| crate::vp::seg_len(b).total_cmp(&crate::vp::seg_len(a)));
        sl.truncate(400);
        let record = json!({
            "object_type": "Camera", "id": cid, "site": model.site, "deck": model.deck,
            "ptz_preset": model.mounts.get(cid).and_then(|m| m.preset.clone()),
            "calibration": {
                "state": if r.needs_review() { "NEEDS_REVIEW" } else { "PROPOSED" },
                "method": "LSD lines -> vanishing points -> AprilTag bundle adjustment (+ GA line alignment) [vg360-calib]",
                "image_size": [cam.size.0, cam.size.1],
                "intrinsics": {"f_px": round(cam.f, 2), "cx": k[(0, 2)], "cy": k[(1, 2)], "distortion": "none"},
                "extrinsics": {"position_m": [round(cam.c[0], 3), round(cam.c[1], 3), round(cam.c[2], 3)],
                               "yaw_deg": round(yaw.to_degrees(), 3), "pitch_down_deg": round(pitch.to_degrees(), 3),
                               "roll_deg": round(roll.to_degrees(), 3), "R_world_to_camera": m3json(&cam.r, 6)},
                "homography_plan_to_image": m3json(&(h / h[(2, 2)]), 9),
                "homography_image_to_plan": m3json(&(hi / hi[(2, 2)]), 9),
                "quality": q,
            },
            "coverage": sum.per_camera.get(cid).cloned().unwrap_or(Value::Null),
            "guard_reference": {"lines": sl.iter().map(|s| s.map(|v| round(v, 1))).collect::<Vec<_>>(),
                                "vps": r.vp.vps.iter().map(|v| [round(v[0], 6), round(v[1], 6), round(v[2], 6)]).collect::<Vec<_>>()},
        });
        out.insert(cid.clone(), CameraOut { cam: cam.clone(), record, median: r.median.clone(), lines: r.lines.clone() });
    }
    let mut site = sum.json.clone();
    site["object_type"] = json!("DeckCoverage");
    site["site"] = json!(model.site);
    site["deck"] = json!(model.deck);
    site["cameras"] = json!(out.keys().collect::<Vec<_>>());
    // zones drawn on the GA drawing: in the calibration's own plan frame by construction (no second
    // plan to keep aligned)
    if use_ga {
        site["zones"] = json!(ga_zones_m(ga, model.scale_m_per_du)?);
        site["plan_frame"] = json!({"from": "GA drawing", "m_per_du": model.scale_m_per_du});
    }
    report["tags"] = json!(tags
        .iter()
        .map(|(id, p)| {
            let n = tag_world_axes(meta[id].mount, p.yaw).column(2).into_owned();
            json!({"id": id, "c": [round(p.c[0], 3), round(p.c[1], 3), round(p.c[2], 3)], "yaw_deg": round(p.yaw.to_degrees(), 2),
                   "normal": [round(n[0], 3), round(n[1], 3), round(n[2], 3)]})
        })
        .collect::<Vec<_>>());
    Ok(SiteOut { model, cameras: out, site, report })
}

/// Without a GA drawing: the deck is taken as the box around the cameras' ground footprints.
fn deck_box(cams: &BTreeMap<String, Cam>) -> Value {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for c in cams.values() {
        for (u, v) in [(0.5, 0.95), (0.05, 0.95), (0.95, 0.95), (0.5, 0.6), (0.1, 0.6), (0.9, 0.6)] {
            if let Some(p) = c.ground(&V2::new(u * c.size.0 as f64, v * c.size.1 as f64)) {
                x0 = x0.min(p[0]);
                y0 = y0.min(p[1]);
                x1 = x1.max(p[0]);
                y1 = y1.max(p[1]);
            }
        }
    }
    json!([[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
}

/// The `twin_cameras.json` document.
pub fn twin_cameras(o: &SiteOut) -> Value {
    json!({"schema": "vg360.twin-cameras/v1", "site": o.site,
           "cameras": o.cameras.iter().map(|(c, x)| (c.clone(), x.record.clone())).collect::<serde_json::Map<String, Value>>(),
           "report": o.report})
}

/// Write a site's results to `out`: twin_cameras.json, report.json, reference_<cam>.png (the tamper
/// monitor's background), overlay_<cam>.png, deck_coverage.svg. Returns one summary line per camera and
/// one for the deck.
pub fn write_outputs(s: &SiteOut, out: &std::path::Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let twin = twin_cameras(s);
    let w = |name: &str, data: &[u8]| std::fs::write(out.join(name), data).map_err(|e| format!("{name}: {e}"));
    w("twin_cameras.json", serde_json::to_string_pretty(&twin).unwrap().as_bytes())?;
    w("report.json", serde_json::to_string_pretty(&s.report).unwrap().as_bytes())?;
    let mut lines = vec![];
    for (cid, c) in &s.cameras {
        image::GrayImage::from_raw(c.cam.size.0, c.cam.size.1, c.median.clone())
            .ok_or("median size")?
            .save(out.join(format!("reference_{cid}.png")))
            .map_err(|e| e.to_string())?;
        crate::overlay::camera_overlay(&c.median, &c.cam, &c.lines, &s.model)
            .save(out.join(format!("overlay_{cid}.png")))
            .map_err(|e| e.to_string())?;
        let q = &c.record["calibration"];
        lines.push(format!(
            "[{cid}] {} · f {:.1} px · {} tags, corner RMS {} px · GA line match {} · coverage {} m²{}",
            q["state"].as_str().unwrap_or(""),
            c.cam.f,
            q["quality"]["tags_in_fit"],
            q["quality"]["tag_corner_rms_px"],
            q["quality"]["match_ratio"],
            c.record["coverage"]["coverage_m2"],
            q["quality"]["review_reasons"]
                .as_array()
                .filter(|a| !a.is_empty())
                .map(|a| format!(" · review: {}", a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; ")))
                .unwrap_or_default()
        ));
    }
    let title = format!("{} {}", s.model.site, s.model.deck);
    w("deck_coverage.svg", crate::overlay::plan_svg(&s.model, &twin, &title).as_bytes())?;
    lines.push(format!(
        "deck: walkable {} m², covered {:.1} %, {} blind spot(s)",
        s.site["walkable_m2"],
        s.site["covered_fraction"].as_f64().unwrap_or(0.0) * 100.0,
        s.site["blind_spots"].as_array().map(|a| a.len()).unwrap_or(0)
    ));
    if let Some(u) = s.report["unlinked_cameras"].as_array().filter(|u| !u.is_empty()) {
        lines.push(format!(
            "NOT calibrated (no tag shared with the other cameras): {}; lay a tag where it and a calibrated camera both see it, then run again",
            u.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(lines)
}

/// Snapshot folders (one per camera, named by its GA camera id) → frames.
pub fn load_frames(dir: &std::path::Path) -> Result<BTreeMap<String, Frames>, String> {
    let mut out = BTreeMap::new();
    let mut cams: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    cams.sort();
    for c in cams {
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&c)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "bmp"))
            })
            .collect();
        files.sort();
        if files.is_empty() {
            continue;
        }
        let (mut frames, mut w, mut h) = (vec![], 0, 0);
        for f in &files {
            let g = image::open(f).map_err(|e| format!("{}: {e}", f.display()))?.to_luma8();
            if frames.is_empty() {
                (w, h) = (g.width() as usize, g.height() as usize);
            } else if (g.width() as usize, g.height() as usize) != (w, h) {
                return Err(format!("{}: size differs from the camera's other snapshots", f.display()));
            }
            frames.push(g.into_raw());
        }
        out.insert(c.file_name().unwrap().to_string_lossy().to_string(), Frames { w, h, frames });
    }
    if out.is_empty() {
        return Err(format!("{}: no camera folders with snapshots", dir.display()));
    }
    Ok(out)
}

/// The command line of `vg360-calib` (also `vg360-server calibrate`): args after the subcommand.
pub fn cli(args: &[String]) -> Result<(), String> {
    let usage = "usage: calibrate --ga ga_deck.json --frames DIR --out OUT [--no-ga-refine] [--min-person-px 48]";
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let ga_p = arg("--ga").ok_or(usage)?;
    let ga: Value = serde_json::from_str(&std::fs::read_to_string(&ga_p).map_err(|e| format!("{ga_p}: {e}"))?)
        .map_err(|e| format!("{ga_p}: {e}"))?;
    let frames = load_frames(std::path::Path::new(&arg("--frames").ok_or(usage)?))?;
    let out = std::path::PathBuf::from(arg("--out").ok_or(usage)?);
    let mut o = Options { ga_refine: !args.iter().any(|a| a == "--no-ga-refine"), ..Options::default() };
    if let Some(p) = arg("--min-person-px") {
        o.min_person_px = p.parse().map_err(|_| "--min-person-px: a number")?;
    }
    let t0 = std::time::Instant::now();
    let s = calibrate_site(&ga, &frames, &o)?;
    for l in write_outputs(&s, &out)? {
        eprintln!("{l}");
    }
    eprintln!("{:.1} s -> {}", t0.elapsed().as_secs_f64(), out.display());
    Ok(())
}
