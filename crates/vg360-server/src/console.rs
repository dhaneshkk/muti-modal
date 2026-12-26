//! The operator console: server-rendered pages in test_clifford's console design (`static/app.css`), live
//! updates through `static/live.js` (server-sent events), the Rig Twin editor (`static/twin/index.html`).
//!
//! | page | what it is for |
//! |---|---|
//! | `/` Overview | camera cards (latest frame, guard state, tracks, alerts), guard alarms, alert feed |
//! | `/live` Live | every camera's latest frame with tracks, zones, PPE, fire/smoke tiles; live alerts; site signals |
//! | `/rules` Rules & evidence | the IOGP rules, their approval + MCC gate (armed / shadow and why), routing policy, incidents with snapshots and proofs, vesdb |
//! | `/twin` Site twin | Rig Twin editor: cameras and zones on the deck plan, *Apply to site* |
//! | `/plan` Site plan | the site's floor plan drawn from calibrated-camera measurements: spaces, walls, exits, safety zones with rules, camera coverage, live people and forklifts with a forklift-proximity alert, *Save and apply to site* |
//! | `/distance` Distances | a calibrated camera's live frame: floor distance of each person / forklift, between them, two-click measuring |
//! | `/floor` Floor twin | the floor seen from above with the live people and vehicles, trails and distances |
//! | `/calibration` Calibration | vg360-calib calibrations: overlays, quality, lifecycle (PROPOSED → confirm), tamper checks, deck coverage |
//! | `/settings` Settings | cameras, grounding (image / deck), guard limits, endpoints |
use crate::auth::{Identity, Role};
use crate::App;
use serde_json::Value;
use std::fmt::Write;

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn guard_tone(status: &str) -> &'static str {
    match status {
        "Ok" => "ok",
        "Realigning" => "warn",
        _ => "bad",
    }
}

fn health_tone(h: crate::health::Health) -> &'static str {
    match h {
        crate::health::Health::Ok => "ok",
        crate::health::Health::AutoCorrecting => "warn",
        crate::health::Health::NeedsAssistance => "bad",
    }
}

