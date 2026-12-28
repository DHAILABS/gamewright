//! Predict a draining, rechargeable resource between server samples.
//! Rates are integer points per second. Deadlines and updates use server ms.
#[derive(Clone, Copy, Debug)]
pub struct Rates {
    pub capacity: u32,
    pub drain: u32,
    pub recharge: u32,
    pub restart: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub milli: i64,
    pub at: i64,
    pub active: bool,
    pub depleted: bool,
}
pub struct Meter {
    rates: Rates,
    sample: Sample,
    last_server: Option<i64>,
}
impl Meter {
    pub fn full(rates: Rates, at: i64) -> Result<Self, &'static str> {
        if rates.drain == 0
            || rates.recharge == 0
            || rates.restart == 0
            || rates.restart > rates.capacity
        {
            return Err("invalid meter rates");
        }
        Ok(Self {
            rates,
            sample: Sample {
                milli: i64::from(rates.capacity) * 1000,
                at,
                active: false,
                depleted: false,
            },
            last_server: None,
        })
    }
    /// Compare timestamps against authoritative frames only. A correction
    /// can legitimately predate an input predicted on the client.
    pub fn observe(&mut self, value: Sample) -> bool {
        if self.last_server.is_some_and(|t| value.at < t)
            || value.milli < 0
            || value.milli > i64::from(self.rates.capacity) * 1000
            || (value.active && value.depleted)
        {
            return false;
        }
        self.last_server = Some(value.at);
        self.sample = value;
        true
    }
    pub fn fraction(&self, at: i64) -> f32 {
        self.at(at).milli as f32 / (self.rates.capacity as f32 * 1000.)
    }
    pub fn at(&self, now: i64) -> Sample {
        let mut s = self.sample;
        let now = now.max(s.at);
        let mut elapsed = now.saturating_sub(s.at);
        if s.active {
            let rate = i64::from(self.rates.drain);
            let duration = (s.milli + rate - 1) / rate;
            if elapsed < duration {
                s.milli -= elapsed * rate;
                s.at = now;
                return s;
            }
            elapsed -= duration;
            s.active = false;
            s.depleted = true;
            s.milli = 0
        }
        let gain = elapsed.saturating_mul(i64::from(self.rates.recharge));
        s.milli = s
            .milli
            .saturating_add(gain)
            .min(i64::from(self.rates.capacity) * 1000);
        s.depleted &= s.milli < i64::from(self.rates.restart) * 1000;
        s.at = now;
        s
    }
    /// Only emit a change when a request is needed. Natural exhaustion
    /// already stops consumption on the server.
    pub fn request(&mut self, at: i64, want: bool) -> Option<bool> {
        let mut s = self.at(at);
        let desired = want && !s.depleted;
        let change = (desired != s.active).then_some(desired);
        s.active = desired;
        self.sample = s;
        change
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn full() -> Meter {
        Meter::full(
            Rates {
                capacity: 100,
                drain: 10,
                recharge: 8,
                restart: 25,
            },
            0,
        )
        .unwrap()
    }
    #[test]
    fn sparse_and_dense_updates_match_at_recovery_boundary() {
        let mut a = full();
        let mut b = full();
        assert_eq!(a.request(0, true), Some(true));
        b.request(0, true);
        for t in 1..13125 {
            assert_eq!(a.request(t, true), None)
        }
        assert_eq!(a.at(13124), b.at(13124));
        assert_eq!(a.at(13124).milli, 24992);
        for m in [&mut a, &mut b] {
            assert_eq!(m.request(13125, true), Some(true));
            assert_eq!(m.at(13125).milli, 25000);
            assert_eq!(m.request(13126, false), Some(false));
            assert_eq!(m.request(13127, true), Some(true));
        }
    }
    #[test]
    fn correction_is_not_rejected_by_a_newer_prediction() {
        let mut m = full();
        m.request(3100, true);
        let s = Sample {
            at: 2899,
            milli: 11,
            active: true,
            depleted: false,
        };
        assert!(m.observe(s));
        assert_eq!(m.at(2900).milli, 1);
        assert_eq!(m.at(2901).milli, 0);
        assert_eq!(m.at(2902).milli, 8);
        assert!(!m.observe(Sample { at: 2800, ..s }));
        assert_eq!(m.fraction(i64::MAX), 1.);
        assert_eq!(m.at(i64::MIN), s);
    }
}
