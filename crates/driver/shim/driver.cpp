// A headset and two controllers for tests. Each frame: read their state from the shared
// memory steamvr-test-rig writes (shared.h), report the poses, and update the inputs.
//
// The headset has no window: its display is in direct mode (direct.h), so the compositor
// hands it each frame's layers, and it reads them back when the rig asks for a capture.
// Unlike SteamVR's null headset it moves, and it has a proximity sensor, so SteamVR keeps it
// out of standby while it is "worn".
//
// The controllers take the Index controller's input profile, so SteamVR's own bindings
// apply: the system button toggles the dashboard, the trigger drives the laser, and the
// legacy binding feeds IVRSystem::GetControllerState.

#include <windows.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <mutex>

#include "direct.h"
#include "openvr_driver.h"
#include "shared.h"

namespace rig {

namespace {
std::mutex g_mutex;
HANDLE g_map = nullptr;
void *g_view = nullptr;
}  // namespace

volatile Shared *SharedMemory() {
    std::lock_guard<std::mutex> lock(g_mutex);
    if (!g_view) {
        g_map = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, kName);
        if (!g_map) {
            return nullptr;
        }
        g_view = MapViewOfFile(g_map, FILE_MAP_ALL_ACCESS, 0, 0, kMapSize);
        if (!g_view) {
            CloseHandle(g_map);
            g_map = nullptr;
            return nullptr;
        }
    }
    auto *shared = static_cast<volatile Shared *>(g_view);
    return shared->magic == kMagic ? shared : nullptr;
}

uint8_t *Pixels() { return static_cast<uint8_t *>(g_view) + kPixelsOffset; }

void CloseSharedMemory() {
    std::lock_guard<std::mutex> lock(g_mutex);
    if (g_view) {
        UnmapViewOfFile(g_view);
        g_view = nullptr;
    }
    if (g_map) {
        CloseHandle(g_map);
        g_map = nullptr;
    }
}

}  // namespace rig

namespace {

using rig::Hand;
using rig::Head;

constexpr const char *kSection = "driver_steamvr_test_rig";

// tracked: 0 out of range, 1 tracking, 2 switched off (steamvr_test_rig::tracked).
constexpr uint32_t kTracking = 1;
constexpr uint32_t kOff = 2;

int32_t Setting(const char *key, int32_t fallback) {
    vr::EVRSettingsError error = vr::VRSettingsError_None;
    int32_t value = vr::VRSettings()->GetInt32(kSection, key, &error);
    return error == vr::VRSettingsError_None ? value : fallback;
}

vr::DriverPose_t Pose(uint32_t tracked, const float position[3], const float rotation[4]) {
    vr::DriverPose_t pose{};
    pose.qWorldFromDriverRotation.w = 1.0;
    pose.qDriverFromHeadRotation.w = 1.0;
    for (int i = 0; i < 3; ++i) {
        pose.vecPosition[i] = position[i];
    }
    pose.qRotation.w = rotation[0];
    pose.qRotation.x = rotation[1];
    pose.qRotation.y = rotation[2];
    pose.qRotation.z = rotation[3];
    pose.poseIsValid = tracked == kTracking;
    pose.result = tracked == kTracking ? vr::TrackingResult_Running_OK : vr::TrackingResult_Running_OutOfRange;
    pose.deviceIsConnected = tracked != kOff;
    return pose;
}

// The headset's refresh rate.
constexpr double kHz = 90.0;

class Headset : public vr::ITrackedDeviceServerDriver, public vr::IVRDisplayComponent {
  public:
    vr::EVRInitError Activate(uint32_t index) override {
        index_ = index;
        render_w_ = static_cast<uint32_t>(Setting("renderWidth", 640));
        render_h_ = static_cast<uint32_t>(Setting("renderHeight", 640));
        auto *props = vr::VRProperties();
        auto c = props->TrackedDeviceToPropertyContainer(index);
        props->SetStringProperty(c, vr::Prop_ModelNumber_String, "steamvr-test-rig headset");
        props->SetStringProperty(c, vr::Prop_ManufacturerName_String, "steamvr-test-rig");
        props->SetStringProperty(c, vr::Prop_RenderModelName_String, "generic_hmd");
        props->SetFloatProperty(c, vr::Prop_UserIpdMeters_Float, 0.063f);
        props->SetFloatProperty(c, vr::Prop_UserHeadToEyeDepthMeters_Float, 0.0f);
        props->SetFloatProperty(c, vr::Prop_DisplayFrequency_Float, static_cast<float>(kHz));
        props->SetFloatProperty(c, vr::Prop_SecondsFromVsyncToPhotons_Float, 0.011f);
        props->SetUint64Property(c, vr::Prop_CurrentUniverseId_Uint64, 2);
        props->SetBoolProperty(c, vr::Prop_IsOnDesktop_Bool, false);
        props->SetBoolProperty(c, vr::Prop_HasDisplayComponent_Bool, true);
        direct_ok_ = direct_.Init(kHz, render_w_, render_h_);
        if (direct_ok_) {
            props->SetUint64Property(c, vr::Prop_GraphicsAdapterLuid_Uint64, direct_.AdapterLuid());
        } else {
            vr::VRDriverLog()->Log("steamvr_test_rig: no D3D11 device, so no display");
        }
        // Draw overlays from the headset's own pose, not the scene app's: with no scene app the
        // view would not move.
        props->SetBoolProperty(c, vr::Prop_ForceSystemLayerUseAppPoses_Bool, false);
        props->SetBoolProperty(c, vr::Prop_ContainsProximitySensor_Bool, true);
        vr::VRDriverInput()->CreateBooleanComponent(c, "/proximity", &proximity_);
        return vr::VRInitError_None;
    }

