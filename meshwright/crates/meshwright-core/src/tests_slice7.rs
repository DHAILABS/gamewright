//! Slice 7 unit tests: UVs, procedural textures, mipmapped/UV renderer, glTF textures,
//! block courses, chip wear, and tiling seam checks.

use std::collections::HashMap;

use crate::blocks::{build_blocks_group, BlockTextureOption, BondKind, CourseSpec};
use crate::build_asset;
use crate::gltf::{export_glb, parse_glb};
use crate::math::{Anchor, Color, Direction, Palette, Vec3};
use crate::render::{render_labeled_lineup, RenderMode, Renderer, SoftwareRenderer, TileKind};
use crate::scene::{Asset, Part, SceneNode};
use crate::texture::{
    auto_tile_repeat, bake_texture, encode_rgba8_png, texture_catalog, TextureKind, TextureSpec,
    BASE_REPEAT_M, TEXTURE_SIZE,
};
use crate::uv::box_project_point;

#[test]
fn uvs_world_scale_box_agreement_tiled_copies_cylindrical_seam_and_moved_rest() {
    let col = Color::parse("#8a7e6e").unwrap();
    // 1. Box projection world scale (1 UV unit = 1 m) and neighbouring face edge agreement
    let b1 = Part::new_box(1.0, 2.0, 0.5, col.clone(), None, Some("bay_1".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let m1 = b1.build_mesh("bay_1".into(), "test/bay_1".into());
    for tri in &m1.triangles {
        // Every edge length in UV space on an axis-aligned box equals its 3D edge length!
        for k in 0..3 {
            let j = (k + 1) % 3;
            let d3 = tri.v[j].sub(tri.v[k]).length();
            let du = tri.uv[j][0] - tri.uv[k][0];
            let dv = tri.uv[j][1] - tri.uv[k][1];
            let d2 = du.hypot(dv);
            assert!(
                (d2 - d3).abs() < 1e-9,
                "UV edge length {d2} != 3D edge length {d3}"
            );
        }
    }
    // Check shared edge between Front (+Z) and Top (+Y): u == x matches identically
    let p_edge = Vec3::new(0.25, 2.0, 0.25);
    let uv_front = box_project_point(p_edge, Vec3::new(0.0, 0.0, 1.0));
    let uv_top = box_project_point(p_edge, Vec3::new(0.0, 1.0, 0.0));
    assert!((uv_front[0] - uv_top[0]).abs() < 1e-12);
    // Check shared edge between Front (+Z) and Left (+X): v == -y matches identically
    let p_side = Vec3::new(0.5, 1.2, 0.25);
    let uv_f = box_project_point(p_side, Vec3::new(0.0, 0.0, 1.0));
    let uv_l = box_project_point(p_side, Vec3::new(1.0, 0.0, 0.0));
    assert!((uv_f[1] - uv_l[1]).abs() < 1e-12);

    // 2. Two tiled copies at x in [-1, 1] and x in [1, 3]: UVs at shared seam x=1 agree mod 2m
    let p_a = box_project_point(Vec3::new(1.0, 1.5, 0.25), Vec3::new(0.0, 0.0, 1.0));
    let p_b = box_project_point(Vec3::new(-1.0, 1.5, 0.25), Vec3::new(0.0, 0.0, 1.0));
    assert!(((p_a[0] - p_b[0]) - 2.0).abs() < 1e-12);
    assert!((p_a[1] - p_b[1]).abs() < 1e-12);

    // 3. Cylindrical unwrap: seam sits at the back (-Z) and front (+Z) has continuous U
    let cyl = Part::new_cylinder(0.5, 1.5, 8, vec![col.clone()], None, Some("drum".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let cm = cyl.build_mesh("drum".into(), "test/drum".into());
    // Side 0 faces +Z (front); its u should sit near the middle of circumference (~pi * 0.5)
    let front_tri = &cm.triangles[0];
    assert!(front_tri.normal.z > 0.99);
    let circ = std::f64::consts::PI * 1.0;
    assert!(
        (front_tri.uv[0][0] - circ * 0.5).abs() < 0.05,
        "Front face u={:.3} should be near mid-unwrap {:.3}",
        front_tri.uv[0][0],
        circ * 0.5
    );
    // Back face (side 4 = sides/2) starts at u = 0 (seam at back!)
    let back_tri = &cm.triangles[4 * 2];
    assert!(back_tri.normal.z < -0.99);
    assert!(back_tri.uv[0][0].abs() < 1e-9);

    // 4. Moved hinged shape keeps rest-position UVs (texture does not swim when opened)
    let leaf = Part::new_box(0.6, 1.0, 0.04, col, None, Some("leaf".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .hinge(Vec3::new(0.3, 0.5, 0.0), Direction::Up, 0.0, 90.0)
        .unwrap();
    let asset = Asset::new("hinge_uv".into(), vec![SceneNode::Part(leaf)], None, None).unwrap();
    let rest = asset.build_scene_mesh();
    let moved = asset.build_moved_scene_mesh();
    assert_eq!(rest.meshes[0].triangles.len(), moved.meshes[0].triangles.len());
    for (rt, mt) in rest.meshes[0].triangles.iter().zip(moved.meshes[0].triangles.iter()) {
        assert_eq!(rt.uv, mt.uv, "Moved shape UVs must stay identical to rest UVs");
    }
    // Vertices DID move!
    assert_ne!(rest.meshes[0].triangles[0].v, moved.meshes[0].triangles[0].v);
}

#[test]
fn every_texture_kind_is_deterministic_tileable_and_preserves_average_color() {
    assert_eq!(texture_catalog().len(), 8);
    let col = Color::parse("#7c6e5c").unwrap();
    let target_srgb = [col.r as f64 / 255.0, col.g as f64 / 255.0, col.b as f64 / 255.0];

    for kind in TextureKind::USER_KINDS {
        let spec = TextureSpec {
            kind,
            color: col.clone(),
            scale: 1.0,
            scale_explicit: false,
            base_repeat_m: BASE_REPEAT_M,
            strength: 1.0,
            accent: None,
            seed: 42,
            grime: None,
            streaks: None,
        };
        let t1 = bake_texture(&spec).unwrap();
        let t2 = bake_texture(&spec).unwrap();
        assert_eq!(t1.width, TEXTURE_SIZE);
        assert_eq!(t1.height, TEXTURE_SIZE);
        assert_eq!(t1.srgb, t2.srgb, "Texture {:?} must be deterministic", kind);
        assert_eq!(t1.image_bytes, t2.image_bytes);
        assert_eq!(t1.mime_type, "image/jpeg");
        assert_eq!(&t1.image_bytes[0..3], b"\xff\xd8\xff");
        assert_eq!(t1.mips.len(), 10); // 512..=1

        // Check tileability: left column (x=0) and right column (x=W-1) match closely on average
        let w = t1.width as usize;
        let h = t1.height as usize;
        let mut edge_diff_sum = 0.0_f64;
        for y in 0..h {
            let l = (y * w) * 3;
            let r = (y * w + (w - 1)) * 3;
            for ch in 0..3 {
                edge_diff_sum += (t1.srgb[l + ch] as f64 - t1.srgb[r + ch] as f64).abs();
            }
        }
        let mean_edge_diff = edge_diff_sum / ((h * 3) as f64) / 255.0;
        assert!(
            mean_edge_diff < 0.04,
            "Texture {:?} left/right seam diff too high: {:.4}",
            kind,
            mean_edge_diff
        );

        // Check average colour equals target colour within small tolerance
        let mut sum = [0.0_f64; 3];
        let n = w * h;
        for i in 0..n {
            sum[0] += t1.srgb[i * 3] as f64 / 255.0;
            sum[1] += t1.srgb[i * 3 + 1] as f64 / 255.0;
            sum[2] += t1.srgb[i * 3 + 2] as f64 / 255.0;
        }
        for ch in 0..3 {
            let avg = sum[ch] / (n as f64);
            assert!(
                (avg - target_srgb[ch]).abs() < 0.015,
                "Texture {:?} ch {ch} avg {avg:.4} != target {:.4}",
                kind,
                target_srgb[ch]
            );
        }
    }
}

#[test]
fn gltf_embeds_png_repeat_sampler_and_reuses_identical_textures() {
    let col = Color::parse("#80786c").unwrap();
    let a = Part::new_box(0.8, 0.8, 0.8, col.clone(), None, Some("crate_a".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.4, 0.0, 0.0))
        .texture(TextureKind::Stone, 1.0, 1.0, None, None, 0)
        .unwrap();
    let b = Part::new_box(0.8, 0.8, 0.8, col, None, Some("crate_b".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.4, 0.0, 0.0))
        .texture(TextureKind::Stone, 1.0, 1.0, None, None, 0)
        .unwrap();
    let asset = Asset::new(
        "pair".into(),
        vec![SceneNode::Part(a), SceneNode::Part(b)],
        None,
        None,
    )
    .unwrap();

    let artifacts = build_asset(&asset, RenderMode::None).unwrap();
    assert!(artifacts.check.ok);
    assert_eq!(artifacts.check.textures.len(), 1, "Identical textures must be deduplicated");
    assert!(artifacts.check.texture_bytes > 1000);

    let (gltf, bin) = parse_glb(artifacts.glb.as_ref().unwrap()).unwrap();
    assert_eq!(gltf["images"].as_array().unwrap().len(), 1);
    assert_eq!(gltf["textures"].as_array().unwrap().len(), 1);
    let sampler = &gltf["samplers"][0];
    assert_eq!(sampler["wrapS"], 10497);
    assert_eq!(sampler["wrapT"], 10497);
    assert_eq!(sampler["minFilter"], 9987);
    assert_eq!(sampler["magFilter"], 9729);
    // Verify embedded JPEG signature and MIME type in BIN chunk
    assert_eq!(gltf["images"][0]["mimeType"], "image/jpeg");
    let bv_idx = gltf["images"][0]["bufferView"].as_u64().unwrap() as usize;
    let bv = &gltf["bufferViews"][bv_idx];
    let off = bv["byteOffset"].as_u64().unwrap() as usize;
    let len = bv["byteLength"].as_u64().unwrap() as usize;
    assert_eq!(&bin[off..off + 3], b"\xff\xd8\xff");
    assert_eq!(len, artifacts.check.texture_bytes);
    // Verify TEXCOORD_0 exists on every primitive
    for m in gltf["meshes"].as_array().unwrap() {
        for prim in m["primitives"].as_array().unwrap() {
            assert!(prim["attributes"].get("TEXCOORD_0").is_some());
        }
    }
}

#[test]
fn renderer_mipmaps_uv_view_and_determinism() {
    let col = Color::parse("#8a6846").unwrap();
    let panel = Part::new_box(1.0, 1.5, 0.25, col, None, Some("panel".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture(TextureKind::Wood, 0.5, 1.0, None, None, 0)
        .unwrap();
    let asset = Asset::new("wood_panel".into(), vec![SceneNode::Part(panel)], None, None).unwrap();
    let scene = asset.build_scene_mesh();

    let r = SoftwareRenderer;
    let out1 = r.render_mode(&scene, None, RenderMode::Sheet).unwrap();
    let out2 = r.render_mode(&scene, None, RenderMode::Sheet).unwrap();
    assert_eq!(out1.sheet.as_ref().unwrap().rgb, out2.sheet.as_ref().unwrap().rgb);
    assert_eq!(out1.view.as_ref().unwrap().rgb, out2.view.as_ref().unwrap().rgb);

    // UV checker view renders cleanly at 1024x1024
    let uv_out = r
        .render_mode(&scene, None, RenderMode::Tile(TileKind::UvFrontLeft))
        .unwrap();
    let uv_img = uv_out.view.unwrap();
    assert_eq!((uv_img.width, uv_img.height), (1024, 1024));
    assert_ne!(uv_img.rgb, out1.view.unwrap().rgb);
}

#[test]
fn blocks_courses_bond_core_openings_and_chip_closed_watertight() {
    let base = Color::parse("#a8543c").unwrap();
    let shade2 = Color::parse("#964934").unwrap();
    let cap = Color::parse("#54524e").unwrap();
    let courses = vec![
        CourseSpec::new(0.30, 0.04, None, None, None).unwrap(),
        CourseSpec::new(0.25, 0.0, None, None, None).unwrap(),
        CourseSpec::new(0.25, 0.0, None, None, None).unwrap(),
        CourseSpec::new(0.20, 0.02, Some(cap.clone()), None, None).unwrap(),
    ];
    let op = crate::building::Opening::new(1.0, 0.5, 0.5, 0.0, Some("arch".into())).unwrap();
    let planter = build_blocks_group(
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        1.0,
        courses,
        0.40,
        base.clone(),
        Some(vec![base.clone(), shade2]),
        (0.4, 0.6),
        0.012,
        BondKind::Running,
        0.0,
        0.015,
        &[op],
        Some(BlockTextureOption::from_kind(TextureKind::Stone)),
        7,
        0,
        "planter".into(),
    )
    .unwrap();

    // Expect core + 4 merged course parts = 5 parts total
    assert_eq!(planter.children.len(), 5);
    let asset = Asset::new(
        "planter_asset".into(),
        vec![SceneNode::Group(planter)],
        None,
        None,
    )
    .unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert!(art.check.ok);
    assert!(art.check.warnings.is_empty(), "Unexpected warnings: {:?}", art.check.warnings);

    // Check closed manifold topology of a chipped box (every directed edge has an exact reverse edge!)
    let slab = Part::new_box(0.8, 0.2, 0.6, cap, None, Some("hearth".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .chip(0.03, 0.75, Some(5), 0)
        .unwrap();
    let sm = slab.build_mesh("hearth".into(), "t/hearth".into());
    assert!(sm.triangles.len() > 12);
    let mut edge_counts: HashMap<((i64, i64, i64), (i64, i64, i64)), i32> = HashMap::new();
    let q = |p: Vec3| ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64, (p.z * 1e5).round() as i64);
    for tri in &sm.triangles {
        for k in 0..3 {
            let a = q(tri.v[k]);
            let b = q(tri.v[(k + 1) % 3]);
            *edge_counts.entry((a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &cnt) in &edge_counts {
        assert_eq!(cnt, 1, "Non-manifold edge");
        assert_eq!(
            edge_counts.get(&(b, a)).copied().unwrap_or(0),
            1,
            "Chipped box is not closed: missing reverse half-edge"
        );
    }
}

#[test]
fn tile_seam_passes_good_piece_and_warns_bad_pieces() {
    let wood = Color::parse("#7d5838").unwrap();
    let pal = Palette::new(None, vec![("wood".into(), wood.hex.clone())]).unwrap();

    // Good 1.0 m tiled piece with scale=0.5 (repeat = 1.0 m divides tile = 1.0 m)
    let good_box = Part::new_box(1.0, 1.2, 0.3, wood.clone(), None, Some("body".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture(TextureKind::Wood, 0.5, 1.0, None, None, 0)
        .unwrap();
    let good_asset = Asset::new(
        "good_bay".into(),
        vec![SceneNode::Part(good_box)],
        None,
        Some(pal.clone()),
    )
    .unwrap()
    .with_tile(Some(1.0), vec![])
    .unwrap();
    let good_art = build_asset(&good_asset, RenderMode::Sheet).unwrap();
    assert!(good_art.check.ok);
    assert!(
        good_art.check.warnings.is_empty(),
        "Good tiled piece warned: {:?}",
        good_art.check.warnings
    );
    // Sheet must have 4 columns (2048x1024) because `tiled` column was added!
    let sheet_bytes = good_art.sheet_png.unwrap();
    let width = u32::from_be_bytes(sheet_bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(sheet_bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (2048, 1024));

    // Bad piece 1: overhangs +/- tile/2
    let wide_box = Part::new_box(1.2, 1.2, 0.3, wood.clone(), None, Some("wide".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let bad_wide = Asset::new("bad_wide".into(), vec![SceneNode::Part(wide_box)], None, None)
        .unwrap()
        .with_tile(Some(1.0), vec![])
        .unwrap();
    let res_wide = build_asset(&bad_wide, RenderMode::None).unwrap();
    assert!(res_wide.check.warnings.iter().any(|w| w.code == "tile_seam"));

    // Bad piece 2: mismatched ends (extra pillar only on left end)
    let base_b = Part::new_box(1.0, 1.0, 0.3, wood.clone(), None, Some("base".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let extra_left = Part::new_box(0.1, 0.6, 0.3, wood.clone(), None, Some("spur".into()))
        .unwrap()
        .place(Anchor::parse("bottom_left").unwrap(), Vec3::new(0.5, 1.0, 0.0));
    let bad_ends = Asset::new(
        "bad_ends".into(),
        vec![SceneNode::Part(base_b), SceneNode::Part(extra_left)],
        None,
        None,
    )
    .unwrap()
    .with_tile(Some(1.0), vec![])
    .unwrap();
    let res_ends = build_asset(&bad_ends, RenderMode::None).unwrap();
    assert!(res_ends.check.warnings.iter().any(|w| w.code == "tile_seam" && w.tile_seam_overlap.is_some()));

    // Bad piece 3: texture repeat (2.0 m at scale=1.0) does not divide tile=1.0
    let bad_tex_box = Part::new_box(1.0, 1.2, 0.3, wood, None, Some("bad_tex".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture(TextureKind::Stone, 1.0, 1.0, None, None, 0)
        .unwrap();
    let bad_tex = Asset::new("bad_tex".into(), vec![SceneNode::Part(bad_tex_box)], None, None)
        .unwrap()
        .with_tile(Some(1.0), vec![])
        .unwrap();
    let res_tex = build_asset(&bad_tex, RenderMode::None).unwrap();
    assert!(res_tex
        .check
        .warnings
        .iter()
        .any(|w| w.code == "tile_seam" && w.message.contains("stone")));

    // Verify tiled forms lineup renders cleanly
    let sc = good_asset.build_scene_mesh();
    let lineup = render_labeled_lineup(&[("full".into(), &sc), ("empty".into(), &sc)], Some((&sc, 1.0))).unwrap();
    assert_eq!(lineup.width, 1024);
    assert_eq!(lineup.height, 556);
    let _ = export_glb(&sc);
}

#[test]
fn mipmap_sampling_is_nan_safe_and_grime_streaks_require_texture() {
    let col = Color::parse("#8a8278").unwrap();
    let moss = Color::parse("#3a4b2a").unwrap();
    let damp = Color::parse("#282624").unwrap();

    let untex = Part::new_box(1.0, 1.5, 0.3, col.clone(), None, Some("panel".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    assert!(untex.grime(moss.clone(), 0.8, 0.3, 0.6, None, 0).is_err());
    assert!(untex.streaks(damp.clone(), 0.3, None, 0).is_err());

    let weathered = untex
        .texture(TextureKind::RoughStone, 1.0, 1.0, None, Some(3), 0)
        .unwrap()
        .grime(moss, 0.8, 0.3, 0.65, Some(4), 0)
        .unwrap()
        .streaks(damp, 0.35, Some(5), 0)
        .unwrap();
    let asset = Asset::new("weathered".into(), vec![SceneNode::Part(weathered)], None, None).unwrap();
    let art = build_asset(&asset, RenderMode::Sheet).unwrap();
    assert!(art.check.ok);
    assert!(art.check.warnings.is_empty());
    assert!(art.bake_ms > 0.0);

    // Mipmap pyramid covers every power-of-2 level down to 1x1 and never returns NaN
    let spec = TextureSpec {
        kind: TextureKind::Stone,
        color: col,
        scale: 1.0,
        scale_explicit: false,
        base_repeat_m: BASE_REPEAT_M,
        strength: 1.0,
        accent: None,
        seed: 1,
        grime: None,
        streaks: None,
    };
    let baked = bake_texture(&spec).unwrap();
    assert_eq!(baked.mips.first().unwrap().width, 512);
    assert_eq!(baked.mips.last().unwrap().width, 1);
    for &(u, v, lod) in &[
        (0.0_f32, 0.0_f32, 0.0_f32),
        (-3.7, 12.4, 4.5),
        (f32::NAN, f32::INFINITY, f32::NAN),
        (0.5, 0.5, 99.0),
    ] {
        let rgb = baked.sample_trilinear(u, v, lod);
        assert!(rgb.iter().all(|c| c.is_finite() && *c >= 0.0 && *c <= 1.0));
    }
}

#[test]
fn auto_tile_repeat_keeps_texel_density_and_only_warns_forced_bad_scale() {
    assert!((auto_tile_repeat(1.0) - 1.0).abs() < 1e-9);
    assert!((auto_tile_repeat(1.5) - 1.5).abs() < 1e-9);
    assert!((auto_tile_repeat(2.0) - 2.0).abs() < 1e-9);
    assert!((auto_tile_repeat(3.0) - 1.5).abs() < 1e-9);
    assert!((auto_tile_repeat(4.0) - 2.0).abs() < 1e-9);

    let wood = Color::parse("#7d5838").unwrap();
    // Unforced scale (scale_explicit=false) on tile=1.0 -> auto 1.0 m repeat, 256x256 (256 px/m), 0 warnings
    let p1 = Part::new_box(1.0, 1.2, 0.3, wood.clone(), None, Some("panel".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture_with_scale_mode(TextureKind::Wood, 1.0, false, 1.0, None, None, 0)
        .unwrap();
    let a1 = Asset::new("auto_1m".into(), vec![SceneNode::Part(p1)], None, None)
        .unwrap()
        .with_tile(Some(1.0), vec![])
        .unwrap();
    let art1 = build_asset(&a1, RenderMode::None).unwrap();
    assert!(art1.check.ok);
    assert!(
        art1.check.warnings.is_empty(),
        "Auto-tiled 1.0 m piece should not warn: {:?}",
        art1.check.warnings
    );
    assert_eq!(art1.check.textures[0].width, 256);
    assert_eq!(art1.check.textures[0].height, 256);

    // Unforced scale on tile=1.5 -> auto 1.5 m repeat, 384x384 (256 px/m), 0 warnings
    let p15 = Part::new_box(1.5, 1.2, 0.3, wood.clone(), None, Some("panel15".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture_with_scale_mode(TextureKind::Stone, 1.0, false, 1.0, None, None, 0)
        .unwrap();
    let a15 = Asset::new("auto_15m".into(), vec![SceneNode::Part(p15)], None, None)
        .unwrap()
        .with_tile(Some(1.5), vec![])
        .unwrap();
    let art15 = build_asset(&a15, RenderMode::None).unwrap();
    assert!(art15.check.warnings.is_empty());
    assert_eq!(art15.check.textures[0].width, 384);
    assert_eq!(art15.check.textures[0].height, 384);

    // Explicit forced scale=1.0 (repeat=2.0 m) on tile=1.0 MUST still warn!
    let p_bad = Part::new_box(1.0, 1.2, 0.3, wood, None, Some("forced".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture_with_scale_mode(TextureKind::Stone, 1.0, true, 1.0, None, None, 0)
        .unwrap();
    let a_bad = Asset::new("forced_bad".into(), vec![SceneNode::Part(p_bad)], None, None)
        .unwrap()
        .with_tile(Some(1.0), vec![])
        .unwrap();
    let art_bad = build_asset(&a_bad, RenderMode::None).unwrap();
    assert!(art_bad
        .check
        .warnings
        .iter()
        .any(|w| w.code == "tile_seam" && w.message.contains("stone")));
}

#[test]
fn shade_sharing_uses_base_color_factor_and_falls_back_when_factor_exceeds_one() {
    // 1. Three shades of terracotta: darkest <= mid <= brightest on every channel -> 1 shared texture!
    let light = Color::parse("#b25a3e").unwrap();
    let mid = Color::parse("#9f4c34").unwrap();
    let dark = Color::parse("#8c3f2c").unwrap();
    let b1 = Part::new_box(0.5, 0.5, 0.5, dark, None, Some("b_dark".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.5, 0.0, 0.0))
        .texture(TextureKind::Stone, 1.0, 0.8, None, Some(7), 0)
        .unwrap();
    let b2 = Part::new_box(0.5, 0.5, 0.5, mid, None, Some("b_mid".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0))
        .texture(TextureKind::Stone, 1.0, 0.8, None, Some(7), 0)
        .unwrap();
    let b3 = Part::new_box(0.5, 0.5, 0.5, light, None, Some("b_light".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.5, 0.0, 0.0))
        .texture(TextureKind::Stone, 1.0, 0.8, None, Some(7), 0)
        .unwrap();
    let asset = Asset::new(
        "shades_shared".into(),
        vec![SceneNode::Part(b1), SceneNode::Part(b2), SceneNode::Part(b3)],
        None,
        None,
    )
    .unwrap();
    let art = build_asset(&asset, RenderMode::None).unwrap();
    assert_eq!(art.check.textures.len(), 1, "Three shades should share one baked texture");

    let (gltf, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    assert_eq!(gltf["images"].as_array().unwrap().len(), 1);
    assert_eq!(gltf["textures"].as_array().unwrap().len(), 1);
    let mats = gltf["materials"].as_array().unwrap();
    assert_eq!(mats.len(), 3, "Each shade gets its own material with baseColorFactor");
    let mut has_white = false;
    let mut has_darker = false;
    for m in mats {
        let pbr = &m["pbrMetallicRoughness"];
        assert_eq!(pbr["baseColorTexture"]["index"], 0);
        let f = pbr["baseColorFactor"].as_array().unwrap();
        let vals: Vec<f64> = f.iter().map(|v| v.as_f64().unwrap()).collect();
        assert!(vals.iter().all(|&v| (0.0..=1.0001).contains(&v)));
        if (vals[0] - 1.0).abs() < 1e-4 && (vals[1] - 1.0).abs() < 1e-4 && (vals[2] - 1.0).abs() < 1e-4 {
            has_white = true;
        } else if vals[0] < 0.95 {
            has_darker = true;
        }
    }
    assert!(has_white && has_darker);

    // 2. Mutually incompatible bright hues (#dd2222 red and #2222dd blue): factor would exceed 1 -> 2 textures!
    let red = Color::parse("#dd2222").unwrap();
    let blue = Color::parse("#2222dd").unwrap();
    let r_part = Part::new_box(0.5, 0.5, 0.5, red, None, Some("r_box".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(-0.25, 0.0, 0.0))
        .texture(TextureKind::Cloth, 1.0, 1.0, None, Some(1), 0)
        .unwrap();
    let b_part = Part::new_box(0.5, 0.5, 0.5, blue, None, Some("b_box".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.25, 0.0, 0.0))
        .texture(TextureKind::Cloth, 1.0, 1.0, None, Some(1), 0)
        .unwrap();
    let incompat = Asset::new(
        "incompat".into(),
        vec![SceneNode::Part(r_part), SceneNode::Part(b_part)],
        None,
        None,
    )
    .unwrap();
    let art2 = build_asset(&incompat, RenderMode::None).unwrap();
    assert_eq!(
        art2.check.textures.len(),
        2,
        "Incompatible hues must fall back to separate textures when factor > 1"
    );

    // 3. PNG helper remains available for RGBA alpha textures
    let rgba_png = encode_rgba8_png(2, 2, &[255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 64, 255, 255, 255, 0]).unwrap();
    assert_eq!(&rgba_png[0..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn chip_and_texture_are_order_independent_for_stone_and_wood() {
    let col = Color::parse("#7d6448").unwrap();
    for kind in [TextureKind::Stone, TextureKind::Wood] {
        let base = Part::new_box(0.9, 0.3, 0.4, col.clone(), None, Some("beam".into()))
            .unwrap()
            .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);

        let tex_then_chip = base
            .texture(kind, 1.0, 0.9, None, Some(11), 0)
            .unwrap()
            .chip(0.03, 0.75, Some(19), 0)
            .unwrap();
        let chip_then_tex = base
            .chip(0.03, 0.75, Some(19), 0)
            .unwrap()
            .texture(kind, 1.0, 0.9, None, Some(11), 0)
            .unwrap();

        let a1 = Asset::new("order_a".into(), vec![SceneNode::Part(tex_then_chip)], None, None).unwrap();
        let a2 = Asset::new("order_b".into(), vec![SceneNode::Part(chip_then_tex)], None, None).unwrap();
        let s1 = a1.build_scene_mesh();
        let s2 = a2.build_scene_mesh();
        assert_eq!(s1.meshes[0].triangles.len(), s2.meshes[0].triangles.len());
        let mut bevel_count = 0_usize;
        let mut textured_count = 0_usize;
        for (t1, t2) in s1.meshes[0].triangles.iter().zip(s2.meshes[0].triangles.iter()) {
            assert_eq!(t1.v, t2.v);
            assert_eq!(t1.uv, t2.uv);
            assert_eq!(t1.vertex_colors, t2.vertex_colors);
            assert_eq!(t1.texture_idx.is_some(), t2.texture_idx.is_some());
            if t1.vertex_colors.is_some() {
                bevel_count += 1;
                assert!(t1.texture_idx.is_none(), "Chipped bevel must keep pale untextured COLOR_0");
                assert!(t2.texture_idx.is_none(), "Chipped bevel must keep pale untextured COLOR_0");
            }
            if t1.texture_idx.is_some() {
                textured_count += 1;
            }
        }
        assert!(bevel_count >= 4, "Expected chipped bevel facets");
        assert!(textured_count >= 12, "Expected textured main face triangles");

        // Rendered front-left views must be byte-identical regardless of call order!
        let r = SoftwareRenderer;
        let img1 = r
            .render_mode(&s1, None, RenderMode::Tile(TileKind::FrontLeft))
            .unwrap()
            .view
            .unwrap();
        let img2 = r
            .render_mode(&s2, None, RenderMode::Tile(TileKind::FrontLeft))
            .unwrap()
            .view
            .unwrap();
        assert_eq!(
            img1.rgb, img2.rgb,
            "chip() then texture() must render identically to texture() then chip() for {:?}",
            kind
        );
    }
}

#[test]
fn merge_slice5_slice6_slice7_loft_uvs_skinned_textures_gradient_cover_and_filmstrip() {
    use crate::anim::{Clip, Pose};
    use crate::film::render_clip_filmstrip_with_atlas;
    use crate::rig::{Bone, Section, Skeleton};
    use crate::texture::TextureAtlas;

    let belly = Color::parse("#c2ad8e").unwrap();
    let back = Color::parse("#543d28").unwrap();
    let moss = Color::parse("#486634").unwrap();
    let horn = Color::parse("#8a7864").unwrap();

    // 1. Loft UVs unrolled around and along sections (world-scale metres)
    let sections = vec![
        Section::new(Vec3::new(0.0, 0.5, -0.4), 0.36, 0.32, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.52, 0.0), 0.44, 0.38, 1.0).unwrap(),
        Section::new(Vec3::new(0.0, 0.5, 0.4), 0.34, 0.30, 1.0).unwrap(),
    ];
    let loft = Part::new_loft(&sections, 8, back.clone(), true, Some("torso".into())).unwrap();
    let loft_m = loft.build_mesh("torso".into(), "c/torso".into());
    let u_min = loft_m.triangles.iter().flat_map(|t| t.uv.iter().map(|p| p[0])).fold(f64::INFINITY, f64::min);
    let u_max = loft_m.triangles.iter().flat_map(|t| t.uv.iter().map(|p| p[0])).fold(f64::NEG_INFINITY, f64::max);
    let v_min = loft_m.triangles.iter().flat_map(|t| t.uv.iter().map(|p| p[1])).fold(f64::INFINITY, f64::min);
    let v_max = loft_m.triangles.iter().flat_map(|t| t.uv.iter().map(|p| p[1])).fold(f64::NEG_INFINITY, f64::max);
    assert!(u_max - u_min > 0.8, "Loft U span should cover perimeter in metres: {}", u_max - u_min);
    assert!(v_max - v_min > 0.7, "Loft V span should cover spine length ~0.8m: {}", v_max - v_min);

    // 2. Displaced shape keeps rest-position UVs, and merge keeps part UVs
    let box_a = Part::new_box(0.5, 0.5, 0.5, horn.clone(), None, Some("a".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let rest_uvs: Vec<[[f64; 2]; 3]> = box_a.build_mesh("a".into(), "a".into()).triangles.iter().map(|t| t.uv).collect();
    let disp = box_a.displace(0.04, 0.4, Some(3), 0, None).unwrap();
    let disp_uvs: Vec<[[f64; 2]; 3]> = disp.build_mesh("a".into(), "a".into()).triangles.iter().map(|t| t.uv).collect();
    assert_eq!(rest_uvs, disp_uvs, "Displaced shape must keep rest-position UVs");
    let merged = Part::merge("merged_ab".into(), vec![SceneNode::Part(disp.clone())]).unwrap();
    let merged_uvs: Vec<[[f64; 2]; 3]> = merged.build_mesh("m".into(), "m".into()).triangles.iter().map(|t| t.uv).collect();
    assert_eq!(rest_uvs, merged_uvs, "Merged part must preserve child rest UVs");

    // 3. Textured skinned creature with gradient() + texture() on loft, cover() + texture() on bone box,
    //    and a looping clip. Verify TEXCOORD_0 + COLOR_0 + JOINTS_0 + WEIGHTS_0 + baseColorTexture in glTF,
    //    rest UVs do not swim under bone movement, and textured filmstrip renders differently from untextured!
    let b_root = Bone::new("spine".into(), Vec3::new(0.0, 0.5, -0.35), Vec3::new(0.0, 0.5, 0.0), None).unwrap();
    let b_chest = Bone::new("chest".into(), Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.5, 0.35), Some("spine".into())).unwrap();
    let skel = Skeleton::new("rig".into(), vec![b_root, b_chest], None).unwrap();

    let skinned_torso = loft
        .gradient(belly.clone(), back.clone(), Direction::Up, 0.0, 1.0)
        .unwrap()
        .texture(TextureKind::Leather, 1.0, 1.0, None, Some(5), 0)
        .unwrap()
        .skin(vec!["spine".into(), "chest".into()], 0.15)
        .unwrap();

    let crest = Part::new_box(0.24, 0.24, 0.24, horn.clone(), None, Some("crest".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.68, 0.15))
        .texture(TextureKind::Stone, 1.0, 1.0, None, Some(6), 0)
        .unwrap()
        .cover(moss.clone(), Direction::Up, 45.0, 1.0, Some(7), 0)
        .unwrap()
        .on_bone("chest".into())
        .unwrap();

    let stand = Part::new_box(0.2, 0.5, 0.2, back, None, Some("leg".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .on_bone("spine".into())
        .unwrap();

    let p0 = Pose::empty();
    let p1 = Pose::from_turns_and_moves(vec![("chest".into(), vec![(Direction::Up, 25.0)])], vec![]).unwrap();
    let clip = Clip::new("sway".into(), 1.0, vec![(0.0, p0.clone()), (0.5, p1), (1.0, p0)], true).unwrap();

    let asset = Asset::new(
        "tex_critter".into(),
        vec![
            SceneNode::Skeleton(skel),
            SceneNode::Part(skinned_torso),
            SceneNode::Part(crest),
            SceneNode::Part(stand),
        ],
        None,
        None,
    )
    .unwrap()
    .with_clips(vec![clip.clone()])
    .unwrap();

    let art = build_asset(&asset, RenderMode::Sheet).unwrap();
    assert!(art.check.ok, "Errors: {:?}", art.check.errors);
    assert_eq!(art.filmstrips.len(), 1);
    assert_eq!(art.filmstrips[0].0, "sway");

    // Verify glTF skinned mesh has TEXCOORD_0, JOINTS_0, WEIGHTS_0, COLOR_0, and baseColorTexture!
    let (gltf, _) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    assert!(gltf["images"].as_array().unwrap().len() >= 2);
    let skel_mesh = gltf["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "rig_mesh")
        .expect("Expected rig_mesh skinned mesh");
    let prims = skel_mesh["primitives"].as_array().unwrap();
    let mut saw_tex_and_color0 = false;
    for prim in prims {
        let attrs = &prim["attributes"];
        assert!(attrs.get("TEXCOORD_0").is_some(), "Every skinned primitive must export TEXCOORD_0");
        assert!(attrs.get("JOINTS_0").is_some());
        assert!(attrs.get("WEIGHTS_0").is_some());
        let mat_idx = prim["material"].as_u64().unwrap() as usize;
        let has_tex = gltf["materials"][mat_idx]["pbrMetallicRoughness"]
            .get("baseColorTexture")
            .is_some();
        if has_tex && attrs.get("COLOR_0").is_some() {
            saw_tex_and_color0 = true;
        }
    }
    assert!(saw_tex_and_color0, "Expected skinned primitive combining baseColorTexture and COLOR_0");

    // Verify deformed scene at t=0.5 keeps exact rest-position UVs (textures do not swim when bones bend!)
    let rest_scene = asset.build_scene_mesh();
    let posed_scene = crate::anim::pose_scene_at_clip_time(&rest_scene, &clip, 0.5);
    for (rm, pm) in rest_scene.meshes.iter().zip(posed_scene.meshes.iter()) {
        assert_eq!(rm.textures, pm.textures);
        for (rt, pt) in rm.triangles.iter().zip(pm.triangles.iter()) {
            assert_eq!(rt.uv, pt.uv, "Skinned UVs must not swim when bones move");
        }
    }

    // Verify filmstrip with atlas differs from filmstrip rendered without atlas (textures actually render on filmstrip!)
    let (atlas, _) = TextureAtlas::bake_for_scene(&rest_scene).unwrap();
    let (film_tex, _) = render_clip_filmstrip_with_atlas(&rest_scene, &clip, Some(&atlas));
    let (film_flat, _) = render_clip_filmstrip_with_atlas(&rest_scene, &clip, None);
    assert_eq!((film_tex.width, film_tex.height), (2048, 768));
    assert_ne!(film_tex.rgb, film_flat.rgb, "Filmstrip must render textures on animated creatures");
}

#[test]
fn merge_slice5b_slice7_curves_uvs_smooth_textures_chip_spin_and_detail() {
    use crate::building::{Opening, OpeningTop};
    use crate::curves::{rect_outline, CurvePath, DetailLevel, OpenFace, ShadingMode};
    use crate::gltf::parse_glb;
    use crate::render::{Renderer, SoftwareRenderer};
    use crate::scene::{Asset, Part, SceneNode};
    use std::collections::HashMap;

    let iron = Color::parse("#4e545c").unwrap();
    let stone = Color::parse("#8a867e").unwrap();
    let clay = Color::parse("#b86b4a").unwrap();
    let wood = Color::parse("#8c623a").unwrap();

    // 1. Tube & Sweep UVs: u around perimeter in metres, v along path in metres, finite & non-zero area.
    let s2 = std::f64::consts::FRAC_1_SQRT_2;
    let arc_path = CurvePath::new_arc(
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.5 * s2, 0.5 * s2, 0.0),
        Vec3::new(0.0, 0.5, 0.0),
    )
    .unwrap();
    let tube = Part::new_tube(
        arc_path.clone(),
        0.08,
        None,
        None,
        Some(16),
        iron.clone(),
        true,
        Some("arch_tube".into()),
    )
    .unwrap()
    .texture(TextureKind::Metal, 1.0, 1.0, None, Some(1), 0)
    .unwrap();
    let tube_pm = tube.build_mesh("arch_tube".into(), "a/arch_tube".into());
    assert!(!tube_pm.triangles.is_empty());
    let mut tu_max = f64::NEG_INFINITY;
    let mut tv_min = f64::INFINITY;
    for t in &tube_pm.triangles {
        assert!(t.texture_idx.is_some());
        for uv in t.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
            tu_max = tu_max.max(uv[0]);
            tv_min = tv_min.min(uv[1]);
        }
    }
    let expected_circ = 2.0 * std::f64::consts::PI * 0.08;
    let expected_arc = 0.5 * std::f64::consts::FRAC_PI_2;
    assert!(
        (tu_max - expected_circ).abs() < 0.05,
        "Tube u span {tu_max} should match circ {expected_circ}"
    );
    assert!(
        (-tv_min - expected_arc).abs() < 0.08,
        "Tube v span {} should match arc {expected_arc}",
        -tv_min
    );

    let sweep_rect = rect_outline(0.10, 0.06, 0.0).unwrap();
    let sweep = Part::new_sweep(
        &sweep_rect,
        arc_path.clone(),
        0.0,
        stone.clone(),
        true,
        Some("arch_sweep".into()),
    )
    .unwrap()
    .texture(TextureKind::Stone, 1.0, 1.0, None, Some(2), 0)
    .unwrap();
    let sweep_pm = sweep.build_mesh("arch_sweep".into(), "a/arch_sweep".into());
    let mut su_max = f64::NEG_INFINITY;
    let mut sv_min = f64::INFINITY;
    for t in &sweep_pm.triangles {
        assert!(t.texture_idx.is_some());
        for uv in t.uv {
            assert!(uv[0].is_finite() && uv[1].is_finite());
            su_max = su_max.max(uv[0]);
            sv_min = sv_min.min(uv[1]);
        }
    }
    assert!(
        (su_max - 0.32).abs() < 0.02,
        "Sweep u span {su_max} should match perimeter 0.32 m"
    );
    assert!(
        (-sv_min - expected_arc).abs() < 0.08,
        "Sweep v span {} should match arc {expected_arc}",
        -sv_min
    );

    // 2. Smooth hollow lathe (wall=) inner & outer wall UVs + hollow box inner UVs.
    let cup = Part::new_lathe_ex(
        vec![(0.0, 0.0), (0.20, 0.0), (0.24, 0.20), (0.20, 0.36)],
        Some(24),
        true,
        None,
        Some(0.025),
        vec![clay.clone()],
        None,
        Some("cup".into()),
        crate::scene::PartKind::Lathe,
    )
    .unwrap()
    .smooth(45.0)
    .unwrap()
    .texture(TextureKind::Plaster, 1.0, 1.0, None, Some(3), 0)
    .unwrap();
    let cup_pm = cup.build_mesh_with_options(
        "cup".into(),
        "a/cup".into(),
        Some(DetailLevel::Medium),
        ShadingMode::Flat,
    );
    assert!(cup_pm.is_smooth);
    let mut cv_min = f64::INFINITY;
    let mut cv_max = f64::NEG_INFINITY;
    let mut saw_inward_wall = false;
    for t in &cup_pm.triangles {
        assert!(t.texture_idx.is_some());
        let centroid = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
        let radial = Vec3::new(centroid.x, 0.0, centroid.z);
        if radial.length() > 0.05 && t.normal.dot(radial) < -0.02 {
            saw_inward_wall = true;
            let du1 = t.uv[1][0] - t.uv[0][0];
            let dv1 = t.uv[1][1] - t.uv[0][1];
            let du2 = t.uv[2][0] - t.uv[0][0];
            let dv2 = t.uv[2][1] - t.uv[0][1];
            assert!(
                (du1 * dv2 - dv1 * du2).abs() > 1e-8,
                "Inner lathe wall must have non-degenerate UVs"
            );
        }
        for uv in t.uv {
            cv_min = cv_min.min(uv[1]);
            cv_max = cv_max.max(uv[1]);
        }
    }
    assert!(saw_inward_wall, "Hollow lathe must emit inward-facing inner wall triangles");
    assert!(
        cv_max - cv_min > 0.85,
        "Hollow lathe v span must cover outer wall + rim + inner wall, got {}",
        cv_max - cv_min
    );

    let hollow_box = Part::new_box_ex(
        0.6,
        0.5,
        0.4,
        wood.clone(),
        None,
        None,
        false,
        Some(0.04),
        Some(OpenFace::Top),
        Some("crate".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
    .texture(TextureKind::Wood, 1.0, 1.0, None, Some(4), 0)
    .unwrap();
    let hb_pm = hollow_box.build_mesh("crate".into(), "a/crate".into());
    assert_eq!(hb_pm.triangles.len(), 28);
    assert!(hb_pm.triangles.iter().all(|t| t.texture_idx.is_some()));

    // 3. Bend & Twist keep rest-shape UVs (no swimming from bent world coordinates).
    let beam = Part::new_box(0.2, 1.2, 0.2, wood.clone(), None, Some("beam".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let bent = beam
        .bend(90.0, Direction::Up, Direction::Right, None)
        .unwrap()
        .texture(TextureKind::Stone, 1.0, 1.0, None, Some(5), 0)
        .unwrap();
    let bent_pm = bent.build_mesh("beam".into(), "a/beam".into());
    for t in &bent_pm.triangles {
        for uv in t.uv {
            assert!(
                uv[0].abs() <= 0.62 && uv[1].abs() <= 0.62,
                "Bent box UV {uv:?} escaped rest shape bounds"
            );
        }
    }
    let twisted = beam
        .twist(90.0, Direction::Up)
        .unwrap()
        .texture(TextureKind::Stone, 1.0, 1.0, None, Some(6), 0)
        .unwrap();
    let twisted_pm = twisted.build_mesh("beam".into(), "a/beam".into());
    for t in &twisted_pm.triangles {
        for uv in t.uv {
            assert!(
                uv[0].abs() <= 0.62 && uv[1].abs() <= 0.62,
                "Twisted box UV {uv:?} escaped rest shape bounds"
            );
        }
    }

    // 4. Bevels and Arched Opening reveals get asset-space box projection.
    let bev = Part::new_box_ex(
        0.6,
        0.4,
        0.4,
        stone.clone(),
        None,
        Some(0.04),
        true,
        None,
        None,
        Some("bev".into()),
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
    .texture(TextureKind::Stone, 1.0, 1.0, None, Some(7), 0)
    .unwrap();
    let bev_pm = bev.build_mesh("bev".into(), "a/bev".into());
    assert!(bev_pm.triangles.len() > 12);
    for t in &bev_pm.triangles {
        let expected_uv = crate::uv::box_project_tri(t.v, t.normal);
        for k in 0..3 {
            assert!((t.uv[k][0] - expected_uv[k][0]).abs() < 1e-6);
            assert!((t.uv[k][1] - expected_uv[k][1]).abs() < 1e-6);
        }
    }

    let arch_op = Opening {
        at: 1.0,
        width: 0.8,
        height: 1.4,
        sill: 0.0,
        top: OpeningTop::Round,
        rise: None,
        name: Some("door".into()),
    };
    let arch_wall = Part::new_wall(
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        2.0,
        0.3,
        stone.clone(),
        vec![arch_op],
        Some("arch_wall".into()),
    )
    .unwrap()
    .texture(TextureKind::Stone, 1.0, 1.0, None, Some(8), 0)
    .unwrap();
    let aw_pm = arch_wall.build_mesh("arch_wall".into(), "a/arch_wall".into());
    let mut saw_arch_reveal = false;
    for t in &aw_pm.triangles {
        let expected_uv = crate::uv::box_project_tri(t.v, t.normal);
        for k in 0..3 {
            assert!((t.uv[k][0] - expected_uv[k][0]).abs() < 1e-6);
            assert!((t.uv[k][1] - expected_uv[k][1]).abs() < 1e-6);
        }
        if t.normal.z.abs() < 0.1 && t.normal.x.abs() > 0.1 && t.normal.y.abs() > 0.1 {
            saw_arch_reveal = true;
        }
    }
    assert!(
        saw_arch_reveal,
        "Expected curved arch reveal triangles with box-projected UVs"
    );

    // 5. Stamps (.along) preserve copies' UVs.
    let stud = Part::new_lathe(
        vec![(0.04, 0.0), (0.04, 0.06)],
        8,
        vec![iron.clone()],
        None,
        Some("stud".into()),
    )
    .unwrap()
    .texture(TextureKind::Metal, 1.0, 1.0, None, Some(9), 0)
    .unwrap();
    let stud_uvs: Vec<[[f64; 2]; 3]> = stud
        .build_mesh("stud".into(), "s".into())
        .triangles
        .iter()
        .map(|t| t.uv)
        .collect();
    let stamped_grp = stud
        .along(&arc_path, Some(4), None, true, 0.0, 1.0, Some("studs".into()))
        .unwrap();
    assert_eq!(stamped_grp.children.len(), 4);
    for child in &stamped_grp.children {
        if let SceneNode::Part(cp) = child {
            let c_uvs: Vec<[[f64; 2]; 3]> = cp
                .build_mesh("c".into(), "c".into())
                .triangles
                .iter()
                .map(|t| t.uv)
                .collect();
            assert_eq!(stud_uvs, c_uvs, "Stamped copies must preserve their source UVs");
        }
    }

    // 6. chip() on curved parts: closed watertight manifold + pale worn facets.
    let chipped_tube = tube.chip(0.015, 0.5, Some(11), 0).unwrap();
    let ct_pm = chipped_tube.build_mesh("arch_tube".into(), "a/arch_tube".into());
    let mut edge_counts: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    let q = |p: Vec3| {
        (
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        )
    };
    for t in &ct_pm.triangles {
        for c in 0..3 {
            let a = q(t.v[c]);
            let b = q(t.v[(c + 1) % 3]);
            *edge_counts.entry((a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &cnt) in &edge_counts {
        assert_eq!(cnt, 1, "Chipped curved mesh must have manifold edges");
        assert_eq!(
            edge_counts.get(&(b, a)).copied().unwrap_or(0),
            1,
            "Chipped curved mesh must stay watertight"
        );
    }
    assert!(
        ct_pm.triangles.iter().any(|t| t.vertex_colors.is_some()),
        "Chipped curved part must tint chipped facets paler"
    );

    // 7. Smooth shading + textures: smooth glTF NORMALs AND split TEXCOORD_0 at UV seam, plus renderer check!
    let smooth_tex_asset = Asset::new(
        "smooth_cup".into(),
        vec![SceneNode::Part(
            cup.clone().place(Anchor::parse("bottom").unwrap(), Vec3::ZERO),
        )],
        None,
        None,
    )
    .unwrap()
    .with_detail(DetailLevel::Medium);
    let art_smooth = build_asset(&smooth_tex_asset, RenderMode::View).unwrap();
    assert!(art_smooth.check.ok, "Errors: {:?}", art_smooth.check.errors);
    let (gltf_s, bin_s) = parse_glb(art_smooth.glb.as_ref().unwrap()).unwrap();
    let prim_s = &gltf_s["meshes"][0]["primitives"][0];
    assert!(prim_s["attributes"].get("NORMAL").is_some());
    assert!(prim_s["attributes"].get("TEXCOORD_0").is_some());
    let n_acc = &gltf_s["accessors"][prim_s["attributes"]["NORMAL"].as_u64().unwrap() as usize];
    let n_bv = &gltf_s["bufferViews"][n_acc["bufferView"].as_u64().unwrap() as usize];
    let n_off = n_bv["byteOffset"].as_u64().unwrap() as usize;
    // Slice 28: corners are welded, so walk the triangles through the index buffer.
    let i_acc = &gltf_s["accessors"][prim_s["indices"].as_u64().unwrap() as usize];
    let i_bv = &gltf_s["bufferViews"][i_acc["bufferView"].as_u64().unwrap() as usize];
    let i_off = i_bv["byteOffset"].as_u64().unwrap() as usize;
    let i_wide = i_acc["componentType"].as_u64() == Some(5125);
    let idx_s: Vec<usize> = (0..i_acc["count"].as_u64().unwrap() as usize)
        .map(|k| {
            if i_wide {
                u32::from_le_bytes(bin_s[i_off + 4 * k..i_off + 4 * k + 4].try_into().unwrap()) as usize
            } else {
                u16::from_le_bytes(bin_s[i_off + 2 * k..i_off + 2 * k + 2].try_into().unwrap()) as usize
            }
        })
        .collect();
    let n_cnt = idx_s.len();
    let mut any_smooth_tri = false;
    for t in 0..(n_cnt / 3) {
        let read_v3 = |vi: usize| {
            let o = n_off + idx_s[vi] * 12;
            [
                f32::from_le_bytes(bin_s[o..o + 4].try_into().unwrap()),
                f32::from_le_bytes(bin_s[o + 4..o + 8].try_into().unwrap()),
                f32::from_le_bytes(bin_s[o + 8..o + 12].try_into().unwrap()),
            ]
        };
        let n0 = read_v3(t * 3);
        let n1 = read_v3(t * 3 + 1);
        let dot = n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2];
        if dot < 0.999 && dot > 0.5 {
            any_smooth_tri = true;
            break;
        }
    }
    assert!(
        any_smooth_tri,
        "Smooth textured glTF primitive must export distinct averaged per-vertex normals"
    );

    let uv_acc = &gltf_s["accessors"][prim_s["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize];
    let uv_bv = &gltf_s["bufferViews"][uv_acc["bufferView"].as_u64().unwrap() as usize];
    let uv_off = uv_bv["byteOffset"].as_u64().unwrap() as usize;
    let uv_cnt = idx_s.len();
    for t in 0..(uv_cnt / 3) {
        let read_u = |vi: usize| {
            let o = uv_off + idx_s[vi] * 8;
            f32::from_le_bytes(bin_s[o..o + 4].try_into().unwrap())
        };
        let u0 = read_u(t * 3);
        let u1 = read_u(t * 3 + 1);
        let u2 = read_u(t * 3 + 2);
        let span = u0.max(u1).max(u2) - u0.min(u1).min(u2);
        assert!(
            span < 0.25,
            "Smooth textured UV seam must stay split cleanly without wrap-back (got du={span})"
        );
    }

    let cup_untex = Part::new_lathe_ex(
        vec![(0.0, 0.0), (0.20, 0.0), (0.24, 0.20), (0.20, 0.36)],
        Some(24),
        true,
        None,
        Some(0.025),
        vec![clay],
        None,
        Some("cup".into()),
        crate::scene::PartKind::Lathe,
    )
    .unwrap()
    .smooth(45.0)
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let untex_asset = Asset::new("smooth_cup".into(), vec![SceneNode::Part(cup_untex)], None, None)
        .unwrap()
        .with_detail(DetailLevel::Medium);
    let renderer = SoftwareRenderer;
    let sm_tex_img = renderer
        .render_mode(&smooth_tex_asset.build_scene_mesh(), None, RenderMode::View)
        .unwrap()
        .view
        .unwrap();
    let sm_untex_img = renderer
        .render_mode(&untex_asset.build_scene_mesh(), None, RenderMode::View)
        .unwrap()
        .view
        .unwrap();
    assert_ne!(
        sm_tex_img.rgb, sm_untex_img.rgb,
        "Smooth textured render must display the baked texture"
    );

    // 8. Spin joint on textured part keeps exact rest-position UVs when spun!
    let wheel = Part::new_box(0.5, 0.5, 0.08, wood, None, Some("wheel".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO)
        .texture(TextureKind::Wood, 1.0, 1.0, None, Some(12), 0)
        .unwrap()
        .spin(Vec3::new(0.0, 0.25, 0.0), Direction::Front)
        .unwrap();
    let spin_asset = Asset::new("spinner".into(), vec![SceneNode::Part(wheel)], None, None).unwrap();
    let rest_sc = spin_asset.build_scene_mesh();
    let spun_sc = spin_asset.build_moved_scene_mesh_at_spin(90.0);
    let rest_uvs_s: Vec<[[f64; 2]; 3]> = rest_sc.meshes[0].triangles.iter().map(|t| t.uv).collect();
    let spun_uvs_s: Vec<[[f64; 2]; 3]> = spun_sc.meshes[0].triangles.iter().map(|t| t.uv).collect();
    assert_eq!(
        rest_uvs_s, spun_uvs_s,
        "Spin joint must keep rest-position UVs without swimming"
    );
    let spin_art = build_asset(&spin_asset, RenderMode::None).unwrap();
    let (spin_gltf, _) = parse_glb(spin_art.glb.as_ref().unwrap()).unwrap();
    assert_eq!(spin_gltf["animations"][0]["name"], "wheel_spin");
    assert!(spin_gltf["meshes"][0]["primitives"][0]["attributes"]
        .get("TEXCOORD_0")
        .is_some());

    // 9. Detail levels ("low" vs "high") keep texture pixel dimensions (256 px/m texel density) unchanged!
    let low_asset = smooth_tex_asset.clone().with_detail(DetailLevel::Low);
    let high_asset = smooth_tex_asset.clone().with_detail(DetailLevel::High);
    assert!(high_asset.triangles > low_asset.triangles);
    let art_low = build_asset(&low_asset, RenderMode::None).unwrap();
    let art_high = build_asset(&high_asset, RenderMode::None).unwrap();
    assert_eq!(art_low.check.textures.len(), art_high.check.textures.len());
    for (tl, th) in art_low.check.textures.iter().zip(art_high.check.textures.iter()) {
        assert_eq!(tl.width, th.width, "Texel density width must not change across detail levels");
        assert_eq!(tl.height, th.height, "Texel density height must not change across detail levels");
    }
}
