//! SteamVR's events, as the rig sees them: kept (the last [`KEEP`]) so a test can read
//! what happened since it last looked.

use std::collections::VecDeque;

use openvr_bindings as vr;
use serde_json::{json, Value};

/// How many events are kept.
const KEEP: usize = 512;

/// The events seen so far, numbered from 1.
#[derive(Default)]
pub(crate) struct Events {
    kept: VecDeque<Value>,
    last: u64,
}

impl Events {
    pub(crate) fn push(&mut self, event: &vr::VREvent_t) {
        self.last += 1;
        self.kept.push_back(describe(self.last, event));
        if self.kept.len() > KEEP {
            self.kept.pop_front();
        }
    }

    /// Events after number `since`: `events`, their `types`, and `last` (the number of the
    /// last event seen, for the next `since`).
    pub(crate) fn since(&self, since: u64) -> Value {
        let events: Vec<&Value> = self
            .kept
            .iter()
            .filter(|e| e["seq"].as_u64().is_some_and(|n| n > since))
            .collect();
        let types: Vec<&Value> = events.iter().map(|e| &e["type"]).collect();
        json!({ "events": events, "types": types, "last": self.last })
    }
}

macro_rules! names {
    ($t:expr; $($n:ident),* $(,)?) => {
        match $t {
            $( vr::$n => Some(&stringify!($n)["EVREventType_VREvent_".len()..]), )*
            _ => None,
        }
    };
}

/// SteamVR's name for an event type (`DashboardActivated`), for the common ones.
fn name(t: u32) -> Option<&'static str> {
    names!(t;
        EVREventType_VREvent_TrackedDeviceActivated,
        EVREventType_VREvent_TrackedDeviceDeactivated,
        EVREventType_VREvent_TrackedDeviceUpdated,
        EVREventType_VREvent_TrackedDeviceUserInteractionStarted,
        EVREventType_VREvent_TrackedDeviceUserInteractionEnded,
        EVREventType_VREvent_TrackedDeviceRoleChanged,
        EVREventType_VREvent_ButtonPress,
        EVREventType_VREvent_ButtonUnpress,
        EVREventType_VREvent_ButtonTouch,
        EVREventType_VREvent_ButtonUntouch,
        EVREventType_VREvent_MouseButtonDown,
        EVREventType_VREvent_MouseButtonUp,
        EVREventType_VREvent_FocusEnter,
        EVREventType_VREvent_FocusLeave,
        EVREventType_VREvent_InputFocusCaptured,
        EVREventType_VREvent_InputFocusReleased,
        EVREventType_VREvent_InputFocusChanged,
        EVREventType_VREvent_SceneApplicationChanged,
        EVREventType_VREvent_SceneApplicationStateChanged,
        EVREventType_VREvent_SceneApplicationUsingWrongGraphicsAdapter,
        EVREventType_VREvent_OverlayShown,
        EVREventType_VREvent_OverlayHidden,
        EVREventType_VREvent_OverlayFocusChanged,
        EVREventType_VREvent_DashboardActivated,
        EVREventType_VREvent_DashboardDeactivated,
        EVREventType_VREvent_ProcessConnected,
        EVREventType_VREvent_ProcessDisconnected,
        EVREventType_VREvent_ProcessQuit,
        EVREventType_VREvent_Quit,
        EVREventType_VREvent_EnterStandbyMode,
        EVREventType_VREvent_LeaveStandbyMode,
        EVREventType_VREvent_ChaperoneUniverseHasChanged,
        EVREventType_VREvent_Compositor_ApplicationNotResponding,
        EVREventType_VREvent_Compositor_ApplicationResumed,
        EVREventType_VREvent_Input_HapticVibration,
        EVREventType_VREvent_Input_BindingLoadSuccessful,
        EVREventType_VREvent_Input_BindingLoadFailed,
        EVREventType_VREvent_ActionBindingReloaded,
    )
}

fn describe(seq: u64, e: &vr::VREvent_t) -> Value {
    let mut v = json!({
        "seq": seq,
        "type": name(e.eventType).map_or_else(|| json!(e.eventType), |n| json!(n)),
        "device": (e.trackedDeviceIndex != vr::k_unTrackedDeviceIndexInvalid).then_some(e.trackedDeviceIndex),
        "age": e.eventAgeSeconds,
    });
    // SAFETY: the union member read is the one SteamVR fills for this event type.
    unsafe {
        match e.eventType {
            vr::EVREventType_VREvent_ButtonPress
            | vr::EVREventType_VREvent_ButtonUnpress
            | vr::EVREventType_VREvent_ButtonTouch
            | vr::EVREventType_VREvent_ButtonUntouch => {
                v["button"] = e.data.controller.button.into();
            }
            vr::EVREventType_VREvent_SceneApplicationChanged
            | vr::EVREventType_VREvent_ProcessConnected
            | vr::EVREventType_VREvent_ProcessDisconnected
            | vr::EVREventType_VREvent_ProcessQuit
            | vr::EVREventType_VREvent_Quit
            | vr::EVREventType_VREvent_InputFocusChanged => {
                v["pid"] = e.data.process.pid.into();
            }
            _ => {}
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(t: u32) -> vr::VREvent_t {
        // SAFETY: a plain C struct; all zeros is valid.
        let mut e: vr::VREvent_t = unsafe { std::mem::zeroed() };
        e.eventType = t;
        e.trackedDeviceIndex = vr::k_unTrackedDeviceIndexInvalid;
        e
    }

    #[test]
    fn events_are_numbered_named_and_read_since_a_number() {
        let mut events = Events::default();
        events.push(&event(vr::EVREventType_VREvent_DashboardActivated));
        events.push(&event(vr::EVREventType_VREvent_DashboardDeactivated));
        events.push(&event(65_000));
        let all = events.since(0);
        assert_eq!(all["last"], 3);
        assert_eq!(
            all["types"],
            json!(["DashboardActivated", "DashboardDeactivated", 65_000])
        );
        assert_eq!(all["events"][0]["device"], Value::Null);
        let later = events.since(2);
        assert_eq!(later["types"], json!([65_000]));
        assert_eq!(events.since(3)["events"], json!([]));
        for _ in 0..KEEP + 10 {
            events.push(&event(vr::EVREventType_VREvent_Quit));
        }
        assert_eq!(events.since(0)["events"].as_array().unwrap().len(), KEEP);
    }
}
