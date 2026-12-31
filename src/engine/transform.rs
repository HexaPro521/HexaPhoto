//! Free transform, resizing and canvas operations.
use super::doc::*;
use super::tiles::*;
use rayon::prelude::*;

pub type Quad = [[f32; 2]; 4]; // TL, TR, BR, BL
pub fn quad_of(r: IRect) -> Quad {
    let (a, b, c, d) = (r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32);
    [[a, b], [c, b], [c, d], [a, d]]
}
/// Projective map from the unit square to `q`, row-major 3x3.
fn square_to_quad(q: &Quad) -> [f64; 9] {
    let p = q.map(|p| [p[0] as f64, p[1] as f64]);
    let d1 = [p[1][0] - p[2][0], p[1][1] - p[2][1]];
    let d2 = [p[3][0] - p[2][0], p[3][1] - p[2][1]];
    let s = [p[0][0] - p[1][0] + p[2][0] - p[3][0], p[0][1] - p[1][1] + p[2][1] - p[3][1]];
    let det = d1[0] * d2[1] - d2[0] * d1[1];
    let (g, h) = if det.abs() < 1e-9 { (0.0, 0.0) } else { ((s[0] * d2[1] - d2[0] * s[1]) / det, (d1[0] * s[1] - s[0] * d1[1]) / det) };
    [
        p[1][0] - p[0][0] + g * p[1][0], p[3][0] - p[0][0] + h * p[3][0], p[0][0],
        p[1][1] - p[0][1] + g * p[1][1], p[3][1] - p[0][1] + h * p[3][1], p[0][1],
        g, h, 1.0,
    ]
}
fn invert(m: &[f64; 9]) -> Option<[f64; 9]> {
    let c = |a: usize, b: usize, c: usize, d: usize| m[a] * m[d] - m[b] * m[c];
    let r = [c(4, 5, 7, 8), -c(1, 2, 7, 8), c(1, 2, 4, 5), -c(3, 5, 6, 8), c(0, 2, 6, 8), -c(0, 2, 3, 5), c(3, 4, 6, 7), -c(0, 1, 6, 7), c(0, 1, 3, 4)];
    let det = m[0] * r[0] + m[1] * r[3] + m[2] * r[6];
    (det.abs() > 1e-9).then(|| r.map(|v| v / det))
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sampling { Nearest, Bilinear, Bicubic }

fn cubic(b: &Buf, x: f32, y: f32) -> [f32; 4] {
    let (fx, fy) = (x.floor(), y.floor());
    let k = |t: f32| [((-0.5 * t + 1.0) * t - 0.5) * t, (1.5 * t - 2.5) * t * t + 1.0, ((-1.5 * t + 2.0) * t + 0.5) * t, (0.5 * t - 0.5) * t * t];
    let (kx, ky) = (k(x - fx), k(y - fy));
    let mut o = [0.0; 4];
    for (j, wy) in ky.iter().enumerate() {
        for (i, wx) in kx.iter().enumerate() {
            let p = b.at0(fx as i32 + i as i32 - 1, fy as i32 + j as i32 - 1);
            for c in 0..4 { o[c] += p[c] * wx * wy }
        }
    }
    let a = o[3].clamp(0.0, 1.0);
    [o[0].clamp(0.0, a), o[1].clamp(0.0, a), o[2].clamp(0.0, a), a]
}
fn bilinear0(b: &Buf, x: f32, y: f32) -> [f32; 4] {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let (i, j) = (fx as i32, fy as i32);
    let (p, q, r, s) = (b.at0(i, j), b.at0(i + 1, j), b.at0(i, j + 1), b.at0(i + 1, j + 1));
    std::array::from_fn(|c| (p[c] * (1.0 - tx) + q[c] * tx) * (1.0 - ty) + (r[c] * (1.0 - tx) + s[c] * tx) * ty)
}
fn halve(b: &Buf) -> Buf {
    let r = IRect::new(0, 0, (b.rect.w() + 1) / 2, (b.rect.h() + 1) / 2);
    Buf::generate(r, |x, y| {
        let (p, q, r, s) = (b.at0(2 * x, 2 * y), b.at0(2 * x + 1, 2 * y), b.at0(2 * x, 2 * y + 1), b.at0(2 * x + 1, 2 * y + 1));
        std::array::from_fn(|c| (p[c] + q[c] + r[c] + s[c]) / 4.0)
    })
}
/// Source image with prefiltered half-size levels for clean minification.
pub struct Warp {
    levels: Vec<Buf>,
}
impl Warp {
    pub fn new(src: Buf) -> Self {
        let mut levels = vec![src];
        while levels.len() < 12 && levels[levels.len() - 1].rect.w().min(levels[levels.len() - 1].rect.h()) > 1 {
            let n = halve(&levels[levels.len() - 1]);
            levels.push(n);
        }
        Self { levels }
    }
    /// Maps the whole source rectangle onto `q`; output is limited to `clip`.
    pub fn render(&self, q: &Quad, sampling: Sampling, clip: IRect) -> Pixels {
        let Some(inv) = invert(&square_to_quad(q)) else { return Pixels::blank() };
        let (w, h) = (self.levels[0].rect.w() as f32, self.levels[0].rect.h() as f32);
        let xs = q.map(|p| p[0]);
        let ys = q.map(|p| p[1]);
        let mn = |v: [f32; 4]| v.into_iter().fold(f32::MAX, f32::min).clamp(-1e6, 1e6).floor() as i32 - 1;
        let mx = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max).clamp(-1e6, 1e6).ceil() as i32 + 1;
        let r = IRect::new(mn(xs), mn(ys), mx(xs), mx(ys)).intersect(&clip);
        if r.is_empty() {
            return Pixels::blank();
        }
        let edge = |a: usize, b: usize| (q[a][0] - q[b][0]).hypot(q[a][1] - q[b][1]);
        let shrink = (w / edge(0, 1).max(edge(3, 2)).max(0.01)).min(h / edge(0, 3).max(edge(1, 2)).max(0.01));
        let lv = if sampling == Sampling::Nearest { 0 } else { (shrink.max(1.0).log2() as usize).min(self.levels.len() - 1) };
        let b = &self.levels[lv];
        let k = 1.0 / (1 << lv) as f32;
        let out = Buf::generate(r, |x, y| {
            let (px, py) = (x as f64 + r.x0 as f64 + 0.5, y as f64 + r.y0 as f64 + 0.5);
            let d = inv[6] * px + inv[7] * py + inv[8];
            if d.abs() < 1e-12 { return [0.0; 4] }
            let u = ((inv[0] * px + inv[1] * py + inv[2]) / d) as f32 * w;
            let v = ((inv[3] * px + inv[4] * py + inv[5]) / d) as f32 * h;
            if u < -2.0 || v < -2.0 || u > w + 2.0 || v > h + 2.0 { return [0.0; 4] }
            match sampling {
                Sampling::Nearest => b.at0(u.floor() as i32, v.floor() as i32),
                Sampling::Bilinear => bilinear0(b, u * k - 0.5, v * k - 0.5),
                Sampling::Bicubic => cubic(b, u * k - 0.5, v * k - 0.5),
            }
        });
        let mut m = out.to_map();
        m.trim();
        m
    }
}

