//! Slice 21: per-part shading modes (`part.shade("weighted" | "smooth" | "flat")`) and
//! face-weighted vertex normals, as Blender's weighted-normal modifier makes them.
//!
//! A weighted normal at a vertex is the average of the normals of the flat regions around it,
//! each weighted by the region's area to the fourth power (relative to the largest region there),
//! so a vertex on the rim of a large flat face takes that face's normal and the face shades
//! perfectly flat, while the small faces of a bevel between two large faces shade smoothly from
//! one to the other. Regions meeting the triangle's own face at more than `crease` degrees are
//! ignored, so the corners of a box stay hard.

use std::collections::HashMap;

use crate::math::Vec3;
use crate::scene::{Asset, Group, Part, PartMesh, Primitive, SceneNode, Triangle};
use crate::style::StyleKind;

/// Default crease (degrees) for weighted normals: above a 45-degree chamfer, so single-segment
/// bevels still shade smoothly, and below the 54 to 60 degree corners of polygon outlines (fins,
/// hexagonal nuts), which stay hard.
pub const WEIGHTED_DEFAULT_CREASE_DEG: f64 = 50.0;

/// A shading mode chosen with `part.shade(...)` (or by the `realistic` default).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShadeMode {
    /// Face-weighted normals; `auto` is true when the realistic style chose it.
    Weighted { crease: f64, auto: bool },
    /// Plain smooth normals split at `crease` degrees (same as `.smooth(crease=...)`).
    Smooth { crease: f64 },
    /// Flat facets (also opts the part out of the realistic weighted default).
    Flat,
}

impl ShadeMode {
    pub fn parse(mode: &str, crease: Option<f64>) -> Result<Self, String> {
        let c = crease.unwrap_or(WEIGHTED_DEFAULT_CREASE_DEG);
        if !c.is_finite() || !(0.0..=180.0).contains(&c) {
            return Err(format!("crease: invalid value {c}; must be between 0 and 180 degrees"));
        }
        match mode.trim().to_ascii_lowercase().as_str() {
            "weighted" => Ok(Self::Weighted { crease: c, auto: false }),
            "smooth" => Ok(Self::Smooth { crease: crease.unwrap_or(40.0) }),
            "flat" => Ok(Self::Flat),
            other => Err(format!(
                "shade: invalid mode {other:?}; expected 'weighted', 'smooth' or 'flat'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Weighted { .. } => "weighted",
            Self::Smooth { .. } => "smooth",
            Self::Flat => "flat",
        }
    }

    pub(crate) fn hash_code(self) -> u64 {
        match self {
            Self::Weighted { crease, .. } => 0x5_0000 + (crease * 100.0).round() as u64,
            Self::Smooth { crease } => 0x6_0000 + (crease * 100.0).round() as u64,
            Self::Flat => 0x7_0000,
        }
    }
}

/// Apply `part.shade(mode)`: smooth and flat go through the part's existing crease setting.
pub fn part_with_shade(part: &Part, mode: ShadeMode) -> Part {
    let mut out = part.clone();
    match mode {
        ShadeMode::Smooth { crease } => out.smooth_crease = Some(crease),
        ShadeMode::Flat => out.smooth_crease = Some(0.0),
        ShadeMode::Weighted { .. } => {}
    }
    out.game.shade = Some(mode);
    out
}

/// Apply `group.shade(mode)` to every part in a group.
pub fn group_with_shade(group: &Group, mode: ShadeMode) -> Group {
    let children = group
        .children
        .iter()
        .map(|c| match c {
            SceneNode::Part(p) => SceneNode::Part(part_with_shade(p, mode)),
            SceneNode::Group(g) => SceneNode::Group(group_with_shade(g, mode)),
            other => other.clone(),
        })
        .collect();
    Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    }
}

/// True for parts whose edges were bevelled or rounded (box or extrude `bevel=`/`round=`, or
/// `part.bevel(...)`).
pub fn is_bevelled(part: &Part) -> bool {
    // `round=True` rounds the `bevel=` width, so `bevel` is set for both.
    match &part.primitive {
        Primitive::Box { bevel, .. } | Primitive::Extrude { bevel, .. } => bevel.is_some(),
        Primitive::Cage(c) => c.edit.as_ref().is_some_and(|e| e.bevelled),
        _ => false,
    }
}

/// In `realistic`, bevelled parts shade with weighted normals unless the script chose their
/// shading (`.shade(...)` or `.smooth(...)`). Returns a copy of the asset with those parts
/// marked, or `None` when nothing changes.
pub fn realistic_defaults(asset: &Asset, style: StyleKind) -> Option<Asset> {
    if style != StyleKind::Realistic {
        return None;
    }
    let wants = |p: &Part| p.game.shade.is_none() && p.smooth_crease.is_none() && is_bevelled(p);
    if !asset.parts.iter().any(wants) {
        return None;
    }
    fn mark(p: &Part) -> Part {
        let mut out = p.clone();
        out.game.shade = Some(ShadeMode::Weighted {
            crease: WEIGHTED_DEFAULT_CREASE_DEG,
            auto: true,
        });
        out
    }
    fn walk(node: &SceneNode, wants: &dyn Fn(&Part) -> bool) -> SceneNode {
        match node {
            SceneNode::Part(p) if wants(p) => SceneNode::Part(mark(p)),
            SceneNode::Group(g) => SceneNode::Group(Group {
                name: g.name.clone(),
                children: g.children.iter().map(|c| walk(c, wants)).collect(),
                joint: g.joint.clone(),
                ridge_line: g.ridge_line,
            }),
            other => other.clone(),
        }
    }
    let mut out = asset.clone();
    out.parts = asset
        .parts
        .iter()
        .map(|p| if wants(p) { mark(p) } else { p.clone() })
        .collect();
    out.children = asset.children.iter().map(|c| walk(c, &wants)).collect();
    Some(out)
}

/// Apply a part's shading mode to its built mesh (no-op when the script chose none).
pub fn apply_part_shade(mode: Option<ShadeMode>, mesh: &mut PartMesh) {
    match mode {
        Some(ShadeMode::Weighted { crease, .. }) => {
            apply_weighted_normals(&mut mesh.triangles, crease);
            mesh.is_smooth = true;
            mesh.crease_deg = crease;
        }
        Some(ShadeMode::Flat) => {
            for t in &mut mesh.triangles {
                t.v_normals = [t.normal; 3];
            }
            mesh.is_smooth = false;
            mesh.crease_deg = 0.0;
        }
        _ => {}
    }
}

#[inline]
fn quant(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 1e5).round() as i64,
        (v.y * 1e5).round() as i64,
        (v.z * 1e5).round() as i64,
    )
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

