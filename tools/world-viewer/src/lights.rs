//! Local lights for 3D scenes. A game keeps a plain list. Each frame the
//! renderer packs the ones that matter near the camera's focus and sorts
//! them into a grid, with separate height slices near the player in a
//! landscape, so a pixel weighs only lights that can reach its part of the world.
//!
//! ```
//! use glam::Vec3;
//! use world_viewer::lights::{Light, pack};
//! let lantern = Light::point(Vec3::new(2., 3., 0.), 9., Vec3::new(8., 5., 2.));
//! let (block, dropped) = pack(&[lantern], Vec3::ZERO);
//! assert_eq!((block[0], dropped), (1., 0));
//! ```
use glam::Vec3;
mod rect;
pub use rect::RectLight;

pub(crate) const RECT_FLOATS: usize = 8 * MAX;

/// Lights shaded per pixel in one frame. More can exist in the scene.
pub const MAX: usize = 64;
/// Lights that can cast shadows in one frame.
pub const SHADOWED: usize = 2;
/// The nearest surface a shadow-casting light can see, in metres.
pub(crate) const SHADOW_NEAR: f32 = 0.05;
/// One count vector followed by three vectors per light.
pub const FLOATS: usize = 4 + MAX * 12;
/// Prepend to a scene shader, then declare `array<LocalLight,64>` in a uniform.
pub const WGSL: &str = include_str!("lights.wgsl");

/// Half-angles in radians. Full brightness inside `inner`, none beyond `outer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub direction: Vec3,
    pub inner: f32,
    pub outer: f32,
}
/// `color` is linear RGB radiance one metre away. Values above one are
/// normal: brightness falls with the square of distance and ends at `range`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub position: Vec3,
    pub range: f32,
    pub color: Vec3,
    pub cone: Option<Cone>,
    /// Models and characters block this light. Set with `shadowed`.
    pub shadow: bool,
}
impl Light {
    pub fn point(position: Vec3, range: f32, color: Vec3) -> Self {
        Self {
            position,
            range,
            color,
            cone: None,
            shadow: false,
        }
    }
    /// Let models and characters cast shadows in this light: a hearth, a
    /// brazier, the one lamp in a cellar. The two such lights that matter most
    /// near the player cast shadows each frame. Any others still give light.
    /// The ground receives shadows and casts none, as with the sun.
    pub fn shadowed(mut self) -> Self {
        self.shadow = true;
        self
    }
    pub fn spot(position: Vec3, direction: Vec3, range: f32, color: Vec3, cone: [f32; 2]) -> Self {
        Self {
            position,
            range,
            color,
            cone: Some(Cone {
                direction,
                inner: cone[0],
                outer: cone[1],
            }),
            shadow: false,
        }
    }
    /// A light that cannot change a pixel never takes one of the slots.
    fn usable(&self) -> bool {
        let finite = self.position.is_finite() && self.color.is_finite() && self.range.is_finite();
        let aimed = self.cone.is_none_or(|c| {
            c.direction.try_normalize().is_some()
                && c.outer > 0.
                && c.outer < std::f32::consts::FRAC_PI_2
                && (0. ..=c.outer).contains(&c.inner)
        });
        finite && aimed && self.range > 0. && self.color.max_element() > 0. && self.color.min_element() >= 0.
    }
}

/// Choose up to MAX lights and lay them out for the shader. Lights whose
/// range reaches `focus` come first, then the nearest. Ties keep list order,
/// so the same scene always picks the same lights. Returns how many usable
/// lights did not fit.
pub fn pack(lights: &[Light], focus: Vec3) -> ([f32; FLOATS], usize) {
    pack_scene(lights, &[], focus, &mut [])
}

