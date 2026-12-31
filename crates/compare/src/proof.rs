//! Whether the pictures bear out what the points say. Points of one area can all be wrong together, and then agree; so
//! ours, moved back by what they say, has to lie better on theirs around that place than ours left as it is.
//!
//! Compared is only which way the edges run and where, never how light or what colour anything is.

use crate::changes::Change;
use crate::pairs::{alike, analyse, analyse_still, distance, Analysis, Pair, Pictures, Said, Spot, Verdict};
use crate::picture::Picture;

/// Which way the edges run at each pixel, as twice the angle, so that dark on light is the same as light on dark. The
/// length is from 0 to 1: how clear the edge is among what lies around it.
pub struct Edges {
    pub w: usize,
    pub h: usize,
    /// Pixels here to one of theirs.
    pub by: f32,
    way: Vec<[f32; 2]>,
}

/// The height pictures are looked at in.
const HEIGHT: usize = 900;

/// Nearly a Gaussian: a mean over three pixels, three times. Beyond its border a picture goes on as it ends.
fn soften<const N: usize>(field: &mut Vec<[f32; N]>, w: usize, h: usize) {
    const SHARE: [f32; 4] = [7.0 / 27.0, 6.0 / 27.0, 3.0 / 27.0, 1.0 / 27.0];
    let mut other = vec![[0f32; N]; field.len()];
    for (y, to) in other.chunks_exact_mut(w).enumerate() {
        let row = |away: isize| &field[(y as isize + away).clamp(0, h as isize - 1) as usize * w..][..w];
        let rows: [&[[f32; N]]; 7] = std::array::from_fn(|n| row(n as isize - 3));
        for x in 0..w {
            for c in 0..N {
                to[x][c] = SHARE[0] * rows[3][x][c] + SHARE[1] * (rows[2][x][c] + rows[4][x][c]) + SHARE[2] * (rows[1][x][c] + rows[5][x][c]) + SHARE[3] * (rows[0][x][c] + rows[6][x][c]);
            }
        }
    }
    let mut wide = vec![[0f32; N]; w + 6];
    for (from, to) in other.chunks_exact(w).zip(field.chunks_exact_mut(w)) {
        wide[..3].fill(from[0]);
        wide[3..w + 3].copy_from_slice(from);
        wide[w + 3..].fill(from[w - 1]);
        for (to, near) in to.iter_mut().zip(wide.windows(7)) {
            *to = std::array::from_fn(|c| SHARE[0] * near[3][c] + SHARE[1] * (near[2][c] + near[4][c]) + SHARE[2] * (near[1][c] + near[5][c]) + SHARE[3] * (near[0][c] + near[6][c]));
        }
    }
}

/// The mean of a field over about a fortieth of its height to each side, in squares of `SQUARE` pixels.
struct Around {
    w: usize,
    mean: Vec<[f32; 1]>,
}

const SQUARE: usize = 6;

impl Around {
    fn of(value: impl Fn(usize) -> f32, w: usize, h: usize) -> Around {
        let (across, down) = (w.div_ceil(SQUARE), h.div_ceil(SQUARE));
        let mut mean = vec![[0f32]; across * down];
        let mut count = vec![0f32; across * down];
        for y in 0..h {
            for x in 0..w {
                let i = y / SQUARE * across + x / SQUARE;
                mean[i][0] += value(y * w + x);
                count[i] += 1.0;
            }
        }
        for (mean, count) in mean.iter_mut().zip(count) {
            mean[0] /= count;
        }
        for _ in 0..3 {
            soften(&mut mean, across, down);
        }
        Around { w: across, mean }
    }
}

