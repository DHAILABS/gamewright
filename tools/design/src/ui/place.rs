//! The place view: a place file drawn by the game renderer, its rooms by id in
//! the left panel, a flat plan of the same rooms, an inspector and hand-tweaking
//! of placed marks into the plan's tweak file.
use super::{edit, notes, *};
use crate::place::{self, Connection, Model, Room};
use glam::{Affine3A, Mat4, Quat, Vec3, Vec3Swizzles, vec3};
use gw_assets::blockout::{
    Level, Marker, Snap, Way,
    notes::{self as blockout_notes, Note, NoteState},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use world_viewer::{
    desktop::{
        Quality,
        level::{Body, EYE, LevelStage, floor_at, forward, start, turned, walk_on, walking_eye},
    },
    landscape::Sight,
    renderer::{DESIGN_SIZE, Renderer},
    waiting::{self, Progress},
};

/// The walk camera keeps the design aspect ratio, so the picture does too.
const ASPECT: f32 = DESIGN_SIZE.x / DESIGN_SIZE.y;
/// Largest picture drawn for the view, in pixels.
const MAX_WIDTH: f32 = 1920.;
/// Largest picture with Fast on, scaled up to fill the view.
const FAST_WIDTH: f32 = 1280.;
/// How often the file is checked for a new version.
const CHECK: Duration = Duration::from_millis(800);
/// How long an in-view notice stays visible.
const NOTICE: Duration = Duration::from_secs(5);
/// Walking speed on foot, in metres per second, and while holding Shift.
const WALK_SPEED: f32 = 2.8;
const RUN_SPEED: f32 = 6.;
const LOWER: Color32 = rgb(58, 79, 104);
const UPPER: Color32 = rgb(122, 108, 82);
/// Connection pins, one colour and shape per kind.
const ENTRY: Color32 = rgb(92, 214, 140);
const EXIT: Color32 = rgb(240, 96, 96);
const LINK: Color32 = rgb(110, 170, 255);
/// Pins stand this far over the floor at their end.
const PIN: f32 = 2.4;
/// Colours for selectable `light:`, `effect:` and `spawn` marker glyphs and plan models.
const LIGHT_GLYPH: Color32 = rgb(255, 224, 112);
const EFFECT_GLYPH: Color32 = rgb(120, 224, 244);
const SPAWN_GLYPH: Color32 = rgb(120, 232, 198);
const CRACK_GLYPH: Color32 = rgb(189, 213, 122);
const ROUTE_GLYPH: Color32 = rgb(244, 128, 104);
const MODEL_PLAN: Color32 = rgb(210, 175, 130);

#[derive(PartialEq, Clone, Copy)]
pub(super) enum Tab {
    View,
    Plan,
}

struct Gpu {
    renderer: Renderer,
    stage: LevelStage,
    /// Whether the stage holds the level with its ceilings.
    ceilings: bool,
}

/// What the picture on screen shows, to draw again only when it changes.
#[derive(PartialEq, Clone, Copy)]
struct Shown {
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    size: [u32; 2],
    version: u64,
    cut: Option<f32>,
    ceilings: bool,
    clock: f32,
    models: u64,
    lit: bool,
    shadows: bool,
    lantern: bool,
    water_reflection: bool,
    selected_mark: Option<usize>,
    drag: u64,
}

#[derive(Clone, Copy)]
struct Settings {
    full_detail: bool,
    sight: Sight,
    walking: bool,
    lit: bool,
    shadows: bool,
    ceilings: bool,
    cut: Option<f32>,
}

impl Gpu {
    fn build(model: &Model, settings: Settings, progress: &Progress) -> anyhow::Result<Self> {
        progress.step("Preparing graphics");
        let mut renderer = Renderer::headless()?;
        let p = Some(progress);
        let mut stage =
            LevelStage::new_with_progress(&mut renderer, &model.level, Quality::High, p)?;
        if settings.full_detail {
            stage.set_detail_levels(false);
            stage.set_cull_pixels(0.);
        }
        stage.set_models_with_progress(&renderer, &model.models, p)?;
        stage.set_surfaces_with_progress(&renderer, &model.surfaces, p);
        stage.set_lighting(&model.lighting);
        stage.set_placed_effects_with_progress(&renderer, &model.effects, p);
        let mut gpu = Self {
            renderer,
            stage,
            ceilings: true,
        }
        .configure(model, settings)?;
        // A first submission can compile driver pipelines. Keep that wait
        // here too. Pictures retain their original first frame and clock.
        if std::env::var_os("GW_DESIGN_PICTURE").is_none() {
            progress.step("Preparing the first view");
            gpu.stage.set_lit(settings.lit);
            gpu.stage.set_shadows(settings.shadows);
            gpu.stage.set_water_reflection(settings.walking);
            gpu.stage.set_effects(if settings.walking {
                world_viewer::desktop::level::Effects::All
            } else {
                world_viewer::desktop::level::Effects::Lights
            });
            gpu.stage
                .draw(&gpu.renderer, None, settings.sight, 0., |_| {});
            gpu.renderer.device().poll(wgpu::Maintain::Wait);
            gpu.renderer.reset_history();
        }
        Ok(gpu)
    }

    fn configure(mut self, model: &Model, settings: Settings) -> anyhow::Result<Self> {
        self.stage.set_cut(&self.renderer, settings.cut);
        if self.ceilings != settings.ceilings {
            self.stage
                .replace(&self.renderer, model.ceilings.level(settings.ceilings)?)?;
            self.ceilings = settings.ceilings;
        }
        Ok(self)
    }
}

const _: () = {
    fn send<T: Send>() {}
    let _ = send::<Gpu>;
    let _ = send::<Arc<Model>>;
};

// Publish the model and its matching GPU together on reload. On first open
// publish the model early so the map and inspector can be used immediately.
struct Update {
    model: Option<Arc<Model>>,
    gpu: Option<Result<Box<Gpu>, String>>,
}

struct Job {
    rx: mpsc::Receiver<Result<Update, String>>,
    progress: Progress,
    started: Instant,
    keep: Option<(String, usize)>,
    // Queued work can check whether its receiver was superseded.
    _wanted: Arc<()>,
}

impl Job {
    fn start(
        gate: Arc<Mutex<()>>,
        path: &Path,
        keep: Option<(String, usize)>,
        work: impl FnOnce(&Progress) -> anyhow::Result<Update> + Send + 'static,
    ) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let progress = Progress::new();
        progress.title(&format!("Opening {}", name.trim_end_matches(".plan")));
        progress.step("Preparing the place");
        let (tx, rx) = mpsc::channel();
        let report = progress.clone();
        let wanted = Arc::new(());
        let current = Arc::downgrade(&wanted);
        std::thread::spawn(move || {
            // Never build several replacement renderers at once during a burst of saves.
            let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
            if current.strong_count() > 0 {
                let _ = tx.send(work(&report).map_err(|e| format!("{e:#}")));
            }
        });
        Self {
            rx,
            progress,
            started: Instant::now(),
            keep,
            _wanted: wanted,
        }
    }

    fn result(&self, wait: bool) -> Option<Result<Update, String>> {
        let value = if wait {
            self.rx.recv().ok()
        } else {
            match self.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return None,
                other => other.ok(),
            }
        };
        Some(value.unwrap_or_else(|| Err("The place worker stopped unexpectedly".into())))
    }
}

/// Editor state saved before entering walk mode, restored on Escape.
#[derive(Clone)]
struct Saved {
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    lit: bool,
    shadows: bool,
    cut: Option<f32>,
    ceilings: bool,
    selected: Option<String>,
    way: Option<String>,
    end: usize,
    placed: Option<usize>,
    mark: Option<usize>,
    note: Option<String>,
}

/// Active first-person walk state in the 3D view.
struct Walk {
    body: Body,
    lantern: bool,
    saved: Saved,
}

pub(super) struct PlaceView {
    pub record: String,
    path: PathBuf,
    names: BTreeMap<String, String>,
    model: Result<Arc<Model>, String>,
    version: u64,
    stamp: Option<SystemTime>,
    tweak_stamp: Option<SystemTime>,
    terrain_stamps: Vec<(PathBuf, Option<SystemTime>)>,
    checked: Instant,
    loaded: String,
    pub selected: Option<String>,
    /// The connection selected instead of a room, and which end is looked at.
    pub way: Option<String>,
    end: usize,
    /// The placed model selected instead, by index in `Models::placed`.
    pub placed: Option<usize>,
    /// A selected `light:` or `spawn` mark, by index in `Level::markers`.
    pub mark: Option<usize>,
    /// A selected note, by its id (`n-N`).
    pub note: Option<String>,
    notes_state: notes::NotesState,
    edit: edit::EditState,
    drag_rev: u64,
    reloading: Option<Job>,
    gate: Arc<Mutex<()>>,
    pub tab: Tab,
    band: Option<usize>,
    /// The height above which the 3D view leaves the level out, to see into
    /// rooms under ceilings.
    pub cut: Option<f32>,
    /// Whether ceilings are drawn: faces of palette entries named `ceiling…`.
    pub ceilings: bool,
    /// Draw every model at once, not only those of the rooms selected or
    /// near the eye.
    pub all_models: bool,
    detail: f32,
    /// Draw by the plan's lights, ambient and fog instead of the flat
    /// working light, and let the nearest lights cast shadows.
    pub lit: bool,
    pub shadows: bool,
    /// Draw the view at most `FAST_WIDTH` pixels wide and scale it up.
    pub fast: bool,
    /// Draw every model at full detail: no lighter versions far away and no
    /// small things left out. Read when the view first draws.
    pub full_detail: bool,
    /// Which placed models are drawn, `None` for all, counted up on change.
    pub mask: Option<Vec<bool>>,
    masks: u64,
    /// Milliseconds each of the last frames took to draw and read back.
    pub costs: Vec<f32>,
    /// Seconds the models' clips have played, and as last drawn.
    clock: f32,
    drawn: f32,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    walk: Option<Walk>,
    notice: Option<(String, Instant)>,
    gpu: Option<Result<Box<Gpu>, String>>,
    texture: Option<TextureHandle>,
    relief: Option<TextureHandle>,
    shown: Option<Shown>,
    plan: Option<(glam::Vec2, f32)>,
    search: String,
}

