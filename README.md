# steamvr-test-rig

Drive SteamVR without a headset, for end-to-end tests of OpenVR apps (overlays, dashboards,
anything that reads poses or controller input) on Windows.

- **Isolated SteamVR.** The rig lays out a SteamVR of its own (config, logs, driver list)
  and points OpenVR at it with `VR_PATHREG_OVERRIDE`, `VR_CONFIG_PATH` and `VR_LOG_PATH`.
  Your SteamVR settings are never read or written, and the drivers you registered (Virtual
  Desktop, ALVR, trackers, …) are never loaded. Each run starts from a fresh config.
- **Virtual headset and controllers.** A test-only driver adds a headset and two
  Index-like controllers. Put the headset anywhere, looking anywhere, worn or not (it has a
  proximity sensor). Point the controllers, pull triggers, press buttons, move sticks,
  switch them off. SteamVR's own Index bindings apply: the system button toggles the
  dashboard, the trigger drives the laser.
- **Screen capture.** Save what the headset shows (one eye, overlays included, no lens
  distortion) as a PNG, and get its mean color back. The headset's display is windowless
  (driver direct mode): the compositor hands the driver each frame, as it would to a
  wireless headset's driver, so a capture is what a real headset would get.
- **Out of your way.** SteamVR runs on a hidden desktop of its own: its status window and
  any other window it opens never show on your screen or take the focus.
- **Overlay inspection.** Read any overlay's visibility, alpha, width, sort order, the device
  it follows, where it is in the room, and its texture size and mean color. Aim a hand at an
  overlay (or a point on it) and pull the trigger.
- **Language-neutral.** One JSON command per line on stdin, one JSON answer per line on
  stdout.

Status: 0.x. The protocol may change between minor versions. Windows only.

## Requirements

- Windows 10/11 with SteamVR installed (Steam does not need to be running for the tests).
- SteamVR **closed** before a run: the rig starts its own and stops every SteamVR process at
  the end.
- To build: Rust 1.90+, the MSVC build tools, and CMake (the `openvr_bindings` crate builds
  OpenVR with it; set `CMAKE` if it is not on `PATH`).

## Build

```powershell
cargo build --workspace --release
```

This builds `steamvr-test-rig.exe` and `driver_steamvr_test_rig.dll` next to each other in
`target/release`. The rig finds the driver next to itself (or pass `--driver`).

## Use

```text
steamvr-test-rig serve [--root DIR] [--render WxH] [--driver DLL] [--refuse-if-running IMAGE]... [--visible]
steamvr-test-rig setup [--root DIR] [--render WxH] [--driver DLL]
```

- `--root`: where the isolated SteamVR goes (default `target/steamvr-test-rig`). SteamVR's
  logs stay in `<root>/logs` after the run.
- `--render`: render size per eye, which is also the capture size (default `640x640`, at
  most `2048x2048`).
- `--visible`: run SteamVR on your desktop instead of a hidden one (to watch a run).
- `--refuse-if-running`: refuse to start while this process runs (for example a copy of the
  app under test that would join the test SteamVR).

`serve` prints one line first:

```json
{"ready":true,"root":"...","logs":"...","env":{"VR_PATHREG_OVERRIDE":"...","VR_CONFIG_PATH":"...","VR_LOG_PATH":"..."}}
```

Start the app under test with `env` added to its environment, so it joins the same SteamVR.
Then send commands. Every answer carries the request's `id` (OpenVR may print its own lines
to stdout too, so match on it):

```json
{"id":1,"cmd":"start"}
{"id":1,"ok":true,"head":0,"left":1,"right":2}
```

Errors come back as `{"id":…,"ok":false,"error":"…"}`. `stop` (or closing stdin) ends the
session and stops SteamVR.

`setup` only lays out the folder and prints the same line, for starting SteamVR another way.

The rig finds SteamVR through your `openvrpaths.vrpath`. A runner that swaps `LOCALAPPDATA`
(to isolate the app under test) can name the runtime folders in
`STEAMVR_TEST_RIG_RUNTIME` (`;`-separated); `env` carries it on.

### Commands

Positions are meters in SteamVR's standing space (+Y up, the headset starts at
`[0, 1.6, 0]` looking along −Z). Rotations are given by what a device points at.

