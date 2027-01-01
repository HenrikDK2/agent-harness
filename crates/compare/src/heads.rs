//! Where the lines of a head are in the other picture: lids, lips, nostrils, nose, jaw and profile.
//!
//! Skin is too smooth for the way that does for things. Here a network finds the same 729 landmarks on both heads, and
//! what it gets wrong it mostly gets wrong on both alike. A head that can take many shapes is fitted to those on ours; its
//! lines are then looked for in the pictures themselves, near where the landmarks have moved. A part counts only where its
//! lines, slid all over their picture, fit best right there. But the jaw of a front view: the fitted line lies too far off
//! its edge for that, so `edges` finds the edge first, and judges each point by itself.

use crate::mesh::{Mesh, BONES};
use crate::net::{Net, Room};
use crate::picture::Picture;
use crate::pixels::{self, blurred, each, median, straight_at, Spot};
use std::sync::atomic::{AtomicBool, Ordering};

mod edges;

/// Chains on the mesh, its landmarks, and the rule for a point of a line.
const HEAD: &str = include_str!("../models/head.txt");
/// The groups of vertices that are asked for, in the order of their bits.
const PARTS: [&str; 8] = ["skin_exterior", "chin_region", "hockey_mask", "nose_region", "eye_exteriors", "teeth", "gums", "tongue"];
const SKIN: u32 = 1;
const CHIN: u32 = 2;
const FACE: u32 = 4;
const NOSE: u32 = 8;
/// Never seen from outside.
const HIDDEN: u32 = 16 + 32 + 64 + 128;

/// What is slid as one, and the lines in it. The iris only helps with that; its points are not shown.
pub const AREAS: [(&str, &[&str]); 6] = [
    ("left eye", &["upper_lid_left", "lower_lid_left", "iris_edge_left"]),
    ("right eye", &["upper_lid_right", "lower_lid_right", "iris_edge_right"]),
    ("nose", &["nostril_left", "nostril_right", "nose_outline"]),
    ("mouth", &["lip_line", "upper_lip_edge", "lower_lip_edge"]),
    ("jaw", &["jaw_and_chin_outline"]),
    ("profile", &["profile_outline"]),
];

/// A point of a line is shown where the chance that it is wrong is no larger; the second is for the jaw of a front view.
const RISK: f32 = 0.05;
const JAW_RISK: f32 = 0.08;
/// A head turned by no more degrees is seen from the front: only there was the finding of the jaw by its own edge shown
/// to be no worse than sliding it as one.
const FRONT: f32 = 15.0;
/// Sure points of the jaw count only where so many lie in a row: fewer alone were two to three times as often wrong.
/// Less of the jaw than this share of what ours shows, and it is not measured; less than `WHOLE`, and it is said to be
/// measured in part only.
const LEAST: f32 = 0.1;
const FEWEST: usize = 8;
const WHOLE: f32 = 0.8;

// In percent of the height of the head: along a line, across it, half the width compared, how far is searched.
const ALONG: f32 = 0.4;
const ACROSS: f32 = 0.12;
const HALF: f32 = 1.6;
const REACH: f32 = 1.8;
/// Altered copies of each picture.
const COPIES: usize = 12;
/// A side of the pictures the network looks at, and how many landmarks it finds.
const CROP: usize = 448;
const LANDMARKS: usize = 729;
/// The smallest frame around a head, in pixels, that this was tried on: 230 from crown to chin.
pub const SMALLEST: f32 = 310.0;

type Place = [f32; 3];

/// One point on a line of the head.
pub struct Found {
    pub at: Spot,
    pub to: Spot,
    /// The way across the line, the only one that is measured.
    pub across: Spot,
    pub risk: f32,
    /// Which of `AREAS` it is on.
    pub part: usize,
}

pub struct Heads {
    /// From crown to chin in ours, in pixels.
    pub high: f32,
    pub points: Vec<Found>,
    /// Which of `AREAS` ours shows, and which of them their picture bears out: a bit for each.
    pub shown: u8,
    pub borne: u8,
    /// Those of `borne` of which much is not measured.
    pub partly: u8,
    /// All of the head in ours, with a margin, and its face alone: left, top, right, bottom.
    pub around: [f32; 4],
    pub face: [f32; 4],
}

struct Line {
    name: &'static str,
    /// (vertex, vertex, share of the second)
    chain: Vec<(usize, usize, f32)>,
}

struct Known {
    marks: Vec<usize>,
    lines: Vec<Line>,
    weight: Vec<f32>,
    mean: Vec<f32>,
    spread: Vec<f32>,
    edges: edges::Rules,
}

impl Known {
    fn read() -> Known {
        let mut known = Known { marks: Vec::new(), lines: Vec::new(), weight: Vec::new(), mean: Vec::new(), spread: Vec::new(), edges: edges::Rules::default() };
        for line in HEAD.lines().filter(|line| !line.starts_with('#')) {
            let mut words = line.split(' ');
            let what = words.next().unwrap_or("");
            let name = if what == "line" { words.next().unwrap_or("") } else { "" };
            let all: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect();
            match what {
                "landmarks" => known.marks = all.iter().map(|v| *v as usize).collect(),
                "line" => known.lines.push(Line { name, chain: all.chunks_exact(3).map(|c| (c[0] as usize, c[1] as usize, c[2])).collect() }),
                "rule_w" => known.weight = all,
                "rule_mu" => known.mean = all,
                "rule_sd" => known.spread = all,
                "edge" => known.edges.edge = all,
                "edge_same" => known.edges.same = all,
                "jaw_rule" => known.edges.jaw = all,
                _ => {}
            }
        }
        known
    }

    fn risk(&self, signs: [f32; 10]) -> f32 {
        let sum: f32 = signs.iter().enumerate().map(|(i, v)| (v - self.mean[i]) / self.spread[i] * self.weight[i + 1]).sum();
        1.0 / (1.0 + (-(self.weight[0] + sum)).exp())
    }
}

fn less<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn plus(a: Spot, b: Spot, much: f32) -> Spot {
    [a[0] + b[0] * much, a[1] + b[1] * much]
}

fn length<const N: usize>(a: [f32; N]) -> f32 {
    a.iter().map(|v| v * v).sum::<f32>().sqrt()
}

fn cross(a: Place, b: Place) -> Place {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn between<const N: usize>(a: [f32; N], b: [f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|i| a[i] * (1.0 - share) + b[i] * share)
}

// ---- the landmarks

/// Where to look: the middle and the side of a square.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub middle: Spot,
    pub side: f32,
}

impl Frame {
    /// Around the landmarks, as wide as the network was taught to see a head.
    fn around(at: &[Spot]) -> Frame {
        let ends: [[f32; 2]; 2] = std::array::from_fn(|c| {
            let mut v: Vec<f32> = at.iter().map(|p| p[c]).collect();
            v.sort_unstable_by(f32::total_cmp);
            let part = |share: f32| { let i = share * (v.len() - 1) as f32; v[i as usize] * (1.0 - i.fract()) + v[(i as usize + 1).min(v.len() - 1)] * i.fract() };
            [part(0.01), part(0.99)]
        });
        Frame { middle: ends.map(|e| (e[0] + e[1]) / 2.0), side: ends.map(|e| e[1] - e[0]).into_iter().fold(1.0, f32::max) * 1.2 }
    }

    /// In parts of the picture's width.
    pub fn in_parts(self, wide: f32) -> Frame {
        Frame { middle: self.middle.map(|v| (v + 0.5) / wide), side: self.side / wide }
    }

    /// Around both, unless they are two different heads of a picture with several.
    pub fn same(&self, other: &Frame) -> Option<Frame> {
        let near = length(less(self.middle, other.middle)) < self.side * 0.35 && (0.6..1.7).contains(&(self.side / other.side));
        near.then(|| self.with(*other))
    }