impl Edges {
    pub fn of(picture: &Picture, theirs: (usize, usize)) -> Edges {
        let h = theirs.1.min(HEIGHT);
        let w = (theirs.0 * h / theirs.1).max(1);
        let small = picture.scaled(w, h);
        let mut colour: Vec<[f32; 3]> = small.rgb.iter().map(|p| p.map(f32::from)).collect();
        soften(&mut colour, w, h);
        let mut tensor = vec![[0f32; 3]; w * h];
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                let mut t = [0f32; 3];
                for c in 0..3 {
                    let (gx, gy) = (colour[i + 1][c] - colour[i - 1][c], colour[i + w][c] - colour[i - w][c]);
                    t[0] += gx * gx - gy * gy;
                    t[1] += 2.0 * gx * gy;
                    t[2] += gx * gx + gy * gy;
                }
                tensor[i] = t;
            }
        }
        let around = Around::of(|i| tensor[i][2].sqrt(), w, h);
        soften(&mut tensor, w, h);
        let mut way = vec![[0f32; 2]; w * h];
        for (i, (way, t)) in way.iter_mut().zip(&tensor).enumerate() {
            let long = (t[0] * t[0] + t[1] * t[1]).sqrt();
            let clear = long.sqrt();
            let by = clear / (clear + around.mean[i / w / SQUARE * around.w + i % w / SQUARE][0] + 6.0) / long.max(1e-6);
            *way = [t[0] * by, t[1] * by];
        }
        Edges { w, h, by: h as f32 / theirs.1 as f32, way }
    }

    fn at(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let (x, y) = ((x + 0.5).floor() as isize, (y + 0.5).floor() as isize);
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| self.way[y as usize * self.w + x as usize])
    }
}

/// How well ours lies on theirs around some points, from -1 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Proof {
    /// Moved back by what the points say, or nearly.
    pub said: f32,
    /// Left as it is, or nearly.
    pub still: f32,
    /// Moved to where it lies best, wherever that is.
    pub best: f32,
    /// That move, in theirs pixels.
    pub at: Spot,
    /// How many times surer than chance the parts of the place, each by itself, say moved rather than still.
    pub votes: f32,
}

