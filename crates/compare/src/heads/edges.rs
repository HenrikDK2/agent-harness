//! The jaw, where the fitted head lies 1 to 2.5 % off the picture itself: each point of its line is first pulled onto the
//! edge in ours, that edge is then looked for in theirs, and each point says how likely it is wrong.
//!
//! All weights were learned on made-up heads with lines pushed off as far as they lie on real pictures, and judged on other
//! heads. Offsets are in percent of the height of the head.

use super::{across, best_path, plus, softened, Seen};
use crate::pixels::{each, straight_at, Spot};

/// The weights, as in the file.
#[derive(Default)]
pub struct Rules {
    /// Which edge across the jaw line is the outline of the face: one for each of `SIGNS`.
    pub edge: Vec<f32>,
    /// Theirs: the outline, the same colours as ours, the same strength, far from ours.
    pub same: Vec<f32>,
    /// How likely a point of the jaw is off: the base, then one for each thing about it.
    pub jaw: Vec<f32>,
}

/// One point: where it is in ours and in theirs, and how likely the move is wrong.
pub struct Edge {
    pub ours: Spot,
    pub theirs: Spot,
    pub risk: f32,
}

fn logistic(rule: &[f32], signs: &[f32]) -> f32 {
    1.0 / (1.0 + (-(rule[0] + rule[1..].iter().zip(signs).map(|(w, v)| w * v).sum::<f32>())).exp())
}

/// The logarithms of the chances that these scores give.
fn chances(scores: &mut [f32]) {
    let top = scores.iter().copied().fold(f32::MIN, f32::max);
    let sum = scores.iter().map(|v| (v - top).exp()).sum::<f32>().ln();
    scores.iter_mut().for_each(|v| *v -= top + sum);
}

fn most(scores: &[f32]) -> usize {
    (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0)
}

/// Lightness and colours at `count` places along a way through `p`, the colours weighed as the weights were learned.
fn row(seen: &Seen, p: Spot, way: Spot, from: f32, step: f32, count: usize, unit: f32) -> impl Iterator<Item = [f32; 3]> + '_ {
    (0..count).map(move |k| {
        let [l, a, b] = straight_at(seen.w, seen.h, plus(p, way, (from + step * k as f32) * unit), |i| seen.lab[i]);
        [l, a * 1.3, b * 1.3]
    })
}

fn norm(v: &[f32]) -> f32 {
    v.iter().map(|v| v * v).sum::<f32>().sqrt()
}

/// `i` of a row of `n`, beyond its ends mirrored.
fn mirrored(i: isize, n: usize) -> usize {
    let last = n as isize - 1;
    if last <= 0 {
        return 0;
    }
    let i = i.rem_euclid(2 * last);
    i.min(2 * last - i) as usize
}

// ---- the jaw

const STEP: f32 = 0.12;
/// Places across the line that may be its edge, from -3.6 to 3.6, and the samples that are taken for them.
const PLACES: usize = 61;
const SAMPLES: usize = 91;
/// Samples before the first place.
const BEFORE: usize = 15;
/// What a place is judged by.
pub const SIGNS: usize = 32;
/// Half the samples that are compared between ours and theirs.
const HALF: usize = 13;
const WINDOW: usize = 2 * HALF + 1;
const WIDE: usize = PLACES + 2 * HALF;

fn place(k: usize) -> f32 {
    STEP * k as f32 - 3.6
}