    fn with(self, other: Frame) -> Frame {
        Frame { middle: between(self.middle, other.middle, 0.5), side: self.side.max(other.side) }
    }
}

/// An altered copy: moved, larger or smaller, turned, mirrored, and another light.
struct Copy {
    shift: Spot,
    zoom: f32,
    turned: f32,
    mirror: bool,
    light: usize,
}

fn copies() -> Vec<Copy> {
    // Spread evenly over what is altered, the same for both pictures and at every call.
    let spread = |j: usize, step: f64, reach: f32| ((j as f64 * step).fract() as f32 * 2.0 - 1.0) * reach;
    (0..COPIES).map(|j| Copy {
        shift: [spread(j, 0.754_877_666, 0.05), spread(j, 0.569_840_291, 0.05)].map(|v| if j == 0 { 0.0 } else { v }),
        zoom: if j == 0 { 1.0 } else { spread(j, 0.819_172_513, 0.12).exp() },
        turned: if j == 0 { 0.0 } else { spread(j, 0.671_043_607, 7.0).to_radians() },
        mirror: j % 2 == 1,
        light: j / 2 % 4,
    }).collect()
}

/// Where each landmark is, and how unsure the network is of it, in pixels of the picture.
type Pass = (Vec<Spot>, Vec<f32>);

/// The network, and the landmark on the other side for each.
struct Eyes {
    net: Net,
    /// What the threads worked with, for the next.
    rooms: std::sync::Mutex<Vec<Room>>,
    mirror: Vec<usize>,
}

impl Eyes {
    /// All of these looks, side by side.
    fn passes(&self, looks: &[(&Picture, Frame, Copy)], stop: &AtomicBool) -> Result<Vec<Pass>, Halt> {
        let rooms = || self.rooms.lock().unwrap_or_else(|held| held.into_inner());
        pixels::dealt(looks.len(), |i| {
            let mut room = rooms().pop().unwrap_or_default();
            let seen = self.pass(looks[i].0, looks[i].1, &looks[i].2, &mut room, stop);
            rooms().push(room);
            seen
        }).into_iter().collect()
    }

    fn pass(&self, picture: &Picture, frame: Frame, copy: &Copy, room: &mut Room, stop: &AtomicBool) -> Result<Pass, Halt> {
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
        }
        let (crop, back, k) = crop(picture, frame, copy);
        let out = self.net.run(crop, room).map_err(Halt::Failed)?;
        let [at, spread] = &out[..] else { return Err(Halt::Failed("the network answered something else".into())) };
        let (at, spread) = (at.data.as_chunks::<2>().0, &spread.data);
        if at.len() != LANDMARKS || spread.len() != LANDMARKS {
            return Err(Halt::Failed("the network answered something else".into()));
        }
        let of = |i: usize| if copy.mirror { self.mirror[i] } else { i };
        Ok(((0..LANDMARKS).map(|i| back.of(at[of(i)])).collect(), (0..LANDMARKS).map(|i| spread[of(i)].max(0.0).sqrt() / k).collect()))
    }
}

/// Why there is no answer.
pub enum Halt {
    /// It was told to stop.
    Stopped,
    Failed(String),
}

/// x' = m[0] x + m[1] y + m[2], y' = m[3] x + m[4] y + m[5]
#[derive(Clone, Copy, Debug)]
struct Map([f32; 6]);

impl Map {
    fn of(&self, p: Spot) -> Spot {
        let m = &self.0;
        [m[0] * p[0] + m[1] * p[1] + m[2], m[3] * p[0] + m[4] * p[1] + m[5]]
    }

    fn back(&self) -> Map {
        let m = self.0.map(f64::from);
        let d = m[0] * m[4] - m[1] * m[3];
        let (a, b, c, e) = (m[4] / d, -m[1] / d, -m[3] / d, m[0] / d);
        Map([a, b, -(a * m[2] + b * m[5]), c, e, -(c * m[2] + e * m[5])].map(|v| v as f32))
    }
}

/// What the network is shown of a picture, the way back from its pixels to the picture's, and how much larger it is.
fn crop(picture: &Picture, frame: Frame, copy: &Copy) -> (Vec<f32>, Map, f32) {
    let side = frame.side * copy.zoom;
    let k = CROP as f32 / side;
    let (sin, cos) = copy.turned.sin_cos();
    let flip = if copy.mirror { -k } else { k };
    let middle = plus(frame.middle, copy.shift, frame.side);
    let half = CROP as f32 / 2.0;
    let turn = [cos * flip, -sin * flip, sin * k, cos * k];
    let to = Map([turn[0], turn[1], half - turn[0] * middle[0] - turn[1] * middle[1], turn[2], turn[3], half - turn[2] * middle[0] - turn[3] * middle[1]]);
    let back = to.back();
    // What is shrunk a lot is blurred first, only where it is looked at.
    let (part, corner) = cut(picture, frame, copy);
    let mut soft: Vec<[f32; 3]> = part.rgb.iter().map(|p| p.map(f32::from)).collect();
    if side > CROP as f32 * 1.5 {
        soft = blurred(&soft, part.w, part.h, side / CROP as f32 * 0.4);
        soft.iter_mut().for_each(|p| *p = p.map(|v| (v + 0.5).floor()));
    }
    let table: [[u8; 256]; 3] = std::array::from_fn(|c| std::array::from_fn(|v| {
        let x = v as f32 / 255.0;
        let x = match copy.light { 1 => x.powf(0.65), 2 => x.powf(1.5), 3 => x * [1.12, 1.0, 0.86][c], _ => x };
        (x.clamp(0.0, 1.0) * 255.0 + 1e-3) as u8
    }));
    let seen = (0..CROP * CROP).flat_map(|i| {
        let p = less(back.of([(i % CROP) as f32, (i / CROP) as f32]), corner);
        let seen = straight_at(part.w, part.h, p, |i| soft[i]);
        std::array::from_fn::<f32, 3, _>(|c| table[c][(seen[c] + 0.5) as u8 as usize] as f32)
    }).collect();
    (seen, back, k)
}

/// The part of the picture a copy looks at, and where it begins.
fn cut(picture: &Picture, frame: Frame, copy: &Copy) -> (Picture, Spot) {
    let reach = frame.side * (copy.zoom * 0.8 + 0.1) + 8.0;
    let ends = |c: usize, all: usize| {
        let low = (frame.middle[c] - reach).floor().clamp(0.0, all as f32 - 2.0) as usize;
        (low, ((frame.middle[c] + reach).ceil().max(0.0) as usize).clamp(low + 1, all))
    };
    let ((x0, x1), (y0, y1)) = (ends(0, picture.w), ends(1, picture.h));
    let rgb = (y0..y1).flat_map(|y| &picture.rgb[y * picture.w + x0..y * picture.w + x1]).copied().collect();
    (Picture { w: x1 - x0, h: y1 - y0, rgb, alpha: None }, [x0 as f32, y0 as f32])
}

/// The first copy of all: nothing altered.
fn plain() -> Copy {
    Copy { shift: [0.0; 2], zoom: 1.0, turned: 0.0, mirror: false, light: 0 }
}

/// The network is this unsure of landmarks where no head is, in parts of the window: 0.11 and more on 120 things, 0.03 and
/// less on 36 heads.
const UNSURE: f32 = 0.06;
/// Other looks at the same place land this far from the straight one, in parts of its size, and it is no head.
const DOUBT: f32 = 0.02;
/// Windows of so many sizes, each 0.7 of the one before.
const SIZES: usize = 4;

