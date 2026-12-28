//! Drawing and effects. The route checker drives these same functions.
use crate::game::{Game, TARGETS, bridge_y};
use anyhow::{Error, Result};
use glam::{Quat, Vec3, Vec4, vec2, vec3};
use gw_assets::skin::{Clip, Skin, director::Director};
use std::{
    cell::RefCell,
    f32::consts::{PI, TAU},
};
use world_viewer::{
    atmosphere::{Fall, Sample},
    desktop::{
        Quality,
        architecture::{BRASS, Mesh, stage},
    },
    landscape::{Animator, Batch, Camera, Landscape, Sight},
    lights::Light,
    renderer::Renderer,
    vfx::{
        Effect, Handle,
        dynamics::{Dynamics, Hit},
    },
};
const GREY: [f32; 3] = [0.21, 0.235, 0.27];
const WOOD: [f32; 3] = [0.19, 0.079, 0.039];
const MOSS: [f32; 3] = [0.072, 0.145, 0.04];
const INK: [f32; 3] = [0.025, 0.041, 0.06];
const FOX: &[u8] = include_bytes!("../fox.glb");
fn beam(m: &mut Mesh, a: Vec3, b: Vec3, w: f32, c: [f32; 3]) {
    let v = b - a;
    m.oriented(
        (a + b) * 0.5,
        vec3(w, v.length(), w),
        Quat::from_rotation_arc(Vec3::Y, v.normalize()),
        c,
    );
}
fn arch(m: &mut Mesh, z: f32, open: bool) {
    for side in [-1., 1.] {
        for i in 0..10 {
            let p = vec3(2.32 * side, 0.23 + i as f32 * 0.46, z);
            m.block(
                p,
                vec3(0.92, 0.444, 1.),
                if i % 3 == 1 { [0.31, 0.32, 0.31] } else { GREY },
            );
            if matches!(i, 0 | 1 | 8 | 9) {
                m.block(p, vec3(1.19, 0.435, 1.22), GREY);
            }
            if i == 2 || i == 8 {
                m.block(p, vec3(1.14, 0.085, 1.18), BRASS);
            }
            for k in 0..3 {
                if !open && i > 6 - k {
                    continue;
                }
                let x = 3.35 + k as f32 * 1.14;
                m.block(
                    vec3(side * x, p.y, z),
                    vec3(1.11, 0.44, 0.78),
                    if i == 6 - k { MOSS } else { GREY },
                );
            }
        }
        for j in 0..5 {
            let h = j as f32 * 0.51;
            m.oriented(
                vec3(side * (1.78 + 0.15 * h.sin()), 4.53 - h, z + 0.53),
                vec3(0.08, 0.8, 0.08),
                Quat::from_rotation_z(0.26 * (3. * h).cos()),
                MOSS,
            );
        }
    }
    for k in -9..=9 {
        let a = k as f32 * PI / 19.;
        let q = Quat::from_rotation_z(a);
        m.oriented(
            vec3(0., 3.18, z) + q * Vec3::Y * 2.33,
            vec3(0.395, 0.95, 1.28),
            q,
            GREY,
        );
        m.oriented(
            vec3(0., 3.18, z) + q * Vec3::Y * 1.89,
            vec3(0.32, 0.075, 1.32),
            q,
            BRASS,
        );
    }
    m.oriented(
        vec3(0., 5.5, z + 0.65),
        Vec3::splat(0.63),
        Quat::from_rotation_z(PI * 0.25),
        BRASS,
    );
}
fn ruins() -> Mesh {
    let mut m = Mesh::default();
    for z in [7., -7.6, -12.6, -17.8] {
        arch(&mut m, z, z > 0.);
    }
    for side in [-1., 1.] {
        for i in 0..14 {
            let p = vec3(side * 3.62, 0., -8. - i as f32 * 0.78);
            for k in 0..9 {
                m.block(
                    p + Vec3::Y * (0.3 + k as f32 * 0.6),
                    vec3(0.72, 0.586, 0.76),
                    if (k + i) % 4 == 2 {
                        [0.18, 0.18, 0.22]
                    } else {
                        GREY
                    },
                );
            }
        }
        m.block(vec3(0., 0.045, 3.5 * side), vec3(3.4, 0.15, 1.), GREY);
        for i in 0..5 {
            let p = vec3(1.62 * side, 0., i as f32 * 1.5 - 3.);
            m.block(p + 0.54 * Vec3::Y, vec3(0.15, 1.49, 0.15), WOOD);
            m.block(p + 1.22 * Vec3::Y, Vec3::splat(0.18), BRASS);
        }
        m.block(vec3(1.62 * side, 1.12, 0.), vec3(0.12, 0.11, 6.3), WOOD);
        for z in [15., 11., 7.9, 3.6, -3.6, -6.6, -9.1, -12., -15., -17.] {
            let p = vec3(2.31 * side, 0., z);
            m.turn(
                p,
                8,
                &[
                    (0.32, 0.),
                    (0.32, 0.13),
                    (0.22, 0.2),
                    (0.16, 1.17),
                    (0.33, 1.29),
                    (0.26, 1.37),
                    (0., 1.37),
                ],
                GREY,
            );
            m.turn(
                p,
                8,
                &[(0.18, 1.37), (0.14, 1.66), (0.18, 1.76)],
                [4.8, 1.87, 0.29],
            );
            m.turn(p, 8, &[(0.29, 1.76), (0.08, 1.97), (0., 2.14)], BRASS);
        }
    }
    m.block(vec3(0., 6.2, -13.), vec3(8., 0.26, 10.), GREY);
    m.block(vec3(0., 3., -18.5), vec3(8., 6., 0.4), GREY);
    let p = vec3(0., 0., -16.4);
    m.turn(
        p,
        16,
        &[
            (1.75, 0.),
            (1.75, 0.12),
            (1.25, 0.16),
            (1.25, 0.31),
            (0., 0.31),
        ],
        GREY,
    );
    m.turn(
        p,
        32,
        &[
            (0., 1.22),
            (1.09, 1.22),
            (1.12, 1.34),
            (0.81, 1.59),
            (0.65, 2.57),
            (0.62, 2.71),
            (0.38, 2.91),
            (0., 3.),
        ],
        BRASS,
    );
    m.turn(
        p,
        12,
        &[(0.08, 0.83), (0.18, 1.03), (0.08, 1.33), (0.06, 4.89)],
        WOOD,
    );
    for i in 0..16 {
        let a = TAU * i as f32 / 16.;
        let q = Quat::from_rotation_y(a);
        m.oriented(
            p + q * vec3(0., 1.93, 0.77),
            vec3(0.1, 0.17, 0.08),
            q * Quat::from_rotation_z(PI / 4.),
            [0.13, 0.89, 1.5],
        );
    }
    m
}
fn landscape(r: &mut Renderer, q: Quality) -> Result<(Landscape, Vec<Batch>)> {
    let mut s = stage(r, q)?;
    let mut v = vec![];
    let mut ix = vec![];
    for j in 0..=144u32 {
        for i in 0..=144u32 {
            let x = i as f32 * 0.5 - 36.;
            let z = j as f32 * 0.5 - 36.;
            let distance = (x.abs() - 5.8).max(0.);
            let bed = -(3. - z.abs()).clamp(0., 1.) * 1.7;
            let y = bed
                + (distance * 0.31).min(3.)
                    * (0.9 + 0.48 * (z * 0.48 + x * 0.35).cos() + 0.25 * (x * 1.83).sin());
            let tile = if z < -7. {
                4.
            } else {
                (2.3 - x.abs() + 0.32 * (z * 2.).sin()).clamp(0., 2.)
            };
            v.push([x, y - 0.013, z, 0.85, 0.82, 0.78, tile, x, z]);
            if i < 144 && j < 144 {
                let k = i + 145 * j;
                ix.extend([k, k + 145, k + 1, k + 1, k + 145, k + 146]);
            }
        }
    }
    s.replace(r, &v, &ix);
    s.terrain_shadows = q == Quality::High;
    s.shadow_reach = if q == Quality::High { 48. } else { 24. };
    s.key_direction = vec3(-0.57, 0.69, -0.36).normalize();
    s.palette.haze.near = 6.;
    s.palette.haze.far = 49.;
    s.palette.air = vec3(0.075, 0.18, 0.205);
    s.palette.horizon = vec3(0.32, 0.47, 0.42);
    s.palette.zenith = vec3(0.03, 0.12, 0.23);
    s.surface.mist = 0.021;
    s.surface.mist_level = 2.4;
    s.occluders.push(
        world_viewer::landscape::detail::Occluder::new(
            vec3(0., 3., -18.5),
            Vec3::X * 3.9,
            Vec3::Y * 2.9,
        )
        .map_err(anyhow::Error::msg)?,
    );
    let tree = Batch::vegetation(r, include_bytes!("../spruce.glb"))?;
    // Selection measures the sphere diameter about the trunk base. For a
    // 13 m spruce that can be twice the height of the tree on screen.
    let mut trees = tree
        .with_stand_in(
            Batch::vegetation(r, include_bytes!("../far.glb"))?,
            if q == Quality::High { 950. } else { 900. },
        )
        .fade_pixels(105.);
    let mut seed = 52_u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let mut pine = vec![];
    let mut brush = vec![];
    let mut rocks = Mesh::default();
    let mut forest = ruins();
    for i in 0..255 {
        let side = if i % 2 == 0 { 1. } else { -1. };
        let x = side * (6.6 + rnd() * 23.);
        let z = rnd() * 65. - 32.;
        pine.push([
            x,
            ((x.abs() - 7.) * 0.15).min(1.4) - 0.3,
            z,
            0.66 + rnd() * 0.65,
            rnd() * TAU,
        ]);
    }
    trees.place(r, &pine);
    for i in 0..3100 {
        let x = (1.3 + rnd() * 10.) * if i % 2 == 0 { 1. } else { -1. };
        let z = rnd() * 27. - 7.;
        if z.abs() < 3.1 {
            continue;
        }
        let size = 0.47 + rnd() * 1.12;
        brush.push([x, -0.03, z, size, TAU * rnd()]);
        if i % 12 == 0 && x.abs() > 3.3 {
            let a = 0.2 + 0.52 * rnd();
            rocks.oriented(
                vec3(x, 0., z),
                vec3(a, a * 0.75, a * 1.3),
                Quat::from_rotation_y(rnd() * TAU) * Quat::from_rotation_x(0.34),
                [0.14, 0.17, 0.17],
            );
        }
        if i % 19 == 0 {
            let h = size * 0.21;
            forest.turn(
                vec3(x, 0., z),
                6,
                &[
                    (0.022, 0.),
                    (0.018, h),
                    (0.095, h),
                    (0.067, h + 0.05),
                    (0., h + 0.08),
                ],
                [0.18, 0.79, 0.92],
            );
        }
    }
    let mut blades = Mesh::default();
    for i in 0..13 {
        let d = Quat::from_rotation_y(i as f32 * 2.4) * Vec3::X;
        let base = d * (0.04 + 0.09 * rnd());
        let side = Vec3::Y.cross(d) * 0.026;
        for p in [
            base - side,
            base + side,
            base + d * 0.16 + Vec3::Y * (0.16 + rnd() * 0.23),
        ] {
            blades
                .0
                .push([p.x, p.y, p.z, 0.04 + p.y * 0.15, 0.1 + p.y * 0.58, 0.025]);
        }
    }
    let mut grass = blades.batch(r);
    grass.place(r, &brush);
    let mut deck = Mesh::default();
    for i in 0..18 {
        deck.block(
            vec3(0., -0.1, -2.837 + i as f32 / 3.),
            vec3(3.17, 0.2, 0.312),
            if i % 3 == 0 { [0.28, 0.14, 0.06] } else { WOOD },
        );
    }
    let mut thorn = Mesh::default();
    for _ in 0..18 {
        let mut p = vec3(rnd() * 3.4 - 1.7, 0., 7. + rnd() * 0.22);
        for k in 0..6 {
            let b = vec3(
                (p.x + rnd() * 1.2 - 0.6).clamp(-1.85, 1.85),
                p.y + 0.5 + rnd() * 0.14,
                p.z + rnd() * 0.22 - 0.11,
            );
            beam(&mut thorn, p, b, 0.15 - k as f32 * 0.017, WOOD);
            beam(
                &mut thorn,
                b,
                b + vec3(rnd() * 0.8 - 0.4, 0.42, 0.15),
                0.038,
                if k % 2 == 0 { MOSS } else { [0.83, 0.22, 0.05] },
            );
            p = b;
        }
    }
    let mut gate = Mesh::default();
    for i in -6..=6 {
        let h = 3.3 + 0.8 * rnd();
        gate.turn(
            vec3(i as f32 * 0.3, 0., -7.6),
            6,
            &[(0.21, 0.), (0.17, h - 0.5), (0., h)],
            [0.064, 0.48, 0.65],
        );
    }
    let mut water = Mesh::default();
    water.block(
        vec3(0., -0.72, 0.),
        vec3(55., 0.12, 5.7),
        [0.027, 0.28, 0.34],
    );
    let mut hero = Mesh::default();
    hero.turn(
        Vec3::ZERO,
        12,
        &[
            (0.35, 0.22),
            (0.385, 0.29),
            (0.31, 0.38),
            (0.19, 0.93),
            (0.32, 1.19),
            (0.15, 1.3),
        ],
        [0.055, 0.085, 0.24],
    );
    hero.turn(
        Vec3::ZERO,
        12,
        &[
            (0.29, 1.14),
            (0.36, 1.21),
            (0.18, 1.32),
            (0.19, 1.51),
            (0.1, 1.65),
            (0., 1.69),
        ],
        [0.74, 0.16, 0.045],
    );
    hero.turn(
        Vec3::ZERO,
        12,
        &[(0.354, 0.23), (0.39, 0.29), (0.374, 0.31)],
        BRASS,
    );
    hero.oriented(
        vec3(0., 0.89, 0.225),
        vec3(0.16, 0.16, 0.04),
        Quat::from_rotation_z(0.785),
        BRASS,
    );
    beam(
        &mut hero,
        vec3(0.39, 0.13, 0.),
        vec3(0.39, 1.61, 0.),
        0.058,
        WOOD,
    );
    hero.turn(
        vec3(0.39, 1.61, 0.),
        6,
        &[(0., 0.), (0.1, 0.15), (0., 0.3)],
        [0.11, 2.1, 3.4],
    );
    for side in [-1., 1.] {
        let hand = vec3(0.39 * side, if side > 0. { 0.98 } else { 0.79 }, 0.);
        beam(
            &mut hero,
            vec3(0.21 * side, 1.15, 0.),
            hand,
            0.148,
            [0.084, 0.13, 0.31],
        );
        hero.block(hand, Vec3::splat(0.135), [0.34, 0.14, 0.065]);
        hero.block(hand + Vec3::Y * 0.096, vec3(0.16, 0.037, 0.16), BRASS);
    }
    hero.turn(
        Vec3::ZERO,
        12,
        &[(0.188, 1.35), (0.211, 1.41), (0.204, 1.45)],
        WOOD,
    );
    let mut boot = Mesh::default();
    boot.block(vec3(0., 0.11, -0.06), vec3(0.17, 0.22, 0.31), INK);
    Ok((
        s,
        vec![
            forest.batch(r),
            trees,
            rocks.batch(r),
            grass,
            water.batch(r),
            deck.batch(r),
            thorn.batch(r),
            gate.batch(r),
            hero.batch(r),
            boot.batch(r),
        ],
    ))
}

