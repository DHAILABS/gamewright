//! Render-only interpolation of ordered authoritative positions.
//! Keep decisions and outgoing commands on the original simulation state.
#[derive(Debug, Clone, Copy)]
pub struct Track<const D: usize> {
    from: [f32; D],
    to: [f32; D],
    last: (u64, i64),
    duration: f32,
    age: f32,
}
impl<const D: usize> Track<D> {
    pub fn new(sequence: u64, time_ms: i64, point: [f32; D]) -> Option<Self> {
        point.iter().all(|v| v.is_finite()).then_some(Self {
            last: (sequence, time_ms),
            from: point,
            to: point,
            duration: 0.,
            age: 0.,
        })
    }
    pub fn point(&self) -> [f32; D] {
        if self.age >= self.duration {
            return self.to;
        }
        let t = self.age / self.duration;
        std::array::from_fn(|i| self.from[i] * (1. - t) + self.to[i] * t)
    }
    pub fn target(&self) -> [f32; D] {
        self.to
    }
    /// Retarget from the currently displayed position on an early update.
    /// Snap to the truth on a teleport, clock reset or long outage.
    pub fn push(
        &mut self,
        sequence: u64,
        time_ms: i64,
        point: [f32; D],
        max_distance: f32,
        max_seconds: f32,
    ) -> bool {
        if sequence <= self.last.0 || !point.iter().all(|v| v.is_finite()) {
            return false;
        }
        let dt = time_ms.saturating_sub(self.last.1) as f32 * 0.001;
        self.last = (sequence, time_ms);
        if self.to == point && (0.0..=1.).contains(&dt) {
            return true;
        }
        let from = self.point();
        let distance = from
            .iter()
            .zip(point)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            .sqrt();
        self.duration =
            if dt > 0. && dt <= 1. && distance <= max_distance && max_seconds.is_finite() {
                dt.min(max_seconds.max(0.))
            } else {
                0.
            };
        self.age = 0.;
        self.from = from;
        self.to = point;
        true
    }
    pub fn advance(&mut self, seconds: f32) -> [f32; D] {
        if seconds.is_finite() && seconds > 0. {
            self.age = (self.age + seconds).min(self.duration);
        }
        self.point()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jitter_does_not_restart_lerp_or_predict_ahead() {
        let mut t = Track::new(2, 100, [0., 0.]).unwrap();
        assert!(t.push(3, 200, [1., 0.], 3., 0.2));
        assert!((t.advance(0.05)[0] - 0.5).abs() < 1e-5);
        assert!(!t.push(2, 215, [5., 5.], 3., 0.2));
        assert!(t.push(4, 250, [1., 0.], 3., 0.2));
        assert_eq!(t.advance(0.05), [1., 0.]);
        assert_eq!(t.advance(10.), [1., 0.]);
        assert!(t.push(5, 350, [1., 2.], 3., 0.2));
        let p = t.advance(0.03);
        t.push(6, 420, [1., 3.], 3., 0.2);
        assert_eq!(t.point(), p);
        assert_eq!(t.advance(1.), [1., 3.]);
    }
    #[test]
    fn teleports_clock_reset_and_invalid_data() {
        let mut t = Track::new(1, 0, [0.]).unwrap();
        t.push(2, 100, [60.], 2., 0.2);
        assert_eq!(t.point(), [60.]);
        t.push(3, 5, [61.], 2., 0.2);
        assert_eq!(t.point(), [61.]);
        assert!(!t.push(4, 105, [f32::NAN], 2., 0.2));
        t.push(4, 3000, [62.], 2., 0.2);
        assert_eq!(t.point(), [62.]);
    }
}
