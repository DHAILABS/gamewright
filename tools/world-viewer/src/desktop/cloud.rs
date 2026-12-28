//! What one sees through an opening into a place, as a cloud of Gaussians. It is made on the
//! processor from a plan and its models alone: rays go from points of the opening into the place,
//! and what they meet becomes splats with the colour it has there under the place's own light.
//!
//! The rays go out in square cells of angle. A cell that meets one flat, evenly coloured surface
//! becomes one splat, however large it is. One that meets an edge is parted, down to
//! `Settings::finest`. So a wall costs little and a railing gets what it needs, and what is far
//! away gets larger splats. The first point is the middle of the opening. The others lie along its
//! edge and add what only they see.
use super::{
    bvh::{MeshBvh, MeshHit},
    level::{Lamp, ModelSurface, Place, Shape, Tiling},
};
use crate::splats::Gaussian;
use anyhow::{Context, Result};
use glam::{Mat3, Quat, Vec2, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles, vec2, vec3, vec4};
use gw_assets::{Material, Texture, Wrap, blockout::environment::HazeStop, rigid::Painted};
use gw_spatial::{Opening, upright};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock, RwLock},
};

/// Goes up when the same place gives another cloud than before.
pub const VERSION: u32 = 2;
/// How far to each side the rays go, in degrees from straight ahead.
const WIDE: f32 = 78.;
/// Within this many degrees the cells go down to `Settings::finest`, further out to twice that: only
/// who stands right before the opening looks there.
const AHEAD: f32 = WIDE * 0.5;
/// How far a surface looks for what keeps the sun from it, in metres.
const SHADE_M: f32 = 250.;
/// A cell is looked at on its own from this many times the finest size on. Larger ones are joined from four.
const LOOKED_AT: f32 = 4.;
/// One standard deviation of a splat, as a share of its cell: of a smallest one, which has edges to
/// show, and of a larger one, which has to join its neighbours without a gap.
const SPREAD: f32 = 0.55;
const SPREAD_FLAT: f32 = 0.68;
const OPACITY: f32 = 0.97;
/// One standard deviation of a splat is at most this share of its distance. A longer one, on a floor
/// seen from flat above it, is not drawn right: it is projected as if it all lay as far as its middle.
const LONGEST: f32 = 0.12;
/// No splat is made smaller than so many metres.
const SMALLEST: f32 = 0.02;
/// So many points along the edge of the opening look in too.
const AROUND: usize = 8;
/// Stands for the triangle of a hit on the water of terrain, which has no triangles in the tree.
const WATER: u32 = u32::MAX - 1;
/// The side of a picture that colours are read from.
const PICTURE: u32 = 512;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// The size of the smallest cell, in degrees as seen from the opening.
    pub finest: f32,
    /// How far the rays go, in metres.
    pub far: f32,
    /// At most so many splats. A place that needs more gets a coarser smallest cell.
    pub most: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Self { finest: 0.45, far: 90., most: 24_000 }
    }
}

/// A cloud and what belongs to it. `rgb` of its points is the light they send, divided by `gain`,
/// so that it fits into a `.splat` file.
pub struct Cloud {
    pub points: Vec<Gaussian>,
    pub gain: f32,
    /// What is seen where nothing stands.
    pub back: Vec3,
    /// Every ray lies in this box, but for those from a surface towards the sun, which
    /// `Sampler::fingerprint` follows itself.
    pub within: [Vec3; 2],
}

/// An opening as its frame leaves it, in the frame's own upright axes (`upright(front)`, from the floor).
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub opening: Opening,
    /// How far a film or a closed plate in the opening stands out of its middle plane.
    pub standoff: f32,
    /// The colour of that film where it stands.
    pub film: Option<Vec3>,
}

/// The light and the air at one spot of a place.
#[derive(Clone, Debug)]
struct Shine {
    above: Vec3,
    below: Vec3,
    sun: Option<(Vec3, Vec3)>,
    haze: Haze,
    back: Vec3,
    open: bool,
}
#[derive(Clone, Debug)]
enum Haze {
    Clear,
    Even(Vec3, f32),
    Stops(Vec<HazeStop>),
}
impl Haze {
    fn over(&self, c: Vec3, metres: f32) -> Vec3 {
        match self {
            Self::Clear => c,
            Self::Even(colour, density) => c.lerp(*colour, 1. - (-density * metres).exp()),
            Self::Stops(stops) => {
                let Some(mut a) = stops.first().copied() else { return c };
                for &b in stops.iter() {
                    if metres < b.at {
                        let t = ((metres - a.at) / (b.at - a.at).max(1e-3)).clamp(0., 1.);
                        return c.lerp(Vec3::from(a.colour).lerp(b.colour.into(), t), a.amount + (b.amount - a.amount) * t);
                    }
                    a = b;
                }
                c.lerp(a.colour.into(), a.amount)
            }
        }
    }
}

/// What a surface is made of at one point, before any light falls on it.
#[derive(Clone, Copy)]
struct Skin {
    rgb: Vec3,
    alpha: f32,
    glow: Vec3,
    unlit: bool,
}

/// The light of a stored colour, and the colour to store for a light.
fn light([r, g, b, a]: [u8; 4]) -> Vec4 {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| std::array::from_fn(|v| {
        let x = v as f32 / 255.;
        if x < 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    }));
    let of = |v: u8| LINEAR[usize::from(v)];
    vec4(of(r), of(g), of(b), f32::from(a) / 255.)
}
fn stored(c: Vec4) -> [u8; 4] {
    let of = |x: f32| ((if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1. / 2.4) - 0.055 }) * 255.).round() as u8;
    [of(c.x), of(c.y), of(c.z), (c.w * 255.).round() as u8]
}

