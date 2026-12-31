//! Point pairs: where a point is in theirs, where ours has the same point, how sure that is, and its part if known.
//! Out of them: whether all of ours is moved, the places that moved together, and the areas nothing is known about.
//!
//! Some pairs are wrong. A pair counts only where its neighbours say the same, so a lone or unsure point makes no place.

/// Pairs less sure than this are left out.
pub const SURE: f32 = 0.5;

/// A position or a move, in theirs pixels.
pub type Spot = [f32; 2];

#[derive(Clone, Debug)]
pub struct Pair {
    pub ours: Spot,
    pub theirs: Spot,
    pub sure: f32,
    pub part: String,
}

/// One pair to a line: `ours_x ours_y theirs_x theirs_y sure [part]`, each position in the pixels of its own picture,
/// from the upper left. Lines that are empty or begin with `#` say nothing.
pub fn read(text: &str) -> Result<Vec<Pair>, String> {
    let mut pairs = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let values: Vec<f32> = words.by_ref().take(5).filter_map(|w| w.parse().ok()).filter(|v: &f32| v.is_finite()).collect();
        let &[ox, oy, tx, ty, sure] = &values[..] else {
            return Err(format!("line {}: want `ours_x ours_y theirs_x theirs_y sure [part]`", number + 1));
        };
        if !(0.0..=1.0).contains(&sure) {
            return Err(format!("line {}: how sure is from 0 to 1, not {sure}", number + 1));
        }
        let part = words.collect::<Vec<_>>().join(" ");
        pairs.push(Pair { ours: [ox, oy], theirs: [tx, ty], sure, part });
    }
    Ok(pairs)
}

/// How all of ours lies against theirs.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Where the middle of the measured points sits in ours, minus where it sits in theirs.
    pub shift: Spot,
    /// Ours is this many times theirs.
    pub size: f32,
    /// Degrees ours is turned, clockwise.
    pub tilt: f32,
    /// ours = (a + bi) * theirs + (x + yi)
    map: [f32; 4],
}

impl Camera {
    pub fn carry(&self, p: Spot) -> Spot {
        let [a, b, x, y] = self.map;
        [a * p[0] - b * p[1] + x, b * p[0] + a * p[1] + y]
    }
}

pub struct Point {
    pub theirs: Spot,
    /// How far ours is from where it belongs, after the camera error if there is one.
    pub off: Spot,
    pub sure: f32,
    pub part: String,
    /// It sits where it belongs, and its neighbours do not all say otherwise.
    still: bool,
    /// Still, or of a place: it may be shown.
    pub shown: bool,
}

pub struct Place {
    /// Indices into `Analysis::points`.
    pub members: Vec<usize>,
    /// Left, top, right, bottom of its points in theirs.
    pub area: [f32; 4],
    /// How far, in percent of the picture's height: nine in ten of its points are off by less.
    pub far: f32,
    /// "mouth", or where it is in words.
    pub name: String,
    /// "ours is 2.1 % lower"
    pub what: String,
    pub weight: f32,
}

pub struct Analysis {
    pub points: Vec<Point>,
    /// The largest and surest first.
    pub places: Vec<Place>,
    pub camera: Option<Camera>,
    /// What the points say and the pictures do not bear out.
    pub unsure: Vec<Place>,
    pub unsure_camera: Option<Camera>,
    /// The picture in squares of `cell` pixels: how far the next shown point is from the middle of each. Up to 1 is measured.
    away: Vec<f32>,
    across: usize,
    down: usize,
    cell: f32,
    pub w: f32,
    pub h: f32,
    /// Moves no longer than this are none.
    tolerance: f32,
    /// How far apart neighbours are at most.
    radius: f32,
    /// How far from a shown point is still measured.
    cover: f32,
}

/// What the pictures say to a move the points claim.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Borne,
    Unclear,
    Against,
}

