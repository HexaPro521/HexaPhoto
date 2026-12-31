//! Dialog windows, including live-preview filters.
use super::cmd::Cmd;
use super::icons::Tool;
use super::state::DocState;
use super::{App, theme, widgets};
use crate::engine::{adjust::*, doc::*, filters::{self, Filter}, io, params, ready, select::*, tiles::*, transform::*};
use eframe::egui::{self, Key, Ui, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, PartialEq)]
pub enum LiveKind { Filter(Filter, Vec<f32>), Adjust(Adjustment) }
impl LiveKind {
    pub fn filter(f: Filter) -> Self { Self::Filter(f, params::defaults(f.params())) }
    pub fn name(&self) -> &'static str { match self { Self::Filter(f, _) => f.name(), Self::Adjust(a) => a.kind.name() } }
}
/// A filter or adjustment previewed on the active layer from a worker thread.
pub struct Live {
    pub kind: LiveKind,
    key: u64,
    layer: u64,
    orig: Pixels,
    on_mask: Option<TileMap<u8>>,
    ox: i32,
    oy: i32,
    canvas: IRect,
    sel: Option<Arc<Mask>>,
    lock: bool,
    pub preview: bool,
    shown: Option<LiveKind>,
    job: Option<(LiveKind, Receiver<Pixels>)>,
}
impl Live {
    pub fn new(app: &mut App, kind: LiveKind) -> Result<Self, &'static str> {
        let s = app.ds().ok_or("Open an image first")?;
        let edit_mask = s.edit_mask;
        let canvas = s.doc.rect();
        let l = s.doc.active().ok_or("Select a layer first")?;
        if l.lock_pixels { return Err("This layer's pixels are locked") }
        let on_mask = l.mask.as_ref().filter(|_| edit_mask).map(|m| m.map.clone());
        let orig = match (&on_mask, &l.kind) {
            (Some(m), _) => { let r = canvas.shift(-l.ox, -l.oy); let v: Vec<[u8; 4]> = m.read(r).iter().map(|g| [*g, *g, *g, 255]).collect(); TileMap::from_vec(r, &v, [0; 4]) }
            (_, LayerKind::Raster(p)) => p.clone(),
            _ => return Err("Filters work on pixel layers. Rasterize this layer first, or use an adjustment layer"),
        };
        if orig.is_empty() && !matches!(kind, LiveKind::Filter(Filter::Clouds, _)) { return Err("This layer is empty") }
        Ok(Self { kind, key: s.key, layer: l.id, orig, on_mask, ox: l.ox, oy: l.oy, canvas, sel: s.doc.sel.clone(), lock: l.lock_alpha, preview: true, shown: None, job: None })
    }
    fn compute(&self) -> impl FnOnce(&LiveKind) -> Pixels + Send + 'static {
        let (px, ox, oy, canvas, sel, lock) = (self.orig.clone(), self.ox, self.oy, self.canvas, self.sel.clone(), self.lock);
        move |k| match k {
            LiveKind::Filter(f, p) => { let mut p = p.clone(); params::sanitize(f.params(), &mut p); filters::apply_filter(&px, ox, oy, canvas, sel.as_deref(), lock, *f, &p) }
            LiveKind::Adjust(a) => { filters::apply_adjust(&px, ox, oy, canvas, sel.as_deref(), lock, &Compiled::new(a)) }
        }
    }
    fn show(&self, app: &mut App, px: Pixels) {
        if filters::OUT_OF_MEMORY.swap(false, std::sync::atomic::Ordering::Relaxed) { app.say("Not enough memory for this filter on an image this large") }
        let Some(s) = app.docs.iter_mut().find(|s| s.key == self.key) else { return };
        let Some(l) = s.doc.layer_mut(self.layer) else { return };
        if let (Some(m), Some(orig)) = (&mut l.mask, &self.on_mask) {
            let r = self.canvas.shift(-self.ox, -self.oy);
            m.map = orig.clone();
            m.map.write(r, &px.read(r).iter().map(|p| p[1]).collect::<Vec<_>>());
        } else { l.kind = LayerKind::Raster(px) }
        s.touch_all();
    }
    /// Advances the preview; call once per frame.
    fn tick(&mut self, app: &mut App, ctx: &egui::Context) {
        if let Some((k, rx)) = &self.job {
            match rx.try_recv() {
                Ok(px) => { let k = k.clone(); self.job = None; if self.preview { self.show(app, px); self.shown = Some(k) } }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => { self.job = None; self.preview = false; app.say("The filter failed with these settings") }
            }
        }
        if !self.preview { if self.shown.take().is_some() { self.show(app, self.orig.clone()) } return }
        // Browsers get no worker thread here, so compute once the slider is released.
        if crate::platform::WEB {
            if self.shown.as_ref() != Some(&self.kind) && !ctx.input(|i| i.pointer.any_down()) { let px = self.compute()(&self.kind); self.show(app, px); self.shown = Some(self.kind.clone()) }
            return;
        }
        if self.job.is_none() && self.shown.as_ref() != Some(&self.kind) {
            let (tx, rx) = channel();
            let (f, k, c) = (self.compute(), self.kind.clone(), ctx.clone());
            self.job = Some((k.clone(), rx));
            std::thread::spawn(move || { let _ = tx.send(f(&k)); c.request_repaint(); });
        }
    }
    pub fn finish(&mut self, app: &mut App, name: &str) {
        if self.shown.as_ref() != Some(&self.kind) { let px = self.compute()(&self.kind); self.show(app, px) }
        if let Some(s) = app.docs.iter_mut().find(|s| s.key == self.key) { s.commit(name) }
        app.last_filter = Some(self.kind.clone());
    }
    fn cancel(&self, app: &mut App) { if let Some(s) = app.docs.iter_mut().find(|s| s.key == self.key) { s.revert_live() } }
}

