# Floor distances and the floor twin

Two console pages measure along the floor with a calibrated camera:

| page | what it shows |
|---|---|
| **Distances** (`/distance`) | the camera's live frame with blue 1–5 m rings, each person's and forklift's distance along the floor from the point below the camera (and to the lens), the distance between every two of them, and a two-click floor measurement |
| **Floor twin** (`/floor`) | the floor seen from above, with the live people (coloured dots) and forklifts (orange), their trails over the last 10 s and the distances between them |

The pages are information only: their numbers raise no alerts and change nothing in the rules.

## What they need

- The camera calibrated with `vg360-calib`, or with `tools/floor_calib/fit_floor.js` (below), and linked in
  `site.toml` with `calibration = "<id>"`. Both pages list only cameras that have a calibration.
- For the floor twin's picture: `floorplan_<id>.png` and `floorplan_<id>.json` in `[calibration] dir`, made with
  `tools/floor_calib/make_floorplan.js`. Without them the page draws the grid and the camera's view only.

## How a distance is measured

1. The engine tracks people and forklifts in the live frames (`/api/live/events`).
2. Each track's floor point: the engine's deck position (`deck_m`) when the camera is grounded, otherwise
   the bottom centre of its box mapped onto the floor through the calibration (lens corrected).
3. The page keeps the median of the last 5 floor points of each track, so the numbers stay steady.
4. Distance = along the floor from the point straight below the camera. Between two tracks: along the floor
   between their floor points. A forklift is measured at the bottom centre of its box; its nearest edge
   can be closer.
5. `≈` marks a box that touches the bottom of the picture: the feet may be cut off.

Clicks measure points **on the floor**. A point on a table or a sofa top is not on the floor and reads too far.

## Calibrating one camera with floor tags (no GA drawing)

Where there is no GA drawing (a warehouse, a workshop), one camera can be calibrated from AprilTags lying flat
on the floor. Tested on a 2304×1296 indoor camera with ten 150 mm tags: height 2.09 m, corner RMS 0.15 px,
tag edges measured back on the floor at 148–152 mm.

1. Print tag36h11 tags, black square 150 mm, at 100 % (never "fit to page"); measure one.
2. Lay 8–10 of them **flat on the floor**, spread over the whole view: near, far, left, right, corners.
   No wall tags. A wide spread is what lets the fit find the camera height.
3. Save about 6 full-resolution frames into a folder, then find the corners:

   ```
   cargo run --release -p vg360-calib --example dump_tags -- <frames folder> 9 > corners.json
   ```

4. Fit, and write the result in vg360-calib's format:

   ```
   node tools/floor_calib/fit_floor.js corners.json 0.15 <site>/calib CAM-1 clean_view.png
   ```

   `clean_view.png`: a frame of the same view **without the tags**; it becomes `reference_CAM-1.png` for the
   tamper monitor. The record is `PROPOSED` when the corner RMS is under 0.5 px, every tag's fitted size is
   within 3 % and at least 6 tags were used; otherwise `NEEDS_REVIEW` with the reasons.
5. Take the tags away. Confirm the calibration on the **Calibration** page.
6. Optional, the floor picture: write `floorplan_CAM-1.options.json` next to the picture (see the top of
   `make_floorplan.js`), then

   ```
   node tools/floor_calib/make_floorplan.js <site>/calib CAM-1 floorplan_CAM-1.options.json
   ```

The tools need Node.js and ffmpeg; no npm packages. If the camera is moved, calibrate again.
