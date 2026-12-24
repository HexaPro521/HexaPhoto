//! Pixel filters. Each one maps a premultiplied `Buf` to a new `Buf` of the same size.
use super::blend::lum;
use super::compose::noise;
use super::params::*;
use super::select::{Mask, transpose};
use super::tiles::*;
use rayon::prelude::*;

macro_rules! filters { ($($cat:literal { $($v:ident $n:literal [$($p:expr),*]),* $(,)? })*) => {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Filter { $($($v),*),* }
    impl Filter {
        pub const MENU: &'static [(&'static str, &'static [Filter])] = &[$(($cat, &[$(Filter::$v),*])),*];
        pub fn name(self) -> &'static str { match self { $($(Filter::$v => $n),*),* } }
        pub fn params(self) -> &'static [Param] { match self { $($(Filter::$v => { const P: &[Param] = &[$($p),*]; P }),*),* } }
    }
}}
filters! {
    "Blur" {
        Gaussian "Gaussian Blur" [f("Radius", 0.1, 250.0, 4.0)],
        BoxBlur "Box Blur" [i("Radius", 1.0, 200.0, 5.0)],
        Motion "Motion Blur" [f("Angle", -180.0, 180.0, 0.0), i("Distance", 1.0, 500.0, 20.0)],
        Zoom "Zoom Blur" [f("Amount", 1.0, 100.0, 20.0), f("Center X %", 0.0, 100.0, 50.0), f("Center Y %", 0.0, 100.0, 50.0)],
        Spin "Spin Blur" [f("Angle", 0.5, 90.0, 10.0), f("Center X %", 0.0, 100.0, 50.0), f("Center Y %", 0.0, 100.0, 50.0)],
        Lens "Lens Blur" [i("Radius", 1.0, 60.0, 10.0), f("Highlights", 0.0, 100.0, 30.0)],
        Surface "Surface Blur" [i("Radius", 1.0, 20.0, 5.0), f("Threshold", 1.0, 255.0, 30.0)],
        TiltShift "Tilt-Shift" [f("Blur", 0.5, 100.0, 12.0), f("Focus position %", 0.0, 100.0, 50.0), f("Focus height %", 0.0, 100.0, 20.0), f("Falloff %", 1.0, 100.0, 25.0)],
    }
    "Sharpen" {
        Unsharp "Unsharp Mask" [f("Amount %", 1.0, 500.0, 80.0), f("Radius", 0.1, 100.0, 1.5), f("Threshold", 0.0, 100.0, 0.0)],
        HighPass "High Pass" [f("Radius", 0.1, 250.0, 8.0)],
        Clarity "Clarity" [f("Amount", -100.0, 100.0, 35.0), f("Radius", 5.0, 150.0, 40.0)],
    }
    "Noise" {
        AddNoise "Add Noise" [f("Amount %", 0.1, 200.0, 12.0), b("Monochromatic", true), b("Gaussian", true)],
        Median "Median" [i("Radius", 1.0, 15.0, 2.0)],
        Dust "Dust & Scratches" [i("Radius", 1.0, 15.0, 3.0), f("Threshold", 0.0, 255.0, 20.0)],
    }
    "Distort" {
        Twirl "Twirl" [f("Angle", -720.0, 720.0, 90.0), f("Radius %", 1.0, 150.0, 80.0)],
        Bulge "Pinch / Bulge" [f("Amount", -100.0, 100.0, 50.0), f("Radius %", 1.0, 150.0, 80.0)],
        Wave "Wave" [f("Amplitude", 0.0, 200.0, 12.0), f("Wavelength", 2.0, 800.0, 90.0), f("Phase", 0.0, 360.0, 0.0), b("Horizontal", true), b("Vertical", false)],
        Ripple "Water Ripple" [f("Amplitude", 0.0, 100.0, 10.0), f("Wavelength", 2.0, 300.0, 40.0)],
        LensDistort "Lens Correction" [f("Distortion", -100.0, 100.0, 20.0), f("Scale %", 50.0, 200.0, 100.0)],
        Polar "Polar Coordinates" [e("Direction", &["Rectangular to polar", "Polar to rectangular"], 0)],
    }
    "Pixelate" {
        Mosaic "Mosaic" [i("Cell size", 2.0, 300.0, 12.0)],
        Crystallize "Crystallize" [i("Cell size", 3.0, 300.0, 16.0)],
        Halftone "Halftone" [f("Dot size", 2.0, 100.0, 8.0), f("Angle", 0.0, 90.0, 45.0), b("Color", false)],
    }
    "Stylize" {
        Emboss "Emboss" [f("Angle", -180.0, 180.0, 135.0), f("Height", 1.0, 20.0, 2.0), f("Amount %", 1.0, 500.0, 100.0)],
        Edges "Find Edges" [f("Strength", 0.1, 10.0, 2.0), b("Dark lines on white", true)],
        Oil "Oil Paint" [i("Radius", 1.0, 12.0, 4.0), i("Detail", 4.0, 40.0, 20.0)],
        Solarize "Solarize" [f("Threshold", 0.0, 255.0, 128.0)],
    }
    "Light & Color" {
        ShadowsHighlights "Shadows / Highlights" [f("Shadows", 0.0, 100.0, 35.0), f("Highlights", 0.0, 100.0, 0.0), f("Radius", 1.0, 200.0, 30.0)],
        Bloom "Bloom" [f("Threshold", 0.0, 255.0, 170.0), f("Radius", 1.0, 200.0, 24.0), f("Intensity %", 0.0, 300.0, 80.0)],
        Vignette "Vignette" [f("Amount", -100.0, 100.0, -50.0), f("Midpoint", 0.0, 100.0, 50.0), f("Feather", 1.0, 100.0, 60.0)],
        Chromatic "Chromatic Aberration" [f("Shift", -30.0, 30.0, 4.0)],
        Grain "Film Grain" [f("Amount", 0.0, 100.0, 25.0), f("Size", 1.0, 8.0, 1.5)],
    }
    "Render" {
        Clouds "Clouds" [f("Scale", 8.0, 1000.0, 220.0), i("Seed", 0.0, 999.0, 1.0), c("Color A", [0.12, 0.3, 0.6]), c("Color B", [1.0, 1.0, 1.0])],
    }
}

