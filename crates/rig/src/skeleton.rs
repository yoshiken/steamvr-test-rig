//! A hand skeleton (OpenVR's 31 bones) from how far each finger is curled. No SteamVR here.
//!
//! The shape is a plain model, not Valve's reference hand: the hand points ahead (−Z), its
//! palm faces in (−X for the right hand, +X for the left) and the thumb is on top (+Y), as
//! in OpenVR's bind pose. Each bone is in its parent's space. As in Valve's skeleton (which
//! SteamVR measures finger curl on), a digit's bones point along their own −X in the right
//! hand (+X in the left) and its joints bend about their +Z, toward the palm; the thumb bends
//! across it.

use crate::geometry::{matrix_of, mul, origin, quat_of, Matrix};
use crate::Bone;

/// OpenVR's hand bones: root, wrist, 4 thumb bones, 5 for each finger, 5 aux bones.
pub const BONES: usize = 31;
/// How far each finger is curled, 0 (straight) ..= 1 (a fist): thumb, index, middle,
/// ring, pinky.
pub type Fingers = [f32; 5];

/// The root bone (the controller's reference pose).
pub const ROOT: usize = 0;
/// The wrist.
pub const WRIST: usize = 1;
/// The first bone of each digit (thumb, index, middle, ring, pinky). The thumb has 4 bones
/// (metacarpal, proximal, distal, tip), the fingers 5 (metacarpal, proximal, middle,
/// distal, tip).
pub const DIGITS: [usize; 5] = [2, 6, 11, 16, 21];
/// The aux bones: one per digit, children of the root, where its last knuckle is.
pub const AUX: usize = 26;

/// The bone each bone hangs from (the root has none).
pub fn parent(bone: usize) -> Option<usize> {
    match bone {
        ROOT => None,
        WRIST => Some(ROOT),
        b if b >= AUX => Some(ROOT),
        b if DIGITS.contains(&b) => Some(WRIST),
        b => Some(b - 1),
    }
}

/// The bone at the end of digit `d` (its tip).
pub fn tip(d: usize) -> usize {
    DIGITS[d] + if d == 0 { 3 } else { 4 }
}

/// The last knuckle of digit `d` (the bone before its tip), where its aux bone is.
pub fn last_knuckle(d: usize) -> usize {
    tip(d) - 1
}

// The right hand, meters. Where each digit starts in the wrist's space and how long its
// bones are (metacarpal first; the tip bone sits at the end of the last).
const THUMB_BASE: [f32; 3] = [-0.012, 0.025, -0.015];
const THUMB: [f32; 3] = [0.045, 0.035, 0.03];
const FINGER_BASES: [[f32; 3]; 4] = [
    [0.0, 0.027, 0.0],
    [0.0, 0.008, 0.0],
    [0.0, -0.01, 0.0],
    [0.0, -0.027, 0.0],
];
const FINGERS: [[f32; 4]; 4] = [
    [0.07, 0.042, 0.025, 0.022],
    [0.07, 0.047, 0.029, 0.023],
    [0.066, 0.044, 0.028, 0.023],
    [0.062, 0.035, 0.02, 0.021],
];
// How far each finger's joints bend in a fist (knuckle, middle, last), radians: as far as
// makes SteamVR's summary curl 1, so an app reads about the curl it was given.
const FINGER_BEND: [[f32; 3]; 4] = [
    [1.71, 1.96, 1.1],
    [1.8, 2.06, 1.16],
    [1.78, 2.04, 1.15],
    [1.58, 1.81, 1.02],
];
// The thumb's metacarpal turns toward the palm, then its two joints bend across it.
const THUMB_TURN: f32 = 0.79;
const THUMB_BEND: [f32; 2] = [0.98, 1.19];
// The thumb's metacarpal at rest tilts up out of the palm, radians.
const THUMB_TILT: f32 = 0.52;
// A finger's metacarpal: its −X ahead (−Z), its −Y (where it bends to) toward the palm
// (−X), so its +Z is up (+Y).
const FINGER_FRAME: [f32; 4] = [0.5, -0.5, -0.5, -0.5];