/// As bytes, as in its file: a large zone has hundreds of them, and all stay in memory.
struct Picture {
    levels: Vec<(u32, u32, Vec<[u8; 4]>)>,
    wrap: [Wrap; 2],
}
impl Picture {
    fn read(bytes: &[u8], wrap: [Wrap; 2]) -> Result<Self> {
        let mut image = crate::paint::Paint::decode(bytes)?;
        if image.width().max(image.height()) > PICTURE {
            let share = PICTURE as f32 / image.width().max(image.height()) as f32;
            let side = |n: u32| ((n as f32 * share) as u32).max(1);
            image = image::imageops::thumbnail(&image, side(image.width()), side(image.height()));
        }
        let (mut w, mut h) = image.dimensions();
        let mut texels: Vec<[u8; 4]> = image.pixels().map(|p| p.0).collect();
        let mut levels = vec![];
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let half = (0..nw * nh).map(|i| {
                let (x, y) = (i % nw * 2, i / nw * 2);
                let at = |x: u32, y: u32| light(texels[(y.min(h - 1) * w + x.min(w - 1)) as usize]);
                stored((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) * 0.25)
            }).collect();
            levels.push((w, h, std::mem::replace(&mut texels, half)));
            (w, h) = (nw, nh);
        }
        levels.push((w, h, texels));
        Ok(Self { levels, wrap })
    }
    /// The colour at `uv`, taken over `across` repeats.
    fn at(&self, uv: Vec2, across: f32) -> Vec4 {
        let side = self.levels[0].0.max(self.levels[0].1) as f32;
        let level = (across * side).max(1.).log2().round() as usize;
        let (w, h, texels) = &self.levels[level.min(self.levels.len() - 1)];
        let p = vec2(uv.x * *w as f32, uv.y * *h as f32) - 0.5;
        let (low, f) = (p.floor(), p - p.floor());
        let index = |i: i64, n: u32, wrap: Wrap| -> usize {
            let n = i64::from(n);
            (match wrap {
                Wrap::Repeat => i.rem_euclid(n),
                Wrap::Clamp => i.clamp(0, n - 1),
                Wrap::Mirror => { let k = i.rem_euclid(2 * n); if k < n { k } else { 2 * n - 1 - k } }
            }) as usize
        };
        let texel = |dx: i64, dy: i64| light(texels[
            index(low.y as i64 + dy, *h, self.wrap[1]) * *w as usize + index(low.x as i64 + dx, *w, self.wrap[0])]);
        texel(0, 0).lerp(texel(1, 0), f.x).lerp(texel(0, 1).lerp(texel(1, 1), f.x), f.y)
    }
}

/// Where a point lies in a picture that is laid by world position, in metres.
fn over(p: Vec3, n: Vec3) -> Vec2 {
    let a = n.abs();
    if a.x >= a.y && a.x >= a.z { p.zy() } else if a.y >= a.z { p.xz() } else { p.xy() }
}

/// One triangle of the place for `Sampler::fingerprint`.
struct Mark {
    lo: Vec3,
    hi: Vec3,
    hash: u64,
}

/// FNV-1a over words: the same on every machine and with every compiler.
#[derive(Clone, Copy)]
struct Fingers(u64);
impl Fingers {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn word(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23);
    }
    fn bytes(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..c.len()].copy_from_slice(c);
            self.word(u64::from_le_bytes(word));
        }
        self.word(bytes.len() as u64);
    }
    fn floats(&mut self, v: &[f32]) {
        v.iter().for_each(|x| self.word(u64::from(x.to_bits())));
    }
    fn vec(&mut self, v: Vec3) {
        self.floats(&v.to_array());
    }
}

/// A place ready to be looked into from many openings, by several threads at once.
pub struct Sampler<'a> {
    place: &'a Place,
    bvh: MeshBvh,
    /// Placed models that nobody sees: those of a state that a thing is not in.
    hidden: HashSet<usize>,
    /// The material of each triangle of each kind, `u32::MAX` for none.
    materials: Vec<Vec<u32>>,
    pictures: RwLock<HashMap<usize, Option<Arc<Picture>>>>,
    /// The picture of each material of the terrain.
    grounds: OnceLock<Vec<Option<Picture>>>,
    flames: HashSet<usize>,
    marks: OnceLock<Vec<Mark>>,
    /// One number for the materials of the terrain.
    ground_mark: OnceLock<u64>,
}

/// One look through an opening: where from, which way, and what is not in the way.
struct Look<'l> {
    from: Vec3,
    axes: Mat3,
    middle: Vec3,
    shine: &'l Shine,
    lamps: &'l [&'l Lamp],
    skip: &'l dyn Fn(Option<usize>) -> bool,
    set: Settings,
    /// Look for what is covered already.
    second: bool,
}
impl Look<'_> {
    /// The smallest cell there.
    fn finest(&self, u: f32, v: f32) -> f32 {
        if u.abs().max(v.abs()) > AHEAD { self.set.finest * 2. } else { self.set.finest }
    }
}

#[derive(Clone, Copy)]
struct Met {
    p: Vec3,
    n: Vec3,
    t: f32,
    /// Which see-through surfaces stand before it.
    veils: u64,
    hit: MeshHit,
}

struct Leaf {
    u: f32,
    v: f32,
    size: f32,
    met: Met,
    rgb: Vec3,
}

enum Node {
    Empty,
    Flat(Leaf),
    Done,
}

/// The splats so far, found by the half metre they lie in.
#[derive(Default)]
struct Laid {
    points: Vec<Gaussian>,
    /// Normal, middle, and the two halves of the cell on its surface.
    cells: Vec<[Vec3; 4]>,
    near: HashMap<[i32; 3], Vec<u32>>,
    within: Option<[Vec3; 2]>,
}
impl Laid {
    const SIDE: f32 = 0.5;
    fn reach(&mut self, p: Vec3) {
        let [lo, hi] = self.within.get_or_insert([p, p]);
        *lo = lo.min(p);
        *hi = hi.max(p);
    }
    fn covered(&self, p: Vec3, n: Vec3, t: f32) -> bool {
        let key = (p / Self::SIDE).floor().as_ivec3().to_array();
        self.near.get(&key).into_iter().flatten().any(|&i| {
            let [normal, middle, a, b] = self.cells[i as usize];
            let d = p - middle;
            if normal.dot(n) < 0.9 || d.dot(normal).abs() > 0.03 + 0.003 * t { return false; }
            // Where in the cell it lies, by its two slanted sides.
            let (aa, bb, ab) = (a.length_squared(), b.length_squared(), a.dot(b));
            let det = aa * bb - ab * ab;
            if det < 1e-12 { return false; }
            let (x, y) = ((d.dot(a) * bb - d.dot(b) * ab) / det, (d.dot(b) * aa - d.dot(a) * ab) / det);
            x.abs() < 1.1 && y.abs() < 1.1
        })
    }
    /// A splat over the parallelogram with these halves.
    fn lay(&mut self, middle: Vec3, normal: Vec3, a: Vec3, b: Vec3, spread: f32, rgb: Vec3, opacity: f32) {
        let side = normal.any_orthonormal_vector();
        let other = normal.cross(side);
        let (a2, b2) = (vec2(a.dot(side), a.dot(other)), vec2(b.dot(side), b.dot(other)));
        let (xx, yy, xy) = (a2.x * a2.x + b2.x * b2.x, a2.y * a2.y + b2.y * b2.y, a2.x * a2.y + b2.x * b2.y);
        let (mean, turn) = ((xx + yy) * 0.5, 0.5 * (2. * xy).atan2(xx - yy));
        let away = (((xx - yy) * 0.5).powi(2) + xy * xy).sqrt();
        let (long, short) = ((mean + away).max(1e-8).sqrt(), (mean - away).max(1e-8).sqrt());
        let e1 = side * turn.cos() + other * turn.sin();
        let rotation = Quat::from_mat3(&Mat3::from_cols(e1, normal.cross(e1), normal)).normalize();
        let id = self.points.len() as u32;
        self.points.push(Gaussian {
            center: middle,
            sigma: vec3(long * 2. * spread, short * 2. * spread, (short * 0.05).clamp(1e-4, 0.004)),
            rotation,
            rgb,
            opacity,
        });
        self.cells.push([normal, middle, a, b]);
        let around = (a.abs() + b.abs()) * 1.1 + 0.03;
        let lo = ((middle - around) / Self::SIDE).floor().as_ivec3();
        let hi = ((middle + around) / Self::SIDE).floor().as_ivec3();
        for x in lo.x..=hi.x { for y in lo.y..=hi.y { for z in lo.z..=hi.z {
            self.near.entry([x, y, z]).or_default().push(id);
        } } }
    }
}

