//! Stitched panoramas (180° × 90° multisensor cameras) as a set of flat virtual cameras.
//!
//! A panorama pixel is an angle, not a point on a plane: straight deck edges come out curved, LSD / LINEA
//! breaks them into short pieces whose vanishing points are wrong, and the plane homography of Zhang and
//! IPPE does not hold. Rendering a few pinhole views from the panorama restores all of that. Each view's
//! focal length and principal point are chosen, not estimated, and all views share one centre, so the
//! whole panorama has a single unknown pose ([`Rig`], 6 numbers) however many views it is cut into.
//!
//! Conventions, as in [`crate::geom`]: camera axes x right, y down, z forward; an integer pixel index is
//! the pixel's centre; a view's principal point is (w/2, h/2). The panorama frame has z through the image
//! centre. `View::r` maps panorama-frame directions to view-frame ones; a [`Rig`] maps world to panorama:
//! `X_pano = R (X_world − C)`, `X_view = R_view X_pano`.
//!
//! The projection the camera's firmware writes is an ASSUMPTION until [`check_model`] (or
//! [`straightness`] on hand-picked points of a long straight edge) has confirmed it on a real frame. Any
//! digital pan / tilt / roll / zoom on the camera changes the mapping: lock them before calibrating.
//! Stitching parallax (near objects doubled or cut at a seam) is in the pixels and cannot be undone here.
use crate::geom::{r_from_ypr, rot_from_rotvec, rotvec_from_rot, ypr_from_r, Cam, M3, V2, V3};
use crate::tags::{ippe_square, tag_corners_world, tag_world_axes, TagMeta, TagPose};
use crate::{lens, lm};
use std::collections::BTreeMap;

/// How panorama rows map to elevation. Columns are proportional to azimuth in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    /// rows proportional to the elevation angle
    Equirect,
    /// rows proportional to tan(elevation)
    Cylindrical,
}

impl Projection {
    pub const ALL: [Projection; 2] = [Projection::Equirect, Projection::Cylindrical];
    pub fn as_str(&self) -> &'static str {
        match self {
            Projection::Equirect => "equirect",
            Projection::Cylindrical => "cylindrical",
        }
    }
    pub fn parse(s: &str) -> Result<Projection, String> {
        Projection::ALL.into_iter().find(|p| p.as_str() == s).ok_or_else(|| format!("projection {s}: equirect or cylindrical"))
    }
}

/// A panorama's size, field of view (degrees) and projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pano {
    pub w: usize,
    pub h: usize,
    pub hfov_deg: f64,
    pub vfov_deg: f64,
    pub proj: Projection,
}

impl Pano {
    pub fn new(w: usize, h: usize, hfov_deg: f64, vfov_deg: f64, proj: Projection) -> Result<Pano, String> {
        if w < 2 || h < 2 {
            return Err(format!("panorama {w}x{h}: too small"));
        }
        if !(hfov_deg > 0.0 && hfov_deg <= 360.0 && vfov_deg > 0.0 && vfov_deg < 180.0) {
            return Err(format!("panorama field of view {hfov_deg}° x {vfov_deg}°: need 0 < h <= 360, 0 < v < 180"));
        }
        Ok(Pano { w, h, hfov_deg, vfov_deg, proj })
    }

    /// Horizontal pixels per radian: the focal length of a view that keeps the panorama's centre detail.
    pub fn px_per_rad(&self) -> f64 {
        self.w as f64 / self.hfov_deg.to_radians()
    }

    /// Unit direction of a panorama pixel (panorama frame).
    pub fn ray(&self, p: &V2) -> V3 {
        let az = ((p[0] + 0.5) / self.w as f64 - 0.5) * self.hfov_deg.to_radians();
        let t = (p[1] + 0.5) / self.h as f64 - 0.5;
        let el = match self.proj {
            Projection::Equirect => t * self.vfov_deg.to_radians(),
            Projection::Cylindrical => (2.0 * t * (self.vfov_deg.to_radians() / 2.0).tan()).atan(),
        };
        V3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos())
    }

    /// Panorama pixel of a direction (any length), also outside the image; None for the zero vector.
    pub fn pixel(&self, d: &V3) -> Option<V2> {
        let n = d.norm();
        if !(n.is_finite() && n > 0.0) {
            return None;
        }
        let (az, el) = (d[0].atan2(d[2]), (d[1] / n).clamp(-1.0, 1.0).asin());
        let t = match self.proj {
            Projection::Equirect => el / self.vfov_deg.to_radians(),
            Projection::Cylindrical => el.tan() / (2.0 * (self.vfov_deg.to_radians() / 2.0).tan()),
        };
        Some(V2::new((az / self.hfov_deg.to_radians() + 0.5) * self.w as f64 - 0.5, (t + 0.5) * self.h as f64 - 0.5))
    }

    /// Inside the image, the outer half pixel included.
    pub fn contains(&self, p: &V2) -> bool {
        p[0] >= -0.5 && p[1] >= -0.5 && p[0] <= self.w as f64 - 0.5 && p[1] <= self.h as f64 - 0.5
    }
}

/// A virtual pinhole camera looking out of the panorama's centre.
#[derive(Clone, Debug)]
pub struct View {
    pub name: String,
    pub f: f64,
    pub size: (u32, u32),
    /// panorama frame → view frame
    pub r: M3,
}

impl View {
    /// `yaw_deg` > 0 turns right, `pitch_deg` > 0 looks down.
    pub fn new(name: &str, yaw_deg: f64, pitch_deg: f64, f: f64, size: (u32, u32)) -> View {
        let (y, p) = (yaw_deg.to_radians(), pitch_deg.to_radians());
        let fwd = V3::new(p.cos() * y.sin(), p.sin(), p.cos() * y.cos());
        let right = V3::new(y.cos(), 0.0, -y.sin());
        let down = fwd.cross(&right);
        View { name: name.into(), f, size, r: M3::from_rows(&[right.transpose(), down.transpose(), fwd.transpose()]) }
    }

    /// Unit panorama-frame direction of a view pixel.
    pub fn ray(&self, p: &V2) -> V3 {
        let (cx, cy) = (self.size.0 as f64 / 2.0, self.size.1 as f64 / 2.0);
        (self.r.transpose() * V3::new((p[0] - cx) / self.f, (p[1] - cy) / self.f, 1.0)).normalize()
    }

    /// View pixel of a panorama-frame direction; None behind the view.
    pub fn pixel(&self, d: &V3) -> Option<V2> {
        let q = self.r * d;
        (q[2] > 1e-9 * d.norm())
            .then(|| V2::new(self.f * q[0] / q[2] + self.size.0 as f64 / 2.0, self.f * q[1] / q[2] + self.size.1 as f64 / 2.0))
    }

    /// The great-circle plane of a detected segment `[x1, y1, x2, y2]`: unit normal in the panorama frame.
    /// Images of one 3D line in different views share this normal (up to sign), and the direction common
    /// to parallel 3D lines is orthogonal to all of theirs, so segments of every view can be pooled.
    pub fn segment_normal(&self, s: &[f64; 4]) -> V3 {
        self.ray(&V2::new(s[0], s[1])).cross(&self.ray(&V2::new(s[2], s[3]))).normalize()
    }

    /// Panorama box `[x1, y1, x2, y2]` that encloses a view box (its edges are curves in the panorama).
    pub fn box_to_pano(&self, b: &[f64; 4], pano: &Pano) -> [f64; 4] {
        let mut o = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        const N: usize = 16;
        for i in 0..=N {
            let t = i as f64 / N as f64;
            let (x, y) = (b[0] + t * (b[2] - b[0]), b[1] + t * (b[3] - b[1]));
            for p in [V2::new(x, b[1]), V2::new(x, b[3]), V2::new(b[0], y), V2::new(b[2], y)] {
                if let Some(q) = pano.pixel(&self.ray(&p)) {
                    o = [o[0].min(q[0]), o[1].min(q[1]), o[2].max(q[0]), o[3].max(q[1])];
                }
            }
        }
        let (mx, my) = (pano.w as f64 - 1.0, pano.h as f64 - 1.0);
        [o[0].clamp(0.0, mx), o[1].clamp(0.0, my), o[2].clamp(0.0, mx), o[3].clamp(0.0, my)]
    }
}

