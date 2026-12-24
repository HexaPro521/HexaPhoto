//! The animation timeline, playback on the canvas and faint neighboring frames.
use super::cmd::Cmd;
use super::state::{DocState, shrink};
use super::{App, theme, widgets};
use crate::engine::anim::*;
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::HashMap;

/// Memory for the preview images of one playing animation.
const PLAY_BYTES: f64 = if crate::platform::DESKTOP { 256e6 } else { 96e6 };
#[derive(Default)]
pub struct Frames { rev: u64, pub keys: Vec<u64>, thumbs: HashMap<u64, TextureHandle>, big: HashMap<u64, TextureHandle>, step: u32, last: usize }
pub struct Play { rev: u64, pub frame: usize, until: f64, left: u32 }
#[derive(Clone, Copy)]
struct Dragged(usize);

impl DocState {
    /// Shows a frame without adding a history step.
    pub fn select_frame(&mut self, i: usize) {
        self.flush();
        if i >= self.doc.anim.len() { return }
        self.doc.select_frame(i);
        self.hist[self.idx].1 = self.doc.clone();
        self.edit_mask &= self.doc.active().is_some_and(|l| l.mask.is_some());
        self.touch_all();
    }
    fn keys(&mut self) {
        if self.frames.rev == self.rev() && self.frames.keys.len() == self.doc.anim.len() { return }
        self.frames.keys = self.doc.frame_keys();
        self.frames.rev = self.rev();
    }
    /// Whole frame, reduced by whole steps so that `max` pixels are not exceeded.
    fn frame_texture(&self, ctx: &egui::Context, i: usize, step: u32) -> TextureHandle {
        let (w, r) = (self.doc.w as usize, self.doc.rect());
        ctx.load_texture("frame", shrink(&self.doc.render_frame(i), w, r, step as i32), TextureOptions::LINEAR)
    }
    /// A frame large enough for the canvas; kept until the image changes.
    fn big(&mut self, ctx: &egui::Context, i: usize, shown: usize) -> Option<TextureHandle> {
        self.keys();
        let key = *self.frames.keys.get(i)?;
        let (w, h) = (self.doc.w as f64, self.doc.h as f64);
        let step = (w.max(h) / 2048.0).max((w * h * 4.0 * shown as f64 / PLAY_BYTES).sqrt()).ceil().max(1.0) as u32;
        if step != self.frames.step { self.frames.big.clear(); self.frames.step = step }
        if let Some(t) = self.frames.big.get(&key) { return Some(t.clone()) }
        let keys = &self.frames.keys;
        self.frames.big.retain(|k, _| keys.contains(k));
        if self.frames.big.len() > shown { self.frames.big.clear() }
        let t = self.frame_texture(ctx, i, step);
        self.frames.big.insert(key, t.clone());
        Some(t)
    }
    pub fn playing(&self) -> bool { self.play.is_some() }
    pub fn stop(&mut self) { if self.play.take().is_some() { self.frames.big.clear() } }
    pub fn toggle_play(&mut self, now: f64) {
        if self.playing() { return self.stop() }
        self.flush();
        if !self.doc.animated() { return }
        self.frames.big.clear();
        // An animation that plays a set number of times starts from the beginning.
        let frame = if self.doc.anim.plays > 0 { 0 } else { self.doc.anim.frame };
        self.play = Some(Play { rev: self.rev(), frame, until: now + self.doc.anim.frames[frame].ms as f64 / 1000.0, left: self.doc.anim.plays });
    }
    /// Texture of the frame to show now, or `None` when nothing is playing.
    pub fn play_frame(&mut self, ctx: &egui::Context, now: f64) -> Option<TextureHandle> {
        let p = self.play.as_ref()?;
        let n = self.doc.anim.len();
        if p.rev != self.rev() || self.pending.is_some() || n < 2 { self.stop(); return None }
        let (mut frame, mut until, mut left) = (p.frame, p.until, p.left);
        if now >= until {
            frame = (frame + 1) % n;
            if frame == 0 && left > 0 { left -= 1; if left == 0 { self.stop(); return None } }
            // A slow computer plays every frame late rather than skipping some.
            until = until.max(now - 0.02) + self.doc.anim.frames[frame].ms as f64 / 1000.0;
        }
        // The timeline was laid out before this change, so let it catch up at once.
        if self.play.as_ref().is_some_and(|p| p.frame != frame) { ctx.request_repaint() }
        let t = self.big(ctx, frame, n);
        self.play = Some(Play { rev: self.rev(), frame, until, left });
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.001)));
        t
    }
    /// Frames before and after the current one, with their strength.
    pub fn neighbors(&mut self, ctx: &egui::Context) -> Vec<(TextureHandle, f32)> {
        if !self.doc.animated() { return vec![] }
        let i = self.doc.anim.frame;
        let mut v = vec![];
        if i > 0 && let Some(t) = self.big(ctx, i - 1, 4) { v.push((t, 0.35)) }
        if i + 1 < self.doc.anim.len() && let Some(t) = self.big(ctx, i + 1, 4) { v.push((t, 0.2)) }
        v
    }
}

