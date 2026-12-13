//! Rigid transforms as SteamVR hands them out (`HmdMatrix34_t` rows), and where to stand to
//! point at an overlay. No SteamVR here.

/// `HmdMatrix34` rows: rotation in the first three columns, translation in the fourth.
pub type Matrix = [[f32; 4]; 3];

/// `a` then `b` applied in `a`'s space: the pose of `b` (relative to `a`) in `a`'s parent.
pub fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[r][k] * b[k][c]).sum::<f32>();
            if c == 3 {
                *cell += a[r][3];
            }
        }
    }
    out
}

/// The inverse of a rigid transform (rotation and translation only).
pub fn inverse(m: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = m[c][r];
        }
        out[r][3] = -(0..3).map(|k| m[k][r] * m[k][3]).sum::<f32>();
    }
    out
}

/// Where the matrix puts its origin.
pub fn origin(m: &Matrix) -> [f32; 3] {
    [m[0][3], m[1][3], m[2][3]]
}

/// Where the matrix's −Z points.
pub fn forward(m: &Matrix) -> [f32; 3] {
    [-m[0][2], -m[1][2], -m[2][2]]
}

/// Where a hand stands, `dist` meters in front of the overlay at `m` (its +Z, the side the
/// picture faces), to point at its center: `(from, at)`.
pub fn aim(m: &Matrix, dist: f32) -> ([f32; 3], [f32; 3]) {
    aim_at(m, [0.0, 0.0], [0.5, 0.5], dist)
}

/// Like [`aim`], at point `uv` (0..1 from the top left) of an overlay `size` meters across
/// and high.
pub fn aim_at(m: &Matrix, size: [f32; 2], uv: [f32; 2], dist: f32) -> ([f32; 3], [f32; 3]) {
    let (x, y) = ((uv[0] - 0.5) * size[0], (0.5 - uv[1]) * size[1]);
    let at: [f32; 3] = std::array::from_fn(|i| m[i][3] + m[i][0] * x + m[i][1] * y);
    let from = [
        at[0] + m[0][2] * dist,
        at[1] + m[1][2] * dist,
        at[2] + m[2][2] * dist,
    ];
    (from, at)
}

/// A rotation as a quaternion `w, x, y, z`.
pub fn quat_of(m: &Matrix) -> [f32; 4] {
    let (m00, m11, m22) = (m[0][0], m[1][1], m[2][2]);
    let trace = m00 + m11 + m22;
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            s / 4.0,
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
        ]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            s / 4.0,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
        ]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [
            (m[0][2] - m[2][0]) / s,
            (m[0][1] + m[1][0]) / s,
            s / 4.0,
            (m[1][2] + m[2][1]) / s,
        ]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [
            (m[1][0] - m[0][1]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            s / 4.0,
        ]
    }
}

/// The rigid transform with rotation `q` (`w, x, y, z`) and translation `p`.
pub fn matrix_of(q: [f32; 4], p: [f32; 3]) -> Matrix {
    let [w, x, y, z] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
            p[0],
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
            p[1],
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
            p[2],
        ],
    ]
}

/// Where a controller must be (position, rotation `w, x, y, z`) for its aim part — at
/// `local` in the controller's own space — to stand at `from` and point at `at`: the aim
/// pose times the inverse of `local`.
pub fn raw_for_aim(
    from: [f32; 3],
    at: [f32; 3],
    up: Option<[f32; 3]>,
    local: &Matrix,
) -> ([f32; 3], [f32; 4]) {
    let aim = matrix_of(crate::look_rotation_up(from, at, up), from);
    let raw = mul(&aim, &inverse(local));
    (origin(&raw), quat_of(&raw))
}

/// A pose given in standing space, moved into raw tracking space (what the driver reports):
/// `raw_from_standing` is the inverse of `GetRawZeroPoseToStandingAbsoluteTrackingPose`.
pub fn to_raw(
    raw_from_standing: &Matrix,
    position: [f32; 3],
    rotation: [f32; 4],
) -> ([f32; 3], [f32; 4]) {
    let m = mul(raw_from_standing, &matrix_of(rotation, position));
    (origin(&m), quat_of(&m))
}

/// The point `t` (0..=1) of the way from `a` to `b`.
pub fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The rotation `t` (0..=1) of the way from `a` to `b` (`w, x, y, z`), the short way round.
pub fn slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let mut dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    let b = if dot < 0.0 {
        dot = -dot;
        b.map(|v| -v)
    } else {
        b
    };
    let (wa, wb) = if dot > 0.9995 {
        (1.0 - t, t)
    } else {
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin = theta.sin();
        (((1.0 - t) * theta).sin() / sin, (t * theta).sin() / sin)
    };
    let q: [f32; 4] = std::array::from_fn(|i| a[i] * wa + b[i] * wb);
    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    q.map(|v| v / len)
}

/// The velocity (per second) that goes from `a` to `b` in `dt` seconds.
pub fn velocity(a: [f32; 3], b: [f32; 3], dt: f32) -> [f32; 3] {
    std::array::from_fn(|i| (b[i] - a[i]) / dt.max(1e-6))
}

