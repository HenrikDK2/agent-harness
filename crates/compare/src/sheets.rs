//! What the eye is shown. All layout and colour is here, and only here; nothing else knows how a sheet looks.

use crate::draw::width;
use crate::pairs::{distance, Of, Point, Spot, Thing};
use crate::picture::Picture;

/// A model shrinks a larger picture before looking at it.
pub const WIDE: usize = 1344;
pub const TALL: usize = 1008;
const GROUND: [u8; 3] = [24, 24, 24];
const WHITE: [u8; 3] = [240, 240, 240];
const GOOD: [u8; 3] = [120, 255, 90];
const BAD: [u8; 3] = [255, 130, 80];
/// What our transparent background is shown on: black hair and white cloth both stand out from it.
pub const BEHIND: [u8; 3] = [128, 128, 128];
/// Where a point is in theirs, where ours has it, and the way between.
pub const THEIRS_DOT: [u8; 3] = [60, 255, 80];
pub const OURS_DOT: [u8; 3] = [255, 60, 60];
const LINE_COLOUR: [u8; 3] = [255, 230, 0];
const SCALE: usize = 2;
const LINE: usize = 26;
/// What stands above the pictures takes this many lines at most.
const WORDS: usize = 6;

/// (width, height) of a `w` by `h` picture that fits in the box, not enlarged more than `most` times.
fn fit(w: usize, h: usize, wide: usize, tall: usize, most: f32) -> (usize, usize) {
    let by = (wide as f32 / w as f32).min(tall as f32 / h as f32).min(most);
    (((w as f32 * by) as usize).max(1), ((h as f32 * by) as usize).max(1))
}

/// Ours as it is shown: a transparent background filled with grey.
pub fn shown(ours: &Picture) -> Picture {
    let mut out = ours.clone();
    if let Some(alpha) = out.alpha.take() {
        for (pixel, alpha) in out.rgb.iter_mut().zip(alpha) {
            *pixel = std::array::from_fn(|c| ((pixel[c] as u32 * alpha as u32 + BEHIND[c] as u32 * (255 - alpha as u32) + 127) / 255) as u8);
        }
    }
    out
}

impl Picture {
    /// A line with round ends, smooth at its edges. A dot is one that ends where it begins.
    fn stroke(&mut self, from: Spot, to: Spot, thick: f32, colour: [u8; 3]) {
        let half = thick / 2.0;
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let long = (dx * dx + dy * dy).max(1e-6);
        let span = |c: usize, limit: usize| {
            let (low, high) = (from[c].min(to[c]) - half - 1.0, from[c].max(to[c]) + half + 1.0);
            low.max(0.0) as usize..(high.max(0.0).ceil() as usize).min(limit)
        };
        for y in span(1, self.h) {
            for x in span(0, self.w) {
                // Pixel (0, 0) has its middle at (0.5, 0.5), as the points have it.
                let (px, py) = (x as f32 + 0.5 - from[0], y as f32 + 0.5 - from[1]);
                let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
                let cover = (half + 0.5 - (px - t * dx).hypot(py - t * dy)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let pixel = &mut self.rgb[y * self.w + x];
                    *pixel = std::array::from_fn(|c| (pixel[c] as f32 + (colour[c] as f32 - pixel[c] as f32) * cover).round() as u8);
                }
            }
        }
    }

    fn disc(&mut self, at: Spot, radius: f32, colour: [u8; 3]) {
        self.stroke(at, at, 2.0 * radius, colour);
    }
}

/// A part of a picture on a panel: its corner in parts of the picture's width, and panel pixels to one width.
#[derive(Clone, Copy)]
struct Window {
    x: f32,
    y: f32,
    by: f32,
}

impl Window {
    /// The part that holds `area`, with room around it, and the size of its panel.
    fn around(area: [f32; 4], of: &Picture, wide: usize, tall: usize) -> (Window, usize, usize) {
        let whole = [1.0, of.h as f32 / of.w as f32];
        let room = (area[2] - area[0]).max(area[3] - area[1]) * 0.07;
        let low: [f32; 2] = std::array::from_fn(|c| (area[c] - room).max(0.0));
        let size: [f32; 2] = std::array::from_fn(|c| (area[c + 2] + room).min(whole[c]) - low[c]);
        let by = (wide as f32 / size[0]).min(tall as f32 / size[1]);
        (Window { x: low[0], y: low[1], by }, ((size[0] * by) as usize).max(1), ((size[1] * by) as usize).max(1))
    }

    fn on(&self, p: Spot, wide: f32) -> Spot {
        [(p[0] / wide - self.x) * self.by, (p[1] / wide - self.y) * self.by]
    }

    fn cut(&self, from: &Picture, w: usize, h: usize) -> Picture {
        let k = from.w as f32;
        from.cut(self.x * k, self.y * k, w as f32 / self.by * k, h as f32 / self.by * k, w, h, GROUND)
    }
}

