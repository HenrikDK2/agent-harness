//! What the eye is shown. All layout and colour is here, and only here; nothing else knows how a sheet looks.

use crate::draw::width;
use crate::pairs::{Analysis, Place, Spot};
use crate::picture::Picture;

/// A model shrinks a larger picture before looking at it.
pub const WIDE: usize = 1344;
pub const TALL: usize = 896;
const GROUND: [u8; 3] = [24, 24, 26];
const WHITE: [u8; 3] = [240, 240, 240];
const FAINT: [u8; 3] = [120, 120, 125];
/// What our transparent background is shown on: black hair and white cloth both stand out from it.
pub const BEHIND: [u8; 3] = [128, 128, 128];
/// Where a point is in theirs, where ours has it, and the line from the one to the other.
pub const THEIRS_DOT: [u8; 3] = [0, 255, 60];
pub const OURS_DOT: [u8; 3] = [255, 30, 30];
const LINE_COLOUR: [u8; 3] = [255, 235, 0];
const SCALE: usize = 2;
const LINE: usize = 26;
/// Places on one sheet, a row each.
pub const ROWS: usize = 3;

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
    fn disc(&mut self, at: Spot, radius: f32, colour: [u8; 3]) {
        let reach = radius.ceil() as isize;
        let (cx, cy) = (at[0].round() as isize, at[1].round() as isize);
        for y in (cy - reach).max(0)..=(cy + reach).min(self.h as isize - 1) {
            for x in (cx - reach).max(0)..=(cx + reach).min(self.w as isize - 1) {
                if (x as f32 - at[0]).hypot(y as f32 - at[1]) <= radius {
                    self.rgb[y as usize * self.w + x as usize] = colour;
                }
            }
        }
    }

    fn stroke(&mut self, from: Spot, to: Spot, thick: f32, colour: [u8; 3]) {
        let steps = (from[0] - to[0]).hypot(from[1] - to[1]).ceil().max(1.0) as usize;
        for n in 0..=steps {
            let t = n as f32 / steps as f32;
            self.disc([from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t], thick / 2.0, colour);
        }
    }
}

/// A part of their picture on a panel: `x`, `y` its corner and `by` panel pixels to one of theirs.
#[derive(Clone, Copy)]
struct Window {
    x: f32,
    y: f32,
    by: f32,
}

impl Window {
    fn on(&self, p: Spot) -> Spot {
        [(p[0] - self.x) * self.by, (p[1] - self.y) * self.by]
    }

    fn cut(&self, from: &Picture, theirs_w: f32, w: usize, h: usize) -> Picture {
        let scale = from.w as f32 / theirs_w;
        from.cut(self.x * scale, self.y * scale, w as f32 / self.by * scale, h as f32 / self.by * scale, w, h, GROUND)
    }
}

/// How many times moves are drawn, so that a small one is seen: the middle one about 18 pixels long, at most 5 times.
fn lengthened(analysis: &Analysis, members: &[usize], by: f32) -> u32 {
    let mut lengths: Vec<f32> = members.iter().map(|&i| analysis.points[i].off[0].hypot(analysis.points[i].off[1]) * by).collect();
    lengths.sort_by(f32::total_cmp);
    let middle = lengths.get(lengths.len() / 2).copied().unwrap_or(0.0);
    (18.0 / middle.max(1.0)).round().clamp(1.0, 5.0) as u32
}

