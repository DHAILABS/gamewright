//! Faces F1 (slice 71): watertight symmetric almond eye sockets, closed-at-rest mouth cavity,
//! free-standing ear insert, canonical head UV map, procedural eyes/teeth/tongue, and face bones.
//!
//! All non-replaced body cage vertices (`0..1621`, excluding the 66 dropped mouth-balloon &
//! asymmetric eye-cap vertices) keep their exact original cage indices so feet, hands, bust,
//! pregnancy, nipples, and hole-loop tables continue working without re-indexing.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Aabb, Color, Vec3};
use crate::outline::OutlineOverride;
use crate::person::PersonSex;
use crate::person_data::{body_data, PersonBodyData};
use crate::person_rules::{LeverValues, RegionDial};
use crate::rig::{PartSkinData, Skeleton};
use crate::scene::{ChipRole, MeshNode, PartKind, PartMesh, Triangle};
use crate::style::StyleKind;
use crate::toon::DetailTag;

/// Per-face anatomical zone tag on the person body mesh, propagated through Catmull-Clark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaceZone {
    Skin = 0,
    EyeSocket = 1,
    MouthCavity = 2,
    Ear = 3,
}

/// Outer left eye boundary loop (CCW outward winding, semantic order:
/// `[inner, lo_in, lo_mid, lo_out, outer, up_out, up_mid, up_in]`).
pub const LEFT_EYE_LOOP: [usize; 8] = [711, 710, 717, 715, 714, 716, 713, 712];

/// Outer right eye boundary loop in exact outward winding order
/// (`[inner, up_in, up_mid, up_out, outer, lo_out, lo_mid, lo_in]`,
/// mirroring `LEFT_EYE_LOOP[(8 - k) % 8]`).
pub const RIGHT_EYE_LOOP: [usize; 8] = [1519, 1520, 1521, 1524, 1522, 1523, 1525, 1518];

/// 8-vertex orbital bezel ring immediately surrounding `LEFT_EYE_LOOP` (`1-to-1` with `LEFT_EYE_LOOP[k]`).
const LEFT_ORBIT_RING: [usize; 8] = [74, 76, 84, 80, 79, 82, 71, 70];

/// 8-vertex orbital bezel ring immediately surrounding `RIGHT_EYE_LOOP` (`1-to-1` with `RIGHT_EYE_LOOP[k]`).
const RIGHT_ORBIT_RING: [usize; 8] = [880, 876, 877, 888, 885, 886, 890, 882];

/// 16-vertex outer lip contact ring immediately surrounding `MOUTH_LOOP` (CCW outward winding).
pub const OUTER_MOUTH_LOOP: [usize; 16] = [
    757, 758, 759, 117, 116, 841, 922, 923, 1569, 1568, 1567, 925, 924, 43, 118, 119,
];

/// 16-vertex inner lip entry ring exposed by dropping mouth seal face `1591` (CCW outward winding).
/// Every vertex of `MOUTH_LOOP` touches ONLY the 16 inner-lip quads (`OUTER_MOUTH_LOOP -> MOUTH_LOOP`)
/// and the new mouth cavity rings (`mouth_r1..r3`).
pub const MOUTH_LOOP: [usize; 16] = [
    752, 751, 750, 755, 756, 37, 1566, 1565, 1560, 1561, 1562, 1563, 1564, 36, 754, 753,
];

const LEFT_EYE_CAP_RANGE: std::ops::RangeInclusive<usize> = 1581..=1590;
const RIGHT_EYE_CAP_RANGE: std::ops::RangeInclusive<usize> = 1592..=1601;
const MOUTH_SEAL_FACE: usize = 1591;
const MOUTH_BALLOON_SEED_FACE: usize = 1580;

/// 28 coarse pre-F1 left ear faces dropped to stitch the free-standing F1 ear insert.
const LEFT_EAR_OLD_FACES: [usize; 28] = [
    43, 45, 46, 47, 48, 49, 50, 51, 52, 53,
    144, 145, 146, 147, 148, 149, 150, 153, 157, 160,
    680, 681, 682, 683, 684, 685, 686, 687,
];

/// Exact mirror 28 coarse pre-F1 right ear faces dropped to stitch the free-standing F1 ear insert.
const RIGHT_EAR_OLD_FACES: [usize; 28] = [
    778, 780, 781, 782, 783, 784, 785, 786, 787, 788,
    879, 880, 881, 882, 883, 884, 885, 888, 892, 895,
    1415, 1416, 1417, 1418, 1419, 1420, 1421, 1422,
];

/// 14-vertex symmetric left ear boundary loop on the skull (CCW outward winding viewed from +X).
pub const LEFT_EAR_LOOP: [usize; 14] = [
    252, 769, 205, 760, 229, 228, 237, 765, 236, 234, 232, 230, 226, 256,
];

/// 14-vertex symmetric right ear boundary loop on the skull (CCW outward winding viewed from -X;
/// `RIGHT_EAR_LOOP[(14 - k) % 14]` mirrors `LEFT_EAR_LOOP[k]` to <= 0.36 mm).
pub const RIGHT_EAR_LOOP: [usize; 14] = [
    1059, 1063, 1033, 1037, 1039, 1041, 1043, 1575, 1044, 1035, 1036, 1570, 1013, 1579,
];

/// Allocated cage vertex IDs for one free-standing, pure-quad F1 ear insert (116 verts, 122 quads).
#[derive(Debug, Clone, Copy)]
pub struct EarRingIds {
    pub sulcus: [usize; 14],
    pub sulcus_out: [usize; 14],
    pub back: [usize; 14],
    pub rim_outer: [usize; 14],
    pub rim_crest: [usize; 14],
    pub rim_inner: [usize; 14],
    pub antihelix: [usize; 14],
    pub concha_wall: [usize; 14],
    /// 4 interior vertices of the 5×2 pure-quad concha floor cap (zero n-gons / high-valence poles).
    pub concha_mid: [usize; 4],
}

/// Static F1 cage topology derived once from `person_body.bin.z`.
pub struct HeadCageTopo {
    /// Total number of shared F1 body cage vertices (`>= 1621`; vertex `850` remains the smooth crotch cap).
    pub n_body_verts: usize,
    /// Offset added to genital vertices `>= 1621` when `anatomy=True`.
    pub gen_offset: usize,
    /// All F1 non-crotch body cage faces (`1` connected component with smooth cap or genital patch).
    pub body_faces: Vec<Vec<usize>>,
    /// Zone tag for each face in `body_faces`.
    pub body_face_zones: Vec<FaceZone>,
    /// Original 4 smooth crotch cap faces (unchanged vertex indices).
    pub smooth_cap_faces: Vec<Vec<usize>>,
    /// Per-cage-vertex region index into `body_data().region_names` (length `n_body_verts`).
    pub point_region: Vec<u8>,
    /// Pre-F1 cage faces kept verbatim (`(old_face_idx, new_face_idx)`), for exact `old_to_new` mapping.
    pub kept_face_map: Vec<(usize, usize)>,
    /// Allocated cage vertex IDs for the left eye socket rings.
    pub lid_l: [usize; 8],
    pub mid_l: [usize; 8],
    pub back_l: [usize; 8],
    /// Allocated cage vertex IDs for the right eye socket rings.
    pub lid_r: [usize; 8],
    pub mid_r: [usize; 8],
    pub back_r: [usize; 8],
    /// Allocated cage vertex IDs for the 3-ring watertight mouth cavity behind `MOUTH_LOOP`.
    pub mouth_r1: [usize; 16],
    pub mouth_r2: [usize; 16],
    pub mouth_r3: [usize; 16],
    /// Allocated cage vertex IDs for the left and right free-standing pure-quad ear inserts.
    pub ear_l: EarRingIds,
    pub ear_r: EarRingIds,
    /// External vermilion neighbor cage vertices for each `OUTER_MOUTH_LOOP[k]` (not in outer/inner mouth loops).
    pub outer_mouth_ext_nbs: [Vec<usize>; 16],
    /// Set of cage vertex IDs inside `0..1621` that were replaced (dead slots reused for head geometry).
    pub replaced_orig_verts: HashSet<usize>,
}

/// Per-body head/face geometry summary produced during cage surgery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadGeometryMeta {
    pub eye_l_center: Vec3,
    pub eye_r_center: Vec3,
    pub eye_radius_m: f64,
    pub eye_radius_uw_m: f64,
    pub head_scale: [f64; 3],
    pub ipd_m: f64,
    pub mouth_center: Vec3,
    pub jaw_pivot: Vec3,
    pub jaw_tip: Vec3,
    pub head_ex: Vec3,
    pub head_ey: Vec3,
    pub head_ez: Vec3,
    pub head_height_m: f64,
    pub ear_standoff_mm: f64,
    pub ear_groove_depth_mm: f64,
    pub ear_lobe_free_mm: f64,
    pub ear_height_mm: f64,
}

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

#[inline]
fn smoothstep01(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

fn find_mouth_balloon_faces(faces: &[Vec<usize>]) -> HashSet<usize> {
    let mut e2f: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(faces.len() * 2);
    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            e2f.entry(canon_edge(f[k], f[(k + 1) % m]))
                .or_default()
                .push(fi);
        }
    }
    let mut seen = HashSet::new();
    let mut q = VecDeque::new();
    seen.insert(MOUTH_BALLOON_SEED_FACE);
    q.push_back(MOUTH_BALLOON_SEED_FACE);
    while let Some(u) = q.pop_front() {
        let f = &faces[u];
        let m = f.len();
        for k in 0..m {
            let ek = canon_edge(f[k], f[(k + 1) % m]);
            if let Some(nbs) = e2f.get(&ek) {
                for &nb in nbs {
                    if seen.insert(nb) {
                        q.push_back(nb);
                    }
                }
            }
        }
    }
    seen
}

fn build_head_cage_topo() -> HeadCageTopo {
    let data = body_data();
    let body_src = &data.faces[..data.n_body_faces];
    let mut drop_faces = find_mouth_balloon_faces(body_src);
    for fi in LEFT_EYE_CAP_RANGE {
        drop_faces.insert(fi);
    }
    for fi in RIGHT_EYE_CAP_RANGE {
        drop_faces.insert(fi);
    }
    drop_faces.insert(MOUTH_SEAL_FACE);
    for fi in LEFT_EAR_OLD_FACES {
        drop_faces.insert(fi);
    }
    for fi in RIGHT_EAR_OLD_FACES {
        drop_faces.insert(fi);
    }

    let mut body_faces: Vec<Vec<usize>> = Vec::with_capacity(data.n_body_faces + 128);
    let mut body_face_zones: Vec<FaceZone> = Vec::with_capacity(data.n_body_faces + 128);
    let mut kept_face_map: Vec<(usize, usize)> = Vec::with_capacity(data.n_body_faces);
    let mut used = vec![false; data.n_verts];
    used[850] = true; // reserved for smooth crotch cap / genital interior

    for (fi, f) in body_src.iter().enumerate() {
        if drop_faces.contains(&fi) {
            continue;
        }
        let new_fi = body_faces.len();
        kept_face_map.push((fi, new_fi));
        for &v in f {
            if v < used.len() {
                used[v] = true;
            }
        }
        body_faces.push(f.clone());
        body_face_zones.push(FaceZone::Skin);
    }

    // Collect dead vertex slots in 0..data.n_verts to reuse cleanly (zero unreferenced verts).
    let mut free_slots: VecDeque<usize> = VecDeque::new();
    let mut replaced_orig_verts: HashSet<usize> = HashSet::new();
    for vi in 0..data.n_verts {
        if !used[vi] {
            free_slots.push_back(vi);
            replaced_orig_verts.insert(vi);
        }
    }

    let find_reg = |name: &str| -> u8 {
        data.region_names
            .iter()
            .position(|r| r == name)
            .unwrap_or(0) as u8
    };
    let r_head = find_reg("head");
    let r_mouth = find_reg("mouth");
    let r_ear_l = find_reg("ear_l");
    let r_ear_r = find_reg("ear_r");
    let mut point_region = data.point_region.clone();

    let mut alloc_vert = |reg: u8| -> usize {
        if let Some(slot) = free_slots.pop_front() {
            point_region[slot] = reg;
            slot
        } else {
            let id = point_region.len();
            point_region.push(reg);
            id
        }
    };

    let lid_l: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));
    let mid_l: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));
    let back_l: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));

    let lid_r: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));
    let mid_r: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));
    let back_r: [usize; 8] = std::array::from_fn(|_| alloc_vert(r_head));

    let mouth_r1: [usize; 16] = std::array::from_fn(|_| alloc_vert(r_mouth));
    let mouth_r2: [usize; 16] = std::array::from_fn(|_| alloc_vert(r_mouth));
    let mouth_r3: [usize; 16] = std::array::from_fn(|_| alloc_vert(r_mouth));

    let mut alloc_ear = |reg: u8| -> EarRingIds {
        EarRingIds {
            sulcus: std::array::from_fn(|_| alloc_vert(reg)),
            sulcus_out: std::array::from_fn(|_| alloc_vert(reg)),
            back: std::array::from_fn(|_| alloc_vert(reg)),
            rim_outer: std::array::from_fn(|_| alloc_vert(reg)),
            rim_crest: std::array::from_fn(|_| alloc_vert(reg)),
            rim_inner: std::array::from_fn(|_| alloc_vert(reg)),
            antihelix: std::array::from_fn(|_| alloc_vert(reg)),
            concha_wall: std::array::from_fn(|_| alloc_vert(reg)),
            concha_mid: std::array::from_fn(|_| alloc_vert(reg)),
        }
    };
    let ear_l = alloc_ear(r_ear_l);
    let ear_r = alloc_ear(r_ear_r);

    debug_assert!(free_slots.is_empty(), "all dead slots should be reused");

    // Left eye pocket faces (outer->lid skin, lid->mid & mid->back & back_cap eye socket)
    for k in 0..8 {
        let kn = (k + 1) % 8;
        body_faces.push(vec![LEFT_EYE_LOOP[k], LEFT_EYE_LOOP[kn], lid_l[kn], lid_l[k]]);
        body_face_zones.push(FaceZone::Skin);
        body_faces.push(vec![lid_l[k], lid_l[kn], mid_l[kn], mid_l[k]]);
        body_face_zones.push(FaceZone::EyeSocket);
        body_faces.push(vec![mid_l[k], mid_l[kn], back_l[kn], back_l[k]]);
        body_face_zones.push(FaceZone::EyeSocket);
    }
    body_faces.push(back_l.to_vec());
    body_face_zones.push(FaceZone::EyeSocket);

    // Right eye pocket faces (same outward CCW winding along RIGHT_EYE_LOOP)
    for k in 0..8 {
        let kn = (k + 1) % 8;
        body_faces.push(vec![RIGHT_EYE_LOOP[k], RIGHT_EYE_LOOP[kn], lid_r[kn], lid_r[k]]);
        body_face_zones.push(FaceZone::Skin);
        body_faces.push(vec![lid_r[k], lid_r[kn], mid_r[kn], mid_r[k]]);
        body_face_zones.push(FaceZone::EyeSocket);
        body_faces.push(vec![mid_r[k], mid_r[kn], back_r[kn], back_r[k]]);
        body_face_zones.push(FaceZone::EyeSocket);
    }
    body_faces.push(back_r.to_vec());
    body_face_zones.push(FaceZone::EyeSocket);

    // 3-ring watertight mouth cavity behind MOUTH_LOOP (`OUTER_MOUTH_LOOP -> MOUTH_LOOP -> mouth_r1`
    // forms the ~6 mm sealed inner lip cushion; `mouth_r1 -> mouth_r2 -> mouth_r3 -> back_cap` is
    // the dark oral vault enclosing teeth & tongue).
    for k in 0..16 {
        let kn = (k + 1) % 16;
        body_faces.push(vec![MOUTH_LOOP[k], MOUTH_LOOP[kn], mouth_r1[kn], mouth_r1[k]]);
        body_face_zones.push(FaceZone::Skin);
        body_faces.push(vec![mouth_r1[k], mouth_r1[kn], mouth_r2[kn], mouth_r2[k]]);
        body_face_zones.push(FaceZone::MouthCavity);
        body_faces.push(vec![mouth_r2[k], mouth_r2[kn], mouth_r3[kn], mouth_r3[k]]);
        body_face_zones.push(FaceZone::MouthCavity);
    }
    body_faces.push(mouth_r3.to_vec());
    body_face_zones.push(FaceZone::MouthCavity);

    // Free-standing pure-quad left & right ear inserts (8 concentric 14-quad rings + 5×2 quad concha floor).
    let mut push_ear_faces = |outer_loop: &[usize; 14], ear: &EarRingIds, is_right: bool| {
        let rings: [&[usize; 14]; 9] = [
            outer_loop,
            &ear.sulcus,
            &ear.sulcus_out,
            &ear.back,
            &ear.rim_outer,
            &ear.rim_crest,
            &ear.rim_inner,
            &ear.antihelix,
            &ear.concha_wall,
        ];
        for ri in 0..8 {
            let a = rings[ri];
            let b = rings[ri + 1];
            for k in 0..14 {
                let kn = (k + 1) % 14;
                body_faces.push(vec![a[k], a[kn], b[kn], b[k]]);
                body_face_zones.push(FaceZone::Ear);
            }
        }
        // 5×2 pure-quad concha floor cap mapping `concha_wall` by semantic slot `sem_k` onto the
        // 6×3 grid perimeter (c = 0..=5 top->bottom, r = 0..=2 front->back), plus 4 interior verts.
        let wall_sem = |sem_k: usize| -> usize {
            let idx = if is_right { (14 - sem_k) % 14 } else { sem_k };
            ear.concha_wall[idx]
        };
        let grid: [[usize; 3]; 6] = [
            [wall_sem(11), wall_sem(10), wall_sem(9)],
            [wall_sem(12), ear.concha_mid[0], wall_sem(8)],
            [wall_sem(13), ear.concha_mid[1], wall_sem(7)],
            [wall_sem(0), ear.concha_mid[2], wall_sem(6)],
            [wall_sem(1), ear.concha_mid[3], wall_sem(5)],
            [wall_sem(2), wall_sem(3), wall_sem(4)],
        ];
        for c in 0..5 {
            for r in 0..2 {
                let q = if !is_right {
                    vec![grid[c][r], grid[c + 1][r], grid[c + 1][r + 1], grid[c][r + 1]]
                } else {
                    vec![grid[c][r], grid[c][r + 1], grid[c + 1][r + 1], grid[c + 1][r]]
                };
                body_faces.push(q);
                body_face_zones.push(FaceZone::Ear);
            }
        }
    };
    push_ear_faces(&LEFT_EAR_LOOP, &ear_l, false);
    push_ear_faces(&RIGHT_EAR_LOOP, &ear_r, true);

    let n_body_verts = point_region.len();
    let gen_offset = n_body_verts - data.n_verts;
    let smooth_cap_faces = data.faces[data.n_body_faces..].to_vec();

    // Precompute external vermilion neighbor vertices for each `OUTER_MOUTH_LOOP[k]`.
    let m_excl: HashSet<usize> = OUTER_MOUTH_LOOP
        .iter()
        .chain(MOUTH_LOOP.iter())
        .copied()
        .collect();
    let mut outer_mouth_ext_nbs: [Vec<usize>; 16] = std::array::from_fn(|_| Vec::new());
    for (k, &ov) in OUTER_MOUTH_LOOP.iter().enumerate() {
        let mut nbs = Vec::new();
        for f in &body_faces {
            if f.contains(&ov) {
                let m = f.len();
                for j in 0..m {
                    if f[j] == ov {
                        for nb in [f[(j + 1) % m], f[(j + m - 1) % m]] {
                            if !m_excl.contains(&nb) && !nbs.contains(&nb) {
                                nbs.push(nb);
                            }
                        }
                    }
                }
            }
        }
        outer_mouth_ext_nbs[k] = nbs;
    }

    // Verify closed manifold (with smooth cap) and 1 connected component on topology init.
    #[cfg(debug_assertions)]
    {
        let mut all_f = body_faces.clone();
        all_f.extend(smooth_cap_faces.iter().cloned());
        let mut ec: HashMap<(usize, usize), usize> = HashMap::new();
        for f in &all_f {
            for k in 0..f.len() {
                *ec.entry(canon_edge(f[k], f[(k + 1) % f.len()])).or_insert(0) += 1;
            }
        }
        let open = ec.values().filter(|&&c| c != 2).count();
        assert_eq!(open, 0, "F1 head cage topology has {open} open edges");
    }

    HeadCageTopo {
        n_body_verts,
        gen_offset,
        body_faces,
        body_face_zones,
        smooth_cap_faces,
        point_region,
        kept_face_map,
        lid_l,
        mid_l,
        back_l,
        lid_r,
        mid_r,
        back_r,
        mouth_r1,
        mouth_r2,
        mouth_r3,
        ear_l,
        ear_r,
        outer_mouth_ext_nbs,
        replaced_orig_verts,
    }
}

pub fn head_topo() -> &'static HeadCageTopo {
    static TOPO: OnceLock<HeadCageTopo> = OnceLock::new();
    TOPO.get_or_init(build_head_cage_topo)
}

/// Shift genital patch faces so any vertex `>= orig_n_verts` sits right after `head_topo().n_body_verts`.
pub fn shift_genital_faces(gen_faces: &[Vec<usize>], orig_n_verts: usize) -> Vec<Vec<usize>> {
    let off = head_topo().gen_offset;
    gen_faces
        .iter()
        .map(|f| {
            f.iter()
                .map(|&v| if v >= orig_n_verts { v + off } else { v })
                .collect()
        })
        .collect()
}

