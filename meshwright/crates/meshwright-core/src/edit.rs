//! Slice 21: editing parts of a part (box modelling).
//!
//! A part is turned into an [`EditMesh`] (polygons in the part's own space, each face and vertex
//! with a stable id), edited by the operations in `edit_ops.rs` and `edit_bevel.rs`, and turned
//! back into an ordinary part (`PartKind::Cage`) that keeps the ids, so a [`Selection`] made
//! before an edit still finds its faces and edges after it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::material::MaterialSpec;
use crate::math::{Color, Direction, RigidTransform, Vec3};
use crate::scene::{ChipRole, Part, PartGameMeta, PartKind, Primitive, Triangle};
use crate::subdiv::{PolyCage, PolyFace, PolyMesh};
use crate::texture::TextureSpec;
use crate::uv::box_project_tri;

/// Ids and history kept on an edited part (inside its `PolyCage`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditTags {
    pub lineage: u64,
    pub vert_ids: Vec<u64>,
    pub face_ids: Vec<u64>,
    pub next_id: u64,
    /// Faces made or moved by the most recent operation (`part.faces("new")`).
    pub last_new: Vec<u64>,
    /// Face id -> the id of the face it was cut from (loop cuts, knife).
    pub parents: BTreeMap<u64, u64>,
    /// True once `bevel(...)` has run (realistic then shades the part with weighted normals).
    pub bevelled: bool,
    /// Name of the most recent operation, for error messages.
    pub last_op: String,
}

/// One polygon of an [`EditMesh`].
#[derive(Debug, Clone, PartialEq)]
pub struct EFace {
    pub verts: Vec<usize>,
    pub color_idx: usize,
    pub texture_idx: Option<usize>,
    pub material_idx: Option<usize>,
    pub id: u64,
}

/// A polygon mesh in a part's own space, with stable ids.
#[derive(Debug, Clone, PartialEq)]
pub struct EditMesh {
    pub verts: Vec<Vec3>,
    pub vert_ids: Vec<u64>,
    pub faces: Vec<EFace>,
    pub colors: Vec<Color>,
    pub palette_colors: Vec<Color>,
    pub textures: Vec<TextureSpec>,
    pub materials: Vec<MaterialSpec>,
    pub lineage: u64,
    pub next_id: u64,
    pub parents: BTreeMap<u64, u64>,
    pub bevelled: bool,
    pub last_new: Vec<u64>,
    pub last_op: String,
}

pub(crate) fn part_label(part: &Part) -> String {
    part.name
        .clone()
        .unwrap_or_else(|| part.kind.prefix().to_string())
}

#[inline]
fn quant(v: Vec3) -> (i64, i64, i64) {
    (
        (v.x * 1e5).round() as i64,
        (v.y * 1e5).round() as i64,
        (v.z * 1e5).round() as i64,
    )
}

fn mix(h: &mut u64, v: u64) {
    *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    *h ^= *h >> 29;
}

