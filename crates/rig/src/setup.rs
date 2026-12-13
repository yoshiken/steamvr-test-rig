//! An isolated SteamVR: its own config, logs and driver list under one folder, picked up
//! through `VR_PATHREG_OVERRIDE`, `VR_CONFIG_PATH` and `VR_LOG_PATH`. The user's SteamVR
//! settings are never read or written, and the drivers they registered (Virtual Desktop and
//! others) are never loaded. Only the user's runtime path is read, to find SteamVR.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The test driver's name, as SteamVR knows it (`driver_<name>.dll`, `driver_<name>` settings).
pub const DRIVER: &str = "steamvr_test_rig";

/// SteamVR's processes: none may be up when a run starts (they could be the user's), and the
/// rig stops them all when it ends.
pub const STEAMVR: [&str; 6] = [
    "vrstartup.exe",
    "vrmonitor.exe",
    "vrdashboard.exe",
    "vrwebhelper.exe",
    "vrcompositor.exe",
    "vrserver.exe",
];

/// What the isolated SteamVR looks like.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Everything goes under here (made fresh each run, except the logs).
    pub root: PathBuf,
    /// The built test driver (`driver_steamvr_test_rig.dll`).
    pub driver_dll: PathBuf,
    /// Render size per eye, in pixels: also the size of a capture.
    pub render: [u32; 2],
}

/// A laid-out isolated SteamVR.
#[derive(Debug, Clone, PartialEq)]
pub struct Isolated {
    /// The root folder.
    pub root: PathBuf,
    /// SteamVR's logs (`vrserver.txt`, `vrcompositor.txt`, …).
    pub logs: PathBuf,
    /// The variables that point OpenVR clients, and the SteamVR they start, at this layout.
    /// The app under test needs them too.
    pub env: Vec<(String, String)>,
}

/// `steamvr.vrsettings` for the run: the test driver as the only driver, no home, no status
/// window, no standby.
pub fn steamvr_settings(other_drivers: &[String], render: [u32; 2]) -> Value {
    let mut settings = json!({
        "steamvr": {
            "requireHmd": true,
            "forcedDriver": DRIVER,
            "activateMultipleDrivers": false,
            "enableHomeApp": false,
            "showMirrorView": false,
            // No SteamVR status window popping up in front of the user during a run.
            "startMonitorFromAppLaunch": false,
            // Nor the dashboard: it would cover the view and take the controllers.
            "startDashboardFromAppLaunch": false,
            // Captures are the render size, not what SteamVR picks for this GPU.
            "supersampleManualOverride": true,
            "supersampleScale": 1.0,
        },
        // The headset reports itself worn, but nothing moves it between commands: no
        // screens-off, and no paused compositor (overlay changes would wait for it).
        "power": { "turnOffScreensTimeout": 86400, "pauseCompositorOnStandby": false },
    });
    settings[format!("driver_{DRIVER}")] = json!({
        "enable": true,
        "renderWidth": render[0],
        "renderHeight": render[1],
    });
    // SteamVR's own drivers folder can hold third-party drivers too: only ours may load.
    for name in other_drivers.iter().filter(|n| n.as_str() != DRIVER) {
        settings[format!("driver_{name}")] = json!({ "enable": false });
    }
    settings
}

/// `chaperone_info.vrchap`: a 2 m square room for the driver's universe (2). Without one,
/// SteamVR refuses to move the standing origin, and it refuses a room without walls.
pub fn chaperone() -> Value {
    json!({
        "jsonid": "chaperone_info",
        "universes": [{
            "collision_bounds": [
                [[-1, 0, -1], [-1, 2.4, -1], [1, 2.4, -1], [1, 0, -1]],
                [[1, 0, -1], [1, 2.4, -1], [1, 2.4, 1], [1, 0, 1]],
                [[1, 0, 1], [1, 2.4, 1], [-1, 2.4, 1], [-1, 0, 1]],
                [[-1, 0, 1], [-1, 2.4, 1], [-1, 2.4, -1], [-1, 0, -1]],
            ],
            "play_area": [2, 2],
            "seated": { "translation": [0, 0, 0], "yaw": 0 },
            "standing": { "translation": [0, 0, 0], "yaw": 0 },
            "universeID": "2",
        }],
        "version": 5,
    })
}

/// `openvrpaths.vrpath`: the user's runtime, our config and logs, and only our driver.
pub fn pathreg(config: &Path, logs: &Path, driver: &Path, runtime: &[String]) -> Value {
    json!({
        "config": [config],
        "external_drivers": [driver],
        "jsonid": "vrpathreg",
        "log": [logs],
        "runtime": runtime,
        "version": 1,
    })
}

