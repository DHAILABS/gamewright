//! Local-space glTF weight animation for a mesh without a skeleton. The
//! host retains its materials, transform and UVs while replacing the vertex
//! attributes of the selected primitive. Sampling never deforms the rest pose.
use crate::animation::tracks::{Key, Mode, Tracks};
use glam::Vec3;
use std::collections::BTreeMap;

struct Target {
    position: Vec<(u32, [f32; 3])>,
    normal: Option<Vec<(u32, [f32; 3])>>,
}
pub struct Mesh {
    rest: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    indices: Vec<u32>,
    keys: Vec<Target>,
    names: Vec<String>,
    pub animation: Tracks,
}
pub struct Sample {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}
impl Mesh {
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }
    pub fn load(
        bytes: &[u8],
        node_name: &str,
        primitive: usize,
        clip: &str,
    ) -> Result<Self, String> {
        use gltf::animation::{Interpolation, Property, util::ReadOutputs};
        let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let data = doc.blob.as_deref().ok_or("missing GLB payload")?;
        let read = |b: gltf::Buffer<'_>| (b.index() == 0).then_some(data);
        let mut nodes = doc.nodes().filter(|n| n.name() == Some(node_name));
        let node = nodes.next().ok_or("missing target node")?;
        if nodes.next().is_some() || node.skin().is_some() {
            return Err("expected one rigid target".into());
        }
        let mesh = node.mesh().ok_or("missing target mesh")?;
        let p = mesh
            .primitives()
            .nth(primitive)
            .ok_or("missing primitive")?;
        if p.mode() != gltf::mesh::Mode::Triangles {
            return Err("expected triangles".into());
        }
        let reader = p.reader(read);
        let rest: Vec<Vec3> = reader
            .read_positions()
            .ok_or("missing positions")?
            .map(Vec3::from)
            .collect();
        let n = u32::try_from(rest.len()).map_err(|_| "too many positions")?;
        let normals = reader
            .read_normals()
            .map(|v| v.map(Vec3::from).collect::<Vec<_>>());
        let indices: Vec<u32> = reader
            .read_indices()
            .map_or_else(|| (0..n).collect(), |i| i.into_u32().collect());
        if rest.is_empty()
            || indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || indices.iter().any(|&i| i >= n)
            || rest.iter().any(|v| !v.is_finite())
            || normals
                .as_ref()
                .is_some_and(|v| v.len() != rest.len() || v.iter().any(|n| !n.is_finite()))
        {
            return Err("invalid geometry".into());
        }
        let mut keys = vec![];
        for target in p.morph_targets() {
            let deltas = |a: gltf::Accessor<'_>| crate::skin::deltas(&a, data, n);
            keys.push(Target {
                position: target
                    .positions()
                    .map(deltas)
                    .transpose()?
                    .unwrap_or_default(),
                normal: target.normals().map(deltas).transpose()?,
            });
        }
        if keys.is_empty() {
            return Err("no shape keys".into());
        }
        let extras = mesh
            .extras()
            .as_ref()
            .map(|s| serde_json::from_str::<serde_json::Value>(s.get()))
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let names: Vec<String> = if let Some(labels) = extras.get("targetNames") {
            serde_json::from_value(labels.clone()).map_err(|e| e.to_string())?
        } else {
            (0..keys.len()).map(|i| format!("target_{i}")).collect()
        };
        if names.len() != keys.len() {
            return Err("shape name count mismatch".into());
        }
        let mut channels = doc
            .animations()
            .filter(|a| a.name() == Some(clip))
            .flat_map(|a| a.channels())
            .filter(|c| {
                c.target().node().index() == node.index()
                    && c.target().property() == Property::MorphTargetWeights
            });
        let channel = channels.next().ok_or("missing weight channel")?;
        if channels.next().is_some() {
            return Err("ambiguous weight animation".into());
        }
        let mode = match channel.sampler().interpolation() {
            Interpolation::Step => Mode::Hold,
            Interpolation::Linear => Mode::Linear,
            Interpolation::CubicSpline => Mode::Cubic,
        };
        let channel_reader = channel.reader(read);
        let times = channel_reader
            .read_inputs()
            .ok_or("missing shape times")?
            .collect::<Vec<_>>();
        let Some(ReadOutputs::MorphTargetWeights(weights)) = channel_reader.read_outputs() else {
            return Err("expected shape weights".into());
        };
        let values = weights.into_f32().collect::<Vec<_>>();
        let width = keys.len();
        let stride = if matches!(mode, Mode::Cubic) {
            3 * width
        } else {
            width
        };
        if times.len().checked_mul(stride) != Some(values.len()) {
            return Err("invalid weight count".into());
        }
        let mut tracks = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            let curve = times
                .iter()
                .zip(values.chunks_exact(stride))
                .map(|(&at, frame)| {
                    let (incoming, value, outgoing) = if stride == width {
                        (0., frame[i], 0.)
                    } else {
                        (frame[i], frame[width + i], frame[2 * width + i])
                    };
                    Key {
                        at,
                        value,
                        mode,
                        incoming,
                        outgoing,
                    }
                })
                .collect();
            if tracks.insert(name.clone(), curve).is_some() {
                return Err(format!("duplicate target {name}"));
            }
        }
        Ok(Self {
            rest,
            normals,
            indices,
            keys,
            names,
            animation: Tracks::new(tracks)?,
        })
    }

    pub fn sample(&self, seconds: f32) -> Option<Sample> {
        let weights = self.animation.sample(seconds)?;
        let mut positions = self.rest.clone();
        let mut normals = self.normals.clone();
        for (target, name) in self.keys.iter().zip(&self.names) {
            let weight = *weights.get(name.as_str())?;
            if weight == 0. {
                continue;
            }
            for &(i, d) in &target.position {
                positions[i as usize] += Vec3::from(d) * weight;
            }
            match (&mut normals, &target.normal) {
                (Some(n), Some(turns)) => {
                    for &(i, d) in turns {
                        n[i as usize] += Vec3::from(d) * weight;
                    }
                }
                _ => normals = None,
            }
        }
        if positions.iter().any(|p| !p.is_finite()) {
            return None;
        }
        let mut normals = normals.unwrap_or_else(|| {
            let mut n = vec![Vec3::ZERO; positions.len()];
            for face in self.indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|j| positions[j as usize]);
                let v = (b - a).cross(c - a);
                for &i in face {
                    n[i as usize] += v
                }
            }
            n
        });
        for normal in &mut normals {
            *normal = normal.normalize_or(Vec3::Y)
        }
        Some(Sample { positions, normals })
    }
}