    void Deactivate() override { index_ = vr::k_unTrackedDeviceIndexInvalid; }
    void EnterStandby() override {}
    void *GetComponent(const char *name) override {
        if (std::strcmp(name, vr::IVRDisplayComponent_Version) == 0) {
            return static_cast<vr::IVRDisplayComponent *>(this);
        }
        if (direct_ok_ && std::strcmp(name, vr::IVRDriverDirectModeComponent_Version) == 0) {
            return static_cast<vr::IVRDriverDirectModeComponent *>(&direct_);
        }
        return nullptr;
    }
    void DebugRequest(const char *, char *response, uint32_t size) override {
        if (size > 0) {
            response[0] = 0;
        }
    }
    vr::DriverPose_t GetPose() override { return pose_; }

    void Update(const Head &head) {
        if (index_ == vr::k_unTrackedDeviceIndexInvalid) {
            return;
        }
        pose_ = Pose(head.tracked, head.position, head.rotation);
        vr::VRServerDriverHost()->TrackedDevicePoseUpdated(index_, pose_, sizeof(pose_));
        vr::VRDriverInput()->UpdateBooleanComponent(proximity_, head.proximity != 0, 0);
    }

    // IVRDisplayComponent: a flat, undistorted 90° view per eye, both eyes side by side on a
    // display that is no window (direct mode).
    void GetWindowBounds(int32_t *x, int32_t *y, uint32_t *w, uint32_t *h) override {
        *x = 0;
        *y = 0;
        *w = render_w_ * 2;
        *h = render_h_;
    }
    bool IsDisplayOnDesktop() override { return false; }
    bool IsDisplayRealDisplay() override { return false; }
    void GetRecommendedRenderTargetSize(uint32_t *w, uint32_t *h) override {
        *w = render_w_;
        *h = render_h_;
    }
    void GetEyeOutputViewport(vr::EVREye eye, uint32_t *x, uint32_t *y, uint32_t *w, uint32_t *h) override {
        *x = eye == vr::Eye_Left ? 0 : render_w_;
        *y = 0;
        *w = render_w_;
        *h = render_h_;
    }
    void GetProjectionRaw(vr::EVREye, float *left, float *right, float *top, float *bottom) override {
        *left = -1.0f;
        *right = 1.0f;
        *top = -1.0f;
        *bottom = 1.0f;
    }
    vr::DistortionCoordinates_t ComputeDistortion(vr::EVREye, float u, float v) override {
        vr::DistortionCoordinates_t out{};
        out.rfRed[0] = out.rfGreen[0] = out.rfBlue[0] = u;
        out.rfRed[1] = out.rfGreen[1] = out.rfBlue[1] = v;
        return out;
    }
    bool ComputeInverseDistortion(vr::HmdVector2_t *result, vr::EVREye, uint32_t, float u, float v) override {
        result->v[0] = u;
        result->v[1] = v;
        return true;
    }

