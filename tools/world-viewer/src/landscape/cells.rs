//! Camera visibility of the level batch and the placements sharing its cells.
pub use super::model_cache::Models;
use super::{Batch, Renderer, Sight, w};
use crate::scene::{Bounds, frustum};
use glam::{IVec3, Mat4, Vec3};
use super::FastMap as HashMap;
use std::{ops::Range, sync::{Mutex, mpsc}};
use w::util::DeviceExt;

const SIDE: f32 = 8.;
const NEAR: f32 = 12.;
const RING: usize = 3;

pub(super) fn key(p: Vec3) -> IVec3 {
    (p / SIDE).floor().as_ivec3()
}

pub(super) fn morton(cell: IVec3) -> u128 {
    // Bias signed coordinates, then interleave all 32 bits of each axis.
    let [x, y, z] = cell.to_array().map(|v| (v as u32) ^ (1 << 31));
    let mut code = 0;
    for i in 0..32 {
        let bits = ((x >> i) & 1) | (((y >> i) & 1) << 1) | (((z >> i) & 1) << 2);
        code |= (bits as u128) << (3 * i);
    }
    code
}

#[derive(Clone, Copy, Default, Debug)]
pub struct CullStats {
    pub cells: usize,
    pub cells_drawn: usize,
    pub cells_hidden: usize,
    pub level_triangles_drawn: usize,
    pub models_hidden: usize,
}

/// Resolve camera visibility once, before any clips are sampled. The
/// opaque pass consumes the same history (including camera jump resets).
pub(crate) struct CreatureView<'a> {
    planes: [glam::Vec4; 6],
    history: Option<(&'a Cells, std::sync::MutexGuard<'a, History>)>,
    size: super::SizeCull,
    pub small: usize,
}

impl super::Landscape {
    pub(crate) fn creature_view<'a>(
        &self, r: &Renderer, target: Option<&w::Texture>, sight: Sight, cells: Option<&'a Cells>,
    ) -> CreatureView<'a> {
        let scale = target.map_or(glam::Vec2::ONE, |t| {
            crate::renderer::design_scale(t.width(), t.height())
        });
        let proj = Mat4::from_scale(scale.extend(1.)) * self.walk_projection(sight.forward.y < -0.99);
        let vp = proj * Mat4::look_to_rh(sight.eye, sight.forward, Vec3::Y);
        let history = cells.filter(|_| self.culling && r.scene_format() != super::COLOR)
            .map(|cells| {
                let mut h = cells.history.lock().unwrap();
                // Guests and the stage's own models can ask before the same opaque pass.
                if !h.prepared {
                    h.prepare(r, cells, vp, sight, true);
                    h.prepared = true;
                }
                (cells, h)
            });
        let focal = 0.5 * proj.y_axis.y * r.extent().height as f32;
        CreatureView {
            planes: frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE)),
            history,
            size: super::SizeCull::from_scale(super::PixelScale::new(sight.eye, focal), self.cull_pixels()),
            small: 0,
        }
    }
}

impl CreatureView<'_> {
    pub(crate) fn visible(&mut self, at: glam::Affine3A, sphere: (Vec3, f32), last: bool) -> bool {
        let center = at.transform_point3(sphere.0);
        let radius = super::reach(&super::pack_affine(&at), sphere.1);
        if !super::intersects_radius(&self.planes, center, radius) {
            return false;
        }
        if last && !self.size.keep_radius(center, radius) {
            self.small += 1;
            return false;
        }
        !self.history.as_mut().is_some_and(|(cells, h)| h.camera(cells).hides(center, radius))
    }
}

type Section = Vec<(usize, Range<u32>)>;

#[derive(Default)]
pub(crate) struct Cells {
    ids: HashMap<IVec3, usize>,
    /// The same for large things. In one box with them, small ones behind a wall would be seen as
    /// long as anything of the large one is.
    large: HashMap<IVec3, usize>,
    triangles: Vec<Bounds>,
    bounds: Vec<Bounds>,
    sections: Vec<Section>,
    pub(super) history: Mutex<History>,
}

