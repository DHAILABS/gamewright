//! Portable static terrain geometry. Textures and gameplay stay game-owned.
use super::Patch;
use crate::{landscape::Landscape, renderer::Renderer};
use anyhow::{Result, ensure};
use std::{io::Read, path::Path};
const MAX: usize = 256 << 20;
fn digest(bytes: &[u8]) -> String {
    let mut recipe = gw_assets::fingerprint::Recipe::new("gw.terrain.v1");
    recipe.add("mesh", bytes).unwrap();
    recipe.id()
}
fn length(v: usize, i: usize) -> Result<usize> {
    ensure!(
        v > 0 && v <= MAX / 36 && i > 0 && i <= MAX / 4 && i % 3 == 0,
        "invalid terrain counts"
    );
    let n = 12 + 36 * v + 4 * i + 64;
    ensure!(n <= MAX, "terrain exceeds 256 MiB");
    Ok(n)
}
fn valid(v: &[[f32; 9]], i: &[u32]) -> Result<()> {
    ensure!(
        v.iter().flatten().all(|v| v.is_finite()) && i.iter().all(|&j| (j as usize) < v.len()),
        "invalid terrain geometry"
    );
    Ok(())
}
/// Save the same vertex and index slices passed to Landscape::replace.
pub fn bake(path: impl AsRef<Path>, vertices: &[[f32; 9]], indices: &[u32]) -> Result<()> {
    let n = length(vertices.len(), indices.len())?;
    valid(vertices, indices)?;
    let mut data = Vec::with_capacity(n);
    data.extend(b"GWT1");
    data.extend((vertices.len() as u32).to_le_bytes());
    data.extend((indices.len() as u32).to_le_bytes());
    for x in vertices.iter().flatten() {
        data.extend(x.to_le_bytes());
    }
    for i in indices {
        data.extend(i.to_le_bytes());
    }
    data.extend(digest(&data).as_bytes());
    gw_assets::cache::publish(path.as_ref(), &data)?;
    Ok(())
}
impl Patch {
    /// Load offline terrain. Preserves layer IDs, water, vertex colours and UVs.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let mut data = vec![];
        std::fs::File::open(path)?
            .take(MAX as u64 + 1)
            .read_to_end(&mut data)?;
        Self::decode(&data)
    }
    fn decode(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 76 && data.starts_with(b"GWT1"),
            "invalid terrain header"
        );
        let u = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        let (v, i) = (u(4) as usize, u(8) as usize);
        ensure!(data.len() == length(v, i)?, "terrain length mismatch");
        let (body, hash) = data.split_at(data.len() - 64);
        ensure!(digest(body).as_bytes() == hash, "terrain checksum mismatch");
        let vertices: Vec<_> = (0..v)
            .map(|j| std::array::from_fn(|k| f32::from_bits(u(12 + j * 36 + k * 4))))
            .collect();
        let indices: Vec<_> = (0..i).map(|j| u(12 + v * 36 + j * 4)).collect();
        valid(&vertices, &indices)?;
        Ok(Self {
            vertices,
            indices,
            vegetation: vec![],
        })
    }
}
impl Landscape {
    pub fn replace_baked(&mut self, r: &Renderer, path: impl AsRef<Path>) -> Result<()> {
        let mesh = Patch::load(path)?;
        self.replace(r, &mesh.vertices, &mesh.indices);
        Ok(())
    }
}
#[test]
fn bake_reload_and_corruption() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("moor.gwt");
    let mut verts = [[0.; 9]; 3];
    verts[0][6] = crate::landscape::water_layer(3.);
    verts[2][8] = -0.25;
    bake(&path, &verts, &[0, 1, 2])?;
    assert_eq!(Patch::load(&path)?.vertices, verts);
    let mut bytes = std::fs::read(&path)?;
    for n in 0..bytes.len() {
        assert!(Patch::decode(&bytes[..n]).is_err());
    }
    bytes[17] ^= 1;
    assert!(Patch::decode(&bytes).is_err());
    assert!(bake(&path, &verts, &[0, 1, 3]).is_err());
    assert_eq!(Patch::load(path)?.indices, [0, 1, 2]);
    Ok(())
}
