//! Fly through and walk a block-out level in the game renderer.
//!
//! `level PLAN.json|LEVEL.glb [--quality low|high]`
//!
//! A plan is compiled on start. Walk uses the metre grid on terrain plans.
//! Elsewhere it
//! uses the level's own collision boxes: you stand on the highest box top
//! under you, climb ledges up to a step, fall into pits, and walls stop you.
use anyhow::{Context, Result, bail};
use glam::{Quat, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_assets::blockout::{Level, Plan};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
use winit::keyboard::KeyCode::*;
mod reach;
mod tour;
use world_viewer::{
    desktop::{
        self, Button, Demo, Input, Quality,
        level::{
            self, EYE, HEIGHT, LevelStage, RADIUS, STEP, Solid, blocked, bounds, forward, ground,
            overview, solids,
        },
    },
    landscape::Sight,
    overlay::Overlay,
    renderer::Renderer,
};

const INK: [f32; 3] = [0.03, 0.04, 0.06];
const LABEL: [f32; 3] = [1., 0.86, 0.6];
const TEXT: [f32; 3] = [0.9, 0.93, 1.];

#[derive(Default)]
struct View {
    at: Option<(Vec3, f32, f32)>,
    walk: bool,
    walk_from: Option<String>,
    walk_yaw: Option<f32>,
    cut: Option<f32>,
    no_ceilings: bool,
    all_models: bool,
    lit: bool,
    shadows: bool,
    lantern: bool,
    no_water_reflection: bool,
    no_parallax: bool,
    no_cull: bool,
    full_detail: bool,
    detail: Option<f32>,
    /// The share of their distance that the ground's plants are drawn to.
    cover: Option<f32>,
    cull_pixels: Option<f32>,
    no_cracks: bool,
    no_model_shadows: bool,
    effects: level::Effects,
    hour: Option<f32>,
}

/// A plain day for looking at a zone's hours, sunrise at six and sunset at
/// eighteen: how dark it is and which side of the day, as `set_hour` takes them.
fn hour_light(hour: f32) -> (f32, f32) {
    let elevation = 40. * ((hour - 6.) / 12. * std::f32::consts::PI).sin();
    (((9. - elevation) / 21.).clamp(0., 1.), if hour < 12. { 0. } else { 1. })
}

/// The share of their distance that plants are drawn to at a step of ground cover.
fn cover_share(step: &str) -> Result<f32> {
    let steps = world_viewer::landscape::PLANT_REACH;
    steps.iter().find(|(name, _)| step.eq_ignore_ascii_case(name)).map(|&(_, share)| share)
        .with_context(|| format!("--cover {step}: expected far, medium, low or off"))
}

#[test]
fn a_step_of_ground_cover_is_named_as_in_the_game() {
    let shares = ["far", "Medium", "low", "off"].map(|s| cover_share(s).unwrap());
    assert_eq!(shares, [1., 0.6, 0.4, 0.]);
    assert!(cover_share("near").is_err());
}

/// Legacy box props have an origin-based cutoff.
const MODELS_NEAR: f32 = 40.;

static SOURCE: OnceLock<(PathBuf, View)> = OnceLock::new();

enum Mode {
    Fly,
    Walk { feet: f32, fall: f32 },
}

fn site_marks(level: &Level) -> Vec<(Vec3,String,bool)> {
    level.markers.iter().filter_map(|m| {
        let name = m.kind.strip_prefix("site:")?;
        let at = Vec3::from(m.position);
        let inside = level.terrain.as_deref().is_some_and(|t|level::inside_terrain(t,at+Vec3::Y*EYE));
        Some((at,name.to_owned(),inside))
    }).collect()
}

// Screen-space navigation pins. Prefer nearer sites when labels overlap.
fn draw_sites(o: &mut Overlay, sites: &[(Vec3,String,bool)], eye: Vec3, cut: Option<f32>, inside: bool) {
    let mut visible = sites.iter().filter_map(|(at,name,interior)| {
        if *interior != inside { return None; }
        if cut.is_some_and(|h| at.y>=h) { return None; }
        let p = o.visible(*at)?;
        Some((eye.distance_squared(*at),p,name))
    }).collect::<Vec<_>>();
    visible.sort_by(|a,b| a.0.total_cmp(&b.0));
    let mut used = Vec::<(Vec2,Vec2)>::new();
    for (_,p,name) in visible {
        let size = vec2(o.text_width(&world_viewer::font::BODY,name)+14.,24.);
        let limit = o.layout().size-size;
        if limit.min_element()<0. { continue; }
        for row in 0..5 {
            let lo = (p-vec2(size.x*0.5,36.+27.*row as f32)).clamp(Vec2::ZERO,limit);
            let hi = lo+size;
            if used.iter().any(|&(a,b)| lo.cmplt(b).all() && hi.cmpgt(a).all()) { continue; }
            used.push((lo,hi));
            o.line(p,lo+vec2(size.x*0.5,size.y),1.,LABEL,0.85);
            o.rect(p-Vec2::splat(2.),Vec2::splat(4.),LABEL,1.);
            o.rect(lo,size,INK,0.85);
            o.text(lo+vec2(7.,17.),name,LABEL);
            break;
        }
    }
}

struct Viewer {
    sites: Vec<(Vec3,String,bool)>,
    name: String,
    stage: LevelStage,
    solids: Vec<Solid>,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    speed: f32,
    mode: Mode,
    straight_walk: bool,
    notice: Option<(String, f32)>,
    help: bool,
    home: (Vec3, f32, f32),
    /// The level with and without ceilings, and whether they are hidden.
    ceilings: level::Ceilings,
    no_ceilings: bool,
    /// Where each placed model stands, and whether all are drawn rather
    /// than those within `MODELS_NEAR`.
    models: Vec<Option<Vec3>>,
    all_models: bool,
    /// Whether the player's lantern is switched on (lit views only).
    lantern: bool,
}

impl Viewer {
    /// Draw the models near the eye, or every one.
    fn show_models(&mut self, r: &Renderer) {
        self.stage.set_all_models(self.all_models);
        let shown = (!self.all_models).then(|| {
            self.models
                .iter()
                .map(|at| at.is_none_or(|p| p.distance(self.eye) < MODELS_NEAR * self.stage.land.detail))
                .collect()
        });
        self.stage.show_models(r, shown);
    }
    /// Draw the level with or without its ceilings. Walking keeps the
    /// plan's own boxes either way.
    fn show_ceilings(&mut self, r: &Renderer) -> Result<()> {
        let level = self.ceilings.level(!self.no_ceilings)?;
        self.stage.replace(r, level)
    }
    fn toggle_ceilings(&mut self, r: &Renderer, now: f32) {
        if !self.ceilings.marked {
            self.say(
                "No ceilings marked: no palette entry starts with \"ceiling\"",
                now + 3.,
            );
            return;
        }
        self.no_ceilings = !self.no_ceilings;
        if let Err(e) = self.show_ceilings(r) {
            self.no_ceilings = !self.no_ceilings;
            self.say(format!("Ceilings: {e:#}"), now + 5.);
            return;
        }
        self.say(
            if self.no_ceilings {
                "Ceilings hidden"
            } else {
                "Ceilings shown"
            },
            now,
        );
    }
    fn toggle_walk(&mut self, now: f32) {
        self.mode = match self.mode {
            Mode::Walk { .. } => {
                self.lantern = false;
                self.stage.set_lantern(false);
                self.say("Flying", now);
                Mode::Fly
            }
            Mode::Fly => match level::floor_at(self.stage.terrain(), &self.solids, self.eye.xz(), self.eye.y - STEP) {
                Some(feet) => {
                    self.lantern = true;
                    self.stage.set_lantern(true);
                    self.say("Walking at player height", now);
                    self.eye.y = level::walking_eye(self.stage.terrain(), self.eye.xz(), feet, None);
                    Mode::Walk { feet, fall: 0. }
                }
                None => {
                    self.say("No floor under you. Fly over a floor, then press F", now);
                    Mode::Fly
                }
            },
        };
    }
    /// Read the file again, keeping the eye where it is.
    fn reload(&mut self, r: &Renderer, now: f32) {
        let Some((path, view)) = SOURCE.get() else {
            return;
        };
        let reloaded = level::read_with_cracks(path, !view.no_cracks).and_then(|place| {
            if let Some(line) = gw_assets::blockout::tweak::summary(&place.tweaks) {
                eprintln!("{line}");
            }
            self.ceilings = level::Ceilings::new(&place);
            self.show_ceilings(r)?;
            self.stage.set_models(r, &place.models)?;
            self.models = feet(&place.models);
            self.stage.set_surfaces(r, &place.surfaces);
            self.stage.set_lighting(&place.lighting);
            self.stage.set_placed_effects(r, &place.effects);
            Ok(place.level)
        });
        match reloaded {
            Ok(level) => {
                self.sites = site_marks(&level);
                self.solids = solids(&level);
                self.say(format!("Reloaded: {} cells", level.cells), now);
            }
            Err(e) => self.say(format!("Not reloaded: {e:#}"), now + 7.),
        }
    }
    fn say(&mut self, text: impl Into<String>, now: f32) {
        self.notice = Some((text.into(), now + 3.));
    }
    fn forward(&self) -> Vec3 {
        forward(self.yaw, self.pitch)
    }
    fn look(&mut self, input: &Input, dt: f32) {
        self.yaw += input.axis(ArrowRight, ArrowLeft) * dt * 1.8;
        self.pitch += input.axis(ArrowUp, ArrowDown) * dt * 1.2;
        let c = &input.controls;
        if c.held(Button::Left) || c.held(Button::Right) {
            self.yaw += c.motion.x * 0.0045;
            self.pitch -= c.motion.y * 0.0045;
        }
        self.pitch = self.pitch.clamp(-1.5, 1.5);
    }
    fn fly(&mut self, input: &Input, dt: f32) {
        let c = &input.controls;
        if c.wheel.y != 0. {
            self.speed = (self.speed * 1.25f32.powf(c.wheel.y.signum())).clamp(1., 120.);
        }
        let right = Quat::from_rotation_y(-self.yaw) * Vec3::X;
        let boost = if input.down(ShiftLeft) || input.down(ShiftRight) {
            4.
        } else {
            1.
        };
        // Level with the ground whatever the pitch; only Q and E climb.
        let step = forward(self.yaw, 0.) * input.axis(KeyW, KeyS)
            + right * input.axis(KeyD, KeyA)
            + Vec3::Y * input.axis(KeyE, KeyQ);
        self.eye += step.normalize_or_zero() * self.speed * boost * dt;
    }
    fn walk(&mut self, input: &Input, dt: f32, feet: &mut f32, fall: &mut f32) {
        let turn = Quat::from_rotation_y(-self.yaw);
        let speed = if input.down(ShiftLeft) || input.down(ShiftRight) {
            6.
        } else {
            2.8
        };
        let step = turn * if input.scripted && self.straight_walk { Vec3::NEG_Z } else {
            vec3(input.axis(KeyD, KeyA), 0., input.axis(KeyS, KeyW))
        };
        let step = step.normalize_or_zero().xz() * speed * dt;
        let mut body = level::Body { feet: *feet, fall: *fall };
        let at = level::walk_on(self.stage.terrain(), &self.solids, self.eye.xz(), &mut body, step, dt, &mut self.yaw);
        *feet = body.feet;
        *fall = body.fall;
        let y = level::walking_eye(self.stage.terrain(), at, *feet, Some((self.eye,dt)));
        self.eye = vec3(at.x, y, at.y);
    }
    fn hud(&self, now: f32) -> Hud {
        let mode = match self.mode {
            Mode::Fly => "FLY",
            Mode::Walk { .. } => "WALK",
        };
        let cut = self
            .stage
            .cut()
            .map_or("no cut".to_owned(), |c| format!("cut at {c:.1} m"));
        let air = if self.stage.lit() {
            self.stage
                .lighting()
                .air_at(self.eye)
                .room
                .map(|r| format!("   air {r}"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let title = format!("{}   {mode}   {cut}{air}", self.name);
        let place = format!(
            "x {:.1}   y {:.1}   z {:.1}   speed {:.0} m/s",
            self.eye.x, self.eye.y, self.eye.z, self.speed
        );
        let notice = self
            .notice
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(text, _)| text.clone());
        Hud {
            title,
            place,
            notice,
            help: self.help,
        }
    }
}

struct Hud {
    title: String,
    place: String,
    notice: Option<String>,
    help: bool,
}

impl Hud {
    fn draw(&self, o: &mut Overlay) {
        let width = o
            .text_width(&world_viewer::font::BODY, &self.title)
            .max(330.)
            + 24.;
        o.rect(vec2(15., 15.), vec2(width, 62.), INK, 0.8);
        o.text(vec2(27., 39.), &self.title, LABEL);
        o.text(vec2(27., 63.), &self.place, TEXT);
        if let Some(text) = &self.notice {
            let w = o.text_width(&world_viewer::font::BODY, text) + 24.;
            o.rect(vec2(15., 85.), vec2(w, 34.), INK, 0.8);
            o.text(vec2(27., 107.), text, LABEL);
        }
        let lines: &[&str] = if self.help {
            &[
                "WASD  move        mouse drag or arrows  look",
                "Q / E  down / up (fly)     Shift  faster     wheel  fly speed",
                "F  walk at player height / fly again",
                "C  cut away everything above a height     [ ]  lower / raise the cut",
                "V  hide / show the ceilings     M  every model / normal distances",
                "L  the plan's lights / the flat working light     K  their shadows     T  lantern",
                "X  effects (all / flames / off)     R  reload     Home  start     H  hide help",
            ]
        } else {
            &["H  help"]
        };
        let height = o.layout().size.y;
        let top = height - 15. - 24. * lines.len() as f32 - 12.;
        let w = lines
            .iter()
            .map(|l| o.text_width(&world_viewer::font::BODY, l))
            .fold(0., f32::max)
            + 24.;
        o.rect(
            vec2(15., top),
            vec2(w, 24. * lines.len() as f32 + 12.),
            INK,
            0.8,
        );
        for (i, line) in lines.iter().enumerate() {
            o.text(vec2(27., top + 28. + 24. * i as f32), line, TEXT);
        }
    }
}

/// Where each placed model stands.
fn feet(models: &level::Models) -> Vec<Option<Vec3>> {
    models
        .placed
        .iter()
        .map(|p| Vec3::from(p.at.translation))
        .chain(models.plant_positions())
        .enumerate()
        .map(|(n,at)| (!models.has_draw_range(n)).then_some(at))
        .collect()
}

fn site_start(level: &Level, solids: &[Solid], name: &str) -> Result<(Vec3,f32,f32)> {
    let m = level.markers.iter().find(|m| m.kind.strip_prefix("site:")==Some(name))
        .with_context(||format!("No site named {name}"))?;
    let p = Vec3::from(m.position);
    let feet = level::floor_at(level.terrain.as_deref(),solids,p.xz(),p.y)
        .with_context(||format!("Site {name} has no walkable floor"))?;
    Ok((vec3(p.x,feet+EYE,p.z),-m.angle(),0.))
}

fn start(level: &Level, low: Vec3, high: Vec3) -> (Vec3, f32, f32) {
    match level::start(level) {
        Some((eye, yaw)) => (eye, yaw, 0.),
        None => overview(low, high),
    }
}

impl Demo for Viewer {
    const NAME: &'static str = "Gamewright  /  Level";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        Self::load_with_progress(r, q, &world_viewer::waiting::Progress::new())
    }
    fn load_with_progress(r: &mut Renderer, q: Quality, progress: &world_viewer::waiting::Progress) -> Result<Self> {
        let (path, view) = SOURCE.get().context("No level given")?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        progress.title(&format!("Opening {}", name.trim_end_matches(".plan")));
        let p = Some(progress);
        let place = level::read_with_progress(path, !view.no_cracks, p)?;
        if let Some(line) = gw_assets::blockout::tweak::summary(&place.tweaks) {
            eprintln!("{line}");
        }
        let ceilings = level::Ceilings::new(&place);
        let ceilings_marked = ceilings.marked;
        let level = place.level;
        let (low, high) = bounds(&level)?;
        let mut stage = LevelStage::new_with_progress(r, &level, q, p)?;
        stage.set_models_with_progress(r, &place.models, p)?;
        stage.set_lighting(&place.lighting);
        stage.set_placed_effects_with_progress(r, &place.effects, p);
        stage.set_effects(view.effects);
        stage.set_all_effects(view.all_models);
        stage.set_lit(view.lit);
        // As the game at Low: a zone's light leaves out what costs most.
        stage.land.lean_light = q == Quality::Low;
        stage.set_shadows(view.shadows);
        stage.set_lantern(view.lantern);
        stage.set_water_reflection(!view.no_water_reflection);
        stage.set_parallax(!view.no_parallax);
        stage.set_culling(!view.no_cull);
        stage.set_detail_levels(!view.full_detail);
        if view.no_model_shadows { stage.set_model_shadows(false); }
        stage.set_detail(view.detail.unwrap_or(1.));
        stage.land.plant_reach = view.cover.unwrap_or(1.);
        if let Some(pixels) = view.cull_pixels {
            stage.set_cull_pixels(pixels);
        }
        let models = feet(&place.models);
        stage.set_surfaces_with_progress(r, &place.surfaces, p);
        let solids = solids(&level);
        let (eye, yaw, pitch) = if let Some(name) = &view.walk_from {
            site_start(&level,&solids,name)?
        } else { view.at.unwrap_or_else(|| start(&level, low, high)) };
        let yaw = view.walk_yaw.unwrap_or(yaw);
        let name = path
            .file_name()
            .map_or("level".into(), |n| n.to_string_lossy().into_owned());
        let mut viewer = Self {
            sites: site_marks(&level),
            name,
            stage,
            solids,
            eye,
            yaw,
            pitch,
            speed: ((high - low).xz().max_element() / 8.).clamp(4., 30.),
            mode: Mode::Fly,
            straight_walk: view.walk_yaw.is_some(),
            notice: None,
            help: true,
            home: (eye, yaw, pitch),
            ceilings,
            no_ceilings: view.no_ceilings && ceilings_marked,
            models,
            all_models: view.all_models,
            lantern: view.lantern,
        };
        if viewer.no_ceilings {
            viewer.show_ceilings(r)?;
        }
        if view.walk {
            viewer.toggle_walk(0.);
            if view.walk_yaw.is_some() && matches!(viewer.mode,Mode::Fly) {
                bail!("--walk-yaw needs a walkable start");
            }
        }
        if view.cut.is_some() {
            viewer.stage.set_cut(r, view.cut);
        }
        Ok(viewer)
    }
    fn background_frame(&self, input: &Input) -> bool {
        let c = &input.controls;
        c.pressed_key(KeyR) || c.pressed_key(KeyV) || c.pressed_key(KeyC)
            || (self.stage.cut().is_some() && (c.pressed_key(BracketLeft) || c.pressed_key(BracketRight)))
    }
    fn prewarm(&mut self, r: &mut Renderer) -> Result<()> {
        self.show_models(r);
        let sight = Sight { eye: self.eye, forward: self.forward() };
        self.stage.draw(r, None, sight, 0., |_| {});
        Ok(())
    }
    fn trace_detail(&self) -> serde_json::Value {
        let stats = self.stage.cull_stats();
        let models = self.stage.model_stats();
        let (terrain, pyramid) = self.stage.land.terrain_submission();
        let effects = match self.stage.effects() {
            level::Effects::All => "all",
            level::Effects::Lights => "lights",
            level::Effects::Off => "off",
        };
        let foot_mm = match self.mode {
            Mode::Walk { feet, .. } => Some(self.stage.terrain()
                .and_then(|t| t.ground.standing_cell(self.eye.x,self.eye.z).map(|i| t.ground.height_mm[i]))
                .unwrap_or_else(|| (feet*1000.).round() as i32)),
            Mode::Fly => None,
        };
        serde_json::json!({"eye_y_m": self.eye.y, "foot_mm": foot_mm,
            "eye": self.eye.to_array(), "yaw": self.yaw, "pitch": self.pitch,
            "walking": matches!(self.mode, Mode::Walk { .. }), "cut": self.stage.cut(),
            "ceilings_hidden": self.no_ceilings, "all_models": self.all_models,
            "lit": self.stage.lit(), "lights_shaded": self.stage.lights_shaded().0,
            "shadows": self.stage.shadows(), "lantern": self.stage.lantern(),
            "effects": effects, "parallax": self.stage.parallax_active(),
            "detail": self.stage.land.detail,
            "plant_reach": self.stage.land.plant_reach,
            "terrain_triangles_before_occlusion": terrain,
            "depth_pyramid": pyramid,
            "models_drawn": self.stage.models_in_range(self.eye),
            "streaming_ms": self.stage.streaming_ms(),
            "creatures_posed": models.creatures_posed,
            "creatures_by_version": models.creatures_by_version,
            "models_stand_in": models.models_stand_in,
            "models_small_culled": models.models_small_culled,
            "models_sent": models.models_sent,
            "model_draws": models.model_draws,
            "models_walled": models.models_walled,
            "programs_pending": self.stage.land.programs_pending(),
            "draws_shadow_depth_colour": models.sent.map(|[draws, _]| draws),
            "triangles_shadow_depth_colour": models.sent.map(|[_, triangles]| triangles),
            "cells": stats.cells, "cells_drawn": stats.cells_drawn,
            "cells_hidden": stats.cells_hidden, "level_triangles_drawn": stats.level_triangles_drawn,
            "models_hidden": stats.models_hidden})
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let now = input.time;
        let dt = if self.straight_walk && input.scripted { input.dt } else { input.dt.min(0.1) };
        let c = &input.controls;
        if c.pressed_key(KeyH) {
            self.help = !self.help;
        }
        if c.pressed_key(Home) {
            if matches!(self.mode, Mode::Walk { .. }) {
                self.lantern = false;
                self.stage.set_lantern(false);
            }
            self.mode = Mode::Fly;
            (self.eye, self.yaw, self.pitch) = self.home;
        }
        if c.pressed_key(KeyF) {
            self.toggle_walk(now);
        }
        if c.pressed_key(KeyR) {
            self.reload(r, now);
        }
        if c.pressed_key(KeyV) {
            self.toggle_ceilings(r, now);
        }
        if c.pressed_key(KeyL) {
            let lit = !self.stage.lit();
            self.stage.set_lit(lit);
            let (shaded, all) = self.stage.lights_shaded();
            self.say(
                match (lit, all) {
                    (false, _) => "Flat working light".to_owned(),
                    (true, 0) => "Lit: the plan has no lights, only its ambient".to_owned(),
                    (true, n) if shaded < n => {
                        format!("Lit by the plan's lights: the {shaded} nearest of {n}")
                    }
                    (true, n) => format!("Lit by the plan's {n} lights"),
                },
                now,
            );
        }
        if c.pressed_key(KeyK) {
            let on = !self.stage.shadows();
            self.stage.set_shadows(on);
            self.say(
                match (on, self.stage.lit()) {
                    (true, true) => "Shadows from the two nearest lights",
                    (true, false) => "Shadows from the two nearest lights, once lit (L)",
                    (false, _) => "No light shadows",
                },
                now,
            );
        }
        if c.pressed_key(KeyT) {
            self.lantern = !self.lantern;
            self.stage.set_lantern(self.lantern);
            self.say(
                match (self.lantern, self.stage.lit()) {
                    (true, true) => "Lantern on",
                    (true, false) => "Lantern on, once lit (L)",
                    (false, _) => "Lantern off",
                },
                now,
            );
        }
        if c.pressed_key(KeyM) {
            self.all_models = !self.all_models;
            self.stage.set_all_effects(self.all_models);
            self.say(
                if self.all_models {
                    "Every model and effect drawn"
                } else {
                    "Normal model and effect distances"
                },
                now,
            );
        }
        if c.pressed_key(KeyX) {
            let next = match self.stage.effects() {
                level::Effects::All => level::Effects::Lights,
                level::Effects::Lights => level::Effects::Off,
                level::Effects::Off => level::Effects::All,
            };
            self.stage.set_effects(next);
            self.say(
                match next {
                    level::Effects::All => "Effects: all",
                    level::Effects::Lights => "Effects: flames and fall sheets",
                    level::Effects::Off => "Effects: off",
                },
                now,
            );
        }
        let (low, high) = (self.stage.low.y, self.stage.high.y);
        let mut cut = self.stage.cut();
        if c.pressed_key(KeyC) {
            cut = match cut {
                Some(_) => None,
                None => Some((self.eye.y - 0.2).clamp(low, high).floor()),
            };
        }
        if let Some(h) = cut {
            let step = c.pressed_key(BracketRight) as i32 - c.pressed_key(BracketLeft) as i32;
            cut = Some((h + step as f32).clamp(low.floor(), high.ceil()));
        }
        self.stage.set_cut(r, cut);
        self.look(input, dt);
        match &mut self.mode {
            Mode::Fly => self.fly(input, dt),
            Mode::Walk { feet, fall } => {
                let (mut f, mut v) = (*feet, *fall);
                self.walk(input, dt, &mut f, &mut v);
                self.mode = Mode::Walk { feet: f, fall: v };
            }
        }
        self.show_models(r);
        let sight = Sight {
            eye: self.eye,
            forward: self.forward(),
        };
        let hud =
            (!input.scripted || std::env::var_os("GW_LEVEL_HUD").is_some()).then(|| self.hud(now));
        let cut = self.stage.cut();
        let inside = self.stage.terrain().is_some_and(|t|level::inside_terrain(t,sight.eye));
        if let Some(hour) = SOURCE.get().and_then(|(_, view)| view.hour) {
            let (dark, evening) = hour_light(hour);
            self.stage.land.set_hour(dark, evening);
        }
        self.stage.draw(r, target, sight, dt, |o| {
            if let Some(hud) = hud {
                if matches!(self.mode,Mode::Fly) { draw_sites(o,&self.sites,sight.eye,cut,inside); }
                hud.draw(o)
            }
        });
        Ok(())
    }
}

/// Options of the window itself that take a value, so their value is not
/// mistaken for the level's path.
const VALUED: [&str; 8] = [
    "--quality",
    "--target-fps",
    "--record",
    "--trace",
    "--save-input",
    "--frames",
    "--fps",
    "--start",
];

const USAGE: &str =
    "Usage: level PLAN.json|LEVEL.glb [--at X,Y,Z[,YAW,PITCH]] [--walk] [--reach] [--quality low|high]

Opens a block-out level (a plan for `gw level`, or the GLB it wrote) to fly
through and walk. A plan is compiled each time it opens.

  --at X,Y,Z[,YAW,PITCH]  start with the eye here, in metres. YAW in degrees:
                          0 looks toward -Z, 90 toward +X. PITCH: up is positive.
  --travel REF=STEP_MM,WADE_MM,WADE_PERMILLE  supply zone travel (or GW_TRAVEL).
  --walk                  start walking, on the floor under the start.
  --walk-yaw DEG          walk forward at 2.8 m/s for --record or --trace.
  --walk-from NAME        walk from a site mark, giving the name after site:.
                          GW_LEVEL_SITES=1 adds site labels to tour images.
  --cut HEIGHT            start with the level cut at this height, in metres.
  --no-ceilings           start with the ceilings hidden: faces of palette
                          entries whose name starts with \"ceiling\".
  --all-models            draw every model. M switches.
  --hour H                show the zone's light at H o'clock, sunrise at 6 and
                          sunset at 18; a zone without hours stays as it is.
  --lit                   light the level by the plan's lights, ambient and
                          fog, with no sky or sun; L switches.
  --shadows               let the two nearest lights cast shadows when lit,
                          which costs; K switches.
  --lantern               carry the player's lantern in lit views, --record and
                          --tour (on by default when walking; T switches). Uses
                          the plan's optional top-level \"lantern\" key (defaults:
                          colour [1.0, 0.72, 0.42], strength 10, reach 8 m,
                          height 1.4 m, flicker 0.05, shadow true) — tune it to
                          light a dark place rather than raising the rooms' air.
  --effects MODE          which placed effects play: all (default), lights
                          (flames and fall sheets), or off; X switches.
  --no-cracks             hide cracks and their plants.
  --no-model-shadows      placed models cast no sun shadow, for comparisons.
  --keep-versions DIR     keep the coarser versions of models in DIR for the next start.
  --no-parallax           turn off parallax occlusion mapping for comparison.
  --no-cull               turn off level cell and model occlusion culling.
  --detail N              scale detail distances by 0.5 to 2 (default 1).
  --cover STEP            draw the ground's plants as far as the game's setting
                          Ground Cover does: far (default), medium, low or off.
  --full-detail           draw original model meshes.
  --cull-pixels N         skip models under N pixels across (1.5 on terrain, 4 indoors, 0 off).
  --reach                 print which markers can be reached on foot from the
                          spawn, by the same walking rules, and open no window.
  --tour DIR              walk every reached room from the start with no window,
                          writing PNG views, tour.json and tour.md into DIR
                          (which must not exist or be empty).
  --views N               views per room for --tour, 1 to 12 (default 3).
  --doors                 also frame each doorway between parts during --tour.
  --rooms ID[,ID...]      tour only the named rooms (and doors touching them).
  --eyes FILE             take pictures from eyes in a prior tour.json or JSON
                          array of {file, at} instead of choosing new spots.
  --size WxH              picture size in pixels for --tour (default 1280x800).
  --column X,Z            print the boxes over a point, lowest first, with the
                          part that placed each and the room between them.

Without --at the start is the marker of kind \"spawn\" (facing its turn and yaw),
else the first \"entry:\" marker, else a view from above.";

fn main() -> Result<()> {
    let mut rest = vec![];
    let mut path = None;
    let mut view = View::default();
    let mut reach_only = false;
    let mut tour_dir: Option<PathBuf> = None;
    let mut tour_views: usize = 3;
    let mut tour_doors = false;
    let mut tour_rooms: Option<Vec<String>> = None;
    let mut tour_eyes: Option<PathBuf> = None;
    let mut tour_size: [u32; 2] = [1280, 800];
    let mut column = None;
    let mut argv: Vec<_> = std::env::args().collect();
    level::travel_args(&mut argv)?;
    let mut args = argv.into_iter();
    rest.extend(args.next());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--walk" => view.walk = true,
            "--walk-yaw" => {
                let degrees = args.next().and_then(|s| s.parse::<f32>().ok())
                    .filter(|v| v.is_finite()).context("--walk-yaw needs a finite angle in degrees")?;
                view.walk_yaw = Some(degrees.to_radians());
                view.walk = true;
            }
            "--walk-from" => {
                view.walk_from = Some(args.next().context("--walk-from needs a site name")?);
                view.walk = true;
            }
            "--no-ceilings" => view.no_ceilings = true,
            "--all-models" => view.all_models = true,
            "--lit" => view.lit = true,
            "--hour" => {
                view.hour = Some(args.next().and_then(|s| s.parse::<f32>().ok())
                    .filter(|h| (0.0..=24.).contains(h))
                    .context("--hour needs an hour from 0 to 24")?);
            }
            "--shadows" => view.shadows = true,
            "--lantern" => view.lantern = true,
            "--no-water-reflection" => view.no_water_reflection = true,
            "--no-cracks" => view.no_cracks = true,
            "--no-model-shadows" => view.no_model_shadows = true,
            "--keep-versions" => {
                let value = args.next().context("--keep-versions needs a directory")?;
                world_viewer::landscape::keep_versions(Some(PathBuf::from(value)));
            }
            "--no-parallax" => view.no_parallax = true,
            "--no-cull" => view.no_cull = true,
            "--full-detail" => view.full_detail = true,
            "--detail" => {
                view.detail = Some(args.next().and_then(|arg| arg.parse::<f32>().ok())
                    .filter(|d| (0.5..=2.).contains(d))
                    .context("--detail needs a number from 0.5 to 2")?);
            }
            "--cover" => {
                let value = args.next().context("--cover needs far, medium, low or off")?;
                view.cover = Some(cover_share(&value)?);
            }
            "--cull-pixels" => {
                let value = args.next().context("--cull-pixels needs a diameter")?;
                view.cull_pixels = Some(value.parse::<f32>().ok()
                    .filter(|n| (0.0..=64.).contains(n))
                    .with_context(|| format!("--cull-pixels {value}: give 0 to 64 pixels"))?);
            }
            "--effects" => {
                let value = args.next().context("--effects needs all, lights or off")?;
                view.effects = match value.trim().to_ascii_lowercase().as_str() {
                    "all" => level::Effects::All,
                    "lights" => level::Effects::Lights,
                    "off" => level::Effects::Off,
                    _ => bail!("--effects {value}: expected all, lights or off"),
                };
            }
            "--reach" => reach_only = true,
            "--doors" => tour_doors = true,
            "--rooms" => {
                let value = args.next().context("--rooms needs comma-separated room ids")?;
                let list: Vec<String> = value
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                if list.is_empty() {
                    bail!("--rooms: give one or more comma-separated room ids");
                }
                tour_rooms.get_or_insert_with(Vec::new).extend(list);
            }
            "--eyes" => {
                let value = args.next().context("--eyes needs a JSON file path")?;
                tour_eyes = Some(PathBuf::from(value));
            }
            "--tour" => {
                let value = args.next().context("--tour needs a directory")?;
                tour_dir = Some(PathBuf::from(value));
            }
            "--views" => {
                let value = args.next().context("--views needs a number (1 to 12)")?;
                let n: usize = value
                    .trim()
                    .parse()
                    .ok()
                    .filter(|n| (1..=12).contains(n))
                    .with_context(|| format!("--views {value}: give an integer from 1 to 12"))?;
                tour_views = n;
            }
            "--size" => {
                let value = args.next().context("--size needs WIDTHxHEIGHT")?;
                let parse = |s: &str| {
                    s.trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (64..=8192).contains(n))
                };
                let Some((w, h)) = value
                    .split_once(['x', 'X'])
                    .and_then(|(w, h)| Some((parse(w)?, parse(h)?)))
                else {
                    bail!("--size {value}: give WIDTHxHEIGHT in pixels, as 1280x800");
                };
                tour_size = [w, h];
            }
            "--column" => {
                let value = args.next().context("--column needs X,Z")?;
                let n: Vec<f32> = value
                    .split(',')
                    .map(|v| v.trim().parse::<f32>())
                    .collect::<Result<_, _>>()
                    .ok()
                    .filter(|n: &Vec<f32>| n.len() == 2 && n.iter().all(|v| v.is_finite()))
                    .with_context(|| format!("--column {value}: give X,Z in metres"))?;
                column = Some(vec2(n[0], n[1]));
            }
            "--cut" => {
                let value = args.next().context("--cut needs a height")?;
                let h: f32 = value
                    .trim()
                    .parse()
                    .ok()
                    .filter(|h: &f32| h.is_finite())
                    .with_context(|| format!("--cut {value}: give a height in metres"))?;
                view.cut = Some(h);
            }
            "--at" => {
                let value = args.next().context("--at needs X,Y,Z")?;
                let n: Vec<f32> = value
                    .split(',')
                    .map(|v| v.trim().parse::<f32>())
                    .collect::<Result<_, _>>()
                    .with_context(|| format!("--at {value}: give numbers, as 2,1.7,-4"))?;
                if !matches!(n.len(), 3 | 5) || n.iter().any(|v| !v.is_finite()) {
                    bail!("--at {value}: give X,Y,Z or X,Y,Z,YAW,PITCH");
                }
                let turn = |i: usize| n.get(i).copied().unwrap_or(0.).to_radians();
                view.at = Some((vec3(n[0], n[1], n[2]), turn(3), turn(4)));
            }
            flag if VALUED.contains(&flag) => {
                rest.push(arg);
                rest.extend(args.next());
            }
            flag if flag.starts_with('-') => rest.push(arg),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => bail!("Give one level. {USAGE}"),
        }
    }
    let Some(path) = path else { bail!("{USAGE}") };
    if let Some(at) = column {
        return reach::column(&path, at);
    }
    if let Some(dir) = tour_dir {
        return tour::run(
            &path,
            &tour::TourOptions {
                dir,
                views: tour_views,
                doors: tour_doors,
                rooms: tour_rooms,
                eyes: tour_eyes,
                lit: view.lit,
                lantern: view.lantern,
                size: tour_size,
                all_models: view.all_models,
                no_parallax: view.no_parallax,
                no_cull: view.no_cull,
                full_detail: view.full_detail,
                detail: view.detail.unwrap_or(1.),
                cover: view.cover.unwrap_or(1.),
                cull_pixels: view.cull_pixels,
                no_cracks: view.no_cracks,
                hour: view.hour,
            },
        );
    }
    if reach_only {
        return reach::run(&path);
    }
    SOURCE.set((path.canonicalize()?, view)).ok();
    desktop::run_args::<Viewer>(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chamber_start_uses_standing_floor_and_site_facing() -> Result<()> {
        let Some(path) = std::env::var_os("GW_TERRAIN_PLAN") else { return Ok(()); };
        let level = level::read(Path::new(&path))?.level;
        assert!(site_start(&level,&[],"absent").is_err());
        let (eye,yaw,pitch) = site_start(&level,&[],"Barrow chamber")?;
        assert_eq!(eye,vec3(-310.,2.5+EYE,350.));
        assert_eq!((yaw,pitch),(0.,0.));
        let marks = site_marks(&level);
        assert_eq!(marks.len(),2);
        assert!(marks.iter().any(|(_,name,inside)|name=="Barrow chamber" && *inside));
        Ok(())
    }

    fn hall() -> Vec<Solid> {
        let plan: Plan = serde_json::from_str(include_str!("two-storey.json")).unwrap();
        solids(&plan.build().unwrap())
    }

    /// Walk at 2.8 m/s for `seconds` along `direction` at 60 frames a second.
    fn walk(solids: &[Solid], from: Vec2, feet: f32, direction: Vec2, seconds: f32) -> (Vec2, f32) {
        let (mut at, mut feet, mut fall) = (from, feet, 0.);
        let dt = 1. / 60.;
        for _ in 0..(seconds / dt) as u32 {
            at = level::step_body(
                solids,
                at,
                &mut feet,
                &mut fall,
                direction.normalize_or_zero() * 2.8 * dt,
                dt,
            );
        }
        (at, feet)
    }

    #[test]
    fn climbs_the_stair_to_the_gallery() {
        let s = hall();
        // The top step spans x 6 to 7 m at 2.5 m, the gallery's height.
        let (at, feet) = walk(&s, vec2(1., 5.), 0., Vec2::X, 1.95);
        assert!(
            (feet - 2.5).abs() < 1e-4 && at.x > 6.3,
            "feet {feet} at {at}"
        );
        // Then onto the gallery, which is level with the top step.
        let (at, feet) = walk(&s, at, feet, Vec2::Y, 2.);
        assert!(at.y > 6.5 && (feet - 2.5).abs() < 1e-4, "{at} {feet}");
    }

    #[test]
    fn stays_on_the_lower_floor_under_the_gallery() {
        let s = hall();
        let (at, feet) = walk(&s, vec2(2., 9.), 0., Vec2::X, 3.);
        assert_eq!(feet, 0.);
        assert!(at.x > 8., "walked under the gallery: {at}");
    }

    #[test]
    fn walls_stop_and_a_doorway_lets_through() {
        let s = hall();
        let (at, _) = walk(&s, vec2(2., 3.), 0., Vec2::NEG_X, 2.);
        assert!(
            (at.x - (0.5 + RADIUS)).abs() < 0.11,
            "stopped by the west wall at {at}"
        );
        let (at, feet) = walk(&s, vec2(6., 3.), 0., Vec2::NEG_Y, 3.);
        // The plan has no floor outside, so the body stops at its edge.
        assert!(at.y < 0. && feet == 0., "left by the door: {at}");
    }

    #[test]
    fn falls_into_the_pit_and_cannot_climb_out() {
        let s = hall();
        let (at, feet) = walk(&s, vec2(7., 2.), 0., Vec2::X, 0.6);
        let (at, feet) = walk(&s, at, feet, Vec2::ZERO, 1.);
        assert!(
            at.x > 8.3 && feet == -2.,
            "fell to the pit floor: {at} {feet}"
        );
        let (back, _) = walk(&s, at, feet, Vec2::NEG_X, 1.);
        assert!(back.x > 8.2, "the pit's edge holds: {back}");
    }

    #[test]
    fn a_fast_frame_does_not_pass_a_wall() {
        let s = hall();
        let (mut feet, mut fall) = (0., 0.);
        let at = level::step_body(&s, vec2(1., 3.), &mut feet, &mut fall, vec2(-1.5, 0.), 0.1);
        assert!(at.x >= 0.5 + RADIUS - 0.11, "{at}");
    }

    #[test]
    fn edge_of_the_level_holds() {
        let s = hall();
        let (at, feet) = walk(&s, vec2(6., -0.2), 0., Vec2::NEG_Y, 3.);
        assert!(at.y > -0.5 - 0.11 && feet == 0., "{at}");
    }
}