impl Cells {
    fn register(&mut self, key: IVec3) -> usize {
        *self.ids.entry(key).or_insert_with(|| {
            self.bounds.push(Bounds::empty());
            self.bounds.len() - 1
        })
    }
    /// The box of what stands here and reaches so far.
    fn of(&self, center: Vec3, radius: f32) -> Option<usize> {
        if radius > SIDE * 0.5 { &self.large } else { &self.ids }.get(&key(center)).copied()
    }

    pub(crate) fn sort<const N: usize>(tris: &mut [(u16, [[f32; N]; 3])]) -> Box<Self> {
        let mut cells = Box::<Self>::default();
        let positions = |t: &[[f32; N]; 3]| t.map(|v| Vec3::from_slice(&v));
        let cell = |t: &[[f32; N]; 3]| {
            let [a, b, c] = positions(t);
            key((a + b + c) / 3.)
        };
        tris.sort_by_cached_key(|(slot, t)| (*slot, morton(cell(t))));
        let mut start = 0;
        for run in tris.chunk_by(|a, b| a.0 == b.0) {
            let mut section = Section::new();
            for (_, t) in run {
                let id = cells.register(cell(t));
                for p in positions(t) {
                    cells.bounds[id].include(p);
                }
                if let Some((last, span)) = section.last_mut() && *last == id {
                    span.end += 3;
                } else {
                    section.push((id, start..start + 3));
                }
                start += 3;
            }
            cells.sections.push(section);
        }
        cells.triangles.clone_from(&cells.bounds);
        cells
    }

    pub(crate) fn models(&mut self, spheres: impl Iterator<Item = (Vec3, f32)>) {
        self.bounds.clone_from(&self.triangles);
        self.ids.retain(|_, id| *id < self.triangles.len());
        self.large.clear();
        for (center, radius) in spheres {
            let id = if radius > SIDE * 0.5 {
                *self.large.entry(key(center)).or_insert_with(|| {
                    self.bounds.push(Bounds::empty());
                    self.bounds.len() - 1
                })
            } else {
                self.register(key(center))
            };
            self.bounds[id].include(center - radius);
            self.bounds[id].include(center + radius);
        }
        *self.history.get_mut().unwrap() = History::default();
    }

    pub(crate) fn reset(&mut self) {
        self.history.get_mut().unwrap().previous = None;
    }

    pub(crate) fn stats(&self) -> CullStats {
        self.history.lock().unwrap().stats
    }
}