/// `cols` views per row, evenly spread so that the outer edges of the row reach the panorama's sides, one
/// row per entry of `pitches_deg`. `fov_deg` is (horizontal, vertical); `f` defaults to the panorama's
/// own resolution. Refuses a layout with gaps between columns (`proofs/Pano.lean`, `ring_covers`).
pub fn layout(pano: &Pano, cols: usize, fov_deg: (f64, f64), pitches_deg: &[f64], f: Option<f64>) -> Result<Vec<View>, String> {
    let (fh, fv) = fov_deg;
    if cols == 0 || pitches_deg.is_empty() {
        return Err("layout: at least one column and one row".into());
    }
    if !(fh > 0.0 && fh <= 120.0 && fv > 0.0 && fv <= 120.0) {
        return Err(format!("layout: view {fh}° x {fv}°: 0 < fov <= 120 (a flat view stretches without bound towards 180°)"));
    }
    let step = if cols > 1 { (pano.hfov_deg - fh) / (cols - 1) as f64 } else { 0.0 };
    if step > fh || (cols == 1 && fh < pano.hfov_deg) {
        return Err(format!("layout: {cols} views of {fh}° leave gaps in {}°", pano.hfov_deg));
    }
    let f = f.unwrap_or_else(|| pano.px_per_rad());
    if !(f.is_finite() && f > 0.0) {
        return Err(format!("layout: focal length {f}"));
    }
    let side = |a: f64| 2 * (f * (a.to_radians() / 2.0).tan()).round().max(1.0) as u32;
    let mut v = vec![];
    for &p in pitches_deg {
        for c in 0..cols {
            let yaw = if cols > 1 { -(pano.hfov_deg - fh) / 2.0 + c as f64 * step } else { 0.0 };
            v.push(View::new(&format!("v{}", v.len()), yaw, p, f, (side(fh), side(fv))));
        }
    }
    Ok(v)
}

/// Share of panorama pixels (sampled every 8th) seen by at least one view, and by at least two.
pub fn coverage(pano: &Pano, views: &[View]) -> (f64, f64) {
    let (mut n, mut one, mut two) = (0usize, 0usize, 0usize);
    for y in (0..pano.h).step_by(8) {
        for x in (0..pano.w).step_by(8) {
            let d = pano.ray(&V2::new(x as f64, y as f64));
            let k = views
                .iter()
                .filter(|v| {
                    v.pixel(&d).is_some_and(|q| q[0] >= 0.0 && q[1] >= 0.0 && q[0] < v.size.0 as f64 && q[1] < v.size.1 as f64)
                })
                .count();
            n += 1;
            one += (k >= 1) as usize;
            two += (k >= 2) as usize;
        }
    }
    (one as f64 / n as f64, two as f64 / n as f64)
}

/// A pose whose tag corners miss by more than this is not to be used: wrong field of view or projection, a
/// tag in the wrong place, or the camera's digital pan / tilt / roll / zoom not at the calibrated setting.
pub const MAX_RIG_RMS_PX: f64 = 2.0;

const OUTSIDE: u32 = u32::MAX;

/// Lookup table view pixel → panorama, built once per view and reused for every frame (8 bytes per pixel).
/// The four neighbours of an entry are `i, i+1, i+w, i+w+1`, always inside the panorama
/// (`proofs/Pano.lean`, `neighbours_in_range`).
pub struct Remap {
    pub w: usize,
    pub h: usize,
    src: (usize, usize),
    lut: Vec<(u32, u16, u16)>,
}

impl Remap {
    pub fn new(pano: &Pano, view: &View) -> Remap {
        assert!(pano.w >= 2 && pano.h >= 2 && pano.w * pano.h < OUTSIDE as usize, "panorama size");
        let (w, h) = (view.size.0 as usize, view.size.1 as usize);
        let mut lut = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let p = pano.pixel(&view.ray(&V2::new(x as f64, y as f64))).filter(|p| pano.contains(p));
                lut.push(match p {
                    None => (OUTSIDE, 0, 0),
                    Some(p) => {
                        let (u, v) = (p[0].clamp(0.0, pano.w as f64 - 1.0), p[1].clamp(0.0, pano.h as f64 - 1.0));
                        let (x0, y0) = ((u as usize).min(pano.w - 2), (v as usize).min(pano.h - 2));
                        let q = |t: f64| (t * 256.0).round() as u16; // 0..=256
                        ((y0 * pano.w + x0) as u32, q(u - x0 as f64), q(v - y0 as f64))
                    }
                });
            }
        }
        Remap { w, h, src: (pano.w, pano.h), lut }
    }

    /// Bilinear view of a gray panorama frame (live path). Pixels outside the panorama are 0.
    pub fn apply(&self, gray: &[u8], out: &mut [u8]) {
        assert_eq!(gray.len(), self.src.0 * self.src.1, "panorama frame size");
        assert_eq!(out.len(), self.lut.len(), "view buffer size");
        let w = self.src.0;
        for (o, &(i, fx, fy)) in out.iter_mut().zip(&self.lut) {
            if i == OUTSIDE {
                *o = 0;
                continue;
            }
            let i = i as usize;
            let (fx, fy) = (fx as u32, fy as u32);
            let top = gray[i] as u32 * (256 - fx) + gray[i + 1] as u32 * fx;
            let bot = gray[i + w] as u32 * (256 - fx) + gray[i + w + 1] as u32 * fx;
            *o = ((top * (256 - fy) + bot * fy + 32768) >> 16) as u8;
        }
    }

    /// Share of the view that has panorama behind it.
    pub fn valid_share(&self) -> f64 {
        self.lut.iter().filter(|e| e.0 != OUTSIDE).count() as f64 / self.lut.len().max(1) as f64
    }
}

/// Catmull-Rom view of a gray panorama: sharper than [`Remap`], for calibration stills.
pub fn render(pano: &Pano, view: &View, gray: &[u8]) -> Vec<u8> {
    assert_eq!(gray.len(), pano.w * pano.h, "panorama frame size");
    let cw = |t: f64| {
        [
            ((-0.5 * t + 1.0) * t - 0.5) * t,
            (1.5 * t - 2.5) * t * t + 1.0,
            ((-1.5 * t + 2.0) * t + 0.5) * t,
            (0.5 * t - 0.5) * t * t,
        ]
    };
    let (w, h) = (view.size.0 as usize, view.size.1 as usize);
    let mut out = vec![0u8; w * h];
    for (i, o) in out.iter_mut().enumerate() {
        let Some(p) = pano.pixel(&view.ray(&V2::new((i % w) as f64, (i / w) as f64))).filter(|p| pano.contains(p)) else {
            continue;
        };
        let (x0, y0) = (p[0].floor(), p[1].floor());
        let (wx, wy) = (cw(p[0] - x0), cw(p[1] - y0));
        let mut acc = 0.0;
        for (j, wj) in wy.iter().enumerate() {
            let yy = (y0 as i64 + j as i64 - 1).clamp(0, pano.h as i64 - 1) as usize;
            for (k, wk) in wx.iter().enumerate() {
                let xx = (x0 as i64 + k as i64 - 1).clamp(0, pano.w as i64 - 1) as usize;
                acc += wj * wk * gray[yy * pano.w + xx] as f64;
            }
        }
        *o = (acc + 0.5).clamp(0.0, 255.0) as u8;
    }
    out
}

