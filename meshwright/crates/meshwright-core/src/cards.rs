//! Slice 24: fur, hair and feather cards.
//!
//! Games draw fur, hair, grass and feathers as cards: thin strips with an alpha texture laid over
//! a body. `body.fur(...)` grows such strips from a part's surface, combed by a groom (a flow
//! direction, away from a point or along a path, lifted off the skin, clumped), with length,
//! colour, tip colour and density varied by seed and by patches. `body.feathers(...)` lays
//! feather-shaped cards in overlapping rows and `mw.feather_row(...)` lays them along a wing path.
//!
//! The cards of one part share one square chart of the asset's atlas (a grid of 6 x 2 cells,
//! each a strand picture; a card maps onto one cell), so a few thousand cards cost one small
//! picture. The picture is drawn procedurally by the bakers through the alpha cut-out pipeline:
//! the card material carries [`CutoutPattern::Strands`] holding a [`StrandSheet`], which gives
//! each texel its alpha, colour (root shadow, strand variation, tip colour), roughness and a
//! strand-round normal. Realistic, painted and dial looks bake it; neutral exports the card
//! mask; toon and flat replace the cards by a few large closed tufts (see [`tufts_for_mesh`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::curves::CurvePath;
use crate::material::{BaseMaterial, MaterialSpec, PbrSample};
use crate::math::{Color, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::{ChipRole, Part, PartGameMeta, PartKind, PartMesh, Primitive, Triangle};
use crate::toon::DetailTag;
use crate::transparent::CutoutPattern;

/// Columns and rows of strand cells in a card chart.
pub const CARD_GRID_COLS: usize = 6;
pub const CARD_GRID_ROWS: usize = 2;
pub const CARD_CELLS: usize = CARD_GRID_COLS * CARD_GRID_ROWS;
/// At most this many colours (with their tips) in one card part.
pub const MAX_CARD_COLORS: usize = 4;
/// Inset of a card's picture inside its cell (in cell units), so filtering never bleeds.
const CELL_PAD: f64 = 0.05;

/// What a card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Fur,
    Hair,
    Feather,
}

impl CardKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fur" => Ok(Self::Fur),
            "hair" => Ok(Self::Hair),
            "feather" | "feathers" => Ok(Self::Feather),
            _ => Err(format!("kind: unknown card kind {raw:?}; valid kinds are 'fur', 'hair', 'feather'")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fur => "fur",
            Self::Hair => "hair",
            Self::Feather => "feather",
        }
    }

    pub fn default_segments(self) -> usize {
        match self {
            Self::Fur => 3,
            Self::Hair => 4,
            Self::Feather => 2,
        }
    }

    /// Cards per toon/flat tuft (slice 24b: fur and hair clumps, `cards_tufts.rs`).
    fn cards_per_tuft(self) -> usize {
        match self {
            Self::Fur => crate::cards_tufts::FUR_CARDS_PER_CLUMP,
            Self::Hair => crate::cards_tufts::HAIR_CARDS_PER_CLUMP,
            Self::Feather => 1,
        }
    }
}

/// How cards are drawn by the game engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAlpha {
    /// Alpha-tested (`alphaMode: MASK`): no sorting needed, crisp strand edges.
    Mask,
    /// Alpha-blended (`alphaMode: BLEND`): soft strand edges; Godot draws it with a depth
    /// pre-pass (see `tools/godot/meshwright_transparency.gd`).
    Blend,
}

impl CardAlpha {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mask" | "test" | "tested" | "clip" => Ok(Self::Mask),
            "blend" | "blended" => Ok(Self::Blend),
            _ => Err(format!("alpha: unknown alpha mode {raw:?}; valid modes are 'mask' (alpha-tested) and 'blend'")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mask => "mask",
            Self::Blend => "blend",
        }
    }
}

/// Where the cards point along the skin before they are lifted off it.
#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    /// A direction in asset axes (a named direction or a vector).
    Dir(Vec3),
    /// Away from a point (hair on a crown, fur round a nose).
    Away(Vec3),
    /// Towards a point.
    Toward(Vec3),
    /// Along a path, from its start to its end (a tail, a wing).
    Along(CurvePath),
}

impl Flow {
    fn at(&self, p: Vec3) -> Vec3 {
        match self {
            Self::Dir(d) => *d,
            Self::Away(c) => p.sub(*c),
            Self::Toward(c) => c.sub(p),
            Self::Along(path) => path_direction_near(path, p),
        }
    }
}

/// A groom: the combing of the cards.
#[derive(Debug, Clone, PartialEq)]
pub struct GroomSpec {
    pub flow: Flow,
    /// 0 lies flat on the skin, 1 stands straight out of it.
    pub lift: f64,
    /// 0 every card on its own, 1 tips gathered into clumps.
    pub clump: f64,
    /// Turning of each card about its own length, degrees over its length.
    pub curl: f64,
    /// Fraction of the card pulled down by gravity at its tip.
    pub droop: f64,
    /// Random spread of the flow direction, degrees.
    pub spread: f64,
}

impl Default for GroomSpec {
    fn default() -> Self {
        Self {
            flow: Flow::Dir(Vec3::new(0.0, -1.0, 0.0)),
            lift: 0.3,
            clump: 0.3,
            curl: 0.0,
            droop: 0.0,
            spread: 14.0,
        }
    }
}

impl GroomSpec {
    pub fn validate(&self) -> Result<(), String> {
        for (n, v, lo, hi) in [
            ("lift", self.lift, 0.0, 1.0),
            ("clump", self.clump, 0.0, 1.0),
            ("droop", self.droop, 0.0, 1.0),
            ("spread", self.spread, 0.0, 90.0),
            ("curl", self.curl, -720.0, 720.0),
        ] {
            if !v.is_finite() || v < lo || v > hi {
                return Err(format!("groom: {n} must be between {lo} and {hi}, got {v}"));
            }
        }
        if let Flow::Dir(d) = &self.flow {
            if d.length() < 1e-9 {
                return Err("groom: flow must not be a zero vector".to_string());
            }
        }
        Ok(())
    }
}

/// A region of the surface where fur differs (shorter on the face, white on the chest, none on
/// the nose).
#[derive(Debug, Clone, PartialEq)]
pub struct CardPatch {
    pub at: Vec3,
    pub radius: f64,
    pub length: f64,
    pub density: f64,
    pub color: Option<Color>,
    pub tip: Option<Color>,
    pub flow: Option<Flow>,
}

impl CardPatch {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.radius.is_finite() && self.radius > 0.0) {
            return Err(format!("fur_patch: radius must be a positive number of metres, got {}", self.radius));
        }
        if !(self.length.is_finite() && self.length > 0.0 && self.length <= 10.0) {
            return Err(format!("fur_patch: length is a factor in (0, 10], got {}", self.length));
        }
        if !(self.density.is_finite() && (0.0..=4.0).contains(&self.density)) {
            return Err(format!("fur_patch: density is a factor in [0, 4] (0: no fur there), got {}", self.density));
        }
        if self.tip.is_some() && self.color.is_none() {
            return Err("fur_patch: tip= needs color= too".to_string());
        }
        Ok(())
    }

    /// Weight 1 inside 55% of the radius, falling smoothly to 0 at the radius.
    pub(crate) fn weight(&self, p: Vec3) -> f64 {
        let d = p.sub(self.at).length() / self.radius;
        if d >= 1.0 {
            0.0
        } else if d <= 0.55 {
            1.0
        } else {
            let t = (1.0 - d) / 0.45;
            t * t * (3.0 - 2.0 * t)
        }
    }
}

/// A feather's shape (`mw.feather`).
#[derive(Debug, Clone, PartialEq)]
pub struct FeatherSpec {
    pub length: f64,
    pub width: f64,
    /// Bend of the shaft sideways, as a fraction of the length.
    pub curve: f64,
    pub color: Option<Color>,
    pub tip: Option<Color>,
}

impl FeatherSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.length.is_finite() && self.length > 0.002 && self.length <= 2.0) {
            return Err(format!("feather: length must be between 0.002 and 2 m, got {}", self.length));
        }
        if !(self.width.is_finite() && self.width > 0.0005 && self.width <= self.length) {
            return Err(format!("feather: width must be positive and at most the length, got {}", self.width));
        }
        if !(self.curve.is_finite() && self.curve.abs() <= 0.5) {
            return Err(format!("feather: curve must be between -0.5 and 0.5, got {}", self.curve));
        }
        Ok(())
    }
}

/// Everything `fur`, `hair` and `feathers` need.
#[derive(Debug, Clone)]
pub struct CardSpec {
    pub kind: CardKind,
    pub length: f64,
    pub width: Option<f64>,
    /// Cards per square metre of surface.
    pub density: f64,
    pub segments: Option<usize>,
    pub groom: GroomSpec,
    pub color: Color,
    pub tip: Option<Color>,
    pub patches: Vec<CardPatch>,
    pub seed: i64,
    pub alpha: CardAlpha,
    pub name: Option<String>,
    /// Feather picture options (only for `CardKind::Feather`).
    pub feather_curve: f64,
}

