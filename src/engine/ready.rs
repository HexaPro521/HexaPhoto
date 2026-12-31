//! Ready-made things for photos: looks, frames, level horizons, colours of a picture, sizes for sharing, passport photos.
use super::adjust::{AdjKind, Adjustment};
use super::doc::{Document, Layer, LayerKind};
use super::tiles::*;
use super::transform::{Sampling, resize, set_canvas};
use rayon::prelude::*;

/// A look is a group of adjustment layers: the picture below stays as it is.
pub const LOOKS: [&str; 10] = ["Warm evening", "Cool morning", "Faded film", "Strong colors", "Soft pastel", "Black and white", "Dramatic black and white", "Old photo", "Teal and orange", "Night"];
const LOOK: &str = "Look: ";

fn adj(kind: AdjKind, set: &[(usize, f32)]) -> Adjustment {
    let mut a = Adjustment::new(kind);
    for (i, v) in set {
        a.p[*i] = *v;
    }
    a
}
fn curve(ch: usize, pts: &[[f32; 2]]) -> Adjustment {
    let mut a = Adjustment::new(AdjKind::Curves);
    a.curves[ch] = pts.to_vec();
    a
}
fn look(n: usize) -> Vec<Adjustment> {
    use AdjKind::*;
    let contrast = curve(0, &[[0.0, 0.0], [0.25, 0.19], [0.75, 0.82], [1.0, 1.0]]);
    let faded = curve(0, &[[0.0, 0.09], [0.3, 0.3], [0.75, 0.77], [1.0, 0.95]]);
    match n {
        0 => vec![adj(ColorBalance, &[(3, 18.0), (5, -20.0), (6, 12.0), (8, -14.0)]), adj(Vibrance, &[(0, 20.0)]), contrast],
        1 => vec![adj(ColorBalance, &[(0, -10.0), (2, 14.0), (3, -12.0), (5, 16.0)]), adj(BrightnessContrast, &[(0, 6.0)])],
        2 => vec![adj(Vibrance, &[(1, -25.0)]), adj(ColorBalance, &[(1, 6.0), (2, 8.0), (6, 8.0), (8, -12.0)]), faded],
        3 => vec![adj(Vibrance, &[(0, 45.0), (1, 12.0)]), contrast],
        4 => vec![adj(Vibrance, &[(1, -30.0)]), curve(0, &[[0.0, 0.14], [0.5, 0.6], [1.0, 1.0]])],
        5 => vec![Adjustment::new(BlackWhite)],
        6 => vec![adj(BlackWhite, &[(0, 60.0), (1, 80.0), (3, 20.0), (4, -20.0)]), curve(0, &[[0.0, 0.0], [0.25, 0.12], [0.7, 0.84], [1.0, 1.0]])],
        7 => vec![Adjustment::new(BlackWhite), adj(ColorBalance, &[(0, 14.0), (2, -14.0), (3, 24.0), (4, 4.0), (5, -30.0), (6, 8.0), (8, -16.0)]), faded],
        8 => vec![adj(ColorBalance, &[(0, -28.0), (2, 22.0), (3, 6.0), (6, 26.0), (8, -26.0)]), adj(Vibrance, &[(0, 15.0)]), contrast],
        _ => vec![adj(Vibrance, &[(1, -35.0)]), adj(ColorBalance, &[(0, -20.0), (2, 30.0), (3, -16.0), (5, 34.0)]), curve(0, &[[0.0, 0.0], [0.5, 0.27], [1.0, 0.72]])],
    }
}
/// Puts a look on top. One that is there already makes room, so that people can click from one to the next.
pub fn set_look(d: &mut Document, n: Option<usize>) {
    if let Some(l) = d.layers.last() && l.is_group() && l.name.starts_with(LOOK) {
        let id = l.id;
        d.remove(id);
    }
    let Some(n) = n else { return };
    let children = look(n).into_iter().map(|a| Layer::new(a.kind.name(), LayerKind::Adjust(a))).collect();
    let l = Layer::new(format!("{LOOK}{}", LOOKS[n]), LayerKind::Group { children, open: false });
    on_top(d, l);
}
fn on_top(d: &mut Document, l: Layer) {
    let id = l.id;
    d.active = id;
    d.layers.push(l);
    if d.animated() { d.show_in_all_frames(id) }
}
pub fn has_look(d: &Document) -> bool {
    d.layers.last().is_some_and(|l| l.name.starts_with(LOOK))
}

