//! What the eye is shown. All layout and colour is here, and only here; nothing else knows how a sheet looks.

use crate::draw::width;
use crate::pairs::{distance, Analysis, Place, Spot};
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
const ROWS: usize = 3;

/// The most places the sheet holds: up to three in rows, more in two columns.
pub const PLACES: usize = 2 * ROWS;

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

/// Theirs with the points on it, each move as long as it is: small dots, so that what they mark is seen, and where they
/// crowd only the surest of them. What no shown point is near fades to grey.
fn marked(panel: &mut Picture, analysis: &Analysis, window: Window) {
    for y in 0..panel.h {
        for x in 0..panel.w {
            let blind = analysis.blind(window.x + (x as f32 + 0.5) / window.by, window.y + (y as f32 + 0.5) / window.by);
            if blind > 0.0 {
                let pixel = &mut panel.rgb[y * panel.w + x];
                let grey = 20.0 + (pixel[0] as f32 * 0.3 + pixel[1] as f32 * 0.59 + pixel[2] as f32 * 0.11) * 0.72;
                *pixel = pixel.map(|v| (v as f32 + (grey - v as f32) * blind) as u8);
            }
        }
    }
    // The points of a place are drawn as its text says, not each by itself.
    let said: std::collections::BTreeMap<usize, Spot> = analysis.places.iter().flat_map(|p| analysis.said(p)).collect();
    let mut order: Vec<usize> = (0..analysis.points.len()).filter(|&i| analysis.points[i].shown).collect();
    order.sort_by(|a, b| said.contains_key(b).cmp(&said.contains_key(a)).then(analysis.points[*b].sure.total_cmp(&analysis.points[*a].sure)).then(a.cmp(b)));
    let mut drawn: Vec<(Spot, Spot)> = Vec::new();
    for i in order {
        let from = window.on(analysis.points[i].theirs);
        if from[0] < 0.0 || from[1] < 0.0 || from[0] >= panel.w as f32 || from[1] >= panel.h as f32 {
            continue;
        }
        // Those that sit right say less, so fewer of them do.
        let room = if said.contains_key(&i) { 20.0 } else { 34.0 };
        if drawn.iter().all(|d| distance(d.0, from) >= room) {
            let off = said.get(&i).copied().unwrap_or(analysis.points[i].off);
            drawn.push((from, [from[0] + off[0] * window.by, from[1] + off[1] * window.by]));
        }
    }
    for &(from, to) in &drawn {
        panel.stroke(from, to, 3.2, [0; 3]);
        panel.disc(from, 3.9, [0; 3]);
        panel.disc(to, 3.0, [0; 3]);
    }
    for (from, to) in drawn {
        panel.stroke(from, to, 1.4, LINE_COLOUR);
        panel.disc(from, 2.9, THEIRS_DOT);
        panel.disc(to, 2.0, OURS_DOT);
    }
}

fn legend(sheet: &mut Picture) {
    sheet.disc([14.0, 13.0], 5.0, THEIRS_DOT);
    sheet.text(26, 6, "where it is in theirs", SCALE, WHITE);
    sheet.disc([302.0, 13.0], 4.0, OURS_DOT);
    sheet.text(314, 6, "where ours has it", SCALE, WHITE);
    sheet.stroke([538.0, 13.0], [566.0, 13.0], 3.0, LINE_COLOUR);
    sheet.text(574, 6, "from theirs to ours", SCALE, WHITE);
    sheet.fill(824, 5, 22, 17, [84, 84, 84]);
    sheet.text(852, 6, "grey: not measured", SCALE, WHITE);
}

/// A view as the sheets see it.
pub struct Shown<'a> {
    /// The view's number, as the caller counts them from 1.
    pub number: usize,
    pub theirs: &'a Picture,
    pub ours: &'a Picture,
    pub analysis: &'a Analysis,
}

