//! Tests of `shim/pixels.cpp`: how the driver reads back what the compositor drew (texel
//! formats, sRGB, half floats, texture bounds) and blends a frame's layers into the capture.
//! The real SteamVR tests see only the formats this machine's compositor picks; these cover
//! every format the driver accepts.

use std::ffi::c_float;

extern "C" {
    fn rig_pixels_srgb_to_linear(c: c_float) -> c_float;
    fn rig_pixels_linear_to_srgb(c: c_float) -> u8;
    fn rig_pixels_half(h: u16) -> c_float;
    fn rig_pixels_texel(format: u32, row: *const u8, x: u32, out: *mut [c_float; 4]) -> bool;
    fn rig_pixels_box(
        u_min: c_float,
        v_min: c_float,
        u_max: c_float,
        v_max: c_float,
        width: u32,
        height: u32,
        out: *mut [u32; 4],
        flip: *mut [bool; 2],
    ) -> bool;
    fn rig_pixels_draw(
        format: u32,
        data: *const u8,
        pitch: usize,
        width: u32,
        height: u32,
        flip_u: bool,
        flip_v: bool,
        opaque: bool,
        w: u32,
        h: u32,
        rgb: *mut c_float,
    ) -> bool;
    fn rig_pixels_to_srgb8(rgb: *const c_float, n: usize, out: *mut u8);
}

// DXGI_FORMAT values.
const R32G32B32A32_FLOAT: u32 = 2;
const R16G16B16A16_TYPELESS: u32 = 9;
const R16G16B16A16_FLOAT: u32 = 10;
const R10G10B10A2_TYPELESS: u32 = 23;
const R10G10B10A2_UNORM: u32 = 24;
const R8G8B8A8_TYPELESS: u32 = 27;
const R8G8B8A8_UNORM: u32 = 28;
const R8G8B8A8_UNORM_SRGB: u32 = 29;
const B8G8R8A8_UNORM: u32 = 87;
const B8G8R8X8_UNORM: u32 = 88;
const B8G8R8A8_TYPELESS: u32 = 90;
const B8G8R8A8_UNORM_SRGB: u32 = 91;
const B8G8R8X8_TYPELESS: u32 = 92;
const B8G8R8X8_UNORM_SRGB: u32 = 93;

fn texel(format: u32, row: &[u8], x: u32) -> Option<[f32; 4]> {
    let mut out = [0.0; 4];
    // SAFETY: `row` holds texel `x` (the tests size it so); `out` is 4 floats.
    unsafe { rig_pixels_texel(format, row.as_ptr(), x, &mut out) }.then_some(out)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn near4(a: [f32; 4], b: [f32; 4]) -> bool {
    (0..4).all(|i| near(a[i], b[i]))
}

fn srgb(v: u8) -> f32 {
    // SAFETY: a pure function.
    unsafe { rig_pixels_srgb_to_linear(f32::from(v) / 255.0) }
}

fn bx(u: [f32; 2], v: [f32; 2], w: u32, h: u32) -> Option<([u32; 4], [bool; 2])> {
    let (mut out, mut flip) = ([0; 4], [false; 2]);
    // SAFETY: plain values and two out-arrays of the right size.
    unsafe { rig_pixels_box(u[0], v[0], u[1], v[1], w, h, &mut out, &mut flip) }
        .then_some((out, flip))
}

struct Layer<'a> {
    format: u32,
    data: &'a [u8],
    pitch: usize,
    size: [u32; 2],
    flip: [bool; 2],
}

fn draw(layer: &Layer, opaque: bool, w: u32, h: u32, rgb: &mut [f32]) -> bool {
    assert_eq!(rgb.len(), (w * h * 3) as usize);
    assert!(layer.data.len() >= layer.pitch * layer.size[1] as usize);
    // SAFETY: `data` holds `size[1]` rows of `pitch` bytes; `rgb` holds w × h pixels.
    unsafe {
        rig_pixels_draw(
            layer.format,
            layer.data.as_ptr(),
            layer.pitch,
            layer.size[0],
            layer.size[1],
            layer.flip[0],
            layer.flip[1],
            opaque,
            w,
            h,
            rgb.as_mut_ptr(),
        )
    }
}

fn rgba8(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels.iter().flatten().copied().collect()
}

#[test]
fn every_srgb_byte_comes_back_through_linear() {
    for v in 0..=255u8 {
        // SAFETY: a pure function.
        assert_eq!(unsafe { rig_pixels_linear_to_srgb(srgb(v)) }, v);
    }
    assert!(near(srgb(255), 1.0) && srgb(0) == 0.0);
    assert!(
        (srgb(188) - 0.5).abs() < 0.005,
        "mid gray is about 188: {}",
        srgb(188)
    );
    // SAFETY: a pure function.
    unsafe {
        assert_eq!(rig_pixels_linear_to_srgb(-1.0), 0, "clamped below");
        assert_eq!(rig_pixels_linear_to_srgb(7.0), 255, "and above");
    }
}

