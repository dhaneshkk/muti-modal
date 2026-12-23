//! The second radar's pose from one person walking around the otherwise empty room.
//!
//! Both radars see the same path. Radar A's pose is measured by hand; B's position and yaw are the rigid
//! motion that lays B's path on A's (trimmed least squares, with a search over the delay between the two
//! streams). Height and tilt are taken from the config: walking on a flat floor hardly shows them.
use crate::geom::Pose;

/// (time s, radar-frame position) of the only person a frame reported.
pub type Walk = Vec<(f64, [f64; 3])>;

#[derive(Clone, Debug)]
pub struct Fit {
    pub pose: Pose,
    /// typical distance between the two radars' positions of the walker after the fit, m
    pub rms_m: f64,
    /// seconds to add to B's times to match A's
    pub delay_s: f64,
    pub pairs: usize,
}

/// The same moment seen by radar A and by radar B.
type Pair = ([f64; 2], [f64; 2]);
/// Rotation (cos, sin) and translation.
type Motion = (f64, f64, [f64; 2]);

const MIN_PAIRS: usize = 100;
const MIN_SPREAD_M: f64 = 0.5;
const MAX_RMS_M: f64 = 0.40;

/// Rigid motion (rotation c, s and translation) taking `b` onto `a`, least squares.
fn rigid(p: &[Pair]) -> Motion {
    let n = p.len() as f64;
    let mean = |f: &dyn Fn(&Pair) -> f64| p.iter().map(f).sum::<f64>() / n;
    let (ax, ay) = (mean(&|q| q.0[0]), mean(&|q| q.0[1]));
    let (bx, by) = (mean(&|q| q.1[0]), mean(&|q| q.1[1]));
    let (mut dot, mut cross) = (0.0, 0.0);
    for (a, b) in p {
        let (ux, uy, vx, vy) = (a[0] - ax, a[1] - ay, b[0] - bx, b[1] - by);
        dot += vx * ux + vy * uy;
        cross += vx * uy - vy * ux;
    }
    let (s, c) = cross.atan2(dot).sin_cos();
    (c, s, [ax - (c * bx - s * by), ay - (s * bx + c * by)])
}

fn residual((a, b): &Pair, (c, s, t): Motion) -> f64 {
    (c * b[0] - s * b[1] + t[0] - a[0]).hypot(s * b[0] + c * b[1] + t[1] - a[1])
}

/// Fit, dropping the worst fifth twice (ghosts, moments when one radar followed a reflection).
fn trimmed(pairs: &[Pair]) -> (Motion, f64) {
    let mut m = rigid(pairs);
    let mut kept = pairs.to_vec();
    for _ in 0..4 {
        kept = pairs.to_vec();
        kept.sort_by(|p, q| residual(p, m).total_cmp(&residual(q, m)));
        kept.truncate((pairs.len() * 4).div_ceil(5));
        m = rigid(&kept);
    }
    let ms = kept.iter().map(|p| residual(p, m).powi(2)).sum::<f64>() / kept.len() as f64;
    (m, ms.sqrt())
}

/// Smallest standard deviation of the points over all directions: small when the path is a straight line.
fn spread(p: impl Iterator<Item = [f64; 2]> + Clone) -> f64 {
    let n = p.clone().count() as f64;
    let (mx, my) = p.clone().fold((0.0, 0.0), |m, q| (m.0 + q[0] / n, m.1 + q[1] / n));
    let (xx, xy, yy) = p.fold((0.0, 0.0, 0.0), |m, q| {
        let (x, y) = (q[0] - mx, q[1] - my);
        (m.0 + x * x / n, m.1 + x * y / n, m.2 + y * y / n)
    });
    ((xx + yy) / 2.0 - ((xx - yy).powi(2) / 4.0 + xy * xy).sqrt()).max(0.0).sqrt()
}

fn at(w: &[(f64, [f64; 2])], t: f64) -> Option<[f64; 2]> {
    let i = w.partition_point(|p| p.0 < t);
    let (p, q) = (w.get(i.checked_sub(1)?)?, w.get(i)?);
    if q.0 - p.0 > 0.3 {
        return None;
    }
    let k = (t - p.0) / (q.0 - p.0).max(1e-9);
    Some([p.1[0] + k * (q.1[0] - p.1[0]), p.1[1] + k * (q.1[1] - p.1[1])])
}

/// Fit B's `x`, `y`, `yaw_deg` and `mirror_x`; its height and tilt come from `b`.
pub fn fit(a: &Pose, walk_a: &Walk, b: &Pose, walk_b: &Walk) -> Result<Fit, String> {
    let pa: Vec<_> = walk_a.iter().map(|(t, p)| (*t, a.point(*p))).collect();
    let mut best: [Option<Fit>; 2] = [None, None];
    for mirror_x in [false, true] {
        let level = Pose { mirror_x, ..*b };
        let pb: Vec<_> = walk_b.iter().map(|(t, p)| (*t, level.level(*p))).collect();
        for k in -25..=25 {
            let delay_s = f64::from(k) * 0.02;
            let pairs: Vec<_> = pa.iter().filter_map(|(t, p)| Some((*p, at(&pb, t - delay_s)?))).collect();
            if pairs.len() < MIN_PAIRS {
                continue;
            }
            let ((c, s, t), rms_m) = trimmed(&pairs);
            let slot = &mut best[usize::from(mirror_x)];
            if slot.as_ref().is_none_or(|f| rms_m < f.rms_m) {
                // levelled axes are (right, forward): forward (0, 1) turns to (-s, c)
                let yaw_deg = c.atan2(-s).to_degrees();
                *slot = Some(Fit { pose: Pose { x: t[0], y: t[1], yaw_deg, ..level }, rms_m, delay_s, pairs: pairs.len() });
            }
        }
    }
    let [Some(plain), Some(mirrored)] = best else {
        return Err(format!(
            "fewer than {MIN_PAIRS} moments when both radars saw exactly one person: walk for longer, where both can see"
        ));
    };
    if spread(pa.iter().map(|p| p.1)) < MIN_SPREAD_M {
        return Err("the walk was too close to a straight line: walk a loop around the whole room".into());
    }
    let (win, lose) = if plain.rms_m <= mirrored.rms_m { (plain, mirrored) } else { (mirrored, plain) };
    if win.rms_m > MAX_RMS_M {
        return Err(format!(
            "the two paths disagree by {:.2} m after the best fit (limit {MAX_RMS_M} m): check that one person was in the room and that heights and tilts are right",
            win.rms_m
        ));
    }
    if win.rms_m > 0.6 * lose.rms_m {
        return Err("cannot tell left from right on the second radar: walk a loop around the whole room".into());
    }
    Ok(win)
}
