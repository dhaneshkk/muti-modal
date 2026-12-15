//! Incident lifecycle (C3). The transition table [`TABLE`] is the only place the allowed steps are
//! written; `proofs/Incident.lean` is generated from it (see [`crate::lean`]).
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum State {
    /// opened by the gate from an armed rule's alert
    Open,
    /// someone has taken it: the evidence is being looked at
    Investigating,
    /// an investigation draft exists (manual form now; ICAM draft from C5 later)
    Drafted,
    /// a second person approved the draft
    Reviewed,
    /// corrective and preventive actions are open
    CapaOpen,
    /// every CAPA verified
    Closed,
    /// not an incident (false alarm, or covered elsewhere), before any draft
    Dismissed,
}

impl State {
    pub const ALL: [State; 7] =
        [State::Open, State::Investigating, State::Drafted, State::Reviewed, State::CapaOpen, State::Closed, State::Dismissed];
    pub fn terminal(self) -> bool {
        matches!(self, State::Closed | State::Dismissed)
    }
    pub fn label(self) -> &'static str {
        match self {
            State::Open => "OPEN",
            State::Investigating => "INVESTIGATING",
            State::Drafted => "DRAFTED",
            State::Reviewed => "REVIEWED",
            State::CapaOpen => "CAPA_OPEN",
            State::Closed => "CLOSED",
            State::Dismissed => "DISMISSED",
        }
    }
    /// Position in the forward order (the Lean model's `rank`).
    pub fn rank(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Investigate,
    Draft,
    Approve,
    Reject,
    OpenCapa,
    Close,
    Dismiss,
}

impl Action {
    pub const ALL: [Action; 7] =
        [Action::Investigate, Action::Draft, Action::Approve, Action::Reject, Action::OpenCapa, Action::Close, Action::Dismiss];
    pub fn parse(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == s)
    }
    pub fn name(self) -> &'static str {
        match self {
            Action::Investigate => "investigate",
            Action::Draft => "draft",
            Action::Approve => "approve",
            Action::Reject => "reject",
            Action::OpenCapa => "open-capa",
            Action::Close => "close",
            Action::Dismiss => "dismiss",
        }
    }
}

/// A condition on the CAPA list for a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    None,
    /// at least one CAPA recorded
    CapasPresent,
    /// at least one CAPA, and every CAPA verified
    AllCapasVerified,
}

impl Guard {
    pub fn ok(self, verified: &[bool]) -> bool {
        match self {
            Guard::None => true,
            Guard::CapasPresent => !verified.is_empty(),
            Guard::AllCapasVerified => !verified.is_empty() && verified.iter().all(|v| *v),
        }
    }
}

/// Every allowed step: (from, action, to, guard). One row per (from, action) (Lean: `table_keys_nodup`).
pub const TABLE: &[(State, Action, State, Guard)] = &[
    (State::Open, Action::Investigate, State::Investigating, Guard::None),
    (State::Investigating, Action::Draft, State::Drafted, Guard::None),
    (State::Drafted, Action::Approve, State::Reviewed, Guard::None),
    (State::Reviewed, Action::Reject, State::Drafted, Guard::None),
    (State::Reviewed, Action::OpenCapa, State::CapaOpen, Guard::CapasPresent),
    (State::CapaOpen, Action::Close, State::Closed, Guard::AllCapasVerified),
    (State::Open, Action::Dismiss, State::Dismissed, Guard::None),
    (State::Investigating, Action::Dismiss, State::Dismissed, Guard::None),
];