/// `points`: where in theirs, where in ours it would be without a fault (the camera error taken), and how far off it is
/// said to be. `turn`: by how many radians all of ours is turned.
pub fn prove(theirs: &Edges, ours: &Edges, points: &[(Spot, Spot, Spot)], turn: f32) -> Proof {
    if points.is_empty() {
        return Proof::default();
    }
    let by = theirs.by;
    let near = theirs.h as f32 * 0.018;
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in points {
        for c in 0..2 {
            low[c] = low[c].min(p.0[c] * by - 2.0 * near);
            high[c] = high[c].max(p.0[c] * by + 2.0 * near);
        }
    }
    // Fewer spots where the place is large: what they say is much the same.
    let step = if points.len() == 1 { 3.0 } else { 2.0f32.max(((high[0] - low[0]) * (high[1] - low[1]) / 4000.0).sqrt()) };
    let far = points.iter().map(|p| p.2[0].hypot(p.2[1])).fold(0.0, f32::max) * by;
    // Every spot near a point, with the move its nearest points say.
    let mut spots: Vec<(Spot, Spot, [f32; 2], f32)> = Vec::new();
    let mut y = low[1].max(0.0);
    while y < high[1].min(theirs.h as f32) {
        let mut x = low[0].max(0.0);
        while x < high[0].min(theirs.w as f32) {
            let (mut sum, mut most, mut due, mut off) = (0f32, 0f32, [0f32; 2], [0f32; 2]);
            for p in points {
                let away = [x - p.0[0] * by, y - p.0[1] * by];
                let d = away[0] * away[0] + away[1] * away[1];
                if d < 4.0 * near * near {
                    let weight = (-d / (near * near)).exp();
                    sum += weight;
                    most = most.max(weight);
                    for c in 0..2 {
                        due[c] += weight * (p.1[c] * by + away[c]);
                        off[c] += weight * p.2[c] * by;
                    }
                }
            }
            if most > 0.05 {
                if let Some(way) = theirs.at(x, y) {
                    let off = off.map(|v| v / sum);
                    // Where a change moves little, as in the middle of what grew, there is little to see of it.
                    let weight = most * (off[0].hypot(off[1]) / (0.5 * far)).min(1.0);
                    spots.push((due.map(|v| v / sum), off, way, weight));
                }
            }
            x += step;
        }
        y += step;
    }
    let (sin, cos) = (2.0 * turn).sin_cos();
    let score = |every: usize, part: f32, ex: f32, ey: f32| {
        let (mut both, mut a, mut b) = (0f32, 1e-6f32, 1e-6f32);
        for (due, off, way, weight) in spots.iter().step_by(every) {
            if let Some(o) = ours.at(due[0] + part * off[0] + ex, due[1] + part * off[1] + ey) {
                let o = [o[0] * cos + o[1] * sin, o[1] * cos - o[0] * sin];
                both += weight * (way[0] * o[0] + way[1] * o[1]);
                a += weight * (way[0] * way[0] + way[1] * way[1]);
                b += weight * (o[0] * o[0] + o[1] * o[1]);
            }
        }
        both / (a * b).sqrt()
    };
    let mut lengths: Vec<f32> = points.iter().map(|p| p.2[0].hypot(p.2[1]) * by).collect();
    lengths.sort_by(f32::total_cmp);
    let usual = lengths[lengths.len() / 2];
    // Ours as it is needs no slack but for a camera error too small to tell; what the points say is only near the truth.
    let slack = [(0.12 * usual).clamp(0.75, theirs.h as f32 * 0.003), (0.25 * usual).clamp(0.75, theirs.h as f32 * 0.006)];
    let reach = (1.5 * far).max(theirs.h as f32 * 0.015);
    let mut proof = Proof { said: -1.0, still: -1.0, best: -1.0, ..Proof::default() };
    let stride = (reach / 8.0).max(1.0);
    let steps = (reach / stride).ceil() as i32;
    // The moves all over with some of the spots, then around the best of them with all.
    let every = if spots.len() > 900 { 3 } else { 1 };
    let mut top = (-1.0f32, [0f32; 2]);
    for j in -steps..=steps {
        for i in -steps..=steps {
            let e = [i as f32 * stride, j as f32 * stride];
            if e[0].hypot(e[1]) <= reach {
                let value = score(every, 0.0, e[0], e[1]);
                if value > top.0 {
                    top = (value, e);
                }
            }
        }
    }
    for j in -1..=1 {
        for i in -1..=1 {
            let e = [top.1[0] + i as f32 * stride / 2.0, top.1[1] + j as f32 * stride / 2.0];
            let value = score(1, 0.0, e[0], e[1]);
            if value > proof.best {
                (proof.best, proof.at) = (value, e.map(|v| v / by));
            }
        }
    }
    let mut lies = [[0f32; 2]; 2];
    for (part, best) in [&mut proof.still, &mut proof.said].into_iter().enumerate() {
        for j in -2..=2 {
            for i in -2..=2 {
                let e = [i as f32 * slack[part] / 2.0, j as f32 * slack[part] / 2.0];
                if e[0].hypot(e[1]) <= slack[part] * 1.01 {
                    let value = score(1, part as f32, e[0], e[1]);
                    if value > *best {
                        (*best, lies[part]) = (value, e);
                    }
                }
            }
        }
    }
    let mut cells: std::collections::BTreeMap<(i32, i32), f32> = Default::default();
    for (due, off, way, weight) in &spots {
        let like = |part: f32, e: [f32; 2]| ours.at(due[0] + part * off[0] + e[0], due[1] + part * off[1] + e[1]).map_or(0.0, |o| way[0] * (o[0] * cos + o[1] * sin) + way[1] * (o[1] * cos - o[0] * sin));
        *cells.entry(((due[0] / near) as i32, (due[1] / near) as i32)).or_default() += weight * (like(1.0, lies[1]) - like(0.0, lies[0]));
    }
    proof.votes = cells.values().sum::<f32>() / cells.values().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    proof.best = proof.best.max(proof.said).max(proof.still);
    proof
}

