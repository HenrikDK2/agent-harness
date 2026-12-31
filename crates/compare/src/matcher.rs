//! Which point of ours is which of theirs, and which of those points are sure enough to be shown.

use crate::heads::{self, Finder, Frame, Halt, Heads};
use crate::pairs::{Of, Point, Spot, Thing};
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
/// The same for a point on a line of a face.
const FACE_RISK: f32 = 0.05;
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

    pub fn long(&self, size: f32, wide: f32) -> f32 {
        size / SIDE as f32 * self.side * wide
    }
}

/// What is to be said of a face besides its points.
#[derive(Clone, PartialEq, Debug)]
pub enum Note {
    /// Theirs shows one, and ours none at that place.
    TheirsOnly,
    /// Too small for the detector.
    Small,
    /// It was not looked whether there is one, and why.
    Unknown(String),
}

/// All that was measured of a pair.
#[derive(Default)]
pub struct Found {
    pub things: Vec<Thing>,
    pub note: Option<Note>,
}

/// Less than this share of ours lies outside the face: then that is not looked at.
const REST: f32 = 0.08;

/// What both pictures show, with its points in pixels of theirs. `ours` is opaque and in the shape of theirs. `finder`: what
/// finds a face, or why there is nothing to find it with. `None` where it was told to stop before anything was measured, and
/// whether there was time for all.
pub fn measure(theirs: &Picture, ours: &Picture, finder: Result<&Finder, String>, stop: &AtomicBool) -> (Option<Found>, bool) {
    let mut found = Found::default();
    let view = (theirs.w as f32, theirs.h as f32);
    // Left, top, right, bottom of the face in parts of the width: no other points are taken there.
    let mut face = None;
    match finder.map(|finder| head(finder, theirs, ours, stop)) {
        Err(why) | Ok(Err(Halt::Failed(why))) => found.note = Some(Note::Unknown(why)),
        Ok(Err(Halt::Stopped)) => return (None, false),
        Ok(Ok(Head::None)) => {}
        Ok(Ok(Head::Small)) => found.note = Some(Note::Small),
        Ok(Ok(Head::Theirs(at))) => {
            found.note = Some(Note::TheirsOnly);
            let half = at.side / 2.0;
            face = Some([at.middle[0] - half, at.middle[1] - half, at.middle[0] + half, at.middle[1] + half]);
        }
        Ok(Ok(Head::Both(on, head))) => {
            face = Some(on.parts(head.face));
            found.things.push(of_head(&head, on, theirs).told(view));
        }
    }
    let window = window(ours);
    let square = window.of(ours);
    let ground = pixels::ground(&square);
    let outside = |p: Spot| face.is_none_or(|[l, t, r, b]| { let p = window.out(p, 1.0); p[0] < l || p[0] > r || p[1] < t || p[1] > b });
    if !found.things.is_empty() {
        let (mut all, mut out) = (0, 0);
        for i in (0..SIDE * SIDE).filter(|&i| !ground[i]) {
            all += 1;
            out += outside([(i % SIDE) as f32, (i / SIDE) as f32]) as usize;
        }
        if (out as f32) < REST * all as f32 {
            return (Some(found), true);
        }
    }
    let wide = view.0;
    let of = if found.things.is_empty() { Of::All } else { Of::Rest };
    let area = window.parts(pixels::extent(&ground, SIDE).map(|v| v as f32));
    let Some(things) = things::measure(&square, &window.of(theirs), &[], stop) else {
        let some = !found.things.is_empty();
        found.things.push(Thing { of, size: view.0.max(view.1), area, late: true, ..Thing::default() });
        return (some.then_some(found), false);
    };
    let kept = kept(&things, outside);
    let points = if kept.covered < ENOUGH { Vec::new() } else { kept.points }.into_iter().map(|(i, whole)| Point {
        ours: window.out(things.at[i], wide),
        theirs: window.out(things.to[i], wide),
        risk: if whole { things.risk[i] } else { things.across[i] },
        across: (!whole).then_some(things.way[i]),
        part: None,
    }).collect();
    found.things.push(Thing { of, size: window.long(things.size, wide), area, sure: kept.sure, points, ..Thing::default() }.told(view));
    (Some(found), true)
}

