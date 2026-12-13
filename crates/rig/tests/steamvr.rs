//! Against a real SteamVR (isolated by the rig): `cargo test -- --ignored`. Needs Windows
//! with SteamVR installed and closed. Built with `cargo build --workspace` first, so the
//! driver DLL sits next to the rig.
#![allow(
    clippy::unwrap_used,
    clippy::too_many_lines,
    clippy::cognitive_complexity
)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};

/// One SteamVR at a time: tests take turns.
static STEAMVR: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    STEAMVR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Rig {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Rig {
    fn serve(root: &str) -> (Self, Value) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_steamvr-test-rig"))
            .args(["serve", "--root", root, "--render", "320x320"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let ready: Value = serde_json::from_str(&line).expect("a ready line");
        assert_eq!(ready["ready"], true, "{line}");
        (
            Self {
                child,
                stdin,
                stdout,
                next: 0,
            },
            ready,
        )
    }

    /// Sends a command and returns its answer (skipping whatever else OpenVR printed).
    fn send(&mut self, mut command: Value) -> Value {
        self.next += 1;
        command["id"] = self.next.into();
        writeln!(self.stdin, "{command}").unwrap();
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "the rig quit"
            );
            if let Ok(answer) = serde_json::from_str::<Value>(&line) {
                if answer["id"] == self.next {
                    return answer;
                }
            }
        }
    }

    fn ok(&mut self, command: Value) -> Value {
        let answer = self.send(command.clone());
        assert_eq!(answer["ok"], true, "{command} → {answer}");
        answer
    }

    fn device(state: &Value, f: impl Fn(&Value) -> bool) -> &Value {
        state["devices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| f(d))
            .unwrap_or_else(|| panic!("no such device: {state}"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, r#"{{"cmd":"stop"}}"#);
        let _ = self.child.wait();
    }
}

fn is_red(c: &Value) -> bool {
    let c: Vec<u64> = c
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    c[0] > 150 && c[1] < 80 && c[2] < 80
}

#[test]
#[ignore = "starts a real (isolated) SteamVR"]
fn the_headset_moves_and_the_capture_shows_what_it_looks_at() {
    let _turn = one_at_a_time();
    let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/steamvr");
    let shots = concat!(env!("CARGO_TARGET_TMPDIR"), "/shots");
    let (mut rig, ready) = Rig::serve(root);
    assert_eq!(ready["protocol"], 1, "{ready}");
    assert!(ready["env"]["VR_PATHREG_OVERRIDE"]
        .as_str()
        .unwrap()
        .contains("steamvr"));

    let start = rig.ok(json!({ "cmd": "start", "trackers": ["waist"] }));
    assert_eq!(start["head"], 0, "{start}");

    // A red square 1 m ahead at eye height.
    rig.ok(
        json!({ "cmd": "marker", "key": "it.red", "at": [0, 1.6, -1], "color": [255, 0, 0, 255] }),
    );

    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    let fwd = poses["head"]["forward"].as_array().unwrap();
    assert!(fwd[2].as_f64().unwrap() < -0.99, "{poses}");
    let ahead = rig.ok(json!({ "cmd": "capture", "path": format!("{shots}/ahead.png") }));
    // The render size asked for.
    assert_eq!(
        (ahead["width"].as_u64(), ahead["height"].as_u64()),
        (Some(320), Some(320)),
        "{ahead}"
    );
    assert!(is_red(&ahead["center"]), "looking at the marker: {ahead}");
    // Around it, the rig's own scene: plain gray.
    assert_eq!(ahead["mean"].as_array().unwrap().len(), 3);

    // Turned around, the marker is behind.
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, 1] }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    assert!(
        poses["head"]["forward"][2].as_f64().unwrap() > 0.99,
        "{poses}"
    );
    let behind = rig.ok(json!({ "cmd": "capture", "path": format!("{shots}/behind.png") }));
    assert!(!is_red(&behind["center"]), "looking away: {behind}");

    // Walked to the side and looking at it again: still red in the middle.
    rig.ok(json!({ "cmd": "head", "from": [0.5, 1.6, 0], "at": [0, 1.6, -1] }));
    let side =
        rig.ok(json!({ "cmd": "capture", "path": format!("{shots}/side.png"), "eye": "right" }));
    assert!(is_red(&side["center"]), "from the side: {side}");

    // A hand aims at the marker.
    let aim = rig.ok(json!({ "cmd": "aim", "hand": "right", "overlay": "it.red" }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    let near = (0..3).all(|i| {
        (poses["right"]["at"][i].as_f64().unwrap() - aim["from"][i].as_f64().unwrap()).abs() < 1e-3
    });
    assert!(near, "{poses} {aim}");

    look_at_the_wrist(&mut rig);

    // A click: pull and let go, pointing at the marker.
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
    rig.ok(json!({ "cmd": "aim", "hand": "right", "overlay": "it.red", "click": true, "aim_part": true }));

    // Taken off: the proximity sensor says so.
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1], "worn": false }));
    assert_eq!(rig.ok(json!({ "cmd": "poses" }))["worn"], false);

    // Settings round-trip.
    rig.ok(json!({ "cmd": "set_setting", "section": "steamvr", "key": "colorGainR", "value": 0.9, "kind": "float" }));
    let gain = rig.ok(json!({ "cmd": "setting", "section": "steamvr", "key": "colorGainR" }));
    assert!(
        (gain["value"].as_f64().unwrap() - 0.9).abs() < 1e-6,
        "{gain}"
    );

    named_like_real_hardware(&mut rig);
    waits_and_regions(&mut rig, shots);
    golden_pictures(&mut rig, shots);
    controllers_and_trackers(&mut rig);
    dashboard_events(&mut rig);

    rig.ok(json!({ "cmd": "remove_marker", "key": "it.red" }));
    assert_eq!(
        rig.ok(json!({ "cmd": "overlay", "key": "it.red" }))["exists"],
        false
    );
    // An error says what SteamVR logged last.
    let failed = rig.send(json!({ "cmd": "aim", "hand": "right", "overlay": "it.none" }));
    assert_eq!(failed["ok"], false, "{failed}");
    assert!(
        !failed["logs"]["vrserver"].as_array().unwrap().is_empty(),
        "{failed}"
    );
}