#[test]
fn half_floats_read_as_ieee_says() {
    // SAFETY: a pure function.
    let half = |h| unsafe { rig_pixels_half(h) };
    assert_eq!(half(0x0000), 0.0);
    assert_eq!(half(0x3c00), 1.0);
    assert_eq!(half(0x3800), 0.5);
    assert_eq!(half(0xc000), -2.0);
    assert_eq!(half(0x7bff), 65504.0, "the largest");
    assert_eq!(half(0x0001), 2f32.powi(-24), "the smallest subnormal");
    assert_eq!(
        half(0x03ff),
        1023.0 * 2f32.powi(-24),
        "the largest subnormal"
    );
    assert_eq!(half(0x7c00), 65504.0, "infinity as the largest");
    assert_eq!(half(0x7e00), 0.0, "not a number as nothing");
}

#[test]
fn eight_bit_formats_read_their_channels_in_their_order() {
    let row = rgba8(&[[0, 0, 0, 0], [255, 188, 0, 128]]);
    let (r, g, a) = (1.0, srgb(188), 128.0 / 255.0);
    for f in [R8G8B8A8_TYPELESS, R8G8B8A8_UNORM, R8G8B8A8_UNORM_SRGB] {
        assert!(near4(texel(f, &row, 1).unwrap(), [r, g, 0.0, a]), "{f}");
    }
    for f in [B8G8R8A8_TYPELESS, B8G8R8A8_UNORM, B8G8R8A8_UNORM_SRGB] {
        assert!(
            near4(texel(f, &row, 1).unwrap(), [0.0, g, r, a]),
            "{f}: blue first"
        );
    }
    for f in [B8G8R8X8_TYPELESS, B8G8R8X8_UNORM, B8G8R8X8_UNORM_SRGB] {
        assert!(
            near4(texel(f, &row, 1).unwrap(), [0.0, g, r, 1.0]),
            "{f}: no alpha"
        );
    }
    // Texel 0 is the first four bytes.
    assert!(near4(texel(R8G8B8A8_UNORM, &row, 0).unwrap(), [0.0; 4]));
}

#[test]
fn half_float_texels_are_linear_with_alpha_clamped() {
    let halves: [u16; 8] = [
        0x3800, 0x3c00, 0x0000, 0x3800, 0x4000, 0x0000, 0x0000, 0x4000,
    ];
    let row: Vec<u8> = halves.iter().flat_map(|h| h.to_le_bytes()).collect();
    for f in [R16G16B16A16_TYPELESS, R16G16B16A16_FLOAT] {
        assert_eq!(
            texel(f, &row, 0),
            Some([0.5, 1.0, 0.0, 0.5]),
            "not decoded as sRGB"
        );
        assert_eq!(
            texel(f, &row, 1),
            Some([2.0, 0.0, 0.0, 1.0]),
            "HDR color kept, alpha ≤ 1"
        );
    }
}

#[test]
fn ten_bit_texels_unpack_from_the_low_bits() {
    let pack = |r: u32, g: u32, b: u32, a: u32| (r | g << 10 | b << 20 | a << 30).to_le_bytes();
    let row: Vec<u8> = [
        pack(1023, 0, 0, 3),
        pack(0, 1023, 0, 1),
        pack(0, 0, 1023, 0),
    ]
    .concat();
    for f in [R10G10B10A2_TYPELESS, R10G10B10A2_UNORM] {
        assert!(near4(texel(f, &row, 0).unwrap(), [1.0, 0.0, 0.0, 1.0]));
        assert!(near4(
            texel(f, &row, 1).unwrap(),
            [0.0, 1.0, 0.0, 1.0 / 3.0]
        ));
        assert!(near4(texel(f, &row, 2).unwrap(), [0.0, 0.0, 1.0, 0.0]));
    }
}

#[test]
fn other_formats_are_refused() {
    let row = [255u8; 16];
    assert_eq!(texel(R32G32B32A32_FLOAT, &row, 0), None);
    assert_eq!(texel(0, &row, 0), None);
    let mut rgb = [0.5; 3];
    let layer = Layer {
        format: R32G32B32A32_FLOAT,
        data: &row,
        pitch: 16,
        size: [1, 1],
        flip: [false; 2],
    };
    assert!(!draw(&layer, true, 1, 1, &mut rgb));
    assert_eq!(rgb, [0.5; 3], "and draw nothing");
}

