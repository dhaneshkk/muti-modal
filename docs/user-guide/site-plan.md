# Site plan

**Site plan** (`/plan` in the console) is the site's floor plan as vector drawing: spaces, walls, doors,
emergency exits, furniture and safety zones, built from what the calibrated cameras measured. On the same
plan it shows what each camera covers, and the people and forklifts the engine sees, live.

It is for sites without a GA drawing (warehouses, workshops, plant rooms). The deck version for rigs is
the **Site twin** page (Rig Twin). Both save to the same site twin, so a site uses one or the other.

## What it needs

- At least one camera calibrated from floor tags (see [Floor distances](floor-distances.md) and
  [Camera calibration](calibration.md)). Without one, the page still draws and plans, but nothing is measured.
- Optionally, a measured back wall: if `floorplan_<id>.json` exists (made by
  `tools/floor_calib/make_floorplan.js`), **Start from measurements** puts that wall on the plan.

## The plan frame

The plan uses the calibration's floor frame (metres): the same frame the engine grounds people in. A
calibrated camera is drawn at its measured position, height and heading, and cannot be moved by hand.
The blue dashed outline is the floor that camera sees (up to 8 m). With more than one calibrated camera,
calibrate them in one floor frame (shared tags, or tag positions measured in one frame).

## Drawing

1. Pick a part on the left: a space (room, corridor, store), structure (wall, glass, door, emergency exit,
   pillar, stairs), furniture, or a safety zone (walkway, forklift lane, keep-clear, restricted,
   server / electrical room, work at height, drop zone).
2. Click its corners **on the camera picture** below the plan (each click becomes a floor point through the
   calibration, so the part is measured), or on the plan itself. Close an area by clicking its first
   corner, double-clicking or pressing Enter. Backspace removes the last corner, Shift keeps lines
   straight, Escape cancels.
3. Click a part to edit it: drag it, drag its corners, or type a side's true length in the inspector (the
   far end moves along the side). Ctrl+Z undoes.

Everything on the plan is drawn back onto the camera picture, so a wrong corner shows at once. The
**Measurements** tab lists every size, and whether it was traced on a picture or drawn by hand. Check
hand-drawn parts with a tape.

## Coverage

The teal raster is the floor a camera sees: the feet are in the picture, a 1.7 m person is at least the
detector's minimum height (default 28 px at 416), and no wall, pillar or rack is in between. Calibrated
cameras use their measured model (lens included). **Planned cameras** (orange) are for deciding where to
put the next camera. Calibrate it once it is up.

## Zones and rules

Each safety zone has rules: **No entry** → `restricted-area`, **Keep clear** → `keep-clear`, **Work at
height** → `height-zone`, **Drop zone** → `drop-zone` (the twin zone nouns, `[twin_zone_nouns]` in
site.toml). An emergency exit carries a keep-clear zone on both sides of the opening (1 m by default).
The **Zones and rules** tab shows how much of each zone the cameras see.

The engine's zones are convex. A concave zone (an L-shaped lane) is sent as convex parts
(`<id>-1`, `<id>-2`, …), which the Checks tab mentions.

## Live

People and forklifts appear on the plan as the engine tracks them (the engine's deck point when the
camera is grounded, else the bottom centre of the box through the calibration). When a person comes closer
to a forklift than the **forklift alert distance** (1 m by default), the page shows a STOP banner, a red
line with the distance, and a line in the alert log. A person inside a No-entry zone is ringed.

These page alerts are a display. The incidents come from the engine's rules on the applied zones. To try
the alerts without a camera feed, tick **Simulate two people and a forklift** on the Live tab.

## Saving and applying

**Save and apply to site** sends the plan to `POST /api/twin` (engineer role) as a `vg360_twin: 1` file:

- `cameras`: calibrated cameras at their measured pose (so the calibration's twin check passes), and the
  planned ones;
- `zones`: `"shape": "polygon"` with `points` in metres and their rules;
- `plan`: the drawing itself, which the page loads back.

The server saves it to `<state>/twin.json` and re-applies it at the next start. Zones reach the engine only
for cameras that name a twin camera in site.toml:

```toml
[[camera]]
name = "CAM-1"
calibration = "CAM-1"
twin_camera = "CAM-1"     # the Site plan's camera id is the site camera's name
```

The page also keeps a copy in the browser. On opening, the newer of the two is used. The **Export** tab
copies, downloads or loads the file.
