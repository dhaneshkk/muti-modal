// Floor picture for the Floor twin page: one camera frame projected onto the floor (every plan pixel is mapped
// into the picture through the camera's calibration and lens, then sampled), plus the plan frame, the
// camera's view outline and (optional) the back wall.
//
// usage: node make_floorplan.js <calib dir> <camera id> <options.json>
//   reads  <calib dir>/twin_cameras.json (vg360-calib format, e.g. from fit_floor.js)
//   writes <calib dir>/floorplan_<id>.png and floorplan_<id>.json   (served by GET /api/distance/{id}/floorplan.*)
// options.json (paths relative to it):
//   { "picture": "clean_view.png",        a frame of the camera WITHOUT people or tags (any image ffmpeg reads)
//     "picture_scale": 1, "picture_offset": 0,  if the picture is a scaled crop: picture px = frame px * scale + offset
//     "extent": [X0, X1, Y0, Y1],         plan metres (default: what the camera sees, up to 7 m)
//     "px_per_m": 160,
//     "wall_px": [[u, v], ...],           optional: frame pixels where the back wall meets the floor
//     "wall_seen_px": [[u, v], [u, v]] }  optional: the two ends of the wall that are really seen
// Needs ffmpeg on the PATH; no npm packages.
const fs = require("fs"), path = require("path"), { execFileSync } = require("child_process");

const [dir, id, optFile] = process.argv.slice(2);
if (!dir || !id || !optFile) { console.error("usage: node make_floorplan.js <calib dir> <camera id> <options.json>"); process.exit(1); }
const opt = JSON.parse(fs.readFileSync(optFile, "utf8")), rel = f => path.resolve(path.dirname(optFile), f);
const rec = JSON.parse(fs.readFileSync(path.join(dir, "twin_cameras.json"), "utf8")).cameras[id];
if (!rec) throw new Error(`${id} is not in ${path.join(dir, "twin_cameras.json")}`);
const cal = rec.calibration;

// ---------- camera model (same as static/distance/camera-model.js) ----------
const K = cal.intrinsics, R = cal.extrinsics.R_world_to_camera, C = cal.extrinsics.position_m;
const HI = cal.homography_image_to_plan, HP = cal.homography_plan_to_image, [FW, FH] = cal.image_size, RD = Math.hypot(FW, FH) / 2;
const dist = typeof K.distortion === "object" && K.distortion ? K.distortion : { k1: 0, k2: 0 };
const KD1 = (dist.k1 || 0) * (RD / K.f_px) ** 2, KD2 = (dist.k2 || 0) * (RD / K.f_px) ** 4;
const rho2 = (x, y) => ((x - K.cx) ** 2 + (y - K.cy) ** 2) / (RD * RD);
const hom = (M, x, y) => { const w = M[2][0] * x + M[2][1] * y + M[2][2]; return [(M[0][0] * x + M[0][1] * y + M[0][2]) / w, (M[1][0] * x + M[1][1] * y + M[1][2]) / w, w]; };
const undistort = (u, v) => { let x = u, y = v; for (let i = 0; i < 30; i++) { const r2 = rho2(x, y), s = 1 + KD1 * r2 + KD2 * r2 * r2; x = K.cx + (u - K.cx) / s; y = K.cy + (v - K.cy) / s; } return [x, y]; };
const distort = (x, y) => { const r2 = rho2(x, y), s = 1 + KD1 * r2 + KD2 * r2 * r2; return [K.cx + (x - K.cx) * s, K.cy + (y - K.cy) * s, r2]; };
const imgToWorld = (u, v) => { const [x, y] = undistort(u, v); return hom(HI, x, y); };
const worldToImg = (x, y) => { const [u, v, w] = hom(HP, x, y); if (w <= 0) return null; const q = distort(u, v); return q[2] > 1.3 ? null : q; };
// plan frame: origin = floor point below the camera, +y = the camera's view direction on the floor, +x = picture right
const an = Math.hypot(R[2][0], R[2][1]), fw = [R[2][0] / an, R[2][1] / an];
let rt = [fw[1], -fw[0]];
{ const side = p => (p[0] - C[0]) * rt[0] + (p[1] - C[1]) * rt[1]; if (side(imgToWorld(FW * 0.87, FH * 0.7)) < side(imgToWorld(FW * 0.13, FH * 0.7))) rt = rt.map(v => -v); }
const toPlan = (u, v) => { const p = imgToWorld(u, v); return [(p[0] - C[0]) * rt[0] + (p[1] - C[1]) * rt[1], (p[0] - C[0]) * fw[0] + (p[1] - C[1]) * fw[1]]; };
const fromPlan = (x, y) => [C[0] + x * rt[0] + y * fw[0], C[1] + x * rt[1] + y * fw[1]];

