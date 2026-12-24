//! Runs layer compositing and filters on the graphics card through Vulkan, DirectX 12 or Metal.
//! Every entry point returns `None` when the GPU can't or shouldn't do the work, and the caller
//! then uses the CPU code, which defines the correct result.
use super::adjust::Compiled;
use super::blend::BlendMode;
use super::doc::*;
use super::filters::Filter;
use super::tiles::*;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

/// Smaller areas are quicker on the CPU than a round trip to the card.
const MIN_PIXELS: usize = 400_000;
const SLOT: u64 = 65536 * 4;
const DEPTH: usize = 15;

/// Graphics system chosen by the user.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Api { #[default] Auto, Vulkan, Dx12, Metal, OpenGl }
impl Api {
    pub fn name(self) -> &'static str { match self { Api::Auto => "Automatic", Api::Vulkan => "Vulkan", Api::Dx12 => "DirectX 12", Api::Metal => "Metal", Api::OpenGl => "OpenGL" } }
    pub fn available() -> &'static [Api] {
        if cfg!(windows) { &[Api::Auto, Api::Vulkan, Api::Dx12, Api::OpenGl] } else if cfg!(target_os = "macos") { &[Api::Auto, Api::Metal] } else { &[Api::Auto, Api::Vulkan, Api::OpenGl] }
    }
}
pub fn backend_name(b: wgpu::Backend) -> &'static str {
    match b { wgpu::Backend::Vulkan => "Vulkan", wgpu::Backend::Dx12 => "DirectX 12", wgpu::Backend::Metal => "Metal", wgpu::Backend::Gl => "OpenGL", _ => "none" }
}
/// Scores an adapter: a separate card first, then the best graphics system for this computer.
pub fn rank(i: &wgpu::AdapterInfo, want: Api) -> i32 {
    use wgpu::{Backend as B, DeviceType as D};
    let kind = match i.device_type { D::DiscreteGpu => 40, D::IntegratedGpu => 30, D::VirtualGpu => 20, D::Other => 10, D::Cpu => 0 };
    let api = match i.backend { B::Vulkan => 4, B::Metal => 4, B::Dx12 => 3, B::Gl => -25, _ => -100 };
    let asked = matches!((want, i.backend), (Api::Vulkan, B::Vulkan) | (Api::Dx12, B::Dx12) | (Api::Metal, B::Metal) | (Api::OpenGl, B::Gl));
    kind + api + if asked { 1000 } else { 0 }
}

static ON: AtomicBool = AtomicBool::new(false);
static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// The Android emulator's Vulkan driver crashes on any work.
pub fn emulated() -> bool { ["/dev/goldfish_pipe", "/vendor/lib64/hw/vulkan.ranchu.so"].iter().any(|p| std::path::Path::new(p).exists()) }

/// Turns GPU processing on or off. The first use connects to the card in the background;
/// the CPU does the work until it is ready. `done` runs once connecting has ended.
pub fn configure(api: Api, on: bool, done: impl FnOnce() + Send + 'static) {
    set_enabled(on);
    if !on || GPU.get().is_some() { return done() }
    std::thread::spawn(move || { connect(api, false); done() });
}
/// Connects now. `software` also accepts a CPU-based driver, which is only useful for testing.
pub fn connect(api: Api, software: bool) -> bool { GPU.get_or_init(|| Gpu::new(api, software)).is_some() }
pub fn set_enabled(on: bool) { ON.store(on, Relaxed) }
fn get() -> Option<&'static Gpu> {
    if !ON.load(Relaxed) { return None }
    GPU.get()?.as_ref().filter(|g| !g.lost.load(Relaxed))
}
/// Card and graphics system in use, or why there is none.
pub fn status() -> String {
    if !ON.load(Relaxed) { return "Off".into() }
    match GPU.get() {
        None => "Connecting…".into(),
        Some(None) if crate::platform::cramped() => "Processor, to save memory on 32-bit Windows".into(),
        Some(None) => "No suitable graphics card; using the processor".into(),
        Some(Some(g)) if g.lost.load(Relaxed) => "The graphics driver stopped; using the processor".into(),
        Some(Some(g)) => format!("{}, {}", g.info.name, backend_name(g.info.backend)),
    }
}
/// Frees memory that is only useful while a filter dialog is open.
pub fn release() { if let Some(Some(g)) = GPU.get() { *lock(&g.source) = None; lock(&g.spare).clear(); } }

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms { w: u32, h: u32, x0: i32, y0: i32, band: u32, n: u32, a: u32, b: u32, p: [f32; 16], k: [f32; 40] }
impl Uniforms { fn new(r: IRect) -> Self { Self { w: r.w() as u32, h: r.h() as u32, x0: r.x0, y0: r.y0, ..bytemuck::Zeroable::zeroed() } } }

