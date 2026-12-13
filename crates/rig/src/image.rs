//! Captured frames: GPU rows into straight RGBA, their mean color, and PNG files.

use std::path::Path;

/// How the GPU stores a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Red, green, blue, alpha.
    Rgba,
    /// Blue, green, red, alpha.
    Bgra,
}

/// An opaque picture, straight RGBA, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Frame {
    /// Packs `height` rows of `pitch` bytes (each starting with `width` pixels in `order`)
    /// into a frame. Alpha is made opaque: what the compositor leaves there is not what the
    /// headset shows.
    pub fn from_rows(width: u32, height: u32, pitch: usize, order: Order, rows: &[u8]) -> Self {
        let line = width as usize * 4;
        assert!(pitch >= line && rows.len() >= pitch * (height as usize).saturating_sub(1) + line);
        let mut rgba = Vec::with_capacity(line * height as usize);
        for y in 0..height as usize {
            for px in rows[y * pitch..y * pitch + line].as_chunks::<4>().0 {
                let [r, g, b] = match order {
                    Order::Rgba => [px[0], px[1], px[2]],
                    Order::Bgra => [px[2], px[1], px[0]],
                };
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Mean red, green, blue over the frame, or over the box `[x, y, w, h]` (0..1 of the
    /// frame from the top left).
    pub fn mean(&self, region: Option<[f32; 4]>) -> [u8; 3] {
        let [x0, y0, w, h] = region.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let span = |start: f32, len: f32, size: u32| {
            let a = ((start * size as f32) as u32).min(size.saturating_sub(1));
            let b = (((start + len) * size as f32).ceil() as u32).clamp(a + 1, size);
            a..b
        };
        let (xs, ys) = (span(x0, w, self.width), span(y0, h, self.height));
        let mut sum = [0u64; 3];
        let mut n = 0u64;
        for y in ys {
            for x in xs.clone() {
                let i = (y * self.width + x) as usize * 4;
                for (s, &c) in sum.iter_mut().zip(&self.rgba[i..i + 3]) {
                    *s += u64::from(c);
                }
                n += 1;
            }
        }
        sum.map(|s| (s / n.max(1)) as u8)
    }

    /// Writes the frame as a PNG (creating the folder), through a `.part` file so a reader
    /// never sees half of it.
    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("png.part");
        {
            let file = std::io::BufWriter::new(std::fs::File::create(&part)?);
            let mut encoder = png::Encoder::new(file, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
            writer
                .write_image_data(&self.rgba)
                .map_err(std::io::Error::other)?;
            writer.finish().map_err(std::io::Error::other)?;
        }
        std::fs::rename(&part, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_packed_swizzled_and_made_opaque() {
        // 2×2, BGRA, a pitch of 12 bytes (4 bytes of padding per row).
        let rows = [
            1, 2, 3, 0, 4, 5, 6, 9, 0xEE, 0xEE, 0xEE, 0xEE, //
            7, 8, 9, 0, 10, 11, 12, 0, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let f = Frame::from_rows(2, 2, 12, Order::Bgra, &rows);
        assert_eq!(
            f.rgba,
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
        );
        let f = Frame::from_rows(1, 1, 4, Order::Rgba, &[1, 2, 3, 4]);
        assert_eq!(f.rgba, [1, 2, 3, 255]);
    }

    #[test]
    fn the_mean_covers_the_frame_or_a_box_of_it() {
        // Left half red, right half blue, 4×2.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                rgba.extend_from_slice(if x < 2 {
                    &[255, 0, 0, 255]
                } else {
                    &[0, 0, 255, 255]
                });
            }
        }
        let f = Frame {
            width: 4,
            height: 2,
            rgba,
        };
        assert_eq!(f.mean(None), [127, 0, 127]);
        assert_eq!(f.mean(Some([0.0, 0.0, 0.5, 1.0])), [255, 0, 0]);
        assert_eq!(f.mean(Some([0.5, 0.0, 0.5, 1.0])), [0, 0, 255]);
        // A box smaller than a pixel still takes one.
        assert_eq!(f.mean(Some([0.9, 0.9, 0.0, 0.0])), [0, 0, 255]);
    }

    #[test]
    fn a_frame_round_trips_through_png() {
        let dir = std::env::temp_dir().join(format!("steamvr-test-rig-{}", std::process::id()));
        let path = dir.join("sub/frame.png");
        let f = Frame {
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
        };
        f.save_png(&path).unwrap();
        let decoder =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(&buf[..8], &f.rgba[..]);
        assert!(!path.with_extension("png.part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
