//! Slice 24: fur, hair and feather cards (counts and lengths, groom direction, patches, tufts in
//! toon and flat, weights pinned to the root, the strand picture's alpha and the glTF materials).

use crate::cards::{
    card_count, card_reports, feather_row, grow_cards, is_card_mesh, is_tuft_mesh, pin_card_weights,
    tufts_in_meshes, CardAlpha, CardKind, CardPatch, CardSpec, FeatherSpec, Flow, GroomSpec, StrandSheet,
};
use crate::math::{Anchor, Color, Vec3};
use crate::scene::{Part, PartMesh};
use crate::transparent::{CutoutPattern, PbrGltfMatKey};

fn block() -> Part {
    // A 0.2 m cube standing 0.1 m above the ground, so no root is skipped for touching it.
    Part::new_box(0.2, 0.2, 0.2, Color::parse("#7a3418").unwrap(), None, Some("block".into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, 0.1, 0.0))
}

fn spec(kind: CardKind, density: f64) -> CardSpec {
    CardSpec {
        kind,
        length: 0.03,
        width: None,
        density,
        segments: None,
        groom: GroomSpec::default(),
        color: Color::parse("#b9562a").unwrap(),
        tip: Some(Color::parse("#de8a4a").unwrap()),
        patches: Vec::new(),
        seed: 7,
        alpha: CardAlpha::Mask,
        name: None,
        feather_curve: 0.0,
    }
}

fn mesh_of(p: &Part) -> PartMesh {
    let n = p.name.clone().unwrap();
    p.build_mesh(n.clone(), n)
}

/// Root and tip midpoints of every card (rows from the UVs: root at the smallest v).
fn roots_and_tips(pm: &PartMesh, segs: usize) -> Vec<(Vec3, Vec3)> {
    let per = 2 * segs;
    pm.triangles
        .chunks(per)
        .map(|chunk| {
            let mut pts: Vec<(f64, Vec3)> = chunk.iter().flat_map(|t| (0..3).map(move |k| (t.uv[k][1], t.v[k]))).collect();
            pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let lo = pts[0].0;
            let hi = pts[pts.len() - 1].0;
            let mean = |sel: &dyn Fn(f64) -> bool| {
                let s: Vec<Vec3> = pts.iter().filter(|(v, _)| sel(*v)).map(|(_, p)| *p).collect();
                s.iter().fold(Vec3::ZERO, |a, b| a.add(*b)).scale(1.0 / s.len() as f64)
            };
            (mean(&|v| (v - lo).abs() < 1e-9), mean(&|v| (v - hi).abs() < 1e-9))
        })
        .collect()
}

#[test]
fn fur_grows_the_asked_number_of_cards_at_the_asked_length() {
    let src = block();
    let area = 6.0 * 0.2 * 0.2;
    let fur = grow_cards(&src, &spec(CardKind::Fur, 4000.0)).unwrap();
    assert_eq!(fur.name.as_deref(), Some("block_fur"));
    let pm = mesh_of(&fur);
    assert!(is_card_mesh(&pm));
    let n = card_count(&pm);
    // One card per root: density times area (the cube's bottom is 0.1 m up, so no root is
    // skipped for touching the ground).
    let expect = 4000.0 * area;
    assert!((n as f64 - expect).abs() < 0.03 * expect, "cards {n} vs {expect}");
    assert_eq!(pm.triangles.len(), n * 2 * CardKind::Fur.default_segments());
    let reps = card_reports(&[pm.clone()]);
    assert_eq!(reps.len(), 1);
    let r = &reps[0];
    assert_eq!((r.kind.as_str(), r.cards, r.alpha.as_str()), ("fur", n, "mask"));
    // Lengths vary by seed around the asked length (0.78 to 1.22 of it; clumping that pulls a
    // tip towards its clump's centre lengthens a few cards a little more).
    assert!((r.mean_length - 0.03).abs() < 0.004, "mean length {}", r.mean_length);
    assert!(r.max_length <= 0.03 * 1.4 && r.max_length > 0.03 * 1.05, "max length {}", r.max_length);
    // Deterministic: the same seed, the same cards; another seed, other cards.
    let again = mesh_of(&grow_cards(&src, &spec(CardKind::Fur, 4000.0)).unwrap());
    assert_eq!(again.triangles.len(), pm.triangles.len());
    assert!(again.triangles.iter().zip(&pm.triangles).all(|(a, b)| a.v == b.v));
    let other = mesh_of(&grow_cards(&src, &CardSpec { seed: 8, ..spec(CardKind::Fur, 4000.0) }).unwrap());
    assert!(other.triangles.iter().zip(&pm.triangles).any(|(a, b)| a.v != b.v));
}