// The public point/spot block and its layout stay unchanged. Each selected
// rectangle uses one ordinary grid bit plus two vectors at the same index.
pub(crate) fn pack_scene(
    lights: &[Light], rects: &[RectLight], focus: Vec3, shapes: &mut [f32],
) -> ([f32; FLOATS], usize) {
    let focus = if focus.is_finite() { focus } else { Vec3::ZERO };
    let mut ranked: Vec<(f32, f32, usize)> = lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.usable())
        .map(|(i, l)| {
            let d = l.position.distance(focus);
            ((d - l.range).max(0.), d, i)
        })
        .collect();
    ranked.extend(rects.iter().enumerate().filter_map(|(i, panel)| {
        let d = panel.distance(focus)?;
        Some(((d - panel.range).max(0.), d, lights.len() + i))
    }));
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let dropped = ranked.len().saturating_sub(MAX);
    ranked.truncate(MAX);
    let mut block = [0.; FLOATS];
    block[0] = ranked.len() as f32;
    // The second and third numbers name the slots that cast shadows, counted from one.
    let casting = ranked.iter().enumerate().filter(|(_, r)| {
        match lights.get(r.2) {
            Some(l) => l.shadow,
            None => rects[r.2 - lights.len()].shadow,
        }
    });
    for (n, (slot, _)) in casting.take(SHADOWED).enumerate() {
        block[1 + n] = (slot + 1) as f32;
    }
    for (slot, (_, _, i)) in ranked.iter().enumerate() {
        let Some(l) = lights.get(*i) else {
            let at = 4 + slot * 12;
            rects[*i - lights.len()].write(&mut block[at..at + 12], &mut shapes[slot*8..slot*8 + 8]);
            continue;
        };
        // A point light passes the cone test for every direction.
        let (aim, cos_inner, cos_outer) = match l.cone {
            Some(c) => {
                let outer = c.outer.cos();
                (c.direction.normalize(), c.inner.cos().max(outer + 1e-4), outer)
            }
            None => (Vec3::ZERO, -1.5, -2.),
        };
        let at = 4 + slot * 12;
        block[at..at + 4].copy_from_slice(&l.position.extend(l.range).to_array());
        block[at + 4..at + 8].copy_from_slice(&l.color.extend(cos_inner).to_array());
        block[at + 8..at + 12].copy_from_slice(&aim.extend(cos_outer).to_array());
    }
    (block, dropped)
}

/// A point never needs the two panel vectors at its slot. Pack its position,
/// colour and falloff there, with the range arithmetic done once. The
/// first w is negative for these points, positive for a panel's half width
/// and zero for other lights. Leave the shared LocalLight block intact.
pub(crate) fn pack_points(block: &[f32; FLOATS], shapes: &mut [f32]) {
    let lamps = block[4..].chunks_exact(12).take(block[0] as usize);
    for (i, (lamp, pair)) in lamps.zip(shapes.chunks_exact_mut(8)).enumerate() {
        if lamp[11] != -2. || block[1..3].contains(&((i + 1) as f32)) {
            continue;
        }
        let range2 = lamp[3] * lamp[3];
        let inv = range2.recip();
        if !range2.is_normal() || !inv.is_normal() { continue; }
        pair[..3].copy_from_slice(&lamp[..3]);
        pair[3] = -range2;
        pair[4..7].copy_from_slice(&lamp[4..7]);
        pair[7] = inv;
    }
}

/// Cells along each side of the light grid, and the side of a cell in metres.
pub(crate) const GRID: usize = 64;
pub(crate) const CELL: f32 = 4.;
/// The side of a cell of the wide grid. `scene_response` knows it is eight times CELL.
const WIDE: f32 = 8. * CELL;
/// Rows of both grids in one picture, the wide one below the fine one.
pub(crate) const ROWS: usize = 2 * GRID;
/// Which packed lights can reach each cell of a square of ground around the
/// focus, one bit per slot, so a pixel only weighs the lights near it. A wide
/// grid of as many cells goes on where the fine one ends, so a lamp in the
/// distance costs nothing but where it stands.
pub(crate) struct Cells {
    /// The world x and z of the first corner of the fine and of the wide grid.
    pub origin: [f32; 2],
    pub wide_origin: [f32; 2],
    /// Row by row along z, `GRID` cells of x in each. First the fine grid, then the wide.
    pub masks: Vec<[u32; 2]>,
    /// The lights that reach past the wide grid's edge, for pixels beyond it.
    pub outside: [u32; 2],
}
/// Sort a packed block's lights into the grid. A light is listed in every
/// cell its range touches at any height, so leaving the others out changes
/// no pixel. Without `far` there is no wide grid, and `outside` holds the lights that
/// reach past the fine one.
pub(crate) fn cells(block: &[f32; FLOATS], focus: Vec3, far: bool) -> Cells {
    fill_grids(block, focus, far, vec![[0; 2]; ROWS * GRID], [0; 2])
}

