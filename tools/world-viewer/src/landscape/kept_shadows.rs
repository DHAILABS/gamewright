//! Sun and lamp shadows that stay from frame to frame. Houses, stalls and trees that
//! did not move keep the depth they drew. A frame copies it and draws only who moves
//! on top. The sun's maps hold their place while the player takes a few steps, and
//! step by whole texels as they always did, so nothing swims.
use super::*;

/// A model moves when it was moved twice within this many frames. One that is placed anew
/// once in a while, as the trees are when the player walks on, only draws its map again.
const STILL_FRAMES: u32 = 30;
/// Above this wind the trees far away sway by more than a texel of the far map.
const FAR_SWAY: f32 = 0.6;
/// How the near and the far map hold: metres the player may go, metres the eye may go
/// before the choice of detail is made again.
const HOLD: [(f32, f32); 2] = [(1., 3.), (4., 8.)];
/// About a tenth of a degree: 2 cm at the foot of a 10 m house.
const TURN: f32 = 0.002;

/// From where a map is drawn.
#[derive(Clone, Copy)]
pub(super) struct Stand {
    pub player: Vec3,
    pub light: Vec3,
    pub eye: Vec3,
    /// `PixelScale::focal_scale`, or zero.
    pub focal: f32,
}
impl Stand {
    fn holds(&self, now: &Self, (walk, look): (f32, f32)) -> bool {
        self.player.distance(now.player) <= walk
            && self.eye.distance(now.eye) <= look
            && self.light.distance(now.light) <= TURN
            && (self.focal - now.focal).abs() <= 0.1 * now.focal
    }
}

/// The number of a model's last placing, for how many frames it has been so, and for how
/// many it had been as it was before.
#[derive(Clone, Copy, Default)]
struct Since {
    placed: u64,
    frames: u32,
    before: u32,
}
impl Since {
    fn moves(&mut self, placed: u64) -> bool {
        *self = if self.placed == placed {
            Self { frames: self.frames.saturating_add(1), ..*self }
        } else {
            Self { placed, frames: 0, before: self.frames }
        };
        self.frames < STILL_FRAMES && self.before < STILL_FRAMES
    }
}

/// What lies in a map: compared exactly, so that a change of any kind draws it again.
/// Which of a model's placements are in it follows from `view` and `from`.
#[derive(PartialEq)]
struct Drawn {
    view: Mat4,
    /// What chooses the detail and leaves out the small: the eye, its focal scale, the pixels.
    from: [f32; 5],
    ground: Vec<(w::Buffer, w::Buffer, u32)>,
    parts: Vec<Part>,
}
#[derive(PartialEq)]
struct Part {
    mesh: Stretch,
    indices: Option<Stretch>,
    count: u32,
    /// Where its corners begin in a buffer that others share.
    first: u32,
    /// Coordinates and surfaces decide the holes in a shadow.
    holes: Option<(Stretch, Vec<w::BindGroup>)>,
    /// The number of the model's last placing, and how many of its placements are seen.
    placed: u64,
    placements: u32,
    /// What else says which of them cast, or in what detail. Empty for nearly all models.
    given: Vec<f32>,
}
impl Drawn {
    fn of(models: &[Batch], view: Mat4, from: [f32; 5], ground: Vec<(w::Buffer, w::Buffer, u32)>, seen: &VisibleBatches) -> Self {
        let parts = seen.runs.iter().filter(|run| !run.range.is_empty()).map(|run| {
            let batch = mesh_for(models, run);
            Part {
                mesh: batch.mesh.clone(),
                indices: batch.indices.clone(),
                count: batch.count,
                first: batch.painted.as_ref().and_then(|p| p.sections.first()).map_or(0, |(span, _)| span.start),
                holes: batch.painted.as_ref().filter(|p| p.cutout)
                    .map(|p| (p.uv.clone(), p.sections.iter().map(|(_, s)| s.group.clone()).collect())),
                placed: models[run.batch].placed,
                placements: run.range.len() as u32,
                given: models[run.batch].masks.iter().copied()
                    .chain(models[run.batch].coverage.iter().map(|c| f32::from(*c == 0.)))
                    .chain(models[run.batch].haze_scale.iter().copied()).collect(),
            }
        }).collect();
        Self { view, from, ground, parts }
    }
}

