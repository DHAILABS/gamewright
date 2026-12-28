//! Slice 9c: `uv_stretch` measured the way the eye sees it.
//!
//! The worst single triangle is a poor guide on lofts, tapered tubes and bevelled boxes: a loft's
//! cylindrical unwrap squeezes and lengthens the few rings where it closes towards its ends (the
//! back of a skull, the top of a shin), much as any sphere's poles, and a stone or bone texture on
//! that small band reads as it should in every render. Stretch shows when it covers a fair share
//! of a part: a twisted post, a bent board, a chart that came out sheared all over. So a part warns
//! when more than `UV_STRETCH_VISIBLE_SHARE` of its measured surface is stretched past
//! `UV_STRETCH_LIMIT`, or when any triangle is stretched past `UV_STRETCH_BROKEN` (an unwrap gone
//! wrong somewhere, however small). Per-part `uv_stretch` in the report stays the worst triangle.

use crate::scene::SceneMesh;

/// Stretch past which a triangle counts as stretched.
pub const UV_STRETCH_LIMIT: f64 = 1.5;
/// Share of a part's measured surface that must be stretched for the eye to see it.
pub const UV_STRETCH_VISIBLE_SHARE: f64 = 0.20;
/// Stretch past which one triangle alone is a broken unwrap.
pub const UV_STRETCH_BROKEN: f64 = 4.0;

/// Per part: the share of the measured surface stretched past the limit, and the worst stretch.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VisibleStretch {
    pub share_over: f64,
    pub max: f64,
}

impl VisibleStretch {
    /// Whether this part's stretch is one the eye sees.
    pub fn warns(&self) -> bool {
        self.max > UV_STRETCH_BROKEN || (self.max > UV_STRETCH_LIMIT && self.share_over > UV_STRETCH_VISIBLE_SHARE)
    }
}

/// The stretch of one triangle (world positions, world-metre chart UVs), as in the atlas metrics:
/// the larger of the shape distortion and the scale change; `None` for slivers the metrics skip.
pub fn triangle_stretch(v: [crate::math::Vec3; 3], uv: [[f64; 2]; 3]) -> Option<(f64, f64)> {
    let dp1 = v[1].sub(v[0]);
    let dp2 = v[2].sub(v[0]);
    let world_area = 0.5 * dp1.cross(dp2).length();
    let du1 = uv[1][0] - uv[0][0];
    let dv1 = uv[1][1] - uv[0][1];
    let du2 = uv[2][0] - uv[0][0];
    let dv2 = uv[2][1] - uv[0][1];
    let det = du1 * dv2 - dv1 * du2;
    if world_area < 1.5e-4 || det.abs() < 1e-10 {
        return None;
    }
    let inv_det = 1.0 / det;
    let dp_du = dp1.scale(dv2 * inv_det).sub(dp2.scale(dv1 * inv_det));
    let dp_dv = dp2.scale(du1 * inv_det).sub(dp1.scale(du2 * inv_det));
    let a = dp_du.length_sq();
    let b = dp_du.dot(dp_dv);
    let c = dp_dv.length_sq();
    let trace = a + c;
    let disc = ((a - c) * (a - c) + 4.0 * b * b).sqrt();
    let s_max = (0.5 * (trace + disc)).max(1e-12).sqrt();
    let s_min = (0.5 * (trace - disc)).max(1e-12).sqrt();
    let stretch = (s_max / s_min).max(s_max.max(1.0 / s_min.max(1e-6)));
    Some((stretch, world_area))
}

/// Visible stretch of every part from its world-metre chart UVs (same triangles as the metrics).
pub fn compute_visible_stretch(scene: &SceneMesh, world_chart_uvs: &[Vec<[[f64; 2]; 3]>]) -> Vec<VisibleStretch> {
    let mut out = Vec::with_capacity(scene.meshes.len());
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let skip_buried = pm.bounds.max.y > 0.0 && pm.bounds.min.y < crate::unwrap::BURIED_Y_THRESHOLD;
        let mut total = 0.0_f64;
        let mut over = 0.0_f64;
        let mut max = 1.0_f64;
        // Slice 24: cards share their strand cells by design (no stretch of their own).
        let is_cards = crate::cards::is_card_mesh(pm);
        for (ti, tri) in pm.triangles.iter().enumerate() {
            if is_cards {
                break;
            }
            if skip_buried && crate::unwrap::is_triangle_buried(tri) {
                continue;
            }
            let Some(uv) = world_chart_uvs.get(mi).and_then(|u| u.get(ti)) else {
                continue;
            };
            if let Some((s, area)) = triangle_stretch(tri.v, *uv) {
                total += area;
                if s > UV_STRETCH_LIMIT {
                    over += area;
                }
                max = max.max(s);
            }
        }
        out.push(VisibleStretch {
            share_over: if total > 0.0 { over / total } else { 0.0 },
            max,
        });
    }
    out
}

/// The `uv_stretch` warning text for a part the eye sees stretched.
pub fn uv_stretch_message(part: &str, vs: &VisibleStretch, what: &str) -> String {
    format!(
        "Part '{}' has UV stretch/shear ratio {:.2}x (limit 1.50x) over {:.0}% of its surface, which can distort {}.",
        part,
        vs.max,
        vs.share_over * 100.0,
        what
    )
}
