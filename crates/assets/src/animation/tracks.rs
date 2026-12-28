//! Named scalar property tracks. Bind channel names to host properties, e.g.
//! a light's radius, a camera aperture, an audio gain or a facial shape.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Hold,
    #[default]
    Linear,
    Smooth,
    Cubic,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub at: f32,
    pub value: f32,
    #[serde(default)]
    pub mode: Mode,
    /// Derivatives in property units per second for cubic Hermite segments.
    #[serde(default)]
    pub incoming: f32,
    #[serde(default)]
    pub outgoing: f32,
}
#[derive(Clone, Debug)]
pub struct Tracks(BTreeMap<String, Vec<Key>>);
impl Tracks {
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::new(serde_json::from_str(text).map_err(|e| e.to_string())?)
    }
    pub fn new(channels: BTreeMap<String, Vec<Key>>) -> Result<Self, String> {
        if channels.is_empty() {
            return Err("no property tracks".into());
        }
        for (name, keys) in &channels {
            if name.trim().is_empty()
                || keys.is_empty()
                || keys.iter().any(|k| {
                    k.at < 0.
                        || ![k.at, k.value, k.incoming, k.outgoing]
                            .iter()
                            .all(|v| v.is_finite())
                })
                || keys.windows(2).any(|p| p[0].at >= p[1].at)
            {
                return Err(format!("invalid keys in {name}"));
            }
        }
        Ok(Self(channels))
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
    pub fn duration(&self) -> f32 {
        self.0
            .values()
            .map(|v| v.last().unwrap().at)
            .fold(0., f32::max)
    }
    pub fn value(&self, name: &str, seconds: f32) -> Option<f32> {
        let keys = self.0.get(name)?;
        if !seconds.is_finite() {
            return None;
        }
        let i = keys.partition_point(|k| k.at <= seconds);
        if i == 0 {
            return Some(keys[0].value);
        }
        let a = keys[i - 1];
        let Some(b) = keys.get(i) else {
            return Some(a.value);
        };
        let dt = b.at - a.at;
        let t = (seconds - a.at) / dt;
        let f = match a.mode {
            Mode::Hold => a.value,
            Mode::Linear => a.value * (1. - t) + b.value * t,
            Mode::Smooth | Mode::Cubic => {
                let u = t * t * (3. - 2. * t);
                let mut value = a.value * (1. - u) + b.value * u;
                if matches!(a.mode, Mode::Cubic) {
                    value += dt * t * (1. - t) * ((1. - t) * a.outgoing - t * b.incoming);
                }
                value
            }
        };
        f.is_finite().then_some(f)
    }
    /// Compute all values before handing control back to the application.
    pub fn sample(&self, seconds: f32) -> Option<BTreeMap<&str, f32>> {
        self.names()
            .map(|n| Some((n, self.value(n, seconds)?)))
            .collect()
    }
}
#[test]
fn named_properties_and_facial_animation() {
    let t = Tracks::parse(
        r#"{
        "light/radius":[{"at":0,"value":3,"mode":"hold"},{"at":1,"value":7}],
        "face/aa":[{"at":0,"value":0,"mode":"cubic","outgoing":2},{"at":1,"value":1}],
        "audio/room":[{"at":0,"value":1,"mode":"smooth"},{"at":2,"value":0}]
    }"#,
    )
    .unwrap();
    let weights = t.sample(0.5).unwrap();
    assert_eq!(weights["face/aa"], 0.75);
    assert_eq!(weights["light/radius"], 3.);
    assert_eq!(weights["audio/room"], 0.84375);
    assert_eq!(t.value("light/radius", 1.), Some(7.));
    assert!(t.sample(f32::NAN).is_none());
    assert!(Tracks::parse(r#"{"x":[{"at":1,"value":1},{"at":1,"value":2}]}"#).is_err());
}
