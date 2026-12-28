//! Fixed-tick capsule with gravity, jump and moving support.
use super::*;

#[derive(Debug, Serialize)]
pub struct CharacterFrame {
    pub movement: Movement,
    pub vertical_speed: f32,
    pub platform: Option<String>,
    pub carried: [f32; 3],
    /// The support moved farther than the capsule could safely travel.
    pub carry_blocked: bool,
    /// Solids penetrating the end pose by more than a millimetre.
    pub penetrating: Vec<String>,
}

struct Carry {
    feet: [f32; 3],
    contacts: Vec<String>,
    blocked: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct BlockedPassenger {
    pub passenger: String,
    pub contacts: Vec<String>,
}

pub struct Character {
    walker: Walker,
    feet: [f32; 3],
    vertical_speed: f32,
    grounded: bool,
    support: Option<(RigidBodyHandle, Pose)>,
    tick: u64,
}
impl Character {
    pub fn new(world: &mut World, walker: Walker, feet: [f32; 3]) -> Result<Self, &'static str> {
        Self::spawn(world, walker, feet).map(|(actor, _)| actor)
    }
    pub fn spawn(
        world: &mut World,
        walker: Walker,
        feet: [f32; 3],
    ) -> Result<(Self, CharacterFrame), &'static str> {
        let mut initial = world.walk_filtered(walker, feet, [0.; 3], 0., None)?;
        let penetrating = world.penetrating(walker, initial.feet);
        initial.grounded &= penetrating.is_empty();
        let mut actor = Self {
            walker,
            feet: initial.feet,
            vertical_speed: 0.,
            grounded: initial.grounded,
            support: None,
            tick: world.tick(),
        };
        let platform = actor.track(world);
        Ok((
            actor,
            CharacterFrame {
                movement: initial,
                vertical_speed: 0.,
                platform,
                carried: [0.; 3],
                carry_blocked: false,
                penetrating,
            },
        ))
    }
    fn track(&mut self, world: &mut World) -> Option<String> {
        self.support = None;
        if !self.grounded {
            return None;
        }
        let mut origin = self.feet;
        origin[1] += self.walker.radius + 0.05;
        let hit = world.sweep_in(
            origin,
            [0., -0.11, 0.],
            self.walker.radius,
            self.walker.layers,
        )?;
        if hit.normal[1] < self.walker.max_slope_deg.to_radians().cos() {
            return None;
        }
        let handle = *world.names.get(&hit.id)?;
        let body = &world.sim.bodies[handle];
        if !body.is_kinematic() {
            return None;
        }
        self.support = Some((handle, *body.position()));
        Some(hit.id)
    }
    fn carry(&self, world: &mut World, preview: bool) -> Result<Carry, &'static str> {
        let mut feet = self.feet;
        let mut contacts = vec![];
        let mut carry_blocked = false;
        // Carry the actual displacement once. A zero friction interval prevents
        // the controller from adding a second copy via contact velocities.
        if let Some((handle, previous)) = self.support
            && let Some(body) = world.sim.bodies.get(handle)
        {
            let pose = if preview {
                *body.next_position()
            } else {
                *body.position()
            };
            if pose != previous {
                // Keep the foot anchor in local space. Sweep the arc in
                // pieces so a post on the arc cannot be skipped by a chord.
                let origin = Vector::from_array(self.feet);
                let offset = origin - previous.translation;
                let local = previous.rotation.inverse() * offset;
                let angle = previous.rotation.angle_between(pose.rotation);
                // Sagitta <= radius * angle^2 / 8, target 2 mm error.
                let segments = (angle * (offset.length() / 0.016).sqrt()).ceil().max(1.);
                if !segments.is_finite() || segments > 256. {
                    return Err("platform rotation exceeds character sweep budget");
                }
                let mut last = origin;
                for i in 1..=segments as u32 {
                    let t = i as f32 / segments;
                    let anchor = if previous.rotation == pose.rotation {
                        origin + (pose.translation - previous.translation)
                    } else {
                        previous.translation.lerp(pose.translation, t)
                            + previous.rotation.slerp(pose.rotation, t) * local
                    };
                    let delta = anchor - last;
                    last = anchor;
                    if delta == Vector::ZERO {
                        continue;
                    }
                    let carry = world.walk_filtered(
                        self.walker,
                        feet,
                        delta.to_array(),
                        0.,
                        Some(handle),
                    )?;
                    feet = carry.feet;
                    carry_blocked |= Vector::from_array(feet).distance_squared(last) > 1e-6;
                    for id in carry.contacts {
                        if !contacts.contains(&id) {
                            contacts.push(id);
                        }
                    }
                }
            }
        }
        Ok(Carry {
            feet,
            contacts,
            blocked: carry_blocked,
        })
    }
    /// Call once after World::step. Supply X/Z velocity in m/s and a positive
    /// takeoff speed on the tick jump is pressed. Airborne jump requests expire.
    pub fn advance(
        &mut self,
        world: &mut World,
        velocity: [f32; 2],
        jump: f32,
    ) -> Result<CharacterFrame, &'static str> {
        self.advance_inner(world, velocity, jump, self.grounded)
    }
    fn advance_inner(
        &mut self,
        world: &mut World,
        velocity: [f32; 2],
        jump: f32,
        can_jump: bool,
    ) -> Result<CharacterFrame, &'static str> {
        if self.tick.checked_add(1) != Some(world.tick()) {
            return Err("expected one world step per character tick");
        }
        if !velocity.iter().all(|v| v.is_finite()) || !jump.is_finite() || jump < 0. {
            return Err("invalid character input");
        }
        let Carry {
            mut feet,
            mut contacts,
            blocked: carry_blocked,
        } = self.carry(world, false)?;
        let carried = (Vector::from_array(feet) - Vector::from_array(self.feet)).to_array();
        let mut speed = if can_jump && jump > 0. {
            jump
        } else {
            self.vertical_speed - 9.81 * DT
        };
        if velocity != [0.; 2] {
            let planar = world.walk_filtered(
                self.walker,
                feet,
                [velocity[0] * DT, 0., velocity[1] * DT],
                0.,
                None,
            )?;
            feet = planar.feet;
            contacts.extend(planar.contacts);
        }
        let mut movement =
            world.walk_filtered(self.walker, feet, [0., speed * DT, 0.], 0., None)?;
        for id in contacts {
            if !movement.contacts.contains(&id) {
                movement.contacts.push(id);
            }
        }
        if speed > 0. {
            if movement.feet[1] - feet[1] + 0.0001 < speed * DT {
                speed = 0.;
            }
            movement.grounded = false;
        } else if movement.grounded {
            speed = 0.;
        }
        // Never anchor to an embedded pose. Otherwise a descending lift
        // carries the passenger through the floor after a blocked ascent.
        let penetrating = world.penetrating(self.walker, movement.feet);
        if !penetrating.is_empty() {
            movement.grounded = false;
            speed = 0.;
        }
        self.feet = movement.feet;
        self.vertical_speed = speed;
        self.grounded = movement.grounded;
        self.tick = world.tick();
        Ok(CharacterFrame {
            movement,
            vertical_speed: speed,
            platform: self.track(world),
            carried,
            carry_blocked,
            penetrating,
        })
    }
}