/// Theirs with the areas of no sure point dimmed and named, and on it every shown point with its line.
fn marked(panel: &mut Picture, analysis: &Analysis, window: Window, times: u32) {
    let (mut blind, mut sum) = (0usize, [0f32; 2]);
    for y in 0..panel.h {
        for x in 0..panel.w {
            if analysis.blind(window.x + (x as f32 + 0.5) / window.by, window.y + (y as f32 + 0.5) / window.by) {
                let pixel = &mut panel.rgb[y * panel.w + x];
                let stripe = (x + y) % 12 < 2;
                *pixel = std::array::from_fn(|c| if stripe { 110 } else { pixel[c] / 2 });
                blind += 1;
                sum[0] += x as f32;
                sum[1] += y as f32;
            }
        }
    }
    let (w, h) = (panel.w as f32 + 20.0, panel.h as f32 + 20.0);
    let inside = |p: Spot| p[0] > -20.0 && p[1] > -20.0 && p[0] < w && p[1] < h;
    for point in analysis.points.iter().filter(|p| p.shown) {
        let from = window.on(point.theirs);
        if !inside(from) {
            continue;
        }
        let to = [from[0] + point.off[0] * window.by * times as f32, from[1] + point.off[1] * window.by * times as f32];
        panel.stroke(from, to, 4.0, [0; 3]);
        panel.disc(from, 6.0, [0; 3]);
        panel.stroke(from, to, 2.0, LINE_COLOUR);
        panel.disc(from, 4.8, THEIRS_DOT);
        panel.disc(to, 3.2, OURS_DOT);
    }
    if blind * 8 > panel.w * panel.h {
        // In the middle of what is dimmed, or in its corner where that middle is not dimmed.
        let middle = [sum[0] / blind as f32, sum[1] / blind as f32];
        let free = |p: Spot| analysis.blind(window.x + p[0] / window.by, window.y + p[1] / window.by);
        let corners = [[70.0, 12.0], [panel.w as f32 - 70.0, 12.0], [70.0, panel.h as f32 - 12.0], [panel.w as f32 - 70.0, panel.h as f32 - 12.0]];
        if let Some(at) = [middle].into_iter().chain(corners).find(|&p| free(p)) {
            let text = "not measured";
            panel.badge((at[0] as usize).saturating_sub(width(text, SCALE) / 2), (at[1] as usize).saturating_sub(9), text, SCALE, WHITE, GROUND);
        }
    }
}

fn legend(sheet: &mut Picture) {
    sheet.disc([14.0, 13.0], 7.0, THEIRS_DOT);
    sheet.text(26, 6, "where it is in theirs", SCALE, WHITE);
    sheet.disc([302.0, 13.0], 6.0, OURS_DOT);
    sheet.text(314, 6, "where ours has it", SCALE, WHITE);
    sheet.stroke([538.0, 13.0], [566.0, 13.0], 3.0, LINE_COLOUR);
    sheet.text(574, 6, "from theirs to ours", SCALE, WHITE);
    sheet.fill(824, 5, 22, 17, [70, 70, 72]);
    sheet.text(852, 6, "dimmed: not measured", SCALE, WHITE);
}

/// A view as the sheets see it.
pub struct Shown<'a> {
    /// The view's number, as the caller counts them from 1.
    pub number: usize,
    pub theirs: &'a Picture,
    pub ours: &'a Picture,
    pub analysis: &'a Analysis,
}

/// The worst places over all views, numbered, a row each: theirs with the points, theirs clean, ours clean.
pub fn look(views: &[Shown], places: &[(usize, usize, &Place)]) -> Picture {
    const GAP: usize = 6;
    let panel_w = (WIDE - 2 * GAP) / 3;
    let top = 2 * LINE;
    let rows = places.len().max(1);
    // With fewer places than rows each gets more room, not more than a square.
    let panel_h = ((TALL - top) / rows - LINE - GAP).min(panel_w);
    let mut sheet = Picture::new(WIDE, top + rows * (LINE + panel_h + GAP), GROUND);
    legend(&mut sheet);
    for (column, title) in ["THEIRS with points", "THEIRS", "OURS"].iter().enumerate() {
        sheet.text(column * (panel_w + GAP) + 4, LINE + 8, title, SCALE, FAINT);
    }
    for (row, &(number, view, place)) in places.iter().enumerate() {
        let shown = &views[view];
        let analysis = shown.analysis;
        let y = top + row * (LINE + panel_h + GAP);
        let [l, t, r, b] = place.area;
        let aspect = panel_w as f32 / panel_h as f32;
        // Room around it to know where one is.
        let tall = ((b - t) * 1.5).max((r - l) * 1.35 / aspect).max(analysis.h * 0.16).min(analysis.h.max(analysis.w / aspect));
        let wide = tall * aspect;
        let held = |middle: f32, size: f32, limit: f32| if size >= limit { (limit - size) / 2.0 } else { (middle - size / 2.0).clamp(0.0, limit - size) };
        let window = Window { x: held((l + r) / 2.0, wide, analysis.w), y: held((t + b) / 2.0, tall, analysis.h), by: panel_h as f32 / tall };
        let times = lengthened(analysis, &place.members, window.by);
        let drawn = if times > 1 { format!("   [moves drawn {times}x]") } else { String::new() };
        sheet.fill(0, y, WIDE, LINE - 2, [52, 52, 58]);
        sheet.text(6, y + 5, &format!("{number}  view {}  {}: {}{drawn}", shown.number, place.name, place.what), SCALE, WHITE);
        let theirs = window.cut(shown.theirs, analysis.w, panel_w, panel_h);
        let ours = window.cut(shown.ours, analysis.w, panel_w, panel_h);
        let mut points = theirs.clone();
        marked(&mut points, analysis, window, times);
        for (column, panel) in [points, theirs, ours].iter().enumerate() {
            sheet.paste(column * (panel_w + GAP), y + LINE, panel);
        }
    }
    sheet
}

