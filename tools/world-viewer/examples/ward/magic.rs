//! Use the same clock, release pose and target as the combat and audio tracks.
use super::{battle::*, pose::Pose};
use anyhow::Result;
use glam::{Vec3, vec3};
use world_viewer::vfx::{Anchor, Effect, Field, Handle, Layer, Recipe, Shape, Vfx};

fn core(shape: Shape, c: Vec3, life: f32, size: [f32; 3]) -> Layer {
    Layer {
        shape,
        life,
        size,
        color: [c.extend(1.), c.extend(0.89), c.extend(0.)],
        ..Default::default()
    }
}
fn sparks(c: Vec3, n: u32) -> Layer {
    Layer {
        burst: n,
        velocity: Vec3::Y * 1.8,
        gravity: -8.9,
        scatter: 4.25,
        bounce: Some(0.43),
        drag: 0.73,
        jitter: 0.45,
        stretch: 0.028,
        detail: true,
        ..core(Shape::Spark, c * 1.6, 1.14, [0.027, 0.019, 0.])
    }
}
fn fx(layers: Vec<Layer>) -> Result<Effect> {
    Effect::compile(Recipe {
        layers,
        fields: vec![],
        height: 0.,
        flight: 0.,
    })
}
struct Kit {
    wind: Effect,
    shot: Effect,
    ray: Effect,
    wall: Effect,
    hit: Effect,
    deflect: Effect,
    scar: Effect,
}
impl Kit {
    fn new(c: Vec3, ice: bool) -> Result<Self> {
        use Shape::*;
        let flight = AIR as f32 / HZ as f32;
        let duration = HOLD as f32 / HZ as f32;
        let wind = fx(vec![
            Layer {
                follow: true,
                light: 0.44,
                ..core(Star, c, 1.31, [0., 0.45, 0.76])
            },
            Layer {
                follow: true,
                spin: -1.75,
                ..core(Sigil, c * 0.68, 1.59, [0.05, 0.51, 0.75])
            },
            Layer {
                duration: 0.89,
                rate: 75.,
                spread: 0.64,
                ring: true,
                vortex: 4.,
                attraction: 12.,
                drag: 1.5,
                detail: true,
                ..core(Spark, c, 0.48, [0., 0.019, 0.])
            },
        ])?;
        let shot = Effect::compile(Recipe {
            flight,
            height: if ice { 0.61 } else { 1.23 },
            fields: vec![],
            layers: vec![
                Layer {
                    anchor: Anchor::Flight,
                    follow: true,
                    light: 1.6,
                    ..core(Glow, c * 1.32, flight, [0.35, 0.43, 0.31])
                },
                Layer {
                    anchor: Anchor::Flight,
                    follow: true,
                    ..core(Star, Vec3::ONE * 3.6, flight, [0.23, 0.32, 0.19])
                },
                Layer {
                    anchor: Anchor::Flight,
                    rate: 120.,
                    duration: flight,
                    detail: true,
                    scatter: 0.35,
                    gravity: 0.45,
                    ..core(
                        if ice { Glow } else { Plasma },
                        c * 0.64,
                        0.39,
                        [0.194, 0.081, 0.],
                    )
                },
                Layer {
                    anchor: Anchor::Flight,
                    rate: 116.,
                    duration: flight,
                    detail: true,
                    scatter: 1.75,
                    gravity: -1.,
                    ..core(Spark, c * 1.8, 0.59, [0.028, 0.016, 0.])
                },
            ],
        })?;
        let ray = fx(vec![
            Layer {
                follow: true,
                ..core(Beam, c * 0.95, duration, [0.07, 0.13, 0.065])
            },
            Layer {
                follow: true,
                detail: true,
                ..core(Bolt, c * 0.7, duration, [0.5, 0.72, 0.22])
            },
            Layer {
                follow: true,
                light: 1.,
                ..core(Star, c, duration, [0.3, 0.59, 0.38])
            },
            Layer {
                anchor: Anchor::Source,
                follow: true,
                ..core(Star, c, duration, [0.22, 0.57, 0.22])
            },
            Layer {
                rate: 68.,
                duration,
                burst: 5,
                ..sparks(c, 0)
            },
        ])?;
        let life = WALL as f32 / HZ as f32;
        let mut ring = core(Sigil, c * 0.92, life, [1.27, 1.32, 1.27]);
        ring.color[2] = c.extend(0.6);
        ring.spin = 0.51;
        let wall = fx(vec![
            ring,
            Layer {
                spin: -0.67,
                light: 0.45,
                ..core(Sigil, c, life, [0.51, 0.76, 0.72])
            },
            Layer {
                ..core(Wave, c, 0.56, [0.16, 1.27, 1.48])
            },
        ])?;
        let hit = fx(vec![
            Layer {
                light: 1.79,
                ..core(Star, c * 1.5, 0.48, [0.75, 0.97, 0.])
            },
            Layer {
                velocity: Vec3::Y * 0.8,
                detail: true,
                ..core(Plasma, c * 1.5, 0.58, [0.32, 0.47, 0.])
            },
            sparks(c, 132),
        ])?;
        let deflect = fx(vec![
            core(Wave, c, 0.48, [0.05, 0.7, 1.3]),
            core(Star, c, 0.24, [0.23, 0.48, 0.]),
            sparks(c, 84),
        ])?;
        let scar = Effect::preset(if ice { "frost" } else { "molten_cracks" })?.tuned(|_, a| {
            for d in &mut a.decals {
                d.radius = 1.18;
                d.depth = 0.19;
                d.life = 5.2;
                d.fade = 2.;
            }
        })?;
        Ok(Self {
            wind,
            shot,
            ray,
            wall,
            hit,
            deflect,
            scar,
        })
    }
}
pub struct Magic {
    kits: [Kit; 2],
    mend: Effect,
    heal: Effect,
    wave: Effect,
    pulse: Effect,
    smoke: Effect,
    ash: Effect,
    winds: [Option<Handle>; COUNT],
    links: Vec<(Order, Handle)>,
    pub peak: usize,
}
impl Magic {
    pub fn new() -> Result<Self> {
        let green = vec3(0.24, 4.6, 1.45);
        let mend = fx(vec![
            core(Shape::Beam, green, 0.72, [0.055, 0.138, 0.]),
            Layer {
                light: 0.77,
                ..core(Shape::Star, green, 0.94, [0.3, 0.69, 0.])
            },
        ])?;
        let heal = Effect::preset("heal")?.tuned(|r, _| {
            for l in &mut r.layers {
                if l.rate > 0. {
                    l.detail = true;
                }
            }
        })?;
        let c = tint(0);
        let wave = fx(vec![
            core(Shape::Beam, c, 0.42, [0.21, 0.11, 0.]),
            Layer {
                light: 4.,
                ..core(Shape::Star, c * 2., 0.84, [0.81, 2.9, 0.])
            },
            core(Shape::Wave, c * 2., 1.58, [0.05, 11.23, 22.46]),
            Layer {
                delay: 0.16,
                ..core(Shape::Wave, Vec3::ONE * 3., 1.61, [0.05, 11., 22.])
            },
            Layer {
                spin: 0.23,
                ..core(Shape::Sigil, c, 2.6, [0.1, 6., 8.])
            },
            Layer {
                radial: 10.9,
                scatter: 1.25,
                gravity: -3.,
                drag: 0.05,
                life: 1.93,
                ..sparks(c, 1300)
            },
        ])?;
        let pulse = fx(vec![
            Layer {
                light: 2.,
                ..core(Shape::Bolt, c, 0.54, [1.35, 0.9, 0.36])
            },
            core(Shape::Wave, c * 1.8, 0.76, [0.15, 1.6, 2.2]),
            Layer {
                light: 1.2,
                ..core(Shape::Plasma, c * 1.9, 1.2, [0.62, 1.39, 0.])
            },
            sparks(c, 191),
        ])?;
        let smoke = fx(vec![Layer {
            velocity: Vec3::Y * 0.18,
            gravity: -0.3,
            scatter: 0.57,
            burst: 6,
            jitter: 0.33,
            detail: true,
            ..core(Shape::Mist, vec3(0.22, 0.18, 0.12), 0.56, [0.11, 0.19, 0.])
        }])?;
        let ash = Effect::compile(Recipe {
            flight: 0.,
            height: 0.,
            layers: vec![],
            fields: vec![
                Field {
                    blocks: 18,
                    duration: 30.,
                    cycle: 6.,
                    spread: 13.,
                    drift: vec3(0.62, 0.46, 0.13),
                    curl: 0.47,
                    radius: 0.022,
                    color: vec3(3.1, 1.43, 0.42).extend(0.86),
                    offset: Vec3::ZERO,
                    delay: 0.,
                },
                Field {
                    blocks: 6,
                    duration: 30.,
                    cycle: 7.,
                    spread: 12.,
                    drift: vec3(-0.5, 0.9, 0.25),
                    curl: 0.17,
                    radius: 0.044,
                    color: c.extend(0.45),
                    offset: Vec3::ZERO,
                    delay: 0.,
                },
            ],
        })?;
        Ok(Self {
            kits: [Kit::new(tint(0), true)?, Kit::new(tint(16), false)?],
            mend,
            heal,
            wave,
            pulse,
            smoke,
            ash,
            winds: [None; COUNT],
            links: vec![],
            peak: 0,
        })
    }
    pub fn start(&mut self, v: &mut Vfx, low: bool, reduced: bool) {
        *v = Vfx::new(if low { 512 } else { 8192 });
        v.reserve_cues(64, 192);
        v.detail = !reduced;
        v.quality(if low {
            world_viewer::vfx::score::Quality::Low
        } else {
            world_viewer::vfx::score::Quality::High
        });
        self.links.clear();
        self.winds.fill(None);
        self.peak = 0;
        v.play(&self.ash, Vec3::ZERO, Vec3::ZERO, 421);
    }
    pub fn step(&mut self, v: &mut Vfx, b: &Battle) {
        self.peak = self.peak.max(v.stats().alive);
        for e in &b.events {
            let seed = b.tick * 41;
            match *e {
                Event::Wind(o) => {
                    let p = Pose::sample(b, o.who);
                    let x = p.source(o.spell);
                    self.winds[o.who] =
                        v.play_cue(&self.kits[o.who / 16].wind, x, x, seed + o.who as u32);
                }
                Event::Break(o) | Event::Release(o) => {
                    let i = o.who;
                    if let Some(h) = self.winds[i].take() {
                        v.stop(h, true);
                    }
                    if matches!(e, Event::Break(_)) {
                        continue;
                    }
                    let k = &self.kits[i / 16];
                    let from = Pose::sample(b, i).source(o.spell);
                    let to = if o.spell == Spell::Ward {
                        shield(i)
                    } else {
                        contact_point(b, o)
                    };
                    let play = |v: &mut Vfx, fx: &Effect| v.play_cue(fx, from, to, seed + i as u32);
                    match o.spell {
                        Spell::Shot | Spell::Beam => {
                            if let Some(h) = play(
                                v,
                                if o.spell == Spell::Shot {
                                    &k.shot
                                } else {
                                    &k.ray
                                },
                            ) {
                                self.links.push((o, h));
                            }
                        }
                        Spell::Ward => {
                            if let Some(h) = play(v, &k.wall) {
                                v.face(h, Vec3::Z);
                            }
                        }
                        Spell::Mend => {
                            play(v, &self.mend);
                            v.play_cue(&self.heal, from, home(o.to), seed);
                        }
                        Spell::Wave => {
                            v.play_cue(&self.wave, from, home(i) + Vec3::Y * 0.56, seed);
                        }
                    }
                }
                Event::Hit(o, blocked) => {
                    let k = &self.kits[o.who / 16];
                    let hit = contact_point(b, o);
                    if blocked {
                        if let Some(h) = v.play_cue(&k.deflect, hit, hit, seed) {
                            v.face(h, Vec3::Z);
                        }
                    } else {
                        v.play_cue(&k.hit, hit, hit, seed);
                        let p = home(o.to);
                        let frame = gw_scene::stance::contact(p, Vec3::Z, 0.2, floor).unwrap();
                        if let Some(h) = v.play(&k.scar, p, p, seed) {
                            v.orient(h, frame.transform_vector3(Vec3::Y));
                        }
                    }
                }
                Event::Pulse(i) => {
                    let p = home(i) + Vec3::Y * 0.36;
                    v.play_cue(&self.pulse, p + Vec3::Y * 11., p, seed + i as u32);
                }
                Event::Step(i) => {
                    let j = ((b.tick - (i * 7 % 28) as u32) / 52 - 1) as usize % 2;
                    let p = Pose::sample(b, i).soles[j].transform_point3(Vec3::Y * 0.07);
                    v.play(&self.smoke, p, p, seed + i as u32);
                }
            }
        }
        for (i, h) in self.winds.iter().enumerate() {
            if let Some(h) = h
                && let Some(o) = b.units[i].order
            {
                let p = Pose::sample(b, i);
                let x = p.source(o.spell);
                v.retarget(*h, x, x);
                v.face(*h, p.front);
            }
        }
        self.links.retain(|&(o, h)| {
            if b.tick >= o.end() {
                return false;
            }
            let goal = contact_point(b, o);
            if o.spell == Spell::Beam {
                v.retarget(h, Pose::sample(b, o.who).palm(), goal)
            } else {
                v.aim(h, goal)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_cues_at_capacity() -> Result<()> {
        let mut fx = Magic::new()?;
        for (low, reduced) in [(false, false), (true, false), (true, true)] {
            let mut b = Battle::new();
            let mut v = Vfx::default();
            fx.start(&mut v, low, reduced);
            while b.tick < SECONDS * HZ {
                b.step();
                fx.step(&mut v, &b);
                v.advance_over(1. / HZ as f32, Some(&floor));
            }
            let s = v.stats();
            assert_eq!(
                (b.resolved, b.blocked, b.interrupted, b.healed, b.fallen),
                (94, 23, 4, 7, 16)
            );
            assert_eq!((s.cue_drops, s.cue_refusals, s.skipped_ticks), (0, 0, 0));
            assert_eq!(s.dropped > 0, low && !reduced);
            assert!(fx.links.is_empty() && fx.winds.iter().all(Option::is_none));
            assert_eq!((s.alive, s.systems), (0, 1)); // ambient ash only
            eprintln!("low={low} reduced={reduced} peak={} stats={s:?}", fx.peak);
        }
        Ok(())
    }
}
