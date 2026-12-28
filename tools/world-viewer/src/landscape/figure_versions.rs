//! Simpler versions of an animated figure, made during skin import. The
//! loading worker already owns the geometry. Finish reduction there so a
//! newly visible figure gets the right mesh on its very first pose.
use super::*;
use gw_assets::skin::{Skin, reduce::{Figure, Reduced, Reducer}};
use super::FastMap as HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};

/// A version is drawn while the figure is lower than this many pixels, with at
/// most this many triangles, and with its own surfaces or one plain one.
struct Rule {
    below_pixels: f32,
    triangles: usize,
    surfaces: bool,
}
const RULES: [Rule; 4] = [
    Rule { below_pixels: 135., triangles: 12_000, surfaces: true },
    Rule { below_pixels: 90., triangles: 2_000, surfaces: false },
    Rule { below_pixels: 40., triangles: 800, surfaces: false },
    Rule { below_pixels: 16., triangles: 100, surfaces: false },
];
/// From this border on every triangle has one colour, taken from what covers it
/// on the full figure. Above it the corners keep their own.
const PAINTED_BELOW: f32 = 40.;
/// Seconds in which one version gives way to the next.
pub(super) const CHANGE: f32 = 0.25;
/// Share of a border a figure must pass before it changes back.
pub(super) const HOLD: f32 = 0.05;

/// One version, ready to be copied to the graphics card.
#[cfg_attr(feature = "import-cache", derive(serde::Serialize, serde::Deserialize))]
struct Version {
    below_pixels: f32,
    vertices: Vec<[[f32; 4]; 5]>,
    indices: Vec<u32>,
    uvs: Vec<[f32; 2]>,
    uv1: Vec<[f32; 2]>,
    /// Empty for one plain surface.
    sections: Vec<(std::ops::Range<u32>, Option<u32>)>,
}
impl Version {
    fn upload(&self, r: &Renderer, surfaces: &[crate::paint::Surface]) -> Option<Ready> {
        let (n, count) = (self.vertices.len() as u32, self.indices.len() as u32);
        let painted = if self.sections.is_empty() {
            crate::paint::Painted::plain(r, n, count)
        } else {
            let runs = sections(&self.sections, surfaces).ok()?;
            crate::paint::Painted::new(r, n, count, &self.uvs, &self.uv1, &runs).ok()?
        };
        Some(Ready { below_pixels: self.below_pixels, bind: BindPose::raw(r, &self.vertices, &self.indices, None), painted })
    }
}
#[cfg_attr(feature = "import-cache", derive(serde::Serialize, serde::Deserialize))]
struct Made {
    /// The longest side of the figure at rest, in metres.
    size: f32,
    versions: Vec<Version>,
    /// Filled in the same upload as the skin. None if it could not be used.
    #[cfg_attr(feature = "import-cache", serde(skip))]
    ready: Vec<OnceLock<Option<Ready>>>,
}
struct Ready {
    below_pixels: f32,
    bind: BindPose,
    painted: crate::paint::Painted,
}
/// The versions of one mesh. Concurrent imports share the reduction.
#[derive(Default)]
pub(super) struct Versions {
    made: OnceLock<Option<Made>>,
    surfaces: Mutex<Vec<crate::paint::Surface>>,
}
/// What one figure draws of them.
pub(super) struct Drawn {
    pub(super) size: f32,
    pub(super) stand_ins: Vec<StandIn>,
    pub(super) animators: Vec<Animator>,
}

// Imports run on short-lived asset threads. Different outfits can still
// share the tiny colour images for the garments they have in common.
static TILES: LazyLock<Tiles> = LazyLock::new(Tiles::default);

/// The figures alive now, by their mesh and surfaces.
static KNOWN: LazyLock<Mutex<HashMap<u64, Weak<Versions>>>> = LazyLock::new(Mutex::default);

