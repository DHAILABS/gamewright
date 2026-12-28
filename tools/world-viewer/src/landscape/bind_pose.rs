//! A figure at rest, as the posing program reads it: 32 bytes a vertex, where
//! `Skin::vertices` has 80. Every outfit on screen holds one of these.

/// Position; colour as three half floats; the joints; three weights; the normal.
/// Must agree with `unpack` in skin.wgsl.
pub(super) type Packed = [u32; 8];
/// Stands for no normal. No direction packs to it.
const NO_NORMAL: u32 = 0x8000_8000;

pub(super) fn pack(vertices: &[[[f32; 4]; 5]]) -> Vec<Packed> {
    vertices.iter().map(vertex).collect()
}

fn vertex(&[p, tint, joints, weights, normal]: &[[f32; 4]; 5]) -> Packed {
    let joints = joints.map(|j| j as u32);
    assert!(joints.iter().all(|&j| j < 1024), "more than 1024 joints");
    // The heaviest goes first. It is what the others leave, so nothing is lost
    // in the sum, and vertices alike stay alike.
    let mut order = [0, 1, 2, 3];
    order.sort_by(|&a, &b| weights[b].total_cmp(&weights[a]));
    let sum: f32 = weights.iter().sum();
    let weight = |i: usize| if sum > 0. { (weights[order[i]] / sum * 1023. + 0.5) as u32 } else { 0 };
    let joint = |i: usize| joints[order[i]];
    [
        p[0].to_bits(),
        p[1].to_bits(),
        p[2].to_bits(),
        half(tint[0]) | half(tint[1]) << 16,
        half(tint[2]) | joint(3) << 16,
        joint(0) | joint(1) << 10 | joint(2) << 20,
        weight(1) | weight(2) << 10 | weight(3) << 20,
        direction(normal),
    ]
}

fn direction([x, y, z, _]: [f32; 4]) -> u32 {
    let sum = x.abs() + y.abs() + z.abs();
    if !(sum > 1e-12) { return NO_NORMAL; }
    let (u, v) = (x / sum, y / sum);
    let side = |a: f32| if a < 0. { -1. } else { 1. };
    let [u, v] = if z < 0. { [(1. - v.abs()) * side(u), (1. - u.abs()) * side(v)] } else { [u, v] };
    let part = |a: f32| u32::from((a * 32767.).round() as i16 as u16);
    part(u) | part(v) << 16
}

/// To the nearest half float. Colours are never negative or huge.
fn half(x: f32) -> u32 {
    let x = if x > 0. { x.min(65504.) } else { return 0 };
    // Below the smallest normal half the steps are even.
    if x < 6.103_515_6e-5 { return (x * 16_777_216.).round() as u32; }
    let bits = x.to_bits() - (112 << 23);
    // To even on a tie; a carry runs into the exponent, as it should.
    (bits + 0xfff + (bits >> 13 & 1)) >> 13
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn halves_are_the_nearest() {
        for (x, bits) in [(0., 0), (1., 0x3c00), (0.5, 0x3800), (2., 0x4000), (65504., 0x7bff), (1e9, 0x7bff),
            (6.103_515_6e-5, 0x400), (5.960_464_5e-8, 1), (-1., 0), (1.0004, 0x3c00), (1.0006, 0x3c01)] {
            assert_eq!(half(x), bits, "{x}");
        }
    }

    fn floats(r: &crate::renderer::Renderer, from: &wgpu::Buffer) -> Vec<f32> {
        let d = r.device();
        let to = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: from.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut e = d.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(from, 0, &to, 0, from.size());
        r.queue().submit([e.finish()]);
        to.slice(..).map_async(wgpu::MapMode::Read, |v| v.unwrap());
        d.poll(wgpu::Maintain::Wait);
        bytemuck::cast_slice(&to.slice(..).get_mapped_range()).to_vec()
    }

    /// The posing program gives the same figure from the packed vertices as the
    /// plain sums give from the full ones.
    #[test]
    fn a_packed_figure_poses_like_the_full_one() {
        use crate::{landscape::Animator, renderer::Renderer};
        let r = Renderer::headless().unwrap();
        let mut skin = gw_assets::skin::Skin::default();
        skin.append(include_bytes!("../../../../crates/gw/templates/forest/fox.glb"), |_, c| c).unwrap();
        let pose = skin.matrices(|joint| glam::Quat::from_rotation_x(joint.len() as f32 * 0.07));
        let (animator, batch) = Animator::smooth(&r, &skin);
        animator.update(&r, &pose);
        let read = |b: &wgpu::Buffer| floats(&r, b);
        let (posed, normals) = (read(batch.mesh.buffer()), read(batch.normals.as_ref().unwrap().buffer()));
        let mut moved = 0;
        for (i, [p, tint, joints, weights, normal]) in skin.vertices.iter().enumerate() {
            let (mut at, mut n) = (Vec3::ZERO, Vec3::ZERO);
            for k in 0..4 {
                let m = pose[joints[k] as usize];
                at += m.transform_point3(Vec3::from_slice(p)) * weights[k];
                n += m.transform_vector3(Vec3::from_slice(normal)) * weights[k];
            }
            let n = n.normalize_or_zero();
            let got = Vec3::from_slice(&posed[6 * i..]);
            assert!(got.distance(at) < 1e-3, "vertex {i}: {got} for {at}");
            assert!(Vec3::from_slice(&normals[3 * i..]).distance(n) < 5e-3, "normal {i}");
            let fill = 0.73 + 0.34 * n.y + 0.48 * n.dot(Vec3::new(-0.66, 0.5, 0.56)).max(0.) + 0.25 * n.z.abs();
            for c in 0..3 { assert!((posed[6 * i + 3 + c] - tint[c] * fill).abs() < 4e-3 * (1. + tint[c])); }
            moved += usize::from(at.distance(Vec3::from_slice(p)) > 0.01);
        }
        assert!(moved > skin.vertices.len() / 10);
    }
}