/// Classify every subdivided face (`cur_faces`) into `FaceZone::Skin`, `FaceZone::EyeSocket`,
/// or `FaceZone::MouthCavity` by propagating interior pocket vertex sets through `levels`
/// Catmull-Clark steps. Completely invariant to face reordering/splitting on feet, hands!
pub fn classify_surface_face_zones(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    cur_faces: &[Vec<usize>],
    levels: usize,
) -> Vec<FaceZone> {
    let ht = head_topo();
    let mut is_eye_v = vec![false; cage_nv];
    let mut is_mouth_v = vec![false; cage_nv];
    let mut is_ear_v = vec![false; cage_nv];
    for &v in ht
        .mid_l
        .iter()
        .chain(ht.back_l.iter())
        .chain(ht.mid_r.iter())
        .chain(ht.back_r.iter())
    {
        if v < cage_nv {
            is_eye_v[v] = true;
        }
    }
    for &v in ht
        .mouth_r2
        .iter()
        .chain(ht.mouth_r3.iter())
    {
        if v < cage_nv {
            is_mouth_v[v] = true;
        }
    }
    for ear in [&ht.ear_l, &ht.ear_r] {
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
            if v < cage_nv {
                is_ear_v[v] = true;
            }
        }
    }

    let mut cur_f = cage_faces.to_vec();
    for _ in 0..levels {
        let nv = is_eye_v.len();
        let mut e_map: HashMap<(usize, usize), usize> = HashMap::with_capacity(cur_f.len() * 4);
        let mut edges: Vec<(usize, usize)> = Vec::with_capacity(cur_f.len() * 2);
        for f in &cur_f {
            let m = f.len();
            for k in 0..m {
                let ek = canon_edge(f[k], f[(k + 1) % m]);
                e_map.entry(ek).or_insert_with(|| {
                    let id = edges.len();
                    edges.push(ek);
                    id
                });
            }
        }
        let ne = edges.len();
        let nf = cur_f.len();
        let mut next_eye = Vec::with_capacity(nv + ne + nf);
        let mut next_mouth = Vec::with_capacity(nv + ne + nf);
        let mut next_ear = Vec::with_capacity(nv + ne + nf);
        next_eye.extend_from_slice(&is_eye_v);
        next_mouth.extend_from_slice(&is_mouth_v);
        next_ear.extend_from_slice(&is_ear_v);
        for &(u, v) in &edges {
            next_eye.push(is_eye_v[u] || is_eye_v[v]);
            next_mouth.push(is_mouth_v[u] || is_mouth_v[v]);
            next_ear.push(is_ear_v[u] || is_ear_v[v]);
        }
        for f in &cur_f {
            next_eye.push(f.iter().any(|&v| is_eye_v[v]));
            next_mouth.push(f.iter().any(|&v| is_mouth_v[v]));
            next_ear.push(f.iter().any(|&v| is_ear_v[v]));
        }
        let edge_base = nv;
        let face_base = nv + ne;
        let mut next_f = Vec::with_capacity(nf * 4);
        for (fi, f) in cur_f.iter().enumerate() {
            let m = f.len();
            let fp = face_base + fi;
            for k in 0..m {
                let vc = f[k];
                let vn = f[(k + 1) % m];
                let vp = f[(k + m - 1) % m];
                let en = edge_base + e_map[&canon_edge(vc, vn)];
                let ep = edge_base + e_map[&canon_edge(vp, vc)];
                next_f.push(vec![vc, en, fp, ep]);
            }
        }
        is_eye_v = next_eye;
        is_mouth_v = next_mouth;
        is_ear_v = next_ear;
        cur_f = next_f;
    }

    cur_faces
        .iter()
        .map(|f| {
            if f.iter().any(|&v| v < is_mouth_v.len() && is_mouth_v[v]) {
                FaceZone::MouthCavity
            } else if f.iter().any(|&v| v < is_eye_v.len() && is_eye_v[v]) {
                FaceZone::EyeSocket
            } else if f.iter().any(|&v| v < is_ear_v.len() && is_ear_v[v]) {
                FaceZone::Ear
            } else {
                FaceZone::Skin
            }
        })
        .collect()
}

/// Per-subdivided-vertex mask of interior mouth vertices (`MOUTH_LOOP` and `mouth_r1..r3`, plus
/// subdivided edge/face vertices strictly inside `OUTER_MOUTH_LOOP`) so outer-skin face landmarks
/// (`stomion`, `lip_upper`, `lip_lower`, `mouth_corner_l/r`) never drift into the sealed inner-lip
/// cushion.
pub fn mouth_interior_vertex_mask(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    n_subdiv_verts: usize,
    levels: usize,
) -> Vec<bool> {
    let ht = head_topo();
    let mut is_in = vec![false; cage_nv];
    for &v in MOUTH_LOOP
        .iter()
        .chain(ht.mouth_r1.iter())
        .chain(ht.mouth_r2.iter())
        .chain(ht.mouth_r3.iter())
    {
        if v < cage_nv {
            is_in[v] = true;
        }
    }
    let mut cur_f = cage_faces.to_vec();
    for _ in 0..levels {
        let nv = is_in.len();
        let mut e_map: HashMap<(usize, usize), usize> = HashMap::with_capacity(cur_f.len() * 4);
        let mut edges: Vec<(usize, usize)> = Vec::with_capacity(cur_f.len() * 2);
        for f in &cur_f {
            let m = f.len();
            for k in 0..m {
                let ek = canon_edge(f[k], f[(k + 1) % m]);
                e_map.entry(ek).or_insert_with(|| {
                    let id = edges.len();
                    edges.push(ek);
                    id
                });
            }
        }
        let ne = edges.len();
        let nf = cur_f.len();
        let mut next_in = Vec::with_capacity(nv + ne + nf);
        next_in.extend_from_slice(&is_in);
        for &(u, v) in &edges {
            next_in.push(is_in[u] || is_in[v]);
        }
        for f in &cur_f {
            next_in.push(f.iter().any(|&v| is_in[v]));
        }
        let edge_base = nv;
        let face_base = nv + ne;
        let mut next_f = Vec::with_capacity(nf * 4);
        for (fi, f) in cur_f.iter().enumerate() {
            let m = f.len();
            let fp = face_base + fi;
            for k in 0..m {
                let vc = f[k];
                let vn = f[(k + 1) % m];
                let vp = f[(k + m - 1) % m];
                let en = edge_base + e_map[&canon_edge(vc, vn)];
                let ep = edge_base + e_map[&canon_edge(vp, vc)];
                next_f.push(vec![vc, en, fp, ep]);
            }
        }
        is_in = next_in;
        cur_f = next_f;
    }
    if is_in.len() < n_subdiv_verts {
        is_in.resize(n_subdiv_verts, false);
    }
    is_in
}

/// Propagate per-face `FaceZone` tags through Catmull-Clark steps (each m-gon splits into m quads
/// inheriting its parent zone).
pub fn propagate_face_zones(
    cage_faces: &[Vec<usize>],
    cage_zones: &[FaceZone],
    levels: usize,
) -> Vec<FaceZone> {
    let mut cur_z: Vec<FaceZone> = cage_zones.to_vec();
    let mut cur_lens: Vec<usize> = cage_faces.iter().map(|f| f.len()).collect();
    for _ in 0..levels {
        let total: usize = cur_lens.iter().sum();
        let mut next_z = Vec::with_capacity(total);
        let mut next_lens = Vec::with_capacity(total);
        for (&z, &m) in cur_z.iter().zip(cur_lens.iter()) {
            for _ in 0..m {
                next_z.push(z);
                next_lens.push(4);
            }
        }
        cur_z = next_z;
        cur_lens = next_lens;
    }
    cur_z
}

/// Target anatomical upper-lid cage height above eyeball center `ec.y` (as a fraction of `eye_r`).
/// Calibrated so after Catmull-Clark subdivision (which pulls the lid margin slightly outward
/// toward the orbital loop and socket mid-ring) the upper lid covers the top 10–20% of the iris
/// (`EYE_IRIS_DEG = 26.5°`) at rest.
fn lid_upper_ratio(age: f64) -> f64 {
    if age <= 55.0 {
        0.20
    } else {
        let t = smoothstep01((age - 55.0) / 35.0);
        0.20 + (0.25 - 0.20) * t
    }
}

