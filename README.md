# steamvr-test-rig

Drive SteamVR without a headset, for end-to-end tests of OpenVR apps (overlays, dashboards,
anything that reads poses or controller input) on Windows.

- **Isolated SteamVR.** The rig lays out a SteamVR of its own (config, logs, driver list)
  and points OpenVR at it with `VR_PATHREG_OVERRIDE`, `VR_CONFIG_PATH` and `VR_LOG_PATH`.
  Your SteamVR settings are never read or written, and the drivers you registered (Virtual
  Desktop, ALVR, trackers, …) are never loaded. Each run starts from a fresh config.
- **Virtual headset, controllers and trackers.** A test-only driver adds a headset, two
  controllers (Valve Index controllers or HTC Vive wands, switchable while running, as when
  the user picks up the other pair) and up to eight Vive trackers with roles (waist, feet,
  knees, elbows, camera, …). They carry the names real hardware has (a Valve Index on
  lighthouse tracking, `Knuckles Left`, `Vive. Controller MV`, …), so apps that tell
  hardware apart by SteamVR's device properties take them for it. Put the headset anywhere,
  looking anywhere, worn or not (it has a proximity sensor). Point the controllers, pull
  triggers, touch and press buttons, trackpads and sticks, squeeze grips, switch them off.
  SteamVR's own bindings apply: the system button toggles the dashboard, the trigger drives
  the laser.
- **Vibration.** Count the vibrations an app asks of each hand, with the last one's
  duration, frequency and amplitude: "touching it buzzed" becomes a check.
- **Screen capture.** Save what the headset shows (one eye, overlays included, no lens
  distortion) as a PNG, get mean colors of boxes of it back, or compare it with a golden
  picture. The headset's display is windowless
  (driver direct mode): the compositor hands the driver each frame, as it would to a
  wireless headset's driver, so a capture is what a real headset would get.
- **Out of your way.** SteamVR runs on a hidden desktop of its own: its status window and
  any other window it opens never show on your screen or take the focus.
- **Overlay inspection.** Read any overlay's visibility, alpha, width, sort order, the device
  it follows, where it is in the room, and its texture size and mean color. Aim a hand at an
  overlay (or a point on it) and pull the trigger.
- **The app under test.** Launch it with the isolated SteamVR's environment (it ends with
  the rig, with everything it started), and see whether it became SteamVR's scene app.
- **Waiting, not polling.** `wait` repeats a query (an overlay, a capture, the state,
  vibration, a setting) inside the rig until its answer meets conditions, with a timeout.
  A failure carries the last lines of SteamVR's logs.
- **Language-neutral.** One JSON command per line on stdin, one JSON answer per line on
  stdout. A one-file C# client (no dependencies, Unity included) is in `clients/csharp`.

Status: 0.x. The protocol may change between minor versions. Windows only.

## Requirements

- Windows 10/11 with SteamVR installed (Steam does not need to be running for the tests;
  an app under test may need it for its own reasons).
- SteamVR **closed** before a run: the rig starts its own and stops every SteamVR process at
  the end.
- To build: Rust 1.90+, the MSVC build tools, and CMake (the `openvr_bindings` crate builds
  OpenVR with it; set `CMAKE` if it is not on `PATH`).

## Build