/// The devices carry the names real hardware has, and `state` shows them.
fn named_like_real_hardware(rig: &mut Rig) {
    let state = rig.ok(json!({ "cmd": "state" }));
    assert_eq!(state["dashboard"], false, "{state}");
    assert_eq!(state["scene"]["rig"], true, "the rig's scene app: {state}");
    assert_eq!(state["app"], Value::Null);
    let hmd = Rig::device(&state, |d| d["class"] == "hmd");
    assert_eq!(hmd["tracking_system"], "lighthouse", "{hmd}");
    assert_eq!(hmd["model"], "Index", "{hmd}");
    let left = Rig::device(&state, |d| d["hand"] == "left");
    assert_eq!(left["controller_type"], "knuckles", "{left}");
    assert!(
        left["model"].as_str().unwrap().contains("Knuckles"),
        "{left}"
    );
    assert_eq!(left["tracking_system"], "lighthouse", "{left}");
}

/// `wait` repeats a query until it holds; captures average boxes.
fn waits_and_regions(rig: &mut Rig, shots: &str) {
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
    let shown = rig.ok(json!({
        "cmd": "wait",
        "query": { "cmd": "capture", "regions": [[0.45, 0.45, 0.1, 0.1], [0.0, 0.0, 0.1, 0.1]] },
        "until": { "regions.0": { "within": [[255, 0, 0], 40] }, "regions.1": { "within": [[40, 40, 40], 10] } },
        "timeout_ms": 5000,
    }));
    assert!(shown["path"].is_null(), "no PNG asked for: {shown}");
    assert!(shown["waited_ms"].as_u64().is_some(), "{shown}");
    let gone = rig.send(json!({
        "cmd": "wait",
        "query": { "cmd": "overlay", "key": "it.red" },
        "until": { "exists": false },
        "timeout_ms": 300,
    }));
    assert_eq!(gone["ok"], false, "the marker stays: {gone}");
    assert!(
        gone["error"].as_str().unwrap().contains("never held"),
        "{gone}"
    );
    let refused = rig.send(json!({ "cmd": "wait", "query": { "cmd": "kill" }, "until": {} }));
    assert_eq!(refused["ok"], false, "{refused}");
    let logs = rig.ok(json!({ "cmd": "logs", "lines": 5 }));
    assert_eq!(logs["vrserver"].as_array().unwrap().len(), 5, "{logs}");
    let _ = shots;
}

