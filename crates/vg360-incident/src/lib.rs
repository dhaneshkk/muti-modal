//! VG360's detection-to-root-cause flow, stages 1–3 (spec v0.1, implementation plan C1, C3 and C4):
//!
//! * [`gate`]: turns raised alerts into **incidents**. Only alerts of **armed** rules (four-eyes approval +
//!   site MCC at the severity floor, `vg360-server`'s rule gate) open or join incidents; shadow alerts
//!   are observations. Persistence is the rule runtime's `min_seconds`; the gate adds no second wait.
//!   Dedup key: rule + zone + time window (ByteTrack ids change after occlusion, so tracks are members,
//!   not part of the key), with an **epoch** per key so a closed or expired incident never blocks the
//!   next one. Per-rule pattern counts (same rule and zone N times within a window) and **Stop Work**
//!   notices for rules that ask for them.
//! * [`lifecycle`]: the incident state machine. Its transition [`lifecycle::TABLE`] is the single source:
//!   `cargo run -p vg360-incident --bin gen-lean` writes `proofs/Incident.lean` from it, Lean checks the
//!   invariants there (I1 one step forward, the only step back is Reviewed → Drafted on reject; I2 Closed
//!   only from CapaOpen with every CAPA verified; terminal states; one row per state and action), and a
//!   test fails if the file and the table drift apart.
//! * Severity (C4): an incident opens with its rule's severity, provisionally. Only a person changes it,
//!   by assessing likelihood x consequence on the operator's risk matrix (the site's rule pack,
//!   `hse-calculators::packs`); automation never does, so a repeated pattern flags the incident for
//!   reassessment instead of raising it.
//!
//! **Stop Work is a notice, not an interlock.** VG360 is not a SIL-rated system: a Stop Work notice may
//! drive the console, a beacon or a horn, never an ESD, a PLC interlock or anything that stops equipment.
//!
//! This crate has no I/O: the server persists [`gate::Gate`] and the incidents, and writes the evidence.
pub mod gate;
pub mod lean;
pub mod lifecycle;

pub use gate::{Detection, Effect, Gate, Policy};
pub use lifecycle::{Action, Assessment, Capa, Incident, Severity, State};
