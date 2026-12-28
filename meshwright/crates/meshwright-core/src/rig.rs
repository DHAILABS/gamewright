use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use crate::math::{clean_zero, clean_zero_f32, Aabb, Mat3, RigidTransform, Vec3};
use crate::scene::{
    validate_finite, validate_name, validate_positive_finite, ChipRole, PartMesh, SceneMesh,
    Triangle,
};

/// An immutable rest-pose bone running from `head` (rotation pivot) to `tail`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    pub head: Vec3,
    pub tail: Vec3,
    pub parent: Option<String>,
    /// Optional eye gaze clamp `(yaw_max_deg, pitch_up_deg, pitch_down_deg)` (Slice 71 F1).
    pub gaze_clamp: Option<(f64, f64, f64)>,
}

impl Bone {
    pub fn new(
        name: String,
        head: Vec3,
        tail: Vec3,
        parent: Option<String>,
    ) -> Result<Self, String> {
        validate_name("name", &name)?;
        validate_vec3("head", head)?;
        validate_vec3("tail", tail)?;
        let len = tail.sub(head).length();
        if len <= 1e-6 {
            return Err(format!(
                "bone {name:?}: head and tail are identical or too close (length {len} m); bone length must be > 1e-6 m"
            ));
        }
        if let Some(ref p) = parent {
            validate_name("parent", p)?;
            if p == &name {
                return Err(format!("bone {name:?}: cannot be its own parent"));
            }
        }
        Ok(Self {
            name,
            head,
            tail,
            parent,
            gaze_clamp: None,
        })
    }

    /// Attach a per-socket eye gaze rotation clamp in degrees `(yaw_max, pitch_up, pitch_down)`.
    pub fn with_gaze_clamp(
        mut self,
        yaw_deg: f64,
        pitch_up_deg: f64,
        pitch_down_deg: f64,
    ) -> Result<Self, String> {
        for (label, v) in [
            ("yaw_deg", yaw_deg),
            ("pitch_up_deg", pitch_up_deg),
            ("pitch_down_deg", pitch_down_deg),
        ] {
            validate_finite(label, v)?;
            if !(0.0..=89.0).contains(&v) {
                return Err(format!("gaze_clamp.{label}: expected 0..=89 degrees, got {v}"));
            }
        }
        self.gaze_clamp = Some((yaw_deg, pitch_up_deg, pitch_down_deg));
        Ok(self)
    }

    /// Return the rest-pose point at `fraction` along the bone (0 = head, 1 = tail).
    pub fn at(&self, fraction: f64) -> Result<Vec3, String> {
        validate_finite("fraction", fraction)?;
        Ok(self.head.add(self.tail.sub(self.head).scale(fraction)))
    }

    pub fn length(&self) -> f64 {
        self.tail.sub(self.head).length()
    }
}

/// An immutable bone hierarchy validated in topological order (parents before children).
#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub name: String,
    pub bones: Vec<Bone>,
    pub parent_indices: Vec<Option<usize>>,
    pub root_index: usize,
}

impl Skeleton {
    pub fn new(
        name: String,
        raw_bones: Vec<Bone>,
        root_opt: Option<Bone>,
    ) -> Result<Self, String> {
        validate_name("name", &name)?;
        let mut collected = raw_bones;
        if let Some(ref root_b) = root_opt {
            if !collected.iter().any(|b| b.name == root_b.name) {
                collected.insert(0, root_b.clone());
            } else if let Some(existing) = collected.iter().find(|b| b.name == root_b.name) {
                if existing != root_b {
                    return Err(format!(
                        "skeleton {name:?}: root bone {:?} does not match the bone of the same name in bones",
                        root_b.name
                    ));
                }
            }
        }

        if collected.is_empty() {
            return Err(format!(
                "skeleton {name:?}: must contain at least one Bone"
            ));
        }

        let mut by_name: HashMap<String, usize> = HashMap::with_capacity(collected.len());
        for (idx, b) in collected.iter().enumerate() {
            if b.name == name {
                return Err(format!(
                    "skeleton {name:?}: bone name {:?} collides with skeleton name",
                    b.name
                ));
            }
            if by_name.insert(b.name.clone(), idx).is_some() {
                return Err(format!(
                    "skeleton {name:?}: duplicate bone name {:?}",
                    b.name
                ));
            }
        }

        // Validate parent references exist and detect cycles.
        for b in &collected {
            if let Some(ref pname) = b.parent {
                if !by_name.contains_key(pname) {
                    return Err(format!(
                        "skeleton {name:?}: bone {:?} references parent {:?}, which is not in the skeleton",
                        b.name, pname
                    ));
                }
            }
        }

        // Topological sort (Kahn-style preserving input order among ready bones).
        let n = collected.len();
        let mut in_deg = vec![0_usize; n];
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, b) in collected.iter().enumerate() {
            if let Some(ref pname) = b.parent {
                let p_idx = by_name[pname];
                children[p_idx].push(i);
                in_deg[i] = 1;
            }
        }

