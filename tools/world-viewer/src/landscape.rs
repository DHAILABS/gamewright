//! Indexed terrain with a following camera and a directional player marker.
use crate::waiting::Progress;
use crate::renderer::{COLOR, DEPTH, Multisample, Renderer, SIZE, landscape_cache::{Later, Wait}};
use glam::{Mat4, Vec3};
use wgpu::{self as w, util::DeviceExt};
mod bind_pose;
mod camera;
mod model_cache;
pub(crate) mod environment;
mod colour;
mod ground_shader;
mod open_land;
mod closed_room;
pub(crate) mod cheaper;
pub mod cells;
pub use cells::CullStats;
pub use camera::{Lens, Ray, Rig};
pub mod assembly;
pub mod detail;
pub mod crowd;
pub mod crown;
mod cuts;
mod daylight;
pub(crate) mod ribbons;
pub(crate) mod cracks;
pub(crate) mod decals;
pub mod surface;
pub mod bake;
pub mod terrain;
mod grid;
mod foliage;
mod scatter;
mod skin_bounds;
pub(crate) mod still;
pub(crate) mod shelf;
mod stretch;
pub(crate) use stretch::Stretch;
mod demand;
mod figure_versions;

/// Build the same CPU product as paint_skin, without creating any device objects.
#[cfg(feature = "import-cache")]
pub fn prepare_figure(skin: &gw_assets::skin::Skin, dir: &std::path::Path) {
    if skin_is_textured(skin) {
        let _ = figure_versions::Versions::cached(skin, Some(dir));
    }
}
pub(crate) mod change;
pub(crate) mod lighter;
// Only internal numeric keys (placements, cells, mesh ids). Names and other
// external input keep the standard randomised hash.
pub(crate) type FastMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<lighter::Quick>>;
pub(crate) type FastSet<K> = std::collections::HashSet<K, std::hash::BuildHasherDefault<lighter::Quick>>;
mod skin_upload;
pub use skin_upload::SkinUpload;
pub use demand::JointMap;
pub use scatter::Scatter;
pub(crate) use scatter::{Filled, RuleBatches, Slot};
pub use foliage::Breeze;
pub use lighter::{Versions, bring_versions, keep_versions};
mod inspect;
mod interior;
mod probe;
mod progressive;
mod receivers;
mod kept_shadows;
pub(crate) mod patches;
pub(crate) mod soft;
mod marks;
pub(crate) mod machines;
pub use cuts::{RoofCut, Window};
pub use inspect::PixelHit;
pub use interior::{Fog, Interior, InteriorCover};
pub use probe::Sample;
pub use progressive::Progressive;
pub(crate) mod canvas;
mod tiles;
pub(crate) mod zone;
pub(crate) mod relief;
pub(crate) mod haze;
pub(crate) mod visibility;
pub use visibility::TiledUpload;
pub(crate) mod rock;

struct TerrainPage {
    vertices: w::Buffer,
    indices: w::Buffer,
    tiles: Vec<zone::Tile>,
    targets: w::Buffer,
}
pub use canvas::Canvas;
/// Camera block: 68 floats of view state, then the packed lights.
/// Bytes between one cube face's view matrix and the next: the most any GPU asks for.
const FACE_STEP: usize = 256;
/// Texels along each side of a light's six shadow maps.
const LAMP_MAP: u32 = 512;
/// Far sun shadow maps beyond the 24 m near map.
pub(crate) const FAR_CASCADES: usize = 2;
const SUN_SIDE: u32 = 2048;
/// The camera block: 68 floats of view and light, 16 for an interior, 8 for the
/// light grid, then the lights, palette and far sun cascades.
const LIGHTS_AT: usize = 92;
const PALETTE_AT: usize = LIGHTS_AT + crate::lights::FLOATS;
const SHADOWS_AT: usize = PALETTE_AT + crate::palette::FLOATS;
const CUTS_AT: usize = SHADOWS_AT + 40;
const COVER_AT: usize = CUTS_AT + cuts::FLOATS;
const STAMPS_AT: usize = COVER_AT + 8;
const SURFACE_AT:usize=STAMPS_AT + crate::vfx::decal::FLOATS;
const PROBES_AT:usize=SURFACE_AT+36;
const BREEZE_AT:usize=PROBES_AT+28*surface::EXTRA_PROBES;
const SKY_AT:usize=BREEZE_AT+12;
const TILE_TINTS_AT: usize = SKY_AT + 20;
const RECTS_AT: usize = TILE_TINTS_AT + 6 * 4;
const CAPTURES_AT: usize = RECTS_AT + crate::lights::RECT_FLOATS;
const BANKS_AT: usize = CAPTURES_AT + bake::FLOATS;
const CHURN_AT: usize = BANKS_AT + 5 * 8;
const RIPPLES_AT: usize = CHURN_AT + 20;
const ROCK_AT: usize = RIPPLES_AT + 36;
const OUTDOOR_AT: usize = ROCK_AT + 4;
const UNIFORMS: usize = OUTDOOR_AT + environment::FLOATS;
const _: () = assert!(UNIFORMS * 4 <= 16384);
/// The light functions come first so scene shaders can call them.
pub(crate) fn shader() -> w::ShaderModuleDescriptor<'static> {
    shader_with(&environment::OFF)
}
fn shader_with(off: &environment::Disabled) -> w::ShaderModuleDescriptor<'static> {
    let source = cheaper::specialize(ground_shader::active().assemble(&shader_template()));
    w::ShaderModuleDescriptor {
        label: Some("landscape"),
        source: w::ShaderSource::Wgsl(off.specialize(source.into())),
    }
}
fn shader_template() -> std::borrow::Cow<'static,str> {
    match std::env::var_os("GW_SHADER_DIR") {
            // For measuring shader changes without a rebuild.
            Some(dir) => ["lights.wgsl", "ripples.wgsl", "landscape/environment.wgsl", "landscape.wgsl", "landscape/machines.wgsl", "landscape/colour.wgsl", "landscape/rock.wgsl", "landscape/relief.wgsl", "landscape/scatter/plant.wgsl", "lights/rect.wgsl", "vfx/material.wgsl", "vfx/decal.wgsl"]
                .iter()
                .map(|f| std::fs::read_to_string(std::path::Path::new(&dir).join(f)).unwrap_or_else(|e| panic!("GW_SHADER_DIR {f}: {e}")))
                .collect::<String>()
                .into(),
            None => concat!(
                include_str!("lights.wgsl"),
                include_str!("ripples.wgsl"),
                include_str!("landscape/environment.wgsl"),
                include_str!("landscape.wgsl"),
                include_str!("landscape/machines.wgsl"),
                include_str!("landscape/colour.wgsl"),
                include_str!("landscape/rock.wgsl"),
                include_str!("landscape/relief.wgsl"),
                include_str!("landscape/scatter/plant.wgsl"),
                include_str!("lights/rect.wgsl"),
                include_str!("vfx/material.wgsl"),
                include_str!("vfx/decal.wgsl")
            )
            .into(),
    }
}
struct StandIn {
    fade: f32,
    batch: Batch,
    below_pixels: f32,
    /// By the size of its triangles, if that is known.
    handover: Option<lighter::Handover>,
}
/// Numbers of one instance as the programs read it: the transform, the cut flag,
/// the tint and the share of the people's extra light.
pub(crate) const ROW: usize = 18;

/// Placement mask for a caster omitted from camera passes. Also accepted by Crowd.
pub const SHADOW_ONLY: f32 = 2.;

pub(crate) type RangeView = (Vec3, f32, f32, bool, u64);

pub struct Batch {
    /// The share of `environment.people`'s extra light that every instance gets: 1 for
    /// people and foes, a plan's `own_light` for its models, 0 for all else. -1 for the land
    /// itself seen from afar, which takes the open ground's paint (`Landscape::open_ground`).
    pub own_light: f32,
    /// Cheap opaque lighting for distant props. Blended sections and shader
    /// graphs keep their authored shading. Independent of shadow casting.
    pub scenery: bool,
    /// Applies to all sun cascades including stand-ins, not local lights.
    pub casts_sun_shadow: bool,
    pub source: Option<String>,
    mesh: Stretch,
    indices: Option<Stretch>,
    /// The indices only join equal corners of a rigid model.
    joined: bool,
    count: u32,
    /// Position, then scales, yaw and zeros, or the three axes of a full transform.
    instances: Vec<[f32; 12]>,
    /// Changes with every placing that moves an instance.
    placed: u64,
    pub(crate) range_at: Option<RangeView>,
    spinning: bool,
    /// Its vertices bend in the wind.
    sways: bool,
    groups: std::sync::OnceLock<Vec<Group>>,
    tints: Vec<[f32; 3]>, // Empty for ordinary white placements.
    /// Glow dimming, 0 to 1, or negative for an explicit heat colour. Empty for neither.
    dimmed: Vec<f32>,
    radius: Option<f32>,
    pose: Option<std::sync::Arc<skin_bounds::Pose>>,
    /// What the game set among the level's own things for this frame. It walks about, so the boxes that
    /// say what of the level was hidden some frames ago say nothing of it: depth alone hides it.
    pub(crate) guest: bool,
    demand: Option<std::sync::Arc<demand::Deform>>,
    /// Screen-door coverage for level creatures during a change of mesh.
    masks: Vec<f32>,
    pub(crate) coverage: Vec<f32>,
    pub(crate) haze_scale: Vec<f32>,
    changes: change::Changes,
    // Animated levels update this when the pose is sampled. It is not
    // the static radius used to select a stand-in.
    pose_sphere: Option<(Vec3,f32)>,
    pub(crate) hiding: detail::Hiding,
    pub(crate) cells: Option<Box<cells::Cells>>,
    vertices: u32,
    painted: Option<crate::paint::Painted>,
    /// A normal per vertex, for a batch shaded by them and not by its faces.
    normals: Option<Stretch>,
    /// Lower-detail meshes for small instances, in falling order of `below_pixels`.
    stand_ins: Vec<StandIn>,
    /// Set for a thing that never moves and lies in buffers with others.
    still: Option<still::Still>,
    /// Set for one whose buffers come and go.
    kept: Option<shelf::Kept>,
}
impl Batch {
    /// Disable pose bounds for a custom shader that displaces vertices
    /// outside the skinned mesh. Also useful for reference captures.
    pub fn disable_pose_culling(&mut self) {
        self.pose = None;
    }

    /// Authored levels can extend beyond the near mesh, which may even be absent.
    pub(crate) fn include_radius(&mut self, radius: f32) {
        if let Some(r) = &mut self.radius { *r = r.max(radius); }
    }

    /// Keep a separately drawn detail on the same screen-size thresholds as its host.
    pub fn include_bounds_of(&mut self, host: &Batch) {
        if let Some(radius) = host.radius { self.include_radius(radius); }
    }

    fn draw_radius(&self) -> Option<f32> {
        self.radius.or_else(|| self.pose.as_ref()?.radius())
    }

    /// Stable project-relative asset or generated geometry identifier.
    pub fn named(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }
    pub fn new(r: &Renderer, mesh: &[[f32; 6]]) -> Self {
        Self::bounded(r, mesh, Self::radius(mesh))
    }
    pub(crate) fn radius(mesh: &[[f32; 6]]) -> f32 {
        mesh.iter()
            .map(|v| Vec3::from_slice(v).length_squared())
            .fold(0., f32::max)
            .sqrt()
    }
    fn bounded(r: &Renderer, mesh: &[[f32; 6]], radius: f32) -> Self {
        Self::upload(r, mesh, radius, w::BufferUsages::VERTEX)
    }
    fn upload(r: &Renderer, mesh: &[[f32; 6]], radius: f32, usage: w::BufferUsages) -> Self {
        let mesh_buffer = r
            .device()
            .create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("model"),
                // An absent version still has a Batch, but no vertex range.
                contents: if mesh.is_empty() { &[0; 4] } else { bytemuck::cast_slice(mesh) },
                usage,
            });
        Self::of_buffer(mesh_buffer, mesh.len() as u32, radius)
    }
    /// A batch of this many loose vertices, with nothing else said of it.
    fn of_buffer(mesh: impl Into<Stretch>, vertices: u32, radius: f32) -> Self {
        Self {
            own_light: 0.,
            mesh: mesh.into(),
            indices: None,
            joined: false,
            count: vertices,
            source: None,
            scenery: false,
            casts_sun_shadow: true,
            instances: vec![],
            placed: 0,
            range_at: None,
            spinning: false,
            sways: false,
            tints: vec![],
            dimmed: vec![],
            groups: Default::default(),
            radius: Some(radius),
            pose: None,
            guest: false,
            demand: None,
            masks: vec![],
            coverage: vec![],
            haze_scale: vec![],
            changes: Default::default(),
            pose_sphere: None,
            hiding: Default::default(),
            cells: None,
            vertices,
            painted: None,
            normals: None,
            stand_ins: vec![],
            still: None,
            kept: None,
        }
    }
    /// Draw the triangles these name among the vertices. Before `paint` and `smooth`.
    pub fn sharing_corners(mut self, r: &Renderer, indices: &[u32]) -> Self {
        self.hiding.tiles.clear();
        self.indices = Some(r.device().create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("shared corners"),
            contents: bytemuck::cast_slice(indices),
            usage: w::BufferUsages::INDEX,
        }).into());
        self.count = indices.len() as u32;
        self.joined = true;
        self
    }
    /// Shade the batch by these normals, one per vertex, in place of each
    /// triangle's own face, so rounded forms lose their facets.
    /// `rigid::Painted::normals` holds them for a model authored that way. It is
    /// empty for a faceted model, and then the batch is left as it is. Works with
    /// or without `paint`, in either order.
    pub fn smooth(self, r: &Renderer, normals: &[[f32; 3]]) -> Result<Self, &'static str> {
        if normals.is_empty() {
            return Ok(self);
        }
        if normals.len() != self.vertices as usize {
            return Err("expected one normal per vertex");
        }
        if !normals.iter().flatten().all(|v| v.is_finite()) {
            return Err("normal is not finite");
        }
        let buffer = r
            .device()
            .create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("normals"),
                contents: bytemuck::cast_slice(normals),
                usage: w::BufferUsages::VERTEX,
            });
        Ok(self.smooth_by(r, buffer))
    }
    /// Rounded shading goes through the surface pipelines, so a batch without
    /// surfaces gets the plain one over all of it.
    fn smooth_by(mut self, r: &Renderer, normals: impl Into<Stretch>) -> Self {
        self.normals = Some(normals.into());
        if self.painted.is_none() && !r.is_compact() {
            let count = match &self.indices {
                Some(indices) => (indices.size() / 4) as u32,
                None => self.vertices,
            };
            self.painted = Some(crate::paint::Painted::plain(r, self.vertices, count));
        }
        self
    }
    /// Draw the batch with textured surfaces. `uv` has one coordinate per vertex.
    /// Each section is a run of vertices, or of indices for a skinned batch, and its
    /// surface; none keeps the vertex colour alone. The base colour is multiplied
    /// with the vertex colour. A painted batch draws only what its sections cover.
    pub fn paint(
        self,
        r: &Renderer,
        uv: &[[f32; 2]],
        sections: &[(std::ops::Range<u32>, Option<crate::paint::Surface>)],
    ) -> Result<Self, &'static str> {
        self.paint_uvs(r, uv, &[], sections)
    }
    /// UV0 repeats the base material. UV1 is the unique overlay and AO unwrap.
    pub fn paint_uvs(
        mut self,
        r: &Renderer,
        uv: &[[f32; 2]],
        uv1: &[[f32; 2]],
        sections: &[(std::ops::Range<u32>, Option<crate::paint::Surface>)],
    ) -> Result<Self, &'static str> {
        let count = match &self.indices {
            Some(indices) => (indices.size() / 4) as u32,
            None => self.vertices,
        };
        self.painted = Some(crate::paint::Painted::new(
            r,
            self.vertices,
            count,
            uv,
            uv1,
            sections,
        )?);
        Ok(self)
    }
    /// A rigid model from `gw_assets::rigid::import_painted` or `load_painted`, with
    /// its images decoded and uploaded here. A model without materials becomes a
    /// plain batch. Every model is faceted until `smooth` is called with its normals:
    /// `Batch::painted(r, &model)?.smooth(r, &model.normals)`.
    pub fn painted(r: &Renderer, model: &gw_assets::rigid::Painted) -> anyhow::Result<Self> {
        Self::new(r, &model.mesh).with_materials(r, model, &[])
    }
    /// Count the materials as their images are decoded and uploaded.
    pub fn painted_with_progress(r: &Renderer, model: &gw_assets::rigid::Painted,
        progress: Option<&Progress>) -> anyhow::Result<Self> {
        if let Some(p) = progress { p.step("Loading model textures"); }
        Self::painted_laid_with_progress(r, model, &[], progress)
    }
    /// As `painted`, with each material's images laid as its entry in `lay`
    /// says.
    pub fn painted_laid(r: &Renderer, model: &gw_assets::rigid::Painted, lay: &[crate::paint::Lay]) -> anyhow::Result<Self> {
        Self::painted_laid_with_progress(r, model, lay, None)
    }
    pub(crate) fn painted_laid_with_progress(r: &Renderer, model: &gw_assets::rigid::Painted,
        lay: &[crate::paint::Lay], progress: Option<&crate::waiting::Progress>) -> anyhow::Result<Self> {
        Self::new(r, &model.mesh).with_materials_progress(r, model, lay, progress)
    }
    fn with_materials(self, r: &Renderer, model: &gw_assets::rigid::Painted, lay: &[crate::paint::Lay]) -> anyhow::Result<Self> {
        self.with_materials_progress(r, model, lay, None)
    }
    fn with_materials_progress(self, r: &Renderer, model: &gw_assets::rigid::Painted, lay: &[crate::paint::Lay],
        progress: Option<&crate::waiting::Progress>) -> anyhow::Result<Self> {
        let batch = self;
        if !model.textured() {
            return Ok(batch);
        }
        let surfaces = Self::surfaces(r, model, lay, progress)?;
        batch
            .paint_uvs(
                r,
                &model.uv,
                &model.uv1,
                &sections(&model.sections, &surfaces)?,
            )
            .map_err(anyhow::Error::msg)
    }
    fn surfaces(r: &Renderer, model: &gw_assets::rigid::Painted, lay: &[crate::paint::Lay],
        progress: Option<&crate::waiting::Progress>) -> anyhow::Result<Vec<crate::paint::Surface>> {
        let layers: Vec<_> = lay.iter().map(|l| l.layer).collect();
        let heights: Vec<_> = lay.iter().map(|l| l.height).collect();
        let mut surfaces = crate::paint::load_laid_with_progress(r, &model.materials, &model.textures, &layers, &heights, progress)?;
        for (surface, lay) in surfaces.iter_mut().zip(lay) {
            if *lay != crate::paint::Lay::default() {
                surface.lay(r, lay)?;
                surface.like = crate::paint::likeness(&(surface.like, crate::paint::Lay { layer: None, height: None, ..*lay }));
            }
        }
        Ok(surfaces)
    }
    /// Texture a batch from `Animator::new` with the skin's own materials. A skin
    /// without textures, or one built by hand without coordinates, is left plain.
    pub fn paint_skin(self, r: &Renderer, skin: &gw_assets::skin::Skin) -> anyhow::Result<Self> {
        if !skin_is_textured(skin) {
            return Ok(self);
        }
        let surfaces = crate::paint::load_skin(r, &skin.materials, &skin.textures)?;
        if let Some(d) = &self.demand && !r.is_compact() && let Some(versions) = figure_versions::Versions::cached(skin, r.material_cache.as_deref()) {
            versions.painted_with(&surfaces);
            while versions.upload_next(r) {}
            d.follow(versions);
        }
        self.paint_uvs(r, &skin.uvs, &skin.uv1, &sections(&skin.sections, &surfaces)?)
            .map_err(anyhow::Error::msg)
    }
    /// Another picture lies on the skin: the same mesh takes it. The versions for far away keep the
    /// old one.
    pub fn repaint_skin(&mut self, r: &Renderer, skin: &gw_assets::skin::Skin) -> anyhow::Result<()> {
        if !skin_is_textured(skin) {
            return Ok(());
        }
        let surfaces = crate::paint::load_skin(r, &skin.materials, &skin.textures)?;
        let count = self.indices.as_ref().map_or(self.vertices, |i| (i.size() / 4) as u32);
        let painted = crate::paint::Painted::new(r, self.vertices, count, &skin.uvs, &skin.uv1, &sections(&skin.sections, &surfaces)?);
        self.painted = Some(painted.map_err(anyhow::Error::msg)?);
        Ok(())
    }
    /// Draw with another batch's coordinates and surfaces, sharing its GPU buffers.
    /// For batches of the same mesh, such as the pose variants of one rig.
    pub(crate) fn painted_as(mut self, painted: &crate::paint::Painted) -> Self {
        self.painted = Some(painted.clone());
        self
    }
    pub fn is_smooth(&self) -> bool {
        self.normals.is_some()
    }
    pub fn is_painted(&self) -> bool {
        self.painted.is_some()
    }
    fn has_cutout(&self) -> bool {
        self.painted.as_ref().is_some_and(|p| p.cutout)
    }
    /// The versions given by hand, or those an animated figure got by itself.
    fn levels(&self) -> &[StandIn] {
        if self.stand_ins.is_empty() && let Some(d) = &self.demand {
            return d.versions();
        }
        &self.stand_ins
    }
    /// Placed somewhere, and drawn by a program that asks the sun's near map on every path.
    fn reads_near_map(&self) -> bool {
        let through = |b: &Self| b.painted.as_ref().is_some_and(|p| p.blend);
        !self.instances.is_empty() && (self.scenery || through(self) || self.levels().iter().any(|s| through(&s.batch)))
    }
    fn any_painted(&self) -> bool {
        self.is_painted() || self.levels().iter().any(|s| s.batch.is_painted())
    }
    fn any_smooth(&self) -> bool {
        self.is_smooth() || self.levels().iter().any(|s| s.batch.is_smooth())
    }
    fn any_cutout(&self) -> bool {
        self.has_cutout() || self.levels().iter().any(|s| s.batch.has_cutout())
    }
    /// Draw `stand_in` in place of this batch's own mesh for every instance whose bounding
    /// sphere covers fewer than `below_pixels` frame pixels across. The stand-in shares this
    /// batch's placements; its own are ignored. It may be of a different kind (a plain
    /// low-detail mesh standing in for a painted one). Several may be given, coarsest last,
    /// by calling this more than once with falling `below_pixels`.
    ///
    /// `below_pixels` clamps to `0..=4096`; `0` and non-finite values mean the stand-in is
    /// never used and it is ignored. A later stand-in whose threshold is not lower than the
    /// previous one replaces nothing and is ignored. A batch with `radius == None` (skinned)
    /// never uses a stand-in and cannot be a stand-in; both are ignored. Culling and the size
    /// test always keep this batch's full-detail bounding radius.
    pub fn with_stand_in(mut self, mut stand_in: Batch, below_pixels: f32) -> Self {
        if self.radius.is_none() || stand_in.radius.is_none() {
            return self;
        }
        let below_pixels = clamped_stand_in_pixels(below_pixels);
        if below_pixels <= 0. {
            return self;
        }
        if self
            .stand_ins
            .last()
            .is_some_and(|prev| below_pixels >= prev.below_pixels)
        {
            return self;
        }
        stand_in.groups.take();
        stand_in.instances.clear();
        stand_in.tints.clear();
        stand_in.dimmed.clear();
        stand_in.stand_ins.clear();
        self.stand_ins.push(StandIn {
            fade: 0.,
            batch: stand_in,
            below_pixels,
            handover: None,
        });
        self
    }
    /// How many active stand-in levels are attached to this batch.
    pub fn stand_ins(&self) -> usize {
        self.levels().len()
    }
    /// Change the visible prefix of an indexed mesh, including its shadow
    /// and picking passes. Use mount ranges for optional trailing props.
    pub fn show_triangles(&mut self, triangles: u32) -> Result<(), &'static str> {
        let buffer = self.indices.as_ref().ok_or("expected indexed model")?;
        let count = triangles.checked_mul(3).ok_or("triangle count overflow")?;
        if u64::from(count) * 4 > buffer.size() {
            return Err("triangle count exceeds geometry");
        }
        self.count = count;
        Ok(())
    }
    /// Translation, uniform scale and rotation around the up axis (radians).
    /// Draw every placed instance with a screen-door coverage mask (`detail_masks`), 0 for whole.
    /// The next `place` draws them whole again.
    pub fn mask(&mut self, mask: f32) {
        self.masks.clear();
        if mask != 0. {
            self.masks.resize(self.placements().count(), mask);
        }
    }
    /// The view to the hero is never cut through what is placed now (`cutaway`, `Window`, `RoofCut`):
    /// for water, which hides nobody and would show its bed through the hole. Marks still lie on it.
    pub fn never_cut(&mut self) {
        self.mask(0.3);
    }
    /// Keep a single placed instance in light passes, leaving its neighbours alone.
    pub fn shadow_only(&mut self, index: usize) {
        let protected = self.indices.is_some() && !self.joined;
        self.masks.resize(self.instances.len(), u8::from(protected) as f32);
        self.masks[index] = SHADOW_ONLY;
    }
    pub fn place(&mut self, r: &Renderer, instances: &[[f32; 5]]) {
        self.place_with_progress(r, instances, None)
    }
    pub fn place_with_progress(&mut self, _r: &Renderer, instances: &[[f32; 5]], progress: Option<&Progress>) {
        self.place_instances(instances, progress, |&[x, y, z, s, yaw]| {
            Some(scale_and_turn([x, y, z, s, s, s, yaw]))
        });
    }
    fn place_instances<T>(&mut self, instances: &[T], progress: Option<&Progress>,
        pack: impl Fn(&T) -> Option<[f32; 12]>) {
        if let Some(p) = progress {
            p.step("Placing scenery");
            p.total(instances.len());
        }
        self.masks.clear();
        self.range_at = None;
        self.spinning = false;
        self.coverage.clear();
        self.haze_scale.clear();
        self.tints.clear();
        self.dimmed.clear();
        self.instances.reserve(instances.len().saturating_sub(self.instances.len()));
        // Many are placed every frame where they are: that is no move.
        let (mut n, mut moved) = (0, false);
        for chunk in instances.chunks(1024) {
            for tr in chunk.iter().filter_map(&pack) {
                match self.instances.get_mut(n) {
                    Some(old) => {
                        moved |= *old != tr;
                        *old = tr;
                    }
                    None => {
                        moved = true;
                        self.instances.push(tr);
                    }
                }
                n += 1;
            }
            if let Some(p) = progress { p.advance(chunk.len()); }
        }
        if n != self.instances.len() { self.changes.forget(); }
        if moved || n != self.instances.len() {
            self.groups.take();
            self.instances.truncate(n);
            self.placed = kept_shadows::placing();
        }
    }
    /// Give instance `i`, which stands at `from`, a new place. All else about it stays. False if it
    /// does not stand there or cannot go there.
    pub(crate) fn turn(&mut self, i: usize, from: &glam::Affine3A, to: &glam::Affine3A) -> bool {
        let Some(tr) = self.instances.get_mut(i).filter(|tr| **tr == pack_affine(from)) else { return false };
        if from == to { return true; }
        if !to.is_finite() || to.matrix3.determinant().abs() <= 0. { return false; }
        self.range_at = None;
        *tr = pack_affine(to);
        self.groups.take();
        self.placed = kept_shadows::placing();
        true
    }
    pub(crate) fn travel(&self, slot: usize) -> f32 {
        if self.spinning && let Some(tr) = self.instances.get(slot) && !full(tr) && tr[8] != 0. {
            return tr[3];
        }
        0.
    }
    /// The zero third column distinguishes packed placements. A nonzero
    /// turn.z is the vertex program address. Keep the swept sphere on the host.
    pub(crate) fn machine(&mut self, slot: usize, address: usize, travel: f32) {
        let tr = &mut self.instances[slot];
        tr[3..].copy_from_slice(&[travel, 0., 0., 0., 0., address as f32, 0., 0., 0.]);
        self.spinning = true;
        self.groups.take();
        self.placed = kept_shadows::placing();
    }
    /// As `place`, with a scale along each of the model's own axes:
    /// `[x, y, z, scale_x, scale_y, scale_z, yaw]`. The model is scaled, then
    /// turned around the up axis, then moved. Shading follows the stretched
    /// shape. Keep every scale positive: a negative one turns faces inside out.
    pub fn place_scaled(&mut self, r: &Renderer, instances: &[[f32; 7]]) {
        self.place_scaled_with_progress(r, instances, None)
    }
    pub fn place_scaled_with_progress(&mut self, _r: &Renderer, instances: &[[f32; 7]],
        progress: Option<&Progress>) {
        self.place_instances(instances, progress, |&v| Some(scale_and_turn(v)));
    }
    /// Place instances by any transform: its x, y and z axes may have any length
    /// and direction, so a model can be sheared, mirrored or turned inside a
    /// stretch. The axes are the columns of the matrix, as in a glTF or Godot
    /// transform. A transform that is not finite or flattens the model to nothing
    /// is left out. Shading follows the transformed shape.
    pub fn place_affine(&mut self, r: &Renderer, instances: &[glam::Affine3A]) {
        self.place_affine_with_progress(r, instances, None)
    }
    pub fn place_affine_with_progress(&mut self, _r: &Renderer, instances: &[glam::Affine3A],
        progress: Option<&Progress>) {
        self.place_instances(instances, progress, |m| {
            (m.is_finite() && m.matrix3.determinant().abs() > 0.).then(|| pack_affine(m))
        });
    }
    /// Place these as well, after `place_affine`: things that a window shows close before the
    /// camera. What opens the way to the hero never cuts them. The next ordinary placement takes
    /// them away. For a batch without stand-ins.
    pub fn place_in_window(&mut self, instances: &[glam::Affine3A]) {
        if instances.is_empty() { return; }
        self.groups.take();
        // As the others are drawn without a mask: a skinned model is never cut, a rigid one is.
        self.masks.resize(self.instances.len(), f32::from(u8::from(self.indices.is_some() && !self.joined)));
        for m in instances.iter().filter(|m| m.is_finite() && m.matrix3.determinant().abs() > 0.) {
            self.instances.push(pack_affine(m));
            self.masks.push(1.);
        }
    }
    /// Replace placements with linear RGB multipliers, including emission.
    /// Values above one brighten. Invalid input leaves all placements intact.
    /// Ordinary placement methods reset every multiplier to white.
    pub fn place_affine_tinted(
        &mut self,
        _r: &Renderer,
        instances: &[(glam::Affine3A, [f32; 3])],
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            instances.iter().all(|(m, tint)| m.is_finite()
                && m.matrix3.determinant().abs() > 0.
                && tint.iter().all(|&x| x.is_finite() && x >= 0.)),
            "invalid affine placement or colour multiplier"
        );
        self.groups.take();
        if instances.len() != self.instances.len() { self.changes.forget(); }
        self.instances.clear();
        self.masks.clear();
        self.range_at = None;
        self.spinning = false;
        self.coverage.clear();
        self.haze_scale.clear();
        self.tints.clear();
        self.dimmed.clear();
        self.instances.extend(instances.iter().map(|(m, _)| pack_affine(m)));
        self.placed = kept_shadows::placing();
        self.tints.extend(instances.iter().map(|(_, tint)| *tint));
        Ok(())
    }
    /// Take this much, 0 to 1, from the glow of each instance, in the order they were placed: from
    /// those materials alone that say so (`gw_assets::GlowBy::Placement`). A number that can
    /// change every frame, with nothing uploaded anew. Every placing gives all glow back.
    pub fn dim(&mut self, dimmed: &[f32]) {
        self.dimmed.clear();
        self.dimmed.extend(dimmed.iter().map(|d| if d.is_finite() { d.clamp(0., 1.) } else { 0. }));
    }
    /// Heat replaces material emission, even at zero. RGB values of 0..1 emit 0..4 in linear light. Keep the instance layout used by
    /// scatter and stand-ins: -1 minus RGB8 fits exactly in a float. Square-root encoding
    /// keeps the last shades of dull red as the surface cools.
    pub fn heat(&mut self, colors: &[Option<Vec3>]) {
        self.dimmed.clear();
        self.dimmed.extend(colors.iter().map(|color| {
            let Some(rgb) = color else { return 0. };
            let [r, g, b] = rgb.to_array().map(|x| (x.clamp(0., 1.).sqrt() * 255.).round() as u32);
            -1. - (r | g << 8 | b << 16) as f32
        }));
    }
    /// The colour multiplier of each instance. Empty when all are white.
    #[cfg(test)]
    pub(crate) fn tints(&self) -> &[[f32; 3]] {
        &self.tints
    }
    /// Where each instance stands, as one transform each.
    pub fn placements(&self) -> impl Iterator<Item = glam::Affine3A> + '_ {
        self.instances.iter().map(placement)
    }
}
fn skin_is_textured(skin: &gw_assets::skin::Skin) -> bool {
    skin.sections.iter().any(|(_, material)| material.is_some())
        && skin.uvs.len() == skin.vertices.len()
}
/// Pair an imported model's sections with its uploaded materials, in the order
/// `paint::surfaces` returns them.
pub fn sections(
    runs: &[(std::ops::Range<u32>, Option<u32>)],
    surfaces: &[crate::paint::Surface],
) -> anyhow::Result<Vec<(std::ops::Range<u32>, Option<crate::paint::Surface>)>> {
    runs.iter()
        .map(|(run, material)| {
            let surface = match material {
                Some(index) => Some(surfaces.get(*index as usize).cloned().ok_or_else(|| {
                    anyhow::anyhow!("section names material {index} of {}", surfaces.len())
                })?),
                None => None,
            };
            Ok((run.clone(), surface))
        })
        .collect()
}
/// Keep indices stable across unloaded dynamic models. The owning pool
/// replaces retired geometry with an empty buffer until a new batch arrives.
#[derive(Default)]
pub struct BatchSlots {
    free: Vec<usize>,
}
impl BatchSlots {
    pub fn insert(&mut self, models: &mut Vec<Batch>, batch: Batch) -> usize {
        if let Some(i) = self.free.pop() {
            models[i] = batch;
            i
        } else {
            let i = models.len();
            models.push(batch);
            i
        }
    }
    pub fn release(&mut self, r: &Renderer, models: &mut [Batch], i: usize) {
        assert!(!self.free.contains(&i), "already retired");
        models[i] = Batch::new(r, &[]);
        self.free.push(i);
    }
}
// Separate destinations keep camera, shadow, UI and particle writes independent.
// Each pass submits before a subsequent frame can update its buffers.
#[derive(Default)]
struct Stream {
    stationary: Option<Box<Stationary>>,
    picture: Option<Box<Picture>>,
    gpu: Option<w::Buffer>,
    previous: Vec<u8>,
    allocations: u64,
    bytes_written: u64,
    small_frames: u16,
    reclaimed: u64,
}
impl Stream {
    fn upload(&mut self, r: &Renderer, label: &str, bytes: &[u8]) -> Option<w::Buffer> {
        self.upload_with(r, label, bytes, w::BufferUsages::VERTEX, 0)
    }
    fn upload_indices(&mut self, r: &Renderer, label: &str, bytes: &[u8]) -> Option<w::Buffer> {
        self.upload_with(r, label, bytes, w::BufferUsages::INDEX, 0)
    }
    fn upload_with(
        &mut self,
        r: &Renderer,
        label: &str,
        bytes: &[u8],
        usage: w::BufferUsages,
        unchanged: usize,
    ) -> Option<w::Buffer> {
        let retained = self.gpu.as_ref().map_or(0, w::Buffer::size);
        if retained >= 256 * 1024 && bytes.len() as u64 <= retained / 8 {
            self.small_frames += 1;
            if self.small_frames == 120 {
                self.reclaimed += retained;
                self.gpu = None;
                self.previous = Vec::new();
                self.small_frames = 0;
            }
        } else {
            self.small_frames = 0;
        }
        if bytes.is_empty() {
            return None;
        }
        // The visible list retains whole rows before its first change.
        // A new buffer always needs the entire picture.
        let n = bytes.len() as u64;
        let start = if n <= retained && unchanged <= self.previous.len() && unchanged <= bytes.len() {
            unchanged
        } else { 0 };
        if self.previous[start..] != bytes[start..] {
            if self.gpu.as_ref().is_none_or(|b| b.size() < n) {
                let capacity = n
                    .next_power_of_two()
                    .min(r.device().limits().max_buffer_size);
                self.gpu = Some(r.device().create_buffer(&w::BufferDescriptor {
                    label: Some(label),
                    size: capacity,
                    usage: usage | w::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.allocations += 1;
            }
            if start < bytes.len() {
                r.upload_buffer_at(self.gpu.as_ref().unwrap(), start as u64, &bytes[start..]);
                self.bytes_written += n - start as u64;
            }
            self.previous.truncate(start);
            self.previous.extend_from_slice(&bytes[start..]);
        }
        self.gpu.clone()
    }
}
#[derive(Default)]
struct Streams {
    shadow: Stream,
    receiver_masks: [Stream; 1 + FAR_CASCADES],
    cascades: [Stream; FAR_CASCADES],
    lamps: [Stream; crate::lights::SHADOWED],
    faces: [[kept_shadows::FaceCache; 6]; crate::lights::SHADOWED],
    due: Vec<(usize, VisibleBatches)>,
    patches: Stream,
    models: Stream,
    hud: Stream,
    hud_vertices: Vec<[f32; 9]>,
    glass: Glass,
    particles: Stream,
    falls: Stream,
    spell_instances: Stream,
    effects_v: Stream,
    effects_i: Stream,
}
impl Streams {
    fn all(&self) -> [&Stream; 16] {
        [
            &self.shadow,
            &self.receiver_masks[0],
            &self.receiver_masks[1],
            &self.receiver_masks[2],
            &self.cascades[0],
            &self.cascades[1],
            &self.lamps[0],
            &self.lamps[1],
            &self.patches,
            &self.models,
            &self.hud,
            &self.particles,
            &self.falls,
            &self.spell_instances,
            &self.effects_v,
            &self.effects_i,
        ]
    }
    fn totals(&self) -> (u64, u64) {
        self.all()
            .iter()
            .fold((0, 0), |(n, b), s| (n + s.allocations, b + s.bytes_written))
    }
}
#[derive(Clone, Copy, PartialEq)]
struct PixelScale {
    eye: Vec3,
    /// `(2 * focal_px)^2`, so `r^2 * focal_scale >= pixels^2 * d^2` avoids `sqrt`.
    focal_scale: f32,
    parallel: bool,
    /// A mirror's eye takes the right version at once and leaves the changes to the camera.
    mirror: bool,
    /// Root of the pixels a triangle should cover, for versions measured by that.
    triangle: f32,
    /// Pixels up to which a model has to shrink before its triangles count.
    whole: f32,
}
impl Landscape {
    /// Root of `triangle_pixels`, within reason.
    pub(crate) fn triangle_root(&self) -> f32 {
        // Not a number counts as off.
        if self.triangle_pixels > 0. { self.triangle_pixels.min(4096.).sqrt() } else { 0. }
    }
}
impl PixelScale {
    fn new(eye: Vec3, focal_px: f32) -> Self {
        let two_f = 2. * focal_px;
        Self {
            eye,
            focal_scale: two_f * two_f,
            parallel: false,
            mirror: false,
            triangle: 0.,
            whole: f32::INFINITY,
        }
    }
    fn covers(self, center: Vec3, r: f32, min_pixels_sq: f32) -> bool {
        let r2 = r * r;
        if self.parallel {
            return r2 * self.focal_scale >= min_pixels_sq;
        }
        let d2 = center.distance_squared(self.eye);
        d2 <= r2 || r2 * self.focal_scale >= min_pixels_sq * d2
    }
    /// Coarsest stand-in whose threshold the sphere is under, or `None` for the full mesh.
    fn select(self, center: Vec3, r: f32, stand_ins: &[StandIn]) -> Option<usize> {
        let r2 = r * r;
        let d2 = if self.parallel { 1. } else { center.distance_squared(self.eye) };
        if !self.parallel && d2 <= r2 {
            return None;
        }
        let lhs = r2 * self.focal_scale;
        let mut picked = None;
        for (i, (below, _)) in lighter::borders(stand_ins, self.triangle, self.whole).enumerate() {
            if lhs < below * below * d2 {
                picked = Some(i);
            } else {
                break;
            }
        }
        picked
    }
}
#[derive(Clone, Copy, PartialEq)]
enum SizeCull {
    None,
    Pixels {
        scale: PixelScale,
        min_pixels_sq: f32,
    },
    Texels {
        eye: Vec3,
        min_radius: f32,
    },
}
impl SizeCull {
    fn from_scale(scale: PixelScale, min_pixels: f32) -> Self {
        Self::Pixels {
            scale,
            min_pixels_sq: min_pixels * min_pixels,
        }
    }
    #[cfg(test)]
    fn pixels(eye: Vec3, focal_px: f32, min_pixels: f32) -> Self {
        Self::from_scale(PixelScale::new(eye, focal_px), min_pixels)
    }
    fn texels(eye: Vec3, min_diameter: f32) -> Self {
        Self::Texels {
            eye,
            min_radius: 0.5 * min_diameter,
        }
    }
    fn keep_radius(self, center: Vec3, r: f32) -> bool {
        match self {
            Self::None => true,
            Self::Pixels {
                scale,
                min_pixels_sq,
            } => scale.covers(center, r, min_pixels_sq),
            Self::Texels { eye, min_radius } => {
                r >= min_radius || center.distance_squared(eye) <= r * r
            }
        }
    }
    #[cfg(test)]
    fn keep(self, tr: &[f32; 12], radius: f32) -> bool {
        self.keep_radius(Vec3::from_slice(tr), reach(tr, radius))
    }
}
#[derive(Clone)]
struct VisibleRun {
    batch: usize,
    stand_in: Option<usize>,
    range: std::ops::Range<u32>,
}
fn mesh_for<'a>(models: &'a [Batch], run: &VisibleRun) -> &'a Batch {
    match run.stand_in {
        None => &models[run.batch],
        Some(k) => &models[run.batch].levels()[k].batch,
    }
}
// Consecutive spans preserve instance indices, transparent order and LOD fades.
// A group can only fail a conservative frustum or light-volume test. Pixel
// thresholds, blockers and LOD selection remain exact per surviving member.
const GROUP: usize = 64;
struct Group {
    center: Vec3,
    radius: f32,
}
impl Group {
    fn bound(chunk: &[[f32; 12]], radius: f32) -> Self {
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for tr in chunk {
            let c = Vec3::from_slice(tr);
            let d = Vec3::splat(reach(tr, radius));
            lo = lo.min(c - d);
            hi = hi.max(c + d);
        }
        let center = lo * 0.5 + hi * 0.5;
        let padding = hi.abs().max(lo.abs()).max_element().max(1.) * 8. * f32::EPSILON;
        let radius = (hi - center).max(center - lo).length() + padding;
        Self { center, radius }
    }
}
struct VisibleBatches {
    group_rejected: usize,
    buffer: Option<w::Buffer>,
    runs: Vec<VisibleRun>,
    indirect: Option<visibility::ModelDraws>,
    // A lamp face can see only a small part of a surrounding landscape.
    lamp_tiles: Vec<(u32, Vec<std::ops::Range<u32>>)>,
    // Only the level batch has cells. Both opaque passes reuse these spans.
    level_ranges: Option<Vec<Vec<std::ops::Range<u32>>>>,
    triangles: u64,
    skipped: usize,
    /// Placements left out as wholly behind a wall.
    walled: usize,
    stand_in_instances: usize,
    /// Where the buffer's placements stand, to sort see-through surfaces by distance.
    placements: Vec<[f32; ROW]>,
    /// Those that lie still in common buffers, drawn as few long runs.
    joins: still::Joins,
}
/// The stored form of a scale along the model's axes followed by a turn. The
/// zero third axis tells the shader to use its original arithmetic.
fn scale_and_turn([x, y, z, sx, sy, sz, yaw]: [f32; 7]) -> [f32; 12] {
    [x, y, z, sx, sy, sz, yaw, 0., 0., 0., 0., 0.]
}
fn full(tr: &[f32; 12]) -> bool {
    tr[9..] != [0.; 3]
}
pub(crate) fn pack_affine(m: &glam::Affine3A) -> [f32; 12] {
    let mut out = [0.; 12];
    out[..3].copy_from_slice(&m.translation.to_array());
    out[3..].copy_from_slice(&m.matrix3.to_cols_array());
    out
}
/// A stored placement as one transform.
fn placement(tr: &[f32; 12]) -> glam::Affine3A {
    let at = Vec3::from_slice(tr);
    if full(tr) {
        return glam::Affine3A::from_mat3_translation(glam::Mat3::from_cols_slice(&tr[3..]), at);
    }
    if tr[8] != 0. {
        return glam::Affine3A::from_translation(at);
    }
    let (s, c) = tr[6].sin_cos();
    let axes = glam::Mat3::from_cols(
        Vec3::new(c, 0., s) * tr[3],
        Vec3::Y * tr[4],
        Vec3::new(-s, 0., c) * tr[5],
    );
    glam::Affine3A::from_mat3_translation(axes, at)
}
/// How far any point of a model with this bounding radius can be from its placement.
pub(crate) fn reach(tr: &[f32; 12], radius: f32) -> f32 {
    let stretch = if full(tr) {
        // Maximum absolute row sum of AᵀA bounds squared stretch even
        // under shear, and gives unit stretch for a pure rotation.
        let x = Vec3::from_slice(&tr[3..]);
        let y = Vec3::from_slice(&tr[6..]);
        let z = Vec3::from_slice(&tr[9..]);
        let xy = x.dot(y).abs();
        let yz = y.dot(z).abs();
        let zx = z.dot(x).abs();
        (x.length_squared() + xy + zx)
            .max(y.length_squared() + xy + yz)
            .max(z.length_squared() + zx + yz).sqrt()
    } else {
        if tr[8] != 0. { return radius + tr[3]; }
        tr[3].abs().max(tr[4].abs()).max(tr[5].abs())
    };
    radius * stretch
}
pub(crate) fn intersects_radius(planes: &[glam::Vec4; 6], center: Vec3, r: f32) -> bool {
    let pt = center.extend(1.);
    planes.iter().all(|plane| plane.dot(pt) >= -r)
}
#[cfg(test)]
fn intersects(planes: &[glam::Vec4; 6], tr: &[f32; 12], radius: f32) -> bool {
    intersects_radius(planes, Vec3::from_slice(tr), reach(tr, radius))
}

/// The steps of ground cover a player can choose, and the share of their distance that plants are
/// drawn to at each (`Landscape::plant_reach`). The one place for these numbers: the game's
/// setting and `level --cover` both read it.
pub const PLANT_REACH: [(&str, f32); 4] = [("far", 1.), ("medium", 0.6), ("low", 0.4), ("off", 0.)];

/// Flags of the version that goes and the one that comes, decoded by detail_mask in
/// landscape.wgsl. The first stays whole until the second is whole, then it goes: the two
/// never share the pixels between them, for where only one has a surface the sky would show.
pub fn detail_masks(t: f32) -> [f32; 2] {
    [-1. - (2. * t - 1.).clamp(0., 1.), -3. - (2. * t).clamp(0., 1.)]
}

// During a distance fade, divide the surviving Bayer samples between
// adjacent mesh versions. Quantized endpoints are exact in a float.
pub(crate) fn coverage_mask(mask:f32, coverage:f32)->f32 {
    if coverage < 0. || coverage >= 1. {return mask;}
    let (lo,hi) = if mask< -2. { (0.,-3.-mask) }
        else if mask<0. { (-1.-mask,1.) } else { (0.,1.) };
    let quantize=|v:f32| (v*coverage*255.).round();
    // Bit 16 keeps the far-rig flag for the separate shadow submission.
    let far=if mask< -2. {65536.} else {0.};
    -8.-far-quantize(lo)*256.-quantize(hi)
}

/// What may hide models from a camera.
#[derive(Clone, Copy, Default)]
struct Barriers<'a> {
    /// Those the game names.
    given: &'a [detail::Occluder],
    /// Whether the models' own walls hide too.
    walls: bool,
    /// The way from the eye to the hero, if it is cut open. A wall near it hides nothing,
    /// since one sees through it.
    opened: Option<(Vec3, Vec3)>,
}
enum BatchView<'a> {
    Camera(Barriers<'a>, Option<cells::CameraCells<'a>>),
    Sun,
    /// Of the sun's casters those whose flag, one per batch, is this.
    SunPart(&'a [bool], bool),
    Other,
}
// Only the main view reuses runs. A batch has its own placement number, so moving a
// door or adding a character does not invalidate the rest of the room.
#[derive(Default)]
struct Stationary {
    view: Option<(SizeCull, Option<PixelScale>, u64)>,
    planes: [glam::Vec4; 6],
    eye: Vec3,
    walls: Vec<detail::Occlusion>,
    entries: Vec<SavedBatch>,
}