fn fill_grids(
    block: &[f32; FLOATS], focus: Vec3, far: bool, mut masks: Vec<[u32; 2]>, keep: [u32; 2],
) -> Cells {
    let focus = if focus.is_finite() { focus } else { Vec3::ZERO };
    let (fine, wide) = masks[..ROWS * GRID].split_at_mut(GRID * GRID);
    let (origin, outside) = fill(block, focus, CELL, fine, keep);
    if !far {
        // So far away that no pixel falls into it.
        return Cells { origin, wide_origin: [1e30; 2], masks, outside };
    }
    let (wide_origin, outside) = fill(block, focus, WIDE, wide, keep);
    Cells { origin, wide_origin, masks, outside }
}
/// One of the grids: its first corner, and the lights that reach past its edge.
fn fill(
    block: &[f32; FLOATS], focus: Vec3, cell: f32, masks: &mut [[u32; 2]], keep: [u32; 2],
) -> ([f32; 2], [u32; 2]) {
    let half = (GRID / 2) as f32;
    let origin = [focus.x, focus.z].map(|v| ((v / cell).floor() - half) * cell);
    let side = GRID as f32 * cell;
    let mut outside = [0u32; 2];
    for slot in 0..block[0] as usize {
        let at = 4 + slot * 12;
        // A little more than the range, so a pixel on a cell's edge is never short of a light.
        let (x, z, reach) = (block[at] - origin[0], block[at + 2] - origin[1], block[at + 3] + 0.02);
        let (word, bit) = (slot / 32, 1u32 << (slot % 32));
        if x - reach < 0. || z - reach < 0. || x + reach > side || z + reach > side {
            outside[word] |= bit;
        }
        if keep[word] & bit != 0 { continue; }
        let span = |c: f32| {
            let first = ((c - reach) / cell).floor().max(0.) as usize;
            let last = ((c + reach) / cell).floor().min(GRID as f32 - 1.);
            first..if last < 0. { 0 } else { last as usize + 1 }
        };
        for cz in span(z) {
            for cx in span(x) {
                let gap = |c: f32, i: usize| {
                    let low = i as f32 * cell;
                    (low - c).max(c - low - cell).max(0.)
                };
                let (dx, dz) = (gap(x, cx), gap(z, cz));
                if dx * dx + dz * dz < reach * reach {
                    masks[cz * GRID + cx][word] |= bit;
                }
            }
        }
    }
    (origin, outside)
}
// The central 64 x 32 x 64 metres have two-metre cells. Lay each pair of
// floors side by side below the two original grids, still one RG32 load.
const SIDE: usize = GRID / 2;
const FLOORS: usize = 16;
pub(crate) const ATLAS_ROWS: usize = ROWS + SIDE * FLOORS / 2;

// Flicker and changes in colour don't move a light between cells.
#[derive(PartialEq)]
pub(crate) struct Footprints {
    focus: [f32; 3],
    far: bool,
    shapes: Vec<[f32; 8]>,
}

impl Footprints {
    pub fn new(block: &[f32; FLOATS], focus: Vec3, eye_y: f32, far: bool) -> Self {
        let shapes = block[4..].chunks_exact(12).take(block[0] as usize)
            .map(|l| [l[0], l[1], l[2], l[3], l[8], l[9], l[10], l[11]]).collect();
        Self {
            focus: [(focus.x / CELL).floor(), (eye_y / CELL).floor(), (focus.z / CELL).floor()],
            far, shapes,
        }
    }

