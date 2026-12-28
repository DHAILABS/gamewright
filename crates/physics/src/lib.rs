//! Fixed-step 3D bodies and scene queries. Metres, Y up, positive yaw turns
//! +X toward +Z. Authored names survive rebuilding the runtime.
use rapier3d::{
    control::{CharacterAutostep, CharacterLength, KinematicCharacterController},
    parry::query::ShapeCastOptions,
    prelude::*,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[cfg(feature = "planar")]
pub mod planar;
pub mod scene;
#[cfg(feature = "snapshot")]
pub mod snapshot;
pub const HZ: u32 = 60;
/// Two-way collision filtering. Both participants must accept the other.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layers {
    pub member: u32,
    pub mask: u32,
}
impl Default for Layers {
    fn default() -> Self {
        Self {
            member: u32::MAX,
            mask: u32::MAX,
        }
    }
}
impl Layers {
    fn groups(self) -> InteractionGroups {
        InteractionGroups::new(
            Group::from_bits_retain(self.member),
            Group::from_bits_retain(self.mask),
            InteractionTestMode::And,
        )
    }
    fn solids(self) -> QueryFilter<'static> {
        QueryFilter::default()
            .exclude_sensors()
            .groups(self.groups())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hinge {
    pub id: String,
    pub bodies: [String; 2],
    pub anchors: [[f32; 3]; 2],
    pub axis: [f32; 3],
    pub limits_deg: [f32; 2],
}

const DT: f32 = 1. / HZ as f32;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Fixed,
    Dynamic,
    Platform,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Box {
        size: [f32; 3],
    },
    Sphere {
        radius: f32,
    },
    /// Overall height includes both rounded ends.
    Capsule {
        radius: f32,
        height: f32,
    },
}
fn positive(v: f32) -> bool {
    v.is_finite() && v > 0.
}
impl Shape {
    fn build(self) -> Result<ColliderBuilder, &'static str> {
        match self {
            Self::Box { size: [x, y, z] } if [x, y, z].into_iter().all(positive) => {
                Ok(ColliderBuilder::cuboid(x * 0.5, y * 0.5, z * 0.5))
            }
            Self::Sphere { radius } if positive(radius) => Ok(ColliderBuilder::ball(radius)),
            Self::Capsule { radius, height }
                if positive(radius) && height.is_finite() && height >= 2. * radius =>
            {
                Ok(ColliderBuilder::capsule_y(height * 0.5 - radius, radius))
            }
            _ => Err("invalid collider dimensions"),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub id: String,
    pub shape: Shape,
    pub position: [f32; 3],
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub layers: Layers,
    #[serde(default)]
    pub roll_deg: f32,
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default)]
    pub velocity: [f32; 3],
    #[serde(default)]
    pub restitution: f32,
    #[serde(default)]
    pub sensor: bool,
    #[serde(default)]
    pub continuous: bool,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct State {
    pub position: [f32; 3],
    pub rotation_xyzw: [f32; 4],
    pub velocity: [f32; 3],
    pub sleeping: bool,
}
#[derive(Debug, Serialize)]
pub struct Hit {
    pub id: String,
    pub fraction: f32,
    pub normal: [f32; 3],
}
#[derive(Default)]
#[cfg_attr(feature = "snapshot", derive(Serialize, Deserialize))]
pub struct World {
    sim: PhysicsWorld,
    joints: BTreeMap<String, (ImpulseJointHandle, [RigidBodyHandle; 2])>,
    names: BTreeMap<String, RigidBodyHandle>,
    shapes: HashMap<ColliderHandle, String>,
    dirty: bool,
    #[cfg_attr(feature = "snapshot", serde(skip))]
    preview: Option<Box<PhysicsWorld>>,
    tick: u64,
}
impl World {
    pub fn insert(&mut self, body: &Body) -> Result<(), &'static str> {
        if body.id.is_empty() || self.names.contains_key(&body.id) {
            return Err("missing or duplicate body id");
        }
        let p = Vector::from_array(body.position);
        let v = Vector::from_array(body.velocity);
        if !(p.is_finite()
            && v.is_finite()
            && body.roll_deg.is_finite()
            && body.yaw_deg.is_finite()
            && (0.0..=1.).contains(&body.restitution))
        {
            return Err("invalid body transform, velocity or restitution");
        }
        if body.mode != Mode::Dynamic && v != Vector::ZERO {
            return Err("only dynamic bodies accept initial velocity");
        }
        let collider = body
            .shape
            .build()?
            .collision_groups(body.layers.groups())
            .sensor(body.sensor)
            .restitution(body.restitution);
        let rigid = match body.mode {
            Mode::Fixed => RigidBodyBuilder::fixed(),
            Mode::Dynamic => RigidBodyBuilder::dynamic(),
            Mode::Platform => RigidBodyBuilder::kinematic_position_based(),
        }
        .translation(p)
        .rotation(
            (Rotation::from_rotation_y(-body.yaw_deg.to_radians())
                * Rotation::from_rotation_z(body.roll_deg.to_radians()))
            .to_scaled_axis(),
        )
        .linvel(v)
        .ccd_enabled(body.continuous);
        let (handle, shape) = self.sim.insert(rigid, collider);
        self.names.insert(body.id.clone(), handle);
        self.shapes.insert(shape, body.id.clone());
        self.dirty = true;
        self.preview = None;
        Ok(())
    }
    pub fn remove(&mut self, id: &str) -> bool {
        let Some(handle) = self.names.remove(id) else {
            return false;
        };
        for shape in self.sim.bodies[handle].colliders() {
            self.shapes.remove(shape);
        }
        self.joints.retain(|_, (_, ends)| !ends.contains(&handle));
        self.sim.remove_body(handle);
        self.dirty = true;
        self.preview = None;
        true
    }
    /// Each anchor and the common axis are local to its body. Limits are
    /// right-handed angles around the axis. Connected bodies ignore each other.
    pub fn hinge(&mut self, spec: &Hinge) -> Result<(), &'static str> {
        self.joint(&Joint {
            id: spec.id.clone(),
            bodies: spec.bodies.clone(),
            anchors: spec.anchors,
            kind: Constraint::Hinge {
                axis: spec.axis,
                limits_deg: spec.limits_deg,
            },
        })
    }
    pub fn release_hinge(&mut self, id: &str) -> bool {
        self.release_joint(id)
    }
    pub fn move_platform(&mut self, id: &str, to: [f32; 3]) -> Result<(), &'static str> {
        let next = Vector::from_array(to);
        let handle = *self.names.get(id).ok_or("unknown platform")?;
        let b = &mut self.sim.bodies[handle];
        if !next.is_finite() || !b.is_kinematic() {
            return Err("expected a platform and a finite target");
        }
        b.set_next_kinematic_translation(next);
        Ok(())
    }
    /// Add world yaw to the target pose for the next step, preserving
    /// translation and authored roll. Use less than half a turn per tick.
    pub fn turn_platform(&mut self, id: &str, degrees: f32) -> Result<(), &'static str> {
        let handle = *self.names.get(id).ok_or("unknown platform")?;
        let body = &mut self.sim.bodies[handle];
        if !body.is_kinematic() || !degrees.is_finite() || degrees.abs() >= 180. {
            return Err("expected a platform and yaw delta under 180 degrees");
        }
        let rotation =
            Rotation::from_rotation_y(-degrees.to_radians()) * body.next_position().rotation;
        body.set_next_kinematic_rotation(rotation.normalize());
        Ok(())
    }
    pub fn state(&self, id: &str) -> Option<State> {
        let body = &self.sim.bodies[*self.names.get(id)?];
        Some(State {
            position: body.translation().to_array(),
            rotation_xyzw: body.rotation().to_array(),
            velocity: body.linvel().to_array(),
            sleeping: body.is_sleeping(),
        })
    }
    pub fn states(&self) -> BTreeMap<&str, State> {
        self.names
            .keys()
            .map(|k| (k.as_str(), self.state(k).unwrap()))
            .collect()
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn step(&mut self) {
        self.sim.integration_parameters.dt = DT;
        self.preview = None;
        self.sim.step();
        self.tick += 1;
        self.dirty = false;
    }
    // CollisionPipeline consumes the insertion flags needed by the first
    // simulation tick. Cache a query snapshot only between an edit and a step.
    fn query_world(&mut self) -> (&PhysicsWorld, &HashMap<ColliderHandle, String>) {
        let sim = &self.sim;
        if !self.dirty {
            return (sim, &self.shapes);
        }
        let preview = self.preview.get_or_insert_with(|| {
            let mut copy = Box::new(PhysicsWorld {
                bodies: sim.bodies.clone(),
                colliders: sim.colliders.clone(),
                islands: sim.islands.clone(),
                broad_phase: sim.broad_phase.clone(),
                narrow_phase: sim.narrow_phase.clone(),
                ..Default::default()
            });
            copy.detect_collisions(&(), &());
            copy
        });
        (preview, &self.shapes)
    }
    /// Swept sphere against solids. A fraction of one is the requested end.
    pub fn sweep(&mut self, start: [f32; 3], delta: [f32; 3], radius: f32) -> Option<Hit> {
        self.sweep_in(start, delta, radius, Layers::default())
    }
    pub fn sweep_in(
        &mut self,
        start: [f32; 3],
        delta: [f32; 3],
        radius: f32,
        layers: Layers,
    ) -> Option<Hit> {
        let origin = Vector::from_array(start);
        let travel = Vector::from_array(delta);
        if !positive(radius) || !origin.is_finite() || !travel.is_finite() || travel == Vector::ZERO
        {
            return None;
        }
        let (sim, shapes) = self.query_world();
        let (shape, hit) = sim.cast_shape(
            &Pose::from_translation(origin),
            travel,
            &Ball::new(radius),
            ShapeCastOptions::with_max_time_of_impact(1.),
            layers.solids(),
        )?;
        Some(Hit {
            id: shapes.get(&shape)?.clone(),
            fraction: hit.time_of_impact,
            normal: hit.normal1.to_array(),
        })
    }
}
#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Walker {
    pub height: f32,
    pub radius: f32,
    pub step_height: f32,
    pub max_slope_deg: f32,
    #[serde(default)]
    pub layers: Layers,
}
#[derive(Debug, Serialize)]
pub struct Movement {
    pub feet: [f32; 3],
    pub grounded: bool,
    pub sliding: bool,
    pub contacts: Vec<String>,
}
impl World {
    /// Move a vertical capsule for one tick. The caller owns gravity and velocity.
    pub fn walk(
        &mut self,
        walker: Walker,
        feet: [f32; 3],
        delta: [f32; 3],
    ) -> Result<Movement, &'static str> {
        self.walk_filtered(walker, feet, delta, DT, None)
    }
    fn walk_filtered(
        &mut self,
        walker: Walker,
        feet: [f32; 3],
        delta: [f32; 3],
        friction_dt: f32,
        skip: Option<RigidBodyHandle>,
    ) -> Result<Movement, &'static str> {
        let start = Vector::from_array(feet);
        let travel = Vector::from_array(delta);
        if !start.is_finite()
            || !travel.is_finite()
            || !(0.0..90.).contains(&walker.max_slope_deg)
            || !walker.step_height.is_finite()
            || walker.step_height < 0.
            || walker.step_height >= walker.height
        {
            return Err("invalid walker settings");
        }
        let collider = Shape::Capsule {
            height: walker.height,
            radius: walker.radius,
        }
        .build()?
        .build();
        // In split motion, reserve two millimetres of the vertical skin for
        // lateral clearance. Snapping during both passes can pin a capsule
        // between coplanar platform and floor colliders.
        let controller = KinematicCharacterController {
            offset: CharacterLength::Absolute(
                if friction_dt == 0. && travel.y == 0. && travel != Vector::ZERO {
                    0.003
                } else {
                    0.005
                },
            ),
            autostep: (walker.step_height > 0.).then_some(CharacterAutostep {
                max_height: CharacterLength::Absolute(walker.step_height),
                min_width: CharacterLength::Absolute(walker.radius),
                include_dynamic_bodies: false,
            }),
            max_slope_climb_angle: walker.max_slope_deg.to_radians(),
            min_slope_slide_angle: walker.max_slope_deg.to_radians(),
            snap_to_ground: (friction_dt != 0. || travel.y < 0.)
                .then_some(CharacterLength::Absolute(walker.step_height.max(0.01))),
            ..Default::default()
        };
        let (sim, shapes) = self.query_world();
        let mut contacts = vec![];
        let mut steep = false;
        let mut filter = walker.layers.solids();
        filter.exclude_rigid_body = skip;
        let result = controller.move_shape(
            friction_dt,
            &sim.query_pipeline_with_filter(filter),
            collider.shape(),
            &Pose::from_translation(start + Vector::Y * walker.height * 0.5),
            travel,
            |hit| {
                steep |= hit.hit.normal1.y > 0.0001
                    && hit.hit.normal1.y < controller.min_slope_slide_angle.cos();
                if let Some(name) = shapes.get(&hit.handle)
                    && !contacts.contains(name)
                {
                    contacts.push(name.clone());
                }
            },
        );
        Ok(Movement {
            feet: (start + result.translation).to_array(),
            grounded: result.grounded,
            sliding: steep && result.is_sliding_down_slope && result.translation.y < 0.,
            contacts,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "snapshot", derive(Deserialize))]