/// The skeleton of the left (`left`) or right hand with these finger curls (each clamped
/// to 0..=1; not a number counts as 0), bones in parent space.
pub fn hand(left: bool, fingers: Fingers) -> [Bone; BONES] {
    let curl = fingers.map(|c| if c.is_nan() { 0.0 } else { c.clamp(0.0, 1.0) });
    let mut local = [(IDENTITY, [0.0; 3]); BONES];
    // The thumb.
    let t = DIGITS[0];
    // Its metacarpal: its −X ahead, its −Y (where it bends to) down over the fingers.
    let thumb_frame = rot_y(-std::f32::consts::FRAC_PI_2);
    local[t] = (
        mul_q(
            mul_q(rot_x(THUMB_TILT), rot_y(curl[0] * THUMB_TURN)),
            thumb_frame,
        ),
        THUMB_BASE,
    );
    for (j, bend) in THUMB_BEND.iter().enumerate() {
        local[t + 1 + j] = (rot_z(curl[0] * bend), [-THUMB[j], 0.0, 0.0]);
    }
    local[t + 3] = (IDENTITY, [-THUMB[2], 0.0, 0.0]);
    // The fingers.
    for f in 0..4 {
        let b = DIGITS[f + 1];
        local[b] = (FINGER_FRAME, FINGER_BASES[f]);
        for (j, bend) in FINGER_BEND[f].iter().enumerate() {
            local[b + 1 + j] = (rot_z(curl[f + 1] * bend), [-FINGERS[f][j], 0.0, 0.0]);
        }
        local[b + 4] = (IDENTITY, [-FINGERS[f][3], 0.0, 0.0]);
    }
    // The aux bones copy the last knuckles (in the root's space, which is the model's).
    let model = model_of(&local);
    for d in 0..5 {
        let m = &model[last_knuckle(d)];
        local[AUX + d] = (quat_of(m), origin(m));
    }
    let mut b = 0;
    local.map(|(q, p)| {
        let (q, p) = if left { to_left(b, q, p) } else { (q, p) };
        b += 1;
        Bone {
            position: [p[0], p[1], p[2], 1.0],
            orientation: q,
        }
    })
}

/// Each bone's pose in the hand's (the root's) space.
pub fn model(bones: &[Bone; BONES]) -> [Matrix; BONES] {
    model_of(&bones.map(|b| (b.orientation, [b.position[0], b.position[1], b.position[2]])))
}

/// How a hand is curled when only its controls say so: the trigger curls the index finger,
/// the grip the other three, and the thumb rests on the buttons (half curled) while it
/// touches one.
pub fn from_controls(trigger: f32, grip: f32, thumb_down: bool) -> Fingers {
    [
        if thumb_down { 0.5 } else { 0.0 },
        trigger,
        grip,
        grip,
        grip,
    ]
}

fn model_of(local: &[([f32; 4], [f32; 3]); BONES]) -> [Matrix; BONES] {
    let mut out = [[[0.0; 4]; 3]; BONES];
    for b in 0..BONES {
        let m = matrix_of(local[b].0, local[b].1);
        out[b] = match parent(b) {
            Some(p) => mul(&out[p], &m),
            None => m,
        };
    }
    out
}

const IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

fn rot_x(a: f32) -> [f32; 4] {
    [(a / 2.0).cos(), (a / 2.0).sin(), 0.0, 0.0]
}

fn rot_y(a: f32) -> [f32; 4] {
    [(a / 2.0).cos(), 0.0, (a / 2.0).sin(), 0.0]
}

fn rot_z(a: f32) -> [f32; 4] {
    [(a / 2.0).cos(), 0.0, 0.0, (a / 2.0).sin()]
}

