//! Slice 29 (printing): from an asset to the files a print service takes.
//!
//! 1. The asset's scene at rest, at a pose or at a clip's time (skins, bone moves and morphs).
//! 2. Parts grouped into printed objects: every part on a joint (a lid, a door) prints apart.
//! 3. Metres to millimetres, +Y up to +Z up, the asset's front to the file's front (-Y).
//! 4. Closed parts are unioned on a grid whose cell follows the process's finest detail (never an
//!    absolute size), open single-sided parts are thickened to the minimum wall or left out.
//! 5. Marching cubes gives a closed 2-manifold surface; edge collapses within a fraction of a cell
//!    reduce it. Hollowing and drain holes work on the grid before the surface is made.
//! 6. Checks on the finished solid (`print_checks`), colours, the files and `report["print"]`.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::math::Vec3;
use crate::print_checks::{self, CheckInput, SourceInfo};
use crate::print_grid::{components, BitGrid, Connectivity, Grid};
use crate::print_solid::{self, cross3, dot3, len3, sub3, EdgeHit, SrcTri};
use crate::print_spec::{BaseKind, ColourMode, PrintFormat, PrintSize, PrintSpec};
use crate::print_write::{self, PrintColour, PrintObject};
use crate::scene::{Asset, MeshNode, SceneMesh};

/// The largest number of grid points along any side of one object's grid.
pub const MAX_CELLS_ALONG: f64 = 720.0;
/// The largest number of grid points in one object's grid.
pub const MAX_POINTS: f64 = 1.2e8;
/// The largest source surface area of one object, in grid cells (area / cell²).
pub const MAX_SURFACE_CELLS: f64 = 1.0e6;

/// A printed object in millimetres with where each triangle came from.
#[derive(Debug, Clone)]
pub struct SolidObject {
    pub name: String,
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    /// Source part index of each triangle (`u32::MAX`: made by hollowing or drain holes).
    pub tri_part: Vec<u32>,
    /// Colour slot of each triangle (into `PrintResult::colours`, before merging).
    pub tri_colour: Vec<u32>,
    /// Cell size of the grid it was made on, in millimetres.
    pub cell_mm: f64,
    /// Slice 29d: made of the source triangles themselves (no grid).
    pub exact: bool,
}

/// Everything a print build makes.
pub struct PrintResult {
    /// `(file name, bytes)` in a fixed order.
    pub files: Vec<(String, Vec<u8>)>,
    pub report: Value,
    /// Warnings of class `"print"`.
    pub warnings: Vec<Value>,
    pub objects: Vec<SolidObject>,
    /// Names of the source parts (`tri_part` indexes this).
    pub part_names: Vec<String>,
    /// Final colours (after merging) and the slot of each object's triangles in it.
    pub colours: Vec<PrintColour>,
    /// Points the checks mark, in millimetres, with their warning code.
    pub marks: Vec<([f64; 3], String)>,
    /// Per object, per triangle: 0 fine, 1 thin wall, 2 small detail.
    pub tri_flags: Vec<Vec<u8>>,
    pub micron: bool,
}

