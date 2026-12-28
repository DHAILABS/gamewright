//! Slice 32: parametric bases, named bases, glTF material extensions, masks and layers.

use crate::gltf::parse_glb;
use crate::layers::{apply_material_with_regions, LayerSpec, Mask, MaskCtx, NoiseKind};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Anchor, Color, Vec3};
use crate::principled::{all_named_bases, named_base, named_base_description, BaseParams, NAMED_BASES};
use crate::render::RenderMode;
use crate::scene::{Asset, Part, SceneNode};
use crate::style::{BakeQuality, StyleKind};
use crate::{build_asset_with_options, BuildOptions};

const STYLES: [StyleKind; 5] =
    [StyleKind::Flat, StyleKind::Toon, StyleKind::Painted, StyleKind::Realistic, StyleKind::Neutral];

fn col(hex: &str) -> Color {
    Color::parse(hex).unwrap()
}

fn mat(p: BaseParams) -> MaterialSpec {
    MaterialSpec::new_principled(p, None, None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap()
}

fn old(base: BaseMaterial) -> MaterialSpec {
    MaterialSpec::new_ex(base, None, None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap()
}

fn cube(name: &str, m: MaterialSpec, x: f64) -> Part {
    Part::new_box(0.2, 0.2, 0.2, col("#808080"), None, Some(name.into()))
        .unwrap()
        .apply_material(m)
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(x, 0.0, 0.0))
}

fn build(parts: Vec<Part>, style: StyleKind) -> crate::BuildArtifacts {
    let asset = Asset::new("s32".into(), parts.into_iter().map(SceneNode::Part).collect(), None, None)
        .unwrap()
        .with_style(style);
    build_asset_with_options(
        &asset,
        None,
        RenderMode::None,
        None,
        BuildOptions { style_override: Some(style), quality: BakeQuality::Draft, build_seed: 0 },
    )
    .unwrap()
}

fn glb_json(art: &crate::BuildArtifacts) -> serde_json::Value {
    parse_glb(art.glb.as_ref().expect("glb")).unwrap().0
}

fn ext_used(json: &serde_json::Value) -> Vec<String> {
    json["extensionsUsed"]
        .as_array()
        .map(|a| a.iter().filter_map(|e| e.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

#[test]
fn every_base_parameter_is_range_checked() {
    let ok = BaseParams::new(col("#336699"));
    ok.validate().unwrap();
    type Set = fn(&mut BaseParams, f64);
    let cases: Vec<(&str, Set, f64)> = vec![
        ("roughness", |p, v| p.roughness = v, 1.5),
        ("metal", |p, v| p.metal = v, -0.1),
        ("ior", |p, v| p.ior = v, 0.9),
        ("specular", |p, v| p.specular = v, 2.0),
        ("sheen", |p, v| p.sheen = v, 1.1),
        ("sheen_roughness", |p, v| p.sheen_roughness = v, -1.0),
        ("anisotropy", |p, v| p.anisotropy = v, 1.2),
        ("anisotropy_angle", |p, v| p.anisotropy_angle = v, 400.0),
        ("coat", |p, v| p.coat = v, 1.01),
        ("coat_roughness", |p, v| p.coat_roughness = v, 7.0),
        ("transmission", |p, v| p.transmission = v, -0.5),
        ("thickness", |p, v| p.thickness = v, 11.0),
        ("subsurface", |p, v| p.subsurface = v, 1.5),
        ("iridescence", |p, v| p.iridescence = v, 2.0),
        ("iridescence_ior", |p, v| p.iridescence_ior = v, 3.5),
        ("dispersion", |p, v| p.dispersion = v, 6.0),
        ("relief", |p, v| p.relief = v, 1.5),
        ("relief_scale", |p, v| p.relief_scale = v, 0.0),
        ("roughness", |p, v| p.roughness = v, f64::NAN),
    ];
    for (name, set, bad) in cases {
        let mut p = ok.clone();
        set(&mut p, bad);
        let err = p.validate().expect_err(name);
        assert!(err.contains(name), "{name}: error {err:?} should name the parameter");
    }
    let mut p = ok.clone();
    p.iridescence_thickness = (500.0, 100.0);
    assert!(p.validate().is_err(), "iridescence_thickness low > high");
    p.iridescence_thickness = (100.0, 2500.0);
    assert!(p.validate().is_err(), "iridescence_thickness above 2000 nm");
}

#[test]
fn named_bases_are_complete_valid_and_described() {
    let wanted = [
        "plastic_glossy", "plastic_matte", "soft_touch", "translucent_plastic", "rubber", "vinyl",
        "aluminium", "chrome", "gold", "silver", "galvanised", "pewter", "brushed_steel", "skin", "wax",
        "bone", "horn", "paper", "cardboard", "cork", "concrete", "asphalt", "marble", "porcelain", "ice",
        "gem", "velvet", "satin", "denim", "knit", "leather_smooth", "leather_pebbled", "suede",
    ];
    for w in wanted {
        assert!(NAMED_BASES.contains(&w), "{w} missing from NAMED_BASES");
    }
    assert_eq!(all_named_bases().len(), NAMED_BASES.len());
    for n in NAMED_BASES {
        let p = named_base(n).unwrap_or_else(|| panic!("{n} has no recipe"));
        p.validate().unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(p.name, n);
        assert!(named_base_description(n).starts_with(&format!("base {n}: ")), "{n} description");
        // Named bases never collide with the old base names.
        assert!(BaseMaterial::parse(n).is_err(), "{n} shadows an old base");
        // The material catalogue lists it.
        let m = mat(p);
        assert_eq!(m.base_name(), n);
    }
    let cat = crate::material::material_catalog();
    for n in NAMED_BASES {
        assert!(cat.iter().any(|l| l.starts_with(&format!("base {n}: "))), "{n} not in material_catalog");
    }
    // Metals look like metals, cloth has sheen, glass transmits.
    for n in ["aluminium", "chrome", "gold", "silver", "galvanised", "pewter", "brushed_steel"] {
        assert!(named_base(n).unwrap().metal >= 0.9, "{n} metal");
    }
    for n in ["velvet", "satin", "denim", "knit", "felt", "suede"] {
        assert!(named_base(n).unwrap().sheen > 0.0, "{n} sheen");
    }
    for n in ["ice", "gem"] {
        assert!(named_base(n).unwrap().transmission > 0.5, "{n} transmission");
    }
    assert!(named_base("brushed_steel").unwrap().anisotropy > 0.3);
    assert!(named_base("oil_film").unwrap().iridescence > 0.3);
    assert!(named_base("gem").unwrap().dispersion > 0.0);
    assert!(named_base("skin").unwrap().subsurface > 0.0);
}

#[test]
fn each_extension_is_written_and_read_back() {
    let mut cases: Vec<(&str, BaseParams, &str, &str, f64)> = Vec::new();
    let base = |f: fn(&mut BaseParams)| {
        let mut p = BaseParams::new(col("#7a4a9a"));
        f(&mut p);
        p
    };
    cases.push(("sheen", base(|p| { p.sheen = 0.8; p.sheen_color = Some(Color::parse("#ffffff").unwrap()); }), "KHR_materials_sheen", "sheenRoughnessFactor", 0.5));
    cases.push(("specular", base(|p| p.specular = 1.0), "KHR_materials_specular", "specularFactor", 1.0));
    cases.push(("ior", base(|p| p.ior = 1.8), "KHR_materials_ior", "ior", 1.8));
    cases.push(("anisotropy", base(|p| { p.metal = 1.0; p.anisotropy = 0.7; }), "KHR_materials_anisotropy", "anisotropyStrength", 0.7));
    cases.push(("iridescence", base(|p| p.iridescence = 0.9), "KHR_materials_iridescence", "iridescenceFactor", 0.9));
    cases.push(("subsurface", base(|p| p.subsurface = 0.6), "KHR_materials_diffuse_transmission", "diffuseTransmissionFactor", -1.0));
    cases.push(("dispersion", base(|p| { p.transmission = 1.0; p.thickness = 0.02; p.dispersion = 1.0; }), "KHR_materials_dispersion", "dispersion", 1.0));
    for (label, p, ext, key, want) in cases {
        for style in [StyleKind::Realistic, StyleKind::Neutral] {
            let art = build(vec![cube(label, mat(p.clone()), 0.0)], style);
            assert!(art.check.ok, "{label} {style:?}: {:?}", art.check.errors);
            let json = glb_json(&art);
            assert!(ext_used(&json).iter().any(|e| e == ext), "{label} {style:?}: {ext} not in extensionsUsed {:?}", ext_used(&json));
            let mats = json["materials"].as_array().unwrap();
            let found = mats.iter().find_map(|m| m["extensions"].get(ext)).unwrap_or_else(|| panic!("{label} {style:?}: no material carries {ext}"));
            let v = found.get(key).and_then(|v| v.as_f64());
            if want >= 0.0 {
                let v = v.unwrap_or_else(|| panic!("{label}: {key} missing in {found}"));
                assert!((v - want).abs() < 0.02, "{label} {style:?}: {key}={v}, want {want}");
            } else {
                assert!(v.unwrap_or(0.0) > 0.0, "{label}: {key} should be > 0 in {found}");
            }
        }
    }
    // A coat on a parametric base is the clearcoat extension.
    let mut p = BaseParams::new(col("#0d3b66"));
    p.coat = 1.0;
    let art = build(vec![cube("coat", mat(p), 0.0)], StyleKind::Realistic);
    assert!(ext_used(&glb_json(&art)).iter().any(|e| e == "KHR_materials_clearcoat"));
}

#[test]
fn every_named_base_is_clean_in_every_style() {
    let parts: Vec<Part> = NAMED_BASES
        .iter()
        .enumerate()
        .map(|(i, n)| cube(n, mat(named_base(n).unwrap()), i as f64 * 0.3))
        .collect();
    for style in STYLES {
        let art = build(parts.clone(), style);
        assert!(art.check.ok, "{style:?}: {:?}", art.check.errors);
        assert!(art.check.errors.is_empty(), "{style:?} errors: {:?}", art.check.errors);
        assert!(art.glb.is_some());
    }
}

#[test]
fn old_materials_carry_no_new_state_and_write_no_new_extensions() {
    let m = old(BaseMaterial::Steel);
    assert!(m.principled.is_none() && m.layers.is_empty());
    assert_eq!(m.base_name(), "steel");
    let art = build(vec![cube("steel", m, 0.0)], StyleKind::Realistic);
    let used = ext_used(&glb_json(&art));
    for e in [
        "KHR_materials_sheen", "KHR_materials_specular", "KHR_materials_anisotropy",
        "KHR_materials_iridescence", "KHR_materials_diffuse_transmission", "KHR_materials_dispersion",
    ] {
        assert!(!used.iter().any(|u| u == e), "old steel writes {e}");
    }
}

fn ctx(pos: [f64; 3], normal: [f64; 3], uv: [f64; 2]) -> MaskCtx {
    let mut c = MaskCtx::vertex(pos, normal, uv, None, 7);
    c.ao = 0.4;
    c.edge = 0.6;
    c.cavity = 0.3;
    c
}

fn sources() -> Vec<Mask> {
    vec![
        Mask::Edges { width: 0.004 },
        Mask::Curvature,
        Mask::Cavity,
        Mask::Occlusion,
        Mask::Height { lo: 0.1, hi: 0.5 },
        Mask::Facing { dir: [0.0, 1.0, 0.0], name: "up".into() },
        Mask::Noise { scale: 0.05, kind: NoiseKind::Cloud, seed: 3 },
        Mask::Noise { scale: 0.05, kind: NoiseKind::Spots, seed: 3 },
        Mask::Noise { scale: 0.05, kind: NoiseKind::Streaks, seed: 3 },
        Mask::Noise { scale: 0.05, kind: NoiseKind::Grain, seed: 3 },
        Mask::Stripes { along_u: true, width: 0.02, gap: 0.03, offset: 0.0 },
    ]
}

#[test]
fn every_mask_source_stays_in_range_and_is_deterministic() {
    for m in sources() {
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        for i in 0..200 {
            let t = i as f64 / 199.0;
            let c = ctx([t * 0.3 - 0.15, t * 0.6, 0.1 * (t * 9.0).sin()], [0.0, (t * 2.0 - 1.0), 0.5], [t * 0.4, t * 0.13]);
            let v = m.eval(&c);
            assert!((0.0..=1.0).contains(&v), "{}: {v} out of [0, 1]", m.describe());
            assert_eq!(v.to_bits(), m.eval(&c).to_bits(), "{} not deterministic", m.describe());
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let flat_sources = matches!(m, Mask::Edges { .. } | Mask::Curvature | Mask::Cavity | Mask::Occlusion);
        if !flat_sources {
            assert!(hi - lo > 0.2, "{}: varies too little ({lo}..{hi})", m.describe());
        }
    }
    // Noise depends on its seed; facing on the normal; height on y; stripes on u or v.
    let c = ctx([0.03, 0.2, 0.07], [0.0, 1.0, 0.0], [0.11, 0.07]);
    let n1 = Mask::Noise { scale: 0.05, kind: NoiseKind::Cloud, seed: 1 };
    let n2 = Mask::Noise { scale: 0.05, kind: NoiseKind::Cloud, seed: 2 };
    let diffs = (0..32)
        .filter(|i| {
            let cc = ctx([*i as f64 * 0.017, 0.2, 0.0], [0.0, 1.0, 0.0], [*i as f64 * 0.017, 0.0]);
            (n1.eval(&cc) - n2.eval(&cc)).abs() > 1e-3
        })
        .count();
    assert!(diffs > 16, "seed changes noise");
    let up = Mask::Facing { dir: [0.0, 1.0, 0.0], name: "up".into() };
    assert!(up.eval(&c) > 0.99);
    assert!(up.eval(&ctx([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0])) < 0.01);
    let h = Mask::Height { lo: 0.1, hi: 0.5 };
    assert!(h.eval(&ctx([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 2])) < 1e-9);
    assert!(h.eval(&ctx([0.0, 0.9, 0.0], [0.0, 1.0, 0.0], [0.0; 2])) > 1.0 - 1e-9);
    let s = Mask::Stripes { along_u: true, width: 0.02, gap: 1000.0, offset: 0.05 };
    assert!(s.eval(&ctx([0.0; 3], [0.0, 1.0, 0.0], [0.3, 0.06])) > 0.99, "inside the stripe (v = 0.06)");
    assert!(s.eval(&ctx([0.0; 3], [0.0, 1.0, 0.0], [0.3, 0.10])) < 0.01, "outside the stripe");
    // Baked sources read the bake's masks.
    assert!((Mask::Occlusion.eval(&c) - 0.6).abs() < 1e-6, "occlusion = 1 - ao");
    assert!(Mask::Edges { width: 0.011 }.eval(&c) > 0.0);
}

#[test]
fn mask_operations_compose_as_documented() {
    let c = ctx([0.0, 0.3, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0]);
    let k = |v: f64| Box::new(Mask::Const(v));
    let close = |m: Mask, want: f64| {
        let v = m.eval(&c);
        assert!((v - want).abs() < 1e-6, "{}: {v}, want {want}", m.describe());
    };
    close(Mask::Mul(k(0.5), k(0.4)), 0.2);
    close(Mask::Add(k(0.5), k(0.4)), 0.9);
    close(Mask::Add(k(0.8), k(0.8)), 1.0);
    close(Mask::Sub(k(0.5), k(0.8)), 0.0);
    close(Mask::Sub(k(0.9), k(0.4)), 0.5);
    close(Mask::Invert(k(0.3)), 0.7);
    close(Mask::Remap { m: k(0.5), lo: 0.25, hi: 0.75 }, 0.5);
    close(Mask::Remap { m: k(0.2), lo: 0.25, hi: 0.75 }, 0.0);
    close(Mask::Threshold { m: k(0.7), at: 0.5, soft: 0.0 }, 1.0);
    close(Mask::Threshold { m: k(0.3), at: 0.5, soft: 0.0 }, 0.0);
    // Blur of a constant is the constant; blur softens a stripe edge.
    close(Mask::Blur { m: k(0.42), radius: 0.01 }, 0.42);
    let stripe = Mask::Stripes { along_u: false, width: 0.02, gap: 1000.0, offset: 0.0 };
    let edge_ctx = ctx([0.0, 0.3, 0.0], [0.0, 1.0, 0.0], [0.0205, 0.0]);
    let sharp = stripe.eval(&edge_ctx);
    let soft = Mask::Blur { m: Box::new(stripe.clone()), radius: 0.01 }.eval(&edge_ctx);
    assert!(soft > sharp + 0.05, "blur widens the stripe ({sharp} -> {soft})");
    // Hashes differ when the mask differs and agree when it does not.
    let h = |m: &Mask| {
        let mut x = 0u64;
        m.hash_into(&mut x);
        x
    };
    assert_eq!(h(&stripe), h(&stripe.clone()));
    assert_ne!(h(&stripe), h(&Mask::Stripes { along_u: false, width: 0.02, gap: 1000.0, offset: 0.01 }));
}

fn layered(top_hex: &str, mask: Mask) -> MaterialSpec {
    let top = MaterialSpec::new_ex(BaseMaterial::Plaster, Some(col(top_hex)), None, None, 0.0, 0.0, 1.0, 0, None, None).unwrap();
    mat(named_base("plastic_glossy").unwrap()).with_layers(vec![LayerSpec::new(top, mask, 1.0).unwrap()])
}

#[test]
fn layers_change_every_style_and_stay_deterministic() {
    let stripe = Mask::Stripes { along_u: true, width: 0.05, gap: 0.05, offset: 0.0 };
    for style in STYLES {
        let plain = build(vec![cube("c", mat(named_base("plastic_glossy").unwrap()), 0.0)], style);
        let a = build(vec![cube("c", layered("#20c040", stripe.clone()), 0.0)], style);
        let b = build(vec![cube("c", layered("#20c040", stripe.clone()), 0.0)], style);
        assert!(a.check.ok, "{style:?}: {:?}", a.check.errors);
        assert_eq!(a.glb, b.glb, "{style:?}: layered build not deterministic");
        if style != StyleKind::Neutral {
            assert_ne!(plain.glb, a.glb, "{style:?}: the stripe layer changed nothing");
        }
    }
    // A layer cannot carry layers.
    let inner = layered("#ffffff", Mask::Const(1.0));
    assert!(LayerSpec::new(inner, Mask::Const(1.0), 1.0).is_err());
    assert!(LayerSpec::new(old(BaseMaterial::Steel), Mask::Const(1.0), 1.5).is_err());
}

#[test]
fn region_masks_follow_face_selections() {
    let part = Part::new_box(0.2, 0.2, 0.2, col("#808080"), None, Some("box".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::ZERO);
    let sel = crate::edit::select_faces(&part, None, Some(crate::math::Direction::Up), 30.0).unwrap();
    let m = layered("#ff0000", Mask::Region { sel: Box::new(sel) });
    let out = apply_material_with_regions(&part, m).unwrap();
    // The selected faces wear a material whose layer mask is 1, the others one whose mask is 0.
    assert!(out.material.is_none());
    assert_eq!(out.baked_materials.len(), 2);
    let mut ones = 0;
    let mut zeros = 0;
    for ti in &out.baked_tri_materials {
        let mm = &out.baked_materials[ti.expect("material on every face")];
        match &mm.layers[0].mask {
            Mask::Const(v) if *v == 1.0 => ones += 1,
            Mask::Const(v) if *v == 0.0 => zeros += 1,
            other => panic!("unresolved region mask {other:?}"),
        }
    }
    assert!(ones == 2 && zeros == 10, "ones {ones}, zeros {zeros}");
}