/// How well each place across the line, at each point, looks like the outline of a face. `out`: the way out of the head.
fn outlines(weight: &[f32], seen: &Seen, line: &[Spot], out: &[Spot], unit: f32) -> Vec<[f32; PLACES]> {
    let raw: Vec<[[f32; 3]; SAMPLES]> = each(line.len(), |i| {
        let mut all = [[0.0; 3]; SAMPLES];
        row(seen, line[i], out[i], -(3.6 + 1.8), STEP, SAMPLES, unit).zip(&mut all).for_each(|(v, to)| *to = v);
        all
    });
    let flat: Vec<[f32; 3 * SAMPLES]> = raw.iter().map(|r| std::array::from_fn(|i| r[i / 3][i % 3])).collect();
    let soft = softened(&flat, 1.5);
    // The colour of the skin well inside, steady along the line.
    let inside: Vec<[f32; 3]> = soft.iter().map(|r| std::array::from_fn(|c| (0..10).map(|k| r[3 * k + c]).sum::<f32>() / 10.0)).collect();
    let inside = softened(&inside, 6.0);
    each(line.len(), |i| {
        let colour = |k: usize| -> [f32; 3] { std::array::from_fn(|c| soft[i][3 * k + c]) };
        let mut change = [[0.0f32; 3]; SAMPLES];
        for k in 1..SAMPLES - 1 {
            change[k] = std::array::from_fn(|c| (colour(k + 1)[c] - colour(k - 1)[c]) / (2.0 * STEP));
        }
        let strong: [f32; SAMPLES] = std::array::from_fn(|k| norm(&change[k]));
        let edge: [f32; SAMPLES] = std::array::from_fn(|k| strong[k] / (strong[k] + 8.0));
        let mut crossed = [0.0; SAMPLES];
        let mut sum = 0.0;
        for k in 0..SAMPLES {
            sum += edge[k] * STEP;
            crossed[k] = sum;
        }
        let shape: [[f32; 3]; SAMPLES] = std::array::from_fn(|k| std::array::from_fn(|c| (-1..=1).map(|d| change[mirrored(k as isize + d, SAMPLES)][c]).sum::<f32>() / 3.0));
        let around: [f32; SAMPLES] = std::array::from_fn(|k| ((-20..=20).map(|d| strong[mirrored(k as isize + d, SAMPLES)].powi(2)).sum::<f32>() / 41.0).sqrt() + 3.0);
        let mean = |a: usize, b: usize| -> [f32; 3] { std::array::from_fn(|c| (a + 1..=b).map(|k| soft[i][3 * k + c]).sum::<f32>() / (b - a) as f32) };
        let top = (BEFORE..BEFORE + PLACES).map(|k| edge[k]).fold(0.0, f32::max) + 0.02;
        std::array::from_fn(|at| {
            let k = BEFORE + at;
            let (inner, outer) = (mean(k - 11, k - 3), mean(k + 3, k + 11));
            let from = |v: [f32; 3]| { let d = norm(&std::array::from_fn::<f32, 3, _>(|c| v[c] - inside[i][c])); d / (d + 12.0) };
            let mut signs = [0.0; SIGNS];
            signs[..9].copy_from_slice(&[edge[k], edge[k] / top, crossed[k - 3] - crossed[0], from(inner), from(outer), ((inner[0] - outer[0]) / 12.0).tanh(), place(at).powi(2) / 10.0, 3.0 * (edge[k] - 0.5 * (edge[k - 3] + edge[k + 3])), from(outer) - from(inner)]);
            // How light and colour change at places around it, against the strongest of the row.
            for (n, off) in [-12isize, -9, -6, -4, -2, 0, 2, 4, 6, 9, 12].into_iter().enumerate() {
                let j = (k as isize + off).clamp(0, SAMPLES as isize - 1) as usize;
                signs[9 + 2 * n] = shape[j][0] / around[k];
                signs[10 + 2 * n] = norm(&shape[j][1..]) / around[k];
            }
            // A dark line between two lighter sides, as the shadow under a chin.
            signs[31] = ((colour(k - 6)[0].min(colour(k + 6)[0]) - colour(k)[0]) / 5.0).tanh();
            weight.iter().zip(signs).map(|(w, v)| w * v).sum()
        })
    })
}

