use super::{cast::Actors, game::*, pages::Pages};
use anyhow::{Error, Result};
use glam::{Vec3, vec2, vec3};
use serde::Deserialize;
use world_viewer::{
    atmosphere::{Climate, Sky},
    desktop::{Quality, architecture::stage},
    landscape::{Batch, Camera, Fog, Interior, Landscape, Sample, Sight},
    lights::Light,
    overlay::Overlay,
    renderer::Renderer,
    vfx::{Effect, Vfx},
};

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub light: f32,
    pub fog_distance: f32,
    pub wind: f32,
    pub camera: f32,
}
impl Style {
    pub fn validate(&self) -> Result<(), String> {
        if (0.2..=3.).contains(&self.light)
            && (22.0..=95.).contains(&self.fog_distance)
            && (0.0..=3.).contains(&self.wind)
            && (3.0..=7.).contains(&self.camera)
        {
            Ok(())
        } else {
            Err("expected light 0.2–3, fog_distance 22–95, wind 0–3 and camera 3–7".into())
        }
    }
}
pub struct View {
    pub s: Landscape,
    models: Vec<Batch>,
    pub pages: Pages,
    pub actors: Actors,
    pub stats: Sample,
    effects: [Effect; 8],
    low: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub notice: String,
    pub until: u64,
}
impl View {
    pub fn new(r: &mut Renderer, q: Quality) -> Result<Self> {
        let mut s = stage(r, q)?;
        let low = q == Quality::Low;
        s.draw_distance = 108.;
        s.cull_below_pixels = if low { 5. } else { 2. };
        s.shadow_reach = if low { 25. } else { 45. };
        s.terrain_shadows = !low;
        let mut models = vec![];
        let pages = Pages::build(r, &mut s, &mut models)?;
        let actors = Actors::build(r, &mut models)?;
        let effects = [
            Effect::eruption(),
            Effect::preset("shatter")?,
            Effect::preset("heal")?,
            Effect::preset("campfire")?,
            Effect::preset("gilt_seal")?,
            Effect::preset("splash")?,
            Effect::preset("discovery")?,
            Effect::preset("rime")?,
        ];
        for e in &effects {
            s.prepare_effect(r, e)
        }
        let mut out = Self {
            s,
            models,
            pages,
            actors,
            effects,
            low,
            yaw: 0.,
            pitch: 0.,
            notice: String::new(),
            until: 0,
            stats: Sample::default(),
        };
        out.reset();
        Ok(out)
    }
    pub fn reset(&mut self) {
        self.s.vfx = Vfx::default();
        if self.low {
            self.s.vfx.quality(world_viewer::vfx::score::Quality::Low)
        }
        self.yaw = 0.;
        self.pitch = 0.;
        self.until = 0;
        self.actors.reset();
    }
    pub fn flash(&mut self, j: &Journey, msg: String) {
        self.notice = msg;
        self.until = j.tick + 180
    }
    pub fn effects(&mut self, j: &Journey, event: Option<usize>, pickup: bool) -> Result<()> {
        let t = j.tick;
        let eye = point(j.m(), j.x());
        let near = if j.stage > 0 && j.since < 240 {
            STOPS.get(j.stage - 1)
        } else {
            j.next()
        };
        if let Some(stop) = near {
            let target = point(stop.0 as f32 + 1.8, 0.);
            let boxes = [-3.55, 3.55].map(|x| {
                (
                    target + vec3(x - 0.57, -0.6, -0.57),
                    target + vec3(x + 0.57, 4.8, 0.57),
                )
            });
            self.s.vfx.set_debris_boxes(&boxes).map_err(Error::msg)?;
        }
        let mut play = |i: usize, p: Vec3| {
            self.s.vfx.play(&self.effects[i], p, p, t as u32);
        };
        if let Some(i) = event {
            let stop = &STOPS[i];
            let p = point(stop.0 as f32 + 1.8, 0.);
            match stop.1 {
                Task::Frost => {
                    play(1, p);
                    play(7, p)
                }
                Task::Burn | Task::Open => play(0, p),
                Task::Final => {
                    play(0, p);
                    play(2, p);
                    play(4, p)
                }
                Task::Light => {
                    for x in [-2.35, 2.35] {
                        play(3, p + vec3(x, 2., 0.))
                    }
                    play(4, p)
                }
                _ => play(2, eye),
            }
        }
        if j.swimming() && t % 48 == 0 {
            play(5, eye)
        }
        if pickup {
            play(6, eye)
        }
        self.s.advance_over(1. / 60., Some(&|_, z| hill(-z)));
        Ok(())
    }
    pub fn draw(
        &mut self,
        r: &Renderer,
        target: Option<&wgpu::Texture>,
        run: &Run,
        speed: f32,
        style: Style,
        peers: &[(f32, f32)],
    ) -> Result<()> {
        let j = &run.j;
        let t = j.tick as f32 / 60.;
        let m = j.m();
        let i = district(m);
        let s = &mut self.s;
        self.pages.sync(r, s, &mut self.models, m, speed < 0.)?;
        let actor = self
            .actors
            .place(r, run, &mut self.models, speed.abs(), peers);
        let [water, ice] = j.ground[i];
        let climate = Climate {
            water,
            ice,
            flash: if i == 2 && (j.tick % 1407) < 11 {
                0.7
            } else {
                0.
            },
        };
        climate.apply(s);
        let (mut weather, _) = j.weather(i);
        weather.wind *= style.wind;
        s.atmosphere.set(weather).map_err(Error::msg)?;
        s.breeze.centre = point(m, j.x());
        s.breeze.radius = 1.3;
        s.breeze.push = 0.52;
        s.breeze.wind = weather.wind * 0.51;
        s.breeze.seconds = t;
        s.breeze.tint = Vec3::ONE.lerp(vec3(0.68, 0.86, 1.2), s.surface.snow);
        Sky::at(47., 62., 8.2 + t * 0.021, 14.).apply(s);
        s.palette.haze.near = style.fog_distance * 0.23;
        s.palette.haze.far = style.fog_distance;
        s.palette = s
            .palette
            .with_sun(vec3(1.57, 1.19, 0.76) * style.light)
            .with_fill(vec3(0.36, 0.495, 0.615), vec3(0.17, 0.126, 0.115));
        let under = ((m - 1508.) / 12.).clamp(0., 1.);
        s.interior = (under > 0.).then(|| Interior {
            background: vec3(0.013, 0.024, 0.064),
            ambient: vec3(0.25, 0.39, 0.62).lerp(vec3(0.078, 0.14, 0.225), under),
            sun: 1. - under,
            fog: Some(Fog::Between {
                color: vec3(0.026, 0.058, 0.115),
                start: 3.,
                end: 52.,
            }),
        });
        s.lights.clear();
        s.lights.push(Light::point(
            actor + vec3(0.6, 1.5, 0.),
            5.,
            vec3(2.66, 1.12, 0.27) * style.light,
        ));
        let first = (m as i32).div_euclid(10);
        for n in first - 1..=first + 5 {
            let d = n as f32 * 10. + 3.;
            if d < 165. || d > 1460. || n % 4 == 1 {
                for side in [-1., 1.] {
                    s.lights.push(Light::point(
                        point(d, side * 3.32) + Vec3::Y * 2.27,
                        6.1,
                        vec3(2.55, 0.95, 0.28) * (1. + 0.094 * (t * 7. + d).sin()),
                    ));
                }
            }
        }
        for (k, stop) in STOPS.iter().enumerate() {
            if (m - stop.0 as f32).abs() > 24. {
                continue;
            }
            let lit = k < j.stage;
            let color = if lit {
                vec3(4.4, 1.58, 0.31)
            } else {
                vec3(0.21, 2.68, 4.11)
            };
            s.lights.push(Light::point(
                point(stop.0 as f32, 0.) + Vec3::Y * 2.6,
                7.5,
                color,
            ));
        }
        let y = if j.swimming() { 1.15 } else { 1.36 };
        let focus = actor + Vec3::Y * y;
        let arm = style.camera;
        let bend = ((middle(m + 4.) - middle(m - 4.)) / 8.).atan();
        let angle = self.yaw + bend;
        let behind = vec3(-angle.sin(), 0., angle.cos());
        let eye = focus
            + behind * arm
            + Vec3::Y
                * (1.72 + self.pitch + hill(m - arm) - hill(m)
                    + if j.swimming() { 0.92 } else { 0. });
        let mut eye = eye;
        eye.y = eye.y.max(hill(-eye.z) + 0.55);
        let aim = focus - behind * 2.4 + Vec3::Y * (hill(m + 2.4) - hill(m) - self.pitch * 0.4);
        let camera = Camera::Walk {
            sight: Sight {
                eye,
                forward: (aim - eye).normalize(),
            },
            models: &self.models,
        };
        self.stats = Sample::default();
        let msg = (self.until > j.tick).then_some(self.notice.as_str());
        s.draw_sampled(r, target, actor, camera, &mut self.stats, |o| {
            hud(o, j, msg)
        });
        Ok(())
    }
}
fn hud(o: &mut Overlay, j: &Journey, msg: Option<&str>) {
    let size = o.layout().size;
    let font = &world_viewer::font::BODY;
    let h = o.text_height(font);
    let gold = [1., 0.765, 0.325];
    let white = [0.96, 0.965, 0.91];
    let bg = [0.014, 0.028, 0.049];
    let region = NAMES[district(j.m())];
    let name = format!("THE LONG ROAD    /    {region}");
    let line = if j.riding() {
        "Riding to Briar Wood".to_owned()
    } else if j.swimming() {
        "Swim across the flood".to_owned()
    } else if j.climbing() {
        "Climb the brass rungs".to_owned()
    } else if let Some(stop) = j.next() {
        if j.ready() {
            format!("{}    {}", stop.1.hint(), stop.2)
        } else {
            format!("{}    {} m", stop.2, (stop.0 - j.distance / 1000).max(0))
        }
    } else {
        format!(
            "Dawn restored    /    {} of 37 lights",
            j.flecks.count_ones()
        )
    };
    let w = o.text_width(font, &name).max(o.text_width(font, &line)) + 47.;
    o.rect(vec2(24., 24.), vec2(w, 2. * h + 37.), bg, 0.87);
    o.rect(vec2(24., 24.), vec2(4., 2. * h + 37.), gold, 1.);
    o.text(vec2(46., 38.), &name, gold);
    o.text(vec2(46., 46. + h), &line, white);
    let status = format!(
        "{} / 37   •   {} m",
        j.flecks.count_ones(),
        j.distance / 1000
    );
    let x = size.x - o.text_width(font, &status) - 58.;
    o.rect(
        vec2(x - 14., 24.),
        vec2(size.x - x - 10., h + 25.),
        bg,
        0.83,
    );
    o.text(vec2(x, 36.), &status, white);
    let msg = msg.unwrap_or_else(|| {
        if j.stage > 0 && (j.since < 253 || j.next().is_none()) {
            STOPS[j.stage - 1].3
        } else if j.ready() {
            "E   Interact        1   Ember        2   Frost"
        } else {
            "WASD   Move       Shift   Run       F5   Save       F9   Resume"
        }
    });
    let w = o.text_width(font, msg);
    let x = (size.x - w) * 0.5;
    o.rect(
        vec2(x - 22., size.y - h - 58.),
        vec2(w + 44., h + 24.),
        bg,
        0.84,
    );
    o.text(vec2(x, size.y - h - 47.), msg, white);
    let x = size.x * 0.23;
    let w = size.x - 2. * x;
    o.rect(vec2(x, size.y - 20.), vec2(w, 4.), bg, 0.91);
    o.rect(
        vec2(x, size.y - 20.),
        vec2(w * j.m() / END as f32, 4.),
        gold,
        1.,
    );
    for (i, k) in STOPS.iter().enumerate() {
        o.diamond(
            vec2(x + w * k.0 as f32 / END as f32, size.y - 18.),
            5.,
            if i < j.stage { gold } else { white },
        )
    }
}
