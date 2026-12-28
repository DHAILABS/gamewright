//! Slice 34 (finding 3.1): `outline_gap` names the least outline width likely to pass, in metres.
//!
//! The toon sheet's views are 512 px tiles framing the asset (`SceneFrame`, margin 1.12). An outline
//! hull shows a gap where it is thinner than a pixel or two on screen; on the carousel's 2 m mushroom
//! house 0.007 m warned and 0.009 m passed, about 1.6 px. The advice is the larger of 1.6 px and a
//! quarter more than the width now drawn, rounded up to the millimetre.

use crate::scene::SceneMesh;

/// The least outline width (metres) to try, given the width now drawn.
pub(crate) fn least_outline_width(scene: &SceneMesh, now_m: f64) -> f64 {
    let (w, h, d) = scene.bounds.size();
    let diag = (w * w + h * h + d * d).sqrt().max(1e-3);
    let metres_per_px = diag * 1.12 / 512.0;
    let want = (1.6 * metres_per_px).max(now_m * 1.25);
    (want * 1000.0).ceil() / 1000.0
}

#[cfg(test)]
mod tests {
    #[test]
    fn rounds_up_to_the_millimetre() {
        let v: f64 = 0.0087;
        assert_eq!((v * 1000.0).ceil() / 1000.0, 0.009);
    }
}