/// Replace the vertex normals of `tris` with face-weighted normals (see the module docs).
pub fn apply_weighted_normals(tris: &mut [Triangle], crease_deg: f64) {
    let n = tris.len();
    if n == 0 {
        return;
    }
    let cos_crease = crease_deg.clamp(0.0, 180.0).to_radians().cos();
    // Coplanar flat regions: triangles joined across shared edges within 0.5 degrees.
    let cos_flat = 0.5_f64.to_radians().cos();
    let keys: Vec<[(i64, i64, i64); 3]> = tris
        .iter()
        .map(|t| [quant(t.v[0]), quant(t.v[1]), quant(t.v[2])])
        .collect();
    let mut edge_map: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<usize>> =
        HashMap::with_capacity(n * 3);
    for (ti, k) in keys.iter().enumerate() {
        for e in 0..3 {
            let a = k[e];
            let b = k[(e + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_map.entry(key).or_default().push(ti);
        }
    }
    let mut parent: Vec<usize> = (0..n).collect();
    let mut edges: Vec<_> = edge_map.into_iter().collect();
    edges.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, list) in &edges {
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let (a, b) = (list[i], list[j]);
                if tris[a].normal.dot(tris[b].normal) > cos_flat {
                    let ra = find(&mut parent, a);
                    let rb = find(&mut parent, b);
                    if ra != rb {
                        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
                        parent[hi] = lo;
                    }
                }
            }
        }
    }
    let mut region_area: HashMap<usize, f64> = HashMap::new();
    let mut region_normal: HashMap<usize, Vec3> = HashMap::new();
    let mut tri_region = vec![0usize; n];
    for ti in 0..n {
        let r = find(&mut parent, ti);
        tri_region[ti] = r;
        let t = &tris[ti];
        let cr = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0]));
        let area = 0.5 * cr.length();
        *region_area.entry(r).or_insert(0.0) += area;
        let acc = region_normal.entry(r).or_insert(Vec3::ZERO);
        *acc = acc.add(cr);
    }
    let region_normal: HashMap<usize, Vec3> = region_normal
        .into_iter()
        .map(|(r, v)| (r, v.normalize()))
        .collect();

    // Vertex -> incident (triangle, corner angle).
    let mut vert_tris: HashMap<(i64, i64, i64), Vec<(usize, f64)>> = HashMap::with_capacity(n);
    for (ti, t) in tris.iter().enumerate() {
        for c in 0..3 {
            let e1 = t.v[(c + 1) % 3].sub(t.v[c]).normalize();
            let e2 = t.v[(c + 2) % 3].sub(t.v[c]).normalize();
            let ang = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-6);
            vert_tris.entry(keys[ti][c]).or_default().push((ti, ang));
        }
    }

    let mut out_normals: Vec<[Vec3; 3]> = vec![[Vec3::ZERO; 3]; n];
    for ti in 0..n {
        let own_n = tris[ti].normal;
        for c in 0..3 {
            let Some(inc) = vert_tris.get(&keys[ti][c]) else {
                out_normals[ti][c] = own_n;
                continue;
            };
            // Regions at this vertex within the crease of this triangle's face.
            let mut regs: Vec<(usize, f64)> = Vec::new();
            for &(oti, ang) in inc {
                let r = tri_region[oti];
                let rn = region_normal[&r];
                if r != tri_region[ti] && own_n.dot(rn) <= cos_crease {
                    continue;
                }
                if let Some(e) = regs.iter_mut().find(|e| e.0 == r) {
                    e.1 += ang;
                } else {
                    regs.push((r, ang));
                }
            }
            let a_max = regs
                .iter()
                .map(|(r, _)| region_area[r])
                .fold(0.0_f64, f64::max);
            let mut acc = Vec3::ZERO;
            if a_max > 0.0 {
                for &(r, ang) in &regs {
                    let rel = region_area[&r] / a_max;
                    let w = rel * rel * rel * rel * ang;
                    acc = acc.add(region_normal[&r].scale(w));
                }
            }
            let len = acc.length();
            out_normals[ti][c] = if len > 1e-12 { acc.scale(1.0 / len) } else { own_n };
        }
    }
    for (t, nn) in tris.iter_mut().zip(out_normals) {
        t.v_normals = nn;
    }
}
