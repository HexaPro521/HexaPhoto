//! Document model: a tree of layers, bottom first.
use super::adjust::Adjustment;
use super::blend::BlendMode;
use super::fx::{Effect, FxOut};
use super::select::Mask;
use super::shape::ShapeData;
use super::text::TextData;
use super::tiles::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_DIM: u32 = 30000;
static IDS: AtomicU64 = AtomicU64::new(1);
pub fn new_id() -> u64 {
    IDS.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LayerMask {
    pub map: TileMap<u8>,
    pub enabled: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum LayerKind {
    Raster(Pixels),
    Adjust(Adjustment),
    Text(TextData),
    Shape(ShapeData),
    Group { children: Vec<Layer>, open: bool },
}

#[derive(Clone, Default)]
pub struct Cache {
    text: Option<(TextData, Arc<Pixels>)>,
    shape: Option<(ShapeData, Arc<Pixels>)>,
    fx: Option<(u64, u64, Vec<Effect>, Arc<FxOut>)>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    #[serde(default = "one")]
    pub fill: f32,
    pub mode: BlendMode,
    #[serde(default)]
    pub clip: bool,
    #[serde(default)]
    pub lock_alpha: bool,
    #[serde(default)]
    pub lock_pixels: bool,
    #[serde(default)]
    pub lock_pos: bool,
    /// Layer-local origin in document space. Pixels and mask share it.
    pub ox: i32,
    pub oy: i32,
    #[serde(default)]
    pub mask: Option<LayerMask>,
    #[serde(default)]
    pub fx: Vec<Effect>,
    pub kind: LayerKind,
    #[serde(skip)]
    pub cache: Cache,
}
fn one() -> f32 {
    1.0
}

static NO_PIXELS: std::sync::LazyLock<Pixels> = std::sync::LazyLock::new(Pixels::blank);

impl Layer {
    pub fn new(name: impl Into<String>, kind: LayerKind) -> Self {
        let mode = if matches!(kind, LayerKind::Group { .. }) { BlendMode::PassThrough } else { BlendMode::Normal };
        Self {
            id: new_id(), name: name.into(), visible: true, opacity: 1.0, fill: 1.0, mode, clip: false, lock_alpha: false, lock_pixels: false, lock_pos: false,
            ox: 0, oy: 0, mask: None, fx: vec![], kind, cache: Cache::default(),
        }
    }
    pub fn raster(name: impl Into<String>, px: Pixels) -> Self {
        Self::new(name, LayerKind::Raster(px))
    }
    pub fn is_group(&self) -> bool {
        matches!(self.kind, LayerKind::Group { .. })
    }
    pub fn is_adjust(&self) -> bool {
        matches!(self.kind, LayerKind::Adjust(_))
    }
    pub fn children(&self) -> Option<&Vec<Layer>> {
        if let LayerKind::Group { children, .. } = &self.kind { Some(children) } else { None }
    }
    pub fn children_mut(&mut self) -> Option<&mut Vec<Layer>> {
        if let LayerKind::Group { children, .. } = &mut self.kind { Some(children) } else { None }
    }
    /// Rendered pixels; text and shapes require a prior `prepare`.
    pub fn pixels(&self) -> &Pixels {
        match &self.kind {
            LayerKind::Raster(p) => p,
            LayerKind::Text(_) => self.cache.text.as_ref().map_or(&NO_PIXELS, |c| &c.1),
            LayerKind::Shape(_) => self.cache.shape.as_ref().map_or(&NO_PIXELS, |c| &c.1),
            _ => &NO_PIXELS,
        }
    }
    pub fn raster_mut(&mut self) -> Option<&mut Pixels> {
        if let LayerKind::Raster(p) = &mut self.kind { Some(p) } else { None }
    }
    pub fn fx_out(&self) -> Option<&FxOut> {
        self.cache.fx.as_ref().map(|c| &*c.3)
    }
    pub fn prepare(&mut self) {
        match &mut self.kind {
            LayerKind::Text(t) => {
                if self.cache.text.as_ref().is_none_or(|c| c.0 != *t) {
                    self.cache.text = Some((t.clone(), Arc::new(t.render())));
                }
            }
            LayerKind::Shape(s) => {
                if self.cache.shape.as_ref().is_none_or(|c| c.0 != *s) {
                    self.cache.shape = Some((s.clone(), Arc::new(s.render())));
                }
            }
            LayerKind::Group { children, .. } => children.iter_mut().for_each(Layer::prepare),
            _ => {}
        }
        if self.is_group() || self.is_adjust() || !self.fx.iter().any(|e| e.on) {
            self.cache.fx = None;
            return;
        }
        let key = (self.pixels().rev(), self.mask.as_ref().filter(|m| m.enabled).map_or(0, |m| m.map.rev()));
        if self.cache.fx.as_ref().is_none_or(|c| (c.0, c.1) != key || c.2 != self.fx) {
            let out = super::fx::render(self);
            self.cache.fx = Some((key.0, key.1, self.fx.clone(), Arc::new(out)));
        }
    }
    /// Turns text and shapes into plain pixels.
    pub fn rasterize(&mut self) {
        self.prepare();
        if matches!(self.kind, LayerKind::Text(_) | LayerKind::Shape(_)) {
            self.kind = LayerKind::Raster(self.pixels().clone());
        }
    }
    /// Tight content bounds in document space.
    pub fn bounds(&self) -> IRect {
        match &self.kind {
            LayerKind::Group { children, .. } => children.iter().fold(IRect::EMPTY, |r, l| r.union(&l.bounds())),
            _ => {
                let b = self.pixels().content_bounds();
                if b.is_empty() { b } else { b.shift(self.ox, self.oy) }
            }
        }
    }
    pub fn translate(&mut self, dx: i32, dy: i32) {
        self.ox += dx;
        self.oy += dy;
        if let Some(c) = self.children_mut() {
            c.iter_mut().for_each(|l| l.translate(dx, dy));
        }
    }
    pub fn refresh_ids(&mut self) {
        self.id = new_id();
        if let Some(c) = self.children_mut() {
            c.iter_mut().for_each(Layer::refresh_ids);
        }
    }
    pub fn visit_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        f(self);
        if let Some(c) = self.children_mut() {
            c.iter_mut().for_each(|l| l.visit_mut(f));
        }
    }
    pub fn visit(&self, f: &mut dyn FnMut(&Layer)) {
        f(self);
        if let Some(c) = self.children() {
            c.iter().for_each(|l| l.visit(f));
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Document {
    pub w: u32,
    pub h: u32,
    #[serde(default = "dpi")]
    pub dpi: f32,
    pub layers: Vec<Layer>,
    pub active: u64,
    #[serde(default)]
    pub anim: super::anim::Anim,
    /// Lines that help to place things: upright ones by x, lying ones by y.
    #[serde(default)]
    pub guides: [Vec<f32>; 2],
    #[serde(skip)]
    pub sel: Option<Arc<Mask>>,
    /// Something to tell the user after opening.
    #[serde(skip)]
    pub note: Option<String>,
}
fn dpi() -> f32 {
    72.0
}

fn find<'a>(ls: &'a [Layer], id: u64) -> Option<&'a Layer> {
    ls.iter().find_map(|l| if l.id == id { Some(l) } else { l.children().and_then(|c| find(c, id)) })
}
fn find_mut(ls: &mut [Layer], id: u64) -> Option<&mut Layer> {
    for l in ls {
        if l.id == id {
            return Some(l);
        }
        if let Some(c) = l.children_mut()
            && let Some(r) = find_mut(c, id)
        {
            return Some(r);
        }
    }
    None
}
/// Runs `f` with the sibling list that holds `id` and its index there.
fn with_siblings<R>(ls: &mut Vec<Layer>, id: u64, f: &mut dyn FnMut(&mut Vec<Layer>, usize) -> R) -> Option<R> {
    if let Some(i) = ls.iter().position(|l| l.id == id) {
        return Some(f(ls, i));
    }
    ls.iter_mut().find_map(|l| l.children_mut().and_then(|c| with_siblings(c, id, f)))
}

impl Document {
    pub fn new(w: u32, h: u32, bg: Option<[u8; 4]>) -> Self {
        let (w, h) = (w.clamp(1, MAX_DIM), h.clamp(1, MAX_DIM));
        let mut px = Pixels::blank();
        if let Some(c) = bg {
            px.map_rect(IRect::new(0, 0, w as i32, h as i32), |_, _, _| c);
        }
        let l = Layer::raster(if bg.is_some() { "Background" } else { "Layer 1" }, px);
        Self { w, h, dpi: 72.0, active: l.id, layers: vec![l], anim: Default::default(), guides: Default::default(), sel: None, note: None }
    }
    pub fn from_pixels(w: u32, h: u32, data: &[[u8; 4]], name: &str) -> Self {
        let l = Layer::raster(name, TileMap::from_vec(IRect::new(0, 0, w as i32, h as i32), data, [0; 4]));
        Self { w, h, dpi: 72.0, active: l.id, layers: vec![l], anim: Default::default(), guides: Default::default(), sel: None, note: None }
    }
    pub fn rect(&self) -> IRect {
        IRect::new(0, 0, self.w as i32, self.h as i32)
    }
    pub fn layer(&self, id: u64) -> Option<&Layer> {
        find(&self.layers, id)
    }
    pub fn layer_mut(&mut self, id: u64) -> Option<&mut Layer> {
        find_mut(&mut self.layers, id)
    }
    pub fn active(&self) -> Option<&Layer> {
        self.layer(self.active)
    }
    pub fn active_mut(&mut self) -> Option<&mut Layer> {
        let id = self.active;
        self.layer_mut(id)
    }
    pub fn prepare(&mut self) {
        self.layers.iter_mut().for_each(Layer::prepare);
    }
    pub fn count(&self) -> usize {
        let mut n = 0;
        self.layers.iter().for_each(|l| l.visit(&mut |_| n += 1));
        n
    }
    /// Inserts above the active layer and makes the new layer active.
    pub fn insert(&mut self, l: Layer) {
        let id = l.id;
        let mut l = Some(l);
        let act = self.active;
        if let Some(LayerKind::Group { children, open: true }) = self.active_mut().map(|a| &mut a.kind) {
            children.extend(l.take());
        } else {
            with_siblings(&mut self.layers, act, &mut |v, i| {
                if let Some(l) = l.take() {
                    v.insert(i + 1, l);
                }
            });
        }
        self.layers.extend(l);
        self.active = id;
    }
    pub fn remove(&mut self, id: u64) -> Option<Layer> {
        let (l, next) = with_siblings(&mut self.layers, id, &mut |v, i| {
            let l = v.remove(i);
            (l, v.get(i.saturating_sub(1)).map(|n| n.id))
        })?;
        if self.layer(self.active).is_none() {
            self.active = next.or(self.layers.last().map(|l| l.id)).unwrap_or(0);
        }
        Some(l)
    }
    /// Moves `id` directly above/below `target`, or to the top of a group.
    pub fn move_layer(&mut self, id: u64, target: u64, place: Place) -> bool {
        let inside_self = self.layer(id).is_none_or(|l| {
            let mut hit = false;
            l.visit(&mut |c| hit |= c.id == target);
            hit
        });
        if inside_self || self.layer(target).is_none() {
            return false;
        }
        let act = self.active;
        let Some(l) = self.remove(id) else { return false };
        let mut l = Some(l);
        if place == Place::Into {
            if let Some(LayerKind::Group { children, .. }) = self.layer_mut(target).map(|t| &mut t.kind) {
                children.extend(l.take());
            }
        }
        if l.is_some() {
            with_siblings(&mut self.layers, target, &mut |v, i| {
                if let Some(l) = l.take() {
                    v.insert(if place == Place::Below { i } else { i + 1 }, l);
                }
            });
        }
        self.active = act;
        true
    }
    /// Steps a layer up or down among its siblings.
    pub fn nudge(&mut self, id: u64, up: bool) -> bool {
        with_siblings(&mut self.layers, id, &mut |v, i| {
            let j = if up { i + 1 } else { i.wrapping_sub(1) };
            if j < v.len() { v.swap(i, j); true } else { false }
        })
        .unwrap_or(false)
    }
    pub fn below(&mut self, id: u64) -> Option<u64> {
        with_siblings(&mut self.layers, id, &mut |v, i| i.checked_sub(1).map(|j| v[j].id)).flatten()
    }
    pub fn duplicate(&mut self, id: u64) -> bool {
        let Some(mut l) = self.layer(id).cloned() else { return false };
        let ids = |l: &Layer| { let mut v = vec![]; l.visit(&mut |l| v.push(l.id)); v };
        self.sync();
        let old = ids(&l);
        l.refresh_ids();
        self.copy_looks(&old, &ids(&l));
        l.name += " copy";
        let nid = l.id;
        let mut l = Some(l);
        with_siblings(&mut self.layers, id, &mut |v, i| v.insert(i + 1, l.take().expect("inserted once")));
        self.active = nid;
        true
    }
    pub fn group_layer(&mut self, id: u64) {
        let g = with_siblings(&mut self.layers, id, &mut |v, i| {
            let l = v.remove(i);
            let g = Layer::new("Group", LayerKind::Group { children: vec![l], open: true });
            let gid = g.id;
            v.insert(i, g);
            gid
        });
        if let Some(g) = g {
            self.active = g;
        }
    }
    pub fn ungroup(&mut self, id: u64) -> bool {
        let r = with_siblings(&mut self.layers, id, &mut |v, i| {
            if !v[i].is_group() {
                return None;
            }
            let LayerKind::Group { children, .. } = v.remove(i).kind else { return None };
            let first = children.last().map(|l| l.id);
            v.splice(i..i, children);
            Some(first)
        })
        .flatten();
        if let Some(a) = r {
            self.active = a.or(self.layers.last().map(|l| l.id)).unwrap_or(0);
        }
        r.is_some()
    }
    /// Topmost visible layer with content at a document pixel.
    pub fn hit(&self, x: i32, y: i32) -> Option<u64> {
        fn go(ls: &[Layer], x: i32, y: i32) -> Option<u64> {
            ls.iter().rev().filter(|l| l.visible).find_map(|l| match l.children() {
                Some(c) => go(c, x, y),
                None => (l.pixels().get(x - l.ox, y - l.oy)[3] > 25 && l.mask.as_ref().is_none_or(|m| !m.enabled || m.map.get(x - l.ox, y - l.oy) > 25)).then_some(l.id),
            })
        }
        go(&self.layers, x, y)
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Above,
    Below,
    Into,
}
