//! Slice 68: general shape keys from any layout-preserving `person()` setting,
//! staged base reuse for fast multi-key builds, mirror symmetry analysis, and
//! per-key bone offsets.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use crate::math::{round4, Vec3};
use crate::person::PersonSex;
use crate::person_data::PersonBodyData;
use crate::person_rules::{
    all_valid_region_names, group_members, BustShape, LeverValues, RegionDial, FIELD_ANGLE,
    FIELD_CURVE, FIELD_DEPTH, FIELD_FLARE, FIELD_FOLD, FIELD_FULLNESS, FIELD_GIRTH, FIELD_LENGTH,
    FIELD_MOVE, FIELD_POINT, FIELD_SIZE, FIELD_SQUARE, FIELD_WIDTH, GROUP_REGION_NAMES,
    INDIVIDUAL_REGION_NAMES,
};
use crate::scene::validate_finite;

/// Partial per-region dial overrides for a shape key. Any `Some(...)` field overrides
/// the corresponding field on the base person's region dial; `None` inherits the base value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RegionDialPatch {
    pub size: Option<f64>,
    pub width: Option<f64>,
    pub length: Option<f64>,
    pub depth: Option<f64>,
    pub girth: Option<f64>,
    pub move_xyz: Option<Vec3>,
    pub angle: Option<f64>,
    pub curve: Option<f64>,
    pub square: Option<f64>,
    pub fold: Option<f64>,
    pub point: Option<f64>,
    pub flare: Option<f64>,
    pub fullness: Option<f64>,
}

impl RegionDialPatch {
    pub fn apply_onto(&self, target: &mut RegionDial) {
        if let Some(v) = self.size {
            target.size = v;
            target.specified_mask |= FIELD_SIZE;
        }
        if let Some(v) = self.width {
            target.width = v;
            target.specified_mask |= FIELD_WIDTH;
        }
        if let Some(v) = self.length {
            target.length = v;
            target.specified_mask |= FIELD_LENGTH;
        }
        if let Some(v) = self.depth {
            target.depth = v;
            target.specified_mask |= FIELD_DEPTH;
        }
        if let Some(v) = self.girth {
            target.girth = v;
            target.specified_mask |= FIELD_GIRTH;
        }
        if let Some(v) = self.move_xyz {
            target.move_xyz = v;
            target.specified_mask |= FIELD_MOVE;
        }
        if let Some(v) = self.angle {
            target.angle = v;
            target.specified_mask |= FIELD_ANGLE;
        }
        if let Some(v) = self.curve {
            target.curve = v;
            target.specified_mask |= FIELD_CURVE;
        }
        if let Some(v) = self.square {
            target.square = v;
            target.specified_mask |= FIELD_SQUARE;
        }
        if let Some(v) = self.fold {
            target.fold = v;
            target.specified_mask |= FIELD_FOLD;
        }
        if let Some(v) = self.point {
            target.point = v;
            target.specified_mask |= FIELD_POINT;
        }
        if let Some(v) = self.flare {
            target.flare = v;
            target.specified_mask |= FIELD_FLARE;
        }
        if let Some(v) = self.fullness {
            target.fullness = v;
            target.specified_mask |= FIELD_FULLNESS;
        }
    }

    pub fn overlay(&mut self, other: &RegionDialPatch) {
        if other.size.is_some() {
            self.size = other.size;
        }
        if other.width.is_some() {
            self.width = other.width;
        }
        if other.length.is_some() {
            self.length = other.length;
        }
        if other.depth.is_some() {
            self.depth = other.depth;
        }
        if other.girth.is_some() {
            self.girth = other.girth;
        }
        if other.move_xyz.is_some() {
            self.move_xyz = other.move_xyz;
        }
        if other.angle.is_some() {
            self.angle = other.angle;
        }
        if other.curve.is_some() {
            self.curve = other.curve;
        }
        if other.square.is_some() {
            self.square = other.square;
        }
        if other.fold.is_some() {
            self.fold = other.fold;
        }
        if other.point.is_some() {
            self.point = other.point;
        }
        if other.flare.is_some() {
            self.flare = other.flare;
        }
        if other.fullness.is_some() {
            self.fullness = other.fullness;
        }
    }
}

/// Complete authoring-time specification of one person shape key, merged onto the base person.
#[derive(Debug, Clone, Default)]
pub struct PersonKeySpec {
    pub name: String,
    /// Full `LeverValues` for this key (starting from base levers with overrides applied).
    /// When `None`, inherits the base person's `levers` unchanged.
    pub levers: Option<LeverValues>,
    /// True when the key explicitly set `hunch=` (disabling `auto_age` just like `person(hunch=...)`).
    pub explicit_hunch: bool,
    /// Optional override for `gravity`.
    pub gravity: Option<bool>,
    /// Optional override for `pregnancy` (`0..=1`, adult female only).
    pub pregnancy: Option<f64>,
    /// Optional override for `height` when passed as a stature in metres (`> 1.0`) or `0..=1` lever.
    pub height_m: Option<f64>,
    /// Partial per-region overrides merged region-by-region and field-by-field over the base's regions.
    pub region_patches: BTreeMap<String, RegionDialPatch>,
    /// Extra cage point moves added on top of the base person's `cage_moves`.
    pub extra_cage_moves: Vec<(usize, Vec3)>,
    /// Extra surface point moves added on top of the base person's `surface_moves`.
    pub extra_surface_moves: Vec<(usize, Vec3)>,
}