/// The worst places over all views, numbered: theirs with the points, theirs clean, ours clean. Where they are more than
/// the rows, two stand side by side, without the clean one of theirs.
pub fn look(views: &[Shown], places: &[(usize, usize, &Place)]) -> Picture {
    const GAP: usize = 6;
    let columns = if places.len() > ROWS { 2 } else { 1 };
    let panels: &[&str] = if columns == 1 { &["THEIRS with points", "THEIRS", "OURS"] } else { &["THEIRS with points", "OURS"] };
    let panel_w = (WIDE + GAP) / (columns * panels.len()) - GAP;
    let top = 2 * LINE;
    let rows = places.len().div_ceil(columns).max(1);
    let captions: Vec<Vec<String>> = places.iter().map(|&(number, view, place)| wrapped(&said(number, views[view].number, views.len(), place), (panels.len() * (panel_w + GAP) - GAP - 12) / width("0", SCALE))).collect();
    let head = LINE + 18 * (captions.iter().map(Vec::len).max().unwrap_or(1) - 1);
    // With fewer places than rows each gets more room, not more than a square.
    let panel_h = ((TALL - top) / rows - head - GAP).min(panel_w);
    let mut sheet = Picture::new(WIDE, top + rows * (head + panel_h + GAP), GROUND);
    legend(&mut sheet);
    for n in 0..columns * panels.len() {
        sheet.text(n * (panel_w + GAP) + 4, LINE + 8, panels[n % panels.len()], SCALE, FAINT);
    }
    for (n, (&(_, view, place), caption)) in places.iter().zip(&captions).enumerate() {
        let shown = &views[view];
        let analysis = shown.analysis;
        let (x, y) = (n % columns * panels.len() * (panel_w + GAP), top + n / columns * (head + panel_h + GAP));
        let [l, t, r, b] = place.area;
        let aspect = panel_w as f32 / panel_h as f32;
        // Room around it to know where one is.
        let tall = ((b - t) * 1.5).max((r - l) * 1.35 / aspect).max(analysis.h * 0.16).min(analysis.h.max(analysis.w / aspect));
        let wide = tall * aspect;
        let held = |middle: f32, size: f32, limit: f32| if size >= limit { (limit - size) / 2.0 } else { (middle - size / 2.0).clamp(0.0, limit - size) };
        let window = Window { x: held((l + r) / 2.0, wide, analysis.w), y: held((t + b) / 2.0, tall, analysis.h), by: panel_h as f32 / tall };
        sheet.fill(x, y, panels.len() * (panel_w + GAP) - GAP, head - 2, [52, 52, 58]);
        for (n, line) in caption.iter().enumerate() {
            sheet.text(x + 6, y + 5 + 18 * n, line, SCALE, WHITE);
        }
        let theirs = window.cut(shown.theirs, analysis.w, panel_w, panel_h);
        let mut points = theirs.clone();
        marked(&mut points, analysis, window);
        sheet.paste(x, y + head, &points);
        if columns == 1 {
            sheet.paste(x + panel_w + GAP, y + head, &theirs);
        }
        sheet.paste(x + (panels.len() - 1) * (panel_w + GAP), y + head, &window.cut(shown.ours, analysis.w, panel_w, panel_h));
    }
    sheet
}

/// The text in lines of at most `fits` signs, broken between words.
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

/// "2: 22 % narrower", with its view where there are several.
pub fn said(number: usize, view: usize, views: usize, place: &Place) -> String {
    let view = if views > 1 { format!("view {view}, ") } else { String::new() };
    format!("{number}: {view}{}", place.what)
}

/// All of a view: theirs with the shown points. The numbers of its places stand beside the picture, never on it: a thin
/// line leads from each to the corner of its place.
pub fn points(shown: &Shown, numbers: &[(usize, &Place)]) -> Picture {
    const SIDE: usize = 40;
    let analysis = shown.analysis;
    let (w, h) = fit(shown.theirs.w, shown.theirs.h, WIDE - 2 * SIDE, TALL - 2 * LINE, 4.0);
    let window = Window { x: 0.0, y: 0.0, by: w as f32 / analysis.w };
    let mut picture = shown.theirs.scaled(w, h);
    marked(&mut picture, analysis, window);
    let mut sheet = Picture::new((w + 2 * SIDE).max(1100), h + 2 * LINE, GROUND);
    legend(&mut sheet);
    let left = if analysis.camera.is_some() { ", what is left after the camera error" } else { "" };
    sheet.text(4, LINE + 8, &format!("moves as long as they are{left}; numbers as in look.png"), SCALE, FAINT);
    let (x, y) = ((sheet.w - w) / 2, 2 * LINE);
    sheet.paste(x, y, &picture);
    let mut taken: Vec<(bool, usize)> = Vec::new();
    for &(number, place) in numbers {
        let [l, t, r, b] = place.area;
        let to_left = l + r < analysis.w;
        let mut at = (window.on([l, (t + b) / 2.0])[1] as usize + y).saturating_sub(11);
        while let Some(&(_, other)) = taken.iter().find(|&&(side, other)| side == to_left && at.abs_diff(other) < 26) {
            at = other + 26;
        }
        let at = at.min(sheet.h - 23);
        taken.push((to_left, at));
        let from = [if to_left { x as f32 - 2.0 } else { (x + w) as f32 + 2.0 }, at as f32 + 11.0];
        let spots = place.members.iter().map(|&i| window.on(analysis.points[i].theirs)).map(|p| [p[0] + x as f32, p[1] + y as f32]);
        // Shortest where it can be level: a line up or down crosses more.
        if let Some(to) = spots.min_by(|a, b| { let far = |p: &Spot| (p[0] - from[0]).abs() + 2.0 * (p[1] - from[1]).abs(); far(a).total_cmp(&far(b)) }) {
            let long = distance(from, to).max(1.0);
            let short = |c: usize| to[c] - (to[c] - from[c]) / long * 6.0;
            sheet.stroke(from, [short(0), short(1)], 0.7, LINE_COLOUR);
        }
        sheet.badge(if to_left { x - 30 } else { x + w + 8 }, at, &number.to_string(), 3, GROUND, LINE_COLOUR);
    }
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
