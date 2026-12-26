// Single-camera floor calibration from flat AprilTags of known size.
// Model: pinhole (square pixels, principal point = image centre) + OpenCV radial k1, k2; camera pose;
// every tag lies on the floor z = 0 with its own (x, y, yaw); the lowest tag id is the origin.
// Fit: Levenberg-Marquardt on all corner pixels (robust Huber weights).
// Check: a second fit lets every tag's size float (except the reference): sizes should come out at size_m.
// Writes vg360-calib's format (schema vg360.twin-cameras/v1) so vg360-server loads it like its own calibration:
//   <calib dir>/twin_cameras.json   this camera's record (other cameras already in the file are kept)
//   <calib dir>/reference_<id>.png  the tamper monitor's reference view (give a frame WITHOUT the tags)
//
// usage: node fit_floor.js <corners.json> <tag size m> <calib dir> [camera id=CAM-1] [reference.png]
//   corners.json: from the vg360-calib example  cargo run --release -p vg360-calib --example dump_tags -- <frames dir> <max id>
//   example:      node tools/floor_calib/fit_floor.js corners.json 0.15 site/calib CAM-1 site/clean_view.png
const fs = require("fs"), path = require("path");
const [cornersFile, sizeArg, outDir, camId = "CAM-1", referenceFile] = process.argv.slice(2);
if (!cornersFile || !sizeArg || !outDir) { console.error("usage: node fit_floor.js <corners.json> <tag size m> <calib dir> [camera id] [reference.png]"); process.exit(1); }
const SIZE = +sizeArg;
const D = JSON.parse(fs.readFileSync(cornersFile, "utf8"));
const W = D.w, Hh = D.h, CX = W / 2, CY = Hh / 2;
const ids = Object.keys(D.tags).map(Number).sort((a, b) => a - b);
const obs = ids.map(id => D.tags[id]);
// tag-frame corner coordinates (OpenCV ArUco order TL TR BR BL = (1,1) (-1,1) (-1,-1) (1,-1)), half size
const Q = [[1, 1], [-1, 1], [-1, -1], [1, -1]];

// ---------- small linear algebra ----------
const solve = (A, b) => { // Gaussian elimination with partial pivoting
  const n = b.length, M = A.map((r, i) => [...r, b[i]]);
  for (let c = 0; c < n; c++) {
    let p = c; for (let r = c + 1; r < n; r++) if (Math.abs(M[r][c]) > Math.abs(M[p][c])) p = r;
    [M[c], M[p]] = [M[p], M[c]];
    if (Math.abs(M[c][c]) < 1e-300) return null;
    for (let r = 0; r < n; r++) if (r !== c) { const f = M[r][c] / M[c][c]; if (f) for (let k = c; k <= n; k++) M[r][k] -= f * M[c][k]; }
  }
  return M.map((r, i) => r[n] / r[i]);
};
const rodrigues = ([a, b, c]) => {
  const t = Math.hypot(a, b, c);
  if (t < 1e-12) return [[1, -c, b], [c, 1, -a], [-b, a, 1]];
  const [x, y, z] = [a / t, b / t, c / t], co = Math.cos(t), si = Math.sin(t), v = 1 - co;
  return [[co + x * x * v, x * y * v - z * si, x * z * v + y * si], [y * x * v + z * si, co + y * y * v, y * z * v - x * si], [z * x * v - y * si, z * y * v + x * si, co + z * z * v]];
};
const rotvec = R => {
  const t = Math.acos(Math.max(-1, Math.min(1, (R[0][0] + R[1][1] + R[2][2] - 1) / 2)));
  if (t < 1e-9) return [0, 0, 0];
  const s = 2 * Math.sin(t);
  return [(R[2][1] - R[1][2]) / s * t, (R[0][2] - R[2][0]) / s * t, (R[1][0] - R[0][1]) / s * t];
};
const mul = (A, B) => A.map(r => B[0].map((_, j) => r.reduce((s, v, k) => s + v * B[k][j], 0)));
const T = A => A[0].map((_, j) => A.map(r => r[j]));

