//! A picture: read from a PNG, drawn on, written back.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[u8; 3]>,
}

/// No screen is larger, and a larger one is not worth the memory.
const MOST: usize = 40_000_000;

impl Picture {
    pub fn read(path: &Path) -> Result<Picture, String> {
        let why = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).map_err(|error| why(&error))?));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|error| why(&error))?;
        let (w, h) = reader.info().size();
        if w as usize * h as usize > MOST {
            return Err(why(&"too large"));
        }
        let mut data = vec![0; reader.output_buffer_size().ok_or_else(|| why(&"too large"))?];
        let frame = reader.next_frame(&mut data).map_err(|error| why(&error))?;
        let step = frame.color_type.samples();
        // What is see-through is seen on white, as a viewer shows it.
        let over = |value: u8, alpha: u8| ((value as u32 * alpha as u32 + 255 * (255 - alpha as u32)) / 255) as u8;
        let rgb = data[..frame.buffer_size()]
            .chunks_exact(step)
            .map(|p| match step {
                1 => [p[0]; 3],
                2 => [over(p[0], p[1]); 3],
                3 => [p[0], p[1], p[2]],
                _ => [over(p[0], p[3]), over(p[1], p[3]), over(p[2], p[3])],
            })
            .collect();
        Ok(Picture { w: w as usize, h: h as usize, rgb })
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let why = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        let file = BufWriter::new(File::create(path).map_err(|error| why(&error))?);
        let mut encoder = png::Encoder::new(file, self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|error| why(&error))?;
        writer.write_image_data(self.rgb.as_flattened()).map_err(|error| why(&error))
    }

    pub fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        for y in y0.max(0)..y1.min(self.h as i32) {
            for x in x0.max(0)..x1.min(self.w as i32) {
                self.rgb[y as usize * self.w + x as usize] = color;
            }
        }
    }

    /// A line down the whole picture, dashed so that what is under it stays readable.
    pub fn guide(&mut self, x: i32, color: [u8; 3]) {
        for y in (0..self.h as i32).step_by(10) {
            self.fill(x, y, x + 1, y + 6, color);
        }
    }

    pub fn frame(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        for (a, b, c, d) in [(x0 - 1, y0 - 1, x1 + 1, y0), (x0 - 1, y1, x1 + 1, y1 + 1), (x0 - 1, y0, x0, y1), (x1, y0, x1 + 1, y1)] {
            self.fill(a, b, c, d, color);
        }
    }

    /// A numbered tag, by the corner of what it names and inside the picture.
    pub fn tag(&mut self, x: i32, y: i32, number: usize, color: [u8; 3]) {
        const DIGITS: [u16; 10] = [31599, 11415, 29671, 29647, 23497, 31183, 31215, 29257, 31727, 31695];
        let text = number.to_string();
        let (wide, high) = (text.len() as i32 * 8 + 4, 14);
        let x = x.min(self.w as i32 - wide).max(0);
        let y = y.min(self.h as i32 - high).max(0);
        self.fill(x, y, x + wide, y + high, color);
        for (place, digit) in text.bytes().enumerate() {
            let bits = DIGITS[(digit - b'0') as usize];
            for cell in 0..15 {
                if bits & (1 << (14 - cell)) != 0 {
                    let (cx, cy) = (x + 3 + place as i32 * 8 + (cell % 3) * 2, y + 2 + (cell / 3) * 2);
                    self.fill(cx, cy, cx + 2, cy + 2, [255, 255, 255]);
                }
            }
        }
    }
}
