//! Selection masks.
use super::filters::blur_plane;
use super::shape::fill_path_mask;
use super::tiles::*;
use rayon::prelude::*;

#[derive(Clone, PartialEq)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub data: Vec<u8>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Combine { #[default] New, Add, Subtract, Intersect }

/// Euclidean distance to the shape described by coverage `a` (0 inside).
pub fn distance(a: &[f32], w: usize, h: usize) -> Vec<f32> {
    const INF: f32 = 1e12;
    let pass = |f: &[f32], d: &mut [f32], v: &mut Vec<usize>, z: &mut Vec<f32>| {
        v.clear();
        z.clear();
        for q in 0..f.len() {
            if f[q] >= INF {
                continue;
            }
            let mut s = f32::NEG_INFINITY;
            while let Some(&p) = v.last() {
                s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
                if s <= z[z.len() - 1] {
                    v.pop();
                    z.pop();
                    s = f32::NEG_INFINITY;
                } else {
                    break;
                }
            }
            v.push(q);
            z.push(s);
        }
        if v.is_empty() {
            d.fill(INF);
            return;
        }
        let mut k = 0;
        for (q, o) in d.iter_mut().enumerate() {
            while k + 1 < v.len() && z[k + 1] < q as f32 {
                k += 1;
            }
            let dx = q as f32 - v[k] as f32;
            *o = dx * dx + f[v[k]];
        }
    };
    let run = |src: &[f32], w: usize| {
        let mut o = vec![0.0; src.len()];
        o.par_chunks_mut(w).zip(src.par_chunks(w)).for_each_init(|| (vec![], vec![]), |(v, z), (o, s)| pass(s, o, v, z));
        o
    };
    let init: Vec<f32> = a.iter().map(|&a| if a >= 1.0 { 0.0 } else if a <= 0.0 { INF } else { (0.5 - a).max(0.0).powi(2) }).collect();
    let r = run(&init, w);
    let t = transpose(&r, w, h);
    let t = run(&t, h);
    transpose(&t, h, w).into_iter().map(f32::sqrt).collect()
}
pub fn transpose<T: Copy + Send + Sync + Default>(s: &[T], w: usize, h: usize) -> Vec<T> {
    let mut o = vec![T::default(); s.len()];
    o.par_chunks_mut(h.max(1) * 16).enumerate().for_each(|(b, chunk)| {
        for y in 0..h {
            for (k, row) in chunk.chunks_mut(h).enumerate() {
                row[y] = s[y * w + b * 16 + k];
            }
        }
    });
    o
}