#[test]
fn groom_combs_the_cards_the_named_way() {
    let src = block();
    let segs = CardKind::Fur.default_segments();
    for (flow, axis) in [(Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, -1.0, 0.0)), (Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, -1.0))] {
        let s = CardSpec { groom: GroomSpec { flow: Flow::Dir(flow), lift: 0.1, spread: 5.0, ..GroomSpec::default() }, ..spec(CardKind::Fur, 3000.0) };
        let pm = mesh_of(&grow_cards(&src, &s).unwrap());
        let rt = roots_and_tips(&pm, segs);
        // On the side faces (+X and -X; roots sit up to 2 mm into the skin) the flow lies in the
        // face: nearly every card points along it.
        let side: Vec<&(Vec3, Vec3)> = rt
            .iter()
            .filter(|(r, _)| r.x.abs() > 0.095 && r.y > 0.11 && r.y < 0.29 && r.z.abs() < 0.09)
            .collect();
        assert!(side.len() > 50);
        let along = side.iter().filter(|(r, t)| t.sub(*r).normalize().dot(axis) > 0.7).count();
        assert!(along as f64 > 0.9 * side.len() as f64, "{flow:?}: {along} of {} along", side.len());
    }
    // Away from a point: cards on the +Z face near (0, 0.2, 0.1) point outward from it in the face.
    let centre = Vec3::new(0.0, 0.2, 0.1);
    let s = CardSpec { groom: GroomSpec { flow: Flow::Away(centre), lift: 0.1, spread: 4.0, ..GroomSpec::default() }, ..spec(CardKind::Fur, 3000.0) };
    let rt = roots_and_tips(&mesh_of(&grow_cards(&src, &s).unwrap()), segs);
    let front: Vec<&(Vec3, Vec3)> = rt.iter().filter(|(r, _)| r.z > 0.095 && r.x.abs() < 0.09 && r.y > 0.11 && r.sub(centre).length() > 0.03).collect();
    let out = front.iter().filter(|(r, t)| {
        let radial = Vec3::new(r.x - centre.x, r.y - centre.y, 0.0).normalize();
        t.sub(*r).normalize().dot(radial) > 0.5
    });
    assert!(out.count() as f64 > 0.85 * front.len() as f64);
    // Lift stands cards up off the surface.
    let lifted = |lift: f64| {
        let s = CardSpec { groom: GroomSpec { lift, ..GroomSpec::default() }, ..spec(CardKind::Fur, 2000.0) };
        let rt = roots_and_tips(&mesh_of(&grow_cards(&src, &s).unwrap()), segs);
        let top: Vec<f64> = rt.iter().filter(|(r, _)| r.y > 0.295 && r.x.abs() < 0.09 && r.z.abs() < 0.09).map(|(r, t)| (t.y - r.y) / t.sub(*r).length()).collect();
        top.iter().sum::<f64>() / top.len() as f64
    };
    assert!(lifted(0.8) > lifted(0.1) + 0.3, "lift {} vs {}", lifted(0.8), lifted(0.1));
}

