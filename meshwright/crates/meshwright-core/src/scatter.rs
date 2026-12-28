//! Slice 23: scattering copies over a surface (`mw.scatter`).
//!
//! Copies of one or more shapes go over a part's surface, the ground in a region, or along a
//! path. Points are evenly spaced (Poisson disc darts, each copy keeping its own footprint clear),
//! filtered by facing, slope, height, masks (a part's covers or stains, a picture seen from
//! above), clusters and parts to avoid. Each copy is turned toward the surface by `align`,
//! turned, leaned and scaled by seed, and sunk so its base touches the surface everywhere.
//!
//! Copies of one kind at one size share one source id, so slice 19's instancing exports them as
//! one glTF mesh on many nodes; `merge=True` joins every copy into one part instead. Sizes come in
//! four steps from `scale=(lo, hi)`, so copies can share meshes.
//!
//! A registry keyed by source id (and by scatter name for scatters that placed nothing) lets the
//! checks and the report (`scatter_checks.rs`) find the copies again at build time without a field
//! on `Part`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::cover::{eval_soft_covers_mask_at, CoverOp};
use crate::curves::CurvePath;
use crate::fit::ray_triangle_hit;
use crate::image::ImageData;
use crate::instancing::next_part_source_id;
use crate::math::{point_triangle_dist_sq, triangle_triangle_dist_sq, Aabb, DetRng, Mat3, Vec3};
use crate::scene::{validate_name, Group, Part, SceneNode};
use crate::stain::{eval_stains_exclusion, StainOp};

const UP: Vec3 = Vec3 { x: 0.0, y: 1.0, z: 0.0 };
/// Size steps a `scale=(lo, hi)` range is cut into (copies of one step share a mesh).
pub const SCALE_STEPS: usize = 4;
/// Most a copy may be sunk, as a share of its height (below `sunk_too_deep`'s third).
pub const MAX_SINK_SHARE: f64 = 0.3;
/// Points tried at most per scatter.
const MAX_TRIES: usize = 400_000;
const BATCH: usize = 4096;

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

/// Which way surfaces must face for a copy to stand on them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Facing {
    Dir(Vec3),
    /// Normals within `within` degrees of horizontal.
    Sides,
}

/// Where copies go on the ground (`y = 0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Region {
    Rect { center: Vec3, width: f64, depth: f64 },
    Disc { center: Vec3, radius: f64 },
}

impl Region {
    fn area(&self) -> f64 {
        match *self {
            Region::Rect { width, depth, .. } => width * depth,
            Region::Disc { radius, .. } => std::f64::consts::PI * radius * radius,
        }
    }
    fn bounds(&self) -> Aabb {
        match *self {
            Region::Rect { center, width, depth } => Aabb {
                min: Vec3::new(center.x - width * 0.5, 0.0, center.z - depth * 0.5),
                max: Vec3::new(center.x + width * 0.5, 0.0, center.z + depth * 0.5),
            },
            Region::Disc { center, radius } => Aabb {
                min: Vec3::new(center.x - radius, 0.0, center.z - radius),
                max: Vec3::new(center.x + radius, 0.0, center.z + radius),
            },
        }
    }
}

/// What a mask reads.
#[derive(Debug, Clone)]
pub enum MaskSource {
    /// The target's soft covers (moss, lichen, snow, dust patches).
    Cover,
    /// The target's ground stains.
    Stain,
    /// A picture laid over the scatter's area as the `top` view shows it (white keeps).
    Picture(Arc<ImageData>),
    /// Slice 23b: a terrain's splat layer, by name or by the rule that paints it (`"stream"`).
    Layer(String),
}

#[derive(Debug, Clone)]
pub struct ScatterMask {
    pub source: MaskSource,
    pub invert: bool,
}

impl ScatterMask {
    pub fn label(&self) -> String {
        let base = match &self.source {
            MaskSource::Cover => "cover".to_string(),
            MaskSource::Stain => "stain".to_string(),
            MaskSource::Picture(img) => format!("picture {:?}", img.name),
            MaskSource::Layer(name) => name.clone(),
        };
        if self.invert {
            format!("not {base}")
        } else {
            base
        }
    }
}

/// The surface copies stand on.
#[derive(Debug, Clone)]
pub enum ScatterOn {
    /// A part's or group's surface.
    Surface(SceneNode),
    /// The ground plane in a region.
    Ground(Region),
    /// Along one or more paths (laid end to end, each copy on one of them); `over` (optional) is
    /// the surface the copies rest on.
    Path(Vec<CurvePath>, Option<SceneNode>),
}

/// Everything `mw.scatter(...)` takes.
#[derive(Debug, Clone)]
pub struct ScatterSpec {
    pub kinds: Vec<SceneNode>,
    pub weights: Vec<f64>,
    pub on: ScatterOn,
    pub density: Option<f64>,
    pub count: Option<usize>,
    pub spacing: f64,
    pub facing: Option<Facing>,
    pub within: f64,
    pub height: Option<(f64, f64)>,
    pub slope: Option<(f64, f64)>,
    pub masks: Vec<ScatterMask>,
    pub avoid: Vec<SceneNode>,
    pub scale: (f64, f64),
    pub align: f64,
    pub turn: f64,
    pub tilt: f64,
    pub sink: f64,
    pub clusters: Option<(usize, f64)>,
    pub merge: bool,
    pub name: Option<String>,
    pub seed: i64,
    /// Slice 23c: heap copies on the surface and on each other (scatter_pile.rs).
    pub pile: bool,
}

/// Default share of a copy's height sunk below where its base touches.
pub const DEFAULT_SINK: f64 = 0.02;

impl ScatterSpec {
    /// A spec with the defaults of `mw.scatter(...)`: fill the surface, any facing, upright to
    /// the surface (`align=1`), any turn, no lean, one size.
    pub fn new(kinds: Vec<SceneNode>, on: ScatterOn) -> Self {
        let n = kinds.len();
        Self {
            kinds,
            weights: vec![1.0; n],
            on,
            density: None,
            count: None,
            spacing: 0.0,
            facing: None,
            within: 45.0,
            height: None,
            slope: None,
            masks: Vec::new(),
            avoid: Vec::new(),
            scale: (1.0, 1.0),
            align: 1.0,
            turn: 180.0,
            tilt: 0.0,
            sink: DEFAULT_SINK,
            clusters: None,
            merge: false,
            name: None,
            seed: 0,
            pile: false,
        }
    }
}

/// What `mw.scatter(...)` returns.
#[derive(Debug, Clone)]
pub enum ScatterResult {
    Group(Group),
    Part(Part),
}

// ---------------------------------------------------------------------------------------------
// Registry (found again by the checks and the report)
// ---------------------------------------------------------------------------------------------

/// Points tried and why they were not used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rejections {
    pub facing: usize,
    pub height: usize,
    pub mask: usize,
    pub cluster: usize,
    pub avoid: usize,
    pub crowded: usize,
    pub off_path: usize,
    /// Would have gone deeper below the ground than `sunk_too_deep` allows.
    pub ground: usize,
    /// Slice 23c: ground covered by another part of the same terrain (a cliff).
    pub covered: usize,
    /// Slice 23c: the copy's foot hung past the surface's edge.
    pub edge: usize,
}

/// Findings measured when the copies were placed (used for merged scatters, whose copies cannot
/// be told apart at build time).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlacedFindings {
    pub floating: Vec<(String, f64)>,
    pub overlapping: Vec<(String, String, f64)>,
}

/// One `mw.scatter(...)` call.
#[derive(Debug, Clone)]
pub struct ScatterRecord {
    pub name: String,
    /// What the copies stand on, for messages ("log", "ground", "path").
    pub on: String,
    /// Part names of the surface copies must touch (empty with `ground` or a bare path).
    pub target_names: Vec<String>,
    /// Copies stand on the ground plane.
    pub ground: bool,
    pub kinds: Vec<String>,
    pub wanted: Option<usize>,
    pub placed: usize,
    pub per_kind: Vec<usize>,
    pub tried: usize,
    pub rejected: Rejections,
    pub usable_area: f64,
    pub path_length: Option<f64>,
    pub density: Option<f64>,
    pub spacing: f64,
    pub facing: Option<String>,
    pub within: f64,
    pub align: f64,
    pub tilt: f64,
    pub masks: Vec<String>,
    pub clusters: Option<(usize, f64)>,
    pub merged: bool,
    pub merged_part: Option<String>,
    pub merged_triangles: usize,
    pub placed_findings: PlacedFindings,
    /// Slice 23c: copies were piled (they rest on the surface or on each other).
    pub pile: bool,
}

