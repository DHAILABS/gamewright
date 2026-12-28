//! Decode local art off the event thread. Only the selected model stays in memory.
use super::*;
use anyhow::{Context as _, Result, ensure};
use glam::{Mat4, Vec3};
use gw_assets::{Asset, Node, Vertex};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
};

pub fn mesh(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("glb"))
}
fn geometry(node: gltf::Node, base: Mat4, blob: &[u8], out: &mut Vec<[Vertex; 3]>) -> Result<()> {
    let matrix = base * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| (b.index() == 0).then_some(blob));
            let base = prim.material().pbr_metallic_roughness().base_color_factor();
            let mut colors = reader.read_colors(0).map(|c| c.into_rgba_f32());
            let vertices: Vec<_> = reader
                .read_positions()
                .context("Missing positions")?
                .map(|pos| {
                    let mut color = colors.as_mut().and_then(|c| c.next()).unwrap_or([1.; 4]);
                    for i in 0..4 {
                        color[i] *= base[i];
                    }
                    Vertex {
                        position: matrix.transform_point3(Vec3::from_array(pos)),
                        normal: Vec3::Y,
                        color,
                        uv: [0.; 2],
                        uv1: [0.; 2],
                    }
                })
                .collect();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(v) => v.into_u32().collect(),
                None => (0..vertices.len() as u32).collect(),
            };
            ensure!(
                out.len() + indices.len() / 3 <= 1_000_000,
                "Too many triangles for preview"
            );
            for tri in indices.as_chunks::<3>().0 {
                let at = |i: usize| {
                    vertices
                        .get(tri[i] as usize)
                        .copied()
                        .context("Invalid index")
                };
                out.push([at(0)?, at(1)?, at(2)?]);
            }
        }
    }
    for child in node.children() {
        geometry(child, matrix, blob, out)?;
    }
    Ok(())
}
enum Source {
    Image(ColorImage),
    Mesh(Asset),
}
impl Source {
    fn load(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()?.len() <= 128 * 1024 * 1024,
            "File exceeds preview limit"
        );
        let bytes = std::fs::read(path)?;
        if !mesh(path) {
            let image = ::image::load_from_memory(&bytes)?;
            let image = if image.width().max(image.height()) > 1280 {
                image.thumbnail(1280, 1280)
            } else {
                image
            }
            .into_rgba8();
            return Ok(Self::Image(ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            )));
        }
        // Bind pose also works for skinned garments and animal meshes.
        let glb = gltf::Gltf::from_slice(&bytes)?;
        let blob = glb.blob.as_deref().context("Expected embedded GLB")?;
        let mut triangles = vec![];
        for node in glb
            .default_scene()
            .or_else(|| glb.scenes().next())
            .context("Missing scene")?
            .nodes()
        {
            geometry(node, Mat4::IDENTITY, blob, &mut triangles)?;
        }
        ensure!(!triangles.is_empty(), "No triangles");
        Ok(Self::Mesh(Asset {
            clips: vec![],
            materials: vec![],
            textures: vec![],
            roots: vec![Node {
                triangles,
                world: Mat4::IDENTITY,
                name: String::new(),
                meshwright: Default::default(),
                paints: vec![],
                children: vec![],
            }],
        }))
    }
    fn render(&self, side: usize, angle: Vec2) -> Result<ColorImage> {
        match self {
            Self::Image(img) if side > 160 => Ok(img.clone()),
            Self::Image(img) => {
                let scale = (side as f32 / img.width().max(img.height()) as f32).min(1.);
                let [w, h] = img
                    .size
                    .map(|v| (v as f32 * scale).round().max(1.) as usize);
                let mut small = ColorImage::new([w, h], Color32::TRANSPARENT);
                for y in 0..h {
                    for x in 0..w {
                        small[(x, y)] = img[(x * img.width() / w, y * img.height() / h)];
                    }
                }
                Ok(small)
            }
            Self::Mesh(asset) => {
                let pixels = gw_assets::thumbnail_at(asset, side as u32, angle.x, angle.y)
                    .context("Empty mesh")?;
                Ok(ColorImage::from_rgba_unmultiplied([side, side], &pixels))
            }
        }
    }
}
type Output = std::result::Result<TextureHandle, String>;
struct Worker {
    jobs: mpsc::SyncSender<(PathBuf, Vec2)>,
    results: mpsc::Receiver<(PathBuf, Output)>,
}
impl Worker {
    fn new(ctx: Context, detail: bool) -> Self {
        let (jobs, rx) = mpsc::sync_channel::<(PathBuf, Vec2)>(if detail { 1 } else { 16 });
        let (tx, results) = mpsc::channel();
        std::thread::spawn(move || {
            let mut loaded: Option<(PathBuf, Source)> = None;
            while let Ok((path, angle)) = rx.recv() {
                let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<TextureHandle> {
                        if loaded.as_ref().is_none_or(|(p, _)| p != &path) {
                            loaded = Some((path.clone(), Source::load(&path)?));
                        }
                        let pixels = loaded
                            .as_ref()
                            .unwrap()
                            .1
                            .render(if detail { 400 } else { 144 }, angle)?;
                        Ok(ctx.load_texture("local art", pixels, TextureOptions::LINEAR))
                    },
                ))
                .map_err(|_| "Invalid asset".to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
                if tx.send((path, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { jobs, results }
    }
}
pub struct Previews {
    grid: Worker,
    detail: Worker,
    textures: HashMap<PathBuf, Output>,
    queue: VecDeque<PathBuf>,
    pending: HashSet<PathBuf>,
    current: Option<(PathBuf, Output)>,
    requested: Option<(PathBuf, Vec2)>,
    angle: Vec2,
}
const START: Vec2 = vec2(-0.48, 0.18);
impl Previews {
    pub fn new(ctx: &Context) -> Self {
        Self {
            grid: Worker::new(ctx.clone(), false),
            detail: Worker::new(ctx.clone(), true),
            textures: HashMap::new(),
            queue: VecDeque::new(),
            pending: HashSet::new(),
            current: None,
            requested: None,
            angle: START,
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, path: &Path, r: Rect, large: bool) {
        let output = if large {
            while let Ok(result) = self.detail.results.try_recv() {
                self.current = Some(result);
            }
            if self.requested.as_ref().is_none_or(|(p, _)| p != path) {
                self.angle = START;
            }
            if mesh(path) {
                let drag = ui
                    .interact(r, ui.id().with("rotate"), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Grab);
                if drag.dragged() {
                    self.angle += drag.drag_delta() * 0.014;
                    self.angle.y = self.angle.y.clamp(-1.55, 1.55);
                }
                if drag.double_clicked() {
                    self.angle = START;
                }
            }
            let job = (path.to_owned(), self.angle);
            if self.requested.as_ref() != Some(&job) {
                if self.detail.jobs.try_send(job.clone()).is_ok() {
                    self.requested = Some(job);
                } else {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(16));
                }
            }
            self.current
                .as_ref()
                .filter(|(p, _)| p == path)
                .map(|(_, r)| r)
        } else {
            while let Ok((p, result)) = self.grid.results.try_recv() {
                self.pending.remove(&p);
                if self.queue.len() >= 160
                    && let Some(old) = self.queue.pop_front()
                {
                    self.textures.remove(&old);
                }
                self.queue.push_back(p.clone());
                self.textures.insert(p, result);
            }
            if !self.textures.contains_key(path)
                && !self.pending.contains(path)
                && self.grid.jobs.try_send((path.to_owned(), START)).is_ok()
            {
                self.pending.insert(path.to_owned());
            }
            self.textures.get(path)
        };
        let painter = ui.painter_at(r);
        match output {
            Some(Ok(tex)) => {
                let original = tex.size_vec2();
                let size = original * (r.width() / original.x).min(r.height() / original.y);
                painter.image(
                    tex.id(),
                    Rect::from_center_size(r.center(), size),
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    WHITE,
                );
            }
            Some(Err(msg)) => {
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    if large { msg.as_str() } else { "No preview" },
                    FontId::proportional(12.),
                    ERROR,
                );
            }
            None => {
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "Loading…",
                    FontId::proportional(12.),
                    MUTED,
                );
            }
        }
    }
}
