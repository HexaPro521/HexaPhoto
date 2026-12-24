//! Layer effects (shadows, glows, strokes, overlays, bevel).
use super::blend::BlendMode;
use super::doc::Layer;
use super::filters::blur_plane;
use super::params::*;
use super::select::distance;
use super::tiles::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FxKind { DropShadow, InnerShadow, OuterGlow, InnerGlow, Bevel, ColorOverlay, GradientOverlay, Stroke }
use FxKind::*;
impl FxKind {
    pub const ALL: [FxKind; 8] = [DropShadow, InnerShadow, OuterGlow, InnerGlow, Bevel, ColorOverlay, GradientOverlay, Stroke];
    pub fn name(self) -> &'static str {
        match self {
            DropShadow => "Drop Shadow", InnerShadow => "Inner Shadow", OuterGlow => "Outer Glow", InnerGlow => "Inner Glow",
            Bevel => "Bevel & Emboss", ColorOverlay => "Color Overlay", GradientOverlay => "Gradient Overlay", Stroke => "Stroke",
        }
    }
    pub fn params(self) -> &'static [Param] {
        match self {
            DropShadow | InnerShadow => const { &[c("Color", [0.0; 3]), f("Opacity", 0.0, 100.0, 60.0), f("Angle", -180.0, 180.0, 120.0), f("Distance", 0.0, 300.0, 8.0), f("Spread", 0.0, 100.0, 0.0), f("Size", 0.0, 250.0, 10.0)] },
            OuterGlow | InnerGlow => const { &[c("Color", [1.0, 0.95, 0.7]), f("Opacity", 0.0, 100.0, 60.0), f("Spread", 0.0, 100.0, 0.0), f("Size", 0.0, 250.0, 14.0)] },
            Bevel => const { &[f("Size", 1.0, 100.0, 6.0), f("Depth", 1.0, 500.0, 100.0), f("Angle", -180.0, 180.0, 120.0), f("Altitude", 0.0, 90.0, 30.0), f("Highlight opacity", 0.0, 100.0, 75.0), f("Shadow opacity", 0.0, 100.0, 75.0)] },
            ColorOverlay => const { &[c("Color", [0.9, 0.2, 0.2]), f("Opacity", 0.0, 100.0, 100.0)] },
            GradientOverlay => const { &[f("Opacity", 0.0, 100.0, 100.0), f("Angle", -180.0, 180.0, 90.0), b("Radial", false)] },
            Stroke => const { &[c("Color", [0.0; 3]), f("Opacity", 0.0, 100.0, 100.0), f("Size", 1.0, 250.0, 3.0), e("Position", &["Outside", "Inside", "Center"], 0)] },
        }
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Effect {
    pub kind: FxKind,
    pub on: bool,
    pub p: Vec<f32>,
    pub mode: BlendMode,
    pub grad: Gradient,
}
impl Effect {
    pub fn new(kind: FxKind) -> Self {
        let mode = match kind { DropShadow | InnerShadow => BlendMode::Multiply, OuterGlow | InnerGlow => BlendMode::Screen, _ => BlendMode::Normal };
        Self { kind, on: true, p: defaults(kind.params()), mode, grad: Gradient::default() }
    }
}
#[derive(Default)]
pub struct FxOut {
    pub behind: Vec<(BlendMode, Pixels)>,
    pub inner: Vec<(BlendMode, Pixels)>,
}