/// Apply F1 head cage surgery on the 1,621-vertex body cage:
/// 2. Symmetrize outer eye loops when near-symmetric (eliminates female1605's 6mm base-cage eye-cap asymmetry).
/// 3. Build symmetric almond eye pockets (`lid`, `mid`, `back`) with smooth bevel angles (0 folds)
///    and eyeball clearance shell (`>= 1.12 * eye_r`).
/// 4. Seal `MOUTH_LOOP` cleanly at rest (zero teeth visible, zero coincident vertices) and build the
///    3-ring watertight mouth cavity with smooth bevel angles (0 folds).
///
/// Resizes `body_verts` from `1621` to `head_topo().n_body_verts` and updates `l-eye`/`r-eye` joints
/// to the exact anatomical eyeball centers.
pub fn apply_head_cage_surgery(
    body_verts: &mut Vec<Vec3>,
    joints: &mut [Vec3],
    data: &PersonBodyData,
    _sex: PersonSex,
    lv: &LeverValues,
    _auto_age: bool,
    regions: &BTreeMap<String, RegionDial>,
) -> HeadGeometryMeta {
    let topo = head_topo();
    debug_assert_eq!(body_verts.len(), data.n_verts);
    body_verts.resize(topo.n_body_verts, Vec3::ZERO);

    let neck_ji = data.joint_index["neck"];
    let le_ji = data.joint_index["l-eye"];
    let re_ji = data.joint_index["r-eye"];
    let mouth_ji = data.joint_index["mouth"];
    let jaw_ji = data.joint_index["jaw"];

    let neck = joints[neck_ji];
    let le_raw = joints[le_ji];
    let re_raw = joints[re_ji];

    // Orthonormal upright head frame (ex = left +X, ey = up +Y, ez = forward +Z).
    // Snap to exact world +X when eye joints are within 2 deg of horizontal so tiny ~0.5 mm
    // joint jitter on reference tables never tilts the symmetric almond eye sockets.
    let ex = {
        let d = le_raw.sub(re_raw);
        let l = d.length();
        if l > 1e-6 {
            let u = d.scale(1.0 / l);
            if u.x > 0.9993 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                u
            }
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        }
    };
    let up_raw = Vec3::new(0.0, 1.0, 0.0);
    let ey = {
        let u = up_raw.sub(ex.scale(up_raw.dot(ex)));
        let l = u.length();
        if l > 1e-6 { u.scale(1.0 / l) } else { up_raw }
    };
    let ez = ex.cross(ey).normalize();
    let origin_ref = le_raw.add(re_raw).scale(0.5);

    let to_local = |p: Vec3| -> Vec3 {
        let d = p.sub(origin_ref);
        Vec3::new(d.dot(ex), d.dot(ey), d.dot(ez))
    };
    let to_world = |q: Vec3| -> Vec3 {
        origin_ref
            .add(ex.scale(q.x))
            .add(ey.scale(q.y))
            .add(ez.scale(q.z))
    };

    // Measure outer eye loop centers in head-local coordinates.
    let loop_mean = |verts: &[Vec3], lp: &[usize; 8]| -> Vec3 {
        let mut s = Vec3::ZERO;
        for &vi in lp {
            s = s.add(to_local(verts[vi]));
        }
        s.scale(1.0 / 8.0)
    };
    let mut cl = loop_mean(body_verts, &LEFT_EYE_LOOP);
    let mut cr = loop_mean(body_verts, &RIGHT_EYE_LOOP);
    let ipd_pre = (cl.x - cr.x).abs().max(0.032);

    let head_dial = regions.get("head").copied().unwrap_or_default();
    let head_sz_dial = head_dial.size.clamp(0.25, 4.0);
    let head_w_dial = head_dial.width.clamp(0.25, 4.0);
    let head_l_dial = head_dial.length.clamp(0.25, 4.0);
    let head_d_dial = head_dial.depth.clamp(0.25, 4.0);
    let h_x_scale = head_sz_dial * head_w_dial;
    let h_y_scale = head_sz_dial * head_l_dial;
    let h_z_scale = head_sz_dial * head_d_dial;

    // 2. Un-invert base-cage eye loops (`female1605` & elderly morphs droop `LEFT/RIGHT_EYE_LOOP`
    //    lower verts 8-17 mm below the true orbital bezel `LEFT/RIGHT_ORBIT_RING`, pulling the
    //    lower eyelid skin across the eyeball like a curtain!), then symmetrize near-symmetric loops.
    let orbit_bounds = |orb_lp: &[usize; 8], rev_sem: bool| {
        let mut lo = 0.0;
        let mut hi = 0.0;
        for (k, &index) in orb_lp.iter().enumerate() {
            let sem_k = if rev_sem { (8 - k) % 8 } else { k };
            let y = to_local(body_verts[index]).y;
            if matches!(sem_k, 1 | 2 | 3) {
                lo += y;
            } else if matches!(sem_k, 5 | 6 | 7) {
                hi += y;
            }
        }
        (lo / 3.0, hi / 3.0)
    };
    let (l_r1_lo, l_r1_hi) = orbit_bounds(&LEFT_ORBIT_RING, false);
    let (r_r1_lo, r_r1_hi) = orbit_bounds(&RIGHT_ORBIT_RING, true);
    let head_scale = (ipd_pre / 0.063).clamp(0.30, 2.00);
    for (eye_lp, orb_lp, rev_sem, r1_lo_y, r1_hi_y) in [
        (&LEFT_EYE_LOOP, &LEFT_ORBIT_RING, false, l_r1_lo, l_r1_hi),
        (&RIGHT_EYE_LOOP, &RIGHT_ORBIT_RING, true, r_r1_lo, r_r1_hi),
    ] {
        let r1_cy = 0.5 * (r1_lo_y + r1_hi_y);
        let r1_hh = (0.5 * (r1_hi_y - r1_lo_y)).max(0.0016 * head_scale);
        for k in 0..8 {
            let sem_k = if rev_sem { (8 - k) % 8 } else { k };
            let qr = to_local(body_verts[orb_lp[k]]);
            let qe_orig = to_local(body_verts[eye_lp[k]]);
            let mut qe = qe_orig;
            let dy_target = match sem_k {
                1 | 3 => -r1_hh * 0.78,
                2 => -r1_hh * 0.90,
                5 | 7 => r1_hh * 0.78,
                6 => r1_hh * 0.90,
                _ => (qr.y - r1_cy) * 0.85,
            };
            qe.y = r1_cy + dy_target;
            let z_target = qr.z - 0.0014 * head_scale;
            qe.z = 0.25 * qe.z.min(qr.z + 0.0004 * head_scale) + 0.75 * z_target;
            qe.x = 0.35 * qe.x + 0.65 * qr.x;
            let blended = qe_orig.add(qe.sub(qe_orig));
            body_verts[eye_lp[k]] = to_world(blended);
        }
    }
    cl = loop_mean(body_verts, &LEFT_EYE_LOOP);
    cr = loop_mean(body_verts, &RIGHT_EYE_LOOP);

    // Always symmetrize base-cage outer eye loops (and orbital bezels on un-inverted cages):
    // `female1605` carries a ~6 mm base L/R eye-cap asymmetry, while all `eye_l`/`eye_r` dials
    // (including mirrored `eyes.move` and intentional single-eye pulls) are applied cleanly on
    // the subdivided surface in `person_face::apply_eye_dials`.
    // Only skip snapping `ORBIT_RING` back to `x=0` symmetry when a non-ear cage dial translates
    // the face laterally in X (`jaw`/`nose`/`mouth`/`head` `move.x != 0`).
    let has_cage_x_shift = regions.iter().any(|(k, d)| {
        !crate::person_rules::is_fine_face_region(k)
            && !matches!(k.as_str(), "ear_l" | "ear_r")
            && d.move_xyz.x.abs() > 1e-6
    });
    let sym_eyes = !has_cage_x_shift;
    if sym_eyes {
        for k in 0..8 {
            let li = LEFT_EYE_LOOP[k];
            let ri = RIGHT_EYE_LOOP[(8 - k) % 8];
            let ql = to_local(body_verts[li]);
            let qr = to_local(body_verts[ri]);
            let ax = 0.5 * (ql.x.abs() + qr.x.abs());
            let ay = 0.5 * (ql.y + qr.y);
            let az = 0.5 * (ql.z + qr.z);
            body_verts[li] = to_world(Vec3::new(ax, ay, az));
            body_verts[ri] = to_world(Vec3::new(-ax, ay, az));
        }
        if !has_cage_x_shift {
            for k in 0..8 {
                let li = LEFT_ORBIT_RING[k];
                let ri = RIGHT_ORBIT_RING[(8 - k) % 8];
                let ql = to_local(body_verts[li]);
                let qr = to_local(body_verts[ri]);
                let ax = 0.5 * (ql.x.abs() + qr.x.abs());
                let ay = 0.5 * (ql.y + qr.y);
                let az = 0.5 * (ql.z + qr.z);
                let sl = Vec3::new(ax, ay, az);
                let sr = Vec3::new(-ax, ay, az);
                body_verts[li] = to_world(ql.add(sl.sub(ql)));
                body_verts[ri] = to_world(qr.add(sr.sub(qr)));
            }
        }
        cl = loop_mean(body_verts, &LEFT_EYE_LOOP);
        cr = loop_mean(body_verts, &RIGHT_EYE_LOOP);
    }

    // Measure vertical head scale so extreme wide-head (`head.width=1.35`) keeps proportional eyeball radius!
    let mut head_y_max = f64::NEG_INFINITY;
    for vi in 0..data.n_verts {
        if !topo.replaced_orig_verts.contains(&vi) && body_verts[vi].y > head_y_max {
            head_y_max = body_verts[vi].y;
        }
    }
    let head_j = joints[data.joint_index["head"]];
    let head_mv_y = head_dial.move_xyz.y;
    let d_nh_uw = ((head_j.y - head_mv_y) - neck.y) / (0.58 + 0.42 * h_y_scale);
    let head_piv_y = neck.y + 0.58 * d_nh_uw;
    let head_y_max_uw = head_piv_y + ((head_y_max - head_mv_y) - head_piv_y) / h_y_scale;
    let head_h_uw = (head_y_max_uw - neck.y).max(0.11);
    let head_h = (head_y_max - neck.y).max(0.11);
    let ipd_v = head_h / 4.25;
    let ipd = (cl.x - cr.x).abs().max(0.032);

    // Measure outer loop horizontal half-width (symmetric average).
    let outer_hw_for = |verts: &[Vec3], lp: &[usize; 8]| -> f64 {
        let mut xmin = f64::INFINITY;
        let mut xmax = f64::NEG_INFINITY;
        for &vi in lp {
            let q = to_local(verts[vi]);
            xmin = xmin.min(q.x);
            xmax = xmax.max(q.x);
        }
        0.5 * (xmax - xmin)
    };
    let avg_outer_hw = 0.5 * (outer_hw_for(body_verts, &LEFT_EYE_LOOP) + outer_hw_for(body_verts, &RIGHT_EYE_LOOP));

    // Eyeball radius: compute unwarped base dimensions and scale anisotropically by
    // `(h_x_scale, h_y_scale, h_z_scale)` so coarse `head` dials (`size`, `width`, `length`, `depth`)
    // carry the entire eye socket by an exact affine map (`< 0.5 mm` shape error) while leaving
    // all default `head` bodies bit-for-bit identical.
    let ipd_uw = (ipd / h_x_scale).max(0.016);
    let ipd_v_uw = (head_h_uw / 4.25).max(0.016);
    let outer_hw_uw = avg_outer_hw / h_x_scale;
    let eye_scale_uw = ipd_uw.min(0.45 * ipd_uw + 0.55 * ipd_v_uw);
    let eye_r_uw = (eye_scale_uw * 0.192)
        .min(outer_hw_uw * 0.92)
        .max(0.0025);
    let eye_r_x = eye_r_uw * h_x_scale;
    let eye_r_v = eye_r_uw * h_y_scale;
    let eye_r_z = eye_r_uw * h_z_scale;
    let eye_r = (eye_r_uw * head_sz_dial * head_w_dial.min(head_l_dial).min(head_d_dial).min(1.0))
        .max(0.0025);
    let target_up = eye_r_v * lid_upper_ratio(lv.age);
    let target_lo = eye_r_v * 0.34;

    // Canonical semantic almond profile for the 8 slots:
    // 0:inner, 1:lo_in, 2:lo_mid, 3:lo_out, 4:outer, 5:up_out, 6:up_mid, 7:up_in
    const ALMOND_LOCAL: [(f64, f64); 8] = [
        (-1.00, -0.05), // 0: inner canthus
        (-0.50, -0.82), // 1: lower-inner
        (0.00, -1.00),  // 2: lower-mid
        (0.52, -0.80),  // 3: lower-outer
        (1.00, 0.04),   // 4: outer canthus (gentle positive tilt)
        (0.50, 0.78),   // 5: upper-outer (graceful almond taper)
        (-0.04, 1.00),  // 6: upper-mid (classic nasal-shifted arch peak)
        (-0.52, 0.80),  // 7: upper-inner
    ];

    // 3. Build symmetric almond eye pockets for left and right sides.
    let mut eye_centers_world = [Vec3::ZERO; 2];
    let avg_y_loops = 0.5 * (cl.y + cr.y);
    let avg_z_loops = 0.5 * (cl.z + cr.z);

    let side_specs: [(usize, f64, [usize; 8], [usize; 8], [usize; 8], [usize; 8], bool); 2] = [
        (0, 1.0, LEFT_EYE_LOOP, topo.lid_l, topo.mid_l, topo.back_l, false),
        (1, -1.0, RIGHT_EYE_LOOP, topo.lid_r, topo.mid_r, topo.back_r, true),
    ];

    for (si, sgn, outer_lp, lid_ids, mid_ids, back_ids, reversed_sem) in side_specs {
        // Compute this eye's loop center and horizontal bounds.
        let mut xmin = f64::INFINITY;
        let mut xmax = f64::NEG_INFINITY;
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        let mut z_sum = 0.0;
        for &vi in &outer_lp {
            let q = to_local(body_verts[vi]);
            xmin = xmin.min(q.x);
            xmax = xmax.max(q.x);
            ymin = ymin.min(q.y);
            ymax = ymax.max(q.y);
            z_sum += q.z;
        }
        let lx_mid = 0.5 * (xmin + xmax);
        let lx_half_uw = (0.5 * (xmax - xmin) / h_x_scale).max(eye_r_uw * 1.10);
        let ly_mid = if sym_eyes {
            avg_y_loops
        } else {
            0.5 * (ymin + ymax)
        };
        let lz_mid = if sym_eyes {
            avg_z_loops
        } else {
            z_sum / 8.0
        };

        // Eyeball center anchored directly to the true outer eye loop:
        // horizontally centered in the almond opening so left & right gaze clamps are balanced and
        // both inner and outer lid corners wrap symmetrically around the eyeball equator;
        // recessed `1.00 * eye_r_z` so the cornea sits naturally inside the orbital rim and
        // upper/lower eyelids + outer canthus wrap smoothly in front of the sphere.
        let ec = Vec3::new(lx_mid, ly_mid + 0.03 * eye_r_v, lz_mid - 1.00 * eye_r_z);
        eye_centers_world[si] = to_world(ec);

        // Lid almond horizontal half-width: strictly inside `eye_r_uw` (`0.78..0.82 * eye_r_uw`)
        // so after Catmull-Clark subdivision both inner and outer canthus corners wrap in front
        // of the eyeball equator (no sclera ever peeks past the outer corner at any clamped gaze)
        // while keeping `±20..25°` yaw iris travel unobstructed; scales linearly with `h_x_scale`
        // across the full `head.width <= 1.18` dial range (`< 0.5 mm` shape error) and gently
        // caps extreme wide-head (`head.width > 1.18`) lid stretch so the spherical eyeball
        // remains enclosed even at `head.width = 1.35`.
        let rx_lid_uw = (lx_half_uw * 0.62).clamp(eye_r_uw * 0.78, eye_r_uw * 0.82);
        let (rx_lid, sock_x_scale) = if h_x_scale > 1.18 {
            let rx = (rx_lid_uw * 1.18).min(0.82 * eye_r);
            (rx, (rx / rx_lid_uw).max(1.0))
        } else {
            (rx_lid_uw * h_x_scale, h_x_scale)
        };
        let ry_up = target_up.clamp(eye_r_v * 0.14, eye_r_v * 0.36);
        let ry_lo = target_lo.clamp(eye_r_v * 0.24, eye_r_v * 0.44);
        let r_shell_lid_uw = eye_r_uw * 1.15; // generous cage clearance -> >= 0.8 mm subdivided clearance!

        // Keep the outer loop outside the almond lid opening to prevent pinching.
        let min_outer_rx = rx_lid + 0.28 * eye_r_x;
        let min_outer_ry_up = ry_up + 0.34 * eye_r_v;
        let min_outer_ry_lo = ry_lo + 0.34 * eye_r_v;
        for k in 0..8 {
            let sem_k = if reversed_sem { (8 - k) % 8 } else { k };
            let (ax, ay) = ALMOND_LOCAL[sem_k];
            let vi = outer_lp[k];
            let mut q = to_local(body_verts[vi]);
            // Desired minimum radial reach outside lid ring
            let dx_cur = sgn * (q.x - lx_mid);
            // Smooth the MakeHuman base-cage lower-inner lid kink: `EYE_LOOP[1]` (`710`/`1520`)
            // sits almost at horizontal center (`x ≈ 0`), leaving a long flat chord `0->1` and a
            // pinched notch `1->2`. Pull `sem_k == 1` smoothly nasally so the lower-inner bezel
            // matches `sem_k == 7` (`up_in`) and `sem_k == 3` (`lo_out`) without breaking morph linearity.
            if sem_k == 1 {
                let want_x = lx_mid + sgn * (-0.50 * min_outer_rx);
                q.x = 0.35 * q.x + 0.65 * want_x;
            }
            // Ensure vertical separation on upper/lower outer loop
            if ay.abs() > 0.45 {
                let min_ry = if ay > 0.0 { min_outer_ry_up } else { min_outer_ry_lo };
                let want_y = ec.y + ay * min_ry;
                if ay > 0.0 && q.y < want_y {
                    q.y = want_y;
                } else if ay < 0.0 && q.y > want_y {
                    q.y = want_y;
                }
            }
            // Ensure horizontal separation at inner/outer corners and keep outer corner skin
            // ahead of the eyeball equator so the eyeball silhouette never peeks out past the lid.
            if ax.abs() > 0.85 {
                let want_dx = ax * min_outer_rx;
                if ax > 0.0 && dx_cur < want_dx {
                    q.x = lx_mid + sgn * want_dx;
                } else if ax < 0.0 && dx_cur > want_dx {
                    q.x = lx_mid + sgn * want_dx;
                }
                q.z = q.z.max(ec.z + 0.20 * eye_r_z);
            }
            // Ensure outer loop clears the eyeball ellipsoid smoothly in Z
            let rel_x_uw = (q.x - ec.x) / h_x_scale;
            let rel_y_uw = (q.y - ec.y) / h_y_scale;
            let r_xy2_uw = rel_x_uw * rel_x_uw + rel_y_uw * rel_y_uw;
            let r_outer_shell_uw = eye_r_uw * 1.24;
            if r_xy2_uw < r_outer_shell_uw * r_outer_shell_uw {
                let min_z = ec.z + (r_outer_shell_uw * r_outer_shell_uw - r_xy2_uw).sqrt() * h_z_scale;
                if q.z < min_z {
                    q.z = min_z;
                }
            }
            body_verts[vi] = to_world(q);
        }

        // Place lid_ring, mid_ring, and back_ring with smooth <= 55° turns (guaranteed 0 folds!).
        for k in 0..8 {
            let sem_k = if reversed_sem { (8 - k) % 8 } else { k };
            let (ax, ay) = ALMOND_LOCAL[sem_k];
            let oq = to_local(body_verts[outer_lp[k]]);

            // 1) Lid margin ring: clean symmetric almond curving around the front of the eyeball sphere.
            let lx_almond = lx_mid + sgn * ax * rx_lid;
            let lx_inset = lx_mid + 0.78 * (oq.x - lx_mid);
            let lx = if ax.abs() > 0.85 || sem_k == 1 {
                lx_almond
            } else {
                0.75 * lx_almond + 0.25 * lx_inset
            };
            // Position upper and lower lid lines directly around `ec.y` with gentle linear
            // Catmull-Clark pullback compensation for outer-loop height variation across ages.
            let ry_side = if ay >= 0.0 { ry_up } else { ry_lo };
            let mut ly = ec.y + ay * ry_side;
            if ay.abs() > 0.45 {
                let exp_oq_y = ec.y + ay * (ry_side + 0.34 * eye_r_v);
                let excess = (oq.y - exp_oq_y).clamp(-0.55 * eye_r_v, 0.55 * eye_r_v);
                let comp = if ay > 0.0 { 0.22 } else { 0.26 };
                ly -= comp * excess;
            }
            let dx_ec_uw = (lx - ec.x) / sock_x_scale;
            let dy_ec_uw = (ly - ec.y) / h_y_scale;
            let r_xy2_uw = dx_ec_uw * dx_ec_uw + dy_ec_uw * dy_ec_uw;
            // Follow the eyeball ellipsoid smoothly in Z WITHOUT blowing `(lx, ly)` radially outward:
            // pushing only in Z when `r_xy < r_shell_lid_uw` guarantees the exact anatomical upper
            // and lower eyelid lines wrap cleanly around the front of the eyeball on every body!
            let lid_q = if r_xy2_uw < r_shell_lid_uw * r_shell_lid_uw {
                let z_dome = ec.z + (r_shell_lid_uw * r_shell_lid_uw - r_xy2_uw).sqrt() * h_z_scale;
                // Keep gently behind `oq.z` when `oq.z` is already well ahead of the dome,
                // never pushing behind `z_dome` so the lid rim hugs the eyeball without widening `ly`.
                let lz = z_dome.max((oq.z - 0.06 * eye_r_z).min(z_dome + 0.08 * eye_r_z));
                Vec3::new(lx, ly, lz)
            } else {
                // Outside `r_shell_lid_uw` (at inner/outer corners): sit smoothly recessed behind `oq.z`
                let lz = (oq.z - 0.12 * eye_r_z).max(ec.z + 0.10 * eye_r_z);
                Vec3::new(lx, ly, lz)
            };
            body_verts[lid_ids[k]] = to_world(lid_q);

            // 2) Mid socket ring: steps back cleanly behind eyeball equator (`-0.34 * eye_r_z`)
            //    at moderate radial clearance (`1.24 * eye_r_uw`) so `lid -> mid` goes smoothly
            //    backward rather than flaring radially outward.
            let dir_xy_uw = Vec3::new((lid_q.x - ec.x) / sock_x_scale, (lid_q.y - ec.y) / h_y_scale, 0.0);
            let dir_len_uw = dir_xy_uw.length().max(1e-6);
            let rad_xy_uw = dir_xy_uw.scale(1.0 / dir_len_uw);
            let mid_r_uw = (dir_len_uw * 1.04).max(eye_r_uw * 1.24);
            let mid_q = Vec3::new(
                ec.x + rad_xy_uw.x * mid_r_uw * sock_x_scale,
                ec.y + rad_xy_uw.y * mid_r_uw * h_y_scale,
                ec.z - 0.34 * eye_r_z,
            );
            body_verts[mid_ids[k]] = to_world(mid_q);

            // 3) Back socket ring: tapers smoothly behind eyeball (`0.72 * eye_r_uw`) to close the 8-gon back cap
            let back_r_uw = eye_r_uw * 0.72;
            let back_q = Vec3::new(
                ec.x + rad_xy_uw.x * back_r_uw * sock_x_scale,
                ec.y + rad_xy_uw.y * back_r_uw * h_y_scale,
                ec.z - 1.38 * eye_r_z,
            );
            body_verts[back_ids[k]] = to_world(back_q);
        }
    }

    // Update eye joints so p.joints["l-eye"] and p.joints["r-eye"] sit at the exact eyeball centers!
    joints[le_ji] = eye_centers_world[0];
    joints[re_ji] = eye_centers_world[1];

    // 4. Closed-at-rest watertight mouth cavity starting from `OUTER_MOUTH_LOOP` (the visible
    //    lip contact ring) through `MOUTH_LOOP` (the 16 inner-lip entry verts, which in the base
    //    mesh poked forward through the lips and folded at the corners) and
    //    `mouth_r1..r3` into the oral cavity.
    const MOUTH_PAIRS: [(usize, usize); 7] = [
        (2, 0),   // 759 <-> 757
        (3, 15),  // 117 <-> 119
        (4, 14),  // 116 <-> 118
        (5, 13),  // 841 <-> 43
        (6, 12),  // 922 <-> 924
        (7, 11),  // 923 <-> 925
        (8, 10),  // 1569 <-> 1567
    ];
    let m_scale = (ipd_v / 0.062).clamp(0.55, 1.35);
    let seal_half_gap = (0.00012 * m_scale).max(0.00009);
    let corner_half_gap = (0.00038 * m_scale).max(0.00026);

    // 4a-0. Ensure every `OUTER_MOUTH_LOOP` inner-lip contact vertex sits cleanly behind its
    //       adjacent external vermilion rim (`>= 2.0 mm` scaled) so it cannot protrude
    //       and invert the vermilion roll! (No-op on bodies whose lips already roll inward.)
    let min_lip_recess = (0.0024 * m_scale).max(0.0012);
    for k in 0..16 {
        let nbs = &topo.outer_mouth_ext_nbs[k];
        if nbs.is_empty() {
            continue;
        }
        let mut z_sum = 0.0;
        for &nb in nbs {
            z_sum += to_local(body_verts[nb]).z;
        }
        let ext_z = z_sum / (nbs.len() as f64);
        let vi = OUTER_MOUTH_LOOP[k];
        let mut q = to_local(body_verts[vi]);
        if q.z > ext_z - min_lip_recess {
            q.z = ext_z - min_lip_recess;
            body_verts[vi] = to_world(q);
        }
    }

    // 4a. Gently un-cross `OUTER_MOUTH_LOOP` at rest so upper vermilion inner margin sits cleanly
    //     above lower vermilion inner margin (`~1.5 mm` closed contact at center, `~2.3 mm` hidden
    //     inner corner bevel so upper/lower corner quads always have `dy > dx` -> positive dot!).
    let mut corner_crossed = [false; 2];
    for &(u_k, l_k) in &MOUTH_PAIRS {
        let vu = OUTER_MOUTH_LOOP[u_k];
        let vl = OUTER_MOUTH_LOOP[l_k];
        let qu = to_local(body_verts[vu]);
        let ql = to_local(body_verts[vl]);
        let is_c_pair = (u_k == 2 && l_k == 0) || (u_k == 8 && l_k == 10);
        if u_k == 2 && ql.y > qu.y {
            corner_crossed[0] = true;
        }
        if u_k == 8 && ql.y > qu.y {
            corner_crossed[1] = true;
        }
        let hg = if is_c_pair { corner_half_gap } else { seal_half_gap };
        let y_mid = if ql.y > qu.y {
            if regions
                .get("jaw")
                .is_some_and(|d| (d.length - 1.0).abs() > 1e-6 || (d.size - 1.0).abs() > 1e-6)
            {
                0.5 * (qu.y + ql.y)
            } else {
                qu.y - hg * 0.5
            }
        } else {
            0.5 * (qu.y + ql.y)
        };
        let mut nu = qu;
        let mut nl = ql;
        if nu.y - nl.y > 2.0 * hg || nu.y - nl.y < 1.2 * hg {
            nu.y = y_mid + hg;
            nl.y = y_mid - hg;
        }
        // Keep corner-adjacent pairs `(2,0)` and `(8,10)` aligned laterally so corners stay convex.
        // For central pairs, never let the lower lip inner contact jut forward of the upper lip
        // inner contact (prevents under-bite lip gaps exposing the oral interior).
        if is_c_pair {
            let x_mid = 0.5 * (qu.x + ql.x);
            nu.x = x_mid;
            nl.x = x_mid;
        } else if nl.z > nu.z {
            nl.z = nu.z;
        }
        body_verts[vu] = to_world(nu);
        body_verts[vl] = to_world(nl);
    }

    // Center the two outer lip corners (`758` = k=1, `1568` = k=9) vertically between their
    // upper/lower neighbors and keep `dx` compact (`<= 0.55 mm` beyond `k=0,2` / `k=8,10`) so
    // upper/lower corner quads always have `dy/dx > 1.8` (positive dihedral dot on all 16 bodies!).
    let jaw_vert_dial = regions
        .get("jaw")
        .is_some_and(|d| (d.length - 1.0).abs() > 1e-6 || (d.size - 1.0).abs() > 1e-6);
    for (ci, &(c_k, u_k, l_k, sgn, ext_lo)) in [
        (1usize, 2usize, 0usize, 1.0_f64, 110usize),
        (9usize, 8usize, 10usize, -1.0_f64, 916usize),
    ]
    .iter()
    .enumerate()
    {
        let vc = OUTER_MOUTH_LOOP[c_k];
        let vu = OUTER_MOUTH_LOOP[u_k];
        let vl = OUTER_MOUTH_LOOP[l_k];
        let mut qu = to_local(body_verts[vu]);
        let mut ql = to_local(body_verts[vl]);
        let mut qc = to_local(body_verts[vc]);
        let pair_mid = 0.5 * (qu.y + ql.y);
        if corner_crossed[ci] && qc.y < pair_mid - 0.0005 {
            let y_c = qc.y;
            qu.y = y_c + corner_half_gap;
            ql.y = y_c - corner_half_gap;
            body_verts[vu] = to_world(qu);
            body_verts[vl] = to_world(ql);
        } else {
            qc.y = pair_mid;
        }
        // Under extreme `jaw` length/size pulls (`jaw length=2.0`), keep the inner lower-corner
        // lip vertex (`757`/`1567`) above its outer lower-lip neighbor (`110`/`916`).
        if jaw_vert_dial {
            let q_ext = to_local(body_verts[ext_lo]);
            let min_ly = q_ext.y + 0.0008 * m_scale;
            if ql.y < min_ly {
                ql.y = min_ly;
                qu.y = ql.y + 2.0 * corner_half_gap;
                qc.y = 0.5 * (qu.y + ql.y);
                body_verts[vu] = to_world(qu);
                body_verts[vl] = to_world(ql);
            }
        }
        let max_x = (sgn * qc.x).max(sgn * qu.x).max(sgn * ql.x);
        let corner_dx = (0.00024 * m_scale).max(0.00016);
        qc.x = sgn * max_x;
        let x_nb_target = sgn * (max_x - corner_dx);
        if (sgn * (qu.x - x_nb_target)).abs() > 1e-6 {
            qu.x = x_nb_target;
            ql.x = x_nb_target;
            body_verts[vu] = to_world(qu);
            body_verts[vl] = to_world(ql);
        }
        body_verts[vc] = to_world(qc);
    }
    // Guard philtrum-corner quads (`[758, 106, 109, 759]` / `[1568, 1569, 915, 912]`) when an
    // extreme `nose` dial stretches the subnasale (`109`/`915`) downward past the mouth-corner
    // cheek vertex (`106`/`912`) after lip recessing.
    if regions.get("nose").is_some_and(|d| d.has_cage_fields()) {
        for &(v_lo, v_hi) in &[(106usize, 109usize), (912usize, 915usize)] {
            let q_lo = to_local(body_verts[v_lo]);
            let mut q_hi = to_local(body_verts[v_hi]);
            let min_y = q_lo.y + 0.0008 * m_scale;
            if q_hi.y < min_y {
                q_hi.y = min_y;
                body_verts[v_hi] = to_world(q_hi);
            }
        }
    }

    // Measure `OUTER_MOUTH_LOOP` center & horizontal span after sealing.
    let mut om_local = [Vec3::ZERO; 16];
    let mut mc = Vec3::ZERO;
    let mut m_xmin = f64::INFINITY;
    let mut m_xmax = f64::NEG_INFINITY;
    for k in 0..16 {
        let q = to_local(body_verts[OUTER_MOUTH_LOOP[k]]);
        om_local[k] = q;
        mc = mc.add(q);
        m_xmin = m_xmin.min(q.x);
        m_xmax = m_xmax.max(q.x);
    }
    mc = mc.scale(1.0 / 16.0);
    let m_hw = (0.5 * (m_xmax - m_xmin)).max(0.014);
    let cav_scale = ipd_v.clamp(0.032, 0.090);

    // Per-slot curved lip seam height along `OUTER_MOUTH_LOOP`.
    let mut y_seam = [mc.y; 16];
    y_seam[1] = om_local[1].y;
    y_seam[9] = om_local[9].y;
    for &(u_k, l_k) in &MOUTH_PAIRS {
        let ym = 0.5 * (om_local[u_k].y + om_local[l_k].y);
        y_seam[u_k] = ym;
        y_seam[l_k] = ym;
    }

    // 4b. Re-place `MOUTH_LOOP` itself cleanly behind `OUTER_MOUTH_LOOP` as the smooth inner-lip
    //     entry ring (eliminates all base-cage lip poke-through and corner twists).
    let mut r0_local = [Vec3::ZERO; 16];
    let l_x_nb = 0.5 * (om_local[2].x + om_local[0].x);
    let l_x_nb2 = 0.5 * (om_local[3].x + om_local[15].x);
    let l_r0_cx = (0.78 * l_x_nb + 0.22 * l_x_nb2).min(om_local[1].x - 0.0018 * m_scale);
    let l_dx_step = (om_local[1].x - l_r0_cx).max(0.0018 * m_scale);
    let l_bz_c = (0.35 * l_dx_step).clamp(0.0010, 0.0022 * m_scale);

    let r_x_nb = 0.5 * (om_local[8].x + om_local[10].x);
    let r_x_nb2 = 0.5 * (om_local[7].x + om_local[11].x);
    let r_r0_cx = (0.78 * r_x_nb + 0.22 * r_x_nb2).max(om_local[9].x + 0.0018 * m_scale);
    let r_dx_step = (r_r0_cx - om_local[9].x).max(0.0018 * m_scale);
    let r_bz_c = (0.35 * r_dx_step).clamp(0.0010, 0.0022 * m_scale);

    let r0_corner_dx = (0.00024 * m_scale).max(0.00016);
    let r0_ry_c = (0.00042 * m_scale).max(0.00028);
    let r0_ry_mid = (0.00007 * m_scale).max(0.00005);
    let r0_bz_mid = (0.0028 * m_scale).max(0.0016);
    let r0_seal_lift = 0.0017 * m_scale;
    // Align upper/lower pair Z on `MOUTH_LOOP` and curve the sealed ~6 mm inner lip cushion gently
    // upward across TWO smooth steps (`OUTER_MOUTH_LOOP -> MOUTH_LOOP -> mouth_r1`): zero sharp
    // corner turns (0 folds on all 16 bodies) while keeping straight and angled rest camera rays
    // strictly on lip skin (0% interior cavity / teeth / gums / tongue visible at rest).
    let mut z_seam_r0 = [mc.z; 16];
    z_seam_r0[1] = om_local[1].z;
    z_seam_r0[9] = om_local[9].z;
    for &(u_k, l_k) in &MOUTH_PAIRS {
        let zp = om_local[u_k].z.min(om_local[l_k].z);
        z_seam_r0[u_k] = zp;
        z_seam_r0[l_k] = zp;
    }
    // Offset every corner and corner-adjacent vertex backward by the SAME `bz_c` relative to its
    // own `om_local[k].z` so corner quads remain strictly planar regardless of jaw Z-curvature!
    for k in 0..16 {
        let p = om_local[k];
        let lift_w = match k {
            4 | 5 | 6 | 12 | 13 | 14 => 1.0,
            3 | 7 | 11 | 15 => 0.90,
            _ => 0.78,
        };
        let y_r0_c = y_seam[k] + r0_seal_lift * lift_w;
        let q0 = match k {
            1 => Vec3::new(l_r0_cx, y_r0_c, p.z - l_bz_c),
            9 => Vec3::new(r_r0_cx, y_r0_c, p.z - r_bz_c),
            2 => Vec3::new(l_r0_cx - r0_corner_dx, y_r0_c + r0_ry_c, p.z - l_bz_c),
            0 => Vec3::new(l_r0_cx - r0_corner_dx, y_r0_c - r0_ry_c, p.z - l_bz_c),
            8 => Vec3::new(r_r0_cx + r0_corner_dx, y_r0_c + r0_ry_c, p.z - r_bz_c),
            10 => Vec3::new(r_r0_cx + r0_corner_dx, y_r0_c - r0_ry_c, p.z - r_bz_c),
            3..=7 => Vec3::new(mc.x + (p.x - mc.x) * 0.95, y_r0_c + r0_ry_mid, z_seam_r0[k] - r0_bz_mid),
            _ => Vec3::new(mc.x + (p.x - mc.x) * 0.95, y_r0_c - r0_ry_mid, z_seam_r0[k] - r0_bz_mid),
        };
        r0_local[k] = q0;
        body_verts[MOUTH_LOOP[k]] = to_world(q0);
    }

    // 4c. Place `mouth_r1..r3` behind `MOUTH_LOOP` (`r0_local`) to form the spacious oral cavity.
    for k in 0..16 {
        let p0 = r0_local[k];
        let (sx_norm, sy_norm) = match k {
            1 => (1.0, 0.0),
            9 => (-1.0, 0.0),
            2..=8 => {
                let ang = std::f64::consts::PI * ((k - 1) as f64) / 8.0;
                let cx = ang.cos();
                let sy = ang.sin();
                (cx.signum() * cx.abs().powf(0.45), sy.powf(0.45))
            }
            _ => {
                let step = if k == 0 { 7 } else { k - 9 };
                let ang = std::f64::consts::PI + std::f64::consts::PI * (step as f64) / 8.0;
                let cx = ang.cos();
                let sy = ang.sin();
                (cx.signum() * cx.abs().powf(0.45), -sy.abs().powf(0.45))
            }
        };

        let is_corner_nb = matches!(k, 0 | 2 | 8 | 10);
        let r1_ry = if is_corner_nb {
            (0.012 * cav_scale).max(0.00050)
        } else {
            (0.006 * cav_scale).max(0.00030)
        };
        let nose_fwd_extreme = regions.get("nose").is_some_and(|d| d.move_xyz.z > 0.012);
        let z_r1_base = if nose_fwd_extreme {
            match k {
                0 | 2 => p0.z.min(r0_local[1].z + 0.0018 * m_scale),
                8 | 10 => p0.z.min(r0_local[9].z + 0.0018 * m_scale),
                _ => p0.z,
            }
        } else {
            p0.z
        };
        let q1 = Vec3::new(
            mc.x + (p0.x - mc.x) * 0.96,
            y_seam[k] + (0.0054 * m_scale).max(0.0046) + sy_norm * r1_ry,
            z_r1_base - 0.10 * cav_scale,
        );
        body_verts[topo.mouth_r1[k]] = to_world(q1);

        // Ring 2: spacious oral cavity enclosing teeth & tongue (`-0.58 * cav_scale` behind lips).
        let r2_rx = (m_hw * 0.86).min(0.44 * cav_scale);
        let r2_ry = 0.22 * cav_scale;
        let q2_y0 = 0.35 * y_seam[k] + 0.65 * mc.y;
        let q2 = Vec3::new(
            mc.x + sx_norm * r2_rx,
            q2_y0 + sy_norm * r2_ry,
            mc.z - 0.58 * cav_scale,
        );
        body_verts[topo.mouth_r2[k]] = to_world(q2);

        // Ring 3: bevelled rear pharyngeal taper (`-0.78 * cav_scale`, 58% radius) so r2->r3 and
        //         r3->back_cap each turn <= 50° -> guaranteed 0 folds!
        let r3_rx = r2_rx * 0.58;
        let r3_ry = r2_ry * 0.58;
        let q3 = Vec3::new(
            mc.x + sx_norm * r3_rx,
            mc.y + sy_norm * r3_ry,
            mc.z - 0.78 * cav_scale,
        );
        body_verts[topo.mouth_r3[k]] = to_world(q3);
    }

    let mouth_center_w = to_world(mc);
    joints[mouth_ji] = mouth_center_w;

    // Anatomical TMJ jaw hinge pivot (`mouth_c + (0, +0.28, -0.85) * cav_scale`) and chin tip (`jaw`).
    let jaw_pivot_w = to_world(Vec3::new(mc.x, mc.y + 0.28 * cav_scale, mc.z - 0.85 * cav_scale));
    let jaw_tip_w = joints[jaw_ji];

    // 5. Free-standing, anatomically sculpted pure-quad ear inserts (116 verts / 122 quads per ear).
    //    Symmetrize `LEFT_EAR_LOOP` and `RIGHT_EAR_LOOP` when near-symmetric (< 12 mm), relax the
    //    two valence-2 anterior boundary corners (`205`/`1013` and `256`/`1063`), and sculpt:
    //    cranioauricular sulcus groove behind ear (>= 4 mm deep), visible back surface with shadow
    //    line, rolled helix rim standing >= 8 mm off skull (head-scaled), scaphoid fossa, antihelix
    //    ridge, tragus, antitragus, deeper concha bowl (5×2 quad floor), and free-hanging earlobe.
    let mut ear_lr_err = 0.0_f64;
    for k in 0..14 {
        let ql = to_local(body_verts[LEFT_EAR_LOOP[k]]);
        let qr = to_local(body_verts[RIGHT_EAR_LOOP[(14 - k) % 14]]);
        ear_lr_err = ear_lr_err.max(Vec3::new(ql.x + qr.x, ql.y - qr.y, ql.z - qr.z).length());
    }
    if ear_lr_err < 0.012 {
        for k in 0..14 {
            let li = LEFT_EAR_LOOP[k];
            let ri = RIGHT_EAR_LOOP[(14 - k) % 14];
            let ql = to_local(body_verts[li]);
            let qr = to_local(body_verts[ri]);
            let ax = 0.5 * (ql.x.abs() + qr.x.abs());
            let ay = 0.5 * (ql.y + qr.y);
            let az = 0.5 * (ql.z + qr.z);
            body_verts[li] = to_world(Vec3::new(ax, ay, az));
            body_verts[ri] = to_world(Vec3::new(-ax, ay, az));
        }
    }

    // Relax the three valence-2 exterior boundary corners (`2`: 205/1013, `5`: 228/1035, `13`: 256/1063)
    // so `EAR_LOOP` is smoothly convex with 0 kinks and no dark triangular crease where the lower ear
    // meets the jaw.
    for &(lp, is_right) in &[(&LEFT_EAR_LOOP, false), (&RIGHT_EAR_LOOP, true)] {
        for &(sem_corner, keep_w) in &[(2usize, 0.25_f64), (5usize, 0.10_f64), (13usize, 0.25_f64)] {
            let ci = if is_right { (14 - sem_corner) % 14 } else { sem_corner };
            let pi = (ci + 13) % 14;
            let ni = (ci + 1) % 14;
            let qp = to_local(body_verts[lp[pi]]);
            let qn = to_local(body_verts[lp[ni]]);
            let qc = to_local(body_verts[lp[ci]]);
            let mid = qp.add(qn).scale(0.5);
            body_verts[lp[ci]] = to_world(qc.scale(keep_w).add(mid.scale(1.0 - keep_w)));
        }
    }

    // Canonical 14-slot semantic ear outline `(u_z, u_y)` aligned within ~15° of every
    // `LEFT_EAR_LOOP[0..14]` boundary sector (CCW viewed from +X left side, zero sector twist!):
    // Wider at the upper helix (`8..11`), tapering smoothly through the lower-posterior margin
    // (`6..7`) to a soft, distinct narrower hanging earlobe pad (`2..5`), with tragus (`0`),
    // intertragic notch (`1`), and helical crus (`12`).
    const EAR_OUTLINE: [(f64, f64); 14] = [
        (0.84, -0.06),  // 0: tragus (anterior mid-low, in front of ear canal)
        (0.76, -0.40),  // 1: intertragic notch
        (0.58, -0.66),  // 2: lobe anterior attach (gentle cheek-lobe indent)
        (0.46, -0.92),  // 3: lobe front-bottom belly
        (0.16, -1.04),  // 4: LOWEST TIP OF HANGING EARLOBE (`ear_lobe`)
        (-0.20, -0.92), // 5: lobe back-bottom (narrower soft pad)
        (-0.50, -0.58), // 6: antitragus / lower posterior taper toward lobe
        (-0.82, -0.20), // 7: lower-mid posterior helix
        (-1.08, 0.26),  // 8: broad mid-upper posterior helix (wider top!)
        (-0.98, 0.74),  // 9: upper-posterior helix peak (`ear_tip`)
        (-0.30, 1.04),  // 10: broad rounded helix crown (`ear_top`)
        (0.44, 0.92),   // 11: anterosuperior helix arch
        (0.84, 0.54),   // 12: anterior helix crus curving in over concha
        (0.86, 0.22),   // 13: supra-tragic notch between helical crus and tragus
    ];
    // Free-standing sulcus mask (`0` = flush anterior cheek/temple attachment, `1` = free-standing rim/lobe).
    const BEHIND_W: [f64; 14] = [
        0.00, 0.12, 0.42, 0.78, 0.94, 0.98, 1.00, 1.00, 1.00, 1.00, 0.94, 0.72, 0.30, 0.05,
    ];
    // Relative lateral stand-off along the 14 slots (peaks at broad posterior-superior helix `7..9`).
    const STAND_W: [f64; 14] = [
        0.44, 0.30, 0.38, 0.54, 0.66, 0.74, 0.86, 1.02, 1.14, 1.10, 0.94, 0.74, 0.54, 0.42,
    ];
    // Rolled cartilage helix rim mask (strongest around upper/posterior helix `7..12`, fades on lobe).
    const HELIX_W: [f64; 14] = [
        0.00, 0.00, 0.00, 0.00, 0.00, 0.15, 0.55, 0.90, 1.00, 1.00, 1.00, 0.95, 0.70, 0.15,
    ];
    // Antihelix Y-fold stem (`6..8`), superior crus (`9..10`), antitragus (`5..6`), and helical crus (`12`).
    const ANTI_W: [f64; 14] = [
        0.00, 0.00, 0.00, 0.10, 0.15, 0.72, 0.95, 1.05, 1.15, 0.95, 0.78, 0.25, 0.65, 0.00,
    ];
    // Lobe fleshiness weight (soft distinct cushion pad at `2..5`, zero on upper helix/scapha).
    const LOBE_W: [f64; 14] = [
        0.00, 0.12, 0.62, 0.95, 1.00, 0.88, 0.25, 0.00, 0.00, 0.00, 0.00, 0.00, 0.00, 0.00,
    ];

    let ear_side_specs: [(f64, &str, [usize; 14], &EarRingIds, bool); 2] = [
        (1.0, "ear_l", LEFT_EAR_LOOP, &topo.ear_l, false),
        (-1.0, "ear_r", RIGHT_EAR_LOOP, &topo.ear_r, true),
    ];

    let mut ear_standoff_mm = 0.0_f64;
    let mut ear_groove_depth_mm = 0.0_f64;
    let mut ear_lobe_free_mm = 0.0_f64;
    let mut ear_height_mm = 0.0_f64;

    // Anatomical brow-to-nose-base vertical reference in head-local coordinates.
    // Undo `mouth.move_xyz.y` so moving the mouth never nudges the ears!
    let ey_ref = 0.5 * (cl.y + cr.y);
    let y_brow_ref = ey_ref + 0.080 * head_h_uw * h_y_scale;
    let mc_y_unmoved = mc.y - regions.get("mouth").map(|d| d.move_xyz.y).unwrap_or(0.0);
    let y_nose_base_ref = 0.48 * ey_ref + 0.52 * mc_y_unmoved;
    let y_ear_anat = 0.5 * (y_brow_ref + y_nose_base_ref);

    for (sgn, rname, outer_lp, ear_ids, is_right) in ear_side_specs {
        let mut loop_q = [Vec3::ZERO; 14];
        let mut l_ymin = f64::INFINITY;
        let mut l_ymax = f64::NEG_INFINITY;
        let mut l_zmin = f64::INFINITY;
        let mut l_zmax = f64::NEG_INFINITY;
        let mut ax_raw = [0.0_f64; 14];
        for sem_k in 0..14 {
            let idx = if is_right { (14 - sem_k) % 14 } else { sem_k };
            let q = to_local(body_verts[outer_lp[idx]]);
            loop_q[sem_k] = q;
            ax_raw[sem_k] = sgn * q.x;
            l_ymin = l_ymin.min(q.y);
            l_ymax = l_ymax.max(q.y);
            l_zmin = l_zmin.min(q.z);
            l_zmax = l_zmax.max(q.z);
        }
        // Smooth local skull wall X around the 14 boundary slots so the ear follows skull curvature cleanly
        // without steep jaw-to-temple X-cliffs on heavy heads.
        let mut x_wall = ax_raw;
        for _ in 0..4 {
            let prev = x_wall;
            for k in 0..14 {
                x_wall[k] = 0.25 * prev[(k + 13) % 14] + 0.50 * prev[k] + 0.25 * prev[(k + 1) % 14];
            }
        }
        let x_root_avg = x_wall.iter().sum::<f64>() / 14.0;

        let loop_h = (l_ymax - l_ymin).max(0.030);
        let loop_d = (l_zmax - l_zmin).max(0.025);
        let loop_ymid = 0.5 * (l_ymin + l_ymax);
        let loop_zmid = l_zmin + 0.52 * loop_d;

        // Age- & head-scaled ear dimensions: compute unwarped base dimensions and scale
        // anisotropically by `(h_x_scale, h_y_scale, h_z_scale)` so coarse `head` dials carry the
        // free-standing ear with zero shape distortion!
        let base_ear_h_uw = (0.275 * head_h_uw)
            .clamp(0.036, 0.072)
            .min((loop_h / h_y_scale) * 0.90);
        let base_ear_d_uw = (0.56 * base_ear_h_uw).min((loop_d / h_z_scale) * 0.68);
        let base_ear_h = base_ear_h_uw * h_y_scale;
        let base_ear_d = base_ear_d_uw * h_z_scale;
        let u_scale_uw = (base_ear_h_uw / 0.062).clamp(0.55, 1.30);
        let u_scale = u_scale_uw * h_x_scale;
        let u_scale_z = u_scale_uw * h_z_scale;

        // Apply optional cage region dial (`ears` / `ear_l` / `ear_r`: `size`, `width`, `length`, `depth`, `move`).
        let dial = regions.get(rname).copied().unwrap_or_default();
        let s_sz = dial.size.clamp(0.45, 2.50);
        let s_w = dial.width.clamp(0.45, 2.50);
        let s_l = dial.length.clamp(0.45, 2.50);
        let s_d = dial.depth.clamp(0.45, 2.50);
        let sx_ear = s_sz * s_w;
        let sy_ear = s_sz * s_l;
        let sz_ear = s_sz * s_d;
        let ear_h = base_ear_h * sy_ear;

        let ear_cy_base = 0.55 * loop_ymid + 0.45 * y_ear_anat;
        let ear_cz_base = loop_zmid;
        // Feather `ear_l`/`ear_r` `move` across `EAR_LOOP -> sulcus -> sulcus_out ->
        // back -> pinna` so full ±25..30 mm ear moves translate the pinna freely while keeping
        // `sulcus` strictly inside `EAR_LOOP` (0 turned triangles).
        let mv_y = dial.move_xyz.y;
        let mv_z = dial.move_xyz.z.clamp(-0.006 * u_scale_z, 0.006 * u_scale_z);
        let x_move_raw = sgn * dial.move_xyz.x;
        let x_move_eff = x_move_raw.clamp(-0.002 * u_scale, 0.030 * u_scale);

        let ry_base = 0.5 * base_ear_h;
        let rz_base = 0.5 * base_ear_d;
        // Target ~14.8 mm cage stand-off at mid-back helix on adult -> ~12 mm after L2 Catmull-Clark (>= 8 mm bar!).
        let stand_off_unit = 0.0148 * u_scale;
        // Slight backward sweep of the pinna as it flares off the skull (anatomical ~15° posterior cant).
        let back_sweep_unit = 0.0042 * u_scale_z;

        // Anchor `ears.size`/`width`/`length`/`depth` (in Y and Z) on the exact anterior sulcus
        // root `p_root` (matching the L1 Catmull-Clark position of `sulcus[0]`, where `ear_root`
        // sits) while keeping X relative to the local skull wall `x_base`
        // so enlarged ears NEVER clip into a curved cheek/skull!
        let r_sulc = 0.66;
        let mut q_sulc_unit = [Vec3::ZERO; 14];
        let mut q_sout_unit = [Vec3::ZERO; 14];
        for sem_k in 0..14 {
            let (uz, uy) = EAR_OUTLINE[sem_k];
            let bw = BEHIND_W[sem_k];
            let lw = LOBE_W[sem_k];
            let x_sulc_base = 0.55 * x_wall[sem_k] + 0.45 * x_root_avg;
            let x_sout_base = 0.30 * x_wall[sem_k] + 0.70 * x_root_avg;
            let sulc_y_tuck = if lw > 0.2 { 0.19 * lw * ry_base } else { 0.0 };
            let sulc_x_u = x_sulc_base - (0.0032 * u_scale) * bw + (0.0005 * u_scale) * (1.0 - bw);
            let sulc_dy_u = uy * ry_base * r_sulc + sulc_y_tuck;
            let sulc_dz_u = uz * rz_base * r_sulc;
            q_sulc_unit[sem_k] = Vec3::new(
                sgn * sulc_x_u,
                ear_cy_base + sulc_dy_u,
                ear_cz_base + sulc_dz_u,
            );
            let sout_x_u = (x_sout_base
                + (0.0032 * u_scale) * bw
                + (0.0022 * u_scale) * (1.0 - bw))
                .max(sulc_x_u + 0.0030 * u_scale);
            q_sout_unit[sem_k] = Vec3::new(
                sgn * sout_x_u,
                ear_cy_base + sulc_dy_u * 0.79,
                ear_cz_base + sulc_dz_u * 0.79,
            );
        }
        // Approximate L1 Catmull-Clark limit of `sulcus[0]` (anterior root): 5/8 self + 3/32 * 4 neighbors.
        let p_root = q_sulc_unit[0]
            .scale(0.625)
            .add(
                loop_q[0]
                    .add(q_sout_unit[0])
                    .add(q_sulc_unit[13])
                    .add(q_sulc_unit[1])
                    .scale(0.09375),
            );
        let scale_yz = |y_u: f64, z_u: f64, my: f64, mz: f64| -> (f64, f64) {
            (
                p_root.y + (y_u - p_root.y) * sy_ear + my,
                p_root.z + (z_u - p_root.z) * sz_ear + mz,
            )
        };
        let stand_off_m = stand_off_unit * sx_ear;
        let back_sweep_m = back_sweep_unit * sz_ear;

        let mut wall_pos = [Vec3::ZERO; 14];
        let mut x_base_arr = [0.0_f64; 14];
        let mut stand_arr = [0.0_f64; 14];
        let mut max_stand_mm = 0.0_f64;
        let mut max_groove_mm = 0.0_f64;
        let mut lobe_free_mm = 0.0_f64;

        for sem_k in 0..14 {
            let idx = if is_right { (14 - sem_k) % 14 } else { sem_k };
            let (uz, uy) = EAR_OUTLINE[sem_k];
            let bw = BEHIND_W[sem_k];
            let sw = STAND_W[sem_k];
            let hw = HELIX_W[sem_k];
            let aw = ANTI_W[sem_k];
            let lw = LOBE_W[sem_k];

            let x_sout_base = 0.30 * x_wall[sem_k] + 0.70 * x_root_avg + 0.45 * x_move_eff.max(0.0);
            let x_base = 0.30 * x_wall[sem_k] + 0.70 * x_root_avg + x_move_eff;
            let stand_k = stand_off_m * sw;
            x_base_arr[sem_k] = x_base;
            stand_arr[sem_k] = stand_k;

            let unit_dz = uz * rz_base;
            let unit_dy = uy * ry_base;

            // Ring 1 (`sulcus`): pure concentric ear oval strictly inside `EAR_LOOP`.
            // Scales uniformly toward `p_root` when shrinking (`<= 1.0`) so `sulcus -> sulcus_out ->
            // back` stays strictly nested and fold-free across `0.5×..3×` while keeping `sulcus[0]`
            // (`ear_root`) anchored near `p_root`!
            let q_sulc_u = q_sulc_unit[sem_k];
            let sulc_sy = sy_ear.min(1.0);
            let sulc_sz = sz_ear.min(1.0);
            let q_sulc = Vec3::new(
                q_sulc_u.x + sgn * 0.15 * x_move_eff.max(0.0),
                p_root.y + (q_sulc_u.y - p_root.y) * sulc_sy + 0.25 * mv_y,
                p_root.z + (q_sulc_u.z - p_root.z) * sulc_sz + 0.20 * mv_z,
            );
            let sulc_x = sgn * q_sulc.x;
            body_verts[ear_ids.sulcus[idx]] = to_world(q_sulc);

            // Ring 2 (`sulcus_out`): steps gently radially inward (`0.79 * sulc`) and laterally outward.
            let q_sout_u = q_sout_unit[sem_k];
            let sout_x = (x_sout_base
                + (0.0032 * u_scale * sx_ear.min(1.5)) * bw
                + (0.0022 * u_scale * sx_ear.min(1.5)) * (1.0 - bw))
                .max(sulc_x + 0.0030 * u_scale * sx_ear.min(1.0));
            let q_sout = Vec3::new(
                sgn * sout_x,
                p_root.y + (q_sout_u.y - p_root.y) * sulc_sy + 0.50 * mv_y,
                p_root.z + (q_sout_u.z - p_root.z) * sulc_sz + 0.45 * mv_z,
            );
            body_verts[ear_ids.sulcus_out[idx]] = to_world(q_sout);

            // Ring 3 (`back`): visible posterior back surface sweeping outward & backward over the sulcus,
            // and sweeping DOWN beneath the sulcus at `sem_k = 3, 4, 5` to form the hanging earlobe underside!
            let back_rad = 0.90;
            let back_x = x_base + (0.55 + 0.08 * hw - 0.04 * lw) * stand_k;
            let (back_y, back_z) = scale_yz(
                ear_cy_base + unit_dy * back_rad,
                ear_cz_base + unit_dz * back_rad,
                0.94 * mv_y,
                0.80 * mv_z,
            );
            let q_back = Vec3::new(sgn * back_x, back_y, back_z - 0.48 * back_sweep_m * bw);
            body_verts[ear_ids.back[idx]] = to_world(q_back);

            // Ring 4 (`rim_outer`) & Ring 5 (`rim_crest`): plump rolled cartilage helix rim (3.5–4.5 mm
            // thick on adult, scaled by head size) and rounded fleshy cushion edge on the earlobe pad!
            // `rim_outer` forms the outermost rear shoulder (`rad = 1.03`), while `rim_crest` rolls
            // laterally forward (+X by ~3.8 mm) and slightly inward (`rad = 0.96` on helix) so the
            // cross-section turns smoothly (<= 65° per ring, 0 folds) and reads as a plush rolled rim.
            let ant_w = (1.0 - hw - lw).max(0.0);
            let rc_x = x_base + (1.03 * hw + 0.94 * lw + 0.98 * ant_w) * stand_k;
            let rim_thick_k = (0.0038 * u_scale * sx_ear) * (0.98 * hw + 0.85 * lw + 0.42 * ant_w);
            let ro_x = (rc_x - rim_thick_k).max(back_x + 0.0012 * u_scale * sx_ear);
            let ro_rad = 1.03 - 0.02 * lw - 0.04 * ant_w;
            let (ro_y, ro_z) = scale_yz(
                ear_cy_base + unit_dy * ro_rad,
                ear_cz_base + unit_dz * ro_rad,
                mv_y,
                mv_z,
            );
            let q_ro = Vec3::new(sgn * ro_x, ro_y, ro_z - 0.88 * back_sweep_m * bw);
            body_verts[ear_ids.rim_outer[idx]] = to_world(q_ro);

            let rc_rad = 1.02 - 0.06 * hw - 0.01 * lw;
            let (rc_y, rc_z) = scale_yz(
                ear_cy_base + unit_dy * rc_rad,
                ear_cz_base + unit_dz * rc_rad,
                mv_y,
                mv_z,
            );
            let q_rc = Vec3::new(sgn * rc_x, rc_y, rc_z - 0.94 * back_sweep_m * bw);
            body_verts[ear_ids.rim_crest[idx]] = to_world(q_rc);

            // Ring 6 (`rim_inner`): inner lip of the rolled helix dipping into the scaphoid fossa
            // groove (`-2.4 mm` below `rim_crest` on helix `7..11`), while staying plump and convex
            // on the soft hanging earlobe pad (`2..5`)!
            let ri_rad = 0.80 - 0.04 * lw;
            let ri_x = if lw > 0.4 {
                // Soft distinct lobe pad: gently fuller/convex front cushion
                rc_x + (0.0008 * u_scale * sx_ear) * lw
            } else {
                x_base + (0.88 - 0.14 * hw) * stand_k
            };
            let (ri_y, ri_z) = scale_yz(
                ear_cy_base + unit_dy * ri_rad,
                ear_cz_base + unit_dz * ri_rad,
                mv_y,
                mv_z,
            );
            let q_ri = Vec3::new(sgn * ri_x, ri_y, ri_z - 0.56 * back_sweep_m * bw);
            body_verts[ear_ids.rim_inner[idx]] = to_world(q_ri);

            // Ring 7 (`antihelix`): clear anatomical inner relief:
            // - Main stem (`6..8`) + superior crus (`9..10`) of the Y-shaped antihelix fold;
            // - Small distinct projecting tragus flap (`slot 0`) overhanging the ear canal (`-Z`, `+X`);
            // - Recessed supra-tragic (`13`) & intertragic (`1`) notches;
            // - Rounded antitragus bump (`5..6`) facing the tragus above the soft lobe pad (`2..4`).
            let (ah_rad, ah_x, ah_z_extra) = match sem_k {
                0 => (
                    0.50,
                    x_base + 0.92 * stand_k + 0.0036 * u_scale * sx_ear,
                    -0.0024 * u_scale_z * sz_ear,
                ),
                1 => (0.58, x_base + 0.36 * stand_k, 0.0),
                13 => (0.58, x_base + 0.44 * stand_k, 0.0),
                11 => (0.60, x_base + 0.62 * stand_k, 0.0),
                12 => (0.58, x_base + 0.86 * stand_k + 0.0022 * u_scale * sx_ear, 0.0),
                2 | 3 | 4 => (0.56, x_base + (0.62 + 0.24 * lw) * stand_k, 0.0),
                _ => (
                    0.62,
                    x_base + 0.78 * stand_k + (0.0036 * u_scale * sx_ear) * aw,
                    0.0,
                ),
            };
            let (ah_y, ah_z) = scale_yz(
                ear_cy_base + unit_dy * ah_rad,
                ear_cz_base + unit_dz * ah_rad,
                mv_y,
                mv_z,
            );
            let q_ah = Vec3::new(sgn * ah_x, ah_y, ah_z - 0.25 * back_sweep_m * bw + ah_z_extra);
            body_verts[ear_ids.antihelix[idx]] = to_world(q_ah);

            // Ring 8 (`concha_wall`): carves the Y-shaped antihelix inferior crus (`8`, `12`),
            // recessed triangular fossa (`9, 10, 11`), deep concha bowl & ear canal behind tragus
            // (`0, 13, 6, 7`), intertragic floor (`1`), and soft lower lobe transition (`2, 3, 4`).
            let cw_rad = match sem_k {
                0 => 0.32,
                8 | 12 => 0.38,
                _ => 0.34,
            };
            let cw_x = match sem_k {
                8 => x_base + 0.68 * stand_k + 0.0018 * u_scale * sx_ear,
                12 => x_base + 0.66 * stand_k + 0.0010 * u_scale * sx_ear,
                9 | 10 | 11 => x_base + 0.34 * stand_k, // recessed triangular fossa between Y arms!
                0 => x_base + 0.14 * stand_k,           // sharp drop behind tragus into ear canal!
                13 | 6 | 7 => x_base + 0.20 * stand_k,  // deep shadowed concha wall
                1 => x_base + 0.22 * stand_k,           // intertragic notch floor
                5 => x_base + 0.30 * stand_k,           // below antitragus
                _ => x_base + (0.36 + 0.16 * lw) * stand_k,
            };
            let (cw_y, cw_z) = scale_yz(
                ear_cy_base + unit_dy * cw_rad,
                ear_cz_base + unit_dz * cw_rad,
                mv_y,
                mv_z,
            );
            let q_cw = Vec3::new(sgn * cw_x, cw_y, cw_z);
            wall_pos[sem_k] = q_cw;
            body_verts[ear_ids.concha_wall[idx]] = to_world(q_cw);

            // Track key adult/body ear metrics on posterior helix (`sem_k = 8, 9`) and earlobe (`sem_k = 4`).
            if matches!(sem_k, 8 | 9) {
                max_stand_mm = max_stand_mm.max((rc_x - x_wall[sem_k]) * 1000.0);
                max_groove_mm = max_groove_mm.max((back_x - sulc_x) * 1000.0);
            }
            if sem_k == 4 {
                lobe_free_mm = (q_sulc.y - q_ro.y) * 1000.0;
            }
        }

        // 4 interior vertices of the 5×2 pure-quad concha floor cap:
        // - `concha_mid[0]` (between `12` and `8`): RAISED inferior crus of the Y-shaped antihelix,
        //   separating the triangular fossa (`9..11`) above from the deep concha bowl (`mid[1..2]`) below!
        // - `concha_mid[1]` (between `13` and `7`): deep upper concha (cymba conchae).
        // - `concha_mid[2]` (between `0` and `6`): deepest ear canal opening directly behind the tragus flap!
        // - `concha_mid[3]` (between `1` and `5`): lower concha bowl above the intertragic notch.
        let floor_pairs: [(usize, usize, f64); 4] = [
            (12, 8, 0.0014),  // inferior crus ridge bridging `cw(8)` -> `cw(12)`!
            (13, 7, -0.0022), // upper concha recess
            (0, 6, -0.0032),  // deepest ear canal recess directly behind tragus (`slot 0`)
            (1, 5, -0.0014),  // lower concha bowl
        ];
        for (mi, &(a, b, dx_m)) in floor_pairs.iter().enumerate() {
            let mid = wall_pos[a].add(wall_pos[b]).scale(0.5);
            let min_floor_x = 0.5 * (x_base_arr[a] + x_base_arr[b]) + 0.0005 * u_scale * sx_ear;
            let raw_x = sgn * mid.x + dx_m * u_scale * sx_ear;
            let q_mid = Vec3::new(sgn * raw_x.max(min_floor_x), mid.y, mid.z);
            body_verts[ear_ids.concha_mid[mi]] = to_world(q_mid);
        }

        if !is_right {
            ear_standoff_mm = max_stand_mm;
            ear_groove_depth_mm = max_groove_mm;
            ear_lobe_free_mm = lobe_free_mm;
            ear_height_mm = ear_h * 1000.0;
        }
    }

    HeadGeometryMeta {
        eye_l_center: eye_centers_world[0],
        eye_r_center: eye_centers_world[1],
        eye_radius_m: eye_r,
        eye_radius_uw_m: eye_r_uw,
        head_scale: [
            head_sz_dial * head_w_dial.min(1.0),
            head_sz_dial * head_l_dial.min(1.0),
            head_sz_dial * head_d_dial.min(1.0),
        ],
        ipd_m: ipd,
        mouth_center: mouth_center_w,
        jaw_pivot: jaw_pivot_w,
        jaw_tip: jaw_tip_w,
        head_ex: ex,
        head_ey: ey,
        head_ez: ez,
        head_height_m: head_h,
        ear_standoff_mm,
        ear_groove_depth_mm,
        ear_lobe_free_mm,
        ear_height_mm,
    }
}