/// The frame of the head at this place, if one is there.
fn there(eyes: &Eyes, picture: &Picture, mut frame: Frame, stop: &AtomicBool) -> Result<Option<Frame>, Halt> {
    // From any window that has a part of a head in it, two looks are enough to stand before all of it.
    for _ in 0..2 {
        let (at, off) = &eyes.passes(&[(picture, frame, plain())], stop)?[0];
        if median(&mut off.clone()) > UNSURE * frame.side {
            return Ok(None);
        }
        frame = Frame::around(at);
    }
    let looks = [plain(), Copy { mirror: true, ..plain() }, Copy { zoom: 1.12, turned: 0.12, light: 1, ..plain() }];
    let looks = eyes.passes(&looks.map(|copy| (picture, frame, copy)), stop)?;
    let doubt = looks[1..].iter().map(|(other, _)| median(&mut looks[0].0.iter().zip(other).map(|(a, b)| length(less(*a, *b))).collect())).fold(0.0, f32::max);
    Ok((doubt < DOUBT * frame.side).then(|| Frame::around(&looks[0].0)))
}

/// A head in this picture: windows of several sizes over what is not flat ground, the largest first.
fn find(eyes: &Eyes, picture: &Picture, stop: &AtomicBool) -> Result<Option<Frame>, Halt> {
    let ground = pixels::ground(picture);
    let ends = if ground.contains(&false) { pixels::extent(&ground, picture.w).map(|v| v as f32) } else { [0.0, 0.0, picture.w as f32, picture.h as f32] };
    let mut side = (ends[2] - ends[0]).max(ends[3] - ends[1]) * 1.1;
    for _ in 0..SIZES {
        let along = |c: usize| {
            let size = ends[c + 2] - ends[c];
            let count = ((size - side) / (side * 0.5)).ceil().max(0.0) as usize + 1;
            (0..count).map(move |i| ends[c] + if count == 1 { size / 2.0 } else { side / 2.0 + (size - side) * i as f32 / (count - 1) as f32 })
        };
        let looks: Vec<_> = along(1).flat_map(|y| along(0).map(move |x| (picture, Frame { middle: [x, y], side }, plain()))).collect();
        let mut tried: Vec<(f32, Frame)> = eyes.passes(&looks, stop)?.into_iter().map(|(at, mut off)| (median(&mut off) / side, Frame::around(&at))).filter(|t| t.0 < UNSURE).collect();
        tried.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, frame) in tried.into_iter().take(2) {
            if let Some(frame) = there(eyes, picture, frame, stop)? {
                return Ok(Some(frame));
            }
        }
        side *= 0.7;
    }
    Ok(None)
}

/// What the network says of one picture over all copies.
struct Looked {
    at: Vec<Vec<Spot>>,
    off: Vec<Vec<f32>>,
}

fn middles(rows: &[Vec<Spot>]) -> Vec<Spot> {
    (0..rows[0].len()).map(|i| std::array::from_fn(|c| median(&mut rows.iter().map(|r| r[i][c]).collect()))).collect()
}

fn middles_of(rows: &[Vec<f32>]) -> Vec<f32> {
    (0..rows[0].len()).map(|i| median(&mut rows.iter().map(|r| r[i]).collect())).collect()
}

/// The move of every landmark from ours to theirs, copy by copy: (its middle, how far the copies are apart).
fn moves(ours: &Looked, theirs: &Looked) -> (Vec<Spot>, Vec<f32>) {
    let each: Vec<Vec<Spot>> = ours.at.iter().zip(&theirs.at).map(|(a, b)| a.iter().zip(b).map(|(a, b)| less(*b, *a)).collect()).collect();
    let middle = middles(&each);
    let apart = (0..middle.len()).map(|i| median(&mut each.iter().map(|m| length(less(m[i], middle[i]))).collect())).collect();
    (middle, apart)
}

// ---- the head as a shape

/// Our head: what of it is where in our picture.
struct Shape {
    at: Vec<Spot>,
    /// How far from the eye.
    deep: Vec<f32>,
    /// How much it faces us: 1 straight, below 0 away.
    facing: Vec<f32>,
    seen: Vec<bool>,
    high: f32,
    /// How far the head is turned to the side, in degrees.
    turned: f32,
}

/// The middle the head is turned about.
const PIVOT: Place = [0.0, 0.292, 0.02];

/// The shape and the camera that put the landmarks where they were seen. `off`: how unsure each is, in pixels.
fn fitted(mesh: &Mesh, marks: &[usize], seen: &[Spot], off: &[f32], w: usize, h: usize) -> Shape {
    const FIRST_PULL: f64 = 0.67;
    const ROUNDS: usize = 12;
    let moves = mesh.moves(marks);
    let count = moves.len();
    // A face differs from another by its bones freely, by its look less.
    let hold: Vec<f64> = (0..count).map(|i| if i < BONES { 1.0 } else { 1.0 / 0.09 }).collect();
    let home: Vec<[f64; 3]> = marks.iter().map(|&v| std::array::from_fn(|c| (mesh.places[v][c] - PIVOT[c]) as f64)).collect();
    // A flat guess to begin with.
    let mut a = vec![0.0; 16];
    let mut b = [vec![0.0; 4], vec![0.0; 4]];
    for ((x, p), s) in home.iter().zip(seen).zip(off) {
        let (x, g) = ([x[0], x[1], x[2], 1.0], 1.0 / (*s as f64 + 1e-3).powi(2));
        for i in 0..4 {
            (0..4).for_each(|j| a[i * 4 + j] += g * x[i] * x[j]);
            (0..2).for_each(|c| b[c][i] += g * x[i] * p[c] as f64);
        }
    }
    (0..4).for_each(|i| a[i * 5] += 1e-9);
    let [across, down] = b.map(|b| solved(a.clone(), b, 4));
    let (r1, r2) = ([across[0], across[1], across[2]], [-down[0], -down[1], -down[2]]);
    let size = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let mut scale = (size(r1) + size(r2)) / 2.0;
    let mut turn = upright(r1, r2);
    let mut shift = [across[3], down[3]];
    let mut pull = FIRST_PULL;
    let mut much = vec![0.0f64; count];
    let (top, chin) = ends(mesh);
    let floor = 0.003 * scale * length(less(mesh.places[top], mesh.places[chin])) as f64;
    let sure: Vec<f64> = off.iter().map(|s| (*s as f64).hypot(floor)).collect();
    let size = count + 7;
    for _ in 0..ROUNDS {
        // Each landmark gives two rows: how its place follows each unknown, and how far off it is.
        let rows: Vec<([Vec<f64>; 2], [f64; 2], f64)> = each(marks.len(), |i| {
            let v: [f64; 3] = std::array::from_fn(|c| home[i][c] + much.iter().zip(&moves).map(|(k, m)| k * m[i][c] as f64).sum::<f64>());
            let q = turned(&turn, v);
            let z = 1.0 / (1.0 - pull * q[2]);
            let from = [scale * q[0] * z, -scale * q[1] * z];
            let miss = [seen[i][0] as f64 - from[0] - shift[0], seen[i][1] as f64 - from[1] - shift[1]];
            let e = miss[0].hypot(miss[1]) / sure[i];
            let g = 1.0 / sure[i].powi(2) / (1.0 + (e / 3.0).powi(2));
            let by = |d: [f64; 3]| [scale * z * (d[0] + q[0] * z * pull * d[2]), -scale * z * (d[1] + q[1] * z * pull * d[2])];
            let mut row = [Vec::with_capacity(size), Vec::with_capacity(size)];
            let mut push = |v: [f64; 2]| (0..2).for_each(|c| row[c].push(v[c]));
            moves.iter().for_each(|m| push(by(turned(&turn, m[i].map(f64::from)))));
            [[0.0, -q[2], q[1]], [q[2], 0.0, -q[0]], [-q[1], q[0], 0.0]].into_iter().for_each(|d| push(by(d)));
            push(from);
            push([1.0, 0.0]);
            push([0.0, 1.0]);
            push(from.map(|v| v * q[2] * z));
            (row, miss, g)
        });
        let mut pulls = vec![0.0; size];
        for (row, miss, g) in &rows {
            (0..2).for_each(|c| pulls.iter_mut().zip(&row[c]).for_each(|(p, v)| *p += g * miss[c] * v));
        }
        let table: Vec<Vec<f64>> = each_mixed(size, |i| {
            let mut sums = vec![0.0; size];
            for (row, _, g) in &rows {
                for row in row {
                    let v = g * row[i];
                    sums[..=i].iter_mut().zip(row).for_each(|(s, w)| *s += v * w);
                }
            }
            sums
        });
        let mut a = table.concat();
        for i in 0..size {
            let held = match i.checked_sub(count) { None => { pulls[i] -= hold[i] * much[i]; hold[i] } Some(0..=3) => 1e-6, Some(4 | 5) => 1e-12, _ => { pulls[i] -= (pull - FIRST_PULL) * 16.0; 16.0 } };
            a[i * size + i] += held;
        }
        let step = solved(a, pulls, size);
        much.iter_mut().zip(&step).for_each(|(m, s)| *m += s);
        turn = after(&turn, [step[count], step[count + 1], step[count + 2]]);
        scale *= step[count + 3].exp();
        shift = [shift[0] + step[count + 4], shift[1] + step[count + 5]];
        pull = (pull + step[count + 6]).clamp(0.0, 2.0);
    }
    let places = mesh.moved(&much.iter().map(|v| *v as f32).collect::<Vec<_>>());
    let away = 1.0 / pull.max(1e-3);
    let all: Vec<(Spot, f32)> = places.iter().map(|p| {
        let q = turned(&turn, std::array::from_fn(|c| (p[c] - PIVOT[c]) as f64));
        let z = 1.0 / (1.0 - pull * q[2]);
        ([(scale * q[0] * z + shift[0]) as f32, (-scale * q[1] * z + shift[1]) as f32], (away - q[2]) as f32)
    }).collect();
    let mut normals = vec![[0.0f32; 3]; places.len()];
    for t in &mesh.triangles {
        let n = cross(less(places[t[1]], places[t[0]]), less(places[t[2]], places[t[0]]));
        t.iter().for_each(|&v| (0..3).for_each(|c| normals[v][c] += n[c]));
    }
    let (at, deep): (Vec<Spot>, Vec<f32>) = all.into_iter().unzip();
    let front = depth(mesh, &at, &deep, w, h, |_| true);
    let seen = at.iter().zip(&deep).map(|(p, z)| {
        let within = p[0] > 2.0 && p[1] > 2.0 && p[0] < w as f32 - 3.0 && p[1] < h as f32 - 3.0;
        within && (-1..=1).any(|y| (-1..=1).any(|x: isize| {
            let i = (p[1].round() as isize + y) as usize * w + (p[0].round() as isize + x) as usize;
            front[i].0 > z - 0.0015
        }))
    }).collect();
    Shape {
        high: length(less(at[top], at[chin])),
        facing: normals.iter().map(|n| (turned(&turn, n.map(f64::from))[2] as f32) / (length(*n) + 1e-12)).collect(),
        turned: turn[0][2].atan2(turn[2][2]).to_degrees() as f32,
        at,
        deep,
        seen,
    }
}

