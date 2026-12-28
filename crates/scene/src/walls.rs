//! A horizontal section through static Y-up geometry. The resulting thin
//! rectangles fit the same collision and picking queries as other scenery.
use crate::Rect;
use glam::{Vec2, Vec3};

/// Slice triangles at a local height. The half-open height test counts a
/// shared horizontal edge only once and ignores coplanar floors.
pub fn wall_section(triangles: impl IntoIterator<Item = [Vec3; 3]>, height: f32) -> Vec<Rect> {
    let mut walls = vec![];
    for tri in triangles {
        if !tri.iter().all(|v| v.is_finite()) {
            continue;
        }
        let mut hits = [Vec2::ZERO; 2];
        let mut n = 0;
        for i in 0..3 {
            let a = tri[i];
            let b = tri[(i + 1) % 3];
            if (a.y > height) == (b.y > height) {
                continue;
            }
            let p = a.lerp(b, (height - a.y) / (b.y - a.y));
            hits[n] = Vec2::new(p.x, p.z);
            n += 1
        }
        let segment = hits[1] - hits[0];
        let length = segment.length();
        if n == 2 && length > 1e-4 {
            walls.push(Rect {
                center: (hits[0] + hits[1]) * 0.5,
                axis: segment / length,
                half: Vec2::new(length * 0.5, 0.01),
            });
        }
    }
    walls
}
#[test]
fn section_leaves_open_door_and_rejects_floor() {
    let panel = |x: f32| {
        let a = Vec3::X * x;
        let b = a + Vec3::X;
        let c = b + 2. * Vec3::Y;
        let d = a + 2. * Vec3::Y;
        [[a, b, c], [a, c, d]]
    };
    let walls = wall_section(
        panel(-1.5)
            .into_iter()
            .chain(panel(0.5))
            .chain([[Vec3::ZERO, Vec3::X, Vec3::Z]]),
        1.,
    );
    assert_eq!(walls.len(), 4);
    assert!(!walls.iter().any(|r| r.touches(Vec2::ZERO, 0.26)));
    for x in [-1., 1.] {
        assert!(walls.iter().any(|r| r.touches(Vec2::new(x, 0.2), 0.26)))
    }
}
