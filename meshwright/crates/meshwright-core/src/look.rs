use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::math::{round4, Color};
use crate::painted::{parse_light_direction, PaintedConfig};
use crate::shape_dials::{shape_dial_spec, ShapeDials, SHAPE_DIALS};
use crate::style::StyleKind;
use crate::toon::{
    ToonConfig, DEFAULT_TOON_BANDS, DEFAULT_TOON_OUTLINE_COLOR_HEX, DEFAULT_TOON_OUTLINE_M,
    DEFAULT_TOON_OUTLINE_RATIO, DEFAULT_TOON_RIM, DEFAULT_TOON_SHADOW_AMOUNT,
    DEFAULT_TOON_SHADOW_HEX,
};

/// Declared switch points (documented in the guide and respected by continuity tests).
pub const LIGHT_UNLIT_SWITCH: f64 = 0.85;
pub const OUTLINE_GEOMETRY_SWITCH: f64 = 0.0;
pub const SIMPLIFY_DROP_FINE_SWITCH: f64 = 0.5;
/// The glTF toon extras (`extras.meshwright.toon.bands`) say 3 bands from here, 2 below.
pub const BANDS_TOON_META_SWITCH: f64 = 2.5;

/// Scale factor converting the normalized `outline` dial (`0..1`) into bounding-radius ratio.
/// At `outline = 0.5`, `0.5 * OUTLINE_DIAL_MAX_RATIO == DEFAULT_TOON_OUTLINE_RATIO (0.014)`.
pub const OUTLINE_DIAL_MAX_RATIO: f64 = DEFAULT_TOON_OUTLINE_RATIO * 2.0;

/// Metadata for a single numeric dial (used for validation, CLI/MCP introspection, and dial strips).
#[derive(Debug, Clone, Copy)]
pub struct DialSpec {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub switch_point: Option<f64>,
    pub description: &'static str,
}

/// Complete ordered table of numeric fine dials.
pub const FINE_DIALS: &[DialSpec] = &[
    DialSpec {
        name: "detail",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        // Slice 27c: at exactly 0 (with nothing else painted per texel) the glTF is the flat
        // family (vertex colours, a material per palette colour); above it, the baked atlas.
        switch_point: Some(0.0),
        description: "Material surface detail: 0 flat colour (glTF vertex colours at exactly 0), 1 full grain, wear and relief maps",
    },
    DialSpec {
        name: "light",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: Some(LIGHT_UNLIT_SWITCH),
        description: "How much light is painted into colour: 0 game-lit, 1 baked unlit (switches unlit at 0.85)",
    },
    DialSpec {
        name: "bands",
        min: 0.0,
        max: 6.0,
        default: 0.0,
        switch_point: Some(BANDS_TOON_META_SWITCH),
        description: "Cel shading steps: 0 smooth shading, 2..6 discrete cel bands (glTF toon extras say 3 bands from 2.5)",
    },
    DialSpec {
        name: "band_softness",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Softness of cel band edges: 0 crisp ink edge, 1 soft transition",
    },
    DialSpec {
        name: "outline",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: Some(OUTLINE_GEOMETRY_SWITCH),
        description: "Ink outline thickness as share of asset size (toon default at 0.5; switches hull > 0)",
    },
    DialSpec {
        name: "strokes",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Visible chart-aligned painterly brushwork strength",
    },
    DialSpec {
        name: "edges",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Bright convex-edge highlight strokes painted onto rims and bevels",
    },
    DialSpec {
        name: "warmth",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Warm-light / cool-shadow hue shift across lit and shaded sides",
    },
    DialSpec {
        name: "rim",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Silhouette Fresnel rim light intensity",
    },
    DialSpec {
        name: "shadow_amount",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Strength of shadow colour tinting in dark/shadowed regions",
    },
    DialSpec {
        name: "saturation",
        min: 0.0,
        max: 1.0,
        default: 0.5,
        switch_point: None,
        description: "Colour saturation grade baked into textures (0 greyscale, 0.5 neutral, 1 vivid)",
    },
    DialSpec {
        name: "contrast",
        min: 0.0,
        max: 1.0,
        default: 0.5,
        switch_point: None,
        description: "Tonal contrast grade baked into textures (0 low contrast, 0.5 neutral, 1 punchy)",
    },
    DialSpec {
        name: "value",
        min: 0.0,
        max: 1.0,
        default: 0.5,
        switch_point: None,
        description: "Overall value/brightness grade baked into textures (0 dark, 0.5 neutral, 1 bright)",
    },
    DialSpec {
        name: "gloss",
        min: -1.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Shifts every material's roughness (-1 matte, 0 material default, +1 glossy)",
    },
    DialSpec {
        name: "rounding",
        min: 0.0,
        max: 0.02,
        default: 0.0,
        switch_point: None,
        description: "Edge rounding radius in metres baked into tangent-space normals",
    },
    DialSpec {
        name: "simplify",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: Some(SIMPLIFY_DROP_FINE_SWITCH),
        description: "Geometry simplification: fine detail drops at >= 0.5 and curves simplify",
    },
    // --- Surface and story ---
    DialSpec {
        name: "weathering",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Material age and weathering: wear, grime, rust, tarnish, chipping, and wood fading",
    },
    DialSpec {
        name: "wetness",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Rain-soaked dampness: darker porous surfaces, glossy wet sheen, and damp hollows",
    },
    DialSpec {
        name: "snow",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Snow accumulation over upward-facing exposed surfaces",
    },
    DialSpec {
        name: "moss",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Organic moss creeping up from damp lower zones, hollows, and sheltered ledges",
    },
    DialSpec {
        name: "dust",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Dry pale dust settling in sheltered crevices, corners, and ledges",
    },
    DialSpec {
        name: "variation",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Per-part and per-board deterministic colour and value variation",
    },
    // --- Light and shade ---
    DialSpec {
        name: "crevices",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Depth of painted ambient occlusion in seams, joints, and contact hollows",
    },
    DialSpec {
        name: "top_light",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Vertical bottom-to-top luminance gradient grounding the base and lifting the crown",
    },
    DialSpec {
        name: "highlights",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Painted hard graphic highlights on metal and glossy surfaces",
    },
    // --- Colour ---
    DialSpec {
        name: "harmony",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Pull every colour toward the shared `key` colour so a set of assets belongs together",
    },
    DialSpec {
        name: "posterize",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Quantize baked albedo colours into fewer graphic screenprint steps",
    },
    // --- Line ---
    DialSpec {
        name: "inner_lines",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Ink lines along interior creases, board seams, and hard geometric edges",
    },
    DialSpec {
        name: "line_color",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Shift ink outlines and inner lines from dark ink (0) to a darkened surface colour (1)",
    },
    DialSpec {
        name: "line_hand",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Hand-inked width swell, taper, and organic nib wobble on outlines and inner lines",
    },
];

/// Single fine-dial mapping inside a broad dial definition.
#[derive(Debug, Clone, Copy)]
pub struct BroadDialTarget {
    pub fine_dial: &'static str,
    pub at_zero: f64,
    pub at_one: f64,
}

