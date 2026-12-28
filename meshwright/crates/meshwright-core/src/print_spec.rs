//! Slice 29 (printing): what to print and how. `mw.print(...)` on an asset gives its defaults; the
//! command line, the worker and MCP pass overrides as JSON (`PrintSpec::merged_with_json`).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::anim::Pose;

/// The file formats a print service takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrintFormat {
    ThreeMf,
    Stl,
    Obj,
}

impl PrintFormat {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "3mf" => Ok(Self::ThreeMf),
            "stl" => Ok(Self::Stl),
            "obj" => Ok(Self::Obj),
            other => Err(format!(
                "print: unknown format {other:?}; formats are '3mf', 'stl' and 'obj'"
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ThreeMf => "3mf",
            Self::Stl => "stl",
            Self::Obj => "obj",
        }
    }
}

/// A print process: a starting set of limits a service's own design sheet replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Process {
    Resin,
    ResinFine,
    Nylon,
    Fdm,
    Metal,
    Micro,
}

/// Limits in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub min_wall: f64,
    pub min_detail: f64,
    pub min_gap: f64,
    pub min_hole: f64,
}

impl Process {
    pub const NAMES: [&'static str; 6] = ["resin", "resin_fine", "nylon", "fdm", "metal", "micro"];

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "resin" | "sla" | "dlp" => Ok(Self::Resin),
            "resin_fine" => Ok(Self::ResinFine),
            "nylon" | "sls" | "mjf" | "pa12" => Ok(Self::Nylon),
            "fdm" | "pla" | "filament" => Ok(Self::Fdm),
            "metal" | "steel" => Ok(Self::Metal),
            "micro" => Ok(Self::Micro),
            other => Err(format!(
                "print: unknown process {other:?}; processes are 'resin', 'resin_fine', 'nylon', 'fdm', 'metal' and 'micro'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Resin => "resin",
            Self::ResinFine => "resin_fine",
            Self::Nylon => "nylon",
            Self::Fdm => "fdm",
            Self::Metal => "metal",
            Self::Micro => "micro",
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Self::Resin => "standard SLA/DLP resin",
            Self::ResinFine => "high-detail resin",
            Self::Nylon => "SLS or MJF PA12 nylon powder",
            Self::Fdm => "FDM filament (PLA)",
            Self::Metal => "steel or aluminium powder",
            Self::Micro => "micro printing (two-photon, micro-SLA)",
        }
    }

    pub fn limits(self) -> Limits {
        let (w, d, g, h) = match self {
            Self::Resin => (0.8, 0.3, 0.3, 0.5),
            Self::ResinFine => (0.4, 0.1, 0.15, 0.3),
            Self::Nylon => (0.8, 0.5, 0.5, 1.0),
            Self::Fdm => (1.0, 0.4, 0.4, 1.0),
            Self::Metal => (1.0, 0.5, 0.5, 1.0),
            Self::Micro => (0.02, 0.005, 0.005, 0.01),
        };
        Limits {
            min_wall: w,
            min_detail: d,
            min_gap: g,
            min_hole: h,
        }
    }

    /// Whether overhangs need supports (powder processes support themselves).
    pub fn supports(self) -> bool {
        !matches!(self, Self::Nylon)
    }

    /// Material and density (g/cm³) for the mass estimate.
    pub fn material(self) -> (&'static str, f64) {
        match self {
            Self::Resin | Self::ResinFine | Self::Micro => ("resin", 1.1),
            Self::Nylon => ("nylon", 1.01),
            Self::Fdm => ("PLA", 1.24),
            Self::Metal => ("steel", 7.9),
        }
    }
}

/// How big the print is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PrintSize {
    /// Real size: 1 m of model is 1000 mm of print.
    Real,
    /// The (posed) model's height in millimetres, without the base.
    HeightMm(f64),
    /// Print size over real size (1:56 is 1/56).
    Scale(f64),
}