/// Runs a horizontal box blur (edge clamped) of integer radius on interleaved rows.
fn box_rows<const C: usize>(s: &[[f32; C]], w: usize, r: usize) -> Vec<[f32; C]> {
    let mut o = vec![[0.0; C]; s.len()];
    let k = 1.0 / (2 * r + 1) as f32;
    o.par_chunks_mut(w).zip(s.par_chunks(w)).for_each(|(o, s)| {
        let mut sum = [0f64; C];
        for i in -(r as i64)..=r as i64 {
            let p = s[i.clamp(0, w as i64 - 1) as usize];
            for c in 0..C { sum[c] += p[c] as f64 }
        }
        for x in 0..w {
            o[x] = sum.map(|v| v as f32 * k);
            let (a, b) = (s[(x + r + 1).min(w - 1)], s[x.saturating_sub(r)]);
            for c in 0..C { sum[c] += a[c] as f64 - b[c] as f64 }
        }
    });
    o
}
/// Normalised Gaussian weights from -r to r.
pub fn kernel(sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil().max(1.0) as i64;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let t: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= t);
    k
}
/// Three box passes whose variances add up to sigma^2.
pub fn box_radii(sigma: f32) -> [usize; 3] {
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let r = ((ideal - 1.0) / 2.0) as usize;
    let var = |r: usize| ((2 * r + 1).pow(2) - 1) as f32 / 12.0;
    let up = ((sigma * sigma - 3.0 * var(r)) / (var(r + 1) - var(r))).round().clamp(0.0, 3.0) as usize;
    std::array::from_fn(|i| r + (up > i) as usize)
}
fn kernel_rows<const C: usize>(s: &[[f32; C]], w: usize, sigma: f32) -> Vec<[f32; C]> {
    let k = kernel(sigma);
    let r = (k.len() / 2) as i64;
    let mut o = vec![[0.0; C]; s.len()];
    o.par_chunks_mut(w).zip(s.par_chunks(w)).for_each(|(o, s)| {
        for x in 0..w as i64 {
            let mut a = [0.0; C];
            for (j, k) in k.iter().enumerate() {
                let p = &s[(x + j as i64 - r).clamp(0, w as i64 - 1) as usize];
                for c in 0..C { a[c] += p[c] * k }
            }
            o[x as usize] = a;
        }
    });
    o
}
fn gauss<const C: usize>(s: &[[f32; C]], w: usize, h: usize, sigma: f32) -> Vec<[f32; C]>
where
    [f32; C]: Default,
{
    if sigma < 0.05 || s.is_empty() {
        return s.to_vec();
    }
    let rows = |s: &[[f32; C]], w: usize| {
        if sigma < 6.0 {
            return kernel_rows(s, w, sigma);
        }
        let r = box_radii(sigma);
        box_rows(&box_rows(&box_rows(s, w, r[0]), w, r[1]), w, r[2])
    };
    let t = transpose(&rows(s, w), w, h);
    transpose(&rows(&t, h), h, w)
}
pub fn blur_plane(p: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let v: Vec<[f32; 1]> = p.iter().map(|v| [*v]).collect();
    gauss(&v, w, h, sigma).into_iter().map(|v| v[0]).collect()
}
pub fn gaussian(b: &Buf, sigma: f32) -> Buf {
    Buf { rect: b.rect, data: gauss(&b.data, b.w(), b.h(), sigma) }
}
fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
/// Combines straight colours of the source and a processed copy, keeping alpha.
fn mix(b: &Buf, o: &Buf, f: impl Fn([f32; 3], [f32; 3]) -> [f32; 3] + Sync) -> Buf {
    let w = b.w();
    b.map_color(|x, y, c| {
        let s = straight(o.data[y as usize * w + x as usize]);
        f(c, [s[0], s[1], s[2]])
    })
}
fn l4(p: [f32; 4]) -> f32 {
    lum([p[0], p[1], p[2]])
}
fn value_noise(x: f32, y: f32, seed: i32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (s(x - fx), s(y - fy));
    let n = |i: i32, j: i32| noise(fx as i32 + i + seed * 7919, fy as i32 + j - seed * 104_729);
    (n(0, 0) * (1.0 - tx) + n(1, 0) * tx) * (1.0 - ty) + (n(0, 1) * (1.0 - tx) + n(1, 1) * tx) * ty
}