/// Enforce minimum spherical clearance (`>= 0.75 mm`, well above the 0.5 mm F1 bar) between
/// every subdivided eyelid/socket vertex and both eyeballs so Catmull-Clark chord contraction
/// never intersects or grazes the cornea on any body.
pub fn enforce_eyeball_clearance(sv: &mut [Vec3], meta: &HeadGeometryMeta) {
    let [hx, hy, hz] = meta.head_scale;
    let iso = (hx - hy).abs() < 1e-6 && (hy - hz).abs() < 1e-6;
    let min_r = meta.eye_radius_m + 0.00080;
    let min_r2 = min_r * min_r;
    let min_r_uw = meta.eye_radius_uw_m + 0.00080;
    let min_r_uw2 = min_r_uw * min_r_uw;
    let ex = meta.head_ex;
    let ey = meta.head_ey;
    let ez = meta.head_ez;
    for ec in [meta.eye_l_center, meta.eye_r_center] {
        for p in sv.iter_mut() {
            let d = p.sub(ec);
            if iso {
                let d2 = d.length_sq();
                if d2 < min_r2 && d2 > 1e-12 {
                    *p = ec.add(d.scale(min_r / d2.sqrt()));
                }
            } else {
                // Push radially in unwarped head-local coordinates so `head` dials
                // (`size`/`width`/`length`/`depth`) carry the socket by an exact affine map
                // (`0.0 mm` lid crosstalk) while maintaining >= 0.5 mm spherical clearance.
                let ux = d.dot(ex) / hx;
                let uy = d.dot(ey) / hy;
                let uz = d.dot(ez) / hz;
                let u2 = ux * ux + uy * uy + uz * uz;
                if u2 < min_r_uw2 && u2 > 1e-12 {
                    let s = min_r_uw / u2.sqrt();
                    *p = ec
                        .add(ex.scale(ux * s * hx))
                        .add(ey.scale(uy * s * hy))
                        .add(ez.scale(uz * s * hz));
                }
            }
        }
    }
}

