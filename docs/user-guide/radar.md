# Room radar: two radars, one list of people

`vg360-radar` merges two (or more) TI IWR6843 radars in one room into a single list of people. Each person keeps
one room id while either radar sees them. It runs on its own; it is **not yet connected** to the
console, the rules or the door camera.

What it does not do:

- **It does not know who anybody is.** Names come from a camera or badge.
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

- **`id_certain: false`** means the id may have been swapped, because two people came within 0.6 m or someone
  was found again after a gap. Do not use the name until a camera or badge confirms it.
- **`valid: false`** means no radar works. The list is then only what was last known.
- **`occupancy`** counts everyone who came in and was not seen leaving, including `missing` and `unseen` people.

`proofs/RadarMerge.lean` proves the bookkeeping: nobody is removed while no working radar covers their last
position, and before expiry people leave the list only at a door. (Two ids merged into one is a separate step,
not covered by the proof.) It proves nothing about how well a radar sees.

## Simulated results

SYNTHETIC: 8 × 6 m room, 20 one-minute runs per row, `cargo test --release -p vg360-radar -- --nocapture`. MCC is
over 1 m floor cells, occupied or not.

| people | radars | MCC | id changes (unflagged) | count right | count too low |
|---|---|---|---|---|---|
| 1 | sw only | 0.973 | 0 (0) | 97 % | 0.8 % |
| 1 | ne only | 0.974 | 0 (0) | 97 % | 0.8 % |
| 1 | both | 0.977 | 0 (0) | 97 % | 0.3 % |
| 3 | sw only | 0.951 | 113 (5) | 78 % | 2.8 % |
| 3 | ne only | 0.948 | 103 (8) | 84 % | 3.5 % |
| 3 | both | 0.970 | 90 (0) | 88 % | 1.2 % |
| 5 | sw only | 0.940 | 322 (10) | 69 % | 4.9 % |
| 5 | ne only | 0.922 | 262 (26) | 66 % | 7.8 % |
| 5 | both | 0.968 | 232 (3) | 83 % | 2.4 % |
| 8 | sw only | 0.900 | 788 (39) | 53 % | 10.9 % |
| 8 | ne only | 0.898 | 665 (50) | 43 % | 20.3 % |
| 8 | both | 0.958 | 562 (12) | 69 % | 4.9 % |

Almost every id change was flagged `id_certain: false`. The count can be **too low**, mostly when people are
close together or stand at a door, so never use it alone to declare a room empty.

The simulator has noise, people hiding behind each other, close people reported as one, and dropped detections.
It has **no** metal reflections, dust, fans, tools or radar interference, so expect worse on a site. Measure MCC
there against camera labels before relying on any of it.
