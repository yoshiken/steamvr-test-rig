// A headset, two controllers and trackers for tests. Each frame: read their state from the
// shared memory steamvr-test-rig writes (shared.h), report the poses, and update the inputs.
//
// The headset has no window: its display is in direct mode (direct.h), so the compositor
// hands it each frame's layers, and it reads them back when the rig asks for a capture.
// Unlike SteamVR's null headset it moves, and it has a proximity sensor, so SteamVR keeps it
// out of standby while it is "worn".
//
// Each device is named as the real one is (a Valve Index on lighthouse tracking, Index
// controllers or Vive wands, Vive trackers) and takes its input profile, so SteamVR's own
// bindings apply: the system button toggles the dashboard, the trigger drives the laser, and
// the legacy binding feeds IVRSystem::GetControllerState. Vibration apps ask for is counted
// in the shared memory.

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
using rig::kBones;

int32_t Setting(const char *key, int32_t fallback) {
    vr::EVRSettingsError error = vr::VRSettingsError_None;
    int32_t value = vr::VRSettings()->GetInt32(kSection, key, &error);
    return error == vr::VRSettingsError_None ? value : fallback;
}

vr::DriverPose_t Pose(uint32_t tracked, const float position[3], const float rotation[4],
                      const float *velocity = nullptr, const float *angular = nullptr) {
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
    for (int i = 0; i < 3 && velocity && angular; ++i) {
        pose.vecVelocity[i] = velocity[i];
        pose.vecAngularVelocity[i] = angular[i];
    }
    pose.poseIsValid = tracked == kTracking;
    pose.result = tracked == kTracking ? vr::TrackingResult_Running_OK : vr::TrackingResult_Running_OutOfRange;
    pose.deviceIsConnected = tracked != kOff;
    return pose;
}

