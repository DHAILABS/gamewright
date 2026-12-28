//! Embedded binary table decoders for `mw.person` (slice 61):
//! - `data/person_body.bin.z` (`MWPB` v3): 1,621 body vertices, 1,606 smooth-cap faces (1,602 body
//!   + 4 smooth crotch quads around point 850), 125 joints, 7 soft-mass maps, 8 levers.
//! - `data/person_anatomy.bin.z` (`MWPA` v1): sex-specific CC0 pure-quad genital cages (male 1,961
//!   points / 1,946 faces; female 1,893 points / 1,878 faces) tied to the 8-point crotch hole.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use flate2::read::ZlibDecoder;

use crate::math::Vec3;

const BODY_BYTES_Z: &[u8] = include_bytes!("../data/person_body.bin.z");
const ANAT_BYTES_Z: &[u8] = include_bytes!("../data/person_anatomy.bin.z");
const BODY_MAGIC: &[u8; 8] = b"MWPB\x03\x00\x00\x00";
const ANAT_MAGIC: &[u8; 8] = b"MWPA\x01\x00\x00\x00";
const UNIT_SCALE: f64 = 1e-5; // 0.01 mm integers -> metres
const MASS_SCALE: f64 = 1e-4; // 0..10000 -> 0..1

#[derive(Debug, Clone)]
pub struct LeverTable {
    pub name: String,
    pub sex_mask: u8, // bit 0 = male, bit 1 = female
    pub base: f64,
    pub steps: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct SexLeverData {
    pub vert_deltas: Vec<Vec<Vec3>>,
    pub joint_deltas: Option<Vec<Vec<Vec3>>>,
}

#[derive(Debug, Clone)]
pub struct SexData {
    pub base_verts: Vec<Vec3>,
    pub base_joints: Vec<Vec3>,
    pub lever_data: Vec<Option<SexLeverData>>,
}

#[derive(Debug)]
pub struct PersonBodyData {
    pub n_verts: usize,
    pub n_tied: usize,
    pub n_body_faces: usize,
    /// All 1,606 smooth-cap faces: `[..n_body_faces]` are the 1,602 non-genital body faces,
    /// `[n_body_faces..]` are the 4 smooth crotch cap quads around vertex 850.
    pub faces: Vec<Vec<usize>>,
    pub eye_l: Vec<usize>,
    pub lid_l: Vec<usize>,
    pub eye_r: Vec<usize>,
    pub lid_r: Vec<usize>,
    pub hole_loop: Vec<usize>,
    pub part_names: Vec<String>,
    pub region_names: Vec<String>,
    pub point_part: Vec<u8>,
    pub point_region: Vec<u8>,
    pub joint_names: Vec<String>,
    pub joint_index: HashMap<String, usize>,
    pub mass_maps: HashMap<String, Vec<f64>>,
    pub levers: Vec<LeverTable>,
    pub lever_index: HashMap<String, usize>,
    pub male: SexData,
    pub female: SexData,
}

#[derive(Debug, Clone)]
pub struct SexAnatomyPatch {
    pub n_total: usize,
    /// Genital pure-quad faces appended after `body_data().faces[..n_body_faces]`.
    pub gen_faces: Vec<Vec<usize>>,
    pub hole_ids: [usize; 8],
    pub free_ids: Vec<usize>,
    pub base_len: [f64; 2],
    /// `[free_idx][8]` harmonic membrane weights over `hole_ids`.
    pub weights: Vec<[f64; 8]>,
    /// `[free_idx]` offset in the scaled local hole frame `[Ex, Ev, En]`.
    pub offsets: Vec<Vec3>,
}

#[derive(Debug)]
pub struct PersonAnatomyData {
    pub n_body: usize,
    pub reused_point: usize,
    pub male: SexAnatomyPatch,
    pub female: SexAnatomyPatch,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.data.len() {
            return Err(format!(
                "person table: unexpected EOF at {} (need {n}, len {})",
                self.pos,
                self.data.len()
            ));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f64(&mut self) -> Result<f64, String> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u8()? as usize;
        let b = self.read_bytes(len)?;
        std::str::from_utf8(b)
            .map(|s| s.to_string())
            .map_err(|e| format!("person table: invalid UTF-8 string: {e}"))
    }

    fn read_ring(&mut self) -> Result<Vec<usize>, String> {
        let len = self.read_u8()? as usize;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push(self.read_u16()? as usize);
        }
        Ok(out)
    }