| `cmd` | Fields | Does |
|---|---|---|
| `start` | `scene` (default `true`) | Joins SteamVR as an overlay app (starting it), waits for the headset and both hands, closes the dashboard SteamVR opens at start. Send it first. With `scene`, a minimal scene app (a child process, `steamvr-test-rig scene-app`) submits a plain gray picture every frame, so captures follow the headset; pass `false` when the app under test is the scene app. |
| `head` | `from`, `at` or `look_at` (`left`/`right`: the hand where it is now), `up`, `worn` (default `true`), `tracked` | Moves the headset. `tracked`: `1` tracking, `0` out of range, `2` off. |
| `hand` | `hand` (`left`/`right`), `from`, `at`, `up`, `trigger`, `a`, `b`, `system`, `stick` `[x, y]`, `tracked`, `aim_part` | Moves a hand and sets its inputs. `up` rolls it (its top turns that way): pointing ahead, `[-1, 0, 0]` turns the back of a left hand up. Index's legacy binding maps `a` to the grip. |
| `aim` | `hand`, `overlay` (key), `uv` (0..1 from the top left, default center), `trigger`, `click`, `a`, `stick`, `aim_part` | Puts the hand 30 cm in front of the overlay, pointing at it. `click` pulls the trigger and lets it go. Answers `from`, `at`. |
| `poses` | | `head`, `left`, `right` as `{at, forward}` (null when not tracked), and `worn`. |
| `overlay` | `key` | `exists`, `visible`, `alpha`, `width`, `sort_order`, `device` (`head`/`left`/`right`), `center`, `image` (`width`, `height`, `mean` RGBA; null when SteamVR will not read it back). |
| `marker` | `key`, `at`, `width` (default 0.5), `color` `[r, g, b, a]` | Shows a solid square overlay of the rig's own, facing +Z. Again with the same key moves it. |
| `remove_marker` | `key` | Removes a marker. |
| `capture` | `path`, `eye` (`left`/`right`, default left) | Saves what the headset shows as a PNG, at the render size. Answers `width`, `height`, `mean` and `center` (mean RGB of the middle 20 %). |
| `setting` | `section`, `key`, `kind` (`float`/`int`/`bool`/`string`, default float) | Reads a SteamVR setting. |
| `set_setting` | `section`, `key`, `value`, `kind` | Writes a SteamVR setting as the user would. Without `kind` the JSON type picks the setter; JavaScript writes `1.0` as `1`, so pass `kind` from there. |
| `origin` | | Where the standing origin is in raw tracking space. |
| `fake_process` | `run`, `exe` | Starts (or stops) an idle copy of the rig at `exe`, for apps that react to another program running. Its file name is the process name. |
| `stop` | | Ends the session. |

`aim_part: true` points with the controller's aim part (its render model's OpenXR aim, else
tip), which is where SteamVR draws its laser from, instead of the controller's raw −Z.

### Example (Node.js)

```js
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const rig = spawn("target/release/steamvr-test-rig.exe", ["serve"], { stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: rig.stdout });
const waiting = new Map();
let ready;
const readyLine = new Promise((r) => (ready = r));
let next = 0;
lines.on("line", (line) => {
  let msg;
  try { msg = JSON.parse(line); } catch { return; }
  if (msg.ready) return ready(msg);
  waiting.get(msg.id)?.(msg);
  waiting.delete(msg.id);
});
const send = (cmd) =>
  new Promise((resolve, reject) => {
    const id = ++next;
    waiting.set(id, (m) => (m.ok ? resolve(m) : reject(new Error(m.error))));
    rig.stdin.write(JSON.stringify({ id, ...cmd }) + "\n");
  });

const { env } = await readyLine;
// spawn the app under test with { env: { ...process.env, ...env } } here
await send({ cmd: "start" });
await send({ cmd: "marker", key: "demo", at: [0, 1.6, -1], color: [255, 0, 0, 255] });
await send({ cmd: "head", from: [0, 1.6, 0], at: [0, 1.6, -1] });
console.log(await send({ cmd: "capture", path: "ahead.png" })); // center is red
await send({ cmd: "stop" });
```

## How it works

- `crates/driver`: the SteamVR driver (`driver_steamvr_test_rig.dll`, Rust with a thin C++
  shim over OpenVR's driver header). Each frame it reads the headset and the hands from the
  shared memory `Local\steamvr-test-rig-v2` and reports them. The headset's display is in
  driver direct mode (`IVRDriverDirectModeComponent`): no window; the compositor renders
  into textures the driver makes and hands it each frame's layers (the scene app's picture,
  then overlays and SteamVR's UI, already drawn for each eye). When the rig asks for a
  capture, the driver copies the next frame's layers back through D3D11, blends them (in
  linear light, each over the last by its alpha) and writes the picture to the shared memory.
- `crates/rig`: the `steamvr-test-rig` binary and library. It writes the isolated config,
  writes the shared memory, re-runs itself on a hidden desktop (`CreateDesktopW`; SteamVR's
  processes inherit it), and joins SteamVR as an overlay app. Its scene app is a separate
  process because SteamVR refuses settings writes from a scene app.

The isolated config forces the test driver as the only driver (SteamVR's own drivers folder
can hold third-party drivers too; they are disabled), turns off the home app, the status
window, screen-off and compositor pausing, and fixes supersampling at 1.0. It also writes a 2 m square room setup: without one SteamVR refuses to move
the standing origin.

### SteamVR behaviour worth knowing

Found while testing overlays this way:

- SteamVR's laser only reaches overlays while the dashboard is open. Outside it, an app that
  wants clicks on its overlays needs its own ray (`ComputeOverlayIntersection`).
- While the dashboard is open, the legacy input API (`GetControllerState`) gets no
  controller input.
- An unworn (or never moving, sensorless) headset goes to standby after a few seconds, and
  SteamVR holds overlay changes until it leaves standby.
- `GetOverlayImageData` returns only the size for Direct3D RGBA textures (the pixels read as
  zeros); BGRA textures and raw overlays read back.
- Raw overlays are hit-tested as squares (the UV from `ComputeOverlayIntersection` divides
  the height by the width).

## Safety

- The rig refuses to start while any SteamVR process runs (it might be yours).
- Nothing is registered with your SteamVR: the driver is listed only in the isolated
  `openvrpaths.vrpath`.
- The rig stops every SteamVR process when it ends.

## License

MIT. `crates/driver/third_party/openvr/openvr_driver.h` is Valve's, under the BSD 3-Clause
license in that folder.
