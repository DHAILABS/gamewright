//! Fixed-step road vehicles and displacement samples. Apply once before World::step.
use super::*;
use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};

/// Y up, local forward -Z. Wheel centres follow the solver's suspension rays.
pub struct Vehicle {
    chassis: String,
    track: f32,
    wheelbase: f32,
    front_drive: f32,
    front_brake: f32,
    controller: DynamicRayCastVehicleController,
}
#[derive(Clone, Copy, Default)]
pub struct Drive {
    /// Total force, in newtons.
    pub thrust: f32,
    /// Maximum braking force across all wheels.
    pub brake: f32,
    /// Front wheel steering angle in radians.
    pub steer: f32,
}
impl Vehicle {
    pub fn new(
        world: &World,
        id: &str,
        track: f32,
        wheelbase: f32,
        radius: f32,
        travel: f32,
    ) -> Result<Self, &'static str> {
        if ![track, wheelbase, radius, travel].into_iter().all(positive) {
            return Err("invalid wheel dimensions");
        }
        let handle = *world.names.get(id).ok_or("unknown chassis")?;
        if !world.sim.bodies[handle].is_dynamic() {
            return Err("expected dynamic chassis");
        }
        let mut c = DynamicRayCastVehicleController::new(handle);
        c.index_forward_axis = 2;
        let tuning = WheelTuning {
            suspension_stiffness: 42.,
            suspension_compression: 5.,
            suspension_damping: 6.,
            max_suspension_travel: travel,
            ..Default::default()
        };
        for z in [-0.5, 0.5] {
            for x in [-0.5, 0.5] {
                c.add_wheel(
                    Vector::new(track * x, 0., wheelbase * z),
                    -Vector::Y,
                    Vector::X,
                    travel,
                    radius,
                    &tuning,
                );
            }
        }
        Ok(Self {
            chassis: id.into(),
            track,
            wheelbase,
            front_drive: 0.5,
            front_brake: 0.5,
            controller: c,
        })
    }
    /// Order is front left, front right, rear left, rear right.
    pub fn wheels(&self) -> impl Iterator<Item = ([f32; 3], bool)> + '_ {
        self.controller
            .wheels()
            .iter()
            .map(|w| (w.center().to_array(), w.raycast_info().is_in_contact))
    }
    /// Supply the fractions of engine and braking force on the front axle.
    /// Defaults to equal distribution, 0 sends all force to the rear wheels.
    pub fn bias(&mut self, drive: f32, brake: f32) -> Result<(), &'static str> {
        if !(0.0..=1.).contains(&drive) || !(0.0..=1.).contains(&brake) {
            return Err("invalid axle bias");
        }
        self.front_drive = drive;
        self.front_brake = brake;
        Ok(())
    }
    /// Ackermann angles in wheel order. The requested centre angle is
    /// limited before the turning circle reaches the inside front wheel.
    pub fn steering(&self, centre: f32) -> Option<[f32; 2]> {
        if !(-1.5..=1.5).contains(&centre) {
            return None;
        }
        if centre.abs() < 1e-6 {
            return Some([centre; 2]);
        }
        let half = self.track * 0.5;
        let r = (self.wheelbase / centre.abs().tan()).max(half + self.wheelbase / 1.5_f32.tan());
        let inside = self.wheelbase.atan2(r - half);
        let outside = self.wheelbase.atan2(r + half);
        Some(if centre > 0. {
            [inside, outside]
        } else {
            [-outside, -inside]
        })
    }
    pub fn drive(
        &mut self,
        world: &mut World,
        input: Drive,
        layers: Layers,
    ) -> Result<(), &'static str> {
        self.solve(world, input, layers, None)
    }
    /// Tyre-ground friction per wheel and stabiliser rate in N/m. Limit torque
    /// to the previous suspension load, then correct roll with an impulse couple.
    pub fn drive_surface(
        &mut self,
        world: &mut World,
        input: Drive,
        layers: Layers,
        grip: [f32; 4],
        anti_roll: f32,
    ) -> Result<(), &'static str> {
        if grip
            .into_iter()
            .chain([anti_roll])
            .any(|x| !x.is_finite() || x < 0.)
        {
            return Err("invalid contact parameters");
        }
        self.solve(world, input, layers, Some((grip, anti_roll)))
    }
    fn solve(
        &mut self,
        world: &mut World,
        input: Drive,
        layers: Layers,
        surface: Option<([f32; 4], f32)>,
    ) -> Result<(), &'static str> {
        let steering = self.steering(input.steer).ok_or("invalid drive input")?;
        let c = &mut self.controller;
        if world.names.get(&self.chassis) != Some(&c.chassis) {
            return Err("stale vehicle chassis");
        }
        if !input.thrust.is_finite() || !input.brake.is_finite() || input.brake < 0. {
            return Err("invalid drive input");
        }
        let sim = &mut world.sim;
        for (i, w) in c.wheels_mut().iter_mut().enumerate() {
            let fraction = |front: f32| {
                if i < 2 {
                    front * 0.5
                } else {
                    (1. - front) * 0.5
                }
            };
            w.engine_force = input.thrust * fraction(self.front_drive);
            w.brake = input.brake * DT * fraction(self.front_brake);
            let base = WheelTuning::default();
            w.friction_slip = base.friction_slip;
            w.side_friction_stiffness = base.side_friction_stiffness;
            if let Some((grip, _)) = surface {
                let limit = w.wheel_suspension_force.max(0.) * grip[i];
                w.engine_force = w.engine_force.clamp(-limit, limit);
                w.brake = w.brake.min(limit * DT);
                w.friction_slip *= grip[i];
                w.side_friction_stiffness *= grip[i].min(1.);
            }
            w.steering = steering.get(i).copied().unwrap_or(0.);
        }
        if input.thrust != 0. {
            sim.bodies[c.chassis].wake_up(true)
        }
        let query = sim.broad_phase.as_query_pipeline_mut(
            sim.narrow_phase.query_dispatcher(),
            &mut sim.bodies,
            &mut sim.colliders,
            layers.solids().exclude_rigid_body(c.chassis),
        );
        c.update_vehicle(DT, query);
        if let Some((_, rate)) = surface {
            let b = &mut sim.bodies[c.chassis];
            for pair in c.wheels().chunks_exact(2) {
                let (l, r) = (&pair[0], &pair[1]);
                if l.raycast_info().is_in_contact && r.raycast_info().is_in_contact {
                    let delta =
                        r.raycast_info().suspension_length - l.raycast_info().suspension_length;
                    let cap = l
                        .wheel_suspension_force
                        .min(r.wheel_suspension_force)
                        .max(0.);
                    let j = (*b.rotation() * Vector::Y) * ((delta * rate).clamp(-cap, cap) * DT);
                    b.apply_impulse_at_point(j, l.center(), true);
                    b.apply_impulse_at_point(-j, r.center(), true);
                }
            }
        }
        Ok(())
    }
}
/// A vertical displacement column in body-local coordinates. Multiple
/// columns at the sides of a hull generate independent righting torques.
#[derive(Clone, Copy)]
pub struct Pontoon {
    pub center: [f32; 3],
    pub height: f32,
    pub volume: f32,
}
impl World {
    /// Return displaced cubic metres. Density is in kg/m³, drag in 1/s.
    pub fn buoyancy(
        &mut self,
        id: &str,
        columns: &[Pontoon],
        level: f32,
        density: f32,
        drag: f32,
    ) -> Result<f32, &'static str> {
        if !level.is_finite() {
            return Err("invalid water level");
        }
        self.buoyancy_field(id, columns, density, drag, |_| Some((level, [0.; 3])))
    }
    /// Return surface height and current at each world-space column. None means dry.
    pub fn buoyancy_field(
        &mut self,
        id: &str,
        columns: &[Pontoon],
        density: f32,
        drag: f32,
        mut sample: impl FnMut([f32; 3]) -> Option<(f32, [f32; 3])>,
    ) -> Result<f32, &'static str> {
        if !positive(density)
            || !drag.is_finite()
            || drag < 0.
            || columns.is_empty()
            || columns.iter().any(|p| {
                !positive(p.volume)
                    || !positive(p.height)
                    || !Vector::from_array(p.center).is_finite()
            })
        {
            return Err("invalid water or hull");
        }
        let body = &mut self.sim.bodies[*self.names.get(id).ok_or("unknown hull")?];
        if !body.is_dynamic() {
            return Err("expected dynamic hull");
        }
        let mut displaced = 0.;
        let mut impulses = Vec::with_capacity(columns.len());
        for p in columns {
            let at = *body.position() * Vector::from_array(p.center);
            let Some((level, current)) = sample(at.to_array()) else {
                continue;
            };
            let current = Vector::from_array(current);
            if !level.is_finite() || !current.is_finite() {
                return Err("invalid flow sample");
            }
            let volume = p.volume * ((level - at.y) / p.height + 0.5).clamp(0., 1.);
            if volume > 0. {
                // The impulse precedes gravity, which Rapier integrates over N substeps.
                // Evaluate drag at the mean substep velocity of a floating body.
                let n = self.sim.integration_parameters.num_solver_iterations.max(1) as f32;
                let gravity = -self.sim.gravity;
                let relative =
                    body.velocity_at_point(at) - current + gravity * (DT * (n - 1.) / (2. * n));
                let impulse = (gravity - relative * drag) * (density * volume * DT);
                displaced += volume;
                if !impulse.is_finite() || !displaced.is_finite() {
                    return Err("water force overflow");
                }
                impulses.push((impulse, at));
            }
        }
        for (j, p) in impulses {
            body.apply_impulse_at_point(j, p, true)
        }
        Ok(displaced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block(id: &str, size: [f32; 3], y: f32) -> Body {
        Body {
            id: id.into(),
            shape: Shape::Box { size },
            position: [0., y, 0.],
            mode: Mode::Dynamic,
            layers: Default::default(),
            velocity: [0.; 3],
            yaw_deg: 0.,
            roll_deg: 0.,
            restitution: 0.,
            continuous: true,
            sensor: false,
        }
    }
    #[test]
    fn traction_follows_contact() {
        let run = |grip| {
            let mut w = World::default();
            w.insert(&Body {
                mode: Mode::Fixed,
                ..block("road", [80., 1., 80.], -0.5)
            })
            .unwrap();
            w.insert(&block("car", [1.7, 0.5, 3.], 0.8)).unwrap();
            let mut car = Vehicle::new(&w, "car", 1.4, 2.1, 0.36, 0.4).unwrap();
            for _ in 0..160 {
                car.drive_surface(
                    &mut w,
                    Drive {
                        thrust: 20.,
                        ..Default::default()
                    },
                    Layers::default(),
                    [grip; 4],
                    6.,
                )
                .unwrap();
                w.step();
            }
            w.state("car").unwrap().position[2].abs()
        };
        assert!(run(1.) > run(0.02) + 0.5);
    }
    #[test]
    fn steering_angles_share_a_centre_and_the_car_turns() {
        let mut w = World::default();
        w.insert(&Body {
            mode: Mode::Fixed,
            ..block("road", [80., 1., 80.], -0.5)
        })
        .unwrap();
        w.insert(&block("car", [1.7, 0.5, 3.], 0.8)).unwrap();
        let mut car = Vehicle::new(&w, "car", 1.4, 2.1, 0.36, 0.4).unwrap();
        assert!(car.bias(f32::NAN, 0.).is_err());
        car.bias(0., 0.7).unwrap();
        let [a, b] = car.steering(0.42).unwrap();
        assert_eq!(car.steering(-0.42), Some([-b, -a]));
        assert!((2.1 / b.tan() - 2.1 / a.tan() - 1.4).abs() < 1e-4);
        for i in 0..220 {
            let input = if i < 60 {
                Drive::default()
            } else {
                Drive {
                    thrust: 5.,
                    brake: 0.,
                    steer: 0.42,
                }
            };
            car.drive(&mut w, input, Layers::default()).unwrap();
            w.step();
        }
        let state = w.state("car").unwrap();
        assert!(state.position[0].abs() > 0.35, "{state:?}");
        assert!(car.wheels().all(|(_, g)| g));
    }
    #[test]
    fn suspension_drives_and_rejects_replaced_chassis() {
        let mut w = World::default();
        w.insert(&Body {
            mode: Mode::Fixed,
            ..block("road", [50., 1., 100.], -0.5)
        })
        .unwrap();
        let b = block("car", [1.7, 0.5, 3.], 0.8);
        w.insert(&b).unwrap();
        let mut car = Vehicle::new(&w, "car", 1.4, 2.1, 0.36, 0.4).unwrap();
        for i in 0..180 {
            car.drive(
                &mut w,
                Drive {
                    thrust: if i < 60 { 0. } else { 5. },
                    ..Drive::default()
                },
                Layers::default(),
            )
            .unwrap();
            w.step();
        }
        assert!(car.wheels().all(|(_, g)| g));
        let before = w.state("car").unwrap();
        assert!(before.position[2] < -1., "{before:?}");
        for _ in 0..60 {
            car.drive(
                &mut w,
                Drive {
                    brake: 20.,
                    ..Drive::default()
                },
                Layers::default(),
            )
            .unwrap();
            w.step()
        }
        assert!(w.state("car").unwrap().velocity[2].abs() < before.velocity[2].abs());
        w.remove("car");
        w.insert(&b).unwrap();
        assert!(
            car.drive(&mut w, Drive::default(), Layers::default())
                .is_err()
        );
    }
    #[test]
    fn half_submerged_equilibrium_and_ccd() {
        let mut w = World::default();
        w.insert(&block("raft", [1.; 3], 0.3)).unwrap();
        let sample = Pontoon {
            center: [0.; 3],
            volume: 0.002,
            height: 1.,
        };
        for _ in 0..300 {
            w.buoyancy("raft", &[sample], 0., 1000., 5.).unwrap();
            w.step()
        }
        assert!(w.state("raft").unwrap().position[1].abs() < 0.01);
        w.insert(&Body {
            mode: Mode::Fixed,
            ..block("floor", [20., 0.02, 20.], -2.)
        })
        .unwrap();
        w.insert(&Body {
            velocity: [0., -340., 0.],
            position: [3., 0., 0.],
            ..block("cargo", [0.1; 3], 0.)
        })
        .unwrap();
        for _ in 0..3 {
            w.step()
        }
        assert!(w.state("cargo").unwrap().position[1] > -2.);
    }
}
