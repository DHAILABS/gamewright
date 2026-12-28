//! Things that never move, joined by what they are made of.
//!
//! A place holds thousands of walls, pipes and frames that stand once or a few times each, out of
//! a few dozen materials. Drawn one by one, every one costs the processor its own buffers and a
//! draw for each material, twice a picture. Here their triangles are laid where they stand into a
//! few large buffers, material by material and near beside near. What is seen of a material then
//! goes to the card as a few long runs. Each buffer holds what stands in one part of the place,
//! and lies on the card only while that is near (shelf.rs).
//!
//! Every thing stays a `Batch` of its own: it is hidden, tinted, moved, faded and swapped for its
//! simpler version like any other. Only one that stands as it was laid, untinted and whole, goes
//! in the runs. Any other is drawn by itself from the same buffers.
use super::{*, shelf::{Kept, Stock, Stored, What}};
use crate::paint::{Painted, Surface};
use super::FastMap as HashMap;
use std::{ops::Range, sync::{Arc, atomic::{AtomicU64, Ordering::Relaxed}}};

/// Vertices of one set of buffers, about 14 MB with their corners. Each goes to the card in one piece.
const PILE: usize = 200_000;
/// Metres along the squares whose things lie together, and along those for things longer than
/// half a square.
const SQUARE: f32 = 48.;
const WIDE: f32 = 144.;
/// Corners of things out of view that a run may take along to reach the next one in view.
pub(super) const GAP: u32 = 6000;

pub(super) enum Still {
    /// The geometry, until it is known what becomes of it.
    Loose(Arc<Loose>),
    /// The same on the shelf.
    Stored(Arc<shelf::Stored>),
    Laid(Laid),
}
#[derive(Default)]
pub(super) struct Loose {
    pub mesh: Vec<[f32; 6]>,
    pub coords: Vec<[f32; 5]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}
pub(super) struct Laid {
    /// The number of its set of buffers.
    yard: u64,
    /// Its place in the `Joiner` until all are laid.
    ticket: (usize, usize),
    /// How it stood when it was laid, and the way back from there.
    from: [f32; 12],
    back: glam::Affine3A,
    triangles: u32,
    /// The number of the surface of each section.
    surfaces: Vec<u32>,
}

impl Batch {
    /// Triangles of one placement.
    pub(super) fn triangles(&self) -> u32 {
        match &self.still { Some(Still::Laid(l)) => l.triangles, _ => self.count / 3 }
    }
    fn laid(&self) -> Option<&Laid> {
        match &self.still { Some(Still::Laid(l)) => Some(l), _ => None }
    }
    /// A batch whose geometry stays with the processor, for a `Joiner`. None for one
    /// without surfaces.
    pub(super) fn loose(
        r: &Renderer, mesh: &[[f32; 6]], uv: &[[f32; 2]], uv1: &[[f32; 2]], normals: &[[f32; 3]], indices: &[u32],
        sections: &[(Range<u32>, Option<Surface>)], radius: f32,
    ) -> Option<Self> {
        let (vertices, count) = (u32::try_from(mesh.len()).ok()?, u32::try_from(indices.len()).ok()?);
        // Whatever is wrong with a model is reported where it is uploaded the ordinary way.
        if count == 0 || !(normals.is_empty() || normals.len() == mesh.len()) || !normals.iter().flatten().all(|v| v.is_finite())
            || sections.iter().any(|(_, s)| s.as_ref().is_some_and(Surface::graph)) { return None; }
        let whole = [(0..count - count % 3, None)];
        let (coords, sections) = if !sections.is_empty() {
            (Painted::coordinates(vertices, count, uv, uv1, sections, &[]).ok()?, sections)
        } else if !normals.is_empty() {
            (Painted::coordinates(vertices, count, &crate::paint::plain_uv(vertices), &[], &whole, &[]).ok()?, &whole[..])
        } else { return None; };
        let nothing = r.paint.nothing(r.device());
        let mut batch = Self::of_buffer(nothing, vertices, radius);
        batch.indices = Some(nothing.into());
        batch.joined = true;
        batch.count = count;
        batch.normals = (!normals.is_empty()).then(|| nothing.into());
        batch.painted = Some(Painted::with_coordinates(r, nothing, sections, false));
        batch.still = Some(Still::Loose(Arc::new(Loose {
            mesh: mesh.to_vec(), coords, normals: normals.to_vec(), indices: indices.to_vec(),
        })));
        Some(batch)
    }
    /// Whether every version of it can be laid. See-through surfaces are sorted by the thing.
    pub(crate) fn can_lie(&self) -> bool {
        (self.count == 0 || matches!(self.still, Some(Still::Loose(_) | Still::Stored(_))) && self.painted.as_ref().is_some_and(|p| !p.blend))
            && self.stand_ins.iter().all(|s| s.batch.can_lie())
    }
}
/// Batches made meanwhile by `Batch::rigid_versions` and its like keep their geometry.
pub(crate) fn keeping<T>(r: &Renderer, keep: bool, load: impl FnOnce() -> T) -> T {
    let before = r.paint.loose.replace(keep);
    let out = load();
    r.paint.loose.set(before);
    out
}