fn mul_q(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [aw, ax, ay, az] = a;
    let [bw, bx, by, bz] = b;
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

// The left hand is the right one seen in a mirror across the YZ plane, but its bones' frames
// stay right-handed, as Valve's do: a digit's bone frames are the mirrored ones turned half
// round, so its bones lie along +X and bend about +Z by the same angles as the right hand's.
// The root and the wrist keep the hand's axes.
fn to_left(bone: usize, q: [f32; 4], p: [f32; 3]) -> ([f32; 4], [f32; 3]) {
    match parent(bone) {
        None => (q, [-p[0], p[1], p[2]]),
        Some(ROOT | WRIST) if bone == WRIST => (q, [-p[0], p[1], p[2]]),
        // In the root's or the wrist's axes: mirror the position, turn the frame.
        Some(ROOT | WRIST) => (mul_q([0.0, 1.0, 0.0, 0.0], q), [-p[0], p[1], p[2]]),
        // In a digit bone's (turned) axes: the same turn, the offset reversed.
        Some(_) => (q, [-p[0], -p[1], -p[2]]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Fingers = [0.0; 5];
    const FIST: Fingers = [1.0; 5];

    fn at(bones: &[Bone; BONES], b: usize) -> [f32; 3] {
        origin(&model(bones)[b])
    }

    fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn the_bones_are_openvrs_hierarchy() {
        assert_eq!(parent(ROOT), None);
        assert_eq!(parent(WRIST), Some(ROOT));
        for b in 2..BONES {
            let p = parent(b).unwrap();
            assert!(p < b, "bone {b}'s parent {p} comes first");
        }
        // Thumb 2..=5, fingers 6..=10 … 21..=25, aux 26..=30.
        assert_eq!([0, 1, 2, 3, 4].map(tip), [5, 10, 15, 20, 25]);
        assert_eq!(parent(6), Some(WRIST));
        assert_eq!(parent(10), Some(9));
        assert_eq!(
            (AUX..BONES).map(parent).collect::<Vec<_>>(),
            [Some(ROOT); 5]
        );
    }

    #[test]
    fn rotations_are_unit_and_positions_are_points() {
        for left in [false, true] {
            for f in [OPEN, FIST, [0.3, 0.6, 0.9, 0.1, 0.5]] {
                for b in hand(left, f) {
                    let len: f32 = b.orientation.iter().map(|v| v * v).sum();
                    assert!((len - 1.0).abs() < 1e-5, "{b:?}");
                    assert_eq!(b.position[3], 1.0);
                }
            }
        }
    }

    #[test]
    fn an_open_right_hand_points_ahead_with_its_thumb_on_top() {
        let h = hand(false, OPEN);
        for (d, &first) in DIGITS.iter().enumerate().skip(1) {
            let (base, end) = (at(&h, first), at(&h, tip(d)));
            assert!(end[2] < base[2] - 0.12, "finger {d} reaches ahead: {end:?}");
            assert!(
                (end[0] - base[0]).abs() < 1e-5,
                "and stays in the hand's plane"
            );
            assert!((end[1] - base[1]).abs() < 1e-5);
        }
        let ys: Vec<f32> = (1..5).map(|d| at(&h, tip(d))[1]).collect();
        assert!(
            ys.windows(2).all(|w| w[0] > w[1]),
            "index on top, pinky below: {ys:?}"
        );
        assert!(
            at(&h, tip(0))[1] > ys[0],
            "the thumb above the index finger"
        );
    }

    #[test]
    fn a_fist_brings_the_fingertips_back_to_the_palm_side() {
        let (open, fist) = (hand(false, OPEN), hand(false, FIST));
        for (d, &first) in DIGITS.iter().enumerate().skip(1) {
            let knuckle = at(&fist, first + 1);
            let end = at(&fist, tip(d));
            assert!(
                end[2] > knuckle[2],
                "finger {d}'s tip comes back past its knuckle"
            );
            let middle = at(&fist, first + 2);
            assert!(
                middle[0] < knuckle[0] - 0.03,
                "it folds toward the palm (−X): {middle:?}"
            );
            assert!(
                end[0] < knuckle[0],
                "and its tip ends on the palm side: {end:?}"
            );
            assert!(dist(end, [0.0; 3]) < dist(at(&open, tip(d)), [0.0; 3]) - 0.07);
        }
        let (t_open, t_fist) = (at(&open, tip(0)), at(&fist, tip(0)));
        assert!(
            t_fist[0] < t_open[0] - 0.02,
            "the thumb crosses the palm side"
        );
        assert!(t_fist[1] < t_open[1], "and comes down over the fingers");
    }

    #[test]
    fn more_curl_brings_a_fingertip_nearer_the_wrist() {
        for d in 0..5 {
            let reach: Vec<f32> = (0..=4)
                .map(|i| {
                    let mut f = OPEN;
                    f[d] = i as f32 / 4.0;
                    dist(at(&hand(false, f), tip(d)), at(&hand(false, f), WRIST))
                })
                .collect();
            assert!(
                reach.windows(2).all(|w| w[1] < w[0]),
                "digit {d}: {reach:?}"
            );
        }
    }

    #[test]
    fn curling_one_finger_moves_only_its_bones() {
        let open = hand(false, OPEN);
        let index = hand(false, [0.0, 1.0, 0.0, 0.0, 0.0]);
        for b in 0..BONES {
            let moved = open[b] != index[b];
            // Its three joints bend; its tip only follows them.
            let its = (7..=9).contains(&b) || b == AUX + 1;
            assert_eq!(moved, its, "bone {b}");
        }
        assert_ne!(at(&open, tip(1)), at(&index, tip(1)));
        assert_eq!(at(&open, tip(2)), at(&index, tip(2)));
    }

    #[test]
    fn the_aux_bones_are_where_the_last_knuckles_are() {
        for left in [false, true] {
            let h = hand(left, [0.2, 0.4, 0.6, 0.8, 1.0]);
            let m = model(&h);
            for d in 0..5 {
                let (aux, knuckle) = (&m[AUX + d], &m[last_knuckle(d)]);
                for r in 0..3 {
                    for c in 0..4 {
                        assert!((aux[r][c] - knuckle[r][c]).abs() < 1e-5, "digit {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_left_hand_mirrors_the_right() {
        let f = [0.3, 0.6, 0.9, 0.1, 0.5];
        let (l, r) = (model(&hand(true, f)), model(&hand(false, f)));
        for b in 0..BONES {
            let (pl, pr) = (origin(&l[b]), origin(&r[b]));
            assert!((pl[0] + pr[0]).abs() < 1e-5, "bone {b}: {pl:?} {pr:?}");
            assert!((pl[1] - pr[1]).abs() < 1e-5 && (pl[2] - pr[2]).abs() < 1e-5);
        }
        // A curled left hand's fingertips go toward its palm, +X.
        let fist = hand(true, FIST);
        assert!(at(&fist, DIGITS[1] + 2)[0] > at(&fist, DIGITS[1] + 1)[0] + 0.03);
    }

    #[test]
    fn digits_lie_along_x_and_bend_about_z_as_valves_do() {
        let curls = [0.3, 0.6, 0.9, 0.1, 0.5];
        let right = hand(false, curls);
        for (left, along) in [(false, -1.0), (true, 1.0)] {
            let h = hand(left, curls);
            for (d, &first) in DIGITS.iter().enumerate() {
                for b in first + 1..=tip(d) {
                    let [x, y, z, _] = h[b].position;
                    assert!(
                        x * along > 0.01 && y == 0.0 && z == 0.0,
                        "bone {b}: {x} {y} {z}"
                    );
                    let [_, qx, qy, _] = h[b].orientation;
                    assert!(
                        qx.abs() < 1e-6 && qy.abs() < 1e-6,
                        "bone {b} turns about Z only"
                    );
                    assert_eq!(
                        h[b].orientation, right[b].orientation,
                        "as far as the right"
                    );
                }
            }
        }
    }

    #[test]
    fn curls_out_of_range_are_clamped() {
        assert_eq!(hand(false, [2.0; 5]), hand(false, FIST));
        assert_eq!(hand(false, [-1.0; 5]), hand(false, OPEN));
        assert_eq!(hand(false, [f32::NAN; 5]), hand(false, OPEN));
    }

    #[test]
    fn controls_curl_the_fingers_they_are_under() {
        assert_eq!(from_controls(0.0, 0.0, false), OPEN);
        assert_eq!(from_controls(1.0, 0.0, false), [0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(from_controls(0.0, 0.7, true), [0.5, 0.0, 0.7, 0.7, 0.7]);
    }
}
