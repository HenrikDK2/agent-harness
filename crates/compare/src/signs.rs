//! What a place looks like, whatever its colour, light or style: which ways the edges run there, without which side of them
//! is lighter, and how strong they are beside what is around them.

use crate::pixels::{blurred, rows, straight_at};

/// Directions over half a turn.
pub const WAYS: usize = 8;
/// In short whole numbers, `WHOLE` for one: little memory to walk through, and eight at a time.
pub type Sign = [i16; WAYS];
pub const WHOLE: f32 = 8192.0;

/// Half as large; every pixel the mean of four.
pub fn halved(field: &[[f32; 3]], n: usize) -> Vec<[f32; 3]> {
    let half = n / 2;
    (0..half * half).map(|i| {
        let at = 2 * (i / half) * n + 2 * (i % half);
        std::array::from_fn(|c| (field[at][c] + field[at + 1][c] + field[at + n][c] + field[at + n + 1][c]) / 4.0)
    }).collect()
}

/// The signs of a square of `n`: edges as wide as `sigma`, their strength against what is within `around`. Edges fainter
/// than `floor` count for less and less.
pub fn signs(field: &[[f32; 3]], n: usize, sigma: f32, around: f32, floor: f32) -> Vec<Sign> {
    let soft = blurred(field, n, n, sigma);
    let toward: [[f32; WAYS]; 3] = {
        let turn = |k: usize| (k as f32 * std::f32::consts::PI / WAYS as f32).sin_cos();
        [std::array::from_fn(|k| turn(k).1.powi(2)), std::array::from_fn(|k| 2.0 * turn(k).0 * turn(k).1), std::array::from_fn(|k| turn(k).0.powi(2))]
    };
    // How steep it is across, both, and down.
    let steep = rows(n, n, || (), |y, row: &mut [[f32; 3]], _| row.iter_mut().enumerate().for_each(|(x, out)| {
        let (l, r, t, b) = (x.saturating_sub(1), (x + 1).min(n - 1), y.saturating_sub(1), (y + 1).min(n - 1));
        let (l, r, t, b) = (&soft[y * n + l], &soft[y * n + r], &soft[t * n + x], &soft[b * n + x]);
        for c in 0..3 {
            let (gx, gy) = (r[c] - l[c], b[c] - t[c]);
            out[0] += gx * gx;
            out[1] += gx * gy;
            out[2] += gy * gy;
        }
    }));
    // Wide edges are flatter: brought to one measure.
    let power = widely(&steep.iter().map(|s| [(s[0] + s[2]) * sigma * sigma]).collect::<Vec<_>>(), n, around);
    rows(n, n, || (), |y, row: &mut [Sign], _| row.iter_mut().enumerate().for_each(|(x, out)| {
        let i = y * n + x;
        let [xx, xy, yy] = steep[i];
        let all = xx + yy;
        let by = all.sqrt() * sigma / (power[i][0].max(0.0).sqrt() + floor);
        let part = 1.0 / (all + 1e-12);
        *out = std::array::from_fn(|k| {
            let along = (toward[0][k] * xx + toward[1][k] * xy + toward[2][k] * yy) * part;
            let v = by * along * along * along;
            (v / (1.0 + v) * WHOLE) as i16
        });
    }))
}

/// Blurred by a wide bell, by way of a small copy.
fn widely(field: &[[f32; 1]], n: usize, sigma: f32) -> Vec<[f32; 1]> {
    let block = ((sigma / 3.0) as usize).max(1);
    let m = n.div_ceil(block);
    let mut small = vec![[0.0f32; 1]; m * m];
    let mut count = vec![0.0f32; m * m];
    for (i, v) in field.iter().enumerate() {
        let at = i / n / block * m + i % n / block;
        small[at][0] += v[0];
        count[at] += 1.0;
    }
    small.iter_mut().zip(&count).for_each(|(s, c)| s[0] /= c);
    let small = blurred(&small, m, m, sigma / block as f32);
    let to = |v: usize| (v as f32 + 0.5) / block as f32 - 0.5;
    rows(n, n, || (), |y, row, _| row.iter_mut().enumerate().for_each(|(x, out)| *out = straight_at(m, m, [to(x), to(y)], |i| small[i])))
}

pub fn strength(sign: &Sign) -> f32 {
    alike(sign, sign)
}

/// How much of the one runs as the other does.
pub fn alike(a: &Sign, b: &Sign) -> f32 {
    let mut sum = 0i32;
    for k in 0..WAYS {
        sum += a[k] as i32 * b[k] as i32;
    }
    sum as f32 / (WHOLE * WHOLE)
}
