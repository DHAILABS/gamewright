//! A deterministic depth and object-ID pass shared by the desktop starter,
//! replay captures and agent tools. Orthographic, angles in radians.
use crate::world::*;
use anyhow::{Result, ensure};
use font8x8::{BASIC_FONTS, UnicodeFonts};
use glam::{DVec2, Vec3, vec3};
use gw_scene::character::motion::LINKS;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    pub target: Option<DVec2>,
    pub yaw: f32,
    pub pitch: f32,
    pub span: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            target: None,
            yaw: 0.38,
            pitch: 0.69,
            span: 14.,
        }
    }
}
pub const W: usize = 800;
pub const H: usize = 450;
type Color = [u8; 3];
fn shade(c: Color, f: f32) -> Color {
    c.map(|x| (x as f32 * f).clamp(0., 255.) as u8)
}
fn rgb(c: Color) -> u32 {
    u32::from_be_bytes([0, c[0], c[1], c[2]])
}
pub struct Image {
    pub pixels: Vec<u32>,
    depth: Vec<f32>,
    ids: Vec<usize>,
    names: Vec<String>,
    right: Vec3,
    down: Vec3,
    toward: Vec3,
    scale: f32,
    focus: Vec3,
    pub triangles: usize,
}
impl Image {
    fn tag(&mut self, id: &str) {
        self.names.push(id.to_owned());
    }
    pub fn pick(&self, x: usize, y: usize) -> Option<&str> {
        if x >= W || y >= H {
            return None;
        }
        self.names.get(self.ids[y * W + x]).map(String::as_str)
    }
    pub fn visible(&self) -> BTreeMap<String, (usize, usize, usize)> {
        let mut map = BTreeMap::new();
        for (i, &id) in self.ids.iter().enumerate() {
            if id == 0 {
                continue;
            }
            map.entry(&self.names[id]).or_insert((0, i % W, i / W)).0 += 1;
        }
        map.into_iter().map(|(id, p)| (id.clone(), p)).collect()
    }
    pub fn png(&self) -> Result<Vec<u8>> {
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, W as u32, H as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut bytes = Vec::with_capacity(W * H * 3);
        for v in &self.pixels {
            bytes.extend_from_slice(&v.to_be_bytes()[1..]);
        }
        e.write_header()?.write_image_data(&bytes)?;
        Ok(out)
    }
    fn project(&self, v: Vec3) -> Vec3 {
        let p = v - self.focus;
        vec3(
            400. + self.scale * p.dot(self.right),
            232. + self.scale * p.dot(self.down),
            p.dot(self.toward),
        )
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: Color) {
        let a = self.project(a);
        let b = self.project(b);
        let c = self.project(c);
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let left = lo.x.ceil() as usize;
        let top = lo.y.ceil() as usize;
        let right = (hi.x as usize).min(W - 1);
        let bottom = (hi.y as usize).min(H - 1);
        if left > right || top > bottom {
            return;
        }
        let b = b - a;
        let c = c - a;
        let det = b.x * c.y - b.y * c.x;
        if det.abs() < 0.0001 {
            return;
        }
        self.triangles += 1;
        let v = rgb(color);
        let tag = self.names.len() - 1;
        for y in top..=bottom {
            let dy = y as f32 - a.y;
            for x in left..=right {
                let dx = x as f32 - a.x;
                let u = (dx * c.y - dy * c.x) / det;
                let w = (dy * b.x - dx * b.y) / det;
                if u >= -0.00001 && w >= -0.00001 && u + w <= 1.00001 {
                    let i = y * W + x;
                    let z = a.z + u * b.z + w * c.z;
                    if z > self.depth[i] {
                        self.depth[i] = z;
                        self.pixels[i] = v;
                        self.ids[i] = tag;
                    }
                }
            }
        }
    }
    fn quad(&mut self, p: Vec3, a: Vec3, b: Vec3, c: Color) {
        self.tri(p - a - b, p + a - b, p + a + b, c);
        self.tri(p - a - b, p + a + b, p - a + b, c);
    }
    fn block(&mut self, p: Vec3, size: Vec3, c: Color) {
        let a = Vec3::X * size.x * 0.5;
        let b = Vec3::Y * size.y * 0.5;
        let d = Vec3::Z * size.z * 0.5;
        self.quad(p + a * self.toward.x.signum(), b, d, shade(c, 0.62));
        self.quad(p + d * self.toward.z.signum(), a, b, shade(c, 0.83));
        self.quad(p + b, a, d, shade(c, 1.14));
    }
    fn beam(&mut self, a: Vec3, b: Vec3, w: f32, c: Color) {
        let d = (b - a) * 0.5;
        self.quad(a + d, d, d.cross(self.toward).normalize_or_zero() * w, c);
    }
    fn label(&mut self, x: usize, y: usize, t: &str, color: Color, k: usize) {
        for (n, ch) in t.chars().take((W - x) / (8 * k)).enumerate() {
            if let Some(bits) = BASIC_FONTS.get(ch) {
                for (j, b) in bits.iter().enumerate() {
                    for i in 0..8 {
                        if b & (1 << i) != 0 {
                            for dy in 0..k {
                                for dx in 0..k {
                                    self.pixels[(y + j * k + dy) * W + x + (8 * n + i) * k + dx] =
                                        rgb(color);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
pub fn draw(g: &Game, cam: Camera) -> Result<Image> {
    let s = &g.state;
    let center = cam.target.unwrap_or(s.at);
    ensure!(
        center.is_finite()
            && cam.yaw.is_finite()
            && (0.03..=1.571).contains(&cam.pitch)
            && (2.0..=80.).contains(&cam.span),
        "invalid camera"
    );
    let (sin, cos) = cam.yaw.sin_cos();
    let (a, b) = cam.pitch.sin_cos();
    let mut v = Image {
        pixels: vec![0x1e4346; W * H],
        depth: vec![f32::NEG_INFINITY; W * H],
        ids: vec![0; W * H],
        names: vec!["ground".into()],
        right: vec3(cos, 0., -sin),
        down: vec3(sin * a, -b, cos * a),
        toward: vec3(sin * b, a, cos * b),
        scale: W as f32 / cam.span,
        focus: s.local(center) + Vec3::Y * 0.55,
        triangles: 0,
    };
    let rain = g.rain();
    let base = s.local(center.floor());
    for z in -13i32..=13 {
        for x in -14i32..=14 {
            let t = base + vec3(x as f32, 0., z as f32);
            let seed = ((center.x.floor() + x as f64) * 19. + (center.y.floor() + z as f64) * 37.)
                .rem_euclid(13.) as f32;
            let road = (t.z - s.local(g.config.spawn).z).abs() < 1.5;
            let c = if road { [162, 137, 99] } else { [82, 128, 92] };
            v.quad(
                t,
                Vec3::X * 0.501,
                Vec3::Z * 0.501,
                shade(c, (0.94 + seed * 0.008) * if rain { 0.73 } else { 1. }),
            );
            if road && seed < 8. {
                v.block(
                    t + vec3(-0.4 + seed * 0.1, 0.006, 0.3),
                    vec3(0.14 + seed * 0.04, 0.015, 0.07),
                    shade(c, 0.82),
                );
            }
            if !road && seed < 6. {
                v.beam(t, t + vec3(-0.04, 0.12, 0.), 0.025, [144, 175, 86]);
            }
        }
    }
    for (key, page) in g.pages.active() {
        for p in &page.props {
            v.tag(&format!("{key}/{}", p.id));
            let pos = s.local(p.at) + Vec3::Y * p.y;
            if let Some(path) = &p.model {
                for (t, c) in &page.models[path].triangles {
                    let [a, b, c1] = t.map(|q| pos + q * p.size);
                    let n = (b - a).cross(c1 - a).normalize_or_zero();
                    let tint =
                        std::array::from_fn(|i| (c[i] as u16 * p.color[i] as u16 / 255) as u8);
                    v.tri(
                        a,
                        b,
                        c1,
                        shade(tint, 0.65 + 0.46 * n.dot(vec3(-0.5, 0.85, 0.25)).abs()),
                    );
                }
            } else {
                v.block(pos + Vec3::Y * p.size.y * 0.5, p.size, p.color);
            }
        }
    }
    for (id, o) in &g.config.objects {
        use Kind::*;
        let done = s.flags.contains(id);
        if done && matches!(o.kind, Gate | Item | Foe) {
            continue;
        }
        v.tag(id);
        let at = s.local(s.position(id, o));
        let c = o.color;
        let y = Vec3::Y;
        if !matches!(o.kind, Room | Wall | Gate) {
            v.quad(
                at + y * 0.041 + Vec3::X * 0.12,
                Vec3::X * 0.47,
                Vec3::Z * 0.28,
                [82, 72, 61],
            );
        }
        match o.kind {
            Room => {
                v.block(at + y * 0.01, vec3(o.size.x, 0.03, o.size.z), c);
            }
            Guide | Foe => {
                v.block(at + y * 0.09, vec3(0.7, 0.08, 0.55), [39, 49, 44]);
                let j = (s.tick as f32 * 0.07).sin() * 0.025;
                for side in [-1., 1.] {
                    v.block(
                        at + vec3(0.16 * side, 0.32, 0.),
                        vec3(0.21, 0.56, 0.23),
                        [49, 43, 43],
                    );
                    v.block(
                        at + vec3(0.38 * side, 1.01 + j, 0.),
                        vec3(0.14, 0.5, 0.21),
                        shade(c, 0.81),
                    );
                    v.block(
                        at + vec3(0.38 * side, 0.76 + j, 0.),
                        vec3(0.15, 0.15, 0.18),
                        [213, 151, 98],
                    );
                }
                v.block(at + y * (0.9 + j), vec3(0.58, 0.88, 0.4), c);
                v.block(at + y * (0.8 + j), vec3(0.61, 0.09, 0.43), [77, 40, 24]);
                v.block(at + y * (1.29 + j), vec3(0.57, 0.12, 0.46), [239, 169, 63]);
                v.block(at + y * (1.48 + j), Vec3::splat(0.43), [221, 160, 99]);
                v.block(at + y * (1.74 + j), vec3(0.64, 0.14, 0.59), shade(c, 0.72));
                for k in [-1., 1.] {
                    v.block(
                        at + vec3(k * 0.088, 1.5 + j, 0.22),
                        vec3(0.045, 0.059, 0.02),
                        [38, 38, 42],
                    );
                }
                if !done {
                    v.block(at + y * (2.06 + j), Vec3::splat(0.16), [255, 228, 115]);
                }
            }
            Crate => v.block(s.props.get(id).map_or(at + y * 0.3, |p| p.at), o.size, c),
            Item => v.block(
                at + y * (0.76 + 0.11 * (s.tick as f32 * 0.1).sin()),
                o.size,
                c,
            ),
            _ => {
                v.block(at + y * o.size.y * 0.5, o.size, c);
                v.block(
                    at + y * o.size.y,
                    vec3(o.size.x + 0.06, 0.095, o.size.z + 0.06),
                    shade(c, 1.18),
                );
                if o.kind == Wall {
                    let n = (o.size.x * 1.6) as i32;
                    for i in 0..n {
                        let p = at + vec3(((i as f32 + 0.5) / n as f32 - 0.5) * o.size.x, 0., 0.);
                        v.block(
                            p + y * o.size.y * 0.5,
                            vec3(
                                o.size.x / n as f32 - 0.022,
                                o.size.y * 0.96,
                                o.size.z + 0.02,
                            ),
                            shade(c, 1. + (i % 3) as f32 * 0.055),
                        );
                    }
                }
                if o.kind == Beacon {
                    for h in [0.12, 0.84] {
                        v.block(at + y * h, vec3(0.98, 0.16, 0.98), [84, 76, 67]);
                    }
                }
                if o.kind == Beacon && done {
                    for n in 0..16 {
                        let t = (s.tick + n * 17) as f32 * 0.04;
                        v.block(
                            at + vec3(t.cos() * 0.4, 1. + t.rem_euclid(2.), t.sin() * 0.4),
                            Vec3::splat(0.095),
                            [255, 217, 64],
                        );
                    }
                }
            }
        }
    }
    v.tag("player");
    let body = &s.body;
    let j = &body.joints;
    v.quad(
        s.local(s.at) + vec3(0.09, 0.041, 0.),
        Vec3::X * 0.36,
        Vec3::Z * 0.22,
        [80, 69, 60],
    );
    for (a, b) in LINKS {
        v.beam(
            j[a],
            j[b],
            if a == 0 { 0.2 } else { 0.085 },
            if b > 8 { [213, 131, 71] } else { [33, 42, 58] },
        );
    }
    v.block(j[1] - Vec3::Y * 0.12, vec3(0.39, 0.44, 0.31), [208, 86, 36]);
    v.block(j[2], Vec3::splat(0.34), [235, 184, 129]);
    v.block(j[2] + Vec3::Y * 0.14, vec3(0.46, 0.17, 0.46), [55, 42, 50]);
    let p = &body.cape.points;
    for i in 3..p.len() {
        if i % 3 != 0 {
            let c = if i % 3 == 1 {
                [181, 46, 37]
            } else {
                [227, 66, 37]
            };
            v.tri(p[i], p[i - 1], p[i - 3], c);
            v.tri(p[i - 3], p[i - 1], p[i - 4], c);
        }
    }
    for pair in body.hair.points.windows(2) {
        v.beam(pair[0], pair[1], 0.038, [74, 39, 35]);
    }
    if s.attack > s.tick {
        v.beam(
            j[14],
            j[14] + vec3(0.82, 0.5, -0.15),
            0.065,
            [255, 243, 141],
        );
    }
    if rain {
        for n in 0..195 {
            let x = (n * 71 + s.tick as usize * 3) % 796;
            let y = (n * 257 + s.tick as usize * 9) % 442;
            for k in 0..6 {
                v.pixels[(y + k) * W + x + k / 2] = 0x88acae;
            }
        }
    }
    let ivory = [249, 230, 178];
    if cam.target.is_none() {
        v.pixels[..W * 32].fill(0x152335);
        v.pixels[W * (H - 42)..].fill(0x152335);
        v.label(14, 9, &g.config.title, ivory, 2);
        v.label(
            465,
            12,
            &format!(
                "HP {}   {}   {}",
                s.hp,
                g.room().unwrap_or(if rain { "RAIN" } else { "CLEAR" }),
                if s.flags.contains(&g.config.finish) {
                    "COMPLETE"
                } else {
                    "TRAVELLING"
                }
            ),
            [147, 218, 197],
            1,
        );
        let next = g.nearest().map(|n| format!("E   {n}")).unwrap_or_default();
        v.label(
            14,
            H - 35,
            if s.message.is_empty() {
                &next
            } else {
                &s.message
            },
            ivory,
            2,
        );
        v.label(14,H-14,"WASD  Move     E  Interact / Strike     Q & Z  Orbit     F5  Save     F9  Load     R  Restart",[176,192,201],1);
    }
    Ok(v)
}
