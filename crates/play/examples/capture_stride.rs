//! Capture solved, root-relative walking poses at 60 Hz for the world starter.
use glam::{Vec2, Vec3, vec3};
use gw_scene::character::{Root, Stepper, motion::Frame};
fn main() {
    let mut clips = vec![];
    for speed in [0., 1.5, 3., 5.] {
        let mut steps = Stepper::default();
        let mut frames = vec![];
        for tick in 0..100 {
            let root = Root {
                at: Vec3::Z * (speed * tick as f32 / 60.),
                yaw: 0.,
            };
            let stride = steps
                .step(root, (0, Root::default()), 0.94, 1. / 60., |_| Some(0.))
                .unwrap();
            if tick < 40 {
                continue;
            }
            let feet = stride.feet.map(|p| root.local(p.at));
            let hands = std::array::from_fn(|i| {
                vec3(
                    if i == 0 { 0.28 } else { -0.28 },
                    0.8 + feet[i].y,
                    0.07 - feet[i].z * 0.74,
                )
            });
            frames.push(Frame {
                feet,
                hands,
                contacts: stride.grounded,
                velocity: Vec2::Y * speed,
            });
            if speed == 0. {
                break;
            }
        }
        clips.push(frames);
    }
    println!("{}", serde_json::to_string(&clips).unwrap());
}
