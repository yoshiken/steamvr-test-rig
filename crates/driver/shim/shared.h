// The shared memory steamvr-test-rig creates and the driver opens. Mirrors
// steamvr_test_rig::{Head, Hand, Capture, Shared} (crates/rig/src/lib.rs).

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
};
// A capture: the rig sets `eye` and bumps `request`; on its next frame the driver writes the
// picture (straight RGBA, sRGB, `width` × `height`, rows packed) at kPixelsOffset, then sets
// `done` to `request`.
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
};
static_assert(sizeof(Head) == 36, "Head layout");
static_assert(sizeof(Hand) == 60, "Hand layout");
static_assert(sizeof(Capture) == 32, "Capture layout");
static_assert(sizeof(Shared) == 196, "Shared layout");

constexpr uint32_t kMagic = 0x53545652;
constexpr wchar_t kName[] = L"Local\\steamvr-test-rig-v2";
constexpr size_t kPixelsOffset = 256;
constexpr uint32_t kMaxSide = 2048;
constexpr size_t kMapSize = kPixelsOffset + size_t{kMaxSide} * kMaxSide * 4;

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