// DLT homography: src [x,y] -> dst [u,v]
function homography(src, dst) {
  const A = [];
  src.forEach(([x, y], i) => { const [u, v] = dst[i]; A.push([x, y, 1, 0, 0, 0, -u * x, -u * y]); A.push([0, 0, 0, x, y, 1, -v * x, -v * y]); });
  const b = dst.flatMap(([u, v]) => [u, v]);
  const At = T(A), h = solve(mul(At, A), mul(At, b.map(v => [v])).map(r => r[0]));
  return [[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1]];
}

// ---------- projection ----------
// params: [f, k1, k2, rx, ry, rz, Cx, Cy, Cz, then per non-reference tag: x, y, yaw, (scale if sizes float)]
function project(p, mirror, floatSize) {
  const f = p[0], k1 = p[1], k2 = p[2], R = rodrigues([p[3], p[4], p[5]]), C = [p[6], p[7], p[8]];
  const per = floatSize ? 4 : 3;
  const out = [];
  ids.forEach((id, t) => {
    const [tx, ty, yaw, sc] = t === 0 ? [0, 0, 0, 1] : [p[9 + (t - 1) * per], p[10 + (t - 1) * per], p[11 + (t - 1) * per], floatSize ? p[12 + (t - 1) * per] : 1];
    const half = SIZE / 2 * sc, co = Math.cos(yaw), si = Math.sin(yaw);
    for (const [qx, qy0] of Q) {
      const qy = qy0 * mirror;
      const X = [tx + half * (co * qx - si * qy) - C[0], ty + half * (si * qx + co * qy) - C[1], -C[2]];
      const xc = R[0][0] * X[0] + R[0][1] * X[1] + R[0][2] * X[2];
      const yc = R[1][0] * X[0] + R[1][1] * X[1] + R[1][2] * X[2];
      const zc = R[2][0] * X[0] + R[2][1] * X[1] + R[2][2] * X[2];
      const xn = xc / zc, yn = yc / zc, r2 = xn * xn + yn * yn, d = 1 + k1 * r2 + k2 * r2 * r2;
      out.push([CX + f * xn * d, CY + f * yn * d, zc]);
    }
  });
  return out;
}
const residuals = (p, mirror, floatSize) => {
  const pr = project(p, mirror, floatSize), r = [];
  pr.forEach(([u, v, z], i) => { const o = obs[Math.floor(i / 4)][i % 4]; r.push(z > 0 ? u - o[0] : 1e4, z > 0 ? v - o[1] : 1e4); });
  return r;
};

function lm(p0, mirror, floatSize, fixed = new Set(), iters = 300) {
  let p = [...p0], lam = 1e-3;
  const cost = q => { const r = residuals(q, mirror, floatSize); return r.reduce((s, v) => { const a = Math.abs(v); return s + (a < 2 ? v * v : 4 * a - 4); }, 0); };
  let c = cost(p);
  for (let it = 0; it < iters; it++) {
    const r = residuals(p, mirror, floatSize), n = p.length;
    const w = r.map(v => Math.abs(v) < 2 ? 1 : 2 / Math.abs(v)); // Huber weights
    const J = r.map(() => new Array(n).fill(0));
    for (let j = 0; j < n; j++) {
      if (fixed.has(j)) continue;
      const h = Math.max(1e-7, Math.abs(p[j]) * 1e-6), q = [...p]; q[j] += h;
      const r2 = residuals(q, mirror, floatSize);
      for (let i = 0; i < r.length; i++) J[i][j] = (r2[i] - r[i]) / h;
    }
    const A = Array.from({ length: n }, () => new Array(n).fill(0)), g = new Array(n).fill(0);
    for (let i = 0; i < r.length; i++) for (let a = 0; a < n; a++) { if (!J[i][a]) continue; g[a] += w[i] * J[i][a] * r[i]; for (let b = 0; b < n; b++) A[a][b] += w[i] * J[i][a] * J[i][b]; }
    let improved = false;
    for (let tries = 0; tries < 10; tries++) {
      const Ad = A.map((row, i) => row.map((v, j) => i === j ? v * (1 + lam) + (fixed.has(i) ? 1 : 1e-9) : v));
      const dp = solve(Ad, g.map(v => -v)); if (!dp) { lam *= 10; continue; }
      const q = p.map((v, i) => fixed.has(i) ? v : v + dp[i]), cq = cost(q);
      if (cq < c) { p = q; const rel = (c - cq) / c; c = cq; lam = Math.max(lam / 3, 1e-9); improved = true; if (rel < 1e-10) it = iters; break; }
      lam *= 8;
    }
    if (!improved) break;
  }
  const r = residuals(p, mirror, floatSize);
  return { p, rms: Math.sqrt(r.reduce((s, v) => s + v * v, 0) / r.length), r };
}

