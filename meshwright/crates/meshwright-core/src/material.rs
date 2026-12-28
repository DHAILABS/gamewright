use std::f64::consts::PI;

use crate::deposits::DepositSpec;
use crate::glow::GlowSpec;
use crate::image::ImageSpec;
use crate::math::{srgb_u8_to_linear, Color};
use crate::texture::{TextureKind, TextureSpec};
use crate::transparent::CutoutPattern;

/// Minimum linear luminance for a metallic base colour before `metal_tint` promotes or warns.
/// Linear 0.08 corresponds to ~sRGB #505050; darker metals lose specular F0 and read as plastic.
pub const METAL_TINT_MIN_LUMA: f64 = 0.08;

/// Below this linear luminance (~sRGB #1a1a1a), even a blacking film reads as dead matte dielectric.
pub const METAL_TINT_DIELECTRIC_LUMA: f64 = 0.01;

/// All 27 curated physically based base materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BaseMaterial {
    Oak,
    Pine,
    WeatheredWood,
    Bark,
    Granite,
    Sandstone,
    Limestone,
    Slate,
    Soil,
    Brick,
    Plaster,
    Terracotta,
    GlazedCeramic,
    CastIron,
    Steel,
    Brass,
    Copper,
    Leather,
    Linen,
    Glass,
    FrostedGlass,
    Liquid,
    Cloth,
    Silk,
    Wool,
    Canvas,
    Burlap,
    Skin,
}

impl BaseMaterial {
    /// The original 16 opaque PBR base materials (kept at length 16 for backwards compatibility).
    pub const ALL: [Self; 16] = [
        Self::Oak,
        Self::Pine,
        Self::WeatheredWood,
        Self::Bark,
        Self::Granite,
        Self::Sandstone,
        Self::Brick,
        Self::Plaster,
        Self::Terracotta,
        Self::GlazedCeramic,
        Self::CastIron,
        Self::Steel,
        Self::Brass,
        Self::Copper,
        Self::Leather,
        Self::Linen,
    ];

    /// Slice 11 optical transparent bases.
    pub const OPTICAL_ALL: [Self; 3] = [Self::Glass, Self::FrostedGlass, Self::Liquid];

    /// Slice 15 soft-goods fabric bases (in addition to existing `Linen` and `Leather`).
    pub const SOFT_GOODS_ALL: [Self; 5] = [
        Self::Cloth,
        Self::Silk,
        Self::Wool,
        Self::Canvas,
        Self::Burlap,
    ];

    /// Every base material with a name of its own (16 original opaque + 3 stone/earth + 3 optical +
    /// 5 fabric). `Skin` is not here: its name is the named base `skin` in `principled.rs`, whose
    /// family it is (slice 61 stage 4f: one definition of `skin`).
    pub const ALL_WITH_OPTICAL: [Self; 27] = [
        Self::Oak,
        Self::Pine,
        Self::WeatheredWood,
        Self::Bark,
        Self::Granite,
        Self::Sandstone,
        Self::Limestone,
        Self::Slate,
        Self::Soil,
        Self::Brick,
        Self::Plaster,
        Self::Terracotta,
        Self::GlazedCeramic,
        Self::CastIron,
        Self::Steel,
        Self::Brass,
        Self::Copper,
        Self::Leather,
        Self::Linen,
        Self::Glass,
        Self::FrostedGlass,
        Self::Liquid,
        Self::Cloth,
        Self::Silk,
        Self::Wool,
        Self::Canvas,
        Self::Burlap,
    ];

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "oak" => Ok(Self::Oak),
            "pine" => Ok(Self::Pine),
            "weathered_wood" => Ok(Self::WeatheredWood),
            "bark" => Ok(Self::Bark),
            "granite" => Ok(Self::Granite),
            "sandstone" => Ok(Self::Sandstone),
            "limestone" => Ok(Self::Limestone),
            "slate" => Ok(Self::Slate),
            "soil" => Ok(Self::Soil),
            "brick" => Ok(Self::Brick),
            "plaster" => Ok(Self::Plaster),
            "terracotta" => Ok(Self::Terracotta),
            "glazed_ceramic" => Ok(Self::GlazedCeramic),
            "cast_iron" => Ok(Self::CastIron),
            "steel" => Ok(Self::Steel),
            "brass" => Ok(Self::Brass),
            "copper" => Ok(Self::Copper),
            "leather" => Ok(Self::Leather),
            "linen" => Ok(Self::Linen),
            "glass" => Ok(Self::Glass),
            "frosted_glass" => Ok(Self::FrostedGlass),
            "liquid" => Ok(Self::Liquid),
            "cloth" => Ok(Self::Cloth),
            "silk" => Ok(Self::Silk),
            "wool" => Ok(Self::Wool),
            "canvas" => Ok(Self::Canvas),
            "burlap" => Ok(Self::Burlap),
            _ => {
                let valid: Vec<&str> = Self::ALL_WITH_OPTICAL.iter().map(|m| m.as_str()).collect();
                Err(format!(
                    "base: unknown material base {raw:?}; valid bases are: {}",
                    valid.join(", ")
                ))
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Oak => "oak",
            Self::Pine => "pine",
            Self::WeatheredWood => "weathered_wood",
            Self::Bark => "bark",
            Self::Granite => "granite",
            Self::Sandstone => "sandstone",
            Self::Limestone => "limestone",
            Self::Slate => "slate",
            Self::Soil => "soil",
            Self::Brick => "brick",
            Self::Plaster => "plaster",
            Self::Terracotta => "terracotta",
            Self::GlazedCeramic => "glazed_ceramic",
            Self::CastIron => "cast_iron",
            Self::Steel => "steel",
            Self::Brass => "brass",
            Self::Copper => "copper",
            Self::Leather => "leather",
            Self::Linen => "linen",
            Self::Glass => "glass",
            Self::FrostedGlass => "frosted_glass",
            Self::Liquid => "liquid",
            Self::Cloth => "cloth",
            Self::Silk => "silk",
            Self::Wool => "wool",
            Self::Canvas => "canvas",
            Self::Burlap => "burlap",
            Self::Skin => "skin",
        }
    }

    pub fn is_natural_stone(self) -> bool {
        matches!(
            self,
            Self::Granite | Self::Sandstone | Self::Limestone | Self::Slate
        )
    }

    pub fn is_metallic(self) -> bool {
        matches!(self, Self::CastIron | Self::Steel | Self::Brass | Self::Copper)
    }

    pub fn is_wood(self) -> bool {
        matches!(self, Self::Oak | Self::Pine | Self::WeatheredWood)
    }

    pub fn is_transparent(self) -> bool {
        matches!(self, Self::Glass | Self::FrostedGlass | Self::Liquid)
    }

    pub fn is_glass(self) -> bool {
        matches!(self, Self::Glass | Self::FrostedGlass)
    }

    pub fn is_cloth(self) -> bool {
        matches!(
            self,
            Self::Cloth | Self::Silk | Self::Linen | Self::Wool | Self::Canvas | Self::Burlap
        )
    }

    /// Preset cloth-simulation bending stiffness for fabric & hide bases.
    pub fn cloth_stiffness_preset(self) -> Option<f64> {
        match self {
            Self::Silk => Some(0.15),
            Self::Linen => Some(0.40),
            Self::Cloth => Some(0.45),
            Self::Wool => Some(0.55),
            Self::Canvas => Some(0.72),
            Self::Burlap => Some(0.78),
            Self::Leather => Some(0.90),
            _ => None,
        }
    }

    pub fn default_clarity(self) -> f64 {
        match self {
            Self::Glass => 0.92,
            Self::FrostedGlass => 0.72,
            Self::Liquid => 0.80,
            _ => 1.0,
        }
    }

    pub fn ior(self) -> f32 {
        match self {
            Self::Glass | Self::FrostedGlass => 1.50,
            Self::Liquid => 1.333,
            _ => 1.50,
        }
    }

    /// Canonical default sRGB hex colour for an untinted base material.
    pub fn default_hex(self) -> &'static str {
        match self {
            Self::Oak => "#8c6239",
            Self::Pine => "#c8a26a",
            Self::WeatheredWood => "#867e72",
            Self::Bark => "#564132",
            Self::Granite => "#6e6d6b",
            Self::Sandstone => "#b39872",
            Self::Limestone => "#b8b3a6",
            Self::Slate => "#4c5259",
            Self::Soil => "#5b4634",
            Self::Brick => "#9b4c38",
            Self::Plaster => "#d8d0c2",
            Self::Terracotta => "#b56244",
            Self::GlazedCeramic => "#cfd8d4",
            Self::CastIron => "#5c6066",
            Self::Steel => "#b8bec4",
            Self::Brass => "#cfa84c",
            Self::Copper => "#cf7b56",
            Self::Leather => "#6b4228",
            Self::Linen => "#cec2ac",
            Self::Glass => "#eef5f4",
            Self::FrostedGlass => "#e4ecee",
            Self::Liquid => "#c8e2ea",
            Self::Cloth => "#cfc4b0",
            Self::Silk => "#dfd4c0",
            Self::Wool => "#b5a894",
            Self::Canvas => "#c6b89e",
            Self::Burlap => "#a88f68",
            Self::Skin => "#a67a5b",
        }
    }

    pub fn default_color(self) -> Color {
        Color::parse_named(self.as_str().to_string(), self.default_hex())
            .expect("hardcoded default_hex is valid")
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Oak => "base oak: warm hardwood with cathedral grain, open pores, and end-grain rings",
            Self::Pine => "base pine: pale golden softwood with straight grain, subtle knots, and end rings",
            Self::WeatheredWood => "base weathered_wood: sun-bleached silver-grey aged timber with raised grain and checks",
            Self::Bark => "base bark: dark rough furrowed tree bark with deep vertical ridges",
            Self::Granite => "base granite: weathered mottled igneous stone with real-scale crystal speckle, pale exposed tops, and dark hollows",
            Self::Sandstone => "base sandstone: warm bedded sedimentary stone with ochre mottling, fine quartz grit, and weathered strata",
            Self::Limestone => "base limestone: pale chalky carbonate stone with broad mottling, fine calcite veins, and dissolved hollows",
            Self::Slate => "base slate: cool blue-grey metamorphic stone with parallel cleavage layers and subtle mineral sheen",
            Self::Soil => "base soil: dark earthy field loam with clods, fine grit, and damp matte finish",
            Self::Brick => "base brick: kiln-fired clay bricks in running bond with recessed pale rough mortar",
            Self::Plaster => "base plaster: warm lime plaster with gentle trowel undulations and fine sand speckle",
            Self::Terracotta => "base terracotta: continuous baked clay with fine pores and subtle kiln mottling",
            Self::GlazedCeramic => "base glazed_ceramic: glossy fired ceramic glaze with gentle ripple and fine crackle",
            Self::CastIron => "base cast_iron: dark rough sand-cast metallic iron with micro-pitting and scale",
            Self::Steel => "base steel: bright brushed metallic steel with fine directional streaks",
            Self::Brass => "base brass: warm golden metal, satin-dull in general and polishing bright on worn edges",
            Self::Copper => "base copper: warm reddish-orange metal that polishes on worn edges",
            Self::Leather => "base leather: supple saddle-brown pebbled hide with organic creases",
            Self::Linen => "base linen: matte natural woven fabric with warp-and-weft thread relief",
            Self::Glass => "base glass: clear optical glass (IOR 1.50, tintable) with Fresnel reflections and transmission",
            Self::FrostedGlass => "base frosted_glass: etched sandblasted translucent glass with soft diffused transmission",
            Self::Liquid => "base liquid: clear or tinted optical liquid (IOR 1.333) controlled by tint and clarity",
            Self::Cloth => "base cloth: general matte plain-weave fabric with balanced warp-and-weft texture",
            Self::Silk => "base silk: fine lustrous twill fabric with soft satin sheen and delicate weave",
            Self::Wool => "base wool: thick matte felted twill fabric with warm fuzzy fibre micro-relief",
            Self::Canvas => "base canvas: heavy tight basket-weave duck cloth with crisp stout threads",
            Self::Burlap => "base burlap: coarse open-weave jute sacking with thick slubbed yarns and deep gaps",
            Self::Skin => "base skin: living human skin with warm subsurface-like undertone variation and fine organic pore roughness",
        }
    }

    /// Map a Slice 7 procedural `TextureKind` to its Slice 8 realistic base material.
    pub fn from_texture_kind(kind: TextureKind) -> Self {
        match kind {
            TextureKind::Stone => Self::Granite,
            TextureKind::RoughStone => Self::Sandstone,
            TextureKind::Plaster => Self::Plaster,
            TextureKind::Wood | TextureKind::WoodEnd => Self::Oak,
            TextureKind::Metal => Self::CastIron,
            TextureKind::Cloth => Self::Linen,
            TextureKind::Leather => Self::Leather,
            TextureKind::Dirt => Self::Sandstone,
        }
    }
}

/// Optional coating layered over a base material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoatingKind {
    Paint,
    Varnish,
    Rust,
    Soot,
    Verdigris,
    Enamel,
    Blacking,
    Lacquer,
}

impl CoatingKind {
    /// The original 6 PBR coatings (kept at length 6 for backwards compatibility).
    pub const ALL: [Self; 6] = [
        Self::Paint,
        Self::Varnish,
        Self::Rust,
        Self::Soot,
        Self::Verdigris,
        Self::Enamel,
    ];

    /// Complete coating list including Slice 8b `blacking` and Slice 11 `lacquer` (8 coatings).
    pub const ALL_COATINGS: [Self; 8] = [
        Self::Paint,
        Self::Varnish,
        Self::Rust,
        Self::Soot,
        Self::Verdigris,
        Self::Enamel,
        Self::Blacking,
        Self::Lacquer,
    ];

