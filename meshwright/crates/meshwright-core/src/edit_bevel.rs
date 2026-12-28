//! Slice 21: `part.bevel(edges, width, segments=2, profile=0.5, material=None)`.
//!
//! Each selected edge is replaced by a strip of `segments` faces whose cross-section follows a
//! superellipse `profile` (0.5 round, 0.25 a straight chamfer, towards 1 square, below 0.25
//! concave). Faces beside the edge shrink by `width`. Where bevelled edges meet, the strips are
//! mitred (two edges) or closed with a rounded corner patch (three or more); where a bevelled
//! edge ends at an unbevelled one, the strip ends in the neighbouring face.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::edit::{part_label, poly_normal, EFace, EditMesh, Selection};
use crate::material::MaterialSpec;
use crate::math::Vec3;
use crate::scene::Part;

struct VertexBevel {
    /// Faces round the vertex in order; face i runs from edge i-1 (incoming) to edge i (outgoing).
    faces: Vec<usize>,
    /// Other end of edge i.
    ends: Vec<usize>,
    bev: Vec<bool>,
    /// Slide point on unbevelled edge i (new vertex), if any.
    slides: Vec<Option<usize>>,
    /// Corner point of face i (for faces touching a bevelled edge).
    corners: Vec<Option<usize>>,
    /// Arc for bevelled edge i: points from face i's corner to face i+1's corner.
    arcs: Vec<Option<Vec<usize>>>,
}

fn superellipse(profile: f64, j: usize, segs: usize) -> (f64, f64) {
    let p = profile.clamp(0.02, 0.95);
    let r = 2f64.powf(4.0 * p - 1.0);
    let phi = std::f64::consts::FRAC_PI_2 * j as f64 / segs as f64;
    let c = phi.cos().abs().powf(2.0 / r);
    let s = phi.sin().abs().powf(2.0 / r);
    (c, s)
}

fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let mut out = [0.0; 3];
    for c in 0..3 {
        let mut m = a;
        for r in 0..3 {
            m[r][c] = b[r];
        }
        let d = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        out[c] = d / det;
    }
    Some(out)
}

/// Remove consecutive duplicates and back-and-forth spikes from a cyclic polygon.
fn clean_cycle(mut h: Vec<usize>) -> Vec<usize> {
    loop {
        let before = h.len();
        h.dedup();
        while h.len() > 1 && h[0] == *h.last().unwrap() {
            h.pop();
        }
        let n = h.len();
        if n < 3 {
            return Vec::new();
        }
        let mut removed = false;
        for i in 0..n {
            let prev = h[(i + n - 1) % n];
            let next = h[(i + 1) % n];
            if prev == next {
                // Remove h[i] and h[i+1] (the spike tip and its duplicate).
                let j = (i + 1) % n;
                let (a, b) = if i < j { (i, j) } else { (j, i) };
                h.remove(b);
                h.remove(a);
                removed = true;
                break;
            }
        }
        if !removed && h.len() == before {
            return h;
        }
    }
}