/// How alike ours and theirs are at each place of theirs: in the change of all colours, and in how strong it is.
fn alike(seen: &[Seen; 2], ours: &[Spot], theirs: &[Spot], out: &[Spot], unit: f32) -> [Vec<[f32; PLACES]>; 2] {
    let changes = |seen: &Seen, p: Spot, way: Spot, from: f32, count: usize| {
        let colours: Vec<[f32; 3]> = row(seen, p, way, from, STEP, count, unit).collect();
        (0..count).map(|k| if k == 0 || k + 1 == count { [0.0; 3] } else { std::array::from_fn(|c| (colours[k + 1][c] - colours[k - 1][c]) / (2.0 * STEP)) }).collect::<Vec<[f32; 3]>>()
    };
    let bell: [f32; WINDOW] = std::array::from_fn(|k| (-((k as f32 - HALF as f32) * STEP).powi(2) / (2.0 * 0.8 * 0.8)).exp());
    let sum: f32 = bell.iter().sum();
    let bell = bell.map(|v| v / sum);
    // For each point, all colours and then only their strength: ours with itself, then at each place ours with theirs and theirs with itself.
    type Raw = [(f32, [f32; PLACES], [f32; PLACES]); 2];
    let raw: Vec<Raw> = each(ours.len(), |i| {
        let a = changes(&seen[0], ours[i], out[i], -(HALF as f32) * STEP, WINDOW);
        let b = changes(&seen[1], theirs[i], out[i], -(3.6 + 1.6), WIDE);
        let strength = |v: &[[f32; 3]]| v.iter().map(|v| [norm(v), 0.0, 0.0]).collect::<Vec<_>>();
        let (sa, sb) = (strength(&a), strength(&b));
        [(&a, &b, false), (&sa, &sb, true)].map(|(a, b, centre)| {
            let mean = |v: &[[f32; 3]]| -> f32 { if centre { v.iter().zip(bell).map(|(v, g)| v[0] * g).sum() } else { 0.0 } };
            let ma = mean(a);
            let aa = a.iter().zip(bell).map(|(v, g)| { let x = [v[0] - ma, v[1], v[2]]; (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]) * g }).sum();
            let (mut ab, mut bb) = ([0.0; PLACES], [0.0; PLACES]);
            for k in 0..PLACES {
                let part = &b[k..k + WINDOW];
                let mb = mean(part);
                bb[k] = part.iter().zip(bell).map(|(v, g)| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) * g).sum::<f32>() - mb * mb;
                ab[k] = a.iter().zip(part).zip(bell).map(|((a, b), g)| ((a[0] - ma) * b[0] + a[1] * b[1] + a[2] * b[2]) * g).sum();
            }
            (aa, ab, bb)
        })
    });
    let n = ours.len();
    [0, 1].map(|kind| {
        each(n, |i| {
            let near = || (-4..=4).map(|d| &raw[mirrored(i as isize + d, n)][kind]);
            let aa = near().map(|v| v.0).sum::<f32>() / 9.0;
            std::array::from_fn(|k| {
                let ab = near().map(|v| v.1[k]).sum::<f32>() / 9.0;
                let bb = near().map(|v| v.2[k]).sum::<f32>() / 9.0;
                ab / ((aa + 2.0) * (bb + 2.0)).max(1e-6).sqrt()
            })
        })
    })
}

/// How sure it is that the place is within half a percent of `at`.
fn near(scores: &[f32; PLACES], at: usize) -> f32 {
    let mut all = *scores;
    chances(&mut all);
    (0..PLACES).filter(|&k| (place(k) - place(at)).abs() <= 0.5).map(|k| all[k].exp()).sum()
}

fn along(values: &[f32], wide: f32) -> Vec<f32> {
    softened(&values.iter().map(|&v| [v]).collect::<Vec<_>>(), wide).into_iter().map(|v| v[0]).collect()
}

/// Each point of a line of the jaw: the edge in ours, the same edge in theirs. `moved`: where theirs is expected,
/// `steady`: how much the landmarks around it differ, `out`: the way out of the head.
pub fn outline(rules: &Rules, seen: &[Seen; 2], line: &[Spot], moved: &[Spot], steady: &[f32], out: &[Spot], high: f32) -> Vec<Edge> {
    let (unit, n) = (high / 100.0, line.len());
    let found = |scores: &[[f32; PLACES]], jump: f32| best_path(n, PLACES, |i, k| scores[i][k], jump, 4);
    let mut first = outlines(&rules.edge, &seen[0], line, out, unit);
    first.iter_mut().for_each(|r| chances(r));
    let first = softened(&first, 3.0);
    let ka = found(&first, 0.1);
    let off: Vec<f32> = ka.iter().map(|&k| place(k)).collect();
    let ours: Vec<Spot> = (0..n).map(|i| plus(line[i], out[i], off[i] * unit)).collect();
    let expected: Vec<Spot> = (0..n).map(|i| plus(line[i], moved[i], 1.0)).collect();
    let mut second = outlines(&rules.edge, &seen[1], &expected, out, unit);
    second.iter_mut().for_each(|r| chances(r));
    let mut second = softened(&second, 3.0);
    // Far from where ours has it, not from where it was expected.
    for (i, scores) in second.iter_mut().enumerate() {
        scores.iter_mut().enumerate().for_each(|(k, v)| *v -= rules.edge[6] * (place(k).powi(2) - (place(k) - off[i]).powi(2)) / 10.0);
    }
    let [same, strong] = alike(seen, &ours, &expected, out, unit);
    let both: Vec<[f32; PLACES]> = (0..n).map(|i| {
        let mut all: [f32; PLACES] = std::array::from_fn(|k| rules.same[0] * second[i][k] + rules.same[1] * same[i][k] + rules.same[2] * strong[i][k] - rules.same[3] * (place(k) - off[i]).powi(2) / 10.0);
        chances(&mut all);
        all
    }).collect();
    let kb = found(&softened(&both, 2.0), 0.1);
    let shift: Vec<f32> = (0..n).map(|i| place(kb[i]) - off[i]).collect();
    let sure_ours: Vec<f32> = (0..n).map(|i| near(&first[i], ka[i])).collect();
    let sure_theirs: Vec<f32> = (0..n).map(|i| near(&both[i], kb[i])).collect();
    let fit: Vec<f32> = (0..n).map(|i| same[i][kb[i]]).collect();
    let (soft_ours, soft_theirs, soft_fit) = (along(&sure_ours, 8.0), along(&sure_theirs, 8.0), along(&fit, 8.0));
    let (near_shift, far_shift, soft_off) = (along(&shift, 6.0), along(&shift, 12.0), along(&off, 6.0));
    (0..n).map(|i| {
        let k = kb[i];
        let lone = most(&second[i]);
        let signs = [sure_ours[i], sure_theirs[i], soft_ours[i], soft_theirs[i], fit[i], strong[i][k], soft_fit[i], shift[i].abs(), (shift[i] - near_shift[i]).abs(),
            (steady[i] + 0.02).ln(), (place(lone) - place(k)).abs().min(2.0), second[i][k], (off[i] - soft_off[i]).abs(), far_shift[i].abs()];
        Edge { ours: ours[i], theirs: plus(expected[i], out[i], place(k) * unit), risk: logistic(&rules.jaw, &signs) }
    }).collect()
}