/// Compute the exact pre-F1 -> F1 `_BODY_POINT` map for `points.json` (reference garment ties).
/// Every unchanged body vertex/edge/face (torso, arms, hands, legs, feet, and unchanged head)
/// maps to its exact new F1 `_BODY_POINT` ID; replaced eye/mouth/ear vertices map to their
/// nearest F1 body surface point on the neutral adult female reference.
pub fn old_to_new_body_point_map(levels: usize) -> &'static [u32] {
    static CACHE: [OnceLock<Vec<u32>>; 3] = [const { OnceLock::new() }; 3];
    let li = levels.min(2);
    CACHE[li].get_or_init(|| build_old_to_new_map(li)).as_slice()
}

fn build_old_to_new_map(levels: usize) -> Vec<u32> {
    let data = body_data();
    let topo = head_topo();

    // Helper: run `levels` Catmull-Clark topology steps on `(nv, faces)` and return:
    // - `verts_pos` (using neutral female positions)
    // - `dense_ids` (0..body_point_count, excluding unused 850)
    // - provenance keys for exact matching on unchanged cage verts/edges/faces.
    #[derive(Hash, PartialEq, Eq, Clone)]
    enum Prov {
        CageVert(usize),
        Edge(usize, usize),
        Face(usize),
        Other(usize),
    }

    fn subdiv_with_prov(
        nv0: usize,
        faces0: &[Vec<usize>],
        verts0: &[Vec3],
        prov0: Vec<Prov>,
        face_prov0: Vec<Option<usize>>,
        levels: usize,
    ) -> (Vec<Vec3>, Vec<Option<Prov>>) {
        let mut cur_v = verts0.to_vec();
        let mut cur_f = faces0.to_vec();
        let mut cur_p: Vec<Option<Prov>> = prov0.into_iter().map(Some).collect();
        let mut cur_fp = face_prov0;
        let _ = nv0;

        for lvl in 0..levels {
            let nv = cur_v.len();
            let nf = cur_f.len();
            let mut face_pts = Vec::with_capacity(nf);
            for f in &cur_f {
                let mut s = Vec3::ZERO;
                for &v in f {
                    s = s.add(cur_v[v]);
                }
                face_pts.push(s.scale(1.0 / (f.len() as f64)));
            }
            let mut e_map: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
            let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nf * 2);
            let mut e_faces: Vec<[usize; 2]> = Vec::with_capacity(nf * 2);
            let mut e_cnt: Vec<u8> = Vec::with_capacity(nf * 2);
            let mut v_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
            let mut v_edges: Vec<Vec<usize>> = vec![Vec::new(); nv];
            for (fi, f) in cur_f.iter().enumerate() {
                let m = f.len();
                for k in 0..m {
                    let u = f[k];
                    let v = f[(k + 1) % m];
                    v_faces[u].push(fi);
                    let ek = canon_edge(u, v);
                    let eid = *e_map.entry(ek).or_insert_with(|| {
                        let id = edges.len();
                        edges.push(ek);
                        e_faces.push([0, 0]);
                        e_cnt.push(0);
                        v_edges[ek.0].push(id);
                        v_edges[ek.1].push(id);
                        id
                    });
                    let c = e_cnt[eid] as usize;
                    if c < 2 {
                        e_faces[eid][c] = fi;
                    }
                    e_cnt[eid] = e_cnt[eid].saturating_add(1);
                }
            }
            let ne = edges.len();
            let mut next_v = Vec::with_capacity(nv + ne + nf);
            for vi in 0..nv {
                let inc_e = &v_edges[vi];
                let inc_f = &v_faces[vi];
                let n_val = inc_e.len();
                if n_val == 0 || inc_f.is_empty() {
                    next_v.push(cur_v[vi]);
                    continue;
                }
                let mut f_avg = Vec3::ZERO;
                for &fi in inc_f {
                    f_avg = f_avg.add(face_pts[fi]);
                }
                f_avg = f_avg.scale(1.0 / (inc_f.len() as f64));
                let mut r_avg = Vec3::ZERO;
                for &eid in inc_e {
                    let (u, v) = edges[eid];
                    r_avg = r_avg.add(cur_v[u].add(cur_v[v]).scale(0.5));
                }
                r_avg = r_avg.scale(1.0 / (n_val as f64));
                let nf_val = n_val as f64;
                next_v.push(
                    f_avg
                        .add(r_avg.scale(2.0))
                        .add(cur_v[vi].scale(nf_val - 3.0))
                        .scale(1.0 / nf_val),
                );
            }
            for eid in 0..ne {
                let (u, v) = edges[eid];
                if e_cnt[eid] >= 2 {
                    next_v.push(
                        cur_v[u]
                            .add(cur_v[v])
                            .add(face_pts[e_faces[eid][0]])
                            .add(face_pts[e_faces[eid][1]])
                            .scale(0.25),
                    );
                } else {
                    next_v.push(cur_v[u].add(cur_v[v]).scale(0.5));
                }
            }
            next_v.extend_from_slice(&face_pts);

            // Track provenance only at level 0 -> 1 for exact edge/face IDs; at level 2 use
            // position/provenance matching (exact for all unchanged quads via `(parent_fp, corner)`).
            let mut next_p: Vec<Option<Prov>> = Vec::with_capacity(nv + ne + nf);
            next_p.extend(cur_p.iter().cloned());
            for &(u, v) in &edges {
                let ep = if lvl == 0 {
                    match (&cur_p[u], &cur_p[v]) {
                        (Some(Prov::CageVert(a)), Some(Prov::CageVert(b))) => {
                            let (ca, cb) = canon_edge(*a, *b);
                            Some(Prov::Edge(ca, cb))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                next_p.push(ep);
            }
            for fi in 0..nf {
                let fp = if lvl == 0 {
                    cur_fp[fi].map(Prov::Face)
                } else {
                    None
                };
                next_p.push(fp);
            }

            let edge_base = nv;
            let face_base = nv + ne;
            let mut next_f = Vec::with_capacity(nf * 4);
            let mut next_fp = Vec::with_capacity(nf * 4);
            for (fi, f) in cur_f.iter().enumerate() {
                let m = f.len();
                let fp = face_base + fi;
                for k in 0..m {
                    let vc = f[k];
                    let vn = f[(k + 1) % m];
                    let vp = f[(k + m - 1) % m];
                    let en = edge_base + e_map[&canon_edge(vc, vn)];
                    let ep = edge_base + e_map[&canon_edge(vp, vc)];
                    next_f.push(vec![vc, en, fp, ep]);
                    next_fp.push(cur_fp[fi].map(|of| of * 16 + k));
                }
            }
            cur_v = next_v;
            cur_f = next_f;
            cur_p = next_p;
            cur_fp = next_fp;
        }
        (cur_v, cur_p)
    }

    let old_faces = &data.faces[..data.n_body_faces];
    let old_verts = &data.female.base_verts;
    let old_prov0: Vec<Prov> = (0..data.n_verts)
        .map(|v| {
            if v != 850 && !topo.replaced_orig_verts.contains(&v) {
                Prov::CageVert(v)
            } else {
                Prov::Other(v)
            }
        })
        .collect();
    let old_fp0: Vec<Option<usize>> = (0..old_faces.len()).map(Some).collect();
    let (old_sv, old_p) = subdiv_with_prov(data.n_verts, old_faces, old_verts, old_prov0, old_fp0, levels);

    let mut new_verts0 = data.female.base_verts.clone();
    let mut new_joints0 = data.female.base_joints.clone();
    let _ = apply_head_cage_surgery(
        &mut new_verts0,
        &mut new_joints0,
        data,
        PersonSex::Female,
        &LeverValues::default(),
        false,
        &BTreeMap::new(),
    );
    let mut new_fp0: Vec<Option<usize>> = vec![None; topo.body_faces.len()];
    for &(old_fi, new_fi) in &topo.kept_face_map {
        new_fp0[new_fi] = Some(old_fi);
    }
    let new_prov0: Vec<Prov> = (0..topo.n_body_verts)
        .map(|v| {
            if v < data.n_verts && v != 850 && !topo.replaced_orig_verts.contains(&v) {
                Prov::CageVert(v)
            } else {
                Prov::Other(v + 100_000)
            }
        })
        .collect();
    let (new_sv, new_p) = subdiv_with_prov(
        topo.n_body_verts,
        &topo.body_faces,
        &new_verts0,
        new_prov0,
        new_fp0,
        levels,
    );

    // Dense body point id helper (skip unused 850)
    let to_dense = |idx: usize| -> u32 {
        (if idx < 850 { idx } else { idx - 1 }) as u32
    };

    // Index new vertices by exact provenance AND by quantized 3D position for L2 matching.
    let mut prov_to_new: HashMap<Prov, u32> = HashMap::with_capacity(new_sv.len());
    let mut grid: HashMap<(i32, i32, i32), Vec<(usize, u32)>> = HashMap::with_capacity(new_sv.len());
    let inv_cell = 1.0 / 0.010; // 10 mm cells
    for (ni, p) in new_sv.iter().enumerate() {
        if ni == 850 {
            continue;
        }
        let d_id = to_dense(ni);
        if let Some(ref pr) = new_p[ni] {
            if !matches!(pr, Prov::Other(_)) {
                prov_to_new.insert(pr.clone(), d_id);
            }
        }
        let cell = (
            (p.x * inv_cell).floor() as i32,
            (p.y * inv_cell).floor() as i32,
            (p.z * inv_cell).floor() as i32,
        );
        grid.entry(cell).or_default().push((ni, d_id));
    }

    let mut out = Vec::with_capacity(old_sv.len() - 1);
    for (oi, op) in old_sv.iter().enumerate() {
        if oi == 850 {
            continue;
        }
        if let Some(ref pr) = old_p[oi] {
            if let Some(&nid) = prov_to_new.get(pr) {
                out.push(nid);
                continue;
            }
        }
        // Fallback: nearest new body surface vertex (exact < 0.01 mm for L2 unchanged torso/limbs,
        // and clean nearest-surface match for replaced eye/mouth/ear points).
        let cx = (op.x * inv_cell).floor() as i32;
        let cy = (op.y * inv_cell).floor() as i32;
        let cz = (op.z * inv_cell).floor() as i32;
        let mut best_d2 = f64::INFINITY;
        let mut best_id = 0u32;
        for rad in [1i32, 3i32] {
            for dx in -rad..=rad {
                for dy in -rad..=rad {
                    for dz in -rad..=rad {
                        if let Some(bkt) = grid.get(&(cx + dx, cy + dy, cz + dz)) {
                            for &(ni, nid) in bkt {
                                let d2 = new_sv[ni].sub(*op).length_sq();
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best_id = nid;
                                }
                            }
                        }
                    }
                }
            }
            if best_d2.is_finite() {
                break;
            }
        }
        if !best_d2.is_finite() {
            for (ni, np) in new_sv.iter().enumerate() {
                if ni == 850 {
                    continue;
                }
                let d2 = np.sub(*op).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_id = to_dense(ni);
                }
            }
        }
        out.push(best_id);
    }
    out
}

// =========================================================================
// Canonical Face Map (Slice 71 F1 step 3)
// =========================================================================

/// Canonical head UV map computed once on the neutral L/R-symmetrized F1 head cage and
/// subdivided linearly through Catmull-Clark for levels `0, 1, 2`.
///
/// Every head triangle across all body shapes and region pulls
/// receives identical canonical `(u, v) ∈ [0, 1]²` coordinates forming ONE seamless UV island
/// (~25% of the packed atlas) with a single rear-occipital seam along the back midline (`x=0, z<0`).
pub struct CanonicalFaceMap {
    /// Exact per-subdivided-head-face corner UVs keyed by `(bp0, bp1, bp2)` (first 3 dense
    /// `_BODY_POINT` IDs of the face). Works identically across `anatomy=true/false`,
    /// `raw_feet=true/false`, and all body morphs/dials!
    pub face_corner_uvs: HashMap<(u32, u32, u32), Vec<[f64; 2]>>,
    /// Per cage face in `head_topo().body_faces`: true iff the face belongs to the head island.
    pub head_cage_face_mask: Vec<bool>,
    /// Per cage vertex in `0..head_topo().n_body_verts`: canonical neutral-head `(u, v)` UV
    /// (`u = 0.5` along the exact facial midline, `v` increasing from neck/chin to crown).
    pub cage_uv: Vec<Option<[f64; 2]>>,
    /// Total number of head faces at this subdivision level.
    pub head_face_count: usize,
}

impl CanonicalFaceMap {
    /// Return canonical face-map corner UVs for subdivided polygon `face` if it belongs to the
    /// single canonical head UV island.
    pub fn face_uvs(&self, face: &[usize], body_point_ids: &[u32]) -> Option<&[[f64; 2]]> {
        if face.len() < 3 {
            return None;
        }
        let b0 = *body_point_ids.get(face[0])?;
        let b1 = *body_point_ids.get(face[1])?;
        let b2 = *body_point_ids.get(face[2])?;
        self.face_corner_uvs
            .get(&(b0, b1, b2))
            .filter(|uvs| uvs.len() == face.len())
            .map(|v| v.as_slice())
    }