#[inline]
fn v3(p: Vec3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

/// The scene to print: at rest, at `pose`, or at `clip`'s `time`; morph targets at their weights.
pub fn posed_scene(asset: &Asset, spec: &PrintSpec) -> Result<SceneMesh, String> {
    let mut scene = asset.build_scene_mesh();
    if !spec.morphs.is_empty() {
        scene = crate::morph::evaluate_scene_morphs(&scene, &spec.morphs);
    }
    if let Some(name) = &spec.clip {
        let clip = scene.clips.iter().find(|c| &c.name == name).cloned().ok_or_else(|| {
            let names: Vec<&str> = scene.clips.iter().map(|c| c.name.as_str()).collect();
            if names.is_empty() {
                format!("print: clip {name:?} not found; the asset has no clips")
            } else {
                format!("print: clip {name:?} not found; clips are {}", names.join(", "))
            }
        })?;
        let t = spec.time.unwrap_or(0.0);
        if t > clip.seconds + 1e-9 {
            return Err(format!("print: time {t} is past the end of clip {name:?} ({} s)", clip.seconds));
        }
        scene = crate::anim::pose_scene_at_clip_time(&scene, &clip, t);
    } else if let Some(pose) = &spec.pose {
        if scene.skeletons.is_empty() {
            return Err("print: pose needs an asset with a skeleton".into());
        }
        let mats: Vec<_> = scene
            .skeletons
            .iter()
            .map(|sk| {
                let local: Vec<_> = (0..sk.bones.len()).map(|i| pose.rotation_for_bone(sk, i)).collect();
                crate::anim::compute_skeleton_world_poses_moved(sk, &local, &pose.moves_for(sk)).2
            })
            .collect();
        scene = crate::rig::deform_scene_mesh(&scene, &mats);
    }
    Ok(scene)
}

/// Which printed object each mesh belongs to: 0 for the asset's body, one more for every top-level
/// node on a joint (its parts print apart). Returns object names and the object of each mesh.
pub fn mesh_objects(scene: &SceneMesh) -> (Vec<String>, Vec<usize>) {
    let mut names = vec![scene.asset_name.clone()];
    let mut of_mesh = vec![0usize; scene.meshes.len()];
    fn walk(node: &MeshNode, cur: Option<usize>, names: &mut Vec<String>, of_mesh: &mut [usize]) {
        match node {
            MeshNode::Part { name, mesh_index, joint } => {
                let obj = match (cur, joint) {
                    (Some(o), _) => o,
                    (None, Some(_)) => {
                        names.push(name.clone());
                        names.len() - 1
                    }
                    (None, None) => 0,
                };
                if let Some(slot) = of_mesh.get_mut(*mesh_index) {
                    *slot = obj;
                }
            }
            MeshNode::Group { name, children, joint } => {
                let next = match (cur, joint) {
                    (Some(o), _) => Some(o),
                    (None, Some(_)) => {
                        names.push(name.clone());
                        Some(names.len() - 1)
                    }
                    (None, None) => None,
                };
                for c in children {
                    walk(c, next, names, of_mesh);
                }
            }
            MeshNode::Socket { .. } => {}
        }
    }
    for n in &scene.root_children {
        walk(n, None, &mut names, &mut of_mesh);
    }
    (names, of_mesh)
}

/// Slice 29d, round 2 (`separate=True`): every top-level part or group of the asset is its own
/// printed object, in the order given, whatever its joints. Empty nodes and sockets give none.
pub fn separate_objects(scene: &SceneMesh) -> (Vec<String>, Vec<usize>) {
    fn meshes(node: &MeshNode, out: &mut Vec<usize>) {
        match node {
            MeshNode::Part { mesh_index, .. } => out.push(*mesh_index),
            MeshNode::Group { children, .. } => children.iter().for_each(|c| meshes(c, out)),
            MeshNode::Socket { .. } => {}
        }
    }
    let mut names: Vec<String> = Vec::new();
    let mut of_mesh = vec![0usize; scene.meshes.len()];
    for n in &scene.root_children {
        let name = match n {
            MeshNode::Part { name, .. } | MeshNode::Group { name, .. } => name.clone(),
            MeshNode::Socket { .. } => continue,
        };
        let mut ms = Vec::new();
        meshes(n, &mut ms);
        let ms: Vec<usize> = ms.into_iter().filter(|&m| scene.meshes.get(m).is_some_and(|x| !x.triangles.is_empty())).collect();
        if ms.is_empty() {
            continue;
        }
        for m in ms {
            of_mesh[m] = names.len();
        }
        names.push(name);
    }
    if names.is_empty() {
        names.push(scene.asset_name.clone());
    }
    (names, of_mesh)
}

/// Slice 39c, round 2: each printed object's turn from `down=` (None: as modelled).
fn down_rotations(spec: &PrintSpec, obj_names: &[String]) -> Result<Vec<Option<[[f64; 3]; 3]>>, String> {
    let mut rot: Vec<Option<[[f64; 3]; 3]>> = vec![None; obj_names.len()];
    for (name, face) in &spec.down {
        let r = crate::print_spec::down_rotation(face)?;
        let is_id = matches!(face.trim().to_ascii_lowercase().as_str(), "bottom" | "down");
        let targets: Vec<usize> = if name == "*" {
            (0..obj_names.len()).collect()
        } else {
            match obj_names.iter().position(|n| n == name) {
                Some(i) => vec![i],
                None => {
                    return Err(format!(
                        "print: down names {name:?}, which is no printed object; the objects are {} (the asset's body, each part on a joint, or with separate=True each top-level part or group)",
                        obj_names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(", ")
                    ))
                }
            }
        };
        for i in targets {
            rot[i] = if is_id { None } else { Some(r) };
        }
    }
    Ok(rot)
}

#[inline]
pub(crate) fn mat_vec(r: &[[f64; 3]; 3], p: [f64; 3]) -> [f64; 3] {
    [
        r[0][0] * p[0] + r[0][1] * p[1] + r[0][2] * p[2],
        r[1][0] * p[0] + r[1][1] * p[1] + r[1][2] * p[2],
        r[2][0] * p[0] + r[2][1] * p[1] + r[2][2] * p[2],
    ]
}

/// The transpose (the inverse turn).
#[inline]
pub(crate) fn mat_t_vec(r: &[[f64; 3]; 3], p: [f64; 3]) -> [f64; 3] {
    [
        r[0][0] * p[0] + r[1][0] * p[1] + r[2][0] * p[2],
        r[0][1] * p[0] + r[1][1] * p[1] + r[2][1] * p[2],
        r[0][2] * p[0] + r[1][2] * p[1] + r[2][2] * p[2],
    ]
}

/// Model metres to print millimetres: +Y up becomes +Z up, the front (+Z) becomes -Y.
#[inline]
pub fn to_print(p: [f64; 3], mm_per_m: f64) -> [f64; 3] {
    [p[0] * mm_per_m, -p[2] * mm_per_m, p[1] * mm_per_m]
}

/// How closed a part's surface is.
#[derive(Debug, Clone, Copy)]
pub struct Closure {
    pub closed: bool,
    pub volume: f64,
    pub area: f64,
    pub open_edge_length: f64,
}

/// Weld a triangle soup by position (a millionth of its size) and measure its open edges and
/// signed volume.
pub fn closure(tris: &[[[f64; 3]; 3]]) -> Closure {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for t in tris {
        for p in t {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
    }
    let diag = len3(sub3(hi, lo)).max(1e-300);
    let q = diag * 1e-7;
    let mut ids: HashMap<[i64; 3], u32> = HashMap::new();
    let mut pos: Vec<[f64; 3]> = Vec::new();
    let mut id = |p: [f64; 3], pos: &mut Vec<[f64; 3]>| -> u32 {
        let k = [(p[0] / q).round() as i64, (p[1] / q).round() as i64, (p[2] / q).round() as i64];
        *ids.entry(k).or_insert_with(|| {
            pos.push(p);
            (pos.len() - 1) as u32
        })
    };
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    let mut volume = 0.0;
    let mut area = 0.0;
    for t in tris {
        let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
        let a2 = len3(n);
        if a2 <= diag * diag * 1e-18 {
            continue;
        }
        area += 0.5 * a2;
        volume += dot3(t[0], cross3(t[1], t[2])) / 6.0;
        let i = [id(t[0], &mut pos), id(t[1], &mut pos), id(t[2], &mut pos)];
        for e in 0..3 {
            let (a, b) = (i[e], i[(e + 1) % 3]);
            if a == b {
                continue;
            }
            let (k, s) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            *edges.entry(k).or_insert(0) += s;
        }
    }
    let mut open = 0.0;
    for ((a, b), s) in &edges {
        if *s != 0 {
            open += (*s as f64).abs() * len3(sub3(pos[*a as usize], pos[*b as usize]));
        }
    }
    // Closed: no open edges, or cracks too short to matter (the ray cast drops a leaky part from
    // the few rays that slip through), and a real volume (two faces back to back are a sheet).
    let thick = volume.abs() > 1e-4 * area.max(1e-300).powf(1.5);
    let closed = (open <= 0.02 * area.max(0.0).sqrt()) && thick;
    Closure {
        closed,
        volume,
        area,
        open_edge_length: open,
    }
}

/// A closed prism around triangle `t`, `w` thick (half on each side).
fn prism(t: [[f64; 3]; 3], w: f64, out: &mut Vec<[[f64; 3]; 3]>) {
    let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
    let l = len3(n);
    if l <= 0.0 {
        return;
    }
    let off = [n[0] / l * w * 0.5, n[1] / l * w * 0.5, n[2] / l * w * 0.5];
    let top: Vec<[f64; 3]> = t.iter().map(|p| [p[0] + off[0], p[1] + off[1], p[2] + off[2]]).collect();
    let bot: Vec<[f64; 3]> = t.iter().map(|p| [p[0] - off[0], p[1] - off[1], p[2] - off[2]]).collect();
    out.push([top[0], top[1], top[2]]);
    out.push([bot[0], bot[2], bot[1]]);
    for e in 0..3 {
        let (a, b) = (e, (e + 1) % 3);
        out.push([bot[a], bot[b], top[b]]);
        out.push([bot[a], top[b], top[a]]);
    }
}

/// A tabletop base: `kind` across, 3 mm tall, sides sloping in by 1 mm, its bottom at z = 0 and
/// centred on `(cx, cy)`.
pub fn base_triangles(kind: BaseKind, cx: f64, cy: f64) -> Vec<[[f64; 3]; 3]> {
    const H: f64 = 3.0;
    const IN: f64 = 1.0;
    let ring: Vec<([f64; 2], [f64; 2])> = match kind {
        BaseKind::Round(d) => {
            let n = 192;
            (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    let (s, c) = a.sin_cos();
                    ([cx + c * d * 0.5, cy + s * d * 0.5], [cx + c * (d * 0.5 - IN), cy + s * (d * 0.5 - IN)])
                })
                .collect()
        }
        BaseKind::Square(d) => {
            let (r, ri) = (d * 0.5, d * 0.5 - IN);
            [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
                .iter()
                .map(|(sx, sy)| ([cx + sx * r, cy + sy * r], [cx + sx * ri, cy + sy * ri]))
                .collect()
        }
    };
    let n = ring.len();
    let mut out = Vec::with_capacity(n * 4);
    let cb = [cx, cy, 0.0];
    let ct = [cx, cy, H];
    for i in 0..n {
        let j = (i + 1) % n;
        let (b0, t0) = ring[i];
        let (b1, t1) = ring[j];
        let b0 = [b0[0], b0[1], 0.0];
        let b1 = [b1[0], b1[1], 0.0];
        let t0 = [t0[0], t0[1], H];
        let t1 = [t1[0], t1[1], H];
        out.push([ct, t0, t1]);
        out.push([cb, b1, b0]);
        out.push([b0, b1, t1]);
        out.push([b0, t1, t0]);
    }
    out
}

/// One source part on its way to the grid.
struct Src {
    name: String,
    object: usize,
    tris: Vec<[[f64; 3]; 3]>,
    colour: Vec<u32>,
    closure: Closure,
}

fn srgb_name(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// Merge colours (by area) until `n` remain: always the two nearest, the smaller into the larger.
/// Returns the remaining colours and where each input went.
pub fn merge_colours(cols: &[[u8; 3]], area: &[f64], n: usize) -> (Vec<[u8; 3]>, Vec<usize>) {
    let mut groups: Vec<(f64, [f64; 3], Vec<usize>)> = cols
        .iter()
        .enumerate()
        .map(|(i, c)| (area[i].max(1e-12), [c[0] as f64, c[1] as f64, c[2] as f64], vec![i]))
        .collect();
    while groups.len() > n.max(1) {
        let mut best = (f64::INFINITY, 0usize, 1usize);
        for a in 0..groups.len() {
            for b in (a + 1)..groups.len() {
                let d = sub3(groups[a].1, groups[b].1);
                let d2 = dot3(d, d);
                if d2 < best.0 {
                    best = (d2, a, b);
                }
            }
        }
        let (_, a, b) = best;
        let gb = groups.remove(b);
        let ga = &mut groups[a];
        let w = ga.0 + gb.0;
        // Keep the larger colour itself (a merged colour is one the model already has).
        if gb.0 > ga.0 {
            ga.1 = gb.1;
        }
        ga.0 = w;
        ga.2.extend(gb.2);
    }
    let mut to = vec![0usize; cols.len()];
    let mut out = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        for &i in &g.2 {
            to[i] = gi;
        }
        out.push([g.1[0].round() as u8, g.1[1].round() as u8, g.1[2].round() as u8]);
    }
    (out, to)
}

fn allows(asset: &Asset, checks: &[&str]) -> bool {
    asset.allowances.iter().any(|a| checks.contains(&a.check.as_str()))
}

/// Build the printable solid and its files.
pub fn print_asset(asset: &Asset, spec: &PrintSpec) -> Result<PrintResult, String> {
    spec.validate()?;
    let t_all = std::time::Instant::now();
    let mut tm: std::collections::BTreeMap<&'static str, f64> = std::collections::BTreeMap::new();
    let lap = |name: &'static str, t: &mut std::time::Instant, tm: &mut std::collections::BTreeMap<&'static str, f64>| {
        *tm.entry(name).or_insert(0.0) += t.elapsed().as_secs_f64() * 1000.0;
        *t = std::time::Instant::now();
    };
    let mut t = std::time::Instant::now();
    let limits = spec.limits();
    let scene = posed_scene(asset, spec)?;
    let (obj_names, of_mesh) = if spec.separate { separate_objects(&scene) } else { mesh_objects(&scene) };
    lap("scene", &mut t, &mut tm);

    // Model bounds (posed) give the size.
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for m in &scene.meshes {
        for t in &m.triangles {
            for p in &t.v {
                let p = v3(*p);
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
        }
    }
    if !lo[0].is_finite() {
        return Err("print: the asset has no geometry to print".into());
    }
    let height_m = (hi[1] - lo[1]).max(1e-12);
    let mm_per_m = match spec.size {
        PrintSize::Real => 1000.0,
        PrintSize::Scale(s) => 1000.0 * s,
        PrintSize::HeightMm(h) => h / height_m,
    };
    // Slice 29c: a drilled hole is declared in model metres; at this print's scale it is so many mm.
    let scaled_spec;
    let spec = if spec.extra.holes.iter().any(|h| h.model_diameter_m.is_some()) {
        let mut s = spec.clone();
        for h in s.extra.holes.iter_mut() {
            if let Some(m) = h.model_diameter_m {
                h.diameter_mm = m * mm_per_m;
                // A drilled hole's depth comes in model millimetres (metres × 1000) too.
                h.depth_mm = h.depth_mm.map(|d| d * mm_per_m / 1000.0);
            }
        }
        scaled_spec = s;
        &scaled_spec
    } else {
        spec
    };

    // Colours: each part's base colour, one slot per distinct sRGB.
    let mut colour_rgb: Vec<[u8; 3]> = Vec::new();
    let mut colour_names: Vec<String> = Vec::new();
    let slot_of =|rgb: [u8; 3], name: Option<&str>, rgbs: &mut Vec<[u8; 3]>, names: &mut Vec<String>| -> u32 {
        if let Some(i) = rgbs.iter().position(|c| *c == rgb) {
            return i as u32;
        }
        rgbs.push(rgb);
        let base = name.map(|s| s.to_string()).unwrap_or_else(|| srgb_name(rgb));
        names.push(base);
        (rgbs.len() - 1) as u32
    };

    let mut srcs: Vec<Src> = Vec::new();
    for (mi, m) in scene.meshes.iter().enumerate() {
        let mut tris = Vec::with_capacity(m.triangles.len());
        let mut colour = Vec::with_capacity(m.triangles.len());
        for t in &m.triangles {
            tris.push([
                to_print(v3(t.v[0]), mm_per_m),
                to_print(v3(t.v[1]), mm_per_m),
                to_print(v3(t.v[2]), mm_per_m),
            ]);
            let c = m.colors.get(t.color_idx).or_else(|| m.colors.first());
            let (rgb, nm) = match c {
                Some(c) => ([c.r, c.g, c.b], c.name.as_deref()),
                None => ([180, 180, 180], None),
            };
            colour.push(slot_of(rgb, nm, &mut colour_rgb, &mut colour_names));
        }
        let mut cl = closure(&tris);
        if cl.closed && cl.volume < 0.0 {
            for t in tris.iter_mut() {
                t.swap(1, 2);
            }
            cl.volume = -cl.volume;
        }
        srcs.push(Src {
            name: m.name.clone(),
            object: of_mesh.get(mi).copied().unwrap_or(0),
            tris,
            colour,
            closure: cl,
        });
    }

    let mut warnings: Vec<Value> = Vec::new();
    let mut open_parts: Vec<String> = Vec::new();
    let mut left_out: Vec<String> = Vec::new();
    for s in srcs.iter_mut() {
        if s.closure.closed || s.tris.is_empty() {
            continue;
        }
        if spec.thicken {
            let mut out = Vec::with_capacity(s.tris.len() * 8);
            let mut col = Vec::with_capacity(s.tris.len() * 8);
            for (ti, t) in s.tris.iter().enumerate() {
                let before = out.len();
                prism(*t, limits.min_wall, &mut out);
                for _ in before..out.len() {
                    col.push(s.colour[ti]);
                }
            }
            s.tris = out;
            s.colour = col;
            open_parts.push(s.name.clone());
        } else {
            s.tris.clear();
            s.colour.clear();
            left_out.push(s.name.clone());
        }
    }
    if !open_parts.is_empty() || !left_out.is_empty() {
        let mut names = open_parts.clone();
        names.extend(left_out.iter().cloned());
        let msg = if !open_parts.is_empty() && left_out.is_empty() {
            format!(
                "print: {} open single-sided part(s) ({}) thickened to the {} mm minimum wall; give them thickness in the script, or thicken=False to leave them out",
                open_parts.len(),
                open_parts.join(", "),
                limits.min_wall
            )
        } else {
            format!(
                "print: {} open single-sided part(s) left out of the print ({}); thicken=True thickens them to the minimum wall",
                left_out.len(),
                left_out.join(", ")
            )
        };
        warnings.push(json!({"code": "print_open_parts", "class": "print", "advice": true, "message": msg, "parts": names}));
    }

    // Slice 29b: which source parts each fit and hole names; a hinge printed in place keeps its
    // moving part in the object of the part it turns on (assembled, cut apart by its clearance).
    let mesh_paths: Vec<String> = scene.meshes.iter().map(|m| m.path.clone()).collect();
    let named = |want: &[String], srcs: &[Src]| -> Vec<usize> {
        (0..srcs.len().min(mesh_paths.len()))
            .filter(|&i| !srcs[i].tris.is_empty() && crate::print_edit::name_matches(&srcs[i].name, &mesh_paths[i], want))
            .collect()
    };
    let mut fit_parts: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    for f in &spec.extra.fits {
        let a = named(&f.a, &srcs);
        let b = named(&f.b, &srcs);
        if a.is_empty() || b.is_empty() {
            let missing = if a.is_empty() { &f.a } else { &f.b };
            return Err(format!("print: fit {:?} names {}, which is no part or group of the asset", f.kind, missing.join(", ")));
        }
        if a.iter().any(|x| b.contains(x)) {
            return Err(format!("print: fit {:?}: a part cannot fit itself ({} and {})", f.kind, f.a.join(", "), f.b.join(", ")));
        }
        if f.kind == "hinge_in_place" {
            let ob = srcs[b[0]].object;
            let moved: Vec<usize> = a.iter().map(|&i| srcs[i].object).filter(|&o| o != ob).collect();
            for s in srcs.iter_mut() {
                if moved.contains(&s.object) {
                    s.object = ob;
                }
            }
        }
        fit_parts.push((a, b));
    }
    let mut hole_parts: Vec<Vec<usize>> = Vec::new();
    for hs in &spec.extra.holes {
        if hs.part.is_empty() {
            hole_parts.push(Vec::new());
            continue;
        }
        let p = named(&hs.part, &srcs);
        if p.is_empty() {
            return Err(format!("print: hole names {}, which is no part or group of the asset", hs.part.join(", ")));
        }
        hole_parts.push(p);
    }

    // Ground every object, lay jointed objects beside the body, put the body on its base.
    let nobj = obj_names.len();
    // Slice 39c, round 2: `down=` turns an object so the named face lies on the bed.
    let rot = down_rotations(spec, &obj_names)?;
    for s in srcs.iter_mut() {
        if let Some(r) = rot[s.object] {
            for t in s.tris.iter_mut() {
                for p in t.iter_mut() {
                    *p = mat_vec(&r, *p);
                }
            }
        }
    }
    let mut olo = vec![[f64::INFINITY; 3]; nobj];
    let mut ohi = vec![[f64::NEG_INFINITY; 3]; nobj];
    for s in &srcs {
        for t in &s.tris {
            for p in t {
                for a in 0..3 {
                    olo[s.object][a] = olo[s.object][a].min(p[a]);
                    ohi[s.object][a] = ohi[s.object][a].max(p[a]);
                }
            }
        }
    }
    let mut part_names: Vec<String> = srcs.iter().map(|s| s.name.clone()).collect();
    let size_mm = sub3(hi, lo)
        .iter()
        .map(|x| x * mm_per_m)
        .fold(0.0f64, f64::max);
    let mut shift = vec![[0.0f64; 3]; nobj];
    let mut base_src: Option<Src> = None;
    let mut cursor_x = f64::NEG_INFINITY;
    let gap = (0.1 * size_mm).max(limits.min_gap * 10.0).min(10.0).max(limits.min_wall * 3.0);
    for o in 0..nobj {
        if !olo[o][0].is_finite() {
            continue;
        }
        let mut sh = [0.0, 0.0, -olo[o][2]];
        if o == 0 {
            if let Some(kind) = spec.base {
                let cx = 0.5 * (olo[0][0] + ohi[0][0]);
                let cy = 0.5 * (olo[0][1] + ohi[0][1]);
                // Sink the model into the base so they join (a fraction of the base, any scale).
                let sink = 0.3f64.min(limits.min_wall);
                sh[2] = 3.0 - sink - olo[0][2];
                let tris = base_triangles(kind, cx, cy);
                let ext = match kind {
                    BaseKind::Round(d) | BaseKind::Square(d) => d * 0.5,
                };
                olo[0][0] = olo[0][0].min(cx - ext);
                ohi[0][0] = ohi[0][0].max(cx + ext);
                let rgb = [128, 128, 128];
                let c = slot_of(rgb, Some("base"), &mut colour_rgb, &mut colour_names);
                base_src = Some(Src {
                    name: format!("base ({})", kind.name()),
                    object: 0,
                    colour: vec![c; tris.len()],
                    closure: closure(&tris),
                    tris,
                });
            }
        } else if cursor_x.is_finite() {
            sh[0] = cursor_x + gap - olo[o][0];
        }
        cursor_x = cursor_x.max(ohi[o][0] + sh[0]);
        shift[o] = sh;
    }
    for s in srcs.iter_mut() {
        let sh = shift[s.object];
        for t in s.tris.iter_mut() {
            for p in t.iter_mut() {
                p[0] += sh[0];
                p[1] += sh[1];
                p[2] += sh[2];
            }
        }
    }
    if let Some(b) = base_src {
        part_names.push(b.name.clone());
        srcs.push(b);
    }

    // The solid of each object.
    let cell_wanted = spec.resolution_mm.unwrap_or(limits.min_detail * 0.5);
    let mut objects: Vec<SolidObject> = Vec::new();
    let mut hollow_report: Vec<Value> = Vec::new();
    let mut coarse = false;
    // Slice 29b: what the edits did, for measuring and the report.
    let mut hole_plan: Vec<(usize, usize, [f64; 3], [f64; 3], f64, f64, f64)> = Vec::new();
    let mut fit_plan: Vec<(usize, usize, Vec<[[f64; 3]; 3]>, f64, f64)> = Vec::new();
    let mut lost_detail: Vec<Value> = Vec::new();
    let mut text_report: Vec<Value> = Vec::new();
    let mut relief_applied = false;
    // Slice 29d: the source triangles themselves when every object is already a solid.
    let (mut exact_objs, grid_reason) = {
        let per: Vec<Vec<crate::print_exact::ExactTri>> = (0..nobj)
            .map(|o| srcs.iter().enumerate().filter(|(_, s)| s.object == o).flat_map(|(pi, s)| s.tris.iter().zip(s.colour.iter()).map(move |(t, c)| crate::print_exact::ExactTri { v: *t, part: pi as u32, colour: *c })).collect())
            .collect();
        crate::print_exact::plan(spec, !open_parts.is_empty(), &per, &obj_names, &part_names, limits.min_gap.max(cell_wanted), cell_wanted)
    };
    let exact_obj: Vec<bool> = exact_objs.iter().map(|x| x.is_some()).collect();
    lap("exact", &mut t, &mut tm);
    let mut finest = cell_wanted;
    for o in 0..nobj {
        if let Some(so) = exact_objs[o].take() {
            objects.push(so);
            continue;
        }
        let mut add: Vec<SrcTri> = Vec::new();
        let mut blo = [f64::INFINITY; 3];
        let mut bhi = [f64::NEG_INFINITY; 3];
        for (pi, s) in srcs.iter().enumerate() {
            if s.object != o {
                continue;
            }
            for (ti, t) in s.tris.iter().enumerate() {
                for p in t {
                    for a in 0..3 {
                        blo[a] = blo[a].min(p[a]);
                        bhi[a] = bhi[a].max(p[a]);
                    }
                }
                add.push(SrcTri {
                    v: *t,
                    part: pi as u32,
                    colour: s.colour[ti],
                });
            }
        }
        if add.is_empty() {
            continue;
        }
        let ext = sub3(bhi, blo);
        let longest = ext[0].max(ext[1]).max(ext[2]);
        // Slice 29d: a resolution_mm the script asks for goes past the cap along a side (the
        // advice of print_coarse_grid says what it costs); the caps on points and surface stay.
        let mut h = if spec.resolution_mm.is_some() { cell_wanted } else { cell_wanted.max(longest / MAX_CELLS_ALONG) };
        let pts = |h: f64| (ext[0] / h + 6.0) * (ext[1] / h + 6.0) * (ext[2] / h + 6.0);
        while pts(h) > MAX_POINTS {
            h *= 1.05;
        }
        // The surface's cells bound the time of every later step (fur and feather cards add a lot
        // of area): keep them under MAX_SURFACE_CELLS.
        let area: f64 = add
            .iter()
            .map(|t| 0.5 * len3(cross3(sub3(t.v[1], t.v[0]), sub3(t.v[2], t.v[0]))))
            .sum();
        h = h.max((area / MAX_SURFACE_CELLS).sqrt());
        // Slice 29d: the finest cell resolution_mm can give under the caps on points and surface.
        let mut hf = cell_wanted;
        while pts(hf) > MAX_POINTS {
            hf *= 1.05;
        }
        finest = finest.max(hf.max((area / MAX_SURFACE_CELLS).sqrt()));
        if h > cell_wanted * 1.0001 {
            coarse = true;
        }
        let grid = Grid::covering(blo, bhi, h, 2);
        lap("sources", &mut t, &mut tm);
        // Slice 29b: holes true to size are closed cylinders the ray cast subtracts.
        let mut subs: Vec<SrcTri> = Vec::new();
        for (hi_, hs) in spec.extra.holes.iter().enumerate() {
            let parts = &hole_parts[hi_];
            if !parts.is_empty() && srcs[parts[0]].object != o {
                continue;
            }
            let axis = [hs.axis[0], -hs.axis[2], hs.axis[1]];
            let al = len3(axis);
            let axis = [axis[0] / al, axis[1] / al, axis[2] / al];
            let c0 = to_print(hs.at, mm_per_m);
            let (axis, c0) = match rot[o] {
                Some(r) => (mat_vec(&r, axis), mat_vec(&r, c0)),
                None => (axis, c0),
            };
            let c = [c0[0] + shift[o][0], c0[1] + shift[o][1], c0[2] + shift[o][2]];
            // Along the axis: through the part (or the object), or `depth_mm` in from `at`.
            let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
            for (pi, s) in srcs.iter().enumerate() {
                if s.object != o || (!parts.is_empty() && !parts.contains(&pi)) {
                    continue;
                }
                for tr in &s.tris {
                    for p in tr {
                        let d = dot3(sub3(*p, c), axis);
                        t0 = t0.min(d);
                        t1 = t1.max(d);
                    }
                }
            }
            if !t0.is_finite() {
                continue;
            }
            if let Some(dep) = hs.depth_mm {
                t0 = -dep;
                t1 = t1.max(0.0);
            }
            let r = 0.5 * (hs.diameter_mm + hs.compensation_mm);
            let part = parts.first().map(|&p| p as u32).unwrap_or(u32::MAX);
            let colour = parts.first().and_then(|&p| srcs[p].colour.first().copied()).unwrap_or(0);
            for tr in crate::print_edit::hole_cylinder(c, axis, r, t0 - 2.0 * h, t1 + 2.0 * h, h * 0.05) {
                subs.push(SrcTri { v: tr, part, colour });
            }
            hole_plan.push((hi_, o, c, axis, t0, t1, r));
        }
        let field = print_solid::raycast(&grid, &add, &subs);
        lap("raycast", &mut t, &mut tm);
        let mut bits = field.bits.clone();
        // Hollows smaller than a cube of the process's finest detail are grid noise where parts
        // meet, or pockets a drain hole cut off (and could not be printed anyway): fill them.
        let small = ((limits.min_detail / h).powi(3)).max(8.0) as u64;
        fill_small_voids(&mut bits, grid.n[1], small);
        // Slice 29b: fits cut parts back from each other; painted detail becomes relief.
        let pre_edit = bits.clone();
        let mut emap = crate::print_edit::EditMap::default();
        for (fi, f) in spec.extra.fits.iter().enumerate() {
            let (a, b) = &fit_parts[fi];
            if srcs[a[0]].object != o {
                continue;
            }
            let mut b_src: Vec<SrcTri> = Vec::new();
            let mut b_tris: Vec<[[f64; 3]; 3]> = Vec::new();
            for &bi in b {
                let ob = srcs[bi].object;
                let d = [shift[o][0] - shift[ob][0], shift[o][1] - shift[ob][1], shift[o][2] - shift[ob][2]];
                for tr in &srcs[bi].tris {
                    let v = if rot[o].is_none() && rot[ob].is_none() {
                        [[tr[0][0] + d[0], tr[0][1] + d[1], tr[0][2] + d[2]], [tr[1][0] + d[0], tr[1][1] + d[1], tr[1][2] + d[2]], [tr[2][0] + d[0], tr[2][1] + d[1], tr[2][2] + d[2]]]
                    } else {
                        // Slice 39c, round 2: from b's turned layout back to the model, then into a's.
                        let to_o = |p: [f64; 3]| {
                            let q = sub3(p, shift[ob]);
                            let q = match rot[ob] { Some(r) => mat_t_vec(&r, q), None => q };
                            let q = match rot[o] { Some(r) => mat_vec(&r, q), None => q };
                            [q[0] + shift[o][0], q[1] + shift[o][1], q[2] + shift[o][2]]
                        };
                        [to_o(tr[0]), to_o(tr[1]), to_o(tr[2])]
                    };
                    b_tris.push(v);
                    b_src.push(SrcTri { v, part: bi as u32, colour: 0 });
                }
            }
            let rest: Vec<SrcTri> = add.iter().filter(|s| !a.contains(&(s.part as usize))).cloned().collect();
            let b_in = print_solid::raycast(&grid, &b_src, &[]).bits;
            let rest_in = if rest.is_empty() { None } else { Some(print_solid::raycast(&grid, &rest, &subs).bits) };
            let bvh = crate::print_edit::ClosestBvh::new(b_tris.clone(), vec![0; b_tris.len()]);
            let id = emap.new_edit(false);
            let cut = crate::print_edit::carve_fit(&mut bits, &grid, rest_in.as_ref(), &b_in, &bvh, f.clearance_mm, id, a[0] as u32, &mut emap);
            fit_plan.push((fi, o, b_tris, cut.removed_points as f64 * h * h * h, h));
            lap("fits", &mut t, &mut tm);
        }
        if let Some(rs) = &spec.extra.relief {
            let mut plans: Vec<(usize, crate::print_relief::PartPlan)> = Vec::new();
            for (pi, s) in srcs.iter().enumerate() {
                if s.object != o || pi >= scene.meshes.len() || s.tris.is_empty() {
                    continue;
                }
                let pm = &scene.meshes[pi];
                let (plan, lost, text) = crate::print_relief::plan_part(pm, s.closure.closed && s.tris.len() == pm.triangles.len(), mm_per_m, &limits, rs);
                lost_detail.extend(lost);
                text_report.extend(text);
                if let Some(p) = plan {
                    plans.push((pi, p));
                }
            }
            if !plans.is_empty() {
                let mut all_t = Vec::new();
                let mut all_tag = Vec::new();
                let mut local = Vec::new();
                for (pi, s) in srcs.iter().enumerate() {
                    if s.object != o || !s.closure.closed {
                        continue;
                    }
                    for (ti, tr) in s.tris.iter().enumerate() {
                        all_t.push(*tr);
                        all_tag.push(pi as u32);
                        local.push(ti as u32);
                    }
                }
                let all = crate::print_edit::ClosestBvh::new(all_t, all_tag);
                let sh = shift[o];
                let rot_o = rot[o];
                let keep: Vec<([f64; 3], [f64; 3], f64, f64, f64)> =
                    hole_plan.iter().filter(|hp| hp.1 == o).map(|hp| (hp.2, hp.3, hp.4, hp.5, hp.6)).collect();
                for (pi, plan) in &plans {
                    let pm = &scene.meshes[*pi];
                    let local = &local;
                    let all_ref = &all;
                    let f = move |q: [f64; 3], tri: u32, bary: [f64; 3]| -> f64 {
                        let ti = local[tri as usize] as usize;
                        let tr = &all_ref.tris[tri as usize];
                        let n = cross3(sub3(tr[1], tr[0]), sub3(tr[2], tr[0]));
                        let (q, n) = match rot_o {
                            Some(r) => {
                                let u = mat_t_vec(&r, sub3(q, sh));
                                ([u[0] + sh[0], u[1] + sh[1], u[2] + sh[2]], mat_t_vec(&r, n))
                            }
                            None => (q, n),
                        };
                        let qm = Vec3::new((q[0] - sh[0]) / mm_per_m, (q[2] - sh[2]) / mm_per_m, -(q[1] - sh[1]) / mm_per_m);
                        let nl = len3(n).max(1e-300);
                        let nm = Vec3::new(n[0] / nl, n[2] / nl, -n[1] / nl);
                        crate::print_relief::eval(plan, pm, ti, bary, qm, nm, mm_per_m)
                    };
                    let id = emap.new_edit(true);
                    let colour = srcs[*pi].colour.first().copied().unwrap_or(0);
                    let _ = colour;
                    crate::print_edit::apply_relief(&mut bits, &grid, &srcs[*pi].tris, &all, *pi as u32, plan.max_mm, &f, id, &mut emap, &keep);
                }
                relief_applied = true;
                lap("relief", &mut t, &mut tm);
            }
        }
        let orig = bits.clone();
        if let Some(wall) = spec.hollow {
            let (mut nb, rep) = hollow(&bits, &grid, wall, spec.drain_holes, spec.drain_hole_mm);
            fill_small_voids(&mut nb, grid.n[1], small);
            bits = nb;
            let shown: Vec<Value> = rep.1.iter().take(16).cloned().collect();
            hollow_report.push(json!({"object": obj_names[o], "removed_mm3": rep.0, "hollows": rep.2, "hole_count": rep.1.len(), "holes": shown}));
            lap("hollow", &mut t, &mut tm);
        }
        let hit = |axis: usize, p: [usize; 3], after: bool| -> EdgeHit {
            let mut q = p;
            q[axis] += 1;
            if orig.get(p[0], p[1], p[2]) != bits.get(p[0], p[1], p[2])
                || orig.get(q[0], q[1], q[2]) != bits.get(q[0], q[1], q[2])
            {
                return EdgeHit {
                    t: 0.5,
                    part: u32::MAX,
                    colour: u32::MAX,
                };
            }
            // Slice 29b: an edit's distances place its surface on the edge. A fit cuts (the solid
            // is the part's own and the cut's together: the nearer surface to the inside end); a
            // relief replaces the part's surface.
            if !emap.sd.is_empty() {
                let kp = crate::print_edit::key(grid.n, p[0], p[1], p[2]);
                let kq = crate::print_edit::key(grid.n, q[0], q[1], q[2]);
                if let Some((tf, part, replaces)) = emap.crossing(kp, kq) {
                    let colour = srcs.get(part as usize).and_then(|s| s.colour.first().copied()).unwrap_or(0);
                    if replaces || pre_edit.get(p[0], p[1], p[2]) == pre_edit.get(q[0], q[1], q[2]) {
                        return EdgeHit { t: tf, part, colour };
                    }
                    let own = field.edge_hit(axis, p, after);
                    let t = if after { own.t.max(tf) } else { own.t.min(tf) };
                    return if t == tf { EdgeHit { t, part, colour } } else { own };
                }
            }
            field.edge_hit(axis, p, after)
        };
        let gm = print_solid::extract(&bits, &hit);
        lap("surface", &mut t, &mut tm);
        // Fill attributes of triangles made where no source surface was crossed.
        let tri_colour_raw: Vec<u32> = gm.tri_colour.iter().map(|&c| if c == u32::MAX { 0 } else { c }).collect();
        let seam: Vec<u32> = match spec.colours {
            ColourMode::Single => vec![0; gm.tris.len()],
            _ => tri_colour_raw.clone(),
        };
        let dec = print_solid::decimate_parallel(&gm.verts, &gm.tris, &seam, 0.2, 8);
        lap("reduce", &mut t, &mut tm);
        let verts: Vec<[f64; 3]> = dec.verts.iter().map(|g| grid.to_world(*g)).collect();
        let tri_part: Vec<u32> = dec.src.iter().map(|&s| gm.tri_part[s as usize]).collect();
        let tri_colour: Vec<u32> = dec.src.iter().map(|&s| tri_colour_raw[s as usize]).collect();
        objects.push(SolidObject {
            name: obj_names[o].clone(),
            verts,
            tris: dec.tris,
            tri_part,
            tri_colour,
            cell_mm: h,
            exact: false,
        });
    }
    if objects.is_empty() {
        return Err("print: nothing left to print".into());
    }

    // Shells: a body that is not joined to its object's largest body floats; where the asset
    // allows floating parts (or stands things apart), each body prints as its own object.
    let split = allows(asset, &["floating_parts", "print_floating"]) || asset.apart.all;
    let hinged_names: Vec<String> = spec
        .extra
        .fits
        .iter()
        .zip(fit_parts.iter())
        .filter(|(f, _)| f.kind == "hinge_in_place")
        .flat_map(|(_, (a, _))| a.iter().map(|&i| part_names[i].clone()))
        .collect();
    let mut final_objects: Vec<SolidObject> = Vec::new();
    let mut floating: Vec<(String, Vec<String>, f64, [f64; 3])> = Vec::new();
    let mut trapped: Vec<(String, f64, [f64; 3])> = Vec::new();
    for obj in objects {
        let shells = print_checks::shells(&obj.verts, &obj.tris);
        let bodies: Vec<&print_checks::Shell> = shells.iter().filter(|s| s.volume > 0.0).collect();
        for s in shells.iter().filter(|s| s.volume < 0.0) {
            trapped.push((obj.name.clone(), -s.volume, s.centroid));
        }
        if bodies.len() > 1 && split {
            // Voids go with the body that holds them (the smallest body whose box contains them).
            let mut owner: Vec<usize> = (0..shells.len()).collect();
            for (si, s) in shells.iter().enumerate() {
                if s.volume >= 0.0 {
                    continue;
                }
                let mut best: Option<(f64, usize)> = None;
                for (bi, b) in shells.iter().enumerate() {
                    if b.volume <= 0.0 {
                        continue;
                    }
                    let inside = (0..3).all(|a| b.lo[a] <= s.lo[a] && s.hi[a] <= b.hi[a]);
                    if inside && best.map(|x| b.volume < x.0).unwrap_or(true) {
                        best = Some((b.volume, bi));
                    }
                }
                if let Some((_, bi)) = best {
                    owner[si] = bi;
                }
            }
            let mut k = 0;
            for (bi, b) in shells.iter().enumerate() {
                if b.volume <= 0.0 {
                    continue;
                }
                let mut keep = vec![false; obj.tris.len()];
                for (si, s) in shells.iter().enumerate() {
                    if owner[si] == bi && (si == bi || s.volume < 0.0) {
                        for &t in &s.tris {
                            keep[t as usize] = true;
                        }
                    }
                }
                let name = dominant_part(&obj, &keep, &part_names).unwrap_or_else(|| format!("{}_{}", obj.name, k + 1));
                final_objects.push(sub_object(&obj, &keep, name));
                k += 1;
            }
        } else {
            if bodies.len() > 1 {
                let main = bodies.iter().enumerate().max_by(|a, b| a.1.volume.partial_cmp(&b.1.volume).unwrap()).map(|x| x.0).unwrap_or(0);
                for (bi, b) in bodies.iter().enumerate() {
                    if bi == main {
                        continue;
                    }
                    let mut keep = vec![false; obj.tris.len()];
                    for &t in &b.tris {
                        keep[t as usize] = true;
                    }
                    let parts = parts_of(&obj, &keep, &part_names);
                    // Slice 29b: a hinge printed in place is meant to be loose in its object.
                    let in_place = !parts.is_empty() && parts.iter().all(|p| hinged_names.contains(p));
                    if in_place {
                        continue;
                    }
                    floating.push((obj.name.clone(), parts, b.volume, b.centroid));
                }
            }
            final_objects.push(obj);
        }
    }
    let mut objects = final_objects;
    // Unique object names.
    {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for o in objects.iter_mut() {
            let c = seen.entry(o.name.clone()).or_insert(0);
            *c += 1;
            if *c > 1 {
                o.name = format!("{}_{}", o.name, c);
            }
        }
    }

    lap("shells", &mut t, &mut tm);
    // Checks.
    let sources: Vec<SourceInfo> = srcs
        .iter()
        .map(|s| SourceInfo {
            name: s.name.clone(),
            tris: s.tris.clone(),
            closed: s.closure.closed,
        })
        .collect();
    let checks = print_checks::run(&CheckInput {
        objects: &objects,
        part_names: &part_names,
        sources: &sources,
        limits,
        supports: spec.process.supports(),
        process: spec.process.as_str(),
        floating: &floating,
        trapped: &trapped,
        hollowed: spec.hollow.is_some(),
        exact: objects.iter().any(|o| o.exact),
    });
    lap("checks", &mut t, &mut tm);
    // Slice 29d: how far the print lies from the model.
    let deviation = {
        let s: Vec<([[f64; 3]; 3], u32)> = srcs.iter().enumerate().flat_map(|(pi, s)| s.tris.iter().map(move |t| (*t, pi as u32))).collect();
        crate::print_deviation::measure(&objects, &s, cell_wanted * 0.25)
    };
    lap("deviation", &mut t, &mut tm);
    // Slice 29d, round 2: each located warning in the model's own terms, and whose fault it is.
    let mut check_warnings = checks.warnings;
    crate::print_source::locate(
        &mut check_warnings,
        &crate::print_source::Ctx {
            parts: srcs.iter().map(|s| crate::print_source::SrcPart { name: &s.name, object: s.object, closed: s.closure.closed, tris: &s.tris }).collect(),
            shift: &shift,
            rot: &rot,
            mm_per_m,
            exact: &exact_obj,
            min_wall: limits.min_wall,
            min_detail: limits.min_detail,
            min_gap: limits.min_gap,
            cell_mm: objects.iter().filter(|o| !o.exact).map(|o| o.cell_mm).fold(0.0, f64::max),
            floating: &floating,
        },
    );
    for w in check_warnings {
        let code = w.get("code").and_then(|c| c.as_str()).unwrap_or("");
        if allows(asset, &[code]) {
            continue;
        }
        warnings.push(w);
    }

    // Slice 29b: fits and holes as built, and text checked against the material.
    let mut fit_report: Vec<Value> = Vec::new();
    for (fi, _o, b_tris, removed_mm3, cell) in &fit_plan {
        let f = &spec.extra.fits[*fi];
        let (a, _) = &fit_parts[*fi];
        let bvh = crate::print_edit::ClosestBvh::new(b_tris.clone(), vec![0; b_tris.len()]);
        let c = f.clearance_mm;
        let mut pts: Vec<[f64; 3]> = Vec::new();
        for ob in &objects {
            let mut seen = vec![false; ob.verts.len()];
            for (ti, tr) in ob.tris.iter().enumerate() {
                if !a.contains(&(ob.tri_part[ti] as usize)) {
                    continue;
                }
                for &vi in tr {
                    if !seen[vi as usize] {
                        seen[vi as usize] = true;
                        pts.push(ob.verts[vi as usize]);
                    }
                }
            }
        }
        let reach = c + 0.75 * cell;
        let mut d: Vec<f64> = crate::print_edit::par_map(pts.len(), |i| bvh.nearest(pts[i], reach).map(|n| n.dist).unwrap_or(f64::INFINITY))
            .into_iter()
            .filter(|x| x.is_finite())
            .collect();
        d.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        let fuses = f.kind == "hinge_in_place" && c < limits.min_gap;
        let mut entry = json!({
            "kind": f.kind,
            "a": f.a,
            "b": f.b,
            "clearance_mm": c,
            "removed_mm3": round_to(*removed_mm3, 4),
            "cell_mm": round_to(*cell, 5),
            "faces_near": d.len(),
            "built_min_mm": d.first().map(|x| round_to(*x, 4)),
            "built_median_mm": if d.is_empty() { Value::Null } else { Value::from(round_to(d[d.len() / 2], 4)) },
            "printed_in_place": f.kind == "hinge_in_place",
        });
        if d.is_empty() && *removed_mm3 <= 0.0 {
            entry["note"] = json!("the parts do not meet: nothing to cut");
            warnings.push(json!({
                "code": "print_fit_apart", "class": "print", "advice": true,
                "message": format!("print: fit {:?} between {} and {} cut nothing: they do not meet in the print", f.kind, f.a.join(", "), f.b.join(", ")),
                "parts": f.a,
            }));
        }
        if fuses {
            warnings.push(json!({
                "code": "print_fit_fuses", "class": "print", "advice": false,
                "message": format!("print: the hinge printed in place ({} on {}) has a {} mm gap, under the {} mm the material keeps open: it will print fused; give clearance_mm={} or more", f.a.join(", "), f.b.join(", "), c, limits.min_gap, limits.min_gap),
                "parts": f.a,
            }));
        }
        fit_report.push(entry);
    }
    let mut hole_report: Vec<Value> = Vec::new();
    {
        let bvhs: Vec<print_checks::Bvh> = objects
            .iter()
            .map(|ob| {
                let tris: Vec<[[f64; 3]; 3]> = ob.tris.iter().map(|t| [ob.verts[t[0] as usize], ob.verts[t[1] as usize], ob.verts[t[2] as usize]]).collect();
                let n = tris.len();
                print_checks::Bvh::new(tris, vec![0; n])
            })
            .collect();
        for (hi_, _o, c, axis, t0, t1, r) in &hole_plan {
            let hs = &spec.extra.holes[*hi_];
            let measured = bvhs
                .iter()
                .filter_map(|b| crate::print_edit::measure_hole(b, *c, *axis, *t0, *t1, r * 3.0))
                .fold(None::<f64>, |acc, x| Some(acc.map(|a| a.min(x)).unwrap_or(x)));
            hole_report.push(json!({
                "made_by": hs.made_by,
                "part": hs.part,
                "diameter_mm": hs.diameter_mm,
                "compensation_mm": hs.compensation_mm,
                "cut_mm": round_to(2.0 * r, 4),
                "measured_mm": measured.map(|m| round_to(m, 4)),
                "expected_print_mm": measured.map(|m| round_to(m - hs.compensation_mm, 4)),
                "depth_mm": round_to(t1 - t0, 4),
            }));
            if hs.diameter_mm < limits.min_hole {
                warnings.push(json!({
                    "code": "print_small_hole", "class": "print", "advice": true,
                    "message": format!("print: a {} mm hole is under the {} mm the material keeps open; it may close", hs.diameter_mm, limits.min_hole),
                    "parts": hs.part,
                }));
            }
        }
    }
    // Text that is modelled (parts named like labels): stroke width and relief.
    for (pi, s) in srcs.iter().enumerate() {
        if !s.closure.closed || s.tris.is_empty() || !crate::print_relief::named_like_text(&s.name) {
            continue;
        }
        let stroke = crate::print_relief::modelled_stroke(&s.tris);
        let relief = checks.parts.as_array().and_then(|ps| ps.iter().find(|p| p["name"] == json!(s.name))).and_then(|p| p["relief_mm"].as_f64());
        let need = crate::print_relief::needs_text_mm(&limits);
        let ok = stroke.map(|w| w >= need * 0.999).unwrap_or(false) && relief.map(|r| r >= need * 0.999).unwrap_or(false);
        let _ = pi;
        text_report.push(json!({
            "part": s.name,
            "kind": "modelled",
            "stroke_mm": stroke.map(|w| round_to(w, 4)),
            "relief_mm": relief.map(|r| round_to(r, 4)),
            "needs_stroke_mm": need,
            "needs_relief_mm": need,
            "ok": ok,
        }));
    }
    for tx in &text_report {
        if tx["ok"].as_bool() == Some(true) {
            continue;
        }
        let need = tx["needs_stroke_mm"].as_f64().unwrap_or(0.0);
        let mut fix = Vec::new();
        if let Some(w) = tx["stroke_mm"].as_f64() {
            if w < need * 0.999 {
                fix.push(format!("strokes {} mm wide, so letters {}% bolder or larger", need, ((need / w.max(1e-9) - 1.0) * 100.0).ceil()));
            }
        }
        match tx["relief_mm"].as_f64() {
            Some(r) if r < need * 0.999 => fix.push(format!("{need} mm of height or depth (it has {})", round_to(r, 3))),
            None => fix.push(format!("{need} mm of height or depth (text_relief={need}, or model it)")),
            _ => {}
        }
        warnings.push(json!({
            "code": "print_text_small", "class": "print", "advice": true,
            "message": format!(
                "print: the text on {} will not read in this material (strokes {} mm, relief {} mm); it needs {}",
                tx["part"].as_str().unwrap_or(""),
                tx["stroke_mm"].as_f64().map(|x| round_to(x, 3).to_string()).unwrap_or_else(|| "?".into()),
                tx["relief_mm"].as_f64().map(|x| round_to(x, 3).to_string()).unwrap_or_else(|| "none".into()),
                fix.join(" and ")
            ),
            "parts": [tx["part"].clone()],
        }));
    }

    // Colours in the files.
    let mut colours: Vec<PrintColour> = Vec::new();
    let mut colour_report = Value::Null;
    if spec.colours != ColourMode::Single {
        let mut area = vec![0.0f64; colour_rgb.len()];
        let mut used = vec![false; colour_rgb.len()];
        for o in &objects {
            for (ti, t) in o.tris.iter().enumerate() {
                let c = o.tri_colour[ti] as usize;
                let (a, b, cc) = (o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]);
                if c < area.len() {
                    area[c] += 0.5 * len3(cross3(sub3(b, a), sub3(cc, a)));
                    used[c] = true;
                }
            }
        }
        let used_idx: Vec<usize> = (0..colour_rgb.len()).filter(|&i| used[i]).collect();
        let cols: Vec<[u8; 3]> = used_idx.iter().map(|&i| colour_rgb[i]).collect();
        let areas: Vec<f64> = used_idx.iter().map(|&i| area[i]).collect();
        let n = match spec.colours {
            ColourMode::Merge(n) => n,
            _ => cols.len(),
        };
        let (merged, to) = merge_colours(&cols, &areas, n);
        let mut slot = vec![0u32; colour_rgb.len()];
        for (k, &i) in used_idx.iter().enumerate() {
            slot[i] = to[k] as u32;
        }
        let mut went = Vec::new();
        for (gi, rgb) in merged.iter().enumerate() {
            let members: Vec<usize> = used_idx.iter().enumerate().filter(|(k, _)| to[*k] == gi).map(|(_, &i)| i).collect();
            let name = members
                .iter()
                .max_by(|a, b| area[**a].partial_cmp(&area[**b]).unwrap().then(b.cmp(a)))
                .map(|&i| colour_names[i].clone())
                .unwrap_or_else(|| srgb_name(*rgb));
            let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
            colours.push(PrintColour {
                name: format!("c{}_{}", gi + 1, safe.trim_matches('_')),
                rgb: *rgb,
            });
            went.push(json!({
                "colour": srgb_name(*rgb),
                "name": colours.last().map(|c| c.name.clone()),
                "from": members.iter().map(|&i| srgb_name(colour_rgb[i])).collect::<Vec<_>>(),
                "area_mm2": round_to(members.iter().map(|&i| area[i]).sum::<f64>(), 4),
            }));
        }
        for o in objects.iter_mut() {
            for c in o.tri_colour.iter_mut() {
                *c = slot.get(*c as usize).copied().unwrap_or(0);
            }
        }
        colour_report = Value::Array(went);
    } else {
        for o in objects.iter_mut() {
            for c in o.tri_colour.iter_mut() {
                *c = 0;
            }
        }
    }

    // Files.
    let unit_mul = if spec.micron { 1000.0 } else { 1.0 };
    let unit_tag = if spec.micron { "um" } else { "mm" };
    let pobjs: Vec<PrintObject> = objects
        .iter()
        .map(|o| PrintObject {
            name: o.name.clone(),
            verts: o.verts.iter().map(|v| [v[0] * unit_mul, v[1] * unit_mul, v[2] * unit_mul]).collect(),
            tris: o.tris.clone(),
            tri_colour: o.tri_colour.clone(),
        })
        .collect();
    // No version in the files: the same script gives the same bytes on every engine that makes
    // the same solid.
    let app = "meshwright".to_string();
    let col_opt = if colours.is_empty() { None } else { Some(colours.as_slice()) };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut formats = spec.formats.clone();
    formats.sort();
    for f in formats {
        match f {
            PrintFormat::ThreeMf => files.push((
                format!("{}_{}.3mf", asset.name, unit_tag),
                print_write::write_3mf(&asset.name, &app, &pobjs, col_opt, spec.micron),
            )),
            PrintFormat::Stl => files.push((format!("{}_{}.stl", asset.name, unit_tag), print_write::write_stl(&asset.name, &pobjs))),
            PrintFormat::Obj => {
                let mtl_name = format!("{}_{}.mtl", asset.name, unit_tag);
                let (obj, mtl) = print_write::write_obj(&asset.name, &app, &pobjs, col_opt, &mtl_name, spec.micron);
                files.push((format!("{}_{}.obj", asset.name, unit_tag), obj.into_bytes()));
                if let Some(m) = mtl {
                    files.push((mtl_name, m.into_bytes()));
                }
            }
        }
    }
    // Slice 29d, round 2: with separate=True, one STL more for each object (an addition).
    let mut obj_files: Vec<Option<String>> = vec![None; pobjs.len()];
    if spec.separate && pobjs.len() > 1 {
        for (i, po) in pobjs.iter().enumerate() {
            let safe: String = po.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
            let name = format!("{}_{}_{}.stl", asset.name, safe, unit_tag);
            files.push((name.clone(), print_write::write_stl(&po.name, std::slice::from_ref(po))));
            obj_files[i] = Some(name);
        }
    }

    // Numbers a service prices by.
    let mut glo = [f64::INFINITY; 3];
    let mut ghi = [f64::NEG_INFINITY; 3];
    let mut volume = 0.0;
    let mut area = 0.0;
    let mut tri_count = 0usize;
    let mut obj_rep = Vec::new();
    for (oi, o) in objects.iter().enumerate() {
        let (mut ol, mut oh) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &o.verts {
            for a in 0..3 {
                ol[a] = ol[a].min(v[a]);
                oh[a] = oh[a].max(v[a]);
            }
        }
        let (vol, ar) = print_checks::volume_area(&o.verts, &o.tris);
        for a in 0..3 {
            glo[a] = glo[a].min(ol[a]);
            ghi[a] = ghi[a].max(oh[a]);
        }
        volume += vol;
        area += ar;
        tri_count += o.tris.len();
        let keep = vec![true; o.tris.len()];
        obj_rep.push(json!({
            "name": o.name,
            "size": sub3(oh, ol).iter().map(|x| round_to(x * unit_mul, 4)).collect::<Vec<_>>(),
            "volume_mm3": round_to(vol, 4),
            "area_mm2": round_to(ar, 4),
            "triangles": o.tris.len(),
            "parts": parts_of(o, &keep, &part_names),
            "cell_mm": if o.exact { 0.0 } else { round_to(o.cell_mm, 6) },
            "colours": if colours.is_empty() { Value::Null } else {
                let mut cs: Vec<u32> = o.tri_colour.clone(); cs.sort_unstable(); cs.dedup();
                Value::from(cs.iter().map(|&c| colours[c as usize].name.clone()).collect::<Vec<_>>())
            },
            "index": oi,
            // Slice 29d, round 2 (additions).
            "dims_mm": crate::print_source::dims(sub3(oh, ol), 4),
            "method": if o.exact { "exact" } else { "grid" },
            "file": obj_files[oi],
        }));
    }
    let size = sub3(ghi, glo);
    let bbox_vol = size[0] * size[1] * size[2];
    let (material, density) = spec.process.material();
    let scale_text = match spec.size {
        PrintSize::Real => "1:1".to_string(),
        _ => {
            let r = mm_per_m / 1000.0;
            if r < 1.0 {
                format!("1:{}", fmt_ratio(1.0 / r))
            } else {
                format!("{}:1", fmt_ratio(r))
            }
        }
    };
    let n_exact = objects.iter().filter(|o| o.exact).count();
    let method = if n_exact == 0 { "grid" } else if n_exact == objects.len() { "exact" } else { "mixed" };
    let mut report = json!({
        "unit": if spec.micron { "micron" } else { "millimeter" },
        "process": spec.process.as_str(),
        "process_what": spec.process.what(),
        "limits_mm": {"min_wall": limits.min_wall, "min_detail": limits.min_detail, "min_gap": limits.min_gap, "min_hole": limits.min_hole},
        "supports": spec.process.supports(),
        "scale": scale_text,
        "print_per_real": round_to(mm_per_m / 1000.0, 9),
        "size": size.iter().map(|x| round_to(x * unit_mul, 4)).collect::<Vec<_>>(),
        "size_mm": size.iter().map(|x| round_to(*x, 6)).collect::<Vec<_>>(),
        // Slice 29d, round 2 (an addition): the size by name, as the model report's size_m.
        "dims_mm": crate::print_source::dims(size, 6),
        "bounding_box_volume_mm3": round_sig(bbox_vol, 8),
        "bounding_box_volume_cm3": round_sig(bbox_vol / 1000.0, 6),
        "volume_mm3": round_sig(volume, 8),
        "volume_cm3": round_sig(volume / 1000.0, 6),
        "area_mm2": round_to(area, 4),
        "material": material,
        "density_g_cm3": density,
        "mass_g": round_sig(volume / 1000.0 * density, 6),
        "triangles": tri_count,
        "objects": obj_rep,
        "colours": colour_report,
        "cell_mm": round_to(objects.iter().filter(|o| !o.exact).map(|o| o.cell_mm).fold(0.0, f64::max), 6),
        // Slice 29d (additions): how the solid was made.
        "method": method,
        "grid_reason": grid_reason,
        "options": spec.to_report_json(),
        "parts": checks.parts,
        "files": files.iter().map(|f| f.0.clone()).collect::<Vec<_>>(),
    });
    // Slice 29d (additions): the true thinnest reading of the whole print, and where it is.
    for k in ["min_mm", "min_part", "min_point_mm"] {
        report[k] = checks.thinnest[k].clone();
    }
    report["deviation_mm"] = deviation.as_ref().map(|d| d.to_json()).unwrap_or(Value::Null);
    if !open_parts.is_empty() {
        report["thickened"] = json!(open_parts);
    }
    if !left_out.is_empty() {
        report["left_out"] = json!(left_out);
    }
    if !hollow_report.is_empty() {
        let saved: f64 = hollow_report.iter().filter_map(|h| h["removed_mm3"].as_f64()).sum();
        report["hollow"] = json!({
            "wall_mm": spec.hollow,
            "drain_holes": spec.drain_holes,
            "drain_hole_mm": spec.drain_hole_mm,
            "saved_mm3": round_to(saved, 4),
            "saved_cm3": round_to(saved / 1000.0, 6),
            "objects": hollow_report,
        });
    }
    // Slice 29b (additions): fits, holes, text and painted detail.
    if !fit_report.is_empty() {
        report["fits"] = Value::Array(fit_report);
    }
    if !hole_report.is_empty() {
        report["holes"] = Value::Array(hole_report);
    }
    if !text_report.is_empty() {
        report["text"] = Value::Array(text_report);
    }
    if spec.extra.relief.is_some() {
        // One entry for colour, naming its parts.
        let colour_parts: Vec<Value> = lost_detail.iter().filter(|e| e["detail"] == json!("colour (paint, wear, grime)")).map(|e| e["part"].clone()).collect();
        let colour_kept = lost_detail.iter().find(|e| e["detail"] == json!("colour (paint, wear, grime)")).map(|e| e["kept"].clone());
        let reason = lost_detail.iter().find(|e| e["detail"] == json!("colour (paint, wear, grime)")).map(|e| e["reason"].clone());
        lost_detail.retain(|e| e["detail"] != json!("colour (paint, wear, grime)"));
        if let Some(k) = colour_kept {
            let mut e = json!({"parts": colour_parts, "detail": "colour (paint, wear, grime)", "kept": k});
            if let Some(r) = reason.filter(|r| !r.is_null()) {
                e["reason"] = r;
            }
            lost_detail.push(e);
        }
        report["lost_detail"] = Value::Array(lost_detail.iter().filter(|e| e["kept"] == json!(false)).cloned().collect());
        report["relief"] = json!({
            "applied": relief_applied,
            "kept": lost_detail.iter().filter(|e| e["kept"] != json!(false)).cloned().collect::<Vec<_>>(),
        });
    }
    if spec.process.supports() {
        // Slice 29b (addition): a rough support estimate for the quote.
        report["support"] = crate::print_support::estimate(&objects).to_json();
    }
    if coarse {
        let cell = objects.iter().map(|o| o.cell_mm).fold(0.0, f64::max);
        let mut w = json!({
            "code": "print_coarse_grid",
            "class": "print",
            "advice": true,
            "message": format!(
                "print: the solid was made on a {} mm grid, coarser than half the process's {} mm minimum detail, to keep the build within its size and time; print smaller, or leave out parts too fine to print",
                round_to(cell, 5), limits.min_detail
            ),
        });
        // Slice 29d: the deviation, and what the finer grid costs.
        crate::print_deviation::coarse_advice(&mut w, cell, finest, deviation.as_ref(), t_all.elapsed().as_secs_f64());
        warnings.push(w);
    }
    lap("files", &mut t, &mut tm);
    tm.insert("total", t_all.elapsed().as_secs_f64() * 1000.0);
    report["timings_ms"] = json!(tm.iter().map(|(k, v)| (k.to_string(), Value::from(round_to(*v, 1)))).collect::<serde_json::Map<String, Value>>());
    report["warnings"] = Value::Array(warnings.clone());
    Ok(PrintResult {
        files,
        report,
        warnings,
        objects,
        part_names,
        colours,
        marks: checks.marks,
        tri_flags: checks.tri_flags,
        micron: spec.micron,
    })
}

fn fmt_ratio(x: f64) -> String {
    if (x - x.round()).abs() < 1e-6 {
        format!("{}", x.round() as i64)
    } else {
        print_write::fmt_num(x, 3)
    }
}

/// `x` to `n` significant figures (for numbers that may be tiny: a micro part's mass).
pub fn round_sig(x: f64, n: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return 0.0;
    }
    let d = n - 1 - x.abs().log10().floor() as i32;
    round_to(x, d.clamp(-12, 15))
}

pub fn round_to(x: f64, d: i32) -> f64 {
    let m = 10f64.powi(d);
    let r = (x * m).round() / m;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

fn parts_of(o: &SolidObject, keep: &[bool], names: &[String]) -> Vec<String> {
    let mut area: HashMap<u32, f64> = HashMap::new();
    for (ti, t) in o.tris.iter().enumerate() {
        if !keep[ti] || o.tri_part[ti] == u32::MAX {
            continue;
        }
        let (a, b, c) = (o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]);
        *area.entry(o.tri_part[ti]).or_insert(0.0) += len3(cross3(sub3(b, a), sub3(c, a)));
    }
    let mut v: Vec<(u32, f64)> = area.into_iter().collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap().then(a.0.cmp(&b.0)));
    v.into_iter().filter_map(|(p, _)| names.get(p as usize).cloned()).collect()
}