// ---- is the assumed projection right? ------------------------------------------------------------------

/// How straight a chain of panorama pixels is under `pano`'s projection.
#[derive(Clone, Copy, Debug)]
pub struct Straightness {
    /// deviation from the best 3D line, in pixels at the panorama's resolution
    pub rms_px: f64,
    pub max_px: f64,
    /// angle between the chain's end points
    pub arc_deg: f64,
}

/// A straight 3D edge and the camera centre span a plane, so the rays of its pixels are coplanar exactly
/// when the projection is right. Fits that plane; needs no virtual view. None below 3 points.
pub fn straightness(pano: &Pano, pts: &[[f64; 2]]) -> Option<Straightness> {
    if pts.len() < 3 {
        return None;
    }
    let rays: Vec<V3> = pts.iter().map(|p| pano.ray(&V2::new(p[0], p[1]))).collect();
    let m = rays.iter().fold(M3::zeros(), |a, d| a + d * d.transpose());
    let e = m.symmetric_eigen();
    let n = e.eigenvectors.column(e.eigenvalues.imin()).into_owned();
    let dev: Vec<f64> = rays.iter().map(|d| d.dot(&n).clamp(-1.0, 1.0).asin().abs() * pano.px_per_rad()).collect();
    Some(Straightness {
        rms_px: (dev.iter().map(|d| d * d).sum::<f64>() / dev.len() as f64).sqrt(),
        max_px: dev.iter().fold(0.0, |a, b| a.max(*b)),
        arc_deg: rays[0].dot(&rays[rays.len() - 1]).clamp(-1.0, 1.0).acos().to_degrees(),
    })
}

/// Edges shorter than this look straight under any projection and say nothing about it.
pub const MIN_ARC_DEG: f64 = 12.0;
/// A projection is accepted when its median edge deviation is at most this many pixels …
pub const MAX_RMS_PX: f64 = 1.5;
/// … and every other candidate's is at least this factor larger …
pub const MIN_RATIO: f64 = 1.35;
/// … the claimed vertical field of view of an equirect panorama is within this factor of the best one …
pub const VFOV_SLACK: f64 = 1.1;
/// … on at least this many edges.
pub const MIN_EDGES: usize = 5;

#[derive(Clone, Debug)]
pub struct ModelCheck {
    /// median edge deviation (px, weighted by arc length) per projection
    pub rms_px: Vec<(Projection, f64)>,
    pub edges: usize,
    /// None: not enough long straight edges, no projection fits, or two fit equally well
    pub accepted: Option<Projection>,
}

/// Compare the candidate projections on the long edges of a panorama (its temporal median, so people are
/// gone). The median tolerates some genuinely curved edges (pipe bends, cables). `None` in `accepted` means
/// do not calibrate with a guessed projection: pick points on a known straight edge ([`straightness`]).
///
/// What this can NOT see: a wrong VERTICAL field of view of a cylindrical panorama. A line's image obeys
/// `a sin(az) + b tan(el) + c cos(az) = 0`, so stretching the rows only changes `b` and every line stays a
/// line. Surveyed tags do see it (reprojection error of [`solve_rig`], [`MAX_RIG_RMS_PX`]).
pub fn check_model(gray: &[u8], w: usize, h: usize, hfov_deg: f64, vfov_deg: f64) -> Result<ModelCheck, String> {
    Pano::new(w, h, hfov_deg, vfov_deg, Projection::Equirect)?;
    if gray.len() != w * h || w < 16 || h < 16 {
        return Err(format!("panorama {w}x{h}: {} bytes", gray.len()));
    }
    let mut chains = link_chains(&lens::edge_chains(gray, w, h));
    chains.retain(|c| is_smooth(c));
    Ok(judge(&chains, w, h, hfov_deg, vfov_deg))
}

/// One edge, not two joined by mistake in a dense pattern: a degree-5 curve over the chain's principal axis
/// fits it to within 0.8 px rms. Any straight 3D edge passes under any projection, and so do real bends.
fn is_smooth(c: &[[f64; 2]]) -> bool {
    use nalgebra::{Matrix2, Matrix6, Vector6};
    let n = c.len() as f64;
    let m = c.iter().fold(V2::zeros(), |a, p| a + V2::new(p[0], p[1])) / n;
    let cov = c.iter().map(|p| V2::new(p[0], p[1]) - m).fold(Matrix2::zeros(), |a, d| a + d * d.transpose());
    let e = cov.symmetric_eigen();
    let ax = e.eigenvectors.column(e.eigenvalues.imax()).into_owned();
    let q: Vec<(f64, f64)> =
        c.iter().map(|p| V2::new(p[0], p[1]) - m).map(|d| (d.dot(&ax), d[1] * ax[0] - d[0] * ax[1])).collect();
    let half = q.iter().fold(1.0f64, |a, p| a.max(p.0.abs()));
    let row = |t: f64| Vector6::from_fn(|i, _| (t / half).powi(i as i32));
    let (mut a, mut b) = (Matrix6::zeros(), Vector6::zeros());
    for (t, y) in &q {
        let v = row(*t);
        a += v * v.transpose();
        b += v * *y;
    }
    let Some(x) = a.lu().solve(&b) else { return false };
    (q.iter().map(|(t, y)| (row(*t).dot(&x) - y).powi(2)).sum::<f64>() / n).sqrt() <= 0.8
}

/// Join edge pieces interrupted by crossings: two ends are linked when each is the other's best
/// continuation (gap at most [`LINK_GAP_PX`], tangents within ~6°, less than 1 px + 2 % of the gap off
/// the extrapolated tangent). Uses the panorama's pixels only, so it favours no projection.
fn link_chains(chains: &[Vec<[f64; 2]>]) -> Vec<Vec<[f64; 2]>> {
    // end 2i: start of chain i, end 2i + 1: its last point; tangents point outwards
    let mut ends: Vec<(V2, V2)> = vec![];
    for c in chains {
        let n = c.len();
        let m = (n / 3).clamp(2, 24).min(n);
        let mean = |r: &[[f64; 2]]| r.iter().fold(V2::zeros(), |a, p| a + V2::new(p[0], p[1])) / r.len() as f64;
        for part in [c[..m].iter().rev().copied().collect::<Vec<_>>(), c[n - m..].to_vec()] {
            let (a, b) = (mean(&part[..m / 2]), mean(&part[m - m / 2..]));
            let t = (b - a).try_normalize(1e-9).unwrap_or_else(V2::x);
            // the end point, denoised onto the fitted tangent
            let last = V2::new(part[m - 1][0], part[m - 1][1]);
            ends.push((b + t * (last - b).dot(&t), t));
        }
    }
    let cell = |p: &V2| ((p[0] / LINK_GAP_PX).floor() as i64, (p[1] / LINK_GAP_PX).floor() as i64);
    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, e) in ends.iter().enumerate() {
        grid.entry(cell(&e.0)).or_default().push(i);
    }
    let best = |i: usize| -> Option<usize> {
        let (p, t) = ends[i];
        let (cx, cy) = cell(&p);
        let mut b: Option<(f64, usize)> = None;
        for j in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (cx + dx, cy + dy))).filter_map(|k| grid.get(&k)).flatten() {
            let (q, u) = ends[*j];
            let (d, gap) = (q - p, (q - p).norm());
            if j / 2 == i / 2 || gap > LINK_GAP_PX || t.dot(&u) > -0.995 || d.dot(&t) < -3.0 {
                continue;
            }
            let side = (d[0] * t[1] - d[1] * t[0]).abs().max((d[0] * u[1] - d[1] * u[0]).abs());
            let score = side + 0.05 * gap;
            if side <= 1.0 + 0.02 * gap && b.is_none_or(|b| score < b.0) {
                b = Some((score, *j));
            }
        }
        b.map(|b| b.1)
    };
    let to: Vec<Option<usize>> = (0..ends.len()).map(best).collect();
    let link = |i: usize| to[i].filter(|&j| to[j] == Some(i));
    let mut used = vec![false; chains.len()];
    let mut out = vec![];
    // open ends first; what is left after them are closed loops, entered anywhere
    let order = (0..ends.len()).filter(|&i| link(i).is_none()).chain(0..ends.len()).collect::<Vec<_>>();
    for mut i in order {
        let mut path = vec![];
        while !used[i / 2] {
            used[i / 2] = true;
            let c = &chains[i / 2];
            if i % 2 == 0 {
                path.extend(c.iter().copied());
            } else {
                path.extend(c.iter().rev().copied());
            }
            match link(i ^ 1) {
                Some(j) => i = j,
                None => break,
            }
        }
        if !path.is_empty() {
            out.push(path);
        }
    }
    out
}

