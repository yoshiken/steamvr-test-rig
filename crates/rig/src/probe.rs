//! What an app gets through SteamVR Input: the stand-in app (`scene-app --report FILE`)
//! loads an action manifest with an action for every input of an Index controller, a Vive
//! wand and a waist tracker, as an app built on SteamVR Input (Unity's SteamVR Plugin among
//! them) would, and writes what the actions read to `FILE` as JSON every few frames. A test
//! moves the virtual devices and reads that the app saw it.
//!
//! The report:
//!
//! ```json
//! {"frame": 120,
//!  "left": {"trigger": 0.5, "trigger_click": false, …, "stick": [0, 0], "pose": {"active": true, "at": [x, y, z]}},
//!  "right": {…},
//!  "skeleton": {"left": {"active": true, "curl": [5 fingers], "tips": [5 × [x, y, z]]}, "right": {…}},
//!  "waist": {"active": false, "at": null},
//!  "haptics": 12}
//! ```

use serde_json::{json, Value};

/// The action set.
pub const SET: &str = "/actions/probe";

/// The boolean actions, read per hand.
pub const BOOLEANS: [&str; 12] = [
    "trigger_click",
    "trigger_touch",
    "a",
    "a_touch",
    "b",
    "b_touch",
    "stick_click",
    "stick_touch",
    "pad_touch",
    "pad_click",
    "grip_click",
    "menu",
];
/// The one-axis actions, read per hand.
pub const AXES: [&str; 2] = ["trigger", "grip"];
/// The two-axis actions, read per hand.
pub const PLANES: [&str; 2] = ["stick", "pad"];

fn action(name: &str) -> String {
    format!("{SET}/in/{name}")
}

/// `actions.json`: every action, and the default bindings for each controller type.
pub fn manifest() -> Value {
    let mut actions: Vec<Value> = Vec::new();
    for b in BOOLEANS {
        actions.push(json!({ "name": action(b), "type": "boolean" }));
    }
    for a in AXES {
        actions.push(json!({ "name": action(a), "type": "vector1" }));
    }
    for p in PLANES {
        actions.push(json!({ "name": action(p), "type": "vector2" }));
    }
    actions.push(json!({ "name": action("pose"), "type": "pose" }));
    actions.push(json!({ "name": action("waist"), "type": "pose" }));
    for side in ["left", "right"] {
        actions.push(json!({
            "name": action(&format!("skeleton_{side}")),
            "type": "skeleton",
            "skeleton": format!("/skeleton/hand/{side}"),
        }));
    }
    actions.push(json!({ "name": format!("{SET}/out/haptic"), "type": "vibration" }));
    json!({
        "actions": actions,
        "action_sets": [{ "name": SET, "usage": "single" }],
        "default_bindings": [
            { "controller_type": "knuckles", "binding_url": "bindings_knuckles.json" },
            { "controller_type": "vive_controller", "binding_url": "bindings_vive_controller.json" },
            { "controller_type": "vive_tracker_waist", "binding_url": "bindings_vive_tracker_waist.json" },
        ],
        "localization": [],
    })
}

/// One input source of a binding: `inputs` maps the source's inputs to actions.
fn source(hand: &str, input: &str, mode: &str, inputs: &[(&str, &str)]) -> Value {
    let inputs: serde_json::Map<String, Value> = inputs
        .iter()
        .map(|(i, a)| ((*i).to_string(), json!({ "output": action(a) })))
        .collect();
    json!({ "path": format!("/user/hand/{hand}/input/{input}"), "mode": mode, "inputs": inputs })
}