/// The driver's `driver.vrdrivermanifest`.
pub fn manifest() -> Value {
    json!({
        "alwaysActivate": true,
        "name": DRIVER,
        "directory": "",
        "resourceOnly": false,
        "hmd_presence": ["*.*"],
    })
}

/// Names the SteamVR runtime folders (`;`-separated) in place of the user's
/// `openvrpaths.vrpath`. The rig passes it on (in [`Isolated::env`]), so a runner that swaps
/// `LOCALAPPDATA` for its own (to isolate the app under test) still finds SteamVR.
pub const RUNTIME_ENV: &str = "STEAMVR_TEST_RIG_RUNTIME";

/// The runtime folders the user's SteamVR is installed in.
pub fn user_runtime() -> Result<Vec<String>, String> {
    if let Some(named) = std::env::var_os(RUNTIME_ENV) {
        let runtime: Vec<String> = named
            .to_string_lossy()
            .split(';')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !runtime.is_empty() {
            return Ok(runtime);
        }
    }
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let path = Path::new(&local).join("openvr/openvrpaths.vrpath");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e} (is SteamVR installed?)", path.display()))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let runtime: Vec<String> = value["runtime"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if runtime.is_empty() {
        return Err(format!("{} names no SteamVR runtime", path.display()));
    }
    Ok(runtime)
}