/// One section of one version of a thing.
struct Piece {
    /// Holes last, then by surface, version and place.
    order: (bool, u32, usize, u128),
    ticket: usize,
    section: usize,
    /// Corners of the thing.
    span: Range<u32>,
}
#[derive(Default)]
struct Open {
    things: Vec<(Arc<Stored>, glam::Affine3A)>,
    vertices: usize,
    pieces: Vec<Piece>,
    rounded: bool,
    number: u64,
}
/// Things that lie in common buffers, as long as they are not on the card.
pub(super) struct Pile {
    things: Vec<(Arc<Stored>, glam::Affine3A)>,
    /// The thing and its corners, in the order in which they are drawn.
    pieces: Vec<(usize, Range<u32>)>,
    pub vertices: u32,
    pub rounded: bool,
}
impl Pile {
    pub fn corners(&self) -> u32 { self.pieces.iter().map(|(_, span)| span.len() as u32).sum() }
    /// Everything where it stands.
    pub fn lay(&self, take: impl Fn(&Stored) -> std::io::Result<Loose>) -> std::io::Result<Loose> {
        let mut out = Loose {
            mesh: Vec::with_capacity(self.vertices as usize),
            coords: Vec::with_capacity(self.vertices as usize),
            normals: Vec::with_capacity(if self.rounded { self.vertices as usize } else { 0 }),
            indices: Vec::with_capacity(self.corners() as usize),
        };
        let mut corners = Vec::with_capacity(self.things.len());
        // One thing often stands beside its like.
        let mut last: Option<(*const Stored, Loose)> = None;
        for (stored, at) in &self.things {
            let l = match last.take() {
                Some((of, l)) if of == Arc::as_ptr(stored) => l,
                _ => take(stored)?,
            };
            let first = out.mesh.len() as u32;
            let axes = at.matrix3;
            // As model_normal in landscape.wgsl.
            let [x, y, z] = [axes.y_axis.cross(axes.z_axis), axes.z_axis.cross(axes.x_axis), axes.x_axis.cross(axes.y_axis)];
            out.mesh.extend(l.mesh.iter().map(|&[px, py, pz, r, g, b]| {
                let [px, py, pz] = at.transform_point3(Vec3::new(px, py, pz)).to_array();
                [px, py, pz, r, g, b]
            }));
            out.coords.extend_from_slice(&l.coords);
            out.normals.extend(l.normals.iter().map(|n| (x * n[0] + y * n[1] + z * n[2]).to_array()));
            corners.push(l.indices.iter().map(|i| first + i).collect::<Vec<u32>>());
            last = Some((Arc::as_ptr(stored), l));
        }
        for (thing, span) in &self.pieces { out.indices.extend_from_slice(&corners[*thing][span.start as usize..span.end as usize]); }
        Ok(out)
    }
}
/// Collects the things of a place while it loads.
#[derive(Default)]
pub(crate) struct Joiner {
    open: Vec<Open>,
    /// The last one begun for each part of the place, by the length of the things in it, whether
    /// they are coarser versions and whether they are rounded.
    parts: HashMap<(glam::IVec3, bool, bool, bool), usize>,
    /// Equal materials of different models are one.
    surfaces: HashMap<u64, (u32, Surface)>,
    next: u32,
    stock: Stock,
}
/// A thing goes in the common buffers if it stands in a place this often at most,
const FEW: usize = 4;
/// or, with no more triangles than `LIGHT`, no more than `SOME` times. More of one thing are drawn
/// at once from its own buffers.
const SOME: usize = 64;
const LIGHT: usize = 600;
impl Joiner {
    /// Whether a thing with so many triangles that stands so often is worth laying.
    pub(crate) fn wants(triangles: usize, at: &[(usize, glam::Affine3A)]) -> bool {
        (at.len() <= FEW || triangles <= LIGHT && at.len() <= SOME)
            && at.iter().all(|(_, a)| a.is_finite() && a.matrix3.determinant().abs() > 0.)
    }
    /// Puts the geometry of a loose batch on the shelf.
    pub(crate) fn store(&self, batch: &mut Batch) {
        for s in &mut batch.stand_ins { self.store(&mut s.batch); }
        if let Some(Still::Loose(l)) = &batch.still { batch.still = Some(Still::Stored(Arc::new(self.stock.put(l)))); }
    }
    /// Every version of this stored batch gets buffers of its own while it is near.
    pub(crate) fn own(&mut self, batch: &mut Batch) {
        for s in &mut batch.stand_ins { self.own(&mut s.batch); }
        let Some(Still::Stored(s)) = &batch.still else { return };
        batch.kept = Some(Kept::new(self.stock.add(What::Own(s.clone())), s.corners));
        batch.count = 0;
        batch.still = None;
        if let Some(painted) = &mut batch.painted { self.alike(painted); }
    }
    /// Gives each surface the one that is there already and looks the same, and says which it is.
    /// A surface's numbers are few, but the card gives 64 KB for them.
    fn alike(&mut self, painted: &mut Painted) -> Vec<u32> {
        painted.sections.iter_mut().map(|(_, surface)| {
            if let Some((n, known)) = self.surfaces.get(&surface.like).filter(|_| surface.like != 0) {
                *surface = known.clone();
                return *n;
            }
            self.next += 1;
            if surface.like != 0 { self.surfaces.insert(surface.like, (self.next, surface.clone())); }
            self.next
        }).collect()
    }
    /// This stored thing, standing here for good. `finish` gives it its place in the buffers.
    pub(crate) fn lay(&mut self, of: &Batch, at: glam::Affine3A) -> Batch {
        self.version(of, at, 0)
    }
    fn version(&mut self, of: &Batch, at: glam::Affine3A, version: usize) -> Batch {
        let mut out = Batch::of_buffer(of.mesh.clone(), of.vertices, 0.);
        out.own_light = of.own_light;
        out.scenery = of.scenery;
        out.casts_sun_shadow = of.casts_sun_shadow;
        out.source.clone_from(&of.source);
        out.indices.clone_from(&of.indices);
        out.joined = of.joined;
        out.count = of.count;
        out.radius = of.radius;
        out.hiding = of.hiding.clone();
        out.normals.clone_from(&of.normals);
        out.stand_ins = of.stand_ins.iter().enumerate().map(|(i, s)| StandIn {
            fade: s.fade, below_pixels: s.below_pixels, handover: s.handover,
            batch: self.version(&s.batch, at, version + i + 1),
        }).collect();
        // An absent version has nothing to lay.
        let Some(Still::Stored(s)) = &of.still else { return out };
        let (center, reach) = of.model_sphere(at);
        let wide = reach > SQUARE * 0.5;
        let part = ((center / if wide { WIDE } else { SQUARE }).floor().as_ivec3(), wide, version > 0, s.rounded);
        let known = self.parts.get(&part).copied().filter(|&i| self.open[i].vertices + s.vertices as usize <= PILE);
        let slot = known.unwrap_or_else(|| {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            self.open.push(Open { rounded: s.rounded, number: NEXT.fetch_add(1, Relaxed), ..Default::default() });
            self.parts.insert(part, self.open.len() - 1);
            self.open.len() - 1
        });
        let mut painted = of.painted.clone().expect("a stored batch has surfaces");
        let surfaces = self.alike(&mut painted);
        let open = &mut self.open[slot];
        let ticket = open.things.len();
        open.things.push((s.clone(), at));
        open.vertices += s.vertices as usize;
        let place = cells::morton(cells::key(at.translation.into()));
        let mut corners = 0;
        for (section, ((span, surface), &n)) in painted.sections.iter().zip(&surfaces).enumerate() {
            corners += span.len();
            open.pieces.push(Piece { order: (surface.cutout, n, version, place), ticket, section, span: span.clone() });
        }
        out.painted = Some(painted);
        out.count = 0;
        out.still = Some(Still::Laid(Laid {
            yard: open.number, ticket: (slot, ticket), from: pack_affine(&at), back: at.inverse(),
            triangles: corners as u32 / 3, surfaces,
        }));
        out
    }
    /// Tells all that `lay` made, and `batches` still holds, where they lie in their buffers.
    pub(crate) fn finish(self, batches: &mut [Batch]) -> Stock {
        struct Made { unit: usize, count: u32, spans: Vec<Vec<Range<u32>>> }
        let mut stock = self.stock;
        let made: Vec<Made> = self.open.into_iter().map(|mut o| {
            o.pieces.sort_by_key(|p| p.order);
            let mut spans = vec![vec![]; o.things.len()];
            let mut end = 0;
            for p in &o.pieces {
                let list: &mut Vec<Range<u32>> = &mut spans[p.ticket];
                if list.len() <= p.section { list.resize(p.section + 1, 0..0); }
                list[p.section] = end..end + p.span.len() as u32;
                end += p.span.len() as u32;
            }
            let unit = stock.add(What::Pile(Pile {
                things: o.things, vertices: o.vertices as u32, rounded: o.rounded,
                pieces: o.pieces.into_iter().map(|p| (p.ticket, p.span)).collect(),
            }));
            Made { unit, count: end, spans }
        }).collect();
        fn give(batch: &mut Batch, made: &[Made]) {
            for s in &mut batch.stand_ins { give(&mut s.batch, made); }
            let Some(Still::Laid(l)) = &batch.still else { return };
            let m = &made[l.ticket.0];
            // The spans count from the start of the common buffer.
            batch.kept = Some(Kept::new(m.unit, m.count));
            let painted = batch.painted.as_mut().expect("a laid batch has surfaces");
            for ((span, _), at) in painted.sections.iter_mut().zip(&m.spans[l.ticket.1]) { *span = at.clone(); }
        }
        for b in batches { give(b, &made); }
        stock
    }
}

