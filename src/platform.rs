//! What differs between Windows, the web and Android: file pickers, saving,
//! the soft keyboard and window insets. Answers arrive later through an inbox.
use eframe::egui;
use std::sync::{Mutex, OnceLock};

pub const WEB: bool = cfg!(target_arch = "wasm32");
pub const ANDROID: bool = cfg!(target_os = "android");
/// Windows, macOS and Linux have paths and blocking dialogs.
pub const DESKTOP: bool = !WEB && !ANDROID;
/// 32-bit Windows, Linux and Android give a program only 2 to 4 GB of memory.
pub const NARROW: bool = !WEB && cfg!(target_pointer_width = "32");
/// Whether the system limits this program to 2 GB, as 32-bit Windows does. Graphics drivers alone fill much of that.
pub fn cramped() -> bool {
    #[cfg(all(windows, target_pointer_width = "32"))]
    {
        #[repr(C)]
        struct Status { len: u32, load: u32, sizes: [u64; 7] }
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GlobalMemoryStatusEx(s: *mut Status) -> i32; }
        let mut s = Status { len: size_of::<Status>() as u32, load: 0, sizes: [0; 7] };
        // The fifth size is this program's total address space.
        return unsafe { GlobalMemoryStatusEx(&mut s) } != 0 && s.sizes[4] < 3 << 30;
    }
    #[allow(unreachable_code)]
    false
}
/// Whether the person asked their system for less motion.
pub fn calm() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" { fn SystemParametersInfoW(action: u32, param: u32, out: *mut i32, flags: u32) -> i32; }
        let mut on = 1;
        // 0x1042 asks for the "Animation effects" setting.
        return unsafe { SystemParametersInfoW(0x1042, 0, &mut on, 0) } != 0 && on == 0;
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    return imp::calm();
    #[allow(unreachable_code)]
    false
}
/// Bytes that the frames of an opened animation may hold.
pub const ANIMATION_BYTES: u64 = if NARROW { 256 << 20 } else if DESKTOP { 3 << 30 } else { 400 << 20 };
/// Bytes that undo history may hold beyond the open image.
pub const HISTORY_BYTES: u64 = if NARROW { 256 << 20 } else if DESKTOP { 6 << 30 } else { 700 << 20 };
/// Largest canvas area in pixels.
pub const MAX_PIXELS: u64 = if NARROW { 25_000_000 } else if DESKTOP { 900_000_000 } else { 50_000_000 };

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Pick { Open = 0, Place = 1, Font = 2, Recover = 3 }
impl Pick {
    pub fn from(v: u32) -> Self { match v { 1 => Self::Place, 2 => Self::Font, 3 => Self::Recover, _ => Self::Open } }
}
pub enum Incoming {
    File { pick: Pick, name: String, uri: String, bytes: Vec<u8> },
    /// Answer to `save`; the error is empty when the user cancelled.
    Saved { token: u64, name: String, uri: String, error: Option<String> },
}
static INBOX: Mutex<Vec<Incoming>> = Mutex::new(vec![]);
static EVENTS: Mutex<Vec<egui::Event>> = Mutex::new(vec![]);
static INSETS: Mutex<Option<[f32; 4]>> = Mutex::new(None);
static LAST_BACK: Mutex<f64> = Mutex::new(-1.0);
static BACK: Mutex<bool> = Mutex::new(false);
static CTX: OnceLock<egui::Context> = OnceLock::new();