impl<'a> Sampler<'a> {
    pub fn new(place: &'a Place, hidden: HashSet<usize>) -> Self {
        let materials = place.models.kinds.iter().map(|kind| {
            let Shape::Rigid(model) = &kind.model else { return vec![] };
            let mut of = vec![u32::MAX; model.mesh.len() / 3];
            for (run, material) in &model.sections {
                of[run.start as usize / 3..run.end as usize / 3].fill(material.unwrap_or(u32::MAX));
            }
            of
        }).collect();
        Self {
            bvh: MeshBvh::build_with_models(&place.level, &place.palette, &place.models),
            materials,
            pictures: Default::default(),
            grounds: OnceLock::new(),
            flames: place.effects.flame_lamps().collect(),
            marks: OnceLock::new(),
            ground_mark: OnceLock::new(),
            hidden,
            place,
        }
    }

    /// Models with bones. They move, and are in no cloud.
    pub fn left_out(&self) -> usize {
        self.place.models.placed.iter().filter(|p| matches!(self.place.models.kinds[p.kind].model, Shape::Skinned { .. })).count()
    }

    /// The placed models that stand exactly at `at`: the frame of an opening and what belongs to it.
    pub fn standing_at(&self, at: Vec3) -> HashSet<usize> {
        self.place.models.placed.iter().enumerate()
            .filter(|(_, p)| Vec3::from(p.at.translation).distance(at) < 0.1).map(|(i, _)| i).collect()
    }

    /// Whether anything of the place is in the way between two points.
    pub fn free(&self, from: Vec3, to: Vec3, skip: &HashSet<usize>) -> Option<f32> {
        let way = to - from;
        self.cast(from, way.normalize_or(Vec3::Y), way.length(), &|o| o.is_some_and(|i| skip.contains(&i))).map(|h| h.t)
    }

    /// Measure the clear opening of the frame that stands at `at` on the floor and looks along
    /// `front`. The rays go in its middle plane, from `reach` above the floor. None where nothing
    /// stands around it or what does is no frame of about that size.
    pub fn measure(&self, at: Vec3, front: Vec3, reach: f32) -> Option<Measured> {
        let turn = upright(front)?;
        let (across, out) = (turn * Vec3::X, turn * Vec3::Z);
        let point = |p: Vec2| at + across * p.x + Vec3::Y * p.y;
        let clear = |from: Vec2, dir: Vec2| {
            self.cast(point(from), across * dir.x + Vec3::Y * dir.y, reach * 3., &|_| false).map(|h| h.t)
        };
        let start = vec2(0., reach);
        let (up, down) = (clear(start, Vec2::Y)?, clear(start, -Vec2::Y)?);
        let level = vec2(0., reach + (up - down) * 0.5);
        let (right, left) = (clear(level, Vec2::X)?, clear(level, -Vec2::X)?);
        let middle = vec2((right - left) * 0.5, level.y);
        let half = vec2((right + left) * 0.5, (up + down) * 0.5);
        if half.min_element() < reach * 0.4 || half.max_element() > reach * 2.2 { return None; }
        let slant = (0..4).map(|k| Vec2::from_angle((k as f32 + 0.5) * std::f32::consts::FRAC_PI_2))
            .filter_map(|dir| clear(middle, dir)).fold(f32::INFINITY, f32::min);
        // The roundest corner that still reaches as far as the frame does aslant.
        let (mut low, mut high) = (0., half.min_element());
        for _ in 0..24 {
            let corner = (low + high) * 0.5;
            let edge = Opening { half, middle, corner }.edge(std::f32::consts::FRAC_PI_4) - middle;
            if edge.length() > slant { low = corner } else { high = corner }
        }
        let opening = Opening { half, middle, corner: high };
        let frame = self.standing_at(at);
        let mut film = None;
        let mut standoff = 0_f32;
        for side in [1., -1.] {
            let from = point(middle) + out * 0.6 * side;
            let hit = self.cast(from, -out * side, 0.6, &|o| o.is_none_or(|i| !frame.contains(&i)));
            if let Some(hit) = hit && 0.6 - hit.t < 0.4 {
                standoff = standoff.max(0.6 - hit.t);
                let shine = self.shine(from);
                film.get_or_insert(self.colour(&hit, out * side, 0.2, &shine, &self.lamps_near(from, 1.)));
            }
        }
        Some(Measured { opening, standoff, film })
    }

    fn cast(&self, from: Vec3, dir: Vec3, far: f32, skip: &dyn Fn(Option<usize>) -> bool) -> Option<MeshHit> {
        self.bvh.cast_past(from, dir, far, &|o| o.is_some_and(|i| self.hidden.contains(&i)) || skip(o))
    }

