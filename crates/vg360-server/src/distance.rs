//! Floor distances and the floor twin: the data behind the `/distance` and `/floor` console pages
//! (`static/distance/index.html`, `static/floor/index.html`). The pages measure in the browser, from the live
//! tracks (`/api/live/events`) and the calibrated camera models served here; nothing here changes the engine,
//! the rules or the alerts.
//!
//! | route | what it returns |
//! |---|---|
//! | `GET /api/distance/cameras` | per calibrated site camera: its vg360-calib record (image size, lens, pose, floor homographies) and whether a floor picture exists |
//! | `GET /api/distance/{id}/floorplan.json` | `floorplan_<id>.json` in `[calibration] dir`: plan frame, extent, view outline, back wall |
//! | `GET /api/distance/{id}/floorplan.png` | `floorplan_<id>.png` in `[calibration] dir`: the floor seen from above |
//!
//! The floor picture and its JSON are made by `tools/floor_calib/make_floorplan.js` from one camera frame.
use axum::extract::{Extension, Path};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::AppRef;

/// A calibration id safe to put in a file name (`CAM-1`, `CAM_02`).
fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `[calibration] dir`, or None when the site has no calibrations.
fn calib_dir(app: &AppRef) -> Option<PathBuf> {
    app.calib.as_ref().map(|c| PathBuf::from(c.summary()["dir"].as_str().unwrap_or(".")))
}

/// `GET /api/distance/cameras`
pub async fn api_cameras(Extension(app): Extension<AppRef>) -> Response {
    let Some(c) = app.calib.as_ref() else {
        return crate::err(StatusCode::NOT_FOUND, "no [calibration] on this site");
    };
    let s = c.summary();
    let dir = PathBuf::from(s["dir"].as_str().unwrap_or("."));
    let path = dir.join("twin_cameras.json");
    let twin: Value = match std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => return crate::err(StatusCode::INTERNAL_SERVER_ERROR, format!("{}: {e}", path.display())),
    };
    let mut cameras = Vec::new();
    for (name, v) in s["cameras"].as_object().into_iter().flatten() {
        let Some(id) = v["calibration"].as_str() else { continue };
        let rec = &twin["cameras"][id]["calibration"];
        if rec.is_null() || rec["homography_image_to_plan"].is_null() {
            continue;
        }
        let floorplan = safe_id(id) && dir.join(format!("floorplan_{id}.json")).is_file();
        cameras.push(json!({
            "camera": name, "calibration": id, "state": v["state"],
            "image_size": rec["image_size"], "intrinsics": rec["intrinsics"], "extrinsics": rec["extrinsics"],
            "homography_image_to_plan": rec["homography_image_to_plan"], "homography_plan_to_image": rec["homography_plan_to_image"],
            "floorplan": floorplan,
        }));
    }
    Json(json!({"cameras": cameras})).into_response()
}

/// `GET /api/distance/{id}/{file}` with `file` = `floorplan.json` or `floorplan.png`
pub async fn api_floorplan(Extension(app): Extension<AppRef>, Path((id, file)): Path<(String, String)>) -> Response {
    let (ext, ct) = match file.as_str() {
        "floorplan.json" => ("json", "application/json"),
        "floorplan.png" => ("png", "image/png"),
        _ => return crate::err(StatusCode::NOT_FOUND, "no such file"),
    };
    if !safe_id(&id) {
        return crate::err(StatusCode::BAD_REQUEST, "bad calibration id");
    }
    let Some(dir) = calib_dir(&app) else {
        return crate::err(StatusCode::NOT_FOUND, "no [calibration] on this site");
    };
    match std::fs::read(dir.join(format!("floorplan_{id}.{ext}"))) {
        Ok(b) => ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "no-cache")], b).into_response(),
        Err(_) => crate::err(StatusCode::NOT_FOUND, "no floor picture for this camera: run tools/floor_calib/make_floorplan.js"),
    }
}

#[cfg(test)]
mod tests {
    use super::safe_id;

    #[test]
    fn only_plain_ids_reach_the_file_system() {
        assert!(safe_id("CAM-1") && safe_id("RIG7_CAM03"));
        assert!(!safe_id("") && !safe_id("../x") && !safe_id("a/b") && !safe_id("a.b") && !safe_id("a\\b"));
    }
}