    /// Sample canonical face-map `(u, v) ∈ [0, 1]²` at the closest point on the head surface
    /// to `world_pos` using exact triangle barycentric interpolation.
    pub fn sample_world_pos(
        &self,
        subdiv_verts: &[Vec3],
        subdiv_faces: &[Vec<usize>],
        body_point_ids: &[u32],
        world_pos: Vec3,
    ) -> Option<[f64; 2]> {
        let mut best_d2 = f64::INFINITY;
        let mut best_uv = [0.5_f64, 0.5_f64];
        for f in subdiv_faces {
            let Some(fuv) = self.face_uvs(f, body_point_ids) else {
                continue;
            };
            let m = f.len();
            let p0 = subdiv_verts[f[0]];
            let uv0 = fuv[0];
            for k in 1..(m - 1) {
                let p1 = subdiv_verts[f[k]];
                let p2 = subdiv_verts[f[k + 1]];
                let (d2, b0, b1, b2) = closest_point_on_tri_bary(world_pos, p0, p1, p2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    let uv1 = fuv[k];
                    let uv2 = fuv[k + 1];
                    best_uv = [
                        (b0 * uv0[0] + b1 * uv1[0] + b2 * uv2[0]).clamp(0.0, 1.0),
                        (b0 * uv0[1] + b1 * uv1[1] + b2 * uv2[1]).clamp(0.0, 1.0),
                    ];
                }
            }
        }
        if best_d2.is_finite() {
            Some(best_uv)
        } else {
            None
        }
    }
}

/// Closest point on triangle `(a, b, c)` to `p`, returning `(dist_sq, w_a, w_b, w_c)`.
fn closest_point_on_tri_bary(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f64, f64, f64, f64) {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (ap.length_sq(), 1.0, 0.0, 0.0);
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (bp.length_sq(), 0.0, 1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-18);
        let q = a.add(ab.scale(v));
        return (p.sub(q).length_sq(), 1.0 - v, v, 0.0);
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (cp.length_sq(), 0.0, 0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-18);
        let q = a.add(ac.scale(w));
        return (p.sub(q).length_sq(), 1.0 - w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        let q = b.add(c.sub(b).scale(w));
        return (p.sub(q).length_sq(), 0.0, 1.0 - w, w);
    }
    let denom = (va + vb + vc).max(1e-18);
    let v = vb / denom;
    let w = vc / denom;
    let u = 1.0 - v - w;
    let q = a.scale(u).add(b.scale(v)).add(c.scale(w));
    (p.sub(q).length_sq(), u, v, w)
}

/// Return the cached canonical face UV map for Catmull-Clark level `levels` (`0`, `1`, or `2`).
pub fn canonical_face_map(levels: usize) -> &'static CanonicalFaceMap {
    static CACHE: [OnceLock<CanonicalFaceMap>; 3] = [const { OnceLock::new() }; 3];
    let li = levels.min(2);
    CACHE[li].get_or_init(|| build_canonical_face_map(li))
}

fn build_canonical_face_map(levels: usize) -> CanonicalFaceMap {
    let data = body_data();
    let topo = head_topo();
    let empty_regions = BTreeMap::new();
    let def_lv = LeverValues::default();

    // 1. Build neutral L/R-symmetrized adult head cage positions (average of neutral Male & Female)
    //    so the canonical face map has zero sex bias and exact X-mirror symmetry (`u = 0.5` midline).
    let (mut vf, mut jf) = (
        data.female.base_verts.clone(),
        data.female.base_joints.clone(),
    );
    let _mf = apply_head_cage_surgery(
        &mut vf,
        &mut jf,
        data,
        PersonSex::Female,
        &def_lv,
        false,
        &empty_regions,
    );
    let (mut vm, mut jm) = (data.male.base_verts.clone(), data.male.base_joints.clone());
    let _mm = apply_head_cage_surgery(
        &mut vm,
        &mut jm,
        data,
        PersonSex::Male,
        &def_lv,
        false,
        &empty_regions,
    );
    let mut neutral_v: Vec<Vec3> = vf
        .iter()
        .zip(vm.iter())
        .map(|(a, b)| a.add(*b).scale(0.5))
        .collect();
    let neutral_j: Vec<Vec3> = jf
        .iter()
        .zip(jm.iter())
        .map(|(a, b)| a.add(*b).scale(0.5))
        .collect();

    // 2. Identify head cage faces: all faces in `topo.body_faces` whose vertices belong to
    //    head/face/ear regions (`head | mouth | nose | ear_l | ear_r`).
    let is_head_reg = |v: usize| -> bool {
        let reg = data.region_names[topo.point_region[v] as usize].as_str();
        matches!(reg, "head" | "mouth" | "nose" | "ear_l" | "ear_r")
    };
    let head_cage_face_mask: Vec<bool> = topo
        .body_faces
        .iter()
        .map(|f| f.iter().all(|&v| is_head_reg(v)))
        .collect();

    // Mark which cage vertices belong to head faces.
    let mut in_head_face = vec![false; topo.n_body_verts];
    for (fi, f) in topo.body_faces.iter().enumerate() {
        if head_cage_face_mask[fi] {
            for &v in f {
                in_head_face[v] = true;
            }
        }
    }

    // 3. Establish neutral head-local frame centered inside the cranium:
    //    `cx = 0` (exact symmetry plane), `cy` at eye-to-mouth midpoint, `cz` at ear center so
    //    azimuth `theta = atan2(lx, lz)` puts the nose at `0`, ears at `±90°`, and rear midline at `±180°`.
    let head_j = neutral_j[data.joint_index["head"]];
    let neck_j = neutral_j[data.joint_index["neck"]];
    let eye_l = neutral_j[data.joint_index["l-eye"]];
    let eye_r = neutral_j[data.joint_index["r-eye"]];
    let eye_mid = eye_l.add(eye_r).scale(0.5);
    let mut ear_z_sum = 0.0_f64;
    for &v in &LEFT_EAR_LOOP {
        ear_z_sum += neutral_v[v].z;
    }
    for &v in &RIGHT_EAR_LOOP {
        ear_z_sum += neutral_v[v].z;
    }
    let cz = ear_z_sum / 28.0;
    let cy = 0.55 * eye_mid.y + 0.45 * head_j.y.min(eye_mid.y - 0.012).max(neck_j.y + 0.035);
    let cx = 0.5 * (eye_l.x + eye_r.x);

    // Snap near-midline head cage vertices to exact `x = cx` on the neutral reference for exact seam symmetry.
    for vi in 0..topo.n_body_verts {
        if in_head_face[vi] && (neutral_v[vi].x - cx).abs() < 0.0025 {
            neutral_v[vi].x = cx;
        }
    }

    // Collect interior pocket/ear vertex sets that get nested concentrically inside their outer loop UV
    // so there is ZERO UV overlap in eye sockets, mouth cavity, or behind/inside the ears.
    let mut pocket_v = vec![false; topo.n_body_verts];
    for &v in topo
        .lid_l
        .iter()
        .chain(topo.mid_l.iter())
        .chain(topo.back_l.iter())
        .chain(topo.lid_r.iter())
        .chain(topo.mid_r.iter())
        .chain(topo.back_r.iter())
        .chain(MOUTH_LOOP.iter())
        .chain(topo.mouth_r1.iter())
        .chain(topo.mouth_r2.iter())
        .chain(topo.mouth_r3.iter())
    {
        pocket_v[v] = true;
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
            pocket_v[v] = true;
        }
    }

    // First pass: measure elevation `phi` range across all outer-skin head cage vertices.
    let mut phi_min = f64::INFINITY;
    let mut phi_max = f64::NEG_INFINITY;
    for vi in 0..topo.n_body_verts {
        if !in_head_face[vi] || pocket_v[vi] {
            continue;
        }
        let lx = neutral_v[vi].x - cx;
        let ly = neutral_v[vi].y - cy;
        let lz = neutral_v[vi].z - cz;
        let rho = (lx * lx + lz * lz).sqrt().max(1e-6);
        let phi = ly.atan2(rho);
        phi_min = phi_min.min(phi);
        phi_max = phi_max.max(phi);
    }
    let phi_span = (phi_max - phi_min).max(1e-4);

    // Project outer-skin head cage vertices onto canonical `[0, 1]²` with front-weighted azimuth
    // (generous uniform density on eyes, brows, nose, lips, cheeks; seamless rear seam at `x=0, z<0`).
    let mut cage_uv: Vec<Option<[f64; 2]>> = vec![None; topo.n_body_verts];
    let mut cage_rear_seam = vec![false; topo.n_body_verts];
    for vi in 0..topo.n_body_verts {
        if !in_head_face[vi] || pocket_v[vi] {
            continue;
        }
        let lx = neutral_v[vi].x - cx;
        let ly = neutral_v[vi].y - cy;
        let lz = neutral_v[vi].z - cz;
        let rho = (lx * lx + lz * lz).sqrt().max(1e-6);
        let phi = ly.atan2(rho);
        let v_coord = (0.04 + 0.92 * ((phi - phi_min) / phi_span)).clamp(0.02, 0.98);
        if lx.abs() < 1e-6 && lz < 0.0 {
            // Exact rear-occipital seam vertex (`u = 0.0` on right-side faces, `u = 1.0` on left-side faces).
            cage_rear_seam[vi] = true;
            cage_uv[vi] = Some([0.0, v_coord]);
        } else {
            let theta = lx.atan2(lz); // 0 at nose, +pi/2 left ear, -pi/2 right ear, ±pi back
            let s = (theta / std::f64::consts::PI).clamp(-1.0, 1.0);
            let u_coord = (0.5 + 0.5 * s.signum() * s.abs().powf(0.78)).clamp(0.005, 0.995);
            cage_uv[vi] = Some([u_coord, v_coord]);
        }
    }

    // Concentric UV helper: nest inner ring vertex `ring[k]` at radial fraction `frac` toward
    // the UV centroid of `outer_loop`. Preserves positive UV area with zero self-overlap!
    fn nest_ring(cage_uv: &mut [Option<[f64; 2]>], outer_loop: &[usize], ring: &[usize], frac: f64) {
        let m = outer_loop.len();
        let mut cu = 0.0_f64;
        let mut cv = 0.0_f64;
        for &ov in outer_loop {
            let uv = cage_uv[ov].expect("outer loop must have UV");
            cu += uv[0];
            cv += uv[1];
        }
        cu /= m as f64;
        cv /= m as f64;
        for k in 0..m {
            let ouv = cage_uv[outer_loop[k]].unwrap();
            cage_uv[ring[k]] = Some([
                cu + (ouv[0] - cu) * frac,
                cv + (ouv[1] - cv) * frac,
            ]);
        }
    }

    // Eye sockets (left & right): 3 nested rings inside outer eye loop
    nest_ring(&mut cage_uv, &LEFT_EYE_LOOP, &topo.lid_l, 0.72);
    nest_ring(&mut cage_uv, &LEFT_EYE_LOOP, &topo.mid_l, 0.42);
    nest_ring(&mut cage_uv, &LEFT_EYE_LOOP, &topo.back_l, 0.16);
    nest_ring(&mut cage_uv, &RIGHT_EYE_LOOP, &topo.lid_r, 0.72);
    nest_ring(&mut cage_uv, &RIGHT_EYE_LOOP, &topo.mid_r, 0.42);
    nest_ring(&mut cage_uv, &RIGHT_EYE_LOOP, &topo.back_r, 0.16);

    // Mouth cavity: 4 nested rings inside outer vermilion lip loop
    nest_ring(&mut cage_uv, &OUTER_MOUTH_LOOP, &MOUTH_LOOP, 0.84);
    nest_ring(&mut cage_uv, &OUTER_MOUTH_LOOP, &topo.mouth_r1, 0.60);
    nest_ring(&mut cage_uv, &OUTER_MOUTH_LOOP, &topo.mouth_r2, 0.36);
    nest_ring(&mut cage_uv, &OUTER_MOUTH_LOOP, &topo.mouth_r3, 0.14);

    // Free-standing ears (left & right): 8 concentric rings + 4 interior concha floor verts
    for (outer_lp, ear, is_right) in [
        (&LEFT_EAR_LOOP, &topo.ear_l, false),
        (&RIGHT_EAR_LOOP, &topo.ear_r, true),
    ] {
        nest_ring(&mut cage_uv, outer_lp, &ear.sulcus, 0.88);
        nest_ring(&mut cage_uv, outer_lp, &ear.sulcus_out, 0.78);
        nest_ring(&mut cage_uv, outer_lp, &ear.back, 0.68);
        nest_ring(&mut cage_uv, outer_lp, &ear.rim_outer, 0.58);
        nest_ring(&mut cage_uv, outer_lp, &ear.rim_crest, 0.48);
        nest_ring(&mut cage_uv, outer_lp, &ear.rim_inner, 0.38);
        nest_ring(&mut cage_uv, outer_lp, &ear.antihelix, 0.28);
        nest_ring(&mut cage_uv, outer_lp, &ear.concha_wall, 0.18);
        let floor_pairs: [(usize, usize); 4] = [(12, 8), (13, 7), (0, 6), (1, 5)];
        for (mi, &(a, b)) in floor_pairs.iter().enumerate() {
            let ia = if is_right { (14 - a) % 14 } else { a };
            let ib = if is_right { (14 - b) % 14 } else { b };
            let ua = cage_uv[ear.concha_wall[ia]].unwrap();
            let ub = cage_uv[ear.concha_wall[ib]].unwrap();
            cage_uv[ear.concha_mid[mi]] = Some([0.5 * (ua[0] + ub[0]), 0.5 * (ua[1] + ub[1])]);
        }
    }

    // 4. Resolve per-face corner UVs on the head cage (splitting ONLY along the rear occipital
    //    seam `u = 0.0` right / `u = 1.0` left, including cleanly at the crown pole!) and linearly
    //    subdivide per-face corner UVs through `levels` Catmull-Clark steps matching
    //    `compute_shared_body_point_ids` exact `old -> edge -> face` ordering on `topo.body_faces`!
    let mut cur_nv = topo.n_body_verts;
    let mut cur_faces: Vec<Vec<usize>> = topo.body_faces.clone();
    let mut cur_face_uvs: Vec<Option<Vec<[f64; 2]>>> = topo
        .body_faces
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            if !head_cage_face_mask[fi] {
                return None;
            }
            let mut ns_sum = 0.0_f64;
            let mut ns_cnt = 0usize;
            for &v in f {
                if !cage_rear_seam[v] {
                    if let Some(u) = cage_uv[v] {
                        ns_sum += u[0];
                        ns_cnt += 1;
                    }
                }
            }
            let is_left = if ns_cnt > 0 {
                (ns_sum / (ns_cnt as f64)) >= 0.5
            } else {
                true
            };
            let cuvs: Vec<[f64; 2]> = f
                .iter()
                .map(|&v| {
                    let mut u = cage_uv[v].expect("head face corner must have UV");
                    if cage_rear_seam[v] {
                        u[0] = if is_left { 1.0 } else { 0.0 };
                    }
                    u
                })
                .collect();
            Some(cuvs)
        })
        .collect();

    for _ in 0..levels {
        let nf = cur_faces.len();
        let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
        let mut ne = 0usize;
        for f in &cur_faces {
            let m = f.len();
            for k in 0..m {
                let ek = canon_edge(f[k], f[(k + 1) % m]);
                edge_to_id.entry(ek).or_insert_with(|| {
                    let id = ne;
                    ne += 1;
                    id
                });
            }
        }
        let edge_base = cur_nv;
        let face_base = cur_nv + ne;
        let next_nv = cur_nv + ne + nf;

        let mut next_faces = Vec::with_capacity(nf * 4);
        let mut next_face_uvs: Vec<Option<Vec<[f64; 2]>>> = Vec::with_capacity(nf * 4);
        for (fi, f) in cur_faces.iter().enumerate() {
            let m = f.len();
            let fp = face_base + fi;
            let f_uv_opt = cur_face_uvs[fi].as_ref();
            let center_uv = f_uv_opt.map(|cuvs| {
                let mut su = 0.0_f64;
                let mut sv = 0.0_f64;
                for c in cuvs {
                    su += c[0];
                    sv += c[1];
                }
                [su / (m as f64), sv / (m as f64)]
            });
            for k in 0..m {
                let kn = (k + 1) % m;
                let kp = (k + m - 1) % m;
                let vc = f[k];
                let vn = f[kn];
                let vp = f[kp];
                let en = edge_base + edge_to_id[&canon_edge(vc, vn)];
                let ep = edge_base + edge_to_id[&canon_edge(vp, vc)];
                next_faces.push(vec![vc, en, fp, ep]);
                if let (Some(cuvs), Some(cuv)) = (f_uv_opt, center_uv) {
                    let uk = cuvs[k];
                    let un = cuvs[kn];
                    let up = cuvs[kp];
                    let e_next = [0.5 * (uk[0] + un[0]), 0.5 * (uk[1] + un[1])];
                    let e_prev = [0.5 * (up[0] + uk[0]), 0.5 * (up[1] + uk[1])];
                    next_face_uvs.push(Some(vec![uk, e_next, cuv, e_prev]));
                } else {
                    next_face_uvs.push(None);
                }
            }
        }

        cur_nv = next_nv;
        cur_faces = next_faces;
        cur_face_uvs = next_face_uvs;
    }

    // 5. Index every head face by its first 3 dense `_BODY_POINT` IDs (skipping unused vertex 850).
    let to_dense = |idx: usize| -> u32 { (if idx < 850 { idx } else { idx - 1 }) as u32 };
    let mut face_corner_uvs: HashMap<(u32, u32, u32), Vec<[f64; 2]>> = HashMap::new();
    for (f, uv_opt) in cur_faces.into_iter().zip(cur_face_uvs.into_iter()) {
        if let Some(cuvs) = uv_opt {
            if f.len() >= 3 {
                let key = (to_dense(f[0]), to_dense(f[1]), to_dense(f[2]));
                face_corner_uvs.insert(key, cuvs);
            }
        }
    }
    let head_face_count = face_corner_uvs.len();

    CanonicalFaceMap {
        face_corner_uvs,
        head_cage_face_mask,
        cage_uv,
        head_face_count,
    }
}

// =========================================================================
// Procedural Eyes, Teeth, and Tongue (Slice 71 F1 step 4)
// =========================================================================

/// Pupil angular half-width on the procedural eyeball sphere (degrees).
pub const EYE_PUPIL_DEG: f64 = 10.5;
/// Iris outer angular half-width on the procedural eyeball sphere (degrees).
pub const EYE_IRIS_DEG: f64 = 26.5;

/// Per-body procedural face attachment spec (eyeballs, upper/lower teeth arches, tongue)
/// computed in `prepare_person` once the final subdivided head surface & joints are settled.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonFaceMeshSpec {
    pub eye_l_center: Vec3,
    pub eye_r_center: Vec3,
    pub eye_radius_m: f64,
    pub head_ex: Vec3,
    pub head_ey: Vec3,
    pub head_ez: Vec3,
    /// Oral cavity anchor in world coordinates (center of closed lip parting line).
    pub mouth_origin: Vec3,
    /// Anatomical TMJ jaw hinge pivot in world coordinates (for lower teeth & tongue jaw-arc morphs).
    pub jaw_pivot: Vec3,
    /// Active expression keys with matching lower-teeth/tongue jaw-arc opening angles (degrees).
    pub expression_jaw_angles: Vec<(String, f64)>,
    /// Front-most safe dental arch Z coordinate along `head_ez` relative to `mouth_origin` (<= -2.2 mm).
    pub arch_front_z: f64,
    /// Dental arch lateral half-width (metres).
    pub arch_rx: f64,
    /// Dental arch front-to-back depth (metres).
    pub arch_rz: f64,
    /// Crown height of upper teeth (metres).
    pub tooth_h: f64,
    /// Upper dental arch biting edge Y offset relative to `mouth_origin` (strictly above lip slit).
    pub upper_bite_y: f64,
    /// Lower dental arch biting edge Y offset relative to `mouth_origin` (strictly below lip slit).
    pub lower_bite_y: f64,
    /// Minimum spherical eyeball-to-eyelid clearance across both eyes (mm).
    pub eye_clearance_mm: f64,
    /// Safe symmetric horizontal gaze clamp (degrees, up to 30°) where pupil is 100% visible
    /// and iris >= 50% visible.
    pub gaze_clamp_yaw_deg: f64,
    /// Safe upward gaze clamp (degrees, up to 20°) where pupil & iris stay cleanly visible.
    pub gaze_clamp_pitch_up_deg: f64,
    /// Safe downward gaze clamp (degrees, up to 25°) where pupil & iris stay cleanly visible.
    pub gaze_clamp_pitch_down_deg: f64,
    /// Fraction of pupil visible at rest gaze `(0°, 0°)` (target 1.0).
    pub rest_pupil_visible: f64,
    /// Fraction of iris visible at rest gaze `(0°, 0°)` (target >= 0.70).
    pub rest_iris_visible: f64,
}

