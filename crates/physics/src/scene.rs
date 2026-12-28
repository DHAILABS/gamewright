//! Scene-owned upright collider bindings. Body dimensions are in prefab units.
use super::{Body, ContactEvent, Contacts, Mode, Shape, World};
use glam::{Quat, Vec3};
use gw_scene::{
    graph::Transform,
    world::{Handle, World as Graph},
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Simulation {
    world: World,
    bindings: BTreeMap<String, (Handle, Transform)>,
    contacts: Contacts,
}
impl Simulation {
    /// Body ids are full node paths, also used for joint, ray and contact queries.
    pub fn physics(&mut self) -> &mut World {
        &mut self.world
    }
    pub fn tick(&mut self, graph: &mut Graph<Body>) -> Result<Vec<ContactEvent>, String> {
        self.tick_with(graph, |b| Some(b))
    }
    /// Bind colliders embedded in richer scene components. The complete
    /// path is the physics id. Removing or disabling a node retires its body.
    pub fn tick_with<T: Clone>(
        &mut self,
        graph: &mut Graph<T>,
        body: impl Fn(&T) -> Option<&Body>,
    ) -> Result<Vec<ContactEvent>, String> {
        let mut next = BTreeMap::new();
        let mut insert = vec![];
        let mut moves = vec![];
        for (h, n, component) in graph.active() {
            let Some(template) = body(component) else {
                continue;
            };
            let path = n.path();
            let t = n.world();
            next.insert(path.to_owned(), (h, t));
            if let Some(&(old, last)) = self.bindings.get(path)
                && old == h
                && last.scale == t.scale
                && self.world.state(path).is_some()
            {
                match template.mode {
                    Mode::Dynamic => continue,
                    Mode::Fixed if last == t => continue,
                    Mode::Platform => {
                        let yaw = (t.yaw_deg - last.yaw_deg + 180.).rem_euclid(360.) - 180.;
                        if !yaw.is_finite() || yaw.abs() >= 180. {
                            return Err("platform turn must be below 180 degrees".into());
                        }
                        moves.push((path.to_owned(), t.position.to_array(), yaw));
                        continue;
                    }
                    _ => {}
                }
            }
            let mut b = template.clone();
            b.id = path.to_owned();
            b.position = t.position.to_array();
            b.yaw_deg = t.yaw_deg;
            b.shape = match b.shape {
                Shape::Box { size } => Shape::Box {
                    size: size.map(|x| x * t.scale),
                },
                Shape::Sphere { radius } => Shape::Sphere {
                    radius: radius * t.scale,
                },
                Shape::Capsule { radius, height } => Shape::Capsule {
                    radius: radius * t.scale,
                    height: height * t.scale,
                },
            };
            insert.push(b)
        }
        let mut staged = World::default();
        for b in &insert {
            staged.insert(b)?;
        }
        for key in self.bindings.keys().filter(|k| !next.contains_key(*k)) {
            self.world.remove(key);
        }
        for b in insert {
            self.world.remove(&b.id);
            self.world.insert(&b)?;
        }
        for (name, position, yaw) in moves {
            self.world.move_platform(&name, position)?;
            self.world.turn_platform(&name, yaw)?;
        }
        self.bindings = next;
        self.world.step();
        let dynamic: Vec<_> = graph
            .active()
            .filter(|(_, _, c)| body(c).is_some_and(|b| b.mode == Mode::Dynamic))
            .map(|(h, n, _)| (h, n.path().to_string()))
            .collect();
        for (h, path) in dynamic {
            let state = self.world.state(&path).ok_or("missing body")?;
            let relative = path.split_once('/').ok_or("missing parent")?.1;
            let parent = relative.rsplit_once('/').map_or("", |p| p.0);
            let p = graph.get(h, parent).unwrap().world();
            let forward = Quat::from_array(state.rotation_xyzw) * Vec3::X;
            graph.set_local(
                h,
                relative,
                Transform {
                    position: p.local(Vec3::from_array(state.position)),
                    yaw_deg: forward.z.atan2(forward.x).to_degrees() - p.yaw_deg,
                    scale: graph.get(h, relative).unwrap().local().scale,
                },
            )?;
        }
        Ok(self.contacts.sample(&mut self.world))
    }
}
#[cfg(feature = "snapshot")]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Checkpoint {
    solver: super::snapshot::Snapshot,
    retired: Vec<String>,
    bindings: BTreeMap<String, (gw_scene::world::ObjectId, Transform)>,
    contacts: Contacts,
}
#[cfg(feature = "snapshot")]
impl Simulation {
    pub fn world(&self) -> &World {
        &self.world
    }
    /// Stable scene ids survive restoration even when handles are reassigned.
    pub fn checkpoint<T: Clone>(&self, graph: &Graph<T>) -> Result<Checkpoint, String> {
        let bindings = self
            .bindings
            .iter()
            .filter_map(|(path, (h, t))| Some((path.clone(), (graph.id(*h)?, *t))))
            .collect();
        Ok(Checkpoint {
            solver: self.world.snapshot()?,
            retired: self
                .bindings
                .iter()
                .filter(|(_, (h, _))| graph.id(*h).is_none())
                .map(|(k, _)| k.clone())
                .collect(),
            contacts: self.contacts.clone(),
            bindings,
        })
    }
    pub fn restore<T: Clone>(saved: Checkpoint, graph: &Graph<T>) -> Result<Self, String> {
        let mut world = World::from_snapshot(saved.solver)?;
        let mut bindings = BTreeMap::new();
        for (path, (id, t)) in saved.bindings {
            let h = graph.resolve(id).ok_or("missing saved collider owner")?;
            if graph.handle(path.split_once('/').ok_or("invalid collider path")?.0) != Some(h)
                || world.state(&path).is_none()
            {
                return Err("collider owner mismatch".into());
            }
            bindings.insert(path, (h, t));
        }
        // A game may have despawned an entity after the last solver step.
        // Bodies owned directly by the game are independent of scene bindings.
        for key in saved.retired {
            world.remove(&key);
        }
        Ok(Self {
            world,
            bindings,
            contacts: saved.contacts,
        })
    }
}
#[test]
fn dynamic_child_lands_and_disabled_parent_releases_bodies() {
    use super::Layers;
    use gw_scene::graph::{Node, Scene};
    let node = |name: &str, y, mode| Node {
        id: name.into(),
        children: vec![],
        local: Transform {
            position: Vec3::Y * y,
            ..Default::default()
        },
        component: Some(Body {
            id: String::new(),
            shape: Shape::Box { size: [1.; 3] },
            position: [0.; 3],
            mode,
            layers: Layers::default(),
            roll_deg: 0.,
            yaw_deg: 0.,
            velocity: [0.; 3],
            restitution: 0.,
            sensor: false,
            continuous: true,
        }),
    };
    let mut g = Graph::new(Scene {
        version: 1,
        prefabs: BTreeMap::from([(
            "stack".into(),
            vec![
                node("base", 0., Mode::Fixed),
                node("box", 3., Mode::Dynamic),
            ],
        )]),
        instances: vec![],
    })
    .unwrap();
    let h = g
        .spawn_at(
            "s",
            "stack",
            Transform {
                position: Vec3::X * 2.,
                scale: 2.,
                yaw_deg: 30.,
            },
        )
        .unwrap();
    let mut sim = Simulation::default();
    let mut entered = false;
    for _ in 0..120 {
        entered |= sim.tick(&mut g).unwrap().iter().any(|e| e.entered);
    }
    assert!(entered);
    assert!((g.get(h, "box").unwrap().local().position.y - 1.).abs() < 0.03);
    assert_eq!(
        sim.physics()
            .ray([2., 9., 0.], [0., -10., 0.], Layers::default())
            .unwrap()
            .id,
        "s/box"
    );
    #[cfg(feature = "snapshot")]
    {
        let mut body = node("external", 5., Mode::Dynamic).component.unwrap();
        body.id = "external".into();
        body.position = [25., 5., 0.];
        sim.physics().insert(&body).unwrap();
        let checkpoint = sim.checkpoint(&g).unwrap();
        let mut restored = g.restored(g.snapshot()).unwrap();
        let mut fork = Simulation::restore(checkpoint, &restored).unwrap();
        assert!(fork.physics().state("external").is_some());
        assert!(fork.tick(&mut restored).unwrap().is_empty());
        sim.physics().remove("external");
    }
    g.set_enabled(h, "", false).unwrap();
    assert!(sim.tick(&mut g).unwrap().iter().any(|e| !e.entered));
    assert!(sim.physics().states().is_empty());
}
