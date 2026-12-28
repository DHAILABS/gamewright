//! Models that share their corners, and coarser versions of those that bring none.
//!
//! What a triangle costs hardly depends on how much of the picture it covers, so
//! a version gives way to the next where its triangles get smaller than a set
//! number of pixels (`Landscape::triangle_pixels`).
//! The switch `versions` turns these on.
use super::{Batch, Renderer, StandIn, cheaper, figure_versions::without_linings, sections};
use crate::paint::Store;
use glam::Vec3;
use gw_assets::{
    cache,
    fingerprint::Recipe,
    rigid::Painted,
    skin::{Skin, reduce::{Figure, Reduced, Reducer}},
};
use seen::{Ball, Original, Solid, from_outside};
use std::{borrow::Cow, collections::HashMap, path::PathBuf, sync::{Arc, LazyLock, RwLock}};
mod seen;

/// Models with fewer triangles are drawn as they are,
const LEAST: usize = 500;
/// unless all that stand in a place have as many as `MANY` together. Then this counts.
const LEAST_OF_MANY: usize = 200;
const MANY: usize = 10_000;
/// Models with more had a coarser version before there was a measure for it. They
/// keep it in small pictures even if it strays far or loses thin parts.
const HEAVY: usize = 2000;
/// The size below which that holds, in pixels across.
const SMALL: f32 = 48.;
/// Pixels a coarser version may stray from the finer one when it takes over.
const STRAY: f32 = 1.5;
/// Share of a model's picture a version may lose. Grass and twigs lose theirs early.
const LOST: f32 = 0.12;
/// Pixels per triangle for which that is asked, whatever the setting.
const USUAL: f32 = 8.;
/// Share of the pixels in which one version gives way to the next.
const CHANGE: f32 = 0.2;

/// Whether models share corners. GW_SHARED_CORNERS=0 is the older name of the switch `corners`.
pub(crate) fn share() -> bool {
    static SHARE: LazyLock<bool> =
        LazyLock::new(|| cheaper::on("corners") && std::env::var_os("GW_SHARED_CORNERS").is_none_or(|v| v != "0"));
    *SHARE
}

/// When a coarser version takes over from the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measure {
    /// Square metres one triangle of the version before covers in the picture,
    /// averaged over all directions.
    pub spacing: f32,
    /// Metres this version strays from the original.
    pub stray: f32,
    /// Takes over in small pictures whatever its triangles and its shape say.
    pub heavy: bool,
    /// The model's longest side in metres.
    pub size: f32,
}
impl Measure {
    /// Metres from the eye at which this version takes over in a picture whose
    /// pixels are 1/`focal` radians wide. `root` is the root of the wanted pixels
    /// per triangle. `radius` is the model's.
    pub fn from(self, focal: f32, radius: f32, root: f32) -> f32 {
        let small = if self.heavy { 2. * radius * focal / SMALL } else { f32::INFINITY };
        if self.spacing <= 0. || root <= 0. {
            return small;
        }
        (focal * self.spacing.sqrt() / root).max(focal * self.stray / STRAY).min(small)
    }
    /// The same as pixels across the model's sphere, for the stand-ins of a batch.
    fn handover(self, radius: f32) -> Handover {
        Handover {
            one: if self.spacing > 0. { 2. * radius / self.spacing.sqrt() } else { 0. },
            stray: 2. * radius * STRAY / self.stray.max(f32::MIN_POSITIVE),
            sphere: 2. * radius / self.size.max(f32::MIN_POSITIVE),
        }
    }
}
/// Pixels across a model below which the triangles of the version before are
/// smaller than one pixel each, and below which the next strays little enough.
#[derive(Clone, Copy)]
pub(super) struct Handover {
    one: f32,
    stray: f32,
    /// How much wider the sphere is than the model's longest side.
    sphere: f32,
}
/// For each stand-in: below how many pixels across it takes over, and over how
/// many pixels it fades in. One without a measure keeps what it was given. While
/// the model is more than `whole` pixels long, its triangles do not count.
pub(super) fn borders(stand_ins: &[StandIn], root: f32, whole: f32) -> impl Iterator<Item = (f32, f32)> {
    let mut before = f32::INFINITY;
    stand_ins.iter().map(move |s| {
        let wanted = s.handover.map_or(0., |h| (h.one * root).min(h.stray).min(whole * h.sphere).min(before * 0.75));
        let given = s.below_pixels >= wanted;
        before = if given { s.below_pixels } else { wanted };
        (before, if given { s.fade } else { wanted * CHANGE })
    })
}

fn area(places: impl Fn(u32) -> Vec3, indices: impl Iterator<Item = u32>) -> f32 {
    let (mut sum, mut corners, mut n) = (0_f64, [Vec3::ZERO; 3], 0);
    for i in indices {
        corners[n] = places(i);
        n += 1;
        if n == 3 {
            n = 0;
            let [a, b, c] = corners;
            sum += f64::from((b - a).cross(c - a).length()) * 0.5;
        }
    }
    sum as f32
}
/// A surface shows half its area on average, front and back counted, whichever
/// way it is turned.
fn spacing(area: f32, triangles: usize) -> f32 {
    area * 0.5 / triangles.max(1) as f32
}
/// The longest side of the box around these places.
fn longest(places: impl Iterator<Item = Vec3>) -> f32 {
    let (lo, hi) = places.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    (hi - lo).max_element().max(0.)
}

