//! Frame animation. Pixels live in ordinary layers; each frame remembers which layers show, how strongly, and where.
use super::compose;
use super::doc::*;
use super::tiles::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub const MAX_FRAMES: usize = 500;
pub const MIN_MS: u32 = 20;
pub const MAX_MS: u32 = 60_000;

/// `dx` and `dy` are how far a layer has been moved in this frame.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Look { pub visible: bool, pub opacity: f32, pub dx: i32, pub dy: i32 }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame { pub ms: u32, pub looks: BTreeMap<u64, Look> }

/// Layers hold the live state of the current frame; `frames` holds the others and is refreshed by `sync`.
/// Once the current frame lists a layer, every frame does.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Anim {
    #[serde(with = "shared")]
    pub frames: Arc<Vec<Frame>>,
    pub frame: usize,
    /// Times the animation plays; zero means forever.
    pub plays: u32,
}
mod shared {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &Arc<Vec<Frame>>, s: S) -> Result<S::Ok, S::Error> { v.as_ref().serialize(s) }
    pub fn deserialize<'d, D: serde::Deserializer<'d>>(d: D) -> Result<Arc<Vec<Frame>>, D::Error> { Vec::deserialize(d).map(Arc::new) }
}
impl Anim {
    pub fn len(&self) -> usize { self.frames.len() }
    pub fn is_empty(&self) -> bool { self.frames.is_empty() }
    pub fn total_ms(&self) -> u64 { self.frames.iter().map(|f| f.ms as u64).sum() }
    fn edit(&mut self) -> &mut Vec<Frame> { Arc::make_mut(&mut self.frames) }
    /// Carries layer movement through a flip, rotation or resize given as a row-major 2x2 matrix.
    pub fn map_moves(&mut self, m: [f32; 4]) {
        if self.is_empty() { return }
        for l in self.edit().iter_mut().flat_map(|f| f.looks.values_mut()) {
            let (x, y) = (l.dx as f32, l.dy as f32);
            (l.dx, l.dy) = ((m[0] * x + m[1] * y).round() as i32, (m[2] * x + m[3] * y).round() as i32);
        }
    }
    /// Renames layers after loading; frames forget layers that no longer exist.
    pub fn rename(&mut self, ids: &BTreeMap<u64, u64>) {
        for f in self.edit() { f.looks = f.looks.iter().filter_map(|(k, v)| ids.get(k).map(|n| (*n, *v))).collect() }
    }
}

fn each(d: &Document, f: &mut dyn FnMut(&Layer)) { d.layers.iter().for_each(|l| l.visit(f)) }

