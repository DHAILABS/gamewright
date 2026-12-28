use anyhow::{Result, ensure};
use glam::{Quat, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_assets::blockout::Level;
use gw_scene::{Rect, move_disk};

#[derive(Clone)]
pub struct Run {
    walls: Vec<Rect>,
    spawn: Vec2,
    route: Vec<Vec2>,
    next: usize,
    ticks: u32,
    pub position: Vec2,
    pub wheels: Vec<Vec3>,
    pub taken: Vec<bool>,
    pub gate: Vec2,
    pub exit: Vec2,
    pub open: f32,
    pub won: bool,
}
const RADIUS: f32 = 0.31;
impl Run {
    pub fn new(level: &Level) -> Result<Self> {
        let points = |name: &str| {
            level
                .markers
                .iter()
                .filter(|m| m.kind == name)
                .map(|m| Vec3::from(m.position))
                .collect::<Vec<_>>()
        };
        let single = |name: &str| -> Result<Vec2> {
            let list = points(name);
            ensure!(list.len() == 1, "need exactly one {name}");
            Ok(list[0].xz())
        };
        let walls = level
            .solids
            .iter()
            .filter(|s| s.max[1] > 0. && s.min[1] < 1.83)
            .map(|s| {
                let (lo, hi) = (Vec3::from(s.min).xz(), Vec3::from(s.max).xz());
                Rect {
                    center: (lo + hi) * 0.5,
                    half: (hi - lo) * 0.5,
                    axis: Vec2::X,
                }
            })
            .collect::<Vec<_>>();
        let spawn = single("spawn")?;
        let wheels = points("wheel");
        ensure!(!wheels.is_empty(), "missing wheels");
        let gate = single("gate")?;
        let exit = single("exit")?;
        let route = level
            .markers
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "waypoint" | "wheel" | "exit"))
            .map(|m| Vec3::from(m.position).xz())
            .collect::<Vec<_>>();
        for p in route.iter().chain([&spawn]) {
            ensure!(
                walls.iter().all(|w| !w.touches(*p, RADIUS)),
                "blocked route at {p}"
            );
        }
        Ok(Self {
            walls,
            spawn,
            route,
            next: 0,
            ticks: 0,
            position: spawn,
            taken: vec![false; wheels.len()],
            wheels,
            gate,
            exit,
            open: 0.,
            won: false,
        })
    }
    pub fn reset(&mut self) {
        self.position = self.spawn;
        self.next = 0;
        self.ticks = 0;
        self.taken.fill(false);
        self.open = 0.;
        self.won = false;
    }
    pub fn step(&mut self, delta: Vec2, dt: f32) {
        let gate = Rect {
            center: self.gate,
            axis: Vec2::X,
            half: vec2(1.75, 0.18),
        };
        let blocks = self
            .walls
            .iter()
            .copied()
            .chain((self.open * 4.6 < 1.83).then_some(gate));
        self.position = move_disk(self.position, delta, RADIUS, blocks);
        for (p, taken) in self.wheels.iter().zip(&mut self.taken) {
            *taken |= p.xz().distance(self.position) < 0.91;
        }
        if self.taken.iter().all(|&v| v) {
            self.open = (self.open + dt * 0.76).min(1.);
        }
        self.won |= self.open >= 1. && self.position.distance(self.exit) < 1.1;
    }
    pub fn automatic(&mut self, time: f32) {
        // The scripted walk follows waypoints through the live sweep solver.
        let until = (time.min(40.) * 60.).round() as u32;
        while self.ticks < until {
            self.ticks += 1;
            let dest = self.route.get(self.next).copied().unwrap_or(self.exit);
            let delta = if self.ticks <= 60 {
                Vec2::ZERO
            } else {
                (dest - self.position).clamp_length_max(1.75 / 60.)
            };
            self.step(delta, 1. / 60.);
            if self.next < self.route.len() && self.position.distance(dest) < 0.02 {
                self.next += 1;
            }
        }
    }
    pub fn watch(&mut self, t: f32, dt: f32, yaw: &mut f32) -> Vec3 {
        self.automatic(t);
        let x = self
            .wheels
            .iter()
            .zip(&self.taken)
            .find(|(_, taken)| !**taken)
            .map_or(0., |(p, _)| p.x);
        let goal = if self.won {
            0.
        } else {
            ((x - self.position.x) * 0.29).clamp(-0.58, 0.58)
        };
        *yaw += (goal - *yaw) * (1. - (-dt * 3.2).exp());
        Quat::from_rotation_y(-*yaw) * vec3(0., 0.026 * (t * 0.8).cos(), -1.).normalize()
    }
    pub fn walk(&mut self, motion: Vec2, yaw: f32, pitch: f32, sprint: bool, dt: f32) -> Vec3 {
        let q = Quat::from_rotation_y(-yaw);
        let v = q * vec3(motion.x, 0., motion.y).clamp_length_max(1.);
        let speed = if sprint { 5.5 } else { 3.1 };
        self.step(vec2(v.x, v.z) * dt * speed, dt);
        q * Quat::from_rotation_x(pitch) * Vec3::NEG_Z
    }
    pub fn eye(&self) -> Vec3 {
        vec3(self.position.x, 1.59, self.position.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sweep_closed_gate_and_finish_at_different_rates() -> Result<()> {
        let lvl = super::super::level()?;
        let mut run = Run::new(&lvl)?;
        run.step(vec2(0., -60.), 0.05);
        assert!((run.position.y - run.gate.y - 0.49).abs() < 0.002);
        assert!(!run.won);
        run.reset();
        let mut other = run.clone();
        for i in 0..=540 {
            run.automatic(i as f32 / 30.);
            assert!(
                run.walls
                    .iter()
                    .all(|w| !w.touches(run.position, RADIUS - 0.001))
            );
        }
        other.automatic(18.);
        assert!(run.won && other.won);
        assert_eq!(other.position, run.position);
        assert_eq!(run.taken, [true, true, true]);
        run.reset();
        assert!(run.taken.iter().all(|&v| !v) && !run.won && run.open == 0.);
        Ok(())
    }
}
