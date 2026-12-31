//! Menus, option bar, toolbox and docked panels.
use super::cmd::Cmd;
use super::dialogs::{LiveKind, sampling_combo};
use super::icons::{self, Tool};
use super::{App, Sheet, theme, widgets};
use crate::engine::{adjust::{AdjKind, Adjustment}, doc::*, filters::Filter, fx::{Effect, FxKind}, params, ready, select::Combine, text, tiles::*};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};


impl App {
    fn item(&mut self, ui: &mut Ui, c: Cmd) {
        let mut b = egui::Button::new(c.label());
        let ctx = ui.ctx().clone();
        let key = |shift, k| ctx.format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers { shift, ..egui::Modifiers::COMMAND }, k));
        let keys = match c { Cmd::Cut => Some(key(false, egui::Key::X)), Cmd::Copy => Some(key(false, egui::Key::C)), Cmd::CopyMerged => Some(key(true, egui::Key::C)), Cmd::Paste => Some(key(false, egui::Key::V)), _ => c.shortcut().map(|s| ui.ctx().format_shortcut(&s)) };
        if let Some(k) = keys { b = b.shortcut_text(k) }
        if ui.add_enabled(self.enabled(c), b).clicked() { ui.close(); let ctx = ui.ctx().clone(); self.run(&ctx, c) }
    }
    fn items(&mut self, ui: &mut Ui, v: &[Option<Cmd>]) { ui.set_min_width(220.0); for c in v { match c { Some(c) => self.item(ui, *c), None => { ui.separator(); } } } }
    pub fn menu_bar(&mut self, ui: &mut Ui) {
        use Cmd::*;
        hexa_ui::strip(ui, &hexa_ui::PHOTO);
        egui::Panel::top("menu").show(ui, |ui| egui::ScrollArea::horizontal().id_salt("menu-scroll").show(ui, |ui| egui::MenuBar::new().ui(ui, |ui| {
            let has = !self.docs.is_empty();
            ui.menu_button("File", |ui| {
                self.items(ui, &[Some(New), Some(Open)]);
                if crate::platform::DESKTOP { ui.menu_button("Open recent", |ui| { if self.prefs.recent.is_empty() { ui.label("Nothing yet"); } for p in self.prefs.recent.clone() { if ui.button(p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())).on_hover_text(p.display().to_string()).clicked() { ui.close(); self.open_path(&p) } } }); }
                self.items(ui, &[Some(Place), Some(AddFont), None, Some(Save), Some(SaveAs), Some(Export)]);
                if cfg!(not(any(target_arch = "wasm32", target_os = "android"))) { self.items(ui, &[Some(Batch)]) }
                self.items(ui, &[None, Some(Close)]);
                if crate::platform::DESKTOP { self.item(ui, Quit) }
            });
            ui.menu_button("Edit", |ui| self.items(ui, &[Some(Undo), Some(Redo), None, Some(Cut), Some(Copy), Some(CopyMerged), Some(Paste), Some(Clear), None, Some(FillFg), Some(FillBg), Some(StrokeSel), Some(HealSel), None, Some(Transform)]));
            ui.menu_button("Image", |ui| {
                ui.add_enabled_ui(has, |ui| ui.menu_button("Adjustments", |ui| for k in AdjKind::ALL { if ui.button(k.name()).clicked() { ui.close(); self.open_filter(LiveKind::Adjust(Adjustment::new(k))) } }));
                ui.add_enabled_ui(has, |ui| ui.menu_button("Looks", |ui| {
                    for (i, n) in ready::LOOKS.iter().enumerate() { if ui.button(*n).clicked() { ui.close(); self.set_look(Some(i)) } }
                    ui.separator();
                    let on = self.docs.get(self.cur).is_some_and(|s| ready::has_look(&s.doc));
                    if ui.add_enabled(on, eframe::egui::Button::new("Remove look")).clicked() { ui.close(); self.set_look(None) }
                }));
                ui.add_enabled_ui(has, |ui| ui.menu_button("Size for sharing", |ui| for (n, w, h) in ready::SHARE { if ui.button(n).clicked() { ui.close(); self.fill_shape(w, h) } }));
                ui.add_enabled_ui(has, |ui| ui.menu_button("Passport photos", |ui| for (i, p) in ready::PASSPORT.iter().enumerate() { if ui.button(p.0).clicked() { ui.close(); self.passport(i) } }));
                self.items(ui, &[Some(AutoTone), Some(AutoContrast), Some(Colors), None, Some(ImageSize), Some(CanvasSize), Some(CropSel), Some(Trim), Some(Frame), None, Some(RotCw), Some(RotCcw), Some(Rot180), Some(RotAny), Some(FlipH), Some(FlipV)]);
            });
            ui.menu_button("Layer", |ui| {
                self.items(ui, &[Some(LayerNew), Some(LayerDup), Some(LayerDel), None]);
                ui.add_enabled_ui(has, |ui| ui.menu_button("New adjustment layer", |ui| for k in AdjKind::ALL { if ui.button(k.name()).clicked() { ui.close(); self.add_adjustment(k) } }));
                ui.add_enabled_ui(has, |ui| ui.menu_button("Add effect", |ui| self.fx_menu(ui)));
                ui.menu_button("Mask", |ui| self.items(ui, &[Some(MaskAdd), Some(SelMask), Some(MaskInvert), Some(MaskApply), Some(MaskDel)]));
                self.items(ui, &[None, Some(LayerGroup), Some(LayerUngroup), Some(LayerClip), Some(LayerUp), Some(LayerDown), None, Some(LayerFlipH), Some(LayerFlipV), Some(LayerRaster), None, Some(LayerMerge), Some(LayerStamp), Some(LayerFlatten)]);
            });
            ui.menu_button("Animation", |ui| {
                self.items(ui, &[Some(Play), Some(FramePrev), Some(FrameNext), None, Some(FrameAdd), Some(FrameDraw), Some(FrameTween), Some(FrameDel), None, Some(FrameLeft), Some(FrameRight), Some(FrameReverse), None, Some(FramesFromLayers), Some(LayerAllFrames), Some(FrameFlatten), Some(AnimDel), None]);
                for (c, on) in [(Timeline, self.timeline), (Onion, self.prefs.onion)] { self.check(ui, c, on) }
            });
            ui.menu_button("Select", |ui| self.items(ui, &[Some(SelAll), Some(SelNone), Some(SelInv), None, Some(SelLayer), Some(SelRange), None, Some(SelFeather), Some(SelGrow), Some(SelShrink), Some(SelBorder), Some(SelSmooth), None, Some(SelMask)]));
            ui.menu_button("Filter", |ui| {
                self.items(ui, &[Some(LastFilter), None]);
                ui.add_enabled_ui(has, |ui| for (cat, fs) in Filter::MENU { ui.menu_button(*cat, |ui| for f in *fs { if ui.button(f.name()).clicked() { ui.close(); self.open_filter(LiveKind::filter(*f)) } }); });
            });
            ui.menu_button("View", |ui| { self.items(ui, &[Some(ZoomIn), Some(ZoomOut), Some(Fit), Some(Actual), None, Some(Grid), Some(Rulers), Some(Panels), None, Some(GuidesMid), Some(GuidesDel)]); self.check(ui, Snap, self.prefs.snap); let on = self.motion(); self.check(ui, Motion, on); if !crate::platform::WEB { self.items(ui, &[None, Some(Graphics)]) } });
            ui.menu_button("Help", |ui| self.items(ui, &[Some(Help)]));
        })));
    }
    /// A menu entry that can be on or off.
    fn check(&mut self, ui: &mut Ui, c: Cmd, mut on: bool) { if ui.add_enabled(self.enabled(c), egui::Checkbox::new(&mut on, c.label())).clicked() { ui.close(); let ctx = ui.ctx().clone(); self.run(&ctx, c) } }
    pub fn timeline_panel(&mut self, ui: &mut Ui) {
        let mut open = self.timeline && !self.docs.is_empty();
        egui::Panel::bottom("timeline").resizable(false).exact_size(124.0).show_collapsible(ui, &mut open, |ui| { ui.add_space(4.0); self.timeline(ui) });
    }
    fn fx_menu(&mut self, ui: &mut Ui) {
        for k in FxKind::ALL { if ui.button(k.name()).clicked() {
            ui.close();
            let ok = self.ds().and_then(|s| s.doc.active_mut()).is_some_and(|l| { let ok = !l.is_group() && !l.is_adjust(); if ok { l.fx.push(Effect::new(k)) } ok });
            if ok { self.live("Add effect") } else { self.say("Effects work on pixel, text and shape layers") }
        } }
    }
    pub fn options_bar(&mut self, ui: &mut Ui) {
        egui::Panel::top("options").exact_size(if self.compact { 46.0 } else { 38.0 }).show(ui, |ui| { egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal_centered(|ui| {
            ui.spacing_mut().slider_width = 90.0;
            if self.transform.is_some() { return self.transform_options(ui) }
            ui.strong(self.tool.info().0);
            ui.separator();
            let t = self.tool;
            if t.is_brush() || t == Tool::Quick {
                let spot = matches!(t, Tool::Quick);
                let b = self.brush();
                ui.label("Size");
                ui.add(egui::Slider::new(&mut b.size, 1.0..=2000.0).logarithmic(true).fixed_decimals(0)).accessible_name("Size");
                if spot { return }
                let pct = |ui: &mut Ui, n: &str, v: &mut f32| { let mut p = *v * 100.0; ui.label(n); if ui.add(egui::DragValue::new(&mut p).range(0.0..=100.0).fixed_decimals(0).suffix("%")).accessible_name(n).changed() { *v = p / 100.0 } };
                if t != Tool::Pencil { pct(ui, "Hardness", &mut b.hardness) }
                pct(ui, if matches!(t, Tool::Smudge | Tool::Blur | Tool::Sharpen | Tool::Dodge | Tool::Burn | Tool::Sponge) { "Strength" } else { "Opacity" }, &mut b.opacity);
                if t != Tool::Pencil { pct(ui, "Flow", &mut b.flow) }
                pct(ui, "Smoothing", &mut b.smoothing);
                if matches!(t, Tool::Brush | Tool::Pencil | Tool::Clone) { widgets::blend_combo(ui, "brush-mode", &mut b.mode, false, 110.0); }
                if t.mirrors() {
                    let m = &mut self.opts.mirror;
                    let name = match m { [false, false] => "Mirror: off", [true, false] => "Mirror: left and right", [false, true] => "Mirror: top and bottom", _ => "Mirror: both ways" };
                    ui.menu_button(name, |ui| { ui.checkbox(&mut m[0], "Left and right"); ui.checkbox(&mut m[1], "Top and bottom"); }).response.on_hover_text("Paints the mirror image too");
                }
                let b = self.brush();
                let mut reset = false;
                ui.menu_button("Brush tip", |ui| {
                    ui.set_min_width(240.0);
                    let mut s = |n: &str, v: &mut f32, lo: f32, hi: f32| widgets::slider(ui, n, v, lo, hi, false);
                    s("Spacing", &mut b.spacing, 0.01, 1.0); s("Roundness", &mut b.roundness, 0.05, 1.0); s("Angle", &mut b.angle, -180.0, 180.0); s("Scatter", &mut b.scatter, 0.0, 3.0); s("Size jitter", &mut b.size_jitter, 0.0, 1.0); s("Angle jitter", &mut b.angle_jitter, 0.0, 1.0);
                    ui.checkbox(&mut b.pressure_size, "Pen pressure changes size");
                    ui.checkbox(&mut b.pressure_opacity, "Pen pressure changes flow");
                    if ui.button("Reset brush").clicked() { reset = true; ui.close() }
                });
                if reset { self.prefs.brushes.remove(&t); }
                if t == Tool::Sponge { ui.selectable_value(&mut self.opts.sponge_up, true, "Saturate"); ui.selectable_value(&mut self.opts.sponge_up, false, "Desaturate"); }
                if matches!(t, Tool::Clone | Tool::Heal) { ui.checkbox(&mut self.opts.all_layers, "Sample all layers"); ui.toggle_value(&mut self.alt_once, "Set source").on_hover_text("Then tap the spot to copy from. With a keyboard, Alt+click does the same"); }
                return;
            }
            let o = &mut self.opts;
            if t.is_select() {
                for (c, n) in [(Combine::New, "New"), (Combine::Add, "Add"), (Combine::Subtract, "Subtract"), (Combine::Intersect, "Intersect")] { ui.selectable_value(&mut o.combine, c, n); }
                ui.separator();
                ui.label("Feather");
                ui.add(egui::DragValue::new(&mut o.feather).range(0.0..=250.0).speed(0.2).suffix(" px")).accessible_name("Feather");
            }
            if matches!(t, Tool::Wand | Tool::Bucket) { ui.label("Tolerance"); ui.add(egui::Slider::new(&mut o.tolerance, 0.0..=255.0).fixed_decimals(0)).accessible_name("Tolerance"); ui.checkbox(&mut o.contiguous, "Contiguous"); ui.checkbox(&mut o.all_layers, "All layers"); }
            if matches!(t, Tool::Bucket | Tool::Gradient) { let mut p = o.opacity * 100.0; ui.label("Opacity"); if ui.add(egui::DragValue::new(&mut p).range(1.0..=100.0).suffix("%")).accessible_name("Opacity").changed() { o.opacity = p / 100.0 } }
            match t {
                Tool::Gradient => {
                    for (i, n) in ["Linear", "Radial", "Angle", "Reflected", "Diamond"].iter().enumerate() { ui.selectable_value(&mut o.grad_type, i, *n); }
                    ui.checkbox(&mut o.grad_reverse, "Reverse");
                    ui.checkbox(&mut o.grad_from_colors, "Foreground to background");
                    if !o.grad_from_colors { ui.menu_button("Edit gradient", |ui| { ui.set_min_width(260.0); widgets::gradient_editor(ui, &mut o.gradient); }); }
                }
                Tool::Move => { ui.checkbox(&mut o.auto_select, "Auto-select layer"); if ui.button("Free transform").clicked() { self.begin_transform() } }
                Tool::Crop => {
                    egui::ComboBox::from_id_salt("ratio").selected_text(["Free", "1 : 1", "3 : 2", "4 : 3", "16 : 9", "4 : 5", "9 : 16"][o.crop_ratio.min(6)]).show_ui(ui, |ui| for (i, n) in ["Free", "1 : 1", "3 : 2", "4 : 3", "16 : 9", "4 : 5", "9 : 16"].iter().enumerate() { ui.selectable_value(&mut o.crop_ratio, i, *n); }).response.accessible_name("Aspect ratio");
                    if let Some(c) = self.crop { ui.label(format!("{:.0} × {:.0} px", c[2] - c[0], c[3] - c[1])); if ui.button("Crop").clicked() { self.apply_crop() } if ui.button("Cancel").clicked() { self.crop = None } } else { ui.label(RichText::new("Drag on the image, then press Enter").color(theme::DIM)); }
                }
                Tool::Pen => {
                    let n = self.pen.len();
                    ui.add_enabled_ui(n > 2, |ui| if ui.button("Make selection").clicked() { self.pen_selection() });
                    ui.add_enabled_ui(n > 1, |ui| if ui.button("Make shape layer").clicked() { self.pen_shape() });
                    ui.add_enabled_ui(n > 0, |ui| if ui.button("Clear").clicked() { self.pen.clear(); self.pen_closed = false });
                    ui.label(RichText::new(format!("Click for corners, drag for curves, {}+drag moves a point", super::ctrl(ui.ctx()))).color(theme::DIM));
                }
                Tool::Text => { font_controls(ui, &mut o.text); ui.label(RichText::new("Click the image to add text; edit it under Properties").color(theme::DIM)); }
                Tool::Eyedropper => { ui.label(RichText::new("Click picks the foreground color, Alt+click the background").color(theme::DIM)); }
                _ if t.is_shape() => {
                    if t != Tool::Line { ui.checkbox(&mut o.shape_fill, "Fill"); ui.checkbox(&mut o.shape_stroke, "Outline"); }
                    ui.label("Width"); ui.add(egui::DragValue::new(&mut o.shape_width).range(0.5..=500.0).suffix(" px")).accessible_name("Width");
                    if t == Tool::RectShape { ui.label("Corner radius"); ui.add(egui::DragValue::new(&mut o.radius).range(0.0..=2000.0)).accessible_name("Corner radius"); }
                    if matches!(t, Tool::Polygon | Tool::Star) { ui.label("Points"); ui.add(egui::DragValue::new(&mut o.sides).range(3.0..=60.0).fixed_decimals(0)).accessible_name("Points"); }
                }
                _ => {}
            }
        })); });
    }
    fn transform_options(&mut self, ui: &mut Ui) {
        ui.strong("Free transform");
        let mut ch = false;
        if let Some(t) = &mut self.transform {
            let (w, h, a) = t.metrics();
            let (mut nw, mut nh, mut na) = (w, h, a);
            ui.label("W"); ui.add(egui::DragValue::new(&mut nw).range(0.5..=5000.0).suffix("%").max_decimals(1)).accessible_name("W");
            ui.label("H"); ui.add(egui::DragValue::new(&mut nh).range(0.5..=5000.0).suffix("%").max_decimals(1)).accessible_name("H");
            ui.label("Angle"); ui.add(egui::DragValue::new(&mut na).range(-180.0..=180.0).suffix("°").max_decimals(1)).accessible_name("Angle");
            if (nw - w).abs() > 0.01 || (nh - h).abs() > 0.01 { t.scale(nw / w.max(0.01), nh / h.max(0.01)); ch = true }
            if (na - a).abs() > 0.01 { let q = t.quad; t.rotate(&q, na - a); ch = true }
            if ui.button("Flip H").clicked() { t.flip(true); ch = true }
            if ui.button("Flip V").clicked() { t.flip(false); ch = true }
            if ui.button("Rotate 90°").clicked() { let q = t.quad; t.rotate(&q, 90.0); ch = true }
        }
        ui.toggle_value(&mut self.distort, "Distort").on_hover_text(format!("Drag single corners. With a keyboard, hold {}", super::ctrl(ui.ctx())));
        sampling_combo(ui, &mut self.opts.sampling);
        if ch { self.nudge(0, 0) }
        if hexa_ui::primary(ui, &hexa_ui::PHOTO, "Apply").clicked() { self.commit_transform() }
        if ui.button("Cancel").clicked() { self.cancel_transform() }
    }
    pub fn toolbox(&mut self, ui: &mut Ui) {
        egui::Panel::left("tools").exact_size(74.0).resizable(false).show_collapsible(ui, &mut self.panels.clone(), |ui| egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(4.0);
            egui::Grid::new("toolgrid").min_col_width(28.0).spacing([2.0, 1.0]).show(ui, |ui| for (i, t) in Tool::ALL.into_iter().enumerate() {
                self.tool_button(ui, t, 28.0);
                if i % 2 == 1 { ui.end_row() }
            });
            ui.add_space(8.0);
            self.color_button(ui);
        }));
    }
    /// Bottom bars for phones: scrolling tools, undo and redo, and a sheet for one panel at a time.
    pub fn phone_bars(&mut self, ui: &mut Ui) {
        let has = !self.docs.is_empty();
        egui::Panel::bottom("phone-nav").exact_size(48.0).show(ui, |ui| egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let ctx = ui.ctx().clone();
            for c in [Cmd::Undo, Cmd::Redo] { if ui.add_enabled(self.enabled(c), egui::Button::new(c.label()).min_size(vec2(52.0, 38.0))).clicked() { self.run(&ctx, c) } }
            let mut sheets = [(Sheet::Layers, "Layers"), (Sheet::Color, "Color"), (Sheet::Properties, "Properties"), (Sheet::History, "History"), (Sheet::Frames, "Frames")];
            // An animation needs its frames within reach.
            if self.docs.get(self.cur).is_some_and(|s| !s.doc.anim.is_empty()) { sheets.rotate_right(1) }
            for (s, n) in sheets {
                let on = self.sheet == Some(s);
                if ui.add_enabled(has || s == Sheet::Color, egui::Button::new(n).selected(on).min_size(vec2(56.0, 38.0))).clicked() { self.sheet = if on { None } else { Some(s) } }
            }
        })));
        let landscape = ui.available_height() < 420.0;
        let mut open = self.sheet.is_some_and(|s| has || s == Sheet::Color);
        if let Some(s) = self.sheet { self.last_sheet = s }
        if has || self.last_sheet == Sheet::Color {
            let s = self.last_sheet;
            let body = |app: &mut App, ui: &mut Ui| match s {
                Sheet::Layers => app.layers_panel(ui),
                Sheet::Frames => { ui.add_space(4.0); app.timeline(ui) }
                s => { egui::ScrollArea::vertical().id_salt("sheet").auto_shrink([false, false]).show(ui, |ui| match s { Sheet::Color => app.color_panel(ui), Sheet::Properties => app.properties(ui), _ => app.history(ui) }); }
            };
            if landscape { egui::Panel::right("sheet").exact_size(340.0).resizable(false).show_collapsible(ui, &mut open, |ui| body(self, ui)); } else { let h = if s == Sheet::Frames { 136.0 } else { (ui.available_height() * 0.45).min(360.0) }; egui::Panel::bottom("sheet").exact_size(h).resizable(false).show_collapsible(ui, &mut open, |ui| body(self, ui)); }
        }
        let strip = |app: &mut App, ui: &mut Ui| { for t in Tool::ALL { app.tool_button(ui, t, 42.0) } app.color_button(ui) };
        if landscape { egui::Panel::left("phone-tools").exact_size(58.0).show(ui, |ui| egui::ScrollArea::vertical().show(ui, |ui| ui.vertical(|ui| strip(self, ui)))); }
        else { egui::Panel::bottom("phone-tools").exact_size(54.0).show(ui, |ui| egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal_centered(|ui| strip(self, ui)))); }
    }
    fn tool_button(&mut self, ui: &mut Ui, t: Tool, size: f32) {
        let (r, resp) = ui.allocate_exact_size(vec2(size, (size - 2.0).max(26.0)), Sense::click());
        let on = self.tool == t;
        let (n, k) = t.info();
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, n));
        let ctx = ui.ctx();
        let (a, h) = (ctx.animate_bool(resp.id.with("on"), on), ctx.animate_bool(resp.id.with("hover"), resp.hovered()));
        ui.painter().rect_filled(r, 3.0, theme::fade(theme::fade(Color32::TRANSPARENT, Color32::from_gray(74), h), theme::ACCENT, a));
        icons::draw(ui.painter(), Rect::from_center_size(r.center(), vec2(size, size) * 0.68), t, theme::fade(theme::TEXT, theme::BG, a));
        if resp.on_hover_text(format!("{n} ({})", k.name())).clicked() { self.set_tool(t) }
    }
    fn color_button(&mut self, ui: &mut Ui) {
        let (r, resp) = ui.allocate_exact_size(vec2(58.0, 50.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Swap colors"));
        let c = |v: [f32; 3]| { let v = v.map(to8); Color32::from_rgb(v[0], v[1], v[2]) };
        for (o, v) in [(vec2(22.0, 18.0), self.bg), (vec2(4.0, 2.0), self.fg)] { ui.painter().rect(Rect::from_min_size(r.min + o, vec2(30.0, 28.0)), 2.0, c(v), Stroke::new(1.5, Color32::from_gray(190)), egui::StrokeKind::Inside); }
        if resp.on_hover_text("Click to swap foreground and background (X)").clicked() { std::mem::swap(&mut self.fg, &mut self.bg) }
    }
    fn history(&mut self, ui: &mut Ui) {
        let mut go = None;
        if let Some(s) = self.docs.get(self.cur) { for (i, h) in s.hist.iter().enumerate() { let t = RichText::new(&h.0).color(if i > s.idx { theme::DIM } else { theme::TEXT }); if ui.push_id(i, |ui| ui.selectable_label(i == s.idx, t).clicked()).inner { go = Some(i) } } }
        if let Some(i) = go { self.finish_modes(false); if let Some(s) = self.ds() { s.jump(i) } }
    }
    pub fn tabs(&mut self, ui: &mut Ui) {
        if self.docs.is_empty() { return }
        egui::Panel::top("tabs").show(ui, |ui| egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal(|ui| {
            let (mut go, mut close) = (None, None);
            for (i, d) in self.docs.iter().enumerate() {
                let r = ui.selectable_label(i == self.cur, format!("{}{}  {:.0}%", d.name, if d.modified() { " *" } else { "" }, d.zoom * 100.0));
                if r.clicked() { go = Some(i) }
                if r.middle_clicked() || ui.small_button("×").on_hover_text("Close").clicked() { close = Some(i) }
            }
            if let Some(i) = go.filter(|i| *i != self.cur && self.dialog.is_none()) { self.finish_modes(true); self.cur = i; self.thumbs.clear() }
            if let Some(i) = close.filter(|_| self.dialog.is_none()) { self.close(i) }
        })));
    }
    pub fn status_bar(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("status").exact_size(24.0).show(ui, |ui| ui.horizontal_centered(|ui| {
            if let Some(s) = self.docs.get(self.cur) {
                ui.label(format!("{:.1}%", s.zoom * 100.0)); ui.separator();
                ui.label(format!("{} × {} px, {:.0} dpi", s.doc.w, s.doc.h, s.doc.dpi)); ui.separator();
                if let Some(c) = self.cursor { let (x, y) = (c[0].floor() as i32, c[1].floor() as i32); ui.label(format!("{x}, {y}")); if let Some(p) = s.pixel(x, y) { ui.label(format!("#{:02x}{:02x}{:02x} {}%", p[0], p[1], p[2], p[3] as u32 * 100 / 255)); } ui.separator(); }
                if s.edit_mask { ui.colored_label(theme::ACCENT, "Editing mask"); ui.separator(); }
            }
            if self.time < self.status.1 { let a = self.fading(ui.ctx()); ui.scope(|ui| { ui.set_opacity(a); ui.label(self.status.0.as_str()) }); }
        }));
    }
    /// Messages fade in and out.
    fn fading(&self, ctx: &egui::Context) -> f32 {
        let left = self.status.1 - self.time;
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((left - 0.3).clamp(0.0, 1.0)));
        if self.motion() { self.since(self.status.1 - 6.0, 0.2, ctx).min((left / 0.3) as f32) } else { 1.0 }
    }
    /// Phones have no status bar, so messages float over the bottom of the canvas. Touches pass through.
    pub fn toast(&self, ctx: &egui::Context, view: Rect) {
        if self.time >= self.status.1 || self.status.0.is_empty() { return }
        let a = self.fading(ctx);
        egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Foreground).interactable(false).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(view.center_bottom() - vec2(0.0, 12.0 * a)).show(ctx, |ui| {
            ui.set_opacity(a);
            egui::Frame::popup(ui.style()).show(ui, |ui| { ui.set_max_width((view.width() - 48.0).clamp(120.0, 420.0)); ui.add(egui::Label::new(self.status.0.as_str()).selectable(false).wrap()) });
        });
    }
    pub fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            let t = self.since(self.shown.1, 0.35, ui.ctx());
            ui.set_opacity(t);
            ui.add_space(ui.available_height() * 0.28 + 14.0 * (1.0 - t));
            ui.label(RichText::new("HexaPhoto").size(38.0).color(theme::TEXT));
            ui.label(RichText::new(if crate::platform::ANDROID || self.compact { "Start with one of these" } else { "Drop an image here, or start with one of these" }).color(theme::DIM));
            ui.add_space(14.0);
            let ctx = ui.ctx().clone();
            if hexa_ui::primary_sized(ui, &hexa_ui::PHOTO, "New image", vec2(200.0, 32.0)).clicked() { self.run(&ctx, Cmd::New) }
            if ui.add_sized([200.0, 32.0], egui::Button::new("Open…")).clicked() { self.run(&ctx, Cmd::Open) }
            ui.add_space(14.0);
            for p in self.prefs.recent.iter().take(6).cloned().collect::<Vec<_>>() { if ui.link(p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned())).on_hover_text(p.display().to_string()).clicked() { self.open_path(&p) } }
        });
    }
    pub fn side_panels(&mut self, ui: &mut Ui) {
        egui::Panel::right("side").default_size(350.0).size_range(340.0..=480.0).drag_to_open(false).show_collapsible(ui, &mut self.panels.clone(), |ui| {
            if self.docs.is_empty() { self.color_panel(ui); return }
            egui::Panel::bottom("layers").resizable(true).default_size(330.0).size_range(180.0..=700.0).show(ui, |ui| self.layers_panel(ui));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::CollapsingHeader::new("Color").default_open(true).show(ui, |ui| self.color_panel(ui));
                egui::CollapsingHeader::new("Properties").default_open(true).show(ui, |ui| self.properties(ui));
                egui::CollapsingHeader::new("Histogram").show(ui, |ui| { let (r, p) = ui.allocate_painter(vec2(ui.available_width(), 80.0), Sense::hover()); p.rect_filled(r.rect, 2.0, theme::WELL); widgets::histogram(&p, r.rect, &self.hist.1) });
                egui::CollapsingHeader::new("History").show(ui, |ui| self.history(ui));
            });
        });
    }
    fn color_panel(&mut self, ui: &mut Ui) {
        let c = self.fg.map(to8);
        let mut col = Color32::from_rgb(c[0], c[1], c[2]);
        ui.spacing_mut().slider_width = (ui.available_width() - 20.0).clamp(110.0, 150.0);
        if egui::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) { self.fg = [col.r(), col.g(), col.b()].map(|v| v as f32 / 255.0) }
        ui.horizontal(|ui| {
            ui.label("#");
            let id = ui.scope_id().with("hex");
            let cur = format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
            let mut s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| cur.clone());
            let r = ui.add(egui::TextEdit::singleline(&mut s).desired_width(64.0)).accessible_name("Hex color");
            if r.has_focus() {
                if r.changed() && s.len() == 6 && let Ok(v) = u32::from_str_radix(&s, 16) { self.fg = [(v >> 16) as u8, (v >> 8) as u8, v as u8].map(|v| v as f32 / 255.0) }
                ui.data_mut(|d| d.insert_temp(id, s));
            } else { ui.data_mut(|d| d.insert_temp(id, cur)); }
            if ui.button("Save swatch").clicked() { let c = self.fg; self.prefs.swatches.retain(|s| *s != c); self.prefs.swatches.push(c) }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let mut del = None;
            for (i, s) in self.prefs.swatches.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                let c = s.map(to8);
                ui.painter().rect(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, Color32::from_gray(90)), egui::StrokeKind::Inside);
                if resp.clicked() { self.fg = *s }
                if resp.on_hover_text("Click to use, right-click to remove").secondary_clicked() { del = Some(i) }
            }
            if let Some(i) = del { self.prefs.swatches.remove(i); }
        });
    }
    fn properties(&mut self, ui: &mut Ui) {
        let (hist, focus) = (self.hist.1, std::mem::take(&mut self.focus_text));
        if self.transform.is_some() { ui.label("Finish the transform to edit this layer."); return }
        let (mut name, mut moved) = (None, (0, 0, 0));
        if let Some(l) = self.ds().and_then(|s| s.doc.active_mut()) {
            ui.push_id(l.id, |ui| {
                match &mut l.kind {
                    LayerKind::Text(t) => {
                        let r = ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(2).desired_width(f32::INFINITY)).accessible_name("Text content");
                        if focus { r.request_focus(); let mut st = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default(); st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(t.text.chars().count())))); st.store(ui.ctx(), r.id) }
                        if r.changed() { let n: String = t.text.lines().next().unwrap_or("").chars().take(24).collect(); l.name = if n.trim().is_empty() { "Text".into() } else { n }; name = Some("Edit text") }
                        ui.horizontal_wrapped(|ui| if font_controls(ui, t) { name = Some("Text style") });
                        ui.horizontal(|ui| { if widgets::rgb(ui, &mut t.color) { name = Some("Text color") } for (i, n) in ["Left", "Center", "Right"].iter().enumerate() { if ui.selectable_value(&mut t.align, i as u8, *n).changed() { name = Some("Text alignment") } } });
                        if widgets::slider(ui, "Line spacing", &mut t.leading, 0.5, 4.0, false) | widgets::slider(ui, "Letter spacing", &mut t.tracking, -20.0, 200.0, false) { name = Some("Text spacing") }
                    }
                    LayerKind::Shape(s) => {
                        use crate::engine::shape::ShapeKind as K;
                        let mut ch = false;
                        let mut paint = |ui: &mut Ui, n: &str, v: &mut Option<[f32; 3]>| ui.horizontal(|ui| { let mut on = v.is_some(); if ui.checkbox(&mut on, n).changed() { *v = on.then_some([0.5; 3]); ch = true } if let Some(c) = v { ch |= widgets::rgb(ui, c) } });
                        if s.kind != K::Line { paint(ui, "Fill", &mut s.fill); }
                        paint(ui, "Outline", &mut s.stroke);
                        ch |= widgets::slider(ui, "Outline width", &mut s.width, 0.5, 200.0, false);
                        if s.kind == K::Rect { ch |= widgets::slider(ui, "Corner radius", &mut s.radius, 0.0, 500.0, false) }
                        if matches!(s.kind, K::Polygon | K::Star) { let mut n = s.sides as f32; if widgets::slider(ui, "Points", &mut n, 3.0, 60.0, true) { s.sides = n as u32; ch = true } }
                        if s.kind != K::Path { egui::Grid::new("geo").show(ui, |ui| for (n, p) in [("From", &mut s.p0), ("To", &mut s.p1)] { ui.label(n); for v in p { ch |= ui.add(egui::DragValue::new(v).max_decimals(1)).accessible_name(n).changed() } ui.end_row() }); }
                        if ch { name = Some("Edit shape") }
                    }
                    LayerKind::Adjust(a) => if widgets::adjustment(ui, a, &hist) { name = Some("Edit adjustment") },
                    LayerKind::Group { children, .. } => { ui.label(format!("Group with {} layers", children.len())); }
                    LayerKind::Raster(_) => { let from = (l.ox, l.oy); ui.horizontal(|ui| { ui.label("Position"); for (n, v) in [("X ", &mut l.ox), ("Y ", &mut l.oy)] { if ui.add(egui::DragValue::new(v).prefix(n)).accessible_name("Position").changed() { name = Some("Move") } } }); moved = (l.id, l.ox - from.0, l.oy - from.1); }
                }
                let mut del = None;
                for (i, e) in l.fx.iter_mut().enumerate() {
                    egui::CollapsingHeader::new(e.kind.name()).id_salt(i).default_open(true).show(ui, |ui| {
                        ui.horizontal(|ui| { if ui.checkbox(&mut e.on, "On").changed() { name = Some("Toggle effect") } if ui.button("Remove").clicked() { del = Some(i) } });
                        if e.kind != FxKind::Bevel && widgets::blend_combo(ui, "fxmode", &mut e.mode, false, 130.0) { name = Some("Effect") }
                        let ps = e.kind.params();
                        if e.p.len() != params::defaults(ps).len() { params::sanitize(ps, &mut e.p) }
                        if widgets::form(ui, ps, &mut e.p, 0) { name = Some("Effect") }
                        if e.kind == FxKind::GradientOverlay && widgets::gradient_editor(ui, &mut e.grad) { name = Some("Effect") }
                    });
                }
                if let Some(i) = del { l.fx.remove(i); name = Some("Remove effect") }
            });
        }
        if (moved.1, moved.2) != (0, 0) && let Some(s) = self.ds() { s.doc.moved(moved.0, moved.1, moved.2) }
        if let Some(n) = name { self.live(n) }
    }

    fn layers_panel(&mut self, ui: &mut Ui) {
        ui.add_space(3.0);
        let mut ch = None;
        if let Some(l) = self.ds().and_then(|s| s.doc.active_mut()) {
            ui.horizontal(|ui| {
                let g = l.is_group();
                if widgets::blend_combo(ui, "layer-mode", &mut l.mode, g, 124.0) { ch = Some("Blend mode") }
                for (n, v) in [("Opacity", &mut l.opacity), ("Fill", &mut l.fill)] { let mut p = *v * 100.0; if ui.add(egui::DragValue::new(&mut p).range(0.0..=100.0).fixed_decimals(0).suffix("%")).accessible_name(n).on_hover_text(n).changed() { *v = p / 100.0; ch = Some(n) } }
            });
            ui.horizontal(|ui| {
                ui.label("Lock");
                for (n, h, v) in [("Alpha", "Keep transparent pixels transparent", &mut l.lock_alpha), ("Pixels", "Prevent painting", &mut l.lock_pixels), ("Position", "Prevent moving", &mut l.lock_pos)] { if ui.toggle_value(v, n).on_hover_text(h).changed() { ch = Some("Lock") } }
                if ui.toggle_value(&mut l.clip, "Clip").on_hover_text("Show only where the layer below has content").changed() { ch = Some("Clipping") }
            });
        }
        if let Some(n) = ch { self.live(n) }
        // The footer claims its space first; the list takes exactly what is left.
        egui::Panel::bottom("layer-footer").exact_size(34.0).show(ui, |ui| ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 5.0;
            let ctx = ui.ctx().clone();
            for (n, c) in [("+ Layer", Cmd::LayerNew), ("Group", Cmd::LayerGroup), ("Mask", Cmd::MaskAdd)] { if ui.add_enabled(self.enabled(c), egui::Button::new(n)).on_hover_text(c.label()).clicked() { self.run(&ctx, c) } }
            ui.menu_button("Adjust", |ui| for k in AdjKind::ALL { if ui.button(k.name()).clicked() { ui.close(); self.add_adjustment(k) } });
            ui.menu_button("Effect", |ui| self.fx_menu(ui));
            if ui.button("Delete").clicked() { self.run(&ctx, Cmd::LayerDel) }
        }));
        let layers = self.docs[self.cur].doc.layers.clone();
        egui::ScrollArea::vertical().id_salt("layer-list").auto_shrink([false, false]).show(ui, |ui| { ui.spacing_mut().item_spacing.y = 1.0; for l in layers.iter().rev() { self.layer_row(ui, l, 0) } });
    }
    fn layer_row(&mut self, ui: &mut Ui, l: &Layer, depth: usize) {
        let active = self.docs[self.cur].doc.active == l.id;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &l.name));
        if !ui.is_rect_visible(r) && self.rename.as_ref().is_none_or(|n| n.0 != l.id) {
            // Long animations have hundreds of layers; draw only what can be seen.
            if let LayerKind::Group { children, open: true } = &l.kind { for c in children.iter().rev() { self.layer_row(ui, c, depth + 1) } }
            return;
        }
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let lit = |k: &str, on: bool| ctx.animate_bool(egui::Id::unique((k, l.id)), on);
        p.rect_filled(r, 2.0, theme::fade(theme::fade(Color32::from_gray(51), Color32::from_gray(58), lit("row-hover", resp.hovered())), theme::SELECT, lit("row-on", active)));
        // Eye toggle.
        let eye = Rect::from_min_size(r.min, vec2(24.0, 38.0));
        let er = ui.interact(eye, resp.id.with("eye"), Sense::click()).on_hover_text("Show or hide");
        let c = eye.center();
        let ec = if l.visible { theme::TEXT } else { Color32::from_gray(90) };
        p.add(egui::Shape::closed_line((0..16).map(|i| { let t = i as f32 / 16.0 * std::f32::consts::TAU; c + vec2(t.cos() * 7.0, t.sin() * 4.2) }).collect(), Stroke::new(1.2, ec)));
        if l.visible { p.circle_filled(c, 2.0, ec); } else { p.line_segment([c + vec2(-6.0, 5.0), c + vec2(6.0, -5.0)], Stroke::new(1.2, ec)); }
        if er.clicked() { if let Some(x) = self.docs[self.cur].doc.layer_mut(l.id) { x.visible = !x.visible } self.live("Layer visibility") }
        let mut x = r.left() + 28.0 + depth as f32 * 14.0;
        if l.clip { p.text(pos2(x + 5.0, r.center().y), egui::Align2::CENTER_CENTER, "↳", egui::FontId::proportional(14.0), theme::ACCENT); x += 14.0 }
        let (dw, dh) = { let d = &self.docs[self.cur].doc; (d.w as f32, d.h as f32) };
        let k = (38.0 / dw).min(30.0 / dh);
        let size = vec2((dw * k).max(8.0), (dh * k).max(8.0));
        let edit_mask = self.docs[self.cur].edit_mask;
        let mut cell = |app: &mut App, ui: &Ui, mask: bool| {
            let b = Rect::from_center_size(pos2(x + 19.0, r.center().y), size);
            x += 43.0;
            if !mask && (l.is_adjust() || l.is_group()) {
                if l.is_group() { let open = matches!(l.kind, LayerKind::Group { open: true, .. }); p.text(b.center(), egui::Align2::CENTER_CENTER, if open { "▼" } else { "▶" }, egui::FontId::proportional(13.0), theme::TEXT); }
                else { p.circle_stroke(b.center(), 8.0, Stroke::new(1.4, theme::TEXT)); p.add(egui::Shape::convex_polygon((0..=12).map(|i| { let t = (i as f32 * 15.0 - 90.0).to_radians(); b.center() + vec2(t.cos(), t.sin()) * 8.0 }).collect(), theme::TEXT, Stroke::NONE)); }
            } else {
                if !mask { widgets::checker(&p, b, 4.0) }
                let id = app.thumb(ui, l, mask, size, (dw, dh));
                p.image(id, b, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if active && mask == edit_mask && l.mask.is_some() { p.rect_stroke(b, 0.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Outside); }
            }
            let c = ui.interact(b, resp.id.with(("cell", mask)), Sense::click());
            if c.clicked() {
                if l.is_group() && !mask { let s = &mut app.docs[app.cur]; if let Some(LayerKind::Group { open, .. }) = s.doc.layer_mut(l.id).map(|l| &mut l.kind) { *open = !*open } }
                app.pick(l.id, mask);
            }
            if mask { c.context_menu(|ui| { if ui.button(if l.mask.as_ref().is_some_and(|m| m.enabled) { "Disable mask" } else { "Enable mask" }).clicked() { ui.close(); if let Some(m) = app.docs[app.cur].doc.layer_mut(l.id).and_then(|l| l.mask.as_mut()) { m.enabled = !m.enabled } app.live("Toggle mask") } app.pick_quiet(l.id); app.items(ui, &[Some(Cmd::MaskInvert), Some(Cmd::MaskApply), Some(Cmd::MaskDel)]) }); }
        };
        cell(self, ui, false);
        if l.mask.is_some() { cell(self, ui, true) }
        // Name, renamed by double-click.
        let nr = Rect::from_min_max(pos2(x + 2.0, r.top()), pos2(r.right() - 4.0, r.bottom()));
        if let Some((_, s)) = self.rename.as_mut().filter(|n| n.0 == l.id) {
            let t = ui.put(nr.shrink2(vec2(0.0, 7.0)), egui::TextEdit::singleline(s)).accessible_name("Layer name");
            if t.lost_focus() { if let Some((id, n)) = self.rename.take() && !n.trim().is_empty() { if let Some(x) = self.docs[self.cur].doc.layer_mut(id) { x.name = n } self.live("Rename layer") } } else { t.request_focus() }
        } else {
            let pn = p.with_clip_rect(nr.intersect(p.clip_rect()));
            let sub = match &l.kind { LayerKind::Text(_) => "Text", LayerKind::Shape(_) => "Shape", LayerKind::Adjust(a) if a.kind.name() != l.name => a.kind.name(), _ => "" };
            let fx = if l.fx.is_empty() { String::new() } else { format!("{} fx", l.fx.len()) };
            let sub = [sub, fx.as_str(), if l.lock_alpha || l.lock_pixels || l.lock_pos { "locked" } else { "" }].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            let two = !sub.is_empty();
            pn.text(nr.left_center() + vec2(2.0, if two { -7.0 } else { 0.0 }), egui::Align2::LEFT_CENTER, &l.name, egui::FontId::proportional(13.0), if l.visible { theme::TEXT } else { theme::DIM });
            if two { pn.text(nr.left_center() + vec2(2.0, 8.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(10.5), theme::DIM); }
        }
        if resp.clicked() { self.pick(l.id, false) }
        if resp.double_clicked() { self.rename = Some((l.id, l.name.clone())) }
        resp.dnd_set_drag_payload(l.id);
        let place = ui.input(|i| i.pointer.latest_pos()).map(|q| { let t = (q.y - r.top()) / r.height(); if l.is_group() && (0.25..0.75).contains(&t) { Place::Into } else if t < 0.5 { Place::Above } else { Place::Below } }).unwrap_or(Place::Above);
        if resp.dnd_hover_payload::<u64>().is_some_and(|q| *q != l.id) {
            let s = Stroke::new(2.0, theme::ACCENT);
            match place { Place::Into => { p.rect_stroke(r, 2.0, s, egui::StrokeKind::Inside); } Place::Above => { p.line_segment([r.left_top(), r.right_top()], s); } Place::Below => { p.line_segment([r.left_bottom(), r.right_bottom()], s); } }
        }
        if let Some(q) = resp.dnd_release_payload::<u64>() { let s = &mut self.docs[self.cur]; if s.doc.move_layer(*q, l.id, place) { s.touch_all(); s.commit("Reorder") } }
        resp.context_menu(|ui| { self.pick_quiet(l.id); self.items(ui, &[Some(Cmd::LayerDup), Some(Cmd::LayerDel), Some(Cmd::LayerGroup), Some(Cmd::LayerUngroup), Some(Cmd::LayerClip), None, Some(Cmd::LayerRaster), Some(Cmd::LayerMerge), Some(Cmd::SelLayer), Some(Cmd::LayerAllFrames), None, Some(Cmd::MaskAdd), Some(Cmd::MaskDel)]) });
        if let LayerKind::Group { children, open: true } = &l.kind { for c in children.iter().rev() { self.layer_row(ui, c, depth + 1) } }
    }
    fn pick(&mut self, id: u64, mask: bool) {
        if self.docs[self.cur].doc.active != id { self.commit_transform(); self.pick_quiet(id) }
        self.docs[self.cur].edit_mask = mask;
    }
    fn pick_quiet(&mut self, id: u64) { let s = &mut self.docs[self.cur]; if s.doc.active != id { s.flush(); s.doc.active = id; s.edit_mask = false } }
    fn thumb(&mut self, ui: &Ui, l: &Layer, mask: bool, size: egui::Vec2, doc: (f32, f32)) -> egui::TextureId {
        let rev = if mask { l.mask.as_ref().map_or(0, |m| m.map.rev()) } else { l.pixels().rev() } ^ ((l.ox as u64) << 40) ^ ((l.oy as u64) << 20);
        let key = (l.id, mask);
        let busy = ui.input(|i| i.pointer.any_down());
        if let Some((r, t)) = self.thumbs.get(&key) && (*r == rev || busy) { return t.id() }
        let (w, h) = ((size.x * 2.0) as usize, (size.y * 2.0) as usize);
        let px = (0..w * h).map(|i| {
            let x = ((i % w) as f32 + 0.5) / w as f32 * doc.0;
            let y = ((i / w) as f32 + 0.5) / h as f32 * doc.1;
            let (x, y) = (x as i32 - l.ox, y as i32 - l.oy);
            if mask { Color32::from_gray(l.mask.as_ref().map_or(255, |m| m.map.get(x, y))) } else { let p = l.pixels().get(x, y); Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]) }
        }).collect();
        let t = ui.ctx().load_texture("thumb", egui::ColorImage::new([w, h], px), egui::TextureOptions::LINEAR);
        let id = t.id();
        if self.thumbs.len() > 500 { self.thumbs.clear() }
        self.thumbs.insert(key, (rev, t));
        id
    }
}
fn font_controls(ui: &mut Ui, t: &mut text::TextData) -> bool {
    let mut ch = false;
    egui::ComboBox::from_id_salt("font").selected_text(t.family.as_str()).width(150.0).height(380.0).show_ui(ui, |ui| for f in text::families().iter() { if ui.selectable_label(*f == t.family, f).clicked() { t.family = f.clone(); ch = true } }).response.accessible_name("Font");
    ch |= ui.add(egui::DragValue::new(&mut t.size).range(1.0..=2000.0).suffix(" px")).accessible_name("Font size").changed();
    ch |= ui.toggle_value(&mut t.bold, "Bold").changed();
    ch |= ui.toggle_value(&mut t.italic, "Italic").changed();
    ch
}