/// The crown and the tip of the chin.
fn ends(mesh: &Mesh) -> (usize, usize) {
    let of = |part: u32| (0..mesh.places.len()).filter(move |&v| mesh.parts[v] & part != 0);
    let by = |a: &usize, b: &usize| mesh.places[*a][1].total_cmp(&mesh.places[*b][1]);
    (of(SKIN).max_by(by).unwrap_or(0), of(CHIN).min_by(by).unwrap_or(0))
}

type Turn = [[f64; 3]; 3];

fn turned(turn: &Turn, v: [f64; 3]) -> [f64; 3] {
    turn.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// The turn whose first two rows are nearest to these.
fn upright(a: [f64; 3], b: [f64; 3]) -> Turn {
    let dot = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    let unit = |v: [f64; 3]| { let s = dot(&v, &v).sqrt().max(1e-12); v.map(|x| x / s) };
    let (a, b) = (unit(a), unit(b));
    let (sum, gap) = (unit(std::array::from_fn(|i| a[i] + b[i])), unit(std::array::from_fn(|i| a[i] - b[i])));
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let (a, b): ([f64; 3], [f64; 3]) = (std::array::from_fn(|i| (sum[i] + gap[i]) * half), std::array::from_fn(|i| (sum[i] - gap[i]) * half));
    [a, b, [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]]
}

/// First `turn`, then about this axis by its length.
fn after(turn: &Turn, by: [f64; 3]) -> Turn {
    let angle = (by[0] * by[0] + by[1] * by[1] + by[2] * by[2]).sqrt();
    if angle < 1e-9 {
        return *turn;
    }
    let [x, y, z] = by.map(|v| v / angle);
    let (s, c) = angle.sin_cos();
    let k = 1.0 - c;
    let more = [[c + x * x * k, x * y * k - z * s, x * z * k + y * s], [y * x * k + z * s, c + y * y * k, y * z * k - x * s], [z * x * k - y * s, z * y * k + x * s, c + z * z * k]];
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| more[r][i] * turn[i][c]).sum()))
}

/// As `each`, for work that grows with the number: dealt out in turns.
fn each_mixed<T: Send + Default + Clone>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    const HANDS: usize = 4;
    let dealt = each(HANDS, |hand| (hand..count).step_by(HANDS).map(&make).collect::<Vec<T>>());
    let mut hands: Vec<_> = dealt.into_iter().map(Vec::into_iter).collect();
    (0..count).filter_map(|i| hands[i % HANDS].next()).collect()
}

/// `a` x = b, where `a` is symmetric and positive; only its lower half is read.
fn solved(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Vec<f64> {
    for i in 0..n {
        let (done, rest) = a.split_at_mut(i * n);
        let row = &mut rest[..n];
        for j in 0..i {
            let above = &done[j * n..];
            let sum: f64 = row[..j].iter().zip(&above[..j]).map(|(p, q)| p * q).sum();
            row[j] = (row[j] - sum) / above[j];
        }
        let sum: f64 = row[..i].iter().map(|v| v * v).sum();
        row[i] = (row[i] - sum).max(1e-300).sqrt();
        let known: f64 = row[..i].iter().zip(&b).map(|(p, q)| p * q).sum();
        b[i] = (b[i] - known) / row[i];
    }
    for i in (0..n).rev() {
        b[i] /= a[i * n + i];
        let x = b[i];
        (0..i).for_each(|j| b[j] -= a[i * n + j] * x);
    }
    b
}

/// What is in front at every pixel: how deep, and which triangle. Only triangles whose corners all are `of` it.
fn depth(mesh: &Mesh, at: &[Spot], deep: &[f32], w: usize, h: usize, of: impl Fn(u32) -> bool) -> Vec<(f32, usize)> {
    let mut front = vec![(1e9f32, usize::MAX); w * h];
    for (k, t) in mesh.triangles.iter().enumerate() {
        if t.iter().any(|&v| mesh.parts[v] & HIDDEN != 0 || !of(mesh.parts[v])) {
            continue;
        }
        let [a, b, c] = t.map(|v| at[v]);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-12 {
            continue;
        }
        let ends = |i: usize, all: usize| {
            let low = a[i].min(b[i]).min(c[i]).ceil().max(0.0) as usize;
            (low, (a[i].max(b[i]).max(c[i]).floor() + 1.0).clamp(0.0, all as f32) as usize)
        };
        let ((x0, x1), (y0, y1)) = (ends(0, w), ends(1, h));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f32, y as f32];
                let u = ((p[0] - a[0]) * (c[1] - a[1]) - (p[1] - a[1]) * (c[0] - a[0])) / area;
                let v = ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / area;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let z = deep[t[0]] * (1.0 - u - v) + deep[t[1]] * u + deep[t[2]] * v;
                if z < front[y * w + x].0 {
                    front[y * w + x] = (z, k);
                }
            }
        }
    }
    front
}

