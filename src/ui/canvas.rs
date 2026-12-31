//! Canvas view and all on-canvas tools.
use super::icons::Tool;
use super::{App, theme, widgets};
use crate::engine::{blend::{BlendMode, over}, compose, doc::*, paint::*, select::*, shape::*, text::TextData, tiles::*, transform::*};
use eframe::egui::{self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke as Line, Ui, pos2, vec2};
use std::sync::Arc;

type P = [f32; 2];
pub enum Act {
    None,
    /// Pending zoom factor; zero means 100%.
    ZoomTo(f32),
    Pan,
    Stroke(Box<Stroke>),
    /// Any tool that drags from one point to another.
    Drag { a: P, b: P },
    Lasso(Vec<P>),
    Quick(Mask),
    /// `from` is the box it had on the image.
    Move { id: u64, start: P, done: [i32; 2], from: [f32; 4] },
    MovePixels { base: Pixels, lift: Pixels, sel: Arc<Mask>, start: P, done: [i32; 2], from: [f32; 4] },
    /// A guide line, upright (0) or lying (1), by its number.
    Guide { axis: usize, i: usize },
    Crop { edge: [i32; 2], start: P, orig: [f32; 4] },
    Transform { h: Handle, start: P, quad: Quad },
    Pen { i: usize },
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Handle { Move, Corner(usize), Edge(usize), Rotate }

pub struct TransformBox {
    layer: u64,
    warp: Warp,
    src: IRect,
    pub quad: Quad,
    base: Pixels,
    whole: bool,
    ox: i32,
    oy: i32,
    changed: bool,
}
fn add(a: P, b: P) -> P { [a[0] + b[0], a[1] + b[1]] }
fn sub(a: P, b: P) -> P { [a[0] - b[0], a[1] - b[1]] }
fn mid(a: P, b: P) -> P { [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0] }
fn len(a: P) -> f32 { a[0].hypot(a[1]) }
pub fn center(q: &Quad) -> P { mid(mid(q[0], q[2]), mid(q[1], q[3])) }
impl TransformBox {
    pub fn flip(&mut self, horizontal: bool) {
        let q = self.quad;
        self.quad = if horizontal { [q[1], q[0], q[3], q[2]] } else { [q[3], q[2], q[1], q[0]] };
        self.changed = true;
    }
    pub fn rotate(&mut self, from: &Quad, deg: f32) {
        let c = center(from);
        let (s, k) = deg.to_radians().sin_cos();
        self.quad = from.map(|p| { let d = sub(p, c); [c[0] + d[0] * k - d[1] * s, c[1] + d[0] * s + d[1] * k] });
        self.changed = true;
    }
    pub fn scale(&mut self, kx: f32, ky: f32) {
        let q = self.quad;
        let (c, u, v) = (center(&q), sub(q[1], q[0]), sub(q[3], q[0]));
        let det = u[0] * v[1] - u[1] * v[0];
        if det.abs() < 1e-3 { return }
        self.quad = q.map(|p| { let d = sub(p, c); let (a, b) = ((d[0] * v[1] - d[1] * v[0]) / det * kx, (u[0] * d[1] - u[1] * d[0]) / det * ky); [c[0] + u[0] * a + v[0] * b, c[1] + u[1] * a + v[1] * b] });
        self.changed = true;
    }
    /// Width and height in percent, and angle in degrees.
    pub fn metrics(&self) -> (f32, f32, f32) {
        let (u, v) = (sub(self.quad[1], self.quad[0]), sub(self.quad[3], self.quad[0]));
        (len(u) / self.src.w() as f32 * 100.0, len(v) / self.src.h() as f32 * 100.0, u[1].atan2(u[0]).to_degrees())
    }
    fn drag(&mut self, h: Handle, q: &Quad, from: P, to: P, m: egui::Modifiers) {
        let d = sub(to, from);
        match h {
            Handle::Move => { let d = if m.shift { if d[0].abs() > d[1].abs() { [d[0], 0.0] } else { [0.0, d[1]] } } else { d }; self.quad = q.map(|p| add(p, [d[0].round(), d[1].round()])); self.changed = true }
            Handle::Rotate => {
                let c = center(q);
                let ang = |p: P| (p[1] - c[1]).atan2(p[0] - c[0]).to_degrees();
                let a = ang(to) - ang(from);
                self.rotate(q, if m.shift { (a / 15.0).round() * 15.0 } else { a });
            }
            Handle::Corner(i) if m.command => { self.quad = *q; self.quad[i] = add(q[i], d); self.changed = true }
            Handle::Corner(_) | Handle::Edge(_) => {
                let (u, v) = (sub(q[1], q[0]), sub(q[3], q[0]));
                let det = u[0] * v[1] - u[1] * v[0];
                if det.abs() < 1e-3 { return }
                let (da, db) = ((d[0] * v[1] - d[1] * v[0]) / det, (u[0] * d[1] - u[1] * d[0]) / det);
                // Sign of growth along each axis for the grabbed handle.
                let (sx, sy) = match h { Handle::Corner(i) => ([-1.0, 1.0, 1.0, -1.0][i], [-1.0, -1.0, 1.0, 1.0][i]), Handle::Edge(i) => ([0.0, 1.0, 0.0, -1.0][i], [-1.0, 0.0, 1.0, 0.0][i]), _ => (0.0, 0.0) };
                let both = if m.alt { 2.0 } else { 1.0 };
                let (mut kx, mut ky) = (1.0 + da * sx * both, 1.0 + db * sy * both);
                if matches!(h, Handle::Corner(_)) && !m.shift { let k = (kx + ky) / 2.0; (kx, ky) = (k, k) }
                let nz = |k: f32| if k.abs() < 0.002 { 0.002 } else { k };
                (kx, ky) = (nz(kx), nz(ky));
                self.quad = *q;
                self.scale(kx, ky);
                if !m.alt {
                    let (ox, oy) = (sx * (kx - 1.0) / 2.0, sy * (ky - 1.0) / 2.0);
                    self.quad = self.quad.map(|p| [p[0] + u[0] * ox + v[0] * oy, p[1] + u[1] * ox + v[1] * oy]);
                }
            }
        }
    }
}

/// How far to go so that one of `at` lies on one of `to`, if that is near.
fn pull(at: &[f32], to: &[f32], near: f32) -> f32 {
    at.iter().flat_map(|a| to.iter().map(move |t| t - a)).filter(|d| d.abs() <= near).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0)
}
fn edges(r: IRect) -> [f32; 4] { [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32] }

impl App {
    /// The lines that things stop at. Without `image`, only guide lines count.
    fn lines(&self, axis: usize, image: bool) -> Vec<f32> {
        let d = &self.docs[self.cur].doc;
        let mut v = d.guides[axis].clone();
        if image { let long = [d.w, d.h][axis] as f32; v.extend([0.0, long / 2.0, long]) }
        v
    }
    fn snaps(&self, m: egui::Modifiers) -> Option<f32> {
        (self.prefs.snap && !m.command).then(|| if self.touch { 12.0 } else { 6.0 } * self.ppp / self.docs[self.cur].zoom.max(0.01))
    }
    /// A point, on a line if one is near.
    fn snap_point(&self, d: P, m: egui::Modifiers) -> P {
        let Some(near) = self.snaps(m) else { return d };
        [0, 1].map(|a| d[a] + pull(&[d[a]], &self.lines(a, true), near))
    }
    /// How far to move a box: its edges and its middle stop at lines.
    fn snap_box(&self, from: [f32; 4], by: P, m: egui::Modifiers) -> P {
        let Some(near) = self.snaps(m) else { return by };
        if from[2] <= from[0] || from[3] <= from[1] { return by }
        [0, 1].map(|a| {
            let (lo, hi) = (from[a] + by[a], from[a + 2] + by[a]);
            let long = { let d = &self.docs[self.cur].doc; [d.w, d.h][a] as f32 };
            // What fills the image would always hang on its edges.
            by[a] + pull(&[lo, (lo + hi) / 2.0, hi], &self.lines(a, hi - lo < long * 0.98), near)
        })
    }