        let mut ordered_indices: Vec<usize> = Vec::with_capacity(n);
        let mut placed = vec![false; n];
        loop {
            let mut progressed = false;
            for i in 0..n {
                if !placed[i] && in_deg[i] == 0 {
                    placed[i] = true;
                    ordered_indices.push(i);
                    for &c in &children[i] {
                        in_deg[c] -= 1;
                    }
                    progressed = true;
                    break;
                }
            }
            if ordered_indices.len() == n {
                break;
            }
            if !progressed {
                return Err(format!(
                    "skeleton {name:?}: cyclic bone parent hierarchy detected"
                ));
            }
        }

        let bones: Vec<Bone> = ordered_indices
            .iter()
            .map(|&i| collected[i].clone())
            .collect();
        let mut sorted_index: HashMap<String, usize> = HashMap::with_capacity(n);
        for (i, b) in bones.iter().enumerate() {
            sorted_index.insert(b.name.clone(), i);
        }
        let parent_indices: Vec<Option<usize>> = bones
            .iter()
            .map(|b| b.parent.as_ref().map(|p| sorted_index[p]))
            .collect();

        let root_index = if let Some(ref root_b) = root_opt {
            let ridx = sorted_index[&root_b.name];
            if parent_indices[ridx].is_some() {
                return Err(format!(
                    "skeleton {name:?}: designated root bone {:?} must not have a parent",
                    root_b.name
                ));
            }
            ridx
        } else {
            parent_indices
                .iter()
                .position(|p| p.is_none())
                .ok_or_else(|| format!("skeleton {name:?}: no root bone (a bone with parent=None) found"))?
        };

        Ok(Self {
            name,
            bones,
            parent_indices,
            root_index,
        })
    }

    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    /// Resolve a bone name in a pose: exact match first, else `"root"` aliases `self.root_index`.
    pub fn resolve_pose_bone_index(&self, name: &str) -> Option<usize> {
        if let Some(idx) = self.bone_index(name) {
            return Some(idx);
        }
        if name == "root" {
            return Some(self.root_index);
        }
        None
    }

    pub fn root_bone(&self) -> &Bone {
        &self.bones[self.root_index]
    }

    pub fn bone_names(&self) -> Vec<&str> {
        self.bones.iter().map(|b| b.name.as_str()).collect()
    }

    /// Column-major 4x4 inverse bind matrices for glTF `skin.inverseBindMatrices`.
    /// Because rest-pose bone nodes carry pure translation `H_i` and identity rotation,
    /// `IBM[i]` is pure translation by `-H_i`.
    pub fn inverse_bind_matrices(&self) -> Vec<[f32; 16]> {
        self.bones
            .iter()
            .map(|b| {
                let tx = clean_zero_f32(-b.head.x as f32);
                let ty = clean_zero_f32(-b.head.y as f32);
                let tz = clean_zero_f32(-b.head.z as f32);
                [
                    1.0, 0.0, 0.0, 0.0, // col 0
                    0.0, 1.0, 0.0, 0.0, // col 1
                    0.0, 0.0, 1.0, 0.0, // col 2
                    tx, ty, tz, 1.0, // col 3
                ]
            })
            .collect()
    }
}

/// Cross-section specification for `mw.loft(...)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    pub at: Vec3,
    pub width: f64,
    pub height: f64,
    pub round: f64,
    /// Slice 9c: the named direction the width runs along (`w_along="left"`); None follows the rule
    /// in `loft_axes`.
    pub w_along: Option<Vec3>,
}

impl Section {
    /// Name the direction the width runs along (`"left"`, `"front"`, `"up"`, ...).
    pub fn with_w_along(mut self, dir: &str) -> Result<Self, String> {
        let d = crate::math::Direction::parse_for_arg("w_along", dir)?;
        self.w_along = Some(d.unit_vec());
        Ok(self)
    }

    pub fn new(at: Vec3, width: f64, height: f64, round: f64) -> Result<Self, String> {
        validate_vec3("at", at)?;
        validate_positive_finite("width", width)?;
        validate_positive_finite("height", height)?;
        validate_finite("round", round)?;
        if !(0.0..=1.0).contains(&round) {
            return Err(format!(
                "round: invalid value {round}; must be between 0.0 (chamfered rectangle) and 1.0 (ellipse)"
            ));
        }
        Ok(Self {
            at,
            width,
            height,
            round,
            w_along: None,
        })
    }
}

/// How a Part is attached to a Skeleton.
#[derive(Debug, Clone, PartialEq)]
pub enum SkinBinding {
    /// Rigidly attached to a single bone (100% weight).
    OnBone(String),
    /// Smoothly skinned along an ordered chain of bones with linear blend radius `blend` (m).
    Chain { bones: Vec<String>, blend: f64 },
    /// Smoothly skinned from per-shape SDF bone tags on a `mw.blob(...)` part.
    BlobField(crate::blob::BlobSkinField),
    /// Slice 33: automatic weights over `bones` (bone heat, `auto_skin.rs`). `cards`: a fur, hair
    /// or feather card part grown on such a body, which takes the body's weights.
    Auto { bones: Vec<String>, cards: bool },
}

impl SkinBinding {
    pub fn first_bone(&self) -> &str {
        match self {
            Self::OnBone(b) => b.as_str(),
            Self::Chain { bones, .. } => bones[0].as_str(),
            Self::BlobField(f) => f.bones[0].as_str(),
            Self::Auto { bones, .. } => bones[0].as_str(),
        }
    }