pub const FRAMES: [&str; 3] = ["Even", "Double line", "Instant photo"];
/// Makes the canvas larger and fills the new edge on a layer of its own. `size` is in percent of the shorter side.
pub fn frame(d: &mut Document, kind: usize, size: f32, color: [u8; 3]) {
    let e = (d.w.min(d.h) as f32 * size / 100.0).round().max(1.0) as i32;
    let foot = if kind == 2 { e * 7 / 2 } else { e };
    let inner = d.rect().shift(e, e);
    let (w, h) = (d.w + 2 * e as u32, d.h + (e + foot) as u32);
    if w.max(h) > super::doc::MAX_DIM { return }
    set_canvas(d, -e, -e, w, h);
    let line = inner.grow((e / 3).max(1));
    let thin = line.grow((e / 14).max(1));
    // A line has to be seen on light and on dark frames.
    let bright = color.iter().map(|c| *c as u32).sum::<u32>() > 382;
    let ink = color.map(|c| if bright { (c as f32 * 0.35) as u8 } else { 255 - ((255 - c) as f32 * 0.35) as u8 });
    let mut p = Pixels::blank();
    p.map_rect(d.rect(), |x, y, _| {
        if inner.contains(x, y) { return [0; 4] }
        let c = if kind == 1 && thin.contains(x, y) && !line.contains(x, y) { ink } else { color };
        [c[0], c[1], c[2], 255]
    });
    p.trim();
    let l = Layer::raster("Frame", p);
    on_top(d, l);
}

/// The part that a picture keeps when it is turned by `deg` and must not show empty corners.
pub fn full_part(w: u32, h: u32, deg: f32) -> (u32, u32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (s, c, w, h) = (s.abs(), c.abs(), w as f32, h as f32);
    let k = (w / (w * c + h * s)).min(h / (w * s + h * c));
    (((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1))
}
/// Turns the picture and cuts off the empty corners.
pub fn straighten(d: &mut Document, deg: f32) {
    let (w, h) = full_part(d.w, d.h, deg);
    super::transform::rotate_any(d, deg);
    // One pixel less on each side: the edges are half transparent.
    let (w, h) = (w.saturating_sub(2).max(1).min(d.w), h.saturating_sub(2).max(1).min(d.h));
    set_canvas(d, (d.w - w) as i32 / 2, (d.h - h) as i32 / 2, w, h);
}
/// How far to turn a picture so that its long edges lie level or upright. Nothing if no direction stands out.
/// Tries every angle: at the right one, the points of an edge fall onto the same line and add up.
pub fn find_tilt(px: &[[u8; 4]], w: usize, h: usize) -> Option<f32> {
    if w < 16 || h < 16 { return None }
    let step = (w.max(h) / 500).max(1);
    let (sw, sh) = (w / step, h / step);
    let g: Vec<f32> = (0..sw * sh).into_par_iter().map(|i| {
        let (x, y) = (i % sw * step, i / sw * step);
        let mut s = 0.0;
        for b in 0..step { for a in 0..step { let p = px[(y + b) * w + x + a]; s += (p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11) * p[3] as f32 / 255.0 } }
        s / (step * step) as f32
    }).collect();
    // Edges between rows and between columns: along the line, across it, how strong. One very strong edge must not decide alone.
    let (mx, my) = (sw as f32 / 2.0, sh as f32 / 2.0);
    let mut lines: [Vec<[f32; 3]>; 2] = Default::default();
    for y in 0..sh - 1 { for x in 0..sw - 1 {
        let c = g[y * sw + x];
        let (dx, dy) = ((g[y * sw + x + 1] - c).clamp(-40.0, 40.0), (g[(y + 1) * sw + x] - c).clamp(-40.0, 40.0));
        let (fx, fy) = (x as f32 - mx, y as f32 - my);
        if dy.abs() > 4.0 { lines[0].push([fx, fy, dy]) }
        if dx.abs() > 4.0 { lines[1].push([-fy, fx, dx]) }
    } }
    let score = |deg: f32| -> f32 {
        let k = deg.to_radians().tan();
        lines.iter().map(|l| {
            let mid = (sw + sh) as f32;
            let mut bins = vec![0f32; 2 * (sw + sh) + 2];
            for [along, across, m] in l { bins[(across - along * k + mid).round() as usize] += m }
            bins.iter().map(|b| b * b).sum::<f32>()
        }).sum()
    };
    let best = |v: Vec<f32>| v.into_par_iter().map(|a| (a, score(a))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.abs().total_cmp(&a.0.abs())));
    let all: Vec<f32> = (-60..=60).map(|i| i as f32 / 4.0).collect();
    let mut usual: Vec<f32> = all.par_iter().map(|a| score(*a)).collect();
    usual.sort_by(f32::total_cmp);
    let (a, top) = best(all)?;
    if top < 1.6 * usual[usual.len() / 2] || top <= 0.0 { return None }
    let (a, _) = best((-4..=4).map(|i| a + i as f32 / 16.0).collect())?;
    Some((-a * 10.0).round() / 10.0 + 0.0)
}