/// Longest interruption of an edge that is bridged.
const LINK_GAP_PX: f64 = 40.0;

fn judge(chains: &[Vec<[f64; 2]>], w: usize, h: usize, hfov_deg: f64, vfov_deg: f64) -> ModelCheck {
    // the claimed optics under both projections, then equirect with other vertical fields of view: near
    // the horizon tan(el) ≈ el, so an equirect panorama of the wrong vfov can pass for a cylindrical one
    let mut cand: Vec<Pano> = Projection::ALL.iter().map(|&proj| Pano { w, h, hfov_deg, vfov_deg, proj }).collect();
    cand.extend((10..=28).map(|k| Pano { w, h, hfov_deg, vfov_deg: 5.0 * k as f64, proj: Projection::Equirect }));
    // vertical edges are straight under every candidate: they carry no evidence, so an edge counts only
    // if the two projections disagree on its shape by more than the edge noise
    // Edges bent under every candidate stay in: dropping them would hide wrong optics.
    let mut kept: Vec<(f64, Vec<f64>)> = vec![];
    for c in chains {
        let pts: Vec<[f64; 2]> = c.iter().step_by((c.len() / 200).max(1)).copied().collect();
        let s: Vec<Straightness> = cand.iter().filter_map(|p| straightness(p, &pts)).collect();
        if s.len() == cand.len() && s[0].arc_deg >= MIN_ARC_DEG && s[0].rms_px.max(s[1].rms_px) > 1.0 {
            kept.push((s[0].arc_deg, s.iter().map(|s| s.rms_px).collect()));
        }
    }
    let ws: Vec<f64> = kept.iter().map(|k| k.0).collect();
    let med = |i: usize| {
        let xs: Vec<f64> = kept.iter().map(|k| k.1[i]).collect();
        if xs.is_empty() {
            f64::NAN
        } else {
            crate::geom::weighted_median(&xs, &ws)
        }
    };
    let m: Vec<f64> = (0..cand.len()).map(med).collect();
    let other_vfov = m[2..].iter().fold(f64::INFINITY, |a, b| a.min(*b));
    let (eq, cy) = (m[0], m[1]);
    let accepted = if kept.len() < MIN_EDGES {
        None
    } else if eq <= MAX_RMS_PX && cy >= MIN_RATIO * eq && eq <= VFOV_SLACK * other_vfov {
        Some(Projection::Equirect)
    } else if cy <= MAX_RMS_PX && eq.min(other_vfov) >= MIN_RATIO * cy {
        Some(Projection::Cylindrical)
    } else {
        None
    };
    ModelCheck { rms_px: vec![(Projection::Equirect, eq), (Projection::Cylindrical, cy)], edges: kept.len(), accepted }
}

// ---- one pose for the whole panorama -------------------------------------------------------------------

/// Pose of the panorama: world → panorama rotation and the centre in world metres.
#[derive(Clone, Debug)]
pub struct Rig {
    pub r: M3,
    pub c: V3,
}

impl Rig {
    /// The virtual view as an ordinary calibrated camera (deck grounding, overlays, `to_runtime`).
    pub fn cam(&self, v: &View) -> Cam {
        Cam { f: v.f, r: v.r * self.r, c: self.c, size: v.size }
    }
    /// yaw (CCW from plan +x), down-tilt, roll of the panorama's centre direction, degrees.
    pub fn ypr_deg(&self) -> [f64; 3] {
        let (y, p, r) = ypr_from_r(&self.r);
        [y.to_degrees(), p.to_degrees(), r.to_degrees()]
    }
    pub fn from_ypr_deg(yaw: f64, pitch: f64, roll: f64, c: V3) -> Rig {
        Rig { r: r_from_ypr(yaw.to_radians(), pitch.to_radians(), roll.to_radians()), c }
    }
}

#[derive(Clone, Debug)]
pub struct RigFit {
    pub rig: Rig,
    /// reprojection error over the corners of the tags used, pixels at the views' focal length
    pub rms_px: f64,
    /// per tag, over every view that sees it, the rejected ones included
    pub tag_rms_px: BTreeMap<u32, f64>,
    /// tags that disagree with the consensus of the others and were left out of the pose
    pub rejected: Vec<u32>,
}

impl RigFit {
    /// Refuses a pose whose tags miss by more than [`MAX_RIG_RMS_PX`] or disagree among themselves.
    pub fn check(&self) -> Result<(), String> {
        let why = if self.rms_px.is_nan() || self.rms_px > MAX_RIG_RMS_PX {
            format!("tags miss by {:.1} px (limit {MAX_RIG_RMS_PX})", self.rms_px)
        } else if self.rejected.len() * 4 > self.tag_rms_px.len() {
            format!("{} of {} tags disagree with the rest", self.rejected.len(), self.tag_rms_px.len())
        } else {
            return Ok(());
        };
        Err(format!(
            "{why}: check the panorama's field of view and projection, the camera's digital pan/tilt/roll/zoom and the surveyed tags; px per tag {:.1?}",
            self.tag_rms_px
        ))
    }
}

