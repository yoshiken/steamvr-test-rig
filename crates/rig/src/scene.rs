//! A minimal scene app: every frame it waits for poses and submits a plain gray picture to
//! both eyes. With no scene app the compositor draws only when an overlay changes, so the
//! view would not follow the headset; with this it draws every frame, over a background that
//! is the same in every capture.
//!
//! It runs in a process of its own (`steamvr-test-rig scene-app`): SteamVR refuses settings
//! writes from a scene app, and the rig itself must stay an overlay app to make them.
//!
//! With options it stands in for an app under test, to try a setup (`launch` it with
//! `start {"scene": false}`): `--color R,G,B` submits that color instead, `--pulse MS` asks
//! for vibration every `MS` milliseconds, `--report FILE` reads every input through SteamVR
//! Input and writes what it got to `FILE` ([`crate::probe`]), and `--detached` runs until killed instead of until stdin
//! closes.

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
use crate::probe::Probe;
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

    /// Its process id.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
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

/// What the scene app does (its command-line options).
#[derive(Debug, Clone, PartialEq)]
pub struct SceneOptions {
    /// The color it submits.
    pub color: [u8; 4],
    /// Ask the right hand to vibrate this often.
    pub pulse: Option<std::time::Duration>,
    /// Run until killed, not until stdin closes.
    pub detached: bool,
    /// Report what SteamVR Input gives the app to this file.
    pub report: Option<std::path::PathBuf>,
}

impl SceneOptions {
    /// Reads `--color R,G,B`, `--pulse MS`, `--detached`.
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            color: BACKGROUND,
            pulse: None,
            detached: false,
            report: None,
        };
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--color" => {
                    let v = value()?;
                    let c: Vec<u8> = v
                        .split(',')
                        .map(|n| n.trim().parse::<u8>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| format!("--color takes R,G,B, not {v}"))?;
                    let [r, g, b] = c[..] else {
                        return Err(format!("--color takes R,G,B, not {v}"));
                    };
                    options.color = [r, g, b, 255];
                }
                "--pulse" => {
                    let v = value()?;
                    let ms = v
                        .parse::<u64>()
                        .map_err(|_| format!("--pulse takes MS, not {v}"))?;
                    options.pulse = Some(std::time::Duration::from_millis(ms.max(1)));
                }
                "--detached" => options.detached = true,
                "--report" => options.report = Some(value()?.into()),
                other => return Err(format!("scene-app: unknown flag {other}")),
            }
        }
        Ok(options)
    }
}

/// Whether `exe` is named as the rig is (SteamVR would take it for the rig's app).
pub fn is_the_rig(exe: &std::path::Path) -> bool {
    exe.file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("steamvr-test-rig"))
}