/// Tells meshes apart. A dressed hero has some 10 MB, so read eight bytes at a time.
fn key(skin: &Skin) -> u64 {
    let mut h = 0x9e37_79b9_7f4a_7c15_u64;
    let mut add = |bytes: &[u8]| {
        let mix = |h: u64, v: u64| (h.rotate_left(23) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        h = mix(h, bytes.len() as u64);
        let mut words = bytes.chunks_exact(8);
        for w in &mut words {
            h = mix(h, u64::from_le_bytes(w.try_into().unwrap()));
        }
        for &b in words.remainder() {
            h = mix(h, u64::from(b));
        }
    };
    add(bytemuck::cast_slice(&skin.vertices));
    add(bytemuck::cast_slice(&skin.indices));
    add(bytemuck::cast_slice(&skin.uvs));
    add(bytemuck::cast_slice(&skin.uv1));
    add(format!("{:?}{:?}", skin.sections, skin.materials).as_bytes());
    for t in &skin.textures {
        add(&t.bytes);
        add(format!("{:?}", t.wrap).as_bytes());
    }
    h ^ h >> 32
}

/// Keep only the CPU meshes. Bind groups, material surfaces and pose uploads
/// belong to the current device. Version the recipe with the reduction rules.
#[cfg(feature = "import-cache")]
fn stored(skin: &Skin, dir: &std::path::Path) -> Result<Made, String> {
    use gw_assets::{cache, fingerprint::Recipe};
    let mut recipe = Recipe::new("gamewright.figure-versions.v1");
    recipe.add("vertices", bytemuck::cast_slice(&skin.vertices))?;
    recipe.add("indices", bytemuck::cast_slice(&skin.indices))?;
    recipe.add("uv", bytemuck::cast_slice(&skin.uvs))?;
    recipe.add("uv1", bytemuck::cast_slice(&skin.uv1))?;
    recipe.add("sections", format!("{:?}", skin.sections).as_bytes())?;
    recipe.add("materials", format!("{:?}", skin.materials).as_bytes())?;
    for (i, t) in skin.textures.iter().enumerate() {
        recipe.add(format!("texture-{i}-{:?}", t.wrap), &t.bytes)?;
    }
    // A reduced triangle can have three independent corners and a section.
    let budget = RULES.iter().map(|r| r.triangles * (3 * (80 + 16 + 4) + 16)).sum::<usize>() + 4096;
    let mut made = cache::imported(&dir.join("figures"), &recipe, budget, || make(skin, &TILES))?;
    made.ready.resize_with(made.versions.len(), OnceLock::new);
    Ok(made)
}

impl Versions {
    /// Share the versions of a figure with the same mesh, or ask for them. No
    /// versions of `skin` if it is simple enough already.
    pub(super) fn of(skin: &Skin) -> Option<Arc<Self>> {
        Self::cached(skin, None)
    }
    pub(super) fn cached(skin: &Skin, dir: Option<&std::path::Path>) -> Option<Arc<Self>> {
        let simple = skin.indices.len() / 3 <= RULES[2].triangles * 3 / 2 && skin.sections.len() <= 1;
        if simple || std::env::var_os("GW_FIGURE_VERSIONS").is_some_and(|v| v == "0") {
            return None;
        }
        let key = key(skin);
        let versions = {
            let mut known = KNOWN.lock().unwrap();
            if let Some(v) = known.get(&key).and_then(Weak::upgrade) {
                v
            } else {
                known.retain(|_, v| v.strong_count() > 0);
                let v = Arc::new(Self::default());
                known.insert(key, Arc::downgrade(&v));
                v
            }
        };
        let made = versions.made.get_or_init(|| {
            let build = || {
                #[cfg(feature = "import-cache")]
                if let Some(dir) = dir { return stored(skin, dir); }
                #[cfg(not(feature = "import-cache"))]
                let _ = dir;
                make(skin, &TILES)
            };
            match build() {
                Ok(made) => Some(made),
                Err(e) => {
                    eprintln!("No simpler versions of a figure: {e}");
                    None
                }
            }
        });
        if made.as_ref().is_none_or(|m| m.versions.is_empty()) { return None; }
        Some(versions)
    }
    pub(super) fn painted_with(&self, surfaces: &[crate::paint::Surface]) {
        *self.surfaces.lock().unwrap() = surfaces.to_vec();
    }
    /// One piece for SkinUpload. The small meshes share their bind data and
    /// textures across every actor wearing this outfit.
    pub(super) fn upload_next(&self, r: &Renderer) -> bool {
        let Some(Some(made)) = self.made.get() else { return false };
        let Some((v, slot)) = made.versions.iter().zip(&made.ready).find(|(_, slot)| slot.get().is_none())
            else { return false };
        slot.get_or_init(|| v.upload(r, &self.surfaces.lock().unwrap()));
        true
    }

    pub(super) fn draw(&self, r: &Renderer, joints: usize, pose: Option<&Arc<skin_bounds::Pose>>) -> Option<Drawn> {
        let made = self.made.get()?.as_ref()?;
        let (mut stand_ins, mut animators) = (vec![], vec![]);
        for v in made.ready.iter().filter_map(|slot| slot.get()?.as_ref()) {
            let (animator, mut batch) = Animator::posed_by(r, joints, &v.bind, true, None);
            batch.pose = pose.cloned();
            batch.painted = Some(v.painted.clone());
            animators.push(animator);
            stand_ins.push(StandIn {
                fade: 0.,
                batch,
                below_pixels: v.below_pixels,
                handover: None,
            });
        }
        Some(Drawn { size: made.size, stand_ins, animators })
    }
}

/// Images shrunk far enough to give the colour of a patch, not of a thread.
type Tile = OnceLock<Option<Arc<image::RgbaImage>>>;
#[derive(Default)]
struct Tiles(Mutex<HashMap<u64, Arc<Tile>>>);
impl Tiles {
    fn get(&self, texture: &gw_assets::Texture) -> Option<Arc<image::RgbaImage>> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        texture.bytes.hash(&mut h);
        let tile = self.0.lock().unwrap().entry(h.finish()).or_default().clone();
        tile.get_or_init(|| {
            let image = crate::paint::Paint::decode(&texture.bytes).ok()?;
            let side = |n: u32| n.clamp(1, 64);
            Some(Arc::new(image::imageops::thumbnail(&image, side(image.width()), side(image.height()))))
        }).clone()
    }
}
fn linear(v: u8) -> f32 {
    static TABLE: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }));
    TABLE[v as usize]
}
fn texel(image: &image::RgbaImage, wrap: [gw_assets::Wrap; 2], uv: [f32; 2]) -> [u8; 4] {
    let at = |v: f32, wrap: gw_assets::Wrap, n: u32| {
        let v = match wrap {
            gw_assets::Wrap::Repeat => v.rem_euclid(1.),
            gw_assets::Wrap::Mirror => 1. - (v.rem_euclid(2.) - 1.).abs(),
            gw_assets::Wrap::Clamp => v.clamp(0., 1.),
        };
        ((v * n as f32) as u32).min(n - 1)
    };
    image.get_pixel(at(uv[0], wrap[0], image.width()), at(uv[1], wrap[1], image.height())).0
}

