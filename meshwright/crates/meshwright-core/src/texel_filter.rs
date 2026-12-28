//! Slice 32b: the bake's texel size, so a base recipe can keep its finest detail at two texels or
//! more. Brushed metal's 3 mm streaks sampled every 5 mm (a wall at room density) aliased into
//! broad, random bands; filtered, they widen to two texels and fade as they would on screen.

use std::cell::Cell;

thread_local! {
    static TEXEL_M: Cell<f64> = const { Cell::new(0.0) };
}

/// Set the texel size (metres) for base sampling on this thread; 0 turns the filter off.
pub fn set_texel_m(texel_m: f64) {
    TEXEL_M.with(|t| t.set(if texel_m.is_finite() && texel_m > 0.0 { texel_m } else { 0.0 }));
}

/// The texel size set on this thread (0 when no bake set it).
pub fn texel_m() -> f64 {
    TEXEL_M.with(|t| t.get())
}

/// A threshold's soft width in a bake: at least half the change its input makes over a texel
/// (an input with detail `feature_m` changes by about one over that distance), so a thresholded
/// boundary is antialiased instead of stepping a whole texel at a time.
pub fn threshold_soft(soft: f64, feature_m: Option<f64>) -> f64 {
    let t = texel_m();
    match feature_m {
        Some(f) if t > 0.0 && f > 0.0 => soft.max((0.5 * t / f).min(0.25)),
        _ => soft,
    }
}

/// A feature `feature_m` wide drawn at no less than two texels, and the amplitude it keeps
/// (detail finer than a texel averages toward its mean).
pub fn band_limit(feature_m: f64) -> (f64, f64) {
    let t = texel_m();
    let min = 2.0 * t;
    if t <= 0.0 || feature_m >= min {
        (feature_m, 1.0)
    } else {
        (min, (feature_m / min).sqrt())
    }
}