#[test]
fn texture_bounds_pick_texels_and_say_which_way_round() {
    assert_eq!(
        bx([0.0, 1.0], [0.0, 1.0], 100, 50),
        Some(([0, 0, 100, 50], [false, false]))
    );
    // One eye of a side-by-side texture.
    assert_eq!(
        bx([0.5, 1.0], [0.0, 1.0], 200, 100),
        Some(([100, 0, 200, 100], [false, false]))
    );
    // Upside down (OpenGL apps) and mirrored.
    assert_eq!(
        bx([0.0, 1.0], [1.0, 0.0], 64, 64),
        Some(([0, 0, 64, 64], [false, true]))
    );
    assert_eq!(
        bx([1.0, 0.0], [0.0, 1.0], 64, 64),
        Some(([0, 0, 64, 64], [true, false]))
    );
    // Out of range is clamped; nothing covered is nothing.
    assert_eq!(
        bx([-0.5, 1.5], [0.0, 1.0], 10, 10),
        Some(([0, 0, 10, 10], [false, false]))
    );
    assert_eq!(bx([0.3, 0.3], [0.0, 1.0], 10, 10), None);
    assert_eq!(
        bx([0.0, 1.0], [0.0, 0.01], 10, 10),
        None,
        "less than a texel"
    );
}

#[test]
fn a_layer_is_scaled_to_the_capture_by_nearest_texel() {
    // 2 × 2: red, green / blue, white.
    let data = rgba8(&[
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255; 4],
    ]);
    let layer = Layer {
        format: R8G8B8A8_UNORM,
        data: &data,
        pitch: 8,
        size: [2, 2],
        flip: [false; 2],
    };
    let mut rgb = vec![0.0; 4 * 4 * 3];
    assert!(draw(&layer, true, 4, 4, &mut rgb));
    let at = |rgb: &[f32], x: usize, y: usize| -> [f32; 3] {
        let i = (y * 4 + x) * 3;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    assert_eq!(at(&rgb, 0, 0), [1.0, 0.0, 0.0]);
    assert_eq!(at(&rgb, 1, 1), [1.0, 0.0, 0.0], "each texel covers 2 × 2");
    assert_eq!(at(&rgb, 3, 0), [0.0, 1.0, 0.0]);
    assert_eq!(at(&rgb, 0, 3), [0.0, 0.0, 1.0]);
    assert_eq!(at(&rgb, 3, 3), [1.0, 1.0, 1.0]);

    // Flipped both ways, the corners swap.
    let flipped = Layer {
        flip: [true, true],
        ..layer
    };
    assert!(draw(&flipped, true, 4, 4, &mut rgb));
    assert_eq!(at(&rgb, 0, 0), [1.0, 1.0, 1.0]);
    assert_eq!(at(&rgb, 3, 3), [1.0, 0.0, 0.0]);
}

#[test]
fn rows_are_read_by_their_pitch_not_their_width() {
    // 1 × 2 texels in rows padded to 16 bytes, as D3D maps them.
    let mut data = vec![7u8; 32];
    data[..4].copy_from_slice(&[255, 0, 0, 255]);
    data[16..20].copy_from_slice(&[0, 0, 255, 255]);
    let layer = Layer {
        format: R8G8B8A8_UNORM,
        data: &data,
        pitch: 16,
        size: [1, 2],
        flip: [false; 2],
    };
    let mut rgb = vec![0.0; 2 * 3];
    assert!(draw(&layer, true, 1, 2, &mut rgb));
    assert_eq!(rgb, [1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn layers_over_the_scene_blend_by_their_alpha_but_the_scene_is_opaque() {
    let scene_data = rgba8(&[[255, 0, 0, 0]]);
    let scene = Layer {
        format: R8G8B8A8_UNORM,
        data: &scene_data,
        pitch: 4,
        size: [1, 1],
        flip: [false; 2],
    };
    let mut rgb = vec![0.0; 3];
    assert!(draw(&scene, true, 1, 1, &mut rgb));
    assert_eq!(
        rgb,
        [1.0, 0.0, 0.0],
        "a transparent scene texel still shows"
    );

    // A half-transparent green overlay: half of each, in linear light.
    let half_green = rgba8(&[[0, 255, 0, 128]]);
    let overlay = Layer {
        data: &half_green,
        ..scene
    };
    assert!(draw(&overlay, false, 1, 1, &mut rgb));
    let a = 128.0 / 255.0;
    assert!(
        near(rgb[0], 1.0 - a) && near(rgb[1], a) && rgb[2] == 0.0,
        "{rgb:?}"
    );

    // A clear overlay changes nothing.
    let before = rgb.clone();
    let clear = rgba8(&[[0, 0, 255, 0]]);
    assert!(draw(
        &Layer {
            data: &clear,
            ..scene
        },
        false,
        1,
        1,
        &mut rgb
    ));
    assert_eq!(rgb, before);
}

#[test]
fn the_capture_is_srgb_bytes_and_opaque() {
    let rgb = [0.0, 0.5, 1.0, 2.0, -1.0, srgb(100)];
    let mut out = [0u8; 8];
    // SAFETY: 2 pixels in, 2 out.
    unsafe { rig_pixels_to_srgb8(rgb.as_ptr(), 2, out.as_mut_ptr()) };
    assert_eq!(out, [0, 188, 255, 255, 255, 0, 100, 255]);
}
