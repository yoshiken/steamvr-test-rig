#include "direct.h"

#include "pixels.h"

#include <dxgi.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <thread>

using Microsoft::WRL::ComPtr;

namespace rig {

using pixels::Kind;
using pixels::KindOf;

bool Direct::Init(double hz, uint32_t width, uint32_t height) {
    width_ = width;
    height_ = height;
    period_ = std::chrono::duration_cast<std::chrono::steady_clock::duration>(std::chrono::duration<double>(1.0 / hz));
    vsync_ = std::chrono::steady_clock::now();
    HRESULT hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0,
                                   D3D11_SDK_VERSION, &device_, nullptr, &context_);
    if (FAILED(hr)) {
        return false;
    }
    ComPtr<IDXGIDevice> dxgi;
    ComPtr<IDXGIAdapter> adapter;
    DXGI_ADAPTER_DESC desc{};
    if (SUCCEEDED(device_.As(&dxgi)) && SUCCEEDED(dxgi->GetAdapter(&adapter)) && SUCCEEDED(adapter->GetDesc(&desc))) {
        luid_ = (static_cast<uint64_t>(static_cast<uint32_t>(desc.AdapterLuid.HighPart)) << 32) | desc.AdapterLuid.LowPart;
    }
    return true;
}

void Direct::CreateSwapTextureSet(uint32_t pid, const SwapTextureSetDesc_t *desc, SwapTextureSet_t *out) {
    std::lock_guard<std::mutex> lock(mutex_);
    Set set{};
    set.pid = pid;
    D3D11_TEXTURE2D_DESC td{};
    td.Width = desc->nWidth;
    td.Height = desc->nHeight;
    td.MipLevels = 1;
    td.ArraySize = 1;
    td.Format = static_cast<DXGI_FORMAT>(desc->nFormat);
    td.SampleDesc.Count = desc->nSampleCount ? desc->nSampleCount : 1;
    td.Usage = D3D11_USAGE_DEFAULT;
    td.BindFlags = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET;
    td.MiscFlags = D3D11_RESOURCE_MISC_SHARED;
    for (int i = 0; i < 3; ++i) {
        ComPtr<IDXGIResource> resource;
        HANDLE handle = nullptr;
        if (FAILED(device_->CreateTexture2D(&td, nullptr, &set.textures[i])) || FAILED(set.textures[i].As(&resource)) ||
            FAILED(resource->GetSharedHandle(&handle))) {
            vr::VRDriverLog()->Log("steamvr_test_rig: could not create a swap texture");
            std::memset(out, 0, sizeof(*out));
            return;
        }
        set.handles[i] = reinterpret_cast<vr::SharedTextureHandle_t>(handle);
        out->rSharedTextureHandles[i] = set.handles[i];
    }
    out->unTextureFlags = 0;
    sets_.push_back(std::move(set));
    char line[160];
    std::snprintf(line, sizeof(line), "steamvr_test_rig: swap texture set %ux%u format %u samples %u for pid %u", desc->nWidth,
                  desc->nHeight, desc->nFormat, desc->nSampleCount, pid);
    vr::VRDriverLog()->Log(line);
}

void Direct::DestroySwapTextureSet(vr::SharedTextureHandle_t handle) {
    std::lock_guard<std::mutex> lock(mutex_);
    sets_.erase(std::remove_if(sets_.begin(), sets_.end(),
                               [&](const Set &s) { return std::find(std::begin(s.handles), std::end(s.handles), handle) != std::end(s.handles); }),
                sets_.end());
}

void Direct::DestroyAllSwapTextureSets(uint32_t pid) {
    std::lock_guard<std::mutex> lock(mutex_);
    sets_.erase(std::remove_if(sets_.begin(), sets_.end(), [&](const Set &s) { return s.pid == pid; }), sets_.end());
}

void Direct::GetNextSwapTextureSetIndex(vr::SharedTextureHandle_t handles[2], uint32_t (*indices)[2]) {
    std::lock_guard<std::mutex> lock(mutex_);
    for (int e = 0; e < 2; ++e) {
        (*indices)[e] = 0;
        for (Set &s : sets_) {
            if (std::find(std::begin(s.handles), std::end(s.handles), handles[e]) != std::end(s.handles)) {
                // Both eyes may share one set: step it once per call.
                if (e == 0 || handles[1] != handles[0]) {
                    s.index = (s.index + 1) % 3;
                }
                (*indices)[e] = s.index;
                break;
            }
        }
    }
}

void Direct::SubmitLayer(const SubmitLayerPerEye_t (&eyes)[2]) {
    std::lock_guard<std::mutex> lock(mutex_);
    Layer layer;
    layer.eyes[0] = eyes[0];
    layer.eyes[1] = eyes[1];
    layers_.push_back(layer);
}

ID3D11Texture2D *Direct::Texture(vr::SharedTextureHandle_t handle) {
    for (Set &s : sets_) {
        for (int i = 0; i < 3; ++i) {
            if (s.handles[i] == handle) {
                return s.textures[i].Get();
            }
        }
    }
    return nullptr;
}

ID3D11Texture2D *Direct::SyncTexture(vr::SharedTextureHandle_t handle) {
    if (handle != sync_handle_ || !sync_) {
        sync_.Reset();
        sync_handle_ = 0;
        if (FAILED(device_->OpenSharedResource(reinterpret_cast<HANDLE>(handle), IID_PPV_ARGS(&sync_)))) {
            return nullptr;
        }
        sync_handle_ = handle;
    }
    return sync_.Get();
}

