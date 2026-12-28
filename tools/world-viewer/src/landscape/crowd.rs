//! Shared skeletal poses. The number of skinning dispatches is bounded
//! by the configured phase count per state, independent of population size.
use super::{Animator, Batch, BatchSlots, BindPose, Renderer, crown::Crown};
use crate::scene::Bounds;
use glam::{Mat4, Vec3};
use gw_assets::skin::{Clip, Skin, Socket};
use std::collections::BTreeMap;

pub struct Rig<K> {
    skin: Skin,
    clips: BTreeMap<K, Clip>,
    sockets: Vec<Socket>,
    /// The skin's images, decoded by `textured`.
    images: Option<Vec<image::RgbaImage>>,
    shared_images: Option<crate::paint::Images>,
    /// Surfaces another version of the same figure has already.
    ready: Option<Vec<crate::paint::Surface>>,
    smooth: bool,
}
impl<K: Ord> Rig<K> {
    pub fn load<'a>(
        bytes: &[u8],
        states: impl IntoIterator<Item = (K, &'a str)>,
    ) -> Result<Self, String> {
        let mut skin = Skin::default();
        skin.append(bytes, |_, c| c)?;
        let mut clips = BTreeMap::new();
        for (key, name) in states {
            let clip = Clip::load(bytes, name, &skin)?;
            if clips.insert(key, clip).is_some() {
                return Err("duplicate crowd state".into());
            }
        }
        if clips.is_empty() {
            return Err("missing crowd states".into());
        }
        Ok(Self {
            sockets: gw_assets::skin::sockets(bytes, &skin)?,
            skin,
            clips,
            images: None,
            shared_images: None,
            ready: None,
            smooth: false,
        })
    }
    /// Upload the images now, so that lighter versions of the figure can wear them too.
    pub(crate) fn surfaces(&mut self, r: &Renderer) -> Option<Vec<crate::paint::Surface>> {
        let skin = &self.skin;
        let made = crate::paint::surfaces(r, &skin.materials, &skin.textures, self.images.as_ref()?).ok()?;
        self.images = None;
        self.ready = Some(made.clone());
        Some(made)
    }
    /// The same rig with a lighter mesh from `lighter_skins` and the surfaces of the first.
    pub(crate) fn lighter(mut self, skin: Skin, surfaces: Option<Vec<crate::paint::Surface>>) -> Self {
        self.skin = skin;
        self.images = None;
        self.ready = surfaces;
        self
    }
    /// Add an animation-only GLB. Clip loading verifies that its joint
    /// names match the skin already loaded from the mesh.
    pub fn add_clip(&mut self, key: K, bytes: &[u8], name: &str) -> Result<(), String> {
        if self.clips.contains_key(&key) {
            return Err("duplicate crowd state".into());
        }
        self.clips.insert(key, Clip::load(bytes, name, &self.skin)?);
        Ok(())
    }
    /// The rig's skin, for its shape keys: `rig.skin().morph("nose_long")`.
    pub fn skin(&self) -> &Skin {
        &self.skin
    }
    /// The clip of a state, for one who poses the figure without drawing it.
    pub fn clip(&self, key: &K) -> Option<&Clip> {
        self.clips.get(key)
    }
    /// The model's named empty nodes.
    pub fn sockets(&self) -> &[Socket] {
        &self.sockets
    }
    /// Report where the bodies hold this joint too, as a socket of its name (`Crowd::take_points`).
    /// False when the model has no such joint.
    pub fn follow(&mut self, joint: &str) -> bool {
        if self.sockets.iter().any(|s| s.name == joint) {
            return true;
        }
        let found = gw_assets::skin::joint_socket(&self.skin, joint);
        let known = found.is_some();
        self.sockets.extend(found);
        known
    }
    /// Give the whole crowd the build these shape-key weights describe, as
    /// `Skin::reshape` reads them. Every member shares it.
    pub fn shaped(mut self, weights: &[f32]) -> Self {
        self.skin.reshape(weights);
        self
    }
    /// Shade the crowd by the model's own normals where it was authored rounded,
    /// as `Animator::smooth` does. A faceted model stays as it is.
    pub fn smooth(mut self) -> Self {
        self.smooth = self.skin.rounded();
        self
    }
    /// Draw the crowd with the model's own materials. Decodes the embedded images,
    /// so call it on the import worker. A model without textures stays as it is.
    pub fn textured(mut self) -> Result<Self, String> {
        if super::skin_is_textured(&self.skin) {
            self.images =
                Some(crate::paint::decode_all(&self.skin.textures).map_err(|e| format!("{e:#}"))?);
        }
        Ok(self)
    }
    /// The crowd will be drawn with the model's own materials.
    pub fn is_painted(&self) -> bool {
        self.images.is_some() || self.shared_images.is_some() || self.ready.is_some()
    }
    /// Stage material images off-thread and share identical GPU maps between meshes.
    pub fn prepare_shared_textures(mut self, settings: &crate::paint::SkinImages) -> Result<Self, String> {
        if super::skin_is_textured(&self.skin) {
            self.shared_images = Some(crate::paint::Images::prepare_skin(
                std::mem::take(&mut self.skin.textures), settings, &self.skin.materials,
            ).map_err(|e| format!("{e:#}"))?);
        }
        Ok(self)
    }

