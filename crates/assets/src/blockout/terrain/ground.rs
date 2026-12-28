//! Optional zone surface variation and baked contact shade.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GroundVary {
    pub cell: f32,
    pub turn: f32,
    pub blend: f32,
}

impl Default for GroundVary {
    fn default() -> Self {
        Self {
            cell: 4.,
            turn: 1.,
            blend: 0.25,
        }
    }
}

impl GroundVary {
    pub(super) fn validate(self) -> Result<(), String> {
        if !(1.0..=32.0).contains(&self.cell) {
            return Err("terrain.vary.cell must be in 1..=32 metres".into());
        }
        if !(0.0..=1.0).contains(&self.turn) {
            return Err("terrain.vary.turn must be in 0..=1".into());
        }
        if !(0.05..=0.5).contains(&self.blend) {
            return Err("terrain.vary.blend must be in 0.05..=0.5".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Contact {
    pub strength: f32,
    pub reach: f32,
    pub cover: f32,
}

impl Default for Contact {
    fn default() -> Self {
        Self {
            strength: 0.6,
            reach: 1.3,
            cover: 0.4,
        }
    }
}

impl Contact {
    pub(super) fn validate(self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.strength) {
            return Err("terrain.contact.strength must be in 0..=1".into());
        }
        if !self.reach.is_finite() || self.reach <= 0. {
            return Err("terrain.contact.reach must be positive and finite".into());
        }
        if !(0.0..=1.0).contains(&self.cover) {
            return Err("terrain.contact.cover must be in 0..=1".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockout::Plan;
    use serde_json::json;

    #[test]
    fn ground_keys() {
        let mut src = json!({"version":1,"unit":1,"palette":{"peat":[0.1,0.1,0.1]},
            "terrain":{"file":"land","materials":["peat"]},"steps":[]});
        let plan: Plan = serde_json::from_value(src.clone()).unwrap();
        let saved = serde_json::to_value(plan).unwrap();
        for key in ["vary", "contact"] {
            assert!(saved["terrain"].get(key).is_none());
            src["terrain"][key] = json!({"typo":1});
            assert!(serde_json::from_value::<Plan>(src.clone()).is_err());
            src["terrain"][key] = json!({});
        }
        let plan: Plan = serde_json::from_value(src.clone()).unwrap();
        assert!(plan.build().is_ok());
        let t = plan.terrain.unwrap();
        assert_eq!(t.vary, Some(GroundVary::default()));
        assert_eq!(t.contact, Some(Contact::default()));
        for (key, field, value) in [
            ("vary", "cell", 0.99),
            ("vary", "cell", 32.01),
            ("vary", "turn", -0.1),
            ("vary", "turn", 1.01),
            ("vary", "blend", 0.049),
            ("vary", "blend", 0.51),
            ("contact", "strength", 1.01),
            ("contact", "cover", -0.01),
            ("contact", "reach", 0.),
        ] {
            let mut bad = src.clone();
            bad["terrain"][key][field] = json!(value);
            let plan: Plan = serde_json::from_value(bad).unwrap();
            assert!(plan.build().unwrap_err().contains(field));
        }
    }
}
