//! The rig's SteamVR session (Windows): what [`crate::command::Command`] does.

mod aim;
mod overlay;
mod settings;

use std::collections::HashMap;
use std::ffi::{c_char, CString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use openvr_bindings as vr;
use serde_json::{json, Value};

use crate::command::{Command, Eye, Side};
use crate::geometry::{forward, inverse, matrix_of, origin, to_raw, Matrix};
use crate::scene::Scene;
use crate::{look_rotation_up, Devices, Hand, Head};

type Overlay = &'static vr::VR_IVROverlay_FnTable;
type System = &'static vr::VR_IVRSystem_FnTable;
type Settings = &'static vr::VR_IVRSettings_FnTable;

macro_rules! f {
    ($table:expr, $func:ident) => {
        $table
            .$func
            .ok_or(concat!("OpenVR does not expose ", stringify!($func)))?
    };
}
pub(crate) use f;

pub(crate) unsafe fn table<T>(version: &[u8]) -> Result<&'static T, String> {
    let name = std::str::from_utf8(version).map_err(|e| e.to_string())?;
    let name = CString::new(format!("FnTable:{}", name.trim_end_matches('\0')))
        .map_err(|e| e.to_string())?;
    let mut error = vr::EVRInitError_VRInitError_None;
    let raw = vr::VR_GetGenericInterface(name.as_ptr(), &mut error);
    if error != vr::EVRInitError_VRInitError_None || raw == 0 {
        return Err(format!("no OpenVR interface {name:?} ({error})"));
    }
    Ok(&*(raw as *const T))
}

pub(crate) fn cstr(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|e| e.to_string())
}

pub(crate) fn ptr(s: &CString) -> *mut c_char {
    s.as_ptr().cast_mut()
}

/// Where the hands rest: at chest height, pointing ahead, away from everything.
fn rest(side: Side) -> Hand {
    let x = if side == Side::Left { -0.2 } else { 0.2 };
    Hand::pointing([x, 1.0, -0.3], [x, 1.0, -1.3])
}

/// The OpenVR interfaces the rig uses, once it has joined SteamVR.
#[derive(Clone, Copy)]
struct Session {
    overlay: Overlay,
    system: System,
    settings: Settings,
}

/// The rig: the virtual devices, an overlay-app session, its markers, and a stand-in process.
pub struct Rig {
    devices: Devices,
    vr: Option<Session>,
    scene: Option<Scene>,
    markers: HashMap<String, u64>,
    fake: Option<Child>,
}

impl Rig {
    /// Sets up the devices (the headset worn, both hands resting); SteamVR starts with
    /// [`Command::Start`].
    pub fn new() -> std::io::Result<Self> {
        let devices = Devices::open()?;
        devices.set_hand(0, rest(Side::Left));
        devices.set_hand(1, rest(Side::Right));
        Ok(Self {
            devices,
            vr: None,
            scene: None,
            markers: HashMap::new(),
            fake: None,
        })
    }

    /// Runs one command. `Ok(None)` after [`Command::Stop`].
    pub fn handle(&mut self, command: Command) -> Result<Option<Value>, String> {
        // SAFETY: one thread; OpenVR is used only between `start` and drop.
        unsafe {
            Ok(Some(match command {
                Command::Start { scene } => self.start(scene)?,
                Command::Head {
                    tracked,
                    from,
                    at,
                    look_at,
                    up,
                    worn,
                } => {
                    let at = match (at, look_at) {
                        (_, Some(hand)) => self.hand_position(hand)?,
                        (Some(at), None) => at,
                        (None, None) => return Err("head needs at or look_at".into()),
                    };
                    self.set_head(tracked, from, at, up, worn)?;
                    json!({ "at": at })
                }
                Command::Hand {
                    hand,
                    tracked,
                    from,
                    at,
                    up,
                    trigger,
                    a,
                    b,
                    system,
                    stick,
                    aim_part,
                } => {
                    let pose = Hand {
                        tracked,
                        a: u32::from(a),
                        b: u32::from(b),
                        system: u32::from(system),
                        stick,
                        ..self
                            .pointing(hand, from, at, up, aim_part)?
                            .trigger(trigger)
                    };
                    self.set_hand(hand, pose)?;
                    json!({})
                }
                Command::Aim {
                    hand,
                    overlay,
                    trigger,
                    a,
                    uv,
                    stick,
                    aim_part,
                    click,
                } => {
                    let grip = |trigger| aim::Grip { trigger, a, stick };
                    if click {
                        self.aim(hand, &overlay, grip(true), uv, aim_part)?;
                        self.aim(hand, &overlay, grip(false), uv, aim_part)?
                    } else {
                        self.aim(hand, &overlay, grip(trigger), uv, aim_part)?
                    }
                }
                Command::Poses => self.poses()?,
                Command::Overlay { key } => self.overlay(&key)?,
                Command::Marker {
                    key,
                    at,
                    width,
                    color,
                } => self.marker(&key, at, width, color)?,
                Command::RemoveMarker { key } => self.remove_marker(&key)?,
                Command::Capture { path, eye } => self.capture(Path::new(&path), eye)?,
                Command::Setting { section, key, kind } => {
                    json!({ "value": self.setting(&section, &key, kind)? })
                }
                Command::SetSetting {
                    section,
                    key,
                    value,
                    kind,
                } => {
                    self.set_setting(&section, &key, &value, kind)?;
                    json!({})
                }
                Command::FakeProcess { run, exe } => self.fake_process(run, exe.as_deref())?,
                Command::Origin => self.standing_origin()?,
                Command::Stop => return Ok(None),
            }))
        }
    }