/// A tabletop base under the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BaseKind {
    Round(f64),
    Square(f64),
}

impl BaseKind {
    pub fn parse(s: &str) -> Result<Option<Self>, String> {
        let t = s.trim().to_ascii_lowercase();
        match t.as_str() {
            "" | "none" => Ok(None),
            "round25" => Ok(Some(Self::Round(25.0))),
            "round32" => Ok(Some(Self::Round(32.0))),
            "round40" => Ok(Some(Self::Round(40.0))),
            "square25" => Ok(Some(Self::Square(25.0))),
            other => Err(format!(
                "print: unknown base {other:?}; bases are 'round25', 'round32', 'round40', 'square25' or None"
            )),
        }
    }
    pub fn name(self) -> String {
        match self {
            Self::Round(d) => format!("round{}", d as i64),
            Self::Square(d) => format!("square{}", d as i64),
        }
    }
}

/// Colours in the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourMode {
    Single,
    All,
    Merge(usize),
}

#[derive(Debug, Clone)]
pub struct PrintSpec {
    pub formats: Vec<PrintFormat>,
    pub size: PrintSize,
    /// `scale` as the script wrote it ("1:56"), for the report.
    pub scale_text: Option<String>,
    pub micron: bool,
    pub process: Process,
    pub min_wall: Option<f64>,
    pub min_detail: Option<f64>,
    pub min_gap: Option<f64>,
    pub min_hole: Option<f64>,
    pub pose: Option<Pose>,
    pub clip: Option<String>,
    pub time: Option<f64>,
    pub morphs: BTreeMap<String, f64>,
    pub base: Option<BaseKind>,
    /// Hollow wall in millimetres.
    pub hollow: Option<f64>,
    pub drain_holes: usize,
    pub drain_hole_mm: f64,
    pub colours: ColourMode,
    /// Thicken open single-sided parts to the minimum wall (otherwise leave them out).
    pub thicken: bool,
    /// Cell size of the solid in millimetres (default: half the minimum detail).
    pub resolution_mm: Option<f64>,
    /// Slice 29d: print the source triangles when they already form a solid (False: always the grid).
    pub exact: bool,
    /// Slice 29d, round 2: each top-level part or group of the asset prints as its own object.
    pub separate: bool,
    /// Slice 39c, round 2: the face of each printed object that goes on the bed (`down=`), as
    /// (object name, face) pairs; the name `"*"` stands for every object. Empty: as modelled.
    pub down: Vec<(String, String)>,
    /// Slice 29b: fits, holes, relief and the preview's material.
    pub extra: crate::print_extra::PrintExtra,
}

impl Default for PrintSpec {
    fn default() -> Self {
        Self {
            formats: vec![PrintFormat::ThreeMf, PrintFormat::Stl],
            size: PrintSize::Real,
            scale_text: None,
            micron: false,
            process: Process::Resin,
            min_wall: None,
            min_detail: None,
            min_gap: None,
            min_hole: None,
            pose: None,
            clip: None,
            time: None,
            morphs: BTreeMap::new(),
            base: None,
            hollow: None,
            drain_holes: 2,
            drain_hole_mm: 2.5,
            colours: ColourMode::Single,
            thicken: true,
            resolution_mm: None,
            exact: true,
            separate: false,
            down: Vec::new(),
            extra: Default::default(),
        }
    }
}

/// Parse "1:56", "1/56", "2:1" or a plain number into print size over real size.
pub fn parse_scale(text: &str) -> Result<f64, String> {
    let t = text.trim();
    let bad = || {
        format!("print: invalid scale {text:?}; use '1:56' (print:real), a number such as 0.5, or 1.0 for real size")
    };
    let v = if let Some((a, b)) = t.split_once(':').or_else(|| t.split_once('/')) {
        let a: f64 = a.trim().parse().map_err(|_| bad())?;
        let b: f64 = b.trim().parse().map_err(|_| bad())?;
        if b == 0.0 {
            return Err(bad());
        }
        a / b
    } else {
        t.parse::<f64>().map_err(|_| bad())?
    };
    if !v.is_finite() || v <= 0.0 {
        return Err(bad());
    }
    Ok(v)
}