pub struct Pair {
    pub bodies: [String; 2],
    pub sensor: bool,
}

impl World {
    /// Active solver contacts and overlapping sensors, ordered by authored name.
    pub fn pairs(&mut self) -> Vec<Pair> {
        let (sim, shapes) = self.query_world();
        let phase = &sim.narrow_phase;
        let contacts = phase
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2, false));
        let overlaps = phase.intersection_pairs().filter(|p| p.2);
        let mut pairs: Vec<_> = contacts
            .chain(overlaps)
            .map(|(a, b, sensor)| {
                let mut bodies = [shapes[&a].clone(), shapes[&b].clone()];
                bodies.sort();
                Pair { bodies, sensor }
            })
            .collect();
        pairs.sort();
        pairs
    }
}

/// Commands for a fixed step. Apply in authored order before advancing the world.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    MovePlatform { id: String, to: [f32; 3] },
    TurnPlatform { id: String, degrees: f32 },
    Impulse { id: String, impulse: [f32; 3] },
    ReleaseHinge { id: String },
    ReleaseJoint { id: String },
    Remove { id: String },
}
impl World {
    pub fn apply(&mut self, action: &Action) -> Result<(), &'static str> {
        match action {
            Action::MovePlatform { id, to } => self.move_platform(id, *to),
            Action::TurnPlatform { id, degrees } => self.turn_platform(id, *degrees),
            Action::Impulse { id, impulse } => {
                let handle = *self.names.get(id).ok_or("unknown body")?;
                let body = &mut self.sim.bodies[handle];
                let v = Vector::from_array(*impulse);
                if !body.is_dynamic() || !v.is_finite() {
                    return Err("impulse requires a dynamic body and a finite vector");
                }
                body.apply_impulse(v, true);
                self.preview = None;
                Ok(())
            }
            Action::ReleaseJoint { id } => {
                self.release_joint(id).then_some(()).ok_or("unknown joint")
            }
            Action::ReleaseHinge { id } => {
                self.release_hinge(id).then_some(()).ok_or("unknown hinge")
            }
            Action::Remove { id } => self.remove(id).then_some(()).ok_or("unknown body"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "snapshot", derive(Deserialize))]
pub struct ContactEvent {
    pub tick: u64,
    pub entered: bool,
    pub pair: Pair,
}
/// Sample once per simulation tick, independently of render and save cadence.
/// Initial contacts enter on the first sample. Exits precede new contacts.
#[derive(Default)]
#[cfg_attr(feature = "snapshot", derive(Clone, Serialize, Deserialize))]
pub struct Contacts {
    active: std::collections::BTreeSet<Pair>,
}
impl Contacts {
    pub fn sample(&mut self, world: &mut World) -> Vec<ContactEvent> {
        self.update(world.tick(), world.pairs())
    }
    #[cfg(feature = "planar")]
    pub fn sample_planar(&mut self, world: &planar::World) -> Vec<ContactEvent> {
        self.update(world.tick(), world.pairs())
    }
    fn update(&mut self, tick: u64, pairs: Vec<Pair>) -> Vec<ContactEvent> {
        let next = pairs.into_iter().collect();
        let events = self
            .active
            .difference(&next)
            .map(|p| (false, p))
            .chain(next.difference(&self.active).map(|p| (true, p)))
            .map(|(entered, p)| ContactEvent {
                tick,
                entered,
                pair: p.clone(),
            })
            .collect();
        self.active = next;
        events
    }
}

/// A static terrain or architecture mesh in world coordinates, prepared before
/// replacing a live region. Use counterclockwise triangles from the exterior.
pub struct Surface(ColliderBuilder);
impl Surface {
    pub fn prepare(
        vertices: impl IntoIterator<Item = [f32; 3]>,
        indices: &[u32],
        layers: Layers,
    ) -> Result<Self, &'static str> {
        let (triangles, tail) = indices.as_chunks::<3>();
        if !tail.is_empty() || triangles.is_empty() {
            return Err("expected complete surface triangles");
        }
        let points: Vec<_> = vertices.into_iter().map(Vector::from_array).collect();
        if !points.iter().all(|v| v.is_finite()) {
            return Err("invalid surface vertex");
        }
        for &[a, b, c] in triangles {
            let get = |i: u32| {
                points
                    .get(i as usize)
                    .copied()
                    .ok_or("surface index out of bounds")
            };
            let (a, b, c) = (get(a)?, get(b)?, get(c)?);
            let area = (b - a).cross(c - a).length_squared();
            if !positive(area) {
                return Err("degenerate surface triangle");
            }
        }
        let shape = ColliderBuilder::trimesh_with_flags(
            points,
            triangles.to_vec(),
            TriMeshFlags::FIX_INTERNAL_EDGES,
        )
        .map_err(|_| "invalid surface topology")?
        .collision_groups(layers.groups());
        Ok(Self(shape))
    }
}
impl World {
    /// Keep the previous collider live until the replacement is prepared.
    /// IDs already used for ordinary bodies cannot be overwritten.
    pub fn set_surface(&mut self, id: &str, surface: Surface) -> Result<(), &'static str> {
        if id.is_empty() {
            return Err("missing surface id");
        }
        if let Some(&handle) = self.names.get(id) {
            let shape = self.sim.bodies[handle].colliders()[0];
            if self.sim.colliders[shape].shape().as_trimesh().is_none() {
                return Err("surface id belongs to a body");
            }
            self.remove(id);
        }
        let (handle, shape) = self.sim.insert(RigidBodyBuilder::fixed(), surface.0);
        self.names.insert(id.into(), handle);
        self.shapes.insert(shape, id.into());
        self.preview = None;
        self.dirty = true;
        Ok(())
    }
}

impl World {
    /// First solid along a finite segment. A ray starting inside a solid
    /// reports an immediate hit. Direction includes the full requested range.
    pub fn ray(&mut self, start: [f32; 3], delta: [f32; 3], layers: Layers) -> Option<Hit> {
        let origin = Vector::from_array(start);
        let travel = Vector::from_array(delta);
        if !origin.is_finite() || !travel.is_finite() || travel == Vector::ZERO {
            return None;
        }
        let (sim, names) = self.query_world();
        let (handle, hit) = sim
            .query_pipeline_with_filter(layers.solids())
            .cast_ray_and_get_normal(&Ray::new(origin, travel), 1., true)?;
        Some(Hit {
            id: names.get(&handle)?.clone(),
            fraction: hit.time_of_impact,
            normal: hit.normal.to_array(),
        })
    }
}

mod character;
pub use character::*;

mod joints;
pub use joints::{Constraint, Joint};

pub mod vehicle;
pub mod destruction;
pub mod water;
pub mod fabric;
