//! Eight adjacent districts in two rows. Advance once per simulated second.
//! Fire spreads only across intact edges. Soaked fuel does not reignite.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fire {
    age: [u8; 8],
    wet: u8,
}

impl Default for Fire {
    fn default() -> Self {
        Self {
            age: [1, 0, 0, 0, 1, 0, 0, 0],
            wet: 0,
        }
    }
}
impl Fire {
    pub fn valid(&self) -> bool {
        self.age
            .iter()
            .enumerate()
            .all(|(i, &v)| v <= 50 && (v == 0 || self.wet & (1 << i) == 0))
    }
    pub fn douse(&mut self, i: usize) -> bool {
        if i >= 8 || self.age[i] >= 50 {
            return false;
        }
        self.wet |= 1 << i;
        self.age[i] = 0;
        true
    }
    pub fn collapsed(&self, i: usize) -> bool {
        self.age.get(i) == Some(&50)
    }
    pub fn burning(&self, i: usize) -> bool {
        self.age.get(i).is_some_and(|v| (1..50).contains(v))
    }
    pub fn saved(&self) -> u32 {
        self.wet.count_ones()
    }
    pub fn advance(&mut self) {
        let before = self.age;
        for i in 0..8 {
            if self.burning(i) {
                self.age[i] += 1;
            } else if i % 4 != 0
                && self.wet & (1 << i) == 0
                && before[i] == 0
                && (12..50).contains(&before[i - 1])
            {
                self.age[i] = 1;
            }
        }
    }
}

#[test]
fn firebreak_is_permanent() {
    let mut f = Fire::default();
    for _ in 0..15 {
        f.advance();
    }
    assert!(f.burning(1) && !f.burning(2));
    assert!(f.douse(1));
    for _ in 0..90 {
        f.advance();
    }
    assert!(f.collapsed(0) && !f.collapsed(2) && f.collapsed(7));
    assert!(!f.douse(7));
}