/// The strand picture of one card part: what the bakers draw into its chart.
#[derive(Debug, Clone, PartialEq)]
pub struct StrandSheet {
    pub kind: CardKind,
    /// Root and tip colour of each colour slot, linear RGB.
    pub colors: Vec<[[f32; 3]; 2]>,
    pub seed: u64,
    /// Segments along each card (its triangles are `2 * segments`).
    pub segments: u32,
    pub alpha: CardAlpha,
    /// Metres of atlas the square chart costs (its texel density).
    pub chart_m: f64,
    /// Sideways bend of a feather's shaft (fraction of its length).
    pub curve: f32,
}

impl StrandSheet {
    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, 0xC0F1 + self.kind as u64);
        mix(h, self.seed);
        mix(h, self.segments as u64);
        mix(h, self.alpha as u64);
        mix(h, self.chart_m.to_bits());
        mix(h, (self.curve as f64).to_bits());
        for c in &self.colors {
            for rgb in c {
                for v in rgb {
                    mix(h, v.to_bits() as u64);
                }
            }
        }
    }

    pub fn cells_per_color(&self) -> usize {
        (CARD_CELLS / self.colors.len().max(1)).max(1)
    }

    /// Colour slot of a cell.
    fn color_of_cell(&self, cell: usize) -> usize {
        (cell / self.cells_per_color()).min(self.colors.len().saturating_sub(1))
    }
}

// ---------------------------------------------------------------------------------------------
// Small deterministic helpers
// ---------------------------------------------------------------------------------------------