impl Proof {
    /// `clear`: how much better ours has to lie.
    pub fn verdict(&self, clear: f32) -> Verdict {
        let more = self.said - self.still;
        if more > clear && self.votes > 1.2 && self.best - self.said < 0.03 {
            Verdict::Borne
        } else if more < -0.02 {
            Verdict::Against
        } else {
            Verdict::Unclear
        }
    }
}

/// The points say what changed; how much, they often say too small. That the pictures know better: the amount with which
/// ours, moved back, lies best on theirs, from half to twice what the points say.
fn amount(theirs: &Edges, ours: &Edges, analysis: &Analysis, members: &[usize], change: &Change, turn: f32) -> Change {
    let by = theirs.by;
    let near = theirs.h as f32 * 0.018;
    let at: Vec<Spot> = members.iter().map(|&i| analysis.points[i].theirs.map(|v| v * by)).collect();
    let end = |c: usize, high: bool| at.iter().map(|p| p[c]).fold(if high { f32::MIN } else { f32::MAX }, if high { f32::max } else { f32::min });
    let (low, high) = ([end(0, false) - near, end(1, false) - near], [end(0, true) + near, end(1, true) + near]);
    let step = 2.0f32.max(((high[0] - low[0]) * (high[1] - low[1]) / 3000.0).sqrt());
    let mut spots: Vec<(Spot, Spot, [f32; 2], f32)> = Vec::new();
    for j in 0..=((high[1] - low[1]) / step) as usize {
        for i in 0..=((high[0] - low[0]) / step) as usize {
            let p = [low[0] + i as f32 * step, low[1] + j as f32 * step];
            let nearest = at.iter().map(|q| distance(*q, p)).fold(f32::MAX, f32::min);
            if let Some(way) = theirs.at(p[0], p[1]).filter(|_| nearest < 1.5 * near) {
                let full = p.map(|v| v / by);
                spots.push((full, analysis.due(full), way, (-(nearest / near).powi(2)).exp()));
            }
        }
    }
    let (sin, cos) = (2.0 * turn).sin_cos();
    let lies = |change: &Change| {
        let (mut both, mut a, mut b) = (0f32, 1e-6f32, 1e-6f32);
        for (p, due, way, weight) in &spots {
            let off = change.off(*p);
            if let Some(o) = ours.at((due[0] + off[0]) * by, (due[1] + off[1]) * by) {
                let o = [o[0] * cos + o[1] * sin, o[1] * cos - o[0] * sin];
                both += weight * (way[0] * o[0] + way[1] * o[1]);
                a += weight * (way[0] * way[0] + way[1] * way[1]);
                b += weight * (o[0] * o[0] + o[1] * o[1]);
            }
        }
        both / (a * b).sqrt()
    };
    let mut now = change.clone();
    let part = |change: &mut Change, n: usize, by: f32, add: f32| match n {
        0 => change.shift[0] = change.shift[0] * by + add,
        1 => change.shift[1] = change.shift[1] * by + add,
        2 => change.grown[0] *= by,
        3 => change.grown[1] *= by,
        _ => change.turn *= by,
    };
    for _ in 0..2 {
        for n in [2, 3, 4, 0, 1] {
            let start = [change.shift[0], change.shift[1], change.grown[0], change.grown[1], change.turn][n];
            // A move of next to nothing has no amount to take a part of.
            let scaled = start != 0.0 && (n >= 2 || start.abs() >= analysis.tolerance);
            let tries: Vec<(f32, f32)> = if scaled {
                (0..=12).map(|k| (0.5 + k as f32 * 0.125, 0.0)).collect()
            } else if n < 2 {
                (-4..=4).map(|k| (1.0, k as f32 * 0.25 * analysis.tolerance)).collect()
            } else {
                continue;
            };
            let tried: Vec<(f32, Change)> = tries.iter().map(|&(by, add)| {
                let mut with = now.clone();
                match n {
                    0 | 1 => with.shift[n] = start,
                    2 | 3 => with.grown[n - 2] = start,
                    _ => with.turn = start,
                }
                part(&mut with, n, by, add);
                // What the points say stands where the pictures hardly mind.
                let far = if scaled { by - 1.0 } else { add / analysis.tolerance };
                (lies(&with) - 0.03 * far * far, with)
            }).collect();
            if let Some(best) = tried.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
                now = best.1;
            }
        }
    }
    now.settled(analysis.tolerance)
}

