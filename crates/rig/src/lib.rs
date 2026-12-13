//! Drive SteamVR without a headset, for end-to-end tests.
//!
//! - [`setup`] lays out an isolated SteamVR (its own config, logs and driver list) so tests
//!   never read or write the user's SteamVR settings or load the drivers they registered.
//! - The test driver (`crates/driver`) gives that SteamVR a virtual headset, two controllers
//!   (Index controllers or Vive wands) and up to [`TRACKERS`] trackers, named as the real
//!   ones are (a Valve Index on lighthouse tracking), so apps that tell hardware apart by
//!   SteamVR's device properties take them for it. Tests move them by writing [`Shared`] into shared memory; the
//!   driver reads it every frame. The layout is mirrored in `crates/driver/shim/shared.h`,
//!   which checks the sizes.
//! - The driver's display is windowless (direct mode): the compositor hands it each frame's
//!   layers, and it blends them into the shared memory when the rig asks for a capture.
//! - The rig (`steamvr-test-rig serve`, [`command`]) takes one JSON command per line: move
//!   the head and hands, aim at overlays, read overlay state and settings, capture what the
//!   headset shows.
#![warn(missing_docs)]

/// Name of the shared memory (the user's session).
pub const NAME: &str = "Local\\steamvr-test-rig-v4";
/// The version of the JSON protocol (in the `ready` line). 0.x: it changes when it must.
pub const PROTOCOL: u32 = 1;
/// First field of [`Shared`] once the rig has set it up.
pub const MAGIC: u32 = 0x5354_5652;

/// Tracking state of a device in [`Shared`].
pub mod tracked {
    /// Connected but out of range (no valid pose).
    pub const OUT_OF_RANGE: u32 = 0;
    /// Tracking.
    pub const TRACKING: u32 = 1;
    /// Switched off (not connected).
    pub const OFF: u32 = 2;
}

/// The headset, in SteamVR's raw tracking space (meters, quaternion `w, x, y, z`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    /// See [`tracked`].
    pub tracked: u32,
    /// Position.
    pub position: [f32; 3],
    /// Orientation, `w, x, y, z`. The headset looks along its −Z.
    pub rotation: [f32; 4],
    /// 1 while the proximity sensor says the headset is worn. SteamVR puts an unworn headset
    /// in standby, and holds overlay changes until it leaves standby.
    pub proximity: u32,
}

impl Default for Head {
    /// Standing at the origin, eyes 1.6 m up, looking along −Z, worn.
    fn default() -> Self {
        Self {
            tracked: tracked::TRACKING,
            position: [0.0, 1.6, 0.0],
            rotation: [1.0, 0.0, 0.0, 0.0],
            proximity: 1,
        }
    }
}

impl Head {
    /// A tracked, worn headset at `from` looking at `at`.
    pub fn looking(from: [f32; 3], at: [f32; 3]) -> Self {
        Self {
            position: from,
            rotation: look_rotation(from, at),
            ..Self::default()
        }
    }
}

