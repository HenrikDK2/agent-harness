//! Runs a small network on the processor, straight from its publisher's file (TensorFlow Lite), with no other program.
//!
//! It knows only the kinds of steps that the face detector has, and says so of any other. Nearly all of the work is
//! multiplying matrices; many copies of a picture are looked at side by side, so one run stays on one thread.

const NOT: &str = "the file is not the network it should be";

/// Numbers in rows, the last side running fastest. Whole numbers and yes or no are kept as such numbers too.
#[derive(Clone, Default)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pair {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    /// 1 where the first is no larger.
    Within,
}

#[derive(Clone, Copy)]
enum Each {
    Abs,
    Sign,
    Exp,
    /// One by its root.
    Rooted,
    Gelu,
    Same,
}

enum Kind {
    Pair(Pair),
    Each(Each),
    /// `same`: padded so that a step of one keeps the size.
    Conv { deep: bool, same: bool, step: [usize; 2] },
    /// The second matrix lies on its side, as the weights of a layer do.
    Layer,
    Times { flip: [bool; 2] },
    Shape,
    Order(Vec<usize>),
    Mean,
    Softmax,
    Joined(usize),
    Where,
}

struct Step {
    kind: Kind,
    from: Vec<usize>,
    to: usize,
    /// Nothing below zero is let through.
    cut: bool,
    /// What no later step needs.
    done: Vec<usize>,
}

pub struct Net {
    steps: Vec<Step>,
    /// What each value has for a shape, and the numbers of those that are always the same.
    shapes: Vec<Vec<usize>>,
    fixed: Vec<Option<Tensor>>,
    input: usize,
    outputs: Vec<usize>,
}

/// Memory of values that are done, for the next ones. One for each thread.
#[derive(Default)]
pub struct Room(Vec<Vec<f32>>);

impl Room {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let fits = (0..self.0.len()).filter(|&i| self.0[i].capacity() >= count).min_by_key(|&i| self.0[i].capacity());
        let mut data = fits.map(|i| self.0.swap_remove(i)).unwrap_or_default();
        data.clear();
        data.resize(count, 0.0);
        data
    }
}

// ---- the file: tables that say where each of their fields lies

#[derive(Clone, Copy)]
struct Table<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Table<'a> {
    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.all.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    fn word(&self, at: usize) -> Option<usize> {
        self.bytes(at).map(|b| u32::from_le_bytes(b) as usize)
    }

    fn field(&self, n: usize) -> Option<usize> {
        let about = self.at.checked_add_signed(-(i32::from_le_bytes(self.bytes(self.at)?) as isize))?;
        let long = u16::from_le_bytes(self.bytes(about)?) as usize;
        let far = if 4 + 2 * n < long { u16::from_le_bytes(self.bytes(about + 4 + 2 * n)?) } else { 0 };
        (far != 0).then_some(self.at + far as usize)
    }

    fn number(&self, n: usize) -> i32 {
        self.field(n).and_then(|at| self.bytes(at)).map_or(0, i32::from_le_bytes)
    }

    fn small(&self, n: usize) -> i32 {
        self.field(n).and_then(|at| self.bytes::<1>(at)).map_or(0, |b| b[0] as i8 as i32)
    }

    /// Where a list begins, and how many are in it.
    fn list(&self, n: usize) -> Option<(usize, usize)> {
        let at = self.field(n)?;
        let at = at + self.word(at)?;
        Some((at + 4, self.word(at)?))
    }

    fn numbers(&self, n: usize) -> Vec<i32> {
        let Some((at, count)) = self.list(n) else { return Vec::new() };
        (0..count).map_while(|i| self.bytes(at + 4 * i).map(i32::from_le_bytes)).collect()
    }

    fn table(&self, at: usize) -> Option<Table<'a>> {
        Some(Table { at: at + self.word(at)?, ..*self })
    }

    fn tables(&self, n: usize) -> Vec<Table<'a>> {
        let Some((at, count)) = self.list(n) else { return Vec::new() };
        (0..count).map_while(|i| self.table(at + 4 * i)).collect()
    }
}

