//! `portal-clouds PORTALS.json FOLDER`: what one sees through each portal, as clouds of Gaussians.
//!
//! The list names the places (plans) and the portals between them: see `List`. For each side of
//! each portal one `.splat` goes into FOLDER, with `portals.json` that `panes::Panes` reads. Rays
//! through the scene make them, no graphics card is used. Run again, it makes anew only the clouds
//! of what has changed. The page on it is docs/SPATIAL.md.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec2, Vec3, Vec3Swizzles, Vec4, vec2, vec3, vec4};
use gw_assets::zone_ground::{Ground, TravelParameters};
use gw_spatial::{Opening, upright};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};
use world_viewer::{
    desktop::{
        cloud::{Sampler, Settings},
        level::{self, Place},
    },
    panes::{View, Views, filled, pale},
    splats::{Projected, to_splat},
};

const LIST: &str = "portals.json";
/// The status of a run after which more clouds are to be made.
const MORE: i32 = 3;

#[derive(Parser)]
struct Options {
    /// The places and the portals between them. Its paths are taken from its own folder.
    list: PathBuf,
    /// Where the clouds go. Nothing else belongs there.
    folder: PathBuf,
    /// The smallest splat, in degrees as seen from the opening. Half as much is four times the file at most.
    #[arg(long, default_value_t = Settings::default().finest)]
    finest: f32,
    /// How far one sees through a portal, in metres.
    #[arg(long, default_value_t = Settings::default().far)]
    far: f32,
    /// At most so many splats in a cloud, of 32 bytes each. A busier place is drawn coarser.
    #[arg(long, default_value_t = Settings::default().most)]
    most: usize,
    /// How many clouds are made at once.
    #[arg(long, default_value_t = 4)]
    threads: usize,
    /// Make at most so many clouds, write the list of those there are, and end with 3 if more are to be made.
    /// The pictures of the places that were seen stay in memory: a large zone is done in several runs.
    #[arg(long, conflicts_with = "all")]
    batch: Option<usize>,
    /// Make every cloud anew.
    #[arg(long)]
    all: bool,
    /// Make no clouds: draw this portal from its front, with the cloud it has.
    #[arg(long, requires = "save")]
    picture: Option<String>,
    #[arg(long)]
    save: Option<PathBuf>,
    /// Where the picture's eye is: metres to the right of the portal, up, and away from it.
    #[arg(long, value_delimiter = ',', default_value = "1.6,1.9,5.5", allow_hyphen_values = true)]
    eye: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    places: Vec<Source>,
    portals: Vec<Listed>,
}
/// A plan, and what a place with terrain needs beside it. Portals stand in the first one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    plan: PathBuf,
    #[serde(default)]
    ground: Option<PathBuf>,
    #[serde(default)]
    travel: Option<Rules>,
    /// Markers whose models are not seen as the place stands, such as other states of a thing.
    #[serde(default)]
    hidden: HashSet<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    id: String,
    step_mm: u32,
    wade_mm: u32,
    wade_permille: u32,
}
/// One end of a portal.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    #[serde(default)]
    place: usize,
    /// East, up and south in metres, at the floor. With two numbers the height is that of a marker
    /// there, or the ground's.
    at: Vec<f32>,
    /// Where it looks, in degrees clockwise from north (-Z): the way one comes out.
    yaw: f32,
    /// Nothing stands here: the end is so many metres behind this point, or before the wall there.
    #[serde(default)]
    behind: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    id: String,
    /// Its foot at the floor and where its front looks, as for an `End`.
    at: Vec<f32>,
    yaw: f32,
    to: End,
    /// The radius of the disk that is taken when nothing is there to measure.
    reach: f32,
    /// The clear opening. Otherwise the frame that stands there is measured.
    #[serde(default)]
    opening: Option<Clear>,
    /// Leave the portal out when no frame stands there.
    #[serde(default)]
    only_framed: bool,
    /// Nothing is seen through it.
    #[serde(default)]
    dark: bool,
}
/// In metres. `sill` is the lower edge over the floor, `corner` the rounding: none for a square door.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Clear {
    width: f32,
    height: f32,
    sill: f32,
    #[serde(default)]
    corner: Option<f32>,
}