Releases (on GitHub) carry a zip with both files, the README and the C# client. To build:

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
{"ready":true,"protocol":1,"root":"...","logs":"...","env":{"VR_PATHREG_OVERRIDE":"...","VR_CONFIG_PATH":"...","VR_LOG_PATH":"..."}}
```

`protocol` changes whenever the commands or answers change incompatibly (0.x: it may change
in any minor version). Start the app under test with `env` added to its environment (or let
`launch` do it), so it joins the same SteamVR.
Then send commands. Every answer carries the request's `id` (OpenVR may print its own lines
to stdout too, so match on it):

```json
{"id":1,"cmd":"start"}
{"id":1,"ok":true,"head":0,"left":1,"right":2}
```

Errors come back as `{"id":…,"ok":false,"error":"…","logs":{…}}`, with the last lines of
`vrserver`, `vrcompositor` and the launched app's output in `logs`. `stop` (or closing stdin)
ends the session and stops SteamVR.

`setup` only lays out the folder and prints the same line, for starting SteamVR another way.

The rig finds SteamVR through your `openvrpaths.vrpath`. A runner that swaps `LOCALAPPDATA`
(to isolate the app under test) can name the runtime folders in
`STEAMVR_TEST_RIG_RUNTIME` (`;`-separated); `env` carries it on.

### Commands

Positions are meters in SteamVR's standing space (+Y up, the headset starts at
`[0, 1.6, 0]` looking along −Z). Rotations are given by what a device points at.

| `cmd` | Fields | Does |
|---|---|---|
| `start` | `scene` (default `true`), `controllers` (`index`/`vive`, default `index`), `trackers` (roles, tracker 0 first: `["waist", null, "left_foot"]`), `timeout_ms` (default 30000) | Joins SteamVR as an overlay app (starting it), waits for the headset and both hands, closes the dashboard SteamVR opens at start. Send it first. With `scene`, a minimal scene app (a child process, `steamvr-test-rig scene-app`) submits a plain gray picture every frame, so captures follow the headset; pass `false` when the app under test is the scene app. Tracker roles (`waist`, `chest`, `camera`, `left_foot`, `right_foot`, `left_knee`, `right_knee`, `left_elbow`, `right_elbow`, `left_shoulder`, `right_shoulder`, `left_wrist`, `right_wrist`, `left_ankle`, `right_ankle`, `handed`, `keyboard`) go into SteamVR's `trackers` setting before it starts: SteamVR reads them only then (a tracker with the waist role is a `vive_tracker_waist` to apps). |
| `head` | `from`, `at` or `look_at` (`left`/`right`: the hand where it is now), `up`, `worn` (default `true`), `tracked` | Moves the headset. `tracked`: `1` tracking, `0` out of range, `2` off. |
| `hand` | `hand` (`left`/`right`), `from`, `at`, `up`, `tracked`, `aim_part`, `duration_ms`, and the inputs below | Moves a hand and sets its inputs (those not given are let go). `up` rolls it (its top turns that way): pointing ahead, `[-1, 0, 0]` turns the back of a left hand up. With `duration_ms` it moves there at an even speed that SteamVR reports to apps (for throws and swings), keeping the inputs it had; the inputs given take effect at the end while it still moves, so letting go of a trigger there throws. Answers `speed`, `angular_speed` and `velocity` (as SteamVR reported it at the end). |
| `aim` | `hand`, `overlay` (key), `uv` (0..1 from the top left, default center), `trigger`, `click`, `a`, `stick`, `aim_part` | Puts the hand 30 cm in front of the overlay, pointing at it. `click` pulls the trigger and lets it go. Answers `from`, `at`. |
| `controllers` | `type` (`index`/`vive`) | Switches the hands to the other controllers: the pair in use is switched off and the other connects (the first time, it is added), keeping the poses and inputs. Answers the hands' device indices once SteamVR has given them the roles. |
| `tracker` | `index` (0..7), `from`, `at`, `up`, `tracked` | Moves a Vive tracker. The first time it connects, with the role `start` gave it. Pose only. Answers `device`, `serial`. |
| `poses` | | `head`, `left`, `right` as `{at, forward, up}` (null when not tracked), and `worn`. |
| `state` | | `dashboard` (open or not), `scene` (`pid`, `exe`, `launched`: started by `launch`, `rig`: the rig's own; null with no scene app), `app` (the launched app: `pid`, `running` (it or anything it started), `processes` and `pids` (what runs in its job), `exit_code` (of the program itself), `log`; null when none), `devices` (each connected device: `index`, `class`, `hand`, `serial`, `model`, `manufacturer`, `tracking_system`, `controller_type`, `tracked`, `at`). |
| `overlay` | `key` | `exists`, `visible`, `alpha`, `width`, `sort_order`, `device` (`head`/`left`/`right`), `center`, `image` (`width`, `height`, `mean` RGBA; null when SteamVR will not read it back). |
| `marker` | `key`, `at`, `width` (default 0.5), `color` `[r, g, b, a]` | Shows a solid square overlay of the rig's own, facing +Z. Again with the same key moves it. |
| `remove_marker` | `key` | Removes a marker. |
| `capture` | `path`, `eye` (`left`/`right`, default left), `regions` `[[x, y, w, h], …]` (0..1 from the top left), `timeout_ms` (default 3000) | What the headset shows, at the render size: a PNG at `path` (none without it). Answers `width`, `height`, `mean`, `center` (mean RGB of the middle 20 %) and `regions` (mean RGB of each box). |
| `compare` | `expected` (a PNG), `actual` (a PNG; a capture now when absent, saved to `path` if given), `eye`, `threshold` (default 40), `regions`, `diff` (a PNG of the differences: changed pixels red) | Compares two pictures: a golden one, or an earlier capture. Answers `mean_delta` (mean difference per channel, 0..255) and `changed` (share of pixels where a channel differs by more than `threshold`), for the whole picture and each of `regions`. |
| `events` | `since` (default 0) | SteamVR's events after number `since` (the rig keeps the last 512): `events` (`seq`, `type` such as `DashboardActivated`, `device`, `button`, `pid`), their `types`, and `last` for the next `since`. |
| `haptics` | | Per hand (`left`, `right`): `count` of vibrations asked so far, and the last one's `duration`, `frequency`, `amplitude`. |
| `wait` | `query` (a `poses`, `overlay`, `setting`, `capture`, `compare`, `state`, `haptics`, `events` or `logs` command), `until` (conditions, below), `timeout_ms` (default 10000) | Repeats `query` every 50 ms until its answer meets `until`, and answers with it (plus `waited_ms`). Fails after `timeout_ms`, with the last answer in the error. |
| `launch` | `exe`, `args`, `cwd`, `env` (more variables), `log` (default `<logs>/app.txt`) | Starts the app under test with the isolated SteamVR's environment, its stdout and stderr going to `log`. It runs in a Job Object: it ends with the rig (or `kill`), with every process it started. One at a time: launching again ends the last one. Answers `pid`, `log`. A Unity player writes its log to a file of its own unless told otherwise: pass `-logFile -` in `args` to have it in `log`. |
| `kill` | | Ends the launched app and what it started. Answers its `exit_code`. |
| `logs` | `lines` (default 50) | The last lines of `vrserver`, `vrcompositor` and the launched app's log. |
| `setting` | `section`, `key`, `kind` (`float`/`int`/`bool`/`string`, default float) | Reads a SteamVR setting. |
| `set_setting` | `section`, `key`, `value`, `kind` | Writes a SteamVR setting as the user would. Without `kind` the JSON type picks the setter; JavaScript writes `1.0` as `1`, so pass `kind` from there. |
| `origin` | | Where the standing origin is in raw tracking space. |
| `fake_process` | `run`, `exe` | Starts (or stops) an idle copy of the rig at `exe`, for apps that react to another program running. Its file name is the process name. |
| `stop` | | Ends the session. |

Hand inputs (all optional; what a controller lacks is ignored):

| Field | Index controller | Vive wand |
|---|---|---|
| `trigger`: `true`/`false` or 0..1 (clicks at 1) | trigger value and click | trigger value and click |
| `trigger_touch` | trigger touch (also when pulled) | |
| `a`, `a_touch`, `b`, `b_touch` | A and B click and touch (SteamVR's legacy binding maps A to the grip) | |
| `system` | system | system |
| `stick` `[x, y]`, `stick_click`, `stick_touch` | thumbstick (off center counts as touched) | |
| `pad` `[x, y]` (touching there), `pad_click` | trackpad position and touch; `pad_click` is full force | trackpad position, touch, click |
| `grip` 0..1 | grip value and force | grip button (past 0.5) |
| `menu` | | application menu |
| `fingers` `[thumb, index, middle, ring, pinky]` 0..1 | hand skeleton | hand skeleton |

`fingers` curls the fingers of the hand's skeleton (0 straight, 1 a fist). Without it the
controls curl the fingers under them: the trigger the index finger, the grip the other three,
and the thumb is half curled while it touches a button, the stick or the trackpad. An app
reads about the curl given as SteamVR's skeletal summary (`GetSkeletalSummaryData`), and the
bones (`GetSkeletalBoneData`) as `steamvr_test_rig::skeleton` makes them: a plain hand
model with Valve's bone axes, not Valve's reference hand.

`until` maps paths in the answer (`visible`, `scene.pid`, `regions.0`, `right.count`: keys
and array indices joined by dots) to conditions. A condition is a value the field must equal,
or an object of tests that must all hold: `eq`, `ne`, `gt`, `gte`, `lt`, `lte`,
`within: [target, tolerance]` (a number, or each number of an array, such as a color),
`beyond` (not within), `exists` (`true`/`false`), `contains` (an array with that element).
A missing field reads as `null`.

```json
{"cmd":"wait","query":{"cmd":"state"},"until":{"scene.launched":true},"timeout_ms":120000}
{"cmd":"wait","query":{"cmd":"capture","regions":[[0.4,0.4,0.2,0.2]]},"until":{"regions.0":{"within":[[200,0,0],40]}}}
{"cmd":"wait","query":{"cmd":"overlay","key":"my.overlay"},"until":{"visible":true,"alpha":{"gt":0.5}}}
{"cmd":"wait","query":{"cmd":"haptics"},"until":{"right.count":{"gt":3}}}
{"cmd":"wait","query":{"cmd":"events","since":12},"until":{"types":{"contains":"DashboardActivated"}}}
{"cmd":"wait","query":{"cmd":"compare","expected":"golden/menu.png"},"until":{"changed":{"lt":0.02}}}
```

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

## Testing an app under test (Unity and others)

The app reaches the rig's SteamVR through OpenVR (Unity's OpenVR XR Plugin, the SteamVR
Unity Plugin, or OpenVR directly): it only needs the `env` from the ready line.

1. `serve`, then `start` with `"scene": false` (the app will be the scene app) and the
   controllers it should see first. Give it a `timeout_ms` if SteamVR is slow to start.
2. `launch` the built player (`App.exe` and its arguments). The rig passes the environment on.
3. `wait` for `state` until `scene.launched` is `true`: the app is SteamVR's scene app and
   draws. Players can take long to start (a log-in, a server): give it a long `timeout_ms`.
4. Move the headset and hands, `wait` on captures, overlays and vibration.
5. `stop` (or close stdin): the app, SteamVR and the rig end.

The Unity Editor reads its environment when it starts, so start the Editor itself with the
ready line's `env` (`steamvr-test-rig setup --root DIR` prints it without starting SteamVR;
the paths stay the same for the same `--root`), then run `serve --root DIR` for each test run
and enter Play mode. This has not been tried with the Editor yet.

The rig's own scene app stands in for an app under test, to try the setup:
`steamvr-test-rig scene-app --color 200,0,0 --pulse 100 --detached` draws red and asks the
right hand to vibrate every 100 ms. Launch a copy of `steamvr-test-rig.exe` under another
name for it: SteamVR keys apps by program name, and the rig itself is connected under its own.

With `--report FILE`, that scene app reads input as a SteamVR Input app does (an action
manifest with bindings for Index controllers, Vive wands and a waist tracker) and writes what
it got to `FILE` a few times a second: each hand's buttons, touches, axes and pose, the
skeletons (finger curl and fingertips), the waist pose, and with `--pulse` it vibrates through a haptic action. The rig's
own tests use it to check that each input reaches an app.

SteamVR runs once per machine, so the rig and a real headset cannot be used at the same
time: the rig refuses to start while SteamVR runs, and stops it when it ends. It ends it
even when it is killed (a test runner giving up, a crash): `serve` puts itself in a Job
Object that ends everything it started, SteamVR and the launched app included, when the rig
goes.

### C# client

`clients/csharp/SteamVrTestRig.cs` is one file with no dependencies (C# 9; .NET Standard
2.0, .NET Framework 4.7.2, Unity). Copy it into the test project.

```csharp
using var rig = SteamVrTestRig.Rig.Serve(@"C:\tools\steamvr-test-rig\steamvr-test-rig.exe");
rig.Start(scene: false);
rig.Launch(@"C:\build\App.exe", "--some-flag");
rig.WaitForScene(timeoutMs: 120000);
rig.Head(new[] { 0f, 1.6f, 0f }, new[] { 0f, 1.6f, -1f });
var shot = rig.Capture("shot.png");
var buzz = rig.Send(new { cmd = "haptics" });
```

`Send` takes any command as an anonymous object or a dictionary and throws `RigException`
(with SteamVR's last log lines) when the rig answers `"ok": false`. `clients/csharp/example`
is a smoke test against a real SteamVR; `clients/csharp/tests` tests the client's JSON (built
with `csc`, run in CI).

## Builds and signing

Windows 11 can refuse to load unsigned DLLs (Smart App Control, or a company's policy), and
SteamVR loads the driver DLL. Where that applies, build from source and sign
`steamvr-test-rig.exe` and `driver_steamvr_test_rig.dll` with your own certificate. The rig's
dependencies are few (`serde`, `serde_json`, `png`, `windows`, `openvr_bindings`, and `cc`
for the driver); `cargo tree` lists them all.

## How it works

- `crates/driver`: the SteamVR driver (`driver_steamvr_test_rig.dll`, Rust with a thin C++
  shim over OpenVR's driver header). Each frame it reads the headset and the hands from the
  shared memory `Local\steamvr-test-rig-v4` and reports them, and the vibration apps ask
for back. A kind of controller joins SteamVR the first time it is used and stays, switched
off while the other is in use (SteamVR cannot take a device away); a tracker joins the first
time it is moved. The rig turns each hand's finger curls into a hand skeleton (31 bones)
in the shared memory, and the driver gives it to SteamVR for both motion ranges. The headset's display is in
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
- When a scene app starts, SteamVR fades from its own backdrop into the app's picture over a
  second or two: `wait` on a capture instead of capturing once.
- A legacy-input app that never takes its events (`PollNextEvent`) sometimes gets none of
  its `TriggerHapticPulse` calls through, for as long as it runs (about one start in seven
  here); taking them each frame, as apps normally do, fixed it.
- SteamVR vibrates the controllers itself now and then (seen after button clicks: amplitude
  0.2, 20 Hz, no duration), so `haptics`' last vibration may be SteamVR's: `wait` for the
  values you expect rather than reading it once.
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