/// All of a view: theirs with every shown point, the unmeasured areas, and the numbers of its places.
pub fn points(shown: &Shown, numbers: &[(usize, &Place)]) -> Picture {
    let analysis = shown.analysis;
    let (w, h) = fit(shown.theirs.w, shown.theirs.h, WIDE, TALL - 2 * LINE, 4.0);
    let window = Window { x: 0.0, y: 0.0, by: w as f32 / analysis.w };
    let all: Vec<usize> = analysis.places.iter().flat_map(|p| p.members.iter().copied()).collect();
    let times = lengthened(analysis, &all, window.by);
    let mut picture = shown.theirs.scaled(w, h);
    marked(&mut picture, analysis, window, times);
    for &(number, place) in numbers {
        let [l, t, r, b] = place.area;
        let right = window.on([r, 0.0])[0] as usize + 10;
        let x = if right + 24 < w { right } else { (window.on([l, 0.0])[0] as usize).saturating_sub(34) };
        picture.badge(x, (window.on([0.0, (t + b) / 2.0])[1] as usize).saturating_sub(10), &number.to_string(), 3, GROUND, LINE_COLOUR);
    }
    let mut sheet = Picture::new(w.max(1100).min(WIDE), h + 2 * LINE, GROUND);
    legend(&mut sheet);
    let drawn = if times > 1 { format!("moves drawn {times}x their length") } else { "moves drawn as long as they are".into() };
    let left = if analysis.camera.is_some() { "; what is left after the camera error" } else { "" };
    sheet.text(4, LINE + 8, &format!("{drawn}; numbers as in look.png{left}"), SCALE, FAINT);
    sheet.paste((sheet.w - w) / 2, 2 * LINE, &picture);
    sheet
}

/// Theirs and ours, untouched and at one size, with the same faint height marks between and beside them.
pub fn beside(theirs: &Picture, ours: &Picture) -> Picture {
    const SIDE: usize = 44;
    let (w, h) = fit(theirs.w, theirs.h, (WIDE - 3 * SIDE) / 2, TALL - LINE, 4.0);
    let mut sheet = Picture::new(2 * w + 3 * SIDE, h + LINE, GROUND);
    sheet.text(SIDE, 6, "THEIRS", SCALE, WHITE);
    sheet.text(2 * SIDE + w, 6, "OURS", SCALE, WHITE);
    sheet.paste(SIDE, LINE, &theirs.scaled(w, h));
    sheet.paste(2 * SIDE + w, LINE, &ours.scaled(w, h));
    for tenth in 1..10 {
        let y = LINE + h * tenth / 10;
        for x in [0, SIDE + w, 2 * SIDE + 2 * w] {
            sheet.fill(x + 3, y, SIDE - 6, 1, FAINT);
            sheet.text(x + (SIDE - width("00", SCALE)) / 2, y.saturating_sub(17), &format!("{}", tenth * 10), SCALE, FAINT);
        }
    }
    sheet
}

/// An exact half of each, with nothing drawn on it.
pub fn overlay(theirs: &Picture, ours: &Picture) -> Picture {
    let (w, h) = fit(theirs.w, theirs.h, WIDE, TALL, 3.0);
    let mut out = theirs.scaled(w, h);
    for (pixel, ours) in out.rgb.iter_mut().zip(ours.scaled(w, h).rgb) {
        *pixel = std::array::from_fn(|c| ((pixel[c] as u16 + ours[c] as u16 + 1) / 2) as u8);
    }
    out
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