// Keep the camera list in place up to the first changed batch. Guest rows
// follow it. Their animation must never invalidate a room's material runs.
#[derive(Default)]
struct Picture {
    placements: Vec<[f32; ROW]>,
    runs: Vec<VisibleRun>,
    buckets: Vec<Vec<[f32; ROW]>>,
    unseen: Vec<usize>,
    joined: Vec<[f32; ROW]>,
    joins: still::Joins,
    through: usize,
    retained: usize,
    first: Vec<usize>,
    split: Vec<VisibleRun>,
    decals: Vec<(Vec3, f32)>,
    divided: bool,
    uses: Vec<SurfaceUse>,
    ranges: Vec<Vec<std::ops::Range<u32>>>,
    sections: Option<(u64, u64, u64)>,
    drawn: usize,
    level: u64,
    live: bool,
}
impl Stream {
    fn retain_picture(&mut self, visible: VisibleBatches) {
        let Some(p) = self.picture.as_deref_mut() else { return };
        p.placements = visible.placements;
        p.runs = visible.runs;
        p.joins = visible.joins;
        if let Some(ranges) = visible.level_ranges { p.ranges = ranges; }
        p.live = !std::mem::take(&mut p.divided);
    }
}

fn normal_planes(vp: Mat4) -> [glam::Vec4; 6] {
    crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE))
}

impl Stationary {
    // All planes stay within MOVE + TURN * distance of their previous
    // positions. Test both translation and rotation, including projection
    // changes. Only spheres clear of the entire band can skip a fresh test.
    const MOVE: f32 = 0.3;
    const TURN: f32 = 0.06;
    fn prepare(&mut self, vp: Mat4, size: SizeCull, detail: Option<PixelScale>, revision: u64,
               walls: &[detail::Occlusion], count: usize) {
        let mut scale = detail;
        let mut cull = size;
        let eye = scale.map_or(Vec3::ZERO, |s| s.eye);
        if let Some(d) = &mut scale { d.eye = Vec3::ZERO; }
        if let SizeCull::Pixels { scale, .. } = &mut cull && detail.is_some() { scale.eye = Vec3::ZERO; }
        let key = (cull, scale, revision);
        let planes = normal_planes(vp);
        let close = self.view == Some(key) && self.walls == walls && self.eye.distance(eye) <= Self::MOVE
            && self.planes.iter().zip(planes).all(|(&old, p)| {
                let by = p - old;
                by.truncate().length() <= Self::TURN && by.dot(self.eye.extend(1.)).abs() <= Self::MOVE
            });
        if !close {
            self.view = Some(key);
            self.eye = eye;
            self.planes = planes;
            self.walls.clear();
            self.walls.extend_from_slice(walls);
            for e in &mut self.entries { e.placed = 0; }
        }
        self.entries.resize_with(count, SavedBatch::default);
    }

    fn clear_of_edges(planes: &[glam::Vec4; 6], eye: Vec3, model: &Batch, size: SizeCull, detail: Option<PixelScale>) -> bool {
        let Some(scale) = detail.filter(|s| !s.parallel && !s.mirror) else { return false };
        if model.cells.is_some() { return false; }
        let Some(radius) = model.radius else { return false };
        model.instances.iter().enumerate().all(|(i, tr)| {
            let at = Vec3::from_slice(tr);
            let d = at.distance(eye);
            let r = reach(tr, radius);
            let pad = Self::MOVE + Self::TURN * d;
            let mut inside = true;
            for plane in planes {
                let margin = plane.dot(at.extend(1.)) + r;
                if margin < -pad { return true; }
                inside &= margin > pad;
            }
            if !inside { return false; }
            if !model.stand_ins.is_empty() {
                let mut actual = scale;
                if let Some(f) = model.haze_scale.get(i) { actual.focal_scale *= f * f; }
                let near = eye + Vec3::X * (d - Self::MOVE).max(0.);
                let far = eye + Vec3::X * (d + Self::MOVE);
                actual.eye = eye;
                // Either side of the hold band must yield the same version
                // for the whole region. A fade never takes this shortcut.
                if actual.settle(near, r, &model.stand_ins, Some(0))
                    != actual.settle(far, r, &model.stand_ins, Some(model.stand_ins.len())) { return false; }
            }
            if let SizeCull::Pixels { min_pixels_sq, .. } = size
                && model.coverage.get(i).is_none_or(|&a| a < 0.) {
                let edge = r * (scale.focal_scale / min_pixels_sq).sqrt().max(1.);
                if (d - edge).abs() <= Self::MOVE { return false; }
            }
            true
        })
    }
}
#[derive(Default)]
struct SavedBatch {
    exact: Option<Mat4>,
    start: (usize, usize),
    placed: u64,
    range_at: Option<RangeView>,
    own_light: f32,
    seen: Vec<usize>,
    watched: Vec<usize>,
    checked: u64,
    rows: Vec<[f32; ROW]>,
    runs: Vec<VisibleRun>,
    triangles: u64,
    skipped: usize,
    walled: usize,
    grouped: usize,
    stand: usize,
    hidden: usize,
    unseen: bool,
}
/// Preserve back-to-front order until two surfaces actually cross.
/// Instance indices are only valid for as long as their runs agree.
#[derive(Default)]
struct Glass {
    members: Vec<(usize, u32)>,
    order: Vec<(f32, usize, u32)>,
}
impl Glass {
    fn update(&mut self, models: &[Batch], visible: &VisibleBatches, eye: Vec3) {
        let mut count = 0;
        let mut changed = false;
        for (index, run) in visible.runs.iter().enumerate() {
            if !mesh_for(models, run).painted.as_ref().is_some_and(|p| p.blend) { continue; }
            for at in run.range.clone() {
                if !changed && self.members.get(count) != Some(&(index, at)) {
                    changed = true;
                    self.members.truncate(count);
                }
                if changed { self.members.push((index, at)); }
                count += 1;
            }
        }
        if changed || self.members.len() != count {
            self.members.truncate(count);
            self.order.clear();
            self.order.extend(self.members.iter().map(|&(i, at)| (0., i, at)));
        }
        for (d, _, at) in &mut self.order {
            *d = Vec3::from_slice(&visible.placements[*at as usize]).distance_squared(eye);
        }
        let order = |a: &(f32, usize, u32), b: &(f32, usize, u32)|
            b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2));
        if !self.order.is_sorted_by(|a, b| !order(a, b).is_gt()) {
            self.order.sort_unstable_by(order);
        }
    }
}

