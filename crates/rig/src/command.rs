//! The rig's commands: one JSON object per line on stdin, tagged by `cmd`. Every position is
//! in meters in SteamVR's standing space; the rig moves it into the raw tracking space the
//! driver reports in.

use serde::Deserialize;

/// Which virtual hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Left hand (index 0 in the shared memory).
    Left,
    /// Right hand (index 1).
    Right,
}

impl Side {
    /// Index in [`crate::Shared::hands`].
    pub fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

/// Which eye to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Eye {
    /// The left eye.
    #[default]
    Left,
    /// The right eye.
    Right,
}

fn tracking() -> u32 {
    crate::tracked::TRACKING
}

fn start_timeout() -> u64 {
    30_000
}

fn capture_timeout() -> u64 {
    3_000
}

fn wait_timeout() -> u64 {
    10_000
}

fn log_lines() -> usize {
    50
}

fn threshold() -> u8 {
    40
}

/// Which controllers the hands are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControllerKind {
    /// Valve Index controllers (`knuckles`).
    #[default]
    Index,
    /// HTC Vive wands (`vive_controller`).
    Vive,
}

impl ControllerKind {
    /// [`crate::Shared::controllers`].
    pub fn shared(self) -> u32 {
        match self {
            Self::Index => crate::controllers::INDEX,
            Self::Vive => crate::controllers::VIVE,
        }
    }

    /// SteamVR's `Prop_ControllerType_String` for it.
    pub fn controller_type(self) -> &'static str {
        match self {
            Self::Index => "knuckles",
            Self::Vive => "vive_controller",
        }
    }
}

/// A trigger: `true` / `false` (fully pulled and clicked, or let go) or how far it is
/// pulled, 0..=1 (it clicks at 1).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Pull {
    /// Clicked or let go.
    Clicked(bool),
    /// How far.
    Value(f32),
}

impl Default for Pull {
    fn default() -> Self {
        Self::Clicked(false)
    }
}

impl Pull {
    /// How far, 0..=1.
    pub fn value(self) -> f32 {
        match self {
            Self::Clicked(b) => f32::from(u8::from(b)),
            Self::Value(v) => v.clamp(0.0, 1.0),
        }
    }

    /// Whether it clicks.
    pub fn clicked(self) -> bool {
        self.value() >= 1.0
    }
}

/// SteamVR's role name (`TrackerRole_LeftFoot`) for a tracker role given as `left_foot`.
pub fn tracker_role(name: &str) -> Result<&'static str, String> {
    const ROLES: [&str; 17] = [
        "TrackerRole_Handed",
        "TrackerRole_LeftFoot",
        "TrackerRole_RightFoot",
        "TrackerRole_LeftShoulder",
        "TrackerRole_RightShoulder",
        "TrackerRole_LeftElbow",
        "TrackerRole_RightElbow",
        "TrackerRole_LeftKnee",
        "TrackerRole_RightKnee",
        "TrackerRole_LeftWrist",
        "TrackerRole_RightWrist",
        "TrackerRole_LeftAnkle",
        "TrackerRole_RightAnkle",
        "TrackerRole_Waist",
        "TrackerRole_Chest",
        "TrackerRole_Camera",
        "TrackerRole_Keyboard",
    ];
    let camel: String = name
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect();
    ROLES
        .iter()
        .find(|r| r.strip_prefix("TrackerRole_") == Some(camel.as_str()))
        .copied()
        .ok_or_else(|| format!("no tracker role {name}"))
}

fn yes() -> bool {
    true
}