fn positive(name: &str, v: f64) -> Result<f64, String> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("print: {name} must be a positive number, got {v}"));
    }
    Ok(v)
}

fn num(v: &Value, name: &str) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| format!("print: {name} must be a number")),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("print: {name} must be a number, got {s:?}")),
        _ => Err(format!("print: {name} must be a number")),
    }
}

impl PrintSpec {
    pub fn limits(&self) -> Limits {
        let mut l = self.process.limits();
        if let Some(v) = self.min_wall {
            l.min_wall = v;
        }
        if let Some(v) = self.min_detail {
            l.min_detail = v;
        }
        if let Some(v) = self.min_gap {
            l.min_gap = v;
        }
        if let Some(v) = self.min_hole {
            l.min_hole = v;
        }
        l
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.formats.is_empty() {
            return Err("print: no file format; use '3mf', 'stl' or 'obj'".into());
        }
        let l = self.limits();
        if let Some(w) = self.hollow {
            positive("hollow", w)?;
            if w < l.min_wall {
                return Err(format!(
                    "print: hollow wall {w} mm is thinner than the {} process's minimum wall {} mm",
                    self.process.as_str(),
                    l.min_wall
                ));
            }
            if self.drain_holes > 0 && self.drain_hole_mm < l.min_hole {
                return Err(format!(
                    "print: drain holes of {} mm are smaller than the process's minimum hole {} mm",
                    self.drain_hole_mm, l.min_hole
                ));
            }
        }
        if self.drain_holes > 8 {
            return Err(format!("print: drain_holes {} is too many (at most 8)", self.drain_holes));
        }
        if let Some(t) = self.time {
            if !t.is_finite() || t < 0.0 {
                return Err(format!("print: time must be a non-negative number of seconds, got {t}"));
            }
        }
        if self.time.is_some() && self.clip.is_none() {
            return Err("print: time needs clip (clip='strike', time=0.4)".into());
        }
        if self.pose.is_some() && self.clip.is_some() {
            return Err("print: give pose or clip, not both".into());
        }
        if let ColourMode::Merge(n) = self.colours {
            if n == 0 {
                return Err("print: colours must be True, False or a number of colours >= 1".into());
            }
        }
        if let Some(r) = self.resolution_mm {
            positive("resolution_mm", r)?;
        }
        for (k, v) in [
            ("min_wall", self.min_wall),
            ("min_detail", self.min_detail),
            ("min_gap", self.min_gap),
            ("min_hole", self.min_hole),
        ] {
            if let Some(v) = v {
                positive(k, v)?;
            }
        }
        match self.size {
            PrintSize::HeightMm(h) => {
                positive("height_mm", h)?;
            }
            PrintSize::Scale(s) => {
                positive("scale", s)?;
            }
            PrintSize::Real => {}
        }
        Ok(())
    }