/// The numbers of one corner, bit for bit.
pub(super) type Corner = [u32; 13];
/// A place has millions of corners and joins them while it loads, for which the
/// standard hasher is slow.
#[derive(Default)]
pub(crate) struct Quick(u64);
impl Quick {
    /// Both halves of the product count. Its low half alone, as in `figure_versions::key`,
    /// loses the high bits of round numbers, which are all the bits they have.
    fn mix(&mut self, v: u64) {
        let product = u128::from(self.0 ^ v ^ 0x9e37_79b9_7f4a_7c15) * 0x517c_c1b7_2722_0a95;
        self.0 = product as u64 ^ (product >> 64) as u64;
    }
}
impl std::hash::Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words { self.mix(u64::from_le_bytes(*w)); }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.mix(u64::from_le_bytes(last));
        }
    }
    fn write_u64(&mut self, n: u64) { self.mix(n); }
    fn write_u32(&mut self, n: u32) { self.mix(n.into()); }
    fn write_i32(&mut self, n: i32) { self.mix(n as u32 as u64); }
    fn write_usize(&mut self, n: usize) { self.mix(n as u64); }
    fn finish(&self) -> u64 { self.0 }
}

/// Corner `i` of a model, for `equal_corners`. A stream may be empty.
pub(super) fn corner<'a>(
    mesh: &'a [[f32; 6]], uv: &'a [[f32; 2]], uv1: &'a [[f32; 2]], normals: &'a [[f32; 3]],
) -> impl Fn(usize) -> Corner + 'a {
    move |i| {
        let uv = uv.get(i).copied().unwrap_or_default();
        let uv1 = uv1.get(i).copied().unwrap_or_default();
        let normal = normals.get(i).copied().unwrap_or_default();
        let mut key = [0; 13];
        for (k, x) in key.iter_mut().zip(mesh[i].iter().chain(&uv).chain(&uv1).chain(&normal)) {
            *k = x.to_bits();
        }
        key
    }
}
/// For each of `n` corners the place of the first equal one among the different ones, and
/// where each of those stood. `key` is everything the card gets of a corner, bit for bit.
pub(super) fn equal_corners<const N: usize>(n: usize, key: impl Fn(usize) -> [u32; N]) -> (Vec<u32>, Vec<u32>) {
    let mut ids: HashMap<[u32; N], u32, std::hash::BuildHasherDefault<Quick>> =
        HashMap::with_capacity_and_hasher(n / 2, Default::default());
    let mut first = vec![];
    let indices = (0..n).map(|i| *ids.entry(key(i)).or_insert_with(|| {
        first.push(i as u32);
        first.len() as u32 - 1
    })).collect();
    (indices, first)
}
/// Those of `from` that stand at `at`. An empty stream stays empty.
pub(super) fn picked<T: Copy>(from: &[T], at: &[u32]) -> Vec<T> {
    if from.is_empty() { vec![] } else { at.iter().map(|&i| from[i as usize]).collect() }
}

/// A rigid model whose triangles share equal corners.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Joined {
    mesh: Vec<[f32; 6]>,
    uv: Vec<[f32; 2]>,
    uv1: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Runs of `indices`. Empty for a model without materials.
    sections: Vec<(std::ops::Range<u32>, Option<u32>)>,
}
impl Joined {
    pub fn new(model: &Painted) -> Result<Self, &'static str> {
        let n = model.mesh.len();
        let painted = model.textured();
        if painted && model.uv.len() != n {
            return Err("expected one texture coordinate per vertex");
        }
        if !(model.uv1.is_empty() || model.uv1.len() == n) {
            return Err("expected one TEXCOORD_1 per vertex");
        }
        if !(model.normals.is_empty() || model.normals.len() == n) {
            return Err("expected one normal per vertex");
        }
        if u32::try_from(n).is_err() {
            return Err("the mesh is too large");
        }
        let mut out = Self::default();
        if painted {
            out.sections.clone_from(&model.sections);
        }
        let (uv, uv1): (&[[f32; 2]], &[[f32; 2]]) = if painted { (&model.uv, &model.uv1) } else { (&[], &[]) };
        let (indices, first) = equal_corners(n, corner(&model.mesh, uv, uv1, &model.normals));
        out.mesh = picked(&model.mesh, &first);
        out.uv = picked(uv, &first);
        out.uv1 = picked(uv1, &first);
        out.normals = picked(&model.normals, &first);
        out.indices = indices;
        Ok(out)
    }
    /// Three corners of its own for each triangle.
    fn loose(&self) -> Self {
        Self {
            mesh: picked(&self.mesh, &self.indices),
            uv: picked(&self.uv, &self.indices),
            uv1: picked(&self.uv1, &self.indices),
            normals: picked(&self.normals, &self.indices),
            indices: (0..self.indices.len() as u32).collect(),
            sections: self.sections.clone(),
        }
    }
    fn reduced(&self, with: &Reduced) -> Self {
        fn pick<T: Copy>(from: &[T], with: &Reduced) -> Vec<T> {
            if from.is_empty() { vec![] } else { with.vertices.iter().map(|v| from[v[1] as usize]).collect() }
        }
        Self {
            mesh: with.vertices.iter().map(|&[place, look]| {
                let ([x, y, z, ..], [.., r, g, b]) = (self.mesh[place as usize], self.mesh[look as usize]);
                [x, y, z, r, g, b]
            }).collect(),
            uv: pick(&self.uv, with),
            uv1: pick(&self.uv1, with),
            normals: pick(&self.normals, with),
            indices: with.indices.clone(),
            sections: if self.sections.is_empty() { vec![] } else {
                with.sections.iter().map(|(run, k)| (run.clone(), self.sections[*k as usize].1)).collect()
            },
        }
    }
}

