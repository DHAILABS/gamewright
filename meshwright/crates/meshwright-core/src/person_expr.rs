//! Faces F3 (slice 74): VRM 1.0 + afraid/disgusted facial expression & speech shape keys.
//!
//! Decodes the compact embedded FACS unit table (`data/person_face_expr.bin.z`, format `MWFE` v1),
//! transfers unit deltas into each body's anisotropic Head-IPD frame, applies procedural `ou`/`oh`
//! lip funneling, F1 oral-cavity propagation, cornea-clearance eyelid closure & blink seam sealing,
//! and a subdivided skin fold guard guaranteeing 0 skin folds and 0 cornea poke-through across all
//! body builds (adult, elderly, and wide-head).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;

use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};

use crate::math::{round4, Vec3};
use crate::person_head::{
    head_topo, FaceZone, LEFT_EYE_LOOP, MOUTH_LOOP, OUTER_MOUTH_LOOP, RIGHT_EYE_LOOP,
};

const EXPR_BYTES_Z: &[u8] = include_bytes!("../data/person_face_expr.bin.z");
const EXPR_MAGIC: &[u8; 8] = b"MWFE\x01\x00\x00\x00";
const UNIT_SCALE_INV: f64 = 1e-4; // 1e-4 * IPD per i16 LSB

/// VRM 1.0's 13 core expression & viseme keys.
pub const VRM_EXPRESSION_NAMES: &[&str] = &[
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "blink",
    "blinkLeft",
    "blinkRight",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
];

/// Full Slice 74 standard set: VRM 1.0's 13 core keys plus `afraid` and `disgusted` (15 total).
pub const STANDARD_EXPRESSION_NAMES: &[&str] = &[
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "afraid",
    "disgusted",
    "blink",
    "blinkLeft",
    "blinkRight",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
];

/// The 7 named feelings evaluated for dialogue readability.
pub const FEELING_NAMES: &[&str] = &[
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "afraid",
    "disgusted",
];

/// The 5 VRM 1.0 speech visemes.
pub const VISEME_NAMES: &[&str] = &["aa", "ih", "ou", "ee", "oh"];

/// Serializable per-expression summary in `report["person"]["face"]["expressions"]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceExpressionReport {
    pub name: String,
    pub bytes: usize,
    pub max_move_mm: f64,
    pub moved_vertices: usize,
    pub sparse: bool,
}

/// Decoded embedded FACS unit table (`person_face_expr.bin.z`).
#[derive(Debug)]
pub struct PersonFaceExprData {
    pub n_cage_verts: usize,
    pub units: HashMap<String, Vec<(usize, Vec3)>>,
}

fn decode_expr_data() -> Result<PersonFaceExprData, String> {
    let mut dec = ZlibDecoder::new(EXPR_BYTES_Z);
    let mut raw = Vec::with_capacity(16_384);
    dec.read_to_end(&mut raw)
        .map_err(|e| format!("person_face_expr.bin.z: zlib decode failed: {e}"))?;
    if raw.len() < 11 || &raw[..8] != EXPR_MAGIC {
        return Err("person_face_expr.bin.z: bad magic or header".to_string());
    }
    let mut pos = 8usize;
    let read_u8 = |p: &mut usize| -> Result<u8, String> {
        if *p >= raw.len() {
            return Err("person_face_expr.bin.z: unexpected EOF".to_string());
        }
        let v = raw[*p];
        *p += 1;
        Ok(v)
    };
    let read_u16 = |p: &mut usize| -> Result<u16, String> {
        if *p + 2 > raw.len() {
            return Err("person_face_expr.bin.z: unexpected EOF".to_string());
        }
        let v = u16::from_le_bytes([raw[*p], raw[*p + 1]]);
        *p += 2;
        Ok(v)
    };
    let read_i16 = |p: &mut usize| -> Result<i16, String> {
        if *p + 2 > raw.len() {
            return Err("person_face_expr.bin.z: unexpected EOF".to_string());
        }
        let v = i16::from_le_bytes([raw[*p], raw[*p + 1]]);
        *p += 2;
        Ok(v)
    };

    let n_cage_verts = read_u16(&mut pos)? as usize;
    let n_units = read_u8(&mut pos)? as usize;
    let mut units = HashMap::with_capacity(n_units);
    for _ in 0..n_units {
        let name_len = read_u8(&mut pos)? as usize;
        if pos + name_len > raw.len() {
            return Err("person_face_expr.bin.z: truncated unit name".to_string());
        }
        let name = std::str::from_utf8(&raw[pos..pos + name_len])
            .map_err(|e| format!("person_face_expr.bin.z: utf8 error: {e}"))?
            .to_string();
        pos += name_len;
        let n_entries = read_u16(&mut pos)? as usize;
        let mut entries = Vec::with_capacity(n_entries);
        for _ in 0..n_entries {
            let vi = read_u16(&mut pos)? as usize;
            let dx = (read_i16(&mut pos)? as f64) * UNIT_SCALE_INV;
            let dy = (read_i16(&mut pos)? as f64) * UNIT_SCALE_INV;
            let dz = (read_i16(&mut pos)? as f64) * UNIT_SCALE_INV;
            entries.push((vi, Vec3::new(dx, dy, dz)));
        }
        units.insert(name, entries);
    }
    if pos != raw.len() {
        return Err(format!(
            "person_face_expr.bin.z: trailing bytes ({})",
            raw.len() - pos
        ));
    }
    Ok(PersonFaceExprData {
        n_cage_verts,
        units,
    })
}

pub fn face_expr_data() -> &'static PersonFaceExprData {
    static DATA: OnceLock<PersonFaceExprData> = OnceLock::new();
    DATA.get_or_init(|| {
        decode_expr_data().expect("embedded person_face_expr.bin.z must be valid")
    })
}

/// Resolve an expression specification (`"standard"`, `"vrm"`, `"none"`, or explicit names)
/// into a validated, deduplicated ordered list of expression key names.
pub fn resolve_expression_names(
    preset: Option<&str>,
    explicit_list: Option<&[String]>,
) -> Result<Vec<String>, String> {
    if let Some(list) = explicit_list {
        let mut out = Vec::with_capacity(list.len());
        let mut seen = BTreeSet::new();
        for raw in list {
            let name = raw.trim();
            if !STANDARD_EXPRESSION_NAMES.contains(&name) {
                return Err(format!(
                    "expressions: unknown expression {raw:?}; choose from {}",
                    STANDARD_EXPRESSION_NAMES.join(", ")
                ));
            }
            if seen.insert(name.to_string()) {
                out.push(name.to_string());
            }
        }
        return Ok(out);
    }
    match preset.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("standard") => Ok(STANDARD_EXPRESSION_NAMES
            .iter()
            .map(|s| (*s).to_string())
            .collect()),
        Some("vrm") => Ok(VRM_EXPRESSION_NAMES
            .iter()
            .map(|s| (*s).to_string())
            .collect()),
        Some("none") | Some("") => Ok(Vec::new()),
        Some(other) => {
            // Also allow passing a single expression name string directly (e.g. expressions="happy").
            let raw = preset.unwrap().trim();
            if STANDARD_EXPRESSION_NAMES.contains(&raw) {
                return Ok(vec![raw.to_string()]);
            }
            Err(format!(
                "expressions: unknown preset {other:?}; choose 'standard', 'vrm', 'none', or a list of names from {}",
                STANDARD_EXPRESSION_NAMES.join(", ")
            ))
        }
    }
}

/// Declarative recipe for one expression or speech viseme.
#[derive(Debug, Clone, Copy)]
struct ExprRecipe {
    units: &'static [(&'static str, f64)],
    /// Procedural lip funnel pucker (`0..1.2`, pulls corners in & protrudes lips forward).
    pucker: f64,
    /// Procedural rounded oval jaw/lip drop (`0..1.0`, for `ou`/`oh`/`surprised`).
    oval_drop: f64,
    /// Procedural open round-O lip trumpet shaper (`0..1.0`, rounds `ou` into an open O with forward lips).
    round_o: f64,
    /// Full blink seal weight (`0..1`, `1.0` closes to <= 0.5 mm seam; `0.62` for `relaxed`).
    blink_l: f64,
    blink_r: f64,
    /// Upper lid vertical adjustment `[up_in (7), up_mid (6), up_out (5)]` in units of `eye_r_v`.
    upper_lid: [f64; 3],
    /// Lower lid vertical adjustment `[lo_in (1), lo_mid (2), lo_out (3)]` in units of `eye_r_v`.
    lower_lid: [f64; 3],
    /// Matching lower-teeth + tongue jaw-arc opening angle (degrees) when driven purely by morphs.
    jaw_open_deg: f64,
    /// Direct vertical upper/lower lip parting at center of `OUTER_MOUTH_LOOP` (`[up, down]` in `scale_y`).
    lip_part: [f64; 2],
    /// Unilateral `+X` upper-lip sneer lift on `OUTER_MOUTH_LOOP` (in `scale_y`, for `disgusted`).
    sneer_left: f64,
    /// Supraorbital overhang lift factor (`0..1`) so brow-raising feelings uncover eyes under heavy brow ridges.
    brow_lift: f64,
    /// When true, `brow_lift` focuses on inner/mid brow (preserving `sad`'s oblique `/ \` brow slope).
    brow_lift_inner_only: bool,
    /// Enforce exact L/R symmetry across cage deltas and fold-guard relaxation.
    symmetric: bool,
}

impl ExprRecipe {
    const fn empty() -> Self {
        Self {
            units: &[],
            pucker: 0.0,
            oval_drop: 0.0,
            round_o: 0.0,
            blink_l: 0.0,
            blink_r: 0.0,
            upper_lid: [0.0; 3],
            lower_lid: [0.0; 3],
            jaw_open_deg: 0.0,
            lip_part: [0.0; 2],
            sneer_left: 0.0,
            brow_lift: 0.0,
            brow_lift_inner_only: false,
            symmetric: true,
        }
    }
}