impl App {
    /// Runs an animation command on the current image.
    pub fn frame_cmd(&mut self, c: Cmd) {
        use Cmd::*;
        let now = self.time;
        let Some(s) = self.docs.get_mut(self.cur) else { return };
        let (cur, n) = (s.doc.anim.frame, s.doc.anim.len());
        let full = format!("An animation can have up to {MAX_FRAMES} frames");
        match c {
            Play => return s.toggle_play(now),
            FramePrev => return s.select_frame((cur + n - 1) % n),
            FrameNext => return s.select_frame((cur + 1) % n),
            FrameAdd => {
                if n == 0 { s.doc.start_animation() } else if !s.doc.add_frame() { return self.say(full) }
                self.timeline = true;
            }
            FrameDraw => { if !s.doc.add_drawing() { return self.say(full) } self.timeline = true }
            FrameDel => s.doc.delete_frame(cur),
            FrameLeft => s.doc.move_frame(cur, cur - 1),
            FrameRight => s.doc.move_frame(cur, cur + 1),
            FrameReverse => s.doc.reverse_frames(),
            FramesFromLayers => { if !s.doc.frames_from_layers() { return self.say("This needs at least two layers outside of groups") } self.timeline = true }
            FrameFlatten => s.doc.flatten_frames(),
            AnimDel => s.doc.anim = Anim::default(),
            LayerAllFrames => { let a = s.doc.active; s.doc.show_in_all_frames(a) }
            _ => return,
        }
        s.touch_all();
        s.commit(if c == FrameAdd && n == 0 { "Start animation" } else { c.label() });
    }
    /// Controls and frame strip, used by the desktop panel and the phone sheet.
    pub fn timeline(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.docs.get(self.cur) else { return };
        let (n, cur, playing) = (s.doc.anim.len(), s.doc.anim.frame, s.playing());
        if n == 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Turn this image into an animation:").color(theme::DIM));
                if ui.button("Start animation").clicked() { self.run(&ctx, Cmd::FrameAdd) }
                if ui.add_enabled(self.enabled(Cmd::FramesFromLayers), egui::Button::new("One frame per layer")).clicked() { self.run(&ctx, Cmd::FramesFromLayers) }
            });
            return;
        }
        let mut edit = None;
        // On phones the scroll bar would cover the buttons and catch taps.
        let bar = if self.compact { egui::scroll_area::ScrollBarVisibility::AlwaysHidden } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded };
        egui::ScrollArea::horizontal().id_salt("timeline-tools").scroll_bar_visibility(bar).show(ui, |ui| ui.horizontal(|ui| {
            for (l, c) in [(if playing { "Stop" } else { "Play" }, Cmd::Play), ("+ Copy", Cmd::FrameAdd), ("+ Drawing", Cmd::FrameDraw), ("In-between…", Cmd::FrameTween), ("Delete", Cmd::FrameDel)] {
                let tip = match c { Cmd::FrameAdd => "New frame that starts as a copy of this one", Cmd::FrameDraw => "New frame with an empty layer to draw on", c => c.label() };
                if ui.add_enabled(self.enabled(c), egui::Button::new(l).selected(c == Cmd::Play && playing)).on_hover_text(tip).clicked() { self.run(&ctx, c) }
            }
            ui.separator();
            let Some(s) = self.docs.get_mut(self.cur) else { return };
            let Some(ms) = s.doc.anim.frames.get(s.doc.anim.frame).map(|f| f.ms) else { return };
            let mut secs = ms as f64 / 1000.0;
            ui.label("Time");
            if ui.add(egui::DragValue::new(&mut secs).range(MIN_MS as f64 / 1000.0..=MAX_MS as f64 / 1000.0).speed(0.01).fixed_decimals(2).suffix(" s")).accessible_name("Frame time").changed() { s.doc.set_frame_ms((secs * 1000.0).round() as u32, false); edit = Some("Frame time") }
            if ui.button("Use for all").on_hover_text("Give every frame this time").clicked() { s.doc.set_frame_ms(ms, true); edit = Some("Time of all frames") }
            let name = |p: u32| match p { 0 => "Forever".into(), 1 => "Once".into(), p => format!("{p} times") };
            ui.label("Plays");
            egui::ComboBox::from_id_salt("plays").width(84.0).selected_text(name(s.doc.anim.plays)).show_ui(ui, |ui| for p in [0, 1, 2, 3, 5, 10] { if ui.selectable_value(&mut s.doc.anim.plays, p, name(p)).changed() { edit = Some("Number of plays") } }).response.accessible_name("Plays");
            ui.toggle_value(&mut self.prefs.onion, "Neighbors").on_hover_text("Show the previous and next frame faintly");
            ui.label(RichText::new(format!("{n} frame{}, {:.2} s", if n == 1 { "" } else { "s" }, s.doc.anim.total_ms() as f64 / 1000.0)).color(theme::DIM));
        }));
        if let Some(e) = edit { self.live(e) }
        ui.add_space(2.0);
        let Some(s) = self.docs.get_mut(self.cur) else { return };
        s.keys();
        let shown = s.play.as_ref().map_or(cur, |p| p.frame);
        let follow = std::mem::replace(&mut s.frames.last, shown) != shown;
        let aspect = s.doc.w as f32 / s.doc.h as f32;
        let th = 50.0;
        let size = vec2((th * aspect).clamp(26.0, 110.0), th);
        let (mut go, mut drop, mut made) = (None, None, false);
        let mut menu = None;
        egui::ScrollArea::horizontal().id_salt("frames").auto_shrink([false, true]).show(ui, |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let s = &mut self.docs[self.cur];
            for i in 0..s.doc.anim.len() {
                let (r, resp) = ui.allocate_exact_size(size + vec2(6.0, 20.0), Sense::click_and_drag());
                let on = i == shown;
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Frame {}", i + 1)));
                if on && follow { ui.scroll_to_rect(r, None) }
                if !ui.is_rect_visible(r) { continue }
                let p = ui.painter();
                p.rect_filled(r, 3.0, theme::fade(Color32::from_gray(if resp.hovered() { 62 } else { 52 }), Color32::from_rgb(84, 68, 44), ctx.animate_bool(resp.id.with("on"), on)));
                let k = (size.x / s.doc.w as f32).min(size.y / s.doc.h as f32);
                let b = Rect::from_center_size(pos2(r.center().x, r.top() + 3.0 + size.y / 2.0), vec2((s.doc.w as f32 * k).max(2.0), (s.doc.h as f32 * k).max(2.0)));
                widgets::checker(p, b, 5.0);
                let key = s.frames.keys.get(i).copied().unwrap_or(0);
                // One new preview per redraw keeps long animations responsive.
                if !s.frames.thumbs.contains_key(&key) && !made && !playing && !ctx.input(|i| i.pointer.any_down()) {
                    made = true;
                    if s.frames.thumbs.len() > MAX_FRAMES + 100 { let k = &s.frames.keys; s.frames.thumbs.retain(|t, _| k.contains(t)) }
                    let step = (s.doc.w as f32 / (b.width() * 2.0)).floor().max(1.0) as u32;
                    let t = s.frame_texture(&ctx, i, step);
                    s.frames.thumbs.insert(key, t);
                }
                match s.frames.thumbs.get(&key) { Some(t) => { p.image(t.id(), b, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE); } None => ctx.request_repaint() }
                if on { p.rect_stroke(r, 3.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside); }
                p.text(r.center_bottom() - vec2(0.0, 9.0), egui::Align2::CENTER_CENTER, format!("{}  {:.2}", i + 1, s.doc.anim.frames[i].ms as f64 / 1000.0), egui::FontId::proportional(10.5), if on { theme::TEXT } else { theme::DIM });
                if resp.clicked() { go = Some(i) }
                resp.dnd_set_drag_payload(Dragged(i));
                let after = ctx.input(|i| i.pointer.latest_pos()).is_some_and(|q| q.x > r.center().x);
                if resp.dnd_hover_payload::<Dragged>().is_some_and(|d| d.0 != i) { let x = if after { r.right() + 2.0 } else { r.left() - 2.0 }; p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(2.0, theme::ACCENT)); }
                if let Some(d) = resp.dnd_release_payload::<Dragged>() { let to = i + after as usize; drop = Some((d.0, if to > d.0 { to - 1 } else { to })) }
                resp.context_menu(|ui| { ui.set_min_width(200.0); for c in [Cmd::FrameAdd, Cmd::FrameDraw, Cmd::FrameTween, Cmd::FrameLeft, Cmd::FrameRight, Cmd::FrameDel] { if ui.button(c.label()).clicked() { ui.close(); menu = Some((i, c)) } } });
            }
            if made { ctx.request_repaint() }
        }));
        if go.is_some() || drop.is_some() || menu.is_some() { self.finish_modes(true); if let Some(s) = self.ds() { s.stop() } }
        if let Some(s) = self.ds() {
            if let Some(i) = go { s.select_frame(i) }
            if let Some((a, b)) = drop.filter(|(a, b)| a != b) { s.flush(); s.doc.move_frame(a, b); s.touch_all(); s.commit("Move frame") }
            if let Some((i, _)) = menu { s.select_frame(i) }
        }
        if let Some((_, c)) = menu { self.run(&ctx, c) }
    }
    /// Draws the playing frame, or the neighbors of the current one. Returns true while playing.
    pub fn paint_animation(&mut self, ctx: &egui::Context, p: &egui::Painter, image: Rect, before: bool) -> bool {
        let (now, onion, busy) = (self.time, self.prefs.onion, matches!(self.dialog, Some(super::dialogs::Dialog::Live(_))) || self.transform.is_some());
        let s = &mut self.docs[self.cur];
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if before { let Some(t) = s.play_frame(ctx, now) else { return false }; p.image(t.id(), image, uv, Color32::WHITE); return true }
        if onion && !busy { for (t, a) in s.neighbors(ctx) { p.image(t.id(), image, uv, Color32::WHITE.gamma_multiply(a)); } }
        false
    }
}
