//! Support loss in a structure of prefractured Rapier bodies.
use super::*;
use std::collections::BTreeSet;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bond {
    pub ends: [String; 2],
    pub strength: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Structure {
    pub anchors: BTreeSet<String>,
    pub bonds: Vec<Bond>,
    #[serde(default)]
    released: BTreeSet<String>,
}
#[derive(Debug)]
pub struct Fracture {
    pub broken: Vec<[String; 2]>,
    pub detached: Vec<String>,
}
impl Structure {
    pub fn new(anchors: BTreeSet<String>, bonds: Vec<Bond>) -> Self {
        Self {
            anchors,
            bonds,
            released: BTreeSet::new(),
        }
    }
    fn supported(&self) -> BTreeSet<String> {
        let mut strong = self.anchors.clone();
        let mut adjacency = BTreeMap::<&str, Vec<&str>>::new();
        for Bond {
            ends: [a, b],
            strength,
        } in &self.bonds
        {
            if *strength > 0. {
                adjacency.entry(a).or_default().push(b);
                adjacency.entry(b).or_default().push(a);
            }
        }
        let mut open = strong.iter().cloned().collect::<Vec<_>>();
        while let Some(a) = open.pop() {
            if let Some(neighbours) = adjacency.get(a.as_str()) {
                for &b in neighbours {
                    if strong.insert(b.to_string()) {
                        open.push(b.to_string());
                    }
                }
            }
        }
        strong
    }
    pub fn validate(&self, w: &World) -> Result<(), &'static str> {
        if self.anchors.is_empty() || self.bonds.is_empty() {
            return Err("structure needs anchors and bonds");
        }
        let mut seen = BTreeSet::new();
        let support = self.supported();
        for b in &self.bonds {
            let [a, c] = &b.ends;
            if a == c
                || !seen.insert((a.min(c), a.max(c)))
                || !b.strength.is_finite()
                || b.strength < 0.
            {
                return Err("invalid structural bond");
            }
        }
        for id in self
            .bonds
            .iter()
            .flat_map(|b| &b.ends)
            .chain(&self.anchors)
            .chain(&self.released)
        {
            let h = *w.names.get(id).ok_or("missing fragment")?;
            let detached = self.released.contains(id);
            let body = &w.sim.bodies[h];
            if detached == support.contains(id)
                || if detached {
                    !body.is_dynamic()
                } else {
                    !body.is_fixed()
                }
            {
                return Err("inconsistent support or fragment mode");
            }
        }
        Ok(())
    }
    /// Damage accumulates at bond midpoints. Newly unsupported fragments enter
    /// simulation together. Report broken links even if alternate paths remain.
    pub fn impact(
        &mut self,
        w: &mut World,
        center: [f32; 3],
        radius: f32,
        force: f32,
        impulse: f32,
    ) -> Result<Fracture, &'static str> {
        let p = Vector::from_array(center);
        if !p.is_finite()
            || !positive(radius)
            || !positive(force)
            || !impulse.is_finite()
            || impulse < 0.
        {
            return Err("invalid impact");
        }
        self.validate(w)?;
        let mut broken = vec![];
        let mut pieces = BTreeSet::new();
        for bond in &mut self.bonds {
            let [a, b] = &bond.ends;
            pieces.extend([a.clone(), b.clone()]);
            let at = |s: &String| w.sim.bodies[w.names[s]].translation();
            let d = ((at(a) + at(b)) * 0.5 - p).length();
            if d < radius && bond.strength > 0. {
                bond.strength = (bond.strength - force * (1. - d / radius)).max(0.);
                if bond.strength == 0. {
                    broken.push(bond.ends.clone());
                }
            }
        }
        let support = self.supported();
        let mut detached = vec![];
        for id in pieces.difference(&support) {
            if self.released.insert(id.clone()) {
                let body = &mut w.sim.bodies[w.names[id]];
                body.set_body_type(RigidBodyType::Dynamic, true);
                body.recompute_mass_properties_from_colliders(&w.sim.colliders);
                let delta = body.translation() - p;
                body.apply_impulse(
                    delta.normalize_or(Vector::Y)
                        * impulse
                        * (1. - delta.length() / radius).max(0.),
                    true,
                );
                detached.push(id.clone());
            }
        }
        if !detached.is_empty() {
            w.dirty = true;
            w.preview = None;
        }
        Ok(Fracture { broken, detached })
    }
}
impl World {
    /// Join an ordered sequence of bodies at adjacent anchor points. Roll
    /// back created joints when a later link is invalid.
    pub fn chain(
        &mut self,
        name: &str,
        bodies: &[String],
        half_length: f32,
        limit: f32,
    ) -> Result<Vec<String>, &'static str> {
        if name.is_empty()
            || bodies.len() < 2
            || !positive(half_length)
            || !positive(limit)
            || limit > 180.
        {
            return Err("invalid chain");
        }
        let mut ids = vec![];
        for (i, pair) in bodies.windows(2).enumerate() {
            let id = format!("{name}-{i}");
            let link = Joint {
                id: id.clone(),
                bodies: [pair[0].clone(), pair[1].clone()],
                anchors: [[0., -half_length, 0.], [0., half_length, 0.]],
                kind: Constraint::Ball {
                    limits_deg: Some([[-limit, limit]; 3]),
                },
            };
            if let Err(e) = self.joint(&link) {
                for key in &ids {
                    self.release_joint(String::as_str(key));
                }
                return Err(e);
            }
            ids.push(id);
        }
        Ok(ids)
    }
}
#[test]
fn load_path_fails_once() {
    let mut w = World::default();
    for (i, id) in ["foot", "post", "roof"].iter().enumerate() {
        w.insert(&Body {
            id: id.to_string(),
            shape: Shape::Box { size: [0.5; 3] },
            position: [0., i as f32, 0.],
            mode: Mode::Fixed,
            layers: Layers::default(),
            yaw_deg: 0.,
            roll_deg: 0.,
            restitution: 0.,
            sensor: false,
            continuous: true,
            velocity: [0.; 3],
        })
        .unwrap();
    }
    let mut wall = Structure::new(
        BTreeSet::from(["foot".into()]),
        vec![
            Bond {
                ends: ["foot".into(), "post".into()],
                strength: 2.,
            },
            Bond {
                ends: ["post".into(), "roof".into()],
                strength: 5.,
            },
        ],
    );
    let hit = |s: &mut Structure, w: &mut World| s.impact(w, [0., 0.5, 0.], 0.75, 1., 1.).unwrap();
    assert!(hit(&mut wall, &mut w).detached.is_empty());
    assert_eq!(hit(&mut wall, &mut w).detached, ["post", "roof"]);
    assert!(hit(&mut wall, &mut w).detached.is_empty());
    for _ in 0..18 {
        w.step();
    }
    assert!(w.state("roof").unwrap().position[1] < 1.95);
    assert!(
        w.chain(
            "test",
            &["post".into(), "roof".into(), "missing".into()],
            0.5,
            45.
        )
        .is_err()
    );
    assert!(w.joints.is_empty());
}