    pub fn atlas(
        &self, block: &[f32; FLOATS], previous: Option<&(Self, Cells)>, short_points: bool,
    ) -> Cells {
        let [x, y, z] = self.focus;
        let centre = Vec3::new(x, y, z) * CELL;
        // A carried lamp or a moving spark can change every frame. Carry
        // over all stationary slots whose bits still have the same meaning.
        let mut keep = [0u32; 2];
        let previous = previous.filter(|(old, _)| old.focus == self.focus && old.far == self.far);
        if let Some((old, _)) = previous {
            for (slot, (a, b)) in old.shapes.iter().zip(&self.shapes).enumerate() {
                if a == b { keep[slot / 32] |= 1 << (slot % 32); }
            }
        }
        let retained = |m: &[u32; 2]| [m[0] & keep[0], m[1] & keep[1]];
        let mut grid = if short_points {
            let masks = match previous {
                Some((_, before)) => before.masks.iter().map(retained).collect(),
                None => vec![[0; 2]; ATLAS_ROWS * GRID],
            };
            fill_grids(block, centre, self.far, masks, keep)
        } else {
            let mut grid = cells(block, centre, self.far);
            if let Some((_, before)) = previous {
                grid.masks.extend(before.masks[ROWS * GRID..].iter().map(retained));
            } else {
                grid.masks.resize(ATLAS_ROWS * GRID, [0; 2]);
            }
            grid
        };
        let step = CELL * 0.5;
        let origin = centre
            - Vec3::new(SIDE as f32, FLOORS as f32, SIDE as f32) * (step * 0.5);
        for (slot, &[x, y, z, radius, ax, ay, az, cone]) in self.shapes.iter().enumerate() {
            if keep[slot / 32] & (1 << (slot % 32)) != 0 { continue; }
            let at = (Vec3::new(x, y, z) - origin) / step;
            let reach = (radius + 0.02) / step;
            let span = |v: f32, r: f32, n: usize| {
                (v - r).floor().max(0.) as usize..((v + r).floor() + 1.).min(n as f32) as usize
            };
            let axis = Vec3::new(ax, ay, az);
            let (word, bit) = (slot / 32, 1u32 << (slot % 32));
            for j in span(at.y, reach, FLOORS) {
                for k in span(at.z, reach, SIDE) {
                    let row = (ROWS + (j / 2) * SIDE + k) * GRID + (j % 2) * SIDE;
                    if short_points && cone <= 0. {
                        // A sphere cuts one continuous run of x cells. Use the
                        // nearest y and z of the row, not its centre.
                        let dy = ((j as f32 + 0.5 - at.y).abs() - 0.5).max(0.);
                        let dz = ((k as f32 + 0.5 - at.z).abs() - 0.5).max(0.);
                        let remaining = reach * reach - (dy * dy + dz * dz);
                        if remaining < 0. { continue; }
                        for i in span(at.x, remaining.sqrt(), SIDE) {
                            grid.masks[row + i][word] |= bit;
                        }
                        continue;
                    }
                    for i in span(at.x, reach, SIDE) {
                        let delta = Vec3::new(i as f32, j as f32, k as f32) + 0.5 - at;
                        let gap = (delta.abs() - 0.5).max(Vec3::ZERO);
                        if gap.length_squared() > reach * reach { continue; }
                        if cone > 0. {
                            let d = delta.length();
                            let miss = d * cone - axis.dot(delta);
                            if miss > 3_f32.sqrt() + 0.02 { continue; }
                            if short_points && miss > 0.02 {
                                // Every lit v satisfies axis·v >= cos(a)|v| >=
                                // cos(a) dot(delta/d,v). Reject only if even the
                                // closest corner misses this plane. Scale by d.
                                let normal = delta * cone - axis * d;
                                if (miss - 0.02) * d > 0.5 * normal.abs().element_sum() { continue; }
                            }
                        }
                        grid.masks[row + i][word] |= bit;
                    }
                }
            }
        }
        grid
    }
}