/// One request from the test.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Starts SteamVR (the rig joins it), waits for the headset and both controllers, and
    /// closes the dashboard if SteamVR opened it.
    Start {
        /// Join as a minimal scene app that submits a plain gray picture every frame
        /// ([`crate::BACKGROUND`]). Without a scene app the compositor draws only when an
        /// overlay changes, so captures would not follow the headset. Pass `false` when the
        /// app under test is the scene app; the rig then joins as an overlay app.
        #[serde(default = "yes")]
        scene: bool,
        /// How long to wait for SteamVR and the devices.
        #[serde(default = "start_timeout")]
        timeout_ms: u64,
        /// Which controllers the hands start as.
        #[serde(default)]
        controllers: ControllerKind,
        /// Tracker roles, tracker 0 first (`["waist", null, "left_foot"]`; `null` leaves one
        /// without): SteamVR reads them when it starts.
        #[serde(default)]
        trackers: Vec<Option<String>>,
    },
    /// Puts the headset at `from` looking at `at`, or at a hand.
    Head {
        /// See [`crate::tracked`].
        #[serde(default = "tracking")]
        tracked: u32,
        /// Position.
        from: [f32; 3],
        /// What it looks at.
        #[serde(default)]
        at: Option<[f32; 3]>,
        /// Look at this hand instead (where it is now).
        #[serde(default)]
        look_at: Option<Side>,
        /// Which way its top turns (world up when absent).
        #[serde(default)]
        up: Option<[f32; 3]>,
        /// Worn (the proximity sensor is covered). An unworn headset goes to standby.
        #[serde(default = "yes")]
        worn: bool,
    },
    /// Puts a hand at `from` pointing at `at`.
    Hand {
        /// Which hand.
        hand: Side,
        /// See [`crate::tracked`].
        #[serde(default = "tracking")]
        tracked: u32,
        /// Position.
        #[serde(default)]
        from: [f32; 3],
        /// What it points at.
        #[serde(default)]
        at: [f32; 3],
        /// Which way its top turns (world up when absent): roll the wrist with it. Pointing
        /// ahead, `up` = −X turns the back of a left hand up, +X the back of a right hand.
        #[serde(default)]
        up: Option<[f32; 3]>,
        /// Trigger: pulled (`true`) or how far, 0..=1. A pulled trigger counts as touched.
        #[serde(default)]
        trigger: Pull,
        /// Trigger touched (not pulled).
        #[serde(default)]
        trigger_touch: bool,
        /// A button held (Index). SteamVR's legacy binding for Index controllers turns A into
        /// the grip (`k_EButton_Grip`).
        #[serde(default)]
        a: bool,
        /// A touched (Index).
        #[serde(default)]
        a_touch: bool,
        /// B button held (Index).
        #[serde(default)]
        b: bool,
        /// B touched (Index).
        #[serde(default)]
        b_touch: bool,
        /// System button held.
        #[serde(default)]
        system: bool,
        /// Thumbstick `x, y` (Index). Off center counts as touched.
        #[serde(default)]
        stick: [f32; 2],
        /// Thumbstick pressed (Index).
        #[serde(default)]
        stick_click: bool,
        /// Thumbstick touched (Index).
        #[serde(default)]
        stick_touch: bool,
        /// Trackpad touched at `x, y`, −1..=1.
        #[serde(default)]
        pad: Option<[f32; 2]>,
        /// Trackpad pressed (an Index controller's trackpad force at full).
        #[serde(default)]
        pad_click: bool,
        /// Grip, 0..=1: an Index controller's squeeze; a Vive wand's grip button past 0.5.
        #[serde(default)]
        grip: f32,
        /// Application menu button (Vive).
        #[serde(default)]
        menu: bool,
        /// How far each finger is curled, 0..=1: thumb, index, middle, ring, pinky (the
        /// hand's skeleton). Absent: as the controls say ([`crate::skeleton::from_controls`]):
        /// the trigger curls the index finger, the grip the other three, and the thumb is
        /// half curled while it touches a button, the stick or the trackpad.
        #[serde(default)]
        fingers: Option<[f32; 5]>,
        /// Point with the controller's aim part, as in [`Command::Aim`].
        #[serde(default)]
        aim_part: bool,
        /// Move there over this long, at an even speed that SteamVR reports (as a throw or a
        /// swing needs), keeping the inputs it had; the inputs given take effect at the end,
        /// while it still moves (let go of a trigger to throw). 0: be there at once.
        #[serde(default)]
        duration_ms: u64,
    },
    /// Points a hand at an overlay from in front of it: at its center, or at a point on it.
    Aim {
        /// Which hand.
        hand: Side,
        /// Overlay key.
        overlay: String,
        /// Trigger pulled.
        #[serde(default)]
        trigger: bool,
        /// A button (the grip, see [`Command::Hand`]) held.
        #[serde(default)]
        a: bool,
        /// The point on the overlay's image, 0..1 from its top left; the center when absent.
        #[serde(default)]
        uv: Option<[f32; 2]>,
        /// Thumbstick `x, y`.
        #[serde(default)]
        stick: [f32; 2],
        /// Point with the controller's aim part (its render model's OpenXR aim, else tip), as
        /// SteamVR's laser does, not its raw −Z.
        #[serde(default)]
        aim_part: bool,
        /// Click: pull the trigger, then let it go (overrides `trigger`).
        #[serde(default)]
        click: bool,
    },
    /// Where the headset and the hands are and where they point.
    Poses,
    /// What SteamVR shows for the overlay with this key.
    Overlay {
        /// Overlay key.
        key: String,
    },
    /// Shows a solid-color overlay of the rig's own, fixed in the room facing +Z (toward a
    /// headset at the origin looking along −Z). Sending the same key again moves it.
    Marker {
        /// Overlay key.
        key: String,
        /// Center.
        at: [f32; 3],
        /// Width in meters (it is square).
        #[serde(default = "Command::marker_width")]
        width: f32,
        /// Straight RGBA.
        color: [u8; 4],
    },
    /// Removes a marker.
    RemoveMarker {
        /// Overlay key.
        key: String,
    },
    /// Saves what the headset shows to one eye as a PNG: the layers the compositor hands the
    /// headset (the scene app's picture, overlays, SteamVR's own UI), blended, before lens
    /// distortion, at the render size.
    ///
    /// The answer has the mean color of the whole picture (`mean`), of its middle fifth
    /// (`center`) and of each of `regions`.
    Capture {
        /// Where the PNG goes; none is written when absent.
        #[serde(default)]
        path: Option<String>,
        /// Which eye.
        #[serde(default)]
        eye: Eye,
        /// Boxes `[x, y, w, h]`, 0..1 of the picture from its top left, to average.
        #[serde(default)]
        regions: Vec<[f32; 4]>,
        /// How long to wait for the headset's next frame.
        #[serde(default = "capture_timeout")]
        timeout_ms: u64,
    },
    /// Compares what the headset shows (or the PNG `actual`) with the PNG `expected`: a
    /// golden picture, or an earlier capture. Answers `mean_delta` (mean difference per
    /// channel, 0..255) and `changed` (share of pixels where a channel differs by more than
    /// `threshold`), for the whole picture and for each of `regions`.
    Compare {
        /// The PNG to compare with.
        expected: String,
        /// The PNG to check; a capture of what the headset shows now when absent.
        #[serde(default)]
        actual: Option<String>,
        /// Which eye, for a capture.
        #[serde(default)]
        eye: Eye,
        /// Where the capture goes too (a PNG), when `actual` is absent.
        #[serde(default)]
        path: Option<String>,
        /// A channel difference above this counts the pixel as changed.
        #[serde(default = "threshold")]
        threshold: u8,
        /// Boxes `[x, y, w, h]`, 0..1 from the top left, to compare on their own.
        #[serde(default)]
        regions: Vec<[f32; 4]>,
        /// Where a picture of the differences goes (changed pixels red).
        #[serde(default)]
        diff: Option<String>,
        /// How long to wait for the headset's next frame.
        #[serde(default = "capture_timeout")]
        timeout_ms: u64,
    },
    /// A SteamVR setting.
    Setting {
        /// Settings section (e.g. `steamvr`).
        section: String,
        /// Key in the section.
        key: String,
        /// Its type.
        #[serde(default)]
        kind: SettingKind,
    },
    /// Sets a SteamVR setting, as the user would in SteamVR's settings. `kind` picks the
    /// setter; without it the JSON type of `value` does (a number with a fraction: float, a
    /// whole number: int32). JSON from JavaScript writes `1.0` as `1`: pass `kind` there.
    SetSetting {
        /// Settings section.
        section: String,
        /// Key in the section.
        key: String,
        /// New value.
        value: serde_json::Value,
        /// Its type.
        #[serde(default)]
        kind: Option<SettingKind>,
    },
    /// Starts (a copy of the rig named `exe`, idle) or stops a stand-in process, for apps
    /// that react to another program running.
    FakeProcess {
        /// Start or stop.
        run: bool,
        /// Where the stand-in's executable goes; its file name is the image name.
        #[serde(default)]
        exe: Option<String>,
    },
    /// Where SteamVR's standing origin is in the raw tracking space.
    Origin,
    /// What SteamVR is doing: whether the dashboard is open, the scene app (and whether the
    /// rig launched it), the launched app, and every connected device with its names.
    State,
    /// Runs `query` (`poses`, `overlay`, `setting`, `capture`, `compare`, `state`, `haptics`,
    /// `logs`, `events`)
    /// until its answer meets `until` (see [`crate::predicate`]), and answers with it. Fails
    /// after `timeout_ms` with the last answer.
    Wait {
        /// The command to repeat.
        query: Box<Command>,
        /// Conditions on its answer.
        until: serde_json::Map<String, serde_json::Value>,
        /// How long to try.
        #[serde(default = "wait_timeout")]
        timeout_ms: u64,
    },
    /// The last lines of SteamVR's logs (`vrserver`, `vrcompositor`) and the launched app's.
    Logs {
        /// Lines from each.
        #[serde(default = "log_lines")]
        lines: usize,
    },
    /// Starts the app under test with the isolated SteamVR's environment (and `env`), its
    /// output going to `log`. It ends with the rig (or [`Command::Kill`]), along with every
    /// process it started. One at a time: launching again ends the previous one.
    Launch {
        /// The program.
        exe: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
        /// Its working folder.
        #[serde(default)]
        cwd: Option<String>,
        /// More environment variables.
        #[serde(default)]
        env: std::collections::BTreeMap<String, String>,
        /// Where its stdout and stderr go (`app.txt` in the logs folder when absent).
        #[serde(default)]
        log: Option<String>,
    },
    /// Ends the launched app and every process it started.
    Kill,
    /// Switches the hands to other controllers, as when the user picks up another pair: the
    /// pair in use is switched off and the other connects, with the same poses and inputs.
    Controllers {
        /// Which.
        #[serde(rename = "type")]
        kind: ControllerKind,
    },
    /// Puts tracker `index` (0..8) at `from`, pointing at `at`. The first time, it connects
    /// (with the role [`Command::Start`] gave it).
    Tracker {
        /// Which tracker.
        index: usize,
        /// See [`crate::tracked`].
        #[serde(default = "tracking")]
        tracked: u32,
        /// Position.
        from: [f32; 3],
        /// What its −Z points at (no rotation when absent).
        #[serde(default)]
        at: Option<[f32; 3]>,
        /// Which way its top turns.
        #[serde(default)]
        up: Option<[f32; 3]>,
    },
    /// Vibration apps asked of each hand: how many, and the last one's duration, frequency
    /// and amplitude.
    Haptics,
    /// SteamVR's events since event number `since` (the rig keeps the last 512): `events`
    /// (`seq`, `type`, `device`, …), their `types`, and `last` for the next `since`.
    Events {
        /// The last event already read (0: all kept).
        #[serde(default)]
        since: u64,
    },
    /// Shuts the session down and exits.
    Stop,
}