fn hash2(a: u64, b: u64) -> u64 {
    let mut z = a ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn unit(h: u64) -> f64 {
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        unit(z ^ (z >> 31))
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn rotate_about(v: Vec3, axis: Vec3, deg: f64) -> Vec3 {
    let a = axis.normalize();
    let (s, c) = deg.to_radians().sin_cos();
    v.scale(c).add(a.cross(v).scale(s)).add(a.scale(a.dot(v) * (1.0 - c)))
}

fn any_perpendicular(n: Vec3) -> Vec3 {
    let r = if n.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    // Prefer "down the surface" for a generic fallback.
    let down = Vec3::new(0.0, -1.0, 0.0);
    let t = down.sub(n.scale(down.dot(n)));
    if t.length() > 0.2 {
        t.normalize()
    } else {
        n.cross(r).normalize()
    }
}

/// A part's thickness as a radius (slice 24b): `2.5 V / A` from its volume and area (a sphere's
/// or a long cylinder's radius within 20%), at most half its middle box extent.
pub(crate) fn part_radius(tris: &[Triangle], area: f64) -> f64 {
    let mut vol = 0.0;
    let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for t in tris {
        vol += t.v[0].dot(t.v[1].cross(t.v[2])) / 6.0;
        for v in &t.v {
            lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
            hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
        }
    }
    let ext = hi.sub(lo);
    let mut e = [ext.x, ext.y, ext.z];
    e.sort_by(|a, b| a.total_cmp(b));
    let box_r = 0.5 * e[1];
    let vol_r = if area > 1e-12 { 2.5 * vol.abs() / area } else { 0.0 };
    if vol_r > 1e-9 {
        vol_r.min(box_r)
    } else {
        box_r
    }
}

/// How far cards follow their flow as a whole rather than combing along the skin (slice 24b): 0
/// on a body thick beside the cards, rising to 1 where the part's radius ([`part_radius`]) is a
/// third of the card length or less.
fn small_root_weight(radius: f64, length: f64) -> f64 {
    if radius <= 1e-9 {
        return 1.0;
    }
    ((length / radius - 1.5) / 1.5).clamp(0.0, 1.0)
}

/// A tangent at a root whose flow runs almost along the normal: the flow's own sideways part if
/// it has any, else down the surface.
fn any_perpendicular_toward(n: Vec3, flow: Vec3) -> Vec3 {
    let t = flow.sub(n.scale(flow.dot(n)));
    if t.length() > 1e-6 {
        t.normalize()
    } else {
        any_perpendicular(n)
    }
}

fn path_direction_near(path: &CurvePath, p: Vec3) -> Vec3 {
    const N: usize = 48;
    let mut best = (f64::INFINITY, 0.0);
    for i in 0..=N {
        let f = i as f64 / N as f64;
        if let Ok(q) = path.at(f) {
            let d = q.sub(p).length_sq();
            if d < best.0 {
                best = (d, f);
            }
        }
    }
    path.direction(best.1).unwrap_or(Vec3::new(0.0, -1.0, 0.0))
}

// ---------------------------------------------------------------------------------------------
// Growing cards
// ---------------------------------------------------------------------------------------------

/// One card before it becomes triangles.
struct Card {
    root: Vec3,
    normal: Vec3,
    /// Centre line, `segments + 1` points from root to tip.
    line: Vec<Vec3>,
    side: Vec3,
    width: f64,
    cell: usize,
}

/// Surface sample triangles of `source` (world space) with smooth normals.
fn surface_of(source: &Part) -> Result<(PartMesh, Vec<f64>, f64), String> {
    let label = source.name.clone().unwrap_or_else(|| source.kind.prefix().to_string());
    let pm = source.build_mesh(label.clone(), label.clone());
    if pm.triangles.is_empty() {
        return Err(format!("fur: part {label:?} has no faces to grow cards from"));
    }
    let mut cdf = Vec::with_capacity(pm.triangles.len());
    let mut total = 0.0;
    for t in &pm.triangles {
        let a = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length() * 0.5;
        total += if a.is_finite() { a } else { 0.0 };
        cdf.push(total);
    }
    if total <= 1e-12 {
        return Err(format!("fur: part {label:?} has no surface area"));
    }
    Ok((pm, cdf, total))
}

fn color_slots(spec: &CardSpec) -> Result<(Vec<(Color, Color)>, Vec<Option<usize>>), String> {
    let tip0 = spec.tip.clone().unwrap_or_else(|| spec.color.clone());
    let mut slots: Vec<(Color, Color)> = vec![(spec.color.clone(), tip0)];
    let mut patch_slot = Vec::with_capacity(spec.patches.len());
    for p in &spec.patches {
        match &p.color {
            None => patch_slot.push(None),
            Some(c) => {
                let t = p.tip.clone().unwrap_or_else(|| c.clone());
                let idx = match slots.iter().position(|(a, b)| a.hex == c.hex && b.hex == t.hex) {
                    Some(i) => i,
                    None => {
                        slots.push((c.clone(), t));
                        slots.len() - 1
                    }
                };
                patch_slot.push(Some(idx));
            }
        }
    }
    if slots.len() > MAX_CARD_COLORS {
        return Err(format!(
            "fur: at most {MAX_CARD_COLORS} colours (each with its tip) per fur call, got {}; split the coat into several calls",
            slots.len()
        ));
    }
    Ok((slots, patch_slot))
}

fn validate_spec(spec: &CardSpec) -> Result<(), String> {
    if !(spec.length.is_finite() && spec.length > 0.001 && spec.length <= 2.0) {
        return Err(format!("fur: length must be between 0.001 and 2 m, got {}", spec.length));
    }
    if let Some(w) = spec.width {
        if !(w.is_finite() && w > 0.0 && w <= 1.0) {
            return Err(format!("fur: width must be a positive number of metres, got {w}"));
        }
    }
    if !(spec.density.is_finite() && spec.density > 0.0 && spec.density <= 200_000.0) {
        return Err(format!("fur: density is cards per square metre, in (0, 200000], got {}", spec.density));
    }
    if let Some(s) = spec.segments {
        if !(1..=8).contains(&s) {
            return Err(format!("fur: segments must be 1 to 8, got {s}"));
        }
    }
    spec.groom.validate()?;
    for p in &spec.patches {
        p.validate()?;
    }
    Ok(())
}

/// Grow cards over `source`'s surface (`body.fur(...)`, `body.hair(...)`, `body.feathers(...)`).
pub fn grow_cards(source: &Part, spec: &CardSpec) -> Result<Part, String> {
    grow_cards_ex(source, spec, &[])
}

/// [`grow_cards`] with `only`: when not empty, cards grow only inside these patches (slice 24b),
/// which also act as patches (length, colour, flow, density factors).
pub fn grow_cards_ex(source: &Part, spec_in: &CardSpec, only: &[CardPatch]) -> Result<Part, String> {
    validate_spec(spec_in)?;
    crate::cards_regions::validate_only(only)?;
    let mut spec_own;
    let spec = if only.is_empty() {
        spec_in
    } else {
        spec_own = spec_in.clone();
        spec_own.patches.extend(only.iter().cloned());
        &spec_own
    };
    let (mut pm, mut cdf, mut area) = surface_of(source)?;
    let radius = part_radius(&pm.triangles, area);
    let small_root = small_root_weight(radius, spec.length);
    if !only.is_empty() {
        // Sample only the triangles that reach into a region.
        let keep = crate::cards_regions::region_mask(&pm.triangles, only);
        pm.triangles = pm.triangles.into_iter().zip(keep).filter(|(_, k)| *k).map(|(t, _)| t).collect();
        let label = source.name.clone().unwrap_or_else(|| source.kind.prefix().to_string());
        if pm.triangles.is_empty() {
            return Err(format!(
                "fur: no surface of part {label:?} lies inside the only= patches; put each patch's centre on the part's surface"
            ));
        }
        cdf.clear();
        area = 0.0;
        for t in &pm.triangles {
            let a = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length() * 0.5;
            area += if a.is_finite() { a } else { 0.0 };
            cdf.push(area);
        }
    }
    let (slots, patch_slot) = color_slots(spec)?;
    let segs = spec.segments.unwrap_or_else(|| spec.kind.default_segments());
    let base_w = spec.width.unwrap_or(match spec.kind {
        CardKind::Fur => spec.length * 0.45,
        CardKind::Hair => spec.length * 0.22,
        CardKind::Feather => spec.length * 0.3,
    });
    let max_density_factor = spec.patches.iter().map(|p| p.density).fold(1.0_f64, f64::max);
    let n_try = (spec.density * area * max_density_factor).round() as usize;
    if n_try == 0 {
        return Err(format!(
            "fur: density {} on {:.4} m^2 grows no cards; raise density",
            spec.density, area
        ));
    }
    if n_try > 60_000 {
        return Err(format!(
            "fur: {n_try} cards is too many for one part (at most 60000); lower density"
        ));
    }
    let mut rng = Rng(hash2(spec.seed as u64, 0xF0A2_D1C3));
    let cells_per_color = (CARD_CELLS / slots.len()).max(1);
    let mut cards: Vec<Card> = Vec::with_capacity(n_try);
    let down = Vec3::new(0.0, -1.0, 0.0);
    for _ in 0..n_try {
        // Area-weighted root.
        let r = rng.next() * area;
        let ti = cdf.partition_point(|&c| c < r).min(pm.triangles.len() - 1);
        let tri = &pm.triangles[ti];
        let (r1, r2) = (rng.next(), rng.next());
        let s1 = r1.sqrt();
        let b = [1.0 - s1, s1 * (1.0 - r2), s1 * r2];
        let root = tri.v[0].scale(b[0]).add(tri.v[1].scale(b[1])).add(tri.v[2].scale(b[2]));
        let mut n = if pm.is_smooth {
            tri.v_normals[0].scale(b[0]).add(tri.v_normals[1].scale(b[1])).add(tri.v_normals[2].scale(b[2]))
        } else {
            tri.normal
        };
        if n.length() < 1e-9 {
            n = tri.normal;
        }
        let n = n.normalize();
        let accept = rng.next();
        let jitter_l = rng.next();
        let jitter_w = rng.next();
        let jitter_a = rng.next();
        let jitter_lift = rng.next();
        let jitter_twist = rng.next();
        let pick_color = rng.next();
        let pick_cell = rng.next();
        if root.y < 0.003 {
            continue;
        }
        // Patches.
        let mut len_f = 1.0;
        let mut dens_f = 1.0;
        let mut slot = 0usize;
        let mut slot_w = 0.0;
        let mut flow = spec.groom.flow.at(root);
        if flow.length() > 1e-12 {
            flow = flow.normalize();
        }
        for (pi, p) in spec.patches.iter().enumerate() {
            let w = p.weight(root);
            if w <= 0.0 {
                continue;
            }
            len_f *= 1.0 + (p.length - 1.0) * w;
            dens_f *= 1.0 + (p.density - 1.0) * w;
            if let Some(s) = patch_slot[pi] {
                // Dithered boundary: the colour wins with its weight.
                if pick_color < w && w >= slot_w {
                    slot = s;
                    slot_w = w;
                }
            }
            if let Some(f) = &p.flow {
                let mut fd = f.at(root);
                if fd.length() > 1e-12 {
                    fd = fd.normalize();
                    flow = flow.scale(1.0 - w).add(fd.scale(w));
                    if flow.length() > 1e-9 {
                        flow = flow.normalize();
                    }
                }
            }
        }
        if !only.is_empty() {
            dens_f *= crate::cards_regions::only_weight(only, root);
        }
        if accept * max_density_factor >= dens_f {
            continue;
        }
        // Comb into the skin's tangent plane.
        let mut t = flow.sub(n.scale(flow.dot(n)));
        if t.length() < 0.15 {
            t = if small_root > 0.0 { any_perpendicular_toward(n, flow) } else { any_perpendicular(n) };
        }
        let spread_deg = (jitter_a - 0.5) * 2.0 * spec.groom.spread;
        let t = rotate_about(t.normalize(), n, spread_deg);
        // Slice 24b: on a root small beside the cards (a plume's stalk, an ear tuft's root) the
        // cards go where the flow points, from whichever side they grow, and lift away from it.
        let (t, lift_n) = if small_root > 0.0 && flow.length() > 1e-9 {
            let fj = rotate_about(flow.normalize(), n, spread_deg);
            let te = t.scale(1.0 - small_root).add(fj.scale(small_root));
            let te = if te.length() > 1e-6 { te.normalize() } else { fj };
            let mut ne = n.sub(te.scale(n.dot(te)));
            if ne.length() < 1e-3 {
                ne = any_perpendicular(te);
            }
            (te, ne.normalize())
        } else {
            (t, n)
        };
        let side = lift_n.cross(t).normalize();
        let side = rotate_about(side, t, (jitter_twist - 0.5) * 30.0);
        let len = spec.length * len_f * (0.78 + 0.44 * jitter_l);
        let width = base_w * (0.85 + 0.3 * jitter_w) * len_f.sqrt().clamp(0.6, 1.4);
        let lift = (spec.groom.lift + (jitter_lift - 0.5) * 0.16).clamp(0.0, 1.0);
        let a0 = lift * 75.0;
        let bend = match spec.kind {
            CardKind::Feather => 0.35,
            _ => 0.75,
        };
        let mut line = Vec::with_capacity(segs + 1);
        let start = root.sub(n.scale((0.08 * len).min(0.002)));
        line.push(start);
        let mut p = start;
        for k in 0..segs {
            let f = (k as f64 + 0.5) / segs as f64;
            let ang = a0 * (1.0 - bend * f);
            let mut d = t.scale(ang.to_radians().cos()).add(lift_n.scale(ang.to_radians().sin()));
            if spec.groom.droop > 0.0 {
                d = d.add(down.scale(spec.groom.droop * f * 1.5));
            }
            if spec.groom.curl.abs() > 1e-9 {
                d = rotate_about(d, side, spec.groom.curl * f);
            }
            let d = d.normalize();
            p = p.add(d.scale(len / segs as f64));
            line.push(p);
        }
        let cell = slot * cells_per_color + ((pick_cell * cells_per_color as f64) as usize).min(cells_per_color - 1);
        cards.push(Card { root, normal: n, line, side, width, cell });
    }
    if cards.is_empty() {
        return Err("fur: no cards grew (every root was below the ground or in a density-0 patch)".to_string());
    }
    clump_cards(&mut cards, spec.groom.clump, segs);
    let name = spec.name.clone().unwrap_or_else(|| {
        let base = source.name.clone().unwrap_or_else(|| source.kind.prefix().to_string());
        format!("{base}_{}", spec.kind.as_str())
    });
    let max_len = cards
        .iter()
        .map(|c| c.line.windows(2).map(|w| w[1].sub(w[0]).length()).sum::<f64>())
        .fold(0.0_f64, f64::max);
    let sheet = StrandSheet {
        kind: spec.kind,
        colors: slots.iter().map(|(a, b)| [a.to_linear_rgb(), b.to_linear_rgb()]).collect(),
        seed: hash2(spec.seed as u64, 0x5EED_CA2D),
        segments: segs as u32,
        alpha: spec.alpha,
        chart_m: chart_metres(spec.kind, max_len, base_w),
        curve: spec.feather_curve as f32,
    };
    let mean_area = cards
        .iter()
        .map(|c| crate::cards_regions::card_area(c.line.windows(2).map(|w| w[1].sub(w[0]).length()).sum::<f64>(), c.width))
        .sum::<f64>()
        / cards.len() as f64;
    let mean_len = cards.iter().map(|c| c.line.windows(2).map(|w| w[1].sub(w[0]).length()).sum::<f64>()).sum::<f64>()
        / cards.len() as f64;
    let n_cards = cards.len();
    let mut part = cards_to_part(&cards, segs, &slots, sheet, name)?;
    part.skin_binding = crate::rig_bind::card_binding(&source.skin_binding);
    crate::cards_regions::register(
        part.game.source_id,
        crate::cards_regions::CardInfo {
            source: source.name.clone(),
            kind: spec.kind,
            density: spec.density,
            cards: n_cards,
            mean_length: mean_len,
            coverage: spec.density * mean_area,
            part_radius: radius,
        },
    );
    Ok(part)
}

/// The atlas cost of the card chart: each cell gets about twice a card's real size in texels.
fn chart_metres(kind: CardKind, max_len: f64, width: f64) -> f64 {
    let cell_h = 2.0 * max_len;
    let cell_w = 2.0 * width;
    let m = (cell_h * CARD_GRID_ROWS as f64).max(cell_w * CARD_GRID_COLS as f64);
    let (lo, hi) = match kind {
        CardKind::Feather => (0.06, 0.6),
        _ => (0.05, 0.4),
    };
    m.clamp(lo, hi)
}

/// Pull card tips towards the tip of the clump they belong to.
fn clump_cards(cards: &mut [Card], clump: f64, segs: usize) {
    if clump <= 1e-6 || cards.len() < 4 {
        return;
    }
    let n = cards.len();
    let m = (n / 7).max(1);
    // The first `m` cards (random already) are clump centres.
    let centres: Vec<(Vec3, Vec<Vec3>, Vec3)> =
        cards[..m].iter().map(|c| (c.root, c.line.clone(), c.normal)).collect();
    // Grid of centres for nearest lookup.
    let cell = {
        let mut lo = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut hi = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for c in &centres {
            lo = Vec3::new(lo.x.min(c.0.x), lo.y.min(c.0.y), lo.z.min(c.0.z));
            hi = Vec3::new(hi.x.max(c.0.x), hi.y.max(c.0.y), hi.z.max(c.0.z));
        }
        let ext = hi.sub(lo);
        let vol = (ext.x.max(1e-3) * ext.y.max(1e-3) * ext.z.max(1e-3)).max(1e-9);
        (vol / m as f64).cbrt().max(1e-3)
    };
    let key = |p: Vec3| -> (i64, i64, i64) {
        ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64)
    };
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, c) in centres.iter().enumerate() {
        grid.entry(key(c.0)).or_default().push(i);
    }
    for card in cards.iter_mut().skip(m) {
        let k = key(card.root);
        let mut best = (f64::INFINITY, usize::MAX);
        for r in 1..=3_i64 {
            for dx in -r..=r {
                for dy in -r..=r {
                    for dz in -r..=r {
                        if let Some(list) = grid.get(&(k.0 + dx, k.1 + dy, k.2 + dz)) {
                            for &ci in list {
                                let d = centres[ci].0.sub(card.root).length_sq();
                                if d < best.0 {
                                    best = (d, ci);
                                }
                            }
                        }
                    }
                }
            }
            if best.1 != usize::MAX {
                break;
            }
        }
        if best.1 == usize::MAX {
            continue;
        }
        let (c_root, c_line, c_n) = &centres[best.1];
        // Only clump with a centre on the same side of the body.
        if c_n.dot(card.normal) < 0.3 {
            continue;
        }
        let dist = best.0.sqrt();
        let my_len: f64 = card.line.windows(2).map(|w| w[1].sub(w[0]).length()).sum();
        if dist > 1.2 * my_len {
            continue;
        }
        for kk in 1..=segs {
            let f = (kk as f64 / segs as f64).powf(1.4) * clump;
            let target = c_line[kk].sub(*c_root).add(card.root).scale(0.45).add(c_line[kk].scale(0.55));
            let p = card.line[kk];
            card.line[kk] = p.add(target.sub(p).scale(f));
        }
    }
}