impl Analysis {
    /// Where ours has a point of theirs if nothing but the camera is off.
    pub fn due(&self, theirs: Spot) -> Spot {
        self.camera.map_or(theirs, |c| c.carry(theirs))
    }

    /// Keeps of each place what `judge` finds borne out by the pictures. The rest goes to `unsure`, and its points are
    /// shown no more. So does all that lies around the points of a place that `denied` gives: there the pictures say
    /// something else, and then the points beside it are not to be trusted either.
    pub fn settle(&mut self, denied: impl Fn(&Analysis, &[usize]) -> Vec<usize>, judge: impl Fn(&Analysis, &[usize]) -> Verdict) {
        let (mut borne, mut unsure) = (Vec::new(), Vec::new());
        for place in std::mem::take(&mut self.places) {
            let denied = denied(self, &place.members);
            let near = |i: usize| denied.iter().any(|&j| distance(self.points[i].theirs, self.points[j].theirs) < self.h * 0.12);
            let (mut rest, members): (Vec<usize>, Vec<usize>) = place.members.into_iter().partition(|&i| near(i));
            for part in self.joined(members) {
                if part.len() >= 3 {
                    self.halved(part, &judge, &mut borne, &mut rest);
                } else {
                    rest.extend(part);
                }
            }
            if rest.len() >= 3 {
                unsure.push(rest);
            }
        }
        let made = |from: Vec<Vec<usize>>| {
            let mut places: Vec<Place> = from.into_iter().map(|m| place(&self.points, m, self.tolerance, self.w, self.h)).collect();
            places.sort_by(|a, b| b.weight.total_cmp(&a.weight).then_with(|| a.members.cmp(&b.members)));
            places
        };
        (self.places, self.unsure) = (made(borne), made(unsure));
        self.show();
    }

    /// Points that hang together, once what was between them is gone.
    fn joined(&self, mut left: Vec<usize>) -> Vec<Vec<usize>> {
        let mut parts = Vec::new();
        while let Some(first) = left.pop() {
            let mut part = vec![first];
            let mut at = 0;
            while at < part.len() {
                let from = self.points[part[at]].theirs;
                let (near, far) = left.into_iter().partition(|&i| distance(self.points[i].theirs, from) <= self.radius);
                left = far;
                part.extend::<Vec<usize>>(near);
                at += 1;
            }
            part.sort_unstable();
            parts.push(part);
        }
        parts
    }

    /// A place that holds as a whole and in both its halves is one place. Otherwise each half stands for itself.
    fn halved(&self, mut members: Vec<usize>, judge: &impl Fn(&Analysis, &[usize]) -> Verdict, borne: &mut Vec<Vec<usize>>, rest: &mut Vec<usize>) {
        let whole = judge(self, &members);
        if members.len() < 8 {
            if whole == Verdict::Borne { borne.push(members) } else { rest.extend(members) }
            return;
        }
        let wide = |c: usize| {
            let at = || members.iter().map(|&i| self.points[i].theirs[c]);
            at().fold(f32::MIN, f32::max) - at().fold(f32::MAX, f32::min)
        };
        let c = if wide(0) > wide(1) { 0 } else { 1 };
        members.sort_by(|&i, &j| self.points[i].theirs[c].total_cmp(&self.points[j].theirs[c]).then(i.cmp(&j)));
        let half = members.len() / 2;
        if whole == Verdict::Borne && members.chunks(half + 1).all(|part| judge(self, part) != Verdict::Against) {
            borne.push(members);
            return;
        }
        let other = members.split_off(half);
        self.halved(members, judge, borne, rest);
        self.halved(other, judge, borne, rest);
    }

