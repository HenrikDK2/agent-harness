//! Which simple change explains best how far the points of one area are off: moved, wider or narrower, taller or
//! flatter, larger or smaller, turned. A mean would not see it: what one side does the other undoes.

use crate::pairs::Spot;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Moved,
    Width,
    Height,
    Size,
    Turned,
}

/// From theirs to ours, around the middle of the area.
#[derive(Clone, Debug)]
pub struct Change {
    pub middle: Spot,
    pub shift: Spot,
    /// How much wider and taller, in parts of the area itself.
    pub grown: Spot,
    /// Radians, clockwise as seen.
    pub turn: f32,
    /// What it is made of, the one that explains most first. One, or two.
    pub kinds: Vec<Kind>,
    /// Left, top, right, bottom of the area in theirs.
    pub area: [f32; 4],
}

pub struct Fit {
    pub change: Change,
    /// The points it holds for.
    pub kept: Vec<bool>,
    /// The share of the points it holds for.
    pub share: f32,
}

/// A second change is worth a word where it explains this much of all.
const SECOND: f32 = 0.12;

impl Change {
    pub fn off(&self, p: Spot) -> Spot {
        let (x, y) = (p[0] - self.middle[0], p[1] - self.middle[1]);
        [self.shift[0] + self.grown[0] * x - self.turn * y, self.shift[1] + self.grown[1] * y + self.turn * x]
    }

    fn none(middle: Spot, area: [f32; 4]) -> Change {
        Change { middle, shift: [0.0; 2], grown: [0.0; 2], turn: 0.0, kinds: Vec::new(), area }
    }

    /// The same by the simplest word for it: what grew only one way is wider or taller, not larger.
    /// And how far it moved is told at the middle of the area, not where most of its points happen to lie.
    pub fn settled(mut self, tolerance: f32) -> Change {
        if let Some(size) = self.kinds.iter_mut().find(|k| **k == Kind::Size) {
            let [x, y] = self.grown;
            if x.abs() < 0.45 * y.abs() {
                *size = Kind::Height;
                self.grown[0] = 0.0;
            } else if y.abs() < 0.45 * x.abs() {
                *size = Kind::Width;
                self.grown[1] = 0.0;
            } else {
                self.grown = [(x + y) / 2.0; 2];
            }
        }
        let middle = [(self.area[0] + self.area[2]) / 2.0, (self.area[1] + self.area[3]) / 2.0];
        self.shift = self.off(middle);
        self.middle = middle;
        let far = self.shift[0].hypot(self.shift[1]);
        if self.kinds.len() > 1 && far < 0.75 * tolerance {
            self.kinds.retain(|&k| k != Kind::Moved);
        } else if self.kinds.len() == 1 && far > tolerance && !self.kinds.contains(&Kind::Moved) {
            self.kinds.push(Kind::Moved);
        }
        self
    }

    /// The same without its second kind.
    pub fn first(&self) -> Change {
        let mut only = Change::none(self.middle, self.area);
        only.kinds = self.kinds[..1].to_vec();
        match self.kinds[0] {
            Kind::Moved => only.shift = self.shift,
            Kind::Width => only.grown[0] = self.grown[0],
            Kind::Height => only.grown[1] = self.grown[1],
            Kind::Size => only.grown = self.grown,
            Kind::Turned => only.turn = self.turn,
        }
        only
    }

    /// "22 % narrower", "top edge 1.1 % lower". Moves are in percent of `h`, the picture's height, sizes in percent of the
    /// area itself. An edge off by no more than `tolerance` stays.
    pub fn words(&self, h: f32, tolerance: f32) -> String {
        for (kind, c, names) in [(Kind::Width, 0, ["left edge", "right edge"]), (Kind::Height, 1, ["top edge", "bottom edge"])] {
            if self.kinds.contains(&kind) && self.kinds.contains(&Kind::Moved) {
                let ends = [self.area[c], self.area[c + 2]].map(|at| self.shift[c] + self.grown[c] * (at - self.middle[c]));
                let one = if ends[0].abs() > ends[1].abs() { 0 } else { 1 };
                // Only one of its two edges is off.
                if ends[1 - one].abs() < tolerance && ends[1 - one].abs() < 0.4 * ends[one].abs() && self.shift[1 - c].abs() < tolerance * 0.6 {
                    let mut by = [0.0; 2];
                    by[c] = ends[one];
                    return format!("{} {}", names[one], moved(by, h));
                }
            }
        }
        self.kinds.iter().map(|&kind| self.word(kind, h)).collect::<Vec<_>>().join(" and ")
    }

