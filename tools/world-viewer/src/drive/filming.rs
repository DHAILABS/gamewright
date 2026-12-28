//! A film of what the game shows, written while it plays. Each picture is scaled and turned into
//! video colours on the card, copied into one of a ring of buffers, and a thread of the film gives
//! it to ffmpeg from there. The game never waits: with no buffer free the picture is left out, and
//! the one before stands for it, so the film keeps its time.
use anyhow::{Context, Result, anyhow, ensure};
use gw_audio::{Ear, Recording};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use wgpu as w;

const BUFFERS: usize = 6;

/// What to film, as it comes over the wire.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    /// The film: a file that isn't there yet, or a named pipe.
    path: PathBuf,
    /// The sound beside it. Without it the film's path with the ending `.wav`.
    sound: Option<PathBuf>,
    width: u32,
    height: u32,
    fps: u32,
    /// ffmpeg, by name or full path.
    program: PathBuf,
    /// Its options for the film: encoder, rate and so on.
    options: Vec<String>,
}

/// The bytes of a picture in a buffer: the brightness, then the colours in half as many rows.
#[derive(Clone, Copy)]
struct Layout { width: u32, height: u32, stride: u32 }

impl Layout {
    fn new(width: u32, height: u32) -> Self {
        Self { width, height, stride: width.next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT) }
    }
    fn bytes(self) -> u64 { u64::from(self.stride) * u64::from(self.height / 2 * 3) }
}

enum Message {
    /// A picture on its place in the film, and where its buffer goes back to.
    Picture { place: u64, buffer: w::Buffer, back: Sender<w::Buffer> },
    /// The film has so many pictures.
    End(u64),
}

pub struct Film {
    layout: Layout,
    fps: u32,
    start: Option<Instant>,
    /// The next place without a picture.
    next: u64,
    ring: Option<Ring>,
    to_writer: Sender<Message>,
    writer: JoinHandle<Result<Written>>,
    program: Child,
    complaint: JoinHandle<String>,
    path: PathBuf,
    ear: Option<Ear>,
    sound: Option<(PathBuf, File)>,
    recording: Option<(PathBuf, Recording)>,
}

struct Written { pictures: u64, repeated: u64 }

/// The film's end: ffmpeg writes what is left, on a thread of its own.
pub type Ending = JoinHandle<Result<Value>>;

impl Film {
    pub fn begin(order: Order, ear: Option<Ear>) -> Result<Self> {
        let Order { path, sound, width, height, fps, program, options } = order;
        ensure!((16..=8192).contains(&width) && (16..=8192).contains(&height)
            && width.is_multiple_of(2) && height.is_multiple_of(2), "width and height must be even, 16..8192");
        ensure!(fps == 30 || fps == 60, "fps must be 30 or 60");
        ensure!(path.is_absolute(), "path must be absolute");
        // Only a pipe may be there already.
        if let Ok(there) = path.symlink_metadata() {
            #[cfg(unix)]
            let pipe = std::os::unix::fs::FileTypeExt::is_fifo(&there.file_type());
            #[cfg(not(unix))]
            let pipe = { let _ = there; false };
            ensure!(pipe, "{} is there already", path.display());
        }
        let sound = sound.unwrap_or_else(|| path.with_extension("wav"));
        ensure!(sound.is_absolute() && sound != path, "sound must be an absolute path of its own");
        let size = format!("{width}x{height}");
        let mut command = Command::new(&program);
        command.args(["-v", "error", "-f", "rawvideo", "-pixel_format", "nv12", "-video_size", &size,
                "-framerate", &fps.to_string(), "-color_range", "tv", "-colorspace", "bt709",
                "-color_primaries", "bt709", "-color_trc", "bt709", "-i", "pipe:0"])
            .args(&options).arg("-y").arg(&path)
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let sound = match &ear {
            Some(_) => Some((sound.clone(), OpenOptions::new().write(true).create_new(true).open(&sound)
                .with_context(|| format!("can't write {}", sound.display()))?)),
            None => None,
        };
        let mut program = command.spawn().map_err(|error| {
            if let Some((path, _)) = &sound { let _ = std::fs::remove_file(path); }
            anyhow!("can't start {}: {error}", program.display())
        })?;
        let input = program.stdin.take().context("no way into the program")?;
        let mut errors = program.stderr.take().context("no word from the program")?;
        let complaint = std::thread::spawn(move || {
            // Read all of it, so the program never waits, and keep the beginning.
            let (mut said, mut part) = (Vec::new(), [0; 4096]);
            while let Ok(n @ 1..) = errors.read(&mut part) {
                if said.len() < 4096 { said.extend_from_slice(&part[..n]); }
            }
            String::from_utf8_lossy(&said).trim().to_owned()
        });
        let layout = Layout::new(width, height);
        let (to_writer, pictures) = channel();
        let writer = std::thread::Builder::new().name("film".into())
            .spawn(move || write(input, layout, pictures))?;
        Ok(Self { layout, fps, start: None, next: 0, ring: None, to_writer, writer, program, complaint,
                  path, ear, sound, recording: None })
    }

