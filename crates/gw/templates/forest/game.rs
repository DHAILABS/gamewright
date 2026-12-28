//! All game rules run at 60 Hz. No window, GPU or external game is needed.
use anyhow::{Error, Result, ensure};
use glam::{Vec2, Vec3, vec3};
use gw_physics::{Body, Character, JumpBuffer, Mode, Shape, Walker, World};
use serde_json::{Value, json};

#[derive(Default, Clone, Copy)]
pub struct Command {
    pub movement: Vec2,
    pub jump: bool,
    pub cast: bool,
    pub element: Option<u8>,
}
#[derive(Clone, Copy)]
pub struct Cast {
    pub from: Vec3,
    pub to: Vec3,
    pub element: u8,
    pub remaining: u32,
    pub unlock: bool,
}
pub struct Game {
    pub world: World,
    pub actor: Character,
    pub velocity: Vec2,
    pub facing: f32,
    pub feet: [Option<gw_physics::FootContact>; 2],
    pub ticks: u64,
    pub stage: u8,
    pub spell: u8,
    pub bridge: bool,
    pub carried: bool,
    pub cast: Option<Cast>,
    jump: JumpBuffer,
    pub walk: f32,
}
pub const TARGETS: [Vec3; 3] = [
    vec3(0., 1.15, 7.),
    vec3(0., 1.45, -7.6),
    vec3(0., 2.1, -16.4),
];
pub fn bridge_y(t: u64) -> f32 {
    0.22 + 0.095 * (t as f32 / 32.).sin()
}
pub fn solid(id: &str, position: [f32; 3], size: [f32; 3]) -> Body {
    Body {
        id: id.into(),
        position,
        shape: Shape::Box { size },
        layers: Default::default(),
        mode: Mode::Fixed,
        velocity: [0.; 3],
        roll_deg: 0.,
        yaw_deg: 0.,
        sensor: false,
        restitution: 0.,
        continuous: false,
    }
}
impl Game {
    pub fn new() -> Result<Self> {
        let mut world = World::default();
        let mut lift = solid("bridge", [0., bridge_y(0) - 0.15, 0.], [3.4, 0.3, 6.]);
        lift.mode = Mode::Platform;
        for item in [
            solid("bank", [0., -0.5, 11.], [22., 1., 16.]),
            solid("crypt", [0., -0.5, -11.], [22., 1., 16.]),
            solid("step_s", [0., 0.06, 3.5], [3.4, 0.12, 1.]),
            solid("step_n", [0., 0.06, -3.5], [3.4, 0.12, 1.]),
            solid("west", [-6.4, 1., 0.], [0.5, 5., 39.]),
            solid("east", [6.4, 1., 0.], [0.5, 5., 39.]),
            solid("back", [0., 1., 18.], [14., 5., 0.4]),
            solid("end", [0., 1., -18.], [14., 5., 0.4]),
            solid("briar", [0., 1.5, 7.], [13., 3., 0.5]),
            solid("ice", [0., 2., -7.6], [13., 4., 0.7]),
            solid("bell", [0., 0.7, -16.4], [1.6, 1.4, 1.6]),
            lift,
        ] {
            world.insert(&item).map_err(Error::msg)?;
        }
        for side in [-1., 1.] {
            for (n, z, x, w, d) in [
                ("rail", 0., 1.63, 0.18, 6.),
                ("wall", -13., 3.5, 0.5, 11.),
                ("arch", -7.6, 4., 4.4, 1.),
                ("pillar", 7., 4., 4.4, 0.8),
            ] {
                let h = if n == "rail" { 1.25 } else { 6. };
                world
                    .insert(&solid(
                        &format!("{n}{side}"),
                        [x * side, h / 2., z],
                        [w, h, d],
                    ))
                    .map_err(Error::msg)?;
            }
        }
        let actor = Character::new(
            &mut world,
            Walker {
                radius: 0.27,
                height: 1.6,
                step_height: 0.31,
                max_slope_deg: 46.,
                layers: Default::default(),
            },
            [0., 0.005, 14.],
        )
        .map_err(Error::msg)?;
        Ok(Self {
            world,
            actor,
            velocity: Vec2::ZERO,
            facing: 0.,
            feet: [None, None],
            ticks: 0,
            stage: 0,
            spell: 1,
            bridge: false,
            carried: false,
            cast: None,
            jump: Default::default(),
            walk: 0.,
        })
    }
    pub fn position(&self) -> Vec3 {
        self.actor.feet().into()
    }
    pub fn target(&self) -> Vec3 {
        TARGETS[self.stage.min(2) as usize]
    }
    pub fn close(&self) -> bool {
        self.position().distance(self.target()) < if self.stage == 2 { 3.8 } else { 5.5 }
    }
    pub fn action(&self) -> &'static str {
        match (self.stage, self.close(), self.spell) {
            (0, false, _) => "Approach the thorn gate",
            (0, true, 1) => "E   Burn the thorns",
            (0, true, _) => "1   Select ember",
            (1, false, _) => "Follow the fox across the bridge",
            (1, true, 2) => "E   Freeze the seal",
            (1, true, _) => "2   Select frost",
            (2, false, _) => "Enter the crypt",
            (2, true, _) => "E   Ring the hollow bell",
            _ => "Dawn returns     R   Play again",
        }
    }
    pub fn state(&self) -> Value {
        json!({"ticks":self.ticks,"stage":self.stage,"complete":self.stage==3,"bridge":self.bridge,"carried":self.carried,"grounded":self.actor.grounded(),"position":(self.position()*1000.).round().as_ivec3().to_array(),"spell":self.spell})
    }
    pub fn step(&mut self, c: Command) -> Result<()> {
        ensure!(
            c.movement.is_finite() && matches!(c.element, None | Some(1 | 2)),
            "invalid input"
        );
        self.ticks += 1;
        if let Some(element) = c.element {
            self.spell = element
        }
        if let Some(cast) = &mut self.cast {
            cast.remaining -= 1;
            if cast.remaining == 0 {
                if cast.unlock {
                    if self.stage < 2 {
                        self.world.remove(["briar", "ice"][self.stage as usize]);
                    }
                    self.stage += 1;
                    if self.stage == 1 {
                        self.spell = 2;
                    }
                }
                self.cast = None;
            }
        } else if c.cast && self.stage < 3 {
            let guided = self.close();
            let from = self.position() + vec3(0.31, 1.35, 0.);
            let to = if guided {
                self.target()
            } else {
                let d = Vec2::from_angle(self.facing);
                self.position() + vec3(d.y * 3., 0.06, -d.x * 3.)
            };
            self.cast = Some(Cast {
                from,
                to,
                element: if guided && self.stage == 2 {
                    3
                } else {
                    self.spell
                },
                remaining: 45,
                unlock: guided && (self.stage == 2 || self.spell == self.stage + 1),
            });
        }
        self.world
            .move_platform("bridge", [0., bridge_y(self.ticks) - 0.15, 0.])
            .map_err(Error::msg)?;
        self.world.step();
        let aim = c.movement.clamp_length_max(1.);
        if aim != Vec2::ZERO {
            self.facing = aim.x.atan2(-aim.y);
        }
        let desired = aim * 4.;
        self.velocity += (desired - self.velocity).clamp_length_max(if self.actor.grounded() {
            0.65
        } else {
            0.2
        });
        let before = self.position();
        let f = self
            .jump
            .advance(
                &mut self.actor,
                &mut self.world,
                self.velocity.to_array(),
                c.jump,
                4.45,
            )
            .map_err(Error::msg)?;
        self.bridge = f.platform.as_deref() == Some("bridge");
        self.carried |= self.bridge && f.carried[1].abs() > 1e-5;
        let delta = self.position() - before;
        self.walk += Vec2::new(delta.x, delta.z).length() * 4.7;
        let side = Vec2::from_angle(self.facing) * 0.14;
        self.feet = self
            .actor
            .foot_contacts(&mut self.world, [(-side).to_array(), side.to_array()]);
        if self.position().y < -4. {
            *self = Self::new()?;
        }
        Ok(())
    }
}

#[test]
fn wrong_spell_stays_locked_and_restart_is_clean() -> Result<()> {
    let mut game = Game::new()?;
    for _ in 0..60 {
        game.step(Command {
            movement: Vec2::NEG_Y,
            ..Default::default()
        })?;
    }
    game.step(Command {
        cast: true,
        element: Some(2),
        ..Default::default()
    })?;
    for _ in 0..60 {
        game.step(Command::default())?;
    }
    assert_eq!(game.stage, 0);
    assert!(game.world.state("briar").is_some());
    Ok(())
}