/// High-level broad dial defined purely as data in `BROAD_DIALS`.
#[derive(Debug, Clone, Copy)]
pub struct BroadDialSpec {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub description: &'static str,
    pub targets: &'static [BroadDialTarget],
}

/// Single data table of broad dials. Setting any fine dial after a broad dial overrides that fine dial alone.
pub const BROAD_DIALS: &[BroadDialSpec] = &[
    BroadDialSpec {
        name: "realism",
        min: 0.0,
        max: 1.0,
        description: "Flat colour, cel bands and ink outlines at 0; full PBR surface detail and no outline at 1",
        targets: &[
            BroadDialTarget { fine_dial: "detail", at_zero: 0.0, at_one: 1.0 },
            BroadDialTarget { fine_dial: "bands", at_zero: 3.0, at_one: 0.0 },
            BroadDialTarget { fine_dial: "band_softness", at_zero: 0.08, at_one: 0.0 },
            BroadDialTarget { fine_dial: "outline", at_zero: 0.5, at_one: 0.0 },
            BroadDialTarget { fine_dial: "inner_lines", at_zero: 0.35, at_one: 0.0 },
            BroadDialTarget { fine_dial: "rim", at_zero: 0.25, at_one: 0.0 },
            BroadDialTarget { fine_dial: "shadow_amount", at_zero: 0.30, at_one: 0.0 },
            BroadDialTarget { fine_dial: "simplify", at_zero: 0.5, at_one: 0.0 },
            BroadDialTarget { fine_dial: "rounding", at_zero: 0.0, at_one: 0.003 },
            BroadDialTarget { fine_dial: "light", at_zero: 0.0, at_one: 0.0 },
            BroadDialTarget { fine_dial: "strokes", at_zero: 0.0, at_one: 0.0 },
        ],
    },
    BroadDialSpec {
        name: "age",
        min: 0.0,
        max: 1.0,
        description: "Brand-new at 0 to ancient at 1: weathering, crevices, dust, moss, board variation, and fading",
        targets: &[
            BroadDialTarget { fine_dial: "weathering", at_zero: 0.0, at_one: 1.0 },
            BroadDialTarget { fine_dial: "crevices", at_zero: 0.0, at_one: 0.65 },
            BroadDialTarget { fine_dial: "dust", at_zero: 0.0, at_one: 0.35 },
            BroadDialTarget { fine_dial: "moss", at_zero: 0.0, at_one: 0.30 },
            BroadDialTarget { fine_dial: "variation", at_zero: 0.0, at_one: 0.45 },
            BroadDialTarget { fine_dial: "saturation", at_zero: 0.50, at_one: 0.34 },
        ],
    },
    BroadDialSpec {
        name: "stylise",
        min: 0.0,
        max: 1.0,
        description: "Neutral shading at 0 to lush stylized art at 1: warmth, edge highlights, top light, saturation, brushwork",
        targets: &[
            BroadDialTarget { fine_dial: "warmth", at_zero: 0.0, at_one: 0.78 },
            BroadDialTarget { fine_dial: "edges", at_zero: 0.0, at_one: 0.75 },
            BroadDialTarget { fine_dial: "top_light", at_zero: 0.0, at_one: 0.65 },
            BroadDialTarget { fine_dial: "saturation", at_zero: 0.50, at_one: 0.70 },
            BroadDialTarget { fine_dial: "strokes", at_zero: 0.0, at_one: 0.55 },
            BroadDialTarget { fine_dial: "highlights", at_zero: 0.0, at_one: 0.45 },
        ],
    },
];

pub fn dial_spec(name: &str) -> Option<&'static DialSpec> {
    let norm = name.trim().to_ascii_lowercase().replace('-', "_");
    FINE_DIALS.iter().find(|d| d.name == norm)
}

pub fn broad_dial_spec(name: &str) -> Option<&'static BroadDialSpec> {
    let norm = name.trim().to_ascii_lowercase().replace('-', "_");
    let canonical = if norm == "stylize" { "stylise" } else { norm.as_str() };
    BROAD_DIALS.iter().find(|d| d.name == canonical)
}

pub const DEFAULT_HARMONY_KEY_HEX: &str = "#6c8ea8";

fn default_harmony_key() -> String {
    DEFAULT_HARMONY_KEY_HEX.to_string()
}

/// Complete dial point representing a visual look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookConfig {
    /// Named preset or catalogue entry this look started from (e.g. `"flat"`, `"toon"`, `"painted"`, `"realistic"`, `"custom"`).
    pub preset: String,
    pub detail: f64,
    pub light: f64,
    pub bands: f64,
    pub band_softness: f64,
    pub outline: f64,
    pub strokes: f64,
    pub edges: f64,
    pub warmth: f64,
    pub rim: f64,
    pub shadow_amount: f64,
    pub shadow: String,
    pub saturation: f64,
    pub contrast: f64,
    pub value: f64,
    pub gloss: f64,
    pub rounding: f64,
    pub simplify: f64,
    // --- Stage 5 extra fine dials ---
    #[serde(default)]
    pub weathering: f64,
    #[serde(default)]
    pub wetness: f64,
    #[serde(default)]
    pub snow: f64,
    #[serde(default)]
    pub moss: f64,
    #[serde(default)]
    pub dust: f64,
    #[serde(default)]
    pub variation: f64,
    #[serde(default)]
    pub crevices: f64,
    #[serde(default)]
    pub top_light: f64,
    #[serde(default)]
    pub highlights: f64,
    #[serde(default)]
    pub harmony: f64,
    #[serde(default = "default_harmony_key")]
    pub key: String,
    #[serde(default)]
    pub posterize: f64,
    #[serde(default)]
    pub inner_lines: f64,
    #[serde(default)]
    pub line_color: f64,
    #[serde(default)]
    pub line_hand: f64,
    /// Explicitly set broad dials (`realism`, `age`, `stylise`) recorded for `report["look"]["broad"]`.
    #[serde(default)]
    pub broad: BTreeMap<String, f64>,
    /// Direction words for baked-in painted light (default `"up left front"`).
    #[serde(default = "default_light_dir")]
    pub light_dir: String,
    /// Ink colour for silhouette outlines (default `"#1d1b22"`).
    #[serde(default = "default_outline_color")]
    pub outline_color: String,
    /// Optional explicit world-space outline thickness in metres (set only by legacy `mw.toon(outline=...)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_explicit_m: Option<f64>,
    /// Legacy `mw.painted(lit=True)` switch; kept so `mw.painted(lit=True)` stays byte-identical.
    #[serde(default, skip_serializing_if = "is_false")]
    pub painted_lit: bool,
    /// Internal marker preserving byte-identical legacy dispatch when no dial diverges from one of the 4 presets.
    #[serde(default, skip_serializing)]
    pub exact_legacy: Option<StyleKind>,
    /// `pipeline="dials"` (slice 27, round 3): stay on the dial pipeline at every dial position,
    /// exact preset values included, so a slider never jumps. JSON `"pipeline": "dials"`.
    #[serde(skip)]
    pub dials_pipeline: bool,
    /// Slice 27b: shape dials (`wobble`, `chunkiness`, `softness`, `faceting`, `detail_scale`),
    /// all 0 unless turned. Written to JSON as top-level keys only when turned.
    #[serde(skip)]
    pub shape: ShapeDials,
}

