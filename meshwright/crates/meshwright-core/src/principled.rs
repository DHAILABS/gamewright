//! Slice 32: a parametric base like Blender's Principled BSDF (`mw.base(...)`) and the named bases
//! built on it (plastics, more metals, organic, mineral and cloth families, more leathers).
//!
//! A parametric base rides on a `MaterialSpec` beside a *proxy* `BaseMaterial` (steel for metals,
//! glass for clear transmission, cloth for fabrics, ...), so every code path that asks what family a
//! material belongs to (metal wear, painted brushwork, toon glints, glass passes) keeps working.
//! Materials without a parametric base never reach this module: their output stays byte for byte.
//!
//! What it adds per texel (realistic bake): colour, roughness, metalness and micro relief from a
//! recipe at true scale. What it adds per material (glTF and the renderer): specular, sheen,
//! anisotropy, iridescence, diffuse transmission, dispersion, coat, transmission and volume, each
//! with its Khronos extension.

use serde_json::{json, Map, Value};

use crate::material::{
    periodic_fbm_2d, periodic_noise_2d, periodic_voronoi_2d, scaled_cells, BaseMaterial, PbrSample,
};
use crate::math::Color;

/// Micro-surface recipe of a parametric base (colour, roughness and relief variation at true scale).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Recipe {
    Smooth,
    OrangePeel,
    Bead,
    Rubber,
    Grain,
    Brushed,
    Polished,
    Spangle,
    Pewter,
    Pores,
    SoftMottle,
    BoneGrain,
    HornStreaks,
    Fibres,
    Cardboard,
    Cork,
    Concrete,
    Asphalt,
    Marble,
    IceCracks,
    Pile,
    SatinWeave,
    Twill,
    Knit,
    LeatherSmooth,
    Suede,
}

impl Recipe {
    pub fn parse(raw: &str) -> Result<Self, String> {
        Ok(match raw.trim().to_ascii_lowercase().as_str() {
            "smooth" => Self::Smooth,
            "orange_peel" => Self::OrangePeel,
            "bead" => Self::Bead,
            "rubber" => Self::Rubber,
            "grain" | "pebble" => Self::Grain,
            "brushed" => Self::Brushed,
            "polished" => Self::Polished,
            "spangle" => Self::Spangle,
            "pewter" | "hammered" => Self::Pewter,
            "pores" => Self::Pores,
            "mottle" => Self::SoftMottle,
            "bone" => Self::BoneGrain,
            "horn" => Self::HornStreaks,
            "fibres" | "fibers" => Self::Fibres,
            "cardboard" => Self::Cardboard,
            "cork" => Self::Cork,
            "concrete" => Self::Concrete,
            "asphalt" => Self::Asphalt,
            "marble" | "veins" => Self::Marble,
            "cracks" => Self::IceCracks,
            "pile" => Self::Pile,
            "satin" => Self::SatinWeave,
            "twill" => Self::Twill,
            "knit" => Self::Knit,
            "leather" => Self::LeatherSmooth,
            "suede" => Self::Suede,
            _ => {
                return Err(format!(
                    "relief_kind: unknown kind {raw:?}; valid kinds are: {}",
                    RELIEF_KINDS.join(", ")
                ))
            }
        })
    }
}

/// Relief kinds accepted by `mw.base(relief_kind=...)`.
pub const RELIEF_KINDS: [&str; 26] = [
    "smooth", "orange_peel", "bead", "rubber", "grain", "brushed", "polished", "spangle",
    "hammered", "pores", "mottle", "bone", "horn", "fibres", "cardboard", "cork", "concrete",
    "asphalt", "veins", "cracks", "pile", "satin", "twill", "knit", "leather", "suede",
];

/// A parametric (principled) base. Ranges follow Blender's Principled BSDF and glTF's extensions.
#[derive(Debug, Clone, PartialEq)]
pub struct BaseParams {
    /// Name shown in reports, slot names and `Material.base` (`plastic_glossy`, or `base`).
    pub name: String,
    /// True for a named base (its colour is the material's own and exempt from `off_palette`).
    pub named: bool,
    pub recipe: Recipe,
    pub color: Color,
    pub roughness: f64,
    pub metal: f64,
    pub ior: f64,
    pub specular: f64,
    pub sheen: f64,
    pub sheen_color: Option<Color>,
    pub sheen_roughness: f64,
    pub anisotropy: f64,
    /// Degrees from the surface's grain (its `u` direction), counter-clockwise.
    pub anisotropy_angle: f64,
    pub coat: f64,
    pub coat_roughness: f64,
    pub transmission: f64,
    /// Metres of material light crosses (`KHR_materials_volume` thicknessFactor).
    pub thickness: f64,
    pub attenuation: Option<Color>,
    /// Diffuse transmission, the stand-in for subsurface (`KHR_materials_diffuse_transmission`).
    pub subsurface: f64,
    pub subsurface_color: Option<Color>,
    pub iridescence: f64,
    pub iridescence_ior: f64,
    /// Film thickness range in nanometres.
    pub iridescence_thickness: (f64, f64),
    pub dispersion: f64,
    /// Strength of the micro relief in `[0, 1]`.
    pub relief: f64,
    /// Feature size of the micro relief in metres.
    pub relief_scale: f64,
}

fn check_unit(name: &str, v: f64) -> Result<(), String> {
    if !v.is_finite() || !(0.0..=1.0).contains(&v) {
        return Err(format!("{name}: invalid value {v}; must be in [0.0, 1.0]"));
    }
    Ok(())
}

fn check_range(name: &str, v: f64, lo: f64, hi: f64) -> Result<(), String> {
    if !v.is_finite() || v < lo || v > hi {
        return Err(format!("{name}: invalid value {v}; must be in [{lo}, {hi}]"));
    }
    Ok(())
}

impl BaseParams {
    /// A parametric base with Blender's defaults for everything but the colour.
    pub fn new(color: Color) -> Self {
        Self {
            name: "base".to_string(),
            named: false,
            recipe: Recipe::Smooth,
            color,
            roughness: 0.5,
            metal: 0.0,
            ior: 1.5,
            specular: 0.5,
            sheen: 0.0,
            sheen_color: None,
            sheen_roughness: 0.5,
            anisotropy: 0.0,
            anisotropy_angle: 0.0,
            coat: 0.0,
            coat_roughness: 0.03,
            transmission: 0.0,
            thickness: 0.0,
            attenuation: None,
            subsurface: 0.0,
            subsurface_color: None,
            iridescence: 0.0,
            iridescence_ior: 1.3,
            iridescence_thickness: (100.0, 400.0),
            dispersion: 0.0,
            relief: 0.0,
            relief_scale: 0.01,
        }
    }

    /// Check every parameter's range (the errors name the parameter, as the rest of the API does).
    pub fn validate(&self) -> Result<(), String> {
        check_unit("roughness", self.roughness)?;
        check_unit("metal", self.metal)?;
        check_range("ior", self.ior, 1.0, 3.0)?;
        check_unit("specular", self.specular)?;
        check_unit("sheen", self.sheen)?;
        check_unit("sheen_roughness", self.sheen_roughness)?;
        check_unit("anisotropy", self.anisotropy)?;
        check_range("anisotropy_angle", self.anisotropy_angle, -360.0, 360.0)?;
        check_unit("coat", self.coat)?;
        check_unit("coat_roughness", self.coat_roughness)?;
        check_unit("transmission", self.transmission)?;
        check_range("thickness", self.thickness, 0.0, 10.0)?;
        check_unit("subsurface", self.subsurface)?;
        check_unit("iridescence", self.iridescence)?;
        check_range("iridescence_ior", self.iridescence_ior, 1.0, 3.0)?;
        let (lo, hi) = self.iridescence_thickness;
        check_range("iridescence_thickness", lo, 0.0, 2000.0)?;
        check_range("iridescence_thickness", hi, 0.0, 2000.0)?;
        if lo > hi {
            return Err(format!(
                "iridescence_thickness: invalid range ({lo}, {hi}); expected (low, high) with low <= high"
            ));
        }
        check_range("dispersion", self.dispersion, 0.0, 5.0)?;
        check_unit("relief", self.relief)?;
        check_range("relief_scale", self.relief_scale, 0.0005, 0.5)?;
        Ok(())
    }

    /// The family a named or parametric base belongs to, for the code paths that ask.
    pub fn proxy_base(&self) -> BaseMaterial {
        if let Some(p) = named_proxy(&self.name).filter(|_| self.named) {
            return p;
        }
        if self.metal >= 0.5 {
            let lin = self.color.to_linear_rgb();
            if lin[0] > lin[2] * 1.6 {
                BaseMaterial::Brass
            } else {
                BaseMaterial::Steel
            }
        } else if self.transmission >= 0.3 {
            if self.roughness > 0.25 {
                BaseMaterial::FrostedGlass
            } else {
                BaseMaterial::Glass
            }
        } else if self.sheen >= 0.5 {
            BaseMaterial::Cloth
        } else if self.roughness < 0.25 {
            BaseMaterial::GlazedCeramic
        } else {
            BaseMaterial::Plaster
        }
    }