/// A place as it is drawn, and how high its ground is.
struct Scene {
    place: Place,
    ground: Option<Ground>,
    hidden: HashSet<String>,
}
impl Scene {
    fn open(source: Source, beside: &Path) -> Result<Self> {
        let plan = beside.join(&source.plan);
        let bytes = source.ground.map(|p| std::fs::read(beside.join(&p)).with_context(|| format!("reading {}", p.display()))).transpose()?;
        let place = match (&bytes, source.travel) {
            (Some(bytes), Some(t)) => {
                let rules = TravelParameters { step_mm: t.step_mm, wade_mm: t.wade_mm, wade_permille: t.wade_permille };
                level::read_with_ground_and_travel(&plan, bytes, &t.id, rules, None)?
            }
            _ => level::read(&plan)?,
        };
        let ground = bytes.map(|b| Ground::parse(&b).map_err(|e| anyhow::anyhow!("the ground: {e}"))).transpose()?;
        Ok(Self { place, ground, hidden: source.hidden })
    }
    /// The foot of an end and where it looks.
    fn end(&self, at: &[f32], yaw: f32) -> Result<(Vec3, Vec3)> {
        let (sin, cos) = yaw.to_radians().sin_cos();
        let front = vec3(sin, 0., -cos);
        let (flat, high) = match *at {
            [x, y, z] => (vec2(x, z), Some(y)),
            [x, z] => (vec2(x, z), None),
            _ => anyhow::bail!("a point has two or three numbers"),
        };
        let marker = || self.place.level.markers.iter().map(|m| m.position)
            .find(|p| vec2(p[0], p[2]).distance(flat) < 0.05).map(|p| p[1]);
        let grid = || {
            let g = self.ground.as_ref()?;
            let (col, row) = (flat.x.floor() as i64 - i64::from(g.origin[0]), flat.y.floor() as i64 - i64::from(g.origin[1]));
            let inside = (0..g.width as i64).contains(&col) && (0..g.depth as i64).contains(&row);
            inside.then(|| g.height_mm[row as usize * g.width + col as usize] as f32 / 1000.)
        };
        let y = high.or_else(marker).or_else(grid).context("no marker and no ground there gives the height")?;
        Ok((vec3(flat.x, y, flat.y), front))
    }
    fn sampler(&self) -> Sampler<'_> {
        let sources = &self.place.level.marker_sources;
        let hidden = self.place.models.placed.iter().enumerate()
            .filter(|(_, p)| sources.get(p.marker).and_then(|s| s.named.as_ref()).is_some_and(|n| self.hidden.contains(n)))
            .map(|(i, _)| i).collect();
        Sampler::new(&self.place, hidden)
    }
}

/// One side of a portal: a view without its cloud, and which place it looks into.
struct Side {
    view: View,
    into: usize,
}