/// What the registry knows about one part of one copy (shared by every copy of that part).
#[derive(Debug, Clone)]
pub struct CopyPartInfo {
    pub record: Arc<ScatterRecord>,
    pub kind: usize,
    pub step: usize,
    /// The copy's base (bottom centre) in this part's local frame.
    pub local_base: Vec3,
    /// The copy's up in this part's local frame.
    pub local_up: Vec3,
    /// The copy's height along its up.
    pub height: f64,
}

#[derive(Default)]
struct Registry {
    by_source: HashMap<u64, Arc<CopyPartInfo>>,
    empty_by_name: HashMap<String, Arc<ScatterRecord>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REG: OnceLock<Mutex<Registry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Registry::default()))
}

/// The copy info for a part's source id, if a scatter made it.
pub fn lookup_copy(source_id: u64) -> Option<Arc<CopyPartInfo>> {
    if source_id == 0 {
        return None;
    }
    let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    if reg.by_source.is_empty() {
        return None;
    }
    reg.by_source.get(&source_id).cloned()
}

/// The record of a scatter that placed nothing, by its (group) name.
pub fn lookup_empty(name: &str) -> Option<Arc<ScatterRecord>> {
    let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    reg.empty_by_name.get(name).cloned()
}

/// True when any scatter ran in this process (lets checks skip work otherwise).
pub fn any_scatter() -> bool {
    let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    !reg.by_source.is_empty() || !reg.empty_by_name.is_empty()
}

fn register(entries: Vec<(u64, CopyPartInfo)>) {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    for (id, info) in entries {
        reg.by_source.insert(id, Arc::new(info));
    }
}

fn register_empty(record: Arc<ScatterRecord>) {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    reg.empty_by_name.insert(record.name.clone(), record);
}

// ---------------------------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------------------------