    /// Alias kept for callers referencing the full optical coating list.
    pub const ALL_WITH_OPTICAL: [Self; 8] = Self::ALL_COATINGS;

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "paint" => Ok(Self::Paint),
            "varnish" => Ok(Self::Varnish),
            "rust" => Ok(Self::Rust),
            "soot" => Ok(Self::Soot),
            "verdigris" => Ok(Self::Verdigris),
            "enamel" => Ok(Self::Enamel),
            "blacking" => Ok(Self::Blacking),
            "lacquer" => Ok(Self::Lacquer),
            _ => {
                let valid: Vec<&str> = Self::ALL_COATINGS.iter().map(|c| c.as_str()).collect();
                Err(format!(
                    "coating: unknown coating {raw:?}; valid coatings are: {}",
                    valid.join(", ")
                ))
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paint => "paint",
            Self::Varnish => "varnish",
            Self::Rust => "rust",
            Self::Soot => "soot",
            Self::Verdigris => "verdigris",
            Self::Enamel => "enamel",
            Self::Blacking => "blacking",
            Self::Lacquer => "lacquer",
        }
    }

    /// True for deposit/patina coatings that collect in cavities and lower areas rather than
    /// covering the entire surface and wearing off convex edges.
    pub fn is_crevice_deposit(self) -> bool {
        matches!(self, Self::Rust | Self::Soot | Self::Verdigris)
    }

    pub fn default_tint_hex(self) -> Option<&'static str> {
        match self {
            Self::Paint => Some("#a63a2e"),
            Self::Enamel => Some("#d8d4c8"),
            Self::Blacking => Some("#2e3033"),
            _ => None,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Paint => "coating paint: opaque satin paint (coating_tint) that wears off convex edges to expose the base",
            Self::Varnish => "coating varnish: clear glossy finish enriching the base colour and wearing off exposed edges",
            Self::Rust => "coating rust: rough iron-oxide patina collecting in crevices, cavities, and lower areas",
            Self::Soot => "coating soot: velvety dark carbon deposit collecting in crevices and sheltered/lower areas",
            Self::Verdigris => "coating verdigris: chalky blue-green copper/brass patina collecting in crevices and lower areas",
            Self::Enamel => "coating enamel: glossy vitreous enamel (coating_tint) chipping cleanly at worn convex edges",
            Self::Blacking => "coating blacking: thin dark stove-black/gun-bluing/oiled-iron film (coating_tint) wearing through to bright metal on edges and touch points",
            Self::Lacquer => "coating lacquer: clear glossy clearcoat layer (KHR_materials_clearcoat) letting the base show underneath",
        }
    }
}

/// One-line descriptions of every base material and coating (`mw.materials()`).
pub fn material_catalog() -> Vec<String> {
    let mut out = Vec::with_capacity(
        BaseMaterial::ALL_WITH_OPTICAL.len() + CoatingKind::ALL_COATINGS.len(),
    );
    for b in BaseMaterial::ALL_WITH_OPTICAL {
        out.push(b.description().to_string());
    }
    for c in CoatingKind::ALL_COATINGS {
        out.push(c.description().to_string());
    }
    // Slice 32: named bases built on the parametric base.
    for n in crate::principled::NAMED_BASES {
        out.push(crate::principled::named_base_description(n).to_string());
    }
    out
}

/// Layered physically based material attached to a `Part` or `Group`.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialSpec {
    pub base: BaseMaterial,
    pub tint: Option<Color>,
    pub coating: Option<CoatingKind>,
    pub coating_tint: Option<Color>,
    pub wear: f64,
    pub grime: f64,
    pub scale: f64,
    pub seed: i64,
    /// Optional emissive glow colour & strength (`emissiveFactor` + `KHR_materials_emissive_strength`).
    pub glow: Option<GlowSpec>,
    /// When false on `BaseMaterial::Brick`, paints one brick's continuous fired-clay face with
    /// no painted mortar grid (for bricks modelled individually as 3D parts). Default `true`.
    pub mortar: bool,
    /// Localized proximity deposits (`mw.near(...)`) layered onto this material.
    pub deposits: Vec<DepositSpec>,
    /// Optical clarity in `[0.0, 1.0]` for transparent bases (`None` uses base default).
    pub clarity: Option<f64>,
    /// Optional alpha cut-out pattern (`alphaMode: MASK`, `doubleSided: true`).
    pub cutout: Option<CutoutPattern>,
    /// Optional explicit material slot name (used in `style="neutral"` glTF export).
    pub name: Option<String>,
    /// Optional picture-based material (`mw.image(...)`) replacing the procedural base recipe.
    pub image_base: Option<ImageSpec>,
    /// When true, `from_legacy_color` marks a synthetic matte fallback for parts without `.material()`.
    pub is_plain_color_fallback: bool,
    /// Slice 32: a parametric base (`mw.base(...)` or a named base built on it); `base` then holds
    /// its proxy family. `None` for every material made before slice 32.
    pub principled: Option<std::sync::Arc<crate::principled::BaseParams>>,
    /// Slice 32: layers blended over this material by masks (`mw.layers(...)`).
    pub layers: Vec<crate::layers::LayerSpec>,
}

