//! Which point of ours is which of theirs, and which of those points are sure enough to be shown.

use crate::pairs::{Point, Spot, Thing};
use crate::picture::Picture;
use crate::pixels;
use crate::things::{self, Things};
use std::sync::atomic::AtomicBool;

/// The square that is looked at has this many pixels a side.
const SIDE: usize = 900;
/// A point is shown where the chance that it is wrong is no larger: the whole of its move, or only the part across the edge
/// it lies on.
const RISK: f32 = 0.03;
const ACROSS: f32 = 0.05;
/// The squares of which a share has to have a shown point, in parts of the thing.
const CELL: f32 = 0.06;
/// Less of a thing than this covered, and nothing is said about it.
const ENOUGH: f32 = 0.4;

/// A square of the picture: its corner and side, in parts of the width, the same in ours and in theirs.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    corner: Spot,
    side: f32,
}

impl Window {
    /// The square as it is looked at. Beyond the picture its edge goes on.
    pub fn of(&self, picture: &Picture) -> Picture {
        let by = SIDE as f32 / (self.side * picture.w as f32);
        let ends = |c: usize, all: usize| {
            let low = -self.corner[c] * picture.w as f32 * by;
            (low.round().max(0.0) as usize, ((low + all as f32 * by).round() as usize).clamp(1, SIDE))
        };
        let ((x0, x1), (y0, y1)) = (ends(0, picture.w), ends(1, picture.h));
        let (x0, y0) = (x0.min(x1 - 1), y0.min(y1 - 1));
        let from = |at: usize, c: usize| (at as f32 / by + self.corner[c] * picture.w as f32).max(0.0);
        let (w, h) = (x1 - x0, y1 - y0);
        let (cw, ch) = ((w as f32 / by).min(picture.w as f32 - from(x0, 0)), (h as f32 / by).min(picture.h as f32 - from(y0, 1)));
        let part = picture.cut(from(x0, 0), from(y0, 1), cw, ch, w, h, [0; 3]);
        let rgb = (0..SIDE * SIDE).map(|i| part.at((i % SIDE).clamp(x0, x1 - 1) - x0, (i / SIDE).clamp(y0, y1 - 1) - y0)).collect();
        Picture { w: SIDE, h: SIDE, rgb, alpha: None }
    }

    /// From a pixel of the square to one of a picture this wide, and lengths alike.
    pub fn out(&self, p: Spot, wide: f32) -> Spot {
        std::array::from_fn(|c| ((p[c] + 0.5) / SIDE as f32 * self.side + self.corner[c]) * wide)
    }

    /// Left, top, right, bottom in parts of the picture's width.
    fn parts(&self, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
        let ([l, t], [r, b]) = (self.out([l, t], 1.0), self.out([r, b], 1.0));
        [l, t, r, b]
    }

    fn long(&self, size: f32, wide: f32) -> f32 {
        size / SIDE as f32 * self.side * wide
    }
}

/// What both pictures show, with its points in pixels of theirs. `ours` is opaque and in the shape of theirs. `None` where it
/// was told to stop.
pub fn measure(theirs: &Picture, ours: &Picture, stop: &AtomicBool) -> Option<Thing> {
    let window = window(ours);
    let square = window.of(ours);
    let things = things::measure(&square, &window.of(theirs), &[], stop)?;
    let wide = theirs.w as f32;
    let (sure, covered) = kept(&things);
    let points = if covered < ENOUGH { Vec::new() } else { sure }.into_iter().map(|(i, whole)| Point {
        ours: window.out(things.at[i], wide),
        theirs: window.out(things.to[i], wide),
        risk: if whole { things.risk[i] } else { things.across[i] },
        across: (!whole).then_some(things.way[i]),
    }).collect();
    let area = window.parts(pixels::extent(&pixels::ground(&square), SIDE).map(|v| v as f32));
    Some(Thing::new(window.long(things.size, wide), area, covered, points, (wide, theirs.h as f32)))
}

/// The sure points and whether all of their move is, and the share of the thing they cover.
pub fn kept(things: &Things) -> (Vec<(usize, bool)>, f32) {
    let cell = |i: usize| things.at[i].map(|v| (v / (CELL * things.size)).floor() as i32);
    let own: Vec<usize> = (0..things.at.len()).filter(|&i| !things.bare[i]).collect();
    let all: std::collections::HashSet<[i32; 2]> = own.iter().map(|&i| cell(i)).collect();
    let sure: Vec<(usize, bool)> = own.into_iter().filter(|&i| things.risk[i] <= RISK || things.across[i] <= ACROSS).map(|i| (i, things.risk[i] <= RISK)).collect();
    let covered = sure.iter().map(|&(i, _)| cell(i)).collect::<std::collections::HashSet<_>>().len() as f32 / all.len().max(1) as f32;
    (sure, covered)
}

/// All of the picture, or, where ours has a flat ground and the thing is small on it, the part around the thing.
fn window(ours: &Picture) -> Window {
    const AROUND: f32 = 1.5;
    let (w, h) = (ours.w as f32, ours.h as f32);
    let whole = Window { corner: [0.0; 2], side: w.max(h) / w };
    let by = (SIDE as f32 / w.max(h)).min(1.0);
    let small = ours.scaled((w * by).round() as usize, (h * by).round() as usize);
    let ground = pixels::ground(&small);
    if !ground.contains(&true) {
        return whole;
    }
    let [l, t, r, b] = pixels::extent(&ground, small.w).map(|v| v as f32 / small.w as f32);
    let side = (r - l).max(b - t) * AROUND;
    if side >= whole.side || side <= 0.0 {
        return whole;
    }
    // Not beyond the picture where that can be helped.
    let corner = |low: f32, high: f32, all: f32| ((low + high - side) / 2.0).min(all - side).max(0.0);
    Window { corner: [corner(l, r, 1.0), corner(t, b, h / w)], side }
}