    fn read_vec3s_i32(&mut self, count: usize) -> Result<Vec<Vec3>, String> {
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let x = (self.read_i32()? as f64) * UNIT_SCALE;
            let y = (self.read_i32()? as f64) * UNIT_SCALE;
            let z = (self.read_i32()? as f64) * UNIT_SCALE;
            out.push(Vec3::new(x, y, z));
        }
        Ok(out)
    }

    fn read_vec3s_i16(&mut self, count: usize) -> Result<Vec<Vec3>, String> {
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let x = (self.read_i16()? as f64) * UNIT_SCALE;
            let y = (self.read_i16()? as f64) * UNIT_SCALE;
            let z = (self.read_i16()? as f64) * UNIT_SCALE;
            out.push(Vec3::new(x, y, z));
        }
        Ok(out)
    }
}

fn decode_body_data() -> Result<PersonBodyData, String> {
    let mut decoder = ZlibDecoder::new(BODY_BYTES_Z);
    let mut raw = Vec::with_capacity(810_000);
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| format!("person_body.bin.z: zlib decode failed: {e}"))?;

    let mut cur = Cursor::new(&raw);
    let magic = cur.read_bytes(8)?;
    if magic != BODY_MAGIC {
        return Err("person_body.bin: bad magic or version".to_string());
    }
    let n_verts = cur.read_u16()? as usize;
    let n_tied = cur.read_u16()? as usize;
    let n_body_faces = cur.read_u16()? as usize;
    let n_faces = cur.read_u16()? as usize;
    let n_joints = cur.read_u16()? as usize;
    let n_parts = cur.read_u8()? as usize;
    let n_regions = cur.read_u8()? as usize;
    let n_masses = cur.read_u8()? as usize;
    let n_levers = cur.read_u8()? as usize;

    let mut faces = Vec::with_capacity(n_faces);
    for _ in 0..n_faces {
        let m = cur.read_u8()? as usize;
        let mut f = Vec::with_capacity(m);
        for _ in 0..m {
            f.push(cur.read_u16()? as usize);
        }
        faces.push(f);
    }

    let eye_l = cur.read_ring()?;
    let lid_l = cur.read_ring()?;
    let eye_r = cur.read_ring()?;
    let lid_r = cur.read_ring()?;
    let hole_loop = cur.read_ring()?;

    let mut part_names = Vec::with_capacity(n_parts);
    for _ in 0..n_parts {
        part_names.push(cur.read_str()?);
    }
    let mut region_names = Vec::with_capacity(n_regions);
    for _ in 0..n_regions {
        region_names.push(cur.read_str()?);
    }
    let point_part = cur.read_bytes(n_verts)?.to_vec();
    let point_region = cur.read_bytes(n_verts)?.to_vec();

    let mut joint_names = Vec::with_capacity(n_joints);
    let mut joint_index = HashMap::with_capacity(n_joints);
    for idx in 0..n_joints {
        let name = cur.read_str()?;
        joint_index.insert(name.clone(), idx);
        joint_names.push(name);
    }

    let mut mass_maps = HashMap::with_capacity(n_masses);
    for _ in 0..n_masses {
        let name = cur.read_str()?;
        let mut w = Vec::with_capacity(n_verts);
        for _ in 0..n_verts {
            w.push((cur.read_u16()? as f64) * MASS_SCALE);
        }
        mass_maps.insert(name, w);
    }

    let mut levers = Vec::with_capacity(n_levers);
    let mut lever_index = HashMap::with_capacity(n_levers);
    for idx in 0..n_levers {
        let name = cur.read_str()?;
        let sex_mask = cur.read_u8()?;
        let base = cur.read_f32()? as f64;
        let n_steps = cur.read_u8()? as usize;
        let mut steps = Vec::with_capacity(n_steps);
        for _ in 0..n_steps {
            steps.push(cur.read_f32()? as f64);
        }
        lever_index.insert(name.clone(), idx);
        levers.push(LeverTable {
            name,
            sex_mask,
            base,
            steps,
        });
    }

    let mut decode_sex = |sex_bit: u8| -> Result<SexData, String> {
        let base_verts = cur.read_vec3s_i32(n_verts)?;
        let base_joints = cur.read_vec3s_i32(n_joints)?;
        let mut lever_data = Vec::with_capacity(n_levers);
        for lv in &levers {
            if (lv.sex_mask & sex_bit) == 0 {
                lever_data.push(None);
                continue;
            }
            let flags = cur.read_u8()?;
            let c_i16 = (flags & 1) != 0;
            let has_j = (flags & 2) != 0;
            let j_i16 = (flags & 4) != 0;
            let ns = lv.steps.len();
            let mut vert_deltas = Vec::with_capacity(ns);
            for _ in 0..ns {
                vert_deltas.push(if c_i16 {
                    cur.read_vec3s_i16(n_verts)?
                } else {
                    cur.read_vec3s_i32(n_verts)?
                });
            }
            let joint_deltas = if !has_j {
                None
            } else {
                let mut jd = Vec::with_capacity(ns);
                for _ in 0..ns {
                    jd.push(if j_i16 {
                        cur.read_vec3s_i16(n_joints)?
                    } else {
                        cur.read_vec3s_i32(n_joints)?
                    });
                }
                Some(jd)
            };
            lever_data.push(Some(SexLeverData {
                vert_deltas,
                joint_deltas,
            }));
        }
        Ok(SexData {
            base_verts,
            base_joints,
            lever_data,
        })
    };

    let male = decode_sex(1)?;
    let female = decode_sex(2)?;

    if cur.pos != raw.len() {
        return Err(format!(
            "person_body.bin: trailing bytes ({} unread)",
            raw.len() - cur.pos
        ));
    }

    Ok(PersonBodyData {
        n_verts,
        n_tied,
        n_body_faces,
        faces,
        eye_l,
        lid_l,
        eye_r,
        lid_r,
        hole_loop,
        part_names,
        region_names,
        point_part,
        point_region,
        joint_names,
        joint_index,
        mass_maps,
        levers,
        lever_index,
        male,
        female,
    })
}