    pub fn upload(self, r: &Renderer, models: &mut Vec<Batch>, source: &str) -> Crowd<K> {
        self.upload_phased(r, models, source, |_| 1)
    }
    /// Reserve bounded pose variants for each state. Each variant uses an
    /// independent skinned mesh but shares the CPU clip and rig import.
    pub fn upload_phased(
        self,
        r: &Renderer,
        models: &mut Vec<Batch>,
        source: &str,
        variants: impl Fn(&K) -> usize,
    ) -> Crowd<K> {
        self.upload_pooled(r, models, source, variants, &mut BatchSlots::default())
    }
    pub fn upload_pooled(
        self,
        r: &Renderer,
        models: &mut Vec<Batch>,
        source: &str,
        variants: impl Fn(&K) -> usize,
        slots: &mut BatchSlots,
    ) -> Crowd<K> {
        self.upload_pooled_with_progress(r, models, source, variants, slots, None)
    }
    pub fn upload_with_progress(self, r: &Renderer, models: &mut Vec<Batch>, source: &str,
        progress: Option<&crate::waiting::Progress>) -> Crowd<K> {
        self.upload_pooled_with_progress(r, models, source, |_| 1, &mut BatchSlots::default(), progress)
    }
    pub fn upload_pooled_with_progress(
        self, r: &Renderer, models: &mut Vec<Batch>, source: &str,
        variants: impl Fn(&K) -> usize, slots: &mut BatchSlots,
        progress: Option<&crate::waiting::Progress>,
    ) -> Crowd<K> {
        self.upload_crowd(r, models, source, variants, slots, progress, false)
    }

    /// Also allow individual poses that share the uploaded geometry and surfaces.
    pub fn upload_with_individual_poses(
        self, r: &Renderer, models: &mut Vec<Batch>, source: &str,
        variants: impl Fn(&K) -> usize, slots: &mut BatchSlots,
        progress: Option<&crate::waiting::Progress>,
    ) -> Crowd<K> {
        self.upload_crowd(r, models, source, variants, slots, progress, true)
    }