impl MaterialSpec {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        base: BaseMaterial,
        tint: Option<Color>,
        coating: Option<CoatingKind>,
        coating_tint: Option<Color>,
        wear: f64,
        grime: f64,
        scale: f64,
        seed: i64,
    ) -> Result<Self, String> {
        Self::new_ex(
            base,
            tint,
            coating,
            coating_tint,
            wear,
            grime,
            scale,
            seed,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_ex(
        base: BaseMaterial,
        tint: Option<Color>,
        coating: Option<CoatingKind>,
        coating_tint: Option<Color>,
        wear: f64,
        grime: f64,
        scale: f64,
        seed: i64,
        clarity: Option<f64>,
        cutout: Option<CutoutPattern>,
    ) -> Result<Self, String> {
        if !wear.is_finite() || !(0.0..=1.0).contains(&wear) {
            return Err(format!("wear: invalid value {wear}; must be in [0.0, 1.0]"));
        }
        if !grime.is_finite() || !(0.0..=1.0).contains(&grime) {
            return Err(format!("grime: invalid value {grime}; must be in [0.0, 1.0]"));
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Err(format!("scale: invalid value {scale}; must be a finite number > 0"));
        }
        if let Some(cl) = clarity {
            if !cl.is_finite() || !(0.0..=1.0).contains(&cl) {
                return Err(format!(
                    "clarity: invalid value {cl}; must be in [0.0, 1.0]"
                ));
            }
        }
        Ok(Self {
            base,
            tint,
            coating,
            coating_tint,
            wear,
            grime,
            scale,
            seed,
            glow: None,
            mortar: true,
            deposits: Vec::new(),
            clarity,
            cutout,
            name: None,
            image_base: None,
            is_plain_color_fallback: false,
            principled: None,
            layers: Vec::new(),
        })
    }

    /// Slice 32: a material on a parametric base (`mw.base(...)` or a named base).
    #[allow(clippy::too_many_arguments)]
    pub fn new_principled(
        params: crate::principled::BaseParams,
        tint: Option<Color>,
        coating: Option<CoatingKind>,
        coating_tint: Option<Color>,
        wear: f64,
        grime: f64,
        scale: f64,
        seed: i64,
        clarity: Option<f64>,
        cutout: Option<CutoutPattern>,
    ) -> Result<Self, String> {
        params.validate()?;
        // Slice 32b: a tinted cloth's sheen follows the tint (felt tinted near black glowed green,
        // its default colour, on thin plates).
        let mut params = params;
        if let (Some(t), true) = (tint.as_ref(), params.sheen > 1e-3 && params.sheen_color.is_none()) {
            params.color = t.clone();
        }
        let base = params.proxy_base();
        if base == BaseMaterial::Skin {
            // The named base `skin` is the `Skin` family itself: every style draws it by family
            // (slice 61), so it carries no parametric recipe of its own.
            return Self::new_ex(base, tint, coating, coating_tint, wear, grime, scale, seed, clarity, cutout);
        }
        let clarity = clarity.or_else(|| if base.is_transparent() { params.clarity() } else { None });
        let mut m = Self::new_ex(base, tint, coating, coating_tint, wear, grime, scale, seed, clarity, cutout)?;
        m.principled = Some(std::sync::Arc::new(params));
        Ok(m)
    }

    /// Slice 32: this material with layers blended over it.
    pub fn with_layers(mut self, layers: Vec<crate::layers::LayerSpec>) -> Self {
        self.layers = layers;
        self
    }

    /// Name of the base for reports and slot names (a named or parametric base's own name).
    pub fn base_name(&self) -> &str {
        match &self.principled {
            Some(p) => p.name.as_str(),
            None => self.base.as_str(),
        }
    }

    /// Index of refraction (a parametric base's own, else the base family's).
    pub fn ior(&self) -> f32 {
        match &self.principled {
            Some(p) => p.ior as f32,
            None => self.base.ior(),
        }
    }

    pub fn with_name(mut self, name: Option<String>) -> Self {
        self.name = name;
        self
    }

    pub fn with_image_base(mut self, image_base: Option<ImageSpec>) -> Self {
        self.image_base = image_base;
        self
    }

    pub fn is_metallic_effective(&self) -> bool {
        if let Some(ref img) = self.image_base {
            img.is_metallic()
        } else {
            self.base.is_metallic()
        }
    }

    pub fn is_wood_aligned(&self) -> bool {
        if let Some(ref img) = self.image_base {
            img.is_wood_aligned()
        } else {
            self.base.is_wood()
        }
    }

    pub fn with_glow(mut self, glow: Option<GlowSpec>) -> Self {
        self.glow = glow;
        self
    }

    pub fn with_mortar(mut self, mortar: bool) -> Self {
        self.mortar = mortar;
        self
    }

    pub fn with_deposits(mut self, deposits: Vec<DepositSpec>) -> Self {
        self.deposits = deposits;
        self
    }

    pub fn effective_clarity(&self) -> f64 {
        self.clarity.unwrap_or_else(|| self.base.default_clarity())
    }

    pub fn is_transparent(&self) -> bool {
        self.base.is_transparent()
    }

    pub fn is_cutout(&self) -> bool {
        self.cutout.is_some()
    }

    pub fn has_clearcoat(&self) -> bool {
        self.coating == Some(CoatingKind::Lacquer) || self.principled_coat() > 0.0
    }

    /// Slice 32: a parametric base's own coat (`coat=`), when no lacquer coating sets one.
    fn principled_coat(&self) -> f32 {
        match &self.principled {
            Some(p) if self.coating != Some(CoatingKind::Lacquer) && p.coat > 1e-3 => {
                (p.coat * (1.0 - 0.30 * self.wear)).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        }
    }

    pub fn clearcoat_factor(&self) -> f32 {
        if self.coating == Some(CoatingKind::Lacquer) {
            (1.0 - 0.30 * (self.wear as f32)).clamp(0.45, 1.0)
        } else {
            self.principled_coat()
        }
    }

    pub fn clearcoat_roughness(&self) -> f32 {
        if self.coating == Some(CoatingKind::Lacquer) {
            (0.05 + 0.12 * (self.wear as f32)).clamp(0.04, 0.25)
        } else if let Some(p) = self.principled.as_ref().filter(|_| self.principled_coat() > 0.0) {
            (p.coat_roughness + 0.12 * self.wear).clamp(0.04, 0.5) as f32
        } else {
            0.0
        }
    }

    /// Synthesize a realistic material from a Slice 7 `TextureSpec` (for backwards compatibility).
    pub fn from_texture_spec(spec: &TextureSpec) -> Self {
        let base = BaseMaterial::from_texture_kind(spec.kind);
        let grime = spec.grime.as_ref().map_or(0.0, |g| (g.amount * 0.85).clamp(0.0, 1.0));
        // For Slice 7's `metal` with a dark colour, keep iron readable under PBR without tripping plastic look.
        let tint = if spec.kind == TextureKind::Metal {
            let lin = spec.color.to_linear_rgb();
            let luma = linear_luma(lin);
            if luma < METAL_TINT_MIN_LUMA as f32 {
                // Keep untinted cast_iron default when Slice 7 dark iron hex was used.
                None
            } else {
                Some(spec.color.clone())
            }
        } else {
            Some(spec.color.clone())
        };
        let coating = if spec.kind == TextureKind::Metal && spec.accent.is_some() {
            Some(CoatingKind::Rust)
        } else {
            None
        };
        Self {
            base,
            tint,
            coating,
            coating_tint: None,
            wear: if coating.is_some() { 0.35 } else { 0.0 },
            grime,
            scale: spec.scale.max(1e-3),
            seed: spec.seed,
            glow: None,
            mortar: true,
            deposits: Vec::new(),
            clarity: None,
            cutout: None,
            name: None,
            image_base: None,
            is_plain_color_fallback: false,
            principled: None,
            layers: Vec::new(),
        }
    }

    /// Synthesize a clean matte dielectric material for parts that only specified `color=`.
    pub fn from_plain_color(color: &Color, seed: i64) -> Self {
        Self {
            base: BaseMaterial::Plaster,
            tint: Some(color.clone()),
            coating: None,
            coating_tint: None,
            wear: 0.0,
            grime: 0.0,
            scale: 1.0,
            seed,
            glow: None,
            mortar: true,
            deposits: Vec::new(),
            clarity: None,
            cutout: None,
            name: None,
            image_base: None,
            is_plain_color_fallback: true,
            principled: None,
            layers: Vec::new(),
        }
    }

    /// Representative display colour (used for flat style, parts legend, and `ColorReport`).
    pub fn preview_color(&self) -> Color {
        if let Some(c) = self.coating {
            if !c.is_crevice_deposit() {
                if let Some(ref ct) = self.coating_tint {
                    return ct.clone();
                }
                if let Some(hex) = c.default_tint_hex() {
                    return Color::parse_named(c.as_str().to_string(), hex)
                        .expect("valid default coating hex");
                }
            }
        }
        if let Some(ref t) = self.tint {
            return t.clone();
        }
        if let Some(ref img) = self.image_base {
            return img.average_color();
        }
        if let Some(ref p) = self.principled {
            return p.color.clone();
        }
        self.base.default_color()
    }

    /// Effective base linear RGB colour (tint if set, else the base material's canonical colour).
    pub fn effective_base_linear(&self) -> [f32; 3] {
        match &self.tint {
            Some(c) => c.to_linear_rgb(),
            None => match &self.image_base {
                Some(img) => img.average_color().to_linear_rgb(),
                None => match &self.principled {
                    Some(p) => p.color.to_linear_rgb(),
                    None => self.base.default_color().to_linear_rgb(),
                },
            },
        }
    }

    /// When a metallic base is given a dark tint below `METAL_TINT_MIN_LUMA` (but above
    /// `METAL_TINT_DIELECTRIC_LUMA`) without a conflicting film coating, promote that tint to
    /// a `blacking` coating colour so the underlying metal stays metallic.
    pub fn auto_blacking_color(&self) -> Option<Color> {
        if self.is_plain_color_fallback || !self.is_metallic_effective() {
            return None;
        }
        let tint = self.tint.as_ref()?;
        let luma = linear_luma(tint.to_linear_rgb()) as f64;
        if luma >= METAL_TINT_MIN_LUMA || luma < METAL_TINT_DIELECTRIC_LUMA {
            return None;
        }
        let conflicting_film = matches!(
            self.coating,
            Some(CoatingKind::Paint | CoatingKind::Enamel | CoatingKind::Varnish)
        ) || (self.coating == Some(CoatingKind::Blacking)
            && self.coating_tint.is_some());
        if conflicting_film {
            return None;
        }
        Some(tint.clone())
    }

    /// True when `metal_tint` should warn because a dark metallic tint will produce a
    /// dielectric-looking result (either near-black `< METAL_TINT_DIELECTRIC_LUMA`, or paired
    /// with a conflicting film coating that prevents promoting it to `blacking`).
    pub fn should_warn_metal_tint(&self) -> bool {
        if self.is_plain_color_fallback || !self.is_metallic_effective() {
            return false;
        }
        let Some(ref tint) = self.tint else {
            return false;
        };
        let luma = linear_luma(tint.to_linear_rgb()) as f64;
        luma < METAL_TINT_MIN_LUMA && self.auto_blacking_color().is_none()
    }

    /// Palette colours to validate with `off_palette`: only `tint` and `coating_tint`.
    /// Untinted bases are exempt because their colour is the material's own.
    pub fn palette_colors(&self) -> Vec<Color> {
        let mut out = Vec::new();
        if let Some(ref t) = self.tint {
            out.push(t.clone());
        }
        if let Some(ref ct) = self.coating_tint {
            if !out.contains(ct) {
                out.push(ct.clone());
            }
        }
        if let Some(ref g) = self.glow {
            if !out.contains(&g.color) {
                out.push(g.color.clone());
            }
        }
        if let Some(ref p) = self.principled {
            if self.tint.is_none() {
                for c in p.palette_colors() {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
        }
        for l in &self.layers {
            for c in l.material.palette_colors() {
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        out
    }

    /// Deterministic hash for caching and copy-group matching.
    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, self.base as u64 + 1);
        if let Some(ref t) = self.tint {
            for b in t.hex.as_bytes() {
                mix(h, *b as u64);
            }
        } else {
            mix(h, 0x55aa);
        }
        mix(h, self.coating.map_or(0, |c| c as u64 + 1));
        if let Some(ref ct) = self.coating_tint {
            for b in ct.hex.as_bytes() {
                mix(h, *b as u64);
            }
        } else {
            mix(h, 0xaa55);
        }
        mix(h, (self.wear * 10000.0).round() as i64 as u64);
        mix(h, (self.grime * 10000.0).round() as i64 as u64);
        mix(h, (self.scale * 10000.0).round() as i64 as u64);
        mix(h, self.seed as u64);
        if let Some(ref g) = self.glow {
            g.mix_hash(h);
        }
        mix(h, self.mortar as u64);
        mix(h, self.deposits.len() as u64);
        for d in &self.deposits {
            d.hash_into(h);
        }
        mix(h, self.is_plain_color_fallback as u64);
        if let Some(cl) = self.clarity {
            mix(h, 0xC1A0 ^ ((cl * 10000.0).round() as i64 as u64));
        }
        if let Some(ref co) = self.cutout {
            co.hash_into(h);
        }
        if let Some(ref img) = self.image_base {
            img.hash_into(h);
        }
        // Slice 32 (only when present, so older materials hash as before).
        if let Some(ref p) = self.principled {
            p.hash_into(h);
        }
        if !self.layers.is_empty() {
            mix(h, 0x1a7e_5000 ^ self.layers.len() as u64);
            for l in &self.layers {
                l.hash_into(h);
            }
        }
    }
}

/// Output of sampling a material recipe or composed surface at a texel.
#[derive(Debug, Clone, Copy)]
pub struct PbrSample {
    /// Linear RGB base colour in `[0, 1]`.
    pub base_color: [f32; 3],
    /// Perceptual roughness in `[0.04, 1.0]`.
    pub roughness: f32,
    /// Metallic factor in `[0.0, 1.0]`.
    pub metalness: f32,
    /// Micro-normal in local material `(u, v, N)` tangent space (unit vector, z > 0).
    pub micro_normal: [f32; 3],
}

/// Geometry masks computed per texel in `bake.rs`.
#[derive(Debug, Clone, Copy)]
pub struct TexelMasks {
    /// Ambient occlusion in `[0, 1]` (1 = fully open, 0 = fully occluded).
    pub ao: f32,
    /// Convex edge proximity in `[0, 1]` (1 right on a convex edge, 0 on flat interior).
    pub edge_wear: f32,
    /// Concave edge + occlusion crevice factor in `[0, 1]` (1 deep inside a crevice).
    pub cavity: f32,
    /// Height above the ground plane in metres (`>= 0`).
    pub height_m: f32,
    /// Total height of the asset in metres (for relative ground-grime falloff).
    pub asset_height_m: f32,
    /// Up-facing factor `clamp(N.y, 0, 1)`.
    pub up_facing: f32,
}

#[inline]
pub fn linear_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

// ---------------------------------------------------------------------------
// Deterministic periodic 2D/3D procedural noise helpers (zero external deps)
// ---------------------------------------------------------------------------

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn hash2_u01(ix: i32, iy: i32, seed: u64) -> f64 {
    let key = ((ix as u32 as u64) << 32) ^ (iy as u32 as u64) ^ seed.wrapping_mul(0x517c_c1b7_2722_0a95);
    let h = splitmix64(key);
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn hash3_u01(ix: i32, iy: i32, iz: i32, seed: u64) -> f64 {
    let key = ((ix as u32 as u64).wrapping_mul(73856093))
        ^ ((iy as u32 as u64).wrapping_mul(19349663))
        ^ ((iz as u32 as u64).wrapping_mul(83492791))
        ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let h = splitmix64(key);
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn smooth5(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn scale_rgb(c: [f32; 3], factor: f32) -> [f32; 3] {
    [
        (c[0] * factor).clamp(0.0, 1.0),
        (c[1] * factor).clamp(0.0, 1.0),
        (c[2] * factor).clamp(0.0, 1.0),
    ]
}

#[inline]
fn hex_lin(r: u8, g: u8, b: u8) -> [f32; 3] {
    [srgb_u8_to_linear(r), srgb_u8_to_linear(g), srgb_u8_to_linear(b)]
}

#[inline]
fn wrap_i32(x: i32, period: i32) -> i32 {
    let r = x % period;
    if r < 0 { r + period } else { r }
}

/// Periodic 2D value noise on normalized `(u, v)` in `[0, 1)` repeating cleanly every `(px, py)` cells.
#[inline]
pub(crate) fn periodic_noise_2d(u: f64, v: f64, px: u32, py: u32, seed: u64) -> f64 {
    let px_i = px.max(1) as i32;
    let py_i = py.max(1) as i32;
    let u01 = u - u.floor();
    let v01 = v - v.floor();
    let x = u01 * (px_i as f64);
    let y = v01 * (py_i as f64);
    let x0 = x as i32;
    let y0 = y as i32;
    let fx = smooth5(x - x0 as f64);
    let fy = smooth5(y - y0 as f64);
    let ix0 = if x0 >= px_i { x0 - px_i } else { x0 };
    let iy0 = if y0 >= py_i { y0 - py_i } else { y0 };
    let ix1 = if ix0 + 1 >= px_i { 0 } else { ix0 + 1 };
    let iy1 = if iy0 + 1 >= py_i { 0 } else { iy0 + 1 };

    let v00 = hash2_u01(ix0, iy0, seed);
    let v10 = hash2_u01(ix1, iy0, seed);
    let v01 = hash2_u01(ix0, iy1, seed);
    let v11 = hash2_u01(ix1, iy1, seed);
    let vx0 = lerp(v00, v10, fx);
    let vx1 = lerp(v01, v11, fx);
    lerp(vx0, vx1, fy)
}

/// Periodic 2D FBM in `[0, 1]` over normalized `(u, v)` in `[0, 1)`.
pub(crate) fn periodic_fbm_2d(u: f64, v: f64, base_px: u32, base_py: u32, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut px = base_px.max(1);
    let mut py = base_py.max(1);
    for o in 0..octaves {
        sum += amp * periodic_noise_2d(u, v, px, py, seed.wrapping_add((o as u64) * 131 + 17));
        norm += amp;
        amp *= 0.5;
        px = px.saturating_mul(2);
        py = py.saturating_mul(2);
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

/// Periodic 2D Voronoi returning `(f1_dist, edge_dist_f2_minus_f1, cell_hash)` in `[0, 1]`.
pub(crate) fn periodic_voronoi_2d(u: f64, v: f64, px: u32, py: u32, seed: u64) -> (f64, f64, f64) {
    let px_i = px.max(1) as i32;
    let py_i = py.max(1) as i32;
    let x = u.rem_euclid(1.0) * (px_i as f64);
    let y = v.rem_euclid(1.0) * (py_i as f64);
    let cx = x.floor() as i32;
    let cy = y.floor() as i32;

    let mut d1 = 1e9_f64;
    let mut d2 = 1e9_f64;
    let mut best_hash = 0.5_f64;

    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = cx + dx;
            let ny = cy + dy;
            let wx = wrap_i32(nx, px_i);
            let wy = wrap_i32(ny, py_i);
            let jx = hash2_u01(wx, wy, seed ^ 0x1111_2222);
            let jy = hash2_u01(wx, wy, seed ^ 0x3333_4444);
            let px_c = (nx as f64) + 0.15 + 0.70 * jx;
            let py_c = (ny as f64) + 0.15 + 0.70 * jy;
            let dist = (px_c - x).hypot(py_c - y);
            if dist < d1 {
                d2 = d1;
                d1 = dist;
                best_hash = hash2_u01(wx, wy, seed ^ 0x5555_6666);
            } else if dist < d2 {
                d2 = dist;
            }
        }
    }
    (d1.min(1.5), (d2 - d1).max(0.0), best_hash)
}

/// Smooth 3D value noise in `[0, 1]` for organic wear/grime breakup in world space.
/// When `tile_x` is `Some(L)`, X wraps periodically with period `L` so tiled pieces stay seamless!
pub fn world_noise_3d(pos: [f64; 3], freq: f64, tile_x: Option<f64>, seed: u64) -> f64 {
    let (x, period_x) = match tile_x {
        Some(l) if l > 1e-6 => {
            let cells = (l * freq).round().max(1.0) as i32;
            let u = (pos[0] / l).rem_euclid(1.0) * (cells as f64);
            (u, Some(cells))
        }
        _ => (pos[0] * freq, None),
    };
    let y = pos[1] * freq;
    let z = pos[2] * freq;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let z0 = z.floor() as i32;
    let fx = smooth5(x - x0 as f64);
    let fy = smooth5(y - y0 as f64);
    let fz = smooth5(z - z0 as f64);

    let ix0 = match period_x {
        Some(p) => wrap_i32(x0, p),
        None => x0,
    };
    let ix1 = match period_x {
        Some(p) => wrap_i32(x0 + 1, p),
        None => x0 + 1,
    };

    let c000 = hash3_u01(ix0, y0, z0, seed);
    let c100 = hash3_u01(ix1, y0, z0, seed);
    let c010 = hash3_u01(ix0, y0 + 1, z0, seed);
    let c110 = hash3_u01(ix1, y0 + 1, z0, seed);
    let c001 = hash3_u01(ix0, y0, z0 + 1, seed);
    let c101 = hash3_u01(ix1, y0, z0 + 1, seed);
    let c011 = hash3_u01(ix0, y0 + 1, z0 + 1, seed);
    let c111 = hash3_u01(ix1, y0 + 1, z0 + 1, seed);

    let x00 = lerp(c000, c100, fx);
    let x10 = lerp(c010, c110, fx);
    let x01 = lerp(c001, c101, fx);
    let x11 = lerp(c011, c111, fx);
    let y0v = lerp(x00, x10, fy);
    let y1v = lerp(x01, x11, fy);
    lerp(y0v, y1v, fz)
}

pub fn world_fbm_3d(pos: [f64; 3], base_freq: f64, octaves: u32, tile_x: Option<f64>, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut freq = base_freq;
    for o in 0..octaves {
        sum += amp * world_noise_3d(pos, freq, tile_x, seed.wrapping_add((o as u64) * 97 + 13));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

// ---------------------------------------------------------------------------
// Base material scalar height + colour/roughness/metalness evaluation
// ---------------------------------------------------------------------------

#[inline]
pub(crate) fn scaled_cells(base_per_2m: f64, period_m: f64, scale: f64) -> u32 {
    let effective_m = period_m / scale.max(1e-3);
    ((base_per_2m * (effective_m / 2.0)).round().max(1.0)) as u32
}

struct BaseEval {
    color: [f32; 3],
    roughness: f32,
    metalness: f32,
    height: f64,
    normal_strength: f64,
}

fn eval_base_raw(
    base: BaseMaterial,
    base_lin: [f32; 3],
    u_m: f64,
    v_m: f64,
    is_end_face: bool,
    period_m: f64,
    scale: f64,
    seed: u64,
    brick_mortar: bool,
) -> BaseEval {
    let p_m = period_m.max(0.05);
    let u = (u_m / p_m).rem_euclid(1.0);
    let v = (v_m / p_m).rem_euclid(1.0);

    match base {
        BaseMaterial::Oak => {
            if is_end_face {
                let c_xy = scaled_cells(6.0, p_m, scale);
                let warp = periodic_fbm_2d(u, v, c_xy, c_xy, 3, seed ^ 0x101);
                let dx = (u - 0.5) * (p_m / scale);
                let dy = (v - 0.5) * (p_m / scale);
                let r = dx.hypot(dy) * 28.0 + warp * 3.5;
                let ring = 0.5 + 0.5 * (r * PI * 2.0).sin();
                let pores = periodic_noise_2d(u, v, scaled_cells(96.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0x102);
                let shade = (0.78 + 0.34 * ring - 0.08 * (1.0 - pores)) as f32;
                let rough = (0.64 + 0.14 * (1.0 - ring) + 0.06 * (1.0 - pores)).clamp(0.45, 0.90) as f32;
                let h = 0.35 * ring - 0.25 * (1.0 - pores);
                BaseEval {
                    color: scale_rgb(base_lin, shade),
                    roughness: rough,
                    metalness: 0.0,
                    height: h,
                    normal_strength: 0.32,
                }
            } else {
                let cu = scaled_cells(4.0, p_m, scale);
                let cv = scaled_cells(48.0, p_m, scale);
                let warp = periodic_fbm_2d(u, v, cu, scaled_cells(10.0, p_m, scale), 3, seed ^ 0x201);
                let grain_arg = (v * (cv as f64) * 0.55 + warp * 5.2) * PI * 2.0;
                let cathedral = 0.5 + 0.5 * grain_arg.sin();
                let fine_fibers = periodic_noise_2d(u, v, scaled_cells(14.0, p_m, scale), scaled_cells(220.0, p_m, scale), seed ^ 0x202);
                let pores = periodic_noise_2d(u, v, scaled_cells(40.0, p_m, scale), scaled_cells(240.0, p_m, scale), seed ^ 0x203);
                let pore_pit = smoothstep(0.78, 0.94, pores);
                let streak = periodic_noise_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0x204);
                let shade = (0.76 + 0.24 * cathedral + 0.16 * (fine_fibers - 0.5) + 0.12 * (streak - 0.5) - 0.26 * pore_pit) as f32;
                let rough = (0.56 + 0.16 * (1.0 - cathedral) + 0.18 * pore_pit).clamp(0.42, 0.88) as f32;
                let h = 0.30 * cathedral + 0.32 * fine_fibers - 0.65 * pore_pit;
                BaseEval {
                    color: scale_rgb(base_lin, shade),
                    roughness: rough,
                    metalness: 0.0,
                    height: h,
                    normal_strength: 0.44,
                }
            }
        }
        BaseMaterial::Pine => {
            if is_end_face {
                let c_xy = scaled_cells(6.0, p_m, scale);
                let warp = periodic_fbm_2d(u, v, c_xy, c_xy, 2, seed ^ 0x301);
                let dx = (u - 0.5) * (p_m / scale);
                let dy = (v - 0.5) * (p_m / scale);
                let ring = 0.5 + 0.5 * ((dx.hypot(dy) * 22.0 + warp * 2.5) * PI * 2.0).sin();
                let shade = (0.82 + 0.28 * ring) as f32;
                BaseEval {
                    color: scale_rgb(base_lin, shade),
                    roughness: (0.64 + 0.14 * (1.0 - ring)) as f32,
                    metalness: 0.0,
                    height: 0.3 * ring,
                    normal_strength: 0.25,
                }
            } else {
                let cu = scaled_cells(3.0, p_m, scale);
                let cv = scaled_cells(22.0, p_m, scale);
                let warp = periodic_fbm_2d(u, v, cu, scaled_cells(6.0, p_m, scale), 3, seed ^ 0x302);
                let grain = 0.5 + 0.5 * ((v * (cv as f64) * 0.55 + warp * 2.8) * PI * 2.0).sin();
                let (kd1, _, kh) = periodic_voronoi_2d(u, v, scaled_cells(3.0, p_m, scale), scaled_cells(10.0, p_m, scale), seed ^ 0x303);
                let knot = if kh > 0.78 { smoothstep(0.24, 0.04, kd1) } else { 0.0 };
                let fine = periodic_noise_2d(u, v, scaled_cells(12.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0x304);
                let shade = (0.86 + 0.20 * grain + 0.08 * (fine - 0.5) - 0.38 * knot) as f32;
                let rough = (0.62 + 0.12 * (1.0 - grain) + 0.14 * knot).clamp(0.48, 0.88) as f32;
                let h = 0.30 * grain + 0.15 * fine - 0.25 * knot;
                BaseEval {
                    color: scale_rgb(base_lin, shade),
                    roughness: rough,
                    metalness: 0.0,
                    height: h,
                    normal_strength: 0.26,
                }
            }
        }
        BaseMaterial::WeatheredWood => {
            let cu = scaled_cells(4.0, p_m, scale);
            let cv = scaled_cells(56.0, p_m, scale);
            let warp = periodic_fbm_2d(u, v, cu, scaled_cells(12.0, p_m, scale), 3, seed ^ 0x401);
            let grain = 0.5 + 0.5 * ((v * (cv as f64) * 0.62 + warp * 4.6) * PI * 2.0).sin();
            let fine_fibers = periodic_noise_2d(u, v, scaled_cells(12.0, p_m, scale), scaled_cells(220.0, p_m, scale), seed ^ 0x402);
            let crack_raw = periodic_noise_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0x403);
            let crack = smoothstep(0.84, 0.95, crack_raw);
            let bleach = periodic_fbm_2d(u, v, scaled_cells(4.0, p_m, scale), scaled_cells(10.0, p_m, scale), 2, seed ^ 0x404);
            let weathered_tint = lerp_rgb(scale_rgb(base_lin, 0.86), scale_rgb(base_lin, 1.12), (bleach * 0.65) as f32);
            let shade = (0.72 + 0.24 * grain + 0.22 * (fine_fibers - 0.5) - 0.52 * crack) as f32;
            let rough = (0.78 + 0.14 * (1.0 - grain) + 0.08 * crack).clamp(0.68, 0.96) as f32;
            let h = 0.38 * grain + 0.42 * fine_fibers - 0.95 * crack;
            BaseEval {
                color: scale_rgb(weathered_tint, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.66,
            }
        }
        BaseMaterial::Bark => {
            let cu = scaled_cells(22.0, p_m, scale);
            let cv = scaled_cells(6.0, p_m, scale);
            let warp = periodic_fbm_2d(u, v, scaled_cells(10.0, p_m, scale), scaled_cells(5.0, p_m, scale), 3, seed ^ 0x501);
            let (d1, edge, ch) = periodic_voronoi_2d(u + warp * 0.05, v, cu, cv, seed ^ 0x502);
            let furrow = smoothstep(0.0, 0.22, edge);
            let crust = periodic_fbm_2d(u, v, scaled_cells(36.0, p_m, scale), scaled_cells(24.0, p_m, scale), 3, seed ^ 0x503);
            let shade = (0.50 + 0.58 * furrow + 0.16 * (ch - 0.5) + 0.14 * (crust - 0.5)) as f32;
            let rough = (0.86 + 0.10 * (1.0 - furrow)).clamp(0.75, 0.98) as f32;
            let h = 0.85 * furrow + 0.25 * crust - 0.15 * d1;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.85,
            }
        }
        BaseMaterial::Granite => {
            // Visible isotropic real-scale crystalline granite grain (coarse 7-14 mm feldspar
            // phenocrysts, mid 4-7 mm quartz/plagioclase grains, and crisp dark biotite/hornblende
            // flecks) readable at 2 m without mipmap blurring; broad seamless 3D mineral clouds and
            // shape-based weathering are applied in world space by `apply_stone_shape_weathering`.
            let c_coarse = scaled_cells(128.0, p_m, scale);
            let c_med = scaled_cells(232.0, p_m, scale);
            let c_fine = scaled_cells(400.0, p_m, scale);
            let (_, _, ch_c) = periodic_voronoi_2d(u, v, c_coarse, c_coarse, seed ^ 0x601);
            let (_, _, ch_a) = periodic_voronoi_2d(u, v, c_med, c_med, seed ^ 0x602);
            let (_, _, ch_b) = periodic_voronoi_2d(u, v, c_fine, c_fine, seed ^ 0x603);
            let c_bump = scaled_cells(44.0, p_m, scale);
            let grain_h = periodic_fbm_2d(u, v, c_bump, c_bump, 3, seed ^ 0x604);

            // Dark biotite/hornblende flecks (~18% of surface) and pale quartz/feldspar crystals
            let mica = (smoothstep(0.76, 0.88, ch_c) * 0.48
                + smoothstep(0.78, 0.90, ch_a) * 0.56
                + smoothstep(0.83, 0.93, ch_b) * 0.34)
                .clamp(0.0, 1.0);
            let feldspar = (smoothstep(0.24, 0.07, ch_c) * 0.50
                + smoothstep(0.22, 0.06, ch_a) * 0.42
                + smoothstep(0.18, 0.05, ch_b) * 0.24)
                .clamp(0.0, 1.0);
            let quartz_var = (ch_c - 0.5) * 0.14
                + (ch_a - 0.5) * 0.12
                + (ch_b - 0.5) * 0.07
                + (grain_h - 0.5) * 0.10;
            let shade = (0.93 + quartz_var + 0.36 * feldspar - 0.54 * mica)
                .clamp(0.22, 1.42) as f32;
            // Keep granite a crisp neutral grey rather than steel/blue-grey: softly neutralize
            // mild cool-blue casts on grey granite tints (without overriding intentional pink/warm
            // granite hues), and balance pale feldspar crystals against neutral dark biotite.
            let c_max = base_lin[0].max(base_lin[1]).max(base_lin[2]);
            let c_min = base_lin[0].min(base_lin[1]).min(base_lin[2]);
            let avg_l = (base_lin[0] + base_lin[1] + base_lin[2]) * (1.0 / 3.0);
            let gran_lin = if base_lin[2] > avg_l && (c_max - c_min) < 0.045 {
                let pull = 0.68_f32;
                [
                    base_lin[0] + (avg_l - base_lin[0]) * pull,
                    base_lin[1] + (avg_l - base_lin[1]) * pull,
                    base_lin[2] + (avg_l - base_lin[2]) * pull,
                ]
            } else {
                base_lin
            };
            let warm_shift = (feldspar * 0.045 - mica * 0.015) as f32;
            let col = [
                (gran_lin[0] * shade * (1.0 + warm_shift)).clamp(0.0, 1.0),
                (gran_lin[1] * shade * (1.0 + warm_shift * 0.45)).clamp(0.0, 1.0),
                (gran_lin[2] * shade * (1.0 - warm_shift * 0.55)).clamp(0.0, 1.0),
            ];
            // Crystalline granite sits in a distinct mid-rough band (~0.68..0.78, glossy dark mica
            // dipping toward ~0.58) clearly separated from chalky lichen (~0.94) and damp soil (~0.54).
            let rough = (0.72 + 0.07 * (1.0 - grain_h) - 0.14 * mica + 0.05 * feldspar)
                .clamp(0.54, 0.84) as f32;
            let h = 0.60 * grain_h + 0.24 * feldspar - 0.16 * mica;
            BaseEval {
                color: col,
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.38,
            }
        }
        BaseMaterial::Sandstone => {
            // Isotropic fine quartz sand grain and pore bump in UV space; horizontal 3D bedding
            // strata and iron-oxide mottling are applied seamlessly in world space so strata
            // always align with real rock layers regardless of UV chart rotation.
            let c_sand = scaled_cells(340.0, p_m, scale);
            let c_fine = scaled_cells(560.0, p_m, scale);
            let grit = periodic_noise_2d(u, v, c_sand, c_sand, seed ^ 0x702);
            let (_, _, speck_h) = periodic_voronoi_2d(u, v, c_fine, c_fine, seed ^ 0x704);
            let dark_grain = smoothstep(0.86, 0.95, speck_h);
            let c_bump = scaled_cells(54.0, p_m, scale);
            let sand_h = periodic_fbm_2d(u, v, c_bump, c_bump, 3, seed ^ 0x705);

            let shade = (0.95 + 0.10 * (grit - 0.5) + 0.08 * (sand_h - 0.5) - 0.20 * dark_grain)
                .clamp(0.52, 1.25) as f32;
            let rough = (0.84 + 0.09 * (1.0 - grit) + 0.04 * dark_grain)
                .clamp(0.72, 0.96) as f32;
            let h = 0.76 * sand_h + 0.24 * grit;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.34,
            }
        }
        BaseMaterial::Limestone => {
            // Isotropic powdery carbonate grain and tiny dissolved pits in UV space; broad chalky
            // mottling, bedding, and calcite veins are applied seamlessly in 3D world space.
            let (_, pit_edge, pit_h) = periodic_voronoi_2d(
                u,
                v,
                scaled_cells(48.0, p_m, scale),
                scaled_cells(48.0, p_m, scale),
                seed ^ 0x754,
            );
            let pit = if pit_h > 0.76 {
                smoothstep(0.13, 0.0, pit_edge) * 0.48
            } else {
                0.0
            };
            let fine_dust = periodic_noise_2d(
                u,
                v,
                scaled_cells(280.0, p_m, scale),
                scaled_cells(280.0, p_m, scale),
                seed ^ 0x755,
            );
            let c_bump = scaled_cells(52.0, p_m, scale);
            let chalk_h = periodic_fbm_2d(u, v, c_bump, c_bump, 2, seed ^ 0x756);

            let shade = (0.97 + 0.07 * (fine_dust - 0.5) + 0.07 * (chalk_h - 0.5) - 0.24 * pit)
                .clamp(0.52, 1.22) as f32;
            let rough = (0.83 + 0.07 * (1.0 - chalk_h) + 0.06 * pit)
                .clamp(0.72, 0.96) as f32;
            let h = 0.68 * chalk_h + 0.16 * fine_dust - 0.42 * pit;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.32,
            }
        }
        BaseMaterial::Slate => {
            // Isotropic fine metamorphic crystal flake in UV space; parallel cleavage foliation
            // and broad blue-grey/iron weathering drift are applied seamlessly in 3D world space
            // so foliation never runs vertically across rotated UV charts.
            let fine_flake = periodic_noise_2d(
                u,
                v,
                scaled_cells(240.0, p_m, scale),
                scaled_cells(240.0, p_m, scale),
                seed ^ 0x783,
            );
            let c_bump = scaled_cells(52.0, p_m, scale);
            let flake_h = periodic_fbm_2d(u, v, c_bump, c_bump, 2, seed ^ 0x784);

            let shade = (0.95 + 0.08 * (fine_flake - 0.5) + 0.08 * (flake_h - 0.5))
                .clamp(0.58, 1.22) as f32;
            let rough = (0.66 + 0.10 * (1.0 - flake_h))
                .clamp(0.48, 0.86) as f32;
            let h = 0.76 * flake_h + 0.24 * fine_flake;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.34,
            }
        }
        BaseMaterial::Soil => {
            // Dark earthy field loam: broad organic damp/dry patches, soft lumpy earth clods,
            // fine humus grain, and tiny scattered pale grit specks (no cracked-mud grid).
            let c_macro = scaled_cells(6.0, p_m, scale);
            let damp = periodic_fbm_2d(u, v, c_macro, c_macro, 3, seed ^ 0x7b1);
            let c_clod = scaled_cells(22.0, p_m, scale);
            let clod_n = periodic_fbm_2d(u, v, c_clod, c_clod, 3, seed ^ 0x7b2);
            let c_crumb = scaled_cells(64.0, p_m, scale);
            let crumb = periodic_fbm_2d(u, v, c_crumb, c_crumb, 3, seed ^ 0x7b5);
            let grit = periodic_noise_2d(
                u,
                v,
                scaled_cells(220.0, p_m, scale),
                scaled_cells(220.0, p_m, scale),
                seed ^ 0x7b3,
            );
            let (_, _, peb_h) = periodic_voronoi_2d(
                u,
                v,
                scaled_cells(200.0, p_m, scale),
                scaled_cells(200.0, p_m, scale),
                seed ^ 0x7b4,
            );
            let speck = smoothstep(0.92, 0.98, peb_h);
            let dark_humus = smoothstep(0.08, 0.02, peb_h);

            let shade = (0.88
                + 0.28 * (damp - 0.5)
                + 0.26 * (clod_n - 0.5)
                + 0.16 * (crumb - 0.5)
                + 0.10 * (grit - 0.5)
                + 0.30 * speck
                - 0.24 * dark_humus)
                .clamp(0.28, 1.38) as f32;
            let warm = ((damp - 0.5) * 0.08 + (clod_n - 0.5) * 0.05) as f32;
            let col = [
                (base_lin[0] * shade * (1.0 + warm)).clamp(0.0, 1.0),
                (base_lin[1] * shade * (1.0 + warm * 0.45)).clamp(0.0, 1.0),
                (base_lin[2] * shade * (1.0 - warm * 0.65)).clamp(0.0, 1.0),
            ];
            let rough = (0.88 + 0.08 * (1.0 - damp) + 0.04 * (1.0 - crumb))
                .clamp(0.82, 0.98) as f32;
            let h = 0.46 * clod_n + 0.36 * crumb + 0.18 * speck - 0.12 * dark_humus;
            BaseEval {
                color: col,
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.46,
            }
        }
        BaseMaterial::Brick if !brick_mortar => {
            // Single modelled brick face (`mortar=False`): continuous kiln-fired clay texture
            // with pores and firing mottle, zero painted mortar lines.
            let mottle = periodic_fbm_2d(
                u,
                v,
                scaled_cells(10.0, p_m, scale),
                scaled_cells(10.0, p_m, scale),
                3,
                seed ^ 0x811,
            );
            let clay_tex = periodic_fbm_2d(
                u,
                v,
                scaled_cells(48.0, p_m, scale),
                scaled_cells(48.0, p_m, scale),
                3,
                seed ^ 0x804,
            );
            let grit = periodic_noise_2d(
                u,
                v,
                scaled_cells(140.0, p_m, scale),
                scaled_cells(140.0, p_m, scale),
                seed ^ 0x812,
            );
            let pores = smoothstep(
                0.78,
                0.95,
                periodic_noise_2d(
                    u,
                    v,
                    scaled_cells(96.0, p_m, scale),
                    scaled_cells(96.0, p_m, scale),
                    seed ^ 0x805,
                ),
            );
            let shade_r = (0.88 + 0.22 * (mottle - 0.5) + 0.14 * (clay_tex - 0.5) + 0.06 * (grit - 0.5) - 0.20 * pores) as f32;
            let shade_g = (0.85 + 0.20 * (mottle - 0.5) + 0.12 * (clay_tex - 0.5) + 0.05 * (grit - 0.5) - 0.20 * pores) as f32;
            let shade_b = (0.84 + 0.16 * (mottle - 0.5) + 0.10 * (clay_tex - 0.5) + 0.05 * (grit - 0.5) - 0.20 * pores) as f32;
            let col = [
                (base_lin[0] * shade_r).clamp(0.0, 1.0),
                (base_lin[1] * shade_g).clamp(0.0, 1.0),
                (base_lin[2] * shade_b).clamp(0.0, 1.0),
            ];
            let rough = (0.78 + 0.12 * (1.0 - clay_tex) + 0.08 * pores).clamp(0.68, 0.96) as f32;
            let h = 0.22 * mottle + 0.36 * clay_tex + 0.18 * grit - 0.42 * pores;
            BaseEval {
                color: col,
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.46,
            }
        }
        BaseMaterial::Brick => {
            // Running-bond bricks: nominal 4 bricks/m horizontally (0.25 m) and 12 courses/m vertically (0.0833 m)
            // Rounded to integer counts per period_m so tiled walls meet seamlessly!
            let cols = scaled_cells(8.0, p_m, scale).max(2); // 8 bricks per 2 m
            let rows = scaled_cells(24.0, p_m, scale).max(2); // 24 courses per 2 m
            let gy = v * (rows as f64);
            let row_i = gy.floor() as i32;
            let row_f = gy - (row_i as f64);
            let stagger = if row_i.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
            let gx = u * (cols as f64) + stagger;
            let col_i = gx.floor() as i32;
            let col_f = gx - (col_i as f64);

            // Slight mortar wobble for handmade masonry character
            let wobble = (periodic_fbm_2d(u, v, cols * 4, rows * 2, 2, seed ^ 0x801) - 0.5) * 0.035;
            let mortar_v = 0.11; // ~9 mm horizontal bed joint
            let mortar_u = 0.045; // ~11 mm vertical head joint
            let du = (col_f + wobble).min(1.0 - (col_f + wobble));
            let dv = (row_f + wobble).min(1.0 - (row_f + wobble));
            let in_brick_u = smoothstep(mortar_u * 0.65, mortar_u * 1.45, du);
            let in_brick_v = smoothstep(mortar_v * 0.65, mortar_v * 1.45, dv);
            let brick_mask = in_brick_u * in_brick_v;

            let wc = wrap_i32(col_i, cols as i32);
            let wr = wrap_i32(row_i, rows as i32);
            let brick_var = hash2_u01(wc, wr, seed ^ 0x802);
            let brick_hue = hash2_u01(wc, wr, seed ^ 0x803);
            let clay_tex = periodic_fbm_2d(u, v, scaled_cells(48.0, p_m, scale), scaled_cells(48.0, p_m, scale), 3, seed ^ 0x804);
            let pores = smoothstep(0.80, 0.96, periodic_noise_2d(u, v, scaled_cells(96.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0x805));

            // Vary brick tone slightly warm/dark/kiln-fired
            let brick_col = [
                (base_lin[0] * (0.76 + 0.42 * brick_var + 0.12 * (clay_tex - 0.5) - 0.18 * pores) as f32).clamp(0.0, 1.0),
                (base_lin[1] * (0.72 + 0.36 * brick_var + 0.16 * (brick_hue - 0.5) + 0.10 * (clay_tex - 0.5) - 0.18 * pores) as f32).clamp(0.0, 1.0),
                (base_lin[2] * (0.72 + 0.30 * brick_var + 0.10 * (clay_tex - 0.5) - 0.18 * pores) as f32).clamp(0.0, 1.0),
            ];
            let mortar_grain = periodic_fbm_2d(u, v, scaled_cells(80.0, p_m, scale), scaled_cells(80.0, p_m, scale), 2, seed ^ 0x806);
            let mortar_col = scale_rgb(hex_lin(196, 188, 173), (0.86 + 0.24 * mortar_grain) as f32);

            let col = lerp_rgb(mortar_col, brick_col, brick_mask as f32);
            let rough_brick = (0.76 + 0.14 * (1.0 - clay_tex) + 0.08 * pores).clamp(0.66, 0.94);
            let rough_mortar = 0.92 + 0.05 * (1.0 - mortar_grain);
            let rough = lerp(rough_mortar, rough_brick, brick_mask) as f32;
            let h = 0.85 * brick_mask + 0.18 * clay_tex * brick_mask - 0.22 * pores * brick_mask + 0.10 * mortar_grain * (1.0 - brick_mask);
            BaseEval {
                color: col,
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.82,
            }
        }
        BaseMaterial::Plaster => {
            let trowel = periodic_fbm_2d(u, v, scaled_cells(6.0, p_m, scale), scaled_cells(6.0, p_m, scale), 3, seed ^ 0x901);
            let speckle = periodic_fbm_2d(u, v, scaled_cells(64.0, p_m, scale), scaled_cells(64.0, p_m, scale), 2, seed ^ 0x902);
            let shade = (0.93 + 0.10 * (trowel - 0.5) + 0.06 * (speckle - 0.5)) as f32;
            let rough = (0.80 + 0.10 * (1.0 - trowel) + 0.04 * speckle).clamp(0.70, 0.94) as f32;
            let h = 0.35 * trowel + 0.18 * speckle;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.24,
            }
        }
        BaseMaterial::Terracotta => {
            let mottle = periodic_fbm_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(8.0, p_m, scale), 3, seed ^ 0xa01);
            let pores = periodic_fbm_2d(u, v, scaled_cells(72.0, p_m, scale), scaled_cells(72.0, p_m, scale), 3, seed ^ 0xa02);
            let pit = smoothstep(0.84, 0.97, periodic_noise_2d(u, v, scaled_cells(112.0, p_m, scale), scaled_cells(112.0, p_m, scale), seed ^ 0xa03));
            let shade = (0.88 + 0.18 * (mottle - 0.5) + 0.08 * (pores - 0.5) - 0.18 * pit) as f32;
            let rough = (0.74 + 0.14 * (1.0 - pores) + 0.10 * pit).clamp(0.62, 0.92) as f32;
            let h = 0.25 * mottle + 0.25 * pores - 0.40 * pit;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.36,
            }
        }
        BaseMaterial::GlazedCeramic => {
            let ripple = periodic_fbm_2d(u, v, scaled_cells(10.0, p_m, scale), scaled_cells(10.0, p_m, scale), 3, seed ^ 0xb01);
            let (_, edge, _) = periodic_voronoi_2d(u, v, scaled_cells(18.0, p_m, scale), scaled_cells(18.0, p_m, scale), seed ^ 0xb02);
            let crackle = smoothstep(0.035, 0.0, edge);
            let shade = (0.96 + 0.06 * (ripple - 0.5) - 0.16 * crackle) as f32;
            let rough = (0.14 + 0.07 * ripple + 0.18 * crackle).clamp(0.08, 0.45) as f32;
            let h = 0.18 * ripple - 0.22 * crackle;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.14,
            }
        }
        BaseMaterial::CastIron => {
            // Fine sand-cast iron: subtle mottled mill scale + tight 2-4 mm granular sand texture
            let scale_n = periodic_fbm_2d(u, v, scaled_cells(24.0, p_m, scale), scaled_cells(24.0, p_m, scale), 3, seed ^ 0xc01);
            let sand_grain = periodic_fbm_2d(u, v, scaled_cells(220.0, p_m, scale), scaled_cells(220.0, p_m, scale), 2, seed ^ 0xc02);
            let micro_pit = smoothstep(0.78, 0.96, periodic_noise_2d(u, v, scaled_cells(320.0, p_m, scale), scaled_cells(320.0, p_m, scale), seed ^ 0xc03));
            let shade = (0.86 + 0.18 * (scale_n - 0.5) + 0.10 * (sand_grain - 0.5) - 0.14 * micro_pit) as f32;
            let rough = (0.58 + 0.14 * (1.0 - scale_n) + 0.10 * micro_pit).clamp(0.42, 0.84) as f32;
            let h = 0.24 * scale_n + 0.34 * sand_grain - 0.18 * micro_pit;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.88,
                height: h,
                normal_strength: 0.28,
            }
        }
        BaseMaterial::Steel => {
            let brush = periodic_fbm_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(128.0, p_m, scale), 3, seed ^ 0xd01);
            let micro = periodic_noise_2d(u, v, scaled_cells(48.0, p_m, scale), scaled_cells(48.0, p_m, scale), seed ^ 0xd02);
            let scratch = smoothstep(0.88, 0.97, periodic_noise_2d(u, v, scaled_cells(6.0, p_m, scale), scaled_cells(96.0, p_m, scale), seed ^ 0xd03));
            let shade = (0.94 + 0.10 * (brush - 0.5) + 0.06 * (micro - 0.5) + 0.08 * scratch) as f32;
            let rough = (0.20 + 0.11 * (1.0 - brush) + 0.05 * (micro - 0.5) - 0.05 * scratch).clamp(0.12, 0.42) as f32;
            let h = 0.22 * brush + 0.10 * micro - 0.25 * scratch;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.97,
                height: h,
                normal_strength: 0.20,
            }
        }
        BaseMaterial::Brass => {
            let tarnish = periodic_fbm_2d(u, v, scaled_cells(10.0, p_m, scale), scaled_cells(10.0, p_m, scale), 3, seed ^ 0xe01);
            let brush = periodic_noise_2d(u, v, scaled_cells(12.0, p_m, scale), scaled_cells(112.0, p_m, scale), seed ^ 0xe02);
            let shade = (0.88 + 0.18 * (tarnish - 0.5) + 0.06 * (brush - 0.5)) as f32;
            let rough = (0.19 + 0.13 * (1.0 - tarnish) + 0.05 * (1.0 - brush)).clamp(0.11, 0.38) as f32;
            let h = 0.14 * brush + 0.10 * tarnish;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.96,
                height: h,
                normal_strength: 0.14,
            }
        }
        BaseMaterial::Copper => {
            let patina_var = periodic_fbm_2d(u, v, scaled_cells(10.0, p_m, scale), scaled_cells(10.0, p_m, scale), 3, seed ^ 0xf01);
            let hammered = periodic_fbm_2d(u, v, scaled_cells(28.0, p_m, scale), scaled_cells(28.0, p_m, scale), 2, seed ^ 0xf02);
            let shade = (0.88 + 0.18 * (patina_var - 0.5) + 0.06 * (hammered - 0.5)) as f32;
            let rough = (0.20 + 0.13 * (1.0 - patina_var) + 0.05 * (1.0 - hammered)).clamp(0.12, 0.40) as f32;
            let h = 0.16 * hammered + 0.08 * patina_var;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.96,
                height: h,
                normal_strength: 0.16,
            }
        }
        BaseMaterial::Leather => {
            let (d1, edge, ch) = periodic_voronoi_2d(u, v, scaled_cells(84.0, p_m, scale), scaled_cells(84.0, p_m, scale), seed ^ 0x1001);
            let pebble = smoothstep(0.0, 0.24, edge);
            let crease_raw = periodic_fbm_2d(u, v, scaled_cells(14.0, p_m, scale), scaled_cells(14.0, p_m, scale), 3, seed ^ 0x1002);
            let crease = smoothstep(0.18, 0.0, (crease_raw - 0.5).abs());
            let shade = (0.82 + 0.22 * pebble + 0.10 * (ch - 0.5) - 0.16 * crease) as f32;
            let rough = (0.44 + 0.18 * (1.0 - pebble) + 0.12 * crease).clamp(0.32, 0.74) as f32;
            let h = 0.52 * pebble - 0.18 * d1 - 0.35 * crease;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.42,
            }
        }
        BaseMaterial::Skin => {
            // Subsurface-like living skin: broad capillary warmth + fine pore roughness variation
            let mottle = periodic_fbm_2d(u, v, scaled_cells(14.0, p_m, scale), scaled_cells(14.0, p_m, scale), 3, seed ^ 0x1b01);
            let pores = periodic_fbm_2d(u, v, scaled_cells(110.0, p_m, scale), scaled_cells(110.0, p_m, scale), 2, seed ^ 0x1b02);
            let sheen_var = periodic_fbm_2d(u, v, scaled_cells(28.0, p_m, scale), scaled_cells(28.0, p_m, scale), 2, seed ^ 0x1b03);
            let shade = (0.95 + 0.10 * (mottle - 0.5) + 0.03 * (pores - 0.5)) as f32;
            // Warm subsurface-like blood undertone in softer mottled regions (slight red lift, gentle blue drop)
            let warm = (0.55 - mottle).max(0.0) as f32;
            let col = [
                (base_lin[0] * (shade + 0.08 * warm)).clamp(0.0, 1.0),
                (base_lin[1] * (shade - 0.02 * warm)).clamp(0.0, 1.0),
                (base_lin[2] * (shade - 0.05 * warm)).clamp(0.0, 1.0),
            ];
            let rough = (0.54 + 0.11 * (sheen_var - 0.5) + 0.05 * (1.0 - pores)).clamp(0.42, 0.68) as f32;
            let h = 0.08 * pores + 0.04 * mottle;
            BaseEval {
                color: col,
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.10,
            }
        }
        BaseMaterial::Linen => {
            let threads = scaled_cells(96.0, p_m, scale).max(8);
            let gu = u * (threads as f64);
            let gv = v * (threads as f64);
            let iu = gu.floor() as i32;
            let iv = gv.floor() as i32;
            let fu = gu - (iu as f64);
            let fv = gv - (iv as f64);
            let warp_over = ((iu + iv) & 1) == 0;
            let warp_h = (fu * PI).sin().powi(2) * (0.4 + 0.6 * (fv * PI).sin());
            let weft_h = (fv * PI).sin().powi(2) * (0.4 + 0.6 * (fu * PI).sin());
            let weave = if warp_over { warp_h.max(weft_h * 0.65) } else { weft_h.max(warp_h * 0.65) };
            let slub = periodic_fbm_2d(u, v, scaled_cells(12.0, p_m, scale), scaled_cells(12.0, p_m, scale), 2, seed ^ 0x1101);
            let shade = (0.84 + 0.24 * weave + 0.10 * (slub - 0.5)) as f32;
            let rough = (0.86 + 0.10 * (1.0 - weave)).clamp(0.76, 0.98) as f32;
            let h = 0.65 * weave + 0.12 * slub;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.45,
            }
        }
        BaseMaterial::Glass => {
            // Very smooth optical glass with extremely gentle blown-glass undulation
            let wave = periodic_fbm_2d(u, v, scaled_cells(4.0, p_m, scale), scaled_cells(4.0, p_m, scale), 2, seed ^ 0x1201);
            let shade = (0.98 + 0.04 * (wave - 0.5)) as f32;
            let rough = (0.045 + 0.020 * wave).clamp(0.04, 0.10) as f32;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: 0.04 * wave,
                normal_strength: 0.025,
            }
        }
        BaseMaterial::FrostedGlass => {
            // Etched sandblasted glass: fine matte micro-grain and high diffuse roughness
            let etch = periodic_fbm_2d(u, v, scaled_cells(140.0, p_m, scale), scaled_cells(140.0, p_m, scale), 3, seed ^ 0x1301);
            let mottle = periodic_fbm_2d(u, v, scaled_cells(12.0, p_m, scale), scaled_cells(12.0, p_m, scale), 2, seed ^ 0x1302);
            let shade = (0.94 + 0.08 * (mottle - 0.5) + 0.05 * (etch - 0.5)) as f32;
            let rough = (0.42 + 0.12 * (1.0 - etch) + 0.05 * mottle).clamp(0.32, 0.62) as f32;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: 0.24 * etch + 0.06 * mottle,
                normal_strength: 0.16,
            }
        }
        BaseMaterial::Liquid => {
            // Smooth optical liquid with very gentle meniscus/surface ripple
            let ripple = periodic_fbm_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(8.0, p_m, scale), 2, seed ^ 0x1401);
            let shade = (0.97 + 0.06 * (ripple - 0.5)) as f32;
            let rough = (0.05 + 0.03 * ripple).clamp(0.04, 0.14) as f32;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: 0.06 * ripple,
                normal_strength: 0.04,
            }
        }
        BaseMaterial::Cloth => {
            let threads = scaled_cells(104.0, p_m, scale).max(8);
            let gu = u * (threads as f64);
            let gv = v * (threads as f64);
            let iu = gu.floor() as i32;
            let iv = gv.floor() as i32;
            let fu = gu - (iu as f64);
            let fv = gv - (iv as f64);
            let warp_over = ((iu + iv) & 1) == 0;
            let warp_h = (fu * PI).sin().powi(2) * (0.45 + 0.55 * (fv * PI).sin());
            let weft_h = (fv * PI).sin().powi(2) * (0.45 + 0.55 * (fu * PI).sin());
            let weave = if warp_over {
                warp_h.max(weft_h * 0.62)
            } else {
                weft_h.max(warp_h * 0.62)
            };
            let grain = periodic_fbm_2d(u, v, scaled_cells(16.0, p_m, scale), scaled_cells(16.0, p_m, scale), 2, seed ^ 0x1501);
            let shade = (0.86 + 0.20 * weave + 0.08 * (grain - 0.5)) as f32;
            let rough = (0.84 + 0.10 * (1.0 - weave)).clamp(0.75, 0.96) as f32;
            let h = 0.58 * weave + 0.10 * grain;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.42,
            }
        }
        BaseMaterial::Silk => {
            // Fine lustrous diagonal twill with subtle satin sheen and low roughness.
            let threads = scaled_cells(192.0, p_m, scale).max(16);
            let gu = u * (threads as f64);
            let gv = v * (threads as f64);
            let diag = ((gu + gv * 0.5) * PI).sin().powi(2);
            let cross = ((gu * 0.5 - gv) * PI).sin().powi(2);
            let weave = 0.65 * diag + 0.35 * cross;
            let sheen = periodic_fbm_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(12.0, p_m, scale), 2, seed ^ 0x1601);
            let shade = (0.92 + 0.12 * weave + 0.08 * (sheen - 0.5)) as f32;
            let rough = (0.38 + 0.12 * (1.0 - weave) + 0.04 * sheen).clamp(0.32, 0.56) as f32;
            let h = 0.28 * weave + 0.08 * sheen;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.22,
            }
        }
        BaseMaterial::Wool => {
            // Thick felted matte twill with warm fuzzy fibre micro-relief.
            let threads = scaled_cells(68.0, p_m, scale).max(8);
            let gu = u * (threads as f64);
            let gv = v * (threads as f64);
            let iu = gu.floor() as i32;
            let iv = gv.floor() as i32;
            let fu = gu - (iu as f64);
            let fv = gv - (iv as f64);
            let twill = (((iu + iv) % 3 + 3) % 3) == 0;
            let warp_h = (fu * PI).sin().powi(2);
            let weft_h = (fv * PI).sin().powi(2);
            let weave = if twill {
                0.70 * warp_h + 0.30 * weft_h
            } else {
                0.35 * warp_h + 0.65 * weft_h
            };
            let fuzz = periodic_fbm_2d(u, v, scaled_cells(42.0, p_m, scale), scaled_cells(42.0, p_m, scale), 3, seed ^ 0x1701);
            let mott = periodic_fbm_2d(u, v, scaled_cells(10.0, p_m, scale), scaled_cells(10.0, p_m, scale), 2, seed ^ 0x1702);
            let shade = (0.82 + 0.18 * weave + 0.14 * (fuzz - 0.5) + 0.10 * (mott - 0.5)) as f32;
            let rough = (0.91 + 0.07 * (1.0 - weave * 0.5)).clamp(0.86, 0.99) as f32;
            let h = 0.45 * weave + 0.40 * fuzz;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.52,
            }
        }
        BaseMaterial::Canvas => {
            // Heavy tight duck/basket weave with strong crisp warp/weft ribs.
            let threads = scaled_cells(84.0, p_m, scale).max(8);
            let gu = u * (threads as f64);
            let gv = v * (threads as f64);
            let iu = gu.floor() as i32;
            let iv = gv.floor() as i32;
            let fu = gu - (iu as f64);
            let fv = gv - (iv as f64);
            let block = (((iu >> 1) + (iv >> 1)) & 1) == 0;
            let warp_h = (fu * PI).sin().powi(2) * (0.5 + 0.5 * (fv * PI).sin());
            let weft_h = (fv * PI).sin().powi(2) * (0.5 + 0.5 * (fu * PI).sin());
            let weave = if block {
                warp_h.max(weft_h * 0.55)
            } else {
                weft_h.max(warp_h * 0.55)
            };
            let slub = periodic_fbm_2d(u, v, scaled_cells(14.0, p_m, scale), scaled_cells(14.0, p_m, scale), 2, seed ^ 0x1801);
            let shade = (0.82 + 0.24 * weave + 0.10 * (slub - 0.5)) as f32;
            let rough = (0.84 + 0.10 * (1.0 - weave)).clamp(0.76, 0.96) as f32;
            let h = 0.72 * weave + 0.14 * slub;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.50,
            }
        }
        BaseMaterial::Burlap => {
            // Coarse open-weave jute sacking: thick spaced yarns with dark pores and rough slubs.
            let threads = scaled_cells(44.0, p_m, scale).max(6);
            let slub_u = periodic_fbm_2d(u, v, scaled_cells(8.0, p_m, scale), scaled_cells(36.0, p_m, scale), 2, seed ^ 0x1901);
            let slub_v = periodic_fbm_2d(u, v, scaled_cells(36.0, p_m, scale), scaled_cells(8.0, p_m, scale), 2, seed ^ 0x1902);
            let gu = u * (threads as f64) + 0.12 * (slub_u - 0.5);
            let gv = v * (threads as f64) + 0.12 * (slub_v - 0.5);
            let iu = gu.floor() as i32;
            let iv = gv.floor() as i32;
            let fu = gu - (iu as f64);
            let fv = gv - (iv as f64);
            // Open pore between yarns: yarns occupy central ~72% of each cell.
            let warp_band = smoothstep(0.14, 0.42, (fu * PI).sin());
            let weft_band = smoothstep(0.14, 0.42, (fv * PI).sin());
            let warp_over = ((iu + iv) & 1) == 0;
            let warp_h = warp_band * (0.45 + 0.55 * (fv * PI).sin());
            let weft_h = weft_band * (0.45 + 0.55 * (fu * PI).sin());
            let weave = if warp_over {
                warp_h.max(weft_h * 0.58)
            } else {
                weft_h.max(warp_h * 0.58)
            };
            let yarn_var = 0.5 * (slub_u + slub_v);
            let shade = (0.58 + 0.48 * weave + 0.18 * (yarn_var - 0.5)) as f32;
            let rough = (0.90 + 0.09 * (1.0 - weave)).clamp(0.84, 0.99) as f32;
            let h = 0.88 * weave + 0.18 * yarn_var;
            BaseEval {
                color: scale_rgb(base_lin, shade),
                roughness: rough,
                metalness: 0.0,
                height: h,
                normal_strength: 0.72,
            }
        }
    }
}