impl PersonKeySpec {
    /// Construct a lever-only key spec matching the legacy `(name, LeverValues)` API.
    pub fn from_levers(name: String, base_levers: &LeverValues, lv: LeverValues) -> Self {
        let explicit_hunch = (lv.hunch - base_levers.hunch).abs() > 1e-12;
        Self {
            name,
            levers: Some(lv),
            explicit_hunch,
            ..Self::default()
        }
    }
}

/// Merge a key's partial `region_patches` region-by-region and field-by-field over the base
/// person's already-expanded `base_regions`, validating names and values and applying the same
/// sex/anatomy guards as `PersonParams::validate`.
pub fn merge_region_patches(
    base_regions: &BTreeMap<String, RegionDial>,
    patches: &BTreeMap<String, RegionDialPatch>,
    sex: PersonSex,
    anatomy: bool,
) -> Result<BTreeMap<String, RegionDial>, String> {
    if patches.is_empty() {
        let mut out = base_regions.clone();
        apply_region_guards(&mut out, sex, anatomy);
        out.retain(|_, d| !d.is_identity());
        return Ok(out);
    }

    let valid_set: BTreeSet<&str> = INDIVIDUAL_REGION_NAMES
        .iter()
        .chain(GROUP_REGION_NAMES.iter())
        .copied()
        .collect();

    for (name, p) in patches {
        if !valid_set.contains(name.as_str()) {
            let names = all_valid_region_names().join(", ");
            return Err(format!(
                "regions: unknown region {name:?}; valid regions and groups are: {names}"
            ));
        }
        for (fname, opt) in [
            ("size", p.size),
            ("width", p.width),
            ("length", p.length),
            ("depth", p.depth),
            ("girth", p.girth),
            ("fullness", p.fullness),
        ] {
            if let Some(val) = opt {
                if !val.is_finite() || val <= 0.0 {
                    return Err(format!(
                        "regions[{name:?}].{fname}: must be a finite number > 0 (got {val})"
                    ));
                }
            }
        }
        for (fname, opt) in [
            ("angle", p.angle),
            ("curve", p.curve),
            ("square", p.square),
            ("fold", p.fold),
            ("point", p.point),
            ("flare", p.flare),
        ] {
            if let Some(val) = opt {
                if !val.is_finite() {
                    return Err(format!(
                        "regions[{name:?}].{fname}: must be a finite number (got {val})"
                    ));
                }
            }
        }
        if let Some(mv) = p.move_xyz {
            if !mv.x.is_finite() || !mv.y.is_finite() || !mv.z.is_finite() {
                return Err(format!(
                    "regions[{name:?}].move: coordinates must be finite"
                ));
            }
        }
    }

    // 1. Expand group patches first (respecting chained limb distal `move` omission and
    // bilateral face group X-mirroring on right-side members).
    let mut expanded_patches: BTreeMap<String, RegionDialPatch> = BTreeMap::new();
    for (name, &p) in patches {
        if let Some(members) = group_members(name) {
            let mirror_face_x = matches!(
                name.as_str(),
                "eyes"
                    | "brows"
                    | "cheekbones"
                    | "nostrils"
                    | "mouth_corners"
                    | "ears"
                    | "ear_lobes"
                    | "ear_tips"
            );
            for &m in members {
                let is_chain_distal = (name == "arms" && m.starts_with("forearm_"))
                    || (name == "legs" && m.starts_with("shin_"));
                let mut mp = if is_chain_distal {
                    RegionDialPatch { move_xyz: None, ..p }
                } else {
                    p
                };
                if mirror_face_x && m.ends_with("_r") {
                    if let Some(mv) = mp.move_xyz {
                        mp.move_xyz = Some(Vec3::new(-mv.x, mv.y, mv.z));
                    }
                }
                expanded_patches.entry(m.to_string()).or_default().overlay(&mp);
            }
        }
    }
    // 2. Explicit individual/side patches overlay their group field-by-field.
    for (name, &p) in patches {
        if group_members(name).is_none() {
            expanded_patches.entry(name.clone()).or_default().overlay(&p);
        }
    }

    // 3. Merge field-by-field onto the base person's expanded regions.
    let mut merged = base_regions.clone();
    for (reg_name, patch) in expanded_patches {
        let entry = merged.entry(reg_name).or_default();
        patch.apply_onto(entry);
    }

    apply_region_guards(&mut merged, sex, anatomy);
    merged.retain(|_, d| !d.is_identity());
    Ok(merged)
}

fn apply_region_guards(
    regions: &mut BTreeMap<String, RegionDial>,
    sex: PersonSex,
    anatomy: bool,
) {
    if !anatomy || sex != PersonSex::Male {
        regions.remove("penis");
    }
}