// ---------- the camera's view on the floor ----------
const RANGE = 7, border = [];
for (let u = 0; u <= FW; u += 16) border.push([u, FH - 1]);
for (let v = FH - 1; v >= 0; v -= 8) border.push([FW - 1, v]);
for (let u = FW - 1; u >= 0; u -= 16) border.push([u, 0]);
for (let v = 0; v < FH; v += 8) border.push([0, v]);
let view = border.filter(([u, v]) => imgToWorld(u, v)[2] > 0).map(([u, v]) => toPlan(u, v)).filter(([a, b]) => Math.hypot(a, b) <= RANGE);

// ---------- back wall (optional): least-squares line y = a + b x through its floor points ----------
let wall = null, wallY = () => Infinity;
if (Array.isArray(opt.wall_px) && opt.wall_px.length >= 2) {
  const P = opt.wall_px.map(q => toPlan(...q)), n = P.length;
  const sx = P.reduce((s, p) => s + p[0], 0), sy = P.reduce((s, p) => s + p[1], 0), sxx = P.reduce((s, p) => s + p[0] ** 2, 0), sxy = P.reduce((s, p) => s + p[0] * p[1], 0);
  const b = (n * sxy - sx * sy) / (n * sxx - sx * sx), a = (sy - b * sx) / n;
  wallY = x => a + b * x;
  wall = { a, b, seen: (opt.wall_seen_px || []).length === 2 ? opt.wall_seen_px.map(q => toPlan(...q)[0]) : null };
  view = view.map(([x, y]) => [x, Math.min(y, wallY(x))]);
}

// ---------- extent and the top-down picture ----------
const xs = view.map(p => p[0]), ys = view.map(p => p[1]);
const [X0, X1, Y0, Y1] = opt.extent || [Math.floor(Math.min(...xs, 0) * 2) / 2 - 0.5, Math.ceil(Math.max(...xs, 0) * 2) / 2 + 0.5, -0.5, Math.ceil(Math.max(...ys, 1) * 2) / 2 + 0.5];
const PPM = opt.px_per_m || 160, PW = Math.round((X1 - X0) * PPM), PH = Math.round((Y1 - Y0) * PPM);
const pic = rel(opt.picture), SC = opt.picture_scale || 1, OFF = opt.picture_offset || 0;
const probe = execFileSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0", pic]).toString().trim().split(",").map(Number);
const [SW, SH] = probe, src = execFileSync("ffmpeg", ["-v", "error", "-i", pic, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"], { maxBuffer: 1 << 28 });
const img = Buffer.alloc(PW * PH * 4);
for (let j = 0; j < PH; j++) for (let i = 0; i < PW; i++) {
  const x = X0 + (i + 0.5) / PPM, y = Y1 - (j + 0.5) / PPM, o = (j * PW + i) * 4;
  if (y > wallY(x) + 0.02) continue;                                   // behind the back wall: not floor
  const q = worldToImg(...fromPlan(x, y)); if (!q) continue;
  const u = q[0] * SC + OFF, v = q[1] * SC + OFF;
  if (u < 0 || v < 0 || u >= SW - 1 || v >= SH - 1) continue;
  const x0 = Math.floor(u), y0 = Math.floor(v), dx = u - x0, dy = v - y0;
  for (let c = 0; c < 3; c++) { const g = (xx, yy) => src[(yy * SW + xx) * 3 + c]; img[o + c] = g(x0, y0) * (1 - dx) * (1 - dy) + g(x0 + 1, y0) * dx * (1 - dy) + g(x0, y0 + 1) * (1 - dx) * dy + g(x0 + 1, y0 + 1) * dx * dy; }
  img[o + 3] = 255;
}
const pngFile = path.join(dir, `floorplan_${id}.png`), jsonFile = path.join(dir, `floorplan_${id}.json`);
execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", `${PW}x${PH}`, "-i", "pipe:0", pngFile], { input: img });
const r3 = v => +v.toFixed(3);
fs.writeFileSync(jsonFile, JSON.stringify({
  made: new Date().toISOString(), camera_id: id, source: path.basename(pic),
  frame: { C: [C[0], C[1]], rt, fw }, extent: { X0, X1, Y0, Y1, PPM },
  camera: { h: C[2], tilt: cal.extrinsics.pitch_down_deg },
  view: view.map(p => p.map(r3)), wall, wall_distance_m: wall ? r3(wallY(0)) : null,
}, null, 1));
console.log(`${id}: floor picture ${PW}x${PH} px (${(X1 - X0).toFixed(1)} x ${(Y1 - Y0).toFixed(1)} m)${wall ? `, back wall ${wallY(0).toFixed(2)} m from below the camera` : ""} -> ${pngFile}`);