// ---------- initialisation from the tag homographies ----------
function init(mirror) {
  // focal length: each tag's homography (tag plane -> centred pixels) gives f^2 from r1 . r2 = 0
  const fs_ = [];
  const H = obs.map(o => homography(Q.map(([x, y]) => [x * SIZE / 2, y * mirror * SIZE / 2]), o.map(([u, v]) => [u - CX, v - CY])));
  for (const h of H) {
    const f2 = -(h[0][0] * h[0][1] + h[1][0] * h[1][1]) / (h[2][0] * h[2][1]);
    if (f2 > 0 && Math.sqrt(f2) > 0.3 * W && Math.sqrt(f2) < 4 * W) fs_.push(Math.sqrt(f2));
  }
  fs_.sort((a, b) => a - b);
  const fGuess = fs_.length ? fs_[Math.floor(fs_.length / 2)] : W;
  const best = [];
  for (const f of [fGuess, 0.6 * W, 0.8 * W, W, 1.3 * W]) {
    // pose from the reference tag
    const h = H[0], Ki = [[1 / f, 0, 0], [0, 1 / f, 0], [0, 0, 1]], M = mul(Ki, h);
    const c1 = [M[0][0], M[1][0], M[2][0]], c2 = [M[0][1], M[1][1], M[2][1]], t = [M[0][2], M[1][2], M[2][2]];
    let l = 1 / Math.hypot(...c1); if (t[2] * l < 0) l = -l;
    let r1 = c1.map(v => v * l), r2 = c2.map(v => v * l);
    const r3 = [r1[1] * r2[2] - r1[2] * r2[1], r1[2] * r2[0] - r1[0] * r2[2], r1[0] * r2[1] - r1[1] * r2[0]];
    // orthonormalise via SVD-free Gram-Schmidt
    const nr = v => { const n = Math.hypot(...v); return v.map(x => x / n); };
    r1 = nr(r1); let r2o = r2.map((v, i) => v - r1[i] * (r1[0] * r2[0] + r1[1] * r2[1] + r1[2] * r2[2])); r2o = nr(r2o);
    const r3o = [r1[1] * r2o[2] - r1[2] * r2o[1], r1[2] * r2o[0] - r1[0] * r2o[2], r1[0] * r2o[1] - r1[1] * r2o[0]];
    const R = [[r1[0], r2o[0], r3o[0]], [r1[1], r2o[1], r3o[1]], [r1[2], r2o[2], r3o[2]]]; // world->camera columns
    const tt = t.map(v => v * l);
    const C = [0, 1, 2].map(i => -(R[0][i] * tt[0] + R[1][i] * tt[1] + R[2][i] * tt[2]));
    if (C[2] <= 0) continue; // camera must be above the floor for this handedness
    // other tags: back-project their corners onto z = 0
    const p = [f, 0, 0, ...rotvec(R), ...C];
    const Rt = T(R);
    for (let t2 = 1; t2 < ids.length; t2++) {
      const pts = obs[t2].map(([u, v]) => {
        const dc = [(u - CX) / f, (v - CY) / f, 1], dw = [0, 1, 2].map(i => Rt[i][0] * dc[0] + Rt[i][1] * dc[1] + Rt[i][2] * dc[2]);
        const s = -C[2] / dw[2]; return [C[0] + s * dw[0], C[1] + s * dw[1]];
      });
      const cx = pts.reduce((a, q) => a + q[0], 0) / 4, cy = pts.reduce((a, q) => a + q[1], 0) / 4;
      // yaw: corner 0 sits at (+1, +mirror) in the tag frame
      const yaw = Math.atan2(pts[0][1] - cy, pts[0][0] - cx) - Math.atan2(mirror, 1);
      p.push(cx, cy, yaw);
    }
    best.push(p);
  }
  return best;
}

