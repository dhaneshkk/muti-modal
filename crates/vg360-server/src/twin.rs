//! The Rig Twin (test_clifford's deck-plan editor, `vg360_twin: 1` JSON): cameras with their pose on the
//! deck (position, mount height, heading, tilt, field of view, resolution) and zones drawn on the plan with
//! the rules switched on for them. Applying a twin gives every configured camera that names a twin camera
//! (`twin_camera = "C5"` in site.toml) its deck model and the deck zones it watches, so `in` and `near` are
//! measured on the deck in millimetres (`vg360_core::deck`) instead of in image pixels.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use vg360_engine::vg360_core::deck::deck_zone;
use vg360_engine::CameraSite;

/// Twin zone rule -> zone noun of the IOGP rules (iogp-editor's catalogue). Overridable in site.toml
/// (`[twin.zone_nouns]`).
pub fn default_nouns() -> BTreeMap<String, String> {
    [("red", "restricted-area"), ("height", "height-zone"), ("lift", "drop-zone"), ("clear", "keep-clear")]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

pub struct Applied {
    pub sites: Vec<(String, CameraSite)>,
    pub cameras: usize,
    pub zones: usize,
    pub rules_on: usize,
    pub calibrations: Vec<(String, Value)>,
}

/// How a camera's twin zones are placed: as drawn (the twin's plan is the camera's), moved by a rigid
/// transform (θ, tx, ty) into the calibration's GA frame, or not at all (the plans do not agree).
#[derive(Clone, Copy, Debug)]
pub enum ZoneFrame {
    Twin,
    Moved([f64; 3]),
    Off,
}

/// `links`: (site camera name, twin camera id); `frames`: per site camera (missing: as drawn).
pub fn apply(
    twin: &Value,
    links: &[(String, String)],
    nouns: &BTreeMap<String, String>,
    frames: &BTreeMap<String, ZoneFrame>,
) -> Result<Applied, String> {
    let cams = vg360_geom::twin::cameras(twin)?;
    let mut zones = vg360_geom::twin::zones(twin);
    zones.extend(polygon_zones(twin)?);
    let mut out = Applied { sites: vec![], cameras: 0, zones: 0, rules_on: 0, calibrations: vec![] };
    out.rules_on = zones.iter().map(|z| z.rules.len()).sum();
    for (name, tid) in links {
        let Some(tc) = cams.iter().find(|c| &c.id == tid) else {
            return Err(format!("camera {name:?}: twin camera {tid:?} is not in the twin"));
        };
        if tc.lens.is_some() {
            return Err(format!("camera {name:?}: twin camera {tid:?} is a fisheye; deck grounding needs a pinhole camera"));
        }
        let mut zs = Vec::new();
        let mut gates = BTreeMap::new();
        let frame = frames.get(name).copied().unwrap_or(ZoneFrame::Twin);
        for z in zones.iter().filter(|z| z.cameras.is_empty() || z.cameras.iter().any(|c| c == tid)) {
            let mv = |p: &[f64; 2]| match frame {
                ZoneFrame::Moved([th, tx, ty]) => {
                    [th.cos() * p[0] - th.sin() * p[1] + tx, th.sin() * p[0] + th.cos() * p[1] + ty]
                }
                _ => *p,
            };
            if matches!(frame, ZoneFrame::Off) {
                continue;
            }
            let poly: Vec<(i64, i64)> = z
                .polygon
                .iter()
                .map(|p| {
                    let q = mv(p);
                    ((q[0] * 1000.0).round() as i64, (q[1] * 1000.0).round() as i64)
                })
                .collect();
            // B1: `active_when` on the twin's zone (read from the JSON: the pinned twin parser does not keep it)
            let gate = active_when(twin, &z.id)?;
            for (k, noun) in z.rules.iter().filter_map(|r| nouns.get(r)).enumerate() {
                let id = if k == 0 { z.id.clone() } else { format!("{}-{noun}", z.id) };
                zs.push(deck_zone(&id, noun, &poly).map_err(|e| format!("twin zone {}: {e}", z.id))?);
                if let Some(g) = &gate {
                    gates.insert(id, g.clone());
                }
            }
        }
        out.zones += zs.len();
        out.cameras += 1;
        out.calibrations.push((
            name.clone(),
            json!({"twin_camera": tid, "camera": tc.camera, "resolution": [tc.width, tc.height], "zones": zs.iter().map(|z| &z.id).collect::<Vec<_>>(),
                   "rms_px": tc.rms_px(), "active_when": gates}),
        ));
        out.sites.push((
            name.clone(),
            CameraSite {
                zones: zs,
                px_per_metre: None,
                camera: Some((tc.camera.clone(), (tc.width, tc.height))),
                lens: None,
                active_when: gates,
            },
        ));
    }
    Ok(out)
}

/// Zones drawn as free polygons (`"shape": "polygon"`, `"points": [[x, y], ...]` in metres), as the Site
/// Plan exports them; the pinned vg360-geom parser reads only `rect` and `circle`. Same fields otherwise
/// (rules with `on`, cameras). The engine's zones are convex: the Site Plan splits a concave zone into
/// convex parts before export, and a concave one here is refused by `deck_zone` with its id.
pub fn polygon_zones(twin: &Value) -> Result<Vec<vg360_geom::twin::TwinZone>, String> {
    let mut out = Vec::new();
    for z in twin["zones"].as_array().into_iter().flatten().filter(|z| z["shape"].as_str() == Some("polygon")) {
        let id = z["id"].as_str().ok_or("polygon zone without id")?.to_string();
        let pair = |p: &Value| match p.as_array().map(|a| (a.len(), a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64))) {
            Some((2, Some(x), Some(y))) if x.is_finite() && y.is_finite() => Ok([x, y]),
            _ => Err(format!("twin zone {id}: points must be [x, y] pairs in metres")),
        };
        let pts = z["points"].as_array().ok_or(format!("twin zone {id}: polygon without points"))?;
        let mut polygon = pts.iter().map(pair).collect::<Result<Vec<_>, String>>()?;
        if polygon.len() < 3 {
            return Err(format!("twin zone {id}: a polygon needs at least 3 points"));
        }
        // counter-clockwise, like vg360-geom's rect and circle zones
        let area2: f64 = (0..polygon.len())
            .map(|i| {
                let (p, q) = (polygon[i], polygon[(i + 1) % polygon.len()]);
                p[0] * q[1] - q[0] * p[1]
            })
            .sum();
        if area2 < 0.0 {
            polygon.reverse();
        }
        let strs = |k: &str, f: &dyn Fn(&Value) -> Option<String>| z[k].as_array().into_iter().flatten().filter_map(f).collect::<Vec<_>>();
        out.push(vg360_geom::twin::TwinZone {
            name: z["name"].as_str().unwrap_or("").into(),
            polygon,
            surface_m: z["surface_m"].as_f64().unwrap_or(0.0),
            rules: strs("rules", &|r| if r["on"] != false { r["id"].as_str().map(String::from) } else { None }),
            cameras: strs("cameras", &|c| c.as_str().map(String::from)),
            id,
        });
    }
    Ok(out)
}