type Steps = Vec<(Reduced, Measure)>;

/// Coarser and coarser versions, each with a quarter of the triangles before, or
/// half of them where a quarter would lose too much. `near` is the area and the
/// number of triangles of the model as it is drawn.
fn steps(figure: &Figure, near: (f32, usize), most: usize, smallest: usize) -> Steps {
    let mut out = vec![];
    let Ok(mut reducer) = Reducer::new(figure) else { return out };
    let size = longest(figure.places.iter().copied());
    let solid = Solid { places: figure.places, indices: figure.indices, sections: figure.sections };
    let ball = Ball::around(&solid);
    let mut before = near;
    for step in 0..most {
        if before.1 / 4 < smallest || before.0 <= 0. {
            break;
        }
        let heavy = step == 0 && near.1 > HEAVY;
        // As large as the model is when the version before gets too fine.
        let side = ball.side(size * (USUAL / spacing(before.0, before.1)).sqrt(), size);
        let original = Original::new(&solid, ball, side);
        let mut coarser = |triangles: usize| {
            let version = reducer.reduce(triangles);
            let places: Vec<Vec3> = version.vertices.iter().map(|v| figure.places[v[0] as usize]).collect();
            let now = (area(|i| places[i as usize], version.indices.iter().copied()), version.indices.len() / 3);
            (version, reducer.strayed(), places, now)
        };
        let fine = |version: &Reduced, places: &[Vec3]| {
            let sections: Vec<u32> = version.sections.iter().flat_map(|(run, k)| std::iter::repeat_n(*k, run.len() / 3)).collect();
            !version.indices.is_empty()
                && original.lost(&Solid { places, indices: &version.indices, sections: &sections }, LOST) <= LOST
        };
        // The quarter is made out of the half, which is looked at only if it is needed.
        let half = coarser(before.1 / 2);
        let quarter = coarser(before.1 / 4);
        let mut keep = |version: Reduced, stray: f32, before: (f32, usize)| {
            out.push((version, Measure { spacing: spacing(before.0, before.1), stray, heavy, size }));
        };
        if quarter.3.1 * 2 <= before.1 && fine(&quarter.0, &quarter.2) {
            keep(quarter.0, quarter.1, before);
            before = quarter.3;
            continue;
        }
        if half.3.1 * 3 <= before.1 * 2 && fine(&half.0, &half.2) {
            keep(half.0, half.1, before);
            before = half.3;
        }
        if heavy && quarter.3.1 > 0 && quarter.3.1 * 3 <= before.1 * 2 {
            keep(quarter.0, f32::INFINITY, before);
        }
        break;
    }
    out
}

/// Coarser versions are kept here from one start to the next, if the game has a
/// folder for such things.
static STORE: RwLock<Option<Arc<Store>>> = RwLock::new(None);
/// Keep the coarser versions of models in `dir` and read them from there at the
/// next start, or no longer. Call it once, before anything loads. They take a few
/// megabytes for a zone and never more than 32.
pub fn keep_versions(dir: Option<PathBuf>) {
    *STORE.write().unwrap() = dir.map(|dir| Arc::new(Store::new(dir, 32 << 20)));
}
/// Folders with versions made in advance, such as a game brings with its models.
static BROUGHT: RwLock<Vec<PathBuf>> = RwLock::new(vec![]);
/// Look for the versions of models in these folders first. Nothing is written there.
/// Fill one by loading a place with an empty folder set in `keep_versions`, and copy
/// what is in it. A model that has changed since is not found and gets its own anew.
pub fn bring_versions(dirs: Vec<PathBuf>) {
    *BROUGHT.write().unwrap() = dirs;
}
/// Raise the number with every change to what `steps`, `Reducer` or the choice of
/// their triangles make of the same model.
const METHOD: &str = "gamewright.lighter.v3";

