//! Slice 29b (print shop): the print options slice 29 did not have, parsed from the same JSON:
//! fits between parts (`fits`), holes true to size (`holes`), painted detail as relief (`relief`)
//! and the print preview's material (`preview`). The Python side fills in each fit's clearance and
//! each hole's compensation from the shop offer; the core only builds them.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct FitSpec {
    /// "slip", "press", "hinge_in_place" or "snap".
    pub kind: String,
    /// Parts (or groups) cut back.
    pub a: Vec<String>,
    /// Parts (or groups) they fit.
    pub b: Vec<String>,
    pub clearance_mm: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HoleSpec {
    /// A point on the axis, model metres.
    pub at: [f64; 3],
    /// Axis direction, model space.
    pub axis: [f64; 3],
    pub diameter_mm: f64,
    pub compensation_mm: f64,
    pub depth_mm: Option<f64>,
    pub part: Vec<String>,
    /// Slice 29c: which call made the hole: "hole" (`mw.hole`, print only) or "drill"
    /// (`part.drill`, already in the model; the print widens it by the compensation only).
    pub made_by: String,
    /// Slice 29c: a drilled hole's diameter in model metres; the print turns it into print
    /// millimetres with the print's scale (`diameter_mm` is then that).
    pub model_diameter_m: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextRelief {
    /// The height that works for the offer (twice its minimum detail, at least 0.4 mm... see
    /// `print_relief::auto_text_mm`).
    Auto,
    /// Millimetres: raised when positive, cut when negative.
    Mm(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReliefSpec {
    /// Turn the bake's material relief into real relief where the offer can hold it.
    pub materials: bool,
    /// Text decals (`part.text`) as relief.
    pub text: Option<TextRelief>,
    /// The offer prints colour (decals and paint stay as colour).
    pub colour: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    Matte,
    Satin,
    Gloss,
    Grainy,
}

impl Finish {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "matte" | "matt" => Ok(Self::Matte),
            "satin" => Ok(Self::Satin),
            "gloss" | "glossy" => Ok(Self::Gloss),
            "grainy" | "powder" => Ok(Self::Grainy),
            other => Err(format!("print: unknown finish look {other:?}; looks are matte, satin, gloss, grainy")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Matte => "matte",
            Self::Satin => "satin",
            Self::Gloss => "gloss",
            Self::Grainy => "grainy",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewSpec {
    pub rgb: [u8; 3],
    pub finish: Finish,
    pub layer_mm: f64,
    pub label: String,
}

impl Default for PreviewSpec {
    fn default() -> Self {
        Self {
            rgb: [178, 178, 178],
            finish: Finish::Matte,
            layer_mm: 0.1,
            label: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrintExtra {
    pub fits: Vec<FitSpec>,
    pub holes: Vec<HoleSpec>,
    pub relief: Option<ReliefSpec>,
    pub preview: Option<PreviewSpec>,
}

pub const KEYS: [&str; 4] = ["fits", "holes", "relief", "preview"];

fn num(v: &Value, what: &str) -> Result<f64, String> {
    let f = v.as_f64().ok_or_else(|| format!("print: {what} must be a number"))?;
    if !f.is_finite() {
        return Err(format!("print: {what} must be a finite number"));
    }
    Ok(f)
}

fn names(v: Option<&Value>, what: &str) -> Result<Vec<String>, String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => Ok(vec![s.clone()]),
        Some(Value::Array(a)) if !a.is_empty() => a
            .iter()
            .map(|x| x.as_str().map(|s| s.to_string()).ok_or_else(|| format!("print: {what} must be part names")))
            .collect(),
        _ => Err(format!("print: {what} must name a part or group")),
    }
}

fn vec3(v: Option<&Value>, what: &str) -> Result<[f64; 3], String> {
    let a = v.and_then(|x| x.as_array()).ok_or_else(|| format!("print: {what} must be three numbers"))?;
    if a.len() != 3 {
        return Err(format!("print: {what} must be three numbers"));
    }
    Ok([num(&a[0], what)?, num(&a[1], what)?, num(&a[2], what)?])
}

pub fn parse_rgb(s: &str) -> Result<[u8; 3], String> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return Err(format!("print: colour {s:?} must be '#rrggbb'"));
    }
    let p = |i: usize| u8::from_str_radix(&t[i..i + 2], 16).map_err(|_| format!("print: colour {s:?} must be '#rrggbb'"));
    Ok([p(0)?, p(2)?, p(4)?])
}

impl PrintExtra {
    /// Apply one of `KEYS` from the options JSON.
    pub fn merge_key(&mut self, key: &str, v: &Value) -> Result<(), String> {
        match key {
            "fits" => {
                let arr = v.as_array().ok_or("print: fits must be a list of mw.fit(...)")?;
                let mut out = Vec::new();
                for f in arr {
                    let kind = f.get("kind").and_then(|k| k.as_str()).ok_or("print: a fit needs a kind")?.to_string();
                    if !["slip", "press", "hinge_in_place", "snap"].contains(&kind.as_str()) {
                        return Err(format!("print: unknown fit {kind:?}; fits are slip, press, hinge_in_place, snap"));
                    }
                    let c = f.get("clearance_mm").map(|x| num(x, "fit clearance_mm")).transpose()?.unwrap_or(0.0);
                    if c < 0.0 {
                        return Err("print: a fit's clearance_mm must be 0 or more".into());
                    }
                    out.push(FitSpec {
                        kind,
                        a: names(f.get("a"), "fit a")?,
                        b: names(f.get("b"), "fit b")?,
                        clearance_mm: c,
                    });
                }
                self.fits = out;
            }
            "holes" => {
                let arr = v.as_array().ok_or("print: holes must be a list of mw.hole(...)")?;
                let mut out = Vec::new();
                for h in arr {
                    let model_diameter_m = h.get("model_diameter_m").map(|x| num(x, "hole model_diameter_m")).transpose()?;
                    let d = match model_diameter_m {
                        Some(m) => m * 1000.0,
                        None => h.get("diameter_mm").map(|x| num(x, "hole diameter_mm")).transpose()?.ok_or("print: a hole needs diameter_mm")?,
                    };
                    let made_by = match h.get("made_by").and_then(|x| x.as_str()) {
                        None => "hole".to_string(),
                        Some(s @ ("hole" | "drill")) => s.to_string(),
                        Some(s) => return Err(format!("print: a hole's made_by is \"hole\" or \"drill\", not {s:?}")),
                    };
                    if d <= 0.0 {
                        return Err("print: a hole's diameter_mm must be above 0".into());
                    }
                    let axis = vec3(h.get("axis"), "hole axis")?;
                    if axis.iter().all(|x| *x == 0.0) {
                        return Err("print: a hole's axis must not be zero".into());
                    }
                    let comp = h.get("compensation_mm").map(|x| num(x, "hole compensation_mm")).transpose()?.unwrap_or(0.0);
                    let depth = match h.get("depth_mm") {
                        None | Some(Value::Null) => None,
                        Some(x) => Some(num(x, "hole depth_mm")?),
                    };
                    let part = match h.get("part") {
                        None | Some(Value::Null) => Vec::new(),
                        p => names(p, "hole part")?,
                    };
                    out.push(HoleSpec {
                        at: vec3(h.get("at"), "hole at")?,
                        axis,
                        diameter_mm: d,
                        compensation_mm: comp,
                        depth_mm: depth,
                        part,
                        made_by,
                        model_diameter_m,
                    });
                }
                self.holes = out;
            }
            "relief" => {
                if let Value::Bool(b) = v {
                    self.relief = if *b { Some(ReliefSpec { materials: true, text: Some(TextRelief::Auto), colour: false }) } else { None };
                    return Ok(());
                }
                let o = v.as_object().ok_or("print: relief must be True, False or an object")?;
                let text = match o.get("text_mm") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(s)) if s == "auto" => Some(TextRelief::Auto),
                    Some(x) => {
                        let mm = num(x, "text_relief")?;
                        if mm == 0.0 {
                            None
                        } else {
                            Some(TextRelief::Mm(mm))
                        }
                    }
                };
                self.relief = Some(ReliefSpec {
                    materials: o.get("materials").and_then(|x| x.as_bool()).unwrap_or(false),
                    text,
                    colour: o.get("colour").and_then(|x| x.as_bool()).unwrap_or(false),
                });
            }
            "preview" => {
                let o = v.as_object().ok_or("print: preview must be an object")?;
                let mut p = PreviewSpec::default();
                if let Some(c) = o.get("rgb").and_then(|x| x.as_str()) {
                    p.rgb = parse_rgb(c)?;
                }
                if let Some(f) = o.get("finish").and_then(|x| x.as_str()) {
                    p.finish = Finish::parse(f)?;
                }
                if let Some(l) = o.get("layer_mm") {
                    let l = num(l, "preview layer_mm")?;
                    if l <= 0.0 {
                        return Err("print: preview layer_mm must be above 0".into());
                    }
                    p.layer_mm = l;
                }
                if let Some(s) = o.get("label").and_then(|x| x.as_str()) {
                    p.label = s.to_string();
                }
                self.preview = Some(p);
            }
            _ => return Err(format!("print: unknown option {key:?}")),
        }
        Ok(())
    }
}