    /// Optical clarity for the glass passes when the base transmits light.
    pub fn clarity(&self) -> Option<f64> {
        if self.transmission >= 0.3 {
            Some((self.transmission * (1.0 - 0.45 * self.roughness)).clamp(0.0, 1.0))
        } else {
            None
        }
    }

    /// Sheen colour (defaults to a paler version of the base colour, as velvet's lit pile).
    pub fn sheen_linear(&self) -> [f32; 3] {
        match &self.sheen_color {
            Some(c) => c.to_linear_rgb(),
            None => {
                let b = self.color.to_linear_rgb();
                [
                    (b[0] * 0.55 + 0.45 * b[0].sqrt()).min(1.0),
                    (b[1] * 0.55 + 0.45 * b[1].sqrt()).min(1.0),
                    (b[2] * 0.55 + 0.45 * b[2].sqrt()).min(1.0),
                ]
            }
        }
    }

    pub fn subsurface_linear(&self) -> [f32; 3] {
        match &self.subsurface_color {
            Some(c) => c.to_linear_rgb(),
            None => self.color.to_linear_rgb(),
        }
    }

    pub fn attenuation_linear(&self) -> [f32; 3] {
        match &self.attenuation {
            Some(c) => c.to_linear_rgb(),
            None => self.color.to_linear_rgb(),
        }
    }

    /// True when the glTF needs a material of its own (any extension beyond plain metal/rough).
    pub fn has_extensions(&self) -> bool {
        (self.specular - 0.5).abs() > 1e-3
            || (self.ior - 1.5).abs() > 1e-3
            || self.sheen > 1e-3
            || self.anisotropy > 1e-3
            || self.iridescence > 1e-3
            || self.subsurface > 1e-3
            || self.dispersion > 1e-3
    }