#[test]
fn patches_change_density_length_and_colour_where_they_sit() {
    let src = block();
    let bare_at = Vec3::new(0.0, 0.3, 0.0);
    let s = CardSpec {
        patches: vec![
            CardPatch { at: bare_at, radius: 0.06, length: 1.0, density: 0.0, color: None, tip: None, flow: None },
            CardPatch {
                at: Vec3::new(0.0, 0.2, 0.1),
                radius: 0.05,
                length: 2.0,
                density: 1.0,
                color: Some(Color::parse("#ffffff").unwrap()),
                tip: Some(Color::parse("#ffffff").unwrap()),
                flow: None,
            },
        ],
        ..spec(CardKind::Fur, 4000.0)
    };
    let fur = grow_cards(&src, &s).unwrap();
    let pm = mesh_of(&fur);
    let rt = roots_and_tips(&pm, CardKind::Fur.default_segments());
    assert!(rt.iter().all(|(r, _)| r.sub(bare_at).length() > 0.06 * 0.55), "the bare patch's core has no cards");
    let long: Vec<f64> = rt
        .iter()
        .filter(|(r, _)| r.sub(Vec3::new(0.0, 0.2, 0.1)).length() < 0.02)
        .map(|(r, t)| t.sub(*r).length())
        .collect();
    assert!(!long.is_empty());
    assert!(long.iter().sum::<f64>() / long.len() as f64 > 0.045, "patch length doubles the cards");
    // The patch colour takes its own slot in the strand sheet.
    let sheet = crate::cards::mesh_sheet(&pm).unwrap();
    assert_eq!(sheet.colors.len(), 2);
}

#[test]
fn strand_sheet_alpha_is_graded_and_round_trips_into_the_cutout() {
    let fur = grow_cards(&block(), &spec(CardKind::Fur, 1000.0)).unwrap();
    let pm = mesh_of(&fur);
    let sheet: &StrandSheet = crate::cards::mesh_sheet(&pm).unwrap();
    // Somewhere opaque, somewhere clear and somewhere in between: alpha, not a hard on/off.
    let mut hist = [0usize; 3];
    for i in 0..128 {
        for j in 0..128 {
            let a = sheet.alpha_u8((i as f64 + 0.5) / 128.0, (j as f64 + 0.5) / 128.0, false);
            hist[if a == 0 { 0 } else if a == 255 { 2 } else { 1 }] += 1;
        }
    }
    assert!(hist.iter().all(|&n| n > 200), "alpha histogram {hist:?}");
    let mat = pm.materials.first().unwrap();
    assert_eq!(mat.name.as_deref(), Some("block_fur_cards"));
    assert!(matches!(mat.cutout, Some(CutoutPattern::Strands(_))));
    assert_eq!(PbrGltfMatKey::from_material_opt(Some(mat), 0.01), PbrGltfMatKey::Cutout);
    let blend = mesh_of(&grow_cards(&block(), &CardSpec { alpha: CardAlpha::Blend, ..spec(CardKind::Fur, 1000.0) }).unwrap());
    assert_eq!(PbrGltfMatKey::from_material_opt(blend.materials.first(), 0.01), PbrGltfMatKey::StrandBlend);
    let mut used = std::collections::BTreeSet::new();
    let j = PbrGltfMatKey::StrandBlend.to_gltf_material("a", 0, &mut used);
    assert_eq!(j["alphaMode"], "BLEND");
    assert_eq!(j["doubleSided"], true);
    let jp = PbrGltfMatKey::StrandBlend.to_painted_gltf_material("a", 0, false, &mut used);
    assert_eq!(jp["alphaMode"], "BLEND");
    assert_eq!(jp["extras"]["meshwright_strands"], "blend");
}

