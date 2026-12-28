use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec3, Vec4};
use image::RgbaImage;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

#[derive(Deserialize)]
struct Scene {
    pub version: u32,
    pub meshes: Vec<Mesh>,
    pub instances: Vec<Instance>,
    pub camera: Vec<Key>,
}

#[derive(Deserialize)]
struct Mesh {
    pub id: u32,
    pub vertices: String,
    pub indices: String,
    pub color: [f32; 4],
    pub texture: String,
}

#[derive(Deserialize)]
struct Instance {
    pub mesh: u32,
    pub transform: [f32; 12],
    kind: String,
}

#[derive(Deserialize)]
pub struct Key {
    pub t: f64,
    pub transform: [f32; 12],
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

fn affine(m: &[f32; 12]) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(m[0], m[4], m[8], 0.),
        Vec4::new(m[1], m[5], m[9], 0.),
        Vec4::new(m[2], m[6], m[10], 0.),
        Vec4::new(m[3], m[7], m[11], 1.),
    )
}

#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub rotation: Quat,
    lens: Vec3,
}

impl Camera {
    fn new(k: &Key) -> Self {
        let (_, rotation, eye) = affine(&k.transform).to_scale_rotation_translation();
        Self {
            eye,
            rotation: rotation.normalize(),
            lens: Vec3::new(k.fov_y, k.near, k.far),
        }
    }

    pub fn sample(route: &[Key], elapsed: f64) -> Self {
        let t = route[0].t + elapsed;
        let i = route.partition_point(|k| k.t <= t);
        let a = &route[i.saturating_sub(1)];
        let start = Self::new(a);
        let Some(b) = route.get(i) else { return start };
        let end = Self::new(b);
        let f = ((t - a.t) / (b.t - a.t)) as f32;
        Self {
            eye: start.eye.lerp(end.eye, f),
            rotation: start.rotation.slerp(end.rotation, f),
            lens: start.lens.lerp(end.lens, f),
        }
    }

    pub fn view_projection(self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh(self.lens.x.to_radians(), aspect, self.lens.y, self.lens.z)
            * Mat4::from_rotation_translation(self.rotation, self.eye).inverse()
    }
}

#[derive(Clone, Copy)]
pub struct Bounds {
    pub(crate) min: Vec3,
    pub(crate) max: Vec3,
}