    /// Colours this base asks `off_palette` to check (only a script's own colours).
    pub fn palette_colors(&self) -> Vec<Color> {
        if self.named {
            return Vec::new();
        }
        let mut out = vec![self.color.clone()];
        for c in [&self.sheen_color, &self.subsurface_color, &self.attenuation].into_iter().flatten() {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
        out
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        fn mf(h: &mut u64, v: f64) {
            mix(h, (v * 10000.0).round() as i64 as u64);
        }
        fn mc(h: &mut u64, c: &Option<Color>) {
            match c {
                Some(c) => {
                    for b in c.hex.as_bytes() {
                        mix(h, *b as u64);
                    }
                }
                None => mix(h, 0x3c3c),
            }
        }
        mix(h, 0x5132_0001);
        for b in self.name.as_bytes() {
            mix(h, *b as u64);
        }
        mix(h, self.named as u64);
        mix(h, self.recipe as u64 + 1);
        mc(h, &Some(self.color.clone()));
        for v in [
            self.roughness,
            self.metal,
            self.ior,
            self.specular,
            self.sheen,
            self.sheen_roughness,
            self.anisotropy,
            self.anisotropy_angle,
            self.coat,
            self.coat_roughness,
            self.transmission,
            self.thickness,
            self.subsurface,
            self.iridescence,
            self.iridescence_ior,
            self.iridescence_thickness.0,
            self.iridescence_thickness.1,
            self.dispersion,
            self.relief,
            self.relief_scale,
        ] {
            mf(h, v);
        }
        mc(h, &self.sheen_color);
        mc(h, &self.subsurface_color);
        mc(h, &self.attenuation);
    }

    /// Dielectric F0 from `ior` and `specular` (0.5 is the IOR's own reflectance).
    pub fn dielectric_f0(&self) -> f32 {
        let r = ((self.ior - 1.0) / (self.ior + 1.0)).powi(2);
        (r * 2.0 * self.specular).clamp(0.0, 0.16) as f32
    }
}

// ---------------------------------------------------------------------------
// Named bases
// ---------------------------------------------------------------------------

/// Every named base this slice adds, in the order `mw.materials()` lists them.
pub const NAMED_BASES: [&str; 37] = [
    "plastic_glossy",
    "plastic_matte",
    "soft_touch",
    "translucent_plastic",
    "rubber",
    "vinyl",
    "aluminium",
    "chrome",
    "gold",
    "silver",
    "galvanised",
    "pewter",
    "brushed_steel",
    "skin",
    "wax",
    "bone",
    "horn",
    "paper",
    "cardboard",
    "cork",
    "concrete",
    "asphalt",
    "marble",
    "porcelain",
    "ice",
    "gem",
    "velvet",
    "satin",
    "denim",
    "knit",
    "leather_smooth",
    "leather_pebbled",
    "suede",
    "felt",
    "jade",
    "rubber_worn",
    "oil_film",
];

fn named_proxy(name: &str) -> Option<BaseMaterial> {
    use BaseMaterial as B;
    Some(match name {
        "skin" => B::Skin,
        "plastic_glossy" | "porcelain" | "marble" => B::GlazedCeramic,
        "plastic_matte" | "soft_touch" | "rubber" | "rubber_worn" | "vinyl" | "wax"
        | "bone" | "horn" | "paper" | "cardboard" | "cork" | "jade" => B::Plaster,
        "translucent_plastic" => B::FrostedGlass,
        "aluminium" | "chrome" | "silver" | "galvanised" | "pewter" | "brushed_steel"
        | "oil_film" => B::Steel,
        "gold" => B::Brass,
        "concrete" | "asphalt" => B::Terracotta,
        "ice" | "gem" => B::Glass,
        "velvet" | "denim" | "knit" | "felt" => B::Cloth,
        "satin" => B::Silk,
        "leather_smooth" | "leather_pebbled" | "suede" => B::Leather,
        _ => return None,
    })
}

fn col(hex: &str) -> Color {
    Color::parse(hex).expect("hardcoded hex is valid")
}

/// The recipe of a named base (`None` for an unknown name).
pub fn named_base(name: &str) -> Option<BaseParams> {
    let key = name.trim().to_ascii_lowercase();
    let mut p = BaseParams::new(col("#808080"));
    p.name = key.clone();
    p.named = true;
    let set = |p: &mut BaseParams, hex: &str, rough: f64, recipe: Recipe, relief: f64, scale: f64| {
        p.color = col(hex);
        p.roughness = rough;
        p.recipe = recipe;
        p.relief = relief;
        p.relief_scale = scale;
    };
    match key.as_str() {
        // Plastics: injection-moulded ABS and PP read by a clean specular and a faint mould texture.
        "plastic_glossy" => {
            set(&mut p, "#c23a30", 0.16, Recipe::OrangePeel, 0.04, 0.004); // 32b: was 0.18 (p90 2.7 deg; moulded gloss is under 1)
            p.ior = 1.46;
        }
        "plastic_matte" => {
            set(&mut p, "#3f6fae", 0.58, Recipe::Bead, 0.16, 0.002);
            p.ior = 1.46;
        }
        "soft_touch" => {
            set(&mut p, "#34363a", 0.80, Recipe::Bead, 0.12, 0.002);
            p.sheen = 0.35;
            p.sheen_color = Some(col("#8a8d93"));
            p.sheen_roughness = 0.6;
            p.specular = 0.35;
        }
        "translucent_plastic" => {
            set(&mut p, "#d9e6ee", 0.32, Recipe::OrangePeel, 0.04, 0.004); // 32b: was 0.10
            p.ior = 1.49;
            p.transmission = 0.65;
            p.thickness = 0.002;
            p.subsurface = 0.30;
        }
        "rubber" => {
            set(&mut p, "#2e2e30", 0.86, Recipe::Rubber, 0.35, 0.002);
            p.specular = 0.35;
            p.sheen = 0.12;
            p.sheen_color = Some(col("#5a5c60"));
        }
        "rubber_worn" => {
            set(&mut p, "#3a3937", 0.92, Recipe::Rubber, 0.55, 0.003);
            p.specular = 0.30;
            p.sheen = 0.25;
            p.sheen_color = Some(col("#77736c"));
        }
        "vinyl" => {
            set(&mut p, "#7c2f2a", 0.36, Recipe::Grain, 0.22, 0.0015);
            p.coat = 0.15;
            p.coat_roughness = 0.2;
        }
        // Metals: albedo is the metal's specular colour (kept above #5c so F0 stays metallic).
        "aluminium" => {
            set(&mut p, "#c8ccd0", 0.36, Recipe::Brushed, 0.35, 0.003);
            p.metal = 1.0;
            p.anisotropy = 0.35;
        }
        "chrome" => {
            set(&mut p, "#d2d5d8", 0.05, Recipe::Polished, 0.05, 0.02);
            p.metal = 1.0;
        }
        "gold" => {
            set(&mut p, "#efc45e", 0.20, Recipe::Polished, 0.08, 0.01);
            p.metal = 1.0;
        }
        "silver" => {
            set(&mut p, "#e3e1dc", 0.16, Recipe::Polished, 0.10, 0.01);
            p.metal = 1.0;
        }
        "galvanised" => {
            set(&mut p, "#a6acb0", 0.46, Recipe::Spangle, 0.06, 0.016); // 32b: was 0.30 (p90 7.3 deg); spangle reads by its cells' gloss
            p.metal = 1.0;
        }
        "pewter" => {
            set(&mut p, "#8f9395", 0.40, Recipe::Pewter, 0.40, 0.012);
            p.metal = 0.95;
        }
        "brushed_steel" => {
            set(&mut p, "#adb2b7", 0.32, Recipe::Brushed, 0.45, 0.003);
            p.metal = 1.0;
            p.anisotropy = 0.6;
        }
        "oil_film" => {
            set(&mut p, "#5e6266", 0.22, Recipe::Polished, 0.05, 0.02);
            p.metal = 1.0;
            p.iridescence = 1.0;
            p.iridescence_ior = 1.45;
            p.iridescence_thickness = (250.0, 480.0);
        }
        // Organic.
        // Drawn by its family, `BaseMaterial::Skin` (see `named_proxy`); these numbers describe it.
        "skin" => {
            set(&mut p, "#a67a5b", 0.50, Recipe::Pores, 0.25, 0.002);
            p.subsurface = 0.45;
            p.subsurface_color = Some(col("#d8604e"));
            p.sheen = 0.08;
            p.ior = 1.4;
        }
        "wax" => {
            set(&mut p, "#ece1c4", 0.36, Recipe::SoftMottle, 0.15, 0.03);
            p.subsurface = 0.60;
            p.subsurface_color = Some(col("#f0c27e"));
            p.ior = 1.44;
        }
        "jade" => {
            set(&mut p, "#5f9a72", 0.16, Recipe::SoftMottle, 0.02, 0.02); // 32b: was 0.08 (polished)
            p.subsurface = 0.55;
            p.subsurface_color = Some(col("#7cc08e"));
            p.ior = 1.66;
        }
        "bone" => {
            set(&mut p, "#dbd0b6", 0.55, Recipe::BoneGrain, 0.30, 0.006);
            p.subsurface = 0.15;
        }
        "horn" => {
            set(&mut p, "#4c3b2c", 0.30, Recipe::HornStreaks, 0.20, 0.01);
            p.subsurface = 0.20;
            p.subsurface_color = Some(col("#b07a40"));
            p.coat = 0.2;
            p.coat_roughness = 0.15;
        }
        "paper" => {
            set(&mut p, "#ebe5d4", 0.86, Recipe::Fibres, 0.18, 0.002);
            p.subsurface = 0.25;
        }
        "cardboard" => {
            set(&mut p, "#ad875a", 0.88, Recipe::Cardboard, 0.30, 0.003);
        }
        "cork" => {
            set(&mut p, "#b2865a", 0.90, Recipe::Cork, 0.60, 0.003);
        }
        // Mineral.
        "concrete" => {
            set(&mut p, "#9b9893", 0.88, Recipe::Concrete, 0.45, 0.004);
        }
        "asphalt" => {
            set(&mut p, "#3e3e3f", 0.92, Recipe::Asphalt, 0.55, 0.004);
        }
        "marble" => {
            set(&mut p, "#e4e0d9", 0.16, Recipe::Marble, 0.0, 0.08); // 32b: was 0.05; polished: veins in colour only
            p.subsurface = 0.10;
        }
        "porcelain" => {
            set(&mut p, "#f0f0ec", 0.08, Recipe::Smooth, 0.04, 0.02);
            p.coat = 0.4;
            p.coat_roughness = 0.05;
        }
        "ice" => {
            set(&mut p, "#d4e9f2", 0.10, Recipe::IceCracks, 0.12, 0.02);
            p.ior = 1.31;
            p.transmission = 0.85;
            p.thickness = 0.05;
            p.attenuation = Some(col("#b4d8ea"));
        }
        "gem" => {
            set(&mut p, "#c42340", 0.02, Recipe::Smooth, 0.0, 0.01);
            p.ior = 1.77;
            p.transmission = 0.95;
            p.thickness = 0.01;
            p.dispersion = 0.35;
        }
        // Cloth: sheen carries the fibres' lit rim; satin's highlight runs along the weave.
        "velvet" => {
            set(&mut p, "#6c1f3c", 0.82, Recipe::Pile, 0.20, 0.004);
            p.sheen = 1.0;
            p.sheen_roughness = 0.35;
            p.specular = 0.25;
        }
        "felt" => {
            set(&mut p, "#3e6b4a", 0.95, Recipe::Pile, 0.25, 0.003);
            p.sheen = 0.5;
            p.sheen_roughness = 0.7;
            p.specular = 0.2;
        }
        "satin" => {
            set(&mut p, "#c8b2d6", 0.32, Recipe::SatinWeave, 0.15, 0.002);
            p.anisotropy = 0.7;
            p.sheen = 0.3;
        }
        "denim" => {
            set(&mut p, "#3c5479", 0.86, Recipe::Twill, 0.45, 0.003);
            p.sheen = 0.2;
            p.sheen_color = Some(col("#8fa2bf"));
        }
        "knit" => {
            set(&mut p, "#b5463b", 0.90, Recipe::Knit, 0.60, 0.006);
            p.sheen = 0.4;
        }
        // Leathers (slice 22's churn straps read as crocodile hide with `leather`).
        "leather_smooth" => {
            set(&mut p, "#6c4429", 0.44, Recipe::LeatherSmooth, 0.20, 0.002);
            p.coat = 0.12;
            p.coat_roughness = 0.3;
        }
        "leather_pebbled" => {
            set(&mut p, "#5c3a25", 0.55, Recipe::Grain, 0.40, 0.0025);
        }
        "suede" => {
            set(&mut p, "#8a6142", 0.95, Recipe::Suede, 0.25, 0.002);
            p.sheen = 0.6;
            p.sheen_roughness = 0.5;
            p.specular = 0.25;
        }
        _ => return None,
    }
    Some(p)
}

/// One line per named base for `mw.materials()`.
pub fn named_base_description(name: &str) -> &'static str {
    match name {
        "plastic_glossy" => "base plastic_glossy: glossy injection-moulded toy plastic with a faint orange peel",
        "plastic_matte" => "base plastic_matte: matte bead-blasted moulded plastic (housings, crates)",
        "soft_touch" => "base soft_touch: rubbery soft-touch coating with a dry velvety sheen (grips, remotes)",
        "translucent_plastic" => "base translucent_plastic: milky thin plastic that lets light through (visors, lamp covers)",
        "rubber" => "base rubber: dark matte rubber with a fine stipple and a faint grey bloom (tyres, feet, seals)",
        "rubber_worn" => "base rubber_worn: chalky worn rubber, paler and rougher (old tyres, scuffed treads)",
        "vinyl" => "base vinyl: coated vinyl leatherette with a fine pressed grain and a light gloss",
        "aluminium" => "base aluminium: pale satin aluminium with a fine brushed grain",
        "chrome" => "base chrome: mirror-polished chrome plate",
        "gold" => "base gold: warm polished gold",
        "silver" => "base silver: bright polished silver with faint tarnish mottling",
        "galvanised" => "base galvanised: dull hot-dip galvanised steel with zinc spangle patches (buckets, churns, pails)",
        "pewter" => "base pewter: soft dark-grey tin alloy, dull with shallow hammer marks (tankards, plates)",
        "brushed_steel" => "base brushed_steel: satin steel brushed along its grain, highlights stretched across the brushing",
        "oil_film" => "base oil_film: dark metal under a thin oily film with rainbow interference colours",
        "skin" => "base skin: living human skin with fine pores and warm light scattered under the surface (tint= sets the tone)",
        "wax" => "base wax: candle wax, soft and glowing where light passes under its surface",
        "jade" => "base jade: polished green jade, translucent and deep",
        "bone" => "base bone: dry ivory bone with fine pores and longitudinal grain",
        "horn" => "base horn: dark polished horn with translucent amber streaks",
        "paper" => "base paper: matte off-white paper with fine fibres",
        "cardboard" => "base cardboard: brown kraft cardboard with coarse fibres and stains",
        "cork" => "base cork: granular cork with dark gaps between the grains",
        "concrete" => "base concrete: grey cast concrete with air pits and fine aggregate",
        "asphalt" => "base asphalt: dark road asphalt with pale stone chips",
        "marble" => "base marble: polished white marble with soft grey veins",
        "porcelain" => "base porcelain: smooth white glazed porcelain",
        "ice" => "base ice: clear blue-white ice with internal cracks (IOR 1.31, transmission)",
        "gem" => "base gem: cut gemstone with strong dispersion (ruby by default; tint for others)",
        "velvet" => "base velvet: deep pile fabric whose rim glows where the pile catches light (sheen)",
        "felt" => "base felt: dense matte pressed felt with a soft sheen",
        "satin" => "base satin: smooth satin weave with a long highlight along the threads (anisotropy)",
        "denim" => "base denim: indigo cotton twill with pale weft and diagonal ribs",
        "knit" => "base knit: chunky knitted wool with V stitches",
        "leather_smooth" => "base leather_smooth: smooth strap and belt leather with fine scuffs (a near-invisible grain)",
        "leather_pebbled" => "base leather_pebbled: fine pebble-grain leather (bags, gloves), 2-3 mm pebbles",
        "suede" => "base suede: napped suede, matte with a soft directional sheen",
        _ => "base: parametric base",
    }
}