/// Validate a key's scalar values and layout invariants against the base person.
pub fn validate_key_spec(
    base_sex: PersonSex,
    base_anatomy: bool,
    key_name: &str,
    lv: &mut LeverValues,
    pregnancy: f64,
    height_m: Option<f64>,
    extra_cage_moves: &[(usize, Vec3)],
    extra_surface_moves: &[(usize, Vec3)],
) -> Result<(), String> {
    crate::person::validate_age(lv.age).map_err(|e| format!("morph {key_name:?}: {e}"))?;
    if !pregnancy.is_finite() || !(0.0..=1.0).contains(&pregnancy) {
        return Err(format!(
            "morph {key_name:?}: pregnancy must be finite and in 0..1"
        ));
    }
    if pregnancy > 0.0 && base_sex.is_male() {
        return Err(format!(
            "morph {key_name:?}: pregnancy requires a female adult (age >= 18)"
        ));
    }
    if !base_anatomy || base_sex != PersonSex::Male {
        lv.penis = 0.5;
    }
    for (label, v) in [
        ("weight", lv.weight),
        ("muscle", lv.muscle),
        ("height", lv.height),
        ("head", lv.head),
        ("frame", lv.frame),
        ("bust", lv.bust),
        ("firmness", lv.firmness),
        ("penis", lv.penis),
        ("hips", lv.hips),
        ("legs", lv.legs),
        ("hunch", lv.hunch),
    ] {
        validate_finite(&format!("morph {key_name:?}.{label}"), v)?;
    }
    if let Some(hm) = height_m {
        validate_finite(&format!("morph {key_name:?}.height"), hm)?;
        if hm < 0.0 {
            return Err(format!("morph {key_name:?}: height {hm} must be >= 0"));
        }
    }
    for (i, d) in extra_cage_moves {
        validate_finite(&format!("morph {key_name:?}.cage_moves[{i}].x"), d.x)?;
        validate_finite(&format!("morph {key_name:?}.cage_moves[{i}].y"), d.y)?;
        validate_finite(&format!("morph {key_name:?}.cage_moves[{i}].z"), d.z)?;
    }
    for (i, d) in extra_surface_moves {
        validate_finite(&format!("morph {key_name:?}.surface_moves[{i}].x"), d.x)?;
        validate_finite(&format!("morph {key_name:?}.surface_moves[{i}].y"), d.y)?;
        validate_finite(&format!("morph {key_name:?}.surface_moves[{i}].z"), d.z)?;
    }
    Ok(())
}

/// Linearly interpolate two `BustShape` values field-by-field.
pub fn lerp_bust_shape(a: &BustShape, b: &BustShape, t: f64) -> BustShape {
    let l = |x: f64, y: f64| x + (y - x) * t;
    BustShape {
        projection: l(a.projection, b.projection),
        upper: l(a.upper, b.upper),
        lower: l(a.lower, b.lower),
        height: l(a.height, b.height),
        spacing: l(a.spacing, b.spacing),
        outward: l(a.outward, b.outward),
        size: l(a.size, b.size),
        lift_m: l(a.lift_m, b.lift_m),
        turn_deg: l(a.turn_deg, b.turn_deg),
    }
}

/// Linearly interpolate two `LeverValues` including both sides' `BustShape`.
pub fn lerp_levers_full(a: &LeverValues, b: &LeverValues, t: f64) -> LeverValues {
    let l = |x: f64, y: f64| x + (y - x) * t;
    LeverValues {
        bust_shape: [
            lerp_bust_shape(&a.bust_shape[0], &b.bust_shape[0], t),
            lerp_bust_shape(&a.bust_shape[1], &b.bust_shape[1], t),
        ],
        age: l(a.age, b.age),
        weight: l(a.weight, b.weight),
        muscle: l(a.muscle, b.muscle),
        height: l(a.height, b.height),
        head: l(a.head, b.head),
        frame: l(a.frame, b.frame),
        bust: l(a.bust, b.bust),
        firmness: l(a.firmness, b.firmness),
        penis: l(a.penis, b.penis),
        hips: l(a.hips, b.hips),
        legs: l(a.legs, b.legs),
        hunch: l(a.hunch, b.hunch),
    }
}

/// Linearly interpolate two expanded region dial maps field-by-field (missing regions default to
/// `RegionDial::default()`).
pub fn lerp_regions(
    a: &BTreeMap<String, RegionDial>,
    b: &BTreeMap<String, RegionDial>,
    t: f64,
) -> BTreeMap<String, RegionDial> {
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for k in a.keys() {
        keys.insert(k.as_str());
    }
    for k in b.keys() {
        keys.insert(k.as_str());
    }
    let l = |x: f64, y: f64| x + (y - x) * t;
    let mut out = BTreeMap::new();
    for k in keys {
        let da = a.get(k).copied().unwrap_or_default();
        let db = b.get(k).copied().unwrap_or_default();
        let d = RegionDial {
            size: l(da.size, db.size),
            width: l(da.width, db.width),
            length: l(da.length, db.length),
            depth: l(da.depth, db.depth),
            girth: l(da.girth, db.girth),
            move_xyz: da.move_xyz.add(db.move_xyz.sub(da.move_xyz).scale(t)),
            angle: l(da.angle, db.angle),
            curve: l(da.curve, db.curve),
            square: l(da.square, db.square),
            fold: l(da.fold, db.fold),
            point: l(da.point, db.point),
            flare: l(da.flare, db.flare),
            fullness: l(da.fullness, db.fullness),
            specified_mask: da.specified_mask | db.specified_mask,
        };
        if !d.is_identity() {
            out.insert(k.to_string(), d);
        }
    }
    out
}

