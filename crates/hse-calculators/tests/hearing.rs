//! Hearing protection and adding sound levels (plan A4): golden values from the worked
//! examples in OSHA 1910.95 Appendix B, the OSHA Technical Manual and NIOSH 98-126.
use hse_calculators::exposure::*;

fn hp(
    level: f64,
    weighting: Weighting,
    kind: ProtectorKind,
    nrr: f64,
    method: DeratingMethod,
) -> HearingProtectionInput {
    HearingProtectionInput {
        level_db: level,
        weighting,
        protector: Protector {
            kind,
            rating_db: nrr,
        },
        second: None,
        method,
        target_dba: 85.0,
    }
}

#[test]
fn adding_and_subtracting_levels() {
    assert_eq!(db_sum(&[90.0, 90.0]).unwrap(), 93.0);
    assert_eq!(db_sum(&[90.0, 80.0]).unwrap(), 90.4);
    assert_eq!(db_sum(&[85.0, 85.0, 85.0, 85.0]).unwrap(), 91.0);
    assert_eq!(db_sum(&[88.0]).unwrap(), 88.0);
    // a machine measured at 93 against a 90 background is itself 90
    assert_eq!(db_subtract(93.0, 90.0).unwrap(), 90.0);
    assert!(db_subtract(90.0, 90.0).is_err());
    assert!(db_sum(&[]).is_err());
    assert_eq!(
        db_sum(&[90.0, f64::NAN]).unwrap_err().field(),
        "levels_db[1]"
    );
}

#[test]
fn nrr_methods() {
    use DeratingMethod::*;
    use ProtectorKind::*;
    // Appendix B: 100 dBA, NRR 29 -> 100 - (29 - 7) = 78
    let r =
        hearing_protection(&hp(100.0, Weighting::A, FormablePlug, 29.0, OshaAppendixB)).unwrap();
    assert_eq!((r.attenuation_db, r.protected_dba), (22.0, 78.0));
    assert_eq!(r.rating, ProtectionRating::Good);
    // dB(C): no 7 dB correction
    assert_eq!(
        hearing_protection(&hp(100.0, Weighting::C, FormablePlug, 29.0, OshaAppendixB))
            .unwrap()
            .protected_dba,
        71.0
    );
    // OSHA Technical Manual field estimate: 100 - (29 - 7)/2 = 89, not enough
    let r = hearing_protection(&hp(
        100.0,
        Weighting::A,
        FormablePlug,
        29.0,
        OshaFieldEstimate,
    ))
    .unwrap();
    assert_eq!(
        (r.protected_dba, r.rating),
        (89.0, ProtectionRating::Insufficient)
    );
    assert!(!r.warnings.is_empty());
    // NIOSH: foam plug NRR 29 x 50 % = 14.5, - 7 = 7.5 -> 92.5; muff NRR 25 x 75 % - 7 = 11.75 -> 88.25 -> 88.2 (ties to even, as everywhere in the crate)
    assert_eq!(
        hearing_protection(&hp(100.0, Weighting::A, FormablePlug, 29.0, Niosh))
            .unwrap()
            .protected_dba,
        92.5
    );
    let muff = hearing_protection(&hp(100.0, Weighting::A, Earmuff, 25.0, Niosh)).unwrap();
    assert_eq!((muff.attenuation_db, muff.protected_dba), (11.75, 88.2));
    // other plug NRR 30 x 30 % = 9, - 7 = 2
    assert_eq!(
        hearing_protection(&hp(90.0, Weighting::A, OtherPlug, 30.0, Niosh))
            .unwrap()
            .attenuation_db,
        2.0
    );
}

#[test]
fn dual_protection_adds_five_to_the_better() {
    let mut i = hp(
        105.0,
        Weighting::A,
        ProtectorKind::FormablePlug,
        33.0,
        DeratingMethod::OshaAppendixB,
    );
    i.second = Some(Protector {
        kind: ProtectorKind::Earmuff,
        rating_db: 25.0,
    });
    let r = hearing_protection(&i).unwrap();
    // better is the plug: 33 - 7 = 26, + 5 = 31 -> 74
    assert_eq!((r.attenuation_db, r.protected_dba), (31.0, 74.0));
    assert_eq!(r.rating, ProtectionRating::AcceptableHigh);
    let single = hearing_protection(&hp(
        105.0,
        Weighting::A,
        ProtectorKind::FormablePlug,
        33.0,
        DeratingMethod::OshaAppendixB,
    ))
    .unwrap();
    assert!(single.warnings.iter().any(|w| w.contains("dual")));
}

#[test]
fn snr_and_en458_bands() {
    let snr = |lc, rating, rw| HearingProtectionInput {
        method: DeratingMethod::Snr { real_world_db: rw },
        ..hp(
            lc,
            Weighting::C,
            ProtectorKind::Earmuff,
            rating,
            DeratingMethod::Niosh,
        )
    };
    // L_C 98, SNR 30, HSE real-world 4 dB -> 72
    assert_eq!(
        hearing_protection(&snr(98.0, 30.0, 4.0))
            .unwrap()
            .protected_dba,
        72.0
    );
    // too much protection: 95 - 35 = 60, more than 15 below 85
    let over = hearing_protection(&snr(95.0, 35.0, 0.0)).unwrap();
    assert_eq!(over.rating, ProtectionRating::Overprotection);
    // band edges: 85 acceptable, 80 acceptable, 75 good, 70 acceptable-high
    for (lc, band) in [
        (115.0, ProtectionRating::Acceptable),
        (110.0, ProtectionRating::Acceptable),
        (105.0, ProtectionRating::Good),
        (100.0, ProtectionRating::AcceptableHigh),
        (115.1, ProtectionRating::Insufficient),
    ] {
        assert_eq!(
            hearing_protection(&snr(lc, 30.0, 0.0)).unwrap().rating,
            band,
            "{lc}"
        );
    }
    // SNR needs a dB(C) level and no dual stacking
    let mut a = snr(98.0, 30.0, 4.0);
    a.weighting = Weighting::A;
    assert_eq!(hearing_protection(&a).unwrap_err().field(), "weighting");
    let mut d = snr(98.0, 30.0, 4.0);
    d.second = Some(Protector {
        kind: ProtectorKind::FormablePlug,
        rating_db: 30.0,
    });
    assert_eq!(hearing_protection(&d).unwrap_err().field(), "second");
}
