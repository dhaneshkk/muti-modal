//! Stage 2 (C1): which raised alerts become incidents, how they are grouped, and what else they trigger.
use crate::lifecycle::{AlertRef, Incident, Severity, State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Per-rule incident policy (`[incidents]` / `[incidents.rules.<RULE>]` in site.toml).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// a detection within this many seconds of the incident's last one joins it (same rule and zone)
    pub window_s: f64,
    /// this many incidents of the same rule and zone within `pattern_window_s` is a pattern
    pub pattern_count: u32,
    /// the pattern window (a shift: 12 h)
    pub pattern_window_s: f64,
    /// a new incident of this rule sends a Stop Work notice (console, beacon/horn: never an interlock)
    pub stop_work: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { window_s: 600.0, pattern_count: 3, pattern_window_s: 12.0 * 3600.0, stop_work: false }
    }
}

impl Policy {
    pub fn check(&self) -> Result<(), String> {
        if !(self.window_s.is_finite() && self.window_s > 0.0) {
            return Err("window_s must be more than 0".into());
        }
        if self.pattern_count < 2 {
            return Err("pattern_count must be at least 2".into());
        }
        if !(self.pattern_window_s.is_finite() && self.pattern_window_s >= self.window_s) {
            return Err("pattern_window_s must be at least window_s".into());
        }
        Ok(())
    }
}

/// One raised alert, after the rule gate decided whether its rule is armed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    pub rule: String,
    pub severity: Option<String>,
    pub armed: bool,
    pub camera: String,
    /// the zone the subject is in (first of the track's `inside` zones), else `camera:<name>`
    pub zone: String,
    pub t: f64,
    pub track: Option<String>,
    pub alert_id: String,
    pub snapshot_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "effect", rename_all = "kebab-case")]