impl Net {
    pub fn read(file: &[u8]) -> Result<Net, String> {
        let model = Table { all: file, at: 0 }.table(0).ok_or(NOT)?;
        let codes: Vec<i32> = model.tables(1).iter().map(|c| c.small(0).max(c.number(3))).collect();
        let graph = *model.tables(2).first().ok_or(NOT)?;
        let buffers = model.tables(4);
        let (tensors, places) = (graph.tables(0), |v: Vec<i32>| v.into_iter().filter(|&v| v >= 0).map(|v| v as usize).collect::<Vec<_>>());
        let shapes: Vec<Vec<usize>> = tensors.iter().map(|t| places(t.numbers(0))).collect();
        let fixed: Vec<Option<Tensor>> = tensors.iter().zip(&shapes).map(|(tensor, shape)| {
            let (at, count) = buffers.get(tensor.number(2) as usize)?.list(0).filter(|b| b.1 > 0)?;
            let words = file.get(at..at + count)?.as_chunks::<4>().0.iter();
            let data = match tensor.small(1) {
                0 => words.map(|b| f32::from_le_bytes(*b)).collect(),
                2 => words.map(|b| i32::from_le_bytes(*b) as f32).collect(),
                _ => return None,
            };
            Some(Tensor { shape: shape.clone(), data })
        }).collect();
        if fixed.iter().flatten().any(|t| t.data.len() != t.shape.iter().product::<usize>()) {
            return Err(NOT.into());
        }
        let mut steps = Vec::new();
        for row in graph.tables(3) {
            let code = *codes.get(row.number(0) as usize).ok_or(NOT)?;
            let options = row.field(4).and_then(|at| row.table(at));
            let small = |n: usize| options.map_or(0, |o| o.small(n));
            let number = |n: usize| options.map_or(0, |o| o.number(n));
            let mut from = places(row.numbers(1));
            let to = *places(row.numbers(2)).first().ok_or(NOT)?;
            if from.is_empty() || from.iter().chain([&to]).any(|&i| i >= shapes.len()) {
                return Err(NOT.into());
            }
            let known = |n: usize| from.get(n).and_then(|&i| fixed[i].as_ref()).map(|t| t.data.iter().map(|v| *v as usize).collect::<Vec<_>>());
            let other = || format!("the network has a step that is not known here ({code})");
            let (kind, cut) = match code {
                0 => (Kind::Pair(Pair::Add), small(0)),
                41 => (Kind::Pair(Pair::Sub), small(0)),
                18 => (Kind::Pair(Pair::Mul), small(0)),
                42 => (Kind::Pair(Pair::Div), small(0)),
                57 => (Kind::Pair(Pair::Min), 0),
                63 => (Kind::Pair(Pair::Within), 0),
                101 => (Kind::Each(Each::Abs), 0),
                158 => (Kind::Each(Each::Sign), 0),
                47 => (Kind::Each(Each::Exp), 0),
                76 => (Kind::Each(Each::Rooted), 0),
                53 => (Kind::Each(Each::Same), 0),
                150 if small(0) == 1 => (Kind::Each(Each::Gelu), 0),
                3 if number(4).max(1) == 1 && number(5).max(1) == 1 => (Kind::Conv { deep: false, same: small(0) == 0, step: [number(2).max(1) as usize, number(1).max(1) as usize] }, small(3)),
                4 if number(3) == 1 && number(5).max(1) == 1 && number(6).max(1) == 1 => (Kind::Conv { deep: true, same: small(0) == 0, step: [number(2).max(1) as usize, number(1).max(1) as usize] }, small(4)),
                9 => (Kind::Layer, small(0)),
                126 => (Kind::Times { flip: [small(0) != 0, small(1) != 0] }, 0),
                22 => (Kind::Shape, 0),
                39 => (Kind::Order(known(1).ok_or_else(other)?), 0),
                40 if known(1).is_some_and(|by| by == [shapes[from[0]].len() - 1]) => (Kind::Mean, 0),
                25 => (Kind::Softmax, 0),
                2 => (Kind::Joined(number(0).rem_euclid(shapes[to].len() as i32) as usize), small(1)),
                64 | 123 => (Kind::Where, 0),
                _ => return Err(other()),
            };
            let need = match kind { Kind::Pair(_) | Kind::Conv { .. } | Kind::Layer | Kind::Times { .. } => 2, Kind::Where => 3, _ => 1 };
            if from.len() < need || !(0..=1).contains(&cut) {
                return Err(other());
            }
            if matches!(kind, Kind::Shape | Kind::Order(_) | Kind::Mean) {
                from.truncate(1);
            }
            steps.push(Step { kind, from, to, cut: cut == 1, done: Vec::new() });
        }
        let outputs = places(graph.numbers(2));
        let input = *places(graph.numbers(1)).first().ok_or(NOT)?;
        let mut needed: Vec<bool> = (0..shapes.len()).map(|i| fixed[i].is_some() || outputs.contains(&i)).collect();
        for step in steps.iter_mut().rev() {
            for &i in &step.from {
                if !std::mem::replace(&mut needed[i], true) {
                    step.done.push(i);
                }
            }
        }
        Ok(Net { steps, shapes, fixed, input, outputs })
    }