let sol = null;
for (const mirror of [1, -1]) {
  for (const p0 of init(mirror)) {
    // stage 1: no distortion; stage 2: k1; stage 3: k1 + k2
    let s = lm(p0, mirror, false, new Set([1, 2]));
    s = lm(s.p, mirror, false, new Set([2]));
    s = lm(s.p, mirror, false);
    if (!sol || s.rms < sol.rms) sol = { ...s, mirror };
  }
}
if (!sol) { console.error("no initial pose found"); process.exit(1); }
const p = sol.p, mirror = sol.mirror;

// ---------- check: let the tag sizes float ----------
const pf = [...p.slice(0, 9)];
for (let t = 1; t < ids.length; t++) pf.push(p[9 + (t - 1) * 3], p[10 + (t - 1) * 3], p[11 + (t - 1) * 3], 1);
const sf = lm(pf, mirror, true);
const sizes = ids.slice(1).map((id, t) => ({ id, size_mm: +(SIZE * 1000 * sf.p[12 + t * 4]).toFixed(1), err_pct: +((sf.p[12 + t * 4] - 1) * 100).toFixed(1) }));

// ---------- outputs ----------
const R = rodrigues([p[3], p[4], p[5]]), C = [p[6], p[7], p[8]], f = p[0];
const axis = [R[2][0], R[2][1], R[2][2]];
const pitch = Math.asin(-axis[2]) * 180 / Math.PI;
const K = [[f, 0, CX], [0, f, CY], [0, 0, 1]];
const t = [0, 1, 2].map(i => -(R[i][0] * C[0] + R[i][1] * C[1] + R[i][2] * C[2]));
const Hp = mul(K, [[R[0][0], R[0][1], t[0]], [R[1][0], R[1][1], t[1]], [R[2][0], R[2][1], t[2]]]);
const inv3 = m => { const [a, b, c] = m[0], [d, e, f2] = m[1], [g, h, i] = m[2]; const A = e * i - f2 * h, B = -(d * i - f2 * g), Cc = d * h - e * g, det = a * A + b * B + c * Cc;
  return [[A / det, -(b * i - c * h) / det, (b * f2 - c * e) / det], [B / det, (a * i - c * g) / det, -(a * f2 - c * d) / det], [Cc / det, -(a * h - b * g) / det, (a * e - b * d) / det]]; };
