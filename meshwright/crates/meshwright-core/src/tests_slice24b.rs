//! Slice 24b: cards on regions only, feather rows that point where asked and lie on a body,
//! hair that follows its flow on a small root, the sparse-cards warning, deformers on cards.

use crate::cards::{
    card_count, feather_row_ex, grow_cards, grow_cards_ex, is_card_mesh, CardAlpha, CardKind, CardPatch, CardSpec,
    FeatherRowOpts, FeatherSpec, Flow, GroomSpec,
};
use crate::cards_regions::{lookup, sparse_issue};
use crate::math::{Anchor, Color, Vec3};
use crate::scene::{Part, PartMesh};

fn boxed(w: f64, h: f64, d: f64, bottom: f64, name: &str) -> Part {
    Part::new_box(w, h, d, Color::parse("#7a3418").unwrap(), None, Some(name.into()))
        .unwrap()
        .place(Anchor::parse("bottom").unwrap(), Vec3::new(0.0, bottom, 0.0))
}

fn spec(kind: CardKind, length: f64, density: f64) -> CardSpec {
    CardSpec {
        kind,
        length,
        width: None,
        density,
        segments: None,
        groom: GroomSpec::default(),
        color: Color::parse("#b9562a").unwrap(),
        tip: Some(Color::parse("#de8a4a").unwrap()),
        patches: Vec::new(),
        seed: 11,
        alpha: CardAlpha::Mask,
        name: None,
        feather_curve: 0.0,
    }
}

fn patch(at: Vec3, radius: f64) -> CardPatch {
    CardPatch { at, radius, length: 1.0, density: 1.0, color: None, tip: None, flow: None }
}

fn mesh_of(p: &Part) -> PartMesh {
    let n = p.name.clone().unwrap();
    p.build_mesh(n.clone(), n)
}

/// (root, tip) of every card: the rows of smallest and largest in-cell v.
fn roots_and_tips(pm: &PartMesh, segs: usize) -> Vec<(Vec3, Vec3)> {
    pm.triangles
        .chunks(2 * segs)
        .map(|chunk| {
            let pts: Vec<(f64, Vec3)> = chunk.iter().flat_map(|t| (0..3).map(move |k| (t.uv[k][1], t.v[k]))).collect();
            let lo = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
            let hi = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
            let mean = |v0: f64| {
                // Each distinct corner once (a corner is shared by one or two triangles).
                let mut s: Vec<Vec3> = Vec::new();
                for (v, p) in &pts {
                    if (v - v0).abs() < 1e-9 && !s.iter().any(|q| q.sub(*p).length() < 1e-12) {
                        s.push(*p);
                    }
                }
                s.iter().fold(Vec3::ZERO, |a, b| a.add(*b)).scale(1.0 / s.len() as f64)
            };
            (mean(lo), mean(hi))
        })
        .collect()
}

