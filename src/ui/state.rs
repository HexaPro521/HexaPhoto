//! An open document: history, view transform and the on-screen texture cache.
use crate::engine::{compose, doc::*, io, tiles::*};
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const CHUNK: i32 = 512;
const HISTORY: usize = 80;
static KEYS: AtomicU64 = AtomicU64::new(1);

pub struct DocState {
    pub key: u64,
    pub doc: Document,
    pub hist: Vec<(String, Document, u64)>,
    pub idx: usize,
    saved: u64,
    pub path: Option<PathBuf>,
    /// Android document link for saving in place.
    pub uri: String,
    pub name: String,
    pub zoom: f32,
    /// Screen offset of the document origin from the canvas corner, in points.
    pub pan: Vec2,
    pub fit: bool,
    pub edit_mask: bool,
    pub pending: Option<(String, f64)>,
    pub comp: Vec<[u8; 4]>,
    pub comp_rev: u64,
    dirty: IRect,
    level: u32,
    chunks: HashMap<(i32, i32), TextureHandle>,
    stale: HashSet<(i32, i32)>,
    pub outline: Option<(usize, Vec<[[i32; 2]; 2]>)>,
    pub autosaved: u64,
    pub frames: super::timeline::Frames,
    pub play: Option<super::timeline::Play>,
    pub glide: Option<Glide>,
}
/// A smooth change of view: zoom and pan at the start and end, and when it began.
pub struct Glide { pub from: (f32, Vec2), pub to: (f32, Vec2), pub at: f64 }
/// Reduces an area of an image by averaging blocks of `s` pixels.
pub fn shrink(src: &[[u8; 4]], w: usize, r: IRect, s: i32) -> ColorImage {
    use rayon::prelude::*;
    let (tw, th) = ((r.w() + s - 1) / s, (r.h() + s - 1) / s);
    let mut px = vec![Color32::TRANSPARENT; (tw * th) as usize];
    px.par_chunks_mut(tw as usize).enumerate().for_each(|(ty, row)| {
        for (tx, o) in row.iter_mut().enumerate() {
            let (x0, y0) = (r.x0 + tx as i32 * s, r.y0 + ty as i32 * s);
            if s == 1 {
                let p = src[y0 as usize * w + x0 as usize];
                *o = Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]);
                continue;
            }
            // At most 4x4 samples per output pixel.
            let st = (s / 4).max(1);
            let (mut a, mut n) = ([0u32; 4], 0);
            for y in (y0..(y0 + s).min(r.y1)).step_by(st as usize) { for x in (x0..(x0 + s).min(r.x1)).step_by(st as usize) {
                let p = src[y as usize * w + x as usize];
                for c in 0..3 { a[c] += p[c] as u32 * p[3] as u32 }
                a[3] += p[3] as u32;
                n += 1;
            } }
            let q = |v: u32| (v / (255 * n)) as u8;
            *o = Color32::from_rgba_premultiplied(q(a[0]), q(a[1]), q(a[2]), (a[3] / n) as u8);
        }
    });
    ColorImage::new([tw as usize, th as usize], px)
}
impl DocState {
    pub fn new(doc: Document, name: String, path: Option<PathBuf>) -> Self {
        let key = KEYS.fetch_add(1, Ordering::Relaxed);
        let rev = next_rev();
        let mut s = Self {
            key, hist: vec![("Open".into(), doc.clone(), rev)], idx: 0, saved: rev, path, uri: String::new(), name, zoom: 1.0, pan: Vec2::ZERO, fit: true, edit_mask: false, pending: None,
            comp: vec![], comp_rev: 0, dirty: IRect::EMPTY, level: 0, chunks: HashMap::new(), stale: HashSet::new(), outline: None, autosaved: rev, frames: Default::default(), play: None, glide: None, doc,
        };
        s.resized();
        s
    }
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let doc = io::open(&path)?;
        let name = path.file_name().map_or("Image".into(), |n| n.to_string_lossy().into_owned());
        Ok(Self::new(doc, name, Some(path)))
    }
    pub fn rev(&self) -> u64 { self.hist[self.idx].2 }
    pub fn modified(&self) -> bool { self.pending.is_some() || self.rev() != self.saved }
    pub fn mark_saved(&mut self) { self.saved = self.rev() }
    pub fn mark_saved_at(&mut self, rev: u64) { self.saved = rev }
    pub fn mark_unsaved(&mut self) { self.saved = 0 }

    pub fn touch(&mut self, r: IRect) { self.dirty = self.dirty.union(&r.intersect(&self.doc.rect())) }
    pub fn touch_all(&mut self) { self.dirty = self.doc.rect() }
    /// Marks a painted area, widened to everything when effects depend on it.
    pub fn touch_layer(&mut self, r: IRect) {
        if self.doc.active().is_some_and(|l| l.fx.iter().any(|e| e.on)) { self.touch_all() } else { self.touch(r) }
    }
    fn resized(&mut self) {
        self.comp = vec![[0; 4]; self.doc.rect().len()];
        self.chunks.clear();
        self.stale.clear();
        self.touch_all();
    }
    /// Records the current document as a history step.
    pub fn commit(&mut self, name: impl Into<String>) {
        self.pending = None;
        self.hist.truncate(self.idx + 1);
        self.hist.push((name.into(), self.doc.clone(), next_rev()));
        if self.hist.len() > HISTORY { self.hist.remove(0); }
        self.trim_history(crate::platform::HISTORY_BYTES);
        self.idx = self.hist.len() - 1;
        self.fix_size();
    }
    /// Drops the oldest steps once their combined unique pixels exceed `budget` bytes.
    pub fn trim_history(&mut self, budget: u64) {
        let mut seen = HashSet::new();
        let (mut bytes, mut keep) = (0, 0);
        for (_, d, _) in self.hist.iter().rev() {
            d.layers.iter().for_each(|l| l.visit(&mut |l| {
                for (p, n) in l.pixels().tile_ids().filter(|_| matches!(l.kind, LayerKind::Raster(_))).chain(l.mask.iter().flat_map(|m| m.map.tile_ids())) { if seen.insert(p) { bytes += n } }
            }));
            // The newest two always stay, so one undo is possible even on huge images.
            if bytes > budget && keep >= 2 { break }
            keep += 1;
        }
        let drop = self.hist.len() - keep;
        self.hist.drain(..drop);
    }
    fn fix_size(&mut self) {
        if self.comp.len() != self.doc.rect().len() { self.resized(); self.fit = true }
        if !self.doc.active().is_some_and(|l| l.mask.is_some()) { self.edit_mask = false }
    }
    pub fn flush(&mut self) { if let Some((n, _)) = self.pending.take() { self.commit(n) } }
    pub fn jump(&mut self, i: usize) {
        self.flush();
        if i >= self.hist.len() { return }
        let old = (self.doc.w, self.doc.h);
        self.idx = i;
        self.doc = self.hist[i].1.clone();
        if (self.doc.w, self.doc.h) != old { self.resized(); self.fit = true }
        self.fix_size();
        self.touch_all();
    }
    pub fn undo(&mut self) { self.flush(); if self.idx > 0 { self.jump(self.idx - 1) } }
    pub fn redo(&mut self) { self.flush(); self.jump(self.idx + 1) }
    /// Restores the last committed state, dropping live changes.
    pub fn revert_live(&mut self) { self.pending = None; self.jump(self.idx) }

    /// Points per document pixel.
    pub fn scale(&self, ppp: f32) -> f32 { self.zoom / ppp }
    pub fn to_screen(&self, r: Rect, ppp: f32, p: [f32; 2]) -> Pos2 { r.min + self.pan + vec2(p[0], p[1]) * self.scale(ppp) }
    pub fn to_doc(&self, r: Rect, ppp: f32, p: Pos2) -> [f32; 2] { let v = (p - r.min - self.pan) / self.scale(ppp); [v.x, v.y] }
    pub fn zoom_at(&mut self, r: Rect, ppp: f32, at: Pos2, zoom: f32) {
        let d = self.to_doc(r, ppp, at);
        self.zoom = zoom.clamp(0.01, 64.0);
        self.glide = None;
        self.pan = at - r.min - vec2(d[0], d[1]) * self.scale(ppp);
        self.fit = false;
    }
    pub fn fit_to(&mut self, r: Rect, ppp: f32, limit: f32) {
        let (w, h) = (self.doc.w as f32, self.doc.h as f32);
        self.zoom = ((r.width() - 40.0) * ppp / w).min((r.height() - 40.0) * ppp / h).clamp(0.01, limit);
        self.pan = (r.size() - vec2(w, h) * self.scale(ppp)) / 2.0;
    }
    /// Recomposites changed areas.
    pub fn refresh(&mut self) {
        if self.dirty.is_empty() { return }
        self.doc.prepare();
        let r = std::mem::replace(&mut self.dirty, IRect::EMPTY).intersect(&self.doc.rect());
        if r.is_empty() { return }
        let d = compose::composite(&self.doc, r);
        let (w, n) = (self.doc.w as usize, r.w() as usize);
        if r == self.doc.rect() { self.comp = d } else { for (j, row) in d.chunks(n).enumerate() {
            let o = (r.y0 as usize + j) * w + r.x0 as usize;
            self.comp[o..o + n].copy_from_slice(row);
        } }
        self.comp_rev = next_rev();
        let c = CHUNK << self.level;
        for y in r.y0 / c..=(r.y1 - 1) / c { for x in r.x0 / c..=(r.x1 - 1) / c { self.stale.insert((x, y)); } }
    }
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, canvas: Rect, ppp: f32) {
        self.refresh();
        let level = if self.zoom >= 0.75 { 0 } else { ((1.0 / self.zoom).log2().round() as u32).min(6) };
        if level != self.level { self.level = level; self.chunks.clear(); self.stale.clear() }
        let c = CHUNK << level;
        let k = self.scale(ppp);
        let (w, h) = (self.doc.w as i32, self.doc.h as i32);
        let a = self.to_doc(canvas, ppp, canvas.min);
        let b = self.to_doc(canvas, ppp, canvas.max);
        let vis = IRect::new(a[0].floor() as i32, a[1].floor() as i32, b[0].ceil() as i32, b[1].ceil() as i32).intersect(&self.doc.rect());
        if vis.is_empty() { return }
        for cy in vis.y0 / c..=(vis.y1 - 1) / c {
            for cx in vis.x0 / c..=(vis.x1 - 1) / c {
                let r = IRect::new(cx * c, cy * c, ((cx + 1) * c).min(w), ((cy + 1) * c).min(h));
                if self.stale.remove(&(cx, cy)) || !self.chunks.contains_key(&(cx, cy)) {
                    let img = shrink(&self.comp, w as usize, r, 1 << level);
                    let o = TextureOptions { magnification: egui::TextureFilter::Nearest, ..TextureOptions::LINEAR };
                    match self.chunks.get_mut(&(cx, cy)) {
                        Some(t) => t.set(img, o),
                        None => { self.chunks.insert((cx, cy), ctx.load_texture("canvas", img, o)); }
                    }
                }
                let org = canvas.min + self.pan;
                let px = |v: Pos2| pos2((v.x * ppp).round() / ppp, (v.y * ppp).round() / ppp);
                let sr = Rect::from_min_max(px(org + vec2(r.x0 as f32, r.y0 as f32) * k), px(org + vec2(r.x1 as f32, r.y1 as f32) * k));
                painter.image(self.chunks[&(cx, cy)].id(), sr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
        }
        if self.chunks.len() > 400 { self.chunks.clear() }
    }
    pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        self.doc.rect().contains(x, y).then(|| self.comp.get(y as usize * self.doc.w as usize + x as usize).copied()).flatten()
    }
}