impl Filter {
    /// How far the filter can push content past its original bounds.
    pub fn reach(self, p: &[f32]) -> i32 {
        use Filter::*;
        (match self {
            Gaussian => p[0] * 3.0, BoxBlur | Lens => p[0], Motion => p[1] / 2.0, TiltShift => p[0] * 3.0, Wave | Ripple => p[0], Chromatic => p[0].abs(),
            _ => 0.0,
        }) as i32 + 1
    }
    /// How far away a pixel can affect the result, or `None` if position within the whole image matters.
    pub fn sees(self, p: &[f32]) -> Option<i32> {
        use Filter::*;
        let blur = |sigma: f32| sigma * 3.0 + 4.0;
        Some(match self {
            Gaussian | HighPass => blur(p[0]), Unsharp | Clarity | Bloom => blur(p[1]), ShadowsHighlights => blur(p[2]),
            BoxBlur | Lens | Surface | Median | Dust | Oil => p[0] + 1.0, Motion => p[1] / 2.0 + 2.0, Emboss => p[1] / 2.0 + 2.0, Edges => 2.0, Solarize => 0.0,
            _ => return None,
        } as i32)
    }
    pub fn run(self, p: &[f32], s: &Buf) -> Buf {
        use Filter::*;
        let (w, h) = (s.w(), s.h());
        if w == 0 || h == 0 {
            return s.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let (cx, cy) = (wf / 2.0 - 0.5, hf / 2.0 - 0.5);
        let px = |x: i32, y: i32| s.data[y as usize * w + x as usize];
        let make = |f: &(dyn Fn(i32, i32) -> [f32; 4] + Sync)| Buf::generate(s.rect, f);
        // Averages n samples along a parametric path.
        let path = |n: i32, f: &dyn Fn(f32) -> (f32, f32)| {
            let mut a = [0.0; 4];
            for i in 0..n {
                let (x, y) = f(if n > 1 { i as f32 / (n - 1) as f32 - 0.5 } else { 0.0 });
                let v = s.sample(x, y);
                for c in 0..4 { a[c] += v[c] }
            }
            a.map(|v| v / n as f32)
        };
        match self {
            Gaussian => gaussian(s, p[0]),
            BoxBlur => {
                let t = transpose(&box_rows(&s.data, w, p[0] as usize), w, h);
                Buf { rect: s.rect, data: transpose(&box_rows(&t, h, p[0] as usize), h, w) }
            }
            Motion => {
                let (sn, c) = p[0].to_radians().sin_cos();
                make(&|x, y| path(p[1] as i32 + 1, &|t| (x as f32 + c * t * p[1], y as f32 - sn * t * p[1])))
            }
            Zoom | Spin => {
                let (ox, oy) = (p[1] / 100.0 * wf, p[2] / 100.0 * hf);
                make(&|x, y| {
                    let (dx, dy) = (x as f32 - ox, y as f32 - oy);
                    let len = dx.hypot(dy) * if self == Zoom { p[0] / 100.0 } else { p[0].to_radians() };
                    path((len as i32 + 1).min(96), &|t| {
                        if self == Zoom {
                            let k = 1.0 + (t - 0.5) * p[0] / 100.0;
                            (ox + dx * k, oy + dy * k)
                        } else {
                            let (sn, c) = (t * p[0].to_radians()).sin_cos();
                            (ox + dx * c - dy * sn, oy + dx * sn + dy * c)
                        }
                    })
                })
            }
            Lens => {
                // Disc kernel from per-row prefix sums; highlights are weighted up.
                let r = p[0] as i32;
                let boost = p[1] / 100.0 * 12.0;
                let mut pre = vec![[0f64; 5]; (w + 1) * h];
                pre.par_chunks_mut(w + 1).zip(s.data.par_chunks(w)).for_each(|(o, s)| {
                    for x in 0..w {
                        let k = 1.0 + boost * l4(s[x]).powi(6);
                        for c in 0..4 { o[x + 1][c] = o[x][c] + (s[x][c] * k) as f64 }
                        o[x + 1][4] = o[x][4] + k as f64;
                    }
                });
                let half: Vec<i32> = (-r..=r).map(|d| (((r as f32 + 0.5).powi(2) - (d * d) as f32).sqrt()) as i32).collect();
                make(&|x, y| {
                    let mut a = [0f64; 5];
                    for (j, hw) in half.iter().enumerate() {
                        let yy = (y + j as i32 - r).clamp(0, h as i32 - 1) as usize * (w + 1);
                        let (q, e) = (&pre[yy + (x - hw).max(0) as usize], &pre[yy + (x + hw + 1).min(w as i32) as usize]);
                        for c in 0..5 { a[c] += e[c] - q[c] }
                    }
                    std::array::from_fn(|c| (a[c] / a[4]) as f32)
                })
            }
            Surface => {
                let (r, t) = (p[0] as i32, p[1] / 255.0 * 2.5);
                make(&|x, y| {
                    let c = px(x, y);
                    let mut a = [0.0; 4];
                    let mut tw = 0.0;
                    for j in -r..=r {
                        for i in -r..=r {
                            let q = s.at(x + i, y + j);
                            let d = (q[0] - c[0]).abs().max((q[1] - c[1]).abs()).max((q[2] - c[2]).abs()).max((q[3] - c[3]).abs());
                            let k = (1.0 - d / t).max(0.0);
                            tw += k;
                            for m in 0..4 { a[m] += q[m] * k }
                        }
                    }
                    a.map(|v| v / tw)
                })
            }
            TiltShift => {
                let (half, full) = (gaussian(s, p[0] * 0.4), gaussian(s, p[0]));
                make(&|x, y| {
                    let d = ((y as f32 / hf - p[1] / 100.0).abs() - p[2] / 200.0).max(0.0) / (p[3] / 100.0);
                    let t = d.min(1.0) * 2.0;
                    let i = y as usize * w + x as usize;
                    if t < 1.0 { lerp4(s.data[i], half.data[i], t) } else { lerp4(half.data[i], full.data[i], t - 1.0) }
                })
            }
            Unsharp => mix(s, &gaussian(s, p[1]), |c, g| std::array::from_fn(|i| {
                let d = c[i] - g[i];
                if d.abs() * 255.0 < p[2] { c[i] } else { c[i] + d * p[0] / 100.0 }
            })),
            HighPass => mix(s, &gaussian(s, p[0]), |c, g| std::array::from_fn(|i| c[i] - g[i] + 0.5)),
            Clarity => mix(s, &gaussian(s, p[1]), |c, g| {
                let l = lum(c);
                let d = (l - lum(g)) * p[0] / 100.0 * (1.0 - (2.0 * l - 1.0).powi(2));
                c.map(|v| v + d)
            }),
            AddNoise => s.map_color(|x, y, c| {
                let n = |k: i32| {
                    let u = noise(x + k * 7001, y + 331);
                    if p[2] > 0.5 {
                        let v = noise(x + 977, y + k * 5003 + 17);
                        (-2.0 * (1.0 - u).ln()).sqrt() * (v * std::f32::consts::TAU).cos() * 0.5
                    } else { u * 2.0 - 1.0 }
                };
                let m = n(0);
                std::array::from_fn(|i| c[i] + p[0] / 100.0 * if p[1] > 0.5 { m } else { n(i as i32 + 1) })
            }),
            Median | Dust => {
                let r = p[0] as i32;
                let src = s.to_px();
                let at = |x: i32, y: i32| src[(y.clamp(0, h as i32 - 1) * w as i32 + x.clamp(0, w as i32 - 1)) as usize];
                let mut out = vec![[0f32; 4]; src.len()];
                out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                    let y = y as i32;
                    let mut hist = [[0u16; 256]; 4];
                    let half = ((2 * r + 1) * (2 * r + 1) / 2) as u16;
                    for j in -r..=r { for i in -r..=r { let q = at(i, y + j); for c in 0..4 { hist[c][q[c] as usize] += 1 } } }
                    for (x, o) in row.iter_mut().enumerate() {
                        let x = x as i32;
                        let mut m = [0u8; 4];
                        for c in 0..4 {
                            let mut n = 0;
                            m[c] = hist[c].iter().position(|v| { n += v; n > half }).unwrap_or(0) as u8;
                        }
                        let q = at(x, y);
                        if self == Dust && (0..4).all(|c| (q[c] as f32 - m[c] as f32).abs() <= p[1]) { m = q }
                        *o = premul(m);
                        for j in -r..=r {
                            let (a, b) = (at(x - r, y + j), at(x + r + 1, y + j));
                            for c in 0..4 { hist[c][a[c] as usize] -= 1; hist[c][b[c] as usize] += 1 }
                        }
                    }
                });
                Buf { rect: s.rect, data: out }
            }
            Twirl | Bulge => {
                let r = wf.min(hf) / 2.0 * p[1] / 100.0;
                make(&|x, y| {
                    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                    let d = dx.hypot(dy) / r;
                    if d >= 1.0 { return px(x, y) }
                    if self == Twirl {
                        let (sn, c) = (-p[0].to_radians() * (1.0 - d).powi(2)).sin_cos();
                        s.sample(cx + dx * c - dy * sn, cy + dx * sn + dy * c)
                    } else {
                        let k = d.max(1e-4).powf(p[0] / 100.0 * if p[0] > 0.0 { 1.0 } else { 0.7 });
                        s.sample(cx + dx * k, cy + dy * k)
                    }
                })
            }
            Wave => make(&|x, y| {
                let k = std::f32::consts::TAU / p[1];
                let ph = p[2].to_radians();
                let dx = if p[3] > 0.5 { (y as f32 * k + ph).sin() * p[0] } else { 0.0 };
                let dy = if p[4] > 0.5 { (x as f32 * k + ph).sin() * p[0] } else { 0.0 };
                s.sample(x as f32 + dx, y as f32 + dy)
            }),
            Ripple => make(&|x, y| {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let d = dx.hypot(dy).max(1e-3);
                let o = (d / p[1] * std::f32::consts::TAU).sin() * p[0] / d;
                s.sample(x as f32 + dx * o, y as f32 + dy * o)
            }),
            LensDistort => make(&|x, y| {
                let (dx, dy) = ((x as f32 - cx) * 100.0 / p[1], (y as f32 - cy) * 100.0 / p[1]);
                let k = 1.0 + p[0] / 200.0 * (dx * dx + dy * dy) / (cx * cx + cy * cy).max(1.0);
                let (u, v) = (cx + dx * k, cy + dy * k);
                if u < -0.5 || v < -0.5 || u > wf - 0.5 || v > hf - 0.5 { [0.0; 4] } else { s.sample(u, v) }
            }),
            Polar => make(&|x, y| {
                if p[0] < 0.5 {
                    let (dx, dy) = ((x as f32 - cx) / (wf / 2.0), (y as f32 - cy) / (hf / 2.0));
                    let t = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
                    s.sample(t * wf, dx.hypot(dy) * hf)
                } else {
                    let t = x as f32 / wf * std::f32::consts::TAU;
                    let r = y as f32 / hf;
                    s.sample(cx + t.sin() * r * wf / 2.0, cy - t.cos() * r * hf / 2.0)
                }
            }),
            Mosaic => {
                let n = p[0] as i32;
                let cw = (w as i32 + n - 1) / n;
                let cells: Vec<[f32; 4]> = (0..cw * ((h as i32 + n - 1) / n)).into_par_iter().map(|i| {
                    let (x0, y0) = (i % cw * n, i / cw * n);
                    let mut a = [0.0; 4];
                    let mut k = 0.0;
                    for y in y0..(y0 + n).min(h as i32) { for x in x0..(x0 + n).min(w as i32) { let q = px(x, y); for c in 0..4 { a[c] += q[c] } k += 1.0 } }
                    a.map(|v| v / k)
                }).collect();
                make(&|x, y| cells[(y / n * cw + x / n) as usize])
            }
            Crystallize => {
                let n = p[0];
                make(&|x, y| {
                    let (gx, gy) = ((x as f32 / n) as i32, (y as f32 / n) as i32);
                    let mut best = (f32::MAX, 0.0, 0.0);
                    for j in gy - 1..=gy + 1 { for i in gx - 1..=gx + 1 {
                        let (qx, qy) = ((i as f32 + noise(i, j)) * n, (j as f32 + noise(j + 999, i)) * n);
                        let d = (qx - x as f32).powi(2) + (qy - y as f32).powi(2);
                        if d < best.0 { best = (d, qx, qy) }
                    } }
                    s.at(best.1 as i32, best.2 as i32)
                })
            }
            Halftone => {
                let b = gaussian(s, p[0] / 3.0);
                s.map_color(|x, y, _| {
                    let q = straight(b.data[y as usize * w + x as usize]);
                    let dot = |v: f32, ang: f32| {
                        let (sn, c) = ang.to_radians().sin_cos();
                        let (u, t) = ((x as f32 * c + y as f32 * sn) / p[0], (-(x as f32) * sn + y as f32 * c) / p[0]);
                        let d = (u - u.round()).hypot(t - t.round());
                        let r = ((1.0 - v) / std::f32::consts::PI).sqrt() * 1.25;
                        ((d - r) * p[0] + 0.5).clamp(0.0, 1.0)
                    };
                    if p[2] > 0.5 { [dot(q[0], p[1] - 30.0), dot(q[1], p[1]), dot(q[2], p[1] + 30.0)] } else { [dot(lum([q[0], q[1], q[2]]), p[1]); 3] }
                })
            }
            Emboss => {
                let (sn, c) = p[0].to_radians().sin_cos();
                let (dx, dy) = (c * p[1] / 2.0, -sn * p[1] / 2.0);
                s.map_color(|x, y, _| {
                    let (x, y) = (x as f32, y as f32);
                    [0.5 + (l4(s.sample(x - dx, y - dy)) - l4(s.sample(x + dx, y + dy))) * p[2] / 100.0; 3]
                })
            }
            Edges => s.map_color(|x, y, _| std::array::from_fn(|c| {
                let g = |i: i32, j: i32| s.at(x + i, y + j)[c];
                let gx = g(1, -1) + 2.0 * g(1, 0) + g(1, 1) - g(-1, -1) - 2.0 * g(-1, 0) - g(-1, 1);
                let gy = g(-1, 1) + 2.0 * g(0, 1) + g(1, 1) - g(-1, -1) - 2.0 * g(0, -1) - g(1, -1);
                let v = (gx.hypot(gy) * p[0] / 2.0).min(1.0);
                if p[1] > 0.5 { 1.0 - v } else { v }
            })),
            Oil => {
                let (r, n) = (p[0] as i32, p[1] as usize);
                make(&|x, y| {
                    let mut bins = [[0f32; 5]; 41];
                    for j in -r..=r { for i in -r..=r {
                        if i * i + j * j > r * r { continue }
                        let q = s.at(x + i, y + j);
                        let b = &mut bins[(l4(q) * n as f32) as usize % 41];
                        for c in 0..4 { b[c] += q[c] }
                        b[4] += 1.0;
                    } }
                    let b = bins.iter().max_by(|a, b| a[4].total_cmp(&b[4])).unwrap_or(&bins[0]);
                    std::array::from_fn(|c| b[c] / b[4].max(1.0))
                })
            }
            Solarize => s.map_color(|_, _, c| c.map(|v| if v * 255.0 > p[0] { 1.0 - v } else { v })),
            ShadowsHighlights => mix(s, &gaussian(s, p[2]), |c, g| {
                let l = lum(g);
                let sh = (1.0 - l * 2.0).max(0.0) * p[0] / 100.0;
                let hi = (l * 2.0 - 1.0).max(0.0) * p[1] / 100.0;
                c.map(|v| v.max(0.0).powf(1.0 / (1.0 + sh * 1.5)) * (1.0 - hi * 0.5))
            }),
            Bloom => {
                let t = p[0] / 255.0;
                let hot = s.map_color(|_, _, c| { let k = ((lum(c) - t) / (1.0 - t).max(0.01)).clamp(0.0, 1.0); c.map(|v| v * k) });
                mix(s, &gaussian(&hot, p[1]), |c, g| std::array::from_fn(|i| { let v = (g[i] * p[2] / 100.0).min(1.0); c[i] + v - c[i] * v }))
            }
            Vignette => s.map_color(|x, y, c| {
                let d = ((x as f32 - cx) / wf).hypot((y as f32 - cy) / hf) * std::f32::consts::SQRT_2;
                let t = ((d - p[1] / 100.0) / (p[2] / 100.0) + 0.5).clamp(0.0, 1.0);
                let k = t * t * (3.0 - 2.0 * t) * p[0] / 100.0;
                c.map(|v| if k < 0.0 { v * (1.0 + k) } else { v + (1.0 - v) * k })
            }),
            Chromatic => make(&|x, y| {
                let k = p[0] / (wf.hypot(hf) / 2.0);
                let (dx, dy) = ((x as f32 - cx) * k, (y as f32 - cy) * k);
                let (r, g, b) = (s.sample(x as f32 + dx, y as f32 + dy), px(x, y), s.sample(x as f32 - dx, y as f32 - dy));
                [r[0].min(g[3]), g[1], b[2].min(g[3]), g[3]]
            }),
            Grain => s.map_color(|x, y, c| {
                let n = value_noise(x as f32 / p[1], y as f32 / p[1], 3) + noise(x, y) * 0.5 - 0.75;
                let l = lum(c);
                c.map(|v| v + n * p[0] / 100.0 * 0.6 * (1.0 - (2.0 * l - 1.0).abs() * 0.6))
            }),
            Clouds => make(&|x, y| {
                let (mut v, mut a, mut k) = (0.0, 0.5, 1.0 / p[0]);
                for o in 0..7 {
                    v += value_noise((x + s.rect.x0) as f32 * k, (y + s.rect.y0) as f32 * k, p[1] as i32 + o * 31) * a;
                    a *= 0.5;
                    k *= 2.0;
                }
                let t = ((v - 0.25) * 2.0).clamp(0.0, 1.0);
                [p[2] + (p[5] - p[2]) * t, p[3] + (p[6] - p[3]) * t, p[4] + (p[7] - p[4]) * t, 1.0]
            }),
        }
    }
}