/// One sun map with the depth of all that stands still.
#[derive(Default)]
struct Map {
    held: Option<Stand>,
    drawn: Option<Drawn>,
    still: Stream,
    /// The sampled map holds more than the kept one.
    passing: bool,
}
#[derive(Default)]
struct Face {
    drawn: Option<Drawn>,
    passing: bool,
}
#[derive(Default)]
pub(super) struct Kept {
    since: Vec<Since>,
    /// Per model: draw it every frame, in the near map and in the far one.
    moving: [Vec<bool>; 2],
    maps: [Map; 2],
    /// The near map's kept depth. The far one lies in the second layer of the cascades.
    near: Option<(w::Texture, w::TextureView)>,
    lamps: [[Face; 6]; crate::lights::SHADOWED],
    /// A reflection of this frame has drawn them.
    pub shared: bool,
}
impl Kept {
    /// Where to draw the two maps from. At most one steps on in a frame, unless one has to.
    pub fn stand(&mut self, now: Stand) -> [Stand; 2] {
        let mut stepped = false;
        std::array::from_fn(|i| {
            let held = &mut self.maps[i].held;
            let (walk, look) = HOLD[i];
            let slack = if stepped { 2. } else { 1. };
            match held {
                Some(held) if held.holds(&now, (walk * slack, look * slack)) => *held,
                _ => {
                    stepped = true;
                    *held.insert(now)
                }
            }
        })
    }
    /// Where the maps were drawn from last.
    pub fn last(&self) -> Option<[Stand; 2]> {
        self.maps[0].held.zip(self.maps[1].held).map(|(near, far)| [near, far])
    }
    /// Another way of drawing has written into the maps.
    pub fn forget(&mut self) {
        for map in &mut self.maps {
            map.drawn = None;
            map.held = None;
        }
        self.lamps = Default::default();
    }
    /// Who moves this frame.
    pub fn look(&mut self, models: &[Batch], wind: f32) {
        self.since.resize(models.len(), Since::default());
        for list in &mut self.moving { list.clear(); }
        for (model, since) in models.iter().zip(&mut self.since) {
            let moves = since.moves(model.placed) || !model.keeps_its_shape();
            let sways = model.sways || model.stand_ins.iter().any(|s| s.batch.sways);
            self.moving[0].push(moves || sways);
            self.moving[1].push(moves || (sways && wind > FAR_SWAY));
        }
    }
    pub fn bytes(&self) -> usize {
        self.near.as_ref().map_or(0, |_| 4 * SUN_SIDE as usize * SUN_SIDE as usize)
    }
}
impl Batch {
    /// Nothing but its placements can change its shadow.
    fn keeps_its_shape(&self) -> bool {
        let written = w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST;
        !self.spinning && self.demand.is_none() && self.pose.is_none() && self.pose_sphere.is_none() && self.cells.is_none()
            && !self.mesh.usage().intersects(written)
            // A shader graph may open its holes by the clock. Leaves have one that does not.
            && !self.painted.as_ref().is_some_and(|p| !self.sways && p.sections.iter().any(|(_, s)| s.cutout && s.rare()))
            && self.stand_ins.iter().all(|s| s.batch.keeps_its_shape())
    }
}
/// The number of a new placing. No two batches share one, so a new batch in an old
/// one's place counts as moved.
pub(super) fn placing() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// What the passes of one frame share.
pub(super) struct Frame<'a> {
    pub r: &'a Renderer,
    pub target: Option<&'a w::Texture>,
    pub full: &'a Full,
    pub models: &'a [Batch],
    /// The camera's view, when only its receivers matter.
    pub camera: Option<Mat4>,
    pub trim: Option<Mat4>,
    pub detail: Option<PixelScale>,
    pub cull_pixels: f32,
}