pub fn render(l: &Layer) -> FxOut {
    let mut out = FxOut::default();
    let tight = l.pixels().content_bounds();
    if tight.is_empty() {
        return out;
    }
    let fx: Vec<Effect> = FxKind::ALL.iter().flat_map(|k| l.fx.iter().filter(move |e| e.on && e.kind == *k)).cloned().map(|mut e| { sanitize(e.kind.params(), &mut e.p); e }).collect();
    let pad = fx.iter().map(|e| match e.kind { DropShadow => e.p[5] + e.p[7] * 1.6, OuterGlow => e.p[5] * 1.6, Stroke => e.p[4], _ => 0.0 }).fold(0.0, f32::max) as i32 + 3;
    let r = tight.grow(pad);
    let (w, h) = (r.w() as usize, r.h() as usize);
    let mut a: Vec<f32> = l.pixels().read(r).par_iter().map(|p| p[3] as f32 / 255.0).collect();
    if let Some(m) = l.mask.as_ref().filter(|m| m.enabled) {
        a.par_iter_mut().zip(m.map.read(r)).for_each(|(a, m)| *a *= m as f32 / 255.0);
    }
    let inv = || a.iter().map(|v| 1.0 - v).collect::<Vec<_>>();
    // Soft plane: spread hardens the falloff, matching a choke of the blurred edge.
    let soft = |src: Vec<f32>, spread: f32, size: f32| {
        let mut b = blur_plane(&src, w, h, size * 0.5);
        let k = 1.0 / (1.0 - spread / 100.0).max(0.01);
        b.par_iter_mut().for_each(|v| *v = (*v * k).min(1.0));
        b
    };
    let shifted = |src: &[f32], dx: i32, dy: i32, fill: f32| {
        let mut o = vec![fill; w * h];
        o.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let sy = y as i32 - dy;
            if sy >= 0 && sy < h as i32 {
                for (x, v) in row.iter_mut().enumerate() {
                    let sx = x as i32 - dx;
                    if sx >= 0 && sx < w as i32 {
                        *v = src[sy as usize * w + sx as usize];
                    }
                }
            }
        });
        o
    };
    let make = |f: &(dyn Fn(usize) -> ([f32; 3], f32) + Sync)| {
        let d: Vec<[u8; 4]> = (0..w * h).into_par_iter().map(|i| { let (c, al) = f(i); if al <= 0.002 { [0; 4] } else { [to8(c[0]), to8(c[1]), to8(c[2]), to8(al.min(1.0))] } }).collect();
        TileMap::from_vec(r, &d, [0; 4])
    };
    for e in &fx {
        let p = &e.p;
        let rgb = [p[0], p.get(1).copied().unwrap_or(0.0), p.get(2).copied().unwrap_or(0.0)];
        match e.kind {
            DropShadow | InnerShadow => {
                let (s, c) = p[4].to_radians().sin_cos();
                let (dx, dy) = ((-c * p[5]).round() as i32, (s * p[5]).round() as i32);
                let op = p[3] / 100.0;
                if e.kind == DropShadow {
                    let s = shifted(&soft(a.clone(), p[6], p[7]), dx, dy, 0.0);
                    out.behind.push((e.mode, make(&|i| (rgb, s[i] * op * (1.0 - a[i])))));
                } else {
                    let s = shifted(&soft(inv(), p[6], p[7]), dx, dy, 1.0);
                    out.inner.push((e.mode, make(&|i| (rgb, s[i] * op * a[i]))));
                }
            }
            OuterGlow => {
                let s = soft(a.clone(), p[4], p[5]);
                out.behind.push((e.mode, make(&|i| (rgb, s[i] * p[3] / 100.0 * (1.0 - a[i])))));
            }
            InnerGlow => {
                let s = soft(inv(), p[4], p[5]);
                out.inner.push((e.mode, make(&|i| (rgb, s[i] * p[3] / 100.0 * a[i]))));
            }
            Bevel => {
                let hm = blur_plane(&a, w, h, p[0] * 0.5);
                let (sa, ca) = p[2].to_radians().sin_cos();
                let (sz, cz) = p[3].to_radians().sin_cos();
                let lv = [ca * cz, -sa * cz, sz];
                let k = p[1] / 100.0 * p[0];
                let shade: Vec<f32> = (0..w * h).into_par_iter().map(|i| {
                    let (x, y) = (i % w, i / w);
                    let g = |x: usize, y: usize| hm[y.min(h - 1) * w + x.min(w - 1)];
                    let nx = -(g(x + 1, y) - g(x.saturating_sub(1), y)) * k;
                    let ny = -(g(x, y + 1) - g(x, y.saturating_sub(1))) * k;
                    (nx * lv[0] + ny * lv[1] + lv[2]) / (nx * nx + ny * ny + 1.0).sqrt() - lv[2]
                }).collect();
                out.inner.push((BlendMode::Screen, make(&|i| ([1.0; 3], shade[i].max(0.0) * a[i] * p[4] / 100.0))));
                out.inner.push((BlendMode::Multiply, make(&|i| ([0.0; 3], (-shade[i]).max(0.0) * a[i] * p[5] / 100.0))));
            }
            ColorOverlay => out.inner.push((e.mode, make(&|i| (rgb, a[i] * p[3] / 100.0)))),
            GradientOverlay => {
                let (s, c) = p[1].to_radians().sin_cos();
                let (tw, th) = (tight.w() as f32, tight.h() as f32);
                let ext = ((tw * c).abs() + (th * s).abs()).max(1.0);
                out.inner.push((e.mode, make(&|i| {
                    let x = (i % w) as f32 + 0.5 - pad as f32 - tw / 2.0;
                    let y = (i / w) as f32 + 0.5 - pad as f32 - th / 2.0;
                    let t = if p[2] > 0.5 { x.hypot(y) / (tw.hypot(th) / 2.0) } else { (x * c - y * s) / ext + 0.5 };
                    let g = e.grad.sample(t);
                    ([g[0], g[1], g[2]], g[3] * a[i] * p[0] / 100.0)
                })));
            }
            Stroke => {
                let (op, size) = (p[3] / 100.0, p[4]);
                let (o_w, i_w) = match p[5] as i32 { 0 => (size, 0.0), 1 => (0.0, size), _ => (size / 2.0, size / 2.0) };
                if o_w > 0.0 {
                    let d = distance(&a, w, h);
                    let m = make(&|i| (rgb, (o_w + 1.0 - d[i]).clamp(0.0, 1.0) * op * (1.0 - a[i])));
                    out.behind.push((e.mode, m));
                }
                if i_w > 0.0 {
                    let d = distance(&inv(), w, h);
                    out.inner.push((e.mode, make(&|i| (rgb, (i_w + 1.0 - d[i]).clamp(0.0, 1.0) * op * a[i]))));
                }
            }
        }
    }
    out
}