impl Command {
    fn marker_width() -> f32 {
        0.5
    }

    /// Whether it only reads, so [`Command::Wait`] may repeat it.
    pub fn is_query(&self) -> bool {
        matches!(
            self,
            Self::Poses
                | Self::Overlay { .. }
                | Self::Setting { .. }
                | Self::Capture { .. }
                | Self::Compare { .. }
                | Self::State
                | Self::Haptics
                | Self::Logs { .. }
                | Self::Events { .. }
        )
    }
}

/// The type of a setting read with [`Command::Setting`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    /// `GetFloat`.
    #[default]
    Float,
    /// `GetInt32`.
    Int,
    /// `GetBool`.
    Bool,
    /// `GetString`.
    String,
}

/// A value for [`Command::SetSetting`], by its JSON type.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    /// A number with a fraction.
    Float(f32),
    /// A whole number that fits an `i32`.
    Int(i32),
    /// A bool.
    Bool(bool),
    /// A string.
    String(String),
}

impl SettingValue {
    /// The setter for this JSON value (as `kind` when given), or why there is none.
    pub fn from_json(value: &serde_json::Value, kind: Option<SettingKind>) -> Result<Self, String> {
        use serde_json::Value;
        let wrong = || format!("{value} is not a {kind:?} setting");
        match (kind, value) {
            (Some(SettingKind::Float), Value::Number(n)) => {
                return Ok(Self::Float(n.as_f64().ok_or_else(wrong)? as f32))
            }
            (Some(SettingKind::Int), Value::Number(_)) | (None, _) => {}
            (Some(SettingKind::Bool), Value::Bool(_))
            | (Some(SettingKind::String), Value::String(_)) => {}
            (Some(_), _) => return Err(wrong()),
        }
        match value {
            Value::Bool(b) => Ok(Self::Bool(*b)),
            Value::String(s) => Ok(Self::String(s.clone())),
            Value::Number(n) if kind == Some(SettingKind::Int) && n.as_i64().is_none() => {
                Err(wrong())
            }
            Value::Number(n) => match n.as_i64() {
                Some(i) => i32::try_from(i)
                    .map(Self::Int)
                    .map_err(|_| format!("{i} does not fit an int32 setting")),
                None => Ok(Self::Float(n.as_f64().unwrap_or_default() as f32)),
            },
            other => Err(format!("no setting takes {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Command {
        serde_json::from_str(line).unwrap()
    }

    #[test]
    fn commands_read_from_one_json_line() {
        assert_eq!(
            parse(r#"{"cmd":"hand","hand":"left","from":[0,1,0],"at":[0,1,-1]}"#),
            Command::Hand {
                hand: Side::Left,
                tracked: 1,
                from: [0.0, 1.0, 0.0],
                at: [0.0, 1.0, -1.0],
                up: None,
                trigger: Pull::Clicked(false),
                trigger_touch: false,
                a: false,
                a_touch: false,
                b: false,
                b_touch: false,
                system: false,
                stick: [0.0; 2],
                stick_click: false,
                stick_touch: false,
                pad: None,
                pad_click: false,
                grip: 0.0,
                menu: false,
                fingers: None,
                aim_part: false,
                duration_ms: 0,
            }
        );
        assert!(matches!(
            parse(r#"{"cmd":"hand","hand":"right","tracked":2}"#),
            Command::Hand { tracked: 2, .. }
        ));
        assert!(matches!(
            parse(r#"{"cmd":"hand","hand":"right","fingers":[0,1,0.5,0.5,0]}"#),
            Command::Hand {
                fingers: Some([0.0, 1.0, 0.5, 0.5, 0.0]),
                ..
            }
        ));
        assert!(
            serde_json::from_str::<Command>(r#"{"cmd":"hand","hand":"left","fingers":[1,1]}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<Command>(r#"{"cmd":"fly"}"#).is_err());
    }

    #[test]
    fn the_head_is_worn_and_tracked_unless_told_otherwise() {
        assert_eq!(
            parse(r#"{"cmd":"head","from":[0,1.6,0],"at":[0,1.6,-1]}"#),
            Command::Head {
                tracked: 1,
                from: [0.0, 1.6, 0.0],
                at: Some([0.0, 1.6, -1.0]),
                look_at: None,
                up: None,
                worn: true,
            }
        );
        assert!(matches!(
            parse(r#"{"cmd":"head","from":[0,0,0],"at":[0,0,-1],"worn":false}"#),
            Command::Head { worn: false, .. }
        ));
    }

    #[test]
    fn the_rig_is_the_scene_app_unless_told() {
        assert_eq!(
            parse(r#"{"cmd":"start"}"#),
            Command::Start {
                scene: true,
                timeout_ms: 30_000,
                controllers: ControllerKind::Index,
                trackers: Default::default(),
            }
        );
        assert!(matches!(
            parse(r#"{"cmd":"start","scene":false,"timeout_ms":90000,"controllers":"vive"}"#),
            Command::Start {
                scene: false,
                timeout_ms: 90_000,
                controllers: ControllerKind::Vive,
                ..
            }
        ));
        let Command::Start { trackers, .. } =
            parse(r#"{"cmd":"start","trackers":["waist",null,"left_foot"]}"#)
        else {
            panic!()
        };
        assert_eq!(
            trackers,
            [Some("waist".into()), None, Some("left_foot".into())]
        );
    }

    #[test]
    fn the_head_can_look_at_a_hand_and_hands_can_roll() {
        assert!(matches!(
            parse(r#"{"cmd":"head","from":[0,1.6,0],"look_at":"left"}"#),
            Command::Head {
                at: None,
                look_at: Some(Side::Left),
                ..
            }
        ));
        assert!(matches!(
            parse(r#"{"cmd":"hand","hand":"left","from":[0,1,0],"at":[0,1,-1],"up":[-1,0,0]}"#),
            Command::Hand {
                up: Some([-1.0, 0.0, 0.0]),
                ..
            }
        ));
        assert!(matches!(
            parse(r#"{"cmd":"aim","hand":"right","overlay":"k","click":true}"#),
            Command::Aim {
                click: true,
                trigger: false,
                ..
            }
        ));
    }

    #[test]
    fn a_capture_takes_the_left_eye_unless_told() {
        assert_eq!(
            parse(r#"{"cmd":"capture","path":"a.png"}"#),
            Command::Capture {
                path: Some("a.png".into()),
                eye: Eye::Left,
                regions: vec![],
                timeout_ms: 3_000,
            }
        );
        assert!(matches!(
            parse(r#"{"cmd":"capture","regions":[[0,0,0.5,0.5]]}"#),
            Command::Capture { path: None, ref regions, .. } if regions.len() == 1
        ));
        assert!(matches!(
            parse(r#"{"cmd":"capture","path":"a.png","eye":"right"}"#),
            Command::Capture {
                eye: Eye::Right,
                ..
            }
        ));
    }

    #[test]
    fn a_marker_is_half_a_meter_unless_told() {
        assert!(matches!(
            parse(r#"{"cmd":"marker","key":"m","at":[0,1.6,-1],"color":[255,0,0,255]}"#),
            Command::Marker { width, color: [255, 0, 0, 255], .. } if (width - 0.5).abs() < 1e-6
        ));
    }

    #[test]
    fn a_setting_value_picks_its_setter_by_json_type() {
        let v = |s: &str| SettingValue::from_json(&serde_json::from_str(s).unwrap(), None);
        let as_kind =
            |s: &str, k| SettingValue::from_json(&serde_json::from_str(s).unwrap(), Some(k));
        assert_eq!(
            as_kind("1", SettingKind::Float),
            Ok(SettingValue::Float(1.0))
        );
        assert!(as_kind("1.5", SettingKind::Int).is_err());
        assert!(as_kind("1", SettingKind::Bool).is_err());
        assert_eq!(v("0.9"), Ok(SettingValue::Float(0.9)));
        assert_eq!(v("3"), Ok(SettingValue::Int(3)));
        assert_eq!(v("true"), Ok(SettingValue::Bool(true)));
        assert_eq!(v(r#""x""#), Ok(SettingValue::String("x".into())));
        assert!(v("[1]").is_err());
        assert!(v("4294967296").is_err());
        assert!(matches!(
            parse(r#"{"cmd":"setting","section":"steamvr","key":"k","kind":"bool"}"#),
            Command::Setting {
                kind: SettingKind::Bool,
                ..
            }
        ));
    }

    #[test]
    fn a_trigger_is_clicked_or_pulled_some_way() {
        let trigger = |line: &str| match parse(line) {
            Command::Hand { trigger, .. } => trigger,
            other => panic!("{other:?}"),
        };
        let t = trigger(r#"{"cmd":"hand","hand":"left","trigger":true}"#);
        assert_eq!((t.value(), t.clicked()), (1.0, true));
        let t = trigger(r#"{"cmd":"hand","hand":"left","trigger":0.4}"#);
        assert_eq!((t.value(), t.clicked()), (0.4, false));
        let t = trigger(r#"{"cmd":"hand","hand":"left","trigger":1}"#);
        assert!(t.clicked());
        assert!(matches!(
            parse(
                r#"{"cmd":"hand","hand":"right","pad":[0.5,-0.5],"pad_click":true,"menu":true,"grip":1}"#
            ),
            Command::Hand {
                pad: Some([0.5, -0.5]),
                pad_click: true,
                menu: true,
                ..
            }
        ));
    }

    #[test]
    fn tracker_roles_take_steamvr_names() {
        assert_eq!(tracker_role("waist"), Ok("TrackerRole_Waist"));
        assert_eq!(tracker_role("left_foot"), Ok("TrackerRole_LeftFoot"));
        assert_eq!(tracker_role("right_elbow"), Ok("TrackerRole_RightElbow"));
        assert_eq!(tracker_role("camera"), Ok("TrackerRole_Camera"));
        assert!(tracker_role("tail").is_err());
        assert!(tracker_role("").is_err());
        assert!(matches!(
            parse(r#"{"cmd":"tracker","index":0,"from":[0,1,0]}"#),
            Command::Tracker {
                index: 0,
                tracked: 1,
                at: None,
                ..
            }
        ));
    }

    #[test]
    fn controllers_switch_by_type() {
        assert_eq!(
            parse(r#"{"cmd":"controllers","type":"vive"}"#),
            Command::Controllers {
                kind: ControllerKind::Vive
            }
        );
        assert_eq!(ControllerKind::Index.controller_type(), "knuckles");
        assert!(
            serde_json::from_str::<Command>(r#"{"cmd":"controllers","type":"touch"}"#).is_err()
        );
    }

    #[test]
    fn wait_repeats_a_query() {
        let w =
            parse(r#"{"cmd":"wait","query":{"cmd":"overlay","key":"k"},"until":{"visible":true}}"#);
        let Command::Wait {
            query,
            until,
            timeout_ms,
        } = w
        else {
            panic!("{w:?}")
        };
        assert!(query.is_query());
        assert_eq!(until["visible"], true);
        assert_eq!(timeout_ms, 10_000);
        assert!(!parse(r#"{"cmd":"kill"}"#).is_query());
        assert!(matches!(
            parse(r#"{"cmd":"compare","expected":"golden.png"}"#),
            Command::Compare {
                actual: None,
                threshold: 40,
                diff: None,
                ..
            }
        ));
        assert!(matches!(
            parse(r#"{"cmd":"launch","exe":"a.exe","args":["-x"],"env":{"A":"1"}}"#),
            Command::Launch { ref args, ref env, cwd: None, log: None, .. } if args == &["-x"] && env["A"] == "1"
        ));
    }
}
