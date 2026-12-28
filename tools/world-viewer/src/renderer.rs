pub(crate) mod drive_frame;
pub use drive_frame::DriveFrame;
mod edges;
pub use edges::Edges;
mod helpers;
mod native;
pub use native::ContentRect;
mod perf;
pub use perf::RenderPlan;
pub(crate) use perf::shadow_bytes;
use crate::{
    scene::{Camera, Stream},
    timing::{Frame, GpuPass, Timer},
    upload::{Visible, World},
};
use anyhow::{Context, Result};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Instant,
};

static NEXT_DEPTH_ID: AtomicU64 = AtomicU64::new(1);
fn next_depth_id() -> u64 {
    NEXT_DEPTH_ID.fetch_add(1, Ordering::Relaxed)
}
use wgpu as w;
use winit::{dpi::PhysicalSize, window::Window};

/// Fixed logical board for model cameras, clicks and portable routes.
pub const DESIGN_SIZE: glam::Vec2 = glam::vec2(SIZE.width as f32, SIZE.height as f32);
pub const SIZE: w::Extent3d = w::Extent3d {
    width: 1008,
    height: 630,
    depth_or_array_layers: 1,
};
pub const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;
pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

/// Optional multisampled targets resolve into the same image used for capture.
pub struct Multisample {
    pub(crate) extent: w::Extent3d,
    pub(crate) format: w::TextureFormat,
    pub(crate) depth_readable: bool,
    clear_depth: f32,
    attachments: Option<(w::TextureView, w::TextureView)>,
}
impl Multisample {
    pub const COUNT: u32 = 4;
    pub fn new(device: &w::Device) -> Self {
        Self::sized(device, SIZE)
    }
    pub fn sized(device: &w::Device, size: w::Extent3d) -> Self {
        Self::configured(device, size, true)
    }
    /// The depth of every sample, where a shader can read it.
    pub(crate) fn depth(&self) -> Option<&w::TextureView> {
        self.attachments.as_ref().filter(|_| self.depth_readable).map(|a| &a.1)
    }
    pub(crate) fn enabled(&self) -> bool {
        self.attachments.is_some()
    }
    pub(crate) fn configured(device: &w::Device, size: w::Extent3d, enabled: bool) -> Self {
        Self::with_format(device, size, enabled, COLOR)
    }
    /// Match [`Renderer::scene_format`] for a scene that uses post-processing.
    pub fn with_format(
        device: &w::Device,
        size: w::Extent3d,
        enabled: bool,
        color: w::TextureFormat,
    ) -> Self {
        Self::build(device, size, enabled, color, false)
    }
    pub(crate) fn for_landscape(
        r: &Renderer,
        size: w::Extent3d,
        enabled: bool,
        color: w::TextureFormat,
    ) -> Self {
        // On OpenGL/GLES, multisampled textures with TEXTURE_BINDING break FBO
        // resolve; keep renderbuffers there and fall back to a 1x depth pass.
        let mut targets = Self::build(r.device(), size, enabled, color, r.info.backend != w::Backend::Gl);
        // Landscape uses reversed camera depth on both single- and multisampled targets.
        targets.clear_depth = 0.;
        targets
    }
    fn build(
        device: &w::Device,
        size: w::Extent3d,
        enabled: bool,
        color: w::TextureFormat,
        depth_readable: bool,
    ) -> Self {
        let target = |format, extra| {
            device
                .create_texture(&w::TextureDescriptor {
                    label: Some("multisample"),
                    size,
                    mip_level_count: 1,
                    sample_count: Self::COUNT,
                    dimension: w::TextureDimension::D2,
                    format,
                    usage: w::TextureUsages::RENDER_ATTACHMENT | extra,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let depth_extra = if depth_readable {
            w::TextureUsages::TEXTURE_BINDING
        } else {
            w::TextureUsages::empty()
        };
        Self {
            extent: size,
            format: color,
            depth_readable: enabled && depth_readable,
            clear_depth: 1.,
            attachments: enabled.then(|| (target(color, w::TextureUsages::empty()), target(DEPTH, depth_extra))),
        }
    }
}
mod flat_depth;
mod quality;
pub use quality::{FrameKind, PlanarResolution};

pub(crate) mod landscape_cache;
mod making;
mod room;
pub use room::Room;
pub(crate) use room::card_room;
mod trim;
pub use landscape_cache::LandscapeCacheStats;
pub struct Renderer {
    /// First, so that it goes first and nothing else is taken from under them.
    pub(crate) helpers: helpers::Helpers,
    edges: Edges,
    edge_pass: std::cell::RefCell<Option<edges::Pass>>,
    plan: RenderPlan,
    native_hud: bool,
    hud_pipeline: std::cell::OnceCell<w::RenderPipeline>,
    surface_format: w::TextureFormat,
    target_cap: Option<u64>,
    pub(crate) metrics: perf::Metrics,
    pub(crate) waiting: std::cell::RefCell<Option<crate::waiting::Hud>>,
    landscape_cache: Arc<std::sync::Mutex<landscape_cache::Cache>>,
    budget: quality::Budget,
    pub info: w::AdapterInfo,
    pub(crate) indirect: bool,
    /// Optional local cache of decoded terrain channels and mipmaps.
    pub material_cache: Option<std::path::PathBuf>,
    pub world: World,
    pub timer: Option<Timer>,
    pub(crate) skinning: crate::landscape::Skinning,
    pub(crate) paint: crate::paint::Shared,
    post: Option<crate::post::Post>,
    pub(crate) reflection_steps: u8,
    flat_depth: std::cell::OnceCell<flat_depth::Pass>,
    lens_pass:std::cell::RefCell<Option<crate::lens::Pass>>,
    media_pass: std::cell::RefCell<Option<crate::vfx::volume::Pass>>,
    occlusion: Option<crate::post::Occlusion>,
    capture_timer: Option<crate::timing::CaptureTimer>,
    live: Option<std::cell::RefCell<(usize, Timer)>>,
    device: w::Device,
    queue: w::Queue,
    scene: w::RenderPipeline,
    present: w::RenderPipeline,
    uniform: w::Buffer,
    camera: w::BindGroup,
    material: w::BindGroupLayout,
    sampler: w::Sampler,
    offscreen: w::Texture,
    pub(crate) color: w::TextureView,
    pub(crate) depth: w::TextureView,
    depth_id: u64,
    image: w::BindGroup,
}

fn pipeline(
    device: &w::Device,
    shader: w::ShaderModuleDescriptor,
    format: w::TextureFormat,
    buffers: &[w::VertexBufferLayout],
) -> w::RenderPipeline {
    let module = device.create_shader_module(shader);
    let world = !buffers.is_empty();
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: w::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(w::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: w::PrimitiveState {
            front_face: w::FrontFace::Ccw,
            cull_mode: world.then_some(w::Face::Back),
            ..Default::default()
        },
        depth_stencil: world.then_some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: true,
            depth_compare: w::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

fn attachment(view: &w::TextureView) -> Option<w::RenderPassColorAttachment<'_>> {
    Some(w::RenderPassColorAttachment {
        view,
        resolve_target: None,
        ops: w::Operations {
            load: w::LoadOp::Clear(w::Color {
                r: 0.45,
                g: 0.65,
                b: 0.9,
                a: 1.,
            }),
            store: w::StoreOp::Store,
        },
    })
}

pub struct Display {
    /// What the last wait for the screen brought (`wait_for_screen`), until the next `acquire`:
    /// a frame, or none. It goes before the surface.
    fetched: std::sync::Mutex<Option<Option<w::SurfaceTexture>>>,
    /// Private: a card gives out one frame at a time, so nobody gets the surface past `surface`.
    surface: Arc<w::Surface<'static>>,
    pub(crate) window: Arc<Window>,
    pub config: w::SurfaceConfiguration,
    pub renderer: Renderer,
    /// How frames are shown when they do not wait for the screen.
    unpaced: w::PresentMode,
}

impl Display {
    pub async fn new(window: Arc<Window>) -> Result<Self> {
        Self::create(window, false).await
    }
    /// Pace a game window to the display. Benchmark windows can use new() for uncapped output.
    pub async fn synced(window: Arc<Window>) -> Result<Self> {
        Self::create(window, true).await
    }
    pub async fn compact(window: Arc<Window>, sync: bool) -> Result<Self> {
        Self::create_mode(window, sync, Tier::Compact).await
    }
    /// Single-pass textured world, with native HUD by default.
    pub async fn lightweight(window: Arc<Window>, sync: bool) -> Result<Self> {
        Self::create_mode(window, sync, Tier::Lightweight).await
    }
    async fn create(window: Arc<Window>, sync: bool) -> Result<Self> {
        Self::create_mode(window, sync, Tier::requested()).await
    }
    async fn create_mode(window: Arc<Window>, sync: bool, tier: Tier) -> Result<Self> {
        let sync = match std::env::var("GW_PRESENT_MODE").as_deref() {
            Ok("fifo") => true,
            Ok("immediate") => false,
            _ => sync,
        };
        let options = w::InstanceDescriptor::from_env_or_default();
        match Self::open_backend(window.clone(), sync, &options, tier).await {
            Ok(display) => Ok(display),
            Err(error)
                if std::env::var_os("WGPU_BACKEND").is_none()
                    && options.backends.intersects(w::Backends::SECONDARY)
                    && options.backends.intersects(w::Backends::PRIMARY) =>
            {
                // Some X11 drivers report a compatible surface when a mixed
                // backend instance cannot actually present to that window.
                eprintln!("Graphics setup failed ({error:#}). Retrying primary backends.");
                let primary = w::InstanceDescriptor {
                    backends: options.backends & w::Backends::PRIMARY,
                    ..options
                };
                Self::open_backend(window, sync, &primary, tier)
                    .await
                    .context("primary graphics backend retry")
            }
            Err(error) => Err(error),
        }
    }

    async fn open_backend(
        window: Arc<Window>,
        sync: bool,
        options: &w::InstanceDescriptor,
        tier: Tier,
    ) -> Result<Self> {
        let size = window.inner_size();
        let instance = w::Instance::new(options);
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&w::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: w::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
            })
            .await
            .context("no graphics adapter for this window")?;
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("no default surface configuration")?;
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(w::TextureFormat::is_srgb)
            .context("display needs an sRGB surface")?;
        config.present_mode = [
            w::PresentMode::Immediate,
            w::PresentMode::Mailbox,
            w::PresentMode::Fifo,
        ]
        .into_iter()
        .find(|mode| caps.present_modes.contains(mode))
        .unwrap();
        let unpaced = if adapter.get_info().device_type == w::DeviceType::Cpu {
            w::PresentMode::Fifo
        } else {
            config.present_mode
        };
        // Software Vulkan surfaces may advertise immediate presentation but
        // reject it when configuring a virtual X11 display.
        if adapter.get_info().device_type == w::DeviceType::Cpu || sync {
            config.present_mode = w::PresentMode::Fifo;
        }
        if let Ok(value) = std::env::var("GW_FRAME_LATENCY")
            && let Ok(n @ 1..=3) = value.parse::<u32>()
        {
            config.desired_maximum_frame_latency = n;
        }
        if std::env::var("GW_PRESENT_MODE").as_deref() == Ok("mailbox")
            && caps.present_modes.contains(&w::PresentMode::Mailbox)
            && adapter.get_info().device_type != w::DeviceType::Cpu
        {
            config.present_mode = w::PresentMode::Mailbox;
        }
        let renderer = Renderer::new(&adapter, config.format, tier).await?;
        renderer.metrics.display.set([config.width, config.height]);
        Self::configure(&surface, &renderer, &config).await?;
        eprintln!(
            "{} {:?} {:?} {}x{}",
            renderer.info.name,
            renderer.info.backend,
            config.present_mode,
            config.width,
            config.height
        );
        Ok(Self {
            fetched: Default::default(),
            surface: Arc::new(surface),
            window,
            config,
            renderer,
            unpaced,
        })
    }

    async fn configure(
        surface: &w::Surface<'_>,
        renderer: &Renderer,
        config: &w::SurfaceConfiguration,
    ) -> Result<()> {
        let device = &renderer.device;
        device.push_error_scope(w::ErrorFilter::Validation);
        surface.configure(device, config);
        if let Some(error) = device.pop_error_scope().await {
            anyhow::bail!(
                "cannot configure {} {:?} {:?} at {}x{}: {error}",
                renderer.info.name,
                renderer.info.backend,
                config.present_mode,
                config.width,
                config.height
            );
        }
        Ok(())
    }
    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<()> {
        if size.width > 0 && size.height > 0 {
            let next = w::SurfaceConfiguration {
                width: size.width,
                height: size.height,
                ..self.config.clone()
            };
            self.give_back();
            pollster::block_on(Self::configure(&self.surface, &self.renderer, &next))?;
            self.renderer.metrics.display.set([next.width, next.height]);
            self.config = next;
        }
        Ok(())
    }

    /// Pace the frames to the screen, or let them run free. No frame may be drawn meanwhile.
    pub fn set_sync(&mut self, sync: bool) -> Result<()> {
        self.set_pace(sync, self.config.desired_maximum_frame_latency)
    }

    /// `set_sync`, with at most `ahead` finished frames waiting for the screen (1 to 3). Fewer
    /// answer sooner; with one, a frame that takes longer than the screen's own waits for the next.
    /// GW_FRAME_LATENCY, for a measurement, goes before it.
    pub fn set_pace(&mut self, sync: bool, ahead: u32) -> Result<()> {
        let present_mode = if sync { w::PresentMode::Fifo } else { self.unpaced };
        let fixed = std::env::var("GW_FRAME_LATENCY").ok().and_then(|n| n.parse().ok()).filter(|n| (1..=3).contains(n));
        let ahead = fixed.unwrap_or(ahead.clamp(1, 3));
        if self.config.present_mode != present_mode || self.config.desired_maximum_frame_latency != ahead {
            let next = w::SurfaceConfiguration { present_mode, desired_maximum_frame_latency: ahead, ..self.config.clone() };
            self.give_back();
            pollster::block_on(Self::configure(&self.surface, &self.renderer, &next))?;
            self.config = next;
        }
        Ok(())
    }

    fn fetched(&self) -> std::sync::MutexGuard<'_, Option<Option<w::SurfaceTexture>>> {
        self.fetched.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Give a frame back that was fetched and not drawn. It is shown, black: one thrown away stays
    /// taken on Vulkan, and on DX12 the wait it took is lost, so that later ones run into their limit.
    fn give_back(&self) {
        let Some(Some(frame)) = self.fetched().take() else { return };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.renderer.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Frame given back"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: w::Operations { load: w::LoadOp::Clear(w::Color::BLACK), store: w::StoreOp::Store },
            })],
            ..Default::default()
        }));
        self.renderer.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        frame.present();
    }

    /// The surface, for a presenter of its own. No frame of it is held here from then on, so whoever
    /// takes the window on can fetch one, whatever the owner before was about to draw.
    pub(crate) fn surface(&self) -> Arc<w::Surface<'static>> {
        self.give_back();
        self.surface.clone()
    }

    /// Wait until the screen takes another frame, and keep that frame for the next `acquire`. A game
    /// that reads its keys after this draws what the player does now, not what was asked before the
    /// wait. False when the last wait still stands. One that brought no frame stands too, or the
    /// `acquire` after it would wait a second time.
    pub fn wait_for_screen(&self) -> Result<bool> {
        if self.fetched().is_some() {
            return Ok(false);
        }
        let frame = self.acquire()?;
        *self.fetched() = Some(frame);
        Ok(true)
    }

    pub fn acquire(&self) -> Result<Option<w::SurfaceTexture>> {
        if let Some(frame) = self.fetched().take() {
            return Ok(frame);
        }
        match crate::standing::driver("the wait for the screen", || self.surface.get_current_texture()) {
            Ok(frame) => Ok(Some(frame)),
            Err(w::SurfaceError::Lost | w::SurfaceError::Outdated) => {
                pollster::block_on(Self::configure(&self.surface, &self.renderer, &self.config))?;
                Ok(None)
            }
            Err(w::SurfaceError::Timeout) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

type Targets = (w::Texture, w::TextureView, w::TextureView, w::BindGroup);

/// A graphics card as it was opened. Another thread makes a renderer of its own on it. What that
/// one draws is on the same card, so the window shows it without a copy through memory.
#[derive(Clone)]
pub struct Card {
    device: w::Device,
    queue: w::Queue,
    pub info: w::AdapterInfo,
    indirect: bool,
    plan: RenderPlan,
    target_cap: Option<u64>,
    // A worker and the window can both use a model's images. This
    // index holds only weak references to the uploaded textures.
    tiles: crate::paint::DeviceTiles,
    // Programs belong to the device. Frame targets, poses and mutable scene
    // state still belong to each renderer separately.
    landscape_cache: Arc<std::sync::Mutex<landscape_cache::Cache>>,
}
impl Card {
    /// A renderer without a window, of the tier that `headless` gives.
    pub fn renderer(mut self) -> Renderer {
        let tier = Tier::requested();
        // A card with too little room for the full targets stays compact.
        self.plan.compact = tier == Tier::Compact || self.plan.compact && self.plan.reason.is_some();
        self.plan.lightweight = tier == Tier::Lightweight;
        self.scene_renderer()
    }

    /// Prepare a scene for the window on a worker, using the window's actual
    /// tier (including any allocation fallback) on the same device and queue.
    pub fn scene_renderer(mut self) -> Renderer {
        self.plan.extent = [SIZE.width, SIZE.height];
        let present = pipeline(&self.device, w::include_wgsl!("present.wgsl"), COLOR, &[]);
        let targets = Renderer::targets(&self.device, &present, SIZE);
        Renderer::on(self, COLOR, present, targets, None, None)
    }
}

impl Renderer {
    pub fn is_compact(&self) -> bool { self.plan.compact }
    pub fn is_lightweight(&self) -> bool { self.plan.lightweight }
    pub(crate) fn lean(&self) -> bool { self.is_compact() || self.is_lightweight() }
    async fn new(adapter: &w::Adapter, format: w::TextureFormat, tier: Tier) -> Result<Self> {
        let cap = std::env::var("GW_TARGET_CAP_BYTES").ok().and_then(|s|s.parse().ok());
        let mut plan = RenderPlan::for_tier(adapter, [SIZE.width, SIZE.height], tier, cap)?;
        let info = adapter.get_info();
        let cover_timing = if std::env::var("GW_COVER_STATS").as_deref() == Ok("1") {
            w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
        } else { w::Features::empty() };
        let features = adapter.features()
            & (w::Features::TIMESTAMP_QUERY
                | w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                | crate::landscape::visibility::FEATURES
                | w::Features::TIMESTAMP_QUERY_INSIDE_PASSES
                | cover_timing
                | w::Features::TEXTURE_COMPRESSION_BC
                | w::Features::PIPELINE_CACHE);
        let (device, queue) = adapter
            .request_device(
                &w::DeviceDescriptor {
                    required_features: features,
                    // The HUD's picture array has more layers than wgpu's default limit of
                    // 256 (396 with the brass ability icons), so ask for what the adapter
                    // offers (2048 on the Radeon 680M and on Apple GPUs).
                    required_limits: w::Limits {
                        max_texture_array_layers: adapter.limits().max_texture_array_layers,
                        ..Default::default()
                    },
                    // Models come and go. In the usual blocks of up to 256 MB one that stays
                    // keeps all the room of those that went.
                    memory_hints: w::MemoryHints::Manual {
                        suballocated_device_memory_block_size: 32 << 20..64 << 20,
                    },
                    ..Default::default()
                },
                None,
            )
            .await?;
        crate::lost::watch(&device, &info);
        let timer = features
            .contains(w::Features::TIMESTAMP_QUERY)
            .then(|| Timer::new(&device, &queue));
        let live = (timer.is_some()
            && std::env::var_os("GW_FRAME_TRACE").is_some()
            && std::env::var("GW_GPU_TRACE").as_deref() != Ok("0"))
        .then(|| std::cell::RefCell::new((0, Timer::new(&device, &queue))));
        let present = pipeline(&device, w::include_wgsl!("present.wgsl"), format, &[]);
        let mut retried = false;
        let targets = loop {
            let [width,height] = plan.extent;
            device.push_error_scope(w::ErrorFilter::OutOfMemory);
            let targets = Self::targets(&device, &present, w::Extent3d { width,height,..SIZE });
            let Some(error) = device.pop_error_scope().await else {break targets};
            drop(targets);
            if retried { anyhow::bail!("minimum world allocation {width}×{height} failed: {error}"); }
            retried = true;
            plan.retry();
        };
        let indirect = adapter.get_downlevel_capabilities().flags.contains(w::DownlevelFlags::INDIRECT_EXECUTION);
        let card = Card { device, queue, info, indirect, plan, target_cap: cap, tiles: Default::default(), landscape_cache: Default::default() };
        Ok(Self::on(card, format, present, targets, timer, live))
    }
    /// The card this renderer draws on, for another renderer beside it (`Card::renderer`).
    pub fn card(&self) -> Card {
        Card {
            device: self.device.clone(),
            queue: self.queue.clone(),
            info: self.info.clone(),
            indirect: self.indirect,
            plan: self.plan.clone(),
            target_cap: self.target_cap,
            tiles: if self.is_compact() { Default::default() } else { self.paint.tiles.clone() },
            landscape_cache: self.landscape_cache.clone(),
        }
    }
    fn on(
        card: Card, format: w::TextureFormat, present: w::RenderPipeline, targets: Targets,
        timer: Option<Timer>, live: Option<std::cell::RefCell<(usize, Timer)>>,
    ) -> Self {
        let Card { device, queue, info, indirect, plan, target_cap, tiles, landscape_cache } = card;
        // Compact cutout exceptions are budgeted per renderer.
        let tiles = if plan.compact { Default::default() } else { tiles };
        let (offscreen, color, depth, image) = targets;
        let scene = pipeline(
            &device,
            w::include_wgsl!("world.wgsl"),
            COLOR,
            &[
                w::VertexBufferLayout {
                    array_stride: 32,
                    step_mode: w::VertexStepMode::Vertex,
                    attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2],
                },
                w::VertexBufferLayout {
                    array_stride: 48,
                    step_mode: w::VertexStepMode::Instance,
                    attributes: &w::vertex_attr_array![3=>Float32x4,4=>Float32x4,5=>Float32x4],
                },
            ],
        );
        let material = scene.get_bind_group_layout(1);
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("camera"),
            size: 64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &scene.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let sampler = |address| {
            device.create_sampler(&w::SamplerDescriptor {
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: w::FilterMode::Linear,
                min_filter: w::FilterMode::Linear,
                ..Default::default()
            })
        };
        let native = plan.compact || plan.lightweight;
        let skinning=crate::landscape::Skinning::default();
        skinning.defer.set(std::env::var("GW_CULL_SKIN").as_deref()==Ok("1"));
        let metrics = perf::Metrics {
            explicit: std::env::var("GW_TRACE_COPIES").as_deref()==Ok("1"),
            ..Default::default()
        };
        metrics.samples.set(1);
        metrics.display.set(plan.extent);
        metrics.ui.set(plan.extent);
        let depth_id = next_depth_id();
        let sampler = sampler(w::AddressMode::Repeat);
        Self {
            helpers: Default::default(),
            edges: Edges::requested().unwrap_or_default(),
            edge_pass: Default::default(),
            plan, metrics, target_cap,
            surface_format:format,
            native_hud:std::env::var("GW_NATIVE_HUD").map_or(native, |v|v=="1"),
            hud_pipeline:Default::default(),
            device,
            queue,
            info,
            indirect,
            material_cache: std::env::var_os("GW_MATERIAL_CACHE")
                .filter(|v| !v.is_empty())
                .map(Into::into),
            timer,
            waiting: Default::default(),
            landscape_cache,
            skinning,
            paint: crate::paint::Shared::on(tiles),
            post: None,
            reflection_steps: 36,
            budget: Default::default(),
            flat_depth: Default::default(),
            lens_pass: Default::default(),
            media_pass: Default::default(),
            occlusion: None,
            live,
            capture_timer: None,
            scene,
            present,
            uniform,
            camera,
            material,
            sampler,
            offscreen,
            color,
            depth,
            depth_id,
            image,
            world: World::default(),
        }
    }

    fn targets(
        device: &w::Device,
        present: &w::RenderPipeline,
        size: w::Extent3d,
    ) -> Targets {
        let target = |format, usage| {
            device.create_texture(&w::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let offscreen = target(
            COLOR,
            w::TextureUsages::COPY_DST
                | w::TextureUsages::TEXTURE_BINDING
                | w::TextureUsages::COPY_SRC,
        );
        let color = offscreen.create_view(&Default::default());
        let depth = target(DEPTH, w::TextureUsages::TEXTURE_BINDING).create_view(&Default::default());

        let image = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &present.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(&color),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(&device.create_sampler(
                        &w::SamplerDescriptor {
                            mag_filter: w::FilterMode::Linear,
                            min_filter: w::FilterMode::Linear,
                            ..Default::default()
                        },
                    )),
                },
            ],
        });
        (offscreen, color, depth, image)
    }
    /// Single-sample sRGB capture target for custom frame pipelines.
    pub fn color_target(&self) -> &w::TextureView {
        &self.color
    }
    pub fn extent(&self) -> w::Extent3d {
        self.offscreen.size()
    }
    /// Change physical render targets while keeping logical UI coordinates stable.
    pub fn resize_frame(&mut self, width: u32, height: u32) -> bool {
        let mut size = w::Extent3d {
            width: width.clamp(1, SIZE.width * 4),
            height: height.clamp(1, SIZE.height * 4),
            depth_or_array_layers: 1,
        };
        let fixed = if self.lean() { 0 } else { shadow_bytes() };
        let cap = self.target_cap.unwrap_or(u64::MAX);
        while (size.width > self.plan.max_side || size.height > self.plan.max_side ||
            fixed + 8 * u64::from(size.width)*u64::from(size.height) > cap)
            && (size.width>1 || size.height>1) {
            size.width = (size.width / 2).max(1);
            size.height = (size.height / 2).max(1);
        }
        if self.extent() == size {
            return false;
        }
        let old = self.extent();
        self.metrics.ui.set([size.width,size.height]);
        let retire = self.metrics.retired.clone();
        let bytes = old.width as usize * old.height as usize * 8;
        retire.fetch_add(bytes,Ordering::Relaxed);
        (self.offscreen, self.color, self.depth, self.image) =
            Self::targets(&self.device, &self.present, size);
        self.queue.on_submitted_work_done(move || { retire.fetch_sub(bytes,Ordering::Relaxed); });
        self.depth_id = next_depth_id();
        self.reset_history();
        if let Some(post) = &mut self.post {
            post.resize(&self.device, size)
        }
        true
    }
    /// Discard temporal samples on camera cuts or world replacement.
    pub fn reset_history(&self) {
        if let Some(pass) = self.lens_pass.borrow_mut().as_mut() {
            pass.reset_history();
        }
    }
    /// How edges in 3D scenes are smoothed. `Filter` and `Off` apply from the next
    /// frame. A landscape takes `Samples` when it is made and keeps it until it
    /// is made again. One that was made without them gets the filter meanwhile.
    pub fn set_edges(&mut self, edges: Edges) {
        self.edges = Edges::requested().unwrap_or(edges);
        if self.edges == Edges::Off { *self.edge_pass.get_mut() = None; }
    }
    pub fn edges(&self) -> Edges { self.edges }
    /// Give 3D scenes an HDR target with bloom, a tone curve and grading.
    /// Call before building a scene renderer: its pipelines follow
    /// [`Self::scene_format`]. Menus and other `paint` callers are unaffected.
    pub fn enable_post(&mut self, settings: crate::post::Settings) {
        if self.lean() { return; }
        let size = self.extent();
        self.post
            .get_or_insert_with(|| crate::post::Post::new(&self.device, size, COLOR, self.info.backend))
            .settings = settings;
    }
    /// Replace the final game colour function with trusted WGSL before drawing the UI.
    /// Maximum screen-space reflection samples per pixel, clamped to 4..64.
    /// Planar mirror rendering is independent of this setting.
    pub fn set_reflection_steps(&mut self, count: u8) {
        self.reflection_steps = count.clamp(4, 64);
        self.reset_history();
    }

    /// Define `fn gw_grade(c:vec3f, uv:vec2f)->vec3f`. A rejected edit preserves
    /// the last good pipeline. Pass None to restore the standard output.
    pub fn set_grade(&mut self, code: Option<&str>) -> Result<(),String> {
        self.post.as_mut().ok_or("enable post-processing before setting a grade")?
            .grade(&self.device,code)
    }
    /// Change the look between frames. None until `enable_post`.
    pub fn post_settings(&mut self) -> Option<&mut crate::post::Settings> {
        self.post.as_mut().map(|p| &mut p.settings)
    }
    /// Turn screen-space ambient occlusion on or off, or change its settings
    /// between frames. Only has an effect while the post-processing chain is
    /// enabled ([`Self::enable_post`]). `None` by default.
    pub fn set_occlusion(&mut self, occlusion: Option<crate::post::Occlusion>) {
        self.occlusion = occlusion;
    }
    /// Current screen-space ambient occlusion setting, or `None` when disabled.
    pub fn occlusion(&self) -> Option<crate::post::Occlusion> {
        self.occlusion
    }
    /// The colour format scene pipelines and their multisample targets must use.
    pub fn scene_format(&self) -> w::TextureFormat {
        if self.post.is_some() {
            crate::post::HDR
        } else {
            COLOR
        }
    }
    pub fn collect(&mut self, frames: &mut [Frame], wait: bool) {
        self.device.poll(if wait {
            w::Maintain::Wait
        } else {
            w::Maintain::Poll
        });
        if let Some(timer) = &mut self.timer {
            timer.collect(frames);
        }
    }

    pub fn render(
        &mut self,
        target: &w::Texture,
        camera: Camera,
        stream: &Stream,
        total: usize,
        frame: usize,
    ) -> Result<(Visible, Instant)> {
        if self.world.loaded < total {
            *stream.eye.lock().unwrap() = camera.eye;
            self.world.pump(
                stream,
                total,
                &self.device,
                &self.queue,
                &self.material,
                &self.sampler,
            )?;
        }
        let vp = camera.view_projection(SIZE.width as f32 / SIZE.height as f32);
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&vp.to_cols_array()));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let visible = {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("world"),
                color_attachments: &[attachment(&self.color)],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: w::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(true)),
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.scene);
            pass.set_bind_group(0, &self.camera, &[]);
            self.world.draw(&mut pass, vp)
        };
        self.scale(&mut encoder, target, self.timer.as_ref());
        if let Some(t) = &self.timer {
            t.resolve(&mut encoder);
        }
        self.submit(encoder.finish());
        let submitted = Instant::now();
        if let Some(t) = &mut self.timer {
            t.submitted(frame);
        }
        Ok((visible, submitted))
    }

    /// Present a full logical frame through the same scaler as the 3D viewport.
    pub fn present_image(&mut self, target: &w::Texture, image: &image::RgbaImage) {
        self.resize_frame(image.width(), image.height());
        let size = self.extent();
        assert_eq!(image.dimensions(), (size.width, size.height));
        self.queue.write_texture(
            self.offscreen.as_image_copy(),
            image.as_raw(),
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.blit(&mut encoder, target, None, true);
        self.submit(encoder.finish());
    }

    /// Composite an opaque UI strip over the offscreen frame without a GPU readback.
    pub fn frame_strip(&self, strip: &image::RgbaImage, y: u32) -> bool {
        let (width, height) = strip.dimensions();
        if width == 0
            || height == 0
            || width > self.extent().width
            || y.saturating_add(height) > self.extent().height
        {
            return false;
        }
        let mut dst = self.offscreen.as_image_copy();
        dst.origin.y = y;
        self.queue.write_texture(
            dst,
            strip.as_raw(),
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        true
    }

    /// Present the last offscreen pass directly, preserving its aspect ratio.
    pub fn present_frame(&self, encoder: &mut w::CommandEncoder, target: &w::Texture) {
        self.blit(encoder, target, None, true);
    }

    fn scale(&self, encoder: &mut w::CommandEncoder, target: &w::Texture, timer: Option<&Timer>) {
        self.blit(encoder, target, timer, false);
    }
    fn blit(
        &self,
        encoder: &mut w::CommandEncoder,
        target: &w::Texture,
        timer: Option<&Timer>,
        fit: bool,
    ) {
        self.blit_image(encoder, target, timer, fit, &self.image);
    }
    fn blit_image(
        &self,
        encoder: &mut w::CommandEncoder,
        target: &w::Texture,
        timer: Option<&Timer>,
        fit: bool,
        image: &w::BindGroup,
    ) {
        {
            let view = target.create_view(&Default::default());
            let mut output = attachment(&view).unwrap();
            output.ops.load = w::LoadOp::Clear(w::Color::BLACK);
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("scale"),
                color_attachments: &[Some(output)],
                timestamp_writes: timer.and_then(|t| t.writes(false)),
                ..Default::default()
            });
            if fit {
                let (w, h) = (target.width() as f32, target.height() as f32);
                let img = self.extent();
                let factor = (w / img.width as f32).min(h / img.height as f32);
                let (a, b) = (
                    (img.width as f32 * factor).min(w),
                    (img.height as f32 * factor).min(h),
                );
                pass.set_viewport((w - a) / 2., (h - b) / 2., a, b, 0., 1.);
            }
            pass.set_pipeline(&self.present);
            pass.set_bind_group(0, image, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn headless() -> Result<Self> {
        Self::headless_mode(Tier::requested())
    }
    pub fn headless_compact() -> Result<Self> {
        Self::headless_mode(Tier::Compact)
    }
    pub fn headless_lightweight() -> Result<Self> {
        Self::headless_mode(Tier::Lightweight)
    }
    fn headless_mode(tier: Tier) -> Result<Self> {
        Self::offscreen_mode(tier, w::PowerPreference::default())
    }
    /// Prefer the same adapter as the window when preparing its graphics.
    pub fn for_window(tier: Tier) -> Result<Self> {
        Self::offscreen_mode(tier, w::PowerPreference::HighPerformance)
    }
    fn offscreen_mode(tier: Tier, power_preference: w::PowerPreference) -> Result<Self> {
        // The Vulkan loader can crash when separate instances are created
        // and destroyed concurrently while naming debug objects. Keep one
        // offscreen instance per process. Each renderer owns its own device.
        static INSTANCE: std::sync::OnceLock<w::Instance> = std::sync::OnceLock::new();
        let mut options = w::InstanceDescriptor::from_env_or_default();
        let fallback = options.backends & w::Backends::SECONDARY;
        options.backends &= w::Backends::PRIMARY;
        let request = |instance: &w::Instance| {
            pollster::block_on(instance.request_adapter(&w::RequestAdapterOptions { power_preference, ..Default::default() }))
        };
        let adapter = (!options.backends.is_empty())
            .then(|| request(INSTANCE.get_or_init(|| w::Instance::new(&options))))
            .flatten()
            .or_else(|| {
                // EGL contexts must not be made current on concurrent threads.
                if fallback.is_empty() {
                    return None;
                }
                options.backends = fallback;
                request(&w::Instance::new(&options))
            })
            .context("offscreen rendering needs an adapter (software is fine)")?;
        pollster::block_on(Self::new(&adapter, COLOR, tier))
    }

    /// The picture drawn last, as it lies on the card.
    #[cfg(feature = "drive")]
    pub(crate) fn shown(&self) -> &w::Texture { &self.offscreen }
    pub fn device(&self) -> &w::Device {
        &self.device
    }
    pub fn queue(&self) -> &w::Queue {
        &self.queue
    }

    /// The landscape submits shadows before paint. Each query pair belongs
    /// to the next presented draw, and headless renders leave it untouched.
    pub(crate) fn shadow_pass(
        &self,
        target: Option<&w::Texture>,
        view: &w::TextureView,
        draw: impl FnOnce(&mut w::RenderPass),
    ) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let live = self
                .live
                .as_ref()
                .filter(|_| target.is_some())
                .map(|v| v.borrow());
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("scenery shadows"),
                timestamp_writes: live.as_ref().and_then(|v| v.1.pass(GpuPass::Shadow))
                    .or_else(|| self.capture(target).map(|c| c.writes(GpuPass::Shadow))),
                color_attachments: &[],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(&mut pass);
        }
        self.submit(encoder.finish());
    }

    /// One depth-only pass, over an empty map or over what `before` leaves in it.
    pub(crate) fn depth_pass(
        &self,
        target: Option<&w::Texture>,
        kind: GpuPass,
        view: &w::TextureView,
        clear: bool,
        before: impl FnOnce(&mut w::CommandEncoder),
        draw: impl FnOnce(&mut w::RenderPass),
    ) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        before(&mut encoder);
        {
            let live = self.live.as_ref().filter(|_| target.is_some()).map(|t| t.borrow());
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("kept shadows"),
                timestamp_writes: live.as_ref().and_then(|v| v.1.pass(kind))
                    .or_else(|| self.capture(target).map(|c| c.writes(kind))),
                color_attachments: &[],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(w::Operations {
                        load: if clear { w::LoadOp::Clear(1.) } else { w::LoadOp::Load },
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(&mut pass);
        }
        self.submit(encoder.finish());
    }

    /// Depth-only passes into several views, in one submission.
    pub(crate) fn depth_passes<'a>(
        &self,
        target: Option<&w::Texture>,
        kind: GpuPass,
        views: impl Iterator<Item = &'a w::TextureView>,
        mut draw: impl FnMut(usize, &mut w::RenderPass),
    ) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let live = self.live.as_ref().filter(|_| target.is_some()).map(|t| t.borrow());
        for (i, view) in views.enumerate() {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("light shadows"),
                timestamp_writes: live.as_ref().and_then(|v| v.1.pass(kind))
                    .or_else(|| self.capture(target).map(|c| c.writes(kind))),
                color_attachments: &[],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(i, &mut pass);
        }
        self.submit(encoder.finish());
    }
    pub(crate) fn skin_pass(&self, encoder: &mut w::CommandEncoder, record: impl FnOnce(&mut w::ComputePass)) {
        let timer = self.live.as_ref().map(|v|v.borrow());
        let writes=timer.as_ref().and_then(|t|t.1.pass(GpuPass::Skin));
        let mut pass=encoder.begin_compute_pass(&w::ComputePassDescriptor {
            label:Some("vertex deformation"),
            timestamp_writes:writes.map(|w|w::ComputePassTimestampWrites{
                query_set:w.query_set, beginning_of_pass_write_index:w.beginning_of_pass_write_index,
                end_of_pass_write_index:w.end_of_pass_write_index,
            })
        });
        record(&mut pass);
    }


    /// Collect one offscreen draw per call to finish_capture. Presentation
    /// and ordinary headless rendering do not enable these queries.
    pub fn enable_capture_timing(&mut self) -> bool {
        if self.device.features().contains(w::Features::TIMESTAMP_QUERY) {
            self.capture_timer = Some(crate::timing::CaptureTimer::new(&self.device, &self.queue));
        }
        self.capture_timer.is_some()
    }
    fn capture(&self, target: Option<&w::Texture>) -> Option<&crate::timing::CaptureTimer> {
        self.capture_timer.as_ref().filter(|c| target.is_none() && !c.pending())
    }
    /// Wait for the queue even when timestamps are unsupported.
    pub fn finish_capture(&self) -> Option<crate::timing::GpuSample> {
        if let Some(c) = self.capture_timer.as_ref().filter(|c| c.pending()) {
            return c.finish(&self.device);
        }
        self.device.poll(w::Maintain::Wait);
        None
    }
    /// Start nonblocking pass timing for presented frames. Returns false on
    /// devices without timestamps. Repeated calls preserve pending samples.
    /// Use with FrameTrace::open and trace_gpu when opting in from game code.
    pub fn enable_live_timing(&mut self) -> bool {
        if self.live.is_none() && self.device.features().contains(w::Features::TIMESTAMP_QUERY) {
            self.live = Some(std::cell::RefCell::new((0, Timer::new(&self.device, &self.queue))));
        }
        self.live.is_some()
    }
    /// Collect completed GPU pass timings, without stalling presentation.
    pub fn trace_gpu(&self, trace: &mut crate::timing::FrameTrace) {
        if let Some(live) = &self.live {
            self.device.poll(w::Maintain::Poll);
            let mut slot = live.borrow_mut();
            trace.gpu(slot.0, &mut slot.1);
        }
        self.trace_metrics(trace);
    }
    fn half_samples(&self, msaa: &Multisample) -> Option<u32> {
        (self.planar_resolution() == PlanarResolution::Half)
            .then_some(if msaa.enabled() { Multisample::COUNT } else { 1 })
    }
    pub(crate) fn prepare_lens(&self, msaa: &Multisample, mirror: bool) {
        if self.post.is_some() && msaa.format != COLOR {
            crate::lens::Pass::prepare(
                &mut self.lens_pass.borrow_mut(), &self.device, msaa.extent, mirror, self.half_samples(msaa),
            );
        }
    }
    pub(crate) fn prepare_media(&self, msaa: &Multisample) {
        if self.post.is_none() || msaa.format == COLOR {
            return;
        }
        let mut cache = self.media_pass.borrow_mut();
        cache.get_or_insert_with(|| crate::vfx::volume::Pass::new(&self.device, &self.queue, msaa.extent))
            .resize(&self.device, msaa.extent);
    }

    /// Draw a 3D scene and its HUD as two layers. With post-processing the
    /// scene passes through the chain and the HUD lands on the finished
    /// frame in a single-sample pass. Otherwise both share one pass, exactly
    /// like `paint`.
    pub fn paint_layers(
        &self,
        target: Option<&w::Texture>,
        msaa: &Multisample,
        scene: impl FnOnce(&mut w::RenderPass),
        hud: impl FnOnce(&mut w::RenderPass),
    ) {
        self.paint_layers_with_projection(
            target, msaa, None, None, None, None, None, None, None, None, None, false,
            |_, _, _| {}, |pass, _| scene(pass), |_| {}, false, hud,
        );
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_layers_with_projection(
        &self,
        target: Option<&w::Texture>,
        msaa: &Multisample,
        projection: Option<glam::Mat4>,
        outdoor: Option<&crate::landscape::environment::Prepared>,
        media: Option<crate::vfx::volume::Frame>,
        soft: Option<crate::landscape::soft::Frame<'_>>,
        patches: Option<crate::landscape::patches::Frame<'_>>,
        air: Option<crate::landscape::ribbons::Frame<'_>>,
        lens: Option<(glam::Mat4, crate::lens::Lens, bool, &crate::vfx::Vfx)>,
        queries: Option<&crate::landscape::cells::Queries>,
        zone_view: Option<&crate::landscape::visibility::Frame>,
        shared_shadows: bool,
        prepass: impl Fn(&mut w::RenderPass, usize, &crate::timing::Sections),
        scene: impl FnOnce(&mut w::RenderPass, &crate::timing::Sections),
        depth_fallback: impl FnOnce(&mut w::RenderPass),
        native: bool,
        hud: impl FnOnce(&mut w::RenderPass),
    ) {
        let Some(post) = self.post.as_ref().filter(|_| msaa.format != COLOR) else {
            return self.paint_split(target, msaa, w::Color::BLACK, native, true, |pass| {
                prepass(pass, 0, &Default::default());
                scene(pass, &Default::default());
            }, hud);
        };
        let mut live = self
            .live
            .as_ref()
            .filter(|_| target.is_some())
            .map(|t| t.borrow_mut());
        let timer = live.as_ref().map(|state| &state.1);
        // What reads the depth reads `self.depth`, with one sample to a point: the scene's own, or
        // a copy of its first samples. OpenGL resolves colour from renderbuffers and cannot read
        // several, so there the scene is drawn into it once more.
        let needs_fallback = msaa.enabled() && !msaa.depth_readable;
        let (settings, occlusion) = outdoor.map_or((post.settings, self.occlusion), |e|
            crate::landscape::environment::post(&e.env, post.settings, self.occlusion));
        let active_ao = occlusion
            .filter(|o| o.clean().strength > 0.)
            .zip(projection);
        let reflected = lens.is_some_and(|(_, _, b, _)| b);
        let half = reflected && self.half_samples(msaa).is_some();
        // The volumetric compositor uses the main view's depth and pixel grid.
        let media = media.filter(|_| !half);
        let depth_view = msaa.attachments.as_ref().map_or(&self.depth, |a| &a.1);
        if media.is_some() {
            self.prepare_media(msaa);
        }
        let cache = self.media_pass.borrow();
        let media = cache.as_ref().zip(media.as_ref());
        let mut lens_cache = self.lens_pass.borrow_mut();
        let planar = lens.is_some_and(|(_, l, _, _)| l.water.is_some_and(|w| w.planar));
        if lens.is_none() {
            // Keep pipelines and textures between short visits to water or interiors.
            // Suppress history while bypassed, including the first frame back.
            if let Some(pass) = lens_cache.as_mut() { pass.reset_history(); }
        } else {
            crate::lens::Pass::prepare(&mut lens_cache, &self.device, msaa.extent, planar, self.half_samples(msaa));
        }
        let after_media = lens_cache.as_ref().filter(|_| lens.is_some()).map_or(&post.scene, |p| {
            if reflected {
                p.mirror.as_ref().unwrap()
            } else {
                &p.source
            }
        });
        let scene_color = media.map_or(after_media, |(pass, _)| &pass.source);
        // Leave mirror targets alone.
        let air = air.filter(|_| !reflected && !needs_fallback);
        let patches = patches.filter(|_| !reflected);
        let read_depth = soft.is_some() || air.is_some() || patches.is_some() || media.is_some() || (!reflected && (active_ao.is_some() || lens.is_some()));
        let store_scene_depth = read_depth && !needs_fallback;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let (color_view, depth_view) = if half {
                let p = lens_cache.as_ref().unwrap();
                (p.mirror_msaa.as_ref().unwrap_or(scene_color), p.mirror_depth.as_ref().unwrap())
            } else {
                (msaa.attachments.as_ref().map_or(scene_color, |a| &a.0), depth_view)
            };
            let kind = if reflected {
                GpuPass::Mirror
            } else if shared_shadows {
                GpuPass::SceneReusingShadows
            } else {
                GpuPass::Scene
            };
            // Usually one pass. WebGPU permits one set of up to 4096 queries
            // per pass. Carry the prepass depth across any extra sets, then
            // shade once. On open ground the first pass also writes terrain
            // colour, which survives the intervening depth reduction.
            let sets = queries.map_or(&[][..], |q| q.sets());
            let timestamps = timer.and_then(|t| t.pass(kind))
                .or_else(|| self.capture(target).map(|c| c.writes(kind)));
            let open_depth = zone_view.is_some_and(|v| v.after_depth());
            let visibility = |encoder: &mut w::CommandEncoder, zone: &crate::landscape::visibility::Frame<'_>| {
                let interval = |kind| timer.and_then(|t|t.pass(kind))
                    .or_else(||self.capture(target).map(|c|c.writes(kind)));
                zone.encode(encoder,depth_view,timestamps.clone(),
                    if open_depth { None } else { interval(GpuPass::Terrain) },interval(GpuPass::Visibility));
            };
            if let Some(zone) = zone_view.filter(|_| !open_depth) { visibility(&mut encoder, zone); }
            let passes = if open_depth { 2 } else { sets.len().max(1) };
            for i in 0..passes {
                let last = i + 1 == passes;
                if i == 1 && open_depth { visibility(&mut encoder, zone_view.unwrap()); }
                let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                    label: Some("play"),
                    occlusion_query_set: sets.get(i),
                    timestamp_writes: timestamps.clone().filter(|_| (i == 0 && (zone_view.is_none() || open_depth)) || last).map(|mut t| {
                        if i != 0 || (zone_view.is_some() && !open_depth) { t.beginning_of_pass_write_index = None; }
                        if !last { t.end_of_pass_write_index = None; }
                        t
                    }),
                    color_attachments: &[Some(w::RenderPassColorAttachment {
                        view: color_view,
                        resolve_target: (last && msaa.enabled()).then_some(scene_color),
                        ops: w::Operations {
                            load: if open_depth && last { w::LoadOp::Load } else { w::LoadOp::Clear(w::Color::BLACK) },
                            store: if msaa.enabled() && (!open_depth || last) {
                                w::StoreOp::Discard
                            } else {
                                w::StoreOp::Store
                            },
                        },
                    })],
                    depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(w::Operations {
                            load: if i == 0 && (zone_view.is_none() || open_depth) { w::LoadOp::Clear(msaa.clear_depth) } else { w::LoadOp::Load },
                            store: if !last || store_scene_depth {
                                w::StoreOp::Store
                            } else {
                                w::StoreOp::Discard
                            },
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                let parts = if !reflected && self.device.features().contains(w::Features::TIMESTAMP_QUERY_INSIDE_PASSES) {
                    crate::timing::Sections(timer, self.capture(target))
                } else { Default::default() };
                prepass(&mut pass, i, &parts);
                if last {
                    scene(&mut pass, &parts);
                    break;
                }
            }
        }
        if let Some(queries) = queries {
            queries.resolve(&mut encoder);
        }
        if read_depth && let Some(many) = msaa.depth() {
            self.flat_depth.get_or_init(|| flat_depth::Pass::new(&self.device)).encode(&self.device, &mut encoder, many, &self.depth);
        } else if read_depth && needs_fallback {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("single-sample scene depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(msaa.clear_depth),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            depth_fallback(&mut pass);
        }
        let depth_view = &self.depth;
        if let Some(soft) = soft {
            soft.encode(self, &mut encoder, depth_view, scene_color);
        }
        if let Some(patches) = patches {
            patches.encode(self, &mut encoder, depth_view, scene_color);
        }
        if let Some(air) = air {
            air.encode(self, &mut encoder, depth_view, scene_color);
        }
        if let Some((pass, frame)) = media {
            pass.encode(self, &mut encoder, frame, depth_view, after_media);
        }
        if reflected {
            self.submit(encoder.finish());
            return;
        }
        if let Some((vp, settings, _, vfx)) = lens {
            lens_cache.as_mut().unwrap().encode(
                self,
                &mut encoder,
                vp,
                settings,
                vfx,
                depth_view,
                &post.scene,
            );
        }
        let ao = active_ao.map(|(settings, projection)| crate::post::AoInput {
            settings,
            projection,
            depth: depth_view,
            depth_id: self.depth_id,
        });
        let curve = outdoor.and_then(|e| e.curve.as_ref());
        post.run(&self.device, &self.queue, &mut encoder, &self.color, settings, curve, ao,
            self.edges != Edges::Off && !msaa.enabled());
        let mut hud=Some(hud);
        if !native {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("hud"),
                timestamp_writes: timer.and_then(|t| t.pass(GpuPass::Hud))
                    .or_else(|| self.capture(target).map(|c| c.writes(GpuPass::Hud))),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &self.color,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Load,
                        store: w::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: w::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            hud.take().unwrap()(&mut pass);
        }
        if let Some(target) = target {
            self.scale(&mut encoder, target, timer);
            if let Some(ui)=hud {self.compose(&mut encoder,target,timer,ui);}
            if let Some(t) = timer {
                t.resolve(&mut encoder);
            }
        } else if let Some(c) = self.capture(target) {
            c.resolve(&mut encoder);
        }
        self.submit(encoder.finish());
        if let Some(state) = live.as_mut() {
            let id = state.0.wrapping_add(1);
            state.0 = id;
            state.1.submitted(id);
        }
    }
    /// Draw into the same color and depth targets for live play and screenshots.
    pub fn paint(
        &self,
        target: Option<&w::Texture>,
        msaa: &Multisample,
        draw: impl FnOnce(&mut w::RenderPass),
    ) {
        self.paint_split(target, msaa, w::Color::BLACK, false, false, draw, |_|{});
    }
    pub(crate) fn paint_split(
        &self, target: Option<&w::Texture>, msaa: &Multisample,
        clear: w::Color, native:bool, smooth:bool, draw: impl FnOnce(&mut w::RenderPass),
        hud:impl FnOnce(&mut w::RenderPass),
    ) {
        let mut hud=Some(hud);
        let mut live = self
            .live
            .as_ref()
            .filter(|_| target.is_some())
            .map(|t| t.borrow_mut());
        let timer = live.as_ref().map(|state| &state.1);
        let mut filter = self.edge_pass.borrow_mut();
        let filter = (smooth && self.edges != Edges::Off && !msaa.enabled()).then(|| {
            edges::Pass::prepare(&mut filter, &self.device, self.extent());
            filter.as_ref().unwrap()
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("play"),
                timestamp_writes: timer.and_then(|t| t.writes(true))
                    .or_else(|| self.capture(target).map(|c| c.writes(GpuPass::Scene))),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: msaa.attachments.as_ref().map_or(filter.map_or(&self.color, |f| &f.scene), |a| &a.0),
                    resolve_target: msaa.enabled().then_some(&self.color),
                    ops: w::Operations {
                        load: w::LoadOp::Clear(clear),
                        store: if msaa.enabled() {
                            w::StoreOp::Discard
                        } else {
                            w::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: msaa.attachments.as_ref().map_or(&self.depth, |a| &a.1),
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(msaa.clear_depth),
                        store: w::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            draw(&mut pass);
            if !native && filter.is_none() {hud.take().unwrap()(&mut pass);}
        }
        if let Some(f) = filter {
            f.encode(&mut encoder, &self.color, &self.depth, if native {None} else {hud.take()});
        }
        if let Some(target) = target {
            self.scale(&mut encoder, target, timer);
            if let Some(ui)=hud {self.compose(&mut encoder,target,timer,ui);}
            if let Some(t) = timer {
                t.resolve(&mut encoder);
            }
        } else if let Some(c) = self.capture(target) {
            c.resolve(&mut encoder);
        }
        self.submit(encoder.finish());
        if let Some(state) = live.as_mut() {
            let id = state.0.wrapping_add(1);
            state.0 = id;
            state.1.submitted(id);
        }
    }

    pub fn readback(&self) -> Result<image::RgbaImage> {
        self.read(&self.offscreen)
    }
    /// A picture of `cut` or of `new_picture`, back from the card.
    pub fn read(&self, picture: &w::Texture) -> Result<image::RgbaImage> {
        read_rgba(&self.device, picture, |cmd| self.submit(cmd))
    }
    /// An empty picture of this size on the card. Pages show it (`page::Screen`).
    pub fn new_picture(&self, [width, height]: [u32; 2]) -> w::Texture {
        self.device.create_texture(&w::TextureDescriptor {
            label: Some("Picture"),
            size: w::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: COLOR,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST | w::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
    /// Copy the middle of what was drawn offscreen last into `picture`, as much as it holds. Nothing
    /// leaves the card.
    pub fn cut(&self, picture: &w::Texture) {
        let (from, to) = (self.extent(), picture.size());
        let width = from.width.min(to.width);
        let height = from.height.min(to.height);
        let mut source = self.offscreen.as_image_copy();
        source.origin.x = (from.width - width) / 2;
        source.origin.y = (from.height - height) / 2;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(source, picture.as_image_copy(), w::Extent3d { width, height, depth_or_array_layers: 1 });
        self.submit(encoder.finish());
    }
    /// The same without waiting for the card: `Later::wait` has the picture on another thread, once
    /// some more pictures were drawn here.
    pub fn read_later(&self) -> Later {
        copy_rgba(&self.device, &self.offscreen, |cmd| self.submit(cmd))
    }
}

/// A picture on its way back from the card.
pub struct Later {
    buffer: w::Buffer,
    size: w::Extent3d,
    stride: u32,
    ready: mpsc::Receiver<Result<(), w::BufferAsyncError>>,
}
impl Later {
    pub fn wait(self, limit: std::time::Duration) -> Result<image::RgbaImage> {
        self.ready.recv_timeout(limit)??;
        let row = (self.size.width * 4) as usize;
        let mut bytes = Vec::with_capacity(row * self.size.height as usize);
        for line in self.buffer.slice(..).get_mapped_range().chunks_exact(self.stride as usize) {
            bytes.extend_from_slice(&line[..row]);
        }
        self.buffer.unmap();
        image::RgbaImage::from_raw(self.size.width, self.size.height, bytes).context("incomplete frame readback")
    }
}

pub(crate) fn read_rgba(
    device: &w::Device,
    texture: &w::Texture,
    submit: impl FnOnce(w::CommandBuffer),
) -> Result<image::RgbaImage> {
    let later = copy_rgba(device, texture, submit);
    device.poll(w::Maintain::Wait);
    later.wait(std::time::Duration::ZERO)
}

fn copy_rgba(device: &w::Device, texture: &w::Texture, submit: impl FnOnce(w::CommandBuffer)) -> Later {
    let size = texture.size();
    let row = size.width * 4;
    let alignment = w::COPY_BYTES_PER_ROW_ALIGNMENT;
    let stride = row.div_ceil(alignment) * alignment;
    let buffer = device.create_buffer(&w::BufferDescriptor {
        label: Some("screenshot"),
        size: u64::from(stride * size.height),
        usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        size,
    );
    submit(encoder.finish());
    let (tx, ready) = mpsc::channel();
    buffer.slice(..).map_async(w::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    Later { buffer, size, stride, ready }
}

/// Render a fully loaded pose using the same pipelines as a windowed replay.
pub fn offscreen(
    capture: crate::scene::Capture,
    seconds: f64,
) -> Result<(image::RgbaImage, Visible)> {
    let (keys, counts, stream) = capture.start();
    let camera = Camera::sample(&keys, seconds);
    let mut r = Renderer::headless()?;
    let target = r.device.create_texture(&w::TextureDescriptor {
        label: None,
        size: SIZE,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut frames = vec![];
    while r.world.loaded < counts.instances {
        let (visible, _) = r.render(&target, camera, &stream, counts.instances, frames.len())?;
        frames.push(Frame {
            visible,
            loaded_instances: r.world.loaded,
            loading: true,
            route_s: seconds,
            wall_ms: 0.,
            cpu_submit_ms: 0.,
            acquire_ms: 0.,
            gpu_ms: None,
        });
        r.collect(&mut frames, true);
    }
    let visible = frames.pop().context("no instances loaded")?.visible;
    Ok((r.readback()?, visible))
}

#[cfg(test)]
#[test]
fn captured_surface_offscreen() -> Result<()> {
    use crate::scene::Capture;
    use std::fs;

    let dir = tempfile::tempdir()?;
    let path = dir.path();
    // Two instances in one cell and a third well outside the frustum.
    fs::write(
        path.join("scene.json"),
        r#"{
        "version":1,"extra":true,
        "meshes":[{"id":7,"vertices":"v","indices":"i","color":[1,1,1,1],"texture":"red.png"}],
        "instances":[
            {"mesh":7,"kind":"terrain","transform":[1,0,0,200,0,1,0,0,0,0,1,0]},
            {"mesh":7,"kind":"terrain","transform":[1,0,0,1,0,1,0,0,0,0,1,0]},
            {"mesh":7,"kind":"terrain","transform":[1,0,0,3,0,1,0,0,0,0,1,0]}],
        "camera":[
            {"t":2,"transform":[1,0,0,0,0,1,0,0,0,0,1,3],"fov_y":70,"near":0.1,"far":1000},
            {"t":4,"transform":[1,0,0,2,0,1,0,0,0,0,1,3],"fov_y":70,"near":0.1,"far":1000}]
    }"#,
    )?;
    let vertices: [f32; 24] = [
        -0.5, -0.5, 0., 0., 0., 1., 0., 0., 0.5, -0.5, 0., 0., 0., 1., 1., 0., 0., 0.5, 0., 0., 0.,
        1., 0.5, 1.,
    ];
    fs::write(
        path.join("v"),
        vertices
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>(),
    )?;
    fs::write(
        path.join("i"),
        [0, 1, 2]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    )?;
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])).save(path.join("red.png"))?;
    let (image, visible) = offscreen(Capture::open(path)?, 1.)?;
    assert_eq!((visible.draws, visible.instances), (1, 2));
    let [red, green, blue, _] = image.get_pixel(SIZE.width / 2, SIZE.height / 2).0;
    assert!(red > 150 && green == 0 && blue == 0);
    Ok(())
}

/// A game's preferred 3D target, independent of the compositor's swapchain.
/// Auto follows physical window pixels. Borderless mode never changes the OS mode.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Resolution(u8);
impl Resolution {
    const MODES: &[(u32, u32)] = &[
        (0, 0),
        (1008, 630),
        (1280, 720),
        (1280, 800),
        (1600, 900),
        (1680, 1050),
        (1920, 1080),
        (1920, 1200),
        (2560, 1440),
        (2560, 1600),
        (3440, 1440),
        (3840, 2160),
    ];
    pub fn from_id(id: u8) -> Self {
        if (id as usize) < Self::MODES.len() {
            Self(id)
        } else {
            Self::default()
        }
    }
    /// Use the virtual display's native size during an explicitly sized trace.
    /// Preserve the selected preset for regular play and unsized traces.
    pub fn for_trace(self) -> Self {
        if std::env::var_os("GW_TRACE_SIZE").is_some()
            && std::env::var_os("GW_FRAME_TRACE").is_some()
        {
            Self::default()
        } else {
            self
        }
    }
    pub fn id(self) -> u8 {
        self.0
    }
    pub fn cycle(self, forward: bool) -> Self {
        let n = Self::MODES.len() as u8;
        Self((self.0 + if forward { 1 } else { n - 1 }) % n)
    }
    pub fn size(self, automatic: PhysicalSize<u32>) -> PhysicalSize<u32> {
        match Self::MODES[self.0 as usize] {
            (0, 0) => automatic,
            (w, h) => PhysicalSize::new(w, h),
        }
    }
    pub fn label(self) -> String {
        match Self::MODES[self.0 as usize] {
            (0, 0) => "Auto".to_owned(),
            (w, h) => format!("{w} x {h}"),
        }
    }
    pub fn window_size(self, screen: PhysicalSize<u32>) -> PhysicalSize<u32> {
        let native = PhysicalSize::new(screen.width * 4 / 5, screen.height * 4 / 5);
        let size = self.size(native);
        let scale = (screen.width as f64 * 0.96 / size.width as f64)
            .min(screen.height as f64 * 0.9 / size.height as f64)
            .min(1.);
        PhysicalSize::new(
            (size.width as f64 * scale).round() as u32,
            (size.height as f64 * scale).round() as u32,
        )
    }
    pub fn apply_window(self, window: &Window) {
        if window.fullscreen().is_some() {
            return;
        }
        if window.is_maximized() {
            window.set_maximized(false)
        }
        let size = window
            .current_monitor()
            .map(|m| self.window_size(m.size()))
            .unwrap_or_else(|| self.size(PhysicalSize::new(SIZE.width, SIZE.height)));
        let _ = window.request_inner_size(size);
    }
}
/// Centre a stable design area in the physical window. World geometry can
/// extend beyond it. This transform belongs to the world and arcade board only.
pub fn design_scale(width: u32, height: u32) -> glam::Vec2 {
    let ratio = glam::vec2(
        width.max(1) as f32 / SIZE.width as f32,
        height.max(1) as f32 / SIZE.height as f32,
    );
    glam::Vec2::splat(ratio.min_element()) / ratio
}
/// Physical window position in the default full-window HUD's coordinates.
pub fn pointer(size: PhysicalSize<u32>, p: winit::dpi::PhysicalPosition<f64>) -> glam::Vec2 {
    pointer_scaled(size, p, 1.)
}

/// Pass the same interface_scale used to draw this window's Landscape or Canvas.
pub fn pointer_scaled(
    size: PhysicalSize<u32>,
    p: winit::dpi::PhysicalPosition<f64>,
    interface_scale: f32,
) -> glam::Vec2 {
    crate::widgets::Layout::new(size.width, size.height, interface_scale)
        .pixel(glam::vec2(p.x as f32, p.y as f32))
}

/// Inverse of design_scale for the fitted 1008 by 630 board and world picking.
pub fn design_pointer(size: PhysicalSize<u32>, p: winit::dpi::PhysicalPosition<f64>) -> glam::Vec2 {
    ContentRect::fitted(size.width,size.height).design(glam::vec2(p.x as f32,p.y as f32))
}
#[test]
fn wide_and_tall_windows_preserve_design_coordinates() {
    use winit::dpi::PhysicalPosition;
    for (w, h) in [(3440, 1440), (1280, 720), (1024, 1024), (1920, 1200)] {
        let size = PhysicalSize::new(w, h);
        let s = design_scale(w, h);
        assert!((s.x * w as f32 / 1008. - s.y * h as f32 / 630.).abs() < 0.001);
        let p = design_pointer(size, PhysicalPosition::new(w as f64 / 2., h as f64 / 2.));
        assert_eq!(p, glam::vec2(504., 315.));
    }
    let screen = PhysicalSize::new(1920, 1200);
    assert_eq!(
        Resolution::from_id(6).window_size(screen),
        PhysicalSize::new(1843, 1037)
    );
    assert_eq!(
        Resolution::default().window_size(screen),
        PhysicalSize::new(1536, 960)
    );
}
#[test]
fn resolution_roundtrip_and_auto() {
    let native = PhysicalSize::new(1536, 960);
    let auto = Resolution::default();
    assert_eq!(Resolution::from_id(255).size(native), native);
    assert_eq!(auto.cycle(false).cycle(true), auto);
    for id in 1..Resolution::MODES.len() as u8 {
        let mode = Resolution::from_id(id);
        assert_eq!(mode.id(), id);
        let s = mode.size(native);
        assert!(s.width <= SIZE.width * 4 && s.height <= SIZE.height * 4);
    }
}

pub mod splash;


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier { Full, Lightweight, Compact }
impl Tier {
    pub fn requested() -> Self {
        if compact_requested() { Self::Compact }
        else if std::env::var("GW_LIGHTWEIGHT").as_deref() == Ok("1") { Self::Lightweight }
        else { Self::Full }
    }
}
pub(crate) fn compact_requested() -> bool {
    std::env::var("GW_COMPACT").as_deref() == Ok("1")
}

#[test]
fn waiting_hud_draws_to_a_surface_without_the_scene() -> Result<()> {
    use image::GenericImageView;
    use crate::waiting;
    let mut r = Renderer::headless()?;
    r.resize_frame(800, 600);
    let p = waiting::Progress::new();
    p.title("Opening hall");
    p.step("Loading models");
    p.total(2);
    p.advance(1);
    // Submit on a worker and read back after handing the renderer back.
    let r = std::thread::spawn(move || -> Result<_> {
        waiting::draw(&r, &r.offscreen, &p.snapshot())?;
        Ok(r)
    }).join().unwrap()?;
    let image = r.readback()?;
    // The glass page's ground (waiting.rs, BACKGROUND).
    assert_eq!(image[(0, 0)].0, [11, 18, 22, 255]);
    assert!(image[(300, 300)][1] > 200);
    assert!(image[(500, 300)][1] < 100);
    assert!(image.view(200, 210, 400, 75).pixels().any(|(_, _, p)| p[1] > 150));
    Ok(())
}
