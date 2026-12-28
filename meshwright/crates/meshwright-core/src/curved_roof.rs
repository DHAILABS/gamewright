//! Slice 11b: a curved roof whose eaves sweep up at the corners.
//!
//! `mw.curved_roof(width, height, depth=None, sides=4, upturn=..., curve=..., ...)` makes the cap
//! of a temple, pagoda, lantern or gazebo: a hip roof on a square, rectangular or regular polygon
//! plan whose slopes are concave (gentle at the eaves, steep near the top), whose eave line is
//! straight across the middle of each side and sweeps up into the corners, and whose corner tips
//! reach a little further out (`flare`). A rectangular plan gets a ridge along its longer side; the
//! top is a small flat seat (`top`) for a finial: `roof.at("top")` is its centre.
//!
//! The underside is flat (a soffit at the part's bottom, y = 0 before placing) except where the
//! upturned corners lift it, so `roof.place("bottom", at=box.at("top"))` seats it on what it
//! covers. Plan and heights: every eave point `E(s)` maps to a point `T(s)` on the ridge (the
//! centre for a polygon); the top surface runs from the eave to the seat along `T + (E - T) * r`,
//! rising as `(1 - curve) * t + curve * t^2`, plus the corner lift fading over the outer third.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::edit::{EFace, EditMesh};
use crate::material::MaterialSpec;
use crate::math::{Color, Vec3};
use crate::scene::Part;

/// The options of `curved_roof`.
#[derive(Debug, Clone)]
pub struct CurvedRoofSpec {
    /// Size left to right across the eaves' flats (metres).
    pub width: f64,
    /// Size front to back for a 4-sided plan (defaults to `width`); a longer side makes a ridge.
    pub depth: Option<f64>,
    /// Height from the soffit (the bottom) to the top seat (metres).
    pub height: f64,
    /// Number of sides of the plan (3 to 12; a rectangle when 4 with `depth`).
    pub sides: usize,
    /// How far the corner tips rise above the middle of the eaves (metres).
    pub upturn: Option<f64>,
    /// How concave the slopes are, 0 (straight) to 1.
    pub curve: f64,
    /// How much further out the corner tips reach, as a fraction of their distance from the top.
    pub flare: f64,
    /// Thickness of the roof at its eaves (metres).
    pub thickness: Option<f64>,
    /// Radius of the flat seat at the top (metres).
    pub top: Option<f64>,
    /// Segments along each side of the eaves.
    pub segments: Option<usize>,
    /// Rings from the eaves to the top.
    pub rings: Option<usize>,
    pub material: Option<MaterialSpec>,
    pub color: Color,
    pub name: Option<String>,
}

fn err(msg: impl AsRef<str>) -> String {
    format!("curved_roof: {}", msg.as_ref())
}

/// The plan: corners counter-clockwise seen from above (x towards -z ... any consistent order;
/// the mesh is oriented afterwards) and the ridge half-length along x (or z when deeper).
struct Plan {
    corners: Vec<(f64, f64)>,
    ridge_x: f64,
    ridge_z: f64,
}