impl Mask {
    pub fn new(w: i32, h: i32, v: u8) -> Self {
        Self { w, h, data: vec![v; w as usize * h as usize] }
    }
    pub fn from_fn(w: i32, h: i32, f: impl Fn(i32, i32) -> u8 + Sync) -> Self {
        let mut m = Self::new(w, h, 0);
        m.data.par_chunks_mut(w as usize).enumerate().for_each(|(y, r)| r.iter_mut().enumerate().for_each(|(x, v)| *v = f(x as i32, y as i32)));
        m
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h { 0 } else { self.data[(y * self.w + x) as usize] }
    }
    pub fn rect(w: i32, h: i32, x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let r = IRect::new(x0.min(x1).round() as i32, y0.min(y1).round() as i32, x0.max(x1).round() as i32, y0.max(y1).round() as i32);
        Self::from_fn(w, h, |x, y| if r.contains(x, y) { 255 } else { 0 })
    }
    pub fn ellipse(w: i32, h: i32, x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (rx, ry) = (((x1 - x0) / 2.0).abs().max(0.01), ((y1 - y0) / 2.0).abs().max(0.01));
        Self::from_fn(w, h, |x, y| {
            let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
            let d = dx.hypot(dy);
            let g = ((dx / rx).hypot(dy / ry) / d.max(1e-6)).max(1e-6);
            to8(((1.0 - d) / g + 0.5).clamp(0.0, 1.0))
        })
    }
    pub fn polygon(w: i32, h: i32, pts: &[[f32; 2]]) -> Self {
        let mut pb = tiny_skia::PathBuilder::new();
        for (i, p) in pts.iter().enumerate() {
            if i == 0 { pb.move_to(p[0], p[1]) } else { pb.line_to(p[0], p[1]) }
        }
        pb.close();
        Self::path(w, h, pb.finish())
    }
    pub fn path(w: i32, h: i32, p: Option<tiny_skia::Path>) -> Self {
        p.and_then(|p| fill_path_mask(w, h, &p)).unwrap_or_else(|| Self::new(w, h, 0))
    }
    /// `None` when nothing is selected.
    pub fn some(self) -> Option<Self> {
        self.data.par_iter().any(|v| *v > 0).then_some(self)
    }
    pub fn combine(old: Option<&Mask>, new: Mask, how: Combine) -> Option<Mask> {
        let Some(o) = old else { return if matches!(how, Combine::Subtract | Combine::Intersect) { None } else { new.some() } };
        let mut m = new;
        if how != Combine::New {
            m.data.par_iter_mut().zip(&o.data).for_each(|(n, o)| {
                *n = match how {
                    Combine::Add => (*n).max(*o),
                    Combine::Subtract => (*o).min(255 - *n),
                    _ => (*n).min(*o),
                }
            });
        }
        m.some()
    }
    pub fn invert(&self) -> Option<Mask> {
        Mask { data: self.data.iter().map(|v| 255 - v).collect(), ..*self }.some()
    }
    fn plane(&self) -> Vec<f32> {
        self.data.par_iter().map(|v| *v as f32 / 255.0).collect()
    }
    fn with(&self, p: Vec<f32>) -> Mask {
        Mask { data: p.par_iter().map(|v| to8(v.clamp(0.0, 1.0))).collect(), ..*self }
    }
    pub fn feather(&self, r: f32) -> Mask {
        self.with(blur_plane(&self.plane(), self.w as usize, self.h as usize, r))
    }
    pub fn expand(&self, r: f32) -> Mask {
        let d = distance(&self.plane(), self.w as usize, self.h as usize);
        self.with(d.into_par_iter().map(|d| r + 1.0 - d).collect())
    }
    pub fn contract(&self, r: f32) -> Mask {
        let i: Vec<f32> = self.plane().into_iter().map(|v| 1.0 - v).collect();
        let d = distance(&i, self.w as usize, self.h as usize);
        self.with(d.into_par_iter().map(|d| d - r).collect())
    }
    pub fn border(&self, r: f32) -> Mask {
        let (o, i) = (self.expand(r / 2.0), self.contract(r / 2.0));
        Mask { data: o.data.iter().zip(&i.data).map(|(o, i)| o.saturating_sub(*i)).collect(), ..*self }
    }
    pub fn smooth(&self, r: f32) -> Mask {
        let b = blur_plane(&self.plane(), self.w as usize, self.h as usize, r);
        self.with(b.into_par_iter().map(|v| (v - 0.5) * r.max(1.0) * 2.0 + 0.5).collect())
    }
    pub fn bounds(&self) -> IRect {
        self.data
            .par_chunks(self.w as usize)
            .enumerate()
            .filter_map(|(y, r)| {
                let a = r.iter().position(|v| *v > 0)?;
                let b = r.iter().rposition(|v| *v > 0)?;
                Some(IRect::new(a as i32, y as i32, b as i32 + 1, y as i32 + 1))
            })
            .reduce(|| IRect::EMPTY, |a, b| a.union(&b))
    }
    /// Magic wand over a composite image the size of the mask.
    pub fn wand(px: &[[u8; 4]], w: i32, h: i32, x: i32, y: i32, tol: i32, contiguous: bool) -> Mask {
        let seed = px[(y * w + x) as usize];
        let ok = |p: &[u8; 4]| (0..4).all(|i| (p[i] as i32 - seed[i] as i32).abs() <= tol) || (p[3] == 0 && seed[3] == 0);
        if !contiguous {
            return Mask { w, h, data: px.par_iter().map(|p| if ok(p) { 255 } else { 0 }).collect() };
        }
        let mut m = Mask::new(w, h, 0);
        flood(w, h, [(x, y)], |i| ok(&px[i]), &mut m.data);
        m
    }
    pub fn color_range(px: &[[u8; 4]], w: i32, h: i32, c: [u8; 3], fuzz: f32) -> Mask {
        let data = px.par_iter().map(|p| {
            let d = (0..3).map(|i| (p[i] as f32 - c[i] as f32).powi(2)).sum::<f32>().sqrt();
            to8((1.0 - d / fuzz.max(1.0)).clamp(0.0, 1.0) * p[3] as f32 / 255.0)
        });
        Mask { w, h, data: data.collect() }
    }
    /// Boundary segments between selected and unselected pixels, merged into runs.
    pub fn outline(&self) -> Vec<[[i32; 2]; 2]> {
        let on = |x: i32, y: i32| self.get(x, y) >= 128;
        let runs = |len: i32, edge: &dyn Fn(i32) -> bool, emit: &mut dyn FnMut(i32, i32)| {
            let mut start = None;
            for i in 0..=len {
                let e = i < len && edge(i);
                match (e, start) {
                    (true, None) => start = Some(i),
                    (false, Some(s)) => { emit(s, i); start = None }
                    _ => {}
                }
            }
        };
        let b = self.bounds();
        let mut v: Vec<_> = (b.y0..=b.y1).into_par_iter().flat_map_iter(|y| {
            let mut o = vec![];
            runs(self.w, &|x| on(x, y) != on(x, y - 1), &mut |a, c| o.push([[a, y], [c, y]]));
            o
        }).collect();
        v.extend((b.x0..=b.x1).into_par_iter().flat_map_iter(|x| {
            let mut o = vec![];
            runs(self.h, &|y| on(x, y) != on(x - 1, y), &mut |a, c| o.push([[x, a], [x, c]]));
            o
        }).collect::<Vec<_>>());
        v
    }
}

/// Four-connected flood fill that marks `out` with 255.
pub fn flood(w: i32, h: i32, seeds: impl IntoIterator<Item = (i32, i32)>, ok: impl Fn(usize) -> bool, out: &mut [u8]) {
    let mut stack: Vec<(i32, i32)> = seeds.into_iter().filter(|s| s.0 >= 0 && s.1 >= 0 && s.0 < w && s.1 < h).collect();
    while let Some((x, y)) = stack.pop() {
        let row = (y * w) as usize;
        let free = |x: i32, out: &[u8]| out[row + x as usize] == 0 && ok(row + x as usize);
        if !free(x, out) {
            continue;
        }
        let (mut a, mut b) = (x, x + 1);
        while a > 0 && free(a - 1, out) {
            a -= 1;
        }
        while b < w && free(b, out) {
            b += 1;
        }
        out[row + a as usize..row + b as usize].fill(255);
        for ny in [y - 1, y + 1] {
            if ny < 0 || ny >= h {
                continue;
            }
            let r = (ny * w) as usize;
            let mut open = false;
            for i in a..b {
                let f = out[r + i as usize] == 0 && ok(r + i as usize);
                if f && !open {
                    stack.push((i, ny));
                }
                open = f;
            }
        }
    }
}