/// Evaluate a base material alone at world-metre UV `(u_m, v_m)` with exact tile period `period_m`.
/// Returns consistent linear base colour, roughness, metalness, and tangent-space micro-normal.
pub fn sample_base_material(
    base: BaseMaterial,
    tint: Option<&Color>,
    u_m: f64,
    v_m: f64,
    is_end_face: bool,
    period_m: f64,
    scale: f64,
    seed: i64,
) -> PbrSample {
    sample_base_material_ex(base, tint, u_m, v_m, is_end_face, period_m, scale, seed, true)
}

#[allow(clippy::too_many_arguments)]
pub fn sample_base_material_ex(
    base: BaseMaterial,
    tint: Option<&Color>,
    u_m: f64,
    v_m: f64,
    is_end_face: bool,
    period_m: f64,
    scale: f64,
    seed: i64,
    brick_mortar: bool,
) -> PbrSample {
    let base_lin = match tint {
        Some(c) => c.to_linear_rgb(),
        None => base.default_color().to_linear_rgb(),
    };
    let s = seed as u64;
    let center = eval_base_raw(base, base_lin, u_m, v_m, is_end_face, period_m, scale, s, brick_mortar);

    // Fast 3-tap forward finite-difference height gradient for tangent-space micro-normal
    let eps = (period_m / 512.0).clamp(0.001, 0.005);
    let hu_p = eval_base_raw(base, base_lin, u_m + eps, v_m, is_end_face, period_m, scale, s, brick_mortar).height;
    let hv_p = eval_base_raw(base, base_lin, u_m, v_m + eps, is_end_face, period_m, scale, s, brick_mortar).height;

    let k = center.normal_strength * 0.011 / eps;
    let nx = -(hu_p - center.height) * k;
    let ny = -(hv_p - center.height) * k;
    let nz = 1.0_f64;
    let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

    PbrSample {
        base_color: center.color,
        roughness: center.roughness.clamp(0.04, 1.0),
        metalness: center.metalness.clamp(0.0, 1.0),
        micro_normal: [(nx * inv) as f32, (ny * inv) as f32, (nz * inv) as f32],
    }
}

