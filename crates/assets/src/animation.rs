//! Shared time markers for skeletal clips and world timelines.
use serde::{Deserialize, Serialize};
pub mod tracks;

// Quantize at the same precision as std::time::Duration. Decimal clip lengths
// such as 0.1 must wrap exactly three times in a 0.3 second update.
fn nanos(time: f64) -> u128 {
    (time * 1e9).round() as u128
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub at: f64,
    pub event: String,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct Markers {
    duration: f64,
    keys: Vec<Marker>,
}
impl Markers {
    pub fn new(duration: f64, keys: Vec<Marker>) -> Result<Self, String> {
        let mut previous = 0.;
        if !duration.is_finite() || duration < 1e-9 {
            return Err("invalid marker duration".into());
        }
        for k in &keys {
            if k.event.is_empty() || !(k.at >= 1e-9 && k.at >= previous && k.at <= duration) {
                return Err(format!("invalid or out-of-order marker {}", k.event));
            }
            previous = k.at;
        }
        Ok(Self { duration, keys })
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    /// Report (start, end] in authored order. End markers belong to the closing cycle.
    /// Reject excessive catch-up before invoking the callback.
    pub fn crossed(
        &self,
        start: f64,
        delta: f64,
        repeat: bool,
        mut emit: impl FnMut(&Marker),
    ) -> Result<f64, String> {
        if !(start >= 0. && start <= self.duration && delta >= 0. && delta.is_finite()) {
            return Err("invalid marker interval".into());
        }
        let duration = nanos(self.duration);
        let start = nanos(start);
        let end = start
            .checked_add(nanos(delta))
            .ok_or("marker time overflow")?;
        let (loops, position) = if repeat {
            (end / duration, end % duration)
        } else {
            (0, end.min(duration))
        };
        let seconds = if position == duration {
            self.duration
        } else {
            position as f64 / 1e9
        };
        if self.keys.is_empty() || delta == 0. {
            return Ok(seconds);
        }
        if loops > 4096 {
            return Err("too many marker cycles in one tick".into());
        }
        let first = self.keys.partition_point(|k| nanos(k.at) <= start);
        let last = self.keys.partition_point(|k| nanos(k.at) <= position);
        let count = (loops as usize)
            .saturating_mul(self.keys.len())
            .saturating_add(last)
            .saturating_sub(first);
        if count > 65536 {
            return Err("too many markers in one tick".into());
        }
        for cycle in 0..=loops as usize {
            let lo = if cycle == 0 { first } else { 0 };
            let hi = if cycle == loops as usize {
                last
            } else {
                self.keys.len()
            };
            for m in &self.keys[lo..hi] {
                emit(m)
            }
        }
        Ok(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_wraps_preserve_ties_and_exact_boundaries() {
        let marker = |at, name: &str| Marker {
            at,
            event: name.into(),
            data: serde_json::Value::Null,
        };
        let track = Markers::new(
            0.1,
            vec![marker(0.05, "a"), marker(0.1, "b"), marker(0.1, "c")],
        )
        .unwrap();
        let mut events = String::new();
        let end = track
            .crossed(0., 0.3, true, |m| events.push_str(&m.event))
            .unwrap();
        assert_eq!(end, 0.);
        assert_eq!(events, "abcabcabc");
        events.clear();
        let end = track
            .crossed(0.05, 0.05, false, |m| events.push_str(&m.event))
            .unwrap();
        assert_eq!(events, "bc");
        assert_eq!(end, 0.1);
        assert_eq!(track.crossed(end, 1., false, |_| panic!()).unwrap(), end);
    }
}
