use crate::{SIEGE, art::*, country::*, game::*, siege};
use anyhow::{Error, Result};
use glam::{Affine3A as A, DVec3, Quat, Vec2, Vec3, vec2, vec3};
use gw_scene::{
    district::{District, Edits, Local, Part},
    gait::matching::bend,
};
use std::f32::consts::{FRAC_PI_2, PI};
use world_viewer::{
    atmosphere::{Climate, Fall, Sample as Weather, Sky},
    desktop::{Quality, architecture::stage},
    landscape::{Batch, Camera, Landscape, Sample, Sight},
    lens::{Indirect, IndirectResolution, Lens, Mist, Motion, Water},
    lights::Light,
    overlay::Overlay,
    renderer::Renderer,
    vfx::Effect,
};
const ANCHOR: DVec3 = DVec3::splat(1e9);
fn town() -> Result<District<usize>> {
    let mut parts = vec![Part {
        id: 0,
        parent: None,
        pose: Local::at(ANCHOR),
        radius: 58.,
        item: KINDS,
    }];
    let mut add = |id: u64, model: usize, x: f32, y: f32, angle: f32, size: f32| {
        let mut pose = Local::at(point(vec2(x, y)).as_dvec3());
        pose.rotation = glam::DQuat::from_rotation_y(angle as f64);
        pose.scale = DVec3::splat(size as f64);
        parts.push(Part {
            id,
            parent: Some(0),
            pose,
            radius: 10.,
            item: model,
        });
    };
    for (i, (p, _)) in blocks().enumerate() {
        add(
            10 + i as u64,
            HOUSE + i % 2,
            p.x,
            p.y,
            if p.y > 0. { 0. } else { PI },
            1.12,
        )
    }
    for (i, y) in HALLS.iter().enumerate() {
        add(50 + i as u64, HALL, 0., *y, 0., 1.);
        if SIEGE {
            add(54 + i as u64, siege::FURNITURE, 0., *y, 0., 1.);
        }
        add(52 + i as u64, ROOF, 0., *y, 0., 1.);
    }
    for (i, x) in [-34., -23., -12., 12., 23., 34.].into_iter().enumerate() {
        add(60 + i as u64, STALL, x, 4., 0., 1.);
        add(70 + i as u64, STALL, x, -4., PI, 1.);
        add(80 + i as u64, TORCH, x + 3.5, 3.6, 0., 0.96);
        add(90 + i as u64, TORCH, x - 3.5, -3.6, 0., 0.96);
    }
    for (i, y) in [-38., -11., 0., 12., 38.].into_iter().enumerate() {
        add(100 + i as u64, FLAG, 0., y, 0., 1.14);
        for j in 0..2 {
            let d = j as f32 * 2. - 1.;
            add(130 + i as u64 * 2 + j, TORCH, 3.65 * d, y, 0., 1.);
            if y.abs() > 30. {
                add(160 + i as u64 * 2 + j, TOWER, d * 7.7, y, 0., 1.)
            }
        }
    }
    for (i, x) in [-44., 44.].into_iter().enumerate() {
        add(190 + i as u64, ARCH, x, 0., FRAC_PI_2, 1.14);
    }
    for (i, p) in [vec2(0., 23.), vec2(0., -24.)].iter().enumerate() {
        for j in 0..2 {
            let d = j as f32 * 2. - 1.;
            add(202 + i as u64 * 2 + j, TOWER, d * 7.3, p.y, 0., 1.23)
        }
    }
    District::new(parts).map_err(Error::msg)
}
type Instances = [Vec<A>; KINDS];

// Sweep the camera boom against solid columns, leaving the archway open.
// If even a shoulder view would be inside the stone, cut away that instance
// for this frame as we do for the guildhall roof. Leave the world untouched.
fn clear_sight(out: &mut Instances, p: Vec2, back: Vec2, mut arm: f32) -> f32 {
    for (kind, offset, radius) in [
        (TOWER, 0., 2.6),
        (ARCH, 3.58, 0.9),
        (siege::SHRINE, siege::PIER, 0.92),
    ] {
        out[kind].retain(|model| {
            let scale = model.matrix3.x_axis.length();
            let r = radius * scale + 0.35;
            let mut limit = arm;
            for side in [-offset, offset] {
                let at = model.transform_point3(Vec3::X * side);
                let delta = vec2(at.x, -at.z) - p;
                let along = delta.dot(back);
                let across = delta.perp_dot(back);
                if across.abs() < r && along >= -r && along < arm + r {
                    let half = (r * r - across * across).sqrt();
                    if along + half > 0. {
                        limit = limit.min(along - half);
                    }
                }
                if offset == 0. {
                    break;
                }
            }
            if limit < 1. {
                return false;
            }
            arm = limit;
            true
        });
    }
    arm
}

