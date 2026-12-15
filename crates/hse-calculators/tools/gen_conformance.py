"""Generate tests/fixtures/python_reference.tsv from the Python 0.2.0 package.

    PYTHONPATH=/path/to/python/package python tools/gen_conformance.py > tests/fixtures/python_reference.tsv

Each line: <case>\t<inputs, comma-separated>\t<outputs, comma-separated | err>.
Floats are written with repr() (round-trip exact). Inputs deliberately include
some out-of-range values: both implementations must reject the same ones.
"""
from __future__ import annotations

import itertools
import math
import random
import sys

import smartqhse_hse_calculators as h
from smartqhse_hse_calculators import HSEInputError

R = random.Random(20261214)
out = sys.stdout


def f(x: object) -> str:
    if x is None:
        return "none"
    if isinstance(x, bool):
        return "1" if x else "0"
    if isinstance(x, float):
        return "inf" if math.isinf(x) else repr(x)
    return str(x)


def emit(case: str, inputs: list[object], fn, pick) -> None:
    try:
        res = fn()
        outs = ",".join(f(v) for v in pick(res))
    except HSEInputError:
        outs = "err"
    out.write(f"{case}\t{','.join(f(v) for v in inputs)}\t{outs}\n")


def u(lo: float, hi: float) -> float:
    return round(R.uniform(lo, hi), 3)


# --- incident rates
for _ in range(150):
    c, hrs = R.randint(0, 50), u(-1000, 2_000_000)
    emit("trir", [c, hrs], lambda: h.calculate_trir(recordable_incidents=c, hours_worked=hrs), lambda r: [r.rate])
    emit("ltifr", [c, hrs], lambda: h.calculate_ltifr(lost_time_injuries=c, hours_worked=hrs), lambda r: [r.rate])
for _ in range(150):
    e = u(1, 200_000)
    a = [u(0, 150_000), u(0, 150_000), e, u(0, e * 1.1), u(0, 1.05), u(0, 50_000)]
    emit("emr", a, lambda: h.calculate_emr(actual_primary=a[0], actual_excess=a[1], expected_losses=a[2],
                                           expected_primary=a[3], weight=a[4], ballast=a[5]), lambda r: [r["emr"]])
for _ in range(150):
    d, m = u(0, 30_000), u(-1, 30)
    emit("incident_cost", [d, m], lambda: h.calculate_incident_cost(direct_cost=d, profit_margin_pct=m),
         lambda r: [r["indirect_multiplier"], r["indirect"], r["total"], r["revenue_needed"]])

# --- noise
for std in ("osha", "acgih", "eu"):
    for _ in range(200):
        n = R.randint(1, 3)
        segs = [(u(60, 125), u(-0.2, 8)) for _ in range(n)]
        keys = {"osha": ["dose_pel_pct", "dose_action_pct", "twa_pel_db", "twa_action_db", "action_level_exceeded",
                         "limit_exceeded", "ceiling_115dba_exceeded"],
                "acgih": ["dose_pct", "twa_db", "limit_exceeded"],
                "eu": ["lex_8h_db", "lower_action_exceeded", "upper_action_exceeded", "elv_exceeded_unprotected"]}[std]
        emit(f"noise_{std}", [n] + [v for s in segs for v in s],
             lambda: h.calculate_noise_exposure(segments=[{"leq": a, "hours": b} for a, b in segs], standard=std),
             lambda r: [r[k] for k in keys])

# --- vibration
for _ in range(100):
    a, t, ax = u(-0.5, 12), u(0, 12), R.randint(0, 2)
    emit("hav", [a, t], lambda: h.calculate_hav(vibration_ms2=a, exposure_hours=t),
         lambda r: [r["a8"], r["action_value_exceeded"], r["limit_value_exceeded"]])
    emit("wbv", [a / 5, t, ax], lambda: h.calculate_wbv(vibration_ms2=a / 5, exposure_hours=t, axis="xyz"[ax]),
         lambda r: [r["a8"], r["action_value_exceeded"], r["limit_value_exceeded"]])