impl Bounds {
    pub(crate) fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    pub(crate) fn include(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    fn world(self, transforms: &[[f32; 12]]) -> Self {
        let mut out = Self::empty();
        let half = (self.max - self.min) * 0.5;
        for m in transforms {
            let model = affine(m);
            let center = model.transform_point3(self.min + half);
            let radius = model.x_axis.abs() * half.x
                + model.y_axis.abs() * half.y
                + model.z_axis.abs() * half.z;
            out.include(center - radius.truncate());
            out.include(center + radius.truncate());
        }
        out
    }

    pub(crate) fn distance_squared(self, eye: Vec3) -> f32 {
        eye.distance_squared(eye.clamp(self.min, self.max))
    }

    pub fn visible(self, planes: &[Vec4; 6]) -> bool {
        planes.iter().all(|plane| {
            let n = plane.truncate();
            let p = Vec3::select(n.cmpge(Vec3::ZERO), self.max, self.min);
            n.dot(p) + plane.w >= 0.
        })
    }
}

pub fn frustum(vp: Mat4) -> [Vec4; 6] {
    // WebGPU clips x and y to ±w, but z to [0, w].
    let [x, y, z, w] = vp.transpose().to_cols_array_2d().map(Vec4::from_array);
    [w + x, w - x, w + y, w - y, z, w - z]
}

const CELL: f32 = 32.;
const MAX_BATCH: usize = 4096;
const MAX_BUFFER: u64 = 128 << 20;
const MAX_SIDE: u32 = 8192;

pub struct Geometry {
    pub vertices: Vec<u8>,
    pub indices: Vec<u8>,
    pub color: [f32; 4],
    pub texture: String,
    pub pixels: Option<RgbaImage>,
}

pub struct Batch {
    pub mesh: u32,
    pub kind: String,
    pub transforms: Vec<[f32; 12]>,
    pub bounds: Bounds,
    pub geometry: Option<Geometry>,
}

fn sidecar(dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(Path::new(name).is_relative(), "absolute path {name}");
    let path = dir
        .join(name)
        .canonicalize()
        .with_context(|| name.to_owned())?;
    ensure!(
        path.starts_with(dir) && path.is_file(),
        "invalid sidecar {name}"
    );
    ensure!(
        path.metadata()?.len() <= MAX_BUFFER,
        "sidecar over 128 MiB: {name}"
    );
    Ok(path)
}

impl Mesh {
    fn load(self, dir: &Path, textures: &mut HashSet<String>) -> Result<(Bounds, Geometry)> {
        let vertices = fs::read(sidecar(dir, &self.vertices)?)?;
        let indices = fs::read(sidecar(dir, &self.indices)?)?;
        ensure!(
            !vertices.is_empty() && vertices.len() % 32 == 0,
            "expected 32-byte vertices"
        );
        ensure!(
            !indices.is_empty() && indices.len() % 12 == 0,
            "expected indexed triangles"
        );
        let mut bounds = Bounds::empty();
        for v in vertices.as_chunks::<32>().0 {
            let values: [f32; 8] = std::array::from_fn(|i| {
                f32::from_le_bytes(v[4 * i..4 * i + 4].try_into().unwrap())
            });
            ensure!(values.iter().all(|n| n.is_finite()), "non-finite vertex");
            bounds.include(Vec3::from_slice(&values));
        }
        for i in indices.as_chunks::<4>().0 {
            ensure!(
                (u32::from_le_bytes(*i) as usize) < vertices.len() / 32,
                "index outside mesh"
            );
        }
        let pixels = if !self.texture.is_empty() && textures.insert(self.texture.clone()) {
            let path = sidecar(dir, &self.texture)?;
            let mut reader = image::ImageReader::open(path)?;
            reader.set_format(image::ImageFormat::Png);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            limits.max_image_height = Some(MAX_SIDE);
            reader.limits(limits);
            Some(reader.decode()?.into_rgba8())
        } else {
            None
        };
        Ok((
            bounds,
            Geometry {
                vertices,
                indices,
                color: self.color,
                texture: self.texture,
                pixels,
            },
        ))
    }
}

#[derive(serde::Serialize)]
pub struct Counts {
    pub meshes: usize,
    pub instances: usize,
    pub kinds: BTreeMap<String, usize>,
    pub cells: usize,
}

type Cell = (i32, i32);
type Groups = BTreeMap<(u32, String), Vec<[f32; 12]>>;

struct Jobs {
    dir: PathBuf,
    meshes: HashMap<u32, Mesh>,
    cells: Vec<(Cell, Groups)>,
}

fn cell(eye: Vec3) -> Cell {
    ((eye.x / CELL).floor() as i32, (eye.z / CELL).floor() as i32)
}

impl Jobs {
    fn load(mut self, eye: &Mutex<Vec3>, tx: &mpsc::SyncSender<Result<Batch>>) -> Result<()> {
        let mut last = None;
        let mut textures = HashSet::new();
        let mut bounds = HashMap::new();
        while !self.cells.is_empty() {
            let pos = *eye.lock().unwrap();
            if last != Some(cell(pos)) {
                let distance = |&(x, z): &Cell| {
                    let dx = (x as f32 + 0.5) * CELL - pos.x;
                    let dz = (z as f32 + 0.5) * CELL - pos.z;
                    dx * dx + dz * dz
                };
                self.cells
                    .sort_by(|a, b| distance(&b.0).total_cmp(&distance(&a.0)));
                last = Some(cell(pos));
            }
            let (_, groups) = self.cells.pop().unwrap();
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_by_key(|((_, kind), _)| kind != "terrain");
            for ((mesh, kind), rows) in groups {
                for chunk in rows.chunks(MAX_BATCH) {
                    // FIFO delivery means all later batches can reuse the first upload.
                    let geometry = if let Some(spec) = self.meshes.remove(&mesh) {
                        let (local, data) = spec
                            .load(&self.dir, &mut textures)
                            .with_context(|| format!("mesh {mesh}"))?;
                        bounds.insert(mesh, local);
                        Some(data)
                    } else {
                        None
                    };
                    let batch = Batch {
                        mesh,
                        kind: kind.clone(),
                        transforms: chunk.to_vec(),
                        bounds: bounds[&mesh].world(chunk),
                        geometry,
                    };
                    if tx.send(Ok(batch)).is_err() {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}

pub struct Capture {
    route: Vec<Key>,
    counts: Counts,
    jobs: Jobs,
}

impl Capture {
    pub fn open(dir: &Path) -> Result<Self> {
        let dir = dir.canonicalize()?;
        let json = fs::read(sidecar(&dir, "scene.json")?)?;
        let scene: Scene = serde_json::from_slice(&json).context("scene.json")?;
        ensure!(
            scene.version == 1,
            "unsupported scene version {}",
            scene.version
        );
        ensure!(
            !scene.instances.is_empty() && !scene.camera.is_empty(),
            "empty scene or route"
        );
        for (i, k) in scene.camera.iter().enumerate() {
            ensure!(
                k.t.is_finite()
                    && (i == 0 || k.t > scene.camera[i - 1].t)
                    && k.near > 0.
                    && k.far > k.near
                    && k.far.is_finite()
                    && k.fov_y > 0.
                    && k.fov_y < 180.
                    && affine(&k.transform).is_finite()
                    && affine(&k.transform).determinant() > 0.,
                "invalid camera sample {i}"
            );
        }
        let mut meshes = HashMap::new();
        for m in scene.meshes {
            ensure!(m.color.iter().all(|v| v.is_finite()), "invalid color");
            ensure!(meshes.insert(m.id, m).is_none(), "duplicate mesh id");
        }
        let instances = scene.instances.len();
        let mut kinds = BTreeMap::new();
        let mut cells: BTreeMap<Cell, Groups> = BTreeMap::new();
        for i in scene.instances {
            ensure!(meshes.contains_key(&i.mesh), "unknown mesh {}", i.mesh);
            let model = affine(&i.transform);
            ensure!(model.is_finite(), "invalid instance transform");
            *kinds.entry(i.kind.clone()).or_default() += 1;
            cells
                .entry(cell(model.w_axis.truncate()))
                .or_default()
                .entry((i.mesh, i.kind))
                .or_default()
                .push(i.transform);
        }
        let counts = Counts {
            meshes: meshes.len(),
            instances,
            kinds,
            cells: cells.len(),
        };
        Ok(Self {
            route: scene.camera,
            counts,
            jobs: Jobs {
                dir,
                meshes,
                cells: cells.into_iter().collect(),
            },
        })
    }

    pub fn start(self) -> (Vec<Key>, Counts, Stream) {
        let eye = Arc::new(Mutex::new(Camera::new(&self.route[0]).eye));
        let position = eye.clone();
        let (tx, rx) = mpsc::sync_channel(2);
        let worker = thread::spawn(move || {
            if let Err(e) = self.jobs.load(&position, &tx) {
                let _ = tx.send(Err(e));
            }
        });
        (
            self.route,
            self.counts,
            Stream {
                eye,
                rx: Some(rx),
                worker: Some(worker),
            },
        )
    }
}

pub struct Stream {
    pub eye: Arc<Mutex<Vec3>>,
    rx: Option<mpsc::Receiver<Result<Batch>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Stream {
    pub fn next(&self) -> Result<Option<Batch>> {
        match self.rx.as_ref().unwrap().try_recv() {
            Ok(b) => b.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(_) => anyhow::bail!("loader ended before the last instance"),
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        drop(self.rx.take());
        let _ = self.worker.take().unwrap().join();
    }
}