pub enum Dialog {
    New { name: String, w: f32, h: f32, dpi: f32, bg: usize },
    ImageSize { w: f32, h: f32, dpi: f32, link: bool, sampling: Sampling },
    CanvasSize { w: f32, h: f32, anchor: (i32, i32) },
    Rotate { a: f32, cut: bool },
    Frame { kind: usize, size: f32, color: [f32; 3] },
    Tween(f32),
    SelMod(Cmd, f32),
    ColorRange { color: [f32; 3], fuzz: f32 },
    StrokeSel { width: f32, pos: usize },
    Export { fmt: usize },
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    Batch(Box<Many>),
    /// Name and format for platforms without a path-based save dialog.
    SaveName { name: String, fmt: usize, doc: usize },
    Live(Box<Live>),
    ConfirmClose(usize),
    ConfirmQuit,
    Recover(Vec<PathBuf>),
    Message(String, String),
    Help,
    Graphics { api: crate::engine::gpu::Api, gpu: bool },
}
/// Settings for many pictures, and the work on them once it runs.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub struct Many { pub files: Vec<PathBuf>, pub change: crate::engine::batch::Change, smaller: bool, side: f32, pub job: Option<std::sync::Arc<crate::engine::batch::Job>> }
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
impl Many {
    pub fn new(files: Vec<PathBuf>, quality: u8) -> Self {
        let folder = files.first().and_then(|f| f.parent()).unwrap_or(std::path::Path::new("")).join("Changed pictures");
        Self { files, change: crate::engine::batch::Change { quality, folder, ..Default::default() }, smaller: true, side: 1920.0, job: None }
    }
    fn body(&mut self, ui: &mut Ui) -> Out {
        use crate::engine::batch::KINDS;
        let n = self.files.len();
        let s = if n == 1 { "" } else { "s" };
        if let Some(j) = &self.job {
            ui.add(egui::ProgressBar::new(j.done() as f32 / n.max(1) as f32).text(format!("{} of {n}", j.done())));
            let failed = j.failed();
            if !failed.is_empty() {
                ui.colored_label(theme::ACCENT, "These could not be changed:");
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| for f in &failed { ui.add(egui::Label::new(f).wrap()); });
            }
            ui.label("The old pictures stay as they are. The new ones are in");
            ui.add(egui::Label::new(egui::RichText::new(self.change.folder.to_string_lossy()).weak()).wrap());
            ui.add_space(8.0);
            let over = j.over();
            if ui.add(egui::Button::new(if over { "Close" } else { "Stop" }).min_size(vec2(84.0, 28.0))).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                j.stop();
                return Out::Cancel;
            }
            return Out::Open;
        }
        ui.label(format!("{n} picture{s} chosen. Each becomes a new file; the old ones stay as they are."));
        ui.add_space(4.0);
        ui.checkbox(&mut self.smaller, "Make large pictures smaller");
        egui::Grid::new("many").num_columns(2).show(ui, |ui| {
            ui.add_enabled_ui(self.smaller, |ui| ui.label("Longest side"));
            ui.add_enabled(self.smaller, egui::DragValue::new(&mut self.side).range(16.0..=MAX_DIM as f32).max_decimals(0).suffix(" px")).accessible_name("Longest side");
            ui.end_row();
            ui.label("Turn");
            egui::ComboBox::from_id_salt("many-turn").selected_text(["Not at all", "Right", "Upside down", "Left"][self.change.turn]).show_ui(ui, |ui| for (i, t) in ["Not at all", "Right", "Upside down", "Left"].iter().enumerate() { ui.selectable_value(&mut self.change.turn, i, *t); }).response.accessible_name("Turn");
            ui.end_row();
            ui.label("Save as");
            let name = |k: Option<&str>| k.map_or("Same as before".into(), str::to_uppercase);
            egui::ComboBox::from_id_salt("many-kind").selected_text(name(self.change.kind)).show_ui(ui, |ui| for k in KINDS { ui.selectable_value(&mut self.change.kind, k, name(k)); }).response.accessible_name("Save as");
            ui.end_row();
            ui.label("Add to the name");
            ui.add(egui::TextEdit::singleline(&mut self.change.add).desired_width(150.0).hint_text("nothing")).accessible_name("Add to the name");
            ui.end_row();
        });
        if matches!(self.change.kind, None | Some("jpg")) { let mut q = self.change.quality as f32; if widgets::slider(ui, "JPG quality", &mut q, 1.0, 100.0, true) { self.change.quality = q as u8 } }
        ui.horizontal(|ui| {
            ui.label("Folder");
            if ui.button("Choose…").clicked() && let Some(f) = rfd::FileDialog::new().pick_folder() { self.change.folder = f }
        });
        ui.add(egui::Label::new(egui::RichText::new(self.change.folder.to_string_lossy()).weak()).wrap());
        self.change.side = self.smaller.then_some(self.side as u32);
        buttons(ui, &format!("Change {n} picture{s}"))
    }
}
fn num(ui: &mut Ui, name: &str, v: &mut f32, min: f32, max: f32, suffix: &str) -> bool {
    ui.label(name);
    let r = ui.add_sized([110.0, 22.0], egui::DragValue::new(v).range(min..=max).max_decimals(if max > 500.0 { 0 } else { 1 }).suffix(suffix)).accessible_name(name).changed();
    ui.end_row();
    r
}
#[derive(PartialEq, Clone, Copy)]
enum Out { Open, Ok, Cancel }
fn buttons(ui: &mut Ui, ok: &str) -> Out {
    ui.add_space(8.0);
    let mut o = Out::Open;
    ui.horizontal(|ui| {
        if hexa_ui::primary(ui, &hexa_ui::PHOTO, ok).clicked() { o = Out::Ok }
        if ui.add(egui::Button::new("Cancel").min_size(vec2(84.0, 28.0))).clicked() { o = Out::Cancel }
    });
    if ui.input(|i| i.key_pressed(Key::Enter)) { o = Out::Ok }
    if ui.input(|i| i.key_pressed(Key::Escape)) { o = Out::Cancel }
    o
}

