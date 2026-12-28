//! Draw the editor into a PNG without a window, for checks before a person
//! looks. The settings are environment variables, so they reach the editor
//! through any adapter, which starts it with its own environment:
//!
//! - `GW_DESIGN_PICTURE=OUT.png` turns the mode on.
//! - `GW_DESIGN_SHOW` names a collection by title or kind, or `Zone`,
//!   `Connections`, or `Place` or `Plan` for the first place's 3D view or
//!   plan. The default is the view the editor opens with.
//! - `GW_DESIGN_SELECT` selects a record by its key, or in a place a room or
//!   a connection by its id, or a model as `ID` or `ID:N`, its Nth placement,
//!   and the place view then looks at it.
//! - `GW_DESIGN_SELECT_MARK=PATH` selects a placed thing in a place by its
//!   tweak path (`PART/ID` or `ID`) and looks at it.
//! - `GW_DESIGN_SELECT_NOTE=ID` selects a note in a place by its id (`n-N`)
//!   and looks at it.
//! - `GW_DESIGN_CUT` cuts the place view at a height in metres.
//! - `GW_DESIGN_CEILINGS=off` hides the place's ceilings.
//! - `GW_DESIGN_MODELS=all` draws every model in the place, not only those of
//!   the rooms selected or near the eye.
//! - `GW_DESIGN_LIGHT=lit` lights the place view by the place's own lights,
//!   and `GW_DESIGN_SHADOWS=on` lets the nearest cast shadows.
//! - `GW_DESIGN_WALK=start` walks the place from its start marker (`spawn`,
//!   else the first `entry:`), and `GW_DESIGN_WALK=ROOM` walks from that
//!   room's marker.
//! - `GW_DESIGN_LANTERN=off` turns off the player's lantern when walking.
//! - `GW_DESIGN_FAST=off` draws the 3D view at the panel's own size, not at
//!   most 1280 wide.
//! - `GW_DESIGN_DETAIL=full` draws every model at full detail, with no lighter
//!   versions far away and nothing left out for being small.
//! - `GW_DESIGN_TIME=N` draws the place view N more times with its clips
//!   playing and reports how long a frame took.
//! - `GW_DESIGN_SIZE=WIDTHxHEIGHT` sets the size in points, 1340x820 by default.
//!
//! The editor runs its normal frames against the adapter until the project is
//! open and the view is still, then egui's wgpu renderer draws the last one.
//! Standard output belongs to the link, so reports go to standard error.
use super::*;
use anyhow::{Context as _, Result, bail};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Time allowed for the adapter to open the project.
const OPEN: Duration = Duration::from_secs(90);
/// Time allowed after it opens for pictures and lists to finish loading.
const SETTLE: Duration = Duration::from_secs(20);

