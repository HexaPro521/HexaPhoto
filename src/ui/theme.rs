//! Neutral graphite look so surrounding UI does not bias colour judgement.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, vec2};
pub const BG: Color32 = Color32::from_rgb(33, 33, 34);
pub const PANEL: Color32 = Color32::from_rgb(46, 46, 48);
pub const WELL: Color32 = Color32::from_rgb(27, 27, 28);
pub const LINE: Color32 = Color32::from_rgb(62, 62, 65);
pub const TEXT: Color32 = Color32::from_rgb(218, 218, 220);
pub const DIM: Color32 = Color32::from_rgb(150, 150, 154);
pub const ACCENT: Color32 = Color32::from_rgb(232, 163, 61);

/// Blends two colors for hover and selection changes.
pub fn fade(a: Color32, b: Color32, t: f32) -> Color32 { a.lerp_to_gamma(b, t) }
/// Fast start, gentle stop.
pub fn ease(t: f32) -> f32 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3) }

pub fn apply(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let mut add = |name: &str, b: Vec<u8>, first: bool| {
        f.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(b)));
        for fam in [FontFamily::Proportional, FontFamily::Monospace] {
            let v = f.families.entry(fam.clone()).or_default();
            if first && fam == FontFamily::Proportional { v.insert(0, name.into()) } else { v.push(name.into()) }
        }
    };
    #[cfg(not(any(windows, target_os = "android")))]
    add("lato", include_bytes!("../../assets/fonts/Lato-Regular.ttf").to_vec(), true);
    #[cfg(target_os = "android")]
    if let Ok(b) = std::fs::read("/system/fonts/Roboto-Regular.ttf") { add("roboto", b, true) }
    // The few symbols the interface uses, for fonts that lack them.
    add("symbols", include_bytes!("../../assets/fonts/Symbols.ttf").to_vec(), false);
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (file, first) in [("segoeui.ttf", true), ("seguisym.ttf", false)] { if cfg!(windows) && let Ok(b) = std::fs::read(format!("{dir}\\Fonts\\{file}")) { add(file, b, first) } }
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = WELL;
        v.faint_bg_color = Color32::from_rgb(52, 52, 54);
        v.selection.bg_fill = Color32::from_rgb(112, 78, 28);
        v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(255, 226, 180));
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        for (x, bg) in [(&mut w.noninteractive, PANEL), (&mut w.inactive, Color32::from_rgb(64, 64, 67)), (&mut w.hovered, Color32::from_rgb(78, 78, 82)), (&mut w.active, Color32::from_rgb(92, 92, 97)), (&mut w.open, Color32::from_rgb(70, 70, 74))] {
            x.bg_fill = bg;
            x.weak_bg_fill = bg;
            x.corner_radius = CornerRadius::same(3);
            x.fg_stroke = Stroke::new(1.0, TEXT);
            x.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(7.0, 3.0);
        s.spacing.slider_width = 150.0;
        s.interaction.selectable_labels = false;
    });
}
