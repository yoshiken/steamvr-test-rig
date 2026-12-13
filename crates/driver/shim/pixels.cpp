#include "pixels.h"

#include <algorithm>
#include <cmath>
#include <cstring>

namespace rig::pixels {

float SrgbToLinear(float c) { return c <= 0.04045f ? c / 12.92f : std::pow((c + 0.055f) / 1.055f, 2.4f); }

uint8_t LinearToSrgb(float c) {
    c = std::clamp(c, 0.0f, 1.0f);
    float s = c <= 0.0031308f ? c * 12.92f : 1.055f * std::pow(c, 1.0f / 2.4f) - 0.055f;
    return static_cast<uint8_t>(std::lround(s * 255.0f));
}

float Half(uint16_t h) {
    uint32_t sign = (h >> 15) & 1, exp = (h >> 10) & 0x1f, mant = h & 0x3ff;
    float v;
    if (exp == 0) {
        v = std::ldexp(static_cast<float>(mant), -24);
    } else if (exp == 31) {
        // Infinity reads as the largest half, not a number as nothing.
        v = mant ? 0.0f : 65504.0f;
    } else {
        v = std::ldexp(static_cast<float>(mant | 0x400), static_cast<int>(exp) - 25);
    }
    return sign ? -v : v;
}

Kind KindOf(DXGI_FORMAT f) {
    switch (f) {
        case DXGI_FORMAT_R8G8B8A8_TYPELESS:
        case DXGI_FORMAT_R8G8B8A8_UNORM:
        case DXGI_FORMAT_R8G8B8A8_UNORM_SRGB:
            return Kind::Rgba8;
        case DXGI_FORMAT_B8G8R8A8_TYPELESS:
        case DXGI_FORMAT_B8G8R8A8_UNORM:
        case DXGI_FORMAT_B8G8R8A8_UNORM_SRGB:
            return Kind::Bgra8;
        case DXGI_FORMAT_B8G8R8X8_TYPELESS:
        case DXGI_FORMAT_B8G8R8X8_UNORM:
        case DXGI_FORMAT_B8G8R8X8_UNORM_SRGB:
            return Kind::Bgrx8;
        case DXGI_FORMAT_R16G16B16A16_TYPELESS:
        case DXGI_FORMAT_R16G16B16A16_FLOAT:
            return Kind::Rgba16f;
        case DXGI_FORMAT_R10G10B10A2_TYPELESS:
        case DXGI_FORMAT_R10G10B10A2_UNORM:
            return Kind::Rgb10a2;
        default:
            return Kind::None;
    }
}

void Texel(Kind kind, const uint8_t *row, uint32_t x, float out[4]) {
    switch (kind) {
        case Kind::Rgba8:
        case Kind::Bgra8:
        case Kind::Bgrx8: {
            const uint8_t *p = row + size_t{x} * 4;
            bool bgr = kind != Kind::Rgba8;
            out[0] = SrgbToLinear(p[bgr ? 2 : 0] / 255.0f);
            out[1] = SrgbToLinear(p[1] / 255.0f);
            out[2] = SrgbToLinear(p[bgr ? 0 : 2] / 255.0f);
            out[3] = kind == Kind::Bgrx8 ? 1.0f : p[3] / 255.0f;
            return;
        }
        case Kind::Rgba16f: {
            uint16_t h[4];
            std::memcpy(h, row + size_t{x} * 8, sizeof(h));
            for (int i = 0; i < 4; ++i) {
                out[i] = Half(h[i]);
            }
            out[3] = std::clamp(out[3], 0.0f, 1.0f);
            return;
        }
        case Kind::Rgb10a2: {
            uint32_t v;
            std::memcpy(&v, row + size_t{x} * 4, sizeof(v));
            out[0] = SrgbToLinear((v & 0x3ff) / 1023.0f);
            out[1] = SrgbToLinear(((v >> 10) & 0x3ff) / 1023.0f);
            out[2] = SrgbToLinear(((v >> 20) & 0x3ff) / 1023.0f);
            out[3] = (v >> 30) / 3.0f;
            return;
        }
        case Kind::None:
            break;
    }
    out[0] = out[1] = out[2] = 0.0f;
    out[3] = 1.0f;
}

bool BoxOf(float u_min, float v_min, float u_max, float v_max, uint32_t width, uint32_t height, Box *out) {
    auto px = [](float t, uint32_t size) {
        return static_cast<uint32_t>(std::clamp(std::lround(t * size), 0L, static_cast<long>(size)));
    };
    *out = Box{px(std::min(u_min, u_max), width), px(std::min(v_min, v_max), height),
               px(std::max(u_min, u_max), width), px(std::max(v_min, v_max), height),
               u_min > u_max, v_min > v_max};
    return out->right > out->left && out->bottom > out->top;
}

void Draw(const Layer &layer, bool opaque, uint32_t w, uint32_t h, float *rgb) {
    for (uint32_t y = 0; y < h; ++y) {
        uint32_t sy = std::min(layer.height - 1, static_cast<uint32_t>((y + 0.5) * layer.height / h));
        if (layer.flip_v) {
            sy = layer.height - 1 - sy;
        }
        const uint8_t *row = layer.data + sy * layer.pitch;
        for (uint32_t x = 0; x < w; ++x) {
            uint32_t sx = std::min(layer.width - 1, static_cast<uint32_t>((x + 0.5) * layer.width / w));
            if (layer.flip_u) {
                sx = layer.width - 1 - sx;
            }
            float t[4];
            Texel(layer.kind, row, sx, t);
            float a = opaque ? 1.0f : t[3];
            float *o = &rgb[(size_t{y} * w + x) * 3];
            for (int k = 0; k < 3; ++k) {
                o[k] = t[k] * a + o[k] * (1.0f - a);
            }
        }
    }
}

void ToSrgb8(const float *rgb, size_t n, uint8_t *out) {
    for (size_t p = 0; p < n; ++p) {
        for (int k = 0; k < 3; ++k) {
            out[p * 4 + k] = LinearToSrgb(rgb[p * 3 + k]);
        }
        out[p * 4 + 3] = 255;
    }
}

}  // namespace rig::pixels