    /// The size of what it looks at: one picture, its height, its width, its colours.
    pub fn takes(&self) -> &[usize] {
        &self.shapes[self.input]
    }

    pub fn run(&self, picture: Vec<f32>, room: &mut Room) -> Result<Vec<Tensor>, String> {
        if picture.len() != self.takes().iter().product::<usize>() {
            return Err("the picture has another size than the network takes".into());
        }
        let mut made: Vec<Option<Tensor>> = vec![None; self.shapes.len()];
        made[self.input] = Some(Tensor { shape: self.takes().to_vec(), data: picture });
        for step in &self.steps {
            let mut out = Tensor { shape: self.shapes[step.to].clone(), data: Vec::new() };
            let count = out.shape.iter().product();
            if matches!(step.kind, Kind::Shape | Kind::Each(Each::Same)) && step.done.contains(&step.from[0]) {
                out.data = made[step.from[0]].take().ok_or(NOT)?.data;
            } else {
                out.data = room.take(count);
                let from: Vec<&Tensor> = step.from.iter().map(|&i| made[i].as_ref().or(self.fixed[i].as_ref()).ok_or(NOT)).collect::<Result<_, _>>()?;
                step.kind.work(&from, &mut out, room).ok_or(NOT)?;
            }
            if out.data.len() != count {
                return Err(NOT.into());
            }
            if step.cut {
                out.data.iter_mut().for_each(|v| *v = v.max(0.0));
            }
            for &i in &step.done {
                room.0.extend(made[i].take().map(|t| t.data));
            }
            made[step.to] = Some(out);
        }
        let out: Vec<Tensor> = self.outputs.iter().map(|&i| made[i].take().ok_or(NOT)).collect::<Result<_, _>>()?;
        if out.iter().any(|t| t.data.iter().any(|v| !v.is_finite())) {
            return Err("the network gave no numbers".into());
        }
        Ok(out)
    }
}

// ---- the steps. `None`: the shapes do not fit together.