  private:
    uint32_t index_ = vr::k_unTrackedDeviceIndexInvalid;
    vr::DriverPose_t pose_{};
    vr::VRInputComponentHandle_t proximity_ = 0;
    uint32_t render_w_ = 640, render_h_ = 640;
    rig::Direct direct_;
    bool direct_ok_ = false;
};

class Controller : public vr::ITrackedDeviceServerDriver {
  public:
    explicit Controller(bool left) : left_(left) {}

    vr::EVRInitError Activate(uint32_t index) override {
        index_ = index;
        auto *props = vr::VRProperties();
        auto c = props->TrackedDeviceToPropertyContainer(index);
        props->SetInt32Property(c, vr::Prop_ControllerRoleHint_Int32,
                                left_ ? vr::TrackedControllerRole_LeftHand : vr::TrackedControllerRole_RightHand);
        props->SetStringProperty(c, vr::Prop_InputProfilePath_String, "{indexcontroller}/input/index_controller_profile.json");
        props->SetStringProperty(c, vr::Prop_ControllerType_String, "knuckles");
        props->SetStringProperty(c, vr::Prop_ModelNumber_String, "steamvr-test-rig hand");
        props->SetStringProperty(c, vr::Prop_ManufacturerName_String, "steamvr-test-rig");
        props->SetStringProperty(c, vr::Prop_RenderModelName_String,
                                 left_ ? "{indexcontroller}valve_controller_knu_1_0_left" : "{indexcontroller}valve_controller_knu_1_0_right");
        auto *in = vr::VRDriverInput();
        in->CreateBooleanComponent(c, "/input/system/click", &system_);
        in->CreateBooleanComponent(c, "/input/a/click", &a_);
        in->CreateBooleanComponent(c, "/input/b/click", &b_);
        in->CreateBooleanComponent(c, "/input/trigger/click", &trigger_click_);
        in->CreateScalarComponent(c, "/input/trigger/value", &trigger_, vr::VRScalarType_Absolute, vr::VRScalarUnits_NormalizedOneSided);
        in->CreateScalarComponent(c, "/input/thumbstick/x", &stick_x_, vr::VRScalarType_Absolute, vr::VRScalarUnits_NormalizedTwoSided);
        in->CreateScalarComponent(c, "/input/thumbstick/y", &stick_y_, vr::VRScalarType_Absolute, vr::VRScalarUnits_NormalizedTwoSided);
        return vr::VRInitError_None;
    }

    void Deactivate() override { index_ = vr::k_unTrackedDeviceIndexInvalid; }
    void EnterStandby() override {}
    void *GetComponent(const char *) override { return nullptr; }
    void DebugRequest(const char *, char *response, uint32_t size) override {
        if (size > 0) {
            response[0] = 0;
        }
    }
    vr::DriverPose_t GetPose() override { return pose_; }

