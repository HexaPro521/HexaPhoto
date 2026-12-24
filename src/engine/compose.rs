//! Parallel block compositor.
use super::adjust::Compiled;
use super::blend::{self, BlendMode, over};
use super::doc::*;
use super::tiles::*;
use rayon::prelude::*;

const BLOCK: i32 = 128;
type Acc = Vec<[f32; 4]>;

/// Layer tree with adjustments compiled once per composite call.
struct Node<'a> {
    l: &'a Layer,
    adj: Option<Compiled>,
    kids: Vec<Node<'a>>,
}
fn nodes(ls: &[Layer]) -> Vec<Node<'_>> {
    ls.iter()
        .map(|l| Node {
            l,
            adj: if let LayerKind::Adjust(a) = &l.kind { Some(Compiled::new(a)) } else { None },
            kids: l.children().map(|c| nodes(c)).unwrap_or_default(),
        })
        .collect()
}

/// Straight-alpha RGBA of `rect`. The document must be `prepare`d.
pub fn composite(doc: &Document, rect: IRect) -> Vec<[u8; 4]> {
    composite_layers(&doc.layers, rect)
}
pub fn composite_layers(layers: &[Layer], rect: IRect) -> Vec<[u8; 4]> {
    super::gpu::composite(layers, rect).unwrap_or_else(|| composite_cpu(layers, rect))
}
pub fn composite_cpu(layers: &[Layer], rect: IRect) -> Vec<[u8; 4]> {
    let mut out = vec![[0u8; 4]; rect.len()];
    if rect.is_empty() {
        return out;
    }
    let tree = nodes(layers);
    let w = rect.w() as usize;
    out.par_chunks_mut(w * BLOCK as usize).enumerate().for_each(|(by, strip)| {
        let y0 = rect.y0 + by as i32 * BLOCK;
        let y1 = (y0 + BLOCK).min(rect.y1);
        let n = (rect.w() + BLOCK - 1) / BLOCK;
        let blocks: Vec<(IRect, Acc)> = (0..n)
            .into_par_iter()
            .map(|bx| {
                let x0 = rect.x0 + bx * BLOCK;
                let r = IRect::new(x0, y0, (x0 + BLOCK).min(rect.x1), y1);
                let mut acc = vec![[0.0; 4]; r.len()];
                draw_list(&tree, r, &mut acc);
                (r, acc)
            })
            .collect();
        for (r, acc) in blocks {
            for (j, row) in acc.chunks(r.w() as usize).enumerate() {
                let d = j * w + (r.x0 - rect.x0) as usize;
                for (o, p) in strip[d..d + row.len()].iter_mut().zip(row) {
                    *o = unpremul(*p);
                }
            }
        }
    });
    out
}

fn draw_list(ls: &[Node], r: IRect, acc: &mut Acc) {
    let mut i = 0;
    while i < ls.len() {
        let base = &ls[i];
        let mut j = i + 1;
        while j < ls.len() && ls[j].l.clip {
            j += 1;
        }
        let clipped = &ls[i + 1..j];
        i = j;
        if !base.l.visible {
            continue;
        }
        if base.l.is_adjust() || !clipped.iter().any(|c| c.l.visible) {
            draw(base, r, acc);
            clipped.iter().filter(|c| c.l.visible).for_each(|c| draw(c, r, acc));
            continue;
        }
        behind(base.l, r, acc);
        let mut tmp = vec![[0.0; 4]; r.len()];
        content(base, r, &mut tmp);
        let alpha: Vec<f32> = tmp.iter().map(|p| p[3]).collect();
        for p in &mut tmp {
            let s = straight(*p);
            *p = [s[0], s[1], s[2], if s[3] > 0.0 { 1.0 } else { 0.0 }];
        }
        clipped.iter().filter(|c| c.l.visible).for_each(|c| draw(c, r, &mut tmp));
        for (p, a) in tmp.iter_mut().zip(alpha) {
            *p = if a > 0.0 { std::array::from_fn(|i| p[i] * a) } else { [0.0; 4] };
        }
        merge(acc, &tmp, base.l.opacity * base.l.fill, base.l.mode, r);
        inner(base.l, r, acc);
    }
}

fn mask_of(l: &Layer, r: IRect) -> Option<Vec<u8>> {
    l.mask.as_ref().filter(|m| m.enabled).map(|m| m.map.read(r.shift(-l.ox, -l.oy)))
}

/// Isolated content (mask applied, opacity and mode ignored) into a clear buffer.
fn content(n: &Node, r: IRect, out: &mut Acc) {
    if n.l.is_group() {
        draw_list(&n.kids, r, out);
    } else {
        let lr = r.shift(-n.l.ox, -n.l.oy);
        if n.l.pixels().tile_bounds().intersect(&lr).is_empty() {
            return;
        }
        for (o, p) in out.iter_mut().zip(n.l.pixels().read(lr)) {
            *o = premul(p);
        }
    }
    if let Some(m) = mask_of(n.l, r) {
        for (o, m) in out.iter_mut().zip(m) {
            let k = m as f32 / 255.0;
            *o = o.map(|v| v * k);
        }
    }
}