/// The way across a line at each point, turned away from `middle`: all of them the same side, as the most say.
pub fn outward(line: &[Spot], middle: Spot) -> Vec<Spot> {
    let ways = across(line);
    let inward = line.iter().zip(&ways).filter(|(p, w)| (middle[0] - p[0]) * w[0] + (middle[1] - p[1]) * w[1] >= 0.0).count();
    let by = if 2 * inward >= line.len() { -1.0 } else { 1.0 };
    ways.into_iter().map(|w| [w[0] * by, w[1] * by]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heads::Known;
    use crate::picture::Picture;

    const HIGH: f32 = 500.0;

    /// A round face of skin, darker towards its rim, on plain grey, or grey alone.
    fn drawn(face: bool) -> [Seen; 2] {
        let rgb = (0..600 * 600).map(|i| {
            let r = ((i % 600) as f32 - 300.0).hypot((i / 600) as f32 - 300.0);
            let shade = 1.0 - 0.2 * ((r - 170.0) / 30.0).clamp(0.0, 1.0).powi(2);
            let skin = (200.5 - r).clamp(0.0, 1.0) * f32::from(face);
            [205.0, 160.0, 140.0].map(|c: f32| (c * shade * skin + 128.0 * (1.0 - skin)) as u8)
        }).collect();
        let picture = Picture { w: 600, h: 600, rgb, alpha: None };
        [Seen::of(&picture, HIGH), Seen::of(&picture, HIGH)]
    }

    /// A stretch of the lower rim, `off` percent of the head beside it, and how far each point of ours then is from it.
    fn found(seen: &[Seen; 2], off: f32) -> Vec<(f32, f32)> {
        let angles: Vec<f32> = (0..90).map(|i| 0.5 + i as f32 * 0.01).collect();
        let out: Vec<Spot> = angles.iter().map(|a| [a.cos(), a.sin()]).collect();
        let line: Vec<Spot> = out.iter().map(|w| plus([300.0, 300.0], *w, 200.0 + off * HIGH / 100.0)).collect();
        let rules = Known::read().edges;
        let edges = outline(&rules, seen, &line, &vec![[0.0; 2]; 90], &vec![0.3; 90], &out, HIGH);
        edges.iter().map(|e| (((e.ours[0] - 300.0).hypot(e.ours[1] - 300.0) - 200.0).abs() / HIGH * 100.0, e.risk)).collect()
    }

    #[test]
    fn a_line_beside_its_edge_is_pulled_onto_it() {
        let seen = drawn(true);
        for off in [-2.0, 2.0] {
            let far = found(&seen, off);
            assert!(far.iter().all(|p| p.0 < 0.3), "{off}: {far:?}");
        }
    }

    #[test]
    fn where_there_is_nothing_no_point_is_sure() {
        let seen = drawn(false);
        assert!(found(&seen, 0.0).iter().all(|p| p.1 >= crate::heads::JAW_RISK));
    }
}
