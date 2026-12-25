//! Tool definitions and their line icons, drawn on a 20x20 grid.
use eframe::egui::{Color32, Key, Painter, Pos2, Rect, Shape, Stroke, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Tool {
    Move, Marquee, Ellipse, Lasso, PolyLasso, Wand, Quick, Crop, Eyedropper, SpotHeal, Heal, Clone, Brush, Pencil, Eraser, Bucket, Gradient, Smudge, Blur, Sharpen, Dodge, Burn, Sponge, Pen, Text,
    RectShape, OvalShape, Polygon, Star, Line, Hand, Zoom,
}
use Tool::*;
impl Tool {
    pub const ALL: [Tool; 32] = [Move, Marquee, Ellipse, Lasso, PolyLasso, Wand, Quick, Crop, Eyedropper, SpotHeal, Heal, Clone, Brush, Pencil, Eraser, Bucket, Gradient, Smudge, Blur, Sharpen, Dodge, Burn, Sponge, Pen, Text, RectShape, OvalShape, Polygon, Star, Line, Hand, Zoom];
    pub fn info(self) -> (&'static str, Key) {
        match self {
            Move => ("Move", Key::V), Marquee => ("Rectangular marquee", Key::M), Ellipse => ("Elliptical marquee", Key::M), Lasso => ("Lasso", Key::L), PolyLasso => ("Polygonal lasso", Key::L),
            Wand => ("Magic wand", Key::W), Quick => ("Quick selection", Key::W), Crop => ("Crop", Key::C), Eyedropper => ("Eyedropper", Key::I), SpotHeal => ("Spot healing brush", Key::J), Heal => ("Healing brush", Key::J),
            Clone => ("Clone stamp", Key::S), Brush => ("Brush", Key::B), Pencil => ("Pencil", Key::B), Eraser => ("Eraser", Key::E), Bucket => ("Paint bucket", Key::G), Gradient => ("Gradient", Key::G),
            Smudge => ("Smudge", Key::R), Blur => ("Blur brush", Key::R), Sharpen => ("Sharpen brush", Key::R), Dodge => ("Dodge", Key::O), Burn => ("Burn", Key::O), Sponge => ("Sponge", Key::O),
            Pen => ("Pen", Key::P), Text => ("Text", Key::T), RectShape => ("Rectangle", Key::U), OvalShape => ("Ellipse", Key::U), Polygon => ("Polygon", Key::U), Star => ("Star", Key::U), Line => ("Line", Key::U),
            Hand => ("Hand", Key::H), Zoom => ("Zoom", Key::Z),
        }
    }
    pub fn is_brush(self) -> bool { matches!(self, SpotHeal | Heal | Clone | Brush | Pencil | Eraser | Smudge | Blur | Sharpen | Dodge | Burn | Sponge) }
    /// Whether it can paint the mirror image too.
    pub fn mirrors(self) -> bool { self.is_brush() && !matches!(self, SpotHeal | Heal | Clone | Smudge) }
    pub fn is_select(self) -> bool { matches!(self, Marquee | Ellipse | Lasso | PolyLasso | Wand | Quick) }
    pub fn is_shape(self) -> bool { matches!(self, RectShape | OvalShape | Polygon | Star | Line) }
}

pub fn draw(p: &Painter, r: Rect, t: Tool, c: Color32) {
    let k = r.width() / 20.0;
    let at = |x: f32, y: f32| -> Pos2 { r.min + vec2(x, y) * k };
    let s = Stroke::new(1.5 * k, c);
    let line = |v: &[(f32, f32)]| { p.add(Shape::line(v.iter().map(|q| at(q.0, q.1)).collect(), s)); };
    let shut = |v: &[(f32, f32)]| { p.add(Shape::closed_line(v.iter().map(|q| at(q.0, q.1)).collect(), s)); };
    let full = |v: &[(f32, f32)]| { p.add(Shape::convex_polygon(v.iter().map(|q| at(q.0, q.1)).collect(), c, Stroke::NONE)); };
    let ring = |x: f32, y: f32, q: f32| { p.circle_stroke(at(x, y), q * k, s); };
    let dot = |x: f32, y: f32, q: f32| { p.circle_filled(at(x, y), q * k, c); };
    let dash = |v: Vec<(f32, f32)>| { p.extend(Shape::dashed_line(&v.iter().map(|q| at(q.0, q.1)).collect::<Vec<_>>(), s, 2.4 * k, 1.8 * k)); };
    let arc = |x: f32, y: f32, rx: f32, ry: f32, a: f32, b: f32| -> Vec<(f32, f32)> { (0..=20).map(|i| { let t = (a + (b - a) * i as f32 / 20.0).to_radians(); (x + rx * t.cos(), y + ry * t.sin()) }).collect() };
    match t {
        Move => { line(&[(10.0, 2.5), (10.0, 17.5)]); line(&[(2.5, 10.0), (17.5, 10.0)]); for (a, b, d) in [((8.0, 4.5), (10.0, 2.0), (12.0, 4.5)), ((8.0, 15.5), (10.0, 18.0), (12.0, 15.5)), ((4.5, 8.0), (2.0, 10.0), (4.5, 12.0)), ((15.5, 8.0), (18.0, 10.0), (15.5, 12.0))] { line(&[a, b, d]) } }
        Marquee => dash(vec![(3.0, 4.0), (17.0, 4.0), (17.0, 16.0), (3.0, 16.0), (3.0, 4.0)]),
        Ellipse => dash(arc(10.0, 10.0, 7.5, 6.5, 0.0, 360.0)),
        Lasso => { line(&arc(10.0, 8.0, 7.0, 5.0, 120.0, 460.0)); line(&[(6.5, 12.2), (5.0, 14.5), (7.0, 17.5)]) }
        PolyLasso => { shut(&[(3.0, 5.0), (12.0, 3.0), (17.0, 9.0), (10.0, 13.0), (6.0, 12.0)]); line(&[(6.0, 12.0), (4.5, 17.5)]) }
        Wand => { line(&[(3.0, 17.0), (11.0, 9.0)]); for (a, b) in [((14.0, 2.0), (14.0, 5.0)), ((14.0, 9.0), (14.0, 12.0)), ((9.0, 6.0), (11.5, 6.5)), ((16.5, 7.0), (19.0, 7.0))] { line(&[a, b]) } }
        Quick => { dash(arc(8.0, 8.0, 5.5, 5.5, 0.0, 360.0)); line(&[(9.0, 9.0), (17.0, 17.0)]); dot(9.0, 9.0, 2.0) }
        Crop => { line(&[(5.5, 1.5), (5.5, 14.5), (18.5, 14.5)]); line(&[(1.5, 5.5), (14.5, 5.5), (14.5, 18.5)]) }
        Eyedropper => { line(&[(3.0, 17.0), (4.0, 13.5), (11.0, 6.5)]); line(&[(3.0, 17.0), (6.5, 16.0), (13.5, 9.0)]); line(&[(9.5, 5.0), (15.0, 10.5)]); dot(15.0, 5.0, 2.8) }
        SpotHeal | Heal => {
            shut(&[(3.0, 12.0), (12.0, 3.0), (17.0, 8.0), (8.0, 17.0)]);
            if t == SpotHeal { dot(10.0, 10.0, 1.8) } else { line(&[(7.8, 10.0), (12.2, 10.0)]); line(&[(10.0, 7.8), (10.0, 12.2)]) }
        }
        Clone => { ring(10.0, 5.0, 2.8); line(&[(9.0, 7.6), (8.0, 11.5)]); line(&[(11.0, 7.6), (12.0, 11.5)]); shut(&[(4.0, 11.5), (16.0, 11.5), (16.0, 14.5), (4.0, 14.5)]); line(&[(4.0, 17.5), (16.0, 17.5)]) }
        Brush => { line(&[(17.5, 2.5), (9.5, 10.5)]); full(&[(9.0, 9.0), (11.0, 11.0), (8.5, 15.5), (3.0, 17.0), (5.0, 11.5)]) }
        Pencil => { shut(&[(3.0, 17.0), (4.0, 13.0), (14.0, 3.0), (17.0, 6.0), (7.0, 16.0)]); line(&[(12.0, 5.0), (15.0, 8.0)]) }
        Eraser => { shut(&[(2.5, 13.0), (11.0, 4.5), (17.0, 10.5), (11.0, 16.5), (6.0, 16.5)]); line(&[(6.8, 8.7), (12.8, 14.7)]) }
        Bucket => { shut(&[(3.0, 10.0), (9.5, 3.5), (16.0, 10.0), (9.5, 16.5)]); line(&[(3.0, 10.0), (16.0, 10.0)]); dot(17.5, 14.5, 1.7) }
        Gradient => { shut(&[(2.5, 5.0), (17.5, 5.0), (17.5, 15.0), (2.5, 15.0)]); for i in 0..5 { let x = 4.0 + i as f32 * 1.7; p.line_segment([at(x, 5.0), at(x, 15.0)], Stroke::new((1.9 - i as f32 * 0.35) * k, c)); } }
        Smudge => { line(&arc(9.0, 8.0, 5.0, 5.0, 150.0, 380.0)); line(&[(13.7, 9.7), (13.0, 14.0), (8.0, 17.5)]); line(&[(4.7, 10.5), (6.0, 13.0), (3.0, 17.0)]) }
        Blur => { line(&[(10.0, 2.5), (5.6, 10.0)]); line(&[(10.0, 2.5), (14.4, 10.0)]); line(&arc(10.0, 12.3, 5.0, 5.0, -28.0, 208.0)) }
        Sharpen => { shut(&[(10.0, 2.5), (17.0, 16.5), (3.0, 16.5)]); line(&[(10.0, 7.5), (10.0, 13.5)]) }
        Dodge => { ring(10.0, 6.5, 4.3); line(&[(10.0, 10.8), (10.0, 18.0)]) }
        Burn => { ring(10.0, 10.0, 4.0); for i in 0..8 { let (a, b) = (i as f32 * 45f32).to_radians().sin_cos(); line(&[(10.0 + b * 6.0, 10.0 + a * 6.0), (10.0 + b * 8.2, 10.0 + a * 8.2)]) } }
        Sponge => { p.rect_stroke(Rect::from_min_max(at(2.5, 5.5), at(17.5, 14.5)), 3.0 * k, s, eframe::egui::StrokeKind::Middle); dot(7.0, 9.0, 1.2); dot(12.0, 11.5, 1.4); dot(13.5, 8.0, 0.9) }
        Pen => { shut(&[(10.0, 2.0), (15.0, 9.5), (12.5, 15.0), (7.5, 15.0), (5.0, 9.5)]); line(&[(10.0, 2.5), (10.0, 9.0)]); dot(10.0, 10.0, 1.4); line(&[(7.0, 18.0), (13.0, 18.0)]) }
        Text => { line(&[(4.0, 6.0), (4.0, 3.5), (16.0, 3.5), (16.0, 6.0)]); line(&[(10.0, 3.5), (10.0, 16.5)]); line(&[(7.5, 16.5), (12.5, 16.5)]) }
        RectShape => shut(&[(3.0, 5.0), (17.0, 5.0), (17.0, 15.0), (3.0, 15.0)]),
        OvalShape => line(&arc(10.0, 10.0, 7.5, 6.0, 0.0, 360.0)),
        Polygon => shut(&(0..6).map(|i| { let a = (i as f32 * 60.0 - 90.0).to_radians(); (10.0 + 7.5 * a.cos(), 10.0 + 7.5 * a.sin()) }).collect::<Vec<_>>()),
        Star => shut(&(0..10).map(|i| { let a = (i as f32 * 36.0 - 90.0).to_radians(); let q = if i % 2 == 0 { 8.0 } else { 3.6 }; (10.0 + q * a.cos(), 10.5 + q * a.sin()) }).collect::<Vec<_>>()),
        Line => line(&[(3.5, 16.5), (16.5, 3.5)]),
        Hand => { line(&[(5.0, 11.0), (3.0, 8.5)]); line(&[(5.0, 11.0), (8.0, 17.0), (14.0, 17.0), (16.5, 12.0), (16.5, 6.5)]); for (x, y) in [(6.8, 4.5), (10.0, 3.0), (13.3, 4.0)] { line(&[(x, 10.0), (x, y)]) } }
        Zoom => { ring(8.5, 8.5, 5.5); line(&[(12.5, 12.5), (17.5, 17.5)]) }
    }
}