#[inline]
fn ray_tri_hit(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3, t_min: f64) -> Option<f64> {
    let e1 = b.sub(a);
    let e2 = c.sub(a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = orig.sub(a);
    let u = inv_det * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = inv_det * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv_det * e2.dot(q);
    if t > t_min {
        Some(t)
    } else {
        None
    }
}

/// Evaluate `(pupil_visible_frac, iris_visible_frac)` on an eyeball centered at `ec` with radius
/// `eye_r`, rotated by `(yaw_deg, pitch_deg)` relative to `+ez`, against eyelid skin triangles
/// `lid_tris` using front-camera rays along `+ez`.
pub fn evaluate_eye_visibility(
    ec: Vec3,
    eye_r: f64,
    ex: Vec3,
    ey: Vec3,
    ez: Vec3,
    lid_tris: &[[Vec3; 3]],
    yaw_deg: f64,
    pitch_deg: f64,
) -> (f64, f64) {
    let yr = yaw_deg.to_radians();
    let pr = pitch_deg.to_radians();
    // Gaze vector: pitch up tilts +ez toward +ey, yaw tilts +ez toward +ex.
    let gaze = ez
        .scale(yr.cos() * pr.cos())
        .add(ex.scale(yr.sin() * pr.cos()))
        .add(ey.scale(pr.sin()))
        .normalize();
    // Build orthonormal tangent basis `(gx, gy)` around `gaze`.
    let gx = ey.cross(gaze).normalize();
    let gy = gaze.cross(gx).normalize();

    let mut pupil_tot = 0usize;
    let mut pupil_vis = 0usize;
    let mut iris_tot = 0usize;
    let mut iris_vis = 0usize;

    // Sample concentric polar rings across pupil (`0..9.8°`) and iris (`0..25.8°`).
    let ring_specs: [(f64, usize, bool); 6] = [
        (0.0, 1, true),
        (4.8, 8, true),
        (9.5, 16, true),
        (14.5, 20, false),
        (20.0, 24, false),
        (25.2, 28, false),
    ];
    for &(ang_deg, n_phi, is_pupil) in &ring_specs {
        let a = ang_deg.to_radians();
        let ca = a.cos();
        let sa = a.sin();
        for k in 0..n_phi {
            let phi = (k as f64) * std::f64::consts::TAU / (n_phi as f64);
            let dir_s = gaze
                .scale(ca)
                .add(gx.scale(sa * phi.cos()))
                .add(gy.scale(sa * phi.sin()))
                .normalize();
            let pt = ec.add(dir_s.scale(eye_r));
            // Cast ray straight toward front camera (`+ez`).
            let blocked = lid_tris
                .iter()
                .any(|t| ray_tri_hit(pt, ez, t[0], t[1], t[2], 1e-5).is_some());
            iris_tot += 1;
            if !blocked {
                iris_vis += 1;
            }
            if is_pupil {
                pupil_tot += 1;
                if !blocked {
                    pupil_vis += 1;
                }
            }
        }
    }
    (
        (pupil_vis as f64) / (pupil_tot.max(1) as f64),
        (iris_vis as f64) / (iris_tot.max(1) as f64),
    )
}

/// Compute `PersonFaceMeshSpec` (eyeball placement, safe gaze clamp, and rest-occluded teeth/tongue
/// dimensions) directly from the final subdivided head mesh and `HeadGeometryMeta`.
pub fn compute_face_mesh_spec(
    subdiv_verts: &[Vec3],
    subdiv_faces: &[Vec<usize>],
    subdiv_face_zones: &[FaceZone],
    meta: &HeadGeometryMeta,
) -> PersonFaceMeshSpec {
    let topo = head_topo();
    let ex = meta.head_ex;
    let ey = meta.head_ey;
    let ez = meta.head_ez;
    let eye_r = meta.eye_radius_m;

    // 1. Measure exact minimum spherical eyeball-to-surface clearance across both sockets
    //    (compare squared distances to avoid 70k sqrts at L2 High).
    let mut min_d2 = f64::INFINITY;
    for ec in [meta.eye_l_center, meta.eye_r_center] {
        for p in subdiv_verts {
            let d2 = p.sub(ec).length_sq();
            if d2 < min_d2 {
                min_d2 = d2;
            }
        }
    }
    let eye_clearance_mm = ((min_d2.sqrt() - eye_r) * 1000.0).max(0.0);

    // 2. Collect local eyelid skin triangles around each eye projected onto `(ex, ey, ez)` with
    //    2D AABBs for fast exact `+ez` visibility & binary-search gaze clamping (~30× faster at L2).
    struct Tri2D {
        u0: f64,
        v0: f64,
        z0: f64,
        du1: f64,
        dv1: f64,
        dz1: f64,
        du2: f64,
        dv2: f64,
        dz2: f64,
        inv_det: f64,
        u_min: f64,
        u_max: f64,
        v_min: f64,
        v_max: f64,
        z_max: f64,
    }
    let collect_lid_tris_2d = |ec: Vec3| -> Vec<Tri2D> {
        let ec_u = ec.dot(ex);
        let ec_v = ec.dot(ey);
        let ec_z = ec.dot(ez);
        let r_lim = eye_r * 1.18;
        let z_cut = ec_z - 0.15 * eye_r;
        let r_coarse2 = (eye_r * 3.2).powi(2);
        let mut tris = Vec::with_capacity(96);
        for (fi, f) in subdiv_faces.iter().enumerate() {
            if subdiv_face_zones.get(fi).copied() != Some(FaceZone::Skin) || f.len() < 3 {
                continue;
            }
            let p0 = subdiv_verts[f[0]];
            if p0.sub(ec).length_sq() > r_coarse2 {
                continue;
            }
            let u0 = p0.dot(ex);
            let v0 = p0.dot(ey);
            let z0 = p0.dot(ez);
            for k in 1..(f.len() - 1) {
                let p1 = subdiv_verts[f[k]];
                let p2 = subdiv_verts[f[k + 1]];
                let u1 = p1.dot(ex);
                let v1 = p1.dot(ey);
                let z1 = p1.dot(ez);
                let u2 = p2.dot(ex);
                let v2 = p2.dot(ey);
                let z2 = p2.dot(ez);
                let z_max = z0.max(z1).max(z2);
                if z_max <= z_cut {
                    continue;
                }
                let u_min = u0.min(u1).min(u2);
                let u_max = u0.max(u1).max(u2);
                let v_min = v0.min(v1).min(v2);
                let v_max = v0.max(v1).max(v2);
                if u_max < ec_u - r_lim
                    || u_min > ec_u + r_lim
                    || v_max < ec_v - r_lim
                    || v_min > ec_v + r_lim
                {
                    continue;
                }
                let du1 = u1 - u0;
                let dv1 = v1 - v0;
                let du2 = u2 - u0;
                let dv2 = v2 - v0;
                let det = du1 * dv2 - dv1 * du2;
                if det.abs() < 1e-14 {
                    continue;
                }
                tris.push(Tri2D {
                    u0,
                    v0,
                    z0,
                    du1,
                    dv1,
                    dz1: z1 - z0,
                    du2,
                    dv2,
                    dz2: z2 - z0,
                    inv_det: 1.0 / det,
                    u_min,
                    u_max,
                    v_min,
                    v_max,
                    z_max,
                });
            }
        }
        tris
    };
    let eval_vis_2d = |ec: Vec3, tris: &[Tri2D], yaw_deg: f64, pitch_deg: f64| -> (f64, f64) {
        let yr = yaw_deg.to_radians();
        let pr = pitch_deg.to_radians();
        let gaze = ez
            .scale(yr.cos() * pr.cos())
            .add(ex.scale(yr.sin() * pr.cos()))
            .add(ey.scale(pr.sin()))
            .normalize();
        let gx = ey.cross(gaze).normalize();
        let gy = gaze.cross(gx).normalize();
        let ec_u = ec.dot(ex);
        let ec_v = ec.dot(ey);
        let ec_z = ec.dot(ez);
        let gu = gaze.dot(ex);
        let gv = gaze.dot(ey);
        let gz = gaze.dot(ez);
        let gxu = gx.dot(ex);
        let gxv = gx.dot(ey);
        let gxz = gx.dot(ez);
        let gyu = gy.dot(ex);
        let gyv = gy.dot(ey);
        let gyz = gy.dot(ez);
        let ring_specs: [(f64, usize, bool); 6] = [
            (0.0, 1, true),
            (4.8, 8, true),
            (9.5, 16, true),
            (14.5, 20, false),
            (20.0, 24, false),
            (25.2, 28, false),
        ];
        let mut pupil_tot = 0usize;
        let mut pupil_vis = 0usize;
        let mut iris_tot = 0usize;
        let mut iris_vis = 0usize;
        for &(ang_deg, n_phi, is_pupil) in &ring_specs {
            let a = ang_deg.to_radians();
            let ca = a.cos();
            let sa = a.sin();
            let step = std::f64::consts::TAU / (n_phi as f64);
            for k in 0..n_phi {
                let phi = (k as f64) * step;
                let (sp, cp) = phi.sin_cos();
                let pu = ec_u + eye_r * (ca * gu + sa * (cp * gxu + sp * gyu));
                let pv = ec_v + eye_r * (ca * gv + sa * (cp * gxv + sp * gyv));
                let pz = ec_z + eye_r * (ca * gz + sa * (cp * gxz + sp * gyz));
                let mut blocked = false;
                for t in tris {
                    if pz + 1e-5 >= t.z_max
                        || pu < t.u_min
                        || pu > t.u_max
                        || pv < t.v_min
                        || pv > t.v_max
                    {
                        continue;
                    }
                    let su = pu - t.u0;
                    let sv = pv - t.v0;
                    let b1 = (su * t.dv2 - sv * t.du2) * t.inv_det;
                    if !(-1e-7..=1.0 + 1e-7).contains(&b1) {
                        continue;
                    }
                    let b2 = (t.du1 * sv - t.dv1 * su) * t.inv_det;
                    if b2 >= -1e-7 && b1 + b2 <= 1.0 + 1e-7 {
                        let zh = t.z0 + b1 * t.dz1 + b2 * t.dz2;
                        if zh - pz > 1e-5 {
                            blocked = true;
                            break;
                        }
                    }
                }
                iris_tot += 1;
                if !blocked {
                    iris_vis += 1;
                }
                if is_pupil {
                    pupil_tot += 1;
                    if !blocked {
                        pupil_vis += 1;
                    }
                }
            }
        }
        (
            (pupil_vis as f64) / (pupil_tot.max(1) as f64),
            (iris_vis as f64) / (iris_tot.max(1) as f64),
        )
    };
    let lid_tris_l = collect_lid_tris_2d(meta.eye_l_center);
    let lid_tris_r = collect_lid_tris_2d(meta.eye_r_center);

    let vis_both = |yaw_deg: f64, pitch_deg: f64| -> (f64, f64) {
        let (pl, il) = eval_vis_2d(meta.eye_l_center, &lid_tris_l, yaw_deg, pitch_deg);
        let (pr, ir) = eval_vis_2d(meta.eye_r_center, &lid_tris_r, yaw_deg, pitch_deg);
        (pl.min(pr), il.min(ir))
    };

    let (rest_pupil_visible, rest_iris_visible) = vis_both(0.0, 0.0);

    // Binary-search safe gaze clamps where pupil is 100% visible (`>= 0.999`) and iris `>= 50%`
    // visible on BOTH eyes (both left and right yaw directions!).
    let bsearch_deg = |max_deg: i32, ok: &dyn Fn(f64) -> bool| -> f64 {
        let mut lo = 0i32;
        let mut hi = max_deg;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if ok(mid as f64) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo as f64
    };
    let gaze_clamp_yaw_deg = bsearch_deg(30, &|d| {
        let (p_pos, i_pos) = vis_both(d, 0.0);
        if p_pos < 0.999 || i_pos < 0.50 {
            return false;
        }
        let (p_neg, i_neg) = vis_both(-d, 0.0);
        p_neg >= 0.999 && i_neg >= 0.50
    });
    let gaze_clamp_pitch_up_deg = bsearch_deg(20, &|d| {
        let (p_v, i_v) = vis_both(0.0, d);
        // With the upper lid naturally resting over the top 10–20% of the iris, allow upward gaze
        // as long as the pupil center + >=65% of the pupil and >=42% of the iris stay visible
        // (avoids choking "turn up" down to a barely perceptible 6–8°).
        p_v >= 0.65 && i_v >= 0.42
    });
    let gaze_clamp_pitch_down_deg = bsearch_deg(25, &|d| {
        let (p_v, i_v) = vis_both(0.0, -d);
        p_v >= 0.80 && i_v >= 0.45
    });

    // 3. Measure actual subdivided mouth cavity bounds so teeth & tongue sit strictly behind the
    //    closed lips (0% teeth visible at rest) and cleanly inside the oral vault!
    let mc = meta.mouth_center;
    let to_mlocal = |p: Vec3| -> Vec3 {
        let d = p.sub(mc);
        Vec3::new(d.dot(ex), d.dot(ey), d.dot(ez))
    };
    let mut lip_center_z = f64::INFINITY;
    let mut lip_mid_z = f64::INFINITY;
    let mut lip_seal_y_sum = 0.0_f64;
    let mut lip_seal_y_cnt = 0usize;
    let mut slit_y_max = f64::NEG_INFINITY;
    let mut slit_y_min = f64::INFINITY;
    let mut mouth_x_min = f64::INFINITY;
    let mut mouth_x_max = f64::NEG_INFINITY;
    for &vi in &MOUTH_LOOP {
        if vi < subdiv_verts.len() {
            let q = to_mlocal(subdiv_verts[vi]);
            mouth_x_min = mouth_x_min.min(q.x);
            mouth_x_max = mouth_x_max.max(q.x);
            slit_y_max = slit_y_max.max(q.y);
            slit_y_min = slit_y_min.min(q.y);
        }
    }
    let mouth_hw = (0.5 * (mouth_x_max - mouth_x_min)).clamp(0.012, 0.036);
    for &vi in &MOUTH_LOOP {
        if vi < subdiv_verts.len() {
            let q = to_mlocal(subdiv_verts[vi]);
            if q.x.abs() <= 0.55 * mouth_hw {
                lip_center_z = lip_center_z.min(q.z);
                lip_seal_y_sum += q.y;
                lip_seal_y_cnt += 1;
            }
            if q.x.abs() <= 0.22 * mouth_hw {
                lip_mid_z = lip_mid_z.min(q.z);
            }
        }
    }
    if !lip_center_z.is_finite() {
        lip_center_z = -0.004;
    }
    if !lip_mid_z.is_finite() {
        lip_mid_z = lip_center_z;
    }
    let lip_seal_y = if lip_seal_y_cnt > 0 {
        lip_seal_y_sum / (lip_seal_y_cnt as f64)
    } else {
        0.0
    };
    if !slit_y_max.is_finite() || !slit_y_min.is_finite() {
        slit_y_max = lip_seal_y + 0.001;
        slit_y_min = lip_seal_y - 0.001;
    }
    let mut r1_xmin = f64::INFINITY;
    let mut r1_xmax = f64::NEG_INFINITY;
    let mut r2_z_sum = 0.0_f64;
    let mut r2_cnt = 0usize;
    for k in 0..16 {
        let v1 = topo.mouth_r1[k];
        if v1 < subdiv_verts.len() {
            let q1 = to_mlocal(subdiv_verts[v1]);
            r1_xmin = r1_xmin.min(q1.x);
            r1_xmax = r1_xmax.max(q1.x);
        }
        let v2 = topo.mouth_r2[k];
        if v2 < subdiv_verts.len() {
            let q2 = to_mlocal(subdiv_verts[v2]);
            r2_z_sum += q2.z;
            r2_cnt += 1;
        }
    }
    let cavity_hw = if r1_xmax > r1_xmin {
        0.5 * (r1_xmax - r1_xmin)
    } else {
        mouth_hw * 0.90
    };
    let r2_z = if r2_cnt > 0 {
        r2_z_sum / (r2_cnt as f64)
    } else {
        lip_center_z - 0.020
    };

    let scale = (meta.head_height_m / 0.225).clamp(0.55, 1.30);
    let mouth_origin = mc.add(ey.scale(lip_seal_y));
    // Place the front incisors smoothly behind the central inner lip (`lip_mid_z`, curving
    // cleanly backward along `MOUTH_LOOP` so 0% is visible at rest while filling the smile/open
    // mouth opening evenly from front and 3/4 views without looking deep-set or floating).
    let arch_front_z = (0.65 * lip_mid_z + 0.35 * lip_center_z - 0.0026 * scale)
        .min(lip_mid_z - 0.0022);
    let arch_rx = (cavity_hw.min(mouth_hw) * 0.85).clamp(0.011, 0.025);
    let arch_rz = ((arch_front_z - r2_z).max(arch_rx * 0.78) * 0.86).clamp(0.011, 0.026);
    let tooth_h = (0.0088 * scale).clamp(0.0048, 0.0106);
    let upper_bite_y = ((slit_y_max - lip_seal_y) + 0.0005).clamp(0.0006 * scale, 0.0018 * scale);
    let lower_bite_y = ((slit_y_min - lip_seal_y) - 0.0008).min(-0.0016 * scale);

    PersonFaceMeshSpec {
        eye_l_center: meta.eye_l_center,
        eye_r_center: meta.eye_r_center,
        eye_radius_m: eye_r,
        head_ex: ex,
        head_ey: ey,
        head_ez: ez,
        mouth_origin,
        jaw_pivot: meta.jaw_pivot,
        expression_jaw_angles: Vec::new(),
        arch_front_z,
        arch_rx,
        arch_rz,
        tooth_h,
        upper_bite_y,
        lower_bite_y,
        eye_clearance_mm,
        gaze_clamp_yaw_deg,
        gaze_clamp_pitch_up_deg,
        gaze_clamp_pitch_down_deg,
        rest_pupil_visible,
        rest_iris_visible,
    }
}

/// Build the procedural eyeballs mesh (`{body_name}_eyes`) and dental arches + tongue mesh
/// (`{body_name}_mouth_parts`) for every person body mesh in the scene.
pub fn append_person_face_meshes(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    skeletons: &[Skeleton],
    _style: StyleKind,
) {
    let mut additions: Vec<(String, PartMesh)> = Vec::new();
    for body_pm in meshes.iter() {
        let Some(ref spec) = body_pm.person_face_spec else {
            continue;
        };
        let eyes_pm = build_person_eyes_part_mesh(body_pm, spec, skeletons);
        additions.push((eyes_pm.name.clone(), eyes_pm));
        let mouth_pm = build_person_mouth_parts_mesh(body_pm, spec, skeletons);
        additions.push((mouth_pm.name.clone(), mouth_pm));
    }
    for (name, pm) in additions {
        let mesh_index = meshes.len();
        meshes.push(pm);
        root_nodes.push(MeshNode::Part {
            name,
            mesh_index,
            joint: None,
        });
    }
}

fn bone_idx_or_head(skel: &Skeleton, primary: &str) -> u16 {
    skel.bone_index(primary)
        .or_else(|| skel.bone_index("Head"))
        .unwrap_or(0) as u16
}

/// Build the left + right procedural eyeballs `PartMesh` with razor-crisp concentric pupil,
/// radial iris, dark limbal ring, warm off-white sclera, glossy cornea finish, and 100% rigid
/// skinning to `LeftEye` / `RightEye` (falling back to `Head` if eye bones are absent).
pub fn build_person_eyes_part_mesh(
    body_pm: &PartMesh,
    spec: &PersonFaceMeshSpec,
    skeletons: &[Skeleton],
) -> PartMesh {
    let tf = body_pm.part_transform;
    let ex = tf.transform_normal(spec.head_ex).normalize();
    let ey = tf.transform_normal(spec.head_ey).normalize();
    let ez = tf.transform_normal(spec.head_ez).normalize();
    let eye_r = spec.eye_radius_m;

    // Materials/colors (index: 0=sclera, 1=iris_inner, 2=iris_mid, 3=limbal, 4=pupil, 5=sclera_back)
    let c_sclera = Color::parse("#f2ede6").unwrap();
    let c_iris_in = Color::parse("#6f4f2d").unwrap();
    let c_iris_mid = Color::parse("#4b341e").unwrap();
    let c_limbal = Color::parse("#231811").unwrap();
    let c_pupil = Color::parse("#100d0c").unwrap();
    let c_sclera_back = Color::parse("#e3d5cc").unwrap();

    let colors = vec![
        c_sclera.clone(),
        c_iris_in.clone(),
        c_iris_mid.clone(),
        c_limbal.clone(),
        c_pupil.clone(),
        c_sclera_back.clone(),
    ];
    let make_eye_mat = |col: &Color| {
        MaterialSpec::new(
            BaseMaterial::GlazedCeramic,
            Some(col.clone()),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("valid eye material")
    };
    let materials: Vec<MaterialSpec> = colors.iter().map(make_eye_mat).collect();

    // Polar rings from anterior gaze pole `+ez` (`0°`) to posterior pole (`180°`).
    // Exact boundary rings at `EYE_PUPIL_DEG` (`10.5°`), limbal (`23.8°..26.5°`) give crisp iris/pupil
    // circles in ALL render styles (`realistic`, `painted`, `neutral`, `toon`, `flat`)!
    const RINGS_DEG: [f64; 14] = [
        0.0, 5.2, EYE_PUPIL_DEG, 11.4, 17.5, 23.8, EYE_IRIS_DEG, 27.6, 44.0, 66.0, 92.0, 122.0,
        152.0, 180.0,
    ];
    // Material index for band between `RINGS_DEG[ri]` and `RINGS_DEG[ri + 1]`.
    const BAND_MAT: [usize; 13] = [
        4, // 0..5.2: pupil
        4, // 5.2..10.5: pupil
        1, // 10.5..11.4: iris inner edge
        1, // 11.4..17.5: iris inner
        2, // 17.5..23.8: iris mid
        3, // 23.8..26.5: dark limbal ring
        0, // 26.5..27.6: sclera margin
        0, // 27.6..44: sclera front
        0, // 44..66: sclera mid
        5, // 66..92: sclera back-warm
        5, // 92..122
        5, // 122..152
        5, // 152..180
    ];
    const N_SLICES: usize = 24;

    let (skel_idx_opt, left_j, right_j) = match &body_pm.skin_data {
        Some(sd) => {
            let skel = &skeletons[sd.skeleton_index];
            (
                Some(sd.skeleton_index),
                bone_idx_or_head(skel, "LeftEye"),
                bone_idx_or_head(skel, "RightEye"),
            )
        }
        None => (None, 0, 0),
    };

    let mut tris = Vec::with_capacity(2 * 13 * N_SLICES * 2);
    let mut tri_mats = Vec::with_capacity(2 * 13 * N_SLICES * 2);
    let mut tri_joints = Vec::with_capacity(2 * 13 * N_SLICES * 2);
    let mut tri_weights = Vec::with_capacity(2 * 13 * N_SLICES * 2);

    for &(ec_local, j_idx) in &[(spec.eye_l_center, left_j), (spec.eye_r_center, right_j)] {
        let ec = tf.transform_point(ec_local);
        let pt_at = |ang_deg: f64, phi: f64| -> (Vec3, Vec3, [f64; 2]) {
            let a = ang_deg.to_radians();
            let sa = a.sin();
            let ca = a.cos();
            let n = ez
                .scale(ca)
                .add(ex.scale(sa * phi.cos()))
                .add(ey.scale(sa * phi.sin()))
                .normalize();
            let p = ec.add(n.scale(eye_r));
            let u = (phi * eye_r).max(0.0);
            let v = (ang_deg.to_radians() * eye_r).max(0.0);
            (p, n, [u, v])
        };

        for ri in 0..(RINGS_DEG.len() - 1) {
            let a0 = RINGS_DEG[ri];
            let a1 = RINGS_DEG[ri + 1];
            let mat_i = BAND_MAT[ri];
            for si in 0..N_SLICES {
                let phi0 = (si as f64) * std::f64::consts::TAU / (N_SLICES as f64);
                let phi1 = ((si + 1) as f64) * std::f64::consts::TAU / (N_SLICES as f64);
                let (p00, n00, uv00) = pt_at(a0, phi0);
                let (p01, n01, uv01) = pt_at(a0, phi1);
                let (p10, n10, uv10) = pt_at(a1, phi0);
                let (p11, n11, uv11) = pt_at(a1, phi1);

                let mut push_tri =
                    |va: Vec3, vb: Vec3, vc: Vec3, na: Vec3, nb: Vec3, nc: Vec3, uva: [f64; 2], uvb: [f64; 2], uvc: [f64; 2]| {
                        let cross = vb.sub(va).cross(vc.sub(va));
                        let len = cross.length();
                        if len <= 1e-14 {
                            return;
                        }
                        let mut fnrm = cross.scale(1.0 / len);
                        let avg_n = na.add(nb).add(nc);
                        let (v1, v2, n1, n2, uv1, uv2) = if fnrm.dot(avg_n) < 0.0 {
                            fnrm = fnrm.scale(-1.0);
                            (vc, vb, nc, nb, uvc, uvb)
                        } else {
                            (vb, vc, nb, nc, uvb, uvc)
                        };
                        tris.push(Triangle {
                            v: [va, v1, v2],
                            normal: fnrm,
                            v_normals: [na, n1, n2],
                            color_idx: mat_i,
                            vertex_colors: None,
                            uv: [uva, uv1, uv2],
                            texture_idx: None,
                            chip_role: ChipRole::None,
                        });
                        tri_mats.push(Some(mat_i));
                        tri_joints.push([[j_idx, 0, 0, 0]; 3]);
                        tri_weights.push([[1.0, 0.0, 0.0, 0.0]; 3]);
                    };

                if ri == 0 {
                    // Anterior pole fan
                    push_tri(p00, p10, p11, n00, n10, n11, uv00, uv10, uv11);
                } else if ri == RINGS_DEG.len() - 2 {
                    // Posterior pole fan
                    push_tri(p00, p10, p01, n00, n10, n01, uv00, uv10, uv01);
                } else {
                    push_tri(p00, p10, p11, n00, n10, n11, uv00, uv10, uv11);
                    push_tri(p00, p11, p01, n00, n11, n01, uv00, uv11, uv01);
                }
            }
        }
    }

    let pts: Vec<Vec3> = tris.iter().flat_map(|t| t.v).collect();
    let bounds = Aabb::from_points(&pts);
    let skin_data = skel_idx_opt.map(|si| PartSkinData {
        skeleton_index: si,
        binding: body_pm.skin_data.as_ref().unwrap().binding.clone(),
        tri_joints,
        tri_weights,
    });

    PartMesh {
        name: format!("{}_eyes", body_pm.name),
        path: format!("{}_eyes", body_pm.path),
        colors: colors.clone(),
        palette_colors: colors,
        textures: Vec::new(),
        materials,
        tri_material: tri_mats,
        copy_signature: 0,
        from_copy_op: false,
        is_mirrored_copy: false,
        texels: crate::texels::TexelOpts::default(),
        bounds,
        triangles: tris,
        is_smooth: true,
        crease_deg: 60.0,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Off,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: PartKind::Cage,
        part_transform: body_pm.part_transform,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: Vec::new(),
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: BTreeMap::new(),
    }
}

/// Build the upper teeth arch (`Head`), lower teeth arch (`Jaw`), and anatomical tongue (`Jaw`)
/// tucked strictly behind the closed lips inside the watertight mouth cavity (zero teeth visible at rest).
pub fn build_person_mouth_parts_mesh(
    body_pm: &PartMesh,
    spec: &PersonFaceMeshSpec,
    skeletons: &[Skeleton],
) -> PartMesh {
    let tf = body_pm.part_transform;
    let ex = tf.transform_normal(spec.head_ex).normalize();
    let ey = tf.transform_normal(spec.head_ey).normalize();
    let ez = tf.transform_normal(spec.head_ez).normalize();
    let origin = tf.transform_point(spec.mouth_origin);

    let to_world = |lx: f64, ly: f64, lz: f64| -> Vec3 {
        origin
            .add(ex.scale(lx))
            .add(ey.scale(ly))
            .add(ez.scale(lz))
    };

    // Materials: 0 = ivory enamel, 1 = natural gumline, 2 = tongue, 3 = subtle interdental crevice enamel
    let c_tooth = Color::parse("#efe9dc").unwrap();
    let c_gum = Color::parse("#8c4d52").unwrap();
    let c_tongue = Color::parse("#a8525a").unwrap();
    let c_tooth_groove = Color::parse("#dad2c3").unwrap();
    let colors = vec![
        c_tooth.clone(),
        c_gum.clone(),
        c_tongue.clone(),
        c_tooth_groove.clone(),
    ];
    let materials = vec![
        MaterialSpec::new(
            BaseMaterial::GlazedCeramic,
            Some(c_tooth),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("tooth mat"),
        MaterialSpec::new(
            BaseMaterial::Skin,
            Some(c_gum),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("gum mat"),
        MaterialSpec::new(
            BaseMaterial::Skin,
            Some(c_tongue),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("tongue mat"),
        MaterialSpec::new(
            BaseMaterial::GlazedCeramic,
            Some(c_tooth_groove),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("tooth groove mat"),
    ];

    let (skel_idx_opt, head_j, jaw_j) = match &body_pm.skin_data {
        Some(sd) => {
            let skel = &skeletons[sd.skeleton_index];
            (
                Some(sd.skeleton_index),
                bone_idx_or_head(skel, "Head"),
                bone_idx_or_head(skel, "Jaw"),
            )
        }
        None => (None, 0, 0),
    };

    let mut tris = Vec::with_capacity(2800);
    let mut tri_mats = Vec::with_capacity(2800);
    let mut tri_joints = Vec::with_capacity(2800);
    let mut tri_weights = Vec::with_capacity(2800);

    let mut push_quad_n = |a: Vec3, b: Vec3, c: Vec3, d: Vec3, norms: Option<[Vec3; 4]>, mat_i: usize, j_idx: u16, u0: f64, u1: f64, v0: f64, v1: f64| {
        let tris_spec = match norms {
            Some([na, nb, nc, nd]) => [
                (a, b, c, Some([na, nb, nc]), [u0, v0], [u1, v0], [u1, v1]),
                (a, c, d, Some([na, nc, nd]), [u0, v0], [u1, v1], [u0, v1]),
            ],
            None => [
                (a, b, c, None, [u0, v0], [u1, v0], [u1, v1]),
                (a, c, d, None, [u0, v0], [u1, v1], [u0, v1]),
            ],
        };
        for (va, vb, vc, vns, uva, uvb, uvc) in tris_spec {
            let cross = vb.sub(va).cross(vc.sub(va));
            let len = cross.length();
            if len <= 1e-14 {
                continue;
            }
            let n = cross.scale(1.0 / len);
            tris.push(Triangle {
                v: [va, vb, vc],
                normal: n,
                v_normals: vns.unwrap_or([n, n, n]),
                color_idx: mat_i,
                vertex_colors: None,
                uv: [uva, uvb, uvc],
                texture_idx: None,
                chip_role: ChipRole::None,
            });
            tri_mats.push(Some(mat_i));
            tri_joints.push([[j_idx, 0, 0, 0]; 3]);
            tri_weights.push([[1.0, 0.0, 0.0, 0.0]; 3]);
        }
    };

    // Helper: emit a curved horseshoe dental arch sculpted as a continuous row of 10 individual
    // rounded teeth (central incisors, lateral incisors, canines, premolars, molars) separated by
    // subtle recessed interdental grooves and embrasure scallops — reads as a row of teeth from
    // every angle with zero floating-block edges and zero dark missing-tooth gap at the center.
    let mut emit_dental_arch = |is_upper: bool, j_idx: u16| {
        let sign_y = if is_upper { 1.0 } else { -1.0 };
        let z_front = if is_upper {
            spec.arch_front_z
        } else {
            spec.arch_front_z - 0.0014
        };
        let rx = if is_upper { spec.arch_rx } else { spec.arch_rx * 0.93 };
        let rz = if is_upper { spec.arch_rz } else { spec.arch_rz * 0.93 };
        let th = if is_upper { spec.tooth_h } else { spec.tooth_h * 0.88 };
        let thick = (rx * 0.14).clamp(0.0018, 0.0034);
        let y_bite = if is_upper {
            spec.upper_bite_y
        } else {
            spec.lower_bite_y
        };
        let y_gum_mid = y_bite + sign_y * th;
        let y_root = y_bite + sign_y * (th * 1.48);

        // 10 anatomical tooth boundaries across [-82°..+82°] symmetric around midline 0°:
        // Wider central incisors (±17°) & lateral incisors/canines so 6 natural teeth span the smile!
        const TOOTH_ANGLES_DEG: [f64; 11] = [
            -82.0, -62.0, -45.0, -31.0, -17.0, 0.0, 17.0, 31.0, 45.0, 62.0, 82.0,
        ];
        // Slight per-tooth biting edge profile (central incisors & canines subtly longer, lateral
        // incisors slightly shorter, molars tapering slightly into cheek shadow).
        const TOOTH_LEN_FACTOR: [f64; 10] = [
            0.90, 0.94, 1.02, 0.96, 1.02, 1.02, 0.96, 1.02, 0.94, 0.90,
        ];
        // Per tooth: 6 angular stations with narrow hairline interdental seam ([0.00..0.05] & [0.95..1.00])
        // and wide, softly rounded convex ivory crown ([0.05..0.95]).
        const SUB_U: [f64; 6] = [0.0, 0.05, 0.25, 0.50, 0.75, 0.95];
        let groove_depth = (th * 0.068).clamp(0.00032, 0.00062);
        let notch_h = (th * 0.052).clamp(0.00024, 0.00046);
        let gum_scallop_h = (th * 0.080).clamp(0.00035, 0.00065);

        struct ArchStation {
            ring: [Vec3; 6],
            front_n: Vec3,
            is_groove: bool,
        }

        let mut stations: Vec<ArchStation> = Vec::with_capacity(61);
        let make_station = |ang_deg: f64, u_in_tooth: f64, len_fac: f64| -> ArchStation {
            let ang = ang_deg.to_radians();
            let cx = rx * ang.sin();
            let cz = (z_front - rz) + rz * ang.cos();
            // Outward horizontal normal & tangent of horseshoe ellipse
            let nx_raw = ang.sin() / rx.max(1e-5);
            let nz_raw = ang.cos() / rz.max(1e-5);
            let nlen = (nx_raw * nx_raw + nz_raw * nz_raw).sqrt().max(1e-6);
            let nx = nx_raw / nlen;
            let nz = nz_raw / nlen;
            // Tangent pointing from right (-X) to left (+X) along arch
            let tx = nz;
            let tz = -nx;

            // Smooth crown pillow profile: 0.0 at interdental seam (u=0 or 1), 1.0 at crown center (u=0.5)
            let s_crown = (u_in_tooth * std::f64::consts::PI).sin().clamp(0.0, 1.0);
            let pillow = s_crown.powf(0.55);
            let d_pillow_du = if s_crown > 1e-4 && s_crown < 0.9999 {
                (u_in_tooth * std::f64::consts::PI).cos()
            } else {
                0.0
            };
            let labial_off = -groove_depth * (1.0 - pillow);
            let is_groove = !(0.045..=0.955).contains(&u_in_tooth);

            let fx = cx + nx * (0.5 * thick + labial_off);
            let fz = cz + nz * (0.5 * thick + labial_off);
            let bx = cx - nx * (0.5 * thick);
            let bz = cz - nz * (0.5 * thick);

            // Biting edge curves gently into natural interdental embrasure notch between teeth,
            // and follows natural gentle smile arc (posterior molars sit slightly higher).
            let arch_curve = (ang_deg.abs() / 82.0).powi(2) * (th * 0.10);
            let crown_drop = (len_fac - 1.0) * th * 0.32;
            let y_edge_front = y_bite
                + sign_y * (arch_curve - crown_drop + notch_h * (1.0 - pillow));
            let y_gum_front = y_gum_mid + sign_y * (gum_scallop_h * (pillow - 0.5));

            // Smooth rounded tooth-crown normal tilted softly toward interdental margins
            // so lighting clearly defines each individual tooth without harsh striping.
            let tilt = -0.22 * d_pillow_du;
            let fn_local = ex
                .scale(nx + tx * tilt)
                .add(ez.scale(nz + tz * tilt))
                .normalize();

            let ring = [
                to_world(fx * 0.97, y_root, fz - 0.0005),
                to_world(fx, y_gum_front, fz),
                to_world(fx * 0.992, y_edge_front, fz - 0.00025),
                to_world(bx, y_bite + sign_y * arch_curve, bz),
                to_world(bx, y_gum_mid, bz),
                to_world(bx, y_root, bz),
            ];
            ArchStation {
                ring,
                front_n: fn_local,
                is_groove,
            }
        };

        for ti in 0..10 {
            let a0 = TOOTH_ANGLES_DEG[ti];
            let a1 = TOOTH_ANGLES_DEG[ti + 1];
            let lf = TOOTH_LEN_FACTOR[ti];
            for &su in &SUB_U {
                let ang = a0 + (a1 - a0) * su;
                stations.push(make_station(ang, su, lf));
            }
        }
        // Final posterior end station at +80°
        stations.push(make_station(TOOTH_ANGLES_DEG[10], 1.0, TOOTH_LEN_FACTOR[9]));

        let n_seg = stations.len() - 1;
        // Cross-section bands: 0->1 gum, 1->2 front enamel, 2->3 biting edge, 3->4 back enamel, 4->5 back gum, 5->0 root cap
        for si in 0..n_seg {
            let u0 = ((si as f64) / (n_seg as f64)) * 0.068;
            let u1 = (((si + 1) as f64) / (n_seg as f64)) * 0.068;
            let s0 = &stations[si];
            let s1 = &stations[si + 1];
            let seg_is_groove = s0.is_groove || s1.is_groove;
            let front_enamel_mat = if seg_is_groove { 3usize } else { 0usize };
            let band_mats = [1usize, front_enamel_mat, 0, 0, 1, 1];
            for bi in 0..6 {
                let bn = (bi + 1) % 6;
                let v0 = ((bi as f64) / 6.0) * 0.022;
                let v1 = (((bi + 1) as f64) / 6.0) * 0.022;
                if bi == 1 {
                    // Front enamel face: use smooth curved tooth-crown normals!
                    if is_upper {
                        push_quad_n(
                            s0.ring[bi],
                            s0.ring[bn],
                            s1.ring[bn],
                            s1.ring[bi],
                            Some([s0.front_n, s0.front_n, s1.front_n, s1.front_n]),
                            band_mats[bi],
                            j_idx,
                            u0,
                            u1,
                            v0,
                            v1,
                        );
                    } else {
                        push_quad_n(
                            s0.ring[bi],
                            s1.ring[bi],
                            s1.ring[bn],
                            s0.ring[bn],
                            Some([s0.front_n, s1.front_n, s1.front_n, s0.front_n]),
                            band_mats[bi],
                            j_idx,
                            u0,
                            u1,
                            v0,
                            v1,
                        );
                    }
                } else if is_upper {
                    push_quad_n(
                        s0.ring[bi],
                        s0.ring[bn],
                        s1.ring[bn],
                        s1.ring[bi],
                        None,
                        band_mats[bi],
                        j_idx,
                        u0,
                        u1,
                        v0,
                        v1,
                    );
                } else {
                    push_quad_n(
                        s0.ring[bi],
                        s1.ring[bi],
                        s1.ring[bn],
                        s0.ring[bn],
                        None,
                        band_mats[bi],
                        j_idx,
                        u0,
                        u1,
                        v0,
                        v1,
                    );
                }
            }
        }
        // Close left and right posterior molar caps cleanly.
        for &(end_idx, flip) in &[(0usize, !is_upper), (n_seg, is_upper)] {
            let r = &stations[end_idx].ring;
            if flip {
                push_quad_n(r[0], r[1], r[4], r[5], None, 1, j_idx, 0.0, 0.006, 0.0, 0.006);
                push_quad_n(r[1], r[2], r[3], r[4], None, 0, j_idx, 0.0, 0.006, 0.006, 0.012);
            } else {
                push_quad_n(r[0], r[5], r[4], r[1], None, 1, j_idx, 0.0, 0.006, 0.0, 0.006);
                push_quad_n(r[1], r[4], r[3], r[2], None, 0, j_idx, 0.0, 0.006, 0.006, 0.012);
            }
        }
    };

    emit_dental_arch(true, head_j);
    emit_dental_arch(false, jaw_j);

    // Anatomical rounded tongue resting inside the lower dental arch on the mouth floor (`Jaw`).
    {
        let t_rx = spec.arch_rx * 0.68;
        let t_z_front = spec.arch_front_z - 0.0052;
        let t_len = (spec.arch_rz * 0.88).max(0.010);
        let t_z_mid = t_z_front - 0.5 * t_len;
        let t_rz = 0.5 * t_len;
        let t_ry = (spec.tooth_h * 0.48).clamp(0.0022, 0.0044);
        let t_yc = (spec.lower_bite_y - 0.45 * t_ry).min(-0.0026 - t_ry);

        const NU: usize = 12;
        const NV: usize = 10;
        let pt_tongue = |iu: usize, iv: usize| -> Vec3 {
            let theta = (iu as f64) * std::f64::consts::PI / (NU as f64); // 0=front tip, pi=back base
            let phi = (iv as f64) * std::f64::consts::TAU / (NV as f64);
            let s_th = theta.sin();
            let c_th = theta.cos();
            let x = t_rx * s_th * phi.cos();
            // Slight flat underside + gentle median groove along the top dorsum (`sin(phi) > 0`).
            let raw_y = t_ry * s_th * phi.sin();
            let groove = if phi.sin() > 0.2 {
                -0.14 * t_ry * s_th * (-((x / (t_rx * 0.35).max(1e-4)).powi(2))).exp()
            } else {
                0.0
            };
            let y = t_yc + raw_y + groove;
            let z = t_z_mid + t_rz * c_th;
            to_world(x, y, z)
        };
        for iu in 0..NU {
            let v0 = ((iu as f64) / (NU as f64)) * 0.032;
            let v1 = (((iu + 1) as f64) / (NU as f64)) * 0.032;
            for iv in 0..NV {
                let u0 = ((iv as f64) / (NV as f64)) * 0.038;
                let u1 = (((iv + 1) as f64) / (NV as f64)) * 0.038;
                let p00 = pt_tongue(iu, iv);
                let p01 = pt_tongue(iu, iv + 1);
                let p10 = pt_tongue(iu + 1, iv);
                let p11 = pt_tongue(iu + 1, iv + 1);
                push_quad_n(p00, p10, p11, p01, None, 2, jaw_j, u0, u1, v0, v1);
            }
        }
    }

    let pts: Vec<Vec3> = tris.iter().flat_map(|t| t.v).collect();
    let bounds = Aabb::from_points(&pts);
    // Slice 74 (F3): matching lower-teeth & tongue jaw-arc morph targets when expression weights
    // open the mouth purely via morph targets (without double-transforming the upper arch).
    let mut mouth_morphs: Vec<crate::morph::ResolvedMorphTarget> = Vec::new();
    if !spec.expression_jaw_angles.is_empty() {
        let jaw_pivot_w = tf.transform_point(spec.jaw_pivot);
        for (ename, jaw_deg) in &spec.expression_jaw_angles {
            let mut tri_pos_deltas = Vec::with_capacity(tris.len());
            let mut tri_norm_deltas = Vec::with_capacity(tris.len());
            let mut max_disp = 0.0_f64;
            if jaw_deg.abs() > 1e-6 {
                let rot = crate::math::Mat3::from_axis_angle_deg(ex, *jaw_deg);
                for (ti, tri) in tris.iter().enumerate() {
                    let is_jaw = tri_joints[ti][0][0] == jaw_j && jaw_j != head_j;
                    if !is_jaw {
                        tri_pos_deltas.push([Vec3::ZERO; 3]);
                        tri_norm_deltas.push([Vec3::ZERO; 3]);
                        continue;
                    }
                    let mut dp = [Vec3::ZERO; 3];
                    let mut dn = [Vec3::ZERO; 3];
                    for c in 0..3 {
                        let rel = tri.v[c].sub(jaw_pivot_w);
                        let p_new = jaw_pivot_w.add(rot.mul_vec(rel));
                        let d = p_new.sub(tri.v[c]);
                        max_disp = max_disp.max(d.length());
                        dp[c] = d;
                        let n_new = rot.mul_vec(tri.v_normals[c]).normalize();
                        dn[c] = n_new.sub(tri.v_normals[c]);
                    }
                    tri_pos_deltas.push(dp);
                    tri_norm_deltas.push(dn);
                }
            } else {
                tri_pos_deltas.resize(tris.len(), [Vec3::ZERO; 3]);
                tri_norm_deltas.resize(tris.len(), [Vec3::ZERO; 3]);
            }
            mouth_morphs.push(crate::morph::ResolvedMorphTarget {
                name: ename.clone(),
                tri_pos_deltas: std::sync::Arc::new(tri_pos_deltas),
                tri_norm_deltas: std::sync::Arc::new(tri_norm_deltas),
                max_displacement_m: max_disp,
            });
        }
    }
    let skin_data = skel_idx_opt.map(|si| PartSkinData {
        skeleton_index: si,
        binding: body_pm.skin_data.as_ref().unwrap().binding.clone(),
        tri_joints,
        tri_weights,
    });

    PartMesh {
        name: format!("{}_mouth_parts", body_pm.name),
        path: format!("{}_mouth_parts", body_pm.path),
        colors: colors.clone(),
        palette_colors: colors,
        textures: Vec::new(),
        materials,
        tri_material: tri_mats,
        copy_signature: 0,
        from_copy_op: false,
        is_mirrored_copy: false,
        texels: crate::texels::TexelOpts::default(),
        bounds,
        triangles: tris,
        is_smooth: true,
        crease_deg: 55.0,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Off,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: PartKind::Cage,
        part_transform: body_pm.part_transform,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: mouth_morphs,
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: BTreeMap::new(),
    }
}

/// Verify via front-camera (`+head_ez`) raycasts against the closed body skin that zero teeth
/// triangles are visible at rest. Returns the fraction of sampled front teeth points visible (`0.0` target).
pub fn measure_teeth_rest_visibility(
    body_verts: &[Vec3],
    body_faces: &[Vec<usize>],
    body_zones: &[FaceZone],
    mouth_mesh: &PartMesh,
    spec: &PersonFaceMeshSpec,
) -> f64 {
    let ez = spec.head_ez;
    let mc = spec.mouth_origin;
    let r_lim2 = (spec.arch_rx * 3.5).powi(2);
    // Collect skin triangles around the lips/cheeks/chin.
    let mut lip_skin_tris: Vec<[Vec3; 3]> = Vec::new();
    for (fi, f) in body_faces.iter().enumerate() {
        if body_zones.get(fi).copied() != Some(FaceZone::Skin) || f.len() < 3 {
            continue;
        }
        let p0 = body_verts[f[0]];
        if p0.sub(mc).length_sq() > r_lim2 {
            continue;
        }
        for k in 1..(f.len() - 1) {
            lip_skin_tris.push([p0, body_verts[f[k]], body_verts[f[k + 1]]]);
        }
    }

    let mut total = 0usize;
    let mut visible = 0usize;
    for tri in &mouth_mesh.triangles {
        // Check all enamel (`color_idx == 0 | 3`) triangles facing forward (`normal.dot(ez) > 0.1`).
        if !matches!(tri.color_idx, 0 | 3) || tri.normal.dot(ez) <= 0.1 {
            continue;
        }
        let cen = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        total += 1;
        let occluded = lip_skin_tris
            .iter()
            .any(|st| ray_tri_hit(cen, ez, st[0], st[1], st[2], 1e-5).is_some());
        if !occluded {
            visible += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        (visible as f64) / (total as f64)
    }
}