    fn word(&self, kind: Kind, h: f32) -> String {
        let sized = |by: f32, more: &str, less: &str| format!("{:.0} % {}", by.abs() * 100.0, if by > 0.0 { more } else { less });
        match kind {
            Kind::Moved => moved(self.shift, h),
            Kind::Width => sized(self.grown[0], "wider", "narrower"),
            Kind::Height => sized(self.grown[1], "taller", "flatter"),
            Kind::Size => sized(self.grown[0], "larger", "smaller"),
            Kind::Turned => format!("turned {:.0} degrees {}", self.turn.abs().to_degrees(), if self.turn > 0.0 { "clockwise" } else { "anticlockwise" }),
        }
    }
}

/// "1.1 % lower and further right"
fn moved(by: Spot, h: f32) -> String {
    let vertical = if by[1] > 0.0 { "lower" } else { "higher" };
    let level = if by[0] > 0.0 { "further right" } else { "further left" };
    let way = match (by[1].abs() * 2.2 >= by[0].abs(), by[0].abs() * 2.2 >= by[1].abs()) {
        (true, true) => format!("{vertical} and {level}"),
        (true, false) => vertical.to_string(),
        _ => level.to_string(),
    };
    format!("{:.1} % {way}", by[0].hypot(by[1]) / h * 100.0)
}

/// Weighted sums of an area around its middle.
struct Sums {
    middle: Spot,
    /// Across, down.
    spread: Spot,
    total: f32,
}

fn sums(points: &[(Spot, Spot)], weights: &[f32]) -> Sums {
    let total = weights.iter().sum::<f32>().max(1e-6);
    let mean = |c: usize| points.iter().zip(weights).map(|(p, w)| p.0[c] * w).sum::<f32>() / total;
    let middle = [mean(0), mean(1)];
    let spread = |c: usize| points.iter().zip(weights).map(|(p, w)| (p.0[c] - middle[c]).powi(2) * w).sum::<f32>();
    Sums { middle, spread: [spread(0), spread(1)], total }
}

