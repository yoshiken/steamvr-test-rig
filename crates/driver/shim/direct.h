// The headset's display in direct mode: the compositor hands each frame's layers (the scene
// app's picture, then each overlay and SteamVR's own UI, already drawn for the eye) to the
// driver instead of a desktop window. Nothing is shown anywhere; when the rig asks for a
// capture, the next frame's layers are read back and blended into the shared memory.

#pragma once

#include <d3d11.h>
#include <wrl/client.h>

#include <chrono>
#include <cstdint>
#include <mutex>
#include <vector>

#include "openvr_driver.h"
#include "shared.h"

namespace rig {

class Direct : public vr::IVRDriverDirectModeComponent {
  public:
    // A device on the default adapter; false if there is none. Captures are `width` × `height`
    // (the render size per eye).
    bool Init(double hz, uint32_t width, uint32_t height);
    // The adapter's LUID, for Prop_GraphicsAdapterLuid_Uint64 (the compositor must render on it).
    uint64_t AdapterLuid() const { return luid_; }

    void CreateSwapTextureSet(uint32_t pid, const SwapTextureSetDesc_t *desc, SwapTextureSet_t *out) override;
    void DestroySwapTextureSet(vr::SharedTextureHandle_t handle) override;
    void DestroyAllSwapTextureSets(uint32_t pid) override;
    void GetNextSwapTextureSetIndex(vr::SharedTextureHandle_t handles[2], uint32_t (*indices)[2]) override;
    void SubmitLayer(const SubmitLayerPerEye_t (&eyes)[2]) override;
    void Present(vr::SharedTextureHandle_t sync) override;
    void PostPresent(const Throttling_t *throttling) override;
    void GetFrameTiming(vr::DriverDirectMode_FrameTiming *timing) override;

  private:
    struct Set {
        uint32_t pid;
        uint32_t index;
        Microsoft::WRL::ComPtr<ID3D11Texture2D> textures[3];
        vr::SharedTextureHandle_t handles[3];
    };
    struct Layer {
        SubmitLayerPerEye_t eyes[2];
    };
    // A layer's region of one eye, copied out of its swap texture.
    struct Copy {
        Microsoft::WRL::ComPtr<ID3D11Texture2D> staging;
        DXGI_FORMAT format;
        uint32_t width, height;
        bool flip_u, flip_v;
    };

    ID3D11Texture2D *Texture(vr::SharedTextureHandle_t handle);
    ID3D11Texture2D *SyncTexture(vr::SharedTextureHandle_t handle);
    // Queues the copy of each layer's region of `eye`; the caller holds the sync texture.
    uint32_t CopyLayers(const std::vector<Layer> &layers, uint32_t eye, std::vector<Copy> &out);
    // Blends the copies into the shared memory's pixels and reports the capture done.
    void Finish(volatile Shared *shared, std::vector<Copy> &copies, uint32_t status, uint32_t detail);

    std::mutex mutex_;
    Microsoft::WRL::ComPtr<ID3D11Device> device_;
    Microsoft::WRL::ComPtr<ID3D11DeviceContext> context_;
    uint64_t luid_ = 0;
    std::vector<Set> sets_;
    std::vector<Layer> layers_;
    vr::SharedTextureHandle_t sync_handle_ = 0;
    Microsoft::WRL::ComPtr<ID3D11Texture2D> sync_;
    std::chrono::steady_clock::duration period_{};
    std::chrono::steady_clock::time_point vsync_{};
    uint32_t presents_ = 0;
    uint32_t width_ = 0, height_ = 0;
};

}  // namespace rig