impl Kind {
    fn work(&self, from: &[&Tensor], out: &mut Tensor, room: &mut Room) -> Option<()> {
        let a = from[0];
        let last = *a.shape.last().unwrap_or(&1);
        match self {
            Kind::Pair(pair) => match pair {
                Pair::Add => paired(a, from[1], out, |a, b| a + b),
                Pair::Sub => paired(a, from[1], out, |a, b| a - b),
                Pair::Mul => paired(a, from[1], out, |a, b| a * b),
                Pair::Div => paired(a, from[1], out, |a, b| a / b),
                Pair::Min => paired(a, from[1], out, f32::min),
                Pair::Within => paired(a, from[1], out, |a, b| (a <= b) as u8 as f32),
            },
            Kind::Each(each) => {
                if a.data.len() != out.data.len() {
                    return None;
                }
                let mut all = |of: &dyn Fn(&mut [f32])| {
                    out.data.copy_from_slice(&a.data);
                    of(&mut out.data);
                };
                match each {
                    Each::Abs => all(&|v| v.iter_mut().for_each(|v| *v = v.abs())),
                    Each::Sign => all(&|v| v.iter_mut().for_each(|v| *v = (*v > 0.0) as u8 as f32 - (*v < 0.0) as u8 as f32)),
                    Each::Exp => all(&|v| v.iter_mut().for_each(|v| *v = v.exp())),
                    Each::Rooted => all(&|v| v.iter_mut().for_each(|v| *v = 1.0 / v.sqrt())),
                    Each::Gelu => all(&|v| v.iter_mut().for_each(|v| *v = gelu(*v))),
                    Each::Same => all(&|_| {}),
                }
                Some(())
            }
            Kind::Conv { deep, same, step } => conv(from, out, *deep, *same, *step, room),
            Kind::Layer => {
                let &[rows, columns] = &from[1].shape[..] else { return None };
                if columns != last {
                    return None;
                }
                times(&a.data, false, &from[1].data, true, [a.data.len() / last, last, rows], &mut out.data)?;
                add_to_each(&mut out.data, from.get(2))
            }
            Kind::Times { flip } => {
                let size = |t: &Tensor, flip: bool| { let n = t.shape.len(); let (r, c) = (*t.shape.get(n.wrapping_sub(2))?, *t.shape.get(n.wrapping_sub(1))?); Some(if flip { (c, r) } else { (r, c) }) };
                let ((n, k), (other, m)) = (size(a, flip[0])?, size(from[1], flip[1])?);
                let (each, second, made) = (n * k, k * m, n * m);
                if k != other || each * second == 0 || out.data.len() / made != a.data.len() / each {
                    return None;
                }
                for (i, out) in out.data.chunks_exact_mut(made).enumerate() {
                    // One second matrix may be for all of the first ones.
                    let j = if from[1].data.len() == second { 0 } else { i };
                    times(a.data.get(i * each..(i + 1) * each)?, flip[0], from[1].data.get(j * second..(j + 1) * second)?, flip[1], [n, k, m], out)?;
                }
                Some(())
            }
            Kind::Shape => {
                out.data.clear();
                out.data.extend_from_slice(&a.data);
                Some(())
            }
            Kind::Order(order) => ordered(a, order, out),
            Kind::Mean => {
                let rows = a.data.chunks_exact(last);
                (rows.len() == out.data.len()).then(|| out.data.iter_mut().zip(rows).for_each(|(out, row)| *out = row.iter().sum::<f32>() / last as f32))
            }
            Kind::Softmax => {
                if a.data.len() != out.data.len() {
                    return None;
                }
                for (row, out) in a.data.chunks_exact(last).zip(out.data.chunks_exact_mut(last)) {
                    let most = row.iter().copied().fold(f32::MIN, f32::max);
                    out.iter_mut().zip(row).for_each(|(out, v)| *out = (v - most).exp());
                    let sum = 1.0 / out.iter().sum::<f32>();
                    out.iter_mut().for_each(|v| *v *= sum);
                }
                Some(())
            }
            Kind::Joined(side) => {
                let rows: usize = out.shape[..*side].iter().product();
                let mut at = 0;
                for row in 0..rows {
                    for t in from {
                        let long = t.data.len() / rows;
                        out.data.get_mut(at..at + long)?.copy_from_slice(&t.data[row * long..(row + 1) * long]);
                        at += long;
                    }
                }
                (at == out.data.len()).then_some(())
            }
            Kind::Where => {
                let of = |t: &Tensor, i: usize| if t.data.len() == 1 { Some(t.data[0]) } else { t.data.get(i).copied() };
                for i in 0..out.data.len() {
                    out.data[i] = if of(a, i)? != 0.0 { of(from[1], i)? } else { of(from[2], i)? };
                }
                Some(())
            }
        }
    }
}