/// The one pose of the panorama from surveyed AprilTags seen in any of its views. IPPE on every sighting
/// proposes a pose and the one with the smallest MEDIAN tag error wins, so a mis-surveyed tag cannot pull
/// the start; the best tags (just over half, all of them below 4) are fitted, tags far off that fit are
/// rejected (reported, never silently), and the rest refine the 6 pose numbers. Call [`RigFit::check`]
/// before using the result.
/// `obs[i]` are the tags [`crate::tags::detect_tags`] finds in `views[i]`; tags without a pose are ignored.
pub fn solve_rig(
    views: &[View],
    obs: &[BTreeMap<u32, [V2; 4]>],
    meta: &BTreeMap<u32, TagMeta>,
    poses: &BTreeMap<u32, TagPose>,
) -> Result<RigFit, String> {
    if views.len() != obs.len() {
        return Err(format!("{} views, {} observation sets", views.len(), obs.len()));
    }
    let mut rows: Vec<(u32, V3, V3, f64)> = vec![]; // tag, observed ray, world corner, focal length
    let mut starts: Vec<Rig> = vec![];
    for (v, o) in views.iter().zip(obs) {
        let k = crate::geom::k_matrix(v.f, v.size.0 as f64, v.size.1 as f64);
        for (id, q) in o {
            let (Some(m), Some(p)) = (meta.get(id), poses.get(id)) else { continue };
            for (c, x) in q.iter().zip(tag_corners_world(m, p)) {
                rows.push((*id, v.ray(c), x, v.f));
            }
            let rwt = tag_world_axes(m.mount, p.yaw);
            for (rct, t) in ippe_square(q, m.size, &k) {
                let rv = rct * rwt.transpose();
                starts.push(Rig { r: v.r.transpose() * rv, c: p.c - rv.transpose() * t });
            }
        }
    }
    if starts.is_empty() {
        return Err("no surveyed tag seen in any view".into());
    }
    let resid = |rig: &Rig, tags: &[u32]| -> Vec<f64> {
        rows.iter()
            .filter(|r| tags.contains(&r.0))
            .flat_map(|(_, d, x, f)| {
                let e = ((rig.r * (x - rig.c)).normalize() - d) * *f;
                [e[0], e[1], e[2]]
            })
            .collect()
    };
    let rms = |rig: &Rig, tags: &[u32]| {
        let e = resid(rig, tags);
        (e.iter().map(|v| v * v).sum::<f64>() / (e.len() / 3) as f64).sqrt()
    };
    let mut ids: Vec<u32> = rows.iter().map(|r| r.0).collect();
    ids.sort_unstable();
    ids.dedup();
    // tags by error under a pose, best first
    let ranked = |rig: &Rig| {
        let mut e: Vec<(f64, u32)> = ids.iter().map(|&t| (rms(rig, &[t]), t)).collect();
        e.sort_by(|a, b| a.0.total_cmp(&b.0));
        e
    };
    let refine = |start: &Rig, tags: &[u32]| -> Rig {
        let at =
            |x: &[f64]| Rig { r: rot_from_rotvec(&V3::new(x[0], x[1], x[2])) * start.r, c: start.c + V3::new(x[3], x[4], x[5]) };
        let n = resid(start, tags).len();
        let rig = at(&lm::minimize(&|x| resid(&at(x), tags), &[0.0; 6], n, &lm::Opts::default()).x);
        Rig { r: rot_from_rotvec(&rotvec_from_rot(&rig.r)), c: rig.c }
    };
    let core = if ids.len() < 4 { ids.len() } else { ids.len() / 2 + 1 };
    let start = starts
        .iter()
        .map(|s| (ranked(s)[core - 1].0, s))
        .filter(|s| s.0.is_finite())
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or("no finite start pose")?
        .1;
    let best: Vec<u32> = ranked(start)[..core].iter().map(|t| t.1).collect();
    let rig = refine(start, &best);
    let limit = (3.0 * rms(&rig, &best)).max(2.0 * MAX_RIG_RMS_PX);
    let used: Vec<u32> = ranked(&rig).iter().filter(|t| ids.len() < 4 || t.0 <= limit).map(|t| t.1).collect();
    let rig = refine(&rig, &used);
    Ok(RigFit {
        rms_px: rms(&rig, &used),
        tag_rms_px: ids.iter().map(|&t| (t, rms(&rig, &[t]))).collect(),
        rejected: ids.iter().copied().filter(|t| !used.contains(t)).collect(),
        rig,
    })
}

// ---- detections back to the panorama -------------------------------------------------------------------

/// A detection of one view, in panorama pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct PanoBox {
    pub b: [f64; 4],
    pub score: f32,
    pub class: u32,
    pub view: usize,
    /// the view box touched the view's border: possibly only part of the object
    pub cut: bool,
}

impl PanoBox {
    pub fn from_view(view: usize, v: &View, pano: &Pano, b: [f64; 4], score: f32, class: u32) -> PanoBox {
        let (w, h) = (v.size.0 as f64, v.size.1 as f64);
        let cut = b[0] <= 2.0 || b[1] <= 2.0 || b[2] >= w - 3.0 || b[3] >= h - 3.0;
        PanoBox { b: v.box_to_pano(&b, pano), score, class, view, cut }
    }
}

/// One box per object where views overlap. Only boxes of the same class from DIFFERENT views are merged
/// (within a view the detector's own NMS has decided): by IoU > 0.5, or, when one of the two was cut by its
/// view's border, by more than 60 % of the smaller one lying inside the larger. Whole boxes win over cut
/// ones, then the higher score. Two people close together in one view always both survive.
pub fn merge_views(mut boxes: Vec<PanoBox>) -> Vec<PanoBox> {
    boxes.sort_by(|a, b| a.cut.cmp(&b.cut).then(b.score.total_cmp(&a.score)));
    let area = |b: &[f64; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let mut keep: Vec<PanoBox> = vec![];
    let mut absorbed: Vec<Vec<usize>> = vec![]; // views already represented by each kept box
    'next: for x in boxes {
        for (k, a) in keep.iter().zip(absorbed.iter_mut()) {
            if k.class != x.class || a.contains(&x.view) {
                continue;
            }
            let i = [k.b[0].max(x.b[0]), k.b[1].max(x.b[1]), k.b[2].min(x.b[2]), k.b[3].min(x.b[3])];
            let (inter, ka, xa) = (area(&i), area(&k.b), area(&x.b));
            if inter > 0.5 * (ka + xa - inter) || ((k.cut || x.cut) && inter > 0.6 * ka.min(xa)) {
                a.push(x.view);
                continue 'next;
            }
        }
        absorbed.push(vec![x.view]);
        keep.push(x);
    }
    keep
}

// ---- command line --------------------------------------------------------------------------------------

