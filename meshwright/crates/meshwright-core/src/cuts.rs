//! Slice 29c: cuts, holes and lettering as geometry on parts.
//!
//! `part.cut(other)`, `part.union(other)`, `part.intersect(other)` (booleans between closed parts,
//! `boolean.rs`), `part.drill(...)` (round holes from a named side, recorded for the print shop),
//! and `part.engrave(shape, ...)` / `part.emboss(shape, ...)` (a 2D shape cut into or raised from a
//! face). Every result is a baked part (as `merge` makes) whose faces keep the colour, material
//! and UVs of the solid they came from.
//!
//! Notes the operations leave (warnings such as `boolean_missed`, and every drilled hole) wait in
//! a list that `mw.asset(...)` takes, as expectations do; the checks report the warnings and the
//! report lists the holes (`report["holes"]`).

use std::sync::Mutex;

use serde_json::{json, Value};

use crate::bool_bvh::Bvh;
use crate::boolean::{boolean, BoolError, BoolOp, BoolResult};
use crate::checks::ReportIssue;
use crate::curves::CurvedSurfaceInfo;
use crate::decal::DecalPlacement;
use crate::material::MaterialSpec;
use crate::math::{Color, Direction, Vec3};
use crate::scene::{Asset, ChipRole, Part, PartKind, Primitive, SceneNode, Triangle};
use crate::shape2d::Shape2D;
use crate::texture::TextureSpec;

/// A note left by a cut for the asset's report.
#[derive(Debug, Clone, PartialEq)]
pub enum CutNote {
    Warn { code: String, message: String, part: Option<String>, source_id: u64 },
    Hole(HoleRecord),
}

/// A drilled hole, as declared by the script (asset space at the time of drilling; the part's
/// later moves are applied when it is reported).
#[derive(Debug, Clone, PartialEq)]
pub struct HoleRecord {
    pub source_id: u64,
    pub part: Option<String>,
    pub diameter: f64,
    /// Where the hole enters the surface.
    pub at: Vec3,
    /// Drilling direction (into the part).
    pub axis: Vec3,
    pub depth: Option<f64>,
    pub countersink: Option<f64>,
    pub on: String,
}

static PENDING: Mutex<Vec<CutNote>> = Mutex::new(Vec::new());

fn push_note(n: CutNote) {
    if let Ok(mut g) = PENDING.lock() {
        g.push(n);
    }
}

/// Take the notes left since the last call (`mw.asset(...)` takes them).
pub fn drain_notes() -> Vec<CutNote> {
    PENDING.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
}

/// Forget the notes (a new script run).
pub fn reset_notes() {
    if let Ok(mut g) = PENDING.lock() {
        g.clear();
    }
}

fn label_of(p: &Part) -> String {
    p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string())
}

/// A part's surface in asset space with everything a triangle refers to.
#[derive(Debug, Clone, Default)]
struct Surf {
    tris: Vec<Triangle>,
    colors: Vec<Color>,
    palette: Vec<Color>,
    textures: Vec<TextureSpec>,
    materials: Vec<MaterialSpec>,
    tri_mat: Vec<Option<usize>>,
    smooth: bool,
    pinch: Vec<Vec3>,
    curved: Vec<CurvedSurfaceInfo>,
    general_unwrap: bool,
}

impl Surf {
    fn soup(&self) -> Vec<[Vec3; 3]> {
        self.tris.iter().map(|t| t.v).collect()
    }
    fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for t in &self.tris {
            for p in &t.v {
                lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
                hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
            }
        }
        (lo, hi)
    }
}

/// The part merged on its own: its surface in asset space, and the merged part to build on.
fn surf_of(part: &Part) -> Result<(Surf, Part), String> {
    let name = label_of(part);
    let merged = Part::merge(name, vec![SceneNode::Part(part.clone())])?;
    let Primitive::Baked { triangles, colors, palette_colors, textures, has_baked_smooth, pinch_points, curved_info } = &merged.primitive else {
        return Err("internal: a merged part is not baked".into());
    };
    let n = triangles.len();
    let (materials, tri_mat) = if !merged.baked_tri_materials.is_empty() {
        (merged.baked_materials.clone(), merged.baked_tri_materials.clone())
    } else if let Some(m) = &merged.material {
        (vec![m.clone()], vec![Some(0); n])
    } else {
        (Vec::new(), vec![None; n])
    };
    let s = Surf {
        tris: triangles.clone(),
        colors: colors.clone(),
        palette: palette_colors.clone(),
        textures: textures.clone(),
        materials,
        tri_mat,
        smooth: *has_baked_smooth,
        pinch: pinch_points.clone(),
        curved: curved_info.clone(),
        general_unwrap: merged.needs_general_unwrap,
    };
    Ok((s, merged))
}

fn intern<T: PartialEq + Clone>(v: &mut Vec<T>, x: &T) -> usize {
    match v.iter().position(|y| y == x) {
        Some(i) => i,
        None => {
            v.push(x.clone());
            v.len() - 1
        }
    }
}

