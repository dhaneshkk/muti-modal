//! Incidents (plan C1 + C3): raised alerts → `vg360-incident`'s gate → numbered incidents with a
//! Lean-checked lifecycle, Stop Work notices and pattern flags, kept in `<state>/incidents.json` and written
//! to the evidence log (events.jsonl, and vesdb under `/rigs/<rig>/cases/<id>` when configured, the
//! opening as a create-only write so an incident id can never be written twice).
//!
//! * Only **armed** rules open incidents; a shadow rule's alert is an `observation` (armed: false).
//! * Stop Work is a **notice**: the console banner (until acknowledged), the live alert list and the
//!   evidence log. It is never an interlock; a beacon or horn joins through the site-signal relay (B1).
use crate::lk;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use vg360_incident::{Action, Detection, Effect, Gate, Incident, Policy, Severity, State};

/// `[incidents]` in site.toml.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct IncidentsSection {
    /// defaults for every rule (see `vg360_incident::Policy`)
    pub window_s: f64,
    pub pattern_count: u32,
    pub pattern_window_s: f64,
    /// rules whose new incidents send a Stop Work notice (only once the rule is armed)
    pub stop_work: Vec<String>,
    /// per-rule overrides: `[incidents.rules.LIFT] window_s = 120`
    pub rules: BTreeMap<String, Policy>,
}

impl Default for IncidentsSection {
    fn default() -> Self {
        let p = Policy::default();
        IncidentsSection {
            window_s: p.window_s,
            pattern_count: p.pattern_count,
            pattern_window_s: p.pattern_window_s,
            stop_work: vec!["LIFT".into()],
            rules: BTreeMap::new(),
        }
    }
}

