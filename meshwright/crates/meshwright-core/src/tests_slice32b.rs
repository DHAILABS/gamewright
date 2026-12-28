//! Slice 32b: findings from materials (normal-map convention, separate things on the ground,
//! stripes on every face, the studio's reflections, and the carousel's materials).

use serde_json::Value;

use crate::gltf::parse_glb;
use crate::gltf_normals::{gltf_spec_normal, gltf_tangent, renderer_normal};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Anchor, Color, Vec3};
use crate::render::RenderMode;
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset_with_options, BuildOptions};

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

fn old(base: BaseMaterial) -> MaterialSpec {
    MaterialSpec::new_ex(base, None, None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap()
}

fn build_realistic(parts: Vec<Part>) -> crate::BuildArtifacts {
    let asset = Asset::new("s32b".into(), parts.into_iter().map(SceneNode::Part).collect(), None, None)
        .unwrap()
        .with_style(StyleKind::Realistic);
    build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions { style_override: Some(StyleKind::Realistic), quality: BakeQuality::Standard, build_seed: 0 },
    )
    .unwrap()
}

fn angle_deg(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    d.acos().to_degrees()
}

fn floats(json: &Value, bin: &[u8], acc: usize) -> (Vec<f64>, usize) {
    let a = &json["accessors"][acc];
    let bv = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let start = bv["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = a["count"].as_u64().unwrap() as usize;
    let n = match a["type"].as_str().unwrap() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        _ => 4,
    };
    let ct = a["componentType"].as_u64().unwrap();
    let mut out = Vec::with_capacity(count * n);
    for i in 0..count * n {
        let v = match ct {
            5126 => f32::from_le_bytes(bin[start + 4 * i..start + 4 * i + 4].try_into().unwrap()) as f64,
            5125 => u32::from_le_bytes(bin[start + 4 * i..start + 4 * i + 4].try_into().unwrap()) as f64,
            5123 => u16::from_le_bytes(bin[start + 2 * i..start + 2 * i + 2].try_into().unwrap()) as f64,
            _ => panic!("component type {ct}"),
        };
        out.push(v);
    }
    (out, n)
}

