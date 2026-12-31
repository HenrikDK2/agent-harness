//! Where each place of ours is in theirs, for two pictures that show the same thing from about the same side. From coarse to
//! fine: every place of a grid looks around where the coarser step put it, and neighbours hold on to each other, so that a
//! place without a mark of its own follows and does not jump.

use crate::pixels::{each, rows, straight_at, Spot};
use crate::signs::{alike, halved, signs, strength, Sign, WAYS};
use std::sync::atomic::{AtomicBool, Ordering};

/// One step from coarse to fine.
#[derive(Clone, Debug)]
pub struct Step {
    /// The picture is halved this many times.
    pub halved: usize,
    /// Pixels of the halved picture from one place to the next, and how far each looks.
    pub apart: usize,
    pub reach: usize,
    /// Widths of the edges, and of the parts of the picture that are held against each other.
    pub edges: Vec<f32>,
    pub parts: Vec<f32>,
    /// How hard neighbours pull, and the most it costs to let go.
    pub pull: f32,
    pub most: f32,
    /// Without neighbours the choice is only a small way, and the field alone holds it together.
    pub alone: bool,
}

#[derive(Clone, Debug)]
pub struct How {
    pub steps: Vec<Step>,
    pub around: f32,
    pub floor: f32,
    /// How much a place full of edges in theirs is held back: 0 not at all, 0.5 wholly.
    pub busy: f32,
    /// Strength of ours at which a place speaks with half its voice.
    pub faint: f32,
    pub rounds: usize,
    /// How much worse a move may be and still be likely.
    pub warm: f32,
    /// How hard the field is to bend, and the bend, in pixels, from which it gives way.
    pub stiff: f32,
    pub gives: f32,
    /// How far, in pixels, a place may lie from the field before it loses its say.
    pub apart: f32,
    /// The rounds in which the field settles, each with `apart` this many times as wide.
    pub settle: &'static [f32],
}

