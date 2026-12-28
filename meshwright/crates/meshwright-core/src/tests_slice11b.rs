//! Slice 11b: what the oil-lamp and shrine-lantern cold tests found (lacquer that fills the
//! grain, transparent parts inside transparent parts, filling a vessel, clear liquids and
//! glass, glow in the realistic style, toon shadows, outlines, curved roofs and cel bands).

use crate::material::{compose_material_texel, BaseMaterial, CoatingKind, MaterialSpec, TexelMasks};
use crate::pbr::StudioIbl;
use crate::transparent::{shade_pbr_linear_with_clearcoat, shade_transparent_linear, OpticalMaterialProps};

fn open_masks(edge: f32) -> TexelMasks {
    TexelMasks { ao: 1.0, edge_wear: edge, cavity: 0.0, height_m: 0.3, asset_height_m: 0.6, up_facing: 1.0 }
}

fn oak(coating: Option<CoatingKind>, wear: f64) -> MaterialSpec {
    MaterialSpec::new(BaseMaterial::Oak, None, coating, None, wear, 0.0, 1.0, 0).unwrap()
}

/// Mean micro-normal tilt and mean base colour over a patch of the material.
fn patch_stats(m: &MaterialSpec, edge: f32) -> (f32, [f32; 3]) {
    let mut tilt = 0.0_f32;
    let mut col = [0.0_f32; 3];
    let n = 40;
    for i in 0..n {
        for j in 0..n {
            let u = 0.30 * i as f64 / n as f64;
            let v = 0.30 * j as f64 / n as f64;
            let s = compose_material_texel(m, u, v, [u, 0.3, v], false, 2.0, None, open_masks(edge));
            tilt += (s.micro_normal[0].powi(2) + s.micro_normal[1].powi(2)).sqrt();
            for c in 0..3 {
                col[c] += s.base_color[c];
            }
        }
    }
    let k = (n * n) as f32;
    (tilt / k, [col[0] / k, col[1] / k, col[2] / k])
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[test]
fn lacquer_fills_the_grain_keeps_its_colour_and_raises_the_highlight_on_oak() {
    let (bare_tilt, bare_col) = patch_stats(&oak(None, 0.0), 0.0);
    let (lac_tilt, lac_col) = patch_stats(&oak(Some(CoatingKind::Lacquer), 0.0), 0.0);
    let (var_tilt, _) = patch_stats(&oak(Some(CoatingKind::Varnish), 0.0), 0.0);
    assert!(bare_tilt > 0.01, "oak has grain relief: {bare_tilt}");
    assert!(lac_tilt < 0.12 * bare_tilt, "lacquer flattens the grain: {lac_tilt} vs {bare_tilt}");
    assert!(var_tilt < 0.5 * bare_tilt && var_tilt > lac_tilt, "varnish half fills it: {var_tilt}");
    // The grain's colour shows through: warm, and within a fifth of the bare wood's value.
    assert!(lac_col[0] > lac_col[2] * 1.5);
    assert!((luma(lac_col) / luma(bare_col) - 1.0).abs() < 0.2, "{lac_col:?} vs {bare_col:?}");
    // Wear breaks through to the rough wood on edges: the relief comes back there.
    let (worn_edge_tilt, _) = patch_stats(&oak(Some(CoatingKind::Lacquer), 0.9), 1.0);
    assert!(worn_edge_tilt > 3.0 * lac_tilt, "worn edges show the grain again: {worn_edge_tilt}");

    // A sharp, clear highlight from the studio: viewed where the coat mirrors the rim softbox,
    // lacquered oak is far brighter than bare oak; a little off it, about the same.
    let ibl = StudioIbl::global();
    let up = [0.0_f32, 1.0, 0.0];
    let rim = [-0.42_f32, 0.54, -0.73];
    let l = (rim[0] * rim[0] + rim[1] * rim[1] + rim[2] * rim[2]).sqrt();
    let mirror_v = [-rim[0] / l, rim[1] / l, -rim[2] / l];
    let shade = |m: &MaterialSpec, v: [f32; 3]| -> f32 {
        let s = compose_material_texel(m, 0.1, 0.1, [0.1, 0.3, 0.1], false, 2.0, None, open_masks(0.0));
        luma(shade_pbr_linear_with_clearcoat(
            s.base_color,
            s.roughness,
            s.metalness,
            1.0,
            up,
            up,
            v,
            [1.0, 1.0, 1.0],
            m.clearcoat_factor(),
            m.clearcoat_roughness(),
            ibl,
        ))
    };
    let lac = oak(Some(CoatingKind::Lacquer), 0.0);
    let bare = oak(None, 0.0);
    let on_lac = shade(&lac, mirror_v);
    let on_bare = shade(&bare, mirror_v);
    assert!(on_lac > 1.6 * on_bare, "lacquer highlight {on_lac} vs bare {on_bare}");
    // 30 degrees round from the softbox the coat mirrors the dim room: no pale veil.
    let a = 30.0_f32.to_radians();
    let off_v = [
        mirror_v[0] * a.cos() + mirror_v[2] * a.sin(),
        mirror_v[1],
        -mirror_v[0] * a.sin() + mirror_v[2] * a.cos(),
    ];
    let off_lac = shade(&lac, off_v);
    let off_bare = shade(&bare, off_v);
    assert!(off_lac < 1.35 * off_bare, "no veil off the highlight: {off_lac} vs {off_bare}");
}

#[test]
fn a_clear_liquid_shows_the_background_and_a_cloudy_one_does_not() {
    let ibl = StudioIbl::global();
    let amber = [0.55_f32, 0.30, 0.06];
    let props = |clarity: f32| OpticalMaterialProps {
        is_transparent: true,
        is_frosted: false,
        is_liquid: true,
        is_cutout: false,
        ior: 1.47,
        clarity,
        thickness_m: 0.05,
        fallback_alpha: 0.5,
        transmission_factor: clarity,
        attenuation_distance: 0.08,
        attenuation_color: amber,
        clearcoat_factor: 0.0,
        clearcoat_roughness: 0.0,
    };
    let n = [0.0_f32, 0.0, 1.0];
    let v = [0.0_f32, 0.0, 1.0];
    let through = |clarity: f32, bg: [f32; 3]| {
        shade_transparent_linear(amber, 0.06, props(clarity), n, v, bg, [1.0, 1.0, 1.0], false, ibl)
    };
    // What is behind shows through a clear liquid: a white and a black background differ a lot,
    // and the difference is tinted (red passes more than blue).
    let white = through(0.85, [1.0, 1.0, 1.0]);
    let black = through(0.85, [0.0, 0.0, 0.0]);
    let diff = [white[0] - black[0], white[1] - black[1], white[2] - black[2]];
    assert!(luma(diff) > 0.25, "clear liquid shows the background: {diff:?}");
    assert!(diff[0] > diff[2] * 2.0, "tinted by depth: {diff:?}");
    // Its own milky body is small; a cloudy liquid keeps it.
    assert!(luma(black) < 0.05, "clear liquid is not milky: {black:?}");
    let cloudy_black = through(0.2, [0.0, 0.0, 0.0]);
    assert!(luma(cloudy_black) > 2.0 * luma(black), "cloudy keeps its body: {cloudy_black:?}");
}

fn point_triangle_distance(p: crate::math::Vec3, t: &[crate::math::Vec3; 3]) -> f64 {
    // Closest point on triangle (Ericson, Real-Time Collision Detection 5.1.5).
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length();
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.sub(a.add(ab.scale(v))).length();
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.sub(a.add(ac.scale(w))).length();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.sub(b.add(c.sub(b).scale(w))).length();
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    p.sub(a.add(ab.scale(v)).add(ac.scale(w))).length()
}

fn font_vessel() -> crate::scene::Part {
    use crate::math::{Anchor, Color, Vec3};
    use crate::scene::{Part, PartKind};
    let glass = Color::parse("#dde8e4").unwrap();
    Part::new_lathe_ex(
        vec![
            (0.034, 0.000),
            (0.046, 0.006),
            (0.057, 0.017),
            (0.063, 0.033),
            (0.064, 0.052),
            (0.058, 0.074),
            (0.045, 0.090),
            (0.031, 0.101),
            (0.025, 0.107),
            (0.023, 0.115),
        ],
        Some(28),
        false,
        None,
        Some(0.004),
        vec![glass],
        None,
        Some("font".into()),
        PartKind::Lathe,
    )
    .unwrap()
    .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.02, 0.05, -0.01))
}

