use super::*;
use gw_scene::graph::{Node, Scene as Prefabs};
use std::ops::Range;
use world_viewer::cinema::district::Mesh;
use world_viewer::world::{Instance, Particle, Point};

// The two buffers use the same little-endian ABI as cooked Cinema packages.
#[derive(Default)]
pub(super) struct Batch {
    pub vertices: Vec<u8>,
    pub indices: Vec<u8>,
    offset: [u32; 2],
    pub atlas: Atlas,
    pub instances: Vec<(Components, Transform, Link)>,
}
pub(super) enum Link {
    Still,
    Ground,
    Object(String),
    Light(String),
    Sparks(String),
    Character(String),
    Rain,
}
impl Batch {
    pub fn end(&self) -> [u32; 2] {
        [
            self.offset[0] + (self.vertices.len() / 68) as u32,
            self.offset[1] + (self.indices.len() / 4) as u32,
        ]
    }
    fn index(&mut self, i: u32) {
        self.indices.extend(i.to_le_bytes());
    }
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], tint: Vec3, slot: u32) {
        for x in p
            .to_array()
            .into_iter()
            .chain(n.to_array())
            .chain(uv)
            .chain(tint.to_array())
            .chain([slot as f32, 0., 0., 0.])
        {
            self.vertices.extend(x.to_le_bytes());
        }
        self.vertices.extend([0, 0, 0, 0, 255, 0, 0, 0]);
    }
    fn solid(&mut self, offset: Vec3, size: Vec3, tint: Vec3, slot: u32) {
        for (x, y, z) in [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
        ] {
            for side in [-1., 1.] {
                let start = self.end()[0];
                for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                    let q = x * (u - 0.5) * side + y * (v - 0.5) + z * side * 0.5;
                    self.vertex(
                        offset + q * size,
                        z * side,
                        [u * x.dot(size), v * y.dot(size)],
                        tint,
                        slot,
                    );
                }
                for j in [0, 1, 2, 0, 2, 3] {
                    self.index(start + j)
                }
            }
        }
    }
    fn surface(plan: &Plan, look: &Look, id: &str, default: &str) -> Result<u32> {
        let slot = look.surfaces.get(id).map_or(default, String::as_str);
        Ok(plan
            .materials
            .iter()
            .position(|s| s == slot)
            .with_context(|| format!("{id}: unknown material {slot}"))? as u32)
    }
    fn mesh(&mut self, key: String, levels: Vec<Range<u32>>, center: Vec3, radius: f32) {
        self.atlas.meshes.insert(
            key,
            Mesh {
                levels,
                center,
                radius,
            },
        );
    }
    fn node(&mut self, component: Components, position: Vec3, link: Link) {
        self.instances.push((
            component,
            Transform {
                position,
                ..Default::default()
            },
            link,
        ));
    }
    fn shape(&mut self, key: String, start: u32, center: Vec3, radius: f32) {
        self.mesh(
            key,
            std::iter::once(start..self.end()[1]).collect(),
            center,
            radius,
        );
    }
    pub fn permanent(g: &Game, plan: &Plan) -> Result<Self> {
        let mut b = Self::default();
        let look = g.look.as_ref().unwrap();
        let at = Vec3::ZERO;
        let mat = |id: &str, d: &str| Self::surface(plan, look, id, d);
        for (file, a) in &g.cast.actors {
            let [v, mut first] = b.end();
            let mut levels = vec![];
            for &n in &a.levels {
                levels.push(first..first + n as u32);
                first += n as u32;
            }
            // Remap the actor's canonical slots into this project's recipe.
            let slots = crate::cast::ACTOR_MATERIALS.map(|name| mat(name, name).ok());
            b.vertices.reserve(a.mesh.len());
            for vertex in a.mesh.as_chunks::<68>().0 {
                let slot = f32::from_le_bytes(vertex[44..48].try_into()?) as usize;
                let remap = slots[slot].with_context(|| {
                    format!(
                        "{file}: missing material {}",
                        crate::cast::ACTOR_MATERIALS[slot]
                    )
                })?;
                b.vertices.extend_from_slice(&vertex[..44]);
                b.vertices.extend((remap as f32).to_le_bytes());
                b.vertices.extend_from_slice(&vertex[48..]);
            }
            for i in &a.indices {
                b.index(v + i)
            }
            b.mesh(
                format!("rig-{file}"),
                levels,
                Vec3::Y * a.rig.height * 0.5,
                a.rig.height * 0.9,
            );
        }
        for (id, file) in &look.actors {
            b.node(
                Components {
                    mesh: Some(format!("rig-{file}")),
                    ..Default::default()
                },
                at,
                Link::Character(id.clone()),
            );
        }
        let mut shadows = 0;
        for (id, o) in &g.config.objects {
            if look.actors.contains_key(id) {
                continue;
            }
            let key = format!("world-{id}");
            let first = b.end()[1];
            let slot = mat(id, "stone")?;
            let color = linear(o.color);
            b.solid(at, o.size, color, slot);
            if matches!(o.kind, Kind::Wall | Kind::Beacon | Kind::Crate | Kind::Gate) {
                for side in [-1., 1.] {
                    b.solid(
                        Vec3::Y * side * o.size.y * 0.44,
                        vec3(o.size.x + 0.032, 0.055, o.size.z + 0.032),
                        color * 0.65,
                        mat(id, "metal")?,
                    );
                }
            }
            b.shape(key.clone(), first, at, o.size.length() * 0.56 + 0.1);
            let casts = matches!(o.kind, Kind::Wall | Kind::Gate | Kind::Hurdle | Kind::Crate)
                && shadows < 32;
            shadows += casts as usize;
            b.node(
                Components {
                    mesh: Some(key),
                    solid: casts.then_some(o.size),
                    data: json!({"albedo":color}),
                    ..Default::default()
                },
                at,
                Link::Object(id.clone()),
            );
            if matches!(o.kind, Kind::Item | Kind::Beacon) {
                b.node(
                    Components {
                        light: Some(Point {
                            color: color * 4.,
                            range: 4.,
                            shadow: true,
                        }),
                        ..Default::default()
                    },
                    at,
                    Link::Light(id.clone()),
                );
                b.node(
                    Components {
                        effect: Some(Particle {
                            name: "sparks".into(),
                            target: Vec3::Y * 1.4,
                            repeat: true,
                            seed: 7,
                        }),
                        ..Default::default()
                    },
                    at,
                    Link::Sparks(id.clone()),
                );
            }
        }
        // Submit the large ground receiver after opaque characters and
        // architecture. Omit the five hidden faces of a box at ground level.
        let [v, first] = b.end();
        let ground = mat("ground", "soil")?;
        for [x, z] in [[-80., -80.], [-80., 80.], [80., 80.], [80., -80.]] {
            b.vertex(
                vec3(x, -0.005, z),
                Vec3::Y,
                [x, z],
                vec3(0.18, 0.24, 0.155),
                ground,
            );
        }
        for j in [0, 1, 2, 0, 2, 3] {
            b.index(v + j)
        }
        b.shape("ground".into(), first, at, -1.);
        b.node(
            Components {
                mesh: Some("ground".into()),
                ..Default::default()
            },
            at,
            Link::Ground,
        );
        for l in &look.lights {
            let p = g
                .state
                .local(glam::DVec2::new(l.position.x as f64, l.position.z as f64))
                .with_y(l.position.y);
            b.node(
                Components {
                    light: Some(Point {
                        color: l.color,
                        range: l.range,
                        shadow: l.shadow,
                    }),
                    ..Default::default()
                },
                p,
                Link::Still,
            );
        }
        b.atlas.effects.insert(
            "sparks".into(),
            Emitter {
                color: vec3(4., 1.12, 0.14),
                spread: 0.91,
                duration: 1.4,
            },
        );
        b.atlas.effects.insert(
            "rain".into(),
            Emitter {
                color: vec3(0.37, 0.51, 0.67),
                spread: 7.,
                duration: 0.65,
            },
        );
        b.node(
            Components {
                effect: Some(Particle {
                    name: "rain".into(),
                    target: vec3(-0.6, -8., 0.4),
                    repeat: true,
                    seed: 1,
                }),
                ..Default::default()
            },
            at,
            Link::Rain,
        );
        b.atlas.validate(b.end()[1])?;
        Ok(b)
    }
    pub fn scenery(g: &Game, plan: &Plan, base: [u32; 2]) -> Result<Self> {
        let mut b = Self {
            offset: base,
            ..Default::default()
        };
        let mut keys = BTreeMap::new();
        let look = g.look.as_ref().unwrap();
        for (_, page) in g.pages.active() {
            for p in &page.props {
                let slot = Self::surface(plan, look, &p.id, "stone")?;
                let model = p.model.as_deref();
                let sig = (
                    model,
                    p.size.to_array().map(f32::to_bits),
                    slot,
                    if model.is_some() { [0; 3] } else { p.color },
                );
                let center = g.state.local(p.at) + Vec3::Y * p.y;
                let key = if let Some(name) = keys.get(&sig) {
                    String::clone(name)
                } else {
                    let key = format!("page-{}", keys.len());
                    let first = b.end()[1];
                    let mut radius = 0f32;
                    if let Some(path) = model {
                        let model = &page.models[path];
                        for ((t, _), vertices) in model
                            .triangles
                            .iter()
                            .zip(model.vertices.as_chunks::<3>().0)
                        {
                            let a = t.map(|q| q * p.size);
                            let normal = (a[1] - a[0])
                                .cross(a[2] - a[0])
                                .try_normalize()
                                .unwrap_or(Vec3::Y);
                            for (q, vertex) in a.into_iter().zip(vertices) {
                                radius = radius.max(q.length());
                                b.index(b.end()[0]);
                                // Inverse transpose for anisotropically scaled props.
                                let n = (vertex.normal / p.size).try_normalize().unwrap_or(normal);
                                b.vertex(q, n, vertex.uv, vertex.pigment, slot);
                            }
                        }
                    } else {
                        radius = p.size.length();
                        b.solid(Vec3::Y * p.size.y * 0.5, p.size, linear(p.color), slot);
                    }
                    b.shape(key.clone(), first, Vec3::ZERO, radius + 0.1);
                    keys.insert(sig, key.clone());
                    key
                };
                b.node(
                    Components {
                        mesh: Some(key),
                        ..Default::default()
                    },
                    center,
                    Link::Still,
                );
            }
        }
        Ok(b)
    }
}
fn linear(rgb: [u8; 3]) -> Vec3 {
    let x = Vec3::from_array(rgb.map(|x| x as f32 / 255.));
    x * x
}