/// Runs a filter on the graphics card when possible.
pub fn apply_filter(src: &Pixels, ox: i32, oy: i32, canvas: IRect, sel: Option<&Mask>, lock_alpha: bool, f: Filter, p: &[f32]) -> Pixels {
    apply_with(src, ox, oy, canvas, f.reach(p), f == Filter::Clouds, sel, lock_alpha, f.sees(p), STRIP, |r| super::gpu::filter(f, p, src, r), |b| f.run(p, b))
}
pub fn apply_adjust(src: &Pixels, ox: i32, oy: i32, canvas: IRect, sel: Option<&Mask>, lock_alpha: bool, c: &super::adjust::Compiled) -> Pixels {
    apply_with(src, ox, oy, canvas, 0, false, sel, lock_alpha, Some(0), STRIP, |r| super::gpu::adjust(c, src, r), |b| b.map_color(|_, _, v| c.apply(v)))
}
/// Applies `f` to a layer's pixels within the canvas, honouring selection and offset.
pub fn apply(src: &Pixels, ox: i32, oy: i32, canvas: IRect, reach: i32, fills: bool, sel: Option<&Mask>, lock_alpha: bool, f: impl Fn(&Buf) -> Buf) -> Pixels {
    apply_with(src, ox, oy, canvas, reach, fills, sel, lock_alpha, None, usize::MAX, |_| None, f)
}
/// `apply_filter` on the CPU in strips of about `strip` pixels.
pub fn apply_in_strips(src: &Pixels, canvas: IRect, sel: Option<&Mask>, f: Filter, p: &[f32], strip: usize) -> Pixels {
    apply_with(src, 0, 0, canvas, f.reach(p), false, sel, false, f.sees(p), strip, |_| None, |b| f.run(p, b))
}
/// Working buffers take 16 bytes a pixel, so 32-bit programs process large images in strips of this many pixels.
const STRIP: usize = if crate::platform::NARROW { 3_000_000 } else { usize::MAX };