impl VisibleBatches {
    // Cull camera and light separately. Offscreen trees can cast visible shadows.
    fn collect(
        r: &Renderer,
        models: &[Batch],
        vp: Mat4,
        view: BatchView<'_>,
        size: SizeCull,
        detail: Option<PixelScale>,
        stream: &mut Stream,
    ) -> Self {
        let planes =
            crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let barriers = match (&view, detail) {
            (BatchView::Camera(given, _), Some(scale)) if !scale.parallel =>
                Self::barriers(models, *given, scale.eye, vp, &planes),
            _ => vec![],
        };
        Self::gather(
            r,
            models,
            |center, r| intersects_radius(&planes, center, r),
            |model, tr, center, r, managed, skipped, walled| {
                if !intersects_radius(&planes, center, r) { return false; }
                if !managed && !size.keep_radius(center, r) {
                    *skipped += 1;
                    return false;
                }
                if barriers.is_empty() { return true; }
                let body = model.hiding.bounds.filter(|_| full(tr) || tr[8] == 0.).map(|bounds| detail::Body::new(placement(tr), bounds));
                let hidden = barriers.iter()
                    .any(|b| b.hides(center, r) || body.as_ref().is_some_and(|body| b.hides_bounds(body)));
                *walled += usize::from(hidden);
                !hidden
            },
            detail,
            view,
            Some(vp),
            size,
            &barriers,
            stream,
        )
    }
    /// The space behind the walls in view, those that take most of it first.
    /// A wall that is fading, or not drawn at all, hides nothing.
    fn barriers(models: &[Batch], from: Barriers, eye: Vec3, vp: Mat4,
                planes: &[glam::Vec4; 6]) -> Vec<detail::Occlusion> {
        if !from.walls && from.given.is_empty() { return vec![]; }
        let own = models.iter().filter(|m| from.walls && !m.spinning && !m.hiding.boxes.is_empty() && m.masks.is_empty()).flat_map(|m| {
            m.instances.iter().enumerate()
                .filter(|(i, _)| m.coverage.get(*i).is_none_or(|&c| !(0. ..1.).contains(&c)))
                .flat_map(|(_, tr)| {
                    let at = placement(tr);
                    m.hiding.boxes.iter().map(move |b| detail::Occluder::solid(at * *b))
                })
        }).filter(|wall| !from.opened.is_some_and(|(eye, hero)| wall.near_line(eye, hero, detail::OPENED)));
        let mut found: Vec<_> = own.chain(from.given.iter().copied()).filter_map(|wall| {
            let ((center, r), weight) = wall.weight(eye);
            (weight.is_finite() && intersects_radius(planes, center, r)).then_some((weight, wall))
        }).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.iter().filter_map(|(_, wall)| wall.project(eye, vp)).take(detail::WALLS).collect()
    }
    /// Everything that can block a light of this range, whichever way it faces.
    fn near(r: &Renderer, models: &[Batch], at: Vec3, range: f32, stream: &mut Stream) -> Self {
        let within = |center: Vec3, r: f32| center.distance(at) <= range + r;
        Self::gather(r, models, within, |_,_,c,r,_,_,_|within(c,r), None, BatchView::Other, None, SizeCull::None, &[], stream)
    }
    fn gather(
        r: &Renderer,
        models: &[Batch],
        volume: impl Fn(Vec3, f32) -> bool,
        mut keep: impl FnMut(&Batch, &[f32; 12], Vec3, f32, bool, &mut usize, &mut usize) -> bool,
        detail: Option<PixelScale>,
        view: BatchView<'_>,
        projection: Option<Mat4>,
        size: SizeCull,
        walls: &[detail::Occlusion],
        stream: &mut Stream,
    ) -> Self {
        let fade = matches!(view, BatchView::Camera(..));
        let sun = matches!(view, BatchView::Sun | BatchView::SunPart(..));
        let part = match view { BatchView::SunPart(flags, wanted) => Some((flags, wanted)), _ => None };
        let mut camera = match view { BatchView::Camera(_, cells) => cells, _ => None };
        let mut anchor = None;
        let mut saved = match projection {
            Some(vp) if fade && (camera.is_some() || r.lean() || models.first().is_some_and(|b| b.cells.is_some())) => {
                let cache = stream.stationary.get_or_insert_with(Default::default);
                cache.prepare(vp, size, detail, camera.as_ref().map_or(0, |c| c.revision), walls, models.len());
                anchor = Some((cache.planes, cache.eye));
                Some(&mut cache.entries)
            }
            _ => None,
        };
        let mut pic = stream.picture.take().unwrap_or_default();
        pic.divided = saved.is_none();
        let mut prefix = std::mem::take(&mut pic.live) && !pic.divided;
        let mut cursor = (0usize, 0usize);
        let mut last_laid = 0;
        let mut keep_joins = prefix;
        let now = std::time::Instant::now();
        let mut walled = 0;
        let mut level_ranges = None;
        // Keep cut eligibility separate from affine transforms and skin colours.
        let packed = |tr: &[f32; 12], protected: bool, tint: [f32; 3], own: [f32; 2]| {
            let mut instance = [0.; ROW];
            instance[13..16].copy_from_slice(&tint);
            instance[16..18].copy_from_slice(&own);
            instance[..12].copy_from_slice(tr);
            instance[12] = protected as u8 as f32;
            instance
        };
        let mut distant = 0;
        let mut group_rejected = 0;
        let mut placements = std::mem::take(&mut pic.placements);
        let mut triangles = 0;
        let mut stand_in_instances = 0;
        let mut runs = std::mem::take(&mut pic.runs);
        let buckets = &mut pic.buckets;
        let unseen = &mut pic.unseen;
        unseen.clear();
        if !prefix { placements.clear(); runs.clear(); }
        for (batch, model) in models.iter().enumerate() {
            if model.still.is_some() { last_laid = batch + 1; }
            if batch == 0 && model.cells.is_some() {
                let previous = std::mem::replace(&mut pic.level, model.placed);
                if prefix && previous == model.placed && previous != 0 && model.instances.len() == 1
                    && runs.first().is_some_and(|run| run.batch == 0 && run.range == (0..1))
                    && model.draw_radius().is_none_or(|r| {
                        let tr = &model.instances[0];
                        volume(Vec3::from_slice(tr), reach(tr, r))
                    }) {
                    if let Some(c) = camera.as_mut() {
                        let (ranges, drawn) = c.ranges(model, &mut pic.ranges, &mut pic.sections, &mut pic.drawn);
                        level_ranges = Some(ranges);
                        triangles += drawn as u64;
                    } else { triangles += u64::from(model.triangles()); }
                    cursor = (1, 1);
                    continue;
                }
            } else if batch == 0 { pic.level = 0; }
            if prefix && model.instances.is_empty() && model.still.is_none()
                && runs.get(cursor.0).is_none_or(|run| run.batch != batch) {
                continue;
            }
            let mut entry = saved.as_mut().map(|entries| &mut entries[batch]);
            let reusable = entry.is_some() && model.range_at.is_some() && model.placed != 0 && model.demand.is_none()
                && model.pose.is_none() && model.cells.is_none() && model.tints.is_empty()
                && model.dimmed.is_empty() && model.masks.is_empty();
            if let Some(old) = entry.as_deref_mut() && reusable && old.placed == model.placed
                && old.range_at == model.range_at && old.own_light == model.own_light
                && (old.exact.is_none() || old.exact == projection)
                && camera.as_ref().is_none_or(|c| c.unchanged(old.checked, &old.watched))
            {
                if !old.seen.is_empty() && let Some(scale) = detail {
                    model.changes.open(scale.eye).keep(&old.seen, now);
                }
                if prefix && old.start == cursor {
                    cursor.0 += old.runs.len();
                    cursor.1 += old.rows.len();
                } else {
                    if prefix {
                        runs.truncate(cursor.0);
                        placements.truncate(cursor.1);
                        prefix = false;
                    }
                    keep_joins &= batch >= pic.through && model.still.is_none();
                    old.start = (runs.len(), placements.len());
                    let base = placements.len() as u32;
                    placements.extend_from_slice(&old.rows);
                    runs.extend(old.runs.iter().cloned().map(|mut run| {
                        run.range = run.range.start + base .. run.range.end + base;
                        run
                    }));
                }
                triangles += old.triangles;
                distant += old.skipped;
                walled += old.walled;
                group_rejected += old.grouped;
                stand_in_instances += old.stand;
                if old.unseen { unseen.push(batch); }
                if let Some(c) = &mut camera {
                    c.stats.models_hidden += old.hidden;
                    old.checked = c.last_change;
                }
                continue;
            }
            if prefix {
                runs.truncate(cursor.0);
                placements.truncate(cursor.1);
                prefix = false;
            }
            keep_joins &= batch >= pic.through && model.still.is_none();
            let mut entry = entry.and_then(|e| {
                e.placed = 0;
                e.seen.clear();
                e.watched.clear();
                reusable.then_some(e)
            });
            let (mut watched, mut seen) = match entry.as_deref_mut() {
                Some(e) => (Some(&mut e.watched), Some(&mut e.seen)),
                None => (None, None),
            };
            let baseline = (runs.len(), triangles, distant, walled, group_rejected, stand_in_instances,
                camera.as_ref().map_or(0, |c| c.stats.models_hidden));
            let mut changing = false;
            if model.instances.is_empty() { continue; }
            if model.count == 0 && (detail.is_none() || model.levels().is_empty()) {
                continue;
            }
            if sun && !model.casts_sun_shadow {
                continue;
            }
            if part.is_some_and(|(flags, wanted)| flags[batch] != wanted) { continue; }
            let laid = model.still.is_some();
            let away = std::cell::Cell::new(false);
            let coverage = |i:usize| model.coverage.get(i).copied().unwrap_or(-1.);
            let shadow_only = |i: usize| fade && model.masks.get(i) == Some(&SHADOW_ONLY);
            let mut keep_model = |i:usize,tr: &[f32; 12]| {
                if shadow_only(i) { return false; }
                let alpha=coverage(i);
                if alpha==0. {distant+=1; return false;}
                let center = Vec3::from_slice(tr);
                if let Some(radius) = model.draw_radius() {
                    let r = reach(tr, radius);
                    if model.cells.is_some() || model.pose.is_some() {
                        // Size limits apply to props, never to the level itself.
                        volume(center, r)
                    } else if (laid && !volume(center, r)) || (!model.guest && camera.as_mut().is_some_and(|c| c.check(center, r, watched.as_deref_mut()))) {
                        away.set(true);
                        false
                    } else {
                        keep(model, tr, center, r, alpha>=0., &mut distant, &mut walled)
                    }
                } else {
                    true
                }
            };
            let groups = model
                .radius
                .filter(|_| model.instances.len() >= GROUP)
                .map(|radius| {
                    model.groups.get_or_init(|| {
                        model
                            .instances
                            .chunks(GROUP)
                            .map(|chunk| Group::bound(chunk, radius))
                            .collect()
                    })
                });
            let candidates = model
                .instances
                .chunks(GROUP)
                .enumerate()
                .filter(|(i, chunk)| {
                    if let Some(bounds) = groups {
                        let g = &bounds[*i];
                        if g.center.is_finite()
                            && g.radius.is_finite()
                            && !volume(g.center, g.radius)
                        {
                            group_rejected += chunk.len();
                            return false;
                        }
                    }
                    true
                })
                .flat_map(|(i, chunk)| {
                    chunk
                        .iter()
                        .enumerate()
                        .map(move |(j, tr)| (i * GROUP + j, tr))
                });
            let tint = |i: usize| model.tints.get(i).copied().unwrap_or([1.; 3]);
            let own = |i: usize| [model.own_light, model.dimmed.get(i).copied().unwrap_or(0.)];
            let start = placements.len() as u32;
            if let Some(d) = &model.demand && !model.levels().is_empty() {
                let bound=model.actor_radius();
                for (i,tr) in model.instances.iter().enumerate() {
                    if shadow_only(i) { continue; }
                    let center=Vec3::from_slice(tr);
                    let radius=bound.map(|rad|reach(tr,rad));
                    if radius.is_some_and(|rad|!volume(center,rad)) {continue;}
                    let grown=reach(tr,1.);
                    let demand::Picked{level,before}=d.pick(model,projection,center,radius,grown,fade,r.extent().height);
                    let mut draw=|level:Option<usize>,mask:Option<f32>| {
                        let start=placements.len() as u32;
                        let mut instance=packed(tr,true,tint(i),own(i));
                        if let Some(mask)=mask {instance[12]=mask;}
                        placements.push(instance);
                        let run=VisibleRun{batch,stand_in:level,range:start..start+1};
                        triangles+=u64::from(mesh_for(models,&run).triangles());
                        stand_in_instances+=usize::from(level.is_some());
                        runs.push(run);
                    };
                    if let Some((before,t))=before {
                        let [near,far]=detail_masks(t);
                        draw(before,Some(near));
                        draw(level,Some(far));
                    } else {
                        draw(level,None);
                    }
                }
                continue;
            }
            if let (Some(scale), Some(radius)) = (detail, model.radius)
                && !model.stand_ins.is_empty()
            {
                if buckets.len() < model.stand_ins.len() {
                    buckets.resize_with(model.stand_ins.len(), Vec::new);
                }
                let mut changes = (fade && !scale.mirror && !scale.parallel)
                    .then(|| model.changes.open(scale.eye));
                for (i, tr) in candidates {
                    let center = Vec3::from_slice(tr);
                    let r = reach(tr, radius);
                    if !keep_model(i,tr) {
                        continue;
                    }
                    let mut scale=scale;
                    if let Some(f)=model.haze_scale.get(i) {scale.focal_scale*=f*f;}
                    let (level, before) = match &mut changes {
                        Some(state) => {
                            if let Some(list) = &mut seen { list.push(i); }
                            state.step(i, now, model.stand_ins.len(),
                                |old| scale.settle(center, r, &model.stand_ins, old))
                        }
                        None => (scale.select(center, r, &model.stand_ins).map_or(0, |k| k + 1), None),
                    };
                    let mut draw = |level: usize, mask: Option<f32>| {
                        let level = model.there(level);
                        // Empty versions still participate in selection and fades. Never
                        // enqueue them for colour, depth, shadows, marks or indirect draws.
                        let selected = level.checked_sub(1).map_or(model, |k| &model.stand_ins[k].batch);
                        if selected.count == 0 { return; }
                        let mut row = packed(tr, false, tint(i), own(i));
                        if let Some(mask) = mask { row[12] = mask; }
                        if fade { row[12] = coverage_mask(row[12], coverage(i)); }
                        match level.checked_sub(1) {
                            None => placements.push(row),
                            Some(k) => buckets[k].push(row),
                        }
                    };
                    if let Some((before, t)) = before {
                        changing = true;
                        let [goes, comes] = detail_masks(t);
                        draw(before, Some(goes));
                        draw(level, Some(comes));
                    } else {
                        draw(level, None);
                    }
                }
                let end = placements.len() as u32;
                triangles += u64::from(end - start) * u64::from(model.triangles());
                if start != end {
                    runs.push(VisibleRun {
                        batch,
                        stand_in: None,
                        range: start..end,
                    });
                }
                for (k, stand_in) in model.stand_ins.iter().enumerate() {
                    let bucket = &mut buckets[k];
                    if !bucket.is_empty() {
                        let s_start = placements.len() as u32;
                        placements.append(bucket);
                        let s_end = placements.len() as u32;
                        let count = s_end - s_start;
                        stand_in_instances += count as usize;
                        triangles += u64::from(count) * u64::from(stand_in.batch.triangles());
                        runs.push(VisibleRun {
                            batch,
                            stand_in: Some(k),
                            range: s_start..s_end,
                        });
                    }
                }
            } else {
                if model.count == 0 { continue; }
                placements.extend(
                    candidates
                        .filter(|(i, tr)| keep_model(*i,tr))
                        .filter_map(|(i, tr)| {
                            let mut instance = packed(tr, model.indices.is_some() && !model.joined, tint(i), own(i));
                            if let Some(&mask) = model.masks.get(i) {
                                if fade {
                                    instance[12] = mask;
                                } else if (mask > -8. && mask < -2.) || mask<= -65544. {
                                    // Only the nearer rig casts a shadow during a fade.
                                    return None;
                                }
                            }
                            if fade {instance[12]=coverage_mask(instance[12],coverage(i));}
                            Some(instance)
                        }),
                );
                let end = placements.len() as u32;
                if start != end && model.cells.is_some() && let Some(c) = camera.as_mut() {
                    let (ranges, drawn) = c.ranges(model, &mut pic.ranges, &mut pic.sections, &mut pic.drawn);
                    level_ranges = Some(ranges);
                    triangles += drawn as u64;
                } else {
                    triangles += u64::from(end - start) * u64::from(model.triangles());
                }
                runs.push(VisibleRun {
                    batch,
                    stand_in: None,
                    range: start..end,
                });
            }
            let missed = away.get() && model.instances.len() == 1;
            if missed { unseen.push(batch); }
            if let Some(e) = entry && !changing {
                e.start = (baseline.0, start as usize);
                e.exact = if walls.is_empty() && anchor.is_some_and(|(planes, eye)|
                    Stationary::clear_of_edges(&planes, eye, model, size, detail)) { None } else { projection };
                e.placed = model.placed;
                e.range_at = model.range_at;
                e.own_light = model.own_light;
                e.checked = camera.as_ref().map_or(0, |c| c.last_change);
                e.rows.clear();
                e.rows.extend_from_slice(&placements[start as usize..]);
                e.runs.clear();
                e.runs.extend(runs[baseline.0..].iter().cloned().map(|mut run| {
                    run.range = run.range.start - start .. run.range.end - start;
                    run
                }));
                e.triangles = triangles - baseline.1;
                e.skipped = distant - baseline.2;
                e.walled = walled - baseline.3;
                e.grouped = group_rejected - baseline.4;
                e.stand = stand_in_instances - baseline.5;
                e.hidden = camera.as_ref().map_or(0, |c| c.stats.models_hidden) - baseline.6;
                e.unseen = missed;
            }
        }
        if prefix { runs.truncate(cursor.0); placements.truncate(cursor.1); }
        demand::flush(r, models, &runs);
        let joins = if last_laid == 0 { still::Joins::default() }
            else if keep_joins && last_laid == pic.through { std::mem::take(&mut pic.joins) }
            else { std::mem::take(&mut pic.joins).refresh(models, &runs, &placements, unseen) };
        let upload = if last_laid == 0 { &placements } else {
            // Uploaded rows of joined objects are relative to their baked
            // position. Leave the untouched prefix in the staging vector.
            let keep = if keep_joins && last_laid == pic.through { cursor.1.min(pic.joined.len()) } else { 0 };
            still::rows(models, &runs, &placements, &mut pic.joined, keep);
            &pic.joined
        };
        pic.retained = cursor.1;
        pic.through = last_laid;
        let keep = if keep_joins { cursor.1 * std::mem::size_of::<[f32; ROW]>() } else { 0 };
        let buffer = stream.upload_with(r, "visible placements", bytemuck::cast_slice(upload), w::BufferUsages::VERTEX, keep);
        stream.picture = Some(pic);
        Self {
            buffer,
            runs,
            indirect: None,
            lamp_tiles: vec![],
            level_ranges,
            triangles,
            skipped: distant,
            walled,
            group_rejected,
            stand_in_instances,
            placements,
            joins,
        }
    }
    fn colour_model_draws(&self, models: &[Batch]) -> usize {
        self.runs.iter().filter(|run| !run.range.is_empty()).map(|run| {
            let batch = mesh_for(models, run);
            if let Some(ranges) = self.level_ranges.as_ref().filter(|_| batch.cells.is_some()) {
                return ranges.iter().map(Vec::len).sum();
            }
            batch.painted.as_ref().map_or(1, |painted| {
                painted.sections.iter().filter(|(span, _)| span.start < span.end.min(batch.count))
                    .map(|(_, surface)| if surface.blend { run.range.len() } else { 1 }).sum()
            })
        }).sum()
    }
    fn draw_section(&self, pass: &mut w::RenderPass, batch: &Batch, section: usize,
                    span: std::ops::Range<u32>, instances: std::ops::Range<u32>) {
        if !batch.hiding.tiles.is_empty()
            && let Some((_, spans)) = self.lamp_tiles.iter().find(|(i, _)| *i == instances.start) {
            for part in spans {
                add_work(1, part.len());
                pass.draw_indexed(part.clone(), 0, instances.clone());
            }
            return;
        }
        if self.indirect.as_ref().is_some_and(|v| v.draw(pass,instances.clone(),section,batch.indices.is_some(),span.len())) {
            return;
        }
        if batch.cells.is_some() && let Some(ranges) = &self.level_ranges {
            for range in &ranges[section] {
                add_work(1, range.len() * instances.len());
                pass.draw(range.clone(), instances.clone());
            }
        } else {
            add_work(1, span.len() * instances.len());
            if batch.indices.is_some() { pass.draw_indexed(span, 0, instances); } else { pass.draw(span, instances); }
        }
    }
    /// The see-through surfaces of every placement in view, the farthest first, so
    /// each is mixed over what lies behind it. They are sorted by where each model
    /// stands, which cannot settle two that pass through each other.
    fn draw_see_through(
        &self,
        pass: &mut w::RenderPass,
        models: &[Batch],
        glass: &Glass,
        pipelines: &[Later; 2],
        scene: &w::BindGroup,
    ) {
        let Some(buffer) = &self.buffer else { return };
        let mut bound = None;
        for &(_, run_idx, at) in &glass.order {
            let batch = mesh_for(models, &self.runs[run_idx]);
            let Some(painted) = &batch.painted else { continue };
            let rounded = usize::from(batch.normals.is_some());
            if bound != Some(rounded) {
                pass.set_pipeline(&pipelines[rounded].required());
                pass.set_bind_group(0, scene, &[]);
                pass.set_vertex_buffer(1, buffer.slice(..));
                bound = Some(rounded);
            }
            pass.set_vertex_buffer(0, batch.mesh.slice(..));
            pass.set_vertex_buffer(2, painted.uv.slice(..));
            if let Some(normals) = &batch.normals {
                pass.set_vertex_buffer(3, normals.slice(..));
            }
            if let Some(indices) = &batch.indices {
                pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            }
            for (i, (span, surface)) in painted.sections.iter().enumerate() {
                if !surface.blend { continue; }
                let span = span.start..span.end.min(batch.count);
                if span.is_empty() {
                    continue;
                }
                pass.set_bind_group(1, &surface.group, &[]);
                self.draw_section(pass, batch, i, span, at..at + 1);
            }
        }
    }
    fn draw(&self, pass: &mut w::RenderPass, models: &[Batch], which: Draw) {
        self.draw_filtered(pass, models, which, None, None);
    }
    /// Wind needs the painted vertex stream even on a solid caster. Only a
    /// section with an alpha cutoff needs a fragment stage in a shadow map.
    fn draw_shadow(&self, pass: &mut w::RenderPass, models: &[Batch],
                   programs: &[w::RenderPipeline; 2], group: &w::BindGroup) {
        pass.set_bind_group(0, group, &[]);
        self.draw_filtered(pass, models, Draw::Cutout, None, Some(SurfacePass::Shadow(programs)));
    }
    /// Decide once for both camera passes, before indirect draws get offsets.
    /// A decal or a fading placement in a field need only change its own
    /// shader. Split consecutive ranges, keeping the instance buffer and all
    /// depth ties in the original order.
    fn camera_surfaces(&mut self, models: &[Batch], slots: &[bool], u: &[f32], breeze: Breeze, pic: &mut Picture) -> Vec<SurfaceUse> {
        let decals = &mut pic.decals;
        decals.clear();
        decals.extend(visibility::decals(&u[STAMPS_AT..SURFACE_AT]));
        let cuts = u[SKY_AT + 10] > 0. || u[CUTS_AT + 11] + u[CUTS_AT + 15] > 0.;
        let eye = Vec3::from_slice(&u[56..]);
        let body = Vec3::from_slice(&u[48..]) - eye;
        let axis = body.normalize_or_zero();
        let length = body.length();
        let mut uses = std::mem::take(&mut pic.uses);
        uses.clear();
        let first = &mut pic.first;
        first.clear();
        let runs = &mut pic.split;
        runs.clear();
        for original in &self.runs {
            let mut run = original.clone();
            first.push(uses.len());
            let batch = mesh_for(models, &run);
            let rows = &self.placements[run.range.start as usize..run.range.end as usize];
            let radius = models[run.batch].draw_radius();
            if let Some(slot) = batch.painted.as_ref().and_then(|p| p.vertex_layer)
                && slots.get(slot) == Some(&true) && !rows.is_empty() {
                let mut start = run.range.start;
                let mut previous = None;
                for (index, row) in run.range.clone().zip(rows) {
                    let fade = row[12] < 0.;
                    let mut masked = cuts || fade;
                    let mut decaled = false;
                    let character = u[37] > 0. && row[12] <= 0.25 && !masked;
                    if character || !decals.is_empty() {
                        let at = Vec3::from_slice(row);
                        let r = radius.map_or(f32::INFINITY, |radius| {
                            let r = reach(row[..12].try_into().unwrap(), radius);
                            if batch.sways { breeze.sway_radius(r) } else { r }
                        });
                        // character_cut only affects the segment from eye to body.
                        let along = (at - eye).dot(axis);
                        masked |= character && along + r >= 0. && along - r <= length;
                        decaled = decals.iter().any(|&(p, d)| at.distance_squared(p) <= (r + d) * (r + d));
                    }
                    let need = SurfaceUse { masked, layer: !fade && !decaled, decaled };
                    if let Some(old) = previous && old != need {
                        if runs.is_empty() { runs.extend_from_slice(&self.runs[..first.len() - 1]); }
                        runs.push(VisibleRun { range: start..index, ..run });
                        uses.push(old);
                        start = index;
                    }
                    previous = Some(need);
                }
                run.range.start = start;
                uses.push(previous.unwrap());
            } else {
                let decaled = !decals.is_empty() && radius.is_none_or(|r| rows.iter().any(|p| {
                    touched(p[..12].try_into().unwrap(), r, decals.as_slice())
                }));
                let masked = cuts || u[37] > 0. || rows.iter().any(|p| p[12] < 0.);
                uses.push(SurfaceUse { masked, layer: false, decaled });
            }
            if !runs.is_empty() { runs.push(run); }
        }
        if !runs.is_empty() {
            std::mem::swap(&mut self.runs, runs);
            self.joins.renumber(first, self.runs.len());
            pic.divided = true;
        }
        uses
    }
    /// The things that lie still, as few long runs. The rest is for `draw_filtered`.
    fn draw_joined<'p>(&self, pass: &mut w::RenderPass, models: &[Batch], which: Draw, choice: Option<SurfacePass<'p>>,
                       bound: &mut Option<&'p w::RenderPipeline>) {
        for g in &self.joins.groups {
            let Some(first) = g.spans.first() else { continue };
            let batch = mesh_for(models, &self.runs[first.run]);
            let Some(painted) = &batch.painted else { continue };
            // A solid shadow needs places alone. Holes are drawn once more, by `Cutout`.
            let coords = match which {
                Draw::All | Draw::Solid => false,
                Draw::Painted if batch.normals.is_none() => true,
                Draw::Rounded if batch.normals.is_some() => true,
                Draw::PaintedDepth | Draw::Cutout => true,
                _ => continue,
            };
            pass.set_vertex_buffer(0, batch.mesh.slice(..));
            if let Some(indices) = &batch.indices { pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32); }
            if coords { pass.set_vertex_buffer(2, painted.uv.slice(..)); }
            if let Some(normals) = batch.normals.as_ref().filter(|_| which == Draw::Rounded) {
                pass.set_vertex_buffer(3, normals.slice(..));
            }
            let of = |s: &still::Span| {
                let painted = mesh_for(models, &self.runs[s.run]).painted.as_ref().expect("a laid batch has surfaces");
                (&painted.sections[s.section].1, painted.cutout)
            };
            let wanted = |s: &still::Span| match which {
                Draw::Solid => !of(s).1,
                Draw::Cutout => of(s).1,
                _ => true,
            };
            let instances = g.instances();
            // The pipeline, and the surface where the program looks at it.
            let like = |s: &still::Span| {
                if !coords { return (None, 0); }
                let (surface, _) = of(s);
                let program = choice.map(|c| std::ptr::from_ref(c.program(s.run, surface)));
                let looks = choice.is_none_or(|c| c.looks(surface));
                (program, if looks { s.surface } else { 0 })
            };
            g.runs(wanted, like, |s, span| {
                if coords {
                    let (surface, _) = of(s);
                    if let Some(choice) = choice {
                        let pipeline = choice.program(s.run, surface);
                        if bound.replace(pipeline).is_none_or(|old| !std::ptr::eq(old, pipeline)) {
                            pass.set_pipeline(pipeline);
                        }
                    }
                    pass.set_bind_group(1, &surface.group, &[]);
                }
                add_work(1, span.len());
                pass.draw_indexed(span, 0, instances.clone());
            });
        }
    }
    fn draw_filtered(&self, pass: &mut w::RenderPass, models: &[Batch], which: Draw, scenery: Option<bool>,
                     choice: Option<SurfacePass>) {
        let Some(buffer) = &self.buffer else { return };
        pass.set_vertex_buffer(1, buffer.slice(..));
        let mut bound = None;
        if scenery != Some(true) { self.draw_joined(pass, models, which, choice, &mut bound); }
        for (k, run) in self.runs.iter().enumerate() {
            if run.range.is_empty() || self.joins.has(k) {
                continue;
            }
            if scenery.is_some_and(|s| s != models[run.batch].scenery) { continue; }
            let batch = mesh_for(models, run);
            let holes = batch.painted.as_ref().filter(|p| p.cutout);
            let painted = match which {
                Draw::All => None,
                Draw::Plain if batch.painted.is_none() => None,
                Draw::Solid if holes.is_none() => None,
                Draw::Painted if batch.normals.is_none() => batch.painted.as_ref(),
                Draw::Rounded if batch.normals.is_some() => batch.painted.as_ref(),
                Draw::PaintedDepth => batch.painted.as_ref(),
                Draw::Cutout if holes.is_some() => holes,
                _ => continue,
            };
            if painted.is_none() && matches!(which, Draw::Painted | Draw::Rounded | Draw::PaintedDepth) {
                continue;
            }
            pass.set_vertex_buffer(0, batch.mesh.slice(..));
            if let Some(indices) = &batch.indices {
                pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            }
            let Some(painted) = painted else {
                if batch.still.is_some() && let Some(painted) = &batch.painted {
                    // Others lie in the same buffers.
                    for (i, (span, _)) in painted.sections.iter().enumerate() {
                        self.draw_section(pass, batch, i, span.clone(), run.range.clone());
                    }
                    continue;
                }
                self.draw_section(pass, batch, 0, 0..batch.count, run.range.clone());
                continue;
            };
            pass.set_vertex_buffer(2, painted.uv.slice(..));
            if let Some(normals) = batch.normals.as_ref().filter(|_| which == Draw::Rounded) {
                pass.set_vertex_buffer(3, normals.slice(..));
            }
            // See-through sections wait for their own pass. Their shadows do not.
            let solid = matches!(which, Draw::Painted | Draw::Rounded | Draw::PaintedDepth);
            let single = batch.cells.is_none() && self.indirect.as_ref().is_none_or(|v| !v.ready.get());
            let mut sections = painted.sections.iter().enumerate().peekable();
            while let Some((i, (span, surface))) = sections.next() {
                // `show_triangles` can hide the end of a batch.
                let mut span = span.start..span.end.min(batch.count);
                // Depth asks for no surface without holes, so all of those are one draw.
                if single && !surface.blend && choice.is_some_and(|c| !c.looks(surface)) {
                    while let Some((_, (next, _))) = sections.next_if(|(_, (next, s))| next.start == span.end && !s.cutout && !s.blend) {
                        span.end = next.end.min(batch.count).max(span.end);
                    }
                }
                if !span.is_empty() && !(solid && surface.blend) {
                    if let Some(choice) = choice {
                        let pipeline = choice.program(k, surface);
                        if bound.replace(pipeline).is_none_or(|old| !std::ptr::eq(old, pipeline)) {
                            pass.set_pipeline(pipeline);
                        }
                    }
                    pass.set_bind_group(1, &surface.group, &[]);
                    self.draw_section(pass, batch, i, span, run.range.clone());
                }
            }
        }
    }
}
thread_local! {
    static WORK: std::cell::Cell<(usize, ModelWork)> = const { std::cell::Cell::new((0, [[0; 2]; 3])) };
    /// The same sums for the trace, which asks at its own time.
    static TRACED: std::cell::Cell<ModelWork> = const { std::cell::Cell::new([[0; 2]; 3]) };
}
/// Draw commands and triangles sent for models in one frame: to the sun's and lamps'
/// shadow maps, to the depth before the colour, and to the colour. A placement the card
/// itself leaves out counts too.
pub type ModelWork = [[u64; 2]; 3];
/// What follows is sent to this one of the three.
fn work_for(pass: usize) {
    WORK.with(|w| w.set((pass, w.get().1)));
}
fn add_work(draws: usize, corners: usize) {
    WORK.with(|w| {
        let (pass, mut sums) = w.get();
        sums[pass][0] += draws as u64;
        sums[pass][1] += corners as u64 / 3;
        w.set((pass, sums));
        TRACED.with(|t| {
            let mut sums = t.get();
            sums[pass][0] += draws as u64;
            sums[pass][1] += corners as u64 / 3;
            t.set(sums);
        });
    });
}
/// The sums since the trace last asked.
pub(crate) fn take_traced_work() -> ModelWork {
    TRACED.with(std::cell::Cell::take)
}
/// The sums since the last call.
pub(crate) fn take_work() -> ModelWork {
    WORK.with(|w| w.replace((0, [[0; 2]; 3])).1)
}
struct FallbackDepth {
    ground: w::RenderPipeline,
    ground_group: w::BindGroup,
    plain: w::RenderPipeline,
    plain_group: w::BindGroup,
    painted: w::RenderPipeline,
}

/// The placement's bounding sphere meets one of the decals' spheres.
fn touched(tr: &[f32; 12], radius: f32, decals: &[(Vec3, f32)]) -> bool {
    let (at, own) = (Vec3::from_slice(tr), reach(tr, radius));
    decals.iter().any(|&(p, r)| at.distance_squared(p) <= (own + r) * (own + r))
}
#[test]
fn a_decal_touches_a_placement_by_its_scaled_bounds() {
    let tr = |x: f32, size: f32| scale_and_turn([x, 0., 0., size, 1., 1., 0.]);
    let decals = [(Vec3::ZERO, 2.)];
    assert!(touched(&tr(2.9, 1.), 1., &decals) && !touched(&tr(3.1, 1.), 1., &decals));
    assert!(touched(&tr(3.9, 2.), 1., &decals) && !touched(&tr(4.1, 2.), 1., &decals));
    assert!(!touched(&tr(0., 1.), 1., &[]));
}
#[derive(Clone, Copy, PartialEq)]
struct SurfaceUse {
    masked: bool,
    layer: bool,
    decaled: bool,
}
/// Select a pipeline for each section without changing draw order.
#[derive(Clone, Copy)]
enum SurfacePass<'a> {
    /// Keep section order, including ties on the same depth.
    Colour {
        full: &'a w::RenderPipeline,
        lean: Option<&'a w::RenderPipeline>,
        /// For plain surfaces while the whole scene is a closed room.
        room: Option<&'a w::RenderPipeline>,
        layer: Option<&'a w::RenderPipeline>,
        uses: &'a [SurfaceUse],
    },
    /// Opaque, camera cuts and fades, or material alpha.
    Depth { programs: &'a [w::RenderPipeline; 3], uses: &'a [SurfaceUse] },
    Shadow(&'a [w::RenderPipeline; 2]),
}
impl<'a> SurfacePass<'a> {
    /// The program for a section with this surface, in run `k`.
    fn program(&self, k: usize, surface: &crate::paint::Surface) -> &'a w::RenderPipeline {
        match *self {
            Self::Shadow([whole, alpha]) => {
                if surface.cutout { alpha } else { whole }
            }
            Self::Depth { programs: [whole, masked, alpha], uses } => {
                if surface.cutout { alpha }
                else if uses[k].masked { masked }
                else { whole }
            }
            Self::Colour { full, lean, room, layer, uses } => {
                if uses[k].layer { layer.unwrap_or(full) }
                else if uses[k].decaled || surface.rare() { full }
                else { room.filter(|_| surface.suits_closed_room()).or(lean).unwrap_or(full) }
            }
        }
    }
    /// Whether that program looks at the surface.
    fn looks(&self, surface: &crate::paint::Surface) -> bool {
        surface.cutout || matches!(self, Self::Colour { .. })
    }
}
/// Which batches a pass draws. Colour passes split them into those without
/// surfaces, those with surfaces shaded by their faces and those shaded by their
/// own normals. The shadow pass splits them into those whose whole mesh casts and
/// those with holes cut by a surface's alpha.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Draw {
    All,
    Plain,
    Painted,
    Rounded,
    PaintedDepth,
    Solid,
    Cutout,
}
#[test]
fn cull_uses_scaled_bounds_and_webgpu_near_plane() {
    let planes = crate::scene::frustum(Mat4::IDENTITY);
    assert!(intersects(&planes, &scale_and_turn([1.4, 0., 0.5, 2., 2., 2., 0.]), 0.25));
    assert!(!intersects(&planes, &scale_and_turn([1.4, 0., 0.5, 1., 1., 1., 0.]), 0.25));
    assert!(!intersects(&planes, &scale_and_turn([0., 0., -0.5, 1., 1., 1., 0.]), 0.25));
    // One stretched axis is enough to keep an instance: the bound is its longest.
    assert!(intersects(&planes, &scale_and_turn([1.4, 0., 0.5, 1., 1., 2., 0.]), 0.25));
    // A full transform is bounded by its longest axis, whichever way it points.
    let sheared = |reach: f32| {
        let mut tr = [0.; 12];
        tr[..3].copy_from_slice(&[1.5, 0., 0.5]);
        tr[3..].copy_from_slice(&[1., 0., 0., reach, 1., 0., 0., 0., 1.]);
        tr
    };
    assert!(!intersects(&planes, &sheared(0.), 0.25));
    assert!(intersects(&planes, &sheared(2.), 0.25));
}
#[derive(Default)]
pub(crate) struct Skinning {
    pub(crate) defer: std::cell::Cell<bool>,
    requested: std::cell::Cell<usize>,
    /// Positions alone, and positions with normals.
    pipelines: [std::cell::OnceCell<w::ComputePipeline>; 2],
    queue: std::cell::RefCell<Option<Vec<(w::BindGroup, u32, bool)>>>,
    /// Poses on their way to the card with the next drawing.
    pub(crate) ahead: std::cell::RefCell<Vec<w::CommandBuffer>>,
    /// Milliseconds spent on figure versions, and since when.
    versions: std::cell::Cell<Option<(std::time::Instant, f32)>>,
}
impl Skinning {
    /// The time now, unless this frame's share for figure versions is used up.
    fn version_time(&self, most: f32) -> Option<std::time::Instant> {
        let now = std::time::Instant::now();
        match self.versions.get() {
            Some((from, spent)) if now - from < std::time::Duration::from_millis(12) => (spent < most).then_some(now),
            _ => {
                self.versions.set(Some((now, 0.)));
                Some(now)
            }
        }
    }
    fn version_spent(&self, since: std::time::Instant) {
        if let Some((from, spent)) = self.versions.get() {
            self.versions.set(Some((from, spent + since.elapsed().as_secs_f32() * 1000.)));
        }
    }
}
/// Tests read the posed figure back.
const POSED_READ: w::BufferUsages = if cfg!(test) { w::BufferUsages::COPY_SRC } else { w::BufferUsages::empty() };
/// Immutable geometry shared across pose variants of the same rig.
struct BindPose {
    shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    vertices: u32,
    count: u32,
    vertex: w::Buffer,
    indices: w::Buffer,
}
impl BindPose {
    fn upload(r: &Renderer, skin: &gw_assets::skin::Skin) -> Self {
        Self::measured(r, skin, skin_bounds::Shape::measure(skin))
    }

    fn measured(
        r: &Renderer,
        skin: &gw_assets::skin::Skin,
        shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    ) -> Self {
        Self::raw(r, &skin.vertices, &skin.indices, shape)
    }

    fn raw(
        r: &Renderer,
        vertices: &[[[f32; 4]; 5]],
        indices: &[u32],
        shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    ) -> Self {
        Self::packed(r, &bind_pose::pack(vertices), indices, shape)
    }

    fn packed(
        r: &Renderer,
        vertices: &[bind_pose::Packed],
        indices: &[u32],
        shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    ) -> Self {
        let d = r.device();
        let vertex = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("bind pose"),
            contents: bytemuck::cast_slice(vertices),
            usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST,
        });
        let index = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("skin indices"),
            contents: bytemuck::cast_slice(indices),
            usage: w::BufferUsages::INDEX,
        });

        Self {
            shape,
            vertices: vertices.len() as u32,
            count: indices.len() as u32,
            vertex,
            indices: index,
        }
    }
}
/// A fixed skin with texture fingerprints calculated on the import worker.
pub struct PreparedSkin {
    shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    skin: gw_assets::skin::Skin,
    packed: Vec<bind_pose::Packed>,
    images: crate::paint::Images,
    keep_compact_materials: bool,
    versions: Option<std::sync::Arc<figure_versions::Versions>>,
}

impl PreparedSkin {
    pub fn new(skin: gw_assets::skin::Skin) -> Self {
        Self::for_tier(skin, crate::renderer::Tier::requested())
    }
    /// Select on the loading worker when the renderer mode was chosen explicitly.
    pub fn for_mode(skin: gw_assets::skin::Skin, compact: bool) -> Self {
        use crate::renderer::Tier;
        Self::for_tier(skin, if compact { Tier::Compact } else { Tier::Full })
    }
    pub fn for_tier(mut skin: gw_assets::skin::Skin, tier: crate::renderer::Tier) -> Self {
        let versions = if tier == crate::renderer::Tier::Compact { None }
            else { figure_versions::Versions::of(&skin) };
        let images = crate::paint::Images::prepare(std::mem::take(&mut skin.textures), tier, &skin.materials);
        Self { shape: skin_bounds::Shape::measure(&skin), packed: bind_pose::pack(&skin.vertices), skin, images, keep_compact_materials: false, versions }
    }

    /// Import skin maps with the cap and thumbnail cache of the receiving renderer.
    pub fn for_renderer(
        mut skin: gw_assets::skin::Skin, settings: &crate::paint::SkinImages,
    ) -> anyhow::Result<Self> {
        let versions = figure_versions::Versions::of(&skin);
        let images = crate::paint::Images::prepare_skin(
            std::mem::take(&mut skin.textures), settings, &skin.materials,
        )?;
        Ok(Self { shape: skin_bounds::Shape::measure(&skin), packed: bind_pose::pack(&skin.vertices), skin, images, keep_compact_materials: false, versions })
    }

    /// Keep the same compact material coverage as a directly painted skin.
    pub fn keep_compact_materials(mut self) -> Self {
        self.keep_compact_materials = true;
        self
    }

    pub fn upload(self, r: &Renderer) -> anyhow::Result<SkinModel> {
        let Self { shape, skin, packed, images, keep_compact_materials, versions } = self;
        let versions = versions.filter(|_| !r.is_compact());
        let vertices = skin.vertices.len() as u32;
        let count = skin.indices.len() as u32;
        let painted = if r.is_compact() && !keep_compact_materials
            && !skin.materials.iter().any(|m| m.cutoff.is_some() || m.blend) {
            None
        } else if skin_is_textured(&skin) {
            let surfaces = images.upload(r, &skin.materials)?;
            if let Some(v) = &versions { v.painted_with(&surfaces); }
            let runs = sections(&skin.sections, &surfaces)?;
            Some(crate::paint::Painted::new(r, vertices, count, &skin.uvs, &skin.uv1, &runs)
                .map_err(anyhow::Error::msg)?)
        } else {
            Some(crate::paint::Painted::plain(r, vertices, count))
        };
        if let Some(v) = &versions {
            while v.upload_next(r) {}
        }
        Ok(SkinModel {
            bind: BindPose::packed(r, &packed, &skin.indices, shape),
            skeleton: skin.into_skeleton(),
            painted,
            versions,
            posed: Default::default(),
        })
    }
}

/// Immutable inputs for actors wearing the same outfit. A distinct palette,
/// output mesh, placement and set of normals belong to each animated body.
pub struct SkinModel {
    bind: BindPose,
    skeleton: gw_assets::skin::Skin,
    painted: Option<crate::paint::Painted>,
    versions: Option<std::sync::Arc<figure_versions::Versions>>,
    /// Posed normals and vertices made ahead for the first figure.
    posed: std::sync::Mutex<Option<[w::Buffer; 2]>>,
}

impl SkinModel {
    pub fn instance(&self, r: &Renderer) -> (gw_assets::skin::Skin, Animator, Batch) {
        let ready = self.posed.lock().unwrap().take();
        let (animator, mut batch) = Animator::posed_by(
            r, self.skeleton.joint_names().len(), &self.bind, true, ready);
        batch.painted.clone_from(&self.painted);
        if let (Some(d), Some(versions)) = (&batch.demand, &self.versions) { d.follow(versions.clone()); }
        (self.skeleton.clone(), animator, batch)
    }
}

pub struct Animator {
    pose: Option<std::sync::Arc<skin_bounds::Pose>>,
    demand: Option<std::sync::Arc<demand::Deform>>,
    group: w::BindGroup,
    palette: w::Buffer,
    groups: u32,
    vertices: u32,
    rounded: bool,
    /// The bind vertices on the GPU, shared by every pose variant of one rig.
    bind: w::Buffer,
}
impl Animator {
    /// Give the character another build: the skin's vertices after
    /// `Skin::reshape` moved them by a set of shape-key weights. The next
    /// `update` poses the new shape, so a weight that changes this frame shows
    /// this frame. Positions and, for a smooth batch, the normals follow. The
    /// skin must be the one this was made from, with nothing added since.
    ///
    /// ```ignore
    /// skin.reshape(&weights);
    /// animator.reshape(r, &skin.vertices);
    /// let mut palette = clip.sample(seconds);
    /// skin.fit(&mut palette);
    /// animator.update(r, &palette);
    /// ```
    pub fn reshape(&self, r: &Renderer, vertices: &[[[f32; 4]; 5]]) {
        if let Some(pose) = &self.pose {
            pose.reshaped();
        }
        assert_eq!(self.bind.size(), std::mem::size_of::<bind_pose::Packed>() as u64 * vertices.len() as u64, "another skin's vertices");
        r.queue()
            .write_buffer(&self.bind, 0, bytemuck::cast_slice(&bind_pose::pack(vertices)));
    }
    pub fn new(r: &Renderer, skin: &gw_assets::skin::Skin) -> (Self, Batch) {
        Self::variant(r, skin, &BindPose::upload(r, skin), false)
    }
    /// As `new`, with the batch shaded by the skin's own normals as the pose moves
    /// them, so a rounded body loses its facets. `Skin::rounded` tells whether a
    /// skin was authored that way; a faceted one looks the same either way and
    /// costs a little more here.
    pub fn smooth(r: &Renderer, skin: &gw_assets::skin::Skin) -> (Self, Batch) {
        let (animator, batch) = Self::variant(r, skin, &BindPose::upload(r, skin), true);
        let plain =
            crate::paint::Painted::plain(r, skin.vertices.len() as u32, skin.indices.len() as u32);
        (animator, batch.painted_as(&plain))
    }
    /// A smooth variant still needs surfaces from `painted_as` before it is drawn.
    fn variant(
        r: &Renderer,
        skin: &gw_assets::skin::Skin,
        bind: &BindPose,
        rounded: bool,
    ) -> (Self, Batch) {
        Self::posed_by(r, skin.joint_names().len(), bind, rounded, None)
    }
    fn posed_normals(d: &w::Device, vertices: u64) -> w::Buffer {
        d.create_buffer(&w::BufferDescriptor {
            label: Some("skinned normals"),
            size: vertices.max(1) * 12,
            usage: w::BufferUsages::VERTEX | w::BufferUsages::STORAGE | POSED_READ,
            mapped_at_creation: false,
        })
    }
    fn posed_vertices(d: &w::Device, vertices: u64) -> w::Buffer {
        d.create_buffer(&w::BufferDescriptor {
            label: Some("skinned vertices"),
            size: vertices * 24,
            usage: w::BufferUsages::VERTEX | w::BufferUsages::STORAGE | POSED_READ,
            mapped_at_creation: false,
        })
    }
    /// `ready` holds the posed normals and vertices if they were made ahead.
    fn posed_by(r: &Renderer, joints: usize, bind: &BindPose, rounded: bool,
                ready: Option<[w::Buffer; 2]>) -> (Self, Batch) {
        // A fixed skin may already have released its CPU geometry.
        let vertices = u64::from(bind.vertices);
        let d = r.device();
        let pipeline = r.skinning.pipelines[usize::from(rounded)].get_or_init(|| {
            let shader = d.create_shader_module(w::ShaderModuleDescriptor {
                label: Some("skinning"),
                source: w::ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
            });
            d.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some("skinning"),
                layout: None,
                module: &shader,
                entry_point: Some(if rounded { "skin_rounded" } else { "skin" }),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let (normals, mesh) = match ready {
            Some([normals, mesh]) => (rounded.then_some(normals), mesh),
            None => (rounded.then(|| Self::posed_normals(d, vertices)), Self::posed_vertices(d, vertices)),
        };
        let palette = d.create_buffer(&w::BufferDescriptor {
            label: Some("joint transforms"),
            size: joints as u64 * 64,
            usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![
            w::BindGroupEntry {
                binding: 0,
                resource: bind.vertex.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: palette.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 2,
                resource: mesh.as_entire_binding(),
            },
        ];
        if let Some(normals) = &normals {
            entries.push(w::BindGroupEntry {
                binding: 3,
                resource: normals.as_entire_binding(),
            });
        }
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            layout: &pipeline.get_bind_group_layout(0),
            label: Some("skin"),
            entries: &entries,
        });
        let pose = bind.shape.as_ref().map(skin_bounds::Pose::new);
        let demand = demand::Deform::new(&group, &palette, bind.vertices, rounded);
        (
            Self {
                pose: pose.clone(),
                demand: Some(demand.clone()),
                group,
                palette,
                groups: bind.vertices.div_ceil(64),
                vertices: bind.vertices,
                rounded,
                bind: bind.vertex.clone(),
            },
            Batch {
                own_light: 0.,
                mesh: mesh.into(),
                indices: Some((&bind.indices).into()),
                joined: false,
                count: bind.count,
                source: None,
                scenery: false,
                casts_sun_shadow: true,
                instances: vec![],
                placed: 0,
                range_at: None,
                spinning: false,
                sways: false,
                tints: vec![],
                dimmed: vec![],
                groups: Default::default(),
                // Animated vertices can leave bind-pose bounds.
                radius: None,
                pose,
                guest: false,
                demand: Some(demand),
                vertices: bind.vertices,
                masks: vec![],
                coverage: vec![],
                haze_scale: vec![],
                changes: Default::default(),
                pose_sphere: None,
                hiding: Default::default(),
                cells: None,
                painted: None,
                normals: normals.map(Into::into),
                stand_ins: vec![],
                still: None,
                kept: None,
            },
        )
    }
    pub fn update(&self, r: &Renderer, matrices: &[Mat4]) {
        if let Some(pose) = &self.pose {
            pose.update(matrices);
        }
        let cols = std::sync::Arc::new(matrices.iter().map(Mat4::to_cols_array).collect::<Vec<_>>());
        assert_eq!(self.palette.size(), cols.len() as u64 * 64);
        r.skinning.requested.set(r.skinning.requested.get().wrapping_add(1));
        if let Some(demand) = &self.demand {
            demand.pose_versions(r, self.pose.as_ref(), &cols);
            if r.skinning.defer.get() {
                demand.queue(r,cols);
                return;
            }
            demand.clear();
        }
        r.metrics.skin_vertices.set(r.metrics.skin_vertices.get() + self.vertices as usize);
        r.upload_buffer(&self.palette, bytemuck::cast_slice(cols.as_slice()));
        if let Some(queue) = r.skinning.queue.borrow_mut().as_mut() {
            queue.push((self.group.clone(), self.groups, self.rounded));
        } else {
            Self::submit(r, std::iter::once((&self.group, self.groups, self.rounded)));
        }
    }
    /// Take the palette of the figure this is a simpler version of.
    fn follow(&self, r: &Renderer, cols: &demand::Palette) {
        if let Some(demand) = &self.demand && r.skinning.defer.get() {
            demand.queue_version(cols);
            return;
        }
        r.upload_buffer(&self.palette, bytemuck::cast_slice(cols.as_slice()));
        let job = (self.group.clone(), self.groups, self.rounded);
        if let Some(queue) = r.skinning.queue.borrow_mut().as_mut() {
            queue.push(job);
        } else {
            Self::submit(r, std::iter::once((&job.0, job.1, job.2)));
        }
    }
    fn submit<'a>(r: &Renderer, jobs: impl Iterator<Item = (&'a w::BindGroup, u32, bool)>) {
        r.submit(Self::commands(r, jobs));
    }
    fn commands<'a>(r: &Renderer, jobs: impl Iterator<Item = (&'a w::BindGroup, u32, bool)>) -> w::CommandBuffer {
        let mut encoder = r.device().create_command_encoder(&Default::default());
        r.skin_pass(&mut encoder, |pass| {
            let mut bound = None;
            for (group, count, rounded) in jobs {
                if bound != Some(rounded) {
                    pass.set_pipeline(
                        r.skinning.pipelines[usize::from(rounded)]
                            .get()
                            .expect("animator belongs to another device"),
                    );
                    bound = Some(rounded);
                }
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(count, 1, 1);
            }
        });
        encoder.finish()
    }
    /// Submit all pose updates for one renderer together. Emit one final pose
    /// per rig and finish the batch before drawing. Nested scopes join the outer one.
    pub fn batch(r: &Renderer, pose: impl FnOnce()) -> usize {
        let cell = &r.skinning.queue;
        let start=r.skinning.requested.get();
        if cell.borrow().is_some() {
            pose();
            return r.skinning.requested.get().wrapping_sub(start);
        }
        struct Guard<'a>(&'a Skinning);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.queue.take();
            }
        }
        let _guard = Guard(&r.skinning);
        cell.replace(Some(vec![]));
        pose();
        let jobs = cell.take().unwrap();
        if !jobs.is_empty() {
            Self::submit(r, jobs.iter().map(|(group, n, rounded)| (group, *n, *rounded)));
        }
        r.skinning.requested.get().wrapping_sub(start)
    }
}

