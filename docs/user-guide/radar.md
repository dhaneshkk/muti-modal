# Room radar: two radars, one list of people

`vg360-radar` merges two (or more) TI IWR6843 radars in one room into a single list of people. Each person keeps
one room id while either radar sees them. It runs on its own, or inside `vg360-server`, where the camera
outside the door and badge reads give people names ([below](#names-the-door-camera-and-badges)). No rule or
alarm uses it.

What it does not do:

- **It does not know who anybody is.** Names come from badge reads (or a face match), checked against the door
  camera.
- **It does not detect falls**, activities or PPE.
- **It is not an interlock.** Do not start or stop equipment on it.

**Status:** tested with simulated radars only. No real board has been connected yet.

## Hardware

- Two IWR6843AOPEVM (or ISK) boards with TI Radar Toolbox's **3D People Tracking** firmware. The older
  *3D People Counting* lab has another packet format and is not read.
- One Linux box with both boards on USB. Each board gives two serial ports: command and data.
- Mount them in opposite corners, 2 to 2.5 m high, tilted down about 30°, not facing each other head-on, away
  from fans and large metal sheets.
- **Check for interference:** record a walk with one radar on, then with both on. If the second recording has
  more ghosts or gaps, move or turn one radar, or give them different chirp bands.

## Set up

1. Copy [`radar.example.toml`](../../crates/vg360-radar/radar.example.toml) to `radar.toml`. Fill in the room,
   **every** door, the ports, TI's `.cfg` file for your board, and each radar's height and tilt.
2. Measure the first radar's position and direction by hand. `yaw_deg` is the direction it faces, counter-clockwise
   from the room's x axis.
3. Empty the room. Start recording, then **one** person walks a loop around the whole room for two minutes:

   ```bash
   vg360-radar record --config radar.toml --out walk --seconds 120
   vg360-radar calibrate --config radar.toml --captures walk
   ```

4. Copy the printed `pose` into `radar.toml`. Calibration refuses a walk that is too short, too straight, or
   that does not fit (paths more than 0.40 m apart). It also notices when one board is upside down.
5. **Check left and right.** Stand in a known corner and compare with the output. If the whole room is mirrored,
   set `mirror_x = true` on the first radar and calibrate again. Two people who worked with these boards could
   not confirm TI's sign for left and right, so do not skip this.
6. Repeat the walk whenever a radar is knocked.

If the board's configuration already levels its coordinates, set `tilt_deg = 0`.

## Run

```bash
vg360-radar run --config radar.toml                        # live
vg360-radar replay --config radar.toml --captures walk     # from a recording
vg360-radar demo                                           # SYNTHETIC people
```

One JSON line per 100 ms (`room`), and one per `event`.

| `status` | meaning |
|---|---|
| `active` | a radar sees the person now |
| `missing` | a working radar covers their last position and sees nobody: **go and check** |
| `unseen` | no working radar covers their last position |

| `event` | meaning |
|---|---|
| `entered`, `exited` | through a door |
| `appeared-inside` | first seen away from a door: a missed entry, or a reflection |
| `missing`, `unseen`, `found` | lost inside the room, and seen again |
| `merged-into` | two ids turned out to be one person |
| `expired` | missing for `expire_s` (10 minutes) and dropped from the list |

- **`id_certain: false`** means the id may have been swapped, because two people came close
  together or someone was found again after a gap.
- **`name`** is set only while nobody else is possible. Otherwise `maybe` lists the candidates, and
  `maybe_other: true` means it may also be somebody else.
- **`valid: false`** means no radar works. The list is then only what was last known.
- **`occupancy`** counts everyone who came in and was not seen leaving, including `missing` and `unseen` people.

`proofs/RadarMerge.lean` proves the bookkeeping: nobody is removed while no working radar covers their last
position, and before expiry people leave the list only at a door. (Two ids merged into one is a separate step,
not covered by the proof.) It proves nothing about how well a radar sees.

## Names: the door camera and badges

In `radar.toml`, give the door its `camera` and draw the `doorway` in that camera's picture (see the example
file). In `site.toml`:

```toml
[[room]]
name = "Level 2 plant room"
radar = "radar-level2.toml"
```

The badge reader, or a face or palm match, posts each read on the way in with an API key:

```bash
curl --cacert state/tls/cert.pem https://rig7-vg360.local:8443/v1/badge -H "Authorization: Bearer $VG360_KEY" \
  -H 'Content-Type: application/json' -d '{"room": "Level 2 plant room", "door": "main", "name": "Ana K."}'
```

**How a name is given.** The server compares three things that happen within 3 s of each other at a door: people
the camera saw go in, new people on the radars, and badges. One of each means the person is named, about 6 s after
coming in. Anything else is not guessed:

| what happened | result |
|---|---|
| two people together, two badges | each is "Ana or Ben" |
| two people, one badge | each is "Ana or unknown", and a check |
| no badge | unnamed, with the camera's track id |
| the camera was blind, moved or silent | "Ana or unknown" |
| two people pass close inside | each becomes "Ana or Ben" |
| an operator confirms one of the two | the other is named too |

**Checks** on the Rooms page are things to look at. The important one is *gone from the radars, but the camera did
not see them leave*: that person may be down near the door.

**On the console**, *Rooms* shows the plan, everyone inside and the checks. Operators can set a name after looking,
or mark a missing person as left. `GET /api/rooms` gives the same as JSON.

**Limits**

- The door camera must be a `[[camera]]` that this server reads. The doorway is in pixels of its decoded frame.
- While the camera guard compensates for a shifted view, the camera does not count and nobody is named.
- A borrowed badge gives the wrong name. A face or palm match does not have that problem.
- Badges are read on the way in only.

**Privacy.** This follows named people inside a room. Tell workers, get the consent the law asks for, and do not use
it in toilets, changing rooms or prayer rooms. Names are kept in memory only; the evidence log gets room ids, never
names.

## Simulated results

SYNTHETIC: 8 × 6 m room, 20 one-minute runs per row, `cargo test --release -p vg360-radar -- --nocapture`. MCC is
over 1 m floor cells, occupied or not.

| people | radars | MCC | id changes (unflagged) | count right | count too low |
|---|---|---|---|---|---|
| 1 | sw only | 0.973 | 0 (0) | 97 % | 0.8 % |
| 1 | ne only | 0.974 | 0 (0) | 97 % | 0.8 % |
| 1 | both | 0.977 | 0 (0) | 97 % | 0.3 % |
| 3 | sw only | 0.948 | 102 (4) | 77 % | 2.6 % |
| 3 | ne only | 0.950 | 115 (4) | 85 % | 3.5 % |
| 3 | both | 0.972 | 128 (2) | 87 % | 1.4 % |
| 5 | sw only | 0.937 | 314 (9) | 77 % | 4.9 % |
| 5 | ne only | 0.925 | 313 (16) | 61 % | 7.3 % |
| 5 | both | 0.965 | 258 (2) | 78 % | 2.3 % |
| 8 | sw only | 0.904 | 824 (39) | 46 % | 10.4 % |
| 8 | ne only | 0.893 | 771 (45) | 39 % | 18.3 % |
| 8 | both | 0.956 | 719 (16) | 69 % | 5.5 % |

Almost every id change was flagged `id_certain: false`. The count can be **too low**, mostly when people are
close together or stand at a door, so never use it alone to declare a room empty.

**Names.** SYNTHETIC: workers come in, tap (5 % forget), walk about and leave; 40 two-minute runs per row. Share of
the time the radars see a person. MCC is over (person, name) pairs.

| workers | arriving | named, right | "one of two", right | less than that | wrong | MCC |
|---|---|---|---|---|---|---|
| 1 | alone | 78.1 % | 0.0 % | 21.9 % | 0.00 % | n/a |
| 2 | one at a time | 58.3 % | 6.5 % | 35.2 % | 0.00 % | 0.641 |
| 3 | one at a time | 50.5 % | 5.8 % | 43.5 % | 0.28 % | 0.634 |
| 5 | one at a time | 40.7 % | 10.1 % | 48.7 % | 0.55 % | 0.593 |
| 5 | every 6 s | 13.0 % | 4.4 % | 82.5 % | 0.08 % | 0.326 |
| 5 | every 2 s | 0.0 % | 0.2 % | 99.8 % | 0.00 % | 0.014 |

Names are rarely wrong, but **several people moving around one room soon become "Ana or Ben or ..."**: radar cannot
tell them apart after they pass each other. If names must hold in a busy room, workers need tags (UWB), or a camera
inside must recognise them again.

The simulator has noise, people hiding behind each other, close people reported as one, and dropped detections.
It has **no** metal reflections, dust, fans, tools or radar interference, so expect worse on a site. Measure MCC
there against camera labels before relying on any of it.