    /// The bones a smooth binding uses (empty for `OnBone`).
    pub fn smooth_bones(&self) -> Vec<String> {
        match self {
            Self::OnBone(_) => Vec::new(),
            Self::Chain { bones, .. } | Self::Auto { bones, .. } => bones.clone(),
            Self::BlobField(f) => f.bones.clone(),
        }
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        match self {
            Self::BlobField(f) => Self::BlobField(f.translate(delta)),
            other => other.clone(),
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        match self {
            Self::BlobField(f) => Self::BlobField(f.rotate_around(axis, degrees, pivot)),
            other => other.clone(),
        }
    }

    pub fn apply_world_transform(&self, world: RigidTransform) -> Self {
        match self {
            Self::BlobField(f) => Self::BlobField(f.apply_world_transform(world)),
            other => other.clone(),
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        match self {
            Self::BlobField(f) => Self::BlobField(f.apply_rigid(mat, pivot, translate)),
            other => other.clone(),
        }
    }

    pub fn reflect(&self, across: crate::math::Direction, at: Vec3) -> Self {
        match self {
            Self::BlobField(f) => Self::BlobField(f.reflect(across, at)),
            other => other.clone(),
        }
    }
}

/// Per-triangle skinning data resolved against a Skeleton's joint index table.
#[derive(Debug, Clone, PartialEq)]
pub struct PartSkinData {
    pub skeleton_index: usize,
    pub binding: SkinBinding,
    /// For each triangle, 3 vertices x 4 bone indices.
    pub tri_joints: Vec<[[u16; 4]; 3]>,
    /// For each triangle, 3 vertices x 4 normalized weights summing to 1.0.
    pub tri_weights: Vec<[[f32; 4]; 3]>,
}

/// Affine 3D skinning matrix `p' = rot * p + translation` (representing `M_global(bone) * IBM(bone)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinMatrix {
    pub linear: Mat3,
    pub translation: Vec3,
}

impl SkinMatrix {
    pub const IDENTITY: Self = Self {
        linear: Mat3::IDENTITY,
        translation: Vec3::ZERO,
    };

    #[inline]
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.linear.mul_vec(p).add(self.translation)
    }
}

/// Validate sections and compute 3D cross-section rings for `mw.loft`.
///
/// Ring vertices use `theta_k = -PI/2 + (k + 0.5) * (2*PI / sides)` in the section's `(U, V)`
/// plane so that:
/// - Every `sides >= 3` is left-right symmetric with a flat side at the bottom (`-V`).
/// - Every odd `sides` (`3, 5, 7, ...`) also has an exact vertex on the top centre line (`+V`).
/// - `round = 1.0` forms an ellipse of exact `width x height`; `round = 0.0` forms a rectangle
///   with chamfered corners (`superellipse` exponent `0.15 + 0.85 * round`).
pub fn build_loft_rings(sections: &[Section], sides: usize) -> Result<Vec<Vec<Vec3>>, String> {
    if sides < 3 {
        return Err(format!(
            "sides: invalid value {sides}; must be an integer >= 3"
        ));
    }
    let m = sections.len();
    if m < 2 {
        return Err(format!(
            "sections: got {m} section(s); must contain at least 2 Section objects"
        ));
    }

    // Validate segment lengths and forward ordering (no doubling back).
    let mut seg_dirs: Vec<Vec3> = Vec::with_capacity(m - 1);
    for i in 0..(m - 1) {
        let delta = sections[i + 1].at.sub(sections[i].at);
        let len = delta.length();
        if len <= 1e-6 {
            return Err(format!(
                "sections: sections[{i}] and sections[{}] are at the same position {:?}; consecutive sections must be separated",
                i + 1,
                sections[i].at.rounded4()
            ));
        }
        seg_dirs.push(delta.scale(1.0 / len));
    }

    for i in 1..(m - 1) {
        let dot = seg_dirs[i - 1].dot(seg_dirs[i]);
        if dot <= 0.0 {
            return Err(format!(
                "sections: section {i} doubles back along the loft (sections must be in order along the body without reversing)"
            ));
        }
    }

    // Compute smooth tangents and twist-free orthonormal frames (U = width/left, V = height/up, T = along).
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let steep = crate::loft_axes::loft_is_steep(sections);
    let mut frames: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(m);
    for i in 0..m {
        let tangent = if i == 0 {
            seg_dirs[0]
        } else if i == m - 1 {
            seg_dirs[m - 2]
        } else {
            let sum = seg_dirs[i - 1].add(seg_dirs[i]);
            if sum.length() > 1e-9 {
                sum.normalize()
            } else {
                seg_dirs[i]
            }
        };

        let u_axis = if i == 0 {
            if tangent.dot(world_up).abs() < 0.999 {
                world_up.cross(tangent).normalize()
            } else {
                // Vertical loft: keep width along asset's left (+X).
                Vec3::new(1.0, 0.0, 0.0)
            }
        } else {
            let prev_u = frames[i - 1].0;
            if tangent.dot(world_up).abs() < 0.999 {
                let mut cand = world_up.cross(tangent).normalize();
                if cand.dot(prev_u) < 0.0 {
                    cand = cand.scale(-1.0);
                }
                cand
            } else {
                // Parallel-transport previous U perpendicular to tangent.
                let proj = prev_u.sub(tangent.scale(prev_u.dot(tangent)));
                if proj.length() > 1e-9 {
                    proj.normalize()
                } else {
                    Vec3::new(1.0, 0.0, 0.0)
                }
            }
        };
        let u_axis = crate::loft_axes::settle_u_axis(u_axis, tangent, &sections[i], steep, i)?;
        let v_axis = tangent.cross(u_axis).normalize();
        frames.push((u_axis, v_axis, tangent));
    }

    // Build 3D vertex rings.
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(m);
    for (i, sec) in sections.iter().enumerate() {
        let (u_axis, v_axis, _) = frames[i];
        let profile_2d = section_ring_2d(sides, sec.width, sec.height, sec.round);
        let mut ring = Vec::with_capacity(sides);
        for (px, py) in profile_2d {
            let p = sec.at.add(u_axis.scale(px)).add(v_axis.scale(py));
            ring.push(p);
        }
        rings.push(ring);
    }

    // Validate consecutive rings do not cross (every connecting edge advances along seg_dirs[i]).
    for i in 0..(m - 1) {
        let d = seg_dirs[i];
        for k in 0..sides {
            let adv = rings[i + 1][k].sub(rings[i][k]).dot(d);
            if adv <= 1e-9 {
                return Err(format!(
                    "sections: section {i} and section {} cross on side {k} (space sections further apart or reduce the bend/size)",
                    i + 1
                ));
            }
        }
    }

    Ok(rings)
}

