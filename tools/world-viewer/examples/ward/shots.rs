use super::battle::*;
use glam::{Vec3, vec3};
use world_viewer::landscape::Sight;
/// Cuts are absolute. Pose sampling and audio follow the same edit.
pub fn shot(t: f32, reduced: bool) -> (Sight, f32) {
    if reduced {
        let eye = vec3(-10.4, 6.7, 1.);
        return (
            Sight {
                eye,
                forward: (Vec3::Y - eye).normalize(),
            },
            0.,
        );
    }
    let track = |a: Vec3, b: Vec3, start: f32, end: f32| {
        a.lerp(b, ((t - start) / (end - start)).clamp(0., 1.))
    };
    let (mut eye, target, focus) = if t < 3. {
        (
            track(vec3(10.1, 10.7, 6.), vec3(6.3, 1.36, -0.7), 0., 3.),
            vec3(0., 0.99, 0.),
            0.,
        )
    } else if t < 4.21 {
        (
            track(vec3(-1.29, 1.17, 0.56), vec3(-0.23, 1.55, 0.64), 3., 4.25),
            vec3(0.08, 1.61, 2.),
            1.64,
        )
    } else if t < 5.11 {
        (
            vec3(2.62, 1.35, 1.76 - (t - 4.21) * 3.48),
            vec3(0., 1.57, 1.1 - (t - 4.21) * 2.48),
            2.36,
        )
    } else if t < 6.42 {
        (
            track(
                vec3(-1.32, 1.24, -0.33),
                vec3(0.07, 1.57, -0.29),
                5.11,
                6.42,
            ),
            vec3(0., 1.26, -2.05),
            2.,
        )
    } else if t < 9.28 {
        let k = t - 6.42;
        (
            vec3(8.4 - k * 1.27, 3.26 - k * 0.68, -3.3 + k * 1.82),
            vec3(0., 1.44, 0.),
            0.,
        )
    } else if t < 11.73 {
        let k = t - 9.28;
        (
            vec3(-2.2 + k * 0.68, 1.36 + 0.3 * k, 3.44),
            vec3(0.1, 1.29, -1.),
            0.,
        )
    } else if t < 13.3 {
        (
            track(vec3(2.2, 1.02, 0.62), vec3(1.31, 1.31, 0.98), 11.73, 13.3),
            vec3(0., 1.32, 1.99),
            2.1,
        )
    } else if t < 15.22 {
        (
            track(
                vec3(-1.68, 1.25, 1.14),
                vec3(-2.05, 2.14, 2.07),
                13.3,
                15.22,
            ),
            vec3(0., 1.21, 2.29),
            2.2,
        )
    } else if t < 18.18 {
        let k = t - 15.22;
        (
            vec3(-7.43 + 1.46 * k, 10.68 + k * 1.95, -6.27 + 3.93 * k),
            vec3(0., 1., 0.),
            0.,
        )
    } else if t < 20.82 {
        (
            track(
                vec3(-1.03, 2.86, 3.52),
                vec3(-0.77, 1.71, 3.19),
                18.18,
                20.82,
            ),
            vec3(0., 1.28, -1.8),
            0.,
        )
    } else if t < 22.97 {
        (
            track(vec3(2.78, 1.37, 0.55), vec3(2.17, 1.12, 0.74), 20.82, 22.97),
            vec3(0., 1.59, 1.94),
            2.49,
        )
    } else if t < 25.63 {
        (
            track(
                vec3(-5.3, 2.95, 1.96),
                vec3(-10.66, 7.4, 1.68),
                22.97,
                25.63,
            ),
            vec3(0., 1.43, -2.56),
            0.,
        )
    } else {
        (
            track(vec3(-0.91, 1.52, 3.32), vec3(-1.9, 2.6, 5.71), 25.63, 28.),
            vec3(0., 1.06, -1.4),
            0.,
        )
    };
    for (hit, amount) in [
        (5.33, 0.07),
        (7.82, 0.048),
        (11.72, 0.05),
        (17., 0.09),
        (20.54, 0.06),
        (23.55, 0.14),
    ] {
        let a = t - hit;
        if (0.0..0.58).contains(&a) {
            eye += vec3((a * 49.).sin(), (a * 39.).sin(), (a * 19.).sin())
                * amount
                * (1. - smooth(a / 0.58));
        }
    }
    (
        Sight {
            eye,
            forward: (target - eye).normalize(),
        },
        focus,
    )
}