/// The versions of these `parts`, from the disk if they are there. The model has
/// so many corners, sections and triangles.
fn kept(parts: &[(&str, &[u8])], corners: usize, sections: usize, triangles: usize, make: impl Fn() -> Steps) -> Steps {
    let (store, brought) = (STORE.read().unwrap().clone(), BROUGHT.read().unwrap().clone());
    if store.is_none() && brought.is_empty() {
        return make();
    }
    let mut recipe = Recipe::new(METHOD);
    if parts.iter().any(|(name, bytes)| recipe.add(*name, bytes).is_err()) {
        return make();
    }
    let most = 4096 + 48 * (triangles + sections);
    for dir in &brought {
        let there = cache::bounded_with_writes(dir, &recipe, most, false, || Err("not there".into()));
        if let Some(steps) = there.ok().and_then(|(bytes, _)| decode(&bytes, corners, sections)) {
            return steps;
        }
    }
    let Some(store) = store else { return make() };
    let mut fresh = None;
    let read = store.bounded(&recipe, most, || {
        let made = make();
        let bytes = encode(&made);
        fresh = Some(made);
        Ok(bytes)
    });
    match fresh {
        Some(made) => made,
        None => read.ok().and_then(|(bytes, _)| decode(&bytes, corners, sections)).unwrap_or_else(make),
    }
}
fn encode(steps: &Steps) -> Vec<u8> {
    let mut out: Vec<u32> = vec![steps.len() as u32];
    for (version, m) in steps {
        out.extend([m.spacing.to_bits(), m.stray.to_bits(), m.size.to_bits(), u32::from(m.heavy)]);
        out.extend([version.vertices.len(), version.indices.len(), version.sections.len()].map(|n| n as u32));
        out.extend(version.vertices.iter().flatten());
        out.extend(&version.indices);
        out.extend(version.sections.iter().flat_map(|(run, k)| [run.start, run.end, *k]));
    }
    out.iter().flat_map(|v| v.to_le_bytes()).collect()
}
/// None if it does not fit the model.
fn decode(bytes: &[u8], corners: usize, sections: usize) -> Option<Steps> {
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut words = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let count = words.next()?;
    let mut out = vec![];
    for _ in 0..count {
        let mut number = || words.next().map(f32::from_bits).filter(|v| *v >= 0.);
        let (spacing, stray, size) = (number()?, number()?, number()?);
        let measure = Measure { spacing, stray, size, heavy: words.next()? != 0 };
        let (vertices, indices, runs) = (words.next()? as usize, words.next()? as usize, words.next()? as usize);
        if [vertices, indices, runs].iter().any(|n| *n > words.len()) || !indices.is_multiple_of(3) {
            return None;
        }
        let mut version = Reduced::default();
        for _ in 0..vertices {
            version.vertices.push([words.next()?, words.next()?]);
        }
        for _ in 0..indices {
            version.indices.push(words.next()?);
        }
        let mut end = 0;
        for _ in 0..runs {
            let (run, k) = (words.next()?..words.next()?, words.next()?);
            if run.start != end || run.end < run.start || !run.end.is_multiple_of(3) || k as usize >= sections.max(1) {
                return None;
            }
            end = run.end;
            version.sections.push((run, k));
        }
        if end as usize != indices || version.indices.iter().any(|i| *i as usize >= vertices)
            || version.vertices.iter().flatten().any(|i| *i as usize >= corners) {
            return None;
        }
        out.push((version, measure));
    }
    words.next().is_none().then_some(out)
}

fn section_of<T>(sections: &[(std::ops::Range<u32>, T)], triangles: usize) -> Vec<u32> {
    let mut out = vec![0; triangles];
    for (k, (run, _)) in sections.iter().enumerate() {
        let end = (run.end as usize / 3).min(triangles);
        out[(run.start as usize / 3).min(end)..end].fill(k as u32);
    }
    out
}

