use hexaphoto::engine::{adjust::*, blend::*, compose::*, doc::*, filters::*, fx::*, heal, io, paint::*, params, psd, ready, select::*, shape::*, text::*, tiles::*, transform::*};
use std::sync::Arc;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
fn solid(r: IRect, c: [u8; 4]) -> Pixels { let mut p = Pixels::blank(); p.map_rect(r, |_, _, _| c); p }
fn px(d: &mut Document, x: i32, y: i32) -> [u8; 4] { d.prepare(); composite(d, IRect::new(x, y, x + 1, y + 1))[0] }
fn near(a: [u8; 4], b: [u8; 4], t: i32) -> bool { (0..4).all(|i| (a[i] as i32 - b[i] as i32).abs() <= t) }
fn photo(w: u32, h: u32) -> Document {
    let v: Vec<[u8; 4]> = (0..w * h).map(|i| { let (x, y) = (i % w, i / w); [(x * 255 / w) as u8, (y * 255 / h) as u8, ((x / 8 + y / 8) % 2 * 200) as u8, 255] }).collect();
    Document::from_pixels(w, h, &v, "p")
}

#[test]
fn tiles_negative_coords_and_sharing() {
    let mut m = Pixels::blank();
    let r = IRect::new(-300, -10, 300, 20);
    let v: Vec<[u8; 4]> = (0..r.len()).map(|i| [i as u8, (i >> 8) as u8, 7, 255]).collect();
    m.write(r, &v);
    assert_eq!(m.read(r), v);
    assert_eq!(m.content_bounds(), r);
    assert_eq!(m.get(-300, -10), v[0]);
    let c = m.clone();
    m.map_rect(IRect::new(0, 0, 1, 1), |_, _, _| RED);
    assert_eq!(c.read(r), v, "clones are unaffected by later writes");
    let e = m.clone().read(IRect::EMPTY);
    assert!(e.is_empty());
}
#[test]
fn blend_modes_in_range_and_known_values() {
    let vals = [0.0, 0.2, 0.5, 0.8, 1.0];
    for m in BlendMode::ALL { for b in vals { for s in vals { for c in blend(*m, [b, s, 0.3], [s, b, 0.9]) { assert!((-1e-4..=1.0001).contains(&c), "{m:?} {b} {s} {c}") } } } }
    assert_eq!(blend(BlendMode::Multiply, [0.5; 3], [0.5; 3]), [0.25; 3]);
    assert_eq!(blend(BlendMode::Screen, [0.5; 3], [0.5; 3]), [0.75; 3]);
    for m in BlendMode::ALL { assert_eq!(BlendMode::from_psd(m.psd_key()), Some(*m)) }
}
#[test]
fn compositing_opacity_mask_clip_group() {
    let mut d = Document::new(300, 300, Some([255; 4]));
    let mut l = Layer::raster("r", solid(IRect::new(0, 0, 200, 200), [0, 0, 0, 255]));
    l.opacity = 0.5;
    let id = l.id;
    d.insert(l);
    assert!(near(px(&mut d, 150, 150), [128, 128, 128, 255], 1));
    assert_eq!(px(&mut d, 250, 250), [255; 4]);
    d.layer_mut(id).unwrap().opacity = 1.0;
    let mut c = Layer::raster("c", solid(d.rect(), RED));
    c.clip = true;
    d.insert(c);
    assert_eq!(px(&mut d, 150, 150), RED);
    assert_eq!(px(&mut d, 250, 250), [255; 4], "clipped layer stays inside its base");
    let mut map = TileMap::new(255u8);
    map.map_rect(IRect::new(0, 0, 100, 300), |_, _, _| 0);
    d.layer_mut(id).unwrap().mask = Some(LayerMask { map, enabled: true });
    assert_eq!(px(&mut d, 50, 50), [255; 4]);
    assert_eq!(px(&mut d, 150, 150), RED);
    d.group_layer(id);
    let g = d.active;
    assert_eq!(d.layer(g).unwrap().children().unwrap().len(), 1);
    d.layer_mut(g).unwrap().visible = false;
    assert_eq!(px(&mut d, 150, 150), [255; 4]);
    assert!(d.ungroup(g));
    assert_eq!(d.count(), 3);
}
#[test]
fn layer_tree_moves() {
    let mut d = Document::new(10, 10, None);
    let a = d.active;
    let g = Layer::new("g", LayerKind::Group { children: vec![], open: true });
    let gid = g.id;
    d.insert(g);
    assert!(d.move_layer(a, gid, Place::Into));
    assert!(!d.move_layer(gid, a, Place::Above), "a group cannot enter itself");
    assert_eq!((d.layers.len(), d.count()), (1, 2));
    assert!(d.move_layer(a, gid, Place::Below));
    assert_eq!(d.layers[0].id, a);
    d.duplicate(gid);
    assert_eq!(d.count(), 3);
    d.remove(a);
    assert_eq!(d.count(), 2);
}
#[test]
fn default_adjustments_are_identity() {
    use AdjKind::*;
    for k in [BrightnessContrast, Levels, Curves, Exposure, Vibrance, HueSaturation, ColorBalance, ChannelMixer] {
        let c = Compiled::new(&Adjustment::new(k));
        for v in [[0.0, 0.5, 1.0], [0.2, 0.7, 0.4], [1.0; 3], [0.0; 3]] {
            for (a, b) in c.apply(v).iter().zip(v) { assert!((a - b).abs() < 0.003, "{k:?} {v:?} {a}") }
        }
    }
    for k in AdjKind::ALL { for v in Compiled::new(&Adjustment::new(k)).apply([0.3, 0.6, 0.9]) { assert!((0.0..=1.0).contains(&v)) } }
    assert_eq!(Compiled::new(&Adjustment::new(Invert)).apply([0.0, 1.0, 0.0]), [1.0, 0.0, 1.0]);
}
#[test]
fn filters_all_run_and_stay_finite() {
    use rayon::prelude::*;
    let d = photo(97, 61);
    let b = Buf::from_map(d.active().unwrap().pixels(), d.rect());
    let all: Vec<Filter> = Filter::MENU.iter().flat_map(|m| m.1.iter().copied()).collect();
    assert!(all.len() >= 30);
    all.par_iter().for_each(|f| {
        let ps = f.params();
        for pick in 0..3 {
            let mut p = params::defaults(ps);
            let mut k = 0;
            for q in ps { if q.slots() == 1 && pick > 0 { p[k] = if pick == 1 { q.min } else { q.max.min(60.0) } } k += q.slots() }
            let o = f.run(&p, &b);
            assert_eq!(o.data.len(), b.data.len());
            assert!(o.data.iter().flatten().all(|v| v.is_finite() && *v > -0.01 && *v < 1.01), "{f:?} {p:?}");
        }
    });
}
#[test]
fn gaussian_preserves_flat_and_mean() {
    let flat = Buf::generate(IRect::new(0, 0, 64, 40), |_, _| [0.25, 0.5, 0.1, 1.0]);
    for s in [0.5, 3.0, 12.0] { for p in gaussian(&flat, s).data { assert!((p[1] - 0.5).abs() < 1e-3) } }
    let mut p = vec![0.0; 101 * 101];
    p[50 * 101 + 50] = 1.0;
    for s in [2.0, 8.0] {
        let o = blur_plane(&p, 101, 101, s);
        assert!((o.iter().sum::<f32>() - 1.0).abs() < 0.02);
        let var: f32 = o.iter().enumerate().map(|(i, v)| ((i % 101) as f32 - 50.0).powi(2) * v).sum();
        assert!((var.sqrt() - s).abs() < 0.3, "sigma {s} measured {}", var.sqrt());
    }
}
#[test]
fn filter_respects_selection() {
    let d = photo(100, 100);
    let l = d.active().unwrap();
    let m = Mask::rect(100, 100, 0.0, 0.0, 50.0, 100.0);
    let o = apply(l.pixels(), 0, 0, d.rect(), 0, false, Some(&m), false, |b| b.map_color(|_, _, c| c.map(|v| 1.0 - v)));
    assert_eq!(o.get(70, 10), l.pixels().get(70, 10));
    assert_ne!(o.get(20, 10), l.pixels().get(20, 10));
}
#[test]
fn selection_ops() {
    let m = Mask::rect(100, 80, 10.0, 10.0, 50.0, 40.0);
    assert_eq!(m.bounds(), IRect::new(10, 10, 50, 40));
    assert_eq!(m.outline().len(), 4);
    assert_eq!(m.expand(5.0).bounds(), IRect::new(5, 5, 55, 45));
    assert_eq!(m.contract(5.0).bounds(), IRect::new(15, 15, 45, 35));
    let i = m.invert().unwrap();
    assert!(Mask::combine(Some(&m), i.clone(), Combine::Intersect).is_none());
    assert!(Mask::combine(Some(&m), i, Combine::Add).unwrap().data.iter().all(|v| *v == 255));
    let e = Mask::ellipse(100, 100, 10.0, 10.0, 90.0, 90.0);
    let area = e.data.iter().map(|v| *v as f32 / 255.0).sum::<f32>();
    assert!((area - std::f32::consts::PI * 1600.0).abs() < 15.0, "{area}");
    let mut p = vec![[255u8; 4]; 100 * 100];
    for y in 0..100 { p[y * 100 + 50] = [0, 0, 0, 255] }
    assert_eq!(Mask::wand(&p, 100, 100, 10, 10, 20, true).bounds(), IRect::new(0, 0, 50, 100));
    assert_eq!(Mask::wand(&p, 100, 100, 10, 10, 20, false).bounds(), IRect::new(0, 0, 100, 100));
    let poly = Mask::polygon(100, 100, &[[0.0, 0.0], [60.0, 0.0], [60.0, 60.0], [0.0, 60.0]]);
    assert_eq!(poly.bounds(), IRect::new(0, 0, 60, 60));
}
fn stroke(d: &mut Document, op: Op, b: Brush, a: [f32; 2], c: [f32; 2]) {
    let mut s = Stroke::new(d, op, b, false, None).unwrap();
    s.to(d, a, 1.0);
    s.line_to(d, c, 1.0);
    s.finish(d).unwrap();
}
#[test]
fn brush_opacity_caps_overlapping_dabs() {
    let mut d = Document::new(200, 100, Some([255; 4]));
    let b = Brush { size: 20.0, hardness: 1.0, opacity: 0.5, smoothing: 0.0, ..Default::default() };
    stroke(&mut d, Op::Paint([0.0; 3]), b.clone(), [30.0, 50.0], [170.0, 50.0]);
    assert!(near(px(&mut d, 100, 50), [128, 128, 128, 255], 2));
    assert_eq!(px(&mut d, 100, 80), [255; 4]);
    d.sel = Some(Arc::new(Mask::rect(200, 100, 0.0, 0.0, 100.0, 100.0)));
    stroke(&mut d, Op::Erase, Brush { opacity: 1.0, ..b }, [30.0, 50.0], [170.0, 50.0]);
    assert_eq!(px(&mut d, 60, 50)[3], 0);
    assert_eq!(px(&mut d, 140, 50)[3], 255);
}
#[test]
fn mirrored_strokes_are_symmetrical() {
    let mut d = Document::new(101, 80, Some([255; 4]));
    // Uneven tips and scatter have to be mirrored as well.
    let b = Brush { size: 16.0, smoothing: 0.0, roundness: 0.3, angle: 30.0, scatter: 0.5, size_jitter: 0.5, angle_jitter: 0.3, flow: 0.5, ..Default::default() };
    let mut s = Stroke::new(&d, Op::Paint([0.0; 3]), b, false, None).unwrap();
    s.mirror = [true, true];
    s.to(&mut d, [15.0, 12.0], 1.0);
    s.line_to(&mut d, [30.0, 25.0], 1.0);
    s.line_to(&mut d, [44.0, 20.0], 1.0);
    s.finish(&mut d).unwrap();
    let mut dark = 0;
    for y in 0..40 { for x in 0..50 {
        let c = px(&mut d, x, y);
        dark += (c[0] < 128) as i32;
        for o in [px(&mut d, 100 - x, y), px(&mut d, x, 79 - y), px(&mut d, 100 - x, 79 - y)] { assert!(near(o, c, 1), "{x} {y}: {o:?} {c:?}") }
    } }
    assert!(dark > 100, "{dark}");
}
#[test]
fn every_brush_op_runs() {
    for op in [Op::Pencil([1.0, 0.0, 0.0]), Op::Clone(30, 0), Op::Heal(30, 0), Op::SpotHeal, Op::Dodge, Op::Burn, Op::Saturate(true), Op::Saturate(false), Op::Blur, Op::Sharpen, Op::Smudge] {
        let mut d = photo(200, 200);
        let before = composite(&d, d.rect());
        stroke(&mut d, op, Brush { size: 24.0, smoothing: 0.0, ..Default::default() }, [80.0, 100.0], [110.0, 104.0]);
        let after = composite(&d, d.rect());
        assert_ne!(before, after, "{op:?} changed nothing");
        assert!(after.iter().all(|p| p[3] == 255), "{op:?} must keep an opaque layer opaque");
        assert_eq!(before[0], after[0]);
    }
}
#[test]
fn spot_heal_removes_blemish() {
    let mut d = Document::new(200, 200, Some([120, 160, 90, 255]));
    d.active_mut().unwrap().raster_mut().unwrap().map_rect(IRect::new(95, 95, 105, 105), |_, _, _| [0, 0, 0, 255]);
    stroke(&mut d, Op::SpotHeal, Brush { size: 26.0, hardness: 1.0, ..Default::default() }, [100.0, 100.0], [101.0, 100.0]);
    assert!(near(px(&mut d, 100, 100), [120, 160, 90, 255], 3), "{:?}", px(&mut d, 100, 100));
    let _ = heal::find_source;
}
#[test]
fn transforms() {
    let mut d = photo(120, 80);
    let orig = composite(&d, d.rect());
    rotate90(&mut d, true);
    assert_eq!((d.w, d.h), (80, 120));
    rotate90(&mut d, false);
    flip(&mut d, true);
    flip(&mut d, true);
    flip(&mut d, false);
    flip(&mut d, false);
    assert_eq!(composite(&d, d.rect()), orig);
    resize(&mut d, 240, 160, Sampling::Bicubic);
    let big = composite(&d, d.rect());
    assert!(big.iter().all(|p| p[3] == 255), "resized background stays opaque");
    resize(&mut d, 60, 40, Sampling::Bicubic);
    assert!(composite(&d, d.rect()).iter().all(|p| p[3] == 255));
    let m = solid(IRect::new(0, 0, 40, 40), RED);
    let id = Warp::new(Buf::from_map(&m, IRect::new(0, 0, 40, 40))).render(&quad_of(IRect::new(0, 0, 40, 40)), Sampling::Bilinear, IRect::new(-99, -99, 99, 99));
    assert_eq!(id.get(0, 0), RED);
    assert_eq!(id.get(39, 39), RED);
    set_canvas(&mut d, 10, 10, 20, 20);
    assert_eq!((d.w, d.h), (20, 20));
}
#[test]
fn effects_render() {
    for k in FxKind::ALL {
        let mut d = Document::new(200, 200, Some([128, 128, 128, 255]));
        d.insert(Layer::raster("s", solid(IRect::new(60, 60, 140, 140), [90, 140, 200, 255])));
        d.prepare();
        let a = composite(&d, d.rect());
        let mut e = Effect::new(k);
        if k == FxKind::Stroke { e.p[4] = 6.0 }
        d.active_mut().unwrap().fx.push(e);
        d.prepare();
        let b = composite(&d, d.rect());
        assert_ne!(a, b, "{k:?}");
        assert_eq!(a[0], b[0], "{k:?} must not reach the far corner");
    }
}
#[test]
fn text_and_shapes() {
    assert!(!families().is_empty());
    let t = TextData { text: "Hexa\nPhoto".into(), size: 40.0, ..Default::default() };
    let b = t.render().content_bounds();
    assert!(b.w() > 60 && b.h() > 60, "{b:?}");
    let mut s = ShapeData { kind: ShapeKind::Rect, p0: [10.0, 10.0], p1: [50.0, 40.0], radius: 0.0, sides: 5, fill: Some([1.0, 0.0, 0.0]), stroke: None, width: 2.0, anchors: vec![], closed: true };
    assert_eq!(s.render().content_bounds(), IRect::new(10, 10, 50, 40));
    s.radius = 10.0;
    assert_eq!(s.render().get(10, 10)[3], 0);
    for k in [ShapeKind::Ellipse, ShapeKind::Polygon, ShapeKind::Star, ShapeKind::Line] { s.kind = k; s.stroke = Some([0.0; 3]); assert!(!s.render().is_empty(), "{k:?}") }
}
fn rich() -> Document {
    let mut d = photo(300, 200);
    let mut l = Layer::raster("Blå lag", solid(IRect::new(-20, 30, 90, 280), BLUE));
    l.mode = BlendMode::Multiply;
    l.opacity = 0.6;
    l.ox = 25;
    let mut map = TileMap::new(255u8);
    map.map_rect(IRect::new(0, 50, 40, 90), |x, _, _| (x * 5) as u8);
    l.mask = Some(LayerMask { map, enabled: true });
    let id = l.id;
    d.insert(l);
    d.group_layer(id);
    let g = d.active;
    d.layer_mut(g).unwrap().mode = BlendMode::PassThrough;
    let mut t = Layer::raster("top", solid(IRect::new(100, 100, 400, 150), [10, 200, 30, 128]));
    t.clip = false;
    d.layers.push(t);
    d
}
#[test]
fn native_round_trip() {
    let mut d = rich();
    d.insert(Layer::new("adj", LayerKind::Adjust(Adjustment::new(AdjKind::Invert))));
    d.insert(Layer::new("txt", LayerKind::Text(TextData::default())));
    d.prepare();
    let a = composite(&d, d.rect());
    let mut e = io::decode_native(&io::encode_native(&d).unwrap()).unwrap();
    e.prepare();
    assert_eq!(e.count(), d.count());
    assert_eq!(composite(&e, e.rect()), a);
    let mut bad = io::encode_native(&d).unwrap();
    bad.truncate(bad.len() / 2);
    assert!(io::decode_native(&bad).is_err());
}
#[test]
fn psd_round_trip() {
    let mut d = rich();
    d.prepare();
    let a = composite(&d, d.rect());
    let (b, notes) = psd::write(&d).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sample.psd"), &b).unwrap();
    std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sample.rgba"), a.concat()).unwrap();
    let mut e = psd::read(&b).unwrap();
    e.prepare();
    assert_eq!(e.count(), d.count());
    assert!(e.layers.iter().any(|l| l.children().is_some_and(|c| c[0].name == "Blå lag" && c[0].mask.is_some())));
    let c = composite(&e, e.rect());
    assert!(a.iter().zip(&c).all(|(x, y)| near(*x, *y, 1)));
    for n in (0..b.len()).step_by(b.len() / 200 + 1) { let _ = psd::read(&b[..n]); }
}
#[test]
fn image_formats_round_trip() {
    let dir = std::env::temp_dir().join(format!("hexaphoto-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = photo(64, 48);
    let a = composite(&d, d.rect());
    for e in ["hexaphoto", "hexa", "psd", "png", "webp", "bmp", "tiff", "tga", "jpg", "gif"] {
        let p = dir.join(format!("t.{e}"));
        io::save(&mut d, &p, 95).unwrap_or_else(|x| panic!("{e}: {x}"));
        let mut o = io::open(&p).unwrap_or_else(|x| panic!("{e}: {x}"));
        o.prepare();
        assert_eq!((o.w, o.h), (64, 48), "{e}");
        if !matches!(e, "jpg" | "gif") { assert_eq!(composite(&o, o.rect()), a, "{e}") }
    }
    assert!(io::save(&mut d, &dir.join("t.xyz"), 90).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
/// Timings on a 24-megapixel image: `cargo test --test engine perf -- --ignored --nocapture`.
#[test]
#[ignore]
fn perf_24mp() {
    let t = std::time::Instant::now();
    let lap = |n: &str, t: std::time::Instant| println!("{n:<34}{:>8.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut d = photo(6000, 4000);
    lap("create", t);
    let mut l = Layer::raster("m", solid(IRect::new(500, 500, 5500, 3500), [200, 90, 40, 160]));
    l.mode = BlendMode::Overlay;
    d.insert(l);
    d.insert(Layer::new("a", LayerKind::Adjust(Adjustment::new(AdjKind::HueSaturation))));
    d.active = d.layers[0].id;
    let t = std::time::Instant::now(); d.prepare(); let _ = composite(&d, d.rect()); lap("composite 3 layers, full", t);
    let mut s = Stroke::new(&d, Op::Paint([0.0; 3]), Brush { size: 200.0, smoothing: 0.0, ..Default::default() }, false, None).unwrap();
    s.to(&mut d, [1000.0, 1000.0], 1.0);
    let t = std::time::Instant::now();
    for i in 1..=50 { let r = s.to(&mut d, [1000.0 + i as f32 * 20.0, 1000.0], 1.0); let _ = composite(&d, r); }
    println!("{:<34}{:>8.1} ms", "200 px brush, per mouse move", t.elapsed().as_secs_f64() * 1e3 / 50.0);
    s.finish(&mut d).unwrap();
    let t = std::time::Instant::now(); let c = d.clone(); lap("undo snapshot", t); drop(c);
    let px = d.layers[0].pixels().clone();
    for f in [Filter::Gaussian, Filter::Unsharp, Filter::Median] { let p = params::defaults(f.params()); let t = std::time::Instant::now(); let _ = apply(&px, 0, 0, d.rect(), 0, false, None, false, |b| f.run(&p, b)); lap(f.name(), t) }
    let t = std::time::Instant::now(); let _ = io::encode_native(&d).unwrap(); lap("encode project", t);
}
#[test]
fn encode_decode_in_memory_and_size_limit() {
    use hexaphoto::engine::io;
    use std::path::Path;
    let px: Vec<[u8; 4]> = (0..64 * 48).map(|i| [(i % 64) as u8 * 4, (i / 64) as u8 * 5, 90, 255]).collect();
    let mut d = Document::from_pixels(64, 48, &px, "A");
    for e in ["hexaphoto", "hexa", "psd", "png", "bmp", "tiff", "tga", "webp", "jpg", "gif"] {
        let (b, _) = io::encode(&mut d, e, 95).unwrap();
        let r = io::decode(&b, Path::new(&format!("x.{e}"))).unwrap_or_else(|m| panic!("{e}: {m}"));
        assert_eq!((r.w, r.h), (64, 48), "{e}");
        if !matches!(e, "jpg" | "gif") { assert_eq!(r.layers[0].pixels().get(40, 20), [160, 100, 90, 255], "{e}") }
    }
    let max = hexaphoto::platform::MAX_PIXELS;
    let side = (max as f64).sqrt() as u32;
    assert!(io::check_size(side, side).is_ok() && io::check_size(side, side + 1).is_err());
}
#[test]
fn history_budget_keeps_recent_steps() {
    use hexaphoto::ui::state::DocState;
    let mut s = DocState::new(Document::from_pixels(512, 512, &vec![[9, 9, 9, 255]; 512 * 512], "A"), "a".into(), None);
    for i in 0..5u8 { s.doc = Document::from_pixels(512, 512, &vec![[i, 0, 0, 255]; 512 * 512], "A"); s.commit("step"); }
    assert_eq!(s.hist.len(), 6);
    s.trim_history(2 << 20); // each step holds 1 MiB of its own
    assert_eq!(s.hist.len(), 2);
}
#[test]
fn strips_match_whole_image() {
    let d = photo(500, 700);
    let px = d.layers[0].pixels();
    let sel = Mask::ellipse(500, 700, 40.0, 50.0, 460.0, 640.0);
    let mut n = 0;
    for f in Filter::MENU.iter().flat_map(|m| m.1) {
        let p = params::defaults(f.params());
        if f.sees(&p).is_none() { continue }
        n += 1;
        for sel in [None, Some(&sel)] {
            let (a, b) = (apply_in_strips(px, d.rect(), sel, *f, &p, usize::MAX).read(d.rect()), apply_in_strips(px, d.rect(), sel, *f, &p, 60_000).read(d.rect()));
            let off = a.iter().zip(&b).filter(|(a, b)| !near(**a, **b, 1)).count();
            assert!(off == 0, "{}: {off} pixels differ", f.name());
        }
    }
    assert!(n >= 14, "{n}");
}
/// Heaviest work a 32-bit program must survive, even with 2 GB of memory:
/// cargo test --release --target i686-pc-windows-msvc --test engine large_photo -- --ignored --nocapture
#[test]
#[ignore]
fn large_photo_filters_fit_in_memory() {
    let mut d = photo(6000, 4000);
    d.insert(Layer::raster("top", d.layers[0].pixels().clone()));
    let px = d.layers[0].pixels().clone();
    let sel = Mask::ellipse(6000, 4000, 100.0, 100.0, 5900.0, 3900.0);
    for f in Filter::MENU.iter().flat_map(|m| m.1).copied().filter(|f| !matches!(f, Filter::Surface | Filter::Oil | Filter::Zoom | Filter::Spin)) {
        let _ = apply_filter(&px, 0, 0, d.rect(), Some(&sel), false, f, &params::defaults(f.params()));
        if OUT_OF_MEMORY.swap(false, std::sync::atomic::Ordering::Relaxed) { println!("skipped, no room: {}", f.name()); assert!(f.sees(&params::defaults(f.params())).is_none()) }
    }
    let _ = apply_adjust(&px, 0, 0, d.rect(), Some(&sel), false, &Compiled::new(&Adjustment::new(AdjKind::HueSaturation)));
    d.prepare();
    let _ = composite(&d, d.rect());
    println!("done");
}

fn walk() -> Document {
    // A red square moves over a white background while a blue one appears in the second frame only.
    let mut d = Document::new(64, 48, Some([255; 4]));
    d.insert(Layer::raster("red", solid(IRect::new(0, 0, 8, 8), RED)));
    let red = d.active;
    d.start_animation();
    d.add_frame();
    d.active_mut().unwrap().translate(20, 10);
    d.moved(red, 20, 10);
    d.add_drawing();
    d.active_mut().unwrap().raster_mut().unwrap().map_rect(IRect::new(50, 40, 60, 48), |_, _, _| BLUE);
    d
}
fn pick(d: &Document, i: usize, x: usize, y: usize) -> [u8; 4] { d.render_frame(i)[y * d.w as usize + x] }
#[test]
fn frames_remember_layers_and_moves() {
    let mut d = walk();
    assert_eq!((d.anim.len(), d.anim.frame), (3, 2));
    let w = [255; 4];
    assert_eq!([pick(&d, 0, 2, 2), pick(&d, 0, 22, 12), pick(&d, 0, 52, 42)], [RED, w, w]);
    assert_eq!([pick(&d, 1, 2, 2), pick(&d, 1, 22, 12), pick(&d, 1, 52, 42)], [w, RED, w]);
    assert_eq!([pick(&d, 2, 2, 2), pick(&d, 2, 22, 12), pick(&d, 2, 52, 42)], [w, w, BLUE], "a new drawing hides the previous one");
    // Later layers show everywhere, and copies follow their original.
    d.select_frame(1);
    d.insert(Layer::raster("caption", solid(IRect::new(0, 40, 4, 48), BLUE)));
    assert!((0..3).all(|i| pick(&d, i, 1, 44) == BLUE));
    let red = d.layers[1].id;
    d.duplicate(red);
    let copy = d.active;
    d.remove(red);
    d.active = copy;
    assert_eq!([pick(&d, 0, 2, 2), pick(&d, 1, 22, 12), pick(&d, 2, 22, 12)], [RED, RED, w]);
    // Whole-image edits keep each frame's moves.
    let mut r = d.clone();
    rotate90(&mut r, true);
    assert_eq!([pick(&r, 0, 45, 2), pick(&r, 1, 35, 22)], [RED, RED]);
    flip(&mut r, true);
    assert_eq!([pick(&r, 0, 2, 2), pick(&r, 1, 12, 22)], [RED, RED]);
    let mut r = d.clone();
    resize(&mut r, 128, 96, Sampling::Nearest);
    assert_eq!([pick(&r, 0, 6, 6), pick(&r, 1, 46, 26)], [RED, RED]);
    let mut r = d.clone();
    set_canvas(&mut r, -5, -5, 80, 60);
    assert_eq!([pick(&r, 0, 7, 7), pick(&r, 1, 27, 17)], [RED, RED]);
    // Order, in-betweens and deletion.
    let mut r = d.clone();
    r.select_frame(0);
    assert!(r.tween(1));
    assert_eq!(pick(&r, 1, 12, 7), RED, "halfway");
    r.move_frame(0, 3);
    assert_eq!((r.anim.frame, pick(&r, 3, 2, 2)), (3, RED));
    r.reverse_frames();
    assert_eq!((r.anim.frame, pick(&r, 0, 2, 2)), (0, RED));
    let n = d.count();
    d.delete_frame(2);
    assert_eq!((d.anim.len(), d.count()), (2, n - 1), "the deleted drawing's layer goes too");
    let k = d.frame_keys();
    assert_ne!(k[0], k[1]);
    assert_eq!(k, d.frame_keys());
    let before: Vec<_> = (0..2).map(|i| d.render_frame(i)).collect();
    d.flatten_frames();
    assert_eq!(d.count(), 2);
    assert_eq!(before, (0..2).map(|i| d.render_frame(i)).collect::<Vec<_>>());
}
#[test]
fn animations_survive_every_file_format() {
    let mut d = walk();
    d.anim.plays = 3;
    d.set_frame_ms(250, false);
    // Frames that clear pixels are the hard case for GIF.
    d.layers[0].visible = false;
    d.show_in_all_frames(d.layers[0].id);
    let bg = d.layers[0].id;
    d.layer_mut(bg).unwrap().visible = false;
    for i in [0, 1] { d.select_frame(i); d.layer_mut(bg).unwrap().visible = false; }
    let want: Vec<_> = (0..3).map(|i| d.render_frame(i)).collect();
    assert!(want.iter().all(|f| f.iter().any(|p| p[3] == 0)));
    for (e, name) in [("hexa", "a.hexa"), ("gif", "a.gif"), ("png", "a.png")] {
        let (b, _) = io::encode_as(&mut d, e, 90, true).unwrap();
        let r = io::decode(&b, std::path::Path::new(name)).unwrap();
        assert_eq!((r.anim.len(), r.anim.plays), (3, 3), "{e}");
        assert_eq!(r.anim.frames.iter().map(|f| f.ms).collect::<Vec<_>>(), [100, 100, 250], "{e}");
        for (i, f) in want.iter().enumerate() { assert!(*f == r.render_frame(i), "{e} frame {i}"); }
    }
    let (b, _) = io::encode_as(&mut d, "png", 90, false).unwrap();
    assert!(!io::decode(&b, std::path::Path::new("a.png")).unwrap().animated());
    assert!(io::encode(&mut d, "psd", 90).unwrap().1.iter().any(|n| n.contains("Animation")));
}
#[test]
fn looks_leave_the_picture_alone_and_replace_each_other() {
    let mut d = photo(64, 48);
    let plain = px(&mut d, 20, 20);
    let mut seen = vec![plain];
    for i in 0..ready::LOOKS.len() {
        ready::set_look(&mut d, Some(i));
        assert_eq!(d.layers.len(), 2, "{i}");
        let p = px(&mut d, 20, 20);
        assert!(!seen.contains(&p), "{} looks like another", ready::LOOKS[i]);
        seen.push(p);
    }
    assert!(ready::has_look(&d));
    ready::set_look(&mut d, None);
    assert!(px(&mut d, 20, 20) == plain && d.layers.len() == 1);
}
#[test]
fn frames_go_around_the_picture() {
    for k in 0..3 {
        let mut d = photo(200, 100);
        let (a, b) = (px(&mut d, 0, 0), px(&mut d, 199, 99));
        ready::frame(&mut d, k, 10.0, [250, 250, 250]);
        assert_eq!((d.w, d.h), (220, if k == 2 { 145 } else { 120 }));
        assert_eq!((px(&mut d, 10, 10), px(&mut d, 209, 109)), (a, b));
        for (x, y) in [(0, 0), (9, 50), (210, 50), (100, 110)] { assert_eq!(px(&mut d, x, y), [250, 250, 250, 255], "{k} {x} {y}") }
        let line = (0..10).any(|x| px(&mut d, x, 50)[0] < 200);
        assert_eq!(line, k == 1);
    }
}
#[test]
fn a_tilted_horizon_is_found_and_levelled() {
    for tilt in [-9.0f32, -3.5, 2.0, 7.0] {
        let k = tilt.to_radians().tan();
        let v: Vec<[u8; 4]> = (0..600 * 400).map(|i| { let (x, y) = ((i % 600) as f32 - 300.0, (i / 600) as f32 - 200.0); if y > x * k { [40, 90, 50, 255] } else { [150, 190, 240, 255] } }).collect();
        let a = ready::find_tilt(&v, 600, 400).unwrap();
        assert!((a + tilt).abs() < 0.6, "{tilt}: {a}");
        let mut d = Document::from_pixels(600, 400, &v, "sea");
        ready::straighten(&mut d, a);
        let (w, h) = (d.w as i32, d.h as i32);
        assert!(w > 400 && h > 250, "{w} {h}");
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] { assert_eq!(px(&mut d, x, y)[3], 255, "{tilt} {x} {y}") }
        let edge = |d: &mut Document, x| (0..h).find(|y| px(d, x, *y)[2] < 150).unwrap();
        let (l, r) = (edge(&mut d, 3), edge(&mut d, w - 4));
        assert!((l - r).abs() <= 5, "{tilt} turned {a}: {l} {r}");
    }
    assert_eq!(ready::find_tilt(&vec![[90, 90, 90, 255]; 10_000], 100, 100), None);
    // Noise and round things have no direction.
    let mut r = 7u32;
    let noise: Vec<[u8; 4]> = (0..300 * 200).map(|_| { r = r.wrapping_mul(1664525).wrapping_add(1013904223); let v = (r >> 24) as u8; [v, v, v, 255] }).collect();
    assert_eq!(ready::find_tilt(&noise, 300, 200), None);
    let round: Vec<[u8; 4]> = (0..300 * 300).map(|i| if (i % 300 - 150i32).pow(2) + (i / 300 - 150i32).pow(2) < 90 * 90 { RED } else { BLUE }).collect();
    let a = ready::find_tilt(&round, 300, 300);
    assert!(a.is_none_or(|a| a.abs() < 0.3), "{a:?}");
}
#[test]
fn colors_sizes_and_passport_photos() {
    let v: Vec<[u8; 4]> = (0..900).map(|i| if i < 400 { RED } else if i < 800 { BLUE } else { [255, 255, 255, 255] }).collect();
    assert_eq!(ready::palette(&v, 8), [[0, 0, 255], [255, 0, 0], [255, 255, 255]]);
    assert!(ready::palette(&[[0; 4]; 9], 8).is_empty());
    for (n, w, h) in ready::SHARE {
        let mut d = photo(640, 480);
        ready::fill_shape(&mut d, w, h);
        assert_eq!((d.w, d.h), (w, h), "{n}");
        for (x, y) in [(0, 0), (w - 1, h - 1)] { assert_eq!(px(&mut d, x as i32, y as i32)[3], 255, "{n}") }
    }
    let flat = vec![RED; 300 * 500];
    for (k, n) in [(0, 8), (1, 6)] {
        let mut d = ready::passport(&flat, 300, 500, k);
        d.prepare();
        let red = composite(&d, d.rect()).iter().filter(|p| **p == RED).count();
        let (_, (w, h), size, _) = ready::PASSPORT[k];
        assert_eq!(((d.w, d.h), d.dpi, red), (size, 300.0, n * ((w - 2) * (h - 2)) as usize));
    }
}