/// Every named base, as full `MaterialSpec`-ready parameters.
pub fn all_named_bases() -> Vec<BaseParams> {
    NAMED_BASES.iter().filter_map(|n| named_base(n)).collect()
}

// ---------------------------------------------------------------------------
// Realistic sampling: colour, roughness, metalness and micro relief at true scale
// ---------------------------------------------------------------------------

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Eval {
    shade: [f64; 3],
    rough_add: f64,
    height: f64,
}

/// Normalised periodic coordinates and a cells helper for a feature size in metres.
struct Grid {
    u: f64,
    v: f64,
    p: f64,
    scale: f64,
}

impl Grid {
    fn cells(&self, feature_m: f64) -> u32 {
        scaled_cells(2.0 / feature_m.max(1e-4), self.p, self.scale)
    }
    fn n(&self, fu: f64, fv: f64, seed: u64) -> f64 {
        periodic_noise_2d(self.u, self.v, self.cells(fu), self.cells(fv), seed)
    }
    fn fbm(&self, f: f64, oct: u32, seed: u64) -> f64 {
        periodic_fbm_2d(self.u, self.v, self.cells(f), self.cells(f), oct, seed)
    }
    fn vor(&self, f: f64, seed: u64) -> (f64, f64, f64) {
        periodic_voronoi_2d(self.u, self.v, self.cells(f), self.cells(f), seed)
    }
}