/// A coarser version of a rigid model.
pub(crate) struct Lighter {
    pub mesh: Joined,
    pub measure: Measure,
}
/// Up to three coarser versions of a model. None for one that is light already.
/// It takes a while: do it on a worker. `placed` is how many of them a place has.
pub(crate) fn lighter(model: &Painted, placed: usize) -> Vec<Lighter> {
    let triangles = model.mesh.len() / 3;
    if triangles < if triangles * placed >= MANY { LEAST_OF_MANY } else { LEAST } {
        return vec![];
    }
    let Ok(near) = Joined::new(model) else { return vec![] };
    let places: Vec<Vec3> = near.mesh.iter().map(|v| Vec3::from_slice(v)).collect();
    let colours: Vec<Vec3> = near.mesh.iter().map(|v| Vec3::from_slice(&v[3..])).collect();
    let whole = area(|i| places[i as usize], near.indices.iter().copied());
    let sections = section_of(&near.sections, triangles);
    // Leaves drawn on cards go with their cards, whatever the shape says.
    let cards = near.sections.iter().filter_map(|(_, m)| model.materials.get((*m)? as usize))
        .any(|m| m.cutoff.is_some() || m.blend);
    if cards && triangles <= HEAVY {
        return vec![];
    }
    let holes = [u8::from(cards)];
    let parts: [(&str, &[u8]); 4] = [("corners", bytemuck::cast_slice(&near.mesh)), ("triangles", bytemuck::cast_slice(&near.indices)),
        ("sections", bytemuck::cast_slice(&sections)), ("cards", &holes)];
    kept(&parts, places.len(), near.sections.len(), triangles, || {
        let all = Solid { places: &places, indices: &near.indices, sections: &sections };
        // Faces between two stones or inside a stack are never seen. A card hides
        // nothing, since it has holes.
        let seen = if cards { vec![true; triangles] } else { from_outside(&all, Ball::around(&all)) };
        let shown = |k: &usize| seen[*k];
        let indices: Vec<u32> = (0..triangles).filter(shown).flat_map(|k| near.indices[k * 3..k * 3 + 3].iter().copied()).collect();
        let sections: Vec<u32> = (0..triangles).filter(shown).map(|k| sections[k]).collect();
        let figure = Figure { places: &places, colours: &colours, indices: &indices, sections: &sections };
        steps(&figure, (whole, triangles), if cards { 1 } else { 3 }, 60)
    }).into_iter()
        .filter(|(_, m)| !cards || m.heavy)
        .map(|(version, mut measure)| {
            if cards { measure.stray = f32::INFINITY; }
            Lighter { mesh: near.reduced(&version), measure }
        })
        .collect()
}
/// What a rigid model needs besides its triangles, made ahead of its upload on a helper
/// thread: `Versions::of(&model)` there, then `Batch::rigid_with` beside the renderer.
/// The default is nothing. The model is then drawn as loose triangles, which looks the
/// same and takes no time to prepare, for a model that comes while a game is played.
#[derive(Default)]
pub struct Versions {
    joined: Option<Joined>,
    coarser: Vec<Lighter>,
}
impl Versions {
    pub fn of(model: &Painted) -> Self {
        Self::of_many(model, 1)
    }
    /// For a model that stands in a place so many times: a light one is worth
    /// versions too if there are enough of it.
    pub fn of_many(model: &Painted, placed: usize) -> Self {
        let coarser = if cheaper::on("versions") { lighter(model, placed) } else { vec![] };
        Self { coarser, ..Self::corners(model) }
    }
    /// Its shared corners alone, for a model with stand-ins of its own.
    pub fn corners(model: &Painted) -> Self {
        // The upload reports what is wrong with a model that cannot be joined.
        Self { joined: if share() { Joined::new(model).ok() } else { None }, coarser: vec![] }
    }
}
/// A coarser version of a figure with bones, for the same skeleton and surfaces.
pub(crate) struct LighterSkin {
    pub skin: Skin,
    pub measure: Measure,
}
/// Up to two coarser versions of a figure. Every version is posed for itself, so
/// there are fewer than of a rigid model.
pub(crate) fn lighter_skins(skin: &Skin) -> Vec<LighterSkin> {
    let triangles = skin.indices.len() / 3;
    if triangles < LEAST {
        return vec![];
    }
    let places: Vec<Vec3> = skin.vertices.iter().map(|v| Vec3::from_slice(&v[0])).collect();
    let colours: Vec<Vec3> = skin.vertices.iter().map(|v| Vec3::from_slice(&v[1])).collect();
    let size = longest(places.iter().copied());
    if !size.is_finite() || size <= 0. {
        return vec![];
    }
    let sections = section_of(&skin.sections, triangles);
    let whole = area(|i| places[i as usize], skin.indices.iter().copied());
    let parts: [(&str, &[u8]); 3] = [("figure", bytemuck::cast_slice(&skin.vertices)), ("triangles", bytemuck::cast_slice(&skin.indices)),
        ("sections", bytemuck::cast_slice(&sections))];
    kept(&parts, places.len(), skin.sections.len(), triangles, || {
        let (indices, sections) = without_linings(skin, &places, &sections, size / 120.);
        let figure = Figure { places: &places, colours: &colours, indices: &indices, sections: &sections };
        steps(&figure, (whole, triangles), 2, 150)
    }).into_iter()
        .map(|(version, measure)| LighterSkin { skin: skin.reduced(&version), measure })
        .collect()
}

