// Remove the live page's overlay (blue distance rings + their labels, yellow two-point measurement) from a
// screenshot of the CAM-1 view.
//  - ring lines and labels: their exact pixels are known from the calibration (/api/setup rings); masked and
//    filled from the surrounding pixels (onion-peel diffusion)
//  - the yellow measurement (a larger patch): copied from a clean camera frame of the same fixed view
// usage: node clean_screenshot.js <screenshot.png> <clean_frame.jpg> <setup.json> <out.png>
//   optional helper for make_floorplan.js when the only good floor view is a screenshot of a page with overlays:
//   setup.json holds the rings that were drawn ({"rings": [{"r", "pts": [[u, v] | null]}]}, frame pixels)
const fs = require("fs"), { execFileSync } = require("child_process");
const [shotFile, frameFile, setupFile, outFile] = process.argv.slice(2);
const W = 1536, H = 835, FW = 2304, FH = 1296;
const raw = (file, w, h, vf) => execFileSync("ffmpeg", ["-v", "error", "-i", file, ...(vf ? ["-vf", vf] : []), "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"], { maxBuffer: 1 << 28 });
const shot = raw(shotFile, W, H);
const full = raw(frameFile, FW, FH);
const setup = JSON.parse(fs.readFileSync(setupFile, "utf8"));

// ---- find the frame -> screenshot mapping (scale, offset) on the sofa/wall area, which did not change
const lum = (b, i) => 0.299 * b[i] + 0.587 * b[i + 1] + 0.114 * b[i + 2];
const fpx = (x, y) => { x = Math.max(0, Math.min(FW - 1, Math.round(x))); y = Math.max(0, Math.min(FH - 1, Math.round(y))); return lum(full, (y * FW + x) * 3); };
let best = null;
for (let sc = 0.645; sc <= 0.665; sc += 0.001) for (let ox = 6; ox <= 16; ox += 0.5) for (let oy = 12; oy <= 22; oy += 0.5) {
  let e = 0, n = 0;
  for (let y = 40; y < 330; y += 6) for (let x = 420; x < 1000; x += 6) { const d = lum(shot, (y * W + x) * 3) - fpx((x - ox) / sc, (y - oy) / sc); e += d * d; n++; }
  if (!best || e / n < best.e) best = { sc, ox, oy, e: e / n };
}
const { sc, ox, oy } = best;
console.log(`mapping: scale ${sc.toFixed(3)}, offset (${ox}, ${oy}), rms ${Math.sqrt(best.e).toFixed(1)}`);
const toShot = ([x, y]) => [x * sc + ox, y * sc + oy];

// ---- masks
const ringMask = new Uint8Array(W * H), patchMask = new Uint8Array(W * H);
const dot = (m, cx, cy, r) => { for (let y = Math.floor(cy - r); y <= cy + r; y++) for (let x = Math.floor(cx - r); x <= cx + r; x++) if (x >= 0 && y >= 0 && x < W && y < H && (x - cx) ** 2 + (y - cy) ** 2 <= r * r) m[y * W + x] = 1; };
const box = (m, x0, y0, x1, y1) => { for (let y = Math.max(0, y0); y <= Math.min(H - 1, y1); y++) for (let x = Math.max(0, x0); x <= Math.min(W - 1, x1); x++) m[y * W + x] = 1; };
const s = FW / 1152; // the page's line-width unit, in frame pixels
for (const ring of setup.rings) {
  let prev = null, lab = null;
  for (const p of ring.pts) {
    if (!p || p[0] < -50 || p[1] < -50 || p[0] > FW + 50 || p[1] > FH + 50) { prev = null; continue; }
    const q = toShot(p);
    if (prev) { const n = Math.ceil(Math.hypot(q[0] - prev[0], q[1] - prev[1])); for (let k = 0; k <= n; k++) dot(ringMask, prev[0] + (q[0] - prev[0]) * k / n, prev[1] + (q[1] - prev[1]) * k / n, 3.2); }
    prev = q;
    if (p[0] > 0 && p[0] < FW && p[1] > 0 && p[1] < FH && (!lab || p[0] < lab[0])) lab = p;
  }
  if (lab) { const [lx, ly] = toShot([lab[0] + 6 * s, lab[1] - 6 * s]); box(ringMask, Math.floor(lx - 3), Math.floor(ly - 15 * s * sc - 3), Math.ceil(lx + 40 * s * sc), Math.ceil(ly + 5)); }
}
// the yellow two-point measurement: every strongly yellow pixel plus the dark label box, grown by a margin
let yb = [W, H, 0, 0];
for (let y = 400; y < 600; y++) for (let x = 600; x < 1000; x++) { const i = (y * W + x) * 3; if (shot[i] > 190 && shot[i + 1] > 160 && shot[i + 2] < 90) { yb = [Math.min(yb[0], x), Math.min(yb[1], y), Math.max(yb[2], x), Math.max(yb[3], y)]; } }
if (yb[2] > yb[0]) { box(patchMask, yb[0] - 8, yb[1] - 14, yb[2] + 8, yb[3] + 8); console.log("yellow measurement box", yb); }

