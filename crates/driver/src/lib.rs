//! A SteamVR driver for tests only: a headset, controllers and trackers whose poses,
//! inputs and hand skeletons come from shared memory that `steamvr-test-rig` writes, with a windowless
//! direct-mode display that hands the rig what the headset would show. Only the isolated
//! SteamVR `steamvr-test-rig` lays out loads it; nothing registers it with the user's
//! SteamVR. All of it is in `shim/`.

#[cfg(windows)]
extern "C" {
    fn steamvr_test_rig_factory(
        interface_name: *const std::ffi::c_char,
        return_code: *mut std::ffi::c_int,
    ) -> *mut std::ffi::c_void;
}

/// SteamVR's driver entry point.
///
/// # Safety
/// Called by vrserver with a valid C string and a valid (or null) return code pointer.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "C" fn HmdDriverFactory(
    interface_name: *const std::ffi::c_char,
    return_code: *mut std::ffi::c_int,
) -> *mut std::ffi::c_void {
    steamvr_test_rig_factory(interface_name, return_code)
}

#[cfg(all(test, windows))]
mod pixels;
