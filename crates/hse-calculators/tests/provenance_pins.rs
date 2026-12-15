//! A table edit must be reviewed: each fingerprint is pinned here. When a test fails,
//! check the edited table against its source, update `checked_by` in src/provenance.rs
//! (clear it if nobody re-checked), then update the pin.
use hse_calculators::provenance;

const PINS: &[(&str, u64)] = &[
    ("ergonomics.reba_a", 0x69ac_abe4_6c9a_9dc8),
    ("ergonomics.reba_b", 0xa4a8_c76f_2e88_170e),
    ("ergonomics.reba_c", 0xa6d9_bb96_54e3_17d9),
    ("ergonomics.rula_a", 0xe40f_5287_1f4e_86a1),
    ("ergonomics.rula_b", 0x5c09_2e33_ff2e_6e13),
    ("ergonomics.rula_c", 0xce87_9517_8ea8_52d8),
    ("ergonomics.niosh_fm", 0x77b6_1d87_ee1c_ec82),
    ("ergonomics.niosh_fm_freq", 0x1646_1184_29f6_ce72),
    ("exposure.coshh_solid", 0x8a04_fbf4_2543_ad78),
    ("exposure.coshh_liquid", 0x5b54_31a7_fb48_396b),
    ("environmental.acgih_tlv", 0x2afb_9ffa_911e_241e),
    ("environmental.acgih_al", 0xd99f_46f8_337e_18f5),
    ("gas.generic_limits", 0x6fe9_0432_83e2_c64f),
];

#[test]
fn table_fingerprints_are_pinned() {
    let all = provenance::all();
    let pinned: Vec<_> = all
        .iter()
        .filter_map(|p| p.fingerprint.map(|f| (p.id, f)))
        .collect();
    assert_eq!(pinned.len(), PINS.len());
    for (id, f) in pinned {
        let want = PINS.iter().find(|(i, _)| *i == id).map(|(_, f)| *f);
        assert_eq!(
            Some(f),
            want,
            "{id}: table changed; review its provenance, then update the pin"
        );
    }
}