enum Held { Px(Weak<Vec<[u8; 4]>>), Mask(Weak<Vec<u8>>) }
impl Held { fn alive(&self) -> bool { match self { Held::Px(w) => w.strong_count() > 0, Held::Mask(w) => w.strong_count() > 0 } } }
struct Slot { at: u32, used: u64, held: Held }
/// Tiles kept on the card. The weak reference stops a tile's address from being reused, so it identifies the contents.
#[derive(Default)]
struct Pool { buf: Option<wgpu::Buffer>, slots: HashMap<usize, Slot>, free: Vec<u32>, len: u32, clock: u64 }

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
    layout: wgpu::BindGroupLayout,
    pipes: Mutex<HashMap<&'static str, wgpu::ComputePipeline>>,
    pool: Mutex<Pool>,
    spare: Mutex<Vec<wgpu::Buffer>>,
    source: Mutex<Option<(u64, IRect, wgpu::Buffer)>>,
    /// Most memory one operation or the tile pool may take.
    budget: u64,
    /// Pixel reads per submission, kept low enough that the driver never thinks the card has hung.
    work: u64,
    lost: Arc<AtomicBool>,
    /// Use the GPU even where the CPU is expected to win, for tests.
    all: bool,
}
const STORE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE.union(wgpu::BufferUsages::COPY_SRC).union(wgpu::BufferUsages::COPY_DST);
const BACK: wgpu::BufferUsages = wgpu::BufferUsages::MAP_READ.union(wgpu::BufferUsages::COPY_DST);