    pub fn begun(&self) -> Value {
        json!({"path": self.path, "sound": self.sound.as_ref().map(|(path, _)| path)})
    }

    /// Whether ffmpeg has given up before the end.
    pub fn failed(&self) -> bool { self.writer.is_finished() }

    /// This picture is shown now. The first one is the start of the film and of its sound.
    pub fn shown(&mut self, device: &w::Device, queue: &w::Queue, picture: &w::Texture) {
        let now = Instant::now();
        let start = match self.start {
            Some(start) => start,
            None => {
                if let (Some(ear), Some((path, file))) = (&self.ear, self.sound.take()) {
                    match ear.record(file) {
                        Ok(recording) => self.recording = Some((path, recording)),
                        Err(error) => eprintln!("The film has no sound: {error}"),
                    }
                }
                *self.start.insert(now)
            }
        };
        let at = (now - start).as_secs_f64() * f64::from(self.fps);
        let next = self.next as f64;
        // A picture a little beside its place still takes it, or a small unrest in the game's pace
        // would show the same picture twice and lose the one after.
        if at < next - 0.4 { return; }
        let place = if at < next + 0.75 { self.next } else { at.round() as u64 };
        let linear = picture.format().is_srgb();
        if self.ring.as_ref().is_none_or(|ring| ring.device != *device || ring.linear != linear) {
            self.ring = Some(Ring::new(device, linear, self.layout));
        }
        if self.ring.as_ref().is_some_and(|ring| ring.copy(queue, picture, place, &self.to_writer)) {
            self.next = place + 1;
        }
    }

    /// Close the film. Waits a moment for the pictures that are still on the card, not for ffmpeg.
    pub fn end(mut self) -> Ending {
        drop(self.ring.take());
        let seconds = self.start.map_or(0., |start| start.elapsed().as_secs_f64());
        let pictures = self.next.max((seconds * f64::from(self.fps)).round() as u64);
        let _ = self.to_writer.send(Message::End(pictures));
        std::thread::spawn(move || {
            let length = Duration::from_secs_f64(pictures as f64 / f64::from(self.fps));
            let sound = self.recording.map(|(path, recording)| recording.finish(length).map(|()| path));
            let written = self.writer.join().map_err(|_| anyhow!("the film's thread has failed"))?;
            let status = self.program.wait()?;
            let complaint = self.complaint.join().unwrap_or_default();
            ensure!(status.success(), "the encoder ended with {status}: {complaint}");
            let written = written?;
            ensure!(written.pictures > 0, "no picture was shown");
            let (sound, sound_error) = match sound {
                Some(Ok(path)) => (Some(path), None),
                Some(Err(error)) => (None, Some(error.to_string())),
                None => (None, None),
            };
            Ok(json!({"path": self.path, "sound": sound, "sound_error": sound_error,
                "seconds": length.as_secs_f64(), "pictures": written.pictures, "repeated": written.repeated}))
        })
    }
}

/// Give the pictures to the program, each on its place.
fn write(mut program: ChildStdin, layout: Layout, pictures: Receiver<Message>) -> Result<Written> {
    let mut put = |buffer: &w::Buffer| -> std::io::Result<()> {
        let bytes = buffer.slice(..).get_mapped_range();
        if layout.stride == layout.width { return program.write_all(&bytes); }
        bytes.chunks_exact(layout.stride as usize)
            .try_for_each(|row| program.write_all(&row[..layout.width as usize]))
    };
    let mut last: Option<(w::Buffer, Sender<w::Buffer>)> = None;
    let mut written = Written { pictures: 0, repeated: 0 };
    for message in pictures {
        let until = match &message { Message::Picture { place, .. } => *place, Message::End(all) => *all };
        if let Some((before, _)) = &last {
            while written.pictures < until {
                put(before)?;
                written.pictures += 1;
                written.repeated += 1;
            }
        }
        let Message::Picture { buffer, back, .. } = message else { break };
        put(&buffer)?;
        written.pictures += 1;
        if let Some((before, back)) = last.replace((buffer, back)) {
            before.unmap();
            let _ = back.send(before);
        }
    }
    Ok(written)
}

