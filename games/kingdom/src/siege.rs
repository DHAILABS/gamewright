use crate::game::*;
pub static ROUTE: &[Stop] = &[
    Stop(0., 23., "charter", "Visit the bell keeper in the guildhall"),
    Stop(0., 0., "water", "Take the rain charm from the fountain"),
    Stop(12., 0., "quench", "Quench the burning stalls"),
    Stop(0., 0., "pass", "Cross the broken square"),
    Stop(-23., 0., "buy", "Buy lamp oil at the saffron stall"),
    Stop(-45., 0., "mount", "Meet Juniper at the west stables"),
    Stop(
        -162.,
        0.,
        "wages",
        "Deliver the keeper's letter to the mill",
    ),
    Stop(-260., -96., "rest", "Hitch Juniper at the orchard"),
    Stop(
        -399.,
        -80.,
        "wages",
        "Carry the millstone tally to the west watch",
    ),
    Stop(-305., -180., "break", "Open the thorn gate"),
    Stop(-350., -290., "light", "Wake the Orchard Bell"),
    Stop(-223., -300., "wages", "Collect honey for the innkeeper"),
    Stop(-115., -185., "mount", "Ride through the apple rows"),
    Stop(0., -102., "rest", "Leave Juniper by the south arch"),
    Stop(0., -24., "wages", "Bring the honey inside the inn"),
    Stop(0., 0., "pass", "Cross Kingsway"),
    Stop(22., 0., "buy", "Trade with the lamp maker"),
    Stop(0., 0., "pass", "Follow the road north"),
    Stop(0., 69., "wages", "Take the ferryman's message"),
    Stop(0., 156., "break", "Swim across and thaw the river seal"),
    Stop(-86., 246., "light", "Wake the Reed Bell"),
    Stop(-170., 308., "mount", "Meet the ridge patrol"),
    Stop(125., 332., "wages", "Ride to the windward watch"),
    Stop(272., 203., "buy", "Buy oil from the caravan"),
    Stop(236., 83., "rest", "Dismount at the high pass"),
    Stop(262., 0., "break", "Dispel the stone ward"),
    Stop(354., -38., "light", "Wake the Summit Bell"),
    Stop(261., -168., "wages", "Take the mason's blueprints"),
    Stop(151., -258., "mount", "Collect Juniper on the lower ridge"),
    Stop(0., -316., "rest", "Tether Juniper by the lantern quay"),
    Stop(-76., -342., "buy", "Find the night merchant"),
    Stop(-153., -357., "break", "Release the locked harbour gate"),
    Stop(-217., -376., "light", "Wake the Harbour Bell"),
    Stop(-73., -211., "mount", "Ride home before the morning chime"),
    Stop(0., -82., "rest", "Leave the mare at the south wall"),
    Stop(0., 0., "wages", "Meet the survivors at the fountain"),
    Stop(-56., 0., "mount", "Ride west to the hill villages"),
    Stop(-194., 112., "rest", "Enter the refuge at Lark Hollow"),
    Stop(-218., 126., "rescue", "Find the last caravan"),
    Stop(-243., 134., "clear", "Break the curse at the buried arch"),
    Stop(-293., 134., "pass", "Descend below the old city"),
    Stop(-343., 134., "restore", "Restore the star beneath the vault"),
    Stop(-275., 134., "pass", "Follow the lanterns to daylight"),
    Stop(-232., 134., "mount", "Ride to the pass"),
    Stop(-347., 324., "rest", "Speak to the elders of Flint Bay"),
    Stop(-274., 357., "rescue", "Lead the villagers to the coast"),
    Stop(-165., 276., "wages", "Lead the flock around the flood"),
    Stop(-190., 368., "mount", "Ride the high road"),
    Stop(318., 319., "rest", "Reach the east settlement"),
    Stop(359., 253., "restore", "Raise the last protective ward"),
    Stop(321., 201., "mount", "Return by the trade road"),
    Stop(0., 66., "rest", "Leave Juniper outside the walls"),
    Stop(0., 23., "finish", "Name the new keeper of the valley"),
];

use glam::{Vec2, vec2};
pub const FIRES: [Vec2; 8] = [
    vec2(12., 4.),
    vec2(23., 4.),
    vec2(34., 4.),
    vec2(34., -4.),
    vec2(-12., 4.),
    vec2(-23., 4.),
    vec2(-34., 4.),
    vec2(-34., -4.),
];
pub fn depth(p: Vec2) -> f32 {
    (((-p.x - 243.) / 45.)
        .min((22. - (p.y - 134.).abs()) / 10.)
        .min((382. + p.x) / 22.))
    .clamp(0., 1.)
        * 9.
}
use crate::{art::*, country::point};
use glam::{Affine3A as A, Quat, Vec3, vec3};
use world_viewer::{desktop::architecture::Mesh, lights::Light};