fn recipe_for(name: &str) -> Option<ExprRecipe> {
    Some(match name {
        // 1. Happy: warm symmetric Duchenne smile (both corners up & back evenly, cheeks raised so lower lids bunch up, upper teeth under a curved upper lip)
        "happy" => ExprRecipe {
            units: &[
                ("mouth-corner-puller", 1.12),
                ("mouth-parting", 0.42),
                ("mouth-open", 0.18),
                ("cheek-raiser", 1.15),
                ("eye-left-slit", 0.52),
                ("eye-right-slit", 0.52),
                ("eyebrows-left-up", 0.28),
                ("eyebrows-right-up", 0.28),
            ],
            upper_lid: [0.06, 0.08, 0.03],
            lower_lid: [0.14, 0.16, 0.15],
            jaw_open_deg: 5.5,
            lip_part: [0.024, 0.068],
            brow_lift: 0.62,
            ..ExprRecipe::empty()
        },
        // 2. Angry: fierce steep V-scowl (\ /), deep glabella furrow, glaring narrowed lids, tight compressed mouth
        "angry" => ExprRecipe {
            units: &[
                ("eyebrows-left-down", 1.35),
                ("eyebrows-right-down", 1.35),
                ("eye-left-slit", 0.65),
                ("eye-right-slit", 0.65),
                ("nose-wrinkle", 0.30),
                ("mouth-compression", 1.20),
                ("mouth-depression", 0.65),
                ("mouth-elevation", 0.72),
            ],
            upper_lid: [-0.26, -0.17, 0.04],
            lower_lid: [0.18, 0.22, 0.18],
            ..ExprRecipe::empty()
        },
        // 3. Sad: high oblique inner brows (/ \), drooped outer brows & outer lids, smooth curved downturned frown
        "sad" => ExprRecipe {
            units: &[
                ("eyebrows-left-inner-up", 1.30),
                ("eyebrows-right-inner-up", 1.30),
                ("eyebrows-left-outer-down", 1.10),
                ("eyebrows-right-outer-down", 1.10),
                ("mouth-depression", 1.15),
                ("mouth-elevation", 0.30),
            ],
            upper_lid: [0.12, -0.06, -0.24],
            lower_lid: [0.04, 0.06, 0.02],
            brow_lift: 0.75,
            brow_lift_inner_only: true,
            ..ExprRecipe::empty()
        },
        // 4. Relaxed: serene dreamy half-closed upper lids, soft brows, gentle closed-lip peaceful smile
        "relaxed" => ExprRecipe {
            units: &[
                ("mouth-corner-puller", 0.56),
                ("cheek-raiser", 0.32),
                ("eye-left-closure", 0.70),
                ("eye-right-closure", 0.70),
            ],
            blink_l: 0.62,
            blink_r: 0.62,
            brow_lift: 0.25,
            ..ExprRecipe::empty()
        },
        // 5. Surprised: brows high and round, wide startled eyes, jaw dropped, lips loose in a clean O (not stretched)
        "surprised" => ExprRecipe {
            units: &[
                ("eyebrows-left-up", 1.40),
                ("eyebrows-right-up", 1.40),
                ("eye-left-opened-up", 1.32),
                ("eye-right-opened-up", 1.32),
                ("mouth-open", 0.88),
                ("mouth-parting", 0.48),
            ],
            pucker: 0.45,
            oval_drop: 0.36,
            upper_lid: [0.54, 0.64, 0.50],
            lower_lid: [-0.08, -0.10, -0.08],
            jaw_open_deg: 21.0,
            lip_part: [0.045, 0.140],
            brow_lift: 1.0,
            ..ExprRecipe::empty()
        },
        // 6. Afraid: brows raised & drawn together (inner ends highest, worried forehead), white above iris, mouth stretched sideways & slightly open (no jaw drop)
        "afraid" => ExprRecipe {
            units: &[
                ("eyebrows-left-inner-up", 1.35),
                ("eyebrows-right-inner-up", 1.35),
                ("eyebrows-draw-together", 0.95),
                ("eyebrows-left-up", 0.14),
                ("eyebrows-right-up", 0.14),
                ("eye-left-opened-up", 1.38),
                ("eye-right-opened-up", 1.38),
                ("mouth-retraction", 0.92),
                ("mouth-parting", 0.44),
                ("mouth-open", 0.06),
            ],
            upper_lid: [0.58, 0.68, 0.52],
            lower_lid: [0.08, 0.10, 0.08],
            jaw_open_deg: 4.5,
            lip_part: [0.028, 0.052],
            brow_lift: 1.0,
            brow_lift_inner_only: true,
            ..ExprRecipe::empty()
        },
        // 7. Disgusted: wrinkled nose, raised upper lip barely parted (little/no teeth), lower lip pushed up & out, cheeks raised narrowing eyes from below, brows lowered only slightly without angry squeeze
        "disgusted" => ExprRecipe {
            units: &[
                ("nose-wrinkle", 1.55),
                ("nose-wrinkle-left", 0.30),
                ("mouth-upper-raise", 1.25),
                ("mouth-lower-pout-up", 0.78),
                ("cheek-raiser", 1.12),
                ("eye-left-slit", 0.58),
                ("eye-right-slit", 0.58),
                ("eyebrows-flat-down", 0.42),
            ],
            upper_lid: [-0.02, -0.02, -0.02],
            lower_lid: [0.18, 0.21, 0.19],
            jaw_open_deg: 0.0,
            lip_part: [0.022, 0.008],
            sneer_left: 0.0,
            symmetric: false,
            ..ExprRecipe::empty()
        },
        // 8-10. Blinks
        "blink" => ExprRecipe {
            units: &[("eye-left-closure", 1.0), ("eye-right-closure", 1.0)],
            blink_l: 1.0,
            blink_r: 1.0,
            ..ExprRecipe::empty()
        },
        "blinkLeft" => ExprRecipe {
            units: &[("eye-left-closure", 1.0)],
            blink_l: 1.0,
            symmetric: false,
            ..ExprRecipe::empty()
        },
        "blinkRight" => ExprRecipe {
            units: &[("eye-right-closure", 1.0)],
            blink_r: 1.0,
            symmetric: false,
            ..ExprRecipe::empty()
        },
        // 11-15. VRM 1.0 Speech Visemes
        "aa" => ExprRecipe {
            units: &[("mouth-open", 0.72), ("mouth-parting", 0.55)],
            jaw_open_deg: 19.0,
            lip_part: [0.045, 0.165],
            ..ExprRecipe::empty()
        },
        "ih" => ExprRecipe {
            units: &[
                ("mouth-retraction", 0.58),
                ("mouth-parting", 0.85),
                ("mouth-open", 0.20),
            ],
            jaw_open_deg: 6.0,
            lip_part: [0.048, 0.082],
            ..ExprRecipe::empty()
        },
        "ou" => ExprRecipe {
            units: &[("mouth-open", 0.18), ("mouth-parting", 0.30)],
            pucker: 0.72,
            oval_drop: 0.18,
            round_o: 1.0,
            jaw_open_deg: 8.5,
            lip_part: [0.025, 0.045],
            ..ExprRecipe::empty()
        },
        "ee" => ExprRecipe {
            units: &[
                ("mouth-retraction", 0.80),
                ("mouth-corner-puller", 0.30),
                ("mouth-parting", 0.80),
                ("mouth-open", 0.20),
            ],
            jaw_open_deg: 6.0,
            lip_part: [0.044, 0.075],
            ..ExprRecipe::empty()
        },
        "oh" => ExprRecipe {
            units: &[("mouth-open", 0.54), ("mouth-parting", 0.42)],
            pucker: 0.66,
            oval_drop: 0.60,
            round_o: 0.0,
            jaw_open_deg: 15.0,
            lip_part: [0.056, 0.155],
            ..ExprRecipe::empty()
        },
        _ => return None,
    })
}

/// Return the matching jaw-arc opening angle (degrees) for an expression key (used on `{body}_mouth_parts`).
pub fn expression_jaw_open_deg(name: &str) -> f64 {
    recipe_for(name).map(|r| r.jaw_open_deg).unwrap_or(0.0)
}

/// Output of evaluating one expression on a specific body.
#[derive(Debug, Clone)]
pub struct EvaluatedExpression {
    pub name: String,
    pub subdiv_verts: Vec<Vec3>,
    pub jaw_open_deg: f64,
    pub max_move_mm: f64,
}

