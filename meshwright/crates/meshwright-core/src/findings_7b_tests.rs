//! Unit and integration tests for Slice 7b findings:
//! soft cover, cover shell, rig report, parts bones overlay, and lineup views.

use std::collections::HashMap;

use crate::anim::{Clip, Pose};
use crate::build_asset;
use crate::cover::{group_cover_ex, part_cover_ex, CoverOutcome};
use crate::gltf::parse_glb;
use crate::math::{Anchor, Color, Direction, Vec3};
use crate::render::{
    render_labeled_lineup_with_view, render_lineup, render_lineup_with_view,
    render_lineup_with_view_and_beside, BesideConfig, LineupView, RenderMode, TileKind,
};
use crate::rig::{deform_scene_mesh, Bone, Section, Skeleton};
use crate::scene::{Asset, ChipRole, Group, Part, SceneNode, Triangle};
use crate::texture::TextureKind;

fn assert_mesh_closed(triangles: &[Triangle], label: &str) {
    let quant = |p: Vec3| -> (i64, i64, i64) {
        (
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        )
    };
    let mut directed: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for tri in triangles {
        let qs = [quant(tri.v[0]), quant(tri.v[1]), quant(tri.v[2])];
        for (a, b) in [(qs[0], qs[1]), (qs[1], qs[2]), (qs[2], qs[0])] {
            assert_ne!(a, b, "{label}: degenerate zero-length edge at {a:?}");
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &cnt) in &directed {
        let rev = *directed.get(&(b, a)).unwrap_or(&0);
        assert_eq!(
            cnt, rev,
            "{label}: open boundary half-edge {a:?} -> {b:?} (fwd={cnt}, rev={rev})"
        );
    }
}

#[test]
fn soft_zero_is_byte_identical_to_original_cover() {
    let base = Color::parse("#4a6640").unwrap();
    let snow = Color::parse("#f0f4f8").unwrap();
    let lathe = Part::new_lathe(
        vec![(0.5, 0.0), (0.42, 0.4), (0.25, 0.8), (0.0, 1.0)],
        8,
        vec![base],
        None,
        Some("bough".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let orig = lathe
        .cover(snow.clone(), Direction::Up, 40.0, 0.7, Some(13), 0)
        .unwrap();
    let via_ex = match part_cover_ex(
        &lathe,
        snow,
        Direction::Up,
        40.0,
        0.7,
        0.0,
        0.0,
        0.2,
        true,
        Some(13),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("shell=0 must return CoverOutcome::Part"),
    };

    assert_eq!(orig, via_ex);

    let a1 = Asset::new("c1".into(), vec![SceneNode::Part(orig)], None, None).unwrap();
    let a2 = Asset::new("c1".into(), vec![SceneNode::Part(via_ex)], None, None).unwrap();
    let b1 = build_asset(&a1, RenderMode::Sheet).unwrap();
    let b2 = build_asset(&a2, RenderMode::Sheet).unwrap();
    assert_eq!(b1.glb, b2.glb);
    assert_eq!(b1.png, b2.png);
    assert_eq!(b1.sheet_png, b2.sheet_png);
}

#[test]
fn soft_cover_blends_monotonically_with_facing_and_respects_triangle_limit() {
    let dark = Color::parse("#102010").unwrap();
    let snow = Color::parse("#ffffff").unwrap();

    // Build a smooth multi-ring dome/sphere-like lathe whose vertices span facing dot from +1 to -1.
    let mut profile = Vec::new();
    let rings = 10;
    for i in 0..=rings {
        let theta = -std::f64::consts::FRAC_PI_2 + (i as f64 / rings as f64) * std::f64::consts::PI;
        let r_raw = theta.cos();
        let r = if r_raw < 1e-6 { 0.0 } else { r_raw };
        let y = 1.0 + theta.sin();
        profile.push((r * 0.6, y * 0.6));
    }
    let dome = Part::new_lathe(profile, 12, vec![dark.clone()], None, Some("dome".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let orig_tris = dome.triangle_count();

    let covered = match part_cover_ex(
        &dome,
        snow.clone(),
        Direction::Up,
        40.0,
        0.9,
        0.5,
        0.0,
        0.2,
        true,
        Some(7),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("shell=0 must return Part"),
    };

    let mesh = covered.build_mesh("dome".into(), "t/dome".into());
    // Triangle limit: strictly <= 2 * original triangles
    assert!(
        mesh.triangles.len() <= orig_tris * 2,
        "soft cover exceeded 2x triangle limit: {} > {}",
        mesh.triangles.len(),
        orig_tris * 2
    );
    // Watertightness preserved through edge splitting
    assert_mesh_closed(&mesh.triangles, "soft_cover_dome");

    // Measure average luminance (blend fraction toward white) in 4 facing bands (bottom -> top)
    let dark_r = dark.to_linear_rgb()[0];
    let snow_r = snow.to_linear_rgb()[0];
    let mut band_sum = [0.0_f64; 4];
    let mut band_cnt = [0_usize; 4];
    let center = dome.bounds().center();

    for tri in &mesh.triangles {
        for k in 0..3 {
            let dir = tri.v[k].sub(center).normalize();
            let d = dir.y; // facing up
            let band = if d < -0.2 {
                0
            } else if d < 0.25 {
                1
            } else if d < 0.7 {
                2
            } else {
                3
            };
            let r = match tri.vertex_colors {
                Some(vc) => vc[k][0],
                None => mesh.colors[tri.color_idx].to_linear_rgb()[0],
            };
            let frac = ((r - dark_r) / (snow_r - dark_r)).clamp(0.0, 1.0) as f64;
            band_sum[band] += frac;
            band_cnt[band] += 1;
        }
    }

    let avgs: Vec<f64> = (0..4)
        .map(|b| {
            assert!(band_cnt[b] > 0, "band {b} empty");
            band_sum[b] / band_cnt[b] as f64
        })
        .collect();

    assert!(avgs[0] < 0.05, "underside should be bare, got {:?}", avgs);
    assert!(avgs[3] > 0.85, "top should be heavily covered, got {:?}", avgs);
    for b in 0..3 {
        assert!(
            avgs[b] <= avgs[b + 1] + 1e-6,
            "cover blend not monotonic across facing bands: {:?}",
            avgs
        );
    }
    assert!(
        avgs[2] > avgs[1] + 0.05 || avgs[3] > avgs[2] + 0.05,
        "expected genuine smooth gradient transition across bands, got {:?}",
        avgs
    );
}

#[test]
fn cover_shell_is_closed_named_and_works_on_displace_gradient_and_skinned_loft() {
    let rock = Color::parse("#666666").unwrap();
    let tip = Color::parse("#8899aa").unwrap();
    let snow = Color::parse("#f2f6fa").unwrap();

    // 1. Shell on displaced + gradient part returns Group with [boulder, boulder_cover]
    let boulder = Part::new_lathe(
        vec![(0.4, 0.0), (0.5, 0.35), (0.32, 0.7), (0.0, 0.85)],
        8,
        vec![rock.clone()],
        None,
        Some("boulder".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
    .displace(0.05, 0.5, Some(11), 0, None)
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
    .gradient(rock.clone(), tip.clone(), Direction::Up, 0.0, 1.0)
    .unwrap();

    let grp = match part_cover_ex(
        &boulder,
        snow.clone(),
        Direction::Up,
        45.0,
        0.85,
        0.35,
        0.04,
        0.2,
        true,
        Some(5),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => g,
        CoverOutcome::Part(_) => panic!("shell > 0 with upward faces must return Group"),
    };
    let asset = Asset::new("shell_test".into(), vec![SceneNode::Group(grp)], None, None).unwrap();
    let scene = asset.build_scene_mesh();
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.meshes[0].name, "boulder");
    assert_eq!(scene.meshes[1].name, "boulder_cover");
    assert_mesh_closed(&scene.meshes[1].triangles, "boulder_cover");
    let built = build_asset(&asset, RenderMode::None).unwrap();
    assert!(built.check.ok);
    assert!(
        built.check.warnings.is_empty(),
        "unexpected warnings on cover shell: {:?}",
        built.check.warnings
    );

    // 2. Cover shell + soft cover on a skinned loft deforms with the bones!
    let b0 = Bone::new(
        "root_b".into(),
        Vec3::new(0.0, 0.2, 0.0),
        Vec3::new(0.0, 0.2, 0.5),
        None,
    )
    .unwrap();
    let b1 = Bone::new(
        "front_b".into(),
        Vec3::new(0.0, 0.2, 0.5),
        Vec3::new(0.0, 0.2, 1.0),
        Some("root_b".into()),
    )
    .unwrap();
    let skel = Skeleton::new("spine_rig".into(), vec![b0, b1], None).unwrap();

    let sections = vec![
        Section::new(Vec3::new(0.0, 0.2, 0.0), 0.36, 0.36, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 0.2, 0.5), 0.40, 0.40, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 0.2, 1.0), 0.32, 0.32, 0.8).unwrap(),
    ];
    let torso = Part::new_loft(&sections, 8, rock.clone(), true, Some("torso".into()))
        .unwrap()
        .skin(vec!["root_b".into(), "front_b".into()], 0.15)
        .unwrap();

    let torso_with_shell = match part_cover_ex(
        &torso,
        snow.clone(),
        Direction::Up,
        45.0,
        0.9,
        0.3,
        0.03,
        0.2,
        true,
        Some(9),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => g,
        CoverOutcome::Part(_) => panic!("expected Group for skinned loft shell"),
    };

    let rigid_cap = Part::new_box(0.18, 0.18, 0.18, tip, None, Some("head".into()))
        .unwrap()
        .place(Anchor::CENTER, Vec3::new(0.0, 0.2, 1.05))
        .on_bone("front_b".into())
        .unwrap();
    let static_post = Part::new_box(0.2, 0.2, 0.2, rock, None, Some("stand".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

    let clip = Clip::new(
        "bend".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(
                    vec![("front_b".into(), vec![(Direction::Up, 35.0)])],
                    vec![],
                )
                .unwrap(),
            ),
        ],
        true,
    )
    .unwrap();

    let rigged = Asset::new(
        "skinned_snow".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Group(torso_with_shell),
            SceneNode::Part(rigid_cap),
            SceneNode::Part(static_post),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![clip])
    .unwrap();

    let rest_scene = rigged.build_scene_mesh();
    let cover_mesh = rest_scene
        .meshes
        .iter()
        .find(|m| m.name == "torso_cover")
        .expect("torso_cover part must exist");
    assert!(
        cover_mesh.skin_data.is_some(),
        "torso_cover must inherit skin binding from skinned loft"
    );
    assert_mesh_closed(&cover_mesh.triangles, "torso_cover");

    // Deform at t=0.5 (front_b turned 35 deg about up): torso_cover front vertices must move in +X!
    let (rots, root_move) =
        crate::anim::evaluate_clip_pose(&rest_scene.clips[0], &rest_scene.skeletons[0], 0.5);
    let (_, _, skel_mats) =
        crate::anim::compute_skeleton_world_poses(&rest_scene.skeletons[0], &rots, root_move);
    let posed = deform_scene_mesh(&rest_scene, &[skel_mats]);
    let rest_cov = &rest_scene.meshes[1];
    let posed_cov = &posed.meshes[1];
    let max_disp = rest_cov
        .triangles
        .iter()
        .zip(posed_cov.triangles.iter())
        .flat_map(|(a, b)| (0..3).map(move |k| a.v[k].sub(b.v[k]).length()))
        .fold(0.0_f64, f64::max);
    assert!(
        max_disp > 0.15,
        "torso_cover vertices should move substantially with front_b rotation, max_disp={max_disp}"
    );

    // Check rig report on this asset
    let built_rig = build_asset(&rigged, RenderMode::Sheet).unwrap();
    let rig_rep = built_rig
        .check
        .rig
        .as_ref()
        .expect("rigged asset must populate check.rig");
    let torso_rep = rig_rep.parts.iter().find(|p| p.part == "torso").unwrap();
    assert_eq!(torso_rep.binding, "skinned");
    assert!(torso_rep.bones.as_ref().unwrap().contains_key("front_b"));
    let cov_rep = rig_rep.parts.iter().find(|p| p.part == "torso_cover").unwrap();
    assert_eq!(cov_rep.binding, "skinned");
    let head_rep = rig_rep.parts.iter().find(|p| p.part == "head").unwrap();
    assert_eq!(head_rep.binding, "on_bone");
    assert_eq!(head_rep.bone.as_deref(), Some("front_b"));
    let stand_rep = rig_rep.parts.iter().find(|p| p.part == "stand").unwrap();
    assert_eq!(stand_rep.binding, "static");
    assert_eq!(rig_rep.clips.len(), 1);
    assert_eq!(rig_rep.clips[0].moving_bones[0].bone, "front_b");
    assert!((rig_rep.clips[0].moving_bones[0].max_angle_deg - 35.0).abs() < 1e-3);

    // Verify GLB parses cleanly with skin & COLOR_0
    let (gltf_json, _) = parse_glb(built_rig.glb.as_ref().unwrap()).unwrap();
    assert!(gltf_json["skins"].as_array().unwrap().len() == 1);
}

#[test]
fn lineup_views_front_front_left_and_top_render_cleanly_and_differ() {
    let base = Color::parse("#4c392c").unwrap();
    let snow = Color::parse("#eef3f8").unwrap();
    let make_scene = |h: f64| {
        let p = Part::new_box(1.0, h, 0.8, base.clone(), None, Some("block".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
            .cover(snow.clone(), Direction::Up, 35.0, 1.0, Some(0), 0)
            .unwrap();
        let a = Asset::new("lu".into(), vec![SceneNode::Part(p)], None, None).unwrap();
        a.build_scene_mesh()
    };
    let s0 = make_scene(0.8);
    let s1 = make_scene(1.1);
    let pairs = [(0_i64, &s0), (1_i64, &s1)];

    // Front view matches legacy render_lineup byte for byte
    let lu_legacy = render_lineup(&pairs).unwrap();
    let lu_front = render_lineup_with_view(&pairs, LineupView::Front).unwrap();
    assert_eq!(lu_legacy.width, lu_front.width);
    assert_eq!(lu_legacy.height, lu_front.height);
    assert_eq!(lu_legacy.rgb, lu_front.rgb);

    // FrontLeft and Top render deterministically and show distinct views (more bright snow pixels on top!)
    let lu_fl1 = render_lineup_with_view(&pairs, LineupView::FrontLeft).unwrap();
    let lu_fl2 = render_lineup_with_view(&pairs, LineupView::FrontLeft).unwrap();
    assert_eq!(lu_fl1.rgb, lu_fl2.rgb);
    assert_eq!(lu_fl1.width, 1024);
    assert_eq!(lu_fl1.height, 512 + 44);

    let lu_top1 = render_lineup_with_view(&pairs, LineupView::Top).unwrap();
    let lu_top2 = render_lineup_with_view(&pairs, LineupView::Top).unwrap();
    assert_eq!(lu_top1.rgb, lu_top2.rgb);
    assert_ne!(lu_front.rgb, lu_top1.rgb);

    // Parse validation
    assert_eq!(LineupView::parse("front_left").unwrap(), LineupView::FrontLeft);
    assert_eq!(LineupView::parse("TOP").unwrap(), LineupView::Top);
    assert!(LineupView::parse("bottom").is_err());

    // Group cover_ex with shell works on a Group too
    let g = Group::new(
        "box_grp".into(),
        vec![SceneNode::Part(
            Part::new_box(1.0, 0.5, 1.0, base, None, Some("slab".into()))
                .unwrap()
                .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        )],
    )
    .unwrap();
    let gc =
        group_cover_ex(&g, snow, Direction::Up, 35.0, 1.0, 0.0, 0.05, 0.2, true, Some(1), 0)
            .unwrap();
    assert_eq!(gc.children.len(), 2);

    // Beside + lineup_view works
    let png_bytes = lu_front.encode_png().unwrap();
    let beside = BesideConfig::from_image_bytes(&png_bytes, TileKind::Front).unwrap();
    let lu_beside = render_lineup_with_view_and_beside(&pairs, LineupView::Top, Some(&beside)).unwrap();
    assert!(lu_beside.width > lu_top1.width);
}

#[test]
fn single_large_up_facing_triangle_splits_with_internal_border_and_stays_within_2x() {
    let green = Color::parse("#406830").unwrap();
    let snow = Color::parse("#ffffff").unwrap();
    let v0 = Vec3::new(-1.5, 0.0, -1.5);
    let v1 = Vec3::new(1.5, 0.0, -1.5);
    let v2 = Vec3::new(0.0, 0.0, 1.8);
    let tri = Triangle {
        v: [v0, v1, v2],
        normal: Vec3::new(0.0, 1.0, 0.0),
        v_normals: [Vec3::new(0.0, 1.0, 0.0); 3],
        color_idx: 0,
        vertex_colors: None,
        uv: crate::uv::box_project_tri([v0, v1, v2], Vec3::new(0.0, 1.0, 0.0)),
        texture_idx: None,
        chip_role: crate::scene::ChipRole::None,
    };
    let part = Part {
        name: Some("big_tri".into()),
        kind: crate::scene::PartKind::Merged,
        primitive: crate::scene::Primitive::Baked {
            triangles: vec![tri],
            colors: vec![green.clone()],
            palette_colors: vec![green.clone()],
            textures: Vec::new(),
            has_baked_smooth: false,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: green.clone(),
        transform: crate::math::RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: None,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: crate::toon::DetailTag::Main,
        outline: crate::outline::OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    };

    let covered = match part_cover_ex(
        &part,
        snow.clone(),
        Direction::Up,
        35.0,
        0.55,
        0.30,
        0.0,
        0.2,
        true,
        Some(42),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("shell=0 must return Part"),
    };

    let mesh = covered.build_mesh("big_tri".into(), "t/big_tri".into());
    // At most doubling 1 triangle -> exactly 2 triangles
    assert_eq!(
        mesh.triangles.len(),
        2,
        "single large up-facing triangle must split into 2 triangles (<= 2x)"
    );

    // Must introduce a new vertex strictly inside one of the original edges (border != original edges)
    let orig_corners = [v0, v1, v2];
    let has_new_vertex = mesh.triangles.iter().any(|t| {
        t.v.iter()
            .any(|v| orig_corners.iter().all(|c| v.sub(*c).length() > 1e-3))
    });
    assert!(
        has_new_vertex,
        "split border must introduce a new vertex not at the original triangle corners"
    );

    // Must be partly covered (both snowy and bare/blended corners present, not uniform)
    let green_r = green.to_linear_rgb()[0];
    let snow_r = snow.to_linear_rgb()[0];
    let mut min_frac = 1.0_f64;
    let mut max_frac = 0.0_f64;
    for t in &mesh.triangles {
        for k in 0..3 {
            let r = match t.vertex_colors {
                Some(vc) => vc[k][0],
                None => mesh.colors[t.color_idx].to_linear_rgb()[0],
            };
            let f = ((r - green_r) / (snow_r - green_r)).clamp(0.0, 1.0) as f64;
            min_frac = min_frac.min(f);
            max_frac = max_frac.max(f);
        }
    }
    assert!(
        max_frac - min_frac > 0.35,
        "single triangle should be partly covered with a real border (min={min_frac}, max={max_frac})"
    );
}

#[test]
fn shelter_blocks_cover_under_roof_and_shell_budget_stays_within_1_5x() {
    let wood = Color::parse("#7a5436").unwrap();
    let roof_col = Color::parse("#4c392c").unwrap();
    let snow = Color::parse("#eef3f8").unwrap();

    let make_scene_with_sheltered = |sheltered: bool| {
        let bench_raw = Part::new_box(0.8, 0.3, 0.4, wood.clone(), None, Some("bench".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
        let bench = match part_cover_ex(
            &bench_raw,
            snow.clone(),
            Direction::Up,
            35.0,
            0.9,
            0.35,
            0.0,
            0.2,
            sheltered,
            Some(5),
            0,
        )
        .unwrap()
        {
            CoverOutcome::Part(p) => p,
            CoverOutcome::Group(_) => panic!("expected Part"),
        };
        let post = Part::new_box(0.1, 1.2, 0.1, wood.clone(), None, Some("post".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.8, 0.0, 0.0));
        let roof = Part::new_box(2.4, 0.1, 1.6, roof_col.clone(), None, Some("roof".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 1.2, 0.0));
        let asset = Asset::new(
            "sheltered_test".into(),
            vec![
                SceneNode::Part(bench),
                SceneNode::Part(post),
                SceneNode::Part(roof),
            ],
            None,
            None,
        )
        .unwrap();
        asset.build_scene_mesh()
    };

    // Sheltered (default): bench under roof gets ZERO cover (no vertex_colors on bench)
    let sc_sheltered = make_scene_with_sheltered(true);
    let bench_sh = sc_sheltered
        .meshes
        .iter()
        .find(|m| m.name == "bench")
        .unwrap();
    assert!(
        bench_sh.triangles.iter().all(|t| t.vertex_colors.is_none()),
        "box directly under roof must receive zero soft cover when sheltered=true"
    );

    // Unsheltered (sheltered=false): bench DOES receive soft cover
    let sc_open = make_scene_with_sheltered(false);
    let bench_open = sc_open.meshes.iter().find(|m| m.name == "bench").unwrap();
    assert!(
        bench_open.triangles.iter().any(|t| t.vertex_colors.is_some()),
        "box under roof must receive cover when sheltered=false"
    );

    // Shell budget on many isolated up-facing boughs: strictly <= ceil(1.5 * covered_faces)
    let mut pieces = Vec::new();
    for i in 0..40 {
        let ang = (i as f64) * 1.1;
        let r = 0.4 + (i % 5) as f64 * 0.3;
        let y = 0.5 + (i as f64) * 0.12;
        let arm = Part::new_rod(
            Vec3::new(0.0, y, 0.0),
            Vec3::new(r * ang.cos(), y - 0.05, r * ang.sin()),
            0.05,
            3,
            wood.clone(),
            None,
        )
        .unwrap();
        pieces.push(SceneNode::Part(arm));
    }
    let merged = Part::merge("boughs".into(), pieces).unwrap();
    let grp = match part_cover_ex(
        &merged,
        snow,
        Direction::Up,
        35.0,
        1.0,
        0.0,
        0.02,
        0.2,
        true,
        Some(1),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => g,
        CoverOutcome::Part(_) => panic!("expected Group for shell > 0"),
    };
    let asset = Asset::new("shell_budget".into(), vec![SceneNode::Group(grp)], None, None).unwrap();
    let built = build_asset(&asset, RenderMode::None).unwrap();
    let shells = built
        .check
        .cover_shells
        .as_ref()
        .expect("report must include cover_shells");
    assert_eq!(shells.len(), 1);
    assert_eq!(shells[0].part, "boughs_cover");
    let limit = ((shells[0].covered_faces as f64) * 1.5).ceil() as usize;
    assert!(
        shells[0].triangles <= limit,
        "shell triangles {} exceeded 1.5x covered faces {} (limit {})",
        shells[0].triangles,
        shells[0].covered_faces,
        limit
    );
    let scene = asset.build_scene_mesh();
    let cov_mesh = scene.meshes.iter().find(|m| m.name == "boughs_cover").unwrap();
    assert_mesh_closed(&cov_mesh.triangles, "boughs_cover_budgeted");
}

#[test]
fn slice7_merge_soft_cover_and_shell_on_textured_and_chipped_parts() {
    let stone = Color::parse("#7a7870").unwrap();
    let snow = Color::parse("#f0f4f8").unwrap();
    let bottom = Anchor::parse("bottom").unwrap();

    // 1. Soft cover on a textured stone slab: blends through COLOR_0 over neutral white carrier,
    //    shares a single baked texture image, and interpolates TEXCOORD_0 on split edges.
    let slab = Part::new_box(2.0, 0.4, 2.0, stone.clone(), None, Some("slab".into()))
        .unwrap()
        .place(bottom, Vec3::ZERO)
        .texture(TextureKind::Stone, 1.0, 1.0, None, Some(7), 0)
        .unwrap();
    let soft_slab = match part_cover_ex(
        &slab,
        snow.clone(),
        Direction::Up,
        35.0,
        0.6,
        0.25,
        0.0,
        0.2,
        true,
        Some(11),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("shell=0 must return Part"),
    };
    let asset_soft =
        Asset::new("tex_soft".into(), vec![SceneNode::Part(soft_slab)], None, None).unwrap();
    let built_soft = build_asset(&asset_soft, RenderMode::Tile(TileKind::FrontLeft)).unwrap();
    assert!(built_soft.check.ok, "errors: {:?}", built_soft.check.errors);
    assert!(
        built_soft.check.warnings.is_empty(),
        "warnings: {:?}",
        built_soft.check.warnings
    );
    let scene_soft = asset_soft.build_scene_mesh();
    let sm = &scene_soft.meshes[0];
    assert_mesh_closed(&sm.triangles, "tex_soft_slab");
    assert!(sm.triangles.len() > 12 && sm.triangles.len() <= 24);
    let covered_tris: Vec<&Triangle> = sm
        .triangles
        .iter()
        .filter(|t| t.vertex_colors.is_some())
        .collect();
    assert!(!covered_tris.is_empty());
    for t in &covered_tris {
        let ti = t
            .texture_idx
            .expect("soft-covered textured triangle must keep texture_idx");
        assert_eq!(
            sm.textures[ti].color.hex, "#ffffff",
            "soft-covered textured triangle must bind to neutral white carrier to avoid double-darkening"
        );
        for uv in &t.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
        }
    }
    // Exported glTF shares 1 embedded texture image across untouched + white-carrier faces
    let glb = built_soft.glb.as_ref().unwrap();
    let (gltf, _) = parse_glb(glb).unwrap();
    let images = gltf["images"].as_array().unwrap();
    assert_eq!(
        images.len(),
        1,
        "neutral white carrier must share the same baked JPEG image via baseColorFactor"
    );
    let prims = gltf["meshes"][0]["primitives"].as_array().unwrap();
    assert!(
        prims
            .iter()
            .any(|p| p["attributes"].get("COLOR_0").is_some()
                && p["attributes"].get("TEXCOORD_0").is_some()),
        "textured soft-covered glTF primitive must carry both COLOR_0 and TEXCOORD_0"
    );

    // 2. Cover shell and soft cover on a textured chipped stone block
    let chipped = Part::new_box(1.0, 0.6, 1.0, stone.clone(), None, Some("block".into()))
        .unwrap()
        .place(bottom, Vec3::ZERO)
        .texture(TextureKind::RoughStone, 1.0, 1.0, None, Some(3), 0)
        .unwrap()
        .chip(0.04, 1.0, Some(5), 0)
        .unwrap();
    let chip_soft = match part_cover_ex(
        &chipped,
        snow.clone(),
        Direction::Up,
        40.0,
        0.7,
        0.22,
        0.0,
        0.2,
        true,
        Some(9),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected Part"),
    };
    let chip_soft_mesh = chip_soft.build_mesh("block".into(), "t/block".into());
    assert_mesh_closed(&chip_soft_mesh.triangles, "chipped_soft_block");
    assert!(
        chip_soft_mesh
            .triangles
            .iter()
            .any(|t| t.chip_role == ChipRole::Bevel && t.texture_idx.is_none()),
        "chipped bevel facets must stay untextured after soft cover"
    );

    // Reverse order: cover(soft) then chip() must also stay closed and retain soft cover!
    let rev = match part_cover_ex(
        &Part::new_box(1.0, 0.6, 1.0, stone, None, Some("block_rev".into()))
            .unwrap()
            .place(bottom, Vec3::ZERO)
            .texture(TextureKind::Stone, 1.0, 1.0, None, Some(3), 0)
            .unwrap(),
        snow.clone(),
        Direction::Up,
        40.0,
        0.7,
        0.22,
        0.0,
        0.2,
        true,
        Some(9),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Part(p) => p,
        CoverOutcome::Group(_) => panic!("expected Part"),
    }
    .chip(0.04, 1.0, Some(5), 0)
    .unwrap();
    let rev_asset = Asset::new("rev_chip".into(), vec![SceneNode::Part(rev)], None, None).unwrap();
    let rev_scene = rev_asset.build_scene_mesh();
    assert_mesh_closed(&rev_scene.meshes[0].triangles, "cover_then_chip_block");
    assert!(rev_scene.meshes[0]
        .triangles
        .iter()
        .any(|t| t.vertex_colors.is_some()));

    // Cover shell on chipped textured block: shell gets non-degenerate world-scale UVs
    let shell_grp = match part_cover_ex(
        &chipped,
        snow,
        Direction::Up,
        35.0,
        1.0,
        0.15,
        0.03,
        0.2,
        true,
        Some(12),
        0,
    )
    .unwrap()
    {
        CoverOutcome::Group(g) => g,
        CoverOutcome::Part(_) => panic!("expected Group for shell > 0"),
    };
    let shell_asset =
        Asset::new("chip_shell".into(), vec![SceneNode::Group(shell_grp)], None, None).unwrap();
    let built_sh = build_asset(&shell_asset, RenderMode::None).unwrap();
    assert!(built_sh.check.ok, "errors: {:?}", built_sh.check.errors);
    let sh_scene = shell_asset.build_scene_mesh();
    let cov = sh_scene
        .meshes
        .iter()
        .find(|m| m.name == "block_cover")
        .unwrap();
    assert_mesh_closed(&cov.triangles, "chipped_block_cover_shell");
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for t in &cov.triangles {
        for uv in &t.uv {
            u_min = u_min.min(uv[0]);
            u_max = u_max.max(uv[0]);
            v_min = v_min.min(uv[1]);
            v_max = v_max.max(uv[1]);
        }
    }
    assert!(
        (u_max - u_min) > 0.5 && (v_max - v_min) > 0.5,
        "cover shell must have world-scale UVs, got u=[{u_min}, {u_max}], v=[{v_min}, {v_max}]"
    );
    let (sh_gltf, _) = parse_glb(built_sh.glb.as_ref().unwrap()).unwrap();
    let cov_gltf = sh_gltf["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "block_cover")
        .unwrap();
    assert!(
        cov_gltf["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["attributes"].get("TEXCOORD_0").is_some()),
        "cover shell glTF primitives must export TEXCOORD_0"
    );
}

#[test]
fn slice7_merge_tile_shelter_uses_neighbour_copies_only_when_above() {
    let stone = Color::parse("#74726c").unwrap();
    let wood = Color::parse("#6e4c30").unwrap();
    let snow = Color::parse("#eef3f8").unwrap();
    let bottom = Anchor::parse("bottom").unwrap();

    // Tile length = 2.0 m (spanning x in [-1.0, +1.0]).
    // A high eave overhang sits on the left side and projects past x = -1.0 into x in [-1.55, -0.55]
    // at y = 1.7. When tiled at +2.0, the +tile copy's eave sits at x in [+0.45, +1.45] directly
    // above `bench_edge` (centered at x = +0.78, width = 0.36 -> x in [+0.60, +0.96], y = 0.45)!
    // Meanwhile `bench_open` sits at x = +0.05 (width = 0.36 -> x in [-0.13, +0.23], y = 0.45),
    // which has clear sky above in the center tile AND both ±tile copies!
    let make_scene = |tile_opt: Option<f64>| {
        let base = Part::new_box(2.0, 0.2, 1.0, stone.clone(), None, Some("base".into()))
            .unwrap()
            .place(bottom, Vec3::ZERO);
        let post = Part::new_box(0.16, 1.5, 0.16, wood.clone(), None, Some("post".into()))
            .unwrap()
            .place(bottom, Vec3::new(-0.85, 0.2, 0.0));
        let eave = Part::new_box(1.0, 0.12, 0.9, wood.clone(), None, Some("eave".into()))
            .unwrap()
            .place(bottom, Vec3::new(-1.05, 1.7, 0.0));
        let bench_edge = match part_cover_ex(
            &Part::new_box(0.36, 0.25, 0.36, wood.clone(), None, Some("bench_edge".into()))
                .unwrap()
                .place(bottom, Vec3::new(0.78, 0.2, 0.0)),
            snow.clone(),
            Direction::Up,
            35.0,
            1.0,
            0.25,
            0.0,
            0.2,
            true,
            Some(4),
            0,
        )
        .unwrap()
        {
            CoverOutcome::Part(p) => p,
            CoverOutcome::Group(_) => panic!("expected Part"),
        };
        let bench_open = match part_cover_ex(
            &Part::new_box(0.36, 0.25, 0.36, wood.clone(), None, Some("bench_open".into()))
                .unwrap()
                .place(bottom, Vec3::new(0.05, 0.2, 0.0)),
            snow.clone(),
            Direction::Up,
            35.0,
            1.0,
            0.25,
            0.0,
            0.2,
            true,
            Some(4),
            0,
        )
        .unwrap()
        {
            CoverOutcome::Part(p) => p,
            CoverOutcome::Group(_) => panic!("expected Part"),
        };
        let mut asset = Asset::new(
            "tiled_shelter".into(),
            vec![
                SceneNode::Part(base),
                SceneNode::Part(post),
                SceneNode::Part(eave),
                SceneNode::Part(bench_edge),
                SceneNode::Part(bench_open),
            ],
            None,
            None,
        )
        .unwrap();
        if let Some(tl) = tile_opt {
            asset = asset.with_tile(Some(tl), vec!["eave".into()]).unwrap();
        }
        asset.build_scene_mesh()
    };

    // With tile=2.0: bench_edge is sheltered by the +tile neighbour's overhanging eave,
    // while bench_open remains unsheltered and receives snow!
    let sc_tiled = make_scene(Some(2.0));
    let edge_tiled = sc_tiled.meshes.iter().find(|m| m.name == "bench_edge").unwrap();
    let open_tiled = sc_tiled.meshes.iter().find(|m| m.name == "bench_open").unwrap();
    assert!(
        edge_tiled.triangles.iter().all(|t| t.vertex_colors.is_none()),
        "bench_edge must be sheltered by the +tile copy's overhanging eave"
    );
    assert!(
        open_tiled.triangles.iter().any(|t| t.vertex_colors.is_some()),
        "bench_open has open sky in center and ±tile copies, so it must receive snow"
    );

    // Without tile: no +tile copy exists, so bench_edge is NOT sheltered and receives snow!
    let sc_untiled = make_scene(None);
    let edge_untiled = sc_untiled.meshes.iter().find(|m| m.name == "bench_edge").unwrap();
    assert!(
        edge_untiled.triangles.iter().any(|t| t.vertex_colors.is_some()),
        "without tile=, bench_edge has nothing above it and must receive snow"
    );
}

#[test]
fn slice7_merge_forms_lineup_views_and_textured_creature_bones_overlay() {
    let wood = Color::parse("#8b5a2b").unwrap();
    let leather = Color::parse("#6a4228").unwrap();
    let cloth = Color::parse("#355c7d").unwrap();
    let bottom = Anchor::parse("bottom").unwrap();

    // 1. Labelled forms lineup supports front, front left, and top (both untiled and tiled).
    let form_a = Asset::new(
        "kit".into(),
        vec![SceneNode::Part(
            Part::new_box(1.0, 1.2, 0.5, wood.clone(), None, Some("body".into()))
                .unwrap()
                .place(bottom, Vec3::ZERO)
                .texture(TextureKind::Wood, 1.0, 1.0, None, Some(1), 0)
                .unwrap(),
        )],
        None,
        None,
    )
    .unwrap()
    .with_tile(Some(1.0), Vec::new())
    .unwrap()
    .build_scene_mesh();
    let form_b = Asset::new(
        "kit".into(),
        vec![SceneNode::Part(
            Part::new_box(1.0, 0.8, 0.5, wood, None, Some("body".into()))
                .unwrap()
                .place(bottom, Vec3::ZERO)
                .texture(TextureKind::Wood, 1.0, 1.0, None, Some(2), 0)
                .unwrap(),
        )],
        None,
        None,
    )
    .unwrap()
    .with_tile(Some(1.0), Vec::new())
    .unwrap()
    .build_scene_mesh();

    let items = vec![("tall".to_string(), &form_a), ("short".to_string(), &form_b)];
    let lu_front =
        render_labeled_lineup_with_view(&items, Some((&form_a, 1.0)), LineupView::Front).unwrap();
    let lu_34 =
        render_labeled_lineup_with_view(&items, Some((&form_a, 1.0)), LineupView::FrontLeft)
            .unwrap();
    let lu_top =
        render_labeled_lineup_with_view(&items, Some((&form_a, 1.0)), LineupView::Top).unwrap();
    assert_eq!((lu_34.width, lu_34.height), (1024, 556));
    assert_ne!(lu_front.rgb, lu_34.rgb);
    assert_ne!(lu_34.rgb, lu_top.rgb);
    assert_ne!(lu_front.rgb, lu_top.rgb);

    // 2. Textured rigged creature: rig report + parts tile bones overlay work seamlessly.
    let skel = Skeleton::new(
        "skel".into(),
        vec![
            Bone::new("root".into(), Vec3::new(0.0, 0.4, 0.0), Vec3::new(0.0, 0.9, 0.0), None)
                .unwrap(),
            Bone::new(
                "head_bone".into(),
                Vec3::new(0.0, 0.9, 0.0),
                Vec3::new(0.0, 1.3, 0.0),
                Some("root".into()),
            )
            .unwrap(),
        ],
        None,
    )
    .unwrap();
    let sections = vec![
        Section::new(Vec3::new(0.0, 0.0, 0.0), 0.24, 0.20, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 0.5, 0.0), 0.28, 0.24, 0.8).unwrap(),
        Section::new(Vec3::new(0.0, 1.0, 0.0), 0.20, 0.18, 0.8).unwrap(),
    ];
    let torso_base = Part::new_loft(&sections, 8, leather, true, Some("torso".into()))
        .unwrap()
        .texture(TextureKind::Leather, 1.0, 1.0, None, Some(10), 0)
        .unwrap();
    let torso = torso_base
        .skin(vec!["root".into(), "head_bone".into()], 0.15)
        .unwrap();
    let crest_base = Part::new_box(0.24, 0.26, 0.24, cloth, None, Some("crest".into()))
        .unwrap()
        .place(bottom, Vec3::new(0.0, 0.98, 0.0))
        .texture(TextureKind::Cloth, 1.0, 1.0, None, Some(11), 0)
        .unwrap();
    let crest = crest_base.on_bone("head_bone".into()).unwrap();
    let nod = Clip::new(
        "nod".into(),
        1.0,
        vec![
            (0.0, Pose::empty()),
            (
                0.5,
                Pose::from_turns_and_moves(
                    vec![("head_bone".into(), vec![(Direction::Up, 18.0)])],
                    vec![],
                )
                .unwrap(),
            ),
            (1.0, Pose::empty()),
        ],
        true,
    )
    .unwrap();

    let rigged = Asset::new(
        "tex_critter".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(torso),
            SceneNode::Part(crest),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![nod])
    .unwrap();
    let unrigged = Asset::new(
        "tex_critter_plain".into(),
        vec![SceneNode::Part(torso_base), SceneNode::Part(crest_base)],
        None,
        None,
    )
    .unwrap();

    let b_rig = build_asset(&rigged, RenderMode::Tile(TileKind::Parts)).unwrap();
    let b_plain = build_asset(&unrigged, RenderMode::Tile(TileKind::Parts)).unwrap();
    assert!(b_rig.check.ok, "errors: {:?}", b_rig.check.errors);
    assert_eq!(b_rig.check.textures.len(), 2);
    let rig = b_rig
        .check
        .rig
        .as_ref()
        .expect("textured rigged creature must have rig report");
    assert_eq!(rig.skeletons.len(), 1);
    assert!(rig
        .parts
        .iter()
        .any(|p| p.part == "torso" && p.binding == "skinned"));
    assert!(rig
        .parts
        .iter()
        .any(|p| p.part == "crest" && p.binding == "on_bone"));
    assert_ne!(
        b_rig.png.as_ref().unwrap(),
        b_plain.png.as_ref().unwrap(),
        "parts tile on textured creature must draw visible bones overlay"
    );
}