const norm = m => m.map(r => r.map(v => v / m[2][2]));
const Hi = inv3(Hp);
const perTag = ids.map((id, ti) => { const rr = sol.r.slice(ti * 8, ti * 8 + 8); return { id, rms_px: +Math.sqrt(rr.reduce((s, v) => s + v * v, 0) / 8).toFixed(2) }; });
const tags = ids.map((id, ti) => ti === 0 ? { id, x: 0, y: 0 } : { id, x: +p[9 + (ti - 1) * 3].toFixed(3), y: +p[10 + (ti - 1) * 3].toFixed(3) });
const sizeWorst = Math.max(0, ...sizes.map(z => Math.abs(z.err_pct)));
const reasons = [...(sol.rms > 0.5 ? [`corner RMS ${sol.rms.toFixed(2)} px > 0.5 px`] : []), ...(sizeWorst > 3 ? [`a tag's fitted size is ${sizeWorst.toFixed(1)} % off`] : []), ...(ids.length < 6 ? [`only ${ids.length} tags`] : [])];
const cal = {
  state: reasons.length ? "NEEDS_REVIEW" : "PROPOSED", review_reasons: reasons, method: "fit_floor.js: flat AprilTags, pinhole + radial k1,k2, Levenberg-Marquardt (Huber)",
  image_size: [W, Hh],
  intrinsics: { f_px: +f.toFixed(2), cx: CX, cy: CY, distortion: { model: "radial", k1: +p[1].toFixed(6), k2: +p[2].toFixed(6), source: "fit" } },
  extrinsics: { position_m: C.map(v => +v.toFixed(3)), yaw_deg: +(Math.atan2(axis[1], axis[0]) * 180 / Math.PI).toFixed(3), pitch_down_deg: +pitch.toFixed(3), R_world_to_camera: R.map(r => r.map(v => +v.toFixed(6))) },
  homography_plan_to_image: norm(Hp), homography_image_to_plan: norm(Hi),
  quality: { corner_rms_px: +sol.rms.toFixed(3), tags_in_fit: ids.length, per_tag: perTag, size_check: sizes, size_check_rms_px: +sf.rms.toFixed(3), mirror },
  tags,
};
// floor the camera sees (picture border on the floor, within RANGE m), as GeoJSON like vg360-calib's coverage
const RANGE = 8, KD1 = p[1] * (Math.hypot(W, Hh) / 2 / f) ** 2, KD2 = p[2] * (Math.hypot(W, Hh) / 2 / f) ** 4, RD = Math.hypot(W, Hh) / 2;
const undist = (u, v) => { let x = u, y = v; for (let i = 0; i < 30; i++) { const r2 = ((x - CX) ** 2 + (y - CY) ** 2) / (RD * RD), q = 1 + KD1 * r2 + KD2 * r2 * r2; x = CX + (u - CX) / q; y = CY + (v - CY) / q; } return [x, y]; };
const onFloor = (u, v) => { const [x, y] = undist(u, v), w = Hi[2][0] * x + Hi[2][1] * y + Hi[2][2]; if (w <= 0) return null; const X = (Hi[0][0] * x + Hi[0][1] * y + Hi[0][2]) / w, Y = (Hi[1][0] * x + Hi[1][1] * y + Hi[1][2]) / w; return Math.hypot(X - C[0], Y - C[1]) <= RANGE ? [+X.toFixed(3), +Y.toFixed(3)] : null; };
const border = [];
for (let u = 0; u <= W; u += 64) border.push([u, Hh - 1]);
for (let v = Hh - 1; v >= 0; v -= 32) border.push([W - 1, v]);
for (let u = W - 1; u >= 0; u -= 64) border.push([u, 0]);
for (let v = 0; v < Hh; v += 32) border.push([0, v]);
const ring = border.map(([u, v]) => onFloor(u, v)).filter(Boolean); if (ring.length) ring.push(ring[0]);
const record = {
  object_type: "Camera", id: camId, calibration: cal,
  coverage: { fov_polygon_plan_m: { type: "MultiPolygon", coordinates: ring.length > 3 ? [[ring]] : [] }, max_detection_range_m: RANGE },
};
fs.mkdirSync(outDir, { recursive: true });
const twinFile = path.join(outDir, "twin_cameras.json");
const twin = fs.existsSync(twinFile) ? JSON.parse(fs.readFileSync(twinFile, "utf8")) : {};
if (twin.schema && twin.schema !== "vg360.twin-cameras/v1") throw new Error(`${twinFile}: schema ${twin.schema}`);
const out = { schema: "vg360.twin-cameras/v1", site: twin.site || {}, cameras: { ...(twin.cameras || {}), [camId]: record },
  report: { ...(twin.report || {}), [`fit_floor_${camId}`]: { reference_tag: ids[0], tags: ids, at: new Date().toISOString() } } };
fs.writeFileSync(twinFile, JSON.stringify(out, null, 1));
if (referenceFile) fs.copyFileSync(referenceFile, path.join(outDir, `reference_${camId}.png`));
console.log(`${camId}: ${cal.state}${reasons.length ? " (" + reasons.join("; ") + ")" : ""} -> ${twinFile}`);
console.log(`tags ${ids.join(",")}  corner RMS ${sol.rms.toFixed(2)} px`);
console.log(`camera height ${C[2].toFixed(3)} m, tilt down ${pitch.toFixed(1)} deg, f ${f.toFixed(0)} px, k1 ${p[1].toFixed(3)}, k2 ${p[2].toFixed(3)}`);
console.log("per-tag RMS px:", perTag.map(t => `${t.id}:${t.rms_px}`).join(" "));
console.log("size check (should be 150 mm):", sizes.map(s => `${s.id}:${s.size_mm}`).join(" "));
console.log("tag positions (m):", tags.map(t => `${t.id}(${t.x},${t.y})`).join(" "));
