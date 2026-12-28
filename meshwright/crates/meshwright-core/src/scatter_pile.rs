//! Slice 23c: `mw.scatter(..., pile=True)`, copies heaped on a surface, touching and not
//! passing through each other (fruit in a crate, logs on a stack, sacks on a cart).
//!
//! Each copy is dropped straight down, turned as the scatter turns it, until it meets the
//! surface or a copy already placed: the drop is the least of the vertical gaps between the
//! copy's corners and what lies under them, and between the corners of what lies under the copy
//! and the copy's own underside. Of several places tried for each copy the lowest is kept, so a
//! pile fills its hollows first and builds up in layers. Without `count=` (or `density=`) a pile
//! covers the surface once: every copy must rest on the surface itself.

use crate::math::{Aabb, Mat3, Vec3};
use crate::scatter::TriGrid;
use crate::terrain::tri_height_at;

/// Places tried for each copy; the lowest is kept.
pub const PILE_TRIES: usize = 8;
/// A copy settles this far into what holds it, so it touches.
pub const PILE_SETTLE_M: f64 = 0.0004;

/// The copies already piled.
#[derive(Default)]
pub struct Pile {
    placed: Vec<(Aabb, Vec<[Vec3; 3]>)>,
}

/// Where a dropped copy comes to rest.
#[derive(Debug, Clone, Copy)]
pub struct Rest {
    /// Height of the copy's base point.
    pub base_y: f64,
    /// It rests on the surface itself (not only on other copies).
    pub on_surface: bool,
}

fn aabb_of(tris: &[[Vec3; 3]]) -> Aabb {
    let pts: Vec<Vec3> = tris.iter().flat_map(|t| t.iter().copied()).collect();
    Aabb::from_points(&pts)
}

fn overlaps_xz(a: &Aabb, b: &Aabb) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.z <= b.max.z && b.min.z <= a.max.z
}

impl Pile {
    pub fn add(&mut self, tris: Vec<[Vec3; 3]>) {
        if tris.is_empty() {
            return;
        }
        self.placed.push((aabb_of(&tris), tris));
    }

    /// Drop a copy (`local`: its triangles with its base point at the origin, already turned)
    /// at `(x, z)` onto `surface` and the pile.
    pub fn drop(&self, local: &[[Vec3; 3]], x: f64, z: f64, surface: &TriGrid) -> Option<Rest> {
        if local.is_empty() {
            return None;
        }
        let shifted: Vec<[Vec3; 3]> = local.iter().map(|t| t.map(|v| Vec3::new(v.x + x, v.y, v.z + z))).collect();
        let foot = aabb_of(&shifted);
        let near: Vec<&(Aabb, Vec<[Vec3; 3]>)> = self.placed.iter().filter(|(b, _)| overlaps_xz(b, &foot)).collect();
        let top = near.iter().map(|(b, _)| b.max.y).fold(surface.bounds.max.y, f64::max) + 1.0;
        let down = Vec3::new(0.0, -1.0, 0.0);
        // Highest thing under a column, and whether it is the surface.
        let under = |px: f64, pz: f64| -> Option<(f64, bool)> {
            let mut best: Option<(f64, bool)> = None;
            let reach = top - surface.bounds.min.y + 1.0;
            if let Some(t) = surface.ray(Vec3::new(px, top, pz), down, reach) {
                best = Some((top - t, true));
            }
            for (b, tris) in &near {
                if px < b.min.x || px > b.max.x || pz < b.min.z || pz > b.max.z {
                    continue;
                }
                for t in tris {
                    if let Some(y) = tri_height_at(t, px, pz) {
                        if best.map_or(true, |(by, _)| y > by) {
                            best = Some((y, false));
                        }
                    }
                }
            }
            best
        };
        let mut need: Option<(f64, bool)> = None;
        let mut take = |y: f64, s: bool| {
            if need.map_or(true, |(n, _)| y > n + 1e-9) {
                need = Some((y, s));
            } else if let Some((n, ns)) = need {
                if (y - n).abs() <= 1e-9 && s && !ns {
                    need = Some((n, true));
                }
            }
        };
        // The copy's corners onto what lies under them.
        let mut seen: Vec<Vec3> = Vec::new();
        for t in &shifted {
            for &v in t {
                if seen.iter().any(|q| q.sub(v).length() < 1e-7) {
                    continue;
                }
                seen.push(v);
                if let Some((y, s)) = under(v.x, v.z) {
                    take(y - v.y, s);
                }
            }
        }
        // Corners of what lies under the copy onto the copy's underside.
        let lowest = |px: f64, pz: f64| -> Option<f64> {
            shifted.iter().filter_map(|t| tri_height_at(t, px, pz)).fold(None, |m: Option<f64>, y| Some(m.map_or(y, |m| m.min(y))))
        };
        let probe = Aabb { min: Vec3::new(foot.min.x, surface.bounds.min.y - 1.0, foot.min.z), max: Vec3::new(foot.max.x, top, foot.max.z) };
        let mut support: Vec<(Vec3, bool)> = Vec::new();
        for i in surface.query(probe) {
            for &v in &surface.tris[i as usize] {
                support.push((v, true));
            }
        }
        for (_, tris) in &near {
            for t in tris {
                for &v in t {
                    support.push((v, false));
                }
            }
        }
        for (s, on_surface) in support {
            if s.x < foot.min.x || s.x > foot.max.x || s.z < foot.min.z || s.z > foot.max.z {
                continue;
            }
            if let Some(y) = lowest(s.x, s.z) {
                take(s.y - y, on_surface);
            }
        }
        need.map(|(y, s)| Rest { base_y: y - PILE_SETTLE_M, on_surface: s })
    }
}

/// Piled copies that touch neither the surface nor another copy (within `tol`), with how far
/// each is from the surface.
pub fn loose_copies(copies: &[(String, Vec<[Vec3; 3]>)], surface: Option<&TriGrid>, tol: f64) -> Vec<(String, f64)> {
    let boxes: Vec<Aabb> = copies.iter().map(|c| aabb_of(&c.1)).collect();
    let mut out = Vec::new();
    for (i, (label, tris)) in copies.iter().enumerate() {
        if tris.is_empty() {
            continue;
        }
        let on_surface = surface.is_some_and(|g| tris.iter().any(|t| g.touches(*t, tol)));
        if on_surface {
            continue;
        }
        let on_copy = copies.iter().enumerate().any(|(j, (_, other))| {
            if i == j || boxes[i].distance_to(boxes[j]) > tol {
                return false;
            }
            let g = TriGrid::new(other.clone());
            tris.iter().any(|t| g.touches(*t, tol))
        });
        if !on_copy {
            let gap = surface
                .and_then(|g| tris.iter().flat_map(|t| t.iter()).filter_map(|v| g.nearest_within(*v, 1.0)).reduce(f64::min))
                .unwrap_or(1.0);
            out.push((label.clone(), gap));
        }
    }
    out
}

/// A copy's triangles turned by `rot`, its base point at the origin.
pub fn turned(local: &[[Vec3; 3]], rot: Mat3) -> Vec<[Vec3; 3]> {
    local.iter().map(|t| t.map(|v| rot.mul_vec(v))).collect()
}
