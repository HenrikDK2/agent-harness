//! Where any thing's points are in the other picture, and how likely each is wrong. Nothing here knows what is shown.
//!
//! The two are matched from ours to theirs and from theirs back to ours. How far the answers agree, there and back and from
//! coarse to fine, and how well each place fits, says how sure a point is: a rule learned on pairs with a known answer
//! turns that into a chance.

use crate::field::{self, Field, Found, How, Said, Step};
use crate::pixels::{self, blurred, each, median, straight_at, Spot};
use crate::picture::Picture;
use std::sync::atomic::AtomicBool;

/// How sure the whole move is, and how sure only the part of it across the edges.
const RISK: &str = include_str!("../models/risk.txt");
const ACROSS: &str = include_str!("../models/across.txt");

pub struct Things {
    /// In pixels of the square: where in ours, where in theirs.
    pub at: Vec<Spot>,
    pub to: Vec<Spot>,
    /// So many of them, the first, lie evenly over the picture.
    pub even: usize,
    /// The chance that it is wrong by more than 0.5 % of the thing; and that it is so along `way`.
    pub risk: Vec<f32>,
    pub across: Vec<f32>,
    /// The way it is surest of, across the edges it lies on, of length one.
    pub way: Vec<Spot>,
    /// Ours shows only flat ground there.
    pub bare: Vec<bool>,
    /// The longer side of the thing.
    pub size: f32,
    pub signs: Vec<Vec<f32>>,
}

fn length(p: Spot) -> f32 {
    p[0].hypot(p[1])
}

fn less(a: Spot, b: Spot) -> Spot {
    [a[0] - b[0], a[1] - b[1]]
}

fn plus(a: Spot, b: Spot) -> Spot {
    [a[0] + b[0], a[1] + b[1]]
}

/// The whole move the other way round.
fn turned_back(w: [f32; 4]) -> [f32; 4] {
    let z = 1.0 / (1.0 + w[3]);
    let (sin, cos) = (-w[2]).to_radians().sin_cos();
    [-(cos * w[0] - sin * w[1]) * z, -(sin * w[0] + cos * w[1]) * z, -w[2], z - 1.0]
}

/// Both pictures are squares of one size. `more`: points of ours to measure besides those it chooses. `None` where it was
/// told to stop.
pub fn measure(ours: &Picture, theirs: &Picture, more: &[Spot], stop: &AtomicBool) -> Option<Things> {
    let ground = pixels::ground(ours);
    let (corner, n) = part(&ground, ours.w);
    if n == ours.w {
        return measured(ours, theirs, &ground, more, stop);
    }
    let cut = |i: usize| (corner[1] + i / n) * ours.w + corner[0] + i % n;
    let of = |from: &Picture| Picture { w: n, h: n, rgb: (0..n * n).map(|i| from.rgb[cut(i)]).collect(), alpha: None };
    let back = corner.map(|v| v as f32);
    let ground: Vec<bool> = (0..n * n).map(|i| ground[cut(i)]).collect();
    let mut things = measured(&of(ours), &of(theirs), &ground, &more.iter().map(|&p| less(p, back)).collect::<Vec<_>>(), stop)?;
    things.at.iter_mut().chain(&mut things.to).for_each(|p| *p = plus(*p, back));
    Some(things)
}

/// The square around what is no flat ground, with room for where it may be in theirs: its corner and side.
fn part(ground: &[bool], n: usize) -> ([usize; 2], usize) {
    // Every step down halves it, and a place is six pixels there.
    const WHOLE: usize = 24;
    const ROOM: f32 = 0.13;
    let [l, t, r, b] = pixels::extent(ground, n);
    if l >= r {
        return ([0; 2], n);
    }
    let long = (r - l).max(b - t);
    let side = (long + 2 * (ROOM * long as f32) as usize).div_ceil(WHOLE) * WHOLE;
    if side >= n {
        return ([0; 2], n);
    }
    ([(l + r) / 2, (t + b) / 2].map(|middle| middle.saturating_sub(side / 2).min(n - side)), side)
}