/// One controller, in SteamVR's raw tracking space (meters, quaternion `w, x, y, z`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hand {
    /// See [`tracked`].
    pub tracked: u32,
    /// Position.
    pub position: [f32; 3],
    /// Orientation, `w, x, y, z`. The controller points along its −Z.
    pub rotation: [f32; 4],
    /// Trigger pull, 0..=1.
    pub trigger: f32,
    /// Trigger click.
    pub trigger_click: u32,
    /// System button (opens and closes SteamVR's dashboard).
    pub system: u32,
    /// A button.
    pub a: u32,
    /// B button.
    pub b: u32,
    /// Thumbstick `x, y`, −1..=1 (up is +y).
    pub stick: [f32; 2],
    /// Trigger touched.
    pub trigger_touch: u32,
    /// A touched.
    pub a_touch: u32,
    /// B touched.
    pub b_touch: u32,
    /// Thumbstick pressed.
    pub stick_click: u32,
    /// Thumbstick touched.
    pub stick_touch: u32,
    /// Trackpad `x, y`, −1..=1, while touched.
    pub pad: [f32; 2],
    /// Trackpad touched.
    pub pad_touch: u32,
    /// Trackpad pressed (an Index controller's trackpad force goes to 1).
    pub pad_click: u32,
    /// Grip, 0..=1 (an Index controller's squeeze; a Vive wand's grip button past 0.5).
    pub grip: f32,
    /// A Vive wand's application menu button.
    pub menu: u32,
    /// Velocity, meters per second (raw tracking space), while it moves.
    pub velocity: [f32; 3],
    /// Angular velocity, axis times radians per second (raw tracking space).
    pub angular_velocity: [f32; 3],
    /// How far each finger is curled, 0..=1: thumb, index, middle, ring, pinky. The rig
    /// turns it into the hand's skeleton ([`Shared::bones`]); the driver reads only that.
    pub fingers: [f32; 5],
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            tracked: tracked::OUT_OF_RANGE,
            position: [0.0; 3],
            rotation: [1.0, 0.0, 0.0, 0.0],
            trigger: 0.0,
            trigger_click: 0,
            system: 0,
            a: 0,
            b: 0,
            stick: [0.0; 2],
            trigger_touch: 0,
            a_touch: 0,
            b_touch: 0,
            stick_click: 0,
            stick_touch: 0,
            pad: [0.0; 2],
            pad_touch: 0,
            pad_click: 0,
            grip: 0.0,
            menu: 0,
            velocity: [0.0; 3],
            angular_velocity: [0.0; 3],
            fingers: [0.0; 5],
        }
    }
}

impl Hand {
    /// A tracked hand at `from` pointing at `at` (−Z toward `at`, +Y as close to up as it gets).
    pub fn pointing(from: [f32; 3], at: [f32; 3]) -> Self {
        Self {
            tracked: tracked::TRACKING,
            position: from,
            rotation: look_rotation(from, at),
            ..Self::default()
        }
    }

    /// The same hand with the trigger fully pulled (clicked) or let go.
    pub fn trigger(self, pulled: bool) -> Self {
        Self {
            trigger: if pulled { 1.0 } else { 0.0 },
            trigger_click: u32::from(pulled),
            ..self
        }
    }
}

/// A capture request and its answer. The rig sets `eye` and bumps `request`; on its next
/// frame the driver blends the layers the compositor handed it for that eye, writes the
/// picture (straight RGBA, sRGB, rows packed) at [`PIXELS_OFFSET`], and sets `done` to
/// `request`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Capture {
    /// Bumped by the rig for each capture.
    pub request: u32,
    /// Set by the driver to `request` once the picture is written.
    pub done: u32,
    /// 0 left, 1 right.
    pub eye: u32,
    /// Picture width.
    pub width: u32,
    /// Picture height.
    pub height: u32,
    /// Layers blended (the scene app's picture, then overlays and SteamVR's own).
    pub layers: u32,
    /// See [`capture_status`].
    pub status: u32,
    /// For [`capture_status::FORMAT`]: the DXGI format; for [`capture_status::TOO_LARGE`]:
    /// the larger side; for [`capture_status::GPU`]: the sample count, if multisampled.
    pub detail: u32,
}

/// [`Capture::status`].
pub mod capture_status {
    /// The picture is written.
    pub const OK: u32 = 0;
    /// The compositor handed the driver nothing to show.
    pub const NO_LAYERS: u32 = 1;
    /// A layer is in a format the driver cannot read.
    pub const FORMAT: u32 = 2;
    /// Larger than [`super::MAX_SIDE`].
    pub const TOO_LARGE: u32 = 3;
    /// Reading back from the GPU failed.
    pub const GPU: u32 = 4;
}

/// A tracker (a Vive tracker), in SteamVR's raw tracking space. The driver adds it the first
/// time `present` is set; its role comes from SteamVR's `trackers` setting.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tracker {
    /// 1 once the tracker should exist.
    pub present: u32,
    /// See [`tracked`].
    pub tracked: u32,
    /// Position.
    pub position: [f32; 3],
    /// Orientation, `w, x, y, z`.
    pub rotation: [f32; 4],
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            present: 0,
            tracked: tracked::OUT_OF_RANGE,
            position: [0.0; 3],
            rotation: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