    fn shine(&self, at: Vec3) -> Shine {
        let plan = self.place.plan.as_ref();
        let env = self.place.level.terrain.as_ref().and_then(|t| t.environment.as_ref())
            .or_else(|| plan.and_then(|p| p.environment.as_ref()));
        if let Some(env) = env {
            let ambient = env.ambient.map_or([Vec3::splat(0.5), Vec3::splat(0.3)], |a| [a.upper, a.lower].map(|c| Vec3::from(c) * a.strength));
            let haze = env.haze.clone().map_or(Haze::Clear, Haze::Stops);
            let back = env.sky.as_ref().and_then(|s| s.horizon).map(Vec3::from).unwrap_or(ambient[0]);
            return Shine {
                above: ambient[0], below: ambient[1],
                sun: env.sun.map(|s| (Vec3::from(s.direction()), Vec3::from(s.colour) * s.strength)),
                back: haze.over(back, 1e6), haze, open: true,
            };
        }
        if self.place.lighting.ambient.is_none() && self.place.lighting.rooms.is_empty() {
            let above = Vec3::splat(0.5);
            return Shine {
                above, below: above * 0.7, sun: Some((vec3(-0.7, 0.65, 0.3).normalize(), Vec3::splat(0.6))),
                haze: Haze::Clear, back: above, open: true,
            };
        }
        let air = self.place.lighting.air_at(at);
        Shine {
            above: air.ambient, below: air.ambient, sun: None,
            back: air.fog.map_or(air.ambient * 0.5, |(c, _)| c),
            haze: air.fog.map_or(Haze::Clear, |(c, d)| Haze::Even(c, d)),
            open: false,
        }
    }
    /// The colour a place has where nothing stands, and its fog as colour and density.
    pub fn air(&self, at: Vec3) -> (Vec3, Option<(Vec3, f32)>) {
        let shine = self.shine(at);
        (shine.back, match shine.haze { Haze::Even(c, d) => Some((c, d)), _ => None })
    }

    fn lamps_near(&self, at: Vec3, far: f32) -> Vec<&Lamp> {
        self.place.lighting.lamps.iter().filter(|l| l.at.distance(at) < far + l.reach).collect()
    }

    fn picture(&self, texture: &Texture) -> Option<Arc<Picture>> {
        let key = texture.bytes.as_ptr() as usize;
        if let Some(known) = self.pictures.read().unwrap().get(&key) { return known.clone(); }
        let read = Picture::read(&texture.bytes, texture.wrap).map_err(|e| eprintln!("A picture is left out: {e:#}")).ok().map(Arc::new);
        self.pictures.write().unwrap().entry(key).or_insert(read).clone()
    }
    /// A surface's picture laid by world position on the side `n` looks to.
    fn laid(&self, s: &Tiling, p: Vec3, n: Vec3, foot: f32) -> Vec3 {
        let Some(picture) = s.material.base.and_then(|i| self.picture(s.textures.get(i as usize)?)) else { return s.tint.into() };
        Vec3::from(s.tint) * picture.at(over(p, n) / s.size, foot / s.size).xyz()
    }

    fn material(&self, hit: &MeshHit) -> Option<(&Painted, &Material)> {
        let kind = self.place.models.placed[hit.owner?].kind;
        let Shape::Rigid(model) = &self.place.models.kinds[kind].model else { return None };
        let id = self.materials[kind][hit.triangle? as usize];
        Some((model, model.materials.get(id as usize)?))
    }

    /// What the surface is where the ray met it. `foot` is over how many metres to look.
    fn skin(&self, hit: &MeshHit, foot: f32) -> Skin {
        let plain = |rgb| Skin { rgb, alpha: 1., glow: Vec3::ZERO, unlit: false };
        // PLACEHOLDER: deep water with a little of the sky in it.
        if hit.triangle == Some(WATER) { return plain(vec3(0.06, 0.13, 0.15)); }
        let Some(triangle) = hit.triangle.map(|t| t as usize) else { return plain(self.land(hit, foot)) };
        // The corners' shares in the point.
        let shares = |t: [Vec3; 3]| {
            let (e1, e2, d) = (t[1] - t[0], t[2] - t[0], hit.point - t[0]);
            let whole = e1.cross(e2);
            let area = whole.length_squared().max(1e-20);
            let (b, c) = (d.cross(e2).dot(whole) / area, e1.cross(d).dot(whole) / area);
            (vec3(1. - b - c, b, c), area.sqrt() * 0.5)
        };
        let corner = |v: &[f32; 6]| Vec3::from_slice(&v[..3]);
        let paint = |mesh: &[[f32; 6]], s: Vec3| {
            (0..3).map(|k| Vec3::from_slice(&mesh[triangle * 3 + k][3..]) * s[k]).sum::<Vec3>()
        };
        // Where in the picture it lies, and over how much of a repeat.
        let lies = |uv: &[[f32; 2]], s: Vec3, area: f32| {
            let t: [Vec2; 3] = std::array::from_fn(|k| uv[triangle * 3 + k].into());
            let dense = ((t[1] - t[0]).perp_dot(t[2] - t[0]).abs() * 0.5 / area.max(1e-12)).sqrt();
            (t[0] * s.x + t[1] * s.y + t[2] * s.z, dense * foot)
        };
        let Some(owner) = hit.owner else {
            let level = &self.place.level;
            let (s, area) = shares(std::array::from_fn(|k| corner(&level.mesh[triangle * 3 + k])));
            let slot = level.paint.get(triangle).and_then(|&p| self.place.surfaces.slots.get(p as usize)?.as_ref());
            let Some(tiling) = slot else { return plain(paint(&level.mesh, s)) };
            if let Some(water) = &tiling.water { return plain(Vec3::from(water.colour) + 0.05); }
            if tiling.world || level.uv.len() != level.mesh.len() { return plain(self.laid(tiling, hit.point, hit.normal, foot)); }
            let picture = tiling.material.base.and_then(|i| self.picture(tiling.textures.get(i as usize)?));
            let (uv, across) = lies(&level.uv, s, area);
            return plain(Vec3::from(tiling.tint) * picture.map_or(Vec3::ONE, |p| p.at(uv / tiling.size, across / tiling.size).xyz()));
        };
        let placed = &self.place.models.placed[owner];
        let kind = &self.place.models.kinds[placed.kind];
        let Shape::Rigid(model) = &kind.model else { return plain(Vec3::ONE) };
        let (s, area) = shares(std::array::from_fn(|k| placed.at.transform_point3(corner(&model.mesh[triangle * 3 + k]))));
        let mut rgb = paint(&model.mesh, s);
        let material = self.material(hit).map(|(_, m)| m);
        let glows = material.is_some_and(|m| m.glow.is_some() || m.glow_color != [0.; 3]);
        if !glows && let Some(ModelSurface::Surface(tiling)) = &kind.surface {
            if let Some(water) = &tiling.water { return plain(Vec3::from(water.colour) + 0.05); }
            return plain(self.laid(tiling, hit.point, hit.normal, foot));
        }
        let Some(m) = material else { return plain(rgb) };
        let (uv, across) = if model.uv.len() == model.mesh.len() { lies(&model.uv, s, area) } else { (Vec2::ZERO, 1.) };
        let read = |i: Option<u32>| i.and_then(|i| self.picture(model.textures.get(i as usize)?)).map(|p| p.at(uv, across));
        let base = read(m.base).unwrap_or(Vec4::ONE);
        rgb *= base.xyz();
        let glow = if m.glow_by == gw_assets::GlowBy::Always {
            Vec3::from(m.glow_color) * read(m.glow).map_or(Vec3::ONE, |c| c.xyz())
        } else { Vec3::ZERO };
        Skin { rgb, alpha: base.w * m.alpha, glow, unlit: m.unlit }
    }

