// The shared memory steamvr-test-rig creates and the driver opens. Mirrors
// steamvr_test_rig::{Head, Hand, Capture, Tracker, Haptic, Shared} (crates/rig/src/lib.rs).

#pragma once

#include <cstddef>
#include <cstdint>

namespace rig {

struct Head {
    uint32_t tracked;
    float position[3];
    float rotation[4];  // w, x, y, z
    uint32_t proximity;
};
struct Hand {
    uint32_t tracked;
    float position[3];
    float rotation[4];  // w, x, y, z
    float trigger;
    uint32_t trigger_click;
    uint32_t system;
    uint32_t a;
    uint32_t b;
    float stick[2];
    uint32_t trigger_touch;
    uint32_t a_touch;
    uint32_t b_touch;
    uint32_t stick_click;
    uint32_t stick_touch;
    float pad[2];
    uint32_t pad_touch;
    uint32_t pad_click;
    float grip;
    uint32_t menu;
    float velocity[3];          // m/s, while it moves
    float angular_velocity[3];  // axis × rad/s
    float fingers[5];           // the rig turns these into Shared::bones
};
// Added by the driver the first time `present` is set; its role comes from SteamVR's
// `trackers` setting.
struct Tracker {
    uint32_t present;
    uint32_t tracked;
    float position[3];
    float rotation[4];  // w, x, y, z
};
// Vibration an app asked a hand for (written by the driver).
struct Haptic {
    uint32_t count;
    float duration;
    float frequency;
    float amplitude;
};
// A capture: the rig sets `eye` and bumps `request`; on its next frame the driver writes the
// picture (straight RGBA, sRGB, `width` × `height`, rows packed) at kPixelsOffset, then sets
// `done` to `request`.
struct Bone {
    float position[4];     // x, y, z, 1
    float orientation[4];  // w, x, y, z
};
struct Capture {
    uint32_t request;
    uint32_t done;
    uint32_t eye;
    uint32_t width;
    uint32_t height;
    uint32_t layers;
    uint32_t status;  // kCapture*
    uint32_t detail;  // for kCaptureFormat: the DXGI format
};
struct Shared {
    uint32_t magic;
    uint32_t driver_frames;
    Head head;
    Hand hands[2];
    Capture capture;
    uint32_t controllers;  // kControllers*
    Tracker trackers[8];
    Haptic haptics[2];
    Bone bones[2][31];  // the hands' skeletons (kBones each), in parent space
};
static_assert(sizeof(Head) == 36, "Head layout");
static_assert(sizeof(Hand) == 148, "Hand layout");
static_assert(sizeof(Capture) == 32, "Capture layout");
static_assert(sizeof(Tracker) == 36, "Tracker layout");
static_assert(sizeof(Haptic) == 16, "Haptic layout");
static_assert(sizeof(Bone) == 32, "Bone layout");
static_assert(sizeof(Shared) == 2680, "Shared layout");

constexpr uint32_t kMagic = 0x53545652;
constexpr wchar_t kName[] = L"Local\\steamvr-test-rig-v4";
constexpr size_t kPixelsOffset = 4096;
constexpr uint32_t kMaxSide = 2048;
constexpr size_t kMapSize = kPixelsOffset + size_t{kMaxSide} * kMaxSide * 4;

constexpr uint32_t kTrackers = 8;
constexpr uint32_t kBones = 31;  // OpenVR's hand skeleton
constexpr uint32_t kControllersIndex = 0;
constexpr uint32_t kControllersVive = 1;

constexpr uint32_t kCaptureOk = 0;
constexpr uint32_t kCaptureNoLayers = 1;
constexpr uint32_t kCaptureFormat = 2;
constexpr uint32_t kCaptureTooLarge = 3;
constexpr uint32_t kCaptureGpu = 4;

// The shared memory once the rig has made it and set it up, else null. Thread-safe.
volatile Shared *SharedMemory();
// Its pixel area.
uint8_t *Pixels();
void CloseSharedMemory();

}  // namespace rig
