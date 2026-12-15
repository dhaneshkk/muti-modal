# hse-calculators

> Vendored into muti-modal from `hse-calculators-rs-0.2.0` (plan task A1). Changes from the
> release: the proof file moved from `lean/HseTables.lean` to the workspace `proofs/HseTables.lean`
> (checked with the other proofs on Lean v4.31.0), and `publish = false`.

Health, safety and environment calculators for Rust, built on the published lookup
tables, with strict input validation and Lean 4-checked invariants on those tables.
No runtime dependencies. Rust port of the Python package `smartqhse-hse-calculators` 0.2.0.

```toml
[dependencies]
hse-calculators = "0.2"            # features = ["serde"] for Serialize/Deserialize, ["packs"] for rule packs
```

```rust
use hse_calculators::units::{Length, Mass, Temperature, TemperatureDifference};
use hse_calculators::{environmental::*, ergonomics::*, incident_rates, lifting::*};

let trir = incident_rates::trir(3, 500_000.0)?;              // 1.2 per 200,000 h
assert!(incident_rates::trir(5, 0.0).is_err());             // 0 hours is an error

let heat = wbgt(&WbgtInput {
    dry_bulb: Temperature::fahrenheit(95.0),                 // any scale: typed, not bare f64
    globe_temp: Temperature::celsius(50.0),
    wet_bulb: WetBulb::Natural(Temperature::celsius(27.0)),  // measure Tnwb where you can
    outdoor_solar: true,
    work_category: WorkCategory::Moderate,
    acclimatized: true,
    clothing_adjustment: TemperatureDifference::kelvin(0.0),
})?;
assert_eq!(heat.max_work_fraction, None);                    // beyond the ACGIH table: stop work

let sling = sling_tension(&SlingInput {
    load: Mass::lb(2_000.0),
    legs: 2,
    angle: SlingAngle::FromHorizontal(60.0),
    assume_two_legs_carry: true,
    leg_wll: Some(Mass::tonnes(1.0)),
    min_angle_from_horizontal_deg: 30.0,
})?;
assert_eq!(format!("{:.0}", sling.leg_tension), "1155 lb"); // results in the load's unit

let r = reba(&RebaInput::posture(1, 1, 1, 1, 1, 1))?;
assert_eq!(r.score, 1);
assert!(Length::ft(6.0) < Length::m(1.83));
# Ok::<(), hse_calculators::HseError>(())
```

Lengths, areas, masses, temperatures, temperature differences and pressures are typed
(`hse_calculators::units`, plan A7): kg, t and lb, m, cm, mm, ft, in, km and mi, °C, °F and K,
kPa, bar, atm and psi. A value keeps the unit it was given in, so nothing is converted unless
another unit is asked for. Quantities outside those families stay `f64` with the unit in the
field name: times (`_hours`, `_s`), sound levels (`_db`), concentrations (`_ppm`, `_pct`), rates
and flows (`_cfm`, `_ms`), energy densities (`_mj_per_m2`).

## Modules

| Module | Functions | Basis |
|---|---|---|
| `incident_rates` | `trir`, `ltir`, `dart`, `ltifr`, `frequency_rate`, `severity_rate`, `emr`, `incident_cost`, `pyramid`, `safe_days`, `working_days_lost` | OSHA 29 CFR 1904, ILO, NCCI, OSHA $afety Pays, Heinrich/Bird |
| `exposure` | `noise_exposure`, `noise_dose`, `hav`, `wbv`, `coshh` | OSHA 1910.95, ACGIH, EU 2003/10/EC, 2002/44/EC, HSG193 |
| `environmental` | `wbgt`, `heat_index`, `lux_level`, `ventilation`, `carbon_footprint` | ISO 7243 + ACGIH screening, NWS, EN 12464-1, ASHRAE 62.1, GHG Protocol |
| `ergonomics` | `niosh_lift`, `reba`, `rula`, `manual_handling_screen` | NIOSH 94-110, Hignett & McAtamney 2000, McAtamney & Corlett 1993 |
| `gas` | `gas_test`, `mixture`, `twa_8h`, `stel`, `ppm_to_mg_m3`, `mg_m3_to_ppm` | O₂/LEL/H₂S/CO against rule-pack limits (fallback: OSHA 1910.146, ACGIH TLV-TWA), OSHA 1910.1000(d), 24.45 L/mol at 25 °C |
| `height` | `fall_clearance`, `swing_fall` | ANSI/ASSP Z359 practice, OSHA 1926.502(d)(16) |
| `lifting` | `sling_tension`, `crane_utilisation` | ASME B30.9 / LEEA load factors and 30° minimum, load-chart reading at the next larger radius |
| `exposure` (A4) | `db_sum`, `db_subtract`, `hearing_protection` | NRR derating: OSHA 1910.95 App. B, OSHA Technical Manual, NIOSH 98-126; dual protection +5 dB; SNR with EN 458 bands |
| `stats` | `poisson_ci`, `rate_ci`, `trir_ci`, `ltifr_ci`, `u_chart` | exact (Garwood) Poisson intervals; u-chart 3σ limits per period, run of 8 |
| `packs` (feature `packs`) | `LoadedPack::from_bytes`, `RulePack::{gas_limits, noise_method, risk_band}` | client rule packs in `rules/packs/*.toml`, every value sourced, SHA-256 of the file |
| `provenance` | `all`, `gaps`, `fingerprint` | source, edition, page and checker of every built-in table |
| `units` | `Mass`, `Length`, `Area`, `Temperature`, `TemperatureDifference`, `Pressure` | SI and US customary units with exact definitions (1 lb = 0.45359237 kg, 1 ft = 0.3048 m) |
| `fire` | `fire_load`, `evacuation_time`, `fire_extinguisher_size` | EN 1991-1-2 Annex E, SFPE hand calc, NFPA 10 |
| `workload`, `risk` | `manhours`, `fte`, `risk_matrix`, `risk_reduction`, `safety_score`, `stress_risk` | generic / labelled non-standard |