// ---- its lines in our picture

struct Drawn {
    name: &'static str,
    at: Vec<Spot>,
    vertex: Vec<usize>,
    /// Where it is on the template, for what is near it there.
    home: Vec<Place>,
    /// An edge of the head against what is behind it, whatever that is.
    outline: bool,
}

const OUTLINES: [&str; 4] = ["nose_outline", "jaw_and_chin_outline", "profile_outline", "cheek_outline"];

fn drawn(mesh: &Mesh, lines: &[Line], shape: &Shape, w: usize, h: usize) -> Vec<Drawn> {
    let mut all: Vec<Drawn> = lines.iter().map(|line| Drawn {
        name: line.name,
        at: line.chain.iter().map(|&(a, b, s)| between(shape.at[a], shape.at[b], s)).collect(),
        vertex: line.chain.iter().map(|&(a, b, s)| if s < 0.5 { a } else { b }).collect(),
        home: line.chain.iter().map(|&(a, b, s)| between(mesh.places[a], mesh.places[b], s)).collect(),
        outline: false,
    }).collect();
    let whole = depth(mesh, &shape.at, &shape.deep, w, h, |_| true);
    let face = outline(mesh, shape, &whole, w, h, FACE, 0.007);
    let mut nose = outline(mesh, shape, &whole, w, h, NOSE, 0.0035);
    if !face.is_empty() {
        // What the face's outline has already is not taken twice.
        let mut is = vec![false; w * h];
        face.iter().flatten().for_each(|&(p, _, _)| is[p[1] as usize * w + p[0] as usize] = true);
        let near = pixels::away_from(&is, w, h);
        nose = nose.iter().flat_map(|run| runs(run, |&(p, _, _)| near[p[1] as usize * w + p[0] as usize] > 4.0, 21)).map(|run| run.into_iter().map(|(p, v, _)| (p, v, 1)).collect()).collect();
    }
    for run in face.iter().chain(&nose) {
        for kind in 1..=4 {
            for part in runs(run, |s| s.2 == kind, 20) {
                let at = softened(&part.iter().map(|s| s.0).collect::<Vec<_>>(), 3.0);
                all.push(Drawn { name: OUTLINES[kind - 1], at, vertex: part.iter().map(|s| s.1).collect(), home: part.iter().map(|s| mesh.places[s.1]).collect(), outline: true });
            }
        }
    }
    all
}

/// The stretches in which this holds, short gaps let be, of at least so many.
fn runs<T: Clone>(all: &[T], holds: impl Fn(&T) -> bool, least: usize) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = Vec::new();
    let mut last = usize::MAX;
    for (i, item) in all.iter().enumerate().filter(|(_, item)| holds(item)) {
        if last == usize::MAX || i - last > 3 {
            out.push(Vec::new());
        }
        if let Some(run) = out.last_mut() {
            run.push(item.clone());
        }
        last = i;
    }
    out.retain(|run| run.len() >= least);
    out
}

/// Where this part of the head ends against ground, neck or itself: (pixel, vertex, which outline).
fn outline(mesh: &Mesh, shape: &Shape, whole: &[(f32, usize)], w: usize, h: usize, part: u32, jump: f32) -> Vec<Vec<(Spot, usize, usize)>> {
    let own = depth(mesh, &shape.at, &shape.deep, w, h, |parts| parts & part != 0);
    let is: Vec<bool> = own.iter().zip(whole).map(|(own, all)| own.1 != usize::MAX && own.0 < all.0 + 0.002).collect();
    // Specks and threads go.
    let around = |is: &[bool], all: bool| -> Vec<bool> {
        (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let mut near = (y.saturating_sub(1)..(y + 2).min(h)).flat_map(|y| (x.saturating_sub(1)..(x + 2).min(w)).map(move |x| y * w + x));
            if all { near.all(|k| is[k]) } else { near.any(|k| is[k]) }
        }).collect()
    };
    let is = around(&around(&is, true), false);
    let edge = border(&is, w, h);
    let behind = |p: Spot| {
        let (x, y) = (p[0] as usize, p[1] as usize);
        (y.saturating_sub(3)..(y + 4).min(h)).flat_map(|y| (x.saturating_sub(3)..(x + 4).min(w)).map(move |x| whole[y * w + x].0)).fold(0.0, f32::max)
    };
    let told: Vec<(Spot, usize, usize)> = edge.into_iter().map(|i| {
        let p = [(i % w) as f32, (i / w) as f32];
        // The opening may have given back a pixel that the part itself has not.
        let (z, t) = if own[i].1 != usize::MAX { own[i] } else { whole[i] };
        if t == usize::MAX {
            return (p, 0, 0);
        }
        let v = mesh.triangles[t][0];
        let [x, y, front] = mesh.places[v];
        let kind = if mesh.parts[v] & NOSE != 0 { 1 } else if y < 0.222 { 2 } else if x.abs() < 0.03 && front > 0.1 { 3 } else { 4 };
        (p, v, if behind(p) - z > jump && y < 0.345 { kind } else { 0 })
    }).collect();
    let first = told.iter().position(|s| s.2 == 0).unwrap_or(0);
    let told = [&told[first..], &told[..first]].concat();
    let mut out: Vec<Vec<(Spot, usize, usize)>> = vec![Vec::new()];
    for s in told {
        if s.2 > 0 { if let Some(run) = out.last_mut() { run.push(s) } } else if out.last().is_some_and(|run| !run.is_empty()) { out.push(Vec::new()) }
    }
    out.retain(|run| run.len() > 20);
    out
}