#[test]
fn fill_is_closed_follows_the_inner_wall_and_reaches_the_level() {
    use crate::fill::{fill_vessel, FillLevel, FillSpec, FILL_GAP_M};
    use crate::math::Color;
    use std::collections::BTreeMap;

    let font = font_vessel();
    let font_mesh = font.build_mesh("font".into(), "font".into());
    let oil_col = Color::parse("#c88a2c").unwrap();
    let liquid = MaterialSpec::new_ex(BaseMaterial::Liquid, Some(oil_col.clone()), None, None, 0.0, 0.0, 1.0, 0, Some(0.85), None)
        .unwrap();
    let spec = |meniscus: bool| FillSpec {
        level: FillLevel::Fraction(0.66),
        material: Some(liquid.clone()),
        color: oil_col.clone(),
        meniscus,
        gap: FILL_GAP_M,
        name: Some("oil".into()),
    };
    let (oil, rep) = fill_vessel(&font, &spec(false)).unwrap();
    // The inside: floor on the 4 mm bottom, top at the opening, level two thirds up.
    assert!((rep.floor_y - (0.05 + 0.004)).abs() < 1e-6, "{rep:?}");
    assert!((rep.top_y - (0.05 + 0.115)).abs() < 1e-6, "{rep:?}");
    let want = rep.floor_y + 0.66 * (rep.top_y - rep.floor_y);
    assert!((rep.level_y - want).abs() < 1e-9);
    let mesh = oil.build_mesh("oil".into(), "oil".into());
    assert_eq!(mesh.materials.len(), 1);
    // Closed: every edge is used exactly twice, once each way.
    let q = |v: crate::math::Vec3| ((v.x * 1e7).round() as i64, (v.y * 1e7).round() as i64, (v.z * 1e7).round() as i64);
    let mut edges: BTreeMap<((i64, i64, i64), (i64, i64, i64)), i32> = BTreeMap::new();
    let mut top = f64::NEG_INFINITY;
    let mut bottom = f64::INFINITY;
    for t in &mesh.triangles {
        for k in 0..3 {
            let (a, b) = (q(t.v[k]), q(t.v[(k + 1) % 3]));
            *edges.entry((a, b)).or_default() += 1;
            top = top.max(t.v[k].y);
            bottom = bottom.min(t.v[k].y);
        }
    }
    for (&(a, b), &n) in &edges {
        assert_eq!(n, 1, "edge used {n} times one way");
        assert_eq!(edges.get(&(b, a)).copied(), Some(1), "open edge");
    }
    // Level as asked (flat top), resting a gap above the floor.
    assert!((top - want).abs() < 1e-6, "top {top} want {want}");
    assert!((bottom - rep.floor_y - FILL_GAP_M).abs() < 1e-6, "bottom {bottom}");
    // Follows the inner wall: every side vertex is within 1 mm of the vessel, and never touches it.
    let mut worst = 0.0_f64;
    let mut closest = f64::INFINITY;
    for t in &mesh.triangles {
        for p in t.v {
            if (p.y - top).abs() < 1e-7 || (p.y - bottom).abs() < 1e-7 {
                continue;
            }
            let d = font_mesh
                .triangles
                .iter()
                .map(|ft| point_triangle_distance(p, &ft.v))
                .fold(f64::INFINITY, f64::min);
            worst = worst.max(d);
            closest = closest.min(d);
        }
    }
    assert!(worst < 0.001, "fill strays {worst} m from the inner wall");
    assert!(closest > 0.5 * FILL_GAP_M, "fill fights the wall: {closest} m");
    // A meniscus climbs the wall above the level; the middle stays at the level.
    let (men, rep2) = fill_vessel(&font, &spec(true)).unwrap();
    let mm = men.build_mesh("oil".into(), "oil".into());
    let men_top = mm.triangles.iter().flat_map(|t| t.v).map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let axis = crate::math::Vec3::new(0.02, 0.0, -0.01);
    let middle = mm
        .triangles
        .iter()
        .flat_map(|t| t.v)
        .filter(|p| p.y > rep2.level_y - 0.01)
        .min_by(|a, b| {
            let da = (a.x - axis.x).hypot(a.z - axis.z);
            let db = (b.x - axis.x).hypot(b.z - axis.z);
            da.total_cmp(&db)
        })
        .unwrap();
    let men_closest = mm
        .triangles
        .iter()
        .flat_map(|t| t.v)
        .map(|p| font_mesh.triangles.iter().map(|ft| point_triangle_distance(p, &ft.v)).fold(f64::INFINITY, f64::min))
        .fold(f64::INFINITY, f64::min);
    assert!(men_closest > 0.5 * FILL_GAP_M, "the meniscus touches the wall: {men_closest} m");
    assert!(men_top > rep2.level_y + 0.0004, "meniscus rises: {men_top} vs {}", rep2.level_y);
    assert!((middle.y - rep2.level_y).abs() < 1e-6, "middle at the level: {}", middle.y);
    // Height in metres, errors.
    let (_, rep3) = fill_vessel(&font, &FillSpec { level: FillLevel::Height(0.05), ..spec(false) }).unwrap();
    assert!((rep3.level_y - rep3.floor_y - 0.05).abs() < 1e-9);
    assert!(fill_vessel(&font, &FillSpec { level: FillLevel::Height(0.5), ..spec(false) }).is_err());
    assert!(fill_vessel(&font, &FillSpec { level: FillLevel::Fraction(1.5), ..spec(false) }).is_err());
    let solid = crate::scene::Part::new_box(0.1, 0.1, 0.1, oil_col.clone(), None, Some("solid".into())).unwrap();
    let err = fill_vessel(&solid, &spec(false)).unwrap_err();
    assert!(err.contains("no inside"), "{err}");
}