fn bary(t: &[Vec3; 3], p: Vec3) -> [f64; 3] {
    let v0 = t[1].sub(t[0]);
    let v1 = t[2].sub(t[0]);
    let v2 = p.sub(t[0]);
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let den = d00 * d11 - d01 * d01;
    if den.abs() < 1e-300 {
        return [1.0, 0.0, 0.0];
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    [1.0 - v - w, v, w]
}

/// The surface of `a op b` from the boolean's result: each piece keeps the colour, texture,
/// material and UVs of the triangle it lies on (interpolated at its new corners).
fn combine(a: &Surf, b: &Surf, r: &BoolResult, cap_color: Option<&Color>, cap_mat: Option<&MaterialSpec>) -> Surf {
    let mut out = Surf {
        colors: a.colors.clone(),
        palette: a.palette.clone(),
        textures: a.textures.clone(),
        materials: a.materials.clone(),
        smooth: a.smooth || (r.from_second > 0 && b.smooth),
        pinch: a.pinch.clone(),
        // A flat-shaded part's facets are on purpose and keep their flat normals here; only when
        // the result becomes smooth-shaded through the other solid would `faceted_curve` misjudge
        // them, so their record goes (the other solid's round faces bring their own).
        curved: if a.smooth || r.from_second == 0 || !b.smooth { a.curved.clone() } else { Vec::new() },
        general_unwrap: a.general_unwrap || (r.from_second > 0 && b.general_unwrap),
        ..Surf::default()
    };
    let mut b_color: Vec<usize> = Vec::new();
    let mut b_tex: Vec<usize> = Vec::new();
    let mut b_mat: Vec<usize> = Vec::new();
    let cap_idx = cap_color.map(|c| intern(&mut out.colors, c));
    let cap_mat_idx = cap_mat.map(|m| intern(&mut out.materials, m));
    if r.from_second > 0 {
        if cap_color.is_none() {
            b_color = b.colors.iter().map(|c| intern(&mut out.colors, c)).collect();
        }
        for c in &b.palette {
            intern(&mut out.palette, c);
        }
        if let Some(c) = cap_color {
            intern(&mut out.palette, c);
        }
        b_tex = b.textures.iter().map(|t| intern(&mut out.textures, t)).collect();
        if cap_mat.is_none() {
            b_mat = b.materials.iter().map(|m| intern(&mut out.materials, m)).collect();
        }
        for c in &b.curved {
            if !out.curved.contains(c) {
                out.curved.push(c.clone());
            }
        }
    }
    for t in &r.tris {
        let (s, from_b) = if t.src == 0 { (a, false) } else { (b, true) };
        let src = &s.tris[t.tri as usize];
        let p = [r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]];
        let w = [bary(&src.v, p[0]), bary(&src.v, p[1]), bary(&src.v, p[2])];
        let mix3 = |vals: &[Vec3; 3], w: &[f64; 3]| vals[0].scale(w[0]).add(vals[1].scale(w[1])).add(vals[2].scale(w[2]));
        let sgn = if t.flipped { -1.0 } else { 1.0 };
        let mut vn = [Vec3::ZERO; 3];
        let mut uv = [[0.0; 2]; 3];
        let mut vc: Option<[[f32; 3]; 3]> = src.vertex_colors.map(|_| [[0.0; 3]; 3]);
        // A flat-shaded source keeps flat faces when the result is smooth through the other solid
        // (its own corner normals, such as a bevelled box's, would smear across the new pieces).
        let flat = out.smooth && !s.smooth;
        for k in 0..3 {
            vn[k] = if flat { src.normal.scale(sgn) } else { mix3(&src.v_normals, &w[k]).normalize().scale(sgn) };
            for c in 0..2 {
                uv[k][c] = src.uv[0][c] * w[k][0] + src.uv[1][c] * w[k][1] + src.uv[2][c] * w[k][2];
            }
            if let (Some(cols), Some(out_c)) = (src.vertex_colors, vc.as_mut()) {
                for c in 0..3 {
                    out_c[k][c] = (cols[0][c] as f64 * w[k][0] + cols[1][c] as f64 * w[k][1] + cols[2][c] as f64 * w[k][2]) as f32;
                }
            }
        }
        let color_idx = if from_b {
            cap_idx.unwrap_or_else(|| b_color.get(src.color_idx).copied().unwrap_or(0))
        } else {
            src.color_idx
        };
        let texture_idx = if from_b { src.texture_idx.and_then(|i| b_tex.get(i).copied()) } else { src.texture_idx };
        let mat = if from_b {
            match cap_mat_idx {
                Some(m) => Some(m),
                None => s.tri_mat.get(t.tri as usize).copied().flatten().and_then(|i| b_mat.get(i).copied()),
            }
        } else {
            s.tri_mat.get(t.tri as usize).copied().flatten()
        };
        out.tris.push(Triangle {
            v: p,
            normal: src.normal.scale(sgn),
            v_normals: vn,
            color_idx,
            vertex_colors: vc,
            uv,
            texture_idx,
            chip_role: if from_b { ChipRole::None } else { src.chip_role },
        });
        out.tri_mat.push(mat);
    }
    out
}

/// A part with the surface `s`, built on the merged first part (its covers, stains, glow and
/// skin binding) and keeping the original part's name, joint, detail tag, outline and identity.
fn finish(orig: &Part, merged: &Part, s: Surf) -> Part {
    let mut out = merged.clone();
    let any_mat = s.tri_mat.iter().any(|m| m.is_some());
    let single = !s.materials.is_empty() && s.tri_mat.iter().all(|m| *m == Some(0)) && s.materials.len() == 1;
    out.material = if single { Some(s.materials[0].clone()) } else { None };
    if any_mat && !single {
        out.baked_materials = s.materials.clone();
        out.baked_tri_materials = s.tri_mat.clone();
    } else if single {
        out.baked_materials = s.materials.clone();
        out.baked_tri_materials = s.tri_mat.clone();
    } else {
        out.baked_materials = Vec::new();
        out.baked_tri_materials = Vec::new();
    }
    out.color = s.colors.first().cloned().unwrap_or_else(|| orig.color.clone());
    out.texture = s.textures.first().cloned();
    out.primitive = Primitive::Baked {
        triangles: s.tris,
        colors: s.colors,
        palette_colors: s.palette,
        textures: s.textures,
        has_baked_smooth: s.smooth,
        pinch_points: s.pinch,
        curved_info: s.curved,
    };
    out.name = orig.name.clone();
    out.joint = orig.joint.clone();
    out.detail_tag = orig.detail_tag;
    out.outline = orig.outline;
    out.smooth_crease = orig.smooth_crease;
    out.needs_general_unwrap = s.general_unwrap;
    // The cut no longer matches a high-detail bake source or a merge's detail replay.
    out.bake_source = None;
    out.baked_meta = None;
    out.game = orig.game.clone();
    out
}