/// The smooth step that the network was taught with, by its short formula.
fn gelu(v: f32) -> f32 {
    0.5 * v * (1.0 + (0.797_884_56 * (v + 0.044_715 * v * v * v)).tanh())
}

/// Each number with its partner; a side of one goes with all of the other's.
fn paired(a: &Tensor, b: &Tensor, out: &mut Tensor, of: impl Fn(f32, f32) -> f32) -> Option<()> {
    const SIDES: usize = 5;
    let sides = |t: &Tensor| { let mut all = [1; SIDES]; all.get_mut(SIDES.checked_sub(t.shape.len())?..)?.copy_from_slice(&t.shape); Some(all) };
    let (sa, sb, so) = (sides(a)?, sides(b)?, sides(out)?);
    if (0..SIDES).any(|c| so[c] != sa[c].max(sb[c]) || (sa[c] != so[c] && sa[c] != 1) || (sb[c] != so[c] && sb[c] != 1)) {
        return None;
    }
    let steps = |s: [usize; SIDES]| { let mut by = [0; SIDES]; let mut far = 1; for c in (0..SIDES).rev() { by[c] = if s[c] == 1 { 0 } else { far }; far *= s[c]; } by };
    let (ba, bb, long) = (steps(sa), steps(sb), so[SIDES - 1]);
    for (n, row) in out.data.chunks_exact_mut(long.max(1)).enumerate() {
        let (mut left, mut ia, mut ib) = (n, 0, 0);
        for c in (0..SIDES - 1).rev() {
            let at = left % so[c];
            left /= so[c];
            ia += at * ba[c];
            ib += at * bb[c];
        }
        match (ba[SIDES - 1], bb[SIDES - 1]) {
            (0, 0) => row.fill(of(a.data[ia], b.data[ib])),
            (0, _) => { let a = a.data[ia]; row.iter_mut().zip(&b.data[ib..ib + long]).for_each(|(out, b)| *out = of(a, *b)) }
            (_, 0) => { let b = b.data[ib]; row.iter_mut().zip(&a.data[ia..ia + long]).for_each(|(out, a)| *out = of(*a, b)) }
            _ => row.iter_mut().zip(a.data[ia..ia + long].iter().zip(&b.data[ib..ib + long])).for_each(|(out, (a, b))| *out = of(*a, *b)),
        }
    }
    Some(())
}

/// The sides of `a` in another order.
fn ordered(a: &Tensor, order: &[usize], out: &mut Tensor) -> Option<()> {
    let n = a.shape.len();
    if order.len() != n || n == 0 || (0..n).any(|c| !order.contains(&c)) || (0..n).any(|c| out.shape.get(c) != Some(&a.shape[order[c]])) {
        return None;
    }
    let far = |c: usize| a.shape[c + 1..].iter().product::<usize>();
    let by: Vec<usize> = order.iter().map(|&c| far(c)).collect();
    let long = out.shape[n - 1];
    let mut at = vec![0; n - 1];
    for row in out.data.chunks_exact_mut(long.max(1)) {
        let from: usize = at.iter().zip(&by).map(|(i, by)| i * by).sum();
        row.iter_mut().enumerate().for_each(|(i, v)| *v = a.data[from + i * by[n - 1]]);
        for c in (0..n - 1).rev() {
            at[c] += 1;
            if at[c] < out.shape[c] {
                break;
            }
            at[c] = 0;
        }
    }
    Some(())
}

/// `out` = `a` times `b`: `n` rows of `k` by `k` rows of `m`. One that is flipped lies on its side in memory.
fn times(a: &[f32], flip_a: bool, b: &[f32], flip_b: bool, [n, k, m]: [usize; 3], out: &mut [f32]) -> Option<()> {
    if a.len() != n * k || b.len() != k * m || out.len() != n * m {
        return None;
    }
    let steps = |flip: bool, rows: usize, columns: usize| if flip { (1, rows as isize) } else { (columns as isize, 1) };
    let ((ra, ca), (rb, cb)) = (steps(flip_a, n, k), steps(flip_b, k, m));
    // SAFETY: the lengths were just looked at, and the steps stay within them.
    unsafe { matrixmultiply::sgemm(n, k, m, 1.0, a.as_ptr(), ra, ca, b.as_ptr(), rb, cb, 0.0, out.as_mut_ptr(), m as isize, 1) };
    Some(())
}