pub fn bevel(
    part: &Part,
    sel: &Selection,
    width: f64,
    segments: usize,
    profile: f64,
    material: Option<&MaterialSpec>,
) -> Result<Part, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!("width: invalid value {width}; must be a positive number of metres"));
    }
    if segments == 0 || segments > 16 {
        return Err(format!("segments: invalid value {segments}; must be between 1 and 16"));
    }
    if !profile.is_finite() || !(0.0..=1.0).contains(&profile) {
        return Err(format!(
            "profile: invalid value {profile}; must be between 0 and 1 (0.5 round, 0.25 straight)"
        ));
    }
    let label = part_label(part);
    let mut em = EditMesh::from_part(part)?;
    let was_closed = em.is_closed();
    let edges = em.resolve_edges(sel, "bevel", &label)?;
    let mat = material.map(|m| em.intern_material(m));
    let de = em.directed_edges();
    let bev_set: HashSet<(usize, usize)> = edges.iter().copied().collect();
    let is_bev = |a: usize, b: usize| bev_set.contains(&if a < b { (a, b) } else { (b, a) });
    for &(a, b) in &edges {
        if !de.contains_key(&(a, b)) || !de.contains_key(&(b, a)) {
            return Err(format!(
                "bevel: an edge of part {label:?} has a face on one side only (an open edge); \
                 bevel works on edges between two faces"
            ));
        }
    }
    let orig_normals: Vec<Vec3> = (0..em.faces.len()).map(|f| em.face_normal(f)).collect();
    let mut bverts: Vec<usize> = edges.iter().flat_map(|&(a, b)| [a, b]).collect();
    bverts.sort_unstable();
    bverts.dedup();

    // 1. Ring of faces round every vertex on a bevelled edge.
    let mut data: BTreeMap<usize, VertexBevel> = BTreeMap::new();
    let face_next = |f: usize, v: usize, em: &EditMesh| -> (usize, usize) {
        let vs = &em.faces[f].verts;
        let n = vs.len();
        let k = vs.iter().position(|&x| x == v).unwrap();
        (vs[(k + n - 1) % n], vs[(k + 1) % n])
    };
    for &v in &bverts {
        let start = em
            .faces
            .iter()
            .position(|f| f.verts.contains(&v))
            .ok_or_else(|| "bevel: internal error (vertex without face)".to_string())?;
        let mut faces = Vec::new();
        let mut ends = Vec::new();
        let mut f = start;
        loop {
            if em.faces[f].verts.iter().filter(|&&x| x == v).count() != 1 {
                return Err(format!("bevel: a face of part {label:?} touches a bevelled corner twice; cannot bevel there"));
            }
            let (_, nx) = face_next(f, v, &em);
            faces.push(f);
            ends.push(nx);
            let Some(&g) = de.get(&(nx, v)) else {
                return Err(format!(
                    "bevel: a bevelled edge of part {label:?} ends at an open boundary; bevel works on closed parts"
                ));
            };
            if g == start {
                break;
            }
            if faces.len() > 64 {
                return Err("bevel: too many faces round one vertex".into());
            }
            f = g;
        }
        let k = faces.len();
        let bev: Vec<bool> = (0..k).map(|i| is_bev(v, ends[i])).collect();
        data.insert(v, VertexBevel {
            faces,
            ends,
            bev,
            slides: vec![None; k],
            corners: vec![None; k],
            arcs: vec![None; k],
        });
    }

    // 2. Slide points on unbevelled edges next to bevelled ones.
    for (&v, d) in data.iter_mut() {
        let k = d.faces.len();
        let pv = em.verts[v];
        let dirs: Vec<Vec3> = d.ends.iter().map(|&e| em.verts[e].sub(pv).normalize()).collect();
        for i in 0..k {
            if d.bev[i] {
                continue;
            }
            let mut need = Vec::new();
            for j in [(i + k - 1) % k, (i + 1) % k] {
                if d.bev[j] && j != i {
                    let s = dirs[i].cross(dirs[j]).length();
                    if s < 0.05 {
                        return Err(format!(
                            "bevel: a bevelled edge of part {label:?} meets an unbevelled edge almost in line; cannot bevel there"
                        ));
                    }
                    need.push(width / s);
                }
            }
            if need.is_empty() {
                continue;
            }
            let dist = need.iter().sum::<f64>() / need.len() as f64;
            let len = em.verts[d.ends[i]].sub(pv).length();
            if dist >= 0.5 * len {
                return Err(format!(
                    "bevel: width {width} is too wide for part {label:?} (an edge beside a bevelled \
                     edge is only {len:.4} m long); use a width under about {:.4}",
                    0.45 * len * width / dist
                ));
            }
            d.slides[i] = Some(em.add_vert(pv.add(dirs[i].scale(dist))));
        }
    }

    // 3. Corner points of faces with bevelled edges.
    for (&v, d) in data.iter_mut() {
        let k = d.faces.len();
        let pv = em.verts[v];
        for i in 0..k {
            let ip = (i + k - 1) % k;
            match (d.bev[ip], d.bev[i]) {
                (true, true) => {
                    let n = orig_normals[d.faces[i]];
                    let d_out = em.verts[d.ends[i]].sub(pv).normalize();
                    let d_in = em.verts[d.ends[ip]].sub(pv).normalize();
                    let l_out = n.cross(d_out).normalize();
                    let l_in = n.cross(d_in).scale(-1.0).normalize();
                    let g = l_out.dot(l_in);
                    if 1.0 + g < 0.05 {
                        return Err(format!("bevel: a face of part {label:?} folds back on itself at a bevelled corner"));
                    }
                    let c = pv.add(l_out.add(l_in).scale(width / (1.0 + g)));
                    d.corners[i] = Some(em.add_vert(c));
                }
                (true, false) => d.corners[i] = d.slides[i],
                (false, true) => d.corners[i] = d.slides[ip],
                (false, false) => {}
            }
            if (d.bev[ip] || d.bev[i]) && d.corners[i].is_none() {
                return Err("bevel: internal error (missing corner)".into());
            }
        }
    }

    // 4. Arcs (shared when two strips meet in a mitre with the same ends).
    let mut arc_cache: HashMap<(usize, usize, usize), Vec<usize>> = HashMap::new();
    let keys: Vec<usize> = data.keys().copied().collect();
    for v in keys {
        let k = data[&v].faces.len();
        for i in 0..k {
            if !data[&v].bev[i] {
                continue;
            }
            let d = &data[&v];
            let i1 = (i + 1) % k;
            let (ca, cb) = (d.corners[i].unwrap(), d.corners[i1].unwrap());
            let one_sided = |fi: usize| {
                let ip = (fi + k - 1) % k;
                !(d.bev[ip] && d.bev[fi])
            };
            let pv = em.verts[v];
            let apex = if one_sided(i) || one_sided(i1) {
                pv
            } else {
                let dir = em.verts[d.ends[i]].sub(pv).normalize();
                let mid = em.verts[ca].add(em.verts[cb]).scale(0.5);
                pv.add(dir.scale(mid.sub(pv).dot(dir)))
            };
            let key = (v, ca.min(cb), ca.max(cb));
            let interior = if let Some(cached) = arc_cache.get(&key) {
                if ca < cb { cached.clone() } else { cached.iter().rev().copied().collect() }
            } else {
                let a = em.verts[ca].sub(apex);
                let b = em.verts[cb].sub(apex);
                let center = apex.add(a).add(b);
                let mut pts = Vec::new();
                for j in 1..segments {
                    let (c, s) = superellipse(profile, j, segments);
                    let p = center.sub(b.scale(c)).sub(a.scale(s));
                    pts.push(em.add_vert(p));
                }
                let stored = if ca < cb { pts.clone() } else { pts.iter().rev().copied().collect() };
                arc_cache.insert(key, stored);
                pts
            };
            let mut arc = vec![ca];
            arc.extend(interior);
            arc.push(cb);
            data.get_mut(&v).unwrap().arcs[i] = Some(arc);
        }
    }

    // 5. Strips along every bevelled edge.
    let mut new_ids = Vec::new();
    let mut new_faces: Vec<EFace> = Vec::new();
    for &(a, b) in &edges {
        // F1 runs a -> b, F2 runs b -> a.
        let f1 = de[&(a, b)];
        let da = &data[&a];
        let db = &data[&b];
        let ia = (0..da.faces.len()).find(|&i| da.ends[i] == b && da.faces[i] == f1).unwrap();
        let arc_a = da.arcs[ia].clone().unwrap(); // from C(F1, a) to C(F2, a)
        let f2 = de[&(b, a)];
        let ib = (0..db.faces.len()).find(|&i| db.ends[i] == a && db.faces[i] == f2).unwrap();
        let mut arc_b = db.arcs[ib].clone().unwrap(); // from C(F2, b) to C(F1, b)
        arc_b.reverse(); // now from C(F1, b) to C(F2, b)
        let src = em.faces[f1].clone();
        for j in 0..segments {
            let id = em.new_id();
            new_faces.push(EFace {
                verts: vec![arc_b[j], arc_a[j], arc_a[j + 1], arc_b[j + 1]],
                color_idx: src.color_idx,
                texture_idx: src.texture_idx,
                material_idx: mat.or(src.material_idx),
                id,
            });
            new_ids.push(id);
        }
    }

    // 6. Rebuild the loops of faces round bevelled vertices.
    let mut corner_seq: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (&v, d) in &data {
        let k = d.faces.len();
        for i in 0..k {
            let ip = (i + k - 1) % k;
            let seq = if d.bev[ip] || d.bev[i] {
                vec![d.corners[i].unwrap()]
            } else {
                let mut s = Vec::new();
                if let Some(x) = d.slides[ip] {
                    s.push(x);
                }
                s.push(v);
                if let Some(x) = d.slides[i] {
                    s.push(x);
                }
                s
            };
            corner_seq.insert((d.faces[i], v), seq);
        }
    }
    for fi in 0..em.faces.len() {
        let vs = em.faces[fi].verts.clone();
        if !vs.iter().any(|v| data.contains_key(v)) {
            continue;
        }
        let mut out = Vec::with_capacity(vs.len() + 4);
        for &v in &vs {
            match corner_seq.get(&(fi, v)) {
                Some(seq) => out.extend(seq.iter().copied()),
                None => out.push(v),
            }
        }
        out.dedup();
        em.faces[fi].verts = out;
    }

    // 7. Holes round each vertex: corner patches, strip ends.
    let mut directed: HashSet<(usize, usize)> = HashSet::new();
    for f in em.faces.iter().chain(new_faces.iter()) {
        let n = f.verts.len();
        for k in 0..n {
            directed.insert((f.verts[k], f.verts[(k + 1) % n]));
        }
    }
    for (&v, d) in &data {
        let k = d.faces.len();
        let mut h: Vec<usize> = Vec::new();
        for i in 0..k {
            let ip = (i + k - 1) % k;
            if d.bev[ip] || d.bev[i] {
                h.push(d.corners[i].unwrap());
            } else {
                h.push(v);
            }
            if d.bev[i] {
                let arc = d.arcs[i].as_ref().unwrap();
                h.extend(arc[1..arc.len() - 1].iter().copied());
            } else if let Some(s) = d.slides[i] {
                h.push(s);
            }
        }
        let h = clean_cycle(h);
        if h.len() < 3 {
            continue;
        }
        let neither: Vec<usize> = (0..k)
            .filter(|&i| !d.bev[(i + k - 1) % k] && !d.bev[i])
            .collect();
        if let Some(pos) = h.iter().position(|&x| x == v) {
            if neither.len() == 1 && h.iter().filter(|&&x| x == v).count() == 1 {
                // Strip end inside one face: replace v in that face by the path round the hole.
                let n = h.len();
                let path: Vec<usize> = (1..n).map(|j| h[(pos + j) % n]).collect();
                let fi = d.faces[neither[0]];
                let vs = em.faces[fi].verts.clone();
                let Some(kv) = vs.iter().position(|&x| x == v) else { continue };
                let m = vs.len();
                let (prev, next) = (vs[(kv + m - 1) % m], vs[(kv + 1) % m]);
                let repl: Vec<usize> = if path.first() == Some(&prev) && path.last() == Some(&next) {
                    path[1..path.len() - 1].to_vec()
                } else if path.first() == Some(&next) && path.last() == Some(&prev) {
                    path[1..path.len() - 1].iter().rev().copied().collect()
                } else {
                    return Err(format!("bevel: cannot end a bevel strip cleanly at a corner of part {label:?}"));
                };
                let mut out = vs[..kv].to_vec();
                out.extend(repl);
                out.extend(vs[kv + 1..].iter().copied());
                em.faces[fi].verts = out;
                continue;
            }
        }
        // Orient the hole as the twin of the strips and faces round it.
        let n = h.len();
        let same = (0..n).filter(|&j| directed.contains(&(h[j], h[(j + 1) % n]))).count();
        let opp = (0..n).filter(|&j| directed.contains(&(h[(j + 1) % n], h[j]))).count();
        let mut h = h;
        if same > opp {
            h.reverse();
        }
        let src = em.faces[d.faces[0]].clone();
        let pts: Vec<Vec3> = h.iter().map(|&x| em.verts[x]).collect();
        let nrm = poly_normal(&pts);
        let planar = pts.iter().all(|p| p.sub(pts[0]).dot(nrm).abs() < 1e-7);
        if h.len() == 3 || planar {
            let id = em.new_id();
            new_faces.push(EFace { verts: h.clone(), color_idx: src.color_idx, texture_idx: src.texture_idx, material_idx: mat.or(src.material_idx), id });
            new_ids.push(id);
        } else {
            // Fan from a centre: on a pure corner, pushed out to the profile's bulge.
            let pv = em.verts[v];
            let pure = neither.is_empty() && (0..k).all(|i| d.bev[i]);
            let avg = pts.iter().fold(Vec3::ZERO, |a, &p| a.add(p)).scale(1.0 / pts.len() as f64);
            let mut center = avg;
            if pure {
                let mut ata = [[0.0; 3]; 3];
                let mut atb = [0.0; 3];
                for &fi in &d.faces {
                    let nn = orig_normals[fi];
                    let row = [nn.x, nn.y, nn.z];
                    let rhs = nn.dot(pv) - width;
                    for r in 0..3 {
                        for c in 0..3 {
                            ata[r][c] += row[r] * row[c];
                        }
                        atb[r] += row[r] * rhs;
                    }
                }
                if let Some(o) = solve3(ata, atb) {
                    let o = Vec3::new(o[0], o[1], o[2]);
                    let pr = profile.clamp(0.02, 0.95);
                    let r = 2f64.powf(4.0 * pr - 1.0);
                    let x = 1.0 - 3f64.powf(-1.0 / r);
                    center = pv.add(o.sub(pv).scale(x));
                }
            }
            let ci = em.add_vert(center);
            let m = h.len();
            for j in 0..m {
                let id = em.new_id();
                new_faces.push(EFace {
                    verts: vec![h[j], h[(j + 1) % m], ci],
                    color_idx: src.color_idx,
                    texture_idx: src.texture_idx,
                    material_idx: mat.or(src.material_idx),
                    id,
                });
                new_ids.push(id);
            }
        }
    }
    em.faces.extend(new_faces);

    // 8. Check that no face turned over (width too large).
    for (fi, &n0) in orig_normals.iter().enumerate() {
        let pts = em.face_points(fi);
        let raw = crate::edit::poly_normal_raw(&pts);
        if pts.len() < 3 || raw.length() < 1e-14 || raw.normalize().dot(n0) < 0.5 {
            return Err(format!(
                "bevel: width {width} is too wide for part {label:?} (a face beside the bevel \
                 would turn inside out); use a smaller width"
            ));
        }
    }
    em.bevelled = true;
    em.last_new = new_ids;
    if was_closed && !em.is_closed() {
        return Err(format!(
            "bevel: could not bevel this combination of edges on part {label:?} cleanly ({} open \
             edges); bevel fewer edges at a time, or edges that meet at simpler corners",
            em.open_edge_count()
        ));
    }
    em.into_part(part, "bevel")
}