/// (where in theirs, how far off): what they say together, however many of them are wrong. `None` where they say that
/// nothing changed, or nothing simple.
pub fn fit(points: &[(Spot, Spot)], tolerance: f32) -> Option<Fit> {
    if points.len() < 3 {
        return None;
    }
    let middling = |mut values: Vec<f32>| {
        values.sort_by(f32::total_cmp);
        values[values.len() / 2]
    };
    // First any change that keeps straight lines straight, only to learn which points are wrong.
    let mut rows = [[0f32; 3]; 2];
    for (c, row) in rows.iter_mut().enumerate() {
        row[0] = middling(points.iter().map(|p| p.1[c]).collect());
    }
    let mut middle = [middling(points.iter().map(|p| p.0[0]).collect()), middling(points.iter().map(|p| p.0[1]).collect())];
    let mut weights = vec![1f32; points.len()];
    let mut scale = f32::MAX;
    for _ in 0..12 {
        let away: Vec<f32> = points.iter().map(|(p, off)| {
            let said = |c: usize| rows[c][0] + rows[c][1] * (p[0] - middle[0]) + rows[c][2] * (p[1] - middle[1]);
            (off[0] - said(0)).hypot(off[1] - said(1))
        }).collect();
        scale = (1.5 * middling(away.clone())).clamp(tolerance * 0.7, scale);
        for (weight, away) in weights.iter_mut().zip(&away) {
            *weight = (1.0 + (away / scale).powi(2)).powi(-2);
        }
        let s = sums(points, &weights);
        middle = s.middle;
        // A little against slopes read out of nothing, where an area is thin or has few points.
        let hold = 2.0 * tolerance * tolerance;
        let (xx, yy) = (s.spread[0] + hold, s.spread[1] + hold);
        let xy = points.iter().zip(&weights).map(|(p, w)| (p.0[0] - middle[0]) * (p.0[1] - middle[1]) * w).sum::<f32>();
        for (c, row) in rows.iter_mut().enumerate() {
            let with = |d: usize| points.iter().zip(&weights).map(|(p, w)| (p.0[d] - middle[d]) * p.1[c] * w).sum::<f32>();
            let (x, y, det) = (with(0), with(1), xx * yy - xy * xy);
            let mean = points.iter().zip(&weights).map(|(p, w)| p.1[c] * w).sum::<f32>() / s.total;
            *row = [mean, (x * yy - y * xy) / det, (y * xx - x * xy) / det];
        }
    }
    let s = sums(points, &weights);
    let side = |c: usize, high: bool| points.iter().zip(&weights).filter(|p| *p.1 > 0.2).map(|(p, _)| p.0[c]).fold(if high { f32::MIN } else { f32::MAX }, if high { f32::max } else { f32::min });
    let mut change = Change::none(s.middle, [side(0, false), side(1, false), side(0, true), side(1, true)]);
    let all = points.iter().zip(&weights).map(|(p, w)| (p.1[0].powi(2) + p.1[1].powi(2)) * w).sum::<f32>().max(1e-6);
    let far = |spread: f32| (spread / s.total).sqrt() * 1.4;
    for round in 0..2 {
        let left = |c: usize| change_left(points, &change, c);
        let (x, y) = (left(0), left(1));
        let dot = |off: &[f32], c: usize| off.iter().zip(points).zip(&weights).map(|((o, p), w)| o * (p.0[c] - s.middle[c]) * w).sum::<f32>();
        let mean = |off: &[f32]| off.iter().zip(&weights).map(|(o, w)| o * w).sum::<f32>() / s.total;
        let hold = 2.0 * tolerance * tolerance;
        let (wide, tall, both) = (s.spread[0] + hold, s.spread[1] + hold, s.spread[0] + s.spread[1] + hold);
        let (shift, a, b) = ([mean(&x), mean(&y)], dot(&x, 0) / wide, dot(&y, 1) / tall);
        let (size, tilt) = ((dot(&x, 0) + dot(&y, 1)) / both, (dot(&y, 0) - dot(&x, 1)) / both);
        // Each with what it explains, and how far it takes a point at the edge.
        let tries = [
            (Kind::Moved, (shift[0].powi(2) + shift[1].powi(2)) * s.total, shift[0].hypot(shift[1])),
            (Kind::Width, a * a * wide, a.abs() * far(s.spread[0])),
            (Kind::Height, b * b * tall, b.abs() * far(s.spread[1])),
            // Width and height explain as much as it or more; it is the simpler word where they are nearly alike.
            (Kind::Size, size * size * both, size.abs() * far(s.spread[0] + s.spread[1])),
            (Kind::Turned, tilt * tilt * both, tilt.abs() * far(s.spread[0] + s.spread[1])),
        ];
        let sized = change.kinds.iter().any(|k| matches!(k, Kind::Width | Kind::Height | Kind::Size));
        let best = tries.into_iter()
            .filter(|t| !change.kinds.contains(&t.0) && !(t.0 == Kind::Size && sized) && !(change.kinds.contains(&Kind::Size) && matches!(t.0, Kind::Width | Kind::Height)))
            .filter(|t| t.2 > tolerance * 0.6 && (round == 0 || t.1 > SECOND * all))
            .max_by(|p, q| p.1.total_cmp(&q.1));
        let Some((kind, ..)) = best else { break };
        match kind {
            Kind::Moved => change.shift = shift,
            Kind::Width => change.grown[0] = a,
            Kind::Height => change.grown[1] = b,
            Kind::Size => change.grown = [size; 2],
            Kind::Turned => change.turn = tilt,
        }
        change.kinds.push(kind);
    }
    if change.kinds.is_empty() {
        return None;
    }
    // A move too small for a word still counts for where each point is said to be.
    for c in 0..2 {
        change.shift[c] += change_left(points, &change, c).iter().zip(&weights).map(|(o, w)| o * w).sum::<f32>() / s.total;
    }
    let change = change.settled(tolerance);
    let kept: Vec<bool> = points.iter().map(|&(p, off)| {
        let said = change.off(p);
        (off[0] - said[0]).hypot(off[1] - said[1]) <= tolerance.max(0.35 * said[0].hypot(said[1]))
    }).collect();
    let share = kept.iter().filter(|k| **k).count() as f32 / points.len() as f32;
    Some(Fit { change, kept, share })
}

/// What `change` leaves unexplained, across or down.
fn change_left(points: &[(Spot, Spot)], change: &Change, c: usize) -> Vec<f32> {
    points.iter().map(|&(p, off)| off[c] - change.off(p)[c]).collect()
}