impl Batch {
    pub(crate) fn model_sphere(&self, at: glam::Affine3A) -> (Vec3, f32) {
        (at.translation.into(), super::reach(&super::pack_affine(&at), self.radius.unwrap()))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Visibility {
    #[default]
    Outside,
    Draw,
    Hidden,
}

#[derive(Default)]
struct Test {
    changed: u64,
    visibility: Visibility,
    // Ignore delayed results predating re-entry, a camera jump or a newer result.
    since: u64,
    /// When it was asked last.
    asked: u64,
    occluded: bool,
}

/// Frames from one question to the next about a box that is seen. Each is a draw of its own. One that
/// is hidden is asked in every frame, so it is back as soon as anything of it shows.
const ASK: u64 = 4;
impl Test {
    /// Whether to ask now.
    fn due(&mut self, frame: u64) -> bool {
        let due = match self.visibility {
            Visibility::Outside => false,
            Visibility::Hidden => true,
            // Not asked since it came into view, or some time ago.
            Visibility::Draw => self.asked < self.since || self.asked == 0 || frame >= self.asked + ASK,
        };
        if due { self.asked = frame; }
        due
    }
    fn result(&mut self, frame: u64, samples: u64) {
        if frame >= self.since {
            self.occluded = samples == 0;
            self.since = frame;
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    revision: u64,
    sections_changed: u64,
    last_change: u64,
    /// Pose selection already collected this camera's query results.
    pub(super) prepared: bool,
    frame: u64,
    previous: Option<Sight>,
    tests: Vec<Test>,
    stats: CullStats,
    gpu: Option<Queries>,
}

impl History {
    fn view(&mut self, cells: &Cells, vp: Mat4, sight: Sight, enabled: bool) {
        self.frame += 1;
        let reset = !enabled || self.previous.is_none_or(|p|
            p.eye.distance_squared(sight.eye) > 4. * 4.
                || p.forward.dot(sight.forward) < 0.5);
        self.previous = enabled.then_some(sight);
        let planes = frustum(vp);
        self.tests.resize_with(cells.bounds.len(), Test::default);
        self.stats = CullStats { cells: self.tests.len(), ..Default::default() };
        if self.revision == 0 { self.revision = super::kept_shadows::placing(); }
        for (test, &bounds) in self.tests.iter_mut().zip(&cells.bounds) {
            let previous = test.visibility;
            let hidden = previous == Visibility::Hidden;
            if reset || test.visibility == Visibility::Outside {
                test.since = self.frame;
                test.occluded = false;
            }
            test.visibility = if enabled && !bounds.visible(&planes) {
                Visibility::Outside
            } else if test.occluded && bounds.distance_squared(sight.eye) > NEAR * NEAR {
                self.stats.cells_hidden += 1;
                Visibility::Hidden
            } else {
                self.stats.cells_drawn += 1;
                Visibility::Draw
            };
            if test.visibility != previous { self.sections_changed = self.frame; }
            if hidden != (test.visibility == Visibility::Hidden) {
                test.changed = self.frame;
                self.last_change = self.frame;
            }
        }
    }

    pub(super) fn prepare(&mut self, r: &Renderer, cells: &Cells, vp: Mat4, sight: Sight, enabled: bool) {
        if enabled && let Some(gpu) = &mut self.gpu {
            r.device().poll(w::Maintain::Poll);
            gpu.collect(&mut self.tests);
        }
        self.view(cells, vp, sight, enabled);
        if !enabled {
            self.stats.level_triangles_drawn = cells.sections.last().and_then(|s| s.last())
                .map_or(0, |(_, span)| span.end as usize / 3);
        } else if !self.tests.is_empty() {
            let gpu = self.gpu.get_or_insert_with(|| Queries::new(r, &cells.bounds));
            gpu.select(&mut self.tests, self.frame);
        }
    }

    pub(super) fn queries(&self) -> Option<&Queries> {
        self.gpu.as_ref().filter(|g| self.previous.is_some() && !g.ids.is_empty())
    }

    pub(super) fn submitted(&mut self) {
        if self.queries().is_some() {
            self.gpu.as_mut().unwrap().map(self.frame);
        }
    }

    pub(super) fn camera<'a>(&'a mut self, cells: &'a Cells) -> CameraCells<'a> {
        CameraCells { revision: self.revision, last_change: self.last_change, sections_changed: self.sections_changed,
            cells, tests: &self.tests, stats: &mut self.stats }
    }
}

pub(super) struct CameraCells<'a> {
    sections_changed: u64,
    pub(super) revision: u64,
    pub(super) last_change: u64,
    cells: &'a Cells,
    tests: &'a [Test],
    pub(super) stats: &'a mut CullStats,
}

impl CameraCells<'_> {
    pub(super) fn hides(&mut self, center: Vec3, radius: f32) -> bool {
        self.check(center, radius, None)
    }
    /// A delayed result for a different room leaves this batch alone.
    pub(super) fn unchanged(&self, since: u64, watched: &[usize]) -> bool {
        since == self.last_change || watched.iter().all(|&id| self.tests[id].changed <= since)
    }
    pub(super) fn check(&mut self, center: Vec3, radius: f32, watch: Option<&mut Vec<usize>>) -> bool {
        let Some(id) = self.cells.of(center, radius) else { return false };
        if let Some(watch) = watch && watch.last() != Some(&id) { watch.push(id); }
        // Static placements were included at build time. A moving pose may
        // share their result only while its entire sphere fits in the box.
        let b = self.cells.bounds[id];
        let hidden = self.tests[id].visibility == Visibility::Hidden
            && (center - radius).cmpge(b.min).all() && (center + radius).cmple(b.max).all();
        self.stats.models_hidden += usize::from(hidden);
        hidden
    }

    pub(super) fn ranges(&mut self, batch: &Batch, scratch: &mut Vec<Vec<Range<u32>>>,
                         sections: &mut Option<(u64, u64, u64)>, drawn: &mut usize) -> (Vec<Vec<Range<u32>>>, usize) {
        let mut ranges = std::mem::take(scratch);
        let key = (batch.placed, self.revision, self.sections_changed);
        if *sections == Some(key) && !ranges.is_empty() {
            self.stats.level_triangles_drawn = *drawn;
            return (ranges, *drawn);
        }
        *sections = Some(key);
        // Without any surviving texture, smooth() supplies a single plain
        // surface covering every slot, just like a faceted plain batch.
        if let Some(painted) = &batch.painted
            && painted.sections.len() == self.cells.sections.len()
        {
            ranges.resize_with(self.cells.sections.len(), Vec::new);
            for ((section, (_, surface)), out) in self.cells.sections.iter().zip(&painted.sections).zip(&mut ranges) {
                self.merge(section.iter(), surface.blend, out);
            }
        } else {
            ranges.resize_with(1, Vec::new);
            self.merge(self.cells.sections.iter().flatten(), false, &mut ranges[0]);
        }
        self.stats.level_triangles_drawn = ranges.iter().flatten().map(|span| span.len() / 3).sum();
        // A few cells out of view between two in view cost less than one more draw. Glass is
        // sorted by what lies behind it and keeps its exact runs.
        for (i, spans) in ranges.iter_mut().enumerate() {
            let glass = batch.painted.as_ref().filter(|p| p.sections.len() == self.cells.sections.len())
                .is_some_and(|p| p.sections[i].1.blend);
            if glass { continue; }
            spans.dedup_by(|next, last| {
                let near = next.start - last.end <= super::still::GAP;
                if near { last.end = next.end; }
                near
            });
        }
        *drawn = self.stats.level_triangles_drawn;
        (ranges, *drawn)
    }

    fn merge<'a>(&self, spans: impl Iterator<Item = &'a (usize, Range<u32>)>, blend: bool, out: &mut Vec<Range<u32>>) {
        out.clear();
        for (id, span) in spans {
            match self.tests[*id].visibility {
                Visibility::Outside => continue,
                Visibility::Hidden if !blend => continue,
                _ => {}
            }
            if let Some(last) = out.last_mut() && last.end == span.start {
                last.end = span.end;
            } else {
                out.push(span.clone());
            }
        }
    }
}

struct Readback {
    buffer: w::Buffer,
    pending: Option<mpsc::Receiver<Result<(), w::BufferAsyncError>>>,
    frame: u64,
    ids: Vec<usize>,
}

pub(crate) struct Queries {
    sets: Vec<w::QuerySet>,
    boxes: w::Buffer,
    resolve: w::Buffer,
    ring: [Readback; RING],
    next: usize,
    ids: Vec<usize>,
}

impl Queries {
    fn new(r: &Renderer, bounds: &[Bounds]) -> Self {
        let d = r.device();
        let sets = bounds.chunks(w::QUERY_SET_MAX_QUERIES as usize).map(|chunk| {
            d.create_query_set(&w::QuerySetDescriptor {
                label: Some("level cells"), ty: w::QueryType::Occlusion, count: chunk.len() as u32,
            })
        }).collect();
        // Strict Less must pass even for a box lying flush on its own wall.
        let boxes: Vec<_> = bounds.iter().map(|b| {
            [(b.min - 0.01).to_array(), (b.max + 0.01).to_array()]
        }).collect();
        let boxes = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("cell boxes"), contents: bytemuck::cast_slice(&boxes), usage: w::BufferUsages::VERTEX,
        });
        let buffer = |usage| d.create_buffer(&w::BufferDescriptor {
            label: Some("cell samples"), size: bounds.len() as u64 * 8, usage, mapped_at_creation: false,
        });
        let resolve = buffer(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC);
        let ring = std::array::from_fn(|_| Readback {
            buffer: buffer(w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ),
            pending: None, frame: 0, ids: vec![],
        });
        Self { sets, boxes, resolve, ring, next: 0, ids: vec![] }
    }

    fn collect(&mut self, tests: &mut [Test]) {
        for slot in &mut self.ring {
            let Some(rx) = &slot.pending else { continue };
            let Ok(mapped) = rx.try_recv() else { continue };
            slot.pending = None;
            if mapped.is_err() { continue; }
            {
                let data = slot.buffer.slice(..).get_mapped_range();
                for (&id, &samples) in slot.ids.iter().zip(bytemuck::cast_slice(&data)) {
                    tests[id].result(slot.frame, samples);
                }
            }
            slot.buffer.unmap();
        }
    }

    fn select(&mut self, tests: &mut [Test], frame: u64) {
        self.ids.clear();
        // If all buffers are still mapped, ask in a later frame instead of waiting.
        if let Some(free) = (0..RING).map(|i| (self.next + i) % RING)
            .find(|&i| self.ring[i].pending.is_none())
        {
            self.next = free;
        } else {
            return;
        }
        self.ids.extend(tests.iter_mut().enumerate().filter_map(|(i, t)| t.due(frame).then_some(i)));
    }

    pub(crate) fn sets(&self) -> &[w::QuerySet] {
        &self.sets[..self.ids.len().div_ceil(w::QUERY_SET_MAX_QUERIES as usize)]
    }

    pub(super) fn draw(&self, pass: &mut w::RenderPass, set: usize) {
        pass.set_vertex_buffer(0, self.boxes.slice(..));
        let limit = w::QUERY_SET_MAX_QUERIES as usize;
        for (i, &id) in self.ids[set * limit..].iter().take(limit).enumerate() {
            pass.begin_occlusion_query(i as u32);
            pass.draw(0..36, id as u32..id as u32 + 1);
            pass.end_occlusion_query();
        }
    }

    pub(crate) fn resolve(&self, encoder: &mut w::CommandEncoder) {
        if self.ring[self.next].pending.is_some() { return; }
        let mut offset = 0;
        for (set, ids) in self.sets.iter().zip(self.ids.chunks(w::QUERY_SET_MAX_QUERIES as usize)) {
            encoder.resolve_query_set(set, 0..ids.len() as u32, &self.resolve, offset);
            offset += ids.len() as u64 * 8;
        }
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.ring[self.next].buffer, 0, offset);
    }

    fn map(&mut self, frame: u64) {
        let slot = &mut self.ring[self.next];
        if slot.pending.is_some() { return; }
        slot.frame = frame;
        std::mem::swap(&mut slot.ids, &mut self.ids);
        let (tx, rx) = mpsc::channel();
        slot.pending = Some(rx);
        slot.buffer.slice(..).map_async(w::MapMode::Read, move |result| { let _ = tx.send(result); });
        self.next = (self.next + 1) % RING;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;
    use Visibility::*;

    #[test]
    fn slot_ranges_cover_sorted_triangles_and_merge_only_touching_draws() {
        let tri = |x: f32| [[x - 9., 0., 0.], [x + 4., 1., 0.], [x + 5., 0., 1.]];
        let mut tris = [(2, tri(24.)), (1, tri(17.)), (1, tri(1.)), (1, tri(9.)),
            (1, tri(25.)), (1, tri(2.)), (2, tri(-1.)), (2, tri(9.))];
        let mut cells = Cells::sort(&mut tris);
        let model = vec3(9., 2., 3.);
        let alone = vec3(4., -1., 24.);
        cells.models([(model, 3.), (alone, 1.)].into_iter());
        assert_eq!(cells.bounds.len(), 6);
        for (p, r) in [(model, 3.), (alone, 1.)] {
            let b = cells.bounds[cells.ids[&key(p)]];
            assert!(b.min.cmple(p - r).all() && b.max.cmpge(p + r).all());
        }
        assert_eq!(cells.sections.len(), 2);
        let mut next = 0;
        for (slot, spans) in cells.sections.iter().enumerate() {
            let mut last = None;
            for (id, range) in spans {
                assert_eq!(next, range.start);
                next = range.end;
                let b = cells.bounds[*id];
                for (s, tri) in &tris[range.start as usize / 3..range.end as usize / 3] {
                    assert_eq!(*s as usize, slot + 1);
                    let points = tri.map(Vec3::from_array);
                    let cell = key(points.iter().sum::<Vec3>() / 3.);
                    assert_eq!(cells.ids[&cell], *id);
                    assert!(last.is_none_or(|code| code <= morton(cell)));
                    last = Some(morton(cell));
                    assert!(points.iter().all(|&p| b.distance_squared(p) == 0.));
                }
            }
        }
        assert_eq!(next as usize, tris.len() * 3);
        let mut h = History::default();
        h.tests.resize_with(cells.bounds.len(), Test::default);
        let spans = &cells.sections[0];
        for ((id, _), state) in spans.iter().zip([Draw, Draw, Hidden, Draw]) {
            h.tests[*id].visibility = state;
        }
        let c = h.camera(&cells);
        let mut merged = Vec::new();
        c.merge(spans.iter(), false, &mut merged);
        assert_eq!(merged, [0..9, 12..15]);
        c.merge(spans.iter(), true, &mut merged);
        assert_eq!(merged, [0..15]);
        // The axes occupy successive bits, including across negative coordinates.
        let origin = morton(IVec3::ZERO);
        for (axis, bit) in [(IVec3::X, 1), (IVec3::Y, 2), (IVec3::Z, 4)] {
            assert_eq!(morton(axis) - origin, bit);
            assert!(morton(-axis) < origin);
        }
    }

    fn camera(eye: Vec3, forward: Vec3) -> Sight { Sight { eye, forward } }
    fn vp() -> Mat4 { Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., 0.1, 50.) }

    #[test]
    fn frustum_reentry_and_pose_containment() {
        let mut cells = Cells::default();
        let edge = vec3(21., 0., -20.);
        cells.models([(Vec3::Z * 10., 1.), (Vec3::NEG_Z * 55., 1.), (edge, 2.)].into_iter());
        let mut h = History::default();
        let sight = camera(Vec3::ZERO, Vec3::NEG_Z);
        h.view(&cells, vp(), sight, true);
        assert_eq!(h.tests.iter().map(|t| t.visibility).collect::<Vec<_>>(), [Outside, Outside, Draw]);
        h.tests[2].result(1, 0);
        h.view(&cells, vp(), sight, true);
        let mut c = h.camera(&cells);
        assert!(c.hides(edge, 2.));
        assert!(!c.hides(edge + Vec3::X, 1.1));
        assert!(!c.hides(Vec3::ZERO, 1.));
        h.view(&cells, vp() * Mat4::from_rotation_y(-0.3), sight, true);
        assert_eq!(h.tests[2].visibility, Outside);
        h.view(&cells, vp(), sight, true);
        h.tests[2].result(2, 0);
        h.view(&cells, vp(), sight, true);
        assert_eq!(h.tests[2].visibility, Draw);
    }

    #[test]
    fn near_pending_positive_jump_turn_and_disabled() {
        let mut cells = Cells::default();
        cells.models([(Vec3::NEG_Z * 14., 2.), (Vec3::NEG_Z * 30., 2.)].into_iter());
        let mut h = History::default();
        let here = camera(Vec3::ZERO, Vec3::NEG_Z);
        let moved = camera(Vec3::X * 4.1, Vec3::NEG_Z);
        let turned = camera(moved.eye, Vec3::X);
        for (result, sight, enabled, expected) in [
            (None, here, true, Draw), (None, here, true, Draw),
            (Some(0), here, true, Hidden), (Some(1), here, true, Draw),
            (Some(0), moved, true, Draw), (Some(0), moved, true, Hidden),
            (Some(0), turned, true, Draw), (Some(0), turned, false, Draw),
            (Some(0), turned, true, Draw),
        ] {
            if let Some(samples) = result {
                for t in &mut h.tests { t.result(h.frame, samples); }
            }
            h.view(&cells, vp(), sight, enabled);
            if sight.eye == Vec3::ZERO { assert_eq!(h.tests[0].visibility, Draw); }
            assert_eq!(h.tests[1].visibility, expected);
        }
    }
}

