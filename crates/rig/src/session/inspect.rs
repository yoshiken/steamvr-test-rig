//! Reading what SteamVR is doing: `state`, `wait`, `logs`, `haptics`; and the launched app.

use std::collections::BTreeMap;
use std::ffi::{c_char, CStr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use openvr_bindings as vr;
use serde_json::{json, Map, Value};

use super::app::{exe_of, App};
use super::{f, role, Rig, System};
use crate::command::Command;
use crate::geometry::origin;
use crate::image::Frame;
use crate::{logs, predicate};

/// How often `wait` asks again.
const POLL: Duration = Duration::from_millis(50);

/// A string property of device `i`, if it has one.
pub(super) unsafe fn string_prop(
    s: System,
    i: u32,
    prop: vr::ETrackedDeviceProperty,
) -> Option<String> {
    let get = s.GetStringTrackedDeviceProperty?;
    let mut buf = [0 as c_char; 256];
    let mut e = 0;
    get(i, prop, buf.as_mut_ptr(), buf.len() as u32, &mut e);
    (e == vr::ETrackedPropertyError_TrackedProp_Success)
        .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
}

fn class_name(class: vr::ETrackedDeviceClass) -> &'static str {
    match class {
        vr::ETrackedDeviceClass_TrackedDeviceClass_HMD => "hmd",
        vr::ETrackedDeviceClass_TrackedDeviceClass_Controller => "controller",
        vr::ETrackedDeviceClass_TrackedDeviceClass_GenericTracker => "tracker",
        vr::ETrackedDeviceClass_TrackedDeviceClass_TrackingReference => "tracking_reference",
        vr::ETrackedDeviceClass_TrackedDeviceClass_DisplayRedirect => "display_redirect",
        _ => "other",
    }
}