    pub fn begin_transform(&mut self) {
        if self.transform.is_some() { return }
        let r = (|| {
            let s = self.docs.get_mut(self.cur).ok_or("Open an image first")?;
            s.flush();
            s.refresh();
            let sel = s.doc.sel.clone();
            let l = s.doc.active_mut().ok_or("Select a layer first")?;
            if l.is_group() || l.is_adjust() { return Err("Transform works on pixel, text and shape layers") }
            if l.lock_pos || l.lock_pixels { return Err("This layer is locked") }
            let text = !matches!(l.kind, LayerKind::Raster(_));
            l.rasterize();
            let (ox, oy) = (l.ox, l.oy);
            let px = l.pixels().clone();
            let (base, lift) = split(&px, sel.as_deref(), ox, oy);
            let src = lift.content_bounds();
            if src.is_empty() { return Err("There is nothing here to transform") }
            let q = quad_of(src.shift(ox, oy));
            Ok((TransformBox { layer: l.id, warp: Warp::new(Buf::from_map(&lift, src)), src, quad: q, base, whole: sel.is_none(), ox, oy, changed: false }, text))
        })();
        match r {
            Ok((t, text)) => { self.transform = Some(t); self.say(if text { "This layer becomes pixels when you apply the transform" } else { "Drag handles to scale, outside to rotate, Ctrl+corner to distort. Enter applies, Esc cancels" }) }
            Err(e) => self.say(e),
        }
    }
    fn preview_transform(&mut self, last: bool) {
        let mode = self.opts.sampling;
        let (Some(t), Some(s)) = (&self.transform, self.docs.get_mut(self.cur)) else { return };
        let canvas = s.doc.rect();
        let Some(l) = s.doc.layer_mut(t.layer) else { return };
        let q = t.quad.map(|p| [p[0] - t.ox as f32, p[1] - t.oy as f32]);
        let clip = canvas.shift(-t.ox, -t.oy);
        let out = t.warp.render(&q, if last { mode } else if mode == Sampling::Nearest { mode } else { Sampling::Bilinear }, if last { clip.grow(20000) } else { clip });
        let px = merge(&t.base, &out);
        if last && t.whole && let Some(m) = &mut l.mask {
            // Carry the mask along by mapping its bounds through the same transform.
            let (sw, sh, sx, sy) = (t.src.w() as f32, t.src.h() as f32, t.src.x0 as f32, t.src.y0 as f32);
            let affine = len(sub(add(q[0], q[2]), add(q[1], q[3]))) < 0.5;
            if affine {
                let map = |p: P| { let (a, b) = ((p[0] - sx) / sw, (p[1] - sy) / sh); [q[0][0] + (q[1][0] - q[0][0]) * a + (q[3][0] - q[0][0]) * b, q[0][1] + (q[1][1] - q[0][1]) * a + (q[3][1] - q[0][1]) * b] };
                m.map = warp_mask(&m.map, &mut |b| quad_of(b).map(map), Sampling::Bilinear);
            }
        }
        l.kind = LayerKind::Raster(px);
        s.touch_all();
    }
    pub fn commit_transform(&mut self) {
        let Some(t) = &self.transform else { return };
        if !t.changed { return self.cancel_transform() }
        self.preview_transform(true);
        self.transform = None;
        if let Some(s) = self.ds() { s.doc.sel = None; s.commit("Transform") }
    }
    pub fn cancel_transform(&mut self) {
        if self.transform.take().is_some() && let Some(s) = self.ds() { s.revert_live() }
    }
    pub fn escape(&mut self) {
        if self.transform.is_some() { return self.cancel_transform() }
        if self.crop.take().is_some() { return }
        if !self.poly.is_empty() { return self.poly.clear() }
        if !self.pen.is_empty() { self.pen.clear(); self.pen_closed = false }
    }
    pub fn enter(&mut self) {
        if self.transform.is_some() { self.commit_transform() } else if self.crop.is_some() { self.apply_crop() } else if self.poly.len() > 2 { self.close_poly() }
    }
    pub fn apply_crop(&mut self) {
        let Some(c) = self.crop.take() else { return };
        let r = IRect::new(c[0].round() as i32, c[1].round() as i32, c[2].round() as i32, c[3].round() as i32);
        if r.is_empty() { return }
        if let Some(s) = self.ds() { set_canvas(&mut s.doc, r.x0, r.y0, r.w() as u32, r.h() as u32); s.touch_all(); s.commit("Crop") }
    }
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        if let Some(t) = &mut self.transform { t.quad = t.quad.map(|p| add(p, [dx as f32, dy as f32])); t.changed = true; return self.preview_transform(false) }
        if self.tool == Tool::Move && let Some(s) = self.ds() && let Some(l) = s.doc.active_mut() && !l.lock_pos { l.translate(dx, dy); let a = s.doc.active; s.doc.moved(a, dx, dy); self.live("Nudge") }
    }
    fn close_poly(&mut self) {
        let v = std::mem::take(&mut self.poly);
        let Some((w, h)) = self.docs.get(self.cur).map(|s| (s.doc.w as i32, s.doc.h as i32)) else { return };
        let m = Mask::polygon(w, h, &v);
        self.combine(m);
    }
    fn combine(&mut self, m: Mask) {
        let (f, how) = (self.opts.feather, self.how);
        if let Some(s) = self.ds() {
            let m = if f > 0.0 { m.feather(f) } else { m };
            let r = Mask::combine(s.doc.sel.as_deref(), m, how);
            s.doc.sel = r.map(Arc::new);
            s.commit("Selection");
        }
    }
    pub fn pen_selection(&mut self) {
        let Some((w, h)) = self.docs.get(self.cur).map(|s| (s.doc.w as i32, s.doc.h as i32)) else { return };
        self.how = self.opts.combine;
        let m = Mask::path(w, h, anchors_path(&self.pen, true));
        self.combine(m);
    }
    pub fn pen_shape(&mut self) {
        let v = std::mem::take(&mut self.pen);
        let closed = std::mem::take(&mut self.pen_closed);
        let mut d = self.shape(ShapeKind::Path, [0.0; 2], [0.0; 2]);
        d.anchors = v;
        d.closed = closed;
        if !closed { d.fill = None; d.stroke = Some(self.fg) }
        self.insert_shape(d, "Path");
    }
    fn shape(&self, kind: ShapeKind, a: P, b: P) -> ShapeData {
        let o = &self.opts;
        let line = kind == ShapeKind::Line;
        ShapeData { kind, p0: a, p1: b, radius: o.radius, sides: o.sides as u32, fill: (o.shape_fill && !line).then_some(self.fg), stroke: (o.shape_stroke || line || !o.shape_fill).then_some(if line || !o.shape_fill { self.fg } else { self.bg }), width: o.shape_width, anchors: vec![], closed: true }
    }
    fn insert_shape(&mut self, d: ShapeData, name: &str) {
        if let Some(s) = self.ds() { s.doc.insert(Layer::new(name, LayerKind::Shape(d))); s.touch_all(); s.commit(format!("{name} layer")) }
    }

    pub fn canvas(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let r = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(r, Sense::click_and_drag());
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("canvas-rect"), r));
        let p = ui.painter_at(r);
        self.view(&ctx, r, ppp);
        self.ppp = ppp;
        self.input(ui, &resp, r, ppp);
        // Backdrop, image, overlays.
        let s = &mut self.docs[self.cur];
        let k = s.scale(ppp);
        let ir = Rect::from_min_size(r.min + s.pan, vec2(s.doc.w as f32, s.doc.h as f32) * k);
        let vis = ir.intersect(r);
        if vis.is_positive() { widgets::checker(&p, vis, 8.0) }
        // A newly shown image fades in.
        let mut ip = p.clone();
        ip.set_opacity(self.since(self.shown.1, 0.18, &ctx));
        if self.paint_animation(&ctx, &ip, ir, true) { p.rect_stroke(ir, 0.0, Line::new(1.0, Color32::BLACK), egui::StrokeKind::Outside); return }
        self.docs[self.cur].paint(&ctx, &ip, r, ppp);
        self.paint_animation(&ctx, &ip, ir, false);
        let s = &self.docs[self.cur];
        p.rect_stroke(ir, 0.0, Line::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
        if self.grid || s.zoom >= 12.0 { grid(&p, r, s, ppp, self.grid) }
        if self.tool.mirrors() {
            let line = Line::new(1.0, theme::ACCENT.gamma_multiply(0.7));
            if self.opts.mirror[0] { p.vline(ir.center().x, ir.y_range(), line); }
            if self.opts.mirror[1] { p.hline(ir.x_range(), ir.center().y, line); }
        }
        let s = &self.docs[self.cur];
        for (axis, v) in s.doc.guides.iter().enumerate() {
            for (i, g) in v.iter().enumerate() {
                let q = s.to_screen(r, ppp, [*g; 2]);
                let held = matches!(self.act, Act::Guide { axis: a, i: k } if (a, k) == (axis, i));
                let l = Line::new(if held { 2.0 } else { 1.0 }, theme::ACCENT);
                if axis == 0 { p.vline(q.x, r.y_range(), l); } else { p.hline(r.x_range(), q.y, l); }
            }
        }
        self.overlays(ui, &p, r, ppp);
        self.cursor_overlay(ui, &resp, &p, r, ppp);
        if self.rulers { rulers(ui, &p, r, &self.docs[self.cur], ppp) }
    }

    /// Follows view commands, gliding to the new place unless motion is off.
    fn view(&mut self, ctx: &egui::Context, r: Rect, ppp: f32) {
        let (motion, now) = (self.motion(), self.time);
        let mut jump = std::mem::take(&mut self.glide);
        let s = &mut self.docs[self.cur];
        let shown = (s.zoom, s.pan);
        // Commands build on where the view is heading.
        let old = s.glide.take();
        if let Some(g) = &old { (s.zoom, s.pan) = g.to }
        if s.fit { s.fit_to(r, ppp, 1.0) }
        if let Act::ZoomTo(f) = self.act { self.act = Act::None; let z = if f == 0.0 { 1.0 } else { s.zoom * f }; s.zoom_at(r, ppp, r.center(), z); jump = true }
        if let Some((c, z)) = self.zoom_req.take() {
            let zoom = match z { Err(f) => s.zoom * f, Ok(d) => (r.width() * ppp / d[0].max(1.0)).min(r.height() * ppp / d[1].max(1.0)) };
            let at = s.to_screen(r, ppp, c);
            s.zoom_at(r, ppp, at, zoom);
            if z.is_ok() { let at = s.to_screen(r, ppp, c); s.pan += r.center() - at }
            jump = true;
        }
        let to = (s.zoom, s.pan);
        s.glide = if jump { (motion && to != shown).then_some(super::state::Glide { from: shown, to, at: now }) } else { old.map(|g| super::state::Glide { to, ..g }) };
        if let Some(g) = &s.glide {
            let t = theme::ease(((now - g.at) / 0.22) as f32);
            if t >= 1.0 { s.glide = None; return }
            let ((za, pa), (zb, pb)) = (g.from, g.to);
            let z = za * (zb / za).powf(t);
            // Panning in step with the zoom keeps one point of the image still.
            s.pan = pa + (pb - pa) * if (zb / za - 1.0).abs() > 0.001 { (z - za) / (zb - za) } else { t };
            s.zoom = z;
            ctx.request_repaint();
        }
    }
    fn input(&mut self, ui: &Ui, resp: &egui::Response, r: Rect, ppp: f32) {
        let ctx = ui.ctx().clone();
        let (mods, space, hover) = ctx.input(|i| (i.modifiers, i.key_down(egui::Key::Space), i.pointer.latest_pos()));
        let over_us = resp.contains_pointer() || resp.dragged();
        if self.dialog.is_some() { return self.view_input(&ctx, resp, r, ppp, hover) }
        if self.docs[self.cur].playing() && matches!(self.act, Act::None) {
            // Clicking the image stops playback instead of painting on a hidden frame.
            if resp.contains_pointer() && ctx.input(|i| i.pointer.any_pressed()) && !ctx.input(|i| i.pointer.middle_down()) { self.docs[self.cur].stop(); self.act = Act::Pan }
            return self.view_input(&ctx, resp, r, ppp, hover);
        }
        for e in ctx.input(|i| i.events.clone()) {
            if matches!(e, egui::Event::PointerMoved(_)) { self.touch = false }
            if let egui::Event::Touch { force, phase, .. } = e { self.touch = true; self.pressure = if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel) { 1.0 } else { force.unwrap_or(1.0).clamp(0.02, 1.0) } }
        }
        self.cursor = hover.filter(|_| over_us).map(|q| self.docs[self.cur].to_doc(r, ppp, q));
        if self.pinch(&ctx, resp, r, ppp) { return }
        self.view_input(&ctx, resp, r, ppp, hover);
        // A lifted finger has no position, so finish with the last known one.
        let running = !matches!(self.act, Act::None) || self.held.is_some();
        let Some(q) = hover.or(self.last_ptr.filter(|_| running)) else { return };
        self.last_ptr = Some(q);
        let mut mods = mods;
        if self.distort && self.transform.is_some() { mods.command = true }
        let s = &self.docs[self.cur];
        let d = s.to_doc(r, ppp, q);
        let pan = space || self.tool == Tool::Hand || ctx.input(|i| i.pointer.middle_down());
        // Rulers hand out guide lines.
        if self.rulers && resp.contains_pointer() && matches!(self.act, Act::None) && self.held.is_none() && self.transform.is_none() && ctx.input(|i| i.pointer.primary_pressed()) {
            let wide = if self.touch { RULER + 8.0 } else { RULER };
            let axis = match (q.x < r.left() + wide, q.y < r.top() + wide) { (true, false) => Some(0), (false, true) => Some(1), _ => None };
            if let Some(axis) = axis && let Some(s) = self.ds() {
                s.flush();
                s.doc.guides[axis].push(d[axis].round());
                let i = s.doc.guides[axis].len() - 1;
                self.act = Act::Guide { axis, i };
                ctx.request_repaint();
                return;
            }
        }
        let pressed = resp.contains_pointer() && ctx.input(|i| i.pointer.primary_pressed() || i.pointer.button_pressed(PointerButton::Middle));
        let released = ctx.input(|i| i.pointer.any_released());
        if let Some((p, t)) = self.held {
            // Wait a moment in case a second finger lands and this becomes a pinch.
            if self.time - t > 0.08 || released || len(sub(p, d)) * self.docs[self.cur].scale(ppp) > 8.0 { self.held = None; if pan { self.act = Act::Pan } else { self.press(&ctx, p, mods, false) } } else { ctx.request_repaint(); return }
        }
        if pressed && self.touch && matches!(self.act, Act::None) {
            ctx.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) });
            if let Some(s) = self.ds() { s.flush() }
            self.held = Some((d, self.time));
            ctx.request_repaint();
        } else if pressed && matches!(self.act, Act::None) {
            ctx.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) });
            if let Some(s) = self.ds() { s.flush() }
            if pan { self.act = Act::Pan } else { self.press(&ctx, d, mods, resp.double_clicked()) }
        }
        if resp.double_clicked() && self.poly.len() > 2 { self.close_poly() }
        if resp.secondary_clicked() && self.tool == Tool::Clone { self.say("Hold Alt and click to set the clone source") }
        if !matches!(self.act, Act::None) {
            // Replay every pointer position so quick strokes stay round.
            let path: Vec<P> = if matches!(self.act, Act::Stroke(_) | Act::Lasso(_)) { ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::PointerMoved(q) = e { Some(*q) } else { None }).collect::<Vec<_>>()).into_iter().map(|q| self.docs[self.cur].to_doc(r, ppp, q)).collect() } else { vec![d] };
            let delta = ctx.input(|i| i.pointer.delta());
            if matches!(self.act, Act::Pan) { let s = &mut self.docs[self.cur]; s.pan += delta; (s.fit, s.glide) = (false, None) } else { for q in path { self.drag(q, mods) } }
            if released && let Act::Guide { axis, i } = self.act {
                self.act = Act::None;
                // Taken off the image or back to the ruler, it goes.
                let ruler = if self.rulers { RULER } else { 0.0 };
                let off = if axis == 0 { q.x < r.left() + ruler } else { q.y < r.top() + ruler } || !r.contains(q);
                let s = &mut self.docs[self.cur];
                let at = s.doc.guides[axis][i];
                if off || at < 0.0 || at > [s.doc.w, s.doc.h][axis] as f32 { s.doc.guides[axis].remove(i); }
                if s.hist[s.idx].1.guides != s.doc.guides { s.commit("Guide line") }
            } else if released { self.release(mods) }
            ctx.request_repaint();
        }
    }
    /// Two-finger pan and zoom. Returns true while a gesture owns the touch input.
    fn pinch(&mut self, ctx: &egui::Context, resp: &egui::Response, r: Rect, ppp: f32) -> bool {
        if let Some(t) = ctx.multi_touch() {
            if !self.gesture && !(resp.contains_pointer() || resp.dragged() || r.contains(t.center_pos)) { return false }
            if !self.gesture {
                self.gesture = true;
                self.held = None;
                // Undo whatever the first finger had begun.
                match std::mem::replace(&mut self.act, Act::None) {
                    Act::Transform { quad, .. } => { if let Some(t) = &mut self.transform { t.quad = quad } self.preview_transform(false) }
                    Act::Guide { .. } | Act::Stroke(_) | Act::Move { .. } | Act::MovePixels { .. } => self.docs[self.cur].revert_live(),
                    Act::Crop { orig, .. } => self.crop = Some(orig),
                    _ => {}
                }
            }
            let s = &mut self.docs[self.cur];
            s.pan += t.translation_delta;
            s.zoom_at(r, ppp, t.center_pos, s.zoom * t.zoom_delta);
            return true;
        }
        if self.gesture && !ctx.input(|i| i.any_touches() || i.pointer.any_down()) { self.gesture = false; return true }
        self.gesture
    }
    fn view_input(&mut self, ctx: &egui::Context, resp: &egui::Response, r: Rect, ppp: f32, hover: Option<Pos2>) {
        if !resp.contains_pointer() { return }
        let (scroll, zoom, alt) = ctx.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.alt));
        let s = &mut self.docs[self.cur];
        let at = hover.unwrap_or(r.center());
        if zoom != 1.0 { s.zoom_at(r, ppp, at, s.zoom * zoom) }
        else if alt && scroll != egui::Vec2::ZERO { s.zoom_at(r, ppp, at, s.zoom * ((scroll.x + scroll.y) / 200.0).exp()) }
        else if scroll != egui::Vec2::ZERO { s.pan += scroll; (s.fit, s.glide) = (false, None) }
    }
    fn sample_color(&mut self, d: P, to_bg: bool) {
        if let Some(c) = self.docs[self.cur].pixel(d[0].floor() as i32, d[1].floor() as i32).filter(|c| c[3] > 0) {
            let c = [c[0], c[1], c[2]].map(|v| v as f32 / 255.0);
            if to_bg { self.bg = c } else { self.fg = c }
        }
    }
    /// How close a click or touch must be to grab a handle, in screen pixels.
    fn reach(&self) -> f32 { if self.touch { 26.0 * self.ppp } else { 9.0 } }
    fn hit_transform(&self, d: P) -> Handle {
        let Some(t) = &self.transform else { return Handle::Move };
        let tol = self.reach() / self.docs[self.cur].zoom.max(0.01);
        let q = &t.quad;
        for i in 0..4 { if len(sub(q[i], d)) < tol { return Handle::Corner(i) } }
        for i in 0..4 { if len(sub(mid(q[i], q[(i + 1) % 4]), d)) < tol { return Handle::Edge(i) } }
        let side = |a: P, b: P| (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]) > 0.0;
        let s: Vec<bool> = (0..4).map(|i| side(q[i], q[(i + 1) % 4])).collect();
        if s.iter().all(|v| *v == s[0]) { Handle::Move } else { Handle::Rotate }
    }
    fn press(&mut self, ctx: &egui::Context, d: P, m: egui::Modifiers, _double: bool) {
        if self.transform.is_some() { let h = self.hit_transform(d); let quad = self.transform.as_ref().map(|t| t.quad).unwrap_or_default(); self.act = Act::Transform { h, start: d, quad }; return }
        let (w, h) = { let s = &self.docs[self.cur].doc; (s.w as i32, s.h as i32) };
        // Existing guide lines are moved with the move tool.
        if self.tool == Tool::Move && !m.alt {
            let near = if self.touch { 12.0 } else { 4.0 } * self.ppp / self.docs[self.cur].zoom.max(0.01);
            let hit = |a: usize| self.docs[self.cur].doc.guides[a].iter().position(|g| (g - d[a]).abs() <= near);
            if let Some((axis, i)) = (0..2).find_map(|a| hit(a).map(|i| (a, i))) { self.act = Act::Guide { axis, i }; return }
        }
        let (x, y) = (d[0].floor() as i32, d[1].floor() as i32);
        let on_line = if self.tool.is_shape() || matches!(self.tool, Tool::Marquee | Tool::Ellipse | Tool::Crop) { self.snap_point(d, m) } else { d };
        let inside = x >= 0 && y >= 0 && x < w && y < h;
        let t = self.tool;
        if t.is_select() { self.how = match (m.shift, m.alt) { (true, true) => Combine::Intersect, (true, _) => Combine::Add, (_, true) => Combine::Subtract, _ => self.opts.combine } }
        if m.alt && matches!(t, Tool::Brush | Tool::Pencil | Tool::Bucket | Tool::Gradient) { return self.sample_color(d, false) }
        match t {
            Tool::Hand => self.act = Act::Pan,
            Tool::Zoom => self.act = Act::Drag { a: d, b: d },
            Tool::Eyedropper => { self.sample_color(d, m.alt); self.act = Act::Drag { a: d, b: d } }
            Tool::Marquee | Tool::Ellipse | Tool::Gradient => self.act = Act::Drag { a: on_line, b: on_line },
            _ if t.is_shape() => self.act = Act::Drag { a: on_line, b: on_line },
            Tool::Lasso => self.act = Act::Lasso(vec![d]),
            Tool::PolyLasso => { let tol = self.reach() / self.docs[self.cur].zoom; if self.poly.len() > 2 && len(sub(self.poly[0], d)) < tol { self.close_poly() } else { self.poly.push(d) } }
            Tool::Wand if inside => { let px = self.source_px(); let m = Mask::wand(&px, w, h, x, y, self.opts.tolerance as i32, self.opts.contiguous); self.combine(m) }
            Tool::Quick if inside => { self.act = Act::Quick(Mask::new(w, h, 0)); self.drag(d, m) }
            Tool::Bucket if inside => self.bucket(x, y),
            Tool::Crop => {
                let tol = self.reach() / self.docs[self.cur].zoom;
                let c = self.crop.unwrap_or([0.0, 0.0, w as f32, h as f32]);
                let e = [if (d[0] - c[0]).abs() < tol { -1 } else if (d[0] - c[2]).abs() < tol { 1 } else { 0 }, if (d[1] - c[1]).abs() < tol { -1 } else if (d[1] - c[3]).abs() < tol { 1 } else { 0 }];
                let hit = d[0] > c[0] - tol && d[0] < c[2] + tol && d[1] > c[1] - tol && d[1] < c[3] + tol;
                if hit && (self.crop.is_some() || e != [0, 0]) { self.crop = Some(c); self.act = Act::Crop { edge: e, start: d, orig: c } } else { let d = on_line; self.crop = Some([d[0], d[1], d[0], d[1]]); self.act = Act::Crop { edge: [2, 2], start: d, orig: [d[0], d[1], d[0], d[1]] } }
            }
            Tool::Move => self.press_move(d, m),
            Tool::Text => {
                let s = &mut self.docs[self.cur];
                s.refresh();
                let hit = s.doc.hit(x, y).filter(|i| s.doc.layer(*i).is_some_and(|l| matches!(l.kind, LayerKind::Text(_))));
                if let Some(i) = hit { s.doc.active = i } else {
                    let t = TextData { text: "Text".into(), color: self.fg, ..self.opts.text.clone() };
                    let mut l = Layer::new("Text", LayerKind::Text(t.clone()));
                    (l.ox, l.oy) = (x, y - (t.size * 0.6) as i32);
                    s.doc.insert(l);
                    s.touch_all();
                    s.commit("Text layer");
                }
                self.focus_text = true;
            }
            Tool::Pen => self.press_pen(d, m),
            _ if t.is_brush() => {
                if matches!(t, Tool::Clone | Tool::Heal) && (m.alt || std::mem::take(&mut self.alt_once)) { self.clone_src = Some((self.docs[self.cur].key, d)); self.clone_delta = None; return self.say("Clone source set") }
                self.press_brush(ctx, d, m)
            }
            _ => {}
        }
    }
    fn press_move(&mut self, d: P, m: egui::Modifiers) {
        let auto = self.opts.auto_select != m.command;
        let s = &mut self.docs[self.cur];
        s.refresh();
        if auto && s.doc.sel.is_none() && let Some(i) = s.doc.hit(d[0].floor() as i32, d[1].floor() as i32) { s.doc.active = i }
        let sel = s.doc.sel.clone();
        let Some(l) = s.doc.active() else { return };
        if l.lock_pos { return self.say("This layer's position is locked") }
        if let (Some(sel), LayerKind::Raster(px)) = (sel, &l.kind) {
            let (mut base, lift) = split(px, Some(&sel), l.ox, l.oy);
            if lift.content_bounds().is_empty() { return self.say("The selection is empty on this layer") }
            if m.alt { base = px.clone() }
            let from = edges(lift.content_bounds().shift(l.ox, l.oy));
            self.act = Act::MovePixels { base, lift, sel, start: d, done: [0, 0], from };
            return;
        }
        if m.alt { let a = s.doc.active; s.doc.duplicate(a); }
        let from = s.doc.active().map(|l| edges(l.bounds())).unwrap_or_default();
        self.act = Act::Move { id: s.doc.active, start: d, done: [0, 0], from };
    }
    fn press_pen(&mut self, d: P, m: egui::Modifiers) {
        let tol = self.reach() / self.docs[self.cur].zoom;
        if self.pen_closed || m.command {
            if let Some(i) = self.pen.iter().position(|a| len(sub(a.p, d)) < tol) { self.act = Act::Pen { i: i + 10000 } } else if self.pen_closed { self.pen.clear(); self.pen_closed = false }
            if !self.pen.is_empty() || m.command { return }
        }
        if self.pen.len() > 1 && len(sub(self.pen[0].p, d)) < tol { self.pen_closed = true; return }
        self.pen.push(Anchor { p: d, a: d, b: d });
        self.act = Act::Pen { i: self.pen.len() - 1 };
    }
    fn press_brush(&mut self, _ctx: &egui::Context, d: P, m: egui::Modifiers) {
        let mut b = self.brush().clone();
        if !(0.01..=1.0).contains(&b.spacing) { b.spacing = 0.1 }
        let key = self.docs[self.cur].key;
        let mut source = None;
        let mut delta = || -> Option<[i32; 2]> {
            let (_, o) = self.clone_src.filter(|c| c.0 == key)?;
            Some(*self.clone_delta.get_or_insert([(o[0] - d[0]).round() as i32, (o[1] - d[1]).round() as i32]))
        };
        let op = match self.tool {
            Tool::Brush => Op::Paint(self.fg), Tool::Pencil => Op::Pencil(self.fg), Tool::Eraser => Op::Erase, Tool::SpotHeal => Op::SpotHeal, Tool::Smudge => Op::Smudge, Tool::Blur => Op::Blur, Tool::Sharpen => Op::Sharpen, Tool::Dodge => Op::Dodge, Tool::Burn => Op::Burn, Tool::Sponge => Op::Saturate(self.opts.sponge_up),
            _ => match delta() { Some([x, y]) => if self.tool == Tool::Clone { Op::Clone(x, y) } else { Op::Heal(x, y) }, None => return self.say("Choose Set source, then tap the spot to copy from (or Alt+click)") },
        };
        let s = &mut self.docs[self.cur];
        if matches!(op, Op::Clone(..) | Op::Heal(..)) && self.opts.all_layers { s.refresh(); source = Some((TileMap::from_vec(s.doc.rect(), &s.comp, [0; 4]), 0, 0)) }
        match Stroke::new(&s.doc, op, b, s.edit_mask, source) {
            Ok(mut st) => {
                st.mirror = self.opts.mirror;
                let pr = self.pressure;
                let mut r = IRect::EMPTY;
                if m.shift && let Some((k, q)) = self.last_stroke && k == key { r = st.to(&mut s.doc, q, pr); r = r.union(&st.line_to(&mut s.doc, d, pr)) } else { r = r.union(&st.to(&mut s.doc, d, pr)) }
                s.touch_layer(r);
                self.act = Act::Stroke(Box::new(st));
                self.last_stroke = Some((key, d));
            }
            Err(e) => self.say(e),
        }
    }
    fn source_px(&mut self) -> Vec<[u8; 4]> {
        let all = self.opts.all_layers;
        let s = &mut self.docs[self.cur];
        s.refresh();
        match s.doc.active() { Some(l) if !all => l.pixels().read(s.doc.rect().shift(-l.ox, -l.oy)), _ => s.comp.clone() }
    }
    fn bucket(&mut self, x: i32, y: i32) {
        let px = self.source_px();
        let (c, tol, cont, op) = (self.fg, self.opts.tolerance as i32, self.opts.contiguous, self.opts.opacity);
        let s = &mut self.docs[self.cur];
        let mut m = Mask::wand(&px, s.doc.w as i32, s.doc.h as i32, x, y, tol, cont);
        if op < 1.0 { m.data.iter_mut().for_each(|v| *v = (*v as f32 * op) as u8) }
        let old = s.doc.sel.take();
        let Some(m) = Mask::combine(old.as_deref(), m, if old.is_some() { Combine::Intersect } else { Combine::New }) else { s.doc.sel = old; return };
        s.doc.sel = Some(Arc::new(m));
        let before = s.idx;
        let n = s.hist.len();
        self.fill(Some(c), "Paint bucket");
        // The fill region was only a stand-in; put the user's selection back.
        let s = &mut self.docs[self.cur];
        s.doc.sel = old.clone();
        if s.idx != before || s.hist.len() != n { let i = s.idx; s.hist[i].1.sel = old }
    }
    fn drag(&mut self, d: P, m: egui::Modifiers) {
        let pr = self.pressure;
        let size = self.brush_size();
        // Where the pointer counts as being, so that what it carries stops at lines.
        let d = match &self.act {
            Act::Move { start, from, .. } | Act::MovePixels { start, from, .. } => add(*start, self.snap_box(*from, sub(d, *start), m)),
            Act::Transform { h: Handle::Move, start, quad } => {
                let f = |i: usize, k: fn(f32, f32) -> f32| quad.iter().map(|p| p[i]).reduce(k).unwrap_or(0.0);
                add(*start, self.snap_box([f(0, f32::min), f(1, f32::min), f(0, f32::max), f(1, f32::max)], sub(d, *start), m))
            }
            Act::Drag { .. } if self.tool.is_shape() || matches!(self.tool, Tool::Marquee | Tool::Ellipse) => self.snap_point(d, m),
            Act::Crop { edge: [0, 0], start, orig } => add(*start, self.snap_box(*orig, sub(d, *start), m)),
            Act::Crop { edge: [2, 2], .. } => self.snap_point(d, m),
            Act::Crop { edge, start, orig } => {
                // The edge itself stops, not the pointer that holds it.
                let at = [0, 1].map(|a| match edge[a] { -1 => orig[a], 1 => orig[a + 2], _ => start[a] });
                sub(add(self.snap_point(sub(add(at, d), *start), m), *start), at)
            }
            _ => d,
        };
        match &mut self.act {
            Act::Guide { axis, i } => { let (axis, i) = (*axis, *i); if let Some(g) = self.docs[self.cur].doc.guides[axis].get_mut(i) { *g = d[axis].round() } }
            Act::Stroke(st) => { let s = &mut self.docs[self.cur]; let r = st.to(&mut s.doc, d, pr); s.touch_layer(r); self.last_stroke = Some((s.key, d)) }
            Act::Drag { a, b } => {
                *b = d;
                if m.shift {
                    let v = sub(d, *a);
                    if matches!(self.tool, Tool::Gradient | Tool::Line) { let t = (v[1].atan2(v[0]) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4; *b = add(*a, [t.cos() * len(v), t.sin() * len(v)]) }
                    else if self.tool != Tool::Zoom { let k = v[0].abs().max(v[1].abs()); *b = add(*a, [k * v[0].signum(), k * v[1].signum()]) }
                }
                if self.tool == Tool::Eyedropper { self.sample_color(d, m.alt) }
            }
            Act::Lasso(v) => if v.last().is_none_or(|l| len(sub(*l, d)) > 0.5) { v.push(d) },
            Act::Quick(q) => { let s = &self.docs[self.cur]; quick(&s.comp, q, d, size) }
            Act::Move { id, start, done, .. } => {
                let mut v = sub(d, *start);
                if m.shift { if v[0].abs() > v[1].abs() { v[1] = 0.0 } else { v[0] = 0.0 } }
                let n = [v[0].round() as i32, v[1].round() as i32];
                if n != *done { let s = &mut self.docs[self.cur]; if let Some(l) = s.doc.layer_mut(*id) { l.translate(n[0] - done[0], n[1] - done[1]) } *done = n; s.touch_all() }
            }
            Act::MovePixels { base, lift, sel, start, done, .. } => {
                let v = sub(d, *start);
                let n = [v[0].round() as i32, v[1].round() as i32];
                if n == *done { return }
                *done = n;
                let b = lift.content_bounds();
                let moved = TileMap::from_vec(b.shift(n[0], n[1]), &lift.read(b), [0; 4]);
                let px = merge(base, &moved);
                let s = &mut self.docs[self.cur];
                if let Some(l) = s.doc.active_mut() { l.kind = LayerKind::Raster(px) }
                let o = sel.clone();
                s.doc.sel = Mask::from_fn(o.w, o.h, |x, y| o.get(x - n[0], y - n[1])).some().map(Arc::new);
                s.touch_all();
            }
            Act::Transform { h, start, quad } => { let (h, a, q) = (*h, *start, *quad); if let Some(t) = &mut self.transform { t.drag(h, &q, a, d, m) } self.preview_transform(false) }
            Act::Crop { edge, start, orig } => {
                let v = sub(d, *start);
                let mut c = *orig;
                match edge {
                    [0, 0] => c = [c[0] + v[0], c[1] + v[1], c[2] + v[0], c[3] + v[1]],
                    [2, 2] => c = [start[0].min(d[0]), start[1].min(d[1]), start[0].max(d[0]), start[1].max(d[1])],
                    _ => { if edge[0] < 0 { c[0] = (c[0] + v[0]).min(c[2] - 1.0) } if edge[0] > 0 { c[2] = (c[2] + v[0]).max(c[0] + 1.0) } if edge[1] < 0 { c[1] = (c[1] + v[1]).min(c[3] - 1.0) } if edge[1] > 0 { c[3] = (c[3] + v[1]).max(c[1] + 1.0) } }
                }
                let ratio = [0.0, 1.0, 1.5, 4.0 / 3.0, 16.0 / 9.0, 0.8, 9.0 / 16.0][self.opts.crop_ratio.min(6)];
                if ratio > 0.0 && *edge != [0, 0] {
                    // Width leads, except when only a horizontal edge is dragged.
                    if edge[0] == 0 { c[2] = c[0] + (c[3] - c[1]) * ratio } else if edge[1] < 0 || (*edge == [2, 2] && d[1] < start[1]) { c[1] = c[3] - (c[2] - c[0]) / ratio } else { c[3] = c[1] + (c[2] - c[0]) / ratio }
                }
                self.crop = Some(c.map(f32::round));
            }
            Act::Pen { i } => {
                let i = *i;
                if i >= 10000 { if let Some(a) = self.pen.get_mut(i - 10000) { let v = sub(d, a.p); *a = Anchor { p: d, a: add(a.a, v), b: add(a.b, v) } } }
                else if let Some(a) = self.pen.get_mut(i) { a.b = d; if !m.alt { a.a = sub(add(a.p, a.p), d) } }
            }
            _ => {}
        }
    }
    fn release(&mut self, m: egui::Modifiers) {
        match std::mem::replace(&mut self.act, Act::None) {
            Act::Stroke(st) => {
                let s = &mut self.docs[self.cur];
                let r = st.finish(&mut s.doc);
                s.touch_all();
                match r { Ok(_) => s.commit(self.tool.info().0), Err(e) => { s.revert_live(); self.say(e) } }
            }
            Act::Drag { a, b } => self.release_drag(a, b, m),
            Act::Lasso(v) => if v.len() > 2 { let s = &self.docs[self.cur].doc; let q = Mask::polygon(s.w as i32, s.h as i32, &v); self.combine(q) } else if self.how == Combine::New { self.set_sel(None, "Deselect") },
            Act::Quick(q) => { let how = if self.how == Combine::Subtract { Combine::Subtract } else { Combine::Add }; self.how = how; self.combine(q.smooth(1.0)) }
            Act::Move { id, done, .. } => { let s = &mut self.docs[self.cur]; if done != [0, 0] { s.doc.moved(id, done[0], done[1]); s.commit("Move") } else if m.alt { s.revert_live() } }
            Act::MovePixels { done, .. } => if done != [0, 0] { self.docs[self.cur].commit("Move pixels") },
            Act::Crop { .. } => if self.crop.is_some_and(|c| c[2] - c[0] < 1.0 || c[3] - c[1] < 1.0) { self.crop = None },
            _ => {}
        }
    }
    fn release_drag(&mut self, a: P, b: P, m: egui::Modifiers) {
        let small = len(sub(a, b)) < 2.0 / self.docs[self.cur].zoom.max(0.05);
        let (w, h) = { let s = &self.docs[self.cur].doc; (s.w as i32, s.h as i32) };
        // Shift and Alt are only shape constraints when they were not used to combine selections.
        match self.tool {
            Tool::Marquee | Tool::Ellipse => {
                if small { if self.how == Combine::New && self.docs[self.cur].doc.sel.is_some() { self.set_sel(None, "Deselect") } return }
                let q = if self.tool == Tool::Marquee { Mask::rect(w, h, a[0], a[1], b[0], b[1]) } else { Mask::ellipse(w, h, a[0], a[1], b[0], b[1]) };
                self.combine(q);
            }
            Tool::Zoom => { let f = if small { if m.alt { 0.5 } else { 2.0 } } else { 0.0 }; self.zoom_req = Some((mid(a, b), if f > 0.0 { Err(f) } else { Ok([(a[0] - b[0]).abs(), (a[1] - b[1]).abs()]) })) }
            Tool::Gradient if !small => self.gradient(a, b),
            t if t.is_shape() && !small => {
                let (k, n) = match t { Tool::RectShape => (ShapeKind::Rect, "Rectangle"), Tool::OvalShape => (ShapeKind::Ellipse, "Ellipse"), Tool::Polygon => (ShapeKind::Polygon, "Polygon"), Tool::Star => (ShapeKind::Star, "Star"), _ => (ShapeKind::Line, "Line") };
                let r = |p: P| if k == ShapeKind::Line { p } else { p.map(f32::round) };
                let d = self.shape(k, r(a), r(b));
                self.insert_shape(d, n);
            }
            _ => {}
        }
    }
    fn gradient(&mut self, a: P, b: P) {
        let o = &self.opts;
        let mut g = if o.grad_from_colors { let (f, k) = (self.fg, self.bg); crate::engine::params::Gradient::two([f[0], f[1], f[2], 1.0], [k[0], k[1], k[2], 1.0]) } else { o.gradient.clone() };
        if o.grad_reverse { g = g.reversed() }
        let (kind, op) = (o.grad_type, o.opacity);
        let lut: Vec<[f32; 4]> = (0..=1024).map(|i| g.sample(i as f32 / 1024.0)).collect();
        let v = sub(b, a);
        let l2 = (v[0] * v[0] + v[1] * v[1]).max(1e-6);
        let at = move |x: f32, y: f32| {
            let d = [x - a[0], y - a[1]];
            let t = (d[0] * v[0] + d[1] * v[1]) / l2;
            match kind { 0 => t, 1 => len(d) / l2.sqrt(), 2 => ((d[1].atan2(d[0]) - v[1].atan2(v[0])) / std::f32::consts::TAU).rem_euclid(1.0), 3 => t.abs(), _ => t.abs() + ((d[0] * v[1] - d[1] * v[0]) / l2).abs() }
        };
        let s = &mut self.docs[self.cur];
        let (sel, canvas, on_mask) = (s.doc.sel.clone(), s.doc.rect(), s.edit_mask);
        let Some(l) = s.doc.active_mut() else { return };
        let (ox, oy, lock) = (l.ox, l.oy, l.lock_alpha);
        if l.lock_pixels { return self.say("This layer's pixels are locked") }
        let col = |x: i32, y: i32| {
            // Half a level of noise hides banding.
            let c = lut[(at((x + ox) as f32 + 0.5, (y + oy) as f32 + 0.5).clamp(0.0, 1.0) * 1024.0) as usize];
            let n = (compose::noise(x, y) - 0.5) / 255.0;
            let k = sel.as_ref().map_or(1.0, |m| m.get(x + ox, y + oy) as f32 / 255.0);
            ([c[0] + n, c[1] + n, c[2] + n].map(|v| v.clamp(0.0, 1.0)), c[3] * op * k)
        };
        let r = canvas.shift(-ox, -oy);
        if on_mask && let Some(m) = &mut l.mask {
            m.map.map_rect(r, |x, y, v| { let (c, a) = col(x, y); let v = v as f32 / 255.0; to8(v + (crate::engine::blend::lum(c) - v) * a) });
        } else if let Some(px) = l.raster_mut() {
            px.map_rect(r, |x, y, p| { let (c, a) = col(x, y); let mut q = premul(p); over(&mut q, c, if lock && p[3] == 0 { 0.0 } else { a }, BlendMode::Normal); let mut o = unpremul(q); if lock { o[3] = p[3] } o });
            px.trim();
        } else { return self.say("Gradients need a pixel layer or a mask") }
        s.touch_all();
        s.commit("Gradient");
    }
    fn brush_size(&self) -> f32 { self.prefs.brushes.get(&if self.tool == Tool::Quick { Tool::Quick } else { self.tool }).map_or(30.0, |b| b.size) }

    fn overlays(&mut self, ui: &Ui, p: &egui::Painter, r: Rect, ppp: f32) {
        if self.zoom_req.is_some() { ui.ctx().request_repaint() }
        let time = ui.input(|i| i.time);
        let s = &mut self.docs[self.cur];
        // Marching ants.
        if let Some(m) = s.doc.sel.clone() {
            let key = Arc::as_ptr(&m) as usize;
            if s.outline.as_ref().is_none_or(|o| o.0 != key) { s.outline = Some((key, m.outline())) }
            if let Some((_, v)) = &s.outline { ants(p, r, v, |q| s.to_screen(r, ppp, q), (time * 12.0) as f32) }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(90));
        } else { s.outline = None }
        let s = &self.docs[self.cur];
        let to = |q: P| s.to_screen(r, ppp, q);
        let dual = |v: Vec<Pos2>| { p.add(Shape::line(v.clone(), Line::new(2.5, Color32::from_black_alpha(140)))); p.add(Shape::line(v, Line::new(1.0, Color32::WHITE))); };
        let knob = |q: Pos2| { p.rect(Rect::from_center_size(q, vec2(8.0, 8.0)), 1.0, Color32::WHITE, Line::new(1.0, theme::ACCENT.gamma_multiply(0.8)), egui::StrokeKind::Outside); };
        match &self.act {
            Act::Drag { a, b } if self.tool != Tool::Eyedropper => {
                let (a, b) = (*a, *b);
                match self.tool {
                    Tool::Gradient | Tool::Line => { dual(vec![to(a), to(b)]); knob(to(a)); knob(to(b)) }
                    Tool::Ellipse | Tool::OvalShape => dual((0..=64).map(|i| { let t = i as f32 / 64.0 * std::f32::consts::TAU; let c = mid(a, b); to([c[0] + (b[0] - a[0]) / 2.0 * t.cos(), c[1] + (b[1] - a[1]) / 2.0 * t.sin()]) }).collect()),
                    _ => dual([a, [b[0], a[1]], b, [a[0], b[1]], a].map(to).to_vec()),
                }
                p.text(to(b) + vec2(14.0, 14.0), egui::Align2::LEFT_TOP, format!("{:.0} × {:.0}", (b[0] - a[0]).abs(), (b[1] - a[1]).abs()), egui::FontId::proportional(12.0), Color32::WHITE);
            }
            Act::Lasso(v) => dual(v.iter().map(|q| to(*q)).collect()),
            Act::Quick(m) => { let v = m.outline(); ants(p, r, &v, &to, 0.0) }
            _ => {}
        }
        if !self.poly.is_empty() { let mut v: Vec<Pos2> = self.poly.iter().map(|q| to(*q)).collect(); if let Some(c) = self.cursor { v.push(to(c)) } dual(v); knob(to(self.poly[0])) }
        if !self.pen.is_empty() && self.tool == Tool::Pen {
            let mut v = vec![];
            let n = self.pen.len();
            for i in 0..if self.pen_closed { n } else { n - 1 } {
                let (a, b) = (&self.pen[i], &self.pen[(i + 1) % n]);
                for k in 0..=24 { let t = k as f32 / 24.0; let u = 1.0 - t; v.push(to(std::array::from_fn(|c| u * u * u * a.p[c] + 3.0 * u * u * t * a.b[c] + 3.0 * u * t * t * b.a[c] + t * t * t * b.p[c]))) }
            }
            dual(v);
            for a in &self.pen { for h in [a.a, a.b] { if h != a.p { p.line_segment([to(a.p), to(h)], Line::new(1.0, theme::ACCENT)); p.circle_filled(to(h), 3.0, theme::ACCENT); } } knob(to(a.p)) }
        }
        if self.tool == Tool::Crop {
            let c = self.crop.unwrap_or([0.0, 0.0, s.doc.w as f32, s.doc.h as f32]);
            let q = Rect::from_min_max(to([c[0], c[1]]), to([c[2], c[3]]));
            let sh = Color32::from_black_alpha(150);
            if self.crop.is_some() { for b in [Rect::from_min_max(r.min, pos2(r.max.x, q.min.y)), Rect::from_min_max(pos2(r.min.x, q.max.y), r.max), Rect::from_min_max(pos2(r.min.x, q.min.y), pos2(q.min.x, q.max.y)), Rect::from_min_max(pos2(q.max.x, q.min.y), pos2(r.max.x, q.max.y))] { if b.is_positive() { p.rect_filled(b, 0.0, sh); } } }
            p.rect_stroke(q, 0.0, Line::new(1.5, Color32::WHITE), egui::StrokeKind::Middle);
            for i in 1..3 { let t = i as f32 / 3.0; let l = Line::new(0.7, Color32::from_white_alpha(110)); p.line_segment([q.min + vec2(q.width() * t, 0.0), pos2(q.min.x + q.width() * t, q.max.y)], l); p.line_segment([q.min + vec2(0.0, q.height() * t), pos2(q.max.x, q.min.y + q.height() * t)], l); }
            for x in [q.min.x, q.center().x, q.max.x] { for y in [q.min.y, q.center().y, q.max.y] { if pos2(x, y) != q.center() { knob(pos2(x, y)) } } }
        }
        if let Some(t) = &self.transform { let q = t.quad.map(to); dual(vec![q[0], q[1], q[2], q[3], q[0]]); for i in 0..4 { knob(q[i]); knob(q[i] + (q[(i + 1) % 4] - q[i]) / 2.0) } p.circle_stroke(to(center(&t.quad)), 4.0, Line::new(1.0, Color32::WHITE)); }
        if matches!(self.tool, Tool::Clone | Tool::Heal) && let Some((k, o)) = self.clone_src && k == s.key {
            let q = match (self.clone_delta, self.cursor, &self.act) { (Some(d), Some(c), Act::Stroke(_)) => to(add(c, [d[0] as f32, d[1] as f32])), _ => to(o) };
            for (a, b) in [(vec2(-7.0, 0.0), vec2(7.0, 0.0)), (vec2(0.0, -7.0), vec2(0.0, 7.0))] { p.line_segment([q + a, q + b], Line::new(3.0, Color32::BLACK)); p.line_segment([q + a, q + b], Line::new(1.0, Color32::WHITE)); }
        }
    }
    fn cursor_overlay(&mut self, ui: &Ui, resp: &egui::Response, p: &egui::Painter, _r: Rect, ppp: f32) {
        let Some(q) = resp.hover_pos().filter(|_| self.dialog.is_none()) else { return };
        let icon = if matches!(self.act, Act::Pan) { CursorIcon::Grabbing } else if ui.input(|i| i.key_down(egui::Key::Space)) || self.tool == Tool::Hand { CursorIcon::Grab } else if self.transform.is_some() {
            match self.cursor.map(|c| self.hit_transform(c)) { Some(Handle::Move) => CursorIcon::Move, Some(Handle::Rotate) => CursorIcon::Alias, Some(Handle::Corner(0 | 2)) => CursorIcon::ResizeNwSe, Some(Handle::Corner(_)) => CursorIcon::ResizeNeSw, Some(Handle::Edge(0 | 2)) => CursorIcon::ResizeVertical, _ => CursorIcon::ResizeHorizontal }
        } else {
            match self.tool {
                t if t.is_brush() || t == Tool::Quick => {
                    let d = self.brush().size * self.docs[self.cur].scale(ppp) / 2.0;
                    if self.touch && matches!(self.act, Act::None) { return }
                    if d > 2.5 { p.circle_stroke(q, d + 0.7, Line::new(1.0, Color32::from_black_alpha(170))); p.circle_stroke(q, d, Line::new(1.0, Color32::WHITE)); CursorIcon::None } else { CursorIcon::Crosshair }
                }
                Tool::Move => CursorIcon::Move, Tool::Text => CursorIcon::Text, Tool::Zoom => if ui.input(|i| i.modifiers.alt) { CursorIcon::ZoomOut } else { CursorIcon::ZoomIn }, _ => CursorIcon::Crosshair,
            }
        };
        ui.ctx().set_cursor_icon(icon);
    }
}