/// A capture matches a golden picture of the same view, and not of another.
fn golden_pictures(rig: &mut Rig, shots: &str) {
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
    let golden = format!("{shots}/golden.png");
    rig.ok(json!({ "cmd": "capture", "path": golden }));
    let same =
        rig.ok(json!({ "cmd": "compare", "expected": golden, "regions": [[0.4, 0.4, 0.2, 0.2]] }));
    assert!(same["changed"].as_f64().unwrap() < 0.01, "{same}");
    assert!(
        same["regions"][0]["mean_delta"].as_f64().unwrap() < 2.0,
        "{same}"
    );
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, 1] }));
    let diff = format!("{shots}/golden-diff.png");
    let other = rig.ok(json!({ "cmd": "compare", "expected": golden, "diff": diff, "path": format!("{shots}/turned.png") }));
    assert!(
        other["changed"].as_f64().unwrap() > 0.05,
        "the marker is gone: {other}"
    );
    assert!(std::path::Path::new(&diff).exists(), "{other}");
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
}

/// The system button opens and closes the dashboard, and the events say so.
fn dashboard_events(rig: &mut Rig) {
    let before = rig.ok(json!({ "cmd": "events" }))["last"].as_u64().unwrap();
    let press = json!({ "cmd": "hand", "hand": "right", "from": [0.2, 1.0, -0.3], "at": [0.2, 1.0, -1.3], "system": true });
    let release =
        json!({ "cmd": "hand", "hand": "right", "from": [0.2, 1.0, -0.3], "at": [0.2, 1.0, -1.3] });
    rig.ok(press.clone());
    rig.ok(release.clone());
    let opened = rig.ok(json!({
        "cmd": "wait", "query": { "cmd": "events", "since": before },
        "until": { "types": { "contains": "DashboardActivated" } }, "timeout_ms": 10000,
    }));
    assert!(opened["last"].as_u64().unwrap() > before, "{opened}");
    assert_eq!(rig.ok(json!({ "cmd": "state" }))["dashboard"], true);
    rig.ok(press);
    rig.ok(release);
    rig.ok(json!({
        "cmd": "wait", "query": { "cmd": "state" }, "until": { "dashboard": false }, "timeout_ms": 10000,
    }));
}