impl PlaceView {
    pub fn open(place: &Place) -> Self {
        let path = PathBuf::from(&place.path);
        let mut view = Self {
            record: place.record.clone(),
            names: place.names.clone(),
            model: Err(String::new()),
            version: 0,
            stamp: None,
            tweak_stamp: None,
            terrain_stamps: vec![],
            checked: Instant::now(),
            loaded: String::new(),
            selected: None,
            way: None,
            end: 0,
            placed: None,
            mark: None,
            note: None,
            notes_state: notes::NotesState::default(),
            edit: edit::EditState::new(None),
            drag_rev: 0,
            reloading: None,
            gate: Default::default(),
            tab: Tab::View,
            band: None,
            cut: None,
            ceilings: true,
            all_models: false,
            detail: std::env::var("GW_DESIGN_DETAIL")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|d| (0.5..=2.).contains(d))
                .unwrap_or(1.),
            lit: false,
            shadows: false,
            fast: true,
            full_detail: false,
            mask: None,
            masks: 0,
            costs: vec![],
            clock: 0.,
            drawn: 0.,
            eye: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            walk: None,
            notice: None,
            gpu: None,
            texture: None,
            relief: None,
            shown: None,
            plan: None,
            search: String::new(),
            path,
        };
        view.start_reload(None);
        view
    }
    pub fn matches(&self, place: &Place) -> bool {
        self.record == place.record && self.path.as_os_str() == place.path.as_str()
    }
    /// Take new names from the adapter without reading the file again.
    pub fn rename(&mut self, place: &Place) {
        self.names = place.names.clone();
    }
    fn apply_loaded(
        &mut self,
        loaded: Result<Arc<Model>, String>,
        elapsed: Duration,
        keep: Option<(String, usize)>,
    ) {
        let read = loaded.as_ref().ok().and_then(|m| m.read.clone());
        let notes_rel = read
            .as_ref()
            .and_then(|r| r.plan.notes.as_deref())
            .map(str::to_owned);
        if loaded.is_ok() {
            self.terrain_stamps.clear();
            if let Some(t) = read.as_ref().and_then(|r| r.plan.terrain.as_ref()) {
                let dir = self.path.parent().unwrap_or(Path::new("."));
                for name in t
                    .file
                    .iter()
                    .chain(&t.regions)
                    .chain(&t.scene)
                    .chain(&t.colour)
                {
                    let path = dir.join(name);
                    let time = mtime(&path);
                    self.terrain_stamps.push((path, time));
                }
            }
        }
        self.edit.sync(read);
        self.tweak_stamp = self.edit.tweak_path().and_then(mtime);
        self.notes_state.sync_path(&self.path, notes_rel.as_deref());
        if let Some(id) = &self.note
            && !self.notes_state.file.notes.iter().any(|n| n.id == *id)
        {
            self.note = None;
        }
        self.relief = None;
        self.model = loaded;
        self.version += 1;
        self.loaded = format!("Read in {} ms", elapsed.as_millis());
        if let Some((path, nth)) = keep {
            if !self.select_mark_path_nth(&path, nth, false) {
                self.placed = None;
                self.mark = None;
            }
        } else if let Ok(model) = &self.model {
            if let Some(id) = &self.selected
                && model.room(id).is_none()
            {
                self.selected = None;
            }
            if let Some(n) = self.placed
                && n >= model.models.placed.len()
            {
                self.placed = None;
            }
            if let Some(idx) = self.mark
                && !model.level.markers.get(idx).is_some_and(is_glyph_mark)
            {
                self.mark = None;
            }
        }
    }
    fn settings(&self) -> Settings {
        Settings {
            full_detail: self.full_detail,
            sight: self.sight(),
            walking: self.walking(),
            lit: self.lit,
            shadows: self.shadows,
            ceilings: self.ceilings,
            cut: self.cut,
        }
    }

    fn start_reload(&mut self, keep: Option<(String, usize)>) {
        self.stamp = mtime(&self.path);
        for (path, time) in &mut self.terrain_stamps {
            *time = mtime(path);
        }
        self.tweak_stamp = self.edit.tweak_path().and_then(mtime);
        let path = self.path.clone();
        let settings = self.settings();
        let rebuild = self.gpu.is_some() || (self.version > 0 && self.tab == Tab::View);
        // Walking on the old view while the new one builds needs room for both.
        // A large place's view takes several GB of shared GPU memory, so on a
        // tight machine release the old view first and show the waiting screen.
        if rebuild
            && matches!(self.gpu, Some(Ok(_)))
            && !room_for_second_view(
                std::fs::read_to_string("/proc/meminfo").ok().as_deref(),
                own_gpu_bytes(),
            )
            && let Some(Ok(old)) = self.gpu.take()
        {
            self.shown = None;
            std::thread::spawn(move || drop(old));
        }
        // Replacing the receiver makes it impossible to publish an older result.
        self.reloading = Some(Job::start(self.gate.clone(), &self.path, keep, move |p| {
            let model = Arc::new(place::load_with_progress(&path, Some(p))?);
            let gpu = rebuild.then(|| {
                Gpu::build(&model, settings, p)
                    .map(Box::new)
                    .map_err(|e| format!("{e:#}"))
            });
            Ok(Update {
                model: Some(model),
                gpu,
            })
        }));
    }

    fn ensure_gpu(&mut self) {
        if self.reloading.is_some() || self.model.is_err() {
            return;
        }
        match &self.gpu {
            Some(Ok(g)) if g.ceilings == self.ceilings && g.stage.cut() == self.cut => return,
            Some(Err(_)) => return,
            _ => {}
        }
        let model = self.model.as_ref().unwrap().clone();
        self.shown = None;
        let settings = self.settings();
        let existing = self.gpu.take().and_then(Result::ok);
        self.reloading = Some(Job::start(self.gate.clone(), &self.path, None, move |p| {
            let gpu = match existing {
                Some(gpu) => {
                    p.step("Updating the view");
                    gpu.configure(&model, settings)?
                }
                None => Gpu::build(&model, settings, p)?,
            };
            Ok(Update {
                model: None,
                gpu: Some(Ok(Box::new(gpu))),
            })
        }));
    }

    fn poll_reload(&mut self, wait: bool) {
        let Some(job) = &self.reloading else { return };
        let Some(result) = job.result(wait) else {
            return;
        };
        let job = self.reloading.take().unwrap();
        let first = self.version == 0;
        match result {
            Ok(update) => {
                if let Some(model) = update.model {
                    self.apply_loaded(Ok(model), job.started.elapsed(), job.keep);
                    if first {
                        self.home();
                    }
                }
                if let Some(Ok(old)) = std::mem::replace(&mut self.gpu, update.gpu) {
                    // Device teardown may wait on outstanding submissions.
                    std::thread::spawn(move || drop(old));
                }
                self.shown = None;
            }
            Err(e) if self.model.is_ok() && self.gpu.is_none() => self.gpu = Some(Err(e)),
            Err(e) => self.apply_loaded(Err(e), job.started.elapsed(), job.keep),
        }
    }

    // Only the offscreen picture loop and tests may wait synchronously.
    pub(super) fn wait_for_plan(&mut self) {
        self.poll_reload(true);
    }

    pub(super) fn failure(&self) -> Option<&str> {
        self.model
            .as_ref()
            .err()
            .or_else(|| self.gpu.as_ref()?.as_ref().err())
            .map(String::as_str)
    }

    pub(super) fn opening(&mut self, ctx: &Context) -> Option<waiting::Snapshot> {
        if self.version != 0 {
            return None;
        }
        // Picture mode resolves the requested place and camera before
        // the first frame, even if this worker finished immediately.
        if std::env::var_os("GW_DESIGN_PICTURE").is_none() {
            self.refresh(ctx);
        }
        self.reloading.as_ref().map(|j| j.progress.snapshot())
    }

    /// Keep checking the plan and its companions even during a long build.
    fn refresh(&mut self, ctx: &Context) {
        if self.checked.elapsed() >= CHECK || self.reloading.is_some() {
            self.checked = Instant::now();
            let stamp = mtime(&self.path);
            let tweak_stamp = self.edit.tweak_path().and_then(mtime);
            if stamp != self.stamp
                || tweak_stamp != self.tweak_stamp
                || self
                    .terrain_stamps
                    .iter()
                    .any(|(path, time)| mtime(path) != *time)
            {
                let keep = self.selected_mark_key();
                self.start_reload(keep);
            } else if self.notes_state.check_changed() {
                if let Some(id) = &self.note
                    && !self.notes_state.file.notes.iter().any(|n| n.id == *id)
                {
                    self.note = None;
                }
                ctx.request_repaint();
            }
        }
        let pending = self.reloading.is_some();
        self.poll_reload(false);
        if pending && self.reloading.is_none() {
            // The side panels may already have drawn the previous model.
            ctx.request_repaint();
        }
        ctx.request_repaint_after(if self.reloading.is_some() {
            waiting::INTERVAL
        } else {
            CHECK
        });
    }
    /// The whole place from the south and above, so north, toward -z, is up
    /// as in the plan.
    fn home(&mut self) {
        if let Ok(m) = &self.model {
            // A kilometre overview can lie entirely beyond the zone haze.
            if m.level.terrain.is_some()
                && let Some((eye, yaw)) = start(&m.level)
            {
                self.eye = eye;
                self.yaw = yaw;
                self.pitch = 0.;
                return;
            }
            let centre = (m.low + m.high) * 0.5;
            let extent = (m.high - m.low).xz().max_element().max(10.);
            self.eye = vec3(centre.x, m.high.y + extent * 0.62, m.high.z + extent * 0.28);
            self.aim(centre);
        }
    }
    fn aim(&mut self, at: Vec3) {
        let to = at - self.eye;
        self.yaw = to.x.atan2(-to.z);
        self.pitch = (to.y / to.xz().length().max(1e-3)).atan().clamp(-1.5, 1.5);
    }
    /// Look at the selected room from above its south side.
    pub fn look(&mut self) {
        self.frame();
    }
    fn frame(&mut self) {
        let Ok(m) = &self.model else { return };
        if let Some(id) = self.note.as_deref()
            && let Some(note) = self.notes_state.file.notes.iter().find(|n| n.id == id)
        {
            let at = self.note_pos(m, note);
            let room = m.room_at(at);
            if let Some(c) = room.and_then(|r| r.ceiling) {
                self.cut = Some(c - 0.05);
            } else if self.cut.is_some() {
                self.cut = Some(cut_over(at.y));
            }
            self.eye = at + vec3(0., 3.2, 5.2);
            self.aim(at);
            return;
        }
        if let Some(n) = self.placed
            && let Some(p) = m.models.placed.get(n)
        {
            let at = Vec3::from(p.at.translation);
            let middle = (p.lo + p.hi) * 0.5;
            let room = m.homes[n].map(|i| &m.rooms[i]);
            if let Some(c) = room.and_then(|r| r.ceiling) {
                self.cut = Some(c - 0.05);
            } else if self.cut.is_some() {
                self.cut = Some(cut_over(at.y));
            }
            let reach = (p.hi - p.lo).max_element().max(1.5);
            self.eye = middle + vec3(0., reach * 1.2, reach * 2.);
            self.aim(middle);
            return;
        }
        if let Some(idx) = self.mark
            && let Some(marker) = m.level.markers.get(idx)
        {
            let at = Vec3::from(marker.position);
            let room = m.room_at(at);
            if let Some(c) = room.and_then(|r| r.ceiling) {
                self.cut = Some(c - 0.05);
            } else if self.cut.is_some() {
                self.cut = Some(cut_over(at.y));
            }
            self.eye = at + vec3(0., 2.2, 3.6);
            self.aim(at);
            return;
        }
        if let Some(c) = self.way.as_deref().and_then(|id| m.connection(id)) {
            let Some(end) = c.ends.get(self.end.min(c.ends.len().saturating_sub(1))) else {
                return;
            };
            let room = end.room.as_deref().and_then(|id| m.room(id));
            if let Some(c) = room.and_then(|r| r.ceiling) {
                self.cut = Some(c - 0.05);
            } else if self.cut.is_some() {
                self.cut = Some(cut_over(end.at.y));
            }
            self.eye = end.at + vec3(0., 5.5, 7.);
            self.aim(end.at);
            return;
        }
        let Some(r) = self.selected.as_deref().and_then(|id| m.room(id)) else {
            return;
        };
        // Go to the room's marker, where the game places it.
        let centre = r.marker.unwrap_or_else(|| r.centre());
        let reach = r.size().max_element().max(6.);
        // Under a ceiling, cut it away; else keep a cut the person set.
        if let Some(c) = r.ceiling {
            self.cut = Some(c - 0.05);
        } else if self.cut.is_some() {
            self.cut = Some(cut_over(r.floor()));
        }
        self.eye = centre + vec3(0., reach * 0.85 + EYE, reach * 0.95);
        self.aim(centre);
    }
    pub fn select(&mut self, id: &str) -> bool {
        let Ok(m) = &self.model else { return false };
        let Some(room) = m.room(id) else { return false };
        // Show the room in the plan if its floor is filtered out.
        if let Some(b) = self.band
            && !within(m.bands()[b], room.floor())
        {
            self.band = None;
        }
        self.selected = Some(id.to_owned());
        self.way = None;
        self.placed = None;
        self.mark = None;
        self.note = None;
        true
    }
    /// Select a note by id (`n-N`), optionally framing it in 3D.
    pub fn select_note(&mut self, id: &str, frame: bool) -> bool {
        let Some(note) = self.notes_state.file.notes.iter().find(|n| n.id == id) else {
            return false;
        };
        if note.state == NoteState::Done {
            self.notes_state.show_all = true;
        }
        self.stop_walk();
        self.selected = None;
        self.way = None;
        self.placed = None;
        self.mark = None;
        self.note = Some(id.to_owned());
        self.notes_state.reveal = true;
        if frame {
            self.frame();
        }
        true
    }
    /// Current world position of a note (follows its `on` target when present).
    fn note_pos(&self, m: &Model, note: &Note) -> Vec3 {
        if let Some(on) = note.on.as_deref()
            && let Some(drag) = &self.edit.drag
            && drag.path == on
        {
            return drag.cur_pos;
        }
        Vec3::from(blockout_notes::resolve_position(
            note,
            &m.level,
            &m.room_boxes,
        ))
    }
    /// Select a placed model by its index in `Models::placed` and look at it.
    pub fn select_model(&mut self, n: usize) {
        self.stop_walk();
        self.placed = Some(n);
        self.mark = None;
        self.selected = None;
        self.way = None;
        self.note = None;
        self.tab = Tab::View;
        self.frame();
    }
    /// Select a placed model, `light:` or `spawn` mark by its tweak path and
    /// look at it.
    pub fn select_mark_path(&mut self, path: &str) -> bool {
        self.select_mark_path_nth(path, 0, true)
    }
    fn select_mark_path_nth(&mut self, path: &str, nth: usize, frame: bool) -> bool {
        let Ok(m) = &self.model else { return false };
        let mut matches = vec![];
        for (idx, src) in m.level.marker_sources.iter().enumerate() {
            if src.path.as_deref() != Some(path) {
                continue;
            }
            if let Some(n) = m.models.placed.iter().position(|p| p.marker == idx) {
                matches.push(edit::DragTarget::Model(n));
            } else if m.level.markers.get(idx).is_some_and(is_glyph_mark) {
                matches.push(edit::DragTarget::Mark(idx));
            }
        }
        let Some(&chosen) = matches.get(nth).or_else(|| matches.first()) else {
            return false;
        };
        let tab = self.tab;
        self.stop_walk();
        self.selected = None;
        self.way = None;
        self.note = None;
        match chosen {
            edit::DragTarget::Model(n) => {
                self.placed = Some(n);
                self.mark = None;
            }
            edit::DragTarget::Mark(idx) => {
                self.placed = None;
                self.mark = Some(idx);
            }
        }
        if frame {
            self.frame();
        }
        self.tab = tab;
        true
    }
    fn selected_marker(&self, m: &Model) -> Option<usize> {
        self.placed
            .and_then(|n| m.models.placed.get(n).map(|p| p.marker))
            .or(self.mark)
    }
    fn selected_mark_key(&self) -> Option<(String, usize)> {
        let m = self.model.as_ref().ok()?;
        let idx = self.selected_marker(m)?;
        let path = m.level.marker_sources.get(idx)?.path.as_deref()?;
        let nth = m.level.marker_sources[..idx]
            .iter()
            .filter(|s| s.path.as_deref() == Some(path))
            .count();
        Some((path.to_owned(), nth))
    }
    /// The selected placed thing's tweak path, if it has one.
    pub fn selected_mark_path(&self) -> Option<String> {
        let m = self.model.as_ref().ok()?;
        let idx = self.selected_marker(m)?;
        m.level
            .marker_sources
            .get(idx)
            .and_then(|s| s.path.clone())
            .or_else(|| {
                self.mark
                    .and_then(|i| m.level.markers.get(i))
                    .map(|mk| mk.kind.clone())
            })
    }
    /// Select a placed model by `ID` or `ID:N`, the Nth placement of model ID
    /// counted from one, if the place has it.
    pub fn select_model_named(&mut self, key: &str) -> bool {
        let Ok(m) = &self.model else { return false };
        let (id, nth) = match key.rsplit_once(':') {
            Some((id, n)) if n.parse::<usize>().is_ok() => (id, n.parse::<usize>().unwrap()),
            _ => (key, 1),
        };
        let found = m
            .models
            .placed
            .iter()
            .enumerate()
            .filter(|(_, p)| m.models.kinds[p.kind].id == id)
            .nth(nth.saturating_sub(1))
            .map(|(n, _)| n);
        if let Some(n) = found {
            let tab = self.tab;
            self.select_model(n);
            self.tab = tab;
        }
        found.is_some()
    }
    /// The selected model as `ID:N`, the Nth placement of its kind.
    pub fn model_name(&self) -> Option<String> {
        let m = self.model.as_ref().ok()?;
        let n = self.placed?;
        let kind = m.models.placed.get(n)?.kind;
        let nth = m.models.placed[..=n]
            .iter()
            .filter(|p| p.kind == kind)
            .count();
        Some(format!("{}:{nth}", m.models.kinds[kind].id))
    }
    /// The rooms selected: the room or join itself, or the room of the
    /// connection end looked at.
    fn chosen(&self, m: &Model) -> Vec<usize> {
        if let Some(id) = self.note.as_deref()
            && let Some(note) = self.notes_state.file.notes.iter().find(|n| n.id == id)
        {
            let at = self.note_pos(m, note);
            return m
                .room_at(at)
                .and_then(|r| m.rooms.iter().position(|q| q.id == r.id))
                .into_iter()
                .collect();
        }
        if let Some(n) = self.placed {
            return m.homes.get(n).copied().flatten().into_iter().collect();
        }
        if let Some(idx) = self.mark
            && let Some(marker) = m.level.markers.get(idx)
        {
            return m
                .room_at(Vec3::from(marker.position))
                .and_then(|r| m.rooms.iter().position(|q| q.id == r.id))
                .into_iter()
                .collect();
        }
        let id = match self.way.as_deref().and_then(|id| m.connection(id)) {
            Some(c) => c.ends.get(self.end).and_then(|e| e.room.clone()),
            None => self.selected.clone(),
        };
        id.and_then(|id| m.rooms.iter().position(|r| r.id == id))
            .into_iter()
            .collect()
    }
    /// Select a connection by id and look at its first end, if the place has it.
    pub fn select_connection(&mut self, id: &str) -> bool {
        let known = self
            .model
            .as_ref()
            .is_ok_and(|m| m.connection(id).is_some());
        if known {
            let tab = self.tab;
            self.select_way(id, 0);
            self.tab = tab;
        }
        known
    }
    /// Select a connection and look at one of its ends.
    pub fn select_way(&mut self, id: &str, end: usize) {
        self.stop_walk();
        self.way = Some(id.to_owned());
        self.selected = None;
        self.placed = None;
        self.mark = None;
        self.note = None;
        self.end = end;
        self.tab = Tab::View;
        self.frame();
    }
    /// Whether the view is currently in first-person walk mode.
    pub fn walking(&self) -> bool {
        self.walk.is_some()
    }
    /// Whether the player's lantern is active (only while walking).
    pub fn lantern_on(&self) -> bool {
        self.walk.as_ref().is_some_and(|w| w.lantern)
    }
    /// Switch the player's lantern on or off while walking.
    pub fn set_lantern(&mut self, on: bool) {
        if let Some(walk) = &mut self.walk {
            walk.lantern = on;
        }
    }
    /// Current camera eye position and yaw in radians.
    pub fn pose(&self) -> (Vec3, f32) {
        (self.eye, self.yaw)
    }
    fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now() + NOTICE));
    }
    fn active_notice(&self) -> Option<&str> {
        self.notice
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(text, _)| text.as_str())
    }
    fn snapshot(&self) -> Saved {
        Saved {
            eye: self.eye,
            yaw: self.yaw,
            pitch: self.pitch,
            lit: self.lit,
            shadows: self.shadows,
            cut: self.cut,
            ceilings: self.ceilings,
            selected: self.selected.clone(),
            way: self.way.clone(),
            end: self.end,
            placed: self.placed,
            mark: self.mark,
            note: self.note.clone(),
        }
    }
    fn restore(&mut self, saved: Saved) {
        self.eye = saved.eye;
        self.yaw = saved.yaw;
        self.pitch = saved.pitch;
        self.lit = saved.lit;
        self.shadows = saved.shadows;
        self.cut = saved.cut;
        self.ceilings = saved.ceilings;
        self.selected = saved.selected;
        self.way = saved.way;
        self.end = saved.end;
        self.placed = saved.placed;
        self.mark = saved.mark;
        self.note = saved.note;
    }
    /// Start walking at the place's start (`spawn`, else the first `entry:`
    /// marker), facing its yaw on the floor under it.
    pub fn walk_start(&mut self) -> Result<(), String> {
        let Ok(model) = &self.model else {
            return Err("The place did not load".into());
        };
        let Some((eye, yaw)) = start(&model.level) else {
            let msg = "This place has no spawn or entry: select a room and walk from there";
            self.say(msg);
            return Err(msg.into());
        };
        self.walk_at(eye - Vec3::Y * EYE, yaw)
    }
    /// Start walking on the floor under room `id`'s `room` marker, keeping the
    /// current view's yaw.
    pub fn walk_room(&mut self, id: &str) -> Result<(), String> {
        let Ok(model) = &self.model else {
            return Err("The place did not load".into());
        };
        let Some(room) = model.room(id) else {
            let msg = format!("No room {id} in this place");
            self.say(&msg);
            return Err(msg);
        };
        let Some(marker) = room.marker else {
            let msg = format!("{id} has no room marker");
            self.say(&msg);
            return Err(msg);
        };
        let yaw = self.yaw;
        self.walk_at(marker, yaw)
    }
    fn walk_at(&mut self, marker: Vec3, yaw: f32) -> Result<(), String> {
        let Ok(model) = &self.model else {
            return Err("The place did not load".into());
        };
        let Some(feet) = floor_at(
            model.level.terrain.as_deref(),
            &model.solids,
            marker.xz(),
            marker.y,
        ) else {
            let msg = "No floor under the start";
            self.say(msg);
            return Err(msg.into());
        };
        let saved = self
            .walk
            .as_ref()
            .map_or_else(|| self.snapshot(), |w| w.saved.clone());
        self.tab = Tab::View;
        let y = walking_eye(model.level.terrain.as_deref(), marker.xz(), feet, None);
        self.eye = vec3(marker.x, y, marker.z);
        self.yaw = yaw;
        self.pitch = 0.;
        self.lit = model.level.terrain.is_none();
        self.cut = None;
        self.ceilings = true;
        self.selected = None;
        self.way = None;
        self.placed = None;
        self.mark = None;
        self.note = None;
        self.edit.drag = None;
        self.notice = None;
        self.walk = Some(Walk {
            body: Body { feet, fall: 0. },
            lantern: true,
            saved,
        });
        Ok(())
    }
    /// Leave walk mode and restore the editor's view and selection.
    pub fn stop_walk(&mut self) {
        if let Some(walk) = self.walk.take() {
            self.restore(walk.saved);
        }
    }
    /// Advance walking by one step: `forward_axis` (+1 W/Up, -1 S/Down),
    /// `right_axis` (+1 D/Right, -1 A/Left), `run` (Shift), over `dt` seconds.
    /// Returns whether the body moved or is still falling.
    pub fn walk_step(&mut self, forward_axis: f32, right_axis: f32, run: bool, dt: f32) -> bool {
        let (Ok(model), Some(walk)) = (&self.model, &mut self.walk) else {
            return false;
        };
        let speed = if run { RUN_SPEED } else { WALK_SPEED };
        let turn = glam::Quat::from_rotation_y(-self.yaw);
        let step = turn * vec3(right_axis, 0., -forward_axis);
        let step = step.normalize_or_zero().xz() * speed * dt;
        let before = self.eye;
        let at = walk_on(
            model.level.terrain.as_deref(),
            &model.solids,
            self.eye.xz(),
            &mut walk.body,
            step,
            dt,
            &mut self.yaw,
        );
        let y = walking_eye(
            model.level.terrain.as_deref(),
            at,
            walk.body.feet,
            Some((before, dt)),
        );
        self.eye = vec3(at.x, y, at.y);
        self.eye != before || walk.body.fall > 0.
    }
    fn name(&self, id: &str) -> Option<&str> {
        self.names.get(id).map(String::as_str)
    }
    fn sight(&self) -> Sight {
        Sight {
            eye: self.eye,
            forward: forward(self.yaw, self.pitch),
        }
    }

    pub fn list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Rooms");
        });
        ui.add_space(5.);
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("Search rooms…")
                .margin(8)
                .desired_width(f32::INFINITY),
        );
        let Ok(model) = &self.model else {
            ui.add_space(8.);
            ui.label(small("The place did not load."));
            return;
        };
        let needle = self.search.trim().to_lowercase();
        let mut pick = None;
        let mut pick_way = None;
        let mut pick_note = None;
        let mut set_show_all = None;
        let mut revealed = false;
        let show_notes_section =
            self.notes_state.path.is_some() || !self.notes_state.file.notes.is_empty();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let ways: Vec<&Connection> = model
                .connections
                .iter()
                .filter(|c| {
                    needle.is_empty()
                        || c.id.to_lowercase().contains(&needle)
                        || c.label().to_lowercase().contains(&needle)
                })
                .collect();
            if !ways.is_empty() {
                heading(ui, &format!("CONNECTIONS  {}", ways.len()));
            }
            for c in ways {
                let active = self.way.as_deref() == Some(c.id.as_str());
                let response = ui.add(
                    Button::new(
                        RichText::new(c.label())
                            .color(if active { ACCENT } else { WHITE })
                            .size(13.),
                    )
                    .fill(if active {
                        SURFACE
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::NONE)
                    .wrap()
                    .min_size(vec2(ui.available_width(), 28.)),
                );
                // The kind's pin at the row's left edge.
                let r = response.rect;
                ui.painter().line_segment(
                    [r.left_top() + vec2(1., 6.), r.left_bottom() + vec2(1., -6.)],
                    Stroke::new(3_f32, colour(c.way)),
                );
                if response.clicked() {
                    pick_way = Some(c.id.clone());
                }
            }
            for room in [true, false] {
                let rows: Vec<&Room> = model
                    .rooms
                    .iter()
                    .filter(|r| r.room == room)
                    .filter(|r| {
                        needle.is_empty()
                            || r.id.to_lowercase().contains(&needle)
                            || self
                                .name(&r.id)
                                .is_some_and(|n| n.to_lowercase().contains(&needle))
                    })
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                heading(
                    ui,
                    &format!("{}  {}", if room { "ROOMS" } else { "JOINS" }, rows.len()),
                );
                for r in rows {
                    let active = self.selected.as_deref() == Some(r.id.as_str());
                    let title = match self.name(&r.id) {
                        Some(n) => format!("{}   {n}", r.id),
                        None => r.id.clone(),
                    };
                    let response = ui.add(
                        Button::new(
                            RichText::new(title)
                                .color(if active { ACCENT } else { WHITE })
                                .size(13.5),
                        )
                        .fill(if active {
                            SURFACE
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .min_size(vec2(ui.available_width(), 28.)),
                    );
                    let response = response.on_hover_text(format!(
                        "Floor {:.2} m · {:.1} × {:.1} m",
                        r.floor(),
                        r.size().x,
                        r.size().y
                    ));
                    if response.clicked() {
                        pick = Some(r.id.clone());
                    }
                }
            }
            if show_notes_section {
                let rows: Vec<Note> = self
                    .notes_state
                    .file
                    .notes
                    .iter()
                    .filter(|n| self.notes_state.show_all || n.state == NoteState::Open)
                    .filter(|n| {
                        needle.is_empty()
                            || n.id.to_lowercase().contains(&needle)
                            || n.text.to_lowercase().contains(&needle)
                            || n.by.to_lowercase().contains(&needle)
                            || n.room
                                .as_deref()
                                .is_some_and(|r| r.to_lowercase().contains(&needle))
                            || n.on
                                .as_deref()
                                .is_some_and(|o| o.to_lowercase().contains(&needle))
                    })
                    .cloned()
                    .collect();
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    let hdr = ui.label(
                        RichText::new(format!("NOTES  {}", rows.len()))
                            .strong()
                            .size(11.5)
                            .color(MUTED),
                    );
                    if self.notes_state.reveal {
                        hdr.scroll_to_me(Some(Align::TOP));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .selectable_label(self.notes_state.show_all, small("All"))
                            .clicked()
                        {
                            set_show_all = Some(true);
                        }
                        if ui
                            .selectable_label(!self.notes_state.show_all, small("Open"))
                            .clicked()
                        {
                            set_show_all = Some(false);
                        }
                    });
                });
                ui.add_space(3.);
                if let Some(err) = &self.notes_state.error {
                    ui.colored_label(ERROR, err);
                } else if rows.is_empty() {
                    ui.label(small(if self.notes_state.show_all {
                        "No notes yet."
                    } else {
                        "No open notes."
                    }));
                }
                for n in rows {
                    let active = self.note.as_deref() == Some(n.id.as_str());
                    let response = ui.add(
                        Button::new(
                            RichText::new(notes::row_label(&n))
                                .color(if active { ACCENT } else { WHITE })
                                .size(13.),
                        )
                        .fill(if active {
                            SURFACE
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .wrap()
                        .min_size(vec2(ui.available_width(), 28.)),
                    );
                    let r = response.rect;
                    ui.painter().line_segment(
                        [r.left_top() + vec2(1., 6.), r.left_bottom() + vec2(1., -6.)],
                        Stroke::new(3_f32, notes::note_colour(n.state)),
                    );
                    if active && self.notes_state.reveal {
                        response.scroll_to_me(Some(Align::Center));
                        revealed = true;
                    }
                    let response = response.on_hover_text(&n.text);
                    if response.clicked() {
                        pick_note = Some(n.id.clone());
                    }
                }
            }
        });
        if let Some(show_all) = set_show_all {
            self.notes_state.show_all = show_all;
        }
        if revealed {
            self.notes_state.reveal = false;
        }
        if let Some(id) = pick {
            self.select(&id);
        }
        if let Some(id) = pick_way {
            self.select_way(&id, 0);
        }
        if let Some(id) = pick_note {
            self.select_note(&id, true);
        }
    }

    pub fn inspector(&mut self, ui: &mut Ui) {
        ui.label(small("PLACE"));
        let Ok(model) = &self.model else {
            ui.add_space(6.);
            ui.colored_label(ERROR, self.model.as_ref().err().unwrap());
            return;
        };
        if let Some(note_id) = self.note.clone()
            && let Some(note) = self
                .notes_state
                .file
                .notes
                .iter()
                .find(|n| n.id == note_id)
                .cloned()
        {
            let at = self.note_pos(model, &note);
            let mut pick_room: Option<String> = None;
            let mut pick_on: Option<String> = None;
            let mut look = false;
            let mut toggle_state: Option<NoteState> = None;
            let mut do_drop = false;
            let mut open_lightbox: Option<(PathBuf, String)> = None;
            let pic_full = note
                .picture
                .as_deref()
                .and_then(|rel| self.notes_state.picture_path(rel));
            let ctx = ui.ctx().clone();
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(4.);
                ui.label(
                    RichText::new("NOTE")
                        .size(11.)
                        .color(notes::note_colour(note.state)),
                );
                ui.label(RichText::new(&note.id).size(20.).strong());
                ui.add_space(6.);
                ui.label(RichText::new(&note.text).size(14.).color(WHITE));
                heading(ui, "DETAILS");
                ui.horizontal(|ui| {
                    ui.add_sized([95., 20.], Label::new(small("State")).halign(Align::Min));
                    ui.label(
                        RichText::new(note.state.as_str()).color(notes::note_colour(note.state)),
                    );
                });
                row(ui, "By", note.by.clone());
                match &note.room {
                    Some(room_id) => {
                        ui.horizontal(|ui| {
                            ui.add_sized([95., 20.], Label::new(small("Room")).halign(Align::Min));
                            if ui.link(room_id).on_hover_text("Select this room").clicked() {
                                pick_room = Some(room_id.clone());
                            }
                        });
                    }
                    None => row(ui, "Room", "outside every room".into()),
                }
                if let Some(on) = &note.on {
                    ui.horizontal(|ui| {
                        ui.add_sized([95., 20.], Label::new(small("On")).halign(Align::Min));
                        if ui.link(on).on_hover_text("Select this target").clicked() {
                            pick_on = Some(on.clone());
                        }
                    });
                }
                row(
                    ui,
                    "At",
                    format!("x {:.2}   y {:.2}   z {:.2}", at.x, at.y, at.z),
                );
                if let (Some(rel), Some(full_path)) = (&note.picture, &pic_full) {
                    heading(ui, "PICTURE");
                    let avail_w = ui.available_width().clamp(120., 250.);
                    match self.notes_state.thumbnail(&ctx, full_path) {
                        Some(Ok((tex, [w, h]))) => {
                            let aspect = (*h).max(1) as f32 / (*w).max(1) as f32;
                            let size = vec2(avail_w, (avail_w * aspect).min(200.));
                            let resp = ui
                                .add(egui::Image::new((tex.id(), size)).sense(Sense::click()))
                                .on_hover_text(format!("{rel} · click to view larger"));
                            if resp.clicked() {
                                open_lightbox =
                                    Some((full_path.clone(), format!("{} · {rel}", note.id)));
                            }
                        }
                        None => {
                            ui.label("Loading picture…");
                        }
                        Some(Err(e)) => {
                            ui.colored_label(ERROR, e);
                        }
                    }
                    ui.label(small(rel));
                }
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    let (label, next_state) = match note.state {
                        NoteState::Open => ("Done", NoteState::Done),
                        NoteState::Done => ("Reopen", NoteState::Open),
                    };
                    if ui.button(label).clicked() {
                        toggle_state = Some(next_state);
                    }
                    if ui.button("Drop").clicked() {
                        do_drop = true;
                    }
                    if ui.button("Look at it").clicked() {
                        look = true;
                    }
                });
            });
            if let Some(lb) = open_lightbox {
                self.notes_state.lightbox = Some(lb);
            }
            if let Some(next_state) = toggle_state {
                match blockout_notes::set_state(&self.notes_state.file, &note.id, next_state)
                    .and_then(|updated| self.notes_state.save_file(updated))
                {
                    Ok(()) => {}
                    Err(e) => self.say(e),
                }
            } else if do_drop {
                match blockout_notes::drop_note(&self.notes_state.file, &note.id)
                    .and_then(|updated| self.notes_state.save_file(updated))
                {
                    Ok(()) => {
                        self.note = None;
                    }
                    Err(e) => self.say(e),
                }
            } else if let Some(id) = pick_room {
                self.select(&id);
            } else if let Some(on) = pick_on {
                if !self.select_mark_path(&on) {
                    self.select(&on);
                }
            } else if look {
                self.frame();
            }
            return;
        }
        if let Some(n) = self.placed
            && let Some(p) = model.models.placed.get(n)
        {
            let kind = &model.models.kinds[p.kind];
            let mut room = None;
            let mut look = false;
            ui.add_space(4.);
            ui.label(RichText::new("MODEL").size(11.).color(MINT));
            ui.label(RichText::new(&kind.id).size(20.).strong());
            if let Some(name) = kind.path.file_name() {
                ui.label(small(name.to_string_lossy().into_owned()));
            }
            heading(ui, "WHERE");
            match model.homes[n].map(|i| &model.rooms[i]) {
                Some(r) => {
                    ui.horizontal(|ui| {
                        ui.add_sized([95., 20.], Label::new(small("Room")).halign(Align::Min));
                        if ui.link(&r.id).on_hover_text("Select this room").clicked() {
                            room = Some(r.id.clone());
                        }
                    });
                }
                None => row(ui, "Room", "outside every room".into()),
            }
            let at = self
                .drag_pos_for_model(n)
                .unwrap_or_else(|| Vec3::from(p.at.translation));
            let yaw = self.drag_yaw_for_model(n).unwrap_or(p.yaw);
            row(
                ui,
                "Position",
                format!("x {:.2}   y {:.2}   z {:.2}", at.x, at.y, at.z),
            );
            row(
                ui,
                "Yaw",
                format!("{:.0}°", yaw.to_degrees().rem_euclid(360.)),
            );
            let size = kind.hi - kind.lo;
            row(
                ui,
                "Size",
                format!("{:.1} × {:.1} × {:.1} m", size.x, size.z, size.y),
            );
            let like = model
                .models
                .placed
                .iter()
                .filter(|q| q.kind == p.kind)
                .count();
            let nth = model.models.placed[..=n]
                .iter()
                .filter(|q| q.kind == p.kind)
                .count();
            row(ui, "Placed", format!("{nth} of {like} of this model"));
            self.edit_inspector_rows(ui, model, p.marker);
            heading(ui, "BEHAVIOUR");
            let clip = match &kind.model {
                world_viewer::desktop::level::Shape::Skinned {
                    clip, still: false, ..
                } => {
                    format!("{clip}, looped")
                }
                world_viewer::desktop::level::Shape::Skinned { clip, .. } => {
                    format!("none named; holds the first frame of {clip}")
                }
                world_viewer::desktop::level::Shape::Rigid(_) => "none, rigid".into(),
            };
            row(ui, "Clip", clip);
            row(
                ui,
                "Walking",
                if p.solid {
                    "blocked by its box"
                } else {
                    "walks through it"
                }
                .into(),
            );
            ui.add_space(12.);
            if ui.button("Look at it").clicked() {
                look = true;
            }
            if let Some(id) = room {
                self.select(&id);
            } else if look {
                self.frame();
            }
            return;
        }
        if let Some(idx) = self.mark
            && let Some(marker) = model.level.markers.get(idx)
        {
            let mut room = None;
            let mut look = false;
            let is_spawn = marker.kind == "spawn";
            let (badge, title, accent) = if let Some(name) = marker.kind.strip_prefix("site:") {
                ("SITE", name.to_owned(), ACCENT)
            } else if let Some(id) = marker.light() {
                ("LIGHT", id.to_owned(), LIGHT_GLYPH)
            } else if let Some(id) = marker.effect() {
                ("EFFECT", id.to_owned(), EFFECT_GLYPH)
            } else if let Some(style) = marker.crack() {
                let id = model
                    .level
                    .cracks()
                    .into_iter()
                    .find(|c| c.points.contains(&idx))
                    .map(|c| c.id)
                    .unwrap_or_default();
                ("CRACK", format!("{id} · {style}"), CRACK_GLYPH)
            } else if let Some((id, _)) = marker.route() {
                ("ROUTE", id.to_owned(), ROUTE_GLYPH)
            } else {
                ("SPAWN", marker.kind.clone(), SPAWN_GLYPH)
            };
            ui.add_space(4.);
            ui.label(RichText::new(badge).size(11.).color(accent));
            ui.label(RichText::new(title).size(20.).strong());
            heading(ui, "WHERE");
            let at = self
                .drag_pos_for_mark(idx)
                .unwrap_or_else(|| Vec3::from(marker.position));
            let yaw = self
                .drag_yaw_for_mark(idx)
                .unwrap_or_else(|| marker.angle());
            match model.room_at(at) {
                Some(r) => {
                    ui.horizontal(|ui| {
                        ui.add_sized([95., 20.], Label::new(small("Room")).halign(Align::Min));
                        if ui.link(&r.id).on_hover_text("Select this room").clicked() {
                            room = Some(r.id.clone());
                        }
                    });
                }
                None => row(ui, "Room", "outside every room".into()),
            }
            row(
                ui,
                "Position",
                format!("x {:.2}   y {:.2}   z {:.2}", at.x, at.y, at.z),
            );
            row(
                ui,
                "Yaw",
                format!("{:.0}°", yaw.to_degrees().rem_euclid(360.)),
            );
            self.edit_inspector_rows(ui, model, idx);
            if !is_spawn
                && let Some(id) = marker.light()
                && let Some(plan) = model.read.as_ref().map(|r| &r.plan)
                && let Some(light) = plan.lights.get(id)
            {
                heading(ui, "LIGHT");
                row(ui, "Strength", format!("{:.1}", light.strength));
                row(ui, "Reach", format!("{:.1} m", light.reach));
                if let Some(fx) = &light.effect {
                    row(ui, "Effect", fx.clone());
                }
            }
            if let Some(id) = marker.effect()
                && let Some(plan) = model.read.as_ref().map(|r| &r.plan)
                && let Some(fx) = plan.effects.get(id)
            {
                heading(ui, "EFFECT");
                row(ui, "Effect", fx.effect.clone());
                if fx.effect == "falls" {
                    row(ui, "Width", format!("{:.2} m", fx.width.unwrap_or(1.)));
                    row(ui, "Mist", format!("{:.2}", fx.mist.unwrap_or(0.5)));
                    row(ui, "Throw", format!("{:.2} m/s", fx.throw.unwrap_or(1.)));
                    if let Some([x, y, z]) = fx.run {
                        row(ui, "Run", format!("[{x:.2}, {y:.2}, {z:.2}]"));
                    }
                } else if fx.effect == "shaft" {
                    row(ui, "Strength", format!("{:.2}", fx.strength.unwrap_or(1.)));
                }
                row(ui, "Scale", format!("{:.2}", fx.scale));
                if let Some(to) = fx.to {
                    row(
                        ui,
                        "To",
                        format!("[{:.2}, {:.2}, {:.2}]", to[0], to[1], to[2]),
                    );
                }
                if fx.seed != 0 {
                    row(ui, "Seed", fx.seed.to_string());
                }
                if fx.embers {
                    row(ui, "Embers", "yes".into());
                }
            }
            if let Some((id, pause)) = marker.route() {
                heading(ui, "ROUTE");
                if let Some(route) = model.level.routes().into_iter().find(|r| r.id == id)
                    && let Some(n) = route.points.iter().position(|&i| i == idx)
                {
                    row(
                        ui,
                        "Waypoint",
                        format!("{} of {}", n + 1, route.points.len()),
                    );
                }
                row(
                    ui,
                    "Waits",
                    pause.map_or("no".into(), |s| format!("{s:.1} s")),
                );
            }
            ui.add_space(12.);
            if ui.button("Look at it").clicked() {
                look = true;
            }
            if (marker.kind.starts_with("site:") || is_spawn)
                && ui.button("Walk from here").clicked()
            {
                if let Err(reason) = self.walk_at(at, -yaw) {
                    self.say(reason);
                }
                return;
            }
            if let Some(id) = room {
                self.select(&id);
            } else if look {
                self.frame();
            }
            return;
        }
        if let Some(c) = self.way.as_deref().and_then(|id| model.connection(id)) {
            let mut go = None;
            ui.add_space(4.);
            ui.label(RichText::new(c.kind()).size(11.).color(colour(c.way)));
            ui.label(RichText::new(&c.id).size(20.).strong());
            ui.label(RichText::new(c.label()).size(15.).color(WHITE));
            heading(ui, "WAY");
            if let Some(n) = &c.name {
                row(ui, "Name", n.clone());
            }
            if let Some(to) = &c.leads_to {
                row(ui, "Leads to", to.clone());
            }
            row(ui, "Direction", c.direction());
            if let Some(w) = &c.warning {
                ui.add_space(4.);
                ui.colored_label(ERROR, w);
            }
            heading(ui, if c.ends.len() > 1 { "ENDS" } else { "END" });
            for (i, e) in c.ends.iter().enumerate() {
                let key = match (c.way, c.one_way, i) {
                    (Way::Link, true, 0) => "From".to_owned(),
                    (Way::Link, true, _) => "To".to_owned(),
                    (Way::Link, false, _) => format!("End {}", i + 1),
                    _ => "Here".to_owned(),
                };
                let at = e
                    .room
                    .clone()
                    .unwrap_or_else(|| "outside every room".into());
                row(
                    ui,
                    &key,
                    format!("{at}, x {:.1}  y {:.1}  z {:.1}", e.at.x, e.at.y, e.at.z),
                );
                if ui
                    .small_button(format!("Look at {}", key.to_lowercase()))
                    .clicked()
                {
                    go = Some(i);
                }
            }
            if c.ends.len() == 2 {
                ui.add_space(8.);
                if ui.button("Go to the other end").clicked() {
                    go = Some(1 - self.end.min(1));
                }
            }
            if let Some(i) = go {
                let id = c.id.clone();
                self.select_way(&id, i);
            }
            return;
        }
        let Some(r) = self.selected.as_deref().and_then(|id| model.room(id)) else {
            ui.add_space(4.);
            ui.label(RichText::new(file_name(&self.path)).size(18.));
            ui.add_space(8.);
            let rooms = model.rooms.iter().filter(|r| r.room).count();
            row(ui, "Rooms", rooms.to_string());
            row(ui, "Joins", (model.rooms.len() - rooms).to_string());
            if !model.connections.is_empty() {
                let count = |w: Way| model.connections.iter().filter(|c| c.way == w).count();
                row(
                    ui,
                    "Connections",
                    format!(
                        "{} in, {} out, {} inside",
                        count(Way::Entry),
                        count(Way::Exit),
                        count(Way::Link)
                    ),
                );
            }
            let size = model.high - model.low;
            row(ui, "Size", format!("{:.0} × {:.0} m", size.x, size.z));
            row(
                ui,
                "Heights",
                format!("{:.1} to {:.1} m", model.low.y, model.high.y),
            );
            row(ui, "Cells", model.level.cells.to_string());
            if !model.models.placed.is_empty() {
                row(
                    ui,
                    "Models",
                    format!(
                        "{} placed, {} kinds",
                        model.models.placed.len(),
                        model.models.kinds.len()
                    ),
                );
            }
            let slots = &model.surfaces.slots;
            let textured = slots.iter().flatten().count();
            if textured > 0 {
                row(
                    ui,
                    "Surfaces",
                    format!("{textured} of {} textured", slots.len()),
                );
            }
            let lighting = &model.lighting;
            if !lighting.lamps.is_empty() || lighting.ambient.is_some() {
                let own = lighting
                    .lamps
                    .iter()
                    .filter(|l| model.models.kinds.iter().all(|k| k.id != l.source))
                    .count();
                row(
                    ui,
                    "Lights",
                    format!(
                        "{}: {} on models, {own} own",
                        lighting.lamps.len(),
                        lighting.lamps.len() - own
                    ),
                );
                let mut air = match lighting.ambient {
                    None => "no ambient given".to_owned(),
                    Some(a) => air_summary(a, lighting.fog),
                };
                if !lighting.rooms.is_empty() {
                    let n = lighting.rooms.len();
                    if n == 1 {
                        air += ", 1 room its own";
                    } else {
                        air += &format!(", {n} rooms their own");
                    }
                }
                row(ui, "Air", air);
            }
            ui.add_space(12.);
            ui.label(small(
                "Click a room in the list, the view or the plan to inspect it.",
            ));
            if self.edit.is_plan() && !self.edit.can_edit() {
                ui.add_space(8.);
                ui.label(small(edit::NO_TWEAK_FILE));
            }
            return;
        };
        let mut pick = None;
        ui.add_space(4.);
        ui.label(
            RichText::new(if r.room { "ROOM" } else { "JOIN" })
                .size(11.)
                .color(MINT),
        );
        ui.label(RichText::new(&r.id).size(20.).strong());
        if let Some(name) = self.name(&r.id) {
            ui.label(RichText::new(name).size(15.).color(WHITE));
        }
        heading(ui, "FOOTPRINT");
        row(
            ui,
            "Size",
            format!("{:.1} × {:.1} m", r.size().x, r.size().y),
        );
        row(ui, "x, east", format!("{:.1} to {:.1}", r.min.x, r.max.x));
        row(ui, "z, south", format!("{:.1} to {:.1}", r.min.y, r.max.y));
        heading(ui, "HEIGHTS");
        row(ui, "Floor", format!("{:.2} m", r.floor()));
        match r.ceiling {
            Some(c) => row(
                ui,
                "Ceiling",
                format!("{c:.2} m, {:.1} m clear", c - r.floor()),
            ),
            None => row(ui, "Walls top", format!("{:.2} m", r.hi.y)),
        }
        row(ui, "Lowest", format!("{:.2} m", r.lo.y));
        if r.heights.len() > 1 {
            heading(ui, "STANDING AREAS");
            for (h, area) in &r.heights {
                row(ui, &format!("{h:.2} m"), format!("{area:.0} m²"));
            }
        }
        if r.open > 0. {
            row(ui, "Open below", format!("{:.0} m²", r.open));
        }
        if !r.models.is_empty() {
            heading(ui, "MODELS");
            let mut counted: Vec<(&str, usize)> = vec![];
            for id in &r.models {
                match counted.iter_mut().find(|c| c.0 == id) {
                    Some(c) => c.1 += 1,
                    None => counted.push((id, 1)),
                }
            }
            // Each kind selects its first placement in this room.
            let here = model.rooms.iter().position(|q| q.id == r.id);
            for (id, n) in counted {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [95., 20.],
                        Label::new(small(format!("× {n}"))).halign(Align::Min),
                    );
                    if ui
                        .link(RichText::new(id).color(WHITE))
                        .on_hover_text("Select it")
                        .clicked()
                    {
                        pick = model.models.placed.iter().enumerate().position(|(i, p)| {
                            model.homes[i] == here && model.models.kinds[p.kind].id == id
                        });
                    }
                });
            }
        }
        if let Some(m) = r.marker {
            heading(ui, "MARKER");
            row(
                ui,
                "Room",
                format!("x {:.1}   y {:.1}   z {:.1}", m.x, m.y, m.z),
            );
        }
        if r.room {
            heading(ui, "LIGHTING");
            row(ui, "Air", room_air_text(&model.lighting, &r.id));
        }
        let mut look_3d = false;
        let mut walk_here = None;
        let room_id = r.id.clone();
        ui.add_space(12.);
        ui.horizontal(|ui| {
            if ui.button("Look at it in 3D").clicked() {
                look_3d = true;
            }
            if r.marker.is_some()
                && ui
                    .button("Walk from here")
                    .on_hover_text("Walk at player height from this room's marker")
                    .clicked()
            {
                walk_here = Some(room_id.clone());
            }
        });
        if look_3d {
            self.stop_walk();
            self.select(&room_id);
            self.tab = Tab::View;
            self.frame();
        } else if let Some(id) = walk_here {
            let _ = self.walk_room(&id);
        }
        if let Some(n) = pick {
            self.select_model(n);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.refresh(ui.ctx());
        if self.version == 0
            && let Some(snapshot) = self.building()
        {
            waiting::egui(ui, &snapshot);
            return;
        }
        let mut walk_clicked = false;
        Frame::new()
            .fill(PANEL)
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if button(ui, "3D view", self.tab == Tab::View).clicked() {
                        self.tab = Tab::View;
                    }
                    if button(ui, "Plan", self.tab == Tab::Plan).clicked() {
                        self.stop_walk();
                        self.tab = Tab::Plan;
                    }
                    ui.add_space(10.);
                    let walking = self.walking();
                    if self.model.is_ok() && self.tab == Tab::View {
                        let tip = if walking {
                            "Return to the editor (Esc)"
                        } else {
                            "Walk the place at player height from its start (G)"
                        };
                        if button(ui, "Walk", walking).on_hover_text(tip).clicked() {
                            walk_clicked = true;
                        }
                        if walking {
                            ui.add_space(6.);
                            let on = self.lantern_on();
                            if button(ui, "Lantern", on)
                                .on_hover_text("The player's lantern (T)")
                                .clicked()
                            {
                                self.set_lantern(!on);
                            }
                        }
                        ui.add_space(6.);
                    }
                    if let Ok(model) = &self.model
                        && self.tab == Tab::View
                    {
                        ui.add_enabled_ui(!walking, |ui| {
                            let mut on = self.cut.is_some();
                            if ui
                                .checkbox(&mut on, "Cut at")
                                .on_hover_text(
                                    "Leave out the level above a height, to see under ceilings",
                                )
                                .changed()
                            {
                                let room = self.selected.as_deref().and_then(|id| model.room(id));
                                let at = match room {
                                    Some(Room {
                                        ceiling: Some(c), ..
                                    }) => c - 0.05,
                                    Some(r) => cut_over(r.floor()),
                                    None => cut_over(self.eye.y - EYE),
                                };
                                self.cut = on.then_some(at);
                            }
                            if let Some(cut) = &mut self.cut {
                                ui.add(
                                    DragValue::new(cut)
                                        .speed(0.1)
                                        .range(model.low.y.floor()..=model.high.y.ceil())
                                        .suffix(" m"),
                                );
                            }
                            ui.add_space(6.);
                            let marked = model.ceilings.marked;
                            ui.add_enabled(
                                marked,
                                egui::Checkbox::new(&mut self.ceilings, "Ceilings"),
                            )
                            .on_hover_text(
                                "Show or hide every ceiling at once, at any depth. Walking is unchanged.",
                            )
                            .on_disabled_hover_text(
                                "No ceilings are marked: the place has no palette entry whose name starts with \"ceiling\".",
                            );
                            ui.add_space(6.);
                            ui.checkbox(&mut self.lit, "Lit").on_hover_text(
                                "Light the place by its own lights, ambient and fog, with no sky or sun. Off, the flat working light: sun, sky and a lamp at the eye.",
                            );
                            ui.add_enabled(
                                self.lit,
                                egui::Checkbox::new(&mut self.shadows, "Shadows"),
                            )
                            .on_hover_text(
                                "Let the two lights nearest the eye cast shadows. It costs: about 15 to 35 ms a frame on this laptop.",
                            )
                            .on_disabled_hover_text(
                                "Shadows come from the place's lights: turn on Lit first.",
                            );
                            ui.add_space(6.);
                            ui.checkbox(&mut self.fast, format!("Fast ({} wide)", FAST_WIDTH as u32)).on_hover_text(
                                format!("Draw the view at most {} pixels wide and scale it up to fill the panel: more frames a second on a wide panel, a little softer. Off, it is drawn at the panel's own size, up to {} wide.", FAST_WIDTH as u32, MAX_WIDTH as u32),
                            );
                            ui.add_space(6.);
                            if ui.add(egui::DragValue::new(&mut self.detail)
                                .prefix("Detail ").range(0.5..=2.).speed(0.01))
                                .on_hover_text("Scale mesh detail and model distances. Landmarks and the far plane stay fixed.")
                                .changed()
                            {
                                self.shown = None;
                            }
                            ui.checkbox(&mut self.all_models, "All models").on_hover_text(
                                "Show all placements regardless of room or distance.",
                            );
                        });
                    }
                    if let Ok(model) = &self.model
                        && self.tab == Tab::Plan
                    {
                        let bands = model.bands();
                        if bands.len() > 1 {
                            if ui
                                .selectable_label(self.band.is_none(), "All floors")
                                .clicked()
                            {
                                self.band = None;
                            }
                            for (i, b) in bands.iter().enumerate() {
                                let text = format!("{:.0} to {:.0} m", b.0, b.1);
                                if ui.selectable_label(self.band == Some(i), text).clicked() {
                                    self.band = Some(i);
                                }
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!walking, egui::Button::new("Fit"))
                            .clicked()
                        {
                            self.home();
                            self.plan = None;
                        }
                        let frame = match self.costs.len() {
                            0 => String::new(),
                            n => {
                                // The median, so a slow first frame does not count.
                                let mut last = self.costs[n.saturating_sub(20)..].to_vec();
                                last.sort_by(f32::total_cmp);
                                let ms = last[last.len() / 2];
                                format!("  ·  frame {ms:.0} ms")
                            }
                        };
                        let text = if frame.is_empty() {
                            self.loaded.clone()
                        } else {
                            frame.trim_start_matches("  ·  ").to_owned()
                        };
                        ui.label(small(text)).on_hover_text(format!(
                            "{}. The frame time is the median of the last 20.",
                            self.loaded
                        ));
                    });
                });
            });
        if walk_clicked {
            if self.walking() {
                self.stop_walk();
            } else {
                let _ = self.walk_start();
            }
        }
        if let Err(e) = &self.model {
            ui.add_space(20.);
            ui.vertical_centered(|ui| ui.colored_label(ERROR, e));
            return;
        }
        self.handle_edit_keys(ui);
        match self.tab {
            Tab::View => self.view(ui),
            Tab::Plan => self.flat(ui),
        }
        self.draw_note_composer(ui.ctx());
        self.notes_state.draw_lightbox(ui.ctx());
    }

    fn building(&self) -> Option<waiting::Snapshot> {
        self.reloading
            .as_ref()
            .filter(|_| self.gpu.is_none())
            .map(|j| j.progress.snapshot())
    }

    fn view(&mut self, ui: &mut Ui) {
        self.ensure_gpu();
        if std::env::var_os("GW_DESIGN_PICTURE").is_some() {
            self.poll_reload(true);
        }
        if let Some(snapshot) = self.building() {
            waiting::egui(ui, &snapshot);
            return;
        }
        let avail = ui.available_rect_before_wrap();
        let mut size = vec2(avail.width(), avail.width() / ASPECT);
        if size.y > avail.height() {
            size = vec2(avail.height() * ASPECT, avail.height());
        }
        let rect = Rect::from_center_size(avail.center(), size);
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let (extent, low, high) = match &self.model {
            Ok(m) => ((m.high - m.low).xz().max_element(), m.low.y, m.high.y),
            Err(_) => return,
        };
        let vp = self.sight().view_projection(4096.);
        // Dragging a selected thing moves it; dragging elsewhere still looks.
        if !self.walking()
            && self.reloading.is_none()
            && response.drag_started_by(PointerButton::Primary)
            && self.edit.can_edit()
            && let Some(pos) = ctx
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        {
            self.try_start_drag_3d(vp, rect, pos);
        }
        if response.dragged() {
            if self.edit.drag.is_some() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    self.update_drag_3d(vp, rect, pos, !ctrl);
                }
            } else {
                let d = response.drag_delta();
                self.yaw += d.x * 0.005;
                self.pitch = (self.pitch - d.y * 0.005).clamp(-1.5, 1.5);
            }
        }
        if response.drag_stopped() && self.edit.drag.is_some() {
            self.commit_drag();
        }
        if self.walking() {
            if ui.is_enabled() && !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    self.stop_walk();
                } else {
                    if ctx.input(|i| i.key_pressed(Key::T)) {
                        let on = self.lantern_on();
                        self.set_lantern(!on);
                        ctx.request_repaint();
                    }
                    let dt = ctx.input(|i| i.stable_dt).min(0.1);
                    let down = |a: Key, b: Key| ctx.input(|i| i.key_down(a) || i.key_down(b));
                    let fwd =
                        down(Key::W, Key::ArrowUp) as i32 - down(Key::S, Key::ArrowDown) as i32;
                    let right =
                        down(Key::D, Key::ArrowRight) as i32 - down(Key::A, Key::ArrowLeft) as i32;
                    let run = ctx.input(|i| i.modifiers.shift);
                    if self.walk_step(fwd as f32, right as f32, run, dt) {
                        ctx.request_repaint();
                    }
                }
            }
        } else {
            if ui.is_enabled()
                && !ctx.wants_keyboard_input()
                && ctx.input(|i| i.key_pressed(Key::G))
            {
                let _ = self.walk_start();
            }
            if !self.walking() && response.hovered() && !ctx.wants_keyboard_input() {
                let dt = ctx.input(|i| i.stable_dt).min(0.1);
                let speed = (extent / 10.).clamp(4., 30.)
                    * if ctx.input(|i| i.modifiers.shift) {
                        4.
                    } else {
                        1.
                    };
                let axis = |a: Key, b: Key| {
                    ctx.input(|i| i.key_down(a) as i32 - i.key_down(b) as i32) as f32
                };
                let right = glam::Quat::from_rotation_y(-self.yaw) * Vec3::X;
                // W, S, A and D move over the ground whatever the pitch; only Q
                // and E change height.
                let step = forward(self.yaw, 0.) * axis(Key::W, Key::S)
                    + right * axis(Key::D, Key::A)
                    + Vec3::Y * axis(Key::E, Key::Q);
                if step != Vec3::ZERO {
                    self.eye += step.normalize() * speed * dt;
                    ctx.request_repaint();
                }
                let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
                if wheel != 0. {
                    self.eye += forward(self.yaw, self.pitch) * wheel * speed * 0.01;
                }
                if ctx.input(|i| i.key_pressed(Key::F)) {
                    self.frame();
                }
            }
            if !self.walking() {
                self.eye.y = self.eye.y.clamp(low - 20., high + extent * 3.);
            }
        }
        let vp = self.sight().view_projection(4096.);
        if !self.walking()
            && response.secondary_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.capture_note_context(vp, rect, pos);
        }
        if !self.walking() {
            let hit = self.notes_state.context_hit.clone();
            let has_notes_file = self.notes_state.path.is_some();
            let no_notes_msg = blockout_notes::no_notes_file_message(&self.path);
            let mut open_composer: Option<notes::NoteComposer> = None;
            response.context_menu(|ui| {
                if let Some(h) = &hit {
                    if has_notes_file {
                        if let Some(at) = h.surface_at {
                            if ui.button("Note here…").clicked() {
                                open_composer = Some(notes::NoteComposer {
                                    target: blockout_notes::Target::At(at.to_array()),
                                    label: "Note here".into(),
                                    text: String::new(),
                                    pos: h.screen_pos,
                                    focus: true,
                                });
                                ui.close_menu();
                            }
                        } else {
                            ui.add_enabled(false, Button::new("Note here…"))
                                .on_disabled_hover_text("No surface under the pointer");
                        }
                        if let Some((name, path)) = &h.thing
                            && ui.button(format!("Note on {name}…")).clicked()
                        {
                            open_composer = Some(notes::NoteComposer {
                                target: blockout_notes::Target::On(path.clone()),
                                label: format!("Note on {name}"),
                                text: String::new(),
                                pos: h.screen_pos,
                                focus: true,
                            });
                            ui.close_menu();
                        }
                    } else {
                        ui.add_enabled(false, Button::new("Note here…"))
                            .on_disabled_hover_text(&no_notes_msg);
                        if let Some((name, _)) = &h.thing {
                            ui.add_enabled(false, Button::new(format!("Note on {name}…")))
                                .on_disabled_hover_text(&no_notes_msg);
                        }
                    }
                }
            });
            if let Some(comp) = open_composer {
                self.notes_state.composer = Some(comp);
            }
        }
        if !self.walking()
            && response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let note_hit = self
                .model
                .as_ref()
                .ok()
                .and_then(|m| self.note_pin_at(m, vp, rect, pos));
            if let Some(note_id) = note_hit {
                self.select_note(&note_id, true);
            } else if let Ok(m) = &self.model {
                let (a, b) = unproject(vp, rect, pos);
                let dir = (b - a).normalize();
                // A model in front of the block-out's own walls and floors wins.
                let thing = m
                    .pick_model(a, dir, self.cut, self.mask.as_deref())
                    .filter(|&(_, t)| m.level_hit(a, dir, self.cut).is_none_or(|w| t <= w + 0.01));
                if let Some((id, end)) = self.pin_at(m, vp, rect, pos) {
                    self.way = Some(id);
                    self.end = end;
                    self.selected = None;
                    self.placed = None;
                    self.mark = None;
                    self.note = None;
                } else if let Some(idx) = self.glyph_at(m, vp, rect, pos) {
                    self.mark = Some(idx);
                    self.placed = None;
                    self.selected = None;
                    self.way = None;
                    self.note = None;
                } else if let Some((n, _)) = thing {
                    self.placed = Some(n);
                    self.mark = None;
                    self.selected = None;
                    self.way = None;
                    self.note = None;
                } else {
                    let picked = m.pick(a, dir, self.cut).map(|r| r.id.clone());
                    self.selected = picked;
                    self.way = None;
                    self.placed = None;
                    self.mark = None;
                    self.note = None;
                }
            }
        }
        let ppp = ctx.pixels_per_point();
        let width = (rect.width() * ppp).min(if self.fast { FAST_WIDTH } else { MAX_WIDTH });
        let pixels = [width.round() as u32, (width / ASPECT).round() as u32];
        if let Err(e) = self.draw(&ctx, pixels) {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                e,
                FontId::proportional(14.),
                ERROR,
            );
            return;
        }
        let painter = ui.painter_at(rect);
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let Ok(model) = &self.model else { return };
        if self.walking() {
            let air = match &self.gpu {
                Some(Ok(gpu)) => gpu.stage.lighting().air_at(self.eye).room,
                _ => model.lighting.air_at(self.eye).room,
            };
            let mut text =
                "Walking  ·  WASD to move, Shift to run, drag to look  ·  T lantern  ·  Esc returns to the editor"
                    .to_owned();
            if let Some(room) = air {
                text.push_str(&format!("  ·  air {room}"));
            }
            banner(&painter, rect.left_top() + vec2(12., 10.), &text, WHITE);
            if self.reloading.is_some() {
                banner(
                    &painter,
                    rect.left_top() + vec2(12., 38.),
                    "Updating the place…",
                    MINT,
                );
            }
            return;
        }
        // Room ids at their markers: not for rooms cut away, nor behind
        // something unless selected.
        let below = |r: &&Room| self.cut.is_none_or(|c| r.floor() < c);
        for r in model.rooms.iter().filter(|r| r.room).filter(below) {
            let at = r.marker.unwrap_or_else(|| r.centre()) + Vec3::Y * 0.6;
            let Some(p) = project(vp, rect, at) else {
                continue;
            };
            let active = self.selected.as_deref() == Some(r.id.as_str());
            let to = at - self.eye;
            let hidden = self.ceilings
                && model
                    .first_hit(self.eye, to.normalize(), self.cut)
                    .is_some_and(|t| t < to.length() - 0.7);
            if active || !hidden {
                tag(&painter, p, &r.id, active);
            }
        }
        if let Some(r) = self.selected.as_deref().and_then(|id| model.room(id)) {
            let f = r.floor() + 0.03;
            let tint = ACCENT.gamma_multiply(0.18);
            if r.outline.is_empty() {
                let floor = [
                    vec3(r.min.x, f, r.min.y),
                    vec3(r.max.x, f, r.min.y),
                    vec3(r.max.x, f, r.max.y),
                    vec3(r.min.x, f, r.max.y),
                ];
                if let Some(points) = floor
                    .iter()
                    .map(|&p| project(vp, rect, p))
                    .collect::<Option<Vec<_>>>()
                {
                    painter.add(Shape::convex_polygon(points, tint, Stroke::NONE));
                }
            } else {
                for poly in &r.outline {
                    fill_floor_polygon(&painter, vp, rect, poly, f, tint);
                }
            }
            for (a, b) in edges(r.lo, r.hi) {
                if let Some((a, b)) = segment(vp, rect, a, b) {
                    painter.line_segment([a, b], Stroke::new(2_f32, ACCENT));
                }
            }
        }
        if let Some(n) = self.placed
            && let Some(p) = model.models.placed.get(n)
        {
            let (lo, hi) = if let Some(drag) = &self.edit.drag
                && drag.target == edit::DragTarget::Model(n)
            {
                let k = &model.models.kinds[p.kind];
                let at = Affine3A::from_rotation_translation(
                    Quat::from_rotation_y(drag.cur_yaw),
                    drag.cur_pos,
                );
                turned(at, k.lo, k.hi)
            } else {
                (p.lo, p.hi)
            };
            for (a, b) in edges(lo, hi) {
                if let Some((a, b)) = segment(vp, rect, a, b) {
                    painter.line_segment([a, b], Stroke::new(2_f32, ACCENT));
                }
            }
            let top = vec3((lo.x + hi.x) * 0.5, hi.y + 0.3, (lo.z + hi.z) * 0.5);
            if let Some(at) = project(vp, rect, top) {
                tag(&painter, at, &model.models.kinds[p.kind].id, true);
            }
        }
        self.draw_glyphs(model, vp, rect, &painter);
        self.pins(model, vp, rect, &painter);
        self.draw_note_pins(model, vp, rect, &painter, response.hover_pos());
        if !model.models.placed.is_empty() {
            let total = model.models.placed.len();
            let mut text = match &self.mask {
                None => format!("All {total} models drawn"),
                Some(m) => format!(
                    "Models of the rooms selected and near: {} of {total} drawn",
                    m.iter().take(total).filter(|&&b| b).count()
                ),
            };
            if self.lit
                && let Some(Ok(gpu)) = &self.gpu
            {
                let (shaded, all) = gpu.stage.lights_shaded();
                text += &match all {
                    0 => "  ·  no lights, only the ambient".to_owned(),
                    n if shaded < n => format!("  ·  lit by the {shaded} lights nearest of {n}"),
                    n => format!("  ·  lit by {n} lights"),
                };
            }
            painter.text(
                rect.left_top() + vec2(12., 10.),
                Align2::LEFT_TOP,
                text,
                FontId::proportional(12.),
                WHITE.gamma_multiply(0.75),
            );
        }
        let mut banner_y = if model.models.placed.is_empty() {
            10.
        } else {
            32.
        };
        if self.reloading.is_some() {
            banner(
                &painter,
                rect.left_top() + vec2(12., banner_y),
                "Updating the place…",
                MINT,
            );
            banner_y += 28.;
        }
        if let Some(text) = self.active_notice() {
            banner(
                &painter,
                rect.left_top() + vec2(12., banner_y),
                text,
                ACCENT,
            );
        }
        let hint = if self.placed.is_some() || self.mark.is_some() {
            "Drag to move (Ctrl free)  ·  [ ] turn 15° (Shift 90°)  ·  PgUp/PgDn raise/lower  ·  Ctrl+D duplicate  ·  Del remove  ·  Ctrl+Z/Y undo/redo"
        } else {
            "Drag to look  ·  WASD, Q, E and the wheel to move  ·  Shift faster  ·  F looks at the selection  ·  G walks  ·  Click a room, model, mark or pin to select it"
        };
        painter.text(
            rect.left_bottom() + vec2(12., -10.),
            Align2::LEFT_BOTTOM,
            hint,
            FontId::proportional(12.),
            WHITE.gamma_multiply(0.75),
        );
    }

    /// Draw the place with the game renderer when the view changed.
    fn draw(&mut self, ctx: &Context, size: [u32; 2]) -> Result<(), String> {
        // Only the models of the rooms selected and near the eye are drawn,
        // unless all are asked for.
        if let Ok(m) = &self.model {
            let chosen = if self.walking() {
                vec![]
            } else {
                self.chosen(m)
            };
            let mask = (!self.all_models).then(|| m.models_near(self.eye, &chosen, self.detail));
            if mask != self.mask {
                self.mask = mask;
                self.masks += 1;
            }
        }
        // Models playing a clip keep the view moving; a picture holds still,
        // unless it times the drawing.
        let timing = std::env::var_os("GW_DESIGN_TIME").is_some();
        let playing = matches!(&self.gpu, Some(Ok(gpu)) if gpu.stage.animated())
            && (timing || std::env::var_os("GW_DESIGN_PICTURE").is_none());
        if playing {
            if self.shown.is_some() {
                self.clock += ctx.input(|i| i.stable_dt).min(0.1);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        let lantern = self.lantern_on();
        let shown = Shown {
            eye: self.eye,
            yaw: self.yaw,
            pitch: self.pitch,
            size,
            version: self.version,
            cut: self.cut,
            ceilings: self.ceilings,
            clock: self.clock,
            models: self.masks,
            lit: self.lit,
            shadows: self.shadows,
            lantern,
            water_reflection: self.walk.is_some(),
            selected_mark: self.mark,
            drag: self.drag_rev,
        };
        if self.shown == Some(shown) && self.texture.is_some() && !timing {
            return Ok(());
        }
        let sight = self.sight();
        let Some(gpu) = &mut self.gpu else {
            return Ok(());
        };
        let gpu = gpu.as_mut().map_err(|e| e.clone())?;
        // Timed from here: the stage is built once, and only drawing counts.
        let begin = Instant::now();
        gpu.renderer.resize_frame(size[0], size[1]);
        gpu.stage.set_detail(self.detail);
        gpu.stage.set_all_models(self.all_models);
        gpu.stage.show_models(&gpu.renderer, self.mask.clone());
        if gpu.stage.lit() != self.lit {
            gpu.stage.set_lit(self.lit);
        }
        gpu.stage.set_lantern(lantern);
        gpu.stage.set_shadows(self.shadows);
        gpu.stage.set_water_reflection(self.walk.is_some());
        gpu.stage.set_effects(if self.walk.is_some() {
            world_viewer::desktop::level::Effects::All
        } else {
            world_viewer::desktop::level::Effects::Lights
        });
        gpu.stage.set_all_effects(self.all_models);
        gpu.stage.set_selected_marker(self.mark);
        let dt = self.clock - self.drawn;
        self.drawn = self.clock;
        gpu.stage.draw(&gpu.renderer, None, sight, dt, |_| {});
        let image = gpu.renderer.readback().map_err(|e| format!("{e:#}"))?;
        self.record_cost(begin);
        let color = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        );
        match &mut self.texture {
            Some(t) => t.set(color, TextureOptions::LINEAR),
            None => {
                self.texture = Some(ctx.load_texture("place view", color, TextureOptions::LINEAR))
            }
        }
        self.shown = Some(shown);
        Ok(())
    }

    fn record_cost(&mut self, begin: Instant) {
        if self.costs.len() >= 240 {
            self.costs.drain(..120);
        }
        self.costs.push(1000. * begin.elapsed().as_secs_f32());
    }

    /// The flat plan: footprints from above, north (-z) up.
    fn flat(&mut self, ui: &mut Ui) {
        let begin = Instant::now();
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let Ok(model) = &self.model else { return };
        let bands = model.bands();
        let band = self.band.and_then(|b| bands.get(b).copied());
        let shown: Vec<&Room> = {
            let mut v: Vec<&Room> = model
                .rooms
                .iter()
                .filter(|r| band.is_none_or(|b| within(b, r.floor())))
                .collect();
            v.sort_by(|a, b| a.floor().total_cmp(&b.floor()).then(b.room.cmp(&a.room)));
            v
        };
        let (min, max) = shown
            .iter()
            .fold((glam::Vec2::MAX, glam::Vec2::MIN), |(lo, hi), r| {
                (lo.min(r.min), hi.max(r.max))
            });
        let (min, max) = if model.level.terrain.is_some() {
            (min.min(model.low.xz()), max.max(model.high.xz()))
        } else {
            (min, max)
        };
        if shown.is_empty() && model.level.terrain.is_none() {
            self.record_cost(begin);
            return;
        }
        let (mut centre, mut scale) = self.plan.unwrap_or_else(|| {
            let span = (max - min).max(glam::Vec2::splat(1.));
            (
                (min + max) * 0.5,
                ((rect.width() - 60.) / span.x).min((rect.height() - 60.) / span.y),
            )
        });
        let ctx = ui.ctx().clone();
        let screen = |p: glam::Vec2, centre: glam::Vec2, scale: f32| {
            pos2(
                rect.center().x + (p.x - centre.x) * scale,
                rect.center().y + (p.y - centre.y) * scale,
            )
        };
        if self.reloading.is_none()
            && response.drag_started_by(PointerButton::Primary)
            && self.edit.can_edit()
            && let Some(p) = ctx
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        {
            self.try_start_drag_plan(rect, centre, scale, p);
        }
        if response.dragged() {
            if self.edit.drag.is_some() {
                if let Some(p) = response.interact_pointer_pos() {
                    let ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    let w = to_world(centre, scale, rect, p);
                    self.update_drag_plan(w, !ctrl);
                }
            } else {
                let d = response.drag_delta();
                centre -= glam::vec2(d.x, d.y) / scale;
            }
        }
        if response.drag_stopped() && self.edit.drag.is_some() {
            self.commit_drag();
        }
        if response.hovered() {
            let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0.
                && let Some(p) = response.hover_pos()
            {
                let before = to_world(centre, scale, rect, p);
                scale = (scale * (wheel * 0.003).exp()).clamp(0.5, 200.);
                let after = to_world(centre, scale, rect, p);
                centre += before - after;
            }
        }
        self.plan = Some((centre, scale));
        let Ok(model) = &self.model else { return };
        let bands = model.bands();
        let band = self.band.and_then(|b| bands.get(b).copied());
        let shown: Vec<&Room> = {
            let mut v: Vec<&Room> = model
                .rooms
                .iter()
                .filter(|r| band.is_none_or(|b| within(b, r.floor())))
                .collect();
            v.sort_by(|a, b| a.floor().total_cmp(&b.floor()).then(b.room.cmp(&a.room)));
            v
        };
        let in_band = |y: f32| band.is_none_or(|b| y >= b.0 - 1. && y <= b.1 + 4.);
        let screen = |p: glam::Vec2| screen(p, centre, scale);
        let site_spots = model.level.markers.iter().enumerate().filter_map(|(i, m)| {
            let at = self
                .drag_pos_for_mark(i)
                .unwrap_or_else(|| Vec3::from(m.position));
            (in_band(at.y) && m.kind.starts_with("site:")).then(|| (i, screen(at.xz())))
        });
        let sites = site_labels(ui.painter(), rect, &model.level, site_spots);
        let mut pick_plan_note: Option<String> = None;
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            let w = to_world(centre, scale, rect, p);
            let near_note = self
                .notes_state
                .file
                .notes
                .iter()
                .filter_map(|n| {
                    let at = self.note_pos(model, n);
                    if !in_band(at.y) {
                        return None;
                    }
                    let d = screen(at.xz()).distance(p);
                    (d < 12.).then(|| (n.id.clone(), d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(id, _)| id);
            let near = model.connections.iter().find_map(|c| {
                let end = c.ends.iter().position(|e| {
                    let s = screen(e.at.xz());
                    s.distance(p) < 12.
                })?;
                Some((c.id.clone(), end))
            });
            let near_glyph = model
                .level
                .markers
                .iter()
                .enumerate()
                .filter(|(_, m)| is_glyph_mark(m) && in_band(m.position[1]))
                .filter_map(|(i, m)| {
                    let d = screen(glam::vec2(m.position[0], m.position[2])).distance(p);
                    (d < 11.).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
            let near_model = model
                .models
                .placed
                .iter()
                .enumerate()
                .filter(|(_, pl)| in_band(pl.at.translation.y))
                .filter_map(|(i, pl)| {
                    let d = screen(Vec3::from(pl.at.translation).xz()).distance(p);
                    (d < 9.).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
            if let Some(note_id) = near_note {
                pick_plan_note = Some(note_id);
            } else if let Some(&(idx, _, _)) = sites.iter().find(|(_, _, r)| r.contains(p)) {
                self.mark = Some(idx);
                self.placed = None;
                self.selected = None;
                self.way = None;
                self.note = None;
            } else if let Some((id, end)) = near {
                self.way = Some(id);
                self.end = end;
                self.selected = None;
                self.placed = None;
                self.mark = None;
                self.note = None;
            } else if let Some(idx) = near_glyph {
                self.mark = Some(idx);
                self.placed = None;
                self.selected = None;
                self.way = None;
                self.note = None;
            } else if let Some(n) = near_model {
                self.placed = Some(n);
                self.mark = None;
                self.selected = None;
                self.way = None;
                self.note = None;
            } else {
                let hit = shown
                    .iter()
                    .rev()
                    .find(|r| room_hit(r, w))
                    .map(|r| r.id.clone());
                self.selected = hit;
                self.way = None;
                self.placed = None;
                self.mark = None;
                self.note = None;
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., PAGE);
        if let (Some(t), Some(image)) = (&model.level.terrain, &model.relief) {
            let tex = self.relief.get_or_insert_with(|| {
                ctx.load_texture("terrain relief", image.clone(), TextureOptions::LINEAR)
            });
            let g = &t.ground;
            let origin = glam::Vec2::from_array(g.origin.map(|v| v as f32));
            let end = origin + glam::vec2(g.width as f32, g.depth as f32);
            painter.image(
                tex.id(),
                Rect::from_two_pos(screen(origin), screen(end)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let (low, high) = model.rooms.iter().fold((f32::MAX, f32::MIN), |(l, h), r| {
            (l.min(r.floor()), h.max(r.floor()))
        });
        for r in &shown {
            let area = Rect::from_two_pos(screen(r.min), screen(r.max));
            let t = ((r.floor() - low) / (high - low).max(1.)).clamp(0., 1.);
            let fill = lerp_color(LOWER, UPPER, t);
            let active = self.selected.as_deref() == Some(r.id.as_str());
            let fill = if r.room {
                fill
            } else {
                fill.gamma_multiply(0.7)
            };
            let fill = if active {
                fill.gamma_multiply(1.4)
            } else {
                fill
            };
            let stroke = if active {
                Stroke::new(2.5_f32, ACCENT)
            } else {
                Stroke::new(1_f32, STROKE)
            };
            if r.outline.is_empty() {
                painter.rect(area, 2., fill, stroke, StrokeKind::Inside);
            } else {
                for poly in &r.outline {
                    let pts: Vec<Pos2> = poly.iter().map(|&p| screen(p)).collect();
                    fill_polygon(&painter, &pts, poly, fill);
                    painter.add(Shape::closed_line(pts, stroke));
                }
            }
            if r.room && area.width() > 26. && area.height() > 16. {
                painter.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    &r.id,
                    FontId::proportional(12.),
                    if active { ACCENT } else { WHITE },
                );
            }
        }
        // Placed models and light:/spawn marks on the plan.
        for (i, pl) in model.models.placed.iter().enumerate() {
            let at = self
                .drag_pos_for_model(i)
                .unwrap_or_else(|| Vec3::from(pl.at.translation));
            if !in_band(at.y) {
                continue;
            }
            let active = self.placed == Some(i);
            let p = screen(at.xz());
            let r = if active { 5.5 } else { 3.5 };
            let box_rect = Rect::from_center_size(p, vec2(r * 2., r * 2.));
            painter.rect(
                box_rect,
                1.5,
                if active { ACCENT } else { MODEL_PLAN },
                Stroke::new(
                    if active { 2_f32 } else { 1_f32 },
                    if active { WHITE } else { PAGE },
                ),
                StrokeKind::Outside,
            );
            if active {
                tag(
                    &painter,
                    p + vec2(0., -16.),
                    &model.models.kinds[pl.kind].id,
                    true,
                );
            }
        }
        draw_paths(
            &painter,
            &model.level,
            |i| {
                let at = self
                    .drag_pos_for_mark(i)
                    .unwrap_or_else(|| Vec3::from(model.level.markers[i].position));
                in_band(at.y).then(|| screen(at.xz()))
            },
            true,
        );
        for (i, m) in model.level.markers.iter().enumerate() {
            if !is_glyph_mark(m) {
                continue;
            }
            let at = self
                .drag_pos_for_mark(i)
                .unwrap_or_else(|| Vec3::from(m.position));
            if !in_band(at.y) {
                continue;
            }
            let active = self.mark == Some(i);
            let p = screen(at.xz());
            if let Some((bend, foot)) = self.fall_path(model, i, at) {
                fall_line(&painter, p, bend.map(|b| screen(b.xz())), screen(foot.xz()));
            }
            mark_glyph(&painter, p, glyph_kind(m), active, false);
            if active && !m.kind.starts_with("site:") {
                tag(&painter, p + vec2(0., -16.), &m.kind, true);
            }
        }
        // Connections over the rooms: lines between a link's ends, then pins.
        for c in &model.connections {
            let active = self.way.as_deref() == Some(c.id.as_str());
            if let [a, b] = c.ends.as_slice() {
                way_line(&painter, screen(a.at.xz()), screen(b.at.xz()), c, active);
            }
            for e in &c.ends {
                let p = screen(e.at.xz());
                pin(&painter, p, c.way, active, false);
                if active || scale > 3. {
                    tag(&painter, p + vec2(0., -20.), &c.label(), active);
                }
            }
        }
        draw_sites(&painter, &model.level, &sites, self.mark);
        // Notes on the plan, with hover tooltip.
        let mut hovered_plan_note: Option<(Pos2, String)> = None;
        for note in &self.notes_state.file.notes {
            let at = self.note_pos(model, note);
            if !in_band(at.y) {
                continue;
            }
            let active = self.note.as_deref() == Some(note.id.as_str());
            let p = screen(at.xz());
            notes::draw_pin(&painter, p, note.state, active, false);
            if active {
                tag(&painter, p + vec2(0., -20.), &note.id, true);
            }
            if let Some(hp) = response.hover_pos()
                && p.distance(hp) < 12.
            {
                hovered_plan_note = Some((p, format!("{} · {}", note.id, note.text)));
            }
        }
        if let Some((p, tip)) = hovered_plan_note {
            banner(&painter, p + vec2(12., -14.), &tip, WHITE);
        }
        // North and a scale bar.
        let corner = rect.left_bottom() + vec2(16., -16.);
        let metres = [1., 2., 5., 10., 20., 50., 100.]
            .into_iter()
            .find(|m| m * scale >= 60.)
            .unwrap_or(100.);
        painter.line_segment(
            [corner, corner + vec2(metres * scale, 0.)],
            Stroke::new(2_f32, WHITE),
        );
        painter.text(
            corner + vec2(0., -6.),
            Align2::LEFT_BOTTOM,
            format!("{metres:.0} m"),
            FontId::proportional(12.),
            WHITE,
        );
        // North is -z, up the plan.
        let tip = rect.right_top() + vec2(-24., 14.);
        painter.add(Shape::convex_polygon(
            vec![tip, tip + vec2(6., 12.), tip + vec2(-6., 12.)],
            WHITE,
            Stroke::NONE,
        ));
        painter.line_segment(
            [tip + vec2(0., 10.), tip + vec2(0., 24.)],
            Stroke::new(2_f32, WHITE),
        );
        painter.text(
            tip + vec2(0., 28.),
            Align2::CENTER_TOP,
            "N",
            FontId::proportional(12.),
            WHITE,
        );
        let mut banner_y = 10.;
        if self.reloading.is_some() {
            banner(
                &painter,
                rect.left_top() + vec2(12., banner_y),
                "Updating the place…",
                MINT,
            );
            banner_y += 28.;
        }
        if let Some(text) = self.active_notice() {
            banner(
                &painter,
                rect.left_top() + vec2(12., banner_y),
                text,
                ACCENT,
            );
        }
        if self.placed.is_some() || self.mark.is_some() {
            painter.text(
                rect.center_bottom() + vec2(0., -10.),
                Align2::CENTER_BOTTOM,
                "Drag to move (Ctrl free)  ·  [ ] turn 15° (Shift 90°)  ·  PgUp/PgDn raise/lower  ·  Ctrl+D duplicate  ·  Del remove  ·  Ctrl+Z/Y undo/redo",
                FontId::proportional(12.),
                WHITE.gamma_multiply(0.75),
            );
        }
        if let Some(note_id) = pick_plan_note {
            self.select_note(&note_id, true);
        }
        self.record_cost(begin);
    }
}

impl PlaceView {
    /// Each connection end's pin in the picture, if in front and under the cut.
    fn pin_spots(&self, m: &Model, vp: Mat4, rect: Rect) -> Vec<(usize, usize, Pos2)> {
        let mut out = vec![];
        for (i, c) in m.connections.iter().enumerate() {
            for (j, e) in c.ends.iter().enumerate() {
                if self.cut.is_some_and(|cut| e.at.y >= cut) {
                    continue;
                }
                if let Some(p) = project(vp, rect, e.at + Vec3::Y * PIN) {
                    out.push((i, j, p));
                }
            }
        }
        out
    }
    fn pin_at(&self, m: &Model, vp: Mat4, rect: Rect, at: Pos2) -> Option<(String, usize)> {
        self.pin_spots(m, vp, rect)
            .into_iter()
            .filter(|(.., p)| p.distance(at) < 14.)
            .min_by(|a, b| a.2.distance(at).total_cmp(&b.2.distance(at)))
            .map(|(i, j, _)| (m.connections[i].id.clone(), j))
    }
    /// Draw every connection in the 3D view: a stem and pin over each end,
    /// a line between a link's ends, and labels.
    fn pins(&self, m: &Model, vp: Mat4, rect: Rect, painter: &Painter) {
        let shown = |at: Vec3| self.cut.is_none_or(|cut| at.y < cut);
        for c in &m.connections {
            let active = self.way.as_deref() == Some(c.id.as_str());
            if let [a, b] = c.ends.as_slice()
                && shown(a.at)
                && shown(b.at)
                && let Some((p, q)) = segment(vp, rect, a.at + Vec3::Y * PIN, b.at + Vec3::Y * PIN)
            {
                way_line(painter, p, q, c, active);
            }
        }
        for (i, j, p) in self.pin_spots(m, vp, rect) {
            let c = &m.connections[i];
            let e = &c.ends[j];
            let active = self.way.as_deref() == Some(c.id.as_str());
            let to = e.at + Vec3::Y * PIN - self.eye;
            // Ceilings left out are no longer in the way.
            let hidden = self.ceilings
                && m.first_hit(self.eye, to.normalize(), self.cut)
                    .is_some_and(|t| t < to.length() - 0.5);
            if let Some((foot, _)) = segment(vp, rect, e.at, e.at + Vec3::Y * PIN) {
                painter.line_segment(
                    [foot, p],
                    Stroke::new(
                        2_f32,
                        colour(c.way).gamma_multiply(if hidden { 0.35 } else { 0.9 }),
                    ),
                );
            }
            pin(painter, p, c.way, active, hidden && !active);
            if active || !hidden {
                tag(painter, p + vec2(0., -22.), &c.label(), active);
            }
        }
    }

    fn edit_inspector_rows(&self, ui: &mut Ui, model: &Model, marker_idx: usize) {
        let Some(marker) = model.level.markers.get(marker_idx) else {
            return;
        };
        let src = model.level.marker_sources.get(marker_idx);
        heading(ui, "TWEAK");
        row(ui, "Kind", marker.kind.clone());
        row(
            ui,
            "Snap",
            edit::snap_name(src.map_or(marker.snap, |s| s.snap)).into(),
        );
        if let Some(path) = src.and_then(|s| s.path.as_deref()) {
            row(ui, "Path", path.to_owned());
        }
        if !self.edit.can_edit() {
            ui.add_space(4.);
            ui.label(small(edit::NO_TWEAK_FILE));
            return;
        }
        let Some(path) = src.and_then(|s| s.path.as_deref()) else {
            ui.add_space(4.);
            ui.label(small(edit::NO_ID));
            return;
        };
        if let Some((status, warn)) = self.edit.status_text(path) {
            ui.horizontal(|ui| {
                ui.add_sized([95., 20.], Label::new(small("Status")).halign(Align::Min));
                ui.label(RichText::new(status).color(if warn { ACCENT } else { MINT }));
            });
        }
        let copies = model
            .level
            .marker_sources
            .iter()
            .filter(|s| s.path.as_deref() == Some(path))
            .count();
        if copies > 1 {
            ui.add_space(4.);
            ui.colored_label(
                ACCENT,
                format!("placed {copies} times: an edit moves every copy"),
            );
        }
    }

    fn drag_pos_for_model(&self, n: usize) -> Option<Vec3> {
        self.edit
            .drag
            .as_ref()
            .filter(|d| d.target == edit::DragTarget::Model(n))
            .map(|d| d.cur_pos)
    }

    fn drag_yaw_for_model(&self, n: usize) -> Option<f32> {
        self.edit
            .drag
            .as_ref()
            .filter(|d| d.target == edit::DragTarget::Model(n))
            .map(|d| d.cur_yaw)
    }

    fn fall_path(&self, model: &Model, idx: usize, at: Vec3) -> Option<(Option<Vec3>, Vec3)> {
        let marker = &model.level.markers[idx];
        marker.effect()?;
        let yaw = self
            .drag_yaw_for_mark(idx)
            .unwrap_or_else(|| marker.angle());
        model.effects.fall_path(idx, at, yaw)
    }

    fn drag_pos_for_mark(&self, idx: usize) -> Option<Vec3> {
        self.edit
            .drag
            .as_ref()
            .filter(|d| d.target == edit::DragTarget::Mark(idx))
            .map(|d| d.cur_pos)
    }

    fn drag_yaw_for_mark(&self, idx: usize) -> Option<f32> {
        self.edit
            .drag
            .as_ref()
            .filter(|d| d.target == edit::DragTarget::Mark(idx))
            .map(|d| d.cur_yaw)
    }

    fn make_drag(&self, target: edit::DragTarget) -> Option<edit::Drag> {
        let model = self.model.as_ref().ok()?;
        let (marker_idx, pos, yaw, kind_hi_y) = match target {
            edit::DragTarget::Model(n) => {
                let p = model.models.placed.get(n)?;
                let kind = &model.models.kinds[p.kind];
                (p.marker, Vec3::from(p.at.translation), p.yaw, kind.hi.y)
            }
            edit::DragTarget::Mark(idx) => {
                let m = model.level.markers.get(idx)?;
                (idx, Vec3::from(m.position), m.angle(), 0.0)
            }
        };
        let source = model.level.marker_sources.get(marker_idx)?.clone();
        let path = source.path.clone()?;
        let marker_turn = model.level.markers.get(marker_idx)?.turn;
        Some(edit::Drag {
            target,
            path,
            source,
            marker_turn,
            orig_pos: pos,
            orig_yaw: yaw,
            cur_pos: pos,
            cur_yaw: yaw,
            kind_hi_y,
            moved: false,
        })
    }

    fn try_start_drag_3d(&mut self, vp: Mat4, rect: Rect, pos: Pos2) {
        let Ok(model) = &self.model else { return };
        let (a, b) = unproject(vp, rect, pos);
        let dir = (b - a).normalize();
        if let Some(n) = self.placed
            && let Some(p) = model.models.placed.get(n)
        {
            let middle = (p.lo + p.hi) * 0.5;
            let near_center = project(vp, rect, middle).is_some_and(|s| s.distance(pos) < 14.);
            if model.hits_placed(n, a, dir) || near_center {
                self.edit.drag = self.make_drag(edit::DragTarget::Model(n));
            }
        } else if let Some(idx) = self.mark
            && let Some(m) = model.level.markers.get(idx)
            && project(vp, rect, Vec3::from(m.position)).is_some_and(|s| s.distance(pos) < 14.)
        {
            self.edit.drag = self.make_drag(edit::DragTarget::Mark(idx));
        }
    }

    fn update_drag_3d(&mut self, vp: Mat4, rect: Rect, pos: Pos2, snap_grid: bool) {
        let (Some(drag), Ok(model)) = (&mut self.edit.drag, &self.model) else {
            return;
        };
        let (a, b) = unproject(vp, rect, pos);
        let dir = (b - a).normalize();
        let Some((new_pos, new_yaw)) = model.snap_cast(
            a,
            dir,
            place::SnapOptions {
                snap: drag.source.snap,
                cut: self.cut,
                ceilings: self.ceilings,
                kind_hi_y: drag.kind_hi_y,
                snap_grid,
            },
        ) else {
            return;
        };
        drag.cur_pos = new_pos;
        if let Some(y) = new_yaw {
            drag.cur_yaw = y;
        }
        drag.moved = true;
        if let Some(Ok(gpu)) = &mut self.gpu {
            match drag.target {
                edit::DragTarget::Model(n) => {
                    gpu.stage
                        .move_placement(&gpu.renderer, n, drag.cur_pos, drag.cur_yaw);
                    if let Some(placed) = model.models.placed.get(n) {
                        gpu.stage
                            .move_marker_effects(placed.marker, drag.cur_pos, drag.cur_yaw);
                    }
                    self.drag_rev += 1;
                }
                edit::DragTarget::Mark(idx) => {
                    gpu.stage
                        .move_marker_effects(idx, drag.cur_pos, drag.cur_yaw);
                    self.drag_rev += 1;
                }
            }
        }
    }

    fn try_start_drag_plan(&mut self, rect: Rect, centre: glam::Vec2, scale: f32, pos: Pos2) {
        let Ok(model) = &self.model else { return };
        let screen = |p: glam::Vec2| {
            pos2(
                rect.center().x + (p.x - centre.x) * scale,
                rect.center().y + (p.y - centre.y) * scale,
            )
        };
        if let Some(n) = self.placed
            && let Some(p) = model.models.placed.get(n)
            && screen(Vec3::from(p.at.translation).xz()).distance(pos) < 12.
        {
            self.edit.drag = self.make_drag(edit::DragTarget::Model(n));
        } else if let Some(idx) = self.mark
            && let Some(m) = model.level.markers.get(idx)
            && screen(glam::vec2(m.position[0], m.position[2])).distance(pos) < 12.
        {
            self.edit.drag = self.make_drag(edit::DragTarget::Mark(idx));
        }
    }

    fn update_drag_plan(&mut self, world_xz: glam::Vec2, snap_grid: bool) {
        let (Some(drag), Ok(model)) = (&mut self.edit.drag, &self.model) else {
            return;
        };
        let (x, z) = if snap_grid {
            (
                place::snap_quarter(world_xz.x, model.unit),
                place::snap_quarter(world_xz.y, model.unit),
            )
        } else {
            (world_xz.x, world_xz.y)
        };
        let y = if drag.source.snap == Snap::Floor {
            model
                .snap_floor_down(x, z, drag.orig_pos.y)
                .unwrap_or(drag.orig_pos.y)
        } else {
            drag.orig_pos.y
        };
        drag.cur_pos = vec3(x, y, z);
        drag.moved = true;
        if let Some(Ok(gpu)) = &mut self.gpu {
            match drag.target {
                edit::DragTarget::Model(n) => {
                    gpu.stage
                        .move_placement(&gpu.renderer, n, drag.cur_pos, drag.cur_yaw);
                    if let Some(placed) = model.models.placed.get(n) {
                        gpu.stage
                            .move_marker_effects(placed.marker, drag.cur_pos, drag.cur_yaw);
                    }
                    self.drag_rev += 1;
                }
                edit::DragTarget::Mark(idx) => {
                    gpu.stage
                        .move_marker_effects(idx, drag.cur_pos, drag.cur_yaw);
                    self.drag_rev += 1;
                }
            }
        }
    }

    fn commit_drag(&mut self) {
        let Some(drag) = self.edit.drag.take() else {
            return;
        };
        let Ok(model) = &self.model else { return };
        let unit = model.unit;
        let moved_pos = (drag.cur_pos - drag.orig_pos).length() > 1e-4;
        let moved_yaw = edit::angle_diff(drag.cur_yaw, drag.orig_yaw) > 1e-3;
        let rollback = |gpu: &mut Option<Result<Box<Gpu>, String>>, rev: &mut u64| {
            if let Some(Ok(gpu)) = gpu {
                match drag.target {
                    edit::DragTarget::Model(n) => {
                        gpu.stage
                            .move_placement(&gpu.renderer, n, drag.orig_pos, drag.orig_yaw);
                        if let Some(placed) = model.models.placed.get(n) {
                            gpu.stage.move_marker_effects(
                                placed.marker,
                                drag.orig_pos,
                                drag.orig_yaw,
                            );
                        }
                        *rev += 1;
                    }
                    edit::DragTarget::Mark(idx) => {
                        gpu.stage
                            .move_marker_effects(idx, drag.orig_pos, drag.orig_yaw);
                        *rev += 1;
                    }
                }
            }
        };
        if !drag.moved || (!moved_pos && !moved_yaw) {
            rollback(&mut self.gpu, &mut self.drag_rev);
            return;
        }
        let at = edit::world_to_frame(drag.cur_pos, unit, drag.source.at, drag.source.turn);
        let yaw = moved_yaw
            .then(|| edit::world_yaw_to_frame(drag.cur_yaw.to_degrees(), drag.marker_turn) as f64);
        let keep = self.selected_mark_key();
        match self.edit.set_mark(&drag.path, Some(at), yaw) {
            Ok(true) => self.start_reload(keep),
            Ok(false) => rollback(&mut self.gpu, &mut self.drag_rev),
            Err(e) => {
                rollback(&mut self.gpu, &mut self.drag_rev);
                self.say(e);
            }
        }
    }

    fn handle_edit_keys(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if self.walking()
            || self.reloading.is_some()
            || self.edit.drag.is_some()
            || !ui.is_enabled()
            || ctx.wants_keyboard_input()
        {
            return;
        }
        if self.edit.can_edit() {
            if ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y)
            }) {
                let keep = self.selected_mark_key();
                match self.edit.redo() {
                    Ok(true) => self.start_reload(keep),
                    Ok(false) => {}
                    Err(e) => self.say(e),
                }
                return;
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                let keep = self.selected_mark_key();
                match self.edit.undo() {
                    Ok(true) => self.start_reload(keep),
                    Ok(false) => {}
                    Err(e) => self.say(e),
                }
                return;
            }
        }
        if self.placed.is_none() && self.mark.is_none() {
            return;
        }
        let shift = ctx.input(|i| i.modifiers.shift);
        let turn_step = if shift { 90.0_f32 } else { 15.0_f32 };
        let turn_left =
            ctx.input(|i| i.key_pressed(Key::OpenBracket) || i.key_pressed(Key::OpenCurlyBracket));
        let turn_right = ctx
            .input(|i| i.key_pressed(Key::CloseBracket) || i.key_pressed(Key::CloseCurlyBracket));
        let page_up = ctx.input(|i| i.key_pressed(Key::PageUp));
        let page_down = ctx.input(|i| i.key_pressed(Key::PageDown));
        let delete = ctx.input(|i| i.key_pressed(Key::Delete));
        let duplicate = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D));
        if !(turn_left || turn_right || page_up || page_down || delete || duplicate) {
            return;
        }
        if !self.edit.can_edit() {
            self.say(edit::NO_TWEAK_FILE);
            return;
        }
        let Ok(model) = &self.model else { return };
        let Some(marker_idx) = self.selected_marker(model) else {
            return;
        };
        let Some(marker) = model.level.markers.get(marker_idx).cloned() else {
            return;
        };
        let Some(source) = model.level.marker_sources.get(marker_idx).cloned() else {
            return;
        };
        let Some(path) = source.path.clone() else {
            self.say(edit::NO_ID);
            return;
        };
        let unit = model.unit;
        let keep = self.selected_mark_key();
        if delete {
            match self.edit.remove_mark(&path) {
                Ok(()) => {
                    self.placed = None;
                    self.mark = None;
                    self.start_reload(None);
                }
                Err(e) => self.say(e),
            }
            return;
        }
        if duplicate {
            let local_at =
                edit::world_to_frame(Vec3::from(marker.position), unit, source.at, source.turn);
            let local_yaw = edit::world_yaw_to_frame(marker.angle().to_degrees(), source.turn);
            match self
                .edit
                .duplicate_mark(&path, &marker.kind, local_at, local_yaw, source.snap)
            {
                Ok(new_path) => self.start_reload(Some((new_path, 0))),
                Err(e) => self.say(e),
            }
            return;
        }
        if turn_left || turn_right {
            let delta = if turn_right { turn_step } else { -turn_step };
            let new_world_yaw = (marker.angle().to_degrees() + delta).rem_euclid(360.0);
            let written_yaw = edit::world_yaw_to_frame(new_world_yaw, marker.turn);
            match self.edit.set_mark(&path, None, Some(written_yaw as f64)) {
                Ok(true) => self.start_reload(keep),
                Ok(false) => {}
                Err(e) => self.say(e),
            }
            return;
        }
        if page_up || page_down {
            let delta_cells: f64 = if page_up { 0.25 } else { -0.25 };
            let (new_at, new_yaw) = if source.snap == Snap::Wall {
                let target = vec3(
                    marker.position[0],
                    marker.position[1] + delta_cells as f32 * unit,
                    marker.position[2],
                );
                match model.snap_wall_at_height(target, marker.angle(), self.cut, self.ceilings) {
                    Some((hit_pos, hit_yaw)) => {
                        let local = edit::world_to_frame(hit_pos, unit, source.at, source.turn);
                        let yaw = (edit::angle_diff(hit_yaw, marker.angle()) > 1e-3).then(|| {
                            edit::world_yaw_to_frame(hit_yaw.to_degrees(), marker.turn) as f64
                        });
                        (local, yaw)
                    }
                    None => {
                        let mut local = edit::world_to_frame(
                            Vec3::from(marker.position),
                            unit,
                            source.at,
                            source.turn,
                        );
                        local[1] += delta_cells;
                        (local, None)
                    }
                }
            } else {
                let mut local =
                    edit::world_to_frame(Vec3::from(marker.position), unit, source.at, source.turn);
                local[1] += delta_cells;
                (local, None)
            };
            match self.edit.set_mark(&path, Some(new_at), new_yaw) {
                Ok(true) => self.start_reload(keep),
                Ok(false) => {}
                Err(e) => self.say(e),
            }
        }
    }

    /// Screen positions of selectable `light:` and `spawn` marks in the 3D view.
    fn glyph_spots(&self, m: &Model, vp: Mat4, rect: Rect) -> Vec<(usize, Pos2)> {
        let mut out = vec![];
        for (i, marker) in m.level.markers.iter().enumerate() {
            if !is_glyph_mark(marker) {
                continue;
            }
            let at = self
                .drag_pos_for_mark(i)
                .unwrap_or_else(|| Vec3::from(marker.position));
            if self.cut.is_some_and(|cut| at.y >= cut) {
                continue;
            }
            if let Some(p) = project(vp, rect, at) {
                out.push((i, p));
            }
        }
        out
    }

    fn glyph_at(&self, m: &Model, vp: Mat4, rect: Rect, at: Pos2) -> Option<usize> {
        self.glyph_spots(m, vp, rect)
            .into_iter()
            .filter(|(_, p)| p.distance(at) < 12.)
            .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)))
            .map(|(i, _)| i)
    }

    fn draw_glyphs(&self, m: &Model, vp: Mat4, rect: Rect, painter: &Painter) {
        let spots: BTreeMap<usize, Pos2> = self.glyph_spots(m, vp, rect).into_iter().collect();
        let mut visible_sites = Vec::new();
        draw_paths(painter, &m.level, |i| spots.get(&i).copied(), true);
        for (&i, &p) in &spots {
            if !rect.contains(p) {
                continue;
            }
            let marker = &m.level.markers[i];
            let active = self.mark == Some(i);
            let at = self
                .drag_pos_for_mark(i)
                .unwrap_or_else(|| Vec3::from(marker.position));
            let to = at - self.eye;
            let len = to.length();
            let hidden = self.ceilings
                && len > 0.5
                && m.first_hit(self.eye, to / len, self.cut)
                    .is_some_and(|t| t < len - 0.4);
            if marker.kind.starts_with("site:") {
                if !hidden || active {
                    visible_sites.push((i, p));
                    mark_glyph(painter, p, GlyphKind::Site, active, false);
                }
                continue;
            }
            if let Some((bend, foot)) = self.fall_path(m, i, at)
                && let Some(end) = project(vp, rect, foot)
            {
                let joint = bend.and_then(|b| project(vp, rect, b));
                if bend.is_none() || joint.is_some() {
                    fall_line(painter, p, joint, end);
                }
            }
            mark_glyph(painter, p, glyph_kind(marker), active, hidden && !active);
            if active {
                tag(painter, p + vec2(0., -18.), &marker.kind, true);
            }
        }
        let sites = site_labels(painter, rect, &m.level, visible_sites.into_iter());
        draw_sites(painter, &m.level, &sites, self.mark);
    }

    fn note_pin_spots(&self, m: &Model, vp: Mat4, rect: Rect) -> Vec<(usize, Vec3, Pos2)> {
        let mut out = vec![];
        for (i, note) in self.notes_state.file.notes.iter().enumerate() {
            let at = self.note_pos(m, note);
            if self.cut.is_some_and(|cut| at.y >= cut) {
                continue;
            }
            let tip = at + Vec3::Y * notes::NOTE_STEM;
            if let Some(p) = project(vp, rect, tip) {
                out.push((i, at, p));
            }
        }
        out
    }

    fn note_pin_at(&self, m: &Model, vp: Mat4, rect: Rect, pos: Pos2) -> Option<String> {
        self.note_pin_spots(m, vp, rect)
            .into_iter()
            .filter(|(.., p)| p.distance(pos) < 15.)
            .min_by(|a, b| a.2.distance(pos).total_cmp(&b.2.distance(pos)))
            .map(|(i, ..)| self.notes_state.file.notes[i].id.clone())
    }

    fn draw_note_pins(
        &self,
        m: &Model,
        vp: Mat4,
        rect: Rect,
        painter: &Painter,
        hover: Option<Pos2>,
    ) {
        let mut hovered: Option<(f32, Pos2, String)> = None;
        for (i, at, p) in self.note_pin_spots(m, vp, rect) {
            let note = &self.notes_state.file.notes[i];
            let active = self.note.as_deref() == Some(note.id.as_str());
            let tip = at + Vec3::Y * notes::NOTE_STEM;
            let to = tip - self.eye;
            let len = to.length();
            let hidden = self.ceilings
                && len > 0.5
                && m.first_hit(self.eye, to / len, self.cut)
                    .is_some_and(|t| t < len - 0.5);
            if let Some((foot, _)) = segment(vp, rect, at, tip) {
                painter.line_segment(
                    [foot, p],
                    Stroke::new(
                        2_f32,
                        notes::note_colour(note.state).gamma_multiply(if hidden && !active {
                            0.4
                        } else {
                            0.9
                        }),
                    ),
                );
            }
            notes::draw_pin(painter, p, note.state, active, hidden && !active);
            if active {
                tag(painter, p + vec2(0., -22.), &note.id, true);
            }
            if let Some(hp) = hover {
                let d = p.distance(hp);
                if d < 15. && hovered.as_ref().is_none_or(|(best, ..)| d < *best) {
                    hovered = Some((d, p, format!("{} · {}", note.id, note.text)));
                }
            }
        }
        if let Some((_, p, tip)) = hovered {
            banner(painter, p + vec2(12., -16.), &tip, WHITE);
        }
    }

    fn capture_note_context(&mut self, vp: Mat4, rect: Rect, pos: Pos2) {
        let Ok(m) = &self.model else { return };
        let (a, b) = unproject(vp, rect, pos);
        let dir = (b - a).normalize();
        let surface_at = m
            .mesh_bvh
            .cast(a, dir, self.cut, self.ceilings, f32::INFINITY, |_| true)
            .map(|h| h.point)
            .or_else(|| m.first_hit(a, dir, self.cut).map(|t| a + dir * t));
        let thing = if let Some(idx) = self.glyph_at(m, vp, rect, pos) {
            m.level
                .marker_sources
                .get(idx)
                .and_then(|s| s.path.clone())
                .map(|p| (p.clone(), p))
        } else if let Some((n, _)) = m
            .pick_model(a, dir, self.cut, self.mask.as_deref())
            .filter(|&(_, t)| m.level_hit(a, dir, self.cut).is_none_or(|w| t <= w + 0.01))
        {
            let marker_idx = m.models.placed[n].marker;
            m.level
                .marker_sources
                .get(marker_idx)
                .and_then(|s| s.path.clone())
                .map(|p| (p.clone(), p))
        } else {
            None
        };
        self.notes_state.context_hit = Some(notes::NoteContextHit {
            screen_pos: pos,
            surface_at,
            thing,
        });
    }

    fn draw_note_composer(&mut self, ctx: &Context) {
        let Some(mut comp) = self.notes_state.composer.take() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            return;
        }
        let mut submit = false;
        let mut cancel = false;
        let screen = ctx.screen_rect();
        let pos = pos2(
            comp.pos
                .x
                .clamp(screen.left() + 16., (screen.right() - 320.).max(16.)),
            comp.pos
                .y
                .clamp(screen.top() + 16., (screen.bottom() - 120.).max(16.)),
        );
        Window::new(&comp.label)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(pos)
            .fixed_size(vec2(300., 0.))
            .show(ctx, |ui| {
                let edit_resp = ui.add(
                    TextEdit::singleline(&mut comp.text)
                        .hint_text("Write a note…")
                        .desired_width(f32::INFINITY),
                );
                if comp.focus {
                    edit_resp.request_focus();
                    comp.focus = false;
                }
                if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = true;
                }
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!comp.text.trim().is_empty(), Button::new("Add"))
                        .clicked()
                    {
                        submit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        if submit {
            let text = comp.text.trim().to_owned();
            if text.is_empty() {
                return;
            }
            if let Ok(model) = &self.model {
                let by = blockout_notes::default_author();
                match blockout_notes::add(
                    &self.notes_state.file,
                    &model.level,
                    &model.room_boxes,
                    comp.target,
                    text,
                    by,
                    None,
                )
                .and_then(|(updated, note)| {
                    self.notes_state.save_file(updated)?;
                    Ok(note.id)
                }) {
                    Ok(id) => {
                        self.select_note(&id, false);
                    }
                    Err(e) => self.say(e),
                }
            }
            return;
        }
        self.notes_state.composer = Some(comp);
    }
}

fn is_glyph_mark(marker: &Marker) -> bool {
    marker.kind.starts_with("site:")
        || marker.light().is_some()
        || marker.effect().is_some()
        || marker.crack().is_some()
        || marker.route().is_some()
        || marker.kind == "spawn"
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlyphKind {
    Site,
    Light,
    Effect,
    Spawn,
    /// A waypoint on a foe's route; true where the foe waits.
    Waypoint(bool),
    Crack,
}

fn glyph_kind(marker: &Marker) -> GlyphKind {
    if marker.kind.starts_with("site:") {
        GlyphKind::Site
    } else if marker.kind == "spawn" {
        GlyphKind::Spawn
    } else if marker.crack().is_some() {
        GlyphKind::Crack
    } else if let Some((_, pause)) = marker.route() {
        GlyphKind::Waypoint(pause.is_some())
    } else if marker.effect().is_some() {
        GlyphKind::Effect
    } else {
        GlyphKind::Light
    }
}

/// Headroom beyond the old view's GPU memory for a replacement to build in,
/// covering the CPU-side copies a build holds at its peak.
const SECOND_VIEW_HEADROOM: u64 = 5 << 29;

/// Whether a second view of the place fits beside the current one. Unknown
/// figures (another OS, an unreadable file) keep the old view walkable.
fn room_for_second_view(meminfo: Option<&str>, gpu: Option<u64>) -> bool {
    let available = meminfo.and_then(|m| {
        m.lines().find_map(|l| {
            let kib = l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?;
            kib.trim().parse::<u64>().ok().map(|k| k * 1024)
        })
    });
    match (available, gpu) {
        (Some(available), Some(gpu)) => available > gpu + SECOND_VIEW_HEADROOM,
        _ => true,
    }
}

/// Shared (GTT) GPU memory held by this process, from the DRM fdinfo files.
/// Dedicated VRAM is left out: it does not come from system memory.
fn own_gpu_bytes() -> Option<u64> {
    let mut clients = std::collections::HashMap::new();
    for entry in std::fs::read_dir("/proc/self/fdinfo").ok()?.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Some((client, gtt)) = drm_client_gtt(&text) {
            // Several descriptors can share one client: count it once.
            clients.insert(client, gtt);
        }
    }
    (!clients.is_empty()).then(|| clients.values().sum())
}

fn drm_client_gtt(fdinfo: &str) -> Option<(String, u64)> {
    let field = |key: &str| {
        fdinfo
            .lines()
            .find_map(|l| l.strip_prefix(key).map(str::trim))
    };
    let client = field("drm-client-id:")?.to_string();
    let kib = field("drm-memory-gtt:")?
        .strip_suffix("KiB")?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some((client, kib * 1024))
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn fall_line(painter: &Painter, start: Pos2, bend: Option<Pos2>, foot: Pos2) {
    let stroke = Stroke::new(2_f32, EFFECT_GLYPH.gamma_multiply(0.85));
    if let Some(lip) = bend {
        painter.line_segment([start, lip], stroke);
    }
    painter.line_segment([bend.unwrap_or(start), foot], stroke);
    painter.circle_stroke(foot, 3., stroke);
}

/// Connect consecutive visible points in both views, including a dragged point.
fn draw_paths(
    painter: &Painter,
    level: &Level,
    spot: impl Fn(usize) -> Option<Pos2>,
    numbers: bool,
) {
    let routes = level.routes().into_iter().map(|r| (r.points, ROUTE_GLYPH));
    let cracks = level.cracks().into_iter().map(|c| (c.points, CRACK_GLYPH));
    for (points, colour) in routes.chain(cracks) {
        let stroke = Stroke::new(2_f32, colour.gamma_multiply(0.85));
        let spots: Vec<Option<Pos2>> = points.iter().map(|&i| spot(i)).collect();
        for pair in spots.windows(2) {
            if let [Some(a), Some(b)] = pair {
                painter.line_segment([*a, *b], stroke);
            }
        }
        if numbers {
            for (n, p) in spots.iter().enumerate() {
                if let Some(p) = p {
                    painter.text(
                        *p + vec2(7., -7.),
                        Align2::LEFT_BOTTOM,
                        (n + 1).to_string(),
                        FontId::proportional(11.),
                        colour,
                    );
                }
            }
        }
    }
}

/// Draw a small marker glyph for a `light:`, `effect:`, `route:` or `spawn` mark.
fn mark_glyph(painter: &Painter, at: Pos2, kind: GlyphKind, active: bool, dim: bool) {
    let base = match kind {
        GlyphKind::Site => ACCENT,
        GlyphKind::Spawn => SPAWN_GLYPH,
        GlyphKind::Effect => EFFECT_GLYPH,
        GlyphKind::Light => LIGHT_GLYPH,
        GlyphKind::Waypoint(_) => ROUTE_GLYPH,
        GlyphKind::Crack => CRACK_GLYPH,
    };
    let fill = if dim { base.gamma_multiply(0.4) } else { base };
    let edge = if active {
        Stroke::new(2.2_f32, WHITE)
    } else {
        Stroke::new(1.4_f32, PAGE)
    };
    match kind {
        GlyphKind::Site => {
            painter.circle(at, if active { 6. } else { 4. }, fill, edge);
        }
        GlyphKind::Spawn => {
            let r = if active { 9.5 } else { 7. };
            let pts = vec![
                at + vec2(0., -r),
                at + vec2(r, 0.),
                at + vec2(0., r),
                at + vec2(-r, 0.),
            ];
            painter.add(Shape::convex_polygon(pts, fill, edge));
            painter.circle_filled(at, 2.2, PAGE);
        }
        GlyphKind::Effect => {
            let r = if active { 7.5 } else { 5.5 };
            let pts = vec![
                at + vec2(0., -r),
                at + vec2(r, 0.),
                at + vec2(0., r),
                at + vec2(-r, 0.),
            ];
            painter.add(Shape::convex_polygon(pts, fill, edge));
            let ray = r + 4.0;
            let stroke = Stroke::new(1.5_f32, fill);
            for d in [vec2(1., 0.), vec2(-1., 0.), vec2(0., 1.), vec2(0., -1.)] {
                painter.line_segment([at + d * (r + 0.5), at + d * ray], stroke);
            }
            painter.circle_filled(at, 2.0, WHITE);
        }
        GlyphKind::Crack => {
            painter.circle(at, if active { 6.5 } else { 4.5 }, fill, edge);
        }
        GlyphKind::Waypoint(pause) => {
            let r = if active { 6.5 } else { 4.5 };
            painter.circle(at, r, fill, edge);
            if pause {
                painter.circle_stroke(at, r + 4., Stroke::new(1.8_f32, fill));
            }
        }
        GlyphKind::Light => {
            let r = if active { 8. } else { 5.5 };
            painter.circle(at, r, fill, edge);
            let ray = r + 3.5;
            let stroke = Stroke::new(1.5_f32, fill);
            for d in [vec2(1., 0.), vec2(-1., 0.), vec2(0., 1.), vec2(0., -1.)] {
                painter.line_segment([at + d * (r + 1.), at + d * ray], stroke);
            }
        }
    }
}

fn colour(way: Way) -> Color32 {
    match way {
        Way::Entry => ENTRY,
        Way::Exit => EXIT,
        Way::Link => LINK,
    }
}

/// A connection end's mark, the same size at any distance: an entry points
/// down into the place, an exit up out of it, a link is a diamond.
fn pin(painter: &Painter, at: Pos2, way: Way, active: bool, dim: bool) {
    let r = if active { 12. } else { 9. };
    let fill = if dim {
        colour(way).gamma_multiply(0.4)
    } else {
        colour(way)
    };
    let points = match way {
        Way::Entry => vec![
            at + vec2(-r, -r * 0.8),
            at + vec2(r, -r * 0.8),
            at + vec2(0., r),
        ],
        Way::Exit => vec![
            at + vec2(-r, r * 0.8),
            at + vec2(r, r * 0.8),
            at + vec2(0., -r),
        ],
        Way::Link => vec![
            at + vec2(0., -r),
            at + vec2(r, 0.),
            at + vec2(0., r),
            at + vec2(-r, 0.),
        ],
    };
    let edge = if active {
        Stroke::new(2.5_f32, WHITE)
    } else {
        Stroke::new(1.5_f32, PAGE)
    };
    painter.add(Shape::convex_polygon(points, fill, edge));
}

/// The line between a link's two ends, with an arrow toward the far end when
/// it runs one way.
fn way_line(painter: &Painter, a: Pos2, b: Pos2, c: &Connection, active: bool) {
    let stroke = Stroke::new(
        if active { 3_f32 } else { 2_f32 },
        colour(c.way).gamma_multiply(0.85),
    );
    painter.line_segment([a, b], stroke);
    let d = b - a;
    if c.one_way && c.warning.is_none() && d.length() > 30. {
        let dir = d.normalized();
        let side = vec2(-dir.y, dir.x);
        let tip = a + d * 0.6;
        painter.add(Shape::convex_polygon(
            vec![
                tip + dir * 9.,
                tip - dir * 7. + side * 7.,
                tip - dir * 7. - side * 7.,
            ],
            colour(c.way),
            Stroke::new(1_f32, PAGE),
        ));
    }
}

fn row(ui: &mut Ui, key: &str, value: String) {
    ui.horizontal(|ui| {
        ui.add_sized([95., 20.], Label::new(small(key)).halign(Align::Min));
        ui.label(RichText::new(value).color(WHITE));
    });
}

/// Ambient and fog in the style of the place summary's Air row.
fn air_summary(ambient: Vec3, fog: Option<(Vec3, f32)>) -> String {
    match fog {
        None => format!("ambient {:.3}", ambient.max_element()),
        Some((_, d)) => format!("ambient {:.3}, fog {d:.3} per metre", ambient.max_element()),
    }
}

/// The room inspector's Air row text for room `id`.
fn room_air_text(lighting: &world_viewer::desktop::level::Lighting, id: &str) -> String {
    match lighting.room_air(id) {
        Some(room) => format!("its own: {}", air_summary(room.ambient, room.fog)),
        None => "the place's".to_owned(),
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

/// A cut that shows a floor with its walls but not the ceiling over it.
fn cut_over(floor: f32) -> f32 {
    (floor + 2.4).round()
}

fn within(band: (f32, f32), floor: f32) -> bool {
    floor >= band.0 - 0.01 && floor <= band.1 + 0.01
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn to_world(centre: glam::Vec2, scale: f32, rect: Rect, p: Pos2) -> glam::Vec2 {
    glam::vec2(
        centre.x + (p.x - rect.center().x) / scale,
        centre.y + (p.y - rect.center().y) / scale,
    )
}

fn banner(painter: &Painter, at: Pos2, text: &str, colour: Color32) {
    let font = FontId::proportional(12.5);
    let galley = painter.layout_no_wrap(text.to_owned(), font, colour);
    let rect = Rect::from_min_size(at, galley.size() + vec2(14., 8.));
    painter.rect_filled(rect, 4., PAGE.gamma_multiply(0.82));
    painter.galley(rect.min + vec2(7., 4.), galley, colour);
}

// Keep labels distinct even at coincident sites. Reserve dots before
// placing names, then try progressively farther rows on either side.
fn site_labels(
    painter: &Painter,
    rect: Rect,
    level: &Level,
    spots: impl Iterator<Item = (usize, Pos2)>,
) -> Vec<(usize, Pos2, Rect)> {
    let spots: Vec<_> = spots.filter(|(_, p)| rect.contains(*p)).collect();
    let mut occupied: Vec<_> = spots
        .iter()
        .map(|(_, p)| Rect::from_center_size(*p, vec2(12., 12.)))
        .collect();
    let mut labels = Vec::new();
    for (i, p) in spots {
        let Some(name) = level.markers[i].kind.strip_prefix("site:") else {
            continue;
        };
        let size = painter
            .layout_no_wrap(name.to_owned(), FontId::proportional(12.), WHITE)
            .size()
            + vec2(10., 4.);
        let mut chosen = None;
        'rows: for row in 0..16 {
            for side in [1., -1.] {
                let offset = if row == 0 {
                    0.
                } else {
                    ((row + 1) / 2) as f32 * if row % 2 == 1 { -1. } else { 1. }
                };
                let centre = p + vec2(side * (size.x * 0.5 + 8.), offset * (size.y + 2.));
                let r = Rect::from_center_size(centre, size);
                if rect.contains_rect(r) && !occupied.iter().any(|o| o.intersects(r)) {
                    chosen = Some(r);
                    break 'rows;
                }
            }
        }
        let r = chosen.unwrap_or_else(|| Rect::from_center_size(p + vec2(0., -18.), size));
        labels.push((i, p, r));
        occupied.push(r.expand(1.));
    }
    labels
}

fn draw_sites(
    painter: &Painter,
    level: &Level,
    labels: &[(usize, Pos2, Rect)],
    selected: Option<usize>,
) {
    for &(_, p, r) in labels {
        painter.line_segment([p, r.center()], Stroke::new(1_f32, ACCENT));
    }
    for &(i, _, r) in labels {
        if let Some(name) = level.markers[i].kind.strip_prefix("site:") {
            tag(painter, r.center(), name, selected == Some(i));
        }
    }
}

fn tag(painter: &Painter, at: Pos2, text: &str, active: bool) {
    let font = FontId::proportional(12.);
    let galley = painter.layout_no_wrap(text.to_owned(), font, if active { PAGE } else { WHITE });
    let rect = Rect::from_center_size(at, galley.size() + vec2(10., 4.));
    painter.rect_filled(
        rect,
        4.,
        if active {
            ACCENT
        } else {
            PAGE.gamma_multiply(0.75)
        },
    );
    painter.galley(rect.min + vec2(5., 2.), galley, WHITE);
}

/// A point's place in the picture, if it is in front of the eye.
fn project(vp: Mat4, rect: Rect, p: Vec3) -> Option<Pos2> {
    let c = vp * p.extend(1.);
    (c.w > 0.05).then(|| ndc_to_screen(rect, c.truncate() / c.w))
}

fn ndc_to_screen(rect: Rect, n: Vec3) -> Pos2 {
    pos2(
        rect.min.x + (n.x * 0.5 + 0.5) * rect.width(),
        rect.min.y + (0.5 - n.y * 0.5) * rect.height(),
    )
}

/// A line's part in front of the eye, in the picture.
fn segment(vp: Mat4, rect: Rect, a: Vec3, b: Vec3) -> Option<(Pos2, Pos2)> {
    const NEAR: f32 = 0.05;
    let (mut ca, mut cb) = (vp * a.extend(1.), vp * b.extend(1.));
    if ca.w < NEAR && cb.w < NEAR {
        return None;
    }
    if ca.w < NEAR {
        ca = ca.lerp(cb, (NEAR - ca.w) / (cb.w - ca.w));
    } else if cb.w < NEAR {
        cb = cb.lerp(ca, (NEAR - cb.w) / (ca.w - cb.w));
    }
    Some((
        ndc_to_screen(rect, ca.truncate() / ca.w),
        ndc_to_screen(rect, cb.truncate() / cb.w),
    ))
}

/// The ray through a point of the picture, as its near and far ends.
fn unproject(vp: Mat4, rect: Rect, p: Pos2) -> (Vec3, Vec3) {
    let ndc = glam::vec2(
        (p.x - rect.min.x) / rect.width() * 2. - 1.,
        1. - (p.y - rect.min.y) / rect.height() * 2.,
    );
    let inv = vp.inverse();
    (
        inv.project_point3(ndc.extend(0.)),
        inv.project_point3(ndc.extend(1.)),
    )
}

fn edges(lo: Vec3, hi: Vec3) -> [(Vec3, Vec3); 12] {
    let c = |x: bool, y: bool, z: bool| {
        vec3(
            if x { hi.x } else { lo.x },
            if y { hi.y } else { lo.y },
            if z { hi.z } else { lo.z },
        )
    };
    [
        (c(false, false, false), c(true, false, false)),
        (c(false, false, true), c(true, false, true)),
        (c(false, true, false), c(true, true, false)),
        (c(false, true, true), c(true, true, true)),
        (c(false, false, false), c(false, true, false)),
        (c(true, false, false), c(true, true, false)),
        (c(false, false, true), c(false, true, true)),
        (c(true, false, true), c(true, true, true)),
        (c(false, false, false), c(false, false, true)),
        (c(true, false, false), c(true, false, true)),
        (c(false, true, false), c(false, true, true)),
        (c(true, true, false), c(true, true, true)),
    ]
}

/// Whether world point `w` hits a room on the flat plan: inside one of its
/// outlines when it has any, otherwise inside its footprint rectangle.
fn room_hit(r: &Room, w: glam::Vec2) -> bool {
    if r.outline.is_empty() {
        (w.cmpge(r.min) & w.cmple(r.max)).all()
    } else {
        r.outline
            .iter()
            .any(|poly| place::point_in_polygon(w, poly))
    }
}

/// Ear-clipping triangulation of a simple 2D polygon, as index triples into
/// `pts`.
fn triangulate(pts: &[glam::Vec2]) -> Vec<[usize; 3]> {
    let mut rem: Vec<usize> = Vec::with_capacity(pts.len());
    for (i, &p) in pts.iter().enumerate() {
        if rem.last().is_none_or(|&j| pts[j] != p) {
            rem.push(i);
        }
    }
    while rem.len() > 1 && pts[rem[0]] == pts[rem[rem.len() - 1]] {
        rem.pop();
    }
    if rem.len() < 3 {
        return vec![];
    }
    let area2: f32 = (0..rem.len())
        .map(|i| {
            let (a, b) = (pts[rem[i]], pts[rem[(i + 1) % rem.len()]]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    if area2 == 0. {
        return vec![];
    }
    if area2 < 0. {
        rem.reverse();
    }
    let mut reflex: Vec<usize> = (0..rem.len())
        .filter(|&i| {
            let n = rem.len();
            let a = pts[rem[(i + n - 1) % n]];
            let b = pts[rem[i]];
            let c = pts[rem[(i + 1) % n]];
            (b - a).perp_dot(c - a) <= 0.
        })
        .map(|i| rem[i])
        .collect();
    let mut tris = Vec::with_capacity(rem.len() - 2);
    while rem.len() > 3 {
        let n = rem.len();
        let ear = (0..n).find(|&i| {
            let (ia, ib, ic) = (rem[(i + n - 1) % n], rem[i], rem[(i + 1) % n]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if (b - a).perp_dot(c - a) <= 0. {
                return false;
            }
            !reflex.iter().any(|&r| {
                if r == ia || r == ib || r == ic {
                    return false;
                }
                let p = pts[r];
                (b - a).perp_dot(p - a) >= 0.
                    && (c - b).perp_dot(p - b) >= 0.
                    && (a - c).perp_dot(p - c) >= 0.
            })
        });
        if let Some(i) = ear {
            let (ia, ib, ic) = (rem[(i + n - 1) % n], rem[i], rem[(i + 1) % n]);
            tris.push([ia, ib, ic]);
            rem.remove(i);
            reflex.retain(|&r| r != ib);
        } else if let Some(i) = (0..n).find(|&i| {
            let (a, b, c) = (
                pts[rem[(i + n - 1) % n]],
                pts[rem[i]],
                pts[rem[(i + 1) % n]],
            );
            (b - a).perp_dot(c - a).abs() <= 1e-6
        }) {
            let ib = rem.remove(i);
            reflex.retain(|&r| r != ib);
        } else {
            break;
        }
    }
    if rem.len() == 3 {
        tris.push([rem[0], rem[1], rem[2]]);
    }
    tris
}

/// Fill a simple polygon (convex or concave) on the flat plan.
fn fill_polygon(painter: &Painter, screen_pts: &[Pos2], world_pts: &[glam::Vec2], fill: Color32) {
    let tris = triangulate(world_pts);
    if tris.is_empty() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.vertices
        .extend(screen_pts.iter().map(|&pos| egui::epaint::Vertex {
            pos,
            uv: egui::epaint::WHITE_UV,
            color: fill,
        }));
    for [a, b, c] in tris {
        mesh.indices
            .extend_from_slice(&[a as u32, b as u32, c as u32]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Fill a simple polygon at height `y` in the 3D place view, clipping each
/// triangle against the near plane.
fn fill_floor_polygon(
    painter: &Painter,
    vp: Mat4,
    rect: Rect,
    world_pts: &[glam::Vec2],
    y: f32,
    fill: Color32,
) {
    const NEAR: f32 = 0.05;
    let tris = triangulate(world_pts);
    if tris.is_empty() {
        return;
    }
    let clip: Vec<glam::Vec4> = world_pts
        .iter()
        .map(|p| vp * vec3(p.x, y, p.y).extend(1.))
        .collect();
    let mut mesh = egui::Mesh::default();
    for [ia, ib, ic] in tris {
        let tri = [clip[ia], clip[ib], clip[ic]];
        let mut kept: Vec<glam::Vec4> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            if a.w >= NEAR {
                kept.push(a);
            }
            if (a.w >= NEAR) != (b.w >= NEAR) {
                let t = (NEAR - a.w) / (b.w - a.w);
                kept.push(a.lerp(b, t));
            }
        }
        if kept.len() < 3 {
            continue;
        }
        let base = mesh.vertices.len() as u32;
        for c in &kept {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: ndc_to_screen(rect, c.truncate() / c.w),
                uv: egui::epaint::WHITE_UV,
                color: fill,
            });
        }
        for i in 1..kept.len() - 1 {
            mesh.indices
                .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
        }
    }
    if !mesh.indices.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_view_needs_its_gpu_memory_and_headroom_free() {
        let gib = 1u64 << 30;
        let info = |g: u64| {
            format!(
                "MemTotal: 14000000 kB\nMemAvailable: {} kB\n",
                g * 1024 * 1024
            )
        };
        // The Old Mill view holds about 3.7 GB of shared GPU memory.
        let view = Some(3_700_000_000);
        assert!(room_for_second_view(Some(&info(8)), view));
        assert!(!room_for_second_view(Some(&info(5)), view));
        assert!(room_for_second_view(Some(&info(5)), Some(gib)));
        // Unknown figures keep walking on the old view.
        assert!(room_for_second_view(None, view));
        assert!(room_for_second_view(Some(&info(1)), None));
        assert!(room_for_second_view(Some("MemTotal: 1 kB\n"), view));
        let fdinfo = "pos:\t0\ndrm-driver:\tamdgpu\ndrm-client-id:\t31\n\
                      drm-memory-gtt: \t246784 KiB\ndrm-memory-vram:\t409828 KiB\n";
        assert_eq!(drm_client_gtt(fdinfo), Some(("31".into(), 246784 * 1024)));
        assert_eq!(drm_client_gtt("pos:\t0\nflags:\t02\n"), None);
    }

    #[test]
    fn outline_hit_and_triangulation_handle_concave_polygons() {
        // An L-shaped polygon of area 3 (2x2 square minus top-right 1x1 notch).
        let l = vec![
            glam::vec2(0., 0.),
            glam::vec2(2., 0.),
            glam::vec2(2., 1.),
            glam::vec2(1., 1.),
            glam::vec2(1., 2.),
            glam::vec2(0., 2.),
        ];
        assert!(place::point_in_polygon(glam::vec2(0.5, 0.5), &l));
        assert!(place::point_in_polygon(glam::vec2(1.5, 0.5), &l));
        assert!(place::point_in_polygon(glam::vec2(0.5, 1.5), &l));
        assert!(
            !place::point_in_polygon(glam::vec2(1.5, 1.5), &l),
            "in the notch"
        );
        assert!(!place::point_in_polygon(glam::vec2(-0.5, 0.5), &l));
        for poly in [l.clone(), l.iter().copied().rev().collect()] {
            let tris = triangulate(&poly);
            assert_eq!(tris.len(), 4);
            let area: f32 = tris
                .iter()
                .map(|&[a, b, c]| ((poly[b] - poly[a]).perp_dot(poly[c] - poly[a])).abs() * 0.5)
                .sum();
            assert!((area - 3.).abs() < 1e-5, "area {area}");
        }
    }

    fn open_loaded(place: &Place) -> PlaceView {
        let mut view = PlaceView::open(place);
        view.wait_for_plan();
        view
    }

    fn fake_view(dir: &Path) -> PlaceView {
        let path = dir.join("hall.plan.json");
        std::fs::write(
            &path,
            r#"{"version":1,"unit":0.5,"palette":{"stone":[0.4,0.4,0.4]},
            "steps":[{"op":"add","min":[0,0,0],"max":[10,1,10],"paint":"stone"}]}"#,
        )
        .unwrap();
        open_loaded(&Place {
            record: "hall".into(),
            path: path.to_string_lossy().into(),
            names: Default::default(),
        })
    }

    fn panel_text(view: &mut PlaceView) -> Vec<String> {
        let ctx = Context::default();
        let output = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| view.view(ui));
        });
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn slow_build_paints_wait_then_error_without_timing_a_frame() {
        let dir = tempfile::tempdir().unwrap();
        let mut view = fake_view(dir.path());
        let (finish, blocked) = mpsc::channel();
        view.reloading = Some(Job::start(view.gate.clone(), &view.path, None, move |_| {
            blocked.recv()?;
            anyhow::bail!("Cannot build this view")
        }));
        view.poll_reload(false);
        assert!(view.building().is_some());
        assert!(panel_text(&mut view).contains(&"Opening hall".into()));
        finish.send(()).unwrap();
        view.poll_reload(true);
        assert!(view.building().is_none());
        assert!(panel_text(&mut view).contains(&"Cannot build this view".into()));
        assert!(view.costs.is_empty());
    }

    #[test]
    fn superseded_worker_cannot_swap_its_place_into_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let mut view = fake_view(dir.path());
        let (entered, started) = mpsc::channel();
        let (finish, blocked) = mpsc::channel();
        view.reloading = Some(Job::start(view.gate.clone(), &view.path, None, move |_| {
            entered.send(()).unwrap();
            blocked.recv()?;
            anyhow::bail!("Stale error")
        }));
        started.recv().unwrap();
        let old = view.model.as_ref().unwrap().clone();
        let new = Arc::new(place::load(&view.path).unwrap());
        let replacement = new.clone();
        let eye = view.eye;
        view.reloading = Some(Job::start(view.gate.clone(), &view.path, None, move |_| {
            Ok(Update {
                model: Some(replacement),
                gpu: None,
            })
        }));
        view.poll_reload(false);
        assert!(Arc::ptr_eq(view.model.as_ref().unwrap(), &old));
        finish.send(()).unwrap();
        view.poll_reload(true);
        assert!(Arc::ptr_eq(view.model.as_ref().unwrap(), &new));
        assert_eq!(view.eye, eye);
        assert_eq!(view.version, 2);
        assert!(view.failure().is_none());
    }

    #[test]
    fn flat_plan_records_frame_times() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "R01": [
                    {"op": "add", "min": [0, -1, 0], "max": [10, 0, 10], "paint": "stone"},
                    {"op": "mark", "kind": "room", "at": [5, 0, 5]}
                ]
            },
            "steps": [{"op": "place", "part": "R01", "at": [0, 0, 0]}]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "p".into(),
            path: path.to_string_lossy().into_owned(),
            names: Default::default(),
        });
        view.tab = Tab::Plan;
        let ctx = Context::default();
        for _ in 0..5 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                CentralPanel::default().show(ctx, |ui| view.show(ui));
            });
        }
        assert_eq!(view.costs.len(), 5);
    }

    #[test]
    fn room_inspector_air_text_formats_own_and_place_air() {
        let plan: gw_assets::blockout::Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "U09": [
                    {"op": "add", "min": [0, 0, 0], "max": [8, 6, 8], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, 1], "max": [7, 5, 7]},
                    {"op": "mark", "kind": "room", "at": [4, 1, 4]}
                ],
                "U10": [
                    {"op": "add", "min": [0, 0, 0], "max": [8, 6, 8], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, 1], "max": [7, 5, 7]},
                    {"op": "mark", "kind": "room", "at": [4, 1, 4]}
                ],
                "U11": [
                    {"op": "add", "min": [0, 0, 0], "max": [8, 6, 8], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, 1], "max": [7, 5, 7]},
                    {"op": "mark", "kind": "room", "at": [4, 1, 4]}
                ]
            },
            "steps": [
                {"op": "place", "part": "U09", "at": [0, 0, 0]},
                {"op": "place", "part": "U10", "at": [10, 0, 0]},
                {"op": "place", "part": "U11", "at": [20, 0, 0]}
            ],
            "ambient": {
                "colour": [0.013, 0.022, 0.024],
                "strength": 14,
                "fog": {"colour": [0.009, 0.016, 0.015], "density": 0.04},
                "rooms": [
                    {
                        "rooms": ["U09"],
                        "colour": [0.02, 0.03, 0.01],
                        "strength": 10,
                        "fog": {"colour": [0.01, 0.02, 0.005], "density": 0.08}
                    },
                    {
                        "rooms": ["U10"],
                        "colour": [0.025, 0.01, 0.01],
                        "strength": 10
                    }
                ]
            }
        }))
        .unwrap();
        let level = plan.build().unwrap();
        let lighting = world_viewer::desktop::level::Lighting::load(&plan, &level);
        assert_eq!(
            room_air_text(&lighting, "U09"),
            "its own: ambient 0.300, fog 0.080 per metre"
        );
        assert_eq!(room_air_text(&lighting, "U10"), "its own: ambient 0.250");
        assert_eq!(room_air_text(&lighting, "U11"), "the place's");
    }

    #[test]
    fn moor_site_names_fit_on_plan() {
        let Some(path) = std::env::var_os("GW_REAL_PLAN") else {
            return;
        };
        let model = place::load(Path::new(&path)).unwrap();
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(880., 700.));
                let sites = model.level.markers.iter().enumerate().filter_map(|(i, m)| {
                    (m.kind.starts_with("site:") && is_glyph_mark(m))
                        .then_some((i, rect.center() + vec2(m.position[0], m.position[2]) * 0.64))
                });
                let tags = site_labels(ui.painter(), rect, &model.level, sites);
                assert!(tags.len() >= 30);
                for (i, (_, _, r)) in tags.iter().enumerate() {
                    assert!(rect.contains_rect(*r));
                    assert!(!tags[..i].iter().any(|(_, _, other)| r.intersects(*other)));
                }
            });
        });
    }

    #[test]
    fn terrain_sites_and_local_transfers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hill.plan.json");
        let plan = serde_json::json!({
            "version":1,"unit":1,"palette":{"stone":[0.3,0.2,0.1]},
            "terrain":{"file":"ground","materials":["stone"]},
            "connections":{"down":{},"stairs":{}},
            "steps":[{"op":"mark","kind":"site:Inside","at":[5,0,0],"yaw":270},
                     {"op":"mark","kind":"exit:down","at":[1,0,0]},
                     {"op":"mark","kind":"entry:down","at":[5,0,0],"yaw":270},
                     {"op":"mark","kind":"link:stairs","at":[6,0,0],"yaw":90},
                     {"op":"mark","kind":"link:stairs","at":[2,0,0],"yaw":90}]
        });
        let mut file = b"GWGROUND".to_vec();
        for n in [1i32, 64, 0, 0, 7, 1, 1000, 0] {
            file.extend(n.to_le_bytes());
        }
        file.resize(64 + 7 * 8, 0);
        file.extend([1, 1, 1, 0, 0, 1, 1]);
        std::fs::write(dir.path().join("ground"), file).unwrap();
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "hill".into(),
            path: path.to_string_lossy().into(),
            names: Default::default(),
        });
        let model = view.model.as_ref().unwrap();
        let site = &model.level.markers[0];
        assert!(is_glyph_mark(site));
        let at = Vec3::from(site.position);
        let yaw = -site.angle();
        view.walk_at(at, yaw).unwrap();
        assert_eq!(view.eye, vec3(5., EYE, 0.));
        view.walk_step(1., 0., false, 0.5);
        assert_eq!(view.eye, vec3(2., EYE, 0.));
        view.walk_step(0., 0., false, 0.1);
        assert_eq!(view.eye, vec3(2., EYE, 0.));
        view.walk_step(1., 0., false, 0.4);
        assert_eq!(view.eye, vec3(5., EYE, 0.));
        assert_eq!(view.yaw, yaw);
    }

    #[test]
    fn bare_terrain_loads_maps_and_walks_in_working_light() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("moor.plan.json");
        let plan = serde_json::json!({
            "version":1,"unit":0.25,"palette":{"stone":[0.3,0.2,0.1]},
            "terrain":{"file":"ground","materials":["stone"]},
            "steps":[{"op":"mark","kind":"spawn","at":[2,0,10]}]
        });
        let mut file = b"GWGROUND".to_vec();
        for n in [1i32, 64, 0, 0, 1, 3, 1000, 0] {
            file.extend(n.to_le_bytes());
        }
        file.resize(64, 0);
        for h in [451500i32, 1500, 0, 0, 0, 0] {
            file.extend(h.to_le_bytes());
        }
        file.extend([1, 1, 1]);
        std::fs::write(dir.path().join("ground"), file).unwrap();
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "moor".into(),
            path: path.to_string_lossy().into(),
            names: Default::default(),
        });
        let model = view.model.as_ref().unwrap();
        assert!(model.rooms.is_empty());
        assert_eq!(model.relief.as_ref().unwrap().size, [1, 3]);
        assert!(model.high.abs_diff_eq(vec3(1., 451.5, 3.), 0.001));
        let hit = model
            .first_hit(vec3(0.5, 10., 1.5), -Vec3::Y, None)
            .unwrap();
        assert!((hit - 9.25).abs() < 0.001);
        assert_eq!(
            model.level_hit(vec3(0.5, 20., 2.), -Vec3::Z, None),
            Some(1.)
        );
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| view.flat(ui));
        });
        assert!(view.relief.is_some());
        view.walk_start().unwrap();
        assert!(!view.lit);
        for _ in 0..12 {
            view.walk_step(1., 0., false, 0.1);
        }
        assert!((1.0..1.1).contains(&view.eye.z));
        assert!((view.eye.y - EYE - 1.5).abs() < 0.001);
    }

    #[test]
    fn walk_from_room_steps_level_and_escape_restores_editor_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4], "ceiling": [0.2, 0.2, 0.2]},
            "parts": {
                "R01": [
                    {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
                    {"op": "add", "min": [0, 7, 0], "max": [20, 8, 20], "paint": "ceiling"},
                    {"op": "mark", "kind": "room", "at": [10, 1, 10]}
                ]
            },
            "steps": [{"op": "place", "part": "R01", "at": [0, 0, 0]}]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "p".into(),
            path: path.to_string_lossy().into_owned(),
            names: Default::default(),
        });
        assert!(view.select("R01"));
        view.eye = vec3(12., 9., 15.);
        view.yaw = 0.4;
        view.pitch = -0.35;
        view.lit = false;
        view.shadows = true;
        view.cut = Some(2.5);
        view.ceilings = false;
        let saved = (
            view.eye,
            view.yaw,
            view.pitch,
            view.lit,
            view.shadows,
            view.cut,
            view.ceilings,
            view.selected.clone(),
        );

        view.walk_room("R01").unwrap();
        assert!(view.walking());
        assert!(view.lantern_on(), "lantern starts on in walk mode");
        view.set_lantern(false);
        assert!(!view.lantern_on());
        view.set_lantern(true);
        assert!(view.lantern_on());
        assert!(view.tab == Tab::View);
        assert!(view.lit);
        assert_eq!(view.cut, None);
        assert!(view.ceilings);
        assert_eq!(view.pitch, 0.);
        assert!((view.yaw - 0.4).abs() < 1e-6, "keeps editor yaw");
        // Floor top is at y = 0.5 m; room marker is at (5, 0.5, 5).
        assert!(
            view.eye.abs_diff_eq(vec3(5., 0.5 + EYE, 5.), 1e-5),
            "{}",
            view.eye
        );

        let before = view.eye;
        assert!(view.walk_step(1., 0., false, 0.1));
        assert!(
            (view.eye.y - (0.5 + EYE)).abs() < 1e-5,
            "moves level: {}",
            view.eye
        );
        let moved = (view.eye - before).xz();
        let expected = forward(0.4, 0.).xz() * WALK_SPEED * 0.1;
        assert!(moved.abs_diff_eq(expected, 1e-4), "{moved} vs {expected}");

        view.stop_walk();
        assert!(!view.walking());
        assert!(!view.lantern_on(), "free camera has no lantern");
        assert_eq!(
            (
                view.eye,
                view.yaw,
                view.pitch,
                view.lit,
                view.shadows,
                view.cut,
                view.ceilings,
                view.selected.clone(),
            ),
            saved
        );
    }

    #[test]
    fn walk_start_notices_missing_start_or_floor_and_uses_entry_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str, plan: serde_json::Value| {
            let path = dir.path().join(name);
            std::fs::write(&path, plan.to_string()).unwrap();
            open_loaded(&Place {
                record: "p".into(),
                path: path.to_string_lossy().into_owned(),
                names: Default::default(),
            })
        };

        // No spawn and no entry marker.
        let mut no_start = open(
            "none.plan.json",
            serde_json::json!({
                "version": 1, "unit": 0.5, "palette": {"stone": [0.4, 0.4, 0.4]},
                "steps": [{"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "stone"}]
            }),
        );
        assert!(no_start.walk_start().is_err());
        assert!(!no_start.walking());
        assert_eq!(
            no_start.active_notice(),
            Some("This place has no spawn or entry: select a room and walk from there")
        );

        // Start marker over no floor.
        let mut no_floor = open(
            "air.plan.json",
            serde_json::json!({
                "version": 1, "unit": 0.5, "palette": {"stone": [0.4, 0.4, 0.4]},
                "steps": [
                    {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "stone"},
                    {"op": "mark", "kind": "spawn", "at": [40, 1, 40]}
                ]
            }),
        );
        assert!(no_floor.walk_start().is_err());
        assert!(!no_floor.walking());
        assert_eq!(no_floor.active_notice(), Some("No floor under the start"));

        // Entry fallback on a floor.
        let mut entry = open(
            "entry.plan.json",
            serde_json::json!({
                "version": 1, "unit": 0.5, "palette": {"stone": [0.4, 0.4, 0.4]},
                "connections": {"in": {"leads_to": "Moor"}},
                "steps": [
                    {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
                    {"op": "mark", "kind": "entry:in", "at": [10, 1, 10], "turn": 1, "yaw": 30}
                ]
            }),
        );
        entry.walk_start().unwrap();
        assert!(entry.walking());
        assert!(entry.eye.abs_diff_eq(vec3(5., 0.5 + EYE, 5.), 1e-5));
        assert!((entry.yaw - -(90f32 + 30.).to_radians()).abs() < 1e-5);
    }

    #[test]
    fn effect_marks_are_selectable_glyph_marks_in_design_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fx.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "tweaks": "fx.tweaks.json",
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "smoke": {"effect": "chimney", "scale": 0.6},
                "spill": {"effect": "falls", "run": [0, -1, 0.75], "to": [0, -2, 1]}
            },
            "parts": {
                "U03": [
                    {"op": "add", "min": [0, 0, 0], "max": [16, 1, 16], "paint": "stone"},
                    {"op": "mark", "id": "room", "kind": "room", "at": [8, 1, 8]},
                    {"op": "mark", "id": "u03-smoke-1", "kind": "effect:smoke", "at": [6, 3, 6]},
                    {"op": "mark", "id": "lip", "kind": "effect:spill", "turn": 1, "at": [4, 5, 4]}
                ]
            },
            "steps": [{"op": "place", "part": "U03", "at": [0, 0, 0]}]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "fx".into(),
            path: path.to_string_lossy().into_owned(),
            names: Default::default(),
        });
        assert!(view.select_mark_path("U03/u03-smoke-1"));
        let model = view.model.as_ref().unwrap();
        let idx = view.mark.expect("effect mark selected");
        let marker = &model.level.markers[idx];
        assert!(is_glyph_mark(marker));
        assert!(glyph_kind(marker) == GlyphKind::Effect);
        assert_eq!(model.effects.len(), 2);
        assert!(view.select_mark_path("U03/lip"));
        let model = view.model.as_ref().unwrap();
        let i = view.mark.unwrap();
        assert!(glyph_kind(&model.level.markers[i]) == GlyphKind::Effect);
        let (bend, foot) = view.fall_path(model, i, vec3(2., 2.5, 2.)).unwrap();
        assert!(bend.unwrap().abs_diff_eq(vec3(2.75, 1.5, 2.), 1e-5));
        assert!(foot.abs_diff_eq(vec3(3., 0.5, 2.), 1e-5));
    }

    #[test]
    fn route_waypoints_are_drawn_in_order_and_drag_into_tweaks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("foes.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "tweaks": "foes.tweaks.json",
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "U03": [
                    {"op": "add", "min": [0, 0, 0], "max": [16, 1, 16], "paint": "stone"},
                    {"op": "mark", "id": "room", "kind": "room", "at": [8, 1, 8]},
                    {"op": "mark", "id": "gate.wp.1", "kind": "route:gate:pause=3", "at": [10, 1, 4]},
                    {"op": "mark", "id": "gate.wp.0", "kind": "route:gate", "at": [4, 1, 4]},
                    {"op":"mark","id":"split","kind":"crack:fork","at":[2,1,2],"width":0.4},
                    {"op":"mark","id":"split.p.1","kind":"crack:fork","at":[4,1,6]},
                    {"op": "mark", "id": "gate.wp.2", "kind": "route:gate", "at": [10, 1, 12]}
                ]
            },
            "steps": [{"op": "place", "part": "U03", "at": [0, 0, 0]}]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let mut view = open_loaded(&Place {
            record: "foes".into(),
            path: path.to_string_lossy().into_owned(),
            names: Default::default(),
        });
        let model = view.model.as_ref().unwrap();
        let routes = model.level.routes();
        assert_eq!(routes.len(), 1);
        let xs: Vec<f32> = routes[0]
            .points
            .iter()
            .map(|&i| model.level.markers[i].position[0])
            .collect();
        assert_eq!(xs, [2., 5., 5.], "walking order follows the wp numbers");
        assert!(view.select_mark_path("U03/gate.wp.1"));
        let idx = view.mark.expect("waypoint selected");
        let marker = &view.model.as_ref().unwrap().level.markers[idx];
        assert!(is_glyph_mark(marker));
        assert!(glyph_kind(marker) == GlyphKind::Waypoint(true));
        let mut drag = view
            .make_drag(edit::DragTarget::Mark(idx))
            .expect("waypoints drag");
        drag.cur_pos = drag.orig_pos + Vec3::new(1., 0., 0.);
        drag.moved = true;
        view.edit.drag = Some(drag);
        view.commit_drag();
        let tweaks = std::fs::read_to_string(dir.path().join("foes.tweaks.json")).unwrap();
        assert!(tweaks.contains("gate.wp.1"), "{tweaks}");
        assert!(view.select_mark_path("U03/split.p.1"));
        let idx = view.mark.unwrap();
        let marker = &view.model.as_ref().unwrap().level.markers[idx];
        assert!(is_glyph_mark(marker) && glyph_kind(marker) == GlyphKind::Crack);
        let mut drag = view.make_drag(edit::DragTarget::Mark(idx)).unwrap();
        drag.cur_pos = drag.orig_pos + Vec3::X;
        drag.moved = true;
        view.edit.drag = Some(drag);
        view.commit_drag();
        let tweaks = std::fs::read_to_string(dir.path().join("foes.tweaks.json")).unwrap();
        assert!(tweaks.contains("split.p.1"), "{tweaks}");
        assert_eq!(view.model.as_ref().unwrap().level.cracks()[0].width, 0.4);
    }
}
