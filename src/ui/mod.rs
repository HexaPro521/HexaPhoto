//! Desktop front end.
pub mod canvas;
pub mod cmd;
pub mod dialogs;
#[cfg(not(target_arch = "wasm32"))]
pub mod graphics;
pub mod icons;
pub mod panels;
pub mod state;
pub mod theme;
pub mod timeline;
pub mod widgets;

use crate::platform::{self, Incoming, Pick};
use crate::engine::{adjust, blend::BlendMode, compose, doc::*, io, paint::Brush, params::Gradient, ready, select::*, text::TextData, tiles::*, transform};
use canvas::{Act, TransformBox};
use cmd::Cmd;
use dialogs::{Dialog, LiveKind};
use eframe::egui::{self, Key, Modifiers, vec2};
use icons::Tool;
use serde::{Deserialize, Serialize};
use state::DocState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Prefs {
    pub brushes: HashMap<Tool, Brush>,
    pub recent: Vec<PathBuf>,
    pub swatches: Vec<[f32; 3]>,
    pub quality: u8,
    /// Preferred graphics system, and whether layers and filters use the graphics card.
    pub api: crate::engine::gpu::Api,
    pub gpu: bool,
    /// Shows neighboring animation frames faintly.
    pub onion: bool,
    /// Interface animations; unset follows the system.
    pub motion: Option<bool>,
    /// Things that are moved stop at guide lines and at the edges of the image.
    pub snap: bool,
}
pub fn read_prefs(dir: &Path) -> Prefs { std::fs::read(dir.join("prefs.bin")).ok().and_then(|b| rmp_serde::from_slice(&b).ok()).unwrap_or_default() }
impl Default for Prefs {
    fn default() -> Self {
        let s = |v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8].map(|c| c as f32 / 255.0);
        Self { brushes: HashMap::new(), recent: vec![], quality: 90, api: Default::default(), gpu: true, onion: false, motion: None, snap: true, swatches: [0x000000, 0x4a4a4a, 0x9a9a9a, 0xffffff, 0xb3261e, 0xe8743b, 0xe8a33d, 0xf2d35b, 0x6b9b4b, 0x2f7d6b, 0x3b8fc4, 0x2b4c9b, 0x6a4aa5, 0xb0508c, 0x7a5236, 0xe8c9a8].map(s).to_vec() }
    }
}
/// Options shown in the bar above the canvas.
pub struct Opts {
    pub combine: Combine,
    pub feather: f32,
    pub tolerance: f32,
    pub contiguous: bool,
    pub all_layers: bool,
    pub auto_select: bool,
    pub gradient: Gradient,
    pub grad_type: usize,
    pub grad_reverse: bool,
    pub grad_from_colors: bool,
    pub opacity: f32,
    pub sponge_up: bool,
    /// Left and right, top and bottom.
    pub mirror: [bool; 2],
    pub shape_fill: bool,
    pub shape_stroke: bool,
    pub shape_width: f32,
    pub radius: f32,
    pub sides: f32,
    pub text: TextData,
    pub crop_ratio: usize,
    pub sampling: transform::Sampling,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sheet { Color, Properties, Layers, History, Frames }
#[derive(Clone)]
pub struct Clip { pub px: Pixels, pub w: i32, pub h: i32, pub hash: u64 }

pub struct App {
    pub docs: Vec<DocState>,
    pub cur: usize,
    pub tool: Tool,
    pub fg: [f32; 3],
    pub bg: [f32; 3],
    pub prefs: Prefs,
    pub opts: Opts,
    pub act: Act,
    pub poly: Vec<[f32; 2]>,
    pub pen: Vec<crate::engine::shape::Anchor>,
    pub pen_closed: bool,
    pub crop: Option<[f32; 4]>,
    pub transform: Option<TransformBox>,
    pub clone_src: Option<(u64, [f32; 2])>,
    pub clone_delta: Option<[i32; 2]>,
    pub last_stroke: Option<(u64, [f32; 2])>,
    pub dialog: Option<Dialog>,
    pub last_filter: Option<LiveKind>,
    pub status: (String, f64),
    pub clip: Option<Clip>,
    pub grid: bool,
    pub rulers: bool,
    pub panels: bool,
    pub pressure: f32,
    pub cursor: Option<[f32; 2]>,
    /// How the selection being drawn combines with the existing one.
    pub how: Combine,
    /// Zoom request: centre plus either an area to show or a factor.
    pub zoom_req: Option<([f32; 2], Result<[f32; 2], f32>)>,
    pub hist: (u64, widgets::Hist),
    pub rename: Option<(u64, String)>,
    pub focus_text: bool,
    pub thumbs: HashMap<(u64, bool), (u64, egui::TextureHandle)>,
    pub quitting: bool,
    pub allow_quit: bool,
    pub time: f64,
    /// Folder for preferences and recovery files; `None` disables both.
    pub data_dir: Option<PathBuf>,
    lock: Option<std::fs::File>,
    autosave_at: f64,
    saved_prefs: Vec<u8>,
    /// Saves waiting for the platform's answer: document key, history revision, notes.
    pub saving: Vec<(u64, u64, Vec<String>)>,
    pub close_after: Option<u64>,
    /// Narrow or short windows use the phone layout.
    pub compact: bool,
    pub sheet: Option<Sheet>,
    /// The last input came from a finger or pen.
    pub touch: bool,
    /// On-screen stand-ins for Alt+click and Ctrl+drag.
    pub alt_once: bool,
    pub distort: bool,
    /// A pinch is in progress; painting waits until every finger lifts.
    pub gesture: bool,
    pub held: Option<([f32; 2], f64)>,
    pub last_ptr: Option<egui::Pos2>,
    keyboard: bool,
    pub ppp: f32,
    /// Card and graphics system that draw the window.
    pub display: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub startup: Option<graphics::Startup>,
    filtering: bool,
    pub timeline: bool,
    /// Write every frame when exporting to a format that allows it.
    pub export_all: bool,
    calm: bool,
    /// The next view change glides.
    glide: bool,
    /// Image on screen and when it appeared; key 0 is the welcome page.
    shown: (u64, f64),
    /// When the open dialog appeared.
    dialog_at: Option<f64>,
    last_sheet: Sheet,
}
/// Where preferences and recovery files live.
pub fn default_data_dir() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) { var("LOCALAPPDATA").map(|d| d.join("HexaPhoto")) }
    else if cfg!(target_os = "macos") { var("HOME").map(|d| d.join("Library/Application Support/HexaPhoto")) }
    else { var("XDG_DATA_HOME").or_else(|| var("HOME").map(|d| d.join(".local/share"))).map(|d| d.join("hexaphoto")) }
}
/// Name of the main shortcut key on this computer.
pub fn ctrl(ctx: &egui::Context) -> &'static str { if ctx.os().is_mac() { "Cmd" } else { "Ctrl" } }

fn hash_px(d: &[u8]) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); d.hash(&mut h); h.finish() }