/// `pano --frames DIR --out OUT …`: see the crate's `main.rs`.
pub fn cli(args: &[String]) -> Result<(), String> {
    let usage = "pano --frames DIR [--out OUT] [--projection auto|equirect|cylindrical] [--hfov 180] [--vfov 90] [--cols 4] [--view-fov 60] [--rows 0] [--tags tags.json]";
    let arg = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let num = |n: &str, d: f64| arg(n).map_or(Ok(d), |s| s.parse::<f64>().map_err(|_| format!("{n} {s}: a number")));
    let frames = crate::site::load_frames(std::path::Path::new(&arg("--frames").ok_or(usage)?))?;
    let out = arg("--out").map(std::path::PathBuf::from);
    let (hfov, vfov, fov) = (num("--hfov", 180.0)?, num("--vfov", 90.0)?, num("--view-fov", 60.0)?);
    let cols = arg("--cols").map_or(Ok(4), |s| s.parse::<usize>().map_err(|_| format!("--cols {s}: a whole number")))?;
    let rows: Vec<f64> = arg("--rows")
        .unwrap_or_else(|| "0".into())
        .split(',')
        .map(|s| s.trim().parse::<f64>().map_err(|_| format!("--rows {s}: pitches in degrees, e.g. -22,22")))
        .collect::<Result<_, _>>()?;
    let asked = arg("--projection").filter(|p| p != "auto").map(|p| Projection::parse(&p)).transpose()?;
    let tags = arg("--tags")
        .map(|p| std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}")).and_then(|t| parse_tags(&t)))
        .transpose()?;
    for (cid, f) in &frames {
        let refs: Vec<&[u8]> = f.frames.iter().map(|v| v.as_slice()).collect();
        let median = crate::vp::temporal_median(&refs);
        let chk = check_model(&median, f.w, f.h, hfov, vfov)?;
        let s: Vec<String> = chk.rms_px.iter().map(|(p, r)| format!("{} {r:.2} px", p.as_str())).collect();
        println!("{cid}: straight-edge deviation on {} long edges: {}", chk.edges, s.join(", "));
        let proj = match (asked, chk.accepted) {
            (Some(a), Some(c)) if a != c => {
                return Err(format!("{cid}: --projection {} but the image's edges are straight under {}", a.as_str(), c.as_str()))
            }
            (Some(a), None) => {
                println!("{cid}: WARNING: projection {} is not confirmed by the image", a.as_str());
                a
            }
            (_, Some(c)) => c,
            (None, None) => {
                return Err(format!(
                    "{cid}: cannot tell the projection from this image (too few long straight edges, a wrong --hfov/--vfov, or another projection); check a known straight edge, then pass --projection"
                ))
            }
        };
        if proj == Projection::Cylindrical && tags.is_none() {
            println!("{cid}: WARNING: --vfov {vfov} cannot be checked on straight edges of a cylindrical panorama; confirm it with --tags");
        }
        let pano = Pano::new(f.w, f.h, hfov, vfov, proj)?;
        let views = layout(&pano, cols, (fov, fov), &rows, None)?;
        let (one, two) = coverage(&pano, &views);
        println!(
            "{cid}: {} · {} views {}x{} f {:.1} px · sees {:.1} % of the panorama, {:.1} % twice",
            proj.as_str(),
            views.len(),
            views[0].size.0,
            views[0].size.1,
            views[0].f,
            one * 100.0,
            two * 100.0
        );
        let mut rec = serde_json::json!({"schema": "vg360.pano-views/v1", "camera_id": cid, "size": [f.w, f.h],
            "hfov_deg": hfov, "vfov_deg": vfov, "projection": proj.as_str(), "projection_confirmed": chk.accepted == Some(proj),
            "views": views.iter().map(|v| serde_json::json!({"name": v.name, "f_px": v.f, "size": [v.size.0, v.size.1],
                "r_view_from_pano": (0..3).map(|i| (0..3).map(|j| v.r[(i, j)]).collect::<Vec<_>>()).collect::<Vec<_>>()})).collect::<Vec<_>>()});
        if let Some((meta, poses)) = &tags {
            let obs: Vec<_> = views
                .iter()
                .map(|v| crate::tags::detect_tags(&render(&pano, v, &median), v.size.0 as usize, v.size.1 as usize, meta))
                .collect();
            let fit = solve_rig(&views, &obs, meta, poses).map_err(|e| format!("{cid}: {e}"))?;
            let [y, p, r] = fit.rig.ypr_deg();
            println!(
                "{cid}: {} tags · height {:.3} m · tilt {p:.2}° · roll {r:.2}° · yaw {y:.2}° · reprojection {:.2} px",
                fit.tag_rms_px.len(),
                fit.rig.c[2],
                fit.rms_px
            );
            fit.check().map_err(|e| format!("{cid}: {e}"))?;
            if !fit.rejected.is_empty() {
                println!(
                    "{cid}: WARNING: tags {:?} disagree with the others and were left out: check their survey",
                    fit.rejected
                );
            }
            if fit.tag_rms_px.len() < 3 {
                println!("{cid}: WARNING: fewer than 3 tags: nothing cross-checks this pose");
            }
            rec["pose"] = serde_json::json!({"centre_m": [fit.rig.c[0], fit.rig.c[1], fit.rig.c[2]], "yaw_deg": y, "pitch_deg": p,
                "roll_deg": r, "rms_px": fit.rms_px, "tag_rms_px": fit.tag_rms_px, "rejected_tags": fit.rejected});
        }
        if let Some(o) = &out {
            let io = |e: std::io::Error| e.to_string();
            for v in &views {
                let d = o.join("frames").join(format!("{cid}-{}", v.name));
                std::fs::create_dir_all(&d).map_err(io)?;
                for (i, g) in f.frames.iter().enumerate() {
                    image::GrayImage::from_raw(v.size.0, v.size.1, render(&pano, v, g))
                        .ok_or("view size")?
                        .save(d.join(format!("frame_{i:02}.png")))
                        .map_err(|e| e.to_string())?;
                }
            }
            std::fs::write(o.join(format!("pano_{cid}.json")), serde_json::to_string_pretty(&rec).unwrap()).map_err(io)?;
        }
    }
    Ok(())
}

type Tags = (BTreeMap<u32, TagMeta>, BTreeMap<u32, TagPose>);

