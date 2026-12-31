//! What is read off a picture pixel by pixel. Pixel (0, 0) has its middle at (0, 0) here.

use crate::picture::Picture;

pub type Spot = [f32; 2];

/// At most this many threads: other work goes on beside it.
const THREADS: usize = 4;

thread_local!(static ONE_OF_MANY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// `make` of 0 to `count`, in order. Within another `each` there are threads enough.
pub fn each<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    if ONE_OF_MANY.get() {
        return (0..count).map(make).collect();
    }
    let share = count.div_ceil(THREADS).max(1);
    let make = &make;
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..count).step_by(share).map(|from| scope.spawn(move || { ONE_OF_MANY.set(true); (from..(from + share).min(count)).map(make).collect::<Vec<T>>() })).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_else(|why| std::panic::resume_unwind(why))).collect()
    })
}

/// As `each`, for pieces of work that take unlike long: whoever is done takes the next.
pub fn dealt<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        ONE_OF_MANY.set(true);
        std::iter::from_fn(|| Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).filter(|&i| i < count).map(|i| (i, make(i)))).collect::<Vec<_>>()
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS.min(count)).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_else(|why| std::panic::resume_unwind(why))).collect()
    });
    all.sort_unstable_by_key(|v| v.0);
    all.into_iter().map(|v| v.1).collect()
}

/// A field of `h` rows, each `w` long and nothing at first, that `make` fills in place. `with`: what a thread works with.
pub fn rows<T: Send + Clone + Default, W>(w: usize, h: usize, with: impl Fn() -> W + Sync, make: impl Fn(usize, &mut [T], &mut W) + Sync) -> Vec<T> {
    let mut all = vec![T::default(); w * h];
    let fill = |from: usize, part: &mut [T]| {
        let mut with = with();
        part.chunks_exact_mut(w).enumerate().for_each(|(y, row)| make(from + y, row, &mut with));
    };
    if ONE_OF_MANY.get() {
        fill(0, &mut all);
        return all;
    }
    let share = h.div_ceil(THREADS).max(1);
    let fill = &fill;
    std::thread::scope(|scope| all.chunks_mut(share * w).enumerate().for_each(|(n, part)| { scope.spawn(move || { ONE_OF_MANY.set(true); fill(n * share, part) }); }));
    all
}

/// The value between pixels; beyond the edge goes on what is at the edge.
pub fn straight_at<const N: usize>(w: usize, h: usize, p: Spot, get: impl Fn(usize) -> [f32; N]) -> [f32; N] {
    let (x, y) = (p[0].clamp(0.0, w as f32 - 1.0), p[1].clamp(0.0, h as f32 - 1.0));
    let (left, top) = (x as usize, y as usize);
    let (right, low) = ((left + 1).min(w - 1), (top + 1).min(h - 1));
    let (u, v) = (x - left as f32, y - top as f32);
    let (a, b, c, d) = (get(top * w + left), get(top * w + right), get(low * w + left), get(low * w + right));
    std::array::from_fn(|k| (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v)
}

fn grey_of(p: [u8; 3]) -> u8 {
    ((p[0] as u32 * 9798 + p[1] as u32 * 19235 + p[2] as u32 * 3735 + (1 << 14)) >> 15) as u8
}

/// Blurred by a bell of this width; at the edge what is within is mirrored.
pub fn blurred<const N: usize>(field: &[[f32; N]], w: usize, h: usize, sigma: f32) -> Vec<[f32; N]>
where
    [f32; N]: Default,
{
    let reach = (sigma * 4.0).round().max(1.0) as isize;
    let mut bell: Vec<f32> = (-reach..=reach).map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = bell.iter().sum();
    bell.iter_mut().for_each(|v| *v /= sum);
    let held = |v: isize, n: usize| {
        let n = n as isize;
        let v = if v < 0 { -v } else if v >= n { 2 * n - 2 - v } else { v };
        v.clamp(0, n - 1) as usize
    };
    let add = |out: &mut [[f32; N]], from: &[[f32; N]], weight: f32| out.iter_mut().zip(from).for_each(|(o, v)| for c in 0..N { o[c] += v[c] * weight });
    let across = rows(w, h, Vec::new, |y, out, line: &mut Vec<[f32; N]>| {
        line.clear();
        line.extend((-reach..w as isize + reach).map(|x| field[y * w + held(x, w)]));
        bell.iter().enumerate().for_each(|(k, &weight)| add(out, &line[k..], weight));
    });
    rows(w, h, || (), |y, out, _| bell.iter().enumerate().for_each(|(k, &weight)| add(out, &across[held(y as isize + k as isize - reach, h) * w..][..w], weight)))
}

/// Which pixels lie on an edge of the picture: one pixel wide, and the weak ones only where they go on from a strong one.
pub fn edges(picture: &Picture) -> Vec<bool> {
    const WEAK: i32 = 25;
    const STRONG: i32 = 60;
    let (w, h) = (picture.w, picture.h);
    let grey: Vec<[f32; 1]> = picture.rgb.iter().map(|&p| [grey_of(p) as f32]).collect();
    let soft: Vec<i32> = blurred(&grey, w, h, 1.2).into_iter().map(|v| v[0].round() as i32).collect();
    let at = |x: isize, y: isize| soft[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize];
    let slopes: Vec<(i32, i32)> = each(h, |y| (0..w).map(|x| {
        let (x, y) = (x as isize, y as isize);
        let side = |d: isize| at(x + d, y - 1) + 2 * at(x + d, y) + at(x + d, y + 1);
        let level = |d: isize| at(x - 1, y + d) + 2 * at(x, y + d) + at(x + 1, y + d);
        (side(1) - side(-1), level(1) - level(-1))
    }).collect::<Vec<_>>()).concat();
    let size = |i: usize| slopes[i].0.abs() + slopes[i].1.abs();
    let mut kind = vec![0u8; w * h];
    let mut open = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let (dx, dy) = slopes[i];
            let m = size(i);
            if m <= WEAK {
                continue;
            }
            let (ax, ay) = (dx.abs() as f32, dy.abs() as f32);
            let peak = if ay < 0.414_213_56 * ax {
                m > size(i - 1) && m >= size(i + 1)
            } else if ay > 2.414_213_6 * ax {
                m > size(i - w) && m >= size(i + w)
            } else {
                let s = if (dx ^ dy) < 0 { -1isize } else { 1 };
                m > size((i as isize - w as isize - s) as usize) && m > size((i as isize + w as isize + s) as usize)
            };
            if peak {
                kind[i] = if m > STRONG { open.push(i); 2 } else { 1 };
            }
        }
    }
    while let Some(i) = open.pop() {
        for near in [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1] {
            if kind[near] == 1 {
                kind[near] = 2;
                open.push(near);
            }
        }
    }
    kind.into_iter().map(|k| k == 2).collect()
}

