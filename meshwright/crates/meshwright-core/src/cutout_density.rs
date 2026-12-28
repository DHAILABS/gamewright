//! Slice 32b: `cutout_too_fine`. A cut-out pattern repeating in fewer than four texels cannot be
//! drawn: holes on a small part at room density bake into a grey smear (the web session's film).

use crate::atlas::AtlasLayout;
use crate::checks::{CheckOutput, ReportIssue};
use crate::scene::SceneMesh;
use crate::transparent::CutoutPattern;

/// Texels a pattern's repeat needs before its openings read as openings.
pub const MIN_TEXELS_PER_REPEAT: f64 = 4.0;

/// The pattern's shortest repeat in metres at `scale` (None for a custom outline, which spans the chart).
pub fn pattern_pitch_m(p: &CutoutPattern, scale: f64) -> Option<f64> {
    let s = scale.max(1e-3);
    match p {
        CutoutPattern::Holes => Some(0.024 * s),
        CutoutPattern::Slots => Some(0.020 * s),
        CutoutPattern::Grille => Some(0.028 * s),
        CutoutPattern::Lattice => Some(0.036 * s),
        _ => None,
    }
}

pub fn apply_cutout_density_check(check: &mut CheckOutput, scene: &SceneMesh, layout: &AtlasLayout) {
    for pm in &layout.part_metrics {
        let Some(mesh) = scene.meshes.get(pm.mesh_idx) else { continue };
        if !(pm.texel_density_ppm.is_finite() && pm.texel_density_ppm > 0.0) {
            continue;
        }
        let texel_m = 1.0 / pm.texel_density_ppm;
        let finest = mesh
            .materials
            .iter()
            .filter_map(|m| m.cutout.as_ref().and_then(|c| pattern_pitch_m(c, m.scale).map(|p| (p, c.kind_str(), m.scale))))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((pitch, name, scale)) = finest else { continue };
        let texels = pitch / texel_m;
        if texels < MIN_TEXELS_PER_REPEAT {
            let mut issue = ReportIssue::new(
                "cutout_too_fine",
                format!(
                    "Part '{}': cutout=\"{}\" repeats every {:.0} mm but the part's texels are {:.1} mm ({:.1} px/m), \
                     so its openings bake into a grey smear. Raise the material's scale= to at least {:.1}, \
                     give the part more texture (.texels(weight={:.1})) or the asset more (textures=), or model the openings.",
                    mesh.name,
                    name,
                    pitch * 1000.0,
                    texel_m * 1000.0,
                    pm.texel_density_ppm,
                    scale * MIN_TEXELS_PER_REPEAT / texels,
                    // Slice 35: the weight that would reach the density, from the part's own.
                    (mesh.texels.weight * MIN_TEXELS_PER_REPEAT / texels * 10.0).ceil() / 10.0,
                ),
            );
            issue.part = Some(mesh.name.clone());
            issue.texel_density_ppm = Some((pm.texel_density_ppm * 10000.0).round() / 10000.0);
            check.warnings.push(issue);
        }
    }
}