Every function returns `Result<_, HseError>`; `HseError::field()` names the bad input.

## Assurance

| Check | What it guarantees | Where |
|---|---|---|
| Lean 4 proofs | Table entries in range; REBA ∈ [1, 15] and RULA ∈ [1, 7] for any intermediate scores; NIOSH FM non-increasing in frequency; COSHH monotone in hazard, quantity and volatility | `proofs/HseTables.lean`, CI job `lean` |
| Lean 4 proofs (muti-modal) | Gas mixture index never falls when a concentration rises; sling leg tension ≥ load ÷ legs at any angle | `proofs/HseGas.lean`, `proofs/HseLifting.lean` |
| Golden tests | Gas, TWA and mixture against the worked examples in OSHA 1910.1000(d); fall clearance, swing fall, rigging-chart load factors, crane chart reading | `tests/gas.rs`, `tests/height_lifting.rs` |
| Provenance pins | Editing a built-in table fails CI until its provenance entry is reviewed | `tests/provenance_pins.rs` |
| Statistics | Poisson intervals match `scipy.stats.chi2` to 1e-4 | `tests/stats.rs` |
| Lean sync | The proof file is generated from the crate's own tables | `tests/lean_sync.rs`, `gen-lean --check` |
| Conformance | 4,445 cases (incl. 230 rejected inputs and 70,848 REBA/RULA posture scores) match Python 0.2.0 exactly | `tests/conformance.rs` |
| Property tests | Exhaustive REBA/RULA ranges, 20,000 random NIOSH lifts with 0 ≤ RWL ≤ 23 | `tests/ergonomics.rs` |

The proofs show the tables have these properties; they cannot show the numbers
match the published standards. COSHH and the ACGIH heat-stress screening values
were checked against published copies and NIOSH Table 5 was spot-checked; REBA,
RULA, EN 1991-1-2, $afety Pays and NCCI values should be checked against your copies.

## Before using results in a safety decision

- **WBGT**: measure natural wet bulb; `WetBulb::FromHumidity` reads low outdoors and is flagged.
- **Carbon**: `EmissionFactors::ILLUSTRATIVE` are placeholders; pass sourced national factors.
- **Risk matrix**: bands are generic; align with the client's procedure.
- **Gas limits**: `GasLimits::GENERIC` is a fallback; pass the client's rule-pack limits (task A6).
- **Crane lifts**: the critical-lift threshold and the chart come from the client and the crane's own
  load chart for the rigged configuration; the calculator does not know about wind, side load or ground bearing.
- **Fall clearance**: use the deceleration distance on the energy absorber's label, and add
  `swing_fall`'s extra drop when the anchor is offset.

## Development

```bash
cargo test --all-features                          # unit, integration, conformance, Lean-sync
cargo clippy --all-targets --all-features -- -D warnings
cargo run -p hse-calculators --bin gen-lean -- proofs/HseTables.lean   # after editing any table (from the repo root)
lean proofs/HseTables.lean                                              # check proofs (core Lean v4.31.0, no Mathlib)

# regenerate the Python reference (needs the Python 0.2.0 package)
PYTHONPATH=/path/to/python/pkg python tools/gen_conformance.py > tests/fixtures/python_reference.tsv
```

In muti-modal the proofs are checked by the workspace CI `lean` job on the pinned Lean v4.31.0.

## License

MIT © SmartQHSE Ltd (original Python package). See `CHANGELOG.md`.