/// The figure's colour from afar at every vertex, and its cover there: what
/// its images, glow and see-through parts come to.
fn seen_from_afar(skin: &Skin, tiles: &Tiles) -> (Vec<Vec3>, Vec<f32>) {
    let mut colours: Vec<Vec3> = skin.vertices.iter().map(|v| Vec3::from_slice(&v[1])).collect();
    let mut cover = vec![1.; colours.len()];
    let mut done = vec![false; colours.len()];
    for (run, material) in &skin.sections {
        let Some(m) = material.and_then(|m| skin.materials.get(m as usize)) else { continue };
        let image = |id: Option<u32>| {
            let texture = skin.textures.get(id? as usize)?;
            Some((tiles.get(texture)?, texture.wrap))
        };
        let (base, overlay, glow) = (image(m.base), image(m.overlay), image(m.glow));
        for &i in &skin.indices[run.start as usize..run.end as usize] {
            let i = i as usize;
            if std::mem::replace(&mut done[i], true) {
                continue;
            }
            let uv = skin.uvs.get(i).copied().unwrap_or_default();
            if let Some((image, wrap)) = &base {
                let [r, g, b, a] = texel(image, *wrap, uv);
                colours[i] *= Vec3::new(linear(r), linear(g), linear(b));
                if m.cutoff.is_some() || m.blend {
                    cover[i] = f32::from(a) / 255.;
                }
            }
            if m.blend {
                cover[i] *= m.alpha;
            }
            if let Some((image, wrap)) = &overlay {
                let [r, g, b, _] = texel(image, *wrap, skin.uv1.get(i).copied().unwrap_or(uv));
                colours[i] = (colours[i] * 2. * Vec3::new(linear(r), linear(g), linear(b))).min(Vec3::ONE);
            }
            let light = Vec3::from(m.glow_color);
            if light != Vec3::ZERO {
                let [r, g, b, _] = glow.as_ref().map_or([255; 4], |(image, wrap)| texel(image, *wrap, uv));
                colours[i] = (colours[i] + light * Vec3::new(linear(r), linear(g), linear(b))).min(Vec3::ONE);
            }
        }
    }
    (colours, cover)
}

