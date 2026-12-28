//! Orthographic inventory art from the same meshes used in the scene.
use crate::{Asset, Wrap};
use glam::{Mat3, Vec2, Vec3};
use std::sync::Arc;

/// A decoded image, RGBA8 in sRGB.
#[derive(Clone)]
pub struct Picture {
    pub size: [u32; 2],
    pub pixels: Arc<[u8]>,
}
impl Picture {
    fn at(&self, uv: Vec2, wrap: [Wrap; 2]) -> Option<[f32; 4]> {
        let place = |k: usize| {
            let t = match wrap[k] {
                Wrap::Repeat => uv[k].rem_euclid(1.),
                Wrap::Mirror => 1. - (uv[k].rem_euclid(2.) - 1.).abs(),
                Wrap::Clamp => uv[k].clamp(0., 1.),
            };
            ((t * self.size[k] as f32) as usize).min(self.size[k].max(1) as usize - 1)
        };
        let i = (place(1) * self.size[0] as usize + place(0)) * 4;
        let texel = self.pixels.get(i..i + 4)?;
        Some(std::array::from_fn(|k| f32::from(texel[k]) / 255.))
    }
}

/// Render a square RGBA8 preview on transparency without a GPU.
/// Vertex colours are linear. The returned pixels use sRGB-like display values.
pub fn thumbnail(asset: &Asset, size: u32) -> Option<Vec<u8>> {
    thumbnail_at(asset, size, -0.64, 0.51)
}

/// Orthographic rest-pose preview at a user-selected camera angle, in radians.
pub fn thumbnail_at(asset: &Asset, size: u32, yaw: f32, pitch: f32) -> Option<Vec<u8>> {
    draw(asset, size, yaw, pitch, &[])
}
/// `thumbnail` with the materials' own colour images, which `picture` decodes. Without them a model
/// whose colour is all in its images is white.
pub fn thumbnail_painted(asset: &Asset, size: u32, picture: impl Fn(&[u8]) -> Option<Picture>) -> Option<Vec<u8>> {
    let mut pictures = vec![None; asset.textures.len()];
    for base in asset.materials.iter().filter_map(|m| m.base) {
        if let Some(slot @ None) = pictures.get_mut(base as usize) {
            *slot = picture(&asset.textures[base as usize].bytes);
        }
    }
    draw(asset, size, -0.64, 0.51, &pictures)
}
/// `pictures`: the asset's textures, as far as they are to be seen.
fn draw(asset: &Asset, size: u32, yaw: f32, pitch: f32, pictures: &[Option<Picture>]) -> Option<Vec<u8>> {
    if !(1..=1024).contains(&size) {
        return None;
    }
    let view = Mat3::from_rotation_x(pitch) * Mat3::from_rotation_y(yaw);
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = -min;
    for root in &asset.roots {
        root.visit(&mut |n| {
            for v in n.triangles.iter().flatten() {
                let pos = (view * v.position).truncate();
                min = min.min(pos);
                max = max.max(pos);
            }
        })
    }
    let span = (max - min).max_element();
    if !span.is_finite() || span <= 0. {
        return None;
    }
    let side = size as usize * 2;
    let scale = side as f32 * 0.94 / span;
    let offset = (min + max) * 0.5;
    let mut z = vec![f32::NEG_INFINITY; side * side];
    let mut pixels = vec![[0u8; 4]; side * side];
    let sun = Vec3::new(-0.55, 0.8, 0.38).normalize();
    for root in &asset.roots {
        root.visit(&mut |n| {
            for (k, tri) in n.triangles.iter().enumerate() {
                let paint = n.paints.get(k).copied().flatten().and_then(|m| asset.materials.get(m as usize)).and_then(|m| {
                    let base = m.base? as usize;
                    Some((pictures.get(base)?.as_ref()?, asset.textures[base].wrap, m.cutoff))
                });
                let [a, b, c] = tri.map(|v| view * v.position);
                let normal = (b - a).cross(c - a).normalize_or_zero();
                let normal = if normal.z < 0. { -normal } else { normal };
                let light = 0.57 + 0.99 * normal.dot(sun).max(0.);
                let [p, q, r] = [a, b, c].map(|v| {
                    (v.truncate() - offset) * Vec2::new(scale, -scale)
                        + Vec2::splat(side as f32 * 0.5)
                });
                let (u, v) = (q - p, r - p);
                let area = u.perp_dot(v);
                if area.abs() < 1e-5 {
                    continue;
                }
                let lo = p.min(q).min(r).as_uvec2();
                let hi = p.max(q).max(r).as_uvec2();
                for y in lo.y..=hi.y.min(side as u32 - 1) {
                    for x in lo.x..=hi.x.min(side as u32 - 1) {
                        let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - p;
                        let s = d.perp_dot(v) / area;
                        let t = u.perp_dot(d) / area;
                        if s < 0. || t < 0. || s + t > 1. {
                            continue;
                        }
                        let weights = Vec3::new(1. - s - t, s, t);
                        let depth = weights.dot(Vec3::new(a.z, b.z, c.z));
                        let i = y as usize * side + x as usize;
                        if depth <= z[i] {
                            continue;
                        }
                        let texel = paint.and_then(|(picture, wrap, cutoff)| {
                            let uv = (0..3).map(|k| Vec2::from(tri[k].uv) * weights[k]).sum();
                            Some((picture.at(uv, wrap)?, cutoff))
                        });
                        if texel.is_some_and(|(t, cutoff)| cutoff.is_some_and(|least| t[3] < least)) {
                            continue;
                        }
                        z[i] = depth;
                        for (k, channel) in pixels[i][..3].iter_mut().enumerate() {
                            let col = weights.dot(Vec3::from_array(tri.map(|v| v.color[k])));
                            let col = texel.map_or(col, |(t, _)| col * t[k] * t[k]);
                            *channel = ((col * light).max(0.).sqrt() * 255.) as u8;
                        }
                        pixels[i][3] = 255;
                    }
                }
            }
        })
    }
    let mut result = Vec::with_capacity(side * side);
    for y in (0..side).step_by(2) {
        for x in (0..side).step_by(2) {
            let i = y * side + x;
            let mut rgb = [0u16; 3];
            let mut count = 0;
            for j in [i, i + 1, i + side, i + side + 1] {
                if pixels[j][3] > 0 {
                    count += 1;
                    for (c, channel) in rgb.iter_mut().zip(pixels[j]) {
                        *c += channel as u16
                    }
                }
            }
            result.extend(rgb.map(|v| (v / count.max(1)) as u8));
            result.push((count * 255 / 4) as u8);
        }
    }
    Some(result)
}
#[test]
fn transparency_and_coverage() {
    use crate::{Node, Vertex};
    let v = |position| Vertex {
        normal: Vec3::Z,
        position,
        color: [1., 0., 0., 1.],
        uv: [0.; 2],
        uv1: [0.; 2],
    };
    let a = Asset {
        clips: vec![],
        materials: vec![],
        textures: vec![],
        roots: vec![Node {
            name: String::new(),
            world: glam::Mat4::IDENTITY,
            meshwright: serde_json::Value::Null,
            triangles: vec![[v(Vec3::ZERO), v(Vec3::X), v(Vec3::Y)]],
            paints: vec![None],
            children: vec![],
        }],
    };
    let data = thumbnail(&a, 64).unwrap();
    assert_eq!(data.len(), 64 * 64 * 4);
    assert!(
        data.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 0 && p[3] == 255)
    );
    assert_eq!(data[3], 0)
}