impl Batch {
    /// A rigid model with its own materials, shaded by its normals where it was
    /// authored rounded. Its triangles share equal corners, which costs far less
    /// than `painted` and looks the same. With the switch `versions`, coarser ones take
    /// over where the triangles would get smaller than `Landscape::triangle_pixels`.
    /// All that takes a while, so load models before play.
    pub fn rigid(r: &Renderer, model: &Painted) -> anyhow::Result<Self> {
        Self::rigid_with(r, model, &Versions::of(model), None)
    }
    /// As `rigid`, without coarser versions.
    pub fn rigid_alone(r: &Renderer, model: &Painted) -> anyhow::Result<Self> {
        Self::rigid_with(r, model, &Versions::corners(model), None)
    }
    /// As `rigid`, with what a helper thread has made. Counts the materials as
    /// their images are decoded and uploaded.
    pub fn rigid_with(
        r: &Renderer, model: &Painted, versions: &Versions, progress: Option<&crate::waiting::Progress>,
    ) -> anyhow::Result<Self> {
        if let Some(p) = progress { p.step("Loading model textures"); }
        let surfaces = if model.textured() { Self::surfaces(r, model, &[], progress)? } else { vec![] };
        Self::versioned(r, model, versions.joined.as_ref(), &surfaces, &versions.coarser)
    }
    pub(crate) fn rigid_versions(
        r: &Renderer, model: &Painted, joined: Option<&Joined>, lay: &[crate::paint::Lay], lighter: &[Lighter],
        progress: Option<&crate::waiting::Progress>,
    ) -> anyhow::Result<Self> {
        let surfaces = if model.textured() { Self::surfaces(r, model, lay, progress)? } else { vec![] };
        Self::versioned(r, model, Self::shared(model, joined)?.as_deref(), &surfaces, lighter)
    }
    /// A heavy model without versions of its own, with one of a quarter of its triangles below
    /// 48 pixels across. None for one that is light, has a surface from its plan or gets no lighter.
    /// `joined` is the model with shared corners, if another thread has made it.
    pub(crate) fn rigid_prop(r: &Renderer, model: &Painted, joined: Option<&Joined>, laid: bool) -> Option<Self> {
        let far = Self::prop_mesh(model, laid)?;
        Self::rigid_reduced(r, model, joined, &far)
    }
    pub(crate) fn rigid_reduced(r: &Renderer, model: &Painted, joined: Option<&Joined>, far: &Painted) -> Option<Self> {
        let surfaces = if model.textured() { Self::surfaces(r, model, &[], None).ok()? } else { vec![] };
        let part = |m: &Painted, joined| Self::versioned(r, m, Self::shared(m, joined)?.as_deref(), &surfaces, &[]);
        Some(part(model, joined).ok()?.with_stand_in(part(far, None).ok()?, SMALL).fade_pixels(SMALL * 0.25))
    }
    fn shared<'a>(model: &Painted, joined: Option<&'a Joined>) -> anyhow::Result<Option<Cow<'a, Joined>>> {
        if !share() { return Ok(None); }
        Ok(Some(match joined {
            Some(joined) => Cow::Borrowed(joined),
            None => Cow::Owned(Joined::new(model).map_err(anyhow::Error::msg)?),
        }))
    }
    fn versioned(
        r: &Renderer, model: &Painted, near: Option<&Joined>, surfaces: &[crate::paint::Surface], lighter: &[Lighter],
    ) -> anyhow::Result<Self> {
        let radius = Self::radius(&model.mesh);
        let mut batch = match near {
            Some(near) => Self::joined(r, near, radius, surfaces)?,
            None => {
                let mut batch = Self::bounded(r, &model.mesh, radius);
                if model.textured() {
                    batch = batch
                        .paint_uvs(r, &model.uv, &model.uv1, &sections(&model.sections, surfaces)?)
                        .map_err(anyhow::Error::msg)?;
                }
                batch.smooth(r, &model.normals).map_err(anyhow::Error::msg)?
            }
        };
        for l in lighter {
            let below = if l.measure.heavy { SMALL } else { 0. };
            batch = batch.with_version(Self::joined(r, &l.mesh, radius, surfaces)?, below, below * 0.25, l.measure);
        }
        Ok(batch)
    }
    fn joined(r: &Renderer, model: &Joined, radius: f32, surfaces: &[crate::paint::Surface]) -> anyhow::Result<Self> {
        if share() && r.paint.loose.get()
            && let Some(batch) = Self::loose(r, &model.mesh, &model.uv, &model.uv1, &model.normals, &model.indices,
                &sections(&model.sections, surfaces)?, radius) {
            return Ok(batch);
        }
        let loose;
        let model = if share() { model } else { loose = model.loose(); &loose };
        let mut batch = Self::bounded(r, &model.mesh, radius);
        if share() && !model.indices.is_empty() {
            batch = batch.sharing_corners(r, &model.indices);
        }
        if !model.sections.is_empty() {
            batch = batch
                .paint_uvs(r, &model.uv, &model.uv1, &sections(&model.sections, surfaces)?)
                .map_err(anyhow::Error::msg)?;
        }
        batch.smooth(r, &model.normals).map_err(anyhow::Error::msg)
    }
    /// A stand-in that takes over by `measure`, or below `below_pixels` across if
    /// that comes first.
    pub(crate) fn with_version(mut self, mut stand_in: Batch, below_pixels: f32, fade: f32, measure: Measure) -> Self {
        let Some(radius) = self.radius else { return self };
        stand_in.stand_ins.clear();
        self.stand_ins.push(StandIn { fade, batch: stand_in, below_pixels, handover: Some(measure.handover(radius)) });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball of `n` by `2n` faces in loose triangles, shaded round.
    fn ball(n: u32) -> Painted {
        let at = |i: u32, j: u32| {
            let (a, b) = (i as f32 / n as f32 * std::f32::consts::PI, (j % (2 * n)) as f32 / n as f32 * std::f32::consts::PI);
            let ring = if i == 0 || i == n { 0. } else { a.sin() };
            Vec3::new(ring * b.cos(), a.cos(), ring * b.sin())
        };
        let mut out = Painted::default();
        for i in 0..n {
            for j in 0..2 * n {
                let mut face = |c: [Vec3; 3]| if c[0] != c[1] && c[1] != c[2] && c[2] != c[0] {
                    out.mesh.extend(c.map(|p| [p.x, p.y, p.z, 0.5, 0.5, 0.5]));
                    out.normals.extend(c.map(|p| p.to_array()));
                };
                face([at(i, j), at(i, j + 1), at(i + 1, j)]);
                face([at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)]);
            }
        }
        out
    }

    #[test]
    fn joining_changes_no_corner() {
        let mut model = ball(12);
        let n = model.mesh.len();
        let joined = Joined::new(&model).unwrap();
        assert!(joined.mesh.len() * 5 < n, "{} of {n}", joined.mesh.len());
        assert_eq!(joined.loose().mesh, model.mesh);
        assert_eq!(joined.loose().normals, model.normals);
        // A seam in any stream keeps its corners apart.
        model.uv = (0..n).map(|i| [i as f32, 0.]).collect();
        model.sections = vec![(0..30, Some(0)), (30..n as u32, None)];
        let seams = Joined::new(&model).unwrap();
        assert_eq!((seams.mesh.len(), &seams.loose().uv), (n, &model.uv));
        assert_eq!(seams.sections, model.sections);
        model.normals.pop();
        assert!(Joined::new(&model).is_err());
    }

    /// Corners on a grid differ in few bits, and those are the high ones.
    #[test]
    fn corners_on_a_grid_spread_over_the_table() {
        use std::hash::{BuildHasher, BuildHasherDefault};
        let hasher = BuildHasherDefault::<Quick>::default();
        let (mut low, mut whole) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for i in 0..32_768_u32 {
            let mut corner: Corner = [0; 13];
            for (k, v) in [i % 32, i / 32 % 32, i / 1024].into_iter().enumerate() { corner[k] = (v as f32 * 0.5).to_bits(); }
            let h = hasher.hash_one(corner);
            low.insert(h & 0xffff);
            whole.insert(h);
        }
        assert_eq!(whole.len(), 32_768);
        // Chance alone fills some 25,800 of the 65,536 places.
        assert!(low.len() > 20_000, "{}", low.len());
    }

    #[test]
    fn versions_get_coarser_and_say_when() {
        assert!(lighter(&ball(8), 1).is_empty(), "light enough");
        assert!(!lighter(&ball(11), 25).is_empty() && lighter(&ball(11), 1).is_empty(), "one of many");
        let model = ball(40);
        let near = model.mesh.len() / 3;
        let versions = lighter(&model, 1);
        assert_eq!(versions.len(), 3);
        let mut before = near;
        for v in &versions {
            let n = v.mesh.indices.len() / 3;
            assert!(n * 3 < before && n * 5 > before, "{n} after {before}");
            assert_eq!(v.mesh.normals.len(), v.mesh.mesh.len());
            before = n;
        }
        assert!(versions.windows(2).all(|v| v[0].measure.stray <= v[1].measure.stray));
        // A ball of radius 1 shows 2 pi square metres, front and back.
        let first = versions[0].measure;
        assert!((first.spacing * near as f32 / std::f32::consts::TAU - 1.).abs() < 0.02);
        // Distances double from one version to the next, and grow with the picture.
        let from: Vec<f32> = versions.iter().map(|v| v.measure.from(800., 1., 8_f32.sqrt())).collect();
        assert!(from.windows(2).all(|d| (1.7..2.4).contains(&(d[1] / d[0]))), "{from:?}");
        assert!((first.from(1600., 1., 8_f32.sqrt()) / from[0] - 2.).abs() < 1e-3);
        // With the measure off only the old rule is left: 48 pixels.
        assert_eq!(first.from(800., 1., 0.), 2. * 800. / 48.);
        assert_eq!(versions[1].measure.from(800., 1., 0.), f32::INFINITY);
    }

    #[test]
    fn grass_does_not_vanish_early() {
        // Blades 4 mm wide. Fewer triangles can only mean fewer blades.
        let mut model = Painted::default();
        for i in 0..700 {
            let p = Vec3::new((i % 30) as f32 * 0.03, 0., (i / 30) as f32 * 0.03);
            for q in [Vec3::ZERO, Vec3::X * 0.004, Vec3::Y * 0.3] {
                let q = p + q;
                model.mesh.push([q.x, q.y, q.z, 0.1, 0.3, 0.1]);
            }
        }
        assert!(lighter(&model, 1).is_empty());
    }

    #[test]
    fn a_heavy_model_without_versions_keeps_the_one_it_always_had() -> anyhow::Result<()> {
        let r = Renderer::headless()?;
        let face = [[0.; 6], [1., 0., 0., 1., 1., 1.], [0., 1., 0., 1., 1., 1.]];
        let mut model = Painted { mesh: face.repeat(2000), ..Default::default() };
        assert!(Batch::rigid_prop(&r, &model, None, false).is_none());
        model.mesh.extend(face);
        assert!(Batch::rigid_prop(&r, &model, None, true).is_none());
        let reduced = Batch::rigid_prop(&r, &model, None, false).unwrap();
        assert_eq!(reduced.stand_ins[0].batch.count, 3);
        // Whatever is asked of a triangle, it comes below 48 pixels.
        for root in [0., 8_f32.sqrt(), 20.] {
            assert_eq!(borders(&reduced.stand_ins, root, 1.).collect::<Vec<_>>(), [(48., 12.)]);
        }
        model.mesh.fill([0.; 6]);
        assert!(Batch::rigid_prop(&r, &model, None, false).is_none());
        Ok(())
    }

    /// Boxes of twelve triangles side by side and on top of each other.
    fn stack() -> Painted {
        let mut model = Painted::default();
        for i in 0..100 {
            let at = Vec3::new((i % 5) as f32, (i / 5 % 5) as f32, (i / 25) as f32);
            for (n, u, v) in [(Vec3::X, Vec3::Y, Vec3::Z), (Vec3::Y, Vec3::Z, Vec3::X), (Vec3::Z, Vec3::X, Vec3::Y)] {
                for from in [at, at + n] {
                    model.mesh.extend([Vec3::ZERO, u, u + v, Vec3::ZERO, u + v, v].map(|p| {
                        let p = from + p;
                        [p.x, p.y, p.z, 0.4, 0.3, 0.2]
                    }));
                }
            }
        }
        model
    }

    #[test]
    fn a_stack_of_boxes_gets_lighter_without_getting_smaller() {
        let versions = lighter(&stack(), 1);
        assert!(!versions.is_empty());
        for v in &versions {
            let (lo, hi) = v.mesh.mesh.iter().map(|v| Vec3::from_slice(v))
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
            assert_eq!((lo, hi), (Vec3::ZERO, Vec3::new(5., 5., 4.)));
        }
    }

    #[test]
    fn versions_come_back_from_the_disk_as_they_were() {
        let model = Joined::new(&ball(24)).unwrap();
        let places: Vec<Vec3> = model.mesh.iter().map(|v| Vec3::from_slice(v)).collect();
        let sections = vec![0; model.indices.len() / 3];
        let figure = Figure { places: &places, colours: &places, indices: &model.indices, sections: &sections };
        let made = steps(&figure, (std::f32::consts::TAU * 2., sections.len()), 3, 60);
        assert!(!made.is_empty());
        let bytes = encode(&made);
        assert_eq!(decode(&bytes, places.len(), 0).unwrap(), made);
        assert!(decode(&encode(&vec![]), 0, 0).unwrap().is_empty());
        // Not for a model with fewer corners, nor cut short, nor with a rest.
        assert!(decode(&bytes, 10, 0).is_none());
        assert!(decode(&bytes[..bytes.len() - 4], places.len(), 0).is_none());
        assert!(decode(&[&bytes[..], &[0; 4]].concat(), places.len(), 0).is_none());
    }

    #[test]
    fn stand_ins_change_in_order_and_keep_what_they_were_given() -> anyhow::Result<()> {
        let r = Renderer::headless()?;
        let model = ball(40);
        let batch = Batch::rigid_with(&r, &model, &Versions { joined: None, coarser: lighter(&model, 1) }, None)?;
        let all: Vec<_> = borders(&batch.stand_ins, 8_f32.sqrt(), f32::INFINITY).collect();
        assert_eq!(all.len(), 3);
        // One is gone before the next starts to come.
        assert!(all.windows(2).all(|b| b[1].0 <= b[0].0 - b[0].1), "{all:?}");
        // A ball is as long as its sphere. It stays whole while it is longer than this.
        let most = all[0].0 * 0.5;
        let kept: Vec<_> = borders(&batch.stand_ins, 8_f32.sqrt(), most).collect();
        assert!((kept[0].0 - most).abs() < 0.01 * most, "{kept:?}");
        assert!(kept.windows(2).all(|b| b[1].0 <= b[0].0 - b[0].1), "{kept:?}");
        let old: Vec<_> = borders(&batch.stand_ins, 0., f32::INFINITY).collect();
        assert_eq!(old, [(48., 12.), (0., 0.), (0., 0.)]);
        let given = Batch::new(&r, &ball(4).mesh).with_stand_in(Batch::new(&r, &ball(2).mesh), 60.).fade_pixels(9.);
        assert_eq!(borders(&given.stand_ins, 8_f32.sqrt(), 1.).collect::<Vec<_>>(), [(60., 9.)]);
        // Nothing prepared draws loose triangles, prepared corners are shared.
        assert!(!Batch::rigid_with(&r, &model, &Versions::default(), None)?.joined);
        assert_eq!(Batch::rigid_alone(&r, &model)?.joined, share());
        Ok(())
    }
}