// A device's name as the real one has it: apps tell hardware apart by these properties.
void Name(vr::PropertyContainerHandle_t c, const char *maker, const char *model) {
    auto *props = vr::VRProperties();
    props->SetStringProperty(c, vr::Prop_TrackingSystemName_String, "lighthouse");
    props->SetStringProperty(c, vr::Prop_ManufacturerName_String, maker);
    props->SetStringProperty(c, vr::Prop_ModelNumber_String, model);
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
        Name(c, "Valve", "Index");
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

// Inputs: each component reads its value from the hand's state.
class Inputs {
  public:
    void Bool(vr::PropertyContainerHandle_t c, const char *path, bool (*get)(const Hand &)) {
        vr::VRInputComponentHandle_t h = 0;
        vr::VRDriverInput()->CreateBooleanComponent(c, path, &h);
        bools_[nb_++] = {h, get};
    }
    void Scalar(vr::PropertyContainerHandle_t c, const char *path, float (*get)(const Hand &), bool two_sided = false) {
        vr::VRInputComponentHandle_t h = 0;
        vr::VRDriverInput()->CreateScalarComponent(c, path, &h, vr::VRScalarType_Absolute,
                                                   two_sided ? vr::VRScalarUnits_NormalizedTwoSided : vr::VRScalarUnits_NormalizedOneSided);
        scalars_[ns_++] = {h, get};
    }
    void Update(const Hand &hand) const {
        auto *in = vr::VRDriverInput();
        for (int i = 0; i < nb_; ++i) {
            in->UpdateBooleanComponent(bools_[i].h, bools_[i].get(hand), 0);
        }
        for (int i = 0; i < ns_; ++i) {
            in->UpdateScalarComponent(scalars_[i].h, scalars_[i].get(hand), 0);
        }
    }

  private:
    struct B {
        vr::VRInputComponentHandle_t h;
        bool (*get)(const Hand &);
    };
    struct S {
        vr::VRInputComponentHandle_t h;
        float (*get)(const Hand &);
    };
    B bools_[16]{};
    S scalars_[16]{};
    int nb_ = 0, ns_ = 0;
};

// The controller kinds (shared.h kControllers*).
enum class Kind { Index, Vive };

class Controller : public vr::ITrackedDeviceServerDriver {
  public:
    Controller(Kind kind, bool left) : kind_(kind), left_(left) {}

    const char *Serial() const {
        if (kind_ == Kind::Index) {
            return left_ ? "steamvr-test-rig-hand-left" : "steamvr-test-rig-hand-right";
        }
        return left_ ? "steamvr-test-rig-vive-left" : "steamvr-test-rig-vive-right";
    }

    vr::EVRInitError Activate(uint32_t index) override {
        index_ = index;
        auto *props = vr::VRProperties();
        auto c = props->TrackedDeviceToPropertyContainer(index);
        props->SetInt32Property(c, vr::Prop_ControllerRoleHint_Int32,
                                left_ ? vr::TrackedControllerRole_LeftHand : vr::TrackedControllerRole_RightHand);
        if (kind_ == Kind::Index) {
            ActivateIndex(c);
        } else {
            ActivateVive(c);
        }
        vr::VRDriverInput()->CreateHapticComponent(c, "/output/haptic", &haptic_);
        // A hand skeleton: the rig computes its bones from the finger curls it was given.
        vr::VRDriverInput()->CreateSkeletonComponent(
            c, left_ ? "/input/skeleton/left" : "/input/skeleton/right",
            left_ ? "/skeleton/hand/left" : "/skeleton/hand/right", "/pose/raw",
            kind_ == Kind::Index ? vr::VRSkeletalTracking_Partial : vr::VRSkeletalTracking_Estimated, nullptr, 0,
            &skeleton_);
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

    // `connected`: this kind is the one in use; the other is switched off.
    void Update(const Hand &hand, bool connected, const rig::Bone (&bones)[kBones]) {
        if (index_ == vr::k_unTrackedDeviceIndexInvalid) {
            return;
        }
        pose_ = Pose(connected ? hand.tracked : kOff, hand.position, hand.rotation, hand.velocity, hand.angular_velocity);
        vr::VRServerDriverHost()->TrackedDevicePoseUpdated(index_, pose_, sizeof(pose_));
        if (connected) {
            inputs_.Update(hand);
            UpdateSkeleton(bones);
        }
    }

    bool HasHaptic(vr::VRInputComponentHandle_t h) const { return haptic_ != 0 && h == haptic_; }
    bool Left() const { return left_; }

  private:
    void UpdateSkeleton(const rig::Bone (&from)[kBones]) const {
        if (skeleton_ == vr::k_ulInvalidInputComponentHandle) {
            return;
        }
        vr::VRBoneTransform_t bones[kBones];
        for (uint32_t i = 0; i < kBones; ++i) {
            const auto &p = from[i].position;
            const auto &q = from[i].orientation;
            bones[i].position = {p[0], p[1], p[2], p[3]};
            bones[i].orientation = {q[0], q[1], q[2], q[3]};
        }
        // The same bones for both ranges: the rig's hand has no controller in it to limit it.
        auto *input = vr::VRDriverInput();
        input->UpdateSkeletonComponent(skeleton_, vr::VRSkeletalMotionRange_WithController, bones, kBones);
        input->UpdateSkeletonComponent(skeleton_, vr::VRSkeletalMotionRange_WithoutController, bones, kBones);
    }

    // A Valve Index controller ("knuckles"), with the inputs of its input profile.
    void ActivateIndex(vr::PropertyContainerHandle_t c) {
        auto *props = vr::VRProperties();
        Name(c, "Valve", left_ ? "Knuckles Left" : "Knuckles Right");
        props->SetStringProperty(c, vr::Prop_InputProfilePath_String, "{indexcontroller}/input/index_controller_profile.json");
        props->SetStringProperty(c, vr::Prop_ControllerType_String, "knuckles");
        props->SetStringProperty(c, vr::Prop_RenderModelName_String,
                                 left_ ? "{indexcontroller}valve_controller_knu_1_0_left" : "{indexcontroller}valve_controller_knu_1_0_right");
        auto &in = inputs_;
        in.Bool(c, "/input/system/click", [](const Hand &h) { return h.system != 0; });
        in.Bool(c, "/input/system/touch", [](const Hand &h) { return h.system != 0; });
        in.Bool(c, "/input/a/click", [](const Hand &h) { return h.a != 0; });
        in.Bool(c, "/input/a/touch", [](const Hand &h) { return h.a != 0 || h.a_touch != 0; });
        in.Bool(c, "/input/b/click", [](const Hand &h) { return h.b != 0; });
        in.Bool(c, "/input/b/touch", [](const Hand &h) { return h.b != 0 || h.b_touch != 0; });
        in.Bool(c, "/input/trigger/click", [](const Hand &h) { return h.trigger_click != 0; });
        in.Bool(c, "/input/trigger/touch",
                [](const Hand &h) { return h.trigger_touch != 0 || h.trigger_click != 0 || h.trigger > 0.0f; });
        in.Scalar(c, "/input/trigger/value", [](const Hand &h) { return h.trigger; });
        in.Bool(c, "/input/trackpad/touch", [](const Hand &h) { return h.pad_touch != 0 || h.pad_click != 0; });
        in.Scalar(c, "/input/trackpad/x", [](const Hand &h) { return h.pad[0]; }, true);
        in.Scalar(c, "/input/trackpad/y", [](const Hand &h) { return h.pad[1]; }, true);
        in.Scalar(c, "/input/trackpad/force", [](const Hand &h) { return h.pad_click != 0 ? 1.0f : 0.0f; });
        in.Bool(c, "/input/grip/touch", [](const Hand &h) { return h.grip > 0.0f; });
        in.Scalar(c, "/input/grip/value", [](const Hand &h) { return h.grip; });
        in.Scalar(c, "/input/grip/force", [](const Hand &h) { return h.grip; });
        in.Bool(c, "/input/thumbstick/click", [](const Hand &h) { return h.stick_click != 0; });
        in.Bool(c, "/input/thumbstick/touch", [](const Hand &h) {
            return h.stick_touch != 0 || h.stick_click != 0 || h.stick[0] != 0.0f || h.stick[1] != 0.0f;
        });
        in.Scalar(c, "/input/thumbstick/x", [](const Hand &h) { return h.stick[0]; }, true);
        in.Scalar(c, "/input/thumbstick/y", [](const Hand &h) { return h.stick[1]; }, true);
    }

    // An HTC Vive wand ("vive_controller").
    void ActivateVive(vr::PropertyContainerHandle_t c) {
        auto *props = vr::VRProperties();
        Name(c, "HTC", "Vive. Controller MV");
        props->SetStringProperty(c, vr::Prop_InputProfilePath_String, "{htc}/input/vive_controller_profile.json");
        props->SetStringProperty(c, vr::Prop_ControllerType_String, "vive_controller");
        props->SetStringProperty(c, vr::Prop_RenderModelName_String, "vr_controller_vive_1_5");
        auto &in = inputs_;
        in.Bool(c, "/input/system/click", [](const Hand &h) { return h.system != 0; });
        in.Bool(c, "/input/application_menu/click", [](const Hand &h) { return h.menu != 0; });
        in.Bool(c, "/input/grip/click", [](const Hand &h) { return h.grip > 0.5f; });
        in.Bool(c, "/input/trigger/click", [](const Hand &h) { return h.trigger_click != 0; });
        in.Scalar(c, "/input/trigger/value", [](const Hand &h) { return h.trigger; });
        in.Bool(c, "/input/trackpad/touch", [](const Hand &h) { return h.pad_touch != 0 || h.pad_click != 0; });
        in.Bool(c, "/input/trackpad/click", [](const Hand &h) { return h.pad_click != 0; });
        in.Scalar(c, "/input/trackpad/x", [](const Hand &h) { return h.pad[0]; }, true);
        in.Scalar(c, "/input/trackpad/y", [](const Hand &h) { return h.pad[1]; }, true);
    }

    Kind kind_;
    bool left_;
    uint32_t index_ = vr::k_unTrackedDeviceIndexInvalid;
    vr::DriverPose_t pose_{};
    Inputs inputs_;
    vr::VRInputComponentHandle_t haptic_ = 0;
    vr::VRInputComponentHandle_t skeleton_ = vr::k_ulInvalidInputComponentHandle;
};

// A Vive tracker. SteamVR gives it a role (waist, feet, …) from its `trackers` setting, keyed
// by the device path /devices/steamvr_test_rig/<serial>.
class TrackerDevice : public vr::ITrackedDeviceServerDriver {
  public:
    void SetSlot(uint32_t slot) {
        std::snprintf(serial_, sizeof(serial_), "steamvr-test-rig-tracker-%u", slot);
    }
    const char *Serial() const { return serial_; }

    vr::EVRInitError Activate(uint32_t index) override {
        index_ = index;
        auto *props = vr::VRProperties();
        auto c = props->TrackedDeviceToPropertyContainer(index);
        Name(c, "HTC", "VIVE Tracker 3.0 MV");
        props->SetInt32Property(c, vr::Prop_ControllerRoleHint_Int32, vr::TrackedControllerRole_OptOut);
        props->SetStringProperty(c, vr::Prop_InputProfilePath_String, "{htc}/input/vive_tracker_profile.json");
        props->SetStringProperty(c, vr::Prop_ControllerType_String, "vive_tracker");
        props->SetStringProperty(c, vr::Prop_RenderModelName_String, "{htc}vr_tracker_vive_3_0");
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

    void Update(const rig::Tracker &t) {
        if (index_ == vr::k_unTrackedDeviceIndexInvalid) {
            return;
        }
        pose_ = Pose(t.tracked, t.position, t.rotation);
        vr::VRServerDriverHost()->TrackedDevicePoseUpdated(index_, pose_, sizeof(pose_));
    }

  private:
    char serial_[48] = "";
    uint32_t index_ = vr::k_unTrackedDeviceIndexInvalid;
    vr::DriverPose_t pose_{};
};

class Provider : public vr::IServerTrackedDeviceProvider {
  public:
    vr::EVRInitError Init(vr::IVRDriverContext *context) override {
        VR_INIT_SERVER_DRIVER_CONTEXT(context);
        vr::VRServerDriverHost()->TrackedDeviceAdded("steamvr-test-rig-head", vr::TrackedDeviceClass_HMD, &head_);
        for (uint32_t i = 0; i < rig::kTrackers; ++i) {
            trackers_[i].SetSlot(i);
        }
        vr::VRDriverLog()->Log("steamvr_test_rig: headset added");
        return vr::VRInitError_None;
    }

    void Cleanup() override {
        rig::CloseSharedMemory();
        VR_CLEANUP_SERVER_DRIVER_CONTEXT();
    }

    const char *const *GetInterfaceVersions() override { return vr::k_InterfaceVersions; }

    void RunFrame() override {
        volatile rig::Shared *s = rig::SharedMemory();
        // Until the rig is there: the headset worn at eye height, Index controllers out of
        // range.
        Head head{kTracking, {0.0f, 1.6f, 0.0f}, {1.0f, 0.0f, 0.0f, 0.0f}, 1};
        Hand hands[2]{};
        hands[0].rotation[0] = hands[1].rotation[0] = 1.0f;
        rig::Tracker trackers[rig::kTrackers]{};
        // Until the rig has written a skeleton: every bone at the wrist, unrotated.
        rig::Bone bones[2][kBones];
        for (auto &hand : bones) {
            for (auto &b : hand) {
                b = rig::Bone{{0.0f, 0.0f, 0.0f, 1.0f}, {1.0f, 0.0f, 0.0f, 0.0f}};
            }
        }
        uint32_t kind = rig::kControllersIndex;
        if (s) {
            std::memcpy(&head, const_cast<const Head *>(&s->head), sizeof(head));
            std::memcpy(hands, const_cast<const Hand *>(s->hands), sizeof(hands));
            std::memcpy(trackers, const_cast<const rig::Tracker *>(s->trackers), sizeof(trackers));
            std::memcpy(bones, const_cast<const rig::Bone(*)[kBones]>(s->bones), sizeof(bones));
            kind = s->controllers == rig::kControllersVive ? rig::kControllersVive : rig::kControllersIndex;
            s->driver_frames = s->driver_frames + 1;
        }
        if (++frames_ == 1 || frames_ == 300) {
            char line[96];
            std::snprintf(line, sizeof(line), "steamvr_test_rig: frame %u, shared memory %s", frames_, s ? "found" : "missing");
            vr::VRDriverLog()->Log(line);
        }
        auto *host = vr::VRServerDriverHost();
        // A kind of controller joins the first time it is used, and stays (switched off when
        // the other is in use): SteamVR cannot take a device away.
        if (!added_[kind]) {
            for (auto &c : hands_[kind]) {
                host->TrackedDeviceAdded(c.Serial(), vr::TrackedDeviceClass_Controller, &c);
            }
            added_[kind] = true;
            vr::VRDriverLog()->Log(kind == rig::kControllersVive ? "steamvr_test_rig: Vive wands added"
                                                                 : "steamvr_test_rig: Index controllers added");
        }
        for (uint32_t i = 0; i < rig::kTrackers; ++i) {
            if (trackers[i].present && !tracker_added_[i]) {
                host->TrackedDeviceAdded(trackers_[i].Serial(), vr::TrackedDeviceClass_GenericTracker, &trackers_[i]);
                tracker_added_[i] = true;
            }
        }
        head_.Update(head);
        for (uint32_t k = 0; k < 2; ++k) {
            hands_[k][0].Update(hands[0], k == kind, bones[0]);
            hands_[k][1].Update(hands[1], k == kind, bones[1]);
        }
        for (uint32_t i = 0; i < rig::kTrackers; ++i) {
            trackers_[i].Update(trackers[i]);
        }
        vr::VREvent_t event;
        while (host->PollNextEvent(&event, sizeof(event))) {
            if (event.eventType == vr::VREvent_Input_HapticVibration && s) {
                Haptic(s, event.data.hapticVibration);
            }
        }
    }

    bool ShouldBlockStandbyMode() override { return false; }
    void EnterStandby() override {}
    void LeaveStandby() override {}

  private:
    // Counts a vibration an app asked of a hand, for the rig to read.
    void Haptic(volatile rig::Shared *s, const vr::VREvent_HapticVibration_t &v) {
        for (auto &kind : hands_) {
            for (auto &c : kind) {
                if (!c.HasHaptic(v.componentHandle)) {
                    continue;
                }
                volatile rig::Haptic &h = s->haptics[c.Left() ? 0 : 1];
                h.duration = v.fDurationSeconds;
                h.frequency = v.fFrequency;
                h.amplitude = v.fAmplitude;
                h.count = h.count + 1;
                return;
            }
        }
    }

    Headset head_;
    // [kind][left, right]
    Controller hands_[2][2]{{{Kind::Index, true}, {Kind::Index, false}}, {{Kind::Vive, true}, {Kind::Vive, false}}};
    bool added_[2]{};
    TrackerDevice trackers_[rig::kTrackers];
    bool tracker_added_[rig::kTrackers]{};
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