#[cfg(test)]
mod camera_tests {
    use super::*;
    #[test]
    fn rotated_arch_has_an_open_centre_and_two_solid_piers() {
        let mut scene: Instances = std::array::from_fn(|_| Vec::new());
        scene[siege::SHRINE].push(place(Vec3::ZERO, FRAC_PI_2, 1.4));
        let start = vec2(-4., 0.);
        assert_eq!(clear_sight(&mut scene, start, Vec2::X, 6.), 6.);
        for sign in [-1., 1.] {
            let side = vec2(0., sign * siege::PIER * 1.4);
            let arm = clear_sight(&mut scene, start + side, Vec2::X, 6.);
            assert!((2.3..2.4).contains(&arm));
        }
        assert_eq!(scene[siege::SHRINE].len(), 1);
    }

    #[test]
    fn mounted_camera_cannot_enter_the_old_lark_hollow_tower() {
        let mut scene: Instances = std::array::from_fn(|_| Vec::new());
        let q = siege::ROUTE[37].pos();
        let back = (siege::ROUTE[36].pos() - q).normalize();
        let centre = q + vec2(7., -5.);
        scene[TOWER].push(place(point(centre), 1., 1.));
        let arm = clear_sight(&mut scene, q, back, 6.26);
        assert!(arm < 6.26 && (q + back * arm).distance(centre) > 2.9);
        clear_sight(&mut scene, centre, back, 6.26);
        assert!(scene[TOWER].is_empty());
    }
}
fn pony(out: &mut Instances, at: A, t: f32, speed: f32) {
    animal(out, at, t, speed, HORSE)
}
fn animal(out: &mut Instances, at: A, t: f32, speed: f32, kind: usize) {
    out[kind].push(at * A::from_translation(Vec3::Y * (t.sin().abs() * 0.07 * speed)));
    for x in [-1., 1.] {
        for z in [-1., 1.] {
            let a = vec3(x * 0.207, 0.93, z * 0.525);
            let swing = (t + x * z * FRAC_PI_2).sin() * speed;
            let b = a + vec3(0., -0.49, 0.18 * swing);
            let c = vec3(
                a.x,
                0.064 + 0.22 * (t + x * z * FRAC_PI_2).cos().max(0.) * speed,
                a.z + swing * 0.32,
            );
            out[HOOF].extend([at * limb(a, b, 0.17), at * limb(b, c, 0.122)]);
        }
    }
}
fn actor(out: &mut Instances, at: A, model: usize, t: f32, amount: f32, mode: u8, cast: bool) {
    let riding = mode == 1;
    let swimming = mode == 2;
    let root = at
        * A::from_translation(
            Vec3::Y
                * if riding {
                    0.84 + 0.07 * t.sin().abs()
                } else if swimming {
                    -1.22
                } else {
                    0.046 * t.sin().abs() * amount
                },
        );
    out[model].push(root);
    for sign in [-1., 1.] {
        let s = t.sin() * amount * sign;
        let lift = (t.cos() * sign).max(0.) * amount;
        let hip = vec3(sign * 0.16, 0.78, 0.);
        let foot = if riding {
            vec3(sign * 0.46, 0.11, -0.18)
        } else if swimming {
            vec3(hip.x, 0.5 + s * 0.21, 0.6)
        } else {
            vec3(hip.x, 0.065 + 0.24 * lift, 0.32 * s)
        };
        let [k, f] = bend(hip, foot, -Vec3::Z, [0.4, 0.4]).unwrap();
        out[LEG].extend([
            root * limb(hip, k, 0.148),
            root * limb(k, f, 0.122),
            root * A::from_scale_rotation_translation(
                vec3(0.17, 0.14, 0.26),
                Quat::IDENTITY,
                f - Vec3::Z * 0.062,
            ),
        ]);
        let shoulder = vec3(sign * 0.26, 1.29, 0.);
        let hand = shoulder
            + if cast {
                vec3(sign * 0.19, 0.17, -0.58)
            } else if riding {
                vec3(-0.06 * sign, -0.3, -0.52)
            } else if swimming {
                vec3(0.31 * sign, t.cos() * 0.4 * sign, -0.47 * s)
            } else if mode == 3 {
                vec3(0.12 * sign, s * 0.31 + 0.2, -0.32)
            } else {
                vec3(sign * 0.11, -0.54, -s * 0.28)
            };
        let [elbow, tip] = bend(shoulder, hand, Vec3::Z, [0.32, 0.33]).unwrap();
        out[ARM].extend([
            root * limb(shoulder, elbow, 0.155),
            root * limb(elbow, tip, 0.117),
        ]);
    }
}
pub struct View {
    pub s: Landscape,
    pub country: Country,
    town: District<usize>,
    models: Vec<Batch>,
    pub stats: Sample,
    pub previous: Option<A>,
    pub low: bool,
    eruption: Effect,
    glow: Effect,
    burst: Effect,
    flame: Effect,
    water_spell: Effect,
    pennant: siege::Pennant,
}
impl View {
    pub fn new(r: &mut Renderer, q: Quality) -> Result<Self> {
        let mut s = stage(r, q)?;
        if SIEGE {
            r.set_reflection_steps(if q == Quality::Low { 10 } else { 36 });
            s.prepare_lens(r, q == Quality::High);
        }
        r.set_grade(Some(include_str!("../guild.wgsl")))
            .map_err(Error::msg)?;
        let country = Country::new(r, &mut s)?;
        let eruption = Effect::eruption();
        let glow = Effect::preset("gilt_seal")?;
        let burst = Effect::preset("shatter")?;
        let flame = Effect::preset("fire_column")?;
        let water_spell = Effect::preset("crystal")?;
        if SIEGE {
            s.prepare_effect(r, &flame);
            s.prepare_effect(r, &water_spell);
        }
        for fx in [&eruption, &glow, &burst] {
            s.prepare_effect(r, fx)
        }
        Ok(Self {
            s,
            country,
            town: town()?,
            models: models(r),
            stats: Sample::default(),
            previous: None,
            low: q == Quality::Low,
            eruption,
            glow,
            burst,
            flame,
            water_spell,
            pennant: siege::Pennant::new(),
        })
    }
    pub fn effect(&mut self, g: &Game, stop: Option<usize>, cast: bool) {
        if let Some(fire) = &g.damage {
            self.pennant.advance(g, fire);
            for (i, &q) in siege::FIRES.iter().enumerate() {
                if fire.burning(i) && g.pos.distance(q) < 48. && (g.tick + i as u32 * 7) % 47 == 1 {
                    let p = point(q) + Vec3::Y * 1.3;
                    self.s.vfx.play(&self.flame, p, p, g.tick + i as u32);
                }
            }
        }
        if let Some(i) = stop {
            let st = &ROUTE[i];
            let p = point(st.pos()) + Vec3::Y * 1.37;
            let fx = match st.2 {
                "break" | "clear" => &self.burst,
                "quench" => &self.water_spell,
                "restore" => &self.eruption,
                "light" | "finish" => &self.eruption,
                _ => &self.glow,
            };
            if st.2 != "pass" {
                self.s.vfx.play(fx, p, p, g.tick);
            }
        } else if cast {
            let p = point(g.pos + g.facing * 2.) + Vec3::Y;
            self.s.vfx.play(&self.glow, p, p, g.tick);
        }
        self.s
            .advance_over(1. / HZ, Some(&|x, z| hill(vec2(x, -z))));
    }
    pub fn draw(
        &mut self,
        r: &Renderer,
        target: Option<&wgpu::Texture>,
        g: &Game,
        crowd: &Town,
        heading: f32,
        moving: bool,
        peers: &[Vec2],
        hud: impl FnOnce(&mut Overlay),
    ) -> Result<()> {
        let t = g.tick as f32 / HZ;
        let p = g.pos;
        let center = point(p);
        let indoor = inside(p);
        let pos = if g.wet() {
            vec3(p.x, -0.23, -p.y)
        } else {
            center
        };
        let facing = -g.facing.x.atan2(g.facing.y);
        let player = place(pos, facing, 1.);
        self.country.sync(r, &mut self.s, p, g.facing)?;
        let mut out: Instances = std::array::from_fn(|_| Vec::new());
        let mut edits = Edits::default();
        for (i, &y) in HALLS.iter().enumerate() {
            if p.x.abs() < 6. && (p.y - y).abs() < 6.4 {
                edits.removed.insert(52 + i as u64);
            }
        }
        if let Some(f) = &g.damage {
            for (i, id) in [63, 64, 65, 75, 62, 61, 60, 70].into_iter().enumerate() {
                if f.collapsed(i) {
                    edits.removed.insert(id);
                }
            }
        }
        if self.town.edits().removed != edits.removed {
            self.town.apply(edits).map_err(Error::msg)?
        }
        for part in self.town.visible(ANCHOR + center.as_dvec3(), 82.) {
            if *part.item < KINDS {
                out[*part.item].push(A::from_translation(center) * part.relative)
            }
        }
        for &(id, q, s) in &self.country.trees {
            if p.distance_squared(q) < 72. * 72. {
                out[TREE + id].push(place(point(q), q.x, s))
            }
        }
        for i in 0..26 {
            let a = i as f32 * 2.4;
            let q = vec2((a * 3.1).cos() * 410., (a * 1.2).sin() * 412.);
            if q.distance(p) < 115. && road(q) > 38. {
                out[PEAK].push(place(point(q), a, 2.))
            }
        }
        for j in [-1., 1.] {
            let v = vec3(
                18. * j + (t * 0.075).sin() * 4.,
                0.14 * (1.7 * t).sin(),
                -110. + j * 9.,
            );
            if v.distance(center) < 73. {
                out[BOAT].push(place(v, j * 0.31, 1.))
            }
        }
        for pair in ROUTE.windows(2) {
            let a = pair[0].pos();
            let b = pair[1].pos();
            let n = (a.distance(b) / 19.).floor() as usize;
            if p.distance(a) > a.distance(b) + 68. {
                continue;
            }
            for i in 0..n {
                let q = a.lerp(b, (i as f32 + 0.5) / n as f32)
                    + (b - a).normalize_or_zero().perp() * if i % 2 == 0 { 3.38 } else { -3.38 };
                if q.abs().max_element() > 47. && p.distance(q) < 62. && hill(q) > -0.1 {
                    out[TORCH].push(place(point(q), 0., 0.9))
                }
            }
        }
        let phase = g.distance * if g.mounted() { 2.38 } else { 3.96 };
        if g.mounted() {
            pony(&mut out, player, phase, if moving { 1. } else { 0. })
        }
        if g.aid > 0 {
            out[HALO].push(
                player
                    * A::from_rotation_translation(
                        Quat::from_rotation_x(FRAC_PI_2),
                        Vec3::Y * 0.08,
                    ),
            );
        }
        let mode = if g.mounted() {
            1
        } else if g.wet() {
            2
        } else if g.steep() {
            3
        } else {
            0
        };
        actor(
            &mut out,
            player,
            PLAYER,
            phase,
            if moving { 1. } else { 0. },
            mode,
            g.timer > 54,
        );
        for (i, w) in crowd.residents.iter().enumerate() {
            if w.at.distance(p) > 51. {
                continue;
            }
            let d = w.target - w.at;
            actor(
                &mut out,
                place(point(w.at), -d.x.atan2(d.y), 0.82 + (i % 4) as f32 * 0.037),
                PLAYER + 1 + i % 2,
                t * 5.2 + i as f32,
                if d.length() > 0.3 { 0.67 } else { 0. },
                0,
                false,
            )
        }
        for &q in peers {
            actor(
                &mut out,
                place(point(q), 0., 1.),
                PLAYER + 2,
                t * 6.,
                0.5,
                0,
                false,
            )
        }
        let s = &mut self.s;
        s.lights.clear();
        siege::dress(&mut out, g, t, &mut s.lights);
        if SIEGE && p.length() < 70. {
            self.pennant.draw(&mut out);
        }
        for (i, stop) in ROUTE.iter().enumerate() {
            let q = stop.pos();
            if p.distance(q) > 70. || stop.2 == "pass" || stop.2 == "finish" {
                continue;
            }
            let at = point(q);
            let done = i < g.stage;
            let dir = (q - ROUTE[i.saturating_sub(1)].pos()).normalize_or_zero();
            let angle = -dir.x.atan2(dir.y);
            match stop.2 {
                "mount" | "rest" => {
                    if !done || i + 1 == g.stage && !g.mounted() {
                        pony(
                            &mut out,
                            place(at + Vec3::X * 2.36, 0.8, t.sin() * 0.001 + 1.),
                            t,
                            0.,
                        )
                    }
                }
                "break" | "light" => {
                    let gate = place(at, angle, 1.29);
                    out[ARCH].push(gate);
                    if stop.2 == "break" {
                        if SIEGE && (!done || i + 1 == g.stage && g.timer > 0) {
                            siege::sentinel(
                                &mut out,
                                gate,
                                t,
                                if done { 1. - g.timer as f32 / 72. } else { 0. },
                            );
                        }
                        for j in -5..=5 {
                            let k = j as f32;
                            let shard = if done {
                                A::from_scale_rotation_translation(
                                    vec3(0.52, 0.35, 0.65),
                                    Quat::from_rotation_y(k),
                                    vec3(k.signum() * (2.3 + k.abs() * 0.34), 0.12, k.cos()),
                                )
                            } else {
                                A::from_scale_rotation_translation(
                                    vec3(0.49, 3. + 0.87 * k.cos(), 0.72),
                                    Quat::IDENTITY,
                                    vec3(k * 0.47, 1.42, 0.),
                                )
                            };
                            out[BARRIER].push(gate * shard)
                        }
                    } else {
                        out[BELL].push(gate * A::from_translation(Vec3::Y * 2.28));
                        if done {
                            out[HALO].push(gate * place(Vec3::Y * 3.12, t * 0.4, 1.33))
                        }
                    }
                }
                "buy" if q.length() > 50. => out[STALL].push(place(at + Vec3::Z * 3.4, PI, 1.)),
                "wages" if q.length() > 60. => {
                    let spot = at + vec3(-7., 0., -5.);
                    out[TOWER].push(place(spot, 0., 0.81));
                    out[MILL].push(A::from_rotation_translation(
                        Quat::from_rotation_z(t * 0.77),
                        spot + vec3(0., 5.5, 2.),
                    ));
                }
                _ => {}
            }
            if matches!(
                stop.2,
                "charter" | "wages" | "buy" | "mount" | "rescue" | "water"
            ) {
                actor(
                    &mut out,
                    place(at + vec3(1.45, 0., -0.98), 0.3, 0.96),
                    PLAYER + 1,
                    t,
                    0.,
                    0,
                    false,
                )
            }
            if i == g.stage || done && stop.2 == "light" {
                s.lights
                    .push(Light::point(at + Vec3::Y * 2.45, 8., vec3(5.5, 2.15, 0.55)));
                if i == g.stage {
                    out[HALO].push(place(
                        at + Vec3::Y * (2.83 + 0.18 * (t * 3.).sin()),
                        -heading,
                        0.54,
                    ))
                }
            }
        }
        if SIEGE {
            for a in &crowd.animals {
                if p.distance(a.pos) < 49. {
                    let velocity = a.velocity;
                    animal(
                        &mut out,
                        place(point(a.pos), -velocity.x.atan2(velocity.y), 0.73),
                        t * if a.alarm > 0 { 10. } else { 4. },
                        (velocity.length() / 3.).min(1.),
                        STAG,
                    );
                }
            }
        }
        for i in 0..if SIEGE { 0 } else { 28 } {
            let a = i as f32 * 3.771;
            let k = t * 0.26 + a;
            let home = ROUTE[(i + 3) % ROUTE.len()].pos();
            let q = home + vec2(k.cos() * 7. + a.cos() * 14., k.sin() * 10. + a.sin() * 13.);
            if p.distance(q) < 43. && q.length() > 55. && hill(q) > -0.3 {
                animal(
                    &mut out,
                    place(point(q), -(-k.sin()).atan2(k.cos()), 0.64),
                    t * 5.5 + a,
                    0.74,
                    STAG,
                )
            }
        }
        let hour = (7. + t * 0.02) % 24.;
        let rain = ((t - 320.) / 48.).clamp(0., 1.) * ((655. - t) / 60.).clamp(0., 1.);
        let storm = if indoor { 0. } else { rain };
        s.atmosphere
            .set(Weather {
                cloud: 0.12 + storm * 0.76,
                fog: storm * 0.42,
                rate_mm_h: storm * 7.,
                kind: if storm > 0. { Fall::Rain } else { Fall::Dry },
                wind: vec2(1.3, 0.66),
            })
            .map_err(Error::msg)?;
        Climate {
            water: rain * 11.,
            ice: 0.,
            flash: 0.,
        }
        .apply(s);
        s.breeze.centre = center;
        s.breeze.radius = 1.73;
        s.breeze.push = 0.55;
        s.breeze.seconds = t;
        s.breeze.wind = vec2(0.85, 0.45);
        Sky::at(44., 117., hour, 22.).apply(s);
        let sun = ((hour - 6.) * PI / 12.).sin().max(0.);
        s.palette = s
            .palette
            .with_sun(vec3(1.62, 1.18, 0.75) * (sun + 0.12))
            .with_fill(
                vec3(0.24, 0.31, 0.49) + sun * vec3(0.21, 0.24, 0.19),
                vec3(0.13, 0.106, 0.14),
            );
        if SIEGE && siege::depth(p) > 5. {
            s.palette = s
                .palette
                .with_fill(vec3(0.05, 0.12, 0.23), vec3(0.06, 0.07, 0.11))
                .with_sun(Vec3::splat(0.24));
        }
        s.palette.haze.near = 18.;
        s.palette.haze.far = 74.;
        s.lights.push(Light::point(
            pos + vec3(0.4, 1.9, 0.4),
            5.3,
            vec3(3.68, 1.94, 0.64),
        ));
        let close_lights = SIEGE && self.low;
        if close_lights {
            out[TORCH].sort_by(|a, b| {
                let distance = |m: &A| Vec3::from(m.translation).distance_squared(pos);
                distance(a).total_cmp(&distance(b))
            });
        }
        for lamp in out[TORCH].iter().take(if close_lights { 8 } else { 26 }) {
            s.lights.push(Light::point(
                Vec3::from(lamp.translation) + Vec3::Y * 2.12,
                6.8,
                vec3(3.99, 1.64, 0.4),
            ))
        }
        let water = (p.y > 12. && p.y < 209. && p.x.abs() < 170.).then_some(Water {
            level: -0.26,
            seconds: t,
            planar: !self.low,
            reflection: 0.52,
            ..Default::default()
        });
        let mut lens = Lens {
            water,
            temporal: if self.low { 0. } else { 0.68 },
            indirect: (!self.low).then_some(Indirect {
                resolution: IndirectResolution::Quarter,
                strength: 0.54,
                ..Default::default()
            }),
            ..Default::default()
        };
        if let Some(old) = self.previous {
            lens.motion[0] = Motion::rigid(player, old, vec3(0.66, 2.23, 0.82))
        }
        self.previous = Some(player);
        lens.mist[0] = Mist {
            centre: vec3(0., 3., -23.),
            radius: 6.5,
            radiance: vec3(1., 0.59, 0.17),
            density: 0.078,
            axis: vec3(0.1, -1., 0.3).normalize(),
            beam_radius: 2.46,
        };
        if SIEGE && siege::depth(p) > 1. {
            lens.mist[1] = Mist {
                centre: vec3(-328., -4., -134.),
                radius: 24.,
                radiance: vec3(0.02, 0.94, 1.32),
                density: 0.055,
                axis: -Vec3::Y,
                beam_radius: 4.,
            };
        }
        s.lens = (!self.low || water.is_some() || indoor || SIEGE && siege::depth(p) > 1.)
            .then_some(lens);
        let behind = vec3(-heading.sin(), 0., heading.cos());
        let focus = pos
            + Vec3::Y
                * if g.mounted() {
                    2.15
                } else if g.wet() {
                    0.66
                } else {
                    1.25
                };
        let mut arm = if indoor {
            3.43
        } else if g.mounted() {
            6.26
        } else {
            5.16
        };
        for n in 1..=24 {
            let d = arm * n as f32 / 24.;
            let q = p + vec2(behind.x, -behind.z) * d;
            if !free(q) {
                arm = (d - 0.26).max(1.);
                break;
            }
        }
        if SIEGE {
            arm = clear_sight(&mut out, p, vec2(behind.x, -behind.z), arm);
        }
        for (i, list) in out.iter().enumerate() {
            self.models[i].place_affine(r, list)
        }
        let mut eye = focus + behind * arm + Vec3::Y * if indoor { 1.15 } else { 1.98 };
        eye.y = eye.y.max(hill(vec2(eye.x, -eye.z)) + 1.);
        let camera = Camera::Walk {
            sight: Sight {
                eye,
                forward: (focus - behind * 1.7 - eye).normalize(),
            },
            models: &self.models,
        };
        self.stats = Sample::default();
        s.draw_sampled(r, target, pos, camera, &mut self.stats, hud);
        Ok(())
    }
}
