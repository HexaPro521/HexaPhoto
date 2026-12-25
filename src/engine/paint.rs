//! Brush engine. Dabs build up a coverage map; the layer is always recomputed
//! from its pre-stroke state, so opacity caps the whole stroke while flow builds up.
use super::blend::{BlendMode, blend, lum, over};
use super::compose::noise;
use super::doc::*;
use super::filters::gaussian;
use super::select::Mask;
use super::tiles::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brush {
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    pub roundness: f32,
    pub angle: f32,
    pub scatter: f32,
    pub size_jitter: f32,
    pub angle_jitter: f32,
    pub smoothing: f32,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
    pub mode: BlendMode,
}
impl Default for Brush {
    fn default() -> Self {
        Self { size: 30.0, hardness: 0.8, opacity: 1.0, flow: 1.0, spacing: 0.1, roundness: 1.0, angle: 0.0, scatter: 0.0, size_jitter: 0.0, angle_jitter: 0.0, smoothing: 0.2, pressure_size: true, pressure_opacity: false, mode: BlendMode::Normal }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Paint([f32; 3]),
    Pencil([f32; 3]),
    Erase,
    /// Offset from destination to source.
    Clone(i32, i32),
    Heal(i32, i32),
    SpotHeal,
    Dodge,
    Burn,
    Saturate(bool),
    Blur,
    Sharpen,
    Smudge,
}
pub struct Stroke {
    pub op: Op,
    pub brush: Brush,
    pub layer: u64,
    on_mask: bool,
    orig: Pixels,
    orig_mask: Option<TileMap<u8>>,
    /// Clone source, in document space.
    source: Option<(Pixels, i32, i32)>,
    cov: TileMap<f32>,
    touched: IRect,
    sel: Option<Arc<Mask>>,
    last: Option<([f32; 2], f32)>,
    smooth: [f32; 2],
    left: f32,
    count: i32,
    carry: Vec<[f32; 4]>,
    /// Also paints the mirror image: left and right, top and bottom.
    pub mirror: [bool; 2],
}
impl Stroke {
    pub fn new(doc: &Document, op: Op, brush: Brush, on_mask: bool, source: Option<(Pixels, i32, i32)>) -> Result<Self, &'static str> {
        let l = doc.active().ok_or("Select a layer first")?;
        if l.lock_pixels { return Err("This layer's pixels are locked") }
        if !l.visible { return Err("The active layer is hidden") }
        let on_mask = on_mask && l.mask.is_some();
        if on_mask && !matches!(op, Op::Paint(_) | Op::Pencil(_) | Op::Erase) { return Err("This tool does not work on masks") }
        let orig = match &l.kind {
            LayerKind::Raster(p) => p.clone(),
            _ if on_mask => Pixels::blank(),
            _ => return Err("Paint on a pixel layer (or rasterize this one first)"),
        };
        Ok(Self {
            op, brush, layer: l.id, on_mask, orig, orig_mask: l.mask.as_ref().filter(|_| on_mask).map(|m| m.map.clone()), source, cov: TileMap::new(0.0), touched: IRect::EMPTY,
            sel: doc.sel.clone(), last: None, smooth: [0.0; 2], left: 0.0, count: 0, carry: vec![], mirror: [false; 2],
        })
    }
    /// Extends the stroke to a document point; returns the changed document rectangle.
    pub fn to(&mut self, doc: &mut Document, p: [f32; 2], pressure: f32) -> IRect {
        let (ox, oy) = match doc.layer(self.layer) { Some(l) => (l.ox, l.oy), None => return IRect::EMPTY };
        let mut q = [p[0] - ox as f32, p[1] - oy as f32];
        let mut dabs: Vec<([f32; 2], f32)> = vec![];
        match self.last {
            None => {
                self.smooth = q;
                dabs.push((q, pressure));
            }
            Some((a, pa)) => {
                let k = 1.0 - self.brush.smoothing.clamp(0.0, 0.95);
                self.smooth = std::array::from_fn(|i| self.smooth[i] + (q[i] - self.smooth[i]) * k);
                q = self.smooth;
                let d = (q[0] - a[0]).hypot(q[1] - a[1]);
                let step = (self.brush.size * self.brush.spacing.max(0.01)).max(0.5);
                let mut t = step - self.left;
                while t <= d {
                    let u = t / d;
                    dabs.push(([a[0] + (q[0] - a[0]) * u, a[1] + (q[1] - a[1]) * u], pa + (pressure - pa) * u));
                    t += step;
                }
                self.left = d - (t - step);
            }
        }
        self.last = Some((q, pressure));
        // These copy from somewhere or carry paint along, which has no mirror image.
        let alone = matches!(self.op, Op::Smudge | Op::Clone(..) | Op::Heal(..) | Op::SpotHeal);
        let page = doc.rect().shift(-ox, -oy);
        let mut all = IRect::EMPTY;
        for flip in [[false, false], [true, false], [false, true], [true, true]] {
            if (0..2).any(|i| flip[i] && (alone || !self.mirror[i])) { continue }
            let first = self.count;
            let mut dirty = IRect::EMPTY;
            for (c, pr) in &dabs {
                dirty = dirty.union(&self.dab(doc, *c, *pr, ox, oy, flip, page));
            }
            // The mirror image has the same scatter.
            if flip != [self.mirror[0] && !alone, self.mirror[1] && !alone] { self.count = first }
            if dirty.is_empty() { continue }
            if self.op != Op::Smudge { self.compose(doc, dirty, ox, oy) }
            all = all.union(&dirty);
        }
        if all.is_empty() { return all }
        self.touched = self.touched.union(&all);
        all.shift(ox, oy)
    }
    /// Straight line from the previous point without smoothing lag.
    pub fn line_to(&mut self, doc: &mut Document, p: [f32; 2], pressure: f32) -> IRect {
        let s = std::mem::replace(&mut self.brush.smoothing, 0.0);
        let r = self.to(doc, p, pressure);
        self.brush.smoothing = s;
        r
    }
    fn dab(&mut self, doc: &mut Document, c: [f32; 2], pressure: f32, ox: i32, oy: i32, flip: [bool; 2], page: IRect) -> IRect {
        self.count += 1;
        let n = |k: i32| noise(self.count, k) * 2.0 - 1.0;
        let b = &self.brush;
        let pencil = matches!(self.op, Op::Pencil(_));
        let mut size = b.size * if b.pressure_size { pressure } else { 1.0 };
        size *= 1.0 - b.size_jitter * noise(self.count, 1);
        let r = (size / 2.0).max(0.35);
        let c = [c[0] + n(2) * b.scatter * b.size, c[1] + n(3) * b.scatter * b.size];
        let c = [if flip[0] { (page.x0 + page.x1) as f32 - c[0] } else { c[0] }, if flip[1] { (page.y0 + page.y1) as f32 - c[1] } else { c[1] }];
        let side = flip.map(|f| if f { -1.0 } else { 1.0 });
        let (s, co) = (b.angle + n(4) * b.angle_jitter * 180.0).to_radians().sin_cos();
        let round = b.roundness.clamp(0.05, 1.0);
        let flow = if pencil { 1.0 } else { b.flow } * if b.pressure_opacity { pressure } else { 1.0 };
        let hard = b.hardness.clamp(0.0, 1.0);
        let shape = move |x: i32, y: i32| {
            let (dx, dy) = ((x as f32 + 0.5 - c[0]) * side[0], (y as f32 + 0.5 - c[1]) * side[1]);
            let (u, v) = (dx * co + dy * s, (-dx * s + dy * co) / round);
            let d = u.hypot(v);
            if pencil { return if d <= r { 1.0 } else { 0.0 } }
            let edge = (r - d + 0.5).clamp(0.0, 1.0);
            let t = ((d / r - hard) / (1.0 - hard).max(0.001)).clamp(0.0, 1.0);
            if hard >= 0.999 { edge } else { edge * (1.0 - t * t * (3.0 - 2.0 * t)) }
        };
        let rect = IRect::new((c[0] - r - 1.0).floor() as i32, (c[1] - r - 1.0).floor() as i32, (c[0] + r + 2.0).ceil() as i32, (c[1] + r + 2.0).ceil() as i32);
        if self.op == Op::Smudge {
            return self.smudge(doc, rect, ox, oy, &|x, y| shape(x, y) * flow);
        }
        self.cov.map_rect(rect, |x, y, v| v + (1.0 - v) * shape(x, y) * flow);
        rect
    }
    fn sel_at(&self, x: i32, y: i32) -> f32 {
        self.sel.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0)
    }
    fn smudge(&mut self, doc: &mut Document, r: IRect, ox: i32, oy: i32, shape: &(dyn Fn(i32, i32) -> f32 + Sync)) -> IRect {
        let strength = self.brush.opacity.min(0.98);
        let Some(l) = doc.layer_mut(self.layer) else { return IRect::EMPTY };
        let lock = l.lock_alpha;
        let Some(px) = l.raster_mut() else { return IRect::EMPTY };
        let mut b = Buf::from_map(px, r);
        // The dab size may vary by a pixel; restart the carried paint when it does.
        if self.carry.len() != b.data.len() { self.carry = b.data.clone(); return IRect::EMPTY }
        let w = b.w();
        for (i, (p, c)) in b.data.iter_mut().zip(&mut self.carry).enumerate() {
            let (x, y) = (r.x0 + (i % w) as i32, r.y0 + (i / w) as i32);
            let k = shape(x, y) * strength * self.sel.as_ref().map_or(1.0, |m| m.get(x + ox, y + oy) as f32 / 255.0);
            let mut n: [f32; 4] = std::array::from_fn(|j| p[j] + (c[j] - p[j]) * k);
            *c = std::array::from_fn(|j| p[j] + (c[j] - p[j]) * strength);
            if lock { let s = straight(n); n = [s[0] * p[3], s[1] * p[3], s[2] * p[3], p[3]] }
            *p = n;
        }
        px.write(r, &b.to_px());
        r
    }
    fn compose(&self, doc: &mut Document, r: IRect, ox: i32, oy: i32) {
        let cov = self.cov.read(r);
        let w = r.w() as usize;
        let op = self.brush.opacity;
        let amt = |i: usize| cov[i] * op * self.sel_at(r.x0 + ox + (i % w) as i32, r.y0 + oy + (i / w) as i32);
        let Some(l) = doc.layer_mut(self.layer) else { return };
        if self.on_mask {
            let (Some(orig), Some(m)) = (&self.orig_mask, &mut l.mask) else { return };
            let g = match self.op { Op::Paint(c) | Op::Pencil(c) => lum(c), _ => 0.0 };
            let v: Vec<u8> = orig.read(r).into_par_iter().enumerate().map(|(i, o)| { let o = o as f32 / 255.0; to8(o + (g - o) * amt(i)) }).collect();
            m.map.write(r, &v);
            return;
        }
        let lock = l.lock_alpha;
        let orig = self.orig.read(r);
        let mode = self.brush.mode;
        let paint = |o: [u8; 4], c: [f32; 3], a: f32| {
            if lock {
                let b = [o[0], o[1], o[2]].map(|v| v as f32 / 255.0);
                let m = blend(mode, b, c);
                let q: [u8; 3] = std::array::from_fn(|k| to8(b[k] + (m[k] - b[k]) * a));
                return [q[0], q[1], q[2], o[3]];
            }
            let mut acc = premul(o);
            over(&mut acc, c, a, mode);
            unpremul(acc)
        };
        let local = |src: Buf, k: f32| -> Vec<[u8; 4]> {
            // Blend towards a filtered neighbourhood: k > 0 blurs, k < 0 sharpens.
            let g = gaussian(&src, 1.6);
            let sw = src.w();
            (0..r.len()).into_par_iter().map(|i| {
                let j = (i / w + 6) * sw + i % w + 6;
                let a = amt(i);
                let (o, g) = (src.data[j], g.data[j]);
                if a <= 0.0 { return orig[i] }
                let al = (o[3] + (g[3] - o[3]) * a * k).clamp(0.0, 1.0);
                let al = if lock { o[3] } else { al };
                unpremul(std::array::from_fn(|c| if c == 3 { al } else { (o[c] + (g[c] - o[c]) * a * k).clamp(0.0, al) }))
            }).collect()
        };
        let out: Vec<[u8; 4]> = match self.op {
            Op::Blur => local(Buf::from_map(&self.orig, r.grow(6)), 1.0),
            Op::Sharpen => local(Buf::from_map(&self.orig, r.grow(6)), -1.0),
            Op::Clone(dx, dy) | Op::Heal(dx, dy) => {
                let (map, sx, sy) = self.source.as_ref().map_or((&self.orig, ox, oy), |s| (&s.0, s.1, s.2));
                let src = map.read(r.shift(ox + dx - sx, oy + dy - sy));
                orig.par_iter().enumerate().map(|(i, o)| {
                    let s = src[i];
                    let a = amt(i) * s[3] as f32 / 255.0;
                    if a <= 0.0 { *o } else { paint(*o, [s[0], s[1], s[2]].map(|v| v as f32 / 255.0), a) }
                }).collect()
            }
            _ => orig.par_iter().enumerate().map(|(i, o)| {
                let a = amt(i);
                if a <= 0.0 { return *o }
                let c = [o[0], o[1], o[2]].map(|v| v as f32 / 255.0);
                let tone = |n: [f32; 3]| { let v: [u8; 3] = std::array::from_fn(|k| to8((c[k] + (n[k] - c[k]) * a).clamp(0.0, 1.0))); [v[0], v[1], v[2], o[3]] };
                match self.op {
                    Op::Paint(p) | Op::Pencil(p) => paint(*o, p, a),
                    Op::Erase if lock => *o,
                    Op::Erase => { let al = to8(o[3] as f32 / 255.0 * (1.0 - a)); if al == 0 { [0; 4] } else { [o[0], o[1], o[2], al] } }
                    Op::Dodge => tone(c.map(|v| v + (1.0 - v) * v * 0.9)),
                    Op::Burn => tone(c.map(|v| v - (1.0 - v) * v * 0.9)),
                    Op::Saturate(up) => { let l = lum(c); tone(c.map(|v| l + (v - l) * if up { 1.8 } else { 0.0 })) }
                    // Healing preview: tint the area until the stroke ends.
                    Op::SpotHeal => tone([0.0; 3].map(|v: f32| v + 0.1)),
                    _ => *o,
                }
            }).collect(),
        };
        if let Some(px) = l.raster_mut() { px.write(r, &out) }
    }
    /// Completes the stroke (healing is solved here); returns the changed rectangle.
    pub fn finish(self, doc: &mut Document) -> Result<IRect, &'static str> {
        let canvas = doc.rect();
        let Some(l) = doc.layer_mut(self.layer) else { return Ok(IRect::EMPTY) };
        let (ox, oy) = (l.ox, l.oy);
        let Some(px) = l.raster_mut() else { return Ok(self.touched.shift(ox, oy)) };
        if matches!(self.op, Op::Heal(..) | Op::SpotHeal) && !self.touched.is_empty() {
            let r = self.touched.intersect(&canvas.shift(-ox, -oy));
            let w = r.w() as usize;
            let cov: Vec<f32> = self.cov.read(r).into_iter().enumerate().map(|(i, c)| c * self.brush.opacity * self.sel_at(r.x0 + ox + (i % w.max(1)) as i32, r.y0 + oy + (i / w.max(1)) as i32)).collect();
            *px = self.orig.clone();
            if !r.is_empty() && cov.iter().any(|c| *c > 0.0) {
                let healed = match self.op {
                    Op::Heal(dx, dy) => {
                        let (map, sx, sy) = self.source.as_ref().map_or((&self.orig, ox, oy), |s| (&s.0, s.1, s.2));
                        super::heal::heal(&self.orig, map, r, &cov, ox + dx - sx, oy + dy - sy)
                    }
                    _ => {
                        let (dx, dy) = super::heal::find_source(&self.orig, r, &cov, canvas.shift(-ox, -oy)).ok_or("No matching area nearby; try a smaller stroke")?;
                        super::heal::heal(&self.orig, &self.orig, r, &cov, dx, dy)
                    }
                };
                px.write(r, &healed);
            }
        }
        px.trim();
        Ok(self.touched.shift(ox, oy))
    }
}

/// Fills the selection of a layer using surrounding texture.
pub fn heal_selection(doc: &mut Document) -> Result<(), &'static str> {
    let sel = doc.sel.clone().ok_or("Make a selection first")?;
    let canvas = doc.rect();
    let l = doc.active_mut().ok_or("Select a layer first")?;
    let (ox, oy) = (l.ox, l.oy);
    let px = l.raster_mut().ok_or("Healing needs a pixel layer")?;
    let d = sel.expand(2.0);
    let r = d.bounds().shift(-ox, -oy);
    let w = r.w();
    let cov: Vec<f32> = (0..r.len() as i32).map(|i| d.get(r.x0 + ox + i % w, r.y0 + oy + i / w) as f32 / 255.0).collect();
    let (dx, dy) = super::heal::find_source(px, r, &cov, canvas.shift(-ox, -oy)).ok_or("The selection is too large to fill from its surroundings")?;
    let out = super::heal::heal(px, px, r, &cov, dx, dy);
    px.write(r, &out);
    Ok(())
}