impl Document {
    pub fn animated(&self) -> bool { self.anim.len() > 1 }
    fn now(&self) -> BTreeMap<u64, Look> {
        let old = self.anim.frames.get(self.anim.frame);
        let mut m = BTreeMap::new();
        each(self, &mut |l| { let o = old.and_then(|f| f.looks.get(&l.id)); m.insert(l.id, Look { visible: l.visible, opacity: l.opacity, dx: o.map_or(0, |o| o.dx), dy: o.map_or(0, |o| o.dy) }); });
        m
    }
    /// Stores the live state in the current frame. Layers added since then appear in every frame.
    pub fn sync(&mut self) {
        if self.anim.is_empty() { return }
        self.anim.frame = self.anim.frame.min(self.anim.len() - 1);
        let (cur, now) = (self.anim.frame, self.now());
        let old = &self.anim.frames[cur].looks;
        if *old == now { return }
        let new: Vec<(u64, Look)> = now.iter().filter(|(k, _)| !old.contains_key(k)).map(|(k, v)| (*k, Look { visible: true, ..*v })).collect();
        for f in self.anim.edit() { for (k, v) in &new { f.looks.entry(*k).or_insert(*v); } }
        self.anim.edit()[cur].looks = now;
    }
    pub fn start_animation(&mut self) {
        if !self.anim.is_empty() { return }
        self.anim = Anim::default();
        let looks = self.now();
        self.anim.frames = Arc::new(vec![Frame { ms: 100, looks }]);
    }
    /// Shows another frame.
    pub fn select_frame(&mut self, i: usize) {
        if i >= self.anim.len() { return }
        self.sync();
        self.show_frame(i);
    }
    fn show_frame(&mut self, i: usize) {
        let frames = self.anim.frames.clone();
        let (a, b) = (&frames[self.anim.frame].looks, &frames[i].looks);
        for l in &mut self.layers { l.visit_mut(&mut |l| if let (Some(a), Some(b)) = (a.get(&l.id), b.get(&l.id)) {
            (l.visible, l.opacity) = (b.visible, b.opacity);
            l.ox += b.dx - a.dx;
            l.oy += b.dy - a.dy;
        }) }
        self.anim.frame = i;
        // Keep working on something that can be seen.
        if !self.active().is_some_and(|l| l.visible) {
            let mut top = None;
            each(self, &mut |l| if l.visible && !l.is_group() && !l.is_adjust() { top = Some(l.id) });
            if let Some(t) = top { self.active = t }
        }
    }
    /// Notes that the user moved a layer, so the move belongs to the current frame alone.
    pub fn moved(&mut self, id: u64, dx: i32, dy: i32) {
        if self.anim.is_empty() { return }
        self.sync();
        let mut ids = vec![];
        if let Some(l) = self.layer(id) { l.visit(&mut |l| ids.push(l.id)) }
        let cur = self.anim.frame;
        for i in ids { if let Some(l) = self.anim.edit()[cur].looks.get_mut(&i) { l.dx += dx; l.dy += dy } }
    }
    /// Copies the current frame and shows the copy. Returns false once the limit is reached.
    pub fn add_frame(&mut self) -> bool {
        self.start_animation();
        if self.anim.len() >= MAX_FRAMES { return false }
        self.sync();
        let i = self.anim.frame;
        let f = self.anim.frames[i].clone();
        self.anim.edit().insert(i + 1, f);
        self.anim.frame = i + 1;
        true
    }
    /// Adds a frame with an empty layer to draw on. The previous drawing hides; a bottom layer stays as backdrop.
    pub fn add_drawing(&mut self) -> bool {
        if !self.add_frame() { return false }
        let act = self.active;
        if self.layers.first().is_some_and(|l| l.id != act) && let Some(l) = self.active_mut() { l.visible = false }
        self.insert(Layer::raster(format!("Frame {}", self.anim.frame + 1), Pixels::blank()));
        let (id, cur) = (self.active, self.anim.frame);
        self.sync();
        for (i, f) in self.anim.edit().iter_mut().enumerate() { if i != cur && let Some(l) = f.looks.get_mut(&id) { l.visible = false } }
        true
    }
    /// Deletes a frame together with layers that nothing else shows.
    pub fn delete_frame(&mut self, i: usize) {
        if self.anim.len() < 2 || i >= self.anim.len() { return }
        self.sync();
        if i == self.anim.frame { self.show_frame(if i + 1 < self.anim.len() { i + 1 } else { i - 1 }) }
        let f = self.anim.edit().remove(i);
        if self.anim.frame > i { self.anim.frame -= 1 }
        let mut seen = std::collections::BTreeSet::new();
        for f in self.anim.frames.iter() { seen.extend(f.looks.iter().filter(|l| l.1.visible).map(|l| *l.0)) }
        for (id, l) in &f.looks {
            if l.visible && !seen.contains(id) && self.count() > 1 && self.layer(*id).is_some_and(|l| !l.is_group()) { self.remove(*id); }
        }
    }
    pub fn move_frame(&mut self, from: usize, to: usize) {
        let n = self.anim.len();
        if from >= n || to >= n || from == to { return }
        self.sync();
        let v = self.anim.edit();
        let f = v.remove(from);
        v.insert(to, f);
        let c = &mut self.anim.frame;
        *c = if *c == from { to } else if from < *c && *c <= to { *c - 1 } else if to <= *c && *c < from { *c + 1 } else { *c };
    }
    pub fn reverse_frames(&mut self) {
        if self.anim.is_empty() { return }
        self.sync();
        self.anim.edit().reverse();
        self.anim.frame = self.anim.len() - 1 - self.anim.frame;
    }
    /// Adds `n` frames that blend position and opacity from the current frame to the next, or from the last to the first.
    pub fn tween(&mut self, n: usize) -> bool {
        if !self.animated() || self.anim.len() + n > MAX_FRAMES { return false }
        self.sync();
        let i = self.anim.frame;
        let (a, b) = (self.anim.frames[i].clone(), self.anim.frames[(i + 1) % self.anim.len()].clone());
        let mid = (1..=n).map(|k| {
            let t = k as f32 / (n + 1) as f32;
            let mix = |x: f32, y: f32| x + (y - x) * t;
            let looks = a.looks.iter().map(|(id, p)| {
                let q = b.looks.get(id).unwrap_or(p);
                // A layer hidden at one end fades without moving.
                let (p, q) = match (p.visible, q.visible) { (true, false) => (*p, Look { opacity: 0.0, ..*p }), (false, true) => (Look { opacity: 0.0, ..*q }, *q), _ => (*p, *q) };
                (*id, Look { visible: p.visible || q.visible, opacity: mix(p.opacity, q.opacity), dx: mix(p.dx as f32, q.dx as f32).round() as i32, dy: mix(p.dy as f32, q.dy as f32).round() as i32 })
            }).collect();
            Frame { ms: a.ms, looks }
        }).collect::<Vec<_>>();
        self.anim.edit().splice(i + 1..i + 1, mid);
        true
    }
    /// Gives every top-level layer its own frame, bottom first. Adjustment layers stay in all of them.
    pub fn frames_from_layers(&mut self) -> bool {
        let ids: Vec<u64> = self.layers.iter().filter(|l| !l.is_adjust()).map(|l| l.id).collect();
        if ids.len() < 2 || ids.len() > MAX_FRAMES { return false }
        let (ms, plays) = (self.anim.frames.get(self.anim.frame).map_or(100, |f| f.ms), self.anim.plays);
        self.anim = Anim { plays, ..Default::default() };
        let base = self.now();
        self.anim.frames = Arc::new(ids.iter().map(|id| {
            let mut looks = base.clone();
            for o in &ids { if let Some(l) = looks.get_mut(o) { l.visible = o == id } }
            Frame { ms, looks }
        }).collect());
        self.show_frame(0);
        self.active = ids[0];
        true
    }
    /// Turns each frame into one plain layer.
    pub fn flatten_frames(&mut self) {
        let mut b = FrameBuilder::new(self.w, self.h);
        let _ = self.render_frames(|_, ms, v| { b.push(&v, ms); Ok(()) });
        let (cur, plays) = (self.anim.frame, self.anim.plays);
        let mut d = b.finish("Frame", plays);
        d.select_frame(cur);
        (self.layers, self.active, self.anim) = (d.layers, d.active, d.anim);
    }
    /// Makes a layer look the same in all frames as it does now.
    pub fn show_in_all_frames(&mut self, id: u64) {
        if self.anim.is_empty() { return }
        if let Some(l) = self.layer_mut(id) { l.visible = true }
        self.sync();
        let mut ids = vec![];
        if let Some(l) = self.layer(id) { l.visit(&mut |l| ids.push(l.id)) }
        let now = self.anim.frames[self.anim.frame].looks.clone();
        for f in self.anim.edit() { for i in &ids { if let Some(l) = now.get(i) { f.looks.insert(*i, *l); } } }
    }
    /// Lets a duplicated layer appear in the same frames as its original.
    pub(super) fn copy_looks(&mut self, old: &[u64], new: &[u64]) {
        if self.anim.is_empty() { return }
        for f in self.anim.edit() { for (a, b) in old.iter().zip(new) { if let Some(l) = f.looks.get(a).copied() { f.looks.insert(*b, l); } } }
    }
    /// Hands every finished frame to `f` with its number and duration.
    pub fn render_frames(&self, mut f: impl FnMut(usize, u32, Vec<[u8; 4]>) -> Result<(), String>) -> Result<(), String> {
        let mut d = self.clone();
        d.sync();
        for i in 0..d.anim.len() {
            d.show_frame(i);
            d.prepare();
            f(i, d.anim.frames[i].ms, compose::composite(&d, d.rect()))?;
        }
        Ok(())
    }
    /// Pixels of one frame.
    pub fn render_frame(&self, i: usize) -> Vec<[u8; 4]> {
        let mut d = self.clone();
        d.select_frame(i);
        d.prepare();
        compose::composite(&d, d.rect())
    }
    /// One value per frame that changes whenever the frame would look different.
    pub fn frame_keys(&mut self) -> Vec<u64> {
        self.sync();
        self.prepare();
        let Some(cur) = self.anim.frames.get(self.anim.frame) else { return vec![] };
        let mut parts = vec![];
        fn go(ls: &[Layer], depth: u32, cur: &Frame, out: &mut Vec<(u64, u64)>) {
            for l in ls {
                let (dx, dy) = cur.looks.get(&l.id).map_or((0, 0), |k| (k.dx, k.dy));
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (depth, l.pixels().rev(), l.ox - dx, l.oy - dy, l.fill.to_bits(), l.mode as u32, l.clip).hash(&mut h);
                if let Some(m) = &l.mask { (m.enabled, m.map.rev()).hash(&mut h) }
                rmp_serde::to_vec(&l.fx).unwrap_or_default().hash(&mut h);
                match &l.kind { LayerKind::Adjust(a) => rmp_serde::to_vec(a), LayerKind::Text(t) => rmp_serde::to_vec(t), LayerKind::Shape(s) => rmp_serde::to_vec(s), _ => Ok(vec![]) }.unwrap_or_default().hash(&mut h);
                out.push((l.id, h.finish()));
                if let Some(c) = l.children() { go(c, depth + 1, cur, out) }
            }
        }
        go(&self.layers, 0, cur, &mut parts);
        self.anim.frames.iter().map(|f| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.w, self.h).hash(&mut h);
            for (id, p) in &parts { if let Some(l) = f.looks.get(id).filter(|l| l.visible) { (*p, l.opacity.to_bits(), l.dx, l.dy).hash(&mut h) } }
            h.finish()
        }).collect()
    }
}