fn default_light_dir() -> String {
    "up left front".to_string()
}

fn default_outline_color() -> String {
    DEFAULT_TOON_OUTLINE_COLOR_HEX.to_string()
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl Default for LookConfig {
    fn default() -> Self {
        Self::for_preset(StyleKind::Flat)
    }
}

impl LookConfig {
    /// Named point for one of the four built-in style presets (`flat`, `toon`, `painted`, `realistic`).
    pub fn for_preset(kind: StyleKind) -> Self {
        match kind {
            StyleKind::Flat => Self {
                preset: "flat".to_string(),
                detail: 0.0,
                light: 0.0,
                bands: 0.0,
                band_softness: 0.0,
                outline: 0.0,
                strokes: 0.0,
                edges: 0.0,
                warmth: 0.0,
                rim: 0.0,
                shadow_amount: 0.0,
                shadow: DEFAULT_TOON_SHADOW_HEX.to_string(),
                saturation: 0.5,
                contrast: 0.5,
                value: 0.5,
                gloss: 0.0,
                rounding: 0.0,
                simplify: 0.0,
                weathering: 0.0,
                wetness: 0.0,
                snow: 0.0,
                moss: 0.0,
                dust: 0.0,
                variation: 0.0,
                crevices: 0.0,
                top_light: 0.0,
                highlights: 0.0,
                harmony: 0.0,
                key: default_harmony_key(),
                posterize: 0.0,
                inner_lines: 0.0,
                line_color: 0.0,
                line_hand: 0.0,
                broad: BTreeMap::new(),
                light_dir: default_light_dir(),
                outline_color: default_outline_color(),
                outline_explicit_m: None,
                painted_lit: false,
                dials_pipeline: false,
                shape: ShapeDials::default(),
                exact_legacy: Some(StyleKind::Flat),
            },
            StyleKind::Realistic => Self {
                preset: "realistic".to_string(),
                detail: 1.0,
                light: 0.0,
                bands: 0.0,
                band_softness: 0.0,
                outline: 0.0,
                strokes: 0.0,
                edges: 0.0,
                warmth: 0.0,
                rim: 0.0,
                shadow_amount: 0.0,
                shadow: DEFAULT_TOON_SHADOW_HEX.to_string(),
                saturation: 0.5,
                contrast: 0.5,
                value: 0.5,
                gloss: 0.0,
                rounding: 0.003,
                simplify: 0.0,
                weathering: 0.0,
                wetness: 0.0,
                snow: 0.0,
                moss: 0.0,
                dust: 0.0,
                variation: 0.0,
                crevices: 0.0,
                top_light: 0.0,
                highlights: 0.0,
                harmony: 0.0,
                key: default_harmony_key(),
                posterize: 0.0,
                inner_lines: 0.0,
                line_color: 0.0,
                line_hand: 0.0,
                broad: BTreeMap::new(),
                light_dir: default_light_dir(),
                outline_color: default_outline_color(),
                outline_explicit_m: None,
                painted_lit: false,
                dials_pipeline: false,
                shape: ShapeDials::default(),
                exact_legacy: Some(StyleKind::Realistic),
            },
            StyleKind::Painted => Self {
                preset: "painted".to_string(),
                detail: 0.25,
                light: 1.0,
                bands: 0.0,
                band_softness: 0.0,
                outline: 0.0,
                strokes: 0.5,
                edges: 0.6,
                warmth: 0.5,
                rim: 0.0,
                shadow_amount: 0.0,
                shadow: DEFAULT_TOON_SHADOW_HEX.to_string(),
                saturation: 0.5,
                contrast: 0.5,
                value: 0.5,
                gloss: 0.0,
                rounding: 0.003,
                simplify: 0.0,
                weathering: 0.0,
                wetness: 0.0,
                snow: 0.0,
                moss: 0.0,
                dust: 0.0,
                variation: 0.0,
                crevices: 0.0,
                top_light: 0.0,
                highlights: 0.0,
                harmony: 0.0,
                key: default_harmony_key(),
                posterize: 0.0,
                inner_lines: 0.0,
                line_color: 0.0,
                line_hand: 0.0,
                broad: BTreeMap::new(),
                light_dir: default_light_dir(),
                outline_color: default_outline_color(),
                outline_explicit_m: None,
                painted_lit: false,
                dials_pipeline: false,
                shape: ShapeDials::default(),
                exact_legacy: Some(StyleKind::Painted),
            },
            StyleKind::Toon => Self {
                preset: "toon".to_string(),
                detail: 0.0,
                light: 0.0,
                bands: DEFAULT_TOON_BANDS as f64,
                band_softness: 0.08,
                outline: 0.5,
                strokes: 0.0,
                edges: 0.0,
                warmth: 0.0,
                rim: DEFAULT_TOON_RIM,
                shadow_amount: DEFAULT_TOON_SHADOW_AMOUNT,
                shadow: DEFAULT_TOON_SHADOW_HEX.to_string(),
                saturation: 0.5,
                contrast: 0.5,
                value: 0.5,
                gloss: 0.0,
                rounding: 0.0,
                simplify: 0.5,
                weathering: 0.0,
                wetness: 0.0,
                snow: 0.0,
                moss: 0.0,
                dust: 0.0,
                variation: 0.0,
                crevices: 0.0,
                top_light: 0.0,
                highlights: 0.0,
                harmony: 0.0,
                key: default_harmony_key(),
                posterize: 0.0,
                inner_lines: 0.0,
                line_color: 0.0,
                line_hand: 0.0,
                broad: BTreeMap::new(),
                light_dir: default_light_dir(),
                outline_color: default_outline_color(),
                outline_explicit_m: None,
                painted_lit: false,
                dials_pipeline: false,
                shape: ShapeDials::default(),
                exact_legacy: Some(StyleKind::Toon),
            },
            StyleKind::Neutral => Self::for_preset(StyleKind::Flat),
        }
    }

    /// Construct a `LookConfig` from a preset name (`"flat"`, `"toon"`, `"painted"`, `"realistic"`).
    /// Rejects `"neutral"` with an explicit error.
    pub fn from_preset_name(name: &str) -> Result<Self, String> {
        let norm = name.trim().to_ascii_lowercase();
        match norm.as_str() {
            "flat" => Ok(Self::for_preset(StyleKind::Flat)),
            "realistic" => Ok(Self::for_preset(StyleKind::Realistic)),
            "painted" => Ok(Self::for_preset(StyleKind::Painted)),
            "toon" => Ok(Self::for_preset(StyleKind::Toon)),
            "neutral" => Err(
                "look: 'neutral' is an export mode, not a look; use style='neutral' without look="
                    .to_string(),
            ),
            _ => Err(format!(
                "look: unknown look preset {name:?}; built-in presets are 'flat', 'realistic', 'painted', 'toon'"
            )),
        }
    }

    /// Construct the effective `LookConfig` for a legacy `style=` + optional `PaintedConfig` / `ToonConfig`.
    pub fn from_legacy(
        style: StyleKind,
        painted: &PaintedConfig,
        toon: Option<&ToonConfig>,
    ) -> Self {
        let mut cfg = Self::for_preset(style);
        match style {
            StyleKind::Painted => {
                cfg.light_dir = painted.light.clone();
                cfg.warmth = painted.warmth;
                cfg.edges = painted.edges;
                cfg.strokes = painted.strokes;
                cfg.painted_lit = painted.lit;
                cfg.light = if painted.lit { 0.80 } else { 1.0 };
                cfg.exact_legacy = Some(StyleKind::Painted);
            }
            StyleKind::Toon => {
                if let Some(t) = toon {
                    cfg.bands = t.bands as f64;
                    cfg.shadow = t.shadow.hex.clone();
                    cfg.shadow_amount = t.shadow_amount;
                    cfg.rim = t.rim;
                    cfg.outline = if t.outline <= 0.0 {
                        0.0
                    } else if !t.outline_explicit {
                        0.5
                    } else {
                        ((t.outline / DEFAULT_TOON_OUTLINE_M) * 0.5).clamp(0.0, 1.0)
                    };
                    cfg.outline_explicit_m = if t.outline_explicit {
                        Some(t.outline)
                    } else {
                        None
                    };
                    cfg.outline_color = t.outline_color.hex.clone();
                }
                cfg.exact_legacy = Some(StyleKind::Toon);
            }
            StyleKind::Flat | StyleKind::Realistic | StyleKind::Neutral => {}
        }
        cfg
    }

    /// Validate all dial ranges and colour/direction fields.
    pub fn validate(&self) -> Result<(), String> {
        for spec in FINE_DIALS {
            let v = self.get_dial(spec.name).unwrap();
            if !v.is_finite() || v < spec.min || v > spec.max {
                return Err(format!(
                    "{}: invalid value {}; must be in [{}, {}]",
                    spec.name, v, spec.min, spec.max
                ));
            }
        }
        Color::parse(&self.shadow)
            .map_err(|e| format!("shadow: invalid colour {:?}: {e}", self.shadow))?;
        Color::parse(&self.key)
            .map_err(|e| format!("key: invalid colour {:?}: {e}", self.key))?;
        Color::parse(&self.outline_color).map_err(|e| {
            format!(
                "outline_color: invalid colour {:?}: {e}",
                self.outline_color
            )
        })?;
        parse_light_direction(&self.light_dir)?;
        self.shape.validate()?;
        for (bk, &bv) in &self.broad {
            let bspec = broad_dial_spec(bk).ok_or_else(|| {
                format!("look: unknown broad dial {bk:?}")
            })?;
            if !bv.is_finite() || bv < bspec.min || bv > bspec.max {
                return Err(format!(
                    "{}: invalid value {}; must be in [{}, {}]",
                    bspec.name, bv, bspec.min, bspec.max
                ));
            }
        }
        if let Some(w) = self.outline_explicit_m {
            if !w.is_finite() || w < 0.0 {
                return Err(format!(
                    "outline_explicit_m: invalid value {w}; must be finite >= 0"
                ));
            }
        }
        Ok(())
    }

    /// Read a numeric dial value by name.
    pub fn get_dial(&self, name: &str) -> Option<f64> {
        match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "detail" => Some(self.detail),
            "light" => Some(self.light),
            "bands" => Some(self.bands),
            "band_softness" => Some(self.band_softness),
            "outline" => Some(self.outline),
            "strokes" => Some(self.strokes),
            "edges" => Some(self.edges),
            "warmth" => Some(self.warmth),
            "rim" => Some(self.rim),
            "shadow_amount" => Some(self.shadow_amount),
            "saturation" => Some(self.saturation),
            "contrast" => Some(self.contrast),
            "value" => Some(self.value),
            "gloss" => Some(self.gloss),
            "rounding" => Some(self.rounding),
            "simplify" => Some(self.simplify),
            "weathering" => Some(self.weathering),
            "wetness" => Some(self.wetness),
            "snow" => Some(self.snow),
            "moss" => Some(self.moss),
            "dust" => Some(self.dust),
            "variation" => Some(self.variation),
            "crevices" => Some(self.crevices),
            "top_light" => Some(self.top_light),
            "highlights" => Some(self.highlights),
            "harmony" => Some(self.harmony),
            "posterize" => Some(self.posterize),
            "inner_lines" => Some(self.inner_lines),
            "line_color" => Some(self.line_color),
            "line_hand" => Some(self.line_hand),
            other => self.shape.get(other),
        }
    }

    /// This look with every shape dial at 0 (slice 27b: used once the asset itself is shaped).
    pub fn without_shape(&self) -> Self {
        let mut out = self.clone();
        out.shape = ShapeDials::default();
        out
    }

    /// Apply a broad dial (`realism`, `age`, `stylise`) from the `BROAD_DIALS` data table,
    /// recording it in `self.broad` and updating all constituent fine dials.
    pub fn set_broad_dial(&mut self, name: &str, val: f64) -> Result<(), String> {
        let spec = broad_dial_spec(name).ok_or_else(|| {
            let valid: Vec<&str> = BROAD_DIALS.iter().map(|b| b.name).collect();
            format!(
                "look: unknown broad dial {name:?}; valid broad dials are {}",
                valid.join(", ")
            )
        })?;
        if !val.is_finite() || val < spec.min || val > spec.max {
            return Err(format!(
                "{}: invalid value {}; must be in [{}, {}]",
                spec.name, val, spec.min, spec.max
            ));
        }
        let t = ((val - spec.min) / (spec.max - spec.min).max(1e-9)).clamp(0.0, 1.0);
        for target in spec.targets {
            let fine_val = target.at_zero + (target.at_one - target.at_zero) * t;
            self.set_dial(target.fine_dial, fine_val)?;
        }
        self.broad.insert(spec.name.to_string(), val);
        self.recompute_exact_legacy();
        Ok(())
    }

    /// Set a numeric dial value (fine or broad) by name with range validation.
    pub fn set_dial(&mut self, name: &str, val: f64) -> Result<(), String> {
        let norm = name.trim().to_ascii_lowercase().replace('-', "_");
        if broad_dial_spec(&norm).is_some() {
            return self.set_broad_dial(&norm, val);
        }
        // Slice 27b: shape dials change geometry, never which pipeline a look builds with.
        if self.shape.set(&norm, val)? {
            return Ok(());
        }
        let spec = dial_spec(&norm).ok_or_else(|| {
            let mut valid: Vec<&str> = BROAD_DIALS.iter().map(|d| d.name).collect();
            valid.extend(FINE_DIALS.iter().map(|d| d.name));
            valid.extend(SHAPE_DIALS.iter().map(|d| d.name));
            format!(
                "look: unknown dial {name:?}; valid dials are {}",
                valid.join(", ")
            )
        })?;
        if !val.is_finite() || val < spec.min || val > spec.max {
            return Err(format!(
                "{}: invalid value {}; must be in [{}, {}]",
                spec.name, val, spec.min, spec.max
            ));
        }
        match spec.name {
            "detail" => self.detail = val,
            "light" => self.light = val,
            "bands" => self.bands = val,
            "band_softness" => self.band_softness = val,
            "outline" => {
                self.outline = val;
                self.outline_explicit_m = None;
            }
            "strokes" => self.strokes = val,
            "edges" => self.edges = val,
            "warmth" => self.warmth = val,
            "rim" => self.rim = val,
            "shadow_amount" => self.shadow_amount = val,
            "saturation" => self.saturation = val,
            "contrast" => self.contrast = val,
            "value" => self.value = val,
            "gloss" => self.gloss = val,
            "rounding" => self.rounding = val,
            "simplify" => self.simplify = val,
            "weathering" => self.weathering = val,
            "wetness" => self.wetness = val,
            "snow" => self.snow = val,
            "moss" => self.moss = val,
            "dust" => self.dust = val,
            "variation" => self.variation = val,
            "crevices" => self.crevices = val,
            "top_light" => self.top_light = val,
            "highlights" => self.highlights = val,
            "harmony" => self.harmony = val,
            "posterize" => self.posterize = val,
            "inner_lines" => self.inner_lines = val,
            "line_color" => self.line_color = val,
            "line_hand" => self.line_hand = val,
            _ => unreachable!(),
        }
        self.recompute_exact_legacy();
        Ok(())
    }

    /// Check whether every dial and setting exactly matches one of the four legacy presets.
    pub fn recompute_exact_legacy(&mut self) {
        self.exact_legacy = None;
        if self.dials_pipeline {
            return;
        }
        for kind in [
            StyleKind::Flat,
            StyleKind::Realistic,
            StyleKind::Painted,
            StyleKind::Toon,
        ] {
            if self.dials_equal_preset(kind) {
                self.exact_legacy = Some(kind);
                return;
            }
        }
    }

    pub fn dials_equal_preset(&self, kind: StyleKind) -> bool {
        let p = Self::for_preset(kind);
        let eps = 1e-9;
        (self.detail - p.detail).abs() <= eps
            && (self.light - p.light).abs() <= eps
            && (self.bands - p.bands).abs() <= eps
            && (self.band_softness - p.band_softness).abs() <= eps
            && (self.outline - p.outline).abs() <= eps
            && (self.strokes - p.strokes).abs() <= eps
            && (self.edges - p.edges).abs() <= eps
            && (self.warmth - p.warmth).abs() <= eps
            && (self.rim - p.rim).abs() <= eps
            && (self.shadow_amount - p.shadow_amount).abs() <= eps
            && self.shadow.eq_ignore_ascii_case(&p.shadow)
            && (self.saturation - p.saturation).abs() <= eps
            && (self.contrast - p.contrast).abs() <= eps
            && (self.value - p.value).abs() <= eps
            && (self.gloss - p.gloss).abs() <= eps
            && (self.rounding - p.rounding).abs() <= eps
            && (self.simplify - p.simplify).abs() <= eps
            && (self.weathering - p.weathering).abs() <= eps
            && (self.wetness - p.wetness).abs() <= eps
            && (self.snow - p.snow).abs() <= eps
            && (self.moss - p.moss).abs() <= eps
            && (self.dust - p.dust).abs() <= eps
            && (self.variation - p.variation).abs() <= eps
            && (self.crevices - p.crevices).abs() <= eps
            && (self.top_light - p.top_light).abs() <= eps
            && (self.highlights - p.highlights).abs() <= eps
            && (self.harmony - p.harmony).abs() <= eps
            && self.key.eq_ignore_ascii_case(&p.key)
            && (self.posterize - p.posterize).abs() <= eps
            && (self.inner_lines - p.inner_lines).abs() <= eps
            && (self.line_color - p.line_color).abs() <= eps
            && (self.line_hand - p.line_hand).abs() <= eps
            && self.light_dir.eq_ignore_ascii_case(&p.light_dir)
            && self.outline_color.eq_ignore_ascii_case(&p.outline_color)
            && self.outline_explicit_m.is_none()
            && !self.painted_lit
    }

    /// Linearly interpolate every dial between `a` and `b` at factor `t` in `[0.0, 1.0]`.
    pub fn mix(a: &Self, b: &Self, t: f64) -> Result<Self, String> {
        if !t.is_finite() || !(0.0..=1.0).contains(&t) {
            return Err(format!("t: invalid mix factor {t}; must be in [0.0, 1.0]"));
        }
        if t == 0.0 {
            return Ok(a.clone());
        }
        if t == 1.0 {
            return Ok(b.clone());
        }
        let lerp = |x: f64, y: f64| x + (y - x) * t;
        let lerp_hex = |ha: &str, hb: &str| -> String {
            let ca = Color::parse(ha).unwrap_or_else(|_| Color::parse("#3a4a6a").unwrap());
            let cb = Color::parse(hb).unwrap_or_else(|_| Color::parse("#3a4a6a").unwrap());
            let r = (ca.r as f64 + (cb.r as f64 - ca.r as f64) * t)
                .round()
                .clamp(0.0, 255.0) as u8;
            let g = (ca.g as f64 + (cb.g as f64 - ca.g as f64) * t)
                .round()
                .clamp(0.0, 255.0) as u8;
            let bl = (ca.b as f64 + (cb.b as f64 - ca.b as f64) * t)
                .round()
                .clamp(0.0, 255.0) as u8;
            format!("#{r:02x}{g:02x}{bl:02x}")
        };
        let mut mixed_broad = BTreeMap::new();
        for (k, &va) in &a.broad {
            if let Some(&vb) = b.broad.get(k) {
                mixed_broad.insert(k.clone(), lerp(va, vb));
            }
        }
        let mut out = Self {
            preset: format!("mix({}, {}, {:.2})", a.preset, b.preset, t),
            detail: lerp(a.detail, b.detail),
            light: lerp(a.light, b.light),
            bands: lerp(a.bands, b.bands),
            band_softness: lerp(a.band_softness, b.band_softness),
            outline: lerp(a.outline, b.outline),
            strokes: lerp(a.strokes, b.strokes),
            edges: lerp(a.edges, b.edges),
            warmth: lerp(a.warmth, b.warmth),
            rim: lerp(a.rim, b.rim),
            shadow_amount: lerp(a.shadow_amount, b.shadow_amount),
            shadow: lerp_hex(&a.shadow, &b.shadow),
            saturation: lerp(a.saturation, b.saturation),
            contrast: lerp(a.contrast, b.contrast),
            value: lerp(a.value, b.value),
            gloss: lerp(a.gloss, b.gloss),
            rounding: lerp(a.rounding, b.rounding),
            simplify: lerp(a.simplify, b.simplify),
            weathering: lerp(a.weathering, b.weathering),
            wetness: lerp(a.wetness, b.wetness),
            snow: lerp(a.snow, b.snow),
            moss: lerp(a.moss, b.moss),
            dust: lerp(a.dust, b.dust),
            variation: lerp(a.variation, b.variation),
            crevices: lerp(a.crevices, b.crevices),
            top_light: lerp(a.top_light, b.top_light),
            highlights: lerp(a.highlights, b.highlights),
            harmony: lerp(a.harmony, b.harmony),
            key: lerp_hex(&a.key, &b.key),
            posterize: lerp(a.posterize, b.posterize),
            inner_lines: lerp(a.inner_lines, b.inner_lines),
            line_color: lerp(a.line_color, b.line_color),
            line_hand: lerp(a.line_hand, b.line_hand),
            broad: mixed_broad,
            light_dir: if t < 0.5 {
                a.light_dir.clone()
            } else {
                b.light_dir.clone()
            },
            outline_color: lerp_hex(&a.outline_color, &b.outline_color),
            outline_explicit_m: None,
            painted_lit: if t < 0.5 { a.painted_lit } else { b.painted_lit },
            dials_pipeline: a.dials_pipeline || b.dials_pipeline,
            shape: ShapeDials::lerp(&a.shape, &b.shape, t),
            exact_legacy: None,
        };
        out.recompute_exact_legacy();
        Ok(out)
    }

    /// Parse a `LookConfig` from a JSON string (preset name or dial dict or saved look file).
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let val: Value =
            serde_json::from_str(raw).map_err(|e| format!("look: invalid JSON: {e}"))?;
        Self::from_json_value(&val)
    }

    /// Serialize this `LookConfig` to compact JSON.
    pub fn to_json_string(&self) -> Result<String, String> {
        if !self.dials_pipeline && !self.shape.any() {
            return serde_json::to_string(self).map_err(|e| format!("look: failed to serialize: {e}"));
        }
        let mut v = serde_json::to_value(self).map_err(|e| format!("look: failed to serialize: {e}"))?;
        if let Value::Object(m) = &mut v {
            if self.dials_pipeline {
                m.insert("pipeline".to_string(), Value::String("dials".to_string()));
            }
            for spec in SHAPE_DIALS {
                let val = self.shape.get(spec.name).unwrap_or(0.0);
                if val > 0.0 {
                    m.insert(spec.name.to_string(), serde_json::json!(val));
                }
            }
        }
        serde_json::to_string(&v).map_err(|e| format!("look: failed to serialize: {e}"))
    }

    /// Set the pipeline: `"dials"` stays on the dial pipeline at every dial position; `"auto"`
    /// (the default) uses the old style pipelines when the dials equal a preset exactly.
    pub fn set_pipeline(&mut self, pipeline: &str) -> Result<(), String> {
        match pipeline.trim().to_ascii_lowercase().as_str() {
            "dials" => self.dials_pipeline = true,
            "auto" => self.dials_pipeline = false,
            other => {
                return Err(format!(
                    "pipeline: invalid value {other:?}; expected \"dials\" or \"auto\""
                ))
            }
        }
        self.recompute_exact_legacy();
        Ok(())
    }

    /// Save this look to a JSON file on disk with optional catalogue metadata.
    pub fn save_json_file(
        &self,
        path: Option<&str>,
        name: Option<&str>,
        labels: Option<Vec<String>>,
        description: Option<&str>,
        good_for: Option<&str>,
    ) -> Result<String, String> {
        let entry_name = name.unwrap_or(&self.preset).trim().to_string();
        let target_path = match path {
            Some(p) if !p.trim().is_empty() => std::path::PathBuf::from(p),
            _ => {
                if entry_name.is_empty() {
                    return Err("save: provide a file path or a non-empty name=".to_string());
                }
                std::path::PathBuf::from("looks").join(format!("{entry_name}.json"))
            }
        };
        if let Some(parent) = target_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("save: failed to create directory: {e}"))?;
            }
        }
        let report = self.to_report();
        let mut payload = serde_json::json!({
            "name": entry_name,
            "labels": labels.unwrap_or_default(),
            "description": description.unwrap_or(""),
            "good_for": good_for.unwrap_or(""),
            "preset": self.preset,
            "broad": report.broad,
            "dials": report.dials,
        });
        // Slice 27b: turned shape dials are saved among the dials (absent when none is).
        if let Some(Value::Object(d)) = payload.get_mut("dials") {
            for (k, v) in self.shape.to_map() {
                d.insert(k, serde_json::json!(v));
            }
        }
        let text = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("save: failed to serialize: {e}"))?;
        std::fs::write(&target_path, format!("{text}\n"))
            .map_err(|e| format!("save: failed to write {}: {e}", target_path.display()))?;
        Ok(target_path.to_string_lossy().to_string())
    }

    /// Construct a `LookConfig` from a JSON object (e.g. CLI/worker/MCP `look={...}` or saved look file).
    pub fn from_json_value(val: &Value) -> Result<Self, String> {
        match val {
            Value::String(s) => Self::from_preset_name(s),
            Value::Object(map) => Self::from_json_map(map),
            _ => Err(format!(
                "look: expected a look name string or dial dictionary, got {val}"
            )),
        }
    }

    pub fn from_json_map(map: &Map<String, Value>) -> Result<Self, String> {
        // Support saved look envelope `{"name": ..., "dials": {...}}` as well as flat `{"preset": ..., "outline": 0.3}`.
        let mut cfg = if let Some(p) = map.get("preset").and_then(|v| v.as_str()) {
            match Self::from_preset_name(p) {
                Ok(c) => c,
                // A full dial dump whose `preset` names a catalogue look (e.g. `"storybook"`,
                // written by `Look.to_json()`): every fine dial is present, so start from
                // `flat` and keep the look's own name for `report["look"]["preset"]`.
                Err(e) => {
                    let broad_targets: Vec<&str> = BROAD_DIALS
                        .iter()
                        .filter(|b| map.keys().any(|k| broad_dial_spec(k).is_some_and(|s| s.name == b.name)))
                        .flat_map(|b| b.targets.iter().map(|t| t.fine_dial))
                        .collect();
                    let complete = FINE_DIALS
                        .iter()
                        .all(|d| map.contains_key(d.name) || broad_targets.contains(&d.name));
                    let lower = p.trim().to_ascii_lowercase();
                    if !complete || lower == "neutral" {
                        return Err(e);
                    }
                    let mut base = Self::for_preset(StyleKind::Flat);
                    base.preset = p.trim().to_string();
                    base.exact_legacy = None;
                    base
                }
            }
        } else if let Some(dials_obj) = map.get("dials").and_then(|v| v.as_object()) {
            let mut base = if let Some(p) = dials_obj.get("preset").and_then(|v| v.as_str()) {
                Self::from_preset_name(p)?
            } else {
                Self::for_preset(StyleKind::Realistic)
            };
            base.apply_json_dials(dials_obj)?;
            if let Some(name) = map.get("name").and_then(|v| v.as_str()) {
                base.preset = name.to_string();
            }
            base.validate()?;
            return Ok(base);
        } else if map.contains_key("lit") || map.contains_key("painted_lit") {
            // Slice 73: `{"lit": true}` (e.g. in `house_style.json`) means lit painted.
            Self::for_preset(StyleKind::Painted)
        } else {
            let mut base = Self::for_preset(StyleKind::Flat);
            base.preset = "custom".to_string();
            base.exact_legacy = None;
            base
        };

        cfg.apply_json_dials(map)?;
        cfg.validate()?;
        Ok(cfg)
    }

    fn apply_json_dials(&mut self, map: &Map<String, Value>) -> Result<(), String> {
        // 0. Preserve any stored `broad` metadata dict first (without overwriting fine dials)
        if let Some(broad_obj) = map.get("broad").and_then(|v| v.as_object()) {
            for (bk, bv) in broad_obj {
                let bspec = broad_dial_spec(bk).ok_or_else(|| {
                    format!("look: unknown broad dial {bk:?}")
                })?;
                let num = bv.as_f64().ok_or_else(|| {
                    format!("{}: expected a number, got {bv}", bspec.name)
                })?;
                if !num.is_finite() || num < bspec.min || num > bspec.max {
                    return Err(format!(
                        "{}: invalid value {num}; must be in [{}, {}]",
                        bspec.name, bspec.min, bspec.max
                    ));
                }
                self.broad.insert(bspec.name.to_string(), num);
            }
        }

        // 1. Apply any explicit top-level broad dials first (in deterministic order) so fine
        //    dials passed alongside a broad dial always override that fine dial alone.
        for bspec in BROAD_DIALS {
            for (k, v) in map {
                if broad_dial_spec(k).is_some_and(|s| s.name == bspec.name) {
                    let num = v.as_f64().ok_or_else(|| {
                        format!("{}: expected a number, got {v}", bspec.name)
                    })?;
                    self.set_broad_dial(bspec.name, num)?;
                }
            }
        }

        // 2. Apply explicit fine dials, colour/direction fields, and switches (overriding any
        //    fine values populated by a broad dial above).
        for (k, v) in map {
            if broad_dial_spec(k).is_some() {
                continue;
            }
            match k.as_str() {
                "preset" | "name" | "labels" | "description" | "good_for" | "look_measured"
                | "own" | "broad" | "dials" | "source" | "pictures" => continue,
                "shadow" => {
                    if let Some(s) = v.as_str() {
                        let parsed = Color::parse(s)
                            .map_err(|e| format!("shadow: invalid colour {s:?}: {e}"))?;
                        self.shadow = parsed.hex;
                        self.recompute_exact_legacy();
                    } else if let Some(num) = v.as_f64() {
                        self.set_dial("shadow_amount", num)?;
                    } else {
                        return Err(format!(
                            "shadow: expected a hex colour string or float in [0, 1], got {v}"
                        ));
                    }
                }
                "key" => {
                    let s = v.as_str().ok_or_else(|| {
                        format!("key: expected a hex colour string, got {v}")
                    })?;
                    let parsed = Color::parse(s)
                        .map_err(|e| format!("key: invalid colour {s:?}: {e}"))?;
                    self.key = parsed.hex;
                    self.recompute_exact_legacy();
                }
                "outline_color" => {
                    let s = v.as_str().ok_or_else(|| {
                        format!("outline_color: expected a hex colour string, got {v}")
                    })?;
                    let parsed = Color::parse(s)
                        .map_err(|e| format!("outline_color: invalid colour {s:?}: {e}"))?;
                    self.outline_color = parsed.hex;
                    self.recompute_exact_legacy();
                }
                "light_dir" => {
                    let s = v.as_str().ok_or_else(|| {
                        format!("light_dir: expected a direction string, got {v}")
                    })?;
                    let (canon, _) = parse_light_direction(s)?;
                    self.light_dir = canon;
                    self.recompute_exact_legacy();
                }
                "pipeline" => {
                    let s = v.as_str().ok_or_else(|| {
                        format!("pipeline: expected \"dials\" or \"auto\", got {v}")
                    })?;
                    self.set_pipeline(s)?;
                }
                "painted_lit" | "lit" => {
                    let b = v.as_bool().ok_or_else(|| {
                        format!("{k}: expected a boolean, got {v}")
                    })?;
                    self.painted_lit = b;
                    if !map.contains_key("light") {
                        if b && self.light >= LIGHT_UNLIT_SWITCH {
                            self.light = 0.80;
                        } else if !b && self.preset == "painted" && self.light < LIGHT_UNLIT_SWITCH {
                            self.light = 1.0;
                        }
                    }
                    self.recompute_exact_legacy();
                }
                other => {
                    let num = v.as_f64().ok_or_else(|| {
                        if dial_spec(other).is_some() || shape_dial_spec(other).is_some() {
                            format!("{other}: expected a number, got {v}")
                        } else {
                            let mut valid: Vec<&str> =
                                BROAD_DIALS.iter().map(|d| d.name).collect();
                            valid.extend(FINE_DIALS.iter().map(|d| d.name));
                            valid.extend(SHAPE_DIALS.iter().map(|d| d.name));
                            format!(
                                "look: unknown dial {other:?}; valid dials are {}",
                                valid.join(", ")
                            )
                        }
                    })?;
                    self.set_dial(other, num)?;
                }
            }
        }
        Ok(())
    }

    /// Deterministic hash mixed into bake/render cache keys.
    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        fn mix_f64(h: &mut u64, v: f64) {
            mix(h, (v * 1_000_000.0).round() as i64 as u64);
        }
        mix(h, 0x4c4f_4f4b_5631_0001_u64); // "LOOKV1"
        mix_f64(h, self.detail);
        mix_f64(h, self.light);
        mix_f64(h, self.bands);
        mix_f64(h, self.band_softness);
        mix_f64(h, self.outline);
        mix_f64(h, self.strokes);
        mix_f64(h, self.edges);
        mix_f64(h, self.warmth);
        mix_f64(h, self.rim);
        mix_f64(h, self.shadow_amount);
        mix_f64(h, self.saturation);
        mix_f64(h, self.contrast);
        mix_f64(h, self.value);
        mix_f64(h, self.gloss);
        mix_f64(h, self.rounding);
        mix_f64(h, self.simplify);
        mix_f64(h, self.weathering);
        mix_f64(h, self.wetness);
        mix_f64(h, self.snow);
        mix_f64(h, self.moss);
        mix_f64(h, self.dust);
        mix_f64(h, self.variation);
        mix_f64(h, self.crevices);
        mix_f64(h, self.top_light);
        mix_f64(h, self.highlights);
        mix_f64(h, self.harmony);
        mix_f64(h, self.posterize);
        mix_f64(h, self.inner_lines);
        mix_f64(h, self.line_color);
        mix_f64(h, self.line_hand);
        for b in self.key.as_bytes() {
            mix(h, *b as u64);
        }
        for b in self.shadow.as_bytes() {
            mix(h, *b as u64);
        }
        for b in self.outline_color.as_bytes() {
            mix(h, *b as u64);
        }
        for b in self.light_dir.as_bytes() {
            mix(h, *b as u64);
        }
        mix(h, self.painted_lit as u64);
        if let Some(w) = self.outline_explicit_m {
            mix(h, 1);
            mix_f64(h, w);
        }
        if self.shape.any() {
            mix(h, 0x5348_4150_4537_0062); // "SHAPE" (slice 27b), only when turned
            for spec in SHAPE_DIALS {
                mix_f64(h, self.shape.get(spec.name).unwrap_or(0.0));
            }
        }
    }

    /// True if glTF export should use `KHR_materials_unlit` (declared switch at `light >= 0.85`).
    pub fn exports_unlit(&self) -> bool {
        self.light >= LIGHT_UNLIT_SWITCH && !self.painted_lit
    }

    /// True if inverted-hull outline geometry should be generated (declared switch at `outline > 0`).
    pub fn has_outline(&self) -> bool {
        self.outline > OUTLINE_GEOMETRY_SWITCH
            || self.outline_explicit_m.is_some_and(|w| w > 0.0)
    }

    /// How far bevelled parts take the realistic style's weighted normals (slice 21): 0 up to
    /// `detail` 0.5, rising linearly to 1 at `detail` 1 (the realistic preset).
    pub fn weighted_normals_mix(&self) -> f64 {
        ((self.detail - 0.5) / 0.5).clamp(0.0, 1.0)
    }

    /// True if `detail("fine")` parts should be omitted (declared switch at `simplify >= 0.5`).
    pub fn drops_fine_detail(&self) -> bool {
        self.simplify >= SIMPLIFY_DROP_FINE_SWITCH
    }

    /// The scene style implied by this look's dials and export family:
    /// - `LookExport::Flat` -> `StyleKind::Flat` (vertex colours, tufts for cards)
    /// - `LookExport::Toon` -> `StyleKind::Toon` (cel shading + vertex colours, tufts for cards)
    /// - `LookExport::Atlas` -> `StyleKind::Painted` when unlit/painted (`exports_unlit()` or
    ///   `painted_lit`), else `StyleKind::Realistic` (baked atlas, per-texel cover, alpha cards).
    pub fn effective_style(&self) -> StyleKind {
        match crate::look_export::look_export(self) {
            crate::look_export::LookExport::Flat => StyleKind::Flat,
            crate::look_export::LookExport::Toon => StyleKind::Toon,
            crate::look_export::LookExport::Atlas => {
                if self.exports_unlit() || self.painted_lit {
                    StyleKind::Painted
                } else {
                    StyleKind::Realistic
                }
            }
        }
    }

    /// Convert into a `ToonConfig` for outline generation and glTF toon extras.
    pub fn to_toon_config(&self, bounding_radius: f64) -> ToonConfig {
        let shadow_c = Color::parse(&self.shadow)
            .unwrap_or_else(|_| Color::parse(DEFAULT_TOON_SHADOW_HEX).unwrap());
        let outline_c = Color::parse(&self.outline_color)
            .unwrap_or_else(|_| Color::parse(DEFAULT_TOON_OUTLINE_COLOR_HEX).unwrap());
        let width_m = if let Some(explicit) = self.outline_explicit_m {
            explicit
        } else if self.outline > 0.0 {
            (bounding_radius.max(1e-4) * self.outline * OUTLINE_DIAL_MAX_RATIO).max(1e-5)
        } else {
            0.0
        };
        let bands_u8 = if self.bands >= BANDS_TOON_META_SWITCH { 3 } else { 2 };
        ToonConfig {
            bands: bands_u8,
            shadow: shadow_c,
            shadow_amount: self.shadow_amount,
            rim: self.rim,
            outline: width_m,
            outline_explicit: true,
            outline_color: outline_c,
        }
    }

    /// Produce the JSON-serializable report payload (`report["look"]`) listing both broad and fine levels.
    pub fn to_report(&self) -> LookReport {
        let broad = self
            .broad
            .iter()
            .map(|(k, &v)| (k.clone(), round4(v)))
            .collect();
        LookReport {
            preset: self.preset.clone(),
            broad,
            dials: LookDialsReport {
                detail: round4(self.detail),
                light: round4(self.light),
                bands: round4(self.bands),
                band_softness: round4(self.band_softness),
                outline: round4(self.outline),
                strokes: round4(self.strokes),
                edges: round4(self.edges),
                warmth: round4(self.warmth),
                rim: round4(self.rim),
                shadow_amount: round4(self.shadow_amount),
                shadow: self.shadow.clone(),
                saturation: round4(self.saturation),
                contrast: round4(self.contrast),
                value: round4(self.value),
                gloss: round4(self.gloss),
                rounding: round4(self.rounding),
                simplify: round4(self.simplify),
                weathering: round4(self.weathering),
                wetness: round4(self.wetness),
                snow: round4(self.snow),
                moss: round4(self.moss),
                dust: round4(self.dust),
                variation: round4(self.variation),
                crevices: round4(self.crevices),
                top_light: round4(self.top_light),
                highlights: round4(self.highlights),
                harmony: round4(self.harmony),
                key: self.key.clone(),
                posterize: round4(self.posterize),
                inner_lines: round4(self.inner_lines),
                line_color: round4(self.line_color),
                line_hand: round4(self.line_hand),
                light_dir: self.light_dir.clone(),
                outline_color: self.outline_color.clone(),
            },
            pipeline: self.dials_pipeline.then(|| "dials".to_string()),
            shape: self.shape.any().then(|| self.shape.to_map()),
        }
    }
}