impl Rig {
    /// Every connected device: index, class, hand role, names, and where it is.
    pub(super) unsafe fn connected_devices(&self) -> Result<Vec<Value>, String> {
        let s = self.session()?.system;
        let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 64];
        f!(s, GetDeviceToAbsoluteTrackingPose)(
            vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
            0.0,
            poses.as_mut_ptr(),
            poses.len() as u32,
        );
        let left = role(s, vr::ETrackedControllerRole_TrackedControllerRole_LeftHand)?;
        let right = role(
            s,
            vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
        )?;
        let mut out = Vec::new();
        for i in 0..vr::k_unMaxTrackedDeviceCount {
            if !f!(s, IsTrackedDeviceConnected)(i) {
                continue;
            }
            let p = |prop| string_prop(s, i, prop);
            let pose = &poses[i as usize];
            let hand = if Some(i) == left {
                Some("left")
            } else if Some(i) == right {
                Some("right")
            } else {
                None
            };
            out.push(json!({
                "index": i,
                "class": class_name(f!(s, GetTrackedDeviceClass)(i)),
                "hand": hand,
                "serial": p(vr::ETrackedDeviceProperty_Prop_SerialNumber_String),
                "model": p(vr::ETrackedDeviceProperty_Prop_ModelNumber_String),
                "manufacturer": p(vr::ETrackedDeviceProperty_Prop_ManufacturerName_String),
                "tracking_system": p(vr::ETrackedDeviceProperty_Prop_TrackingSystemName_String),
                "controller_type": p(vr::ETrackedDeviceProperty_Prop_ControllerType_String),
                "tracked": pose.bPoseIsValid,
                "at": pose.bPoseIsValid.then(|| origin(&pose.mDeviceToAbsoluteTracking.m)),
            }));
        }
        Ok(out)
    }

    pub(super) unsafe fn state(&mut self) -> Result<Value, String> {
        self.pump()?;
        let session = self.session()?;
        let scene_pid = f!(session.applications, GetCurrentSceneProcessId)();
        let scene = (scene_pid != 0).then(|| {
            json!({
                "pid": scene_pid,
                "exe": exe_of(scene_pid),
                "launched": self.app.as_ref().is_some_and(|a| a.owns(scene_pid)),
                "rig": self.scene.as_ref().is_some_and(|s| s.pid() == scene_pid),
            })
        });
        Ok(json!({
            "dashboard": f!(session.overlay, IsDashboardVisible)(),
            "scene": scene,
            "app": self.app.as_mut().map(App::status),
            "devices": self.connected_devices()?,
        }))
    }

    pub(super) fn wait(
        &mut self,
        query: Command,
        until: &Map<String, Value>,
        timeout: Duration,
    ) -> Result<Value, String> {
        if !query.is_query() {
            return Err(
                "wait repeats poses, overlay, setting, capture, compare, state, haptics, logs or events".into(),
            );
        }
        predicate::validate(until)?;
        let start = Instant::now();
        loop {
            let last = match self.handle(query.clone()) {
                Ok(Some(mut answer)) => {
                    if predicate::check(&answer, until)? {
                        answer["waited_ms"] = (start.elapsed().as_millis() as u64).into();
                        return Ok(answer);
                    }
                    answer
                }
                Ok(None) => return Err("wait cannot repeat stop".into()),
                Err(e) => json!({ "error": e }),
            };
            if start.elapsed() >= timeout {
                return Err(format!(
                    "waited {} ms and {} never held; the last answer: {last}",
                    timeout.as_millis(),
                    Value::Object(until.clone())
                ));
            }
            std::thread::sleep(POLL);
        }
    }

    /// The last `lines` lines of SteamVR's logs and the launched app's.
    pub fn log_tails(&self, lines: usize) -> Value {
        let tail = |name: &str| {
            self.logs
                .as_ref()
                .map(|dir| logs::tail(&dir.join(name), lines))
                .unwrap_or_default()
        };
        json!({
            "vrserver": tail("vrserver.txt"),
            "vrcompositor": tail("vrcompositor.txt"),
            "app": self.app.as_ref().map(|a| logs::tail(a.log(), lines)),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn compare(
        &mut self,
        expected: &Path,
        actual: Option<&Path>,
        eye: u32,
        path: Option<&Path>,
        threshold: u8,
        regions: &[[f32; 4]],
        diff: Option<&Path>,
        timeout: Duration,
    ) -> Result<Value, String> {
        let load = |p: &Path| Frame::load_png(p).map_err(|e| format!("{}: {e}", p.display()));
        let want = load(expected)?;
        let got = match actual {
            Some(p) => load(p)?,
            None => {
                let frame = self.devices.capture(eye, timeout)?;
                if let Some(p) = path {
                    frame
                        .save_png(p)
                        .map_err(|e| format!("{}: {e}", p.display()))?;
                }
                frame
            }
        };
        let one = |region| -> Result<Value, String> {
            let d = got.difference(&want, threshold, region)?;
            Ok(json!({ "mean_delta": d.mean_delta, "changed": d.changed }))
        };
        let mut answer = one(None)?;
        answer["regions"] = regions
            .iter()
            .map(|&r| one(Some(r)))
            .collect::<Result<Vec<_>, _>>()?
            .into();
        if let Some(p) = diff {
            got.difference_image(&want, threshold)
                .save_png(p)
                .map_err(|e| format!("{}: {e}", p.display()))?;
        }
        answer["diff"] = json!(diff);
        answer["width"] = got.width.into();
        answer["height"] = got.height.into();
        Ok(answer)
    }

    pub(super) fn haptics(&self) -> Value {
        let [l, r] = self.devices.haptics();
        let one = |h: crate::Haptic| {
            json!({
                "count": h.count,
                "duration": h.duration,
                "frequency": h.frequency,
                "amplitude": h.amplitude,
            })
        };
        json!({ "left": one(l), "right": one(r) })
    }

    pub(super) fn launch(
        &mut self,
        exe: &str,
        args: &[String],
        cwd: Option<&str>,
        env: &BTreeMap<String, String>,
        log: Option<&str>,
    ) -> Result<Value, String> {
        // One at a time.
        self.app = None;
        let log = log.map_or_else(
            || self.logs.clone().unwrap_or_default().join("app.txt"),
            PathBuf::from,
        );
        let app = App::launch(exe, args, cwd, env, Path::new(&log))?;
        let answer = json!({ "pid": app.pid(), "log": app.log() });
        self.app = Some(app);
        Ok(answer)
    }
}