/// Builds an animation from finished frames, storing areas that don't change only once.
pub struct FrameBuilder { w: u32, h: u32, last: Pixels, layers: Vec<Pixels>, ms: Vec<u32>, pub bytes: u64 }
impl FrameBuilder {
    pub fn new(w: u32, h: u32) -> Self { Self { w, h, last: Pixels::blank(), layers: vec![], ms: vec![], bytes: 0 } }
    pub fn len(&self) -> usize { self.layers.len() }
    pub fn is_empty(&self) -> bool { self.layers.is_empty() }
    pub fn push(&mut self, v: &[[u8; 4]], ms: u32) {
        let all = IRect::new(0, 0, self.w as i32, self.h as i32);
        let mut m = self.last.clone();
        for y in (0..all.y1).step_by(TS as usize) { for x in (0..all.x1).step_by(TS as usize) {
            let r = IRect::new(x, y, x + TS, y + TS).intersect(&all);
            let new: Vec<[u8; 4]> = (r.y0..r.y1).flat_map(|y| { let o = y as usize * self.w as usize; v[o + r.x0 as usize..o + r.x1 as usize].iter().copied() }).collect();
            if m.read(r) != new { m.write(r, &new); self.bytes += (TS * TS * 4) as u64 }
        } }
        m.trim();
        self.last = m.clone();
        self.layers.push(m);
        self.ms.push(ms.clamp(MIN_MS, MAX_MS));
    }
    pub fn finish(self, name: &str, plays: u32) -> Document {
        let mut d = Document::new(self.w, self.h, None);
        let many = self.layers.len() > 1;
        d.layers = self.layers.into_iter().enumerate().map(|(i, p)| Layer::raster(if many { format!("Frame {}", i + 1) } else { name.into() }, p)).collect();
        d.active = d.layers.first().map_or(0, |l| l.id);
        if d.frames_from_layers() {
            for (f, ms) in d.anim.edit().iter_mut().zip(&self.ms) { f.ms = *ms }
            d.anim.plays = plays;
        }
        d
    }
}
impl Document {
    pub fn set_frame_ms(&mut self, ms: u32, all: bool) {
        let cur = self.anim.frame;
        for (i, f) in self.anim.edit().iter_mut().enumerate() { if all || i == cur { f.ms = ms.clamp(MIN_MS, MAX_MS) } }
    }
}