fn apply_with(src: &Pixels, ox: i32, oy: i32, canvas: IRect, reach: i32, fills: bool, sel: Option<&Mask>, lock_alpha: bool, sees: Option<i32>, strip: usize, fast: impl Fn(IRect) -> Option<Vec<[u8; 4]>>, f: impl Fn(&Buf) -> Buf) -> Pixels {
    let mut r = if fills { canvas } else { src.content_bounds().shift(ox, oy).grow(reach).intersect(&canvas) };
    if let (Some(m), true) = (sel, fills) {
        r = r.intersect(&m.bounds());
    }
    if r.is_empty() {
        return src.clone();
    }
    let lr = r.shift(-ox, -oy);
    let quick = fast(lr);
    if let (Some(v), None, false) = (&quick, sel, lock_alpha) {
        let mut out = src.clone();
        out.write(lr, v);
        out.trim();
        return out;
    }
    let w = lr.w() as usize;
    let sees = if quick.is_some() { Some(0) } else { sees };
    let rows = match sees {
        Some(m) if lr.len() > strip => ((strip / w) as i32 - 2 * m).max(64),
        _ => {
            if lr.len() > strip && !has_room(lr.len()) {
                OUT_OF_MEMORY.store(true, std::sync::atomic::Ordering::Relaxed);
                return src.clone();
            }
            lr.h()
        }
    };
    let mut out = src.clone();
    for y0 in (lr.y0..lr.y1).step_by(rows as usize) {
        let part = IRect::new(lr.x0, y0, lr.x1, (y0 + rows).min(lr.y1));
        let around = if rows == lr.h() { part } else { part.grow(sees.unwrap_or(0)).intersect(&lr) };
        let mut before = Buf::from_map(src, around);
        let mut after = match &quick {
            Some(v) => { let at = (y0 - lr.y0) as usize * w; Buf { rect: part, data: v[at..at + part.len()].par_iter().map(|p| premul(*p)).collect() } }
            None => f(&before),
        };
        if around != part {
            let skip = (y0 - around.y0) as usize * w;
            for b in [&mut before, &mut after] {
                b.data.copy_within(skip..skip + part.len(), 0);
                b.data.truncate(part.len());
                b.rect = part;
            }
        }
        after.data.par_iter_mut().zip(&before.data).enumerate().for_each(|(i, (a, b))| {
            if lock_alpha {
                let s = straight(*a);
                *a = [s[0] * b[3], s[1] * b[3], s[2] * b[3], b[3]];
            }
            if let Some(m) = sel {
                *a = lerp4(*b, *a, m.get(part.x0 + ox + (i % w) as i32, part.y0 + oy + (i / w) as i32) as f32 / 255.0);
            }
        });
        out.write(part, &after.to_px());
    }
    out.trim();
    out
}
/// Set when a filter was skipped because its buffers did not fit; the interface reports and clears it.
pub static OUT_OF_MEMORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether a whole-image filter has room for its buffers. Finding out the hard way would end the program.
fn has_room(pixels: usize) -> bool {
    let held: Vec<_> = (0..4).map_while(|_| { let mut v: Vec<[f32; 4]> = vec![]; v.try_reserve_exact(pixels).ok().map(|_| v) }).collect();
    held.len() == 4
}