/// Slice 29b (printing): the relief a procedural base's normal map stands for, in metres, at
/// world-metre UV `(u_m, v_m)` with tile period `period_m`: its height times its normal strength
/// times 0.011 m, the scale `sample_base_material_ex` turns into a tangent-space normal. Picture
/// and parametric bases give 0 (their relief is not modelled for printing).
pub fn base_relief_m(mat: &MaterialSpec, u_m: f64, v_m: f64, period_m: f64) -> f64 {
    if mat.image_base.is_some() || mat.principled.is_some() {
        return 0.0;
    }
    let base_lin = match &mat.tint {
        Some(c) => c.to_linear_rgb(),
        None => mat.base.default_color().to_linear_rgb(),
    };
    let e = eval_base_raw(mat.base, base_lin, u_m, v_m, false, period_m, mat.scale, mat.seed as u64, mat.mortar);
    e.height * e.normal_strength * 0.011
}

/// Evaluate the full layered material (base -> coating + wear -> grime) at a texel.
#[allow(clippy::too_many_arguments)]
pub fn compose_material_texel(
    mat: &MaterialSpec,
    u_m: f64,
    v_m: f64,
    world_pos: [f64; 3],
    is_end_face: bool,
    period_m: f64,
    tile_x: Option<f64>,
    masks: TexelMasks,
) -> PbrSample {
    compose_material_texel_ex(
        mat,
        u_m,
        v_m,
        world_pos,
        is_end_face,
        period_m,
        tile_x,
        masks,
        false,
    )
    .0
}

