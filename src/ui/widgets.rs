//! Reusable controls: generated parameter forms, curve and gradient editors, histogram.
use super::theme;
use crate::engine::{adjust::*, blend::BlendMode, params::*};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

pub type Hist = [[u32; 256]; 3];

pub fn slider(ui: &mut Ui, name: &str, v: &mut f32, min: f32, max: f32, int: bool) -> bool {
    ui.label(name);
    let log = min > 0.0 && max / min > 60.0;
    let mut s = egui::Slider::new(v, min..=max).logarithmic(log).smart_aim(false);
    s = if int { s.step_by(1.0).fixed_decimals(0) } else { s.max_decimals(if max - min > 20.0 { 1 } else { 2 }) };
    ui.add(s).accessible_name(name).changed()
}
/// Shows controls for `ps`, editing the slots of `v` starting at `k`.
pub fn form(ui: &mut Ui, ps: &[Param], v: &mut [f32], mut k: usize) -> bool {
    let mut ch = false;
    for p in ps {
        match p.kind {
            Kind::Float | Kind::Int => ch |= slider(ui, p.name, &mut v[k], p.min, p.max, matches!(p.kind, Kind::Int)),
            Kind::Bool => { let mut b = v[k] > 0.5; if ui.checkbox(&mut b, p.name).changed() { v[k] = b as u8 as f32; ch = true } }
            Kind::Color(_) => { ui.horizontal(|ui| { let mut c = [v[k], v[k + 1], v[k + 2]]; if rgb(ui, &mut c) { v[k..k + 3].copy_from_slice(&c); ch = true } ui.label(p.name); }); }
            Kind::Choice(items) => { egui::ComboBox::from_label(p.name).selected_text(items[(v[k] as usize).min(items.len() - 1)]).show_ui(ui, |ui| for (i, n) in items.iter().enumerate() { if ui.selectable_label(v[k] as usize == i, *n).clicked() { v[k] = i as f32; ch = true } }); }
        }
        k += p.slots();
    }
    ch
}
/// Colour button for sRGB-encoded floats.
pub fn rgb(ui: &mut Ui, c: &mut [f32; 3]) -> bool {
    let mut b = c.map(crate::engine::tiles::to8);
    let r = ui.color_edit_button_srgb(&mut b).changed();
    if r { *c = b.map(|v| v as f32 / 255.0) }
    r
}
pub fn blend_combo(ui: &mut Ui, id: &str, m: &mut BlendMode, group: bool, width: f32) -> bool {
    let old = *m;
    egui::ComboBox::from_id_salt(id).selected_text(m.name()).width(width).height(420.0).show_ui(ui, |ui| for x in BlendMode::ALL {
        if *x == BlendMode::PassThrough && !group { continue }
        if matches!(x, BlendMode::Darken | BlendMode::Lighten | BlendMode::Overlay | BlendMode::Difference | BlendMode::Hue) { ui.separator(); }
        ui.selectable_value(m, *x, x.name());
    }).response.accessible_name(match id { "brush-mode" => "Brush blend mode", "fxmode" => "Effect blend mode", _ => "Blend mode" });
    *m != old
}
pub fn histogram(p: &egui::Painter, r: Rect, h: &Hist) {
    let max = h.iter().flat_map(|c| c[1..255].iter()).copied().max().unwrap_or(1).max(1) as f32;
    for (c, col) in h.iter().zip([Color32::from_rgba_unmultiplied(225, 80, 80, 110), Color32::from_rgba_unmultiplied(90, 200, 100, 110), Color32::from_rgba_unmultiplied(90, 130, 235, 110)]) {
        let mut m = egui::Mesh::default();
        for (i, v) in c.iter().enumerate() {
            let x = r.left() + i as f32 / 255.0 * r.width();
            let y = r.bottom() - (*v as f32 / max).min(1.0).sqrt() * r.height();
            m.colored_vertex(pos2(x, y), col);
            m.colored_vertex(pos2(x, r.bottom()), col);
            if i > 0 { let n = i as u32 * 2; m.add_triangle(n - 2, n - 1, n); m.add_triangle(n - 1, n, n + 1); }
        }
        p.add(Shape::mesh(m));
    }
}
pub fn curve_editor(ui: &mut Ui, pts: &mut Vec<[f32; 2]>, col: Color32, hist: &Hist) -> bool {
    let w = ui.available_width().min(280.0);
    let (resp, p) = ui.allocate_painter(vec2(w, w * 0.8), Sense::click_and_drag());
    let r = resp.rect.shrink(5.0);
    p.rect_filled(r, 2.0, theme::WELL);
    histogram(&p, r, hist);
    let g = Stroke::new(1.0, theme::LINE);
    for i in 1..4 { let t = i as f32 / 4.0; p.line_segment([pos2(r.left() + t * r.width(), r.top()), pos2(r.left() + t * r.width(), r.bottom())], g); p.line_segment([pos2(r.left(), r.top() + t * r.height()), pos2(r.right(), r.top() + t * r.height())], g); }
    let to = |q: [f32; 2]| pos2(r.left() + q[0] * r.width(), r.bottom() - q[1] * r.height());
    let from = |q: Pos2| [((q.x - r.left()) / r.width()).clamp(0.0, 1.0), ((r.bottom() - q.y) / r.height()).clamp(0.0, 1.0)];
    let id = resp.id.with("point");
    let near = |pts: &[[f32; 2]], q: Pos2| pts.iter().position(|a| to(*a).distance(q) < 10.0);
    let mut ch = false;
    if let Some(q) = resp.interact_pointer_pos() {
        if resp.secondary_clicked() {
            if let Some(i) = near(pts, q) { if i > 0 && i + 1 < pts.len() { pts.remove(i); ch = true } }
        } else if ui.input(|i| i.pointer.primary_pressed()) {
            let i = near(pts, q).unwrap_or_else(|| { let v = from(q); let i = pts.iter().position(|a| a[0] > v[0]).unwrap_or(pts.len()); pts.insert(i, v); ch = true; i });
            ui.data_mut(|d| d.insert_temp(id, i));
        } else if resp.dragged() {
            if let Some(i) = ui.data(|d| d.get_temp::<usize>(id)).filter(|i| *i < pts.len()) {
                let mut v = from(q);
                let lo = if i > 0 { pts[i - 1][0] + 0.01 } else { 0.0 };
                let hi = if i + 1 < pts.len() { pts[i + 1][0] - 0.01 } else { 1.0 };
                v[0] = v[0].clamp(lo.min(hi), hi);
                if pts[i] != v { pts[i] = v; ch = true }
            }
        }
    }
    p.add(Shape::line((0..=100).map(|i| { let x = i as f32 / 100.0; to([x, curve_eval(pts, x)]) }).collect(), Stroke::new(1.6, col)));
    for q in pts.iter() { p.circle(to(*q), 3.5, theme::PANEL, Stroke::new(1.5, col)); }
    resp.on_hover_text("Click to add a point, right-click to remove it");
    ch
}
pub fn gradient_editor(ui: &mut Ui, g: &mut Gradient) -> bool {
    let mut ch = false;
    let (resp, p) = ui.allocate_painter(vec2(ui.available_width().min(280.0), 20.0), Sense::hover());
    gradient_bar(&p, resp.rect, g);
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("gradient-presets").selected_text("Presets").show_ui(ui, |ui| for (n, q) in Gradient::presets() { if ui.selectable_label(false, n).clicked() { *g = q; ch = true } }).response.accessible_name("Gradient presets");
        if ui.button("Reverse").clicked() { *g = g.reversed(); ch = true }
        if ui.button("Add stop").clicked() { let c = g.sample(0.5); g.stops.push((0.5, c)); ch = true }
    });
    let n = g.stops.len();
    let mut del = None;
    for (i, s) in g.stops.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let mut c = s.1.map(crate::engine::tiles::to8);
            if ui.color_edit_button_srgba_unmultiplied(&mut c).changed() { s.1 = c.map(|v| v as f32 / 255.0); ch = true }
            let mut t = s.0 * 100.0;
            if ui.add(egui::DragValue::new(&mut t).range(0.0..=100.0).suffix("%").speed(0.5)).accessible_name("Stop position").changed() { s.0 = t / 100.0; ch = true }
            if n > 2 && ui.small_button("Remove").clicked() { del = Some(i) }
        });
    }
    if let Some(i) = del { g.stops.remove(i); ch = true }
    if ch { g.sort() }
    ch
}
pub fn gradient_bar(p: &egui::Painter, r: Rect, g: &Gradient) {
    checker(p, r, 5.0);
    let mut m = egui::Mesh::default();
    for i in 0..=64u32 {
        let t = i as f32 / 64.0;
        let c = g.sample(t).map(crate::engine::tiles::to8);
        let c = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        let x = r.left() + t * r.width();
        m.colored_vertex(pos2(x, r.top()), c);
        m.colored_vertex(pos2(x, r.bottom()), c);
        if i > 0 { let n = i * 2; m.add_triangle(n - 2, n - 1, n); m.add_triangle(n - 1, n, n + 1); }
    }
    p.add(Shape::mesh(m));
}
pub fn checker(p: &egui::Painter, r: Rect, s: f32) {
    p.rect_filled(r, 0.0, Color32::from_gray(205));
    let mut m = egui::Mesh::default();
    let (nx, ny) = ((r.width() / s).ceil() as i32, (r.height() / s).ceil() as i32);
    for y in 0..ny { for x in (y % 2..nx).step_by(2) { m.add_colored_rect(Rect::from_min_size(r.min + vec2(x as f32, y as f32) * s, vec2(s, s)).intersect(r), Color32::from_gray(160)); } }
    p.add(Shape::mesh(m));
}
/// Full editor for an adjustment.
pub fn adjustment(ui: &mut Ui, a: &mut Adjustment, hist: &Hist) -> bool {
    let id = ui.scope_id().with("adj-channel");
    let mut chan = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
    let mut channels = |ui: &mut Ui| { ui.horizontal(|ui| for (i, n) in ["RGB", "Red", "Green", "Blue"].iter().enumerate() { ui.selectable_value(&mut chan, i, *n); }); ui.data_mut(|d| d.insert_temp(id, chan)); chan };
    let ps = a.kind.params();
    if a.p.len() != defaults(ps).len() { sanitize(ps, &mut a.p) }
    let mut ch = match a.kind {
        AdjKind::Levels => {
            let c = channels(ui);
            let (resp, p) = ui.allocate_painter(vec2(ui.available_width().min(280.0), 70.0), Sense::hover());
            p.rect_filled(resp.rect, 2.0, theme::WELL);
            histogram(&p, resp.rect, hist);
            form(ui, &ps[c * 5..c * 5 + 5], &mut a.p, c * 5)
        }
        AdjKind::Curves => { let c = channels(ui); curve_editor(ui, &mut a.curves[c], [Color32::WHITE, Color32::from_rgb(240, 90, 90), Color32::from_rgb(100, 210, 110), Color32::from_rgb(110, 150, 250)][c], hist) }
        AdjKind::GradientMap => gradient_editor(ui, &mut a.grad),
        AdjKind::Invert => { ui.label("Inverts all colors. There is nothing to set."); false }
        _ => form(ui, ps, &mut a.p, 0),
    };
    if a.kind != AdjKind::Invert && ui.button("Reset").clicked() { *a = Adjustment::new(a.kind); ch = true }
    ch
}
