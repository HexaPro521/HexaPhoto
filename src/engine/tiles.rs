//! Sparse, copy-on-write tiled pixel storage. Cloning a map only clones `Arc`s,
//! so whole-document undo snapshots share every tile that did not change.
use bytemuck::Pod;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const TS: i32 = 256;
/// Areas above this many pixels are copied in parallel.
const BIG: usize = 1 << 20;
const TLEN: usize = (TS * TS) as usize;

static REV: AtomicU64 = AtomicU64::new(1);
pub fn next_rev() -> u64 {
    REV.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}
impl IRect {
    pub const EMPTY: IRect = IRect { x0: 0, y0: 0, x1: 0, y1: 0 };
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn w(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }
    pub fn h(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }
    pub fn len(&self) -> usize {
        self.w() as usize * self.h() as usize
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn intersect(&self, o: &IRect) -> IRect {
        let r = IRect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1));
        if r.is_empty() { Self::EMPTY } else { r }
    }
    pub fn union(&self, o: &IRect) -> IRect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        IRect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn shift(&self, dx: i32, dy: i32) -> IRect {
        IRect::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
    pub fn grow(&self, n: i32) -> IRect {
        if self.is_empty() {
            return *self;
        }
        IRect::new(self.x0 - n, self.y0 - n, self.x1 + n, self.y1 + n)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

#[derive(Clone, Debug)]
pub struct TileMap<P> {
    tiles: HashMap<(i32, i32), Arc<Vec<P>>>,
    default: P,
    rev: u64,
}

pub type Pixels = TileMap<[u8; 4]>;

impl<P: Pod + PartialEq + Send + Sync> TileMap<P> {
    pub fn new(default: P) -> Self {
        Self { tiles: HashMap::new(), default, rev: next_rev() }
    }
    /// Changes whenever the contents may have changed.
    pub fn rev(&self) -> u64 {
        self.rev
    }
    pub fn default_value(&self) -> P {
        self.default
    }
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
    /// Identity and byte size of each tile, for measuring memory shared between snapshots.
    pub fn tile_ids(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        self.tiles.values().map(|t| (Arc::as_ptr(t) as usize, (TLEN * size_of::<P>()) as u64))
    }
    pub fn tile(&self, tx: i32, ty: i32) -> Option<&Arc<Vec<P>>> {
        self.tiles.get(&(tx, ty))
    }
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }
    pub fn get(&self, x: i32, y: i32) -> P {
        match self.tiles.get(&(x.div_euclid(TS), y.div_euclid(TS))) {
            Some(t) => t[(y.rem_euclid(TS) * TS + x.rem_euclid(TS)) as usize],
            None => self.default,
        }
    }
    /// Bounds of allocated tiles (not tight).
    pub fn tile_bounds(&self) -> IRect {
        self.tiles.keys().fold(IRect::EMPTY, |r, k| {
            r.union(&IRect::new(k.0 * TS, k.1 * TS, (k.0 + 1) * TS, (k.1 + 1) * TS))
        })
    }
    /// Tight bounds of pixels matching `f`.
    pub fn bounds_where(&self, f: impl Fn(P) -> bool + Sync) -> IRect {
        self.tiles
            .par_iter()
            .map(|(k, t)| {
                let mut r = IRect::EMPTY;
                for y in 0..TS {
                    let row = &t[(y * TS) as usize..((y + 1) * TS) as usize];
                    if let Some(a) = row.iter().position(|p| f(*p)) {
                        let b = row.iter().rposition(|p| f(*p)).unwrap_or(a);
                        let (ox, oy) = (k.0 * TS, k.1 * TS + y);
                        r = r.union(&IRect::new(ox + a as i32, oy, ox + b as i32 + 1, oy + 1));
                    }
                }
                r
            })
            .reduce(|| IRect::EMPTY, |a, b| a.union(&b))
    }
    pub fn read_into(&self, rect: IRect, out: &mut [P]) {
        debug_assert_eq!(out.len(), rect.len());
        if rect.is_empty() {
            return;
        }
        let w = rect.w() as usize;
        if rect.len() > BIG && rect.h() > TS {
            return out.par_chunks_mut(w * TS as usize).enumerate().for_each(|(i, o)| {
                let y0 = rect.y0 + i as i32 * TS;
                self.read_into(IRect::new(rect.x0, y0, rect.x1, (y0 + TS).min(rect.y1)), o)
            });
        }
        for ty in rect.y0.div_euclid(TS)..=(rect.y1 - 1).div_euclid(TS) {
            for tx in rect.x0.div_euclid(TS)..=(rect.x1 - 1).div_euclid(TS) {
                let r = IRect::new(tx * TS, ty * TS, (tx + 1) * TS, (ty + 1) * TS).intersect(&rect);
                let tile = self.tiles.get(&(tx, ty));
                let n = r.w() as usize;
                for y in r.y0..r.y1 {
                    let d = (y - rect.y0) as usize * w + (r.x0 - rect.x0) as usize;
                    match tile {
                        Some(t) => {
                            let s = ((y - ty * TS) * TS + r.x0 - tx * TS) as usize;
                            out[d..d + n].copy_from_slice(&t[s..s + n]);
                        }
                        None => out[d..d + n].fill(self.default),
                    }
                }
            }
        }
    }
    pub fn read(&self, rect: IRect) -> Vec<P> {
        let mut v = vec![self.default; rect.len()];
        self.read_into(rect, &mut v);
        v
    }
    /// Writes a rectangle; tiles whose content is unchanged stay shared.
    pub fn write(&mut self, rect: IRect, data: &[P]) {
        assert_eq!(data.len(), rect.len());
        if rect.is_empty() {
            return;
        }
        self.rev = next_rev();
        let w = rect.w() as usize;
        let mut work = vec![];
        for ty in rect.y0.div_euclid(TS)..=(rect.y1 - 1).div_euclid(TS) {
            for tx in rect.x0.div_euclid(TS)..=(rect.x1 - 1).div_euclid(TS) {
                work.push(((tx, ty), self.tiles.remove(&(tx, ty))));
            }
        }
        let def = self.default;
        let one = |(k, old): &mut ((i32, i32), Option<Arc<Vec<P>>>)| {
            let r = IRect::new(k.0 * TS, k.1 * TS, (k.0 + 1) * TS, (k.1 + 1) * TS).intersect(&rect);
            let n = r.w() as usize;
            let spans = (r.y0..r.y1).map(|y| (((y - k.1 * TS) * TS + r.x0 - k.0 * TS) as usize, (y - rect.y0) as usize * w + (r.x0 - rect.x0) as usize));
            let same = match old {
                Some(t) => spans.clone().all(|(d, s)| t[d..d + n] == data[s..s + n]),
                None => spans.clone().all(|(_, s)| data[s..s + n].iter().all(|p| *p == def)),
            };
            if same {
                return;
            }
            let t = Arc::make_mut(old.get_or_insert_with(|| Arc::new(vec![def; TLEN])));
            for (d, s) in spans {
                t[d..d + n].copy_from_slice(&data[s..s + n]);
            }
        };
        if rect.len() > BIG { work.par_iter_mut().for_each(one) } else { work.iter_mut().for_each(one) }
        self.tiles.extend(work.into_iter().filter_map(|(k, t)| t.map(|t| (k, t))));
    }
    pub fn from_vec(rect: IRect, data: &[P], default: P) -> Self {
        let mut m = Self::new(default);
        m.write(rect, data);
        m
    }
    /// Rewrites each pixel in `rect` in parallel.
    pub fn map_rect(&mut self, rect: IRect, f: impl Fn(i32, i32, P) -> P + Sync) {
        if rect.is_empty() {
            return;
        }
        let mut v = self.read(rect);
        let w = rect.w() as usize;
        v.par_chunks_mut(w).enumerate().for_each(|(j, row)| {
            for (i, p) in row.iter_mut().enumerate() {
                *p = f(rect.x0 + i as i32, rect.y0 + j as i32, *p);
            }
        });
        self.write(rect, &v);
    }
    /// Drops tiles that only contain the default value.
    pub fn trim(&mut self) {
        let d = self.default;
        let gone: Vec<_> = self.tiles.par_iter().filter(|(_, t)| t.iter().all(|p| *p == d)).map(|(k, _)| *k).collect();
        for k in gone {
            self.tiles.remove(&k);
        }
    }
}

impl Pixels {
    pub fn blank() -> Self {
        Self::new([0; 4])
    }
    pub fn content_bounds(&self) -> IRect {
        self.bounds_where(|p| p[3] != 0)
    }
}

#[derive(Serialize, Deserialize)]
struct Packed {
    default: serde_bytes::ByteBuf,
    tiles: Vec<(i32, i32, serde_bytes::ByteBuf)>,
}
impl<P: Pod> Serialize for TileMap<P> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut tiles: Vec<_> = self
            .tiles
            .iter()
            .map(|(k, t)| (k.0, k.1, serde_bytes::ByteBuf::from(bytemuck::cast_slice::<P, u8>(t).to_vec())))
            .collect();
        tiles.sort_by_key(|t| (t.1, t.0));
        Packed { default: serde_bytes::ByteBuf::from(bytemuck::bytes_of(&self.default).to_vec()), tiles }.serialize(s)
    }
}
impl<'de, P: Pod> Deserialize<'de> for TileMap<P> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let p = Packed::deserialize(d)?;
        let default = bytemuck::try_pod_read_unaligned(&p.default).map_err(|_| D::Error::custom("bad default pixel"))?;
        let mut tiles = HashMap::new();
        for (x, y, b) in p.tiles {
            if b.len() != TLEN * size_of::<P>() || x.unsigned_abs() > 1 << 20 || y.unsigned_abs() > 1 << 20 {
                return Err(D::Error::custom("bad tile"));
            }
            let mut v = vec![P::zeroed(); TLEN];
            bytemuck::cast_slice_mut::<P, u8>(&mut v).copy_from_slice(&b);
            tiles.insert((x, y), Arc::new(v));
        }
        Ok(Self { tiles, default, rev: next_rev() })
    }
}

