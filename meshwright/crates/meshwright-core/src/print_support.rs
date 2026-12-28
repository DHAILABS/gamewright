//! Slice 29b (print shop): a rough estimate of the support a print needs, for the quote.
//!
//! Method (stated in the report): every face of the finished solid that looks down more steeply
//! than 45 degrees and is not on the build plate needs support. A column stands under it, from the
//! face down to whatever is below (the solid itself, found by a ray, or the build plate). The
//! columns' volume is `projected area x height`; the quote takes a fraction of it (the offer's
//! `support_fill`, a lattice is mostly air) as support material.

use serde_json::{json, Value};

use crate::print::{round_to, SolidObject};
use crate::print_checks::Bvh;
use crate::print_solid::{cross3, len3, sub3};

/// Overhang area and the volume of the columns under it, over all objects.
pub struct SupportEstimate {
    pub overhang_area_mm2: f64,
    /// Area projected onto the build plate.
    pub projected_area_mm2: f64,
    pub column_volume_mm3: f64,
    /// Lowest point of the supported faces' columns that stand on the solid itself, not the plate.
    pub on_model_area_mm2: f64,
}

pub fn estimate(objects: &[SolidObject]) -> SupportEstimate {
    let mut est = SupportEstimate {
        overhang_area_mm2: 0.0,
        projected_area_mm2: 0.0,
        column_volume_mm3: 0.0,
        on_model_area_mm2: 0.0,
    };
    for o in objects {
        let tris: Vec<[[f64; 3]; 3]> = o
            .tris
            .iter()
            .map(|t| [o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]])
            .collect();
        if tris.is_empty() {
            continue;
        }
        let zmin = o.verts.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
        let bvh = Bvh::new(tris.clone(), vec![0; tris.len()]);
        let eps = o.cell_mm * 1e-3;
        for (ti, t) in tris.iter().enumerate() {
            let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
            let a2 = len3(n);
            if a2 <= 0.0 {
                continue;
            }
            let nz = n[2] / a2;
            let c = [
                (t[0][0] + t[1][0] + t[2][0]) / 3.0,
                (t[0][1] + t[1][1] + t[2][1]) / 3.0,
                (t[0][2] + t[1][2] + t[2][2]) / 3.0,
            ];
            // The same rule as the overhang check: steeper than 45 degrees, off the plate.
            if nz >= -std::f64::consts::FRAC_1_SQRT_2 || c[2] <= zmin + 2.0 * o.cell_mm {
                continue;
            }
            let area = 0.5 * a2;
            let proj = area * (-nz);
            let down = bvh.ray(c, [0.0, 0.0, -1.0], eps, f64::INFINITY, ti as u32, u32::MAX);
            let height = match down {
                Some((d, _)) => {
                    est.on_model_area_mm2 += area;
                    d
                }
                None => c[2] - zmin,
            };
            est.overhang_area_mm2 += area;
            est.projected_area_mm2 += proj;
            est.column_volume_mm3 += proj * height.max(0.0);
        }
    }
    est
}

impl SupportEstimate {
    pub fn to_json(&self) -> Value {
        json!({
            "overhang_area_mm2": round_to(self.overhang_area_mm2, 3),
            "projected_area_mm2": round_to(self.projected_area_mm2, 3),
            "column_volume_mm3": round_to(self.column_volume_mm3, 3),
            "on_model_area_mm2": round_to(self.on_model_area_mm2, 3),
            "method": "faces looking down more than 45 degrees, off the build plate, each with a column down to the solid below or the plate: projected area x height; the quote counts the offer's support_fill of that volume as material",
        })
    }
}