/// The pixels around the outside of the largest piece, in order.
fn border(is: &[bool], w: usize, h: usize) -> Vec<usize> {
    // Clockwise from the right, as rows grow downwards.
    const AROUND: [(isize, isize); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let on = |i: usize, d: usize| {
        let (x, y) = ((i % w) as isize + AROUND[d].0, (i / w) as isize + AROUND[d].1);
        (x >= 0 && y >= 0 && x < w as isize && y < h as isize && is[y as usize * w + x as usize]).then_some(y as usize * w + x as usize)
    };
    let mut done = vec![false; w * h];
    let mut best = Vec::new();
    for start in 0..w * h {
        if !is[start] || done[start] {
            continue;
        }
        let mut open = vec![start];
        done[start] = true;
        while let Some(i) = open.pop() {
            for near in (0..8).filter_map(|d| on(i, d)) {
                if !done[near] {
                    done[near] = true;
                    open.push(near);
                }
            }
        }
        // `start` is the first of its piece in its row, with nothing above and nothing to the left.
        let mut path = vec![start];
        let (mut here, mut from) = (start, 4);
        let mut second = None;
        while let Some((d, next)) = (1..=8).map(|k| (from + k) % 8).find_map(|d| on(here, d).map(|next| (d, next))) {
            if here == start && second == Some(next) || path.len() > 4 * (w + h) * 4 {
                break;
            }
            second = second.or(Some(next));
            path.push(next);
            here = next;
            from = (d + 4) % 8;
        }
        if path.len() > 1 {
            path.pop();
        }
        if path.len() > best.len() {
            best = path;
        }
    }
    best
}

/// A line at equal steps, and for each step which of its points comes next. None where it is too short.
fn resampled(line: &[Spot], step: f32) -> Option<(Vec<Spot>, Vec<usize>)> {
    let mut kept = vec![(0.0f32, line[0])];
    let mut far = 0.0;
    for pair in line.windows(2) {
        let d = length(less(pair[1], pair[0]));
        if d > 1e-6 {
            far += d;
            kept.push((far, pair[1]));
        }
    }
    if kept.len() < 2 || far < step * 5.0 {
        return None;
    }
    let count = (far / step) as usize + 1;
    let mut next = 0;
    Some((0..count).map(|i| {
        let u = far * i as f32 / (count - 1) as f32;
        while next + 1 < kept.len() && kept[next].0 < u {
            next += 1;
        }
        let (a, b) = (kept[next.saturating_sub(1)], kept[next]);
        (if b.0 > a.0 { between(a.1, b.1, ((u - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)) } else { b.1 }, next)
    }).unzip())
}

/// Smoothed along itself; the ends go on as they are.
fn softened<const N: usize>(line: &[[f32; N]], wide: f32) -> Vec<[f32; N]> {
    let reach = (wide * 3.0) as isize + 1;
    let bell: Vec<f32> = (-reach..=reach).map(|d| (-(d * d) as f32 / (2.0 * wide * wide)).exp()).collect();
    let sum: f32 = bell.iter().sum();
    (0..line.len() as isize).map(|i| {
        let mut out = [0.0; N];
        for (d, g) in (-reach..=reach).zip(&bell) {
            let p = line[(i + d).clamp(0, line.len() as isize - 1) as usize];
            (0..N).for_each(|c| out[c] += p[c] * g / sum);
        }
        out
    }).collect()
}

/// The way across a line at each of its points.
fn across(line: &[Spot]) -> Vec<Spot> {
    let soft = softened(line, 2.0);
    let last = soft.len() - 1;
    (0..soft.len()).map(|i| {
        let t = less(soft[(i + 1).min(last)], soft[i.saturating_sub(1)]);
        let s = length(t) + 1e-9;
        [-t[1] / s, t[0] / s]
    }).collect()
}

// ---- the lines in both pictures

/// Lightness and two colours, a little blurred, as the eye tells them apart.
struct Seen {
    w: usize,
    h: usize,
    lab: Vec<[f32; 3]>,
}

impl Seen {
    fn of(picture: &Picture, high: f32) -> Seen {
        let soft = blurred(&picture.rgb.iter().map(|p| p.map(f32::from)).collect::<Vec<_>>(), picture.w, picture.h, high * 0.0022);
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let table: Vec<f32> = (0..=2550).map(|v| linear(v as f32 / 2550.0)).collect();
        let bend = |t: f32| if t > 0.008_856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
        let lab = each(picture.h, |y| soft[y * picture.w..][..picture.w].iter().map(|p| {
            let [r, g, b] = p.map(|v| table[(v * 10.0).round().clamp(0.0, 2550.0) as usize]);
            let x = bend((0.412_453 * r + 0.357_58 * g + 0.180_423 * b) / 0.950_456);
            let light = 0.212_671 * r + 0.715_16 * g + 0.072_169 * b;
            let y = bend(light);
            let z = bend((0.019_334 * r + 0.119_193 * g + 0.950_227 * b) / 1.088_754);
            [if light > 0.008_856 { 116.0 * y - 16.0 } else { 903.3 * light }, 500.0 * (x - y), 200.0 * (y - z)]
        }).collect::<Vec<_>>()).concat();
        Seen { w: picture.w, h: picture.h, lab }
    }

    /// How the colours change along a way through `p`, at these distances in pixels, evenly spaced.
    fn change(&self, p: Spot, way: Spot, at: &[f32], whole: bool) -> Vec<[f32; 3]> {
        let row: Vec<[f32; 3]> = at.iter().map(|&d| straight_at(self.w, self.h, plus(p, way, d), |i| self.lab[i])).collect();
        let last = row.len() - 1;
        (0..row.len()).map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(last));
            let change: [f32; 3] = std::array::from_fn(|c| (row[b][c] - row[a][c]) / (b - a) as f32 * [1.0, 1.3, 1.3][c]);
            // Against ground that may be any colour only how much it changes counts.
            if whole { [length(change), 0.0, 0.0] } else { change }
        }).collect()
    }
}

fn steps(reach: f32, step: f32) -> Vec<f32> {
    let count = ((2.0 * reach + 1e-6) / step) as usize + 1;
    (0..count).map(|i| -reach + step * i as f32).collect()
}

fn bell(at: &[f32]) -> Vec<f32> {
    at.iter().map(|d| (-d * d / (2.0 * 0.8 * 0.8)).exp()).collect()
}

/// Taken off its middle, so that not how strong an edge is counts but where.
fn centred(row: &mut [[f32; 3]], bell: &[f32]) {
    let middle = row.iter().zip(bell).map(|(v, g)| v[0] * g).sum::<f32>() / bell.iter().sum::<f32>();
    row.iter_mut().for_each(|v| v[0] -= middle);
}

fn times(a: &[[f32; 3]], b: &[[f32; 3]], bell: &[f32]) -> f32 {
    a.iter().zip(b).zip(bell).map(|((a, b), g)| (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) * g).sum()
}

/// Where this holds at so many places in a row.
fn long_runs(holds: &[bool], least: usize) -> Vec<bool> {
    let mut out = vec![false; holds.len()];
    let mut from = 0;
    for i in 0..=holds.len() {
        if i == holds.len() || !holds[i] {
            if i - from >= least {
                out[from..i].fill(true);
            }
            from = i + 1;
        }
    }
    out
}

/// For each of `long` points in turn one of `count` places, worth the most together, where a step from one place to another
/// costs `jump` times its square and is at most `most`.
fn best_path(long: usize, count: usize, worth: impl Fn(usize, usize) -> f32, jump: f32, most: usize) -> Vec<usize> {
    let mut best: Vec<f32> = (0..count).map(|k| worth(0, k)).collect();
    let mut from = vec![vec![0usize; count]; long];
    for i in 1..long {
        best = (0..count).map(|k| {
            let (j, value) = (k.saturating_sub(most)..(k + most + 1).min(count)).map(|j| (j, best[j] - jump * (j as f32 - k as f32).powi(2)))
                .fold((k, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
            from[i][k] = j;
            value + worth(i, k)
        }).collect();
    }
    let mut at = vec![0; long];
    at[long - 1] = (0..count).max_by(|a, b| best[*a].total_cmp(&best[*b])).unwrap_or(0);
    for i in (1..long).rev() {
        at[i - 1] = from[i][at[i]];
    }
    at
}

struct Matched {
    way: Spot,
    /// Along `way`, in pixels.
    shift: f32,
    fit: f32,
    /// How much better than anywhere else.
    margin: f32,
    /// How strong the edge is, in ours and in theirs.
    strong: [f32; 2],
    /// How far this point leaves its neighbours, in percent.
    rough: f32,
}

/// Where each point of a line lies across it in theirs, near `moved`: the whole line at once, so that it stays a line.
fn matched(ours: &Seen, theirs: &Seen, line: &[Spot], moved: &[Spot], high: f32, outline: bool) -> Vec<Matched> {
    // Far from where it was expected costs a little, and a jump from one point to the next too.
    const FAR: f32 = 0.25;
    const JUMP: f32 = 0.02;
    const AMONG: usize = 4;
    const MOST: usize = 6;
    let unit = high / 100.0;
    let ways = across(line);
    let (own, wide) = (steps(HALF, ACROSS), steps(HALF + REACH, ACROSS));
    let count = wide.len() - own.len() + 1;
    let bell = bell(&own);
    let place = |k: f32| (k - (count as f32 - 1.0) / 2.0) * ACROSS;
    let in_pixels = |at: &[f32]| at.iter().map(|d| d * unit).collect::<Vec<f32>>();
    let (own, wide) = (in_pixels(&own), in_pixels(&wide));
    // For each point: ours with itself, then for each place ours with theirs and theirs with itself.
    let raw: Vec<(f32, Vec<[f32; 2]>)> = each(line.len(), |i| {
        let mut a = ours.change(line[i], ways[i], &own, outline);
        if outline {
            centred(&mut a, &bell);
        }
        let b = theirs.change(plus(line[i], moved[i], 1.0), ways[i], &wide, outline);
        (times(&a, &a, &bell), (0..count).map(|k| {
            let mut part = b[k..k + own.len()].to_vec();
            if outline {
                centred(&mut part, &bell);
            }
            [times(&a, &part, &bell), times(&part, &part, &bell)]
        }).collect())
    });
    let near = |i: usize| (0..2 * AMONG + 1).map(move |d| (i + d).saturating_sub(AMONG).min(line.len() - 1));
    let least = 0.05 * (2 * AMONG + 1) as f32;
    let sums: Vec<(f32, Vec<[f32; 2]>)> = (0..line.len()).map(|i| (near(i).map(|j| raw[j].0).sum(), (0..count).map(|k| std::array::from_fn(|c| near(i).map(|j| raw[j].1[k][c]).sum())).collect())).collect();
    let fits: Vec<Vec<f32>> = sums.iter().map(|(aa, rest)| rest.iter().map(|[ab, bb]| ab / ((aa + least) * (bb + least)).sqrt()).collect()).collect();
    let at = best_path(line.len(), count, |i, k| fits[i][k] - FAR * place(k as f32).powi(2), JUMP, MOST);
    let shifts: Vec<[f32; 1]> = at.iter().zip(&fits).map(|(&k, fit)| {
        let (l, m, r) = (fit[k.saturating_sub(1)], fit[k], fit[(k + 1).min(count - 1)]);
        let bend = l - 2.0 * m + r;
        [place(k as f32) + if bend.abs() > 1e-6 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) * ACROSS } else { 0.0 }]
    }).collect();
    let soft = softened(&shifts, 4.0);
    let whole = (2 * AMONG + 1) as f32;
    (0..line.len()).map(|i| {
        let k = at[i];
        let other = (0..count).filter(|&j| (j as f32 - k as f32).abs() * ACROSS > 0.7).map(|j| fits[i][j]).fold(-1.0, f32::max);
        Matched { way: ways[i], shift: shifts[i][0] * unit, fit: fits[i][k], margin: fits[i][k] - other, strong: [sums[i].0, sums[i].1[k][1]].map(|v| (v / whole).max(0.0).sqrt()), rough: (shifts[i][0] - soft[i][0]).abs() }
    }).collect()
}

