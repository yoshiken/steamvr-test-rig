//! A minimal scene app: every frame it waits for poses and submits a plain gray picture to
//! both eyes. With no scene app the compositor draws only when an overlay changes, so the
//! view would not follow the headset; with this it draws every frame, over a background that
//! is the same in every capture.
//!
//! It runs in a process of its own (`steamvr-test-rig scene-app`): SteamVR refuses settings
//! writes from a scene app, and the rig itself must stay an overlay app to make them.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use openvr_bindings as vr;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};

use crate::d3d::{adapter, device};
use crate::BACKGROUND;

type Compositor = &'static vr::VR_IVRCompositor_FnTable;

/// The scene app's process, stopped on drop.
pub(crate) struct Scene {
    child: Child,
}

impl Scene {
    /// Starts a copy of the rig as the scene app (it inherits the isolated SteamVR's
    /// environment). It ends when its stdin closes, so it never outlives the rig.
    pub(crate) fn start() -> Result<Self, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let child = Command::new(me)
            .arg("scene-app")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("scene app: {e}"))?;
        Ok(Self { child })
    }

    /// Whether it is still running.
    pub(crate) fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while self.running() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The scene app's process: joins SteamVR as a scene app and submits frames until stdin
/// closes. Returns the exit code.
pub fn scene_app() -> i32 {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        flag.store(true, Ordering::Relaxed);
    });
    // SAFETY: OpenVR is initialized here and shut down below; nothing else uses it.
    unsafe {
        let mut error = vr::EVRInitError_VRInitError_None;
        vr::VR_InitInternal(&mut error, vr::EVRApplicationType_VRApplication_Scene);
        if error != vr::EVRInitError_VRInitError_None {
            eprintln!("scene app: VR_Init: {error}");
            return 1;
        }
        let code = match frames(&stop) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("scene app: {e}");
                1
            }
        };
        vr::VR_ShutdownInternal();
        code
    }
}

unsafe fn frames(stop: &AtomicBool) -> Result<(), String> {
    let system = crate::session::table::<vr::VR_IVRSystem_FnTable>(vr::IVRSystem_Version)?;
    let compositor =
        crate::session::table::<vr::VR_IVRCompositor_FnTable>(vr::IVRCompositor_Version)?;
    let (device, _context) = device(adapter(system))?;
    let texture = gray(&device)?;
    run(compositor, &texture, stop);
    Ok(())
}

fn gray(
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
) -> Result<ID3D11Texture2D, String> {
    const SIZE: u32 = 16;
    let pixels = BACKGROUND.repeat((SIZE * SIZE) as usize);
    let desc = D3D11_TEXTURE2D_DESC {
        Width: SIZE,
        Height: SIZE,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: SIZE * 4,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: `data` points at SIZE × SIZE RGBA pixels that outlive the call.
    unsafe { device.CreateTexture2D(&desc, Some(&data), Some(&mut texture)) }
        .map_err(|e| format!("scene texture: {e}"))?;
    texture.ok_or_else(|| "no scene texture".into())
}

unsafe fn run(compositor: Compositor, texture: &ID3D11Texture2D, stop: &AtomicBool) {
    let (Some(wait), Some(submit)) = (compositor.WaitGetPoses, compositor.Submit) else {
        return;
    };
    let mut poses = [std::mem::zeroed::<vr::TrackedDevicePose_t>(); 16];
    let mut tex = vr::Texture_t {
        handle: texture.as_raw(),
        eType: vr::ETextureType_TextureType_DirectX,
        eColorSpace: vr::EColorSpace_ColorSpace_Auto,
    };
    // Each new error once, on stderr: a scene app that cannot submit leaves captures blank.
    let mut said = None;
    let mut say = |what: &str, e: vr::EVRCompositorError| {
        if e != vr::EVRCompositorError_VRCompositorError_None && said != Some((what.len(), e)) {
            eprintln!("scene app: {what}: compositor error {e}");
            said = Some((what.len(), e));
        }
    };
    while !stop.load(Ordering::Relaxed) {
        let e = wait(
            poses.as_mut_ptr(),
            poses.len() as u32,
            std::ptr::null_mut(),
            0,
        );
        say("WaitGetPoses", e);
        if e != vr::EVRCompositorError_VRCompositorError_None {
            // Not the scene app (yet), or the compositor is away: try again shortly.
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }
        for eye in [vr::EVREye_Eye_Left, vr::EVREye_Eye_Right] {
            let e = submit(
                eye,
                &mut tex,
                std::ptr::null_mut(),
                vr::EVRSubmitFlags_Submit_Default,
            );
            say("Submit", e);
        }
    }
}