impl App {
    pub fn new(ctx: &egui::Context, data_dir: Option<PathBuf>, files: Vec<PathBuf>) -> Self {
        theme::apply(ctx);
        platform::attach(ctx);
        let prefs = platform::load_prefs().or_else(|| data_dir.as_ref().and_then(|d| std::fs::read(d.join("prefs.bin")).ok())).and_then(|b| rmp_serde::from_slice(&b).ok()).unwrap_or_default();
        let mut a = Self {
            docs: vec![], cur: 0, tool: Tool::Brush, fg: [0.0; 3], bg: [1.0; 3], prefs,
            opts: Opts { combine: Combine::New, feather: 0.0, tolerance: 32.0, contiguous: true, all_layers: true, auto_select: false, gradient: Gradient::default(), grad_type: 0, grad_reverse: false, grad_from_colors: true, opacity: 1.0, sponge_up: true, mirror: [false; 2], shape_fill: true, shape_stroke: false, shape_width: 4.0, radius: 0.0, sides: 6.0, text: TextData::default(), crop_ratio: 0, sampling: transform::Sampling::Bicubic },
            act: Act::None, poly: vec![], pen: vec![], pen_closed: false, crop: None, transform: None, clone_src: None, clone_delta: None, last_stroke: None, dialog: None, last_filter: None, status: (String::new(), 0.0), clip: None, grid: false, rulers: false, panels: true, pressure: 1.0, cursor: None, how: Combine::New, zoom_req: None,
            hist: (0, [[0; 256]; 3]), rename: None, focus_text: false, thumbs: HashMap::new(), quitting: false, allow_quit: false, time: 0.0, data_dir, lock: None, autosave_at: 0.0,
            saved_prefs: vec![], saving: vec![], close_after: None, compact: false, sheet: None, touch: false, alt_once: false, distort: false, gesture: false, held: None, last_ptr: None, keyboard: false, ppp: 1.0, display: String::new(), filtering: false, timeline: false, export_all: false, calm: platform::calm(), glide: false, shown: (0, 0.0), dialog_at: None, last_sheet: Sheet::Layers,
            #[cfg(not(target_arch = "wasm32"))]
            startup: None,
        };
        a.start_recovery();
        for f in files { a.open_path(&f) }
        a
    }
    pub fn motion(&self) -> bool { self.prefs.motion.unwrap_or(!self.calm) }
    /// Eased progress of something that began at `at`, and a redraw while it runs.
    pub fn since(&self, at: f64, secs: f64, ctx: &egui::Context) -> f32 {
        let t = (self.time - at) / secs;
        if t >= 1.0 || !self.motion() { return 1.0 }
        ctx.request_repaint();
        theme::ease(t as f32)
    }
    pub fn say(&mut self, s: impl Into<String>) { self.status = (s.into(), self.time + 6.0) }
    pub fn ds(&mut self) -> Option<&mut DocState> { self.docs.get_mut(self.cur) }
    pub fn fg8(&self) -> [u8; 4] { let c = self.fg.map(to8); [c[0], c[1], c[2], 255] }
    pub fn brush(&mut self) -> &mut Brush {
        let t = self.tool;
        self.prefs.brushes.entry(t).or_insert_with(|| {
            // Fingers report meaningless pressure, so it starts off on touch platforms.
            let d = Brush { pressure_size: platform::DESKTOP, ..Default::default() };
            match t {
                Tool::Pencil => Brush { size: 1.0, hardness: 1.0, smoothing: 0.0, ..d },
                Tool::Dodge | Tool::Burn | Tool::Sponge => Brush { size: 60.0, hardness: 0.0, opacity: 0.3, ..d },
                Tool::Blur | Tool::Sharpen => Brush { size: 40.0, hardness: 0.3, opacity: 0.6, ..d },
                Tool::Smudge => Brush { size: 40.0, hardness: 0.4, opacity: 0.7, spacing: 0.05, pressure_size: false, ..d },
                Tool::SpotHeal | Tool::Heal => Brush { size: 30.0, hardness: 0.9, ..d },
                _ => d,
            }
        })
    }
    pub fn set_tool(&mut self, t: Tool) {
        if t == self.tool { return }
        self.finish_modes(true);
        self.tool = t;
    }
    /// Applies or cancels any open transform, crop or path.
    pub fn finish_modes(&mut self, apply: bool) {
        if apply { self.commit_transform() } else { self.cancel_transform() }
        self.crop = None;
        self.poly.clear();
    }
    fn add(&mut self, mut d: DocState) {
        self.finish_modes(true);
        if d.doc.animated() { self.timeline = true; if self.compact { self.say(format!("Animation with {} frames; find them under Frames", d.doc.anim.len())) } }
        if let Some(n) = d.doc.note.take() { self.say(n) }
        self.docs.push(d);
        self.cur = self.docs.len() - 1;
    }
    pub fn open_path(&mut self, p: &Path) {
        if let Some(i) = self.docs.iter().position(|d| d.path.as_deref() == Some(p)) { self.finish_modes(true); self.cur = i; return }
        match DocState::open(p.to_path_buf()) {
            Ok(d) => {
                self.add(d);
                self.prefs.recent.retain(|r| r != p);
                self.prefs.recent.insert(0, p.to_path_buf());
                self.prefs.recent.truncate(12);
            }
            Err(e) => self.dialog = Some(Dialog::Message("Could not open the file".into(), e)),
        }
    }
    pub fn place(&mut self, p: &Path) { self.place_doc(io::open(p), p) }
    fn place_doc(&mut self, r: Result<Document, String>, p: &Path) {
        match r {
            Ok(mut d) => {
                let name = p.file_stem().map_or("Placed".into(), |s| s.to_string_lossy().into_owned());
                let (w, h) = (d.w as i32, d.h as i32);
                let Some(s) = self.ds() else { return self.add(DocState::new(d, name, None)) };
                let mut l = if d.layers.len() == 1 && !d.layers[0].is_group() { d.layers.remove(0) } else { compose::flatten(&mut d.layers, &name) };
                l.name = name;
                l.translate((s.doc.w as i32 - w) / 2, (s.doc.h as i32 - h) / 2);
                s.doc.insert(l);
                s.touch_all();
                s.commit("Place image");
            }
            Err(e) => self.dialog = Some(Dialog::Message("Could not place the file".into(), e)),
        }
    }
    /// Handles files and save results delivered by the platform.
    fn receive(&mut self) {
        for m in platform::inbox() {
            match m {
                Incoming::File { pick: Pick::Font, name, bytes, .. } => match crate::engine::text::add_font(bytes) {
                    Some(f) => { self.opts.text.family = f.clone(); self.say(format!("Added {f}")) }
                    None => self.say(format!("{name} is not a usable font")),
                },
                Incoming::File { pick: Pick::Place, name, bytes, .. } => { let p = PathBuf::from(&name); self.place_doc(io::decode(&bytes, &p), &p) }
                Incoming::File { pick, name, uri, bytes } => {
                    let p = PathBuf::from(&name);
                    match io::decode(&bytes, &p) {
                        Ok(d) => {
                            let recovered = pick == Pick::Recover;
                            let mut s = DocState::new(d, if recovered { "Recovered image".into() } else { name }, (!recovered).then_some(p));
                            s.uri = uri;
                            if recovered { s.mark_unsaved(); s.autosaved = 0 }
                            self.add(s);
                            if recovered { self.say("Recovered unsaved work from last time") }
                        }
                        Err(e) => self.dialog = Some(Dialog::Message("Could not open the file".into(), e)),
                    }
                }
                Incoming::Saved { token, name, uri, error } => {
                    let Some(i) = self.saving.iter().position(|s| s.0 == token) else { if let Some(e) = error { if !e.is_empty() { self.say(e) } } else { self.say(format!("Exported {name}")) } continue };
                    let (key, rev, notes) = self.saving.remove(i);
                    let close = self.close_after.take() == Some(key);
                    if let Some(e) = error { if !e.is_empty() { self.dialog = Some(Dialog::Message("Could not save".into(), e)) } continue }
                    let Some(i) = self.docs.iter().position(|d| d.key == key) else { continue };
                    let s = &mut self.docs[i];
                    s.mark_saved_at(rev);
                    (s.path, s.uri, s.name) = (Some(PathBuf::from(&name)), uri, name.clone());
                    self.drop_recovery(key);
                    self.say(format!("Saved {name}"));
                    if !notes.is_empty() { self.dialog = Some(Self::psd_notes(&notes)) }
                    if close && !self.docs[i].modified() { self.close_now(i) }
                }
            }
        }
    }
    fn psd_notes(notes: &[String]) -> Dialog { Dialog::Message("Saved with simplifications".into(), format!("PSD cannot keep these HexaPhoto features editable:\n\n• {}\n\nSave a .hexaphoto project as well to keep everything.", notes.join("\n• "))) }
    /// Encodes and hands a document to the browser or Android; the answer arrives in `receive`.
    pub fn send(&mut self, i: usize, name: &str, export: bool) {
        let q = self.prefs.quality;
        let Some(s) = self.docs.get_mut(i) else { return };
        s.flush();
        let (key, rev, same) = (s.key, s.rev(), s.path.as_deref() == Some(Path::new(name)));
        let uri = if same && !export { s.uri.clone() } else { String::new() };
        let e = io::ext(Path::new(name));
        match io::encode_as(&mut s.doc, &e, q, if export { self.export_all } else { e == "gif" }) {
            Ok((bytes, notes)) => {
                if !export { self.saving.retain(|s| s.0 != key); self.saving.push((key, rev, notes)) }
                platform::save(if export { 0 } else { key }, name, &uri, bytes);
            }
            Err(e) => self.dialog = Some(Dialog::Message("Could not save".into(), e)),
        }
    }
    /// Returns true when the document was written.
    pub fn save(&mut self, i: usize, ask: bool) -> bool {
        self.commit_transform();
        if !platform::DESKTOP {
            let Some(s) = self.docs.get(i) else { return false };
            if let Some(p) = s.path.as_ref().filter(|p| !ask && Self::keeps_all(s, p)) { let n = p.to_string_lossy().into_owned(); self.send(i, &n, false) }
            else { let stem = Path::new(&s.name).file_stem().map_or("Untitled".into(), |n| n.to_string_lossy().into_owned()); self.dialog = Some(Dialog::SaveName { name: stem, fmt: 0, doc: i }) }
            return false;
        }
        let q = self.prefs.quality;
        let Some(s) = self.docs.get_mut(i) else { return false };
        s.flush();
        // Flat formats would silently drop layers, so only layered files save in place.
        let direct = s.path.clone().filter(|p| !ask && Self::keeps_all(s, p));
        let path = direct.or_else(|| {
            let stem = Path::new(&s.name).file_stem().map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
            Self::ask_save(&format!("{stem}.{}", io::EXT))
        });
        let Some(p) = path else { return false };
        self.save_to(i, &p, q, true)
    }
    fn keeps_all(s: &DocState, p: &Path) -> bool { hexa_ui::PHOTO.is_own(&io::ext(p)) || (io::ext(p) == "psd" && !s.doc.animated()) || (!s.doc.animated() && s.doc.count() == 1 && s.doc.active().is_some_and(|l| matches!(l.kind, LayerKind::Raster(_)) && l.fx.is_empty())) }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    fn ask_save(_: &str) -> Option<PathBuf> { None }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    fn ask_save(name: &str) -> Option<PathBuf> {
        // Linux dialogs don't add the extension, so suggest one and complete a bare name.
        let name = if io::ext(Path::new(name)).is_empty() { format!("{name}.{}", io::EXT) } else { name.into() };
        let p = rfd::FileDialog::new().add_filter("HexaPhoto project", &[io::EXT]).add_filter("Layered PSD", &["psd"]).add_filter("Flat image", &platform::exts(&["png", "jpg", "webp", "bmp", "tiff", "gif", "tga"])).set_file_name(name).save_file()?;
        let full = p.with_extension(io::EXT);
        Some(if io::ext(&p).is_empty() && !full.exists() { full } else { p })
    }
    pub fn save_to(&mut self, i: usize, p: &Path, quality: u8, adopt: bool) -> bool {
        let Some(s) = self.docs.get_mut(i) else { return false };
        let e = io::ext(p);
        let r = io::encode_as(&mut s.doc, &e, quality, if adopt { e == "gif" } else { self.export_all }).and_then(|(b, n)| io::write_atomic(p, &b).map(|_| n));
        match r {
            Ok(notes) => {
                if adopt {
                    s.mark_saved();
                    s.path = Some(p.into());
                    s.name = p.file_name().map_or("Image".into(), |n| n.to_string_lossy().into_owned());
                    let k = s.key;
                    self.drop_recovery(k);
                }
                self.say(format!("Saved {}", p.display()));
                if !notes.is_empty() { self.dialog = Some(Self::psd_notes(&notes)) }
                true
            }
            Err(e) => { self.dialog = Some(Dialog::Message("Could not save".into(), e)); false }
        }
    }
    pub fn close(&mut self, i: usize) {
        if i >= self.docs.len() { return }
        self.finish_modes(true);
        self.cur = i;
        if self.docs[i].modified() { self.dialog = Some(Dialog::ConfirmClose(i)) } else { self.close_now(i) }
    }
    pub fn close_now(&mut self, i: usize) {
        if i >= self.docs.len() { return }
        self.finish_modes(false);
        let d = self.docs.remove(i);
        self.drop_recovery(d.key);
        self.thumbs.clear();
        self.act = Act::None;
        if self.cur >= self.docs.len() || self.cur > i { self.cur = self.cur.saturating_sub(1) }
    }