fn eval_recipe(p: &BaseParams, g: &Grid, seed: u64) -> Eval {
    let f = p.relief_scale.max(0.0015);
    let flat = |s: f64| [s, s, s];
    match p.recipe {
        Recipe::Smooth => {
            let w = g.fbm(f * 8.0, 2, seed ^ 0x11);
            Eval { shade: flat(1.0 + 0.03 * (w - 0.5)), rough_add: 0.02 * (w - 0.5), height: w * 0.3 }
        }
        Recipe::OrangePeel => {
            let peel = g.fbm(f, 2, seed ^ 0x21);
            let wave = g.fbm(f * 10.0, 2, seed ^ 0x22);
            Eval {
                shade: flat(1.0 + 0.025 * (wave - 0.5)),
                rough_add: 0.04 * (peel - 0.5) + 0.03 * (wave - 0.5),
                height: peel,
            }
        }
        Recipe::Bead => {
            let (d1, _, hsh) = g.vor(f, seed ^ 0x31);
            let bump = 1.0 - smoothstep(0.0, 0.55, d1);
            let fine = g.n(f * 0.5, f * 0.5, seed ^ 0x32);
            Eval {
                shade: flat(1.0 + 0.04 * (hsh - 0.5) + 0.02 * (fine - 0.5)),
                rough_add: 0.06 * (fine - 0.5),
                height: bump * 0.7 + fine * 0.3,
            }
        }
        Recipe::Rubber => {
            let stip = g.n(f, f, seed ^ 0x41);
            let fine = g.n(f * 0.5, f * 0.5, seed ^ 0x42);
            // Faint grey "bloom" (waxy antiozonant film) in broad patches.
            let bloom = smoothstep(0.55, 0.85, g.fbm(f * 40.0, 3, seed ^ 0x43));
            let s = 1.0 + 0.06 * (stip - 0.5) + 0.16 * bloom;
            Eval { shade: flat(s), rough_add: 0.05 * (fine - 0.5) + 0.04 * bloom, height: stip * 0.7 + fine * 0.3 }
        }
        Recipe::Grain => {
            let (d1, edge, hsh) = g.vor(f, seed ^ 0x51);
            let groove = 1.0 - smoothstep(0.02, 0.16, edge);
            let dome = 1.0 - smoothstep(0.0, 0.7, d1);
            let mottle = g.fbm(f * 30.0, 2, seed ^ 0x52);
            Eval {
                shade: flat(1.0 - 0.16 * groove + 0.05 * (hsh - 0.5) + 0.08 * (mottle - 0.5)),
                rough_add: 0.10 * groove - 0.04 * dome,
                height: dome * 0.6 - groove * 0.8,
            }
        }
        Recipe::Brushed => {
            // Fine streaks along u: long in u, very fine across.
            // Slice 32b: across the grain, no finer than two texels (it aliased into broad bands).
            let (f1, k1) = crate::texel_filter::band_limit(f);
            let (f2, k2) = crate::texel_filter::band_limit(f * 0.6);
            let (f3, k3) = crate::texel_filter::band_limit(f * 0.5);
            let streak = g.n(f * 40.0, f1, seed ^ 0x61);
            let streak2 = g.n(f * 90.0, f2, seed ^ 0x62);
            let scratch = smoothstep(0.93, 0.99, g.n(f * 200.0, f3, seed ^ 0x63));
            let s = 1.0 + 0.07 * k1 * (streak - 0.5) + 0.04 * k2 * (streak2 - 0.5) + 0.06 * k3 * scratch;
            Eval {
                shade: flat(s),
                rough_add: 0.08 * k1 * (streak - 0.5) - 0.06 * k3 * scratch,
                height: streak * 0.6 + streak2 * 0.4,
            }
        }
        Recipe::Polished => {
            let wave = g.fbm(f * 6.0, 2, seed ^ 0x71);
            let tarnish = g.fbm(f * 12.0, 3, seed ^ 0x72);
            let scratch = smoothstep(0.96, 0.995, g.n(f * 60.0, f * 0.4, seed ^ 0x73));
            Eval {
                shade: flat(1.0 - 0.05 * smoothstep(0.55, 0.9, tarnish) + 0.03 * scratch),
                rough_add: 0.03 * (tarnish - 0.5) + 0.05 * scratch,
                height: wave * 0.4 + scratch * 0.3,
            }
        }
        Recipe::Spangle => {
            // Hot-dip zinc: crystal cells of different brightness and gloss, dull white patches.
            let (_, edge, hsh) = g.vor(f, seed ^ 0x81);
            let feather = g.n(f * 0.3, f * 0.3, seed ^ 0x82);
            let dull = smoothstep(0.55, 0.85, g.fbm(f * 12.0, 3, seed ^ 0x83));
            let cell = (hsh - 0.5) * 0.22 + (feather - 0.5) * 0.06;
            let rim = 1.0 - smoothstep(0.0, 0.05, edge);
            Eval {
                shade: flat(1.0 + cell - 0.05 * rim + 0.07 * dull),
                rough_add: (0.5 - hsh) * 0.20 + 0.15 * dull,
                height: hsh * 0.4 + feather * 0.2 - rim * 0.3,
            }
        }
        Recipe::Pewter => {
            let (d1, _, hsh) = g.vor(f * 2.5, seed ^ 0x91);
            let dent = smoothstep(0.0, 0.9, d1);
            let mottle = g.fbm(f * 8.0, 3, seed ^ 0x92);
            Eval {
                shade: flat(1.0 + 0.10 * (mottle - 0.5) + 0.03 * (hsh - 0.5)),
                rough_add: 0.10 * (mottle - 0.5),
                height: dent,
            }
        }
        Recipe::Pores => {
            let (d1, _, _) = g.vor(f * 0.8, seed ^ 0xa1);
            let pore = 1.0 - smoothstep(0.0, 0.22, d1);
            let fine = g.n(f * 0.5, f * 0.5, seed ^ 0xa2);
            let blotch = g.fbm(f * 25.0, 3, seed ^ 0xa3);
            let red = (blotch - 0.5) * 0.12;
            Eval {
                shade: [1.0 + red - 0.08 * pore, 1.0 - red * 0.6 - 0.08 * pore, 1.0 - red * 0.4 - 0.06 * pore],
                rough_add: 0.08 * pore + 0.04 * (fine - 0.5),
                height: fine * 0.4 - pore * 0.6,
            }
        }
        Recipe::SoftMottle => {
            let m = g.fbm(f, 3, seed ^ 0xb1);
            let fine = g.fbm(f * 0.2, 2, seed ^ 0xb2);
            Eval { shade: flat(1.0 + 0.06 * (m - 0.5)), rough_add: 0.05 * (m - 0.5), height: m * 0.5 + fine * 0.3 }
        }
        Recipe::BoneGrain => {
            let streak = g.n(f * 12.0, f, seed ^ 0xc1);
            let (d1, _, _) = g.vor(f, seed ^ 0xc2);
            let pit = 1.0 - smoothstep(0.0, 0.15, d1);
            let yellow = g.fbm(f * 20.0, 3, seed ^ 0xc3) - 0.5;
            Eval {
                shade: [1.0 + 0.06 * (streak - 0.5) + 0.04 * yellow - 0.1 * pit, 1.0 + 0.06 * (streak - 0.5) - 0.1 * pit, 1.0 + 0.05 * (streak - 0.5) - 0.10 * yellow - 0.1 * pit],
                rough_add: 0.06 * pit,
                height: streak * 0.5 - pit * 0.6,
            }
        }
        Recipe::HornStreaks => {
            let warp = g.fbm(f * 6.0, 2, seed ^ 0xd1);
            let band = 0.5 + 0.5 * ((g.v * g.cells(f) as f64 * 0.3 + warp * 3.0) * std::f64::consts::TAU).sin();
            let fine = g.n(f * 0.6, f * 8.0, seed ^ 0xd2);
            let s = 0.75 + 0.55 * band + 0.08 * (fine - 0.5);
            Eval { shade: [s * 1.06, s, s * 0.9], rough_add: 0.04 * (fine - 0.5), height: fine * 0.3 + band * 0.2 }
        }
        Recipe::Fibres => {
            let fib = g.n(f * 3.0, f, seed ^ 0xe1);
            let fib2 = g.n(f, f * 3.0, seed ^ 0xe2);
            let cloud = g.fbm(f * 20.0, 3, seed ^ 0xe3);
            Eval {
                shade: flat(1.0 + 0.03 * (fib - 0.5) + 0.03 * (fib2 - 0.5) + 0.05 * (cloud - 0.5)),
                rough_add: 0.04 * (fib - 0.5),
                height: fib * 0.5 + fib2 * 0.5,
            }
        }
        Recipe::Cardboard => {
            let fib = g.n(f * 4.0, f, seed ^ 0xf1);
            let speck = smoothstep(0.85, 0.97, g.n(f, f, seed ^ 0xf2));
            let stain = smoothstep(0.6, 0.9, g.fbm(f * 40.0, 3, seed ^ 0xf3));
            Eval {
                shade: flat(1.0 + 0.07 * (fib - 0.5) - 0.18 * speck - 0.12 * stain),
                rough_add: 0.03 * (fib - 0.5),
                height: fib * 0.7 - speck * 0.3,
            }
        }
        Recipe::Cork => {
            let (d1, edge, hsh) = g.vor(f, seed ^ 0x101);
            let gap = 1.0 - smoothstep(0.0, 0.12, edge);
            let pit = smoothstep(0.75, 0.95, hsh) * (1.0 - smoothstep(0.0, 0.4, d1));
            Eval {
                shade: flat(0.95 + 0.25 * (hsh - 0.5) - 0.45 * gap - 0.35 * pit),
                rough_add: 0.05 * gap,
                height: (1.0 - gap) * 0.7 - pit * 0.6,
            }
        }
        Recipe::Concrete => {
            let mottle = g.fbm(f * 40.0, 4, seed ^ 0x111);
            let (d1, _, hsh) = g.vor(f * 1.5, seed ^ 0x112);
            let pit = if hsh > 0.82 { 1.0 - smoothstep(0.0, 0.35, d1) } else { 0.0 };
            let agg = g.n(f * 0.6, f * 0.6, seed ^ 0x113);
            Eval {
                shade: flat(1.0 + 0.12 * (mottle - 0.5) + 0.08 * (agg - 0.5) - 0.35 * pit),
                rough_add: 0.04 * (agg - 0.5),
                height: agg * 0.4 - pit,
            }
        }
        Recipe::Asphalt => {
            let (d1, edge, hsh) = g.vor(f, seed ^ 0x121);
            let stone = smoothstep(0.62, 0.9, hsh) * smoothstep(0.02, 0.12, edge);
            let tar = g.fbm(f * 30.0, 3, seed ^ 0x122);
            let fine = g.n(f * 0.4, f * 0.4, seed ^ 0x123);
            Eval {
                shade: flat(0.92 + 0.75 * stone + 0.10 * (tar - 0.5) + 0.08 * (fine - 0.5)),
                rough_add: -0.06 * stone,
                height: (1.0 - smoothstep(0.0, 0.8, d1)) * 0.6 + fine * 0.3,
            }
        }
        Recipe::Marble => {
            let warp = g.fbm(f * 0.6, 5, seed ^ 0x131);
            let x = (g.u + g.v * 0.55) * g.cells(f) as f64 * 0.9 + warp * 6.0;
            let vein = (1.0 - smoothstep(0.0, 0.10, ((x * std::f64::consts::PI).sin()).abs())) * smoothstep(0.35, 0.7, warp);
            let cloud = g.fbm(f * 0.4, 3, seed ^ 0x132);
            let s = 1.0 - 0.38 * vein + 0.06 * (cloud - 0.5);
            Eval { shade: [s, s * 0.995, s * 1.01], rough_add: 0.05 * vein, height: -vein * 0.2 }
        }
        Recipe::IceCracks => {
            let (_, edge, _) = g.vor(f * 3.0, seed ^ 0x141);
            let crack = 1.0 - smoothstep(0.0, 0.04, edge);
            let bubble = smoothstep(0.92, 0.99, g.n(f * 0.3, f * 0.3, seed ^ 0x142));
            let frost = g.fbm(f * 2.0, 3, seed ^ 0x143);
            Eval {
                shade: flat(1.0 + 0.25 * crack + 0.15 * bubble + 0.05 * (frost - 0.5)),
                rough_add: 0.20 * crack + 0.05 * (frost - 0.5),
                height: frost * 0.4 - crack * 0.3,
            }
        }
        Recipe::Pile => {
            let fine = g.n(f, f, seed ^ 0x151);
            let crush = g.fbm(f * 25.0, 3, seed ^ 0x152);
            Eval { shade: flat(1.0 + 0.14 * (crush - 0.5) + 0.05 * (fine - 0.5)), rough_add: 0.03 * (crush - 0.5), height: fine * 0.5 + crush * 0.2 }
        }
        Recipe::SatinWeave => {
            let thread = g.n(f * 30.0, f, seed ^ 0x161);
            let fine = g.n(f * 6.0, f * 0.5, seed ^ 0x162);
            Eval { shade: flat(1.0 + 0.04 * (thread - 0.5)), rough_add: 0.04 * (fine - 0.5), height: thread * 0.5 + fine * 0.3 }
        }
        Recipe::Twill => {
            let c = g.cells(f) as f64;
            let diag = 0.5 + 0.5 * (((g.u + g.v) * c * std::f64::consts::PI).sin());
            let weft = g.n(f * 0.5, f * 4.0, seed ^ 0x171);
            let slub = g.n(f * 25.0, f * 0.8, seed ^ 0x172);
            let fade = g.fbm(f * 40.0, 3, seed ^ 0x173);
            let pale = (0.18 * (1.0 - diag) + 0.25 * smoothstep(0.6, 0.9, weft) + 0.12 * fade).min(0.6);
            Eval {
                shade: [1.0 + pale * 1.4, 1.0 + pale * 1.3, 1.0 + pale * 0.7],
                rough_add: 0.03 * (slub - 0.5),
                height: diag * 0.7 + slub * 0.3,
            }
        }
        Recipe::Knit => {
            // Columns of V stitches: each stitch two slanted ovals.
            let cu = g.cells(f) as f64;
            let x = g.u * cu;
            let y = g.v * cu * 1.3;
            let fx = x.fract() - 0.5;
            let fy = y.fract() - 0.5;
            let side = if fx < 0.0 { -1.0 } else { 1.0 };
            let lx = fx - side * 0.25;
            let ly = fy + side * lx * 0.9;
            let oval = 1.0 - smoothstep(0.15, 0.32, (lx * lx * 4.0 + ly * ly * 1.4).sqrt() * 0.75);
            let fuzz = g.n(f * 0.3, f * 0.3, seed ^ 0x181);
            Eval {
                shade: flat(0.72 + 0.34 * oval + 0.06 * (fuzz - 0.5)),
                rough_add: 0.02 * (fuzz - 0.5),
                height: oval * 0.9 + fuzz * 0.1,
            }
        }
        Recipe::LeatherSmooth => {
            let (_, edge, _) = g.vor(f, seed ^ 0x191);
            let grain = 1.0 - smoothstep(0.0, 0.12, edge);
            let crease = smoothstep(0.86, 0.96, g.n(f * 25.0, f * 2.0, seed ^ 0x192));
            let scuff = smoothstep(0.6, 0.9, g.fbm(f * 20.0, 3, seed ^ 0x193));
            let mottle = g.fbm(f * 40.0, 3, seed ^ 0x194);
            Eval {
                shade: flat(1.0 - 0.04 * grain - 0.12 * crease + 0.12 * scuff + 0.08 * (mottle - 0.5)),
                rough_add: 0.10 * scuff + 0.04 * crease,
                height: -grain * 0.25 - crease * 0.6,
            }
        }
        Recipe::Suede => {
            let nap = g.n(f, f, seed ^ 0x1a1);
            let brush = g.fbm(f * 30.0, 3, seed ^ 0x1a2);
            Eval { shade: flat(1.0 + 0.16 * (brush - 0.5) + 0.05 * (nap - 0.5)), rough_add: 0.02 * (nap - 0.5), height: nap * 0.6 }
        }
    }
}