/// The same few numbers added to every row.
fn add_to_each(out: &mut [f32], more: Option<&&Tensor>) -> Option<()> {
    let Some(more) = more else { return Some(()) };
    (!more.data.is_empty() && out.len().is_multiple_of(more.data.len())).then(|| out.chunks_exact_mut(more.data.len()).for_each(|row| row.iter_mut().zip(&more.data).for_each(|(v, by)| *v += by)))
}

fn conv(from: &[&Tensor], out: &mut Tensor, deep: bool, same: bool, step: [usize; 2], room: &mut Room) -> Option<()> {
    let (&[1, h, w, colours], &[count, kh, kw, each], &[1, oh, ow, made]) = (&from[0].shape[..], &from[1].shape[..], &out.shape[..]) else { return None };
    if (if deep { count != 1 || each != colours || made != colours } else { each != colours || count != made }) || kh * kw * h * w == 0 {
        return None;
    }
    let (data, weights) = (&from[0].data, &from[1].data);
    let before = |size: usize, seen: usize, window: usize, step: usize| if same { ((seen - 1) * step + window).saturating_sub(size) / 2 } else { 0 };
    let (top, left) = (before(h, oh, kh, step[0]), before(w, ow, kw, step[1]));
    if deep {
        let work = Deep { data, weights, size: [h, w, colours], window: [kh, kw], step, before: [top, left], wide: ow };
        work.all(&mut out.data);
    } else if kh * kw == 1 && step == [1, 1] {
        times(data, false, weights, true, [h * w, colours, made], &mut out.data)?;
    } else {
        // What each place of the window sees, one after the other, is one row.
        let long = kh * kw * colours;
        let mut seen = room.take(oh * ow * long);
        for (n, row) in seen.chunks_exact_mut(long).enumerate() {
            let (y, x) = (n / ow * step[0], n % ow * step[1]);
            for (k, row) in row.chunks_exact_mut(colours).enumerate() {
                let (y, x) = ((y + k / kw).wrapping_sub(top), (x + k % kw).wrapping_sub(left));
                if y < h && x < w {
                    row.copy_from_slice(&data[(y * w + x) * colours..][..colours]);
                }
            }
        }
        times(&seen, false, weights, true, [oh * ow, long, made], &mut out.data)?;
        room.0.push(seen);
    }
    add_to_each(&mut out.data, from.get(2))
}

/// A window for every colour by itself.
struct Deep<'a> {
    data: &'a [f32],
    weights: &'a [f32],
    size: [usize; 3],
    window: [usize; 2],
    step: [usize; 2],
    before: [usize; 2],
    wide: usize,
}

impl Deep<'_> {
    fn all(&self, out: &mut [f32]) {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: just asked for.
            return unsafe { self.wide_steps(out) };
        }
        self.steps(out, |sum, a, b| sum + a * b);
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn wide_steps(&self, out: &mut [f32]) {
        self.steps(out, |sum, a, b| a.mul_add(b, sum));
    }

    #[inline(always)]
    fn steps(&self, out: &mut [f32], add: impl Fn(f32, f32, f32) -> f32) {
        let [h, w, colours] = self.size;
        for (n, out) in out.chunks_exact_mut(colours).enumerate() {
            let (y, x) = (n / self.wide * self.step[0], n % self.wide * self.step[1]);
            for (k, weights) in self.weights.chunks_exact(colours).enumerate() {
                let (y, x) = ((y + k / self.window[1]).wrapping_sub(self.before[0]), (x + k % self.window[1]).wrapping_sub(self.before[1]));
                if y < h && x < w {
                    let seen = &self.data[(y * w + x) * colours..][..colours];
                    out.iter_mut().zip(seen.iter().zip(weights)).for_each(|(sum, (a, b))| *sum = add(*sum, *a, *b));
                }
            }
        }
    }
}