pub(super) type Nodes = Vec<(Components, Transform, Link)>;
pub(super) struct Layout {
    pub graph: Graph<Components>,
    pub actors: BTreeMap<String, String>,
    pub rooms: Option<Rooms>,
    dynamic: Vec<(world_viewer::world::Handle, bool, usize)>,
}
impl Layout {
    pub fn new(g: &Game, permanent: &Nodes, props: &Nodes) -> Result<Self> {
        let mut scene = Prefabs {
            version: 1,
            prefabs: BTreeMap::new(),
            instances: vec![],
        };
        let mut dynamic = vec![];
        let mut actors = BTreeMap::new();
        for (i, (component, t, link)) in permanent.iter().chain(props).enumerate() {
            let id = format!("n{i}");
            if let Link::Character(k) = link {
                actors.insert(k.clone(), format!("{id}/mesh"));
            }
            scene.prefabs.insert(
                id.clone(),
                vec![Node {
                    id: "mesh".into(),
                    local: *t,
                    component: Some(component.clone()),
                    children: vec![],
                }],
            );
            scene.instances.push(Instance {
                id: id.clone(),
                prefab: id,
                local: Default::default(),
                overrides: Default::default(),
            });
        }
        let graph = Graph::new(scene).map_err(anyhow::Error::msg)?;
        for (i, (_, _, link)) in permanent.iter().enumerate() {
            if !matches!(link, Link::Still) {
                dynamic.push((
                    graph.handle(&format!("n{i}")).context("missing node")?,
                    true,
                    i,
                ));
            }
        }
        let rooms: Vec<_> = g
            .config
            .objects
            .values()
            .filter(|o| o.kind == Kind::Room)
            .take(8)
            .map(|o| Room {
                center: g.state.local(o.at) + Vec3::Y * 1.4,
                half_size: vec3(o.size.x, 2.8, o.size.z) * 0.5,
            })
            .collect();
        let rooms = if rooms.is_empty() {
            None
        } else {
            Some(Rooms::new(rooms)?)
        };
        Ok(Self {
            graph,
            dynamic,
            actors,
            rooms,
        })
    }
    pub fn update(&mut self, g: &Game, nodes: &Nodes) -> Result<()> {
        let s = &g.state;
        for (handle, enabled, index) in &mut self.dynamic {
            let link = &nodes[*index].2;
            let mut visible = true;
            let mut yaw = 0.;
            let pos = match link {
                Link::Still => unreachable!(),
                Link::Ground => (s.local(s.at) / 64.).round() * 64.,
                Link::Rain => {
                    visible = g.rain();
                    s.local(s.at) + Vec3::Y * 5.
                }
                Link::Character(k) => {
                    let a = &s.cast[k];
                    visible = !(s.flags.contains(k)
                        && g.config.objects.get(k).is_some_and(|o| o.kind == Kind::Foe));
                    yaw = a.root.yaw;
                    a.root.at
                }
                Link::Light(k) | Link::Object(k) | Link::Sparks(k) => {
                    let o = &g.config.objects[k];
                    let done = s.flags.contains(k);
                    let mut p = s.local(o.position(s.tick)) + Vec3::Y * o.size.y * 0.5;
                    visible = !done || !matches!(o.kind, Kind::Gate | Kind::Item | Kind::Foe);
                    if o.kind == Kind::Item {
                        p.y = 0.76 + 0.11 * (s.tick as f32 * 0.1).sin();
                        yaw = s.tick as f32 * 0.025;
                    }
                    if let Some(held) = s.props.get(k) {
                        p = held.at;
                        yaw = s.prop_yaw.get(k).copied().unwrap_or_default();
                    }
                    if !matches!(link, Link::Object(_)) && o.kind == Kind::Beacon {
                        visible = done;
                        p.y = o.size.y + 0.19;
                    }
                    p
                }
            };
            if visible != *enabled {
                self.graph
                    .set_enabled(*handle, "mesh", visible)
                    .map_err(anyhow::Error::msg)?;
                *enabled = visible;
            }
            if visible {
                self.graph
                    .set_local(
                        *handle,
                        "mesh",
                        Transform {
                            position: pos,
                            yaw_deg: yaw.to_degrees(),
                            scale: 1.,
                        },
                    )
                    .map_err(anyhow::Error::msg)?;
            }
        }
        Ok(())
    }
}