fn dominant_part(o: &SolidObject, keep: &[bool], names: &[String]) -> Option<String> {
    parts_of(o, keep, names).into_iter().next()
}

fn sub_object(o: &SolidObject, keep: &[bool], name: String) -> SolidObject {
    let mut remap = vec![u32::MAX; o.verts.len()];
    let mut out = SolidObject {
        name,
        verts: Vec::new(),
        tris: Vec::new(),
        tri_part: Vec::new(),
        tri_colour: Vec::new(),
        cell_mm: o.cell_mm,
        exact: o.exact,
    };
    for (ti, t) in o.tris.iter().enumerate() {
        if !keep[ti] {
            continue;
        }
        let mut nt = [0u32; 3];
        for k in 0..3 {
            let v = t[k] as usize;
            if remap[v] == u32::MAX {
                remap[v] = out.verts.len() as u32;
                out.verts.push(o.verts[v]);
            }
            nt[k] = remap[v];
        }
        out.tris.push(nt);
        out.tri_part.push(o.tri_part[ti]);
        out.tri_colour.push(o.tri_colour[ti]);
    }
    out
}

/// Fill every closed void of at most `small` grid points.
fn fill_small_voids(bits: &mut BitGrid, ny: usize, small: u64) {
    let voids = components(bits, false, Connectivity::Six);
    for (ri, run) in voids.runs.iter().enumerate() {
        let l = voids.label[ri] as usize;
        if voids.touches_border[l] || voids.size[l] > small {
            continue;
        }
        let (i, j) = (run.col as usize / ny, run.col as usize % ny);
        for k in run.k0..=run.k1 {
            bits.set(i, j, k as usize, true);
        }
    }
}