    fn session(&self) -> Result<Session, String> {
        self.vr.ok_or_else(|| "send start first".into())
    }

    /// Raw tracking space from standing space, as SteamVR has it now.
    unsafe fn raw_from_standing(&self) -> Result<Matrix, String> {
        let s = self.session()?.system;
        Ok(inverse(
            &f!(s, GetRawZeroPoseToStandingAbsoluteTrackingPose)().m,
        ))
    }

    fn settle(&self) -> Result<(), String> {
        if !self.devices.settle(5, Duration::from_secs(3)) {
            return Err("the test driver is not running frames".into());
        }
        // SteamVR passes the pose on to apps a frame or two later.
        std::thread::sleep(Duration::from_millis(100));
        Ok(())
    }

    /// Sets a hand given in standing space.
    unsafe fn set_hand(&self, side: Side, hand: Hand) -> Result<(), String> {
        let (position, rotation) = to_raw(&self.raw_from_standing()?, hand.position, hand.rotation);
        self.devices.set_hand(
            side.index(),
            Hand {
                position,
                rotation,
                ..hand
            },
        );
        self.settle()
    }

    unsafe fn set_head(
        &self,
        tracked: u32,
        from: [f32; 3],
        at: [f32; 3],
        up: Option<[f32; 3]>,
        worn: bool,
    ) -> Result<(), String> {
        let rotation = look_rotation_up(from, at, up);
        let (position, rotation) = to_raw(&self.raw_from_standing()?, from, rotation);
        self.devices.set_head(Head {
            tracked,
            position,
            rotation,
            proximity: u32::from(worn),
        });
        self.settle()
    }

