//! The committed Lean file must be generated from the current Rust tables, so a
//! table edit cannot ship without its proofs being re-checked in CI.
#[test]
fn committed_lean_file_matches_tables() {
    let committed = include_str!("../../../proofs/HseTables.lean");
    assert!(
        committed == hse_calculators::lean::build_lean_source(),
        "proofs/HseTables.lean is stale — run: cargo run -p hse-calculators --bin gen-lean -- proofs/HseTables.lean"
    );
}
