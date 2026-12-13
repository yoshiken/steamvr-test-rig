//! Switching controllers, and trackers.

use std::time::{Duration, Instant};

use openvr_bindings as vr;
use serde_json::{json, Value};

use super::inspect::string_prop;
use super::{role, Rig};
use crate::command::{tracker_role, Command, ControllerKind, Side};
use crate::geometry::{angular_velocity, lerp, slerp, to_raw, velocity};
use crate::{look_rotation_up, Hand, Tracker, TRACKERS};

/// How long a device may take to connect, or to take over a hand.
const CONNECT: Duration = Duration::from_secs(10);
/// A step of a timed move: the headset's frame.
const FRAME: Duration = Duration::from_micros(11_111);
/// How long a moving hand's velocity stays after the move.
const RELEASE: Duration = Duration::from_millis(100);

/// The serial number of tracker `i`.
pub fn tracker_serial(i: usize) -> String {
    format!("steamvr-test-rig-tracker-{i}")
}

/// `start`'s `trackers` (roles, tracker 0 first) as SteamVR's `trackers` setting: device path
/// to `TrackerRole_…`.
pub fn tracker_role_settings(roles: &[Option<String>]) -> Result<Vec<(String, String)>, String> {
    if roles.len() > TRACKERS {
        return Err(format!("there are {TRACKERS} trackers"));
    }
    let mut settings = Vec::new();
    for (i, name) in roles.iter().enumerate() {
        if let Some(name) = name {
            settings.push((tracker_path(i), tracker_role(name)?.to_string()));
        }
    }
    Ok(settings)
}

/// The device path of tracker `i`, as SteamVR's `trackers` setting names it.
pub fn tracker_path(i: usize) -> String {
    format!("/devices/{}/{}", crate::setup::DRIVER, tracker_serial(i))
}

impl Rig {
    /// Writes tracker roles into the isolated config, before SteamVR starts.
    pub(super) fn set_tracker_roles(&self, roles: &[Option<String>]) -> Result<(), String> {
        if roles.iter().all(Option::is_none) {
            return Ok(());
        }
        if self.vr.is_some() {
            return Err(
                "tracker roles are read when SteamVR starts: give them in the first start".into(),
            );
        }
        let config = self
            .config
            .as_ref()
            .ok_or("no isolated config to give tracker roles in")?;
        crate::setup::set_tracker_roles(config, &tracker_role_settings(roles)?)
    }

