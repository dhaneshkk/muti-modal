# Incidents and Stop Work

An **alert** is one rule firing on one camera. An **incident** is what the HSE team works on: alerts of
the same rule in the same zone, grouped, numbered, investigated and closed. This page covers the
**Incidents** page, how alerts become incidents, Stop Work notices and the incident lifecycle.

It covers milestone M1 of the implementation plan: tasks C1 (gate and Stop Work), C3 (lifecycle) and C4
(severity on the operator's risk matrix). Each alert's sealed clip (C2) is described in
[Evidence clips](evidence-clips.md). The ICAM draft (C5) and sign-off with PDF export (C6) come next.

- [From alerts to incidents](#from-alerts-to-incidents)
- [Stop Work](#stop-work)
- [Patterns](#patterns)
- [The lifecycle](#the-lifecycle)
- [Severity](#severity)
- [Configuration](#configuration)
- [Evidence](#evidence)
- [API](#api)

![Incidents page](img/18-incidents.jpg)

## From alerts to incidents

Every raised alert still gets its own evidence (snapshot, SHA-256, vesdb record) and a sealed
[clip](evidence-clips.md). Then:

- An alert of a **shadow** rule (not yet approved, or below its MCC floor; see
  [Rules, approvals and the MCC gate](rules-and-approval.md)) is recorded as an **observation**
  (`armed: false`). It never opens an incident.
- An alert of an **armed** rule joins the open incident of the same **rule and zone** if it comes within
  that incident's **window** (default 10 minutes after its last alert). Otherwise it opens a new incident.
- The **zone** is the zone the person or vehicle is in (the first of its certified zones). Alerts without
  one, such as fire and smoke tiles, use the camera (`camera-<name>`).
- Track ids are recorded as members, not used as the key: ByteTrack gives a person a new id after an
  occlusion, and that must not open a second incident.
- The rule runtime's own timing (`min_seconds`, grace, cooldown) is the persistence check. Incidents add
  no second wait.

Incident ids are `<rule>.<zone>.<epoch>`, for example `LIFT.DROP-1.3`. The epoch counts up per rule and
zone and is kept across restarts, so a closed or expired incident never blocks the next one, and an id is
never reused.

## Stop Work

A rule listed in `[incidents] stop_work` (by default `LIFT`) sends a **Stop Work notice** when it opens
a new incident, once the rule is armed:

- a red banner on every console page until someone acknowledges it (operators and above), or the incident
  is closed or dismissed;
- a `stop-work` entry in the live alert list;
- `stop-work-notified` and `stop-work-acknowledged` in the evidence log.

**A Stop Work notice is a notice to the crew, not an interlock.** VisionGuard360 is not a SIL-rated
system. A notice may drive the console, a beacon or a horn (through the site-signal relay, planned as
task B1), but never an ESD, a PLC interlock or anything that stops equipment.

Time to notice: the rule's `min_seconds`, plus up to one frame period at the camera's `fps`, plus about a
second of processing. At `fps = 1` and a 3 s rule that is about 5 s. Raise `fps` on cameras that watch
Stop Work rules.

## Patterns

The same rule and zone opening `pattern_count` incidents (default 3) within `pattern_window_s` (default
12 hours, a shift) is a **pattern**:

- the incident that completes it is flagged `pattern`, and its page asks for the severity to be reassessed
  (automation never changes severity, see below);
- `pattern-detected` goes to the evidence log and the live alert list;
- a pattern is raised once per window.

## The lifecycle

![An incident](img/19-incident-detail.jpg)

| state | who moves it on | next |
|---|---|---|
| OPEN | an operator takes it | INVESTIGATING, or DISMISSED (engineer, with a reason) |
| INVESTIGATING | an operator saves the draft (what happened, causes) | DRAFTED, or DISMISSED (engineer, with a reason) |
| DRAFTED | an engineer who did **not** write the draft approves it; the author may revise it meanwhile | REVIEWED |
| REVIEWED | an engineer rejects it (with what is missing) or, once at least one CAPA is added, opens the CAPA | DRAFTED or CAPA_OPEN |
| CAPA_OPEN | each CAPA is verified by someone **other than the person who added it**; then an engineer closes | CLOSED |

CLOSED and DISMISSED are final. The transitions are one table in `vg360-incident`, and
`proofs/Incident.lean` is generated from it and checked in CI:

- **I1:** every step moves one state forward; the only step back is REVIEWED → DRAFTED on reject; a
  dismissal is final;
- **I2:** CLOSED is reached only from CAPA_OPEN, with at least one CAPA and every CAPA verified;
- nothing leaves CLOSED or DISMISSED, and each state and action has at most one transition.

A test fails if the Lean file and the Rust table ever differ, so the proved transitions are the ones the
server runs. Four eyes (a different approver, a different CAPA verifier) is checked by the server on top.

## Severity

An incident opens with its rule's severity, marked **provisional**. From then on **only a person changes
it**: an engineer assesses the incident on the operator's risk matrix, which comes from the site's
[rule pack](administrator.md#hse-rule-pack) (Aramco first; the generic pack until a client pack is named).

![Severity on the risk matrix](img/21-incident-severity.jpg)

- Pick **likelihood** and **consequence** and give a reason. The score L × C falls in one of the pack's
  bands. The band's client name and required action are recorded, and the band's incident severity
  becomes the incident's severity, up or down.
- The page shows the pack's matrix with the current assessment outlined. Earlier assessments stay
  listed, and each is in the history.
- Each assessment records the pack id, version and **SHA-256**, so it can be traced to the exact matrix
  that was in force (the same hash as the `hse-pack-deployed` event).
- Later alerts and repeated patterns never change severity. A pattern asks for a reassessment.
- A closed or dismissed incident keeps the severity it was closed with.
- If the pack has no risk matrix, assessing is refused (409) and the page says why.

## Configuration

```toml
[incidents]
window_s = 600               # alerts within 10 min of the last one join the incident
pattern_count = 3            # 3 incidents of the same rule and zone ...
pattern_window_s = 43200     # ... within 12 h is a pattern
stop_work = ["LIFT"]         # rules whose new incidents send a Stop Work notice (once armed)

[incidents.rules.FIRE_DECK]  # per-rule overrides
window_s = 120
```

Incidents, the epochs and open Stop Work notices are kept in `<state>/incidents.json`.

## Evidence

Every step goes to `<state>/evidence/events.jsonl` and, with vesdb configured, to the subject
`/rigs/<rig>/cases/<id>`: `incident-opened` (a create-only write: vesdb refuses a second opening of the
same id, and the server logs such a refusal as `vesdb REFUSED`), `incident-alert-attached`,
`incident-transition`, `incident-draft-revised`, `capa-added`, `capa-verified`, `severity-assessed`
(likelihood, consequence, band, severity, pack and its SHA-256),
`pattern-detected`, `stop-work-notified`, `stop-work-acknowledged`. Shadow rules write `observation` on the
camera.

## API

| request | role | does |
|---|---|---|
| `GET /api/incidents` | viewer | every incident (newest first) and the open Stop Work notices |
| `GET /api/incidents/{id}` | viewer | one incident with its alerts, CAPA and history |
| `POST /api/incidents/{id}/{action}` | operator: `investigate`, `draft`, `revise`, `capa-add`; engineer: `approve`, `reject`, `open-capa`, `close`, `dismiss`, `capa-verify`, `assess` | form fields `note` (draft text or reason), `text` and `owner` (CAPA), `capa` (CAPA id), `likelihood` and `consequence` (assess) |
| `POST /api/stop-work/{id}/ack` | operator | acknowledge a Stop Work notice |

A refused action answers `409` with the reason (wrong state, four eyes, CAPA not verified).