/// Hollow the solid on its grid: everything deeper than `wall_mm` goes, then `holes` drain holes
/// of `hole_mm` are drilled down from the lowest points of each hollow. Returns the new bits, the
/// volume removed (mm³) and where the holes are (mm).
fn hollow(bits: &BitGrid, grid: &Grid, wall_mm: f64, holes: usize, hole_mm: f64) -> (BitGrid, (f64, Vec<Value>, usize)) {
    let h = grid.h;
    let steps = (wall_mm / h).ceil().max(1.0);
    let inner = bits.ball(true, steps);
    let mut out = bits.and_not(&inner);
    let comps = components(&inner, true, Connectivity::TwentySix);
    let (nx, ny) = (grid.n[0], grid.n[1]);
    let r = (hole_mm * 0.5 / h).max(0.5);
    let ri = r.ceil() as isize;
    let mut placed = Vec::new();
    let mut hollows = 0usize;
    for c in 0..comps.count {
        if comps.size[c] < 8 {
            continue;
        }
        hollows += 1;
        // Lowest grid point of this hollow, then the lowest point farthest from it.
        let mut low: Option<(u32, usize, usize)> = None;
        for (ri_, run) in comps.runs.iter().enumerate() {
            if comps.label[ri_] as usize != c {
                continue;
            }
            let (i, j) = (run.col as usize / ny, run.col as usize % ny);
            let cand = (run.k0, i, j);
            if low.map(|l| cand < l).unwrap_or(true) {
                low = Some(cand);
            }
        }
        let Some(first) = low else { continue };
        let mut picks = vec![first];
        while picks.len() < holes {
            let band = first.0 + steps as u32;
            let mut best: Option<(f64, (u32, usize, usize))> = None;
            for (ri_, run) in comps.runs.iter().enumerate() {
                if comps.label[ri_] as usize != c || run.k0 > band {
                    continue;
                }
                let (i, j) = (run.col as usize / ny, run.col as usize % ny);
                let d = picks
                    .iter()
                    .map(|p| ((p.1 as f64 - i as f64).powi(2) + (p.2 as f64 - j as f64).powi(2)).sqrt())
                    .fold(f64::INFINITY, f64::min);
                if best.map(|b| d > b.0).unwrap_or(true) {
                    best = Some((d, (run.k0, i, j)));
                }
            }
            match best {
                Some((d, p)) if d > 2.0 * r => picks.push(p),
                _ => break,
            }
        }
        for (k0, ci, cj) in picks.into_iter().take(holes) {
            for di in -ri..=ri {
                for dj in -ri..=ri {
                    if ((di * di + dj * dj) as f64) > r * r {
                        continue;
                    }
                    let (i, j) = (ci as isize + di, cj as isize + dj);
                    if i < 0 || j < 0 || i as usize >= nx || j as usize >= ny {
                        continue;
                    }
                    // Down from the hollow's floor until the hole is outside the solid or in
                    // another hollow (which drains through its own holes).
                    let (iu, ju) = (i as usize, j as usize);
                    let mut k = k0 as i64;
                    while k >= 0 {
                        let ku = k as usize;
                        let in_this = comps.label_at(ny, iu, ju, ku) == Some(c as u32);
                        if !in_this && (!bits.get(iu, ju, ku) || inner.get(iu, ju, ku)) {
                            break;
                        }
                        out.set(iu, ju, ku, false);
                        k -= 1;
                    }
                }
            }
            let p = grid.to_world([ci as f64, cj as f64, k0 as f64]);
            placed.push(json!({"at_mm": [round_to(p[0], 4), round_to(p[1], 4)], "up_to_mm": round_to(p[2], 4), "diameter_mm": hole_mm}));
        }
    }
    let removed = (bits.count() as f64 - out.count() as f64) * h * h * h;
    (out, (removed, placed, hollows))
}