fn build_view(asset: &crate::scene::Asset, style: crate::style::StyleKind) -> crate::BuildArtifacts {
    crate::build_asset_with_options(
        asset,
        None,
        crate::render::RenderMode::View,
        None,
        crate::BuildOptions { style_override: Some(style), quality: crate::style::BakeQuality::Draft, build_seed: 0 },
    )
    .unwrap()
}

#[test]
fn a_glowing_flame_reads_lit_under_a_roof_in_realistic_and_painted() {
    use crate::glow::GlowSpec;
    use crate::gltf::parse_glb;
    use crate::math::{Anchor, Color, Vec3};
    use crate::model_reference::decode_png_rgb;
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;

    let stone = MaterialSpec::new(BaseMaterial::Limestone, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let block = |w: f64, h: f64, d: f64, name: &str, at: Vec3| {
        Part::new_box(w, h, d, stone.preview_color(), None, Some(name.into()))
            .unwrap()
            .apply_material(stone.clone())
            .place(Anchor::parse("bottom").unwrap(), at)
    };
    let base = block(0.5, 0.05, 0.5, "base", Vec3::ZERO);
    // A roof over the flame puts it in the key light's shadow (the light is 46 degrees up) while
    // the front-left camera (30 degrees up) still sees it under the eaves.
    let roof = block(0.40, 0.04, 0.40, "roof", Vec3::new(0.0, 0.32, 0.0));
    let post = block(0.05, 0.27, 0.05, "post", Vec3::new(-0.2, 0.05, -0.2));
    let wax = MaterialSpec::new(BaseMaterial::GlazedCeramic, Some(Color::parse("#e0a050").unwrap()), None, None, 0.0, 0.0, 1.0, 0)
        .unwrap();
    let flame_plain = Part::new_box(0.06, 0.12, 0.06, wax.preview_color(), None, Some("flame".into()))
        .unwrap()
        .apply_material(wax)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.08, 0.0));
    let flame_glow = flame_plain.with_glow(GlowSpec::new(Color::parse("#ffb347").unwrap(), 3.0).unwrap());
    let asset = |flame: &Part, style: StyleKind| {
        Asset::new(
            "lamp_glow".into(),
            vec![
                SceneNode::Part(base.clone()),
                SceneNode::Part(post.clone()),
                SceneNode::Part(roof.clone()),
                SceneNode::Part(flame.clone()),
            ],
            None,
            None,
        )
        .unwrap()
        .with_style(style)
    };
    for style in [StyleKind::Realistic, StyleKind::Painted] {
        let a_plain = build_view(&asset(&flame_plain, style), style);
        let a_glow = build_view(&asset(&flame_glow, style), style);
        // Emissive in the glTF.
        let (json, _) = parse_glb(a_glow.glb.as_ref().unwrap()).unwrap();
        let mats = json["materials"].as_array().unwrap();
        assert!(
            mats.iter().any(|m| m.get("emissiveFactor").is_some()),
            "{style:?}: glow exports emissiveFactor"
        );
        let p = decode_png_rgb(a_plain.png.as_ref().unwrap()).unwrap();
        let g = decode_png_rgb(a_glow.png.as_ref().unwrap()).unwrap();
        let lum = |c: &[u8]| 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
        let mut strong = 0_usize;
        let mut faint = 0_usize;
        let mut brightest = 0.0_f32;
        for (pp, gg) in p.rgb.chunks_exact(3).zip(g.rgb.chunks_exact(3)) {
            let d = lum(gg) - lum(pp);
            if d > 60.0 {
                strong += 1;
                brightest = brightest.max(lum(gg));
            } else if d > 4.0 {
                faint += 1;
            }
        }
        // The flame in the roof's shadow still reads lit (bright, not shadowed) ...
        assert!(strong > 200, "{style:?}: glowing flame pixels {strong}");
        assert!(brightest > 215.0, "{style:?}: flame brightest {brightest}");
        // ... and blooms onto its surroundings.
        assert!(faint > strong / 4, "{style:?}: bloom halo {faint} around {strong}");
    }
}

