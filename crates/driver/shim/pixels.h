// Reading back what the compositor drew: texel formats, sRGB, and blending a frame's layers
// into one picture. No D3D device and no SteamVR here, so the Rust tests call it through the
// C functions at the end (crates/driver/src/pixels.rs).

#pragma once

#include <dxgiformat.h>

#include <cstddef>
#include <cstdint>

namespace rig::pixels {

float SrgbToLinear(float c);
uint8_t LinearToSrgb(float c);
// An IEEE half float.
float Half(uint16_t h);

// How a format's texels read back: linear RGBA floats.
enum class Kind { Rgba8, Bgra8, Bgrx8, Rgba16f, Rgb10a2, None };
Kind KindOf(DXGI_FORMAT f);

// Texel x of a mapped row as linear RGBA. 8- and 10-bit texels hold what the display shows
// (sRGB), whatever the view format; half floats are linear.
void Texel(Kind kind, const uint8_t *row, uint32_t x, float out[4]);

// The texels of a `width` × `height` texture that texture bounds (0..1, min > max flips that
// axis) cover: false when they cover none.
struct Box {
    uint32_t left, top, right, bottom;
    bool flip_u, flip_v;
};
bool BoxOf(float u_min, float v_min, float u_max, float v_max, uint32_t width, uint32_t height, Box *out);

// One layer's texels (`src_w` × `src_h`, rows `pitch` bytes apart), scaled to `w` × `h`
// (nearest texel) and drawn over `rgb` (linear, 3 floats a pixel). The first layer (the
// scene) is opaque; the others are blended by their alpha.
struct Layer {
    Kind kind;
    const uint8_t *data;
    size_t pitch;
    uint32_t width, height;
    bool flip_u, flip_v;
};
void Draw(const Layer &layer, bool opaque, uint32_t w, uint32_t h, float *rgb);

// Linear RGB to sRGB RGBA bytes (opaque), `n` pixels.
void ToSrgb8(const float *rgb, size_t n, uint8_t *out);

}  // namespace rig::pixels

// For the Rust tests.
extern "C" {
float rig_pixels_srgb_to_linear(float c);
uint8_t rig_pixels_linear_to_srgb(float c);
float rig_pixels_half(uint16_t h);
// Texel x of `row` in DXGI format `format`; false if the format is not read back.
bool rig_pixels_texel(uint32_t format, const uint8_t *row, uint32_t x, float out[4]);
bool rig_pixels_box(float u_min, float v_min, float u_max, float v_max, uint32_t width, uint32_t height,
                    uint32_t out[4], bool flip[2]);
// Draws a layer of DXGI format `format`; false if the format is not read back.
bool rig_pixels_draw(uint32_t format, const uint8_t *data, size_t pitch, uint32_t width, uint32_t height,
                     bool flip_u, bool flip_v, bool opaque, uint32_t w, uint32_t h, float *rgb);
void rig_pixels_to_srgb8(const float *rgb, size_t n, uint8_t *out);
}