    void Update(const Hand &hand) {
        if (index_ == vr::k_unTrackedDeviceIndexInvalid) {
            return;
        }
        pose_ = Pose(hand.tracked, hand.position, hand.rotation);
        vr::VRServerDriverHost()->TrackedDevicePoseUpdated(index_, pose_, sizeof(pose_));
        auto *in = vr::VRDriverInput();
        in->UpdateBooleanComponent(system_, hand.system != 0, 0);
        in->UpdateBooleanComponent(a_, hand.a != 0, 0);
        in->UpdateBooleanComponent(b_, hand.b != 0, 0);
        in->UpdateBooleanComponent(trigger_click_, hand.trigger_click != 0, 0);
        in->UpdateScalarComponent(trigger_, hand.trigger, 0);
        in->UpdateScalarComponent(stick_x_, hand.stick[0], 0);
        in->UpdateScalarComponent(stick_y_, hand.stick[1], 0);
    }

  private:
    bool left_;
    uint32_t index_ = vr::k_unTrackedDeviceIndexInvalid;
    vr::DriverPose_t pose_{};
    vr::VRInputComponentHandle_t system_ = 0, a_ = 0, b_ = 0, trigger_click_ = 0, trigger_ = 0, stick_x_ = 0, stick_y_ = 0;
};

class Provider : public vr::IServerTrackedDeviceProvider {
  public:
    vr::EVRInitError Init(vr::IVRDriverContext *context) override {
        VR_INIT_SERVER_DRIVER_CONTEXT(context);
        auto *host = vr::VRServerDriverHost();
        host->TrackedDeviceAdded("steamvr-test-rig-head", vr::TrackedDeviceClass_HMD, &head_);
        host->TrackedDeviceAdded("steamvr-test-rig-hand-left", vr::TrackedDeviceClass_Controller, &left_);
        host->TrackedDeviceAdded("steamvr-test-rig-hand-right", vr::TrackedDeviceClass_Controller, &right_);
        vr::VRDriverLog()->Log("steamvr_test_rig: headset and two hands added");
        return vr::VRInitError_None;
    }

    void Cleanup() override {
        rig::CloseSharedMemory();
        VR_CLEANUP_SERVER_DRIVER_CONTEXT();
    }

    const char *const *GetInterfaceVersions() override { return vr::k_InterfaceVersions; }

    void RunFrame() override {
        volatile rig::Shared *s = rig::SharedMemory();
        // Until the rig is there: the headset worn at eye height, the hands out of range.
        Head head{kTracking, {0.0f, 1.6f, 0.0f}, {1.0f, 0.0f, 0.0f, 0.0f}, 1};
        Hand hands[2]{};
        hands[0].rotation[0] = hands[1].rotation[0] = 1.0f;
        if (s) {
            std::memcpy(&head, const_cast<const Head *>(&s->head), sizeof(head));
            std::memcpy(hands, const_cast<const Hand *>(s->hands), sizeof(hands));
            s->driver_frames = s->driver_frames + 1;
        }
        if (++frames_ == 1 || frames_ == 300) {
            char line[96];
            std::snprintf(line, sizeof(line), "steamvr_test_rig: frame %u, shared memory %s", frames_, s ? "found" : "missing");
            vr::VRDriverLog()->Log(line);
        }
        head_.Update(head);
        left_.Update(hands[0]);
        right_.Update(hands[1]);
        vr::VREvent_t event;
        while (vr::VRServerDriverHost()->PollNextEvent(&event, sizeof(event))) {
        }
    }

    bool ShouldBlockStandbyMode() override { return false; }
    void EnterStandby() override {}
    void LeaveStandby() override {}

  private:
    Headset head_;
    Controller left_{true};
    Controller right_{false};
    uint32_t frames_ = 0;
};

Provider g_provider;

}  // namespace

extern "C" void *steamvr_test_rig_factory(const char *interface_name, int *return_code) {
    if (std::strcmp(vr::IServerTrackedDeviceProvider_Version, interface_name) == 0) {
        return &g_provider;
    }
    if (return_code) {
        *return_code = vr::VRInitError_Init_InterfaceNotFound;
    }
    return nullptr;
}