/// Combine base point moves with scaled extra point moves (`base + scale * extra`),
/// returning deterministic index-sorted moves.
pub fn combine_point_moves(
    base: &[(usize, Vec3)],
    extra: &[(usize, Vec3)],
    extra_scale: f64,
) -> Vec<(usize, Vec3)> {
    if extra.is_empty() || extra_scale.abs() <= 1e-15 {
        return base.to_vec();
    }
    let mut acc: BTreeMap<usize, Vec3> = BTreeMap::new();
    for &(i, d) in base {
        let e = acc.entry(i).or_insert(Vec3::ZERO);
        *e = e.add(d);
    }
    for &(i, d) in extra {
        let e = acc.entry(i).or_insert(Vec3::ZERO);
        *e = e.add(d.scale(extra_scale));
    }
    acc.into_iter().collect()
}

/// True when `a` and `b` are identical for the pre-region cage stage (everything up to
/// `apply_region_dials`: excludes `penis`, which applies after regions, and `bust_shape`,
/// which applies after subdivision in `drape_bust`).
pub fn levers_match_pre_region_stage(a: &LeverValues, b: &LeverValues) -> bool {
    const EPS: f64 = 1e-12;
    (a.age - b.age).abs() <= EPS
        && (a.weight - b.weight).abs() <= EPS
        && (a.muscle - b.muscle).abs() <= EPS
        && (a.height - b.height).abs() <= EPS
        && (a.head - b.head).abs() <= EPS
        && (a.frame - b.frame).abs() <= EPS
        && (a.bust - b.bust).abs() <= EPS
        && (a.firmness - b.firmness).abs() <= EPS
        && (a.hips - b.hips).abs() <= EPS
        && (a.legs - b.legs).abs() <= EPS
        && (a.hunch - b.hunch).abs() <= EPS
}

/// True when two `BustShape` pairs match within `1e-12`.
pub fn bust_shapes_match(a: &[BustShape; 2], b: &[BustShape; 2]) -> bool {
    const EPS: f64 = 1e-12;
    for s in 0..2 {
        let x = &a[s];
        let y = &b[s];
        if (x.projection - y.projection).abs() > EPS
            || (x.upper - y.upper).abs() > EPS
            || (x.lower - y.lower).abs() > EPS
            || (x.height - y.height).abs() > EPS
            || (x.spacing - y.spacing).abs() > EPS
            || (x.outward - y.outward).abs() > EPS
            || (x.size - y.size).abs() > EPS
            || (x.lift_m - y.lift_m).abs() > EPS
            || (x.turn_deg - y.turn_deg).abs() > EPS
        {
            return false;
        }
    }
    true
}

/// True when two expanded region maps are identical within `1e-12`.
pub fn regions_match(
    a: &BTreeMap<String, RegionDial>,
    b: &BTreeMap<String, RegionDial>,
) -> bool {
    if a.len() != b.len() {
        return false;
    }
    const EPS: f64 = 1e-12;
    for (k, da) in a {
        let Some(db) = b.get(k) else {
            return false;
        };
        if (da.size - db.size).abs() > EPS
            || (da.width - db.width).abs() > EPS
            || (da.length - db.length).abs() > EPS
            || (da.depth - db.depth).abs() > EPS
            || (da.girth - db.girth).abs() > EPS
            || (da.move_xyz.x - db.move_xyz.x).abs() > EPS
            || (da.move_xyz.y - db.move_xyz.y).abs() > EPS
            || (da.move_xyz.z - db.move_xyz.z).abs() > EPS
            || (da.angle - db.angle).abs() > EPS
            || (da.curve - db.curve).abs() > EPS
            || (da.square - db.square).abs() > EPS
            || (da.fold - db.fold).abs() > EPS
            || (da.point - db.point).abs() > EPS
            || (da.flare - db.flare).abs() > EPS
            || (da.fullness - db.fullness).abs() > EPS
        {
            return false;
        }
    }
    true
}

/// True when two expanded region maps match everywhere except possibly `breast_l` / `breast_r`.
pub fn non_breast_regions_match(
    a: &BTreeMap<String, RegionDial>,
    b: &BTreeMap<String, RegionDial>,
) -> bool {
    let mut a_nb = a.clone();
    a_nb.remove("breast_l");
    a_nb.remove("breast_r");
    let mut b_nb = b.clone();
    b_nb.remove("breast_l");
    b_nb.remove("breast_r");
    regions_match(&a_nb, &b_nb)
}

// =========================================================================
// Slice 68 Item 3: Surface mirror map, symmetric region-delta symmetrization,
// and per-key mirror asymmetry measurement (`asymmetry_mm`).
// =========================================================================

/// Exact involutionary mirror map over the 1,621 base body cage vertices, built once on the
/// symmetric raw base cage (`male.base_verts`).
///
/// Only genuine mutual L/R mirror pairs (`j != i` within 10 mm) and genuine midline vertices
/// (`j == i` with `|x| <= 2 mm`) are paired; non-mutual or off-midline self-nearest vertices
/// stay `None` so symmetrization never clamps an off-midline eye/head vertex to `dx = 0`.
pub fn cached_cage_mirror_map(data: &PersonBodyData) -> &'static [Option<usize>] {
    static CAGE_MIRROR: OnceLock<Vec<Option<usize>>> = OnceLock::new();
    CAGE_MIRROR.get_or_init(|| {
        let verts = &data.male.base_verts;
        let n = verts.len();
        let mut nearest = vec![(0usize, f64::INFINITY); n];
        for i in 0..n {
            let p = verts[i];
            let mir = Vec3::new(-p.x, p.y, p.z);
            let mut best_j = i;
            let mut best_d2 = f64::INFINITY;
            for (j, &q) in verts.iter().enumerate() {
                let d2 = q.sub(mir).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_j = j;
                }
            }
            nearest[i] = (best_j, best_d2);
        }
        // Guarantee strict involution (`mirror[mirror[i]] == i`) on genuine pairs/midline only.
        let mut out = vec![None; n];
        for i in 0..n {
            let (j, d2) = nearest[i];
            if nearest[j].0 != i {
                continue;
            }
            if j == i {
                if verts[i].x.abs() <= 0.002 {
                    out[i] = Some(i);
                }
            } else if d2 <= 0.010 * 0.010 {
                out[i] = Some(j);
            }
        }
        out
    })
}

