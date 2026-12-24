//! Seamless healing: membrane interpolation plus automatic source search.
use super::tiles::*;
use rayon::prelude::*;

/// Smoothly fills `d` where `hole` is set, interpolating the values around it.
fn membrane(d: &mut [[f32; 4]], hole: &[bool], w: usize, h: usize) {
    if w > 4 && h > 4 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut c = vec![[0.0; 4]; cw * ch];
        let mut chole = vec![true; cw * ch];
        for y in 0..ch { for x in 0..cw {
            let (mut s, mut n) = ([0.0; 4], 0.0);
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (2 * x + i, 2 * y + j);
                if px < w && py < h && !hole[py * w + px] {
                    for k in 0..4 { s[k] += d[py * w + px][k] }
                    n += 1.0;
                }
            }
            if n > 0.0 { c[y * cw + x] = s.map(|v| v / n); chole[y * cw + x] = false }
        } }
        if chole.iter().any(|h| !h) {
            membrane(&mut c, &chole, cw, ch);
            for y in 0..h { for x in 0..w { if hole[y * w + x] { d[y * w + x] = c[y / 2 * cw + x / 2] } } }
        }
    }
    for it in 0..40 {
        for y in 0..h {
            for x in ((y + it) % 2..w).step_by(2) {
                if !hole[y * w + x] { continue }
                let (mut s, mut n) = ([0.0; 4], 0.0);
                let mut add = |i: usize| { for k in 0..4 { s[k] += d[i][k] } n += 1.0 };
                if x > 0 { add(y * w + x - 1) }
                if x + 1 < w { add(y * w + x + 1) }
                if y > 0 { add((y - 1) * w + x) }
                if y + 1 < h { add((y + 1) * w + x) }
                if n > 0.0 { d[y * w + x] = s.map(|v| v / n) }
            }
        }
    }
}

/// Heals the area where `cov > 0` in `dst`, taking texture from `src` shifted by `(dx, dy)`.
/// `cov` covers `rect`; returns the healed pixels of `rect`.
pub fn heal(dst: &Pixels, src: &Pixels, rect: IRect, cov: &[f32], dx: i32, dy: i32) -> Vec<[u8; 4]> {
    let r = rect.grow(2);
    let (w, h) = (r.w() as usize, r.h() as usize);
    let d = Buf::from_map(dst, r);
    let s = Buf::from_map(src, r.shift(dx, dy));
    let cw = rect.w() as usize;
    let c = |x: usize, y: usize| if x < 2 || y < 2 || x >= w - 2 || y >= h - 2 { 0.0 } else { cov[(y - 2) * cw + x - 2] };
    let hole: Vec<bool> = (0..w * h).map(|i| c(i % w, i / w) > 0.0).collect();
    let mut diff: Vec<[f32; 4]> = d.data.iter().zip(&s.data).map(|(a, b)| std::array::from_fn(|k| a[k] - b[k])).collect();
    membrane(&mut diff, &hole, w, h);
    (0..rect.len()).into_par_iter().map(|i| {
        let (x, y) = (i % cw + 2, i / cw + 2);
        let j = y * w + x;
        let k = (cov[i] * 2.0).min(1.0);
        let a = (s.data[j][3] + diff[j][3]).clamp(0.0, 1.0);
        unpremul(std::array::from_fn(|n| {
            let v = if n == 3 { a } else { (s.data[j][n] + diff[j][n]).clamp(0.0, a) };
            d.data[j][n] + (v - d.data[j][n]) * k
        }))
    }).collect()
}

/// Finds an offset whose surroundings best match those of the hole.
pub fn find_source(px: &Pixels, rect: IRect, cov: &[f32], limits: IRect) -> Option<(i32, i32)> {
    let ring = 6;
    let r = rect.grow(ring);
    let w = rect.w();
    let hole = |x: i32, y: i32| rect.contains(x, y) && cov[((y - rect.y0) * w + x - rect.x0) as usize] > 0.0;
    let step = ((r.len() as f32 / 6000.0).sqrt() as i32).max(1);
    let pts: Vec<(i32, i32)> = (r.y0..r.y1).step_by(step as usize).flat_map(|y| (r.x0..r.x1).step_by(step as usize).map(move |x| (x, y)))
        .filter(|&(x, y)| limits.contains(x, y) && !hole(x, y))
        .filter(|&(x, y)| (-ring..=ring).step_by(3).any(|j| (-ring..=ring).step_by(3).any(|i| hole(x + i, y + j))))
        .collect();
    let inside: Vec<(i32, i32)> = (rect.y0..rect.y1).step_by(step as usize).flat_map(|y| (rect.x0..rect.x1).step_by(step as usize).map(move |x| (x, y))).filter(|&(x, y)| hole(x, y)).collect();
    let base = rect.w().max(rect.h()) as f32;
    let mut cand = vec![];
    for k in [0.6, 0.85, 1.1, 1.5, 2.0, 3.0] {
        for a in 0..24 {
            let (s, c) = (a as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
            cand.push((((base * k + 4.0) * c) as i32, ((base * k + 4.0) * s) as i32));
        }
    }
    cand.into_par_iter().filter_map(|(dx, dy)| {
        if inside.iter().any(|&(x, y)| !limits.contains(x + dx, y + dy) || hole(x + dx, y + dy) || px.get(x + dx, y + dy)[3] < 128) { return None }
        let (mut e, mut n) = (0.0, 0);
        for &(x, y) in &pts {
            if !limits.contains(x + dx, y + dy) || hole(x + dx, y + dy) { continue }
            let (a, b) = (px.get(x, y), px.get(x + dx, y + dy));
            e += (0..4).map(|i| (a[i] as f32 - b[i] as f32).powi(2)).sum::<f32>();
            n += 1;
        }
        (n * 3 >= pts.len()).then(|| (e / n.max(1) as f32, dx, dy))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| (c.1, c.2))
}