#[test]
fn animate_a_rigid_fold_from_glb() {
    use serde_json::json;
    let bin: Vec<u8> = [
        0f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 2., 0., 2., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect();
    let mut text=json!({
        "asset":{"version":"2.0"},"buffers":[{"byteLength":88}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36},
        {"buffer":0,"byteOffset":72,"byteLength":8},{"buffer":0,"byteOffset":80,"byteLength":8}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
        {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[0,0,2]},
        {"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[2]},
        {"bufferView":3,"componentType":5126,"count":2,"type":"SCALAR"}],
        "nodes":[{"name":"paper","mesh":0}],
        "meshes":[{"extras":{"targetNames":["bend"]},"primitives":[{"attributes":{"POSITION":0},"targets":[{"POSITION":1}]}]}],
        "animations":[{"name":"fold","channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}],
            "samplers":[{"input":2,"output":3,"interpolation":"LINEAR"}]}]
    }).to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2u32.to_le_bytes());
    bytes.extend(((28 + text.len() + bin.len()) as u32).to_le_bytes());
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(text);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(bin);
    let mesh = Mesh::load(&bytes, "paper", 0, "fold").unwrap();
    assert_eq!(mesh.animation.value("bend", 1.), Some(0.5));
    let mid = mesh.sample(1.).unwrap();
    assert_eq!(mid.positions[2], Vec3::new(0., 1., 1.));
    assert!(mid.normals[0].y < -0.7);
    assert_eq!(mesh.sample(0.).unwrap().positions[2], Vec3::Y);
    assert!(Mesh::load(&bytes, "paper", 0, "missing").is_err());
}
