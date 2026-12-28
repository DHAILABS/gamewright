//! Slice 35: large sets (hidden faces, bevel charts, turned charts, weights, sharing).

use crate::atlas::{build_atlas_layout, build_copy_groups};
use crate::math::{Anchor, Color, Vec3};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::StyleKind;

fn grey() -> Color {
    Color::parse("#808080").unwrap()
}

fn table() -> Asset {
    // A top with a leg pushed 3 cm into it, standing on a slab; a free cube beside it.
    let top = Part::new_box(1.0, 0.05, 0.6, grey(), None, Some("top".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.75, 0.0));
    let leg = Part::new_box(0.06, 0.78, 0.06, grey(), None, Some("leg".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.3, 0.0, 0.0));
    let cube = Part::new_box(0.2, 0.2, 0.2, grey(), None, Some("cube".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-1.0, 0.0, 0.0));
    Asset::new(
        "table".into(),
        vec![SceneNode::Part(top), SceneNode::Part(leg), SceneNode::Part(cube)],
        Some(1000),
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic)
}

#[test]
fn faces_inside_other_parts_are_found() {
    let scene = table().build_scene_mesh();
    let groups = build_copy_groups(&scene);
    let hidden = crate::texels_hidden::find_hidden_faces(&scene, &groups);
    let leg = scene.meshes.iter().position(|m| m.name == "leg").unwrap();
    let top = scene.meshes.iter().position(|m| m.name == "top").unwrap();
    let cube = scene.meshes.iter().position(|m| m.name == "cube").unwrap();
    let leg_tris = &scene.meshes[leg].triangles;
    let h = &hidden.hidden[leg];
    assert_eq!(h.len(), leg_tris.len(), "the leg has hidden faces");
    // The leg's top (inside the table top) is hidden; its sides are not (they show below).
    for (ti, t) in leg_tris.iter().enumerate() {
        let n = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).normalize();
        let c = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
        if n.y > 0.9 {
            assert!(h[ti], "leg top face at {c:?} should be hidden");
        } else {
            assert!(!h[ti], "leg face {ti} (normal {n:?}) should be visible");
        }
    }
    assert!(hidden.hidden[top].is_empty() || hidden.hidden[top].iter().all(|&x| !x));
    assert!(hidden.hidden[cube].is_empty() || hidden.hidden[cube].iter().all(|&x| !x));
}

#[test]
fn hidden_charts_get_a_token_share_of_the_atlas() {
    let scene = table().build_scene_mesh();
    let layout = build_atlas_layout(&scene, 1024, 6).unwrap();
    let leg = scene.meshes.iter().position(|m| m.name == "leg").unwrap();
    let mut leg_charts: Vec<_> = layout.charts.iter().filter(|c| c.rep_mesh_idx == leg).collect();
    leg_charts.sort_by_key(|c| c.px_w * c.px_h);
    // The 6 cm square top face would be about 6 cm * ppm wide; as a token it is a few pixels.
    let expected = (0.06 * layout.texel_density_ppm) as u32;
    assert!(leg_charts[0].px_w <= 3 && leg_charts[0].px_h <= 3, "{:?} vs {expected}", leg_charts[0]);
}

#[test]
fn seams_against_token_charts_are_not_judged() {
    // The atlas_seam check skips seams against a token chart: nobody sees those faces.
    let scene = table().build_scene_mesh();
    let layout = build_atlas_layout(&scene, 1024, 6).unwrap();
    let leg = scene.meshes.iter().position(|m| m.name == "leg").unwrap();
    let mut leg_charts: Vec<_> = layout.charts.iter().filter(|c| c.rep_mesh_idx == leg).collect();
    leg_charts.sort_by_key(|c| c.px_w * c.px_h);
    let (small, big) = (leg_charts[0], leg_charts[leg_charts.len() - 1]);
    assert!(crate::texels::is_token_chart(&layout, small.chart_id), "{small:?}");
    assert!(!crate::texels::is_token_chart(&layout, big.chart_id), "{big:?}");
    let all_visible = layout.charts.iter().filter(|c| !crate::texels::is_token_chart(&layout, c.chart_id)).count();
    assert!(all_visible >= layout.charts.len() / 2, "{all_visible} of {}", layout.charts.len());
}