#[derive(Clone, Copy)]
pub struct Sight {
    pub eye: Vec3,
    pub forward: Vec3,
}
impl Sight {
    const OFFSET_RATE: f32 = 0.47;
    const OFFSET_MAX: f32 = 1.25;
    pub const SHOULDER_KNEE: f32 = Self::OFFSET_MAX / Self::OFFSET_RATE;
    pub fn shoulder(player: Vec3, yaw: f32, pitch: f32, distance: f32) -> Self {
        let forward = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let head = player + Vec3::Y * 1.63;
        let lateral = Vec3::new(yaw.cos(), 0., yaw.sin())
            * (distance * Self::OFFSET_RATE).min(Self::OFFSET_MAX);
        let eye = head - forward * distance + lateral;
        Self {
            eye,
            forward: (head + forward * 2.3 - eye).normalize(),
        }
    }
}
/// Whether a landscape on this adapter is made with the compact lighting programs.
/// WARP has failed in the full terrain/material pass on hosted Windows.
/// Leave real GPUs on the normal path. The override allows direct comparison.
pub fn compact_lighting(adapter: &w::AdapterInfo) -> bool {
    std::env::var("GW_COMPACT_LIGHTING").map_or(
        adapter.backend == w::Backend::Dx12 && adapter.device_type == w::DeviceType::Cpu,
        |v| v=="1",
    )
}
pub fn map_projection(player: Vec3, span: f32) -> Mat4 {
    let h = span * (SIZE.height as f32 / SIZE.width as f32);
    let view = Mat4::look_at_rh(player + Vec3::new(0., 140., 95.), player, Vec3::Y);
    Mat4::orthographic_rh(-span, span, -h, h, 0.1, 500.) * view
}
#[derive(Clone, Copy)]
pub enum Camera<'a> {
    Map { heading: f32, span: f32 },
    Scene { rig: Rig, models: &'a [Batch] },
    Walk { sight: Sight, models: &'a [Batch] },
}
/// Encode an opaque water vertex in the terrain material channel. Supply
/// depth in metres. The two UV channels anchor ripples across tile reloads.
pub fn water_layer(depth: f32) -> f32 {
    -2. - if depth.is_finite() {
        depth.clamp(0., 64.)
    } else {
        0.
    }
}
/// Night controls in linear colour. Set both fields to zero for an empty sky.
#[derive(Clone, Copy, Debug, Default)]
pub struct NightSky {
    pub stars: f32,
    pub band: Vec3,
}

mod compact;
struct Full {
    plants: Option<scatter::plant::Pipelines>,
    decal_views: decals::Textures,
    panorama: environment::Panorama,
    zone_pipeline: Option<(w::RenderPipeline,w::BindGroup)>,
    ground: std::cell::OnceCell<Ground>,
    ground_cut: std::cell::OnceCell<Ground>,
    zone_cut: std::cell::OnceCell<Ground>,
    samples: u32,
    program: std::sync::Arc<crate::renderer::landscape_cache::Program>,
    /// For tiles of plain land under open sky, with its own sky group.
    zone_land: Option<Ground>,
    zone_far: Option<(w::RenderPipeline,w::BindGroup)>,
    zone_depth: Option<(w::RenderPipeline,w::BindGroup)>,
    cell_boxes: w::RenderPipeline,
    scenery: [w::RenderPipeline; 3],
    crack_pipeline: w::RenderPipeline,
    falls: w::RenderPipeline,
    material_array: w::Texture,
    billboards: w::RenderPipeline,
    particle_group: w::BindGroup,
    effect_alpha: w::RenderPipeline,
    effect_add: w::RenderPipeline,
    spell_add: w::RenderPipeline,
    soft_add: w::RenderPipeline,
    soft: std::cell::RefCell<Option<soft::Pass>>,
    field_add: w::RenderPipeline,
    shards: w::RenderPipeline,
    effect_cam_group: w::BindGroup,
    effect_sheets_layout: w::BindGroupLayout,
    effect_sheets_group: w::BindGroup,
    effect_sheet_count: u32,
    terrain_sun: w::RenderPipeline,
    terrain_sun_group: w::BindGroup,
    terrain_far: w::RenderPipeline,
    sun: w::RenderPipeline,
    receiver_mask: w::RenderPipeline,
    sun_group: w::BindGroup,
    shadow: w::TextureView,
    shadow_texture: w::Texture,
    far_texture: w::Texture,
    kept: std::cell::RefCell<kept_shadows::Kept>,
    patches: patches::Pass,
    /// For the simple lighting, whose own programs draw no marks.
    marks: Option<marks::Marks>,
    cascade_faces: w::Buffer,
    cascade_groups: [w::BindGroup; FAR_CASCADES],
    cascade_views: [w::TextureView; FAR_CASCADES],
    prepass: Option<(w::RenderPipeline, w::BindGroup)>,
    props: w::RenderPipeline,
    props_group: w::BindGroup,
    bindings: decals::Bindings,
    surface_depth: Option<[[w::RenderPipeline; 3]; 2]>,
    painted: w::RenderPipeline,
    rounded: w::RenderPipeline,
    /// Opaque graph layers over vertex colours, by scene-local program slot.
    vertex_layers: Vec<bool>,
    layer_colour: Option<[w::RenderPipeline; 2]>,
    /// `painted` and `rounded` without the rare features of a surface.
    /// They may come while the game already runs.
    lean: Option<[Later; 2]>,
    /// As `lean`, for plain surfaces in a closed room. Made when the first such room is drawn.
    room: Option<[Later; 2]>,
    see_through: [Later; 2],
    painted_group: w::BindGroup,
    painted_sun: [w::RenderPipeline; 2],
    lamp_shadow: w::RenderPipeline,
    painted_lamp: [w::RenderPipeline; 2],
    lamp_faces: w::Buffer,
    lamp_groups: Vec<w::BindGroup>,
    lamp_views: Vec<w::TextureView>,
    light_cells: w::Texture,
    light_cells_sent: std::cell::RefCell<Option<(crate::lights::Footprints, crate::lights::Cells)>>,
    painted_sun_group: w::BindGroup,
    fallback_depth: Option<FallbackDepth>,
    sky: w::RenderPipeline,
    sky_group: w::BindGroup,
}
/// CPU work for a replacement height field. Reuse the scratch space across
/// changes to a town, independently of the two sets of graphics buffers.
#[derive(Default)]
pub struct SmoothGround {
    vertices: Vec<[f32; 9]>,
    normals: Vec<Vec3>,
    sorted: Vec<u32>,
    tiles: Option<tiles::Tiles>,
}
impl SmoothGround {
    pub fn prepare(&mut self, indices: &[u32], paint: impl FnOnce(&mut Vec<[f32; 9]>)) {
        paint(&mut self.vertices);
        Self::pack(&mut self.vertices, indices, &mut self.normals);
        self.tiles = Some(tiles::Tiles::build_into(&self.vertices, indices, &mut self.sorted));
    }
    fn pack(vertices: &mut [[f32; 9]], indices: &[u32], normals: &mut Vec<Vec3>) {
        normals.clear();
        normals.resize(vertices.len(), Vec3::ZERO);
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from_slice(&vertices[i as usize]));
            let n = (b - a).cross(c - a);
            if n.y == 0. { continue; }
            for &i in tri { normals[i as usize] += n * n.y.signum(); }
        }
        // Keep the nine-float layout, UVs and layer weights. Only the upload
        // uses the tint slot for slope X/Z and a packed RGB8 tint.
        for (v, &n) in vertices.iter_mut().zip(normals.iter()) {
            if v[6] >= 0. {
                let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u32;
                let rgb = byte(v[3]) | byte(v[4]) << 8 | byte(v[5]) << 16;
                let slope = if n.y > 0. { n / n.y } else { Vec3::Y };
                [v[3], v[4], v[5]] = [slope.x, rgb as f32, slope.z];
            }
        }
    }
}

/// Loose triangles prepared on a loader and sent over as many frames
/// as the existing upload allowance requires.
pub struct PlainUpload {
    mesh: std::sync::Arc<Vec<[f32; 6]>>,
    radius: f32,
    dest: Option<w::Buffer>,
    sent: usize,
}
impl PlainUpload {
    pub fn prepare(mesh: std::sync::Arc<Vec<[f32; 6]>>) -> Option<Self> {
        if mesh.is_empty() { return None; }
        Some(Self { radius: Batch::radius(&mesh), mesh, dest: None, sent: 0 })
    }
    pub fn advance(&mut self, r: &Renderer) -> Option<Batch> {
        use crate::upload::{FRAME_BYTES, buffer, write};
        let bytes = bytemuck::cast_slice(self.mesh.as_slice());
        let dest = self.dest.get_or_insert_with(|| buffer(r.device(), bytes.len(), w::BufferUsages::VERTEX));
        let mut left = FRAME_BYTES;
        if !write(r.queue(), dest, bytes, &mut self.sent, &mut left) { return None; }
        Some(Batch::of_buffer(self.dest.take().unwrap(), self.mesh.len() as u32, self.radius))
    }
}

/// Stage a replacement minimap independently of the visible one. Publish it
/// with its matching terrain, even when the map needs more than one write.
#[derive(Default)]
pub struct OverviewUpload {
    texture: Option<w::Texture>,
    row: u32,
}
impl OverviewUpload {
    pub fn advance(&mut self, r: &Renderer, image: &image::RgbaImage) -> bool {
        let (width, height) = image.dimensions();
        let texture = self.texture.get_or_insert_with(|| r.device().create_texture(&w::TextureDescriptor {
            label: Some("Streaming overview"),
            size: w::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rgba8Unorm,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        }));
        let stride = width * 4;
        let rows = (height - self.row).min((crate::upload::FRAME_BYTES as u32 / stride).max(1));
        let mut dest = texture.as_image_copy();
        dest.origin.y = self.row;
        let start = (self.row * stride) as usize;
        r.queue().write_texture(
            dest, &image.as_raw()[start..start + (rows * stride) as usize],
            w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: Some(rows) },
            w::Extent3d { width, height: rows, depth_or_array_layers: 1 },
        );
        self.row += rows;
        self.row == height
    }
    pub fn install(self, r: &Renderer, land: &mut Landscape) {
        land.overview = overview_bind(r.device(), &land.overlay, &self.texture.expect("prepared overview"));
    }
}

/// Write only into buffers that aren't being displayed. Swap the complete
/// vertex/index pair and its culling ranges in one operation.
#[derive(Default)]
pub struct GroundUpload {
    vertices: Option<w::Buffer>,
    indices: Option<w::Buffer>,
    vertex_at: usize,
    index_at: usize,
}
impl GroundUpload {
    pub fn restart(&mut self) {
        self.vertex_at = 0;
        self.index_at = 0;
    }
    pub fn advance(&mut self, r: &Renderer, land: &mut Landscape, mesh: &mut SmoothGround) -> bool {
        use crate::upload::{FRAME_BYTES, buffer, write};
        let mut left = FRAME_BYTES;
        let mut send = |dest: &mut Option<w::Buffer>, at: &mut usize, bytes: &[u8], usage| {
            if dest.as_ref().is_none_or(|b| b.size() < bytes.len() as u64 || !b.usage().contains(w::BufferUsages::COPY_DST)) {
                *dest = Some(buffer(r.device(), bytes.len(), usage));
            }
            write(r.queue(), dest.as_ref().unwrap(), bytes, at, &mut left)
        };
        if !send(&mut self.vertices, &mut self.vertex_at, bytemuck::cast_slice(&mesh.vertices), w::BufferUsages::VERTEX)
            || !send(&mut self.indices, &mut self.index_at, bytemuck::cast_slice(&mesh.sorted), w::BufferUsages::INDEX) {
            return false;
        }
        std::mem::swap(&mut land.vertices, self.vertices.as_mut().unwrap());
        std::mem::swap(&mut land.indices, self.indices.as_mut().unwrap());
        land.grid_layout = None;
        land.pages.clear();
        land.rock = rock::Skin::default();
        land.relief = None;
        land.last_view.set(None);
        land.tiles = mesh.tiles.take().expect("prepared ground");
        land.count = mesh.sorted.len() as u32;
        land.terrain_bands = Some([-1., 0., 0., 0.]);
        self.restart();
        true
    }
}

pub struct Landscape {
    pub(crate) culling: bool,
    /// Corners up to which equal models share one draw. None for the usual limit.
    pub(crate) model_batches: Option<u32>,
    /// Draws the models of a zone took in one pass, a run drawn together counting once.
    /// 0 where the hidden test did not run.
    pub(crate) model_draws: std::cell::Cell<usize>,
    cracks: Vec<(crate::paint::Surface, w::Buffer, cracks::Chunks)>,
    /// Openings that show another place, as clouds of Gaussians.
    pub panes: crate::panes::Panes,
    water_seconds: f32,
    machines: Option<machines::Machines>,
    pub(crate) wheel_seconds: f32,
    pub surface: surface::Surface,
    pub probes: [surface::Probe; surface::EXTRA_PROBES],
    captures: [Option<Box<bake::BakedProbe>>; surface::EXTRA_PROBES + 1],
    pub lens: Option<crate::lens::Lens>,
    jitter: std::cell::Cell<u32>,
    pub celestial: Option<crate::atmosphere::Sky>,
    pub puddles: f32,
    pub lightning: f32,
    pub breeze: Breeze,
    pub scatter: Option<Scatter>,
    pub(crate) cover: RuleBatches,
    pub atmosphere: crate::atmosphere::Atmosphere,
    streams: std::cell::RefCell<Streams>,
    pub(crate) detail_levels: bool,
    /// Camera stand-ins, placements skipped as too small, and placements sent.
    pub(crate) model_counts: std::cell::Cell<(usize, usize, usize)>,
    pub(crate) model_cpu: std::cell::Cell<[usize; 4]>,
    pub(crate) portal_us: std::cell::Cell<usize>,
    /// Placements the camera view left out as wholly behind a wall.
    pub(crate) models_walled: std::cell::Cell<usize>,
    /// Whether walls hide the models behind them: the switch `walls`.
    pub(crate) walls_hide: bool,
    zone_counts: std::cell::Cell<(u32, bool)>,
    /// Ground tiles in view by program: general, plain land, distant.
    pub(crate) zone_programs: std::cell::Cell<[u32; 3]>,
    last_view: std::cell::Cell<Option<(Mat4, SizeCull, Option<PixelScale>)>>,
    /// Replace with `Particles::new(limit, seed)` before spawning to set the budget.
    pub particles: crate::particles::Particles,
    pub effects: crate::effects::Effects,
    pub vfx: crate::vfx::Vfx,
    pub interface_scale: f32,
    solver: crate::vfx::debris::Solver,
    pub night: bool,
    /// Use the palette's night horizon and zenith. None uses the legacy aurora.
    pub night_sky: Option<NightSky>,
    pub key_direction: Vec3,
    pub twilight: f32,
    /// Seasonal ice along shallow shores, from zero to one. Visual only.
    pub shore_ice: f32,
    /// Still water that reflects a dim sky at grazing angles.
    pub peat_water: bool,
    /// Static fog ellipsoids. Each entry has centre xyz + extinction per metre,
    /// then inverse radii xyz + observer height. Zero extinction ends the list.
    /// Independent of the optional animated volume budget.
    pub fog_banks: [[f32; 8]; 5],
    /// The colours of sun, fill light, sky and haze in the open air.
    pub palette: crate::palette::Palette,
    /// Near plane of the walk camera, in metres. Clamped to 0.02..=2.0;
    /// non-finite values use the default 0.06.
    pub near_distance: f32,
    /// How far the walk camera draws in the open air, in metres. Past it
    /// nothing is drawn, so keep it beyond where the haze hides the ground.
    pub draw_distance: f32,
    /// Skip bounded model instances smaller than this many frame pixels across
    /// in the walk camera, or this many shadow texels across in each sun map.
    /// Clamped to 0..=64; 0 and non-finite values draw everything in view.
    pub cull_below_pixels: f32,
    /// How far sun shadows reach from the player, in metres (half-width of the
    /// covered square). Clamped to 24..=1024; non-finite values use the default 24.
    pub shadow_reach: f32,
    /// Near penumbra growth in texels per metre of blocker separation.
    pub shadow_softness: f32,
    /// Use a fixed four-tap filter instead of blocker search and variable penumbra.
    /// Zero softness always uses the cheapest single comparison.
    pub fixed_shadow_filter: bool,
    /// In scenes with cutouts, restrict sun maps to texels this camera can sample.
    /// Disable before rendering a map for reuse from another camera.
    pub trim_sun_shadows: bool,
    /// Keep the shadows of what stands still from frame to frame (kept_shadows.rs).
    /// Off by default: every caster is drawn in every frame.
    pub keep_shadows: bool,
    /// Draw shadow maps for the sun and the lamps that ask for them (on by default). Without
    /// them a landscape with baked daylight keeps the shadows of its land. May change at any time.
    pub shadow_maps: bool,
    /// On the compact lighting path (`compact_lighting`) the ground and the models read the sun's
    /// near map too, and over a bake it then holds only bodies and props. Off by default: there
    /// only plants read it, and it holds everything. The full path has no use for this.
    pub compact_shadows: bool,
    /// A soft dark patch on whatever lies under each skinned body (patches.rs). Needs
    /// post-processing. May change at any time.
    pub body_patches: bool,
    /// Draw the current terrain into every active directional shadow cascade.
    pub terrain_shadows: bool,
    /// Filter terrain in each light frustum independently. Disable for A/B measurement.
    pub cull_ground_shadows: bool,
    /// Opaque barriers used only for perspective camera visibility.
    pub occluders: Vec<detail::Occluder>,
    /// Use the model GGX sun response for the ground ORM maps.
    pub physical_ground: bool,
    /// Enable parallax occlusion mapping on surfaces with height maps (on by default).
    pub parallax: bool,
    /// Linear RGB albedo multipliers in ground material order, before tile blending.
    /// White by default. Invalid components revert to one.
    pub tile_tints: [Vec3; 6],
    /// Plan terrain uses world projection, in metres per repeat per layer.
    pub(crate) terrain_sizes: Option<[f32; 6]>,
    /// Also multiply tiled albedo by vertex RGB in daylight and interiors.
    /// The simple lighting does so at any hour.
    /// Outside at night the existing vertex lighting multiplier applies instead.
    pub ground_vertex_tint: bool,
    terrain_bands:Option<[f32;4]>,
    grid_layout: Option<(usize, usize)>,
    /// A cave, hall or chamber the player is inside. `None` is the open air.
    pub interior: Option<Interior>,
    /// None preserves full-scene caves. Invalid footprints disable room lighting.
    pub interior_cover: Option<InteriorCover>,
    /// Clear scenery between a third-person camera and its focal character.
    pub cutaway: bool,
    /// Current coverage of the character opening while the camera moves, from 0 to 1.
    pub cutaway_amount: f32,
    /// Outer radius in metres around the character's upright centre segment.
    pub cutaway_radius: f32,
    /// Something solid is within 0.4 m of the eye. Bring the near plane inside the
    /// camera's clearance even when the character opening is off.
    pub wall_near: bool,
    /// The eye is this close to water: the near plane comes no farther than this, metres, so that it
    /// does not cut the sheet off. None leaves it where `near_distance` has it.
    pub water_near: Option<f32>,
    /// Screen-space circular opening in front of the focal character.
    pub window: Option<Window>,
    /// Upright cylinder cut removing roofs and upper floors above the character.
    pub roof_cut: Option<RoofCut>,
    pub access: crate::accessibility::Preferences,
    pub buttons: Option<crate::widgets::Buttons>,
    pub pressed: bool,
    /// Optional local light (world position, radius, linear RGB intensity).
    pub lamp: Option<(Vec3, f32, Vec3)>,
    /// Game-owned point and spot lights, combined with world scenes and effects.
    pub lights: Vec<crate::lights::Light>,
    pub(crate) world_lights: Vec<crate::lights::Light>,
    /// Rectangular area lights sharing the local light grid and shadow budget.
    pub rect_lights: Vec<crate::lights::RectLight>,
    pub(crate) world_rect_lights: Vec<crate::lights::RectLight>,
    pub(crate) daylight: Option<daylight::Daylight>,
    decal_ids: crate::vfx::decal::Images,
    environment: Option<environment::Prepared>,
    hours: Option<environment::Hours>,
    /// Draw the wandering cloud shadows of a zone that has them.
    pub cloud_shadows: bool,
    /// Leave out what costs most of the zone's light on a small machine.
    pub lean_light: bool,
    /// Fraction of each placed level lamp's authored reach. Carried lights
    /// and temporary lights supplied by the game keep their own ranges.
    pub level_lamp_reach: f32,
    cloud_seconds: f64,
    overlay: w::RenderPipeline,
    overview: w::BindGroup,
    /// A temporary chart can stay visible while the underlying terrain moves.
    chart: Option<w::BindGroup>,
    /// A picture filled piece by piece, and whether it stands in for `overview` now.
    sheet: Option<(w::Texture, w::BindGroup)>,
    sheet_shown: bool,
    icons: w::BindGroup,
    icon_texture: w::Texture,
    icon_count: usize,
    art: crate::overlay::ArtGrid,
    atlas: crate::glyphs::Atlas,
    vertices: w::Buffer,
    pub(crate) inside_terrain: bool,
    pages: Vec<TerrainPage>,
    visibility: std::cell::RefCell<Option<visibility::Cull>>,
    /// User distance multiplier for detail transitions, from 0.5 to 2.
    pub detail: f32,
    /// The share of its distance that a zone's plants are drawn to: 1 as authored, 0 none. Only
    /// the plants that dress the ground follow it (level/cover.rs); models and ground don't.
    pub plant_reach: f32,
    /// Pixels a triangle of a model should cover at least, on average. Below that
    /// a coarser version made by the engine takes over: 8 at first. More is
    /// faster and coarser. With 0 only the old rule is left, 48 pixels across
    /// for a heavy model. Versions made by hand never look at it.
    /// GW_TRIANGLE_PIXELS sets the first value, for comparisons.
    pub triangle_pixels: f32,
    /// While a figure with bones is longer than this share of the picture's height,
    /// the size of its triangles does not count and it keeps its best version: a
    /// fifth at first. A version made by hand still comes at its metres. 0 is off.
    /// GW_WHOLE sets the first value of both, for comparisons.
    pub whole_figures: f32,
    /// The same for things without bones.
    pub whole_things: f32,
    rock: rock::Skin,
    relief: Option<relief::Cache>,
    tiles: tiles::Tiles,
    indices: w::Buffer,
    count: u32,
    camera: w::Buffer,
    msaa: std::cell::RefCell<Multisample>,
    full: Option<Box<Full>>,
    compact: Option<compact::Pipelines>,
}
fn fits_in_layers(
    logical_layers: usize,
    tex_w: u32,
    tex_h: u32,
    max_layers: u32,
    gl: bool,
) -> Option<u32> {
    let logical = u32::try_from(logical_layers).ok()?;
    if logical == 0 || logical > max_layers {
        return None;
    }
    let actual = crate::materials::array_layers(logical, tex_w, tex_h, gl);
    (actual <= max_layers).then_some(actual)
}
fn art_capacity_within(
    width: u32,
    height: u32,
    max_side: u32,
    max_layers: u32,
    gl: bool,
) -> usize {
    if width == 0 || height == 0 || width > max_side || height > max_side || max_layers == 0 {
        return 0;
    }
    if gl && max_layers < 2 {
        return 0;
    }
    let max_cols = (max_side / width) as usize;
    let max_rows = (max_side / height) as usize;
    let mut best = 0usize;
    for (c, r) in [
        (max_cols, max_rows),
        (max_cols.saturating_sub(1), max_rows),
        (max_cols, max_rows.saturating_sub(1)),
    ] {
        if c == 0 || r == 0 {
            continue;
        }
        let (tw, th) = (c as u32 * width, r as u32 * height);
        for layers in [max_layers, max_layers.saturating_sub(1)] {
            if fits_in_layers(layers as usize, tw, th, max_layers, gl).is_some() {
                best = best.max(c.saturating_mul(r).saturating_mul(layers as usize));
                break;
            }
        }
    }
    best
}
fn choose_art_grid(
    count: usize,
    width: u32,
    height: u32,
    max_side: u32,
    max_layers: u32,
    gl: bool,
) -> Option<(crate::overlay::ArtGrid, u32)> {
    if count == 0
        || width == 0
        || height == 0
        || width > max_side
        || height > max_side
        || max_layers == 0
    {
        return None;
    }
    if let Some(actual) = fits_in_layers(count, width, height, max_layers, gl) {
        return Some((
            crate::overlay::ArtGrid {
                cols: 1,
                rows: 1,
                width,
                height,
            },
            actual,
        ));
    }
    let max_cols = (max_side / width) as usize;
    let max_rows = (max_side / height) as usize;
    let min_cells = count.div_ceil(max_layers as usize).max(1);
    let mut best: Option<((u32, usize, usize), crate::overlay::ArtGrid, u32)> = None;
    for cols in 1..=max_cols {
        let r0 = min_cells.div_ceil(cols).max(1);
        if r0 > max_rows {
            continue;
        }
        for rows in [r0, r0 + 1] {
            if rows > max_rows || (cols == 1 && rows == 1) {
                continue;
            }
            let per_layer = cols * rows;
            let logical = count.div_ceil(per_layer);
            let tex_w = cols as u32 * width;
            let tex_h = rows as u32 * height;
            let Some(actual) = fits_in_layers(logical, tex_w, tex_h, max_layers, gl) else {
                continue;
            };
            let key = (tex_w.max(tex_h), per_layer, usize::from(cols < rows));
            if best.is_none_or(|(b, _, _)| key < b) {
                best = Some((
                    key,
                    crate::overlay::ArtGrid {
                        cols: cols as u32,
                        rows: rows as u32,
                        width,
                        height,
                    },
                    actual,
                ));
            }
            break;
        }
    }
    best.map(|(_, grid, actual)| (grid, actual))
}
fn icon_origin(grid: crate::overlay::ArtGrid, index: usize) -> w::Origin3d {
    let per_layer = (grid.cols * grid.rows) as usize;
    let within = (index % per_layer) as u32;
    w::Origin3d {
        x: (within % grid.cols) * grid.width,
        y: (within / grid.cols) * grid.height,
        z: (index / per_layer) as u32,
    }
}

#[test]
fn hud_art_replacement_keeps_the_atlas_coordinates() {
    let grid = crate::overlay::ArtGrid { cols: 3, rows: 2, width: 128, height: 64 };
    assert_eq!(icon_origin(grid, 5), w::Origin3d { x: 256, y: 64, z: 0 });
    assert_eq!(icon_origin(grid, 6), w::Origin3d { x: 0, y: 0, z: 1 });
    assert_eq!(icon_origin(grid, 8), w::Origin3d { x: 256, y: 0, z: 1 });
}