fn cell_uv(cell: usize) -> (f64, f64, f64, f64) {
    let col = cell % CARD_GRID_COLS;
    let row = (cell / CARD_GRID_COLS) % CARD_GRID_ROWS;
    let cw = 1.0 / CARD_GRID_COLS as f64;
    let ch = 1.0 / CARD_GRID_ROWS as f64;
    let u0 = col as f64 * cw + CELL_PAD * cw;
    let u1 = (col + 1) as f64 * cw - CELL_PAD * cw;
    let v0 = row as f64 * ch + CELL_PAD * 0.5 * ch;
    let v1 = (row + 1) as f64 * ch - CELL_PAD * 0.5 * ch;
    (u0, u1, v0, v1)
}

fn card_material(sheet: StrandSheet, base_color: &Color, name: &str) -> Result<MaterialSpec, String> {
    let seed = (sheet.seed & 0x7fff_ffff) as i64;
    let mat = MaterialSpec::new_ex(
        BaseMaterial::Wool,
        Some(base_color.clone()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        seed,
        None,
        Some(CutoutPattern::Strands(Box::new(sheet))),
    )?;
    Ok(mat.with_name(Some(format!("{name}_cards"))))
}

fn cards_to_part(
    cards: &[Card],
    segs: usize,
    slots: &[(Color, Color)],
    sheet: StrandSheet,
    name: String,
) -> Result<Part, String> {
    let cells_per_color = sheet.cells_per_color();
    // Slice 24b: fur cards take more of the skin's normal (0.85, was 0.65), so neighbours shade
    // alike and the coat reads as one surface; hair and feathers keep 0.65.
    let skin_k = if sheet.kind == CardKind::Fur { 0.85 } else { 0.65 };
    let mut triangles: Vec<Triangle> = Vec::with_capacity(cards.len() * segs * 2);
    for c in cards {
        let (u0, u1, v0, v1) = cell_uv(c.cell);
        let color_idx = (c.cell / cells_per_color).min(slots.len() - 1);
        let mut left = Vec::with_capacity(segs + 1);
        let mut right = Vec::with_capacity(segs + 1);
        for (k, p) in c.line.iter().enumerate() {
            let f = k as f64 / segs as f64;
            let half = 0.5 * c.width * (1.0 - 0.3 * f);
            let mut l = p.sub(c.side.scale(half));
            let mut r = p.add(c.side.scale(half));
            if k > 0 {
                l.y = l.y.max(0.0008);
                r.y = r.y.max(0.0008);
            }
            left.push(l);
            right.push(r);
        }
        // Face normal of the card's first quad decides the winding (front faces away from skin).
        let fnrm = right[0].sub(left[0]).cross(c.line[1].sub(c.line[0]));
        let flip = fnrm.dot(c.normal) < 0.0;
        for k in 0..segs {
            let va = (k as f64) / segs as f64;
            let vb = ((k + 1) as f64) / segs as f64;
            let uv_l0 = [u0, v0 + (v1 - v0) * va];
            let uv_r0 = [u1, v0 + (v1 - v0) * va];
            let uv_l1 = [u0, v0 + (v1 - v0) * vb];
            let uv_r1 = [u1, v0 + (v1 - v0) * vb];
            let quads = [
                ([left[k], right[k], right[k + 1]], [uv_l0, uv_r0, uv_r1]),
                ([left[k], right[k + 1], left[k + 1]], [uv_l0, uv_r1, uv_l1]),
            ];
            for (mut v, mut uv) in quads {
                if flip {
                    v.swap(1, 2);
                    uv.swap(1, 2);
                }
                let mut fn_ = v[1].sub(v[0]).cross(v[2].sub(v[0]));
                fn_ = if fn_.length() > 1e-14 { fn_.normalize() } else { c.normal };
                let vn = c.normal.scale(skin_k).add(fn_.scale(1.0 - skin_k)).normalize();
                triangles.push(Triangle {
                    v,
                    normal: fn_,
                    v_normals: [vn, vn, vn],
                    color_idx,
                    vertex_colors: None,
                    uv,
                    texture_idx: None,
                    chip_role: ChipRole::None,
                });
            }
        }
    }
    let colors: Vec<Color> = slots.iter().map(|(a, _)| a.clone()).collect();
    let mut palette_colors: Vec<Color> = Vec::new();
    for (a, b) in slots {
        for c in [a, b] {
            if !palette_colors.iter().any(|p| p.hex == c.hex) {
                palette_colors.push(c.clone());
            }
        }
    }
    let material = card_material(sheet, &slots[0].0, &name)?;
    Ok(Part {
        name: Some(name),
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles,
            colors: colors.clone(),
            palette_colors,
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: colors[0].clone(),
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: Some(material),
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: DetailTag::Mid,
        outline: OutlineOverride::Off,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None::<Arc<crate::scene::BakedMeta>>,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::fresh(),
    })
}

/// A row of feathers along a path (`mw.feather_row`): primaries along a wing's edge, a tail fan.
/// `toward` is where the feathers point and `up` the way their faces look (see
/// [`feather_row_ex`]).
#[allow(clippy::too_many_arguments)]
pub fn feather_row(
    feather: &FeatherSpec,
    along: &CurvePath,
    count: usize,
    toward: Vec3,
    up: Vec3,
    lengths: (f64, f64),
    fan: f64,
    color: &Color,
    alpha: CardAlpha,
    seed: i64,
    name: Option<String>,
) -> Result<Part, String> {
    let opts = FeatherRowOpts { up: Some(up), on: None, lift: 0.0 };
    feather_row_ex(feather, along, count, toward, lengths, fan, color, alpha, seed, name, &opts)
}

/// Options of a feather row (slice 24b).
#[derive(Debug, Clone, Default)]
pub struct FeatherRowOpts<'a> {
    /// The way the feathers' faces look (their top side), made square to `toward`. `None`: the
    /// faces lie in the sheet the path and `toward` span, facing away from the asset's centre line.
    pub up: Option<Vec3>,
    /// Lay the row on this body: each feather follows its surface, face outward.
    pub on: Option<&'a Part>,
    /// 0 lies along the body (or the sheet), 1 stands straight off it.
    pub lift: f64,
}