fn measured(ours: &Picture, theirs: &Picture, ground: &[bool], more: &[Spot], stop: &AtomicBool) -> Option<Things> {
    let n = ours.w;
    let how = How::default();
    let (a, b) = (field::light(ours), field::light(theirs));
    let first = field::whole(&a, &b, n, &how);
    // Side by side, each on one thread.
    let mut found = each(2, |k| if k == 0 { field::matched(&a, &b, n, first, &how, stop) } else { field::matched(&b, &a, n, turned_back(first), &how, stop) });
    let (back, main) = (found.pop()??, found.pop()??);

    let last = &main[main.len() - 1].field;
    // A small part that moved by itself is held back by all that is around it. So each place looks around once more, and only
    // by its own few marks: one that fits better elsewhere is not to be believed.
    let elsewhere = field::step(&a, &b, n, &|p| last.at(p), &Step { halved: 2, apart: 3, reach: 11, edges: vec![1.0], parts: vec![3.0], pull: 0.0, most: 0.0, alone: true }, &how);
    let g = last.across;
    let mut at: Vec<Spot> = (0..g * g).map(|i| last.place(i)).collect();
    let edges = pixels::edges(ours);
    // In each square between the places the edge next to its middle, for an edge is what a point can be found by.
    let mut best: Vec<Option<(f32, Spot)>> = vec![None; g * g];
    for i in (0..n * n).filter(|&i| edges[i]) {
        let p = [(i % n) as f32, (i / n) as f32];
        let [x, y] = p.map(|v| ((v / last.apart) as usize).min(g - 1));
        let far = length(less(p, at[y * g + x]));
        let held = &mut best[y * g + x];
        if held.is_none_or(|h| far < h.0) {
            *held = Some((far, p));
        }
    }
    at.extend(best.into_iter().flatten().map(|b| b.1));
    at.extend(more);
    let bare: Vec<bool> = at.iter().map(|p| {
        let [x, y] = p.map(|v| (v.round().max(0.0) as usize).min(n - 1));
        (y.saturating_sub(1)..(y + 2).min(n)).all(|y| (x.saturating_sub(1)..(x + 2).min(n)).all(|x| ground[y * n + x]))
    }).collect();
    let [l, t, r, b] = pixels::extent(ground, n);
    let size = (r - l).max(b - t) as f32;
    let to: Vec<Spot> = each(at.len(), |k| plus(at[k], last.at(at[k])));
    let way: Vec<Spot> = at.iter().map(|p| {
        let last = &main[main.len() - 1];
        let f = &last.field;
        let [a, b, c] = straight_at(f.across, f.across, p.map(|v| (v + 0.5) / f.apart - 0.5), |i| last.said[i].sure);
        let (sin, cos) = (0.5 * (2.0 * b).atan2(a - c)).sin_cos();
        [cos, sin]
    }).collect();
    let signs = signs(&at, &to, &way, &main, &back, &elsewhere, &edges, &bare, size);
    let [risk, across] = [RISK, ACROSS].map(|text| {
        let rule = Rule::read(text);
        signs.iter().zip(&bare).map(|(s, &bare)| if bare { 1.0 } else { rule.risk(s) }).collect()
    });
    Some(Things { at, to, even: g * g, risk, across, way, bare, size, signs })
}

/// The least it is sure of, in any direction, of a matrix.
fn weakest([a, b, c]: [f32; 3]) -> f32 {
    ((a + c) / 2.0 - (((a - c) / 2.0).powi(2) + b * b).sqrt()).max(0.0)
}

