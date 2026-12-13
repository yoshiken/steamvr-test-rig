//! `steamvr-test-rig`: drive SteamVR without a headset.
//!
//! - `serve`: lays out an isolated SteamVR, prints one `{"ready": true, "env": {...}}` line
//!   (start the app under test with that environment), then answers one JSON command per
//!   line on stdin with one JSON line on stdout (`{"ok": true, ...}` or
//!   `{"ok": false, "error": "..."}`, with the request's `id`). On `stop` or the end of
//!   stdin it stops every SteamVR process. See `steamvr_test_rig::command`.
//!   SteamVR runs on a desktop of its own, so its windows never show on the user's screen;
//!   `--visible` keeps it on the user's desktop (to watch a run).
//! - `setup`: only lays out the isolated SteamVR and prints the environment.
//! - `idle`: waits forever (the stand-in of `fake_process`).
//! - `scene-app`: the rig's minimal scene app (started by `start`; ends when stdin closes).

use std::path::PathBuf;

const USAGE: &str = "usage: steamvr-test-rig <serve|setup> [--root DIR] [--driver DLL] [--render WxH] [--refuse-if-running IMAGE]... [--visible]";

struct Args {
    command: String,
    root: PathBuf,
    driver: Option<PathBuf>,
    render: [u32; 2],
    refuse: Vec<String>,
    visible: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let command = args.next().ok_or(USAGE)?;
    let mut parsed = Args {
        command,
        root: PathBuf::from("target/steamvr-test-rig"),
        driver: None,
        render: [640, 640],
        refuse: Vec::new(),
        visible: false,
    };
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--root" => parsed.root = value()?.into(),
            "--driver" => parsed.driver = Some(value()?.into()),
            "--render" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("--render takes WxH")?;
                let n = |s: &str| {
                    s.parse::<u32>()
                        .ok()
                        .filter(|&n| (16..=steamvr_test_rig::MAX_SIDE).contains(&n))
                };
                parsed.render = [
                    n(w).ok_or("bad --render width")?,
                    n(h).ok_or("bad --render height")?,
                ];
            }
            "--refuse-if-running" => parsed.refuse.push(value()?),
            "--visible" => parsed.visible = true,
            other => return Err(format!("unknown flag {other}\n{USAGE}")),
        }
    }
    Ok(parsed)
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    #[cfg(windows)]
    if args.peek().map(String::as_str) == Some("scene-app") {
        std::process::exit(steamvr_test_rig::scene_app());
    }
    if args.peek().map(String::as_str) == Some("idle") {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
    let args = match parse(args) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    #[cfg(windows)]
    if args.command == "serve" && !args.visible && !steamvr_test_rig::desktop::inside() {
        match steamvr_test_rig::desktop::run_hidden() {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("hidden desktop: {e}");
                std::process::exit(1);
            }
        }
    }
    #[cfg(windows)]
    std::process::exit(run(args));
    #[cfg(not(windows))]
    {
        let _ = args;
        eprintln!("steamvr-test-rig needs Windows");
        std::process::exit(2);
    }
}

#[cfg(windows)]
fn run(args: Args) -> i32 {
    use steamvr_test_rig::setup;

    if !matches!(args.command.as_str(), "serve" | "setup") {
        eprintln!("{USAGE}");
        return 2;
    }
    let up: Vec<&str> = setup::STEAMVR
        .iter()
        .copied()
        .chain(args.refuse.iter().map(String::as_str))
        .filter(|image| setup::running(image))
        .collect();
    if !up.is_empty() {
        eprintln!(
            "{} running: close it first (the rig starts a SteamVR of its own)",
            up.join(", ")
        );
        return 3;
    }
    let driver = args.driver.clone().unwrap_or_else(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        exe.with_file_name(format!("driver_{}.dll", setup::DRIVER))
    });
    let options = setup::Options {
        root: args.root.clone(),
        driver_dll: driver,
        render: args.render,
    };
    let isolated = match setup::prepare(&options) {
        Ok(isolated) => isolated,
        Err(e) => {
            eprintln!("setup: {e}");
            return 1;
        }
    };
    let env: serde_json::Map<String, serde_json::Value> = isolated
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().into()))
        .collect();
    let ready = serde_json::json!({ "ready": true, "root": isolated.root, "logs": isolated.logs, "env": env });
    println!("{ready}");
    if args.command == "setup" {
        return 0;
    }
    for (k, v) in &isolated.env {
        // SAFETY: still one thread; OpenVR reads these when the rig joins SteamVR.
        unsafe { std::env::set_var(k, v) };
    }
    let code = serve();
    setup::stop_steamvr(&[]);
    code
}

#[cfg(windows)]
fn serve() -> i32 {
    use std::io::{BufRead, Write};
    use steamvr_test_rig::command::Command;
    use steamvr_test_rig::Rig;

    let mut rig = match Rig::new() {
        Ok(rig) => rig,
        Err(e) => {
            eprintln!("shared memory: {e}");
            return 1;
        }
    };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        // The answer carries the request's `id`: OpenVR may print to stdout too.
        let request = serde_json::from_str::<serde_json::Value>(&line);
        let id = request.as_ref().ok().and_then(|v| v.get("id").cloned());
        let answer = request
            .and_then(serde_json::from_value::<Command>)
            .map_err(|e| e.to_string())
            .and_then(|command| rig.handle(command));
        let (mut reply, stop) = match answer {
            Ok(Some(mut value)) => {
                value["ok"] = true.into();
                (value, false)
            }
            Ok(None) => (serde_json::json!({ "ok": true }), true),
            Err(e) => (serde_json::json!({ "ok": false, "error": e }), false),
        };
        reply["id"] = id.unwrap_or(serde_json::Value::Null);
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
        if stop {
            break;
        }
    }
    0
}