fn merge(acc: &mut Acc, src: &Acc, op: f32, mode: BlendMode, r: IRect) {
    let w = r.w() as usize;
    for (i, (a, s)) in acc.iter_mut().zip(src).enumerate() {
        if s[3] <= 0.0 {
            continue;
        }
        let c = straight(*s);
        let mut al = s[3] * op;
        if mode == BlendMode::Dissolve {
            al = if noise(r.x0 + (i % w) as i32, r.y0 + (i / w) as i32) < al { 1.0 } else { 0.0 };
        }
        over(a, [c[0], c[1], c[2]], al, mode);
    }
}
/// Stable per-pixel hash in 0..1.
pub fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

fn fx_pass(l: &Layer, parts: &[(BlendMode, Pixels)], r: IRect, acc: &mut Acc) {
    let lr = r.shift(-l.ox, -l.oy);
    for (mode, map) in parts {
        if map.tile_bounds().intersect(&lr).is_empty() {
            continue;
        }
        for (a, p) in acc.iter_mut().zip(map.read(lr)) {
            if p[3] > 0 {
                over(a, [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0], p[3] as f32 / 255.0 * l.opacity, *mode);
            }
        }
    }
}
fn behind(l: &Layer, r: IRect, acc: &mut Acc) {
    if let Some(f) = l.fx_out() {
        fx_pass(l, &f.behind, r, acc);
    }
}
fn inner(l: &Layer, r: IRect, acc: &mut Acc) {
    if let Some(f) = l.fx_out() {
        fx_pass(l, &f.inner, r, acc);
    }
}

fn draw(n: &Node, r: IRect, acc: &mut Acc) {
    let l = n.l;
    let op = l.opacity * l.fill;
    if let Some(adj) = &n.adj {
        let mask = mask_of(l, r);
        for (i, p) in acc.iter_mut().enumerate() {
            if p[3] <= 0.0 {
                continue;
            }
            let a = op * mask.as_ref().map_or(1.0, |m| m[i] as f32 / 255.0);
            if a <= 0.0 {
                continue;
            }
            let c = [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
            let mut o = adj.apply(c);
            if l.mode != BlendMode::Normal {
                o = blend::blend(l.mode, c, o);
            }
            for k in 0..3 {
                p[k] = (c[k] + (o[k] - c[k]) * a) * p[3];
            }
        }
        return;
    }
    if l.is_group() && l.mode == BlendMode::PassThrough {
        let mask = mask_of(l, r);
        if op >= 1.0 && mask.is_none() {
            return draw_list(&n.kids, r, acc);
        }
        let before = acc.clone();
        draw_list(&n.kids, r, acc);
        for (i, (p, b)) in acc.iter_mut().zip(before).enumerate() {
            let a = op * mask.as_ref().map_or(1.0, |m| m[i] as f32 / 255.0);
            *p = std::array::from_fn(|k| b[k] + (p[k] - b[k]) * a);
        }
        return;
    }
    behind(l, r, acc);
    let mut tmp = vec![[0.0; 4]; r.len()];
    content(n, r, &mut tmp);
    merge(acc, &tmp, op, l.mode, r);
    inner(l, r, acc);
}

/// Merges layers into one raster layer covering their union.
pub fn flatten(layers: &mut [Layer], name: &str) -> Layer {
    layers.iter_mut().for_each(Layer::prepare);
    let mut r = IRect::EMPTY;
    for l in layers.iter() {
        l.visit(&mut |l| {
            let b = l.pixels().tile_bounds();
            r = r.union(&b.shift(l.ox, l.oy));
            if let Some(f) = l.fx_out() {
                f.behind.iter().chain(&f.inner).for_each(|(_, m)| r = r.union(&m.tile_bounds().shift(l.ox, l.oy)));
            }
        });
    }
    let data = composite_layers(layers, r);
    let mut px = TileMap::from_vec(r, &data, [0; 4]);
    px.trim();
    Layer::raster(name, px)
}
pub fn histogram(px: &[[u8; 4]]) -> [[u32; 256]; 3] {
    px.par_chunks(1 << 16)
        .map(|c| {
            let mut h = [[0u32; 256]; 3];
            for p in c.iter().filter(|p| p[3] > 0) {
                for i in 0..3 {
                    h[i][p[i] as usize] += 1;
                }
            }
            h
        })
        .reduce(|| [[0; 256]; 3], |mut a, b| {
            for i in 0..3 {
                for j in 0..256 {
                    a[i][j] += b[i][j];
                }
            }
            a
        })
}
