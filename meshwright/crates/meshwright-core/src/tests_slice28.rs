//! Slice 28 tests: moves on any bone, two skeletons in one asset, part/group scale, welded and
//! packed glbs, and baked occlusion that ignores moving parts.

use crate::anim::{pose_scene_at_clip_time, sample_bone_world_position, Clip, Pose};
use crate::glb_pack::{
    expanded_corner_bytes, pack_web_glb, vertex_count, weld_glb, with_weld_disabled,
};
use crate::gltf::parse_glb;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::part_scale::{scale_group, scale_part};
use crate::render::RenderMode;
use crate::rig::{Bone, Section, Skeleton};
use crate::scene::{Asset, Group, Part, SceneNode};
use crate::build_asset;

fn col(s: &str) -> Color {
    Color::parse(s).unwrap()
}

fn bone(name: &str, h: (f64, f64, f64), t: (f64, f64, f64), parent: Option<&str>) -> Bone {
    Bone::new(
        name.into(),
        Vec3::new(h.0, h.1, h.2),
        Vec3::new(t.0, t.1, t.2),
        parent.map(|p| p.to_string()),
    )
    .unwrap()
}

/// A small skinned figure at `x`: hip (root), spine, a skinned loft body and a head box.
fn figure(tag: &str, x: f64) -> (Skeleton, Vec<SceneNode>) {
    let hip = bone(&format!("{tag}_hip"), (x, 0.5, 0.0), (x, 0.9, 0.0), None);
    let spine = bone(
        &format!("{tag}_spine"),
        (x, 0.9, 0.0),
        (x, 1.3, 0.0),
        Some(&format!("{tag}_hip")),
    );
    let skel = Skeleton::new(format!("{tag}_rig"), vec![hip.clone(), spine], Some(hip)).unwrap();
    let body = Part::new_loft(
        &[
            Section::new(Vec3::new(x, 0.0, 0.0), 0.2, 0.2, 1.0).unwrap(),
            Section::new(Vec3::new(x, 0.9, 0.0), 0.3, 0.25, 1.0).unwrap(),
            Section::new(Vec3::new(x, 1.3, 0.0), 0.2, 0.2, 1.0).unwrap(),
        ],
        8,
        col("#c8b89a"),
        true,
        Some(format!("{tag}_body")),
    )
    .unwrap()
    .skin(vec![format!("{tag}_hip"), format!("{tag}_spine")], 0.1)
    .unwrap();
    let head = Part::new_box(0.18, 0.2, 0.18, col("#d8cfb6"), None, Some(format!("{tag}_head")))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(x, 1.3, 0.0))
        .on_bone(format!("{tag}_spine"))
        .unwrap();
    (skel, vec![SceneNode::Part(body), SceneNode::Part(head)])
}

fn pose(turns: Vec<(&str, Direction, f64)>, moves: Vec<(&str, Vec3)>) -> Pose {
    Pose::from_turns_and_moves(
        turns
            .into_iter()
            .map(|(b, d, deg)| (b.to_string(), vec![(d, deg)]))
            .collect(),
        moves.into_iter().map(|(b, m)| (b.to_string(), m)).collect(),
    )
    .unwrap()
}