    // ---- crash recovery ----
    fn recovery_file(&self, key: u64) -> Option<PathBuf> { self.data_dir.as_ref().map(|d| d.join("recovery").join(format!("{}-{key}.{}", std::process::id(), io::EXT))) }
    fn drop_recovery(&self, key: u64) { platform::autosave(key, None); if let Some(f) = self.recovery_file(key) { let _ = std::fs::remove_file(f); } }
    fn start_recovery(&mut self) {
        let Some(dir) = self.data_dir.as_ref().map(|d| d.join("recovery")) else { return };
        if std::fs::create_dir_all(&dir).is_err() { return }
        // A session holds its lock file open; files whose lock is free were left by a crash.
        let mut found = vec![];
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if !hexa_ui::PHOTO.is_own(&io::ext(&p)) { continue }
            let pid = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.split('-').next()).unwrap_or("").to_string();
            // Android runs one copy of the app, so nothing found there can be in use.
            let alive = !platform::ANDROID && std::fs::OpenOptions::new().write(true).open(dir.join(format!("{pid}.lock"))).is_ok_and(|f| f.try_lock().is_err());
            if !alive { found.push(p) }
        }
        let me = dir.join(format!("{}.lock", std::process::id()));
        self.lock = std::fs::File::create(me).ok().filter(|f| platform::ANDROID || f.try_lock().is_ok());
        if !found.is_empty() { self.dialog = Some(Dialog::Recover(found)) }
    }
    fn autosave(&mut self, idle: bool) {
        // Phones stop background apps without warning, so save more often there.
        if self.time < self.autosave_at || !idle { return }
        self.autosave_at = self.time + if platform::ANDROID { 15.0 } else { 90.0 };
        if platform::WEB || self.data_dir.is_some() {
            if let Ok(b) = rmp_serde::to_vec_named(&self.prefs) && b != self.saved_prefs {
                platform::store_prefs(&b);
                if let Some(d) = &self.data_dir { let _ = io::write_atomic(&d.join("prefs.bin"), &b); }
                self.saved_prefs = b;
            }
        }
        if platform::WEB {
            for s in &mut self.docs {
                if s.modified() && s.autosaved != s.rev() && let Ok(b) = io::encode_native(&s.hist[s.idx].1) { s.autosaved = s.rev(); platform::autosave(s.key, Some(b)) }
            }
            return;
        }
        if self.lock.is_none() { return }
        for i in 0..self.docs.len() {
            let Some(f) = self.recovery_file(self.docs[i].key) else { return };
            let s = &mut self.docs[i];
            if s.modified() && s.autosaved != s.rev() {
                s.autosaved = s.rev();
                let d = s.hist[s.idx].1.clone();
                std::thread::spawn(move || if let Ok(b) = io::encode_native(&d) { let _ = io::write_atomic(&f, &b); });
            }
        }
    }
    fn shutdown(&mut self) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        platform::close_clipboard();
        // The system can end the app without asking (Dock > Quit, logging out), so keep unsaved work then.
        let mut kept = false;
        for d in &self.docs {
            if !self.allow_quit && d.modified() && let Some(f) = self.recovery_file(d.key) {
                kept |= io::encode_native(&d.hist[d.idx].1).is_ok_and(|b| io::write_atomic(&f, &b).is_ok());
            } else { self.drop_recovery(d.key) }
        }
        let Some(dir) = &self.data_dir else { return };
        // Recovered originals are kept only until the session ends normally.
        if !kept { for e in std::fs::read_dir(dir.join("recovery")).into_iter().flatten().flatten() { if io::ext(&e.path()) == "recovered" { let _ = std::fs::remove_file(e.path()); } } }
        let _ = std::fs::create_dir_all(dir);
        if let Ok(b) = rmp_serde::to_vec_named(&self.prefs) { let _ = io::write_atomic(&dir.join("prefs.bin"), &b); }
        if self.lock.take().is_some() { let _ = std::fs::remove_file(dir.join("recovery").join(format!("{}.lock", std::process::id()))); }
    }

    // ---- clipboard ----
    fn copy(&mut self, merged: bool) -> bool {
        self.commit_transform();
        let Some(s) = self.ds() else { return false };
        s.refresh();
        let canvas = s.doc.rect();
        let r = s.doc.sel.as_ref().map_or(canvas, |m| m.bounds());
        let mut v = if merged { compose::composite(&s.doc, r) } else {
            let Some(l) = s.doc.active() else { return false };
            if l.is_group() { let mut g = l.clone(); g.visible = true; compose::flatten(&mut [g], "").pixels().read(r) } else { l.pixels().read(r.shift(-l.ox, -l.oy)) }
        };
        if let Some(m) = &s.doc.sel {
            for (i, p) in v.iter_mut().enumerate() { p[3] = (p[3] as u32 * m.get(r.x0 + i as i32 % r.w(), r.y0 + i as i32 / r.w()) as u32 / 255) as u8 }
        }
        let map = TileMap::from_vec(r, &v, [0; 4]);
        let b = map.content_bounds();
        if b.is_empty() { self.say("Nothing to copy here"); return false }
        let v = map.read(b);
        let bytes: &[u8] = bytemuck::cast_slice(&v);
        // Without a data folder (tests) the system clipboard is left alone.
        if self.data_dir.is_none() { self.clip = Some(Clip { hash: hash_px(bytes), w: b.w(), h: b.h(), px: map }); return true }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        let ok = platform::clipboard(|c| c.set_image(arboard::ImageData { width: b.w() as usize, height: b.h() as usize, bytes: bytes.into() })).is_some();
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        let ok = { platform::copy_image(b.w() as usize, b.h() as usize, bytes); true };
        self.clip = Some(Clip { hash: hash_px(bytes), px: map, w: b.w(), h: b.h() });
        if !ok { self.say("Copied inside HexaPhoto only; the system clipboard was busy") }
        true
    }
    pub fn paste(&mut self, img: Option<(usize, usize, Vec<u8>)>) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        let img = img.or_else(|| if self.data_dir.is_none() { None } else { platform::clipboard(|c| c.get_image()).map(|i| (i.width, i.height, i.bytes.into_owned())) });
        let ours = self.clip.as_ref().filter(|c| img.as_ref().is_none_or(|i| hash_px(&i.2) == c.hash)).cloned();
        let (px, w, h, keep) = match (ours, img) {
            (Some(c), _) => (c.px, c.w, c.h, true),
            (None, Some((w, h, b))) if b.len() == w * h * 4 => (TileMap::from_vec(IRect::new(0, 0, w as i32, h as i32), &bytemuck::cast_slice::<u8, [u8; 4]>(&b), [0; 4]), w as i32, h as i32, false),
            _ => return self.say("The clipboard has no image"),
        };
        self.commit_transform();
        let b = px.content_bounds();
        let Some(s) = self.docs.get_mut(self.cur) else {
            let v = px.read(IRect::new(b.x0, b.y0, b.x0 + w, b.y0 + h));
            return self.add(DocState::new(Document::from_pixels(w as u32, h as u32, &v, "Layer 1"), "Pasted image".into(), None));
        };
        let mut l = Layer::raster("Pasted", px);
        if !keep || b.intersect(&s.doc.rect()).is_empty() { l.translate((s.doc.w as i32 - w) / 2 - b.x0, (s.doc.h as i32 - h) / 2 - b.y0) }
        s.doc.insert(l);
        s.touch_all();
        s.commit("Paste");
    }
    /// Fills or clears the active layer (or its mask) inside the selection.
    pub fn fill(&mut self, c: Option<[f32; 3]>, name: &str) {
        let mut err = None;
        if let Some(s) = self.ds() {
            let (sel, canvas, on_mask) = (s.doc.sel.clone(), s.doc.rect(), s.edit_mask);
            if let Some(l) = s.doc.active_mut() {
                let (ox, oy) = (l.ox, l.oy);
                let k = |x: i32, y: i32| sel.as_ref().map_or(1.0, |m| m.get(x + ox, y + oy) as f32 / 255.0);
                let r = sel.as_ref().map_or(canvas, |m| m.bounds()).shift(-ox, -oy);
                let (lock, locked) = (l.lock_alpha, l.lock_pixels);
                if on_mask && let Some(m) = &mut l.mask {
                    let g = c.map_or(0.0, crate::engine::blend::lum);
                    m.map.map_rect(r, |x, y, v| { let v = v as f32 / 255.0; to8(v + (g - v) * k(x, y)) });
                } else if locked { err = Some("This layer's pixels are locked") }
                else if let Some(px) = l.raster_mut() {
                    px.map_rect(r, |x, y, p| {
                        let a = k(x, y);
                        match c {
                            Some(c) => { let mut q = premul(p); crate::engine::blend::over(&mut q, c, a, BlendMode::Normal); let mut o = unpremul(q); if lock { if p[3] == 0 { return p } let b = p.map(|v| v as f32 / 255.0); o = [0, 1, 2, 3].map(|i| if i == 3 { p[3] } else { to8(b[i] + (c[i] - b[i]) * a) }) } o }
                            None if lock => p,
                            None => { let q = to8(p[3] as f32 / 255.0 * (1.0 - a)); if q == 0 { [0; 4] } else { [p[0], p[1], p[2], q] } }
                        }
                    });
                    px.trim();
                } else { err = Some("Select a pixel layer first") }
            }
            if err.is_none() { s.touch_all(); s.commit(name) }
        }
        if let Some(e) = err { self.say(e) }
    }
    pub fn set_sel(&mut self, m: Option<Mask>, name: &str) {
        if let Some(s) = self.ds() { s.doc.sel = m.map(Arc::new); s.commit(name) }
    }
    pub fn set_look(&mut self, n: Option<usize>) { self.edit(n.map_or("Remove look", |n| ready::LOOKS[n]), |d| ready::set_look(d, n)) }
    pub fn fill_shape(&mut self, w: u32, h: u32) { self.edit("Size for sharing", |d| ready::fill_shape(d, w, h)) }
    pub fn passport(&mut self, kind: usize) {
        self.finish_modes(true);
        let Some(s) = self.ds() else { return };
        s.refresh();
        let d = ready::passport(&s.comp, s.doc.w, s.doc.h, kind);
        self.docs.push(DocState::new(d, "Passport photos".into(), None));
        self.cur = self.docs.len() - 1;
    }
    fn edit(&mut self, name: &str, f: impl FnOnce(&mut Document)) {
        if let Some(s) = self.ds() { f(&mut s.doc); s.touch_all(); s.commit(name) }
    }
    pub fn enabled(&self, c: Cmd) -> bool {
        use Cmd::*;
        let Some(s) = self.docs.get(self.cur) else { return matches!(c, New | Open | Batch | AddFont | Quit | Paste | Help | Graphics | Motion | Panels | SwapColors | ResetColors | Grid | Rulers | Snap) };
        let l = s.doc.active();
        match c {
            Undo => s.idx > 0 || s.pending.is_some(), Redo => s.idx + 1 < s.hist.len(),
            StrokeSel | HealSel | CropSel | SelNone | SelFeather | SelGrow | SelShrink | SelBorder | SelSmooth | SelMask => s.doc.sel.is_some(),
            LayerUngroup => l.is_some_and(|l| l.is_group()),
            LayerRaster => l.is_some_and(|l| matches!(l.kind, LayerKind::Text(_) | LayerKind::Shape(_)) || (!l.fx.is_empty() && !l.is_group())),
            LayerDup | LayerGroup | LayerClip | LayerUp | LayerDown | LayerDel => l.is_some(),
            LayerFlipH | LayerFlipV | Transform => l.is_some_and(|l| !l.is_group() && !l.is_adjust()),
            MaskAdd => l.is_some_and(|l| l.mask.is_none()), MaskDel | MaskInvert => l.is_some_and(|l| l.mask.is_some()),
            MaskApply => l.is_some_and(|l| l.mask.is_some() && matches!(l.kind, LayerKind::Raster(_))),
            LastFilter => self.last_filter.is_some(),
            Play | FrameDel | FramePrev | FrameNext | FrameTween | FrameReverse => s.doc.animated(),
            FrameLeft => s.doc.anim.frame > 0, FrameRight => s.doc.anim.frame + 1 < s.doc.anim.len(),
            FramesFromLayers => s.doc.layers.iter().filter(|l| !l.is_adjust()).count() > 1,
            GuidesDel => s.doc.guides.iter().any(|v| !v.is_empty()),
            FrameFlatten | AnimDel => !s.doc.anim.is_empty(), LayerAllFrames => l.is_some() && s.doc.animated(),
            _ => true,
        }
    }
    pub fn run(&mut self, ctx: &egui::Context, c: Cmd) {
        use Cmd::*;
        if !self.enabled(c) { return }
        // Commands act on settled state, except those that only change the view.
        if !matches!(c, ZoomIn | ZoomOut | Fit | Actual | Grid | Rulers | Snap | Panels | Timeline | Onion | Motion | SwapColors | ResetColors | Help | Graphics | AddFont | Undo | Play) {
            if let Some(s) = self.ds() { s.stop() }
            self.commit_transform();
            if let Some(s) = self.ds() { s.flush() }
        }
        let bg = self.bg;
        match c {
            New => self.dialog = Some(Dialog::New { name: "Untitled".into(), w: 1920.0, h: 1080.0, dpi: 72.0, bg: 0 }),
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            Open => for p in rfd::FileDialog::new().add_filter("Images and projects", &platform::exts(io::OPEN_EXT)).add_filter("All files", &["*"]).pick_files().unwrap_or_default() { self.open_path(&p) },
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            Open => platform::pick(Pick::Open),
            AddFont => platform::pick(Pick::Font),
            Place => platform::pick(Pick::Place),
            Save => { self.save(self.cur, false); }
            SaveAs => { self.save(self.cur, true); }
            Export => {
                let fmt = if self.docs[self.cur].doc.animated() { io::EXPORT_EXT.iter().position(|e| *e == "gif").unwrap_or(0) } else { 0 };
                self.export_all = fmt > 0;
                self.dialog = Some(Dialog::Export { fmt });
            }
            #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
            Batch => if let Some(files) = rfd::FileDialog::new().set_title("Choose the pictures to change").add_filter("Images and projects", &platform::exts(io::OPEN_EXT)).pick_files().filter(|f| !f.is_empty()) {
                self.dialog = Some(Dialog::Batch(Box::new(dialogs::Many::new(files, self.prefs.quality))));
            },
            #[cfg(any(target_arch = "wasm32", target_os = "android"))]
            Batch => {}
            Close => self.close(self.cur),
            Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Undo => if self.transform.is_some() { self.cancel_transform() } else if let Some(s) = self.ds() { s.undo() },
            Redo => if let Some(s) = self.ds() { s.redo() },
            Cut => if self.copy(false) { self.fill(None, "Cut") },
            Copy => { self.copy(false); }
            CopyMerged => { self.copy(true); }
            Paste => self.paste(None),
            Clear => if self.docs[self.cur].doc.sel.is_some() { self.fill(None, "Clear") } else { self.run(ctx, LayerDel) },
            FillFg => self.fill(Some(self.fg), "Fill"),
            FillBg => self.fill(Some(bg), "Fill"),
            StrokeSel => self.dialog = Some(Dialog::StrokeSel { width: 3.0, pos: 1 }),
            HealSel => { let r = self.ds().map(|s| { let r = crate::engine::paint::heal_selection(&mut s.doc); if r.is_ok() { s.touch_all(); s.commit("Heal selection") } r }); if let Some(Err(e)) = r { self.say(e) } }
            Transform => self.begin_transform(),
            ImageSize => { let s = &self.docs[self.cur].doc; self.dialog = Some(Dialog::ImageSize { w: s.w as f32, h: s.h as f32, dpi: s.dpi, link: true, sampling: transform::Sampling::Bicubic }) }
            CanvasSize => { let s = &self.docs[self.cur].doc; self.dialog = Some(Dialog::CanvasSize { w: s.w as f32, h: s.h as f32, anchor: (1, 1) }) }
            CropSel => { let b = self.docs[self.cur].doc.sel.as_ref().map_or(IRect::EMPTY, |m| m.bounds()); self.edit("Crop", |d| transform::set_canvas(d, b.x0, b.y0, b.w() as u32, b.h() as u32)) }
            Trim => {
                let s = &mut self.docs[self.cur];
                s.refresh();
                let b = TileMap::from_vec(s.doc.rect(), &s.comp, [0; 4]).content_bounds();
                if b.is_empty() || b == s.doc.rect() { self.say("There are no transparent edges to trim") } else { self.edit("Trim", |d| transform::set_canvas(d, b.x0, b.y0, b.w() as u32, b.h() as u32)) }
            }
            RotCw => self.edit("Rotate", |d| transform::rotate90(d, true)),
            RotCcw => self.edit("Rotate", |d| transform::rotate90(d, false)),
            Rot180 => self.edit("Rotate", |d| { transform::rotate90(d, true); transform::rotate90(d, true) }),
            RotAny => self.dialog = Some(Dialog::Rotate { a: 0.0, cut: true }),
            Frame => self.dialog = Some(Dialog::Frame { kind: 0, size: 5.0, color: [1.0; 3] }),
            Colors => if let Some(s) = self.ds() {
                s.refresh();
                let v = crate::engine::ready::palette(&s.comp, 8);
                let n = v.len();
                for c in v { let c = c.map(|v| v as f32 / 255.0); self.prefs.swatches.retain(|s| *s != c); self.prefs.swatches.push(c) }
                self.say(format!("Added {n} colors to the swatches"));
            },
            FlipH => self.edit("Flip", |d| transform::flip(d, true)),
            FlipV => self.edit("Flip", |d| transform::flip(d, false)),
            AutoTone | AutoContrast => {
                let Some(l) = self.docs[self.cur].doc.active() else { return };
                let h = compose::histogram(&l.pixels().read(l.pixels().content_bounds()));
                self.apply_now(LiveKind::Adjust(adjust::auto_levels(&h, c == AutoTone)), c.label());
            }
            LayerNew => self.edit("New layer", |d| { let n = d.count() + 1; d.insert(Layer::raster(format!("Layer {n}"), Pixels::blank())) }),
            LayerDup => if self.docs[self.cur].doc.sel.is_some() && self.docs[self.cur].doc.active().is_some_and(|l| !l.is_group() && !l.is_adjust()) { let old = self.clip.take(); if self.copy_internal() { self.paste_internal("Layer via copy") } self.clip = old } else { self.edit("Duplicate layer", |d| { d.duplicate(d.active); }) },
            LayerDel => if self.docs[self.cur].doc.count() <= 1 { self.say("An image needs at least one layer") } else { self.edit("Delete layer", |d| { d.remove(d.active); }) },
            LayerGroup => self.edit("Group", |d| d.group_layer(d.active)),
            LayerUngroup => self.edit("Ungroup", |d| { d.ungroup(d.active); }),
            LayerClip => self.edit("Clipping", |d| if let Some(l) = d.active_mut() { l.clip = !l.clip }),
            LayerRaster => self.edit("Rasterize", |d| if let Some(l) = d.active_mut() {
                l.rasterize();
                if !l.fx.is_empty() {
                    let mut c = l.clone();
                    (c.opacity, c.mode, c.clip, c.visible, c.fill) = (1.0, BlendMode::Normal, false, true, l.fill);
                    let f = compose::flatten(&mut [c], &l.name);
                    (l.kind, l.ox, l.oy, l.mask, l.fill) = (f.kind, 0, 0, None, 1.0);
                    l.fx.clear();
                }
            }),
            LayerMerge => self.merge_down(),
            LayerFlatten if self.docs[self.cur].doc.animated() => self.frame_cmd(FrameFlatten),
            LayerFlatten => self.edit("Flatten", |d| {
                let v = { d.prepare(); compose::composite(d, d.rect()) };
                let l = Layer::raster("Background", TileMap::from_vec(d.rect(), &v, [0; 4]));
                d.active = l.id;
                d.layers = vec![l];
            }),
            LayerStamp => self.edit("Stamp visible", |d| { d.prepare(); let v = compose::composite(d, d.rect()); let l = Layer::raster("Stamp", TileMap::from_vec(d.rect(), &v, [0; 4])); d.active = d.layers.last().map_or(0, |l| l.id); if d.active().is_some_and(|l| l.is_group()) { d.active = l.id; d.layers.push(l) } else { d.insert(l) } }),
            LayerUp => self.edit("Reorder", |d| { d.nudge(d.active, true); }),
            LayerDown => self.edit("Reorder", |d| { d.nudge(d.active, false); }),
            LayerFlipH | LayerFlipV => { self.begin_transform(); if let Some(t) = &mut self.transform { t.flip(c == LayerFlipH) } self.commit_transform() }
            Play | FrameAdd | FrameDraw | FrameDel | FramePrev | FrameNext | FrameLeft | FrameRight | FrameReverse | FramesFromLayers | FrameFlatten | AnimDel | LayerAllFrames => { if c == Play { self.commit_transform() } self.frame_cmd(c) }
            FrameTween => self.dialog = Some(Dialog::Tween(4.0)),
            Timeline => if self.compact { self.sheet = if self.sheet == Some(Sheet::Frames) { None } else { Some(Sheet::Frames) } } else { self.timeline = !self.timeline },
            Onion => self.prefs.onion = !self.prefs.onion,
            Motion => self.prefs.motion = Some(!self.motion()),
            MaskAdd => { self.edit("Add mask", |d| { let sel = d.sel.take(); let r = d.rect(); if let Some(l) = d.active_mut() { let (ox, oy) = (l.ox, l.oy); let mut map = TileMap::new(if sel.is_some() { 0u8 } else { 255 }); if let Some(m) = sel { map.write(r.shift(-ox, -oy), &m.data) } l.mask = Some(LayerMask { map, enabled: true }) } }); if let Some(s) = self.ds() { s.edit_mask = true } }
            MaskInvert => self.edit("Invert mask", |d| if let Some(m) = d.active_mut().and_then(|l| l.mask.as_mut()) { let b = m.map.tile_bounds(); let v: Vec<u8> = m.map.read(b).iter().map(|v| 255 - v).collect(); m.map = TileMap::from_vec(b, &v, 255 - m.map.default_value()) }),
            MaskApply => self.edit("Apply mask", |d| if let Some(l) = d.active_mut() && let Some(m) = l.mask.take() && let Some(p) = l.raster_mut() { let b = p.tile_bounds(); p.map_rect(b, |x, y, v| { let a = (v[3] as u32 * m.map.get(x, y) as u32 / 255) as u8; if a == 0 { [0; 4] } else { [v[0], v[1], v[2], a] } }); p.trim() }),
            MaskDel => self.edit("Delete mask", |d| if let Some(l) = d.active_mut() { l.mask = None }),
            SelAll => { let (w, h) = { let d = &self.docs[self.cur].doc; (d.w as i32, d.h as i32) }; self.set_sel(Some(Mask::new(w, h, 255)), "Select all") }
            SelNone => self.set_sel(None, "Deselect"),
            SelInv => { let d = &self.docs[self.cur].doc; let m = match &d.sel { Some(m) => m.invert(), None => Some(Mask::new(d.w as i32, d.h as i32, 255)) }; self.set_sel(m, "Invert selection") }
            SelLayer => { let s = &mut self.docs[self.cur]; s.refresh(); let r = s.doc.rect(); let m = s.doc.active().and_then(|l| Mask { w: r.w(), h: r.h(), data: l.pixels().read(r.shift(-l.ox, -l.oy)).iter().map(|p| p[3]).collect() }.some()); self.set_sel(m, "Select layer content") }
            SelRange => { let c = self.fg; self.dialog = Some(Dialog::ColorRange { color: c, fuzz: 80.0 }) }
            SelFeather | SelGrow | SelShrink | SelBorder | SelSmooth => self.dialog = Some(Dialog::SelMod(c, 5.0)),
            SelMask => { self.edit("Selection to mask", |d| if let Some(l) = d.active_mut() { l.mask = None }); self.run(ctx, MaskAdd) }
            ZoomIn | ZoomOut | Actual => self.act = Act::ZoomTo(match c { ZoomIn => 1.5, ZoomOut => 1.0 / 1.5, _ => 0.0 }),
            Fit => if let Some(s) = self.ds() { s.fit = true; self.glide = true },
            Grid => self.grid = !self.grid,
            Rulers => { self.rulers = !self.rulers; if self.rulers { self.say("Drag from a ruler onto the image for a guide line") } }
            GuidesMid => self.edit("Guide lines", |d| for (v, long) in d.guides.iter_mut().zip([d.w, d.h]) { let m = (long as f32 / 2.0).round(); if !v.contains(&m) { v.push(m) } }),
            GuidesDel => self.edit("Remove guide lines", |d| d.guides = Default::default()),
            Snap => self.prefs.snap = !self.prefs.snap,
            Panels => self.panels = !self.panels,
            LastFilter => if let Some(k) = self.last_filter.clone() { let n = k.name(); self.apply_now(k, n) },
            SwapColors => std::mem::swap(&mut self.fg, &mut self.bg),
            ResetColors => (self.fg, self.bg) = ([0.0; 3], [1.0; 3]),
            Help => self.dialog = Some(Dialog::Help),
            Graphics => self.dialog = Some(Dialog::Graphics { api: self.prefs.api, gpu: self.prefs.gpu }),
        }
    }
    fn copy_internal(&mut self) -> bool {
        let Some(s) = self.ds() else { return false };
        s.refresh();
        let (Some(l), Some(m)) = (s.doc.active(), &s.doc.sel) else { return false };
        let r = m.bounds();
        let v: Vec<[u8; 4]> = l.pixels().read(r.shift(-l.ox, -l.oy)).into_iter().enumerate().map(|(i, p)| [p[0], p[1], p[2], (p[3] as u32 * m.get(r.x0 + i as i32 % r.w(), r.y0 + i as i32 / r.w()) as u32 / 255) as u8]).collect();
        let px = TileMap::from_vec(r, &v, [0; 4]);
        if px.content_bounds().is_empty() { self.say("The selection is empty on this layer"); return false }
        self.clip = Some(Clip { px, w: r.w(), h: r.h(), hash: 0 });
        true
    }
    fn paste_internal(&mut self, name: &str) {
        if let Some(c) = self.clip.clone() { self.edit(name, |d| { let l = Layer::raster(name, c.px); d.insert(l); d.sel = None }) }
    }
    fn merge_down(&mut self) {
        let Some(s) = self.ds() else { return };
        let a = s.doc.active;
        if s.doc.active().is_some_and(|l| l.is_group()) {
            return self.edit("Merge group", |d| if let Some(l) = d.active_mut() { let mut c = l.clone(); (c.opacity, c.mode, c.visible) = (1.0, BlendMode::Normal, true); let f = compose::flatten(&mut [c], &l.name); l.kind = f.kind; (l.ox, l.oy, l.mask) = (0, 0, None); if l.mode == BlendMode::PassThrough { l.mode = BlendMode::Normal } });
        }
        let Some(b) = s.doc.below(a) else { return self.say("There is no layer below to merge into") };
        if s.doc.layer(b).is_none_or(|l| l.is_group() || l.is_adjust()) { return self.say("The layer below cannot take merged pixels") }
        self.edit("Merge down", |d| {
            let (Some(top), Some(low)) = (d.remove(a), d.layer(b).cloned()) else { return };
            // Keep the lower layer's own blending; bake everything else.
            let mut base = low.clone();
            (base.opacity, base.mode, base.clip, base.visible) = (1.0, BlendMode::Normal, false, true);
            let mut m = compose::flatten(&mut [base, top], &low.name);
            (m.opacity, m.mode, m.clip, m.visible) = (low.opacity, low.mode, low.clip, low.visible);
            // Keeping the lower layer's identity keeps it in the same animation frames.
            m.id = b;
            d.active = b;
            if let Some(l) = d.layer_mut(b) { *l = m }
        });
    }
    /// Runs a filter or adjustment immediately with fixed settings.
    pub fn apply_now(&mut self, k: LiveKind, name: &str) {
        match dialogs::Live::new(self, k) {
            Ok(mut l) => { l.finish(self, name) }
            Err(e) => self.say(e),
        }
    }
    pub fn add_adjustment(&mut self, k: adjust::AdjKind) {
        self.edit("Adjustment layer", |d| d.insert(Layer::new(k.name(), LayerKind::Adjust(adjust::Adjustment::new(k)))));
    }
    pub fn open_filter(&mut self, k: LiveKind) {
        self.commit_transform();
        if let Some(s) = self.ds() { s.flush() }
        if matches!(&k, LiveKind::Adjust(a) if a.kind == adjust::AdjKind::Invert) { return self.apply_now(k, "Invert") }
        match dialogs::Live::new(self, k) { Ok(l) => self.dialog = Some(Dialog::Live(Box::new(l))), Err(e) => self.say(e) }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::Escape)) && self.dialog.is_none() { self.escape() }
        if ctx.egui_wants_keyboard_input() || self.dialog.is_some() || ctx.input(|i| i.pointer.any_down()) { return }
        let ev = ctx.input(|i| i.events.clone());
        for e in ev {
            match e {
                egui::Event::Copy => self.run(ctx, if ctx.input(|i| i.modifiers.shift) { Cmd::CopyMerged } else { Cmd::Copy }),
                egui::Event::Cut => self.run(ctx, Cmd::Cut),
                egui::Event::Paste(_) => self.run(ctx, Cmd::Paste),
                egui::Event::PasteImage(i) => self.paste(Some((i.resolution()[0], i.resolution()[1], i.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect()))),
                _ => {}
            }
        }
        // Longest modifier sets first, so Ctrl+Shift+S is not taken by Ctrl+S.
        let mut all: Vec<_> = Cmd::ALL.iter().filter_map(|c| c.shortcut().map(|s| (*c, s))).collect();
        all.sort_by_key(|(_, s)| std::cmp::Reverse(s.modifiers.shift as u8 + s.modifiers.alt as u8 + s.modifiers.command as u8));
        for (c, s) in all { if ctx.input_mut(|i| i.consume_shortcut(&s)) { self.run(ctx, c); return } }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) { return self.run(ctx, Cmd::Clear) }
        if ctx.input(|i| i.key_pressed(Key::Enter)) { return self.enter() }
        if ctx.input(|i| i.modifiers.command || i.modifiers.alt) { return }
        let step = if ctx.input(|i| i.modifiers.shift) { 10 } else { 1 };
        for (k, d) in [(Key::ArrowLeft, (-1, 0)), (Key::ArrowRight, (1, 0)), (Key::ArrowUp, (0, -1)), (Key::ArrowDown, (0, 1))] { if ctx.input(|i| i.key_pressed(k)) { self.nudge(d.0 * step, d.1 * step) } }
        if self.tool.is_brush() {
            let (dn, up) = ctx.input(|i| (i.key_pressed(Key::OpenBracket), i.key_pressed(Key::CloseBracket)));
            let hard = ctx.input(|i| i.modifiers.shift);
            if dn || up {
                let b = self.brush();
                if hard { b.hardness = (b.hardness + if up { 0.25 } else { -0.25 }).clamp(0.0, 1.0) } else { b.size = (if up { b.size * 1.2 + 1.0 } else { (b.size - 1.0) / 1.2 }).clamp(1.0, 2000.0).round() }
            }
        }
        for (n, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9, Key::Num0].iter().enumerate() {
            if ctx.input(|i| i.key_pressed(*k)) { let v = (n + 1) as f32 / 10.0; if self.tool.is_brush() { self.brush().opacity = v } else if let Some(s) = self.ds() { if let Some(l) = s.doc.active_mut() { l.opacity = v } s.touch_all(); s.commit("Layer opacity") } }
        }
        for t in Tool::ALL {
            let k = t.info().1;
            if ctx.input(|i| i.key_pressed(k)) {
                let g: Vec<Tool> = Tool::ALL.into_iter().filter(|x| x.info().1 == k).collect();
                let n = g.iter().position(|x| *x == self.tool).map_or(g[0], |i| g[(i + 1) % g.len()]);
                self.set_tool(n);
                break;
            }
        }
    }
    fn settle(&mut self, ctx: &egui::Context) {
        let busy = ctx.input(|i| i.pointer.any_down());
        let t = self.time;
        if let Some(s) = self.ds() && let Some((_, at)) = &s.pending {
            if !busy && t - at > 0.35 { s.flush() } else { ctx.request_repaint_after(std::time::Duration::from_millis(120)) }
        }
        let calm = matches!(self.act, Act::None) && !busy;
        if let Some(s) = self.docs.get(self.cur) && calm && s.comp_rev != self.hist.0 {
            self.hist = (s.comp_rev, compose::histogram(&s.comp));
        }
        if !self.docs.is_empty() { ctx.request_repaint_after(std::time::Duration::from_secs(30)) }
    }
    /// Notes a live edit; it becomes one history step once the user pauses.
    pub fn live(&mut self, name: &str) {
        let t = self.time;
        if let Some(s) = self.ds() {
            if s.pending.as_ref().is_some_and(|p| p.0 != name) { s.flush() }
            s.pending = Some((name.into(), t));
            s.touch_all();
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) { platform::feed(raw, ctx.pixels_per_point()) }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.time = ctx.input(|i| i.time);
        let area = ctx.content_rect();
        self.compact = area.width() < 900.0 || area.height() < 520.0;
        if self.compact || platform::ANDROID { let s = ui.spacing_mut(); s.interact_size.y = 30.0; s.button_padding = vec2(9.0, 6.0) }
        // Keep clear of system bars, camera cutouts and the soft keyboard.
        ui.painter().rect_filled(ctx.viewport_rect(), 0.0, ui.visuals().panel_fill);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let ui = &mut inner;
        if platform::took_back() {
            let open = self.dialog.is_some() || egui::Popup::is_any_open(&ctx) || self.transform.is_some() || self.crop.is_some() || !self.poly.is_empty() || !self.pen.is_empty() || !matches!(self.act, Act::None);
            if !open && self.sheet.take().is_none() { platform::background() }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.startup.as_mut().is_some_and(|s| s.frame()) { self.startup = None }
        self.receive();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_quit {
            self.finish_modes(true);
            if self.docs.iter().any(|d| d.modified()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::ConfirmQuit);
            } else { self.allow_quit = true }
        }
        if self.quitting && !self.allow_quit { self.allow_quit = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close) }
        // On the web, app.js delivers dropped files instead.
        #[cfg(not(target_arch = "wasm32"))]
        for f in ctx.input(|i| i.raw.dropped_files.clone()) { { let p = f.path().to_path_buf(); if self.docs.is_empty() || !ctx.input(|i| i.modifiers.shift) { self.open_path(&p) } else { self.place(&p) } } }
        let on = self.motion();
        if (ui.style().animation_time > 0.0) != on { hexa_ui::motion(&ctx, on); ui.style_mut().animation_time = ctx.global_style().animation_time }
        self.shortcuts(&ctx);
        let key = self.docs.get(self.cur).map_or(0, |d| d.key);
        if key != self.shown.0 || self.shown.1 == 0.0 { self.shown = (key, self.time) }
        for (i, d) in self.docs.iter_mut().enumerate() { if i != self.cur { d.stop() } }
        self.menu_bar(ui);
        self.options_bar(ui);
        if self.compact { self.phone_bars(ui) } else {
            self.status_bar(ui);
            self.toolbox(ui);
            self.side_panels(ui);
            self.timeline_panel(ui);
        }
        self.tabs(ui);
        let view = egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| if self.docs.is_empty() { self.welcome(ui) } else { self.canvas(ui) }).response.rect;
        if self.compact { self.toast(&ctx, view) }
        self.dialogs(&ctx);
        self.settle(&ctx);
        let filtering = matches!(self.dialog, Some(Dialog::Live(_)));
        if self.filtering && !filtering { crate::engine::gpu::release() }
        self.filtering = filtering;
        let idle = matches!(self.act, Act::None) && !ctx.input(|i| i.pointer.any_down());
        self.autosave(idle);
        let want = ctx.egui_wants_keyboard_input();
        if want != self.keyboard { self.keyboard = want; platform::keyboard(want) }
        let title = self.docs.get(self.cur).map_or("HexaPhoto".into(), |d| format!("{}{} - HexaPhoto", d.name, if d.modified() { "*" } else { "" }));
        let id = egui::Id::unique("window-title");
        if ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&title) { platform::title(&title, self.docs.iter().any(|d| d.modified())); ctx.data_mut(|d| d.insert_temp(id, title.clone())); ctx.send_viewport_cmd(egui::ViewportCommand::Title(title)) }
    }
    #[cfg(target_arch = "wasm32")]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) { self.shutdown() }
    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self) { self.shutdown() }
}

/// Window icon.
pub fn icon() -> egui::IconData { hexa_ui::window_icon(&hexa_ui::PHOTO) }
#[cfg(not(target_arch = "wasm32"))]
pub fn options(ctx_title: &str) -> eframe::NativeOptions {
    eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title(ctx_title).with_inner_size(vec2(1500.0, 940.0)).with_min_inner_size(vec2(900.0, 600.0)).with_icon(icon()).with_app_id("hexaphoto"),
        // The stock Mac menu quits without asking to save; the app handles Cmd+Q itself.
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|b| { use winit::platform::macos::EventLoopBuilderExtMacOS; b.with_default_menu(false); })),
        ..Default::default() }
}