/// Newell normal of a polygon (unit; `up` when degenerate).
pub fn poly_normal(pts: &[Vec3]) -> Vec3 {
    let raw = poly_normal_raw(pts);
    let l = raw.length();
    if l > 1e-15 {
        raw.scale(1.0 / l)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

/// Newell vector (length = twice the polygon's area).
pub fn poly_normal_raw(pts: &[Vec3]) -> Vec3 {
    let m = pts.len();
    let mut n = Vec3::ZERO;
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    n
}

impl EditMesh {
    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_vert(&mut self, p: Vec3) -> usize {
        let id = self.new_id();
        self.verts.push(p);
        self.vert_ids.push(id);
        self.verts.len() - 1
    }

    pub fn face_points(&self, fi: usize) -> Vec<Vec3> {
        self.faces[fi].verts.iter().map(|&v| self.verts[v]).collect()
    }

    pub fn face_normal(&self, fi: usize) -> Vec3 {
        poly_normal(&self.face_points(fi))
    }

    pub fn face_area(&self, fi: usize) -> f64 {
        0.5 * poly_normal_raw(&self.face_points(fi)).length()
    }

    pub fn face_centroid(&self, fi: usize) -> Vec3 {
        let f = &self.faces[fi];
        let mut c = Vec3::ZERO;
        for &v in &f.verts {
            c = c.add(self.verts[v]);
        }
        c.scale(1.0 / f.verts.len().max(1) as f64)
    }

    /// Directed edge (a, b) -> face index using it.
    pub fn directed_edges(&self) -> HashMap<(usize, usize), usize> {
        let mut m = HashMap::with_capacity(self.faces.len() * 4);
        for (fi, f) in self.faces.iter().enumerate() {
            let n = f.verts.len();
            for k in 0..n {
                m.insert((f.verts[k], f.verts[(k + 1) % n]), fi);
            }
        }
        m
    }

    /// Undirected edges (lo, hi) -> faces using them, in a stable order.
    pub fn edge_faces(&self) -> BTreeMap<(usize, usize), Vec<usize>> {
        let mut m: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (fi, f) in self.faces.iter().enumerate() {
            let n = f.verts.len();
            for k in 0..n {
                let a = f.verts[k];
                let b = f.verts[(k + 1) % n];
                let key = if a < b { (a, b) } else { (b, a) };
                m.entry(key).or_default().push(fi);
            }
        }
        m
    }

    /// True when every directed edge has its opposite (a closed, consistently wound surface).
    pub fn is_closed(&self) -> bool {
        let de = self.directed_edges();
        !de.is_empty() && de.keys().all(|&(a, b)| de.contains_key(&(b, a)))
    }

    /// Number of directed edges with no opposite (open boundary edges).
    pub fn open_edge_count(&self) -> usize {
        let de = self.directed_edges();
        de.keys().filter(|&&(a, b)| !de.contains_key(&(b, a))).count()
    }

    /// Intern a material for new faces and return its index.
    pub fn intern_material(&mut self, m: &MaterialSpec) -> usize {
        if let Some(i) = self.materials.iter().position(|x| x == m) {
            return i;
        }
        self.materials.push(m.clone());
        self.materials.len() - 1
    }

    /// True when `fid` or one of its ancestors is in `ids`.
    pub fn descends_from(&self, fid: u64, ids: &BTreeSet<u64>) -> bool {
        let mut cur = fid;
        for _ in 0..10_000 {
            if ids.contains(&cur) {
                return true;
            }
            match self.parents.get(&cur) {
                Some(&p) => cur = p,
                None => return false,
            }
        }
        false
    }

    /// Remove vertices no face uses (keeps order of the rest).
    pub fn compact(&mut self) {
        let mut used = vec![false; self.verts.len()];
        for f in &self.faces {
            for &v in &f.verts {
                used[v] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut remap = vec![usize::MAX; self.verts.len()];
        let mut verts = Vec::new();
        let mut ids = Vec::new();
        for (i, &u) in used.iter().enumerate() {
            if u {
                remap[i] = verts.len();
                verts.push(self.verts[i]);
                ids.push(self.vert_ids[i]);
            }
        }
        for f in &mut self.faces {
            for v in &mut f.verts {
                *v = remap[*v];
            }
        }
        self.verts = verts;
        self.vert_ids = ids;
    }

    /// The mesh of a part, in the part's own space (its `transform` and joint not applied).
    pub fn from_part(part: &Part) -> Result<Self, String> {
        if let Primitive::Cage(ref cage) = part.primitive {
            if part.deforms.is_empty() {
                return Ok(Self::from_cage(part, cage));
            }
        }
        let mut local = part.clone();
        local.transform = RigidTransform::IDENTITY;
        local.joint = None;
        local.game.morphs.clear();
        local.game.shade = None;
        local.soft_covers.clear();
        local.cover_shell = None;
        let label = part_label(part);
        let pm = local.build_base_mesh_with_options(
            label.clone(),
            label,
            None,
            crate::curves::ShadingMode::Flat,
        );
        let mats: Vec<MaterialSpec> = if !pm.materials.is_empty() {
            pm.materials.clone()
        } else {
            Vec::new()
        };
        let tri_mat = |ti: usize| -> Option<usize> {
            if mats.is_empty() {
                None
            } else if pm.tri_material.is_empty() {
                Some(0)
            } else {
                pm.tri_material.get(ti).copied().flatten()
            }
        };
        let (verts, faces) = merge_coplanar(&pm.triangles, &tri_mat);
        if faces.is_empty() {
            return Err(format!(
                "part {:?} has no faces to select or edit",
                part_label(part)
            ));
        }
        let mut em = EditMesh {
            vert_ids: (0..verts.len() as u64).collect(),
            verts,
            faces: Vec::new(),
            colors: pm.colors.clone(),
            palette_colors: pm.palette_colors.clone(),
            textures: pm.textures.clone(),
            materials: mats,
            lineage: 0,
            next_id: 0,
            parents: BTreeMap::new(),
            bevelled: false,
            last_new: Vec::new(),
            last_op: String::new(),
        };
        let nv = em.verts.len() as u64;
        em.faces = faces
            .into_iter()
            .enumerate()
            .map(|(i, mut f)| {
                f.id = nv + i as u64;
                f
            })
            .collect();
        em.next_id = nv + em.faces.len() as u64;
        em.lineage = em.geometry_hash();
        Ok(em)
    }

    fn from_cage(part: &Part, cage: &PolyCage) -> Self {
        let poly = &cage.poly;
        let mats: Vec<MaterialSpec> = if let Some(ref m) = part.material {
            vec![m.clone()]
        } else {
            part.baked_materials.clone()
        };
        let single = part.material.is_some();
        let mut faces: Vec<EFace> = poly
            .faces
            .iter()
            .map(|f| EFace {
                verts: f.verts.clone(),
                color_idx: f.color_idx,
                texture_idx: f.texture_idx,
                material_idx: if single { Some(0) } else { f.material_idx },
                id: 0,
            })
            .collect();
        if let Some(ref tags) = cage.edit {
            if tags.face_ids.len() == faces.len() && tags.vert_ids.len() == poly.verts.len() {
                for (f, &id) in faces.iter_mut().zip(&tags.face_ids) {
                    f.id = id;
                }
                return EditMesh {
                    verts: poly.verts.clone(),
                    vert_ids: tags.vert_ids.clone(),
                    faces,
                    colors: cage.colors.clone(),
                    palette_colors: cage.palette_colors.clone(),
                    textures: cage.textures.clone(),
                    materials: mats,
                    lineage: tags.lineage,
                    next_id: tags.next_id,
                    parents: tags.parents.clone(),
                    bevelled: tags.bevelled,
                    last_new: tags.last_new.clone(),
                    last_op: tags.last_op.clone(),
                };
            }
        }
        let nv = poly.verts.len() as u64;
        for (i, f) in faces.iter_mut().enumerate() {
            f.id = nv + i as u64;
        }
        let mut em = EditMesh {
            verts: poly.verts.clone(),
            vert_ids: (0..nv).collect(),
            next_id: nv + faces.len() as u64,
            faces,
            colors: cage.colors.clone(),
            palette_colors: cage.palette_colors.clone(),
            textures: cage.textures.clone(),
            materials: mats,
            lineage: 0,
            parents: BTreeMap::new(),
            bevelled: false,
            last_new: Vec::new(),
            last_op: String::new(),
        };
        em.lineage = em.geometry_hash();
        em
    }

    pub(crate) fn geometry_hash(&self) -> u64 {
        let mut h = 0x51ce_21ed_0000_0001_u64;
        mix(&mut h, self.verts.len() as u64);
        mix(&mut h, self.faces.len() as u64);
        for v in &self.verts {
            let q = quant(*v);
            mix(&mut h, q.0 as u64);
            mix(&mut h, q.1 as u64);
            mix(&mut h, q.2 as u64);
        }
        for f in &self.faces {
            mix(&mut h, f.verts.len() as u64);
            for &v in &f.verts {
                mix(&mut h, v as u64);
            }
        }
        h
    }

    /// Triangulate every face (ear clipping in the face's plane).
    pub fn triangulate(&self) -> (Vec<Triangle>, Vec<Option<usize>>) {
        let (tris, mats, _) = self.triangulate_with_indices();
        (tris, mats)
    }

    /// Triangulate every face, also returning each kept triangle's `[v0, v1, v2]` polygon vertex
    /// indices into `self.verts` (1-to-1 with the returned triangles).
    pub fn triangulate_with_indices(&self) -> (Vec<Triangle>, Vec<Option<usize>>, Vec<[usize; 3]>) {
        let mut tris = Vec::with_capacity(self.faces.len() * 2);
        let mut mats = Vec::with_capacity(self.faces.len() * 2);
        let mut tri_verts = Vec::with_capacity(self.faces.len() * 2);
        for f in &self.faces {
            let pts: Vec<Vec3> = f.verts.iter().map(|&v| self.verts[v]).collect();
            for [a, b, c] in triangulate_polygon(&pts) {
                let p = [pts[a], pts[b], pts[c]];
                let cr = p[1].sub(p[0]).cross(p[2].sub(p[0]));
                let l = cr.length();
                if l <= 1e-14 {
                    continue;
                }
                let n = cr.scale(1.0 / l);
                tris.push(Triangle {
                    v: p,
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: f.color_idx,
                    vertex_colors: None,
                    uv: box_project_tri(p, n),
                    texture_idx: f.texture_idx,
                    chip_role: ChipRole::None,
                });
                mats.push(f.material_idx);
                tri_verts.push([f.verts[a], f.verts[b], f.verts[c]]);
            }
        }
        (tris, mats, tri_verts)
    }

    /// Turn the edited mesh back into a part, keeping `src`'s name, transform, joint and
    /// surface settings.
    pub fn into_part(mut self, src: &Part, op: &str) -> Result<Part, String> {
        self.compact();
        self.last_op = op.to_string();
        let (triangles, tri_mats, mut tri_verts) = self.triangulate_with_indices();
        if triangles.is_empty() {
            return Err(format!(
                "{op}: the result of editing part {:?} has no faces",
                part_label(src)
            ));
        }
        // Materials: one for all faces -> part material; mixed -> per-triangle materials.
        let distinct: BTreeSet<Option<usize>> = self.faces.iter().map(|f| f.material_idx).collect();
        let (material, baked_materials, baked_tri_materials) = if distinct.len() == 1 {
            match distinct.into_iter().next().flatten() {
                Some(i) => (Some(self.materials[i].clone()), Vec::new(), Vec::new()),
                None => (None, Vec::new(), Vec::new()),
            }
        } else {
            (None, self.materials.clone(), tri_mats)
        };
        // Mixed materials: each face shows its material's colour where styles export by colour
        // (flat, toon), as merge() does for parts of different materials.
        let mut triangles = triangles;
        if material.is_none() && !baked_materials.is_empty() {
            for fi in 0..self.faces.len() {
                let ci = match self.faces[fi].material_idx {
                    Some(mi) => {
                        let c = self.materials[mi].preview_color();
                        for pc in self.materials[mi].palette_colors() {
                            if !self.palette_colors.contains(&pc) {
                                self.palette_colors.push(pc);
                            }
                        }
                        match self.colors.iter().position(|x| *x == c) {
                            Some(i) => i,
                            None => {
                                self.colors.push(c);
                                self.colors.len() - 1
                            }
                        }
                    }
                    None => self.faces[fi].color_idx,
                };
                self.faces[fi].color_idx = ci;
            }
            let (t2, _, tv2) = self.triangulate_with_indices();
            triangles = t2;
            tri_verts = tv2;
        }
        let poly = PolyMesh {
            verts: self.verts.clone(),
            faces: self
                .faces
                .iter()
                .map(|f| PolyFace {
                    verts: f.verts.clone(),
                    color_idx: f.color_idx,
                    texture_idx: f.texture_idx,
                    material_idx: if material.is_some() { None } else { f.material_idx },
                    uvs: Vec::new(),
                    vertex_colors: None,
                })
                .collect(),
            creases: Vec::new(),
        };
        let tags = EditTags {
            lineage: self.lineage,
            vert_ids: self.vert_ids.clone(),
            face_ids: self.faces.iter().map(|f| f.id).collect(),
            next_id: self.next_id,
            last_new: self.last_new.clone(),
            parents: self.parents.clone(),
            bevelled: self.bevelled,
            last_op: self.last_op.clone(),
        };
        let color = self
            .colors
            .first()
            .cloned()
            .unwrap_or_else(|| src.color.clone());
        let mut game = PartGameMeta::fresh();
        game.collision = src.game.collision;
        game.shade = match src.game.shade {
            Some(crate::shade::ShadeMode::Weighted { auto: true, .. }) => None,
            other => other,
        };
        game.morphs = src.game.morphs.clone();
        let colors = std::mem::take(&mut self.colors);
        let palette_colors = std::mem::take(&mut self.palette_colors);
        let textures = std::mem::take(&mut self.textures);
        Ok(Part {
            name: src.name.clone(),
            kind: PartKind::Cage,
            primitive: Primitive::Cage(Box::new(PolyCage {
                poly,
                triangles,
                tri_verts,
                colors,
                palette_colors,
                textures,
                has_baked_smooth: false,
                edit: Some(Arc::new(tags)),
                cage_skin: None,
                person_meta: None,
                body_point_ids: Vec::new(),
                head_tri_mask: Vec::new(),
            })),
            color,
            transform: src.transform,
            joint: src.joint.clone(),
            texture: src.texture.clone(),
            material,
            baked_materials,
            baked_tri_materials,
            from_copy_op: false,
            is_mirrored_copy: src.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: src.smooth_crease,
            skin_binding: src.skin_binding.clone(),
            detail_tag: src.detail_tag,
            outline: src.outline,
            glow: src.glow.clone(),
            needs_general_unwrap: true,
            is_displaced: src.is_displaced,
            split_volume_ratio: None,
            bake_source: None,
            soft_covers: src.soft_covers.clone(),
            cover_shell: src.cover_shell.clone(),
            baked_meta: None,
            decals: src.decals.clone(),
            stains: src.stains.clone(),
            auto_far_budget: None,
            game,
        })
    }

    /// A stand-in part carrying this mesh (and its ids) at `transform`, for selecting on a
    /// selection's snapshot.
    pub fn into_part_for_selection(self, transform: RigidTransform) -> Part {
        let src = Part::new_box(1.0, 1.0, 1.0, Color::parse("#808080").expect("grey"), None, None)
            .expect("unit box");
        let mut p = self.into_part(&src, "select").unwrap_or(src);
        p.transform = transform;
        p
    }

    /// Faces of this mesh selected by `sel` (indices, ascending).
    pub fn resolve_faces(&self, sel: &Selection, op: &str, part: &str) -> Result<Vec<usize>, String> {
        if sel.kind != SelKind::Faces {
            return Err(format!(
                "{op}: expected a face selection (part.faces(...)), got an edge selection ({})",
                sel.label
            ));
        }
        self.check_lineage(sel, op, part)?;
        let out: Vec<usize> = (0..self.faces.len())
            .filter(|&fi| self.descends_from(self.faces[fi].id, &sel.faces))
            .collect();
        if out.is_empty() {
            return Err(format!(
                "{op}: selection {} no longer matches any face of part {part:?} (the faces were \
                 removed by an earlier edit); select again on the part you are editing",
                sel.label
            ));
        }
        Ok(out)
    }

    /// Edges of this mesh selected by `sel`, as vertex index pairs present in some face. An edge
    /// that a later edit split into pieces (loop cut, knife) resolves to all its pieces.
    pub fn resolve_edges(
        &self,
        sel: &Selection,
        op: &str,
        part: &str,
    ) -> Result<Vec<(usize, usize)>, String> {
        if sel.kind != SelKind::Edges {
            return Err(format!(
                "{op}: expected an edge selection (part.edges(...)), got a face selection ({})",
                sel.label
            ));
        }
        self.check_lineage(sel, op, part)?;
        let id_to_v: HashMap<u64, usize> = self
            .vert_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        let ef = self.edge_faces();
        let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
        for &(a, b) in ef.keys() {
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
        }
        let mut out: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut missing = 0usize;
        for &(ia, ib) in &sel.edges {
            let (Some(&a), Some(&b)) = (id_to_v.get(&ia), id_to_v.get(&ib)) else {
                missing += 1;
                continue;
            };
            let key = if a < b { (a, b) } else { (b, a) };
            if ef.contains_key(&key) {
                out.insert(key);
                continue;
            }
            // Pieces: walk from a to b through vertices lying on segment ab.
            let pa = self.verts[a];
            let pb = self.verts[b];
            let ab = pb.sub(pa);
            let len2 = ab.length_sq();
            let on_seg = |p: Vec3| -> Option<f64> {
                if len2 <= 1e-18 {
                    return None;
                }
                let t = p.sub(pa).dot(ab) / len2;
                let d = pa.add(ab.scale(t)).sub(p).length();
                if t > -1e-9 && t < 1.0 + 1e-9 && d < 1e-6 {
                    Some(t)
                } else {
                    None
                }
            };
            let mut cur = a;
            let mut cur_t = 0.0;
            let mut chain = Vec::new();
            let mut ok = false;
            for _ in 0..self.verts.len() {
                let next = adj
                    .get(&cur)
                    .into_iter()
                    .flatten()
                    .filter_map(|&n| on_seg(self.verts[n]).filter(|&t| t > cur_t + 1e-9).map(|t| (t, n)))
                    .min_by(|x, y| x.0.total_cmp(&y.0));
                let Some((t, n)) = next else { break };
                chain.push(if cur < n { (cur, n) } else { (n, cur) });
                cur = n;
                cur_t = t;
                if n == b {
                    ok = true;
                    break;
                }
            }
            if ok {
                out.extend(chain);
            } else {
                missing += 1;
            }
        }
        if out.is_empty() || missing > 0 {
            return Err(format!(
                "{op}: {missing} of the {} edges in selection {} no longer exist on part {part:?} \
                 (an earlier edit such as bevel or extrude replaced them); select the edges again \
                 on the part you are editing",
                sel.edges.len(),
                sel.label
            ));
        }
        Ok(out.into_iter().collect())
    }

    fn check_lineage(&self, sel: &Selection, op: &str, part: &str) -> Result<(), String> {
        if sel.lineage != self.lineage {
            return Err(format!(
                "{op}: selection {} was made on another part, or before an operation that rebuilt \
                 part {part:?} (such as displace, merge or subdivide_smooth); make the selection \
                 again from the part you are editing",
                sel.label
            ));
        }
        Ok(())
    }
}

/// Weld triangles and merge edge-connected coplanar triangles with the same colour, texture and
/// material into polygons (a region whose boundary is not one simple loop keeps its triangles).
fn merge_coplanar(
    tris: &[Triangle],
    tri_mat: &dyn Fn(usize) -> Option<usize>,
) -> (Vec<Vec3>, Vec<EFace>) {
    let mut key_to_v: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tv: Vec<[usize; 3]> = Vec::new();
    let mut to: Vec<usize> = Vec::new();
    for (ti, t) in tris.iter().enumerate() {
        let mut ids = [0usize; 3];
        for k in 0..3 {
            let q = quant(t.v[k]);
            ids[k] = *key_to_v.entry(q).or_insert_with(|| {
                verts.push(t.v[k]);
                verts.len() - 1
            });
        }
        if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
            continue;
        }
        tv.push(ids);
        to.push(ti);
    }
    let n = tv.len();
    let mut de: HashMap<(usize, usize), usize> = HashMap::with_capacity(n * 3);
    for (i, t) in tv.iter().enumerate() {
        for k in 0..3 {
            de.insert((t[k], t[(k + 1) % 3]), i);
        }
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let cos_flat = 0.25_f64.to_radians().cos();
    for i in 0..n {
        for k in 0..3 {
            let (a, b) = (tv[i][k], tv[i][(k + 1) % 3]);
            if let Some(&j) = de.get(&(b, a)) {
                if j <= i {
                    continue;
                }
                let (ti, tj) = (&tris[to[i]], &tris[to[j]]);
                if ti.color_idx != tj.color_idx
                    || ti.texture_idx != tj.texture_idx
                    || tri_mat(to[i]) != tri_mat(to[j])
                    || ti.normal.dot(tj.normal) < cos_flat
                {
                    continue;
                }
                let ri = find(&mut parent, i);
                let rj = find(&mut parent, j);
                if ri != rj {
                    let (lo, hi) = if ri < rj { (ri, rj) } else { (rj, ri) };
                    parent[hi] = lo;
                }
            }
        }
    }
    let mut regions: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        regions.entry(r).or_default().push(i);
    }
    let mut faces = Vec::new();
    for (_, members) in regions {
        let t0 = &tris[to[members[0]]];
        let mk = |vs: Vec<usize>| EFace {
            verts: vs,
            color_idx: t0.color_idx,
            texture_idx: t0.texture_idx,
            material_idx: tri_mat(to[members[0]]),
            id: 0,
        };
        if members.len() == 1 {
            faces.push(mk(tv[members[0]].to_vec()));
            continue;
        }
        let set: HashSet<usize> = members.iter().copied().collect();
        let mut next: HashMap<usize, usize> = HashMap::new();
        let mut simple = true;
        for &i in &members {
            for k in 0..3 {
                let (a, b) = (tv[i][k], tv[i][(k + 1) % 3]);
                let inner = de.get(&(b, a)).is_some_and(|j| set.contains(j));
                if !inner && next.insert(a, b).is_some() {
                    simple = false;
                }
            }
        }
        let mut loop_vs = Vec::new();
        if simple && !next.is_empty() {
            let start = *next.keys().min().unwrap();
            let mut cur = start;
            for _ in 0..=next.len() {
                loop_vs.push(cur);
                cur = next[&cur];
                if cur == start {
                    break;
                }
            }
            if cur != start || loop_vs.len() != next.len() {
                simple = false;
            }
        }
        if simple && loop_vs.len() >= 3 {
            faces.push(mk(loop_vs));
        } else {
            for &i in &members {
                faces.push(mk(tv[i].to_vec()));
            }
        }
    }
    (verts, faces)
}

/// Ear-clip a (possibly concave, roughly planar) polygon; returns index triples.
pub fn triangulate_polygon(pts: &[Vec3]) -> Vec<[usize; 3]> {
    let m = pts.len();
    if m < 3 {
        return Vec::new();
    }
    if m == 3 {
        return vec![[0, 1, 2]];
    }
    let n = poly_normal(pts);
    // 2D frame in the polygon's plane.
    let helper = if n.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
    let u = helper.sub(n.scale(helper.dot(n))).normalize();
    let v = n.cross(u);
    let p2: Vec<(f64, f64)> = pts.iter().map(|p| (p.dot(u), p.dot(v))).collect();
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    if m == 4 {
        // Convex quad: shorter diagonal.
        let c: Vec<f64> = (0..4).map(|i| cross(p2[(i + 3) % 4], p2[i], p2[(i + 1) % 4])).collect();
        if c.iter().all(|&x| x > 1e-14) {
            let d02 = pts[2].sub(pts[0]).length_sq();
            let d13 = pts[3].sub(pts[1]).length_sq();
            return if d02 <= d13 * (1.0 + 1e-9) {
                vec![[0, 1, 2], [0, 2, 3]]
            } else {
                vec![[0, 1, 3], [1, 2, 3]]
            };
        }
    }
    let mut idx: Vec<usize> = (0..m).collect();
    let mut out = Vec::with_capacity(m - 2);
    let scale2 = {
        let mut mx = 0.0_f64;
        for p in &p2 {
            mx = mx.max(p.0.abs()).max(p.1.abs());
        }
        (mx * mx).max(1e-12)
    };
    let eps = 1e-12 * scale2;
    while idx.len() > 3 {
        let k = idx.len();
        let mut clipped = false;
        for i in 0..k {
            let (ia, ib, ic) = (idx[(i + k - 1) % k], idx[i], idx[(i + 1) % k]);
            let (a, b, c) = (p2[ia], p2[ib], p2[ic]);
            if cross(a, b, c) <= eps {
                continue;
            }
            let mut inside = false;
            for &j in &idx {
                if j == ia || j == ib || j == ic {
                    continue;
                }
                let p = p2[j];
                if p == a || p == b || p == c {
                    continue;
                }
                if cross(a, b, p) >= -eps && cross(b, c, p) >= -eps && cross(c, a, p) >= -eps {
                    inside = true;
                    break;
                }
            }
            if inside {
                continue;
            }
            out.push([ia, ib, ic]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate leftovers (collinear runs): drop a flat vertex, else fan the rest.
            let k = idx.len();
            if let Some(i) = (0..k).find(|&i| {
                cross(p2[idx[(i + k - 1) % k]], p2[idx[i]], p2[idx[(i + 1) % k]]).abs() <= eps
            }) {
                idx.remove(i);
                continue;
            }
            for i in 1..(k - 1) {
                out.push([idx[0], idx[i], idx[i + 1]]);
            }
            return out;
        }
    }
    out.push([idx[0], idx[1], idx[2]]);
    out
}

// ---------------------------------------------------------------------------------------------
// Selections
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelKind {
    Faces,
    Edges,
}

/// The part a selection was made on, as it was then (for `along(...)` and error messages).
#[derive(Debug, Clone, PartialEq)]
pub struct SelSource {
    pub mesh: EditMesh,
    pub transform: RigidTransform,
    pub part_name: String,
}

/// A set of faces or edges of a part, chosen by rule and kept by id.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub kind: SelKind,
    pub lineage: u64,
    pub faces: BTreeSet<u64>,
    /// Edges as (vertex id, vertex id), smaller first.
    pub edges: BTreeSet<(u64, u64)>,
    pub source: Arc<SelSource>,
    pub label: String,
}

impl Selection {
    pub fn len(&self) -> usize {
        match self.kind {
            SelKind::Faces => self.faces.len(),
            SelKind::Edges => self.edges.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check_compatible(&self, other: &Selection, op: &str) -> Result<(), String> {
        if self.kind != other.kind {
            return Err(format!(
                "selection {op}: cannot combine a face selection with an edge selection ({} {op} {})",
                self.label, other.label
            ));
        }
        if self.lineage != other.lineage {
            return Err(format!(
                "selection {op}: {} and {} were made on different parts (or before and after an \
                 operation that rebuilt the part); combine selections of the same part",
                self.label, other.label
            ));
        }
        Ok(())
    }

    pub fn union(&self, other: &Selection) -> Result<Selection, String> {
        self.check_compatible(other, "|")?;
        let mut out = self.clone();
        out.faces.extend(other.faces.iter().copied());
        out.edges.extend(other.edges.iter().copied());
        out.label = format!("({} | {})", self.label, other.label);
        Ok(out)
    }

    pub fn difference(&self, other: &Selection) -> Result<Selection, String> {
        self.check_compatible(other, "-")?;
        let mut out = self.clone();
        out.faces = self.faces.difference(&other.faces).copied().collect();
        out.edges = self.edges.difference(&other.edges).copied().collect();
        out.label = format!("({} - {})", self.label, other.label);
        Ok(out)
    }

    pub fn intersection(&self, other: &Selection) -> Result<Selection, String> {
        self.check_compatible(other, "&")?;
        let mut out = self.clone();
        out.faces = self.faces.intersection(&other.faces).copied().collect();
        out.edges = self.edges.intersection(&other.edges).copied().collect();
        out.label = format!("({} & {})", self.label, other.label);
        Ok(out)
    }

    /// World-space edge segments with the world normals of the faces on each side
    /// (`(a, b, [(face index, normal)])`).
    pub fn world_edges(&self) -> Vec<(Vec3, Vec3, Vec<(usize, Vec3)>)> {
        let m = &self.source.mesh;
        let t = self.source.transform;
        let id_to_v: HashMap<u64, usize> =
            m.vert_ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let ef = m.edge_faces();
        let mut out = Vec::new();
        for &(ia, ib) in &self.edges {
            let (Some(&a), Some(&b)) = (id_to_v.get(&ia), id_to_v.get(&ib)) else { continue };
            let key = if a < b { (a, b) } else { (b, a) };
            let faces = ef
                .get(&key)
                .map(|fs| fs.iter().map(|&f| (f, t.transform_normal(m.face_normal(f)).normalize())).collect())
                .unwrap_or_default();
            out.push((t.transform_point(m.verts[a]), t.transform_point(m.verts[b]), faces));
        }
        out
    }
}

/// What `edges(on=...)` restricts to.
#[derive(Debug, Clone)]
pub enum OnSpec {
    Named(String),
    Faces(Selection),
}

fn snapshot(part: &Part) -> Result<Arc<SelSource>, String> {
    Ok(Arc::new(SelSource {
        mesh: EditMesh::from_part(part)?,
        transform: part.transform,
        part_name: part_label(part),
    }))
}

fn named_dir(name: &str) -> Option<Vec3> {
    let d = match name {
        "top" | "up" => Direction::Up,
        "bottom" | "down" => Direction::Down,
        "left" => Direction::Left,
        "right" => Direction::Right,
        "front" => Direction::Front,
        "back" => Direction::Back,
        _ => return None,
    };
    Some(d.unit_vec())
}

const FACE_NAMES: &str = "'top', 'bottom', 'front', 'back', 'left', 'right', 'sides', 'all' or 'new'";

/// Faces of `m` (world transform `t`) matching a named face.
fn named_faces(m: &EditMesh, t: RigidTransform, name: &str) -> Result<BTreeSet<u64>, String> {
    let lname = name.trim().to_ascii_lowercase();
    let mut out = BTreeSet::new();
    match lname.as_str() {
        "all" => {
            out.extend(m.faces.iter().map(|f| f.id));
        }
        "new" => {
            let ids: BTreeSet<u64> = m.last_new.iter().copied().collect();
            for f in &m.faces {
                if ids.contains(&f.id) {
                    out.insert(f.id);
                }
            }
        }
        "side" | "sides" => {
            for (fi, f) in m.faces.iter().enumerate() {
                let n = t.transform_normal(m.face_normal(fi)).normalize();
                if n.y.abs() < 30.0_f64.to_radians().sin() {
                    out.insert(f.id);
                }
            }
        }
        other => {
            let Some(dir) = named_dir(other) else {
                return Err(format!("faces: unknown face name {name:?}; expected {FACE_NAMES}"));
            };
            let world: Vec<Vec3> = m.verts.iter().map(|&v| t.transform_point(v)).collect();
            let max_p = world.iter().map(|p| p.dot(dir)).fold(f64::NEG_INFINITY, f64::max);
            let min_p = world.iter().map(|p| p.dot(dir)).fold(f64::INFINITY, f64::min);
            let tol = 1e-4 + 1e-3 * (max_p - min_p);
            let cos45 = 45.0_f64.to_radians().cos();
            for (fi, f) in m.faces.iter().enumerate() {
                let n = t.transform_normal(m.face_normal(fi)).normalize();
                if n.dot(dir) < cos45 {
                    continue;
                }
                if f.verts.iter().all(|&v| world[v].dot(dir) >= max_p - tol) {
                    out.insert(f.id);
                }
            }
        }
    }
    Ok(out)
}

/// `part.faces(name, facing=, within=)`.
pub fn select_faces(
    part: &Part,
    name: Option<&str>,
    facing: Option<Direction>,
    within: f64,
) -> Result<Selection, String> {
    if !within.is_finite() || !(0.0..=180.0).contains(&within) {
        return Err(format!("within: invalid value {within}; must be between 0 and 180 degrees"));
    }
    let src = snapshot(part)?;
    let m = &src.mesh;
    let t = src.transform;
    let mut ids: BTreeSet<u64> = m.faces.iter().map(|f| f.id).collect();
    let mut label = String::from("faces(");
    if let Some(nm) = name {
        ids = named_faces(m, t, nm)?;
        label.push_str(&format!("{nm:?}"));
    }
    if let Some(d) = facing {
        let dir = d.unit_vec();
        let cosw = within.to_radians().cos();
        let keep: BTreeSet<u64> = m
            .faces
            .iter()
            .enumerate()
            .filter(|(fi, _)| t.transform_normal(m.face_normal(*fi)).normalize().dot(dir) >= cosw - 1e-12)
            .map(|(_, f)| f.id)
            .collect();
        ids = ids.intersection(&keep).copied().collect();
        if name.is_some() {
            label.push_str(", ");
        }
        label.push_str(&format!("facing={:?}", Direction::name_from_unit_vec(dir).unwrap_or("?")));
        if (within - 30.0).abs() > 1e-9 {
            label.push_str(&format!(", within={within}"));
        }
    }
    label.push(')');
    if ids.is_empty() {
        let what = if name.map(|n| n.trim().eq_ignore_ascii_case("new")).unwrap_or(false) {
            format!(
                "the last operation on part {:?} made no faces (faces(\"new\") picks the faces \
                 made or moved by the most recent inset, extrude, bevel, loop_cut, knife or \
                 solidify)",
                src.part_name
            )
        } else {
            format!("no face of part {:?} matches", src.part_name)
        };
        return Err(format!("{label}: {what}"));
    }
    Ok(Selection {
        kind: SelKind::Faces,
        lineage: m.lineage,
        faces: ids,
        edges: BTreeSet::new(),
        source: src.clone(),
        label,
    })
}

/// `part.edges(sharper=, on=, along=, loop=)`.
pub fn select_edges(
    part: &Part,
    sharper: Option<f64>,
    on: Option<&OnSpec>,
    along: Option<Direction>,
    loop_index: Option<i64>,
) -> Result<Selection, String> {
    let src = snapshot(part)?;
    let m = &src.mesh;
    let t = src.transform;
    let ef = m.edge_faces();
    let mut keys: Vec<(usize, usize)> = ef.keys().copied().collect();
    let mut label_parts: Vec<String> = Vec::new();
    if let Some(deg) = sharper {
        if !deg.is_finite() || !(0.0..180.0).contains(&deg) {
            return Err(format!("sharper: invalid value {deg}; must be between 0 and 180 degrees"));
        }
        let c = deg.to_radians().cos();
        keys.retain(|k| {
            let fs = &ef[k];
            fs.len() == 2 && m.face_normal(fs[0]).dot(m.face_normal(fs[1])) < c
        });
        label_parts.push(format!("sharper={deg}"));
    }
    if let Some(spec) = on {
        let face_ids: BTreeSet<u64> = match spec {
            OnSpec::Named(nm) => {
                label_parts.push(format!("on={nm:?}"));
                named_faces(m, t, nm)?
            }
            OnSpec::Faces(sel) => {
                if sel.kind != SelKind::Faces {
                    return Err("on: expected a face name or a face selection, got an edge selection".into());
                }
                if sel.lineage != m.lineage {
                    return Err(format!(
                        "on: selection {} was made on another part (or before an operation that \
                         rebuilt this one); select again on this part",
                        sel.label
                    ));
                }
                label_parts.push(format!("on={}", sel.label));
                sel.faces.clone()
            }
        };
        let in_set: Vec<bool> = m.faces.iter().map(|f| m.descends_from(f.id, &face_ids)).collect();
        keys.retain(|k| ef[k].iter().any(|&f| in_set[f]));
    }
    if let Some(d) = along {
        let dir = d.unit_vec();
        let c = 10.0_f64.to_radians().cos();
        keys.retain(|&(a, b)| {
            let e = t.transform_point(m.verts[b]).sub(t.transform_point(m.verts[a])).normalize();
            e.dot(dir).abs() >= c
        });
        label_parts.push(format!("along={:?}", Direction::name_from_unit_vec(dir).unwrap_or("?")));
    }
    if let Some(li) = loop_index {
        let mut loops = ring_loops(m, t);
        if loops.is_empty() {
            // Lofts between unevenly scaled sections keep their (non-planar) quads as triangle
            // pairs: look for loops with each pair read as the quad it came from.
            loops = ring_loops(&quad_view(m), t);
        }
        if loops.is_empty() {
            return Err(format!(
                "edges(loop={li}): part {:?} has no closed edge loops (loops run round lathes, \
                 cylinders, lofts and loop cuts)",
                src.part_name
            ));
        }
        let n = loops.len() as i64;
        let idx = if li < 0 { n + li } else { li };
        if idx < 0 || idx >= n {
            return Err(format!(
                "edges(loop={li}): part {:?} has {n} edge loops; use 0..{} (or -1 for the last)",
                src.part_name,
                n - 1
            ));
        }
        let set: BTreeSet<(usize, usize)> = loops[idx as usize].iter().copied().collect();
        keys.retain(|k| set.contains(k));
        label_parts.push(format!("loop={li}"));
    }
    let label = format!("edges({})", label_parts.join(", "));
    if keys.is_empty() {
        return Err(format!("{label}: no edge of part {:?} matches", src.part_name));
    }
    let edges: BTreeSet<(u64, u64)> = keys
        .iter()
        .map(|&(a, b)| {
            let (ia, ib) = (m.vert_ids[a], m.vert_ids[b]);
            if ia < ib { (ia, ib) } else { (ib, ia) }
        })
        .collect();
    Ok(Selection {
        kind: SelKind::Edges,
        lineage: m.lineage,
        faces: BTreeSet::new(),
        edges,
        source: src.clone(),
        label,
    })
}

/// A copy of `m` in which two triangles sharing the longest edge of both (the diagonal of the
/// quad they were split from) are one quad. Used only to find edge loops; vertex indices are kept.
fn quad_view(m: &EditMesh) -> EditMesh {
    // Every pair of triangles sharing an edge is a candidate quad, scored by how far its corners
    // are from right angles; the best-scoring convex pairs are taken first (ties by index).
    let ef = m.edge_faces();
    let quad_of = |fi: usize, g: usize, a: usize, b: usize| -> Vec<usize> {
        // Quad a -> (opposite in g) -> b -> (opposite in fi), keeping fi's winding.
        let f = &m.faces[fi];
        let opp_f = *f.verts.iter().find(|&&x| x != a && x != b).unwrap();
        let opp_g = *m.faces[g].verts.iter().find(|&&x| x != a && x != b).unwrap();
        let i = f.verts.iter().position(|&x| x == a).unwrap();
        if f.verts[(i + 1) % 3] == b {
            vec![a, opp_g, b, opp_f]
        } else {
            vec![b, opp_g, a, opp_f]
        }
    };
    let mut cands: Vec<(f64, usize, usize, usize, usize)> = Vec::new();
    for (&(a, b), fs) in &ef {
        if fs.len() != 2 {
            continue;
        }
        let (fi, g) = (fs[0].min(fs[1]), fs[0].max(fs[1]));
        if fi == g || m.faces[fi].verts.len() != 3 || m.faces[g].verts.len() != 3 {
            continue;
        }
        let q = quad_of(fi, g, a, b);
        let p: Vec<Vec3> = q.iter().map(|&i| m.verts[i]).collect();
        let n = p[1].sub(p[0]).cross(p[3].sub(p[0])).add(p[3].sub(p[2]).cross(p[1].sub(p[2])));
        let mut score = 0.0;
        let mut convex = true;
        for k in 0..4 {
            let e1 = p[(k + 1) % 4].sub(p[k]);
            let e0 = p[(k + 3) % 4].sub(p[k]);
            let (l1, l0) = (e1.length(), e0.length());
            if l1 < 1e-12 || l0 < 1e-12 {
                convex = false;
                break;
            }
            if e1.cross(e0).dot(n) <= 0.0 {
                convex = false;
                break;
            }
            score += (e1.dot(e0) / (l1 * l0)).abs();
        }
        if convex && score < 2.0 {
            cands.push((score, fi, g, a, b));
        }
    }
    cands.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let mut used = vec![false; m.faces.len()];
    let mut quads: Vec<Option<Vec<usize>>> = vec![None; m.faces.len()];
    for &(_, fi, g, a, b) in &cands {
        if used[fi] || used[g] {
            continue;
        }
        used[fi] = true;
        used[g] = true;
        quads[fi] = Some(quad_of(fi, g, a, b));
    }
    let mut faces: Vec<EFace> = Vec::with_capacity(m.faces.len());
    for (fi, f) in m.faces.iter().enumerate() {
        if let Some(q) = quads[fi].take() {
            faces.push(EFace { verts: q, ..f.clone() });
        } else if !used[fi] {
            faces.push(f.clone());
        }
    }
    EditMesh { faces, ..m.clone() }
}

/// Closed edge loops running round the part (rings of lathes, cylinders, lofts and loop cuts),
/// ordered from the lowest (or first) ring to the last.
pub fn ring_loops(m: &EditMesh, t: RigidTransform) -> Vec<Vec<(usize, usize)>> {
    let ef = m.edge_faces();
    let mut vert_edges: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &k in ef.keys() {
        vert_edges.entry(k.0).or_default().push(k);
        vert_edges.entry(k.1).or_default().push(k);
    }
    let shares_face = |e1: (usize, usize), e2: (usize, usize)| -> Vec<usize> {
        let f1 = &ef[&e1];
        ef[&e2].iter().copied().filter(|f| f1.contains(f)).collect()
    };
    let mut seen_loops: BTreeSet<Vec<(usize, usize)>> = BTreeSet::new();
    let mut loops: Vec<Vec<(usize, usize)>> = Vec::new();
    for &start in ef.keys() {
        if ef[&start].len() != 2 {
            continue;
        }
        let mut path = vec![start];
        let mut prev = start;
        let mut at = start.1;
        let mut closed = false;
        for _ in 0..ef.len() {
            let inc = &vert_edges[&at];
            let next = if inc.len() == 4 {
                let cands: Vec<_> = inc
                    .iter()
                    .copied()
                    .filter(|&e| e != prev && shares_face(e, prev).is_empty())
                    .collect();
                if cands.len() == 1 { Some(cands[0]) } else { None }
            } else if inc.len() == 3 {
                // Continue along a cap rim: the edge sharing an n-gon (> 4 sides) with `prev`.
                let cands: Vec<_> = inc
                    .iter()
                    .copied()
                    .filter(|&e| {
                        e != prev
                            && shares_face(e, prev).iter().any(|&f| m.faces[f].verts.len() > 4)
                    })
                    .collect();
                if cands.len() == 1 { Some(cands[0]) } else { None }
            } else {
                None
            };
            let Some(e) = next else { break };
            if ef[&e].len() != 2 {
                break;
            }
            if e == start {
                closed = true;
                break;
            }
            if path.contains(&e) {
                break;
            }
            at = if e.0 == at { e.1 } else { e.0 };
            prev = e;
            path.push(e);
        }
        if closed && path.len() >= 3 {
            let mut key = path.clone();
            key.sort();
            if seen_loops.insert(key) {
                loops.push(path);
            }
        }
    }
    if loops.is_empty() {
        return loops;
    }
    // Order: walk the chain of loops joined by faces, from the end with the lowest centroid.
    let centroid = |l: &Vec<(usize, usize)>| -> Vec3 {
        let mut c = Vec3::ZERO;
        for &(a, _) in l {
            c = c.add(t.transform_point(m.verts[a]));
        }
        c.scale(1.0 / l.len() as f64)
    };
    let cents: Vec<Vec3> = loops.iter().map(centroid).collect();
    let loop_faces: Vec<BTreeSet<usize>> = loops
        .iter()
        .map(|l| l.iter().flat_map(|k| ef[k].iter().copied()).collect())
        .collect();
    let nl = loops.len();
    let mut adj = vec![Vec::new(); nl];
    for i in 0..nl {
        for j in (i + 1)..nl {
            if loop_faces[i].intersection(&loop_faces[j]).next().is_some() {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    let lower = |a: usize, b: usize| -> std::cmp::Ordering {
        let (ca, cb) = (cents[a], cents[b]);
        ca.y.total_cmp(&cb.y)
            .then(ca.z.total_cmp(&cb.z))
            .then(ca.x.total_cmp(&cb.x))
    };
    let is_path = adj.iter().all(|a| a.len() <= 2) && adj.iter().filter(|a| a.len() <= 1).count() >= 1;
    let mut order: Vec<usize> = Vec::with_capacity(nl);
    let mut used = vec![false; nl];
    if is_path {
        while order.len() < nl {
            let start = (0..nl)
                .filter(|&i| !used[i] && adj[i].iter().filter(|&&j| !used[j]).count() <= 1)
                .min_by(|&a, &b| lower(a, b))
                .or_else(|| (0..nl).filter(|&i| !used[i]).min_by(|&a, &b| lower(a, b)));
            let Some(mut cur) = start else { break };
            loop {
                used[cur] = true;
                order.push(cur);
                match adj[cur].iter().copied().find(|&j| !used[j]) {
                    Some(nx) => cur = nx,
                    None => break,
                }
            }
        }
    } else {
        order = (0..nl).collect();
        order.sort_by(|&a, &b| lower(a, b));
    }
    order
        .into_iter()
        .map(|i| {
            let mut l = loops[i].clone();
            for e in &mut l {
                if e.0 > e.1 {
                    *e = (e.1, e.0);
                }
            }
            l
        })
        .collect()
}