#[test]
fn a_move_on_any_bone_is_evaluated_exported_and_reported() {
    let (skel, parts) = figure("a", 0.0);
    // Turn the hip 90 degrees about up, and move the spine 0.1 m along its parent's +X.
    let p1 = pose(
        vec![("a_hip", Direction::Up, 90.0)],
        vec![("a_spine", Vec3::new(0.1, 0.0, 0.0))],
    );
    let clip = Clip::new("lean".into(), 1.0, vec![(0.0, Pose::empty()), (0.5, p1)], true).unwrap();
    // The spine head moves in the hip's turned frame: +X turned 90 deg about +Y is -Z.
    let at = sample_bone_world_position(&skel, &clip, "a_spine", 0.5).unwrap();
    assert!((at.x - 0.0).abs() < 1e-9, "{at:?}");
    assert!((at.y - 0.9).abs() < 1e-9, "{at:?}");
    assert!((at.z - -0.1).abs() < 1e-9, "{at:?}");
    // Half way to the key, half the move.
    let mid = sample_bone_world_position(&skel, &clip, "a_spine", 0.25).unwrap();
    let r45 = 0.05 * std::f64::consts::FRAC_1_SQRT_2;
    assert!((mid.x - r45).abs() < 1e-9 && (mid.z + r45).abs() < 1e-9, "{mid:?}");

    let mut nodes = vec![SceneNode::Skeleton(skel)];
    nodes.extend(parts);
    let asset = Asset::new("lean".into(), nodes, None, None)
        .unwrap()
        .with_clips(vec![clip])
        .unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok, "{:?}", art.check.errors);
    let (gltf, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let anim = &gltf["animations"][0];
    let spine_node = gltf["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "a_spine")
        .unwrap();
    let has_t = anim["channels"].as_array().unwrap().iter().any(|c| {
        c["target"]["node"].as_u64() == Some(spine_node as u64) && c["target"]["path"] == "translation"
    });
    assert!(has_t, "spine translation channel missing");
    // The rig report lists the spine's move.
    let rig = art.check.rig.as_ref().expect("rig report");
    let spine = rig.clips[0]
        .moving_bones
        .iter()
        .find(|b| b.bone == "a_spine")
        .unwrap();
    assert!((spine.max_move_m.unwrap() - 0.1).abs() < 1e-9);
}

#[test]
fn two_skinned_figures_in_one_asset_cross_each_other_exactly() {
    let (ra, pa) = figure("a", -1.0);
    let (rb, pb) = figure("b", 1.0);
    let k0 = Pose::empty();
    let k1 = pose(
        vec![],
        vec![("a_hip", Vec3::new(2.0, 0.0, 0.0)), ("b_hip", Vec3::new(-2.0, 0.0, 0.0))],
    );
    let clip = Clip::new("cross".into(), 2.0, vec![(0.0, k0), (1.0, k1)], true).unwrap();
    let mut nodes = vec![SceneNode::Skeleton(ra), SceneNode::Skeleton(rb)];
    nodes.extend(pa);
    nodes.extend(pb);
    let asset = Asset::new("cross".into(), nodes, None, None)
        .unwrap()
        .with_clips(vec![clip.clone()])
        .unwrap();
    let rest = asset.build_scene_mesh();
    let moved = pose_scene_at_clip_time(&rest, &clip, 1.0);
    for (m0, m1) in rest.meshes.iter().zip(moved.meshes.iter()) {
        let dx = if m0.name.starts_with("a_") { 2.0 } else { -2.0 };
        for (t0, t1) in m0.triangles.iter().zip(m1.triangles.iter()) {
            for k in 0..3 {
                let d = t1.v[k].sub(t0.v[k]);
                assert!((d.x - dx).abs() < 1e-4 && d.y.abs() < 1e-4 && d.z.abs() < 1e-4, "{} {d:?}", m0.name);
            }
        }
    }
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok, "{:?}", art.check.errors);
    let (gltf, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    assert_eq!(gltf["skins"].as_array().unwrap().len(), 2);
    let ch = gltf["animations"][0]["channels"].as_array().unwrap();
    let translations = ch.iter().filter(|c| c["target"]["path"] == "translation").count();
    assert_eq!(translations, 2, "one root translation per skeleton");
}

#[test]
fn part_scale_moves_geometry_anchors_and_keeps_smooth_normals() {
    let b = Part::new_box(1.0, 1.0, 1.0, col("#888888"), None, Some("b".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let s = scale_part(&b, Vec3::new(2.0, 0.5, 1.0), Some(Vec3::ZERO)).unwrap();
    let bb = s.bounds();
    assert!((bb.min.x + 1.0).abs() < 1e-9 && (bb.max.x - 1.0).abs() < 1e-9, "{bb:?}");
    assert!(bb.min.y.abs() < 1e-9 && (bb.max.y - 0.5).abs() < 1e-9, "{bb:?}");
    assert_eq!(s.triangle_count(), b.triangle_count());
    // Refuses flips and zero.
    assert!(scale_part(&b, Vec3::new(-1.0, 1.0, 1.0), None).is_err());
    assert!(scale_part(&b, Vec3::new(0.0, 1.0, 1.0), None).is_err());

    // A smooth loft keeps unit, outward normals after a squash.
    let loft = Part::new_loft(
        &[
            Section::new(Vec3::new(0.0, 0.0, 0.0), 0.4, 0.4, 1.0).unwrap(),
            Section::new(Vec3::new(0.0, 1.0, 0.0), 0.4, 0.4, 1.0).unwrap(),
        ],
        12,
        col("#888888"),
        true,
        Some("l".into()),
    )
    .unwrap()
    .smooth(60.0)
    .unwrap();
    let sq = scale_part(&loft, Vec3::new(1.5, 1.0, 0.6), None).unwrap();
    let pm = sq.build_mesh("l".into(), String::new());
    let c = sq.bounds().center();
    for t in &pm.triangles {
        for k in 0..3 {
            assert!((t.v_normals[k].length() - 1.0).abs() < 1e-6);
            let out = t.v[k].sub(c);
            let radial = Vec3::new(out.x, 0.0, out.z);
            if radial.length() > 0.05 && t.v_normals[k].y.abs() < 0.5 {
                assert!(t.v_normals[k].dot(radial) > 0.0);
            }
        }
    }
    // Scaling twice is the product.
    let twice = scale_part(&scale_part(&b, Vec3::new(2.0, 1.0, 1.0), Some(Vec3::ZERO)).unwrap(), Vec3::new(1.5, 1.0, 1.0), Some(Vec3::ZERO)).unwrap();
    assert!((twice.bounds().max.x - 1.5).abs() < 1e-9);
}

#[test]
fn part_scale_keeps_metre_uvs_on_a_resize_and_unwraps_afresh_after_a_stretch() {
    let b = Part::new_box(1.0, 1.0, 1.0, col("#888888"), None, Some("b".into())).unwrap();
    let before = b.build_mesh("b".into(), String::new());
    let big = scale_part(&b, Vec3::new(2.0, 2.0, 2.0), None).unwrap();
    let after = big.build_mesh("b".into(), String::new());
    assert!(!after.needs_general_unwrap);
    for (t0, t1) in before.triangles.iter().zip(&after.triangles) {
        for k in 0..3 {
            assert!((t1.uv[k][0] - 2.0 * t0.uv[k][0]).abs() < 1e-9);
            assert!((t1.uv[k][1] - 2.0 * t0.uv[k][1]).abs() < 1e-9);
        }
    }
    let stretched = scale_part(&b, Vec3::new(1.3, 0.8, 1.2), None).unwrap();
    assert!(stretched.build_mesh("b".into(), String::new()).needs_general_unwrap);
}

#[test]
fn group_scale_carries_its_skeleton_sockets_and_bindings() {
    let (skel, parts) = figure("s", 0.0);
    let mut children = vec![SceneNode::Skeleton(skel)];
    children.extend(parts);
    let g = Group::new("fighter".into(), children).unwrap();
    let f = Vec3::new(1.3, 0.8, 1.2);
    let sg = scale_group(&g, f, Some(Vec3::ZERO)).unwrap();
    let sk = sg
        .children
        .iter()
        .find_map(|c| match c {
            SceneNode::Skeleton(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap();
    assert!((sk.bones[1].head.y - 0.9 * 0.8).abs() < 1e-12);
    assert!((sk.bones[1].tail.y - 1.3 * 0.8).abs() < 1e-12);
    // The head box sits on the scaled spine's tail and is still on the spine.
    let head = sg
        .children
        .iter()
        .find_map(|c| match c {
            SceneNode::Part(p) if p.name.as_deref() == Some("s_head") => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert!((head.bounds().min.y - 1.3 * 0.8).abs() < 1e-9);
    assert!((head.bounds().max.x - 0.09 * 1.3).abs() < 1e-9);
    assert!(head.skin_binding.is_some());
    // The asset builds with the scaled group, clips and all.
    let k1 = pose(vec![("s_spine", Direction::Left, 20.0)], vec![]);
    let clip = Clip::new("nod".into(), 1.0, vec![(0.0, Pose::empty()), (0.5, k1)], true).unwrap();
    let asset = Asset::new("scaled".into(), vec![SceneNode::Group(sg.clone())], None, None)
        .unwrap()
        .with_clips(vec![clip])
        .unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok, "{:?}", art.check.errors);
    // Moving the group moves its skeleton too.
    let moved = sg.translate(Vec3::new(0.0, 0.0, 2.0));
    let sk2 = moved
        .children
        .iter()
        .find_map(|c| match c {
            SceneNode::Skeleton(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap();
    assert!((sk2.bones[0].head.z - 2.0).abs() < 1e-12);
}

#[test]
fn weld_keeps_every_triangle_and_stores_fewer_corners() {
    let (skel, parts) = figure("w", 0.0);
    let mut nodes = vec![SceneNode::Skeleton(skel)];
    nodes.extend(parts);
    let lathe_like = Part::new_loft(
        &[
            Section::new(Vec3::new(1.0, 0.0, 0.0), 0.4, 0.4, 1.0).unwrap(),
            Section::new(Vec3::new(1.0, 0.5, 0.0), 0.5, 0.5, 1.0).unwrap(),
            Section::new(Vec3::new(1.0, 1.0, 0.0), 0.3, 0.3, 1.0).unwrap(),
        ],
        16,
        col("#556677"),
        true,
        Some("pot".into()),
    )
    .unwrap()
    .smooth(60.0)
    .unwrap();
    nodes.push(SceneNode::Part(lathe_like));
    let asset = Asset::new("weld".into(), nodes, None, None).unwrap();
    let plain = with_weld_disabled(|| build_asset(&asset, RenderMode::None).unwrap());
    let welded = build_asset(&asset, RenderMode::None).unwrap();
    let a = plain.glb.unwrap();
    let b = welded.glb.unwrap();
    assert_eq!(expanded_corner_bytes(&a).unwrap(), expanded_corner_bytes(&b).unwrap());
    let (va, vb) = (vertex_count(&a).unwrap(), vertex_count(&b).unwrap());
    assert!(vb * 2 < va, "welded {vb} vs {va}");
    assert!(b.len() < a.len());
    // Welding is idempotent and deterministic.
    assert_eq!(weld_glb(&b).unwrap(), weld_glb(&b).unwrap());
    assert_eq!(vertex_count(&weld_glb(&b).unwrap()).unwrap(), vb);
    // 16-bit indices for small primitives.
    let (gltf, _) = parse_glb(&b).unwrap();
    let prim = &gltf["meshes"][0]["primitives"][0];
    let idx = &gltf["accessors"][prim["indices"].as_u64().unwrap() as usize];
    assert_eq!(idx["componentType"], 5123);
}

/// Mean baked occlusion over the floor's texels (1 = open sky).
fn floor_ao(figure_skinned: bool, onto_static: bool, with_figure: bool) -> f64 {
    use crate::style::StyleKind;
    let floor = Part::new_box(1.2, 0.05, 1.2, col("#777777"), None, Some("floor".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let mut nodes = vec![SceneNode::Part(floor)];
    if with_figure {
        let (skel, parts) = figure("f", 0.0);
        // Stand the figure on the floor top (y = 0.05) with a wide foot block.
        let foot = Part::new_box(0.5, 0.1, 0.5, col("#aaaaaa"), None, Some("f_foot".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.05, 0.0));
        if figure_skinned {
            nodes.push(SceneNode::Skeleton(skel));
            nodes.extend(parts);
            nodes.push(SceneNode::Part(foot.on_bone("f_hip".into()).unwrap()));
        } else {
            nodes.push(SceneNode::Part(foot));
        }
    }
    let asset = Asset::new("ao".into(), nodes, None, None)
        .unwrap()
        .with_style(StyleKind::Realistic)
        .with_bake_onto_static(onto_static);
    let scene = asset.build_scene_mesh();
    let masks = crate::bake::bake_atlas_masks(&scene, 256, 4, 0.003, false).unwrap();
    let floor_idx = scene.meshes.iter().position(|m| m.name == "floor").unwrap() as u32;
    let mut sum = 0.0_f64;
    let mut n = 0usize;
    for (i, t) in masks.gbuf.iter().enumerate() {
        if t.chart_id >= 0 && t.mesh_idx == floor_idx {
            let tri = &scene.meshes[floor_idx as usize].triangles[t.tri_idx as usize];
            if tri.normal.y > 0.9 {
                sum += masks.mask_ao[i] as f64;
                n += 1;
            }
        }
    }
    sum / n as f64
}

#[test]
fn moving_parts_bake_no_occlusion_onto_static_parts_by_default() {
    let bare = floor_ao(false, false, false);
    let rigid = floor_ao(false, false, true);
    let skinned = floor_ao(true, false, true);
    let skinned_on = floor_ao(true, true, true);
    // A static block darkens the floor under and around it.
    assert!(rigid < bare - 0.01, "static block should occlude: {rigid} vs {bare}");
    // The same block on a bone leaves the floor as if nothing stood on it.
    assert!((skinned - bare).abs() < 1e-6, "moving parts must not darken the floor: {skinned} vs {bare}");
    // Opting in restores the rest-pose darkening.
    assert!(skinned_on < bare - 0.01, "bake_onto_static=True should occlude: {skinned_on} vs {bare}");
}

#[test]
fn web_pack_quantises_and_stays_within_rounding() {
    let (skel, parts) = figure("p", 0.0);
    let mut nodes = vec![SceneNode::Skeleton(skel)];
    nodes.extend(parts);
    let asset = Asset::new("pack".into(), nodes, None, None).unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    let glb = art.glb.unwrap();
    let (packed, stats) = pack_web_glb(&glb, 88).unwrap();
    assert!(packed.len() < glb.len());
    assert_eq!(stats.bytes_before, glb.len());
    assert_eq!(stats.bytes_after, packed.len());
    let (g, _) = parse_glb(&packed).unwrap();
    assert!(g.get("extensionsRequired").is_none(), "Godot 4.8 refuses required extensions");
    let req: Vec<&str> = g["extensionsUsed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(req.contains(&"KHR_mesh_quantization"));
    for prim in g["meshes"][0]["primitives"].as_array().unwrap() {
        let n = &g["accessors"][prim["attributes"]["NORMAL"].as_u64().unwrap() as usize];
        assert_eq!(n["componentType"], 5120);
        assert_eq!(n["normalized"], true);
        let w = &g["accessors"][prim["attributes"]["WEIGHTS_0"].as_u64().unwrap() as usize];
        assert_eq!(w["componentType"], 5121);
        let j = &g["accessors"][prim["attributes"]["JOINTS_0"].as_u64().unwrap() as usize];
        assert_eq!(j["componentType"], 5121);
        let p = &g["accessors"][prim["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(p["componentType"], 5126);
        assert!(prim["attributes"].get("TANGENT").is_none());
    }
    // Same triangles: positions through the indices are identical floats.
    let pos_only = |bytes: &[u8]| -> Vec<Vec<[u8; 12]>> {
        let (doc, bin) = parse_glb(bytes).unwrap();
        let mut out = Vec::new();
        for mesh in doc["meshes"].as_array().unwrap() {
            for prim in mesh["primitives"].as_array().unwrap() {
                let pa = &doc["accessors"][prim["attributes"]["POSITION"].as_u64().unwrap() as usize];
                let pv = &doc["bufferViews"][pa["bufferView"].as_u64().unwrap() as usize];
                let po = pv["byteOffset"].as_u64().unwrap_or(0) as usize;
                let ia = &doc["accessors"][prim["indices"].as_u64().unwrap() as usize];
                let iv = &doc["bufferViews"][ia["bufferView"].as_u64().unwrap() as usize];
                let io = iv["byteOffset"].as_u64().unwrap_or(0) as usize;
                let n = ia["count"].as_u64().unwrap() as usize;
                let wide = ia["componentType"] == 5125;
                let mut v = Vec::new();
                for k in 0..n {
                    let i = if wide {
                        u32::from_le_bytes(bin[io + 4 * k..io + 4 * k + 4].try_into().unwrap()) as usize
                    } else {
                        u16::from_le_bytes(bin[io + 2 * k..io + 2 * k + 2].try_into().unwrap()) as usize
                    };
                    v.push(bin[po + 12 * i..po + 12 * i + 12].try_into().unwrap());
                }
                out.push(v);
            }
        }
        out
    };
    assert_eq!(pos_only(&glb), pos_only(&packed));
}