fn bool_err(op: &str, a: &Part, b_label: &str, e: BoolError) -> String {
    let al = label_of(a);
    match e {
        BoolError::Open { which, bad_edges } => format!(
            "{op}: {} is not a closed solid ({bad_edges} open edges), so it has no inside to {}; booleans need closed parts (box, cylinder, lathe, extrude, loft, a closed sweep, a merge of closed parts or a closed imported mesh)",
            if which == 0 {
                // Slice 39b: say which step made the open input, not only its name.
                if matches!(a.kind, PartKind::Merged) {
                    format!("part {al:?} (the result of an earlier union, cut, intersect or mw.merge)")
                } else {
                    format!("part {al:?}")
                }
            } else {
                b_label.to_string()
            },
            if op == "cut" { "cut" } else { "join" }
        ),
        BoolError::Empty => format!("{op}: {al:?} and {b_label} do not overlap, so the result is empty"),
        BoolError::Failed(m) => format!("{op}: could not {op} {al:?} with {b_label}: {m}"),
    }
}

/// Cutters grouped so the members of each group do not overlap one another (their boxes are
/// apart), so each group can be cut in one pass.
fn batches(bounds: &[(Vec3, Vec3)]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, bi) in bounds.iter().enumerate() {
        let apart = |j: usize| {
            let bj = bounds[j];
            bi.1.x < bj.0.x || bj.1.x < bi.0.x || bi.1.y < bj.0.y || bj.1.y < bi.0.y || bi.1.z < bj.0.z || bj.1.z < bi.0.z
        };
        match groups.iter_mut().find(|g| g.iter().all(|&j| apart(j))) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    groups
}

fn concat(surfs: &[&Surf]) -> Surf {
    let mut out = Surf::default();
    for s in surfs {
        let cmap: Vec<usize> = s.colors.iter().map(|c| intern(&mut out.colors, c)).collect();
        for c in &s.palette {
            intern(&mut out.palette, c);
        }
        let tmap: Vec<usize> = s.textures.iter().map(|t| intern(&mut out.textures, t)).collect();
        let mmap: Vec<usize> = s.materials.iter().map(|m| intern(&mut out.materials, m)).collect();
        for (k, t) in s.tris.iter().enumerate() {
            let mut t = t.clone();
            t.color_idx = cmap.get(t.color_idx).copied().unwrap_or(0);
            t.texture_idx = t.texture_idx.and_then(|i| tmap.get(i).copied());
            out.tris.push(t);
            out.tri_mat.push(s.tri_mat.get(k).copied().flatten().and_then(|i| mmap.get(i).copied()));
        }
        out.smooth |= s.smooth;
        out.general_unwrap |= s.general_unwrap;
        out.curved.extend(s.curved.iter().cloned());
    }
    out
}

/// `a op others` for parts: one pass per group of cutters that do not overlap one another.
pub fn boolean_parts(a: &Part, others: &[Part], op: BoolOp, cap_color: Option<&Color>, cap_mat: Option<&MaterialSpec>) -> Result<Part, String> {
    let opname = match op {
        BoolOp::Cut => "cut",
        BoolOp::Union => "union",
        BoolOp::Intersect => "intersect",
    };
    if others.is_empty() {
        return Err(format!("{opname}: give at least one part"));
    }
    if a.skin_binding.as_ref().is_some_and(|b| !matches!(b, crate::rig::SkinBinding::OnBone(_))) {
        return Err(format!("{opname}: {:?} is skinned; cut it before binding it to a rig", label_of(a)));
    }
    let (mut sa, merged) = surf_of(a)?;
    let mut cut_surfs = Vec::with_capacity(others.len());
    for o in others {
        let (s, _) = surf_of(o)?;
        cut_surfs.push(s);
    }
    let labels: Vec<String> = others.iter().map(|o| format!("{:?}", label_of(o))).collect();
    let groups = if op == BoolOp::Intersect {
        (0..others.len()).map(|i| vec![i]).collect()
    } else {
        batches(&cut_surfs.iter().map(|s| s.bounds()).collect::<Vec<_>>())
    };
    for g in groups {
        let members: Vec<&Surf> = g.iter().map(|&i| &cut_surfs[i]).collect();
        let sb = if members.len() == 1 { members[0].clone() } else { concat(&members) };
        let blabel = g.iter().map(|&i| labels[i].clone()).collect::<Vec<_>>().join(", ");
        let r = boolean(&sa.soup(), &sb.soup(), op).map_err(|e| bool_err(opname, a, &blabel, e))?;
        if r.tris.is_empty() {
            return Err(bool_err(opname, a, &blabel, BoolError::Empty));
        }
        if !r.crossed {
            let missed = match op {
                BoolOp::Cut => r.from_second == 0,
                BoolOp::Union => r.from_second > 0 && r.first_dropped == 0,
                BoolOp::Intersect => false,
            };
            if missed {
                push_note(CutNote::Warn {
                    code: "boolean_missed".into(),
                    message: format!(
                        "{opname}: {blabel} does not touch {:?}, so the {opname} changes nothing{}; move it onto the part (check its position and size against the part's bounds)",
                        label_of(a),
                        if op == BoolOp::Union { " but add a separate piece" } else { "" }
                    ),
                    part: a.name.clone(),
                    source_id: a.game.source_id,
                });
            }
        } else {
            for &i in &g {
                // A cutter whose own surface stayed wholly outside in a crossed group: say so.
                let _ = i;
            }
        }
        sa = combine(&sa, &sb, &r, cap_color, cap_mat);
        // Slice 39b: a boolean never returns an open result silently; it says so at this call.
        let bad = crate::boolean::soup_open_edges(&sa.soup());
        if bad > 0 {
            return Err(format!(
                "{opname}: the result of {:?} with {blabel} is not a closed solid ({bad} open edges where they touch); move one a little so they overlap clearly, or apart, or join them in one call (part.{opname}([...]))",
                label_of(a)
            ));
        }
    }
    Ok(finish(a, &merged, sa))
}