/// Isolated outlier pixels: a pixel far (> 40 levels of luma) from every one of its eight
/// neighbours while those neighbours agree among themselves (spread < 24). Edges and thin
/// highlight lines have disagreeing neighbours, so only speckles count.
fn speckles(img: &crate::render::RenderedImage) -> usize {
    let (w, h) = (img.width as usize, img.height as usize);
    let lum = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        0.2126 * img.rgb[i] as f32 + 0.7152 * img.rgb[i + 1] as f32 + 0.0722 * img.rgb[i + 2] as f32
    };
    let mut n = 0;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = lum(x, y);
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let v = lum((x as i64 + dx) as usize, (y as i64 + dy) as usize);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if hi - lo < 24.0 && (c > hi + 40.0 || c < lo - 40.0) {
                n += 1;
            }
        }
    }
    n
}

/// The stored form of a reference picture: a 48 x 48 grid of mean sRGB colours over the middle
/// half of the picture (where the vessel stands), cells of about 11 pixels, so a row of small
/// beads or speckles moves cells by more than the tolerance while the file stays small.
fn reference_grid(img: &crate::render::RenderedImage) -> Vec<[f32; 3]> {
    const G: usize = 48;
    let (w, h) = (img.width as usize, img.height as usize);
    let (x0, y0, cw, ch) = (w / 4, h / 4, w / 2, h / 2);
    let mut out = vec![[0.0_f32; 3]; G * G];
    let mut cnt = vec![0_u32; G * G];
    for y in y0..y0 + ch {
        for x in x0..x0 + cw {
            let k = ((y - y0) * G / ch) * G + (x - x0) * G / cw;
            let i = (y * w + x) * 3;
            for c in 0..3 {
                out[k][c] += img.rgb[i + c] as f32;
            }
            cnt[k] += 1;
        }
    }
    for (o, n) in out.iter_mut().zip(cnt) {
        for c in o.iter_mut() {
            *c /= n.max(1) as f32;
        }
    }
    out
}

const LIQUID_GLASS_REFERENCE: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/slice11b_liquid_in_glass.txt");

#[test]
fn liquid_in_glass_has_no_speckles_from_four_views_and_matches_its_reference() {
    use crate::fill::{fill_vessel, FillLevel, FillSpec, FILL_GAP_M};
    use crate::math::{Anchor, Color, Vec3};
    use crate::model_reference::decode_png_rgb;
    use crate::render::{RenderMode, TileKind};
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;

    let glass = MaterialSpec::new_ex(BaseMaterial::Glass, Some(Color::parse("#e8f2ee").unwrap()), None, None, 0.0, 0.0, 1.0, 0, None, None)
        .unwrap();
    let font = font_vessel().apply_material(glass).place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let oil_col = Color::parse("#c88a2c").unwrap();
    let liquid = MaterialSpec::new_ex(BaseMaterial::Liquid, Some(oil_col.clone()), None, None, 0.0, 0.0, 1.0, 0, Some(0.85), None)
        .unwrap();
    let (oil, _) = fill_vessel(
        &font,
        &FillSpec {
            level: FillLevel::Fraction(0.66),
            material: Some(liquid),
            color: oil_col,
            meniscus: true,
            gap: FILL_GAP_M,
            name: Some("oil".into()),
        },
    )
    .unwrap();
    let wood = MaterialSpec::new(BaseMaterial::Oak, None, None, None, 0.0, 0.0, 1.0, 0).unwrap();
    let stand = Part::new_box(0.2, 0.02, 0.2, wood.preview_color(), None, Some("stand".into()))
        .unwrap()
        .apply_material(wood)
        .place(Anchor::parse("top").unwrap(), Vec3::ZERO);
    let asset = Asset::new(
        "oil_font".into(),
        vec![SceneNode::Part(stand), SceneNode::Part(font), SceneNode::Part(oil)],
        None,
        None,
    )
    .unwrap()
    .with_style(StyleKind::Realistic);

    let mut grids = Vec::new();
    for kind in [TileKind::FrontLeft, TileKind::Front, TileKind::Left, TileKind::BackRight] {
        let art = crate::build_asset_with_options(
            &asset,
            None,
            RenderMode::Tile(kind),
            None,
            crate::BuildOptions {
                style_override: Some(StyleKind::Realistic),
                quality: crate::style::BakeQuality::Draft,
                build_seed: 0,
            },
        )
        .unwrap();
        let img = decode_png_rgb(art.png.as_ref().unwrap()).unwrap();
        let n = speckles(&img);
        assert!(n <= 3, "{kind:?}: {n} speckled pixels in the liquid-in-glass picture");
        grids.push(reference_grid(&img));
    }
    let text: String = grids
        .iter()
        .flatten()
        .map(|c| format!("{:.1} {:.1} {:.1}\n", c[0], c[1], c[2]))
        .collect();
    // After an intended change of look, empty or delete the file (or set MW_BLESS=1), run the
    // test once to write it, look at the pictures, and run again.
    let missing = std::fs::read_to_string(LIQUID_GLASS_REFERENCE).map_or(true, |s| s.trim().is_empty());
    if std::env::var_os("MW_BLESS").is_some() || missing {
        std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata")).unwrap();
        std::fs::write(LIQUID_GLASS_REFERENCE, &text).unwrap();
        panic!("wrote the reference picture {LIQUID_GLASS_REFERENCE}; look at it and run again");
    }
    let stored = std::fs::read_to_string(LIQUID_GLASS_REFERENCE).unwrap();
    let want: Vec<f32> = stored.split_whitespace().map(|v| v.parse().unwrap()).collect();
    let got: Vec<f32> = grids.iter().flatten().flat_map(|c| c.iter().copied()).collect();
    assert_eq!(want.len(), got.len());
    let mean = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).sum::<f32>() / want.len() as f32;
    let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
    // Tolerance: small shading changes pass; beads or speckles along the liquid's edge, a lost
    // liquid, a black shell or a moved part do not.
    assert!(mean < 2.0 && worst < 12.0, "picture drifted from its reference: mean {mean:.2}, worst cell {worst:.1}");
}

// ---------------------------------------------------------------------------
// Round 2: toon shadows, curved roofs, toon curves and bands, contact lines, atlas seams
// ---------------------------------------------------------------------------

