//! Pictures: read (PNG, JPEG, WebP), written (PNG), and scaled.

use std::io::Cursor;
use std::path::Path;

/// RGB, row by row. `alpha` only where the file has it.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[u8; 3]>,
    pub alpha: Option<Vec<u8>>,
}

/// The longest side read: a larger file is a mistake, and would take all memory.
const LARGEST: usize = 12_000;

impl Picture {
    pub fn new(w: usize, h: usize, colour: [u8; 3]) -> Picture {
        Picture { w, h, rgb: vec![colour; w * h], alpha: None }
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        self.rgb[y * self.w + x]
    }

    /// The bytes of a file, told apart by how they begin and not by the name.
    pub fn read(bytes: &[u8]) -> Result<Picture, String> {
        let picture = if bytes.starts_with(b"\x89PNG") {
            png(bytes)
        } else if bytes.starts_with(&[0xff, 0xd8]) {
            jpeg(bytes)
        } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            webp(bytes)
        } else {
            return Err("not a PNG, JPEG or WebP picture".into());
        }?;
        if picture.w < 16 || picture.h < 16 {
            return Err(format!("too small to compare ({}x{})", picture.w, picture.h));
        }
        Ok(picture)
    }

    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        let mut out = Vec::with_capacity(self.w * self.h);
        let mut encoder = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
        writer.write_image_data(self.rgb.as_flattened()).map_err(std::io::Error::other)?;
        writer.finish().map_err(std::io::Error::other)?;
        // Whole or not at all: another agent may read the same name.
        let part = path.with_extension(format!("part{}", std::process::id()));
        std::fs::write(&part, out)?;
        std::fs::rename(&part, path)
    }

    /// At another size: by area when smaller, by a cubic when larger.
    pub fn scaled(&self, w: usize, h: usize) -> Picture {
        self.cut(0.0, 0.0, self.w as f32, self.h as f32, w, h, [0; 3])
    }

    /// The part from (x, y) that is `cw` by `ch`, at the size `w` by `h`. What lies outside is `outside`.
    #[allow(clippy::too_many_arguments)]
    pub fn cut(&self, x: f32, y: f32, cw: f32, ch: f32, w: usize, h: usize, outside: [u8; 3]) -> Picture {
        if x == 0.0 && y == 0.0 && cw == self.w as f32 && ch == self.h as f32 && w == self.w && h == self.h {
            return self.clone();
        }
        let across = Weights::new(x, cw, self.w, w);
        let down = Weights::new(y, ch, self.h, h);
        // Rows first, only those that are used.
        let (top, bottom) = down.used();
        let mut rows = vec![[0f32; 3]; w * (bottom - top)];
        for row in top..bottom {
            let source = &self.rgb[row * self.w..(row + 1) * self.w];
            for (column, (first, weights)) in across.each.iter().enumerate() {
                let mut sum = [0f32; 3];
                for (step, weight) in weights.iter().enumerate() {
                    let p = source[first + step];
                    for c in 0..3 {
                        sum[c] += p[c] as f32 * weight;
                    }
                }
                rows[(row - top) * w + column] = sum;
            }
        }
        let mut out = Picture::new(w, h, outside);
        for (line, (first, weights)) in down.each.iter().enumerate() {
            if !down.inside[line] {
                continue;
            }
            for column in 0..w {
                if !across.inside[column] {
                    continue;
                }
                let mut sum = [0f32; 3];
                for (step, weight) in weights.iter().enumerate() {
                    let p = rows[(first + step - top) * w + column];
                    for c in 0..3 {
                        sum[c] += p[c] * weight;
                    }
                }
                out.rgb[line * w + column] = sum.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8);
            }
        }
        out
    }
}

/// For each output place: the first input it takes from, and the share of each from there on.
struct Weights {
    each: Vec<(usize, Vec<f32>)>,
    inside: Vec<bool>,
}