// ---------------------------------------------------------------------------------------------
// Solids for holes and lettering.

fn tri(v: [Vec3; 3], vn: Option<[Vec3; 3]>, uv: [[f64; 2]; 3]) -> Triangle {
    let n = v[1].sub(v[0]).cross(v[2].sub(v[0])).normalize();
    Triangle {
        v,
        normal: n,
        v_normals: vn.unwrap_or([n, n, n]),
        color_idx: 0,
        vertex_colors: None,
        uv,
        texture_idx: None,
        chip_role: ChipRole::None,
    }
}

fn frame_for(axis: Vec3) -> (Vec3, Vec3) {
    let helper = if axis.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    let e1 = helper.cross(axis).normalize();
    let e2 = axis.cross(e1).normalize();
    (e1, e2)
}

/// A closed solid of revolution about `axis` through `origin`: `profile` is (radius, height)
/// from the bottom up, every radius > 0; the ends are closed with flat caps.
fn lathe_soup(origin: Vec3, axis: Vec3, profile: &[(f64, f64)], sides: usize) -> Vec<Triangle> {
    let (e1, e2) = frame_for(axis);
    let ang = |k: usize| (k as f64 + 0.5) * std::f64::consts::TAU / sides as f64;
    let pt = |r: f64, h: f64, k: usize| {
        let a = ang(k % sides);
        origin.add(axis.scale(h)).add(e1.scale(r * a.cos())).add(e2.scale(r * a.sin()))
    };
    let radial = |k: usize| {
        let a = ang(k % sides);
        e1.scale(a.cos()).add(e2.scale(a.sin()))
    };
    let mut out = Vec::new();
    let n = profile.len();
    let (r0, h0) = profile[0];
    let (r1, h1) = profile[n - 1];
    let c0 = origin.add(axis.scale(h0));
    let c1 = origin.add(axis.scale(h1));
    for k in 0..sides {
        // Bottom cap (facing -axis).
        let (a, b) = (pt(r0, h0, k), pt(r0, h0, k + 1));
        let uvp = |p: Vec3| [p.sub(c0).dot(e1), p.sub(c0).dot(e2)];
        out.push(tri([c0, b, a], None, [[0.0, 0.0], uvp(b), uvp(a)]));
        // Top cap.
        let (a, b) = (pt(r1, h1, k), pt(r1, h1, k + 1));
        let uvq = |p: Vec3| [p.sub(c1).dot(e1), p.sub(c1).dot(e2)];
        out.push(tri([c1, a, b], None, [[0.0, 0.0], uvq(a), uvq(b)]));
        // Sides.
        for j in 0..n - 1 {
            let (ra, ha) = profile[j];
            let (rb, hb) = profile[j + 1];
            let p00 = pt(ra, ha, k);
            let p01 = pt(ra, ha, k + 1);
            let p10 = pt(rb, hb, k);
            let p11 = pt(rb, hb, k + 1);
            let slope = (ra - rb) / ((hb - ha).abs().max(1e-12));
            let nrm = |k: usize| radial(k).add(axis.scale(slope)).normalize();
            let u0 = ang(k) * ra.max(rb);
            let u1 = ang(k + 1) * ra.max(rb);
            let vn = [nrm(k), nrm(k + 1), nrm(k + 1)];
            out.push(tri([p00, p01, p11], Some(vn), [[u0, ha], [u1, ha], [u1, hb]]));
            let vn = [nrm(k), nrm(k + 1), nrm(k)];
            out.push(tri([p00, p11, p10], Some(vn), [[u0, ha], [u1, hb], [u0, hb]]));
        }
    }
    out
}

fn single_surf(tris: Vec<Triangle>, color: &Color, mat: Option<&MaterialSpec>, smooth: bool) -> Surf {
    let n = tris.len();
    Surf {
        tris,
        colors: vec![color.clone()],
        palette: vec![color.clone()],
        materials: mat.map(|m| vec![m.clone()]).unwrap_or_default(),
        tri_mat: if mat.is_some() { vec![Some(0); n] } else { vec![None; n] },
        smooth,
        ..Surf::default()
    }
}