#[test]
fn renderer_normal_follows_the_gltf_formula_with_the_written_tangent_and_texel() {
    // The renderer works in the engine's frame (bitangent toward +v); the glb carries the same
    // frame flipped (w negated, green inverted). For any frame and texel, the specification's
    // reconstruction from what the glb holds equals what the renderer draws.
    let mut worst = 0.0_f64;
    let mut s = 12345_u64;
    let mut rnd = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((s >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0
    };
    for k in 0..2000 {
        let n = [rnd(), rnd(), rnd()];
        let t = [rnd(), rnd(), rnd()];
        let w = if k % 2 == 0 { 1.0 } else { -1.0 };
        let tx = [rnd() * 0.7, rnd() * 0.7, 1.0];
        let l = (tx[0] * tx[0] + tx[1] * tx[1] + 1.0).sqrt();
        let texel = [tx[0] / l, tx[1] / l, 1.0 / l];
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let nn = [n[0] / nl, n[1] / nl, n[2] / nl];
        let tl = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        let along = (t[0] * nn[0] + t[1] * nn[1] + t[2] * nn[2]) / tl;
        if nl < 0.2 || tl < 0.2 || along.abs() > 0.95 {
            continue; // degenerate frames (in f32 the frame itself is not determined)
        }
        let r = renderer_normal(
            [nn[0] as f32, nn[1] as f32, nn[2] as f32],
            [t[0] as f32, t[1] as f32, t[2] as f32],
            w as f32,
            [texel[0] as f32, texel[1] as f32, texel[2] as f32],
        );
        let gt = gltf_tangent([t[0] as f32, t[1] as f32, t[2] as f32, w as f32]);
        let spec = gltf_spec_normal(
            nn,
            [gt[0] as f64, gt[1] as f64, gt[2] as f64, gt[3] as f64],
            [texel[0], -texel[1], texel[2]],
        );
        worst = worst.max(angle_deg([r[0] as f64, r[1] as f64, r[2] as f64], spec));
    }
    assert!(worst < 0.05, "renderer (f32)  and glTF reconstruction differ by up to {worst:.4} degrees");
}

#[test]
fn known_slopes_tilt_by_their_angle_toward_u_and_image_up() {
    // A flat face facing +Z with u along +X and glTF v running down the face (-Y): a texel
    // tilted by `a` in x tilts the normal by `a` toward +X; in y (glTF "up") toward +Y.
    let n = [0.0, 0.0, 1.0];
    // The engine's tangent for this face: T = +X, bitangent toward +v (down, -Y): cross(N, T) = +Y, so w = -1.
    let engine_t = [1.0_f32, 0.0, 0.0, -1.0];
    let gt = gltf_tangent(engine_t);
    for a in [5.0_f64, 10.0, 30.0, 45.0] {
        let (s, c) = a.to_radians().sin_cos();
        let along_u = gltf_spec_normal(n, [gt[0] as f64, gt[1] as f64, gt[2] as f64, gt[3] as f64], [s, 0.0, c]);
        assert!((angle_deg(along_u, n) - a).abs() < 1e-6 && along_u[0] > 0.0, "{a}: {along_u:?}");
        let up = gltf_spec_normal(n, [gt[0] as f64, gt[1] as f64, gt[2] as f64, gt[3] as f64], [0.0, s, c]);
        assert!((angle_deg(up, n) - a).abs() < 1e-6 && up[1] > 0.0, "{a}: green up must tilt toward image up (+Y): {up:?}");
        // The renderer, given the engine's texel (green negated back), draws the same normal.
        let r = renderer_normal([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], -1.0, [0.0, -s as f32, c as f32]);
        assert!(angle_deg([r[0] as f64, r[1] as f64, r[2] as f64], up) < 0.05);
    }
}

#[test]
fn glb_tangents_point_the_bitangent_up_the_image_and_rounded_edges_tilt_outward() {
    // End to end on a built box: in the glb, cross(N, T) * w points toward -v (glTF's "+Y is up",
    // as Khronos's NormalTangentMirrorTest and Godot's own tangents have it), and the baked 3 mm
    // rounded edges, reconstructed by the specification's formula from the glb alone, tilt the
    // front face's normal up near its top edge and down near its bottom edge.
    let part = Part::new_box(0.2, 0.2, 0.2, col("#808080"), None, Some("b".into()))
        .unwrap()
        .apply_material(old(BaseMaterial::Steel))
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let art = build_realistic(vec![part]);
    let (json, bin) = parse_glb(art.glb.as_ref().unwrap()).unwrap();
    let prim = &json["meshes"][0]["primitives"][0];
    let attr = &prim["attributes"];
    let (pos, _) = floats(&json, &bin, attr["POSITION"].as_u64().unwrap() as usize);
    let (nrm, _) = floats(&json, &bin, attr["NORMAL"].as_u64().unwrap() as usize);
    let (tan, _) = floats(&json, &bin, attr["TANGENT"].as_u64().unwrap() as usize);
    let (uv, _) = floats(&json, &bin, attr["TEXCOORD_0"].as_u64().unwrap() as usize);
    let (idx, _) = floats(&json, &bin, prim["indices"].as_u64().unwrap() as usize);
    let mat = &json["materials"][prim["material"].as_u64().unwrap() as usize];
    assert_eq!(mat["normalTexture"]["scale"].as_f64().unwrap_or(1.0), 1.0);
    let tex = mat["normalTexture"]["index"].as_u64().unwrap() as usize;
    let img = json["textures"][tex]["source"].as_u64().unwrap() as usize;
    let bv = &json["bufferViews"][json["images"][img]["bufferView"].as_u64().unwrap() as usize];
    let off = bv["byteOffset"].as_u64().unwrap_or(0) as usize;
    let png = &bin[off..off + bv["byteLength"].as_u64().unwrap() as usize];
    let im = crate::model_reference::decode_png_rgb(png).unwrap();
    let texel = |u: f64, v: f64| -> [f64; 3] {
        let x = ((u * im.width as f64) as usize).min(im.width as usize - 1);
        let y = ((v * im.height as f64) as usize).min(im.height as usize - 1);
        let i = (y * im.width as usize + x) * 3;
        let d = |b: u8| b as f64 / 255.0 * 2.0 - 1.0;
        let t = [d(im.rgb[i]), d(im.rgb[i + 1]), d(im.rgb[i + 2])];
        let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        [t[0] / l, t[1] / l, t[2] / l]
    };
    let (mut up_side, mut down_side) = (0usize, 0usize);
    let (mut top_tilt, mut bottom_tilt, mut mid_tilt) = (Vec::new(), Vec::new(), Vec::new());
    for tri in idx.chunks(3) {
        let v: Vec<usize> = tri.iter().map(|&i| i as usize).collect();
        let p = |k: usize| [pos[3 * v[k]], pos[3 * v[k] + 1], pos[3 * v[k] + 2]];
        let q = |k: usize| [uv[2 * v[k]], uv[2 * v[k] + 1]];
        let e1 = [p(1)[0] - p(0)[0], p(1)[1] - p(0)[1], p(1)[2] - p(0)[2]];
        let e2 = [p(2)[0] - p(0)[0], p(2)[1] - p(0)[1], p(2)[2] - p(0)[2]];
        let d1 = [q(1)[0] - q(0)[0], q(1)[1] - q(0)[1]];
        let d2 = [q(2)[0] - q(0)[0], q(2)[1] - q(0)[1]];
        let det = d1[0] * d2[1] - d1[1] * d2[0];
        if det.abs() < 1e-14 {
            continue;
        }
        let dpdv = [
            (e2[0] * d1[0] - e1[0] * d2[0]) / det,
            (e2[1] * d1[0] - e1[1] * d2[0]) / det,
            (e2[2] * d1[0] - e1[2] * d2[0]) / det,
        ];
        let n = [nrm[3 * v[0]], nrm[3 * v[0] + 1], nrm[3 * v[0] + 2]];
        let t = [tan[4 * v[0]], tan[4 * v[0] + 1], tan[4 * v[0] + 2], tan[4 * v[0] + 3]];
        let c = [n[1] * t[2] - n[2] * t[1], n[2] * t[0] - n[0] * t[2], n[0] * t[1] - n[1] * t[0]];
        let b = [c[0] * t[3], c[1] * t[3], c[2] * t[3]];
        if b[0] * dpdv[0] + b[1] * dpdv[1] + b[2] * dpdv[2] < 0.0 {
            up_side += 1;
        } else {
            down_side += 1;
        }
        // Front face (+Z): sample along the triangle at points near the top, bottom and middle.
        if n[2] > 0.99 {
            for i in 0..=20 {
                for j in 0..=(20 - i) {
                    let (a, bb) = (i as f64 / 20.0, j as f64 / 20.0);
                    let cc = 1.0 - a - bb;
                    let y = p(0)[1] * a + p(1)[1] * bb + p(2)[1] * cc;
                    let x = p(0)[0] * a + p(1)[0] * bb + p(2)[0] * cc;
                    if x.abs() > 0.08 {
                        continue;
                    }
                    let u = q(0)[0] * a + q(1)[0] * bb + q(2)[0] * cc;
                    let vv = q(0)[1] * a + q(1)[1] * bb + q(2)[1] * cc;
                    let world = gltf_spec_normal(n, t, texel(u, vv));
                    if y > 0.2 - 0.0012 {
                        top_tilt.push(world[1]);
                    } else if y < 0.0012 {
                        bottom_tilt.push(world[1]);
                    } else if (y - 0.1).abs() < 0.05 {
                        mid_tilt.push(angle_deg(world, n));
                    }
                }
            }
        }
    }
    assert!(up_side > 0 && down_side == 0, "bitangents toward -v: {up_side}, toward +v: {down_side}");
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    assert!(!top_tilt.is_empty() && !bottom_tilt.is_empty() && !mid_tilt.is_empty());
    assert!(mean(&top_tilt) > 0.17, "near the top edge the normal tilts up by over 10 degrees: {}", mean(&top_tilt));
    assert!(mean(&bottom_tilt) < -0.17, "near the bottom edge it tilts down: {}", mean(&bottom_tilt));
    assert!(mean(&mid_tilt) < 3.0, "the middle of the face is flat: {} degrees", mean(&mid_tilt));
}

fn srgb_of(hdr: [f32; 3]) -> [f32; 3] {
    let t = crate::pbr::aces_filmic_rgb(hdr);
    [crate::math::linear_to_srgb(t[0]), crate::math::linear_to_srgb(t[1]), crate::math::linear_to_srgb(t[2])]
}

/// The four sheet views' camera directions (from the asset toward the camera).
fn sheet_views() -> [(&'static str, [f32; 3]); 4] {
    let (s35, c35) = 35f32.to_radians().sin_cos();
    let (s30, c30) = 30f32.to_radians().sin_cos();
    [
        ("front left", [s35 * c30, s30, c35 * c30]),
        ("back right", [-s35 * c30, s30, -c35 * c30]),
        ("front", [0.0, 0.0, 1.0]),
        ("left", [1.0, 0.0, 0.0]),
    ]
}

fn shade_metal(rough: f32, n: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    let ibl = crate::pbr::StudioIbl::global();
    let steel = [0.65_f32, 0.67, 0.70];
    let hdr = crate::transparent::shade_pbr_linear_with_clearcoat(
        steel, rough, 1.0, 1.0, n, n, v, [1.0, 1.0, 1.0], 0.0, 0.03, ibl,
    );
    srgb_of(hdr)
}

#[test]
fn up_facing_metal_does_not_bloom_white_from_any_sheet_view() {
    // The web session's espresso machine: steel tops at roughness 0.28 to 0.5 went pure white from
    // the back right (0.96 to 0.98 in sRGB before slice 32b) and grey from the front left.
    for rough in [0.28_f32, 0.4, 0.5] {
        let mut by_view = Vec::new();
        for (name, v) in sheet_views() {
            let s = shade_metal(rough, [0.0, 1.0, 0.0], v);
            let m = s[0].max(s[1]).max(s[2]);
            eprintln!("rough {rough} {name}: srgb {s:?}");
            assert!(m < 0.9, "roughness {rough}, {name}: up-facing steel blooms to {m:.3}");
            by_view.push((name, m));
        }
        let fl = by_view.iter().find(|(n, _)| *n == "front left").unwrap().1;
        let br = by_view.iter().find(|(n, _)| *n == "back right").unwrap().1;
        assert!((fl - br).abs() < 0.12, "roughness {rough}: front left {fl:.3} and back right {br:.3} differ too much");
    }
}

#[test]
fn a_flat_chrome_face_mirrors_a_studio_with_structure() {
    // Across a 30 cm face seen from about a metre, the reflected direction sweeps some 15 degrees.
    // A flat mirror shows its surroundings there (not one grey): its tone must vary by more than
    // 0.1 in sRGB over that sweep, for the front and the side face, from the front left.
    let (_, v0) = sheet_views()[0];
    for n in [[0.0_f32, 0.0, 1.0], [1.0, 0.0, 0.0]] {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for i in -4..=4 {
            for j in -4..=4 {
                let (a, b) = ((i as f32 * 2.0).to_radians(), (j as f32 * 2.0).to_radians());
                let v = [v0[0] + a, v0[1] + b, v0[2] - a * 0.5];
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let v = [v[0] / l, v[1] / l, v[2] / l];
                let s = shade_metal(0.05, n, v);
                let y = 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2];
                lo = lo.min(y);
                hi = hi.max(y);
            }
        }
        eprintln!("normal {n:?}: chrome tone {lo:.3} to {hi:.3}");
        assert!(hi - lo > 0.1, "flat chrome facing {n:?} reads as one grey: {lo:.3} to {hi:.3}");
        assert!(lo > 0.12, "flat chrome facing {n:?} goes black: {lo:.3}");
    }
}

/// Mean absolute change of a mask over `step` metres along `dir` on the front face (+Z normal).
fn mask_change(m: &crate::layers::Mask, dir: [f64; 2], step: f64) -> f64 {
    let ctx = |x: f64, y: f64| crate::layers::MaskCtx::vertex([x, y, 0.1], [0.0, 0.0, 1.0], [x, -y], None, 7);
    let mut total = 0.0;
    let mut n = 0;
    for i in 0..40 {
        for j in 0..40 {
            let x = -0.2 + i as f64 * 0.01;
            let y = 0.05 + j as f64 * 0.01;
            let a = m.eval(&ctx(x, y));
            let b = m.eval(&ctx(x + dir[0] * step, y + dir[1] * step));
            total += (a - b).abs();
            n += 1;
        }
    }
    total / n as f64
}

#[test]
fn streaks_run_down_by_default_and_level_at_ninety_degrees() {
    use crate::layers::{Mask, NoiseKind};
    let down = Mask::Noise { scale: 0.05, kind: NoiseKind::Streaks, seed: 3 };
    let level = Mask::Streaks { scale: 0.05, seed: 3, angle: 90.0 };
    let (dx, dy) = (mask_change(&down, [1.0, 0.0], 0.02), mask_change(&down, [0.0, 1.0], 0.02));
    let (lx, ly) = (mask_change(&level, [1.0, 0.0], 0.02), mask_change(&level, [0.0, 1.0], 0.02));
    // Streaks change little along their run and much across it.
    assert!(dy * 2.0 < dx, "default streaks should run down: across {dx:.3}, along {dy:.3}");
    assert!(lx * 2.0 < ly, "angle=90 streaks should run level: along {lx:.3}, across {ly:.3}");
    let slant = Mask::Streaks { scale: 0.05, seed: 3, angle: 45.0 };
    let r = std::f64::consts::FRAC_1_SQRT_2;
    // 45 degrees turns "down" toward the face's level direction: test both diagonals, one runs.
    let (d1, d2) = (mask_change(&slant, [r, -r], 0.02), mask_change(&slant, [r, r], 0.02));
    assert!(d1.min(d2) * 2.0 < d1.max(d2), "angle=45 streaks should run diagonally: {d1:.3} / {d2:.3}");
}

#[test]
fn level_stripes_sit_at_a_height_on_every_face() {
    use crate::layers::{Mask, MaskCtx};
    let m = Mask::Level { width: 0.02, gap: 0.3, offset: 0.18 };
    for normal in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.70710678, 0.0, 0.70710678]] {
        for (y, want) in [(0.17, 0.0), (0.185, 1.0), (0.195, 1.0), (0.205, 0.0), (0.505, 1.0)] {
            let v = m.eval(&MaskCtx::vertex([0.3, y, -0.2], normal, [0.9, 0.1], None, 1));
            assert!((v - want).abs() < 1e-6, "normal {normal:?} y {y}: {v} (want {want})");
        }
    }
}