impl World {
    /// Call after scheduling this platform and before step. Cancel its
    /// complete pending pose if a supplied rider cannot follow. Checks
    /// current solids, not future motion of other bodies or rider input.
    /// The first blocked rider is reported in caller order.
    pub fn protect_passengers<'a>(
        &mut self,
        id: &str,
        passengers: impl IntoIterator<Item = (&'a str, &'a Character)>,
    ) -> Result<Option<BlockedPassenger>, &'static str> {
        let handle = *self.names.get(id).ok_or("unknown platform")?;
        let body = &self.sim.bodies[handle];
        if !body.is_kinematic() {
            return Err("expected a platform");
        }
        let current = *body.position();
        if current == *body.next_position() {
            return Ok(None);
        }
        for (name, rider) in passengers {
            if rider.tick != self.tick() {
                return Err("passenger is out of step");
            }
            if rider.support.is_none_or(|(h, _)| h != handle) {
                continue;
            }
            let check = rider.carry(self, true)?;
            if check.blocked {
                self.sim.bodies[handle].set_next_kinematic_position(current);
                return Ok(Some(BlockedPassenger {
                    passenger: name.into(),
                    contacts: check.contacts,
                }));
            }
        }
        Ok(None)
    }
    fn penetrating(&mut self, walker: Walker, feet: [f32; 3]) -> Vec<String> {
        let at =
            Pose::from_translation(Vector::from_array(feet) + Vector::Y * (walker.height * 0.5));
        let capsule = Capsule::new_y(
            walker.height * 0.5 - walker.radius,
            (walker.radius - 0.001).max(walker.radius * 0.5),
        );
        let (sim, names) = self.query_world();
        let query = sim.query_pipeline_with_filter(walker.layers.solids());
        let mut hits = query
            .intersect_shape(at, &capsule)
            .filter_map(|(h, _)| names.get(&h).cloned())
            .collect::<Vec<_>>();
        hits.sort_unstable();
        hits
    }
}

