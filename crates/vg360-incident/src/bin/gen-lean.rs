//! Print `proofs/Incident.lean` for the current lifecycle table:
//! `cargo run -p vg360-incident --bin gen-lean > proofs/Incident.lean`
fn main() {
    print!("{}", vg360_incident::lean::lean_source());
}