/// What the rule judges a point by: first what is its own, then how the whole picture did.
#[allow(clippy::too_many_arguments)]
fn signs(at: &[Spot], to: &[Spot], way: &[Spot], main: &[Found], back: &[Found], elsewhere: &Found, edges: &[bool], bare: &[bool], size: f32) -> Vec<Vec<f32>> {
    let n = (edges.len() as f32).sqrt() as usize;
    let percent = 100.0 / size;
    let log = |v: f32| (v * percent).max(0.02).ln();
    let next = pixels::away_from(edges, n, n);
    // What is known of each place of a grid, and what of its surroundings.
    let known = |f: &Found| {
        let g = f.field.across;
        let hold: Vec<[f32; 3]> = f.said.iter().zip(&f.say).map(|(s, w)| s.sure.map(|v| v * w * size * size / 1e4)).collect();
        let (near, wide) = (blurred(&hold, g, g, 1.2), blurred(&hold, g, g, 3.0));
        let miss = |s: &Said, i: usize| {
            let d = less(s.to, f.field.moves[i]);
            ((s.sure[0] * d[0] * d[0] + 2.0 * s.sure[1] * d[0] * d[1] + s.sure[2] * d[1] * d[1]) / (s.sure[0] + s.sure[2] + 1e-6)).max(0.0).sqrt()
        };
        (0..g * g).map(|i| {
            let own = f.said[i].sure.map(|v| v * size * size / 1e4);
            [(weakest(own) + 1e-3).ln(), (own[0] + own[2] + 1e-3).ln(), (weakest(near[i]) + 1e-3).ln(), (weakest(wide[i]) + 1e-3).ln(), log(miss(&f.said[i], i)), f.say[i], log(f.bend[i]), f.fit[i], f.lead[i]]
        }).collect::<Vec<[f32; 9]>>()
    };
    let held: Vec<(&Field, Vec<[f32; 9]>)> = [main.len() - 1, main.len().saturating_sub(3)].iter().map(|&k| (&main[k].field, known(&main[k]))).collect();
    let turned = &back[back.len() - 1].field;
    let own: Vec<Vec<f32>> = each(at.len(), |k| {
        let p = at[k];
        let move_ = less(to[k], p);
        let mut row = Vec::new();
        for (f, known) in &held {
            row.extend(straight_at(f.across, f.across, p.map(|v| (v + 0.5) / f.apart - 0.5), |i| known[i]));
        }
        let mut others: Vec<Spot> = main[..main.len() - 1].iter().rev().take(2).map(|f| less(f.field.at(p), move_)).collect();
        others.push(plus(turned.at(to[k]), move_));
        row.extend(others.iter().map(|&d| log(length(d))));
        row.extend(others.iter().map(|d| log((d[0] * way[k][0] + d[1] * way[k][1]).abs())));
        let [x, y] = p.map(|v| (v.round().max(0.0) as usize).min(n - 1));
        row.push((next[y * n + x] * percent).ln_1p());
        let g = elsewhere.field.across;
        row.extend(straight_at(g, g, p.map(|v| (v + 0.5) / elsewhere.field.apart - 0.5), |i| [elsewhere.fit[i], elsewhere.lead[i]]));
        row
    });
    let count = own[0].len() - 3;
    let shown: Vec<usize> = (0..at.len()).filter(|&k| !bare[k]).collect();
    let whole: Vec<f32> = (0..count).map(|c| median(&mut shown.iter().map(|&k| own[k][c]).collect())).collect();
    own.into_iter().map(|mut row| { row.extend(&whole); row }).collect()
}

/// Trees that each add to the log of the odds.
struct Rule {
    start: f32,
    trees: Vec<Vec<Node>>,
}

enum Node {
    Ask { sign: usize, limit: f32, low: usize, high: usize },
    Say(f32),
}

impl Rule {
    /// The first line is what is added to; then one tree a line, `sign:limit:low:high` or `=number` for each of its nodes.
    fn read(text: &str) -> Rule {
        let mut lines = text.lines().filter(|l| !l.starts_with('#'));
        let start = lines.next().and_then(|l| l.trim().parse().ok()).unwrap_or(0.0);
        let trees = lines.map(|line| line.split_whitespace().map(|node| match node.strip_prefix('=') {
            Some(v) => Node::Say(v.parse().unwrap_or(0.0)),
            None => {
                let mut parts = node.split(':');
                let mut next = || parts.next().unwrap_or("0");
                Node::Ask { sign: next().parse().unwrap_or(0), limit: next().parse().unwrap_or(0.0), low: next().parse().unwrap_or(0), high: next().parse().unwrap_or(0) }
            }
        }).collect()).collect();
        Rule { start, trees }
    }

    fn risk(&self, signs: &[f32]) -> f32 {
        let sum: f32 = self.trees.iter().map(|tree| {
            let mut at = 0;
            loop {
                match &tree[at] {
                    Node::Say(v) => return *v,
                    Node::Ask { sign, limit, low, high } => at = if signs[*sign] <= *limit { *low } else { *high },
                }
            }
        }).sum::<f32>() + self.start;
        1.0 / (1.0 + (-sum).exp())
    }
}