/// The scene app's process: joins SteamVR as a scene app and submits frames until stdin
/// closes (or forever, `detached`). Returns the exit code.
pub fn scene_app(options: &SceneOptions) -> i32 {
    if options.report.is_some() && is_the_rig(&std::env::current_exe().unwrap_or_default()) {
        eprintln!(
            "scene-app --report: run a copy of the rig under another name (SteamVR takes \
             programs with one name for one app, and the rig itself is a legacy-input app)"
        );
        return 2;
    }
    let stop = Arc::new(AtomicBool::new(false));
    if !options.detached {
        let flag = stop.clone();
        std::thread::spawn(move || {
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            flag.store(true, Ordering::Relaxed);
        });
    }
    // SAFETY: OpenVR is initialized here and shut down below; nothing else uses it.
    unsafe {
        let mut error = vr::EVRInitError_VRInitError_None;
        vr::VR_InitInternal(&mut error, vr::EVRApplicationType_VRApplication_Scene);
        if error != vr::EVRInitError_VRInitError_None {
            eprintln!("scene app: VR_Init: {error}");
            return 1;
        }
        let code = match frames(options, &stop) {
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

unsafe fn frames(options: &SceneOptions, stop: &AtomicBool) -> Result<(), String> {
    let system = crate::session::table::<vr::VR_IVRSystem_FnTable>(vr::IVRSystem_Version)?;
    let compositor =
        crate::session::table::<vr::VR_IVRCompositor_FnTable>(vr::IVRCompositor_Version)?;
    let (device, _context) = device(adapter(system))?;
    let texture = solid(&device, options.color)?;
    let mut probe = match &options.report {
        Some(path) => Some(Probe::new(path)?),
        None => None,
    };
    let mut last_pulse: Option<std::time::Instant> = None;
    let mut pulsed: Option<u32> = None;
    let mut tick = || {
        // As apps do each frame: take SteamVR's events.
        if let Some(poll) = system.PollNextEvent {
            let mut event = std::mem::zeroed::<vr::VREvent_t>();
            while poll(&mut event, size_of::<vr::VREvent_t>() as u32) {}
        }
        if let Some(every) = options.pulse {
            if last_pulse.is_none_or(|t| t.elapsed() >= every) {
                last_pulse = Some(std::time::Instant::now());
                match probe.as_mut() {
                    // An app on SteamVR Input vibrates through its haptic action.
                    Some(p) => p.vibrate_right(),
                    None => {
                        let device = legacy_pulse(
                            system,
                            vr::ETrackedControllerRole_TrackedControllerRole_RightHand,
                        );
                        if pulsed != Some(device) {
                            // To the app's log: which device it vibrates.
                            println!("scene-app: pulsing the right hand, device {device}");
                            pulsed = Some(device);
                        }
                    }
                }
            }
        }
        if let Some(p) = probe.as_mut() {
            p.tick();
        }
    };
    run(compositor, &texture, &mut tick, stop);
    Ok(())
}

/// Asks a hand to vibrate through the legacy `TriggerHapticPulse`, which SteamVR turns into
/// the controller's `/output/haptic`.
/// Returns the device (`k_unTrackedDeviceIndexInvalid` when no device has the role).
unsafe fn legacy_pulse(
    system: &'static vr::VR_IVRSystem_FnTable,
    role: vr::ETrackedControllerRole,
) -> u32 {
    let (Some(index), Some(pulse)) = (
        system.GetTrackedDeviceIndexForControllerRole,
        system.TriggerHapticPulse,
    ) else {
        return vr::k_unTrackedDeviceIndexInvalid;
    };
    let device = index(role);
    if device != vr::k_unTrackedDeviceIndexInvalid {
        pulse(device, 0, 3000);
    }
    device
}

fn solid(
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    color: [u8; 4],
) -> Result<ID3D11Texture2D, String> {
    const SIZE: u32 = 16;
    let pixels = color.repeat((SIZE * SIZE) as usize);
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

unsafe fn run(
    compositor: Compositor,
    texture: &ID3D11Texture2D,
    tick: &mut dyn FnMut(),
    stop: &AtomicBool,
) {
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
        tick();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<SceneOptions, String> {
        SceneOptions::parse(args.iter().map(|s| (*s).to_string()))
    }

    #[test]
    fn the_scene_app_is_gray_and_still_unless_told() {
        let plain = parse(&[]).unwrap();
        assert_eq!(plain.color, BACKGROUND);
        assert_eq!((plain.pulse, plain.detached), (None, false));
        assert_eq!(plain.report, None);
        let o = parse(&[
            "--color",
            "0, 0,200",
            "--pulse",
            "250",
            "--detached",
            "--report",
            "r.json",
        ])
        .unwrap();
        assert_eq!(o.report, Some("r.json".into()));
        assert_eq!(o.color, [0, 0, 200, 255]);
        assert_eq!(o.pulse, Some(std::time::Duration::from_millis(250)));
        assert!(o.detached);
        assert!(parse(&["--color", "1,2"]).is_err());
        assert!(parse(&["--color", "1,2,300"]).is_err());
        assert!(parse(&["--pulse"]).is_err());
        assert!(parse(&["--fly"]).is_err());
    }

    #[test]
    fn a_reporting_scene_app_must_not_be_named_as_the_rig() {
        assert!(is_the_rig(std::path::Path::new(
            "C:/x/steamvr-test-rig.exe"
        )));
        assert!(is_the_rig(std::path::Path::new("STEAMVR-TEST-RIG.EXE")));
        assert!(!is_the_rig(std::path::Path::new("C:/x/probe-app.exe")));
    }
}