impl Landscape {
    /// The sun's maps: `views` holds the matrix and half width of the near one and of the
    /// far one if there is any.
    pub(super) fn keep_sun(
        &self, f: &Frame, kept: &mut Kept, stands: [Stand; 2], views: &[(Mat4, f32)],
        streams: &mut Streams, mut sample: Option<&mut probe::Sample>,
    ) {
        let holes = f.models.iter().any(|b| b.casts_sun_shadow && b.any_cutout());
        for (i, &(view, half)) in views.iter().enumerate() {
            let Stand { eye, focal, .. } = stands[i];
            let detail = f.detail.map(|d| PixelScale { eye, focal_scale: focal, ..d });
            let cull = if f.cull_pixels > 0. {
                SizeCull::texels(eye, f.cull_pixels * ((2. * half) / SUN_SIDE as f32))
            } else { SizeCull::None };
            if i == 1 {
                // Both layers of the cascades are drawn with the same matrix.
                for layer in 0..FAR_CASCADES {
                    f.r.queue().write_buffer(&f.full.cascade_faces, (layer * FACE_STEP) as u64,
                        bytemuck::cast_slice(&view.to_cols_array()));
                }
            }
            let Kept { moving, maps, near, .. } = &mut *kept;
            let (moving, map) = (&moving[i][..], &mut maps[i]);
            let still = VisibleBatches::collect(f.r, f.models, view, BatchView::SunPart(moving, false), cull, detail, &mut map.still);
            let stream = if i == 0 { &mut streams.shadow } else { &mut streams.cascades[0] };
            let passing = VisibleBatches::collect(f.r, f.models, view, BatchView::SunPart(moving, true), cull, detail, stream);
            if let Some(s) = sample.as_deref_mut() {
                if i == 0 {
                    (s.sun_instances, s.skipped_sun_instances, s.sun_stand_in_instances) = (0, 0, 0);
                }
                s.shadow_triangles += passing.triangles;
                for seen in [&still, &passing] {
                    s.sun_instances += seen.placements.len();
                    s.skipped_sun_instances += seen.skipped;
                    s.sun_stand_in_instances += seen.stand_in_instances;
                }
            }
            let live_view = if i == 0 { &f.full.shadow } else { &f.full.cascade_views[0] };
            let kind = if i == 0 { crate::timing::GpuPass::Shadow } else { crate::timing::GpuPass::Cascade };
            let ground = |pass: &mut w::RenderPass, layer: usize, sample: Option<&mut probe::Sample>| {
                if !self.terrain_shadows { return; }
                let (pipeline, group) = if i == 0 { (&f.full.terrain_sun, &f.full.terrain_sun_group) }
                    else { (&f.full.terrain_far, &f.full.cascade_groups[layer]) };
                self.cast_ground(pass, pipeline, group, view, i, sample);
            };
            let cast = |pass: &mut w::RenderPass, layer: usize, seen: &VisibleBatches| {
                let (solid, solid_group, cut, cut_group) = if i == 0 {
                    (&f.full.sun, &f.full.sun_group, &f.full.painted_sun, &f.full.painted_sun_group)
                } else {
                    let group = &f.full.cascade_groups[layer];
                    (&f.full.lamp_shadow, group, &f.full.painted_lamp, group)
                };
                pass.set_pipeline(solid);
                pass.set_bind_group(0, solid_group, &[]);
                seen.draw(pass, f.models, Draw::Solid);
                if holes {
                    seen.draw_shadow(pass, f.models, cut, cut_group);
                }
            };
            let trim = |pass: &mut w::RenderPass, seen: &VisibleBatches, stream: &mut Stream| {
                // Worth its own draw only where material alpha is sampled.
                if let Some(camera) = f.trim
                    && seen.runs.iter().any(|run| !run.range.is_empty() && mesh_for(f.models, run).has_cutout()) {
                    receivers::restrict(pass, camera, view, f.r, &f.full.receiver_mask, stream);
                }
            };
            let moves = passing.runs.iter().any(|run| !run.range.is_empty());
            if still.placements.is_empty() {
                // Nothing to keep yet, as in a picture that is drawn once.
                map.drawn = None;
                f.r.depth_pass(f.target, kind, live_view, true, |_| {}, |pass| {
                    trim(pass, &passing, &mut streams.receiver_masks[i]);
                    ground(pass, 0, sample.as_deref_mut());
                    cast(pass, 0, &passing);
                });
                continue;
            }
            let (kept_texture, kept_view, kept_layer) = if i == 0 {
                let (texture, view) = near.get_or_insert_with(|| sun_map(f.r));
                (&*texture, &*view, 0)
            } else {
                (&f.full.far_texture, &f.full.cascade_views[1], 1)
            };
            let grounds = if self.terrain_shadows {
                self.ground_buffers().map(|(v, i, _, n)| (v.clone(), i.clone(), n)).collect()
            } else { vec![] };
            let now = Drawn::of(f.models, view, [eye.x, eye.y, eye.z, focal, f.cull_pixels], grounds, &still);
            let fresh = map.drawn.as_ref() != Some(&now);
            if fresh {
                if let Some(s) = sample.as_deref_mut() { s.shadow_triangles += still.triangles; }
                // Trees far away stand still while the air is quiet: their sway is under a texel.
                let calm = i == 1 && self.breeze.wind.length() <= FAR_SWAY;
                let wind = |on: [f32; 4]| f.r.queue().write_buffer(&self.camera, BREEZE_AT as u64 * 4, bytemuck::cast_slice(&on));
                if calm { wind([0.; 4]); }
                f.r.depth_pass(f.target, kind, kept_view, true, |_| {}, |pass| {
                    ground(pass, kept_layer, sample.as_deref_mut());
                    cast(pass, kept_layer, &still);
                });
                if calm {
                    let mut row = [0.; 12];
                    self.breeze.pack(&mut row);
                    wind(row[..4].try_into().unwrap());
                }
                map.drawn = Some(now);
            }
            if !fresh && !moves && !map.passing { continue; }
            let copy = |encoder: &mut w::CommandEncoder| {
                let at = |texture, layer| w::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: w::Origin3d { x: 0, y: 0, z: layer },
                    aspect: w::TextureAspect::All,
                };
                let live = if i == 0 { &f.full.shadow_texture } else { &f.full.far_texture };
                encoder.copy_texture_to_texture(at(kept_texture, kept_layer as u32), at(live, 0),
                    w::Extent3d { width: SUN_SIDE, height: SUN_SIDE, depth_or_array_layers: 1 });
            };
            if moves {
                f.r.depth_pass(f.target, kind, live_view, false, copy, |pass| {
                    trim(pass, &passing, &mut streams.receiver_masks[i]);
                    cast(pass, 0, &passing);
                });
            } else {
                let mut encoder = f.r.device().create_command_encoder(&Default::default());
                copy(&mut encoder);
                f.r.submit(encoder.finish());
            }
            map.passing = moves;
        }
    }

    /// The six sides of every lamp that casts. A side is drawn again only when somebody moves
    /// in it, or did in the last frame, or anything else about it changed.
    pub(super) fn keep_lamps(
        &self, f: &Frame, kept: &mut Kept, lights: &[f32; crate::lights::FLOATS],
        streams: &mut Streams, mut sample: Option<&mut probe::Sample>,
    ) {
        let camera = f.camera.map(|vp| crate::scene::frustum(vp)
            .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE)));
        for (n, lamp) in crate::lights::casting(lights).into_iter().enumerate() {
            let Some((at, range)) = lamp else {
                // A vacant slot must not hold the old casters and cutout maps.
                kept.lamps[n] = Default::default();
                continue;
            };
            if camera.as_ref().is_some_and(|planes| !intersects_radius(planes, at, range)) { continue; }
            let near = VisibleBatches::near(f.r, f.models, at, range, &mut streams.lamps[n]);
            let due = &mut streams.due;
            for (side, view) in crate::lights::cube_faces(at, range).into_iter().enumerate() {
                let seen = near.within(f.models, view, &mut streams.faces[n][side]);
                let moves = seen.runs.iter().any(|run| kept.moving[0].get(run.batch).copied().unwrap_or(true));
                let now = (!moves).then(|| Drawn::of(f.models, view, [0.; 5], vec![], &seen));
                let face = &mut kept.lamps[n][side];
                if moves || face.passing || face.drawn != now {
                    f.r.queue().write_buffer(&f.full.lamp_faces, ((n * 6 + side) * FACE_STEP) as u64,
                        bytemuck::cast_slice(&view.to_cols_array()));
                    if let Some(s) = sample.as_deref_mut() { s.shadow_triangles += seen.triangles; }
                    due.push((side, seen));
                } else { streams.faces[n][side].keep(seen); }
                *face = Face { drawn: now, passing: moves };
            }
            streams.lamps[n].retain_picture(near);
            if due.is_empty() { continue; }
            let holes = f.models.iter().any(Batch::has_cutout);
            let views = due.iter().map(|(side, _)| &f.full.lamp_views[n * 6 + side]);
            f.r.depth_passes(f.target, crate::timing::GpuPass::Local, views, |k, pass| {
                let (side, seen) = &due[k];
                let group = &f.full.lamp_groups[n * 6 + side];
                pass.set_pipeline(&f.full.lamp_shadow);
                pass.set_bind_group(0, group, &[]);
                seen.draw(pass, f.models, Draw::Solid);
                if holes {
                    seen.draw_shadow(pass, f.models, &f.full.painted_lamp, group);
                }
            });
            for (side, seen) in due.drain(..) { streams.faces[n][side].keep(seen); }
        }
    }
}