/// The triangles without the insides of cloth. Clothes are modelled with a
/// lining a few millimetres behind the outside. Two sheets that lose triangles
/// each on their own cross each other, and the lining shows in dark patches.
/// Both sides of a triangle are drawn, so the outside alone is enough.
pub(super) fn without_linings(skin: &Skin, places: &[Vec3], sections: &[u32], thick: f32) -> (Vec<u32>, Vec<u32>) {
    // The middle of what each joint moves tells in from out.
    let main = |i: u32| {
        let v = &skin.vertices[i as usize];
        let k = (0..4).max_by(|a, b| v[3][*a].total_cmp(&v[3][*b])).unwrap_or(0);
        v[2][k] as u32
    };
    let mut middles: HashMap<u32, (Vec3, f32)> = HashMap::default();
    for (i, p) in places.iter().enumerate() {
        let m = middles.entry(main(i as u32)).or_default();
        *m = (m.0 + *p, m.1 + 1.);
    }
    let cell = |p: Vec3| (p / thick).floor().as_ivec3();
    let mut grid: HashMap<glam::IVec3, Vec<(Vec3, Vec3)>> = HashMap::default();
    let faces: Vec<_> = skin.indices.chunks_exact(3).map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| places[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        let middle = (a + b + c) / 3.;
        if n != Vec3::ZERO {
            for p in [middle, a, b, c] {
                grid.entry(cell(p)).or_default().push((p, n));
            }
        }
        (middle, n)
    }).collect();
    let lining = |t: &[u32], (p, n): (Vec3, Vec3)| {
        let (sum, count) = middles[&main(t[0])];
        if (p - sum / count).dot(n) >= 0. {
            return false;
        }
        let at = cell(p);
        (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| {
            grid.get(&(at + glam::IVec3::new(x, y, z))).is_some_and(|near| near.iter().any(|(q, m)| {
                m.dot(n) < -0.5 && (*q - p).dot(n) < 0. && q.distance_squared(p) < thick * thick
            }))
        })))
    };
    let mut out = (vec![], vec![]);
    for ((t, face), section) in skin.indices.chunks_exact(3).zip(faces).zip(sections) {
        if face.1 != Vec3::ZERO && !lining(t, face) {
            out.0.extend_from_slice(t);
            out.1.push(*section);
        }
    }
    out
}

fn make(skin: &Skin, tiles: &Tiles) -> Result<Made, String> {
    let places: Vec<Vec3> = skin.vertices.iter().map(|v| Vec3::from_slice(&v[0])).collect();
    let (colours, cover) = seen_from_afar(skin, tiles);
    // Hidden triangles have their corners in one place and fall out here.
    let mut section = vec![u32::MAX; skin.indices.len() / 3];
    for (k, (run, _)) in skin.sections.iter().enumerate() {
        section[run.start as usize / 3..run.end as usize / 3].fill(k as u32);
    }
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for t in skin.indices.chunks_exact(3).filter(|t| t[0] != t[1]) {
        for &i in t {
            lo = lo.min(places[i as usize]);
            hi = hi.max(places[i as usize]);
        }
    }
    let (indices, section) = without_linings(skin, &places, &section, (hi - lo).max_element() / 120.);
    let mut made = Made { size: (hi - lo).max_element(), versions: vec![], ready: vec![] };
    if !made.size.is_finite() || made.size <= 0. {
        return Err("it has no size".into());
    }
    let mut before = indices.len() / 3;
    let textured = skin_is_textured(skin);
    if textured && before * 2 > RULES[0].triangles * 3 {
        let figure = Figure { places: &places, colours: &colours, indices: &indices, sections: &section };
        let out = Reducer::new(&figure)?.reduce(RULES[0].triangles);
        before = out.indices.len() / 3;
        made.versions.push(version(skin, &RULES[0], out, None));
    }
    // From here on one surface: the seams between materials no longer count.
    let whole = |i: &u32| cover[*i as usize];
    let solid: Vec<u32> = indices.chunks_exact(3)
        .filter(|t| t.iter().map(whole).sum::<f32>() >= 1.2)
        .flatten().copied().collect();
    let one = vec![0; solid.len() / 3];
    let mut reducer = Reducer::new(&Figure { places: &places, colours: &colours, indices: &solid, sections: &one })?;
    let mut outside = None;
    for rule in RULES.iter().filter(|r| !r.surfaces || !textured) {
        // Many surfaces cost more than their triangles: joining them is worth a
        // version even of a figure that is small already.
        let joins = skin.sections.len() > 1 && made.versions.iter().all(|v| !v.sections.is_empty());
        if before * 2 <= rule.triangles * 3 && !joins {
            continue;
        }
        let out = reducer.reduce(rule.triangles);
        if out.indices.is_empty() {
            break;
        }
        before = out.indices.len() / 3;
        let mut version = version(skin, rule, out, Some(&colours));
        if rule.below_pixels <= PAINTED_BELOW {
            outside.get_or_insert_with(|| Outside::new(&places, &colours, &solid, made.size / 40.)).paint(&mut version);
        }
        made.versions.push(version);
    }
    made.ready.resize_with(made.versions.len(), OnceLock::new);
    Ok(made)
}

