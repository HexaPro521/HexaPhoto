//! Neutral graphite look so surrounding UI does not bias colour judgement.
use eframe::egui::{self, Color32, FontData, FontFamily};
use hexa_ui::{PHOTO, Palette};

const P: Palette = Palette::dark(&PHOTO);
pub const BG: Color32 = P.bg;
pub const PANEL: Color32 = P.panel;
pub const WELL: Color32 = P.bg;
pub const LINE: Color32 = P.line;
pub const TEXT: Color32 = P.text;
pub const DIM: Color32 = P.dim;
pub const ACCENT: Color32 = P.accent;
pub const SELECT: Color32 = P.select;

/// Blends two colors for hover and selection changes.
pub fn fade(a: Color32, b: Color32, t: f32) -> Color32 { a.lerp_to_gamma(b, t) }
/// Fast start, gentle stop.
pub fn ease(t: f32) -> f32 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3) }

pub fn apply(ctx: &egui::Context) {
    let mut f = hexa_ui::fonts();
    // The few symbols the interface uses, for fonts that lack them.
    f.font_data.insert("symbols".into(), std::sync::Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/Symbols.ttf"))));
    for fam in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name(hexa_ui::BOLD.into())] { f.families.entry(fam).or_default().push("symbols".into()) }
    ctx.set_fonts(f);
    hexa_ui::install(ctx, &PHOTO);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| s.spacing.slider_width = 150.0);
}