    /// Which points may be shown, and where nothing is known because none of those is near.
    fn show(&mut self) {
        let mut placed = vec![false; self.points.len()];
        for &i in self.places.iter().flat_map(|p| &p.members) {
            placed[i] = true;
        }
        for (point, placed) in self.points.iter_mut().zip(placed) {
            point.shown = point.still || placed;
        }
        let shown: Vec<Spot> = self.points.iter().filter(|p| p.shown).map(|p| p.theirs).collect();
        self.away = (0..self.across * self.down).map(|c| {
            let middle = [((c % self.across) as f32 + 0.5) * self.cell, ((c / self.across) as f32 + 0.5) * self.cell];
            shown.iter().map(|&p| distance(p, middle)).fold(self.w + self.h, f32::min) / self.cover
        }).collect();
    }

    /// How little is known about a spot: 0 where it is measured, 1 where no shown point is near, and smooth between.
    pub fn blind(&self, x: f32, y: f32) -> f32 {
        let at = |v: f32, count: usize| (v / self.cell - 0.5).clamp(0.0, count as f32 - 1.001).max(0.0);
        let (cx, cy) = (at(x, self.across), at(y, self.down));
        let (i, j) = (cx as usize, cy as usize);
        let (right, below) = ((i + 1).min(self.across - 1), (j + 1).min(self.down - 1));
        let away = |i: usize, j: usize| self.away[j * self.across + i];
        let row = |j: usize| away(i, j) + (away(right, j) - away(i, j)) * (cx - i as f32);
        ((row(j) + (row(below) - row(j)) * (cy - j as f32) - 1.0) / 0.8).clamp(0.0, 1.0)
    }

    /// The ninths of the picture that are mostly unmeasured, in words.
    pub fn blind_areas(&self) -> Vec<&'static str> {
        const NAMES: [&str; 9] = ["top left", "top", "top right", "left", "middle", "right", "bottom left", "bottom", "bottom right"];
        let mut areas = Vec::new();
        for (n, name) in NAMES.iter().enumerate() {
            let range = |k: usize, count: usize| k * count / 3..(k + 1) * count / 3;
            let cells: Vec<bool> = range(n / 3, self.down).flat_map(|y| range(n % 3, self.across).map(move |x| (x, y))).map(|(x, y)| self.away[y * self.across + x] > 1.0).collect();
            if cells.iter().filter(|&&b| b).count() * 10 > cells.len() * 7 {
                areas.push(*name);
            }
        }
        areas
    }

    /// What a view is off by, to tell the next call whether it got better: all its places, and the camera.
    pub fn score(&self) -> f32 {
        let camera = self.camera.map_or(0.0, |c| (c.shift[0].hypot(c.shift[1]) / self.h * 100.0 + (c.size - 1.0).abs() * 50.0 + c.tilt.abs()) * 3.0);
        self.places.iter().map(|p| p.weight).sum::<f32>() + camera
    }
}

/// The largest group of neighbours among `moves` (where, and how far) that say the same.
pub fn alike(moves: &[(usize, Spot, Spot)], h: f32) -> Vec<usize> {
    let group = |m: &(usize, Spot, Spot)| moves.iter().filter(|n| distance(m.1, n.1) < h * 0.05 && distance(m.2, n.2) < h * 0.006).map(|n| n.0).collect::<Vec<usize>>();
    moves.iter().map(group).max_by_key(Vec::len).unwrap_or_default()
}

