use super::*;
use glam::Vec3;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Extras {
    gamewright: Bindings,
}
#[derive(Deserialize)]
struct Bindings {
    version: u32,
    triangles: usize,
    cells: usize,
    colliders: Vec<Collider>,
    markers: Vec<Marker>,
}

impl Level {
    /// Load a trusted compiled level. Third-party GLB editors may discard
    /// the extras or leave colliders behind after transforming geometry.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
        let doc = gltf::binary::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
        #[derive(Deserialize)]
        struct Root {
            extras: Extras,
        }
        let data = serde_json::from_slice::<Root>(&doc.json)
            .map_err(|e| format!("expected level bindings: {e}"))?
            .extras
            .gamewright;
        let geometry = crate::rigid::import_painted(bytes)?;
        if data.version != 1
            || !(1..=MAX_CELLS).contains(&data.cells)
            || data.triangles != geometry.mesh.len() / 3
            || data.triangles > MAX_TRIANGLES
            || data.colliders.is_empty()
            || data.colliders.len() > data.cells * 16
            || data.colliders.iter().any(|b| {
                (0..3)
                    .any(|i| b.min[i] >= b.max[i] || !b.min[i].is_finite() || !b.max[i].is_finite())
            })
            || data.markers.iter().any(|m| {
                m.kind.trim().is_empty()
                    || m.kind.len() > 256
                    || m.turn > 3
                    || !(0.0..360.).contains(&m.yaw)
                    || !Vec3::from(m.position).is_finite()
            })
        {
            return Err("invalid level bindings".into());
        }
        Ok(Self {
            terrain: None,
            mesh: geometry.mesh,
            uv: geometry.uv,
            cells: data.cells,
            markers: data.markers,
            marker_sources: vec![],
            solids: data.colliders,
            paint: vec![],
            normals: geometry.normals,
        })
    }

    /// Geometry-independent scene bindings, in metres.
    pub fn metadata(&self) -> Value {
        json!({"version":1,"cells":self.cells,"triangles":self.mesh.len()/3,"colliders":self.solids,"markers":self.markers})
    }
    /// Interleaved XYZ, face normal, RGB and UV. Also embed the scene bindings
    /// in the root extras so a tool can transfer both products together.
    pub fn glb(&self) -> Result<Vec<u8>, String> {
        let n = self.mesh.len();
        if n == 0
            || !n.is_multiple_of(3)
            || self.uv.len() != n
            || !(self.normals.is_empty() || self.normals.len() == n)
        {
            return Err("incomplete level geometry".into());
        }
        let mut buffer = Vec::with_capacity(n * 44);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for (i, (tri, uv)) in self
            .mesh
            .as_chunks::<3>()
            .0
            .iter()
            .zip(self.uv.as_chunks::<3>().0)
            .enumerate()
        {
            let [a, b, c] = tri.map(|v| Vec3::from_slice(&v));
            let face = (b - a)
                .cross(c - a)
                .try_normalize()
                .ok_or("invalid triangle")?;
            for (k, (v, tex)) in tri.iter().zip(uv).enumerate() {
                let normal = match self.normals.get(i * 3 + k) {
                    Some(&n) => Vec3::from(n).try_normalize().unwrap_or(face),
                    None => face,
                };
                let p = Vec3::from_slice(v);
                min = min.min(p);
                max = max.max(p);
                for &f in v[..3]
                    .iter()
                    .chain(normal.as_ref())
                    .chain(&v[3..])
                    .chain(tex)
                {
                    if !f.is_finite() {
                        return Err("non-finite vertex".into());
                    }
                    buffer.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
        let mut accessors = [0, 12, 24, 36].map(|offset| {
            json!({"bufferView":0,"componentType":5126,
            "byteOffset":offset,"count":n,"type":if offset==36{"VEC2"}else{"VEC3"}})
        });
        accessors[0]["min"] = json!(min.to_array());
        accessors[0]["max"] = json!(max.to_array());
        let doc = json!({"asset":{"version":"2.0","generator":"Gamewright"},
            "buffers":[{"uri":"level.bin","byteLength":buffer.len()}],
            "bufferViews":[{"buffer":0,"byteStride":44,"byteLength":buffer.len(),"target":34962}],
            "accessors":accessors,"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"name":"Blockout","mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"COLOR_0":2,"TEXCOORD_0":3}}]}],
            "extras":{"gamewright":self.metadata()}});
        let mut payload = Some(buffer);
        crate::gltf_files::bundle(
            "level.gltf",
            &serde_json::to_vec(&doc).map_err(|e| e.to_string())?,
            |_| payload.take().ok_or_else(|| "unexpected buffer".into()),
        )
    }
}