    fn upload_crowd(
        self, r: &Renderer, models: &mut Vec<Batch>, source: &str,
        variants: impl Fn(&K) -> usize, slots: &mut BatchSlots,
        progress: Option<&crate::waiting::Progress>, individual: bool,
    ) -> Crowd<K> {
        if let Some(p) = progress {
            p.step("Preparing characters");
            p.total(self.clips.len());
        }
        let bind = BindPose::upload(r, &self.skin);
        // Every pose variant shares one set of coordinates and surfaces.
        let skin = &self.skin;
        let textured = self.shared_images.is_some() || self.images.is_some() || self.ready.is_some();
        let surfaces = if self.ready.is_some() {
            self.ready
        } else if let Some(images) = self.shared_images {
            images.upload(r, &skin.materials).ok()
        } else {
            self.images.as_ref().and_then(|images| {
                crate::paint::surfaces(r, &skin.materials, &skin.textures, images).ok()
            })
        };
        let painted = surfaces.and_then(|surfaces| {
            let sections = super::sections(&skin.sections, &surfaces).ok()?;
            crate::paint::Painted::new(
                r,
                skin.vertices.len() as u32,
                skin.indices.len() as u32,
                &skin.uvs,
                &skin.uv1,
                &sections,
            ).ok()
        });
        debug_assert_eq!(painted.is_some(), textured);
        let (vertices, indices) = (
            self.skin.vertices.len() as u32,
            self.skin.indices.len() as u32,
        );
        let painted = painted.or_else(|| {
            self.smooth
                .then(|| crate::paint::Painted::plain(r, vertices, indices))
        });
        let mut groups = BTreeMap::new();
        let bounds = PoseBounds::new(&self.skin);
        let mut travel = 0f32;
        for (key, clip) in self.clips {
            travel = travel.max(clip.swept_radius(bounds.0.iter().map(|(i, b)| (*i, b.min, b.max))));
            let count = variants(&key).clamp(usize::from(!individual), 8);
            let phases = (0..count)
                .map(|i| {
                    let (animator, mut batch) =
                        Animator::variant(r, &self.skin, &bind, self.smooth);
                    if let Some(painted) = &painted {
                        batch = batch.painted_as(painted);
                    }
                    // A crowd is of living figures. Whoever places a plan's models sets its own.
                    batch.own_light = 1.;
                    let index = slots.insert(models, batch.named(source));
                    Group {
                        index,
                        animator,
                        sample_at: None,
                        samples: Default::default(),
                        every: 1,
                        blend: None,
                        offset: clip.duration() * i as f32 / count as f32,
                        masks: vec![],
                        placements: vec![],
                        carriers: vec![],
                        measured: vec![],
                    }
                })
                .collect();
            groups.insert(key, (clip, phases));
            if let Some(p) = progress { p.advance(1); }
        }
        let fit = self.skin.fitting();
        let crown = individual.then(|| Crown::of(&self.skin));
        let individual = individual.then(|| IndividualPoses {
            bind,
            skeleton: self.skin.into_skeleton(),
            painted,
            smooth: self.smooth,
            source: source.into(),
            poses: Vec::new(),
            used: 0,
        });
        Crowd { groups, fit, travel, every: 1, individual, sockets: self.sockets, carrier: None, points: vec![], crown, measured: None, outlines: vec![] }
    }
}
/// Bound a level creature once per pose without skinning it again on the CPU.
/// Each vertex is a weighted average of points in the transformed joint boxes.
pub(crate) struct PoseBounds(Vec<(usize, Bounds)>);
impl PoseBounds {
    pub(crate) fn new(skin: &Skin) -> Self {
        let mut bounds = vec![Bounds::empty(); skin.joint_names().len()];
        for v in &skin.vertices {
            for (&joint, &weight) in v[2].iter().zip(&v[3]) {
                if weight > 0. {
                    bounds[joint as usize].include(Vec3::from_slice(&v[0]));
                }
            }
        }
        Self(bounds.into_iter().enumerate().filter(|(_, b)| b.min.is_finite()).collect())
    }
    pub(crate) fn sphere(&self, pose: &[Mat4]) -> (Vec3, f32) {
        let mut total = Bounds::empty();
        for &(i, b) in &self.0 {
            let m = pose[i];
            let center = m.transform_point3((b.min + b.max) * 0.5);
            let half = (b.max - b.min) * 0.5;
            let extent = (m.x_axis.abs() * half.x + m.y_axis.abs() * half.y
                + m.z_axis.abs() * half.z).truncate();
            total.include(center - extent);
            total.include(center + extent);
        }
        let center = (total.min + total.max) * 0.5;
        (center, center.distance(total.max))
    }
}
// Endpoints of a shared looping clip. Interpolation of the palette is
// equivalent to blending the two skinned vertex positions. The sockets,
// outline and compute pass all read the same interpolated result.
#[derive(Default)]
struct Samples {
    times: Option<(f32, f32)>,
    start: Vec<Mat4>,
    end: Vec<Mat4>,
    blended: Vec<Mat4>,
}
impl Samples {
    fn sample(&mut self, clip: &Clip, time: f32, interval: f32) -> &mut [Mat4] {
        if interval <= 0. {
            self.times = None;
            self.blended = clip.sample(time);
            return &mut self.blended;
        }
        let (a, b) = match self.times {
            Some((a, b)) if interval > 0. && time >= a && time < b => (a, b),
            Some((_, b)) if interval > 0. && time >= b && time < b + interval => {
                std::mem::swap(&mut self.start, &mut self.end);
                self.end = clip.sample(b + interval);
                (b, b + interval)
            }
            _ => {
                self.start = clip.sample(time);
                if interval > 0. { self.end = clip.sample(time + interval); }
                (time, time + interval)
            }
        };
        self.times = Some((a, b));
        self.blended.clone_from(&self.start);
        if b > a {
            let t = (time - a) / (b - a);
            for (p, q) in self.blended.iter_mut().zip(&self.end) { *p = *p + (*q - *p) * t; }
        }
        &mut self.blended
    }
}