/// The hands become Vive wands and back; a tracker joins with a role.
fn controllers_and_trackers(rig: &mut Rig) {
    let vive = rig.ok(json!({ "cmd": "controllers", "type": "vive" }));
    let state = rig.ok(json!({ "cmd": "state" }));
    let right = Rig::device(&state, |d| d["hand"] == "right");
    assert_eq!(right["controller_type"], "vive_controller", "{state}");
    assert_eq!(right["index"], vive["right"], "{vive}");
    assert_eq!(right["manufacturer"], "HTC", "{right}");
    // A Vive wand points too.
    rig.ok(json!({ "cmd": "hand", "hand": "right", "from": [0.2, 1.2, -0.3], "at": [0.2, 1.2, -1.3], "trigger": 0.5, "pad": [0, 0.5] }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    assert!(
        poses["right"]["forward"][2].as_f64().unwrap() < -0.99,
        "{poses}"
    );

    // A swing: 0.6 m to the right in 0.3 s, letting go of the trigger at the end.
    rig.ok(json!({ "cmd": "hand", "hand": "right", "from": [-0.3, 1.2, -0.4], "at": [-0.3, 1.2, -1.4], "trigger": true }));
    let swing = rig.ok(json!({
        "cmd": "hand", "hand": "right", "from": [0.3, 1.2, -0.4], "at": [0.3, 1.2, -1.4], "duration_ms": 300,
    }));
    assert!(
        (swing["speed"].as_f64().unwrap() - 2.0).abs() < 0.2,
        "{swing}"
    );
    let vx = swing["velocity"][0].as_f64().unwrap();
    assert!((vx - 2.0).abs() < 0.4, "SteamVR reports the speed: {swing}");
    let poses = rig.ok(json!({ "cmd": "poses" }));
    assert!(
        (poses["right"]["at"][0].as_f64().unwrap() - 0.3).abs() < 0.01,
        "{poses}"
    );

    let index = rig.ok(json!({ "cmd": "controllers", "type": "index" }));
    let state = rig.ok(json!({ "cmd": "state" }));
    let left = Rig::device(&state, |d| d["hand"] == "left");
    assert_eq!(left["controller_type"], "knuckles", "{state}");
    assert_eq!(left["index"], index["left"], "{index}");

    let waist = rig.ok(json!({ "cmd": "tracker", "index": 0, "from": [0, 1.0, 0] }));
    let role = rig.ok(json!({
        "cmd": "setting", "section": "trackers", "kind": "string",
        "key": format!("/devices/steamvr_test_rig/{}", waist["serial"].as_str().unwrap()),
    }));
    assert_eq!(role["value"], "TrackerRole_Waist", "{role}");
    let state = rig.ok(json!({ "cmd": "state" }));
    let tracker = Rig::device(&state, |d| d["index"] == waist["device"]);
    assert_eq!(tracker["class"], "tracker", "{tracker}");
    assert_eq!(
        tracker["controller_type"], "vive_tracker_waist",
        "SteamVR took the role: {tracker}"
    );
    let late = rig.send(json!({ "cmd": "start", "trackers": [null, "left_foot"] }));
    assert!(
        late["error"]
            .as_str()
            .unwrap()
            .contains("when SteamVR starts"),
        "{late}"
    );
    assert_eq!(tracker["tracked"], true, "{tracker}");
    assert!(
        (tracker["at"][1].as_f64().unwrap() - 1.0).abs() < 0.01,
        "{tracker}"
    );
    rig.ok(json!({ "cmd": "tracker", "index": 0, "from": [0.3, 0.9, 0] }));
    let state = rig.ok(json!({ "cmd": "state" }));
    let tracker = Rig::device(&state, |d| d["index"] == waist["device"]);
    assert!(
        (tracker["at"][0].as_f64().unwrap() - 0.3).abs() < 0.01,
        "moved: {tracker}"
    );
    println!("tracker as SteamVR sees it: {tracker}");
}

#[test]
#[ignore = "starts a real (isolated) SteamVR"]
fn a_launched_app_is_the_scene_and_its_vibration_counts() {
    let _turn = one_at_a_time();
    let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/steamvr-app");
    let (mut rig, _ready) = Rig::serve(root);
    let start = rig.ok(json!({ "cmd": "start", "scene": false, "controllers": "vive" }));
    let state = rig.ok(json!({ "cmd": "state" }));
    let right = Rig::device(&state, |d| d["index"] == start["right"]);
    assert_eq!(
        right["controller_type"], "vive_controller",
        "started as Vive: {state}"
    );
    assert_eq!(state["scene"], Value::Null, "no scene app yet: {state}");

    let launched = rig.ok(json!({
        "cmd": "launch",
        "exe": app_copy("scene-app"),
        "args": ["scene-app", "--color", "0,0,200", "--pulse", "100", "--detached"],
    }));
    assert!(launched["pid"].as_u64().is_some(), "{launched}");
    let scene = rig.ok(json!({
        "cmd": "wait",
        "query": { "cmd": "state" },
        "until": { "scene.launched": true },
        "timeout_ms": 30000,
    }));
    assert_eq!(scene["app"]["running"], true, "{scene}");
    rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "at": [0, 1.6, -1] }));
    rig.ok(json!({
        "cmd": "wait",
        "query": { "cmd": "capture", "path": concat!(env!("CARGO_TARGET_TMPDIR"), "/shots/app.png") },
        "until": { "center": { "within": [[0, 0, 200], 40] } },
        "timeout_ms": 10000,
    }));
    let buzz = rig.send(json!({
        "cmd": "wait",
        "query": { "cmd": "haptics" },
        "until": { "right.count": { "gt": 0 } },
        "timeout_ms": 10000,
    }));
    if buzz["ok"] != true {
        let state = rig.ok(json!({ "cmd": "state" }));
        let events = rig.ok(json!({ "cmd": "events" }));
        let types = events["types"].as_array().unwrap();
        let tail = &types[types.len().saturating_sub(40)..];
        panic!(
            "no vibration: {buzz}
state: {state}
last events: {tail:?}"
        );
    }
    assert_eq!(buzz["left"]["count"], 0, "only the right hand: {buzz}");
    assert!(buzz["right"]["amplitude"].as_f64().unwrap() > 0.0, "{buzz}");

    let killed = rig.ok(json!({ "cmd": "kill" }));
    assert!(killed.get("exit_code").is_some(), "{killed}");
    rig.ok(json!({
        "cmd": "wait",
        "query": { "cmd": "state" },
        "until": { "scene": null, "app": null },
        "timeout_ms": 10000,
    }));
}