/// The default bindings for `controller_type` (`knuckles`, `vive_controller`,
/// `vive_tracker_waist`).
pub fn bindings(controller_type: &str) -> Value {
    let mut sources = Vec::new();
    let mut poses = Vec::new();
    let mut skeleton = Vec::new();
    let mut haptics = Vec::new();
    let hands = ["left", "right"];
    match controller_type {
        "knuckles" => {
            for h in hands {
                sources.push(source(
                    h,
                    "trigger",
                    "trigger",
                    &[
                        ("pull", "trigger"),
                        ("click", "trigger_click"),
                        ("touch", "trigger_touch"),
                    ],
                ));
                sources.push(source(
                    h,
                    "a",
                    "button",
                    &[("click", "a"), ("touch", "a_touch")],
                ));
                sources.push(source(
                    h,
                    "b",
                    "button",
                    &[("click", "b"), ("touch", "b_touch")],
                ));
                sources.push(source(
                    h,
                    "thumbstick",
                    "joystick",
                    &[
                        ("position", "stick"),
                        ("click", "stick_click"),
                        ("touch", "stick_touch"),
                    ],
                ));
                sources.push(source(
                    h,
                    "trackpad",
                    "trackpad",
                    &[
                        ("position", "pad"),
                        ("touch", "pad_touch"),
                        ("click", "pad_click"),
                    ],
                ));
                sources.push(source(
                    h,
                    "grip",
                    "trigger",
                    &[("pull", "grip"), ("click", "grip_click")],
                ));
                skeleton.push(json!({
                    "output": action(&format!("skeleton_{h}")),
                    "path": format!("/user/hand/{h}/input/skeleton/{h}"),
                }));
            }
        }
        "vive_controller" => {
            for h in hands {
                sources.push(source(
                    h,
                    "trigger",
                    "trigger",
                    &[("pull", "trigger"), ("click", "trigger_click")],
                ));
                sources.push(source(
                    h,
                    "trackpad",
                    "trackpad",
                    &[
                        ("position", "pad"),
                        ("touch", "pad_touch"),
                        ("click", "pad_click"),
                    ],
                ));
                sources.push(source(h, "grip", "button", &[("click", "grip_click")]));
                sources.push(source(
                    h,
                    "application_menu",
                    "button",
                    &[("click", "menu")],
                ));
                skeleton.push(json!({
                    "output": action(&format!("skeleton_{h}")),
                    "path": format!("/user/hand/{h}/input/skeleton/{h}"),
                }));
            }
        }
        "vive_tracker_waist" => {
            poses.push(json!({ "output": action("waist"), "path": "/user/waist/pose/raw" }));
        }
        _ => {}
    }
    if controller_type != "vive_tracker_waist" {
        for h in hands {
            poses.push(
                json!({ "output": action("pose"), "path": format!("/user/hand/{h}/pose/raw") }),
            );
            haptics.push(json!({
                "output": format!("{SET}/out/haptic"),
                "path": format!("/user/hand/{h}/output/haptic"),
            }));
        }
    }
    json!({
        "controller_type": controller_type,
        "bindings": { SET: {
            "sources": sources,
            "poses": poses,
            "skeleton": skeleton,
            "haptics": haptics,
        }},
    })
}

/// Writes the manifest and its bindings into `dir`; the manifest's path.
pub fn write_manifest(dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    for t in ["knuckles", "vive_controller", "vive_tracker_waist"] {
        let text = serde_json::to_string_pretty(&bindings(t)).map_err(std::io::Error::other)?;
        std::fs::write(dir.join(format!("bindings_{t}.json")), text)?;
    }
    let path = dir.join("actions.json");
    let text = serde_json::to_string_pretty(&manifest()).map_err(std::io::Error::other)?;
    std::fs::write(&path, text)?;
    Ok(path)
}

#[cfg(windows)]
pub(crate) use reader::Probe;

#[cfg(windows)]
mod reader {
    use std::ffi::CString;
    use std::path::{Path, PathBuf};

    use openvr_bindings as vr;
    use serde_json::{json, Map, Value};

    use super::{action, write_manifest, AXES, BOOLEANS, PLANES, SET};

    type Input = &'static vr::VR_IVRInput_FnTable;

    fn c(s: &str) -> CString {
        CString::new(s).unwrap_or_default()
    }

