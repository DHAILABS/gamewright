//! Exercise state changes, a phase-aligned blend space, three IK targets,
//! a head socket, secondary motion and a constrained reaction on Copper.
use glam::{Mat4, Vec2, Vec3};
use gw_assets::skin::{
    Clip, Playback, Player, Skin,
    actor::{Constraint, Graph, Space},
    dynamics::{Particles, Ragdoll},
};
fn main() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or("captures/wilderness/copper/copper.glb".into());
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut rig = Skin::default();
    rig.append(&bytes, |_, c| c)?;
    let clip = |name| Clip::load(&bytes, name, &rig);
    let (idle, walk, trot, run) = (clip("idle")?, clip("walk")?, clip("trot")?, clip("run")?);
    let mut player = Player::new("idle", idle.clone(), Playback::Loop);
    player.add("run", run.clone(), Playback::Once)?;
    let mut graph = Graph::new(player);
    graph.connect("idle", Some("call"), "run", 0.2)?;
    graph.connect("run", None, "idle", 0.15)?;
    assert!(graph.send("call"));
    graph.advance(run.duration() + 0.01);
    assert_eq!(graph.player().state(), "idle");
    let blend = Space([&idle, &walk, &trot, &run]);
    let mut tail = Particles::strand(Vec3::Y, Vec3::NEG_Z * 0.06, 7)?;
    let mut pose = vec![];
    for frame in 0..120 {
        let f = frame as f32 / 120.;
        pose = blend
            .sample(&rig, f * 2., Vec2::new(f, 0.4), Some("Root"))?
            .palette;
        let left = rig.joint_position(&pose, "LeftFrontFoot")?;
        let right = rig.joint_position(&pose, "RightFrontFoot")?;
        rig.solve(
            &mut pose,
            &[
                Constraint::Reach {
                    chain: ["LeftUpperArm", "LeftForearm", "LeftFrontFoot"],
                    target: left.with_y(0.08),
                    pole: left - Vec3::Z,
                    weight: 0.65,
                },
                Constraint::Reach {
                    chain: ["RightUpperArm", "RightForearm", "RightFrontFoot"],
                    target: right.with_y(0.08),
                    pole: right - Vec3::Z,
                    weight: 0.65,
                },
                Constraint::Gaze {
                    joint: "Head",
                    forward: Vec3::Z,
                    target: Vec3::new(f, 1., 2.),
                    weight: 0.75,
                    max_angle: 0.55,
                },
            ],
        )?;
        let socket = rig.socket(&pose, "Tail1", Mat4::IDENTITY)?;
        tail.pin(0, Some(socket.w_axis.truncate()))?;
        tail.tick(Vec3::new(1., -9.81, 0.), 0.)?;
        assert!(pose.iter().all(|m| m.is_finite()));
    }
    let mut doll = Ragdoll::capture(&rig, &pose)?;
    doll.particles.kick(1, Vec3::new(1., 2., 0.))?;
    for _ in 0..120 {
        doll.particles.tick(Vec3::NEG_Y * 9.81, 0.)?;
    }
    assert!(doll.palette().iter().all(|m| m.is_finite()));
    println!(
        "{} joints, 4 clips, 120 constrained poses, 120 reaction ticks",
        pose.len()
    );
    Ok(())
}