pub fn distance(a: Spot, b: Spot) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// (ours, theirs, weight) -> the similarity that takes theirs to ours with the least weighted squares.
fn fitted(pairs: &[(Spot, Spot, f32)]) -> Option<[f32; 4]> {
    let total: f64 = pairs.iter().map(|p| p.2 as f64).sum();
    if pairs.len() < 2 || total <= 0.0 {
        return None;
    }
    let mean = |pick: fn(&(Spot, Spot, f32)) -> Spot, c: usize| pairs.iter().map(|p| pick(p)[c] as f64 * p.2 as f64).sum::<f64>() / total;
    let o = [mean(|p| p.0, 0), mean(|p| p.0, 1)];
    let t = [mean(|p| p.1, 0), mean(|p| p.1, 1)];
    let (mut a, mut b, mut spread) = (0.0f64, 0.0f64, 0.0f64);
    for p in pairs {
        let (ox, oy) = (p.0[0] as f64 - o[0], p.0[1] as f64 - o[1]);
        let (tx, ty) = (p.1[0] as f64 - t[0], p.1[1] as f64 - t[1]);
        let w = p.2 as f64;
        a += w * (tx * ox + ty * oy);
        b += w * (tx * oy - ty * ox);
        spread += w * (tx * tx + ty * ty);
    }
    if spread < 1.0 {
        return None;
    }
    let (a, b) = (a / spread, b / spread);
    Some([a as f32, b as f32, (o[0] - a * t[0] + b * t[1]) as f32, (o[1] - b * t[0] - a * t[1]) as f32])
}

/// The camera error most pairs agree on, however many others are wrong: tried from two pairs at a time, then fitted.
fn camera(pairs: &[(Spot, Spot, f32)], h: f32) -> Option<Camera> {
    if pairs.len() < 8 {
        return None;
    }
    let reach = (h * 0.012).max(3.0);
    let off = |map: &[f32; 4], p: &(Spot, Spot, f32)| {
        let [a, b, x, y] = *map;
        distance([a * p.1[0] - b * p.1[1] + x, b * p.1[0] + a * p.1[1] + y], p.0)
    };
    let score = |map: &[f32; 4]| pairs.iter().map(|p| p.2 * (1.0 - (off(map, p) / reach).powi(2)).max(0.0)).sum::<f32>();
    let still = [1.0, 0.0, 0.0, 0.0];
    let mut best = (score(&still), still);
    // Always the same tries for the same pairs.
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % pairs.len()
    };
    for _ in 0..600 {
        let (p, q) = (&pairs[next()], &pairs[next()]);
        if distance(p.1, q.1) < h * 0.15 {
            continue;
        }
        let Some(map) = fitted(&[(p.0, p.1, 1.0), (q.0, q.1, 1.0)]) else { continue };
        let size = map[0].hypot(map[1]);
        if !(0.7..1.4).contains(&size) || map[1].atan2(map[0]).abs() > 0.35 {
            continue;
        }
        let value = score(&map);
        if value > best.0 {
            best = (value, map);
        }
    }
    for _ in 0..3 {
        let near: Vec<(Spot, Spot, f32)> = pairs.iter().filter(|p| off(&best.1, p) < reach).copied().collect();
        let Some(map) = fitted(&near) else { break };
        best = (score(&map), map);
    }
    let map = best.1;
    let near: Vec<&(Spot, Spot, f32)> = pairs.iter().filter(|p| off(&map, p) < reach).collect();
    // Points of one small part do not speak for the whole.
    let wide = |c: usize| near.iter().map(|p| p.1[c]).fold(f32::MIN, f32::max) - near.iter().map(|p| p.1[c]).fold(f32::MAX, f32::min);
    if near.len() < 8 || near.len() * 5 < pairs.len() * 2 || wide(0).max(wide(1)) < h * 0.35 || wide(0).min(wide(1)) < h * 0.12 {
        return None;
    }
    if best.0 < score(&still) * 1.2 + 2.0 {
        return None;
    }
    let count = near.len() as f32;
    let middle = [near.iter().map(|p| p.1[0]).sum::<f32>() / count, near.iter().map(|p| p.1[1]).sum::<f32>() / count];
    let mut camera = Camera { shift: [0.0; 2], size: map[0].hypot(map[1]), tilt: map[1].atan2(map[0]).to_degrees(), map };
    let there = camera.carry(middle);
    camera.shift = [there[0] - middle[0], there[1] - middle[1]];
    (camera.shift[0].hypot(camera.shift[1]) > h * 0.006 || (camera.size - 1.0).abs() > 0.012 || camera.tilt.abs() > 0.8).then_some(camera)
}