/// Where each shadow-casting light of a packed block stands, and its range.
pub(crate) fn casting(block: &[f32; FLOATS]) -> [Option<(Vec3, f32)>; SHADOWED] {
    std::array::from_fn(|n| {
        let slot = block[1 + n] as usize;
        (slot > 0).then(|| {
            let at = 4 + (slot - 1) * 12;
            (Vec3::from_slice(&block[at..at + 3]), block[at + 3])
        })
    })
}
/// The six views of a cube map around `at`, in the order and with the
/// orientation the GPU samples them: +X, -X, +Y, -Y, +Z, -Z.
pub(crate) fn cube_faces(at: Vec3, range: f32) -> [glam::Mat4; 6] {
    use glam::Mat4;
    let lens = Mat4::from_scale(Vec3::new(1., -1., 1.))
        * Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., SHADOW_NEAR, range.max(SHADOW_NEAR * 2.));
    [
        (Vec3::X, Vec3::NEG_Y),
        (Vec3::NEG_X, Vec3::NEG_Y),
        (Vec3::Y, Vec3::Z),
        (Vec3::NEG_Y, Vec3::NEG_Z),
        (Vec3::Z, Vec3::NEG_Y),
        (Vec3::NEG_Z, Vec3::NEG_Y),
    ]
    .map(|(forward, up)| lens * Mat4::look_to_rh(at, forward, up))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_reaching_lights_win_and_order_is_stable() {
        let warm = Vec3::new(4., 3., 2.);
        let mut lights: Vec<Light> = (0..70)
            .map(|i| Light::point(Vec3::new(10. * i as f32, 2., 0.), 6., warm))
            .collect();
        // Far away but its range covers the focus, so it outranks nearer lights that do not.
        lights.push(Light::point(Vec3::new(0., 300., 0.), 400., warm));
        lights.push(Light::point(Vec3::NAN, 5., warm));
        lights.push(Light::point(Vec3::ZERO, 0., warm));
        lights.push(Light::point(Vec3::ZERO, 5., Vec3::ZERO));
        let (block, dropped) = pack(&lights, Vec3::ZERO);
        assert_eq!((block[0], dropped), (64., 7));
        assert_eq!(block.len(), 4 + 64 * 12);
        assert_eq!(block[4..8], [0., 2., 0., 6.], "the light overhead");
        assert_eq!(block[16..20], [0., 300., 0., 400.], "the distant flood");
        assert_eq!(block[28..32], [10., 2., 0., 6.]);
        assert_eq!(pack(&lights, Vec3::ZERO).0, block);
        let far = pack(&lights, Vec3::new(190., 0., 0.)).0;
        assert_eq!(far[4..8], [190., 2., 0., 6.]);
    }
    #[test]
    fn the_grid_lists_every_light_that_can_reach_a_cell_and_no_other() {
        // Sixty-four lanterns scattered around a player who is not at the origin.
        let mut seed = 7u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        let focus = Vec3::new(203.7, 4., -91.2);
        let mut lights: Vec<Light> = (0..63)
            .map(|_| {
                let at = focus + Vec3::new(random() * 180. - 90., random() * 6., random() * 180. - 90.);
                Light::point(at, 3. + random() * 14., Vec3::ONE)
            })
            .collect();
        // One flood from far outside the fine grid.
        lights.push(Light::point(focus + Vec3::new(300., 40., 0.), 500., Vec3::ONE));
        let (block, _) = pack(&lights, focus);
        let grid = cells(&block, focus, true);
        assert_eq!(grid.masks.len(), 2 * GRID * GRID);
        assert_eq!((grid.origin, grid.wide_origin), ([72., -220.], [-832., -1120.]));
        let listed = |mask: [u32; 2], slot: usize| mask[slot / 32] >> (slot % 32) & 1 == 1;
        let (mut kept, mut spared) = (0, 0);
        for _ in 0..40_000 {
            // Any point in or around the grid, at any height.
            let p = focus + Vec3::new(random() * 300. - 150., random() * 30. - 10., random() * 300. - 150.);
            let mask = at_pixel(&grid, p);
            for slot in 0..64 {
                let at = 4 + slot * 12;
                let reaches = Vec3::from_slice(&block[at..at + 3]).distance(p) < block[at + 3];
                assert!(!reaches || listed(mask, slot), "slot {slot} missing at {p}");
                kept += listed(mask, slot) as u32;
                spared += !listed(mask, slot) as u32;
            }
        }
        // The point of the grid: most lights are never looked at.
        assert!(spared > kept * 8, "{kept} kept, {spared} spared");
        // The flood reaches everywhere, and nothing is listed for an empty block.
        let flood = (0..64).find(|slot| block[4 + slot * 12 + 3] == 500.).unwrap();
        assert!(grid.masks[..GRID * GRID].iter().all(|mask| listed(*mask, flood)));
        assert_eq!(grid.outside, [0, 0], "it ends inside the wide grid");
        let empty = cells(&[0.; FLOATS], Vec3::splat(f32::NAN), true);
        assert!(empty.masks.iter().all(|m| *m == [0, 0]) && empty.outside == [0, 0]);
    }
    /// The lights a pixel looks at, chosen as `scene_response` does.
    fn at_pixel(grid: &Cells, p: Vec3) -> [u32; 2] {
        for (origin, cell, rows) in [(grid.origin, CELL, 0), (grid.wide_origin, WIDE, GRID)] {
            let (cx, cz) = ((p.x - origin[0]) / cell, (p.z - origin[1]) / cell);
            if cx >= 0. && cz >= 0. && cx < GRID as f32 && cz < GRID as f32 {
                return grid.masks[(cz as usize + rows) * GRID + cx as usize];
            }
        }
        grid.outside
    }
    #[test]
    fn a_distant_lamp_is_looked_at_only_where_it_stands() {
        // A village of fifty lamps 350 m away, and a beacon past the wide grid.
        let mut lights: Vec<Light> = (0..50)
            .map(|i| Light::point(Vec3::new(350. + (i % 10) as f32 * 9., 3., (i / 10) as f32 * 9.), 6., Vec3::ONE))
            .collect();
        lights.push(Light::point(Vec3::new(0., 30., 1500.), 60., Vec3::ONE));
        let (block, _) = pack(&lights, Vec3::ZERO);
        let grid = cells(&block, Vec3::ZERO, true);
        let count = |p: Vec3| at_pixel(&grid, p).iter().map(|w| w.count_ones()).sum::<u32>();
        // Near the eye, between it and the village, beside it and behind it.
        for p in [Vec3::ZERO, Vec3::new(200., 0., 0.), Vec3::new(380., 0., 150.), Vec3::new(700., 0., 20.)] {
            assert_eq!(count(p), 0, "{p}");
        }
        for (i, l) in lights.iter().enumerate() {
            let p = l.position - Vec3::Y * 2.;
            let slot = (0..51).find(|s| block[4 + s * 12..7 + s * 12] == l.position.to_array()).unwrap();
            assert!(at_pixel(&grid, p)[slot / 32] >> (slot % 32) & 1 == 1, "lamp {i}");
            assert!(count(p) <= 25, "{} at lamp {i}", count(p));
        }
        // Only what lies past the wide grid weighs the beacon.
        assert_eq!(count(Vec3::new(0., 0., -1100.)), 1);
        // Without it every pixel past the fine grid weighs them all, as before.
        let near = cells(&block, Vec3::ZERO, false);
        assert_eq!(near.masks[..GRID * GRID], grid.masks[..GRID * GRID]);
        assert_eq!(at_pixel(&near, Vec3::new(200., 0., 0.)), near.outside);
        assert_eq!(near.outside.iter().map(|w| w.count_ones()).sum::<u32>(), 51);
    }
    #[test]
    fn the_two_shadow_lights_that_matter_most_are_named_by_slot() {
        let lamp = |x: f32| Light::point(Vec3::new(x, 2., 0.), 6., Vec3::ONE);
        let lights = [lamp(30.), lamp(9.).shadowed(), lamp(0.), lamp(40.).shadowed(), lamp(4.).shadowed()];
        let (block, _) = pack(&lights, Vec3::ZERO);
        // Ranked by reach: x = 0, 4, 9, 30, 40. The shadowed ones at 4 and 9 win.
        assert_eq!(block[..3], [5., 2., 3.]);
        assert_eq!(
            casting(&block),
            [Some((Vec3::new(4., 2., 0.), 6.)), Some((Vec3::new(9., 2., 0.), 6.))]
        );
        let (plain, _) = pack(&[lamp(1.), lamp(2.)], Vec3::ZERO);
        assert_eq!((plain[1], plain[2], casting(&plain)), (0., 0., [None, None]));
        let (one, _) = pack(&[lamp(1.), lamp(2.).shadowed()], Vec3::ZERO);
        assert_eq!(casting(&one), [Some((Vec3::new(2., 2., 0.), 6.)), None]);
    }
    #[test]
    fn each_cube_face_sees_its_own_axis_the_way_the_sampler_reads_it() {
        let at = Vec3::new(3., 2., -1.);
        let faces = cube_faces(at, 10.);
        // A direction lands on the face of its largest axis, at the texture
        // coordinate the cube-map rule gives: (sc, tc) scaled into -1..1.
        let cases = [
            (Vec3::new(2., 0.5, -1.), 0, [0.5, -0.25]),
            (Vec3::new(-2., 0.5, -1.), 1, [-0.5, -0.25]),
            (Vec3::new(0.5, 2., -1.), 2, [0.25, -0.5]),
            (Vec3::new(0.5, -2., -1.), 3, [0.25, 0.5]),
            (Vec3::new(0.5, -1., 2.), 4, [0.25, 0.5]),
            (Vec3::new(0.5, -1., -2.), 5, [-0.25, 0.5]),
        ];
        for (direction, face, [sc, tc]) in cases {
            let clip = faces[face] * (at + direction).extend(1.);
            let ndc = clip.truncate() / clip.w;
            // Texture rows run downward, clip space upward.
            assert!((ndc.x - sc).abs() < 1e-5 && (-ndc.y - tc).abs() < 1e-5, "{face} {ndc}");
            // Depth is the distance along the main axis, as the shader recomputes it.
            let (m, n, f) = (2f32, SHADOW_NEAR, 10f32);
            assert!((ndc.z - f * (m - n) / (m * (f - n))).abs() < 1e-5 && clip.w > 0.);
            for (other, matrix) in faces.iter().enumerate().filter(|(i, _)| *i != face) {
                let c = *matrix * (at + direction).extend(1.);
                assert!(c.w <= 0. || c.x.abs() > c.w || c.y.abs() > c.w, "{face} also on {other}");
            }
        }
    }
    #[test]
    fn cones_are_normalised_and_rejected_when_meaningless() {
        let spot = |cone| Light::spot(Vec3::Y, Vec3::new(0., -3., 0.), 8., Vec3::ONE, cone);
        let (block, _) = pack(&[spot([0.3, 0.5])], Vec3::ZERO);
        assert_eq!(block[12..15], [0., -1., 0.]);
        assert!((block[15] - 0.5f32.cos()).abs() < 1e-6 && (block[11] - 0.3f32.cos()).abs() < 1e-6);
        assert!(pack(&[spot([0.5, 0.5])], Vec3::ZERO).0[11] > block[15], "a hard edge still has width");
        for bad in [[0.6, 0.5], [0.1, 2.], [-0.1, 0.4]] {
            assert_eq!(pack(&[spot(bad)], Vec3::ZERO).0[0], 0.);
        }
        let aimless = Light::spot(Vec3::Y, Vec3::ZERO, 8., Vec3::ONE, [0.2, 0.4]);
        assert_eq!(pack(&[aimless], Vec3::ZERO).0[0], 0.);
    }
}
