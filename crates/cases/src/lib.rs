//! GPU-free fixed-step input schema shared by project tools and game hosts.
pub mod history;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
macro_rules! ensure {
    ($condition:expr,$message:literal) => {
        if !$condition {
            return Err(format!($message));
        }
    };
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub version: u32,
    pub frames: Vec<Frame>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub ticks: u32,
    /// Ordered transitions applied once, before the first tick of this block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<DeviceEvent>,
    #[serde(default)]
    pub stick: [f32; 2],
    pub click: Option<[f32; 2]>,
    #[serde(default)]
    pub accept: bool,
    #[serde(default)]
    pub expect: BTreeMap<String, Value>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Middle,
    Right,
    Back,
    Forward,
    Other(u16),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Start,
    Move,
    End,
    Cancel,
}

/// Portable desktop input in design pixels. Wheel deltas are in lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceEvent {
    Pointer {
        at: [f32; 2],
    },
    Leave,
    Button {
        button: Button,
        down: bool,
    },
    Wheel {
        lines: [f32; 2],
    },
    Key {
        code: String,
        down: bool,
    },
    Touch {
        id: u64,
        phase: Phase,
        at: [f32; 2],
        #[serde(default)]
        pressure: Option<f32>,
    },
    Cancel,
}
impl DeviceEvent {
    pub fn valid(&self) -> bool {
        match self {
            Self::Pointer { at } | Self::Touch { at, .. } => {
                at.iter().all(|x| x.abs() <= 1e6)
                    && !matches!(self,Self::Touch{pressure:Some(p),..} if !(0.0..=1.).contains(p))
            }
            Self::Wheel { lines } => lines.iter().all(|x| x.abs() <= 1e5),
            Self::Key { code, .. } => {
                !code.is_empty()
                    && code.len() <= 64
                    && code.bytes().all(|c| c.is_ascii_alphanumeric())
            }
            _ => true,
        }
    }
}
impl Scenario {
    pub fn validate(&self) -> Result<(), String> {
        ensure!(self.version == 1, "expected scenario v1");
        self.validate_desktop()
    }
    pub fn validate_desktop(&self) -> Result<(), String> {
        ensure!(
            matches!(self.version, 1 | 2)
                && !self.frames.is_empty()
                && self.frames.len() <= if self.version == 1 { 256 } else { 100_000 },
            "invalid scenario version or block count"
        );
        let mut ticks = 0u64;
        for (index, f) in self.frames.iter().enumerate() {
            ensure!(
                f.events.is_empty()
                    || (self.version == 2
                        && f.ticks > 0
                        && f.events.len() <= 4096
                        && f.events.iter().all(DeviceEvent::valid)),
                "frame {index}: invalid desktop input, use v2 with positive tick count"
            );
            ticks += u64::from(f.ticks);
            ensure!(ticks <= 1_000_000, "scenario exceeds one million ticks");
            ensure!(
                (0.0..=1.00001).contains(&(f.stick[0] * f.stick[0] + f.stick[1] * f.stick[1])),
                "frame {index}: stick outside unit circle"
            );
            if let Some([x, y]) = f.click {
                ensure!(
                    (0.0..1008.).contains(&x) && (0.0..630.).contains(&y),
                    "frame {index}: click outside canvas"
                );
            }
            ensure!(
                f.expect.keys().all(|p| pointer(p)),
                "frame {index}: expected JSON Pointer"
            );
        }
        Ok(())
    }
}

/// RFC 6901 string form. Reject malformed escape sequences.
pub fn pointer(s: &str) -> bool {
    if !s.is_empty() && !s.starts_with('/') {
        return false;
    }
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b == b'~' && !matches!(bytes.next(), Some(b'0' | b'1')) {
            return false;
        }
    }
    true
}
#[test]
fn pointer_tokens() {
    for s in ["", "/", "/x/~0/~1/y", "/~0~1"] {
        assert!(pointer(s));
    }
    for s in ["field", "/x~", "/a~2", "/~~", "/a~/b"] {
        assert!(!pointer(s));
    }
}

#[test]
fn desktop_event_version_limits_and_payloads() {
    let mut s = Scenario {
        version: 1,
        frames: vec![Frame {
            ticks: 1,
            events: vec![DeviceEvent::Leave],
            ..Frame::default()
        }],
    };
    assert!(s.validate_desktop().is_err());
    s.version = 2;
    assert!(s.validate().is_err());
    assert!(s.validate_desktop().is_ok());
    s.frames[0].ticks = 0;
    assert!(s.validate_desktop().is_err());
    s.frames[0].ticks = 1;
    for e in [
        DeviceEvent::Touch {
            id: 0,
            phase: Phase::Start,
            at: [0.; 2],
            pressure: Some(1.2),
        },
        DeviceEvent::Wheel {
            lines: [f32::NAN, 0.],
        },
        DeviceEvent::Key {
            code: "".into(),
            down: true,
        },
    ] {
        s.frames[0].events = vec![e];
        assert!(s.validate_desktop().is_err());
    }
    s.frames[0].events = vec![DeviceEvent::Cancel; 4097];
    assert!(s.validate_desktop().is_err());
    s.frames[0].events.clear();
    s.frames[0].ticks = 1_000_001;
    assert!(s.validate_desktop().is_err());
}

pub mod mcp;
