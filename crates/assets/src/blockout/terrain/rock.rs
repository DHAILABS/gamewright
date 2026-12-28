//! A visual treatment of steep, closed ground. No change to travel or solids.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rock {
    pub skin: bool,
    pub ledge: f32,
    pub joints: f32,
    pub dip: f32,
    pub roughness: f32,
}

impl Default for Rock {
    fn default() -> Self {
        Self {
            skin: false,
            ledge: 6.,
            joints: 30.,
            dip: 4.,
            roughness: 1.,
        }
    }
}

impl Rock {
    pub(super) fn validate(self) -> Result<(), String> {
        if !(self.ledge.is_finite() && self.ledge > 0. && self.ledge.recip().is_finite()) {
            return Err("terrain.rock.ledge must be positive and finite in metres".into());
        }
        if !self.joints.is_finite() {
            return Err("terrain.rock.joints must be a finite bearing in degrees".into());
        }
        if !self.dip.is_finite() || self.dip.abs() >= 90. {
            return Err("terrain.rock.dip must be strictly between -90 and 90 degrees".into());
        }
        if !(0.0..=2.0).contains(&self.roughness) {
            return Err("terrain.rock.roughness must be in 0..=2".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::blockout::Plan;
    use serde_json::json;

    #[test]
    fn rock_recipe() {
        let mut src = json!({"version":1,"unit":1,"palette":{"slate":[0.1,0.1,0.1]},
            "terrain":{"file":"land","materials":["slate"]},"steps":[]});
        let plan: Plan = serde_json::from_value(src.clone()).unwrap();
        assert!(plan.build().is_ok());
        assert!(
            serde_json::to_value(plan).unwrap()["terrain"]
                .get("rock")
                .is_none()
        );
        src["terrain"]["rock"] = json!({"skin":true,"joints":-30,"dip":-4,"roughness":2});
        let plan: Plan = serde_json::from_value(src.clone()).unwrap();
        assert!(plan.build().is_ok());
        assert_eq!(plan.terrain.unwrap().rock.unwrap().ledge, 6.);
        for (key, value) in [
            ("ledge", 0.),
            ("dip", 90.),
            ("roughness", -0.1),
            ("roughness", 2.01),
        ] {
            src["terrain"]["rock"] = json!({key:value});
            let plan: Plan = serde_json::from_value(src.clone()).unwrap();
            assert!(plan.build().unwrap_err().contains(key));
        }
        src["terrain"]["rock"] = json!({"joint":30});
        assert!(serde_json::from_value::<Plan>(src).is_err());
    }
}
