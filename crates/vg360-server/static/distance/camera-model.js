// Floor geometry of one calibrated camera, in the browser, for the Distances and Floor twin pages.
// Input: one entry of GET /api/distance/cameras (vg360-calib's record: intrinsics, extrinsics, homographies).
//   const cam = cameraModel(entry);
//   cam.imageToFloor(u, v)   picture pixel (calibration size) -> world floor point [x, y] m, or null above the horizon
//   cam.floorToImage(x, y)   world floor point -> picture pixel, or null when out of view
//   cam.fromFrame(u, v, w, h) pixel of a live frame of size w x h -> pixel at calibration size
//   cam.floorDistance(p)     floor distance from the point below the camera
//   cam.lensDistance(p)      straight-line distance from the lens to the floor point
// Lens: radial k1, k2 in vg360-calib's half-diagonal form, distorted = c + (p - c)(1 + kd1 rho^2 + kd2 rho^4).
window.cameraModel = function cameraModel(rec) {
  const [W, H] = rec.image_size, K = rec.intrinsics, X = rec.extrinsics;
  const HI = rec.homography_image_to_plan, HP = rec.homography_plan_to_image, C = X.position_m;
  const RD = Math.hypot(W, H) / 2, d = typeof K.distortion === "object" && K.distortion ? K.distortion : { k1: 0, k2: 0 };
  const KD1 = (d.k1 || 0) * (RD / K.f_px) ** 2, KD2 = (d.k2 || 0) * (RD / K.f_px) ** 4;
  const rho2 = (x, y) => ((x - K.cx) ** 2 + (y - K.cy) ** 2) / (RD * RD);
  const hom = (M, x, y) => { const w = M[2][0] * x + M[2][1] * y + M[2][2]; return [(M[0][0] * x + M[0][1] * y + M[0][2]) / w, (M[1][0] * x + M[1][1] * y + M[1][2]) / w, w]; };
  const undistort = (u, v) => {
    let x = u, y = v;
    for (let i = 0; i < 30; i++) { const r2 = rho2(x, y), s = 1 + KD1 * r2 + KD2 * r2 * r2; x = K.cx + (u - K.cx) / s; y = K.cy + (v - K.cy) / s; }
    return [x, y];
  };
  const distort = (x, y) => { const r2 = rho2(x, y), s = 1 + KD1 * r2 + KD2 * r2 * r2; return [K.cx + (x - K.cx) * s, K.cy + (y - K.cy) * s, r2]; };
  return {
    width: W, height: H, C, heightM: C[2], tiltDeg: X.pitch_down_deg,
    imageToFloor(u, v) { const [x, y] = undistort(u, v), p = hom(HI, x, y); return p[2] > 0 ? [p[0], p[1]] : null; },
    floorToImage(x, y) { const [u, v, w] = hom(HP, x, y); if (w <= 0) return null; const q = distort(u, v); return q[2] > 1.3 ? null : [q[0], q[1]]; },
    // any world point (z up, metres) -> picture pixel through K, R, C and the lens, or null behind / far outside
    project(x, y, z) {
      const R = X.R_world_to_camera, d = [x - C[0], y - C[1], z - C[2]], c = R.map(r => r[0] * d[0] + r[1] * d[1] + r[2] * d[2]);
      if (c[2] < 0.1) return null;
      const q = distort(K.f_px * c[0] / c[2] + K.cx, K.f_px * c[1] / c[2] + K.cy);
      return q[2] > 1.3 ? null : [q[0], q[1]];
    },
    fromFrame: (u, v, fw, fh) => [u * W / fw, v * H / fh],
    toFrame: (u, v, fw, fh) => [u * fw / W, v * fh / H],
    floorDistance: p => Math.hypot(p[0] - C[0], p[1] - C[1]),
    lensDistance: p => Math.hypot(p[0] - C[0], p[1] - C[1], C[2]),
  };
};

// Shared by both pages: a live object (person / forklift) from /api/live/events -> its floor point.
// The engine's deck_m is used when the camera is grounded; otherwise the bottom centre of the box.
window.floorPoint = function floorPoint(cam, o, fw, fh) {
  if (Array.isArray(o.deck_m)) return { p: o.deck_m, how: "engine (deck)" };
  const [x1, , x2, y2] = o.box, q = cam.fromFrame((x1 + x2) / 2, y2, fw, fh), p = cam.imageToFloor(q[0], q[1]);
  return p ? { p, how: "box bottom", rough: y2 >= fh - 3 } : null;
};

// Per-track median of the last n floor points (steadier numbers; tracks gone for ttl ms are dropped).
window.FloorSmoother = class FloorSmoother {
  constructor(n = 5, ttl = 2500) { this.n = n; this.ttl = ttl; this.t = new Map(); }
  add(id, p, now) {
    for (const [k, v] of this.t) if (now - v.seen > this.ttl) this.t.delete(k);
    const v = this.t.get(id) || { xs: [], ys: [] };
    v.xs.push(p[0]); v.ys.push(p[1]); if (v.xs.length > this.n) { v.xs.shift(); v.ys.shift(); }
    v.seen = now; this.t.set(id, v);
    const med = a => { const b = [...a].sort((x, y) => x - y), m = b.length >> 1; return b.length % 2 ? b[m] : (b[m - 1] + b[m]) / 2; };
    return { p: [med(v.xs), med(v.ys)], n: v.xs.length };
  }
};

window.isPerson = o => !o.cls || /person/i.test(o.cls);