/// Smallest area that differs between two images of width `w`.
fn changed(a: &[[u8; 4]], b: &[[u8; 4]], w: usize) -> IRect {
    let mut r = IRect::EMPTY;
    for (y, (p, q)) in a.chunks(w).zip(b.chunks(w)).enumerate() {
        if p == q { continue }
        let x0 = p.iter().zip(q).position(|(a, b)| a != b).unwrap_or(0);
        let x1 = p.iter().zip(q).rposition(|(a, b)| a != b).unwrap_or(w - 1) + 1;
        r = r.union(&IRect::new(x0 as i32, y as i32, x1 as i32, y as i32 + 1));
    }
    if r.is_empty() { IRect::new(0, 0, 1, 1) } else { r }
}
fn cut(v: &[[u8; 4]], w: usize, r: IRect) -> Vec<[u8; 4]> { (r.y0..r.y1).flat_map(|y| v[y as usize * w + r.x0 as usize..y as usize * w + r.x1 as usize].iter().copied()).collect() }

pub fn encode_gif(d: &Document) -> Result<Vec<u8>, String> {
    let err = |e: gif::EncodingError| format!("Export failed: {e}");
    let (w, mut out) = (d.w as usize, vec![]);
    let mut enc = gif::Encoder::new(&mut out, d.w as u16, d.h as u16, &[]).map_err(err)?;
    // GIF counts repeats after the first play.
    match d.anim.plays { 0 => enc.set_repeat(gif::Repeat::Infinite).map_err(err)?, 1 => {} n => enc.set_repeat(gif::Repeat::Finite((n - 1).min(65535) as u16)).map_err(err)? }
    let (mut time, mut told) = (0u64, 0u64);
    let mut base = vec![[0u8; 4]; d.rect().len()];
    let mut write = |cur: Vec<[u8; 4]>, ms: u32, next: Option<&Vec<[u8; 4]>>| -> Result<(), String> {
        // Pixels can only become transparent again if the whole frame is cleared first.
        let clear = next.is_some_and(|n| cur.iter().zip(n).any(|(a, b)| a[3] > 0 && b[3] == 0));
        let r = if clear { d.rect() } else { changed(&base, &cur, w) };
        let mut px = cut(&cur, w, r);
        if !clear { for (p, b) in px.iter_mut().zip(cut(&base, w, r)) { if *p == b { *p = [0; 4] } } }
        let mut f = gif::Frame::from_rgba_speed(r.w() as u16, r.h() as u16, bytemuck::cast_slice_mut(&mut px), 10);
        (f.left, f.top) = (r.x0 as u16, r.y0 as u16);
        f.dispose = if clear { gif::DisposalMethod::Background } else { gif::DisposalMethod::Keep };
        // Hundredths of a second, rounded so that errors don't add up.
        time += ms as u64;
        f.delay = ((time + 5) / 10 - told).clamp(2, 65535) as u16;
        told += f.delay as u64;
        base = if clear { vec![[0; 4]; cur.len()] } else { cur };
        enc.write_frame(&f).map_err(err)
    };
    let mut held: Option<(Vec<[u8; 4]>, u32)> = None;
    d.render_frames(|_, ms, mut v| {
        // GIF pixels are either solid or empty.
        for p in &mut v { *p = if p[3] < 128 { [0; 4] } else { [p[0], p[1], p[2], 255] } }
        if let Some((c, m)) = held.take() { write(c, m, Some(&v))? }
        held = Some((v, ms));
        Ok(())
    })?;
    if let Some((c, m)) = held { write(c, m, None)? }
    drop(enc);
    Ok(out)
}
pub fn encode_apng(d: &Document) -> Result<Vec<u8>, String> {
    let err = |e: png::EncodingError| format!("Export failed: {e}");
    let mut out = vec![];
    let mut enc = png::Encoder::new(&mut out, d.w, d.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_animated(d.anim.len() as u32, d.anim.plays).map_err(err)?;
    let mut wr = enc.write_header().map_err(err)?;
    let mut base: Vec<[u8; 4]> = vec![];
    d.render_frames(|i, ms, v| {
        let r = if i == 0 { d.rect() } else { changed(&base, &v, d.w as usize) };
        wr.set_frame_position(0, 0).map_err(err)?;
        wr.set_frame_dimension(r.w() as u32, r.h() as u32).map_err(err)?;
        wr.set_frame_position(r.x0 as u32, r.y0 as u32).map_err(err)?;
        wr.set_frame_delay(ms as u16, 1000).map_err(err)?;
        wr.set_blend_op(png::BlendOp::Source).map_err(err)?;
        wr.write_image_data(bytemuck::cast_slice(&cut(&v, d.w as usize, r))).map_err(err)?;
        base = v;
        Ok(())
    })?;
    wr.finish().map_err(err)?;
    Ok(out)
}