/// Serialized fine dial values inside `report["look"]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookDialsReport {
    pub detail: f64,
    pub light: f64,
    pub bands: f64,
    pub band_softness: f64,
    pub outline: f64,
    pub strokes: f64,
    pub edges: f64,
    pub warmth: f64,
    pub rim: f64,
    pub shadow_amount: f64,
    pub shadow: String,
    pub saturation: f64,
    pub contrast: f64,
    pub value: f64,
    pub gloss: f64,
    pub rounding: f64,
    pub simplify: f64,
    pub weathering: f64,
    pub wetness: f64,
    pub snow: f64,
    pub moss: f64,
    pub dust: f64,
    pub variation: f64,
    pub crevices: f64,
    pub top_light: f64,
    pub highlights: f64,
    pub harmony: f64,
    pub key: String,
    pub posterize: f64,
    pub inner_lines: f64,
    pub line_color: f64,
    pub line_hand: f64,
    pub light_dir: String,
    pub outline_color: String,
}

/// Top-level `report["look"]` entry listing both broad and fine levels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookReport {
    pub preset: String,
    #[serde(default)]
    pub broad: BTreeMap<String, f64>,
    pub dials: LookDialsReport,
    /// `"dials"` when the look asked to stay on the dial pipeline (slice 27, round 3); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<String>,
    /// Slice 27b: the turned shape dials (`wobble`, `chunkiness`, ...); absent when none is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<BTreeMap<String, f64>>,
}

/// Image-space and material measurements of the rendered look (`report["look_measured"]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookMeasured {
    pub mean_saturation: f64,
    pub value_contrast: f64,
    pub outline_width_px: f64,
    pub crevice_darkness: f64,
    pub gloss: f64,
}