# --- COSHH (exhaustive)
for g, q, v, fm in itertools.product("ABCDE", range(3), range(3), range(2)):
    emit("coshh", ["ABCDE".index(g), q, v, fm],
         lambda: h.calculate_coshh_risk_score(hazard_group=g, quantity_scale=["small", "medium", "large"][q],
                                              dustiness_or_volatility=["low", "medium", "high"][v],
                                              form=["solid", "liquid"][fm]),
         lambda r: [r["control_approach"]])

# --- WBGT
FR = ["75-100% work", "50-75% work", "25-50% work", "0-25% work"]
CATS = ["light", "moderate", "heavy", "very_heavy"]
RISK = ["low", "moderate", "high", "extreme"]
for _ in range(400):
    ta, tg = u(15, 52), u(15, 70)
    kind = R.randint(0, 1)
    wv = u(5, ta + 2) if kind == 0 else u(0, 100)
    outdoor, cat, accl, caf = R.randint(0, 1), R.randint(0, 3), R.randint(0, 1), R.choice([0.0, 0.5, 1.0, 3.0])
    kw = dict(dry_bulb_c=ta, globe_temp_c=tg, outdoor_solar=bool(outdoor), work_category=CATS[cat],
              acclimatized=bool(accl), clothing_adjustment_c=caf)
    kw["natural_wet_bulb_c" if kind == 0 else "relative_humidity_pct"] = wv
    emit("wbgt", [ta, tg, kind, wv, outdoor, cat, accl, caf], lambda: h.calculate_wbgt(**kw),
         lambda r: [r["wbgt"], r["wbgt_eff"], FR.index(r["max_work_fraction"]) if r["max_work_fraction"] in FR else -1,
                    RISK.index(r["risk_level"])])

# --- heat index
CAU = ["none", "caution", "extreme-caution", "danger", "extreme-danger"]
for _ in range(400):
    t, rh = u(-10, 55), u(0, 100)
    emit("heat_index", [t, rh], lambda: h.calculate_heat_index(temp_c=t, humidity=rh),
         lambda r: [r["heat_index_c"], CAU.index(r["caution"])])

# --- NIOSH
CPL = ["good", "fair", "poor"]
for _ in range(1000):
    a = [u(1, 80), u(0, 190), u(0, 190), u(0, 160), u(0, 17), u(0.1, 8), R.randint(0, 2), u(0, 40)]
    emit("niosh", a, lambda: h.calculate_niosh_lift(horizontal_cm=a[0], vertical_cm=a[1], vertical_travel_cm=a[2],
                                                    angle_degrees=a[3], frequency_per_min=a[4], duration_hours=a[5],
                                                    coupling_quality=CPL[a[6]], load_kg=a[7]),
         lambda r: [*(r["multipliers"][k] for k in ("HM", "VM", "DM", "AM", "FM", "CM")), r["rwl"], r["li"],
                    ["acceptable", "increased", "high"].index(r["risk"])])

# --- REBA / RULA (exhaustive postures; scores as one digit string per variant)
REBA_VARIANTS = [dict(), dict(load_kg=7), dict(load_kg=12, shock_or_rapid_force=True, coupling="unacceptable",
                                                static_posture=True, repeated_actions=True, rapid_large_changes=True),
                 dict(coupling="fair", static_posture=True)]
for vi, var in enumerate(REBA_VARIANTS):
    s = "".join(chr(ord("A") + h.calculate_reba(neck=n, trunk=t, legs=lg, upper_arm=ua, lower_arm=la, wrist=wr,
                                                **var)["score"])
                for n, t, lg, ua, la, wr in itertools.product(range(1, 4), range(1, 6), range(1, 5), range(1, 7),
                                                              range(1, 3), range(1, 4)))
    out.write(f"reba_sweep\t{vi}\t{s}\n")
