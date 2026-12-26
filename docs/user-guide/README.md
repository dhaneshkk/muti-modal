# VisionGuard360 console: user guide

This guide covers the VisionGuard360 operator console (`vg360-server`) and who does what with it:

| guide | for | what it covers |
|---|---|---|
| [Operator guide](operator.md) | control-room operators, HSE officers | signing in, the Overview, Live and Rules & evidence pages, what to do when an alert or a camera-guard alarm comes in, site signals |
| [Rules, approvals and the MCC gate](rules-and-approval.md) | HSE engineers, rule authors and approvers | why a rule is *armed* or in *shadow*, four-eyes approval in iogp-editor, validation with MCC, the site rules (PPE, fire/smoke, line of fire, edge, lift, fall) |
| [Incidents and Stop Work](incidents.md) | HSE officers, engineers, operators | how armed alerts become numbered incidents, Stop Work notices, patterns, the Lean-checked lifecycle with CAPA and four eyes, severity on the operator's risk matrix |
| [Blocked exits and kit (OBSTRUCT)](blocked-exits.md) | HSE officers, engineers | keep-clear zones over exits, showers and extinguishers, the Lean-checked debounce, arming the rule |
| [Site signals and equipment gating](site-signals.md) | administrators, engineers | reading equipment state over Modbus RTU/TCP or MQTT, fail-safe staleness, arming zones only while their equipment runs |
| [Ship data over the video](ship-data.md) | administrators, operators | on a vessel: time, motion, wind, heading, speed and weather from NMEA 0183 sensors, shown on every frame; NO DATA |
| [Room radar](radar.md) | site engineers | merging two mmWave radars in one room into one list of people with `vg360-radar`: mounting, walk-around calibration, reading the output (stand-alone, simulated tests only so far) |
| [Evidence clips](evidence-clips.md) | HSE officers, operators, administrators | the sealed clip behind every alert, verifying it, exporting it with heads blurred, retention |
| [Camera calibration](calibration.md) | site engineers | calibrating cameras from snapshots, AprilTags and the GA drawing with `vg360-calib`, confirming calibrations, the calibration guard |
| [Floor distances and the floor twin](floor-distances.md) | HSE officers, site engineers | the Distances and Floor twin pages: floor distance of people and forklifts, between them, two-click measuring; calibrating one camera from floor tags |
| [Site plan](site-plan.md) | HSE leads, site engineers | the Site plan page: tracing the floor plan on calibrated camera pictures, safety zones and their rules, camera coverage, live people and forklifts with the proximity alert, saving and applying it |
| [Administrator guide](administrator.md) | site IT / system engineers | installing, `site.toml`, cameras, users and roles, API keys, TLS, the Rig Twin and deck calibration, the camera guard, evidence and audit |
| [Raspberry Pi 5](raspberry-pi.md) | site IT / system engineers | hardware spec, where a Pi may go on a rig, camera settings, sizing (`cameras × fps` against measured `ms`), install, systemd service, checks |
| [API guide](api.md) | integrators | the OpenAI-compatible `POST /v1/chat/completions`, API keys, the result format, the live and evidence endpoints |
| [Troubleshooting](troubleshooting.md) | everyone | sign-in problems, `403`s, cameras that pause, rules that never sound |

![Overview page](img/03-overview.jpg)

## Roles at a glance

Each role can do everything the roles before it can.

| role | can |
|---|---|
| `viewer` | see every page, live video, alerts, evidence snapshots |
| `operator` | + set site signals (crane load, pipe handling), re-capture a camera's guard reference, push frames to the API, take and draft incidents, add CAPA, acknowledge Stop Work |
| `engineer` | + apply a Rig Twin (deck model and zones) to the site, propose and confirm camera calibrations, approve or reject incident drafts, verify CAPA, close or dismiss incidents, set severity |
| `admin` | everything |
| `api` (keys only) | the `/v1` API: send frames, read models and camera health |

## About the screenshots

The screenshots come from a running `vg360-server run` site. The footage is **synthetic**:

- **The CCTV cameras** play videos rendered by the training notebook's own scene generator
  (`tools/demo_frames.py`).
- **The calibration cameras** play videos of the calibration notebook's synthetic deck
  (`tools/calib_synthetic.py`). CAM-02 is knocked by 0.8° halfway through.

The models come from the training notebook's quick smoke-test run, so they are deliberately under-trained.
This explains:

- the many smoke detections;
- tracks labelled as hard hats;
- the low MCC values on the Rules page, which are that run's real held-out MCC.

The approvals on the Rules page are **demo values**, there to show armed, draft and void rules. On a real
site, rules are approved in iogp-editor and their MCC is scored on footage from that site.

To regenerate the screenshots:

```bash
python tools/demo_frames.py /tmp/demo/cam03 --seed 6 --frames 300     # then ffmpeg -framerate 5 -i frame_%03d.png cam03.mp4
vg360-server run --config site.toml                                   # cameras with url = "/path/cam03.mp4"
```
