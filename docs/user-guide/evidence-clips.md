# Evidence clips

Every raised alert gets a short **clip**: the frames the analytics saw just before the alert and the alert
frame itself. The clip is sealed as recorded and never edited. When it leaves the site it goes out as an
**export**, with heads blurred, and every export is logged. This is plan task C2 (and B4).

- [What a clip holds](#what-a-clip-holds)
- [Sealed, then verified](#sealed-then-verified)
- [Exports and blurring](#exports-and-blurring)
- [Retention](#retention)
- [Configuration](#configuration)
- [API](#api)

![An evidence clip](img/22-evidence-clip.jpg)

## What a clip holds

- **Frames.** Each camera keeps the frames it analysed over the last few seconds in memory, unencoded. When a
  rule raises an alert, the frames of the rule's **clip window** (2 s by default) that end at the alert frame
  are written as JPEGs.
- **The key frame.** The alert frame again, at full quality (`key.jpg`).
- **`manifest.json`.** The camera, the rule and its approved version, the rule configuration's SHA-256, the
  alert, the zone, and for every frame its time, the person and hard-hat boxes and the frame's SHA-256,
  and on a vessel the [ship data](ship-data.md) the frame showed.
- **Shared clips.** Alerts of the same rule on the same camera within one clip window share one clip, so a
  burst of alerts does not write the same frames many times.
- **Shadow rules too.** Clips are recorded for alerts of rules still in shadow, so footage is there for site
  labelling.

The clip is stored as `<state>/evidence/clips/<clip>.zip`. The **Evidence** list on an incident links each
alert's clip, and the live alert carries the clip id and hash.

A clip contains the frames the server *analysed*. That is the camera's analysis rate (`fps` in site.toml),
reduced further when the server is busy, not the camera's full frame rate. A 2 s clip at 5 fps has up to
11 frames. The plan notes that 2 s shows the moment rather than the lead-up: the incident timeline comes from
the tracks' detection events, and a rule's window can be lengthened (see [Configuration](#configuration)).

## Sealed, then verified

- The pack is created once and never rewritten. Its **SHA-256** is written to the evidence log as
  `clip-sealed`. With vesdb configured, it is also written to vesdb under `/rigs/<rig>/clips/<clip>` as a
  **create-only** write, which vesdb refuses if that clip id was ever written before.
- The clip page and `GET /api/clips/{id}/verify` recompute the hash of the pack on disk and compare it with
  the sealed one. A pack that does not match shows **HASH MISMATCH**, and it cannot be exported.
- The pack is kept **unblurred**. Authorised console users see the frames as recorded; anything that leaves
  the site goes out as an export.

## Exports and blurring

**Operators and above** can export a clip (**Export with heads blurred** on the clip page, or
`POST /api/clips/{id}/export`). The export is a zip containing:

- the frames, with every detected person's **head band** and every detected **hard hat with the face below
  it** covered by a coarse mosaic;
- `play.html`, which plays the frames in any browser;
- `manifest.json`, naming the sealed pack's SHA-256, who exported it and when, and how many regions were
  blurred.

The head band is the region `vg360_core::geometry::head_of` accepts a hard hat in: from a sixth of the
person's height above the box to a third below its top. A test checks that it holds every head position the
rules accept. Each export is logged as `clip-exported` (in vesdb under the clip's subject), with who, when
and the export's own SHA-256, and the clip page lists every export.

**Only what the detector found is blurred.** A person the detector missed (very small, occluded, or out of
the model's training range) is not blurred. Check an export before it leaves the site.

## Retention

- Packs are kept for **61 days** (two months) by default.
- A pack cited by an incident that is still open is **held** until the incident closes or is dismissed.
- The sweep runs at start-up and then every hour. It deletes expired packs and writes `clip-deleted`. The
  sealed record and hash **remain** after deletion, so the clip's existence and hash can still be shown.
- The clip page says how long a pack has left, or which incident holds it.

## Configuration

```toml
[clips]
seconds = 2.0          # clip window before and including the alert frame (decision: 2 s)
retention_days = 61    # decision: two months; held while an open incident cites the clip
quality = 85           # JPEG quality of the clip frames (the key frame is 95)

[clips.rules]          # a longer window for a rule, if reviewers find the default too short
LIFT = 4.0
```

## API

| request | role | does |
|---|---|---|
| `GET /api/clips` | viewer | every clip, newest first |
| `GET /api/clips/{id}` | viewer | the clip's record, its manifest and its retention |
| `GET /api/clips/{id}/verify` | viewer | the pack's hash now against the sealed one |
| `GET /api/clips/{id}/frame/{n}` | viewer | frame `n` as recorded (unblurred) |
| `POST /api/clips/{id}/export` | operator | the blurred export (a zip), logged |

A deleted clip answers `410` to frame and export requests. A clip whose pack no longer matches its sealed hash
answers `409`.
