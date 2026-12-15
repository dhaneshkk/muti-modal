//! Where every built-in table comes from (plan A6).
//!
//! Each entry names the source, edition, page or clause, and who checked the
//! crate's values against a copy of that source. Fields we cannot state from
//! the source in hand are `None` and show up in [`gaps`], so nobody mistakes an
//! unchecked table for a checked one.
//!
//! The tables held as constants also carry a fingerprint of their values. A
//! test pins each fingerprint, so editing a table fails CI until its entry
//! here is reviewed (and `checked_by` reset if the values changed).

/// Provenance of one built-in table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct TableProvenance {
    /// Stable id, `module.table`.
    pub id: &'static str,
    /// Publication.
    pub source: &'static str,
    /// Edition or year, when known.
    pub edition: Option<&'static str>,
    /// Page, table or clause in that edition, when known.
    pub page: Option<&'static str>,
    /// Who checked the values against a copy of the source, and how.
    pub checked_by: Option<&'static str>,
    /// FNV-1a 64 fingerprint of the constant's values, for tables held as constants.
    pub fingerprint: Option<u64>,
}

/// FNV-1a 64 of a value's `Debug` rendering (stable for the plain arrays used here).
pub fn fingerprint<T: core::fmt::Debug>(t: &T) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{t:?}").bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

const PORT_CHECK: &str = "hse-calculators 0.2.0 author, against a published copy (crate README)";
const PORT_SPOT: &str =
    "hse-calculators 0.2.0 author, spot-checked against a published copy (crate README)";

/// Every built-in table. The fingerprints are filled by [`all`].
const TABLES: [TableProvenance; 18] = [
    t(
        "ergonomics.reba_a",
        "Hignett & McAtamney, Rapid Entire Body Assessment, Applied Ergonomics 31(2)",
        Some("2000"),
        Some("Table A"),
        None,
    ),
    t(
        "ergonomics.reba_b",
        "Hignett & McAtamney, Rapid Entire Body Assessment, Applied Ergonomics 31(2)",
        Some("2000"),
        Some("Table B"),
        None,
    ),
    t(
        "ergonomics.reba_c",
        "Hignett & McAtamney, Rapid Entire Body Assessment, Applied Ergonomics 31(2)",
        Some("2000"),
        Some("Table C"),
        None,
    ),
    t(
        "ergonomics.rula_a",
        "McAtamney & Corlett, RULA, Applied Ergonomics 24(2)",
        Some("1993"),
        Some("Table A"),
        None,
    ),
    t(
        "ergonomics.rula_b",
        "McAtamney & Corlett, RULA, Applied Ergonomics 24(2)",
        Some("1993"),
        Some("Table B"),
        None,
    ),
    t(
        "ergonomics.rula_c",
        "McAtamney & Corlett, RULA, Applied Ergonomics 24(2)",
        Some("1993"),
        Some("Table C"),
        None,
    ),
    t(
        "ergonomics.niosh_fm",
        "NIOSH 94-110, Applications Manual for the Revised NIOSH Lifting Equation",
        Some("1994"),
        Some("Table 5"),
        Some(PORT_SPOT),
    ),
    t(
        "ergonomics.niosh_fm_freq",
        "NIOSH 94-110, Applications Manual for the Revised NIOSH Lifting Equation",
        Some("1994"),
        Some("Table 5 rows"),
        Some(PORT_SPOT),
    ),
    t(
        "exposure.coshh_solid",
        "HSE, COSHH Essentials (HSG193)",
        None,
        None,
        Some(PORT_CHECK),
    ),
    t(
        "exposure.coshh_liquid",
        "HSE, COSHH Essentials (HSG193)",
        None,
        None,
        Some(PORT_CHECK),
    ),
    t(
        "environmental.acgih_tlv",
        "ACGIH TLVs and BEIs, heat stress screening criteria (acclimatised)",
        None,
        None,
        Some(PORT_CHECK),
    ),
    t(
        "environmental.acgih_al",
        "ACGIH TLVs and BEIs, heat stress screening criteria (action limit)",
        None,
        None,
        Some(PORT_CHECK),
    ),
    t(
        "environmental.lux",
        "EN 12464-1 lighting of indoor work places",
        None,
        None,
        None,
    ),
    t(
        "environmental.ashrae_rates",
        "ASHRAE 62.1 ventilation for acceptable indoor air quality",
        None,
        Some("Table 6.2.2.1"),
        None,
    ),
    t(
        "fire.material_mj_kg",
        "EN 1991-1-2 actions on structures exposed to fire",
        None,
        Some("Annex E"),
        None,
    ),
    t(
        "fire.nfpa10",
        "NFPA 10 portable fire extinguishers",
        None,
        None,
        None,
    ),
    t(
        "gas.generic_limits",
        "OSHA 29 CFR 1910.146(b) (O2, LEL); ACGIH TLV-TWA (H2S, CO)",
        None,
        Some("1910.146(b) definitions"),
        None,
    ),
    t(
        "lifting.sling_min_angle",
        "ASME B30.9 slings",
        None,
        None,
        None,
    ),
];

const fn t(
    id: &'static str,
    source: &'static str,
    edition: Option<&'static str>,
    page: Option<&'static str>,
    checked_by: Option<&'static str>,
) -> TableProvenance {
    TableProvenance {
        id,
        source,
        edition,
        page,
        checked_by,
        fingerprint: None,
    }
}

fn current_fingerprint(id: &str) -> Option<u64> {
    use crate::{environmental as env, ergonomics as erg, exposure as exp};
    Some(match id {
        "ergonomics.reba_a" => fingerprint(&erg::REBA_A),
        "ergonomics.reba_b" => fingerprint(&erg::REBA_B),
        "ergonomics.reba_c" => fingerprint(&erg::REBA_C),
        "ergonomics.rula_a" => fingerprint(&erg::RULA_A),
        "ergonomics.rula_b" => fingerprint(&erg::RULA_B),
        "ergonomics.rula_c" => fingerprint(&erg::RULA_C),
        "ergonomics.niosh_fm" => fingerprint(&erg::FM),
        "ergonomics.niosh_fm_freq" => fingerprint(&erg::FM_FREQ),
        "exposure.coshh_solid" => fingerprint(&exp::COSHH_SOLID),
        "exposure.coshh_liquid" => fingerprint(&exp::COSHH_LIQUID),
        "environmental.acgih_tlv" => fingerprint(&env::ACGIH_TLV),
        "environmental.acgih_al" => fingerprint(&env::ACGIH_AL),
        "gas.generic_limits" => fingerprint(&crate::gas::GasLimits::GENERIC),
        _ => return None,
    })
}

/// Every built-in table with its provenance and current fingerprint.
pub fn all() -> Vec<TableProvenance> {
    TABLES
        .iter()
        .map(|p| TableProvenance {
            fingerprint: current_fingerprint(p.id),
            ..*p
        })
        .collect()
}

/// Tables with a missing edition, page or check, and which fields are missing.
pub fn gaps() -> Vec<(&'static str, Vec<&'static str>)> {
    TABLES
        .iter()
        .filter_map(|p| {
            let mut missing = Vec::new();
            if p.edition.is_none() {
                missing.push("edition");
            }
            if p.page.is_none() {
                missing.push("page");
            }
            if p.checked_by.is_none() {
                missing.push("checked_by");
            }
            (!missing.is_empty()).then_some((p.id, missing))
        })
        .collect()
}
