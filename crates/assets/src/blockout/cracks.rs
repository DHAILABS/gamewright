//! View-only splits in block-out surfaces.
use super::*;

pub const CRACK: &str = "crack:";
pub const CRACK_STYLES: [&str; 8] = [
    "hairline",
    "fork",
    "branching",
    "wide",
    "stepped",
    "jagged",
    "crazed",
    "seam",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrackStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub albedo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lip: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plants: Option<CrackPlants>,
}

impl CrackStyle {
    pub fn pictures(&self) -> [Option<&str>; 4] {
        [
            self.albedo.as_deref(),
            self.normal.as_deref(),
            self.height.as_deref(),
            self.orm.as_deref(),
        ]
    }

    pub(super) fn validate(&self, plan: &Plan) -> Result<(), String> {
        let files = self.pictures();
        match &self.like {
            Some(name) if !CRACK_STYLES.contains(&name.as_str()) => {
                return Err(format!("unknown built-in like {name:?}"));
            }
            Some(_) if files.iter().all(Option::is_none) => (),
            None if files
                .iter()
                .all(|f| f.is_some_and(|s| !s.trim().is_empty())) => {}
            _ => {
                return Err(
                    "give either like or all four pictures (albedo, normal, height, orm)".into(),
                );
            }
        }
        if self
            .tint
            .is_some_and(|t| t.iter().any(|c| !c.is_finite() || *c < 0.))
        {
            return Err("tint must be 0 or more".into());
        }
        if !(0.0..=1.).contains(&self.lip.unwrap_or(1.)) {
            return Err("lip must be from 0 to 1".into());
        }
        if let Some(p) = &self.plants {
            if p.models.is_empty() {
                return Err("plants need at least one model".into());
            }
            for name in &p.models {
                if !plan.models.contains_key(name) {
                    return Err(format!("no plant model {name:?} in models"));
                }
            }
            if !p.every.is_finite() || p.every <= 0. {
                return Err("plants every must be above 0 metres".into());
            }
            if !(0.0..=1.).contains(&p.chance) {
                return Err("plants chance must be from 0 to 1".into());
            }
            let [a, b] = p.scale;
            if !(0. < a && a <= b && b.is_finite()) {
                return Err("plant scale needs a positive minimum and maximum in order".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrackPlants {
    pub models: Vec<String>,
    pub every: f32,
    pub chance: f32,
    pub scale: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, try_from = "serde_json::Value")]
pub enum Layer {
    Coat(Coat),
    Cracks(CrackLayer),
}

// Dispatch on presence, including zero density. Preserve precise parse errors
// for mixed layers even when a coat field is explicitly set to its default.
impl TryFrom<serde_json::Value> for Layer {
    type Error = String;
    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        if value.get("cracks").is_some() {
            for key in ["surface", "tint", "damp", "foot", "top", "up", "noise"] {
                if value.get(key).is_some() {
                    return Err(format!("crack layer cannot include coat key {key}"));
                }
            }
            serde_json::from_value(value)
                .map(Self::Cracks)
                .map_err(|e| format!("crack layer: {e}"))
        } else {
            serde_json::from_value(value)
                .map(Self::Coat)
                .map_err(|e| format!("coat: {e}"))
        }
    }
}

impl Layer {
    pub fn coat(&self) -> Option<&Coat> {
        match self {
            Self::Coat(c) => Some(c),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrackOn {
    Walls,
    Floors,
    Both,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrackLayer {
    pub cracks: f32,
    pub styles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<CrackOn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plants: Option<f32>,
}

pub(super) fn valid_width(w: f32) -> bool {
    (0.02..=2.).contains(&w)
}

impl CrackLayer {
    pub(super) fn validate(&self, plan: &Plan) -> Result<(), String> {
        if !(0.0..=5.).contains(&self.cracks) {
            return Err("cracks must be from 0 to 5 per square metre".into());
        }
        if self.styles.is_empty() {
            return Err("give at least one crack style".into());
        }
        for name in &self.styles {
            plan.check_crack(name)?;
        }
        if let Some([a, b]) = self.width
            && !(valid_width(a) && valid_width(b) && a <= b)
        {
            return Err("crack width must be from 0.02 to 2 metres, minimum first".into());
        }
        if !(0.0..=1.).contains(&self.plants.unwrap_or(1.)) {
            return Err("plants must be from 0 to 1".into());
        }
        Ok(())
    }
}

impl Plan {
    pub(super) fn check_crack(&self, name: &str) -> Result<(), String> {
        if self.cracks.contains_key(name) || CRACK_STYLES.contains(&name) {
            Ok(())
        } else {
            Err(format!("unknown crack style {name:?}"))
        }
    }
    pub(super) fn validate_cracks(&self) -> Result<(), String> {
        for (id, style) in &self.cracks {
            if id.trim().is_empty() {
                return Err("a crack style needs a name".into());
            }
            style
                .validate(self)
                .map_err(|e| format!("crack style {id}: {e}"))?;
        }
        Ok(())
    }
}

impl Marker {
    pub fn crack(&self) -> Option<&str> {
        self.kind.strip_prefix(CRACK)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Crack {
    pub id: String,
    pub style: String,
    pub width: f32,
    pub points: Vec<usize>,
}

impl Level {
    /// Separate occurrences of a reusable part, even when its local ids match.
    pub fn cracks(&self) -> Vec<Crack> {
        let mut groups = BTreeMap::new();
        for (i, (m, source)) in self.markers.iter().zip(&self.marker_sources).enumerate() {
            let (Some(_), Some(path)) = (m.crack(), source.path.as_deref()) else {
                continue;
            };
            let (base, n) = path
                .rsplit_once(".p.")
                .and_then(|(base, n)| Some((base, n.parse::<u32>().ok()?)))
                .unwrap_or((path, 0));
            groups
                .entry((base, source.at, source.turn))
                .or_insert_with(Vec::new)
                .push((n, i));
        }
        groups
            .into_iter()
            .map(|((id, _, _), mut points)| {
                points.sort_unstable();
                let first = &self.markers[points[0].1];
                Crack {
                    id: id.into(),
                    style: first.crack().unwrap().into(),
                    width: first.width.unwrap_or(0.25),
                    points: points.into_iter().map(|(_, i)| i).collect(),
                }
            })
            .collect()
    }
}