fn plan(spec: &CurvedRoofSpec) -> Result<Plan, String> {
    let w = spec.width;
    let d = spec.depth.unwrap_or(w);
    if spec.sides == 4 {
        let (hx, hz) = (0.5 * w, 0.5 * d);
        let corners = vec![(hx, hz), (hx, -hz), (-hx, -hz), (-hx, hz)];
        let (ridge_x, ridge_z) = if w >= d { (hx - hz, 0.0) } else { (0.0, hz - hx) };
        return Ok(Plan { corners, ridge_x, ridge_z });
    }
    if (d - w).abs() > 1e-9 {
        return Err(err(format!(
            "depth= is only for a 4-sided plan (a rectangle); a {}-sided plan is regular, so give width= only",
            spec.sides
        )));
    }
    let n = spec.sides;
    let apothem = 0.5 * w;
    let r = apothem / (PI / n as f64).cos();
    // A flat side faces the front (+z).
    let corners = (0..n)
        .map(|k| {
            let a = 0.5 * PI + PI / n as f64 - 2.0 * PI * k as f64 / n as f64;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    Ok(Plan { corners, ridge_x: 0.0, ridge_z: 0.0 })
}

/// Build the roof part.
pub fn curved_roof(spec: &CurvedRoofSpec) -> Result<Part, String> {
    let fin = |v: f64| v.is_finite();
    if !(fin(spec.width) && spec.width > 0.0) {
        return Err(err(format!("width must be a positive number of metres, got {}", spec.width)));
    }
    if let Some(d) = spec.depth {
        if !(fin(d) && d > 0.0) {
            return Err(err(format!("depth must be a positive number of metres, got {d}")));
        }
    }
    if !(fin(spec.height) && spec.height > 0.0) {
        return Err(err(format!("height must be a positive number of metres, got {}", spec.height)));
    }
    if !(3..=12).contains(&spec.sides) {
        return Err(err(format!("sides must be 3 to 12, got {}", spec.sides)));
    }
    if !(fin(spec.curve) && (0.0..=1.0).contains(&spec.curve)) {
        return Err(err(format!("curve must be between 0 (straight slopes) and 1, got {}", spec.curve)));
    }
    if !(fin(spec.flare) && (0.0..=0.5).contains(&spec.flare)) {
        return Err(err(format!("flare must be between 0 and 0.5, got {}", spec.flare)));
    }
    let span = spec.width.min(spec.depth.unwrap_or(spec.width));
    let h = spec.height;
    let thick = spec.thickness.unwrap_or((0.06 * span).clamp(0.004, 0.25).min(0.3 * h));
    if !(fin(thick) && thick > 0.0) {
        return Err(err(format!("thickness must be a positive number of metres, got {thick}")));
    }
    if thick >= 0.8 * h {
        return Err(err(format!(
            "thickness {thick:.4} m leaves no slope under a height of {h:.4} m; make the roof taller or thinner"
        )));
    }
    let upturn = spec.upturn.unwrap_or(0.35 * h);
    if !(fin(upturn) && upturn >= 0.0) {
        return Err(err(format!("upturn must be zero or a positive number of metres, got {upturn}")));
    }
    if upturn > h - thick {
        return Err(err(format!(
            "upturn {upturn:.4} m lifts the corners above the top (height {h:.4} m less thickness {thick:.4} m)"
        )));
    }
    let top = spec.top.unwrap_or((0.05 * span).max(0.004));
    if !(fin(top) && top > 0.0 && top < 0.4 * span) {
        return Err(err(format!(
            "top (the radius of the flat seat for a finial) must be above 0 and under {:.4} m, got {top}",
            0.4 * span
        )));
    }
    let segs = spec.segments.unwrap_or(8).max(2);
    let segs = segs + segs % 2; // even: a vertex at the middle of every side
    if segs > 64 {
        return Err(err(format!("segments must be at most 64, got {segs}")));
    }
    let rings = spec.rings.unwrap_or(6).clamp(2, 32);
    let pl = plan(spec)?;
    let n = pl.corners.len();

    // Perimeter samples: (eave point in plan, cornerness u in [0, 1]). Denser near the corners,
    // where the eave line bends up.
    let half = segs / 2;
    let mut perim: Vec<((f64, f64), f64)> = Vec::with_capacity(n * segs);
    for k in 0..n {
        let a = pl.corners[k];
        let b = pl.corners[(k + 1) % n];
        for i in 0..segs {
            // i = 0 is the corner a, i = half the middle, towards b after.
            let (frac, u) = if i <= half {
                let j = half - i; // from the middle (0) to the corner (half)
                let uu = (0.5 * PI * j as f64 / half as f64).sin();
                (0.5 - 0.5 * uu, uu)
            } else {
                let j = i - half;
                let uu = (0.5 * PI * j as f64 / half as f64).sin();
                (0.5 + 0.5 * uu, uu)
            };
            perim.push(((a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac), u));
        }
    }
    let ridge_of = |p: (f64, f64)| -> (f64, f64) {
        (p.0.clamp(-pl.ridge_x, pl.ridge_x), p.1.clamp(-pl.ridge_z, pl.ridge_z))
    };
    // Plan distance from the ridge to the middle of the nearest side: the seat's scale.
    let reach = 0.5 * span;
    let tau = (top / reach).clamp(0.01, 0.9);
    let curve = spec.curve;
    let profile = |t: f64| (1.0 - curve) * t + curve * t * t;
    // The corner lift fades over the outer third of the slope (top) and the outer quarter of
    // the soffit (underside).
    let fade = |t: f64, w: f64| if t >= w { 0.0 } else { (1.0 - t / w).powi(2) };
    let lift = |u: f64| upturn * u.powf(2.6);
    let flare = spec.flare;

    let mut verts: Vec<Vec3> = Vec::new();
    let np = perim.len();
    let ring_at = |verts: &mut Vec<Vec3>, f: &dyn Fn(usize) -> Vec3| -> Vec<usize> {
        let base = verts.len();
        for i in 0..np {
            verts.push(f(i));
        }
        (base..base + np).collect()
    };
    let eave_plan = |i: usize| -> ((f64, f64), (f64, f64), f64) {
        let (e, u) = perim[i];
        let t = ridge_of(e);
        let grow = 1.0 + flare * u.powi(3);
        ((t.0 + (e.0 - t.0) * grow, t.1 + (e.1 - t.1) * grow), t, u)
    };
    // Hip ridges: the corner columns stand a little proud of the slopes, so the hips stay crisp
    // lines in every style (the slopes either side bend away from them).
    let ridge_h = 0.3 * thick;
    let is_hip = |i: usize| i % segs == 0;
    // Top surface rings from the eave (j = 0) to the seat (j = rings), packed towards the eave
    // where the corners' lift fades.
    let mut top_rings: Vec<Vec<usize>> = Vec::with_capacity(rings + 1);
    for j in 0..=rings {
        let t = (j as f64 / rings as f64).powf(1.4);
        let r = 1.0 - t * (1.0 - tau);
        let ring = ring_at(&mut verts, &|i| {
            let (e, c, u) = eave_plan(i);
            let x = c.0 + (e.0 - c.0) * r;
            let z = c.1 + (e.1 - c.1) * r;
            let hip = if is_hip(i) { ridge_h * (1.0 - t.powi(4)) } else { 0.0 };
            let y = thick + (h - thick) * profile(t) + lift(u) * fade(t, 0.34) + hip;
            Vec3::new(x, y, z)
        });
        top_rings.push(ring);
    }
    // Underside rings: the soffit lifted at the corners, flat inside.
    let soffit_w = 0.25;
    let soffit_rings = 2_usize;
    let mut bottom_rings: Vec<Vec<usize>> = Vec::with_capacity(soffit_rings + 1);
    for j in 0..=soffit_rings {
        let t = soffit_w * j as f64 / soffit_rings as f64;
        let r = 1.0 - t * (1.0 - tau);
        let ring = ring_at(&mut verts, &|i| {
            let (e, c, u) = eave_plan(i);
            let x = c.0 + (e.0 - c.0) * r;
            let z = c.1 + (e.1 - c.1) * r;
            Vec3::new(x, lift(u) * fade(t, soffit_w), z)
        });
        bottom_rings.push(ring);
    }

    let mut faces: Vec<Vec<usize>> = Vec::new();
    let quad_strip = |faces: &mut Vec<Vec<usize>>, a: &[usize], b: &[usize]| {
        for i in 0..np {
            let i1 = (i + 1) % np;
            faces.push(vec![a[i], a[i1], b[i1], b[i]]);
        }
    };
    for j in 0..rings {
        quad_strip(&mut faces, &top_rings[j], &top_rings[j + 1]);
    }
    // Seat.
    faces.push(top_rings[rings].clone());
    // Fascia: the eave's edge from the underside up to the top surface.
    quad_strip(&mut faces, &bottom_rings[0], &top_rings[0]);
    for j in 0..soffit_rings {
        quad_strip(&mut faces, &bottom_rings[j + 1], &bottom_rings[j]);
    }
    // Flat soffit.
    let mut soffit = bottom_rings[soffit_rings].clone();
    soffit.reverse();
    faces.push(soffit);

    // Orient outwards: the enclosed volume must be positive.
    let mut vol = 0.0;
    for f in &faces {
        for k in 1..f.len() - 1 {
            vol += verts[f[0]].dot(verts[f[k]].cross(verts[f[k + 1]]));
        }
    }
    if vol < 0.0 {
        for f in &mut faces {
            f.reverse();
        }
    }

    let mut em = EditMesh {
        vert_ids: (0..verts.len() as u64).collect(),
        verts,
        faces: Vec::new(),
        colors: vec![spec.color.clone()],
        palette_colors: Vec::new(),
        textures: Vec::new(),
        materials: spec.material.iter().cloned().collect(),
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
        .map(|(i, f)| EFace {
            verts: f,
            color_idx: 0,
            texture_idx: None,
            material_idx: if spec.material.is_some() { Some(0) } else { None },
            id: nv + i as u64,
        })
        .collect();
    em.next_id = nv + em.faces.len() as u64;
    em.palette_colors = match spec.material {
        Some(ref m) => m.palette_colors(),
        None => vec![spec.color.clone()],
    };
    em.lineage = em.geometry_hash();
    if !em.is_closed() {
        return Err(err("internal error: the roof is not closed"));
    }
    let name = spec.name.clone().unwrap_or_else(|| "curved_roof".to_string());
    let mut src = Part::new_box(1.0, 1.0, 1.0, spec.color.clone(), None, Some(name))?;
    // Smooth across the slopes, crisp along the hips and the eave's edges.
    src.smooth_crease = Some(CURVED_ROOF_CREASE_DEG);
    em.into_part(&src, "curved_roof")
}

/// Smoothing crease of a curved roof: its slopes bend by a few degrees per ring, its hips and
/// the fascia's edges by much more.
pub const CURVED_ROOF_CREASE_DEG: f64 = 20.0;
