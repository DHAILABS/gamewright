//! Slice 11b: round parts in the toon style get enough sides for smooth outlines.
//!
//! A cylinder, lathe, rod, tube or loft made without `sides=` used 8 sides unless the asset set
//! `detail=`: in the toon style its outline showed every facet (an octagonal plinth, a lumpy
//! finial), and its faces, 45 degrees apart, were too far apart for the 40 degree smoothing
//! crease, so its cel bands followed the facets too. In toon, such a part now gets a side count
//! from its size relative to the whole asset (its viewing distance): enough that a facet bulges
//! less than about half a pixel from the true circle in a full-size view, 12 to 32 sides, a
//! multiple of 4. Explicit `sides=` and the asset's `detail=` still win; lofts keep theirs.

use crate::scene::{Part, Primitive};

/// Fewest and most sides the toon style gives a round part made without `sides=`.
pub const TOON_MIN_SIDES: usize = 12;
pub const TOON_MAX_SIDES: usize = 32;

/// Sides for a circle of radius `r` in an asset of bounding radius `asset_r`: a facet's sagitta
/// `r (1 - cos(pi / n))` stays under 0.12% of the asset's radius (about half a pixel when the
/// asset fills a 1024-pixel view).
pub fn toon_sides_for(r: f64, asset_r: f64) -> usize {
    if !(r.is_finite() && asset_r.is_finite()) || r <= 0.0 || asset_r <= 0.0 {
        return TOON_MIN_SIDES;
    }
    let tol = 0.0012 * asset_r;
    let n = std::f64::consts::PI / (2.0 * tol / r).sqrt().min(1.0);
    let n = (n.ceil() as usize).clamp(TOON_MIN_SIDES, TOON_MAX_SIDES);
    n.div_ceil(4) * 4
}

/// Half the middle of the three box sizes: the radius of a round part whatever its axis.
fn round_radius(part: &Part) -> f64 {
    let b = part.bounds();
    let mut d = [b.max.x - b.min.x, b.max.y - b.min.y, b.max.z - b.min.z];
    d.sort_by(|a, b| a.total_cmp(b));
    0.5 * d[1]
}

/// A copy of `part` with its sides chosen for the toon style, or `None` when the part has
/// explicit sides or is not round.
pub fn toon_auto_sides(part: &Part, asset_r: f64) -> Option<Part> {
    let r = match &part.primitive {
        Primitive::Lathe { sides: None, .. } => round_radius(part),
        Primitive::Rod { sides: None, radius, .. } => *radius,
        Primitive::Tube { sides: None, radii, .. } => radii.iter().copied().fold(0.0_f64, f64::max),
        // Lofts keep their sides: their rings are built when made and they carry skins.
        _ => return None,
    };
    let n = toon_sides_for(r, asset_r);
    if n <= 8 {
        return None;
    }
    let mut out = part.clone();
    match &mut out.primitive {
        Primitive::Lathe { sides, .. } | Primitive::Rod { sides, .. } | Primitive::Tube { sides, .. } => {
            *sides = Some(n)
        }
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toon_sides_grow_with_relative_size() {
        assert_eq!(toon_sides_for(0.01, 1.0), 12);
        let mid = toon_sides_for(0.05, 0.8);
        assert!((12..=20).contains(&mid), "{mid}");
        assert_eq!(toon_sides_for(0.3, 0.8), 32);
        assert_eq!(toon_sides_for(0.05, 0.8) % 4, 0);
    }
}
