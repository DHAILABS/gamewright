//! Lossless, indexed flat rigid mesh. Original triangle order and bit-exact
//! floats are retained. Attribute and index deltas use unsigned varints.
use crate::{
    package::{Builder, Package},
    rigid::Mesh,
};
use std::collections::{BTreeMap, HashMap};
const LIMIT: usize = 2_000_000;
const KIND: &str = "gw.rigid.indexed.v1";
fn put(out: &mut Vec<u8>, mut x: u32) {
    while x >= 128 {
        out.push(x as u8 | 128);
        x >>= 7;
    }
    out.push(x as u8);
}
fn take(bytes: &mut &[u8]) -> Result<u32, String> {
    let mut x = 0;
    for shift in (0..=28).step_by(7) {
        let (&v, rest) = bytes.split_first().ok_or("truncated varint")?;
        *bytes = rest;
        if shift == 28 && v > 15 {
            return Err("varint exceeds 32 bits".into());
        }
        x |= u32::from(v & 127) << shift;
        if v < 128 {
            return Ok(x);
        }
    }
    Err("invalid varint".into())
}
pub fn encode(vertices: &[[f32; 6]]) -> Result<Vec<u8>, String> {
    if vertices.is_empty()
        || vertices.len() > LIMIT
        || !vertices.len().is_multiple_of(3)
        || !vertices.iter().flatten().all(|x| x.is_finite())
    {
        return Err("invalid rigid mesh".into());
    }
    let mut lookup = HashMap::new();
    let mut unique = vec![];
    let mut indices = vec![];
    for v in vertices {
        let bits = v.map(f32::to_bits);
        let idx = *lookup.entry(bits).or_insert_with(|| {
            unique.push(bits);
            unique.len() as u32 - 1
        });
        indices.push(idx);
    }
    let mut out = b"GWM1".to_vec();
    put(&mut out, unique.len() as u32);
    put(&mut out, indices.len() as u32);
    let mut prev = [0; 6];
    for vertex in unique {
        for i in 0..6 {
            put(&mut out, vertex[i] ^ prev[i]);
        }
        prev = vertex;
    }
    let mut last = 0;
    for i in indices {
        let d = i as i32 - last;
        put(&mut out, ((d << 1) ^ (d >> 31)) as u32);
        last = i as i32;
    }
    Ok(out)
}
pub fn decode(bytes: &[u8]) -> Result<Mesh, String> {
    let mut input = bytes.strip_prefix(b"GWM1").ok_or("unknown mesh version")?;
    let n = take(&mut input)? as usize;
    let count = take(&mut input)? as usize;
    if n == 0
        || n > count
        || count > LIMIT
        || !count.is_multiple_of(3)
        || input.len() < 6 * n + count
    {
        return Err("invalid mesh dimensions".into());
    }
    let mut unique = Vec::with_capacity(n);
    let mut prev = [0; 6];
    for _ in 0..n {
        for p in &mut prev {
            *p ^= take(&mut input)?;
        }
        let v = prev.map(f32::from_bits);
        if !v.iter().all(|x| x.is_finite()) {
            return Err("non-finite vertex".into());
        }
        unique.push(v);
    }
    let mut out = Mesh::with_capacity(count);
    let mut last = 0i32;
    for _ in 0..count {
        let v = take(&mut input)?;
        let delta = (v >> 1) as i32 ^ -((v & 1) as i32);
        last = last.checked_add(delta).ok_or("index overflow")?;
        out.push(*unique.get(last as usize).ok_or("index out of range")?);
    }
    if !input.is_empty() {
        return Err("unconsumed mesh bytes".into());
    }
    Ok(out)
}
impl Builder {
    pub fn rigid(&mut self, name: &str, glb: &[u8]) -> Result<(), String> {
        self.add(name, KIND, &crate::rigid::key(glb), BTreeMap::new(), || {
            let mesh = crate::rigid::import(glb)?;
            Ok(BTreeMap::from([("geometry".into(), encode(&mesh)?)]))
        })
    }
}
impl Package {
    pub fn rigid(&self, name: &str) -> Result<Mesh, String> {
        if self.entry(name)?.kind != KIND {
            return Err("wrong package type".into());
        }
        decode(&self.load(name, "geometry")?)
    }
}
#[test]
fn compact_round_trip_and_truncation() {
    let mesh = [
        [0., 0., -0., 1., 0., 0.],
        [1., 0., 0., 1., 0., 0.],
        [0., 1., 0., 1., 0., 0.],
    ]
    .repeat(80);
    let bytes = encode(&mesh).unwrap();
    assert!(bytes.len() < mesh.len() * 2);
    let restored = decode(&bytes).unwrap();
    assert_eq!(mesh, restored);
    assert!(restored[0][2].is_sign_negative());
    for i in 0..bytes.len() {
        assert!(decode(&bytes[..i]).is_err());
    }
    let mut corrupt = bytes.clone();
    *corrupt.last_mut().unwrap() = 127;
    assert!(decode(&corrupt).is_err());
}
