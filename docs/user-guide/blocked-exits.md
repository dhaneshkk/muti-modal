# Blocked exits and kit (OBSTRUCT)

Exits, safety showers, eyewash stations, extinguishers and muster paths must stay clear. A **keep-clear** zone
over each one is watched for something that is **not a person** sitting in it. When it stays, the rule
**OBSTRUCT** raises a high alert. This is plan task B2.

- [How it works](#how-it-works)
- [What is proved](#what-is-proved)
- [Setting it up](#setting-it-up)
- [Arming the rule](#arming-the-rule)
- [Limits](#limits)

## How it works

1. **Against the reference view.** The camera guard keeps a reference picture of each camera's view. On every
   analysed frame, each keep-clear zone is compared with that reference, through the guard's correction when the
   camera has moved slightly.
2. **People are left out.** Pixels under any person box, grown by 15 %, do not count. When people cover more than
   half the zone, the frame says nothing about it (**unknown**).
3. **Lighting is matched first.** The brightness and contrast change is measured on a ring of background
   *around* the zone and applied before comparing. Daylight or lamps do not read as an obstruction, and an object
   inside the zone cannot hide itself by shifting the zone's own average.
4. **Each frame gives a sample:**
   - **blocked**: at least 25 % of the zone's visible pixels changed;
   - **clear**: at most 10 % changed;
   - **unknown**: people cover it, or the guard cannot vouch for the view.

   Between the two thresholds, a zone already under suspicion stays blocked and a clear one stays clear.
5. **Debounce.** The zone is raised after **30 s** of blocked samples with no clear sample among them. Unknown
   frames neither count nor reset. It is raised **once**, and released after **10 s** of clear samples.
6. **To the rules.** A raised zone is an `obstruction` object in that zone. OBSTRUCT fires on it, and the alert,
   its clip and any incident carry the zone's id. Raising and releasing are also logged as `obstruct-raised` and
   `obstruct-released`.

Tested on a recorded scene: a box placed in an exit zone was raised 3 s later (with `hold_s = 3`) and released
2 s after it was removed. The background stayed below 5 % changed throughout.

## What is proved

`proofs/Obstruct.lean` models the debounce state machine and is checked in CI. The Rust code is compared with
it exhaustively on a grid of more than 10,000 cases. It proves that:

- an unknown sample changes nothing;
- **less than the hold time of blocked samples never raises**, wherever they fall in the sequence. A person
  passing through therefore never raises: their own pixels are left out, they make the zone unknown while they
  cover it, and any brief change at their edges is shorter than the hold;
- once raised, the next edge is a release, never a second raise;
- less than the release time of clear samples never releases.

The comparison with the reference is a measurement, not a proof. Its thresholds are set, and the rule armed,
only after the site MCC check below.

## Setting it up

- **Rig Twin:** give the zone the rule `clear` (it becomes noun `keep-clear`).
- **Image zones in site.toml:**

  ```toml
  [[camera.zone]]
  id = "Exit-2"
  noun = "keep-clear"
  poly = [[400, 250], [580, 250], [580, 380], [400, 380]]
  ```

- **Thresholds** (defaults shown):

  ```toml
  [obstruct]
  on_frac = 0.25          # share changed to count as blocked
  off_frac = 0.10         # share changed to count as clear
  pixel_diff = 30         # grey-level change per pixel, after lighting is matched
  hold_s = 30.0           # blocked time before raising
  release_s = 10.0        # clear time before releasing
  max_person_cover = 0.5  # more people than this: the frame is unknown
  person_margin = 0.15
  max_dt_s = 2.0          # a longer gap between frames counts as this much
  ```

The camera guard must be on (`[guard]`, on by default), since the guard's reference is what zones are compared
with. Re-capture a camera's reference (Settings) after a planned, permanent change to its view.

`GET /v1/cameras` shows each keep-clear zone's phase, last sample, changed share and person cover.

## Arming the rule

OBSTRUCT is in `rules/obstruct.json`. Import it into iogp-editor, where it is mapped to IOGP Life-Saving Rule 1,
*Bypassing Safety Controls* (confirm that mapping with the client). Until it is approved by someone other than
its author **and** reaches an MCC of at least **0.75** on held-out footage from the site, it runs in **shadow**:
its alerts are recorded as observations with clips, which are the footage to label, and never sound.

## Limits

- An object that looks like the floor under it (same grey, no texture) changes few pixels and may not be seen.
- A permanent change to the scene, such as new equipment installed in the zone, reads as an obstruction until
  the reference is re-captured.
- A deck zone on a calibrated camera is projected into the image without lens distortion, so near the frame
  edges of a wide lens the measured region is slightly off the drawn one.
