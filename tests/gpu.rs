//! Checks the graphics card's results against the CPU code. Skipped when there is no usable driver.
use hexaphoto::engine::{adjust::*, blend::BlendMode, compose::*, doc::*, filters::{self, Filter}, fx::*, gpu, params, tiles::*};
use std::sync::{Mutex, MutexGuard};

const W: i32 = 900;
const H: i32 = 600;
static ONE: Mutex<()> = Mutex::new(());
/// Tests take turns, because switching the GPU on and off is global.
fn ready() -> Option<MutexGuard<'static, ()>> {
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let api = match std::env::var("HEXAPHOTO_API").as_deref() { Ok("dx12") => gpu::Api::Dx12, Ok("vulkan") => gpu::Api::Vulkan, Ok("metal") => gpu::Api::Metal, _ => gpu::Api::Auto };
    gpu::set_enabled(true);
    if gpu::connect(api, true) { println!("{}", gpu::status()); return Some(g) }
    assert!(std::env::var_os("HEXAPHOTO_NEED_GPU").is_none(), "a graphics driver was expected");
    println!("no graphics driver, skipped");
    None
}
fn photo(w: i32, h: i32, seed: i32, alpha: bool) -> Pixels {
    let v: Vec<[u8; 4]> = (0..w * h).map(|i| {
        let (x, y) = (i % w, i / w);
        let n = (noise(x + seed, y) * 40.0) as i32;
        let c = |v: i32| (v + n).rem_euclid(256) as u8;
        [c(x * 255 / w), c(y * 200 / h + seed), c((x + y) / 5), if alpha { ((x / 3 + y / 2) % 256) as u8 } else { 255 }]
    }).collect();
    TileMap::from_vec(IRect::new(0, 0, w, h), &v, [0; 4])
}
/// Largest difference that all but a few edge-case pixels stay within.
fn compare(what: &str, a: &[[u8; 4]], b: &[[u8; 4]], close: u8, stray: usize) { if let Some(e) = differ(what, a, b, close, stray) { panic!("{e}") } }
fn differ(what: &str, a: &[[u8; 4]], b: &[[u8; 4]], close: u8, stray: usize) -> Option<String> {
    assert_eq!(a.len(), b.len());
    // Colour under near-zero alpha is invisible and imprecise, so compare what it contributes.
    let seen = |p: &[u8; 4]| [p[0], p[1], p[2], 255].map(|v| (v as u32 * p[3] as u32 / 255) as i32);
    let off = a.iter().zip(b).enumerate().filter(|(_, (a, b))| { let (a, b) = (seen(a), seen(b)); (0..4).any(|c| (a[c] - b[c]).abs() > close as i32) }).collect::<Vec<_>>();
    (off.len() > stray).then(|| format!("{what}: {} of {} pixels differ, first {:?}", off.len(), a.len(), off[0]))
}
fn both(what: &str, d: &mut Document, stray: usize) {
    d.prepare();
    let r = IRect::new(3, 5, W - 2, H);
    let g = gpu::composite(&d.layers, r).unwrap_or_else(|| panic!("{what}: not done on the GPU"));
    compare(what, &g, &composite_cpu(&d.layers, r), 1, stray);
}
fn doc() -> Document {
    let mut d = Document::from_pixels(W as u32, H as u32, &photo(W, H, 1, false).read(IRect::new(0, 0, W, H)), "back");
    let mut l = Layer::raster("top", photo(700, 500, 60, true));
    (l.ox, l.oy) = (-37, 90);
    d.insert(l);
    d
}
#[test]
fn blend_modes_match() {
    let Some(_g) = ready() else { return };
    let mut d = doc();
    for m in BlendMode::ALL {
        d.active_mut().unwrap().mode = *m;
        d.active_mut().unwrap().opacity = 0.8;
        both(m.name(), &mut d, 60);
    }
}
#[test]
fn adjustments_match() {
    let Some(_g) = ready() else { return };
    for k in AdjKind::ALL {
        let mut a = Adjustment::new(k);
        for (i, (v, p)) in a.p.iter_mut().zip(k.params()).enumerate() { *v += (p.max - p.min) * if i % 2 == 0 { 0.12 } else { -0.07 }; }
        params::sanitize(k.params(), &mut a.p);
        a.curves[0] = vec![[0.0, 0.1], [0.4, 0.6], [1.0, 0.9]];
        let mut d = doc();
        let mut l = Layer::new("a", LayerKind::Adjust(a.clone()));
        l.opacity = 0.7;
        l.mode = BlendMode::Screen;
        d.insert(l);
        both(k.name(), &mut d, 60);
        let (px, r, c) = (photo(W, H, 9, true), IRect::new(0, 0, W, H), Compiled::new(&a));
        compare(k.name(), &gpu::adjust(&c, &px, r).unwrap(), &Buf::from_map(&px, r).map_color(|_, _, v| c.apply(v)).to_px(), 1, 60);
    }
}
#[test]
fn masks_groups_clipping_and_effects_match() {
    let Some(_g) = ready() else { return };
    let mask = || { let v: Vec<u8> = (0..500 * 400).map(|i| (i % 500 / 2) as u8).collect(); LayerMask { map: TileMap::from_vec(IRect::new(0, 0, 500, 400), &v, 255), enabled: true } };
    for pass in [true, false] {
        let mut d = doc();
        d.active_mut().unwrap().mask = Some(mask());
        let mut clip = Layer::raster("clip", photo(400, 400, 130, true));
        (clip.clip, clip.mode, clip.ox) = (true, BlendMode::Multiply, 60);
        d.insert(clip);
        let mut inner = Layer::raster("fx", photo(300, 200, 5, false));
        (inner.ox, inner.oy) = (250, 200);
        inner.fx = FxKind::ALL.iter().map(|k| Effect::new(*k)).collect();
        let mut adj = Layer::new("adj", LayerKind::Adjust(Adjustment::new(AdjKind::Invert)));
        adj.mask = Some(mask());
        let mut g = Layer::new("group", LayerKind::Group { children: vec![inner, adj], open: true });
        g.mode = if pass { BlendMode::PassThrough } else { BlendMode::Overlay };
        g.opacity = 0.6;
        g.mask = Some(mask());
        d.insert(g);
        both(if pass { "pass-through group" } else { "isolated group" }, &mut d, 100);
    }
}
#[test]
fn edits_reach_the_card() {
    let Some(_g) = ready() else { return };
    let mut d = doc();
    for i in 0..12 {
        both("before edit", &mut d, 60);
        let r = IRect::new(i * 60, 100, i * 60 + 90, 300);
        d.active_mut().unwrap().raster_mut().unwrap().write(r, &vec![[i as u8 * 20, 99, 7, 255]; r.len()]);
    }
    both("after edits", &mut d, 60);
}
#[test]
fn filters_match() {
    let Some(_g) = ready() else { return };
    let r = IRect::new(0, 0, W, H);
    let src = photo(W, H, 3, true);
    let mut bad = vec![];
    for f in Filter::MENU.iter().flat_map(|m| m.1) {
        let mut p = params::defaults(f.params());
        if *f == Filter::Median { p[0] = 2.0 }
        let g = gpu::filter(*f, &p, &src, r).unwrap_or_else(|| panic!("{}: not done on the GPU", f.name()));
        // Geometry depends on sines and square roots, which drivers round differently.
        let warps = matches!(f, Filter::Twirl | Filter::Bulge | Filter::Wave | Filter::Ripple | Filter::LensDistort | Filter::Polar | Filter::Zoom | Filter::Spin | Filter::Motion | Filter::Crystallize | Filter::Halftone | Filter::Emboss | Filter::Chromatic);
        bad.extend(differ(f.name(), &g, &f.run(&p, &Buf::from_map(&src, r)).to_px(), if warps { 3 } else { 2 }, W as usize * H as usize / 200));
    }
    // Larger blurs use a different method.
    for (f, p) in [(Filter::Gaussian, vec![60.0]), (Filter::Gaussian, vec![1.0]), (Filter::BoxBlur, vec![200.0]), (Filter::Lens, vec![40.0, 80.0]), (Filter::Dust, vec![2.0, 10.0]), (Filter::Mosaic, vec![255.0])] {
        bad.extend(differ(&format!("{} {p:?}", f.name()), &gpu::filter(f, &p, &src, r).unwrap(), &f.run(&p, &Buf::from_map(&src, r)).to_px(), 2, 500));
    }
    assert!(gpu::filter(Filter::Mosaic, &[299.0], &src, r).is_none(), "too many steps for some drivers");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
#[test]
fn small_or_disabled_work_stays_on_the_cpu() {
    let Some(_g) = ready() else { return };
    let mut d = doc();
    d.prepare();
    assert!(gpu::composite(&d.layers, IRect::new(0, 0, 100, 100)).is_none());
    gpu::set_enabled(false);
    assert!(gpu::composite(&d.layers, d.rect()).is_none());
    assert_eq!(composite(&d, d.rect()), composite_cpu(&d.layers, d.rect()));
    gpu::set_enabled(true);
}
/// cargo test --release --test gpu speed -- --ignored --nocapture
#[test]
#[ignore]
fn speed() {
    let Some(_g) = ready() else { return };
    let mut d = Document::from_pixels(6000, 4000, &photo(6000, 4000, 1, false).read(IRect::new(0, 0, 6000, 4000)), "back");
    let mut l = Layer::raster("top", photo(5000, 3000, 60, true));
    l.mode = BlendMode::Overlay;
    d.insert(l);
    d.insert(Layer::new("a", LayerKind::Adjust(Adjustment::new(AdjKind::HueSaturation))));
    d.prepare();
    let time = |n: &str, f: &dyn Fn()| {
        let mut best = [f64::MAX; 2];
        for (i, on) in [true, false].into_iter().enumerate() {
            gpu::set_enabled(on);
            if on { f() }
            for _ in 0..3 { let t = std::time::Instant::now(); f(); best[i] = best[i].min(t.elapsed().as_secs_f64() * 1e3); }
        }
        gpu::set_enabled(true);
        println!("{n:<28} card {:>7.0} ms   processor {:>7.0} ms   {:>5.1}x", best[0], best[1], best[1] / best[0]);
    };
    time("3 layers", &|| drop(composite(&d, d.rect())));
    time("3 layers, 1 megapixel", &|| drop(composite(&d, IRect::new(0, 0, 1000, 1000))));
    time("3 layers, 0.5 megapixel", &|| drop(composite(&d, IRect::new(0, 0, 700, 700))));
    let src = d.layers[0].pixels().clone();
    for (f, r) in [(Filter::Gaussian, None), (Filter::Gaussian, Some(60.0)), (Filter::Unsharp, None), (Filter::Median, None), (Filter::Median, Some(8.0)), (Filter::Surface, None), (Filter::Oil, None), (Filter::Lens, None), (Filter::Twirl, None), (Filter::Vignette, None)] {
        let mut p = params::defaults(f.params());
        if let Some(r) = r { p[0] = r }
        time(&format!("{} {}", f.name(), p[0]), &|| drop(filters::apply_filter(&src, 0, 0, d.rect(), None, false, f, &p)));
    }
}
