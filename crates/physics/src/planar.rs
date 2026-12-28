//! Fixed-step 2D physics in metres. Match the tile map with positive Y down
//! and positive rotation clockwise. A world owns its bodies and joint handles.
use super::{DT, Layers, Mode, Pair, positive};
use rapier2d::{parry::query::ShapeCastOptions, prelude::*};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Box { size: [f32; 2] },
    Disk { radius: f32 },
    Capsule { radius: f32, height: f32 },
    Segment { ends: [[f32; 2]; 2] },
}
impl Shape {
    fn collider(self, mode: Mode) -> Result<ColliderBuilder, &'static str> {
        match self {
            Self::Box { size: [w, h] } if positive(w) && positive(h) => {
                Ok(ColliderBuilder::cuboid(w * 0.5, h * 0.5))
            }
            Self::Disk { radius } if positive(radius) => Ok(ColliderBuilder::ball(radius)),
            Self::Capsule { radius, height }
                if positive(radius) && positive(height) && height >= 2. * radius =>
            {
                Ok(ColliderBuilder::capsule_y(height * 0.5 - radius, radius))
            }
            Self::Segment { ends: [a, b] }
                if a != b
                    && mode != Mode::Dynamic
                    && a.into_iter().chain(b).all(f32::is_finite) =>
            {
                Ok(ColliderBuilder::segment(
                    Vector::from_array(a),
                    Vector::from_array(b),
                ))
            }
            _ => Err("invalid 2D shape or dynamic segment"),
        }
    }
}
fn unit() -> f32 {
    1.
}
fn friction() -> f32 {
    0.5
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub id: String,
    pub shape: Shape,
    pub position: [f32; 2],
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub angle_deg: f32,
    #[serde(default)]
    pub velocity: [f32; 2],
    #[serde(default = "unit")]
    pub density: f32,
    #[serde(default = "friction")]
    pub friction: f32,
    #[serde(default)]
    pub restitution: f32,
    #[serde(default)]
    pub sensor: bool,
    #[serde(default)]
    pub continuous: bool,
    #[serde(default)]
    pub lock_rotation: bool,
    #[serde(default)]
    pub layers: Layers,
}
impl Body {
    pub fn fixed(id: impl Into<String>, shape: Shape, position: [f32; 2]) -> Self {
        Body {
            id: id.into(),
            shape,
            position,
            mode: Mode::Fixed,
            angle_deg: 0.,
            velocity: [0.; 2],
            density: 1.,
            friction: friction(),
            restitution: 0.,
            sensor: false,
            continuous: false,
            lock_rotation: false,
            layers: Layers::default(),
        }
    }
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hinge {
    pub id: String,
    pub bodies: [String; 2],
    pub anchors: [[f32; 2]; 2],
    pub limits_deg: [f32; 2],
}
#[derive(Debug, PartialEq, Serialize)]
pub struct State {
    pub position: [f32; 2],
    pub velocity: [f32; 2],
    pub angle_deg: f32,
    pub angular_speed_deg: f32,
    pub sleeping: bool,
}
#[derive(Debug, PartialEq, Serialize)]
pub struct Hit {
    pub id: String,
    pub fraction: f32,
    pub normal: [f32; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Impulse {
        id: String,
        impulse: [f32; 2],
    },
    MovePlatform {
        id: String,
        to: [f32; 2],
        angle_deg: f32,
    },
    ReleaseHinge {
        id: String,
    },
    Remove {
        id: String,
    },
}
pub struct World {
    sim: PhysicsWorld,
    names: BTreeMap<String, RigidBodyHandle>,
    shapes: HashMap<ColliderHandle, String>,
    hinges: BTreeMap<String, (ImpulseJointHandle, [RigidBodyHandle; 2])>,
    tick: u64,
}
impl World {
    pub fn new(gravity: [f32; 2]) -> Result<Self, &'static str> {
        let gravity = Vector::from_array(gravity);
        if !gravity.is_finite() {
            return Err("nonfinite gravity");
        }
        Ok(Self {
            sim: PhysicsWorld {
                gravity,
                ..Default::default()
            },
            names: BTreeMap::new(),
            shapes: HashMap::new(),
            hinges: BTreeMap::new(),
            tick: 0,
        })
    }
    pub fn insert(&mut self, b: &Body) -> Result<(), &'static str> {
        if b.id.is_empty() || self.names.contains_key(&b.id) {
            return Err("missing or duplicate body");
        }
        let v = Vector::from_array(b.velocity);
        let p = Vector::from_array(b.position);
        if !p.is_finite()
            || !v.is_finite()
            || !b.angle_deg.is_finite()
            || !positive(b.density)
            || !b.friction.is_finite()
            || b.friction < 0.
            || !(0.0..=1.).contains(&b.restitution)
        {
            return Err("invalid 2D body properties");
        }
        if b.mode != Mode::Dynamic && (v != Vector::ZERO || b.lock_rotation) {
            return Err("velocity and rotation lock require a dynamic body");
        }
        let rigid = match b.mode {
            Mode::Fixed => RigidBodyBuilder::fixed(),
            Mode::Dynamic => RigidBodyBuilder::dynamic(),
            Mode::Platform => RigidBodyBuilder::kinematic_position_based(),
        }
        .translation(p)
        .rotation(b.angle_deg.to_radians())
        .linvel(v)
        .ccd_enabled(b.continuous);
        let rigid = if b.lock_rotation {
            rigid.lock_rotations()
        } else {
            rigid
        };
        let collider = b
            .shape
            .collider(b.mode)?
            .sensor(b.sensor)
            .density(b.density)
            .friction(b.friction)
            .restitution(b.restitution)
            .collision_groups(groups(b.layers));
        let (handle, shape) = self.sim.insert(rigid, collider);
        self.names.insert(b.id.clone(), handle);
        self.shapes.insert(shape, b.id.clone());
        Ok(())
    }
    pub fn hinge(&mut self, j: &Hinge) -> Result<(), &'static str> {
        let [lo, hi] = j.limits_deg;
        if j.id.is_empty()
            || self.hinges.contains_key(&j.id)
            || !(-180.0..=180.).contains(&lo)
            || !(-180.0..=180.).contains(&hi)
            || lo >= hi
            || !j.anchors.iter().flatten().all(|v| v.is_finite())
        {
            return Err("invalid planar hinge");
        }
        let [Some(&a), Some(&b)] = j.bodies.each_ref().map(|n| self.names.get(n)) else {
            return Err("missing hinge body");
        };
        if a == b || ![a, b].iter().any(|&h| self.sim.bodies[h].is_dynamic()) {
            return Err("hinge needs two distinct bodies including a dynamic body");
        }
        let joint = RevoluteJointBuilder::new()
            .contacts_enabled(false)
            .local_anchor1(Vector::from_array(j.anchors[0]))
            .local_anchor2(Vector::from_array(j.anchors[1]))
            .limits([lo.to_radians(), hi.to_radians()]);
        self.hinges.insert(
            j.id.clone(),
            (self.sim.insert_impulse_joint(a, b, joint), [a, b]),
        );
        Ok(())
    }
    pub fn apply(&mut self, action: &Action) -> Result<(), &'static str> {
        match action {
            Action::Impulse { id, impulse } => {
                let h = *self.names.get(id).ok_or("unknown body")?;
                let v = Vector::from_array(*impulse);
                let b = &mut self.sim.bodies[h];
                if !v.is_finite() || !b.is_dynamic() {
                    return Err("invalid planar impulse");
                }
                b.apply_impulse(v, true);
            }
            Action::MovePlatform { id, to, angle_deg } => {
                let h = *self.names.get(id).ok_or("unknown platform")?;
                let b = &mut self.sim.bodies[h];
                let p = Vector::from_array(*to);
                if !b.is_kinematic() || !p.is_finite() || !angle_deg.is_finite() {
                    return Err("invalid platform target");
                }
                b.set_next_kinematic_position(Pose::new(p, angle_deg.to_radians()));
            }
            Action::ReleaseHinge { id } => {
                let (h, _) = self.hinges.remove(id).ok_or("unknown hinge")?;
                self.sim.remove_impulse_joint(h);
            }
            Action::Remove { id } => {
                let h = self.names.remove(id).ok_or("unknown body")?;
                for shape in self.sim.bodies[h].colliders() {
                    self.shapes.remove(shape);
                }
                self.hinges.retain(|_, (_, ends)| !ends.contains(&h));
                self.sim.remove_body(h);
            }
        }
        Ok(())
    }
    pub fn state(&self, id: &str) -> Option<State> {
        let b = &self.sim.bodies[*self.names.get(id)?];
        Some(State {
            position: b.translation().to_array(),
            velocity: b.linvel().to_array(),
            angle_deg: b.rotation().angle().to_degrees(),
            angular_speed_deg: b.angvel().to_degrees(),
            sleeping: b.is_sleeping(),
        })
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn step(&mut self) {
        self.sim.integration_parameters.dt = DT;
        self.sim.step();
        self.tick += 1;
    }
    /// Contacts after the last fixed step. Removal is reflected immediately.
    pub fn pairs(&self) -> Vec<Pair> {
        let phase = &self.sim.narrow_phase;
        let contacts = phase
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2, false));
        let mut result = contacts
            .chain(phase.intersection_pairs().filter(|p| p.2))
            .filter_map(|(a, b, sensor)| {
                let mut bodies = [self.shapes.get(&a)?.clone(), self.shapes.get(&b)?.clone()];
                bodies.sort();
                Some(Pair { bodies, sensor })
            })
            .collect::<Vec<_>>();
        result.sort();
        result
    }
    /// Swept disk against live solids, including newly inserted obstacles.
    /// Resolve ties by authored name. Querying cannot advance simulation.
    pub fn sweep(
        &self,
        from: [f32; 2],
        delta: [f32; 2],
        radius: f32,
        layers: Layers,
    ) -> Option<Hit> {
        let start = Vector::from_array(from);
        let travel = Vector::from_array(delta);
        if !start.is_finite() || !travel.is_finite() || travel == Vector::ZERO || !positive(radius)
        {
            return None;
        }
        let groups = groups(layers);
        let disk = Ball::new(radius);
        let pose = Pose::from_translation(start);
        let mut nearest: Option<Hit> = None;
        for (name, h) in &self.names {
            let body = &self.sim.bodies[*h];
            let shape = &self.sim.colliders[body.colliders()[0]];
            if shape.is_sensor() || !shape.collision_groups().test(groups) {
                continue;
            }
            let limit = nearest.as_ref().map_or(1., |h| h.fraction);
            if let Ok(Some(hit)) = rapier2d::parry::query::cast_shapes(
                body.position(),
                Vector::ZERO,
                shape.shape(),
                &pose,
                travel,
                &disk,
                ShapeCastOptions::with_max_time_of_impact(limit),
            ) && nearest
                .as_ref()
                .is_none_or(|old| old.fraction > hit.time_of_impact)
            {
                nearest = Some(Hit {
                    id: name.clone(),
                    fraction: hit.time_of_impact,
                    normal: (*body.rotation() * hit.normal1).to_array(),
                });
            }
        }
        nearest
    }
}
fn groups(l: Layers) -> InteractionGroups {
    InteractionGroups::new(
        Group::from_bits_retain(l.member),
        Group::from_bits_retain(l.mask),
        InteractionTestMode::And,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn disk(id: &str, p: [f32; 2]) -> Body {
        let mut b = Body::fixed(id, Shape::Disk { radius: 0.25 }, p);
        b.mode = Mode::Dynamic;
        b.continuous = true;
        b
    }
    #[test]
    fn ccd_and_filtered_sweep_match_before_and_after_step() {
        let mut world = World::new([0.; 2]).unwrap();
        let mut wall = Body::fixed("wall", Shape::Box { size: [0.04, 4.] }, [4., 0.]);
        wall.layers = Layers { member: 2, mask: 1 };
        world.insert(&wall).unwrap();
        assert!(world.insert(&wall).is_err());
        let query = Layers { member: 1, mask: 2 };
        let hit = world.sweep([0., 0.], [8., 0.], 0.25, query).unwrap();
        assert!((hit.fraction * 8. - 3.73).abs() < 0.001);
        assert!(hit.normal[0] < -0.99);
        assert!(
            world
                .sweep([0., 0.], [8., 0.], 0.25, Layers { member: 4, mask: 2 })
                .is_none()
        );
        let mut d = disk("parcel", [0., 0.]);
        d.layers = query;
        d.velocity = [620., 0.];
        world.insert(&d).unwrap();
        for _ in 0..5 {
            world.step();
            assert!(world.state("parcel").unwrap().position[0] < 4.);
        }
        assert_eq!(world.sweep([0., 0.], [8., 0.], 0.25, query), Some(hit));
        world.apply(&Action::Remove { id: "wall".into() }).unwrap();
        assert!(world.sweep([0., 0.], [8., 0.], 0.25, query).is_none());
    }
    #[test]
    fn pendulum_limits_release_and_delete() {
        let mut world = World::new([0., 9.81]).unwrap();
        let anchor = Body::fixed("pin", Shape::Disk { radius: 0.1 }, [0.; 2]);
        world.insert(&anchor).unwrap();
        let mut arm = disk("arm", [1., 0.]);
        arm.shape = Shape::Box { size: [2., 0.18] };
        world.insert(&arm).unwrap();
        let hinge = Hinge {
            id: "pivot".into(),
            bodies: ["pin".into(), "arm".into()],
            anchors: [[0.; 2], [-1., 0.]],
            limits_deg: [-5., 45.],
        };
        world.hinge(&hinge).unwrap();
        for _ in 0..100 {
            world.step();
        }
        let s = world.state("arm").unwrap();
        assert!((s.angle_deg - 45.).abs() < 1., "{s:?}");
        assert!((s.position[1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02);
        world
            .apply(&Action::ReleaseHinge { id: "pivot".into() })
            .unwrap();
        for _ in 0..60 {
            world.step();
        }
        assert!(world.state("arm").unwrap().position[1] > 4.);
        world.hinge(&hinge).unwrap();
        world.apply(&Action::Remove { id: "pin".into() }).unwrap();
        assert!(
            world
                .apply(&Action::ReleaseHinge { id: "pivot".into() })
                .is_err()
        );
    }
    #[test]
    fn capsule_on_slope_and_invalid_inputs() {
        let mut world = World::new([0., 9.81]).unwrap();
        let ramp = Body::fixed(
            "ramp",
            Shape::Segment {
                ends: [[-5., -1.], [5., 1.]],
            },
            [0., 3.],
        );
        world.insert(&ramp).unwrap();
        let mut b = disk("actor", [0.; 2]);
        b.shape = Shape::Capsule {
            radius: 0.25,
            height: 1.,
        };
        b.lock_rotation = true;
        world.insert(&b).unwrap();
        for _ in 0..100 {
            world.step();
        }
        let s = world.state("actor").unwrap();
        assert!(
            (s.position[1] - s.position[0] * 0.2 - 2.5).abs() < 0.04,
            "{s:?}"
        );
        assert_eq!(s.angle_deg, 0.);
        assert!(
            world
                .apply(&Action::MovePlatform {
                    id: "actor".into(),
                    to: [3.; 2],
                    angle_deg: 45.
                })
                .is_err()
        );
        let mut bad = disk("invalid", [0.; 2]);
        bad.shape = ramp.shape;
        assert!(world.insert(&bad).is_err());
        assert!(world.state("invalid").is_none());
    }
}