/// Propagate a cage-level mirror map through one Catmull-Clark subdivision step
/// (`old` -> `edges` -> `faces`), preserving exact topological mirror involutions.
pub fn propagate_mirror_step(
    prev: &[Option<usize>],
    nv_in: usize,
    edges: &[(usize, usize)],
    faces_in: &[Vec<usize>],
) -> Vec<Option<usize>> {
    let ne = edges.len();
    let nf = faces_in.len();
    let mut next = vec![None; nv_in + ne + nf];

    // 1. Old vertices
    for v in 0..nv_in.min(prev.len()) {
        next[v] = prev[v];
    }

    // 2. Edge midpoints
    let mut edge_lookup: HashMap<(usize, usize), usize> = HashMap::with_capacity(ne * 2);
    for (ei, &(a, b)) in edges.iter().enumerate() {
        let key = if a < b { (a, b) } else { (b, a) };
        edge_lookup.insert(key, ei);
    }
    for (ei, &(a, b)) in edges.iter().enumerate() {
        if let (Some(ma), Some(mb)) = (prev[a], prev[b]) {
            let mkey = if ma < mb { (ma, mb) } else { (mb, ma) };
            if let Some(&mei) = edge_lookup.get(&mkey) {
                next[nv_in + ei] = Some(nv_in + mei);
            }
        }
    }

    // 3. Face centers
    let mut face_lookup: HashMap<Vec<usize>, usize> = HashMap::with_capacity(nf * 2);
    for (fi, f) in faces_in.iter().enumerate() {
        let mut sorted = f.clone();
        sorted.sort_unstable();
        face_lookup.insert(sorted, fi);
    }
    for (fi, f) in faces_in.iter().enumerate() {
        let mut mapped = Vec::with_capacity(f.len());
        let mut ok = true;
        for &v in f {
            if let Some(mv) = prev[v] {
                mapped.push(mv);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            mapped.sort_unstable();
            if let Some(&mfi) = face_lookup.get(&mapped) {
                next[nv_in + ne + fi] = Some(nv_in + ne + mfi);
            }
        }
    }

    // Enforce strict involution.
    for i in 0..next.len() {
        if let Some(j) = next[i] {
            if next.get(j).copied().flatten() != Some(i) {
                next[i] = None;
            }
        }
    }
    next
}

/// Build the initial cage mirror map for a `(cage_nv, base_cage_verts)` topology:
/// shared body cage points `0..1621` use `cached_cage_mirror_map`, while any anatomy patch
/// points `1621..cage_nv` pair by mutual nearest X-mirror within 5 mm on the symmetric base cage.
pub fn build_cage_mirror_for_topology(
    data: &PersonBodyData,
    base_cage_verts: &[Vec3],
) -> Vec<Option<usize>> {
    let base_map = cached_cage_mirror_map(data);
    let ht = crate::person_head::head_topo();
    let n = base_cage_verts.len();
    let mut out = vec![None; n];
    let mut need_match: Vec<usize> = Vec::new();
    for i in 0..n {
        if i < base_map.len() && !ht.replaced_orig_verts.contains(&i) {
            out[i] = base_map[i];
        } else {
            need_match.push(i);
        }
    }
    if !need_match.is_empty() {
        let mut nearest = vec![None; need_match.len()];
        for (ii, &i) in need_match.iter().enumerate() {
            let p = base_cage_verts[i];
            let mir = Vec3::new(-p.x, p.y, p.z);
            let mut best_j = ii;
            let mut best_d2 = f64::INFINITY;
            for (jj, &j) in need_match.iter().enumerate() {
                let d2 = base_cage_verts[j].sub(mir).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_j = jj;
                }
            }
            if best_d2 <= 0.005 * 0.005 {
                nearest[ii] = Some(best_j);
            }
        }
        for (ii, &i) in need_match.iter().enumerate() {
            if let Some(jj) = nearest[ii] {
                if nearest[jj] == Some(ii) {
                    out[i] = Some(need_match[jj]);
                }
            }
        }
    }
    out
}

