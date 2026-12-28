//! Catmull-Clark subdivision surfaces with sharp/semi-sharp creases (`part.subdivide_smooth`)
//! and quad/polygon cages (`mw.cage`).

use std::collections::{HashMap, HashSet};

use crate::material::MaterialSpec;
use crate::math::{Aabb, Color, Direction, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::rock::quantize_pos;
use crate::scene::{
    validate_finite, validate_name, validate_positive_finite, ChipRole, Group, Part, PartGameMeta,
    PartKind, Primitive, SceneNode, Triangle,
};
use crate::smooth::compute_smooth_normals;
use crate::texture::TextureSpec;
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

/// Maximum Catmull-Clark subdivision levels allowed in one call.
pub const MAX_SUBDIV_LEVELS: usize = 5;
/// Safety cap on output triangles from a single subdivision call.
const MAX_SUBDIV_TRIS: usize = 200_000;

/// One polygon face (triangle, quad, or n-gon) in a `PolyMesh`.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyFace {
    pub verts: Vec<usize>,
    pub color_idx: usize,
    pub texture_idx: Option<usize>,
    pub material_idx: Option<usize>,
    pub uvs: Vec<[f64; 2]>,
    pub vertex_colors: Option<Vec<[f32; 3]>>,
}

/// General polygon/quad mesh with optional per-edge crease sharpnesses.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyMesh {
    pub verts: Vec<Vec3>,
    pub faces: Vec<PolyFace>,
    /// Crease edges stored canonically with `u < v` and sharpness `s > 0` (`INFINITY` = hard).
    pub creases: Vec<((usize, usize), f64)>,
}

impl PolyMesh {
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    pub fn quad_count(&self) -> usize {
        self.faces.iter().filter(|f| f.verts.len() == 4).count()
    }

    pub fn tri_face_count(&self) -> usize {
        self.faces.iter().filter(|f| f.verts.len() == 3).count()
    }

    pub fn quad_ratio(&self) -> f64 {
        if self.faces.is_empty() {
            0.0
        } else {
            (self.quad_count() as f64) / (self.faces.len() as f64)
        }
    }

    pub fn transformed(&self, xform: RigidTransform) -> Self {
        let reflected = xform.is_reflected();
        let verts = self
            .verts
            .iter()
            .map(|&v| xform.transform_point(v))
            .collect();
        let faces = self
            .faces
            .iter()
            .map(|f| {
                let mut nf = f.clone();
                if reflected {
                    nf.verts.reverse();
                    nf.uvs.reverse();
                    if let Some(ref mut vc) = nf.vertex_colors {
                        vc.reverse();
                    }
                }
                nf
            })
            .collect();
        Self {
            verts,
            faces,
            creases: self.creases.clone(),
        }
    }
}

/// Stored quad/polygon cage + triangulated mesh inside `Primitive::Cage`.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyCage {
    pub poly: PolyMesh,
    pub triangles: Vec<Triangle>,
    /// Per-triangle polygon vertex indices `[v0, v1, v2]` into `poly.verts` (1-to-1 with `triangles`).
    pub tri_verts: Vec<[usize; 3]>,
    pub colors: Vec<Color>,
    pub palette_colors: Vec<Color>,
    pub textures: Vec<TextureSpec>,
    pub has_baked_smooth: bool,
    /// Slice 21: stable face/vertex ids kept by `inset`, `extrude`, `bevel`, ... so selections
    /// made before an edit still find their faces and edges after it.
    pub edit: Option<std::sync::Arc<crate::edit::EditTags>>,
    /// Slice 61: pre-subdivided cage-level skin weights (`mw.person`).
    pub cage_skin: Option<std::sync::Arc<crate::person::CageSkinWeights>>,
    /// Slice 61: additive `report["person"]` metadata (`mw.person`).
    pub person_meta: Option<std::sync::Arc<crate::person::PersonReport>>,
    /// Slice 61: shared body point ID per `poly.verts` entry (`_BODY_POINT`), identical across
    /// `anatomy=False` and `anatomy=True` for all non-crotch body points.
    pub body_point_ids: Vec<u32>,
    /// Slice 71 (F1): per-triangle mask (1-to-1 with `triangles`) marking triangles that carry
    /// the canonical head face-map UVs and pack as one seamless UV island (~25% of atlas).
    pub head_tri_mask: Vec<bool>,
}

/// Crease selection rule for `part.subdivide_smooth(levels=..., crease=...)`.
#[derive(Debug, Clone, PartialEq)]
pub enum CreaseRule {
    /// Crease boundary edges of faces pointing along `dir` (or lying on the extremal plane).
    Direction { dir: Direction, sharpness: f64 },
    /// Crease edges lying on the intersection of two extremal planes (e.g. `"top_front"`).
    EdgePair {
        d1: Direction,
        d2: Direction,
        sharpness: f64,
    },
    /// Crease every edge whose dihedral angle >= `min_deg`.
    Angle { min_deg: f64, sharpness: f64 },
    /// Crease every edge of the input cage.
    All { sharpness: f64 },
    /// Crease a specific vertex-index edge `(u, v)`.
    VertexEdge { u: usize, v: usize, sharpness: f64 },
    /// Crease the edge closest to 3D endpoints `(a, b)`.
    PointEdge { a: Vec3, b: Vec3, sharpness: f64 },
}

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

#[inline]
fn map_crease_weight(weight: f64, levels: usize) -> f64 {
    if weight <= 0.0 {
        0.0
    } else if weight >= 0.999 && weight <= 1.001 {
        f64::INFINITY
    } else if weight < 1.0 {
        weight * (levels.max(1) as f64)
    } else if weight >= (levels.max(1) as f64) {
        f64::INFINITY
    } else {
        weight
    }
}

