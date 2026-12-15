//! # hse-calculators
//!
//! Health, safety and environment (HSE) calculators built on the published
//! lookup tables: REBA, RULA, NIOSH 94-110, COSHH Essentials (HSG193), ACGIH
//! heat-stress screening, NFPA 10, plus OSHA/ILO incident rates, noise
//! (OSHA / ACGIH / EU), vibration, NWS heat index, ASHRAE 62.1 and more.
//!
//! * **No silent fallbacks.** Every function validates its input and returns
//!   [`HseError`] instead of clamping or returning a sentinel.
//! * **Typed options.** Standards, categories and materials are enums, so an
//!   unknown option or a typo'd key cannot compile.
//! * **Formal guarantees.** [`lean::build_lean_source`] renders the crate's own
//!   tables into `proofs/HseTables.lean`; the proofs (ranges, final-score bounds,
//!   monotonicity) are machine-checked by Lean 4 in CI, and a test fails if the
//!   committed proof file drifts from these tables.
//!
//! ```
//! use hse_calculators::{incident_rates, ergonomics::{self, RebaInput}};
//!
//! let trir = incident_rates::trir(3, 500_000.0)?;
//! assert_eq!(trir.rate, 1.2);
//!
//! let reba = ergonomics::reba(&RebaInput::posture(1, 1, 1, 1, 1, 1))?;
//! assert_eq!(reba.score, 1);
//!
//! assert!(incident_rates::trir(5, 0.0).is_err()); // 0 hours is an error, not a perfect score
//! # Ok::<(), hse_calculators::HseError>(())
//! ```
#![forbid(unsafe_code)]

pub mod date;
pub mod environmental;
pub mod ergonomics;
mod error;
pub mod exposure;
pub mod fire;
pub mod gas;
pub mod height;
pub mod incident_rates;
pub mod lean;
pub mod lifting;
#[cfg(feature = "packs")]
pub mod packs;
pub mod provenance;
pub mod risk;
pub mod stats;
pub mod units;
mod util;
pub mod workload;

pub use date::Date;
pub use error::HseError;

/// Result type used throughout the crate.
pub type Result<T> = core::result::Result<T, HseError>;

/// Crate version (matches the Python package it was ported from).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Compiles and runs the README examples as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
