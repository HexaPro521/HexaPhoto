//! Chooses the graphics system at start-up and recovers when a driver crashes.
use super::App;
use crate::engine::gpu::{self, Api};
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use std::fs::File;
use wgpu::{Adapter, Backend, Backends, DeviceType, Instance, InstanceDescriptor, Limits};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}};

/// Held while graphics start up. A marker file left without its lock means the last start crashed.
pub struct Startup { file: Option<(File, PathBuf)>, ready: Arc<AtomicBool>, frames: u32 }
pub struct Plan { api: Api, card: bool, safe: bool, start: Startup }

/// Decides what to use from the saved preferences.
pub fn plan(dir: Option<&Path>) -> Plan {
    let prefs = dir.map(super::read_prefs).unwrap_or_default();
    let marker = dir.map(|d| d.join("graphics.starting"));
    let safe = marker.as_ref().is_some_and(|m| File::open(m).is_ok_and(|f| f.try_lock().is_ok()));
    let file = marker.and_then(|m| {
        std::fs::create_dir_all(m.parent()?).ok()?;
        let f = File::options().create(true).truncate(false).write(true).open(&m).ok()?;
        f.try_lock().ok()?;
        Some((f, m))
    });
    let api = if !safe { prefs.api } else if cfg!(target_os = "macos") { Api::Auto } else { Api::OpenGl };
    Plan { api, card: prefs.gpu && !safe, safe, start: Startup { file, ready: Default::default(), frames: 0 } }
}
impl Plan {
    pub fn safe(&self) -> bool { self.safe }
    /// Makes the window use the fastest suitable card and graphics system.
    pub fn apply(&self, o: &mut eframe::NativeOptions) {
        let api = self.api;
        let mut s = WgpuSetupCreateNew::without_display_handle();
        // Android lets only one graphics system use a window, so decide before one claims it.
        if api == Api::OpenGl || cfg!(target_os = "android") && !vulkan_works() { s.instance_descriptor.backends = Backends::GL } else if cfg!(target_os = "android") { s.instance_descriptor.backends = Backends::VULKAN }
        if crate::platform::cramped() {
            // Each graphics system and thread takes a large share of 2 GB. OpenGL takes the least.
            let _ = rayon::ThreadPoolBuilder::new().num_threads(4).build_global();
            match api {
                Api::Vulkan => s.instance_descriptor.backends = Backends::VULKAN,
                Api::Dx12 => s.instance_descriptor.backends = Backends::DX12,
                _ if works(Backends::GL) => s.instance_descriptor.backends = Backends::GL,
                _ => {}
            }
        }
        s.native_adapter_selector = Some(Arc::new(move |all, surface| {
            all.iter().filter(|a| capable(a) && surface.is_none_or(|s| a.is_surface_supported(s))).max_by_key(|a| gpu::rank(&a.get_info(), api)).cloned().ok_or_else(|| "No graphics driver can show a window".into())
        }));
        o.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(s);
        // One frame in flight keeps the brush close to the pointer.
        o.wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    }
    /// Creates the app and connects to the card in the background.
    pub fn launch(self, cc: &eframe::CreationContext, dir: Option<PathBuf>, files: Vec<PathBuf>) -> App {
        let mut a = App::new(&cc.egui_ctx, dir, files);
        if let Some(r) = &cc.wgpu_render_state { let i = r.adapter.get_info(); a.display = format!("{}, {}", i.name, gpu::backend_name(i.backend)); }
        let (ready, ctx) = (self.start.ready.clone(), cc.egui_ctx.clone());
        gpu::configure(self.api, self.card, move || { ready.store(true, Relaxed); ctx.request_repaint() });
        if self.safe {
            // Keep the safe choice, or every second start would crash.
            (a.prefs.api, a.prefs.gpu) = (self.api, false);
            a.say("Graphics failed last time, so HexaPhoto switched to a slower safe mode. Change it in View > Graphics");
        }
        a.startup = Some(self.start);
        a
    }
}
/// Whether the driver offers what the window needs.
fn capable(a: &Adapter) -> bool { a.get_info().backend == Backend::Gl || Limits::default().check_limits(&a.limits()) }
fn vulkan_works() -> bool { !gpu::emulated() && works(Backends::VULKAN) }
fn works(system: Backends) -> bool {
    let mut d = InstanceDescriptor::new_without_display_handle();
    d.backends = system;
    pollster::block_on(Instance::new(d).enumerate_adapters(system)).iter().any(|a| a.get_info().device_type != DeviceType::Cpu && capable(a))
}
impl Startup {
    /// Counts drawn frames; true once graphics have proved to work and the marker is gone.
    pub fn frame(&mut self) -> bool {
        self.frames += 1;
        if self.frames < 3 || !self.ready.load(Relaxed) { return false }
        if let Some((f, m)) = self.file.take() { drop(f); let _ = std::fs::remove_file(m); }
        true
    }
}