/// A twin zone's `active_when` signal, if it has one.
fn active_when(twin: &Value, zone: &str) -> Result<Option<String>, String> {
    let z = twin["zones"].as_array().into_iter().flatten().find(|z| z["id"].as_str() == Some(zone));
    match z.map(|z| &z["active_when"]) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        Some(other) => Err(format!("twin zone {zone}: active_when must be a signal name, got {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_rig_twin_applies_and_grounds_like_vg360_geom() {
        let twin: Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/rig_twin.json")).unwrap(),
        )
        .unwrap();
        let cams = vg360_geom::twin::cameras(&twin).unwrap();
        let pin: Vec<_> = cams.iter().filter(|c| c.lens.is_none()).collect();
        let links: Vec<(String, String)> = pin.iter().map(|c| (format!("site-{}", c.id), c.id.clone())).collect();
        let a = apply(&twin, &links, &default_nouns(), &BTreeMap::new()).unwrap();
        assert_eq!(a.cameras, pin.len());
        assert!(a.zones > 0, "the rig twin has zones with rules on");
        // the engine's integer deck map (aligned: identity compensation; 500 m reach) agrees with
        // vg360-geom's ground() to within 2 mm at 768x448 frames
        let mut checked = 0;
        for (name, site) in &a.sites {
            let (cam, (cw, ch)) = site.camera.as_ref().unwrap();
            let (sx, sy) = (768.0 / *cw as f64, 448.0 / *ch as f64);
            let m = vg360_engine::camera::deck_map(cam, sx, sy, &vg360_engine::guard::I3).unwrap();
            for (u, v) in [(384.0, 400.0), (100.0, 300.0), (700.0, 440.0), (384.0, 250.0)] {
                let g = cam.ground(u / sx, v / sy);
                let d = m.ground2((2.0 * u) as i64, (2.0 * v) as i64);
                match (g, d) {
                    (Some(g), Some((x, y))) => {
                        assert!(
                            (x as f64 / 1000.0 - g[0]).abs() < 0.002 && (y as f64 / 1000.0 - g[1]).abs() < 0.002,
                            "{name} ({u}, {v}): {x} {y} vs {g:?}"
                        );
                        checked += 1;
                    }
                    (None, None) => {}
                    other => panic!("{name} ({u}, {v}): horizon disagrees {other:?}"),
                }
            }
        }
        assert!(checked >= 10, "{checked} points checked");
    }

    /// The pinned vg360-geom parses twins strictly: each of these is an error with its reason, not a panic.
    #[test]
    fn a_bad_twin_is_an_error() {
        let twin: Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/rig_twin.json")).unwrap(),
        )
        .unwrap();
        let id = twin["cameras"][0]["id"].as_str().unwrap().to_string();
        let links = vec![("site-cam".to_string(), id)];
        for (k, bad, why) in [
            ("res", json!("0x720"), "zero side"),
            ("fov", json!(5.0), "fov"),
            ("pitch", json!(120.0), "pitch"),
            ("calibration_points", json!([{"world": [1.0], "predicted_px": [1.0, 2.0]}]), "calibration_points"),
        ] {
            let mut t = twin.clone();
            t["cameras"][0][k] = bad;
            t["cameras"][0].as_object_mut().unwrap().remove("lens");
            let e = apply(&t, &links, &default_nouns(), &BTreeMap::new()).err().unwrap_or_else(|| panic!("{k}: accepted"));
            assert!(e.contains(why), "{k}: {e}");
        }
        assert!(apply(&json!({"vg360_twin": 2}), &links, &default_nouns(), &BTreeMap::new()).is_err());
    }

    /// Site Plan zones: free polygons in metres become deck zones in millimetres (any winding), a rule
    /// switched off is left out, and a concave or malformed polygon is an error naming the zone.
    #[test]
    fn polygon_zones_apply_in_millimetres() {
        use vg360_engine::vg360_core::deck::inside_deck;
        let cam = json!({"id": "CAM-1", "res": "2304x1296", "x": -0.586, "y": -2.209, "h": 2.092, "yaw": 91.4, "pitch": 40.5, "fov": 65.8});
        let zone = |pts: Value, rules: Value| {
            json!({"vg360_twin": 1, "cameras": [cam.clone()], "zones": [{"id": "Z1", "name": "Exit", "shape": "polygon", "points": pts, "rules": rules}]})
        };
        let links = vec![("CAM-1".to_string(), "CAM-1".to_string())];
        let nouns = default_nouns();
        let cw = json!([[1.0, 2.0], [1.0, 3.0], [2.5, 3.0], [2.5, 2.0]]);
        let rules = json!([{"id": "clear", "on": true}, {"id": "red", "on": false}]);
        let a = apply(&zone(cw, rules), &links, &nouns, &BTreeMap::new()).unwrap();
        assert_eq!((a.zones, a.rules_on), (1, 1));
        let z = &a.sites[0].1.zones[0];
        assert_eq!((z.id.as_str(), z.noun.as_str()), ("Z1", "keep-clear"));
        assert!(z.poly.contains(&(2500, 3000)) && z.poly.len() == 4, "{:?}", z.poly);
        assert!(inside_deck((1500, 2500), z) && !inside_deck((3000, 2500), z));
        let concave = json!([[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.0, 0.5], [0.0, 2.0]]);
        let e = apply(&zone(concave, json!([{"id": "clear"}])), &links, &nouns, &BTreeMap::new()).err().unwrap();
        assert!(e.contains("Z1"), "{e}");
        let e = apply(&zone(json!([[0.0, 0.0], [1.0]]), json!([])), &links, &nouns, &BTreeMap::new()).err().unwrap();
        assert!(e.contains("Z1"), "{e}");
    }
}