/// Compute outward face normal for a polygon face (Newell's method, robust for quads & n-gons).
pub fn poly_face_normal(verts: &[Vec3], face_verts: &[usize]) -> Vec3 {
    let m = face_verts.len();
    if m < 3 {
        return Vec3::new(0.0, 1.0, 0.0);
    }
    let mut n = Vec3::ZERO;
    for i in 0..m {
        let a = verts[face_verts[i]];
        let b = verts[face_verts[(i + 1) % m]];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    let len = n.length();
    if len > 1e-12 {
        n.scale(1.0 / len)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

/// Triangulate a `PolyMesh` cleanly (quads split on best diagonal, n-gons fan-triangulated)
/// and optionally compute smooth normals respecting hard crease edges.
pub fn triangulate_poly_mesh(
    poly: &PolyMesh,
    smooth: bool,
    crease_deg: f64,
) -> (Vec<Triangle>, Vec<Option<usize>>) {
    let (tris, tri_mats, _) = triangulate_poly_mesh_with_indices(poly, smooth, crease_deg);
    (tris, tri_mats)
}

/// Triangulate a `PolyMesh`, also returning each kept triangle's `[v0, v1, v2]` polygon vertex
/// indices into `poly.verts` (1-to-1 with the returned triangles).
pub fn triangulate_poly_mesh_with_indices(
    poly: &PolyMesh,
    smooth: bool,
    crease_deg: f64,
) -> (Vec<Triangle>, Vec<Option<usize>>, Vec<[usize; 3]>) {
    let (tris, tri_mats, tri_verts, _) =
        triangulate_poly_mesh_with_indices_and_uv_mask(poly, smooth, crease_deg);
    (tris, tri_mats, tri_verts)
}

/// Same as `triangulate_poly_mesh_with_indices`, also returning a per-triangle boolean mask
/// indicating which triangles inherited explicit per-face corner UVs (`!face.uvs.is_empty()`).
pub fn triangulate_poly_mesh_with_indices_and_uv_mask(
    poly: &PolyMesh,
    smooth: bool,
    crease_deg: f64,
) -> (Vec<Triangle>, Vec<Option<usize>>, Vec<[usize; 3]>, Vec<bool>) {
    let mut tris: Vec<Triangle> = Vec::with_capacity(poly.faces.len() * 2);
    let mut tri_mats: Vec<Option<usize>> = Vec::with_capacity(poly.faces.len() * 2);
    let mut tri_verts: Vec<[usize; 3]> = Vec::with_capacity(poly.faces.len() * 2);
    let mut tri_has_uv: Vec<bool> = Vec::with_capacity(poly.faces.len() * 2);
    let mut any_mat = false;

    for face in &poly.faces {
        let m = face.verts.len();
        if m < 3 {
            continue;
        }
        if face.material_idx.is_some() {
            any_mat = true;
        }
        let has_uvs = face.uvs.len() == m;
        let has_vc = face
            .vertex_colors
            .as_ref()
            .is_some_and(|vc| vc.len() == m);

        let mut push_one = |i0: usize, i1: usize, i2: usize| {
            let v0 = face.verts[i0];
            let v1 = face.verts[i1];
            let v2 = face.verts[i2];
            let p0 = poly.verts[v0];
            let p1 = poly.verts[v1];
            let p2 = poly.verts[v2];
            let cross = p1.sub(p0).cross(p2.sub(p0));
            let len = cross.length();
            if len <= 1e-15 {
                return;
            }
            let n = cross.scale(1.0 / len);
            let uv = if has_uvs {
                [face.uvs[i0], face.uvs[i1], face.uvs[i2]]
            } else {
                box_project_tri([p0, p1, p2], n)
            };
            let vc = if has_vc {
                let c = face.vertex_colors.as_ref().unwrap();
                Some([c[i0], c[i1], c[i2]])
            } else {
                None
            };
            tris.push(Triangle {
                v: [p0, p1, p2],
                normal: n,
                v_normals: [n, n, n],
                color_idx: face.color_idx,
                vertex_colors: vc,
                uv,
                texture_idx: face.texture_idx,
                chip_role: ChipRole::None,
            });
            tri_mats.push(face.material_idx);
            tri_verts.push([v0, v1, v2]);
            tri_has_uv.push(has_uvs);
        };

        if m == 3 {
            push_one(0, 1, 2);
        } else if m == 4 {
            let p0 = poly.verts[face.verts[0]];
            let p1 = poly.verts[face.verts[1]];
            let p2 = poly.verts[face.verts[2]];
            let p3 = poly.verts[face.verts[3]];
            let d02 = p2.sub(p0).length_sq();
            let d13 = p3.sub(p1).length_sq();
            let a0 = p1.sub(p0).cross(p2.sub(p0)).length();
            let a1 = p2.sub(p0).cross(p3.sub(p0)).length();
            let b0 = p1.sub(p0).cross(p3.sub(p0)).length();
            let b1 = p2.sub(p1).cross(p3.sub(p1)).length();
            let min_a = a0.min(a1);
            let min_b = b0.min(b1);
            let use_02 = if min_a > 0.25 * min_b && min_b > 0.25 * min_a {
                d02 <= d13
            } else {
                min_a >= min_b
            };
            if use_02 {
                push_one(0, 1, 2);
                push_one(0, 2, 3);
            } else {
                push_one(0, 1, 3);
                push_one(1, 2, 3);
            }
        } else {
            for i in 1..(m - 1) {
                push_one(0, i, i + 1);
            }
        }
    }

    if smooth {
        let hard_edges: HashSet<((i64, i64, i64), (i64, i64, i64))> = poly
            .creases
            .iter()
            .filter(|(_, s)| *s > 0.5)
            .map(|&((u, v), _)| {
                let qu = quantize_pos(poly.verts[u]);
                let qv = quantize_pos(poly.verts[v]);
                if qu < qv {
                    (qu, qv)
                } else {
                    (qv, qu)
                }
            })
            .collect();
        if hard_edges.is_empty() {
            compute_smooth_normals(&mut tris, crease_deg);
        } else {
            compute_smooth_normals_with_hard_edges(&mut tris, crease_deg, &hard_edges);
        }
    }

    if !any_mat {
        tri_mats.clear();
    }
    (tris, tri_mats, tri_verts, tri_has_uv)
}

/// Smooth vertex normals that split across BOTH dihedral angle >= `crease_deg` AND explicit hard
/// crease edges from Catmull-Clark subdivision.
fn compute_smooth_normals_with_hard_edges(
    tris: &mut [Triangle],
    crease_deg: f64,
    hard_edges: &HashSet<((i64, i64, i64), (i64, i64, i64))>,
) {
    if tris.is_empty() {
        return;
    }
    let cos_thresh = crease_deg.clamp(0.0, 180.0).to_radians().cos();

    // Build triangle-to-triangle smooth adjacency (connected across a shared edge iff NOT hard
    // and dihedral < crease_deg).
    let mut edge_to_tris: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<usize>> =
        HashMap::with_capacity(tris.len() * 2);
    let mut vert_to_tris: HashMap<(i64, i64, i64), Vec<(usize, f64)>> =
        HashMap::with_capacity(tris.len());

    for (ti, tri) in tris.iter().enumerate() {
        let qs = [
            quantize_pos(tri.v[0]),
            quantize_pos(tri.v[1]),
            quantize_pos(tri.v[2]),
        ];
        for ci in 0..3 {
            let v = tri.v[ci];
            let e1 = tri.v[(ci + 1) % 3].sub(v).normalize();
            let e2 = tri.v[(ci + 2) % 3].sub(v).normalize();
            let angle = e1.dot(e2).clamp(-1.0, 1.0).acos().max(1e-4);
            vert_to_tris.entry(qs[ci]).or_default().push((ti, angle));
            let a = qs[ci];
            let b = qs[(ci + 1) % 3];
            let ek = if a < b { (a, b) } else { (b, a) };
            edge_to_tris.entry(ek).or_default().push(ti);
        }
    }

    // For each triangle corner, BFS around the vertex through smooth (non-hard) shared edges.
    let face_normals: Vec<Vec3> = tris.iter().map(|t| t.normal).collect();
    let tri_qs: Vec<[(i64, i64, i64); 3]> = tris
        .iter()
        .map(|t| [quantize_pos(t.v[0]), quantize_pos(t.v[1]), quantize_pos(t.v[2])])
        .collect();

    for ti in 0..tris.len() {
        for ci in 0..3 {
            let vq = tri_qs[ti][ci];
            let mut visited: Vec<usize> = vec![ti];
            let mut stack: Vec<usize> = vec![ti];
            while let Some(cur) = stack.pop() {
                // Check the 2 edges of `cur` incident to `vq`.
                let cqs = tri_qs[cur];
                for e in 0..3 {
                    let a = cqs[e];
                    let b = cqs[(e + 1) % 3];
                    if a != vq && b != vq {
                        continue;
                    }
                    let ek = if a < b { (a, b) } else { (b, a) };
                    if hard_edges.contains(&ek) {
                        continue;
                    }
                    if let Some(adj) = edge_to_tris.get(&ek) {
                        for &nb in adj {
                            if !visited.contains(&nb)
                                && face_normals[cur].dot(face_normals[nb]) > cos_thresh
                            {
                                visited.push(nb);
                                stack.push(nb);
                            }
                        }
                    }
                }
            }
            let mut acc = Vec3::ZERO;
            if let Some(inc) = vert_to_tris.get(&vq) {
                for &(oti, w) in inc {
                    if visited.contains(&oti) {
                        acc = acc.add(face_normals[oti].scale(w));
                    }
                }
            }
            let len = acc.length();
            tris[ti].v_normals[ci] = if len > 1e-12 {
                acc.scale(1.0 / len)
            } else {
                face_normals[ti]
            };
        }
    }
}

/// Build a centred quad box cage (`mw.cage(width, height, depth, divisions=(nx, ny, nz), taper=...)`).
#[allow(clippy::too_many_arguments)]
pub fn build_box_cage(
    width: f64,
    height: f64,
    depth: f64,
    divisions: (usize, usize, usize),
    taper: Option<(f64, f64)>,
    color: Color,
    material: Option<MaterialSpec>,
    name: Option<String>,
) -> Result<Part, String> {
    validate_positive_finite("width", width)?;
    validate_positive_finite("height", height)?;
    validate_positive_finite("depth", depth)?;
    let (nx, ny, nz) = divisions;
    if nx == 0 || ny == 0 || nz == 0 || nx > 64 || ny > 64 || nz > 64 {
        return Err(format!(
            "divisions: invalid value ({nx}, {ny}, {nz}); each division count must be in 1..=64"
        ));
    }
    let (tx, tz) = match taper {
        None => (1.0, 1.0),
        Some((sx, sz)) => {
            validate_positive_finite("taper[0]", sx)?;
            validate_positive_finite("taper[1]", sz)?;
            (sx, sz)
        }
    };
    if let Some(ref n) = name {
        validate_name("name", n)?;
    }

    let mut vert_map: HashMap<(usize, usize, usize), usize> = HashMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut get_vert = |ix: usize, iy: usize, iz: usize| -> usize {
        *vert_map.entry((ix, iy, iz)).or_insert_with(|| {
            let fx = (ix as f64) / (nx as f64) - 0.5;
            let fy = (iy as f64) / (ny as f64); // 0 at bottom, 1 at top
            let fz = (iz as f64) / (nz as f64) - 0.5;
            let sx = 1.0 + (tx - 1.0) * fy;
            let sz = 1.0 + (tz - 1.0) * fy;
            let p = Vec3::new(fx * width * sx, (fy - 0.5) * height, fz * depth * sz);
            let id = verts.len();
            verts.push(p);
            id
        })
    };

    let mut faces: Vec<PolyFace> = Vec::with_capacity(2 * (nx * ny + ny * nz + nx * nz));
    let mut push_quad = |v0: usize, v1: usize, v2: usize, v3: usize| {
        faces.push(PolyFace {
            verts: vec![v0, v1, v2, v3],
            color_idx: 0,
            texture_idx: None,
            material_idx: None,
            uvs: Vec::new(),
            vertex_colors: None,
        });
    };

    // Front (+Z: iz = nz): outward +Z -> +X then +Y
    for iy in 0..ny {
        for ix in 0..nx {
            let a = get_vert(ix, iy, nz);
            let b = get_vert(ix + 1, iy, nz);
            let c = get_vert(ix + 1, iy + 1, nz);
            let d = get_vert(ix, iy + 1, nz);
            push_quad(a, b, c, d);
        }
    }
    // Back (-Z: iz = 0): outward -Z -> -X then +Y
    for iy in 0..ny {
        for ix in 0..nx {
            let a = get_vert(ix + 1, iy, 0);
            let b = get_vert(ix, iy, 0);
            let c = get_vert(ix, iy + 1, 0);
            let d = get_vert(ix + 1, iy + 1, 0);
            push_quad(a, b, c, d);
        }
    }
    // Left (+X: ix = nx): outward +X -> -Z then +Y
    for iy in 0..ny {
        for iz in 0..nz {
            let a = get_vert(nx, iy, iz + 1);
            let b = get_vert(nx, iy, iz);
            let c = get_vert(nx, iy + 1, iz);
            let d = get_vert(nx, iy + 1, iz + 1);
            push_quad(a, b, c, d);
        }
    }
    // Right (-X: ix = 0): outward -X -> +Z then +Y
    for iy in 0..ny {
        for iz in 0..nz {
            let a = get_vert(0, iy, iz);
            let b = get_vert(0, iy, iz + 1);
            let c = get_vert(0, iy + 1, iz + 1);
            let d = get_vert(0, iy + 1, iz);
            push_quad(a, b, c, d);
        }
    }
    // Top (+Y: iy = ny): outward +Y -> +X then -Z
    for iz in 0..nz {
        for ix in 0..nx {
            let a = get_vert(ix, ny, iz + 1);
            let b = get_vert(ix + 1, ny, iz + 1);
            let c = get_vert(ix + 1, ny, iz);
            let d = get_vert(ix, ny, iz);
            push_quad(a, b, c, d);
        }
    }
    // Bottom (-Y: iy = 0): outward -Y -> +X then +Z
    for iz in 0..nz {
        for ix in 0..nx {
            let a = get_vert(ix, 0, iz);
            let b = get_vert(ix + 1, 0, iz);
            let c = get_vert(ix + 1, 0, iz + 1);
            let d = get_vert(ix, 0, iz + 1);
            push_quad(a, b, c, d);
        }
    }

    let poly = PolyMesh {
        verts,
        faces,
        creases: Vec::new(),
    };
    let eff_color = material
        .as_ref()
        .map(|m| m.preview_color())
        .unwrap_or(color);
    let (triangles, _, tri_verts) = triangulate_poly_mesh_with_indices(&poly, false, 40.0);
    Ok(part_from_poly_cage(
        PolyCage {
            poly,
            triangles,
            tri_verts,
            colors: vec![eff_color.clone()],
            palette_colors: vec![eff_color.clone()],
            textures: Vec::new(),
            has_baked_smooth: false,
            edit: None,
            cage_skin: None,
            person_meta: None,
            body_point_ids: Vec::new(),
            head_tri_mask: Vec::new(),
        },
        eff_color,
        material,
        None,
        name,
        false,
    ))
}

/// Build an explicit polygon/quad cage (`mw.cage(vertices, faces, ...)`).
pub fn build_custom_cage(
    vertices: Vec<Vec3>,
    raw_faces: Vec<Vec<usize>>,
    color: Color,
    material: Option<MaterialSpec>,
    name: Option<String>,
) -> Result<Part, String> {
    if vertices.len() < 4 {
        return Err(format!(
            "vertices: got {} vertex/vertices; a cage must have at least 4 vertices",
            vertices.len()
        ));
    }
    for (i, v) in vertices.iter().enumerate() {
        if !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite() {
            return Err(format!("vertices[{i}]: coordinates must be finite"));
        }
    }
    if raw_faces.is_empty() {
        return Err("faces: cage must contain at least one face".to_string());
    }
    if let Some(ref n) = name {
        validate_name("name", n)?;
    }

    let nv = vertices.len();
    let mut faces: Vec<PolyFace> = Vec::with_capacity(raw_faces.len());
    for (fi, f) in raw_faces.iter().enumerate() {
        if f.len() < 3 {
            return Err(format!(
                "faces[{fi}]: face has {} vertices; each face must have >= 3 vertices",
                f.len()
            ));
        }
        let mut seen = HashSet::new();
        for &vi in f {
            if vi >= nv {
                return Err(format!(
                    "faces[{fi}]: vertex index {vi} out of range (0..{nv})"
                ));
            }
            if !seen.insert(vi) {
                return Err(format!(
                    "faces[{fi}]: duplicate vertex index {vi} in face"
                ));
            }
        }
        faces.push(PolyFace {
            verts: f.clone(),
            color_idx: 0,
            texture_idx: None,
            material_idx: None,
            uvs: Vec::new(),
            vertex_colors: None,
        });
    }

    let mut poly = PolyMesh {
        verts: vertices,
        faces,
        creases: Vec::new(),
    };

    // If the cage is closed with negative signed volume, auto-flip winding outward.
    let (test_tris, _) = triangulate_poly_mesh(&poly, false, 40.0);
    if crate::rock::is_mesh_watertight(&test_tris) && crate::rock::mesh_signed_volume(&test_tris) < 0.0
    {
        for f in &mut poly.faces {
            f.verts.reverse();
        }
    }

    let eff_color = material
        .as_ref()
        .map(|m| m.preview_color())
        .unwrap_or(color);
    let (triangles, _, tri_verts) = triangulate_poly_mesh_with_indices(&poly, true, 60.0);
    if triangles.is_empty() {
        return Err("cage: produced zero non-degenerate triangles".to_string());
    }
    Ok(part_from_poly_cage(
        PolyCage {
            poly,
            triangles,
            tri_verts,
            colors: vec![eff_color.clone()],
            palette_colors: vec![eff_color.clone()],
            textures: Vec::new(),
            has_baked_smooth: true,
            edit: None,
            cage_skin: None,
            person_meta: None,
            body_point_ids: Vec::new(),
            head_tri_mask: Vec::new(),
        },
        eff_color,
        material,
        Some(60.0),
        name,
        true,
    ))
}

pub(crate) fn part_from_poly_cage(
    cage: PolyCage,
    color: Color,
    material: Option<MaterialSpec>,
    smooth_crease: Option<f64>,
    name: Option<String>,
    needs_general_unwrap: bool,
) -> Part {
    Part {
        name,
        kind: PartKind::Cage,
        primitive: Primitive::Cage(Box::new(cage)),
        color,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::fresh(),
    }
}

/// Extract a clean quad/polygon `PolyMesh` from any `Part` (in world space), reconstructing
/// exact quads for `Box`, `Loft`, `Cage`, and coplanar triangle pairs on arbitrary meshes.
pub fn extract_poly_mesh_from_part(part: &Part) -> (PolyMesh, Vec<Color>, Vec<Color>, Vec<TextureSpec>, Vec<MaterialSpec>) {
    // Fast exact path for Primitive::Cage without deforms.
    if part.deforms.is_empty() {
        if let Primitive::Cage(ref cage) = part.primitive {
            let world_poly = cage.poly.transformed(part.transform);
            let mats = if !part.baked_materials.is_empty() {
                part.baked_materials.clone()
            } else {
                part.material.iter().cloned().collect()
            };
            return (
                world_poly,
                cage.colors.clone(),
                cage.palette_colors.clone(),
                cage.textures.clone(),
                mats,
            );
        }
        // Fast exact 6-quad path for plain Box (with optional taper).
        if let Primitive::Box {
            width,
            height,
            depth,
            taper,
            bevel: None,
            wall: None,
            ..
        } = part.primitive
        {
            if let Ok(box_cage) = build_box_cage(
                width,
                height,
                depth,
                (1, 1, 1),
                Some(taper),
                part.color.clone(),
                part.material.clone(),
                part.name.clone(),
            ) {
                if let Primitive::Cage(cage) = box_cage.primitive {
                    let world_poly = cage.poly.transformed(part.transform);
                    let mats = part.material.iter().cloned().collect();
                    let texs = part.texture.iter().cloned().collect();
                    return (
                        world_poly,
                        vec![part.color.clone()],
                        vec![part.color.clone()],
                        texs,
                        mats,
                    );
                }
            }
        }
        // Fast exact quad-ring path for Loft.
        if let Primitive::Loft {
            ref rings,
            caps,
            ..
        } = part.primitive
        {
            let m = rings.len();
            let sides = rings[0].len();
            let mut verts = Vec::with_capacity(m * sides);
            for r in rings {
                for &p in r {
                    verts.push(part.transform.transform_point(p));
                }
            }
            let reflected = part.transform.is_reflected();
            let mut faces = Vec::with_capacity((m - 1) * sides + 2);
            for i in 0..(m - 1) {
                for k in 0..sides {
                    let k1 = (k + 1) % sides;
                    let mut vs = vec![i * sides + k, i * sides + k1, (i + 1) * sides + k1, (i + 1) * sides + k];
                    if reflected {
                        vs.reverse();
                    }
                    faces.push(PolyFace {
                        verts: vs,
                        color_idx: 0,
                        texture_idx: part.texture.as_ref().map(|_| 0),
                        material_idx: None,
                        uvs: Vec::new(),
                        vertex_colors: None,
                    });
                }
            }
            if caps {
                let mut start_cap: Vec<usize> = (0..sides).rev().collect();
                let mut end_cap: Vec<usize> = (0..sides).map(|k| (m - 1) * sides + k).collect();
                if reflected {
                    start_cap.reverse();
                    end_cap.reverse();
                }
                faces.push(PolyFace {
                    verts: start_cap,
                    color_idx: 0,
                    texture_idx: part.texture.as_ref().map(|_| 0),
                    material_idx: None,
                    uvs: Vec::new(),
                    vertex_colors: None,
                });
                faces.push(PolyFace {
                    verts: end_cap,
                    color_idx: 0,
                    texture_idx: part.texture.as_ref().map(|_| 0),
                    material_idx: None,
                    uvs: Vec::new(),
                    vertex_colors: None,
                });
            }
            let mats = part.material.iter().cloned().collect();
            let texs = part.texture.iter().cloned().collect();
            return (
                PolyMesh {
                    verts,
                    faces,
                    creases: Vec::new(),
                },
                vec![part.color.clone()],
                vec![part.color.clone()],
                texs,
                mats,
            );
        }
    }

    // General path: build triangles, weld coincident vertices, and merge coplanar triangle pairs into quads.
    let label = part
        .name
        .clone()
        .unwrap_or_else(|| part.kind.prefix().to_string());
    let pm = part.build_mesh(label.clone(), label);
    let poly = reconstruct_quads_from_triangles(&pm.triangles, &pm.tri_material);
    (poly, pm.colors, pm.palette_colors, pm.textures, pm.materials)
}

/// Weld triangles and greedily merge coplanar convex pairs sharing a diagonal into quads.
fn reconstruct_quads_from_triangles(tris: &[Triangle], tri_mats: &[Option<usize>]) -> PolyMesh {
    let mut key_to_vid: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(tris.len());
    let mut verts: Vec<Vec3> = Vec::new();
    let mut t_vids: Vec<[usize; 3]> = Vec::with_capacity(tris.len());
    let mut t_orig: Vec<usize> = Vec::with_capacity(tris.len());

    for (ti, tri) in tris.iter().enumerate() {
        let mut vids = [0_usize; 3];
        for k in 0..3 {
            let key = quantize_pos(tri.v[k]);
            let id = *key_to_vid.entry(key).or_insert_with(|| {
                let nid = verts.len();
                verts.push(tri.v[k]);
                nid
            });
            vids[k] = id;
        }
        if vids[0] == vids[1] || vids[1] == vids[2] || vids[2] == vids[0] {
            continue;
        }
        t_vids.push(vids);
        t_orig.push(ti);
    }

    // Build edge -> incident triangle list.
    let mut edge_tris: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(t_vids.len() * 2);
    for (i, vids) in t_vids.iter().enumerate() {
        for e in 0..3 {
            edge_tris
                .entry(canon_edge(vids[e], vids[(e + 1) % 3]))
                .or_default()
                .push(i);
        }
    }

    // Candidate coplanar pairs sorted by longest shared edge (rectangle diagonal).
    let mut cands: Vec<(f64, usize, usize, usize, usize)> = Vec::new();
    for (&(ea, eb), list) in &edge_tris {
        if list.len() != 2 {
            continue;
        }
        let i0 = list[0];
        let i1 = list[1];
        let o0 = t_orig[i0];
        let o1 = t_orig[i1];
        let t0 = &tris[o0];
        let t1 = &tris[o1];
        if t0.color_idx != t1.color_idx || t0.texture_idx != t1.texture_idx {
            continue;
        }
        let m0 = tri_mats.get(o0).copied().flatten();
        let m1 = tri_mats.get(o1).copied().flatten();
        if m0 != m1 {
            continue;
        }
        // Strictly coplanar (< 1.5 deg) so curved faces don't distort unexpectedly.
        if t0.normal.dot(t1.normal) < 0.9996 {
            continue;
        }
        let len_sq = verts[eb].sub(verts[ea]).length_sq();
        cands.push((len_sq, i0, i1, ea, eb));
    }
    cands.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut used = vec![false; t_vids.len()];
    let mut faces: Vec<PolyFace> = Vec::with_capacity(t_vids.len());

    for (_, i0, i1, ea, eb) in cands {
        if used[i0] || used[i1] {
            continue;
        }
        if let Some(quad_vs) = try_merge_tri_pair(&verts, t_vids[i0], t_vids[i1], ea, eb) {
            let o0 = t_orig[i0];
            let t0 = &tris[o0];
            used[i0] = true;
            used[i1] = true;
            faces.push(PolyFace {
                verts: quad_vs.to_vec(),
                color_idx: t0.color_idx,
                texture_idx: t0.texture_idx,
                material_idx: tri_mats.get(o0).copied().flatten(),
                uvs: Vec::new(),
                vertex_colors: None,
            });
        }
    }

    for i in 0..t_vids.len() {
        if !used[i] {
            let o = t_orig[i];
            let t = &tris[o];
            faces.push(PolyFace {
                verts: t_vids[i].to_vec(),
                color_idx: t.color_idx,
                texture_idx: t.texture_idx,
                material_idx: tri_mats.get(o).copied().flatten(),
                uvs: t.uv.to_vec(),
                vertex_colors: t.vertex_colors.map(|c| c.to_vec()),
            });
        }
    }

    PolyMesh {
        verts,
        faces,
        creases: Vec::new(),
    }
}

/// Merge two consistently oriented triangles sharing edge `(ea, eb)` into a strictly convex CCW quad.
pub(crate) fn try_merge_tri_pair(
    verts: &[Vec3],
    v0: [usize; 3],
    v1: [usize; 3],
    ea: usize,
    eb: usize,
) -> Option<[usize; 4]> {
    // Find directed edge position in v0: either (ea -> eb) or (eb -> ea).
    let pos0 = (0..3).find(|&k| {
        (v0[k] == ea && v0[(k + 1) % 3] == eb) || (v0[k] == eb && v0[(k + 1) % 3] == ea)
    })?;
    let a = v0[pos0];
    let b = v0[(pos0 + 1) % 3];
    let c = v0[(pos0 + 2) % 3];

    // v1 must traverse the shared edge in the opposite direction (b -> a).
    let pos1 = (0..3).find(|&k| v1[k] == b && v1[(k + 1) % 3] == a)?;
    let d = v1[(pos1 + 2) % 3];
    if d == c {
        return None;
    }

    // Resulting CCW quad around perimeter: [a, d, b, c]
    // Check: triangle (a, b, c) is CCW, triangle (b, a, d) is CCW -> perimeter a -> d -> b -> c!
    let quad = [a, d, b, c];
    let n_ref = verts[b]
        .sub(verts[a])
        .cross(verts[c].sub(verts[a]))
        .add(verts[a].sub(verts[b]).cross(verts[d].sub(verts[b])));
    if n_ref.length_sq() <= 1e-18 {
        return None;
    }
    let n_unit = n_ref.normalize();
    for k in 0..4 {
        let p_prev = verts[quad[(k + 3) % 4]];
        let p_cur = verts[quad[k]];
        let p_next = verts[quad[(k + 1) % 4]];
        let e1 = p_cur.sub(p_prev);
        let e2 = p_next.sub(p_cur);
        if e1.cross(e2).dot(n_unit) <= 1e-12 {
            return None;
        }
    }
    Some(quad)
}

/// Resolve `CreaseRule`s onto edges of `poly`, returning canonical edge -> sharpness map.
fn resolve_creases(poly: &PolyMesh, rules: &[CreaseRule], levels: usize) -> HashMap<(usize, usize), f64> {
    let mut map: HashMap<(usize, usize), f64> = HashMap::new();
    for &(e, s) in &poly.creases {
        let cur = map.entry(canon_edge(e.0, e.1)).or_insert(0.0);
        *cur = cur.max(s);
    }
    if rules.is_empty() {
        return map;
    }

    let bounds = Aabb::from_points(&poly.verts);
    let (sx, sy, sz) = bounds.size();
    let face_normals: Vec<Vec3> = poly
        .faces
        .iter()
        .map(|f| poly_face_normal(&poly.verts, &f.verts))
        .collect();

    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (fi, f) in poly.faces.iter().enumerate() {
        let m = f.verts.len();
        for k in 0..m {
            let ek = canon_edge(f.verts[k], f.verts[(k + 1) % m]);
            edge_faces.entry(ek).or_default().push(fi);
        }
    }

    let on_dir_plane = |p: Vec3, dir: Direction| -> bool {
        let tol_x = (sx * 0.015).max(1e-4);
        let tol_y = (sy * 0.015).max(1e-4);
        let tol_z = (sz * 0.015).max(1e-4);
        match dir {
            Direction::Up => (p.y - bounds.max.y).abs() <= tol_y,
            Direction::Down => (p.y - bounds.min.y).abs() <= tol_y,
            Direction::Left => (p.x - bounds.max.x).abs() <= tol_x,
            Direction::Right => (p.x - bounds.min.x).abs() <= tol_x,
            Direction::Front => (p.z - bounds.max.z).abs() <= tol_z,
            Direction::Back => (p.z - bounds.min.z).abs() <= tol_z,
        }
    };

    for rule in rules {
        match *rule {
            CreaseRule::Direction { dir, sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s <= 0.0 {
                    continue;
                }
                let dv = dir.unit_vec();
                for (&ek, fis) in &edge_faces {
                    let pa = poly.verts[ek.0];
                    let pb = poly.verts[ek.1];
                    let both_on_plane = on_dir_plane(pa, dir) && on_dir_plane(pb, dir);
                    let boundary_of_dir_face = if fis.len() == 2 {
                        let d0 = face_normals[fis[0]].dot(dv) > 0.55;
                        let d1 = face_normals[fis[1]].dot(dv) > 0.55;
                        d0 != d1
                    } else if fis.len() == 1 {
                        both_on_plane
                    } else {
                        false
                    };
                    if boundary_of_dir_face || (both_on_plane && fis.len() == 2 && face_normals[fis[0]].dot(face_normals[fis[1]]) < 0.85) {
                        let cur = map.entry(ek).or_insert(0.0);
                        *cur = cur.max(s);
                    }
                }
            }
            CreaseRule::EdgePair { d1, d2, sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s <= 0.0 {
                    continue;
                }
                for &ek in edge_faces.keys() {
                    let pa = poly.verts[ek.0];
                    let pb = poly.verts[ek.1];
                    if on_dir_plane(pa, d1)
                        && on_dir_plane(pb, d1)
                        && on_dir_plane(pa, d2)
                        && on_dir_plane(pb, d2)
                    {
                        let cur = map.entry(ek).or_insert(0.0);
                        *cur = cur.max(s);
                    }
                }
            }
            CreaseRule::Angle { min_deg, sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s <= 0.0 {
                    continue;
                }
                let cos_lim = min_deg.clamp(0.0, 180.0).to_radians().cos();
                for (&ek, fis) in &edge_faces {
                    if fis.len() == 2 && face_normals[fis[0]].dot(face_normals[fis[1]]) <= cos_lim {
                        let cur = map.entry(ek).or_insert(0.0);
                        *cur = cur.max(s);
                    }
                }
            }
            CreaseRule::All { sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s <= 0.0 {
                    continue;
                }
                for &ek in edge_faces.keys() {
                    let cur = map.entry(ek).or_insert(0.0);
                    *cur = cur.max(s);
                }
            }
            CreaseRule::VertexEdge { u, v, sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s > 0.0 && u != v {
                    let ek = canon_edge(u, v);
                    if edge_faces.contains_key(&ek) {
                        let cur = map.entry(ek).or_insert(0.0);
                        *cur = cur.max(s);
                    }
                }
            }
            CreaseRule::PointEdge { a, b, sharpness } => {
                let s = map_crease_weight(sharpness, levels);
                if s <= 0.0 {
                    continue;
                }
                let tol = 2e-3;
                for &ek in edge_faces.keys() {
                    let pa = poly.verts[ek.0];
                    let pb = poly.verts[ek.1];
                    let m1 = pa.sub(a).length() <= tol && pb.sub(b).length() <= tol;
                    let m2 = pa.sub(b).length() <= tol && pb.sub(a).length() <= tol;
                    if m1 || m2 {
                        let cur = map.entry(ek).or_insert(0.0);
                        *cur = cur.max(s);
                    }
                }
            }
        }
    }

    map
}

/// Run one iteration of DeRose-Kass-Truong Catmull-Clark subdivision with sharp/semi-sharp creases.
fn catmull_clark_step(
    poly: &PolyMesh,
    crease_map: &HashMap<(usize, usize), f64>,
) -> (PolyMesh, HashMap<(usize, usize), f64>) {
    let nv = poly.verts.len();
    let nf = poly.faces.len();

    // 1. Face points (average of face vertices).
    let mut face_pts: Vec<Vec3> = Vec::with_capacity(nf);
    for f in &poly.faces {
        let mut sum = Vec3::ZERO;
        for &vi in &f.verts {
            sum = sum.add(poly.verts[vi]);
        }
        face_pts.push(sum.scale(1.0 / (f.verts.len() as f64)));
    }

    // 2. Build deterministic edge table & vertex-incident lists.
    let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut edge_faces: Vec<Vec<usize>> = Vec::new();
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); nv];

    for (fi, f) in poly.faces.iter().enumerate() {
        let m = f.verts.len();
        for k in 0..m {
            let u = f.verts[k];
            let v = f.verts[(k + 1) % m];
            vert_faces[u].push(fi);
            let ek = canon_edge(u, v);
            let eid = *edge_to_id.entry(ek).or_insert_with(|| {
                let id = edges.len();
                edges.push(ek);
                edge_faces.push(Vec::new());
                vert_edges[ek.0].push(id);
                vert_edges[ek.1].push(id);
                id
            });
            edge_faces[eid].push(fi);
        }
    }

    // 3. Edge points (DeRose-Kass-Truong crease formula).
    let ne = edges.len();
    let mut edge_pts: Vec<Vec3> = Vec::with_capacity(ne);
    let mut edge_sharp: Vec<f64> = Vec::with_capacity(ne);

    for eid in 0..ne {
        let (u, v) = edges[eid];
        let pu = poly.verts[u];
        let pv = poly.verts[v];
        let mid = pu.add(pv).scale(0.5);
        let is_boundary = edge_faces[eid].len() < 2;
        let s = if is_boundary {
            f64::INFINITY
        } else {
            crease_map.get(&(u, v)).copied().unwrap_or(0.0)
        };
        edge_sharp.push(s);

        let e_pt = if is_boundary || s >= 1.0 {
            mid
        } else {
            let f0 = face_pts[edge_faces[eid][0]];
            let f1 = face_pts[edge_faces[eid][1]];
            let e_smooth = pu.add(pv).add(f0).add(f1).scale(0.25);
            if s <= 0.0 {
                e_smooth
            } else {
                e_smooth.scale(1.0 - s).add(mid.scale(s))
            }
        };
        edge_pts.push(e_pt);
    }

    // 4. Updated vertex points (smooth, dart, crease, corner rules).
    let mut new_verts: Vec<Vec3> = Vec::with_capacity(nv + ne + nf);
    for vi in 0..nv {
        let p = poly.verts[vi];
        let inc_e = &vert_edges[vi];
        let inc_f = &vert_faces[vi];
        let n_val = inc_e.len();
        if n_val == 0 || inc_f.is_empty() {
            new_verts.push(p);
            continue;
        }

        // Smooth Catmull-Clark vertex rule: (F + 2R + (n - 3)P) / n
        let mut f_avg = Vec3::ZERO;
        for &fi in inc_f {
            f_avg = f_avg.add(face_pts[fi]);
        }
        f_avg = f_avg.scale(1.0 / (inc_f.len() as f64));

        let mut r_avg = Vec3::ZERO;
        let mut sharp_nbs: Vec<(Vec3, f64)> = Vec::new();
        for &eid in inc_e {
            let (u, v) = edges[eid];
            let other = if u == vi { v } else { u };
            let po = poly.verts[other];
            r_avg = r_avg.add(p.add(po).scale(0.5));
            let s = edge_sharp[eid];
            if s > 0.0 {
                sharp_nbs.push((po, s));
            }
        }
        r_avg = r_avg.scale(1.0 / (n_val as f64));
        let nf_val = n_val as f64;
        let v_smooth = f_avg
            .add(r_avg.scale(2.0))
            .add(p.scale(nf_val - 3.0))
            .scale(1.0 / nf_val);

        let v_new = match sharp_nbs.len() {
            0 | 1 => v_smooth, // smooth interior or dart vertex
            2 => {
                // Crease vertex: cubic B-spline rule (a + 6*p + b) / 8
                let v_crease = sharp_nbs[0]
                    .0
                    .add(p.scale(6.0))
                    .add(sharp_nbs[1].0)
                    .scale(0.125);
                let s_avg = if sharp_nbs[0].1.is_infinite() && sharp_nbs[1].1.is_infinite() {
                    f64::INFINITY
                } else {
                    0.5 * (sharp_nbs[0].1.min(1.0) + sharp_nbs[1].1.min(1.0))
                };
                if s_avg >= 1.0 {
                    v_crease
                } else {
                    v_smooth.scale(1.0 - s_avg).add(v_crease.scale(s_avg))
                }
            }
            _ => {
                // Corner vertex (3+ sharp/boundary edges): pin to p weighted by mean sharpness
                let all_inf = sharp_nbs.iter().all(|(_, s)| *s >= 1.0);
                if all_inf {
                    p
                } else {
                    let s_avg: f64 = sharp_nbs
                        .iter()
                        .map(|(_, s)| s.min(1.0))
                        .sum::<f64>()
                        / (sharp_nbs.len() as f64);
                    if s_avg >= 1.0 {
                        p
                    } else {
                        v_smooth.scale(1.0 - s_avg).add(p.scale(s_avg))
                    }
                }
            }
        };
        new_verts.push(v_new);
    }

    let edge_base = nv;
    new_verts.extend_from_slice(&edge_pts);
    let face_base = nv + ne;
    new_verts.extend_from_slice(&face_pts);

    // 5. Propagate child edge sharpnesses: child sharpness = max(0, parent_sharpness - 1).
    let mut next_creases: HashMap<(usize, usize), f64> = HashMap::new();
    for eid in 0..ne {
        let s = edge_sharp[eid];
        let next_s = if s.is_infinite() {
            f64::INFINITY
        } else {
            (s - 1.0).max(0.0)
        };
        if next_s > 0.0 {
            let (u, v) = edges[eid];
            let ep = edge_base + eid;
            next_creases.insert(canon_edge(u, ep), next_s);
            next_creases.insert(canon_edge(v, ep), next_s);
        }
    }

    // 6. Emit `m` new quads per original face, interpolating UVs and vertex colours.
    let mut new_faces: Vec<PolyFace> = Vec::with_capacity(nf * 4);
    for (fi, f) in poly.faces.iter().enumerate() {
        let m = f.verts.len();
        let fp = face_base + fi;

        let has_uvs = f.uvs.len() == m;
        let face_uv = if has_uvs {
            let mut u = 0.0;
            let mut v = 0.0;
            for uv in &f.uvs {
                u += uv[0];
                v += uv[1];
            }
            [u / (m as f64), v / (m as f64)]
        } else {
            [0.0, 0.0]
        };

        let face_vc = f.vertex_colors.as_ref().and_then(|vcs| {
            if vcs.len() == m {
                let mut acc = [0.0_f32; 3];
                for c in vcs {
                    acc[0] += c[0];
                    acc[1] += c[1];
                    acc[2] += c[2];
                }
                let inv = 1.0 / (m as f32);
                Some([acc[0] * inv, acc[1] * inv, acc[2] * inv])
            } else {
                None
            }
        });

        for k in 0..m {
            let v_cur = f.verts[k];
            let v_next = f.verts[(k + 1) % m];
            let v_prev = f.verts[(k + m - 1) % m];
            let e_next = edge_base + edge_to_id[&canon_edge(v_cur, v_next)];
            let e_prev = edge_base + edge_to_id[&canon_edge(v_prev, v_cur)];

            let uvs = if has_uvs {
                let uv_c = f.uvs[k];
                let uv_n = f.uvs[(k + 1) % m];
                let uv_p = f.uvs[(k + m - 1) % m];
                vec![
                    uv_c,
                    [0.5 * (uv_c[0] + uv_n[0]), 0.5 * (uv_c[1] + uv_n[1])],
                    face_uv,
                    [0.5 * (uv_p[0] + uv_c[0]), 0.5 * (uv_p[1] + uv_c[1])],
                ]
            } else {
                Vec::new()
            };

            let vertex_colors = face_vc.map(|fvc| {
                let vcs = f.vertex_colors.as_ref().unwrap();
                let cc = vcs[k];
                let cn = vcs[(k + 1) % m];
                let cp = vcs[(k + m - 1) % m];
                vec![
                    cc,
                    [
                        0.5 * (cc[0] + cn[0]),
                        0.5 * (cc[1] + cn[1]),
                        0.5 * (cc[2] + cn[2]),
                    ],
                    fvc,
                    [
                        0.5 * (cp[0] + cc[0]),
                        0.5 * (cp[1] + cc[1]),
                        0.5 * (cp[2] + cc[2]),
                    ],
                ]
            });

            new_faces.push(PolyFace {
                verts: vec![v_cur, e_next, fp, e_prev],
                color_idx: f.color_idx,
                texture_idx: f.texture_idx,
                material_idx: f.material_idx,
                uvs,
                vertex_colors,
            });
        }
    }

    let mut crease_vec: Vec<((usize, usize), f64)> = next_creases
        .iter()
        .map(|(&ek, &s)| (ek, s))
        .collect();
    crease_vec.sort_by_key(|&(ek, _)| ek);

    (
        PolyMesh {
            verts: new_verts,
            faces: new_faces,
            creases: crease_vec,
        },
        next_creases,
    )
}

/// Apply `levels` of Catmull-Clark subdivision with optional crease rules to any `Part`.
pub fn subdivide_smooth_part(
    part: &Part,
    levels: usize,
    rules: &[CreaseRule],
    crease_deg: f64,
) -> Result<Part, String> {
    if levels > MAX_SUBDIV_LEVELS {
        return Err(format!(
            "levels: invalid value {levels}; must be between 0 and {MAX_SUBDIV_LEVELS}"
        ));
    }
    validate_finite("crease_deg", crease_deg)?;
    if !(0.0..=180.0).contains(&crease_deg) {
        return Err(format!(
            "crease_deg: invalid value {crease_deg}; must be in [0, 180]"
        ));
    }
    if levels == 0 {
        return Ok(part.clone());
    }

    let (mut poly, colors, palette_colors, textures, materials) = extract_poly_mesh_from_part(part);
    if poly.faces.is_empty() {
        return Err("subdivide_smooth: part contains no faces to subdivide".to_string());
    }

    // Predict final quad count to guard against runaway memory.
    let mut est_faces: usize = poly.faces.iter().map(|f| f.verts.len()).sum();
    for _ in 1..levels {
        est_faces = est_faces.saturating_mul(4);
    }
    if est_faces.saturating_mul(2) > MAX_SUBDIV_TRIS {
        return Err(format!(
            "subdivide_smooth: {levels} levels would produce ~{} triangles (limit {MAX_SUBDIV_TRIS}); use fewer levels",
            est_faces.saturating_mul(2)
        ));
    }

    let mut crease_map = resolve_creases(&poly, rules, levels);
    for _ in 0..levels {
        let (next_poly, next_map) = catmull_clark_step(&poly, &crease_map);
        poly = next_poly;
        crease_map = next_map;
    }

    let (triangles, tri_mats, tri_verts) = triangulate_poly_mesh_with_indices(&poly, true, crease_deg);
    let primary_color = colors
        .first()
        .cloned()
        .unwrap_or_else(|| part.color.clone());

    let mut out = Part {
        name: part.name.clone(),
        kind: PartKind::Cage,
        primitive: Primitive::Cage(Box::new(PolyCage {
            poly,
            triangles,
            tri_verts,
            colors,
            palette_colors,
            textures,
            has_baked_smooth: true,
            edit: None,
            cage_skin: None,
            person_meta: None,
            body_point_ids: Vec::new(),
            head_tri_mask: Vec::new(),
        })),
        color: primary_color,
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials: if !tri_mats.is_empty() {
            materials
        } else {
            Vec::new()
        },
        baked_tri_materials: tri_mats,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: Some(crease_deg),
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: true,
        is_displaced: part.is_displaced,
        split_volume_ratio: None,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: None,
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: PartGameMeta::fresh(),
    };
    out.game.collision = part.game.collision;
    Ok(out)
}

/// Apply `subdivide_smooth` recursively to every `Part` inside a `Group`.
pub fn subdivide_smooth_group(
    group: &Group,
    levels: usize,
    rules: &[CreaseRule],
    crease_deg: f64,
) -> Result<Group, String> {
    let mut children = Vec::with_capacity(group.children.len());
    for child in &group.children {
        match child {
            SceneNode::Part(p) => {
                children.push(SceneNode::Part(subdivide_smooth_part(
                    p, levels, rules, crease_deg,
                )?));
            }
            SceneNode::Group(g) => {
                children.push(SceneNode::Group(subdivide_smooth_group(
                    g, levels, rules, crease_deg,
                )?));
            }
            other => children.push(other.clone()),
        }
    }
    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}
