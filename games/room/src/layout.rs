use glam::{Vec2, Vec3, Vec3Swizzles};
use gw_scene::{Pose, Rect};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::LazyLock};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub version: u32,
    pub half_size: Vec2,
    pub spawn: Pose,
    pub altar: Vec2,
    pub partitions: Vec<Partition>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Partition {
    pub id: String,
    pub asset: String,
    pub pose: Pose,
    pub width: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorAsset {
    pub asset: String,
    pub pivot: Vec3,
    pub limit_deg: u16,
    pub opening: f32,
    pub depth: f32,
    pub lintel: f32,
    pub slab_min: Vec3,
    pub slab_max: Vec3,
}
pub static DOOR: LazyLock<DoorAsset> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../courtyard.json")).expect("cooked courtyard asset")
});
impl Partition {
    pub fn leaf_pose(&self, angle: u16) -> Pose {
        self.pose.child(Pose {
            xz: DOOR.pivot.xz(),
            yaw_deg: angle as f32,
        })
    }
    pub fn leaf(&self, angle: u16) -> Rect {
        let centre = (DOOR.slab_max + DOOR.slab_min) * 0.5 - DOOR.pivot;
        self.leaf_pose(angle)
            .rectangle(centre.xz(), (DOOR.slab_max - DOOR.slab_min).xz())
    }
    pub fn sides(&self) -> [Rect; 2] {
        let width = (self.width - DOOR.opening) * 0.5;
        [-1., 1.].map(|sign| {
            self.pose.rectangle(
                Vec2::X * sign * (DOOR.opening + width) * 0.5,
                Vec2::new(width, DOOR.depth),
            )
        })
    }
}
impl Default for Layout {
    fn default() -> Self {
        serde_json::from_str(include_str!("../archive.json")).expect("built-in layout")
    }
}
impl Layout {
    pub fn pedestal(&self) -> Rect {
        Pose {
            xz: self.altar,
            yaw_deg: 0.,
        }
        .rectangle(Vec2::ZERO, Vec2::splat(0.84))
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported scene version {}", self.version));
        }
        if !self.half_size.is_finite()
            || self.half_size.min_element() < 2.
            || self.half_size.max_element() > 16.
        {
            return Err("half_size must be between 2 and 16 metres per axis".into());
        }
        let inside = |point: Vec2| {
            point
                .abs()
                .cmple(self.half_size + Vec2::splat(0.0001))
                .all()
        };
        if !inside(self.spawn.xz)
            || self.spawn.yaw_deg.abs() > 360.
            || !self.spawn.yaw_deg.is_finite()
        {
            return Err("invalid spawn".into());
        }
        if self.pedestal().corners().into_iter().any(|p| !inside(p)) {
            return Err("altar outside room".into());
        }
        if self.partitions.len() > 32 {
            return Err("at most 32 partitions".into());
        }
        let mut keys = HashSet::new();
        for p in &self.partitions {
            if p.id.is_empty()
                || !p.id.split('/').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                })
                || !keys.insert(&p.id)
            {
                return Err(format!("invalid or duplicate partition id '{}'", p.id));
            }
            if p.asset != DOOR.asset {
                return Err(format!("{}: unknown door asset '{}'", p.id, p.asset));
            }
            if !(2.0..=46.).contains(&p.width) || !(-360. ..=360.).contains(&p.pose.yaw_deg) {
                return Err(format!("{}: invalid width or rotation", p.id));
            }
            let axis = p.pose.axis() * p.width * 0.5;
            if !inside(p.pose.xz + axis) || !inside(p.pose.xz - axis) {
                return Err(format!("{}: wall endpoints outside room", p.id));
            }
            if p.pose
                .rectangle(Vec2::ZERO, Vec2::new(p.width, DOOR.depth))
                .touches(self.altar, 0.42)
            {
                return Err(format!("{}: intersects altar", p.id));
            }
            // Permit T-junctions at wall ends, never across a doorway.
            for q in &self.partitions {
                if p.id != q.id
                    && q.pose
                        .rectangle(Vec2::ZERO, Vec2::new(q.width, DOOR.depth))
                        .touches(p.pose.xz, DOOR.opening * 0.5)
                {
                    return Err(format!("{}: opening obstructed by {}", p.id, q.id));
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authored {
    version: u32,
    half_size: Vec2,
    spawn: Pose,
    altar: Vec2,
    graph: gw_scene::graph::Scene<Passage>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Passage {
    asset: String,
    width: f32,
}
impl Layout {
    /// Bake authoring data once. Replays carry resolved transforms and stable paths.
    pub fn read_scene(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let layout = if header.version == 1 {
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?
        } else {
            let scene: Authored = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            if scene.version != 2 {
                return Err(format!("unsupported room version {}", scene.version));
            }
            let mut partitions = vec![];
            for node in scene.graph.resolve()? {
                let Some(part) = node.component else { continue };
                if node.world.position.y != 0. || node.world.scale != 1. {
                    return Err(format!(
                        "{}: courtyard doors need ground level and unit scale",
                        node.path
                    ));
                }
                partitions.push(Partition {
                    id: node.path,
                    asset: part.asset.clone(),
                    pose: node.world.pose(),
                    width: part.width,
                });
            }
            Self {
                version: 1,
                half_size: scene.half_size,
                spawn: scene.spawn,
                altar: scene.altar,
                partitions,
            }
        };
        layout.validate()?;
        Ok(layout)
    }
}
#[test]
fn authoring_preserves_identity_and_rejects_stale_paths() {
    let bytes = include_bytes!("../instances.json");
    let layout = Layout::read_scene(bytes).unwrap();
    let flat = Layout::default();
    assert_eq!(layout.partitions[1].id, "east/frame/gate");
    for (p, q) in layout.partitions.iter().zip(&flat.partitions) {
        assert_eq!(p.width, q.width);
        assert_eq!(p.leaf_pose(60), q.leaf_pose(60));
    }
    let bad = String::from_utf8_lossy(bytes).replace("frame/gate", "frame/removed");
    assert!(
        Layout::read_scene(bad.as_bytes())
            .unwrap_err()
            .contains("override has no target")
    );
}