pub struct View {
    s: Landscape,
    quality: Quality,
    models: Vec<Batch>,
    fox: Skin,
    controller: Director,
    animator: Animator,
    bolt: [Effect; 3],
    marks: [Effect; 3],
    burst: Effect,
    spark: Effect,
    follower: Option<Handle>,
    guide: Vec3,
    flash: f32,
    last: Option<crate::game::Cast>,
    dawn: f32,
}
fn actor(skin: &Skin) -> Result<Director> {
    Director::parse(include_str!("../fox.json"), skin, |clip| {
        Clip::load(FOX, clip, skin)
    })
    .map_err(Error::msg)
}
impl View {
    pub fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let (s, mut models) = landscape(r, q)?;
        let mut fox = Skin::default();
        fox.append(FOX, |_, c| c).map_err(Error::msg)?;
        let controller = actor(&fox)?;
        let (animator, body) = Animator::smooth(r, &fox);
        models.push(body.paint_skin(r, &fox)?);
        let fire = Effect::preset("ember")?;
        let ice = fire.tuned(|b, _| {
            for layer in &mut b.layers {
                for col in &mut layer.color {
                    *col = Vec4::new(col.z, col.y * 1.35, col.x, col.w)
                }
            }
        })?;
        let burst = Effect::preset("shatter")?;
        s.prepare_effect(r, &burst);