    /// The stand-in app's SteamVR Input: its actions, read each frame and reported.
    pub(crate) struct Probe {
        input: Input,
        set: u64,
        hands: [u64; 2],
        booleans: Vec<(&'static str, u64)>,
        axes: Vec<(&'static str, u64)>,
        planes: Vec<(&'static str, u64)>,
        pose: u64,
        waist: u64,
        skeletons: [u64; 2],
        haptic: u64,
        report: PathBuf,
        frame: u64,
        haptics: u64,
    }

    impl Probe {
        /// Loads the manifest (written next to `report`).
        pub(crate) unsafe fn new(report: &Path) -> Result<Self, String> {
            let input = crate::session::table::<vr::VR_IVRInput_FnTable>(vr::IVRInput_Version)?;
            let dir = report
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .join("probe-actions");
            let manifest = write_manifest(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let manifest = std::path::absolute(manifest).map_err(|e| e.to_string())?;
            let set_manifest = input
                .SetActionManifestPath
                .ok_or("no SetActionManifestPath")?;
            let e = set_manifest(c(&manifest.to_string_lossy()).as_ptr().cast_mut());
            if e != 0 {
                return Err(format!("action manifest: input error {e}"));
            }
            let get_set = input.GetActionSetHandle.ok_or("no GetActionSetHandle")?;
            let get_action = input.GetActionHandle.ok_or("no GetActionHandle")?;
            let get_source = input
                .GetInputSourceHandle
                .ok_or("no GetInputSourceHandle")?;
            let handle = |name: &str| {
                let mut h = 0;
                get_action(c(name).as_ptr().cast_mut(), &mut h);
                h
            };
            let source = |path: &str| {
                let mut h = 0;
                get_source(c(path).as_ptr().cast_mut(), &mut h);
                h
            };
            let mut set = 0;
            get_set(c(SET).as_ptr().cast_mut(), &mut set);
            Ok(Self {
                input,
                set,
                hands: [source("/user/hand/left"), source("/user/hand/right")],
                booleans: BOOLEANS.iter().map(|b| (*b, handle(&action(b)))).collect(),
                axes: AXES.iter().map(|a| (*a, handle(&action(a)))).collect(),
                planes: PLANES.iter().map(|p| (*p, handle(&action(p)))).collect(),
                pose: handle(&action("pose")),
                waist: handle(&action("waist")),
                skeletons: [
                    handle(&action("skeleton_left")),
                    handle(&action("skeleton_right")),
                ],
                haptic: handle(&format!("{SET}/out/haptic")),
                report: report.to_path_buf(),
                frame: 0,
                haptics: 0,
            })
        }

        /// Asks the right hand to vibrate through the haptic action (0.05 s, 100 Hz, half
        /// strength).
        pub(crate) unsafe fn vibrate_right(&mut self) {
            if let Some(f) = self.input.TriggerHapticVibrationAction {
                if f(self.haptic, 0.0, 0.05, 100.0, 0.5, self.hands[1]) == 0 {
                    self.haptics += 1;
                }
            }
        }

        /// Reads the actions; every few frames, writes the report.
        pub(crate) unsafe fn tick(&mut self) {
            let Some(update) = self.input.UpdateActionState else {
                return;
            };
            let mut active = vr::VRActiveActionSet_t {
                ulActionSet: self.set,
                ulRestrictedToDevice: vr::k_ulInvalidInputValueHandle,
                ulSecondaryActionSet: vr::k_ulInvalidInputValueHandle,
                unPadding: 0,
                nPriority: 0,
            };
            update(
                &mut active,
                std::mem::size_of::<vr::VRActiveActionSet_t>() as u32,
                1,
            );
            self.frame += 1;
            if !self.frame.is_multiple_of(3) {
                return;
            }
            let report = self.read();
            let part = self.report.with_extension("json.part");
            if std::fs::write(&part, report.to_string()).is_ok() {
                let _ = std::fs::rename(&part, &self.report);
            }
        }

        unsafe fn read(&self) -> Value {
            let i = self.input;
            let hand = |h: u64| -> Value {
                let mut m = Map::new();
                if let Some(get) = i.GetDigitalActionData {
                    for (name, a) in &self.booleans {
                        let mut d = std::mem::zeroed::<vr::InputDigitalActionData_t>();
                        get(
                            *a,
                            &mut d,
                            size_of::<vr::InputDigitalActionData_t>() as u32,
                            h,
                        );
                        m.insert((*name).into(), json!(d.bActive && d.bState));
                    }
                }
                if let Some(get) = i.GetAnalogActionData {
                    for (name, a) in &self.axes {
                        let mut d = std::mem::zeroed::<vr::InputAnalogActionData_t>();
                        get(
                            *a,
                            &mut d,
                            size_of::<vr::InputAnalogActionData_t>() as u32,
                            h,
                        );
                        m.insert((*name).into(), json!(round(d.x)));
                    }
                    for (name, a) in &self.planes {
                        let mut d = std::mem::zeroed::<vr::InputAnalogActionData_t>();
                        get(
                            *a,
                            &mut d,
                            size_of::<vr::InputAnalogActionData_t>() as u32,
                            h,
                        );
                        m.insert((*name).into(), json!([round(d.x), round(d.y)]));
                    }
                }
                m.insert("pose".into(), self.pose_of(self.pose, h));
                Value::Object(m)
            };
            let skeleton = |a: u64| -> Value {
                let mut d = std::mem::zeroed::<vr::InputSkeletalActionData_t>();
                let active = i.GetSkeletalActionData.is_some_and(|get| {
                    get(a, &mut d, size_of::<vr::InputSkeletalActionData_t>() as u32) == 0
                        && d.bActive
                });
                let mut s = std::mem::zeroed::<vr::VRSkeletalSummaryData_t>();
                let curl = i.GetSkeletalSummaryData.and_then(|get| {
                    (get(a, vr::EVRSummaryType_VRSummaryType_FromDevice, &mut s) == 0)
                        .then(|| s.flFingerCurl.map(round))
                });
                // Where the fingertips are in the hand's space, as an app that draws the hand
                // reads them.
                let mut bones = [std::mem::zeroed::<vr::VRBoneTransform_t>(); 31];
                let tips = i.GetSkeletalBoneData.and_then(|get| {
                    (get(
                        a,
                        vr::EVRSkeletalTransformSpace_VRSkeletalTransformSpace_Model,
                        vr::EVRSkeletalMotionRange_VRSkeletalMotionRange_WithoutController,
                        bones.as_mut_ptr(),
                        31,
                    ) == 0)
                        .then(|| {
                            (0..5)
                                .map(|d| {
                                    let p = bones[crate::skeleton::tip(d)].position.v;
                                    [round(p[0]), round(p[1]), round(p[2])]
                                })
                                .collect::<Vec<_>>()
                        })
                });
                json!({ "active": active, "curl": curl, "tips": tips })
            };
            json!({
                "frame": self.frame,
                "left": hand(self.hands[0]),
                "right": hand(self.hands[1]),
                "skeleton": { "left": skeleton(self.skeletons[0]), "right": skeleton(self.skeletons[1]) },
                "waist": self.pose_of(self.waist, vr::k_ulInvalidInputValueHandle),
                "haptics": self.haptics,
            })
        }

        unsafe fn pose_of(&self, action: u64, restrict: u64) -> Value {
            let Some(get) = self.input.GetPoseActionDataForNextFrame else {
                return Value::Null;
            };
            let mut d = std::mem::zeroed::<vr::InputPoseActionData_t>();
            get(
                action,
                vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
                &mut d,
                size_of::<vr::InputPoseActionData_t>() as u32,
                restrict,
            );
            let valid = d.bActive && d.pose.bPoseIsValid;
            let m = &d.pose.mDeviceToAbsoluteTracking.m;
            json!({
                "active": d.bActive,
                "at": valid.then(|| [round(m[0][3]), round(m[1][3]), round(m[2][3])]),
            })
        }
    }

    /// Three decimals: enough for a test, and the report stays readable.
    fn round(v: f32) -> f32 {
        (v * 1000.0).round() / 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(b: &Value) -> Vec<String> {
        let set = &b["bindings"][SET];
        let mut out = Vec::new();
        for s in set["sources"].as_array().unwrap() {
            for i in s["inputs"].as_object().unwrap().values() {
                out.push(i["output"].as_str().unwrap().to_string());
            }
        }
        for kind in ["poses", "skeleton", "haptics"] {
            for p in set[kind].as_array().unwrap() {
                out.push(p["output"].as_str().unwrap().to_string());
            }
        }
        out
    }

    #[test]
    fn every_bound_action_is_in_the_manifest() {
        let names: Vec<String> = manifest()["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap().to_string())
            .collect();
        for t in ["knuckles", "vive_controller", "vive_tracker_waist"] {
            let b = bindings(t);
            assert_eq!(b["controller_type"], t);
            for o in outputs(&b) {
                assert!(
                    names.contains(&o),
                    "{t} binds {o}, which the manifest lacks"
                );
            }
        }
        // Each controller type has a binding file in the manifest.
        let defaults = manifest()["default_bindings"].as_array().unwrap().len();
        assert_eq!(defaults, 3);
    }

    #[test]
    fn each_controller_binds_what_it_has() {
        let index = outputs(&bindings("knuckles"));
        let vive = outputs(&bindings("vive_controller"));
        for a in [
            "a",
            "b_touch",
            "stick",
            "stick_click",
            "trigger_touch",
            "grip",
        ] {
            assert!(index.contains(&action(a)), "Index binds {a}");
            assert!(!vive.contains(&action(a)), "a Vive wand has no {a}");
        }
        assert!(vive.contains(&action("menu")) && !index.contains(&action("menu")));
        for both in [
            "trigger",
            "trigger_click",
            "pad",
            "pad_click",
            "grip_click",
            "pose",
        ] {
            assert!(
                index.contains(&action(both)) && vive.contains(&action(both)),
                "{both}"
            );
        }
        // Both hands.
        assert_eq!(index.iter().filter(|o| **o == action("trigger")).count(), 2);
        assert_eq!(outputs(&bindings("vive_tracker_waist")), [action("waist")]);
    }

    #[test]
    fn the_manifest_and_bindings_are_written_together() {
        let dir =
            std::env::temp_dir().join(format!("steamvr-test-rig-probe-{}", std::process::id()));
        let path = write_manifest(&dir).unwrap();
        let m: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for d in m["default_bindings"].as_array().unwrap() {
            assert!(dir.join(d["binding_url"].as_str().unwrap()).exists(), "{d}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