fn sides(portals: &[Listed], scenes: &[Scene], samplers: &[Sampler]) -> Result<Vec<Side>> {
    let mut sides: Vec<Side> = vec![];
    for p in portals {
        let run = || -> Result<Option<Side>> {
            ensure!(!p.id.is_empty() && p.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)), "its name is to be a file's");
            ensure!(p.reach > 0. && p.reach < 20., "a reach of {}", p.reach);
            let there = scenes.get(p.to.place).context("no such place")?;
            let (at, front) = scenes[0].end(&p.at, p.yaw)?;
            let (mut exit_at, out) = there.end(&p.to.at, p.to.yaw)?;
            if p.to.behind > 0. {
                let eye = exit_at + Vec3::Y * 1.5;
                let free = samplers[p.to.place].free(eye, eye - out * p.to.behind, &HashSet::new());
                exit_at -= out * free.map_or(p.to.behind, |t| (t - 0.2).max(0.));
            }
            let frame = samplers[0].measure(at, front, p.reach).filter(|_| !samplers[0].standing_at(at).is_empty());
            if p.only_framed && frame.is_none() {
                eprintln!("{}: no frame stands there, no view", p.id);
                return Ok(None);
            }
            let given = p.opening.map(|o| {
                let half = vec2(o.width, o.height) * 0.5;
                Opening { half, middle: vec2(0., o.sill + half.y), corner: o.corner.unwrap_or(half.min_element()) }
            });
            let opening = match (given, &frame) {
                (Some(o), _) => o,
                (None, Some(m)) => m.opening,
                (None, None) => {
                    eprintln!("{}: no frame to measure, a disk of {} m is taken", p.id, p.reach);
                    Opening::disk(vec2(0., p.reach), p.reach)
                }
            };
            ensure!(opening.half.min_element() > 0.05, "its opening is no opening");
            let around = samplers[0].air(at + front * 2. + Vec3::Y * level::EYE).0;
            Ok(Some(Side {
                into: p.to.place,
                view: View {
                    id: p.id.clone(), at, front, half: opening.half, middle: opening.middle, corner: opening.corner,
                    measured: given.is_some() || frame.is_some(),
                    standoff: frame.map_or(0., |m| m.standoff),
                    film: frame.and_then(|m| m.film).unwrap_or(pale(around)),
                    exit_at, out, back: Vec3::ZERO, gain: 1.,
                    file: (!p.dark).then(|| format!("{}.splat", p.id)),
                    splats: 0, key: String::new(), within: [Vec3::ZERO; 2],
                },
            }))
        };
        if let Some(side) = run().with_context(|| format!("portal {}", p.id))? {
            ensure!(sides.iter().all(|s| s.view.id != p.id), "two portals are called {}", p.id);
            sides.push(side);
        }
    }
    Ok(sides)
}

/// What the cloud of a side depends on, as long as its rays stay in `within`.
fn key(sampler: &Sampler, view: &View, within: [Vec3; 2], set: Settings) -> String {
    let own = format!("{:?}{:?}{:?}{:?}{:?}{:?}", view.exit_at, view.out, view.half, view.middle, view.corner, set);
    let own = own.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{:016x}{own:016x}", sampler.fingerprint(within, view.exit_at + view.out * 2. + Vec3::Y * level::EYE))
}

fn list(folder: &Path) -> Views {
    std::fs::read(folder.join(LIST)).ok().and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|v: &Views| v.version == Views::VERSION).unwrap_or_default()
}