fn toon_part(p: crate::scene::Part) -> crate::scene::Part {
    p.place(crate::math::Anchor::parse("bottom").unwrap(), crate::math::Vec3::ZERO)
}

/// Crossings of 0.5 along a row of samples (positions, values).
fn half_crossings(xs: &[f64], vs: &[f32]) -> Vec<f64> {
    let mut out = Vec::new();
    for i in 1..xs.len() {
        let (a, b) = (vs[i - 1] - 0.5, vs[i] - 0.5);
        if (a < 0.0) != (b < 0.0) {
            let t = a / (a - b);
            out.push(xs[i - 1] + (xs[i] - xs[i - 1]) * t as f64);
        }
    }
    out
}

/// Largest distance of points from their least-squares line x = a + b z.
fn line_residual(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len() as f64;
    let (sz, sx) = pts.iter().fold((0.0, 0.0), |(a, b), &(z, x)| (a + z, b + x));
    let (mz, mx) = (sz / n, sx / n);
    let szz: f64 = pts.iter().map(|&(z, _)| (z - mz).powi(2)).sum();
    let szx: f64 = pts.iter().map(|&(z, x)| (z - mz) * (x - mx)).sum();
    let b = if szz > 1e-18 { szx / szz } else { 0.0 };
    pts.iter().map(|&(z, x)| (x - (mx + b * (z - mz))).abs()).fold(0.0, f64::max)
}