/// The full figure as it is seen from outside. Few triangles cannot follow a
/// thin wrap or a belt: it sinks into the limb, or one white corner bleeds over
/// half a chest. Its colour is looked up here instead.
struct Outside<'a> {
    places: &'a [Vec3],
    colours: &'a [Vec3],
    indices: &'a [u32],
    /// How far from a coarse triangle its original is looked for.
    reach: f32,
    cells: HashMap<glam::IVec3, Vec<u32>>,
}
impl<'a> Outside<'a> {
    fn new(places: &'a [Vec3], colours: &'a [Vec3], indices: &'a [u32], reach: f32) -> Self {
        let mut this = Self { places, colours, indices, reach, cells: HashMap::default() };
        for (k, t) in indices.chunks_exact(3).enumerate() {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| places[i as usize]);
            let (lo, hi) = (this.cell(a.min(b).min(c)), this.cell(a.max(b).max(c)));
            for at in between(lo, hi) {
                this.cells.entry(at).or_default().push(k as u32);
            }
        }
        this
    }
    fn cell(&self, p: Vec3) -> glam::IVec3 {
        (p / self.reach).floor().as_ivec3()
    }
    /// The colour first met on the way in from `reach` above `p`.
    fn seen(&self, p: Vec3, n: Vec3) -> Option<Vec3> {
        let (from, along) = (p + n * self.reach, -n);
        let to = p - n * self.reach;
        let mut best: Option<(f32, Vec3)> = None;
        for at in between(self.cell(from.min(to)), self.cell(from.max(to))) {
            for &k in self.cells.get(&at).into_iter().flatten() {
                let t = &self.indices[k as usize * 3..][..3];
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.places[i as usize]);
                let (e, f) = (b - a, c - a);
                let h = along.cross(f);
                let det = e.dot(h);
                // Only what faces the way out. A strip seen edge on has no colour to give.
                if det <= 1e-6 * e.length() * f.length() {
                    continue;
                }
                let s = from - a;
                let u = s.dot(h) / det;
                let q = s.cross(e);
                let v = along.dot(q) / det;
                let far = f.dot(q) / det;
                if u < 0. || v < 0. || u + v > 1. || far < 0. || far > 2. * self.reach || best.is_some_and(|b| b.0 <= far) {
                    continue;
                }
                let [x, y, z] = [t[0], t[1], t[2]].map(|i| self.colours[i as usize]);
                best = Some((far, x * (1. - u - v) + y * u + z * v));
            }
        }
        best.map(|b| b.1)
    }
    fn paint(&self, version: &mut Version) {
        const STEPS: usize = 5;
        let (mut vertices, mut ids) = (vec![], HashMap::default());
        let mut seen = Vec::with_capacity(STEPS * (STEPS + 1) / 2);
        for t in version.indices.chunks_exact_mut(3) {
            let corners = [t[0], t[1], t[2]].map(|i| version.vertices[i as usize]);
            let [a, b, c] = corners.map(|v| Vec3::from_slice(&v[0]));
            let n = (b - a).cross(c - a).normalize_or_zero();
            seen.clear();
            for i in 0..STEPS {
                for j in 0..STEPS - i {
                    let [u, v] = [i, j].map(|k| (k as f32 + 1. / 3.) / STEPS as f32);
                    if n != Vec3::ZERO && let Some(colour) = self.seen(a + (b - a) * u + (c - a) * v, n) {
                        seen.push(colour);
                    }
                }
            }
            let colour = most_typical(&seen).unwrap_or_else(||
                corners.iter().map(|v| Vec3::from_slice(&v[1])).sum::<Vec3>() / 3.);
            // Neighbours of one colour go on sharing their corners.
            let colour = (colour * 255.).round() / 255.;
            for (i, mut corner) in t.iter_mut().zip(corners) {
                corner[1][..3].copy_from_slice(&colour.to_array());
                *i = *ids.entry((*i, colour.to_array().map(f32::to_bits))).or_insert_with(|| {
                    vertices.push(corner);
                    vertices.len() as u32 - 1
                });
            }
        }
        version.vertices = vertices;
    }
}
/// The one that is nearest to all the others. An average of a blue sleeve, a
/// white wrap and skin is grey, which nobody wears.
fn most_typical(colours: &[Vec3]) -> Option<Vec3> {
    // Each shade participates in every comparison. Convert it just once.
    let shades: Vec<_> = colours.iter().map(|&c| c.max(Vec3::ZERO).powf(0.45)).collect();
    shades.iter().enumerate().map(|(i, a)| {
        let far = shades.iter().map(|b| a.distance(*b)).sum::<f32>();
        (i, far)
    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| colours[i])
}
fn between(lo: glam::IVec3, hi: glam::IVec3) -> impl Iterator<Item = glam::IVec3> {
    (lo.x..=hi.x).flat_map(move |x| (lo.y..=hi.y).flat_map(move |y| (lo.z..=hi.z).map(move |z| glam::IVec3::new(x, y, z))))
}

/// `colours` paints the version with one plain surface.
fn version(skin: &Skin, rule: &Rule, out: Reduced, colours: Option<&[Vec3]>) -> Version {
    let vertices = out.vertices.iter().map(|&[place, look]| {
        let (p, l) = (&skin.vertices[place as usize], &skin.vertices[look as usize]);
        let colour = colours.map_or(l[1], |c| c[look as usize].extend(l[1][3]).to_array());
        [p[0], colour, p[2], p[3], l[4]]
    }).collect();
    let pick = |from: &[[f32; 2]]| if colours.is_none() && from.len() == skin.vertices.len() {
        out.vertices.iter().map(|v| from[v[1] as usize]).collect()
    } else {
        vec![]
    };
    Version {
        below_pixels: rule.below_pixels,
        vertices,
        uvs: pick(&skin.uvs),
        uv1: pick(&skin.uv1),
        sections: if colours.is_some() { vec![] } else {
            out.sections.iter().map(|(run, k)| (run.clone(), skin.sections.get(*k as usize).and_then(|s| s.1))).collect()
        },
        indices: out.indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sleeve: an outside and a lining 3 mm within it, facing the arm.
    fn sleeve() -> Skin {
        let mut skin = Skin::default();
        const N: u32 = 48;
        const M: u32 = 24;
        for (radius, out) in [(0.103, 1.), (0.1, -1.)] {
            let from = skin.vertices.len() as u32;
            for i in 0..=M {
                for j in 0..N {
                    let d = Vec3::new((j as f32 / N as f32 * std::f32::consts::TAU).cos(), 0., (j as f32 / N as f32 * std::f32::consts::TAU).sin());
                    let p = d * radius + Vec3::Y * i as f32 / M as f32 * 0.5;
                    let colour = if out > 0. { [0.1, 0.5, 0.1, 1.] } else { [0.02, 0.02, 0.02, 1.] };
                    skin.vertices.push([p.extend(1.).to_array(), colour, [0.; 4], [1., 0., 0., 0.], (d * out).extend(0.).to_array()]);
                    if i < M {
                        let at = |i: u32, j: u32| from + i * N + j % N;
                        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                        skin.indices.extend(if out > 0. { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                    }
                }
            }
        }
        skin
    }
    #[test]
    fn the_lining_goes_and_the_outside_stays() {
        let skin = sleeve();
        let places: Vec<Vec3> = skin.vertices.iter().map(|v| Vec3::from_slice(&v[0])).collect();
        let sections = vec![0; skin.indices.len() / 3];
        let (indices, kept) = without_linings(&skin, &places, &sections, 0.012);
        assert_eq!(indices.len(), skin.indices.len() / 2);
        assert_eq!(kept.len() * 3, indices.len());
        assert!(indices.iter().all(|&i| skin.vertices[i as usize][1][1] > 0.4));
    }
    #[test]
    fn a_figure_gets_smaller_versions_in_one_colour_each() {
        let skin = sleeve();
        let made = make(&skin, &mut Tiles::default()).unwrap();
        assert!((made.size - 0.5).abs() < 1e-3);
        assert!(!made.versions.is_empty() && made.ready.len() == made.versions.len());
        let mut last = (f32::INFINITY, usize::MAX);
        for v in &made.versions {
            assert!(v.below_pixels < last.0 && v.indices.len() < last.1);
            last = (v.below_pixels, v.indices.len());
            assert!(v.indices.iter().all(|&i| (i as usize) < v.vertices.len()));
            assert!(v.vertices.iter().all(|v| v[1][1] > 0.4), "only the outside is seen");
        }
    }
    /// An arm with a white wrap 4 mm off it: from outside the wrap is what is seen.
    #[test]
    fn a_thin_wrap_keeps_its_colour_on_a_coarse_arm() {
        let (mut places, mut colours, mut indices) = (vec![], vec![], vec![]);
        for (radius, lo, hi, colour) in [(0.05, 0., 0.5, Vec3::new(0.5, 0.2, 0.1)), (0.054, 0.2, 0.4, Vec3::ONE)] {
            let from = places.len() as u32;
            for i in 0..=20_u32 {
                for j in 0..32_u32 {
                    let a = j as f32 / 32. * std::f32::consts::TAU;
                    places.push(Vec3::new(a.cos() * radius, lo + (hi - lo) * i as f32 / 20., a.sin() * radius));
                    colours.push(colour);
                    if i < 20 {
                        let at = |i: u32, j: u32| from + i * 32 + j % 32;
                        indices.extend([at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
                    }
                }
            }
        }
        let outside = Outside::new(&places, &colours, &indices, 0.03);
        let square = |lo: f32, hi: f32| {
            let corner = |x: f32, y: f32| [[x, y, 0.045, 1.], [0.5, 0.2, 0.1, 1.], [0.; 4], [1., 0., 0., 0.], [0., 0., 1., 0.]];
            Version {
                below_pixels: 40.,
                vertices: vec![corner(-0.02, lo), corner(0.02, lo), corner(0.02, hi), corner(-0.02, hi)],
                uvs: vec![],
                uv1: vec![],
                sections: vec![],
                indices: vec![0, 1, 2, 0, 2, 3],
            }
        };
        let (mut wrapped, mut bare) = (square(0.25, 0.35), square(0.05, 0.15));
        outside.paint(&mut wrapped);
        outside.paint(&mut bare);
        assert!(wrapped.vertices.iter().all(|v| v[1] == [1.; 4]), "{:?}", wrapped.vertices);
        assert!(bare.vertices.iter().all(|v| (v[1][0] - 0.5).abs() < 0.01 && v[1][2] < 0.11));
        assert_eq!(wrapped.vertices.len(), 4, "one colour, so the corners are still shared");
    }
    #[test]
    fn a_mix_of_colours_gives_one_of_them() {
        let (blue, white) = (Vec3::new(0.02, 0.05, 0.4), Vec3::ONE);
        assert_eq!(most_typical(&[blue, white, blue, blue, white]), Some(blue));
        assert_eq!(most_typical(&[]), None);
    }
    #[test]
    fn the_same_mesh_has_the_same_key_and_a_new_colour_another() {
        let (a, mut b) = (sleeve(), sleeve());
        assert_eq!(key(&a), key(&b));
        b.vertices[7][1][0] += 0.01;
        assert_ne!(key(&a), key(&b));
    }
}