uint32_t Direct::CopyLayers(const std::vector<Layer> &layers, uint32_t eye, std::vector<Copy> &out) {
    for (const Layer &layer : layers) {
        const SubmitLayerPerEye_t &l = layer.eyes[eye];
        ID3D11Texture2D *texture = Texture(l.hTexture);
        if (!texture) {
            continue;
        }
        D3D11_TEXTURE2D_DESC desc;
        texture->GetDesc(&desc);
        if (KindOf(desc.Format) == Kind::None) {
            return desc.Format;
        }
        if (desc.SampleDesc.Count > 1) {
            return 0x10000 | desc.SampleDesc.Count;
        }
        const vr::VRTextureBounds_t &b = l.bounds;
        pixels::Box region{};
        if (!pixels::BoxOf(b.uMin, b.vMin, b.uMax, b.vMax, desc.Width, desc.Height, &region)) {
            continue;
        }
        D3D11_BOX box{region.left, region.top, 0, region.right, region.bottom, 1};
        Copy copy{};
        copy.format = desc.Format;
        copy.width = box.right - box.left;
        copy.height = box.bottom - box.top;
        copy.flip_u = region.flip_u;
        copy.flip_v = region.flip_v;
        D3D11_TEXTURE2D_DESC sd{};
        sd.Width = copy.width;
        sd.Height = copy.height;
        sd.MipLevels = 1;
        sd.ArraySize = 1;
        sd.Format = desc.Format;
        sd.SampleDesc.Count = 1;
        sd.Usage = D3D11_USAGE_STAGING;
        sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (FAILED(device_->CreateTexture2D(&sd, nullptr, &copy.staging))) {
            continue;
        }
        context_->CopySubresourceRegion(copy.staging.Get(), 0, 0, 0, 0, texture, 0, &box);
        out.push_back(std::move(copy));
    }
    return 0;
}

void Direct::Finish(volatile Shared *shared, std::vector<Copy> &copies, uint32_t status, uint32_t detail) {
    uint32_t w = 0, h = 0;
    if (status == kCaptureOk && copies.empty()) {
        status = kCaptureNoLayers;
    }
    if (status == kCaptureOk) {
        // Each layer is scaled onto the render size (the scene app's may be any size).
        w = width_;
        h = height_;
        if (w > kMaxSide || h > kMaxSide) {
            status = kCaptureTooLarge;
            detail = std::max(w, h);
        }
    }
    if (status == kCaptureOk) {
        std::vector<float> rgb(size_t{w} * h * 3, 0.0f);
        for (size_t i = 0; i < copies.size(); ++i) {
            Copy &c = copies[i];
            D3D11_MAPPED_SUBRESOURCE m{};
            if (FAILED(context_->Map(c.staging.Get(), 0, D3D11_MAP_READ, 0, &m))) {
                status = kCaptureGpu;
                break;
            }
            // The scene is opaque; each layer over it is blended by its alpha.
            pixels::Draw(pixels::Layer{KindOf(c.format), static_cast<const uint8_t *>(m.pData), m.RowPitch, c.width,
                                       c.height, c.flip_u, c.flip_v},
                         i == 0, w, h, rgb.data());
            context_->Unmap(c.staging.Get(), 0);
        }
        if (status == kCaptureOk) {
            pixels::ToSrgb8(rgb.data(), size_t{w} * h, Pixels());
        }
    }
    shared->capture.width = status == kCaptureOk ? w : 0;
    shared->capture.height = status == kCaptureOk ? h : 0;
    shared->capture.layers = static_cast<uint32_t>(copies.size());
    shared->capture.status = status;
    shared->capture.detail = detail;
    std::atomic_thread_fence(std::memory_order_release);
    shared->capture.done = shared->capture.request;
}

void Direct::Present(vr::SharedTextureHandle_t sync) {
    std::lock_guard<std::mutex> lock(mutex_);
    std::vector<Layer> layers;
    layers.swap(layers_);
    ++presents_;
    if (presents_ == 1 || presents_ == 100) {
        char line[96];
        std::snprintf(line, sizeof(line), "steamvr_test_rig: present %u with %zu layers", presents_, layers.size());
        vr::VRDriverLog()->Log(line);
    }
    volatile Shared *shared = SharedMemory();
    bool wanted = shared && shared->capture.request != shared->capture.done;
    if (!wanted) {
        return;
    }
    // The compositor holds the sync texture's keyed mutex until its drawing into the layers
    // is done.
    ID3D11Texture2D *texture = SyncTexture(sync);
    ComPtr<IDXGIKeyedMutex> mutex;
    if (!texture || FAILED(texture->QueryInterface(IID_PPV_ARGS(&mutex))) || mutex->AcquireSync(0, 100) != S_OK) {
        return;  // Try again next frame.
    }
    std::vector<Copy> copies;
    uint32_t eye = shared->capture.eye == 1 ? 1 : 0;
    uint32_t bad = CopyLayers(layers, eye, copies);
    mutex->ReleaseSync(0);
    if (bad > 0xffff) {
        Finish(shared, copies, kCaptureGpu, bad & 0xffff);
    } else if (bad) {
        Finish(shared, copies, kCaptureFormat, bad);
    } else {
        Finish(shared, copies, kCaptureOk, 0);
    }
}

void Direct::PostPresent(const Throttling_t *) {
    // Vsync: the next tick of the headset's refresh after now.
    auto now = std::chrono::steady_clock::now();
    if (vsync_ + period_ * 4 < now) {
        vsync_ = now;
    }
    vsync_ += period_;
    std::this_thread::sleep_until(vsync_);
}

void Direct::GetFrameTiming(vr::DriverDirectMode_FrameTiming *timing) {
    if (timing->m_nSize >= sizeof(vr::DriverDirectMode_FrameTiming)) {
        timing->m_nNumFramePresents = 1;
        timing->m_nNumMisPresented = 0;
        timing->m_nNumDroppedFrames = 0;
    }
}

}  // namespace rig