/// Generate 2D `(u, v)` vertices for a loft cross-section ring.
pub fn section_ring_2d(sides: usize, width: f64, height: f64, round: f64) -> Vec<(f64, f64)> {
    let exp = 0.15 + 0.85 * round;
    let step = (2.0 * PI) / (sides as f64);
    let mut raw: Vec<(f64, f64)> = Vec::with_capacity(sides);
    let mut max_x = 0.0_f64;
    let mut max_y = 0.0_f64;

    for k in 0..sides {
        let theta = -0.5 * PI + (k as f64 + 0.5) * step;
        let c = theta.cos();
        let s = theta.sin();
        let rx = c.signum() * c.abs().powf(exp);
        let ry = s.signum() * s.abs().powf(exp);
        max_x = max_x.max(rx.abs());
        max_y = max_y.max(ry.abs());
        raw.push((rx, ry));
    }

    let sx = if max_x > 1e-12 {
        (width * 0.5) / max_x
    } else {
        width * 0.5
    };
    let sy = if max_y > 1e-12 {
        (height * 0.5) / max_y
    } else {
        height * 0.5
    };

    raw.into_iter()
        .map(|(rx, ry)| (clean_zero(rx * sx), clean_zero(ry * sy)))
        .collect()
}

pub fn loft_triangle_count(num_sections: usize, sides: usize, caps: bool) -> usize {
    let side_tris = 2 * (num_sections - 1) * sides;
    let cap_tris = if caps { 2 * (sides - 2) } else { 0 };
    side_tris + cap_tris
}

