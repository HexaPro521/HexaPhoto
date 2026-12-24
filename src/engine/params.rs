//! Declarative parameter descriptions; dialogs are generated from these tables.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Float,
    Int,
    Bool,
    /// Uses three consecutive slots.
    Color([f32; 3]),
    Choice(&'static [&'static str]),
}
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}
pub const fn f(name: &'static str, min: f32, max: f32, default: f32) -> Param {
    Param { name, kind: Kind::Float, min, max, default }
}
pub const fn i(name: &'static str, min: f32, max: f32, default: f32) -> Param {
    Param { name, kind: Kind::Int, min, max, default }
}
pub const fn b(name: &'static str, on: bool) -> Param {
    Param { name, kind: Kind::Bool, min: 0.0, max: 1.0, default: if on { 1.0 } else { 0.0 } }
}
pub const fn c(name: &'static str, rgb: [f32; 3]) -> Param {
    Param { name, kind: Kind::Color(rgb), min: 0.0, max: 1.0, default: 0.0 }
}
pub const fn e(name: &'static str, items: &'static [&'static str], default: usize) -> Param {
    Param { name, kind: Kind::Choice(items), min: 0.0, max: items.len() as f32 - 1.0, default: default as f32 }
}
impl Param {
    pub fn slots(&self) -> usize {
        if matches!(self.kind, Kind::Color(_)) { 3 } else { 1 }
    }
}
pub fn defaults(ps: &[Param]) -> Vec<f32> {
    ps.iter().flat_map(|p| if let Kind::Color(c) = p.kind { c.to_vec() } else { vec![p.default] }).collect()
}
/// Repairs a parameter vector loaded from an older or damaged file.
pub fn sanitize(ps: &[Param], v: &mut Vec<f32>) {
    let d = defaults(ps);
    v.resize(d.len(), 0.0);
    let mut k = 0;
    for p in ps {
        for _ in 0..p.slots() {
            v[k] = if v[k].is_finite() { v[k].clamp(p.min, p.max) } else { d[k] };
            k += 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gradient {
    pub stops: Vec<(f32, [f32; 4])>,
}
impl Default for Gradient {
    fn default() -> Self {
        Self::two([0.0, 0.0, 0.0, 1.0], [1.0; 4])
    }
}
impl Gradient {
    pub fn two(a: [f32; 4], b: [f32; 4]) -> Self {
        Self { stops: vec![(0.0, a), (1.0, b)] }
    }
    pub fn presets() -> Vec<(&'static str, Gradient)> {
        let g = |v: &[(f32, [f32; 3])]| Gradient { stops: v.iter().map(|s| (s.0, [s.1[0], s.1[1], s.1[2], 1.0])).collect() };
        vec![
            ("Black to white", g(&[(0.0, [0.0; 3]), (1.0, [1.0; 3])])),
            ("Dusk", g(&[(0.0, [0.09, 0.06, 0.24]), (0.5, [0.75, 0.24, 0.42]), (1.0, [1.0, 0.8, 0.45])])),
            ("Lagoon", g(&[(0.0, [0.02, 0.14, 0.24]), (0.55, [0.05, 0.55, 0.6]), (1.0, [0.85, 1.0, 0.9])])),
            ("Ember", g(&[(0.0, [0.05, 0.0, 0.0]), (0.45, [0.8, 0.15, 0.02]), (0.8, [1.0, 0.7, 0.1]), (1.0, [1.0, 1.0, 0.85])])),
            ("Spectrum", g(&[(0.0, [1.0, 0.0, 0.0]), (0.17, [1.0, 1.0, 0.0]), (0.33, [0.0, 1.0, 0.0]), (0.5, [0.0, 1.0, 1.0]), (0.67, [0.0, 0.0, 1.0]), (0.83, [1.0, 0.0, 1.0]), (1.0, [1.0, 0.0, 0.0])])),
        ]
    }
    pub fn sample(&self, t: f32) -> [f32; 4] {
        let s = &self.stops;
        let Some(first) = s.first() else { return [0.0; 4] };
        if t <= first.0 {
            return first.1;
        }
        for w in s.windows(2) {
            if t <= w[1].0 {
                let k = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
                return std::array::from_fn(|i| w[0].1[i] + (w[1].1[i] - w[0].1[i]) * k);
            }
        }
        s[s.len() - 1].1
    }
    pub fn sort(&mut self) {
        self.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    pub fn reversed(&self) -> Self {
        Self { stops: self.stops.iter().rev().map(|s| (1.0 - s.0, s.1)).collect() }
    }
}