#[test]
fn toon_shadow_edges_are_clean_and_straight() {
    use crate::cel::{toon_shadow_map, toon_shadow_visibility};
    use crate::math::{Color, Vec3};
    use crate::render::SceneFrame;
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;

    let grey = Color::parse("#a0a0a0").unwrap();
    let ground = toon_part(Part::new_box(2.4, 0.05, 2.4, grey.clone(), None, Some("ground".into())).unwrap());
    // A square roof turned 17 degrees, so its shadow's edges cross the shadow map's texels slantwise.
    let roof = Part::new_box(0.8, 0.03, 0.8, grey.clone(), None, Some("roof".into()))
        .unwrap()
        .place(crate::math::Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.7, 0.0))
        .rotate_around(Vec3::new(0.0, 1.0, 0.0), 17.0, Vec3::ZERO);
    let asset = Asset::new("shade".into(), vec![SceneNode::Part(ground), SceneNode::Part(roof)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
    let sm = toon_shadow_map(&scene, frame, &[0.0]);
    let texel = sm.texel_m();
    let old_map = crate::pbr::ShadowMap::build(&scene, frame, &[0.0]);
    let old_texel = old_map.texel_m();
    let up = [0.0_f32, 1.0, 0.0];
    let y = 0.05;
    // Find the shadow on the ground.
    let (mut zlo, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in 0..120 {
        for k in 0..120 {
            let (x, z) = (-1.15 + 2.3 * i as f64 / 119.0, -1.15 + 2.3 * k as f64 / 119.0);
            if toon_shadow_visibility(&sm, Vec3::new(x, y, z), up) < 0.5 {
                zlo = zlo.min(z);
                zhi = zhi.max(z);
            }
        }
    }
    assert!(zhi - zlo > 0.4, "the roof casts a shadow on the ground: {zlo}..{zhi}");
    // Rows across the shadow's middle: two crossings each (one clean edge in, one out), the edges
    // straight to within a fraction of a texel, and the step from light to shadow narrow.
    let (mut left_new, mut left_old) = (Vec::new(), Vec::new());
    let mut widest = 0.0_f64;
    for r in 0..40 {
        let z = zlo + (zhi - zlo) * (0.3 + 0.4 * r as f64 / 39.0);
        let xs: Vec<f64> = (0..=4600).map(|i| -1.15 + 2.3 * i as f64 / 4600.0).collect();
        let vs: Vec<f32> = xs.iter().map(|&x| toon_shadow_visibility(&sm, Vec3::new(x, y, z), up)).collect();
        let cr = half_crossings(&xs, &vs);
        assert_eq!(cr.len(), 2, "row z={z:.3}: one edge in and one out, got {cr:?}");
        left_new.push((z, cr[0]));
        // Width of the step: from 0.9 down to 0.1 around the first crossing.
        let i0 = xs.iter().position(|&x| x >= cr[0]).unwrap();
        let lo = (0..i0).rev().find(|&i| vs[i] >= 0.9).map_or(xs[0], |i| xs[i]);
        let hi = (i0..xs.len()).find(|&i| vs[i] <= 0.1).map_or(xs[xs.len() - 1], |i| xs[i]);
        widest = widest.max(hi - lo);
        let old: Vec<f32> = xs.iter().map(|&x| old_map.sample_pcf(Vec3::new(x, y, z), up)).collect();
        if let Some(&c) = half_crossings(&xs, &old).first() {
            left_old.push((z, c));
        }
    }
    let res_new = line_residual(&left_new);
    let res_old = line_residual(&left_old);
    assert!(res_new < 0.35 * texel, "toon shadow edge wanders {res_new:.5} m (texel {texel:.5} m)");
    assert!(res_new < 0.5 * res_old, "no straighter than the old stepped edge: {res_new:.5} vs {res_old:.5} (old texel {old_texel:.5})");
    assert!(widest < 2.5 * texel, "shadow edge is soft: {widest:.5} m (texel {texel:.5} m)");
}

#[test]
fn curved_roof_is_closed_with_upturned_corners_a_seat_and_clear_errors() {
    use crate::curved_roof::{curved_roof, CurvedRoofSpec};
    use crate::math::{Color, Vec3};
    use std::collections::BTreeMap;

    let spec = |sides: usize, depth: Option<f64>| CurvedRoofSpec {
        width: 0.6,
        depth,
        height: 0.3,
        sides,
        upturn: None,
        curve: 0.4,
        flare: 0.1,
        thickness: None,
        top: None,
        segments: None,
        rings: None,
        material: None,
        color: Color::parse("#3c5a78").unwrap(),
        name: None,
    };
    for (sides, depth) in [(4, None), (4, Some(0.9)), (6, None), (8, None), (3, None)] {
        let part = curved_roof(&spec(sides, depth)).unwrap();
        let mesh = part.build_mesh("roof".into(), "roof".into());
        // Closed: every directed edge is matched by its opposite.
        let q = |v: Vec3| ((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64);
        let mut edges: BTreeMap<((i64, i64, i64), (i64, i64, i64)), i32> = BTreeMap::new();
        for t in &mesh.triangles {
            for k in 0..3 {
                *edges.entry((q(t.v[k]), q(t.v[(k + 1) % 3]))).or_default() += 1;
            }
        }
        for (&(a, b), &n) in &edges {
            assert_eq!(n, 1, "sides={sides}: edge used {n} times one way");
            assert_eq!(edges.get(&(b, a)).copied(), Some(1), "sides={sides}: open edge");
        }
        let pts: Vec<Vec3> = mesh.triangles.iter().flat_map(|t| t.v).collect();
        let top = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        let bottom = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!((top - bottom - 0.3).abs() < 1e-6, "sides={sides}: height {}", top - bottom);
        // Upturned corners: the eave points furthest out (the tips) stand higher than the eave
        // points nearest the middle of a side.
        let r = |p: &Vec3| p.x.hypot(p.z);
        let rmax = pts.iter().map(r).fold(0.0, f64::max);
        let tip_y = pts.iter().filter(|p| r(p) > rmax - 1e-6).map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        let eave: Vec<&Vec3> = pts.iter().filter(|p| p.y < bottom + 0.05 * 0.3 + 0.02).collect();
        let mid_r = eave.iter().map(|p| r(p)).fold(f64::INFINITY, f64::min);
        let mid_y = eave.iter().filter(|p| (r(p) - mid_r).abs() < 1e-6).map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(tip_y > mid_y + 0.05, "sides={sides}: tips at {tip_y:.3} should rise above the eave middle at {mid_y:.3}");
        // A flat seat at the top for a finial.
        let seat = pts.iter().filter(|p| (p.y - top).abs() < 1e-9).count();
        assert!(seat >= 3, "sides={sides}: a flat seat at the top");
    }
    // A rectangle has a ridge: the top is longer along the longer side.
    let rect = curved_roof(&spec(4, Some(0.9))).unwrap().build_mesh("r".into(), "r".into());
    let top = rect.triangles.iter().flat_map(|t| t.v).map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let ridge: Vec<Vec3> = rect.triangles.iter().flat_map(|t| t.v).filter(|p| p.y > top - 0.01).collect();
    let span_z = ridge.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max) - ridge.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    let span_x = ridge.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max) - ridge.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    assert!(span_z > 0.2 && span_z > 2.0 * span_x, "ridge along the deeper side: z {span_z:.3}, x {span_x:.3}");
    // Errors name what is wrong.
    let bad = |f: &dyn Fn(&mut CurvedRoofSpec)| {
        let mut s = spec(4, None);
        f(&mut s);
        curved_roof(&s).unwrap_err()
    };
    assert!(bad(&|s| s.width = 0.0).contains("width"));
    assert!(bad(&|s| s.sides = 2).contains("sides"));
    assert!(bad(&|s| s.curve = 1.5).contains("curve"));
    assert!(bad(&|s| s.upturn = Some(0.5)).contains("upturn"));
    assert!(bad(&|s| { s.sides = 6; s.depth = Some(0.9) }).contains("depth"));
}

#[test]
fn toon_curves_get_more_sides_unless_the_script_sets_them() {
    use crate::math::Color;
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;

    let c = Color::parse("#8a6a4a").unwrap();
    let make = |sides: Option<usize>| {
        let drum = toon_part(Part::new_cylinder_ex(0.25, 0.5, sides, vec![c.clone()], None, Some("drum".into())).unwrap());
        Asset::new("drum".into(), vec![SceneNode::Part(drum)], None, None).unwrap()
    };
    let tris = |a: &Asset, style: StyleKind| {
        let (scene, _) = a.build_scene_mesh_for_style(style).unwrap();
        scene.total_triangles()
    };
    let auto = make(None);
    let flat = tris(&auto, StyleKind::Flat);
    let toon = tris(&auto, StyleKind::Toon);
    assert!(toon > flat, "a toon drum without sides= gets more sides: {toon} vs {flat}");
    let set = make(Some(8));
    assert_eq!(tris(&set, StyleKind::Toon), tris(&set, StyleKind::Flat), "sides=8 is kept in toon");
}

#[test]
fn toon_deposits_come_out_as_flat_bands_not_smudges() {
    use crate::deposits::{apply_toon_deposits_to_scene, DepositSpec, DepositTarget};
    use crate::material::CoatingKind;
    use crate::math::{Anchor, Color, Vec3};
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::StyleKind;

    let door_c = Color::parse("#303030").unwrap();
    let door = Part::new_box(0.2, 0.22, 0.06, door_c, None, Some("stove_door".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.2, 0.05));
    let soot = DepositSpec::new(DepositTarget::from_part(&door), CoatingKind::Soot, 0.28, 1.0, 0.35).unwrap();
    let wall_mat = MaterialSpec::new(BaseMaterial::Plaster, Some(Color::parse("#ece6da").unwrap()), None, None, 0.0, 0.0, 1.0, 0)
        .unwrap()
        .with_deposits(vec![soot]);
    let wall = Part::new_box(1.1, 0.7, 0.06, wall_mat.preview_color(), None, Some("soot_wall".into()))
        .unwrap()
        .apply_material(wall_mat)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.0, 0.0));
    let asset = Asset::new("soot".into(), vec![SceneNode::Part(wall), SceneNode::Part(door)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (mut scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    apply_toon_deposits_to_scene(&mut scene);
    let wall_pm = scene.meshes.iter().find(|m| m.name == "soot_wall").unwrap();
    let mut colours: Vec<[i32; 3]> = Vec::new();
    let mut tinted = 0;
    for t in &wall_pm.triangles {
        let Some(vc) = t.vertex_colors else { continue };
        let key = |c: [f32; 3]| [(c[0] * 1000.0).round() as i32, (c[1] * 1000.0).round() as i32, (c[2] * 1000.0).round() as i32];
        assert!(key(vc[0]) == key(vc[1]) && key(vc[1]) == key(vc[2]), "a triangle blends between bands: {vc:?}");
        if !colours.contains(&key(vc[0])) {
            colours.push(key(vc[0]));
        }
        tinted += 1;
    }
    assert!(tinted > 0, "the soot reaches the wall");
    assert!(colours.len() >= 2 && colours.len() <= 3, "two or three flat bands of soot and wall: {colours:?}");
}

fn pillar_on_step() -> (crate::scene::Part, crate::scene::Part) {
    use crate::math::{Anchor, Color, Vec3};
    use crate::scene::Part;
    let c = Color::parse("#a09a8c").unwrap();
    let step = Part::new_box(0.44, 0.11, 0.44, c.clone(), None, Some("step".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let pillar = Part::new_box(0.27, 0.5, 0.27, c, None, Some("pillar".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.11, 0.0));
    (step, pillar)
}

#[test]
fn touching_toon_parts_get_a_closed_line_round_their_joint_within_budget() {
    use crate::outline::{build_outline_scene, build_outline_scene_opts, is_closed_outline_hull, total_outline_triangles};
    use crate::scene::{Asset, SceneNode};
    use crate::style::StyleKind;
    use crate::toon::ToonConfig;

    let (step, pillar) = pillar_on_step();
    let asset = Asset::new("joint".into(), vec![SceneNode::Part(step.clone()), SceneNode::Part(pillar.clone())], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let cfg = ToonConfig::default().resolved_for_scene(&scene);
    let with = build_outline_scene(&scene, &cfg);
    let without = build_outline_scene_opts(&scene, &cfg, false);
    let extra = total_outline_triangles(&with) - total_outline_triangles(&without);
    // One closed loop round the pillar's foot: four sides of a three-sided tube.
    assert_eq!(extra, 4 * 2 * crate::contact_lines::CONTACT_TUBE_SIDES, "one square loop");
    for h in &with {
        assert!(is_closed_outline_hull(h), "outline of '{}' stays closed with its contact line", h.part_name);
    }
    // The loop runs round the pillar's foot at the step's top.
    let step_out = with.iter().find(|m| m.part_name == "step").unwrap();
    let hull = without.iter().find(|m| m.part_name == "step").unwrap();
    let tube = &step_out.triangles[hull.triangles.len()..];
    let ys: Vec<f64> = tube.iter().flat_map(|t| t.v).map(|p| p.y).collect();
    let (ylo, yhi) = (ys.iter().cloned().fold(f64::INFINITY, f64::min), ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
    assert!(ylo < 0.11 && yhi > 0.11 && yhi - ylo < 0.1, "at the joint: {ylo:.3}..{yhi:.3}");
    // Parts apart get none.
    let lifted = pillar.place(crate::math::Anchor::parse("bottom").unwrap(), crate::math::Vec3::new(0.0, 0.2, 0.0));
    let apart = Asset::new("apart".into(), vec![SceneNode::Part(step.clone()), SceneNode::Part(lifted)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (sc2, _) = apart.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    assert_eq!(total_outline_triangles(&build_outline_scene(&sc2, &cfg)), total_outline_triangles(&build_outline_scene_opts(&sc2, &cfg, false)));

    // A budget that holds the hulls but not the line: the line is left out, said so, and the
    // asset stays within budget.
    let hull_total = scene.total_triangles() + total_outline_triangles(&without);
    let mut tight = asset.clone();
    tight.budget = Some(hull_total + extra / 2);
    let art = build_view(&tight, StyleKind::Toon);
    assert!(art.check.ok, "{:?}", art.check.errors);
    assert_eq!(art.check.triangles, hull_total);
    assert_eq!(art.check.toon.as_ref().unwrap().contact_lines_left_out, Some(extra));
    let mut roomy = asset.clone();
    roomy.budget = Some(hull_total + extra);
    let art = build_view(&roomy, StyleKind::Toon);
    assert_eq!(art.check.triangles, hull_total + extra);
    assert_eq!(art.check.toon.as_ref().unwrap().contact_lines_left_out, None);
}

#[test]
fn a_sliver_thinner_than_a_texel_takes_texels() {
    use crate::atlas::{AtlasLayout, PackedChart};
    use crate::atlas_slivers::cover_sliver_triangles;
    use crate::bake::AtlasTexel;

    let s = 64usize;
    let sf = s as f64;
    // One chart 20 x 2 texels at (10, 10) holding one triangle 0.7 texel thick between rows of
    // texel centres (y 10.6 .. 11.3): no centre lies inside it.
    let uv = [[10.2 / sf, 10.6 / sf], [29.8 / sf, 10.6 / sf], [20.0 / sf, 11.3 / sf]];
    let layout = AtlasLayout {
        atlas_size: s as u32,
        gutter_px: 2,
        texel_density_ppm: 100.0,
        packing_efficiency: 0.1,
        copy_groups: Vec::new(),
        charts: vec![PackedChart {
            chart_id: 0,
            rep_mesh_idx: 0,
            px_x: 10,
            px_y: 10,
            px_w: 20,
            px_h: 2,
            rotated: false,
            u_min: 0.0,
            v_min: 0.0,
            u_max: 0.2,
            v_max: 0.007,
            is_buried: false,
        }],
        chart_tris: vec![vec![0]],
        atlas_uvs: vec![vec![uv]],
        tangents: Vec::new(),
        tri_chart_id: vec![vec![0]],
        part_metrics: Vec::new(),
        visible_stretch: Vec::new(),
    };
    for y in 0..s {
        for x in 0..s {
            let c = [x as f64 + 0.5, y as f64 + 0.5];
            let p: Vec<[f64; 2]> = uv.iter().map(|q| [q[0] * sf, q[1] * sf]).collect();
            let (_, d) = crate::atlas_slivers::nearest_bary_2d(c, p[0], p[1], p[2]);
            assert!(d > 0.0, "texel ({x}, {y}) centre lies inside the sliver");
        }
    }
    let empty = AtlasTexel { mesh_idx: 0, tri_idx: 0, chart_id: -1, bary: [0.0; 3], strict_inside: false };
    let mut gbuf = vec![empty; s * s];
    cover_sliver_triangles(&layout, &mut gbuf);
    let taken: Vec<(usize, usize)> = (0..s * s).filter(|&i| gbuf[i].chart_id == 0).map(|i| (i % s, i / s)).collect();
    assert!(taken.len() >= 20, "the sliver takes a run of texels along its length: {}", taken.len());
    assert!(taken.iter().all(|&(x, y)| (10..30).contains(&x) && (10..12).contains(&y)), "only inside its chart: {taken:?}");
    for &(x, y) in &taken {
        let b = gbuf[y * s + x].bary;
        assert!((b.iter().sum::<f32>() - 1.0).abs() < 1e-5 && b.iter().all(|&w| w >= 0.0), "{b:?}");
    }
}

#[test]
fn painted_atlas_seams_are_blended_and_the_check_passes() {
    use crate::atlas_seam_blend::blend_atlas_seams;
    use crate::bake::bake_atlas_masks;
    use crate::math::{Anchor, Vec3};
    use crate::painted::{bake_painted_texture_set, check_atlas_seams};
    use crate::scene::{Asset, Part, SceneNode};
    use crate::style::{BakeQuality, StyleKind};

    let terra = MaterialSpec::new(BaseMaterial::Terracotta, None, None, None, 0.2, 0.1, 1.0, 5).unwrap();
    let cyl = Part::new_cylinder(0.18, 0.45, 16, vec![terra.preview_color()], None, Some("clay_drum".into()))
        .unwrap()
        .apply_material(terra)
        .smooth(40.0)
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let asset = Asset::new("drum".into(), vec![SceneNode::Part(cyl)], None, None).unwrap().with_style(StyleKind::Painted);
    let scene = asset.build_scene_mesh();
    let (pset, _) = bake_painted_texture_set(&scene, BakeQuality::Draft, 0.003, 0).unwrap();
    let s = pset.size as usize;
    let masks = bake_atlas_masks(&scene, pset.size, pset.layout.gutter_px, 0.003, true).unwrap();
    // Break the wrap seam of the side: one half pale, the other dark.
    let side = pset.layout.charts.iter().max_by_key(|c| (c.px_w as usize) * (c.px_h as usize)).unwrap();
    let mut rgb = pset.base_color_rgb.clone();
    for y in side.px_y..side.px_y + side.px_h {
        for x in side.px_x..side.px_x + side.px_w {
            let first = if !side.rotated { x < side.px_x + side.px_w / 2 } else { y < side.px_y + side.px_h / 2 };
            let i = ((y as usize) * s + x as usize) * 3;
            rgb[i..i + 3].copy_from_slice(if first { &[245, 240, 220] } else { &[28, 36, 82] });
        }
    }
    assert_eq!(check_atlas_seams(&scene, &pset.layout, &rgb, pset.size).len(), 1, "the broken seam is seen");
    let before = rgb.clone();
    blend_atlas_seams(&scene, &pset.layout, &mut rgb, &masks.mask_chart_id, s);
    assert!(check_atlas_seams(&scene, &pset.layout, &rgb, pset.size).is_empty(), "blending heals the seam");
    // Only texels near seams change: the middle of each half keeps its colour.
    let mid = |frac: f64| {
        let (x, y) = if !side.rotated {
            (side.px_x + (side.px_w as f64 * frac) as u32, side.px_y + side.px_h / 2)
        } else {
            (side.px_x + side.px_w / 2, side.px_y + (side.px_h as f64 * frac) as u32)
        };
        ((y as usize) * s + x as usize) * 3
    };
    for f in [0.25, 0.75] {
        let i = mid(f);
        assert_eq!(&rgb[i..i + 3], &before[i..i + 3], "texels far from seams are untouched");
    }
    // The real bake is clean with the blend in place.
    assert!(check_atlas_seams(&scene, &pset.layout, &pset.base_color_rgb, pset.size).is_empty());
}

#[test]
fn contact_lines_draw_over_the_joint_but_leave_the_band_counts_alone() {
    use crate::outline::{build_outline_scene, build_outline_scene_opts};
    use crate::pbr::PbrCameraKind;
    use crate::render::SceneFrame;
    use crate::scene::{Asset, SceneNode};
    use crate::style::StyleKind;
    use crate::toon::{render_toon_view_with_outlines, ToonConfig};

    let (step, pillar) = pillar_on_step();
    let asset = Asset::new("joint".into(), vec![SceneNode::Part(step), SceneNode::Part(pillar)], None, None)
        .unwrap()
        .with_style(StyleKind::Toon);
    let (scene, _) = asset.build_scene_mesh_for_style(StyleKind::Toon).unwrap();
    let cfg = ToonConfig::default().resolved_for_scene(&scene);
    let frame = SceneFrame::from_scene(&scene, 30.0, 1.12);
    let render = |outlines: &[crate::outline::OutlineMesh]| {
        render_toon_view_with_outlines(
            &scene,
            outlines,
            &cfg,
            frame,
            PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
            256,
            256,
            2,
            None,
            &[0.0],
            false,
            true,
        )
    };
    let (img_lines, diag_lines) = render(&build_outline_scene(&scene, &cfg));
    let (img_hulls, diag_hulls) = render(&build_outline_scene_opts(&scene, &cfg, false));
    // The line darkens pixels along the joint...
    let ink = [cfg.outline_color.r, cfg.outline_color.g, cfg.outline_color.b];
    let inked = |img: &crate::render::RenderedImage| {
        img.rgb.chunks(3).filter(|p| (0..3).all(|c| (p[c] as i32 - ink[c] as i32).abs() <= 12)).count()
    };
    assert!(inked(&img_lines) > inked(&img_hulls) + 20, "{} vs {}", inked(&img_lines), inked(&img_hulls));
    // ...while the cel bands are still counted on the surfaces under it, so `toon_banding` does
    // not change because of the line.
    assert_eq!(diag_lines.unwrap().band_pixels, diag_hulls.unwrap().band_pixels);
}