    pub(super) unsafe fn switch_controllers(
        &mut self,
        kind: ControllerKind,
    ) -> Result<Value, String> {
        let s = self.session()?.system;
        self.devices.set_controllers(kind.shared());
        let want = kind.controller_type();
        let until = Instant::now() + CONNECT;
        loop {
            let hand = |r| -> Result<Option<u32>, String> {
                Ok(role(s, r)?.filter(|&i| {
                    string_prop(s, i, vr::ETrackedDeviceProperty_Prop_ControllerType_String)
                        .as_deref()
                        == Some(want)
                }))
            };
            let left = hand(vr::ETrackedControllerRole_TrackedControllerRole_LeftHand)?;
            let right = hand(vr::ETrackedControllerRole_TrackedControllerRole_RightHand)?;
            if let (Some(left), Some(right)) = (left, right) {
                self.settle()?;
                return Ok(json!({ "left": left, "right": right }));
            }
            if Instant::now() > until {
                return Err(format!("the hands did not become {want} controllers"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sets a hand's pose and inputs ([`Command::Hand`]).
    pub(super) unsafe fn hand(&self, command: Command) -> Result<Value, String> {
        let Command::Hand {
            hand,
            tracked,
            from,
            at,
            up,
            trigger,
            trigger_touch,
            a,
            a_touch,
            b,
            b_touch,
            system,
            stick,
            stick_click,
            stick_touch,
            pad,
            pad_click,
            grip,
            menu,
            fingers,
            aim_part,
            duration_ms,
        } = command
        else {
            return Err("not a hand command".into());
        };
        let pose = Hand {
            tracked,
            trigger: trigger.value(),
            trigger_click: u32::from(trigger.clicked()),
            trigger_touch: u32::from(trigger_touch),
            a: u32::from(a),
            a_touch: u32::from(a_touch),
            b: u32::from(b),
            b_touch: u32::from(b_touch),
            system: u32::from(system),
            stick,
            stick_click: u32::from(stick_click),
            stick_touch: u32::from(stick_touch),
            pad: pad.unwrap_or_default(),
            pad_touch: u32::from(pad.is_some()),
            pad_click: u32::from(pad_click),
            grip: grip.clamp(0.0, 1.0),
            menu: u32::from(menu),
            fingers: fingers.unwrap_or_else(|| {
                let thumb_down = a
                    || a_touch
                    || b
                    || b_touch
                    || stick_click
                    || stick_touch
                    || stick != [0.0; 2]
                    || pad.is_some();
                crate::skeleton::from_controls(trigger.value(), grip.clamp(0.0, 1.0), thumb_down)
            }),
            ..self.pointing(hand, from, at, up, aim_part)?
        };
        if duration_ms == 0 {
            self.set_hand(hand, pose)?;
            return Ok(json!({}));
        }
        self.move_hand(hand, pose, Duration::from_millis(duration_ms))
    }

    /// Moves a hand to `to` (standing space) over `duration` at an even speed, with the
    /// velocity reported; `to`'s inputs take effect at the end, while it still moves, and the
    /// velocity stays a moment after (SteamVR and apps read it around a release).
    unsafe fn move_hand(&self, side: Side, to: Hand, duration: Duration) -> Result<Value, String> {
        let i = side.index();
        let from = self.devices.hand(i);
        let (end_p, end_q) = to_raw(&self.raw_from_standing()?, to.position, to.rotation);
        let steps = (duration.as_secs_f32() / FRAME.as_secs_f32())
            .ceil()
            .max(1.0) as u32;
        let dt = duration.as_secs_f32() / steps as f32;
        let started = Instant::now();
        let (mut p, mut q) = (from.position, from.rotation);
        let (mut v, mut w) = ([0.0; 3], [0.0; 3]);
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let (np, nq) = (
                lerp(from.position, end_p, t),
                slerp(from.rotation, end_q, t),
            );
            (v, w) = (velocity(p, np, dt), angular_velocity(q, nq, dt));
            (p, q) = (np, nq);
            let inputs = if k == steps { to } else { from };
            self.devices.set_hand(
                i,
                Hand {
                    tracked: to.tracked,
                    position: p,
                    rotation: q,
                    velocity: v,
                    angular_velocity: w,
                    ..inputs
                },
            );
            let next = started + Duration::from_secs_f32(dt * k as f32);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        // What SteamVR reports apps at the end, while the hand still moves.
        std::thread::sleep(RELEASE / 2);
        let reported = self.hand_velocity(side)?;
        std::thread::sleep(RELEASE / 2);
        self.devices.set_hand(
            i,
            Hand {
                velocity: [0.0; 3],
                angular_velocity: [0.0; 3],
                ..self.devices.hand(i)
            },
        );
        self.settle()?;
        let speed = v.iter().map(|c| c * c).sum::<f32>().sqrt();
        Ok(json!({
            "speed": speed,
            "angular_speed": w.iter().map(|c| c * c).sum::<f32>().sqrt(),
            "velocity": reported,
        }))
    }

    /// A hand's velocity as SteamVR reports it to apps (standing space).
    unsafe fn hand_velocity(&self, side: Side) -> Result<Option<[f32; 3]>, String> {
        let s = self.session()?.system;
        let which = match side {
            Side::Left => vr::ETrackedControllerRole_TrackedControllerRole_LeftHand,
            Side::Right => vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
        };
        let Some(index) = role(s, which)? else {
            return Ok(None);
        };
        let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 64];
        let get = s
            .GetDeviceToAbsoluteTrackingPose
            .ok_or("no GetDeviceToAbsoluteTrackingPose")?;
        get(
            vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
            0.0,
            poses.as_mut_ptr(),
            poses.len() as u32,
        );
        let pose = &poses[index as usize];
        Ok(pose.bPoseIsValid.then_some(pose.vVelocity.v))
    }

    /// The device index of the connected device with this serial.
    unsafe fn device_by_serial(&self, serial: &str) -> Result<Option<u32>, String> {
        let s = self.session()?.system;
        let connected = s
            .IsTrackedDeviceConnected
            .ok_or("no IsTrackedDeviceConnected")?;
        Ok((0..vr::k_unMaxTrackedDeviceCount).find(|&i| {
            connected(i)
                && string_prop(s, i, vr::ETrackedDeviceProperty_Prop_SerialNumber_String).as_deref()
                    == Some(serial)
        }))
    }

    pub(super) unsafe fn tracker(
        &mut self,
        index: usize,
        tracked: u32,
        from: [f32; 3],
        at: Option<[f32; 3]>,
        up: Option<[f32; 3]>,
    ) -> Result<Value, String> {
        if index >= TRACKERS {
            return Err(format!("trackers go from 0 to {}", TRACKERS - 1));
        }
        let serial = tracker_serial(index);
        let rotation = at.map_or([1.0, 0.0, 0.0, 0.0], |at| look_rotation_up(from, at, up));
        let (position, rotation) = to_raw(&self.raw_from_standing()?, from, rotation);
        self.devices.set_tracker(
            index,
            Tracker {
                present: 1,
                tracked,
                position,
                rotation,
            },
        );
        self.settle()?;
        let until = Instant::now() + CONNECT;
        loop {
            if let Some(device) = self.device_by_serial(&serial)? {
                return Ok(json!({ "device": device, "serial": serial }));
            }
            if Instant::now() > until {
                return Err(format!("tracker {index} did not connect"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_roles_become_settings_by_device_path() {
        let roles = [
            Some("waist".to_string()),
            None,
            Some("left_foot".to_string()),
        ];
        assert_eq!(
            tracker_role_settings(&roles).unwrap(),
            [
                (
                    "/devices/steamvr_test_rig/steamvr-test-rig-tracker-0".to_string(),
                    "TrackerRole_Waist".to_string()
                ),
                (
                    "/devices/steamvr_test_rig/steamvr-test-rig-tracker-2".to_string(),
                    "TrackerRole_LeftFoot".to_string()
                ),
            ]
        );
        assert_eq!(tracker_role_settings(&[]).unwrap(), []);
        let e = tracker_role_settings(&[Some("tail".into())]).unwrap_err();
        assert!(e.contains("tail"), "{e}");
        assert!(tracker_role_settings(&vec![None; TRACKERS + 1]).is_err());
        assert_eq!(tracker_role_settings(&vec![None; TRACKERS]).unwrap(), []);
    }
}