pub fn build_loft_triangles(
    rings: &[Vec<Vec3>],
    caps: bool,
    transform: RigidTransform,
) -> Vec<Triangle> {
    let m = rings.len();
    let sides = rings[0].len();
    let t_rings: Vec<Vec<Vec3>> = rings
        .iter()
        .map(|r| r.iter().map(|p| transform.transform_point(*p)).collect())
        .collect();

    // Compute section centres, cumulative spine arc length (V in metres), and average perimeter (U in metres).
    let centers: Vec<Vec3> = t_rings
        .iter()
        .map(|r| {
            let sum = r.iter().fold(Vec3::ZERO, |acc, p| acc.add(*p));
            sum.scale(1.0 / (r.len() as f64))
        })
        .collect();
    let mut arc_v = vec![0.0_f64; m];
    for i in 1..m {
        arc_v[i] = arc_v[i - 1] + centers[i].sub(centers[i - 1]).length();
    }

    // Choose seam vertex index at the back (-Z) for mostly vertical lofts, else bottom (-Y) for horizontal lofts.
    let spine_dir = centers[m - 1].sub(centers[0]).normalize();
    let seam_pref = if spine_dir.y.abs() >= 0.5 {
        Vec3::new(0.0, 0.0, -1.0)
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let seam_k = (0..sides)
        .max_by(|&a, &b| {
            let da = t_rings[0][a].sub(centers[0]).dot(seam_pref);
            let db = t_rings[0][b].sub(centers[0]).dot(seam_pref);
            da.total_cmp(&db)
        })
        .unwrap_or(0);

    // Average perimeter across rings so U is world-scale metres and wraps cleanly around [0, avg_perim].
    let mut avg_perim = 0.0_f64;
    for r in &t_rings {
        let mut p = 0.0_f64;
        for k in 0..sides {
            p += r[(k + 1) % sides].sub(r[k]).length();
        }
        avg_perim += p;
    }
    avg_perim = (avg_perim / (m as f64)).max(1e-6);

    // Per-ring normalized cumulative circumferential coordinate u in [0, avg_perim] starting at seam_k.
    let mut ring_u: Vec<Vec<f64>> = Vec::with_capacity(m);
    for r in &t_rings {
        let mut cum = vec![0.0_f64; sides + 1];
        for step in 0..sides {
            let k0 = (seam_k + step) % sides;
            let k1 = (seam_k + step + 1) % sides;
            cum[step + 1] = cum[step] + r[k1].sub(r[k0]).length();
        }
        let total = cum[sides].max(1e-9);
        let scale = avg_perim / total;
        for u in &mut cum {
            *u *= scale;
        }
        ring_u.push(cum);
    }

    let mut triangles = Vec::with_capacity(loft_triangle_count(m, sides, caps));

    // Side quads between consecutive rings (outward CCW), unrolled around & along sections.
    for i in 0..(m - 1) {
        let r0 = &t_rings[i];
        let r1 = &t_rings[i + 1];
        let v0 = -arc_v[i];
        let v1 = -arc_v[i + 1];
        for step in 0..sides {
            let k = (seam_k + step) % sides;
            let k1 = (seam_k + step + 1) % sides;
            let p0 = r0[k];
            let p1 = r0[k1];
            let q1 = r1[k1];
            let q0 = r1[k];
            let u00 = ring_u[i][step];
            let u01 = ring_u[i][step + 1];
            let u10 = ring_u[i + 1][step];
            let u11 = ring_u[i + 1][step + 1];
            let n0 = p1.sub(p0).cross(q1.sub(p0)).normalize();
            let n1 = q1.sub(p0).cross(q0.sub(p0)).normalize();
            triangles.push(Triangle {
                v: [p0, p1, q1],
                normal: n0,
                v_normals: [n0, n0, n0],
                color_idx: 0,
                vertex_colors: None,
                uv: [[u00, v0], [u01, v0], [u11, v1]],
                texture_idx: None,
                chip_role: ChipRole::None,
            });
            triangles.push(Triangle {
                v: [p0, q1, q0],
                normal: n1,
                v_normals: [n1, n1, n1],
                color_idx: 0,
                vertex_colors: None,
                uv: [[u00, v0], [u11, v1], [u10, v1]],
                texture_idx: None,
                chip_role: ChipRole::None,
            });
        }
    }

    if caps {
        let cap_uv = |p: Vec3, c: Vec3, e1: Vec3, e2: Vec3| -> [f64; 2] {
            let d = p.sub(c);
            [d.dot(e1), d.dot(e2)]
        };

        // Start cap at ring 0 (outward normal points -T_0 -> CW in ring order).
        let r_start = &t_rings[0];
        let c_start = centers[0];
        let v0 = r_start[0];
        let cap_n0 = r_start[2].sub(v0).cross(r_start[1].sub(v0)).normalize();
        let e1_0 = r_start[0].sub(c_start).normalize();
        let e2_0 = cap_n0.cross(e1_0).normalize();
        let uv_v0 = cap_uv(v0, c_start, e1_0, e2_0);
        for k in 1..(sides - 1) {
            let a = r_start[k + 1];
            let b = r_start[k];
            let n = a.sub(v0).cross(b.sub(v0)).normalize();
            triangles.push(Triangle {
                v: [v0, a, b],
                normal: n,
                v_normals: [n, n, n],
                color_idx: 0,
                vertex_colors: None,
                uv: [
                    uv_v0,
                    cap_uv(a, c_start, e1_0, e2_0),
                    cap_uv(b, c_start, e1_0, e2_0),
                ],
                texture_idx: None,
                chip_role: ChipRole::None,
            });
        }

        // End cap at ring m-1 (outward normal points +T_{m-1} -> CCW in ring order).
        let r_end = &t_rings[m - 1];
        let c_end = centers[m - 1];
        let v0 = r_end[0];
        let cap_n1 = r_end[1].sub(v0).cross(r_end[2].sub(v0)).normalize();
        let e1_1 = r_end[0].sub(c_end).normalize();
        let e2_1 = cap_n1.cross(e1_1).normalize();
        let uv_v0 = cap_uv(v0, c_end, e1_1, e2_1);
        for k in 1..(sides - 1) {
            let a = r_end[k];
            let b = r_end[k + 1];
            let n = a.sub(v0).cross(b.sub(v0)).normalize();
            triangles.push(Triangle {
                v: [v0, a, b],
                normal: n,
                v_normals: [n, n, n],
                color_idx: 0,
                vertex_colors: None,
                uv: [
                    uv_v0,
                    cap_uv(a, c_end, e1_1, e2_1),
                    cap_uv(b, c_end, e1_1, e2_1),
                ],
                texture_idx: None,
                chip_role: ChipRole::None,
            });
        }
    }

    triangles
}

/// Compute per-vertex bone indices and normalized weights (at most 4 per vertex) for a bound Part.
pub fn compute_part_skin_data(
    skeleton: &Skeleton,
    skeleton_index: usize,
    binding: &SkinBinding,
    triangles: &[Triangle],
) -> Result<PartSkinData, String> {
    match binding {
        SkinBinding::OnBone(bone_name) => {
            let Some(bidx) = skeleton.bone_index(bone_name) else {
                return Err(format!(
                    "on: bone {bone_name:?} not found in skeleton {:?} (available: [{}])",
                    skeleton.name,
                    skeleton.bone_names().join(", ")
                ));
            };
            let j = [bidx as u16, 0, 0, 0];
            let w = [1.0_f32, 0.0, 0.0, 0.0];
            Ok(PartSkinData {
                skeleton_index,
                binding: binding.clone(),
                tri_joints: vec![[j; 3]; triangles.len()],
                tri_weights: vec![[w; 3]; triangles.len()],
            })
        }
        SkinBinding::Chain { bones, blend } => {
            if bones.is_empty() {
                return Err("skin: must specify at least one bone".to_string());
            }
            let mut chain_indices: Vec<usize> = Vec::with_capacity(bones.len());
            let mut seen = HashSet::new();
            for bname in bones {
                if !seen.insert(bname.as_str()) {
                    return Err(format!("skin: duplicate bone {bname:?} in chain"));
                }
                let Some(bidx) = skeleton.bone_index(bname) else {
                    return Err(format!(
                        "skin: bone {bname:?} not found in skeleton {:?} (available: [{}])",
                        skeleton.name,
                        skeleton.bone_names().join(", ")
                    ));
                };
                chain_indices.push(bidx);
            }

            let k_count = chain_indices.len();
            let mut seg_starts: Vec<Vec3> = Vec::with_capacity(k_count);
            let mut seg_vecs: Vec<Vec3> = Vec::with_capacity(k_count);
            let mut seg_lens: Vec<f64> = Vec::with_capacity(k_count);
            let mut cum_s: Vec<f64> = Vec::with_capacity(k_count + 1);
            cum_s.push(0.0);

            for &bidx in &chain_indices {
                let bone = &skeleton.bones[bidx];
                let d = bone.tail.sub(bone.head);
                let l = d.length();
                seg_starts.push(bone.head);
                seg_vecs.push(d);
                seg_lens.push(l);
                cum_s.push(cum_s.last().copied().unwrap_or(0.0) + l);
            }

            let mut tri_joints = Vec::with_capacity(triangles.len());
            let mut tri_weights = Vec::with_capacity(triangles.len());

            for tri in triangles {
                let mut tj = [[0_u16; 4]; 3];
                let mut tw = [[0.0_f32; 4]; 3];
                for vi in 0..3 {
                    let (j, w) = compute_vertex_chain_weights(
                        tri.v[vi],
                        &chain_indices,
                        &seg_starts,
                        &seg_vecs,
                        &seg_lens,
                        &cum_s,
                        *blend,
                    );
                    tj[vi] = j;
                    tw[vi] = w;
                }
                tri_joints.push(tj);
                tri_weights.push(tw);
            }

            Ok(PartSkinData {
                skeleton_index,
                binding: binding.clone(),
                tri_joints,
                tri_weights,
            })
        }
        SkinBinding::Auto { bones, cards } => {
            let mut idx = Vec::with_capacity(bones.len());
            for bname in bones {
                let Some(bi) = skeleton.bone_index(bname) else {
                    return Err(format!(
                        "skin: bone {bname:?} not found in skeleton {:?} (available: [{}])",
                        skeleton.name,
                        skeleton.bone_names().join(", ")
                    ));
                };
                idx.push(bi);
            }
            if idx.is_empty() {
                return Err("skin: the rig has no bones to weight".to_string());
            }
            let (tri_joints, tri_weights) = if *cards {
                crate::auto_skin::nearest_bone_triangles(skeleton, &idx, triangles)
            } else {
                crate::auto_skin::auto_skin_triangles(skeleton, &idx, triangles)
            };
            Ok(PartSkinData {
                skeleton_index,
                binding: binding.clone(),
                tri_joints,
                tri_weights,
            })
        }
        SkinBinding::BlobField(field) => {
            if field.bones.is_empty() {
                return Err("blob skin: must specify at least one bone".to_string());
            }
            let mut local_to_skel: Vec<u16> = Vec::with_capacity(field.bones.len());
            for bname in &field.bones {
                let Some(bidx) = skeleton.bone_index(bname) else {
                    return Err(format!(
                        "blob skin: bone {bname:?} not found in skeleton {:?} (available: [{}])",
                        skeleton.name,
                        skeleton.bone_names().join(", ")
                    ));
                };
                local_to_skel.push(bidx as u16);
            }
            let mut tri_joints = Vec::with_capacity(triangles.len());
            let mut tri_weights = Vec::with_capacity(triangles.len());
            for tri in triangles {
                let mut tj = [[0_u16; 4]; 3];
                let mut tw = [[0.0_f32; 4]; 3];
                for vi in 0..3 {
                    let ws = field.weights_at(tri.v[vi]);
                    let mut wsum = 0.0_f32;
                    for (slot, &(local_bi, w)) in ws.iter().take(4).enumerate() {
                        tj[vi][slot] = local_to_skel[local_bi];
                        let wf = w as f32;
                        tw[vi][slot] = wf;
                        wsum += wf;
                    }
                    if wsum > 1e-6 {
                        for slot in 0..4 {
                            tw[vi][slot] /= wsum;
                        }
                    } else {
                        tj[vi][0] = local_to_skel[0];
                        tw[vi][0] = 1.0;
                    }
                }
                tri_joints.push(tj);
                tri_weights.push(tw);
            }
            Ok(PartSkinData {
                skeleton_index,
                binding: binding.clone(),
                tri_joints,
                tri_weights,
            })
        }
    }
}

fn compute_vertex_chain_weights(
    v: Vec3,
    chain_indices: &[usize],
    seg_starts: &[Vec3],
    seg_vecs: &[Vec3],
    seg_lens: &[f64],
    cum_s: &[f64],
    blend: f64,
) -> ([u16; 4], [f32; 4]) {
    let k_count = chain_indices.len();
    if k_count == 1 {
        return ([chain_indices[0] as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }

    // Find closest bone segment along the chain to determine arc-length s(v).
    let mut best_k = 0_usize;
    let mut best_d2 = f64::INFINITY;
    let mut best_u = 0.0_f64;

    for k in 0..k_count {
        let len_sq = seg_lens[k] * seg_lens[k];
        let u = if len_sq > 1e-18 {
            v.sub(seg_starts[k]).dot(seg_vecs[k]) / len_sq
        } else {
            0.0
        };
        let uc = u.clamp(0.0, 1.0);
        let closest = seg_starts[k].add(seg_vecs[k].scale(uc));
        let d2 = v.sub(closest).length_sq();
        if d2 < best_d2 - 1e-15 {
            best_d2 = d2;
            best_k = k;
            best_u = uc;
        }
    }

    if blend <= 1e-12 {
        return ([chain_indices[best_k] as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }

    let s = cum_s[best_k] + best_u * seg_lens[best_k];
    let inv_2b = 1.0 / (2.0 * blend);

    let mut pairs: Vec<(u16, f64)> = Vec::with_capacity(k_count);
    for k in 0..k_count {
        let left_ramp = if k == 0 {
            1.0
        } else {
            ((s - (cum_s[k] - blend)) * inv_2b).clamp(0.0, 1.0)
        };
        let right_ramp = if k + 1 == k_count {
            1.0
        } else {
            (((cum_s[k + 1] + blend) - s) * inv_2b).clamp(0.0, 1.0)
        };
        let w = left_ramp.min(right_ramp);
        if w > 1e-9 {
            pairs.push((chain_indices[k] as u16, w));
        }
    }

    if pairs.is_empty() {
        return ([chain_indices[best_k] as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }

    // Keep top 4 weights sorted descending (tie-break by joint index for determinism).
    pairs.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    pairs.truncate(4);

    let sum: f64 = pairs.iter().map(|(_, w)| *w).sum();
    let mut joints = [0_u16; 4];
    let mut weights = [0.0_f32; 4];
    let mut f32_sum = 0.0_f32;

    for (slot, &(j, w)) in pairs.iter().enumerate() {
        joints[slot] = j;
        let wf = clean_zero_f32((w / sum) as f32);
        weights[slot] = wf;
        f32_sum += wf;
    }

    // Ensure exact normalization to 1.0 in f32.
    if f32_sum > 0.0 {
        weights[0] = clean_zero_f32(weights[0] + (1.0_f32 - f32_sum));
    }

    (joints, weights)
}

/// Apply linear-blend skinning matrices to a rest SceneMesh, returning a posed SceneMesh
/// with recomputed face normals and bounds.
pub fn deform_scene_mesh(
    rest: &SceneMesh,
    skin_mats_by_skel: &[Vec<SkinMatrix>],
) -> SceneMesh {
    let mut meshes = Vec::with_capacity(rest.meshes.len());

    for pm in &rest.meshes {
        let Some(ref sd) = pm.skin_data else {
            meshes.push(pm.clone());
            continue;
        };
        let mats = &skin_mats_by_skel[sd.skeleton_index];
        let mut tris = Vec::with_capacity(pm.triangles.len());
        let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let mut dv = [Vec3::ZERO; 3];
            let mut dvn = [Vec3::ZERO; 3];
            for vi in 0..3 {
                let js = sd.tri_joints[ti][vi];
                let ws = sd.tri_weights[ti][vi];
                let mut acc = Vec3::ZERO;
                let mut n_acc = Vec3::ZERO;
                for slot in 0..4 {
                    let w = ws[slot] as f64;
                    if w > 0.0 {
                        let m = &mats[js[slot] as usize];
                        acc = acc.add(m.transform_point(tri.v[vi]).scale(w));
                        if pm.is_smooth {
                            n_acc = n_acc.add(m.linear.mul_vec(tri.v_normals[vi]).scale(w));
                        }
                    }
                }
                dv[vi] = acc;
                if pm.is_smooth {
                    dvn[vi] = n_acc;
                }
                min_p.x = min_p.x.min(acc.x);
                min_p.y = min_p.y.min(acc.y);
                min_p.z = min_p.z.min(acc.z);
                max_p.x = max_p.x.max(acc.x);
                max_p.y = max_p.y.max(acc.y);
                max_p.z = max_p.z.max(acc.z);
            }
            let e1 = dv[1].sub(dv[0]);
            let e2 = dv[2].sub(dv[0]);
            let cross = e1.cross(e2);
            let normal = if cross.length_sq() > 1e-24 {
                cross.normalize()
            } else {
                tri.normal
            };
            let v_normals = if pm.is_smooth {
                [
                    if dvn[0].length_sq() > 1e-24 { dvn[0].normalize() } else { normal },
                    if dvn[1].length_sq() > 1e-24 { dvn[1].normalize() } else { normal },
                    if dvn[2].length_sq() > 1e-24 { dvn[2].normalize() } else { normal },
                ]
            } else {
                [normal, normal, normal]
            };
            tris.push(Triangle {
                v: dv,
                normal,
                v_normals,
                color_idx: tri.color_idx,
                vertex_colors: tri.vertex_colors,
                uv: tri.uv,
                texture_idx: tri.texture_idx,
                chip_role: tri.chip_role,
            });
        }

        let bounds = if tris.is_empty() {
            pm.bounds
        } else {
            Aabb {
                min: min_p,
                max: max_p,
            }
        };

        meshes.push(PartMesh {
            name: pm.name.clone(),
            path: pm.path.clone(),
            colors: pm.colors.clone(),
            palette_colors: pm.palette_colors.clone(),
            textures: pm.textures.clone(),
            materials: pm.materials.clone(),
            tri_material: pm.tri_material.clone(),
            copy_signature: pm.copy_signature,
            from_copy_op: pm.from_copy_op,
            texels: pm.texels,
            is_mirrored_copy: pm.is_mirrored_copy,
            bounds,
            triangles: tris,
            is_smooth: pm.is_smooth,
            crease_deg: pm.crease_deg,
            pinch_points: pm.pinch_points.clone(),
            curved_info: pm.curved_info.clone(),
            skin_data: pm.skin_data.clone(),
            detail_tag: pm.detail_tag,
            outline: pm.outline,
            glow: pm.glow.clone(),
            needs_general_unwrap: pm.needs_general_unwrap,
            is_displaced: pm.is_displaced,
            split_volume_ratio: pm.split_volume_ratio,
            bake_source: pm.bake_source.clone(),
            tri_cover_blend: pm.tri_cover_blend.clone(),
            cover_shell_meta: pm.cover_shell_meta.clone(),
            decals: pm.decals.clone(),
            soft_covers: pm.soft_covers.clone(),
            stains: pm.stains.clone(),
            soft_meta: pm.soft_meta.clone(),
            gradient_spec: pm.gradient_spec,
            part_kind: pm.part_kind,
            part_transform: pm.part_transform,
            source_id: pm.source_id,
            library_tag: pm.library_tag,
            collision_override: pm.collision_override,
            morph_targets: Vec::new(),
            merged_covers: pm.merged_covers.clone(),
            tri_point_ids: Vec::new(),
            tri_body_point_ids: Vec::new(),
            head_tri_mask: Vec::new(),
            person_nipple_spec: None,
            person_face_spec: None,
            joint_offsets: std::collections::BTreeMap::new(),
        });
    }

    // Transform bone-bound sockets too if present.
    let mut sockets = Vec::with_capacity(rest.sockets.len());
    for sock in &rest.sockets {
        if let Some((skel_idx, bone_idx)) = sock.bone_binding {
            let m = &skin_mats_by_skel[skel_idx][bone_idx];
            let mut s = sock.clone();
            s.position = m.transform_point(sock.position);
            s.facing = m.linear.mul_vec(sock.facing).normalize();
            sockets.push(s);
        } else {
            sockets.push(sock.clone());
        }
    }

    let mut iter = meshes.iter().map(|m| m.bounds);
    let first = iter.next().expect("SceneMesh has at least one part");
    let bounds = iter.fold(first, Aabb::union);

    SceneMesh {
        asset_name: rest.asset_name.clone(),
        bounds,
        cutaway: rest.cutaway,
        tile: rest.tile,
        overhang: rest.overhang.clone(),
        style: rest.style,
        painted: rest.painted.clone(),
        toon: rest.toon.clone(),
        look: rest.look.clone(),
        unique_uv: rest.unique_uv,
        texture_budget: rest.texture_budget,
        large: rest.large.clone(),
        materials: rest.materials,
        masks: rest.masks.clone(),
        collision_mode: rest.collision_mode,
        manual_colliders: rest.manual_colliders.clone(),
        lod: rest.lod.clone(),
        lightmap_uv: rest.lightmap_uv,
        instancing: rest.instancing,
        dense_morphs: rest.dense_morphs,
        meshes,
        sockets,
        joints: rest.joints.clone(),
        skeletons: rest.skeletons.clone(),
        clips: rest.clips.clone(),
        root_children: rest.root_children.clone(),
        bake_onto_static: rest.bake_onto_static,
        wearable_meshes: rest.wearable_meshes.clone(),
        hide_masks: rest.hide_masks.clone(),
    }
}

fn validate_vec3(arg_name: &str, v: Vec3) -> Result<(), String> {
    if !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite() {
        return Err(format!(
            "{arg_name}: invalid point ({}, {}, {}); coordinates must be finite numbers",
            v.x, v.y, v.z
        ));
    }
    Ok(())
}