/// A line of a part, for `borne_out`: its points, where they are said to go, whether it is an outline, which count.
type Slid = (Vec<Spot>, Vec<Spot>, bool, Vec<bool>);

/// Slides all lines of a part over their picture: does it fit best where it is said to be, and clearly?
fn borne_out(ours: &Seen, theirs: &Seen, lines: &[Slid], high: f32) -> Option<bool> {
    const FEWEST: usize = 8;
    let unit = high / 100.0;
    let slides: Vec<f32> = (0..23).map(|i| -4.4 + 0.4 * i as f32).collect();
    let own = steps(HALF, ACROSS * 1.5);
    let bell = bell(&own);
    let own: Vec<f32> = own.iter().map(|d| d * unit).collect();
    let mut points = Vec::new();
    for (line, moved, outline, keep) in lines.iter().filter(|l| l.3.iter().filter(|&&k| k).count() >= 4) {
        let ways = across(line);
        points.extend((0..line.len()).filter(|&i| keep[i]).map(|i| (line[i], plus(line[i], moved[i], 1.0), ways[i], *outline)));
    }
    if points.len() < FEWEST {
        return None;
    }
    let change = |seen: &Seen, p: Spot, way: Spot, outline: bool| {
        let mut row = seen.change(p, way, &own, outline);
        if outline {
            centred(&mut row, &bell);
        }
        row
    };
    let ways: Vec<Vec<f32>> = each_mixed(points.len(), |i| {
        let (at, to, way, outline) = points[i];
        let a = change(ours, at, way, outline);
        let aa = times(&a, &a, &bell);
        slides.iter().flat_map(|dy| slides.iter().map(move |dx| [dx * unit, dy * unit])).map(|d| {
            let b = change(theirs, plus(to, d, 1.0), way, outline);
            times(&a, &b, &bell) / ((aa + 0.1) * (times(&b, &b, &bell) + 0.1)).sqrt()
        }).collect()
    });
    let fits: Vec<f32> = (0..slides.len().pow(2)).map(|k| ways.iter().map(|w| w[k]).sum::<f32>() / points.len() as f32).collect();
    let best = (0..fits.len()).max_by(|a, b| fits[*a].total_cmp(&fits[*b]))?;
    let place = |k: usize| [slides[k % slides.len()], slides[k / slides.len()]];
    let other = (0..fits.len()).filter(|&k| length(less(place(k), place(best))) > 1.2).map(|k| fits[k]).fold(f32::MIN, f32::max);
    Some(length(place(best)) <= 0.85 && (fits[best] - other >= 0.05 || fits[best] >= 0.6))
}

/// The landmarks and how each has moved, carried to any place on the head.
struct Carried<'a> {
    homes: Vec<(Place, usize)>,
    moved: &'a [Spot],
}

impl Carried<'_> {
    /// Near landmarks count most, unsteady ones less.
    fn to<const N: usize>(&self, at: Place, value: impl Fn(usize) -> [f32; N], apart: impl Fn(usize) -> f32) -> [f32; N] {
        let mut near: Vec<(f32, usize)> = self.homes.iter().map(|(p, i)| (length(less(*p, at)), *i)).collect();
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let (mut sum, mut out) = (0.0, [0.0; N]);
        for &(d, i) in near.iter().take(8) {
            let g = ((-(d / 0.007).powi(2) / 2.0).exp() + 1e-6) / (apart(i).powi(2) + 0.0225);
            sum += g;
            (0..N).for_each(|c| out[c] += value(i)[c] * g);
        }
        out.map(|v| v / sum)
    }
}

/// So much of a picture is looked at around a head.
pub const AROUND: f32 = 1.15;

pub struct Finder {
    known: Known,
    mesh: Mesh,
    eyes: Eyes,
}

impl Finder {
    /// From the publishers' files: the network, and the head it knows the landmarks of.
    pub fn new(net: &[u8], mesh: &[u8]) -> Result<Finder, String> {
        let known = Known::read();
        let (net, mesh) = std::thread::scope(|s| { let net = s.spawn(|| Net::read(net)); (net.join().unwrap_or_else(|why| std::panic::resume_unwind(why)), Mesh::read(mesh, &PARTS)) });
        let (net, mesh) = (net?, mesh?);
        if known.marks.len() != LANDMARKS || net.takes() != [1, CROP, CROP, 3] {
            return Err("the network is not the one it should be".into());
        }
        let place: std::collections::HashMap<usize, usize> = known.marks.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        let mirror = known.marks.iter().enumerate().map(|(i, v)| place.get(&mesh.mirror[*v]).copied().unwrap_or(i)).collect();
        Ok(Finder { known, mesh, eyes: Eyes { net, rooms: Default::default(), mirror } })
    }

    /// The head in a picture.
    pub fn find(&self, picture: &Picture, stop: &AtomicBool) -> Result<Option<Frame>, Halt> {
        find(&self.eyes, picture, stop)
    }

