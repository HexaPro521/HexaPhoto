//! Colour adjustments, used both destructively and as adjustment layers.
use super::blend::*;
use super::params::{self, Gradient, Param, b, c, f, i};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AdjKind {
    BrightnessContrast, Levels, Curves, Exposure, Vibrance, HueSaturation, ColorBalance, BlackWhite,
    PhotoFilter, ChannelMixer, Invert, Posterize, Threshold, GradientMap,
}
use AdjKind::*;

const LEVELS: [Param; 20] = {
    let l = [f("Input black", 0.0, 254.0, 0.0), f("Gamma", 0.1, 9.99, 1.0), f("Input white", 1.0, 255.0, 255.0), f("Output black", 0.0, 255.0, 0.0), f("Output white", 0.0, 255.0, 255.0)];
    [l[0], l[1], l[2], l[3], l[4], l[0], l[1], l[2], l[3], l[4], l[0], l[1], l[2], l[3], l[4], l[0], l[1], l[2], l[3], l[4]]
};
impl AdjKind {
    pub const ALL: [AdjKind; 14] = [
        BrightnessContrast, Levels, Curves, Exposure, Vibrance, HueSaturation, ColorBalance, BlackWhite, PhotoFilter, ChannelMixer, Invert, Posterize, Threshold, GradientMap,
    ];
    pub fn name(self) -> &'static str {
        match self {
            BrightnessContrast => "Brightness/Contrast", Levels => "Levels", Curves => "Curves", Exposure => "Exposure", Vibrance => "Vibrance",
            HueSaturation => "Hue/Saturation", ColorBalance => "Color Balance", BlackWhite => "Black & White", PhotoFilter => "Photo Filter",
            ChannelMixer => "Channel Mixer", Invert => "Invert", Posterize => "Posterize", Threshold => "Threshold", GradientMap => "Gradient Map",
        }
    }
    pub fn params(self) -> &'static [Param] {
        match self {
            BrightnessContrast => const { &[f("Brightness", -150.0, 150.0, 0.0), f("Contrast", -100.0, 100.0, 0.0)] },
            Levels => &LEVELS,
            Exposure => const { &[f("Exposure", -8.0, 8.0, 0.0), f("Offset", -0.5, 0.5, 0.0), f("Gamma", 0.1, 5.0, 1.0)] },
            Vibrance => const { &[f("Vibrance", -100.0, 100.0, 0.0), f("Saturation", -100.0, 100.0, 0.0)] },
            HueSaturation => const { &[f("Hue", -180.0, 180.0, 0.0), f("Saturation", -100.0, 100.0, 0.0), f("Lightness", -100.0, 100.0, 0.0), b("Colorize", false)] },
            ColorBalance => const { &[
                f("Shadows: cyan / red", -100.0, 100.0, 0.0), f("Shadows: magenta / green", -100.0, 100.0, 0.0), f("Shadows: yellow / blue", -100.0, 100.0, 0.0),
                f("Midtones: cyan / red", -100.0, 100.0, 0.0), f("Midtones: magenta / green", -100.0, 100.0, 0.0), f("Midtones: yellow / blue", -100.0, 100.0, 0.0),
                f("Highlights: cyan / red", -100.0, 100.0, 0.0), f("Highlights: magenta / green", -100.0, 100.0, 0.0), f("Highlights: yellow / blue", -100.0, 100.0, 0.0),
                b("Preserve luminosity", true),
            ] },
            BlackWhite => const { &[f("Reds", -200.0, 300.0, 40.0), f("Yellows", -200.0, 300.0, 60.0), f("Greens", -200.0, 300.0, 40.0), f("Cyans", -200.0, 300.0, 60.0), f("Blues", -200.0, 300.0, 20.0), f("Magentas", -200.0, 300.0, 80.0)] },
            PhotoFilter => const { &[c("Color", [0.93, 0.54, 0.0]), f("Density", 0.0, 100.0, 25.0), b("Preserve luminosity", true)] },
            ChannelMixer => const { &[
                f("Red from R", -200.0, 200.0, 100.0), f("Red from G", -200.0, 200.0, 0.0), f("Red from B", -200.0, 200.0, 0.0),
                f("Green from R", -200.0, 200.0, 0.0), f("Green from G", -200.0, 200.0, 100.0), f("Green from B", -200.0, 200.0, 0.0),
                f("Blue from R", -200.0, 200.0, 0.0), f("Blue from G", -200.0, 200.0, 0.0), f("Blue from B", -200.0, 200.0, 100.0),
                b("Monochrome (use red row)", false),
            ] },
            Posterize => const { &[i("Levels", 2.0, 64.0, 4.0)] },
            Threshold => const { &[i("Level", 1.0, 255.0, 128.0)] },
            Curves | Invert | GradientMap => const { &[] },
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Adjustment {
    pub kind: AdjKind,
    pub p: Vec<f32>,
    /// RGB master, then R, G, B.
    pub curves: [Vec<[f32; 2]>; 4],
    pub grad: Gradient,
}
impl Adjustment {
    pub fn new(kind: AdjKind) -> Self {
        Self { kind, p: params::defaults(kind.params()), curves: std::array::from_fn(|_| vec![[0.0, 0.0], [1.0, 1.0]]), grad: Gradient::default() }
    }
}

/// Monotone cubic interpolation through sorted control points.
pub fn curve_eval(pts: &[[f32; 2]], x: f32) -> f32 {
    let n = pts.len();
    if n == 0 {
        return x;
    }
    if x <= pts[0][0] || n == 1 {
        return pts[0][1];
    }
    if x >= pts[n - 1][0] {
        return pts[n - 1][1];
    }
    let k = pts.windows(2).position(|w| x <= w[1][0]).unwrap_or(n - 2);
    let slope = |i: usize| (pts[i + 1][1] - pts[i][1]) / (pts[i + 1][0] - pts[i][0]).max(1e-5);
    let tan = |i: usize| {
        if i == 0 {
            return slope(0);
        }
        if i == n - 1 {
            return slope(n - 2);
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let h = (pts[k + 1][0] - pts[k][0]).max(1e-5);
    let t = (x - pts[k][0]) / h;
    let (t2, t3) = (t * t, t * t * t);
    ((2.0 * t3 - 3.0 * t2 + 1.0) * pts[k][1] + (t3 - 2.0 * t2 + t) * h * tan(k) + (-2.0 * t3 + 3.0 * t2) * pts[k + 1][1] + (t3 - t2) * h * tan(k + 1)).clamp(0.0, 1.0)
}

const N: usize = 1020; // multiple of 255, so 8-bit inputs hit entries exactly
/// Adjustment prepared for per-pixel evaluation.
pub enum Compiled {
    Lut(Box<[Vec<f32>; 3]>),
    Map(Vec<[f32; 3]>),
    Func(AdjKind, Vec<f32>),
}
impl Compiled {
    pub fn new(a: &Adjustment) -> Self {
        let mut p = a.p.clone();
        params::sanitize(a.kind.params(), &mut p);
        let lut = |g: &dyn Fn(usize, f32) -> f32| Compiled::Lut(Box::new(std::array::from_fn(|ch| (0..=N).map(|i| g(ch, i as f32 / N as f32).clamp(0.0, 1.0)).collect())));
        match a.kind {
            BrightnessContrast => {
                let c = p[1] / 100.0;
                let k = if c >= 0.0 { 1.0 / (1.0 - c * 0.98) } else { 1.0 + c };
                lut(&|_, v| (v + p[0] / 255.0 - 0.5) * k + 0.5)
            }
            Levels => {
                let one = |q: &[f32], v: f32| {
                    let t = ((v * 255.0 - q[0]) / (q[2] - q[0]).max(1.0)).clamp(0.0, 1.0).powf(1.0 / q[1]);
                    (q[3] + (q[4] - q[3]) * t) / 255.0
                };
                lut(&|ch, v| one(&p[0..5], one(&p[5 + ch * 5..10 + ch * 5], v)))
            }
            Curves => lut(&|ch, v| curve_eval(&a.curves[0], curve_eval(&a.curves[ch + 1], v))),
            Exposure => lut(&|_, v| {
                let l = v.powf(2.2) * 2f32.powf(p[0]) + p[1];
                l.max(0.0).powf(1.0 / 2.2 / p[2])
            }),
            Invert => lut(&|_, v| 1.0 - v),
            Posterize => lut(&|_, v| (v * p[0]).floor().min(p[0] - 1.0) / (p[0] - 1.0)),
            GradientMap => Compiled::Map((0..=N).map(|i| { let g = a.grad.sample(i as f32 / N as f32); [g[0], g[1], g[2]] }).collect()),
            k => Compiled::Func(k, p),
        }
    }
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let idx = |v: f32| (v.clamp(0.0, 1.0) * N as f32 + 0.5) as usize;
        match self {
            Compiled::Lut(l) => [l[0][idx(c[0])], l[1][idx(c[1])], l[2][idx(c[2])]],
            Compiled::Map(m) => m[idx(lum(c))],
            Compiled::Func(k, p) => func(*k, p, c).map(|v| v.clamp(0.0, 1.0)),
        }
    }
}
fn func(k: AdjKind, p: &[f32], c: [f32; 3]) -> [f32; 3] {
    match k {
        Vibrance => {
            let s = c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
            let k = (1.0 + p[0] / 100.0 * (1.0 - s)) * (1.0 + p[1] / 100.0);
            let l = lum(c);
            c.map(|v| l + (v - l) * k)
        }
        HueSaturation => {
            let mut h = rgb_to_hsl(c);
            if p[3] > 0.5 {
                h = [p[0] / 360.0, (0.5 + p[1] / 200.0).clamp(0.0, 1.0), lum(c)];
            } else {
                h[0] += p[0] / 360.0;
                h[1] = (h[1] * if p[1] > 0.0 { 1.0 / (1.0 - p[1] / 100.0 * 0.99) } else { 1.0 + p[1] / 100.0 }).min(1.0);
            }
            let l = p[2] / 100.0;
            hsl_to_rgb(h).map(|v| if l >= 0.0 { v + (1.0 - v) * l } else { v * (1.0 + l) })
        }
        ColorBalance => {
            let l = lum(c);
            let sh = (1.0 - l * 2.0).clamp(0.0, 1.0);
            let hi = (l * 2.0 - 1.0).clamp(0.0, 1.0);
            let mid = 1.0 - sh - hi;
            let o: [f32; 3] = std::array::from_fn(|i| (c[i] + (p[i] * sh + p[3 + i] * mid + p[6 + i] * hi) / 100.0 * 0.4).clamp(0.0, 1.0));
            if p[9] > 0.5 { set_lum(o, l) } else { o }
        }
        BlackWhite => {
            // Split colour into grey + secondary + primary components.
            let mn = c[0].min(c[1]).min(c[2]);
            let mx = c[0].max(c[1]).max(c[2]);
            let md = c[0] + c[1] + c[2] - mn - mx;
            let pri = if mx == c[0] { p[0] } else if mx == c[1] { p[2] } else { p[4] };
            let sec = if mn == c[2] { p[1] } else if mn == c[0] { p[3] } else { p[5] };
            [mn + (md - mn) * sec / 100.0 + (mx - md) * pri / 100.0; 3]
        }
        PhotoFilter => {
            let d = p[3] / 100.0;
            let o: [f32; 3] = std::array::from_fn(|i| c[i] * (1.0 - d) + c[i] * p[i] * d);
            if p[4] > 0.5 { set_lum(o, lum(c)) } else { o }
        }
        ChannelMixer => {
            let row = |r: usize| (c[0] * p[r * 3] + c[1] * p[r * 3 + 1] + c[2] * p[r * 3 + 2]) / 100.0;
            if p[9] > 0.5 { [row(0); 3] } else { [row(0), row(1), row(2)] }
        }
        Threshold => [if lum(c) * 255.0 + 0.5 >= p[0] { 1.0 } else { 0.0 }; 3],
        _ => c,
    }
}

/// Builds a Levels adjustment from a histogram (per-channel or combined).
pub fn auto_levels(hist: &[[u32; 256]; 3], per_channel: bool) -> Adjustment {
    let mut a = Adjustment::new(Levels);
    let range = |h: &dyn Fn(usize) -> u64| {
        let total: u64 = (0..256).map(h).sum();
        let cut = total / 1000;
        let end = |it: &mut dyn Iterator<Item = usize>| {
            let mut s = 0;
            for i in it {
                s += h(i);
                if s > cut {
                    return i;
                }
            }
            0
        };
        (end(&mut (0..256)), end(&mut (0..256).rev()))
    };
    if per_channel {
        for ch in 0..3 {
            let (lo, hi) = range(&|i| hist[ch][i] as u64);
            if hi > lo {
                a.p[5 + ch * 5] = lo as f32;
                a.p[7 + ch * 5] = hi as f32;
            }
        }
    } else {
        let (lo, hi) = range(&|i| hist.iter().map(|h| h[i] as u64).sum());
        if hi > lo {
            a.p[0] = lo as f32;
            a.p[2] = hi as f32;
        }
    }
    a
}