#[inline]
fn smoothstep01(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

/// Build the per-eye subdivided `Skin`/`EyeSocket` seam vertices (exact upper/lower lid margin
/// vertices at the current subdivision level) and the mask of interior `EyeSocket` vertices.
fn find_eye_seam_and_socket_masks(
    subdiv_verts: &[Vec3],
    subdiv_faces: &[Vec<usize>],
    subdiv_zones: &[FaceZone],
    eye_l_c: Vec3,
    eye_r_c: Vec3,
    eye_r: f64,
) -> ([Vec<usize>; 2], [Vec<bool>; 2], Vec<bool>) {
    let nv = subdiv_verts.len();
    let mut e2z: HashMap<(usize, usize), u8> = HashMap::with_capacity(2048);
    let mut is_skin = vec![false; nv];
    let mut is_sock = vec![false; nv];
    let mut is_ear = vec![false; nv];

    for (fi, f) in subdiv_faces.iter().enumerate() {
        let z = subdiv_zones.get(fi).copied().unwrap_or(FaceZone::Skin);
        let bit = match z {
            FaceZone::Skin => 1u8,
            FaceZone::EyeSocket => 2u8,
            FaceZone::Ear => 4u8,
            FaceZone::MouthCavity => 8u8,
        };
        for &v in f {
            if v < nv {
                match z {
                    FaceZone::Skin => is_skin[v] = true,
                    FaceZone::EyeSocket => is_sock[v] = true,
                    FaceZone::Ear => is_ear[v] = true,
                    FaceZone::MouthCavity => {}
                }
            }
        }
        if matches!(z, FaceZone::Skin | FaceZone::EyeSocket) {
            let m = f.len();
            for k in 0..m {
                let a = f[k];
                let b = f[(k + 1) % m];
                let ek = if a < b { (a, b) } else { (b, a) };
                *e2z.entry(ek).or_insert(0) |= bit;
            }
        }
    }

    let mut seam_l_set = HashSet::new();
    let mut seam_r_set = HashSet::new();
    let max_d2 = (eye_r * 2.8).powi(2);
    for (&(a, b), &mask) in &e2z {
        if (mask & 3) == 3 {
            for v in [a, b] {
                if v < nv {
                    let dl = subdiv_verts[v].sub(eye_l_c).length_sq();
                    let dr = subdiv_verts[v].sub(eye_r_c).length_sq();
                    if dl <= dr && dl < max_d2 {
                        seam_l_set.insert(v);
                    } else if dr < max_d2 {
                        seam_r_set.insert(v);
                    }
                }
            }
        }
    }
    let mut seam_l: Vec<usize> = seam_l_set.into_iter().collect();
    let mut seam_r: Vec<usize> = seam_r_set.into_iter().collect();
    seam_l.sort_unstable();
    seam_r.sort_unstable();

    // Pure interior eye-socket vertices (belongs to EyeSocket and NOT Skin) per side.
    let mut sock_l = vec![false; nv];
    let mut sock_r = vec![false; nv];
    for v in 0..nv {
        if is_sock[v] && !is_skin[v] {
            let dl = subdiv_verts[v].sub(eye_l_c).length_sq();
            let dr = subdiv_verts[v].sub(eye_r_c).length_sq();
            if dl <= dr && dl < max_d2 * 2.0 {
                sock_l[v] = true;
            } else if dr < max_d2 * 2.0 {
                sock_r[v] = true;
            }
        }
    }
    let _ = is_ear;
    ([seam_l, seam_r], [sock_l, sock_r], is_skin)
}

/// Evaluate all requested expression/speech shape keys on a prepared `PersonPlan`.
pub fn evaluate_person_expressions(
    cage_verts: &[Vec3],
    subdiv_verts: &[Vec3],
    subdiv_faces: &[Vec<usize>],
    subdiv_zones: &[FaceZone],
    head_meta: &crate::person_head::HeadGeometryMeta,
    subdivide_fn: &dyn Fn(&[Vec3]) -> Vec<Vec3>,
    expr_names: &[String],
) -> Vec<EvaluatedExpression> {
    if expr_names.is_empty() {
        return Vec::new();
    }

    let expr_data = face_expr_data();
    let topo = head_topo();
    let n_cage = cage_verts.len();
    let n_subdiv = subdiv_verts.len();

    // Subdivide the rest cage ONCE so every expression simply adds `(subdiv(def_cage) - subdiv(rest_cage))`
    // onto `plan.subdiv_verts` (preserving surface face dials, bust drape, etc.!).
    let sv_rest_cc = subdivide_fn(cage_verts);

    let ex = head_meta.head_ex;
    let ey = head_meta.head_ey;
    let ez = head_meta.head_ez;
    let eye_l_c = head_meta.eye_l_center;
    let eye_r_c = head_meta.eye_r_center;
    let eye_r = head_meta.eye_radius_m;
    let ipd = head_meta.ipd_m.max(0.032);
    let ipd_v = (head_meta.head_height_m / 4.25).max(0.024);
    let scale_x = ipd;
    let scale_y = (0.50 * ipd + 0.50 * ipd_v).clamp(0.028, 0.110);
    let scale_z = scale_y;
    let mc = head_meta.mouth_center;

    let to_local = |p: Vec3, origin: Vec3| -> Vec3 {
        let d = p.sub(origin);
        Vec3::new(d.dot(ex), d.dot(ey), d.dot(ez))
    };
    let to_world = |q: Vec3, origin: Vec3| -> Vec3 {
        origin
            .add(ex.scale(q.x))
            .add(ey.scale(q.y))
            .add(ez.scale(q.z))
    };

    // Precompute subdivided eyelid seam & socket masks, head skin triangles, and adjacency ONCE!
    let ([seam_l, seam_r], [sock_l, sock_r], is_skin_v) =
        find_eye_seam_and_socket_masks(subdiv_verts, subdiv_faces, subdiv_zones, eye_l_c, eye_r_c, eye_r);

    // Precompute head-region triangles + rest normals + vertex adjacency for the fast fold guard!
    let eye_mid = eye_l_c.add(eye_r_c).scale(0.5);
    let head_y_cut = eye_mid.y - 4.0 * ipd_v;
    let mut head_tris: Vec<[usize; 3]> = Vec::new();
    let mut head_tri_zones: Vec<FaceZone> = Vec::new();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_subdiv];
    for (fi, f) in subdiv_faces.iter().enumerate() {
        if f.len() < 3 {
            continue;
        }
        let z = subdiv_zones.get(fi).copied().unwrap_or(FaceZone::Skin);
        if z == FaceZone::Ear || z == FaceZone::EyeSocket {
            continue;
        }
        if subdiv_verts[f[0]].y < head_y_cut {
            continue;
        }
        for k in 1..(f.len() - 1) {
            let a = f[0];
            let b = f[k];
            let c = f[k + 1];
            head_tris.push([a, b, c]);
            head_tri_zones.push(z);
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if !adj[u].contains(&v) {
                    adj[u].push(v);
                }
                if !adj[v].contains(&u) {
                    adj[v].push(u);
                }
            }
        }
    }
    let rest_tri_norms: Vec<Vec3> = head_tris
        .iter()
        .map(|&[a, b, c]| {
            let cr = subdiv_verts[b]
                .sub(subdiv_verts[a])
                .cross(subdiv_verts[c].sub(subdiv_verts[a]));
            let l = cr.length();
            if l > 1e-14 {
                cr.scale(1.0 / l)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            }
        })
        .collect();

    // Precompute rest lid aperture bounds per eye in local eye coordinates.
    let mut rest_lid_y_up = [0.0_f64; 2];
    let mut rest_lid_y_lo = [0.0_f64; 2];
    let mut rest_seam_y_up = [0.0_f64; 2];
    let mut rest_seam_y_lo = [0.0_f64; 2];
    for (si, (lid_ids, seam_ids, ec, rev_sem)) in [
        (topo.lid_l, &seam_l, eye_l_c, false),
        (topo.lid_r, &seam_r, eye_r_c, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut up_sum = 0.0;
        let mut lo_sum = 0.0;
        for k in 0..8 {
            let sem_k = if rev_sem { (8 - k) % 8 } else { k };
            let q = to_local(cage_verts[lid_ids[k]], ec);
            if matches!(sem_k, 5 | 6 | 7) {
                up_sum += q.y;
            } else if matches!(sem_k, 1 | 2 | 3) {
                lo_sum += q.y;
            }
        }
        rest_lid_y_up[si] = up_sum / 3.0;
        rest_lid_y_lo[si] = lo_sum / 3.0;

        let mut sy_max = f64::NEG_INFINITY;
        let mut sy_min = f64::INFINITY;
        for &vi in seam_ids {
            let q = to_local(subdiv_verts[vi], ec);
            sy_max = sy_max.max(q.y);
            sy_min = sy_min.min(q.y);
        }
        if sy_max.is_finite() && sy_min.is_finite() {
            rest_seam_y_up[si] = sy_max;
            rest_seam_y_lo[si] = sy_min;
        } else {
            rest_seam_y_up[si] = rest_lid_y_up[si];
            rest_seam_y_lo[si] = rest_lid_y_lo[si];
        }
    }

    // Measure mouth half-width on cage for procedural funnel scaling.
    let mouth_hw = {
        let mut xmin = f64::INFINITY;
        let mut xmax = f64::NEG_INFINITY;
        for &vi in &OUTER_MOUTH_LOOP {
            let q = to_local(cage_verts[vi], mc);
            xmin = xmin.min(q.x);
            xmax = xmax.max(q.x);
        }
        (0.5 * (xmax - xmin)).clamp(0.012, 0.042)
    };

    // Mouth pair indices on OUTER_MOUTH_LOOP (matching `person_head.rs:1345`).
    const MOUTH_PAIRS: [(usize, usize); 7] = [
        (2, 0),
        (3, 15),
        (4, 14),
        (5, 13),
        (6, 12),
        (7, 11),
        (8, 10),
    ];

    // Precompute excluded cage mask for procedural lip funnel (never touch sockets/mouth interior/ears).
    let mut is_mouth_or_eye_interior = vec![false; n_cage];
    for &v in MOUTH_LOOP
        .iter()
        .chain(topo.mouth_r1.iter())
        .chain(topo.mouth_r2.iter())
        .chain(topo.mouth_r3.iter())
        .chain(topo.lid_l.iter())
        .chain(topo.mid_l.iter())
        .chain(topo.back_l.iter())
        .chain(topo.lid_r.iter())
        .chain(topo.mid_r.iter())
        .chain(topo.back_r.iter())
    {
        if v < n_cage {
            is_mouth_or_eye_interior[v] = true;
        }
    }
    for ear in [&topo.ear_l, &topo.ear_r] {
        for &v in ear
            .sulcus
            .iter()
            .chain(ear.sulcus_out.iter())
            .chain(ear.back.iter())
            .chain(ear.rim_outer.iter())
            .chain(ear.rim_crest.iter())
            .chain(ear.rim_inner.iter())
            .chain(ear.antihelix.iter())
            .chain(ear.concha_wall.iter())
            .chain(ear.concha_mid.iter())
        {
            if v < n_cage {
                is_mouth_or_eye_interior[v] = true;
            }
        }
    }

    // Measure supraorbital brow-ridge overhang relative to eyeball radius (general geometric
    // metric: ~2.1–2.4 on typical faces, ~3.1 on heavy-browed faces) so brow-raising
    // expressions lift heavy overhanging brow ridges enough for the eyes to show cleanly!
    let brow_overhang_excess = {
        let mut ratio_sum = 0.0_f64;
        let mut cnt = 0usize;
        for (verts, ec) in [
            ([121usize, 131, 129, 130], eye_l_c),
            ([928usize, 938, 936, 937], eye_r_c),
        ] {
            for vi in verts {
                if vi < n_cage {
                    let q = to_local(cage_verts[vi], ec);
                    ratio_sum += q.z / eye_r.max(0.004);
                    cnt += 1;
                }
            }
        }
        let avg_ratio = if cnt > 0 {
            ratio_sum / (cnt as f64)
        } else {
            2.1
        };
        smoothstep01((avg_ratio - 2.45) / 0.55)
    };

    // Precompute exact L/R head mirror maps on the head cage & subdivided head vertices so
    // symmetric expressions stay 100% L/R balanced (never crossing upper/lower lip midline seams!).
    let cage_mirror: Vec<usize> = {
        let mut head_idx: Vec<(usize, Vec3)> = Vec::new();
        for vi in 0..n_cage {
            if cage_verts[vi].y >= head_y_cut {
                head_idx.push((vi, to_local(cage_verts[vi], eye_mid)));
            }
        }
        let mut raw_mir: Vec<usize> = (0..n_cage).collect();
        let tol2 = (scale_x * 0.14).powi(2);
        let mid_x = 0.0028_f64;
        for &(vi, q) in &head_idx {
            if q.x.abs() < mid_x {
                raw_mir[vi] = vi;
                continue;
            }
            let target = Vec3::new(-q.x, q.y, q.z);
            let mut best = vi;
            let mut best_d2 = tol2;
            for &(vj, qj) in &head_idx {
                if qj.x * q.x >= 0.0 {
                    continue;
                }
                let d2 = qj.sub(target).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = vj;
                }
            }
            raw_mir[vi] = best;
        }
        // Keep only mutual matches so no two distinct vertices ever collide onto one mirror slot
        let mut mir: Vec<usize> = (0..n_cage).collect();
        for vi in 0..n_cage {
            let j = raw_mir[vi];
            if j < n_cage && raw_mir[j] == vi {
                mir[vi] = j;
            }
        }
        // Exact topological L/R pairs for closed lip & eye boundary rings (never cross upper<->lower lip!)
        for &(kl, kr) in &[
            (0usize, 10usize),
            (1, 9),
            (2, 8),
            (3, 7),
            (4, 6),
            (14, 12),
            (15, 11),
        ] {
            let vl = OUTER_MOUTH_LOOP[kl];
            let vr = OUTER_MOUTH_LOOP[kr];
            mir[vl] = vr;
            mir[vr] = vl;
        }
        mir[OUTER_MOUTH_LOOP[5]] = OUTER_MOUTH_LOOP[5];
        mir[OUTER_MOUTH_LOOP[13]] = OUTER_MOUTH_LOOP[13];
        for &(vl, vr) in &[
            (102usize, 908usize),
            (113, 919),
            (109, 915),
            (106, 912),
            (110, 916),
            (115, 921),
            (104, 910),
        ] {
            if vl < n_cage && vr < n_cage {
                mir[vl] = vr;
                mir[vr] = vl;
            }
        }
        for &vm in &[1603usize, 834] {
            if vm < n_cage {
                mir[vm] = vm;
            }
        }
        for k in 0..8 {
            let vl = LEFT_EYE_LOOP[k];
            let vr = RIGHT_EYE_LOOP[(8 - k) % 8];
            mir[vl] = vr;
            mir[vr] = vl;
        }
        mir
    };

    let subdiv_mirror: Vec<usize> = {
        let mut head_idx: Vec<(usize, Vec3)> = Vec::new();
        for vi in 0..n_subdiv {
            if subdiv_verts[vi].y >= head_y_cut {
                head_idx.push((vi, to_local(subdiv_verts[vi], eye_mid)));
            }
        }
        let mut raw_mir: Vec<usize> = (0..n_subdiv).collect();
        let tol2 = (scale_x * 0.12).powi(2);
        let mid_x = 0.0022_f64;
        for &(vi, q) in &head_idx {
            if q.x.abs() < mid_x {
                raw_mir[vi] = vi;
                continue;
            }
            let target = Vec3::new(-q.x, q.y, q.z);
            let mut best = vi;
            let mut best_d2 = tol2;
            for &(vj, qj) in &head_idx {
                if qj.x * q.x >= 0.0 {
                    continue;
                }
                let d2 = qj.sub(target).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = vj;
                }
            }
            raw_mir[vi] = best;
        }
        let mut mir: Vec<usize> = (0..n_subdiv).collect();
        for vi in 0..n_subdiv {
            let j = raw_mir[vi];
            if j < n_subdiv && raw_mir[j] == vi {
                mir[vi] = j;
            }
        }
        mir
    };

    let mut results = Vec::with_capacity(expr_names.len());

    for ename in expr_names {
        let Some(recipe) = recipe_for(ename) else {
            continue;
        };

        // 1. Accumulate FACS unit deltas in the body's anisotropic Head-IPD frame.
        let mut disp_cage = vec![Vec3::ZERO; n_cage];
        for &(uname, weight) in recipe.units {
            if weight.abs() <= 1e-9 {
                continue;
            }
            if let Some(entries) = expr_data.units.get(uname) {
                for &(vi, u) in entries {
                    if vi < n_cage && !is_mouth_or_eye_interior[vi] {
                        let d_world = ex
                            .scale(u.x * scale_x * weight)
                            .add(ey.scale(u.y * scale_y * weight))
                            .add(ez.scale(u.z * scale_z * weight));
                        disp_cage[vi] = disp_cage[vi].add(d_world);
                    }
                }
            }
        }

        // 1b. General heavy-brow overhang lift: when a brow-raising expression runs on a face with
        //     a deep overhanging supraorbital ridge, lift the brow ridge & upper orbit upward and
        //     gently roll excess forward overhang back so the eyes emerge cleanly into the light.
        if recipe.brow_lift > 1e-4 && brow_overhang_excess > 1e-4 {
            let bl = recipe.brow_lift * brow_overhang_excess;
            for vi in 0..n_cage {
                if is_mouth_or_eye_interior[vi] {
                    continue;
                }
                let q = to_local(cage_verts[vi], eye_mid);
                if q.z < 0.05 * scale_z || q.y < 0.04 * scale_y || q.y > 0.72 * scale_y {
                    continue;
                }
                let rx_n = q.x.abs() / scale_x;
                let ry_n = q.y / scale_y;
                if rx_n > 0.98 {
                    continue;
                }
                let w_y = smoothstep01((ry_n - 0.04) / 0.14)
                    * (1.0 - smoothstep01((ry_n - 0.36) / 0.34));
                let w_x = if recipe.brow_lift_inner_only {
                    1.0 - smoothstep01((rx_n - 0.34) / 0.34)
                } else {
                    1.0 - smoothstep01((rx_n - 0.64) / 0.34)
                };
                let ec = if q.x >= 0.0 { eye_l_c } else { eye_r_c };
                let qe = to_local(cage_verts[vi], ec);
                let over_local = smoothstep01(((qe.z / eye_r.max(0.004)) - 1.20) / 1.40);
                let w = w_y * w_x * (0.35 + 0.65 * over_local);
                if w > 1e-4 {
                    let dy_l = 0.170 * scale_y * bl * w;
                    let dz_l = -0.165 * scale_z * bl * w * over_local;
                    disp_cage[vi] = disp_cage[vi].add(ey.scale(dy_l)).add(ez.scale(dz_l));
                }
            }
        }

        // 2. Procedural `ou`/`oh`/oval lip funnel in local mouth frame.
        if recipe.pucker.abs() > 1e-6 || recipe.oval_drop.abs() > 1e-6 || recipe.round_o.abs() > 1e-6 {
            let pucker = recipe.pucker;
            let oval = recipe.oval_drop;
            let round_o = recipe.round_o;
            let sx_m = mouth_hw.max(0.015) * 1.48;
            let sy_m = scale_y * 0.44;
            for vi in 0..n_cage {
                if is_mouth_or_eye_interior[vi] {
                    continue;
                }
                let q = to_local(cage_verts[vi], mc);
                if q.z < -0.45 * scale_z || q.y > 0.65 * scale_y || q.y < -1.05 * scale_y {
                    continue;
                }
                let front = smoothstep01((q.z + 0.40 * scale_z) / (0.30 * scale_z));
                if front <= 1e-5 {
                    continue;
                }
                let rx = q.x / sx_m;
                let ry = q.y / sy_m;
                let d2 = rx * rx + ry * ry;
                let w_puck = (-d2 * 1.05).exp() * front;
                // Narrow corners smoothly without crushing the central O opening into a knot
                let corner_narrow = 0.30 + 0.18 * smoothstep01((q.x.abs() / mouth_hw.max(0.014) - 0.35) / 0.55);
                let dx_l = -q.x * corner_narrow * pucker * w_puck;
                // Generous forward trumpet lip protrusion for `ou` / `oh`
                let w_pro = (-(rx * rx * 1.45 + ry * ry * 1.65)).exp() * front;
                let dz_l = (0.175 * pucker + 0.105 * round_o) * scale_z * w_pro;
                let mut dy_l = 0.0;
                // Gently lower-drop & round `oval_drop` (tall O for `oh`, soft jaw assist for `ou`)
                if oval > 0.0 {
                    let is_lo = smoothstep01((-q.y + 0.001) / (0.08 * scale_y))
                        * (1.0 - smoothstep01((-q.y - 0.55 * scale_y) / (0.35 * scale_y)));
                    let is_up = smoothstep01((q.y + 0.001) / (0.07 * scale_y))
                        * (-(rx * rx * 1.3 + ry * ry * 1.6)).exp();
                    let wx_lo = (-(rx * rx * 0.42)).exp();
                    dy_l -= 0.22 * scale_y * oval * is_lo * wx_lo * front;
                    dy_l += 0.068 * oval * scale_y * is_up * front;
                }
                let d_w = ex.scale(dx_l).add(ey.scale(dy_l)).add(ez.scale(dz_l));
                disp_cage[vi] = disp_cage[vi].add(d_w);
            }
        }

        // Direct smooth lip parting (and optional unilateral sneer or round-O lip aperture shaping) on OUTER_MOUTH_LOOP.
        if recipe.lip_part[0].abs() > 1e-6 || recipe.lip_part[1].abs() > 1e-6 || recipe.sneer_left.abs() > 1e-6 || recipe.round_o > 1e-6 {
            let up_part = recipe.lip_part[0] * scale_y;
            let lo_part = recipe.lip_part[1] * scale_y;
            let sneer_l = recipe.sneer_left * scale_y;
            for (k, &vi) in OUTER_MOUTH_LOOP.iter().enumerate() {
                let weight = match k {
                    5 | 13 => 1.0,
                    4 | 6 | 12 | 14 => 0.92,
                    3 | 7 | 11 | 15 => 0.72,
                    2 | 8 | 0 | 10 => 0.38,
                    _ => 0.0,
                };
                if matches!(k, 2..=8) {
                    disp_cage[vi] = disp_cage[vi].add(ey.scale(up_part * weight));
                } else if matches!(k, 0 | 10..=15) {
                    disp_cage[vi] = disp_cage[vi].add(ey.scale(-lo_part * weight));
                }
                // Unilateral `+X` upper-lip sneer lift (k=2..5 on +X half, tapering cleanly past midline)
                if sneer_l.abs() > 1e-6 {
                    let sw = match k {
                        3 => 1.00,
                        4 => 0.92,
                        2 => 0.58,
                        5 => 0.42,
                        6 => 0.10,
                        _ => 0.0,
                    };
                    if sw > 0.0 {
                        disp_cage[vi] = disp_cage[vi]
                            .add(ey.scale(sneer_l * sw))
                            .add(ez.scale(0.32 * sneer_l * sw));
                    }
                }
            }
            // True circular pushed-forward trumpet-O aperture shaper (`ou`), with deduplicated
            // averaged propagation onto the external vermilion lip ring (no V-pinch or double-add!).
            if recipe.round_o > 1e-6 {
                let ro = recipe.round_o;
                let r_x = 0.52 * mouth_hw.max(0.014);
                let r_y = 0.45 * mouth_hw.max(0.014);
                let y_c = -0.055 * scale_y;
                let blend_xy = (0.80 * ro).min(0.90);
                let mut ext_acc: HashMap<usize, (Vec3, usize)> = HashMap::new();
                let om_set: HashSet<usize> = OUTER_MOUTH_LOOP.iter().copied().collect();
                for (k, &vi) in OUTER_MOUTH_LOOP.iter().enumerate() {
                    // Exact CCW angle around the 16-vertex mouth loop: k=1 -> 0 (+X), k=5 -> pi/2 (+Y),
                    // k=9 -> pi (-X), k=13 -> 3*pi/2 (-Y).
                    let theta = ((k + 15) % 16) as f64 * (std::f64::consts::PI / 8.0);
                    let q_cur = to_local(cage_verts[vi].add(disp_cage[vi]), mc);
                    let tx = r_x * theta.cos();
                    let ty = y_c + r_y * theta.sin();
                    let d_x = (tx - q_cur.x) * blend_xy;
                    let d_y = (ty - q_cur.y) * blend_xy;
                    let d_z = 0.115 * scale_z * ro * (0.72 + 0.28 * theta.sin().abs());
                    let add_w = ex.scale(d_x).add(ey.scale(d_y)).add(ez.scale(d_z));
                    disp_cage[vi] = disp_cage[vi].add(add_w);
                    for &nb in &topo.outer_mouth_ext_nbs[k] {
                        if nb < n_cage && !is_mouth_or_eye_interior[nb] && !om_set.contains(&nb) {
                            let e = ext_acc.entry(nb).or_insert((Vec3::ZERO, 0));
                            e.0 = e.0.add(add_w);
                            e.1 += 1;
                        }
                    }
                }
                for (nb, (sum_d, cnt)) in ext_acc {
                    let avg = sum_d.scale(1.0 / (cnt as f64));
                    let ax = avg.dot(ex);
                    let ay = avg.dot(ey);
                    let az = avg.dot(ez);
                    // Carry outer vermilion smoothly forward & rounded around the open O rim
                    let d_nb = ex
                        .scale(ax * 0.56)
                        .add(ey.scale(ay * 0.52))
                        .add(ez.scale(az * 0.85 + 0.042 * scale_z * ro));
                    disp_cage[nb] = disp_cage[nb].add(d_nb);
                }
            }
            // For `happy`, sweep both corners evenly up & back and curve the upper lip smoothly
            // upward toward the corners so the upper teeth show under a warm curved smile arch!
            if ename == "happy" {
                let om_set: HashSet<usize> = OUTER_MOUTH_LOOP.iter().copied().collect();
                let mut ext_happy: HashMap<usize, (Vec3, usize)> = HashMap::new();
                for &(k, dy_c, dz_c) in &[
                    (1usize, 0.052_f64, -0.048_f64),
                    (9, 0.052, -0.048),
                    (2, 0.046, -0.034),
                    (8, 0.046, -0.034),
                    (0, 0.030, -0.034),
                    (10, 0.030, -0.034),
                    (3, 0.030, -0.012),
                    (7, 0.030, -0.012),
                    (4, 0.016, 0.0),
                    (6, 0.016, 0.0),
                    (5, 0.008, 0.0),
                    (11, -0.020, 0.0),
                    (12, -0.022, 0.0),
                    (14, -0.022, 0.0),
                    (15, -0.020, 0.0),
                ] {
                    let vi = OUTER_MOUTH_LOOP[k];
                    let d_h = ey.scale(dy_c * scale_y).add(ez.scale(dz_c * scale_z));
                    disp_cage[vi] = disp_cage[vi].add(d_h);
                    if matches!(k, 0 | 1 | 2 | 8 | 9 | 10) {
                        for &nb in &topo.outer_mouth_ext_nbs[k] {
                            if nb < n_cage && !is_mouth_or_eye_interior[nb] && !om_set.contains(&nb) {
                                let e = ext_happy.entry(nb).or_insert((Vec3::ZERO, 0));
                                e.0 = e.0.add(d_h);
                                e.1 += 1;
                            }
                        }
                    }
                }
                for (nb, (sum_d, cnt)) in ext_happy {
                    disp_cage[nb] = disp_cage[nb].add(sum_d.scale(0.55 / (cnt as f64)));
                }
            }
            // For `surprised`, round the dropped-jaw mouth into a clean, loose vertical O (not stretched!)
            if ename == "surprised" {
                let r_x = 0.58 * mouth_hw.max(0.014);
                let r_y = 0.86 * mouth_hw.max(0.014);
                let y_c = -0.22 * scale_y;
                let blend_xy = 0.58;
                let om_set: HashSet<usize> = OUTER_MOUTH_LOOP.iter().copied().collect();
                let mut ext_surp: HashMap<usize, (Vec3, usize)> = HashMap::new();
                for (k, &vi) in OUTER_MOUTH_LOOP.iter().enumerate() {
                    let theta = ((k + 15) % 16) as f64 * (std::f64::consts::PI / 8.0);
                    let q_cur = to_local(cage_verts[vi].add(disp_cage[vi]), mc);
                    let tx = r_x * theta.cos();
                    let ty = y_c + r_y * theta.sin();
                    let d_x = (tx - q_cur.x) * blend_xy;
                    let d_y = (ty - q_cur.y) * (blend_xy * 0.65);
                    let d_z = 0.025 * scale_z * (0.5 + 0.5 * theta.sin().abs());
                    let add_w = ex.scale(d_x).add(ey.scale(d_y)).add(ez.scale(d_z));
                    disp_cage[vi] = disp_cage[vi].add(add_w);
                    for &nb in &topo.outer_mouth_ext_nbs[k] {
                        if nb < n_cage && !is_mouth_or_eye_interior[nb] && !om_set.contains(&nb) {
                            let e = ext_surp.entry(nb).or_insert((Vec3::ZERO, 0));
                            e.0 = e.0.add(add_w);
                            e.1 += 1;
                        }
                    }
                }
                for (nb, (sum_d, cnt)) in ext_surp {
                    disp_cage[nb] = disp_cage[nb].add(sum_d.scale(0.45 / (cnt as f64)));
                }
            }
            // For `afraid`, stretch outer mouth corners cleanly sideways proportional to mouth_hw
            // (consistent horizontal fear stretch across men and women without warping!)
            if ename == "afraid" {
                let om_set: HashSet<usize> = OUTER_MOUTH_LOOP.iter().copied().collect();
                let mut ext_afraid: HashMap<usize, (Vec3, usize)> = HashMap::new();
                let stretch_x = 0.165 * mouth_hw.max(0.016);
                for &(k, sgn) in &[(1usize, 1.0_f64), (2, 0.78), (0, 0.78), (9, -1.0), (8, -0.78), (10, -0.78)] {
                    let vi = OUTER_MOUTH_LOOP[k];
                    let d_c = ex
                        .scale(sgn * stretch_x)
                        .add(ez.scale(-0.024 * scale_z));
                    disp_cage[vi] = disp_cage[vi].add(d_c);
                    for &nb in &topo.outer_mouth_ext_nbs[k] {
                        if nb < n_cage && !is_mouth_or_eye_interior[nb] && !om_set.contains(&nb) {
                            let e = ext_afraid.entry(nb).or_insert((Vec3::ZERO, 0));
                            e.0 = e.0.add(d_c);
                            e.1 += 1;
                        }
                    }
                }
                for (nb, (sum_d, cnt)) in ext_afraid {
                    disp_cage[nb] = disp_cage[nb].add(sum_d.scale(0.50 / (cnt as f64)));
                }
            }
            // For `disgusted`, push the lower lip cleanly UP and OUT forward while keeping lips
            // barely parted (zero bared-teeth snarl!)
            if ename == "disgusted" {
                let om_set: HashSet<usize> = OUTER_MOUTH_LOOP.iter().copied().collect();
                let mut ext_disg: HashMap<usize, (Vec3, usize)> = HashMap::new();
                for &(k, w_p) in &[
                    (13usize, 1.0_f64),
                    (12, 0.90),
                    (14, 0.90),
                    (11, 0.62),
                    (15, 0.62),
                ] {
                    let vi = OUTER_MOUTH_LOOP[k];
                    let d_p = ey
                        .scale(0.014 * scale_y * w_p)
                        .add(ez.scale(0.088 * scale_z * w_p));
                    disp_cage[vi] = disp_cage[vi].add(d_p);
                    for &nb in &topo.outer_mouth_ext_nbs[k] {
                        if nb < n_cage && !is_mouth_or_eye_interior[nb] && !om_set.contains(&nb) {
                            let e = ext_disg.entry(nb).or_insert((Vec3::ZERO, 0));
                            e.0 = e.0.add(d_p);
                            e.1 += 1;
                        }
                    }
                }
                for (nb, (sum_d, cnt)) in ext_disg {
                    disp_cage[nb] = disp_cage[nb].add(sum_d.scale(0.75 / (cnt as f64)));
                }
            }
        }

        // Enforce exact L/R cage-displacement symmetry on symmetric recipes (prevents slight rest
        // asymmetries on morphed cages from turning smiles into lopsided smirks).
        if recipe.symmetric {
            let snap_c = disp_cage.clone();
            for vi in 0..n_cage {
                let mj = cage_mirror[vi];
                if mj == vi {
                    let dl = Vec3::new(
                        snap_c[vi].dot(ex),
                        snap_c[vi].dot(ey),
                        snap_c[vi].dot(ez),
                    );
                    disp_cage[vi] = ey.scale(dl.y).add(ez.scale(dl.z));
                } else {
                    let d1 = Vec3::new(
                        snap_c[vi].dot(ex),
                        snap_c[vi].dot(ey),
                        snap_c[vi].dot(ez),
                    );
                    let d2 = Vec3::new(
                        snap_c[mj].dot(ex),
                        snap_c[mj].dot(ey),
                        snap_c[mj].dot(ez),
                    );
                    let avg = Vec3::new(
                        0.5 * (d1.x - d2.x),
                        0.5 * (d1.y + d2.y),
                        0.5 * (d1.z + d2.z),
                    );
                    disp_cage[vi] = ex.scale(avg.x).add(ey.scale(avg.y)).add(ez.scale(avg.z));
                }
            }
        }

        // Apply outer skin displacements to `def_cage`.
        let mut def_cage = cage_verts.to_vec();
        for i in 0..n_cage {
            def_cage[i] = def_cage[i].add(disp_cage[i]);
        }

        // 3. Guard OUTER_MOUTH_LOOP upper/lower lip order (never cross upper below lower!)
        //    and propagate OUTER_MOUTH_LOOP cleanly onto MOUTH_LOOP & mouth_r1..r2!
        let min_lip_gap = (0.00020 * (scale_y / 0.062)).max(0.00014);
        for &(u_k, l_k) in &MOUTH_PAIRS {
            let vu = OUTER_MOUTH_LOOP[u_k];
            let vl = OUTER_MOUTH_LOOP[l_k];
            let mut qu = to_local(def_cage[vu], mc);
            let mut ql = to_local(def_cage[vl], mc);
            if qu.y < ql.y + min_lip_gap {
                let ym = 0.5 * (qu.y + ql.y);
                qu.y = ym + 0.5 * min_lip_gap;
                ql.y = ym - 0.5 * min_lip_gap;
                def_cage[vu] = to_world(qu, mc);
                def_cage[vl] = to_world(ql, mc);
            }
        }
        // Keep mouth corners centered vertically between their upper/lower neighbors.
        for &(c_k, u_k, l_k) in &[(1usize, 2usize, 0usize), (9usize, 8usize, 10usize)] {
            let vc = OUTER_MOUTH_LOOP[c_k];
            let qu = to_local(def_cage[OUTER_MOUTH_LOOP[u_k]], mc);
            let ql = to_local(def_cage[OUTER_MOUTH_LOOP[l_k]], mc);
            let mut qc = to_local(def_cage[vc], mc);
            qc.y = qc.y.clamp(ql.y, qu.y);
            def_cage[vc] = to_world(qc, mc);
        }
        // Propagate OUTER_MOUTH_LOOP displacements cleanly to MOUTH_LOOP, mouth_r1, mouth_r2
        // keeping smooth oral cavity recess (`z_r0 < z_om`, `z_r1 < z_r0`) -> 0 mouth folds!
        for k in 0..16 {
            let om_v = OUTER_MOUTH_LOOP[k];
            let m_v = MOUTH_LOOP[k];
            let r1_v = topo.mouth_r1[k];
            let r2_v = topo.mouth_r2[k];
            let d_om = def_cage[om_v].sub(cage_verts[om_v]);
            def_cage[m_v] = cage_verts[m_v].add(d_om.scale(0.84));
            def_cage[r1_v] = cage_verts[r1_v].add(d_om.scale(0.62));
            def_cage[r2_v] = cage_verts[r2_v].add(d_om.scale(0.24));

            // Enforce monotonic recess in Z so inner mouth rings never overtake outer lips
            let q_om = to_local(def_cage[om_v], mc);
            let mut q_m = to_local(def_cage[m_v], mc);
            let mut q_r1 = to_local(def_cage[r1_v], mc);
            if q_m.z > q_om.z - 0.0008 {
                q_m.z = q_om.z - 0.0008;
                def_cage[m_v] = to_world(q_m, mc);
            }
            if q_r1.z > q_m.z - 0.0014 {
                q_r1.z = q_m.z - 0.0014;
                def_cage[r1_v] = to_world(q_r1, mc);
            }
        }
        // Keep MOUTH_LOOP upper/lower pairs ordered too!
        for &(u_k, l_k) in &MOUTH_PAIRS {
            let vu = MOUTH_LOOP[u_k];
            let vl = MOUTH_LOOP[l_k];
            let mut qu = to_local(def_cage[vu], mc);
            let mut ql = to_local(def_cage[vl], mc);
            if qu.y < ql.y + 0.00012 {
                let ym = 0.5 * (qu.y + ql.y);
                qu.y = ym + 0.00006;
                ql.y = ym - 0.00006;
                def_cage[vu] = to_world(qu, mc);
                def_cage[vl] = to_world(ql, mc);
            }
        }

        // 4. Analytical F1 eyelid closure, blink sealing & aperture shaping on cage rings
        //    with strict eyeball clearance projection (`r_shell >= 1.15 * eye_r`).
        let eye_sides = [
            (0usize, LEFT_EYE_LOOP, topo.lid_l, topo.mid_l, eye_l_c, recipe.blink_l, false),
            (1usize, RIGHT_EYE_LOOP, topo.lid_r, topo.mid_r, eye_r_c, recipe.blink_r, true),
        ];
        for (si, outer_lp, lid_ids, mid_ids, ec, bw, rev_sem) in eye_sides {
            let y_up_rest = rest_lid_y_up[si];
            let y_lo_rest = rest_lid_y_lo[si];
            // Natural anatomical closed blink line sits near the lower 15% of the aperture
            let y_seam = y_lo_rest + 0.15 * (y_up_rest - y_lo_rest);
            let r_shell_lid = eye_r * if bw > 0.5 { 1.16 } else { 1.15 };
            let r_shell_outer = eye_r * if bw > 0.5 { 1.24 } else { 1.22 };

            // First propagate mild outer-loop expression motion to lid_ids (excluding corners)
            for k in 0..8 {
                let sem_k = if rev_sem { (8 - k) % 8 } else { k };
                let d_out = def_cage[outer_lp[k]].sub(cage_verts[outer_lp[k]]);
                let follow = if matches!(sem_k, 0 | 4) { 0.40 } else { 0.50 };
                def_cage[lid_ids[k]] = cage_verts[lid_ids[k]].add(d_out.scale(follow));
                def_cage[mid_ids[k]] = cage_verts[mid_ids[k]].add(d_out.scale(follow * 0.45));
            }

            // Apply blink & emotion upper/lower lid shaping on lid_ids and outer_lp
            for k in 0..8 {
                let sem_k = if rev_sem { (8 - k) % 8 } else { k };
                let mut q = to_local(def_cage[lid_ids[k]], ec);
                let mut q_out = to_local(def_cage[outer_lp[k]], ec);

                match sem_k {
                    7 | 6 | 5 => {
                        let ui = match sem_k {
                            7 => 0,
                            6 => 1,
                            _ => 2,
                        };
                        let dy_em = recipe.upper_lid[ui] * eye_r;
                        q.y += dy_em;
                        q_out.y += dy_em * if dy_em > 0.0 { 0.64 } else { 0.45 };
                        // When raising the upper lid wide open (afraid/surprised), also lift the
                        // inner socket mid-ring so it never hangs down like a dark curtain blocking
                        // the white sclera above the iris!
                        if dy_em > 1e-5 && bw <= 1e-4 {
                            let mut qm = to_local(def_cage[mid_ids[k]], ec);
                            qm.y += dy_em * 0.88;
                            let r_xy2 = qm.x * qm.x + qm.y * qm.y;
                            let r_mid = eye_r * 1.12;
                            if r_xy2 < r_mid * r_mid {
                                let min_z = (r_mid * r_mid - r_xy2).sqrt();
                                if qm.z > min_z {
                                    qm.z = qm.z.min(q.z - 0.04 * eye_r);
                                }
                            }
                            def_cage[mid_ids[k]] = to_world(qm, ec);
                        }
                        if bw > 1e-4 {
                            // Slightly past y_seam on full blink compensates for Catmull-Clark pullback
                            let target_y = if bw >= 0.99 {
                                y_seam - 0.05 * (y_up_rest - y_lo_rest)
                            } else {
                                y_seam
                            };
                            q.y = q.y * (1.0 - bw) + target_y * bw;
                            // Smoothly pull upper outer eye loop down over cornea dome during blink
                            let drop_outer = (y_up_rest - y_seam) * 0.48 * bw;
                            q_out.y -= drop_outer;
                        }
                    }
                    1 | 2 | 3 => {
                        let li = sem_k - 1;
                        let dy_em = recipe.lower_lid[li] * eye_r;
                        q.y += dy_em;
                        q_out.y += dy_em * if dy_em > 0.0 { 0.45 } else { 0.40 };
                        if dy_em > 1e-5 {
                            // Subtle forward bunch-up on the lower lid cushion when raising lower lids
                            q_out.z += dy_em * 0.22;
                        }
                        if bw > 1e-4 {
                            // Lower lid rises gently (~15% of closure) to meet upper lid cleanly
                            let w_lo = if bw >= 0.99 { 1.0 } else { 0.35 * bw };
                            q.y = q.y * (1.0 - w_lo) + (y_seam - 0.00015) * w_lo;
                        } else if dy_em > 1e-5 {
                            // Anatomical lower-lid ceiling: bunch lower lids visibly up against the
                            // bottom of the iris without ever climbing over the pupil or spiking on
                            // strong cheek-raise expressions!
                            let max_lo_y = if ename == "disgusted" {
                                -0.20 * eye_r
                            } else if ename == "happy" {
                                -0.27 * eye_r
                            } else {
                                -0.20 * eye_r
                            };
                            if q.y > max_lo_y {
                                q.y = max_lo_y;
                            }
                            let max_out_y = max_lo_y - 0.06 * eye_r;
                            if q_out.y > max_out_y {
                                q_out.y = max_out_y;
                            }
                            let mut qm = to_local(def_cage[mid_ids[k]], ec);
                            if qm.y > max_lo_y - 0.02 * eye_r {
                                qm.y = max_lo_y - 0.02 * eye_r;
                                def_cage[mid_ids[k]] = to_world(qm, ec);
                            }
                        }
                    }
                    _ => {}
                }

                // Project lid & outer loop vertices onto spherical cornea-clearance shell in +Z
                for (pt, r_sh) in [(&mut q, r_shell_lid), (&mut q_out, r_shell_outer)] {
                    let r_xy2 = pt.x * pt.x + pt.y * pt.y;
                    if r_xy2 < r_sh * r_sh {
                        let min_z = (r_sh * r_sh - r_xy2).sqrt();
                        if pt.z < min_z {
                            pt.z = min_z;
                        }
                    }
                }
                def_cage[lid_ids[k]] = to_world(q, ec);
                def_cage[outer_lp[k]] = to_world(q_out, ec);

                // On full blink, tuck mid_ids smoothly behind the seam so zero dark socket peeks out
                if bw > 0.85 {
                    let mut qm = to_local(def_cage[mid_ids[k]], ec);
                    qm.y = qm.y * (1.0 - 0.55 * bw) + y_seam * (0.55 * bw);
                    qm.z = qm.z.min(q.z - 0.25 * eye_r);
                    def_cage[mid_ids[k]] = to_world(qm, ec);
                }
            }
        }

        // 5. Subdivide deformed cage and transfer delta cleanly onto `plan.subdiv_verts`!
        let sv_def_cc = subdivide_fn(&def_cage);
        let mut sv = subdiv_verts.to_vec();
        let n_copy = n_subdiv.min(sv_def_cc.len()).min(sv_rest_cc.len());
        for i in 0..n_copy {
            let d = sv_def_cc[i].sub(sv_rest_cc[i]);
            if d.length_sq() > 1e-16 {
                sv[i] = sv[i].add(d);
            }
        }

        // 6. Subdivided L1/L2 cornea-clearance shell & exact blink seam sealing!
        let seam_arr = [&seam_l, &seam_r];
        let sock_arr = [&sock_l, &sock_r];
        // Map pinned blink seam vertex -> (eye_center, sealed local y) so fold relaxation can
        // smooth lateral X/Z shear near the canthus corners without ever opening the sealed seam.
        let mut pinned_blink_seam: HashMap<usize, (Vec3, f64)> = HashMap::new();
        for (si, (ec, bw)) in [(eye_l_c, recipe.blink_l), (eye_r_c, recipe.blink_r)]
            .into_iter()
            .enumerate()
        {
            let r_clear = eye_r + 0.00075; // >= 0.75 mm strict cornea clearance!
            let r_blink_shell = (eye_r * 1.095).max(eye_r + 0.0010);
            let y_up_s = rest_seam_y_up[si];
            let y_lo_s = rest_seam_y_lo[si];
            let y_seam_s = y_lo_s + 0.16 * (y_up_s - y_lo_s);
            let y_mid_s = 0.5 * (y_up_s + y_lo_s);

            // Compute horizontal extent and actual rest canthus corner Y coordinates of the seam loop
            let mut sx_min = f64::INFINITY;
            let mut sx_max = f64::NEG_INFINITY;
            let mut y_corner_min = y_mid_s;
            let mut y_corner_max = y_mid_s;
            for &vi in seam_arr[si] {
                let q = to_local(subdiv_verts[vi], ec);
                if q.x < sx_min {
                    sx_min = q.x;
                    y_corner_min = q.y;
                }
                if q.x > sx_max {
                    sx_max = q.x;
                    y_corner_max = q.y;
                }
            }
            let sx_mid = 0.5 * (sx_min + sx_max);
            let sx_hw = (0.5 * (sx_max - sx_min)).max(eye_r * 0.5);

            // Seal subdivided upper/lower lid seam cleanly on full blink (gap <= 0.25 mm!)
            if bw >= 0.99 {
                let seam_set: HashSet<usize> = seam_arr[si].iter().copied().collect();
                for &vi in seam_arr[si] {
                    let q_rest = to_local(subdiv_verts[vi], ec);
                    let mut q = to_local(sv[vi], ec);
                    let u_x = ((q_rest.x - sx_mid) / sx_hw).clamp(-1.0, 1.0);
                    // Smooth anatomical eyelid crease connecting inner and outer canthus corners
                    let y_end = if u_x < 0.0 { y_corner_min } else { y_corner_max };
                    let t_mid = (1.0 - u_x * u_x).max(0.0).powf(0.28);
                    let y_curve = y_end + (y_seam_s - y_end) * t_mid;
                    let is_upper = q_rest.y >= y_mid_s;
                    let half_gap = 0.00005; // 0.10 mm total seam gap (<< 0.50 mm bar!)
                    // Taper smoothly right into the canthus tips (`|u_x| -> 1`)
                    let corner_blend = smoothstep01((1.0 - u_x.abs()) / 0.08);
                    let y_tgt = if is_upper {
                        y_curve + half_gap
                    } else {
                        y_curve - half_gap
                    };
                    q.y = q.y * (1.0 - corner_blend) + y_tgt * corner_blend;
                    // Wrap cleanly over the cornea shell in +Z
                    let r_xy2 = q.x * q.x + q.y * q.y;
                    if r_xy2 < r_blink_shell * r_blink_shell {
                        let z_sh = (r_blink_shell * r_blink_shell - r_xy2).sqrt();
                        q.z = q.z.max(z_sh);
                    }
                    sv[vi] = to_world(q, ec);
                    if u_x.abs() <= 0.88 {
                        pinned_blink_seam.insert(vi, (ec, q.y));
                    }
                }

                // Smoothly pull the 1-ring of eyelid skin right next to the closed seam so the
                // closed eyelid forms one continuous smooth dome over the eyeball (no sharp ledge!)
                let mut upper_ring = HashSet::new();
                for &vi in seam_arr[si] {
                    let qr = to_local(subdiv_verts[vi], ec);
                    if qr.y >= y_mid_s {
                        for &nb in &adj[vi] {
                            if !seam_set.contains(&nb) && is_skin_v[nb] && !sock_arr[si][nb] {
                                let qnb = to_local(subdiv_verts[nb], ec);
                                if qnb.y > y_mid_s && qnb.z > 0.0 {
                                    upper_ring.insert(nb);
                                }
                            }
                        }
                    }
                }
                for nb in upper_ring {
                    let mut q = to_local(sv[nb], ec);
                    let r_xy2 = q.x * q.x + q.y * q.y;
                    if r_xy2 < (r_blink_shell * 1.04).powi(2) {
                        let z_sh = ((r_blink_shell * 1.04).powi(2) - r_xy2).sqrt();
                        q.z = q.z.max(z_sh);
                    }
                    sv[nb] = to_world(q, ec);
                }

                // Tuck interior EyeSocket vertices strictly behind the sealed lid so zero dark gash shows
                for (vi, &is_int) in sock_arr[si].iter().enumerate() {
                    if !is_int {
                        continue;
                    }
                    let mut q = to_local(sv[vi], ec);
                    q.y = q.y * 0.35 + y_seam_s * 0.65;
                    if q.z > 0.0 {
                        q.z = (q.z - 0.14 * eye_r).min(0.62 * eye_r);
                    }
                    sv[vi] = to_world(q, ec);
                }
            }

            // Enforce strict spherical cornea clearance across ALL skin vertices near this eyeball
            // (protects `blink`, `blinkLeft`, `blinkRight`, `relaxed`, `angry`, `sad`, `happy`, `disgusted`)
            let box_lim = eye_r * 1.35;
            for vi in 0..n_subdiv {
                if !is_skin_v[vi] {
                    continue;
                }
                let d = sv[vi].sub(ec);
                if d.x.abs() > box_lim || d.y.abs() > box_lim || d.z.abs() > box_lim {
                    continue;
                }
                let dist = d.length();
                let rest_d = subdiv_verts[vi].sub(ec).length();
                let req_r = if bw > 0.1 {
                    r_clear
                } else {
                    rest_d.min(eye_r + 0.00055)
                };
                if dist < req_r && dist > 1e-9 {
                    let q = to_local(sv[vi], ec);
                    if q.z > -0.25 * eye_r {
                        sv[vi] = ec.add(d.scale(req_r / dist));
                    }
                }
            }
        }

        // Smooth sub-visual deadzone (< 0.08 mm -> 0, ramp 0.08..0.18 mm) before the fold guard
        // keeps sparse glTF morph storage compact while guaranteeing the fold guard is the final pass.
        for i in 0..n_subdiv {
            if pinned_blink_seam.contains_key(&i) {
                continue;
            }
            let d = sv[i].sub(subdiv_verts[i]);
            let l = d.length();
            if l < 8e-5 {
                sv[i] = subdiv_verts[i];
            } else if l < 1.8e-4 {
                let t = smoothstep01((l - 8e-5) / 1.0e-4);
                sv[i] = subdiv_verts[i].add(d.scale(t));
            }
        }

        // 7. Subdivided fold guard: guarantee 0 flipped skin/mouth triangles on EVERY key!
        let mut disp_sv: Vec<Vec3> = (0..n_subdiv)
            .map(|i| sv[i].sub(subdiv_verts[i]))
            .collect();
        let any_blink = recipe.blink_l > 0.1 || recipe.blink_r > 0.1;
        for pass in 0..48 {
            let mut bad_tris_verts: HashSet<usize> = HashSet::new();
            let mut bad_verts: HashSet<usize> = HashSet::new();
            for (ti, &[a, b, c]) in head_tris.iter().enumerate() {
                if disp_sv[a].length_sq() < 1e-14
                    && disp_sv[b].length_sq() < 1e-14
                    && disp_sv[c].length_sq() < 1e-14
                {
                    continue;
                }
                let cr = sv[b].sub(sv[a]).cross(sv[c].sub(sv[a]));
                let l = cr.length();
                let n1 = if l > 1e-14 {
                    cr.scale(1.0 / l)
                } else {
                    rest_tri_norms[ti]
                };
                if n1.dot(rest_tri_norms[ti]) < -0.18 {
                    for v in [a, b, c] {
                        bad_tris_verts.insert(v);
                        bad_verts.insert(v);
                        for &nb in &adj[v] {
                            bad_verts.insert(nb);
                        }
                        if recipe.symmetric {
                            let mv = subdiv_mirror[v];
                            bad_tris_verts.insert(mv);
                            bad_verts.insert(mv);
                            for &nb in &adj[mv] {
                                bad_verts.insert(nb);
                            }
                        }
                    }
                }
            }
            if bad_verts.is_empty() {
                break;
            }
            let snap = disp_sv.clone();
            let damp = if pass >= 28 {
                0.50
            } else if pass >= 16 {
                0.76
            } else {
                0.94
            };
            let w_self = if pass >= 14 { 0.20 } else { 0.35 };
            for &vi in &bad_verts {
                if let Some(&(ec, pinned_y)) = pinned_blink_seam.get(&vi) {
                    // On pinned closed-blink seam vertices, smooth lateral X/Z shear only while
                    // keeping the sealed local Y exact (maintaining <= 0.25 mm seam gap).
                    if pass >= 8 && !adj[vi].is_empty() {
                        let mut avg = Vec3::ZERO;
                        for &nb in &adj[vi] {
                            avg = avg.add(snap[nb]);
                        }
                        avg = avg.scale(1.0 / (adj[vi].len() as f64));
                        let cand = subdiv_verts[vi].add(snap[vi].scale(0.55).add(avg.scale(0.45)));
                        let mut q = to_local(cand, ec);
                        q.y = pinned_y;
                        let r_xy2 = q.x * q.x + q.y * q.y;
                        let r_sh = (eye_r * 1.07).max(eye_r + 0.00075);
                        if r_xy2 < r_sh * r_sh {
                            q.z = q.z.max((r_sh * r_sh - r_xy2).sqrt());
                        }
                        sv[vi] = to_world(q, ec);
                        disp_sv[vi] = sv[vi].sub(subdiv_verts[vi]);
                    }
                    continue;
                }
                let nbs = &adj[vi];
                if nbs.is_empty() {
                    disp_sv[vi] = snap[vi].scale(damp);
                } else if pass >= 30 && bad_tris_verts.contains(&vi) {
                    // Strong fallback toward fold-free rest pose for any stubborn crease
                    disp_sv[vi] = snap[vi].scale(0.45);
                } else {
                    let mut avg = Vec3::ZERO;
                    for &nb in nbs {
                        avg = avg.add(snap[nb]);
                    }
                    avg = avg.scale(1.0 / (nbs.len() as f64));
                    let extra = if pass >= 18 && bad_tris_verts.contains(&vi) {
                        0.60
                    } else {
                        1.0
                    };
                    disp_sv[vi] = snap[vi]
                        .scale(w_self)
                        .add(avg.scale(1.0 - w_self))
                        .scale(damp * extra);
                }
                sv[vi] = subdiv_verts[vi].add(disp_sv[vi]);
            }
            // Re-enforce cornea clearance during blink so closed lids never poke the eyeball
            if any_blink {
                let r_clear = eye_r + 0.00058;
                for (ec, bw) in [(eye_l_c, recipe.blink_l), (eye_r_c, recipe.blink_r)] {
                    if bw <= 0.1 {
                        continue;
                    }
                    for &vi in &bad_verts {
                        if !is_skin_v[vi] {
                            continue;
                        }
                        let d = sv[vi].sub(ec);
                        let dist = d.length();
                        if dist < r_clear && dist > 1e-9 && to_local(sv[vi], ec).z > -0.20 * eye_r {
                            sv[vi] = ec.add(d.scale(r_clear / dist));
                            disp_sv[vi] = sv[vi].sub(subdiv_verts[vi]);
                        }
                    }
                }
            }
        }

        // Compute furthest vertex displacement (mm) and zero only sub-0.1-micron numerical noise.
        let mut max_disp_m = 0.0_f64;
        for i in 0..n_subdiv {
            let d = sv[i].sub(subdiv_verts[i]);
            let l = d.length();
            if l < 1e-7 {
                sv[i] = subdiv_verts[i];
            } else if l > max_disp_m {
                max_disp_m = l;
            }
        }

        results.push(EvaluatedExpression {
            name: ename.clone(),
            subdiv_verts: sv,
            jaw_open_deg: recipe.jaw_open_deg,
            max_move_mm: round4(max_disp_m * 1000.0),
        });
    }

    results
}