/// The most important colours of a picture, dark to light.
pub fn palette(px: &[[u8; 4]], n: usize) -> Vec<[u8; 3]> {
    let step = (px.len() / 20_000).max(1);
    let v: Vec<[f32; 3]> = px.iter().step_by(step).filter(|p| p[3] > 127).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    if v.is_empty() { return vec![] }
    let far = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
    let mean = |v: &[[f32; 3]]| -> [f32; 3] { std::array::from_fn(|i| v.iter().map(|p| p[i]).sum::<f32>() / v.len() as f32) };
    // Starts with the average and always adds the colour that is least like the ones so far.
    let mut k = vec![mean(&v)];
    while k.len() < n {
        let least = |p: &[f32; 3]| k.iter().map(|c| far(p, c)).fold(f32::MAX, f32::min);
        let p = *v.iter().max_by(|a, b| least(a).total_cmp(&least(b))).unwrap();
        if least(&p) < 100.0 { break }
        k.push(p);
    }
    for _ in 0..12 {
        let mut of = vec![vec![]; k.len()];
        for p in &v {
            of[(0..k.len()).min_by(|a, b| far(p, &k[*a]).total_cmp(&far(p, &k[*b]))).unwrap()].push(*p);
        }
        k = of.iter().filter(|o| !o.is_empty()).map(|o| mean(o)).collect();
    }
    k.sort_by(|a, b| super::blend::lum(*a).total_cmp(&super::blend::lum(*b)));
    let mut o: Vec<[u8; 3]> = k.iter().map(|c| c.map(|v| v.round() as u8)).collect();
    o.dedup();
    o
}

/// Names, width and height of pictures for sharing.
pub const SHARE: [(&str, u32, u32); 6] = [
    ("Square post 1080 × 1080", 1080, 1080), ("Tall post 1080 × 1350", 1080, 1350), ("Story 1080 × 1920", 1080, 1920),
    ("Video picture 1280 × 720", 1280, 720), ("Wide banner 1500 × 500", 1500, 500), ("Link picture 1200 × 630", 1200, 630),
];
/// Keeps the middle of the picture in the given shape and size.
pub fn fill_shape(d: &mut Document, w: u32, h: u32) {
    let k = (d.w as f32 / w as f32).min(d.h as f32 / h as f32);
    let (cw, ch) = (((w as f32 * k).round() as u32).clamp(1, d.w), ((h as f32 * k).round() as u32).clamp(1, d.h));
    let (x, y) = ((d.w - cw) as i32 / 2, (d.h - ch) as i32 / 2);
    set_canvas(d, x, y, cw, ch);
    // Only the part that stays is resized. A layer that fills the canvas exactly also keeps full edges.
    let r = d.rect();
    d.layers.iter_mut().for_each(|l| l.visit_mut(&mut |l| {
        let at = r.shift(-l.ox, -l.oy);
        if let Some(p) = l.raster_mut() { let mut n = Pixels::from_vec(at, &p.read(at), [0; 4]); n.trim(); *p = n }
    }));
    resize(d, w, h, Sampling::Bicubic);
}

/// Name, photo and paper in pixels at 300 dpi, and the space between photos.
pub const PASSPORT: [(&str, (u32, u32), (u32, u32), u32); 2] =
    [("35 × 45 mm on 15 × 10 cm paper", (413, 531), (1772, 1181), 24), ("2 × 2 inches on 6 × 4 inch paper", (600, 600), (1800, 1200), 0)];
/// One sheet full of the same photo, with thin lines for cutting.
pub fn passport(px: &[[u8; 4]], w: u32, h: u32, kind: usize) -> Document {
    let (_, (pw, ph), (sw, sh), gap) = PASSPORT[kind];
    let mut one = Document::from_pixels(w, h, px, "Photo");
    fill_shape(&mut one, pw, ph);
    let one = match &one.layers[0].kind { LayerKind::Raster(p) => p.read(one.rect().shift(-one.layers[0].ox, -one.layers[0].oy)), _ => vec![] };
    let (nx, ny) = ((sw + gap) / (pw + gap), (sh + gap) / (ph + gap));
    let (x0, y0) = ((sw - nx * pw - (nx - 1) * gap) / 2, (sh - ny * ph - (ny - 1) * gap) / 2);
    let mut o = vec![[255u8; 4]; (sw * sh) as usize];
    for j in 0..ny { for i in 0..nx { for y in 0..ph { for x in 0..pw {
        let p = one[(y * pw + x) as usize];
        let edge = x == 0 || y == 0 || x == pw - 1 || y == ph - 1;
        let a = p[3] as u32;
        let c = |k: usize| ((p[k] as u32 * a + 255 * (255 - a)) / 255) as u8;
        o[((y0 + j * (ph + gap) + y) * sw + x0 + i * (pw + gap) + x) as usize] = if edge { [190, 190, 190, 255] } else { [c(0), c(1), c(2), 255] };
    } } } }
    let mut d = Document::from_pixels(sw, sh, &o, "Passport photos");
    d.dpi = 300.0;
    d
}