fn decode_anatomy_data() -> Result<PersonAnatomyData, String> {
    let mut decoder = ZlibDecoder::new(ANAT_BYTES_Z);
    let mut raw = Vec::with_capacity(64_000);
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| format!("person_anatomy.bin.z: zlib decode failed: {e}"))?;

    let mut cur = Cursor::new(&raw);
    let magic = cur.read_bytes(8)?;
    if magic != ANAT_MAGIC {
        return Err("person_anatomy.bin: bad magic or version".to_string());
    }
    let n_body = cur.read_u16()? as usize;
    let reused_point = cur.read_u16()? as usize;

    let mut decode_patch = || -> Result<SexAnatomyPatch, String> {
        let n_total = cur.read_u16()? as usize;
        let n_gen_faces = cur.read_u16()? as usize;
        let n_hole = cur.read_u16()? as usize;
        let n_free = cur.read_u16()? as usize;
        if n_hole != 8 {
            return Err(format!("person_anatomy.bin: expected 8 hole_ids, got {n_hole}"));
        }
        let mut gen_faces = Vec::with_capacity(n_gen_faces);
        for _ in 0..n_gen_faces {
            let m = cur.read_u8()? as usize;
            let mut f = Vec::with_capacity(m);
            for _ in 0..m {
                f.push(cur.read_u16()? as usize);
            }
            gen_faces.push(f);
        }
        let mut hole_ids = [0usize; 8];
        for slot in &mut hole_ids {
            *slot = cur.read_u16()? as usize;
        }
        let mut free_ids = Vec::with_capacity(n_free);
        for _ in 0..n_free {
            free_ids.push(cur.read_u16()? as usize);
        }
        let base_len = [cur.read_f64()?, cur.read_f64()?];
        let mut weights = Vec::with_capacity(n_free);
        for _ in 0..n_free {
            let mut row = [0.0_f64; 8];
            for slot in &mut row {
                *slot = cur.read_f64()?;
            }
            weights.push(row);
        }
        let mut offsets = Vec::with_capacity(n_free);
        for _ in 0..n_free {
            offsets.push(Vec3::new(cur.read_f64()?, cur.read_f64()?, cur.read_f64()?));
        }
        Ok(SexAnatomyPatch {
            n_total,
            gen_faces,
            hole_ids,
            free_ids,
            base_len,
            weights,
            offsets,
        })
    };

    let male = decode_patch()?;
    let female = decode_patch()?;

    if cur.pos != raw.len() {
        return Err(format!(
            "person_anatomy.bin: trailing bytes ({} unread)",
            raw.len() - cur.pos
        ));
    }

    Ok(PersonAnatomyData {
        n_body,
        reused_point,
        male,
        female,
    })
}

static BODY_DATA: OnceLock<PersonBodyData> = OnceLock::new();
static ANAT_DATA: OnceLock<PersonAnatomyData> = OnceLock::new();

pub fn body_data() -> &'static PersonBodyData {
    BODY_DATA.get_or_init(|| decode_body_data().expect("embedded person_body.bin.z must be valid"))
}

pub fn anatomy_data() -> &'static PersonAnatomyData {
    ANAT_DATA
        .get_or_init(|| decode_anatomy_data().expect("embedded person_anatomy.bin.z must be valid"))
}