impl Weights {
    fn new(from: f32, length: f32, limit: usize, count: usize) -> Weights {
        let step = length / count as f32;
        let mut each = Vec::with_capacity(count);
        let mut inside = Vec::with_capacity(count);
        for i in 0..count {
            let centre = from + (i as f32 + 0.5) * step;
            inside.push(centre >= 0.0 && centre <= limit as f32);
            let mut parts: Vec<(isize, f32)> = Vec::new();
            if step > 1.0 {
                let (low, high) = (from + i as f32 * step, from + (i as f32 + 1.0) * step);
                let mut k = low.floor();
                while k < high {
                    let share = (k + 1.0).min(high) - k.max(low);
                    parts.push((k as isize, share / step));
                    k += 1.0;
                }
            } else {
                let at = centre - 0.5;
                let base = at.floor();
                let t = at - base;
                for k in -1..=2isize {
                    let d = (k as f32 - t).abs();
                    let weight = if d < 1.0 { (1.5 * d - 2.5) * d * d + 1.0 } else { ((-0.5 * d + 2.5) * d - 4.0) * d + 2.0 };
                    parts.push((base as isize + k, weight));
                }
            }
            let held = |k: isize| k.clamp(0, limit as isize - 1) as usize;
            let first = held(parts[0].0);
            let mut weights = vec![0.0; held(parts[parts.len() - 1].0) - first + 1];
            for (k, weight) in parts {
                weights[held(k) - first] += weight;
            }
            each.push((first, weights));
        }
        Weights { each, inside }
    }

    fn used(&self) -> (usize, usize) {
        let top = self.each.iter().map(|(first, _)| *first).min().unwrap_or(0);
        let bottom = self.each.iter().map(|(first, weights)| first + weights.len()).max().unwrap_or(0);
        (top, bottom)
    }
}

fn whole(w: u32, h: u32) -> Result<(usize, usize), String> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || w > LARGEST || h > LARGEST {
        return Err(format!("{w}x{h} is not a size to compare"));
    }
    Ok((w, h))
}

/// From 1 to 4 channels a pixel: grey, grey and alpha, RGB, RGBA.
fn from_channels(w: usize, h: usize, channels: usize, data: &[u8]) -> Result<Picture, String> {
    if data.len() < w * h * channels {
        return Err("the picture is cut short".into());
    }
    let pixels = data.chunks_exact(channels).take(w * h);
    let rgb = pixels.clone().map(|p| if channels < 3 { [p[0]; 3] } else { [p[0], p[1], p[2]] }).collect();
    let alpha = (channels % 2 == 0).then(|| pixels.map(|p| p[channels - 1]).collect());
    Ok(Picture { w, h, rgb, alpha })
}

fn png(bytes: &[u8]) -> Result<Picture, String> {
    let broken = |e: png::DecodingError| format!("a PNG that cannot be read: {e}");
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let (w, h) = whole(reader.info().width, reader.info().height)?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("a PNG too large to read")?];
    let info = reader.next_frame(&mut data).map_err(broken)?;
    from_channels(w, h, info.color_type.samples(), &data)
}

fn jpeg(bytes: &[u8]) -> Result<Picture, String> {
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB).set_max_width(LARGEST).set_max_height(LARGEST);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let data = decoder.decode().map_err(|e| format!("a JPEG that cannot be read: {e}"))?;
    let (w, h) = decoder.dimensions().ok_or("a JPEG without a size")?;
    let picture = from_channels(w, h, 3, &data)?;
    Ok(turned(picture, decoder.exif().map_or(1, |exif| orientation(exif))))
}

fn webp(bytes: &[u8]) -> Result<Picture, String> {
    let broken = |e: image_webp::DecodingError| format!("a WebP that cannot be read: {e}");
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(broken)?;
    let (w, h) = decoder.dimensions();
    let (w, h) = whole(w, h)?;
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let mut data = vec![0; decoder.output_buffer_size().ok_or("a WebP too large to read")?];
    decoder.read_image(&mut data).map_err(broken)?;
    from_channels(w, h, channels, &data)
}

/// The "which way up" note of a camera, out of its EXIF block: 1 where it says nothing.
fn orientation(exif: &[u8]) -> u16 {
    let little = exif.starts_with(b"II");
    let short = |at: usize| exif.get(at..at + 2).map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let long = |at: usize| Some(if little { (short(at + 2)? as usize) << 16 | short(at)? as usize } else { (short(at)? as usize) << 16 | short(at + 2)? as usize });
    let find = || {
        let start = long(4)?;
        (0..short(start)? as usize).map(|i| start + 2 + 12 * i).find(|&entry| short(entry) == Some(0x0112)).and_then(|entry| short(entry + 8))
    };
    find().unwrap_or(1)
}

fn turned(picture: Picture, orientation: u16) -> Picture {
    let (w, h) = (picture.w, picture.h);
    let (nw, nh) = if orientation >= 5 { (h, w) } else { (w, h) };
    if !(2..=8).contains(&orientation) {
        return picture;
    }
    let mut rgb = Vec::with_capacity(w * h);
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            rgb.push(picture.at(sx, sy));
        }
    }
    Picture { w: nw, h: nh, rgb, alpha: None }
}
