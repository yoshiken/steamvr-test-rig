//! Against a real SteamVR (isolated by the rig): `cargo test -- --ignored`. Needs Windows
//! with SteamVR installed and closed. Built with `cargo build --workspace` first, so the
//! driver DLL sits next to the rig.
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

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
    let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/steamvr");
    let shots = concat!(env!("CARGO_TARGET_TMPDIR"), "/shots");
    let (mut rig, ready) = Rig::serve(root);
    assert!(ready["env"]["VR_PATHREG_OVERRIDE"]
        .as_str()
        .unwrap()
        .contains("steamvr"));

    let start = rig.ok(json!({ "cmd": "start" }));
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

    rig.ok(json!({ "cmd": "remove_marker", "key": "it.red" }));
    assert_eq!(
        rig.ok(json!({ "cmd": "overlay", "key": "it.red" }))["exists"],
        false
    );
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
