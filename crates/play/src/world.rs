use anyhow::{Context, Result, bail, ensure};
use glam::{DVec2, DVec3, Vec2, Vec3, vec3};
use gw_scene::{
    character::{
        Root,
        motion::{Body, Frame, Held, Motions, Posture, Traversal},
    },
    streaming::{Cell, Pages},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Wall,
    Guide,
    Item,
    Gate,
    Foe,
    Beacon,
    Hurdle,
    Crate,
    Room,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub kind: Kind,
    pub at: DVec2,
    pub size: Vec3,
    pub color: [u8; 3],
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub patrol: f64,
    #[serde(default)]
    pub hp: u16,
}
impl Object {
    pub fn position(&self, tick: u64) -> DVec2 {
        // Offscreen schedules evaluate at world time, independent of page residency.
        let phase = (tick % 720) as f64 / 360.;
        self.at + DVec2::Y * (1. - (phase - 1.).abs()) * self.patrol
    }
    pub fn contains(&self, p: DVec2, r: f64) -> bool {
        let d = (self.at - p).abs();
        d.x < self.size.x as f64 / 2. + r && d.y < self.size.z as f64 / 2. + r
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct World {
    pub version: u32,
    pub title: String,
    pub spawn: DVec2,
    pub speed: f64,
    pub reach: f64,
    pub weather_ticks: u64,
    pub budget: usize,
    pub cells: Vec<Cell>,
    pub motion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinema: Option<String>,
    #[serde(default, skip_serializing_if = "crate::catalog::Catalog::is_empty")]
    pub catalog: crate::catalog::Catalog,
    pub objects: BTreeMap<String, Object>,
    pub finish: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    pub id: String,
    pub at: DVec2,
    pub size: Vec3,
    pub color: [u8; 3],
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub y: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub props: Vec<Prop>,
    #[serde(skip)]
    pub models: BTreeMap<String, Model>,
}
pub struct Model {
    pub triangles: Vec<([Vec3; 3], [u8; 3])>,
    pub vertices: Vec<Attributes>,
}
pub struct Attributes {
    pub uv: [f32; 2],
    pub normal: Vec3,
    pub pigment: Vec3,
}
pub fn read(root: &Path, name: &str) -> Result<Vec<u8>> {
    ensure!(
        Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
            && !name.contains(['\\', ':']),
        "invalid asset path {name}"
    );
    let p = root
        .join(name)
        .canonicalize()
        .with_context(|| name.to_string())?;
    ensure!(
        p.starts_with(root) && p.is_file() && p.metadata()?.len() <= 16 * 1024 * 1024,
        "invalid project file {name}"
    );
    Ok(fs::read(p)?)
}
pub fn parse<T: serde::de::DeserializeOwned>(root: &Path, name: &str) -> Result<T> {
    serde_json::from_slice(&read(root, name)?).with_context(|| name.to_string())
}
fn valid_size(v: Vec3) -> bool {
    v.is_finite() && v.min_element() > 0. && v.max_element() < 10000.
}
fn page(root: &Path, key: &str, painted: bool) -> Result<(Page, usize)> {
    let mut page: Page = parse(root, key)?;
    let mut size =
        std::mem::size_of::<Page>() + page.props.capacity() * std::mem::size_of::<Prop>();
    let mut names = BTreeSet::new();
    for p in &page.props {
        ensure!(
            p.at.is_finite()
                && p.y.is_finite()
                && valid_size(p.size)
                && !p.id.is_empty()
                && names.insert(p.id.clone()),
            "{key}: invalid or duplicate prop {}",
            p.id
        );
        size += p.id.len();
        if let Some(path) = &p.model {
            size += path.len();
            if page.models.contains_key(path) {
                continue;
            }
            let cache = data(root).join("cache");
            let bytes = read(root, path)?;
            let mut vertices = Vec::new();
            let mesh = if painted {
                let (model, _) = gw_assets::rigid::load_painted(&cache, &bytes)
                    .map_err(anyhow::Error::msg)
                    .with_context(|| path.to_string())?;
                vertices = model
                    .mesh
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Attributes {
                        normal: model.normals.get(i).copied().unwrap_or_default().into(),
                        uv: model.uv.get(i).copied().unwrap_or([v[0], v[1]]),
                        pigment: vec3(v[3], v[4], v[5]),
                    })
                    .collect();
                size += vertices.capacity() * std::mem::size_of::<Attributes>();
                model.mesh
            } else {
                gw_assets::rigid::load(&cache, &bytes)
                    .map_err(anyhow::Error::msg)
                    .with_context(|| path.to_string())?
                    .0
            };
            let mut tris = vec![];
            for t in mesh.as_chunks::<3>().0 {
                tris.push((
                    std::array::from_fn(|i| vec3(t[i][0], t[i][1], t[i][2])),
                    std::array::from_fn(|i| (t[0][i + 3].sqrt() * 255.) as u8),
                ));
            }
            ensure!(!tris.is_empty(), "{path}: empty GLB");
            size += tris.capacity() * std::mem::size_of::<([Vec3; 3], [u8; 3])>() + path.len();
            page.models.insert(
                path.clone(),
                Model {
                    triangles: tris,
                    vertices,
                },
            );
        }
    }
    Ok((page, size))
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub tick: u64,
    pub at: DVec2,
    pub origin: DVec2,
    pub yaw: f32,
    pub flags: BTreeSet<String>,
    pub hits: BTreeMap<String, u16>,
    pub message: String,
    pub until: u64,
    pub body: Body,
    #[serde(default)]
    pub cast: BTreeMap<String, crate::cast::Live>,
    #[serde(default)]
    pub speaking: Option<(String, u64)>,
    pub attack: u64,
    pub stun: u64,
    pub hp: u16,
    pub leap: Option<(Traversal, u32)>,
    pub carried: Option<String>,
    pub props: BTreeMap<String, Held>,
    #[serde(default)]
    pub prop_yaw: BTreeMap<String, f32>,
}
pub struct Game {
    pub root: PathBuf,
    pub config: World,
    pub state: State,
    pub pages: Pages<Page>,
    pub files: BTreeMap<String, String>,
    pub(crate) motions: Motions,
    pub look: Option<crate::cast::Look>,
    pub cast: crate::cast::Cast,
    cut: BTreeSet<String>,
}
fn xyz(p: DVec2) -> Vec3 {
    vec3(p.x as f32, 0., p.y as f32)
}
impl State {
    pub fn local(&self, p: DVec2) -> Vec3 {
        xyz(p - self.origin)
    }
    pub fn position(&self, id: &str, o: &Object) -> DVec2 {
        self.props.get(id).map_or_else(
            || o.position(self.tick),
            |p| self.origin + DVec2::new(p.at.x as f64, p.at.z as f64),
        )
    }
}
impl Game {
    pub fn open(dir: &Path) -> Result<Self> {
        let root = dir.canonicalize()?;
        let config = parse(&root, "world.json")?;
        Self::load(root, config, None)
    }
    pub fn load(root: PathBuf, config: World, saved: Option<State>) -> Result<Self> {
        use Kind::*;
        ensure!(
            config.version == 1
                && (0.1..=10.).contains(&config.speed)
                && (0.2..=4.).contains(&config.reach)
                && config.weather_ticks > 0
                && config.spawn.is_finite()
                && config.objects.contains_key(&config.finish),
            "invalid world version, physics, weather or finish ID"
        );
        let mut names = BTreeSet::new();
        for (id, o) in &config.objects {
            ensure!(
                !id.is_empty()
                    && id != "player"
                    && o.at.is_finite()
                    && valid_size(o.size)
                    && o.patrol.is_finite()
                    && o.needs.iter().all(|k| config.objects.contains_key(k))
                    && (o.kind != Foe || o.hp > 0),
                "bad object {id}, check dimensions, needs and hp"
            );
        }
        config.catalog.validate(&config.objects)?;
        for cell in &config.cells {
            cell.validate(&mut names).map_err(anyhow::Error::msg)?;
        }
        let mut files = BTreeMap::new();
        let mut add = |path: &str| -> Result<()> {
            files.insert(
                path.to_owned(),
                format!("{:x}", Sha256::digest(read(&root, path)?)),
            );
            Ok(())
        };
        add("world.json")?;
        add(&config.motion)?;
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Library {
            Legacy(Vec<Vec<Frame>>),
            Captured {
                clips: Vec<Vec<Frame>>,
                posture: Vec<Vec<Posture>>,
            },
        }
        let motions = match parse(&root, &config.motion)? {
            Library::Legacy(clips) => Motions::new(clips),
            Library::Captured { clips, posture } => {
                Motions::new(clips).and_then(|m| m.with_posture(posture))
            }
        }
        .context("invalid motion library")?;
        let mut cast = crate::cast::Cast::default();
        let look = if let Some(file) = &config.cinema {
            add(file)?;
            let l: crate::cast::Look = parse(&root, file)?;
            l.validate(&config)?;
            add(&l.materials)?;
            for path in l
                .assets
                .iter()
                .chain(l.actors.values())
                .chain(l.speech.values())
            {
                add(path)?;
            }
            cast = crate::cast::Cast::load(&root, &l)?;
            Some(l)
        } else {
            None
        };
        // Preflight references without retaining distant geometry.
        for key in names {
            add(&key)?;
            let p: Page = parse(&root, &key)?;
            for prop in p.props {
                if let Some(model) = prop.model {
                    add(&model)?;
                }
            }
        }
        let dir = root.clone();
        let painted = config.cinema.is_some();
        let pages = Pages::new(config.budget, move |key| {
            page(&dir, key, painted).map_err(|e| format!("{e:#}"))
        });
        let restored = saved.is_some();
        let state = saved.unwrap_or_else(|| State {
            at: config.spawn,
            origin: config.spawn,
            hp: 5,
            ..Default::default()
        });
        ensure!(
            state.at.is_finite()
                && state.origin.is_finite()
                && state.yaw.is_finite()
                && state.tick < 1 << 54
                && state
                    .carried
                    .as_ref()
                    .is_none_or(|k| state.props.contains_key(k))
                && state.props.iter().all(|(k, p)| config
                    .objects
                    .get(k)
                    .is_some_and(|o| o.kind == Crate)
                    && p.at.is_finite()
                    && p.velocity.is_finite())
                && state
                    .prop_yaw
                    .iter()
                    .all(|(k, y)| state.props.contains_key(k) && y.is_finite())
                && state
                    .flags
                    .iter()
                    .chain(state.hits.keys())
                    .chain(state.props.keys())
                    .chain(state.carried.iter())
                    .all(|k| config.objects.contains_key(k)),
            "save refers to a missing object or invalid position"
        );

        let mut g = Self {
            config,
            state,
            root,
            pages,
            files,
            motions,
            look,
            cast,
            cut: BTreeSet::new(),
        };
        ensure!(
            g.state.leap.is_some() || g.blocker(g.state.at).is_none(),
            "player inside a solid"
        );
        g.stream(true)?;
        if !restored
            || g.look.as_ref().is_some_and(|l| {
                l.actors.iter().any(|(k, file)| {
                    g.state
                        .cast
                        .get(k)
                        .and_then(|live| live.pose.as_ref())
                        .is_none_or(|pose| pose.bones.len() != g.cast.actors[file].rig.pivots.len())
                })
            })
        {
            g.pose(None)?;
        }
        Ok(g)
    }
    pub fn validate_pages(&self) -> Result<()> {
        fn max_bytes(c: &Cell, sizes: &BTreeMap<String, usize>) -> usize {
            sizes[&c.page].max(c.children.iter().map(|child| max_bytes(child, sizes)).sum())
        }
        let mut sizes = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for c in &self.config.cells {
            c.validate(&mut keys).map_err(anyhow::Error::msg)?;
        }
        for k in keys {
            let n = page(&self.root, &k, self.look.is_some())?.1;
            sizes.insert(k, n);
        }
        let maximum: usize = self.config.cells.iter().map(|c| max_bytes(c, &sizes)).sum();
        ensure!(
            maximum <= self.config.budget,
            "page budget must be at least {maximum} bytes"
        );
        Ok(())
    }
    pub fn stream(&mut self, wait: bool) -> Result<bool> {
        let eye = DVec3::new(self.state.at.x, 0., self.state.at.y);
        let mut cut = BTreeSet::new();
        for c in &self.config.cells {
            c.cut(eye, &mut cut)
        }
        if cut != self.cut {
            self.pages
                .request(cut.clone())
                .map_err(anyhow::Error::msg)?;
            self.cut = cut;
        }
        self.pages.poll(wait).map_err(anyhow::Error::msg)
    }
    pub fn observe(&self) -> Value {
        let s = &self.state;
        let residents: BTreeMap<_, _> = self
            .config
            .objects
            .iter()
            .filter(|(_, o)| o.kind == Kind::Guide)
            .map(|(id, o)| (id, o.position(s.tick)))
            .collect();
        json!({"inventory":self.config.catalog.inventory(&s.flags),"tick":s.tick,"at":s.at,"yaw":s.yaw,"flags":s.flags,"hp":s.hp,"hits":s.hits,"message":s.message,
        "complete":s.flags.contains(&self.config.finish),"carried":s.carried,"residents":residents,
        "room":self.room(),"weather":if self.rain(){"rain"}else{"clear"},"clip":s.body.clip,"traversing":s.leap.is_some()})
    }
    pub fn room(&self) -> Option<&str> {
        self.config
            .objects
            .iter()
            .find(|(_, o)| o.kind == Kind::Room && o.contains(self.state.at, 0.))
            .map(|(k, _)| k.as_str())
    }
    pub fn rain(&self) -> bool {
        (self.state.tick / self.config.weather_ticks).is_multiple_of(2) && self.room().is_none()
    }
    pub fn blocker(&self, p: DVec2) -> Option<&str> {
        self.config
            .objects
            .iter()
            .find(|(k, o)| match o.kind {
                Kind::Wall | Kind::Hurdle => o.contains(p, 0.21),
                Kind::Gate => !self.state.flags.contains(*k) && o.contains(p, 0.21),
                Kind::Crate => {
                    self.state.carried.as_ref() != Some(*k)
                        && self.state.position(k, o).distance(p) < 0.42
                }
                _ => false,
            })
            .map(|(k, _)| k.as_str())
    }
    pub fn probe(&self, to: DVec2) -> Value {
        let delta = to - self.state.at;
        let n = (delta.length() / 0.08).ceil() as u32;
        if n > 100000 {
            return json!({"error":"probe exceeds 8 km"});
        }
        for i in 1..=n {
            let p = self.state.at + delta * (i as f64 / n as f64);
            if let Some(id) = self.blocker(p) {
                let o = &self.config.objects[id];
                let needs: Vec<_> = o
                    .needs
                    .iter()
                    .filter(|k| !self.state.flags.contains(*k))
                    .collect();
                return json!({"clear":false,"at":p,"blocked_by":id,"kind":o.kind,"missing":needs});
            }
        }
        json!({"clear":true})
    }
    pub fn nearest(&self) -> Option<String> {
        let s = &self.state;
        self.config
            .objects
            .iter()
            .filter(|(id, o)| {
                !matches!(o.kind, Kind::Wall | Kind::Room)
                    && (!s.flags.contains(*id) || o.kind == Kind::Hurdle)
            })
            .map(|(id, o)| (id, s.position(id, o).distance(s.at)))
            .filter(|(_, d)| *d <= self.config.reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id.clone())
    }
    fn interact(&mut self) -> Result<()> {
        use Kind::*;
        if let Some(id) = self.state.carried.clone() {
            let at = self.state.at
                + DVec2::new(
                    -(self.state.yaw as f64).sin(),
                    (self.state.yaw as f64).cos(),
                ) * 0.82;
            // Release at the wrists. Choose a gentle horizontal impulse for the
            // actual drop height, and sweep the path before letting go.
            let object = &self.config.objects[&id];
            let from = self.state.position(&id, object);
            if (0..=10).any(|i| self.blocker(from.lerp(at, i as f64 / 10.)).is_some()) {
                self.state.message = "No space to drop".into();
                return Ok(());
            }
            let held = self.state.props.get_mut(&id).unwrap();
            let height = (held.at.y - object.size.y * 0.5).max(0.);
            let flight = (2. * height / 9.81).sqrt().max(1. / 60.);
            held.velocity = (xyz(at - from) / flight).clamp_length_max(2.5);
            self.state.carried = None;
            self.state.message = format!("Dropped {id}");
            return Ok(());
        }
        let Some(id) = self.nearest() else {
            self.state.message = "Move closer".into();
            return Ok(());
        };
        let o = &self.config.objects[&id];
        if let Some(need) = o.needs.iter().find(|n| !self.state.flags.contains(*n)) {
            self.state.message = format!("First find {need}");
            return Ok(());
        }
        if o.kind != Hurdle
            && let Some(block) = self.probe(self.state.position(&id, o))["blocked_by"].as_str()
            && block != id
        {
            self.state.message = format!("Blocked by {block}");
            return Ok(());
        }
        if o.kind == Hurdle {
            let d = (o.at - self.state.at).normalize_or_zero();
            let lip = self.state.local(o.at) + Vec3::Y * o.size.y;
            let to = o.at + d * (0.6 + o.size.x.min(o.size.z) * 0.5) as f64;
            let mut clear = self.blocker(to).is_none();
            for i in 1..20 {
                if self
                    .blocker(self.state.at.lerp(to, i as f64 / 20.))
                    .is_some_and(|k| k != id)
                {
                    clear = false
                }
            }
            if let Some(t) = Traversal::plan(
                self.state.local(self.state.at),
                lip,
                self.state.local(to),
                clear,
            ) {
                self.state.leap = Some((t, 0));
            } else {
                self.state.message = "Landing blocked".into();
                return Ok(());
            }
        }
        let s = &mut self.state;
        match o.kind {
            Crate => {
                let at = s.local(o.at) + Vec3::Y * (o.size.y * 0.5);
                s.props.entry(id.clone()).or_insert(Held {
                    at,
                    velocity: Vec3::ZERO,
                });
                s.carried = Some(id);
                s.message = "Carrying crate".into();
                return Ok(());
            }
            Foe => {
                if s.attack > s.tick {
                    return Ok(());
                }
                s.attack = s.tick + 18;
                let damage = s.hits.entry(id.clone()).or_default();
                *damage += 1;
                if *damage < o.hp {
                    s.message = format!("Strike! {} left", o.hp - *damage);
                    s.stun = s.tick + 8;
                    let damage = match self.config.catalog.get(&id) {
                        Some(crate::catalog::Definition::Enemy { damage, .. }) => *damage,
                        _ => 1,
                    };
                    s.hp = s.hp.saturating_sub(damage);
                    s.body.impulse(1, -Vec3::X * 4.);
                    if s.hp == 0 {
                        s.message = "Defeated. R to restart or F9 to restore.".into();
                        s.until = u64::MAX;
                    }
                    return Ok(());
                }
            }
            _ => {}
        }
        if o.kind == Guide {
            s.speaking = Some((id.clone(), s.tick));
        }
        s.flags.insert(id);
        s.message = o.line.clone();
        Ok(())
    }
    fn pose(&mut self, reach: Option<Vec3>) -> Result<()> {
        let rain = self.rain();
        let s = &mut self.state;
        let mut root = Root {
            at: s.local(s.at),
            yaw: s.yaw,
        };
        if let Some((t, n)) = s.leap {
            root.at = t.sample(n).0;
        }
        let ht = self
            .look
            .as_ref()
            .map_or(1.8, |l| self.cast.actors[&l.actors["player"]].rig.height);
        let center = crate::cast::carry(root, ht);
        let hands = s.carried.as_ref().map_or([reach; 2], |id| {
            let grip = gw_scene::character::performer::BoxGrip {
                center,
                size: self.config.objects[id].size,
            };
            [true, false].map(|left| Some(center + root.rotation() * grip.socket(left)))
        });
        let wind = if rain { vec3(2., 0., -3.) } else { Vec3::ZERO };
        let ground = root.at.y;
        s.body
            .solve(
                root,
                &self.motions,
                hands,
                if s.stun > s.tick { 0.08 } else { 1. },
                |_| ground,
                wind,
            )
            .context("invalid motion")?;
        for (id, p) in &mut s.props {
            let holding = s.carried.as_ref() == Some(id);
            let floor = self.config.objects[id].size.y * 0.5;
            if holding {
                s.prop_yaw.insert(id.clone(), s.yaw);
            }
            if !p.step(holding.then_some(center), 1.3, floor) && holding {
                s.carried = None;
            }
            if !holding && p.at.y <= floor {
                p.velocity.x = 0.;
                p.velocity.z = 0.;
            }
        }
        self.animate(root, reach, wind)
    }
    pub fn step(&mut self, stick: Vec2, accept: bool) -> Result<()> {
        ensure!(
            stick.is_finite() && stick.length_squared() <= 1.0001,
            "stick outside unit circle"
        );
        if self.state.hp == 0 {
            bail!("defeated, restart or load a save")
        }
        self.state.tick += 1;
        if self.state.tick >= self.state.until {
            self.state.message.clear();
        }
        if accept && self.state.leap.is_none() {
            self.state.until = self.state.tick + 160;
            self.interact()?;
        }
        let mut reach = None;
        if let Some((path, n)) = self.state.leap {
            let (at, goal) = path.sample(n + 1);
            reach = goal;
            self.state.at = self.state.origin + DVec2::new(at.x as f64, at.z as f64);
            self.state.leap = (n + 1 < path.duration).then_some((path, n + 1));
        } else {
            let delta = stick.as_dvec2() * self.config.speed / 60.;
            if stick.length_squared() > 0.0001 {
                let delta = -stick.x.atan2(stick.y) - self.state.yaw;
                self.state.yaw += delta.sin().atan2(delta.cos()).clamp(-0.21, 0.21);
            }
            for part in [DVec2::new(delta.x, 0.), DVec2::new(0., delta.y)] {
                let p = self.state.at + part;
                if self.blocker(p).is_none() {
                    self.state.at = p
                }
            }
            if self.state.at.distance(self.state.origin) > 128. {
                let delta = self.state.local(self.state.at);
                for p in self.state.props.values_mut() {
                    p.at -= delta;
                }
                self.state.origin = self.state.at;
                self.state.body = Body::default();
            }
        }
        self.pose(reach)?;
        self.stream(false)?;
        Ok(())
    }
}

pub fn data(root: &Path) -> PathBuf {
    if root.join("controls.json").is_file() {
        let dir = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let package = fs::read(root.join("dependencies.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["starter"].as_str().map(str::to_owned))
            .unwrap_or_default();
        return dir
            .join(".gamewright")
            .join(format!("{:x}", Sha256::digest(package.as_bytes())));
    }
    root.join(".gw")
}
impl Game {
    pub fn refresh(&mut self) -> Result<bool> {
        self.refresh_with(|_| Ok(()))
    }
    pub fn refresh_with(&mut self, prepare: impl FnOnce(&Self) -> Result<()>) -> Result<bool> {
        for (path, hash) in &self.files {
            if format!("{:x}", Sha256::digest(read(&self.root, path)?)) != *hash {
                let new = Self::load(
                    self.root.clone(),
                    parse(&self.root, "world.json")?,
                    Some(self.state.clone()),
                )?;
                new.validate_pages()?;
                prepare(&new)?;
                *self = new;
                return Ok(true);
            }
        }
        Ok(false)
    }
}