impl IncidentsSection {
    pub fn gate(&self) -> Result<Gate, String> {
        let default = Policy {
            window_s: self.window_s,
            pattern_count: self.pattern_count,
            pattern_window_s: self.pattern_window_s,
            stop_work: false,
        };
        default.check().map_err(|e| format!("[incidents]: {e}"))?;
        let mut rules = self.rules.clone();
        for r in &self.stop_work {
            rules.entry(r.clone()).or_insert_with(|| default.clone()).stop_work = true;
        }
        for (r, p) in &rules {
            p.check().map_err(|e| format!("[incidents.rules.{r}]: {e}"))?;
        }
        Ok(Gate::new(default, rules))
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Saved {
    gate: Option<Gate>,
    incidents: BTreeMap<String, Incident>,
    stop_work: Vec<Value>,
}

pub struct Incidents {
    file: PathBuf,
    gate: Mutex<Gate>,
    pub store: Mutex<BTreeMap<String, Incident>>,
    /// Stop Work notices not yet acknowledged
    pub stop_work: Mutex<Vec<Value>>,
    save_lock: Mutex<()>,
}

pub fn now_iso() -> String {
    crate::calib::now_iso()
}

impl Incidents {
    /// `gate`: the policies from site.toml; its learnt state (epochs, open keys) comes back from the file.
    pub fn load(state: &std::path::Path, mut gate: Gate) -> Result<Incidents, String> {
        let file = state.join("incidents.json");
        let saved: Saved = match std::fs::read_to_string(&file) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", file.display()))?,
            Err(_) => Saved::default(),
        };
        if let Some(g) = saved.gate {
            gate.restore(g);
        }
        Ok(Incidents {
            file,
            gate: Mutex::new(gate),
            store: Mutex::new(saved.incidents),
            stop_work: Mutex::new(saved.stop_work),
            save_lock: Mutex::new(()),
        })
    }

    fn save(&self) {
        let _g = lk(&self.save_lock);
        let s = Saved {
            gate: Some(lk(&self.gate).clone()),
            incidents: lk(&self.store).clone(),
            stop_work: lk(&self.stop_work).clone(),
        };
        if let Some(d) = self.file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.file.with_extension("json.tmp");
        match std::fs::write(&tmp, serde_json::to_string_pretty(&s).unwrap_or_default()) {
            Ok(()) => {
                let _ = std::fs::rename(&tmp, &self.file);
            }
            Err(e) => eprintln!("incidents: cannot save {}: {e}", self.file.display()),
        }
    }

    /// One raised alert (after the per-alert evidence was written). Returns the effects, already recorded.
    pub fn on_alert(&self, app: &crate::App, d: Detection) -> Vec<Effect> {
        let effects = {
            let mut store = lk(&self.store);
            lk(&self.gate).on_detection(&d, &mut store, &now_iso())
        };
        for e in &effects {
            match e {
                Effect::Observation { rule, zone, alert_id } => app.evidence.camera_event(
                    &d.camera,
                    "observation",
                    json!({"rule": rule, "zone": zone, "alert": alert_id, "armed": false, "t": d.t}),
                ),
                Effect::Opened { incident } => {
                    let inc = lk(&self.store).get(incident).cloned();
                    if let Some(i) = inc {
                        app.evidence.case(incident, "incident-opened", serde_json::to_value(&i).unwrap_or_default(), true);
                        eprintln!("incident {incident} opened ({} {}, {:?})", i.rule, i.zone, i.severity);
                    }
                }
                Effect::Attached { incident, alerts } => app.evidence.case(
                    incident,
                    "incident-alert-attached",
                    json!({"alert": d.alert_id, "camera": d.camera, "track": d.track, "t": d.t, "snapshot_sha256": d.snapshot_sha256,
                           "alerts": alerts}),
                    false,
                ),
                Effect::Pattern { rule, zone, count, window_s, incident } => {
                    let sev = lk(&self.store).get(incident).map(|i| i.severity);
                    app.evidence.case(
                        incident,
                        "pattern-detected",
                        json!({"rule": rule, "zone": zone, "count": count, "window_s": window_s, "severity": sev}),
                        false,
                    );
                    app.live.alert(json!({"t": app.live.started.elapsed().as_secs_f64(), "kind": "pattern", "rule": rule, "camera": d.camera,
                        "alert": format!("pattern: {count} incidents of {rule} in {zone} within {:.0} h", window_s / 3600.0),
                        "incident": incident, "armed": true}));
                }
                Effect::StopWork { incident, rule, zone, camera, t } => {
                    let n = json!({"incident": incident, "rule": rule, "zone": zone, "camera": camera, "t": t, "at": now_iso(),
                                   "acknowledged_by": null});
                    lk(&self.stop_work).push(n.clone());
                    app.evidence.case(incident, "stop-work-notified", n.clone(), false);
                    app.live.alert(json!({"t": app.live.started.elapsed().as_secs_f64(), "kind": "stop-work", "rule": rule, "camera": camera,
                        "alert": format!("STOP WORK: {rule} in {zone}"), "incident": incident, "armed": true, "severity": "critical"}));
                    eprintln!("STOP WORK notice: {rule} in {zone} ({camera}), incident {incident}");
                }
            }
        }
        if effects.iter().any(|e| !matches!(e, Effect::Observation { .. })) {
            self.save();
        }
        effects
    }

    pub fn list(&self) -> Vec<Incident> {
        let mut v: Vec<Incident> = lk(&self.store).values().cloned().collect();
        v.sort_by(|a, b| b.opened_t.total_cmp(&a.opened_t));
        v
    }

    /// A console or API action by `who`. Returns the incident after it.
    pub fn act(
        &self,
        app: &crate::App,
        id: &str,
        action: &str,
        who: &str,
        f: &BTreeMap<String, String>,
    ) -> Result<Incident, (StatusCode, String)> {
        let at = now_iso();
        let get = |k: &str| f.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
        let mut store = lk(&self.store);
        let inc = store.get_mut(id).ok_or((StatusCode::NOT_FOUND, format!("no incident {id}")))?;
        let refused = |e: vg360_incident::lifecycle::Refusal| (StatusCode::CONFLICT, e.to_string());
        let (ty, data) = match action {
            "revise" => {
                inc.revise(&get("note"), who, &at).map_err(refused)?;
                ("incident-draft-revised", json!({"by": who, "draft": get("note")}))
            }
            "capa-add" => {
                let c = inc.add_capa(&get("text"), &get("owner"), who, &at).map_err(refused)?;
                ("capa-added", json!({"capa": c, "text": get("text"), "owner": get("owner"), "by": who}))
            }
            "capa-verify" => {
                let c = get("capa");
                inc.verify_capa(&c, who, &at).map_err(refused)?;
                ("capa-verified", json!({"capa": c, "by": who}))
            }
            "assess" => {
                // C4: severity from the operator's risk matrix in the site's rule pack, set by a person
                let pack = &crate::hse::current(app).pack;
                let num = |k: &str| get(k).parse::<u8>().map_err(|_| (StatusCode::BAD_REQUEST, format!("{k}: a whole number")));
                let (l, c) = (num("likelihood")?, num("consequence")?);
                let band = pack.pack.risk_band(l, c).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?.ok_or((
                    StatusCode::CONFLICT,
                    format!("rule pack {} has no risk matrix: add one to assess severity", pack.pack.pack.id),
                ))?;
                let a = vg360_incident::Assessment {
                    likelihood: l,
                    consequence: c,
                    score: l * c,
                    band: band.name.clone(),
                    band_action: band.action.clone(),
                    severity: severity_of(band.incident_severity),
                    pack: format!("{} {}", pack.pack.pack.id, pack.pack.pack.version),
                    pack_sha256: pack.sha256.clone(),
                    by: who.into(),
                    at: at.clone(),
                    reason: get("note"),
                };
                let from = inc.severity;
                inc.assess(a.clone()).map_err(refused)?;
                ("severity-assessed", json!({"from": from, "assessment": a}))
            }
            "severity" => {
                return Err((
                    StatusCode::GONE,
                    "severity is set by assessing likelihood and consequence on the risk matrix: POST .../assess".into(),
                ))
            }
            a => {
                let act = Action::parse(a).ok_or((StatusCode::NOT_FOUND, format!("unknown action {a:?}")))?;
                let (from, to) = inc.apply(act, who, &at, &get("note")).map_err(refused)?;
                ("incident-transition", json!({"action": a, "from": from, "to": to, "by": who, "note": get("note")}))
            }
        };
        let out = inc.clone();
        drop(store);
        if out.state.terminal() {
            lk(&self.gate).closed(&out);
            // a closed or dismissed incident's Stop Work notice is settled
            for n in lk(&self.stop_work).iter_mut().filter(|n| n["incident"] == id && n["acknowledged_by"].is_null()) {
                n["acknowledged_by"] = json!(format!("{who} ({})", out.state.label().to_lowercase()));
                n["acknowledged_at"] = json!(at);
            }
        }
        app.evidence.case(id, ty, data, false);
        self.save();
        Ok(out)
    }

    pub fn ack_stop_work(&self, incident: &str, who: &str) -> bool {
        let mut g = lk(&self.stop_work);
        let mut hit = false;
        for n in g.iter_mut().filter(|n| n["incident"] == incident && n["acknowledged_by"].is_null()) {
            n["acknowledged_by"] = json!(who);
            n["acknowledged_at"] = json!(now_iso());
            hit = true;
        }
        drop(g);
        if hit {
            self.save();
        }
        hit
    }

    pub fn open_stop_work(&self) -> Vec<Value> {
        lk(&self.stop_work).iter().filter(|n| n["acknowledged_by"].is_null()).cloned().collect()
    }
}

/// The zone a detection belongs to: the first of the track's certified `inside` zones, else the camera.
pub fn zone_of(camera: &str, track: Option<&Value>) -> String {
    track
        .and_then(|t| t["inside"].as_array())
        .and_then(|a| a.iter().filter_map(|z| z.as_str()).min().map(str::to_string))
        .unwrap_or_else(|| format!("camera-{camera}"))
}

// ------------------------------------------------------------------ HTTP

type AppRef = crate::AppRef;

pub async fn api_list(axum::Extension(app): axum::Extension<AppRef>) -> Json<Value> {
    Json(json!({"incidents": app.incidents.list(), "stop_work": app.incidents.open_stop_work()}))
}

pub async fn api_get(axum::Extension(app): axum::Extension<AppRef>, Path(id): Path<String>) -> Response {
    match lk(&app.incidents.store).get(&id) {
        Some(i) => Json(json!(i)).into_response(),
        None => crate::err(StatusCode::NOT_FOUND, format!("no incident {id}")),
    }
}

/// The incident severity a risk-matrix band maps to.
fn severity_of(s: hse_calculators::packs::Severity) -> Severity {
    use hse_calculators::packs::Severity as P;
    match s {
        P::Low => Severity::Low,
        P::Medium => Severity::Medium,
        P::High => Severity::High,
        P::Critical => Severity::Critical,
    }
}

/// Which role an incident action needs: operators run the investigation; engineers review, close,
/// dismiss, verify CAPA and assess severity (four eyes is checked in the lifecycle).
pub fn action_role(action: &str) -> crate::auth::Role {
    use crate::auth::Role;
    match action {
        "investigate" | "draft" | "revise" | "capa-add" => Role::Operator,
        _ => Role::Engineer,
    }
}

pub async fn api_act(
    axum::Extension(app): axum::Extension<AppRef>,
    axum::Extension(who): axum::Extension<crate::auth::Identity>,
    Path((id, action)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Response {
    // a console form (urlencoded), or an API call with no body for actions without fields
    let f: BTreeMap<String, String> = match serde_urlencoded::from_bytes(&body) {
        Ok(f) => f,
        Err(e) => return crate::err(StatusCode::BAD_REQUEST, format!("form fields: {e}")),
    };
    if !who.can(action_role(&action)) {
        return crate::err(StatusCode::FORBIDDEN, format!("{action} needs the {:?} role", action_role(&action)));
    }
    match app.incidents.act(&app, &id, &action, &who.name, &f) {
        Ok(_) => Redirect::to(&format!("/incidents/{id}")).into_response(),
        Err((s, m)) => crate::err(s, m),
    }
}

pub async fn api_ack(
    axum::Extension(app): axum::Extension<AppRef>,
    axum::Extension(who): axum::Extension<crate::auth::Identity>,
    Path(id): Path<String>,
) -> Response {
    if app.incidents.ack_stop_work(&id, &who.name) {
        app.evidence.case(&id, "stop-work-acknowledged", json!({"by": who.name}), false);
        Redirect::to("/incidents").into_response()
    } else {
        crate::err(StatusCode::NOT_FOUND, format!("no open Stop Work notice for {id}"))
    }
}

pub fn state_tone(s: State) -> &'static str {
    match s {
        State::Closed => "ok",
        State::Dismissed => "",
        State::Open => "bad",
        _ => "warn",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(feature = "cameras")]
    fn config_defaults_and_stop_work_rules() {
        let s: IncidentsSection = toml::from_str("window_s = 120\n[rules.FIRE_DECK]\nwindow_s = 30\n").unwrap();
        let g = s.gate().unwrap();
        assert_eq!(g.policy("HELMET_RA").window_s, 120.0);
        assert!(g.policy("LIFT").stop_work, "LIFT sends Stop Work by default");
        assert_eq!(g.policy("FIRE_DECK").window_s, 30.0);
        assert!(!g.policy("FIRE_DECK").stop_work);
        assert!(toml::from_str::<IncidentsSection>("pattern_count = 1").unwrap().gate().is_err());
        assert!(toml::from_str::<IncidentsSection>("windw_s = 1").is_err(), "typos are errors");
    }

    #[test]
    fn zone_from_the_track() {
        let t = json!({"inside": ["Z9", "Z2"]});
        assert_eq!(zone_of("CAM-01", Some(&t)), "Z2");
        assert_eq!(zone_of("CAM-01", None), "camera-CAM-01");
    }

    #[test]
    fn store_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("vg360-incidents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inc = Incidents::load(&dir, IncidentsSection::default().gate().unwrap()).unwrap();
        let d = Detection {
            rule: "LIFT".into(),
            severity: Some("critical".into()),
            armed: true,
            camera: "CAM-01".into(),
            zone: "DROP-1".into(),
            t: 1.0,
            track: Some("W1".into()),
            alert_id: "a1".into(),
            snapshot_sha256: "00".into(),
            clip: Some("clip-CAM-01-LIFT-1000".into()),
        };
        {
            let mut s = lk(&inc.store);
            let e = lk(&inc.gate).on_detection(&d, &mut s, "t");
            assert!(e.iter().any(|e| matches!(e, Effect::StopWork { .. })));
        }
        lk(&inc.stop_work).push(json!({"incident": "LIFT.DROP-1.1", "acknowledged_by": null}));
        inc.save();
        let again = Incidents::load(&dir, IncidentsSection::default().gate().unwrap()).unwrap();
        assert!(lk(&again.store).contains_key("LIFT.DROP-1.1"));
        assert_eq!(again.open_stop_work().len(), 1);
        assert!(again.ack_stop_work("LIFT.DROP-1.1", "omar"));
        assert!(again.open_stop_work().is_empty());
        // the epoch survived: the next LIFT incident in DROP-1 (after the window) is .2, never .1 again
        let mut s = lk(&again.store);
        let e = lk(&again.gate).on_detection(&Detection { t: 5000.0, ..d }, &mut s, "t");
        assert_eq!(e[0], Effect::Opened { incident: "LIFT.DROP-1.2".into() });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