pub(super) fn run(out: PathBuf) -> Result<()> {
    let size = match std::env::var("GW_DESIGN_SIZE") {
        Ok(s) => parse_size(&s)?,
        Err(_) => [1340, 820],
    };
    let show = std::env::var("GW_DESIGN_SHOW")
        .ok()
        .filter(|s| !s.is_empty());
    let select = std::env::var("GW_DESIGN_SELECT")
        .ok()
        .filter(|s| !s.is_empty());
    let time: usize = match std::env::var("GW_DESIGN_TIME") {
        Ok(n) => n
            .trim()
            .parse()
            .context("GW_DESIGN_TIME: give a number of frames")?,
        Err(_) => 0,
    };
    let mut gpu = Gpu::new()?;
    let ctx = Context::default();
    configure(&ctx);
    let mut editor = Editor::new(ctx.clone());
    let mut frame = eframe::Frame::_new_kittest();
    let start = Instant::now();
    let mut opened: Option<(Instant, u32)> = None;
    let mut quiet = 0;
    loop {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(size[0] as f32, size[1] as f32),
            )),
            time: Some(start.elapsed().as_secs_f64()),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| eframe::App::update(&mut editor, ctx, &mut frame));
        gpu.textures(&output.textures_delta.set);
        if opened.is_none() && (editor.problem || (editor.doc.is_some() && editor.busy.is_none())) {
            if let Some(mut doc) = editor.doc.take() {
                let shown = editor.show(&mut doc, show.as_deref(), select.as_deref());
                editor.doc = Some(doc);
                shown?;
            }
            opened = Some((Instant::now(), 0));
        }
        // A delayed repaint, such as a place view watching its file, is quiet.
        quiet = if ctx.requested_repaint_last_pass() {
            0
        } else {
            quiet + 1
        };
        let timed = |editor: &Editor| {
            editor
                .place
                .as_ref()
                .filter(|_| editor.placing)
                .is_none_or(|v| v.costs.len() >= time + 2 || v.failure().is_some())
        };
        let finished = match &mut opened {
            Some((_, frames)) if time > 0 => {
                *frames += 1;
                *frames >= 8 && timed(&editor)
            }
            Some((at, frames)) => {
                *frames += 1;
                *frames >= 8 && (quiet >= 3 || at.elapsed() > SETTLE)
            }
            None if start.elapsed() > OPEN => {
                bail!(
                    "The adapter did not open a project within {} s",
                    OPEN.as_secs()
                )
            }
            None => false,
        };
        if finished {
            let image = gpu.draw(&ctx, output, size)?;
            image
                .save(&out)
                .with_context(|| format!("Writing {}", out.display()))?;
            report(&out, &editor, size);
            if editor.problem {
                bail!("The editor shows a problem: {}", editor.notice);
            }
            if editor.placing
                && let Some(error) = editor.place.as_ref().and_then(|v| v.failure())
            {
                bail!("Cannot draw the place: {error}");
            }
            return Ok(());
        }
        gpu.free(&output.textures_delta.free);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn report(out: &Path, editor: &Editor, size: [u32; 2]) {
    let place = editor.place.as_ref().filter(|_| editor.placing);
    let view = match (place, &editor.collection, editor.zone) {
        (Some(v), ..) => match v.tab {
            place::Tab::View if v.walking() => {
                let (eye, yaw) = v.pose();
                format!(
                    "walking the place {} at x {:.2} y {:.2} z {:.2}, yaw {:.1} deg",
                    v.record,
                    eye.x,
                    eye.y,
                    eye.z,
                    yaw.to_degrees()
                )
            }
            place::Tab::View => format!("the place {} in 3D", v.record),
            place::Tab::Plan => format!("the plan of the place {}", v.record),
        },
        (None, Some(kind), _) => kind.clone(),
        (None, None, true) => "Zone".into(),
        (None, None, false) => "Connections".into(),
    };
    let selected = match place {
        Some(v) => v
            .note
            .clone()
            .or(v.selected.clone())
            .or(v.way.clone())
            .or(v.selected_mark_path())
            .or(v.model_name())
            .unwrap_or_default(),
        None => editor
            .doc
            .as_ref()
            .map(|d| d.selected.clone())
            .unwrap_or_default(),
    };
    eprintln!(
        "Wrote {} ({}x{}), showing {view}, selected {selected:?}. {}",
        out.display(),
        size[0],
        size[1],
        editor.notice
    );
    // The first two frames load and are left out.
    if let Some(v) = place
        && std::env::var_os("GW_DESIGN_TIME").is_some()
        && v.costs.len() > 2
    {
        let mut ms = v.costs[2..].to_vec();
        ms.sort_by(f32::total_cmp);
        let (drawn, total) = match &v.mask {
            Some(m) => (m.iter().filter(|&&b| b).count(), m.len()),
            None => (usize::MAX, 0),
        };
        let models = if total == 0 {
            "every model".to_owned()
        } else {
            format!("{drawn} of {total} models")
        };
        eprintln!(
            "Drew {} frames with {models}: median {:.1} ms, slowest {:.1} ms",
            ms.len(),
            ms[ms.len() / 2],
            ms[ms.len() - 1]
        );
    }
}

fn parse_size(s: &str) -> Result<[u32; 2]> {
    let parse = |v: &str| {
        v.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (200..=8192).contains(n))
    };
    match s.split_once(['x', 'X']) {
        Some((w, h)) if let (Some(w), Some(h)) = (parse(w), parse(h)) => Ok([w, h]),
        _ => bail!("GW_DESIGN_SIZE={s}: give WIDTHxHEIGHT in points, as 1340x820"),
    }
}

