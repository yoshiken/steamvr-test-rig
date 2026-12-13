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
        /// Trigger pulled.
        #[serde(default)]
        trigger: bool,
        /// A button held. SteamVR's legacy binding for Index controllers turns A into the
        /// grip (`k_EButton_Grip`).
        #[serde(default)]
        a: bool,
        /// B button held.
        #[serde(default)]
        b: bool,
        /// System button held.
        #[serde(default)]
        system: bool,
        /// Thumbstick `x, y`.
        #[serde(default)]
        stick: [f32; 2],
        /// Point with the controller's aim part, as in [`Command::Aim`].
        #[serde(default)]
        aim_part: bool,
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
    Capture {
        /// Where the PNG goes.
        path: String,
        /// Which eye.
        #[serde(default)]
        eye: Eye,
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
    /// Shuts the session down and exits.
    Stop,
}

impl Command {
    fn marker_width() -> f32 {
        0.5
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
                trigger: false,
                a: false,
                b: false,
                system: false,
                stick: [0.0; 2],
                aim_part: false,
            }
        );
        assert!(matches!(
            parse(r#"{"cmd":"hand","hand":"right","tracked":2}"#),
            Command::Hand { tracked: 2, .. }
        ));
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
        assert_eq!(parse(r#"{"cmd":"start"}"#), Command::Start { scene: true });
        assert_eq!(
            parse(r#"{"cmd":"start","scene":false}"#),
            Command::Start { scene: false }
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
                path: "a.png".into(),
                eye: Eye::Left
            }
        );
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
}