    /// The head in a picture at a place where another has one, or near it.
    pub fn there(&self, picture: &Picture, near: Frame, stop: &AtomicBool) -> Result<Option<Frame>, Halt> {
        for by in [1.0, 1.7] {
            if let Some(frame) = there(&self.eyes, picture, Frame { side: near.side * by, ..near }, stop)? {
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    /// The lines of the head that both squares show, `AROUND` times as wide as the head.
    pub fn measure(&self, ours: &Picture, theirs: &Picture, stop: &AtomicBool) -> Result<Heads, Halt> {
        // One frame for both, so that what the network gets wrong it gets wrong alike.
        let first = Frame { middle: [ours.w as f32 / 2.0, ours.h as f32 / 2.0], side: ours.w as f32 / AROUND };
        let closer = self.eyes.passes(&[ours, theirs].map(|p| (p, first, plain())), stop)?;
        let frame = Frame::around(&closer[0].0).with(Frame::around(&closer[1].0));
        let looks: Vec<_> = [ours, theirs].into_iter().flat_map(|p| copies().into_iter().map(move |copy| (p, frame, copy))).collect();
        let mut seen = self.eyes.passes(&looks, stop)?.into_iter();
        let mut looked = || { let (at, off) = seen.by_ref().take(COPIES).unzip(); Looked { at, off } };
        let looked = [looked(), looked()];
        let shape = fitted(&self.mesh, &self.known.marks, &middles(&looked[0].at), &middles_of(&looked[0].off), ours.w, ours.h);
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
        }
        Ok(lines(&self.known, &self.mesh, &shape, ours, theirs, &looked))
    }
}

fn lines(known: &Known, mesh: &Mesh, shape: &Shape, ours: &Picture, theirs: &Picture, looked: &[Looked; 2]) -> Heads {
    let percent = 100.0 / shape.high;
    let (first, apart) = moves(&looked[0], &looked[1]);
    let sure: Vec<f32> = middles_of(&looked[1].off).into_iter().map(|v| v * percent).collect();
    let apart: Vec<f32> = apart.into_iter().map(|v| v * percent).collect();
    let faces: Vec<bool> = known.marks.iter().map(|&v| shape.facing[v] > 0.05).collect();
    // Near landmarks together, by how sure each is.
    let moved: Vec<Spot> = each(first.len(), |i| {
        let (mut sum, mut out) = (0.0, [0.0; 2]);
        for j in 0..first.len() {
            let d = length(less(mesh.places[known.marks[i]], mesh.places[known.marks[j]])) * 1000.0;
            let counts = if faces[j] && shape.seen[known.marks[j]] { 1.0 } else { 1e-6 };
            let g = (-d * d / 98.0).exp() / sure[j].powi(2) * counts;
            sum += g;
            (0..2).for_each(|c| out[c] += first[j][c] * g);
        }
        out.map(|v| v / sum)
    });
    let carried = Carried { homes: known.marks.iter().enumerate().filter(|(i, _)| faces[*i]).map(|(i, &v)| (mesh.places[v], i)).collect(), moved: &moved };
    let views = [Seen::of(ours, shape.high), Seen::of(theirs, shape.high)];
    let visible = |v: usize, outline: bool| shape.seen[v] && (outline || shape.facing[v] > 0.05);
    let mut slid: Vec<Vec<Slid>> = AREAS.iter().map(|_| Vec::new()).collect();
    // Every point that was looked for, and whether it is sure by itself.
    let mut found: Vec<(Found, bool)> = Vec::new();
    // The middle of the face, which the jaw goes around.
    let seen_marks: Vec<Spot> = known.marks.iter().enumerate().filter(|(i, _)| faces[*i]).map(|(_, &v)| shape.at[v]).collect();
    let middle = seen_marks.iter().fold([0.0; 2], |sum, p| plus(sum, *p, 1.0 / seen_marks.len().max(1) as f32));
    let front = shape.turned.abs() <= FRONT;
    for line in drawn(mesh, &known.lines, shape, ours.w, ours.h) {
        let Some(part) = AREAS.iter().position(|area| area.1.contains(&line.name)) else { continue };
        let jaw = front && line.name == "jaw_and_chin_outline";
        let at_steps = |step: f32| resampled(&line.at, step * shape.high / 100.0);
        if let Some((at, next)) = at_steps(1.5 * ALONG).filter(|_| !jaw) {
            let moved = next.iter().map(|&i| carried.to(line.home[i], |k| carried.moved[k], |_| 0.2)).collect();
            let keep = next.iter().map(|&i| visible(line.vertex[i], line.outline)).collect();
            slid[part].push((at, moved, line.outline, keep));
        }
        if line.name.starts_with("iris") {
            continue;
        }
        let Some((at, next)) = at_steps(ALONG) else { continue };
        let moved = softened(&next.iter().map(|&i| carried.to(line.home[i], |k| carried.moved[k], |k| apart[k])).collect::<Vec<_>>(), 3.0);
        let shows: Vec<bool> = next.iter().map(|&i| visible(line.vertex[i], line.outline)).collect();
        let steady = || next.iter().map(|&i| carried.to(line.home[i], |k| [apart[k]], |k| apart[k])[0]).collect::<Vec<f32>>();
        if jaw {
            let out = edges::outward(&at, middle);
            let steady = steady();
            let edges = edges::outline(&known.edges, &views, &at, &moved, &steady, &out, shape.high);
            let sure = long_runs(&edges.iter().zip(&shows).map(|(edge, &shows)| shows && edge.risk < JAW_RISK).collect::<Vec<_>>(), FEWEST);
            for (i, edge) in edges.into_iter().enumerate().filter(|(i, _)| shows[*i]) {
                found.push((Found { at: edge.ours, to: edge.theirs, across: out[i], risk: edge.risk, part }, sure[i]));
            }
        } else {
            let steady = steady();
            for (i, m) in matched(&views[0], &views[1], &at, &moved, shape.high, line.outline).into_iter().enumerate().filter(|(i, _)| shows[*i]) {
                let log = |v: f32| v.max(0.01).ln();
                let side = shape.turned.abs();
                let flag = |is: bool| is as u8 as f32;
                let risk = known.risk([m.fit, m.margin, log(m.strong[0]), log(m.strong[1]), log(m.rough), log(m.shift.abs() * percent), log(steady[i]), flag(line.outline), flag(side > 60.0), flag(side > 15.0 && side <= 60.0)]);
                found.push((Found { at: at[i], to: plus(plus(at[i], moved[i], 1.0), m.way, m.shift), across: m.way, risk, part }, risk < RISK));
            }
        }
    }
    let borne: Vec<Option<bool>> = slid.iter().map(|lines| borne_out(&views[0], &views[1], lines, shape.high)).collect();
    let part_of = |name: &str| AREAS.iter().position(|area| area.0 == name).unwrap_or(0);
    let jaw = part_of("jaw");
    let all = |part: usize| found.iter().filter(|f| f.0.part == part).count();
    let visible_points: Vec<usize> = (0..AREAS.len()).map(all).collect();
    // The jaw of a front view is judged point by point, every other line as its part is.
    found.retain(|(f, sure)| *sure && (front && f.part == jaw || borne[f.part] == Some(true)));
    let mut points: Vec<Found> = found.into_iter().map(|f| f.0).collect();
    let on = |points: &[Found], part: usize| points.iter().filter(|f| f.part == part).count();
    let mut partly = 0;
    if front {
        let count = on(&points, jaw);
        if (count as f32) < LEAST * visible_points[jaw] as f32 {
            points.retain(|f| f.part != jaw);
        }
        if (on(&points, jaw) as f32) < WHOLE * visible_points[jaw] as f32 {
            partly |= 1 << jaw;
        }
    }
    let bits = |is: &dyn Fn(usize) -> bool| (0..AREAS.len()).filter(|&a| is(a)).fold(0, |all, a| all | 1 << a);
    let shown = bits(&|a| if a == jaw && front { visible_points[a] > 0 } else { !slid[a].is_empty() && (borne[a].is_some() || visible_points[a] > 0) });
    let holds = |of: &dyn Fn(usize) -> bool, margin: f32| {
        let b = (0..mesh.places.len()).filter(|&v| of(v)).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, v| { let p = shape.at[v]; [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])] });
        [b[0] - margin, b[1] - margin, b[2] + margin, b[3] + margin]
    };
    let around = holds(&|v| mesh.parts[v] & HIDDEN == 0 && mesh.places[v][1] > 0.16, 0.06 * shape.high);
    let face = holds(&|v| mesh.parts[v] & (FACE | CHIN | NOSE) != 0, 0.02 * shape.high);
    let measured = bits(&|a| points.iter().any(|f| f.part == a));
    Heads { high: shape.high, points, shown, borne: measured, partly: partly & measured, around, face }
}
