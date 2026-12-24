//! Text rasterisation with installed system fonts.
use super::tiles::*;
use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TextData {
    pub text: String,
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub size: f32,
    pub color: [f32; 3],
    /// 0 left, 1 centre, 2 right.
    pub align: u8,
    pub leading: f32,
    pub tracking: f32,
}
impl Default for TextData {
    fn default() -> Self {
        Self { text: "Text".into(), family: DEFAULT_FAMILY.into(), bold: false, italic: false, size: 72.0, color: [0.0; 3], align: 0, leading: 1.2, tracking: 0.0 }
    }
}
fn db() -> &'static RwLock<fontdb::Database> {
    static DB: OnceLock<RwLock<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut d = fontdb::Database::new();
        // Windows and Android have a known default font; elsewhere the app brings its own.
        #[cfg(not(any(windows, target_os = "android")))]
        for f in [
            include_bytes!("../../assets/fonts/Lato-Regular.ttf").as_slice(), include_bytes!("../../assets/fonts/Lato-Bold.ttf"), include_bytes!("../../assets/fonts/Lato-Italic.ttf"),
            include_bytes!("../../assets/fonts/PTSerif-Regular.ttf"), include_bytes!("../../assets/fonts/PTSerif-Bold.ttf"), include_bytes!("../../assets/fonts/Pacifico-Regular.ttf"),
        ] { d.load_font_data(f.to_vec()); }
        #[cfg(target_os = "android")]
        d.load_fonts_dir("/system/fonts");
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        d.load_system_fonts();
        RwLock::new(d)
    })
}
/// Adds a font file for this session and returns its family name.
pub fn add_font(bytes: Vec<u8>) -> Option<String> {
    let mut d = db().write().unwrap_or_else(|e| e.into_inner());
    let ids = d.load_font_source(fontdb::Source::Binary(Arc::new(bytes)));
    let name = ids.first().and_then(|i| d.face(*i)).and_then(|f| f.families.first()).map(|n| n.0.clone());
    drop(d);
    if name.is_some() { *FAMILIES.write().unwrap_or_else(|e| e.into_inner()) = None }
    name
}
static FAMILIES: RwLock<Option<Arc<Vec<String>>>> = RwLock::new(None);
pub fn families() -> Arc<Vec<String>> {
    if let Some(f) = &*FAMILIES.read().unwrap_or_else(|e| e.into_inner()) { return f.clone() }
    let mut v: Vec<String> = db().read().unwrap_or_else(|e| e.into_inner()).faces().filter_map(|f| f.families.first().map(|n| n.0.clone())).collect();
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    let v = Arc::new(v);
    *FAMILIES.write().unwrap_or_else(|e| e.into_inner()) = Some(v.clone());
    v
}
pub const DEFAULT_FAMILY: &str = if cfg!(windows) { "Segoe UI" } else if cfg!(target_os = "android") { "Roboto" } else { "Lato" };
impl TextData {
    /// Renders with the first line's top at y = 0 and the alignment anchor at x = 0.
    pub fn render(&self) -> Pixels {
        use fontdb::{Family, Query, Stretch, Style, Weight};
        let q = Query {
            families: &[Family::Name(&self.family), Family::Name(DEFAULT_FAMILY), Family::Name("Arial"), Family::SansSerif],
            weight: if self.bold { Weight::BOLD } else { Weight::NORMAL },
            style: if self.italic { Style::Italic } else { Style::Normal },
            stretch: Stretch::Normal,
        };
        let d = db().read().unwrap_or_else(|e| e.into_inner());
        let Some(id) = d.query(&q) else { return Pixels::blank() };
        d.with_face_data(id, |data, index| FontRef::try_from_slice_and_index(data, index).ok().map(|f| self.draw(&f))).flatten().unwrap_or_else(Pixels::blank)
    }
    fn draw(&self, font: &FontRef) -> Pixels {
        let scale = PxScale::from(self.size.clamp(1.0, 4000.0));
        let sf = font.as_scaled(scale);
        let mut glyphs: Vec<Glyph> = vec![];
        for (n, line) in self.text.split('\n').enumerate() {
            let y = sf.ascent() + n as f32 * self.size * self.leading;
            let start = glyphs.len();
            let mut x = 0.0;
            let mut prev = None;
            for ch in line.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    x += sf.kern(p, id);
                }
                glyphs.push(id.with_scale_and_position(scale, point(x, y)));
                x += sf.h_advance(id) + self.tracking;
                prev = Some(id);
            }
            let shift = match self.align { 1 => -x / 2.0, 2 => -x, _ => 0.0 };
            glyphs[start..].iter_mut().for_each(|g| g.position.x += shift);
        }
        let outlines: Vec<_> = glyphs.into_iter().filter_map(|g| font.outline_glyph(g)).collect();
        let r = outlines.iter().fold(IRect::EMPTY, |r, o| {
            let b = o.px_bounds();
            r.union(&IRect::new(b.min.x as i32, b.min.y as i32, b.max.x as i32 + 1, b.max.y as i32 + 1))
        });
        if r.is_empty() || r.len() > 400_000_000 {
            return Pixels::blank();
        }
        let mut cov = vec![0f32; r.len()];
        for o in &outlines {
            let b = o.px_bounds();
            let (bx, by) = (b.min.x as i32 - r.x0, b.min.y as i32 - r.y0);
            o.draw(|x, y, c| {
                let (px, py) = (bx + x as i32, by + y as i32);
                if px >= 0 && py >= 0 && px < r.w() && py < r.h() {
                    let v = &mut cov[(py * r.w() + px) as usize];
                    *v = (*v + c).min(1.0);
                }
            });
        }
        let c = self.color.map(to8);
        let px: Vec<[u8; 4]> = cov.iter().map(|v| if *v <= 0.0 { [0; 4] } else { [c[0], c[1], c[2], to8(*v)] }).collect();
        TileMap::from_vec(r, &px, [0; 4])
    }
}
