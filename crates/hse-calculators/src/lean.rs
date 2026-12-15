//! Renders the crate's lookup tables into the Lean 4 proof file.
//!
//! `proofs/HseTables.lean` must equal [`build_lean_source`] byte for byte; the
//! integration test `lean_sync` enforces that, and CI then machine-checks the
//! proofs with Lean. Editing a table without regenerating the file fails CI.
//!
//! The file is identical to the one produced by the Python 0.2.0 package, so
//! the proofs cover the same tables in both implementations.
use crate::ergonomics::{FM, REBA_A, REBA_B, REBA_C, RULA_A, RULA_B, RULA_C};
use crate::exposure::{COSHH_LIQUID, COSHH_SOLID};
use std::fmt::Write as _;

const TEMPLATE: &str = include_str!("lean_template.lean.txt");

/// A value that renders as a Lean list literal of natural numbers.
trait LeanList {
    fn render(&self, out: &mut String);
}

impl LeanList for u8 {
    fn render(&self, out: &mut String) {
        let _ = write!(out, "{self}");
    }
}

impl<T: LeanList, const N: usize> LeanList for [T; N] {
    fn render(&self, out: &mut String) {
        out.push('[');
        for (i, x) in self.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            x.render(out);
        }
        out.push(']');
    }
}

fn lean<T: LeanList>(t: &T) -> String {
    let mut s = String::new();
    t.render(&mut s);
    s
}

/// The Lean 4 source proving range, bound and monotonicity properties of the tables.
pub fn build_lean_source() -> String {
    let mut fm_cols = [[0_u8; FM.len()]; 6];
    for (r, row) in FM.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            fm_cols[c][r] = *v;
        }
    }
    TEMPLATE
        .replace("@@rebaA@@", &lean(&REBA_A))
        .replace("@@rebaB@@", &lean(&REBA_B))
        .replace("@@rebaC@@", &lean(&REBA_C))
        .replace("@@rulaA@@", &lean(&RULA_A))
        .replace("@@rulaB@@", &lean(&RULA_B))
        .replace("@@rulaC@@", &lean(&RULA_C))
        .replace("@@fmCols@@", &lean(&fm_cols))
        .replace("@@coshhSolid@@", &lean(&COSHH_SOLID))
        .replace("@@coshhLiquid@@", &lean(&COSHH_LIQUID))
        .replace("@@FM_ROWS@@", &FM.len().to_string())
        .replace("@@FM_ROWS_MINUS_1@@", &(FM.len() - 1).to_string())
}