fn angle_deg(a: Vec3, b: Vec3) -> f64 {
    a.normalize().dot(b.normalize()).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Area-weighted integral of a patch's weight over a flat disc of its radius (m^2).
fn patch_area(radius: f64) -> f64 {
    let n = 2000;
    let mut a = 0.0;
    for i in 0..n {
        let u = (i as f64 + 0.5) / n as f64;
        let w = if u <= 0.55 {
            1.0
        } else {
            let t = (1.0 - u) / 0.45;
            t * t * (3.0 - 2.0 * t)
        };
        a += w * 2.0 * std::f64::consts::PI * u * radius * radius / n as f64;
    }
    a
}

#[test]
fn only_grows_cards_in_the_regions_with_the_asked_count() {
    // A 0.2 m cube 0.1 m up: one region in the middle of its top, one in the middle of its front.
    let src = boxed(0.2, 0.2, 0.2, 0.1, "block");
    let top = Vec3::new(0.0, 0.3, 0.0);
    let front = Vec3::new(0.0, 0.2, 0.1);
    let only = vec![patch(top, 0.06), patch(front, 0.045)];
    let density = 30_000.0;
    let fur = grow_cards_ex(&src, &spec(CardKind::Fur, 0.02, density), &only).unwrap();
    let pm = mesh_of(&fur);
    let rt = roots_and_tips(&pm, CardKind::Fur.default_segments());
    let near = |c: Vec3, r: f64| rt.iter().filter(|(root, _)| root.sub(c).length() < r + 0.003).count();
    let n_top = near(top, 0.06);
    let n_front = near(front, 0.045);
    assert_eq!(n_top + n_front, rt.len(), "every card is in a region ({} of {})", n_top + n_front, rt.len());
    for (n, r) in [(n_top, 0.06), (n_front, 0.045)] {
        let want = density * patch_area(r);
        assert!((n as f64 - want).abs() < 0.12 * want, "region of radius {r}: {n} cards, expected about {want:.0}");
    }
    // Without only=, the same density covers the whole cube.
    let all = card_count(&mesh_of(&grow_cards(&src, &spec(CardKind::Fur, 0.02, density)).unwrap()));
    assert!(all > 10 * rt.len(), "{all} vs {}", rt.len());
    // A region off the surface is refused with a message.
    let e = grow_cards_ex(&src, &spec(CardKind::Fur, 0.02, density), &[patch(Vec3::new(1.0, 1.0, 1.0), 0.05)]).unwrap_err();
    assert!(e.contains("only=") && e.contains("block"), "{e}");
}

fn feather() -> FeatherSpec {
    FeatherSpec { length: 0.12, width: 0.03, curve: 0.0, color: None, tip: None }
}

#[test]
fn feather_rows_point_where_toward_says() {
    // The owl's case: a path down its side, feathers asked to point down and a little back.
    let path = crate::curves::CurvePath::from_points(
        vec![Vec3::new(0.078, 0.69, 0.03), Vec3::new(0.092, 0.64, -0.01), Vec3::new(0.086, 0.57, -0.045)],
        false,
        false,
    )
    .unwrap();
    let toward = Vec3::new(0.0, -1.0, -0.35);
    let opts = FeatherRowOpts::default();
    let row = feather_row_ex(&feather(), &path, 10, toward, (0.75, 1.0), 0.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, Some("wing".into()), &opts).unwrap();
    let rt = roots_and_tips(&mesh_of(&row), 2);
    let worst = rt.iter().map(|(r, t)| angle_deg(t.sub(*r), toward)).fold(0.0, f64::max);
    // Within the 2-degree jitter and the shaft's slight droop (2.3 degrees); measured 2.3 to 3.0.
    assert!(worst < 4.5, "worst angle from toward {worst:.1} deg");
    // The faces: no up= gives faces looking out from the asset's centre line (+x on this side).
    let pm = mesh_of(&row);
    let mean_n = pm.triangles.iter().fold(Vec3::ZERO, |a, t| a.add(t.normal));
    assert!(mean_n.normalize().x > 0.7, "faces look out: {mean_n:?}");
    // up= turns the feathers about their shafts (faces look back), not where they point.
    let opts_up = FeatherRowOpts { up: Some(Vec3::new(0.0, 0.0, -1.0)), ..FeatherRowOpts::default() };
    let row_up = feather_row_ex(&feather(), &path, 10, toward, (0.75, 1.0), 0.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, Some("wing".into()), &opts_up).unwrap();
    let rt_up = roots_and_tips(&mesh_of(&row_up), 2);
    assert!(rt_up.iter().all(|(r, t)| angle_deg(t.sub(*r), toward) < 6.0));
    // fan= spreads them about their faces: first and last differ by about the fan.
    // (On a straight path, so every feather turns about the same face normal.)
    let straight = crate::curves::CurvePath::from_points(vec![Vec3::new(0.04, 0.5, -0.07), Vec3::new(-0.04, 0.5, -0.07)], false, false).unwrap();
    let fanned = feather_row_ex(&feather(), &straight, 10, toward, (1.0, 1.0), 40.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, Some("tail".into()), &opts).unwrap();
    let rt_f = roots_and_tips(&mesh_of(&fanned), 2);
    let spread = angle_deg(rt_f[0].1.sub(rt_f[0].0), rt_f[9].1.sub(rt_f[9].0));
    assert!((spread - 40.0).abs() < 6.0, "fan spread {spread:.1}");
    // lift stands them off their sheet by lift x 90 degrees.
    let lifted = feather_row_ex(&feather(), &path, 10, toward, (1.0, 1.0), 0.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, Some("lifted".into()), &FeatherRowOpts { lift: 0.5, ..FeatherRowOpts::default() }).unwrap();
    let rt_l = roots_and_tips(&mesh_of(&lifted), 2);
    let mean_a = rt_l.iter().map(|(r, t)| angle_deg(t.sub(*r), toward)).sum::<f64>() / 10.0;
    assert!((mean_a - 45.0).abs() < 6.0, "lifted by {mean_a:.1}");
}

#[test]
fn feather_rows_on_a_body_lie_along_it() {
    // A tall block for a body; the path runs down its +x side, a little off it.
    let body = boxed(0.16, 0.3, 0.16, 0.2, "body");
    let path = crate::curves::CurvePath::from_points(
        vec![Vec3::new(0.085, 0.45, 0.04), Vec3::new(0.09, 0.42, 0.0), Vec3::new(0.085, 0.39, -0.04)],
        false,
        false,
    )
    .unwrap();
    let toward = Vec3::new(0.3, -1.0, -0.35); // asks a little outward: the body wins unless lifted
    let opts = FeatherRowOpts { on: Some(&body), ..FeatherRowOpts::default() };
    let row = feather_row_ex(&feather(), &path, 8, toward, (1.0, 1.0), 0.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, Some("wing".into()), &opts).unwrap();
    let pm = mesh_of(&row);
    assert!(is_card_mesh(&pm));
    let rt = roots_and_tips(&pm, 4);
    for (r, t) in &rt {
        // Root and tip both sit just off the +x face (x = 0.08): within 8 mm.
        assert!((r.x - 0.08).abs() < 0.008 && (t.x - 0.08).abs() < 0.008, "root {r:?} tip {t:?}");
        // Pointing down and back along the face, as toward's part along the surface.
        let along = Vec3::new(0.0, -1.0, -0.35);
        assert!(angle_deg(t.sub(*r), along) < 8.0, "angle {:.1}", angle_deg(t.sub(*r), along));
    }
    // The row is recorded as grown from the body (hidden_parts, cards_sparse).
    assert_eq!(lookup(row.game.source_id).and_then(|i| i.source).as_deref(), Some("body"));
    // up= and on= together are refused.
    let both = FeatherRowOpts { on: Some(&body), up: Some(Vec3::new(1.0, 0.0, 0.0)), lift: 0.0 };
    let e = feather_row_ex(&feather(), &path, 8, toward, (1.0, 1.0), 0.0, &Color::parse("#4e3a28").unwrap(), CardAlpha::Mask, 0, None, &both).unwrap_err();
    assert!(e.contains("up=") && e.contains("on="), "{e}");
}

#[test]
fn hair_on_a_small_upright_root_follows_its_flow_and_droops() {
    // The helmet's plume: a small upright stalk, hair combed to the left and back with droop.
    let root = boxed(0.018, 0.04, 0.018, 0.4, "plume_root");
    let flow = Vec3::new(0.8, 0.15, -0.45);
    let s = CardSpec {
        groom: GroomSpec { flow: Flow::Dir(flow.normalize()), lift: 0.4, droop: 0.85, clump: 0.5, ..GroomSpec::default() },
        ..spec(CardKind::Hair, 0.085, 40_000.0)
    };
    let hair = grow_cards(&root, &s).unwrap();
    let rt = roots_and_tips(&mesh_of(&hair), CardKind::Hair.default_segments());
    let flat = Vec3::new(flow.x, 0.0, flow.z).normalize();
    let mut along = 0.0;
    let mut steep = 0;
    for (r, t) in &rt {
        let d = t.sub(*r).normalize();
        along += Vec3::new(d.x, 0.0, d.z).dot(flat);
        if d.y > 0.7 {
            steep += 1;
        }
    }
    let along = along / rt.len() as f64;
    // Most strands head the way of the flow, and almost none stands up (more than 45 degrees).
    assert!(along > 0.6, "mean heading along the flow {along:.2}");
    assert!((steep as f64) < 0.05 * rt.len() as f64, "{steep} of {} strands stand up", rt.len());
    // With droop the tips hang below their roots on average.
    let mean_dy = rt.iter().map(|(r, t)| t.y - r.y).sum::<f64>() / rt.len() as f64;
    assert!(mean_dy < 0.0, "mean rise {mean_dy:.3}");
}

#[test]
fn sparse_cards_are_reported_with_the_density_to_ask_for() {
    // The owl's legs: 1.8 cm fur at 14000 per m^2 on a small part.
    let leg = boxed(0.044, 0.064, 0.044, 0.4, "leg_1");
    let thin = grow_cards(&leg, &CardSpec { segments: Some(2), ..spec(CardKind::Fur, 0.018, 14_000.0) }).unwrap();
    let info = lookup(thin.game.source_id).expect("registered");
    assert_eq!(info.source.as_deref(), Some("leg_1"));
    assert!(info.coverage < 3.0, "coverage {}", info.coverage);
    let issue = sparse_issue("leg_down_1", &info).expect("warned");
    assert_eq!(issue.code, "cards_sparse");
    assert_eq!(issue.issue_class.as_deref(), Some("fixable"));
    assert!(issue.message.contains("leg_down_1") && issue.message.contains("leg_1") && issue.message.contains("density"), "{}", issue.message);
    // Asking for the suggested density silences it.
    let want: f64 = issue.message.split("Raise density to about ").nth(1).unwrap().split(',').next().unwrap().trim().parse().unwrap();
    let full = grow_cards(&leg, &CardSpec { segments: Some(2), ..spec(CardKind::Fur, 0.018, want) }).unwrap();
    assert!(sparse_issue("leg_down_1", &lookup(full.game.source_id).unwrap()).is_none());
    // The fox's coat density with its longer cards is not sparse.
    let coat = grow_cards(&boxed(0.2, 0.2, 0.2, 0.1, "body"), &CardSpec { segments: Some(2), ..spec(CardKind::Fur, 0.034, 15_000.0) }).unwrap();
    assert!(sparse_issue("coat", &lookup(coat.game.source_id).unwrap()).is_none());
    // Sparse cards on a large part are a look of their own (slice 24's furball): no warning.
    let big = grow_cards(&boxed(0.2, 0.2, 0.2, 0.1, "body"), &spec(CardKind::Fur, 0.02, 3000.0)).unwrap();
    let info = lookup(big.game.source_id).unwrap();
    assert!(info.coverage < 3.0 && info.part_radius > 0.03);
    assert!(sparse_issue("coat", &info).is_none());
}

#[test]
fn a_lattice_moves_cards_as_cards_and_other_deformers_refuse_them() {
    use crate::deform::{deform_part, inflate, Falloff, Lattice, PointPick};
    let root = boxed(0.04, 0.04, 0.04, 0.3, "root");
    let hair = grow_cards(&root, &CardSpec { name: Some("plume".into()), ..spec(CardKind::Hair, 0.06, 20_000.0) }).unwrap();
    let before = mesh_of(&hair);
    let lat = Lattice::around(hair.bounds(), [2, 2, 2]).unwrap().moved(&PointPick::Named("top".into()), Vec3::new(0.03, 0.0, 0.0)).unwrap();
    let bent = deform_part(&hair, &lat).unwrap();
    let after = mesh_of(&bent);
    // Still cards: the strand material, the same count, the same UVs.
    assert!(is_card_mesh(&after));
    assert_eq!(card_count(&after), card_count(&before));
    assert!(before.triangles.iter().zip(&after.triangles).all(|(a, b)| a.uv == b.uv));
    // Each card moved as a whole (no stretching): lengths kept, and cards high up moved further.
    let segs = CardKind::Hair.default_segments();
    let (rb, ra) = (roots_and_tips(&before, segs), roots_and_tips(&after, segs));
    for ((r0, t0), (r1, t1)) in rb.iter().zip(&ra) {
        assert!((t0.sub(*r0).length() - t1.sub(*r1).length()).abs() < 1e-9);
    }
    let moved_high = rb.iter().zip(&ra).filter(|(b, _)| b.0.y > 0.335).map(|(b, a)| a.0.x - b.0.x).sum::<f64>();
    assert!(moved_high > 0.0);
    // The bent part keeps its record (what it grew from).
    assert_eq!(lookup(bent.game.source_id).and_then(|i| i.source).as_deref(), Some("root"));
    // Reshaping deformers refuse cards, naming the part and what works.
    let e = inflate(&hair, 0.01, None, 0.0, Falloff::Smooth).unwrap_err();
    assert!(e.contains("plume") && e.contains("groom(along="), "{e}");
}
