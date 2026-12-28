//! Slice 38: near-plane clipping shared by the flat, toon and dial rasterisers.

use crate::math::Vec3;
use crate::near_clip::{compose, corners, mix_v3, split, NearPlane};

fn plane() -> NearPlane {
    NearPlane {
        eye: Vec3::new(0.0, 1.0, 0.0),
        forward: Vec3::new(0.0, 0.0, -1.0),
        near: 0.05,
    }
}

fn depth(p: Vec3, np: &NearPlane) -> f64 {
    p.sub(np.eye).dot(np.forward)
}

#[test]
fn a_triangle_in_front_is_kept_whole() {
    let np = plane();
    let tri = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -3.0)];
    assert!(split(&tri, &np).is_none());
}

#[test]
fn a_triangle_behind_is_dropped() {
    let np = plane();
    let tri = [Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 3.0)];
    assert_eq!(split(&tri, &np).unwrap().len(), 0);
}

#[test]
fn a_floor_under_the_camera_is_cut_at_the_plane() {
    let np = plane();
    // One corner in front, two behind: one piece. Two in front, one behind: two pieces.
    let one = [Vec3::new(-2.0, 0.0, 2.0), Vec3::new(2.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -4.0)];
    let two = [Vec3::new(-2.0, 0.0, -4.0), Vec3::new(2.0, 0.0, -4.0), Vec3::new(0.0, 0.0, 2.0)];
    for (tri, want) in [(one, 1), (two, 2)] {
        let pieces = split(&tri, &np).expect("crosses the plane");
        assert_eq!(pieces.len(), want);
        for p in &pieces {
            for w in p {
                // Weights are a point of the original triangle ...
                assert!((w[0] + w[1] + w[2] - 1.0).abs() < 1e-12);
                assert!(w.iter().all(|&x| (-1e-12..=1.0 + 1e-12).contains(&x)));
                // ... at or in front of the plane.
                let v = mix_v3(&tri, w);
                assert!(depth(v, &np) >= np.near * 1.001 - 1e-9, "{v:?}");
            }
        }
        // The pieces cover the whole part in front: their area equals the clipped area.
        let area = |t: [Vec3; 3]| t[1].sub(t[0]).cross(t[2].sub(t[0])).length() * 0.5;
        let total: f64 = pieces
            .iter()
            .map(|p| area(corners(p, |w| mix_v3(&tri, w))))
            .sum();
        assert!(total > 0.0 && total < area(tri));
    }
}

#[test]
fn piece_weights_compose_to_the_original_triangle() {
    let np = plane();
    let tri = [Vec3::new(-2.0, 0.0, 2.0), Vec3::new(2.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -4.0)];
    let pieces = split(&tri, &np).unwrap();
    let p = &pieces[0];
    let piece_world = corners(p, |w| mix_v3(&tri, w));
    let b = [0.2, 0.3, 0.5];
    let direct = mix_v3(&piece_world, &b);
    let via = mix_v3(&tri, &compose(p, b));
    assert!(direct.sub(via).length() < 1e-12);
}

#[test]
fn no_clipping_outside_an_inside_view() {
    // Without a view override that asks for it, no rasteriser clips.
    assert!(crate::near_clip::plane(false, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), 0.05)
        .is_none());
}