impl Default for How {
    fn default() -> How {
        let step = |halved, apart, reach, parts: &[f32], pull, alone| Step { halved, apart, reach, edges: vec![1.0, 2.0], parts: parts.to_vec(), pull, most: 0.6, alone };
        How {
            steps: vec![step(2, 6, 12, &[5.0, 10.0], 0.02, false), step(1, 6, 8, &[4.0, 8.0], 0.03, false), step(1, 6, 4, &[3.0, 6.0], 0.03, true), step(0, 12, 5, &[5.0, 9.0], 0.03, true)],
            around: 12.0,
            floor: 0.03,
            busy: 0.5,
            faint: 0.02,
            rounds: 3,
            warm: 0.03,
            stiff: 10.0,
            gives: 1.0,
            apart: 3.0,
            settle: &[4.0, 3.0, 2.0, 1.5, 1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// A grid of moves, in pixels of the full square.
#[derive(Clone)]
pub struct Field {
    pub across: usize,
    /// Pixels of the full square from one place to the next.
    pub apart: f32,
    pub moves: Vec<Spot>,
}

impl Field {
    pub fn place(&self, i: usize) -> Spot {
        [i % self.across, i / self.across].map(|v| (v as f32 + 0.5) * self.apart - 0.5)
    }

    pub fn at(&self, p: Spot) -> Spot {
        straight_at(self.across, self.across, p.map(|v| (v + 0.5) / self.apart - 0.5), |i| self.moves[i])
    }
}

/// What one grid of places found, before anything is made of it.
#[derive(Clone)]
pub struct Found {
    pub field: Field,
    /// Of every place: its own word, how much of it the field took, how far the field bends there in pixels, how well its
    /// marks fit where the field put it, and how much better that is than anywhere else it looked.
    pub said: Vec<Said>,
    pub say: Vec<f32>,
    pub bend: Vec<f32>,
    pub fit: Vec<f32>,
    pub lead: Vec<f32>,
}

pub fn light(picture: &crate::picture::Picture) -> Vec<[f32; 3]> {
    picture.rgb.iter().map(|p| p.map(|v| (v as f32 / 255.0).sqrt())).collect()
}

/// Theirs drawn so that every place lies where it is in ours.
fn pulled(theirs: &[[f32; 3]], n: usize, by: impl Fn(Spot) -> Spot + Sync) -> Vec<[f32; 3]> {
    rows(n, n, || (), |y, row, _| row.iter_mut().enumerate().for_each(|(x, out)| {
        let p = [x as f32, y as f32];
        let m = by(p);
        *out = straight_at(n, n, [p[0] + m[0], p[1] + m[1]], |i| theirs[i]);
    }))
}

fn small(field: &[[f32; 3]], mut n: usize, times: usize) -> (Vec<[f32; 3]>, usize) {
    let mut out = field.to_vec();
    for _ in 0..times {
        out = halved(&out, n);
        n /= 2;
    }
    (out, n)
}

/// Shift, turn and size of the whole picture to begin with: of the few that lay the most marks of ours on marks of theirs,
/// the one from which a first loose match fits best.
pub fn whole(ours: &[[f32; 3]], theirs: &[[f32; 3]], n: usize, how: &How) -> [f32; 4] {
    let few = wholes(ours, theirs, n, how);
    if few.len() < 2 {
        return few.first().copied().unwrap_or([0.0; 4]);
    }
    let fits: Vec<f32> = few.iter().map(|&w| step(ours, theirs, n, &by_whole(w, n), &how.steps[0], how).fit.iter().sum()).collect();
    few[(0..few.len()).max_by(|&a, &b| fits[a].total_cmp(&fits[b])).unwrap_or(0)]
}

fn wholes(ours: &[[f32; 3]], theirs: &[[f32; 3]], n: usize, how: &How) -> Vec<[f32; 4]> {
    const TIMES: usize = 3;
    const REACH: isize = 11;
    let ((a, m), (b, _)) = (small(ours, n, TIMES), small(theirs, n, TIMES));
    let mine = signs(&a, m, 1.0, how.around / 2.0, how.floor);
    let other = signs(&b, m, 1.0, how.around / 2.0, how.floor);
    let asked: Vec<f32> = other.iter().map(strength).collect();
    let middle = (m as f32 - 1.0) / 2.0;
    let marks: Vec<(f32, f32, Sign)> = mine.iter().enumerate().filter(|(_, s)| strength(s) > 0.02).map(|(i, s)| ((i % m) as f32 - middle, (i / m) as f32 - middle, *s)).collect();
    let mut tries = Vec::new();
    for turn in -3..=3 {
        for size in -4..=4 {
            tries.push((turn as f32 * 1.5, size as f32 * 0.02));
        }
    }
    let shifts = (2 * REACH + 1) as usize;
    let best = each(tries.len(), |t| {
        let (turn, size) = tries[t];
        let (sin, cos) = turn.to_radians().sin_cos();
        let z = 1.0 + size;
        // The bins turn with the picture.
        let slide = turn / 180.0 * WAYS as f32;
        let mut sums = vec![(0.0f32, 0.0f32); shifts * shifts];
        for (x, y, s) in &marks {
            let (px, py) = ((cos * x - sin * y) * z + middle, (sin * x + cos * y) * z + middle);
            let (cx, cy) = (px.round() as isize, py.round() as isize);
            let turned: Sign = std::array::from_fn(|k| { let at = k as f32 - slide; let low = at.floor(); let u = at - low; let get = |i: f32| s[(i as isize).rem_euclid(WAYS as isize) as usize] as f32; (get(low) * (1.0 - u) + get(low + 1.0) * u) as i16 });
            for dy in -REACH..=REACH {
                for dx in -REACH..=REACH {
                    let (u, v) = (cx + dx, cy + dy);
                    if u < 0 || v < 0 || u >= m as isize || v >= m as isize {
                        continue;
                    }
                    let o = &other[v as usize * m + u as usize];
                    let sum = &mut sums[((dy + REACH) as usize) * shifts + (dx + REACH) as usize];
                    sum.0 += alike(&turned, o);
                    sum.1 += asked[v as usize * m + u as usize];
                }
            }
        }
        // The best place of every quarter of the shifts, so that a second one far from the first is not lost.
        let mut few = [(0.0f32, [0.0f32; 2]); 4];
        for (i, s) in sums.iter().enumerate() {
            let (x, y) = (i % shifts, i / shifts);
            let v = s.0 / (s.1 + 1.0).powf(how.busy);
            let held = &mut few[2 * (2 * y / shifts) + 2 * x / shifts];
            if v > held.0 {
                *held = (v, [x as f32 - REACH as f32, y as f32 - REACH as f32]);
            }
        }
        few
    });
    let by = (1 << TIMES) as f32;
    let mut all: Vec<(f32, [f32; 4])> = best.iter().enumerate().flat_map(|(t, few)| few.map(|(v, s)| (v, [s[0] * by, s[1] * by, tries[t].0, tries[t].1]))).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut few: Vec<[f32; 4]> = Vec::new();
    for (_, w) in all {
        // How far the two lie apart at the rim, in pixels.
        let apart = |o: &[f32; 4]| (w[0] - o[0]).hypot(w[1] - o[1]) + (w[2] - o[2]).to_radians().abs() * n as f32 / 3.0 + (w[3] - o[3]).abs() * n as f32 / 3.0;
        if few.iter().all(|o| apart(o) > 0.04 * n as f32) {
            few.push(w);
            if few.len() == 3 {
                break;
            }
        }
    }
    few
}

pub fn by_whole(w: [f32; 4], n: usize) -> impl Fn(Spot) -> Spot + Sync + Clone {
    let middle = (n as f32 - 1.0) / 2.0;
    let (sin, cos) = w[2].to_radians().sin_cos();
    let z = 1.0 + w[3];
    move |p: Spot| {
        let (x, y) = (p[0] - middle, p[1] - middle);
        [(cos * x - sin * y) * z - x + w[0], (sin * x + cos * y) * z - y + w[1]]
    }
}

/// How well each place of ours fits each move, held together by the neighbours.
pub fn step(ours: &[[f32; 3]], theirs: &[[f32; 3]], n: usize, start: &(impl Fn(Spot) -> Spot + Sync), step: &Step, how: &How) -> Found {
    let drawn = pulled(theirs, n, start);
    let ((a, m), (b, _)) = (small(ours, n, step.halved), small(&drawn, n, step.halved));
    let across = m / step.apart;
    let labels = 2 * step.reach + 1;
    let around = how.around * 2.0 / (1 << step.halved) as f32;
    let layers: Vec<(Vec<Sign>, Vec<Sign>)> = step.edges.iter().map(|&s| (signs(&a, m, s, around, how.floor), signs(&b, m, s, around, how.floor))).collect();
    let costs = costs(&layers, m, across, step, how);
    let together = (!step.alone).then(|| held_together(&costs, across, labels, step.pull, step.most, how.rounds));
    let held = together.as_ref().unwrap_or(&costs);
    let by = (1 << step.halved) as f32;
    let mut field = Field { across, apart: step.apart as f32 * by, moves: Vec::new() };
    let said: Vec<Said> = each(across * across, |i| {
        let first = start(field.place(i));
        let middle = if step.alone { [0.0; 2] } else { lowest(&held[i], labels) };
        let mut said = likely(&costs[i], labels, middle, if step.alone { step.reach as f32 / 2.0 } else { 2.0 }, how.warm);
        said.to = [first[0] + said.to[0] * by, first[1] + said.to[1] * by];
        said.sure = said.sure.map(|v| v / (by * by));
        said
    });
    // From where the neighbours left each place, so that a part that moves by itself does so from the beginning.
    let begin: Vec<Spot> = (0..across * across).map(|i| {
        let first = start(field.place(i));
        let own = together.as_ref().map_or([0.0; 2], |held| lowest(&held[i], labels));
        [first[0] + own[0] * by, first[1] + own[1] * by]
    }).collect();
    let (moves, say, bend) = settled(&said, begin, across, how, if step.halved == 0 { &[4.0, 3.0, 2.0, 1.5, 1.0, 1.0, 1.0, 1.0] } else { how.settle });
    field.moves = moves;
    // Two edges' widths away is another place.
    let other = (2.0 * step.edges[0]).max(4.0 / by);
    let judged = each(across * across, |i| {
        let (first, now) = (start(field.place(i)), field.moves[i]);
        let at = [(now[0] - first[0]) / by, (now[1] - first[1]) / by];
        let reach = step.reach as f32;
        let own = straight_at(labels, labels, [at[0] + reach, at[1] + reach], |l| [held[i][l]])[0];
        let rest = held[i].iter().enumerate().filter(|(l, _)| (((l % labels) as f32 - reach - at[0]).powi(2) + ((l / labels) as f32 - reach - at[1]).powi(2)) > other * other).map(|c| *c.1).fold(f32::MAX, f32::min);
        let raw = straight_at(labels, labels, [at[0] + reach, at[1] + reach], |l| [costs[i][l]])[0];
        (-raw, (rest - own).clamp(-1.0, 1.0))
    });
    Found { field, said, say, bend, fit: judged.iter().map(|j| j.0).collect(), lead: judged.iter().map(|j| j.1).collect() }
}

/// One place's own word: the move, and how sure it is of it across, both, and down (a matrix, 1 / pixels squared).
#[derive(Clone, Copy, Debug)]
pub struct Said {
    pub to: Spot,
    pub sure: [f32; 3],
}

/// The middle and the spread of the moves that are about as good as the best near `middle`. Along a straight edge many
/// are, so there it says little; across it, much.
fn likely(costs: &[f32], labels: usize, middle: Spot, wide: f32, warm: f32) -> Said {
    let reach = (labels / 2) as f32;
    let low = costs.iter().copied().fold(f32::MAX, f32::min);
    let mut sums = [0.0f64; 6];
    for (i, c) in costs.iter().enumerate() {
        let (x, y) = ((i % labels) as f32 - reach, (i / labels) as f32 - reach);
        let far = ((x - middle[0]).powi(2) + (y - middle[1]).powi(2)) / (2.0 * wide * wide);
        let w = (-(c - low) / warm - far).exp() as f64;
        for (s, v) in sums.iter_mut().zip([1.0, x as f64, y as f64, (x * x) as f64, (x * y) as f64, (y * y) as f64]) {
            *s += w * v;
        }
    }
    let n = sums[0] + 1e-30;
    let (x, y) = (sums[1] / n, sums[2] / n);
    let (xx, xy, yy) = (sums[3] / n - x * x + 0.05, sums[4] / n - x * y, sums[5] / n - y * y + 0.05);
    let d = xx * yy - xy * xy;
    // Less what looking only near the middle made of it.
    let own = 1.0 / (wide * wide) as f64;
    let (a, b, c) = (yy / d - own, -xy / d, xx / d - own);
    // Never surer than nothing in any direction.
    let (half, turn) = ((a + c) / 2.0, (((a - c) / 2.0).powi(2) + b * b).sqrt());
    let (high, less) = ((half + turn).max(0.0), (half - turn).max(0.0));
    let (u, v) = if turn < 1e-12 { (1.0, 0.0) } else { ((a - c) / 2.0 / turn, b / turn) };
    let (m, k) = ((high + less) / 2.0, (high - less) / 2.0);
    // The middle without the pull of where it looked.
    let sure = [m + k * u, k * v, m - k * u];
    let (px, py) = (x / d * yy - y / d * xy - own * middle[0] as f64, y / d * xx - x / d * xy - own * middle[1] as f64);
    let e = 1e-3;
    let (sa, sb, sc) = (sure[0] + e, sure[1], sure[2] + e);
    let sd = sa * sc - sb * sb;
    let to = [((px + e * middle[0] as f64) * sc - (py + e * middle[1] as f64) * sb) / sd, ((py + e * middle[1] as f64) * sa - (px + e * middle[0] as f64) * sb) / sd];
    let held = |v: f64, c: usize| (v as f32).clamp(middle[c] - 2.0 * wide, middle[c] + 2.0 * wide);
    Said { to: [held(to[0], 0), held(to[1], 1)], sure: sure.map(|v| v as f32) }
}

/// The field that lies nearest to what all places say and bends least. Even stretching and turning cost nothing; where the
/// thing has parts that move by themselves it gives way.
/// `moves`: where it begins; what is broken there may stay so.
/// `near`: from forgiving to strict, how far a place may lie from it, round by round.
fn settled(said: &[Said], mut moves: Vec<Spot>, g: usize, how: &How, near: &[f32]) -> (Vec<Spot>, Vec<f32>, Vec<f32>) {
    // Three in a row, across and down, and the four of a square: (places, factors).
    let mut bends: Vec<([usize; 4], [f32; 4])> = Vec::new();
    for y in 0..g {
        for x in 0..g {
            let i = y * g + x;
            if x > 0 && x + 1 < g { bends.push(([i - 1, i, i + 1, i], [1.0, -2.0, 1.0, 0.0])) }
            if y > 0 && y + 1 < g { bends.push(([i - g, i, i + g, i], [1.0, -2.0, 1.0, 0.0])) }
            if x + 1 < g && y + 1 < g { bends.push(([i, i + 1, i + g, i + g + 1], [1.4, -1.4, -1.4, 1.4])) }
        }
    }
    let given = |moves: &[Spot]| -> Vec<f32> {
        bends.iter().map(|(at, by)| {
            let mut sum = [0.0f32; 2];
            for (i, f) in at.iter().zip(by) { sum[0] += f * moves[*i][0]; sum[1] += f * moves[*i][1]; }
            how.stiff / (1.0 + (sum[0] * sum[0] + sum[1] * sum[1]) / (how.gives * how.gives)).powi(2)
        }).collect()
    };
    let mut hold = given(&moves);
    let mut say = vec![1.0f32; said.len()];
    for (round, near) in near.iter().enumerate() {
        let apply = |m: &[Spot], out: &mut Vec<Spot>| {
            for ((o, s), (p, w)) in out.iter_mut().zip(said).zip(m.iter().zip(&say)) {
                let [a, b, c] = s.sure.map(|v| v * w + 1e-7);
                *o = [a * p[0] + b * p[1], b * p[0] + c * p[1]];
            }
            for ((at, by), h) in bends.iter().zip(&hold) {
                let mut sum = [0.0f32; 2];
                for (i, f) in at.iter().zip(by) { sum[0] += f * m[*i][0]; sum[1] += f * m[*i][1]; }
                for (i, f) in at.iter().zip(by) { out[*i][0] += h * f * sum[0]; out[*i][1] += h * f * sum[1]; }
            }
        };
        let right: Vec<Spot> = said.iter().zip(&say).map(|(s, w)| { let [a, b, c] = s.sure.map(|v| v * w + 1e-7); [a * s.to[0] + b * s.to[1], b * s.to[0] + c * s.to[1]] }).collect();
        let mut under: Vec<Spot> = said.iter().zip(&say).map(|(s, w)| [s.sure[0] * w + 1e-7, s.sure[2] * w + 1e-7]).collect();
        for ((at, by), h) in bends.iter().zip(&hold) {
            for (i, f) in at.iter().zip(by) { under[*i][0] += h * f * f; under[*i][1] += h * f * f; }
        }
        solve(&apply, &right, &under, &mut moves, if round == 0 { 400 } else { 120 });
        let near = how.apart * near;
        for ((w, s), m) in say.iter_mut().zip(said).zip(&moves) {
            // Only the miss in the directions it is sure of counts.
            let (x, y) = (s.to[0] - m[0], s.to[1] - m[1]);
            let miss = s.sure[0] * x * x + 2.0 * s.sure[1] * x * y + s.sure[2] * y * y;
            let most = s.sure[0] + s.sure[2] + 1e-9;
            *w = 1.0 / (1.0 + miss / most / (near * near)).powi(2);
        }
        hold = given(&moves);
    }
    let mut bend = vec![0.0f32; g * g];
    for (at, by) in &bends {
        let sum: Spot = std::array::from_fn(|c| at.iter().zip(by).map(|(i, f)| f * moves[*i][c]).sum());
        for i in at { bend[*i] = bend[*i].max(sum[0].hypot(sum[1])) }
    }
    (moves, say, bend)
}

/// Conjugate gradients, begun at `x`.
fn solve(apply: &dyn Fn(&[Spot], &mut Vec<Spot>), right: &[Spot], under: &[Spot], x: &mut [Spot], most: usize) {
    let dot = |a: &[Spot], b: &[Spot]| a.iter().zip(b).map(|(a, b)| (a[0] * b[0] + a[1] * b[1]) as f64).sum::<f64>();
    let mut way = vec![[0.0f32; 2]; x.len()];
    apply(x, &mut way);
    let mut rest: Vec<Spot> = right.iter().zip(&way).map(|(r, a)| [r[0] - a[0], r[1] - a[1]]).collect();
    let eased = |r: &[Spot]| -> Vec<Spot> { r.iter().zip(under).map(|(r, u)| [r[0] / u[0], r[1] / u[1]]).collect() };
    let mut z = eased(&rest);
    let mut p = z.clone();
    let mut rz = dot(&rest, &z);
    let begun = rz.max(1e-12);
    for _ in 0..most {
        if rz <= begun * 1e-8 {
            break;
        }
        apply(&p, &mut way);
        let a = (rz / dot(&p, &way).max(1e-30)) as f32;
        for i in 0..x.len() {
            for c in 0..2 { x[i][c] += a * p[i][c]; rest[i][c] -= a * way[i][c]; }
        }
        z = eased(&rest);
        let next = dot(&rest, &z);
        let b = (next / rz) as f32;
        rz = next;
        for i in 0..p.len() {
            for c in 0..2 { p[i][c] = z[i][c] + b * p[i][c]; }
        }
    }
}

/// The lowest place of a square of costs, between the labels too.
pub fn lowest(costs: &[f32], labels: usize) -> Spot {
    let i = costs.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |b| b.0);
    let (x, y) = (i % labels, i / labels);
    let between = |at: usize, by: usize| {
        if at == 0 || at + 1 == labels {
            return 0.0;
        }
        let (l, m, r) = (costs[i - by], costs[i], costs[i + by]);
        let bend = l - 2.0 * m + r;
        if bend <= 1e-9 { 0.0 } else { ((l - r) / (2.0 * bend)).clamp(-0.5, 0.5) }
    };
    let reach = (labels / 2) as f32;
    [x as f32 - reach + between(x, 1), y as f32 - reach + between(y, labels)]
}

/// The weights of a wide bell around each place, along one side.
struct Bell {
    from: Vec<usize>,
    weights: Vec<Vec<f32>>,
}

impl Bell {
    fn new(m: usize, across: usize, apart: usize, sigma: f32) -> Bell {
        let wide = (sigma * 2.5).ceil() as isize;
        let (from, weights) = (0..across).map(|i| {
            let middle = (i as f32 + 0.5) * apart as f32 - 0.5;
            let low = (middle.round() as isize - wide).max(0) as usize;
            let high = ((middle.round() as isize + wide) as usize).min(m - 1);
            (low, (low..=high).map(|x| (-(x as f32 - middle).powi(2) / (2.0 * sigma * sigma)).exp()).collect::<Vec<f32>>())
        }).unzip();
        Bell { from, weights }
    }
}

/// What each place's part of ours costs at each move: how little of its marks lie on marks of theirs that run the same way.
fn costs(layers: &[(Vec<Sign>, Vec<Sign>)], m: usize, across: usize, step: &Step, how: &How) -> Vec<Vec<f32>> {
    let labels = 2 * step.reach + 1;
    let all = labels * labels;
    // The parts are many times wider than these blocks, so blocks are summed first.
    let block = if step.apart % 3 == 0 && step.parts.iter().all(|&s| s >= 4.5) { 3 } else if step.apart % 2 == 0 && step.parts.iter().all(|&s| s >= 3.0) { 2 } else { 1 };
    let k = across * step.apart / block;
    let bells: Vec<Bell> = step.parts.iter().map(|&s| Bell::new(k, across, step.apart / block, s / block as f32)).collect();
    let layers: Vec<_> = layers.iter().map(|(a, b)| (a, b, a.iter().map(strength).collect::<Vec<f32>>(), b.iter().map(strength).collect::<Vec<f32>>())).collect();
    let sets = layers.len() * bells.len();
    // One row of blocks after the other: for each set and place across, at every move, what lies on marks that run the same
    // way and what lies on any; and the marks of ours that asked.
    let one = 2 * all + 1;
    let lines: Vec<f32> = rows(sets * across * one, k, || vec![0.0f32; k * one], |row, out: &mut [f32], sums| {
        for (n, (mine, theirs, asks, busy)) in layers.iter().enumerate() {
            sums.fill(0.0);
            for y in row * block..(row + 1) * block {
                for x in 0..k * block {
                    let ask = asks[y * m + x];
                    // Only marks of ours ask.
                    if ask < 1e-4 {
                        continue;
                    }
                    let sign = &mine[y * m + x];
                    let (both, rest) = sums[x / block * one..][..one].split_at_mut(all);
                    let (any, asked) = rest.split_at_mut(all);
                    asked[0] += ask;
                    for l in 0..labels {
                        let v = (y + l).saturating_sub(step.reach).min(m - 1) * m;
                        let (both, any) = (&mut both[l * labels..][..labels], &mut any[l * labels..][..labels]);
                        if x >= step.reach && x + step.reach < m {
                            let from = v + x - step.reach;
                            for ((b, a), (q, s)) in both.iter_mut().zip(any).zip(theirs[from..][..labels].iter().zip(&busy[from..][..labels])) {
                                *b += alike(sign, q);
                                *a += s;
                            }
                        } else {
                            for (d, (b, a)) in both.iter_mut().zip(any).enumerate() {
                                let at = v + (x + d).saturating_sub(step.reach).min(m - 1);
                                *b += alike(sign, &theirs[at]);
                                *a += busy[at];
                            }
                        }
                    }
                }
            }
            for (h, bell) in bells.iter().enumerate() {
                let out = &mut out[(n * bells.len() + h) * across * one..][..across * one];
                for (i, out) in out.chunks_exact_mut(one).enumerate() {
                    for (t, w) in bell.weights[i].iter().enumerate() {
                        more(out, &sums[(bell.from[i] + t) * one..][..one], *w);
                    }
                }
            }
        }
    });
    let share = 1.0 / sets as f32;
    each(across, |j| {
        let mut sum = vec![0.0f32; one];
        (0..across).map(|i| {
            let mut out = vec![0.0f32; all];
            for set in 0..sets {
                let h = set % bells.len();
                sum.fill(0.0);
                for (t, w) in bells[h].weights[j].iter().enumerate() {
                    more(&mut sum, &lines[((bells[h].from[j] + t) * sets * across + set * across + i) * one..][..one], *w);
                }
                let e = sum[2 * all];
                let faint = how.faint * 2.0 * std::f32::consts::PI * step.parts[h] * step.parts[h];
                let by = share / (e + 1e-6).sqrt() * e / (e + faint);
                let least = 0.05 * e + 1e-6;
                let (both, any) = sum[..2 * all].split_at(all);
                if how.busy == 0.5 {
                    out.iter_mut().zip(both.iter().zip(any)).for_each(|(o, (b, a))| *o -= by * b / (a + least).sqrt());
                } else {
                    out.iter_mut().zip(both.iter().zip(any)).for_each(|(o, (b, a))| *o -= by * b / (a + least).powf(how.busy));
                }
            }
            out
        }).collect::<Vec<_>>()
    }).into_iter().flatten().collect()
}

fn more(to: &mut [f32], from: &[f32], by: f32) {
    to.iter_mut().zip(from).for_each(|(t, f)| *t += by * f);
}

/// The least of costs + pull * way², over one line of labels at a time. `pull` ends where letting go is cheaper.
fn spread(costs: &mut [f32], spare: &mut [f32], labels: usize, pull: &[f32]) {
    spare.fill(f32::MAX);
    for (line, out) in costs.chunks_exact(labels).zip(spare.chunks_exact_mut(labels)) {
        for (d, p) in pull.iter().enumerate() {
            out[..labels - d].iter_mut().zip(&line[d..]).for_each(|(o, l)| *o = o.min(l + p));
            out[d..].iter_mut().zip(line).for_each(|(o, l)| *o = o.min(l + p));
        }
    }
    costs.fill(f32::MAX);
    for y in 0..labels {
        for z in (y + 1).saturating_sub(pull.len())..(y + pull.len()).min(labels) {
            let p = pull[y.abs_diff(z)];
            let (from, to) = (&spare[z * labels..(z + 1) * labels], &mut costs[y * labels..(y + 1) * labels]);
            for (t, f) in to.iter_mut().zip(from) {
                *t = t.min(f + p);
            }
        }
    }
}

/// Each place's costs with what all the others say through its neighbours.
fn held_together(costs: &[Vec<f32>], g: usize, labels: usize, pull: f32, most: f32, rounds: usize) -> Vec<Vec<f32>> {
    let all = labels * labels;
    let way: Vec<f32> = (0..labels).map(|d| pull * (d * d) as f32).take_while(|&p| p < most).collect();
    // Along rows by [row][column], along columns by [column][row]: what arrives from before and from behind.
    let mut rows = vec![(vec![0.0f32; g * all], vec![0.0f32; g * all]); g];
    let mut columns = rows.clone();
    let line = |across: &[(Vec<f32>, Vec<f32>)], which: usize, at: &(dyn Fn(usize) -> usize + Sync)| {
        let own: Vec<Vec<f32>> = (0..g).map(|k| {
            let (f, b) = (&across[k].0[which * all..(which + 1) * all], &across[k].1[which * all..(which + 1) * all]);
            costs[at(k)].iter().zip(f).zip(b).map(|((c, f), b)| c + f + b).collect()
        }).collect();
        let (mut before, mut behind) = (vec![0.0f32; g * all], vec![0.0f32; g * all]);
        let (mut say, mut spare) = (vec![0.0f32; all], vec![0.0f32; all]);
        let mut pass = |out: &mut [f32], order: &mut dyn Iterator<Item = (usize, usize)>| {
            for (from, to) in order {
                for l in 0..all {
                    say[l] = own[from][l] + out[from * all + l];
                }
                let low = say.iter().copied().fold(f32::MAX, f32::min);
                spread(&mut say, &mut spare, labels, &way);
                for l in 0..all {
                    out[to * all + l] = (say[l] - low).min(most);
                }
            }
        };
        pass(&mut before, &mut (0..g - 1).map(|k| (k, k + 1)));
        pass(&mut behind, &mut (1..g).rev().map(|k| (k, k - 1)));
        (before, behind)
    };
    for _ in 0..rounds {
        rows = each(g, |y| line(&columns, y, &|x| y * g + x));
        columns = each(g, |x| line(&rows, x, &|y| y * g + x));
    }
    each(g * g, |i| {
        let (x, y) = (i % g, i / g);
        let (r, c) = (&rows[y], &columns[x]);
        (0..all).map(|l| costs[i][l] + r.0[x * all + l] + r.1[x * all + l] + c.0[y * all + l] + c.1[y * all + l]).collect()
    })
}

/// The moves of all of `ours` into `theirs`, both squares of `n`, from coarse to fine.
/// `None` where it was told to stop.
pub fn matched(ours: &[[f32; 3]], theirs: &[[f32; 3]], n: usize, first: [f32; 4], how: &How, stop: &AtomicBool) -> Option<Vec<Found>> {
    let start = by_whole(first, n);
    let mut all: Vec<Found> = Vec::new();
    for s in &how.steps {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let next = match all.last() {
            None => step(ours, theirs, n, &start, s, how),
            Some(f) => step(ours, theirs, n, &|p| f.field.at(p), s, how),
        };
        all.push(next);
    }
    Some(all)
}