#[test]
fn tinted_felt_has_a_sheen_of_its_tint_not_its_default_green() {
    use crate::material::MaterialSpec;
    let felt = crate::principled::named_base("felt").unwrap();
    let tint = crate::math::Color::parse("#2a2826").unwrap();
    let m = MaterialSpec::new_principled(felt, Some(tint), None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap();
    let s = m.principled.as_ref().unwrap().sheen_linear();
    eprintln!("tinted felt sheen {s:?}");
    assert!(s[1] < s[0] * 1.15 && s[1] < s[2] * 1.25, "sheen should be near-neutral like the tint: {s:?}");
    // Untinted felt keeps its green sheen.
    let plain = crate::principled::named_base("felt").unwrap();
    let s0 = MaterialSpec::new_principled(plain, None, None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap();
    let s0 = s0.principled.as_ref().unwrap().sheen_linear();
    assert!(s0[1] > s0[0] * 1.2, "{s0:?}");
}

#[test]
fn pale_frosted_glass_keeps_the_colour_of_what_stands_behind_it() {
    use crate::material::{BaseMaterial, MaterialSpec};
    use crate::transparent::{shade_transparent_linear, OpticalMaterialProps};
    let ibl = crate::pbr::StudioIbl::global();
    let red = [0.45_f32, 0.03, 0.03];
    for clarity in [0.5, 0.8] {
        let m = MaterialSpec::new_ex(BaseMaterial::FrostedGlass, None, None, None, 0.0, 0.0, 1.0, 0, Some(clarity), None)
            .unwrap();
        let props = OpticalMaterialProps::from_material(&m, 0.004);
        let bc = m.effective_base_linear();
        let n = [0.0_f32, 0.0, 1.0];
        let out = shade_transparent_linear(bc, 0.45, props, n, n, red, [1.0; 3], false, ibl);
        // Through one wall the red stays red: green and blue stay well under half of red.
        let ratio = out[1].max(out[2]) / out[0];
        eprintln!("frosted clarity {clarity}: {out:?} (green/red {ratio:.2})");
        assert!(ratio < 0.5, "frosted glass at clarity {clarity} washes red out to {out:?}");
    }
}

/// Of the strongest gradients of a thresholded noise over a face, the share pointing within 10
/// degrees of the face's axes (0.22 for contours with no preferred direction).
fn axis_aligned_share(f: &dyn Fn(f64, f64) -> f64) -> f64 {
    let n = 240;
    let step = 0.0005;
    let v: Vec<f64> = (0..n * n).map(|i| f((i % n) as f64 * step, (i / n) as f64 * step)).collect();
    let mut grads = Vec::new();
    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let gx = v[y * n + x + 1] - v[y * n + x - 1];
            let gy = v[(y + 1) * n + x] - v[(y - 1) * n + x];
            let m = gx.hypot(gy);
            if m > 0.05 {
                grads.push(gy.atan2(gx).to_degrees().rem_euclid(90.0));
            }
        }
    }
    let near = grads.iter().filter(|a| **a < 10.0 || **a > 80.0).count();
    near as f64 / grads.len().max(1) as f64
}

#[test]
fn thresholded_cloud_masks_have_no_stair_stepped_contours() {
    use crate::layers::{Mask, MaskCtx, NoiseKind};
    let mask = Mask::Threshold {
        m: Box::new(Mask::Noise { scale: 0.012, kind: NoiseKind::Cloud, seed: 5 }),
        at: 0.5,
        soft: 0.25,
    };
    let turned = axis_aligned_share(&|x, y| mask.eval(&MaskCtx::vertex([x, y, 0.1], [0.0, 0.0, 1.0], [x, -y], None, 3)));
    let grid = axis_aligned_share(&|x, y| {
        let n = crate::material::world_fbm_3d([x, y, 0.1], 1.0 / 0.012, 4, None, 5 ^ 3 ^ 0x4d41_534b);
        let v = ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 1.0);
        let t = ((v - 0.25) / 0.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    });
    eprintln!("axis-aligned share: turned {turned:.3}, plain grid {grid:.3}");
    // No preferred direction is 0.222; the plain grid measured 0.262.
    assert!(turned < 0.245 && turned < grid, "thresholded cloud contours follow the axes: {turned:.3}");
}