pub struct Kept {
    /// The sure points and whether all of their move is.
    pub points: Vec<(usize, bool)>,
    /// The share of the squares of the thing that have one.
    pub covered: f32,
    /// The share of the places that lie evenly over the thing which are sure, and of those that are so only across an edge.
    pub sure: [f32; 2],
}

/// What is sure of the thing where it is `within`.
pub fn kept(things: &Things, within: impl Fn(Spot) -> bool) -> Kept {
    let cell = |i: usize| things.at[i].map(|v| (v / (CELL * things.size)).floor() as i32);
    let own: Vec<usize> = (0..things.at.len()).filter(|&i| !things.bare[i] && within(things.at[i])).collect();
    let share = |count: usize, all: usize| count as f32 / all.max(1) as f32;
    let even = own.iter().filter(|&&i| i < things.even).count();
    let all: std::collections::HashSet<[i32; 2]> = own.iter().map(|&i| cell(i)).collect();
    let points: Vec<(usize, bool)> = own.into_iter().filter(|&i| things.risk[i] <= RISK || things.across[i] <= ACROSS).map(|i| (i, things.risk[i] <= RISK)).collect();
    let covered = share(points.iter().map(|&(i, _)| cell(i)).collect::<std::collections::HashSet<_>>().len(), all.len());
    let sure = [true, false].map(|is| share(points.iter().filter(|&&(i, whole)| i < things.even && whole == is).count(), even));
    Kept { points, covered, sure }
}

fn of_head(head: &Heads, on: Window, theirs: &Picture) -> Thing {
    let wide = theirs.w as f32;
    let points: Vec<Point> = head.points.iter().filter(|p| p.risk < FACE_RISK && head.borne >> p.part & 1 == 1).map(|p| Point { ours: on.out(p.at, wide), theirs: on.out(p.to, wide), risk: p.risk, across: Some(p.across), part: Some(p.part as u8) }).collect();
    let has = |part: usize| points.iter().any(|p| p.part == Some(part as u8));
    let borne = (0..heads::AREAS.len()).filter(|&part| has(part)).fold(0, |all, part| all | 1 << part);
    Thing { of: Of::Face, size: on.long(head.high, wide), area: on.parts(head.around), shown: head.shown, borne, points, ..Thing::default() }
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

/// What a pair shows of a head.
pub enum Head {
    None,
    /// Theirs has one, there in parts of the width, and ours has none at that place.
    Theirs(Frame),
    /// Both have it, too small for what was tried.
    Small,
    /// Both have it: the square it was looked at in, and its points there.
    Both(Window, Heads),
}

/// The head in both.
pub fn head(finder: &Finder, theirs: &Picture, ours: &Picture, stop: &AtomicBool) -> Result<Head, Halt> {
    let by = (SIDE as f32 / theirs.w.max(theirs.h) as f32).min(1.0);
    let (w, h) = ((theirs.w as f32 * by).round() as usize, (theirs.h as f32 * by).round() as usize);
    let Some(first) = finder.find(&theirs.scaled(w, h), stop)? else { return Ok(Head::None) };
    let Some(second) = finder.there(&ours.scaled(w, h), first, stop)? else { return Ok(Head::Theirs(first.in_parts(w as f32))) };
    let Some(both) = second.same(&first) else { return Ok(Head::Theirs(first.in_parts(w as f32))) };
    let both = both.in_parts(w as f32);
    if both.side * (theirs.w.min(ours.w) as f32) < heads::SMALLEST {
        return Ok(Head::Small);
    }
    let side = both.side * heads::AROUND;
    let window = Window { corner: both.middle.map(|v| v - side / 2.0), side };
    Ok(Head::Both(window, finder.measure(&window.of(ours), &window.of(theirs), stop)?))
}