/// Vibration an app asked a hand for, as the driver saw it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Haptic {
    /// Vibrations so far.
    pub count: u32,
    /// The last one's length in seconds.
    pub duration: f32,
    /// The last one's frequency in Hz.
    pub frequency: f32,
    /// The last one's amplitude, 0..=1.
    pub amplitude: f32,
}

/// Which controllers the hands are ([`Shared::controllers`]).
pub mod controllers {
    /// Valve Index controllers (`knuckles`).
    pub const INDEX: u32 = 0;
    /// HTC Vive wands (`vive_controller`).
    pub const VIVE: u32 = 1;
}

/// The most trackers.
pub const TRACKERS: usize = 8;

/// Where the captured picture starts in the shared memory.
pub const PIXELS_OFFSET: usize = 4096;
/// The largest capture side.
pub const MAX_SIDE: u32 = 2048;
/// The size of the shared memory: [`Shared`], then room for a [`MAX_SIDE`]² picture.
pub const MAP_SIZE: usize = PIXELS_OFFSET + (MAX_SIDE as usize) * (MAX_SIDE as usize) * 4;

/// Everything the rig and the driver share (followed by the captured picture).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Shared {
    /// [`MAGIC`] once set up.
    pub magic: u32,
    /// Frames the driver has run with this memory (it proves the driver is alive).
    pub driver_frames: u32,
    /// The headset.
    pub head: Head,
    /// Left, right.
    pub hands: [Hand; 2],
    /// The last capture.
    pub capture: Capture,
    /// Which controllers are connected (see [`controllers`]); the others are switched off.
    pub controllers: u32,
    /// Trackers.
    pub trackers: [Tracker; TRACKERS],
    /// Vibration asked of the left and right hand (written by the driver).
    pub haptics: [Haptic; 2],
    /// The left and right hand's skeleton ([`skeleton`]), bones in parent space.
    pub bones: [[Bone; skeleton::BONES]; 2],
}

/// A bone of a hand skeleton, as OpenVR's `VRBoneTransform_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bone {
    /// Position in the parent bone's space, `x, y, z, 1`.
    pub position: [f32; 4],
    /// Orientation in the parent bone's space, `w, x, y, z`.
    pub orientation: [f32; 4],
}

/// The rotation whose −Z points from `from` toward `at`, `w, x, y, z`, with +Y as close to
/// world up as it gets.
pub fn look_rotation(from: [f32; 3], at: [f32; 3]) -> [f32; 4] {
    look_rotation_up(from, at, None)
}

/// Like [`look_rotation`], with +Y as close to `up` as it gets (world up when `None`, or when
/// `up` is along the pointing direction). `up` rolls the device: a hand pointing ahead with
/// `up` = −X has its top turned to the left, so the back of a left hand faces up.
pub fn look_rotation_up(from: [f32; 3], at: [f32; 3], up: Option<[f32; 3]>) -> [f32; 4] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |a: [f32; 3]| {
        let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
        [a[0] / l, a[1] / l, a[2] / l]
    };
    // Columns of the rotation matrix: x, y, z (z = backward = from − at).
    let z = norm(sub(from, at));
    let along = |u: [f32; 3]| {
        let n = norm(u);
        (n[0] * z[0] + n[1] * z[1] + n[2] * z[2]).abs() > 0.99
    };
    let up = match up {
        Some(u) if !along(u) => u,
        _ if z[1].abs() > 0.99 => [0.0, 0.0, -1.0],
        _ => [0.0, 1.0, 0.0],
    };
    let x = norm(cross(up, z));
    let y = cross(z, x);
    geometry::quat_of(&[
        [x[0], y[0], z[0], 0.0],
        [x[1], y[1], z[1], 0.0],
        [x[2], y[2], z[2], 0.0],
    ])
}

/// What a capture shows where nothing else is, while the rig is the scene app (straight
/// RGBA).
pub const BACKGROUND: [u8; 4] = [40, 40, 40, 255];