for f_ in (0, 1, 3):
    s = "".join(str(h.calculate_rula(upper_arm=ua, lower_arm=la, wrist=wr, wrist_twist=tw, neck=nk, trunk=tr, legs=lg,
                                     muscle_use_a=f_ > 0, muscle_use_b=f_ == 1, force_a=f_, force_b=f_)["score"])
                for ua, la, wr, tw, nk, tr, lg in itertools.product(range(1, 7), range(1, 4), range(1, 5), range(1, 3),
                                                                    range(1, 7), range(1, 7), range(1, 3)))
    out.write(f"rula_sweep\t{f_}\t{s}\n")

# --- fire
for _ in range(150):
    occ, dist, w = R.randint(0, 600), u(0, 150), u(0.2, 4)
    emit("evacuation", [occ, dist, w], lambda: h.calculate_evacuation_time(occupants=occ, travel_distance_m=dist,
                                                                           exit_width_m=w),
         lambda r: [r["effective_width_m"], r["travel_s"], r["flow_s"], r["rset_s"], r["rset_minutes"]])
    area, hz, rating = u(1, 20_000), R.randint(0, 2), R.choice([None, 2, 3, 4, 6, 10, 20, 30, 40])
    emit("extinguisher", [area, hz, -1 if rating is None else rating],
         lambda: h.calculate_fire_extinguisher_size(floor_area_m2=area, hazard_class=["light", "ordinary", "extra"][hz],
                                                    rating_a=rating),
         lambda r: [r["area_per_extinguisher_m2"], r["count_minimum"]])
    kg, fa = u(0, 5000), u(1, 500)
    emit("fire_load_wood_office", [kg, fa],
         lambda: h.calculate_fire_load(items=[{"material": "wood", "material_kg": kg}], floor_area_m2=fa,
                                       occupancy="office"),
         lambda r: [r["fire_load_mj_per_m2"], r["exceeds_reference"]])

# --- environment / workload / risk
for _ in range(150):
    a, hh, occ, ez = u(1, 2000), u(2, 12), R.randint(0, 400), R.choice([0.8, 1.0, 1.2])
    emit("ventilation_office", [a, hh, occ, ez],
         lambda: h.calculate_ventilation(floor_area_m2=a, ceiling_height_m=hh, occupancy=occ, ez=ez),
         lambda r: [r["breathing_zone_cfm"], r["outdoor_air_cfm"], r["outdoor_air_lps"], r["outdoor_air_ach"]])
    w_, hpd, d_, ot = R.randint(0, 500), u(0, 14), R.randint(0, 365), u(0, 50)
    emit("manhours", [w_, hpd, d_, ot],
         lambda: h.calculate_manhours(workers=w_, hours_per_day=hpd, days=d_, overtime_pct=ot),
         lambda r: [r["regular"], r["overtime"], r["total"]])
    ss = [u(0, 5), u(0, 5), u(0, 30), u(0, 105), u(0, 105)]
    emit("safety_score", ss,
         lambda: h.calculate_safety_score(trir=ss[0], ltifr=ss[1], near_miss_per_recordable=ss[2],
                                          training_complete_pct=ss[3], audit_compliance_pct=ss[4]),
         lambda r: [r["score"], "ABCDF".index(r["grade"])])
    st = [u(0.8, 5) for _ in range(7)]
    names = ["demands", "control", "manager_support", "peer_support", "relationships", "role", "change"]
    emit("stress", st, lambda: h.calculate_stress_risk(**dict(zip(names, st, strict=True))),
         lambda r: [r["average_score"], ["poor", "needs_improvement", "good", "excellent"].index(r["rating"])])
for n_, lik, sev in itertools.product((4, 5), range(0, 7), range(0, 7)):
    emit("risk_matrix", [n_, lik, sev], lambda: h.calculate_risk_matrix(likelihood=lik, severity=sev,
                                                                        matrix=f"{n_}x{n_}"),
         lambda r: [r["score"], ["low", "medium", "high", "extreme"].index(r["band"])])