    /// The colour of terrain, from its painted colour or the pictures of its materials.
    fn land(&self, hit: &MeshHit, foot: f32) -> Vec3 {
        let (p, n) = (hit.point, hit.normal);
        let Some(t) = &self.place.level.terrain else { return Vec3::splat(0.3) };
        let (x, z) = (p.x - t.ground.origin[0] as f32, p.z - t.ground.origin[1] as f32);
        if x < 0. || z < 0. || x as usize >= t.ground.width || z as usize >= t.ground.depth { return Vec3::splat(0.3); }
        let i = z as usize * t.ground.width + x as usize;
        let linear = |v: u8| (f32::from(v) / 255.).powf(2.2);
        if let Some(c) = t.colour.as_ref().and_then(|c| c.get(i)) { return vec3(linear(c[0]), linear(c[1]), linear(c[2])); }
        let made = |layer: u8| {
            let Some(m) = t.materials.get(layer as usize) else { return Vec3::splat(0.3) };
            let picture = self.grounds()[layer as usize].as_ref();
            Vec3::from(m.tint) * picture.map_or(Vec3::ONE, |c| c.at(over(p, n) / m.size, foot / m.size).xyz())
        };
        let last = vec2((t.ground.width - 1) as f32, (t.ground.depth - 1) as f32);
        let layer = |q: Vec2| {
            let q = q.clamp(Vec2::ZERO, last);
            t.regions.get(q.y as usize * t.ground.width + q.x as usize).copied().unwrap_or(0)
        };
        // A step between two cells is the cliff's, or the higher cell's, which is behind it.
        if n.y.abs() < 0.3 {
            let high = |q: Vec2| {
                let q = q.clamp(Vec2::ZERO, last);
                t.bed(q.y as usize * t.ground.width + q.x as usize)
            };
            let (a, b) = (vec2(x, z) + n.xz() * 0.6, vec2(x, z) - n.xz() * 0.6);
            return made(t.cliff.unwrap_or_else(|| layer(if high(a) > high(b) { a } else { b })));
        }
        // The materials go over into each other from the middle of one cell to that of the next.
        let (low, f) = ((vec2(x, z) - 0.5).floor(), (vec2(x, z) - 0.5) - (vec2(x, z) - 0.5).floor());
        let mut sum = Vec3::ZERO;
        let mut known: [Option<(u8, Vec3)>; 4] = [None; 4];
        for (k, (dx, dz)) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)].into_iter().enumerate() {
            let share = (if dx > 0. { f.x } else { 1. - f.x }) * (if dz > 0. { f.y } else { 1. - f.y });
            let id = layer(low + vec2(dx, dz));
            let c = known.iter().flatten().find(|(i, _)| *i == id).map_or_else(|| made(id), |(_, c)| *c);
            known[k] = Some((id, c));
            sum += c * share;
        }
        sum
    }
    fn grounds(&self) -> &[Option<Picture>] {
        self.grounds.get_or_init(|| self.place.level.terrain.iter().flat_map(|t| &t.materials).map(|m| {
            let path = m.maps[0].as_ref()?;
            let read = || Picture::read(&std::fs::read(path)?, [Wrap::Repeat; 2]);
            read().map_err(|e| eprintln!("{} is left out: {e:#}", path.display())).ok()
        }).collect())
    }

    /// The light the surface sends towards the eye, as the scene's shader has it for matt things.
    /// `n` is the side that is seen.
    fn colour(&self, hit: &MeshHit, n: Vec3, foot: f32, shine: &Shine, lamps: &[&Lamp]) -> Vec3 {
        let skin = self.skin(hit, foot);
        if skin.unlit { return skin.rgb + skin.glow; }
        let p = hit.point;
        let mut light = shine.below.lerp(shine.above, 0.5 + 0.5 * n.y);
        if let Some((toward, colour)) = shine.sun {
            let facing = n.dot(toward);
            if facing > 0. && self.cast(p + n * 0.03, toward, SHADE_M, &|_| false).is_none() { light += colour * facing; }
        }
        for lamp in lamps.iter().filter(|l| !shine.open || l.all_hours) {
            let delta = lamp.at - p;
            let (d2, d) = (delta.length_squared(), delta.length().max(1e-3));
            if d >= lamp.reach { continue; }
            let (dir, r) = (delta / d, d / lamp.reach);
            let window = (1. - r * r * r * r).max(0.);
            let cone = lamp.cone.map_or(1., |(toward, angle)| {
                let half = (angle * 0.5).min(1.55);
                let (outer, inner) = (half.cos(), (half * 0.8).cos());
                let x = (((-dir).dot(toward) - outer) / (inner - outer).max(1e-4)).clamp(0., 1.);
                x * x * (3. - 2. * x)
            });
            // The middle of its flicker.
            light += lamp.color * (1. - 0.5 * lamp.flicker) * (window * window / (1. + d2)) * cone * n.dot(dir).max(0.);
        }
        skin.rgb * light + skin.glow
    }

    /// Terrain under water: the ray ends on the water over it.
    fn wet(&self, from: Vec3, dir: Vec3, hit: &mut MeshHit) {
        let Some(t) = &self.place.level.terrain else { return };
        let level = |p: Vec3| {
            let (x, z) = ((p.x - t.ground.origin[0] as f32).floor(), (p.z - t.ground.origin[1] as f32).floor());
            let inside = x >= 0. && z >= 0. && (x as usize) < t.ground.width && (z as usize) < t.ground.depth;
            inside.then(|| t.water_level(z as usize * t.ground.width + x as usize)).flatten().map(|mm| mm as f32 / 1000.)
        };
        let Some(y) = level(hit.point).filter(|&y| y > hit.point.y + 0.02 && dir.y < -1e-3 && from.y > y) else { return };
        hit.t = (y - from.y) / dir.y;
        hit.point = from + dir * hit.t;
        hit.normal = Vec3::Y;
        hit.triangle = Some(WATER);
    }

    /// The first surface a ray meets that is not looked through, with the panes before it.
    fn meet(&self, from: Vec3, dir: Vec3, far: f32, skip: &dyn Fn(Option<usize>) -> bool,
            mut pane: impl FnMut(&MeshHit, f32)) -> Option<Met> {
        let mut gone = 0.;
        let mut veils = 0_u64;
        for _ in 0..24 {
            let mut hit = self.cast(from + dir * gone, dir, far - gone, skip)?;
            hit.t += gone;
            if hit.triangle.is_none() { self.wet(from, dir, &mut hit); }
            if let Some((_, m)) = self.material(&hit) && (m.cutoff.is_some() || m.blend) {
                let alpha = self.skin(&hit, 0.02).alpha;
                let see = if let Some(cut) = m.cutoff { alpha < cut } else { alpha < 0.95 };
                if see {
                    if m.cutoff.is_none() && alpha > 0.02 {
                        veils = veils.wrapping_mul(31).wrapping_add(hit.owner.unwrap_or(0) as u64 + 1);
                        pane(&hit, alpha);
                    }
                    gone = hit.t + 1e-3;
                    continue;
                }
            }
            let n = if hit.normal.dot(dir) > 0. { -hit.normal } else { hit.normal };
            return Some(Met { p: hit.point, n, t: hit.t, veils, hit });
        }
        None
    }

    /// What a ray sees, for a plain picture of the place: how far, and its colour.
    pub fn see(&self, from: Vec3, dir: Vec3, far: f32) -> (f32, Vec3) {
        let shine = self.shine(from);
        match self.meet(from, dir, far, &|_| false, |_, _| {}) {
            Some(m) => (m.t, shine.haze.over(self.colour(&m.hit, m.n, m.t * 0.002, &shine, &self.lamps_near(m.p, 0.)), m.t)),
            None => (f32::INFINITY, shine.back),
        }
    }

    fn dir(look: &Look, u: f32, v: f32) -> Vec3 {
        (look.axes * vec3(u.to_radians().tan(), v.to_radians().tan(), 1.)).normalize()
    }
    fn ray(&self, look: &Look, u: f32, v: f32) -> Option<Met> {
        self.meet(look.from, Self::dir(look, u, v), look.set.far, look.skip, |_, _| {})
    }

    /// Whether one splat can stand for the cell: everything in it, and as far beyond it as the
    /// splat is seen, lies on one plane and has nearly one colour.
    fn flat(&self, look: &Look, u: f32, v: f32, size: f32, met: Met) -> Option<Vec3> {
        const STEPS: [f32; 5] = [-1.1, -0.5, 0., 0.5, 1.1];
        let slope = Self::dir(look, u, v).dot(met.n).abs().max(1e-3);
        if size > look.finest(u, v) * 1.01 && size.to_radians() * SPREAD_FLAT / slope > LONGEST { return None; }
        let foot = size.to_radians() * met.t * 0.5;
        let shade = |m: &Met| self.colour(&m.hit, m.n, foot, look.shine, look.lamps);
        let first = shade(&met);
        let (mut sum, mut count) = (first, 1.);
        // The far corners first: they tell most.
        for (i, j) in [(0, 0), (4, 4), (0, 4), (4, 0), (1, 1), (3, 3), (1, 3), (3, 1), (0, 2), (4, 2), (2, 0), (2, 4),
                       (1, 2), (3, 2), (2, 1), (2, 3), (0, 1), (0, 3), (4, 1), (4, 3), (1, 0), (3, 0), (1, 4), (3, 4)] {
            let (du, dv) = (STEPS[i] * size, STEPS[j] * size);
            if (u + du).abs() > WIDE + 4. || (v + dv).abs() > WIDE + 4. { continue; }
            let m = self.ray(look, u + du, v + dv)?;
            if m.veils != met.veils || m.n.dot(met.n) < 0.97 || (m.p - met.p).dot(met.n).abs() > 0.01 + 0.003 * met.t { return None; }
            if (1..4).contains(&i) && (1..4).contains(&j) {
                let c = shade(&m);
                let apart = (c.max(Vec3::ZERO).powf(0.5) - first.max(Vec3::ZERO).powf(0.5)).abs().max_element();
                if apart > 0.03 { return None; }
                sum += c;
                count += 1.;
            }
        }
        Some(sum / count)
    }

    fn node(&self, look: &Look, laid: &mut Laid, u: f32, v: f32, size: f32) -> Node {
        let finest = look.finest(u, v);
        let quarter = size * 0.25;
        let parts = [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)].map(|(x, y)| (u + x * quarter, v + y * quarter));
        if size > finest * LOOKED_AT * 1.01 {
            let nodes = parts.map(|(u, v)| self.node(look, laid, u, v, size * 0.5));
            if nodes.iter().all(|n| matches!(n, Node::Empty)) { return Node::Empty; }
            if nodes.iter().all(|n| matches!(n, Node::Flat(_))) && let Some(met) = self.ray(look, u, v)
                && let Some(rgb) = self.flat(look, u, v, size, met) {
                return Node::Flat(Leaf { u, v, size, met, rgb });
            }
            nodes.into_iter().for_each(|n| self.emit(look, laid, n));
            return Node::Done;
        }
        let met = self.ray(look, u, v);
        let least = size <= finest * 1.01 || met.is_some_and(|m| size.to_radians() * m.t < SMALLEST);
        if look.second && let Some(m) = &met && laid.covered(m.p, m.n, m.t) {
            let all = least || [-0.45, 0., 0.45].into_iter().all(|x| [-0.45, 0., 0.45].into_iter().all(|y| {
                self.ray(look, u + x * size, v + y * size).is_some_and(|m| laid.covered(m.p, m.n, m.t))
            }));
            if all { return Node::Done; }
        }
        if let Some(met) = met {
            if let Some(rgb) = self.flat(look, u, v, size, met) { return Node::Flat(Leaf { u, v, size, met, rgb }); }
            if least {
                // The mean over the cell. One point of a busy picture tells nothing about it.
                let shade = |m: &Met| self.colour(&m.hit, m.n, size.to_radians() * met.t * 0.5, look.shine, look.lamps);
                let same: Vec<Vec3> = parts.iter().filter_map(|&(u, v)| self.ray(look, u, v))
                    .filter(|m| m.veils == met.veils && m.n.dot(met.n) > 0.97 && (m.p - met.p).dot(met.n).abs() < 0.01 + 0.003 * met.t)
                    .map(|m| shade(&m)).collect();
                let rgb = if same.is_empty() { shade(&met) } else { same.iter().sum::<Vec3>() / same.len() as f32 };
                return Node::Flat(Leaf { u, v, size, met, rgb });
            }
        } else if least || [-0.5, -0.25, 0.25, 0.5].into_iter().all(|x| [-0.5, 0., 0.5].into_iter().all(|y| {
            self.ray(look, u + x * size, v + y * size).is_none()
        })) {
            return Node::Empty;
        }
        for (u, v) in parts {
            let node = self.node(look, laid, u, v, size * 0.5);
            self.emit(look, laid, node);
        }
        Node::Done
    }

    /// Lay the splat of a flat cell, and those of the panes before it.
    fn emit(&self, look: &Look, laid: &mut Laid, node: Node) {
        let Node::Flat(Leaf { u, v, size, met, rgb }) = node else { return };
        // The sides of the cell on the plane that is met. Where it is seen from very flat, they end.
        let halves = |p: Vec3, n: Vec3, t: f32| {
            let across = size.to_radians() * t * 0.5;
            let on = |u: f32, v: f32| {
                let dir = Self::dir(look, u, v);
                let slope = dir.dot(n);
                let at = if slope < -0.02 { look.from + dir * ((p - look.from).dot(n) / slope) } else { look.from + dir * t };
                let d = at - p;
                d - n * d.dot(n)
            };
            let half = size * 0.5;
            [on(u + half, v) - on(u - half, v), on(u, v + half) - on(u, v - half)]
                .map(|side| (side * 0.5).clamp_length(across * 0.2, across * 5.))
        };
        let mut panes = vec![];
        if met.veils != 0 {
            self.meet(look.from, Self::dir(look, u, v), look.set.far, look.skip, |hit, alpha| panes.push((*hit, alpha)));
        }
        let hazed = |c: Vec3, p: Vec3| look.shine.haze.over(c, p.distance(look.middle));
        laid.reach(met.p);
        let [a, b] = halves(met.p, met.n, met.t);
        let spread = if size > look.finest(u, v) * 1.01 { SPREAD_FLAT } else { SPREAD };
        laid.lay(met.p, met.n, a, b, spread, hazed(rgb, met.p), OPACITY);
        let dir = Self::dir(look, u, v);
        for (hit, alpha) in panes {
            let n = if hit.normal.dot(dir) > 0. { -hit.normal } else { hit.normal };
            let [a, b] = halves(hit.point, n, hit.t);
            let c = self.colour(&hit, n, size.to_radians() * hit.t * 0.5, look.shine, look.lamps);
            laid.lay(hit.point, n, a, b, spread, hazed(c, hit.point), alpha.min(OPACITY) * 0.7);
        }
    }

    /// The cloud that is seen by whoever looks through `opening` into the place. The opening stands
    /// at `at` on the floor and one looks along `out`. `skip` are placed models that are not drawn
    /// there, such as the frame itself. `opening` is given in the axes of `upright(-out)`: as it
    /// faces the one who looks in from the front of the other end.
    pub fn cloud(&self, at: Vec3, out: Vec3, opening: Opening, skip: &HashSet<usize>, set: Settings) -> Result<Cloud> {
        let turn = upright(out).context("an opening looks along the floor")?;
        let axes = Mat3::from_quat(turn);
        // Seen from behind, left and right change sides.
        let point = |p: Vec2| at + axes * vec3(-p.x, p.y, 0.01);
        let middle = point(opening.middle);
        // The light is that of the spot one comes to.
        let shine = self.shine(at + axes.z_axis * 2. + Vec3::Y * super::level::EYE);
        let lamps = self.lamps_near(middle, set.far);
        let hide = |o: Option<usize>| o.is_some_and(|i| skip.contains(&i));
        let mut finest = set.finest;
        let mut laid = loop {
            let mut laid = Laid::default();
            // The cells end where the rays do: further out one would look back.
            let count = (WIDE / (finest * LOOKED_AT * 4.)).ceil() as i32;
            let largest = WIDE / count as f32;
            let set = Settings { finest: largest / (LOOKED_AT * 4.), ..set };
            let origins = std::iter::once(middle).chain((0..AROUND).map(|k| {
                let edge = opening.edge(k as f32 * std::f32::consts::TAU / AROUND as f32);
                point(opening.middle.lerp(edge, 0.94))
            }));
            // The first look lays most of them, so its share so far tells how many there will be.
            let mut seen = 0.;
            'looks: for (k, from) in origins.enumerate() {
                laid.reach(from);
                let look = Look { from, axes, middle, shine: &shine, lamps: &lamps, skip: &hide, set, second: k > 0 };
                for i in -count..count { for j in -count..count {
                    let node = self.node(&look, &mut laid, (i as f32 + 0.5) * largest, (j as f32 + 0.5) * largest, largest);
                    if matches!(node, Node::Empty) {
                        laid.reach(from + Self::dir(&look, (i as f32 + 0.5) * largest, (j as f32 + 0.5) * largest) * set.far);
                    }
                    self.emit(&look, &mut laid, node);
                    if k == 0 { seen += 1. / (4 * count * count) as f32; }
                    if laid.points.len() > set.most { break 'looks; }
                } }
            }
            if laid.points.len() <= set.most || finest >= 5. { break laid; }
            finest *= (1.35 / seen).powf(0.6).clamp(1.2, 3.);
        };
        // A flame is no surface. It is a small bright ball where its lamp burns.
        for lamp in self.place.lighting.lamps.iter().enumerate().filter(|(i, _)| self.flames.contains(i)).map(|(_, l)| l) {
            let way = lamp.at - middle;
            if way.dot(axes.z_axis) < 0.1 || way.length() > set.far { continue; }
            if self.free(middle, lamp.at - way.normalize() * 0.3, skip).is_some() { continue; }
            let hue = lamp.color / lamp.color.max_element().max(1e-3);
            for (sigma, rgb, opacity) in [(0.16, hue * 0.8, 0.35), (0.06, hue * 2.5, 0.9)] {
                laid.points.push(Gaussian {
                    center: lamp.at, sigma: vec3(sigma, sigma * 1.5, sigma), rotation: Quat::IDENTITY,
                    rgb: shine.haze.over(rgb, way.length()), opacity,
                });
            }
        }
        let mut points = std::mem::take(&mut laid.points);
        let gain = points.iter().map(|g| g.rgb.max_element()).fold(1_f32, f32::max).min(8.);
        for g in &mut points { g.rgb = (g.rgb / gain).clamp(Vec3::ZERO, Vec3::ONE); }
        let [lo, hi] = laid.within.context("no rays")?;
        Ok(Cloud { points, gain, back: shine.back, within: [lo - 0.1, hi + 0.1] })
    }

    /// A number for all that stands in this box or between it and the sun, for its light and for what
    /// it is made of. It stays the same as long as a cloud whose rays lie in the box does.
    pub fn fingerprint(&self, [lo, hi]: [Vec3; 2], at: Vec3) -> u64 {
        let mut out = Fingers::new();
        out.word(u64::from(VERSION));
        let shine = self.shine(at);
        out.bytes(format!("{shine:?}").as_bytes());
        let touches = |a: Vec3, b: Vec3| a.cmple(hi).all() && b.cmpge(lo).all();
        // The box is moved towards the sun as far as shadows are looked for. What it meets counts.
        let way = shine.sun.map_or(Vec3::ZERO, |(toward, _)| toward * SHADE_M);
        let shades = |a: Vec3, b: Vec3| {
            let (mut start, mut end) = (0_f32, 1_f32);
            for k in 0..3 {
                let (low, high) = (a[k] - hi[k], b[k] - lo[k]);
                if way[k].abs() < 1e-3 {
                    if low > 0. || high < 0. { return false; }
                    continue;
                }
                let (s, t) = (low / way[k], high / way[k]);
                start = start.max(s.min(t));
                end = end.min(s.max(t));
            }
            start <= end
        };
        // Their order does not matter.
        let mut sum = 0_u64;
        let mut count = 0_u64;
        for m in self.marks.get_or_init(|| self.mark()).iter().filter(|m| shades(m.lo, m.hi)) {
            sum = sum.wrapping_add(m.hash);
            count += 1;
        }
        out.word(sum);
        out.word(count);
        for (i, l) in self.place.lighting.lamps.iter().enumerate().filter(|(_, l)| touches(l.at - l.reach, l.at + l.reach)) {
            out.bytes(format!("{l:?}{}", self.flames.contains(&i)).as_bytes());
        }
        if let Some(t) = &self.place.level.terrain {
            let [x0, z0] = t.ground.origin;
            out.word(*self.ground_mark.get_or_init(|| {
                let mut out = Fingers::new();
                for m in &t.materials {
                    out.floats(&[m.size, m.tint[0], m.tint[1], m.tint[2]]);
                    if t.colour.is_none() && let Some(bytes) = m.maps[0].as_ref().and_then(|p| std::fs::read(p).ok()) { out.bytes(&bytes); }
                }
                out.0
            }));
            out.word(t.cliff.map_or(u64::MAX, u64::from));
            let (lo, hi) = (lo.min(lo + way), hi.max(hi + way));
            let cells = |a: f32, b: f32, o: i32, n: usize| ((a.floor() as i64 - i64::from(o)).clamp(0, n as i64) as usize)..((b.ceil() as i64 - i64::from(o)).clamp(0, n as i64) as usize);
            for row in cells(lo.z, hi.z, z0, t.ground.depth) { for col in cells(lo.x, hi.x, x0, t.ground.width) {
                let i = row * t.ground.width + col;
                // A cell with its joins to the next, as high as it may be.
                let corner = vec3((col as i64 + i64::from(x0)) as f32, 0., (row as i64 + i64::from(z0)) as f32);
                if !shades(corner - vec3(1., 1e5, 1.), corner + vec3(2., 1e5, 2.)) { continue; }
                out.word(i as u64 | u64::from(t.ground.walkable(i)) << 40);
                out.word(t.water_level(i).unwrap_or(i64::MIN) as u64);
                out.word(t.bed(i) as u32 as u64 | u64::from(t.hole(i)) << 32 | u64::from(t.regions.get(i).copied().unwrap_or(0)) << 40);
                if let Some(c) = t.colour.as_ref().and_then(|c| c.get(i)) { out.word(u64::from(u32::from_le_bytes(*c))); }
            } }
        }
        out.0
    }
    fn mark(&self) -> Vec<Mark> {
        let picture = |out: &mut Fingers, textures: &[Texture], i: Option<u32>| {
            if let Some(t) = i.and_then(|i| textures.get(i as usize)) { out.bytes(&t.bytes) }
        };
        let tiling = |out: &mut Fingers, s: &Tiling| {
            out.floats(&[s.size, s.tint[0], s.tint[1], s.tint[2], f32::from(u8::from(s.world))]);
            picture(out, &s.textures, s.material.base);
            if let Some(w) = &s.water { out.floats(&w.colour); }
        };
        let mark = |corners: [Vec3; 3], out: Fingers| Mark {
            lo: corners[0].min(corners[1]).min(corners[2]), hi: corners[0].max(corners[1]).max(corners[2]), hash: out.0,
        };
        let mut marks = vec![];
        let level = &self.place.level;
        let slots: Vec<u64> = self.place.surfaces.slots.iter().map(|s| {
            let mut out = Fingers::new();
            if let Some(s) = s { tiling(&mut out, s); }
            out.0
        }).collect();
        for (i, t) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
            let mut out = Fingers::new();
            t.iter().for_each(|v| out.floats(v));
            if let Some(slot) = level.paint.get(i).and_then(|&p| slots.get(p as usize)) { out.word(*slot); }
            marks.push(mark(t.map(|v| Vec3::from_slice(&v[..3])), out));
        }
        // What each kind is made of, a number for each triangle.
        let kinds: Vec<Vec<u64>> = self.place.models.kinds.iter().zip(&self.materials).map(|(kind, of)| {
            let Shape::Rigid(model) = &kind.model else { return vec![] };
            let mut over = Fingers::new();
            match &kind.surface {
                Some(ModelSurface::Surface(s)) => tiling(&mut over, s),
                Some(ModelSurface::Relief { .. }) | None => {}
            }
            let made: Vec<u64> = model.materials.iter().map(|m| {
                let mut out = over;
                picture(&mut out, &model.textures, m.base);
                picture(&mut out, &model.textures, m.glow);
                out.floats(&m.glow_color);
                out.floats(&[m.alpha, m.cutoff.unwrap_or(-1.), f32::from(u8::from(m.unlit)), f32::from(u8::from(m.blend))]);
                out.0
            }).collect();
            of.iter().enumerate().map(|(i, &m)| {
                let mut out = Fingers::new();
                out.word(made.get(m as usize).copied().unwrap_or(over.0));
                for k in i * 3..i * 3 + 3 {
                    out.floats(&model.mesh[k][3..]);
                    if let Some(uv) = model.uv.get(k) { out.floats(uv); }
                }
                out.0
            }).collect()
        }).collect();
        for (_, placed) in self.place.models.placed.iter().enumerate().filter(|(i, _)| !self.hidden.contains(i)) {
            let Shape::Rigid(model) = &self.place.models.kinds[placed.kind].model else { continue };
            for (i, t) in model.mesh.as_chunks::<3>().0.iter().enumerate() {
                let corners = t.map(|v| placed.at.transform_point3(Vec3::from_slice(&v[..3])));
                let mut out = Fingers::new();
                corners.iter().for_each(|&c| out.vec(c));
                out.word(kinds[placed.kind][i]);
                marks.push(mark(corners, out));
            }
        }
        marks
    }
}