/// Separates pixels into those outside and inside a selection.
fn split(px: &Pixels, sel: Option<&Mask>, ox: i32, oy: i32) -> (Pixels, Pixels) {
    let Some(m) = sel else { return (Pixels::blank(), px.clone()) };
    let r = m.bounds().shift(-ox, -oy);
    let src = px.read(r);
    let part = |inside: bool| -> Vec<[u8; 4]> {
        src.iter().enumerate().map(|(i, p)| {
            let k = m.get(r.x0 + ox + i as i32 % r.w(), r.y0 + oy + i as i32 / r.w()) as u32;
            let a = ((p[3] as u32 * if inside { k } else { 255 - k } + 127) / 255) as u8;
            if a == 0 { [0; 4] } else { [p[0], p[1], p[2], a] }
        }).collect()
    };
    let mut base = px.clone();
    base.write(r, &part(false));
    (base, TileMap::from_vec(r, &part(true), [0; 4]))
}
fn merge(base: &Pixels, top: &Pixels) -> Pixels {
    if base.is_empty() { return top.clone() }
    let r = top.content_bounds();
    let v = top.read(r);
    let mut o = base.clone();
    let w = r.w();
    // Adding premultiplied values restores soft edges exactly when nothing moved.
    o.map_rect(r, |x, y, p| { let t = v[((y - r.y0) * w + x - r.x0) as usize]; if t[3] == 0 { return p } let mut q = premul(p); over(&mut q, [t[0], t[1], t[2]].map(|v| v as f32 / 255.0), t[3] as f32 / 255.0, BlendMode::Normal); unpremul(q) });
    o
}
/// Grows a selection from the brush area to similar neighbouring colours.
fn quick(px: &[[u8; 4]], m: &mut Mask, d: P, size: f32) {
    let r = (size / 2.0).max(1.0);
    let near = |x: i32, y: i32, k: f32| (x as f32 + 0.5 - d[0]).hypot(y as f32 + 0.5 - d[1]) <= k;
    let b = IRect::new((d[0] - r * 3.0) as i32, (d[1] - r * 3.0) as i32, (d[0] + r * 3.0) as i32 + 1, (d[1] + r * 3.0) as i32 + 1).intersect(&IRect::new(0, 0, m.w, m.h));
    if b.is_empty() { return }
    let (mut s, mut s2, mut n) = ([0f32; 3], 0.0, 0.0);
    let mut seeds = vec![];
    for y in b.y0..b.y1 { for x in b.x0..b.x1 { if near(x, y, r) { let p = px[(y * m.w + x) as usize]; for c in 0..3 { s[c] += p[c] as f32; s2 += (p[c] as f32).powi(2) } n += 1.0; seeds.push((x - b.x0, y - b.y0)) } } }
    if n == 0.0 { return }
    let mean = s.map(|v| v / n);
    let sd = (s2 / n - mean.iter().map(|v| v * v).sum::<f32>()).max(0.0).sqrt();
    let tol = (sd * 1.6).clamp(14.0, 90.0);
    let ok = |i: usize| { let (x, y) = (b.x0 + i as i32 % b.w(), b.y0 + i as i32 / b.w()); let p = px[(y * m.w + x) as usize]; near(x, y, r * 3.0) && (0..3).map(|c| (p[c] as f32 - mean[c]).powi(2)).sum::<f32>().sqrt() <= tol };
    let mut out = vec![0; b.len()];
    flood(b.w(), b.h(), seeds, ok, &mut out);
    for (i, v) in out.iter().enumerate() { if *v > 0 { m.data[((b.y0 + i as i32 / b.w()) * m.w + b.x0 + i as i32 % b.w()) as usize] = 255 } }
}
fn ants(p: &egui::Painter, r: Rect, v: &[[[i32; 2]; 2]], to: impl Fn(P) -> Pos2, phase: f32) {
    let mut out = vec![];
    for s in v {
        let [a, b] = s.map(|q| to([q[0] as f32, q[1] as f32]));
        let (a, b) = (a.max(r.min - vec2(2.0, 2.0)).min(r.max + vec2(2.0, 2.0)), b.max(r.min - vec2(2.0, 2.0)).min(r.max + vec2(2.0, 2.0)));
        if !r.expand(3.0).contains(a) && !r.expand(3.0).contains(b) || a == b { continue }
        out.push(Shape::line_segment([a, b], Line::new(1.0, Color32::WHITE)));
        // Dash phase follows position, so runs join into one moving pattern.
        let vert = (a.x - b.x).abs() < 0.01;
        let (s0, s1, k) = if vert { (a.y, b.y, a.x) } else { (a.x, b.x, a.y) };
        let mut t = ((s0 + k - phase) / 8.0).floor() * 8.0 - k + phase;
        while t < s1 {
            let (u, w) = (t.max(s0), (t + 4.0).min(s1));
            if w > u { out.push(Shape::line_segment(if vert { [pos2(k, u), pos2(k, w)] } else { [pos2(u, k), pos2(w, k)] }, Line::new(1.0, Color32::BLACK))) }
            t += 8.0;
        }
        if out.len() > 60000 { break }
    }
    p.extend(out);
}
/// Pixels of the image along the top and the left, with the place of the pointer.
const RULER: f32 = 18.0;
fn rulers(ui: &Ui, p: &egui::Painter, r: Rect, s: &super::state::DocState, ppp: f32) {
    const WIDE: f32 = RULER;
    let v = ui.visuals();
    let (line, font) = (Line::new(1.0, v.weak_text_color()), egui::FontId::proportional(9.5));
    // Numbers are at least this far apart: 1, 2, 5, 10, 20 and so on.
    let least = 56.0 / s.scale(ppp);
    let ten = 10f32.powf(least.log10().floor()).max(1.0);
    let step = [1.0, 2.0, 5.0, 10.0].map(|k| k * ten).into_iter().find(|n| *n >= least).unwrap_or(ten * 10.0);
    let mouse = ui.input(|i| i.pointer.hover_pos()).filter(|m| r.contains(*m));
    let (a, b) = (s.to_doc(r, ppp, r.min), s.to_doc(r, ppp, r.max));
    for axis in 0..2 {
        let strip = if axis == 0 { Rect::from_min_size(r.min, vec2(r.width(), WIDE)) } else { Rect::from_min_size(r.min, vec2(WIDE, r.height())) };
        p.rect_filled(strip, 0.0, v.panel_fill);
        let tick = |x: f32, long: f32, l: Line| if axis == 0 { p.vline(x, strip.bottom() - long..=strip.bottom(), l); } else { p.hline(strip.right() - long..=strip.right(), x, l); };
        let small = if step >= 5.0 { step / 5.0 } else { step };
        let first = (a[axis] / small).floor() as i64;
        let last = (b[axis] / small).ceil() as i64;
        let each = (step / small).round() as i64;
        for i in first..=last {
            let q = s.to_screen(r, ppp, [i as f32 * small; 2]);
            let at = if axis == 0 { q.x } else { q.y };
            if i.rem_euclid(each) != 0 { tick(at, 4.0, line); continue }
            tick(at, WIDE, line);
            let g = p.layout_no_wrap(format!("{}", i as f32 * small), font.clone(), v.text_color());
            if axis == 0 { p.galley(pos2(at + 3.0, strip.top() + 1.0), g, v.text_color()) }
            else { p.add(egui::epaint::TextShape::new(pos2(strip.left() + 1.0, at - 3.0), g, v.text_color()).with_angle(-std::f32::consts::FRAC_PI_2)); }
        }
        if let Some(m) = mouse { tick(if axis == 0 { m.x } else { m.y }, WIDE, Line::new(1.0, theme::ACCENT)) }
    }
    p.rect_filled(Rect::from_min_size(r.min, vec2(WIDE, WIDE)), 0.0, v.panel_fill);
}
fn grid(p: &egui::Painter, r: Rect, s: &super::state::DocState, ppp: f32, big: bool) {
    let step = if s.zoom >= 12.0 { 1 } else { let mut n = 16; while n as f32 * s.scale(ppp) < 14.0 { n *= 2 } n };
    if step > 1 && !big { return }
    let (a, b) = (s.to_doc(r, ppp, r.min), s.to_doc(r, ppp, r.max));
    let (w, h) = (s.doc.w as i32, s.doc.h as i32);
    let l = Line::new(0.5, if step == 1 { Color32::from_rgba_unmultiplied(128, 128, 128, 90) } else { Color32::from_rgba_unmultiplied(90, 170, 255, 110) });
    let (x0, x1, y0, y1) = ((a[0] as i32).max(0), (b[0] as i32 + 1).min(w), (a[1] as i32).max(0), (b[1] as i32 + 1).min(h));
    for x in (x0 / step * step..=x1).step_by(step as usize) { p.line_segment([s.to_screen(r, ppp, [x as f32, y0 as f32]), s.to_screen(r, ppp, [x as f32, y1 as f32])], l); }
    for y in (y0 / step * step..=y1).step_by(step as usize) { p.line_segment([s.to_screen(r, ppp, [x0 as f32, y as f32]), s.to_screen(r, ppp, [x1 as f32, y as f32])], l); }
}
