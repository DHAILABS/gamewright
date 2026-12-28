//! Bind the trusted, neutral meshwright export to the room's live transforms.
use super::geometry::Geometry;
use glam::{Mat4, Vec3};
use gw_room::{Layout, Pose};
use std::collections::BTreeMap;

pub const GLB: &[u8] = include_bytes!("archive.glb");
pub const AUTHORED: &[u8] = include_bytes!("authored.json");
pub type Leaves = BTreeMap<String, Geometry>;

fn matrix(pose: Pose) -> Mat4 {
    Mat4::from_rotation_translation(
        glam::Quat::from_rotation_y(-pose.yaw_deg.to_radians()),
        pose.point3(Vec3::ZERO),
    )
}

fn append(node: &gw_assets::Node, world: Mat4, out: &mut Geometry, moving: bool) {
    node.visit(&mut |part| {
        let kind = match part.name.as_str() {
            name if moving && name.contains("_board_") => 1.,
            name if name.ends_with("latch") => 9.,
            _ if moving => 10.,
            "stone_floor" => 6.,
            "halo" | "well_light" | "ceiling_light" => 2.,
            "rim" | "ticks" | "inlay" => 9.,
            "dial" | "mount" => 10.,
            name if name.ends_with("_oak") => 8.,
            name if name.ends_with("_masonry") || name.ends_with("_wall") || name == "altar" => 7.,
            "relic" => 3.,
            name if name == "glass" || name.ends_with("_flame") || name.ends_with("_light") => 2.,
            _ => 0.,
        };
        out.0.extend(part.triangles.iter().flatten().map(|v| {
            let [r, g, b, _] = v.color;
            let kind = if r > 0.52 && b < 0.22 && kind != 2. {
                9.
            } else if r < 0.065 && (kind == 8. || kind == 7.) {
                10.
            } else {
                kind
            };
            let p = world.transform_point3(v.position);
            let n = world.transform_vector3(v.normal);
            [p.x, p.y, p.z, n.x, n.y, n.z, r, g, b, kind]
        }));
    });
}

/// Resizing the shell or changing the partition kit needs the procedural builder.
/// Moving an existing instance only needs a new transform.
pub fn load(layout: &Layout) -> Option<(Geometry, Leaves)> {
    let authored: Layout = serde_json::from_slice(AUTHORED).unwrap();
    if layout.half_size != authored.half_size {
        return None;
    }
    let asset = gw_assets::Asset::from_glb(GLB).expect("validated archive.glb");
    let root = &asset.roots[0];
    let mut hall = Geometry::default();
    let mut leaves = Leaves::new();
    for node in &root.children {
        let name = node.name.as_str();
        if let Some(source) = authored.partitions.iter().find(|p| p.id == name) {
            // Geometry belongs to the kit. Instance paths identify game state.
            // Prefer a matching named source, then allow reuse at other paths.
            for part in &layout.partitions {
                let matches =
                    |p: &&gw_room::Partition| p.width == part.width && p.asset == part.asset;
                let kit = authored
                    .partitions
                    .iter()
                    .filter(matches)
                    .find(|p| p.id == part.id)
                    .or_else(|| authored.partitions.iter().find(matches))?;
                if kit.id != source.id {
                    continue;
                }
                let inverse = matrix(source.pose).inverse();
                let placement = matrix(part.pose) * inverse;
                let leaf_name = format!("{name}_gate_leaf");
                for child in &node.children {
                    if child.name == leaf_name {
                        // Unbake the closed world pose once. The simulation now owns the hinge.
                        let mut leaf = Geometry::default();
                        append(
                            child,
                            matrix(source.leaf_pose(0)).inverse(),
                            &mut leaf,
                            true,
                        );
                        leaves.insert(part.id.clone(), leaf);
                    } else {
                        append(child, placement, &mut hall, false);
                    }
                }
            }
        } else {
            let shift = if matches!(name, "altar" | "relic") {
                let delta = layout.altar - authored.altar;
                Mat4::from_translation(Vec3::new(delta.x, 0., delta.y))
            } else {
                Mat4::IDENTITY
            };
            append(node, shift, &mut hall, false);
        }
    }
    if leaves.len() != layout.partitions.len() {
        return None;
    }
    Some((hall, leaves))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gw_room::Room;
    #[test]
    fn exported_doors_match_collision_in_world_space() {
        let mut layout = Layout::default();
        for angle in [90., -45.] {
            layout.partitions[1].pose.yaw_deg = angle;
            let (hall, leaves) = load(&layout).unwrap();
            assert!(hall.0.iter().any(|v| v[9] == 3.));
            let mut state = Room::default().observation();
            for swing in [0, 48, 100] {
                let mut mesh = Geometry::default();
                for door in state.doors.values_mut() {
                    door.angle_deg = swing;
                }
                mesh.leaves(&layout, &state, Some(&leaves));
                assert_eq!(mesh.0.len() + hall.0.len(), 7710 * 3);
                for p in &layout.partitions {
                    for corner in p.leaf(swing).corners() {
                        let point = Vec3::new(corner.x, gw_room::DOOR.slab_min.y, corner.y);
                        assert!(
                            mesh.0
                                .iter()
                                .any(|v| Vec3::from_slice(v).distance(point) < 0.001),
                            "{} at {swing} degrees: missing board corner {corner}",
                            p.id
                        );
                    }
                }
            }
        }
    }
}