impl Gpu {
    fn new(api: Api, software: bool) -> Option<Self> {
        if cfg!(target_os = "android") && emulated() || crate::platform::cramped() { return None }
        let mut d = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        d.backends = wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL;
        let all = pollster::block_on(wgpu::Instance::new(d).enumerate_adapters(wgpu::Backends::all()));
        let name = std::env::var("HEXAPHOTO_GPU").unwrap_or_default().to_lowercase();
        let mut all: Vec<_> = all.into_iter().filter(|a| {
            let (i, l) = (a.get_info(), a.limits());
            (software || i.device_type != wgpu::DeviceType::Cpu) && l.max_storage_buffers_per_shader_stage >= 4 && l.max_compute_invocations_per_workgroup >= 64
                && a.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) && i.name.to_lowercase().contains(&name)
        }).collect();
        all.sort_by_key(|a| -rank(&a.get_info(), api));
        all.iter().find_map(|a| Self::open(a, software))
    }
    fn open(a: &wgpu::Adapter, all: bool) -> Option<Self> {
        let (info, limits) = (a.get_info(), a.limits());
        let (device, queue) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { label: Some("image processing"), required_limits: limits.clone(), ..Default::default() })).ok()?;
        let lost = Arc::new(AtomicBool::new(false));
        let l = lost.clone();
        device.set_device_lost_callback(move |_, _| l.store(true, Relaxed));
        let l = lost.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| { eprintln!("graphics: {e}"); l.store(true, Relaxed) }));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let ro = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry(0, wgpu::BufferBindingType::Uniform), entry(1, ro), entry(2, ro), entry(3, ro), entry(4, wgpu::BufferBindingType::Storage { read_only: false })] });
        let discrete = info.device_type == wgpu::DeviceType::DiscreteGpu;
        let cap = if crate::platform::NARROW { 256 << 20 } else if discrete { 2 << 30 } else if cfg!(target_os = "android") { 384 << 20 } else { 1 << 30 };
        let g = Self {
            budget: cap.min(limits.max_buffer_size).min(limits.max_storage_buffer_binding_size as u64), work: if discrete { 3_000_000_000 } else { 300_000_000 },
            device, queue, info, layout, pipes: Default::default(), pool: Default::default(), spare: Default::default(), source: Default::default(), lost, all,
        };
        g.self_test().then_some(g)
    }
    /// Runs a small job and checks the result, so a bad driver shows itself before an image is open.
    /// It also compiles the compositor, which the first redraw would otherwise wait for.
    fn self_test(&self) -> bool {
        let r = IRect::new(0, 0, 300, 300);
        let v: Vec<[u8; 4]> = (0..r.len()).map(|i| [i as u8, (i / 300) as u8, (i / 7) as u8, 255]).collect();
        let src = TileMap::from_vec(r, &v, [0; 4]);
        let c = Compiled::new(&super::adjust::Adjustment::new(super::adjust::AdjKind::Invert));
        let mut p = Program::new(r);
        p.plain(2);
        p.map(&src, 0, 0);
        p.adjust(&c, BlendMode::Normal, 1.0);
        let ok = self.run(p, r).is_some_and(|o| o.iter().zip(&v).all(|(a, b)| a[3] == 255 && (0..3).all(|i| a[i].abs_diff(255 - b[i]) <= 1)));
        if !ok { eprintln!("graphics: {} failed its self-test", self.info.name) }
        ok
    }
    /// Runs `f`, turning any graphics error into `None`.
    fn guarded<T>(&self, f: impl FnOnce() -> Option<T>) -> Option<T> {
        let scopes = [wgpu::ErrorFilter::Internal, wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory].map(|e| self.device.push_error_scope(e));
        let r = f();
        let mut bad = false;
        for (i, s) in scopes.into_iter().enumerate().rev() {
            if let Some(e) = pollster::block_on(s.pop()) {
                eprintln!("graphics: {e}");
                bad = true;
                // Running out of memory is temporary; anything else would fail again.
                if i < 2 { self.lost.store(true, Relaxed) } else { lock(&self.spare).clear(); *lock(&self.pool) = Pool::default(); }
            }
        }
        if bad || self.lost.load(Relaxed) { None } else { r }
    }
    fn pipe(&self, name: &'static str) -> wgpu::ComputePipeline {
        let mut pipes = lock(&self.pipes);
        pipes.entry(name).or_insert_with(|| {
            let mut code = include_str!("common.wgsl").to_string();
            if name == "compose" { code += include_str!("compose.wgsl") } else {
                let all = include_str!("filters.wgsl").replace('\r', "");
                let part = |head: &str| all.split_once(&format!("{head}\n")).map_or("", |(_, t)| t.split("\n//#").next().unwrap_or("")).to_string();
                let body = part(&format!("//# {name}"));
                code += &part("//## helpers");
                code.push('\n');
                if !body.contains("@compute") { code += &part("//## pixel"); }
                code.push('\n');
                code += &body;
                for i in 0..16 { code = code.replace(&format!("${i:x}"), &format!("u.p[{}][{}]", i / 4, i % 4)); }
            }
            let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(code.into()) });
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&self.layout)], immediate_size: 0 });
            self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(name), layout: Some(&layout), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None })
        }).clone()
    }
    fn take(&self, bytes: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let mut s = lock(&self.spare);
        if let Some(i) = (0..s.len()).filter(|i| s[*i].usage() == usage && s[*i].size() >= bytes && s[*i].size() <= bytes * 2).min_by_key(|i| s[*i].size()) { return s.swap_remove(i) }
        self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes.max(16).next_multiple_of(16), usage, mapped_at_creation: false })
    }
    fn give(&self, b: wgpu::Buffer) {
        let mut s = lock(&self.spare);
        s.push(b);
        while s.iter().map(|b| b.size()).sum::<u64>() > self.budget / 2 { s.remove(0); }
    }
    /// Records one pass; `groups` is the number of workgroups across and down.
    fn pass(&self, enc: &mut wgpu::CommandEncoder, name: &'static str, u: &Uniforms, bufs: [&wgpu::Buffer; 4], groups: (u32, u32)) {
        use wgpu::util::DeviceExt;
        let ub = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(u), usage: wgpu::BufferUsages::UNIFORM });
        fn e(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> { wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() } }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.layout, entries: &[e(0, &ub), e(1, bufs[0]), e(2, bufs[1]), e(3, bufs[2]), e(4, bufs[3])] });
        let mut p = enc.begin_compute_pass(&Default::default());
        p.set_pipeline(&self.pipe(name));
        p.set_bind_group(0, &group, &[]);
        p.dispatch_workgroups(groups.0, groups.1, 1);
    }
    /// Runs a per-pixel pass in bands small enough for the driver's time limit.
    fn bands(&self, name: &'static str, u: &Uniforms, bufs: [&wgpu::Buffer; 4], cost: u64) {
        let rows = ((self.work / (cost.max(1) * u.w as u64)) as u32 / 8 * 8).clamp(8, 32768);
        for y in (0..u.h).step_by(rows as usize) {
            let mut enc = self.device.create_command_encoder(&Default::default());
            self.pass(&mut enc, name, &Uniforms { band: y, ..*u }, bufs, (u.w.div_ceil(8), rows.min(u.h - y).div_ceil(8)));
            self.queue.submit([enc.finish()]);
        }
    }
    fn read(&self, b: &wgpu::Buffer, n: usize) -> Option<Vec<[u8; 4]>> {
        let bytes = n as u64 * 4;
        let back = self.take(bytes, BACK);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(b, 0, &back, 0, bytes);
        let at = self.queue.submit([enc.finish()]);
        let ok = Arc::new(AtomicBool::new(false));
        let o = ok.clone();
        back.map_async(wgpu::MapMode::Read, 0..bytes, move |r| o.store(r.is_ok(), Relaxed));
        self.device.poll(wgpu::PollType::Wait { submission_index: Some(at), timeout: None }).ok()?;
        if !ok.load(Relaxed) { return None }
        let v = {
            let m = back.get_mapped_range(0..bytes).ok()?;
            let px: &[[u8; 4]] = bytemuck::cast_slice(&m);
            px.par_iter().copied().with_min_len(1 << 16).collect()
        };
        back.unmap();
        self.give(back);
        Some(v)
    }
    /// Places every tile on the card and returns its slot numbers in order.
    fn upload(&self, tiles: &[Tile]) -> Option<(wgpu::Buffer, Vec<u32>)> {
        let mut guard = lock(&self.pool);
        let p = &mut *guard;
        p.clock += 1;
        let now = p.clock;
        let mut missing = std::collections::HashSet::new();
        for t in tiles { match p.slots.get_mut(&t.id()) { Some(s) => s.used = now, None => { missing.insert(t.id()); } } }
        let need = missing.len();
        if p.free.len() < need {
            let Pool { slots, free, .. } = p;
            slots.retain(|_, s| s.held.alive() || { free.push(s.at); false });
        }
        let cap = (self.budget / SLOT) as u32;
        if p.free.len() < need && p.len < cap || p.buf.is_none() {
            let len = (p.len + (need - p.free.len().min(need)) as u32).max(p.len * 3 / 2).max(64).min(cap);
            let new = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("tiles"), size: len as u64 * SLOT, usage: STORE, mapped_at_creation: false });
            if let Some(old) = &p.buf {
                let mut enc = self.device.create_command_encoder(&Default::default());
                enc.copy_buffer_to_buffer(old, 0, &new, 0, p.len as u64 * SLOT);
                self.queue.submit([enc.finish()]);
            }
            p.free.extend(p.len..len);
            p.len = len;
            p.buf = Some(new);
        }
        if p.free.len() < need {
            let mut old: Vec<_> = p.slots.iter().filter(|(_, s)| s.used != now).map(|(k, s)| (s.used, *k)).collect();
            old.sort_unstable();
            for (_, k) in old.into_iter().take(need - p.free.len()) { if let Some(s) = p.slots.remove(&k) { p.free.push(s.at) } }
        }
        if p.free.len() < need { return None }
        let buf = p.buf.clone()?;
        let at = tiles.iter().map(|t| {
            if let Some(s) = p.slots.get(&t.id()) { return s.at }
            let at = p.free.pop().unwrap_or(0);
            let (bytes, held): (&[u8], _) = match t { Tile::Px(a) => (bytemuck::cast_slice(a.as_slice()), Held::Px(Arc::downgrade(a))), Tile::Mask(a) => (a, Held::Mask(Arc::downgrade(a))) };
            self.queue.write_buffer(&buf, at as u64 * SLOT, bytes);
            p.slots.insert(t.id(), Slot { at, used: now, held });
            at
        }).collect();
        Some((buf, at))
    }
    fn run(&self, mut p: Program, r: IRect) -> Option<Vec<[u8; 4]>> {
        if p.deepest > DEPTH || r.len() as u64 * 4 > self.budget { return None }
        self.guarded(|| {
            // Two threads can composite at once, so the tiles stay locked in place until the work is submitted.
            let _one = lock(&COMPOSING);
            let (pool, at) = self.upload(&p.tiles)?;
            for (pos, i) in &p.fill { p.data[*pos] = at[*i] + 1 }
            if p.data.is_empty() { p.data.push(0) }
            let (ops, data) = (self.take(p.ops.len().max(1) as u64 * 48, STORE), self.take(p.data.len() as u64 * 4, STORE));
            self.queue.write_buffer(&ops, 0, bytemuck::cast_slice(&p.ops));
            self.queue.write_buffer(&data, 0, bytemuck::cast_slice(&p.data));
            let out = self.take(r.len() as u64 * 4, STORE);
            let u = Uniforms { n: p.ops.len() as u32, ..Uniforms::new(r) };
            self.bands("compose", &u, [&ops, &data, &pool, &out], 4 + p.ops.len() as u64 * 8);
            let v = self.read(&out, r.len());
            for b in [ops, data, out] { self.give(b) }
            v
        })
    }

    /// Blurs what `load` puts in a buffer. `box_r` asks for one box pass instead of a Gaussian.
    fn blur(&self, load: &'static str, u: &Uniforms, src: &wgpu::Buffer, none: &wgpu::Buffer, sigma: f32, box_r: Option<u32>) -> wgpu::Buffer {
        let bytes = u.w as u64 * u.h as u64 * 8;
        let (mut a, mut b) = (self.take(bytes, STORE), self.take(bytes, STORE));
        self.bands(load, u, [src, none, none, &a], 2);
        let mut steps: Vec<Option<u32>> = vec![];
        if let Some(r) = box_r { steps.push(Some(r)) } else if sigma >= 6.0 { steps.extend(super::filters::box_radii(sigma).map(|r| Some(r as u32))) } else if sigma >= 0.05 { steps.push(None) }
        for hor in [true, false] {
            for s in &steps {
                let mut v = Uniforms { a: if hor { 1 } else { u.w }, b: if hor { u.w } else { 1 }, ..*u };
                if let Some(r) = s {
                    v.n = *r;
                    let mut enc = self.device.create_command_encoder(&Default::default());
                    self.pass(&mut enc, "box", &v, [none, &a, none, &b], (if hor { u.h } else { u.w }.div_ceil(64), 1));
                    self.queue.submit([enc.finish()]);
                } else {
                    let k = super::filters::kernel(sigma);
                    v.n = (k.len() / 2) as u32;
                    for (o, w) in v.k.iter_mut().zip(&k[k.len() / 2..]) { *o = *w }
                    self.bands("kernel", &v, [none, &a, none, &b], k.len() as u64);
                }
                std::mem::swap(&mut a, &mut b);
            }
        }
        self.give(b);
        a
    }
    fn filter(&self, f: Filter, p: &[f32], src: &Pixels, r: IRect) -> Option<Vec<[u8; 4]>> {
        use Filter::*;
        let n = r.len() as u64;
        let mut u = Uniforms::new(r);
        for (o, v) in u.p.iter_mut().zip(p) { *o = *v }
        let sq = |r: f32| ((2.0 * r + 1.0) * (2.0 * r + 1.0)) as u64;
        // Pass name, pixel reads per pixel, blurs needed.
        let (name, cost, blurs): (&'static str, u64, &[f32]) = match f {
            Gaussian => ("copy", 1, &[p[0]]), BoxBlur => ("copy", 1, &[0.0]),
            Motion => { let (s, c) = p[0].to_radians().sin_cos(); (u.p[8], u.p[9]) = (c * p[1], -s * p[1]); ("motion", 4 * (p[1] as u64 + 1), &[]) }
            Zoom => ("zoom", 400, &[]), Spin => ("spin", 500, &[]), Lens => ("lens", 10 * (2 * p[0] as u64 + 1), &[]), Surface => ("surface", sq(p[0]), &[]),
            TiltShift => ("tiltshift", 3, &[p[0] * 0.4, p[0]]), Unsharp => ("unsharp", 2, &[p[1]]), HighPass => ("highpass", 2, &[p[0]]), Clarity => ("clarity", 2, &[p[1]]),
            AddNoise => ("addnoise", 8, &[]),
            Median | Dust => {
                // Counting costs grow with the area; past this the CPU's sliding histogram wins.
                if p[0] > 8.0 { return None }
                u.p[8] = (f == Dust) as u32 as f32;
                ("median", 8 * sq(p[0]), &[])
            }
            Twirl => ("twirl", 8, &[]), Bulge => ("bulge", 8, &[]), Wave => ("wave", 8, &[]), Ripple => ("ripple", 8, &[]), LensDistort => ("lensdistort", 8, &[]), Polar => ("polar", 8, &[]),
            // Some drivers stop a loop after 65535 steps, so larger cells go to the CPU.
            Mosaic if p[0] > 255.0 => return None,
            Mosaic => ("mosaic", 2, &[]), Crystallize => ("crystallize", 20, &[]), Halftone => ("halftone", 4, &[p[0] / 3.0]),
            Emboss => { let (s, c) = p[0].to_radians().sin_cos(); (u.p[8], u.p[9]) = (c * p[1] / 2.0, -s * p[1] / 2.0); ("emboss", 10, &[]) }
            Edges => ("edges", 10, &[]), Oil => ("oil", 2 * sq(p[0]) + 80, &[]), Solarize => ("solarize", 2, &[]),
            ShadowsHighlights => ("shadows", 4, &[p[2]]), Bloom => ("bloom", 3, &[p[1]]), Vignette => ("vignette", 3, &[]), Chromatic => ("chromatic", 10, &[]), Grain => ("grain", 10, &[]), Clouds => ("clouds", 40, &[]),
        };
        // Chips built into the processor are slower than its cores at these.
        let weak = self.info.device_type != wgpu::DeviceType::DiscreteGpu && self.info.backend != wgpu::Backend::Metal;
        if weak && !self.all && (matches!(f, Oil | Lens | Median | Dust | BoxBlur) || blurs.iter().any(|s| *s >= 6.0)) { return None }
        if n * if f == Lens { 24 } else { 8 } > self.budget || n * (8 + 8 * (blurs.len() as u64 + 1)) > self.budget * 2 { return None }
        self.guarded(|| {
            // Moving a slider reuses the picture already on the card.
            let input = {
                let mut s = lock(&self.source);
                match &*s {
                    Some((rev, rect, b)) if *rev == src.rev() && *rect == r => b.clone(),
                    _ => { *s = None; let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (n * 4).next_multiple_of(16), usage: STORE, mapped_at_creation: false }); self.queue.write_buffer(&b, 0, bytemuck::cast_slice(&src.read(r))); *s = Some((src.rev(), r, b.clone())); b }
                }
            };
            let none = self.take(16, STORE);
            let mut aux: Vec<wgpu::Buffer> = blurs.iter().map(|s| self.blur(if f == Bloom { "hot" } else { "load" }, &u, &input, &none, *s, (f == BoxBlur).then_some(p[0] as u32))).collect();
            if f == Lens {
                let b = self.take((r.w() as u64 + 1) * r.h() as u64 * 20, STORE);
                let mut enc = self.device.create_command_encoder(&Default::default());
                self.pass(&mut enc, "lens_pre", &u, [&input, &none, &none, &b], (u.h.div_ceil(64), 1));
                self.queue.submit([enc.finish()]);
                aux.push(b);
            }
            if f == Mosaic {
                let c = p[0] as u32;
                let (cw, ch) = (u.w.div_ceil(c), u.h.div_ceil(c));
                let b = self.take(cw as u64 * ch as u64 * 8, STORE);
                let mut enc = self.device.create_command_encoder(&Default::default());
                self.pass(&mut enc, "cells", &u, [&input, &none, &none, &b], (cw.div_ceil(8), ch.div_ceil(8)));
                self.queue.submit([enc.finish()]);
                aux.push(b);
            }
            let out = self.take(n * 4, STORE);
            self.bands(name, &u, [&input, aux.first().unwrap_or(&none), aux.get(1).unwrap_or(&none), &out], cost);
            let v = self.read(&out, r.len());
            for b in aux.into_iter().chain([none, out]) { self.give(b) }
            v
        })
    }
}
static COMPOSING: Mutex<()> = Mutex::new(());

