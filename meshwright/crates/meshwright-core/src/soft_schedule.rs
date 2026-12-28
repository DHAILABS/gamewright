//! Slice 34 (finding 2.3): `settle(steps=N)` follows the same schedule as `steps="auto"`.
//!
//! Auto settling damps harder as it goes and stops once at rest. Before slice 34 a fixed `steps=N`
//! kept the light early damping for all N steps, so a cloth swung for ever: 300 to 1,500 steps all
//! ended `settle_incomplete` and stretched, and took up to 9 s, where auto settled in under 1 s. Now
//! `N` is the most steps to run: the auto schedule is squeezed into `N` when `N` is shorter than auto's
//! own length, kept as it is when longer, and settling stops at rest either way. Any `N` at least
//! auto's length gives exactly the auto result.

/// Auto's length for each kind of soft part.
pub fn auto_len(kind: crate::settle::SoftKind) -> usize {
    match kind {
        crate::settle::SoftKind::Cloth => 260,
        crate::settle::SoftKind::Rope => 240,
        crate::settle::SoftKind::Stuffed => 140,
    }
}

/// The point of the auto schedule that `step` stands for.
pub fn phase(step: usize, steps: Option<usize>, auto_len: usize) -> usize {
    match steps {
        Some(n) if n < auto_len => step * auto_len / n.max(1),
        _ => step,
    }
}

/// How many steps to run at most.
pub fn max_steps(steps: Option<usize>, auto_len: usize) -> usize {
    steps.unwrap_or(auto_len).max(1)
}

/// The `settle_incomplete` advice: what change helps.
pub fn advice(steps_run: usize, auto_len: usize) -> String {
    if steps_run < auto_len {
        format!("leave steps out (auto runs up to {auto_len} and stops at rest) or pass steps={auto_len} or more, or pin/support it")
    } else {
        format!("pass steps={} to let it settle longer, or pin/support it", steps_run * 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_steps_follow_auto_and_short_ones_squeeze_it() {
        assert_eq!(phase(100, None, 260), 100);
        assert_eq!(phase(100, Some(600), 260), 100);
        assert_eq!(phase(50, Some(130), 260), 100);
        assert_eq!(max_steps(None, 260), 260);
        assert_eq!(max_steps(Some(600), 260), 600);
        assert!(advice(100, 260).contains("leave steps out"));
        assert!(advice(600, 260).contains("steps=1200"));
    }
}