impl App {
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialog.take() else { self.dialog_at = None; return };
        // Dialogs rise into place while they fade in.
        let at = *self.dialog_at.get_or_insert(self.time);
        let rise = 16.0 * (1.0 - self.since(at, 0.2, ctx));
        let title = match &d {
            Dialog::New { .. } => "New image".into(), Dialog::ImageSize { .. } => "Image size".into(), Dialog::CanvasSize { .. } => "Canvas size".into(), Dialog::Rotate { .. } => "Rotate image".into(), Dialog::Frame { .. } => "Frame".into(), Dialog::Tween(_) => "Fill in between".into(),
            Dialog::SelMod(c, _) => c.label().trim_end_matches('…').to_string(), Dialog::ColorRange { .. } => "Color range".into(), Dialog::StrokeSel { .. } => "Stroke selection".into(), Dialog::Export { .. } => "Export image".into(), #[cfg(not(any(target_arch = "wasm32", target_os = "android")))] Dialog::Batch(_) => "Change many pictures".into(), Dialog::SaveName { .. } => "Save as".into(),
            Dialog::Live(l) => l.kind.name().into(), Dialog::ConfirmClose(_) | Dialog::ConfirmQuit => "Unsaved changes".into(), Dialog::Recover(_) => "Recover unsaved work".into(), Dialog::Message(t, _) => t.clone(), Dialog::Help => "Shortcuts and help".into(), Dialog::Graphics { .. } => "Graphics".into(),
        };
        if let Dialog::Live(l) = &mut d { l.tick(self, ctx) }
        let live = matches!(d, Dialog::Live(_));
        let area = ctx.content_rect();
        let mut out = Out::Open;
        let w = egui::Window::new(title.as_str()).id(egui::Id::unique("dialog")).collapsible(false).resizable(false).order(egui::Order::Foreground);
        // Live filters sit to the side so the image stays visible.
        let w = if live && self.compact { w.default_pos(area.left_bottom() + vec2(12.0, -300.0)) } else if live { w.default_pos(area.right_top() + vec2(-660.0, 110.0)) } else { w.pivot(egui::Align2::CENTER_CENTER).current_pos(area.center() + vec2(0.0, rise)) };
        w.show(ctx, |ui| { ui.set_min_width(290.0); out = self.dialog_body(ui, &mut d) });
        if self.dialog.is_some() { return }
        match out {
            Out::Open => self.dialog = Some(d),
            Out::Cancel => match &d { Dialog::Live(l) => l.cancel(self), Dialog::SaveName { .. } => self.close_after = None, _ => {} },
            Out::Ok => self.dialog_ok(ctx, d),
        }
    }
    fn dialog_body(&mut self, ui: &mut Ui, d: &mut Dialog) -> Out {
        let max = MAX_DIM as f32;
        match d {
            Dialog::New { name, w, h, dpi, bg } => {
                egui::ComboBox::from_label("Preset").selected_text("Choose…").show_ui(ui, |ui| for (n, a, b, r) in [("Full HD 1920 × 1080", 1920.0, 1080.0, 72.0), ("4K 3840 × 2160", 3840.0, 2160.0, 72.0), ("Square 1080 × 1080", 1080.0, 1080.0, 72.0), ("Portrait 1080 × 1920", 1080.0, 1920.0, 72.0), ("A4 at 300 dpi", 2480.0, 3508.0, 300.0), ("Letter at 300 dpi", 2550.0, 3300.0, 300.0), ("Photo 6 × 4 in at 300 dpi", 1800.0, 1200.0, 300.0), ("Icon 512 × 512", 512.0, 512.0, 72.0)] { if ui.selectable_label(false, n).clicked() { (*w, *h, *dpi) = (a, b, r) } });
                egui::Grid::new("new").num_columns(2).show(ui, |ui| {
                    ui.label("Name"); ui.text_edit_singleline(name).accessible_name("Name"); ui.end_row();
                    num(ui, "Width", w, 1.0, max, " px"); num(ui, "Height", h, 1.0, max, " px"); num(ui, "Resolution", dpi, 1.0, 2400.0, " dpi");
                    ui.label("Background"); ui.horizontal(|ui| for (i, n) in ["White", "Background color", "Transparent"].iter().enumerate() { ui.selectable_value(bg, i, *n); }); ui.end_row();
                });
                if let Err(e) = io::check_size(*w as u32, *h as u32) { ui.colored_label(theme::ACCENT, e); }
                else if *w * *h > 1.2e8 { ui.colored_label(theme::ACCENT, format!("Needs about {:.1} GB of memory", *w * *h * 8.0 / 1e9)); }
                buttons(ui, "Create")
            }
            Dialog::ImageSize { w, h, dpi, link, sampling } => {
                let k = self.docs.get(self.cur).map_or(1.0, |s| s.doc.w as f32 / s.doc.h as f32);
                egui::Grid::new("size").num_columns(2).show(ui, |ui| {
                    if num(ui, "Width", w, 1.0, max, " px") && *link { *h = (*w / k).round().clamp(1.0, max) }
                    if num(ui, "Height", h, 1.0, max, " px") && *link { *w = (*h * k).round().clamp(1.0, max) }
                    num(ui, "Resolution", dpi, 1.0, 2400.0, " dpi");
                });
                ui.checkbox(link, "Keep proportions");
                sampling_combo(ui, sampling);
                ui.label(egui::RichText::new("Text and shape layers become pixels.").color(theme::DIM));
                buttons(ui, "Resize")
            }
            Dialog::CanvasSize { w, h, anchor } => {
                egui::Grid::new("canvas").num_columns(2).show(ui, |ui| { num(ui, "Width", w, 1.0, max, " px"); num(ui, "Height", h, 1.0, max, " px"); });
                ui.label("Keep the image at");
                egui::Grid::new("anchor").spacing([3.0, 3.0]).show(ui, |ui| for y in 0..3 { for x in 0..3 { let on = *anchor == (x, y); if ui.add(egui::Button::new("").min_size(vec2(26.0, 22.0)).fill(if on { theme::ACCENT } else { theme::WELL })).accessible_name(format!("Anchor {}, {}", x + 1, y + 1)).clicked() { *anchor = (x, y) } } ui.end_row() });
                buttons(ui, "Apply")
            }
            Dialog::Rotate { a, cut } => {
                ui.set_max_width(320.0);
                widgets::slider(ui, "Angle (clockwise)", a, -180.0, 180.0, false);
                if ui.button("Find the horizon").on_hover_text("Looks for long level or upright edges").clicked() {
                    let found = self.docs.get_mut(self.cur).and_then(|s| { s.refresh(); ready::find_tilt(&s.comp, s.doc.w as usize, s.doc.h as usize) });
                    match found {
                        Some(0.0) => { *a = 0.0; self.say("The picture is level already") }
                        Some(t) => { *a = t; *cut = true }
                        None => self.say("No horizon found. Set the angle by hand"),
                    }
                }
                ui.checkbox(cut, "Cut off the empty corners");
                buttons(ui, "Rotate")
            }
            Dialog::Frame { kind, size, color } => {
                ui.horizontal_wrapped(|ui| for (i, n) in ready::FRAMES.iter().enumerate() { ui.selectable_value(kind, i, *n); });
                widgets::slider(ui, "Width in % of the picture", size, 0.5, 30.0, false);
                ui.horizontal(|ui| { widgets::rgb(ui, color); ui.label("Color"); });
                buttons(ui, "Add frame")
            }
            Dialog::Tween(n) => {
                ui.set_max_width(320.0);
                widgets::slider(ui, "New frames", n, 1.0, 60.0, true);
                ui.label(egui::RichText::new("Blends layer position and opacity from this frame to the next one. The last frame blends back to the first.").color(theme::DIM));
                buttons(ui, "Add frames")
            }
            Dialog::SelMod(_, v) => { widgets::slider(ui, "Pixels", v, 0.5, 250.0, false); buttons(ui, "Apply") }
            Dialog::ColorRange { color, fuzz } => { ui.horizontal(|ui| { widgets::rgb(ui, color); ui.label("Color to select"); }); widgets::slider(ui, "Fuzziness", fuzz, 1.0, 300.0, false); buttons(ui, "Select") }
            Dialog::StrokeSel { width, pos } => { widgets::slider(ui, "Width", width, 1.0, 100.0, false); ui.horizontal(|ui| for (i, n) in ["Outside", "Center", "Inside"].iter().enumerate() { ui.selectable_value(pos, i, *n); }); ui.label("Uses the foreground color."); buttons(ui, "Stroke") }
            Dialog::Export { fmt } => {
                ui.horizontal_wrapped(|ui| for (i, n) in io::EXPORT_EXT.iter().enumerate() { if ui.selectable_value(fmt, i, n.to_uppercase()).changed() { self.export_all = *n == "gif" } });
                if let Some(n) = self.docs.get(self.cur).map(|d| d.doc.anim.len()).filter(|n| *n > 1) {
                    if io::animates(io::EXPORT_EXT[*fmt]) { ui.checkbox(&mut self.export_all, format!("Animated ({n} frames)")); if *fmt == 0 && self.export_all { ui.label("Animated PNG keeps full color and soft edges."); } }
                    else { ui.label("Only the current frame. Use GIF or PNG for an animation."); }
                }
                if *fmt == 1 { let mut q = self.prefs.quality as f32; if widgets::slider(ui, "Quality", &mut q, 1.0, 100.0, true) { self.prefs.quality = q as u8 } ui.label("JPEG has no transparency; empty areas become white."); }
                if *fmt == 7 { ui.label("Keeps layers. Text, shapes and effects are saved as pixels."); }
                buttons(ui, "Export…")
            }
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            Dialog::Batch(m) => m.body(ui),
            Dialog::SaveName { name, fmt, .. } => {
                ui.label("Name");
                ui.text_edit_singleline(name).accessible_name("Name");
                ui.horizontal_wrapped(|ui| for i in 0..=io::EXPORT_EXT.len() { ui.selectable_value(fmt, i, save_ext(i).to_uppercase()); });
                ui.label(egui::RichText::new(match save_ext(*fmt) { io::EXT => "Keeps everything editable.", "gif" => "Flat image. Animations keep every frame.", "psd" => "Keeps layers; text, shapes and effects become pixels.", _ => "Flat image without layers." }).color(theme::DIM));
                buttons(ui, "Save")
            }
            Dialog::Live(l) => {
                egui::ScrollArea::vertical().max_height(if self.compact { 190.0 } else { 480.0 }).show(ui, |ui| match &mut l.kind {
                    LiveKind::Filter(f, p) => { widgets::form(ui, f.params(), p, 0); }
                    LiveKind::Adjust(a) => { widgets::adjustment(ui, a, &self.hist.1); }
                });
                ui.horizontal(|ui| { ui.checkbox(&mut l.preview, "Preview"); if l.job.is_some() { ui.spinner(); } });
                buttons(ui, "Apply")
            }
            Dialog::ConfirmClose(i) => {
                let key = self.docs.get(*i).map(|d| d.key);
                let n = self.docs.get(*i).map_or(String::new(), |d| d.name.clone());
                ui.label(format!("Save changes to \"{n}\" before closing?"));
                self.save_choice(ui, |a| { a.close_after = key; a.save(a.cur, false) })
            }
            Dialog::ConfirmQuit => {
                let v: Vec<_> = self.docs.iter().filter(|d| d.modified()).map(|d| format!("• {}", d.name)).collect();
                ui.label(format!("These images have unsaved changes:\n{}", v.join("\n")));
                self.save_choice(ui, |a| (0..a.docs.len()).all(|i| !a.docs[i].modified() || a.save(i, false)))
            }
            Dialog::Recover(v) => {
                ui.label(format!("HexaPhoto closed unexpectedly last time. {} unsaved image{} can be recovered.", v.len(), if v.len() == 1 { "" } else { "s" }));
                ui.label(egui::RichText::new("Cancel keeps the recovery files and asks again next time.").color(theme::DIM));
                if ui.button("Discard recovery files").clicked() { for p in v.iter() { let _ = std::fs::remove_file(p); } return Out::Cancel }
                buttons(ui, "Recover")
            }
            Dialog::Message(_, m) => { ui.set_max_width(460.0); ui.label(m.as_str()); ui.add_space(8.0); if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape)) { Out::Ok } else { Out::Open } }
            #[cfg(target_arch = "wasm32")]
            Dialog::Graphics { .. } => Out::Cancel,
            #[cfg(not(target_arch = "wasm32"))]
            Dialog::Graphics { api, gpu } => {
                use crate::engine::gpu::{Api, status};
                let w = (ui.ctx().content_rect().width() - 40.0).min(440.0);
                ui.set_max_width(w);
                egui::Grid::new("graphics").num_columns(2).max_col_width(w - 150.0).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("Window drawn by"); ui.add(egui::Label::new(self.display.as_str()).wrap()); ui.end_row();
                    ui.label("Layers and filters"); ui.add(egui::Label::new(status()).wrap()); ui.end_row();
                    ui.label("Graphics system");
                    egui::ComboBox::from_id_salt("api").selected_text(api.name()).show_ui(ui, |ui| for a in Api::available() { ui.selectable_value(api, *a, a.name()); });
                    ui.end_row();
                });
                ui.checkbox(gpu, "Use the graphics card for layers and filters");
                ui.label(egui::RichText::new("Automatic picks the fastest card. A new graphics system is used the next time HexaPhoto starts.").color(theme::DIM));
                buttons(ui, "OK")
            }
            Dialog::Help => {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    ui.strong("Navigation");
                    ui.label(format!("Space or middle button: pan\nScroll: pan.  {} or Alt + scroll: zoom at the pointer\n[ and ]: brush size.  Shift + [ and ]: hardness.  1 to 0: opacity", super::ctrl(ui.ctx())));
                    ui.strong("While drawing");
                    ui.label("Shift + click: straight line from the last stroke\nAlt + click: pick a color, or set the clone source\nShift, Alt or both on a selection: add, subtract, intersect\nHold Shift while dragging a shape: keep it square");
                    ui.strong("Tools (press again to cycle)");
                    egui::Grid::new("tools").show(ui, |ui| for t in Tool::ALL { let (n, k) = t.info(); ui.label(n); ui.monospace(k.name()); ui.end_row() });
                    ui.strong("Commands");
                    egui::Grid::new("cmds").show(ui, |ui| for c in Cmd::ALL { if let Some(s) = c.shortcut() { ui.label(c.label()); ui.monospace(ui.ctx().format_shortcut(&s)); ui.end_row() } });
                });
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) { Out::Ok } else { Out::Open }
            }
        }
    }
    fn save_choice(&mut self, ui: &mut Ui, save: impl FnOnce(&mut App) -> bool) -> Out {
        ui.add_space(8.0);
        let mut o = Out::Open;
        ui.horizontal(|ui| {
            if hexa_ui::primary(ui, &hexa_ui::PHOTO, "Save").clicked() { o = if save(self) { Out::Ok } else { Out::Cancel } }
            if ui.button("Don't save").clicked() { o = Out::Ok }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) { o = Out::Cancel }
        });
        o
    }
    fn dialog_ok(&mut self, #[allow(unused)] ctx: &egui::Context, d: Dialog) {
        match d {
            Dialog::New { name, w, h, dpi, bg } => {
                let b = self.bg.map(to8);
                if let Err(e) = io::check_size(w as u32, h as u32) { return self.say(e) }
                let mut d = Document::new(w as u32, h as u32, [Some([255; 4]), Some([b[0], b[1], b[2], 255]), None][bg.min(2)]);
                d.dpi = dpi;
                self.finish_modes(true);
                self.docs.push(DocState::new(d, if name.trim().is_empty() { "Untitled".into() } else { name }, None));
                self.cur = self.docs.len() - 1;
            }
            Dialog::ImageSize { w, h, .. } | Dialog::CanvasSize { w, h, .. } if io::check_size(w as u32, h as u32).is_err() => self.say("That size is more than this device can edit"),
            Dialog::ImageSize { w, h, dpi, sampling, .. } => if let Some(s) = self.ds() { if (w as u32, h as u32) != (s.doc.w, s.doc.h) { resize(&mut s.doc, w as u32, h as u32, sampling) } s.doc.dpi = dpi; s.touch_all(); s.commit("Image size") },
            Dialog::CanvasSize { w, h, anchor } => if let Some(s) = self.ds() { let f = |new: f32, old: u32, a: i32| -((new as i32 - old as i32) * a / 2); let (x, y) = (f(w, s.doc.w, anchor.0), f(h, s.doc.h, anchor.1)); set_canvas(&mut s.doc, x, y, w as u32, h as u32); s.touch_all(); s.commit("Canvas size") },
            Dialog::Rotate { a, cut } => if a != 0.0 && let Some(s) = self.ds() { if cut { ready::straighten(&mut s.doc, a) } else { rotate_any(&mut s.doc, a) } s.touch_all(); s.commit("Rotate") },
            Dialog::Frame { kind, size, color } => if let Some(s) = self.ds() { ready::frame(&mut s.doc, kind, size, color.map(to8)); s.touch_all(); s.commit("Frame") },
            Dialog::Tween(n) => { let ok = self.ds().is_some_and(|s| s.doc.tween(n as usize)); if ok { if let Some(s) = self.ds() { s.touch_all(); s.commit("Fill in between") } } else { self.say(format!("An animation can have up to {} frames", crate::engine::anim::MAX_FRAMES)) } }
            Dialog::SelMod(c, v) => if let Some(m) = self.ds().and_then(|s| s.doc.sel.clone()) {
                let m = match c { Cmd::SelFeather => m.feather(v), Cmd::SelGrow => m.expand(v), Cmd::SelShrink => m.contract(v), Cmd::SelBorder => m.border(v), _ => m.smooth(v) };
                self.set_sel(m.some(), c.label().trim_end_matches('…'));
            },
            Dialog::ColorRange { color, fuzz } => if let Some(s) = self.ds() { s.refresh(); let m = Mask::color_range(&s.comp, s.doc.w as i32, s.doc.h as i32, color.map(to8), fuzz); let m = Mask::combine(s.doc.sel.as_deref(), m, if s.doc.sel.is_some() { Combine::Intersect } else { Combine::New }); self.set_sel(m, "Color range") },
            Dialog::StrokeSel { width, pos } => {
                let c = self.fg;
                if let Some(s) = self.ds() && let Some(old) = s.doc.sel.clone() {
                    let band = match pos { 0 => { let mut m = old.expand(width); m.data.iter_mut().zip(&old.data).for_each(|(a, b)| *a = a.saturating_sub(*b)); m } 1 => old.border(width), _ => { let i = old.contract(width); Mask { data: old.data.iter().zip(&i.data).map(|(a, b)| a.saturating_sub(*b)).collect(), ..*old } } };
                    s.doc.sel = Some(Arc::new(band));
                    self.fill(Some(c), "Stroke selection");
                    if let Some(s) = self.ds() { s.doc.sel = Some(old.clone()); let i = s.idx; s.hist[i].1.sel = Some(old) }
                }
            }
            Dialog::Export { fmt } => {
                let e = io::EXPORT_EXT[fmt];
                let stem = self.docs.get(self.cur).and_then(|d| std::path::Path::new(&d.name).file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or("image".into());
                #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
                if let Some(p) = rfd::FileDialog::new().add_filter(e.to_uppercase(), &crate::platform::exts(&[e])).set_file_name(format!("{stem}.{e}")).save_file() { self.save_to(self.cur, &p, self.prefs.quality, false); }
                #[cfg(any(target_arch = "wasm32", target_os = "android"))]
                self.send(self.cur, &format!("{stem}.{e}"), true);
            }
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            Dialog::Batch(mut m) => {
                let c = ctx.clone();
                m.job = Some(crate::engine::batch::Job::start(m.files.clone(), m.change.clone(), move || c.request_repaint()));
                self.dialog = Some(Dialog::Batch(m));
            }
            Dialog::SaveName { name, fmt, doc } => { let n: String = name.trim().chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect(); self.send(doc, &format!("{}.{}", if n.is_empty() { "Untitled" } else { &n }, save_ext(fmt)), false) }
            Dialog::Live(mut l) => { let n = l.kind.name(); l.finish(self, n) }
            Dialog::ConfirmClose(i) => self.close_now(i),
            Dialog::ConfirmQuit => self.quitting = true,
            Dialog::Recover(v) => for p in v {
                // Keep a recovery file unless it was read successfully.
                match DocState::open(p.clone()) {
                    Ok(mut d) => { d.path = None; d.name = "Recovered image".into(); d.mark_unsaved(); d.autosaved = 0; self.docs.push(d); self.cur = self.docs.len() - 1; let _ = std::fs::rename(&p, p.with_extension("recovered")); }
                    Err(e) => self.say(e),
                }
            },
            #[cfg(not(target_arch = "wasm32"))]
            Dialog::Graphics { api, gpu } => {
                if gpu && !self.prefs.gpu { crate::engine::gpu::configure(api, true, || ()) } else { crate::engine::gpu::set_enabled(gpu) }
                (self.prefs.api, self.prefs.gpu) = (api, gpu);
                self.autosave_at = 0.0;
            }
            #[cfg(target_arch = "wasm32")]
            Dialog::Graphics { .. } => {}
            Dialog::Message(..) | Dialog::Help => {}
        }
    }
}
fn save_ext(i: usize) -> &'static str { if i == 0 { io::EXT } else { io::EXPORT_EXT[i - 1] } }
pub fn sampling_combo(ui: &mut Ui, s: &mut Sampling) {
    let n = |s: Sampling| match s { Sampling::Nearest => "Nearest (hard edges)", Sampling::Bilinear => "Bilinear", Sampling::Bicubic => "Bicubic (smooth)" };
    egui::ComboBox::from_id_salt("sampling").width(150.0).selected_text(n(*s)).show_ui(ui, |ui| for x in [Sampling::Nearest, Sampling::Bilinear, Sampling::Bicubic] { ui.selectable_value(s, x, n(x)); }).response.accessible_name("Resampling");
}
