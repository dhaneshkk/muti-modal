//! Rule packs and provenance (plan A6). Every pack in rules/packs/ must load.
#![cfg(feature = "packs")]
use hse_calculators::packs::*;
use hse_calculators::{exposure::DeratingMethod, gas::GasLimits, provenance, risk::RiskBand};

#[test]
fn every_committed_pack_loads() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rules/packs");
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "toml") {
            let l = LoadedPack::from_bytes(&std::fs::read(&p).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            assert_eq!(
                Some(l.pack.pack.id.as_str()),
                p.file_stem().and_then(|s| s.to_str()),
                "id must be the file stem"
            );
            assert_eq!(l.sha256.len(), 64);
            n += 1;
        }
    }
    assert!(n >= 1);
}

#[test]
fn generic_pack_matches_the_fallbacks() {
    let g = LoadedPack::generic();
    assert_eq!(g.pack.pack.status, PackStatus::Draft);
    assert_eq!(g.pack.gas_limits().unwrap(), GasLimits::GENERIC);
    assert_eq!(
        g.pack.noise_method().unwrap(),
        Some((DeratingMethod::Niosh, 85.0))
    );
    // the pack's matrix gives the same bands as risk::risk_matrix
    for l in 1..=5 {
        for s in 1..=5 {
            let band = g.pack.risk_band(l, s).unwrap().unwrap();
            let generic = hse_calculators::risk::risk_matrix(
                l,
                s,
                hse_calculators::risk::MatrixSize::FiveByFive,
            )
            .unwrap();
            assert_eq!(band.band, generic.band, "{l}x{s}");
        }
    }
    assert_eq!(
        g.pack.risk_band(5, 5).unwrap().unwrap().incident_severity,
        Severity::Critical
    );
    assert!(g.pack.risk_band(6, 1).is_err());
}

fn edit(from: &str, to: &str) -> Result<LoadedPack, hse_calculators::HseError> {
    assert!(GENERIC_TOML.contains(from), "{from}");
    LoadedPack::from_bytes(GENERIC_TOML.replacen(from, to, 1).as_bytes())
}

#[test]
fn bad_packs_are_refused() {
    let field =
        |r: Result<LoadedPack, hse_calculators::HseError>| r.unwrap_err().field().to_owned();
    assert_eq!(
        field(edit(r#"status = "draft""#, r#"status = "approved""#)),
        "pack.approved_by"
    );
    assert_eq!(
        field(edit(
            r#"status = "draft"
approved_by = []"#,
            r#"status = "approved"
approved_by = ["ana", "ana"]"#
        )),
        "pack.approved_by"
    );
    assert!(edit(
        r#"status = "draft"
approved_by = []"#,
        r#"status = "approved"
approved_by = ["ana", "omar"]"#
    )
    .is_ok());
    assert_eq!(
        field(edit(r#"version = "1.0.0""#, r#"version = "1.0""#)),
        "pack.version"
    );
    assert_eq!(
        field(edit(r#"id = "generic""#, r#"id = "Generic""#)),
        "pack.id"
    );
    assert_eq!(
        field(edit(
            "source = \"ACGIH TLV-TWA for hydrogen sulphide\"",
            "source = \"\""
        )),
        "gas.h2s_max_ppm"
    );
    assert_eq!(
        field(edit("value = 19.5", "value = 24.0")),
        "limits.o2_min_pct"
    );
    assert_eq!(
        field(edit("value = 75.0", "value = 120.0")),
        "lifting.critical_threshold_pct"
    );
    assert_eq!(
        field(edit(r#"derating = "niosh""#, r#"derating = "guess""#)),
        "noise.derating"
    );
    assert_eq!(
        field(edit("max_score = 25", "max_score = 24")),
        "risk_matrix.bands"
    );
    assert_eq!(
        field(edit("max_score = 9", "max_score = 3")),
        "risk_matrix.bands[1].max_score"
    );
    assert_eq!(
        field(edit(
            r#"incident_severity = "critical""#,
            r#"incident_severity = "low""#
        )),
        "risk_matrix.bands[3].band"
    );
    // unknown keys are refused, not ignored
    assert_eq!(
        field(edit("[height]", "[height]\nmax_free_fal_m = 2.0")),
        "pack"
    );
    // the hash is of the bytes: a comment change is a different pack file
    let a = LoadedPack::generic();
    let b = LoadedPack::from_bytes(format!("{GENERIC_TOML}\n# note\n").as_bytes()).unwrap();
    assert_ne!(a.sha256, b.sha256);
}

#[test]
fn missing_sections_fall_back() {
    let cut = GENERIC_TOML.split("[gas]").next().unwrap();
    let p = LoadedPack::from_bytes(cut.as_bytes()).unwrap().pack;
    assert_eq!(p.gas_limits().unwrap(), GasLimits::GENERIC);
    assert_eq!(p.noise_method().unwrap(), None);
    assert_eq!(p.risk_band(1, 1).unwrap(), None);
    let _ = RiskBand::Low;
}

#[test]
fn provenance_registry() {
    let all = provenance::all();
    let mut ids: Vec<_> = all.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "duplicate ids");
    assert!(all.iter().all(|p| !p.source.is_empty()));
    // gaps are reported, not hidden
    let gaps = provenance::gaps();
    assert!(gaps
        .iter()
        .any(|(id, m)| *id == "ergonomics.reba_a" && m.contains(&"checked_by")));
    assert!(!gaps.iter().any(|(id, _)| *id == "ergonomics.niosh_fm"));
}