/// Planar velocity driver. Yaw in radians turns local +X toward +Z.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motor {
    pub velocity: glam::Vec2,
    pub yaw: f32,
}
impl Motor {
    /// Call after World::step. A local root displacement replaces the velocity
    /// request for this tick, so the same motion cannot be applied twice.
    pub fn drive(
        &mut self,
        actor: &mut Character,
        world: &mut World,
        desired: glam::Vec2,
        acceleration: f32,
        turn_speed: f32,
        root: Option<glam::Vec2>,
        jump: f32,
    ) -> Result<CharacterFrame, &'static str> {
        if !self.velocity.is_finite()
            || !self.yaw.is_finite()
            || !desired.is_finite()
            || !acceleration.is_finite()
            || acceleration < 0.
            || !turn_speed.is_finite()
            || turn_speed < 0.
            || root.is_some_and(|p| !p.is_finite())
        {
            return Err("invalid motor input");
        }
        let mut yaw = self.yaw;
        if desired.length_squared() > 1e-8 {
            let diff = glam::Vec2::from_angle(yaw).angle_to(desired);
            yaw += diff.clamp(-turn_speed * DT, turn_speed * DT);
        }
        let v = match root {
            Some(delta) => glam::Vec2::from_angle(yaw).rotate(delta) / DT,
            None => self.velocity + (desired - self.velocity).clamp_length_max(acceleration * DT),
        };
        let start = actor.feet;
        let state = actor.advance(world, v.to_array(), jump)?;
        let travel = glam::Vec3::from(state.movement.feet)
            - glam::Vec3::from(start)
            - glam::Vec3::from(state.carried);
        self.velocity = glam::Vec2::new(travel.x, travel.z) / DT;
        self.yaw = yaw;
        Ok(state)
    }
}

/// Contact for IK, footprints or a footstep sound, sampled in world space.
#[derive(Debug, Serialize)]
pub struct FootContact {
    pub body: String,
    pub point: [f32; 3],
    pub normal: [f32; 3],
}
impl Character {
    pub fn feet(&self) -> [f32; 3] {
        self.feet
    }
    pub fn grounded(&self) -> bool {
        self.grounded
    }
    /// Supply world-space offsets in X/Z from the capsule axis. The probe
    /// cannot plant in mid-air, on sensors or on a wall above the slope limit.
    pub fn foot_contacts<const N: usize>(
        &self,
        world: &mut World,
        offsets: [[f32; 2]; N],
    ) -> [Option<FootContact>; N] {
        let reach = self.walker.step_height + 0.06;
        let [x, y, z] = self.feet;
        offsets.map(|[dx, dz]| {
            if !self.grounded {
                return None;
            }
            let h = world.ray(
                [x + dx, y + reach, z + dz],
                [0., -2. * reach, 0.],
                self.walker.layers,
            )?;
            (h.fraction > 0. && h.normal[1] >= self.walker.max_slope_deg.to_radians().cos()).then(
                || FootContact {
                    body: h.id,
                    point: [x + dx, y + reach - 2. * reach * h.fraction, z + dz],
                    normal: h.normal,
                },
            )
        })
    }
}
/// Edge-triggered jump buffer. Supports a short grace period off a ledge
/// and a single queued press immediately before landing.
#[derive(Default, Debug)]
pub struct JumpBuffer {
    pending: u8,
    grace: u8,
}
impl JumpBuffer {
    pub fn advance(
        &mut self,
        actor: &mut Character,
        world: &mut World,
        velocity: [f32; 2],
        pressed: bool,
        speed: f32,
    ) -> Result<CharacterFrame, &'static str> {
        if !positive(speed) {
            return Err("invalid takeoff speed");
        }
        let grace = if actor.grounded { 6 } else { self.grace };
        let pending = if pressed { 8 } else { self.pending };
        let launch = pending > 0 && grace > 0;
        let frame =
            actor.advance_inner(world, velocity, if launch { speed } else { 0. }, launch)?;
        self.grace = if launch { 0 } else { grace.saturating_sub(1) };
        self.pending = if launch { 0 } else { pending.saturating_sub(1) };
        Ok(frame)
    }
}