/// Side axes for a named side: (u to the right as the side is seen, v up, outward normal), as
/// `part.text` lays out a decal.
fn side_axes(d: Direction) -> (Vec3, Vec3, Vec3) {
    let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
    match d {
        Direction::Front => (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)),
        Direction::Back => (v(-1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, -1.0)),
        Direction::Left => (v(0.0, 0.0, -1.0), v(0.0, 1.0, 0.0), v(1.0, 0.0, 0.0)),
        Direction::Right => (v(0.0, 0.0, 1.0), v(0.0, 1.0, 0.0), v(-1.0, 0.0, 0.0)),
        Direction::Up => (v(1.0, 0.0, 0.0), v(0.0, 0.0, -1.0), v(0.0, 1.0, 0.0)),
        Direction::Down => (v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0), v(0.0, -1.0, 0.0)),
    }
}

/// Rays against a surface.
struct Caster<'a> {
    s: &'a Surf,
    tree: Bvh,
}

impl<'a> Caster<'a> {
    fn new(s: &'a Surf) -> Self {
        let boxes: Vec<_> = s
            .tris
            .iter()
            .map(|t| {
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                for p in &t.v {
                    let a = p.to_array();
                    for k in 0..3 {
                        lo[k] = lo[k].min(a[k]);
                        hi[k] = hi[k].max(a[k]);
                    }
                }
                (lo, hi)
            })
            .collect();
        Self { s, tree: Bvh::build(&boxes) }
    }

    /// The first hit of `o + t·d` (t in `[0, tmax]`) on a face looking back at the ray: (t, normal).
    fn first(&self, o: Vec3, d: Vec3, tmax: f64) -> Option<(f64, Vec3)> {
        let mut cand = Vec::new();
        self.tree.ray(o.to_array(), d.to_array(), tmax, &mut cand);
        cand.sort_unstable();
        let mut best: Option<(f64, Vec3)> = None;
        for i in cand {
            let t = &self.s.tris[i as usize];
            let e1 = t.v[1].sub(t.v[0]);
            let e2 = t.v[2].sub(t.v[0]);
            let p = d.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-300 {
                continue;
            }
            let inv = 1.0 / det;
            let s = o.sub(t.v[0]);
            let u = s.dot(p) * inv;
            if !(-1e-9..=1.0 + 1e-9).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = d.dot(q) * inv;
            if v < -1e-9 || u + v > 1.0 + 1e-9 {
                continue;
            }
            let tt = e2.dot(q) * inv;
            if tt < 0.0 || tt > tmax {
                continue;
            }
            let n = e1.cross(e2).normalize();
            if n.dot(d) >= 0.0 {
                continue;
            }
            if best.is_none_or(|(bt, _)| tt < bt) {
                best = Some((tt, n));
            }
        }
        best
    }
}

/// Where a side's point (u, v) from the part's centre meets the surface.
fn parse_side(on: &str, what: &str) -> Result<DecalPlacement, String> {
    DecalPlacement::parse(on).map_err(|e| format!("{what}: {e}"))
}

fn sides_for(radius: f64) -> usize {
    // A chord of about half a millimetre, 16 to 96 sides.
    ((std::f64::consts::TAU * radius / 0.0005).ceil() as usize).clamp(16, 96)
}

/// `part.drill(diameter, on=, at=, depth=None, countersink=None)`.
pub fn drill(part: &Part, diameter: f64, on: &str, at: [f64; 2], depth: Option<f64>, countersink: Option<f64>) -> Result<Part, String> {
    if !(diameter.is_finite() && diameter > 0.0) {
        return Err(format!("drill: diameter {diameter} must be a positive number of metres"));
    }
    if let Some(d) = depth {
        if !(d.is_finite() && d > 0.0) {
            return Err(format!("drill: depth {d} must be a positive number of metres, or None to drill through"));
        }
    }
    if let Some(c) = countersink {
        if !(c.is_finite() && c > diameter) {
            return Err(format!("drill: countersink {c} must be a diameter larger than the hole's ({diameter})"));
        }
    }
    let side = match parse_side(on, "drill")? {
        DecalPlacement::Direction(d) => d,
        DecalPlacement::Around => return Err("drill: on='around' has no single direction; name a side ('front', 'top', ...)".into()),
    };
    let (sa, merged) = surf_of(part)?;
    let (lo, hi) = sa.bounds();
    let c = lo.add(hi).scale(0.5);
    let (u, v, n) = side_axes(side);
    let ext = hi.sub(lo).length() + diameter;
    let line = c.add(u.scale(at[0])).add(v.scale(at[1]));
    let start = line.add(n.scale(ext));
    let caster = Caster::new(&sa);
    let Some((t_hit, _)) = caster.first(start, n.scale(-1.0), 2.0 * ext) else {
        return Err(format!(
            "drill: a hole at {at:?} on the {on} of {:?} misses the part (at is metres from the part's centre as the side is seen, right and up)",
            label_of(part)
        ));
    };
    let entry = start.add(n.scale(-t_hit));
    let r = diameter * 0.5;
    let sides = sides_for(r);
    // The polygon's flats sit on the declared circle, so the hole is at least its size.
    let rv = r / (std::f64::consts::PI / sides as f64).cos();
    let m = r + 0.0002;
    let axis_in = n.scale(-1.0);
    // Profile (radius, height) along the outward normal from the entry point, bottom up: the
    // hole's floor (or beyond the far side), the countersink's 90° cone, and a margin outside.
    let bottom = depth.unwrap_or(2.0 * ext - t_hit);
    let mut prof: Vec<(f64, f64)> = vec![(rv, -bottom)];
    match countersink {
        Some(cs) => {
            let rc = cs * 0.5;
            let cone = rc - r;
            if cone >= bottom {
                return Err(format!("drill: the countersink ({cs}) is deeper than the hole ({bottom})"));
            }
            let rcv = rc / (std::f64::consts::PI / sides as f64).cos();
            prof.push((rv, -cone));
            prof.push((rcv, 0.0));
            prof.push((rcv + m, m));
        }
        None => prof.push((rv, m)),
    }
    let cutter = lathe_soup(entry, n, &prof, sides);
    let hole_mat = merged.material.clone().or_else(|| sa.materials.first().cloned());
    let mut sb = single_surf(cutter, &part.color, hole_mat.as_ref(), true);
    // The hole's wall is a round surface of known sides, so `faceted_curve` judges it by its own
    // segment turn rather than by guessing from the smoothed edges of the whole cut part.
    sb.curved.push(CurvedSurfaceInfo { turn_deg: 360.0 / sides as f64, radius: r });
    let r = boolean(&sa.soup(), &sb.soup(), BoolOp::Cut).map_err(|e| bool_err("drill", part, "the hole", e))?;
    if r.tris.is_empty() {
        return Err(bool_err("drill", part, "the hole", BoolError::Empty));
    }
    let out_s = combine(&sa, &sb, &r, None, None);
    let out = finish(part, &merged, out_s);
    push_note(CutNote::Hole(HoleRecord {
        source_id: part.game.source_id,
        part: part.name.clone(),
        diameter,
        at: entry,
        axis: axis_in,
        depth,
        countersink,
        on: on.trim().to_ascii_lowercase(),
    }));
    Ok(out)
}