fn sun_map(r: &Renderer) -> (w::Texture, w::TextureView) {
    let texture = r.device().create_texture(&w::TextureDescriptor {
        label: Some("kept sun"),
        size: w::Extent3d { width: SUN_SIDE, height: SUN_SIDE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: DEPTH,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

#[derive(Default)]
pub(super) struct FaceCache {
    runs: Vec<VisibleRun>,
    unseen: Vec<usize>,
    joins: still::Joins,
}
impl FaceCache {
    pub(super) fn keep(&mut self, drawn: VisibleBatches) {
        self.runs = drawn.runs;
        self.joins = drawn.joins;
    }
}

impl VisibleBatches {
    /// The part of these that `view` can see, out of the same buffer.
    pub(super) fn within(&self, models: &[Batch], view: Mat4, cache: &mut FaceCache) -> Self {
        let planes = crate::scene::frustum(view).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let mut runs = std::mem::take(&mut cache.runs);
        runs.clear();
        let mut triangles = 0;
        let mut lamp_tiles = vec![];
        let unseen = &mut cache.unseen;
        unseen.clear();
        for run in &self.runs {
            let model = &models[run.batch];
            let radius = if model.demand.is_some() { model.actor_radius() } else { model.draw_radius() };
            let first = runs.len();
            for k in run.range.clone() {
                let tr: &[f32; 12] = self.placements[k as usize][..12].try_into().unwrap();
                if radius.is_some_and(|radius| !intersects_radius(&planes, Vec3::from_slice(tr), reach(tr, radius))) {
                    continue;
                }
                let batch = mesh_for(models, run);
                if batch.tiled_run(&run.range) {
                    let spans = batch.visible_tiles(placement(tr), &planes, |_, _| {});
                    if spans.is_empty() { continue; }
                    triangles += spans.iter().map(|s| s.len() as u64 / 3).sum::<u64>();
                    lamp_tiles.push((k, spans));
                } else {
                    triangles += u64::from(batch.triangles());
                }
                match runs[first..].last_mut() {
                    Some(last) if last.range.end == k => last.range.end += 1,
                    _ => runs.push(VisibleRun { batch: run.batch, stand_in: run.stand_in, range: k..k + 1 }),
                }
            }
            if runs.len() == first && run.range.len() == 1 { unseen.push(run.batch); }
        }
        Self {
            buffer: self.buffer.clone(),
            joins: std::mem::take(&mut cache.joins).refresh(models, &runs, &self.placements, unseen),
            runs,
            indirect: None,
            lamp_tiles,
            level_ranges: self.level_ranges.clone(),
            triangles,
            skipped: 0,
            walled: 0,
            group_rejected: 0,
            stand_in_instances: 0,
            // Only see-through surfaces ask for them, and those cast nothing here.
            placements: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32) -> Stand {
        Stand { player: Vec3::X * x, light: Vec3::Y, eye: Vec3::new(x, 3., 4.), focal: 100. }
    }

    #[test]
    fn the_maps_step_after_a_few_paces_and_never_both_at_once() {
        let mut kept = Kept::default();
        let first = kept.stand(at(0.));
        assert_eq!(first.map(|s| s.player.x), [0., 0.]);
        assert_eq!(kept.stand(at(0.9)).map(|s| s.player.x), [0., 0.]);
        assert_eq!(kept.stand(at(1.1)).map(|s| s.player.x), [1.1, 0.]);
        // Both are due: the far one waits for a frame in which the near one stays.
        assert_eq!(kept.stand(at(4.2)).map(|s| s.player.x), [4.2, 0.]);
        assert_eq!(kept.stand(at(4.3)).map(|s| s.player.x), [4.2, 4.3]);
        // A leap takes both.
        assert_eq!(kept.stand(at(90.)).map(|s| s.player.x), [90., 90.]);
        // So does the sun when it has gone on.
        let mut later = at(90.);
        later.light = Vec3::new(0.01, 1., 0.).normalize();
        assert_eq!(kept.stand(later).map(|s| s.light.x > 0.), [true, true]);
        kept.forget();
        assert!(kept.last().is_none());
    }

    #[test]
    fn who_walks_moves_and_a_new_place_now_and_then_is_no_walk() {
        let mut one = Since::default();
        assert!((0..STILL_FRAMES).all(|_| one.moves(1)), "a new model is drawn every frame at first");
        assert!((0..100).all(|_| !one.moves(1)));
        assert!(!one.moves(2), "placed anew once");
        assert!((0..100).all(|_| !one.moves(2)));
        assert!(!one.moves(3));
        assert!((4..40).all(|n| one.moves(n)), "it walks");
        assert!((0..STILL_FRAMES - 1).all(|_| one.moves(39)) && !one.moves(39), "and stands");
    }

    #[test]
    #[ignore = "headless GPU and stock ground textures"]
    fn kept_shadows_draw_the_picture_that_new_ones_do() -> anyhow::Result<()> {
        use crate::desktop::architecture::{Ground, Mesh};
        let mut r = Renderer::headless()?;
        r.resize_frame(640, 400);
        let maps = crate::desktop::maps()?;
        let layers = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
        let rig = Rig::perspective(Vec3::new(3., 6., 12.), Vec3::ZERO, 0.8)?;
        let block = |size: Vec3| {
            let mut mesh = Mesh::default();
            mesh.block(Vec3::ZERO, size, [0.8, 0.5, 0.3]);
            mesh.batch(&r)
        };
        // Houses that stay, one that is taken away, and one who walks between them.
        let mut models = [block(Vec3::new(2., 4., 2.)), block(Vec3::new(0.5, 1.8, 0.5)), block(Vec3::new(1., 3., 1.))];
        models[0].place(&r, &[[-4., 0., -3., 1., 0.3], [4., 0., -5., 1., 0.], [30., 0., -40., 2., 0.]]);
        models[2].place(&r, &[[1., 0., 3., 1., 0.]]);
        let stage = |on: bool| -> anyhow::Result<Landscape> {
            let mut stage = Landscape::try_configured(&r, &[], &[], &layers, true, true).map_err(anyhow::Error::msg)?;
            stage.replace(&r, &Ground::Grass.floor(60., 0., [1.; 3]), &[0, 1, 2, 0, 2, 3]);
            stage.terrain_shadows = true;
            stage.shadow_reach = 100.;
            stage.lights = vec![crate::lights::Light::point(Vec3::new(0., 3., 2.), 9., Vec3::splat(4.)).shadowed()];
            stage.keep_shadows = on;
            Ok(stage)
        };
        let (kept, new) = (stage(true)?, stage(false)?);
        let mut worst = 0;
        for frame in 0..90 {
            let x = frame as f32 * 0.06 - 2.;
            models[1].place(&r, &[[x, 0., 0.5, 1., 0.]]);
            if frame == 60 { models[2].place(&r, &[]); }
            let picture = |stage: &Landscape| -> anyhow::Result<image::RgbaImage> {
                stage.draw(&r, None, Vec3::ZERO, rig.camera(&models), |_| {});
                Ok(r.readback()?)
            };
            let (a, b) = (picture(&kept)?, picture(&new)?);
            worst = worst.max(a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
        }
        assert_eq!(worst, 0, "a kept shadow differs from a new one");
        assert!(kept.full.as_ref().unwrap().kept.borrow().near.is_some(), "nothing was kept");
        Ok(())
    }
}