/// Closest point of triangle `t` to `p` (Ericson, Real-Time Collision Detection 5.1.5).
fn closest_on_triangle(p: Vec3, t: &[Vec3; 3]) -> Vec3 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a.add(ab.scale(d1 / (d1 - d3)));
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a.add(ac.scale(d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b.add(c.sub(b).scale((d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let denom = 1.0 / (va + vb + vc);
    a.add(ab.scale(vb * denom)).add(ac.scale(vc * denom))
}

/// Closest surface point of `tris` to `p` and the outward normal there.
pub(crate) fn closest_on_surface(tris: &[Triangle], p: Vec3) -> (Vec3, Vec3) {
    let mut best = (f64::INFINITY, p, Vec3::new(0.0, 1.0, 0.0));
    for t in tris {
        let q = closest_on_triangle(p, &t.v);
        let d = q.sub(p).length_sq();
        if d < best.0 {
            best = (d, q, t.normal);
        }
    }
    let n = if best.2.length() > 1e-12 { best.2.normalize() } else { Vec3::new(0.0, 1.0, 0.0) };
    (best.1, n)
}

/// The face of a feather in a row with no `up`: square to the path and `toward`, facing away from
/// the asset's vertical centre line (up when the row lies on that line).
fn sheet_normal(tangent: Vec3, dir: Vec3, root: Vec3) -> Vec3 {
    let mut n = tangent.cross(dir);
    if n.length() < 1e-6 {
        n = any_perpendicular(dir);
    }
    let mut n = n.normalize();
    let radial = Vec3::new(root.x, 0.0, root.z);
    let flip = if radial.length() > 1e-6 { n.dot(radial) < 0.0 } else { n.y < 0.0 };
    if flip {
        n = n.scale(-1.0);
    }
    n
}

/// A row of feathers along a path (slice 24b meanings).
///
/// - `toward`: the direction every feather points, in asset axes, before `fan` and `lift`.
/// - `up` (in `opts`): the way the feathers' faces look; it turns each feather about its own
///   shaft. With `on`, faces look out of the body instead.
/// - `fan`: degrees the row spreads across, turning each feather about its face normal, from
///   `-fan/2` at the path's start to `+fan/2` at its end.
/// - `on`: the row lies on the body's surface, following its curve (`toward` taken along the
///   surface), each feather a little above the one before it; `lift` stands it off.
#[allow(clippy::too_many_arguments)]
pub fn feather_row_ex(
    feather: &FeatherSpec,
    along: &CurvePath,
    count: usize,
    toward: Vec3,
    lengths: (f64, f64),
    fan: f64,
    color: &Color,
    alpha: CardAlpha,
    seed: i64,
    name: Option<String>,
    opts: &FeatherRowOpts<'_>,
) -> Result<Part, String> {
    feather.validate()?;
    if !(2..=200).contains(&count) {
        return Err(format!("feather_row: count must be 2 to 200, got {count}"));
    }
    for (n, v) in [("lengths[0]", lengths.0), ("lengths[1]", lengths.1)] {
        if !(v.is_finite() && v > 0.0 && v <= 10.0) {
            return Err(format!("feather_row: {n} is a factor of the feather's length in (0, 10], got {v}"));
        }
    }
    if !(fan.is_finite() && fan.abs() <= 180.0) {
        return Err(format!("feather_row: fan must be between -180 and 180 degrees, got {fan}"));
    }
    if !(opts.lift.is_finite() && (0.0..=1.0).contains(&opts.lift)) {
        return Err(format!(
            "feather_row: lift must be between 0 (along the body) and 1 (straight off it), got {}",
            opts.lift
        ));
    }
    if toward.length() < 1e-9 {
        return Err("feather_row: toward must not be a zero vector".to_string());
    }
    if opts.on.is_some() && opts.up.is_some() {
        return Err("feather_row: pass up= or on=, not both (on= lays the feathers on the body, faces outward)".to_string());
    }
    let body_tris: Vec<Triangle> = match opts.on {
        Some(b) => {
            let label = b.name.clone().unwrap_or_else(|| b.kind.prefix().to_string());
            let tris = b.build_mesh(label.clone(), label.clone()).triangles;
            if tris.is_empty() {
                return Err(format!("feather_row: on= part {label:?} has no faces to lay feathers on"));
            }
            tris
        }
        None => Vec::new(),
    };
    let on = opts.on.is_some();
    let base = feather.color.clone().unwrap_or_else(|| color.clone());
    let tip = feather.tip.clone().unwrap_or_else(|| base.clone());
    let slots = vec![(base, tip)];
    let mut rng = Rng(hash2(seed as u64, 0xFEA7_0001));
    // On a body each feather bends with the surface, so it needs more rows.
    let follow = on && opts.lift < 1e-9;
    let segs = if follow { 4usize } else { 2usize };
    let d0 = toward.normalize();
    let lift_deg = opts.lift * 90.0;
    let mut cards = Vec::with_capacity(count);
    for i in 0..count {
        let f = if count == 1 { 0.0 } else { i as f64 / (count - 1) as f64 };
        let mut root = along.at(f)?;
        let tangent = along.direction(f)?.normalize();
        // Each feather lies a little above the one before it.
        let gap = 0.0015 + 0.0006 * i as f64;
        let (mut n, mut dir) = if on {
            let (q, nq) = closest_on_surface(&body_tris, root);
            root = q.add(nq.scale(gap));
            let mut d = d0.sub(nq.scale(d0.dot(nq)));
            if d.length() < 1e-3 {
                d = nq.cross(tangent);
                if d.length() < 1e-6 {
                    d = any_perpendicular(nq);
                }
            }
            (nq, d.normalize())
        } else {
            let n0 = match opts.up {
                Some(u) if u.length() > 1e-9 => {
                    let u = u.normalize();
                    let m = u.sub(d0.scale(d0.dot(u)));
                    if m.length() > 1e-3 {
                        m.normalize()
                    } else {
                        sheet_normal(tangent, d0, root)
                    }
                }
                _ => sheet_normal(tangent, d0, root),
            };
            root = root.add(n0.scale(0.0006 * i as f64));
            (n0, d0)
        };
        let turn = fan * (f - 0.5) + (rng.next() - 0.5) * 4.0;
        dir = rotate_about(dir, n, turn).normalize();
        if lift_deg > 1e-9 {
            let (s, c) = lift_deg.to_radians().sin_cos();
            let new_dir = dir.scale(c).add(n.scale(s)).normalize();
            n = n.scale(c).sub(dir.scale(s)).normalize();
            dir = new_dir;
        }
        let len = feather.length * (lengths.0 + (lengths.1 - lengths.0) * f) * (0.95 + 0.1 * rng.next());
        let side = n.cross(dir).normalize();
        let mut line = Vec::with_capacity(segs + 1);
        line.push(root);
        if follow {
            // Follow the surface: step along the body's tangent plane, then settle back onto it.
            let mut p = root;
            let mut d = dir;
            let step_len = len / segs as f64;
            for k in 1..=segs {
                let ff = k as f64 / segs as f64;
                let next = p.add(d.scale(step_len));
                let (q, nq) = closest_on_surface(&body_tris, next);
                let settled = q.add(nq.scale(gap + 0.0008 * ff));
                let step = settled.sub(p);
                if step.length() > 1e-9 {
                    // Keep the step's length; only its direction follows the surface.
                    d = step.normalize();
                }
                p = p.add(d.scale(step_len));
                let dn = d.sub(nq.scale(d.dot(nq)));
                if dn.length() > 1e-6 {
                    d = dn.normalize();
                }
                line.push(p.add(side.scale(feather.curve * len * ff * ff * 0.5)));
            }
        } else {
            for k in 1..=segs {
                let ff = k as f64 / segs as f64;
                let p = root
                    .add(dir.scale(len * ff))
                    .add(n.scale(-0.04 * len * ff * ff))
                    .add(side.scale(feather.curve * len * ff * ff * 0.5));
                line.push(p);
            }
        }
        let cell = ((rng.next() * CARD_CELLS as f64) as usize).min(CARD_CELLS - 1);
        cards.push(Card { root, normal: n, line, side, width: feather.width * (len / feather.length).sqrt(), cell });
    }
    let max_len = feather.length * lengths.0.max(lengths.1) * 1.05;
    let sheet = StrandSheet {
        kind: CardKind::Feather,
        colors: slots.iter().map(|(a, b)| [a.to_linear_rgb(), b.to_linear_rgb()]).collect(),
        seed: hash2(seed as u64, 0x5EED_FEA7),
        segments: segs as u32,
        alpha,
        chart_m: chart_metres(CardKind::Feather, max_len, feather.width),
        curve: feather.curve as f32,
    };
    let name = name.unwrap_or_else(|| "feather_row".to_string());
    let n_cards = cards.len();
    let mut part = cards_to_part(&cards, segs, &slots, sheet, name)?;
    part.detail_tag = DetailTag::Main;
    if let Some(b) = opts.on {
        part.skin_binding = crate::rig_bind::card_binding(&b.skin_binding);
    }
    crate::cards_regions::register(
        part.game.source_id,
        crate::cards_regions::CardInfo {
            source: opts.on.and_then(|b| b.name.clone()),
            kind: CardKind::Feather,
            density: 0.0,
            cards: n_cards,
            mean_length: feather.length * 0.5 * (lengths.0 + lengths.1),
            coverage: 0.0,
            part_radius: 0.0,
        },
    );
    Ok(part)
}

// ---------------------------------------------------------------------------------------------
// Recognising card meshes
// ---------------------------------------------------------------------------------------------

/// The strand sheet of a material, if it draws cards.
pub fn sheet_of(mat: &MaterialSpec) -> Option<&StrandSheet> {
    match mat.cutout {
        Some(CutoutPattern::Strands(ref s)) => Some(s),
        _ => None,
    }
}

/// The strand sheet of a part mesh, if it is made of cards.
pub fn mesh_sheet(pm: &PartMesh) -> Option<&StrandSheet> {
    pm.materials.iter().find_map(sheet_of)
}

pub fn is_card_mesh(pm: &PartMesh) -> bool {
    mesh_sheet(pm).is_some()
}

/// True for a card mesh turned into tufts (toon, flat): no material, every triangle with vertex
/// colours and zero UVs (no other part is made that way).
pub fn is_tuft_mesh(pm: &PartMesh) -> bool {
    pm.part_kind == PartKind::Merged
        && pm.materials.is_empty()
        && !pm.triangles.is_empty()
        && pm.triangles.iter().all(|t| t.vertex_colors.is_some() && t.uv == [[0.0, 0.0]; 3])
}

/// Number of cards in a card mesh.
pub fn card_count(pm: &PartMesh) -> usize {
    match mesh_sheet(pm) {
        Some(s) => pm.triangles.len() / (2 * s.segments.max(1) as usize),
        None => 0,
    }
}

// ---------------------------------------------------------------------------------------------
// The strand picture
// ---------------------------------------------------------------------------------------------

/// One texel of a card chart.
#[derive(Debug, Clone, Copy)]
pub struct StrandTexel {
    pub alpha: f32,
    /// Linear RGB.
    pub color: [f32; 3],
    pub roughness: f32,
    /// Tangent-space normal (u across the card, v along it).
    pub normal: [f32; 3],
    pub ao: f32,
}

/// Cell and in-cell coordinates of a chart texel: `cu` across (0..1), `cv` root (0) to tip (1).
fn cell_coords(nu: f64, nv_up: f64) -> (usize, f64, f64) {
    let nv = 1.0 - nv_up;
    let fx = (nu * CARD_GRID_COLS as f64).clamp(0.0, CARD_GRID_COLS as f64 - 1e-9);
    let fy = (nv * CARD_GRID_ROWS as f64).clamp(0.0, CARD_GRID_ROWS as f64 - 1e-9);
    let col = fx.floor() as usize;
    let row = fy.floor() as usize;
    let cw = 1.0 - 2.0 * CELL_PAD;
    let chh = 1.0 - CELL_PAD;
    let cu = ((fx - col as f64) - CELL_PAD) / cw;
    let cv = ((fy - row as f64) - CELL_PAD * 0.5) / chh;
    (row * CARD_GRID_COLS + col, cu, cv)
}

impl StrandSheet {
    /// Evaluate the card picture at chart coordinates (`nv_up` 1 at the chart's first row's
    /// start, as the bakers pass it). `painted` draws fewer, broader strokes.
    pub fn texel(&self, nu: f64, nv_up: f64, painted: bool) -> StrandTexel {
        let (cell, cu, cv) = cell_coords(nu, nv_up);
        let slot = self.color_of_cell(cell);
        let [root_c, tip_c] = self.colors.get(slot).copied().unwrap_or([[0.5; 3]; 2]);
        if !(0.0..=1.0).contains(&cu) || !(0.0..=1.0).contains(&cv) {
            return StrandTexel { alpha: 0.0, color: root_c, roughness: 0.7, normal: [0.0, 0.0, 1.0], ao: 1.0 };
        }
        let h = hash2(self.seed, cell as u64 + 1);
        match self.kind {
            CardKind::Feather => self.feather_texel(h, cu, cv, root_c, tip_c, painted),
            CardKind::Fur | CardKind::Hair => self.fur_texel(h, cu, cv, root_c, tip_c, painted),
        }
    }

    fn fur_texel(&self, h: u64, cu: f64, cv: f64, root_c: [f32; 3], tip_c: [f32; 3], painted: bool) -> StrandTexel {
        let hair = self.kind == CardKind::Hair;
        // Slice 24b: realistic fur draws twice the strands, finer, so a coat reads as fur at sheet
        // size rather than as coarse flecks.
        let fine = !hair && !painted;
        let n_strands: u64 = match (hair, painted) {
            (false, false) => 16,
            (true, false) => 15,
            (false, true) => 4,
            (true, true) => 6,
        };
        let converge = if hair { 0.8 } else { 0.5 };
        let aa = if painted { 0.035 } else if fine { 0.016 } else { 0.022 };
        let mut alpha = 0.0_f64;
        let mut best: Option<(f64, f64, f64, f64)> = None; // (coverage, signed d/hw, t, brightness)
        for i in 0..n_strands {
            let hi = hash2(h, i);
            let x0 = (i as f64 + 0.5 + (unit(hi) - 0.5) * 0.7) / n_strands as f64;
            let len = if hair {
                0.85 + 0.15 * unit(hi >> 7)
            } else if fine {
                0.55 + 0.45 * unit(hi >> 7)
            } else {
                0.62 + 0.38 * unit(hi >> 7)
            };
            if cv > len {
                continue;
            }
            let t = cv / len;
            let conv_x = 0.5 + (x0 - 0.5) * converge;
            let sway = (unit(hi >> 13) - 0.5) * 0.08;
            let x = x0 + (conv_x - x0) * t.powf(1.3) + sway * (t * std::f64::consts::PI * 0.9).sin();
            let w_root = if painted {
                0.75
            } else if fine {
                0.42 + 0.3 * unit(hi >> 19)
            } else {
                0.45 + 0.4 * unit(hi >> 19)
            } / n_strands as f64;
            let hw = w_root * (1.0 - t).max(0.0).powf(if hair { 0.35 } else { 0.65 }) + 0.004;
            let d = cu - x;
            let cov = ((hw - d.abs()) / aa + 0.5).clamp(0.0, 1.0);
            if cov > 0.0 {
                let bright = if fine { 0.94 + 0.1 * unit(hi >> 29) } else { 0.86 + 0.26 * unit(hi >> 29) };
                if best.map_or(true, |b| cov > b.0 || (cov == b.0 && d.abs() / hw < b.1.abs())) {
                    best = Some((cov, (d / hw).clamp(-1.0, 1.0), t, bright));
                }
                alpha = alpha.max(cov);
            }
        }
        // A solid base so the card meets the skin without a gap.
        let base = 1.0 - smoothstep(0.03, 0.12, cv);
        alpha = alpha.max(base);
        let (s_d, s_bright) = best.map_or((0.0, 1.0), |b| (b.1, b.3));
        // Realistic fur: the tip colour comes late and softly, so tips do not read as pale specks.
        let tip_t = if fine { 0.75 * smoothstep(0.6, 1.0, cv) } else { smoothstep(0.5, 0.95, cv) } as f32;
        let mut col = lerp3(root_c, tip_c, tip_t);
        let shadow = if fine { 0.8 + 0.2 * smoothstep(0.0, 0.4, cv) } else { 0.68 + 0.32 * smoothstep(0.0, 0.4, cv) } as f32;
        let edge = if fine { 0.9 + 0.1 * (1.0 - s_d * s_d) } else { 0.82 + 0.18 * (1.0 - s_d * s_d) } as f32;
        let mut k = shadow * edge * s_bright as f32;
        if painted {
            // Three painted value steps instead of a smooth ramp.
            k = if k < 0.72 { 0.7 } else if k < 0.93 { 0.88 } else { 1.04 };
        }
        for c in &mut col {
            *c = (*c * k).clamp(0.0, 1.0);
        }
        let nx = (s_d * 0.75) as f32;
        let nz = (1.0 - nx * nx).max(0.05).sqrt();
        StrandTexel {
            alpha: alpha as f32,
            color: col,
            roughness: if hair { 0.42 } else { 0.62 },
            normal: [nx, 0.0, nz],
            ao: (0.55 + 0.45 * smoothstep(0.0, 0.5, cv)) as f32,
        }
    }

    fn feather_texel(&self, h: u64, cu: f64, cv: f64, root_c: [f32; 3], tip_c: [f32; 3], painted: bool) -> StrandTexel {
        let curve = self.curve as f64;
        let shaft_x = 0.5 + curve * 0.6 * cv * cv;
        let d = cu - shaft_x;
        // Vane outline: rounded at the tip, narrow at the quill; the outer vane narrower.
        let t = (cv / 0.94).clamp(0.0, 1.0);
        let profile = (std::f64::consts::PI * t.powf(0.75)).sin().max(0.0).powf(0.6);
        let side_w = if d < 0.0 { 0.47 } else { 0.36 };
        let mut hw = side_w * profile;
        if cv < 0.1 {
            hw *= smoothstep(0.0, 0.1, cv) * 0.7 + 0.3;
        }
        // Splits between barbs.
        let mut split = 1.0;
        for s in 0..3_u64 {
            let hs = hash2(h, 100 + s);
            let at = 0.3 + 0.6 * unit(hs);
            let side = if unit(hs >> 9) < 0.5 { -1.0 } else { 1.0 };
            if d * side > 0.0 {
                let barb_v = cv - (d.abs() * 0.55);
                let dist = (barb_v - at).abs();
                if dist < 0.012 && d.abs() > 0.08 {
                    split = 0.0;
                }
            }
        }
        let aa = if painted { 0.03 } else { 0.015 };
        let mut alpha = ((hw - d.abs()) / aa + 0.5).clamp(0.0, 1.0) * split;
        let shaft_w = 0.018 * (1.0 - 0.7 * cv);
        let on_shaft = d.abs() < shaft_w && cv < 0.97;
        if on_shaft {
            alpha = 1.0;
        }
        if cv > 0.985 {
            alpha = 0.0;
        }
        let mut col = lerp3(root_c, tip_c, smoothstep(0.35, 0.95, cv) as f32);
        // Barbs: fine diagonal lines, darker near the shaft and at the edge.
        let barb = 0.5 + 0.5 * ((cv * 70.0 - d.abs() * 38.0) * std::f64::consts::TAU / 2.0).sin();
        let mut k = 0.9 + 0.1 * barb as f32;
        if painted {
            k = if barb > 0.5 { 1.0 } else { 0.9 };
        }
        k *= (0.82 + 0.18 * (d.abs() / hw.max(1e-3)).min(1.0)) as f32;
        if on_shaft {
            k = 1.18;
        }
        let downy = 1.0 - smoothstep(0.02, 0.14, cv);
        k *= (1.0 - 0.25 * downy) as f32;
        for c in &mut col {
            *c = (*c * k).clamp(0.0, 1.0);
        }
        let nx = if on_shaft { (d / shaft_w * 0.6) as f32 } else { (d.signum() * 0.18) as f32 };
        let nz = (1.0 - nx * nx).max(0.05).sqrt();
        StrandTexel {
            alpha: alpha as f32,
            color: col,
            roughness: 0.55,
            normal: [nx, 0.0, nz],
            ao: (0.75 + 0.25 * smoothstep(0.0, 0.3, cv)) as f32,
        }
    }

    /// Alpha in `[0, 255]` (graded at strand edges).
    pub fn alpha_u8(&self, nu: f64, nv_up: f64, painted: bool) -> u8 {
        (self.texel(nu, nv_up, painted).alpha * 255.0).round().clamp(0.0, 255.0) as u8
    }
}

/// Chart-normalised `(nu, nv_up)` of a texel at barycentric `b` of `tri` in `chart`.
pub fn chart_nuv(chart: &crate::atlas::PackedChart, tri: &Triangle, b: [f32; 3]) -> (f64, f64) {
    let u = tri.uv[0][0] * b[0] as f64 + tri.uv[1][0] * b[1] as f64 + tri.uv[2][0] * b[2] as f64;
    let v = tri.uv[0][1] * b[0] as f64 + tri.uv[1][1] * b[1] as f64 + tri.uv[2][1] * b[2] as f64;
    let u_span = (chart.u_max - chart.u_min).max(1e-6);
    let v_span = (chart.v_max - chart.v_min).max(1e-6);
    let nu = ((u - chart.u_min) / u_span).clamp(0.0, 1.0);
    let nv_up = 1.0 - ((v - chart.v_min) / v_span).clamp(0.0, 1.0);
    (nu, nv_up)
}

/// Realistic bake: replace a texel's material sample by the strand picture. Returns the
/// micro-occlusion to store.
pub fn shade_pbr_sample(sheet: &StrandSheet, nu: f64, nv_up: f64, sample: &mut PbrSample, micro_ao: f32) -> f32 {
    let t = sheet.texel(nu, nv_up, false);
    sample.base_color = t.color;
    sample.roughness = t.roughness;
    sample.metalness = 0.0;
    sample.micro_normal = t.normal;
    (micro_ao.min(1.0) * t.ao).clamp(0.0, 1.0)
}

/// Painted bake: scale the painted, lit colour (sRGB) of the card material's base colour to the
/// strand picture's colour.
pub fn shade_painted_srgb(sheet: &StrandSheet, nu: f64, nv_up: f64, srgb: &mut [f32; 3]) {
    // The same for every card in the cell (not lit from one card's place): painted strokes in
    // value steps, warm where light and cool where in shadow, as a painter would.
    let t = sheet.texel(nu, nv_up, true);
    let (_, _, cv) = cell_coords(nu, nv_up);
    let light = smoothstep(0.15, 0.85, cv) as f32;
    let warm = [1.0 + 0.06 * light - 0.05 * (1.0 - light), 1.0, 1.0 - 0.07 * light + 0.06 * (1.0 - light)];
    for ch in 0..3 {
        let s = crate::math::linear_to_srgb(t.color[ch].clamp(0.0, 1.0)) * (0.92 + 0.14 * light);
        srgb[ch] = (s * warm[ch]).clamp(0.0, 1.0);
    }
}

// ---------------------------------------------------------------------------------------------
// The atlas
// ---------------------------------------------------------------------------------------------

/// Triangles of a card mesh that paint its whole chart: the first card in each cell (all cards in
/// a cell share its texels, so the bakers need draw only these).
pub fn template_triangles(pm: &PartMesh) -> Vec<usize> {
    let Some(sheet) = mesh_sheet(pm) else {
        return (0..pm.triangles.len()).collect();
    };
    let per = 2 * sheet.segments.max(1) as usize;
    let mut seen = [false; CARD_CELLS];
    let mut out = Vec::new();
    for (ci, chunk) in pm.triangles.chunks(per).enumerate() {
        let Some(t0) = chunk.first() else { continue };
        let u = (t0.uv[0][0] + t0.uv[1][0] + t0.uv[2][0]) / 3.0;
        let v = (t0.uv[0][1] + t0.uv[1][1] + t0.uv[2][1]) / 3.0;
        let col = ((u * CARD_GRID_COLS as f64).floor() as usize).min(CARD_GRID_COLS - 1);
        let row = ((v * CARD_GRID_ROWS as f64).floor() as usize).min(CARD_GRID_ROWS - 1);
        let cell = row * CARD_GRID_COLS + col;
        if !seen[cell] {
            seen[cell] = true;
            out.extend(ci * per..(ci * per + chunk.len()));
        }
        if seen.iter().all(|s| *s) {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Toon and flat: tufts
// ---------------------------------------------------------------------------------------------

/// Replace a card mesh's cards by a few large closed tufts with root-to-tip vertex colours and no
/// alpha (toon and flat draw no textures). Returns false when `pm` holds no cards.
pub fn tufts_for_mesh(pm: &mut PartMesh) -> bool {
    let Some(sheet) = mesh_sheet(pm).cloned() else {
        return false;
    };
    let segs = sheet.segments.max(1) as usize;
    let per = 2 * segs;
    let every = sheet.kind.cards_per_tuft();
    let widen = match sheet.kind {
        CardKind::Feather => 1.0,
        CardKind::Fur => crate::cards_tufts::FUR_WIDEN,
        CardKind::Hair => crate::cards_tufts::HAIR_WIDEN,
    };
    let mut out: Vec<Triangle> = Vec::new();
    let mut out_joints: Vec<[[u16; 4]; 3]> = Vec::new();
    let mut out_weights: Vec<[[f32; 4]; 3]> = Vec::new();
    let n_cards = pm.triangles.len() / per;
    // Slice 24b: fur and hair clumps skip cards much shorter than the coat's mean (a face's
    // short fur), which would draw as warts rather than locks.
    let min_len = if sheet.kind == CardKind::Feather {
        0.0
    } else {
        crate::cards_tufts::SHORT_SKIP * crate::cards_tufts::mean_card_length(&pm.triangles, per, |c| card_rows(c, segs))
    };
    for ci in (0..n_cards).step_by(every) {
        let chunk = &pm.triangles[ci * per..(ci + 1) * per];
        let Some(rows) = card_rows(chunk, segs) else { continue };
        if min_len > 0.0 && crate::cards_tufts::rows_length(&rows) < min_len {
            continue;
        }
        let u_mid = chunk[0].uv.iter().map(|uv| uv[0]).sum::<f64>() / 3.0;
        let v_mid = chunk[0].uv.iter().map(|uv| uv[1]).sum::<f64>() / 3.0;
        let col = ((u_mid * CARD_GRID_COLS as f64).floor() as usize).min(CARD_GRID_COLS - 1);
        let row = ((v_mid * CARD_GRID_ROWS as f64).floor() as usize).min(CARD_GRID_ROWS - 1);
        let slot = sheet.color_of_cell(row * CARD_GRID_COLS + col);
        let [root_c, tip_c] = sheet.colors.get(slot).copied().unwrap_or([[0.5; 3]; 2]);
        let before = out.len();
        if sheet.kind == CardKind::Feather {
            crate::cards_tufts::feather_slab(&rows, root_c, tip_c, pm.triangles[ci * per].color_idx, &mut out);
        } else {
            crate::cards_tufts::clump_from_rows(&rows, widen, root_c, tip_c, pm.triangles[ci * per].color_idx, &mut out);
        }
        if let Some(sd) = pm.skin_data.as_ref() {
            // The whole tuft takes the weights of its card's root.
            let (j, w) = root_weights(chunk, &sd.tri_joints[ci * per..(ci + 1) * per], &sd.tri_weights[ci * per..(ci + 1) * per]);
            for _ in before..out.len() {
                out_joints.push([j; 3]);
                out_weights.push([w; 3]);
            }
        }
    }
    if out.is_empty() {
        return false;
    }
    if let Some(sd) = pm.skin_data.as_mut() {
        sd.tri_joints = out_joints;
        sd.tri_weights = out_weights;
    }
    pm.triangles = out;
    // Tufts are closed solids: in toon they take the part's outline like any other part.
    pm.outline = OutlineOverride::Inherit;
    pm.materials.clear();
    pm.tri_material.clear();
    pm.is_smooth = true;
    pm.crease_deg = 70.0;
    let pts: Vec<Vec3> = pm.triangles.iter().flat_map(|t| t.v).collect();
    pm.bounds = crate::math::Aabb::from_points(&pts);
    true
}

/// Left and right points of every row of one card, from its UVs (robust to mirrored winding).
fn card_rows(chunk: &[Triangle], segs: usize) -> Option<Vec<(Vec3, Vec3)>> {
    let mut rows: Vec<(Option<Vec3>, Option<Vec3>)> = vec![(None, None); segs + 1];
    let (mut umin, mut umax, mut vmin, mut vmax) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for t in chunk {
        for uv in &t.uv {
            umin = umin.min(uv[0]);
            umax = umax.max(uv[0]);
            vmin = vmin.min(uv[1]);
            vmax = vmax.max(uv[1]);
        }
    }
    if umax - umin < 1e-9 || vmax - vmin < 1e-9 {
        return None;
    }
    let umid = 0.5 * (umin + umax);
    for t in chunk {
        for k in 0..3 {
            let r = (((t.uv[k][1] - vmin) / (vmax - vmin)) * segs as f64).round() as usize;
            let r = r.min(segs);
            if t.uv[k][0] < umid {
                rows[r].0 = Some(t.v[k]);
            } else {
                rows[r].1 = Some(t.v[k]);
            }
        }
    }
    rows.into_iter().map(|(l, r)| Some((l?, r?))).collect()
}

/// Joints and weights of a card's root (the vertex with the smallest in-cell v).
fn root_weights(chunk: &[Triangle], joints: &[[[u16; 4]; 3]], weights: &[[[f32; 4]; 3]]) -> ([u16; 4], [f32; 4]) {
    let mut best = (f64::INFINITY, 0usize, 0usize);
    for (ti, t) in chunk.iter().enumerate() {
        for k in 0..3 {
            if t.uv[k][1] < best.0 {
                best = (t.uv[k][1], ti, k);
            }
        }
    }
    (joints[best.1][best.2], weights[best.1][best.2])
}

/// Every vertex of a card takes the skin weights of the card's root, so cards move rigidly with
/// the surface point they grow from (weights from the surface, not from where the tip floats).
pub fn pin_card_weights(meshes: &mut [PartMesh]) {
    for pm in meshes.iter_mut() {
        let Some(sheet) = mesh_sheet(pm) else { continue };
        let per = 2 * sheet.segments.max(1) as usize;
        let n = pm.triangles.len();
        let Some(sd) = pm.skin_data.as_mut() else { continue };
        if sd.tri_joints.len() != n || sd.tri_weights.len() != n {
            continue;
        }
        let mut start = 0;
        while start + per <= n {
            let (j, w) = root_weights(&pm.triangles[start..start + per], &sd.tri_joints[start..start + per], &sd.tri_weights[start..start + per]);
            for ti in start..start + per {
                sd.tri_joints[ti] = [j; 3];
                sd.tri_weights[ti] = [w; 3];
            }
            start += per;
        }
    }
}

/// Toon and flat: every card mesh of a scene's meshes becomes tufts.
pub fn tufts_in_meshes(meshes: &mut [PartMesh]) -> usize {
    let mut n = 0;
    for pm in meshes.iter_mut() {
        if tufts_for_mesh(pm) {
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------------------------------------
// Neutral: the card mask
// ---------------------------------------------------------------------------------------------

/// `style="neutral"` glTF: give each card part's material its strand alpha mask (`MASK`,
/// `doubleSided`, a grey-and-white `baseColorTexture` with the alpha) so cards read as strands in
/// any viewer. Card UVs are already the chart's `[0, 1]^2` in the neutral export.
#[allow(clippy::too_many_arguments)]
pub fn attach_neutral_card_masks(
    meshes: &[PartMesh],
    materials: &mut [serde_json::Value],
    textures: &mut Vec<serde_json::Value>,
    images: &mut Vec<serde_json::Value>,
    samplers: &mut Vec<serde_json::Value>,
    buffer_views: &mut Vec<serde_json::Value>,
    bin: &mut Vec<u8>,
) {
    use serde_json::json;
    for pm in meshes {
        let Some(sheet) = mesh_sheet(pm) else { continue };
        let Some(name) = pm.materials.first().and_then(|m| m.name.clone()) else { continue };
        let Some(mat) = materials
            .iter_mut()
            .find(|m| m.get("name").and_then(|n| n.as_str()) == Some(name.as_str()) && m.get("alphaMode").is_none())
        else {
            continue;
        };
        let Ok(png) = neutral_mask_png(sheet, 256) else { continue };
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(&png);
        let bv = buffer_views.len();
        buffer_views.push(json!({ "buffer": 0, "byteOffset": off, "byteLength": png.len() }));
        let img = images.len();
        images.push(json!({ "name": format!("{name}_mask"), "bufferView": bv, "mimeType": "image/png" }));
        let smp = samplers.len();
        // LINEAR / LINEAR_MIPMAP_LINEAR, clamped: each strand cell is padded inside the chart.
        samplers.push(json!({ "magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071 }));
        let tex = textures.len();
        textures.push(json!({ "source": img, "sampler": smp }));
        if let Some(obj) = mat.as_object_mut() {
            obj.insert("alphaMode".to_string(), json!("MASK"));
            obj.insert("alphaCutoff".to_string(), json!(0.5_f32));
            obj.insert("doubleSided".to_string(), json!(true));
            if let Some(pbr) = obj.get_mut("pbrMetallicRoughness").and_then(|p| p.as_object_mut()) {
                pbr.insert("baseColorTexture".to_string(), json!({ "index": tex }));
            }
        }
    }
}

/// A white RGBA PNG holding the cards' alpha (the chart's `[0, 1]^2`), for `style="neutral"`.
pub fn neutral_mask_png(sheet: &StrandSheet, size: u32) -> Result<Vec<u8>, String> {
    let s = size as usize;
    let mut rgb = vec![255u8; s * s * 3];
    let mut alpha = vec![0u8; s * s];
    for y in 0..s {
        // glTF V runs top to bottom: image row y is v = (y + 0.5) / s.
        let v = (y as f64 + 0.5) / s as f64;
        for x in 0..s {
            let u = (x as f64 + 0.5) / s as f64;
            alpha[y * s + x] = sheet.alpha_u8(u, 1.0 - v, false);
        }
    }
    // Grey strand shading in RGB so a viewer without the game's shader still reads strands.
    for y in 0..s {
        let v = (y as f64 + 0.5) / s as f64;
        for x in 0..s {
            let u = (x as f64 + 0.5) / s as f64;
            let t = sheet.texel(u, 1.0 - v, false);
            let base = sheet.colors.first().map(|c| c[0]).unwrap_or([0.5; 3]);
            let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let k = (lum(t.color) / lum(base).max(0.02)).clamp(0.0, 1.0);
            let g = (k * 255.0).round() as u8;
            let i = (y * s + x) * 3;
            rgb[i] = g;
            rgb[i + 1] = g;
            rgb[i + 2] = g;
        }
    }
    crate::transparent::encode_rgba8_png(size, size, &rgb, &alpha)
}

// ---------------------------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------------------------

/// `report.json` `"cards"`: one entry per card part.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct CardPartReport {
    pub part: String,
    pub kind: String,
    pub cards: usize,
    pub triangles: usize,
    /// How the cards are drawn in this style: "cards" (alpha), or "tufts" (toon, flat).
    pub drawn_as: String,
    pub alpha: String,
    /// Mean and longest card length (metres).
    pub mean_length: f64,
    pub max_length: f64,
}

/// Card summaries for `report.json`: card meshes of the scene, and card parts of the asset that
/// this style drew as tufts (toon, flat).
pub fn card_reports_for_scene(asset: &crate::scene::Asset, scene: &crate::scene::SceneMesh) -> Vec<CardPartReport> {
    let mut out = card_reports(&scene.meshes);
    if out.len() == asset.parts.iter().filter(|p| p.material.as_ref().is_some_and(|m| sheet_of(m).is_some())).count() {
        return out;
    }
    for part in &asset.parts {
        if !part.material.as_ref().is_some_and(|m| sheet_of(m).is_some()) {
            continue;
        }
        let Some(name) = part.name.clone() else { continue };
        if out.iter().any(|r| r.part == name) {
            continue;
        }
        let Some(pm) = scene.meshes.iter().find(|m| m.name == name) else { continue };
        let mut card_pm = part.build_mesh(name.clone(), name.clone());
        card_pm.materials = part.material.iter().cloned().collect();
        if let Some(mut r) = card_reports(std::slice::from_ref(&card_pm)).pop() {
            r.drawn_as = "tufts".to_string();
            r.triangles = pm.triangles.len();
            out.push(r);
        }
    }
    out
}

/// Card summaries of a scene's card meshes.
pub fn card_reports(meshes: &[PartMesh]) -> Vec<CardPartReport> {
    let mut out = Vec::new();
    for pm in meshes {
        let Some(sheet) = mesh_sheet(pm) else { continue };
        let segs = sheet.segments.max(1) as usize;
        let per = 2 * segs;
        let mut sum = 0.0;
        let mut max_l: f64 = 0.0;
        let mut n = 0usize;
        for chunk in pm.triangles.chunks(per) {
            if chunk.len() < per {
                continue;
            }
            if let Some(rows) = card_rows(chunk, segs) {
                let l: f64 = rows
                    .windows(2)
                    .map(|w| w[1].0.add(w[1].1).scale(0.5).sub(w[0].0.add(w[0].1).scale(0.5)).length())
                    .sum();
                sum += l;
                max_l = max_l.max(l);
                n += 1;
            }
        }
        out.push(CardPartReport {
            part: pm.name.clone(),
            kind: sheet.kind.as_str().to_string(),
            cards: pm.triangles.len() / per,
            triangles: pm.triangles.len(),
            drawn_as: "cards".to_string(),
            alpha: sheet.alpha.as_str().to_string(),
            mean_length: crate::math::round4(if n > 0 { sum / n as f64 } else { 0.0 }),
            max_length: crate::math::round4(max_l),
        });
    }
    out
}
