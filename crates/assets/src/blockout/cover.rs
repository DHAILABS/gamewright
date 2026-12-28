//! Decorative terrain cover. Names stay in the plan, paths resolve at load.
use super::{Plan, Terrain};
use crate::zone_ground::Ground;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cover {
    #[serde(default)]
    pub seed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<String>,
    pub rules: Vec<CoverRule>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoverClass {
    #[default]
    Cover,
    Middle,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clumps {
    pub size: f32,
    pub fill: f32,
}

impl Default for Clumps {
    fn default() -> Self {
        Self {
            size: 12.,
            fill: 0.65,
        }
    }
}

fn slope() -> [f32; 2] {
    [0., 90.]
}
fn scale() -> [f32; 2] {
    [1., 1.]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverRule {
    pub id: String,
    #[serde(default)]
    pub class: CoverClass,
    pub models: BTreeMap<String, f32>,
    pub on: Vec<String>,
    #[serde(default = "slope")]
    pub slope: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<[f32; 2]>,
    pub density: f32,
    #[serde(default)]
    pub spacing: f32,
    #[serde(default)]
    pub clumps: Clumps,
    #[serde(default = "scale")]
    pub scale: [f32; 2],
    #[serde(default)]
    pub tilt: f32,
    #[serde(default)]
    pub tint: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two_sided: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_up: Option<f32>,
}

impl CoverRule {
    /// Preserve the original scatter material and LOD on untouched rules.
    pub fn plant_shading(&self) -> bool {
        self.root.is_some()
            || self.tip.is_some()
            || self.two_sided.is_some()
            || self.normal_up.is_some()
    }

    pub fn both_faces(&self) -> bool {
        self.two_sided.unwrap_or(self.class == CoverClass::Cover)
    }
}

#[derive(Debug, PartialEq)]
pub struct CoverData {
    pub spec: Cover,
    pub clear: Vec<u8>,
    pub masks: Vec<Option<PathBuf>>,
    pub materials: Vec<String>,
}

impl Cover {
    pub(super) fn validate(&self, plan: &Plan, terrain: &Terrain) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        if self.clear.as_ref().is_some_and(|p| p.trim().is_empty()) {
            return Err("terrain.cover.clear expected a file name".into());
        }
        for rule in &self.rules {
            let err = |why: &str| format!("terrain.cover rule {:?} {why}", rule.id);
            if rule.id.trim().is_empty() || !seen.insert(&rule.id) {
                return Err(err("needs a unique non-empty id"));
            }
            if rule.models.is_empty() || !rule.models.values().sum::<f32>().is_finite() {
                return Err(err("needs models with finite weights"));
            }
            for (name, &weight) in &rule.models {
                if !plan.models.contains_key(name) {
                    return Err(err(&format!("unknown model {name:?}")));
                }
                if weight <= 0. {
                    return Err(err("model weights must be positive"));
                }
            }
            if rule.on.is_empty() || rule.on.iter().any(|m| !terrain.materials.contains(m)) {
                return Err(err("on must list terrain material names"));
            }
            let ordered = |[a, b]: [f32; 2]| a.is_finite() && b.is_finite() && a <= b;
            if !ordered(rule.slope)
                || rule.slope[0] < 0.
                || rule.slope[1] > 90.
                || rule.height.is_some_and(|h| !ordered(h))
                || rule.water.is_some_and(|w| !ordered(w) || w[0] < 0.)
                || !ordered(rule.scale)
                || rule.scale[0] <= 0.
            {
                return Err(err("invalid slope, height, water or scale range"));
            }
            for (key, value) in [
                ("root", rule.root),
                ("tip", rule.tip),
                ("normal_up", rule.normal_up),
            ] {
                if value.is_some_and(|v| !(0.0..=1.).contains(&v)) {
                    return Err(err(&format!("{key} must be in 0–1")));
                }
            }
            if !(0.0..=64.).contains(&rule.density)
                || !rule.spacing.is_finite()
                || rule.spacing < 0.
                || !rule.clumps.size.is_finite()
                || rule.clumps.size <= 0.
                || !(0.0..=1.).contains(&rule.clumps.fill)
                || !(0.0..=1.).contains(&rule.tilt)
                || !(0.0..=1.).contains(&rule.tint)
                || rule.draw.is_some_and(|d| !d.is_finite() || d <= 0.)
                || rule.mask.as_ref().is_some_and(|p| p.trim().is_empty())
            {
                return Err(err(
                    "invalid density (0–64), spacing, clumps, tilt, tint, draw or mask",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn load(
        &self,
        dir: &Path,
        ground: &Ground,
        t: &Terrain,
        allow_missing_art: bool,
    ) -> Result<CoverData, String> {
        let mut clear = Vec::new();
        if let Some(file) = &self.clear {
            let n = ground.height_mm.len();
            File::open(dir.join(file))
                .and_then(|f| f.take((25 + n) as u64).read_to_end(&mut clear))
                .map_err(|e| format!("terrain.cover.clear {file}: {e}"))?;
            let word = |i| i32::from_le_bytes(clear[i..i + 4].try_into().unwrap());
            if clear.len() != 24 + n
                // EDDACLR1 is the mark of files written before Gamewright 0.3.
                || !matches!(&clear[..8], b"GWCLEAR1" | b"EDDACLR1")
                || [word(8), word(12)] != ground.origin
                || word(16) as usize != ground.width
                || word(20) as usize != ground.depth
                || clear[24..].iter().any(|&x| x > 1)
            {
                return Err(format!(
                    "terrain.cover.clear {file}: expected GWCLEAR1 matching ground with one 0 or 1 per cell"
                ));
            }
            clear.drain(..24);
        }
        let check = |file: &Path| -> Result<(), String> {
            // The renderer decodes the pixels. Check the PNG header here
            // too so the assets-only plan checker catches misaligned grids.
            let mut h = [0; 26];
            File::open(file)
                .and_then(|mut f| f.read_exact(&mut h))
                .map_err(|e| format!("terrain.cover mask {}: {e}", file.display()))?;
            let word = |i| u32::from_be_bytes(h[i..i + 4].try_into().unwrap()) as usize;
            if &h[..8] != b"\x89PNG\r\n\x1a\n"
                || &h[12..16] != b"IHDR"
                || word(16) != ground.width
                || word(20) != ground.depth
                || h[24..] != [8, 0]
            {
                return Err(format!(
                    "terrain.cover mask {}: expected 8-bit greyscale PNG matching ground",
                    file.display()
                ));
            }
            Ok(())
        };
        let mut spec = self.clone();
        let mut masks = Vec::new();
        spec.rules.clear();
        for r in &self.rules {
            let path = r.mask.as_ref().map(|file| dir.join(file));
            if let Some(file) = &path && let Err(e) = check(file) {
                if !allow_missing_art { return Err(e); }
                eprintln!("{e}. Cover rule {} left out", r.id);
                continue;
            }
            spec.rules.push(r.clone());
            masks.push(path);
        }
        Ok(CoverData {
            spec,
            clear,
            masks,
            materials: t.materials.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cover_validates_references_ranges_and_unknown_keys() {
        let mut p = json!({
            "version":1, "unit":1, "palette":{"grass":[0.2,0.25,0.1]},
            "models":{"tuft":{"path":"tuft.glb"}}, "steps":[],
            "terrain":{"file":"g","materials":["grass"],"cover":{
                "seed":17,"rules":[{"id":"a","on":["grass"],"models":{"tuft":2},"density":1.5}]
            }}
        });
        let plan = |p| serde_json::from_value::<Plan>(p);
        let ok = plan(p.clone()).unwrap();
        ok.build().unwrap();
        assert_eq!(ok, plan(serde_json::to_value(&ok).unwrap()).unwrap());
        let mut rule: CoverRule =
            serde_json::from_value(p["terrain"]["cover"]["rules"][0].clone()).unwrap();
        assert!(!rule.plant_shading());
        rule.tip = Some(0.);
        assert!(rule.plant_shading() && rule.both_faces());
        rule.class = CoverClass::Middle;
        assert!(!rule.both_faces());
        rule.two_sided = Some(true);
        assert!(rule.both_faces());
        for (key, value) in [
            ("root", json!(-0.01)),
            ("tip", json!(1.1)),
            ("normal_up", json!(1.01)),
            ("models", json!({"other":1})),
            ("models", json!({"tuft":0})),
            ("on", json!(["missing"])),
            ("slope", json!([45, 10])),
            ("scale", json!([0, 1])),
            ("water", json!([-1, 10])),
            ("clumps", json!({"size":6,"fill":1.1})),
            ("density", json!(-1)),
            ("draw", json!(0)),
            ("tilt", json!(2)),
        ] {
            let mut bad = p.clone();
            bad["terrain"]["cover"]["rules"][0][key] = value;
            assert!(plan(bad).unwrap().build().is_err(), "{key}");
        }
        let rules = p["terrain"]["cover"]["rules"].as_array_mut().unwrap();
        rules.push(rules[0].clone());
        assert!(plan(p.clone()).unwrap().build().is_err());
        p["terrain"]["cover"]["rules"][0]["clumps"] = json!({"size":6,"fill":0.5,"unknown":1});
        assert!(plan(p).is_err());
    }
}