/// The calibration-health pill: `LABEL` or `LABEL · REASON`; `health.js` / `live.js` update it by `data-health-pill`.
fn health_pill(s: &crate::health::Status) -> String {
    let reason = s.reason.map(|r| format!(" · {}", r.label())).unwrap_or_default();
    format!(r#"<span class="pill {}" data-health-pill>{}{}</span>"#, health_tone(s.health), s.health.label(), reason)
}

/// Per-camera health markup: the pill, and for NEEDS_ASSISTANCE the detail and the next step. The wrapper carries
/// `data-health-cam` (and `data-health-notes`, so the script may add or remove the note).
fn health_block(cam: &str, s: &crate::health::Status) -> String {
    let note = if s.health == crate::health::Health::NeedsAssistance {
        format!(r#"<div class="note" data-health-note>{} Next step: {}</div>"#, esc(&s.detail), esc(&s.next_step))
    } else {
        String::new()
    };
    format!(r#"<div class="healthbox" data-health-cam="{}" data-health-notes>{}{}</div>"#, esc(cam), health_pill(s), note)
}

/// Compact per-camera pill for card lists (no note).
fn health_chip(cam: &str, s: Option<&crate::health::Status>) -> String {
    match s {
        Some(s) => format!(r#"<span data-health-cam="{}">{}</span>"#, esc(cam), health_pill(s)),
        None => String::new(),
    }
}

/// The overview banner: hidden when no camera needs manual assistance.
fn health_banner(map: &std::collections::BTreeMap<String, crate::health::Status>) -> String {
    let names: Vec<&str> =
        map.iter().filter(|(_, s)| s.health == crate::health::Health::NeedsAssistance).map(|(n, _)| n.as_str()).collect();
    let n = names.len();
    let hidden = if n == 0 { " hidden" } else { "" };
    let text =
        if n == 1 { "1 camera needs manual assistance".to_string() } else { format!("{n} cameras need manual assistance") };
    format!(
        r#"<a class="banner bad" href="/calibration" data-health-banner{hidden}><strong data-health-count>{}</strong> <span data-health-names>{}</span> <span class="go">Open calibration →</span></a>"#,
        text,
        esc(&names.join(", "))
    )
}

fn shell(app: &App, who: &Identity, active: &str, body: &str) -> String {
    let live = app.live.is_running();
    let alarms = app
        .live
        .cams
        .read()
        .unwrap()
        .values()
        .filter(|c| c.summary.as_ref().is_some_and(|s| s["status"].as_str().is_some_and(|x| x != "Ok")))
        .count();
    let nav = [
        ("/", "Overview"),
        ("/live", if live { "Live ●" } else { "Live" }),
        ("/rules", "Rules & evidence"),
        ("/twin", "Site twin"),
        ("/plan", "Site plan"),
        ("/distance", "Distances"),
        ("/floor", "Floor twin"),
        ("/incidents", "Incidents"),
        ("/calibration", "Calibration"),
        ("/settings", "Settings"),
    ];
    let mut n = String::new();
    for (href, label) in nav {
        let on = if href == active { " on" } else { "" };
        let _ = write!(n, r#"<a href="{href}" class="nav{on}">{label}</a>"#);
    }
    let site = esc(&crate::lk(&app.site).name);
    let roles = who.roles.iter().map(|r| format!("{r:?}").to_lowercase()).collect::<Vec<_>>().join(", ");
    let user = if app.security.auth.enabled() {
        format!(
            r#"<form class="user" method="post" action="/logout"><span>{} <small>{}</small></span><button type="submit">Sign out</button></form>"#,
            esc(&who.name),
            esc(&roles)
        )
    } else {
        String::new()
    };
    let off = if app.security.auth.enabled() {
        ""
    } else {
        r#"<div class="banner bad">Authentication is off: anyone who can reach this port is an administrator. Lab use only.</div>"#
    };
    let alarm = if alarms > 0 { format!(r#"<span class="pill bad">{alarms} guard alarm</span>"#) } else { String::new() };
    // Stop Work notices stay on every page until someone acknowledges them
    let stops = app.incidents.open_stop_work();
    let off = format!(
        "{off}{}",
        stops
            .iter()
            .map(|n| format!(
                r#"<div class="banner bad"><b>STOP WORK</b> · {} in {} ({}) · incident <a href="/incidents/{}">{}</a> · {} <small>a notice to the crew, not an interlock</small></div>"#,
                esc(n["rule"].as_str().unwrap_or("")),
                esc(n["zone"].as_str().unwrap_or("")),
                esc(n["camera"].as_str().unwrap_or("")),
                esc(n["incident"].as_str().unwrap_or("")),
                esc(n["incident"].as_str().unwrap_or("")),
                esc(n["at"].as_str().unwrap_or(""))
            ))
            .collect::<String>()
    );
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>VisionGuard360 · {site}</title><link rel="stylesheet" href="/app.css"></head><body>
<header class="top"><div class="brand"><span class="mark">VG</span>VisionGuard360<small>neuro-symbolic CPU analytics</small></div>
<nav>{n}</nav><div class="site"><span class="dot live"></span>{site} {alarm}</div>{user}</header>
{off}<main>{body}</main>
<footer>Rust · OpenVINO CPU · gray detector + colour PPE / fire-smoke cascade · certified grounding · three-valued routing · iogp-runtime</footer>
</body></html>"#
    )
}

fn alert_li(a: &Value) -> String {
    let incident = a["incident"].as_str().unwrap_or("");
    let snap = if !incident.is_empty() {
        format!(
            r#"<span class="snap"><a href="/api/evidence/{0}/snapshot.jpg" target="_blank">snapshot</a> <code>{1}</code></span>"#,
            esc(incident),
            esc(&a["snapshot_sha256"].as_str().unwrap_or("").chars().take(10).collect::<String>())
        )
    } else {
        String::new()
    };
    format!(
        r#"<li class="{cls}"><span class="t">{t:.1}s</span><span class="chip r">{rule}</span><span class="who">{cam} {track} — {kind} {alert}</span><span class="pill {tone}">{lbl}</span>{snap}</li>"#,
        cls = if a["armed"] == true { "armed" } else { "shadow" },
        t = a["t"].as_f64().unwrap_or(0.0),
        rule = esc(a["rule"].as_str().unwrap_or("")),
        cam = esc(a["camera"].as_str().unwrap_or("")),
        track = esc(a["track"].as_str().unwrap_or("")),
        kind = esc(a["kind"].as_str().unwrap_or("")),
        alert = esc(a["alert"].as_str().unwrap_or("")),
        tone = if a["armed"] == true { "bad" } else { "warn" },
        lbl = if a["armed"] == true { "armed" } else { "shadow" },
    )
}

pub fn overview(app: &App, who: &Identity) -> String {
    let snap = app.live.snapshot();
    let cams = snap["cameras"].as_array().cloned().unwrap_or_default();
    let alerts = snap["alerts"].as_array().cloned().unwrap_or_default();
    let alarms: Vec<&Value> = cams.iter().filter(|c| c["latest"]["status"].as_str().is_some_and(|s| s != "Ok")).collect();
    let paused = cams.iter().filter(|c| c["latest"]["mode"] == "Paused").count();
    let hmap = crate::lk(&app.health).clone();
    let mut b = String::new();
    b.push_str(&health_banner(&hmap));
    if !cams.is_empty() {
        let _ = write!(
            b,
            r#"<a class="banner live" href="/live"><strong>● {} live stream(s)</strong> — {} alert(s) since start. <span class="go">Open live console →</span></a>"#,
            cams.len(),
            alerts.len()
        );
    }
    let ev = app.evidence.vesdb.clone().unwrap_or_else(|| "local snapshots only (vesdb not configured)".into());
    let _ = write!(
        b,
        r#"<section class="kpis">
<div class="kpi"><b>{}</b><span>cameras</span><em>{} with a deck calibration</em></div>
<div class="kpi{}"><b>{}</b><span>camera-guard alarms</span><em>{} paused</em></div>
<div class="kpi"><b>{}</b><span>alerts since start</span><em>snapshots + SHA-256</em></div>
<div class="kpi"><b>{}/{}</b><span>IOGP rules armed</span><em>gate: {} · evidence: {}</em></div></section>"#,
        cams.len(),
        crate::lk(&app.site).cameras.iter().filter(|c| c.calibrated).count(),
        if alarms.is_empty() { "" } else { " bad" },
        alarms.len(),
        paused,
        alerts.len(),
        app.gate.rows.iter().filter(|r| r.armed).count(),
        app.gate.rows.len(),
        app.gate.mode.label(),
        esc(&ev)
    );
    if let Some(c) = alarms.first() {
        let l = &c["latest"];
        let _ = write!(
            b,
            r#"<a class="banner bad" href="/live"><strong>{} · {}</strong> — {} {}</a>"#,
            esc(c["id"].as_str().unwrap_or("")),
            esc(l["guard_label"].as_str().unwrap_or("")),
            if l["mode"] == "Compensated" {
                "analytics continue through shift compensation; please re-aim the camera."
            } else {
                "analytics paused on this camera (the view is not the calibrated one)."
            },
            esc(&l["guidance"]
                .as_array()
                .map(|g| g.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" · "))
                .unwrap_or_default())
        );
    }
    b.push_str(r#"<div class="cols"><section class="grid">"#);
    for c in &cams {
        let id = c["id"].as_str().unwrap_or("");
        let l = &c["latest"];
        let st = l["status"].as_str().unwrap_or("Ok");
        let mut per_rule: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for a in l["alerts"].as_array().into_iter().flatten() {
            *per_rule.entry(a["rule"].as_str().unwrap_or("").to_string()).or_default() += 1;
        }
        let rules: Vec<String> = per_rule.iter().map(|(r, n)| format!(r#"<span class="chip">{} × {n}</span>"#, esc(r))).collect();
        let _ = write!(
            b,
            r#"<a class="card cam{alarm}" href="/live"><div class="thumb"><img src="/api/live/{eid}/frame.jpg" alt="{eid}" loading="lazy">
<span class="pill {tone}">{label}</span>{mode}</div>
<div class="meta"><div><strong>{eid}</strong> {src} {hchip}</div><div class="sub">{fps:.1} fps · {ms:.0} ms/frame · {n} tracked</div>
<div class="chips">{rules}</div></div></a>"#,
            alarm = if st != "Ok" { " alarm" } else { "" },
            hchip = health_chip(id, hmap.get(id)),
            eid = esc(id),
            tone = guard_tone(st),
            label = esc(l["guard_label"].as_str().unwrap_or("NO GUARD")),
            mode = l["mode"].as_str().map(|m| format!(r#"<span class="lens">{}</span>"#, esc(m))).unwrap_or_default(),
            src = esc(c["source"].as_str().unwrap_or("")),
            fps = c["fps"].as_f64().unwrap_or(0.0),
            ms = l["ms"].as_f64().unwrap_or(0.0),
            n = l["tracks_n"].as_u64().unwrap_or(0),
            rules = rules.join(""),
        );
    }
    if cams.is_empty() {
        b.push_str(r#"<section class="card"><p class="note">No cameras yet: run <code>vg360-server run --config site.toml</code>, or push frames to <code>/v1/chat/completions</code>.</p></section>"#);
    }
    b.push_str(r#"</section><aside class="card feed"><h3>Alert feed <small>latest 12 · snapshot SHA-256</small></h3><ol>"#);
    for a in alerts.iter().rev().take(12) {
        b.push_str(&alert_li(a));
    }
    b.push_str(r#"</ol><a class="more" href="/rules">All evidence →</a></aside></div>"#);
    b.push_str(r#"<script src="/health.js" defer></script>"#);
    shell(app, who, "/", &b)
}

pub fn live(app: &App, who: &Identity) -> String {
    let op = who.can(Role::Operator);
    let guard = crate::lk(&app.site).guard;
    let snap = app.live.snapshot();
    let sig = crate::rd(&app.live.signals).clone();
    let hmap = crate::lk(&app.health).clone();
    let mut b = String::from(r#"<h1>Live analytics <span class="pill" id="live-state">connecting…</span></h1>"#);
    let cams = snap["cameras"].as_array().cloned().unwrap_or_default();
    if cams.is_empty() {
        b.push_str(r#"<section class="card"><p class="note">No camera streams are running. Start <code>vg360-server run --config site.toml</code> with cameras, or push frames to <code>/v1/chat/completions</code>.</p></section>"#);
    }
    b.push_str(r#"<div class="cols wide"><section class="livegrid">"#);
    for c in &cams {
        let id = esc(c["id"].as_str().unwrap_or(""));
        let (w, h) = (c["w"].as_u64().unwrap_or(768), c["h"].as_u64().unwrap_or(448));
        let _ = write!(
            b,
            r#"<figure class="card frame live" data-cam="{id}"><div class="stage">
<img class="lv" alt="{id}" src="/api/live/{id}/frame.jpg" style="aspect-ratio: {w} / {h}">
<svg class="ov" viewBox="0 0 {w} {h}" preserveAspectRatio="none"></svg><span class="pill livebadge">LIVE</span><div class="ship" hidden></div></div>
<figcaption class="caption"><strong>{id}</strong> {src} · <span class="stat">starting…</span>
{reref}{hblock}</figcaption></figure>"#,
            hblock = hmap
                .get(c["id"].as_str().unwrap_or(""))
                .map(|s| health_block(c["id"].as_str().unwrap_or(""), s))
                .unwrap_or_else(|| { format!(r#"<div class="healthbox" data-health-cam="{id}" data-health-notes></div>"#) }),
            src = esc(c["source"].as_str().unwrap_or("")),
            reref = if op && guard {
                format!(
                    r#"<form method="post" action="/api/cameras/{id}/reference" style="display:inline"><button title="after re-aiming the camera">re-capture guard reference</button></form>"#
                )
            } else {
                String::new()
            },
        );
    }
    let chk = |b: bool| if b { " checked" } else { "" };
    let ship = if app.ship.get().is_some() {
        r#"<section class="card"><h3>Ship data <small>NMEA 0183 from the vessel's sensors</small></h3>
<label><input type="checkbox" id="ship-show" checked> show over the video</label><ul id="ship-links" class="readback"></ul></section>"#
    } else {
        ""
    };
    let dis = if op { "" } else { " disabled title=\"operators set site signals\"" };
    let _ = write!(
        b,
        r#"</section><aside class="stack">{ship}<section class="card"><h3>Site signals <small>from the rig control system — sent to the rules as signal objects</small></h3>
<form id="signals" class="sig"><label><input type="checkbox" name="suspended_load"{}{dis}> suspended load (crane)</label>
<label><input type="checkbox" name="pipe-handling"{}{dis}> pipe handling</label></form></section>
<section class="card feed"><h3>Live alerts <small>raised by iogp-runtime · snapshot SHA-256</small></h3><ol id="live-alerts"></ol></section>
</aside></div><script src="/live.js"></script>"#,
        chk(sig.suspended_load),
        chk(sig.active.iter().any(|a| a == "pipe-handling"))
    );
    shell(app, who, "/live", &b)
}

pub fn rules(app: &App, who: &Identity) -> String {
    let rules = crate::lk(&app.engine).rules_table();
    let g = &app.gate;
    let mut b = format!(
        r#"<h1>Rules &amp; evidence</h1><section class="card"><h3>IOGP rules <small>gate: {mode} · rules from iogp-editor (config SHA-256 <code>{sha}</code>) · MCC {val}</small></h3>
<p class="note">A rule <b>sounds</b> only when it is <b>armed</b>: approved in iogp-editor by someone other than its author, with the approved text unchanged, and validated with an MCC at or above the floor of its severity (critical P1 0.85, high P2 0.75, otherwise P3 0.60). Other rules run in <b>shadow</b>: evaluated and recorded as evidence, never sounded. The policy says what an uncertain decision does.</p>
<table><tr><th>rule</th><th>LSR / alert</th><th>severity</th><th>approval</th><th>MCC <small>(floor)</small></th><th>tp fp fn tn</th><th>gate</th><th>policy</th><th>text</th></tr>"#,
        mode = g.mode.label(),
        sha = esc(&g.config_sha256.chars().take(12).collect::<String>()),
        val = esc(g
            .validated_on
            .as_deref()
            .map(|v| format!("validated on {v}"))
            .as_deref()
            .unwrap_or("not validated (no validation.json)"))
    );
    for r in rules {
        let row = g.row(&r.0);
        let appr = match row {
            Some(x) if x.approved => format!(
                "v{} by {}{}<br><small>author {}</small>",
                x.version.unwrap_or(0),
                esc(x.approved_by.as_deref().unwrap_or("")),
                x.approved_at.as_deref().map(|a| format!(" · {}", esc(a))).unwrap_or_default(),
                esc(x.author.as_deref().unwrap_or("?"))
            ),
            Some(x) if x.approved_by.is_some() => {
                format!("<span class=\"pill warn\">void</span> {}", esc(x.approved_by.as_deref().unwrap_or("")))
            }
            _ => "<span class=\"pill warn\">draft</span>".into(),
        };
        let (mcc, cm, sev, armed, reason) = match row {
            Some(x) => (
                format!(
                    "{} <small>({} {:.2})</small>",
                    x.mcc.map(|m| format!("{m:.3}")).unwrap_or_else(|| "—".into()),
                    x.tier,
                    x.floor
                ),
                x.cm.map(|c| format!("{} {} {} {}", c[0], c[1], c[2], c[3])).unwrap_or_else(|| "—".into()),
                x.severity.clone().unwrap_or_else(|| "—".into()),
                x.armed,
                x.reason.clone(),
            ),
            None => ("—".into(), "—".into(), "—".into(), false, "not in the gate".into()),
        };
        let _ = write!(
            b,
            "<tr><td><code>{}</code></td><td>{}<br><small>{}</small></td><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td><td><span class=\"pill {}\">{}</span><br><small>{}</small></td><td><span class=\"pill {}\">{}</span></td><td>{}</td></tr>",
            esc(&r.0),
            esc(&r.1),
            esc(&r.2),
            esc(&sev),
            appr,
            mcc,
            cm,
            if armed { "bad" } else { "warn" },
            if armed { "armed" } else { "shadow" },
            if armed { String::new() } else { esc(&reason) },
            if r.3 == "raise" {
                "bad"
            } else if r.3 == "hold" {
                "warn"
            } else {
                "ok"
            },
            esc(&r.3),
            esc(&r.4)
        );
    }
    b.push_str("</table></section>");
    let ev = &app.evidence;
    let _ = write!(
        b,
        r#"<section class="card"><h3>Evidence <small>{}</small></h3><p class="note">Every raised alert keeps a JPEG snapshot of its frame under <code>{}</code>; its SHA-256 is in the alert{}.</p><table><tr><th>incident</th><th>rule</th><th>camera / subject</th><th>proof</th><th>snapshot</th></tr>"#,
        esc(ev.vesdb.as_deref().unwrap_or("vesdb not configured")),
        esc(&ev.dir.display().to_string()),
        if ev.vesdb.is_some() { " and in the vesdb incident (hazard-detected + alert-raised)" } else { "" }
    );
    for e in crate::lk(&ev.log).iter().rev().take(100) {
        let proof: Vec<String> =
            e["alert"]["proof"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(esc).collect();
        let id = e["incident"].as_str().unwrap_or("");
        let _ = write!(
            b,
            r#"<tr><td><code>{}</code></td><td>{}</td><td>{} / {}</td><td><p class="proof">{}</p></td><td><a href="/api/evidence/{}/snapshot.jpg" target="_blank">jpg</a> <code>{}</code></td></tr>"#,
            esc(id),
            esc(e["alert"]["rule"].as_str().unwrap_or("")),
            esc(e["hazard"]["camera"].as_str().unwrap_or("")),
            esc(e["hazard"]["subject"].as_str().unwrap_or("")),
            proof.join("<br>"),
            esc(id),
            esc(&e["hazard"]["frame_sha256"].as_str().unwrap_or("").chars().take(12).collect::<String>())
        );
    }
    b.push_str("</table></section>");
    shell(app, who, "/rules", &b)
}

pub fn twin(app: &App, who: &Identity) -> String {
    let s = crate::lk(&app.site);
    let applied = s.twin_applied_at.clone().unwrap_or_else(|| "no twin applied yet".into());
    let b = format!(
        r#"<h1>Site twin <small>{}</small></h1><p class="note">Cameras with <code>twin_camera</code> in site.toml take their deck model and the zones they watch from the applied twin: <code>in</code> and <code>near</code> are then measured on the deck (mm), with exact jitter certificates. Twin zone rules map to zone nouns: {}.</p>
<section class="card embed tall"><iframe src="/twin/index.html" title="VG360 Rig Twin" loading="lazy"></iframe></section>"#,
        esc(&applied),
        esc(&s.nouns.iter().map(|(a, b)| format!("{a} → {b}")).collect::<Vec<_>>().join(", "))
    );
    drop(s);
    shell(app, who, "/twin", &b)
}

/// The site plan (`static/plan/index.html`): a vector floor plan traced on the calibrated cameras' pictures,
/// with safety zones and their rules, camera coverage and the live tracks. Saved and applied through
/// `POST /api/twin` (zones as polygons, `twin::polygon_zones`).
pub fn plan(app: &App, who: &Identity) -> String {
    let b = r#"<h1>Site plan <small>measured with the calibrated cameras</small></h1><p class="note">Trace rooms, walls, exits and safety zones on a calibrated camera's picture (or draw them), see what the cameras cover, and watch people and forklifts on the plan. <b>Save and apply to site</b> stores the plan as the site twin and sends its zones to every camera with <code>twin_camera</code> in site.toml.</p>
<section class="card embed"><iframe src="/plan/index.html" title="VG360 site plan" loading="lazy" style="height:2300px"></iframe></section>"#;
    shell(app, who, "/plan", b)
}

/// Floor distances (`static/distance/index.html`): measured in the browser from the live tracks and the
/// calibrated camera models (`GET /api/distance/cameras`).
pub fn distance(app: &App, who: &Identity) -> String {
    let b = r#"<h1>Distances <small>along the floor, from the calibrated cameras</small></h1><p class="note">Each person's (and forklift's) distance along the floor from the point below the camera, the distance between them, and a two-click floor measurement. Needs a calibrated camera (<a href="/calibration">Calibration</a>). Information only: these numbers do not raise alerts.</p>
<section class="card embed tall"><iframe src="/distance/index.html" title="VG360 floor distances" loading="lazy"></iframe></section>"#;
    shell(app, who, "/distance", b)
}

/// The floor twin (`static/floor/index.html`): the floor seen from above with the live tracks on it.
pub fn floor(app: &App, who: &Identity) -> String {
    let b = r#"<h1>Floor twin <small>the floor from above, live</small></h1><p class="note">People and vehicles where they stand on the floor, their trails and the distances between them. The floor picture is made once per camera with <code>tools/floor_calib/make_floorplan.js</code>; without it the page shows the grid and the camera's view.</p>
<section class="card embed tall"><iframe src="/floor/index.html" title="VG360 floor twin" loading="lazy"></iframe></section>"#;
    shell(app, who, "/floor", b)
}

/// The HSE rule pack in force, for the Settings page.
fn hse_card(app: &App) -> String {
    let i = crate::hse::current(app);
    let p = &i.pack.pack.pack;
    let draft = p.status == hse_calculators::packs::PackStatus::Draft;
    let gaps = hse_calculators::provenance::gaps().len();
    format!(
        r#"<section class="card"><h3>HSE rule pack <small>limits, thresholds and risk matrix the calculators use</small></h3><dl>
<dt>pack</dt><dd><strong>{}</strong> <code>{}</code> {} · client {} · effective {}</dd>
<dt>source</dt><dd>{}</dd>
<dt>approved by</dt><dd>{}</dd>
<dt>file</dt><dd><code>{}</code> · SHA-256 <code>{}</code> (recorded in the evidence log at start-up)</dd></dl>{}
<p class="note">{gaps} built-in calculator tables still lack an edition, page or check against the source: see <code>GET /api/hse/pack</code>.</p></section>"#,
        esc(&p.name),
        esc(&p.version),
        if draft { r#"<span class="pill warn">draft</span>"# } else { r#"<span class="pill ok">approved</span>"# },
        esc(&p.client),
        esc(&p.effective),
        esc(&p.document),
        if p.approved_by.is_empty() { "nobody yet".to_string() } else { esc(&p.approved_by.join(", ")) },
        esc(&i.file),
        esc(&i.pack.sha256),
        if draft {
            r#"<p class="note"><b>Draft pack:</b> its values are not approved by the client. Name an approved pack in <code>[hse] pack</code> in site.toml.</p>"#
        } else {
            ""
        },
    )
}

pub fn settings(app: &App, who: &Identity) -> String {
    let s = crate::lk(&app.site);
    let mut b = String::from(
        r#"<h1>Settings</h1><section class="card"><h3>Cameras <small>stream addresses without credentials</small></h3><table><tr><th>camera</th><th>source</th><th>grounding</th><th>zones</th><th>guard</th></tr>"#,
    );
    for c in &s.cameras {
        let _ = write!(
            b,
            "<tr><td><strong>{}</strong></td><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&c.name),
            esc(&c.source),
            if c.calibrated {
                format!("deck (twin camera <code>{}</code>)", esc(c.twin_camera.as_deref().unwrap_or("")))
            } else {
                format!("image, {} px/m", c.px_per_metre.map(|p| format!("{p}")).unwrap_or_else(|| "bundle".into()))
            },
            c.zones,
            if s.guard { "on" } else { "off" }
        );
    }
    if s.cameras.is_empty() {
        for id in crate::rd(&app.live.cams).keys() {
            let _ = write!(
                b,
                "<tr><td><strong>{}</strong></td><td>frames pushed to <code>/v1/chat/completions</code></td><td>image, bundle px/m</td><td>bundle</td><td>off</td></tr>",
                esc(id)
            );
        }
    }
    let _ = write!(
        b,
        r#"</table></section>{}<section class="card"><h3>Camera guard</h3><p class="note">{}</p></section>
<section class="card"><h3>Access</h3><p class="note">{}</p><p class="note">Signed in as <b>{}</b>. Viewers see pages and live video; operators also set site signals and re-capture guard references; engineers also apply a Rig Twin; admins do everything. API keys (<code>Authorization: Bearer …</code>) reach <code>/v1</code>. Every change is audited{}.</p></section>
<section class="card"><h3>Endpoints</h3><dl>
<dt><code>POST /v1/chat/completions</code></dt><dd>OpenAI-compatible: a frame as image_url, result as JSON</dd>
<dt><code>GET /v1/models</code> · <code>GET /v1/cameras</code></dt><dd>model id · cameras with health, alerts, timing</dd>
<dt><code>GET /api/live</code> · <code>GET /api/live/events</code></dt><dd>live state · server-sent events (hello, frame, alert, signals)</dd>
<dt><code>GET /api/live/&lt;camera&gt;/frame.jpg</code> · <code>GET /api/evidence/&lt;incident&gt;/snapshot.jpg</code></dt><dd>latest frame · alert snapshot</dd>
<dt><code>POST /api/signals</code> · <code>POST /api/cameras/&lt;camera&gt;/reference</code></dt><dd>site signals · re-capture the guard reference</dd>
<dt><code>GET|POST /api/twin</code></dt><dd>the applied Rig Twin</dd>
<dt><code>GET /api/hse/pack</code></dt><dd>the HSE rule pack in force, its values and the provenance of the calculator tables</dd></dl></section>"#,
        hse_card(app),
        esc(&s.guard_text),
        esc(&app.security.describe()),
        esc(&who.name),
        if app.evidence.vesdb.is_some() { " in the evidence log (vesdb)" } else { " in the server log" }
    );
    drop(s);
    shell(app, who, "/settings", &b)
}

pub fn calibration(app: &App, who: &Identity) -> String {
    let Some(cal) = app.calib.as_ref() else {
        let b = r#"<h1>Calibration</h1><section class="card"><p class="note">No <code>[calibration]</code> on this site. Calibrate the cameras with <code>vg360-calib calibrate --ga ga_deck.json --frames DIR --out calib</code> (snapshots + AprilTags + the GA drawing), then add <code>[calibration] dir = "calib"</code> and <code>calibration = "&lt;id&gt;"</code> to each <code>[[camera]]</code> in site.toml.</p></section>"#;
        return shell(app, who, "/calibration", b);
    };
    let eng = who.can(Role::Engineer);
    let st = crate::lk(&cal.site).clone();
    let ga_skipped = crate::lk(&cal.report)["ga_skipped"].as_str().map(str::to_string);
    let mut b = format!(
        r#"<h1>Calibration <small>{} {}</small></h1>
<p class="note">Each camera was calibrated by <code>vg360-calib</code> from its snapshots, the AprilTags (metric scale, links between cameras) and the GA drawing. A calibration is <b>PROPOSED</b> until an engineer checks its overlay and <b>confirms</b> it; until then, and whenever the camera has moved (<b>INVALID</b>), the camera's geometric alerts (zones, distances) are recorded but not sounded. Only a new proposal followed by a confirmation clears INVALID (Lean <code>only_confirm_clears_invalid</code>). <b>Propose again</b> re-reads the camera's record, reference and overlay from vg360-calib's output; a confirmation must be by another engineer, is refused if those files changed since the proposal, for a calibration that needs review, or for a camera the tamper monitor does not watch, and re-captures the camera guard's reference at the confirmed pose. Tamper monitor: {}.</p>"#,
        esc(st["site"].as_str().unwrap_or("")),
        esc(st["deck"].as_str().unwrap_or("")),
        esc(&cal.model_label),
    );
    // in-app calibration runs (Calibrate now)
    if let Some(ga) = cal.runs.ga.as_ref() {
        let run = crate::lk(&cal.run).clone();
        let busy = run.as_ref().is_some_and(|r| r.phase == "capturing" || r.phase == "calibrating");
        let _ = write!(
            b,
            r#"<section class="card"><h3>Calibration run <small>GA drawing: {}</small></h3>"#,
            esc(&ga.display().to_string())
        );
        match &run {
            Some(r) => {
                let cap: Vec<String> = r.captured.iter().map(|(n, k)| format!("{} {k}/{}", esc(n), cal.runs.snapshots)).collect();
                let tone = match r.phase.as_str() {
                    "done" => "ok",
                    "failed" => "bad",
                    _ => "warn",
                };
                let _ = write!(
                    b,
                    r#"<p><span class="pill {tone}">{}</span> started by {} at {}{} · snapshots: {}</p><p class="note">{}</p>"#,
                    esc(&r.phase),
                    esc(&r.started_by),
                    esc(&r.started_at),
                    r.finished_at.as_ref().map(|f| format!(", finished {}", esc(f))).unwrap_or_default(),
                    cap.join(", "),
                    esc(&r.message).replace(" | ", "<br>")
                );
            }
            None => b.push_str(r#"<p class="note">No calibration run yet.</p>"#),
        }
        if eng {
            if busy {
                if run.as_ref().is_some_and(|r| r.phase == "capturing") {
                    b.push_str(r#"<form method="post" action="/api/calibration/run/cancel" style="display:inline"><button>Cancel</button></form>"#);
                }
                b.push_str(r#"<script>setTimeout(() => location.reload(), 3000)</script>"#);
            } else {
                let _ = write!(
                    b,
                    r#"<form method="post" action="/api/calibration/run/start" style="display:inline"><button title="lay out the AprilTags first; keep the cameras still">Calibrate now</button></form> <span class="note">takes {} snapshots per camera from its own stream, {} s apart, then calibrates all cameras together in the background; the results replace the current ones (kept in history/) and are proposed by you: another engineer confirms</span>"#,
                    cal.runs.snapshots, cal.runs.snapshot_every_s
                );
            }
        }
        b.push_str("</section>");
    }
    if cal.runs.ga.is_some() {
        let now = crate::now();
        let schedule = match cal.runs.auto_h() {
            None => "Automatic runs: off".to_string(),
            Some(h) => match cal.next_auto_run(now) {
                Some(t) if t > now => format!("Automatic runs: every {h} h; next in ~{} min", ((t - now) / 60.0).ceil()),
                _ => format!("Automatic runs: every {h} h; next one is due now"),
            },
        };
        let runs: Vec<crate::calib::Run> = cal.runs().into_iter().take(10).collect();
        b.push_str(&runs_card(&runs, eng, &schedule, cal.link_ids(), &|id, f| cal.run_file(id, f).is_some()));
    }
    if !st.is_null() {
        let _ = write!(
            b,
            r#"<section class="kpis"><div class="kpi"><b>{:.1} %</b><span>deck covered</span><em>{} m² walkable</em></div><div class="kpi"><b>{:.1} %</b><span>seen by 2+ cameras</span><em>overlaps</em></div><div class="kpi"><b>{}</b><span>blind spots</span><em>largest {} m²</em></div></section>"#,
            st["covered_fraction"].as_f64().unwrap_or(0.0) * 100.0,
            st["walkable_m2"],
            st["multi_covered_fraction"].as_f64().unwrap_or(0.0) * 100.0,
            st["blind_spots"].as_array().map(|a| a.len()).unwrap_or(0),
            st["blind_spots"][0]["area_m2"]
        );
    }
    // plan frame of the zones on calibrated cameras
    {
        let nz = st["zones"].as_array().map(|z| z.len()).unwrap_or(0);
        let ta = crate::lk(&cal.twin_align).clone();
        let mut x = String::new();
        if nz > 0 {
            let _ = write!(
                x,
                r#"<p><span class="pill ok">GA zones</span> {nz} zone(s) drawn on the GA drawing are used on the calibrated cameras: same plan frame as the calibration by construction.</p>"#
            );
        }
        if !ta.is_null() {
            let tone = if ta["ok"] == true { "ok" } else { "bad" };
            let _ = write!(
                x,
                r#"<p><span class="pill {tone}">Rig Twin {}</span> {}{}</p>"#,
                if ta["ok"] == true { "aligned" } else { "NOT aligned" },
                esc(ta["note"].as_str().unwrap_or("")),
                if nz > 0 { " (GA zones take precedence on calibrated cameras)" } else { "" }
            );
        }
        if !x.is_empty() {
            let _ = write!(b, r#"<section class="card"><h3>Zones and plan frame</h3>{x}</section>"#);
        }
    }
    for (name, (id, why)) in crate::lk(&cal.uncalibrated).iter() {
        let _ = write!(
            b,
            r#"<section class="card"><h3>{} <small>calibration {}</small> <span class="pill warn">NOT CALIBRATED</span></h3><p class="note">{}. Its geometric alerts are recorded but not sounded.</p></section>"#,
            esc(name),
            esc(id),
            esc(why)
        );
    }
    if let Some(why) = ga_skipped {
        let _ = write!(b, r#"<div class="banner warn">vg360-calib: {}</div>"#, esc(&why));
    }
    let hmap = crate::lk(&app.health).clone();
    b.push_str(&health_banner(&hmap));
    for (name, c) in cal.cams().iter() {
        let hblock = hmap
            .get(name.as_str())
            .map(|s| health_block(name, s))
            .unwrap_or_else(|| format!(r#"<div class="healthbox" data-health-cam="{}" data-health-notes></div>"#, esc(name)));
        let q = &c.record["calibration"]["quality"];
        let lc = c.p.lifecycle;
        let state = lc.map(|l| l.state.label()).unwrap_or("INVALID");
        let review = c.record["calibration"]["state"] == "NEEDS_REVIEW";
        let pending = !review && lc.is_some_and(|l| l.pending);
        let label = if review {
            ("bad", "NEEDS REVIEW".to_string())
        } else if c.unmonitored.is_some() {
            ("bad", "NOT WATCHED · no tamper reference".to_string())
        } else if state == "INVALID" && !pending {
            ("bad", "INVALID".into())
        } else if c.p.confirmed_by.is_some() && state != "INVALID" {
            (if state == "OK" { "ok" } else { "warn" }, format!("CONFIRMED · {state}"))
        } else {
            ("warn", if pending { "PROPOSED · awaiting confirmation".into() } else { state.to_string() })
        };
        let reasons: Vec<String> =
            q["review_reasons"].as_array().into_iter().flatten().filter_map(|r| r.as_str()).map(esc).collect();
        let cps: Vec<String> = q["checkpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                format!(
                    "tag {} edge {:+.2} %{}",
                    r["tag"],
                    r["edge_err_pct"].as_f64().unwrap_or(0.0),
                    r["cross_camera_m"]
                        .as_f64()
                        .map(|m| format!(", cameras agree within {:.1} cm", m * 100.0))
                        .unwrap_or_default()
                )
            })
            .collect();
        let last = c
            .last
            .as_ref()
            .map(|l| {
                let k = &l["check"];
                let lens = &k["lens"];
                let lens_txt = if lens.is_null() {
                    String::new()
                } else {
                    let st = lens["status"].as_str().unwrap_or("");
                    let tone = match st {
                        "OK" => "ok",
                        "DEGRADED" => "bad",
                        _ => "warn",
                    };
                    format!(
                        r#"<br>lens <span class="pill {tone}">{}</span> sharpness {} · contrast {} of the reference (median of {} checks){}"#,
                        esc(st),
                        lens["sharpness"],
                        lens["contrast"],
                        lens["samples"],
                        match st {
                            "DEGRADED" => " — clean the lens or housing window, then propose and confirm the calibration again",
                            "WARN" => " — schedule a lens clean",
                            _ => "",
                        }
                    )
                };
                format!(
                    "{} · deck shift {} m · rotation {}° · {} consecutive{}{}",
                    esc(k["class"].as_str().unwrap_or("")),
                    k["deck_shift_p90_m"],
                    k["rotation_deg"],
                    k["consecutive"],
                    if k["alarm"] == true {
                        format!(" · <b>ALARM {}</b>", esc(k["alarm_class"].as_str().unwrap_or("")))
                    } else {
                        String::new()
                    },
                    lens_txt
                )
            })
            .unwrap_or_else(|| match &c.unmonitored {
                Some(why) => format!("<b>not watched</b>: {}", esc(why)),
                None => "no check yet".into(),
            });
        let buttons = if eng {
            let mut x = String::new();
            // Confirm only for a pending proposal of a record that does not need review, on a watched camera
            if pending && c.unmonitored.is_none() {
                let _ = write!(
                    x,
                    r#"<form method="post" action="/api/calibration/{0}/confirm" style="display:inline"><button title="I checked the overlay: green GA lines lie on the deck lines">Confirm calibration</button></form> "#,
                    esc(name)
                );
            }
            if !review {
                let _ = write!(
                    x,
                    r#"<form method="post" action="/api/calibration/{0}/propose" style="display:inline"><button title="re-reads vg360-calib's output: after re-running it, or after the camera was put back">Propose again</button></form>"#,
                    esc(name)
                );
            }
            if cal.runs.ga.is_some() {
                let tip = "re-fit this camera against the permanent tags: snapshots from its stream, then its calibration is proposed by you; another engineer confirms";
                if cal.run_active() {
                    x.push_str(r#" <button disabled title="a calibration run is in progress">Re-fit (run in progress)</button>"#);
                } else {
                    let _ = write!(
                        x,
                        r#" <form method="post" action="/api/calibration/{0}/refit" style="display:inline"><button title="{1}">Re-fit</button></form>"#,
                        esc(name),
                        tip
                    );
                }
            }
            x
        } else {
            String::new()
        };
        let _ = write!(
            b,
            r#"<section class="card"><h3>{name} <small>calibration {id} · {method}</small> <span class="pill {tone}">{label}</span></h3>{hblock}
<div class="calgrid"><a href="/api/calibration/files/overlay_{id}.png" target="_blank"><img src="/api/calibration/files/overlay_{id}.png" alt="overlay {id}" loading="lazy"></a>
<dl><dt>focal</dt><dd>{f} px (vanishing points {vpf} px)</dd><dt>position</dt><dd>{pos} m · yaw {yaw}° · pitch {pitch}°</dd>
<dt>tags</dt><dd>{nt} in the fit · corner RMS {rms} px</dd><dt>GA lines</dt><dd>{gam} matched · line RMS {grms} px · {refined}</dd>
<dt>checkpoints</dt><dd>{cps}</dd><dt>coverage</dt><dd>{cov} m² · detection range {rng} m</dd>
<dt>review</dt><dd>{rev}</dd><dt>proposed</dt><dd>{pby} {pat}</dd><dt>confirmed</dt><dd>{cby} {cat}</dd><dt>tamper check</dt><dd>{last}</dd></dl></div>
<p class="note">Red: lines detected in the camera's background; green: the GA drawing projected through this calibration. Confirm only if the green lines lie on the deck's real lines.</p>{buttons}</section>"#,
            name = esc(name),
            hblock = hblock,
            id = esc(&c.id),
            method = esc(c.record["calibration"]["method"].as_str().unwrap_or("")),
            tone = label.0,
            label = esc(&label.1),
            f = c.record["calibration"]["intrinsics"]["f_px"],
            vpf = q["vp_focal_px"],
            pos = c.record["calibration"]["extrinsics"]["position_m"],
            yaw = c.record["calibration"]["extrinsics"]["yaw_deg"],
            pitch = c.record["calibration"]["extrinsics"]["pitch_down_deg"],
            nt = q["tags_in_fit"],
            rms = q["tag_corner_rms_px"],
            gam = q["match_ratio"],
            grms = q["rms_px"],
            refined = if q["ga_refined"] == true { "camera refined on the GA" } else { "tag solution kept" },
            cps = if cps.is_empty() { "none".into() } else { cps.join("; ") },
            cov = c.record["coverage"]["coverage_m2"],
            rng = c.record["coverage"]["max_detection_range_m"],
            rev = if reasons.is_empty() { "none".into() } else { reasons.join("; ") },
            pby = esc(c.p.proposed_by.as_deref().unwrap_or("—")),
            pat = esc(c.p.proposed_at.as_deref().unwrap_or("")),
            cby = esc(c.p.confirmed_by.as_deref().unwrap_or("—")),
            cat = esc(c.p.confirmed_at.as_deref().unwrap_or("")),
        );
    }
    if cal.file("ga_check.png").is_some() {
        b.push_str(r#"<section class="card embed"><h3>GA drawing, vectorised <small>outline blue, equipment green, stairs orange, mast marks red: check them against the sheet</small></h3><a href="/api/calibration/files/ga_check.png" target="_blank"><img class="plan" src="/api/calibration/files/ga_check.png" alt="vectorised GA drawing"></a></section>"#);
    }
    if !st.is_null() {
        let _ = write!(
            b,
            r#"<section class="card embed"><h3>Deck coverage <small>FOV of each camera, blind spots (walkable deck no camera sees a standing person on)</small></h3><img class="plan" src="/api/calibration/files/deck_coverage.svg" alt="deck coverage"></section>"#
        );
    }
    b.push_str(r#"<script src="/health.js" defer></script>"#);
    shell(app, who, "/calibration", &b)
}

/// A re-fit outcome's delta and motion source: " 4.1 cm · 0.62° · f +0.1 % · deck p90 5.0 cm · motion from tags".
fn refit_line(refit: &serde_json::Value) -> String {
    let d = &refit["delta"];
    let f = |k: &str| d[k].as_f64().unwrap_or(f64::NAN);
    let mut s = format!(
        " <small>{:.1} cm · {:.2}° · f {:+.1} % · deck p90 {:.1} cm",
        f("position_m") * 100.0,
        f("rotation_deg"),
        f("focal_pct"),
        f("deck_shift_p90_m") * 100.0
    );
    if let Some(m) = refit["motion_from"].as_str() {
        let _ = write!(s, " · motion from {}", esc(m));
    }
    s.push_str("</small>");
    s
}

/// The "Calibration runs" card: the newest runs with per-camera outcomes. `has_file(run id, file)` says
/// whether a run's file exists (overlay links); `links` maps site cameras to calibration ids.
pub fn runs_card(
    runs: &[crate::calib::Run],
    can_engineer: bool,
    schedule: &str,
    links: &[(String, String)],
    has_file: &dyn Fn(&str, &str) -> bool,
) -> String {
    use crate::calib::OutcomeResult;
    let mut b = format!(r#"<section class="card"><h3>Calibration runs</h3><p class="note">{}</p>"#, esc(schedule));
    if runs.is_empty() {
        b.push_str(r#"<p class="note">No runs yet.</p></section>"#);
        return b;
    }
    b.push_str("<table><tr><th>run</th><th>kind</th><th>phase</th><th>started</th><th>cameras</th><th></th></tr>");
    for r in runs {
        let mut cams = String::new();
        for (name, o) in &r.outcomes {
            let (tone, word) = match o.result {
                OutcomeResult::Ok => ("ok", "ok"),
                OutcomeResult::NeedsReview => ("warn", "needs review"),
                OutcomeResult::Failed => ("bad", "failed"),
            };
            let src = r.sources.get(name).map(|s| format!(" <small>{}</small>", esc(s))).unwrap_or_default();
            let overlay = links
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, cid)| format!("overlay_{cid}.png"))
                .filter(|f| has_file(&r.id, f))
                .map(|f| {
                    format!(r#" <a href="/api/calibration/runs/{}/files/{}" target="_blank">overlay</a>"#, esc(&r.id), esc(&f))
                })
                .unwrap_or_default();
            let refit = o.refit.as_ref().map(refit_line).unwrap_or_default();
            let _ = write!(
                cams,
                r#"<div>{} <span class="pill {tone}" title="{}">{word}</span>{src}{overlay}{refit}</div>"#,
                esc(name),
                esc(&o.reasons.join("; "))
            );
        }
        if r.outcomes.is_empty() {
            // a run in progress: the cameras it covers
            for c in &r.cameras {
                let _ = write!(cams, "<div>{}</div>", esc(c));
            }
        }
        let kind = match r.kind {
            crate::calib::RunKind::Manual => "manual",
            crate::calib::RunKind::Scheduled => "scheduled",
            crate::calib::RunKind::Refit => "re-fit",
        };
        let why = match (&r.trigger, r.auto) {
            (Some(t), true) => format!(" <small>(auto: {})</small>", esc(t)),
            (Some(t), false) => format!(" <small>({})</small>", esc(t)),
            _ => String::new(),
        };
        let mut act = String::new();
        if let Some(by) = &r.promoted_by {
            let _ = write!(act, "proposed by {}", esc(by));
        } else if can_engineer
            && r.phase == "done"
            && r.finished_at.is_some()
            && r.outcomes.values().any(|o| o.result == OutcomeResult::Ok)
        {
            let _ = write!(
                act,
                r#"<form method="post" action="/api/calibration/runs/{}/propose" style="display:inline"><button title="make this run's results the current ones, proposed by you: another engineer confirms">Propose this run</button></form>"#,
                esc(&r.id)
            );
        }
        let _ = write!(
            b,
            "<tr><td><code>{}</code></td><td>{kind}{why}</td><td>{}</td><td>{}</td><td>{cams}</td><td>{act}</td></tr>",
            esc(&r.id),
            esc(&r.phase),
            esc(&r.started_at)
        );
    }
    b.push_str("</table></section>");
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::{Health, Reason, Status};

    fn st(health: Health, reason: Option<Reason>, detail: &str) -> Status {
        Status { health, reason, detail: detail.into(), next_step: "Restore the camera feed".into() }
    }

    fn fixture_run(id: &str, phase: &str, results: &[(&str, crate::calib::OutcomeResult, &str)]) -> crate::calib::Run {
        use crate::calib::{Outcome, Run, RunKind};
        Run {
            started_by: "ana".into(),
            started_at: "2026-01-01T00:00:00Z".into(),
            phase: phase.into(),
            captured: Default::default(),
            message: String::new(),
            finished_at: (phase == "done").then(|| "2026-01-01T00:05:00Z".into()),
            id: id.into(),
            kind: RunKind::Scheduled,
            sources: results.iter().map(|(n, ..)| (n.to_string(), "onvif".to_string())).collect(),
            outcomes: results
                .iter()
                .map(|(n, r, why)| {
                    (n.to_string(), Outcome { result: *r, reasons: vec![why.to_string()], record_sha256: None, refit: None })
                })
                .collect(),
            manifest_sha256: None,
            promoted_by: None,
            promoted_at: None,
            kept: vec![],
            cameras: vec![],
            trigger: None,
            base_twin_sha256: None,
            auto: false,
        }
    }

    #[test]
    fn runs_card_pills_escaping_and_propose_button() {
        use crate::calib::OutcomeResult::*;
        let mut promoted = fixture_run("R3", "done", &[("c1", Ok, "")]);
        promoted.promoted_by = Some("bo".into());
        let runs = vec![
            fixture_run("R1", "done", &[("c1", Ok, ""), ("c2", NeedsReview, "tags <b>few</b>"), ("c3", Failed, "no frames")]),
            fixture_run("R2", "done", &[("c1", Failed, "x")]),
            promoted,
            fixture_run("R4", "capturing", &[("c1", Ok, "")]),
        ];
        let links = vec![("c1".to_string(), "CAL-1".to_string())];
        let has = |id: &str, f: &str| id == "R1" && f == "overlay_CAL-1.png";
        let eng = runs_card(&runs, true, "Automatic runs: every 24 h; next in ~5 min", &links, &has);
        assert!(eng.contains("Automatic runs: every 24 h; next in ~5 min"), "{eng}");
        assert!(
            eng.contains(r#"class="pill ok""#) && eng.contains(r#"class="pill warn" title="tags &lt;b&gt;few&lt;/b&gt;""#),
            "{eng}"
        );
        assert!(eng.contains(r#"class="pill bad""#) && !eng.contains("<b>few</b>"), "{eng}");
        assert!(eng.contains("/api/calibration/runs/R1/files/overlay_CAL-1.png"), "{eng}");
        assert!(eng.contains("/api/calibration/runs/R1/propose"), "{eng}");
        assert!(!eng.contains("/runs/R2/propose") && !eng.contains("/runs/R3/propose") && !eng.contains("/runs/R4/propose"));
        assert!(eng.contains("proposed by bo"));
        let view = runs_card(&runs, false, "Automatic runs: off", &links, &has);
        assert!(!view.contains("Propose this run") && view.contains("Automatic runs: off"));
        assert!(runs_card(&[], true, "x", &links, &has).contains("No runs yet"));
    }

    #[test]
    fn runs_card_shows_a_refit_with_its_delta_and_trigger() {
        use crate::calib::OutcomeResult::*;
        let mut r = fixture_run("RF", "done", &[("c1", Ok, "")]);
        r.kind = crate::calib::RunKind::Refit;
        r.cameras = vec!["c1".into()];
        r.trigger = Some("drift: median 3.1 px <x>".into());
        r.auto = true;
        r.outcomes.get_mut("c1").unwrap().refit = Some(serde_json::json!({
            "delta": {"position_m": 0.041, "rotation_deg": 0.62, "focal_pct": 0.1, "deck_shift_p90_m": 0.05},
            "rms_px": 0.4, "tags_used": [1, 2], "motion_from": "tags"
        }));
        let h = runs_card(&[r.clone()], true, "x", &[], &|_, _| false);
        assert!(h.contains("re-fit") && h.contains("auto: drift: median 3.1 px &lt;x&gt;"), "{h}");
        assert!(h.contains("4.1 cm · 0.62° · f +0.1 % · deck p90 5.0 cm · motion from tags"), "{h}");
        assert!(h.contains("/api/calibration/runs/RF/propose"), "{h}");
        r.auto = false;
        r.trigger = Some("engineer".into());
        assert!(runs_card(&[r], true, "x", &[], &|_, _| false).contains("<small>(engineer)</small>"));
    }

    #[test]
    fn needs_assistance_block_shows_reason_and_next_step() {
        let s = st(Health::NeedsAssistance, Some(Reason::StreamDown), "no frames");
        let h = health_block("cam-1", &s);
        assert!(h.contains(r#"class="pill bad""#), "{h}");
        assert!(h.contains("STREAM_DOWN") && h.contains("Next step: Restore the camera feed"), "{h}");
        assert!(h.contains(r#"data-health-cam="cam-1""#));
    }

    #[test]
    fn detail_is_escaped() {
        let h = health_block("c", &st(Health::NeedsAssistance, Some(Reason::Blocked), "<b>x"));
        assert!(h.contains("&lt;b&gt;x") && !h.contains("<b>x"), "{h}");
    }

    #[test]
    fn ok_has_no_note() {
        let h = health_block("c", &st(Health::Ok, None, ""));
        assert!(h.contains(r#"class="pill ok""#) && !h.contains("data-health-note>"), "{h}");
        assert!(health_pill(&st(Health::AutoCorrecting, None, "")).contains("pill warn"));
    }

    #[test]
    fn banner_counts_and_hides() {
        let mut m = std::collections::BTreeMap::new();
        m.insert("a".to_string(), st(Health::Ok, None, ""));
        assert!(health_banner(&m).contains(" hidden"));
        m.insert("b".to_string(), st(Health::NeedsAssistance, Some(Reason::ViewLost), "x"));
        m.insert("c".to_string(), st(Health::NeedsAssistance, Some(Reason::Blocked), "x"));
        let h = health_banner(&m);
        assert!(h.contains("2 cameras need manual assistance") && !h.contains(" hidden"), "{h}");
        assert!(h.contains("b, c"));
    }
}

// ------------------------------------------------------------------ incidents (C1 + C3)

fn sev_tone(s: &str) -> &'static str {
    match s {
        "critical" => "bad",
        "high" => "warn",
        _ => "",
    }
}

pub fn incidents(app: &App, who: &Identity) -> String {
    let list = app.incidents.list();
    let mut b = String::from(
        r#"<h1>Incidents</h1><p class="note">Alerts of <b>armed</b> rules open incidents: one per rule and zone while detections keep coming within the rule's window (a re-identified person joins the same incident). Shadow rules only record observations. Each incident moves through a lifecycle checked in Lean (<code>proofs/Incident.lean</code>): one step forward at a time, the only step back is a rejected draft, and an incident closes only when every corrective action (CAPA) is verified by someone other than the person who added it.</p>"#,
    );
    let stops = app.incidents.open_stop_work();
    if !stops.is_empty() && who.can(crate::auth::Role::Operator) {
        b.push_str(r#"<section class="card"><h3>Stop Work notices</h3><ul class="alerts">"#);
        for n in &stops {
            let id = esc(n["incident"].as_str().unwrap_or(""));
            let _ = write!(
                b,
                r#"<li class="raised"><span class="chip r">{}</span><span class="who">{} · {} · incident {id}</span><form method="post" action="/api/stop-work/{id}/ack" style="display:inline"><button>Acknowledge</button></form></li>"#,
                esc(n["rule"].as_str().unwrap_or("")),
                esc(n["zone"].as_str().unwrap_or("")),
                esc(n["at"].as_str().unwrap_or(""))
            );
        }
        b.push_str("</ul></section>");
    }
    if list.is_empty() {
        b.push_str(r#"<section class="card"><p class="note">No incidents yet.</p></section>"#);
        return shell(app, who, "/incidents", &b);
    }
    b.push_str(r#"<section class="card"><table class="grid"><tr><th>incident</th><th>rule</th><th>zone</th><th>severity</th><th>state</th><th>alerts</th><th>opened</th><th></th></tr>"#);
    for i in &list {
        let sev = format!("{:?}", i.severity).to_lowercase();
        let _ = write!(
            b,
            r#"<tr><td><a href="/incidents/{id}">{id}</a></td><td>{rule}</td><td>{zone}</td><td><span class="pill {st}">{sev}</span></td><td><span class="pill {tone}">{state}</span></td><td>{n}</td><td>{at}</td><td>{flags}</td></tr>"#,
            id = esc(&i.id),
            rule = esc(&i.rule),
            zone = esc(&i.zone),
            st = sev_tone(&sev),
            sev = sev,
            tone = crate::incidents::state_tone(i.state),
            state = i.state.label(),
            n = i.alerts.len(),
            at = esc(&i.opened_at),
            flags = [i.stop_work.then_some("stop work"), i.pattern.then_some("pattern")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    b.push_str("</table></section>");
    shell(app, who, "/incidents", &b)
}

/// C4: the incident's severity on the operator's risk matrix (the site's rule pack), its
/// assessments, and for engineers the form to assess it.
fn severity_card(app: &App, i: &vg360_incident::Incident, eng: bool) -> String {
    use hse_calculators::risk::RiskBand;
    let pack = &crate::hse::current(app).pack;
    let p = &pack.pack;
    let mut b = String::from(
        r#"<section class="card"><h3>Severity <small>likelihood × consequence on the operator's risk matrix</small></h3>"#,
    );
    let last = i.assessments.last();
    let _ = write!(
        b,
        r#"<p class="note">{}{}</p>"#,
        match last {
            None => format!(
                "Provisional: <b>{}</b>, the rule's severity. Only a person changes it, by assessing it below.",
                format!("{:?}", i.severity).to_lowercase()
            ),
            Some(a) => format!(
                "<b>{}</b>: assessed by {} at {} as L{} × C{} = {} <b>{}</b> ({}), on pack <code>{}</code>.",
                format!("{:?}", a.severity).to_lowercase(),
                esc(&a.by),
                esc(&a.at),
                a.likelihood,
                a.consequence,
                a.score,
                esc(&a.band),
                esc(&a.band_action),
                esc(&a.pack)
            ),
        },
        if i.pattern { " <b>A repeated pattern: reassess the severity.</b>" } else { "" }
    );
    let Some(m) = &p.risk_matrix else {
        let _ = write!(
            b,
            r#"<p class="note">Rule pack <code>{}</code> has no risk matrix, so severity cannot be assessed. Name a pack with one in <code>[hse] pack</code>.</p></section>"#,
            esc(&p.pack.id)
        );
        return b;
    };
    // the matrix: likelihood rows (high at the top), consequence columns
    b.push_str(r#"<table class="matrix"><tr><th>L \ C</th>"#);
    for c in 1..=m.size {
        let _ = write!(b, "<th>{c}</th>");
    }
    b.push_str("</tr>");
    for l in (1..=m.size).rev() {
        let _ = write!(b, "<tr><th>{l}</th>");
        for c in 1..=m.size {
            let band = p.risk_band(l, c).ok().flatten();
            let tone = match band.map(|x| x.band) {
                Some(RiskBand::Low) => "ok",
                Some(RiskBand::Medium) => "",
                Some(RiskBand::High) => "warn",
                _ => "bad",
            };
            let here = last.is_some_and(|a| a.likelihood == l && a.consequence == c);
            let _ = write!(
                b,
                r#"<td class="{tone}{}" title="{}">{} <small>{}</small></td>"#,
                if here { " here" } else { "" },
                esc(&band.map(|x| x.action.clone()).unwrap_or_default()),
                l * c,
                esc(&band.map(|x| x.name.clone()).unwrap_or_default())
            );
        }
        b.push_str("</tr>");
    }
    let _ = write!(
        b,
        r#"</table><p class="note">Matrix from rule pack <code>{} {}</code> ({}): {}.</p>"#,
        esc(&p.pack.id),
        esc(&p.pack.version),
        if p.pack.status == hse_calculators::packs::PackStatus::Draft { "draft" } else { "approved" },
        esc(&m.source)
    );
    if eng && !i.state.terminal() {
        let opts = |name: &str| {
            let mut o = format!(r#"<select name="{name}">"#);
            for v in 1..=m.size {
                let _ = write!(o, "<option>{v}</option>");
            }
            o + "</select>"
        };
        let _ = write!(
            b,
            r#"<form method="post" action="/api/incidents/{}/assess" class="assess"><label>likelihood {}</label><label>consequence {}</label><input name="note" placeholder="reason (what makes it this likely, this severe)" required><button>Assess</button></form>"#,
            esc(&i.id),
            opts("likelihood"),
            opts("consequence")
        );
    }
    if i.assessments.len() > 1 {
        b.push_str(r#"<ul class="alerts">"#);
        for a in i.assessments.iter().rev().skip(1) {
            let _ = write!(
                b,
                r#"<li><span class="who">{} · {} · L{} × C{} = {} {}</span> <span class="note">{}</span></li>"#,
                esc(&a.at),
                esc(&a.by),
                a.likelihood,
                a.consequence,
                a.score,
                esc(&a.band),
                esc(&a.reason)
            );
        }
        b.push_str("</ul>");
    }
    b.push_str("</section>");
    b
}

/// C2: one evidence clip: its frames, sealed hash (verified now), retention and exports.
pub fn clip(app: &App, who: &Identity, id: &str) -> String {
    let Some(m) = app.clips.meta(id) else {
        return shell(app, who, "/incidents", &format!(r#"<h1>Clip</h1><p class="note">No clip {}.</p>"#, esc(id)));
    };
    let v = app.clips.verify(id);
    let verified = v["verified"].as_bool();
    let manifest = app.clips.manifest(id).ok();
    let incident: Option<String> = crate::lk(&app.incidents.store)
        .values()
        .find(|i| i.alerts.iter().any(|a| a.clip.as_deref() == Some(id)))
        .map(|i| i.id.clone());
    let mut b = format!(
        r#"<h1>{id} <small>{cam} · {rule}</small> <span class="pill {tone}">{state}</span></h1>
<section class="card"><h3>Sealed evidence <small>the pack is kept unblurred and never edited; exports blur heads</small></h3><dl>
<dt>alert</dt><dd><code>{alert}</code>{inc}</dd>
<dt>clip</dt><dd>{frames} frames over {secs} s ending at the alert · rule version {ver} · zone {zone}</dd>
<dt>sealed SHA-256</dt><dd><code>{sha}</code> · {bytes} bytes · created {at}</dd>
<dt>verified now</dt><dd>{check}</dd>
<dt>retention</dt><dd>{ret}</dd></dl></section>"#,
        id = esc(&m.id),
        cam = esc(&m.camera),
        rule = esc(&m.rule),
        tone = match verified {
            Some(true) => "ok",
            Some(false) => "bad",
            None => "",
        },
        state = match verified {
            Some(true) => "hash verified",
            Some(false) => "HASH MISMATCH",
            None => "deleted",
        },
        alert = esc(&m.alert_id),
        inc = incident.map(|i| format!(r#" · incident <a href="/incidents/{0}">{0}</a>"#, esc(&i))).unwrap_or_default(),
        frames = m.frames,
        secs = m.seconds,
        ver = manifest
            .as_ref()
            .and_then(|x| x["rule_version"].as_u64())
            .map_or_else(|| "unversioned".to_string(), |v| format!("v{v}")),
        zone = esc(manifest.as_ref().and_then(|x| x["zone"].as_str()).unwrap_or("")),
        sha = esc(&m.sha256),
        bytes = m.bytes,
        at = esc(&m.created_at),
        check = match verified {
            Some(true) => "the pack on disk matches the sealed hash".to_string(),
            Some(false) => format!("<b>does not match</b>: {}", esc(&v.to_string())),
            None => "pack deleted; the sealed record and hash remain".to_string(),
        },
        ret = esc(&app.clips.retention(app, &m)),
    );
    if m.deleted_at.is_none() && verified == Some(true) {
        let _ = write!(
            b,
            r#"<section class="card"><h3>Frames <small>as the analytics saw them, unblurred: for authorised console users only</small></h3>
<img id="clipf" class="clipframe" alt="clip frame"><p class="note" id="clipc"></p>
<script>(()=>{{const n={n};let i=0;const img=document.getElementById('clipf'),c=document.getElementById('clipc');
function s(){{img.src='/api/clips/{id}/frame/'+i;c.textContent=(i+1)+' / '+n;i=(i+1)%n;setTimeout(s,i===0?1200:400)}}if(n>0)s()}})();</script></section>"#,
            n = m.frames,
            id = esc(&m.id)
        );
        if who.can(crate::auth::Role::Operator) {
            let _ = write!(
                b,
                r#"<section class="card"><h3>Export <small>operators and above; each export is logged in the evidence record</small></h3>
<p class="note">The export is a zip of the frames with every detected person's head band and every detected hard hat (with the face below it) blurred, a player page and a manifest naming the sealed hash. The sealed pack is not changed. Only what the detector found is blurred: check the export before it leaves the site.</p>
<form method="post" action="/api/clips/{}/export"><button>Export with heads blurred</button></form></section>"#,
                esc(&m.id)
            );
        }
    }
    if !m.exports.is_empty() {
        b.push_str(r#"<section class="card"><h3>Exports</h3><ul class="alerts">"#);
        for e in &m.exports {
            let _ = write!(
                b,
                r#"<li><span class="who">{} · {}</span> <code>{}</code></li>"#,
                esc(&e.at),
                esc(&e.by),
                esc(&e.sha256.chars().take(16).collect::<String>())
            );
        }
        b.push_str("</ul></section>");
    }
    shell(app, who, "/incidents", &b)
}

pub fn incident(app: &App, who: &Identity, id: &str) -> String {
    let Some(i) = crate::lk(&app.incidents.store).get(id).cloned() else {
        return shell(app, who, "/incidents", &format!(r#"<h1>Incident</h1><p class="note">No incident {}.</p>"#, esc(id)));
    };
    use vg360_incident::State;
    let sev = format!("{:?}", i.severity).to_lowercase();
    let mut b = format!(
        r#"<h1>{id} <small>{rule} · {zone}</small> <span class="pill {tone}">{state}</span> <span class="pill {st}">{sev}</span></h1>
<p class="note">Opened {at}; severity by {sevby}; cameras {cams}; tracks {tracks}{flags}.</p>"#,
        id = esc(&i.id),
        rule = esc(&i.rule),
        zone = esc(&i.zone),
        tone = crate::incidents::state_tone(i.state),
        state = i.state.label(),
        st = sev_tone(&sev),
        sev = sev,
        at = esc(&i.opened_at),
        sevby = esc(&i.severity_by),
        cams = esc(&i.cameras.iter().cloned().collect::<Vec<_>>().join(", ")),
        tracks = esc(&i.tracks.iter().cloned().collect::<Vec<_>>().join(", ")),
        flags = if i.stop_work { " · Stop Work sent" } else { "" },
    );
    // evidence: the alerts with their snapshots
    b.push_str(r#"<section class="card"><h3>Evidence</h3><ul class="alerts">"#);
    for a in &i.alerts {
        let _ = write!(
            b,
            r#"<li><span class="who">{cam} · {track} · </span><span class="snap"><a href="/api/evidence/{id}/snapshot.jpg" target="_blank">snapshot</a> <code>{sha}</code>{clip} <small>{id}</small></span></li>"#,
            cam = esc(&a.camera),
            track = esc(a.track.as_deref().unwrap_or("")),
            id = esc(&a.alert_id),
            sha = esc(&a.snapshot_sha256.chars().take(10).collect::<String>()),
            clip = a.clip.as_ref().map(|c| format!(r#" · <a href="/clips/{0}">clip</a>"#, esc(c))).unwrap_or_default()
        );
    }
    b.push_str("</ul></section>");
    // investigation
    let op = who.can(crate::auth::Role::Operator);
    let eng = who.can(crate::auth::Role::Engineer);
    let form = |action: &str, label: &str, field: Option<&str>| -> String {
        let f = field
            .map(|ph| format!(r#"<textarea name="note" rows="3" placeholder="{}" required></textarea>"#, esc(ph)))
            .unwrap_or_default();
        format!(
            r#"<form method="post" action="/api/incidents/{}/{action}" class="stack">{f}<button>{label}</button></form>"#,
            esc(&i.id)
        )
    };
    let _ = write!(
        b,
        r#"<section class="card"><h3>Investigation</h3><p>{}</p>"#,
        i.draft
            .as_ref()
            .map(|d| format!("<b>Draft</b> by {}: {}", esc(i.drafted_by.as_deref().unwrap_or("")), esc(d)))
            .unwrap_or_else(|| "No draft yet.".into())
    );
    if let Some(r) = &i.reviewed_by {
        let _ = write!(b, "<p>Approved by {}.</p>", esc(r));
    }
    match i.state {
        State::Open if op => {
            b.push_str(&form("investigate", "Take it: start investigating", None));
            if eng {
                b.push_str(&form("dismiss", "Dismiss (not an incident)", Some("why it is not an incident")));
            }
        }
        State::Investigating => {
            if op {
                b.push_str(&form("draft", "Save the draft", Some("what happened, the direct and underlying causes")));
            }
            if eng {
                b.push_str(&form("dismiss", "Dismiss (not an incident)", Some("why it is not an incident")));
            }
        }
        State::Drafted => {
            if op {
                b.push_str(&form("revise", "Revise the draft", Some("the revised draft")));
            }
            if eng {
                b.push_str(&form("approve", "Approve (four eyes: not the author)", None));
            }
        }
        State::Reviewed if eng => {
            b.push_str(&form("reject", "Reject the draft", Some("what is missing")));
            b.push_str(&form("open-capa", "Open the CAPA (add at least one first)", None));
        }
        _ => {}
    }
    b.push_str("</section>");
    // CAPA
    b.push_str(r#"<section class="card"><h3>Corrective and preventive actions</h3>"#);
    if i.capas.is_empty() {
        b.push_str(r#"<p class="note">None yet.</p>"#);
    } else {
        b.push_str(r#"<table class="grid"><tr><th>CAPA</th><th>action</th><th>owner</th><th>added by</th><th>verified</th><th></th></tr>"#);
        for c in &i.capas {
            let verify = if eng && i.state == State::CapaOpen && c.verified_by.is_none() {
                format!(
                    r#"<form method="post" action="/api/incidents/{}/capa-verify"><input type="hidden" name="capa" value="{}"><button>Verify</button></form>"#,
                    esc(&i.id),
                    esc(&c.id)
                )
            } else {
                String::new()
            };
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{verify}</td></tr>",
                esc(&c.id),
                esc(&c.text),
                esc(&c.owner),
                esc(&c.added_by),
                c.verified_by
                    .as_ref()
                    .map(|v| format!("{} {}", esc(v), esc(c.verified_at.as_deref().unwrap_or(""))))
                    .unwrap_or_else(|| "—".into())
            );
        }
        b.push_str("</table>");
    }
    if op && matches!(i.state, State::Reviewed | State::CapaOpen) {
        let _ = write!(
            b,
            r#"<form method="post" action="/api/incidents/{}/capa-add" class="stack"><input name="text" placeholder="the action" required><input name="owner" placeholder="owner" required><button>Add a CAPA</button></form>"#,
            esc(&i.id)
        );
    }
    if eng && i.state == State::CapaOpen {
        b.push_str(&form("close", "Close the incident (every CAPA verified)", None));
    }
    b.push_str("</section>");
    b.push_str(&severity_card(app, &i, eng));
    // history
    b.push_str(r#"<section class="card"><h3>History</h3><ul class="alerts">"#);
    for h in &i.history {
        let _ = write!(
            b,
            r#"<li><span class="who">{} · {} · {} · {} → {}</span> <span class="note">{}</span></li>"#,
            esc(&h.at),
            esc(&h.who),
            esc(&h.action),
            h.from.label(),
            h.to.label(),
            esc(&h.note)
        );
    }
    b.push_str("</ul></section>");
    shell(app, who, "/incidents", &b)
}
