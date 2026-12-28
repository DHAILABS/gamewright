//! Shared desktop and editor loading screen. Reporting never waits for a frame.
use crate::{landscape::Canvas, renderer::{Display, Renderer}};
use anyhow::Result;

mod illustration;
pub use illustration::Illustration;
use std::{
    sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering::Relaxed}},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Progress(Arc<State>);

struct State {
    start: Instant,
    illustration: std::sync::OnceLock<Illustration>,
    last: Mutex<Option<Instant>>,
    text: Mutex<(String, String)>,
    note: Mutex<String>,
    instead: Mutex<String>,
    buttons: Mutex<(Vec<String>, String)>,
    done: AtomicUsize,
    total: AtomicUsize,
    #[cfg(feature = "drive")]
    manual: bool,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub title: String,
    pub step: String,
    pub done: usize,
    /// Zero means the length of this step is unknown.
    pub total: usize,
    pub elapsed: Duration,
    pub illustration: Option<Illustration>,
    /// What this wait is for, in the place of the usual hint. Shown from the start.
    pub note: String,
    /// What the player can choose here, left to right. The caller finds a click with `button_at`.
    pub buttons: Vec<String>,
    /// The line under the buttons: which key does the same.
    pub hint: String,
}

impl Default for Progress {
    fn default() -> Self {
        Self(Arc::new(State {
            start: Instant::now(),
            illustration: Default::default(),
            last: Mutex::default(),
            text: Mutex::default(),
            note: Mutex::default(),
            instead: Mutex::default(),
            buttons: Mutex::default(),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            #[cfg(feature = "drive")]
            manual: false,
        }))
    }
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }
    #[cfg(feature = "drive")]
    pub fn driven() -> Self {
        let mut progress = Self::new();
        Arc::get_mut(&mut progress.0).unwrap().manual = true;
        progress
    }

    /// Optional art supplied by a game. The worker and presenter never wait for it.
    pub fn illustrate(&self, art: Illustration) {
        let _ = self.0.illustration.set(art);
    }

    pub fn title(&self, title: &str) {
        title.clone_into(&mut self.0.text.lock().unwrap().0);
    }
    /// Say why this wait is long, or how long it will be. Empty brings the usual hint back.
    pub fn note(&self, note: &str) {
        note.clone_into(&mut self.0.note.lock().unwrap());
    }
    /// Say `words` in the place of the steps and the note, while a loader still names steps
    /// nobody waits for any more. Empty shows the steps again.
    pub fn instead(&self, words: &str) {
        words.clone_into(&mut self.0.instead.lock().unwrap());
    }
    /// The choices under the bar, with the hint under them. No labels take them away.
    pub fn buttons(&self, labels: &[&str], hint: &str) {
        *self.0.buttons.lock().unwrap() = (labels.iter().map(|l| (*l).to_owned()).collect(), hint.to_owned());
    }
    /// Begin a new step, clearing the previous step's counts.
    pub fn step(&self, step: &str) {
        let mut text = self.0.text.lock().unwrap();
        step.clone_into(&mut text.1);
        self.0.done.store(0, Relaxed);
        self.total(0);
    }
    pub fn total(&self, n: usize) {
        self.0.total.store(n, Relaxed);
    }
    pub fn advance(&self, k: usize) {
        self.0.done.fetch_add(k, Relaxed);
    }
    pub fn snapshot(&self) -> Snapshot {
        let text = self.0.text.lock().unwrap();
        let (buttons, hint) = self.0.buttons.lock().unwrap().clone();
        let instead = self.0.instead.lock().unwrap().clone();
        let steps = instead.is_empty();
        let count = |n: &AtomicUsize| if steps { n.load(Relaxed) } else { 0 };
        Snapshot {
            title: text.0.clone(),
            step: if steps { text.1.clone() } else { instead },
            done: count(&self.0.done),
            total: count(&self.0.total),
            elapsed: self.0.start.elapsed(),
            illustration: self.0.illustration.get().cloned(),
            note: if steps { self.0.note.lock().unwrap().clone() } else { String::new() },
            buttons,
            hint,
        }
    }
}