/// What the points say and the pictures bear out.
pub fn checked(pairs: &[Pair], theirs: &Picture, ours: &Picture) -> Analysis {
    let (w, h) = (theirs.w as f32, theirs.h as f32);
    let mut analysis = analyse(pairs, w, h);
    if analysis.camera.is_none() && analysis.places.is_empty() {
        return analysis;
    }
    let size = (theirs.w, theirs.h);
    let (theirs, ours) = std::thread::scope(|scope| {
        let theirs = scope.spawn(|| Edges::of(theirs, size));
        let ours = Edges::of(ours, size);
        (theirs.join().unwrap_or_else(|why| std::panic::resume_unwind(why)), ours)
    });
    if let Some(camera) = analysis.camera {
        let near: Vec<(Spot, Spot, Spot)> = analysis.points.iter().filter(|p| p.off[0].hypot(p.off[1]) < h * 0.012).map(|p| {
            let due = camera.carry(p.theirs);
            (p.theirs, p.theirs, [due[0] - p.theirs[0], due[1] - p.theirs[1]])
        }).collect();
        if prove(&theirs, &ours, &near, camera.tilt.to_radians()).verdict(0.02) != Verdict::Borne {
            analysis = analyse_still(pairs, w, h);
            analysis.unsure_camera = Some(camera);
        }
    }
    let turn = analysis.camera.map_or(0.0, |c| c.tilt.to_radians());
    analysis.settle(&Both { theirs, ours, turn });
    analysis
}

/// The two pictures, and by how many radians all of ours is turned.
struct Both {
    theirs: Edges,
    ours: Edges,
    turn: f32,
}

impl Both {
    fn prove(&self, a: &Analysis, said: &[Said]) -> Proof {
        let points: Vec<(Spot, Spot, Spot)> = said.iter().map(|&(i, off)| (a.points[i].theirs, a.due(a.points[i].theirs), off)).collect();
        prove(&self.theirs, &self.ours, &points, self.turn)
    }
}

impl Pictures for Both {
    fn judge(&self, a: &Analysis, said: &[Said]) -> Verdict {
        self.prove(a, said).verdict(if said.len() < 8 { 0.05 } else { 0.02 })
    }

    fn denied(&self, a: &Analysis, said: &[Said]) -> Vec<usize> {
        // Where all of it together is beyond doubt, a point alone that sees only the nearest edge says nothing.
        let whole = self.prove(a, said);
        if whole.said - whole.still > 0.2 {
            return Vec::new();
        }
        // Each point by itself: where ours clearly lies better moved otherwise, or not at all. One such is chance, some
        // together that want the same are not.
        let otherwise: Vec<(usize, Spot, Spot)> = said.iter().filter_map(|&(i, off)| {
            let far = off[0].hypot(off[1]);
            let proof = self.prove(a, &[(i, off)]);
            let at = a.points[i].theirs;
            if proof.still - proof.said > 0.1 {
                return Some((i, at, [0.0; 2]));
            }
            (proof.best > 0.5 && proof.best - proof.said > 0.1 && distance(proof.at, off) > a.tolerance.max(0.5 * far)).then_some((i, at, proof.at))
        }).collect();
        Some(alike(&otherwise, a.h)).filter(|group| group.len() >= 4).unwrap_or_default()
    }

    fn refine(&self, a: &Analysis, members: &[usize], change: &Change) -> Change {
        amount(&self.theirs, &self.ours, a, members, change, self.turn)
    }
}
