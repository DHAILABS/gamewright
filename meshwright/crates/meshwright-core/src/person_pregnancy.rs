//! Local abdominal displacement in the female table's bind coordinates.
use super::{body_data, cached_subdiv_topo, stature_of, CachedSubdivTopo, PersonSex, Vec3};
use std::sync::OnceLock;

// The two crotch patches have different subdivision stencils near the
// pelvis. Sample one reference per detail and transfer by _BODY_POINT,
// so shared fitting samples get identical displacements on both bodies.
fn reference(level: usize) -> &'static [Vec3] {
    static TABLE: [OnceLock<Vec<Vec3>>; 3] = [const { OnceLock::new() }; 3];
    TABLE[level].get_or_init(|| {
        let topo = cached_subdiv_topo(PersonSex::Female, false, level);
        let mut coords = vec![Vec3::ZERO; topo.body_point_count];
        let data = body_data();
        let mut base_v = data.female.base_verts.clone();
        let mut base_j = data.female.base_joints.clone();
        let empty_regions = std::collections::BTreeMap::new();
        let _ = crate::person_head::apply_head_cage_surgery(
            &mut base_v,
            &mut base_j,
            data,
            PersonSex::Female,
            &crate::person_rules::LeverValues::default(),
            false,
            &empty_regions,
        );
        let samples = topo.subdivide_positions(&base_v);
        for (&id, p) in topo.body_point_ids.iter().zip(samples) {
            if let Some(q) = coords.get_mut(id as usize) {
                *q = p;
            }
        }
        coords
    })
}

fn ease(t: f64) -> f64 {
    let x = t.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// The lower and upper arcs meet at the crown. Their corrections
// carry a squared factor at each end, keeping the tangent continuous
// through the join and easing into the ribs and the pubic line.
fn term_profile(u: f64) -> f64 {
    const PEAK: f64 = 0.678;
    if u < PEAK {
        let t = u / PEAK;
        let curve = 1.1 + 7.7 * (1. - t).powi(2);
        ease(t) + curve * (t * (1. - t)).powi(2)
    } else {
        let t = (1. - u) / (1. - PEAK);
        let shoulder = 1. + (55. * t.powi(3) - 3.75 * ease(t / 0.22)) * (1. - t).powi(2);
        ease(t) + shoulder * (t * (1. - t)).powi(2)
    }
}

/// Return the maximum additional projection. Sampling the same reference
/// cage through the actual subdivision stencils keeps the boundary below
/// the bust and above the legs even on a heavy, hunched or short torso.
pub(super) fn shape(points: &mut [Vec3], topo: &CachedSubdivTopo, amount: f64) -> f64 {
    if amount == 0. {
        return 0.;
    }
    let reference = reference(topo.steps.len());
    let scale = stature_of(points) / stature_of(&body_data().female.base_verts);
    // The navel survives as cage point 832 at every detail. Use its
    // actual limit height, since the coarse and refined rows differ.
    let navel_y = reference[topo.body_point_ids[832] as usize].y;
    let late = ease((amount - 0.60) / 0.40);
    let dimple = 0.009 * ease(amount / 0.24) * (1. - 0.60 * ease((amount - 0.72) / 0.28));
    let mut projection: f64 = 0.;
    let growth = amount * (0.65 + 0.35 * amount);
    for (p, &id) in points.iter_mut().zip(&topo.body_point_ids) {
        let Some(q) = reference.get(id as usize) else {
            continue;
        };
        // In the source table the pelvis is at 14 mm, the lower ribs
        // at 288 mm. Raise the lower boundary towards the hip creases.
        let bottom = 0.018 - 0.006 * late + 0.025 * ease(q.x.abs() / 0.14);
        let top = 0.278 + 0.008 * late;
        if q.y <= bottom || q.y >= top || q.x.abs() > 0.20 {
            continue;
        }
        let u = (q.y - bottom) / (top - bottom);
        let arc = 4. * u * (1. - u);
        let front = ease((q.z + 0.009) / 0.127);
        let side = ease(q.x.abs() / 0.14);
        let early = arc * (1.48 - 0.48 * arc) * front * (1. - 0.32 * side);
        // Use a smooth transverse arc across the full dome, with
        // a depth mask only where it blends into the sides.
        let span = (1. - (q.x / 0.198).powi(2)).max(0.).powi(2);
        let term = term_profile(u) * span * ease((q.z + 0.014) / 0.101);
        let belly = early + late * (term - early);
        let radius2 = (q.x / 0.010).powi(2) + ((q.y - navel_y) / 0.014).powi(2);
        let navel = dimple * front * (-radius2).exp();
        let lumbar = 0.009 * ease((0.035 - q.z) / 0.11) * arc;
        let dz = scale * (growth * (0.131 * belly + lumbar) - navel);
        p.x += scale * growth * arc * q.x * 0.021;
        p.y -= scale * growth * belly * 0.019;
        p.z += dz;
        projection = projection.max(dz);
    }
    projection
}