pub const SHRINE: usize = 26;
pub const VAULT: usize = 27;
pub const FURNITURE: usize = 28;
pub const SPARK: usize = 29;
pub const EMBER: usize = 30;
pub const DEBRIS: usize = 31;
pub const PIER: f32 = 2.7;
const REFUGES: [usize; 3] = [37, 44, 48];

// Keep both approaches clear, including at a bend in the road.
fn refuge(i: usize) -> (Vec2, Vec2) {
    let q = ROUTE[i].pos();
    let incoming = (q - ROUTE[i - 1].pos()).normalize();
    let outgoing = (ROUTE[i + 1].pos() - q).normalize();
    (q, (incoming + outgoing).normalize_or(incoming))
}

pub fn shrine() -> Mesh {
    let mut m = Mesh::default();
    for d in [-1., 1.] {
        let p = Vec3::X * d * PIER;
        m.turn(
            p,
            8,
            &[
                (0.92, 0.),
                (0.92, 0.3),
                (0.69, 0.51),
                (0.56, 0.8),
                (0.56, 4.),
                (0.75, 4.26),
                (0.91, 4.48),
            ],
            ROCK,
        );
        for k in [0.43, 1.11, 3.71, 4.24] {
            m.turn(p, 8, &[(0.78, k), (0.77, k + 0.09)], BRASS);
        }
        for i in 0..5 {
            m.oriented(
                p + vec3(0., 1.49 + i as f32 * 0.44, 0.58),
                vec3(0.27, 0.27, 0.08),
                Quat::from_rotation_z(0.785),
                CYAN,
            );
        }
        beam(&mut m, p + Vec3::Y * 4.21, Vec3::Y * 6.1, 0.86, ROCK);
        beam(
            &mut m,
            p + vec3(0., 4.4, 0.44),
            vec3(0., 6.28, 0.44),
            0.13,
            BRASS,
        );
    }
    m.oriented(
        vec3(0., 5.55, 0.54),
        Vec3::splat(1.),
        Quat::from_rotation_z(0.785),
        TEAL,
    );
    m.oriented(
        vec3(0., 5.55, 0.87),
        Vec3::splat(0.65),
        Quat::from_rotation_z(0.785),
        CYAN,
    );
    m
}
pub fn vault() -> Mesh {
    let mut m = Mesh::default();
    m.block(vec3(0., 8.4, 0.), vec3(14.6, 1.16, 8.1), DARK);
    for d in [-1., 1.] {
        m.block(vec3(d * 7.2, 3.7, 0.), vec3(0.96, 8.4, 8.08), DARK);
        m.block(vec3(d * 5.5, 0.21, 0.), vec3(2.68, 0.6, 8.06), ROCK);
        beam(
            &mut m,
            vec3(d * 6.1, 4., 0.),
            vec3(d * 3.5, 7.7, 0.),
            0.86,
            ROCK,
        );
        for x in [2.0, 2.3, 5.7] {
            m.block(
                vec3(d * x, 0.11, 0.),
                vec3(0.09, 0.025, 8.02),
                if x == 2. { CYAN } else { BRASS },
            );
        }
        for j in 0..5 {
            let b = 0.29 * j as f32;
            m.oriented(
                vec3(d * (4.87 + b), 1., -2.6 + b * 1.9),
                vec3(0.35, 1.68 + 1.1 * b, 0.36),
                Quat::from_rotation_z((b - 0.5) * 0.82),
                if j % 2 == 0 { CYAN } else { TEAL },
            );
        }
    }
    m
}
pub fn furniture() -> Mesh {
    let mut m = Mesh::default();
    for d in [-1., 1.] {
        for i in [-1., 1.] {
            let p = vec3(d * 2.85, 0., i * 2.05);
            m.block(p + Vec3::Y * 0.97, vec3(1.25, 0.17, 2.6), WOOD);
            m.block(p + Vec3::Y * 1.07, vec3(0.55, 0.045, 2.63), TEAL);
            for side in [-1., 1.] {
                m.block(
                    p + vec3(0., 0.49, 0.92 * side),
                    vec3(1.08, 0.98, 0.12),
                    WOOD,
                );
                m.turn(
                    p + Vec3::Z * side * 0.8,
                    8,
                    &[(0.19, 1.08), (0.11, 1.32), (0.05, 1.67)],
                    BRASS,
                );
                m.turn(
                    p + Vec3::Z * side * 0.8,
                    5,
                    &[(0.08, 1.65), (0., 1.87)],
                    SUN,
                );
                m.block(
                    p + vec3(-d * 1., 0.33, 0.6 * side),
                    vec3(0.41, 0.63, 0.65),
                    WOOD,
                );
            }
        }
    }
    m
}
pub fn dress(out: &mut [Vec<A>], g: &Game, t: f32, lights: &mut Vec<Light>) {
    let Some(fire) = &g.damage else { return };
    let p = g.pos;
    for (i, &q) in FIRES.iter().enumerate() {
        if p.distance(q) > 70. {
            continue;
        }
        let v = point(q);
        if fire.collapsed(i) {
            for j in 0..18 {
                let a = (i * 18 + j) as f32 * 2.39;
                let s = j as f32 / 18.;
                out[DEBRIS].push(A::from_scale_rotation_translation(
                    vec3(0.38, 0.28, 1.1 + s),
                    Quat::from_rotation_y(a) * Quat::from_rotation_z(a.sin() * 0.35),
                    v + vec3(a.cos() * 2.3 * s, 0.2 + (1. - s) * 0.39, a.sin() * 1.48 * s),
                ));
            }
        } else if fire.burning(i) {
            lights.push(Light::point(
                v + Vec3::Y * 2.4,
                10.,
                vec3(12., 2., 0.32) * (1. + 0.29 * (t * 18.).sin()),
            ));
            for j in 0..18 {
                let a = (j + 31 * i) as f32 * 2.399;
                let h = (t * 0.64 + a).fract();
                let center = v + vec3(a.cos() * 1.6 + h * h * 1.3, 0.5 + h * 5., a.sin() * 0.96);
                out[if j % 3 == 0 { SPARK } else { EMBER }].push(
                    A::from_scale_rotation_translation(
                        vec3(0.4, 1.78, 0.38) * (1. - 0.88 * h),
                        Quat::from_rotation_z(-0.15 + 0.27 * (t * 4. + a).sin()),
                        center,
                    ),
                );
            }
        }
    }
    for i in REFUGES {
        let (q, forward) = refuge(i);
        if p.distance(q) > 91. {
            continue;
        }
        let side = forward.perp() * 9.;
        for j in 0..9 {
            let a = j as f32 * std::f32::consts::TAU / 9.;
            let h = q + Vec2::from_angle(a) * 17.;
            if crate::country::road(h) > 4. {
                out[HOUSE + j % 2].push(place(point(h), a - 1.57, 1.1));
            }
            let l = q + Vec2::from_angle(a) * 10.;
            if (l - q).dot(forward).abs() > 3. && crate::country::road(l) > 1. {
                out[TORCH].push(place(point(l), a, 1.));
            }
        }
        let angle = -forward.x.atan2(forward.y);
        out[SHRINE].push(place(point(q), angle, 1.4));
        out[STALL].push(place(
            point(q - side),
            angle + std::f32::consts::FRAC_PI_2,
            1.,
        ));
        out[TOWER].push(place(point(q + side), 1., 1.));
        lights.push(Light::point(
            point(q) + Vec3::Y * 3.,
            12.,
            vec3(1.6, 5., 6.),
        ));
    }
    if p.distance(vec2(-300., 134.)) < 127. {
        for j in 0..14 {
            let q = vec2(-247. - j as f32 * 8., 134.);
            if p.distance(q) > 58. {
                continue;
            }
            let a = place(point(q), -1.5707964, 1.);
            out[SHRINE].push(a);
            if j >= 5 {
                out[VAULT].push(a);
            }
            if j % 2 == 0 {
                lights.push(Light::point(
                    point(q) + Vec3::Y * 2.,
                    10.,
                    vec3(0.26, 3.12, 4.66),
                ));
            }
        }
    }
}