/// Evaluate the full layered material at a texel, also returning derived image micro-AO (`1.0` for procedural bases).
#[allow(clippy::too_many_arguments)]
pub fn compose_material_texel_ex(
    mat: &MaterialSpec,
    u_m: f64,
    v_m: f64,
    world_pos: [f64; 3],
    is_end_face: bool,
    period_m: f64,
    tile_x: Option<f64>,
    masks: TexelMasks,
    break_repeats: bool,
) -> (PbrSample, f32) {
    compose_material_texel_with_maps(
        mat,
        u_m,
        v_m,
        world_pos,
        is_end_face,
        period_m,
        tile_x,
        masks,
        break_repeats,
        None,
    )
}

/// Evaluate the full layered material using optional pre-resolved `PreparedImageMaps`
/// (zero-lock hot path for the parallel atlas baker).
#[allow(clippy::too_many_arguments)]
pub fn compose_material_texel_with_maps(
    mat: &MaterialSpec,
    u_m: f64,
    v_m: f64,
    world_pos: [f64; 3],
    is_end_face: bool,
    period_m: f64,
    tile_x: Option<f64>,
    masks: TexelMasks,
    break_repeats: bool,
    prepped_image: Option<&crate::image::PreparedImageMaps>,
) -> (PbrSample, f32) {
    let seed_u64 = mat.seed as u64;

    // Plain untextured color= fallback in realistic mode: clean matte finish with very subtle surface grain.
    if mat.is_plain_color_fallback {
        let base_lin = mat.effective_base_linear();
        let subtle = world_fbm_3d(world_pos, 12.0, 2, tile_x, seed_u64 ^ 0x7711);
        let shade = (0.97 + 0.06 * (subtle - 0.5)) as f32;
        let mut color = scale_rgb(base_lin, shade);
        let mut roughness = (0.76 + 0.06 * (1.0 - subtle)).clamp(0.65, 0.90) as f32;
        if mat.grime > 0.0 {
            apply_grime(
                &mut color,
                &mut roughness,
                &mut 0.0_f32,
                mat.grime as f32,
                world_pos,
                tile_x,
                masks,
                seed_u64,
            );
        }
        return (
            PbrSample {
                base_color: color,
                roughness,
                metalness: 0.0,
                micro_normal: [0.0, 0.0, 1.0],
            },
            1.0,
        );
    }

    let auto_blacking = mat.auto_blacking_color();
    let effective_tint = if auto_blacking.is_some() {
        None
    } else {
        mat.tint.as_ref()
    };

    let (base_sample, micro_ao) = if let Some(ref img_spec) = mat.image_base {
        if let Some(maps) = prepped_image {
            img_spec.sample_pbr_from_maps(
                maps,
                u_m,
                v_m,
                mat.scale,
                mat.seed,
                effective_tint,
                break_repeats,
                tile_x,
            )
        } else {
            img_spec.sample_pbr(
                u_m,
                v_m,
                mat.scale,
                mat.seed,
                effective_tint,
                break_repeats,
                tile_x,
            )
        }
    } else if let Some(ref p) = mat.principled {
        (
            crate::principled::sample_base(p, effective_tint, u_m, v_m, period_m, mat.scale, mat.seed),
            1.0_f32,
        )
    } else {
        (
            sample_base_material_ex(
                mat.base,
                effective_tint,
                u_m,
                v_m,
                is_end_face,
                period_m,
                mat.scale,
                mat.seed,
                mat.mortar,
            ),
            1.0_f32,
        )
    };

    let mut color = base_sample.base_color;
    let mut roughness = base_sample.roughness;
    let mut metalness = base_sample.metalness;
    let mut micro_n = base_sample.micro_normal;

    let wear = mat.wear.clamp(0.0, 1.0) as f32;
    let needs_wear_noise = wear > 0.0
        || mat.coating.is_some()
        || auto_blacking.is_some()
        || (mat.base == BaseMaterial::Brick && !mat.mortar && masks.edge_wear > 0.01);
    let (wear_noise, fine_noise) = if needs_wear_noise {
        (
            world_fbm_3d(world_pos, 9.0 / mat.scale.max(0.2), 3, tile_x, seed_u64 ^ 0x2201) as f32,
            world_fbm_3d(world_pos, 32.0 / mat.scale.max(0.2), 2, tile_x, seed_u64 ^ 0x2202) as f32,
        )
    } else {
        (0.5_f32, 0.5_f32)
    };

    // 0. Individual brick (`brick` with `mortar=False`): slightly darkened kiln-fired/handled edges.
    if mat.base == BaseMaterial::Brick && !mat.mortar && masks.edge_wear > 0.01 {
        let rim = (masks.edge_wear * (0.72 + 0.45 * wear_noise)).clamp(0.0, 1.0);
        color = scale_rgb(color, 1.0 - 0.22 * rim);
        roughness = (roughness + 0.05 * rim).clamp(0.65, 0.98);
    }

    // 0b. Natural stone (`granite`, `sandstone`, `limestone`, `slate`) large-scale 3D mottling
    //     and weathering by shape: lighter on exposed tops and edges, darker in hollows, plus
    //     seamless 3D bedding / mineral clouds across UV charts.
    if mat.image_base.is_none() && mat.base.is_natural_stone() {
        apply_stone_shape_weathering(
            mat.base,
            &mut color,
            &mut roughness,
            world_pos,
            mat.scale,
            tile_x,
            masks,
            seed_u64,
        );
    }

    // 1. Bare material wear (when no film coating covers it):
    //    - Bare metals polish on touched/worn convex edges (brass/copper/steel/iron gleam on rims!).
    //    - Bare wood/leather/stone subtly lighten and smooth along worn edges.
    if auto_blacking.is_none()
        && (mat.coating.is_none() || mat.coating.is_some_and(CoatingKind::is_crevice_deposit))
    {
        if wear > 0.0 {
            let edge_w = (masks.edge_wear * (0.45 + 0.90 * wear_noise) * wear).clamp(0.0, 1.0);
            if mat.is_metallic_effective() {
                // Polished metal on worn/touched edges: lower roughness, slightly brighter specular F0
                let target_r = match (&mat.principled, mat.base) {
                    (Some(p), _) => crate::principled::worn_metal_roughness(p),
                    (None, BaseMaterial::Brass | BaseMaterial::Copper) => 0.14_f32,
                    (None, BaseMaterial::Steel) => 0.15_f32,
                    (None, BaseMaterial::CastIron) => 0.34_f32,
                    _ => 0.22_f32,
                };
                roughness = roughness + (target_r - roughness) * (edge_w * 0.85);
                color = scale_rgb(color, 1.0 + 0.18 * edge_w);
                metalness = (metalness + 0.08 * edge_w).clamp(0.0, 1.0);
                // Polish slightly smooths micro-normal on rubbed high points
                micro_n = normalize3([
                    micro_n[0] * (1.0 - 0.45 * edge_w),
                    micro_n[1] * (1.0 - 0.45 * edge_w),
                    micro_n[2],
                ]);
            } else if mat.base == BaseMaterial::Brick && !mat.mortar {
                // Modelled bricks keep darkened edges rather than bleaching pale
                color = scale_rgb(color, 1.0 - 0.08 * edge_w);
            } else if mat.base.is_natural_stone() {
                // Natural stone edge wear: crisp matte rock scuff without chalky bleaching or glossy shine
                color = lerp_rgb(color, scale_rgb(color, 1.09), edge_w * 0.45);
                roughness = (roughness - 0.03 * edge_w).clamp(0.68, 0.98);
            } else {
                // Bare wood, leather wear: slightly paler & slightly smoother on convex rims
                color = lerp_rgb(color, scale_rgb(color, 1.24), edge_w * 0.55);
                roughness = (roughness - 0.12 * edge_w).clamp(0.18, 0.98);
            }
        }
    }

    // 1b. Auto-promoted dark metal blacking (when tint was darker than METAL_TINT_MIN_LUMA and no
    //     explicit film coating was set, apply the dark tint as a blacking film first so any
    //     crevice deposit like rust or soot still layers cleanly on top).
    if let Some(ref blk_col) = auto_blacking {
        if mat.coating != Some(CoatingKind::Blacking) {
            apply_blacking_film(
                &mut color,
                &mut roughness,
                &mut metalness,
                &mut micro_n,
                blk_col.to_linear_rgb(),
                wear,
                wear_noise,
                fine_noise,
                masks,
                mat.base,
            );
        }
    }

    // 2. Coating layer
    if let Some(coating) = mat.coating {
        match coating {
            CoatingKind::Blacking => {
                let blk_lin = if let Some(ref ct) = mat.coating_tint {
                    ct.to_linear_rgb()
                } else if let Some(ref ab) = auto_blacking {
                    ab.to_linear_rgb()
                } else {
                    Color::parse(coating.default_tint_hex().unwrap_or("#2e3033"))
                        .expect("valid default blacking hex")
                        .to_linear_rgb()
                };
                apply_blacking_film(
                    &mut color,
                    &mut roughness,
                    &mut metalness,
                    &mut micro_n,
                    blk_lin,
                    wear,
                    wear_noise,
                    fine_noise,
                    masks,
                    mat.base,
                );
            }
            CoatingKind::Paint | CoatingKind::Enamel => {
                let is_enamel = coating == CoatingKind::Enamel;
                let coat_lin = match &mat.coating_tint {
                    Some(c) => c.to_linear_rgb(),
                    None => Color::parse(coating.default_tint_hex().unwrap_or("#a63a2e"))
                        .expect("valid default coating hex")
                        .to_linear_rgb(),
                };
                // Subtle orange-peel / coat brush variation
                let peel = (fine_noise - 0.5) * if is_enamel { 0.03 } else { 0.08 };
                let coat_col = scale_rgb(coat_lin, 1.0 + peel);
                let coat_rough = if is_enamel {
                    (0.16 + 0.06 * fine_noise).clamp(0.10, 0.28)
                } else {
                    (0.42 + 0.12 * wear_noise + 0.06 * fine_noise).clamp(0.32, 0.64)
                };

                // Wear-through mask: 0 = intact coating, 1 = fully worn through to base.
                // Convex edges chip and scuff organically first; as `wear` approaches 1.0, flats also abrade away.
                let worn_through = if wear <= 1e-4 {
                    0.0_f32
                } else {
                    let chip_hi = world_fbm_3d(world_pos, 52.0 / mat.scale.max(0.2), 2, tile_x, seed_u64 ^ 0x2203) as f32;
                    let patch = (0.20 + 0.95 * wear_noise) * (0.45 + 0.85 * fine_noise) + 0.35 * chip_hi;
                    let edge_boost = masks.edge_wear * patch;
                    let flat_abrade = (wear - 0.48).max(0.0) * 1.55 * (0.30 + 0.95 * wear_noise);
                    let score = edge_boost * (0.45 + 1.20 * wear) + flat_abrade - masks.cavity * 0.30;
                    let threshold = 0.96 - wear * 0.80;
                    let feather = if is_enamel { 0.05 } else { 0.09 };
                    smoothstep((threshold - feather) as f64, (threshold + feather) as f64, score as f64) as f32
                };

                let coat_alpha = (1.0 - worn_through).clamp(0.0, 1.0);
                // Slightly damped base normal under intact paint/enamel
                let under_scale = if is_enamel { 0.12 } else { 0.28 };
                let coat_n = normalize3([
                    micro_n[0] * under_scale + (fine_noise - 0.5) * 0.08,
                    micro_n[1] * under_scale + (wear_noise - 0.5) * 0.08,
                    1.0,
                ]);
                color = lerp_rgb(color, coat_col, coat_alpha);
                roughness = roughness + (coat_rough - roughness) * coat_alpha;
                metalness *= 1.0 - coat_alpha;
                micro_n = normalize3([
                    micro_n[0] * (1.0 - coat_alpha) + coat_n[0] * coat_alpha,
                    micro_n[1] * (1.0 - coat_alpha) + coat_n[1] * coat_alpha,
                    micro_n[2] * (1.0 - coat_alpha) + coat_n[2] * coat_alpha,
                ]);
            }
            CoatingKind::Varnish => {
                // Hand-rubbed satin-gloss varnish enriching the base colour without turning flat
                // horizontal faces into a mirror that washes out into white overhead glare.
                let rich_col = [
                    (color[0].powf(1.12) * 0.90).clamp(0.0, 1.0),
                    (color[1].powf(1.12) * 0.88).clamp(0.0, 1.0),
                    (color[2].powf(1.12) * 0.85).clamp(0.0, 1.0),
                ];
                let base_varn_r = (0.36 + 0.14 * wear + 0.08 * fine_noise).clamp(0.32, 0.58);
                let varn_rough = (base_varn_r * 0.72 + roughness * 0.28).clamp(0.30, 0.64);
                let worn_through = if wear <= 1e-4 {
                    0.0_f32
                } else {
                    let score = masks.edge_wear * (0.55 + 0.80 * wear_noise) * (0.4 + 1.1 * wear)
                        + wear * 0.45 * wear_noise;
                    let threshold = 1.0 - wear * 0.85;
                    smoothstep((threshold - 0.16) as f64, (threshold + 0.16) as f64, score as f64) as f32
                };
                let coat_alpha = (1.0 - worn_through).clamp(0.0, 1.0);
                color = lerp_rgb(color, rich_col, coat_alpha);
                roughness = roughness + (varn_rough - roughness) * coat_alpha;
                metalness *= 1.0 - coat_alpha * 0.85;
                // Slice 11b: a varnish film half fills the open grain (a thinner film than lacquer).
                let flat = crate::coat::VARNISH_GRAIN_FILL * coat_alpha;
                micro_n = normalize3([micro_n[0] * (1.0 - flat), micro_n[1] * (1.0 - flat), micro_n[2]]);
            }
            CoatingKind::Lacquer => {
                // Clear glossy lacquer over any base: deepens/enriches the base slightly while letting
                // the underlying grain/texture show clearly; the glossy specular reflection is supplied
                // by the second GGX clearcoat lobe and glTF `KHR_materials_clearcoat`.
                let worn_through = if wear <= 1e-4 {
                    0.0_f32
                } else {
                    let score = masks.edge_wear * (0.50 + 0.80 * wear_noise) * (0.35 + 1.05 * wear)
                        + (wear - 0.55).max(0.0) * 1.2 * wear_noise;
                    let threshold = 1.02 - wear * 0.85;
                    smoothstep((threshold - 0.14) as f64, (threshold + 0.14) as f64, score as f64) as f32
                };
                let coat_alpha = (1.0 - worn_through).clamp(0.0, 1.0);
                if !mat.is_metallic_effective() {
                    // Slice 11b: a gentle wet-look deepening only; the grain's colour stays.
                    let rich_col = [
                        (color[0].powf(1.04) * 0.97).clamp(0.0, 1.0),
                        (color[1].powf(1.04) * 0.95).clamp(0.0, 1.0),
                        (color[2].powf(1.04) * 0.93).clamp(0.0, 1.0),
                    ];
                    color = lerp_rgb(color, rich_col, coat_alpha);
                }
                // Slice 11b: lacquer fills the open grain and leaves a smooth glossy skin: the
                // grain's colour shows through, its relief does not (the micro-normal goes flat
                // under intact lacquer and comes back where wear breaks through on edges). The
                // base under the skin is smoother too, so viewers without clearcoat still see gloss.
                let lacq_rough = if mat.is_metallic_effective() {
                    (roughness * 0.70).clamp(0.12, 0.45)
                } else {
                    (roughness * 0.55).clamp(0.22, 0.40)
                };
                roughness = roughness + (lacq_rough - roughness) * coat_alpha;
                let flat = crate::coat::LACQUER_GRAIN_FILL * coat_alpha;
                micro_n = normalize3([micro_n[0] * (1.0 - flat), micro_n[1] * (1.0 - flat), micro_n[2]]);
            }
            CoatingKind::Rust | CoatingKind::Soot | CoatingKind::Verdigris => {
                // Crevice & lower-area deposit patina: present naturally even at wear=0 (~0.40) and spreads with wear.
                let deposit_strength = (0.40 + 0.60 * wear).clamp(0.0, 1.0);
                let low_h = (masks.asset_height_m * 0.38).clamp(0.18, 0.70);
                let low_mask = (1.0 - smoothstep(0.0, low_h as f64, masks.height_m as f64) as f32) * 0.65;
                let crevice_base = masks.cavity.max(low_mask * (0.55 + 0.65 * wear_noise));
                let spread = (wear * 0.55 * wear_noise).clamp(0.0, 0.75);
                let raw_dep = (crevice_base * (0.60 + 0.75 * wear_noise) + spread) * deposit_strength;
                // Slightly recede from sharp rubbed convex edges
                let dep_mask = (raw_dep - masks.edge_wear * 0.35 * (1.0 - wear * 0.5)).clamp(0.0, 1.0);
                let dep_alpha = smoothstep(0.16, 0.72, dep_mask as f64) as f32;

                let (dep_col, dep_rough, dep_bump) = match coating {
                    CoatingKind::Rust => {
                        let dark_rust = hex_lin(78, 36, 18);
                        let bright_rust = hex_lin(154, 74, 34);
                        let c = lerp_rgb(dark_rust, bright_rust, (0.35 + 0.65 * fine_noise).clamp(0.0, 1.0));
                        (c, (0.86 + 0.10 * fine_noise).clamp(0.78, 0.97), 0.38_f32)
                    }
                    CoatingKind::Soot => {
                        let c = lerp_rgb(hex_lin(24, 22, 21), hex_lin(46, 42, 39), fine_noise);
                        (c, (0.93 + 0.05 * fine_noise).clamp(0.88, 0.99), 0.16_f32)
                    }
                    CoatingKind::Verdigris => {
                        let c = lerp_rgb(hex_lin(58, 108, 94), hex_lin(116, 174, 152), fine_noise);
                        (c, (0.82 + 0.10 * fine_noise).clamp(0.74, 0.94), 0.28_f32)
                    }
                    _ => unreachable!(),
                };

                color = lerp_rgb(color, dep_col, dep_alpha);
                roughness = roughness + (dep_rough - roughness) * dep_alpha;
                metalness *= 1.0 - dep_alpha;
                if dep_alpha > 0.01 {
                    let bx = (wear_noise - 0.5) * dep_bump * dep_alpha;
                    let by = (fine_noise - 0.5) * dep_bump * dep_alpha;
                    micro_n = normalize3([micro_n[0] + bx, micro_n[1] + by, micro_n[2]]);
                }
            }
        }
    }

    // 3. Dirt & grime in crevices, lower part of asset, and up-facing ledges
    if mat.grime > 0.0 {
        apply_grime(
            &mut color,
            &mut roughness,
            &mut metalness,
            mat.grime as f32,
            world_pos,
            tile_x,
            masks,
            seed_u64,
        );
    }

    (
        PbrSample {
            base_color: color,
            roughness: roughness.clamp(0.04, 1.0),
            metalness: metalness.clamp(0.0, 1.0),
            micro_normal: micro_n,
        },
        micro_ao,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_stone_shape_weathering(
    base: BaseMaterial,
    color: &mut [f32; 3],
    roughness: &mut f32,
    world_pos: [f64; 3],
    scale: f64,
    tile_x: Option<f64>,
    masks: TexelMasks,
    seed: u64,
) {
    let inv_s = 1.0 / scale.clamp(0.25, 4.0);
    // Broad 3D mineral clouds (35-70 cm) & medium patches (14-25 cm) stretched to full contrast
    // so weathered stone reads with real geological variation across UV charts.
    let cloud_lg = ((world_fbm_3d(world_pos, 1.8 * inv_s, 3, tile_x, seed ^ 0x5701) - 0.5) * 2.4 + 0.5)
        .clamp(0.0, 1.0) as f32;
    let cloud_md = ((world_fbm_3d(world_pos, 4.6 * inv_s, 2, tile_x, seed ^ 0x5702) - 0.5) * 2.2 + 0.5)
        .clamp(0.0, 1.0) as f32;
    let warm_patch = ((world_fbm_3d(world_pos, 2.2 * inv_s, 2, tile_x, seed ^ 0x5703) - 0.5) * 2.4 + 0.5)
        .clamp(0.0, 1.0) as f32;
    // Subtle vertical rain-wash weathering streaks on steep flanks.
    let streak_pos = [world_pos[0] * 1.0, world_pos[1] * 0.25, world_pos[2] * 1.0];
    let streak_n = ((world_fbm_3d(streak_pos, 5.2 * inv_s, 2, tile_x, seed ^ 0x5704) - 0.5) * 2.2 + 0.5)
        .clamp(0.0, 1.0) as f32;
    let steep = (1.0 - masks.up_facing).clamp(0.0, 1.0);
    let rain_streak = (streak_n - 0.5) * 0.16 * steep;

    // Seamless 3D horizontal/tilted bedding, foliation, and mineral veins for each stone kind.
    let (bedding, vein_add, rough_bed) = match base {
        BaseMaterial::Sandstone => {
            let warp = (cloud_lg - 0.5) * 0.16 + (cloud_md - 0.5) * 0.06;
            let y_b1 = (world_pos[1] as f32 + world_pos[0] as f32 * 0.07 + warp) * 7.5 * (inv_s as f32);
            let y_b2 = (world_pos[1] as f32 + world_pos[0] as f32 * 0.07 + warp * 1.4) * 19.0 * (inv_s as f32);
            let s1 = (y_b1 * std::f32::consts::TAU).sin() * 0.5;
            let s2 = (y_b2 * std::f32::consts::TAU).sin() * 0.5;
            (s1 * 0.20 + s2 * 0.10, 0.0_f32, -s1 * 0.03)
        }
        BaseMaterial::Slate => {
            let warp = (cloud_lg - 0.5) * 0.07 + (cloud_md - 0.5) * 0.03;
            let y_s1 = (world_pos[1] as f32 + world_pos[2] as f32 * 0.10 + warp) * 15.0 * (inv_s as f32);
            let y_s2 = (world_pos[1] as f32 + world_pos[2] as f32 * 0.10 + warp * 1.2) * 38.0 * (inv_s as f32);
            let step = smoothstep(0.18, 0.82, ((y_s1 * std::f32::consts::TAU).sin() * 0.5 + 0.5) as f64) as f32 - 0.5;
            let fine = (y_s2 * std::f32::consts::TAU).sin() * 0.5;
            (step * 0.18 + fine * 0.07, 0.0_f32, -step * 0.10)
        }
        BaseMaterial::Limestone => {
            let warp = (cloud_lg - 0.5) * 0.18;
            let y_bed = (world_pos[1] as f32 + warp) * 4.5 * (inv_s as f32);
            let bed = (y_bed * std::f32::consts::TAU).sin() * 0.07;
            let vf = world_fbm_3d(world_pos, 5.2 * inv_s, 3, tile_x, seed ^ 0x5705);
            let vein = smoothstep(0.035, 0.0, (vf - 0.5).abs()) as f32;
            (bed, vein * 0.14, -vein * 0.06)
        }
        _ => (0.0, 0.0, 0.0),
    };

    // Weathering by shape:
    // - Exposed tops & convex edges weather lighter (sun-bleached, wind-scoured, pale mineral dust)
    // - Hollows & crevices weather darker (dampness, trapped organics, deeper shadow)
    let exposed_top =
        (smoothstep(0.32, 0.92, masks.up_facing as f64) as f32) * (0.45 + 0.55 * masks.ao);
    let exposed_edge = masks.edge_wear * (0.55 + 0.45 * cloud_md);
    let hollow = ((1.0 - masks.ao).clamp(0.0, 1.0) * 0.95).max(masks.cavity * 0.88);

    let mottle_mul = 0.94
        + (cloud_lg - 0.5) * 0.30
        + (cloud_md - 0.5) * 0.18
        + bedding
        + vein_add
        + rain_streak;
    let shape_mul = 1.0 + exposed_top * 0.06 + exposed_edge * 0.09 - hollow * 0.42;
    let total_mul = (mottle_mul * shape_mul).clamp(0.42, 1.24);

    // Subtle mineral temperature drift: slight warm ochre/tan patches on weathered stone.
    // Keep granite shadows neutral grey (never cool blue-grey).
    let temp = if base == BaseMaterial::Granite {
        (warm_patch - 0.5) * 0.10 + exposed_top * 0.015
    } else {
        (warm_patch - 0.5) * 0.14 + exposed_top * 0.02 - hollow * 0.05
    };
    color[0] = (color[0] * total_mul * (1.0 + temp)).clamp(0.0, 1.0);
    color[1] = (color[1] * total_mul * (1.0 + temp * 0.45)).clamp(0.0, 1.0);
    color[2] = (color[2] * total_mul * (1.0 - temp * 0.75)).clamp(0.0, 1.0);

    // Roughness contrast: granite keeps its crystalline mid-rough band (~0.56..0.84) distinct from
    // chalky lichen and damp soil, while other stones stay matte on exposed faces & rougher in hollows.
    let rough_floor = if base == BaseMaterial::Granite { 0.54 } else { 0.66 };
    *roughness = (*roughness + hollow * 0.08 - exposed_edge * 0.03 + (0.5 - cloud_lg) * 0.04 + rough_bed)
        .clamp(rough_floor, 0.97);
}

#[allow(clippy::too_many_arguments)]
fn apply_blacking_film(
    color: &mut [f32; 3],
    roughness: &mut f32,
    metalness: &mut f32,
    micro_n: &mut [f32; 3],
    film_lin: [f32; 3],
    wear: f32,
    wear_noise: f32,
    fine_noise: f32,
    masks: TexelMasks,
    base: BaseMaterial,
) {
    // Thin dark oxide / stove-black / gun-bluing film:
    // low metalness (~0.22) and medium satin roughness (~0.42..0.58) that preserves most of the
    // base metal's fine grain, rubbing smoothly through to bright polished metal on convex edges
    // and touched high spots as `wear` increases.
    let oil_var = (fine_noise - 0.5) * 0.10 + (wear_noise - 0.5) * 0.08;
    let film_col = scale_rgb(film_lin, 1.0 + oil_var);
    let film_rough = (0.44 + 0.14 * wear_noise + 0.06 * fine_noise).clamp(0.34, 0.64);
    let film_metal = if base.is_metallic() {
        (0.22 + 0.06 * (1.0 - wear_noise)).clamp(0.15, 0.30)
    } else {
        0.10
    };

    let worn_through = if wear <= 1e-4 {
        0.0_f32
    } else {
        // Rubs smoothly off convex edges and exposed ridges first; higher `wear` also thins flats.
        let edge_rub = masks.edge_wear * (0.55 + 0.85 * wear_noise) * (0.55 + 1.15 * wear);
        let hand_rub = (wear - 0.35).max(0.0) * 1.15 * (0.35 + 0.85 * wear_noise) * (1.0 - masks.cavity * 0.7);
        let score = edge_rub + hand_rub - masks.cavity * 0.32;
        let threshold = 0.82 - wear * 0.68;
        smoothstep((threshold - 0.18) as f64, (threshold + 0.18) as f64, score as f64) as f32
    };

    // Where the blacking rubs off a metallic base, polish the revealed base slightly so edges gleam.
    let mut base_col = *color;
    let mut base_rough = *roughness;
    let mut base_metal = *metalness;
    if worn_through > 0.01 && base.is_metallic() {
        let target_r = match base {
            BaseMaterial::Brass | BaseMaterial::Copper => 0.16_f32,
            BaseMaterial::Steel => 0.18_f32,
            BaseMaterial::CastIron => 0.34_f32,
            _ => 0.24_f32,
        };
        base_rough = base_rough + (target_r - base_rough) * (worn_through * 0.70);
        base_col = scale_rgb(base_col, 1.0 + 0.14 * worn_through);
        base_metal = (base_metal + 0.06 * worn_through).clamp(0.0, 1.0);
    }

    let coat_alpha = (1.0 - worn_through).clamp(0.0, 1.0);
    *color = lerp_rgb(base_col, film_col, coat_alpha);
    *roughness = base_rough + (film_rough - base_rough) * coat_alpha;
    *metalness = base_metal + (film_metal - base_metal) * coat_alpha;
    // Thin film retains ~72% of base micro-normal (e.g. cast-iron sand grain stays visible).
    let n_scale = 1.0 - 0.28 * coat_alpha;
    *micro_n = normalize3([
        micro_n[0] * n_scale,
        micro_n[1] * n_scale,
        micro_n[2],
    ]);
}

#[allow(clippy::too_many_arguments)]
fn apply_grime(
    color: &mut [f32; 3],
    roughness: &mut f32,
    metalness: &mut f32,
    grime: f32,
    world_pos: [f64; 3],
    tile_x: Option<f64>,
    masks: TexelMasks,
    seed: u64,
) {
    let g_noise = world_fbm_3d(world_pos, 5.5, 3, tile_x, seed ^ 0x4401) as f32;
    let g_fine = world_fbm_3d(world_pos, 22.0, 2, tile_x, seed ^ 0x4402) as f32;
    // Ground-splash grime stays concentrated near the floor (not uniformly darkening a full hearth top).
    let low_h = (masks.asset_height_m * 0.24).clamp(0.10, 0.42);
    let low_factor = (1.0 - smoothstep(0.0, low_h as f64, masks.height_m as f64) as f32)
        * (0.45 + 0.75 * g_noise);
    // Crevice grime requires genuinely occluded crevices (cavity > 0.32), so shallow pale mortar
    // joints stay pale by default and only darken where floor/ledge/deep-crevice grime gathers.
    let deep_cav = smoothstep(0.32, 0.86, masks.cavity as f64) as f32;
    let ledge_factor = smoothstep(0.55, 0.95, masks.up_facing as f64) as f32
        * (0.18 + 0.82 * deep_cav)
        * (0.45 + 0.75 * g_noise);
    let crevice_factor = deep_cav * (0.55 + 0.65 * g_noise);

    let combined = crevice_factor.max(low_factor).max(ledge_factor);
    let alpha = (combined * grime * 1.10).clamp(0.0, 0.90);
    if alpha > 1e-4 {
        let dirt_col = lerp_rgb(hex_lin(44, 38, 32), hex_lin(76, 66, 54), g_fine);
        *color = lerp_rgb(*color, dirt_col, alpha * 0.85);
        *roughness = (*roughness + (0.92 - *roughness) * alpha).clamp(0.04, 1.0);
        *metalness *= 1.0 - alpha * 0.90;
    }
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-8 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}