using namespace rig::pixels;

extern "C" {
float rig_pixels_srgb_to_linear(float c) { return SrgbToLinear(c); }
uint8_t rig_pixels_linear_to_srgb(float c) { return LinearToSrgb(c); }
float rig_pixels_half(uint16_t h) { return Half(h); }

bool rig_pixels_texel(uint32_t format, const uint8_t *row, uint32_t x, float out[4]) {
    Kind kind = KindOf(static_cast<DXGI_FORMAT>(format));
    Texel(kind, row, x, out);
    return kind != Kind::None;
}

bool rig_pixels_box(float u_min, float v_min, float u_max, float v_max, uint32_t width, uint32_t height,
                    uint32_t out[4], bool flip[2]) {
    Box b{};
    bool some = BoxOf(u_min, v_min, u_max, v_max, width, height, &b);
    out[0] = b.left;
    out[1] = b.top;
    out[2] = b.right;
    out[3] = b.bottom;
    flip[0] = b.flip_u;
    flip[1] = b.flip_v;
    return some;
}

bool rig_pixels_draw(uint32_t format, const uint8_t *data, size_t pitch, uint32_t width, uint32_t height,
                     bool flip_u, bool flip_v, bool opaque, uint32_t w, uint32_t h, float *rgb) {
    Kind kind = KindOf(static_cast<DXGI_FORMAT>(format));
    if (kind == Kind::None) {
        return false;
    }
    Draw(Layer{kind, data, pitch, width, height, flip_u, flip_v}, opaque, w, h, rgb);
    return true;
}

void rig_pixels_to_srgb8(const float *rgb, size_t n, uint8_t *out) { ToSrgb8(rgb, n, out); }
}