// The ink and the gold of the glass (glass.rs), on dark.
const BACKGROUND: u32 = 0x0b1216;
const TRACK: u32 = 0x1d2629;
const GOLD: u32 = 0xf8dd8c;
const LIGHT: u32 = 0xfff8e2;
const DIM: u32 = 0xd9d4c0;
const WIDTH: f32 = 420.;
const HEIGHT: f32 = 14.;
const HINT: &str = "Large places take up to a minute. Still working.";
pub const INTERVAL: Duration = Duration::from_millis(66);

impl Snapshot {
    // Text, centre relative to the track, size, sRGB.
    fn lines(&self) -> [(String, f32, f32, u32); 4] {
        let seconds = self.elapsed.as_secs();
        [
            (self.title.clone(), -92., 40., LIGHT),
            (self.step.clone(), -32., 23., LIGHT),
            (if seconds >= 3 { format!("{seconds} s") } else { String::new() }, 30., 21., DIM),
            (if !self.note.is_empty() { self.note.clone() } else if seconds >= 15 { HINT.into() } else { String::new() }, 58., 21., DIM),
        ]
    }

    // A moving highlight keeps even a slow counted step visibly alive.
    fn bars(&self) -> [(f32, f32, u32); 3] {
        // What a step counts can be done long before the step is, as when graphics programs are
        // made after the last terrain picture: a full bar would say that nothing is left.
        let counted = self.done < self.total;
        let fraction = if counted { self.done as f32 / self.total as f32 } else { 0. };
        let x = (1. - (self.elapsed.as_secs_f32() * 2.).cos()) * 0.4;
        [(0., 1., TRACK), (0., fraction, GOLD),
         if !counted { (x, 0.2, GOLD) }
         else if fraction == 0. { (x, 0.2, 0x6f6950) }
         else { (x * fraction, 0.2 * fraction, 0xfff3cc) }]
    }
}

const BUTTON: glam::Vec2 = glam::vec2(230., 42.);
const BUTTON_GAP: f32 = 16.;
/// The top of the buttons and the middle of their hint, below the bar.
const BUTTONS_AT: f32 = 92.;
const HINT_AT: f32 = BUTTONS_AT + BUTTON.y + 24.;

