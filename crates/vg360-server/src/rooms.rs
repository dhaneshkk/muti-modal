//! Rooms with mmWave radars (`[[room]]` in site.toml, `vg360-radar`): who is inside, from the radars, the
//! camera outside the door and badge reads. Shown on the console and `GET /api/rooms`; **no rule uses it**.
//!
//! * `POST /v1/badge` `{"room", "door", "name"}` (API key): a badge read or face match on the way in.
//! * `POST /api/rooms/<room>/people/<id>` (operator): `{"name": "..."}` says who it is, `{"left": true}` takes
//!   a person off the list who is known to have left.
//!
//! Names stay in memory: the evidence log gets room ids and checks, never names.
use crate::auth::Identity;
use crate::{lk, App, AppRef};
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use vg360_radar::service::RoomService;

pub type Rooms = Vec<Arc<Mutex<RoomService>>>;

/// Start every room's radar readers.
#[cfg(feature = "cameras")]
pub fn start(app: &AppRef, cfgs: Vec<(String, vg360_radar::config::Config)>) {
    use std::time::Duration;
    use vg360_radar::tlv::Parser;
    let mut rooms = Rooms::new();
    for (name, cfg) in cfgs {
        eprintln!("room {name}: {} radar(s), {} door(s)", cfg.radars.len(), cfg.doors.len());
        let rx = vg360_radar::readers::start(&cfg, crate::now);
        let mut parsers: Vec<Parser> = cfg.radars.iter().map(|_| Parser::default()).collect();
        let room = Arc::new(Mutex::new(RoomService::new(&name, cfg)));
        rooms.push(room.clone());
        let app = app.clone();
        std::thread::spawn(move || loop {
            let got = rx.recv_timeout(Duration::from_millis(200));
            let mut r = lk(&room);
            if let Ok((i, t, b)) = &got {
                for f in parsers[*i].push(b) {
                    r.radar_frame(*i, *t, &f.targets);
                }
            }
            r.tick(crate::now());
            let (events, checks) = r.news();
            drop(r);
            for e in events {
                app.evidence.camera_event(&name, "room-event", json!(e));
            }
            for c in checks {
                app.evidence.camera_event(&name, "room-check", json!(c));
                eprintln!("room {name}: check {}", json!(c));
            }
            if got == Err(std::sync::mpsc::RecvTimeoutError::Disconnected) {
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }
    let _ = app.rooms.set(rooms);
}

/// The people in one analysed frame of a door camera. None: the camera guard does not vouch for the view as it
/// was set up. A compensated view does not count: the doorway is drawn in the original one.
fn people(v: &Value) -> Option<Vec<(String, [f64; 4])>> {
    let g = &v["guard"];
    if !g.is_null() && (g["mode"] != "Aligned" || !g["suspended"].is_null()) {
        return None;
    }
    let person = |o: &Value| {
        let b: Vec<f64> = o["box"].as_array()?.iter().filter_map(Value::as_f64).collect();
        Some((o["id"].as_str()?.to_string(), b.try_into().ok()?))
    };
    Some(v["tracks"].as_array()?.iter().filter(|o| o["cls"] == "Person").filter_map(person).collect())
}

pub fn camera_frame(app: &App, camera: &str, t: f64, v: &Value) {
    let Some(rooms) = app.rooms.get().filter(|r| !r.is_empty()) else { return };
    let seen = people(v);
    for r in rooms {
        lk(r).camera_frame(camera, t, seen.as_deref());
    }
}

fn find(app: &App, room: &str) -> Option<Arc<Mutex<RoomService>>> {
    app.rooms.get()?.iter().find(|r| lk(r).name == room).cloned()
}

fn list(rooms: Option<&Rooms>) -> Value {
    let one = |r: &Arc<Mutex<RoomService>>| {
        let r = lk(r);
        let c = r.config();
        let doors: Vec<Value> = c.doors.iter().map(|d| json!({"name": d.name, "x": d.x, "y": d.y, "camera": d.camera})).collect();
        json!({"name": r.name, "width": c.width, "depth": c.depth, "doors": doors, "now": r.view()})
    };
    json!({"rooms": rooms.into_iter().flatten().map(one).collect::<Vec<_>>()})
}

pub async fn api_list(Extension(app): Extension<AppRef>) -> Json<Value> {
    Json(list(app.rooms.get()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Badge {
    room: String,
    door: String,
    name: String,
}

pub async fn api_badge(Extension(app): Extension<AppRef>, Json(b): Json<Badge>) -> Response {
    let Some(r) = find(&app, &b.room) else {
        return crate::err(StatusCode::NOT_FOUND, format!("no room {:?}", b.room));
    };
    let done = lk(&r).badge(&b.door, crate::now(), &b.name);
    match done {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => crate::err(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    name: Option<String>,
    #[serde(default)]
    left: bool,
}

pub async fn api_person(
    Extension(app): Extension<AppRef>,
    Extension(who): Extension<Identity>,
    Path((room, id)): Path<(String, u32)>,
    Json(p): Json<Person>,
) -> Response {
    let Some(r) = find(&app, &room) else {
        return crate::err(StatusCode::NOT_FOUND, format!("no room {room:?}"));
    };
    let name = p.name.as_deref().map(str::trim);
    let (action, ok) = match (name, p.left) {
        (Some(n), false) if !n.is_empty() && n.chars().count() <= 80 => ("named", lk(&r).set_name(id, n)),
        (None, true) => ("removed", lk(&r).remove(id)),
        _ => return crate::err(StatusCode::BAD_REQUEST, "give name (1 to 80 characters) or left = true"),
    };
    if !ok {
        return crate::err(StatusCode::CONFLICT, "nobody has this id, or a radar still sees them");
    }
    app.evidence.camera_event(&room, "room-person", json!({"t": crate::now(), "id": id, "action": action, "by": who.name}));
    Json(json!({"ok": true})).into_response()
}

pub fn page(app: &App, who: &Identity) -> String {
    let op = if who.can(crate::auth::Role::Operator) { "1" } else { "" };
    let b = format!(
        r#"<h1>Rooms</h1><p class="note">Who is inside, from the radars, the camera outside the door and badge reads. A name in <b>bold</b> is the only one possible; otherwise every candidate is listed. The count can be too low: never use it alone to declare a room empty. No rule or alarm uses this page.</p><div id="rooms" data-operator="{op}"></div><script src="/rooms.js" defer></script>"#
    );
    crate::console::shell(app, who, "/rooms", &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_people_from_a_camera_that_sees_its_set_up_view() {
        let v = |guard: Value| {
            json!({"guard": guard, "tracks": [
            {"id": "P1", "cls": "Person", "box": [1, 2, 3, 4]}, {"id": "F1", "cls": "Forklift", "box": [1, 2, 3, 4]}]})
        };
        let one = Some(vec![("P1".to_string(), [1.0, 2.0, 3.0, 4.0])]);
        assert_eq!(people(&v(Value::Null)), one);
        assert_eq!(people(&v(json!({"mode": "Aligned"}))), one);
        assert_eq!(people(&v(json!({"mode": "Aligned", "suspended": "x"}))), None);
        assert_eq!(people(&v(json!({"mode": "Compensated"}))), None);
        assert_eq!(people(&v(json!({"mode": "Paused"}))), None);
        assert_eq!(people(&json!({"mode": "frame"})), None);
    }

    #[test]
    fn the_api_shows_rooms_people_and_checks() {
        let r: Rooms = vec![Arc::new(Mutex::new(RoomService::new("R1", vg360_radar::sim::room())))];
        let v = list(Some(&r));
        let now = &v["rooms"][0]["now"];
        assert_eq!(
            (v["rooms"][0]["name"].as_str(), now["occupancy"].as_u64(), now["valid"].as_bool()),
            (Some("R1"), Some(0), Some(false))
        );
        assert!(now["checks"].is_array() && now["people"].is_array());
        assert_eq!(list(None), json!({"rooms": []}));
    }
}