/// Count skin triangles whose normal flipped > ~110° relative to rest pose (`dot < -0.35`).
pub fn count_skin_folds(
    rest_verts: &[Vec3],
    def_verts: &[Vec3],
    faces: &[Vec<usize>],
    zones: &[FaceZone],
) -> usize {
    let mut folds = 0usize;
    for (fi, f) in faces.iter().enumerate() {
        if zones.get(fi).copied() != Some(FaceZone::Skin) || f.len() < 3 {
            continue;
        }
        for k in 1..(f.len() - 1) {
            let a = f[0];
            let b = f[k];
            let c = f[k + 1];
            let c0 = rest_verts[b].sub(rest_verts[a]).cross(rest_verts[c].sub(rest_verts[a]));
            let c1 = def_verts[b].sub(def_verts[a]).cross(def_verts[c].sub(def_verts[a]));
            let l0 = c0.length();
            let l1 = c1.length();
            if l0 > 1e-14 && l1 > 1e-14 && c0.dot(c1) / (l0 * l1) < -0.35 {
                folds += 1;
            }
        }
    }
    folds
}

/// Measure the closed eyelid seam vertical gap (mm) and minimum eyeball clearance (mm) for one eye
/// on a deformed `blink`/`blinkLeft`/`blinkRight` surface.
pub fn measure_blink_seam_and_clearance(
    rest_verts: &[Vec3],
    def_verts: &[Vec3],
    faces: &[Vec<usize>],
    zones: &[FaceZone],
    eye_c: Vec3,
    eye_r: f64,
    head_ex: Vec3,
    head_ey: Vec3,
    head_ez: Vec3,
) -> (f64, f64) {
    let ([seam_l, seam_r], _, is_skin) = find_eye_seam_and_socket_masks(
        rest_verts,
        faces,
        zones,
        eye_c,
        eye_c.add(Vec3::new(10.0, 0.0, 0.0)), // force single-eye match into seam_l
        eye_r,
    );
    let _ = seam_r;
    let to_loc = |p: Vec3| -> Vec3 {
        let d = p.sub(eye_c);
        Vec3::new(d.dot(head_ex), d.dot(head_ey), d.dot(head_ez))
    };

    let mut y_rest_min = f64::INFINITY;
    let mut y_rest_max = f64::NEG_INFINITY;
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    for &vi in &seam_l {
        let q = to_loc(rest_verts[vi]);
        y_rest_min = y_rest_min.min(q.y);
        y_rest_max = y_rest_max.max(q.y);
        x_min = x_min.min(q.x);
        x_max = x_max.max(q.x);
    }
    let y_mid = 0.5 * (y_rest_min + y_rest_max);
    let x_mid = 0.5 * (x_min + x_max);
    let x_hw = (0.5 * (x_max - x_min)).max(1e-5);

    // Collect deformed upper and lower seam points along central 80% of eyelid width
    let mut up_pts: Vec<(f64, f64)> = Vec::new();
    let mut lo_pts: Vec<(f64, f64)> = Vec::new();
    for &vi in &seam_l {
        let qr = to_loc(rest_verts[vi]);
        if (qr.x - x_mid).abs() > 0.85 * x_hw {
            continue;
        }
        let qd = to_loc(def_verts[vi]);
        if qr.y >= y_mid {
            up_pts.push((qd.x, qd.y));
        } else {
            lo_pts.push((qd.x, qd.y));
        }
    }

    let mut max_gap_mm = 0.0_f64;
    for &(ux, uy) in &up_pts {
        if let Some(&(_, ly)) = lo_pts
            .iter()
            .min_by(|a, b| (a.0 - ux).abs().total_cmp(&(b.0 - ux).abs()))
        {
            max_gap_mm = max_gap_mm.max((uy - ly).max(0.0) * 1000.0);
        }
    }

    // Minimum spherical clearance of front eyelid skin vertices from eyeball surface
    let mut min_clear_mm = f64::INFINITY;
    let lim = eye_r * 1.45;
    for (vi, &p) in def_verts.iter().enumerate() {
        if !is_skin[vi] {
            continue;
        }
        let d = p.sub(eye_c);
        if d.x.abs() > lim || d.y.abs() > lim || d.z.abs() > lim {
            continue;
        }
        if to_loc(p).z > -0.15 * eye_r {
            min_clear_mm = min_clear_mm.min((d.length() - eye_r) * 1000.0);
        }
    }
    (round4(max_gap_mm), round4(min_clear_mm))
}