        let spark = Effect::parse(
            r#"{"layers":[{"shape":"star","life":0.46,"duration":70,"rate":24,"follow":true,"light":0.22,"size":[0.065,0.037,0],"color":[[0.15,1.2,3.5,1],[0.1,2.0,4.1,0.8],[0.05,0.2,1,0]]}]}"#,
        )?;
        let mut view = Self {
            quality: q,
            s,
            models,
            fox,
            controller,
            animator,
            bolt: [fire, ice, Effect::preset("heal")?],
            marks: [
                Effect::preset("molten_cracks")?,
                Effect::preset("rime")?,
                Effect::preset("ward")?,
            ],
            burst,
            spark,
            follower: None,
            guide: Vec3::ZERO,
            flash: 0.,
            last: None,
            dawn: 0.,
        };
        view.reset()?;
        Ok(view)
    }
    pub fn reset(&mut self) -> Result<()> {
        self.controller = actor(&self.fox)?;
        self.guide = vec3(1.24, 0.02, 10.6);
        self.dawn = 0.;
        self.flash = 0.;
        self.last = None;
        let v = &mut self.s.vfx;
        *v = world_viewer::vfx::Vfx::default();
        if self.quality == Quality::Low {
            v.quality(world_viewer::vfx::score::Quality::Low);
        }
        let p = vec3(0.39, 1.76, 14.);
        self.follower = v.play(&self.spark, p, p, 13);
        for (name, pos) in [
            ("gilt_seal", vec3(0., 0.01, 8.9)),
            ("runes", vec3(0., 0.01, -6.)),
            ("runes", vec3(0., 0.01, -14.5)),
        ] {
            v.play(&Effect::preset(name)?, pos, pos, 23);
        }
        Ok(())
    }
    pub fn tick(&mut self, g: &mut Game) -> Result<()> {
        let t = g.ticks as f32 / 60.;
        let dry = g.stage == 0 || g.stage == 3;
        self.s
            .atmosphere
            .set(Sample {
                wind: vec2(2.6, 0.8),
                fog: 0.09,
                cloud: if dry { 0.11 } else { 0.66 },
                kind: if dry {
                    Fall::Dry
                } else if g.stage == 1 {
                    Fall::Rain
                } else {
                    Fall::Snow
                },
                rate_mm_h: if dry || g.position().z < -8. { 0. } else { 11. },
            })
            .map_err(Error::msg)?;
        self.flash = (self.flash - 0.025).max(0.);
        if g.stage == 3 {
            self.dawn = (self.dawn + 0.012).min(1.);
        }
        let dest = [10.6, -5.48, -14., -14.][g.stage as usize];
        let leading = self.guide.z > dest;
        if leading != (self.controller.state() == "guide") {
            self.controller.send(if leading { "lead" } else { "rest" });
        }
        self.guide.z = (self.guide.z - 0.064).max(dest);
        self.guide.y = match self.guide.z.abs() {
            d if d < 3. => bridge_y(g.ticks),
            d if d < 4. => 0.12,
            _ => 0.,
        };
        self.controller.advance(1. / 60.);
        let v = &mut self.s.vfx;
        let p = g.position() + Quat::from_rotation_y(-g.facing) * vec3(0.39, 1.76, 0.);
        if !self.follower.is_some_and(|id| v.retarget(id, p, p)) {
            self.follower = v.play(&self.spark, p, p, 13);
        }
        if let Some(c) = g.cast {
            if c.remaining == 45 {
                v.play(
                    &self.bolt[c.element as usize - 1],
                    c.from,
                    c.to,
                    g.ticks as u32,
                );
            }
        } else if let Some(c) = self.last {
            self.flash = 1.;
            let hit = c.to.with_y(0.03);
            if c.unlock && c.element != 3 {
                v.play(&self.burst, c.to, hit, g.ticks as u32);
            }
            v.play(
                &self.marks[c.element as usize - 1],
                hit,
                hit,
                g.ticks as u32,
            );
        }
        self.last = g.cast;
        let world = RefCell::new(&mut g.world);
        let sweep = |start: Vec3, end: Vec3| {
            world
                .borrow_mut()
                .ray(start.into(), (end - start).into(), Default::default())
                .map(|h| Hit {
                    normal: h.normal.into(),
                    fraction: h.fraction,
                })
        };
        let wind = |p: Vec3| vec3(0.4 * (t + p.z).sin(), 0., 0.18);
        self.s.advance_in(
            1. / 60.,
            Dynamics {
                floor: None,
                sweep: Some(&sweep),
                acceleration: Some(&wind),
            },
            |_| {},
        );
        Ok(())
    }
    pub fn draw(
        &mut self,
        g: &mut Game,
        r: &mut Renderer,
        target: Option<&wgpu::Texture>,
        yaw: f32,
        pitch: f32,
        hud: bool,
    ) -> Result<()> {
        let t = g.ticks as f32 / 60.;
        let p = g.position();
        let s = &mut self.s;
        let place =
            |batch: &mut Batch, p: Vec3, yaw: f32| batch.place(r, &[[p.x, p.y, p.z, 1., yaw]]);
        place(&mut self.models[5], Vec3::Y * bridge_y(g.ticks), 0.);
        for (i, stage) in [(6, 0), (7, 1)] {
            if g.stage <= stage {
                place(&mut self.models[i], Vec3::ZERO, 0.)
            } else {
                self.models[i].place(r, &[])
            }
        }
        place(
            &mut self.models[8],
            p + Vec3::Y * 0.027 * g.walk.sin().abs(),
            g.facing,
        );
        let mut boots = [[0.; 5]; 2];
        for (i, dir) in [-1., 1.].into_iter().enumerate() {
            let contact = g.feet[i].as_ref().map_or(p.y, |f| f.point[1]);
            let a = g.walk.sin() * dir * g.velocity.length().min(1.);
            let q = p + Quat::from_rotation_y(-g.facing)
                * vec3(dir * 0.14, contact - p.y + a.max(0.) * 0.14, a * 0.183);
            boots[i] = [q.x, q.y, q.z, 1., g.facing];
        }
        self.models[9].place(r, &boots);
        let moving = self.controller.state() == "guide";
        place(
            &mut self.models[10],
            self.guide,
            if moving { PI } else { 0.25 },
        );
        self.animator.update(
            r,
            &self
                .controller
                .sample(&self.fox, &[], &[])
                .map_err(Error::msg)?
                .palette,
        );
        s.breeze.centre = p;
        s.breeze.seconds = t;
        s.breeze.wind = vec2(0.58, 0.24);
        s.breeze.push = 0.48;
        s.breeze.radius = 1.75;
        s.palette = s
            .palette
            .with_sun(vec3(1.45, 1.04, 0.62) * (0.55 + self.dawn))
            .with_fill(vec3(0.32, 0.44, 0.61), vec3(0.12, 0.11, 0.18));
        s.lights.clear();
        for z in [11., 7.9, 3.6, -3.6, -6.6, -9.1, -12., -15., -17.] {
            for side in [-1., 1.] {
                s.lights.push(Light::point(
                    vec3(2.1 * side, 1.65, z),
                    4.,
                    vec3(1.85, 0.71, 0.17) * (1. + 0.12 * (t * 9. + z).sin()),
                ));
            }
        }
        s.lights.push(Light::point(
            self.guide + Vec3::Y * 1.1,
            4.,
            vec3(1.42, 0.88, 0.21),
        ));
        s.lights.push(Light::point(
            TARGETS[2] + Vec3::Z * 1.45,
            7.,
            vec3(2.9, 1.19, 0.32) * (1. + self.dawn * 3.),
        ));
        if g.stage < 2 {
            s.lights.push(Light::point(
                g.target() + Vec3::Z,
                5.,
                if g.stage == 0 {
                    vec3(4., 0.65, 0.12)
                } else {
                    vec3(0.14, 2.1, 5.2)
                },
            ));
        }
        if self.flash > 0. {
            s.lights.push(Light::point(
                TARGETS[g.stage.saturating_sub(1) as usize] + Vec3::Z,
                7.,
                vec3(6., 4.6, 3.) * self.flash,
            ));
        }
        let front = Quat::from_rotation_y(-yaw) * Vec3::NEG_Z;
        let aim = p + Vec3::Y * 1.23;
        let arm = -front * 4.25 + Vec3::Y * (1.48 + pitch * 4.);
        let reach = g
            .world
            .sweep(aim.into(), arm.into(), 0.18)
            .map_or(1., |h| h.fraction.max(0.065));
        let eye = aim + arm * reach;
        let forward = (aim + front * 1.78 - eye).normalize();
        s.draw(
            r,
            target,
            p,
            Camera::Walk {
                sight: Sight { eye, forward },
                models: &self.models,
            },
            |o| {
                if !hud {
                    return;
                }
                let gold = [1., 0.79, 0.43];
                let size = o.layout().size;
                let font = &world_viewer::font::BODY;
                let font_h = o.text_height(font);
                let height = font_h * 2. + 36.;
                let action = g.action();
                let w = 64. + o.text_width(font, action).max(295.);
                o.rect(vec2(28., 28.), vec2(w, height), INK, 0.85);
                o.rect(vec2(28., 28.), vec2(4., height), gold, 1.);
                o.text(vec2(51., 42.), "THE HOLLOW BELL", gold);
                o.text(vec2(51., 50. + font_h), action, [0.87, 0.95, 0.94]);
                let controls =
                    "WASD  Move    Arrows  Look    Space  Jump    E  Cast    1  Ember    2  Frost";
                let span = o.text_width(font, controls);
                let x = (size.x - span) / 2.;
                let y = size.y - 42. - font_h;
                o.rect(
                    vec2(x - 24., y - 12.),
                    vec2(span + 48., font_h + 24.),
                    INK,
                    0.77,
                );
                o.text(vec2(x, y), controls, [0.86, 0.89, 0.9]);
            },
        );
        Ok(())
    }
}