/// What the card reads for a placement of a thing that was laid: its way from where it was laid.
pub(super) fn rows(models: &[Batch], runs: &[VisibleRun], placements: &[[f32; ROW]],
                   out: &mut Vec<[f32; ROW]>, keep: usize) {
    out.truncate(keep);
    out.extend_from_slice(&placements[keep..]);
    for run in &runs[runs.partition_point(|run| run.range.end as usize <= keep)..] {
        let Some(laid) = models[run.batch].laid() else { continue };
        for row in &mut out[run.range.start as usize..run.range.end as usize] {
            let at: &[f32; 12] = row[..12].try_into().unwrap();
            let by = if *at == laid.from { glam::Affine3A::IDENTITY } else { placement(at) * laid.back };
            row[..12].copy_from_slice(&pack_affine(&by));
        }
    }
}

pub(super) struct Span {
    range: Range<u32>,
    pub surface: u32,
    /// Its run and section, for what the pass has to know of it.
    pub run: usize,
    pub section: usize,
}
/// Things in one set of buffers that one placement serves.
pub(super) struct Together {
    /// A placement that says: as it lies. All of them say the same.
    row: u32,
    said: [f32; ROW - 12],
    pub spans: Vec<Span>,
    /// What lies here, whole, and is not in view. It may be drawn with the rest and never shows.
    unseen: Vec<Range<u32>>,
}
#[derive(Default)]
pub(super) struct Joins {
    pub groups: Vec<Together>,
    // Exact inputs to the joins. Moving guests in other runs do not
    // change the order of the sections in a yard.
    inputs: Vec<(usize, u64, Option<usize>, u32, [f32; ROW - 12])>,
    missed: Vec<u64>,
    /// The runs that are in a group.
    taken: Vec<bool>,
}
impl Joins {
    /// `unseen` are batches awake and wholly out of view.
    pub fn refresh(mut self, models: &[Batch], runs: &[VisibleRun], placements: &[[f32; ROW]], unseen: &[usize]) -> Self {
        let missed = || unseen.iter().filter_map(|&i| models[i].laid().map(|_| models[i].placed));
        let inputs = || runs.iter().enumerate().filter_map(|(k, run)| {
            if run.range.len() != 1 || models[run.batch].scenery { return None; }
            let batch = mesh_for(models, run);
            let laid = batch.laid()?;
            let row = &placements[run.range.start as usize];
            if row[..12] != laid.from || row[12] != 0. { return None; }
            Some((k, models[run.batch].placed, run.stand_in, run.range.start, <[f32; ROW - 12]>::try_from(&row[12..]).unwrap()))
        });
        if (self.groups.is_empty() || !self.inputs.is_empty()) && inputs().eq(self.inputs.iter().copied()) && missed().eq(self.missed.iter().copied()) { return self; }
        self.inputs.clear();
        self.inputs.extend(inputs());
        self.missed.clear();
        self.missed.extend(missed());
        self.groups.clear();
        self.taken.clear();
        self.taken.resize(runs.len(), false);
        let mut out = self;
        let mut by_yard: HashMap<u64, Vec<usize>> = HashMap::default();
        for (k, run) in runs.iter().enumerate() {
            let model = &models[run.batch];
            if run.range.len() != 1 || model.scenery { continue; }
            let batch = mesh_for(models, run);
            let (Some(laid), Some(painted)) = (batch.laid(), &batch.painted) else { continue };
            let row = &placements[run.range.start as usize];
            // A mask is a fade, and moved is not where it lies.
            if row[..12] != laid.from || row[12] != 0. { continue; }
            let said: [f32; ROW - 12] = row[12..].try_into().unwrap();
            let of_yard = by_yard.entry(laid.yard).or_default();
            let i = of_yard.iter().copied().find(|&i| out.groups[i].said == said).unwrap_or_else(|| {
                out.groups.push(Together { row: run.range.start, said, spans: vec![], unseen: vec![] });
                of_yard.push(out.groups.len() - 1);
                out.groups.len() - 1
            });
            out.taken[k] = true;
            out.groups[i].spans.extend(painted.sections.iter().zip(&laid.surfaces).enumerate()
                .map(|(section, ((range, _), &surface))| Span { range: range.clone(), surface, run: k, section }));
        }
        if out.groups.is_empty() { return out; }
        for &batch in unseen {
            let batch = &models[batch];
            let (Some(laid), Some(painted)) = (batch.laid(), &batch.painted) else { continue };
            for &i in by_yard.get(&laid.yard).map_or(&[][..], Vec::as_slice) {
                out.groups[i].unseen.extend(painted.sections.iter().map(|(range, _)| range.clone()));
            }
        }
        for g in &mut out.groups {
            g.spans.sort_unstable_by_key(|s| s.range.start);
            g.unseen.sort_unstable_by_key(|r| r.start);
            g.unseen.dedup_by(|next, last| {
                let touches = next.start <= last.end;
                if touches { last.end = last.end.max(next.end); }
                touches
            });
        }
        out
    }
    pub fn has(&self, run: usize) -> bool {
        self.taken.get(run).copied().unwrap_or(false)
    }
    /// The runs have been split. `first` has the new number of each.
    pub fn renumber(&mut self, first: &[usize], runs: usize) {
        if self.groups.is_empty() { return; }
        // Split run indices no longer refer to the input list.
        self.inputs.clear();
        self.missed.clear();
        self.taken.clear();
        self.taken.resize(runs, false);
        for s in self.groups.iter_mut().flat_map(|g| &mut g.spans) {
            s.run = first[s.run];
            self.taken[s.run] = true;
        }
    }
}
impl Together {
    pub fn instances(&self) -> Range<u32> { self.row..self.row + 1 }
    /// The spans that `wanted` lets through as runs, each with one of the spans in it. Those that
    /// follow each other go together where `like` says the same of both.
    pub fn runs<K: PartialEq>(&self, wanted: impl Fn(&Span) -> bool, like: impl Fn(&Span) -> K, mut draw: impl FnMut(&Span, Range<u32>)) {
        let mut now: Option<(&Span, K, Range<u32>)> = None;
        let mut idle = self.unseen.iter().peekable();
        for s in self.spans.iter().filter(|s| !s.range.is_empty() && wanted(s)) {
            let kind = like(s);
            if let Some((_, k, run)) = &mut now && *k == kind {
                while idle.next_if(|r| r.end <= run.end).is_some() {}
                let between = s.range.start == run.end || s.range.start - run.end <= GAP
                    && idle.peek().is_some_and(|r| r.start <= run.end && r.end >= s.range.start);
                if between { run.end = s.range.end; continue; }
            }
            if let Some((of, _, run)) = now.replace((s, kind, s.range.clone())) { draw(of, run); }
        }
        if let Some((of, _, run)) = now { draw(of, run); }
    }
}