pub fn attach(ctx: &egui::Context) { let _ = CTX.set(ctx.clone()); }
fn wake() { if let Some(c) = CTX.get() { c.request_repaint() } }
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
pub fn deliver(m: Incoming) { lock(&INBOX).push(m); wake() }
pub fn inbox() -> Vec<Incoming> { std::mem::take(&mut *lock(&INBOX)) }
/// Text typed on a soft keyboard, passed on as ordinary input.
pub fn event(e: egui::Event) { lock(&EVENTS).push(e); wake() }
pub fn key(k: egui::Key) { for pressed in [true, false] { event(egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }) } }
/// Space taken by system bars, cutouts and the keyboard, in physical pixels.
pub fn insets(v: [f32; 4]) { *lock(&INSETS) = Some(v); wake() }
pub fn feed(raw: &mut egui::RawInput, ppp: f32) {
    raw.events.append(&mut lock(&EVENTS));
    // Android's Back acts like Escape, and leaves the app when nothing is open.
    if ANDROID {
        let now = raw.time.unwrap_or(0.0);
        raw.events.retain_mut(|e| {
            let egui::Event::Key { key, pressed, .. } = e else { return true };
            if *key != egui::Key::BrowserBack { return true }
            // One press can arrive both as a key and through the activity's callback.
            let mut last = lock(&LAST_BACK);
            if !*pressed || now - *last < 0.3 { return false }
            *last = now;
            *key = egui::Key::Escape;
            *lock(&BACK) = true;
            true
        });
    }
    if let Some([l, t, r, b]) = *lock(&INSETS) {
        raw.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left: l / ppp, right: r / ppp, top: t / ppp, bottom: b / ppp }));
    }
}
/// Offers copied pixels to other apps where the toolkit supports it (the web).
pub fn copy_image(w: usize, h: usize, rgba: &[u8]) {
    if WEB && let Some(c) = CTX.get() { c.copy_image(egui::ColorImage::from_rgba_unmultiplied([w, h], rgba)) }
}
pub fn took_back() -> bool { std::mem::take(&mut *lock(&BACK)) }
pub fn mime(ext: &str) -> &'static str {
    match ext { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "bmp" => "image/bmp", "tiff" | "tif" => "image/tiff", "gif" => "image/gif", "tga" => "image/x-tga", "psd" => "image/vnd.adobe.photoshop", _ => "application/octet-stream" }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod imp {
    use super::*;
    thread_local! { static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> = const { std::cell::RefCell::new(None) } }
    /// Uses the system clipboard. It stays open because on Linux a copied image disappears with its owner.
    pub fn clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>) -> Option<T> {
        CLIPBOARD.with_borrow_mut(|c| {
            if c.is_none() { *c = arboard::Clipboard::new().ok() }
            f(c.as_mut()?).ok()
        })
    }
    pub fn close_clipboard() { CLIPBOARD.with_borrow_mut(|c| *c = None) }
    /// Linux file dialogs match extensions by exact case, so offer PHOTO.JPG as well as photo.jpg.
    pub fn exts(v: &[&str]) -> Vec<String> {
        v.iter().flat_map(|e| { let up = e.to_uppercase(); let both = cfg!(target_os = "linux") && up != *e; std::iter::once(e.to_string()).chain(both.then_some(up)) }).collect()
    }
    pub fn pick(p: Pick) {
        let d = rfd::FileDialog::new();
        let d = if p == Pick::Font { d.add_filter("Fonts", &exts(&["ttf", "otf", "ttc"])) } else { d.add_filter("Images and projects", &exts(crate::engine::io::OPEN_EXT)) };
        for f in d.pick_files().unwrap_or_default() {
            match std::fs::read(&f) { Ok(bytes) => deliver(Incoming::File { pick: p, name: f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()), uri: String::new(), bytes }), Err(e) => eprintln!("{e}") }
        }
    }
    pub fn save(token: u64, name: &str, _uri: &str, _bytes: Vec<u8>) { deliver(Incoming::Saved { token, name: name.into(), uri: String::new(), error: Some("Saving needs a path here".into()) }) }
    pub fn keyboard(_: bool) {}
    pub fn background() {}
    pub fn title(_: &str, _: bool) {}
    pub fn autosave(_: u64, _: Option<Vec<u8>>) {}
    pub fn load_prefs() -> Option<Vec<u8>> { None }
    pub fn store_prefs(_: &[u8]) {}
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;
    use wasm_bindgen::prelude::*;
    // Provided by the page (web/static/index.html).
    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = hexa, js_name = pick)]
        fn js_pick(kind: u32, accept: &str);
        #[wasm_bindgen(js_namespace = hexa, js_name = save)]
        fn js_save(name: &str, mime: &str, bytes: &[u8]);
        #[wasm_bindgen(js_namespace = hexa, js_name = title)]
        fn js_title(title: &str, modified: bool);
        #[wasm_bindgen(js_namespace = hexa, js_name = autosave)]
        fn js_autosave(key: f64, bytes: Option<Vec<u8>>);
        #[wasm_bindgen(js_namespace = hexa, js_name = loadPrefs)]
        fn js_load() -> Option<Vec<u8>>;
        #[wasm_bindgen(js_namespace = hexa, js_name = storePrefs)]
        fn js_store(bytes: &[u8]);
        #[wasm_bindgen(js_namespace = hexa, js_name = calm)]
        fn js_calm() -> bool;
    }
    pub fn calm() -> bool { js_calm() }
    pub fn pick(p: Pick) {
        let v: Vec<String> = if p == Pick::Font { &["ttf", "otf", "ttc"][..] } else { crate::engine::io::OPEN_EXT }.iter().map(|e| format!(".{e}")).collect();
        js_pick(p as u32, &v.join(","));
    }
    pub fn save(token: u64, name: &str, _uri: &str, bytes: Vec<u8>) {
        js_save(name, mime(&crate::engine::io::ext(std::path::Path::new(name))), &bytes);
        deliver(Incoming::Saved { token, name: name.into(), uri: String::new(), error: None });
    }
    pub fn keyboard(_: bool) {}
    pub fn background() {}
    pub fn title(t: &str, modified: bool) { js_title(t, modified) }
    pub fn autosave(key: u64, bytes: Option<Vec<u8>>) { js_autosave(key as f64, bytes) }
    pub fn load_prefs() -> Option<Vec<u8>> { js_load() }
    pub fn store_prefs(b: &[u8]) { js_store(b) }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use jni::{JNIEnv, JavaVM, objects::{JObject, JValue}};
    static ACTIVITY: OnceLock<(usize, usize)> = OnceLock::new();
    /// Remembers the Java VM and activity; call once before the app starts.
    pub fn init(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) { let _ = ACTIVITY.set((vm as usize, activity as usize)); }
    fn with(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<()>) {
        let Some(&(vm, act)) = ACTIVITY.get() else { return };
        // SAFETY: both pointers come from android-activity and live as long as the process;
        // the activity is a global reference that JObject does not free.
        let Ok(vm) = (unsafe { JavaVM::from_raw(vm as *mut _) }) else { return };
        let Ok(mut env) = vm.attach_current_thread() else { return };
        let act = unsafe { JObject::from_raw(act as *mut _) };
        if f(&mut env, &act).is_err() { let _ = env.exception_describe(); let _ = env.exception_clear(); }
    }
    pub fn pick(p: Pick) { with(|e, a| e.call_method(a, "pick", "(I)V", &[JValue::Int(p as i32)]).map(|_| ())) }
    pub fn save(token: u64, name: &str, uri: &str, bytes: Vec<u8>) {
        with(|e, a| {
            let n = e.new_string(name)?;
            let m = e.new_string(mime(&crate::engine::io::ext(std::path::Path::new(name))))?;
            let u = e.new_string(uri)?;
            let b = e.byte_array_from_slice(&bytes)?;
            e.call_method(a, "save", "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)V", &[JValue::Long(token as i64), (&n).into(), (&m).into(), (&u).into(), (&b).into()]).map(|_| ())
        })
    }
    pub fn keyboard(on: bool) { with(|e, a| e.call_method(a, "keyboard", "(Z)V", &[JValue::Bool(on as u8)]).map(|_| ())) }
    pub fn calm() -> bool { let mut on = true; with(|e, _| { on = e.call_static_method("android/animation/ValueAnimator", "areAnimatorsEnabled", "()Z", &[])?.z()?; Ok(()) }); !on }
    pub fn background() { with(|e, a| e.call_method(a, "background", "()V", &[]).map(|_| ())) }
    pub fn title(_: &str, _: bool) {}
    pub fn autosave(_: u64, _: Option<Vec<u8>>) {}
    pub fn load_prefs() -> Option<Vec<u8>> { None }
    pub fn store_prefs(_: &[u8]) {}
}
pub use imp::*;
