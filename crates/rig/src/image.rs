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

/// How two pictures differ ([`Frame::difference`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Difference {
    /// Mean difference per channel, 0..255.
    pub mean_delta: f32,
    /// Share of the pixels that changed, 0..1.
    pub changed: f32,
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

    /// The columns and rows of the box `[x, y, w, h]` (0..1 of the frame from the top left;
    /// the whole frame when `None`), at least one pixel.
    fn span(&self, region: Option<[f32; 4]>) -> (std::ops::Range<u32>, std::ops::Range<u32>) {
        let [x0, y0, w, h] = region.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let span = |start: f32, len: f32, size: u32| {
            let a = ((start * size as f32) as u32).min(size.saturating_sub(1));
            let b = (((start + len) * size as f32).ceil() as u32).clamp(a + 1, size);
            a..b
        };
        (span(x0, w, self.width), span(y0, h, self.height))
    }

    /// Mean red, green, blue over the frame, or over the box `[x, y, w, h]` (0..1 of the
    /// frame from the top left).
    pub fn mean(&self, region: Option<[f32; 4]>) -> [u8; 3] {
        let (xs, ys) = self.span(region);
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

    /// How this frame differs from `other` (the same size) over the frame or a box of it:
    /// the mean difference per channel (0..255), and the share of pixels where some channel
    /// differs by more than `threshold`.
    pub fn difference(
        &self,
        other: &Frame,
        threshold: u8,
        region: Option<[f32; 4]>,
    ) -> Result<Difference, String> {
        if (self.width, self.height) != (other.width, other.height) {
            return Err(format!(
                "the pictures differ in size: {}×{} and {}×{}",
                self.width, self.height, other.width, other.height
            ));
        }
        let (xs, ys) = self.span(region);
        let (mut sum, mut changed, mut n) = (0u64, 0u64, 0u64);
        for y in ys {
            for x in xs.clone() {
                let i = (y * self.width + x) as usize * 4;
                let d: [u8; 3] =
                    std::array::from_fn(|c| self.rgba[i + c].abs_diff(other.rgba[i + c]));
                sum += d.iter().map(|&v| u64::from(v)).sum::<u64>();
                changed += u64::from(d.iter().any(|&v| v > threshold));
                n += 1;
            }
        }
        let n = n.max(1);
        Ok(Difference {
            mean_delta: sum as f32 / (n * 3) as f32,
            changed: changed as f32 / n as f32,
        })
    }

    /// A picture of where this frame differs from `other` (the same size): this frame dimmed,
    /// and red where some channel differs by more than `threshold`.
    pub fn difference_image(&self, other: &Frame, threshold: u8) -> Frame {
        let rgba = self
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.rgba.as_chunks::<4>().0)
            .flat_map(|(a, b)| {
                if (0..3).any(|c| a[c].abs_diff(b[c]) > threshold) {
                    [255, 0, 0, 255]
                } else {
                    let gray = ((u16::from(a[0]) + u16::from(a[1]) + u16::from(a[2])) / 10) as u8;
                    [gray, gray, gray, 255]
                }
            })
            .collect();
        Frame {
            width: self.width,
            height: self.height,
            rgba,
        }
    }

    /// Reads a PNG (8-bit or 16-bit, gray or color, with or without alpha) as an opaque frame.
    pub fn load_png(path: &Path) -> std::io::Result<Frame> {
        let file = std::io::BufReader::new(std::fs::File::open(path)?);
        let mut decoder = png::Decoder::new(file);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(std::io::Error::other)?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| std::io::Error::other("the PNG is too large"))?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
        let px = |p: &[u8]| -> [u8; 4] {
            match info.color_type {
                png::ColorType::Rgba => [p[0], p[1], p[2], 255],
                png::ColorType::Rgb => [p[0], p[1], p[2], 255],
                png::ColorType::GrayscaleAlpha | png::ColorType::Grayscale => {
                    [p[0], p[0], p[0], 255]
                }
                png::ColorType::Indexed => [p[0], p[0], p[0], 255],
            }
        };
        let step = info.color_type.samples();
        let rgba = buf[..info.buffer_size()]
            .chunks_exact(step)
            .flat_map(px)
            .collect();
        Ok(Frame {
            width: info.width,
            height: info.height,
            rgba,
        })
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

    fn solid(w: u32, h: u32, c: [u8; 3]) -> Frame {
        Frame {
            width: w,
            height: h,
            rgba: [c[0], c[1], c[2], 255].repeat((w * h) as usize),
        }
    }

    #[test]
    fn differences_are_measured_over_the_frame_or_a_box() {
        let a = solid(4, 2, [40, 40, 40]);
        let mut b = a.clone();
        // The top-left pixel turns red.
        b.rgba[..4].copy_from_slice(&[255, 0, 0, 255]);
        let same = a.difference(&a, 10, None).unwrap();
        assert_eq!((same.mean_delta, same.changed), (0.0, 0.0));
        let d = a.difference(&b, 10, None).unwrap();
        assert_eq!(d.changed, 1.0 / 8.0);
        assert!(
            (d.mean_delta - (215.0 + 40.0 + 40.0) / 3.0 / 8.0).abs() < 1e-3,
            "{d:?}"
        );
        let corner = a.difference(&b, 10, Some([0.0, 0.0, 0.25, 0.5])).unwrap();
        assert_eq!(corner.changed, 1.0);
        let rest = a.difference(&b, 10, Some([0.5, 0.0, 0.5, 1.0])).unwrap();
        assert_eq!(rest.changed, 0.0);
        // Under the threshold is no change.
        assert_eq!(a.difference(&b, 250, None).unwrap().changed, 0.0);
        assert!(a.difference(&solid(2, 2, [0; 3]), 10, None).is_err());
        let img = a.difference_image(&b, 10);
        assert_eq!(&img.rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[4..8], &[12, 12, 12, 255]);
    }

    #[test]
    fn pngs_load_whatever_their_color_type() {
        let dir =
            std::env::temp_dir().join(format!("steamvr-test-rig-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = Frame {
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
        };
        f.save_png(&dir.join("rgba.png")).unwrap();
        assert_eq!(Frame::load_png(&dir.join("rgba.png")).unwrap(), f);
        // An RGB one, written by hand.
        let path = dir.join("rgb.png");
        {
            let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
            let mut e = png::Encoder::new(file, 2, 1);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[10, 20, 30, 40, 50, 60]).unwrap();
        }
        assert_eq!(Frame::load_png(&path).unwrap(), f);
        assert!(Frame::load_png(&dir.join("none.png")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
