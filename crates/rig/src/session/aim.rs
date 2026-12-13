//! Pointing a hand: with its raw −Z, or with its aim part (the part of its render model
//! SteamVR draws the laser from: OpenXR's aim, else the tip), and at overlays.

use std::ffi::{c_char, CStr, CString};

use openvr_bindings as vr;
use serde_json::{json, Value};

use super::{f, role, table, Rig};
use crate::command::Side;
use crate::geometry::{aim, aim_at, raw_for_aim, Matrix};
use crate::Hand;

/// What a hand's buttons do while it aims.
pub(crate) struct Grip {
    pub(crate) trigger: bool,
    pub(crate) a: bool,
    pub(crate) stick: [f32; 2],
}

impl Rig {
    pub(super) unsafe fn aim(
        &self,
        side: Side,
        key: &str,
        grip: Grip,
        uv: Option<[f32; 2]>,
        aim_part: bool,
    ) -> Result<Value, String> {
        let h = self.find(key)?.ok_or_else(|| format!("no overlay {key}"))?;
        let (_, m) = self
            .world(h)?
            .ok_or("the overlay is not placed in the room")?;
        let (from, at) = match uv {
            None => aim(&m, 0.3),
            Some(uv) => {
                let o = self.session()?.overlay;
                let mut width = 0.0;
                super::overlay::ok(f!(o, GetOverlayWidthInMeters)(h, &mut width), "width")?;
                let (mut w, mut ht) = (0, 0);
                f!(o, GetOverlayImageData)(h, std::ptr::null_mut(), 0, &mut w, &mut ht);
                if w == 0 {
                    return Err("the overlay has no image".into());
                }
                aim_at(&m, [width, width * ht as f32 / w as f32], uv, 0.3)
            }
        };
        let hand = Hand {
            a: u32::from(grip.a),
            stick: grip.stick,
            ..self
                .pointing(side, from, at, None, aim_part)?
                .trigger(grip.trigger)
        };
        self.set_hand(side, hand)?;
        Ok(json!({ "from": from, "at": at }))
    }

    /// A tracked hand at `from` pointing at `at`, in standing space, its top toward `up`: with
    /// its raw −Z, or with its aim part when `aim_part`.
    pub(super) unsafe fn pointing(
        &self,
        side: Side,
        from: [f32; 3],
        at: [f32; 3],
        up: Option<[f32; 3]>,
        aim_part: bool,
    ) -> Result<Hand, String> {
        let pointing = Hand {
            rotation: crate::look_rotation_up(from, at, up),
            ..Hand::pointing(from, at)
        };
        if !aim_part {
            return Ok(pointing);
        }
        let s = self.session()?.system;
        let which = match side {
            Side::Left => vr::ETrackedControllerRole_TrackedControllerRole_LeftHand,
            Side::Right => vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
        };
        let index = role(s, which)?.ok_or("the hand has no device")?;
        Ok(match aim_local(s, index)? {
            Some(local) => {
                let (position, rotation) = raw_for_aim(from, at, up, &local);
                Hand {
                    position,
                    rotation,
                    ..pointing
                }
            }
            None => pointing,
        })
    }
}

/// The aim part of device `index` in its own space, or `None` when its model has none.
unsafe fn aim_local(
    system: &vr::VR_IVRSystem_FnTable,
    index: u32,
) -> Result<Option<Matrix>, String> {
    let models = table::<vr::VR_IVRRenderModels_FnTable>(vr::IVRRenderModels_Version)?;
    let (Some(prop), Some(get)) = (
        system.GetStringTrackedDeviceProperty,
        models.GetComponentState,
    ) else {
        return Ok(None);
    };
    let mut buf = [0 as c_char; 256];
    let mut error = vr::ETrackedPropertyError_TrackedProp_Success;
    let n = prop(
        index,
        vr::ETrackedDeviceProperty_Prop_RenderModelName_String,
        buf.as_mut_ptr(),
        buf.len() as u32,
        &mut error,
    );
    if n == 0 || error != vr::ETrackedPropertyError_TrackedProp_Success {
        return Ok(None);
    }
    let model: CString = CStr::from_ptr(buf.as_ptr()).to_owned();
    let parts: [&[u8]; 2] = [
        vr::k_pch_Controller_Component_OpenXR_Aim,
        vr::k_pch_Controller_Component_Tip,
    ];
    Ok(parts.into_iter().find_map(|part| {
        let mut controller: vr::VRControllerState_t = std::mem::zeroed();
        let mut mode = vr::RenderModel_ControllerMode_State_t {
            bScrollWheelVisible: false,
        };
        let mut state: vr::RenderModel_ComponentState_t = std::mem::zeroed();
        get(
            model.as_ptr().cast_mut(),
            part.as_ptr().cast::<c_char>().cast_mut(),
            &mut controller,
            &mut mode,
            &mut state,
        )
        .then_some(state.mTrackingToComponentLocal.m)
    }))
}