    unsafe fn start(&mut self, scene: bool) -> Result<Value, String> {
        if self.vr.is_none() {
            let mut error = vr::EVRInitError_VRInitError_None;
            vr::VR_InitInternal(&mut error, vr::EVRApplicationType_VRApplication_Overlay);
            if error != vr::EVRInitError_VRInitError_None {
                return Err(format!("VR_Init: {error}"));
            }
            let session = Session {
                overlay: table(vr::IVROverlay_Version)?,
                system: table(vr::IVRSystem_Version)?,
                settings: table(vr::IVRSettings_Version)?,
            };
            self.vr = Some(session);
            if scene {
                self.scene = Some(Scene::start()?);
            }
        }
        let s = self.session()?.system;
        let until = Instant::now() + Duration::from_secs(30);
        let (left, right) = loop {
            let head = f!(s, IsTrackedDeviceConnected)(vr::k_unTrackedDeviceIndex_Hmd);
            let left = role(s, vr::ETrackedControllerRole_TrackedControllerRole_LeftHand)?;
            let right = role(
                s,
                vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
            )?;
            if let (true, Some(l), Some(r)) = (head, left, right) {
                break (l, r);
            }
            if Instant::now() > until {
                return Err("SteamVR did not bring up the virtual headset and hands".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        self.close_dashboard()?;
        Ok(json!({ "head": vr::k_unTrackedDeviceIndex_Hmd, "left": left, "right": right }))
    }

    /// SteamVR may open its dashboard a moment after start (Steam does, with no scene app),
    /// and the open dashboard covers the view and takes the controllers. The right hand's
    /// system button closes it.
    unsafe fn close_dashboard(&self) -> Result<(), String> {
        let o = self.session()?.overlay;
        let quiet = Instant::now() + Duration::from_secs(2);
        while Instant::now() < quiet && !f!(o, IsDashboardVisible)() {
            std::thread::sleep(Duration::from_millis(100));
        }
        for _ in 0..5 {
            if !f!(o, IsDashboardVisible)() {
                return Ok(());
            }
            let r = rest(Side::Right);
            self.set_hand(Side::Right, Hand { system: 1, ..r })?;
            self.set_hand(Side::Right, r)?;
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && f!(o, IsDashboardVisible)() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Err("the dashboard did not close".into())
    }

    /// The headset's and the hands' poses in standing space.
    unsafe fn poses(&self) -> Result<Value, String> {
        let s = self.session()?.system;
        let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 16];
        f!(s, GetDeviceToAbsoluteTrackingPose)(
            vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
            0.0,
            poses.as_mut_ptr(),
            poses.len() as u32,
        );
        let pose = |i: Option<u32>| {
            i.and_then(|i| poses.get(i as usize))
                .filter(|p| p.bPoseIsValid)
                .map(|p| {
                    let m = &p.mDeviceToAbsoluteTracking.m;
                    json!({ "at": origin(m), "forward": forward(m), "up": [m[0][1], m[1][1], m[2][1]] })
                })
        };
        let left = role(s, vr::ETrackedControllerRole_TrackedControllerRole_LeftHand)?;
        let right = role(
            s,
            vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
        )?;
        Ok(json!({
            "head": pose(Some(vr::k_unTrackedDeviceIndex_Hmd)),
            "left": pose(left),
            "right": pose(right),
            "worn": self.devices.head().proximity != 0,
        }))
    }

    /// Where a hand is now, in standing space.
    unsafe fn hand_position(&self, side: Side) -> Result<[f32; 3], String> {
        let s = self.session()?.system;
        let which = match side {
            Side::Left => vr::ETrackedControllerRole_TrackedControllerRole_LeftHand,
            Side::Right => vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
        };
        let index = role(s, which)?.ok_or("the hand has no device")?;
        let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 16];
        f!(s, GetDeviceToAbsoluteTrackingPose)(
            vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
            0.0,
            poses.as_mut_ptr(),
            poses.len() as u32,
        );
        let pose = poses
            .get(index as usize)
            .ok_or("device index out of range")?;
        if !pose.bPoseIsValid {
            return Err("the hand is not tracked".into());
        }
        Ok(origin(&pose.mDeviceToAbsoluteTracking.m))
    }

    /// The standing origin in raw space, as the user has it now.
    unsafe fn standing_origin(&self) -> Result<Value, String> {
        Ok(json!({ "at": origin(&self.raw_from_standing()?) }))
    }

    fn capture(&mut self, path: &Path, eye: Eye) -> Result<Value, String> {
        let eye = match eye {
            Eye::Left => 0,
            Eye::Right => 1,
        };
        let frame = self.devices.capture(eye, Duration::from_secs(3))?;
        frame
            .save_png(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(json!({
            "path": path,
            "width": frame.width,
            "height": frame.height,
            "mean": frame.mean(None),
            "center": frame.mean(Some([0.4, 0.4, 0.2, 0.2])),
        }))
    }

    fn fake_process(&mut self, run: bool, exe: Option<&str>) -> Result<Value, String> {
        if let Some(mut child) = self.fake.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !run {
            return Ok(json!({}));
        }
        let exe = PathBuf::from(exe.ok_or("fake_process needs exe")?);
        copy_self(&exe)?;
        let child = Process::new(&exe)
            .arg("idle")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        let pid = child.id();
        self.fake = Some(child);
        Ok(json!({ "pid": pid }))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.fake_process(false, None);
        self.remove_markers();
        self.scene = None;
        if self.vr.take().is_some() {
            // SAFETY: the session opened in `start`; nothing uses its tables after this.
            unsafe { vr::VR_ShutdownInternal() };
        }
    }
}

unsafe fn role(s: System, role: vr::ETrackedControllerRole) -> Result<Option<u32>, String> {
    let i = f!(s, GetTrackedDeviceIndexForControllerRole)(role);
    Ok((i != vr::k_unTrackedDeviceIndexInvalid).then_some(i))
}

/// Copies the rig's own executable to `exe` (the stand-in runs it with `idle`).
fn copy_self(exe: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(dir) = exe.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&me, exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(())
}

/// The rigid transform at `p` with no rotation.
fn at(p: [f32; 3]) -> Matrix {
    matrix_of([1.0, 0.0, 0.0, 0.0], p)
}
