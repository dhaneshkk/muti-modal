//! The latest reading of every signal, and which signals are energised now.
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One reading from a reader thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    /// a good reading: on or off, with the raw value
    Value { on: bool, raw: String },
    /// the read failed (the last good value keeps ageing)
    Error(String),
}

#[derive(Clone, Debug)]
struct State {
    source: String,
    timeout: Duration,
    on: Option<bool>,
    raw: Option<String>,
    at: Option<Instant>,
    error: Option<String>,
    reads: u64,
    errors: u64,
}

/// What the console and the rules see of one signal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SignalView {
    pub name: String,
    pub source: String,
    /// energised: on, or no reading younger than the timeout (fail-safe)
    pub energised: bool,
    /// `on`, `off`, `stale` (fail-safe) or `never read` (fail-safe)
    pub state: &'static str,
    pub raw: Option<String>,
    /// age of the last good reading, seconds
    pub age_s: Option<f64>,
    pub timeout_s: f64,
    pub last_error: Option<String>,
    pub reads: u64,
    pub errors: u64,
}

/// Every configured signal's latest reading.
#[derive(Default)]
pub struct Board {
    states: Mutex<BTreeMap<String, State>>,
}

fn lk<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Board {
    /// Register a signal (before its reader starts): until its first reading it counts as energised.
    pub fn add(&self, name: &str, source: &str, timeout: Duration) {
        lk(&self.states).insert(
            name.to_string(),
            State { source: source.into(), timeout, on: None, raw: None, at: None, error: None, reads: 0, errors: 0 },
        );
    }

    pub fn put(&self, name: &str, r: Reading, now: Instant) {
        let mut g = lk(&self.states);
        let Some(s) = g.get_mut(name) else { return };
        match r {
            Reading::Value { on, raw } => {
                s.on = Some(on);
                s.raw = Some(raw);
                s.at = Some(now);
                s.error = None;
                s.reads += 1;
            }
            Reading::Error(e) => {
                s.error = Some(e);
                s.errors += 1;
            }
        }
    }

    fn view(name: &str, s: &State, now: Instant) -> SignalView {
        let age = s.at.map(|t| now.saturating_duration_since(t));
        let (energised, state) = match (s.on, age) {
            (None, _) | (_, None) => (true, "never read"),
            (Some(_), Some(a)) if a > s.timeout => (true, "stale"),
            (Some(true), _) => (true, "on"),
            (Some(false), _) => (false, "off"),
        };
        SignalView {
            name: name.into(),
            source: s.source.clone(),
            energised,
            state,
            raw: s.raw.clone(),
            age_s: age.map(|a| (a.as_secs_f64() * 1000.0).round() / 1000.0),
            timeout_s: s.timeout.as_secs_f64(),
            last_error: s.error.clone(),
            reads: s.reads,
            errors: s.errors,
        }
    }

    /// Every signal as the console shows it.
    pub fn views(&self, now: Instant) -> Vec<SignalView> {
        lk(&self.states).iter().map(|(n, s)| Board::view(n, s, now)).collect()
    }

    /// The names of the energised signals now (fail-safe: stale and never-read signals included).
    pub fn energised(&self, now: Instant) -> Vec<String> {
        lk(&self.states).iter().filter(|(n, s)| Board::view(n, s, now).energised).map(|(n, _)| n.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        lk(&self.states).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_safe_states() {
        let b = Board::default();
        let t0 = Instant::now();
        b.add("dw", "test", Duration::from_secs(2));
        // never read: energised
        assert_eq!(b.energised(t0), vec!["dw"]);
        assert_eq!(b.views(t0)[0].state, "never read");
        b.put("dw", Reading::Value { on: false, raw: "0".into() }, t0);
        assert!(b.energised(t0 + Duration::from_millis(1500)).is_empty());
        assert_eq!(b.views(t0)[0].state, "off");
        // errors do not refresh the reading: once it is older than the timeout, energised again
        b.put("dw", Reading::Error("timeout".into()), t0 + Duration::from_secs(1));
        assert!(b.energised(t0 + Duration::from_millis(1900)).is_empty());
        let v = &b.views(t0 + Duration::from_millis(2100))[0];
        assert_eq!((v.energised, v.state, v.errors), (true, "stale", 1));
        assert_eq!(v.last_error.as_deref(), Some("timeout"));
        // a fresh on reading
        b.put("dw", Reading::Value { on: true, raw: "1".into() }, t0 + Duration::from_secs(3));
        assert_eq!(b.views(t0 + Duration::from_secs(3))[0].state, "on");
        // unknown names are ignored
        b.put("nope", Reading::Value { on: true, raw: "1".into() }, t0);
        assert_eq!(b.views(t0).len(), 1);
    }
}
