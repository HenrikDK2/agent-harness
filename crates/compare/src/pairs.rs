//! What the measured points say together: how all of a thing is off, and which areas of it are off besides.

use crate::areas::{self, Area};
use crate::changes::{self, Change};
use crate::heads::AREAS;

/// A position or a move, in theirs pixels.
pub type Spot = [f32; 2];

/// One point that is sure enough.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub theirs: Spot,
    pub ours: Spot,
    /// The chance that it is wrong.
    pub risk: f32,
    /// The way across the edge it lies on, of length one, where only that part of its move is sure.
    pub across: Option<Spot>,
    /// Which part of a face it is on, as in `heads::AREAS`.
    pub part: Option<u8>,
}

impl Point {
    /// From theirs to ours.
    fn off(&self) -> Spot {
        [self.ours[0] - self.theirs[0], self.ours[1] - self.theirs[1]]
    }

    /// As much of it as is sure.
    pub fn sure(&self) -> Spot {
        let off = self.off();
        self.across.map_or(off, |way| { let far = off[0] * way[0] + off[1] * way[1]; way.map(|v| v * far) })
    }
}

/// An area that is off by one simple change.
pub struct Place {
    /// How far, in percent of the thing: nine in ten of its points are off by less.
    pub far: f32,
    /// Where it is, in words.
    pub at: String,
    /// "2.1 % lower"
    pub what: String,
}

/// What of a picture it is.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Of {
    /// All of it: there is no face.
    #[default]
    All,
    Face,
    /// What is no face where there is one: hair, clothes, the outline.
    Rest,
}

/// What the picture shows.
#[derive(Default)]
pub struct Thing {
    pub of: Of,
    /// Its longer side, of a face the height of the head, in theirs pixels. All percents are of this.
    pub size: f32,
    /// Where it is: left, top, right, bottom, in parts of the picture's width.
    pub area: [f32; 4],
    /// The share of the places on it that are sure, 0 to 1, and of those that are so only across an edge.
    pub sure: [f32; 2],
    /// The parts of a face that ours shows and those that were measured, a bit for each of `heads::AREAS`.
    pub shown: u8,
    pub borne: u8,
    /// Those of `borne` of which much is not.
    pub partly: u8,
    /// The time ran out before it was measured.
    pub late: bool,
    /// None where too little is sure to say anything.
    pub points: Vec<Point>,
    /// How all of it is off, by its shape or by the camera.
    pub whole: Option<Change>,
    /// What is off besides, the farthest first.
    pub places: Vec<Place>,
}

/// A move under this many percent is none: the points themselves are no surer.
const LEAST: f32 = 0.6;

impl Thing {
    /// `view`: the size of the picture, to say where something is.
    pub fn told(mut self, view: (f32, f32)) -> Thing {
        self.explain(view);
        self
    }

    pub fn measured(&self) -> bool {
        !self.points.is_empty()
    }

    fn explain(&mut self, view: (f32, f32)) {
        let tolerance = self.size * LEAST / 100.0;
        // Where many points crowd, they are no more than one area's worth.
        let mut taken = std::collections::HashSet::new();
        let cell = self.size * 0.02;
        let mut order: Vec<&Point> = self.points.iter().collect();
        order.sort_by(|a, b| a.risk.total_cmp(&b.risk));
        order.retain(|p| p.part.is_some() || taken.insert(p.theirs.map(|v| (v / cell) as i32)));
        let mut off = offs(&order, self.size * 0.1);
        // One or two parts say nothing of all of a face.
        if self.of != Of::Face || self.borne.count_ones() > 2 {
            self.whole = changes::whole(&off, tolerance);
        }
        if let Some(whole) = &self.whole {
            for (at, off) in &mut off {
                let said = whole.off(*at);
                *off = [off[0] - said[0], off[1] - said[1]];
            }
        }
        let place = |at: String, change: &Change, members: &[usize]| {
            let mut far: Vec<f32> = members.iter().map(|&i| change.off(off[i].0)).map(|o| o[0].hypot(o[1])).collect();
            far.sort_by(f32::total_cmp);
            Place { far: far[(far.len() - 1) * 9 / 10] / self.size * 100.0, at, what: change.words(self.size, tolerance) }
        };
        let mut places = Vec::new();
        for (n, (name, _)) in AREAS.iter().enumerate() {
            let members: Vec<usize> = (0..order.len()).filter(|&i| order[i].part == Some(n as u8)).collect();
            if let Some(fit) = changes::fit(&members.iter().map(|&i| off[i]).collect::<Vec<_>>(), tolerance) {
                places.push(place(name.to_string(), &fit.change, &members));
            }
        }
        let free: Vec<usize> = (0..order.len()).filter(|&i| order[i].part.is_none()).collect();
        for Area { members, change } in areas::areas(&off, &free, self.size * 0.065, tolerance, self.size) {
            let end = |c: usize, high: bool| members.iter().map(|&i| off[i].0[c]).fold(if high { f32::MIN } else { f32::MAX }, if high { f32::max } else { f32::min });
            let percent = |c: usize, of: f32| (((end(c, false) + end(c, true)) / 2.0 / of * 20.0).round() * 5.0).clamp(0.0, 100.0);
            places.push(place(format!("{} % across, {} % down", percent(0, view.0), percent(1, view.1)), &change, &members));
        }
        places.retain(|p| p.far >= LEAST);
        places.sort_by(|a, b| b.far.total_cmp(&a.far).then_with(|| a.at.cmp(&b.at)));
        self.places = places;
    }

    /// How far its points are from theirs, in percent of it: the mean.
    pub fn off(&self) -> Option<f32> {
        let sum: f32 = self.points.iter().map(|p| distance(p.sure(), [0.0; 2])).sum();
        self.measured().then(|| sum / self.points.len() as f32 / self.size * 100.0)
    }
}

/// Where each point is in theirs, and how far off. Along its edge a point only follows its neighbours: that counts where
/// some of those within `near` are sure of that way, and else only what is across the edge.
fn offs(points: &[&Point], near: f32) -> Vec<(Spot, Spot)> {
    points.iter().map(|p| {
        let Some(way) = p.across else { return (p.theirs, p.off()) };
        let (mut known, mut count) = (0.0, 0.0);
        for q in points.iter().filter(|q| distance(q.theirs, p.theirs) < near) {
            known += q.across.map_or(1.0, |other| (way[0] * other[1] - way[1] * other[0]).powi(2));
            count += 1.0;
        }
        (p.theirs, if known > 0.15 * count { p.off() } else { p.sure() })
    }).collect()
}

pub fn distance(a: Spot, b: Spot) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