fn write_icon_layers(
    r: &Renderer, texture: &w::Texture, grid: crate::overlay::ArtGrid,
    first: usize, layers: &[image::RgbaImage],
) {
    let (width, height) = (grid.width, grid.height);
    for (i, img) in (first..).zip(layers) {
        let mut dest = texture.as_image_copy();
        dest.origin = icon_origin(grid, i);
        r.queue().write_texture(
            dest,
            img.as_raw(),
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

fn icon_group(
    r: &Renderer,
    pipeline: &w::RenderPipeline,
    layers: &[image::RgbaImage],
    atlas: &crate::glyphs::Atlas,
    banner: &image::RgbaImage,
    max_layers: u32,
) -> (w::BindGroup, crate::overlay::ArtGrid, w::Texture) {
    let art = r.device().create_texture_with_data(
        r.queue(),
        &w::TextureDescriptor {
            label: Some("UI artwork"),
            size: w::Extent3d {
                width: banner.width(),
                height: banner.height(),
                depth_or_array_layers: 1,
            },
            dimension: w::TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            format: COLOR,
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        w::util::TextureDataOrder::LayerMajor,
        banner.as_raw(),
    );
    icon_group_with(r, pipeline, layers, atlas, &art, max_layers)
}
/// The same with the artwork on the card already.
fn icon_group_with(
    r: &Renderer,
    pipeline: &w::RenderPipeline,
    layers: &[image::RgbaImage],
    atlas: &crate::glyphs::Atlas,
    art: &w::Texture,
    max_layers: u32,
) -> (w::BindGroup, crate::overlay::ArtGrid, w::Texture) {
    let empty;
    let (requested_count, layers) = if layers.is_empty() {
        empty = image::RgbaImage::new(1, 1);
        (0, std::slice::from_ref(&empty))
    } else {
        (layers.len(), layers)
    };
    let (width, height) = layers[0].dimensions();
    for img in &layers[1..] {
        assert_eq!(img.dimensions(), (width, height));
    }
    let d = r.device();
    let limits = d.limits();
    let max_side = limits.max_texture_dimension_2d;
    let limit_layers = max_layers.min(limits.max_texture_array_layers);
    let gl = r.info.backend == w::Backend::Gl;
    let (grid, depth_or_array_layers) =
        choose_art_grid(layers.len(), width, height, max_side, limit_layers, gl).unwrap_or_else(
            || {
                panic!(
                    "{requested_count} HUD pictures of {width}x{height} do not fit within {limit_layers} texture layers of up to {max_side}x{max_side} texels"
                )
            },
        );
    let texture = d.create_texture(&w::TextureDescriptor {
        label: Some("HUD images"),
        size: w::Extent3d {
            width: width * grid.cols,
            height: height * grid.rows,
            depth_or_array_layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    write_icon_layers(r, &texture, grid, 0, layers);
    let view = texture.create_view(&w::TextureViewDescriptor {
        dimension: Some(w::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = d.create_sampler(&w::SamplerDescriptor {
        mag_filter: w::FilterMode::Linear,
        min_filter: w::FilterMode::Linear,
        ..Default::default()
    });
    let grid_uniform = d.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some("HUD image grid"),
        contents: bytemuck::cast_slice(&[grid.cols, grid.rows, grid.width, grid.height]),
        usage: w::BufferUsages::UNIFORM,
    });
    let group = d.create_bind_group(&w::BindGroupDescriptor {
        label: Some("HUD images"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            w::BindGroupEntry {
                binding: 7,
                resource: w::BindingResource::TextureView(
                    &atlas.texture.create_view(&Default::default()),
                ),
            },
            w::BindGroupEntry {
                binding: 8,
                resource: w::BindingResource::TextureView(&art.create_view(&Default::default())),
            },
            w::BindGroupEntry {
                binding: 5,
                resource: w::BindingResource::TextureView(&view),
            },
            w::BindGroupEntry {
                binding: 6,
                resource: w::BindingResource::Sampler(&sampler),
            },
            w::BindGroupEntry {
                binding: 9,
                resource: grid_uniform.as_entire_binding(),
            },
        ],
    });
    (group, grid, texture)
}
#[test]
fn art_grid_keeps_one_array_when_possible_and_respects_gl_padding() {
    for gl in [false, true] {
        assert_eq!(art_capacity_within(64, 64, 8192, 256, gl), 128 * 128 * 256);
        assert_eq!(art_capacity_within(0, 64, 8192, 256, gl), 0);
        assert_eq!(art_capacity_within(8193, 64, 8192, 256, gl), 0);
        let (untiled, layers) = choose_art_grid(256, 64, 64, 8192, 256, gl).unwrap();
        assert_eq!((untiled.cols, untiled.rows, layers), (1, 1, 256));
        let (tiled, layers) = choose_art_grid(650, 64, 64, 8192, 256, gl).unwrap();
        assert_eq!((tiled.cols, tiled.rows, layers), (2, 2, 163));
    }
    // On GL, 6 square layers need 1 extra padding layer; if the cap is 6, it tiles instead.
    assert_eq!(
        choose_art_grid(6, 64, 64, 8192, 6, false).unwrap(),
        (
            crate::overlay::ArtGrid {
                cols: 1,
                rows: 1,
                width: 64,
                height: 64
            },
            6
        )
    );
    let (gl_six, layers) = choose_art_grid(6, 64, 64, 8192, 6, true).unwrap();
    assert!(gl_six.tiled() && layers <= 6);
    assert_eq!(art_capacity_within(64, 64, 128, 6, true), 20);
    assert!(choose_art_grid(20, 64, 64, 128, 6, true).is_some());
    assert!(choose_art_grid(21, 64, 64, 128, 6, true).is_none());
}
fn effect_sheets_group(
    r: &Renderer,
    layout: &w::BindGroupLayout,
    sheets: &[image::RgbaImage],
) -> (w::BindGroup, u32) {
    let d = r.device();
    let gl = r.info.backend == w::Backend::Gl;
    let (width, height, count) = if sheets.is_empty() {
        (1u32, 1u32, 0u32)
    } else {
        let (w, h) = sheets[0].dimensions();
        assert!(w > 0 && h > 0, "effect sheet image must be non-empty");
        for (i, img) in sheets.iter().enumerate() {
            assert_eq!(
                img.dimensions(),
                (w, h),
                "effect sheet {i} is {}x{}, expected {w}x{h}",
                img.width(),
                img.height()
            );
        }
        (w, h, sheets.len() as u32)
    };
    let array_len = crate::materials::array_layers(count.max(1), width, height, gl);
    let limit = d.limits().max_texture_array_layers;
    assert!(
        count <= limit && array_len <= limit,
        "effect sheet count {count} exceeds device limit of {limit} texture array layers"
    );
    let texture = d.create_texture(&w::TextureDescriptor {
        label: Some("effect sheets"),
        size: w::Extent3d {
            width,
            height,
            depth_or_array_layers: array_len,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if sheets.is_empty() {
        let mut dest = texture.as_image_copy();
        dest.origin.z = 0;
        r.queue().write_texture(
            dest,
            &[255, 255, 255, 255],
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            w::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    } else {
        for (i, img) in sheets.iter().enumerate() {
            let mut dest = texture.as_image_copy();
            dest.origin.z = i as u32;
            r.queue().write_texture(
                dest,
                img.as_raw(),
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                w::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    let view = texture.create_view(&w::TextureViewDescriptor {
        dimension: Some(w::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = d.create_sampler(&w::SamplerDescriptor {
        address_mode_u: w::AddressMode::Repeat,
        address_mode_v: w::AddressMode::ClampToEdge,
        mag_filter: w::FilterMode::Linear,
        min_filter: w::FilterMode::Linear,
        ..Default::default()
    });
    let group = d.create_bind_group(&w::BindGroupDescriptor {
        label: Some("effect sheets"),
        layout,
        entries: &[
            w::BindGroupEntry {
                binding: 7,
                resource: w::BindingResource::TextureView(&view),
            },
            w::BindGroupEntry {
                binding: 8,
                resource: w::BindingResource::Sampler(&sampler),
            },
        ],
    });
    (group, count)
}
/// `drawn`: a picture in the colours it has on a screen, smaller copies of it included, so that it
/// stays still when it is shown small. Else colours as the terrain has them.
fn overview_group(
    r: &Renderer,
    pipeline: &w::RenderPipeline,
    image: &image::RgbaImage,
    drawn: bool,
) -> w::BindGroup {
    let mut levels = 1;
    let mut texels = std::borrow::Cow::Borrowed(image.as_raw());
    if drawn {
        let mut last = std::borrow::Cow::Borrowed(image);
        while last.width().max(last.height()) > 1 {
            let (w, h) = ((last.width() / 2).max(1), (last.height() / 2).max(1));
            last = std::borrow::Cow::Owned(image::imageops::thumbnail(&*last, w, h));
            texels.to_mut().extend_from_slice(last.as_raw());
            levels += 1;
        }
    }
    let texture = r.device().create_texture_with_data(
        r.queue(),
        &w::TextureDescriptor {
            label: Some("Terrain overview"),
            size: w::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
            dimension: w::TextureDimension::D2,
            mip_level_count: levels,
            sample_count: 1,
            format: if drawn { w::TextureFormat::Rgba8UnormSrgb } else { w::TextureFormat::Rgba8Unorm },
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        w::util::TextureDataOrder::LayerMajor,
        &texels,
    );
    overview_bind(r.device(), pipeline, &texture)
}
fn overview_bind(device: &w::Device, pipeline: &w::RenderPipeline, texture: &w::Texture) -> w::BindGroup {
    device.create_bind_group(&w::BindGroupDescriptor {
        label: Some("Terrain overview"),
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[w::BindGroupEntry {
            binding: 0,
            resource: w::BindingResource::TextureView(&texture.create_view(&Default::default())),
        }],
    })
}
impl Landscape {
    /// Body-sized opening, including its soft rim, in metres.
    pub const BODY_RADIUS: f32 = 0.42;

    /// Actual scene sample count after adapter and format negotiation.
    pub fn samples(&self) -> usize {
        if self.msaa.borrow().enabled() { 4 } else { 1 }
    }

    pub(crate) fn set_cracks<'a>(&mut self, r: &Renderer,
        atlases: impl Iterator<Item = (crate::paint::Surface, &'a [cracks::Vertex], cracks::Chunks)>) {
        self.cracks = atlases.map(|(art, vertices, chunks)| {
            let buffer = r.device().create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("crack strips"),
                contents: bytemuck::cast_slice(vertices),
                usage: w::BufferUsages::VERTEX,
            });
            (art, buffer, chunks)
        }).collect();
    }
    pub(crate) fn cut_cracks(&self, r: &Renderer, cut: Option<f32>, hide_ceilings: bool) {
        for (art, _, _) in &self.cracks {
            art.set(r, crate::paint::Parameters {
                custom: [cut.unwrap_or(f32::MAX), hide_ceilings as u8 as f32, 0., 0.],
                ..Default::default()
            }).expect("finite cut height");
        }
    }
    fn walk_projection(&self, overhead: bool) -> Mat4 {
        let (near, far) = self.walk_planes(overhead);
        // Map the far plane to zero directly. Depth32Float then keeps
        // relative precision even with the near plane at two centimetres.
        Sight::projection_from(far, near)
    }
    fn walk_planes(&self, overhead: bool) -> (f32, f32) {
        if self.terrain_sizes.is_some() {
            return (self.near(), self.reach());
        }
        if overhead {
            return (self.near().min(Sight::NEAR), 2048.);
        }
        let far = if self.interior.is_some() && self.interior_cover.is_none() {
            Sight::REACH
        } else if self.night {
            1200f32.max(self.reach())
        } else {
            self.reach()
        };
        (self.near(), far)
    }
    fn near(&self) -> f32 {
        let near = clamped_near(self.near_distance);
        let near = self.water_near.map_or(near, |water| near.min(clamped_near(water)));
        if self.wall_near { MIN_NEAR } else { near }
    }
    fn cull_pixels(&self) -> f32 {
        clamped_cull_pixels(self.cull_below_pixels)
    }
    /// The draw distance the walk camera uses: `draw_distance` between ten
    /// metres and sixteen kilometres, or the usual one if it is not a number.
    fn reach(&self) -> f32 {
        if self.draw_distance.is_finite() {
            self.draw_distance.clamp(10., 16384.)
        } else {
            Sight::REACH
        }
    }
    fn clamped_shadow_reach(&self) -> f32 {
        if self.shadow_reach.is_finite() {
            self.shadow_reach.clamp(24., 1024.)
        } else {
            24.
        }
    }
    /// Half-widths of the far sun cascades beyond the 24 m near map: 0, 1 or 2.
    /// Up to 120 m one extra cascade covers the full reach; past 120 m two split
    /// it at the geometric mean `sqrt(24 * reach)` so both steps keep the same ratio.
    fn far_cascade_halves(&self) -> ([f32; FAR_CASCADES], usize) {
        // Compact programs read no far map, and with a bake it holds what a far map would.
        if !self.shadow_maps || self.full.as_ref().is_some_and(|f| f.bindings.compact || f.bindings.baked.is_some()) {
            return ([0.; FAR_CASCADES], 0);
        }
        let reach = self.clamped_shadow_reach();
        if reach <= 24. {
            ([0., 0.], 0)
        } else if reach <= 120. {
            ([reach, 0.], 1)
        } else {
            ([(24. * reach).sqrt(), reach], 2)
        }
    }
    /// Whether this landscape was made with the compact lighting programs.
    pub fn compact_lighting(&self) -> bool {
        self.full.as_ref().is_some_and(|f| f.bindings.compact)
    }
    /// Whether rings and circles on the ground are drawn as flat bands. Then `vfx.lay` gives them
    /// the floor, once a frame.
    pub fn flat_marks(&self) -> bool {
        self.compact_lighting() && cheaper::on("flat-rings")
    }
    /// How many sun shadow maps are drawn each frame for `shadow_reach` (1, 2 or 3).
    pub fn shadow_cascades(&self) -> usize {
        if self.full.is_none() || !self.shadow_maps { 0 } else { 1 + self.far_cascade_halves().1 }
    }
    /// Replace the linear RGBA terrain raster when a new region streams in.
    pub fn set_overview(&mut self, r: &Renderer, image: &image::RgbaImage) {
        self.overview = overview_group(r, &self.overlay, image, false);
    }
    /// A drawn map in place of the terrain's colours, its south row first as in `set_overview`.
    pub fn set_drawn_overview(&mut self, r: &Renderer, image: &image::RgbaImage) {
        self.overview = overview_group(r, &self.overlay, image, true);
    }

    /// Show the sheet, a picture of `size` pixels that is empty until `write_sheet` fills parts of
    /// it, in place of the overview, or the overview again. The sheet keeps what was written.
    pub fn show_sheet(&mut self, r: &Renderer, size: [u32; 2], shown: bool) {
        self.sheet_shown = shown;
        if !shown || self.sheet.is_some() { return; }
        let texture = r.device().create_texture(&w::TextureDescriptor {
            label: Some("Map sheet"),
            size: w::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            dimension: w::TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            format: w::TextureFormat::Rgba8UnormSrgb,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let group = r.device().create_bind_group(&w::BindGroupDescriptor {
            label: Some("Map sheet"),
            layout: &self.overlay.get_bind_group_layout(1),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&texture.create_view(&Default::default())),
            }],
        });
        self.sheet = Some((texture, group));
    }
    /// Write a square of `side` pixels, sRGB and alpha, into the sheet with its corner at `at`.
    pub fn write_sheet(&self, r: &Renderer, at: [u32; 2], side: u32, rgba: &[u8]) {
        let Some((texture, _)) = &self.sheet else { return };
        let mut dest = texture.as_image_copy();
        dest.origin = w::Origin3d { x: at[0], y: at[1], z: 0 };
        r.queue().write_texture(
            dest,
            rgba,
            w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) },
            w::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
        );
    }
    /// Show a separate chart, or return to the latest terrain overview.
    pub fn set_chart(&mut self, r: &Renderer, chart: Option<&image::RgbaImage>) {
        self.chart = chart.map(|image| overview_group(r, &self.overlay, image, false));
    }
    pub fn has_chart(&self) -> bool { self.chart.is_some() }

    /// What `Overlay::overview` draws from.
    pub(crate) fn map_picture(&self) -> &w::BindGroup {
        let ground = self.chart.as_ref().unwrap_or(&self.overview);
        self.sheet.as_ref().filter(|_| self.sheet_shown).map_or(ground, |s| &s.1)
    }

    /// How many `width` × `height` HUD pictures `set_art` can hold on this renderer's device,
    /// tiling several pictures into each array layer when the set passes the layer limit.
    pub fn art_capacity(r: &Renderer, width: u32, height: u32) -> usize {
        let limits = r.device().limits();
        art_capacity_within(
            width,
            height,
            limits.max_texture_dimension_2d,
            limits.max_texture_array_layers,
            r.info.backend == w::Backend::Gl,
        )
    }

    pub fn set_icons(&mut self, r: &Renderer, layers: &[image::RgbaImage]) {
        self.set_art(r, layers, &image::RgbaImage::new(1, 1))
    }
    pub fn set_art(
        &mut self,
        r: &Renderer,
        layers: &[image::RgbaImage],
        banner: &image::RgbaImage,
    ) {
        let max_layers = r.device().limits().max_texture_array_layers;
        self.set_art_within(r, layers, banner, max_layers)
    }
    /// As [`Self::set_art`], treating `max_layers` (clamped to the device's
    /// `max_texture_array_layers`) as the array-layer limit. For tests and cautious games.
    pub fn set_art_within(
        &mut self,
        r: &Renderer,
        layers: &[image::RgbaImage],
        banner: &image::RgbaImage,
        max_layers: u32,
    ) {
        let (icons, art, texture) = icon_group(r, &self.overlay, layers, &self.atlas, banner, max_layers);
        self.icons = icons;
        self.art = art;
        self.icon_texture = texture;
        self.icon_count = layers.len();
    }

    /// Replace a range of already allocated HUD pictures without rebuilding the atlas or banner.
    pub fn replace_art_layers(&self, r: &Renderer, first: usize, layers: &[image::RgbaImage]) {
        assert!(first <= self.icon_count && layers.len() <= self.icon_count - first);
        assert!(layers.iter().all(|img| img.dimensions() == (self.art.width, self.art.height)));
        write_icon_layers(r, &self.icon_texture, self.art, first, layers);
    }

    /// Upload the sRGB straight-alpha texture array indexed by `effects::Fill::Sheet`.
    /// All layers must share the same size; an empty slice clears sheets so `Fill::Sheet`
    /// draws as `Fill::Soft`.
    pub fn set_effect_sheets(&mut self, r: &Renderer, sheets: &[image::RgbaImage]) {
        let Some(full) = &mut self.full else { return };
        let (group, count) = effect_sheets_group(r, &full.effect_sheets_layout, sheets);
        full.effect_sheets_group = group;
        full.effect_sheet_count = count;
    }

    pub fn new(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[crate::materials::Maps; 6],
    ) -> Self {
        Self::with_msaa(renderer, vertices, indices, maps, true)
    }
    /// Optional work for a launcher after the standing figure's own programs.
    pub fn prepare_blending(&self) {
        if let Some(full) = &self.full {
            for variant in &full.see_through { variant.required(); }
        }
    }

    /// The standing figure has opaque or alpha-tested surfaces. A genuine
    /// blended accessory can still ask for its exact program at the first draw.
    pub fn for_figure(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32], maps: &[crate::materials::Maps; 6],
    ) -> Self {
        let multisample = std::env::var("GW_MSAA").as_deref() != Ok("1");
        let depth = std::env::var("GW_DEPTH_PREPASS").as_deref() != Ok("0");
        Self::configured_materials(renderer, vertices, indices, maps, multisample, depth, None, &[], None, None, true)
            .expect("embedded terrain maps")
    }
    pub fn new_with_progress(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[crate::materials::Maps; 6], progress: Option<&Progress>,
    ) -> Self {
        Self::try_with_msaa_with_progress(renderer, vertices, indices, maps, true, progress)
            .expect("embedded terrain maps")
    }
    /// Choose 4x MSAA or native single-sample rendering without rescaling the HUD.
    pub fn with_msaa(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[crate::materials::Maps; 6],
        multisample: bool,
    ) -> Self {
        Self::try_with_msaa(renderer, vertices, indices, maps, multisample)
            .expect("embedded terrain maps")
    }
    pub fn try_with_msaa(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[[&[u8]; 3]; 6],
        multisample: bool,
    ) -> Result<Self, String> {
        Self::try_with_msaa_with_progress(renderer, vertices, indices, maps, multisample, None)
    }
    pub fn try_with_msaa_with_progress(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[[&[u8]; 3]; 6], multisample: bool, progress: Option<&Progress>,
    ) -> Result<Self, String> {
        let multisample = match std::env::var("GW_MSAA").as_deref() {
            Ok("1") => false,
            Ok("4") => true,
            _ => multisample,
        };
        let depth_prepass = std::env::var("GW_DEPTH_PREPASS").as_deref() != Ok("0");
        Self::try_configured_with_progress(
            renderer,
            vertices,
            indices,
            maps,
            multisample,
            depth_prepass,
            progress,
        )
    }

    /// Explicit pipeline configuration for repeatable rendering comparisons.
    pub fn configured(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[crate::materials::Maps; 6],
        multisample: bool,
        depth_prepass: bool,
    ) -> Self {
        Self::try_configured(
            renderer,
            vertices,
            indices,
            maps,
            multisample,
            depth_prepass,
        )
        .expect("embedded terrain maps")
    }
    /// Empty ground slices are valid for floating levels and model-only scenes.
    pub fn try_configured(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[[&[u8]; 3]; 6],
        multisample: bool,
        depth_prepass: bool,
    ) -> Result<Self, String> {
        Self::try_configured_with_progress(renderer, vertices, indices, maps, multisample, depth_prepass, None)
    }
    pub fn try_configured_with_progress(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[[&[u8]; 3]; 6], multisample: bool, depth_prepass: bool, progress: Option<&Progress>,
    ) -> Result<Self, String> {
        Self::configured_materials(renderer, vertices, indices, maps, multisample, depth_prepass, None, &[], progress, None, false)
    }
    /// Optional trusted WGSL expression of type vec3f with rgb, uv, p, time
    /// and params in scope. All painted surfaces in this landscape share it.
    pub fn with_albedo(
        renderer: &Renderer,
        vertices: &[[f32; 9]],
        indices: &[u32],
        maps: &[[&[u8]; 3]; 6],
        multisample: bool,
        depth_prepass: bool,
        expression: Option<&str>,
    ) -> Result<Self, String> {
        Self::configured_materials(renderer, vertices, indices, maps, multisample, depth_prepass, expression, &[], None, None, false)
    }

    /// Install a bounded MaterialX library for this scene. Surface::material_slot selects
    /// a graph independently for each draw. Unassigned models use the normal paint path.
    pub fn with_materials(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[[&[u8]; 3]; 6], multisample: bool, depth_prepass: bool,
        programs: &[&crate::materialx::Program],
    ) -> Result<Self, String> {
        Self::with_materials_with_progress(renderer, vertices, indices, maps, multisample, depth_prepass, programs, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_materials_with_progress(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[[&[u8]; 3]; 6], multisample: bool, depth_prepass: bool,
        programs: &[&crate::materialx::Program], progress: Option<&Progress>,
    ) -> Result<Self, String> {
        Self::configured_materials(renderer, vertices, indices, maps, multisample, depth_prepass, None, programs, progress, None, false)
    }

    pub(crate) fn for_zone(renderer: &Renderer, terrain: &gw_assets::blockout::TerrainData, maps: &[[&[u8]; 3]; 6], progress: Option<&Progress>) -> Result<Self,String> {
        Self::configured_materials(renderer, &[], &[], maps, false, true, None, &[], progress, Some(terrain), false)
    }

    #[allow(clippy::too_many_arguments)]
    fn configured_materials(
        renderer: &Renderer, vertices: &[[f32; 9]], indices: &[u32],
        maps: &[[&[u8]; 3]; 6], multisample: bool, depth_prepass: bool,
        expression: Option<&str>, programs: &[&crate::materialx::Program], progress: Option<&Progress>, zone: Option<&gw_assets::blockout::TerrainData>,
        figure: bool,
    ) -> Result<Self, String> {
        if !indices.len().is_multiple_of(3) || indices.iter().any(|&i| i as usize >= vertices.len()) {
            return Err("ground indices must be complete triangles referencing existing vertices".into());
        }
        if let Some(p) = progress { p.step("Building terrain"); }
        let d = renderer.device();
        let multisample = (multisample && !renderer.lean()) || renderer.edges() == crate::renderer::Edges::Samples;
        let buffer = |contents: &[u8], usage| {
            d.create_buffer_init(&w::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let camera = buffer(
            &[0; UNIFORMS * 4],
            w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
        );

        let overlay = canvas::pipeline(d, multisample && renderer.scene_format() == COLOR);

        let atlas = crate::glyphs::Atlas::new(renderer);
        let (icons, art, icon_texture) = icon_group(
            renderer,
            &overlay,
            &[image::RgbaImage::new(1, 1)],
            &atlas,
            &image::RgbaImage::new(1, 1),
            d.limits().max_texture_array_layers,
        );
        let (tiles, sorted) = tiles::Tiles::build(vertices, indices);

        let (full, compact) = if renderer.lean() {
            (None, Some(compact::Pipelines::new(renderer, &camera, maps, multisample)?))
        } else {
            let full = Self::full_pipelines(renderer, maps, multisample, depth_prepass,
                expression, programs, &camera, progress, zone, figure)?;
            // Known to be drawn, so create it while loading.
            if zone.is_none() {full.ground(renderer, false);}
            (Some(Box::new(full)), None)
        };
        let first = |name: &str, usual: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(usual);
        let whole = first("GW_WHOLE", 0.2);
        Ok(Self {
            full, compact,
            culling: true,
            model_batches: None,
            model_draws: Default::default(),
            fixed_shadow_filter: false,
            parallax: true,
            cracks: vec![],
            panes: Default::default(),
            detail_levels: true,
            model_counts: Default::default(),
            model_cpu: Default::default(),
            portal_us: Default::default(),
            models_walled: Default::default(),
            walls_hide: cheaper::on("walls"),
            zone_counts: Default::default(),
            zone_programs: Default::default(),
            tiles,
            inside_terrain: false,
            pages: Vec::new(),
            detail: 1.,
            plant_reach: 1.,
            whole_figures: whole,
            whole_things: whole,
            triangle_pixels: first("GW_TRIANGLE_PIXELS", 8.),
            visibility: Default::default(),
            rock: rock::Skin::default(),
            relief: None,
            cover: RuleBatches::default(),
            environment: None,
            hours: None,
            cloud_shadows: true,
            lean_light: false,
            level_lamp_reach: 1.,
            cloud_seconds: 0.,
            daylight: None,
            shadow_maps: true,
            compact_shadows: false,
            body_patches: false,
            terrain_shadows: false,
            cull_ground_shadows: true,
            occluders: vec![],
            night: false,
            night_sky: None,
            key_direction: Vec3::new(-0.7, 0.65, 0.3),
            twilight: 0.,
            shore_ice: 0.,
            peat_water: false,
            fog_banks: Default::default(),
            palette: Default::default(),
            near_distance: Sight::NEAR,
            draw_distance: Sight::REACH,
            cull_below_pixels: 0.,
            shadow_reach: 24.,
            shadow_softness: 0.,
            trim_sun_shadows: true,
            keep_shadows: false,
            physical_ground: false,
            tile_tints: [Vec3::ONE; 6],
            terrain_sizes: None,
            ground_vertex_tint: false,
            terrain_bands:None,
            grid_layout: None,
            interior: None,
            interior_cover: None,
            cutaway: false,
            cutaway_amount: 1.,
            cutaway_radius: Self::BODY_RADIUS,
            wall_near: false,
            water_near: None,
            window: None,
            roof_cut: None,
            access: Default::default(),
            buttons: None,
            pressed: false,
            lamp: None,
            lights: Vec::new(),
            world_lights: Vec::new(),
            rect_lights: Vec::new(),
            world_rect_lights: Vec::new(),
            water_seconds: 0.,
            machines: None,
            wheel_seconds: 0.,
            surface: Default::default(),
            probes: Default::default(),
            captures: Default::default(),
            lens: None,
            jitter: Default::default(),
            celestial: None,
            puddles: 0.,
            lightning: 0.,
            breeze: Default::default(),
            atmosphere: Default::default(),
            streams: Default::default(),
            scatter: None,
            last_view: Default::default(),
            particles: crate::particles::Particles::new(2048, 1),
            effects: crate::effects::Effects::new(),
            vfx: crate::vfx::Vfx::default(),
            interface_scale: 1.,
            solver: Default::default(),
            decal_ids: Default::default(),
            overview: overview_group(renderer, &overlay, &image::RgbaImage::new(1, 1), false),
            chart: None,
            sheet: None,
            sheet_shown: false,
            icons,
            icon_texture,
            icon_count: 1,
            art,
            atlas,
            overlay,
            vertices: buffer(bytemuck::cast_slice(vertices), w::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&sorted), w::BufferUsages::INDEX),
            count: indices.len() as u32,
            camera,
            msaa: Multisample::for_landscape(renderer, renderer.extent(), multisample, renderer.scene_format()).into(),
        })
    }
    fn full_pipelines(
        renderer: &Renderer, maps: &[[&[u8]; 3]; 6], multisample: bool, depth_prepass: bool,
        expression: Option<&str>, programs: &[&crate::materialx::Program], camera: &w::Buffer,
        progress: Option<&Progress>, zone: Option<&gw_assets::blockout::TerrainData>,
        figure: bool,
    ) -> Result<Full, String> {
        let d = renderer.device();
        let mut desc = shader();
        let w::ShaderSource::Wgsl(source) = &desc.source else {
            unreachable!()
        };
        if !programs.is_empty() {
            desc.source =
                w::ShaderSource::Wgsl(crate::materialx::install(source, programs)?.into());
        } else if let Some(expr) = expression {
            if expr.contains([';', '{', '}']) {
                return Err("expected a single colour expression".into());
            }
            desc.source = w::ShaderSource::Wgsl(
                source
                    .replace("return rgb; // GAME_ALBEDO", &format!("return ({expr});"))
                    .into(),
            );
        }
        // The visibility pass sorts the tiles, and it needs indirect draws.
        let land = if let w::ShaderSource::Wgsl(general) = &desc.source
            && zone.is_some() && renderer.indirect && cheaper::on("open-land") {
            open_land::source(general)
        } else { None };
        let room = if let w::ShaderSource::Wgsl(general) = &desc.source
            && zone.is_none() && depth_prepass && cheaper::on("closed-room") && cheaper::on("lean-models") {
            closed_room::source(general)
        } else { None };
        let label = desc.label;
        let program = renderer.landscape_program(desc)?;
        let shader = &program.module;
        // HDR when the renderer has post-processing. The HUD then gets its own pass.
        let format = renderer.scene_format();
        let vertex = w::VertexBufferLayout {
            array_stride: 24,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3],
        };
        let instances = w::VertexBufferLayout {
            array_stride: 4 * ROW as u64,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![2=>Float32x3,3=>Float32x3,4=>Float32x3,6=>Float32x3,8=>Float32,10=>Float32x3,13=>Float32x2],
        };
        let compact = compact_lighting(&renderer.info);
        let described = |program: &std::sync::Arc<crate::renderer::landscape_cache::Program>, layout: Option<&w::PipelineLayout>,
                         vs: &str, fs: &str, buffers: &[w::VertexBufferLayout], then: &mut dyn FnMut(&w::RenderPipelineDescriptor)| {
            let shader = &program.module;
            let translucent = vs == "vs_particle" || fs.ends_with("_blend");
            let (depth_only, visible, shadow) = (
                matches!(fs, "fs_depth" | "fs_whole_depth" | "fs_painted_depth" | "fs_painted_depth_soft" | "fs_box"),
                matches!(fs, "fs_visible" | "fs_painted_visible" | "fs_rounded_visible" | "fs_painted_lean" | "fs_rounded_lean"
                    | "fs_painted_layer" | "fs_rounded_layer")
                    || (depth_prepass && fs.starts_with("scenery_")),
                // Drawn into a map of its own. The zone's depth goes into the scene's.
                (fs.is_empty() && vs != "vs_zone_depth") || fs == "fs_painted_sun",
            );
            let fs = if compact {
                match fs {
                    "fs" | "fs_zone" => "compact_ground",
                    "fs_visible" | "fs_prop" => "compact_props",
                    "fs_painted_visible" | "fs_painted" => "compact_painted",
                    "fs_rounded_visible" | "fs_rounded" => "compact_smooth",
                    "fs_painted_layer" => "compact_painted_layer",
                    "fs_rounded_layer" => "compact_smooth_layer",
                    other => other,
                }
            } else { fs };
            let mark = marks::blend(fs);
            let targets = [Some(w::ColorTargetState {
                format,
                blend: if mark.is_some() {
                    mark
                } else if fs == "fs_crack_blend" {
                    Some(w::BlendState {
                        color: w::BlendComponent {
                            src_factor: w::BlendFactor::Dst,
                            dst_factor: w::BlendFactor::Src,
                            operation: w::BlendOperation::Add,
                        },
                        alpha: w::BlendComponent::OVER,
                    })
                } else { translucent.then_some(w::BlendState::ALPHA_BLENDING) },
                write_mask: if depth_only {
                    w::ColorWrites::empty()
                } else {
                    w::ColorWrites::ALL
                },
            })];
            then(
                &w::RenderPipelineDescriptor {
                    label: Some("landscape"),
                    layout,
                    vertex: w::VertexState {
                        module: shader,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers,
                    },
                    fragment: (!fs.is_empty()).then_some(w::FragmentState {
                        module: shader,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: if fs == "fs_painted_sun" {
                            &[]
                        } else {
                            &targets
                        },
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(w::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: !translucent && !visible && mark.is_none() && fs != "fs_box",
                        depth_compare: if shadow {
                            w::CompareFunction::Less
                        } else if visible {
                            w::CompareFunction::Equal
                        } else if mark.is_some() || matches!(vs,"vs_zone"|"vs_zone_far"|"vs_sky") {
                            w::CompareFunction::GreaterEqual
                        } else {
                            w::CompareFunction::Greater
                        },
                        stencil: Default::default(),
                        bias: if matches!(vs, "vs_terrain_sun" | "vs_terrain_far") {
                            // Sun depth increases away from the light. The four
                            // texels of a filtered comparison can span a texel
                            // in each axis. Bias only the land's own triangles,
                            // leaving feet and all other casters where they are.
                            w::DepthBiasState { slope_scale: 2., ..Default::default() }
                        } else if fs == "fs_box" {
                            // Distant box faces can round to their own prepass depth.
                            w::DepthBiasState { constant: 2, ..Default::default() }
                        } else if fs == "fs_crack_blend" {
                            w::DepthBiasState { constant: 1, ..Default::default() }
                        } else { Default::default() },
                    }),
                    multisample: w::MultisampleState {
                        count: if shadow || !multisample {
                            1
                        } else {
                            Multisample::COUNT
                        },
                        ..Default::default()
                    },
                    multiview: None,
                    cache: None,
                },
            )
        };
        let layout_in = |program: &std::sync::Arc<crate::renderer::landscape_cache::Program>, layout: Option<&w::PipelineLayout>,
                         vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| {
            let mut made = None;
            described(program, layout, vs, fs, buffers, &mut |d| made = Some(program.begin(renderer, d)));
            made.unwrap()
        };
        let layout_with = |layout: Option<&w::PipelineLayout>, vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]|
            layout_in(&program, layout, vs, fs, buffers);
        let make_pipeline =
            |vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| layout_with(None, vs, fs, buffers);
        let ground = w::VertexBufferLayout {
            array_stride: 36,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
        };
        let zone_buffers = [ground.clone(), w::VertexBufferLayout {
            array_stride: 36, step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![3=>Float32x3,4=>Float32x3,5=>Float32x3],
        }];
        let zone_pipeline = zone.map(|_| make_pipeline("vs_zone","fs_zone",&zone_buffers));
        let zone_far = (zone.is_some() && !compact && ground_shader::active().far() && renderer.indirect)
            .then(|| make_pipeline("vs_zone_far","fs_zone_far",&zone_buffers));
        let zone_land = match land.filter(|_| !compact) {
            Some(source) => {
                let program = renderer.landscape_program(w::ShaderModuleDescriptor {
                    label, source: w::ShaderSource::Wgsl(source.into()),
                })?;
                Some(layout_in(&program,None,"vs_zone","fs_zone",&zone_buffers))
            }
            None => None,
        };
        let zone_depth = zone.map(|_| make_pipeline("vs_zone_depth","",&zone_buffers));
        let sky = make_pipeline("vs_sky", "fs_sky", &[]);
        let receiver_mask = make_pipeline("vs_receiver_mask", "", &[w::VertexBufferLayout {
            array_stride: 8,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0=>Float32x2],
        }]);
        let sun = make_pipeline("vs_sun", "", &[vertex.clone(), instances.clone()]);
        // Painted batches share one texture layout across landscapes, so their
        // pipelines name the camera, shadow map and shadow sampler explicitly.
        // Plants look up daylight and lamps at their corners.
        let lit_corners = if cheaper::on("plant-light") { w::ShaderStages::VERTEX_FRAGMENT }
            else { w::ShaderStages::FRAGMENT };
        let lamp_cube = |binding| w::BindGroupLayoutEntry {
            binding,
            visibility: lit_corners,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Depth,
                view_dimension: w::TextureViewDimension::Cube,
                multisampled: false,
            },
            count: None,
        };
        let raw_depth = |binding, view_dimension| w::BindGroupLayoutEntry {
            binding,
            visibility: lit_corners,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Float { filterable: false },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let decal_array = |binding| w::BindGroupLayoutEntry {
            binding,
            visibility: w::ShaderStages::FRAGMENT,
            ty: w::BindingType::Texture {
                sample_type: w::TextureSampleType::Float { filterable: true },
                view_dimension: w::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let painted_scene = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("painted scene"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::VERTEX_FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Depth,
                        view_dimension: w::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: lit_corners,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Comparison),
                    count: None,
                },
                lamp_cube(7),
                lamp_cube(8),
                w::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: lit_corners,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Uint,
                        view_dimension: w::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Depth,
                        view_dimension: w::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                decal_array(11),
                w::BindGroupLayoutEntry {
                    binding: 12,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
                raw_depth(13, w::TextureViewDimension::D2),
                raw_depth(14, w::TextureViewDimension::D2Array),
                decal_array(15),
                machines::layout(),
            ],
        });
        let fall_layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("falling water"),
            bind_group_layouts: &[&painted_scene],
            push_constant_ranges: &[],
        });
        let falls = layout_with(Some(&fall_layout), "vs_fall", "fs_fall_blend", &[
            w::VertexBufferLayout {
                array_stride: std::mem::size_of::<crate::vfx::falls::Quad>() as u64,
                step_mode: w::VertexStepMode::Instance,
                attributes: &w::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4],
            },
        ]);
        let painted_layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("painted"),
            bind_group_layouts: &[&painted_scene, renderer.paint.layout(d)],
            push_constant_ranges: &[],
        });
        let painted_buffers = [
            vertex.clone(),
            instances.clone(),
            w::VertexBufferLayout {
                array_stride: 20,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![5=>Float32x4,9=>Unorm8x4],
            },
        ];
        let painted = layout_with(
            Some(&painted_layout),
            "vs_painted",
            if depth_prepass {
                "fs_painted_visible"
            } else {
                "fs_painted"
            },
            &painted_buffers,
        );
        // Batches shaded by their own normals: the same passes with one more stream.
        // Their depth pass shares the vertex stage, so the two agree on every depth.
        let mut rounded_buffers = painted_buffers.to_vec();
        rounded_buffers.push(w::VertexBufferLayout {
            array_stride: 12,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![7=>Float32x3],
        });
        let rounded = layout_with(
            Some(&painted_layout),
            "vs_rounded",
            if depth_prepass {
                "fs_rounded_visible"
            } else {
                "fs_rounded"
            },
            &rounded_buffers,
        );
        // Cut-out surfaces keep part of a pixel at their edges. GW_SOFT_CUTS=0
        // shows the whole pixels of before.
        let surface_depth = depth_prepass.then(|| {
            let alpha = if multisample && std::env::var("GW_SOFT_CUTS").as_deref() != Ok("0") {
                "fs_painted_depth_soft"
            } else { "fs_painted_depth" };
            [("vs_painted", &painted_buffers[..]), ("vs_rounded", &rounded_buffers[..])].map(|(vs, buffers)| {
                ["fs_whole_depth", "fs_depth", alpha].map(|fs|
                    layout_with(Some(&painted_layout), vs, fs, buffers))
            })
        });
        // These are part of the landscape from its first draw. Model uploads
        // can finish before or after it, and only carry a slot number.
        let vertex_layers: Vec<_> = programs.iter().map(|p| p.plain_pbr).collect();
        let layer_colour = (depth_prepass && vertex_layers.contains(&true)).then(|| [
            layout_with(Some(&painted_layout), "vs_painted", "fs_painted_layer", &painted_buffers),
            layout_with(Some(&painted_layout), "vs_rounded", "fs_rounded_layer", &rounded_buffers),
        ]);
        // Most surfaces use none of the rare features. Where models fill the view
        // the smaller programs took 6.8 of 18.9 ms off a GTX 970 at 3440x1440. On
        // a Radeon 680M they make no difference. Making them took 6.4 s of a first
        // start, so they come while the game runs. OpenGL cannot do that.
        let behind = cheaper::on("background");
        let small_in = |program: &std::sync::Arc<crate::renderer::landscape_cache::Program>, vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| {
            if !behind { return Later::from(layout_in(program, Some(&painted_layout), vs, fs, buffers)); }
            let mut later = None;
            described(program, Some(&painted_layout), vs, fs, buffers, &mut |d| later = Some(program.later(renderer, d)));
            later.unwrap()
        };
        let small = |vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| small_in(&program, vs, fs, buffers);
        let lean = (depth_prepass && !compact && cheaper::on("lean-models")
            && !(behind && renderer.info.backend == w::Backend::Gl))
            .then(|| [
                small("vs_painted", "fs_painted_lean", &painted_buffers),
                small("vs_rounded", "fs_rounded_lean", &rounded_buffers),
            ]);
        let room = match room.filter(|_| lean.is_some()) {
            Some(source) => {
                let program = renderer.landscape_program(w::ShaderModuleDescriptor {
                    label, source: w::ShaderSource::Wgsl(source.into()),
                })?;
                Some([
                    small_in(&program, "vs_painted", "fs_painted_lean", &painted_buffers),
                    small_in(&program, "vs_rounded", "fs_rounded_lean", &rounded_buffers),
                ])
            }
            None => None,
        };
        let crack_pipeline = layout_with(Some(&painted_layout), "vs_crack", "fs_crack_blend",
            &[w::VertexBufferLayout {
                array_stride: size_of::<cracks::Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,
                    3=>Float32x2,4=>Float32x4,5=>Float32,6=>Float32x4,7=>Float32],
            }]);
        let blend = |vs: &str, fs: &str, buffers: &[w::VertexBufferLayout]| {
            if !figure || renderer.info.backend == w::Backend::Gl {
                return Later::from(layout_with(Some(&painted_layout), vs, fs, buffers));
            }
            let mut required = None;
            described(&program, Some(&painted_layout), vs, fs, buffers, &mut |d| {
                required = Some(program.later(renderer, d));
            });
            required.unwrap()
        };
        let see_through = [
            blend("vs_painted", "fs_painted_blend", &painted_buffers),
            blend("vs_rounded", "fs_rounded_blend", &rounded_buffers),
        ];
        let sun_scene = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("painted shadow"),
            entries: &[machines::layout(), w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let painted_shadow = |scene: &w::BindGroupLayout, vs: &str| {
            let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some("painted shadow"),
                bind_group_layouts: &[scene, renderer.paint.layout(d)],
                push_constant_ranges: &[],
            });
            ["", "fs_painted_sun"].map(|fs| layout_with(Some(&layout), vs, fs, &painted_buffers))
        };
        let painted_sun = painted_shadow(&sun_scene, "vs_painted_sun");
        // One layout for both light-shadow pipelines, so they share the face groups.
        let face_layout = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("light shadow face"),
            entries: &[machines::layout(), w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }, w::BindGroupLayoutEntry {
                binding: 6,
                visibility: w::ShaderStages::VERTEX,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: w::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let terrain_sun = make_pipeline("vs_terrain_sun", "", std::slice::from_ref(&ground));
        let face_pipeline = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some("light shadow"),
                bind_group_layouts: &[&face_layout],
                push_constant_ranges: &[],
            });
        let terrain_far = layout_with(Some(&face_pipeline), "vs_terrain_far", "", std::slice::from_ref(&ground));
        let lamp_shadow = layout_with(
            Some(&face_pipeline),
            "vs_lamp",
            "",
            &[vertex.clone(), instances.clone()],
        );
        let painted_lamp = painted_shadow(&face_layout, "vs_painted_lamp");
        let faces = crate::lights::SHADOWED * 6;
        let lamp_faces = d.create_buffer(&w::BufferDescriptor {
            label: Some("light shadow faces"),
            size: (faces * FACE_STEP) as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let movements = machines::empty(d);
        let lamp_groups = (0..faces)
            .map(|face| machines::face_group(d, &face_layout, camera, &movements, &lamp_faces, face))
            .collect();
        let lamp_cubes: Vec<w::Texture> = (0..crate::lights::SHADOWED)
            .map(|_| {
                d.create_texture(&w::TextureDescriptor {
                    label: Some("light shadow"),
                    size: w::Extent3d {
                        width: LAMP_MAP,
                        height: LAMP_MAP,
                        depth_or_array_layers: 6,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format: DEPTH,
                    usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            })
            .collect();
        let lamp_views = lamp_cubes
            .iter()
            .flat_map(|cube| {
                (0..6).map(|layer| {
                    cube.create_view(&w::TextureViewDescriptor {
                        dimension: Some(w::TextureViewDimension::D2),
                        base_array_layer: layer,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
            })
            .collect();
        let light_cells = d.create_texture(&w::TextureDescriptor {
            label: Some("light cells"),
            size: w::Extent3d {
                width: crate::lights::GRID as u32,
                height: crate::lights::ATLAS_ROWS as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rg32Uint,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let light_cells_view = light_cells.create_view(&Default::default());
        let lamp_sampled: Vec<w::TextureView> = lamp_cubes
            .iter()
            .map(|cube| {
                cube.create_view(&w::TextureViewDescriptor {
                    dimension: Some(w::TextureViewDimension::Cube),
                    ..Default::default()
                })
            })
            .collect();
        if let Some(p) = progress { p.step("Preparing scenery"); }
        let prop_buffers = [vertex, instances];
        let prepass = depth_prepass.then(|| make_pipeline("vs_prop", "fs_depth", &prop_buffers));
        let props = make_pipeline(
            "vs_prop",
            if prepass.is_some() {
                "fs_visible"
            } else {
                "fs_prop"
            },
            &prop_buffers,
        );
        let marks = compact.then(|| {
            let group = marks::layout(d);
            let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some("marks"), bind_group_layouts: &[&group], push_constant_ranges: &[],
            });
            let land = if zone.is_some() { ("vs_zone", &zone_buffers[..]) } else { ("vs", std::slice::from_ref(&ground)) };
            let kinds = [("ground", land), ("thing", ("vs_prop", &prop_buffers[..])),
                ("thing", ("vs_painted", &painted_buffers[..])), ("thing", ("vs_rounded", &rounded_buffers[..]))]
                .map(|(what, (vs, buffers))| marks::STEPS.map(|step|
                    layout_with(Some(&layout), vs, &format!("mark_{what}_{step}"), buffers)));
            marks::Programs { kinds, layout: group, zone: zone.is_some() }
        });
        let plain_layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("scenery"),
            bind_group_layouts: &[&painted_scene],
            push_constant_ranges: &[],
        });
        let plants = zone.and_then(|t|t.cover.as_ref())
            .filter(|data|data.spec.rules.iter().any(|r|r.plant_shading()))
            .map(|_| {
                let mut streams: Vec<_> = prop_buffers.iter()
                    .map(|b| (b.array_stride,b.step_mode,b.attributes.to_vec())).collect();
                streams.push((28,w::VertexStepMode::Vertex,
                    w::vertex_attr_array![11=>Float32x4,12=>Float32x3].to_vec()));
                scatter::plant::Recipe {
                    program: program.clone(), layout: plain_layout.clone(), streams,
                    samples: if multisample { Multisample::COUNT } else { 1 },
                }.begin(renderer)
            });
        let cell_boxes = layout_with(Some(&plain_layout), "vs_box", "fs_box", &[
            w::VertexBufferLayout {
                array_stride: 24,
                step_mode: w::VertexStepMode::Instance,
                attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3],
            },
        ]);
        let scenery = [
            layout_with(Some(&plain_layout), "vs_prop", "scenery_plain", &prop_buffers),
            layout_with(Some(&painted_layout), "vs_painted", "scenery_painted", &painted_buffers),
            layout_with(Some(&painted_layout), "vs_rounded", "scenery_rounded", &rounded_buffers),
        ];
        let billboards = make_pipeline(
            "vs_particle",
            "fs_particle",
            &[w::VertexBufferLayout {
                array_stride: 32,
                step_mode: w::VertexStepMode::Instance,
                attributes: &w::vertex_attr_array![0=>Float32x4,1=>Float32x4],
            }],
        );
        let effect_cam_layout = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("effect camera"),
            entries: &[w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }, raw_depth(14, w::TextureViewDimension::D2Array)],
        });
        let effect_sheets_layout = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("effect sheets"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: true },
                        view_dimension: w::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let effect_pipeline_layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("effects"),
            bind_group_layouts: &[&effect_cam_layout, &effect_sheets_layout],
            push_constant_ranges: &[],
        });
        let effect_vertex = [w::VertexBufferLayout {
            array_stride: std::mem::size_of::<crate::effects::EffectVertex>() as u64,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x2,
                2 => Float32x4,
                3 => Float32x4,
                4 => Float32x2
            ],
        }];
        let spell_vertex = [w::VertexBufferLayout {
            array_stride: 64,
            step_mode: w::VertexStepMode::Instance,
            attributes: &w::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4],
        }];
        let make_effect_pipeline = |fs: &str, blend: w::BlendState, vs: &str, single: bool| {
            program.begin(
                renderer,
                &w::RenderPipelineDescriptor {
                    label: Some(fs),
                    layout: Some(&effect_pipeline_layout),
                    vertex: w::VertexState {
                        module: shader,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers: if vs == "vs_effect" {
                            &effect_vertex
                        } else {
                            &spell_vertex
                        },
                    },
                    fragment: Some(w::FragmentState {
                        module: shader,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(w::ColorTargetState {
                            format,
                            blend: Some(blend),
                            write_mask: w::ColorWrites::ALL,
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(w::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: vs == "vs_piece",
                        depth_compare: w::CompareFunction::Greater,
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: w::MultisampleState {
                        count: if multisample && !single { Multisample::COUNT } else { 1 },
                        ..Default::default()
                    },
                    multiview: None,
                    cache: None,
                },
            )
        };
        let effect_alpha =
            make_effect_pipeline("fs_effect_alpha", w::BlendState::ALPHA_BLENDING, "vs_effect", false);
        let additive = w::BlendState {
            color: w::BlendComponent {
                src_factor: w::BlendFactor::SrcAlpha,
                dst_factor: w::BlendFactor::One,
                operation: w::BlendOperation::Add,
            },
            alpha: w::BlendComponent {
                src_factor: w::BlendFactor::Zero,
                dst_factor: w::BlendFactor::One,
                operation: w::BlendOperation::Add,
            },
        };
        let effect_add = make_effect_pipeline("fs_effect_add", additive, "vs_effect", false);
        let spell_add = make_effect_pipeline("fs_effect_add", additive, "vs_spell", false);
        let soft_add = multisample.then(|| make_effect_pipeline("fs_effect_add", additive, "vs_spell", true));
        let field_add = make_effect_pipeline("fs_effect_add", additive, "vs_field", false);
        let shards = make_effect_pipeline("fs_effect_alpha", w::BlendState::REPLACE, "vs_piece", false);
        let (effect_sheets_group, effect_sheet_count) =
            effect_sheets_group(renderer, &effect_sheets_layout, &[]);

        let shadow_texture = d
            .create_texture(&w::TextureDescriptor {
                label: Some("sun"),
                size: w::Extent3d {
                    width: SUN_SIDE,
                    height: SUN_SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: DEPTH,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                view_formats: &[],
            });
        let shadow = shadow_texture.create_view(&Default::default());
        let far_texture = d.create_texture(&w::TextureDescriptor {
            label: Some("sun cascades"),
            size: w::Extent3d {
                width: SUN_SIDE,
                height: SUN_SIDE,
                depth_or_array_layers: FAR_CASCADES as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: DEPTH,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING
                | w::TextureUsages::COPY_SRC | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let far_sampled = far_texture.create_view(&w::TextureViewDescriptor {
            dimension: Some(w::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let cascade_views: [w::TextureView; FAR_CASCADES] = std::array::from_fn(|layer| {
            far_texture.create_view(&w::TextureViewDescriptor {
                dimension: Some(w::TextureViewDimension::D2),
                base_array_layer: layer as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let cascade_faces = d.create_buffer(&w::BufferDescriptor {
            label: Some("sun cascade matrices"),
            size: (FAR_CASCADES * FACE_STEP) as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cascade_groups = std::array::from_fn(|i|
            machines::face_group(d, &face_layout, camera, &movements, &cascade_faces, i));
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            compare: Some(w::CompareFunction::LessEqual),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let (material_array, repeat, colour) = colour::load(renderer, maps, zone, progress)?;
        // All of these were made while the pictures were read.
        macro_rules! made {
            ($($program:ident)*) => { $(let $program = $program.made();)* };
        }
        made!(zone_pipeline zone_far zone_land zone_depth sky receiver_mask sun falls surface_depth painted
            layer_colour rounded lean room crack_pipeline see_through painted_sun terrain_sun terrain_far
            lamp_shadow painted_lamp prepass props plants cell_boxes scenery billboards
            effect_alpha effect_add spell_add soft_add field_add shards marks);
        let soft_add = soft_add.unwrap_or_else(|| spell_add.clone());
        let textures = material_array.create_view(&Default::default());
        let bindings = decals::Bindings {
            machines: movements,
            baked: None,
            terrain_light: None,
            compact,
            camera: camera.clone(),
            shadow: shadow.clone(),
            colour, textures, sampler, repeat, lamp_sampled, light_cells_view, far_sampled,
            decal_sampler: d.create_sampler(&w::SamplerDescriptor {
                mag_filter: w::FilterMode::Linear,
                min_filter: w::FilterMode::Linear,
                mipmap_filter: w::FilterMode::Linear,
                ..Default::default()
            }),
        };
        let empty = decals::Textures::new(renderer, &[], &[]);
        let bind = |pipeline: &w::RenderPipeline, count| bindings.bind(d, pipeline, count, &empty);
        let fallback_depth = (multisample && renderer.info.backend == w::Backend::Gl).then(|| {
            let depth_pipe = |vs: &str, fs: Option<&str>, buffers: &[w::VertexBufferLayout]| {
                program.pipeline(
                    renderer,
                    &w::RenderPipelineDescriptor {
                        label: Some("single-sample scene depth"),
                        layout: (vs == "vs_painted").then_some(&painted_layout),
                        vertex: w::VertexState {
                            module: shader,
                            entry_point: Some(vs),
                            compilation_options: Default::default(),
                            buffers,
                        },
                        fragment: fs.map(|entry| w::FragmentState {
                            module: shader,
                            entry_point: Some(entry),
                            compilation_options: Default::default(),
                            targets: &[],
                        }),
                        primitive: Default::default(),
                        depth_stencil: Some(w::DepthStencilState {
                            format: DEPTH,
                            depth_write_enabled: true,
                            depth_compare: w::CompareFunction::Greater,
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        multiview: None,
                        cache: None,
                    },
                )
            };
            let ground = depth_pipe("vs", None, std::slice::from_ref(&ground));
            let plain = depth_pipe("vs_prop", Some("fs_prop_fallback"), &prop_buffers);
            FallbackDepth {
                ground_group: bind(&ground, 1),
                ground,
                plain_group: bind(&plain, 8),
                plain,
                painted: depth_pipe("vs_painted", Some("fs_painted_fallback"), &painted_buffers),
            }
        });
        let panorama = environment::Panorama::new(renderer, &sky, zone_pipeline.as_ref(), None);
        Ok(Full {
            marks: marks.map(|programs| marks::Marks::new(d, programs, &bindings, &empty)),
            zone_land: zone_land.map(|p| {
                let (group,sky) = (bind(&p,5),panorama.bind(d,&p));
                (p,group,sky)
            }),
            zone_pipeline: zone_pipeline.map(|p| { let g=bind(&p,5); (p,g) }),
            ground: Default::default(),
            ground_cut: Default::default(),
            zone_cut: Default::default(),
            samples: if multisample { Multisample::COUNT } else { 1 },
            program: program.clone(),
            zone_far: zone_far.map(|p| { let g=bind(&p,6); (p,g) }),
            zone_depth: zone_depth.map(|p| { let g=bind(&p,4); (p,g) }),
            receiver_mask,
            terrain_sun_group: bind(&terrain_sun, 1),
            terrain_sun,
            terrain_far,
            sun_group: bind(&sun, 8),
            sun,
            cell_boxes,
            prepass: prepass.map(|pipeline| {
                let group = bind(&pipeline, 8);
                (pipeline, group)
            }),
            plants,
            props_group: bind(&props, if compact { 7 } else { 3 }),
            painted_group: bind(&painted, 3),
            painted_sun_group: bind(&painted_sun[0], 8),
            painted_sun,
            fallback_depth,
            lamp_shadow,
            painted_lamp,
            lamp_faces,
            lamp_groups,
            lamp_views,
            light_cells,
            light_cells_sent: Default::default(),
            surface_depth,
            painted,
            vertex_layers,
            layer_colour,
            rounded,
            lean,
            room,
            see_through,
            crack_pipeline,
            falls,
            sky_group: bind(&sky, 2),
            panorama,
            material_array,
            particle_group: bind(&billboards, 1),
            billboards,
            effect_cam_group: bind(&effect_alpha, 2),
            effect_alpha,
            effect_add,
            spell_add,
            soft_add,
            soft: Default::default(),
            field_add,
            shards,
            effect_sheets_layout,
            effect_sheets_group,
            effect_sheet_count,
            props,
            scenery,
            sky,
            bindings,
            decal_views: empty,
            shadow,
            shadow_texture,
            far_texture,
            kept: Default::default(),
            patches: Default::default(),
            cascade_faces,
            cascade_groups,
            cascade_views,
        })
    }
    /// Whether programs that only save time are still to come. The picture is the
    /// same, but a measurement should wait for them.
    pub fn programs_pending(&self) -> bool {
        self.lean_programs().any(Later::pending)
    }
    /// Wait until they are there.
    pub fn finish_programs(&self) {
        self.lean_programs().for_each(Later::finish);
    }
    fn lean_programs(&self) -> impl Iterator<Item = &Later> {
        // Those for closed rooms count from the first room on.
        self.full.iter().flat_map(|f| f.lean.iter().flatten()
            .chain(f.room.iter().flatten().filter(|p| p.asked())))
    }
    /// Queue all channels and mip levels together, before drawing the next frame.
    pub fn update_material(
        &self,
        r: &Renderer,
        index: usize,
        material: &crate::materials::Prepared,
    ) -> Result<(), String> {
        let Some(full) = &self.full else {
            return self.compact.as_ref().unwrap().update_material(r, index, material);
        };
        material.apply(r.queue(), &full.material_array, index)?;
        self.unpack_ground(r.queue());
        Ok(())
    }
    /// Cumulative destination allocations and uploaded bytes for dynamic
    /// vertices (HUD, particles, visible models and shadow casters).
    pub fn stream_totals(&self) -> (u64, u64) {
        self.streams.borrow().totals()
    }
    /// Allocated GPU bytes, CPU mirror capacity and cumulative GPU bytes
    /// released after two seconds at 60 uploads per second under low demand.
    pub fn stream_memory(&self) -> (u64, usize, u64) {
        self.streams
            .borrow()
            .all()
            .iter()
            .fold((0, 0, 0), |(gpu, cpu, freed), s| {
                (
                    gpu + s.gpu.as_ref().map_or(0, w::Buffer::size),
                    cpu + s.previous.capacity(),
                    freed + s.reclaimed,
                )
            })
    }
    /// Caller-owned simulation time keeps captures and replays deterministic.
    pub fn advance(&mut self, dt: f32) {
        self.advance_over(dt, None);
    }
    /// As advance, sampling the floor under bouncing VFX particles.
    pub fn advance_over(&mut self, dt: f32, floor: Option<&dyn Fn(f32, f32) -> f32>) {
        self.advance_in(dt, crate::vfx::dynamics::Dynamics { floor, ..Default::default() }, |_| {});
    }
    /// Integrate all scene clocks once, including CPU particle world sweeps.
    pub fn advance_in(&mut self, dt: f32, dynamics: crate::vfx::dynamics::Dynamics<'_>, impact: impl FnMut(crate::vfx::dynamics::Impact)) {
        if dt.is_finite() && dt > 0. {
            self.water_seconds = (self.water_seconds + dt) % (std::f32::consts::TAU * 10.);
            self.cloud_seconds += f64::from(dt);
            self.particles.advance(dt);
            self.effects.advance(dt);
            self.vfx.advance_in(dt, dynamics, impact);
            self.atmosphere.advance(dt);
            self.panes.advance(dt);
        }
    }
    fn cast_ground(
        &self, pass: &mut w::RenderPass, pipeline: &w::RenderPipeline,
        group: &w::BindGroup, light: Mat4, index: usize, sample: Option<&mut probe::Sample>,
    ) {
        if self.count == 0 { return; }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        // A cascade may coarsen the grid independently of the camera.
        let mut triangles = if self.pages.is_empty() { 0 } else {
            self.draw_zone(pass, light, Vec3::ZERO, None, Some(index))
        };
        let mut draws = 0;
        for (vertices, indices, tiles, count) in self.ground_buffers() {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            let (visible, calls) = tiles.casters(
                light, count, self.cull_ground_shadows, |r| pass.draw_indexed(r, 0, 0..1),
            );
            triangles += visible;
            draws += calls;
        }
        if let Some(s) = sample {
            s.ground_shadow_triangles[index] = triangles;
            s.ground_shadow_draws[index] = draws;
            s.shadow_triangles += u64::from(triangles);
        }
    }
    // All terrain passes, including diagnostic picking, share the zero-count
    // check. wgpu rejects even a full slice of an empty buffer.
    fn draw_ground(
        &self,
        pass: &mut w::RenderPass,
        pipeline: &w::RenderPipeline,
        group: &w::BindGroup,
        camera: Option<Mat4>,
    ) -> u32 {
        if self.count == 0 || self.inside_terrain {
            return 0;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        self.draw_ground_mesh(pass, camera)
    }

    fn draw_ground_mesh(&self, pass: &mut w::RenderPass, camera: Option<Mat4>) -> u32 {
        if !self.pages.is_empty() {
            return self.draw_zone(pass,camera.unwrap_or(Mat4::IDENTITY),Vec3::ZERO,None,Some(0));
        }
        self.ground_buffers().map(|(vertices, indices, tiles, count)| {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            if let Some(vp) = camera {
                tiles.visible(vp, |range| pass.draw_indexed(range, 0, 0..1))
            } else {
                pass.draw_indexed(0..count, 0, 0..1);
                count / 3
            }
        }).sum()
    }

    // Zone pages carry their own culled levels and a second vertex stream.
    fn ground_buffers(&self) -> impl Iterator<Item = (&w::Buffer, &w::Buffer, &tiles::Tiles, u32)> {
        (self.pages.is_empty() && self.count > 0)
            .then_some((&self.vertices, &self.indices, &self.tiles, self.count)).into_iter()
    }

    /// Negative W carries the editor cut. Zone morphing uses a separate vertex stream.
    pub(crate) fn zone_cut(&mut self, cut: Option<f32>) {
        if self.terrain_sizes.is_some() {
            self.terrain_bands = cut.map(|y| [y, 0., 0., -1.]);
        }
    }

    /// Upload one bounded patch at a time, retaining 16 m culling inside each patch.
    pub(crate) fn replace_pages(&mut self, r: &Renderer, terrain:&gw_assets::blockout::TerrainData,
        pages: impl Iterator<Item = (Vec<[f32; 9]>, Vec<u32>)>) {
        self.last_view.set(None);
        self.pages.clear();
        self.rock = rock::Skin::default();
        self.count = 0;
        self.grid_layout = None;
        self.terrain_bands = None;
        self.relief=relief::Cache::new(terrain);
        for (vertices, indices) in pages {
            if indices.is_empty() { continue; }
            let mut mesh = zone::Geometry::for_view(&vertices,&indices,self.relief.is_some());
            let upload = |contents: &[u8], usage| r.device().create_buffer_init(
                &w::util::BufferInitDescriptor { label: Some("Zone terrain"), contents, usage });
            let count = indices.len() as u32;
            let gpu=upload(bytemuck::cast_slice(&vertices),w::BufferUsages::VERTEX);
            if let Some(cache)=&mut self.relief {cache.add(terrain,vertices,&mut mesh);}
            self.pages.push(TerrainPage {
                vertices: gpu,
                indices: upload(bytemuck::cast_slice(&mesh.indices), w::BufferUsages::INDEX),
                targets: upload(bytemuck::cast_slice(&mesh.targets), w::BufferUsages::VERTEX),
                tiles: mesh.tiles,
            });
            self.count += count;
        }
    }
    pub fn resize(&mut self, r: &mut Renderer, width: u32, height: u32) {
        self.last_view.set(None);
        r.resize_frame(width, height);
        self.sync_targets(r);
    }
    fn sync_targets(&self, r: &Renderer) {
        let mut targets = self.msaa.borrow_mut();
        if targets.extent != r.extent() {
            self.last_view.set(None);
            *targets = Multisample::for_landscape(r, r.extent(), targets.enabled(), targets.format);
        }
    }
    /// The ground is open land: steep parts are painted as rock and meadows aren't one green. `at` is
    /// where the middle of this frame lies on the land (east, south), `beds` the beds of rock in a
    /// metre. To be said again whenever the ground is replaced.
    pub fn open_ground(&mut self, at: glam::Vec2, beds: f32) {
        self.rock.frame = [at.x, at.y, self.rock.frame[2].max(0.) * f32::from(self.rock.frame[3] < 0.), -beds];
        self.last_view.set(None);
    }
    /// Mist over the open land's water and valley floors, 0 to 1. Of no matter to a zone.
    pub fn valley_mist(&mut self, thick: f32) {
        if self.rock.frame[3] < 0. && self.rock.frame[2] != thick {
            self.rock.frame[2] = thick;
            self.last_view.set(None);
        }
    }
    /// Shade a continuous height field across the edges of its triangles.
    /// Sum oriented area vectors so that splitting a face into slivers does
    /// not give it extra weight. Vertical retaining faces have no ground area.
    pub fn replace_smooth(&mut self, r: &Renderer, vertices: &[[f32; 9]], indices: &[u32]) {
        let mut drawn = vertices.to_vec();
        SmoothGround::pack(&mut drawn, indices, &mut Vec::new());
        self.replace(r, &drawn, indices);
        // No LOD bands (w = 0), negative x selects the smooth vertex layout.
        self.terrain_bands = Some([-1., 0., 0., 0.]);
    }
    /// Replace geometry without rebuilding the render pipeline or camera.
    pub fn replace(&mut self, r: &Renderer, vertices: &[[f32; 9]], indices: &[u32]) {
        let (tiles, sorted) = tiles::Tiles::build(vertices, indices);
        let indices = r.device().create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Terrain indices"),
            contents: bytemuck::cast_slice(&sorted),
            usage: w::BufferUsages::INDEX,
        });
        self.replace_streamed(r, vertices, indices, None, tiles);
    }
    fn replace_streamed(
        &mut self,
        r: &Renderer,
        vertices: &[[f32; 9]],
        indices: w::Buffer,
        bands: Option<[f32; 4]>,
        tiles: tiles::Tiles,
    ) {
        self.grid_layout = None;
        self.pages.clear();
        self.rock = rock::Skin::default();
        self.relief=None;
        self.terrain_bands = bands;
        let upload = |contents: &[u8], usage| {
            r.device()
                .create_buffer_init(&w::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage,
                })
        };
        self.last_view.set(None);
        self.vertices = upload(bytemuck::cast_slice(vertices), w::BufferUsages::VERTEX);
        self.tiles = tiles;
        self.count = self.tiles.0.last().map_or(0, |(_, range)| range.end);
        self.indices = indices;
    }
    /// Prepare the HDR lens pipeline and optional planar target during
    /// loading, even when the first camera starts outside a water region.
    pub fn prepare_lens(&self, r: &Renderer, mirror: bool) {
        self.sync_targets(r);
        if self.full.is_some() { r.prepare_lens(&self.msaa.borrow(), mirror); }
    }
    /// Prepare volume and debris pipelines during loading without starting a cast.
    /// Call after setting post-processing, resolution and detail budgets. Omitted
    /// passes are still created on demand if the effect becomes visible later.
    pub fn prepare_effect(&self, r: &Renderer, effect: &crate::vfx::Effect) {
        use crate::vfx::debris;
        if self.full.is_none() || self.access.reduced_motion || !self.vfx.detail {
            return;
        }
        let (_, layers) = effect.parts();
        if self.vfx.volume_budget > 0 && !layers.volumes.is_empty() {
            self.sync_targets(r);
            r.prepare_media(&self.msaa.borrow());
        }
        if let Some(burst) = &layers.debris
            && burst.count <= self.vfx.debris_budget.min(32768)
            && debris::supported(r)
        {
            debris::pipeline(&self.solver, r.device());
        }
    }
    /// High resolution integrated GPUs can need multiple full draws to
    /// reach steady frame time. Keep other configurations opt-in.
    pub fn warmup_count(r: &Renderer) -> Option<std::num::NonZeroU8> {
        let size = r.extent();
        let integrated = r.info.device_type == w::DeviceType::IntegratedGpu;
        let recommended =
            if integrated && u64::from(size.width) * u64::from(size.height) >= 2560 * 1440 {
                3
            } else {
                0
            };
        let count = std::env::var("GW_WARM_SCENE")
            .ok()
            .and_then(|raw| raw.parse::<u8>().ok())
            .filter(|&n| n <= 5)
            .unwrap_or(recommended);
        std::num::NonZeroU8::new(count)
    }
    /// Exercise opaque, HUD and display pipelines without presenting or advancing game time.
    /// Only call at a loading boundary. This waits for pending GPU work.
    pub fn warm_up(
        &self,
        display: &crate::renderer::Display,
        player: Vec3,
        camera: Camera<'_>,
    ) -> std::time::Duration {
        self.warm_frames(display, player, camera, std::num::NonZeroU8::MIN)
    }
    /// Queue a short sequence at actual render and display dimensions.
    /// All surface work goes to a disposable target while loading stays visible.
    pub fn warm_frames(
        &self,
        display: &crate::renderer::Display,
        player: Vec3,
        camera: Camera<'_>,
        frames: std::num::NonZeroU8,
    ) -> std::time::Duration {
        self.warm_frames_with_progress(display, player, camera, frames, None)
    }
    pub fn warm_frames_with_progress(
        &self, display: &crate::renderer::Display, player: Vec3, camera: Camera<'_>,
        frames: std::num::NonZeroU8, progress: Option<&Progress>,
    ) -> std::time::Duration {
        let start = std::time::Instant::now();
        self.queue_warm_frames(display, player, camera, frames, progress);
        display.renderer.device().poll(w::Maintain::Wait);
        start.elapsed()
    }
    /// Submit the same full-size draws when the caller waits for the GPU itself.
    pub fn queue_warm_frames(
        &self, display: &crate::renderer::Display, player: Vec3, camera: Camera<'_>,
        frames: std::num::NonZeroU8, progress: Option<&Progress>,
    ) {
        if let Some(p) = progress {
            p.step("Preparing the first view");
            p.total(frames.get() as usize);
        }
        let r = &display.renderer;
        let target = r.device().create_texture(&w::TextureDescriptor {
            label: Some("Load-time display pipeline"),
            size: w::Extent3d {
                width: display.config.width,
                height: display.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: display.config.format,
            usage: w::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        for _ in 0..frames.get() {
            self.draw(r, Some(&target), player, camera, |ui| {
                ui.text(glam::vec2(64., 64.), "Loading 0123456789", [1.; 3]);
            });
            if let Some(p) = progress { p.advance(1); }
        }
    }
    pub fn draw(
        &self,
        r: &Renderer,
        target: Option<&w::Texture>,
        player: Vec3,
        camera: Camera<'_>,
        paint: impl FnOnce(&mut crate::overlay::Overlay),
    ) {
        self.draw_inner(r, target, player, camera, paint, None)
    }
    /// As `draw`, filling `sample` with timings and the triangles and instances
    /// drawn or skipped in this frame.
    pub fn draw_sampled(
        &self,
        r: &Renderer,
        target: Option<&w::Texture>,
        player: Vec3,
        camera: Camera<'_>,
        sample: &mut Sample,
        paint: impl FnOnce(&mut crate::overlay::Overlay),
    ) {
        self.draw_inner(r, target, player, camera, paint, Some(sample))
    }
    fn draw_inner(
        &self,
        r: &Renderer,
        target: Option<&w::Texture>,
        player: Vec3,
        camera: Camera<'_>,
        paint: impl FnOnce(&mut crate::overlay::Overlay),
        mut sample: Option<&mut probe::Sample>,
    ) {
        self.sync_targets(r);
        let mut planar = false;
        let reflected = |level: f32| match camera {
            Camera::Walk { mut sight, models } if sight.eye.y > level => {
                sight.eye.y = 2. * level - sight.eye.y;
                sight.forward.y *= -1.;
                Some(Camera::Walk { sight, models })
            }
            Camera::Scene { rig, models } if rig.eye().y > level => {
                Some(rig.reflected(level).camera(models))
            }
            _ => None,
        };
        if let Some(water) = self.lens.and_then(|l| l.water)
            && r.planar_resolution() != crate::renderer::PlanarResolution::Disabled
            && water.planar
            && water.reflection > 0.
            && let Some(other) = reflected(water.level)
            && r.scene_format() == crate::post::HDR
        {
            planar = true;
            self.draw_view(
                r,
                target,
                player,
                other,
                |_| {},
                sample.as_deref_mut(),
                Some(water.level),
                planar,
            );
        }
        self.draw_view(r, target, player, camera, paint, sample, None, planar);
        let m = &r.metrics;
        m.samples.set(self.samples());
        let ui=r.hud_extent(target);
        m.ui.set([ui.width,ui.height]);
        m.terrain.set((self.vertices.size()+self.indices.size()) as usize);
        m.shadows.set(self.full.as_ref().map_or(0, |f| crate::renderer::shadow_bytes() as usize + f.kept.borrow().bytes()));
        m.stream.set(self.streams.borrow().all().into_iter()
            .filter_map(|s|s.gpu.as_ref()).map(|b|b.size() as usize).sum());
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_view(
        &self,
        r: &Renderer,
        target: Option<&w::Texture>,
        player: Vec3,
        camera: Camera<'_>,
        paint: impl FnOnce(&mut crate::overlay::Overlay),
        mut sample: Option<&mut probe::Sample>,
        mirror: Option<f32>,
        planar: bool,
    ) {
        let global_room = self.interior.is_some() && self.interior_cover.is_none();
        let mut overhead = false;
        let rig = match camera {
            Camera::Scene { rig, .. } => Some(rig),
            _ => None,
        };
        let parallel = rig.is_some_and(|r| matches!(r.lens(), Lens::Orthographic { .. }));
        let (proj, view, params, models) = match camera {
            Camera::Map { heading, span } => (
                reverse_depth(map_projection(player, span)),
                Mat4::IDENTITY,
                [player.x, player.z, heading, span],
                None,
            ),
            Camera::Scene { rig, models } => {
                let sight = rig.sight();
                overhead = sight.forward.y < -0.99;
                let dir = sight.forward;
                let yaw = dir.x.atan2(-dir.z);
                let pitch = dir.y.clamp(-1., 1.).asin();
                (
                    reverse_depth(rig.projection()),
                    rig.view(),
                    [player.x, player.z, yaw, -2. + pitch],
                    Some(models),
                )
            }
            Camera::Walk { sight, models } => {
                overhead = sight.forward.y < -0.99;
                let eye = sight.eye;
                let dir = sight.forward;
                let pitch = dir.y.asin();
                let yaw = dir.x.atan2(-dir.z);
                (
                    self.walk_projection(overhead),
                    Mat4::look_to_rh(eye, dir, Vec3::Y),
                    [player.x, player.z, yaw, -2. + pitch],
                    Some(models),
                )
            }
        };
        // Match the displayed surface even when the user supersamples at another aspect.
        let size = target.map_or(r.extent(), w::Texture::size);
        let scale = if rig.is_some() || target.is_some() {
            crate::renderer::design_scale(size.width, size.height)
        } else {
            glam::Vec2::ONE
        };
        let proj = Mat4::from_scale(scale.extend(1.)) * proj;
        // Overlay picking still unprojects from zero (near) to one (far).
        let overlay_vp = rig.map_or_else(|| reverse_depth(proj), |r| r.projection()) * view;
        let mut ui=crate::overlay::Overlay::scaled(overlay_vp,size.width,size.height,self.interface_scale);
        // Keep the allocation across frames. Growing the HUD midway through
        // drawing the minimap otherwise copies all the earlier panels too.
        ui.vertices = std::mem::take(&mut self.streams.borrow_mut().hud_vertices);
        ui.vertices.clear();
        let mut lens = self.lens.filter(|_| models.is_some() && r.scene_format() == crate::post::HDR);
        if let Some(l) = &mut lens {
            if let Some(w) = &mut l.water { w.planar = planar; }
            if r.quality_tier() >= 4 { l.indirect = None; }
        }
        let mut proj=proj;
        if let Some(level)=mirror {proj=reverse_depth(clip_below(proj,view,level));}
        if mirror.is_none() && lens.is_some_and(|l|l.temporal>0.) {
            let k=self.jitter.get();
            self.jitter.set((k+1)%8);
            let x=[0.,-0.25,0.25,-0.375,0.125,-0.125,0.375,-0.4375][k as usize];
            let y=[-3.,3.,-7.,-1.,5.,-5.,1.,7.][k as usize]/18.;
            proj=Mat4::from_translation(Vec3::new(2.*x/size.width as f32,2.*y/size.height as f32,0.))*proj;
        }
        ui.access = self.access;
        ui.buttons = self.buttons;
        ui.pressed = self.pressed;
        ui.art = self.art;
        let start = sample.as_ref().map(|_| std::time::Instant::now());
        // Scene cameras share the fitted design rectangle with device input.
        // Legacy Walk and Map keep the original full-window layout.
        if rig.is_some() {
            crate::arcade::draw_board(&mut ui, paint)
        } else {
            paint(&mut ui)
        }
        let painted = start.map(|t| t.elapsed().as_secs_f64() * 1000.);
        self.atlas.prepare(r, &mut ui);
        if let (Some(s), Some(t), Some(p)) = (sample.as_deref_mut(), start, painted) {
            s.paint = p;
            s.atlas = t.elapsed().as_secs_f64() * 1000. - p;
            s.vertices = ui.vertices.len();
            s.glyphs = ui.glyphs.len();
        }
        let cull_pixels = self.cull_pixels();
        let sight = match camera {
            Camera::Scene { rig, .. } => Some(rig.sight()),
            Camera::Walk { sight, .. } => Some(sight),
            Camera::Map { .. } => None,
        };
        let focus = player + Vec3::Y;
        let clearance = sight.filter(|s| self.cutaway && s.eye.distance(focus) > 1.5)
            .map(|s| (s.eye, focus));
        let cutaway = clearance.map(|(_, focus)| focus.extend(self.cutaway_radius).to_array());
        let pixel_scale = sight.map(|s| {
            let mut height = r.extent().height;
            if mirror.is_some() && r.planar_resolution() == crate::renderer::PlanarResolution::Half {
                height = height.div_ceil(2);
            }
            let mut scale = PixelScale::new(s.eye, 0.5 * proj.y_axis.y * height as f32 * self.detail);
            scale.parallel = parallel;
            scale.mirror = mirror.is_some();
            scale.triangle = self.triangle_root();
            // The scale holds the detail setting, which must not move this limit.
            if self.whole_things > 0. { scale.whole = self.whole_things * height as f32 * self.detail; }
            scale
        });
        let camera_cull = match pixel_scale {
            Some(scale) if cull_pixels > 0. => SizeCull::from_scale(scale, cull_pixels),
            _ => SizeCull::None,
        };
        let level_view = models.and_then(|m| m.first()).is_some_and(|b| b.cells.is_some());
        // A reflection is seen from under the water, not from this eye.
        let barriers = if mirror.is_some() { Barriers::default() } else {
            Barriers {
                given: &self.occluders,
                // The round window and the roof's cylinder open every wall they reach.
                walls: self.walls_hide && self.window.is_none() && self.roof_cut.is_none(),
                opened: clearance,
            }
        };
        let detail_scale = pixel_scale.filter(|_| self.detail_levels && (level_view || !overhead || parallel));
        let sun_cull = |half: f32| match sight {
            Some(sight) if cull_pixels > 0. => {
                SizeCull::texels(sight.eye, cull_pixels * ((2. * half) / SUN_SIDE as f32))
            }
            _ => SizeCull::None,
        };
        let mut streams = self.streams.borrow_mut();
        let buffer = streams
            .hud
            .upload(r, "HUD", bytemuck::cast_slice(&ui.vertices));
        if let Some(compact) = &self.compact {
            self.last_view.set(models.map(|_| (proj * view, camera_cull, detail_scale)));
            let since = std::time::Instant::now();
            let visible = models.map(|m| VisibleBatches::collect(
                r, m, proj * view, BatchView::Camera(barriers, None), camera_cull, detail_scale, &mut streams.models,
            ));
            let retained = streams.models.picture.as_deref().map_or(0, |p| p.retained);
            self.model_cpu.set([0, since.elapsed().as_micros() as usize, 0, retained]);
            if let Some(v) = &visible { self.model_counts.set((v.stand_in_instances, v.skipped, v.placements.len())); }
            compact.draw(self, r, target, player, proj, view, camera, cutaway, &mut streams,
                models, visible.as_ref(), &ui, buffer.as_ref(), sample);
            if let Some(visible) = visible { streams.models.retain_picture(visible); }
            streams.hud_vertices = ui.vertices;
            return;
        }
        let full = self.full.as_ref().expect("full landscape");
        let precipitation = !overhead
            && !self.access.reduced_motion
            && !global_room
            && self.atmosphere.falling();
        let particles = match sight {
            Some(sight) if self.particles.alive() > 0 || precipitation => {
                let mut vertices = self.particles.instances(sight.eye, sight.forward);
                if precipitation {
                    self.atmosphere
                        .append(&mut vertices, sight.eye, sight.forward, self.twilight);
                }
                streams
                    .particles
                    .upload(r, "particle instances", bytemuck::cast_slice(&vertices))
                    .map(|v| (v, vertices.len() as u32))
            }
            _ => None,
        };
        let falls = sight.and_then(|s| {
            let quads = self.vfx.fall_quads(s.eye);
            streams.falls.upload(r, "falling water", bytemuck::cast_slice(&quads))
                .map(|buffer| (buffer, quads.len() as u32))
        });
        let mut broad = Vec::new();
        let mut region = None;
        let spells = if sight.is_some() && self.vfx.active() {
            let msaa = self.msaa.borrow();
            let soft = mirror.is_none() && !parallel && msaa.format == crate::post::HDR
                && (!msaa.enabled() || msaa.depth_readable);
            let mut instances = self.vfx.partitioned(view, proj, self.access.reduced_motion,
                soft.then_some((msaa.extent.height as f32, &mut broad)));
            region = soft::Frame::region(&broad, proj * view, msaa.extent);
            if region.is_none() { instances.append(&mut broad); }
            let split = instances.len() as u32;
            if !self.access.reduced_motion {
                self.vfx.fields(proj * view, &mut instances);
            }
            let fine = instances.len() as u32;
            instances.extend_from_slice(&broad);
            streams
                .spell_instances
                .upload(r, "VFX instances", bytemuck::cast_slice(&instances))
                .map(|v| (v, split, fine))
        } else {
            None
        };
        let effects_draw = match sight {
            Some(sight) if self.effects.alive() > 0 || self.vfx.smoking() || (self.flat_marks() && self.vfx.rings()) => {
                let cam_right = Vec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x);
                let cam_up = Vec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y);
                let mut mesh = self.effects.build_mesh(
                    sight.eye,
                    cam_right,
                    cam_up,
                    full.effect_sheet_count,
                    self.access.reduced_motion,
                );
                self.vfx.smoke_quads(view, proj, self.access.reduced_motion, &mut mesh);
                if self.flat_marks() && models.is_some() {
                    let pixel = 2. / (proj.y_axis.y * r.extent().height as f32);
                    self.vfx.flat_marks(sight.eye, proj * view, pixel, &mut mesh);
                }
                if mesh.indices.is_empty() {
                    None
                } else {
                    let vb = streams.effects_v.upload(
                        r,
                        "effect vertices",
                        bytemuck::cast_slice(&mesh.vertices),
                    );
                    let ib = streams.effects_i.upload_indices(
                        r,
                        "effect indices",
                        bytemuck::cast_slice(&mesh.indices),
                    );
                    vb.zip(ib)
                        .map(|(v, i)| (v, i, mesh.alpha_indices, mesh.indices.len() as u32))
                }
            }
            _ => None,
        };
        let mut uniforms = [0.; UNIFORMS];
        uniforms[ROCK_AT..ROCK_AT+4].copy_from_slice(&self.rock.frame);
        self.rock.eye.set(sight.as_ref().map_or(Vec3::ZERO, |v| v.eye));
        self.surface.pack(&mut uniforms[SURFACE_AT..PROBES_AT]);
        surface::pack_probes(&self.probes, &mut uniforms[PROBES_AT..BREEZE_AT]);
        self.pack_captures(&mut uniforms[CAPTURES_AT..BANKS_AT]);
        uniforms[BANKS_AT..CHURN_AT].copy_from_slice(self.fog_banks.as_flattened());
        if let Some(bands)=self.terrain_bands{uniforms[SKY_AT+12..SKY_AT+16].copy_from_slice(&bands);}
        if let Some(sky) = self.night_sky {
            let value = sky.band.max(Vec3::ZERO).extend(sky.stars.max(0.));
            if value.is_finite() { uniforms[SKY_AT+16..TILE_TINTS_AT].copy_from_slice(&value.to_array()); }
        } else {
            uniforms[SKY_AT+19] = -1.;
        }
        for (slot, tint) in uniforms[TILE_TINTS_AT..RECTS_AT].chunks_exact_mut(4).zip(self.tile_tints) {
            let rgb = tint.to_array().map(|v| if v.is_finite() && v >= 0. { v } else { 1. });
            slot[..3].copy_from_slice(&rgb);
        }
        if let Some(sizes) = self.terrain_sizes {
            uniforms[SKY_AT+13] = self.detail;
            // Zero without near ground, else where its height has faded out.
            uniforms[SKY_AT+14] = if self.relief.is_some() { relief::end() } else { 0. };
            // Negative W selects world projection instead of vertex tinting.
            for (slot, size) in uniforms[TILE_TINTS_AT..RECTS_AT].chunks_exact_mut(4).zip(sizes) {
                slot[3] = -size;
            }
        } else {
            uniforms[TILE_TINTS_AT + 3] = self.ground_vertex_tint as u8 as f32;
        }
        self.breeze.pack(&mut uniforms[BREEZE_AT..SKY_AT]);
        if let Some(sky) = self.celestial {
            uniforms[SKY_AT..SKY_AT+4].copy_from_slice(&sky.sun.extend(1.).to_array());
            uniforms[SKY_AT+4..SKY_AT+8].copy_from_slice(&sky.moon.extend(1.).to_array());
        }
        uniforms[SKY_AT+8]=self.puddles.clamp(0.,1.);
        if !self.access.reduced_motion { uniforms[SKY_AT+9]=self.lightning.clamp(0.,4.); }
        if models.is_some() && self.vfx.active() {
            self.vfx.decals(&mut uniforms[STAMPS_AT..SURFACE_AT], proj * view, &self.decal_ids);
        }
        let mut combined;
        let sources = if self.vfx.active() || !self.world_lights.is_empty() {
            combined = self.lights.clone();
            combined.extend_from_slice(&self.world_lights);
            self.vfx.lights(&mut combined, player, self.access.reduced_motion);
            &combined
        } else {
            &self.lights
        };
        let short_points = cheaper::on("lamp-points");
        let plain: Vec<crate::lights::Light>;
        // The compact programs light a surface without asking who stands before the lamp.
        let lamp_maps = self.shadow_maps && !full.bindings.compact;
        // pack_scene uses shadow flags only for the two slots cleared below.
        let sources = if !short_points && !lamp_maps && sources.iter().any(|l| l.shadow) {
            plain = sources.iter().map(|l| crate::lights::Light { shadow: false, ..*l }).collect();
            &plain
        } else { sources };
        let panels;
        let rects = if self.world_rect_lights.is_empty() {
            &self.rect_lights
        } else {
            panels = [&self.rect_lights[..], &self.world_rect_lights[..]].concat();
            &panels
        };
        let mut lights = crate::lights::pack_scene(sources, rects, player, &mut uniforms[RECTS_AT..CAPTURES_AT]).0;
        if !lamp_maps { lights[1..3].fill(0.); }
        uniforms[LIGHTS_AT..PALETTE_AT].copy_from_slice(&lights);
        // The unused fourth lane after the light and shadow counts holds
        // the focal length in pixels for subpixel strip rejection.
        uniforms[LIGHTS_AT + 3] = pixel_scale.map_or(0., |s| 0.5 * s.focal_scale.sqrt());
        // A closed room has no direct sun. Otherwise the near shadow
        // map fades to full sunlight on distant walls behind the roof.
        let palette = if self.inside_terrain { self.palette.with_sun(Vec3::ZERO) } else { self.palette };
        let outdoor = self.environment.as_ref().filter(|_| self.outdoor() && sight.is_some());
        let (palette, key) = environment::lighting(palette, self.key_direction, outdoor.map(|p| &p.env));
        let daylight = self.daylight.as_ref().filter(|_| outdoor.is_some());
        uniforms[PALETTE_AT..SHADOWS_AT].copy_from_slice(&palette.uniforms());
        if let Some(room) = &self.interior {
            if let Some((cover, pitch)) = self.interior_cover.and_then(|c| Some((c.pack()?, c.pitch()))) {
                uniforms[COVER_AT..STAMPS_AT].copy_from_slice(&cover);
                uniforms[68..84].copy_from_slice(&room.uniforms());
                uniforms[82..84].copy_from_slice(&pitch);
            } else if global_room {
                uniforms[68..84].copy_from_slice(&room.uniforms());
            }
        }
        // Match scene_response's single point/spot path. No masks are read.
        let direct_light = lights[0] == 1. && lights[1] == 0. && lights[2] == 0. && lights[15] >= -2.5;
        if lights[0] > 0. && !direct_light {
            if short_points {
                crate::lights::pack_points(&lights, &mut uniforms[RECTS_AT..CAPTURES_AT]);
            }
            let shape = crate::lights::Footprints::new(&lights, player, sight.map_or(0., |s| s.eye.y), cheaper::on("lamp-grid"));
            let side = crate::lights::GRID as u32;
            let mut last = full.light_cells_sent.borrow_mut();
            if last.as_ref().is_none_or(|(old, _)| old != &shape) {
                let grid = shape.atlas(&lights, last.as_ref(), short_points);
                if last.as_ref().is_none_or(|(_, old)| old.masks != grid.masks) {
                    r.queue().write_texture(
                        full.light_cells.as_image_copy(),
                        bytemuck::cast_slice(&grid.masks),
                        w::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(side * 8),
                            rows_per_image: None,
                        },
                        w::Extent3d {
                            width: side,
                            height: crate::lights::ATLAS_ROWS as u32,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                *last = Some((shape, grid));
            }
            let grid = &last.as_ref().unwrap().1;
            uniforms[84..88].copy_from_slice(&[
                grid.origin[0],
                grid.origin[1],
                1. / crate::lights::CELL,
                side as f32,
            ]);
            // Whole numbers travel through the block bit for bit.
            uniforms[88] = f32::from_bits(grid.outside[0]);
            uniforms[89] = f32::from_bits(grid.outside[1]);
            // The shader takes these two for what they are again.
            uniforms[90..92].copy_from_slice(&grid.wide_origin);
        }
        if let Some(sight) = sight {
            if !overhead {
                uniforms[60..68].copy_from_slice(&self.atmosphere.uniforms());
            }
            // weather.w: drifting mist and eddies have no repeating period.
            uniforms[63] = self.cloud_seconds as f32;
            uniforms[CHURN_AT..RIPPLES_AT].copy_from_slice(self.vfx.churn(sight.eye).as_flattened());
            uniforms[RIPPLES_AT..ROCK_AT].copy_from_slice(self.vfx.ripples.data.as_flattened());
            if let Some(env) = outdoor {
                let moving = environment::Moving {
                    clouds: self.cloud_shadows, lean: self.lean_light, seconds: self.cloud_seconds,
                };
                environment::pack(env, sight.eye, proj * view, self.draw_distance, moving, &mut uniforms[OUTDOOR_AT..]);
            } else if self.rock.frame[3] < 0. && self.cloud_shadows && !overhead {
                // They lie on the land and not in its frame, so none jumps when the ground is loaded anew.
                let frame = [self.rock.frame[0], self.rock.frame[1]];
                environment::pack_open_clouds(frame, self.cloud_seconds, &mut uniforms[OUTDOOR_AT..]);
            }
            uniforms[56..60].copy_from_slice(&sight.eye.extend(self.water_seconds).to_array());
            let extent = r.extent();
            let frame = if mirror.is_some() && r.planar_resolution() == crate::renderer::PlanarResolution::Half {
                [extent.width.div_ceil(2), extent.height.div_ceil(2)]
            } else { [extent.width, extent.height] };
            let display = target.map_or(frame, |t| [t.width(), t.height()]);
            uniforms[CUTS_AT..CUTS_AT + cuts::FLOATS].copy_from_slice(&cuts::uniforms(
                self.window,
                self.roof_cut,
                player,
                sight,
                proj * view,
                frame,
                display,
            ));
            if parallel {
                // sun_far_norm.w selects parallel view rays in landscape.wgsl.
                uniforms[SHADOWS_AT + 39] = 1.;
                uniforms[CUTS_AT..CUTS_AT + 3].copy_from_slice(&sight.forward.to_array());
            }
        }
        let light = daylight.and_then(|d| d.direction)
            .or_else(|| key.try_normalize())
            .filter(|d| outdoor.is_some() || d.y.abs() < 0.99999)
            .unwrap_or_else(|| Vec3::new(-0.7, 0.65, 0.3).normalize());
        uniforms[52..56].copy_from_slice(&light.extend(self.twilight.clamp(0., 1.)).to_array());
        let softness = self.shadow_softness.max(0.).min(12.);
        uniforms[SHADOWS_AT + 33] = match r.quality_tier() {
            2.. => 0.,
            1 => -softness,
            _ if self.fixed_shadow_filter => -softness,
            _ => softness,
        };
        uniforms[SHADOWS_AT + 38] = self.physical_ground as u8 as f32;
        if let Some(level)=mirror {
            uniforms[SKY_AT+10]=1.;
            uniforms[SKY_AT+11]=level;
        }
        // Where the sun's maps are drawn from: here, or a few paces back (kept_shadows.rs).
        let mut kept = full.kept.borrow_mut();
        let keep = self.keep_shadows && self.shadow_maps && models.is_some() && self.pages.is_empty() && self.relief.is_none()
            && !level_view && self.far_cascade_halves().1 <= 1;
        let here = kept_shadows::Stand {
            player,
            light,
            // A reflection looks up from under the water.
            eye: sight.map_or(player, |s| mirror.map_or(s.eye, |level| s.eye.with_y(2. * level - s.eye.y))),
            focal: detail_scale.map_or(0., |s| s.focal_scale),
        };
        let shared_kept = keep && planar && mirror.is_none() && std::mem::take(&mut kept.shared);
        let stands = if !keep {
            if models.is_some() { kept.forget(); }
            [here; 2]
        } else if shared_kept || sample.as_ref().is_some_and(|s| s.reuse_shadow) {
            kept.last().unwrap_or([here; 2])
        } else {
            kept.stand(here)
        };
        // Without maps every place lies outside the near one, where all is lit.
        let sun = if self.shadow_maps { cascade_matrix(stands[0].player, stands[0].light, 24.).0 } else {
            uniforms[SHADOWS_AT + 33] = 0.;
            Mat4::from_cols(glam::Vec4::ZERO, glam::Vec4::ZERO, glam::Vec4::ZERO, glam::vec4(2., 2., 0.5, 1.))
        };
        // The compact programs lay the live map over the bake, so it holds only who stands and
        // moves. The full ones replace the bake's models near the player and need them all.
        let compact_shadows = full.bindings.compact && self.compact_shadows && self.shadow_maps;
        uniforms[SHADOWS_AT + 35] = compact_shadows as u8 as f32;
        let bodies_only = compact_shadows && daylight.is_some_and(|d| d.grid.is_some());
        uniforms[OUTDOOR_AT + environment::TERRAIN_CASTER] =
            (self.shadow_maps && self.terrain_shadows && !bodies_only) as u8 as f32;
        // Without them the compact ground and models never look at the near map. What still does
        // is drawn by the full programs: plants, falling water, panes and scenery.
        let near_read = !full.bindings.compact || compact_shadows || !self.cover.is_empty()
            || self.scatter.is_some() || falls.is_some()
            || models.is_some_and(|models| models.iter().any(Batch::reads_near_map));
        let (far_halves, far_count) = self.far_cascade_halves();
        if let Some(grid) = daylight.and_then(|d| d.grid) {
            // Negative count selects the bake in place of the far maps.
            uniforms[SHADOWS_AT + 32] = if bodies_only { -2. } else { -1. };
            uniforms[SHADOWS_AT..SHADOWS_AT+4].copy_from_slice(&grid);
        }
        let mut far_mats = [Mat4::IDENTITY; FAR_CASCADES];
        if far_count > 0 {
            uniforms[SHADOWS_AT + 32] = far_count as f32;
            for i in 0..far_count {
                let half = far_halves[i];
                let (mat, depth_range) = cascade_matrix(stands[1].player, stands[1].light, half);
                far_mats[i] = mat;
                let texel = (2. * half) / SUN_SIDE as f32;
                uniforms[SHADOWS_AT + i * 16..SHADOWS_AT + (i + 1) * 16]
                    .copy_from_slice(&mat.to_cols_array());
                uniforms[SHADOWS_AT + 34 + i] = (1.5 * texel) / depth_range;
                uniforms[SHADOWS_AT + 36 + i] = 2.6 * texel;
            }
        }
        if let Some((position, radius, color)) = self.lamp {
            uniforms[40..44].copy_from_slice(&position.extend(radius).to_array());
            uniforms[44..47].copy_from_slice(&color.to_array());
        }
        uniforms[47] = (!self.parallax) as u8 as f32;
        uniforms[39] = sample.as_ref().is_some_and(|s| s.flat_models) as u8 as f32;
        uniforms[38] = overhead as u8 as f32;
        // intensity.rgb is the lamp. Its fourth float was spare.
        uniforms[47] = if self.peat_water { -1. } else { self.shore_ice.clamp(0., 1.) };
        // A room has no night of its own: its light is what the game says it is.
        uniforms[36] = (self.night && !global_room) as u8 as f32;
        if let Some(cutaway) = cutaway {
            uniforms[37] = self.cutaway_amount;
            uniforms[48..52].copy_from_slice(&cutaway);
        }
        uniforms[20..36].copy_from_slice(&sun.to_cols_array());
        self.last_view
            .set(models.map(|_| (proj * view, camera_cull, detail_scale)));
        uniforms[..16].copy_from_slice(&(proj * view).to_cols_array());
        uniforms[16..20].copy_from_slice(&params);
        uniforms[67] = self.wheel_seconds; // trail.w
        r.queue()
            .write_buffer(&self.camera, 0, bytemuck::cast_slice(&uniforms));
        // The reflected view rendered these world-space shadow maps just
        // before this pass. Reuse only when neither eye can change the set of
        // casters or the receiver mask. The camera itself still culls per eye.
        work_for(0);
        let shared_shadows = shared_kept || !keep && planar && mirror.is_none() && cull_pixels == 0.
            && models.is_some_and(|models| models.iter().all(|b| {
                !b.casts_sun_shadow || (b.levels().is_empty()
                    && !(self.trim_sun_shadows && b.any_cutout()))
            }));
        if let Some(s) = sample.as_deref_mut().filter(|_| !shared_shadows) {
            s.visible_triangles = 0;
            s.shadow_triangles = 0;
            s.ground_shadow_triangles = [0; 3];
            s.ground_shadow_draws = [0; 3];
            s.visible_instances = 0;
            s.model_colour_draws = 0;
            s.skipped_instances = 0;
            s.group_rejected = 0;
            s.stand_in_instances = 0;
            s.sun_instances = 0;
            s.skipped_sun_instances = 0;
            s.sun_stand_in_instances = 0;
        }
        let shadow_start = std::time::Instant::now();
        if let Some(models) = models && keep && !shared_shadows {
            let frame = kept_shadows::Frame {
                r, target, full, models,
                // The other eye of this frame sees other receivers.
                camera: (!planar && mirror.is_none()).then_some(proj * view),
                trim: (self.trim_sun_shadows && !planar).then_some(proj * view),
                detail: detail_scale,
                cull_pixels,
            };
            kept.look(models, self.breeze.wind.length());
            if !sample.as_ref().is_some_and(|s| s.reuse_shadow)
                && (!global_room || self.interior.is_some_and(|room| room.sunlit())) {
                let maps = [(sun, 24.), (far_mats[0], far_halves[0])];
                self.keep_sun(&frame, &mut kept, stands, &maps[..1 + far_count], &mut streams, sample.as_deref_mut());
            }
            self.keep_lamps(&frame, &mut kept, &lights, &mut streams, sample.as_deref_mut());
            kept.shared = mirror.is_some();
        }
        drop(kept);
        if let Some(models) = models
            && !shared_shadows
            && !keep
            && self.shadow_maps
            && near_read
            && !sample.as_ref().is_some_and(|s| s.reuse_shadow)
            && (!global_room || self.interior.is_some_and(|room| room.sunlit()))
        {
            let holes = models.iter().any(|b| b.casts_sun_shadow && b.any_cutout());
            let trim = |pass: &mut w::RenderPass, light, stream: &mut Stream| {
                // Depth-only solid casters are cheap. Reserve the extra draw
                // and vertex stream for passes that sample material alpha.
                if holes && self.trim_sun_shadows {
                    receivers::restrict(pass, proj * view, light, r, &full.receiver_mask, stream);
                }
            };
            let land: Vec<bool> = if bodies_only { models.iter().map(|b| b.cells.is_some()).collect() } else { vec![] };
            let mut casters = VisibleBatches::collect(
                r,
                models,
                sun,
                if bodies_only { BatchView::SunPart(&land, false) } else { BatchView::Sun },
                sun_cull(24.),
                detail_scale,
                &mut streams.shadow,
            );
            if self.relief.is_some() && self.culling && !bodies_only {
                casters.clip_zone(models,sun,player,Default::default(),true);
            }
            r.shadow_pass(target, &full.shadow, |pass| {
                trim(pass, sun, &mut streams.receiver_masks[0]);
                if self.terrain_shadows && !bodies_only {
                    self.cast_ground(pass, &full.terrain_sun, &full.terrain_sun_group, sun, 0, sample.as_deref_mut());
                }
                pass.set_pipeline(&full.sun);
                pass.set_bind_group(0, &full.sun_group, &[]);
                if let Some(s) = sample.as_deref_mut() {
                    s.shadow_triangles += casters.triangles;
                    s.sun_instances = casters.placements.len();
                    s.skipped_sun_instances = casters.skipped;
                    s.sun_stand_in_instances = casters.stand_in_instances;
                }
                casters.draw(pass, models, Draw::Solid);
                if holes {
                    casters.draw_shadow(pass, models, &full.painted_sun, &full.painted_sun_group);
                }
            });
            if far_count > 0 {
                let mut far_casters = Vec::with_capacity(far_count);
                for (i, mat) in far_mats[..far_count].iter().enumerate() {
                    r.queue().write_buffer(
                        &full.cascade_faces,
                        (i * FACE_STEP) as u64,
                        bytemuck::cast_slice(&mat.to_cols_array()),
                    );
                    let casters = VisibleBatches::collect(
                        r,
                        models,
                        *mat,
                        BatchView::Sun,
                        sun_cull(far_halves[i]),
                        detail_scale,
                        &mut streams.cascades[i],
                    );
                    if let Some(s) = sample.as_deref_mut() {
                        s.shadow_triangles += casters.triangles;
                        s.sun_instances += casters.placements.len();
                        s.skipped_sun_instances += casters.skipped;
                        s.sun_stand_in_instances += casters.stand_in_instances;
                    }
                    far_casters.push(casters);
                }
                let views = full.cascade_views[..far_count].iter();
                r.depth_passes(target, crate::timing::GpuPass::Cascade, views, |i, pass| {
                    let group = &full.cascade_groups[i];
                    trim(pass, far_mats[i], &mut streams.receiver_masks[i + 1]);
                    pass.set_pipeline(&full.lamp_shadow);
                    pass.set_bind_group(0, group, &[]);
                    if self.terrain_shadows {
                        self.cast_ground(pass, &full.terrain_far, group, far_mats[i], i + 1, sample.as_deref_mut());
                        pass.set_pipeline(&full.lamp_shadow);
                    }
                    far_casters[i].draw(pass, models, Draw::Solid);
                    if holes {
                        far_casters[i].draw_shadow(pass, models, &full.painted_lamp, group);
                    }
                });
            }
        }
        // Shadows from the lights that ask for them: the casters in range, seen six ways.
        if let Some(models) = models.filter(|_| !shared_shadows && !keep) {
            let alone = !planar && mirror.is_none();
            let seen = crate::scene::frustum(proj * view).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
            for (n, (at, range)) in crate::lights::casting(&lights).into_iter().flatten().enumerate() {
                // Out of the picture a lamp lights no pixel. A reflection's maps serve the camera too.
                if alone && !intersects_radius(&seen, at, range) { continue; }
                let near = VisibleBatches::near(r, models, at, range, &mut streams.lamps[n]);
                let views = crate::lights::cube_faces(at, range);
                let casters: [_; 6] = std::array::from_fn(|i|
                    near.within(models, views[i], &mut streams.faces[n][i]));
                for (face, view) in views.iter().enumerate() {
                    r.queue().write_buffer(
                        &full.lamp_faces,
                        ((n * 6 + face) * FACE_STEP) as u64,
                        bytemuck::cast_slice(&view.to_cols_array()),
                    );
                }
                let holes = models.iter().any(Batch::has_cutout);
                let views = full.lamp_views[n * 6..n * 6 + 6].iter();
                r.depth_passes(target, crate::timing::GpuPass::Local, views, |face, pass| {
                    let group = &full.lamp_groups[n * 6 + face];
                    pass.set_pipeline(&full.lamp_shadow);
                    pass.set_bind_group(0, group, &[]);
                    casters[face].draw(pass, models, Draw::Solid);
                    if holes {
                        casters[face].draw_shadow(pass, models, &full.painted_lamp, group);
                    }
                });
                if let Some(s) = sample.as_deref_mut() {
                    s.shadow_triangles += casters.iter().map(|c| c.triangles).sum::<u64>();
                }
                for (cache, seen) in streams.faces[n].iter_mut().zip(casters) { cache.keep(seen); }
                streams.lamps[n].retain_picture(near);
            }
        }
        let shadow_us = shadow_start.elapsed().as_micros() as usize;
        let visibility_start = std::time::Instant::now();
        let level = models.and_then(|m| m.first()).and_then(|b| b.cells.as_deref())
            // Delayed cell queries must not discard a placement before
            // the terrain depth test gets to see it in the current frame.
            .filter(|_| self.pages.is_empty() && mirror.is_none() && r.scene_format() != COLOR);
        let mut history = level.map(|cells| cells.history.lock().unwrap());
        let camera_cells = level.zip(history.as_mut()).and_then(|(cells, h)| {
            let sight = match camera {
                Camera::Walk { sight, .. } => sight,
                Camera::Scene { rig, .. } => rig.sight(),
                Camera::Map { .. } => return None,
            };
            if !std::mem::take(&mut h.prepared) {
                h.prepare(r, cells, proj * view, sight, self.culling);
            }
            self.culling.then(|| h.camera(cells))
        });
        let mut visible_models = models.map(|m| {
            VisibleBatches::collect(r, m, proj * view, BatchView::Camera(barriers, camera_cells),
                camera_cull, detail_scale, &mut streams.models)
        });
        if self.relief.is_some() && self.culling
            && let (Some(m),Some(v),Some(s))=(models,visible_models.as_mut(),sight) {
            v.clip_zone(m,proj*view,s.eye,self.haze_lod(s.eye),false);
        }
        if mirror.is_none() && let Some(visible) = &visible_models {
            self.model_counts.set((visible.stand_in_instances, visible.skipped, visible.placements.len()));
            self.models_walled.set(visible.walled);
        }
        let visible_us = visibility_start.elapsed().as_micros() as usize;
        let surfaces_start = std::time::Instant::now();
        let layers = full.layer_colour.as_ref().filter(|_| full.bindings.compact
            || (outdoor.is_none() && rects.is_empty() && foliage::plain_light(&uniforms)));
        let uses = if full.surface_depth.is_some()
            && let (Some(models), Some(visible)) = (models, visible_models.as_mut()) {
            let slots = if layers.is_some() { full.vertex_layers.as_slice() } else { &[] };
            visible.camera_surfaces(models, slots, &uniforms, self.breeze, streams.models.picture.as_deref_mut().unwrap())
        } else { Vec::new() };
        if mirror.is_none() {
            let retained = streams.models.picture.as_deref().map_or(0, |p| p.retained);
            self.model_cpu.set([shadow_us, visible_us, surfaces_start.elapsed().as_micros() as usize, retained]);
        }
        let zone_view = if mirror.is_none() && let (Some(m),Some(v),Some(s))=(models,visible_models.as_mut(),sight) {
            // The small pipeline is equivalent only on plain outdoor land
            // with fixed daylight. Fall back to the general shader for
            // weathering, skinned cliffs and live cascades, and on each tile
            // that a lamp or decal can reach.
            let far = full.zone_far.is_some() && full.bindings.colour.painted
                && full.bindings.terrain_light.is_some() && self.terrain_sizes.is_some()
                && self.rock.frame[3]==0. && self.physical_ground && !self.night
                && uniforms[SHADOWS_AT+32]<0. && outdoor.is_some_and(|e|e.fixed_ground_sun())
                && uniforms[SKY_AT+8]==0.
                && uniforms[SURFACE_AT..SURFACE_AT+3]==[0.;3]
                && uniforms[SURFACE_AT+6..SURFACE_AT+8]==[0.;2];
            // Match the bank fade and the longest possible haze_detail
            // extension (135 * 1.6). Bounce ends at 220 metres.
            let start = if far {
                (230./uniforms[OUTDOOR_AT+3]).max(216.*self.detail).max(220.)+1.
            } else { f32::INFINITY };
            let stamps = &uniforms[STAMPS_AT..SURFACE_AT];
            // The simple lighting draws the tiles under a mark once more.
            let marked = full.marks.is_some() && stamps[0] > 0.;
            let small = visibility::Small {
                far: start,
                marked: if far { visibility::reaches(&lights,stamps) } else { vec![] },
                decals: (marked || full.zone_land.is_some() && open_land::applies(&uniforms))
                    .then(|| visibility::decals(stamps).collect()),
            };
            self.visibility(r,proj*view,s.eye,m,v,&small)
        } else { None };
        let mut sorted = std::mem::take(&mut streams.glass);
        if let (Some(m), Some(v)) = (models, visible_models.as_ref()) {
            sorted.update(m, v, view.inverse().w_axis.truncate());
        }
        let queries = history.as_ref().and_then(|h| h.queries());
        let rules = (models.is_some() && !self.inside_terrain && !self.cover.is_empty())
            .then_some(&self.cover);
        if let Some(rules) = rules && (zone_view.is_none() || self.relief.is_none()) {
            rules.prepare(r, proj * view, view.inverse().w_axis.truncate(),None);
        }
        let plants = full.plants.as_ref().map(|p| p.pick(r,scatter::plant::clear(&uniforms)));
        let scatter = self.scatter.as_ref().filter(|_| models.is_some());
        if let Some(cover) = scatter {
            cover.prepare(r, proj * view, view.inverse().w_axis.truncate(), self.breeze);
        }
        let debris = if models.is_some() {
            self.vfx
                .simulate(r, &self.solver, self.access.reduced_motion)
        } else {
            vec![]
        };
        let textured = models.is_some_and(|m| m.iter().any(Batch::any_painted));
        let smooth = models.is_some_and(|m| m.iter().any(Batch::any_smooth));
        use crate::timing::{Sections, GpuPass};
        let open_depth = zone_view.as_ref().is_some_and(|v| v.after_depth());
        let ground_count = std::cell::Cell::new(0);
        let draw_surface = |pass: &mut w::RenderPass, timer: &Sections| {
            let cut = mirror.is_some() || self.terrain_bands.is_some_and(|b| b[3] < 0.);
            let (pipeline,group,sky) = full.ground(r, cut);
            pass.set_bind_group(1, sky, &[]);
            timer.measure(pass, GpuPass::Terrain, |pass|
                self.draw_ground(pass, pipeline, group, Some(proj * view)))
        };
        let prepass = |pass: &mut w::RenderPass, set: usize, timer: &Sections| {
            work_for(1);
            if set == 0 && let (Some(models), Some(visible)) = (models, visible_models.as_ref()) {
                timer.measure(pass, GpuPass::Models, |pass| {
                if let Some((depth, group)) = &full.prepass {
                    pass.set_pipeline(depth);
                    pass.set_bind_group(0, group, &[]);
                    visible.draw(pass, models, Draw::Plain);
                    if let Some(cover) = scatter { cover.draw(pass); }
                    if let Some(rules) = rules { rules.draw(pass,1,(depth,group),plants.and_then(|p| p.depth.as_ref())
                        .map(|p| (p.each_ref(),&full.painted_group))); }
                }
                if let Some(depth) = &full.surface_depth {
                    for (programs, (enabled, which)) in depth.iter().zip([(textured, Draw::Painted), (smooth, Draw::Rounded)]) {
                        if !enabled { continue; }
                        pass.set_bind_group(0, &full.painted_group, &[]);
                        visible.draw_filtered(pass, models, which, None, Some(SurfacePass::Depth { programs, uses: &uses }));
                    }
                }
                });
            }
            // The ground passes strict depth, the models shade at equal
            // depth. This preserves ties and gives both to the pyramid.
            if open_depth && set == 0 { ground_count.set(draw_surface(pass, timer)); }
            if let Some(queries) = queries {
                pass.set_pipeline(&full.cell_boxes);
                pass.set_bind_group(0, &full.painted_group, &[]);
                queries.draw(pass, set);
            }
        };
        let scene = |pass: &mut w::RenderPass, timer: &Sections| {
            work_for(2);
            if let Some(draws) = visible_models.as_ref().and_then(|v| v.indirect.as_ref()) {
                draws.ready.set(true);
            }
            let mut glass = None;
            timer.measure(pass, GpuPass::Models, |pass| {
            if let (Some(models), Some(visible)) = (models, visible_models.as_ref()) {
                pass.set_pipeline(&full.props);
                pass.set_bind_group(0, &full.props_group, &[]);
                if let Some(s) = sample.as_deref_mut() {
                    s.visible_triangles = visible.triangles;
                    s.visible_instances = visible.placements.len();
                    s.model_colour_draws = visible.colour_model_draws(models);
                    s.skipped_instances = visible.skipped;
                    s.group_rejected = visible.group_rejected;
                    s.stand_in_instances = visible.stand_in_instances;
                }
                visible.draw_filtered(pass, models, Draw::Plain, Some(false), None);
                if let Some(cover) = scatter { cover.draw(pass); }
                if let Some(rules) = rules {
                    rules.draw(pass,2,(&full.props,&full.props_group),
                        plants.map(|p| (p.colour.each_ref(),&full.painted_group)));
                }
                // Both are asked for in every frame, so that both are begun.
                let small = full.lean.as_ref().filter(|_| textured || smooth)
                    .map(|lean| lean.each_ref().map(Later::get))
                    .and_then(|[a, b]| Some([a?, b?]));
                let room = full.room.as_ref().filter(|_| (textured || smooth) && closed_room::applies(&uniforms))
                    .map(|room| room.each_ref().map(Later::get))
                    .and_then(|[a, b]| Some([a?, b?]));
                for (i, (enabled, pipeline, which)) in [(textured, &full.painted, Draw::Painted),
                    (smooth, &full.rounded, Draw::Rounded)].into_iter().enumerate() {
                    if !enabled { continue; }
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &full.painted_group, &[]);
                    // One pass over the models, so of two faces at the same depth the
                    // same one is seen as with the full program alone.
                    let choice = (small.is_some() || room.is_some() || layers.is_some()).then(|| SurfacePass::Colour {
                        full: pipeline,
                        lean: small.as_ref().map(|p| &p[i]),
                        room: room.as_ref().map(|p| &p[i]),
                        layer: layers.map(|p| &p[i]),
                        uses: &uses,
                    });
                    visible.draw_filtered(pass, models, which, Some(false), choice);
                }
                if models.iter().any(|m| m.scenery) {
                    for (i, (enabled, which)) in [(true, Draw::Plain), (textured, Draw::Painted), (smooth, Draw::Rounded)].into_iter().enumerate() {
                        if enabled {
                            pass.set_pipeline(&full.scenery[i]);
                            pass.set_bind_group(0, &full.painted_group, &[]);
                            visible.draw_filtered(pass, models, which, Some(true), None);
                        }
                    }
                }
                glass = Some(visible);
            }
            });
            let count = if !self.pages.is_empty() && let Some((pipeline,group)) = &full.zone_pipeline {
                // Compact ground cuts by itself.
                let cut = self.terrain_bands.is_some_and(|b| b[3]<0.) && !full.bindings.compact;
                let (pipeline,group,sky) = if cut {
                    let (p,g,s) = full.zone_cut(r);
                    (p,g,s)
                } else {(pipeline,group,full.panorama.zone.as_ref().expect("zone panorama"))};
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0,group,&[]);
                pass.set_bind_group(1, sky, &[]);
                let eye = sight.map_or(player,|s|s.eye);
                let draw = |pass:&mut w::RenderPass,water| match &zone_view {
                    Some(frame) => frame.draw(pass,Some(water)),
                    None => self.draw_zone(pass,proj*view,eye,Some(water),None),
                };
                timer.measure(pass,GpuPass::Terrain,|pass| draw(pass,false))
                    + timer.measure(pass,GpuPass::Water,|pass| draw(pass,true))
            } else if open_depth {
                ground_count.get()
            } else {
                draw_surface(pass, timer)
            };
            // Over the solid scene, under the sky's haze, glass and particles. Not in a mirror, nor
            // under the editor's cut through the land.
            if let Some(m) = full.marks.as_ref().filter(|_| models.is_some() && mirror.is_none()
                    && self.terrain_bands.is_none_or(|b| b[3] >= 0.))
                && let Some(seen) = marks::Seen::new(&uniforms[STAMPS_AT..SURFACE_AT], proj * view, r.extent()) {
                let eye = sight.map_or(player, |s| s.eye);
                marks::draw(r, pass, m, &seen, models.zip(visible_models.as_ref()), |pass| {
                    if m.programs.zone != !self.pages.is_empty() { return; }
                    match zone_view.as_ref().filter(|_| m.programs.zone) {
                        Some(frame) => frame.draw_marked(pass),
                        None if m.programs.zone => { self.draw_zone(pass, proj * view, eye, Some(false), None); }
                        None if self.count > 0 && !self.inside_terrain => { self.draw_ground_mesh(pass, Some(proj * view)); }
                        None => {}
                    }
                });
            }
            if mirror.is_none() {
                self.zone_counts.set((count,zone_view.is_some()));
            }
            if let Some(s) = sample {
                s.terrain_triangles = count;
            }
            if models.is_some() {
                pass.set_pipeline(&full.sky);
                pass.set_bind_group(0, &full.sky_group, &[]);
                pass.set_bind_group(1, &full.panorama.sky, &[]);
                pass.draw(0..3, 0..1);
            }
            // They stand in the scene and hide what is behind them, also from the particles.
            if mirror.is_none() && models.is_some() { self.panes.draw(pass); }
            // Over the finished solid scene and its sky, under the particles.
            if let (Some(visible), Some(models)) = (glass, models) {
                let eye = view.inverse().w_axis.truncate();
                for (art, vertices, chunks) in &self.cracks {
                    pass.set_pipeline(&full.crack_pipeline);
                    pass.set_bind_group(0, &full.painted_group, &[]);
                    pass.set_bind_group(1, &art.group, &[]);
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    chunks.submit(eye, proj * view, |range| pass.draw(range, 0..1));
                }
                visible.draw_see_through(pass, models, &sorted, &full.see_through, &full.painted_group);
            }
            if let Some((buffer, count)) = &falls {
                pass.set_pipeline(&full.falls);
                pass.set_bind_group(0, &full.painted_group, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
            for (buffer, arguments) in &debris {
                pass.set_pipeline(&full.shards);
                pass.set_bind_group(0, &full.effect_cam_group, &[]);
                pass.set_bind_group(1, &full.effect_sheets_group, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw_indirect(arguments, 0);
            }
            if let Some((instances, count)) = &particles {
                pass.set_pipeline(&full.billboards);
                pass.set_bind_group(0, &full.particle_group, &[]);
                pass.set_vertex_buffer(0, instances.slice(..));
                pass.draw(0..6, 0..*count);
            }
            if let Some((vbuf, ibuf, alpha_count, total_count)) = &effects_draw {
                pass.set_vertex_buffer(0, vbuf.slice(..));
                pass.set_index_buffer(ibuf.slice(..), w::IndexFormat::Uint32);
                if *alpha_count > 0 {
                    pass.set_pipeline(&full.effect_alpha);
                    pass.set_bind_group(0, &full.effect_cam_group, &[]);
                    pass.set_bind_group(1, &full.effect_sheets_group, &[]);
                    pass.draw_indexed(0..*alpha_count, 0, 0..1);
                }
                if *total_count > *alpha_count {
                    pass.set_pipeline(&full.effect_add);
                    pass.set_bind_group(0, &full.effect_cam_group, &[]);
                    pass.set_bind_group(1, &full.effect_sheets_group, &[]);
                    pass.draw_indexed(*alpha_count..*total_count, 0, 0..1);
                }
            }
            if let Some((instances, split, count)) = &spells {
                pass.set_pipeline(&full.spell_add);
                pass.set_bind_group(0, &full.effect_cam_group, &[]);
                pass.set_bind_group(1, &full.effect_sheets_group, &[]);
                pass.set_vertex_buffer(0, instances.slice(..));
                if *split > 0 {
                    pass.draw(0..6, 0..*split);
                }
                if count > split {
                    pass.set_pipeline(&full.field_add);
                    pass.draw(0..768, *split..*count);
                }
            }
        };
        let depth_fallback = |pass: &mut w::RenderPass| {
            let Some(depth) = &full.fallback_depth else { return };
            if let (Some(models), Some(visible)) = (models, visible_models.as_ref()) {
                let unculled = (level.is_some() && self.culling).then(|| VisibleBatches::collect(
                    r, models, proj * view, BatchView::Camera(barriers, None),
                    camera_cull, detail_scale, &mut Stream::default(),
                ));
                let visible = unculled.as_ref().unwrap_or(visible);
                pass.set_pipeline(&depth.plain);
                pass.set_bind_group(0, &depth.plain_group, &[]);
                visible.draw(pass, models, Draw::Plain);
                if let Some(cover) = scatter { cover.draw(pass); }
                if let Some(rules) = rules { rules.draw(pass,3,(&depth.plain,&depth.plain_group),None); }
                if models.iter().any(Batch::any_painted) {
                    pass.set_pipeline(&depth.painted);
                    pass.set_bind_group(0, &full.painted_group, &[]);
                    visible.draw(pass, models, Draw::PaintedDepth);
                }
            }
            self.draw_ground(pass, &depth.ground, &depth.ground_group, Some(proj * view));
        };
        let hud = |pass: &mut w::RenderPass| {
            if let Some(buffer) = &buffer {
                pass.set_pipeline(r.canvas_pipeline(target,&self.overlay));
                pass.set_bind_group(0, &self.icons, &[]);
                pass.set_bind_group(1, self.map_picture(), &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                ui.submit(pass, r.hud_extent(target));
            }
        };
        if let Some(sight) = sight.filter(|_| mirror.is_none() && models.is_some()) {
            let fog = self.interior.and_then(|room| match room.fog {
                Some(Fog::Density { color, per_metre }) => Some((color, per_metre)),
                _ => None,
            });
            let start = std::time::Instant::now();
            self.panes.prepare(r, proj * view, sight.eye, player, self.near(), self.samples() as u32, fog, self.access.reduced_motion);
            self.portal_us.set(start.elapsed().as_micros() as usize);
        }
        // The sun's share of the light on level ground: what a shadow there can take.
        let sun_share = {
            let sun = palette.ground_sun.element_sum() * light.y.max(0.);
            sun / (sun + palette.ground_fill.above.element_sum()).max(1e-6)
        };
        let patches = models.zip(sight).filter(|_| self.body_patches && mirror.is_none() && !overhead)
            .and_then(|(models, sight)| patches::Frame::new(r, full, models, &patches::View {
                vp: proj * view, eye: sight.eye, player, near_map: self.shadow_maps && (compact_shadows || !full.bindings.compact),
                sun: (!self.shadow_maps).then_some((light, sun_share)),
                grid: daylight.and_then(|d| d.grid),
            }, &mut streams.patches));
        let media = models.and_then(|_| self.vfx.media(view, proj, self.access.reduced_motion));
        let soft = spells.as_ref().zip(region).map(|((buffer, _, first), rect)|
            soft::Frame::new(full, buffer, *first, broad.len(), rect));
        r.paint_layers_with_projection(
            target,
            &self.msaa.borrow(),
            models.map(|_| proj),
            outdoor,
            media,
            soft,
            patches,
            daylight.and_then(|d| d.air.as_ref()).zip(sight)
                .map(|(air, s)| air.frame(proj * view, proj, s.eye, self.draw_distance,
                    outdoor.map_or([[1.;3];2], |p| p.sheets))),
            lens.map(|mut l| {
                if self.access.reduced_motion { l.shutter = 0.; }
                (proj * view, l, mirror.is_some(), &self.vfx)
            }),
            queries,
            zone_view.as_ref(),
            shared_shadows,
            prepass,
            scene,
            depth_fallback,
            r.native_for(target),
            hud,
        );
        streams.glass = sorted;
        if let Some(visible) = visible_models {
            if let Some(p) = streams.models.picture.as_deref_mut() { p.uses = uses; }
            streams.models.retain_picture(visible);
        }
        streams.hud_vertices = ui.vertices;
        if let Some(rules) = rules { rules.report(r); }
        if let Some(h) = history.as_mut() {
            h.submitted();
        }
    }
}

type Ground=(w::RenderPipeline,w::BindGroup,w::BindGroup);
// Ground programs that an ordinary zone never draws with. They are large, so
// each is created when first needed. The program cache keeps the pipelines
// when new images or another sky replace the bindings.
impl Full {
    /// A single mesh can use the same discard-free fragment stage as the zone
    /// tiles. Keep the one-stream vertex layout and the strict depth test.
    fn ground(&self, r: &Renderer, cut: bool) -> &Ground {
        let cell = if cut { &self.ground_cut } else { &self.ground };
        cell.get_or_init(|| self.make_ground(r, false, cut))
    }
    /// Zone pages with the discards for the editor's height cut.
    fn zone_cut(&self,r:&Renderer)->&Ground {self.zone_cut.get_or_init(||self.make_ground(r,true,true))}
    fn make_ground(&self,r:&Renderer,zone:bool,cut:bool)->Ground {
        static ATTRIBUTES:[[w::VertexAttribute;3];2]=[
            w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
            w::vertex_attr_array![3=>Float32x3,4=>Float32x3,5=>Float32x3],
        ];
        let buffers=ATTRIBUTES.each_ref().map(|attributes| w::VertexBufferLayout {
            array_stride:36,step_mode:w::VertexStepMode::Vertex,attributes,
        });
        let module=&self.program.module;
        let pipeline=self.program.pipeline(r,&w::RenderPipelineDescriptor {
            label:Some("landscape"),
            layout:None,
            vertex:w::VertexState {
                module,entry_point:Some(if zone {"vs_zone"} else {"vs"}),
                compilation_options:Default::default(),
                buffers:if zone {&buffers} else {&buffers[..1]},
            },
            fragment:Some(w::FragmentState {
                module,entry_point:Some(match (self.bindings.compact, cut) {
                    (true, true) => "compact_ground",
                    (true, false) => "compact_ground_whole",
                    (false, true) => "fs",
                    (false, false) => "fs_zone",
                }),
                compilation_options:Default::default(),
                targets:&[Some(w::ColorTargetState {
                    format:r.scene_format(),blend:None,write_mask:w::ColorWrites::ALL,
                })],
            }),
            primitive:Default::default(),
            depth_stencil:Some(w::DepthStencilState {
                format:DEPTH,depth_write_enabled:true,
                depth_compare:if zone {w::CompareFunction::GreaterEqual} else {w::CompareFunction::Greater},
                stencil:Default::default(),bias:Default::default(),
            }),
            multisample:w::MultisampleState {count:self.samples,..Default::default()},
            multiview:None,
            cache:None,
        });
        let group=self.bindings.bind(r.device(),&pipeline,5,&self.decal_views);
        let sky=self.panorama.bind(r.device(),&pipeline);
        (pipeline,group,sky)
    }
}

/// Exchange near and far in WebGPU clip space without changing screen coordinates.
pub(crate) fn reverse_depth(proj: Mat4) -> Mat4 {
    let mut rows = proj.transpose();
    rows.z_axis = rows.w_axis - rows.z_axis;
    rows.transpose()
}

/// Move the near plane to a level water surface, for a mirrored eye below it.
/// Nothing under the surface is drawn, and no shader has to discard it. Only
/// the depth row changes, scaled so that depth stays in 0..1 across the view.
fn clip_below(proj:Mat4,view:Mat4,level:f32)->Mat4 {
    let inv=(proj*view).inverse();
    // For q=(p,1)/w this is the height above the water divided by w.
    let mut top=0f32;
    for z in [0.,1.] {
        for (x,y) in [(-1.,-1.),(1.,-1.),(-1.,1.),(1.,1.)] {
            let q=inv*glam::vec4(x,y,z,1.);
            top=top.max(q.y-level*q.w);
        }
    }
    let scale=if top>1e-6 && top.is_finite() {top.recip()} else {1.};
    let plane=view.inverse().transpose()*glam::vec4(0.,scale,0.,-level*scale);
    let mut rows=proj.transpose();
    rows.z_axis=plane;
    rows.transpose()
}
#[test]
fn the_mirror_clips_at_the_water_without_moving_the_picture() {
    use glam::Vec4Swizzles;
    let eye=Vec3::new(3.,-1.4,7.);
    for (proj,dir) in [
        (Mat4::perspective_rh(1.,16./9.,0.1,900.),Vec3::new(0.2,0.12,-1.)),
        (Mat4::perspective_rh(1.,16./9.,0.1,900.),Vec3::new(0.2,-0.2,-1.)),
        (Mat4::orthographic_rh(-20.,20.,-11.,11.,0.1,200.),Vec3::new(0.,0.6,-1.)),
    ] {
        let level=0.3;
        let view=Mat4::look_to_rh(eye,dir.normalize(),Vec3::Y);
        let (before,after)=(proj*view,clip_below(proj,view,level)*view);
        let mut kept=0;
        for i in 0..4000 {
            let f=|k:f32| (i as f32*k).fract();
            let p=eye+Vec3::new((f(0.7548777)-0.5)*300.,(f(0.5698403)-0.4)*60.,-f(0.3247180)*400.);
            let (a,b)=(before*p.extend(1.),after*p.extend(1.));
            assert!((a.xyw()-b.xyw()).abs().max_element()<1e-3*a.w.abs().max(1.));
            let inside=a.w>0. && a.x.abs()<a.w && a.y.abs()<a.w && a.z>0. && a.z<a.w;
            if inside && (p.y-level).abs()>0.01 {
                assert_eq!(b.z>=0.,p.y>level,"{p}");
                assert!(b.z<=b.w*1.0001,"{p}");
                kept+=1;
            }
        }
        assert!(kept>20,"{kept}");
    }
}

/// Light-space projection for a far sun cascade of half-width `half` metres,
/// snapped to whole texels so shadows stay put as the player walks. Returns
/// the combined matrix and its depth range in metres.
pub(crate) fn cascade_matrix(player: Vec3, light: Vec3, half: f32) -> (Mat4, f32) {
    let forward = -light;
    let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
    let up = right.cross(forward);
    let texel = (2. * half) / SUN_SIDE as f32;
    let sx = (player.dot(right) / texel).round() * texel;
    let sy = (player.dot(up) / texel).round() * texel;
    let sz = (player.dot(light) / texel).round() * texel;
    let depth_half = if half == 24. { 74.95 } else { half / light.y.abs().max(0.15) + 150. };
    let near = 0.1;
    let far = 2. * depth_half + near;
    let view = Mat4::from_cols(
        glam::Vec4::new(right.x, up.x, light.x, 0.),
        glam::Vec4::new(right.y, up.y, light.y, 0.),
        glam::Vec4::new(right.z, up.z, light.z, 0.),
        glam::Vec4::new(-sx, -sy, -(sz + depth_half), 1.),
    );
    let proj = Mat4::orthographic_rh(-half, half, -half, half, near, far);
    (proj * view, far - near)
}

#[test]
fn cascade_matrix_snaps_to_texels_and_matches_look_to() {
    let light = Vec3::new(-0.8, 0.35, 0.25).normalize();
    let half = 98.;
    let (m0, range) = cascade_matrix(Vec3::ZERO, light, half);
    let (m1, range1) = cascade_matrix(Vec3::new(0.37, 0., -0.29), light, half);
    assert_eq!(range, range1);
    let p = Vec3::new(40., 0., -55.);
    let t0 = (m0 * p.extend(1.)).truncate() * 1024.;
    let t1 = (m1 * p.extend(1.)).truncate() * 1024.;
    assert!(((t1.x - t0.x) - (t1.x - t0.x).round()).abs() < 1e-4, "{t0} {t1}");
    assert!(((t1.y - t0.y) - (t1.y - t0.y).round()).abs() < 1e-4, "{t0} {t1}");
    // Verify agreement with look_to_rh at an already-snapped origin.
    let depth_half = half / light.y.abs().max(0.15) + 150.;
    let reference = Mat4::orthographic_rh(-half, half, -half, half, 0.1, 2. * depth_half + 0.1)
        * Mat4::look_to_rh(light * depth_half, -light, Vec3::Y);
    let a = m0 * p.extend(1.);
    let b = reference * p.extend(1.);
    assert!(a.distance(b) < 1e-5, "{a} vs {b}");
}

impl Sight {
    /// Almost vertical so the horizontal heading still defines screen up.
    pub fn overhead(target: Vec3, yaw: f32, height: f32) -> Self {
        let forward = Vec3::new(yaw.sin() * 0.035, -1., -yaw.cos() * 0.035).normalize();
        Self {
            eye: target - forward * height,
            forward,
        }
    }
    /// Pick a point on a height field using the walk camera's actual projection.
    pub fn pick_ground(
        &self,
        pixel: glam::Vec2,
        height: impl Fn(glam::Vec2) -> Option<f32>,
    ) -> Option<glam::Vec2> {
        let vp = Self::projection(if self.forward.y < -0.99 { 2048. } else { 240. })
            * Mat4::look_to_rh(self.eye, self.forward, Vec3::Y);
        let (a, b) = crate::overlay::Overlay::new(vp).unproject_ray(pixel);
        let at = |t: f32| {
            let p = a.lerp(b, t);
            glam::Vec2::new(p.x, -p.z)
        };
        let above = |t: f32| height(at(t)).map(|h| a.lerp(b, t).y - h);
        if above(0.).is_some_and(|v| v <= 0.) {
            return None;
        }
        let mut lo = 0.;
        for i in 1..=240 {
            let mut hi = i as f32 / 240.;
            let Some(distance) = above(hi) else {
                lo = hi;
                continue;
            };
            if distance <= 0. {
                for _ in 0..12 {
                    let mid = (lo + hi) * 0.5;
                    if above(mid)? > 0. { lo = mid } else { hi = mid }
                }
                return Some(at(hi));
            }
            lo = hi;
        }
        None
    }
    /// The walk camera's view and projection, for picking and for drawing
    /// marks over its picture. The projection keeps the design aspect ratio.
    pub fn view_projection(&self, far: f32) -> Mat4 {
        Self::projection(far) * Mat4::look_to_rh(self.eye, self.forward, Vec3::Y)
    }
    /// Default near plane of the walk camera, in metres.
    pub const NEAR: f32 = 0.06;
    /// Vertical field of view of the walk camera, in radians.
    pub const FOV_Y: f32 = 1.08;
    /// How far the walk camera draws unless the game asks for more.
    pub const REACH: f32 = 240.;
    fn projection(far: f32) -> Mat4 {
        Self::projection_from(Self::NEAR, far)
    }
    fn projection_from(near: f32, far: f32) -> Mat4 {
        Mat4::perspective_rh(Self::FOV_Y, SIZE.width as f32 / SIZE.height as f32, near, far)
    }
}

const MIN_NEAR: f32 = 0.02;
fn clamped_near(near: f32) -> f32 {
    if near.is_finite() {
        near.clamp(MIN_NEAR, 2.0)
    } else {
        Sight::NEAR
    }
}
fn clamped_cull_pixels(pixels: f32) -> f32 {
    if pixels.is_finite() {
        pixels.clamp(0., 64.)
    } else {
        0.
    }
}
fn clamped_stand_in_pixels(pixels: f32) -> f32 {
    if pixels.is_finite() {
        pixels.clamp(0., 4096.)
    } else {
        0.
    }
}

#[test]
fn distance_settings_clamp_and_size_cull_keeps_enclosing_bounds() {
    assert_eq!(clamped_near(0.06), 0.06);
    assert_eq!(clamped_near(0.001), 0.02);
    assert_eq!(clamped_near(8.0), 2.0);
    assert_eq!(clamped_near(f32::NAN), 0.06);
    assert_eq!(clamped_near(f32::INFINITY), 0.06);

    assert_eq!(clamped_cull_pixels(0.), 0.);
    assert_eq!(clamped_cull_pixels(-3.), 0.);
    assert_eq!(clamped_cull_pixels(100.), 64.);
    assert_eq!(clamped_cull_pixels(f32::NAN), 0.);
    assert_eq!(clamped_cull_pixels(f32::NEG_INFINITY), 0.);

    assert_eq!(clamped_stand_in_pixels(0.), 0.);
    assert_eq!(clamped_stand_in_pixels(-3.), 0.);
    assert_eq!(clamped_stand_in_pixels(80.), 80.);
    assert_eq!(clamped_stand_in_pixels(5000.), 4096.);
    assert_eq!(clamped_stand_in_pixels(f32::NAN), 0.);
    assert_eq!(clamped_stand_in_pixels(f32::INFINITY), 0.);
    assert_eq!(clamped_stand_in_pixels(f32::NEG_INFINITY), 0.);

    let prop = glam::Affine3A::from_rotation_translation(
        glam::Quat::from_rotation_y(0.8), Vec3::NEG_Z * 40.,
    );
    let focal = 400. / (Sight::FOV_Y * 0.5).tan();
    let small = SizeCull::pixels(Vec3::ZERO, focal, 4.);
    assert!(!small.keep(&pack_affine(&prop), 0.05));
    assert!(small.keep(&pack_affine(&prop), 0.13));
    assert!((reach(&pack_affine(&prop), 1.) - 1.).abs() < 1e-6);

    let cam = SizeCull::pixels(Vec3::ZERO, 1000., 2.);
    // Diameter 1.0 m at 500 m covers exactly 2.0 pixels; at 501 m, fewer than 2.0.
    assert!(cam.keep(&scale_and_turn([0., 0., -500., 1., 1., 1., 0.]), 0.5));
    assert!(!cam.keep(&scale_and_turn([0., 0., -501., 1., 1., 1., 0.]), 0.5));
    // Never skip an instance the eye is inside of, even under a strict threshold.
    let strict = SizeCull::pixels(Vec3::new(0.2, 0., 0.), 1., 64.);
    assert!(strict.keep(&scale_and_turn([0., 0., 0., 1., 1., 1., 0.]), 0.5));
    let sun_strict = SizeCull::texels(Vec3::new(0.2, 0., 0.), 20.);
    assert!(sun_strict.keep(&scale_and_turn([0., 0., 0., 1., 1., 1., 0.]), 0.5));
    assert!(!sun_strict.keep(&scale_and_turn([50., 0., 0., 1., 1., 1., 0.]), 0.5));
}
#[test]
fn overhead_pick_hits_target_at_any_yaw() {
    for yaw in [0., 1.7, -2.] {
        let sight = Sight::overhead(Vec3::new(2., 5., -7.), yaw, 65.);
        let hit = sight
            .pick_ground(glam::vec2(504., 315.), |_| Some(5.))
            .unwrap();
        assert!(hit.distance(glam::vec2(2., 7.)) < 0.02);
        assert!(
            sight
                .pick_ground(glam::vec2(504., 315.), |_| None)
                .is_none()
        );
    }
}

#[test]
fn survey_pick_can_start_beyond_streamed_terrain() {
    let camera = Sight::overhead(Vec3::new(-300., 0., 0.), 0., 1000.);
    let point = Vec3::new(23., 0., -11.);
    let vp = Sight::projection(2048.) * Mat4::look_to_rh(camera.eye, camera.forward, Vec3::Y);
    let pixel = crate::overlay::Overlay::new(vp).project(point);
    let hit = camera
        .pick_ground(pixel, |p| (p.abs().max_element() <= 200.).then_some(0.))
        .unwrap();
    assert!(hit.distance(glam::vec2(23., 11.)) < 0.75, "{hit:?}");
}

#[test]
fn scenery_progress_counts_each_input_across_chunks() -> anyhow::Result<()> {
    let r = Renderer::headless()?;
    let p = Progress::new();
    let mut batch = Batch::new(&r, &[]);
    batch.place_with_progress(&r, &vec![[1.; 5]; 2050], Some(&p));
    let placements = p.snapshot();
    assert_eq!((placements.done, placements.total), (2050, 2050));
    assert_eq!(batch.instances.len(), 2050);
    batch.place_affine_with_progress(&r, &[glam::Affine3A::ZERO, glam::Affine3A::IDENTITY], Some(&p));
    let affine = p.snapshot();
    assert_eq!((affine.done, affine.total), (2, 2));
    assert_eq!(batch.instances.len(), 1);
    Ok(())
}
