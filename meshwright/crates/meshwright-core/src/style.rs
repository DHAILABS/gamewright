use serde::{Deserialize, Serialize};

/// Rendering & material realisation style profile.
///
/// Later slices will extend this enum with `Painted` and `Toon` without scattering
/// style-specific boolean flags across the codebase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleKind {
    #[default]
    Flat,
    Realistic,
    Painted,
    Toon,
    Neutral,
}

impl StyleKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "flat" => Ok(Self::Flat),
            "realistic" => Ok(Self::Realistic),
            "painted" => Ok(Self::Painted),
            "toon" => Ok(Self::Toon),
            "neutral" => Ok(Self::Neutral),
            _ => Err(format!(
                "style: unknown style {raw:?}; valid styles are 'flat', 'realistic', 'painted', 'toon', 'neutral'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Realistic => "realistic",
            Self::Painted => "painted",
            Self::Toon => "toon",
            Self::Neutral => "neutral",
        }
    }

    pub fn profile(self) -> StyleProfile {
        StyleProfile::for_kind(self)
    }
}

/// Texture baking quality preset controlling the baked PBR atlas resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BakeQuality {
    Draft,
    #[default]
    Standard,
    Final,
}

impl BakeQuality {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "draft" => Ok(Self::Draft),
            "standard" | "default" | "normal" => Ok(Self::Standard),
            "final" => Ok(Self::Final),
            _ => Err(format!(
                "quality: unknown quality {raw:?}; valid qualities are 'draft', 'standard', 'final'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Standard => "standard",
            Self::Final => "final",
        }
    }

    /// Square atlas resolution in pixels for this quality tier.
    pub fn atlas_size(self) -> u32 {
        match self {
            Self::Draft => 512,
            Self::Standard => 1024,
            Self::Final => 2048,
        }
    }

    /// Chart gutter padding in pixels (at least 4 px at every size so mipmaps never bleed).
    pub fn gutter_px(self) -> u32 {
        match self {
            Self::Draft => 4,
            Self::Standard => 6,
            Self::Final => 8,
        }
    }
}

/// Central style configuration driving material baking, glTF export, sheet views, and rendering.
///
/// Kept in a single struct so future styles (`painted`, `toon`) plug in cleanly in one place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleProfile {
    pub kind: StyleKind,
    /// Bake a single per-asset PBR texture set (albedo + ORM + tangent-space normal) onto a unique atlas UV.
    pub bake_pbr_atlas: bool,
    /// Shade views using the physically based GGX + studio IBL + shadow renderer.
    pub use_pbr_renderer: bool,
    /// Compute and export MikkTSpace `TANGENT` attributes in glTF.
    pub export_tangents: bool,
    /// Append the `maps` / `pbr` inspection column to multi-view sheets.
    pub emit_maps_tile: bool,
    /// Convex-edge rounding radius baked into tangent-space normals (metres).
    pub edge_rounding_m: f64,
    /// Enable key-light shadow map and ground contact darkening.
    pub use_shadows: bool,
    /// Apply ACES filmic tone mapping before sRGB encoding.
    pub use_filmic_tonemap: bool,
    /// Reserved for future `toon` style profile.
    pub use_cel_ramp: bool,
    /// Reserved for future `toon` style profile.
    pub use_outline: bool,
    /// Reserved for future `painted` style profile.
    pub unlit_painted: bool,
    /// Neutral geometry + plain material-slot export (no textures, no baked lighting).
    pub neutral_export: bool,
}

impl StyleProfile {
    pub fn for_kind(kind: StyleKind) -> Self {
        match kind {
            StyleKind::Flat => Self {
                kind,
                bake_pbr_atlas: false,
                use_pbr_renderer: false,
                export_tangents: false,
                emit_maps_tile: false,
                edge_rounding_m: 0.0,
                use_shadows: false,
                use_filmic_tonemap: false,
                use_cel_ramp: false,
                use_outline: false,
                unlit_painted: false,
                neutral_export: false,
            },
            StyleKind::Realistic => Self {
                kind,
                bake_pbr_atlas: true,
                use_pbr_renderer: true,
                export_tangents: true,
                emit_maps_tile: true,
                edge_rounding_m: 0.003,
                use_shadows: true,
                use_filmic_tonemap: true,
                use_cel_ramp: false,
                use_outline: false,
                unlit_painted: false,
                neutral_export: false,
            },
            StyleKind::Painted => Self {
                kind,
                bake_pbr_atlas: false,
                use_pbr_renderer: false,
                export_tangents: false,
                emit_maps_tile: true,
                edge_rounding_m: 0.003,
                use_shadows: false,
                use_filmic_tonemap: false,
                use_cel_ramp: false,
                use_outline: false,
                unlit_painted: true,
                neutral_export: false,
            },
            StyleKind::Toon => Self {
                kind,
                bake_pbr_atlas: false,
                use_pbr_renderer: false,
                export_tangents: false,
                emit_maps_tile: false,
                edge_rounding_m: 0.0,
                use_shadows: true,
                use_filmic_tonemap: false,
                use_cel_ramp: true,
                use_outline: true,
                unlit_painted: false,
                neutral_export: false,
            },
            StyleKind::Neutral => Self {
                kind,
                bake_pbr_atlas: false,
                use_pbr_renderer: false,
                export_tangents: false,
                emit_maps_tile: false,
                edge_rounding_m: 0.0,
                use_shadows: false,
                use_filmic_tonemap: false,
                use_cel_ramp: false,
                use_outline: false,
                unlit_painted: false,
                neutral_export: true,
            },
        }
    }
}
