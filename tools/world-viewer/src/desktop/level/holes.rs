//! Coarser versions with holes in them. A wall that is closed on the model itself has to be closed
//! on every version of it, so a version that isn't gives way to the one before it.
use super::*;
use std::{collections::HashSet, sync::{Mutex, atomic::{AtomicUsize, Ordering::Relaxed}}};

/// Cells along the longest side of a model, as it is looked at.
const CELLS: f32 = 32.;
/// Directions from which it is looked at, all of them from a little above.
const SIDES: usize = 8;
/// The share of a model's closed surface that may be open on a version.
const OPEN: f32 = 0.05;

/// The nearest surface in each cell of one look at a mesh.
struct Look {
    wide: usize,
    nearest: Vec<f32>,
}
impl Look {
    fn at(mesh: &[[f32; 6]], turn: glam::Mat3, lo: Vec3, cell: f32, [wide, high]: [usize; 2]) -> Self {
        let mut nearest = vec![f32::INFINITY; wide * high];
        for tri in mesh.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|v| {
                let p = turn * Vec3::from_slice(&v) - lo;
                vec3(p.x / cell, p.y / cell, p.z)
            });
            let area = (b - a).truncate().perp_dot((c - a).truncate());
            if area.abs() < 1e-9 { continue; }
            let (from, to) = (a.min(b).min(c), a.max(b).max(c));
            let cells = |from: f32, to: f32, n: usize| {
                ((from - 0.5).ceil().max(0.) as usize)..((to + 0.5).floor().clamp(0., n as f32) as usize)
            };
            for y in cells(from.y, to.y, high) {
                for x in cells(from.x, to.x, wide) {
                    let p = vec2(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                    let v = p.perp_dot((c - a).truncate()) / area;
                    let w = (b - a).truncate().perp_dot(p) / area;
                    if v < 0. || w < 0. || v + w > 1. { continue; }
                    let z = a.z + v * (b.z - a.z) + w * (c.z - a.z);
                    let old = &mut nearest[y * wide + x];
                    *old = old.min(z);
                }
            }
        }
        Self { wide, nearest }
    }
    /// A cell and those around it.
    fn around(&self, x: usize, y: usize) -> impl Iterator<Item = f32> + '_ {
        (y - 1..=y + 1).flat_map(move |y| (x - 1..=x + 1).map(move |x| self.nearest[y * self.wide + x]))
    }
}

/// Whether `far` is open, or lies well behind, where `near` is a closed wall. Edges do not count.
fn open(near: &[[f32; 6]], far: &[[f32; 6]]) -> bool {
    let bounds = |turn: glam::Mat3| near.iter().map(|v| turn * Vec3::from_slice(v))
        .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let (lo, hi) = bounds(glam::Mat3::IDENTITY);
    let longest = (hi - lo).max_element();
    if !longest.is_finite() || longest <= 0. { return false; }
    let cell = longest / CELLS;
    let behind = (1.4 * cell).max(0.3);
    let (mut walls, mut holes) = (0, 0);
    for side in 0..SIDES {
        let yaw = std::f32::consts::TAU * side as f32 / SIDES as f32 + 0.3;
        let turn = glam::Mat3::from_rotation_x(0.25) * glam::Mat3::from_rotation_y(yaw);
        // The eye looks along -Z: turn it round, so that a smaller depth is nearer.
        let turn = glam::Mat3::from_diagonal(vec3(1., 1., -1.)) * turn;
        let (lo, hi) = bounds(turn);
        let size = [hi.x - lo.x, hi.y - lo.y].map(|s| (s / cell).ceil() as usize + 1);
        let [a, b] = [near, far].map(|mesh| Look::at(mesh, turn, lo, cell, size));
        for y in 1..size[1].saturating_sub(1) {
            for x in 1..size[0].saturating_sub(1) {
                let wall = a.around(x, y).fold(f32::NEG_INFINITY, f32::max);
                if wall.is_infinite() { continue; }
                walls += 1;
                holes += usize::from(b.around(x, y).fold(f32::INFINITY, f32::min) > wall + behind);
            }
        }
    }
    holes as f32 > walls as f32 * OPEN
}

/// The versions that are not drawn: the model's kind and the place in its `lod`.
pub(super) fn find(models: &Models) -> HashSet<(usize, usize)> {
    let pairs: Vec<_> = models.kinds.iter().enumerate().flat_map(|(i, kind)| {
        let versions = models.lods.get(&kind.id).map_or(&[][..], Vec::as_slice);
        versions.iter().enumerate().filter_map(move |(n, (_, far))| match (&kind.model, far) {
            (Shape::Rigid(near), Shape::Rigid(far)) if !near.mesh.is_empty() && !far.mesh.is_empty() =>
                Some((i, n, near, far)),
            _ => None,
        })
    }).collect();
    let (next, found) = (AtomicUsize::new(0), Mutex::new(HashSet::new()));
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 8);
    std::thread::scope(|s| {
        for _ in 0..workers.min(pairs.len()) {
            s.spawn(|| while let Some((i, n, near, far)) = pairs.get(next.fetch_add(1, Relaxed)) {
                if open(&near.mesh, &far.mesh) { found.lock().unwrap().insert((*i, *n)); }
            });
        }
    });
    let found = found.into_inner().unwrap();
    if !found.is_empty() {
        let mut names: Vec<_> = found.iter().map(|&(i, n)| {
            let id = &models.kinds[i].id;
            format!("{id} from {} m", models.lods[id][n].0)
        }).collect();
        names.sort();
        eprintln!("Versions with holes, not drawn: {}", names.join(", "));
    }
    found
}

#[test]
fn a_version_with_holes_is_not_drawn() {
    // A tower 6 m wide and 12 m high, its sides made of `n` by `n` squares.
    let tower = |n: usize, sides: usize, wide: f32| {
        let mut mesh = vec![];
        for side in 0..sides {
            let turn = glam::Mat3::from_rotation_y(std::f32::consts::FRAC_PI_2 * side as f32);
            let at = |x: usize, y: usize| {
                let p = turn * vec3(wide * (x as f32 / n as f32 - 0.5), 12. * y as f32 / n as f32, wide * 0.5);
                [p.x, p.y, p.z, 0.5, 0.5, 0.5]
            };
            for x in 0..n {
                for y in 0..n {
                    let [a, b, c, d] = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
                    mesh.extend([a, b, c, a, c, d]);
                }
            }
        }
        mesh
    };
    let near = tower(12, 4, 6.);
    assert!(!open(&near, &tower(1, 4, 6.)), "a plain closed tower will do");
    assert!(!open(&near, &tower(1, 4, 5.8)), "also one a little thinner");
    assert!(open(&near, &tower(1, 3, 6.)), "one side is missing");
    // The front stones stay and the wall between them goes, as on the castle's towers.
    let stones: Vec<_> = near.chunks(6).enumerate().filter(|(i, _)| i / 2 % 2 == 0).flat_map(|(_, s)| s.to_vec()).collect();
    assert!(open(&near, &stones), "the wall between the stones is missing");
    // A place holder without any surface asks nothing of its version.
    assert!(!open(&[[0.; 6]; 3], &near));
}