/// `part.engrave(shape, depth, ...)` (raise = false) and `part.emboss(shape, height, ...)`.
#[allow(clippy::too_many_arguments)]
pub fn letter(
    part: &Part,
    shape: &Shape2D,
    amount: f64,
    raise: bool,
    on: &str,
    at: [f64; 2],
    color: Option<&Color>,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    let what = if raise { "emboss" } else { "engrave" };
    if !(amount.is_finite() && amount > 0.0) {
        return Err(format!("{what}: {} {amount} must be a positive number of metres", if raise { "height" } else { "depth" }));
    }
    if shape.polys.is_empty() {
        return Err(format!("{what}: the shape is empty"));
    }
    let placement = parse_side(on, what)?;
    let (sa, merged) = surf_of(part)?;
    let (lo, hi) = sa.bounds();
    let c = lo.add(hi).scale(0.5);
    let ext = hi.sub(lo).length() + amount;
    let caster = Caster::new(&sa);
    let mut overflow = 0usize;
    let mut total = 0usize;
    // Map each 2D point to (surface point, outward direction).
    let place: Box<dyn Fn([f64; 2]) -> Option<(Vec3, Vec3, bool)>> = match placement {
        DecalPlacement::Direction(d) => {
            let (u, v, n) = side_axes(d);
            let caster = &caster;
            Box::new(move |p: [f64; 2]| {
                let line = c.add(u.scale(at[0] + p[0])).add(v.scale(at[1] + p[1]));
                let start = line.add(n.scale(ext));
                caster.first(start, n.scale(-1.0), 2.0 * ext).map(|(t, nh)| (start.add(n.scale(-t)), n, nh.dot(n) >= 0.5))
            })
        }
        DecalPlacement::Around => {
            // Around the vertical axis through the centre: u along the circumference from the
            // front towards the right (+x), v up from the centre.
            let caster = &caster;
            let rad_at = move |theta: f64, y: f64| -> Option<(f64, Vec3)> {
                let dir = Vec3::new(theta.sin(), 0.0, theta.cos());
                let start = Vec3::new(c.x, y, c.z).add(dir.scale(ext));
                caster.first(start, dir.scale(-1.0), ext).map(|(t, nh)| (ext - t, nh))
            };
            let Some((r0, _)) = rad_at(at[0] / (0.5 * (hi.x - lo.x).max(hi.z - lo.z)).max(1e-6), c.y + at[1]) else {
                return Err(format!("{what}: on='around' finds no round side at height {} of {:?}", at[1], label_of(part)));
            };
            let theta0 = at[0] / r0.max(1e-9);
            Box::new(move |p: [f64; 2]| {
                let theta = theta0 + p[0] / r0.max(1e-9);
                let y = c.y + at[1] + p[1];
                let dir = Vec3::new(theta.sin(), 0.0, theta.cos());
                rad_at(theta, y).map(|(r, nh)| (Vec3::new(c.x, y, c.z).add(dir.scale(r)), dir, nh.dot(dir) >= 0.5))
            })
        }
    };
    // Points with their surface; a point that misses takes the mean depth of the others.
    let mut placed: Vec<Vec<Vec<(Vec3, Vec3)>>> = Vec::new();
    let mut fallback_n = Vec3::new(0.0, 0.0, 1.0);
    let mut sum_off = 0.0;
    let mut hits = 0usize;
    let mut raw: Vec<Vec<Vec<Option<(Vec3, Vec3)>>>> = Vec::new();
    for poly in &shape.polys {
        let mut rings = Vec::new();
        for ring in std::iter::once(&poly.outer).chain(poly.holes.iter()) {
            let mut rr = Vec::new();
            for &p in ring {
                total += 1;
                match place(p) {
                    Some((s, n, ok)) => {
                        if !ok {
                            overflow += 1;
                        }
                        fallback_n = n;
                        hits += 1;
                        sum_off += s.sub(c).dot(n);
                        rr.push(Some((s, n)));
                    }
                    None => {
                        overflow += 1;
                        rr.push(None);
                    }
                }
            }
            rings.push(rr);
        }
        raw.push(rings);
    }
    if hits == 0 {
        return Err(format!("{what}: {} at {at:?} on the {on} of {:?} misses the part", shape.label, label_of(part)));
    }
    let mean_off = sum_off / hits as f64;
    let _ = &mut fallback_n;
    for (pi, poly) in shape.polys.iter().enumerate() {
        let mut rings = Vec::new();
        for (ri, ring) in std::iter::once(&poly.outer).chain(poly.holes.iter()).enumerate() {
            let rr: Vec<(Vec3, Vec3)> = ring
                .iter()
                .enumerate()
                .map(|(k, &p)| match raw[pi][ri][k] {
                    Some(x) => x,
                    None => {
                        let (u, v, n) = match placement {
                            DecalPlacement::Direction(d) => side_axes(d),
                            DecalPlacement::Around => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), fallback_n),
                        };
                        let line = c.add(u.scale(at[0] + p[0])).add(v.scale(at[1] + p[1]));
                        (line.add(n.scale(mean_off - line.sub(c).dot(n))), n)
                    }
                })
                .collect();
            rings.push(rr);
        }
        placed.push(rings);
    }
    if overflow > 0 {
        let code = if shape.is_text { "text_overflow" } else { "shape_overflow" };
        push_note(CutNote::Warn {
            code: code.into(),
            message: format!(
                "{what}: {} does not fit the {on} of {:?} ({overflow} of {total} outline points fall off the face or onto a side facing away); make it smaller, move it (at=), or put it on a larger face",
                shape.label,
                label_of(part)
            ),
            part: part.name.clone(),
            source_id: part.game.source_id,
        });
    }
    // The prism: from `below` under the surface to `above` over it, along each point's direction.
    let (above, below) = if raise { (amount, (amount * 0.5).max(1e-5)) } else { ((amount * 0.5).max(2e-4).min(ext), amount) };
    let mut tris: Vec<Triangle> = Vec::new();
    for (pi, poly) in shape.polys.iter().enumerate() {
        // Caps: triangulate in 2D.
        let mut pts2: Vec<[f64; 2]> = Vec::new();
        let mut p3: Vec<(Vec3, Vec3)> = Vec::new();
        let mut rings_idx: Vec<Vec<usize>> = Vec::new();
        for (ri, ring) in std::iter::once(&poly.outer).chain(poly.holes.iter()).enumerate() {
            let mut idx = Vec::new();
            for (k, &p) in ring.iter().enumerate() {
                idx.push(pts2.len());
                pts2.push(p);
                p3.push(placed[pi][ri][k]);
            }
            rings_idx.push(idx);
        }
        let mut cap = crate::bool_tri::triangulate(&pts2, &rings_idx[0], &rings_idx[1..]);
        // Slice 39c, round 2: on a curved face a flat cap triangle across a wide stretch of the curve
        // dips into it (25 mm across a 40 mm radius sags 1.9 mm, more than a 1.2 mm emboss), so the
        // wall showed through the letters' tops as hair-thin slivers. Split the caps (and the rings'
        // edges with them) until every triangle's middle lies within 10% of the height of the surface.
        // A flat face never splits, so its lettering is unchanged. Lettering that overflows its face
        // (warned above) is not split either: its points off the face carry the sides' normals.
        if overflow == 0 {
            refine_letter_caps(&mut pts2, &mut p3, &mut cap, &mut rings_idx, &*place, 0.1 * amount);
        }
        let top = |i: usize| p3[i].0.add(p3[i].1.scale(above));
        let bot = |i: usize| p3[i].0.sub(p3[i].1.scale(below));
        for t in &cap {
            let uv = [pts2[t[0]], pts2[t[1]], pts2[t[2]]];
            tris.push(tri([top(t[0]), top(t[1]), top(t[2])], None, uv));
            tris.push(tri([bot(t[0]), bot(t[2]), bot(t[1])], None, [uv[0], uv[2], uv[1]]));
        }
        // Walls: the outer ring is counter-clockwise and holes clockwise, so (b_i, b_j, t_j)
        // faces out of the solid.
        for ri in 0..rings_idx.len() {
            let ring = &rings_idx[ri];
            let n = ring.len();
            let mut run = 0.0;
            for k in 0..n {
                let (i, j) = (ring[k], ring[(k + 1) % n]);
                let len = ((pts2[j][0] - pts2[i][0]).powi(2) + (pts2[j][1] - pts2[i][1]).powi(2)).sqrt();
                let (u0, u1) = (run, run + len);
                run += len;
                let h = above + below;
                tris.push(tri([bot(i), bot(j), top(j)], None, [[u0, 0.0], [u1, 0.0], [u1, h]]));
                tris.push(tri([bot(i), top(j), top(i)], None, [[u0, 0.0], [u1, h], [u0, h]]));
            }
        }
    }
    let col = color.cloned().unwrap_or_else(|| part.color.clone());
    let mat = material.cloned().or_else(|| merged.material.clone()).or_else(|| sa.materials.first().cloned());
    let sb = single_surf(tris, &col, mat.as_ref(), false);
    let op = if raise { BoolOp::Union } else { BoolOp::Cut };
    let r = boolean(&sa.soup(), &sb.soup(), op).map_err(|e| bool_err(what, part, &shape.label, e))?;
    if r.tris.is_empty() {
        return Err(bool_err(what, part, &shape.label, BoolError::Empty));
    }
    let out_s = combine(&sa, &sb, &r, None, None);
    Ok(finish(part, &merged, out_s))
}