/// `yaw_deg` is the direction of the printed tag's right-hand side as OpenCV prints it
/// (DICT_APRILTAG_36h11), as everywhere in this crate. The AprilTag project's own PNGs of the same ids are
/// turned by 180°: add 180 to the yaw of tags printed from those.
/// Surveyed tags: `[{"id": 3, "size_m": 0.5, "mount": "flat"|"upright", "x": 1, "y": 2, "z": 0, "yaw_deg": 0}]`.
fn parse_tags(text: &str) -> Result<Tags, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("tags: {e}"))?;
    let (mut meta, mut poses) = (BTreeMap::new(), BTreeMap::new());
    for t in v.as_array().ok_or("tags: a JSON array")? {
        let id = t["id"].as_u64().and_then(|i| u32::try_from(i).ok()).ok_or("tags: id (whole number) missing")?;
        let n = |k: &str| t[k].as_f64().ok_or_else(|| format!("tag {id}: {k} (number) missing"));
        let mount = match t["mount"].as_str() {
            Some("flat") => crate::tags::Mount::Flat,
            Some("upright") => crate::tags::Mount::Upright,
            _ => return Err(format!("tag {id}: mount must be flat or upright")),
        };
        let size = n("size_m")?;
        if size <= 0.0 {
            return Err(format!("tag {id}: size_m must be positive"));
        }
        let pose = TagPose { c: V3::new(n("x")?, n("y")?, n("z")?), yaw: n("yaw_deg")?.to_radians() };
        if meta.insert(id, TagMeta { size, mount }).is_some() {
            return Err(format!("tag {id}: listed twice"));
        }
        poses.insert(id, pose);
    }
    Ok((meta, poses))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(proj: Projection) -> Pano {
        Pano::new(5120, 2560, 180.0, 90.0, proj).unwrap()
    }

    #[test]
    fn rays_and_pixels_round_trip() {
        for proj in Projection::ALL {
            let p = axis(proj);
            for (x, y) in [(0.0, 0.0), (2559.5, 1279.5), (5119.0, 2559.0), (700.3, 2100.9)] {
                let q = p.pixel(&(p.ray(&V2::new(x, y)) * 7.0)).unwrap();
                assert!((q - V2::new(x, y)).norm() < 1e-8, "{proj:?} {q}");
            }
            assert!((p.ray(&V2::new(2559.5, 1279.5)) - V3::z()).norm() < 1e-12, "centre looks along z");
            for v in layout(&p, 4, (60.0, 60.0), &[-22.0, 22.0], None).unwrap() {
                assert!((v.r * v.r.transpose() - M3::identity()).abs().max() < 1e-12 && v.r.determinant() > 0.0);
                let u = V2::new(123.0, 1500.0);
                assert!((v.pixel(&v.ray(&u)).unwrap() - u).norm() < 1e-8);
            }
        }
        // turning right and looking down move the centre pixel right and down in the panorama
        let p = axis(Projection::Equirect);
        let v = View::new("a", 30.0, 20.0, 1000.0, (800, 600));
        let q = p.pixel(&v.ray(&V2::new(400.0, 300.0))).unwrap();
        assert!((q - V2::new(2559.5 + 30.0 * 5120.0 / 180.0, 1279.5 + 20.0 * 2560.0 / 90.0)).norm() < 1e-8, "{q}");
    }

    /// A pipe 2 m below the camera on a wall 5 m away: bowed by ~170 px in the panorama, straight in a view.
    #[test]
    fn a_straight_pipe_is_bowed_in_the_panorama_and_straight_in_the_view() {
        let p = axis(Projection::Equirect);
        let pipe: Vec<V3> = (-50..=50).map(|i| V3::new(i as f64 * 0.1, 2.0, 5.0)).collect(); // ±45°
        let y = |d: &V3| p.pixel(d).unwrap()[1];
        let bow = y(&pipe[50]) - y(&pipe[0]);
        assert!((bow - 170.9).abs() < 0.5, "{bow}");
        let v = View::new("a", 0.0, 0.0, 1630.0, (3400, 1882));
        let q: Vec<V2> = pipe.iter().map(|d| v.pixel(d).unwrap()).collect();
        let (a, b) = (q[0], q[100]);
        for c in &q {
            let e = ((b - a)[0] * (c - a)[1] - (b - a)[1] * (c - a)[0]).abs() / (b - a).norm();
            assert!(e < 1e-6, "{e}");
        }
        let pts: Vec<[f64; 2]> = pipe.iter().map(|d| p.pixel(d).unwrap()).map(|q| [q[0], q[1]]).collect();
        let good = straightness(&p, &pts).unwrap();
        let bad = straightness(&axis(Projection::Cylindrical), &pts).unwrap();
        assert!(good.rms_px < 1e-6 && bad.rms_px > 3.0, "{good:?} {bad:?}");
        // the same line cut into two views gives one normal
        let (l, r) = (View::new("l", -25.0, 10.0, 1630.0, (1882, 1882)), View::new("r", 25.0, 0.0, 1630.0, (1882, 1882)));
        let seg = |v: &View, i: usize, j: usize| {
            let (a, b) = (v.pixel(&pipe[i]).unwrap(), v.pixel(&pipe[j]).unwrap());
            v.segment_normal(&[a[0], a[1], b[0], b[1]])
        };
        let (n1, n2) = (seg(&l, 5, 40), seg(&r, 60, 95));
        assert!(n1.dot(&n2).abs() > 1.0 - 1e-12 && n1.dot(&V3::x()).abs() < 1e-12, "normal ⟂ the line's direction");
    }

    #[test]
    fn layouts_cover_the_panorama_or_are_refused() {
        let p = axis(Projection::Equirect);
        let v = layout(&p, 4, (60.0, 60.0), &[0.0], None).unwrap();
        assert_eq!(v[0].size, (1882, 1882));
        let (one, _) = coverage(&p, &v);
        assert!(one > 0.60 && one < 0.70, "one row leaves the top and bottom out: {one}");
        // every column is seen at the horizon
        for x in 0..5120 {
            let d = p.ray(&V2::new(x as f64, 1279.0));
            assert!(v.iter().any(|v| v.pixel(&d).is_some_and(|q| q[0] >= -1.0 && q[0] <= v.size.0 as f64)), "column {x}");
        }
        let two_rows = layout(&p, 4, (60.0, 60.0), &[-22.0, 22.0], None).unwrap();
        assert!(coverage(&p, &two_rows).0 > 0.97, "{:?}", coverage(&p, &two_rows));
        assert!(layout(&p, 2, (60.0, 60.0), &[0.0], None).is_err(), "gap");
        assert!(layout(&p, 1, (60.0, 60.0), &[0.0], None).is_err());
        assert!(layout(&p, 1, (170.0, 60.0), &[0.0], None).is_err());
    }

    #[test]
    fn remap_matches_the_reference_and_stays_in_range() {
        // smallest legal panorama up to an odd size, view larger than the panorama: every LUT entry's four
        // neighbours exist (indexing would panic) and a constant image stays constant inside
        for (w, h) in [(2usize, 2usize), (3, 2), (97, 41)] {
            let p = Pano::new(w, h, 180.0, 90.0, Projection::Equirect).unwrap();
            let v = View::new("a", 40.0, 20.0, 60.0, (150, 140));
            let m = Remap::new(&p, &v);
            let mut o = vec![7u8; 150 * 140];
            m.apply(&vec![255u8; w * h], &mut o);
            assert!(m.valid_share() > 0.2 && m.valid_share() < 1.0);
            assert!(o.iter().all(|&g| g == 0 || g == 255));
            assert_eq!(o.iter().filter(|&&g| g == 255).count(), (m.valid_share() * o.len() as f64).round() as usize);
        }
        // a linear ramp is reproduced to rounding by both samplers
        let p = Pano::new(1024, 512, 180.0, 90.0, Projection::Equirect).unwrap();
        let g: Vec<u8> = (0..1024 * 512).map(|i| ((i % 1024) / 8 + (i / 1024) / 8) as u8).collect();
        let v = View::new("a", 10.0, 5.0, 326.0, (300, 300));
        let mut a = vec![0u8; 300 * 300];
        Remap::new(&p, &v).apply(&g, &mut a);
        let b = render(&p, &v, &g);
        assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 1));
    }

    #[test]
    fn overlapping_views_give_one_box_per_person_and_neighbours_survive() {
        let p = axis(Projection::Equirect);
        let v = layout(&p, 4, (60.0, 60.0), &[0.0], None).unwrap();
        // a 1.8 m person, 8 m away, at azimuth `a`: its box in view i, clipped to the view
        let person = |i: usize, a: f64| {
            let (s, c) = a.to_radians().sin_cos();
            let q: Vec<V2> = [(-0.3, 0.2), (0.3, 0.2), (-0.3, 2.0), (0.3, 2.0)]
                .iter()
                .filter_map(|&(dx, y)| v[i].pixel(&V3::new(8.0 * s + dx * c, y, 8.0 * c - dx * s)))
                .collect();
            let m = |k: usize, f: fn(f64, f64) -> f64| q.iter().map(|q| q[k]).reduce(f).unwrap().clamp(0.0, 1881.0);
            PanoBox::from_view(
                i,
                &v[i],
                &p,
                [m(0, f64::min), m(1, f64::min), m(0, f64::max), m(1, f64::max)],
                0.9 - 0.1 * i as f32,
                0,
            )
        };
        assert_eq!(merge_views(vec![person(1, 0.0), person(2, 0.0)]).len(), 1, "whole in both views");
        // view 1 ends at +10°
        let (cut, whole) = (person(1, 9.5), person(2, 9.5));
        assert!(cut.cut && !whole.cut);
        assert_eq!(merge_views(vec![cut, whole.clone()]), vec![whole]);
        // view 2 starts at -10°: a person there is cut; the whole box wins although it scores lower
        let mut w = person(1, -10.0);
        let c = person(2, -10.0);
        assert!(c.cut && !w.cut);
        w.score = 0.3;
        assert_eq!(merge_views(vec![c, w.clone()]), vec![w]);
        // two people 3° apart, both seen by both views: two boxes, not one and not four
        assert_eq!(merge_views(vec![person(1, 0.0), person(1, 3.0), person(2, 0.0), person(2, 3.0)]).len(), 2);
        // heavily overlapping people in ONE view are left to the detector
        assert_eq!(merge_views(vec![person(1, 0.0), person(1, 0.4)]).len(), 2);
        let mut other = person(2, 0.0);
        other.class = 1;
        assert_eq!(merge_views(vec![person(1, 0.0), other]).len(), 2, "another class");
    }

    /// The accept / refuse decision as a binary classifier, scored by MCC: edges of a random straight-line
    /// scene written with a known projection, 0.4 px edge noise, a fifth of the edges genuinely curved.
    /// Positive = the camera really is one of the two candidates; the prediction counts as positive only
    /// when the RIGHT one is accepted. Negatives: a horizontal field of view that is not the claimed 180°, or
    /// (equirect only, see `check_model`) a vertical one that is not the claimed 90°.
    #[test]
    fn projection_check_mcc() {
        let mut rng = crate::geom::Rng::new(11);
        let (mut tp, mut tn, mut fp, mut fn_) = (0f64, 0f64, 0f64, 0f64);
        for case in 0..200 {
            let truth = Projection::ALL[case % 2];
            let real = case % 4 < 2;
            let (hfov, vfov) = match (real, truth, (case / 4) % 4) {
                (true, ..) => (180.0, 90.0),
                (_, Projection::Equirect, 0) => (180.0, 70.0),
                (_, Projection::Equirect, 1) => (180.0, 115.0),
                (_, _, k) => ([150.0, 210.0][k % 2], 90.0),
            };
            let cam = Pano::new(5120, 2560, hfov, vfov, truth).unwrap();
            let mut chains = vec![];
            while chains.len() < 25 {
                let mut u = |a: f64, b: f64| a + (b - a) * rng.uniform();
                let (a, b) = (V3::new(u(-8.0, 8.0), u(-3.0, 3.0), u(2.0, 9.0)), V3::new(u(-8.0, 8.0), u(-3.0, 3.0), u(2.0, 9.0)));
                let bend = if chains.len() % 5 == 0 { u(0.2, 0.6) } else { 0.0 };
                let c: Vec<[f64; 2]> = (0..200)
                    .filter_map(|i| {
                        let t = i as f64 / 199.0;
                        let q = cam.pixel(&(a + (b - a) * t + V3::y() * bend * (std::f64::consts::PI * t).sin()))?;
                        cam.contains(&q).then(|| [q[0] + u(-0.7, 0.7), q[1] + u(-0.7, 0.7)])
                    })
                    .collect();
                if c.len() > 60 {
                    chains.push(c);
                }
            }
            match (real, judge(&chains, 5120, 2560, 180.0, 90.0).accepted) {
                (true, Some(p)) if p == truth => tp += 1.0,
                (true, _) => fn_ += 1.0,
                (false, None) => tn += 1.0,
                (false, Some(p)) => {
                    println!("accepted {p:?} for {cam:?}");
                    fp += 1.0
                }
            }
        }
        let mcc = (tp * tn - fp * fn_) / ((tp + fp) * (tp + fn_) * (tn + fp) * (tn + fn_)).sqrt();
        println!("projection check: TP {tp} TN {tn} FP {fp} FN {fn_} MCC {mcc:.3}");
        // thresholds chosen on seeds 1-5 (2 false accepts in 500), scored on seeds 101-110: TP 819, TN 1000,
        // FP 0, FN 181, MCC 0.833. The misses are "inconclusive", which is the safe answer
        assert!(fp <= 1.0 && mcc > 0.75, "FP {fp} MCC {mcc}");
    }

    #[test]
    fn straight_edges_cannot_see_the_vertical_fov_of_a_cylindrical_panorama() {
        let real = Pano::new(5120, 2560, 180.0, 70.0, Projection::Cylindrical).unwrap();
        let edge: Vec<[f64; 2]> = (0..100)
            .map(|i| real.pixel(&V3::new(-4.0 + 0.08 * i as f64, 1.5, 3.0 + 0.02 * i as f64)).unwrap())
            .map(|q| [q[0], q[1]])
            .collect();
        assert!(straightness(&axis(Projection::Cylindrical), &edge).unwrap().rms_px < 1e-6, "90° claimed, 70° real");
    }

    #[test]
    fn one_pose_from_tags_in_several_views_and_wrong_optics_are_exposed() {
        use crate::tags::Mount;
        let rig = Rig::from_ypr_deg(35.0, 30.0, -1.5, V3::new(1.0, -2.0, 6.0));
        let place = [(1u32, 6.0, 6.0), (2, 9.0, 0.5), (3, 2.0, 8.0), (4, 6.5, -4.0), (5, 12.0, 6.0)];
        let meta: BTreeMap<u32, TagMeta> = place.iter().map(|t| (t.0, TagMeta { size: 0.5, mount: Mount::Flat })).collect();
        let poses: BTreeMap<u32, TagPose> =
            place.iter().map(|t| (t.0, TagPose { c: V3::new(t.1, t.2, 0.0), yaw: 0.3 * t.0 as f64 })).collect();
        // what the views show when the camera is really `real` but is taken for `claimed`
        let run = |real: Pano, claimed: Pano, poses_used: &BTreeMap<u32, TagPose>| {
            let views = layout(&claimed, 4, (60.0, 60.0), &[0.0], None).unwrap();
            let obs: Vec<BTreeMap<u32, [V2; 4]>> = views
                .iter()
                .map(|v| {
                    let see = |x: &V3| {
                        let q = v.pixel(&claimed.ray(&real.pixel(&(rig.r * (x - rig.c)))?))?;
                        (q[0] > 0.0 && q[1] > 0.0 && q[0] < v.size.0 as f64 && q[1] < v.size.1 as f64).then_some(q)
                    };
                    poses
                        .iter()
                        .filter_map(|(id, p)| {
                            let c = tag_corners_world(&meta[id], p);
                            Some((*id, [see(&c[0])?, see(&c[1])?, see(&c[2])?, see(&c[3])?]))
                        })
                        .collect()
                })
                .collect();
            assert!(obs.iter().filter(|o| !o.is_empty()).count() >= 2, "tags in several views");
            solve_rig(&views, &obs, &meta, poses_used).unwrap()
        };
        let e = axis(Projection::Equirect);
        let fit = run(e, e, &poses);
        assert!(fit.rms_px < 1e-4 && (fit.rig.c - rig.c).norm() < 1e-5 && (fit.rig.r - rig.r).abs().max() < 1e-6, "{fit:?}");
        // each view is an ordinary camera of the same pose
        for v in layout(&e, 4, (60.0, 60.0), &[0.0], None).unwrap() {
            let x = rig.c + rig.r.transpose() * v.ray(&V2::new(900.0, 1700.0)) * 5.0;
            assert!((fit.rig.cam(&v).project(&x).0 - V2::new(900.0, 1700.0)).norm() < 0.01);
        }
        let c = axis(Projection::Cylindrical);
        for (real, claimed) in [(c, e), (e, c), (Pano { vfov_deg: 70.0, ..c }, c), (Pano { hfov_deg: 170.0, ..e }, e)] {
            let f = run(real, claimed, &poses);
            assert!(f.check().is_err(), "{real:?} taken for {claimed:?}: {f:?}");
        }
        fit.check().unwrap();
        // one tag surveyed 0.5 m off: named, and the pose is untouched
        let mut wrong = poses.clone();
        wrong.get_mut(&3).unwrap().c[0] += 0.5;
        let f = run(e, e, &wrong);
        assert!(f.check().is_ok() && f.rejected == [3] && (f.rig.c - rig.c).norm() < 1e-4, "{f:?}");
        wrong.get_mut(&4).unwrap().c[1] -= 0.5;
        assert!(run(e, e, &wrong).check().is_err(), "two bad tags of five");
        assert!(solve_rig(&[], &[], &meta, &poses).is_err());
    }

    #[test]
    fn interrupted_edges_are_joined_and_neighbours_are_not() {
        // two gently curved parallel edges 6 px apart, cut into pieces with 20 px gaps, one piece reversed,
        // and a crossing edge
        let arc = |y0: f64, a: usize, b: usize| -> Vec<[f64; 2]> {
            (a..b).map(|x| [x as f64, y0 + 1e-4 * (x as f64).powi(2)]).collect()
        };
        let mut c =
            vec![arc(100.0, 0, 150), arc(100.0, 170, 300), arc(100.0, 320, 500), arc(106.0, 0, 200), arc(106.0, 220, 500)];
        c[1].reverse();
        c.push((0..95).map(|y| [160.0, y as f64]).collect());
        let mut n: Vec<usize> = link_chains(&c).iter().map(|c| c.len()).collect();
        n.sort();
        assert_eq!(n, vec![95, 460, 480]);
        let j = link_chains(&c);
        let long = j.iter().find(|c| c.len() == 460).unwrap();
        assert!(long.windows(2).all(|w| w[1][0] > w[0][0]) || long.windows(2).all(|w| w[1][0] < w[0][0]), "in order");
        assert!(link_chains(&[]).is_empty());
    }

    #[test]
    fn tags_file_is_validated() {
        let t = r#"[{"id":3,"size_m":0.5,"mount":"flat","x":1,"y":2,"z":0,"yaw_deg":90}]"#;
        let (m, p) = parse_tags(t).unwrap();
        assert!(m[&3].size == 0.5 && (p[&3].yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        for bad in [
            r#"{}"#,
            r#"[{"id":3}]"#,
            &t.replace("0.5", "0"),
            &t.replace("flat", "wall"),
            &format!("[{0},{0}]", &t[1..t.len() - 1]),
        ] {
            assert!(parse_tags(bad).is_err(), "{bad}");
        }
    }
}