struct Group {
    samples: Samples,
    every: usize,
    index: usize,
    animator: Animator,
    offset: f32,
    sample_at: Option<f32>,
    blend: Option<Vec<glam::Mat4>>,
    placements: Vec<[f32; 5]>,
    masks: Vec<f32>,
    /// Placements whose sockets the caller asked for, with the carrier's number.
    carriers: Vec<(usize, u64)>,
    /// Placements whose outline the caller asked for, with its number.
    measured: Vec<(usize, u64)>,
}
impl Group {
    fn place(&mut self, transform: [f32; 5], mask: f32, (carrier, measured): (Option<u64>, Option<u64>)) {
        self.carriers.extend(carrier.map(|who| (self.placements.len(), who)));
        self.measured.extend(measured.map(|who| (self.placements.len(), who)));
        if mask != 0. || !self.masks.is_empty() {
            self.masks.resize(self.placements.len(), 0.);
            self.masks.push(mask);
        }
        self.placements.push(transform);
    }
}
struct IndividualPoses {
    bind: BindPose,
    skeleton: Skin,
    painted: Option<crate::paint::Painted>,
    smooth: bool,
    source: String,
    poses: Vec<(Animator, usize)>,
    used: usize,
}
pub struct Crowd<K> {
    travel: f32,
    every: usize,
    groups: BTreeMap<K, (Clip, Vec<Group>)>,
    /// Where the crowd's build moved the rig's joints.
    fit: gw_assets::skin::Fit,
    individual: Option<IndividualPoses>,
    sockets: Vec<Socket>,
    carrier: Option<u64>,
    points: Vec<Point>,
    /// The outermost points of the skin, for a crowd with individual poses.
    crown: Option<Crown>,
    measured: Option<u64>,
    outlines: Vec<(u64, glam::Affine3A, Vec<Vec3>)>,
}
/// Where one placed body holds one of its model's sockets this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// The number given to `Crowd::carrier` before the body was placed.
    pub carrier: u64,
    /// Which of `Crowd::sockets`.
    pub socket: usize,
    pub at: Vec3,
    /// Where the body itself stands.
    pub root: Vec3,
}
fn carry(points: &mut Vec<Point>, sockets: &[Socket], carrier: u64, palette: &[Mat4], place: &glam::Affine3A) {
    points.extend(sockets.iter().enumerate().map(|(socket, s)| Point {
        carrier, socket, at: s.posed(palette, place), root: place.translation.into(),
    }));
}
impl<K: Ord> Crowd<K> {
    /// Radius of all its authored clips about the model origin.
    pub fn travel_radius(&self) -> f32 { self.travel }

    /// All figures sharing a phase take the fastest requested rate.
    pub fn cadence(&mut self, every: usize) { self.every = every.max(1); }