/// The points that are drawn: the surest in each small square of a thing, one whose whole move is sure before one that is
/// sure only across its edge.
fn drawn(thing: &Thing) -> Vec<&Point> {
    let cell = thing.size * 0.06;
    let mut order: Vec<&Point> = thing.points.iter().collect();
    order.sort_by(|a, b| a.across.is_some().cmp(&b.across.is_some()).then(a.risk.total_cmp(&b.risk)));
    if thing.of == Of::Face {
        // Along a line, evenly.
        let mut out: Vec<&Point> = Vec::new();
        order.into_iter().for_each(|p| if out.iter().all(|q| distance(p.ours, q.ours) >= thing.size * 0.03) { out.push(p) });
        return out;
    }
    let mut taken = std::collections::HashSet::new();
    order.retain(|p| taken.insert(p.ours.map(|v| (v / cell).floor() as i32)));
    order
}

/// Theirs large, with where each point is there and in ours; beside it both as they are, untouched. Above it in words what
/// was measured and what that says. Where nothing was, both stand side by side.
pub fn view(theirs: &Picture, ours: &Picture, things: &[Thing], words: &[String]) -> Picture {
    let widest = WIDE / width("0", SCALE) - 2;
    let measured = things.iter().any(Thing::measured);
    let first = if measured { GOOD } else { BAD };
    let mut lines: Vec<(String, [u8; 3])> = words.iter().enumerate().flat_map(|(n, text)| wrapped(text, widest).into_iter().map(move |line| (line, if n == 0 { first } else { WHITE }))).collect();
    if lines.len() > WORDS {
        // All of it is in what the command says.
        lines.truncate(WORDS);
        let last = &mut lines[WORDS - 1].0;
        *last = last.chars().take(widest - 4).collect::<String>() + " ...";
    }
    let top = lines.len() * LINE + 8;
    let tall = TALL - top;
    let (small, count) = if measured { (2, 1) } else { (1, 2) };
    // All that was looked at.
    let area = things.iter().map(|t| t.area).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).unwrap_or([0.0, 0.0, 1.0, theirs.h as f32 / theirs.w as f32]);
    let (window, w, h) = Window::around(area, theirs, if measured { WIDE * 2 / 3 } else { WIDE / count - 3 }, tall);
    let (sw, sh) = (w / small, h / small);
    // A narrow picture still has its words above it.
    let long = lines.iter().map(|l| width(&l.0, SCALE)).max().unwrap_or(0) + 16;
    let mut sheet = Picture::new((w + 6 + sw).max(long).min(WIDE), top + h, GROUND);
    for (n, (line, colour)) in lines.iter().enumerate() {
        sheet.text(8, n * LINE + 8, line, SCALE, *colour);
    }
    let mut large = window.cut(theirs, w, h);
    if measured {
        let wide = theirs.w as f32;
        // As large as they were on the sheet that was agreed on: 1200 pixels high. Smaller on what is small on this one.
        let ways: Vec<(Spot, Spot, f32)> = things.iter().flat_map(|thing| {
            let size = (h.max(w) as f32).min(thing.size / wide * window.by * 1.6) / 1200.0;
            drawn(thing).into_iter().map(move |p| { let off = p.sure(); (window.on(p.ours, wide), window.on([p.ours[0] - off[0], p.ours[1] - off[1]], wide), size) })
        }).collect();
        for &(from, to, size) in &ways {
            large.stroke(from, to, 7.0 * size, [0; 3]);
        }
        for (from, to, size) in ways {
            large.stroke(from, to, 3.4 * size, LINE_COLOUR);
            large.disc(from, 7.5 * size, [0; 3]);
            large.disc(from, 5.5 * size, OURS_DOT);
            large.disc(to, 9.5 * size, [0; 3]);
            large.disc(to, 7.5 * size, THEIRS_DOT);
        }
        let clean = Window { by: window.by / small as f32, ..window };
        sheet.paste(w + 6, top, &clean.cut(theirs, sw, sh));
        sheet.paste(w + 6, top + h - sh, &clean.cut(ours, sw, sh));
    } else {
        sheet.paste(w + 6, top, &window.cut(ours, w, h));
    }
    sheet.paste(0, top, &large);
    sheet
}

fn wrapped(text: &str, fits: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("starts with one");
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > fits {
            lines.push(word.to_string());
        } else {
            *line += if line.is_empty() { "" } else { " " };
            *line += word;
        }
    }
    lines
}

/// Theirs, then each variant in the order given, large enough to see.
pub fn variants(theirs: &Picture, variants: &[(Picture, String)]) -> Picture {
    let count = variants.len() + 1;
    // As many columns as show each picture largest.
    let size = |columns: usize| {
        let rows = count.div_ceil(columns);
        fit(theirs.w, theirs.h, WIDE / columns - 6, (TALL / rows).saturating_sub(LINE + 6), 4.0)
    };
    let columns = (1..=count.min(8)).max_by_key(|&c| size(c).0).unwrap_or(1);
    let (w, h) = size(columns);
    let mut sheet = Picture::new((columns * (w + 6)).min(WIDE), count.div_ceil(columns) * (h + LINE + 6), GROUND);
    for n in 0..count {
        let (x, y) = ((n % columns) * (w + 6), (n / columns) * (h + LINE + 6));
        let (picture, label) = if n == 0 { (theirs, "THEIRS") } else { (&variants[n - 1].0, variants[n - 1].1.as_str()) };
        let mut head = Picture::new(w, LINE, GROUND);
        head.text(4, 6, label, SCALE, WHITE);
        sheet.paste(x, y, &head);
        sheet.paste(x, y + LINE, &picture.scaled(w, h));
    }
    sheet
}