/// A triangle soup with a uniform grid for nearby-triangle queries.
pub struct TriGrid {
    pub tris: Vec<[Vec3; 3]>,
    pub bounds: Aabb,
    origin: Vec3,
    cell: f64,
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl TriGrid {
    pub fn new(tris: Vec<[Vec3; 3]>) -> Self {
        let mut pts = Vec::with_capacity(tris.len() * 3);
        let mut edge_sum = 0.0;
        for t in &tris {
            pts.extend_from_slice(t);
            edge_sum += t[1].sub(t[0]).length() + t[2].sub(t[1]).length() + t[0].sub(t[2]).length();
        }
        let bounds = if pts.is_empty() {
            Aabb { min: Vec3::ZERO, max: Vec3::ZERO }
        } else {
            Aabb::from_points(&pts)
        };
        let (w, h, d) = bounds.size();
        let ext = w.max(h).max(d).max(1e-3);
        let mean_edge = if tris.is_empty() { ext } else { edge_sum / (3.0 * tris.len() as f64) };
        let cell = (mean_edge * 2.0).clamp(ext / 200.0, ext).max(1e-4);
        let mut grid = Self {
            tris,
            bounds,
            origin: bounds.min,
            cell,
            cells: HashMap::new(),
        };
        for (i, t) in grid.tris.iter().enumerate() {
            let bb = Aabb::from_points(t);
            let (a, b) = (grid.key(bb.min), grid.key(bb.max));
            for x in a.0..=b.0 {
                for y in a.1..=b.1 {
                    for z in a.2..=b.2 {
                        grid.cells.entry((x, y, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        grid
    }

    fn key(&self, p: Vec3) -> (i32, i32, i32) {
        let f = |v: f64, o: f64| (((v - o) / self.cell).floor()).clamp(-1.0e6, 1.0e6) as i32;
        (f(p.x, self.origin.x), f(p.y, self.origin.y), f(p.z, self.origin.z))
    }

    /// Indices of triangles whose cells meet `bb` (sorted, no repeats).
    pub fn query(&self, bb: Aabb) -> Vec<u32> {
        let mut out = Vec::new();
        if self.tris.is_empty() {
            return out;
        }
        let pad = 1e-9;
        if bb.max.x < self.bounds.min.x - pad
            || bb.min.x > self.bounds.max.x + pad
            || bb.max.y < self.bounds.min.y - pad
            || bb.min.y > self.bounds.max.y + pad
            || bb.max.z < self.bounds.min.z - pad
            || bb.min.z > self.bounds.max.z + pad
        {
            return out;
        }
        let (a, b) = (self.key(bb.min), self.key(bb.max));
        let span = (b.0 - a.0 + 1) as i64 * (b.1 - a.1 + 1) as i64 * (b.2 - a.2 + 1) as i64;
        if span > 200_000 {
            out = (0..self.tris.len() as u32).collect();
            return out;
        }
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                for z in a.2..=b.2 {
                    if let Some(v) = self.cells.get(&(x, y, z)) {
                        out.extend_from_slice(v);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Distance along `dir` (unit) from `orig` to the first triangle within `max_t`.
    pub fn ray(&self, orig: Vec3, dir: Vec3, max_t: f64) -> Option<f64> {
        let end = orig.add(dir.scale(max_t));
        let bb = Aabb::from_points(&[orig, end]);
        let mut best: Option<f64> = None;
        for i in self.query(bb) {
            if let Some((t, _, _)) = ray_triangle_hit(orig, dir, self.tris[i as usize], 0.0) {
                if t <= max_t && best.map_or(true, |b| t < b) {
                    best = Some(t);
                }
            }
        }
        best
    }

    /// Distance from `p` to the nearest triangle, if one lies within `r`.
    pub fn nearest_within(&self, p: Vec3, r: f64) -> Option<f64> {
        let bb = Aabb {
            min: p.sub(Vec3::new(r, r, r)),
            max: p.add(Vec3::new(r, r, r)),
        };
        let mut best = r * r;
        let mut found = false;
        for i in self.query(bb) {
            let t = self.tris[i as usize];
            let d = point_triangle_dist_sq(p, t[0], t[1], t[2]);
            if d <= best {
                best = d;
                found = true;
            }
        }
        if found {
            Some(best.sqrt())
        } else {
            None
        }
    }

    /// True when `p` is inside the (closed) soup: an odd number of crossings straight up.
    pub fn contains(&self, p: Vec3) -> bool {
        let b = self.bounds;
        if p.x < b.min.x || p.x > b.max.x || p.y < b.min.y || p.y > b.max.y || p.z < b.min.z || p.z > b.max.z {
            return false;
        }
        // A slightly slanted ray, so it does not run along edges of axis-aligned boxes.
        let dir = Vec3::new(0.0123, 1.0, 0.0071).normalize();
        let len = (b.max.y - p.y) + (b.max.x - b.min.x) + (b.max.z - b.min.z) + 1.0;
        let end = p.add(dir.scale(len));
        let mut hits: Vec<f64> = Vec::new();
        for i in self.query(Aabb::from_points(&[p, end])) {
            if let Some((t, _, _)) = ray_triangle_hit(p, dir, self.tris[i as usize], 1e-9) {
                hits.push(t);
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
        hits.len() % 2 == 1
    }

    /// True when some triangle lies within `tol` of `tri`.
    pub fn touches(&self, tri: [Vec3; 3], tol: f64) -> bool {
        let bb = Aabb::from_points(&tri);
        let bb = Aabb {
            min: bb.min.sub(Vec3::new(tol, tol, tol)),
            max: bb.max.add(Vec3::new(tol, tol, tol)),
        };
        let tol2 = tol * tol;
        self.query(bb)
            .into_iter()
            .any(|i| triangle_triangle_dist_sq(tri, self.tris[i as usize]) <= tol2)
    }
}

/// World triangles of a node, each with whether its part is smooth-shaded.
fn node_triangles(node: &SceneNode) -> Vec<(crate::scene::Triangle, bool)> {
    let mut out = Vec::new();
    fn visit(node: &SceneNode, out: &mut Vec<(crate::scene::Triangle, bool)>) {
        match node {
            SceneNode::Part(p) => {
                let label = p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string());
                let pm = p.build_mesh(label.clone(), label);
                let smooth = pm.is_smooth;
                out.extend(pm.triangles.into_iter().map(|t| (t, smooth)));
            }
            SceneNode::Group(g) => {
                for c in &g.children {
                    visit(c, out);
                }
            }
            _ => {}
        }
    }
    visit(node, &mut out);
    out
}

fn node_part_names(node: &SceneNode, out: &mut Vec<String>) {
    match node {
        SceneNode::Part(p) => out.push(p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string())),
        SceneNode::Group(g) => {
            for c in &g.children {
                node_part_names(c, out);
            }
        }
        _ => {}
    }
}

fn node_covers(node: &SceneNode, covers: &mut Vec<CoverOp>, stains: &mut Vec<StainOp>) {
    match node {
        SceneNode::Part(p) => {
            covers.extend(p.soft_covers.iter().cloned());
            stains.extend(p.stains.iter().cloned());
            if let Some(cs) = p.baked_meta.as_ref().and_then(|m| m.cover_sets.as_ref()) {
                for set in &cs.sets {
                    covers.extend(set.covers.iter().cloned());
                    stains.extend(set.stains.iter().cloned());
                }
            }
        }
        SceneNode::Group(g) => {
            for c in &g.children {
                node_covers(c, covers, stains);
            }
        }
        _ => {}
    }
}

/// Label of a node for names and messages.
pub fn node_label(node: &SceneNode) -> String {
    match node {
        SceneNode::Part(p) => p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string()),
        SceneNode::Group(g) => g.name.clone(),
        SceneNode::Socket(s) => s.name.clone(),
        SceneNode::Skeleton(_) => "skeleton".to_string(),
        SceneNode::Collider(c) => c.name.clone().unwrap_or_else(|| "collider".to_string()),
    }
}

/// Rotation taking +Y onto `up` by the shortest turn.
pub(crate) fn rotation_up_to(up: Vec3) -> Mat3 {
    let u = up.normalize();
    let c = UP.dot(u).clamp(-1.0, 1.0);
    if c > 1.0 - 1e-12 {
        return Mat3::IDENTITY;
    }
    if c < -1.0 + 1e-12 {
        return Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 180.0);
    }
    let axis = UP.cross(u).normalize();
    Mat3::from_axis_angle_deg(axis, c.acos().to_degrees())
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn picture_weight(img: &ImageData, area: Aabb, p: Vec3) -> f64 {
    let (w, _, d) = area.size();
    if img.width == 0 || img.height == 0 {
        return 0.0;
    }
    let u = if w > 1e-9 { ((p.x - area.min.x) / w).clamp(0.0, 1.0) } else { 0.5 };
    let v = if d > 1e-9 { ((p.z - area.min.z) / d).clamp(0.0, 1.0) } else { 0.5 };
    let px = ((u * img.width as f64) as u32).min(img.width - 1);
    let py = ((v * img.height as f64) as u32).min(img.height - 1);
    let i = ((py * img.width + px) * 4) as usize;
    if i + 3 >= img.rgba.len() {
        return 0.0;
    }
    let lum = (0.2126 * img.rgba[i] as f64 + 0.7152 * img.rgba[i + 1] as f64 + 0.0722 * img.rgba[i + 2] as f64) / 255.0;
    lum * (img.rgba[i + 3] as f64 / 255.0)
}

// ---------------------------------------------------------------------------------------------
// Kinds and their size steps
// ---------------------------------------------------------------------------------------------

struct Variant {
    kind: usize,
    step: usize,
    node: SceneNode,
    base: Vec3,
    height: f64,
    /// Half the larger of the copy's width and depth (its footprint for spacing).
    r_space: f64,
    /// Half extents (x, z) of the copy's lowest band, where it meets the surface.
    contact: (f64, f64),
    /// Half extents (x, z) of the whole copy.
    half: (f64, f64),
    /// Half extents of the copy's box in its own frame (its centre is `height / 2` above `base`).
    half3: Vec3,
    /// Half the diagonal of that box.
    r_diag: f64,
    /// Height of the shortest part that reaches the copy's base (limits how deep it may go
    /// below the ground: `sunk_too_deep` judges each part).
    foot_height: f64,
    /// Slice 23c: the copy's lowest corners, relative to `base` (for seating).
    low: Vec<Vec3>,
    /// Slice 23c: the copy's triangles relative to `base` (for piling).
    local: Vec<[Vec3; 3]>,
}

fn validate_kind(node: &SceneNode, label: &str) -> Result<(), String> {
    match node {
        SceneNode::Part(_) => Ok(()),
        SceneNode::Group(g) => {
            for c in &g.children {
                match c {
                    SceneNode::Skeleton(_) | SceneNode::Collider(_) => {
                        return Err(format!(
                            "scatter: kind {label:?} holds a skeleton or collider; scatter plain parts and groups"
                        ))
                    }
                    other => validate_kind(other, label)?,
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "scatter: kind {label:?} must be a Part or Group, not a socket, skeleton or collider"
        )),
    }
}

fn fresh_ids(node: &mut SceneNode) {
    match node {
        SceneNode::Part(p) => {
            p.game.source_id = next_part_source_id();
            p.from_copy_op = true;
        }
        SceneNode::Group(g) => {
            for c in &mut g.children {
                fresh_ids(c);
            }
        }
        _ => {}
    }
}

fn scale_steps(scale: (f64, f64)) -> Vec<f64> {
    let (lo, hi) = scale;
    if (hi - lo).abs() <= 1e-9 * hi.max(1.0) {
        return vec![lo];
    }
    (0..SCALE_STEPS)
        .map(|k| lo + (hi - lo) * k as f64 / (SCALE_STEPS - 1) as f64)
        .collect()
}

fn build_variant(kind_idx: usize, step: usize, node: &SceneNode, s: f64) -> Result<Variant, String> {
    let b0 = node.bounds();
    let pivot = Vec3::new((b0.min.x + b0.max.x) * 0.5, b0.min.y, (b0.min.z + b0.max.z) * 0.5);
    let f = Vec3::new(s, s, s);
    let mut scaled = if (s - 1.0).abs() <= 1e-12 {
        node.clone()
    } else {
        match node {
            SceneNode::Part(p) => SceneNode::Part(crate::part_scale::scale_part(p, f, Some(pivot))?),
            SceneNode::Group(g) => SceneNode::Group(crate::part_scale::scale_group(g, f, Some(pivot))?),
            _ => node.clone(),
        }
    };
    fresh_ids(&mut scaled);
    let tris = node_triangles(&scaled);
    if tris.is_empty() {
        return Err(format!("scatter: kind {:?} has no triangles", node_label(node)));
    }
    let bb = scaled.bounds();
    let base = Vec3::new((bb.min.x + bb.max.x) * 0.5, bb.min.y, (bb.min.z + bb.max.z) * 0.5);
    let (w, h, d) = bb.size();
    let band = bb.min.y + 0.15 * h.max(1e-6);
    let (mut hx, mut hz) = (0.0_f64, 0.0_f64);
    for (t, _) in &tris {
        for v in &t.v {
            if v.y <= band {
                hx = hx.max((v.x - base.x).abs());
                hz = hz.max((v.z - base.z).abs());
            }
        }
    }
    let mut foot_height = h;
    fn foot(node: &SceneNode, band: f64, out: &mut f64) {
        match node {
            SceneNode::Part(p) => {
                let b = p.bounds();
                if b.min.y <= band {
                    *out = out.min(b.max.y - b.min.y);
                }
            }
            SceneNode::Group(g) => g.children.iter().for_each(|c| foot(c, band, out)),
            _ => {}
        }
    }
    foot(&scaled, band, &mut foot_height);
    let all: Vec<[Vec3; 3]> = tris.iter().map(|(t, _)| t.v).collect();
    let low = crate::scatter_place::low_corners(&all, base, h).into_iter().map(|v| v.sub(base)).collect();
    let local = all.iter().map(|t| t.map(|v| v.sub(base))).collect();
    Ok(Variant {
        kind: kind_idx,
        step,
        node: scaled,
        base,
        height: h.max(1e-6),
        r_space: 0.5 * w.max(d),
        contact: (hx.max(1e-4), hz.max(1e-4)),
        half: (0.5 * w, 0.5 * d),
        half3: Vec3::new(0.5 * w, 0.5 * h, 0.5 * d),
        r_diag: 0.5 * (w * w + h * h + d * d).sqrt(),
        foot_height: foot_height.max(1e-6),
        low,
        local,
    })
}

// ---------------------------------------------------------------------------------------------
// Copies: placement, names, registry entries
// ---------------------------------------------------------------------------------------------

fn rename_copy(node: &SceneNode, scatter: &str, kind_label: &str, idx: usize, top: bool) -> SceneNode {
    match node {
        SceneNode::Part(p) => {
            let mut q = p.clone();
            let own = p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string());
            q.name = Some(if top {
                format!("{scatter}_{kind_label}_{idx}")
            } else {
                format!("{scatter}_{own}_{idx}")
            });
            SceneNode::Part(q)
        }
        SceneNode::Group(g) => {
            let mut q = g.clone();
            q.name = if top {
                format!("{scatter}_{kind_label}_{idx}")
            } else {
                format!("{scatter}_{}_{idx}", g.name)
            };
            q.children = g
                .children
                .iter()
                .map(|c| rename_copy(c, scatter, kind_label, idx, false))
                .collect();
            SceneNode::Group(q)
        }
        SceneNode::Socket(s) => {
            let mut q = s.clone();
            q.name = format!("{scatter}_{}_{idx}", s.name);
            SceneNode::Socket(q)
        }
        other => other.clone(),
    }
}

fn registry_entries(v: &Variant, record: &Arc<ScatterRecord>, out: &mut Vec<(u64, CopyPartInfo)>) {
    fn visit(node: &SceneNode, v: &Variant, record: &Arc<ScatterRecord>, out: &mut Vec<(u64, CopyPartInfo)>) {
        match node {
            SceneNode::Part(p) => {
                let inv = p.transform.inverse();
                out.push((
                    p.game.source_id,
                    CopyPartInfo {
                        record: record.clone(),
                        kind: v.kind,
                        step: v.step,
                        local_base: inv.transform_point(v.base),
                        local_up: inv.rot.mul_vec(UP),
                        height: v.height,
                    },
                ));
            }
            SceneNode::Group(g) => {
                for c in &g.children {
                    visit(c, v, record, out);
                }
            }
            _ => {}
        }
    }
    visit(&v.node, v, record, out);
}

/// The surface a copy rests on, for sinking it and for the checks.
enum Contact<'a> {
    Grid(&'a TriGrid),
    Ground,
    None,
}

impl Contact<'_> {
    /// Gap between `q` and the surface below it along `-up` (positive: `q` is above it).
    fn gap(&self, q: Vec3, up: Vec3, reach: f64) -> Option<f64> {
        match self {
            Contact::Grid(g) => {
                let o = q.add(up.scale(reach));
                g.ray(o, up.scale(-1.0), reach * 2.0 + 1e-6).map(|t| t - reach)
            }
            Contact::Ground => {
                if up.y < 1e-6 {
                    return None;
                }
                Some(q.y / up.y)
            }
            Contact::None => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Placement {
    p: Vec3,
    rot: Mat3,
    up: Vec3,
    variant: usize,
    sink: f64,
}

impl Placement {
    /// Centre of the copy's box once placed and sunk.
    fn box_centre(&self, v: &Variant) -> Vec3 {
        self.p.sub(self.up.scale(self.sink)).add(self.up.scale(v.height * 0.5))
    }
}

/// Separating-axis test of two oriented boxes (centre, rotation, half extents).
fn boxes_overlap(ca: Vec3, ra: Mat3, ea: Vec3, cb: Vec3, rb: Mat3, eb: Vec3) -> bool {
    let unit = [Vec3::new(1.0, 0.0, 0.0), UP, Vec3::new(0.0, 0.0, 1.0)];
    let a = [ra.mul_vec(unit[0]), ra.mul_vec(unit[1]), ra.mul_vec(unit[2])];
    let b = [rb.mul_vec(unit[0]), rb.mul_vec(unit[1]), rb.mul_vec(unit[2])];
    let ea = [ea.x, ea.y, ea.z];
    let eb = [eb.x, eb.y, eb.z];
    let mut r = [[0.0_f64; 3]; 3];
    let mut ar = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = a[i].dot(b[j]);
            ar[i][j] = r[i][j].abs() + 1e-9;
        }
    }
    let tv = cb.sub(ca);
    let t = [tv.dot(a[0]), tv.dot(a[1]), tv.dot(a[2])];
    for i in 0..3 {
        if t[i].abs() > ea[i] + eb[0] * ar[i][0] + eb[1] * ar[i][1] + eb[2] * ar[i][2] {
            return false;
        }
    }
    for j in 0..3 {
        let tj = t[0] * r[0][j] + t[1] * r[1][j] + t[2] * r[2][j];
        if tj.abs() > ea[0] * ar[0][j] + ea[1] * ar[1][j] + ea[2] * ar[2][j] + eb[j] {
            return false;
        }
    }
    for i in 0..3 {
        let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
        for j in 0..3 {
            let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
            let ra_ = ea[i1] * ar[i2][j] + ea[i2] * ar[i1][j];
            let rb_ = eb[j1] * ar[i][j2] + eb[j2] * ar[i][j1];
            let tt = t[i2] * r[i1][j] - t[i1] * r[i2][j];
            if tt.abs() > ra_ + rb_ {
                return false;
            }
        }
    }
    true
}

/// Lowest height of a placed copy's box.
fn box_lowest(c: Vec3, rot: Mat3, e: Vec3) -> f64 {
    let mut lo = f64::INFINITY;
    for sx in [-1.0, 1.0] {
        for sy in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                lo = lo.min(c.add(rot.mul_vec(Vec3::new(sx * e.x, sy * e.y, sz * e.z))).y);
            }
        }
    }
    lo
}

/// Keep a copy from going deeper below the ground than `sunk_too_deep` allows: raise it (less
/// sink) if it can, else `None`.
fn ground_safe_sink(v: &Variant, p: Vec3, rot: Mat3, up: Vec3, sink: f64) -> Option<f64> {
    let limit = -0.28 * v.foot_height.min(v.height);
    let centre = |s: f64| p.sub(up.scale(s)).add(up.scale(v.height * 0.5));
    let lowest = box_lowest(centre(sink), rot, v.half3);
    if lowest >= limit {
        return Some(sink);
    }
    if up.y > 0.2 {
        let s2 = (sink - (limit - lowest) / up.y).max(0.0);
        if box_lowest(centre(s2), rot, v.half3) >= limit - 1e-9 {
            return Some(s2);
        }
    }
    // The base itself is below the ground: only copies reaching above it a little may stay.
    if box_lowest(centre(0.0), rot, v.half3) >= limit {
        return Some(0.0);
    }
    None
}

fn contact_samples(v: &Variant) -> Vec<Vec3> {
    let mut s = vec![Vec3::ZERO];
    for k in 0..8 {
        let a = k as f64 * std::f64::consts::PI / 4.0;
        s.push(Vec3::new(v.contact.0 * a.cos(), 0.0, v.contact.1 * a.sin()));
    }
    s
}

/// Sink needed so the copy's base meets the surface all round (plus `extra` of its height).
fn sink_for(v: &Variant, p: Vec3, rot: Mat3, up: Vec3, contact: &Contact<'_>, extra: f64) -> f64 {
    let reach = v.height * 0.5 + v.r_space + 0.01;
    let mut worst: f64 = 0.0;
    for s in contact_samples(v) {
        let q = p.add(rot.mul_vec(s));
        if let Some(g) = contact.gap(q, up, reach) {
            worst = worst.max(g);
        }
    }
    (worst + extra * v.height).min(MAX_SINK_SHARE * v.height)
}

// ---------------------------------------------------------------------------------------------
// Sampling the surface
// ---------------------------------------------------------------------------------------------

struct Sampler {
    tris: Vec<(crate::scene::Triangle, bool)>,
    cdf: Vec<f64>,
    total: f64,
}

impl Sampler {
    fn new(tris: Vec<(crate::scene::Triangle, bool)>) -> Self {
        let mut cdf = Vec::with_capacity(tris.len());
        let mut acc = 0.0;
        for (t, _) in &tris {
            acc += 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
            cdf.push(acc);
        }
        Self { tris, cdf, total: acc }
    }

    /// A uniform point on the surface: (point, shading normal).
    fn sample(&self, rng: &mut DetRng) -> (Vec3, Vec3) {
        let u = rng.next_f64() * self.total;
        let i = self.cdf.partition_point(|&c| c < u).min(self.tris.len() - 1);
        let (t, smooth) = &self.tris[i];
        let (r1, r2) = (rng.next_f64(), rng.next_f64());
        let s = r1.sqrt();
        let (b0, b1, b2) = (1.0 - s, s * (1.0 - r2), s * r2);
        let p = t.v[0].scale(b0).add(t.v[1].scale(b1)).add(t.v[2].scale(b2));
        let face = if t.normal.length() > 1e-9 {
            t.normal.normalize()
        } else {
            t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).normalize()
        };
        let n = if *smooth {
            let m = t.v_normals[0].scale(b0).add(t.v_normals[1].scale(b1)).add(t.v_normals[2].scale(b2));
            if m.length() > 1e-9 && m.dot(face) > 0.0 {
                m.normalize()
            } else {
                face
            }
        } else {
            face
        };
        (p, n)
    }
}

// ---------------------------------------------------------------------------------------------
// The scatter
// ---------------------------------------------------------------------------------------------

fn validate(spec: &ScatterSpec) -> Result<(), String> {
    if spec.kinds.is_empty() {
        return Err("scatter: give at least one Part or Group to scatter".to_string());
    }
    if spec.weights.len() != spec.kinds.len() {
        return Err(format!(
            "weights: got {} weights for {} kinds; give one weight per kind",
            spec.weights.len(),
            spec.kinds.len()
        ));
    }
    if spec.weights.iter().any(|w| !w.is_finite() || *w < 0.0) || spec.weights.iter().sum::<f64>() <= 0.0 {
        return Err("weights: every weight must be >= 0 and at least one > 0".to_string());
    }
    if let Some(d) = spec.density {
        if !d.is_finite() || d <= 0.0 {
            return Err(format!("density: invalid value {d}; must be > 0 (copies per square metre, per metre along a path)"));
        }
    }
    if spec.count == Some(0) {
        return Err("count: invalid value 0; must be >= 1".to_string());
    }
    if !spec.spacing.is_finite() {
        return Err("spacing: must be a finite number of metres".to_string());
    }
    if !(spec.within > 0.0 && spec.within <= 180.0) {
        return Err(format!("within: invalid value {}; must be in (0, 180] degrees", spec.within));
    }
    if let Some((lo, hi)) = spec.height {
        if !lo.is_finite() || !hi.is_finite() || lo > hi {
            return Err(format!("height: invalid range ({lo}, {hi}); give (lowest, highest) in metres"));
        }
    }
    if let Some((lo, hi)) = spec.slope {
        if !(0.0..=180.0).contains(&lo) || !(0.0..=180.0).contains(&hi) || lo > hi {
            return Err(format!(
                "slope: invalid range ({lo}, {hi}); give (least, most) degrees from flat, 0 to 180"
            ));
        }
    }
    let (lo, hi) = spec.scale;
    if !lo.is_finite() || !hi.is_finite() || lo < 0.01 || hi < lo || hi > 100.0 {
        return Err(format!("scale: invalid range ({lo}, {hi}); give (smallest, largest) factors, 0.01 to 100"));
    }
    if !(0.0..=1.0).contains(&spec.align) {
        return Err(format!("align: invalid value {}; must be 0 (upright) to 1 (along the surface normal)", spec.align));
    }
    if !(0.0..=180.0).contains(&spec.turn) {
        return Err(format!("turn: invalid value {}; must be 0 to 180 degrees", spec.turn));
    }
    if !(0.0..=90.0).contains(&spec.tilt) {
        return Err(format!("tilt: invalid value {}; must be 0 to 90 degrees", spec.tilt));
    }
    if !(0.0..=MAX_SINK_SHARE).contains(&spec.sink) {
        return Err(format!("sink: invalid value {}; must be 0 to {MAX_SINK_SHARE} (a share of each copy's height)", spec.sink));
    }
    if let Some((n, r)) = spec.clusters {
        if n == 0 || !r.is_finite() || r <= 0.0 {
            return Err(format!("clusters: invalid value ({n}, {r}); give (count >= 1, radius > 0 m)"));
        }
    }
    if let Some(ref n) = spec.name {
        validate_name("name", n)?;
    }
    for (i, k) in spec.kinds.iter().enumerate() {
        validate_kind(k, &node_label(k)).map_err(|e| format!("{e} (kind {i})"))?;
    }
    if spec.pile {
        if !matches!(spec.on, ScatterOn::Surface(_)) {
            return Err("pile: a pile heaps copies over= a part (a crate's fill, a cart bed, a mound); give over=".to_string());
        }
        if spec.merge {
            return Err("pile: give pile=True or merge=True, not both (merge the pile afterwards with mw.merge if you need one part)".to_string());
        }
    }
    if let ScatterOn::Path(paths, _) = &spec.on {
        if paths.is_empty() {
            return Err("along: give a Path or a list of Paths".to_string());
        }
        if spec.facing.is_some() || spec.slope.is_some() {
            return Err("scatter: facing= and slope= choose places on a surface; along= places copies on the path itself".to_string());
        }
        if spec.clusters.is_some() {
            return Err("scatter: clusters= works over a surface or region, not along= a path".to_string());
        }
    }
    Ok(())
}

fn facing_label(f: Option<Facing>) -> Option<String> {
    match f {
        None => None,
        Some(Facing::Sides) => Some("sides".to_string()),
        Some(Facing::Dir(v)) => Some(
            crate::math::Direction::name_from_unit_vec(v)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("{:?}", v.rounded4())),
        ),
    }
}

/// Place the copies. See the module docs.
/// The scatter's name: `name=`, else `<surface>_scatter`, `ground_scatter`, `<surface>_row` or
/// `path_row` (the binding derives the default seed from it).
pub fn scatter_name(spec: &ScatterSpec) -> String {
    if let Some(n) = &spec.name {
        return n.clone();
    }
    match &spec.on {
        ScatterOn::Surface(n) => format!("{}_scatter", node_label(n)),
        ScatterOn::Ground(_) => "ground_scatter".to_string(),
        ScatterOn::Path(_, Some(n)) => format!("{}_row", node_label(n)),
        ScatterOn::Path(_, None) => "path_row".to_string(),
    }
}

pub fn scatter(mut spec: ScatterSpec) -> Result<ScatterResult, String> {
    validate(&spec)?;
    // Slice 23c: parts of an item that look the same become one mesh per copy.
    if !spec.merge {
        spec.kinds = spec.kinds.iter().map(crate::scatter_items::join_item_parts).collect::<Result<_, _>>()?;
    }
    let mut rng = DetRng::new(spec.seed);

    // The surface and what it is called.
    let (on_label, target_names, ground, surface_node): (String, Vec<String>, bool, Option<&SceneNode>) = match &spec.on {
        ScatterOn::Surface(n) => {
            let mut names = Vec::new();
            node_part_names(n, &mut names);
            (node_label(n), names, false, Some(n))
        }
        ScatterOn::Ground(_) => ("ground".to_string(), Vec::new(), true, None),
        ScatterOn::Path(_, over) => match over {
            Some(n) => {
                let mut names = Vec::new();
                node_part_names(n, &mut names);
                (node_label(n), names, false, Some(n))
            }
            None => ("path".to_string(), Vec::new(), false, None),
        },
    };
    let name = scatter_name(&spec);
    validate_name("name", &name)?;

    let surface_tris = surface_node.map(node_triangles).unwrap_or_default();
    if surface_node.is_some() && surface_tris.is_empty() {
        return Err(format!("over: {on_label:?} has no surface to scatter on"));
    }
    let grid = if surface_tris.is_empty() {
        None
    } else {
        Some(TriGrid::new(surface_tris.iter().map(|(t, _)| t.v).collect()))
    };
    let (mut covers, mut stains) = (Vec::new(), Vec::new());
    if let Some(n) = surface_node {
        node_covers(n, &mut covers, &mut stains);
    }
    for m in &spec.masks {
        match m.source {
            MaskSource::Cover if surface_node.is_none() => {
                return Err("mask: 'cover' reads the covers of over=; give over= a part with a cover".to_string())
            }
            MaskSource::Cover if covers.is_empty() => {
                return Err(format!(
                    "mask: 'cover' needs a soft cover on {on_label:?} (cover(..., soft>0) or kind='moss'/'lichen'/'snow'/'dust'); it has none"
                ))
            }
            MaskSource::Stain if stains.is_empty() => {
                return Err(format!("mask: 'stain' needs a stain on {on_label:?} (part.stain(...)); it has none"))
            }
            _ => {}
        }
    }
    // Slice 23b: splat layer masks, one grid per mask (None for other mask kinds).
    let layer_grids: Vec<Option<crate::layer_masks::LayerMask>> = spec
        .masks
        .iter()
        .map(|m| match &m.source {
            MaskSource::Layer(name) => crate::layer_masks::layer_mask(surface_node, name).map(Some),
            _ => Ok(None),
        })
        .collect::<Result<_, String>>()?;
    // Slice 23c: each part to avoid on its own (scatter_place.rs).
    let avoid_grid = crate::scatter_place::AvoidSet::new(&spec.avoid);
    // Slice 23c: ground lying under another part of its own terrain is not ground to stand on.
    let covered = match &spec.on {
        ScatterOn::Surface(_) => crate::scatter_place::Covered::of(surface_node),
        _ => None,
    };

    // Kinds at each size step.
    let kind_labels: Vec<String> = spec.kinds.iter().map(node_label).collect();
    let steps = scale_steps(spec.scale);
    let mut variants: Vec<Variant> = Vec::new();
    for (ki, k) in spec.kinds.iter().enumerate() {
        for (si, &s) in steps.iter().enumerate() {
            variants.push(build_variant(ki, si, k, s)?);
        }
    }
    // Slice 23c: unequal weights follow what is placed, not what is tried (scatter_place.rs).
    let mut picker = crate::scatter_place::KindPicker::new(&spec.weights);
    let n_steps = steps.len();
    let pick_variant = |picker: &mut crate::scatter_place::KindPicker, rng: &mut DetRng| -> usize {
        let ki = picker.pick(rng);
        let si = rng.next_usize(n_steps);
        ki * n_steps + si
    };
    let r_max = variants.iter().map(|v| v.r_space).fold(0.0, f64::max);
    let r_min = variants.iter().map(|v| v.r_space).fold(f64::INFINITY, f64::min);
    let rd_max = variants.iter().map(|v| v.r_diag).fold(0.0, f64::max);
    let spacing = spec.spacing;

    let contact = match (&grid, ground) {
        (Some(g), _) => Contact::Grid(g),
        (None, true) => Contact::Ground,
        _ => Contact::None,
    };

    // Static filters for a point and its normal: Err(reason) or Ok(weight to keep).
    let picture_area = match &spec.on {
        ScatterOn::Surface(_) => grid.as_ref().map(|g| g.bounds).unwrap_or(Aabb { min: Vec3::ZERO, max: Vec3::ZERO }),
        ScatterOn::Ground(r) => r.bounds(),
        ScatterOn::Path(paths, _) => {
            let pts: Vec<Vec3> = paths.iter().flat_map(|p| p.sample(crate::curves::DetailLevel::Medium)).collect();
            if pts.is_empty() {
                Aabb { min: Vec3::ZERO, max: Vec3::ZERO }
            } else {
                Aabb::from_points(&pts)
            }
        }
    };
    let up_cos_within = spec.within.to_radians().cos();
    let side_sin_within = spec.within.to_radians().sin();
    let filter = |p: Vec3, n: Vec3, rej: &mut Rejections, rng: &mut DetRng| -> bool {
        if let Some(f) = spec.facing {
            let ok = match f {
                Facing::Dir(d) => n.dot(d) >= up_cos_within - 1e-12,
                Facing::Sides => n.y.abs() <= side_sin_within + 1e-12,
            };
            if !ok {
                rej.facing += 1;
                return false;
            }
        }
        if let Some((lo, hi)) = spec.slope {
            let a = n.y.clamp(-1.0, 1.0).acos().to_degrees();
            if a < lo - 1e-9 || a > hi + 1e-9 {
                rej.facing += 1;
                return false;
            }
        }
        if let Some((lo, hi)) = spec.height {
            if p.y < lo || p.y > hi {
                rej.height += 1;
                return false;
            }
        }
        if covered.as_ref().is_some_and(|c| c.over(p)) {
            rej.covered += 1;
            return false;
        }
        if !spec.masks.is_empty() {
            let mut w = 1.0_f64;
            for (mi, m) in spec.masks.iter().enumerate() {
                let raw = match &m.source {
                    MaskSource::Cover => eval_soft_covers_mask_at(&covers, &stains, p, n, 0.0, 1.0, None, None) as f64,
                    MaskSource::Stain => eval_stains_exclusion(&stains, p, n, 0.0, None) as f64,
                    MaskSource::Picture(img) => picture_weight(img, picture_area, p),
                    MaskSource::Layer(_) => layer_grids[mi].as_ref().map_or(0.0, |g| g.weight(p)),
                };
                // Cover and stain fields are soft: read anything past half as inside.
                let soft = match m.source {
                    MaskSource::Picture(_) | MaskSource::Layer(_) => raw,
                    _ => smoothstep(0.25, 0.6, raw),
                };
                w *= if m.invert { 1.0 - soft } else { soft };
            }
            if rng.next_f64() >= w {
                rej.mask += 1;
                return false;
            }
        }
        true
    };

    let mut rejected = Rejections::default();
    let mut tried = 0usize;
    let mut accepted: Vec<Placement> = Vec::new();
    let usable_area: f64;
    let mut path_length = None;
    let mut wanted: Option<usize> = spec.count;

    match &spec.on {
        ScatterOn::Surface(_) | ScatterOn::Ground(_) => {
            // Slice 23c: with facing=, draw points only from triangles that can face that way (a
            // terrain's slab sides and bottom took most of the points, and cluster centres).
            let sampler = grid.as_ref().map(|_| {
                let eligible = |t: &crate::scene::Triangle| -> bool {
                    let Some(f) = spec.facing else { return true };
                    let slack = (spec.within + 10.0).min(180.0).to_radians();
                    let ok = |n: Vec3| -> bool {
                        if n.length() < 1e-9 {
                            return true;
                        }
                        let n = n.normalize();
                        match f {
                            Facing::Dir(d) => n.dot(d) >= slack.cos() - 1e-9,
                            Facing::Sides => n.y.abs() <= slack.sin().min(1.0) + 1e-9,
                        }
                    };
                    ok(t.normal) || t.v_normals.iter().any(|n| ok(*n))
                };
                let kept: Vec<(crate::scene::Triangle, bool)> =
                    surface_tris.iter().filter(|(t, _)| eligible(t)).cloned().collect();
                if kept.is_empty() {
                    Sampler::new(surface_tris.clone())
                } else {
                    Sampler::new(kept)
                }
            });
            let region = match &spec.on {
                ScatterOn::Ground(r) => Some(*r),
                _ => None,
            };
            let total_area = match (&sampler, region) {
                (Some(s), _) => s.total,
                (None, Some(r)) => r.area(),
                _ => 0.0,
            };
            if total_area <= 1e-12 {
                return Err(format!("scatter: {on_label:?} has no area to scatter on"));
            }
            let sample_point = |rng: &mut DetRng| -> (Vec3, Vec3) {
                if let Some(s) = &sampler {
                    return s.sample(rng);
                }
                match region {
                    Some(Region::Rect { center, width, depth }) => (
                        Vec3::new(center.x + (rng.next_f64() - 0.5) * width, 0.0, center.z + (rng.next_f64() - 0.5) * depth),
                        UP,
                    ),
                    Some(Region::Disc { center, radius }) => {
                        let rr = radius * rng.next_f64().sqrt();
                        let a = rng.next_f64() * std::f64::consts::TAU;
                        (Vec3::new(center.x + rr * a.cos(), 0.0, center.z + rr * a.sin()), UP)
                    }
                    None => (Vec3::ZERO, UP),
                }
            };

            // Clusters: centres spread over the usable surface, then copies only near them.
            let mut centres: Vec<Vec3> = Vec::new();
            if let Some((n, r)) = spec.clusters {
                let mut tries = 0;
                let mut scratch = Rejections::default();
                while centres.len() < n && tries < 20_000 {
                    tries += 1;
                    let (p, nrm) = sample_point(&mut rng);
                    if !filter(p, nrm, &mut scratch, &mut rng) {
                        continue;
                    }
                    // Slice 23c: a centre where no copy may stand (inside or beside a part to
                    // avoid) gives an empty cluster.
                    if avoid_grid.as_ref().is_some_and(|a| a.inside(p) || a.near(p, r_min.max(0.5 * r))) {
                        continue;
                    }
                    if centres.iter().all(|c| c.sub(p).length() >= 2.0 * r) {
                        centres.push(p);
                    }
                }
            }
            let cluster_keep = |p: Vec3, rng: &mut DetRng| -> bool {
                match spec.clusters {
                    None => true,
                    Some((_, r)) => {
                        let d = centres.iter().map(|c| c.sub(p).length()).fold(f64::INFINITY, f64::min);
                        if d >= r {
                            return false;
                        }
                        let t = d / r;
                        rng.next_f64() < 1.0 - t * t
                    }
                }
            };

            // How much of the surface copies may use (for density).
            let probe = 4000;
            let mut probe_rng = DetRng::new(spec.seed ^ 0x5ca7_7e12_3a5e_0001);
            let mut kept = 0usize;
            let mut scratch = Rejections::default();
            for _ in 0..probe {
                let (p, n) = sample_point(&mut probe_rng);
                if filter(p, n, &mut scratch, &mut probe_rng) && cluster_keep(p, &mut probe_rng) {
                    kept += 1;
                }
            }
            usable_area = total_area * kept as f64 / probe as f64;
            if wanted.is_none() {
                if let Some(d) = spec.density {
                    wanted = Some((d * usable_area).round() as usize);
                }
            }
            let target = wanted.unwrap_or(usize::MAX);

            // Slice 23c: a pile drops each copy onto the surface and the copies before it.
            if spec.pile {
                let g = grid.as_ref().ok_or_else(|| "pile: over= has no surface".to_string())?;
                let mut pile = crate::scatter_pile::Pile::default();
                let fill = wanted.is_none();
                let max_tries = match wanted {
                    Some(w) => (w.max(1) * 160).clamp(4_000, 60_000),
                    None => 30_000,
                };
                let mut quiet = 0usize;
                while accepted.len() < target && tried < max_tries && quiet < 24 {
                    let vi = pick_variant(&mut picker, &mut rng);
                    let v = &variants[vi];
                    let mut best: Option<(Placement, Vec<[Vec3; 3]>)> = None;
                    for _ in 0..crate::scatter_pile::PILE_TRIES {
                        tried += 1;
                        let (p, n) = sample_point(&mut rng);
                        if !filter(p, n, &mut rejected, &mut rng) {
                            continue;
                        }
                        if !cluster_keep(p, &mut rng) {
                            rejected.cluster += 1;
                            continue;
                        }
                        let up = {
                            let m = UP.scale(1.0 - spec.align).add(n.scale(spec.align));
                            if m.length() < 1e-6 { n } else { m.normalize() }
                        };
                        let rot = orientation(up, spec.turn, spec.tilt, &mut rng);
                        let up_c = rot.mul_vec(UP).normalize();
                        let turned = crate::scatter_pile::turned(&v.local, rot);
                        let Some(rest) = pile.drop(&turned, p.x, p.z, g) else {
                            rejected.crowded += 1;
                            continue;
                        };
                        if fill && !rest.on_surface {
                            rejected.crowded += 1;
                            continue;
                        }
                        let base = Vec3::new(p.x, rest.base_y, p.z);
                        if let Some(ag) = &avoid_grid {
                            if ag.blocks(base, up_c, v.height, v.r_space, spacing) {
                                rejected.avoid += 1;
                                continue;
                            }
                        }
                        if best.as_ref().map_or(true, |(b, _)| base.y < b.p.y) {
                            let world = turned.iter().map(|t| t.map(|q| q.add(base))).collect();
                            best = Some((Placement { p: base, rot, up: up_c, variant: vi, sink: 0.0 }, world));
                        }
                    }
                    match best {
                        Some((pl, world)) => {
                            pile.add(world);
                            accepted.push(pl);
                            picker.placed(v.kind);
                            quiet = 0;
                        }
                        None => {
                            picker.turned_down(v.kind);
                            quiet += 1;
                        }
                    }
                }
            }
            // Dart throwing with each copy's own footprint.
            let cell = (2.0 * r_max + spacing.max(0.0)).max(1e-3);
            let key = |p: Vec3| -> (i64, i64, i64) {
                ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64)
            };
            let mut cells: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
            let max_tries = match wanted {
                // Slice 23c: more tries before giving up short (weights that follow what is
                // placed spend more of them on the larger kinds).
                Some(w) => (w.max(1) * 80).clamp(40_000, MAX_TRIES),
                None => MAX_TRIES,
            };
            let mut quiet_batches = 0;
            while !spec.pile && accepted.len() < target && tried < max_tries && target > 0 {
                let before = accepted.len();
                for _ in 0..BATCH {
                    if accepted.len() >= target || tried >= max_tries {
                        break;
                    }
                    tried += 1;
                    let (p, n) = sample_point(&mut rng);
                    if !filter(p, n, &mut rejected, &mut rng) {
                        continue;
                    }
                    if !cluster_keep(p, &mut rng) {
                        rejected.cluster += 1;
                        continue;
                    }
                    let vi = pick_variant(&mut picker, &mut rng);
                    let v = &variants[vi];
                    // Spacing: footprints apart by `spacing` (never closer than a tenth of both).
                    let reach = v.r_diag + rd_max + spacing.max(0.0);
                    let (a, b) = (key(p.sub(Vec3::new(reach, reach, reach))), key(p.add(Vec3::new(reach, reach, reach))));
                    let mut near: Vec<usize> = Vec::new();
                    let mut crowded = false;
                    for x in a.0..=b.0 {
                        for y in a.1..=b.1 {
                            for z in a.2..=b.2 {
                                if let Some(list) = cells.get(&(x, y, z)) {
                                    for &j in list {
                                        let o = &accepted[j];
                                        let rj = variants[o.variant].r_space;
                                        let need = (v.r_space + rj + spacing).max(0.1 * (v.r_space + rj));
                                        if o.p.sub(p).length() < need {
                                            crowded = true;
                                        }
                                        near.push(j);
                                    }
                                }
                            }
                        }
                    }
                    if crowded {
                        rejected.crowded += 1;
                        picker.turned_down(v.kind);
                        continue;
                    }
                    // Orientation.
                    let up = {
                        let m = UP.scale(1.0 - spec.align).add(n.scale(spec.align));
                        if m.length() < 1e-6 { n } else { m.normalize() }
                    };
                    let rot = orientation(up, spec.turn, spec.tilt, &mut rng);
                    let up_c = rot.mul_vec(UP).normalize();
                    let sink = sink_for(v, p, rot, up_c, &contact, spec.sink);
                    // Never deeper below the ground than `sunk_too_deep` allows.
                    let Some(sink) = ground_safe_sink(v, p, rot, up_c, sink) else {
                        rejected.ground += 1;
                        picker.turned_down(v.kind);
                        continue;
                    };
                    // Slice 23c: seat it on the surface under its own lowest corners.
                    let reach = v.height * 0.5 + v.r_space + 0.01;
                    // Near an edge a ray along a leaning copy's axis can miss the surface:
                    // measure straight down there, as a distance along the axis.
                    let gap = |q: Vec3| {
                        contact.gap(q, up_c, reach).or_else(|| contact.gap(q, UP, reach).filter(|_| up_c.y > 0.2).map(|g| g / up_c.y))
                    };
                    let foot = |q: Vec3| p.sub(up_c.scale(sink)).add(rot.mul_vec(q));
                    // A copy whose foot (its lowest corners, which need not be under its middle)
                    // hangs wholly past the surface's edge is turned down.
                    if !matches!(contact, Contact::None) && !v.low.is_empty() && v.low.iter().all(|&q| gap(foot(q)).is_none()) {
                        rejected.edge += 1;
                        picker.turned_down(v.kind);
                        continue;
                    }
                    let sink = sink + crate::scatter_place::seat_more(&v.low, foot, gap);
                    let here = Placement { p, rot, up: up_c, variant: vi, sink };
                    // On curved surfaces copies lean towards each other: their boxes must not
                    // meet either (a negative spacing asks for touching copies, so skip it).
                    if spacing >= 0.0 {
                        let grow = Vec3::new(spacing * 0.5, spacing * 0.5, spacing * 0.5);
                        let (ca, ea) = (here.box_centre(v), v.half3.add(grow));
                        let hit = near.iter().any(|&j| {
                            let o = &accepted[j];
                            let vo = &variants[o.variant];
                            let cb = o.box_centre(vo);
                            cb.sub(ca).length() < v.r_diag + vo.r_diag + spacing
                                && boxes_overlap(ca, rot, ea, cb, o.rot, vo.half3.add(grow))
                        });
                        if hit {
                            rejected.crowded += 1;
                            picker.turned_down(v.kind);
                            continue;
                        }
                    }
                    if let Some(ag) = &avoid_grid {
                        let base = p.sub(up_c.scale(sink));
                        if ag.blocks(base, up_c, v.height, v.r_space, spacing) {
                            rejected.avoid += 1;
                            picker.turned_down(v.kind);
                            continue;
                        }
                    }
                    let idx = accepted.len();
                    cells.entry(key(p)).or_default().push(idx);
                    accepted.push(here);
                    picker.placed(v.kind);
                }
                if accepted.len() == before {
                    quiet_batches += 1;
                    if quiet_batches >= 3 {
                        break;
                    }
                } else {
                    quiet_batches = 0;
                }
            }
        }
        ScatterOn::Path(paths, _) => {
            let lens: Vec<f64> = paths.iter().map(|p| p.length()).collect();
            let len: f64 = lens.iter().sum();
            path_length = Some(len);
            usable_area = len;
            if let Some(k) = lens.iter().position(|&l| l <= 1e-9) {
                return Err(if paths.len() == 1 {
                    "along: the path has no length".to_string()
                } else {
                    format!("along[{k}]: the path has no length")
                });
            }
            if wanted.is_none() {
                if let Some(d) = spec.density {
                    wanted = Some((d * len).round() as usize);
                }
            }
            // Where each path starts on the run of all of them laid end to end.
            let offsets: Vec<f64> = lens
                .iter()
                .scan(0.0, |acc, &l| {
                    let o = *acc;
                    *acc += l;
                    Some(o)
                })
                .collect();
            // Half extent of a copy along the path once turned by `t` degrees.
            let half_along = |v: &Variant, rot: Mat3| -> f64 {
                let x = rot.mul_vec(Vec3::new(1.0, 0.0, 0.0));
                let z = rot.mul_vec(Vec3::new(0.0, 0.0, 1.0));
                (x.x.abs() * v.half.0 + z.x.abs() * v.half.1).max(1e-4)
            };
            let place_at = |k: usize, s: f64, rot_local: Mat3| -> (Vec3, Mat3) {
                let path = &paths[k];
                let f = (s / lens[k]).clamp(0.0, 1.0);
                let p = path.at(f).unwrap_or(Vec3::ZERO);
                let d = path.direction(f).unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let h = Vec3::new(d.x, 0.0, d.z);
                let follow = if h.length() > 1e-9 {
                    let h = h.normalize();
                    Mat3::from_axis_angle_deg(UP, (-h.z).atan2(h.x).to_degrees())
                } else {
                    Mat3::IDENTITY
                };
                (p, follow.mul_mat(rot_local))
            };
            let blocked = |v: &Variant, p: Vec3, up_c: Vec3| -> bool {
                avoid_grid.as_ref().is_some_and(|ag| ag.blocks(p, up_c, v.height, v.r_space, 0.0))
            };
            // Each accepted copy's interval on the run of all paths end to end.
            let mut intervals: Vec<(f64, f64)> = Vec::new();
            match wanted {
                None => {
                    // Fill: one copy after another, `spacing` apart, path after path.
                    for k in 0..paths.len() {
                        let mut s = 0.0;
                        let mut misses = 0;
                        while s < lens[k] && tried < MAX_TRIES {
                            tried += 1;
                            let vi = pick_variant(&mut picker, &mut rng);
                            let v = &variants[vi];
                            let rot_local = orientation(UP, spec.turn, spec.tilt, &mut rng);
                            let ha = half_along(v, rot_local);
                            let c = s + ha;
                            if c + ha > lens[k] + 1e-9 {
                                rejected.off_path += 1;
                                misses += 1;
                                if misses > 8 {
                                    break;
                                }
                                continue;
                            }
                            let (p, rot) = place_at(k, c, rot_local);
                            if !filter(p, UP, &mut rejected, &mut rng) {
                                s = c + ha + spacing.max(0.0);
                                continue;
                            }
                            let up_c = rot.mul_vec(UP).normalize();
                            if blocked(v, p, up_c) {
                                rejected.avoid += 1;
                                s = c + ha + spacing.max(0.0);
                                continue;
                            }
                            let sink = sink_for(v, p, rot, up_c, &contact, spec.sink);
                            accepted.push(Placement { p, rot, up: up_c, variant: vi, sink });
                            picker.placed(v.kind);
                            s = c + ha + spacing;
                            misses = 0;
                        }
                    }
                }
                Some(target) => {
                    let max_tries = (target.max(1) * 60).clamp(5_000, MAX_TRIES);
                    while accepted.len() < target && tried < max_tries {
                        tried += 1;
                        let vi = pick_variant(&mut picker, &mut rng);
                        let v = &variants[vi];
                        let rot_local = orientation(UP, spec.turn, spec.tilt, &mut rng);
                        let ha = half_along(v, rot_local);
                        // A path chosen by its length, then a place on it the copy fits.
                        let u = rng.next_f64() * len;
                        let k = offsets.iter().rposition(|&o| o <= u).unwrap_or(0);
                        if 2.0 * ha > lens[k] {
                            rejected.off_path += 1;
                            continue;
                        }
                        let c = ha + rng.next_f64() * (lens[k] - 2.0 * ha);
                        let (lo, hi) = (offsets[k] + c - ha - spacing * 0.5, offsets[k] + c + ha + spacing * 0.5);
                        if intervals.iter().any(|&(a, b)| lo < b && a < hi) {
                            rejected.crowded += 1;
                            continue;
                        }
                        let (p, rot) = place_at(k, c, rot_local);
                        if !filter(p, UP, &mut rejected, &mut rng) {
                            continue;
                        }
                        let up_c = rot.mul_vec(UP).normalize();
                        if blocked(v, p, up_c) {
                            rejected.avoid += 1;
                            continue;
                        }
                        let sink = sink_for(v, p, rot, up_c, &contact, spec.sink);
                        intervals.push((lo, hi));
                        accepted.push(Placement { p, rot, up: up_c, variant: vi, sink });
                        picker.placed(v.kind);
                    }
                    // Along a path, copies read left to right.
                    let mut order: Vec<usize> = (0..accepted.len()).collect();
                    let s_of: Vec<f64> = intervals.iter().map(|&(a, b)| 0.5 * (a + b)).collect();
                    order.sort_by(|&a, &b| s_of[a].total_cmp(&s_of[b]));
                    accepted = order.into_iter().map(|i| accepted[i]).collect();
                }
            }
        }
    }

    // Build the copies.
    let mut per_kind = vec![0usize; spec.kinds.len()];
    let mut copies: Vec<SceneNode> = Vec::with_capacity(accepted.len());
    for (i, pl) in accepted.iter().enumerate() {
        let v = &variants[pl.variant];
        per_kind[v.kind] += 1;
        let target = pl.p.sub(pl.up.scale(pl.sink));
        let placed = v.node.apply_rigid(pl.rot, v.base, target.sub(v.base));
        copies.push(rename_copy(&placed, &name, &kind_labels[v.kind], i + 1, true));
    }

    let mut record = ScatterRecord {
        name: name.clone(),
        on: on_label.clone(),
        target_names,
        ground,
        kinds: kind_labels.clone(),
        wanted,
        placed: copies.len(),
        per_kind,
        tried,
        rejected,
        usable_area,
        path_length,
        density: spec.density,
        spacing,
        facing: facing_label(spec.facing),
        within: spec.within,
        align: spec.align,
        tilt: spec.tilt,
        masks: spec.masks.iter().map(|m| m.label()).collect(),
        clusters: spec.clusters,
        merged: spec.merge,
        merged_part: None,
        merged_triangles: 0,
        placed_findings: PlacedFindings::default(),
        pile: spec.pile,
    };

    if copies.is_empty() {
        let rec = Arc::new(record);
        register_empty(rec);
        return Ok(ScatterResult::Group(Group {
            name,
            children: Vec::new(),
            joint: None,
            ridge_line: None,
        }));
    }

    if spec.merge {
        // Measure floating and overlaps now: merged copies cannot be told apart later.
        let copy_meshes: Vec<(String, Vec<[Vec3; 3]>, Vec3, Vec3, f64)> = copies
            .iter()
            .zip(accepted.iter())
            .map(|(c, pl)| {
                let v = &variants[pl.variant];
                let tris: Vec<[Vec3; 3]> = node_triangles(c).into_iter().map(|(t, _)| t.v).collect();
                (node_label(c), tris, pl.p.sub(pl.up.scale(pl.sink)), pl.up, v.height)
            })
            .collect();
        record.placed_findings = crate::scatter_checks::measure_copies(&copy_meshes, grid.as_ref(), ground);
        let mut merged = Part::merge(name.clone(), copies.clone())?;
        // Slice 23c: the merged part keeps the settings of its copies (outline, glow, ...).
        crate::scatter_items::carry_settings(&mut merged, &copies);
        merged.game.source_id = next_part_source_id();
        record.merged_part = merged.name.clone();
        record.merged_triangles = merged.triangle_count();
        let rec = Arc::new(record);
        register(vec![(
            merged.game.source_id,
            CopyPartInfo {
                record: rec,
                kind: 0,
                step: 0,
                local_base: Vec3::ZERO,
                local_up: UP,
                height: 0.0,
            },
        )]);
        return Ok(ScatterResult::Part(merged));
    }

    let rec = Arc::new(record);
    let mut entries = Vec::new();
    let mut seen = vec![false; variants.len()];
    for pl in &accepted {
        if !seen[pl.variant] {
            seen[pl.variant] = true;
            registry_entries(&variants[pl.variant], &rec, &mut entries);
        }
    }
    register(entries);
    Ok(ScatterResult::Group(Group {
        name,
        children: copies,
        joint: None,
        ridge_line: None,
    }))
}

/// A copy's rotation: up onto `up` (or the path frame), turned about its own up by up to
/// `turn` degrees either way, then leaned by up to `tilt` degrees.
fn orientation(up: Vec3, turn: f64, tilt: f64, rng: &mut DetRng) -> Mat3 {
    let a = if turn > 0.0 { (rng.next_f64() * 2.0 - 1.0) * turn } else { 0.0 };
    let base = rotation_up_to(up).mul_mat(Mat3::from_axis_angle_deg(UP, a));
    if tilt <= 0.0 {
        return base;
    }
    let phi = rng.next_f64() * std::f64::consts::TAU;
    let lean = rng.next_f64() * tilt;
    let axis = base.mul_vec(Vec3::new(phi.cos(), 0.0, phi.sin())).normalize();
    Mat3::from_axis_angle_deg(axis, lean).mul_mat(base)
}