fn main() -> Result<()> {
    let o = Options::parse();
    ensure!(o.finest >= 0.1 && o.finest <= 5. && o.far > 1. && o.threads > 0 && o.most > 0, "finest is 0.1 to 5 degrees, far more than a metre, most and threads more than none");
    let begin = Instant::now();
    let given: List = serde_json::from_slice(&std::fs::read(&o.list).with_context(|| format!("reading {}", o.list.display()))?)
        .with_context(|| o.list.display().to_string())?;
    ensure!(!given.places.is_empty(), "the list has no places");
    let beside = o.list.parent().unwrap_or(Path::new("."));
    let scenes = given.places.into_iter().map(|s| Scene::open(s, beside)).collect::<Result<Vec<_>>>()?;
    let samplers: Vec<Sampler> = scenes.iter().map(Scene::sampler).collect();
    let folder = &o.folder;
    if let Some(id) = &o.picture { return picture(&samplers[0], folder, id, &o); }
    for (i, s) in samplers.iter().enumerate() {
        if s.left_out() > 0 { eprintln!("place {i}: {} models with bones are in no cloud", s.left_out()); }
    }
    let set = Settings { finest: o.finest, far: o.far, most: o.most };
    let old: BTreeMap<String, View> = list(folder).views.into_iter().map(|v| (v.id.clone(), v)).collect();
    let mut sides = sides(&given.portals, &scenes, &samplers)?;
    let mut due = vec![];
    for (i, side) in sides.iter_mut().enumerate() {
        let Some(file) = &side.view.file else { continue };
        let kept = old.get(&side.view.id).filter(|v| {
            !o.all && folder.join(file).is_file() && v.key == key(&samplers[side.into], &side.view, v.within, set)
        });
        match kept {
            Some(v) => (side.view.back, side.view.gain, side.view.splats, side.view.key, side.view.within) = (v.back, v.gain, v.splats, v.key.clone(), v.within),
            None => due.push(i),
        }
    }
    let later = due.split_off(o.batch.unwrap_or(usize::MAX).min(due.len()));
    eprintln!("{} portal sides, {} to make now and {} later, read in {:.1?}", sides.len(), due.len(), later.len(), begin.elapsed());
    std::fs::create_dir_all(folder)?;
    let next = AtomicUsize::new(0);
    let made = Mutex::new(vec![]);
    let failed = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..o.threads.min(due.len()) {
            scope.spawn(|| {
                while let Some(&i) = due.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (side, sampler) = (&sides[i], &samplers[sides[i].into]);
                    let run = || -> Result<View> {
                        let mut view = side.view.clone();
                        // The frame of the other end is not in the way: one looks out of it.
                        let cloud = sampler.cloud(view.exit_at, view.out, view.opening(), &sampler.standing_at(view.exit_at), set)?;
                        ensure!(!cloud.points.is_empty(), "nothing is seen through it");
                        (view.back, view.gain, view.splats, view.within) = (cloud.back, cloud.gain, cloud.points.len(), cloud.within);
                        view.key = key(sampler, &view, view.within, set);
                        let file = view.file.as_ref().context("a dark one has no cloud")?;
                        std::fs::write(folder.join(file), to_splat(&cloud.points).map_err(anyhow::Error::msg)?)?;
                        Ok(view)
                    };
                    match run() {
                        Ok(view) => made.lock().unwrap().push((i, view)),
                        Err(e) => { failed.lock().unwrap().get_or_insert(e.context(format!("portal {}", side.view.id))); }
                    }
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap() { return Err(e); }
    for (i, view) in made.into_inner().unwrap() { sides[i].view = view; }
    let mut views: Vec<View> = sides.into_iter().enumerate().filter(|(i, _)| later.binary_search(i).is_err()).map(|(_, s)| s.view).collect();
    views.sort_by(|a, b| a.id.cmp(&b.id));
    let (splats, guessed) = (views.iter().map(|v| v.splats).sum::<usize>(), views.iter().filter(|v| !v.measured).count());
    let mut written = serde_json::to_string_pretty(&Views { version: Views::VERSION, views: views.clone() })?;
    written.push('\n');
    std::fs::write(folder.join(LIST), written)?;
    // The clouds this tool made for portals that are gone.
    for v in old.values().filter_map(|v| v.file.as_ref()).filter(|f| views.iter().all(|v| v.file.as_ref() != Some(f))) {
        let path = folder.join(v);
        if path.is_file() { std::fs::remove_file(path)?; }
    }
    println!("{} views, {} made, {guessed} openings guessed, {splats} splats, {:.1} MB, {:.1?}",
        views.len(), due.len(), (splats * 32) as f64 / 1e6, begin.elapsed());
    if !later.is_empty() { std::process::exit(MORE); }
    Ok(())
}

/// One picture without a graphics card: rays for the room one stands in, the cloud for what is
/// behind the portal, by the client's own way through it.
fn picture(sampler: &Sampler, folder: &Path, id: &str, o: &Options) -> Result<()> {
    const SIZE: [u32; 2] = [1280, 720];
    /// Each pixel is the mean of so many squared.
    const FINE: u32 = 2;
    let views = list(folder).views;
    let view = views.iter().find(|v| v.id == id).with_context(|| format!("no view of {id}"))?;
    let file = view.file.as_ref().context("nothing is seen through it")?;
    let cloud = view.cloud(&std::fs::read(folder.join(file))?).map_err(anyhow::Error::msg)?;
    ensure!(o.eye.len() == 3, "the eye has three numbers");
    let turn = upright(view.front).context("the portal looks up")?;
    let eye = view.at + turn * vec3(-o.eye[0], o.eye[1], o.eye[2]);
    let forward = (view.at + turn * view.middle.extend(0.) - eye).normalize();
    let size = SIZE.map(|n| n * FINE);
    let vp = Mat4::perspective_rh(55_f32.to_radians(), SIZE[0] as f32 / SIZE[1] as f32, 0.05, 500.) * Mat4::look_to_rh(eye, forward, Vec3::Y);
    let portal = view.portal(eye).context("no way through the portal")?;
    let mut frame = Projected::default();
    frame.update(&cloud, portal.view_projection(vp), size, Some(portal.clip_plane()));
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut through = vec![Vec4::ZERO; w * h];
    for row in &frame.instances {
        let pixel = |p: Vec2| (p * vec2(0.5, -0.5) + 0.5) * vec2(w as f32, h as f32);
        let half = vec2(3. * row[4].abs(), 3. * (row[5].abs() + row[7].abs()));
        let middle = vec2(row[0], row[1]);
        let (lo, hi) = (pixel(vec2(middle.x - half.x, middle.y + half.y)), pixel(vec2(middle.x + half.x, middle.y - half.y)));
        for y in (lo.y.floor().max(0.) as usize)..(hi.y.ceil().clamp(0., h as f32) as usize) {
            for x in (lo.x.floor().max(0.) as usize)..(hi.x.ceil().clamp(0., w as f32) as usize) {
                let d = (vec2(x as f32 + 0.5, y as f32 + 0.5) / vec2(w as f32, h as f32) - 0.5) * vec2(2., -2.) - middle;
                let s = d.x / row[4];
                let t = (d.y - s * row[5]) / row[7];
                let r2 = s * s + t * t;
                if r2 < 9. {
                    let c = &mut through[y * w + x];
                    *c = c.lerp(vec4(row[8], row[9], row[10], 1.), row[3] * (-0.5 * r2).exp());
                }
            }
        }
    }
    let inverse = vp.inverse();
    let mut out = vec![Vec3::ZERO; w * h];
    let rows = Mutex::new(out.chunks_mut(w).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..o.threads {
            scope.spawn(|| loop {
                let Some((y, row)) = rows.lock().unwrap().next() else { break };
                for (x, c) in row.iter_mut().enumerate() {
                    let ndc = (vec2(x as f32 + 0.5, y as f32 + 0.5) / vec2(w as f32, h as f32) - 0.5) * vec2(2., -2.);
                    let dir = (inverse.project_point3(ndc.extend(0.5)) - eye).normalize();
                    let (far, seen) = sampler.see(eye, dir, 200.);
                    *c = seen;
                    // The pane, as panes.wgsl sets it in, but for its frame of light.
                    let (from, to) = (turn.inverse() * (eye - view.at), turn.inverse() * dir);
                    let stand = view.standoff + 0.02;
                    let t = (stand * from.z.signum() - from.z) / to.z;
                    if t > 0. && t < far {
                        let edge = view.opening().distance((from + to * t).xy()) - stand;
                        if edge < 0. {
                            let rim = ((edge + 0.24) / 0.24).clamp(0., 1.);
                            let rim = rim * rim * (3. - 2. * rim);
                            *c = filled(through[y * w + x], view.back).lerp(view.film, rim * rim * 0.7);
                        }
                    }
                }
            });
        }
    });
    let byte = |x: f32| {
        let x = x.clamp(0., 1.);
        ((if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1. / 2.4) - 0.055 }) * 255.).round() as u8
    };
    let image = image::RgbaImage::from_fn(SIZE[0], SIZE[1], |x, y| {
        let sum: Vec3 = (0..FINE * FINE).map(|k| out[((y * FINE + k / FINE) * size[0] + x * FINE + k % FINE) as usize]).sum();
        let c = sum / (FINE * FINE) as f32;
        image::Rgba([byte(c.x), byte(c.y), byte(c.z), 255])
    });
    image.save(o.save.as_ref().context("no --save")?)?;
    Ok(())
}