enum Tile { Px(Arc<Vec<[u8; 4]>>), Mask(Arc<Vec<u8>>) }
impl Tile { fn id(&self) -> usize { match self { Tile::Px(a) => Arc::as_ptr(a) as usize, Tile::Mask(a) => Arc::as_ptr(a) as usize } } }
/// The layer stack as a list of steps that the shader runs for each pixel.
struct Program { rect: IRect, ops: Vec<[u32; 12]>, data: Vec<u32>, tiles: Vec<Tile>, fill: Vec<(usize, usize)>, depth: usize, deepest: usize }
impl Program {
    fn new(rect: IRect) -> Self { Self { rect, ops: vec![], data: vec![], tiles: vec![], fill: vec![], depth: 0, deepest: 0 } }
    fn op(&mut self, code: u32, mode: BlendMode, op: f32) -> &mut [u32; 12] {
        self.ops.push([code, mode as u32, op.to_bits(), 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let n = self.ops.len() - 1;
        &mut self.ops[n]
    }
    fn plain(&mut self, code: u32) {
        self.op(code, BlendMode::Normal, 1.0);
        match code { 1 | 7 => self.depth += 1, 4 | 8 => self.depth -= 1, _ => {} }
        self.deepest = self.deepest.max(self.depth);
    }
    /// Points the last step at a tile map.
    fn map<P: Pixel + bytemuck::Pod + PartialEq + Send + Sync>(&mut self, m: &TileMap<P>, ox: i32, oy: i32) {
        let r = self.rect.shift(-ox, -oy);
        let (x0, y0, x1, y1) = (r.x0.div_euclid(TS), r.y0.div_euclid(TS), (r.x1 - 1).div_euclid(TS), (r.y1 - 1).div_euclid(TS));
        let at = self.data.len() as u32;
        for y in y0..=y1 { for x in x0..=x1 {
            if let Some(t) = m.tile(x, y) { self.fill.push((self.data.len(), self.tiles.len())); self.tiles.push(P::tile(t)); }
            self.data.push(0);
        } }
        if let Some(o) = self.ops.last_mut() { o[3] = m.default_value().word(); o[4..10].copy_from_slice(&[at, x0 as u32, y0 as u32, (x1 - x0 + 1) as u32, ox as u32, oy as u32]); }
    }
    fn mask(&mut self, l: &Layer) -> bool {
        let Some(m) = l.mask.as_ref().filter(|m| m.enabled) else { return false };
        self.map(&m.map, l.ox, l.oy);
        true
    }
    fn list(&mut self, ls: &[Layer]) {
        let mut i = 0;
        while i < ls.len() {
            let base = &ls[i];
            let mut j = i + 1;
            while j < ls.len() && ls[j].clip { j += 1 }
            let clipped = &ls[i + 1..j];
            i = j;
            if !base.visible { continue }
            if base.is_adjust() || !clipped.iter().any(|c| c.visible) {
                self.draw(base);
                clipped.iter().filter(|c| c.visible).for_each(|c| self.draw(c));
                continue;
            }
            self.effects(base, false);
            self.plain(1);
            self.content(base);
            self.plain(9);
            clipped.iter().filter(|c| c.visible).for_each(|c| self.draw(c));
            self.plain(10);
            self.merge(base);
            self.effects(base, true);
        }
    }
    fn merge(&mut self, l: &Layer) { self.op(4, l.mode, l.opacity * l.fill); self.depth -= 1; }
    fn content(&mut self, l: &Layer) {
        if let Some(k) = l.children() { self.list(k) } else { self.plain(2); self.map(l.pixels(), l.ox, l.oy); }
        if l.mask.as_ref().is_some_and(|m| m.enabled) { self.plain(3); self.mask(l); }
    }
    fn effects(&mut self, l: &Layer, inner: bool) {
        let Some(f) = l.fx_out() else { return };
        for (mode, m) in if inner { &f.inner } else { &f.behind } { self.op(5, *mode, l.opacity); self.map(m, l.ox, l.oy); }
    }
    fn adjust(&mut self, c: &Compiled, mode: BlendMode, op: f32) {
        let at = self.data.len() as u32;
        let kind = match c {
            Compiled::Lut(l) => { l.iter().for_each(|c| self.data.extend(c.iter().map(|v| v.to_bits()))); 100 }
            Compiled::Map(m) => { self.data.extend(m.iter().flatten().map(|v| v.to_bits())); 101 }
            Compiled::Func(k, p) => { self.data.extend(p.iter().map(|v| v.to_bits())); *k as u32 }
        };
        self.op(6 | kind << 8, mode, op)[10] = at;
    }
    fn draw(&mut self, l: &Layer) {
        let op = l.opacity * l.fill;
        if let LayerKind::Adjust(a) = &l.kind {
            self.adjust(&Compiled::new(a), l.mode, op);
            if self.mask(l) && let Some(o) = self.ops.last_mut() { o[0] |= 1 << 16 }
            return;
        }
        if l.is_group() && l.mode == BlendMode::PassThrough {
            let kids = l.children().map_or(&[][..], |k| &k[..]);
            let masked = l.mask.as_ref().is_some_and(|m| m.enabled);
            if op >= 1.0 && !masked { return self.list(kids) }
            self.plain(7);
            self.list(kids);
            self.op(8, BlendMode::Normal, op);
            self.depth -= 1;
            if self.mask(l) && let Some(o) = self.ops.last_mut() { o[0] |= 1 << 16 }
            return;
        }
        self.effects(l, false);
        self.plain(1);
        self.content(l);
        self.merge(l);
        self.effects(l, true);
    }
}
trait Pixel: Sized + Copy { fn tile(t: &Arc<Vec<Self>>) -> Tile; fn word(self) -> u32; }
impl Pixel for [u8; 4] { fn tile(t: &Arc<Vec<Self>>) -> Tile { Tile::Px(t.clone()) } fn word(self) -> u32 { u32::from_le_bytes(self) } }
impl Pixel for u8 { fn tile(t: &Arc<Vec<Self>>) -> Tile { Tile::Mask(t.clone()) } fn word(self) -> u32 { self as u32 } }

/// Composites `rect`; the document must be `prepare`d.
pub fn composite(layers: &[Layer], rect: IRect) -> Option<Vec<[u8; 4]>> {
    if rect.len() < MIN_PIXELS { return None }
    let g = get()?;
    let mut p = Program::new(rect);
    p.list(layers);
    g.run(p, rect)
}
/// Applies a filter to `rect` of a layer, in the layer's own coordinates.
pub fn filter(f: Filter, p: &[f32], src: &Pixels, rect: IRect) -> Option<Vec<[u8; 4]>> {
    if rect.len() < MIN_PIXELS / 4 { return None }
    get()?.filter(f, p, src, rect)
}
pub fn adjust(c: &Compiled, src: &Pixels, rect: IRect) -> Option<Vec<[u8; 4]>> {
    if rect.len() < MIN_PIXELS { return None }
    let g = get()?;
    let mut p = Program::new(rect);
    p.plain(2);
    p.map(src, 0, 0);
    p.adjust(c, BlendMode::Normal, 1.0);
    g.run(p, rect)
}