// ---- fill: patch from the clean frame, then diffuse the ring lines
const out = Buffer.from(shot);
for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) if (patchMask[y * W + x]) {
  const fx = (x - ox) / sc, fy = (y - oy) / sc, x0 = Math.floor(fx), y0 = Math.floor(fy), dx = fx - x0, dy = fy - y0;
  if (x0 < 0 || y0 < 0 || x0 >= FW - 1 || y0 >= FH - 1) continue;
  for (let c = 0; c < 3; c++) { const g = (xx, yy) => full[(yy * FW + xx) * 3 + c]; out[(y * W + x) * 3 + c] = g(x0, y0) * (1 - dx) * (1 - dy) + g(x0 + 1, y0) * dx * (1 - dy) + g(x0, y0 + 1) * (1 - dx) * dy + g(x0 + 1, y0 + 1) * dx * dy; }
  ringMask[y * W + x] = 0;
}
// match the patch's brightness to the screenshot around it (the page shows a re-encoded frame)
{
  let a = [0, 0, 0], b = [0, 0, 0], n = 0;
  for (let y = yb[1] - 30; y <= yb[3] + 30; y++) for (let x = yb[0] - 30; x <= yb[2] + 30; x++) {
    if (x < 0 || y < 0 || x >= W || y >= H || patchMask[y * W + x] || ringMask[y * W + x]) continue;
    const fx = Math.round((x - ox) / sc), fy = Math.round((y - oy) / sc), i = (y * W + x) * 3, j = (fy * FW + fx) * 3;
    for (let c = 0; c < 3; c++) { a[c] += shot[i + c]; b[c] += full[j + c]; } n++;
  }
  const gain = a.map((v, c) => (n && b[c] ? v / b[c] : 1));
  for (let k = 0; k < W * H; k++) if (patchMask[k]) for (let c = 0; c < 3; c++) out[k * 3 + c] = Math.max(0, Math.min(255, out[k * 3 + c] * gain[c]));
  console.log("patch colour gain", gain.map(g => g.toFixed(3)).join(" "));
}
let todo = []; for (let k = 0; k < W * H; k++) if (ringMask[k]) todo.push(k);
const known = new Uint8Array(W * H); for (let k = 0; k < W * H; k++) known[k] = ringMask[k] ? 0 : 1;
while (todo.length) {
  const next = [], fill = [];
  for (const k of todo) {
    const x = k % W, y = (k / W) | 0; let r = 0, g = 0, bl = 0, w = 0;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
      const xx = x + dx, yy = y + dy; if (!dx && !dy || xx < 0 || yy < 0 || xx >= W || yy >= H) continue;
      const kk = yy * W + xx; if (!known[kk]) continue; const ww = dx && dy ? 0.7 : 1, i = kk * 3;
      r += out[i] * ww; g += out[i + 1] * ww; bl += out[i + 2] * ww; w += ww;
    }
    if (w >= 1.5) fill.push([k, r / w, g / w, bl / w]); else next.push(k);
  }
  if (!fill.length) break;
  for (const [k, r, g, bl] of fill) { out[k * 3] = r; out[k * 3 + 1] = g; out[k * 3 + 2] = bl; known[k] = 1; }
  todo = next;
}
execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", `${W}x${H}`, "-i", "pipe:0", outFile], { input: out });
console.log("wrote", outFile);