impl Editor {
    /// Open the named view and select a record, as a person would by clicking.
    fn show(&mut self, doc: &mut Document, show: Option<&str>, select: Option<&str>) -> Result<()> {
        if let Some(name) = show {
            let named = |a: &str| a.eq_ignore_ascii_case(name.trim());
            let found = catalog::collections(doc)
                .into_iter()
                .find(|(kind, c)| named(kind) || named(&c.title))
                .map(|(kind, _)| kind);
            if (named("place") || named("plan")) && !doc.project.places.is_empty() {
                self.show_place(doc, 0);
                if let Some(view) = &mut self.place {
                    view.tab = if named("plan") {
                        place::Tab::Plan
                    } else {
                        place::Tab::View
                    };
                }
            } else if let Some(kind) = found {
                self.switch(doc, Some(kind), false);
            } else if named("zone") && doc.project.zone {
                self.switch(doc, None, true);
            } else if named("connections") {
                self.switch(doc, None, false);
            } else {
                let mut names: Vec<String> = catalog::collections(doc)
                    .into_iter()
                    .map(|(_, c)| c.title)
                    .collect();
                if doc.project.zone {
                    names.push("Zone".into());
                }
                if !doc.project.places.is_empty() {
                    names.extend(["Place".into(), "Plan".into()]);
                }
                names.push("Connections".into());
                bail!(
                    "GW_DESIGN_SHOW={name} is not a view here. Views: {}",
                    names.join(", ")
                );
            }
        }
        // Resolve the plan before applying camera, selection and detail
        // overrides. The first 3D frame waits for its own GPU separately.
        if self.placing
            && let Some(view) = &mut self.place
        {
            view.wait_for_plan();
        }
        if let Some(key) = select
            && self.placing
            && let Some(view) = &mut self.place
        {
            if view.select(key) {
                view.look();
            } else if !view.select_connection(key) && !view.select_model_named(key) {
                bail!(
                    "GW_DESIGN_SELECT={key} is not a room, join, connection or model (ID or ID:N) in this place"
                );
            }
        } else if let Some(key) = select {
            if !doc.draft.parts.contains_key(key) {
                bail!("GW_DESIGN_SELECT={key} is not a record in this project");
            }
            doc.select(key, false);
            self.collection = catalog::current(doc);
            self.zone = self.collection.is_none() && doc.project.zone;
            self.map.focus(&doc.draft.parts[key]);
            self.reveal = true;
        }
        if let Ok(path) = std::env::var("GW_DESIGN_SELECT_MARK")
            && !path.trim().is_empty()
            && self.placing
            && let Some(view) = &mut self.place
        {
            let path = path.trim();
            if !view.select_mark_path(path) {
                bail!("GW_DESIGN_SELECT_MARK={path} is not a selectable mark in this place");
            }
        }
        if let Ok(id) = std::env::var("GW_DESIGN_SELECT_NOTE")
            && !id.trim().is_empty()
            && self.placing
            && let Some(view) = &mut self.place
        {
            let id = id.trim();
            if !view.select_note(id, true) {
                bail!("GW_DESIGN_SELECT_NOTE={id} is not a note in this place");
            }
        }
        if let Ok(cut) = std::env::var("GW_DESIGN_CUT")
            && self.placing
            && let Some(view) = &mut self.place
        {
            let cut = cut
                .trim()
                .parse()
                .context("GW_DESIGN_CUT: give a height in metres")?;
            view.cut = Some(cut);
        }
        if std::env::var("GW_DESIGN_CEILINGS").is_ok_and(|v| v.trim() == "off")
            && let Some(view) = &mut self.place
        {
            view.ceilings = false;
        }
        if std::env::var("GW_DESIGN_LIGHT").is_ok_and(|v| v.trim() == "lit")
            && let Some(view) = &mut self.place
        {
            view.lit = true;
        }
        if std::env::var("GW_DESIGN_SHADOWS").is_ok_and(|v| v.trim() == "on")
            && let Some(view) = &mut self.place
        {
            view.shadows = true;
        }
        if std::env::var("GW_DESIGN_MODELS").is_ok_and(|v| v.trim() == "all")
            && let Some(view) = &mut self.place
        {
            view.all_models = true;
        }
        if let Ok(walk) = std::env::var("GW_DESIGN_WALK")
            && !walk.trim().is_empty()
            && self.placing
            && let Some(view) = &mut self.place
        {
            let target = walk.trim();
            if target.eq_ignore_ascii_case("start") {
                view.walk_start()
                    .map_err(|e| anyhow::anyhow!("GW_DESIGN_WALK={target}: {e}"))?;
            } else {
                view.walk_room(target)
                    .map_err(|e| anyhow::anyhow!("GW_DESIGN_WALK={target}: {e}"))?;
            }
        }
        if std::env::var("GW_DESIGN_LANTERN").is_ok_and(|v| v.trim() == "off")
            && let Some(view) = &mut self.place
        {
            view.set_lantern(false);
        }
        if std::env::var("GW_DESIGN_FAST").is_ok_and(|v| v.trim() == "off")
            && let Some(view) = &mut self.place
        {
            view.fast = false;
        }
        if std::env::var("GW_DESIGN_DETAIL").is_ok_and(|v| v.trim() == "full")
            && let Some(view) = &mut self.place
        {
            view.full_detail = true;
        }
        Ok(())
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
}

impl Gpu {
    fn new() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .context("No graphics adapter to draw the picture with")?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))?;
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, None, 1, false);
        Ok(Self {
            device,
            queue,
            renderer,
        })
    }
    fn textures(&mut self, set: &[(TextureId, epaint::ImageDelta)]) {
        for (id, delta) in set {
            self.renderer
                .update_texture(&self.device, &self.queue, *id, delta);
        }
    }
    fn free(&mut self, ids: &[TextureId]) {
        for id in ids {
            self.renderer.free_texture(id);
        }
    }
    fn draw(
        &mut self,
        ctx: &Context,
        output: FullOutput,
        size: [u32; 2],
    ) -> Result<image::RgbaImage> {
        let ppp = output.pixels_per_point;
        let [w, h] = size.map(|v| (v as f32 * ppp).round() as u32);
        let jobs = ctx.tessellate(output.shapes, ppp);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: ppp,
        };
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("design picture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("design picture readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut commands =
            self.renderer
                .update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("design picture"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &jobs, &screen);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        commands.push(encoder.finish());
        self.queue.submit(commands);
        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()??;
        let data = slice.get_mapped_range();
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let at = y * row as usize;
            pixels.extend_from_slice(&data[at..at + (w * 4) as usize]);
        }
        drop(data);
        buffer.unmap();
        image::RgbaImage::from_raw(w, h, pixels).context("Picture size")
    }
}