/// Slice 39c, round 2: split a letter's cap triangles 1-to-4 (at most four rounds) while the middle of
/// any of them lies more than `tol` off the surface, placing each new point on the surface and putting
/// split ring edges' midpoints into the rings, so the walls still meet the caps edge to edge.
fn refine_letter_caps(
    pts2: &mut Vec<[f64; 2]>,
    p3: &mut Vec<(Vec3, Vec3)>,
    cap: &mut Vec<[usize; 3]>,
    rings: &mut [Vec<usize>],
    place: &dyn Fn([f64; 2]) -> Option<(Vec3, Vec3, bool)>,
    tol: f64,
) {
    let sag = |t: &[usize; 3], pts2: &[[f64; 2]], p3: &[(Vec3, Vec3)]| -> f64 {
        let c2 = [(pts2[t[0]][0] + pts2[t[1]][0] + pts2[t[2]][0]) / 3.0, (pts2[t[0]][1] + pts2[t[1]][1] + pts2[t[2]][1]) / 3.0];
        let Some((s, n, _)) = place(c2) else { return 0.0 };
        let flat = p3[t[0]].0.add(p3[t[1]].0).add(p3[t[2]].0).scale(1.0 / 3.0);
        s.sub(flat).dot(n).abs()
    };
    for _ in 0..4 {
        let worst = cap.iter().map(|t| sag(t, pts2, p3)).fold(0.0f64, f64::max);
        if !(worst > tol) {
            return;
        }
        let mut mids: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
        let mut mid = |a: usize, b: usize, pts2: &mut Vec<[f64; 2]>, p3: &mut Vec<(Vec3, Vec3)>| -> usize {
            let key = (a.min(b), a.max(b));
            if let Some(&m) = mids.get(&key) {
                return m;
            }
            let p = [(pts2[a][0] + pts2[b][0]) * 0.5, (pts2[a][1] + pts2[b][1]) * 0.5];
            let q = match place(p) {
                Some((s, n, _)) => (s, n),
                None => (p3[a].0.add(p3[b].0).scale(0.5), p3[a].1),
            };
            pts2.push(p);
            p3.push(q);
            mids.insert(key, pts2.len() - 1);
            pts2.len() - 1
        };
        let mut next = Vec::with_capacity(cap.len() * 4);
        for t in cap.iter() {
            let ab = mid(t[0], t[1], pts2, p3);
            let bc = mid(t[1], t[2], pts2, p3);
            let ca = mid(t[2], t[0], pts2, p3);
            next.push([t[0], ab, ca]);
            next.push([ab, t[1], bc]);
            next.push([ca, bc, t[2]]);
            next.push([ab, bc, ca]);
        }
        *cap = next;
        for ring in rings.iter_mut() {
            let n = ring.len();
            let mut out = Vec::with_capacity(n * 2);
            for k in 0..n {
                let (i, j) = (ring[k], ring[(k + 1) % n]);
                out.push(i);
                if let Some(&m) = mids.get(&(i.min(j), i.max(j))) {
                    out.push(m);
                }
            }
            *ring = out;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The asset's report.

fn walk_parts<'a>(nodes: &'a [SceneNode], out: &mut Vec<&'a Part>) {
    for n in nodes {
        match n {
            SceneNode::Part(p) => out.push(p),
            SceneNode::Group(g) => walk_parts(&g.children, out),
            _ => {}
        }
    }
}

fn r6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// `report["holes"]`: every drilled hole of a part in the asset, where it is now.
pub fn hole_reports(asset: &Asset) -> Vec<Value> {
    let mut parts: Vec<&Part> = Vec::new();
    walk_parts(&asset.children, &mut parts);
    let mut out = Vec::new();
    for note in &asset.cut_notes {
        let CutNote::Hole(h) = note else { continue };
        for p in parts.iter().filter(|p| p.game.source_id == h.source_id) {
            let at = p.transform.transform_point(h.at);
            let axis = p.transform.transform_normal(h.axis).normalize();
            out.push(json!({
                "part": p.name.clone().or_else(|| h.part.clone()),
                "diameter_m": r6(h.diameter),
                "diameter_mm": (h.diameter * 1e5).round() / 100.0,
                "at_m": [r6(at.x), r6(at.y), r6(at.z)],
                "axis": [r6(axis.x), r6(axis.y), r6(axis.z)],
                "on": h.on,
                "through": h.depth.is_none(),
                "depth_m": h.depth.map(r6),
                "countersink_m": h.countersink.map(r6),
            }));
        }
    }
    out
}

/// `hole_reports` as one JSON array, for the Python print step.
pub fn hole_reports_json(asset: &Asset) -> String {
    Value::Array(hole_reports(asset)).to_string()
}

/// The warnings the cuts left, for the checks.
pub fn warnings(asset: &Asset) -> Vec<ReportIssue> {
    let mut parts: Vec<&Part> = Vec::new();
    walk_parts(&asset.children, &mut parts);
    let mut out = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for note in &asset.cut_notes {
        let CutNote::Warn { code, message, part, source_id } = note else { continue };
        if seen.iter().any(|(c, m)| c == code && m == message) {
            continue;
        }
        seen.push((code.clone(), message.clone()));
        let name = parts.iter().find(|p| p.game.source_id == *source_id).and_then(|p| p.name.clone()).or_else(|| part.clone());
        let mut w = ReportIssue::new(code, message.clone());
        if let Some(n) = name {
            w.parts = Some(vec![n]);
        }
        out.push(w);
    }
    out
}
