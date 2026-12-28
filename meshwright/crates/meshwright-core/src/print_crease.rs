//! Slice 39b: a narrow gap in the crease where two overlapping solids of one print object meet is
//! not a print defect. The gap closes in print, which joins the two as the script meant.
//!
//! A gap reading (a ray from the print's surface along its normal that meets the print's surface
//! again within the process's minimum gap) is a crease when:
//! - the surface it starts on and the surface it meets lie on two different closed shells of the
//!   model (two parts, or two pieces of one `mw.merge`), and
//! - their faces there are not parallel (a slot's walls are), and
//! - walking from the start along the first shell's surface, toward the second, enters the second
//!   shell within a short reach (`reach`), or projecting back and forth between the two surfaces
//!   closes in to `touch` within that reach: the two meet there, so the gap is the V between them.
//!
//! A slot, a hole or a notch a `cut` made lies on one shell (its walls are one solid), and the
//! clearance of a fit lies between shells that never meet, so those stay gaps.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::print_checks::{shells, SourceInfo};
use crate::print_edit::ClosestBvh;

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn normal(t: &[[f64; 3]; 3]) -> [f64; 3] {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let l = len(n);
    if l > 0.0 {
        [n[0] / l, n[1] / l, n[2] / l]
    } else {
        [0.0; 3]
    }
}
fn add_s(a: [f64; 3], b: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

pub struct Creases {
    /// Every closed source part's triangles, tagged by shell.
    all: Option<ClosestBvh>,
    /// Per shell: the source part it belongs to, and its triangles.
    shell_part: Vec<u32>,
    shell_tris: Vec<Vec<[[f64; 3]; 3]>>,
    per_shell: RefCell<HashMap<u32, ClosestBvh>>,
    /// How far from the gap the two shells must meet (mm).
    reach: f64,
    /// How close two surfaces must come to count as meeting (mm).
    touch: f64,
}

impl Creases {
    /// `reach`: how far from a gap reading the two solids must meet for it to be their crease. A V
    /// of opening angle a has its gap g at g / (2 tan(a/2)) from the meeting line; where a rounded
    /// edge (radius r) meets a face the gap g is at about sqrt(2 r g) from it (1.3 mm for r = 2 mm,
    /// g = 0.4 mm). `touch`: surfaces this close meet (a quarter of the process's minimum gap: they
    /// fuse in print whatever the script meant).
    pub fn new(sources: &[SourceInfo], reach: f64, touch: f64) -> Self {
        let mut shell_part = Vec::new();
        let mut shell_tris: Vec<Vec<[[f64; 3]; 3]>> = Vec::new();
        let mut tris = Vec::new();
        let mut tag = Vec::new();
        for (pi, s) in sources.iter().enumerate() {
            if !s.closed || s.tris.is_empty() {
                continue;
            }
            let mut index: HashMap<[u64; 3], u32> = HashMap::new();
            let mut verts: Vec<[f64; 3]> = Vec::new();
            let mut itris: Vec<[u32; 3]> = Vec::with_capacity(s.tris.len());
            for t in &s.tris {
                let mut it = [0u32; 3];
                for (k, p) in t.iter().enumerate() {
                    let key = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
                    it[k] = *index.entry(key).or_insert_with(|| {
                        verts.push(*p);
                        (verts.len() - 1) as u32
                    });
                }
                itris.push(it);
            }
            for sh in shells(&verts, &itris) {
                let id = shell_part.len() as u32;
                shell_part.push(pi as u32);
                let st: Vec<[[f64; 3]; 3]> = sh.tris.iter().map(|&ti| s.tris[ti as usize]).collect();
                for t in &st {
                    tris.push(*t);
                    tag.push(id);
                }
                shell_tris.push(st);
            }
        }
        let all = (shell_part.len() > 1).then(|| ClosestBvh::new(tris, tag));
        Creases { all, shell_part, shell_tris, per_shell: RefCell::new(HashMap::new()), reach, touch }
    }

    /// Is the gap reading at `q` (on the print's surface, normal `n`, gap `g`) a crease? Returns
    /// the two source parts that meet there. `cell` is the print object's grid cell (mm).
    pub fn test(&self, q: [f64; 3], n: [f64; 3], g: f64, cell: f64) -> Option<(u32, u32)> {
        let all = self.all.as_ref()?;
        // The grid moves the print's surface up to about half a cell from the model's, so the
        // nearest shell may be the wrong one near a crease: of the two nearest shells within a cell,
        // take the one whose face looks the way the print's surface does.
        let n1 = all.nearest(q, f64::INFINITY)?;
        let na = match all.nearest_skipping(q, n1.dist + cell + 1e-6, all.tag[n1.tri as usize]) {
            Some(n2) if dot(normal(&all.tris[n2.tri as usize]), n) > dot(normal(&all.tris[n1.tri as usize]), n) => n2,
            _ => n1,
        };
        let sa = all.tag[na.tri as usize];
        let h = add_s(q, n, g);
        let nh = all.nearest(h, f64::INFINITY)?;
        let nb = if all.tag[nh.tri as usize] != sa {
            nh
        } else {
            // The ray met the shell it left: a slot or notch in one solid, unless another shell's
            // face lies within a cell there.
            all.nearest_skipping(h, nh.dist + cell + 1e-6, sa)?
        };
        let sb = all.tag[nb.tri as usize];
        if sb == sa {
            return None;
        }
        let n_a = normal(&all.tris[na.tri as usize]);
        let n_b = normal(&all.tris[nb.tri as usize]);
        // Toward where the two meet, along the first surface: against the second's normal.
        let along = dot(n_b, n_a);
        let proj = sub(n_b, [n_a[0] * along, n_a[1] * along, n_a[2] * along]);
        let pl = len(proj);
        if pl < 0.05 {
            // Parallel faces: a slot between them, not a V.
            return None;
        }
        let t = [-proj[0] / pl, -proj[1] / pl, -proj[2] / pl];
        // A second way: along the first surface toward the second's nearest point.
        let to_b = sub(nb.point, na.point);
        let tb = sub(to_b, [n_a[0] * dot(to_b, n_a), n_a[1] * dot(to_b, n_a), n_a[2] * dot(to_b, n_a)]);
        let tbl = len(tb);
        let eps = (0.25 * g).clamp(1e-4, 0.05);
        let mut cache = self.per_shell.borrow_mut();
        let bvh_b = cache
            .entry(sb)
            .or_insert_with(|| ClosestBvh::new(self.shell_tris[sb as usize].clone(), vec![0; self.shell_tris[sb as usize].len()]));
        const STEPS: usize = 24;
        let mut ways = vec![t];
        if tbl > 1e-9 {
            ways.push([tb[0] / tbl, tb[1] / tbl, tb[2] / tbl]);
        }
        for way in ways {
            for k in 0..=STEPS {
                let s = self.reach * k as f64 / STEPS as f64;
                let p = add_s(add_s(na.point, way, s), n_a, eps);
                if let Some(c) = bvh_b.nearest(p, f64::INFINITY) {
                    let cn = normal(&bvh_b.tris[c.tri as usize]);
                    if c.dist < 1e-9 || dot(sub(p, c.point), cn) < 0.0 {
                        return Some((self.shell_part[sa as usize], self.shell_part[sb as usize]));
                    }
                }
            }
        }
        // Else: project back and forth between the two surfaces from the gap. Where they meet
        // nearby (a V between two rounded edges), the points close in on the meeting line; across
        // a slot they stay the slot's width apart.
        if !cache.contains_key(&sa) {
            let st = self.shell_tris[sa as usize].clone();
            let k = st.len();
            cache.insert(sa, ClosestBvh::new(st, vec![0; k]));
        }
        let bvh_a = &cache[&sa];
        let bvh_b = &cache[&sb];
        let mut pb = nb.point;
        let mut d = f64::INFINITY;
        for _ in 0..40 {
            let Some(ca) = bvh_a.nearest(pb, f64::INFINITY) else { break };
            let Some(cb) = bvh_b.nearest(ca.point, f64::INFINITY) else { break };
            d = cb.dist;
            pb = cb.point;
            if d <= self.touch || len(sub(pb, q)) > self.reach {
                break;
            }
        }
        if d <= self.touch && len(sub(pb, q)) <= self.reach {
            return Some((self.shell_part[sa as usize], self.shell_part[sb as usize]));
        }
        None
    }
}