/// The buffers of one card, and what turns a picture into them.
struct Ring {
    device: w::Device,
    linear: bool,
    layout: Layout,
    sampler: w::Sampler,
    planes: [Plane; 2],
    free: Receiver<w::Buffer>,
    back: Sender<w::Buffer>,
}

struct Plane { pipeline: w::RenderPipeline, target: w::Texture, empty: w::Color }

impl Ring {
    fn new(device: &w::Device, linear: bool, layout: Layout) -> Self {
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Film"),
            source: w::ShaderSource::Wgsl(
                format!("const LINEAR: bool = {linear};\n{}", include_str!("filming.wgsl")).into()),
        });
        let plane = |entry: &str, format, width, height, empty: [f64; 2]| Plane {
            pipeline: device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some("Film"),
                layout: None,
                vertex: w::VertexState {
                    module: &module, entry_point: Some("vs"),
                    compilation_options: Default::default(), buffers: &[],
                },
                fragment: Some(w::FragmentState {
                    module: &module, entry_point: Some(entry), compilation_options: Default::default(),
                    targets: &[Some(w::ColorTargetState { format, blend: None, write_mask: w::ColorWrites::ALL })],
                }),
                primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
                multiview: None, cache: None,
            }),
            target: device.create_texture(&w::TextureDescriptor {
                label: Some("Film"),
                size: w::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: w::TextureDimension::D2, format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
                view_formats: &[],
            }),
            empty: w::Color { r: empty[0] / 255., g: empty[1] / 255., b: 0., a: 0. },
        };
        let (back, free) = channel();
        for _ in 0..BUFFERS {
            let _ = back.send(device.create_buffer(&w::BufferDescriptor {
                label: Some("Film"), size: layout.bytes(),
                usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST, mapped_at_creation: false,
            }));
        }
        Self {
            linear, layout, free, back,
            sampler: device.create_sampler(&w::SamplerDescriptor {
                mag_filter: w::FilterMode::Linear, min_filter: w::FilterMode::Linear, ..Default::default()
            }),
            planes: [
                plane("luma", w::TextureFormat::R8Unorm, layout.width, layout.height, [16., 0.]),
                plane("chroma", w::TextureFormat::Rg8Unorm, layout.width / 2, layout.height / 2, [128., 128.]),
            ],
            device: device.clone(),
        }
    }

    /// Send the picture on its way. False when no buffer is free.
    fn copy(&self, queue: &w::Queue, picture: &w::Texture, place: u64, to: &Sender<Message>) -> bool {
        // What is ready goes to the film's thread now, without waiting for the rest.
        self.device.poll(w::Maintain::Poll);
        let Ok(buffer) = self.free.try_recv() else { return false };
        let view = picture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut offset = 0;
        for plane in &self.planes {
            let size = plane.target.size();
            let scene = self.device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Film"),
                layout: &plane.pipeline.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry { binding: 0, resource: w::BindingResource::TextureView(&view) },
                    w::BindGroupEntry { binding: 1, resource: w::BindingResource::Sampler(&self.sampler) },
                ],
            });
            let target = plane.target.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Film"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &target, resolve_target: None,
                    ops: w::Operations { load: w::LoadOp::Clear(plane.empty), store: w::StoreOp::Store },
                })],
                ..Default::default()
            });
            // A window of another shape keeps its shape, with black beside it.
            let (across, down) = (size.width as f32, size.height as f32);
            let shape = picture.width() as f32 / picture.height() as f32;
            let (wide, high) = (across.min(down * shape), down.min(across / shape));
            pass.set_viewport((across - wide) / 2., (down - high) / 2., wide, high, 0., 1.);
            pass.set_pipeline(&plane.pipeline);
            pass.set_bind_group(0, &scene, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            encoder.copy_texture_to_buffer(
                plane.target.as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: w::TexelCopyBufferLayout {
                        offset, bytes_per_row: Some(self.layout.stride), rows_per_image: None,
                    },
                },
                size,
            );
            offset += u64::from(self.layout.stride) * u64::from(size.height);
        }
        queue.submit([encoder.finish()]);
        let (to, back, copied) = (to.clone(), self.back.clone(), buffer.clone());
        buffer.slice(..).map_async(w::MapMode::Read, move |result| {
            if result.is_ok() { let _ = to.send(Message::Picture { place, buffer: copied, back }); }
        });
        true
    }
}

impl Drop for Ring {
    // The pictures on their way arrive before the film's end is told.
    fn drop(&mut self) { self.device.poll(w::Maintain::Wait); }
}