/// Sample a parametric base at a texel: linear colour, roughness, metalness and micro-normal.
#[allow(clippy::too_many_arguments)]
pub fn sample_base(
    p: &BaseParams,
    tint: Option<&Color>,
    u_m: f64,
    v_m: f64,
    period_m: f64,
    scale: f64,
    seed: i64,
) -> PbrSample {
    let base_lin = match tint {
        Some(c) => c.to_linear_rgb(),
        None => p.color.to_linear_rgb(),
    };
    let s = (seed as u64) ^ 0x5132_5132;
    let pm = period_m.max(0.05);
    let at = |um: f64, vm: f64| {
        let g = Grid { u: (um / pm).rem_euclid(1.0), v: (vm / pm).rem_euclid(1.0), p: pm, scale };
        eval_recipe(p, &g, s)
    };
    let c = at(u_m, v_m);
    let eps = (p.relief_scale.max(0.0015) * 0.35).clamp(0.0006, 0.004);
    let hu = at(u_m + eps, v_m).height;
    let hv = at(u_m, v_m + eps).height;
    // Height units are in [~-1, 1]; relief 1 tilts a feature by about 40 degrees.
    let k = p.relief * 0.9 * (p.relief_scale.max(0.0015) * 0.35 / eps);
    let nx = -(hu - c.height) * k;
    let ny = -(hv - c.height) * k;
    let inv = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
    let color = [
        (base_lin[0] as f64 * c.shade[0]).clamp(0.0, 1.0) as f32,
        (base_lin[1] as f64 * c.shade[1]).clamp(0.0, 1.0) as f32,
        (base_lin[2] as f64 * c.shade[2]).clamp(0.0, 1.0) as f32,
    ];
    PbrSample {
        base_color: color,
        roughness: (p.roughness + c.rough_add).clamp(0.04, 1.0) as f32,
        metalness: p.metal.clamp(0.0, 1.0) as f32,
        micro_normal: [(nx * inv) as f32, (ny * inv) as f32, inv as f32],
    }
}

/// Polished-edge roughness a worn bare edge reaches on this base (metals only).
pub fn worn_metal_roughness(p: &BaseParams) -> f32 {
    (p.roughness * 0.45).clamp(0.05, 0.3) as f32
}

// ---------------------------------------------------------------------------
// glTF: Khronos extensions per material
// ---------------------------------------------------------------------------

/// Quantised extension parameters (deduplicates glTF materials).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExtKey {
    pub ior_q: u16,
    pub specular_q: u16,
    pub sheen_q: u16,
    pub sheen_rgb_q: [u16; 3],
    pub sheen_rough_q: u16,
    pub aniso_q: u16,
    /// Rotation in tenths of a degree, `[0, 1800)` (anisotropy is a line, so 180 degrees wraps).
    pub aniso_rot_q: u16,
    pub irid_q: u16,
    pub irid_ior_q: u16,
    pub irid_thick_q: [u16; 2],
    pub disp_q: u16,
    pub dt_q: u16,
    pub dt_rgb_q: [u16; 3],
    pub name: String,
}

fn q(v: f64) -> u16 {
    (v * 1000.0).round().clamp(0.0, 65535.0) as u16
}

impl ExtKey {
    /// `chart_rotated`: the atlas chart is turned 90 degrees, so the grain runs along atlas v.
    pub fn from_params(p: &BaseParams, chart_rotated: bool) -> Self {
        let sh = p.sheen_linear();
        let dt = p.subsurface_linear();
        let mut rot = p.anisotropy_angle + if chart_rotated { 90.0 } else { 0.0 };
        rot = rot.rem_euclid(180.0);
        Self {
            ior_q: q(p.ior),
            specular_q: q(p.specular),
            sheen_q: q(p.sheen),
            sheen_rgb_q: [q(sh[0] as f64), q(sh[1] as f64), q(sh[2] as f64)],
            sheen_rough_q: q(p.sheen_roughness),
            aniso_q: q(p.anisotropy),
            aniso_rot_q: (rot * 10.0).round().clamp(0.0, 1799.0) as u16,
            irid_q: q(p.iridescence),
            irid_ior_q: q(p.iridescence_ior),
            irid_thick_q: [
                p.iridescence_thickness.0.round().clamp(0.0, 65535.0) as u16,
                p.iridescence_thickness.1.round().clamp(0.0, 65535.0) as u16,
            ],
            disp_q: q(p.dispersion),
            dt_q: q(p.subsurface),
            dt_rgb_q: [q(dt[0] as f64), q(dt[1] as f64), q(dt[2] as f64)],
            name: p.name.clone(),
        }
    }

    fn f(v: u16) -> f32 {
        ((v as f64) / 1000.0) as f32
    }

    /// The extension objects to merge into a glTF material, and the names to list as used.
    pub fn extensions(&self) -> Vec<(&'static str, Value)> {
        let mut out = Vec::new();
        let ior = Self::f(self.ior_q);
        if (ior - 1.5).abs() > 1e-3 {
            out.push(("KHR_materials_ior", json!({ "ior": ior })));
        }
        if self.specular_q != 500 {
            let s = Self::f(self.specular_q) * 2.0;
            let factor = s.min(1.0);
            let color = s.max(1.0);
            let mut o = Map::new();
            o.insert("specularFactor".into(), json!(factor));
            if color > 1.0 {
                o.insert("specularColorFactor".into(), json!([color, color, color]));
            }
            out.push(("KHR_materials_specular", Value::Object(o)));
        }
        if self.sheen_q > 0 {
            let w = Self::f(self.sheen_q);
            out.push((
                "KHR_materials_sheen",
                json!({
                    "sheenColorFactor": [
                        Self::f(self.sheen_rgb_q[0]) * w,
                        Self::f(self.sheen_rgb_q[1]) * w,
                        Self::f(self.sheen_rgb_q[2]) * w
                    ],
                    "sheenRoughnessFactor": Self::f(self.sheen_rough_q)
                }),
            ));
        }
        if self.aniso_q > 0 {
            let rot = ((self.aniso_rot_q as f64) / 10.0).to_radians() as f32;
            out.push((
                "KHR_materials_anisotropy",
                json!({
                    "anisotropyStrength": Self::f(self.aniso_q),
                    "anisotropyRotation": rot
                }),
            ));
        }
        if self.irid_q > 0 {
            out.push((
                "KHR_materials_iridescence",
                json!({
                    "iridescenceFactor": Self::f(self.irid_q),
                    "iridescenceIor": Self::f(self.irid_ior_q),
                    "iridescenceThicknessMinimum": self.irid_thick_q[0] as f32,
                    "iridescenceThicknessMaximum": self.irid_thick_q[1] as f32
                }),
            ));
        }
        if self.dt_q > 0 {
            out.push((
                "KHR_materials_diffuse_transmission",
                json!({
                    "diffuseTransmissionFactor": Self::f(self.dt_q),
                    "diffuseTransmissionColorFactor": [
                        Self::f(self.dt_rgb_q[0]),
                        Self::f(self.dt_rgb_q[1]),
                        Self::f(self.dt_rgb_q[2])
                    ]
                }),
            ));
        }
        if self.disp_q > 0 {
            out.push(("KHR_materials_dispersion", json!({ "dispersion": Self::f(self.disp_q) })));
        }
        out
    }

