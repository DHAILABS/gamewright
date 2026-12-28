//! Same-build, trusted local physics checkpoints. Keep transient query previews out.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use bincode::Options;
use sha2::{Digest, Sha256};

const FORMAT: &str = "gw.rapier3d.0.36.1.v1";
const MAX: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    format: String,
    checksum: [u8; 32],
    data: String,
}
impl World {
    /// Capture solver islands, contacts, joints, pending kinematic targets,
    /// broad phase, names and velocities at the current fixed tick.
    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let bytes = bincode::DefaultOptions::new()
            .with_limit(MAX)
            .serialize(self)
            .map_err(|e| e.to_string())?;
        Ok(Snapshot {
            format: FORMAT.into(),
            checksum: Sha256::digest(&bytes).into(),
            data: STANDARD.encode(bytes),
        })
    }
    /// Construct a replacement without touching the live simulation. This is
    /// for engine-generated saves only. The checksum detects storage damage.
    pub fn from_snapshot(save: Snapshot) -> Result<Self, String> {
        if save.format != FORMAT || save.data.len() as u64 > MAX.div_ceil(3) * 4 {
            return Err("unsupported physics checkpoint".into());
        }
        let bytes = STANDARD.decode(save.data).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX || Sha256::digest(&bytes)[..] != save.checksum {
            return Err("damaged physics checkpoint".into());
        }
        let world: Self = bincode::DefaultOptions::new()
            .with_limit(MAX)
            .deserialize(&bytes)
            .map_err(|e| e.to_string())?;
        if world.tick == u64::MAX
            || world.names.len() != world.sim.bodies.len()
            || world.shapes.len() != world.sim.colliders.len()
            || world.names.iter().any(|(key, &h)| {
                world.sim.bodies.get(h).is_none_or(|b| {
                    b.colliders()
                        .iter()
                        .any(|c| world.shapes.get(c) != Some(key))
                })
            })
            || world
                .joints
                .values()
                .any(|(j, _)| world.sim.impulse_joints.get(*j).is_none())
        {
            return Err("invalid physics bindings".into());
        }
        Ok(world)
    }
}

#[test]
fn restored_contacts_sleep_and_pending_platform_match_uninterrupted_run() {
    let mut w = World::default();
    for (id, y, mode) in [("floor", 0., Mode::Platform), ("box", 2., Mode::Dynamic)] {
        w.insert(&Body {
            id: id.into(),
            mode,
            position: [0., y, 0.],
            shape: Shape::Box { size: [1.; 3] },
            layers: Layers::default(),
            roll_deg: 0.,
            yaw_deg: 0.,
            velocity: [0.; 3],
            restitution: 0.,
            sensor: false,
            continuous: true,
        })
        .unwrap();
    }
    for _ in 0..240 {
        w.step();
    }
    assert!(!w.pairs().is_empty());
    w.move_platform("floor", [0., 0.05, 0.]).unwrap();
    let mut save = w.snapshot().unwrap();
    let mut restored = World::from_snapshot(save.clone()).unwrap();
    save.checksum[0] ^= 1;
    assert!(World::from_snapshot(save).is_err());
    for _ in 0..120 {
        w.step();
        restored.step();
        assert_eq!(w.states(), restored.states());
        assert_eq!(w.pairs(), restored.pairs());
        assert_eq!(w.tick(), restored.tick());
    }
}