#[test]
fn toon_and_flat_tufts_are_closed_fewer_and_keep_their_colours() {
    let fur = grow_cards(&block(), &spec(CardKind::Fur, 4000.0)).unwrap();
    let pm = mesh_of(&fur);
    let cards = card_count(&pm);
    let mut meshes = vec![pm];
    assert_eq!(tufts_in_meshes(&mut meshes), 1);
    let t = &meshes[0];
    assert!(is_tuft_mesh(t) && !is_card_mesh(t));
    // Slice 24b: one soft clump per 20 cards, each closed: five rings of five sides (4 x 10), a
    // five-sided tip fan and a three-triangle root cap. (Slice 24: one spike per 14 cards, 2 x 8 + 4 + 2.)
    let tufts = cards.div_ceil(crate::cards_tufts::FUR_CARDS_PER_CLUMP);
    assert_eq!(crate::cards_tufts::FUR_CARDS_PER_CLUMP, 20);
    assert_eq!(t.triangles.len(), tufts * (4 * 10 + 5 + 3));
    assert!(t.triangles.iter().all(|tr| tr.vertex_colors.is_some() && tr.v.iter().all(|v| v.y >= 0.0008)));
    assert_eq!(t.outline, crate::outline::OutlineOverride::Inherit);
    // Watertight: every directed edge has its opposite.
    let q = |v: Vec3| ((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64);
    let mut edges = std::collections::HashMap::new();
    for tr in &t.triangles {
        for k in 0..3 {
            let (a, b) = (q(tr.v[k]), q(tr.v[(k + 1) % 3]));
            *edges.entry((a, b)).or_insert(0i32) += 1;
            *edges.entry((b, a)).or_insert(0i32) -= 1;
        }
    }
    assert!(edges.values().all(|&c| c == 0), "tufts are closed");
}

#[test]
fn every_card_vertex_takes_its_roots_weights() {
    use crate::rig::{PartSkinData, SkinBinding};
    let fur = grow_cards(&block(), &spec(CardKind::Fur, 500.0)).unwrap();
    let mut pm = mesh_of(&fur);
    // Weights that vary along each card (as a skinned body's would): bone 0 below y = 0.2, bone 1 above.
    let w_of = |v: Vec3| if v.y < 0.2 { ([0u16, 1, 0, 0], [1.0f32, 0.0, 0.0, 0.0]) } else { ([1u16, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0]) };
    let tri_joints = pm.triangles.iter().map(|t| [w_of(t.v[0]).0, w_of(t.v[1]).0, w_of(t.v[2]).0]).collect();
    let tri_weights = pm.triangles.iter().map(|t| [w_of(t.v[0]).1, w_of(t.v[1]).1, w_of(t.v[2]).1]).collect();
    pm.skin_data = Some(PartSkinData { skeleton_index: 0, binding: SkinBinding::OnBone("hips".into()), tri_joints, tri_weights });
    let mut meshes = vec![pm];
    pin_card_weights(&mut meshes);
    let pm = &meshes[0];
    let sd = pm.skin_data.as_ref().unwrap();
    let segs = CardKind::Fur.default_segments();
    let rt = roots_and_tips(pm, segs);
    for (ci, chunk) in sd.tri_joints.chunks(2 * segs).enumerate() {
        let want = w_of(rt[ci].0).0;
        assert!(chunk.iter().all(|t| t.iter().all(|j| *j == want)), "card {ci} follows its root's bone");
    }
    // Tufts carry their card's root weights too, one entry per triangle.
    let mut meshes = meshes.clone();
    tufts_in_meshes(&mut meshes);
    let sd = meshes[0].skin_data.as_ref().unwrap();
    assert_eq!(sd.tri_joints.len(), meshes[0].triangles.len());
}

#[test]
fn feather_rows_overlap_along_the_path_and_shorten_to_the_end() {
    let path = crate::curves::CurvePath::from_points(vec![Vec3::new(0.0, 0.3, 0.0), Vec3::new(0.3, 0.3, 0.0)], false, false).unwrap();
    let f = FeatherSpec { length: 0.12, width: 0.03, curve: 0.2, color: None, tip: None };
    let row = feather_row(
        &f,
        &path,
        8,
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(0.0, 1.0, 0.0),
        (1.0, 0.5),
        0.0,
        &Color::parse("#6b5a48").unwrap(),
        CardAlpha::Mask,
        3,
        None,
    )
    .unwrap();
    let pm = mesh_of(&row);
    assert!(is_card_mesh(&pm));
    assert_eq!(card_count(&pm), 8);
    let rt = roots_and_tips(&pm, 2);
    let lens: Vec<f64> = rt.iter().map(|(r, t)| t.sub(*r).length()).collect();
    assert!(lens[0] > lens[7] * 1.6, "first {} last {}", lens[0], lens[7]);
    // Each points back (toward -Z), and the row overlaps: roots far closer than a feather is long.
    assert!(rt.iter().all(|(r, t)| t.sub(*r).normalize().z < -0.8));
    assert!(rt.windows(2).all(|w| w[1].0.sub(w[0].0).length() < 0.5 * 0.12));
}

#[test]
fn errors_name_the_problem() {
    let e = grow_cards(&block(), &spec(CardKind::Fur, 0.01)).unwrap_err();
    assert!(e.contains("density"), "{e}");
    let e = grow_cards(&block(), &CardSpec { length: -0.1, ..spec(CardKind::Fur, 100.0) }).unwrap_err();
    assert!(e.contains("length"), "{e}");
    assert!(GroomSpec { lift: 2.0, ..GroomSpec::default() }.validate().is_err());
}