/// The lettering of the game that shows this page: its titles and what is read.
static LETTERS: std::sync::OnceLock<[&'static crate::font::Type; 2]> = std::sync::OnceLock::new();
pub fn write_in(titles: &'static crate::font::Type, words: &'static crate::font::Type) {
    let _ = LETTERS.set([titles, words]);
}
/// How large the page is drawn. A unit of the page is a pixel in a window 720 pixels high, and
/// grows half as fast as the window, as everything on the screen does.
fn grown(size: glam::Vec2) -> f32 {
    (0.5 + size.y / 1440.).max(0.75)
}
/// Where `n` buttons stand on a page of this size, in pixels.
fn buttons(size: glam::Vec2, n: usize) -> impl Iterator<Item = crate::widgets::Rect> {
    let k = grown(size);
    let width = n as f32 * (BUTTON.x + BUTTON_GAP) - BUTTON_GAP;
    let first = size * 0.5 + glam::vec2(-width * 0.5, BUTTONS_AT) * k;
    (0..n).map(move |i| crate::widgets::Rect {
        at: first + glam::vec2(i as f32 * (BUTTON.x + BUTTON_GAP) * k, 0.),
        size: BUTTON * k,
    })
}

/// Which of the page's `n` buttons lies under `pointer`, in pixels of a window of this size.
pub fn button_at(width: u32, height: u32, n: usize, pointer: glam::Vec2) -> Option<usize> {
    let layout = crate::widgets::Layout::new(width, height, 1080. / height.max(1) as f32);
    let at = layout.pixel(pointer);
    buttons(layout.size, n).position(|r| r.contains(at))
}

/// Paint the page in the engine's glass: the name of the place carved over a rule, the step, and
/// a gold band.
fn paint(r: &mut crate::overlay::Overlay, s: &Snapshot, picture: Option<&wgpu::Texture>) {
    use crate::{font::{BODY, Type}, glass::{Bar, Glass}, overlay::{Overlay, srgb}, widgets::Rect};
    use glam::{Vec2, vec2};
    let size = r.layout().size;
    let (mid, k) = (size * 0.5, grown(size));
    let width = (WIDTH * k).min(size.x * 0.85);
    let glass = Glass { weight: k * 2. / 3., ..Default::default() };
    let [titles, words] = LETTERS.get().copied().unwrap_or([&*BODY, &*BODY]);
    // One line round `at`, `height` high, made smaller where the page has no room for it.
    let line = |r: &mut Overlay, at: Vec2, text: &str, font: &'static Type, height: f32, colour: u32, gap: f32, room: f32| {
        let wide = font.width(text) + gap * font.height() * text.chars().count().saturating_sub(1) as f32;
        let scale = (height * k / font.height()).min(room / wide.max(1.));
        let p = at + vec2(-wide * scale * 0.5, (font.ascent() - font.descent()) * scale * 0.5);
        r.label_haloed(p, text, font, srgb(colour), glass.dark, scale, gap * font.height() * scale);
    };
    r.rect(Vec2::ZERO, size, srgb(BACKGROUND), 1.);
    if let Some(art) = &s.illustration {
        if let Some(texture) = picture { Illustration::cover(r, texture); }
        r.rect(Vec2::ZERO, size, srgb(BACKGROUND), 0.52);
        art.caption(r, 0., size.x, words);
    }
    let [(title, title_at, title_high, title_ink), rest @ ..] = s.lines();
    if !title.is_empty() {
        line(r, mid + vec2(0., title_at * k), &title.to_uppercase(), titles, title_high, title_ink, 0.052, size.x * 0.94);
        let y = mid.y - 60. * k;
        glass.rule(r, vec2(mid.x - width * 0.5, y), vec2(mid.x + width * 0.5, y));
        glass.diamond(r, vec2(mid.x, y), 5. * k);
    }
    let [_, (_, done, colour), (from, share, moving)] = s.bars();
    let track = Rect { at: mid - vec2(width, HEIGHT * k) * 0.5, size: vec2(width, HEIGHT * k) };
    glass.bar(r, track, &Bar { share: done, colour: srgb(colour), ..Default::default() });
    // The moving piece has the points of the bar it runs in.
    let inner = track.size.y * 0.5 - 2.5 * k;
    let (a, b) = (track.at.x + width * from + 3. * k, track.at.x + width * (from + share) - 3. * k);
    if b - a > 2. * inner {
        let p = [vec2(a, mid.y), vec2(a + inner, mid.y - inner), vec2(b - inner, mid.y - inner),
            vec2(b, mid.y), vec2(b - inner, mid.y + inner), vec2(a + inner, mid.y + inner)];
        r.smooth_fill(&p, srgb(moving), if done > 0. { 0.6 } else { 1. });
    }
    let hint = (s.hint.clone(), HINT_AT, 21., DIM);
    for (text, y, high, ink) in rest.into_iter().chain([hint]) {
        line(r, mid + vec2(0., y * k), &text, words, high, ink, 0., size.x * 0.94);
    }
    for (label, button) in s.buttons.iter().zip(buttons(size, s.buttons.len())) {
        let (a, b, cut) = (button.at, button.at + button.size, 5. * k);
        let edge = [vec2(a.x + cut, a.y), vec2(b.x - cut, a.y), vec2(b.x, a.y + cut), vec2(b.x, b.y - cut),
            vec2(b.x - cut, b.y), vec2(a.x + cut, b.y), vec2(a.x, b.y - cut), vec2(a.x, a.y + cut)];
        r.smooth_fill(&edge, glass.ink, 0.12);
        r.smooth_line(&edge, true, 1.4 * k, glass.ink, |_| 0.95);
        line(r, button.center(), label, words, 24., LIGHT, 0., button.size.x * 0.9);
    }
}