fn for_all(d: &mut Document, mut f: impl FnMut(&mut Layer)) {
    d.layers.iter_mut().for_each(|l| l.visit_mut(&mut f));
}
/// Remaps pixels and mask of every layer through an exact integer mapping.
fn remap(d: &mut Document, nw: u32, nh: u32, to: impl Fn(IRect) -> IRect, from: impl Fn(i32, i32) -> (i32, i32) + Sync) {
    fn go<P: bytemuck::Pod + PartialEq + Send + Sync>(m: &TileMap<P>, ox: i32, oy: i32, to: &impl Fn(IRect) -> IRect, from: &(impl Fn(i32, i32) -> (i32, i32) + Sync)) -> TileMap<P> {
        let def = m.default_value();
        let b = m.bounds_where(|p| p != def);
        let mut o = TileMap::new(def);
        if b.is_empty() { return o }
        let src = m.read(b);
        o.map_rect(to(b.shift(ox, oy)), |x, y, _| {
            let (sx, sy) = from(x, y);
            src[(sy - oy - b.y0) as usize * b.w() as usize + (sx - ox - b.x0) as usize]
        });
        o
    }
    for_all(d, |l| {
        l.rasterize();
        let (ox, oy) = (l.ox, l.oy);
        if let LayerKind::Raster(p) = &mut l.kind { *p = go(p, ox, oy, &to, &from) }
        if let Some(m) = &mut l.mask { m.map = go(&m.map, ox, oy, &to, &from) }
        (l.ox, l.oy) = (0, 0);
    });
    (d.w, d.h, d.sel) = (nw, nh, None);
}
pub fn flip(d: &mut Document, horizontal: bool) {
    let (axis, long) = if horizontal { (0, d.w as f32) } else { (1, d.h as f32) };
    d.guides[axis].iter_mut().for_each(|g| *g = long - *g);
    let (w, h) = (d.w as i32, d.h as i32);
    if horizontal {
        remap(d, d.w, d.h, |r| IRect::new(w - r.x1, r.y0, w - r.x0, r.y1), |x, y| (w - 1 - x, y));
        d.anim.map_moves([-1.0, 0.0, 0.0, 1.0]);
    } else {
        remap(d, d.w, d.h, |r| IRect::new(r.x0, h - r.y1, r.x1, h - r.y0), |x, y| (x, h - 1 - y));
        d.anim.map_moves([1.0, 0.0, 0.0, -1.0]);
    }
}
pub fn rotate90(d: &mut Document, clockwise: bool) {
    let (w, h) = (d.w as f32, d.h as f32);
    let [up, flat] = std::mem::take(&mut d.guides);
    let turn = |v: Vec<f32>, long: f32, back: bool| v.into_iter().map(|g| if back { long - g } else { g }).collect();
    d.guides = [turn(flat, h, clockwise), turn(up, w, !clockwise)];
    let (w, h) = (d.w as i32, d.h as i32);
    if clockwise {
        remap(d, d.h, d.w, |r| IRect::new(h - r.y1, r.x0, h - r.y0, r.x1), |x, y| (y, h - 1 - x));
        d.anim.map_moves([0.0, -1.0, 1.0, 0.0]);
    } else {
        remap(d, d.h, d.w, |r| IRect::new(r.y0, w - r.x1, r.y1, w - r.x0), |x, y| (w - 1 - y, x));
        d.anim.map_moves([0.0, 1.0, -1.0, 0.0]);
    }
}
/// Changes the canvas; `(x, y)` is the new origin in old coordinates.
pub fn set_canvas(d: &mut Document, x: i32, y: i32, w: u32, h: u32) {
    for (v, by) in d.guides.iter_mut().zip([x, y]) {
        v.iter_mut().for_each(|g| *g -= by as f32);
    }
    d.layers.iter_mut().for_each(|l| l.translate(-x, -y));
    (d.w, d.h, d.sel) = (w.clamp(1, MAX_DIM), h.clamp(1, MAX_DIM), None);
}
/// Rotates the image by any angle, enlarging the canvas to fit.
pub fn rotate_any(d: &mut Document, deg: f32) {
    d.guides = Default::default();
    let (s, c) = deg.to_radians().sin_cos();
    let (w, h) = (d.w as f32, d.h as f32);
    let (nw, nh) = ((w * c.abs() + h * s.abs()).round().max(1.0), (w * s.abs() + h * c.abs()).round().max(1.0));
    let f = |p: [f32; 2]| { let (x, y) = (p[0] - w / 2.0, p[1] - h / 2.0); [x * c - y * s + nw / 2.0, x * s + y * c + nh / 2.0] };
    warp_all(d, f, Sampling::Bicubic);
    d.anim.map_moves([c, -s, s, c]);
    (d.w, d.h, d.sel) = (nw as u32, nh as u32, None);
}
pub fn resize(d: &mut Document, w: u32, h: u32, sampling: Sampling) {
    for (v, k) in d.guides.iter_mut().zip([w as f32 / d.w as f32, h as f32 / d.h as f32]) {
        v.iter_mut().for_each(|g| *g = (*g * k).round());
    }
    let (w, h) = (w.clamp(1, MAX_DIM), h.clamp(1, MAX_DIM));
    let (kx, ky) = (w as f32 / d.w as f32, h as f32 / d.h as f32);
    let k = (kx * ky).sqrt();
    for_all(d, |l| l.fx.iter_mut().for_each(|e| {
        for (v, p) in e.p.iter_mut().skip(if matches!(e.kind.params()[0].kind, super::params::Kind::Color(_)) { 3 } else { 0 }).zip(e.kind.params().iter().filter(|p| p.slots() == 1)) {
            if matches!(p.name, "Size" | "Distance") { *v = (*v * k).clamp(p.min, p.max) }
        }
    }));
    warp_all(d, |p| [p[0] * kx, p[1] * ky], sampling);
    d.anim.map_moves([kx, 0.0, 0.0, ky]);
    (d.w, d.h, d.sel) = (w, h, None);
}
fn warp_all(d: &mut Document, f: impl Fn([f32; 2]) -> [f32; 2], sampling: Sampling) {
    let canvas = d.rect();
    for_all(d, |l| {
        l.rasterize();
        let (ox, oy) = (l.ox, l.oy);
        warp_layer(l, &mut |b| quad_of(b.shift(ox, oy)).map(&f), sampling, canvas);
        (l.ox, l.oy) = (0, 0);
    });
}
/// Edge pixels are extended so that resampling a full layer keeps opaque borders.
fn padded(m: &Pixels, b: IRect, solid: bool) -> Buf {
    let src = Buf::from_map(m, b);
    if !solid { return src }
    Buf::generate(b.grow(4), |x, y| src.at(x - 4, y - 4))
}
fn warp_layer(l: &mut Layer, q: &mut dyn FnMut(IRect) -> Quad, sampling: Sampling, canvas: IRect) {
    let everywhere = IRect::new(-60000, -60000, 60000, 60000);
    let lc = canvas.shift(-l.ox, -l.oy);
    if let LayerKind::Raster(p) = &mut l.kind {
        let b = p.content_bounds();
        if !b.is_empty() {
            // A layer that exactly fills the canvas keeps crisp, fully opaque edges.
            let axis = { let q = q(b); q[0][1] == q[1][1] && q[0][0] == q[3][0] };
            let solid = axis && b == lc;
            let src = padded(p, b, solid);
            let clip = if solid { let q = q(b); IRect::new(q[0][0].round() as i32, q[0][1].round() as i32, q[2][0].round() as i32, q[2][1].round() as i32) } else { everywhere };
            *p = Warp::new(src).render(&q(if solid { b.grow(4) } else { b }), sampling, clip);
        }
    }
    if let Some(m) = &mut l.mask {
        m.map = warp_mask(&m.map, q, sampling);
    }
}
/// Warps a mask by carrying its difference from the default value in alpha.
pub fn warp_mask(m: &TileMap<u8>, q: &mut dyn FnMut(IRect) -> Quad, sampling: Sampling) -> TileMap<u8> {
    let def = m.default_value();
    let b = m.bounds_where(|v| v != def);
    let mut o = TileMap::new(def);
    if b.is_empty() { return o }
    let data = m.read(b).into_iter().map(|v| [0.0, 0.0, 0.0, v.abs_diff(def) as f32 / 255.0]).collect();
    let w = Warp::new(Buf { rect: b, data }).render(&q(b), sampling, IRect::new(-60000, -60000, 60000, 60000));
    let r = w.tile_bounds();
    let v: Vec<u8> = w.read(r).into_par_iter().map(|p| if def > 127 { def.saturating_sub(p[3]) } else { def.saturating_add(p[3]) }).collect();
    o.write(r, &v);
    o
}