// Zone terrain uses the current depth pyramid, so the delayed box queries
// are disabled there. Still clip the block-out's own triangle cells against
// each pass's frustum. Placed models have their own bounds and draw lists.
impl Cells {
    pub(crate) fn zone_ranges(&self,vp:Mat4,eye:Vec3,haze:super::haze::Haze,
                              separate:bool)->Vec<Vec<Range<u32>>> {
        let planes=frustum(vp);
        let visible:Vec<_>=self.triangles.iter().map(|b|
            b.visible(&planes) && !haze.hidden(b.distance_squared(eye).sqrt())).collect();
        let mut out:Vec<Vec<Range<u32>>>=vec![];
        for section in &self.sections {
            if separate || out.is_empty() {out.push(Vec::new());}
            let ranges=out.last_mut().unwrap();
            for (id,span) in section {
                if !visible[*id] {continue;}
                if let Some(last)=ranges.last_mut() && last.end==span.start {
                    last.end=span.end;
                } else {ranges.push(span.clone());}
            }
        }
        out
    }
}

impl super::VisibleBatches {
    pub(super) fn clip_zone(&mut self,models:&[Batch],vp:Mat4,eye:Vec3,haze:super::haze::Haze,sun:bool) {
        let Some(batch)=models.first() else {return};
        let Some(cells)=batch.cells.as_deref() else {return};
        if self.level_ranges.is_some() || batch.indices.is_some() ||
            !self.runs.iter().any(|r|r.batch==0 && r.range.len()==1) {return;}
        // Plain batches and solid shadow casters each issue one whole-mesh
        // draw. Painted camera and cutout draws bind a surface per section.
        let separate=batch.painted.as_ref().is_some_and(|p| (!sun || p.cutout) && p.sections.len()>1);
        if separate && batch.painted.as_ref().unwrap().sections.len()!=cells.sections.len() {return;}
        let ranges=cells.zone_ranges(vp,eye,haze,separate);
        if ranges.is_empty() {return;}
        let count:usize=ranges.iter().flatten().map(|s|s.len()/3).sum();
        self.triangles=self.triangles-u64::from(batch.count/3)+count as u64;
        self.level_ranges=Some(ranges);
    }
}

#[test]
fn relief_blockout_clips_both_solid_and_separate_sections() {
    let tri=|x:f32|[[x,0.,0.5],[x+0.1,0.,0.5],[x,0.1,0.5]];
    let mut tris=[(0,tri(16.)),(0,tri(0.)),(1,tri(0.)),(2,tri(20.))];
    let cells=Cells::sort(&mut tris);
    let filter=|sections|cells.zone_ranges(Mat4::IDENTITY,Vec3::ZERO,Default::default(),sections);
    assert_eq!(filter(true),vec![vec![0..3],vec![6..9],vec![]]);
    assert_eq!(filter(false),vec![vec![0..3,6..9]]);
}