/// The angular velocity (axis times radians per second, in the frame the rotations are
/// given in) that turns `a` into `b` in `dt` seconds.
pub fn angular_velocity(a: [f32; 4], b: [f32; 4], dt: f32) -> [f32; 3] {
    // b · a⁻¹: the turn from a to b, in the outer frame.
    let [aw, ax, ay, az] = a;
    let (cw, cx, cy, cz) = (aw, -ax, -ay, -az);
    let [bw, bx, by, bz] = b;
    let mut d = [
        bw * cw - bx * cx - by * cy - bz * cz,
        bw * cx + bx * cw + by * cz - bz * cy,
        bw * cy - bx * cz + by * cw + bz * cx,
        bw * cz + bx * cy - by * cx + bz * cw,
    ];
    if d[0] < 0.0 {
        d = d.map(|v| -v);
    }
    let sin = (d[1] * d[1] + d[2] * d[2] + d[3] * d[3]).sqrt();
    if sin < 1e-7 {
        return [0.0; 3];
    }
    let angle = 2.0 * sin.atan2(d[0]);
    let k = angle / sin / dt.max(1e-6);
    [d[1] * k, d[2] * k, d[3] * k]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_are_interpolated_and_have_speed() {
        assert_eq!(
            lerp([0.0, 1.0, 0.0], [2.0, 1.0, -4.0], 0.5),
            [1.0, 1.0, -2.0]
        );
        assert_eq!(velocity([0.0; 3], [1.0, 0.0, -2.0], 0.5), [2.0, 0.0, -4.0]);
        // A quarter turn about +Y.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let (a, b) = ([1.0, 0.0, 0.0, 0.0], [h, 0.0, h, 0.0]);
        let mid = slerp(a, b, 0.5);
        let eighth = (std::f32::consts::PI / 8.0).cos();
        assert!(
            (mid[0] - eighth).abs() < 1e-4 && mid[1].abs() < 1e-6,
            "{mid:?}"
        );
        assert_eq!(slerp(a, b, 0.0), a);
        assert!(slerp(a, b, 1.0)
            .iter()
            .zip(b)
            .all(|(x, y)| (x - y).abs() < 1e-5));
        // π/2 in half a second: π rad/s about +Y.
        let w = angular_velocity(a, b, 0.5);
        assert!(
            w[0].abs() < 1e-5 && (w[1] - std::f32::consts::PI).abs() < 1e-4 && w[2].abs() < 1e-5,
            "{w:?}"
        );
        assert_eq!(angular_velocity(a, a, 0.1), [0.0; 3]);
        // The short way round, whichever sign the quaternion has.
        let w = angular_velocity(a, b.map(|v| -v), 0.5);
        assert!((w[1] - std::f32::consts::PI).abs() < 1e-4, "{w:?}");
    }

    const IDENTITY: Matrix = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn a_hand_placed_for_its_aim_part_points_that_part_at_the_target() {
        // The aim part 40° below the raw −Z, 2 cm ahead (as an Index controller's).
        let (s, c) = (40f32.to_radians().sin(), 40f32.to_radians().cos());
        let local = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, c, s, -0.015],
            [0.0, -s, c, 0.02],
        ];
        let (from, at) = ([0.1, 1.2, 0.3], [0.4, 1.0, -0.5]);
        let (p, q) = raw_for_aim(from, at, None, &local);
        let aim = mul(&matrix_of(q, p), &local);
        assert!(near(origin(&aim), from), "{:?}", origin(&aim));
        let len =
            ((at[0] - from[0]).powi(2) + (at[1] - from[1]).powi(2) + (at[2] - from[2]).powi(2))
                .sqrt();
        let want = [
            (at[0] - from[0]) / len,
            (at[1] - from[1]) / len,
            (at[2] - from[2]) / len,
        ];
        assert!(near(forward(&aim), want), "{:?} {want:?}", forward(&aim));
    }

    #[test]
    fn a_point_on_an_overlay_is_aimed_at_from_in_front() {
        let (from, at) = aim_at(&IDENTITY, [2.0, 1.0], [0.25, 0.25], 0.3);
        assert_eq!(at, [-0.5, 0.25, 0.0]);
        assert_eq!(from, [-0.5, 0.25, 0.3]);
    }

    #[test]
    fn a_rigid_transform_undoes_itself() {
        // 90° about Y, then moved.
        let m = [
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 1.0, 0.0, 2.0],
            [-1.0, 0.0, 0.0, 3.0],
        ];
        let back = mul(&inverse(&m), &m);
        for (r, row) in back.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let want = if r == c { 1.0 } else { 0.0 };
                assert!((v - want).abs() < 1e-6, "{back:?}");
            }
        }
    }

    #[test]
    fn a_device_relative_overlay_lands_in_standing_space() {
        // A controller at (1, 1, 0) turned 90° left (−Z → −X); the overlay 0.5 m ahead of it.
        let device = [
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0, 0.0],
        ];
        let ahead = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, -0.5],
        ];
        assert!(near(origin(&mul(&device, &ahead)), [0.5, 1.0, 0.0]));
        assert_eq!(mul(&IDENTITY, &ahead), ahead);
    }

    #[test]
    fn aiming_stands_in_front_of_the_picture() {
        let at_1m = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, -1.0],
        ];
        let (from, at) = aim(&at_1m, 0.3);
        assert_eq!(at, [0.0, 1.0, -1.0]);
        assert!((from[2] + 0.7).abs() < 1e-6, "{from:?}");
    }

    #[test]
    fn a_standing_pose_moves_into_raw_space() {
        // Standing origin 1 m along +X of raw space, turned 90° about Y.
        let raw_from_standing = [
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
        ];
        let q = crate::look_rotation([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        let (p, r) = to_raw(&raw_from_standing, [0.0, 1.6, -1.0], q);
        assert!(near(p, [0.0, 1.6, 0.0]), "{p:?}");
        assert!(near(forward(&matrix_of(r, p)), [-1.0, 0.0, 0.0]));
    }
}