/// Dense premultiplied float buffer used by filters and resampling.
#[derive(Clone)]
pub struct Buf {
    pub rect: IRect,
    pub data: Vec<[f32; 4]>,
}
pub fn premul(p: [u8; 4]) -> [f32; 4] {
    let a = p[3] as f32 / 255.0;
    let k = a / 255.0;
    [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, a]
}
pub fn unpremul(p: [f32; 4]) -> [u8; 4] {
    let s = straight(p);
    [to8(s[0]), to8(s[1]), to8(s[2]), to8(s[3])]
}
pub fn straight(p: [f32; 4]) -> [f32; 4] {
    let a = p[3].clamp(0.0, 1.0);
    if a <= 0.0005 {
        return [0.0; 4];
    }
    [p[0] / a, p[1] / a, p[2] / a, a]
}
pub fn to8(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}
impl Buf {
    pub fn w(&self) -> usize {
        self.rect.w() as usize
    }
    pub fn h(&self) -> usize {
        self.rect.h() as usize
    }
    pub fn from_map(m: &Pixels, rect: IRect) -> Self {
        Self { rect, data: m.read(rect).into_par_iter().map(premul).collect() }
    }
    pub fn to_px(&self) -> Vec<[u8; 4]> {
        self.data.par_iter().map(|p| unpremul(*p)).collect()
    }
    pub fn to_map(&self) -> Pixels {
        TileMap::from_vec(self.rect, &self.to_px(), [0; 4])
    }
    /// Generates a buffer from local (0-based) coordinates.
    pub fn generate(rect: IRect, f: impl Fn(i32, i32) -> [f32; 4] + Sync) -> Self {
        let mut data = vec![[0.0; 4]; rect.len()];
        if !rect.is_empty() {
            data.par_chunks_mut(rect.w() as usize).enumerate().for_each(|(y, row)| {
                for (x, p) in row.iter_mut().enumerate() {
                    *p = f(x as i32, y as i32);
                }
            });
        }
        Self { rect, data }
    }
    pub fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let x = x.clamp(0, self.rect.w() - 1) as usize;
        let y = y.clamp(0, self.rect.h() - 1) as usize;
        self.data[y * self.w() + x]
    }
    /// Transparent outside the buffer.
    pub fn at0(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.rect.w() || y >= self.rect.h() { [0.0; 4] } else { self.at(x, y) }
    }
    /// Bilinear, edge-clamped. Coordinates address pixel centres as integers.
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (ix, iy) = (fx as i32, fy as i32);
        let (a, b) = (self.at(ix, iy), self.at(ix.saturating_add(1), iy));
        let (c, d) = (self.at(ix, iy.saturating_add(1)), self.at(ix.saturating_add(1), iy.saturating_add(1)));
        std::array::from_fn(|i| (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty)
    }
    /// Applies a function to straight-alpha colour, keeping alpha.
    pub fn map_color(&self, f: impl Fn(i32, i32, [f32; 3]) -> [f32; 3] + Sync) -> Self {
        let w = self.w();
        Self::generate(self.rect, |x, y| {
            let s = straight(self.data[y as usize * w + x as usize]);
            let c = f(x, y, [s[0], s[1], s[2]]);
            std::array::from_fn(|i| if i == 3 { s[3] } else { c[i].clamp(0.0, 1.0) * s[3] })
        })
    }
}