/// The names of the drivers in SteamVR's own `drivers` folder (manifest name, else folder).
pub fn runtime_drivers(runtime: &Path) -> Vec<String> {
    let Ok(dirs) = std::fs::read_dir(runtime.join("drivers")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = dirs
        .flatten()
        .filter(|d| d.path().is_dir())
        .map(|d| {
            let manifest = d.path().join("driver.vrdrivermanifest");
            std::fs::read_to_string(manifest)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v["name"].as_str().map(String::from))
                .unwrap_or_else(|| d.file_name().to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

/// The config folder under a rig root.
pub fn config_dir(root: &Path) -> PathBuf {
    root.join("config")
}

/// Gives trackers their roles in the isolated `steamvr.vrsettings` (`trackers`: device path
/// to `TrackerRole_…`). SteamVR reads the roles when it starts; set later, they are stored
/// but not applied.
pub fn set_tracker_roles(config: &Path, roles: &[(String, String)]) -> Result<(), String> {
    let path = config.join("steamvr.vrsettings");
    let text = std::fs::read_to_string(&path).map_err(io(&path))?;
    let mut settings: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let trackers = settings
        .as_object_mut()
        .ok_or("steamvr.vrsettings is not an object")?
        .entry("trackers")
        .or_insert_with(|| json!({}));
    for (device, role) in roles {
        trackers[device.as_str()] = json!(role);
    }
    write_json(&path, &settings)
}

/// Lays out the isolated SteamVR under `options.root` and returns where it is.
pub fn prepare(options: &Options) -> Result<Isolated, String> {
    let root = std::path::absolute(&options.root).map_err(io(&options.root))?;
    let runtime = user_runtime()?;
    let others = runtime_drivers(Path::new(&runtime[0]));

    let driver = root.join("drivers").join(DRIVER);
    let bin = driver.join("bin/win64");
    let _ = std::fs::remove_dir_all(&driver);
    std::fs::create_dir_all(&bin).map_err(io(&bin))?;
    let dll = bin.join(format!("driver_{DRIVER}.dll"));
    std::fs::copy(&options.driver_dll, &dll).map_err(|e| {
        format!(
            "{} (build the driver first): {e}",
            options.driver_dll.display()
        )
    })?;
    write_json(&driver.join("driver.vrdrivermanifest"), &manifest())?;

    let config = config_dir(&root);
    let logs = root.join("logs");
    // A fresh config each run: settings a test changed never leak into the next.
    let _ = std::fs::remove_dir_all(&config);
    std::fs::create_dir_all(&config).map_err(io(&config))?;
    std::fs::create_dir_all(&logs).map_err(io(&logs))?;
    write_json(
        &config.join("steamvr.vrsettings"),
        &steamvr_settings(&others, options.render),
    )?;
    write_json(&config.join("chaperone_info.vrchap"), &chaperone())?;
    let paths = root.join("openvrpaths.vrpath");
    write_json(&paths, &pathreg(&config, &logs, &driver, &runtime))?;

    let s = |p: &Path| p.to_string_lossy().into_owned();
    Ok(Isolated {
        env: vec![
            ("VR_PATHREG_OVERRIDE".into(), s(&paths)),
            ("VR_CONFIG_PATH".into(), s(&config)),
            ("VR_LOG_PATH".into(), s(&logs)),
            (RUNTIME_ENV.into(), runtime.join(";")),
        ],
        root,
        logs,
    })
}

fn io(what: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", what.display())
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether a process with this image name runs in the session.
#[cfg(windows)]
pub fn running(image: &str) -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {image}"), "/NH", "/FO", "CSV"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_lowercase()
                .contains(&format!("\"{}\"", image.to_lowercase()))
        })
        .unwrap_or(false)
}

/// Stops every SteamVR process (only after the run started its own).
#[cfg(windows)]
pub fn stop_steamvr(extra: &[String]) {
    for image in STEAMVR
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str))
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/IM", image])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_test_driver_may_load() {
        let s = steamvr_settings(
            &["null".into(), "lighthouse".into(), DRIVER.into()],
            [640, 480],
        );
        assert_eq!(s["steamvr"]["forcedDriver"], DRIVER);
        assert_eq!(s["steamvr"]["activateMultipleDrivers"], false);
        assert_eq!(s["driver_null"]["enable"], false);
        assert_eq!(s["driver_lighthouse"]["enable"], false);
        let ours = &s[format!("driver_{DRIVER}")];
        assert_eq!(ours["enable"], true);
        assert_eq!(
            (ours["renderWidth"].as_u64(), ours["renderHeight"].as_u64()),
            (Some(640), Some(480))
        );
    }

    #[test]
    fn nothing_pops_up_and_nothing_sleeps() {
        let s = steamvr_settings(&[], [64, 64]);
        assert_eq!(s["steamvr"]["startMonitorFromAppLaunch"], false);
        assert_eq!(s["steamvr"]["startDashboardFromAppLaunch"], false);
        assert_eq!(s["steamvr"]["enableHomeApp"], false);
        assert_eq!(s["power"]["pauseCompositorOnStandby"], false);
        assert_eq!(s["steamvr"]["supersampleManualOverride"], true);
        assert_eq!(s[format!("driver_{DRIVER}")]["renderWidth"], 64);
    }

    #[test]
    fn the_driver_list_holds_only_the_test_driver() {
        let p = pathreg(
            Path::new("C:/r/config"),
            Path::new("C:/r/logs"),
            Path::new("C:/r/drivers/x"),
            &["C:/Steam/SteamVR".into()],
        );
        assert_eq!(p["external_drivers"], json!(["C:/r/drivers/x"]));
        assert_eq!(p["runtime"], json!(["C:/Steam/SteamVR"]));
        assert_eq!(p["config"], json!(["C:/r/config"]));
        assert_eq!(manifest()["name"], DRIVER);
    }

    #[test]
    fn tracker_roles_go_into_the_settings_before_steamvr_starts() {
        let dir =
            std::env::temp_dir().join(format!("steamvr-test-rig-roles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_json(
            &dir.join("steamvr.vrsettings"),
            &steamvr_settings(&[], [64, 64]),
        )
        .unwrap();
        let waist = ("/devices/x/t0".to_string(), "TrackerRole_Waist".to_string());
        let foot = (
            "/devices/x/t1".to_string(),
            "TrackerRole_LeftFoot".to_string(),
        );
        set_tracker_roles(&dir, &[waist]).unwrap();
        set_tracker_roles(&dir, &[foot]).unwrap();
        let s: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("steamvr.vrsettings")).unwrap())
                .unwrap();
        assert_eq!(s["trackers"]["/devices/x/t0"], "TrackerRole_Waist");
        assert_eq!(s["trackers"]["/devices/x/t1"], "TrackerRole_LeftFoot");
        // The rest stays.
        assert_eq!(s["steamvr"]["forcedDriver"], DRIVER);
        assert!(set_tracker_roles(&dir.join("missing"), &[]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_room_has_walls() {
        let c = chaperone();
        assert_eq!(c["universes"][0]["universeID"], "2");
        assert_eq!(
            c["universes"][0]["collision_bounds"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn runtime_drivers_are_named_by_their_manifest() {
        let dir =
            std::env::temp_dir().join(format!("steamvr-test-rig-drivers-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("drivers/a_folder")).unwrap();
        std::fs::create_dir_all(dir.join("drivers/plain")).unwrap();
        std::fs::write(
            dir.join("drivers/a_folder/driver.vrdrivermanifest"),
            r#"{"name":"named"}"#,
        )
        .unwrap();
        assert_eq!(runtime_drivers(&dir), ["named", "plain"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
