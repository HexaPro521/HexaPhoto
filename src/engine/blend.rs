//! Separable and non-separable blend modes on straight-alpha colour.
use serde::{Deserialize, Serialize};

macro_rules! modes { ($($v:ident $n:literal $k:literal),* $(,)?) => {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
    pub enum BlendMode { #[default] $($v),* }
    impl BlendMode {
        pub const ALL: &'static [BlendMode] = &[$(BlendMode::$v),*];
        pub fn name(self) -> &'static str { match self { $(BlendMode::$v => $n),* } }
        /// Four-byte key used by PSD files.
        pub fn psd_key(self) -> &'static [u8; 4] { match self { $(BlendMode::$v => $k),* } }
        pub fn from_psd(k: &[u8]) -> Option<Self> { Self::ALL.iter().copied().find(|m| m.psd_key() == k) }
    }
}}
modes! {
    Normal "Normal" b"norm", PassThrough "Pass Through" b"pass", Dissolve "Dissolve" b"diss",
    Darken "Darken" b"dark", Multiply "Multiply" b"mul ", ColorBurn "Color Burn" b"idiv", LinearBurn "Linear Burn" b"lbrn", DarkerColor "Darker Color" b"dkCl",
    Lighten "Lighten" b"lite", Screen "Screen" b"scrn", ColorDodge "Color Dodge" b"div ", LinearDodge "Linear Dodge (Add)" b"lddg", LighterColor "Lighter Color" b"lgCl",
    Overlay "Overlay" b"over", SoftLight "Soft Light" b"sLit", HardLight "Hard Light" b"hLit", VividLight "Vivid Light" b"vLit", LinearLight "Linear Light" b"lLit", PinLight "Pin Light" b"pLit", HardMix "Hard Mix" b"hMix",
    Difference "Difference" b"diff", Exclusion "Exclusion" b"smud", Subtract "Subtract" b"fsub", Divide "Divide" b"fdiv",
    Hue "Hue" b"hue ", Saturation "Saturation" b"sat ", Color "Color" b"colr", Luminosity "Luminosity" b"lum ",
}

pub fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
pub fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let mut c = c.map(|v| v + d);
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 && l > n {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 && x > l {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    c
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let n = c[0].min(c[1]).min(c[2]);
    let r = sat(c);
    if r <= 0.0 { [0.0; 3] } else { c.map(|v| (v - n) * s / r) }
}

#[inline]
fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) }
}
#[inline]
fn dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) }
}
#[inline]
fn hard(b: f32, s: f32) -> f32 {
    if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
}

/// `b` = backdrop, `s` = source.
#[inline]
pub fn blend(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    use BlendMode::*;
    let f = |g: fn(f32, f32) -> f32| [g(b[0], s[0]), g(b[1], s[1]), g(b[2], s[2])];
    match mode {
        Normal | PassThrough | Dissolve => s,
        Darken => f(|b, s| b.min(s)),
        Multiply => f(|b, s| b * s),
        ColorBurn => f(burn),
        LinearBurn => f(|b, s| (b + s - 1.0).max(0.0)),
        DarkerColor => if lum(s) < lum(b) { s } else { b },
        Lighten => f(|b, s| b.max(s)),
        Screen => f(|b, s| b + s - b * s),
        ColorDodge => f(dodge),
        LinearDodge => f(|b, s| (b + s).min(1.0)),
        LighterColor => if lum(s) > lum(b) { s } else { b },
        Overlay => f(|b, s| hard(s, b)),
        SoftLight => f(|b, s| {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }),
        HardLight => f(hard),
        VividLight => f(|b, s| if s <= 0.5 { burn(b, 2.0 * s) } else { dodge(b, 2.0 * s - 1.0) }),
        LinearLight => f(|b, s| (b + 2.0 * s - 1.0).clamp(0.0, 1.0)),
        PinLight => f(|b, s| if s <= 0.5 { b.min(2.0 * s) } else { b.max(2.0 * s - 1.0) }),
        HardMix => f(|b, s| if b + s >= 0.99999 { 1.0 } else { 0.0 }),
        Difference => f(|b, s| (b - s).abs()),
        Exclusion => f(|b, s| b + s - 2.0 * b * s),
        Subtract => f(|b, s| (b - s).max(0.0)),
        Divide => f(|b, s| if s <= 0.0 { if b > 0.0 { 1.0 } else { 0.0 } } else { (b / s).min(1.0) }),
        Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Color => set_lum(s, lum(b)),
        Luminosity => set_lum(b, lum(s)),
    }
}

/// Composites straight colour `s` with alpha `a` onto a premultiplied accumulator.
#[inline]
pub fn over(acc: &mut [f32; 4], s: [f32; 3], a: f32, mode: BlendMode) {
    if a <= 0.0 {
        return;
    }
    let ab = acc[3];
    let c = if mode == BlendMode::Normal || ab <= 0.0 {
        s
    } else {
        let m = blend(mode, [acc[0] / ab, acc[1] / ab, acc[2] / ab], s);
        std::array::from_fn(|i| (1.0 - ab) * s[i] + ab * m[i])
    };
    for i in 0..3 {
        acc[i] = acc[i] * (1.0 - a) + c[i] * a;
    }
    acc[3] = ab + a - ab * a;
}

pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let d = mx - c[0].min(c[1]).min(c[2]);
    let h = if d <= 1e-6 {
        0.0
    } else if mx == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if mx == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h / 6.0, if mx <= 0.0 { 0.0 } else { d / mx }, mx]
}
pub fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    let s = if d <= 1e-6 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6) };
    [rgb_to_hsv(c)[0], s.min(1.0), l]
}
pub fn hsl_to_rgb(h: [f32; 3]) -> [f32; 3] {
    let k = |n: f32| (n + h[0].rem_euclid(1.0) * 12.0) % 12.0;
    let a = h[1] * h[2].min(1.0 - h[2]);
    let f = |n: f32| h[2] - a * (k(n) - 3.0).min(9.0 - k(n)).clamp(-1.0, 1.0);
    [f(0.0), f(8.0), f(4.0)]
}
