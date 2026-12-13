//! Overlays: what SteamVR shows for one (another app's, by key), and the rig's own markers.

use openvr_bindings as vr;
use serde_json::{json, Value};

use super::{at, cstr, f, ptr, role, Rig};
use crate::geometry::{mul, origin, Matrix};

pub(super) fn ok(e: vr::EVROverlayError, what: &str) -> Result<(), String> {
    if e == vr::EVROverlayError_VROverlayError_None {
        Ok(())
    } else {
        Err(format!("{what}: overlay error {e}"))
    }
}

impl Rig {
    pub(super) unsafe fn find(&self, key: &str) -> Result<Option<u64>, String> {
        let o = self.session()?.overlay;
        let key = cstr(key)?;
        let mut handle = 0;
        let e = f!(o, FindOverlay)(ptr(&key), &mut handle);
        Ok((e == vr::EVROverlayError_VROverlayError_None && handle != 0).then_some(handle))
    }

    /// The overlay's pose in standing space, with the device it follows
    /// (`k_unTrackedDeviceIndexInvalid` when fixed in the room).
    pub(super) unsafe fn world(&self, h: u64) -> Result<Option<(u32, Matrix)>, String> {
        let (o, s) = (self.session()?.overlay, self.session()?.system);
        let mut kind = 0;
        ok(
            f!(o, GetOverlayTransformType)(h, &mut kind),
            "transform type",
        )?;
        if kind == vr::VROverlayTransformType_VROverlayTransform_Absolute {
            let (mut universe, mut m) = (0, vr::HmdMatrix34_t { m: [[0.0; 4]; 3] });
            ok(
                f!(o, GetOverlayTransformAbsolute)(h, &mut universe, &mut m),
                "absolute transform",
            )?;
            return match universe {
                vr::ETrackingUniverseOrigin_TrackingUniverseStanding => {
                    Ok(Some((vr::k_unTrackedDeviceIndexInvalid, m.m)))
                }
                vr::ETrackingUniverseOrigin_TrackingUniverseRawAndUncalibrated => {
                    let standing_from_raw = f!(s, GetRawZeroPoseToStandingAbsoluteTrackingPose)().m;
                    Ok(Some((
                        vr::k_unTrackedDeviceIndexInvalid,
                        mul(&standing_from_raw, &m.m),
                    )))
                }
                other => Err(format!("overlay fixed in universe {other}, not standing")),
            };
        }
        if kind != vr::VROverlayTransformType_VROverlayTransform_TrackedDeviceRelative {
            return Ok(None);
        }
        let (mut device, mut rel) = (0, vr::HmdMatrix34_t { m: [[0.0; 4]; 3] });
        ok(
            f!(o, GetOverlayTransformTrackedDeviceRelative)(h, &mut device, &mut rel),
            "relative transform",
        )?;
        let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 16];
        f!(s, GetDeviceToAbsoluteTrackingPose)(
            vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
            0.0,
            poses.as_mut_ptr(),
            poses.len() as u32,
        );
        let pose = poses
            .get(device as usize)
            .ok_or("device index out of range")?;
        Ok(Some((
            device,
            mul(&pose.mDeviceToAbsoluteTracking.m, &rel.m),
        )))
    }

    /// Drains the rig's event queue (keeping the events for `events`): SteamVR keeps an app's
    /// view of other overlays current through it.
    pub(super) unsafe fn pump(&self) -> Result<(), String> {
        let s = self.session()?.system;
        let mut event = std::mem::zeroed::<vr::VREvent_t>();
        let size = std::mem::size_of::<vr::VREvent_t>() as u32;
        while f!(s, PollNextEvent)(&mut event, size) {
            self.events.borrow_mut().push(&event);
        }
        Ok(())
    }

    pub(super) unsafe fn overlay(&self, key: &str) -> Result<Value, String> {
        self.pump()?;
        let (o, s) = (self.session()?.overlay, self.session()?.system);
        let Some(h) = self.find(key)? else {
            return Ok(json!({ "exists": false }));
        };
        let (mut alpha, mut width, mut sort) = (0.0, 0.0, 0);
        ok(f!(o, GetOverlayAlpha)(h, &mut alpha), "alpha")?;
        ok(f!(o, GetOverlayWidthInMeters)(h, &mut width), "width")?;
        ok(f!(o, GetOverlaySortOrder)(h, &mut sort), "sort order")?;
        let world = self.world(h)?;
        let device = world.and_then(|(device, _)| {
            let is = |r| role(s, r).ok().flatten() == Some(device);
            if is(vr::ETrackedControllerRole_TrackedControllerRole_LeftHand) {
                Some("left")
            } else if is(vr::ETrackedControllerRole_TrackedControllerRole_RightHand) {
                Some("right")
            } else if device == vr::k_unTrackedDeviceIndex_Hmd {
                Some("head")
            } else {
                None
            }
        });
        Ok(json!({
            "exists": true,
            "visible": f!(o, IsOverlayVisible)(h),
            "alpha": alpha,
            "width": width,
            "sort_order": sort,
            "device": device,
            "center": world.map(|(_, m)| origin(&m)),
            "image": image(o, h)?,
        }))
    }

    pub(super) unsafe fn marker(
        &mut self,
        key: &str,
        center: [f32; 3],
        width: f32,
        color: [u8; 4],
    ) -> Result<Value, String> {
        let o = self.session()?.overlay;
        let h = match self.markers.get(key) {
            Some(&h) => h,
            None => {
                let (k, name) = (cstr(key)?, cstr(&format!("steamvr-test-rig marker {key}"))?);
                let mut h = 0;
                ok(
                    f!(o, CreateOverlay)(ptr(&k), ptr(&name), &mut h),
                    "create marker",
                )?;
                self.markers.insert(key.to_owned(), h);
                h
            }
        };
        let mut pixels: Vec<u8> = color.repeat(16 * 16);
        ok(
            f!(o, SetOverlayRaw)(h, pixels.as_mut_ptr().cast(), 16, 16, 4),
            "marker pixels",
        )?;
        ok(f!(o, SetOverlayWidthInMeters)(h, width), "marker width")?;
        let mut m = vr::HmdMatrix34_t { m: at(center) };
        ok(
            f!(o, SetOverlayTransformAbsolute)(
                h,
                vr::ETrackingUniverseOrigin_TrackingUniverseStanding,
                &mut m,
            ),
            "marker transform",
        )?;
        ok(f!(o, ShowOverlay)(h), "show marker")?;
        // The compositor shows it a frame or two later.
        std::thread::sleep(std::time::Duration::from_millis(100));
        Ok(json!({}))
    }

    pub(super) unsafe fn remove_marker(&mut self, key: &str) -> Result<Value, String> {
        let o = self.session()?.overlay;
        let h = self
            .markers
            .remove(key)
            .ok_or_else(|| format!("no marker {key}"))?;
        ok(f!(o, DestroyOverlay)(h), "destroy marker")?;
        Ok(json!({}))
    }

    pub(super) fn remove_markers(&mut self) {
        let keys: Vec<String> = self.markers.keys().cloned().collect();
        for key in keys {
            // SAFETY: markers exist only while the session does.
            let _ = unsafe { self.remove_marker(&key) };
        }
    }
}

/// The overlay's texture as SteamVR has it: size and mean color (straight RGBA). SteamVR
/// returns only the size for some textures (Direct3D RGBA ones read back as zeros).
unsafe fn image(o: &vr::VR_IVROverlay_FnTable, h: u64) -> Result<Value, String> {
    let (mut w, mut ht) = (0, 0);
    let e = f!(o, GetOverlayImageData)(h, std::ptr::null_mut(), 0, &mut w, &mut ht);
    if e != vr::EVROverlayError_VROverlayError_ArrayTooSmall || w == 0 || ht == 0 {
        return Ok(Value::Null);
    }
    let mut buf = vec![0u8; (w * ht * 4) as usize];
    ok(
        f!(o, GetOverlayImageData)(
            h,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut w,
            &mut ht,
        ),
        "image data",
    )?;
    let mut sum = [0u64; 4];
    for px in buf.as_chunks::<4>().0 {
        for (s, &c) in sum.iter_mut().zip(px) {
            *s += u64::from(c);
        }
    }
    let n = u64::from(w * ht);
    Ok(json!({ "width": w, "height": ht, "mean": sum.map(|s| s / n) }))
}