#[cfg(feature = "egui")]
pub fn egui(ui: &mut egui::Ui, s: &Snapshot) {
    use egui::{Align2, Color32, FontId, Rect, vec2};
    let color = |n: u32| Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8);
    let area = ui.available_rect_before_wrap();
    let p = ui.painter_at(area);
    let mid = area.center();
    let width = WIDTH.min(area.width() * 0.85);
    p.rect_filled(area, 0., color(BACKGROUND));
    for (x, w, c) in s.bars() {
        let start = mid + vec2((x - 0.5) * width, -HEIGHT / 2.);
        p.rect_filled(Rect::from_min_size(start, vec2(w * width, HEIGHT)), 0., color(c));
    }
    for (line, y, height, c) in s.lines() {
        let font = FontId::proportional(height);
        let pixels = p.layout_no_wrap(line.clone(), font, color(c)).size().x;
        let fit = (area.width() * 0.94 / pixels.max(1.)).min(1.);
        p.text(mid + vec2(0., y), Align2::CENTER_CENTER, line, FontId::proportional(height * fit), color(c));
    }
    ui.ctx().request_repaint_after(INTERVAL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_nobody_waits_for_is_not_named() {
        let p = Progress::new();
        p.step("Meshing zone ground");
        p.total(9);
        p.advance(4);
        p.note("First visit");
        p.instead("Going Back");
        p.step("Placing scenery");
        let shown = p.snapshot();
        assert_eq!((shown.step.as_str(), shown.note.as_str(), shown.total), ("Going Back", "", 0));
        p.instead("");
        let shown = p.snapshot();
        assert_eq!((shown.step.as_str(), shown.note.as_str()), ("Placing scenery", "First visit"));
    }
    #[test]
    fn workers_share_step_counts() {
        let p = Progress::new();
        p.title("Opening hall");
        p.step("Loading models");
        p.total(200);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let worker = p.clone();
                scope.spawn(move || for _ in 0..100 { worker.advance(1); });
            }
        });
        let first = p.snapshot();
        p.step("Placing effects");
        let next = p.snapshot();
        assert_eq!((first.done, first.total), (200, 200));
        assert_eq!(first.step, "Loading models");
        assert_eq!((next.done, next.total), (0, 0));
        assert_eq!(next.title, "Opening hall");
        assert!(next.elapsed >= first.elapsed);
    }

    #[test]
    fn a_click_finds_the_button_drawn_there() {
        for (width, height) in [(1920, 1080), (1104, 690), (2560, 1600)] {
            let layout = crate::widgets::Layout::new(width, height, 1080. / height as f32);
            for n in 1..=2 {
                for (i, r) in buttons(layout.size, n).enumerate() {
                    assert_eq!(button_at(width, height, n, layout.physical(r.center())), Some(i));
                }
            }
            assert_eq!(button_at(width, height, 2, layout.physical(layout.size * 0.5)), None);
            assert_eq!(button_at(width, height, 0, layout.physical(layout.size * 0.5)), None);
        }
    }

    #[test]
    fn the_bar_is_never_full_while_the_step_goes_on() {
        let p = Progress::new();
        p.step("Painting terrain");
        p.total(4);
        p.advance(3);
        assert_eq!(p.snapshot().bars()[1].1, 0.75);
        p.advance(1);
        let s = p.snapshot();
        assert_eq!((s.bars()[1].1, s.bars()[2].1), (0., 0.2), "the moving band of a step without a count");
    }

    #[test]
    fn timed_lines_and_moving_band() {
        let p = Progress::new();
        p.title("Opening hall");
        p.step("Building the level");
        let mut s = p.snapshot();
        s.elapsed = Duration::ZERO;
        assert_eq!(s.lines().map(|l| l.0), ["Opening hall", "Building the level", "", ""]);
        let start = s.bars();
        s.elapsed = Duration::from_secs(3);
        assert_ne!(s.bars(), start);
        assert_eq!(s.lines()[2].0, "3 s");
        assert_eq!(s.lines()[3].0, "");
        s.elapsed = Duration::from_secs(15);
        assert_eq!(s.lines()[3].0, HINT);
        p.note("The first visit takes about a minute.");
        assert_eq!(p.snapshot().lines()[3].0, "The first visit takes about a minute.");
    }
}