/// From each pixel to the next one that `is`, in pixels.
pub fn away_from(is: &[bool], w: usize, h: usize) -> Vec<f32> {
    // Exact: along the columns first, then the lowest of the parabolas along each row.
    const FAR: f32 = 1e6;
    let mut down = vec![FAR; w * h];
    for x in 0..w {
        let mut since = FAR;
        for y in 0..h {
            since = if is[y * w + x] { 0.0 } else { since + 1.0 };
            down[y * w + x] = since;
        }
        since = FAR;
        for y in (0..h).rev() {
            since = if is[y * w + x] { 0.0 } else { since + 1.0 };
            down[y * w + x] = down[y * w + x].min(since);
        }
    }
    each(h, |y| {
        let f: Vec<f64> = down[y * w..][..w].iter().map(|v| (*v as f64).powi(2)).collect();
        let meet = |a: usize, b: usize| ((f[b] + (b * b) as f64) - (f[a] + (a * a) as f64)) / (2.0 * (b as f64 - a as f64));
        let mut low: Vec<(usize, f64)> = vec![(0, f64::MIN)];
        for q in 1..w {
            while low.len() > 1 && meet(low[low.len() - 1].0, q) <= low[low.len() - 1].1 {
                low.pop();
            }
            let from = meet(low[low.len() - 1].0, q);
            low.push((q, from));
        }
        let mut k = 0;
        (0..w).map(|x| {
            while k + 1 < low.len() && low[k + 1].1 < x as f64 {
                k += 1;
            }
            (((x as f64 - low[k].0 as f64).powi(2) + f[low[k].0]).sqrt() as f32).min(FAR)
        }).collect::<Vec<f32>>()
    }).concat()
}

/// The flat ground of a render, if it has one: joined to the border and almost one colour. Else nothing is.
pub fn ground(picture: &Picture) -> Vec<bool> {
    let (w, h) = (picture.w, picture.h);
    let rim: Vec<[u8; 3]> = (0..w * h).filter(|i| i % w < 4 || i % w + 4 >= w || i / w < 4 || i / w + 4 >= h).map(|i| picture.rgb[i]).collect();
    let colour: [f32; 3] = std::array::from_fn(|c| {
        let mut values: Vec<u8> = rim.iter().map(|p| p[c]).collect();
        values.sort_unstable();
        values[values.len() / 2] as f32
    });
    let like: Vec<bool> = picture.rgb.iter().map(|p| (0..3).all(|c| (p[c] as f32 - colour[c]).abs() < 5.0)).collect();
    let mut found = vec![false; w * h];
    let mut open: Vec<usize> = (0..w * h).filter(|&i| (i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1) && like[i]).collect();
    open.iter().for_each(|&i| found[i] = true);
    while let Some(i) = open.pop() {
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(1)..(y + 2).min(h) {
            for nx in x.saturating_sub(1)..(x + 2).min(w) {
                let near = ny * w + nx;
                if like[near] && !found[near] {
                    found[near] = true;
                    open.push(near);
                }
            }
        }
    }
    if found.iter().filter(|&&f| f).count() * 20 > w * h { found } else { vec![false; w * h] }
}

/// Left, top, right, bottom of what is no flat ground.
pub fn extent(ground: &[bool], w: usize) -> [usize; 4] {
    (0..ground.len()).filter(|&i| !ground[i]).fold([usize::MAX, usize::MAX, 0, 0], |[l, t, r, b], i| [l.min(i % w), t.min(i / w), r.max(i % w + 1), b.max(i / w + 1)])
}

/// The middle one; between the two middle ones where they are even. What is no number does not count.
pub fn median(values: &mut Vec<f32>) -> f32 {
    values.retain(|v| !v.is_nan());
    if values.is_empty() {
        return f32::NAN;
    }
    let half = values.len() / 2;
    let odd = values.len() % 2 == 1;
    let (below, middle, _) = values.select_nth_unstable_by(half, f32::total_cmp);
    if odd { *middle } else { (*middle + below.iter().copied().fold(f32::MIN, f32::max)) / 2.0 }
}
