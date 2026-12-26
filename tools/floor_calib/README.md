# floor_calib

One-camera floor calibration from flat AprilTags, and the floor picture for the Floor twin page.
Node.js and ffmpeg only (no npm packages). Guide: [docs/user-guide/floor-distances.md](../../docs/user-guide/floor-distances.md).

| file | what it does |
|---|---|
| `fit_floor.js` | fits pinhole + radial k1, k2 and the camera pose to flat floor tags (Levenberg–Marquardt, Huber); writes `twin_cameras.json` (schema `vg360.twin-cameras/v1`) and `reference_<id>.png` |
| `make_floorplan.js` | projects one camera frame onto the floor: `floorplan_<id>.png` + `floorplan_<id>.json` for `/floor` |
| `clean_screenshot.js` | optional: removes drawn distance rings / a measurement line from a screenshot before it is used as the floor picture |

Corners come from `cargo run --release -p vg360-calib --example dump_tags -- <frames folder> <max tag id>`.