#[test]
fn refuge_approaches_leave_the_rider_and_camera_room() {
    if !crate::SIEGE {
        return;
    }
    for i in REFUGES {
        let mut game = Game::default();
        game.pos = ROUTE[i].pos();
        assert_eq!(ROUTE[i].2, "rest");
        let mut scene: [Vec<A>; KINDS] = std::array::from_fn(|_| Vec::new());
        dress(&mut scene, &game, 0., &mut vec![]);
        for (kind, d, clearance) in [(TOWER, 0., 4.), (STALL, 0., 4.), (SHRINE, PIER, 2.)] {
            // The first refuge is also in range of a vault arch.
            let mut local = scene[kind].iter().filter(|m| {
                let at = m.translation;
                vec2(at.x, -at.z).distance(game.pos) < 12.
            });
            let model = local.next().unwrap();
            assert!(local.next().is_none());
            for sign in [-1., 1.] {
                let p = model.transform_point3(Vec3::X * sign * d);
                assert!(crate::country::road(vec2(p.x, -p.z)) > clearance);
            }
        }
    }
}

// The square's festival banner loses its west tether when the stall falls.
pub struct Pennant {
    sheet: gw_physics::fabric::Fabric,
    tick: u32,
    torn: bool,
}
impl Pennant {
    pub fn new() -> Self {
        let mut sheet = gw_physics::fabric::Fabric::grid([9, 4], 0.68, 0.08, 0.00016).unwrap();
        for i in 0..9 {
            sheet.pin(i, sheet.points()[i]);
        }
        Self {
            sheet,
            tick: 0,
            torn: false,
        }
    }
    pub fn advance(&mut self, g: &Game, fire: &gw_scene::hazard::Fire) {
        if g.tick <= self.tick {
            *self = Self::new();
        }
        self.tick = g.tick;
        if g.pos.length() > 75. {
            return;
        }
        if !self.torn && fire.collapsed(4) {
            self.torn = true;
            for i in 0..5 {
                self.sheet.release(i, 0.08);
            }
            self.sheet
                .cut(|[a, b]| (a % 9 < 4) != (b % 9 < 4) && a.min(b) >= 9);
        }
        let t = g.tick as f32 / HZ;
        let wind = vec3(
            1.4 * (t * 1.4).cos(),
            -9.81,
            3. + 3.7 * (t * 3.).sin() + 1.4 * (t * 5.).cos(),
        );
        for _ in 0..2 {
            self.sheet.step(wind, -5.9, &[]);
        }
    }
    pub fn draw(&self, out: &mut [Vec<A>]) {
        let origin = point(vec2(0., 6.)) + vec3(-2.72, 6., 0.);
        for x in [0., 5.44] {
            let p = origin + Vec3::X * x;
            out[HOOF].push(limb(p - Vec3::Y * 6., p + Vec3::Y * 0.21, 0.105));
        }
        let v = self.sheet.points();
        for y in 0..3 {
            for x in 0..8 {
                let i = x + 9 * y;
                if self.torn && x == 3 && y > 0 {
                    continue;
                }
                let edge = (v[i + 1] - v[i] + v[i + 10] - v[i + 9]) * 0.5;
                let down = (v[i + 9] - v[i] + v[i + 10] - v[i + 1]) * 0.5;
                let n = edge.cross(down).normalize_or(Vec3::Z);
                let p = origin + (v[i] + v[i + 1] + v[i + 9] + v[i + 10]) * 0.25;
                let kind = if x == 0 || x == 7 || ((3..=4).contains(&x) && y == 1) {
                    33
                } else {
                    32
                };
                out[kind].push(A::from_cols(
                    (edge * 1.05).into(),
                    (down * 1.05).into(),
                    (n * 0.04).into(),
                    p.into(),
                ));
            }
        }
    }
}