pub mod command;
pub mod geometry;
pub mod image;
pub mod logs;
pub mod predicate;
pub mod probe;
pub mod setup;
pub mod skeleton;

#[cfg(windows)]
mod d3d;
#[cfg(windows)]
pub mod desktop;
#[cfg(windows)]
pub mod lifetime;
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod shm;
#[cfg(windows)]
pub use scene::{scene_app, SceneOptions};
#[cfg(windows)]
pub use session::Rig;
#[cfg(windows)]
pub use shm::Devices;

#[cfg(test)]
mod tests {
    use super::*;

    /// −Z of the rotation `q` (where the device points).
    fn forward(q: [f32; 4]) -> [f32; 3] {
        let [w, x, y, z] = q;
        [
            -(2.0 * (x * z + w * y)),
            -(2.0 * (y * z - w * x)),
            -(1.0 - 2.0 * (x * x + y * y)),
        ]
    }

    #[test]
    fn a_device_points_where_it_is_told() {
        for at in [
            [0.0, 1.0, -1.0],
            [1.0, 1.0, 1.0],
            [-0.3, 0.2, 0.5],
            [0.0, 5.0, 0.0],
            [2.0, 1.0, -0.1],
        ] {
            let from = [0.0, 1.0, 0.0];
            let f = forward(look_rotation(from, at));
            let d = [at[0] - from[0], at[1] - from[1], at[2] - from[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            for i in 0..3 {
                assert!((f[i] - d[i] / l).abs() < 1e-4, "{at:?}: {f:?}");
            }
        }
    }

    /// +Y of the rotation `q` (the device's top).
    fn top(q: [f32; 4]) -> [f32; 3] {
        let [w, x, y, z] = q;
        [
            2.0 * (x * y - w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + w * x),
        ]
    }

    #[test]
    fn up_rolls_a_device_about_where_it_points() {
        let (from, at) = ([0.0, 1.0, 0.0], [0.0, 1.0, -1.0]);
        let q = look_rotation_up(from, at, Some([-1.0, 0.0, 0.0]));
        let (f, t) = (forward(q), top(q));
        assert!((f[2] + 1.0).abs() < 1e-4, "still points ahead: {f:?}");
        assert!((t[0] + 1.0).abs() < 1e-4, "top turned left: {t:?}");
        // An `up` that is not square to the pointing direction is made square.
        let t = top(look_rotation_up(from, at, Some([0.0, 1.0, 1.0])));
        assert!((t[1] - 1.0).abs() < 1e-4, "{t:?}");
        // One along it falls back to world up.
        assert_eq!(
            look_rotation_up(from, at, Some([0.0, 0.0, -2.0])),
            look_rotation(from, at)
        );
        assert_eq!(look_rotation_up(from, at, None), look_rotation(from, at));
    }

    #[test]
    fn a_head_looks_where_it_is_told_and_is_worn() {
        let head = Head::looking([0.0, 1.6, 0.0], [1.0, 1.6, 0.0]);
        let f = forward(head.rotation);
        assert!((f[0] - 1.0).abs() < 1e-4 && f[1].abs() < 1e-4, "{f:?}");
        assert_eq!((head.tracked, head.proximity), (tracked::TRACKING, 1));
    }

    #[test]
    fn the_layout_matches_the_driver() {
        // crates/driver/shim/driver.cpp static_asserts the same sizes.
        assert_eq!(std::mem::size_of::<Head>(), 36);
        assert_eq!(std::mem::size_of::<Hand>(), 148);
        assert_eq!(std::mem::size_of::<Capture>(), 32);
        assert_eq!(std::mem::size_of::<Tracker>(), 36);
        assert_eq!(std::mem::size_of::<Haptic>(), 16);
        assert_eq!(std::mem::size_of::<Bone>(), 32);
        assert_eq!(std::mem::size_of::<Shared>(), 2680);
        const _: () = assert!(std::mem::size_of::<Shared>() <= PIXELS_OFFSET);
    }
}
