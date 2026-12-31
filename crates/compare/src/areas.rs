//! The areas of a picture that are off: neighbouring points that move, grow, shrink or turn together are one. Nothing
//! tells beforehand where one ends, so circles of several sizes are tried all over, and the one whose points a single
//! change explains best is taken first, then the best of what is left.

use crate::changes::{self, Change};
use crate::pairs::{distance, Spot};

pub struct Area {
    /// Indices into the points.
    pub members: Vec<usize>,
    pub change: Change,
}

/// Half the width of the circles, in parts of the picture's height.
const CIRCLES: [f32; 5] = [0.04, 0.06, 0.09, 0.13, 0.19];

/// An area explains at least as much as this many points that are off.
const LEAST: f32 = 2.0;

/// What each point in a circle costs, so that of two that explain as much the smaller is taken.
const PRICE: f32 = 0.1;

/// One change has to hold for this share of the points in the circle.
const SHARE: f32 = 0.5;

struct Circle {
    /// What is in it and not yet taken.
    inside: Vec<usize>,
    /// How many points it explains, or, while nothing was found yet, how many it could at most.
    worth: f32,
    found: Option<Area>,
}

/// `points`: where in theirs, and how far ours is off there. `among`: those to look at. `near`: how far apart neighbours
/// are at most.
pub fn areas(points: &[(Spot, Spot)], among: &[usize], near: f32, tolerance: f32, h: f32) -> Vec<Area> {
    let mut free = vec![false; points.len()];
    among.iter().for_each(|&i| free[i] = true);
    // From 0, explained, to 1. A little is always left of what is far off.
    let left = |i: usize, off: Spot| (distance(points[i].1, off) / (0.8 * tolerance).max(0.3 * long(points[i].1))).min(1.0).powi(2);
    let most = |inside: &[usize]| inside.iter().map(|&i| left(i, [0.0; 2]) - PRICE).sum::<f32>();
    let worth = |inside: &[usize], change: &Change| inside.iter().map(|&i| left(i, [0.0; 2]) - left(i, change.off(points[i].0)) - PRICE).sum::<f32>();
    let mut middles: Vec<Spot> = Vec::new();
    for &i in among {
        if middles.iter().all(|&m| distance(m, points[i].0) > 0.025 * h) {
            middles.push(points[i].0);
        }
    }
    let mut circles: Vec<Circle> = middles.iter().flat_map(|&m| CIRCLES.map(|wide| (m, wide * h))).map(|(middle, wide)| {
        let inside: Vec<usize> = among.iter().copied().filter(|&i| distance(points[i].0, middle) < wide).collect();
        Circle { worth: most(&inside), inside, found: None }
    }).collect();
    let explained = |inside: &[usize]| {
        if inside.len() < 4 {
            return None;
        }
        let fit = changes::fit(&inside.iter().map(|&i| points[i]).collect::<Vec<_>>(), tolerance).filter(|f| f.share >= SHARE)?;
        let members: Vec<usize> = inside.iter().zip(&fit.kept).filter(|k| *k.1).map(|k| *k.0).collect();
        let mut far: Vec<f32> = members.iter().map(|&i| long(fit.change.off(points[i].0))).collect();
        far.sort_by(f32::total_cmp);
        // Many points say a small change surely where few do not.
        let least = if members.len() >= 12 { 0.6 * tolerance } else { tolerance };
        (members.len() >= 4 && far[(far.len() - 1) * 9 / 10] >= least).then(|| (worth(inside, &fit.change), Area { members, change: fit.change }))
    };
    let mut areas = Vec::new();
    while let Some(best) = (0..circles.len()).max_by(|&a, &b| circles[a].worth.total_cmp(&circles[b].worth).then(b.cmp(&a))).filter(|&c| circles[c].worth >= LEAST) {
        let circle = &mut circles[best];
        let Some(mut area) = circle.found.take() else {
            // Only a bound so far: now what it is.
            let found = explained(&circle.inside);
            circle.worth = found.as_ref().map_or(0.0, |f| f.0);
            circle.found = found.map(|f| f.1);
            continue;
        };
        // On to the neighbours that the same change explains better than none.
        for _ in 0..8 {
            let more: Vec<usize> = among.iter().copied().filter(|&i| free[i] && !area.members.contains(&i)).filter(|&i| {
                let after = distance(points[i].1, area.change.off(points[i].0));
                after < 0.6 * long(points[i].1) && after < tolerance.max(0.35 * long(points[i].1)) && area.members.iter().any(|&m| distance(points[m].0, points[i].0) <= near)
            }).collect();
            let all: Vec<usize> = area.members.iter().copied().chain(more.iter().copied()).collect();
            match explained(&all).filter(|_| !more.is_empty()) {
                Some((now, larger)) if now > worth(&all, &area.change) - 0.5 && larger.members.len() > area.members.len() => area = larger,
                _ => break,
            }
        }
        // Around it the change runs out: what is off the same way, but less, is no area of its own.
        let rim: Vec<usize> = among.iter().copied().filter(|&i| free[i] && !area.members.contains(&i)).filter(|&i| {
            let (off, full) = (points[i].1, area.change.off(points[i].0));
            let part = ((off[0] * full[0] + off[1] * full[1]) / long(full).powi(2).max(1e-6)).clamp(0.0, 1.0);
            distance(off, full.map(|v| v * part)) < 0.6 * tolerance && area.members.iter().any(|&m| distance(points[m].0, points[i].0) <= near)
        }).collect();
        rim.iter().chain(&area.members).for_each(|&i| free[i] = false);
        for circle in &mut circles {
            let before = circle.inside.len();
            circle.inside.retain(|&i| free[i]);
            if circle.inside.len() < before {
                circle.worth = most(&circle.inside);
                circle.found = None;
            }
        }
        area.members.sort_unstable();
        areas.push(area);
    }
    areas
}

fn long(off: Spot) -> f32 {
    off[0].hypot(off[1])
}