// Cache the HUD separately from the scene. A presenter may share the wgpu
// handles, never the renderer's mutable caches or offscreen frame.
#[derive(Clone)]
pub(crate) struct Hud {
    format: wgpu::TextureFormat,
    device: wgpu::Device,
    queue: wgpu::Queue,
    canvas: Arc<Mutex<(Canvas, Option<wgpu::Texture>)>>,
}

impl Hud {
    fn get(r: &Renderer, format: wgpu::TextureFormat) -> Result<Self> {
        let mut cached = r.waiting.borrow_mut();
        if let Some(hud) = &*cached && hud.format == format {
            return Ok(hud.clone());
        }
        let hud = Self {
            format,
            device: r.device().clone(),
            queue: r.queue().clone(),
            canvas: Arc::new(Mutex::new((Canvas::surface(r, format)?, None))),
        };
        *cached = Some(hud.clone());
        Ok(hud)
    }

    fn draw(&self, target: &wgpu::Texture, snapshot: &Snapshot) {
        let picture = snapshot.illustration.as_ref().and_then(Illustration::picture);
        let mut held = self.canvas.lock().unwrap();
        let (canvas, bound) = &mut *held;
        if let Some(texture) = picture && bound.as_ref() != Some(texture) {
            canvas.backdrop(&self.device, texture);
            *bound = Some(texture.clone());
        }
        // The last painting on this display can cover the first frame of another crossing.
        canvas.present(&self.device, &self.queue, target, |ui| paint(ui, snapshot, bound.as_ref()));
    }
}

/// Draw directly to an acquired surface texture. The caller presents it.
pub fn draw(r: &Renderer, target: &wgpu::Texture, snapshot: &Snapshot) -> Result<()> {
    Hud::get(r, target.format())?.draw(target, snapshot);
    Ok(())
}

const TICK: Duration = Duration::from_millis(100);

impl Progress {
    /// Present at most ten times per second. A Job also ticks automatically
    /// so a long decode or driver call doesn't stop the animation.
    pub fn tick(&self, display: &Display) -> Result<()> {
        #[cfg(feature = "drive")]
        if self.0.manual {
            return Ok(());
        }
        let hud = Hud::get(&display.renderer, display.config.format)?;
        self.present(&hud, &display.surface(), &display.window, &display.config)
    }

    fn present(&self, hud: &Hud, surface: &wgpu::Surface<'_>, window: &winit::window::Window,
        config: &wgpu::SurfaceConfiguration) -> Result<()> {
        // The automatic and explicit ticks share one presentation gate.
        let Ok(mut last) = self.0.last.try_lock() else { return Ok(()) };
        if last.is_some_and(|at| at.elapsed() < TICK) { return Ok(()); }
        *last = Some(Instant::now());
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 { return Ok(()); }
        match surface.get_current_texture() {
            Ok(frame) => {
                hud.draw(&frame.texture, &self.snapshot());
                window.pre_present_notify();
                frame.present();
            }
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                surface.configure(&hud.device, &wgpu::SurfaceConfiguration {
                    width: size.width, height: size.height, ..config.clone()
                });
            }
            Err(wgpu::SurfaceError::Timeout) => {}
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
}

mod job;
pub use job::Job;

#[cfg(feature = "drive")]
pub use driven::DrivenHud;
#[cfg(feature = "drive")]
mod driven;