    /// The model's named empty nodes.
    pub fn sockets(&self) -> &[Socket] {
        &self.sockets
    }
    /// The bodies placed from here on report where they hold their sockets, under this
    /// number, or with None report nothing. The poses drawn are read, so nothing is
    /// sampled twice.
    pub fn carrier(&mut self, who: Option<u64>) {
        self.carrier = who.filter(|_| !self.sockets.is_empty());
    }
    /// The sockets of this frame's carriers. Take them after `submit`.
    pub fn take_points(&mut self) -> Vec<Point> {
        std::mem::take(&mut self.points)
    }
    /// The bodies placed from here on report, under this number, where they stand and where the
    /// outermost points of their pose are, or with None report nothing.
    pub fn measure(&mut self, who: Option<u64>) {
        self.measured = who.filter(|_| self.crown.is_some());
    }
    /// The outlines of this frame's bodies, each with its number and its place. Take them
    /// after `submit`.
    pub fn drain_outlines(&mut self) -> impl Iterator<Item = (u64, glam::Affine3A, Vec<Vec3>)> + '_ {
        self.outlines.drain(..)
    }
    pub fn take_outlines(&mut self) -> Vec<(u64, glam::Affine3A, Vec<Vec3>)> {
        std::mem::take(&mut self.outlines)
    }
    /// GPU geometry, UV, and pose buffer payloads. The bind mesh, indices and
    /// UVs belong to the whole rig. Output vertices and joint palettes are per pose.
    pub fn geometry_bytes(&self, models: &[Batch]) -> u64 {
        let mut poses = self.groups.values().flat_map(|(_, phases)| {
            phases.iter().map(|phase| (&phase.animator, phase.index))
        }).chain(self.individual.iter().flat_map(|individual| {
            individual.poses.iter().map(|(animator, index)| (animator, *index))
        }));
        let Some((first, index)) = poses.next() else { return 0 };
        let batch = &models[index];
        let shared = first.bind.size()
            + batch.indices.as_ref().map_or(0, super::Stretch::size)
            + batch.painted.as_ref().map_or(0, |painted| painted.uv.size());
        shared + std::iter::once((first, index)).chain(poses).map(|(animator, index)| {
            let batch = &models[index];
            animator.palette.size() + batch.mesh.size()
                + batch.normals.as_ref().map_or(0, super::Stretch::size)
        }).sum::<u64>()
    }

    /// The share of the people's extra light for the whole crowd: 1 as uploaded.
    pub fn set_own_light(&self, models: &mut [Batch], share: f32) {
        for index in self.groups.values().flat_map(|(_, phases)| phases.iter().map(|g| g.index)) {
            models[index].own_light = share;
        }
    }
    /// Drop all pose resources while preserving unrelated model indices.
    pub fn release(self, r: &Renderer, models: &mut [Batch], slots: &mut BatchSlots) {
        for (_, phases) in self.groups.into_values() {
            for g in phases {
                slots.release(r, models, g.index);
            }
        }
        if let Some(individual) = self.individual {
            for (_, index) in individual.poses {
                slots.release(r, models, index);
            }
        }
    }
    /// Queue a transform for this frame. Batches are owned by the caller
    /// and must retain their original indices until the crowd is dropped.
    pub fn place(&mut self, key: &K, transform: [f32; 5]) -> bool {
        self.place_variant(key, 0, transform)
    }
    pub fn place_variant(&mut self, key: &K, variant: usize, transform: [f32; 5]) -> bool {
        self.place_masked(key, variant, transform, 0.)
    }

    /// Place an instance with a screen-door coverage mask shared by colour and depth.
    pub fn place_masked(&mut self, key: &K, variant: usize, transform: [f32; 5], mask: f32) -> bool {
        let Some((_, groups)) = self.groups.get_mut(key).filter(|(_, groups)| !groups.is_empty()) else {
            return false;
        };
        if transform[3] <= 0. || !transform.iter().all(|v| v.is_finite()) {
            return false;
        }
        let i = variant % groups.len();
        let group = &mut groups[i];
        group.every = if group.placements.is_empty() { self.every } else { group.every.min(self.every) };
        group.place(transform, mask, (self.carrier, self.measured));
        true
    }
    /// Sample a one-shot clip on its action clock. Simultaneous strikes use
    /// separate groups until the per-rig budget is full, then share the closest pose.
    pub fn place_action(&mut self, key: &K, phase: f32, transform: [f32; 5]) -> bool {
        let Some((clip, groups)) = self.groups.get_mut(key).filter(|(_, groups)| !groups.is_empty()) else { return false };
        if !phase.is_finite() || transform[3] <= 0. || !transform.iter().all(|v| v.is_finite()) {
            return false;
        }
        let time = phase.clamp(0., 0.9999) * clip.duration();
        let index = groups.iter().position(|g| g.placements.is_empty()).unwrap_or_else(|| {
            let cost = |i: &usize| (groups[*i].sample_at.unwrap_or_default()-time).abs();
            (0..groups.len()).min_by(|a,b| cost(a).total_cmp(&cost(b))).unwrap()
        });
        let group = &mut groups[index];
        group.sample_at.get_or_insert(time);
        group.place(transform, 0., (self.carrier, self.measured));
        true
    }
    /// Draw one body with its own palette and output mesh, even if another body uses the same
    /// clip. The caller finishes the individual poses once per frame.
    pub fn place_individual(
        &mut self, r: &Renderer, models: &mut Vec<Batch>, slots: &mut BatchSlots,
        key: &K, phase: f32, transform: glam::Affine3A,
    ) -> bool {
        self.place_individual_masked(r, models, slots, key, phase, transform, 0.)
    }

    pub fn clip_duration(&self, key: &K) -> Option<f32> {
        self.groups.get(key).map(|(clip, _)| clip.duration())
    }

    pub fn place_individual_masked(
        &mut self, r: &Renderer, models: &mut Vec<Batch>, slots: &mut BatchSlots,
        key: &K, phase: f32, transform: glam::Affine3A, mask: f32,
    ) -> bool {
        let Some((clip, _)) = self.groups.get(key) else { return false };
        if !phase.is_finite() {
            return false;
        }
        let palette = clip.sample(phase.clamp(0., 0.9999) * clip.duration());
        self.place_palette(r, models, slots, transform, palette, mask)
    }

    /// The clips by their keys and the skeleton they move, for a pose the caller makes itself.
    /// None for a crowd without individual poses.
    pub fn skeleton(&self) -> Option<&Skin> {
        self.individual.as_ref().map(|i| &i.skeleton)
    }
    pub fn clip(&self, key: &K) -> Option<&Clip> {
        self.groups.get(key).map(|(clip, _)| clip)
    }
    /// Draw one body in a pose made for it alone.
    pub fn place_palette(
        &mut self, r: &Renderer, models: &mut Vec<Batch>, slots: &mut BatchSlots,
        transform: glam::Affine3A, mut palette: Vec<Mat4>, mask: f32,
    ) -> bool {
        let Some(individual) = self.individual.as_mut() else { return false };
        if !transform.is_finite() || transform.matrix3.determinant().abs() == 0.
            || palette.len() != individual.skeleton.joint_names().len() || !palette.iter().all(Mat4::is_finite) {
            return false;
        }
        if individual.used == individual.poses.len() {
            let (animator, mut batch) = Animator::variant(
                r, &individual.skeleton, &individual.bind, individual.smooth,
            );
            if let Some(painted) = &individual.painted {
                batch = batch.painted_as(painted);
            }
            batch.own_light = 1.;
            let index = slots.insert(models, batch.named(individual.source.clone()));
            individual.poses.push((animator, index));
        }
        let (animator, index) = &individual.poses[individual.used];
        individual.used += 1;
        self.fit.apply(&mut palette);
        if let Some(who) = self.carrier {
            carry(&mut self.points, &self.sockets, who, &palette, &transform);
        }
        if let Some((who, crown)) = self.measured.zip(self.crown.as_ref()) {
            self.outlines.push((who, transform, crown.posed(&palette, &transform)));
        }
        models[*index].place_affine(r, &[transform]);
        if mask != 0. {
            models[*index].masks.push(mask);
        }
        animator.update(r, &palette);
        true
    }

    /// Recycle poses whose bodies are no longer on screen.
    pub fn finish_individual(&mut self, r: &Renderer, models: &mut [Batch], slots: &mut BatchSlots) {
        if let Some(individual) = &mut self.individual {
            for (_, index) in individual.poses.drain(individual.used..) {
                slots.release(r, models, index);
            }
            individual.used = 0;
        }
    }
    /// Hide unused pose instances, keeping their output buffers for the next action.
    pub fn park_individual(&mut self, r: &Renderer, models: &mut [Batch]) {
        if let Some(individual) = &mut self.individual {
            for (_, index) in &individual.poses[individual.used..] {
                models[*index].place_affine(r, &[]);
            }
            individual.used = 0;
        }
    }

    /// Reserve one free pose for a transition on one rig. Compose local
    /// rotations first, so joint lengths stay constant through the blend.
    pub fn place_transition(
        &mut self,
        from: (&K, f32),
        to: (&K, f32),
        weight: f32,
        transform: [f32; 5],
    ) -> bool {
        if ![from.1, to.1, weight].iter().all(|n| n.is_finite())
            || transform[3] <= 0. || !transform.iter().all(|n| n.is_finite())
        { return false; }
        let Some((first, _)) = self.groups.get(from.0) else {return false};
        let Some((second, phases)) = self.groups.get(to.0) else {return false};
        let Some(slot) = phases.iter().position(|g|g.placements.is_empty()) else {return false};
        let pose = first.blend(
            first.duration() * from.1.clamp(0.,0.9999),
            second,
            second.duration() * to.1.clamp(0.,0.9999),
            weight,
        );
        let g = &mut self.groups.get_mut(to.0).unwrap().1[slot];
        g.place(transform, 0., (self.carrier, self.measured));
        g.blend = Some(pose);
        true
    }
    /// After submission, adjust this crowd's model bases without changing its shared pose.
    pub fn align_bases(
        &self,
        models: &mut [Batch],
        mut align: impl FnMut(glam::Affine3A) -> glam::Affine3A,
    ) {
        for (_, phases) in self.groups.values() {
            for phase in phases {
                models[phase.index].placed = super::kept_shadows::placing();
                for instance in &mut models[phase.index].instances {
                    let matrix = align(super::placement(instance));
                    if matrix.is_finite() && matrix.matrix3.determinant().abs() > 0. {
                        *instance = super::pack_affine(&matrix);
                    }
                }
            }
        }
    }
    /// Level slots cache successive frames of the same clip, with no phase
    /// offset. All placements due this frame share one sample and dispatch.
    pub(crate) fn submit_affine(
        &mut self, r: &Renderer, models: &mut [Batch], slot: usize, seconds: Option<f32>,
        at: &[(glam::Affine3A, f32)], bounds: &PoseBounds, interval: f32,
    ) -> Option<(Vec3, f32)> {
        let (clip, phases) = self.groups.values_mut().next().unwrap();
        let group = &mut phases[slot];
        let batch = &mut models[group.index];
        batch.instances.clear();
        batch.placed = super::kept_shadows::placing();
        batch.masks.clear();
        for (transform, mask) in at {
            batch.instances.push(super::pack_affine(transform));
            batch.masks.push(*mask);
        }
        if !at.is_empty() && let Some(time) = seconds {
            let palette = group.samples.sample(clip, time, interval);
            self.fit.apply(palette);
            group.animator.update(r, palette);
            batch.pose_sphere = Some(bounds.sphere(palette));
            return batch.pose_sphere;
        }
        None
    }
    /// Replace last frame's population, including clearing stale instances.
    /// Returns the number of distinct poses evaluated.
    pub fn submit(&mut self, r: &Renderer, models: &mut [Batch], seconds: f32) -> usize {
        self.submit_spaced(r, models, seconds, 0.)
    }
    /// Submit looping phases with the elapsed time of this picture.
    pub fn submit_spaced(&mut self, r: &Renderer, models: &mut [Batch], seconds: f32, dt: f32) -> usize {
        let mut poses = 0;
        for (clip, phases) in self.groups.values_mut() {
            for group in phases {
                models[group.index].place(r, &group.placements);
                models[group.index].masks.append(&mut group.masks);
                if !group.placements.is_empty() {
                    poses += 1;
                    let at = group.sample_at.take();
                    let interval = if group.every > 1 && at.is_none() { dt * group.every as f32 } else { 0. };
                    let mut blend = group.blend.take();
                    let palette = match &mut blend {
                        Some(p) => p.as_mut_slice(),
                        None => group.samples.sample(clip, at.unwrap_or(seconds + group.offset), interval),
                    };
                    self.fit.apply(palette);
                    group.animator.update(r, palette);
                    for (i, who) in group.carriers.drain(..) {
                        let [x, y, z, s, yaw] = group.placements[i];
                        let place = super::placement(&super::scale_and_turn([x, y, z, s, s, s, yaw]));
                        carry(&mut self.points, &self.sockets, who, palette, &place);
                    }
                    let shared = if group.measured.len() > 1 {
                        self.crown.as_ref().map(|c| c.posed(palette, &glam::Affine3A::IDENTITY))
                    } else { None };
                    for (i, who) in group.measured.drain(..) {
                        let [x, y, z, s, yaw] = group.placements[i];
                        let place = super::placement(&super::scale_and_turn([x, y, z, s, s, s, yaw]));
                        if let Some(crown) = &self.crown {
                            let points = match &shared {
                                Some(points) => points.iter().map(|&p| place.transform_point3(p)).collect(),
                                None => crown.posed(palette, &place),
                            };
                            self.outlines.push((who, place, points));
                        }
                    }
                    group.placements.clear();
                    group.every = 1;
                }
            }
        }
        poses
    }
}