/// Where a spot lies, in words.
fn zone(p: Spot, w: f32, h: f32) -> String {
    let percent = |v: f32, of: f32| ((v / of * 20.0).round() * 5.0).clamp(0.0, 100.0);
    format!("{} % across, {} % down", percent(p[0], w), percent(p[1], h))
}

/// All of it in theirs pixels: `pairs` already brought to their size.
pub fn analyse(pairs: &[Pair], w: f32, h: f32) -> Analysis {
    let sure = sure(pairs, w, h);
    let camera = camera(&sure.iter().map(|p| (p.ours, p.theirs, p.sure)).collect::<Vec<_>>(), h);
    under(&sure, camera, w, h)
}

/// The same with the camera taken as right.
pub fn analyse_still(pairs: &[Pair], w: f32, h: f32) -> Analysis {
    under(&sure(pairs, w, h), None, w, h)
}

fn sure(pairs: &[Pair], w: f32, h: f32) -> Vec<&Pair> {
    pairs.iter().filter(|p| p.sure >= SURE && p.theirs[0] >= 0.0 && p.theirs[1] >= 0.0 && p.theirs[0] < w && p.theirs[1] < h).collect()
}

fn under(sure: &[&Pair], camera: Option<Camera>, w: f32, h: f32) -> Analysis {
    let mut points: Vec<Point> = sure.iter().map(|p| {
        let due = camera.map_or(p.theirs, |c| c.carry(p.theirs));
        Point { theirs: p.theirs, off: [p.ours[0] - due[0], p.ours[1] - due[1]], sure: p.sure, part: p.part.clone(), still: false, shown: false }
    }).collect();
    let n = points.len();
    let tolerance = (h * 0.006).max(2.0);
    // The neighbourhood follows how close the points lie.
    let nearest: Vec<f32> = (0..n).map(|i| (0..n).filter(|&j| j != i).map(|j| distance(points[i].theirs, points[j].theirs)).fold(f32::MAX, f32::min)).collect();
    let radius = (median(nearest) * 2.6).clamp(h * 0.05, h * 0.16);
    let neighbours: Vec<Vec<usize>> = (0..n).map(|i| {
        let mut near: Vec<(f32, usize)> = (0..n).filter(|&j| j != i).map(|j| (distance(points[i].theirs, points[j].theirs), j)).filter(|&(d, _)| d <= radius).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().take(12).map(|(_, j)| j).collect()
    }).collect();
    // Two points say the same where their moves differ by no more than a smooth change of shape would.
    let alike = |i: usize, j: usize| distance(points[i].off, points[j].off) <= tolerance.max(0.35 * distance(points[i].theirs, points[j].theirs));
    let moved: Vec<bool> = points.iter().map(|p| p.off[0].hypot(p.off[1]) > tolerance).collect();
    let held: Vec<bool> = (0..n).map(|i| {
        let same = neighbours[i].iter().filter(|&&j| alike(i, j)).count();
        same >= 2 && same * 100 >= neighbours[i].len() * 45
    }).collect();
    let mut group: Vec<usize> = (0..n).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    for i in 0..n {
        for &j in &neighbours[i] {
            if moved[i] && moved[j] && held[i] && held[j] && alike(i, j) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut together: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in (0..n).filter(|&i| moved[i] && held[i]) {
        together.entry(root(&mut group, i)).or_default().push(i);
    }
    let mut places = Vec::new();
    for members in together.into_values().filter(|m| m.len() >= 3) {
        places.push(place(&points, members, tolerance, w, h));
    }
    places.sort_by(|a, b| b.weight.total_cmp(&a.weight).then_with(|| a.members.cmp(&b.members)));
    let still: Vec<bool> = (0..n).map(|i| {
        // A point that says "no move" in the middle of a part that moved is a wrong one, not a right one.
        let otherwise = neighbours[i].iter().filter(|&&j| moved[j] && held[j] && !alike(i, j)).count();
        !moved[i] && otherwise * 100 <= neighbours[i].len() * 55
    }).collect();
    for (point, still) in points.iter_mut().zip(still) {
        point.still = still;
    }
    let cell = (h / 48.0).max(4.0);
    let (across, down) = (((w / cell).ceil() as usize).max(1), ((h / cell).ceil() as usize).max(1));
    let cover = (radius * 0.75).max(h * 0.045);
    let mut analysis = Analysis { points, places, camera, unsure: Vec::new(), unsure_camera: None, away: Vec::new(), across, down, cell, w, h, tolerance, radius, cover };
    analysis.show();
    analysis
}

fn place(points: &[Point], members: Vec<usize>, tolerance: f32, w: f32, h: f32) -> Place {
    let of = |f: &dyn Fn(&Point) -> f32| members.iter().map(|&i| f(&points[i])).collect::<Vec<f32>>();
    let by = [median(of(&|p| p.off[0])), median(of(&|p| p.off[1]))];
    let mut lengths = of(&|p| p.off[0].hypot(p.off[1]));
    lengths.sort_by(f32::total_cmp);
    let far = lengths[(lengths.len() - 1) * 9 / 10] / h * 100.0;
    let count = members.len() as f32;
    let centre = [of(&|p| p.theirs[0]).iter().sum::<f32>() / count, of(&|p| p.theirs[1]).iter().sum::<f32>() / count];
    let mean = [of(&|p| p.off[0]).iter().sum::<f32>() / count, of(&|p| p.off[1]).iter().sum::<f32>() / count];
    // Larger or smaller: moves that point away from the middle, or towards it.
    let (mut out, mut spread) = (0.0f32, 0.0f32);
    for &i in &members {
        let p = &points[i];
        let arm = [p.theirs[0] - centre[0], p.theirs[1] - centre[1]];
        out += arm[0] * (p.off[0] - mean[0]) + arm[1] * (p.off[1] - mean[1]);
        spread += arm[0] * arm[0] + arm[1] * arm[1];
    }
    let grown = out / spread.max(1.0);
    let effect = grown.abs() * (spread / count).sqrt() * 1.4;
    let length = by[0].hypot(by[1]);
    let what = if effect > length && effect > tolerance {
        format!("ours is {:.0} % too {} here", grown.abs() * 100.0, if grown > 0.0 { "large" } else { "small" })
    } else if length > tolerance * 0.6 {
        let vertical = if by[1] > 0.0 { "lower" } else { "higher" };
        let level = if by[0] > 0.0 { "further right" } else { "further left" };
        let way = match (by[1].abs() * 2.2 >= by[0].abs(), by[0].abs() * 2.2 >= by[1].abs()) {
            (true, true) => format!("{vertical} and {level}"),
            (true, false) => vertical.to_string(),
            _ => level.to_string(),
        };
        format!("ours is {:.1} % {way}", length / h * 100.0)
    } else {
        format!("ours has another shape, off by {far:.1} %")
    };
    let mut names: std::collections::BTreeMap<&str, usize> = Default::default();
    for &i in members.iter().filter(|&&i| !points[i].part.is_empty()) {
        *names.entry(points[i].part.as_str()).or_default() += 1;
    }
    let name = names.into_iter().max_by_key(|&(_, count)| count).filter(|&(_, count)| count * 2 >= members.len()).map_or_else(|| zone(centre, w, h), |(name, _)| name.to_string());
    let xs = of(&|p| p.theirs[0]);
    let ys = of(&|p| p.theirs[1]);
    let low = |v: &[f32]| v.iter().copied().fold(f32::MAX, f32::min);
    let high = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max);
    let area = [low(&xs), low(&ys), high(&xs), high(&ys)];
    let weight = far * of(&|p| p.sure).iter().sum::<f32>().sqrt();
    Place { members, area, far, name, what, weight }
}