pub enum Effect {
    /// a shadow rule's alert: recorded with `armed: false`, never an incident
    Observation {
        rule: String,
        zone: String,
        alert_id: String,
    },
    Opened {
        incident: String,
    },
    Attached {
        incident: String,
        alerts: usize,
    },
    /// `count` incidents of the same rule and zone within `window_s` (raised once per window)
    Pattern {
        rule: String,
        zone: String,
        count: usize,
        window_s: f64,
        incident: String,
    },
    /// notify the rig at once: console banner and evidence; beacon/horn through the site-signal relay
    StopWork {
        incident: String,
        rule: String,
        zone: String,
        camera: String,
        t: f64,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Gate {
    pub default: Policy,
    pub policies: BTreeMap<String, Policy>,
    /// key (rule|zone) -> last epoch used: every new incident of the key takes the next one (I4)
    epochs: BTreeMap<String, u64>,
    /// key -> the incident detections of the key join while its window lasts
    open: BTreeMap<String, String>,
    /// key -> opening times inside the pattern window
    openings: BTreeMap<String, Vec<f64>>,
    /// key -> when the last pattern was raised
    patterned: BTreeMap<String, f64>,
}

fn key(rule: &str, zone: &str) -> String {
    format!("{rule}|{zone}")
}

/// Incident ids: `<rule>.<zone>.<epoch>` with anything outside `[A-Za-z0-9_-]` replaced (the epoch makes
/// them unique per key; vesdb's create-only write refuses a repeat).
pub fn incident_id(rule: &str, zone: &str, epoch: u64) -> String {
    let clean =
        |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect::<String>();
    format!("{}.{}.{epoch}", clean(rule), clean(zone))
}

impl Gate {
    pub fn new(default: Policy, policies: BTreeMap<String, Policy>) -> Gate {
        Gate { default, policies, ..Default::default() }
    }

    pub fn policy(&self, rule: &str) -> &Policy {
        self.policies.get(rule).unwrap_or(&self.default)
    }

    /// Keep the learnt state (epochs, open keys, pattern counts) of a saved gate, with this gate's policies.
    pub fn restore(&mut self, saved: Gate) {
        self.epochs = saved.epochs;
        self.open = saved.open;
        self.openings = saved.openings;
        self.patterned = saved.patterned;
    }

    /// One raised alert. `incidents` is the server's incident store (by id); `at` the wall-clock time.
    pub fn on_detection(&mut self, d: &Detection, incidents: &mut BTreeMap<String, Incident>, at: &str) -> Vec<Effect> {
        if !d.armed {
            return vec![Effect::Observation { rule: d.rule.clone(), zone: d.zone.clone(), alert_id: d.alert_id.clone() }];
        }
        let p = self.policy(&d.rule).clone();
        let k = key(&d.rule, &d.zone);
        let alert = AlertRef {
            alert_id: d.alert_id.clone(),
            camera: d.camera.clone(),
            t: d.t,
            track: d.track.clone(),
            snapshot_sha256: d.snapshot_sha256.clone(),
        };
        let sev = Severity::parse(d.severity.as_deref());
        // join the key's incident while it is not terminal and within its window
        if let Some(inc) = self.open.get(&k).and_then(|id| incidents.get_mut(id)) {
            if !inc.state.terminal() && d.t >= inc.last_t && d.t - inc.last_t <= p.window_s {
                inc.last_t = d.t;
                inc.cameras.insert(d.camera.clone());
                if let Some(t) = &d.track {
                    inc.tracks.insert(t.clone());
                }
                inc.alerts.push(alert);
                inc.raise_severity(sev, "rule");
                return vec![Effect::Attached { incident: inc.id.clone(), alerts: inc.alerts.len() }];
            }
        }
        // a new incident: the key's next epoch
        let epoch = {
            let e = self.epochs.entry(k.clone()).or_insert(0);
            *e += 1;
            *e
        };
        let mut id = incident_id(&d.rule, &d.zone, epoch);
        // never reuse an id (a store restored without the gate's state, say)
        let mut epoch = epoch;
        while incidents.contains_key(&id) {
            epoch += 1;
            id = incident_id(&d.rule, &d.zone, epoch);
        }
        self.epochs.insert(k.clone(), epoch);
        let inc = Incident {
            id: id.clone(),
            rule: d.rule.clone(),
            zone: d.zone.clone(),
            epoch,
            state: State::Open,
            severity: sev,
            severity_by: "rule".into(),
            opened_t: d.t,
            last_t: d.t,
            opened_at: at.into(),
            cameras: [d.camera.clone()].into(),
            tracks: d.track.iter().cloned().collect(),
            alerts: vec![alert],
            capas: vec![],
            history: vec![],
            draft: None,
            drafted_by: None,
            reviewed_by: None,
            stop_work: p.stop_work,
            pattern: false,
        };
        incidents.insert(id.clone(), inc);
        self.open.insert(k.clone(), id.clone());
        let mut out = vec![Effect::Opened { incident: id.clone() }];
        if p.stop_work {
            out.push(Effect::StopWork {
                incident: id.clone(),
                rule: d.rule.clone(),
                zone: d.zone.clone(),
                camera: d.camera.clone(),
                t: d.t,
            });
        }
        // pattern: N openings of the key within the pattern window, raised once per window
        let o = self.openings.entry(k.clone()).or_default();
        o.retain(|t| d.t - *t <= p.pattern_window_s);
        o.push(d.t);
        let n = o.len();
        let quiet = self.patterned.get(&k).is_none_or(|t| d.t - t > p.pattern_window_s);
        if n >= p.pattern_count as usize && quiet {
            self.patterned.insert(k, d.t);
            if let Some(i) = incidents.get_mut(&id) {
                i.pattern = true;
                // a repeated hazard is one level more serious (stage 4 may only raise it)
                let up = match i.severity {
                    Severity::Low => Severity::Medium,
                    Severity::Medium => Severity::High,
                    _ => Severity::Critical,
                };
                i.raise_severity(up, "pattern");
            }
            out.push(Effect::Pattern {
                rule: d.rule.clone(),
                zone: d.zone.clone(),
                count: n,
                window_s: p.pattern_window_s,
                incident: id,
            });
        }
        out
    }

    /// An incident reached a terminal state: its key no longer collects detections (the next one opens a
    /// new incident with the next epoch, I4).
    pub fn closed(&mut self, inc: &Incident) {
        let k = key(&inc.rule, &inc.zone);
        if self.open.get(&k) == Some(&inc.id) {
            self.open.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::Action;

    fn det(rule: &str, zone: &str, t: f64, track: &str, armed: bool) -> Detection {
        Detection {
            rule: rule.into(),
            severity: Some("high".into()),
            armed,
            camera: "CAM-01".into(),
            zone: zone.into(),
            t,
            track: Some(track.into()),
            alert_id: format!("a{t}"),
            snapshot_sha256: "00".into(),
        }
    }

    #[test]
    fn shadow_alerts_are_observations() {
        let mut g = Gate::default();
        let mut s = BTreeMap::new();
        let e = g.on_detection(&det("EDGE", "Z1", 0.0, "W1", false), &mut s, "t");
        assert!(matches!(e[..], [Effect::Observation { .. }]));
        assert!(s.is_empty());
    }

    #[test]
    fn dedup_by_rule_zone_window_with_epochs() {
        let mut g = Gate::new(Policy { window_s: 60.0, ..Default::default() }, BTreeMap::new());
        let mut s = BTreeMap::new();
        g.on_detection(&det("HELMET_RA", "Z1", 0.0, "W1", true), &mut s, "t");
        // the same person re-identified after occlusion (new track id) joins the same incident
        let e = g.on_detection(&det("HELMET_RA", "Z1", 30.0, "W7", true), &mut s, "t");
        assert_eq!(e, vec![Effect::Attached { incident: "HELMET_RA.Z1.1".into(), alerts: 2 }]);
        assert_eq!(s["HELMET_RA.Z1.1"].tracks.len(), 2);
        // another zone, another rule: separate incidents
        g.on_detection(&det("HELMET_RA", "Z2", 31.0, "W2", true), &mut s, "t");
        g.on_detection(&det("VEST_RA", "Z1", 32.0, "W1", true), &mut s, "t");
        assert_eq!(s.len(), 3);
        // past the window: a new incident, next epoch
        let e = g.on_detection(&det("HELMET_RA", "Z1", 200.0, "W1", true), &mut s, "t");
        assert_eq!(e[0], Effect::Opened { incident: "HELMET_RA.Z1.2".into() });
        // a dismissed incident does not collect the next detection
        let i = s.get_mut("HELMET_RA.Z1.2").unwrap();
        i.apply(Action::Dismiss, "ana", "t", "drill").unwrap();
        let i = i.clone();
        g.closed(&i);
        let e = g.on_detection(&det("HELMET_RA", "Z1", 210.0, "W1", true), &mut s, "t");
        assert_eq!(e[0], Effect::Opened { incident: "HELMET_RA.Z1.3".into() });
    }

    #[test]
    fn stop_work_and_patterns() {
        let mut pol = BTreeMap::new();
        pol.insert("LIFT".to_string(), Policy { window_s: 10.0, pattern_count: 3, pattern_window_s: 3600.0, stop_work: true });
        let mut g = Gate::new(Policy::default(), pol);
        let mut s = BTreeMap::new();
        let e = g.on_detection(&det("LIFT", "DROP-1", 0.0, "W1", true), &mut s, "t");
        assert!(matches!(e[1], Effect::StopWork { .. }));
        g.on_detection(&det("LIFT", "DROP-1", 100.0, "W1", true), &mut s, "t");
        let e = g.on_detection(&det("LIFT", "DROP-1", 200.0, "W1", true), &mut s, "t");
        assert!(e.iter().any(|x| matches!(x, Effect::Pattern { count: 3, .. })), "{e:?}");
        assert!(s["LIFT.DROP-1.3"].pattern);
        assert_eq!(s["LIFT.DROP-1.3"].severity, Severity::Critical, "a pattern raises high to critical");
        // raised once per window
        let e = g.on_detection(&det("LIFT", "DROP-1", 300.0, "W1", true), &mut s, "t");
        assert!(!e.iter().any(|x| matches!(x, Effect::Pattern { .. })));
    }

    #[test]
    fn a_restored_gate_never_reuses_an_id() {
        let mut g = Gate::default();
        let mut s = BTreeMap::new();
        g.on_detection(&det("FIRE_DECK", "Z1", 0.0, "scene", true), &mut s, "t");
        let mut fresh = Gate::default(); // epochs lost
        let e = fresh.on_detection(&det("FIRE_DECK", "Z1", 5000.0, "scene", true), &mut s, "t");
        assert_eq!(e[0], Effect::Opened { incident: "FIRE_DECK.Z1.2".into() });
    }
}