    /// Apply overrides given as a JSON object (keys as in `mw.print`, plus `format`).
    pub fn merged_with_json(&self, overrides: &Value) -> Result<Self, String> {
        let mut s = self.clone();
        let Some(obj) = overrides.as_object() else {
            if overrides.is_null() {
                return Ok(s);
            }
            return Err("print: options must be an object".into());
        };
        for (key, v) in obj {
            if v.is_null() {
                continue;
            }
            match key.as_str() {
                "format" | "formats" => {
                    let items: Vec<String> = match v {
                        Value::String(t) => t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
                        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|t| t.to_string())).collect(),
                        _ => return Err("print: format must be '3mf', 'stl', 'obj' or a list of them".into()),
                    };
                    let mut f = Vec::new();
                    for it in items {
                        let p = PrintFormat::parse(&it)?;
                        if !f.contains(&p) {
                            f.push(p);
                        }
                    }
                    s.formats = f;
                }
                "height_mm" => {
                    s.size = PrintSize::HeightMm(positive("height_mm", num(v, "height_mm")?)?);
                    s.scale_text = None;
                }
                "scale" => {
                    let text = match v {
                        Value::String(t) => t.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => return Err("print: scale must be '1:56' or a number".into()),
                    };
                    let f = parse_scale(&text)?;
                    s.size = if (f - 1.0).abs() < 1e-12 { PrintSize::Real } else { PrintSize::Scale(f) };
                    s.scale_text = Some(text);
                }
                "unit" => {
                    let t = v.as_str().ok_or("print: unit must be 'millimeter' or 'micron'")?;
                    s.micron = parse_unit(t)?;
                }
                "process" => {
                    s.process = Process::parse(v.as_str().ok_or("print: process must be a name")?)?;
                }
                "min_wall" => s.min_wall = Some(positive("min_wall", num(v, key)?)?),
                "min_detail" => s.min_detail = Some(positive("min_detail", num(v, key)?)?),
                "min_gap" => s.min_gap = Some(positive("min_gap", num(v, key)?)?),
                "min_hole" => s.min_hole = Some(positive("min_hole", num(v, key)?)?),
                "clip" => {
                    s.clip = Some(v.as_str().ok_or("print: clip must be a clip name")?.to_string());
                    s.pose = None;
                }
                "time" => s.time = Some(num(v, "time")?),
                "base" => {
                    s.base = match v {
                        Value::Bool(false) => None,
                        Value::String(t) => BaseKind::parse(t)?,
                        _ => return Err("print: base must be 'round25', 'round32', 'round40', 'square25' or None".into()),
                    };
                }
                "hollow" => {
                    s.hollow = match v {
                        Value::Bool(false) => None,
                        _ => Some(positive("hollow", num(v, "hollow")?)?),
                    };
                }
                "drain_holes" => {
                    let n = num(v, "drain_holes")?;
                    if n < 0.0 || n.fract() != 0.0 {
                        return Err("print: drain_holes must be a whole number >= 0".into());
                    }
                    s.drain_holes = n as usize;
                }
                "drain_hole_mm" => s.drain_hole_mm = positive("drain_hole_mm", num(v, key)?)?,
                "colours" | "colors" => {
                    s.colours = match v {
                        Value::Bool(true) => ColourMode::All,
                        Value::Bool(false) => ColourMode::Single,
                        Value::Number(_) | Value::String(_) => {
                            let n = num(v, "colours")?;
                            if n < 1.0 || n.fract() != 0.0 {
                                return Err("print: colours must be True, False or a whole number >= 1".into());
                            }
                            ColourMode::Merge(n as usize)
                        }
                        _ => return Err("print: colours must be True, False or a number".into()),
                    };
                }
                "thicken" => s.thicken = v.as_bool().ok_or("print: thicken must be True or False")?,
                "resolution_mm" => s.resolution_mm = Some(positive("resolution_mm", num(v, key)?)?),
                "exact" => s.exact = v.as_bool().ok_or("print: exact must be True or False")?,
                "separate" => s.separate = v.as_bool().ok_or("print: separate must be True or False")?,
                "down" => {
                    let mut out: Vec<(String, String)> = Vec::new();
                    match v {
                        Value::Null => {}
                        Value::String(f) => out.push(("*".to_string(), f.clone())),
                        Value::Object(o) => {
                            for (k, f) in o {
                                let f = f.as_str().ok_or_else(|| format!("print: down[{k:?}] must be a face name such as \"top\" or \"front\""))?;
                                out.push((k.clone(), f.to_string()));
                            }
                        }
                        _ => return Err("print: down must be a face name (\"top\", \"front\", ...) for every object, or a dict of object name to face".into()),
                    }
                    for (_, f) in &out {
                        down_rotation(f)?;
                    }
                    s.down = out;
                }
                "morphs" => {
                    let o = v.as_object().ok_or("print: morphs must map target names to weights")?;
                    let mut m = BTreeMap::new();
                    for (k, w) in o {
                        m.insert(k.clone(), num(w, "morph weight")?);
                    }
                    s.morphs = m;
                }
                k if crate::print_extra::KEYS.contains(&k) => s.extra.merge_key(k, v)?,
                other => {
                    return Err(format!(
                        "print: unknown option {other:?}; options are format, height_mm, scale, unit, process, min_wall, min_detail, min_gap, min_hole, clip, time, base, hollow, drain_holes, colours, thicken, resolution_mm, exact, separate, down, morphs"
                    ))
                }
            }
        }
        if let (PrintSize::HeightMm(_), true) = (s.size, obj.contains_key("height_mm") && obj.contains_key("scale")) {
            if !obj["scale"].is_null() && !obj["height_mm"].is_null() {
                return Err("print: give height_mm or scale, not both".into());
            }
        }
        s.validate()?;
        Ok(s)
    }

    /// The spec as JSON for the report (pose summarised).
    pub fn to_report_json(&self) -> Value {
        let size = match self.size {
            PrintSize::Real => serde_json::json!({"mode": "real"}),
            PrintSize::HeightMm(h) => serde_json::json!({"mode": "height_mm", "height_mm": h}),
            PrintSize::Scale(s) => serde_json::json!({"mode": "scale", "scale": s, "text": self.scale_text}),
        };
        let mut out = serde_json::json!({
            "formats": self.formats.iter().map(|f| f.as_str()).collect::<Vec<_>>(),
            "size": size,
            "unit": if self.micron { "micron" } else { "millimeter" },
            "process": self.process.as_str(),
            "base": self.base.map(|b| b.name()),
            "hollow_mm": self.hollow,
            "drain_holes": if self.hollow.is_some() { Some(self.drain_holes) } else { None },
            "clip": self.clip,
            "time": self.time,
            "pose": self.pose.is_some(),
            "morphs": self.morphs,
            "colours": match self.colours { ColourMode::Single => Value::Bool(false), ColourMode::All => Value::Bool(true), ColourMode::Merge(n) => Value::from(n) },
            "thicken": self.thicken,
            "exact": self.exact,
            "separate": self.separate,
        });
        // Slice 39c, round 2 (addition): only when given, so reports without it are unchanged.
        if !self.down.is_empty() {
            let m: serde_json::Map<String, Value> = self.down.iter().map(|(k, f)| (k.clone(), Value::from(f.clone()))).collect();
            out["down"] = Value::Object(m);
        }
        out
    }
}

/// Slice 39c, round 2: the rotation (rows of a 3×3 matrix, print coordinates, +Z up, the asset's
/// front at -Y, its left at +X) that turns the named face of an object down onto the bed.
pub fn down_rotation(face: &str) -> Result<[[f64; 3]; 3], String> {
    let r = match face.trim().to_ascii_lowercase().as_str() {
        "bottom" | "down" => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        "top" | "up" => [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
        "front" => [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        "back" => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]],
        "left" => [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        "right" => [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        other => {
            return Err(format!(
                "print: down: unknown face {other:?}; faces are \"bottom\" (as modelled), \"top\", \"front\", \"back\", \"left\" and \"right\""
            ))
        }
    };
    Ok(r)
}

pub fn parse_unit(t: &str) -> Result<bool, String> {
    match t.trim().to_ascii_lowercase().as_str() {
        "mm" | "millimeter" | "millimetre" | "millimeters" | "millimetres" => Ok(false),
        "um" | "µm" | "micron" | "microns" | "micrometer" | "micrometre" => Ok(true),
        other => Err(format!("print: unknown unit {other:?}; units are 'millimeter' and 'micron'")),
    }
}