pub fn sentinel(out: &mut [Vec<A>], gate: A, t: f32, fall: f32) {
    let centre = vec3(0., 3.73 + 0.24 * (2.4 * t).sin() - 3.5 * fall * fall, 0.64);
    let fade = 1. - fall;
    for i in 0..14 {
        let a = i as f32 * std::f32::consts::TAU / 14. + t * 0.8;
        let radius = 1.06 + 0.11 * (5. * a + t).sin() + fall * 4.4;
        let pos = centre + vec3(a.cos() * radius, a.sin() * radius, 0.18 * (a * 3.).sin());
        let spin = Quat::from_rotation_z(a + 0.3) * Quat::from_rotation_x(t + a);
        out[DEBRIS].push(
            gate * A::from_scale_rotation_translation(vec3(0.64, 0.23, 0.26) * fade, spin, pos),
        );
        out[EMBER].push(
            gate * A::from_scale_rotation_translation(
                vec3(0.34, 0.07, 0.12) * fade,
                spin,
                pos + Vec3::Z * 0.12,
            ),
        );
    }
    out[SPARK].push(
        gate * A::from_scale_rotation_translation(
            vec3(0.31, 0.67, 0.31) * fade,
            Quat::from_rotation_y(t * 2.),
            centre,
        ),
    );
}