/// A copy of the rig named `name`, to launch as an app: SteamVR keys apps by program name,
/// and the rig itself is already connected under its own.
fn app_copy(name: &str) -> String {
    let copy = format!("{}/{name}.exe", env!("CARGO_TARGET_TMPDIR"));
    std::fs::copy(env!("CARGO_BIN_EXE_steamvr-test-rig"), &copy).unwrap();
    copy
}

/// Waits until the probe app's report meets `until` (see the rig's `wait`).
fn report_shows(report: &str, until: &Value) -> Value {
    let until = until.as_object().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut last = Value::Null;
    while std::time::Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(report) {
            if let Ok(r) = serde_json::from_str::<Value>(&text) {
                if steamvr_test_rig::predicate::check(&r, until).unwrap() {
                    return r;
                }
                last = r;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the app never saw {until:?}; its last report: {last}");
}

const RIGHT: [f32; 3] = [0.2, 1.2, -0.3];
const AHEAD: [f32; 3] = [0.2, 1.2, -1.3];

/// Each input the rig sets, as an app reading SteamVR Input gets it.
#[test]
#[ignore = "starts a real (isolated) SteamVR"]
fn inputs_reach_an_app_through_steamvr_input() {
    let _turn = one_at_a_time();
    let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/steamvr-input");
    let report = concat!(env!("CARGO_TARGET_TMPDIR"), "/probe/report.json");
    let _ = std::fs::remove_file(report);
    let (mut rig, _ready) = Rig::serve(root);
    rig.ok(json!({ "cmd": "start", "scene": false, "trackers": ["waist"] }));
    rig.ok(json!({
        "cmd": "launch",
        "exe": app_copy("probe-app"),
        "args": ["scene-app", "--report", report, "--pulse", "100", "--detached"],
    }));
    rig.ok(json!({
        "cmd": "wait", "query": { "cmd": "state" },
        "until": { "scene.launched": true }, "timeout_ms": 30000,
    }));

    // Index controllers: (what the rig sets, what the app must see).
    let index = [
        (
            json!({}),
            json!({ "right.pose.active": true, "right.pose.at": { "within": [RIGHT, 0.01] }, "right.trigger": 0.0, "right.a": false }),
        ),
        (
            json!({ "trigger": 0.5 }),
            json!({ "right.trigger": { "within": [0.5, 0.01] }, "right.trigger_click": false, "right.trigger_touch": true }),
        ),
        (
            json!({ "trigger": true }),
            json!({ "right.trigger": 1.0, "right.trigger_click": true }),
        ),
        (
            json!({ "trigger_touch": true }),
            json!({ "right.trigger_touch": true, "right.trigger": 0.0 }),
        ),
        (
            json!({ "a": true }),
            json!({ "right.a": true, "right.a_touch": true, "right.b": false }),
        ),
        (
            json!({ "a_touch": true }),
            json!({ "right.a": false, "right.a_touch": true }),
        ),
        (
            json!({ "b": true }),
            json!({ "right.b": true, "right.b_touch": true, "right.a": false }),
        ),
        (
            json!({ "b_touch": true }),
            json!({ "right.b": false, "right.b_touch": true }),
        ),
        (
            json!({ "stick": [0.5, -0.5] }),
            json!({ "right.stick": { "within": [[0.5, -0.5], 0.01] }, "right.stick_click": false }),
        ),
        (
            json!({ "stick": [0, 1], "stick_click": true }),
            json!({ "right.stick": { "within": [[0, 1], 0.01] }, "right.stick_click": true, "right.stick_touch": true }),
        ),
        (
            json!({ "stick_touch": true }),
            json!({ "right.stick_touch": true, "right.stick_click": false }),
        ),
        (
            json!({ "pad": [0.3, 0.4] }),
            json!({ "right.pad": { "within": [[0.3, 0.4], 0.01] }, "right.pad_touch": true, "right.pad_click": false }),
        ),
        (
            json!({ "pad": [-0.3, 0.4], "pad_click": true }),
            json!({ "right.pad": { "within": [[-0.3, 0.4], 0.01] }, "right.pad_click": true }),
        ),
        (
            json!({ "grip": 0.3 }),
            json!({ "right.grip": { "within": [0.3, 0.01] } }),
        ),
        (
            json!({ "grip": 1 }),
            json!({ "right.grip": 1.0, "right.grip_click": true }),
        ),
    ];
    for (set, see) in &index {
        let mut hand = json!({ "cmd": "hand", "hand": "right", "from": RIGHT, "at": AHEAD });
        hand.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        rig.ok(hand);
        report_shows(report, see);
    }
    // The left hand is its own.
    rig.ok(json!({ "cmd": "hand", "hand": "left", "from": [-0.2, 1.0, -0.3], "trigger": true }));
    report_shows(
        report,
        &json!({ "left.trigger_click": true, "right.trigger_click": false, "left.pose.at": { "within": [[-0.2, 1.0, -0.3], 0.01] } }),
    );
    rig.ok(json!({ "cmd": "hand", "hand": "left", "from": [-0.2, 1.0, -0.3] }));

    // Skeletons, the waist tracker (its role works: the app's waist pose follows it).
    report_shows(
        report,
        &json!({ "skeleton.right.active": true, "skeleton.left.active": true }),
    );
    // Finger curls: an app reads the curl the rig was given (SteamVR's summary of the
    // skeleton) and the fingertips where the rig's skeleton puts them.
    for fingers in [[1.0; 5], [0.0, 1.0, 0.0, 1.0, 0.0], [0.5; 5], [0.0; 5]] {
        rig.ok(json!({ "cmd": "hand", "hand": "right", "from": RIGHT, "at": AHEAD, "fingers": fingers }));
        let model =
            steamvr_test_rig::skeleton::model(&steamvr_test_rig::skeleton::hand(false, fingers));
        let mut see = json!({ "skeleton.right.curl": { "within": [fingers, 0.06] } });
        for d in 0..5 {
            let tip =
                steamvr_test_rig::geometry::origin(&model[steamvr_test_rig::skeleton::tip(d)]);
            see[format!("skeleton.right.tips.{d}")] = json!({ "within": [tip, 0.002] });
        }
        report_shows(report, &see);
    }
    // Without them, the controls curl the fingers under them.
    for (set, curl) in [
        (json!({ "trigger": true }), [0.0, 1.0, 0.0, 0.0, 0.0]),
        (
            json!({ "grip": 1, "a_touch": true }),
            [0.5, 0.0, 1.0, 1.0, 1.0],
        ),
    ] {
        let mut hand = json!({ "cmd": "hand", "hand": "right", "from": RIGHT, "at": AHEAD });
        hand.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        rig.ok(hand);
        report_shows(
            report,
            &json!({ "skeleton.right.curl": { "within": [curl, 0.06] } }),
        );
    }
    rig.ok(json!({ "cmd": "hand", "hand": "left", "from": [-0.2, 1.0, -0.3], "fingers": [1, 0, 0, 0, 0.5] }));
    report_shows(
        report,
        &json!({
            "skeleton.left.curl": { "within": [[1, 0, 0, 0, 0.5], 0.06] },
            "skeleton.right.curl": { "within": [[0.5, 0, 1, 1, 1], 0.06] },
        }),
    );
    rig.ok(json!({ "cmd": "tracker", "index": 0, "from": [0.1, 0.95, 0.05] }));
    report_shows(
        report,
        &json!({ "waist.active": true, "waist.at": { "within": [[0.1, 0.95, 0.05], 0.01] } }),
    );

    // The haptic action, as the driver receives it. SteamVR's own UI vibrates too (after the
    // clicks above), so wait for one of the app's to be the last.
    let buzz = rig.ok(json!({
        "cmd": "wait", "query": { "cmd": "haptics" },
        "until": {
            "right.amplitude": { "within": [0.5, 0.025] },
            "right.frequency": { "within": [100, 5] },
            "right.duration": { "within": [0.05, 0.0025] },
        },
        "timeout_ms": 10000,
    }));
    assert_eq!(buzz["left"]["count"], 0, "{buzz}");
    report_shows(report, &json!({ "haptics": { "gt": 0 } }));

    // Vive wands: the same app, the bindings for wands.
    rig.ok(json!({ "cmd": "controllers", "type": "vive" }));
    let vive = [
        (
            json!({}),
            json!({ "right.pose.active": true, "right.trigger_click": false, "right.menu": false, "skeleton.right.active": true }),
        ),
        (
            json!({ "trigger": true }),
            json!({ "right.trigger": 1.0, "right.trigger_click": true, "skeleton.right.curl.1": { "within": [1, 0.06] } }),
        ),
        (
            json!({ "menu": true }),
            json!({ "right.menu": true, "right.trigger_click": false }),
        ),
        (
            json!({ "grip": 1 }),
            json!({ "right.grip_click": true, "right.menu": false }),
        ),
        (
            json!({ "pad": [-0.5, 0.5] }),
            json!({ "right.pad": { "within": [[-0.5, 0.5], 0.01] }, "right.pad_touch": true, "right.pad_click": false }),
        ),
        (
            json!({ "pad": [0, -0.7], "pad_click": true }),
            json!({ "right.pad_click": true, "right.grip_click": false }),
        ),
    ];
    for (set, see) in &vive {
        let mut hand = json!({ "cmd": "hand", "hand": "right", "from": RIGHT, "at": AHEAD });
        hand.as_object_mut()
            .unwrap()
            .extend(set.as_object().unwrap().clone());
        rig.ok(hand);
        report_shows(report, see);
    }
    rig.ok(json!({ "cmd": "kill" }));
}

/// Rolls the left wrist (top to the left: the back of the hand faces up), holds it up in
/// front, and looks at it.
fn look_at_the_wrist(rig: &mut Rig) {
    rig.ok(json!({ "cmd": "hand", "hand": "left", "from": [-0.1, 1.3, -0.35], "at": [0.3, 1.3, -0.45], "up": [0, 0, 1] }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    assert!(
        poses["left"]["up"][2].as_f64().unwrap() > 0.9,
        "rolled: {poses}"
    );
    let look = rig.ok(json!({ "cmd": "head", "from": [0, 1.6, 0], "look_at": "left" }));
    let poses = rig.ok(json!({ "cmd": "poses" }));
    let (f, at) = (&poses["head"]["forward"], &look["at"]);
    let to: Vec<f64> = (0..3)
        .map(|i| at[i].as_f64().unwrap() - [0.0, 1.6, 0.0][i])
        .collect();
    let len = to.iter().map(|v| v * v).sum::<f64>().sqrt();
    let dot: f64 = (0..3).map(|i| f[i].as_f64().unwrap() * to[i] / len).sum();
    assert!(dot > 0.99, "looking at the left hand: {poses} {look}");
}

/// Killing the rig (a test runner that gives up, a crash) ends SteamVR and the launched app
/// with it: nothing is left on the hidden desktop to block the next run.
#[test]
#[ignore = "starts a real (isolated) SteamVR"]
fn killing_the_rig_ends_steamvr_and_the_app() {
    let _turn = one_at_a_time();
    let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/steamvr-killed");
    let (mut rig, _ready) = Rig::serve(root);
    rig.ok(json!({ "cmd": "start", "scene": false }));
    rig.ok(json!({ "cmd": "launch", "exe": app_copy("killed-app"), "args": ["scene-app", "--detached"] }));
    rig.ok(json!({
        "cmd": "wait", "query": { "cmd": "state" },
        "until": { "scene.launched": true }, "timeout_ms": 30000,
    }));
    let running = || {
        ["vrserver.exe", "vrcompositor.exe", "killed-app.exe"]
            .into_iter()
            .filter(|image| steamvr_test_rig::setup::running(image))
            .collect::<Vec<_>>()
    };
    assert_eq!(running().len(), 3, "{:?}", running());

    rig.child.kill().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !running().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let left = running();
    // Whatever happened, leave the machine clean for the next test.
    steamvr_test_rig::setup::stop_steamvr(&["killed-app.exe".into()]);
    assert!(
        left.is_empty(),
        "still running after the rig was killed: {left:?}"
    );
}
