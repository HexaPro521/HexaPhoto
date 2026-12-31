//! Drives the real application with synthetic input and renders it off-screen.
use eframe::egui::{Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use hexaphoto::engine::{adjust::*, blend::BlendMode, doc::*, filters::Filter, fx::*, select::*, tiles::*};
use hexaphoto::ui::{App, canvas::Act, cmd::Cmd, dialogs::{Dialog, LiveKind}, icons::Tool, state::DocState};

fn app() -> Harness<'static, App> {
    let mut h = Harness::builder().with_size(vec2(1400.0, 900.0)).with_max_steps(40).build_eframe(|cc| App::new(&cc.egui_ctx, None, vec![]));
    h.run_steps(3);
    h
}
fn scene() -> Document {
    let (w, h) = (800, 600);
    let v: Vec<[u8; 4]> = (0..w * h).map(|i| {
        let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
        let hill = 0.62 + 0.08 * (x * 7.0).sin() + 0.04 * (x * 17.0).cos();
        let sun = ((x - 0.7).powi(2) * 1.8 + (y - 0.35).powi(2)).sqrt();
        if y > hill { let k = (y - hill) / 0.4; [(40.0 + 50.0 * k) as u8, (80.0 + 40.0 * k) as u8, (70.0 - 20.0 * k) as u8, 255] }
        else if sun < 0.09 { [255, 236, 190, 255] } else { let g = (0.3 - sun).max(0.0) * 200.0; [(90.0 + 150.0 * y + g).min(255.0) as u8, (120.0 + 80.0 * y + g * 0.6).min(255.0) as u8, (190.0 - 60.0 * y) as u8, 255] }
    }).collect();
    Document::from_pixels(w, h, &v, "Landscape")
}
fn with_doc() -> Harness<'static, App> {
    let mut h = app();
    h.state_mut().docs.push(DocState::new(scene(), "landscape.png".into(), None));
    h.run_steps(3);
    h
}
/// Screen position of a document point, using a known canvas corner.
fn at(h: &Harness<App>, x: f32, y: f32) -> Pos2 {
    let s = &h.state().docs[h.state().cur];
    let r = h.ctx.data(|d| d.get_temp::<eframe::egui::Rect>(eframe::egui::Id::unique("canvas-rect"))).unwrap();
    s.to_screen(r, 1.0, [x, y])
}
fn drag(h: &mut Harness<App>, a: (f32, f32), b: (f32, f32)) {
    let (p, q) = (at(h, a.0, a.1), at(h, b.0, b.1));
    h.hover_at(p);
    h.step();
    h.event(eframe::egui::Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for i in 1..=8 { h.event(eframe::egui::Event::PointerMoved(p + (q - p) * i as f32 / 8.0)); h.step(); }
    h.event(eframe::egui::Event::PointerButton { pos: q, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
}
fn click(h: &mut Harness<App>, x: f32, y: f32) { drag(h, (x, y), (x, y)) }
fn cmd(h: &mut Harness<App>, c: Cmd) { let x = h.ctx.clone(); h.state_mut().run(&x, c); h.run_steps(3) }
fn shot(h: &mut Harness<App>, name: &str) {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("shots");
    std::fs::create_dir_all(&d).unwrap();
    // Windows' software renderer crashes when several tests draw at once.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    h.render().unwrap().save(d.join(format!("{name}.png"))).unwrap();
}
fn ds<'a>(h: &'a Harness<App>) -> &'a DocState { &h.state().docs[h.state().cur] }
fn pick(h: &mut Harness<App>, t: Tool) { h.get_by_role_and_label(eframe::egui::Role::Button, t.info().0).click(); h.run_steps(2); assert_eq!(h.state().tool, t) }

#[test]
fn welcome_and_new_image_dialog() {
    let mut h = app();
    shot(&mut h, "welcome");
    h.get_by_label("New image").click();
    h.run_steps(3);
    shot(&mut h, "new");
    h.get_by_label("Create").click();
    h.run_steps(4);
    assert_eq!((ds(&h).doc.w, ds(&h).doc.h), (1920, 1080));
    assert!(!ds(&h).modified());
}
#[test]
fn paint_undo_redo_with_keyboard() {
    let mut h = with_doc();
    pick(&mut h, Tool::Brush);
    h.state_mut().fg = [1.0, 0.0, 0.0];
    drag(&mut h, (200.0, 300.0), (400.0, 300.0));
    assert_eq!(ds(&h).pixel(300, 300).unwrap(), [255, 0, 0, 255]);
    assert_eq!(ds(&h).hist.len(), 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_ne!(ds(&h).pixel(300, 300).unwrap(), [255, 0, 0, 255]);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(3);
    assert_eq!(ds(&h).pixel(300, 300).unwrap(), [255, 0, 0, 255]);
}
#[test]
fn every_tool_survives_a_drag_and_click() {
    let mut h = with_doc();
    for t in Tool::ALL {
        pick(&mut h, t);
        if matches!(t, Tool::Clone | Tool::Heal) { let k = ds(&h).key; h.state_mut().clone_src = Some((k, [500.0, 200.0])); h.state_mut().clone_delta = None }
        let a = ds(&h).doc.layers[0].id;
        h.state_mut().docs[0].doc.active = a;
        drag(&mut h, (200.0, 200.0), (330.0, 290.0));
        click(&mut h, 420.0, 320.0);
        assert!(matches!(h.state().act, Act::None), "{t:?} left an action running");
        h.key_press(Key::Escape);
        h.run_steps(2);
        cmd(&mut h, Cmd::SelNone);
    }
    assert!(ds(&h).hist.len() > 20);
    shot(&mut h, "all_tools");
}
#[test]
fn selection_limits_fill_and_copy_paste() {
    let mut h = with_doc();
    pick(&mut h, Tool::Marquee);
    drag(&mut h, (100.0, 100.0), (300.0, 250.0));
    let b = ds(&h).doc.sel.as_ref().unwrap().bounds();
    assert!((b.w() - 200).abs() <= 2 && (b.h() - 150).abs() <= 2, "{b:?}");
    cmd(&mut h, Cmd::Copy);
    cmd(&mut h, Cmd::Paste);
    assert_eq!(ds(&h).doc.count(), 2);
    assert_eq!(ds(&h).doc.active().unwrap().bounds(), b);
    h.state_mut().fg = [0.0, 1.0, 0.0];
    cmd(&mut h, Cmd::FillFg);
    assert_eq!(ds(&h).pixel(200, 200).unwrap(), [0, 255, 0, 255]);
    assert_ne!(ds(&h).pixel(400, 200).unwrap(), [0, 255, 0, 255]);
    shot(&mut h, "selection");
}
#[test]
fn transform_scales_and_cancels() {
    let mut h = with_doc();
    pick(&mut h, Tool::Marquee);
    drag(&mut h, (100.0, 100.0), (300.0, 200.0));
    cmd(&mut h, Cmd::LayerDup);
    let b0 = ds(&h).doc.active().unwrap().bounds();
    cmd(&mut h, Cmd::Transform);
    drag(&mut h, (b0.x1 as f32, b0.y1 as f32), (b0.x1 as f32 + 200.0, b0.y1 as f32 + 100.0));
    shot(&mut h, "transform");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let b1 = ds(&h).doc.active().unwrap().bounds();
    assert!((b1.w() - 400).abs() < 12 && (b1.x0 - b0.x0).abs() <= 2, "{b0:?} -> {b1:?}");
    let n = ds(&h).hist.len();
    cmd(&mut h, Cmd::Transform);
    drag(&mut h, (300.0, 200.0), (350.0, 260.0));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(ds(&h).doc.active().unwrap().bounds(), b1);
    assert_eq!(ds(&h).hist.len(), n);
}
#[test]
fn filter_dialog_previews_cancels_and_applies() {
    let mut h = with_doc();
    let before = ds(&h).comp.clone();
    let wait = |h: &mut Harness<App>| for _ in 0..100 { h.step(); std::thread::sleep(std::time::Duration::from_millis(5)) };
    h.state_mut().open_filter(LiveKind::filter(Filter::Gaussian));
    wait(&mut h);
    assert_ne!(ds(&h).comp, before, "preview is visible");
    shot(&mut h, "filter");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(ds(&h).comp, before);
    h.state_mut().open_filter(LiveKind::Adjust(Adjustment::new(AdjKind::Curves)));
    wait(&mut h);
    shot(&mut h, "curves");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    h.state_mut().open_filter(LiveKind::filter(Filter::Mosaic));
    wait(&mut h);
    h.get_by_label("Apply").click();
    h.run_steps(3);
    assert_ne!(ds(&h).comp, before);
    assert_eq!(ds(&h).hist.last().unwrap().0, "Mosaic");
}
#[test]
fn menus_commands_and_resize() {
    let mut h = with_doc();
    h.get_by_label("Filter").click();
    h.run_steps(4);
    shot(&mut h, "menu");
    h.key_press(Key::Escape);
    h.run_steps(2);
    for c in [Cmd::RotCw, Cmd::FlipH, Cmd::FlipV, Cmd::Rot180, Cmd::RotCcw, Cmd::AutoTone, Cmd::AutoContrast, Cmd::LayerNew, Cmd::LayerGroup, Cmd::LayerUngroup, Cmd::MaskAdd, Cmd::MaskInvert, Cmd::MaskDel, Cmd::LayerStamp, Cmd::LayerMerge, Cmd::SelAll, Cmd::SelInv, Cmd::SelLayer, Cmd::CropSel, Cmd::Trim, Cmd::LayerFlatten, Cmd::Undo, Cmd::Redo, Cmd::Fit, Cmd::Grid] { cmd(&mut h, c) }
    assert_eq!((ds(&h).doc.w, ds(&h).doc.h), (800, 600));
    cmd(&mut h, Cmd::ImageSize);
    if let Some(Dialog::ImageSize { w, h, .. }) = &mut h.state_mut().dialog { (*w, *h) = (400.0, 300.0) }
    h.get_by_label("Resize").click();
    h.run_steps(4);
    assert_eq!((ds(&h).doc.w, ds(&h).doc.h, ds(&h).comp.len()), (400, 300, 120_000));
}
#[test]
fn rulers_can_be_shown() {
    let mut h = with_doc();
    let x = h.ctx.clone();
    x.input_mut(|i| i.time += 1.0);
    let before = h.render().unwrap();
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(3);
    assert!(h.state().rulers);
    let after = h.render().unwrap();
    shot(&mut h, "rulers");
    let r: eframe::egui::Rect = h.ctx.data(|d| d.get_temp(eframe::egui::Id::unique("canvas-rect"))).unwrap();
    let k = h.ctx.pixels_per_point();
    let differs = |y: f32| (r.left() as u32 + 30..r.right() as u32 - 5).filter(|x| before.get_pixel((*x as f32 * k) as u32, ((r.top() + y) * k) as u32) != after.get_pixel((*x as f32 * k) as u32, ((r.top() + y) * k) as u32)).count();
    assert!(differs(9.0) > 200 && differs(60.0) == 0, "{} {}", differs(9.0), differs(60.0));
}

#[test]
fn many_pictures_at_once() {
    let d = std::env::temp_dir().join(format!("hexaphoto-many-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let files: Vec<_> = (0..5).map(|i| d.join(format!("{i}.png"))).collect();
    for f in &files { image::RgbImage::new(3000, 100).save(f).unwrap() }
    let mut h = with_doc();
    h.state_mut().dialog = Some(hexaphoto::ui::dialogs::Dialog::Batch(Box::new(hexaphoto::ui::dialogs::Many::new(files, 90))));
    h.run_steps(4);
    shot(&mut h, "many");
    h.get_by_label("Change 5 pictures").click();
    let t = std::time::Instant::now();
    loop {
        h.run_steps(2);
        let Some(hexaphoto::ui::dialogs::Dialog::Batch(m)) = &h.state().dialog else { panic!() };
        if m.job.as_ref().is_some_and(|j| j.over()) { break }
        assert!(t.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    h.run_steps(3);
    shot(&mut h, "many-done");
    for i in 0..5 { assert_eq!(image::image_dimensions(d.join(format!("Changed pictures/{i}.png"))).unwrap(), (1920, 64)) }
    h.get_by_label("Close").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    std::fs::remove_dir_all(&d).unwrap();
}
#[test]
fn guide_lines_are_drawn_out_and_things_stop_there() {
    let mut h = with_doc();
    cmd(&mut h, Cmd::Rulers);
    let r: eframe::egui::Rect = h.ctx.data(|d| d.get_temp(eframe::egui::Id::unique("canvas-rect"))).unwrap();
    let corner = ds(&h).to_doc(r, 1.0, r.min + vec2(6.0, 6.0));
    drag(&mut h, (corner[0], 300.0), (250.0, 320.0));
    drag(&mut h, (300.0, corner[1]), (320.0, 130.0));
    assert_eq!(ds(&h).doc.guides, [vec![250.0], vec![130.0]]);
    assert_eq!(ds(&h).hist.len(), 3);
    // A shape begins and ends on lines that are near.
    pick(&mut h, Tool::RectShape);
    drag(&mut h, (252.0, 128.0), (398.0, 298.0));
    let Some(LayerKind::Shape(s)) = ds(&h).doc.active().map(|l| l.kind.clone()) else { panic!() };
    assert_eq!((s.p0, s.p1), ([250.0, 130.0], [400.0, 300.0]));
    // Moved away, its left edge finds the line again. With Ctrl it goes where it is put.
    pick(&mut h, Tool::Move);
    let left = |h: &Harness<App>| { let b = ds(h).doc.active().unwrap().bounds(); (b.x0, b.y0) };
    let was = left(&h);
    drag(&mut h, (330.0, 220.0), (460.0, 270.0));
    assert_eq!(left(&h), (was.0 + 130, was.1 + 50));
    drag(&mut h, (460.0, 270.0), (333.0, 223.0));
    assert_eq!(left(&h), was);
    shot(&mut h, "guides");
    // The line itself moves too, and goes when it is taken back to the ruler.
    drag(&mut h, (250.0, 500.0), (200.0, 500.0));
    assert_eq!(ds(&h).doc.guides[0], [200.0]);
    cmd(&mut h, Cmd::Undo);
    assert_eq!(ds(&h).doc.guides[0], [250.0]);
    drag(&mut h, (250.0, 500.0), (corner[0], 500.0));
    assert!(ds(&h).doc.guides[0].is_empty());
    // They turn with the image and are kept in the file.
    cmd(&mut h, Cmd::RotCw);
    assert_eq!(ds(&h).doc.guides, [vec![470.0], vec![]]);
    let b = hexaphoto::engine::io::encode_native(&ds(&h).doc).unwrap();
    assert_eq!(hexaphoto::engine::io::decode_native(&b).unwrap().guides, ds(&h).doc.guides);
    cmd(&mut h, Cmd::GuidesDel);
    assert!(ds(&h).doc.guides.iter().all(Vec::is_empty));
}
#[test]
fn closing_modified_image_asks_first() {
    let mut h = with_doc();
    cmd(&mut h, Cmd::LayerNew);
    cmd(&mut h, Cmd::Close);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(h.state().docs.len(), 1);
    cmd(&mut h, Cmd::Close);
    h.get_by_label("Don't save").click();
    h.run_steps(3);
    assert!(h.state().docs.is_empty());
}
#[test]
fn showcase() {
    let mut h = with_doc();
    pick(&mut h, Tool::Text);
    click(&mut h, 60.0, 90.0);
    {
        let d = &mut h.state_mut().docs[0].doc;
        let l = d.active_mut().unwrap();
        if let LayerKind::Text(t) = &mut l.kind { t.text = "Golden hour".into(); t.size = 96.0; t.bold = true; t.color = [1.0; 3] }
        l.name = "Title".into();
        l.fx.push(Effect::new(FxKind::DropShadow));
        let mut a = Layer::new("Warm grade", LayerKind::Adjust(Adjustment::new(AdjKind::PhotoFilter)));
        a.mode = BlendMode::SoftLight;
        a.opacity = 0.7;
        let mut map = TileMap::new(255u8);
        map.map_rect(IRect::new(0, 0, 800, 600), |x, _, _| (x * 255 / 800) as u8);
        a.mask = Some(LayerMask { map, enabled: true });
        d.insert(a);
        d.active = d.layers[1].id;
    }
    h.state_mut().docs[0].touch_all();
    h.state_mut().docs[0].commit("Showcase");
    h.state_mut().set_sel(Some(Mask::ellipse(800, 600, 480.0, 130.0, 640.0, 290.0)), "Selection");
    h.run_steps(4);
    shot(&mut h, "showcase");
}
#[test]
fn side_panel_layout_is_stable() {
    let mut h = with_doc();
    let find = |h: &Harness<App>| h.get_by_label("Delete").rect();
    let (a, m) = (find(&h), h.get_by_label("Blend mode").rect());
    h.run_steps(60);
    assert_eq!(find(&h), a, "footer must not drift");
    assert_eq!(h.get_by_label("Blend mode").rect(), m, "panel must not grow");
    assert!(a.right() <= 1400.0 && a.bottom() <= 876.0, "{a:?}");
    for t in Tool::ALL { assert!(h.get_by_role_and_label(eframe::egui::Role::Button, t.info().0).rect().right() <= 74.0, "{t:?} is clipped") }
}
#[test]
fn recovers_work_after_a_crash_and_cleans_up() {
    let dir = std::env::temp_dir().join(format!("hexaphoto-ui-{}", std::process::id()));
    let rec = dir.join("recovery");
    std::fs::create_dir_all(&rec).unwrap();
    std::fs::write(rec.join("1-1.hexa"), hexaphoto::engine::io::encode_native(&scene()).unwrap()).unwrap();
    let d = dir.clone();
    let mut h = Harness::builder().with_size(vec2(1400.0, 900.0)).build_eframe(|cc| App::new(&cc.egui_ctx, Some(d), vec![]));
    h.run_steps(3);
    h.get_by_label("Recover").click();
    h.run_steps(4);
    assert_eq!((ds(&h).doc.w, ds(&h).doc.h), (800, 600));
    assert!(ds(&h).modified(), "recovered work still needs saving");
    // Ended by the system without asking: the work must still be there next time.
    eframe::App::on_exit(h.state_mut());
    let kept: Vec<_> = std::fs::read_dir(&rec).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "hexaphoto" || x == "hexa")).collect();
    assert_eq!(kept.len(), 1, "unsaved work is kept");
    let d = hexaphoto::engine::io::decode(&std::fs::read(kept[0].path()).unwrap(), &kept[0].path()).unwrap();
    assert_eq!((d.w, d.h), (800, 600));
    h.state_mut().allow_quit = true;
    eframe::App::on_exit(h.state_mut());
    assert_eq!(std::fs::read_dir(&rec).unwrap().count(), 0, "a clean exit leaves nothing behind");
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---- phone layout and touch
fn phone(w: f32, ht: f32) -> Harness<'static, App> {
    let mut h = Harness::builder().with_size(vec2(w, ht)).with_max_steps(40).build_eframe(|cc| App::new(&cc.egui_ctx, None, vec![]));
    h.run_steps(3);
    h.state_mut().docs.push(DocState::new(scene(), "landscape.png".into(), None));
    h.run_steps(3);
    h
}
fn touch(h: &mut Harness<App>, id: u64, phase: eframe::egui::TouchPhase, p: Pos2) {
    use eframe::egui::{Event, TouchDeviceId, TouchId, TouchPhase as T};
    h.event(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(id), phase, pos: p, force: None });
    // The windowing layer mirrors the first finger as a pointer.
    if id == 0 { match phase {
        T::Start => { h.event(Event::PointerMoved(p)); h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }) }
        T::Move => h.event(Event::PointerMoved(p)),
        _ => { h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }); h.event(Event::PointerGone) }
    } }
}
#[test]
fn phone_layout_and_finger_painting() {
    use eframe::egui::TouchPhase as T;
    let mut h = phone(400.0, 800.0);
    assert!(h.state().compact);
    pick(&mut h, Tool::Brush);
    h.state_mut().fg = [1.0, 0.0, 0.0];
    let (a, b) = (at(&h, 200.0, 300.0), at(&h, 500.0, 300.0));
    touch(&mut h, 0, T::Start, a);
    h.step();
    for i in 1..=8 { touch(&mut h, 0, T::Move, a + (b - a) * i as f32 / 8.0); h.step(); }
    touch(&mut h, 0, T::End, b);
    h.run_steps(4);
    assert_eq!(ds(&h).pixel(350, 300).unwrap(), [255, 0, 0, 255]);
    assert_eq!(ds(&h).hist.len(), 2);
    for n in ["Layers", "Color", "Properties", "History"] {
        h.get_by_role_and_label(eframe::egui::Role::Button, n).click();
        h.run_steps(3);
        assert!(h.state().sheet.is_some());
        shot(&mut h, &format!("phone-{n}"));
    }
    shot(&mut phone(860.0, 400.0), "phone-landscape");
}
#[test]
fn phones_show_messages() {
    let mut h = phone(400.0, 800.0);
    let text = "Could not read the file: app.hexaphoto has no access to content://media/external/images/media/145";
    // The inbox belongs to the whole process, so an app in another test may take the message first.
    for _ in 0..200 {
        hexaphoto::platform::deliver(hexaphoto::platform::Incoming::Saved { token: 0, name: String::new(), uri: String::new(), error: Some(text.into()) });
        h.run_steps(3);
        if h.query_by_label(text).is_some() { break }
    }
    let r = h.get_by_label(text).rect();
    assert!(r.left() >= 0.0 && r.right() <= 400.0, "{r:?}");
    shot(&mut h, "phone-message");
    h.state_mut().status.1 = 0.0;
    h.run_steps(3);
    assert!(h.query_by_label(text).is_none());
}
#[test]
fn a_tap_paints_one_dab() {
    use eframe::egui::TouchPhase as T;
    let mut h = phone(400.0, 800.0);
    pick(&mut h, Tool::Brush);
    h.state_mut().fg = [1.0, 0.0, 0.0];
    let a = at(&h, 200.0, 300.0);
    touch(&mut h, 0, T::Start, a);
    touch(&mut h, 0, T::End, a);
    h.run_steps(15);
    assert_eq!(ds(&h).pixel(200, 300).unwrap(), [255, 0, 0, 255]);
}
#[test]
fn pinch_zooms_without_painting() {
    use eframe::egui::TouchPhase as T;
    let mut h = phone(400.0, 800.0);
    pick(&mut h, Tool::Brush);
    let (c, z) = (at(&h, 400.0, 300.0), ds(&h).zoom);
    // The first finger draws a little before the second one lands.
    touch(&mut h, 0, T::Start, c - vec2(20.0, 0.0));
    h.step();
    touch(&mut h, 0, T::Move, c - vec2(40.0, 0.0));
    h.step();
    touch(&mut h, 1, T::Start, c + vec2(40.0, 0.0));
    h.step();
    for i in 1..=6 { let d = vec2(40.0 + 10.0 * i as f32, 0.0); touch(&mut h, 0, T::Move, c - d); touch(&mut h, 1, T::Move, c + d); h.step(); }
    touch(&mut h, 1, T::End, c + vec2(100.0, 0.0));
    h.step();
    touch(&mut h, 0, T::Move, c);
    h.step();
    touch(&mut h, 0, T::End, c);
    h.run_steps(4);
    assert!(ds(&h).zoom > z * 1.8, "zoom {} from {z}", ds(&h).zoom);
    assert_eq!(ds(&h).hist.len(), 1);
    assert!(!ds(&h).modified());
    let s = scene();
    assert_eq!(ds(&h).pixel(380, 300).unwrap(), s.layers[0].pixels().get(380, 300));
}
#[test]
fn graphics_settings_are_saved() {
    let mut h = app();
    assert!(h.state().prefs.gpu);
    cmd(&mut h, Cmd::Graphics);
    shot(&mut h, "graphics");
    h.get_by_label("Use the graphics card for layers and filters").click();
    h.run_steps(2);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none() && !h.state().prefs.gpu);
}
#[test]
fn a_crash_during_graphics_start_leads_to_safe_mode_once() {
    use hexaphoto::ui::graphics::plan;
    let dir = std::env::temp_dir().join(format!("hexaphoto-gfx-{}", std::process::id()));
    let marker = dir.join("graphics.starting");
    let running = plan(Some(&dir));
    assert!(!running.safe() && marker.exists());
    assert!(!plan(Some(&dir)).safe(), "a second window is not a crash");
    drop(running); // the process ended without reporting success
    assert!(plan(Some(&dir)).safe());
    std::fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn graphics_window_fits_a_phone() {
    let mut h = phone(400.0, 800.0);
    h.state_mut().display = "Android Emulator OpenGL ES Translator (NVIDIA GeForce RTX 4070 SUPER/PCIe/SSE2), OpenGL".into();
    cmd(&mut h, Cmd::Graphics);
    h.run_steps(3);
    shot(&mut h, "phone-graphics");
    for l in ["Window drawn by", "Use the graphics card for layers and filters", "OK", "Cancel"] {
        let r = h.get_by_label(l).rect();
        assert!(r.left() >= 0.0 && r.right() <= 400.0, "{l}: {r:?}");
    }
}

fn button(h: &mut Harness<App>, name: &str) { h.get_by_role_and_label(eframe::egui::Role::Button, name).click(); h.run_steps(3) }
/// A ball crossing the landscape in five frames.
fn bouncing() -> Harness<'static, App> {
    let mut h = with_doc();
    h.state_mut().timeline = true;
    h.run_steps(3);
    button(&mut h, "Start animation");
    {
        let s = &mut h.state_mut().docs[0];
        let mut p = Pixels::blank();
        p.map_rect(IRect::new(60, 60, 160, 160), |x, y, _| if (x - 110).pow(2) + (y - 110).pow(2) < 2500 { [220, 60, 40, 255] } else { [0; 4] });
        s.doc.insert(Layer::raster("Ball", p));
        s.touch_all();
        s.commit("Ball");
    }
    button(&mut h, "+ Copy");
    pick(&mut h, Tool::Move);
    drag(&mut h, (110.0, 110.0), (610.0, 310.0));
    cmd(&mut h, Cmd::FramePrev);
    button(&mut h, "In-between…");
    if let Some(Dialog::Tween(n)) = &mut h.state_mut().dialog { *n = 3.0 }
    h.run_steps(2);
    button(&mut h, "Add frames");
    h
}
fn ball(h: &mut Harness<App>) -> (i32, i32) { let d = &ds(h).doc; let b = d.layers.iter().find(|l| l.name == "Ball").unwrap().bounds(); (b.x0, b.y0) }
#[test]
fn timeline_builds_plays_and_undoes_an_animation() {
    let mut h = bouncing();
    assert_eq!(ds(&h).doc.anim.len(), 5);
    let a = ball(&mut h);
    button(&mut h, "Frame 3");
    let b = ball(&mut h);
    button(&mut h, "Frame 5");
    let c = ball(&mut h);
    assert!((a.0 + c.0 - 2 * b.0).abs() <= 2 && c.0 - a.0 > 490, "{a:?} {b:?} {c:?}");
    // Looking at frames is not an edit; the image on the canvas follows.
    let steps = ds(&h).hist.len();
    assert_eq!(ds(&h).pixel(c.0 + 50, c.1 + 50), Some([220, 60, 40, 255]));
    assert_ne!(ds(&h).pixel(a.0 + 50, a.1 + 50), Some([220, 60, 40, 255]));
    h.state_mut().prefs.onion = true;
    h.run_steps(8);
    shot(&mut h, "timeline");
    // Playing changes nothing, clicking the image stops it without painting.
    let ctx = h.ctx.clone();
    h.state_mut().run(&ctx, Cmd::Play);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..12 { h.step(); seen.extend(ds(&h).play.as_ref().map(|p| p.frame)); }
    assert_eq!(seen.len(), 5, "{seen:?}");
    pick(&mut h, Tool::Brush);
    assert!(ds(&h).playing());
    click(&mut h, 300.0, 300.0);
    assert!(!ds(&h).playing());
    assert_eq!((ds(&h).hist.len(), ds(&h).doc.anim.frame), (steps, 4));
    // Each edit is one step.
    cmd(&mut h, Cmd::FrameReverse);
    assert_eq!(ds(&h).doc.anim.frame, 0);
    assert_eq!(ball(&mut h), c);
    cmd(&mut h, Cmd::FrameDraw);
    assert_eq!(ds(&h).doc.anim.len(), 6);
    drag(&mut h, (100.0, 500.0), (300.0, 500.0));
    let drawn = ds(&h).pixel(200, 500);
    cmd(&mut h, Cmd::FrameNext);
    assert_ne!(ds(&h).pixel(200, 500), drawn, "the drawing belongs to one frame");
    for _ in 0..3 { cmd(&mut h, Cmd::Undo) }
    assert_eq!((ds(&h).doc.anim.len(), ball(&mut h)), (5, c));
    cmd(&mut h, Cmd::AnimDel);
    assert!(ds(&h).doc.anim.is_empty());
}
#[test]
fn animations_play_a_set_number_of_times_and_export() {
    let mut h = bouncing();
    h.state_mut().docs[0].doc.anim.plays = 1;
    h.state_mut().docs[0].commit("Once");
    cmd(&mut h, Cmd::Play);
    h.run_steps(8);
    assert!(!ds(&h).playing(), "it plays once");
    cmd(&mut h, Cmd::Export);
    assert!(matches!(h.state().dialog, Some(Dialog::Export { fmt }) if hexaphoto::engine::io::EXPORT_EXT[fmt] == "gif") && h.state().export_all);
    shot(&mut h, "export_animation");
    h.key_press(Key::Escape);
    h.run_steps(2);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("anim");
    std::fs::create_dir_all(&dir).unwrap();
    for e in ["gif", "png"] {
        let p = dir.join(format!("ball.{e}"));
        assert!(h.state_mut().save_to(0, &p, 90, false));
        h.state_mut().open_path(&p);
        h.run_steps(3);
        assert_eq!(ds(&h).doc.anim.len(), 5);
        h.state_mut().cur = 0;
    }
    h.state_mut().export_all = false;
    let p = dir.join("still.png");
    assert!(h.state_mut().save_to(0, &p, 90, false));
    assert!(!hexaphoto::engine::io::open(&p).unwrap().animated());
}
#[test]
fn the_view_glides_and_motion_can_be_turned_off() {
    let mut h = Harness::builder().with_size(vec2(1400.0, 900.0)).with_step_dt(0.05).build_eframe(|cc| App::new(&cc.egui_ctx, None, vec![]));
    h.state_mut().prefs.motion = Some(true);
    h.state_mut().docs.push(DocState::new(scene(), "a".into(), None));
    h.run_steps(12);
    let ctx = h.ctx.clone();
    let z = ds(&h).zoom;
    h.state_mut().run(&ctx, Cmd::ZoomIn);
    h.run_steps(2);
    let mid = ds(&h).zoom;
    // A second command builds on where the first was heading.
    h.state_mut().run(&ctx, Cmd::ZoomIn);
    h.run_steps(10);
    assert!(mid > z && mid < z * 1.5, "{z} {mid}");
    assert!((ds(&h).zoom - z * 2.25).abs() < 0.01);
    h.state_mut().run(&ctx, Cmd::Fit);
    h.run_steps(10);
    assert!((ds(&h).zoom - z).abs() < 0.001 && ds(&h).glide.is_none());
    h.state_mut().run(&ctx, Cmd::Motion);
    h.state_mut().run(&ctx, Cmd::ZoomIn);
    h.run_steps(1);
    assert!((ds(&h).zoom - z * 1.5).abs() < 0.001, "no glide");
    assert_eq!(ctx.global_style().animation_time, 0.0);
}
#[test]
fn phones_have_a_frames_sheet() {
    let mut h = phone(412.0, 860.0);
    if h.state().docs.is_empty() { h.state_mut().docs.push(DocState::new(scene(), "a.png".into(), None)); }
    h.run_steps(3);
    h.state_mut().sheet = Some(hexaphoto::ui::Sheet::Frames);
    h.run_steps(4);
    button(&mut h, "Start animation");
    button(&mut h, "+ Copy");
    assert_eq!(ds(&h).doc.anim.len(), 2);
    h.run_steps(4);
    shot(&mut h, "phone_frames");
    // A finger near the lower edge of the button still reaches it, twice in a row.
    for on in [true, false] {
        let name = if on { "Play" } else { "Stop" };
        let r2 = h.get_by_role_and_label(eframe::egui::Role::Button, name).rect();
        let q = r2.center_bottom() - vec2(0.0, 3.0);
        touch(&mut h, 0, eframe::egui::TouchPhase::Start, q); h.step();
        touch(&mut h, 0, eframe::egui::TouchPhase::End, q);
        h.run_steps(2);
        assert_eq!(ds(&h).playing(), on);
    }
}

#[test]
fn looks_frames_and_the_horizon() {
    let mut h = with_doc();
    h.state_mut().set_look(Some(8));
    h.run_steps(3);
    shot(&mut h, "look");
    h.state_mut().set_look(Some(2));
    cmd(&mut h, Cmd::Undo);
    assert_eq!(ds(&h).doc.layers[1].name, "Look: Teal and orange");
    cmd(&mut h, Cmd::Frame);
    h.get_by_label("Instant photo").click();
    h.run_steps(2);
    h.get_by_label("Add frame").click();
    h.run_steps(4);
    assert_eq!((ds(&h).doc.w, ds(&h).doc.h), (860, 735));
    shot(&mut h, "frame");
    let n = h.state().prefs.swatches.len();
    cmd(&mut h, Cmd::Colors);
    assert!(h.state().prefs.swatches.len() > n);
    cmd(&mut h, Cmd::RotAny);
    h.get_by_label("Find the horizon").click();
    h.run_steps(3);
    shot(&mut h, "horizon");
    h.state_mut().dialog = None;
    h.state_mut().passport(0);
    h.run_steps(4);
    assert_eq!((h.state().docs.len(), ds(&h).doc.w), (2, 1772));
    shot(&mut h, "passport");
}