    /// Merge this key's extensions into a glTF material object.
    pub fn attach(&self, mat: &mut Value, extensions_used: &mut std::collections::BTreeSet<&'static str>) {
        let exts = self.extensions();
        if exts.is_empty() {
            return;
        }
        if let Some(obj) = mat.as_object_mut() {
            if let Some(Value::String(n)) = obj.get("name").cloned() {
                obj.insert("name".into(), json!(format!("{n}_{}", self.name)));
            }
            let e = obj.entry("extensions".to_string()).or_insert_with(|| json!({}));
            if let Some(eo) = e.as_object_mut() {
                for (k, v) in exts {
                    // A transparent material already states its IOR; keep the more specific one.
                    eo.insert(k.to_string(), v);
                    extensions_used.insert(k);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Renderer: extra lobes for the realistic preview
// ---------------------------------------------------------------------------

/// Per-triangle shading parameters for the preview renderer.
#[derive(Debug, Clone, Copy)]
pub struct ShadeExt {
    pub f0_dielectric: f32,
    pub sheen: f32,
    pub sheen_rgb: [f32; 3],
    pub sheen_rough: f32,
    pub aniso: f32,
    /// Radians from the atlas tangent.
    pub aniso_rot: f32,
    pub irid: f32,
    pub irid_ior: f32,
    pub irid_thick_nm: f32,
    pub subsurface: f32,
    pub subsurface_rgb: [f32; 3],
    pub coat: f32,
    pub coat_rough: f32,
}

impl ShadeExt {
    pub fn from_params(p: &BaseParams, chart_rotated: bool) -> Self {
        let rot = p.anisotropy_angle + if chart_rotated { 90.0 } else { 0.0 };
        Self {
            f0_dielectric: p.dielectric_f0(),
            sheen: p.sheen as f32,
            sheen_rgb: p.sheen_linear(),
            sheen_rough: p.sheen_roughness as f32,
            aniso: p.anisotropy as f32,
            aniso_rot: (rot as f32).to_radians(),
            irid: p.iridescence as f32,
            irid_ior: p.iridescence_ior as f32,
            irid_thick_nm: p.iridescence_thickness.1 as f32,
            subsurface: p.subsurface as f32,
            subsurface_rgb: p.subsurface_linear(),
            coat: p.coat as f32,
            coat_rough: p.coat_roughness as f32,
        }
    }
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = dot3(v, v).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Thin-film interference reflectance tint for a film of `thick_nm` and `film_ior` at view angle.
pub fn iridescence_tint(cos_v: f32, film_ior: f32, thick_nm: f32) -> [f32; 3] {
    let sin2 = (1.0 - cos_v * cos_v).max(0.0) / (film_ior * film_ior);
    let cos_t = (1.0 - sin2).max(0.0).sqrt();
    let opd = 2.0 * film_ior * thick_nm * cos_t;
    let lam = [650.0_f32, 540.0, 450.0];
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let phase = std::f32::consts::TAU * opd / lam[c] + std::f32::consts::PI;
        out[c] = 0.5 + 0.5 * phase.cos();
    }
    out
}

/// Shade a pixel of a parametric base in linear HDR (before tone mapping, after exposure).
/// `base_hdr` is the standard GGX (and clearcoat) result the renderer already computed; this adds
/// sheen, anisotropic highlight stretch, thin-film tint, diffuse transmission and specular level.
#[allow(clippy::too_many_arguments)]
pub fn shade_extras(
    base_hdr: [f32; 3],
    base_color: [f32; 3],
    roughness: f32,
    metal: f32,
    ao: f32,
    n: [f32; 3],
    t: [f32; 3],
    b: [f32; 3],
    v: [f32; 3],
    shadow: f32,
    ext: &ShadeExt,
    ibl: &crate::pbr::StudioIbl,
) -> [f32; 3] {
    let exposure = crate::pbr::PBR_EXPOSURE;
    let l = norm3(crate::pbr::KEY_LIGHT_DIR);
    let rad = crate::pbr::KEY_LIGHT_RADIANCE;
    let ndotv = dot3(n, v).max(1e-4);
    let ndotl = dot3(n, l);
    let h = norm3([v[0] + l[0], v[1] + l[1], v[2] + l[2]]);
    let ndoth = dot3(n, h).max(0.0);
    let mut out = base_hdr;
    let irr = ibl.sample_irradiance(n);

    // 1. Specular level and thin film: rescale the dielectric reflection the base pass drew (F0 0.04).
    let spec_gain = (ext.f0_dielectric / 0.04).clamp(0.0, 4.0);
    let r = norm3([2.0 * ndotv * n[0] - v[0], 2.0 * ndotv * n[1] - v[1], 2.0 * ndotv * n[2] - v[2]]);
    let pref = ibl.sample_specular(r, roughness.clamp(0.04, 1.0));
    let brdf = ibl.sample_brdf(ndotv, roughness.clamp(0.04, 1.0));
    let spec_ibl_diel: [f32; 3] = [
        pref[0] * (0.04 * brdf[0] + brdf[1]) * (1.0 - metal),
        pref[1] * (0.04 * brdf[0] + brdf[1]) * (1.0 - metal),
        pref[2] * (0.04 * brdf[0] + brdf[1]) * (1.0 - metal),
    ];
    let damp = 1.0 - (1.0 - metal) * roughness * roughness * 0.68;
    for c in 0..3 {
        out[c] += (spec_gain - 1.0) * spec_ibl_diel[c] * damp * ao.max(0.2) * exposure;
    }
    if ext.irid > 1e-3 {
        let tint = iridescence_tint(ndotv, ext.irid_ior, ext.irid_thick_nm);
        let spec_env = [
            pref[0] * (brdf[0] + brdf[1]),
            pref[1] * (brdf[0] + brdf[1]),
            pref[2] * (brdf[0] + brdf[1]),
        ];
        let w = ext.irid;
        for c in 0..3 {
            // Re-colour the reflection: what the film adds or takes away per channel.
            let refl = spec_env[c] * (metal * base_color[c] + (1.0 - metal) * 0.25);
            out[c] += w * refl * (tint[c] * 2.0 - 1.0) * 0.9 * exposure;
            if ndotl > 0.0 {
                let a2 = (roughness * roughness).max(0.002).powi(2);
                let d = ndoth * ndoth * (a2 - 1.0) + 1.0;
                let dg = a2 / (std::f32::consts::PI * d * d).max(1e-6);
                out[c] += w * dg.min(40.0) * 0.06 * tint[c] * rad[c] * ndotl * shadow * exposure;
            }
            out[c] = out[c].max(0.0);
        }
    }

    // 2. Anisotropy: a highlight stretched across the grain (brushed metal, satin).
    if ext.aniso > 1e-3 && ndotl > 0.0 {
        let (sr, cr) = ext.aniso_rot.sin_cos();
        let ta = norm3([t[0] * cr + b[0] * sr, t[1] * cr + b[1] * sr, t[2] * cr + b[2] * sr]);
        let ba = norm3([
            n[1] * ta[2] - n[2] * ta[1],
            n[2] * ta[0] - n[0] * ta[2],
            n[0] * ta[1] - n[1] * ta[0],
        ]);
        let alpha = (roughness * roughness).max(0.003);
        let at = (alpha * (1.0 + 2.5 * ext.aniso)).min(1.0);
        let ab = (alpha * (1.0 - 0.9 * ext.aniso)).max(0.002);
        let th = dot3(ta, h);
        let bh = dot3(ba, h);
        let dd = th * th / (at * at) + bh * bh / (ab * ab) + ndoth * ndoth;
        let d_aniso = 1.0 / (std::f32::consts::PI * at * ab * dd * dd).max(1e-6);
        let iso = {
            let a2 = alpha * alpha;
            let d = ndoth * ndoth * (a2 - 1.0) + 1.0;
            a2 / (std::f32::consts::PI * d * d).max(1e-6)
        };
        let vis = 0.25 / (ndotl.max(1e-3) * ndotv).max(0.05);
        let f0 = [
            0.04 * (1.0 - metal) + base_color[0] * metal,
            0.04 * (1.0 - metal) + base_color[1] * metal,
            0.04 * (1.0 - metal) + base_color[2] * metal,
        ];
        let delta = (d_aniso.min(60.0) - iso.min(60.0)) * vis * ext.aniso;
        for c in 0..3 {
            out[c] = (out[c] + delta * f0[c] * rad[c] * ndotl * shadow * exposure * 0.5).max(0.0);
        }
        // Environment: streak the reflection along the brushing.
        let r2 = norm3([
            r[0] + ba[0] * 0.35 * ext.aniso,
            r[1] + ba[1] * 0.35 * ext.aniso,
            r[2] + ba[2] * 0.35 * ext.aniso,
        ]);
        let pref2 = ibl.sample_specular(r2, (roughness * 0.8).clamp(0.04, 1.0));
        for c in 0..3 {
            let mix = 0.35 * ext.aniso;
            out[c] += mix * (pref2[c] - pref[c]) * f0[c] * (brdf[0] + brdf[1]) * exposure;
            out[c] = out[c].max(0.0);
        }
    }

    // 3. Diffuse transmission (subsurface stand-in): light wraps round and comes through from behind.
    if ext.subsurface > 1e-3 {
        let w = ext.subsurface * (1.0 - metal);
        let back_irr = ibl.sample_irradiance([-n[0], -n[1], -n[2]]);
        let wrap = ((ndotl + 0.6) / 1.6).clamp(0.0, 1.0);
        let lam = ndotl.max(0.0);
        for c in 0..3 {
            let sc = ext.subsurface_rgb[c] * base_color[c].sqrt();
            let soft = (wrap - lam * shadow) * rad[c] * sc / std::f32::consts::PI;
            let through = back_irr[c] * sc * 0.55 + (-ndotl).max(0.0) * rad[c] * sc * 0.25;
            out[c] = (out[c] + w * (soft.max(0.0) * 0.8 + through * 0.6 + irr[c] * sc * 0.15 * (1.0 - ao)) * exposure).max(0.0);
        }
    }

    // 4. Sheen (Charlie distribution): a pale rim where fibres catch grazing light.
    if ext.sheen > 1e-3 {
        let a = ext.sheen_rough.clamp(0.07, 1.0);
        let inv_a = 1.0 / a;
        let sin2h = (1.0 - ndoth * ndoth).max(0.0);
        let d_charlie = (2.0 + inv_a) * sin2h.powf(inv_a * 0.5) / (2.0 * std::f32::consts::PI);
        let vis = 1.0 / (4.0 * (ndotl.max(0.0) + ndotv - ndotl.max(0.0) * ndotv)).max(0.15);
        let grazing = (1.0 - ndotv).powf(1.0 + 2.0 * (1.0 - a));
        for c in 0..3 {
            let direct = if ndotl > 0.0 { d_charlie * vis * ndotl * rad[c] * shadow } else { 0.0 };
            let env = irr[c] * grazing * (0.9 - 0.4 * a) * ao;
            out[c] += ext.sheen * ext.sheen_rgb[c] * (direct * 0.8 + env) * exposure;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Painted and toon: how each feature reads without a physical renderer
// ---------------------------------------------------------------------------

fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    let h = if d < 1e-6 {
        0.0
    } else if mx == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0) / 6.0
    } else if mx == c[1] {
        ((c[2] - c[0]) / d + 2.0) / 6.0
    } else {
        ((c[0] - c[1]) / d + 4.0) / 6.0
    };
    let s = if mx > 1e-6 { d / mx } else { 0.0 };
    [h, s, mx]
}

fn hsv_to_rgb(c: [f32; 3]) -> [f32; 3] {
    let h = c[0].rem_euclid(1.0) * 6.0;
    let s = c[1].clamp(0.0, 1.0);
    let v = c[2].clamp(0.0, 1.0);
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[inline]
fn lin_to_srgb(x: f32) -> f32 {
    crate::math::linear_to_srgb(x)
}

/// Adjust a hand-painted sRGB texel for a parametric base. `col` is what the painted synthesis
/// drew from the proxy family; `ndl` the painted light term in `[-1, 1]`, `ny` the normal's
/// height, `edge` the convex-edge mask.
pub fn painted_adjust(p: &BaseParams, col: [f32; 3], ndl: f32, ny: f32, edge: f32, strokes: f32) -> [f32; 3] {
    let mut c = col;
    let base = p.color.to_linear_rgb();
    let base_s = [lin_to_srgb(base[0]), lin_to_srgb(base[1]), lin_to_srgb(base[2])];
    let [bh, bs, bv] = rgb_to_hsv(base_s);
    let lit = (ndl * 0.5 + 0.5).clamp(0.0, 1.0);
    if p.metal >= 0.5 {
        // Painted metal keeps its own hue and value; metal reads by sharp highlights and dark
        // reflections (hand-painted game art), not by going pale all over.
        let [_, _, v] = rgb_to_hsv(c);
        let mid = (bv * 0.74).clamp(0.25, 0.64);
        let shade_v = (mid * (0.62 + 0.55 * lit) + (v - mid) * 0.25).clamp(0.08, 0.92);
        let gloss = (1.0 - p.roughness as f32).clamp(0.0, 1.0);
        // One narrow highlight band near the light (wider and softer when rough) and one dark
        // reflection band just below it, as a painter places them on a polished cup.
        let band = smoothstep(0.84 - 0.08 * (1.0 - gloss as f64), 0.93, lit as f64) as f32
            * (0.25 + 0.6 * gloss);
        let dark_band = smoothstep(0.50, 0.62, lit as f64) as f32 * smoothstep(0.80, 0.70, lit as f64) as f32 * 0.40 * gloss;
        let hv = (shade_v + band * (0.98 - shade_v) - dark_band * shade_v).clamp(0.05, 0.98);
        let hs = (bs * (1.0 - 0.6 * band)).clamp(0.0, 0.95);
        c = hsv_to_rgb([bh, hs, hv]);
        let rim = smoothstep(0.45, 0.95, edge as f64) as f32 * 0.5;
        c = [c[0] + (0.97 - c[0]) * rim, c[1] + (0.97 - c[1]) * rim, c[2] + (0.95 - c[2]) * rim];
    }
    if p.sheen > 1e-3 {
        // Sheen: a pale glow painted along the silhouette-facing side (low light, steep faces).
        let side = (1.0 - ny.abs()).clamp(0.0, 1.0);
        let s = p.sheen_linear();
        let ss = [lin_to_srgb(s[0]), lin_to_srgb(s[1]), lin_to_srgb(s[2])];
        let w = (p.sheen as f32) * side.powf(1.5) * (0.25 + 0.35 * lit) * 0.7;
        c = [c[0] + (ss[0] - c[0]) * w, c[1] + (ss[1] - c[1]) * w, c[2] + (ss[2] - c[2]) * w];
    }
    if p.subsurface > 1e-3 {
        // Wax and skin: shadows stay warm and light, never grey.
        let sc = p.subsurface_linear();
        let ss = [lin_to_srgb(sc[0]), lin_to_srgb(sc[1]), lin_to_srgb(sc[2])];
        let w = (p.subsurface as f32) * (1.0 - lit) * 0.45;
        c = [c[0] + (ss[0] - c[0]) * w, c[1] + (ss[1] - c[1]) * w, c[2] + (ss[2] - c[2]) * w];
    }
    if p.iridescence > 1e-3 {
        let [h, s, v] = rgb_to_hsv(c);
        let shift = (ny * 0.5 + lit * 0.7) * (p.iridescence as f32) * 0.55;
        c = hsv_to_rgb([h + shift, (s + 0.35 * p.iridescence as f32).min(0.9), v.max(0.3)]);
    }
    if p.anisotropy > 1e-3 && p.metal < 0.5 {
        // Satin: one long soft highlight band.
        let band = smoothstep(0.55, 0.85, lit as f64) as f32 * (p.anisotropy as f32) * 0.35;
        c = [c[0] + (0.96 - c[0]) * band, c[1] + (0.96 - c[1]) * band, c[2] + (0.96 - c[2]) * band];
    }
    let _ = strokes;
    [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]
}

/// The flat colour a parametric base shows in the toon style (linear RGB).
pub fn toon_base_linear(p: &BaseParams, tint: Option<&Color>) -> [f32; 3] {
    let mut c = tint.map_or_else(|| p.color.to_linear_rgb(), |t| t.to_linear_rgb());
    if p.subsurface > 1e-3 {
        // Toon cel shadows multiply the base: a translucent material starts a touch lighter and warmer.
        let s = p.subsurface_linear();
        let w = (p.subsurface as f32) * 0.25;
        for k in 0..3 {
            c[k] = (c[k] * (1.0 - w) + (c[k].sqrt() * s[k].sqrt()) * w).clamp(0.0, 1.0);
        }
    }
    c
}

/// Toon per-corner colour for sheen and iridescence (view independent, by the corner's normal).
pub fn toon_corner_linear(p: &BaseParams, base: [f32; 3], normal: [f64; 3]) -> [f32; 3] {
    let mut c = base;
    let ny = normal[1] as f32;
    if p.iridescence > 1e-3 {
        let s = [lin_to_srgb(c[0]), lin_to_srgb(c[1]), lin_to_srgb(c[2])];
        let [h, sat, v] = rgb_to_hsv(s);
        // Hard bands of hue by the normal's height: three steps, as toon does with light.
        let band = ((ny * 0.5 + 0.5) * 3.0).floor().clamp(0.0, 2.0);
        let out = hsv_to_rgb([h + band * 0.18 * p.iridescence as f32, (sat + 0.3).min(0.9), v.max(0.35)]);
        c = [srgb_to_lin(out[0]), srgb_to_lin(out[1]), srgb_to_lin(out[2])];
    }
    if p.sheen > 1e-3 {
        let side = (1.0 - ny.abs()).clamp(0.0, 1.0);
        if side > 0.85 {
            let s = p.sheen_linear();
            let w = (p.sheen as f32) * 0.35;
            for k in 0..3 {
                c[k] = c[k] + (s[k] - c[k]) * w;
            }
        }
    }
    c
}

#[inline]
fn srgb_to_lin(x: f32) -> f32 {
    crate::math::srgb_to_linear(x)
}

/// True when any material in the scene is a parametric base that needs glTF extensions.
pub fn scene_has_extensions(scene: &crate::scene::SceneMesh) -> bool {
    scene.meshes.iter().any(|pm| {
        pm.materials
            .iter()
            .any(|m| m.principled.as_ref().is_some_and(|p| p.has_extensions()))
    })
}

/// True when any material in the scene is a parametric base the renderer shades with extra lobes.
pub fn scene_has_shade_ext(scene: &crate::scene::SceneMesh) -> bool {
    scene.meshes.iter().any(|pm| pm.materials.iter().any(|m| m.principled.is_some()))
}

/// Neutral-style plain factors and slot extensions for a parametric base.
pub fn neutral_factors(p: &BaseParams) -> (f32, f32) {
    (p.roughness as f32, p.metal as f32)
}
