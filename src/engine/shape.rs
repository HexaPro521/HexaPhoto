//! Vector shapes and paths, rasterised with tiny-skia.
use super::select::Mask;
use super::tiles::*;
use serde::{Deserialize, Serialize};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum ShapeKind { Rect, Ellipse, Polygon, Star, Line, Path }

/// Bezier anchor: point plus incoming and outgoing handles (absolute).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Anchor {
    pub p: [f32; 2],
    pub a: [f32; 2],
    pub b: [f32; 2],
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ShapeData {
    pub kind: ShapeKind,
    /// Corner to corner in layer-local space; endpoints for lines.
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub radius: f32,
    pub sides: u32,
    pub fill: Option<[f32; 3]>,
    pub stroke: Option<[f32; 3]>,
    pub width: f32,
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}
pub fn anchors_path(v: &[Anchor], closed: bool) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let first = v.first()?;
    pb.move_to(first.p[0], first.p[1]);
    let mut seg = |a: &Anchor, b: &Anchor| pb.cubic_to(a.b[0], a.b[1], b.a[0], b.a[1], b.p[0], b.p[1]);
    v.windows(2).for_each(|w| seg(&w[0], &w[1]));
    if closed && v.len() > 1 {
        seg(&v[v.len() - 1], first);
        pb.close();
    }
    pb.finish()
}
impl ShapeData {
    pub fn path(&self) -> Option<Path> {
        let (x0, x1) = (self.p0[0].min(self.p1[0]), self.p0[0].max(self.p1[0]));
        let (y0, y1) = (self.p0[1].min(self.p1[1]), self.p0[1].max(self.p1[1]));
        let mut pb = PathBuilder::new();
        match self.kind {
            ShapeKind::Rect => {
                let r = self.radius.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
                if r < 0.1 {
                    pb.push_rect(Rect::from_ltrb(x0, y0, x1, y1)?);
                } else {
                    let k = r * 0.447_715; // distance from corner to control point
                    pb.move_to(x0 + r, y0);
                    pb.line_to(x1 - r, y0);
                    pb.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + r);
                    pb.line_to(x1, y1 - r);
                    pb.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
                    pb.line_to(x0 + r, y1);
                    pb.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - r);
                    pb.line_to(x0, y0 + r);
                    pb.cubic_to(x0, y0 + k, x0 + k, y0, x0 + r, y0);
                    pb.close();
                }
            }
            ShapeKind::Ellipse => pb.push_oval(Rect::from_ltrb(x0, y0, x1, y1)?),
            ShapeKind::Polygon | ShapeKind::Star => {
                let n = self.sides.clamp(3, 60);
                let star = self.kind == ShapeKind::Star;
                let m = if star { n * 2 } else { n };
                for i in 0..m {
                    let t = i as f32 / m as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let k = if star && i % 2 == 1 { 0.45 } else { 1.0 };
                    let x = (x0 + x1) / 2.0 + t.cos() * k * (x1 - x0) / 2.0;
                    let y = (y0 + y1) / 2.0 + t.sin() * k * (y1 - y0) / 2.0;
                    if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
                }
                pb.close();
            }
            ShapeKind::Line => {
                pb.move_to(self.p0[0], self.p0[1]);
                pb.line_to(self.p1[0], self.p1[1]);
            }
            ShapeKind::Path => return anchors_path(&self.anchors, self.closed),
        }
        pb.finish()
    }
    pub fn render(&self) -> Pixels {
        let Some(path) = self.path() else { return Pixels::blank() };
        let b = path.bounds();
        let pad = if self.stroke.is_some() { self.width * 2.0 } else { 0.0 } + 2.0;
        let r = IRect::new((b.left() - pad).floor() as i32, (b.top() - pad).floor() as i32, (b.right() + pad).ceil() as i32, (b.bottom() + pad).ceil() as i32);
        let Some(mut pm) = Pixmap::new(r.w().min(32000) as u32, r.h().min(32000) as u32) else { return Pixels::blank() };
        let r = IRect::new(r.x0, r.y0, r.x0 + pm.width() as i32, r.y0 + pm.height() as i32);
        let t = Transform::from_translate(-r.x0 as f32, -r.y0 as f32);
        let paint = |c: [f32; 3]| {
            let mut p = Paint::default();
            p.set_color_rgba8(to8(c[0]), to8(c[1]), to8(c[2]), 255);
            p
        };
        if let Some(c) = self.fill.filter(|_| self.kind != ShapeKind::Line) {
            pm.fill_path(&path, &paint(c), FillRule::Winding, t, None);
        }
        if let Some(c) = self.stroke {
            pm.stroke_path(&path, &paint(c), &Stroke { width: self.width.max(0.1), ..Default::default() }, t, None);
        }
        let px: Vec<[u8; 4]> = pm.pixels().iter().map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
        TileMap::from_vec(r, &px, [0; 4])
    }
}
pub fn fill_path_mask(w: i32, h: i32, p: &Path) -> Option<Mask> {
    let mut m = tiny_skia::Mask::new(w as u32, h as u32)?;
    m.fill_path(p, FillRule::Winding, true, Transform::identity());
    Some(Mask { w, h, data: m.take() })
}