/// The Lean model's `step`: the row for (s, a), if its guard holds on the CAPA list (`true` = verified).
/// Lean's `guardOk` sees the list through `!cs.isEmpty` and `cs.all id`, exactly as [`Guard::ok`].
pub fn step(s: State, a: Action, verified: &[bool]) -> Option<State> {
    TABLE.iter().find(|r| r.0 == s && r.1 == a).filter(|r| r.3.ok(verified)).map(|r| r.2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn parse(s: Option<&str>) -> Severity {
        match s.map(|x| x.to_ascii_lowercase()).as_deref() {
            Some("critical") | Some("p1") => Severity::Critical,
            Some("high") | Some("p2") => Severity::High,
            Some("medium") | Some("p3") => Severity::Medium,
            _ => Severity::Low,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capa {
    pub id: String,
    pub text: String,
    pub owner: String,
    pub added_by: String,
    pub added_at: String,
    pub verified_by: Option<String>,
    pub verified_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertRef {
    /// the per-alert evidence id (snapshot `<id>.jpg`, vesdb `/incidents/<id>`)
    pub alert_id: String,
    pub camera: String,
    pub t: f64,
    pub track: Option<String>,
    pub snapshot_sha256: String,
    /// the alert's sealed evidence clip (C2), when one was recorded
    #[serde(default)]
    pub clip: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub at: String,
    pub who: String,
    pub action: String,
    pub from: State,
    pub to: State,
    pub note: String,
}

/// One risk-matrix assessment (C4): likelihood x consequence on the pack's matrix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assessment {
    pub likelihood: u8,
    pub consequence: u8,
    pub score: u8,
    /// the client's band name and the action it requires
    pub band: String,
    pub band_action: String,
    /// the severity the band maps to
    pub severity: Severity,
    /// rule pack id and version, and the SHA-256 of its file
    pub pack: String,
    pub pack_sha256: String,
    pub by: String,
    pub at: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Incident {
    pub id: String,
    pub rule: String,
    pub zone: String,
    pub epoch: u64,
    pub state: State,
    /// the rule's severity until a person assesses the incident, then the assessed one (C4)
    pub severity: Severity,
    /// "rule" until the first assessment, then the assessor's name
    pub severity_by: String,
    /// risk-matrix assessments, oldest first; the last one sets `severity`
    #[serde(default)]
    pub assessments: Vec<Assessment>,
    pub opened_t: f64,
    pub last_t: f64,
    pub opened_at: String,
    pub cameras: BTreeSet<String>,
    pub tracks: BTreeSet<String>,
    pub alerts: Vec<AlertRef>,
    pub capas: Vec<Capa>,
    pub history: Vec<Transition>,
    pub draft: Option<String>,
    pub drafted_by: Option<String>,
    pub reviewed_by: Option<String>,
    pub stop_work: bool,
    pub pattern: bool,
}

/// Why an action was refused.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// not in the table from this state, or its CAPA guard fails
    NotAllowed(String),
    /// the same person may not draft and approve, or add and verify a CAPA
    FourEyes(String),
    Invalid(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NotAllowed(s) | Refusal::FourEyes(s) | Refusal::Invalid(s) => f.write_str(s),
        }
    }
}

impl Incident {
    pub fn verified(&self) -> Vec<bool> {
        self.capas.iter().map(|c| c.verified_by.is_some()).collect()
    }

    /// Apply a lifecycle action by `who`. `note`: the draft text for `draft`, the reason for `reject` and
    /// `dismiss` (required there), free text otherwise.
    pub fn apply(&mut self, a: Action, who: &str, at: &str, note: &str) -> Result<(State, State), Refusal> {
        if who.trim().is_empty() {
            return Err(Refusal::Invalid("no user".into()));
        }
        match a {
            Action::Draft if note.trim().is_empty() => return Err(Refusal::Invalid("a draft needs its text".into())),
            Action::Reject | Action::Dismiss if note.trim().is_empty() => {
                return Err(Refusal::Invalid(format!("{} needs a reason", a.name())))
            }
            Action::Approve if self.drafted_by.as_deref() == Some(who) => {
                return Err(Refusal::FourEyes(format!("{who} wrote the draft: another person must approve it")))
            }
            _ => {}
        }
        let from = self.state;
        let to = step(from, a, &self.verified()).ok_or_else(|| {
            let why = match (from, a) {
                (State::Reviewed, Action::OpenCapa) => " (add at least one CAPA first)".to_string(),
                (State::CapaOpen, Action::Close) => {
                    format!(" ({} of {} CAPA verified)", self.verified().iter().filter(|v| **v).count(), self.capas.len())
                }
                _ => String::new(),
            };
            Refusal::NotAllowed(format!("{} is not allowed from {}{why}", a.name(), from.label()))
        })?;
        match a {
            Action::Draft => {
                self.draft = Some(note.to_string());
                self.drafted_by = Some(who.to_string());
                self.reviewed_by = None;
            }
            Action::Approve => self.reviewed_by = Some(who.to_string()),
            _ => {}
        }
        self.state = to;
        self.history.push(Transition { at: at.into(), who: who.into(), action: a.name().into(), from, to, note: note.into() });
        Ok((from, to))
    }

    /// Rewrite the draft while DRAFTED (after a reject, say). Not a transition: the state stays DRAFTED and
    /// the new author must not be the approver.
    pub fn revise(&mut self, text: &str, who: &str, at: &str) -> Result<(), Refusal> {
        if self.state != State::Drafted {
            return Err(Refusal::NotAllowed(format!("a draft is revised while DRAFTED (now {})", self.state.label())));
        }
        if text.trim().is_empty() || who.trim().is_empty() {
            return Err(Refusal::Invalid("a draft needs its text and its author".into()));
        }
        self.draft = Some(text.into());
        self.drafted_by = Some(who.into());
        self.history.push(Transition {
            at: at.into(),
            who: who.into(),
            action: "revise".into(),
            from: State::Drafted,
            to: State::Drafted,
            note: text.into(),
        });
        Ok(())
    }

    /// Add a CAPA (while Reviewed or CapaOpen).
    pub fn add_capa(&mut self, text: &str, owner: &str, who: &str, at: &str) -> Result<String, Refusal> {
        if !matches!(self.state, State::Reviewed | State::CapaOpen) {
            return Err(Refusal::NotAllowed(format!(
                "CAPA can be added once the draft is reviewed (now {})",
                self.state.label()
            )));
        }
        if text.trim().is_empty() || owner.trim().is_empty() || who.trim().is_empty() {
            return Err(Refusal::Invalid("a CAPA needs its text, an owner and who adds it".into()));
        }
        let id = format!("CAPA-{}", self.capas.len() + 1);
        self.capas.push(Capa {
            id: id.clone(),
            text: text.into(),
            owner: owner.into(),
            added_by: who.into(),
            added_at: at.into(),
            verified_by: None,
            verified_at: None,
        });
        Ok(id)
    }

    /// Verify a CAPA (four eyes: not the person who added it).
    pub fn verify_capa(&mut self, capa: &str, who: &str, at: &str) -> Result<(), Refusal> {
        if self.state != State::CapaOpen {
            return Err(Refusal::NotAllowed(format!("CAPA are verified while CAPA_OPEN (now {})", self.state.label())));
        }
        let c = self.capas.iter_mut().find(|c| c.id == capa).ok_or_else(|| Refusal::Invalid(format!("no {capa}")))?;
        if c.verified_by.is_some() {
            return Err(Refusal::Invalid(format!("{capa} is already verified")));
        }
        if c.added_by == who {
            return Err(Refusal::FourEyes(format!("{who} added {capa}: another person must verify it")));
        }
        c.verified_by = Some(who.into());
        c.verified_at = Some(at.into());
        Ok(())
    }

    /// C4: a person assesses the incident on the operator's risk matrix. Severity changes only
    /// here, never by automation (the rule sets the provisional severity once, at opening). A
    /// closed or dismissed incident keeps the severity it was closed with.
    pub fn assess(&mut self, a: Assessment) -> Result<(), Refusal> {
        if a.by.trim().is_empty() || a.reason.trim().is_empty() {
            return Err(Refusal::Invalid("an assessment needs the assessor and a reason".into()));
        }
        if self.state.terminal() {
            return Err(Refusal::NotAllowed(format!("{} is {}: its severity is final", self.id, self.state.label())));
        }
        let from = self.state;
        self.history.push(Transition {
            at: a.at.clone(),
            who: a.by.clone(),
            action: "assess".into(),
            from,
            to: from,
            note: format!(
                "L{} x C{} = {} {} ({:?} -> {:?}): {}",
                a.likelihood, a.consequence, a.score, a.band, self.severity, a.severity, a.reason
            )
            .to_lowercase(),
        });
        self.severity = a.severity;
        self.severity_by = a.by.clone();
        self.assessments.push(a);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(n: usize) -> Vec<Vec<bool>> {
        // every CAPA list of length 0..=n
        let mut out = vec![];
        for len in 0..=n {
            for m in 0..(1u32 << len) {
                out.push((0..len).map(|i| m >> i & 1 == 1).collect());
            }
        }
        out
    }

    /// The Lean theorems, checked on the Rust step function as well.
    #[test]
    fn table_invariants() {
        // one row per (from, action)
        for (i, r) in TABLE.iter().enumerate() {
            assert!(!TABLE[..i].iter().any(|q| q.0 == r.0 && q.1 == r.1), "duplicate row {r:?}");
        }
        for s in State::ALL {
            for a in Action::ALL {
                for c in caps(3) {
                    let Some(t) = step(s, a, &c) else { continue };
                    // I1: one step forward; the only step back is Reviewed -> Drafted on reject; dismiss is terminal
                    let fwd = t.rank() == s.rank() + 1;
                    let back = s == State::Reviewed && a == Action::Reject && t == State::Drafted;
                    let dismiss = a == Action::Dismiss && t == State::Dismissed;
                    assert!(fwd || back || dismiss, "{s:?} --{a:?}--> {t:?}");
                    assert!(!s.terminal(), "no step out of {s:?}");
                    // I2: Closed only from CapaOpen with every CAPA verified
                    if t == State::Closed {
                        assert!(s == State::CapaOpen && a == Action::Close && !c.is_empty() && c.iter().all(|v| *v));
                    }
                }
            }
        }
    }

    fn inc() -> Incident {
        Incident {
            id: "LIFT.Z1.1".into(),
            rule: "LIFT".into(),
            zone: "Z1".into(),
            epoch: 1,
            state: State::Open,
            severity: Severity::High,
            severity_by: "rule".into(),
            assessments: vec![],
            opened_t: 0.0,
            last_t: 0.0,
            opened_at: "t0".into(),
            cameras: Default::default(),
            tracks: Default::default(),
            alerts: vec![],
            capas: vec![],
            history: vec![],
            draft: None,
            drafted_by: None,
            reviewed_by: None,
            stop_work: false,
            pattern: false,
        }
    }

    #[test]
    fn a_full_lifecycle_with_four_eyes() {
        let mut i = inc();
        assert!(i.apply(Action::Close, "ana", "t", "").is_err());
        i.apply(Action::Investigate, "omar", "t1", "").unwrap();
        assert!(i.apply(Action::Draft, "omar", "t2", " ").is_err(), "a draft needs text");
        i.apply(Action::Draft, "omar", "t2", "load swung over the walkway").unwrap();
        assert!(matches!(i.apply(Action::Approve, "omar", "t3", ""), Err(Refusal::FourEyes(_))));
        i.apply(Action::Approve, "ana", "t3", "").unwrap();
        i.apply(Action::Reject, "ana", "t4", "missing the banksman's statement").unwrap();
        assert_eq!(i.state, State::Drafted);
        assert!(i.apply(Action::Draft, "omar", "t5", "again").is_err(), "no self-loop in the table");
        i.revise("with the statement", "omar", "t5").unwrap();
        i.apply(Action::Approve, "ana", "t6", "").unwrap();
        assert!(i.apply(Action::OpenCapa, "ana", "t7", "").is_err(), "no CAPA yet");
        let c1 = i.add_capa("barrier the walkway during lifts", "deck supervisor", "ana", "t7").unwrap();
        i.apply(Action::OpenCapa, "ana", "t7", "").unwrap();
        let c2 = i.add_capa("toolbox talk", "HSE lead", "omar", "t8").unwrap();
        assert!(matches!(i.verify_capa(&c1, "ana", "t9"), Err(Refusal::FourEyes(_))));
        i.verify_capa(&c1, "omar", "t9").unwrap();
        assert!(i.apply(Action::Close, "ana", "t10", "").is_err(), "CAPA-2 not verified");
        i.verify_capa(&c2, "ana", "t11").unwrap();
        i.apply(Action::Close, "ana", "t12", "").unwrap();
        assert_eq!(i.state, State::Closed);
        assert!(i.apply(Action::Investigate, "ana", "t13", "").is_err(), "closed is terminal");
    }

    fn assessment(sev: Severity, by: &str, reason: &str) -> Assessment {
        Assessment {
            likelihood: 2,
            consequence: 3,
            score: 6,
            band: "Medium".into(),
            band_action: "ALARP".into(),
            severity: sev,
            pack: "generic 1.0.0".into(),
            pack_sha256: "00".into(),
            by: by.into(),
            at: "t".into(),
            reason: reason.into(),
        }
    }

    #[test]
    fn severity_changes_only_by_a_persons_assessment() {
        let mut i = inc();
        assert_eq!((i.severity, i.severity_by.as_str()), (Severity::High, "rule"));
        // a person may lower it, on the matrix and with a reason
        i.assess(assessment(Severity::Medium, "ana", "load was below the deck edge")).unwrap();
        assert_eq!((i.severity, i.severity_by.as_str()), (Severity::Medium, "ana"));
        assert_eq!(i.assessments.len(), 1);
        assert_eq!(i.history.last().unwrap().action, "assess");
        assert!(i.assess(assessment(Severity::Low, "ana", "")).is_err(), "a reason is required");
        assert!(i.assess(assessment(Severity::Low, "", "x")).is_err(), "the assessor is required");
        // a closed incident's severity is final
        i.state = State::Closed;
        assert!(matches!(i.assess(assessment(Severity::Critical, "omar", "x")), Err(Refusal::NotAllowed(_))));
        assert_eq!(i.severity, Severity::Medium);
    }

    #[test]
    fn an_incident_saved_before_c4_still_loads() {
        let mut v = serde_json::to_value(inc()).unwrap();
        v.as_object_mut().unwrap().remove("assessments");
        let i: Incident = serde_json::from_value(v).unwrap();
        assert!(i.assessments.is_empty());
    }
}
