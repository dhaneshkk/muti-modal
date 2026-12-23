//! A radar's mounting pose and its measurements in the room (x, y on the floor, m).
use serde::{Deserialize, Serialize};

/// `yaw_deg`: the direction the radar faces, counter-clockwise from the room's +x axis.
/// `tilt_deg`: how far it looks down. `mirror_x`: the board reports left as right (mounted upside down).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub height: f64,
    pub yaw_deg: f64,
    #[serde(default)]
    pub tilt_deg: f64,
    #[serde(default)]
    pub mirror_x: bool,
}

impl Pose {
    /// Levelled radar axes: (right, forward) on the floor, before position and yaw.
    pub fn level(&self, v: [f64; 3]) -> [f64; 2] {
        let (s, c) = self.tilt_deg.to_radians().sin_cos();
        [if self.mirror_x { -v[0] } else { v[0] }, v[1] * c + v[2] * s]
    }
    fn turn(&self, [r, f]: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        [f * c + r * s, f * s - r * c]
    }
    pub fn point(&self, p: [f64; 3]) -> [f64; 2] {
        let [x, y] = self.turn(self.level(p));
        [x + self.x, y + self.y]
    }
    pub fn velocity(&self, v: [f64; 3]) -> [f64; 2] {
        self.turn(self.level(v))
    }
    /// The inverse of [`Pose::point`] for a point `z` metres above the floor (the simulator's radar).
    pub fn sensor(&self, p: [f64; 2], z: f64) -> [f64; 3] {
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        let (dx, dy) = (p[0] - self.x, p[1] - self.y);
        let (f, r, up) = (dx * c + dy * s, dx * s - dy * c, z - self.height);
        let (st, ct) = self.tilt_deg.to_radians().sin_cos();
        [if self.mirror_x { -r } else { r }, f * ct - up * st, f * st + up * ct]
    }
    /// Distance and bearing off the radar's axis (radians) of a floor point.
    pub fn range_bearing(&self, p: [f64; 2]) -> (f64, f64) {
        let (dx, dy) = (p[0] - self.x, p[1] - self.y);
        let mut b = dy.atan2(dx) - self.yaw_deg.to_radians();
        b -= std::f64::consts::TAU * (b / std::f64::consts::TAU).round();
        (dx.hypot(dy), b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radar_in_the_corner_facing_in() {
        let p = Pose { x: 0.0, y: 0.0, height: 2.0, yaw_deg: 0.0, tilt_deg: 0.0, mirror_x: false };
        // facing +x: straight ahead is +x, the radar's right is -y
        let q = p.point([1.0, 3.0, 0.0]);
        assert!((q[0] - 3.0).abs() < 1e-12 && (q[1] + 1.0).abs() < 1e-12);
    }

    #[test]
    fn sensor_inverts_point() {
        for mirror_x in [false, true] {
            let p = Pose { x: 7.5, y: 5.5, height: 2.3, yaw_deg: -141.0, tilt_deg: 30.0, mirror_x };
            for q in [[1.0, 2.0], [6.0, 0.5], [4.0, 5.0]] {
                let r = p.point(p.sensor(q, 1.1));
                assert!((r[0] - q[0]).abs() < 1e-9 && (r[1] - q[1]).abs() < 1e-9);
            }
        }
    }
}
