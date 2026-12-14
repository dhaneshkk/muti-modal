//! `proofs/Incident.lean`, generated from [`crate::lifecycle::TABLE`] (`cargo run -p vg360-incident --bin
//! gen-lean > proofs/Incident.lean`). The file is checked by the repo's lean CI job (core Lean v4.31.0, no
//! Mathlib); `tests::lean_file_in_sync` fails if the file and the table drift apart.
use crate::lifecycle::{Action, Guard, State, TABLE};

fn st(s: State) -> &'static str {
    match s {
        State::Open => ".open_",
        State::Investigating => ".investigating",
        State::Drafted => ".drafted",
        State::Reviewed => ".reviewed",
        State::CapaOpen => ".capaOpen",
        State::Closed => ".closed",
        State::Dismissed => ".dismissed",
    }
}

fn act(a: Action) -> &'static str {
    match a {
        Action::Investigate => ".investigate",
        Action::Draft => ".draft",
        Action::Approve => ".approve",
        Action::Reject => ".reject",
        Action::OpenCapa => ".openCapa",
        Action::Close => ".close",
        Action::Dismiss => ".dismiss",
    }
}

fn guard(g: Guard) -> &'static str {
    match g {
        Guard::None => ".none",
        Guard::CapasPresent => ".capasPresent",
        Guard::AllCapasVerified => ".allCapasVerified",
    }
}

const TEMPLATE: &str = include_str!("incident_template.lean");

/// The Lean file for the current table.
pub fn lean_source() -> String {
    let rows: Vec<String> =
        TABLE.iter().map(|(s, a, t, g)| format!("  ({}, {}, {}, {})", st(*s), act(*a), st(*t), guard(*g))).collect();
    TEMPLATE.replace("@@TABLE@@", &rows.join(",\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn lean_file_in_sync() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../proofs/Incident.lean");
        let have = std::fs::read_to_string(&p).unwrap_or_default();
        assert!(
            have == super::lean_source(),
            "proofs/Incident.lean is out of date: cargo run -p vg360-incident --bin gen-lean > proofs/Incident.lean"
        );
    }
}
