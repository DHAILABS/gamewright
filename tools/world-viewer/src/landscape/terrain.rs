//! Tiled terrain with deterministic foliage and world-space river ribbons.
mod regions;
mod bake;
pub use bake::bake;
mod profile;
pub use profile::{Profile,Road};
pub use regions::{RichSample, TerrainStream};
use glam::{Vec2, Vec3};
#[derive(Default)]
pub struct Patch {
    pub vertices: Vec<[f32; 9]>,
    pub indices: Vec<u32>,
    pub vegetation: Vec<[f32; 5]>,
}
impl Patch {
    // Streamed cells only need the sampled grid. Their stitched indices
    // are shared by all views and no skirts or vegetation are uploaded.
    fn grid(
        tile: [i32; 2],
        metres: f32,
        lod: u8,
        ground: impl Fn(Vec2) -> (f32, u8),
    ) -> Result<Self, String> {
        if !(0.1..=8192.).contains(&metres) || lod > 6 {
            return Err("invalid patch size or LOD".into());
        }
        let n = 64u32 >> lod;
        let mut patch = Self::default();
        patch.vertices.reserve_exact((n as usize + 1).pow(2));
        let origin = Vec2::new(tile[0] as f32, tile[1] as f32);
        let point = |x: f32, y: f32| (origin + Vec2::new(x, y)) * metres;
        for z in 0..=n {
            for x in 0..=n {
                let p = point(x as f32 / n as f32, z as f32 / n as f32);
                let (y, layer) = ground(p);
                if !y.is_finite() || layer >= 6 {
                    return Err("invalid height or material".into());
                }
                patch
                    .vertices
                    .push([p.x, y, p.y, 1., 1., 1., layer as f32, p.x, p.y]);
            }
        }
        Ok(patch)
    }
    fn triangles(n: u32) -> impl Iterator<Item = [u32; 3]> {
        let stride = n + 1;
        (0..n).flat_map(move |z| (0..n).flat_map(move |x| {
            let a = z * stride + x;
            [[a, a + stride, a + 1], [a + 1, a + stride, a + stride + 1]]
        }))
    }
    /// Neighboring patches share integer grid coordinates. Skirts hide coarse/fine seams.
    pub fn build(
        tile: [i32; 2],
        metres: f32,
        lod: u8,
        seed: u32,
        ground: impl Fn(Vec2) -> (f32, u8),
        grows: impl Fn(Vec3) -> bool,
    ) -> Result<Self, String> {
        let mut patch = Self::grid(tile, metres, lod, &ground)?;
        let n = 64u32 >> lod;
        let stride = n + 1;
        let origin = Vec2::new(tile[0] as f32, tile[1] as f32);
        let point = |x: f32, y: f32| (origin + Vec2::new(x, y)) * metres;
        patch.indices.reserve_exact((6 * n * (n + 4)) as usize);
        patch.indices.extend(Self::triangles(n).flatten());
        for side in 0..4 {
            let base = patch.vertices.len() as u32;
            for k in 0..=n {
                let i = match side {
                    0 => k,
                    1 => n + k * stride,
                    2 => n * stride + n - k,
                    _ => (n - k) * stride,
                };
                let mut v = patch.vertices[i as usize];
                v[1] -= metres * 2. / n as f32;
                patch.vertices.push(v);
                if k > 0 {
                    let prev = match side {
                        0 => i - 1,
                        1 => i - stride,
                        2 => i + 1,
                        _ => i + stride,
                    };
                    let j = base + k;
                    patch.indices.extend([prev, i, j - 1, i, j, j - 1]);
                }
            }
        }
        let mut state = seed
            ^ (tile[0] as u32).wrapping_mul(73856093)
            ^ (tile[1] as u32).wrapping_mul(19349663);
        let mut rand = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 16777216.
        };
        for _ in 0..(256 >> lod) {
            let p = point(rand(), rand());
            let y = ground(p).0;
            let size = 0.7 + rand() * 0.6;
            let angle = rand() * std::f32::consts::TAU;
            if y.is_finite() && grows(Vec3::new(p.x, y, p.y)) {
                patch.vegetation.push([p.x, y, p.y, size, angle]);
            }
        }
        Ok(patch)
    }
    /// Centerline, half-width and depth. Supply heights at the water surface.
    pub fn river(&mut self, points: &[(Vec3, f32, f32)]) -> Result<(), String> {
        if points.len() < 2
            || points.iter().any(|(p, w, d)| {
                !p.is_finite() || !w.is_finite() || *w <= 0. || !d.is_finite() || *d < 0.
            })
        {
            return Err("invalid river".into());
        }
        let mut strip = vec![];
        for (i, &(p, w, d)) in points.iter().enumerate() {
            let tangent = points[(i + 1).min(points.len() - 1)].0 - points[i.saturating_sub(1)].0;
            let across = tangent
                .cross(Vec3::Y)
                .try_normalize()
                .ok_or("degenerate river segment")?
                * w;
            for q in [p - across, p + across] {
                strip.push([q.x, q.y, q.z, 1., 1., 1., super::water_layer(d), q.x, q.z]);
            }
        }
        let start = self.vertices.len() as u32;
        self.vertices.extend(strip);
        for i in 1..points.len() as u32 {
            let a = start + 2 * i - 2;
            self.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
        Ok(())
    }
}
#[test]
fn lod_retains_foliage_and_matches_tile_edge() {
    let build = |x, lod| Patch::build([x, 0], 64., lod, 17, |p| (p.x.sin(), 1), |_| true).unwrap();
    let mut a = build(0, 0);
    let b = build(1, 1);
    assert!(a.vegetation.starts_with(&build(0, 2).vegetation));
    for i in 0..33 {
        assert_eq!(a.vertices[64 + 130 * i], b.vertices[33 * i]);
    }
    a.river(&[(Vec3::ZERO, 2., 1.), (Vec3::X, 3., 2.)]).unwrap();
    assert!(a.indices.iter().all(|&i| (i as usize) < a.vertices.len()));
    assert_eq!(a.vertices.last().unwrap()[6], -4.);
}
