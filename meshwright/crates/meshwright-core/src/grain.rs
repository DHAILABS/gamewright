//! Slice 9c: `mw.image(..., grain="along")`.
//!
//! An image's grain is its width (u) axis, as for wood. Tubes, lofts, sweeps, lathes, rods and
//! cylinders unroll their surface with u around and v along the path, so on those parts the
//! grain runs along the path when the image is turned a quarter turn. Other parts use the wood
//! projection (grain along the part's longest axis), through `ImageSpec::is_wood_aligned`.

use crate::scene::PartMesh;

/// Turn `grain="along"` images a quarter turn on parts whose UVs run around and along a path.
pub fn settle_grain_along(mesh: &mut PartMesh) {
    if mesh.curved_info.is_empty() {
        return;
    }
    for mat in &mut mesh.materials {
        if let Some(img) = mat.image_base.as_mut() {
            if img.grain_along {
                img.rotate_deg += 90.0;
                img.grain_along = false;
            }
        }
    }
}