/// True when an expanded region map is bilaterally symmetric (every midline region has zero
/// X-move, and every left/right pair has matching scales, Y/Z moves, and mirrored X moves).
pub fn regions_are_bilaterally_symmetric(regions: &BTreeMap<String, RegionDial>) -> bool {
    const EPS: f64 = 1e-12;
    let same_sym = |l: &RegionDial, r: &RegionDial| -> bool {
        (l.size - r.size).abs() <= EPS
            && (l.width - r.width).abs() <= EPS
            && (l.length - r.length).abs() <= EPS
            && (l.depth - r.depth).abs() <= EPS
            && (l.girth - r.girth).abs() <= EPS
            && (l.move_xyz.x + r.move_xyz.x).abs() <= EPS
            && (l.move_xyz.y - r.move_xyz.y).abs() <= EPS
            && (l.move_xyz.z - r.move_xyz.z).abs() <= EPS
            && (l.angle - r.angle).abs() <= EPS
            && (l.curve - r.curve).abs() <= EPS
            && (l.square - r.square).abs() <= EPS
            && (l.fold - r.fold).abs() <= EPS
            && (l.point - r.point).abs() <= EPS
            && (l.flare - r.flare).abs() <= EPS
            && (l.fullness - r.fullness).abs() <= EPS
    };
    for (name, d) in regions {
        if let Some(stem) = name.strip_suffix("_l") {
            let rname = format!("{stem}_r");
            let rd = regions.get(&rname).copied().unwrap_or_default();
            if !same_sym(d, &rd) {
                return false;
            }
        } else if let Some(stem) = name.strip_suffix("_r") {
            let lname = format!("{stem}_l");
            let ld = regions.get(&lname).copied().unwrap_or_default();
            if !same_sym(&ld, d) {
                return false;
            }
        } else if d.move_xyz.x.abs() > EPS {
            return false;
        }
    }
    true
}

