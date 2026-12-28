//! Walk within reach of every floating beacon to light the terrace.
use glam::{Mat4, Quat, Vec3, vec3};
use gw_assets::primitive::Shapes;
use gw_web::{Frame, Game, Input, Light, Mesh, Scene, Surface};

const SPOTS: [Vec3; 3] = [vec3(0., 1.3, 1.), vec3(3., 1.3, 1.), vec3(3., 1.3, -3.)];
const START: Vec3 = vec3(0., 1.55, 5.);
pub struct Beacons {
    floor: Mesh,
    brass: Mesh,
    gem: Mesh,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    lit: [bool; SPOTS.len()],
}

impl Game for Beacons {
    const TITLE: &'static str = "__NAME__";
    const FINISH: &'static str = "Terrace alight";

    fn load(scene: &mut Scene) -> Result<Self, String> {
        let (mut stone, mut metal, mut glass) = (vec![], vec![], vec![]);
        let gold = [0.87, 0.39, 0.085];
        let blue = [0.065, 0.113, 0.169];
        for i in -6..6 {
            for j in -6..6 {
                let center = vec3(i as f32 + 0.5, -0.1, j as f32 + 0.5);
                Shapes(&mut stone).block(center, vec3(0.996, 0.2, 0.996), blue);
            }
            for q in 0..4 {
                let turn = Quat::from_rotation_y(q as f32 * std::f32::consts::FRAC_PI_2);
                let at = turn * vec3(i as f32 + 0.5, 0., -6.);
                let h = if i % 3 == 0 { 5. } else { 0.6 };
                Shapes(&mut stone).block(at + Vec3::Y * h * 0.5, vec3(1., h, 1.), blue);
                Shapes(&mut metal).block(at + Vec3::Y * h, vec3(1., 0.08, 1.), gold);
            }
        }
        for center in SPOTS {
            Shapes(&mut metal).turn(
                center.with_y(0.),
                32,
                &[(0.67, 0.), (0.62, 0.06), (0.57, 0.)],
                gold,
            );
        }
        Shapes(&mut glass).turn(
            Vec3::ZERO,
            6,
            &[(0., -0.52), (0.26, 0.08), (0., 0.52)],
            [0.05, 1.5, 2.6],
        );
        Ok(Self {
            floor: scene.mesh(&stone, Surface::Stone)?,
            brass: scene.mesh(&metal, Surface::Metal)?,
            gem: scene.mesh(&glass, Surface::Glow)?,
            eye: START,
            yaw: 0.,
            pitch: 0.,
            lit: [false; SPOTS.len()],
        })
    }

    fn update(&mut self, input: Input, f: &mut Frame) {
        if input.restart {
            self.eye = START;
            self.yaw = 0.;
            self.pitch = 0.;
            self.lit.fill(false);
        }
        self.yaw += input.look.x;
        self.pitch = (self.pitch + input.look.y).clamp(-1.35, 1.35);
        let turn = Quat::from_rotation_y(-self.yaw);
        let axis = input.motion.clamp_length_max(1.);
        let speed = if input.sprint { 5. } else { 3. };
        self.eye += turn * vec3(axis.x, 0., axis.y) * speed * input.dt;
        self.eye = self.eye.clamp(Vec3::splat(-5.2), Vec3::splat(5.2));
        f.eye = self.eye;
        f.forward = turn * Quat::from_rotation_x(self.pitch) * Vec3::NEG_Z;
        f.mirror = Some(0.);
        f.draw(self.floor, Mat4::IDENTITY);
        f.draw(self.brass, Mat4::IDENTITY);
        for (i, at) in SPOTS.into_iter().enumerate() {
            if !self.lit[i] && self.eye.distance(at) < 0.85 {
                self.lit[i] = true;
                f.bursts.push(at);
            }
            let color = if self.lit[i] {
                vec3(7., 3., 0.6)
            } else {
                let position = at + Vec3::Y * (0.12 * (input.time * 2. + i as f32).sin());
                f.draw(
                    self.gem,
                    Mat4::from_rotation_translation(Quat::from_rotation_y(input.time), position),
                );
                f.motes.push(position);
                vec3(0.2, 4., 7.)
            };
            f.lights.push(Light {
                at,
                range: 6.,
                color,
            });
        }
        f.progress = self.lit.to_vec();
        f.complete = self.lit.iter().all(|on| *on);
        let count = self.lit.iter().filter(|on| **on).count();
        f.task = "Light the beacons".into();
        if let Some(next) = self.lit.iter().position(|lit| !lit) {
            let local = turn.inverse() * (SPOTS[next] - self.eye);
            if local.z > 0. || local.x.abs() > -0.4 * local.z {
                f.task = if local.x > 0. {
                    "Turn right →"
                } else {
                    "← Turn left"
                }
                .into();
            }
        }
        f.detail = serde_json::json!({"lit":count,"complete":f.complete});
    }
}
gw_web::export!(Beacons);