#[test]
fn near_plane_clipping_keeps_the_part_in_front() {
    // A floor triangle running from behind the camera (z = +1) to far in front (z = -5).
    let eye = Vec3::new(0.0, 1.6, 0.0);
    let forward = Vec3::new(0.0, 0.0, -1.0);
    let n = Vec3::new(0.0, 1.0, 0.0);
    let tri = (
        [Vec3::new(-2.0, 0.0, 1.0), Vec3::new(2.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -5.0)],
        [n, n, n],
        [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
        [[1.0, 0.0, 0.0, 1.0]; 3],
    );
    let out = crate::focus_view::clip_near(vec![tri], eye, forward, 0.03);
    assert!(!out.is_empty(), "the part in front of the lens must stay");
    for (v, _, uv, _) in &out {
        for (p, t) in v.iter().zip(uv) {
            let d = p.sub(eye).dot(forward);
            assert!(d >= 0.03, "a vertex behind the near plane: {d}");
            // uv follows the position along the cut edge (v = (1 - z) / 6 on this triangle).
            assert!((t[1] - (1.0 - p.z) / 6.0).abs() < 1e-9, "{t:?} at {p:?}");
        }
    }
    // A triangle wholly behind the camera goes; one wholly in front stays as it was.
    let behind = ([Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 2.0)], [n; 3], [[0.0; 2]; 3], [[0.0; 4]; 3]);
    assert!(crate::focus_view::clip_near(vec![behind], eye, forward, 0.03).is_empty());
    let front = ([Vec3::new(0.0, 0.0, -1.0), Vec3::new(1.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -2.0)], [n; 3], [[0.0; 2]; 3], [[0.0; 4]; 3]);
    assert_eq!(crate::focus_view::clip_near(vec![front], eye, forward, 0.03).len(), 1);
}

#[test]
fn the_studio_floor_drops_under_an_assets_own_ground() {
    let slab = |name: &str, z: f64| {
        Part::new_box(4.0, 1.0, 2.0, grey(), None, Some(name.into()))
            .unwrap()
            .place(Anchor::parse("top").unwrap(), Vec3::new(0.0, 0.0, z))
    };
    let water = Part::new_box(4.0, 0.05, 2.0, grey(), None, Some("water".into()))
        .unwrap()
        .place(Anchor::parse("top").unwrap(), Vec3::new(0.0, -0.4, 0.0));
    let ground = Asset::new(
        "moat".into(),
        vec![SceneNode::Part(slab("near", 2.0)), SceneNode::Part(slab("far", -2.0)), SceneNode::Part(water)],
        Some(1000),
        None,
    )
    .unwrap()
    .build_scene_mesh();
    let floor = crate::focus_view::own_ground_floor(&ground).expect("the slabs are the asset's ground");
    assert!((floor + 1.0).abs() < 1e-6, "{floor}");
    // A rock sunk into the studio floor keeps the floor at y = 0.
    let rock = Part::new_box(0.5, 0.5, 0.5, grey(), None, Some("rock".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, -0.2, 0.0));
    let sunk = Asset::new("rock".into(), vec![SceneNode::Part(rock)], Some(100), None).unwrap().build_scene_mesh();
    assert_eq!(crate::focus_view::own_ground_floor(&sunk), None);
}

#[test]
fn focus_directions_and_inside_views_parse() {
    use crate::focus_view::{parse_inside_spec, split_focus_direction};
    let (name, dir) = split_focus_direction("microwave from back").unwrap();
    assert_eq!(name, "microwave");
    assert_eq!(dir.map(|d| (d.0, d.2)), Some((180.0, "back")));
    let (name, dir) = split_focus_direction("door_knob").unwrap();
    assert_eq!((name.as_str(), dir), ("door_knob", None));
    assert!(split_focus_direction("knob from behind").unwrap_err().contains("back right"));
    let (at, look, fov) = parse_inside_spec("inside at=(0, 1.6, 2) look=(0,1.2,-1.7) fov=70").unwrap();
    assert_eq!((at.y, look.z, fov), (1.6, -1.7, 70.0));
    assert!(parse_inside_spec("inside at=(0,1.6) look=(0,1,0)").is_err());
    assert!(parse_inside_spec("inside at=(0,1,0) look=(0,1,0)").is_err());
    // The inside view is a render mode of its own, commas and all.
    assert!(crate::render::RenderMode::parse("inside at=(0,1.6,2) look=(0,1.2,-1.7)").is_ok());
}