/// When `regions` is bilaterally symmetric, average the cage vertex & joint displacements
/// produced by `apply_region_dials` across each mirror pair so slight left/right label or
/// base-mesh asymmetries (e.g. `ear_l`/`ear_r` border vertices) never
/// leak into symmetric group dials (`ears`, `hands`, `feet`, `nose`, `jaw`, etc.).
pub fn symmetrize_symmetric_region_deltas(
    pre_verts: &[Vec3],
    verts: &mut [Vec3],
    pre_joints: &[Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    regions: &BTreeMap<String, RegionDial>,
) {
    if regions.is_empty() || !regions_are_bilaterally_symmetric(regions) {
        return;
    }
    let cmap = cached_cage_mirror_map(data);
    let n = verts.len().min(pre_verts.len()).min(cmap.len());
    let post_orig = verts.to_vec();
    let disp: Vec<Vec3> = (0..n).map(|i| post_orig[i].sub(pre_verts[i])).collect();
    for i in 0..n {
        let Some(j) = cmap[i] else {
            continue;
        };
        if j >= n {
            continue;
        }
        let di = disp[i];
        let dj = disp[j];
        if di.length_sq() <= 1e-24 && dj.length_sq() <= 1e-24 {
            continue;
        }
        if i == j {
            verts[i] = pre_verts[i].add(Vec3::new(0.0, di.y, di.z));
        } else {
            let dj_mir = Vec3::new(-dj.x, dj.y, dj.z);
            let avg = di.add(dj_mir).scale(0.5);
            verts[i] = pre_verts[i].add(avg);
        }
    }

    // Orientation guard: never allow symmetrization to turn or sharply twist a body cage triangle
    // relative to `apply_region_dials`'s verified anti-inversion output (important for extreme
    // beyond-human dials like `nose size=2.0` or `ears size=3.0` under Catmull-Clark subdivision).
    let tri_unit_norm = |vs: &[Vec3], a: usize, b: usize, c: usize| -> Option<Vec3> {
        let cr = vs[b].sub(vs[a]).cross(vs[c].sub(vs[a]));
        let l = cr.length();
        if l > 1e-18 {
            Some(cr.scale(1.0 / l))
        } else {
            None
        }
    };
    let mut revert = vec![false; n];
    for f in &data.faces[..data.n_body_faces] {
        if f.len() < 3 || f.iter().any(|&vi| vi >= n) {
            continue;
        }
        let tri_pairs: &[(usize, usize, usize)] = if f.len() == 4 {
            &[(f[0], f[1], f[2]), (f[0], f[2], f[3])]
        } else {
            &[(f[0], f[1], f[2])]
        };
        let mut flipped = false;
        for &(a, b, c) in tri_pairs {
            let Some(n_pre) = tri_unit_norm(pre_verts, a, b, c) else {
                continue;
            };
            let Some(n_post) = tri_unit_norm(&post_orig, a, b, c) else {
                continue;
            };
            let Some(n_cand) = tri_unit_norm(verts, a, b, c) else {
                flipped = true;
                break;
            };
            let d_post = n_post.dot(n_pre);
            let d_cand = n_cand.dot(n_pre);
            let tight_margin = if d_post < 0.6 { 0.01 } else { 0.05 };
            if d_post > 0.0 && d_cand < (d_post - tight_margin).max(0.25) {
                flipped = true;
                break;
            }
        }
        if flipped {
            for &vi in f {
                revert[vi] = true;
                if let Some(mj) = cmap[vi] {
                    if mj < n {
                        revert[mj] = true;
                    }
                }
            }
        }
    }
    // Expand revert by 1 ring so a reverted crease face never pinches its immediate neighbor under Catmull-Clark.
    if revert.iter().any(|&r| r) {
        let orig_rev = revert.clone();
        for f in &data.faces[..data.n_body_faces] {
            if f.iter().any(|&vi| vi < n && orig_rev[vi]) {
                for &vi in f {
                    if vi < n {
                        revert[vi] = true;
                        if let Some(mj) = cmap[vi] {
                            if mj < n {
                                revert[mj] = true;
                            }
                        }
                    }
                }
            }
        }
    }
    for i in 0..n {
        if revert[i] {
            verts[i] = post_orig[i];
        }
    }

    // Symmetrize joint deltas for mirrored left/right joint pairs (`l-*` <-> `r-*`).
    let nj = joints.len().min(pre_joints.len()).min(data.joint_names.len());
    let jdisp: Vec<Vec3> = (0..nj).map(|i| joints[i].sub(pre_joints[i])).collect();
    for i in 0..nj {
        let jn = &data.joint_names[i];
        if let Some(rest) = jn.strip_prefix("l-") {
            if let Some(&ri) = data.joint_index.get(&format!("r-{rest}")) {
                if ri < nj {
                    let dl = jdisp[i];
                    let dr = jdisp[ri];
                    if dl.length_sq() > 1e-24 || dr.length_sq() > 1e-24 {
                        let dr_mir = Vec3::new(-dr.x, dr.y, dr.z);
                        let avg_l = dl.add(dr_mir).scale(0.5);
                        let avg_r = Vec3::new(-avg_l.x, avg_l.y, avg_l.z);
                        joints[i] = pre_joints[i].add(avg_l);
                        joints[ri] = pre_joints[ri].add(avg_r);
                    }
                }
            }
        } else if !jn.starts_with("r-") && jdisp[i].length_sq() > 1e-24 {
            joints[i] = pre_joints[i].add(Vec3::new(0.0, jdisp[i].y, jdisp[i].z));
        }
    }
}

/// Compute `asymmetry_mm` for a body shape key: the largest Euclidean gap (in mm) between
/// a surface point's move `d[i] = key[i] - base[i]` and its mirror partner's mirrored move
/// `(-d[j].x, d[j].y, d[j].z)` across every paired point in `mirror_map`.
pub fn compute_key_asymmetry_mm(
    base_sv: &[Vec3],
    key_sv: &[Vec3],
    mirror_map: &[Option<usize>],
) -> f64 {
    let n = base_sv.len().min(key_sv.len()).min(mirror_map.len());
    let mut worst_m = 0.0_f64;
    for i in 0..n {
        let Some(j) = mirror_map[i] else {
            continue;
        };
        if j >= n {
            continue;
        }
        let di = key_sv[i].sub(base_sv[i]);
        let dj = key_sv[j].sub(base_sv[j]);
        let dj_mir = Vec3::new(-dj.x, dj.y, dj.z);
        let gap = di.sub(dj_mir).length();
        if gap > worst_m {
            worst_m = gap;
        }
    }
    round4(worst_m * 1000.0)
}

// =========================================================================
// Slice 68 Item 4: Per-key rig bone head offsets (`extras.joint_offsets`
// and `max_joint_offset_mm`).
// =========================================================================

/// Threshold (metres) below which a bone head offset is omitted from `extras.joint_offsets` (0.05 mm).
pub const JOINT_OFFSET_DROP_M: f64 = 5e-5;

/// Exact Rust mirror of `python/meshwright/_person.py::_align_hinge`.
fn align_hinge(top: Vec3, mid: Vec3, end: Vec3, fold_dir: Vec3, min_bend_m: f64) -> Vec3 {
    let ax = end.sub(top);
    let l2 = ax.length_sq();
    if l2 < 1e-12 {
        return mid;
    }
    let rel = mid.sub(top);
    let t = rel.dot(ax) / l2;
    let on_line = top.add(ax.scale(t));
    let fd_dot = fold_dir.dot(ax) / l2;
    let f = fold_dir.sub(ax.scale(fd_dot));
    let fl = f.length();
    if fl < 1e-12 {
        return mid;
    }
    let fu = f.scale(1.0 / fl);
    let bend = mid.sub(on_line).dot(fu).max(min_bend_m);
    on_line.add(fu.scale(bend))
}

/// Exact Rust mirror of `python/meshwright/_rig.py::_ensure_bend`.
fn ensure_bend(top: Vec3, mid: Vec3, end: Vec3, fold_dir: Vec3) -> Vec3 {
    let seg = end.sub(top);
    let span = seg.length();
    if span < 1e-12 {
        return mid;
    }
    let axis = seg.scale(1.0 / span);
    let rel = mid.sub(top);
    let off = rel.sub(axis.scale(rel.dot(axis)));
    let f_raw = fold_dir.sub(axis.scale(fold_dir.dot(axis)));
    let fl = f_raw.length();
    if fl < 1e-12 {
        return mid;
    }
    let f = f_raw.scale(1.0 / fl);
    let along = off.dot(f);
    let want = 3.0_f64.to_radians().tan() * 0.5 * span;
    if along < want {
        mid.add(f.scale(want - along))
    } else {
        mid
    }
}

/// Map a person's named cage/surface joints (`pelvis`, `neck`, `head`, `l-shoulder`, ...,
/// `l-finger-1-1`, `genital-0`, `breast-l-0`, etc.) to exported rig bone world head positions,
/// matching `mw.rig.humanoid(...)` exactly.
pub fn rig_bone_heads_from_joints(joints: &HashMap<String, Vec3>) -> HashMap<String, Vec3> {
    let mut out: HashMap<String, Vec3> = HashMap::with_capacity(64);
    let get = |name: &str| -> Option<Vec3> { joints.get(name).copied() };

    out.insert("Root".to_string(), Vec3::ZERO);

    if let (Some(h), Some(n), Some(t)) = (get("pelvis"), get("neck"), get("head")) {
        let l = n.sub(h);
        let head_base = n.add(t.sub(n).scale(0.33));
        out.insert("Hips".to_string(), h);
        out.insert("Spine".to_string(), h.add(l.scale(0.12)));
        out.insert("Chest".to_string(), h.add(l.scale(0.40)));
        out.insert("UpperChest".to_string(), h.add(l.scale(0.66)));
        out.insert("Neck".to_string(), n);
        out.insert("Head".to_string(), head_base);

        let bend_k = (t.y / 1.65).clamp(0.35, 1.0);
        for (sname, side) in [("Left", "l"), ("Right", "r")] {
            if let (Some(s), Some(e0), Some(w)) = (
                get(&format!("{side}-shoulder")),
                get(&format!("{side}-elbow")),
                get(&format!("{side}-hand")),
            ) {
                let e_a = align_hinge(s, e0, w, Vec3::new(0.0, 0.0, -1.0), 0.020 * bend_k);
                let e = ensure_bend(s, e_a, w, Vec3::new(0.0, 0.0, -1.0));
                let clav = Vec3::new(0.18 * s.x, s.y, s.z);
                out.insert(format!("{sname}Shoulder"), clav);
                out.insert(format!("{sname}UpperArm"), s);
                out.insert(format!("{sname}LowerArm"), e);
                out.insert(format!("{sname}Hand"), w);
            }
            for (fi, digit) in ["Thumb", "Index", "Middle", "Ring", "Little"]
                .iter()
                .enumerate()
            {
                let fnum = fi + 1;
                let suffixes: [&str; 3] = if fnum == 1 {
                    ["Metacarpal", "Proximal", "Distal"]
                } else {
                    ["Proximal", "Intermediate", "Distal"]
                };
                for (k, sfx) in suffixes.iter().enumerate() {
                    if let Some(p) = get(&format!("{side}-finger-{fnum}-{}", k + 1)) {
                        out.insert(format!("{sname}{digit}{sfx}"), p);
                    }
                }
            }
            if let (Some(hj), Some(k0), Some(a), Some(o)) = (
                get(&format!("{side}-upper-leg")),
                get(&format!("{side}-knee")),
                get(&format!("{side}-ankle")),
                get(&format!("{side}-foot-1")),
            ) {
                let k_a = align_hinge(hj, k0, a, Vec3::new(0.0, 0.0, 1.0), 0.022 * bend_k);
                let k = ensure_bend(hj, k_a, a, Vec3::new(0.0, 0.0, 1.0));
                let ball = Vec3::new(
                    a.x + 0.75 * (o.x - a.x),
                    o.y.max(0.012 * t.y),
                    a.z + 0.72 * (o.z - a.z),
                );
                out.insert(format!("{sname}UpperLeg"), hj);
                out.insert(format!("{sname}LowerLeg"), k);
                out.insert(format!("{sname}Foot"), a);
                out.insert(format!("{sname}Toes"), ball);
            }
        }
    }

    // Slice 71 (F1): face bones (`LeftEye`, `RightEye`, `Jaw`) under `Head`.
    if let Some(p) = get("l-eye") {
        out.insert("LeftEye".to_string(), p);
    }
    if let Some(p) = get("r-eye") {
        out.insert("RightEye".to_string(), p);
    }
    if let Some(p) = get("jaw-pivot") {
        out.insert("Jaw".to_string(), p);
    }

    // Optional genital spring-swing chain (`Penis1..3`).
    for k in 0..3 {
        if let Some(p) = get(&format!("genital-{k}")) {
            out.insert(format!("Penis{}", k + 1), p);
        }
    }
    // Optional draped breast sway bones (`LeftBreast`, `RightBreast`).
    for (sname, side) in [("Left", "l"), ("Right", "r")] {
        if let Some(p) = get(&format!("breast-{side}-0")) {
            out.insert(format!("{sname}Breast"), p);
        }
    }

    out
}

/// Compute per-bone parent-space head offsets (metres) for one key at weight 1, mapped to `skel`'s
/// exported bone names. Leaves out bones moving `< 0.05 mm`. Returns `(offsets, max_offset_mm)`.
pub fn compute_key_joint_offsets(
    base_joints: &HashMap<String, Vec3>,
    key_joints: &HashMap<String, Vec3>,
    skel: &crate::rig::Skeleton,
) -> (BTreeMap<String, [f64; 3]>, f64) {
    let base_heads = rig_bone_heads_from_joints(base_joints);
    let key_heads = rig_bone_heads_from_joints(key_joints);
    let nb = skel.bones.len();

    let mut world_deltas = vec![Vec3::ZERO; nb];
    for (bi, bone) in skel.bones.iter().enumerate() {
        if let (Some(&bh), Some(&kh)) = (base_heads.get(&bone.name), key_heads.get(&bone.name)) {
            world_deltas[bi] = kh.sub(bh);
        }
    }

    let mut out: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    let mut max_off_m = 0.0_f64;
    for (bi, bone) in skel.bones.iter().enumerate() {
        let parent_dw = skel.parent_indices[bi]
            .map(|p| world_deltas[p])
            .unwrap_or(Vec3::ZERO);
        let dp = world_deltas[bi].sub(parent_dw);
        let len = dp.length();
        if len >= JOINT_OFFSET_DROP_M {
            if len > max_off_m {
                max_off_m = len;
            }
            out.insert(bone.name.clone(), [dp.x, dp.y, dp.z]);
        }
    }
    (out, round4(max_off_m * 1000.0))
}
