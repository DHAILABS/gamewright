//! PyO3 bindings for `mw.person` (slice 61).

use std::collections::{BTreeMap, HashMap};

use meshwright_core::math::Vec3;
use meshwright_core::person::{
    bind_follow_skin_group_with_options, bind_follow_skin_part_with_options,
    finish_person_part_with_keys_and_expressions, person_anchors_for_asset,
    person_moved_by_anatomy_for_asset, prepare_person, PersonDetail, PersonParams, PersonPlan,
    PersonSex, PointAnchor,
};
use meshwright_core::person_keys::{PersonKeySpec, RegionDialPatch};
use meshwright_core::person_rules::{
    BustShape, LeverValues, RegionDial, FIELD_ANGLE, FIELD_CURVE, FIELD_DEPTH, FIELD_FLARE,
    FIELD_FOLD, FIELD_FULLNESS, FIELD_GIRTH, FIELD_LENGTH, FIELD_MOVE, FIELD_POINT, FIELD_SIZE,
    FIELD_SQUARE, FIELD_WIDTH,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};

use crate::rig_py::PySkeleton;
use crate::{extract_color_and_material, PyAsset, PyGroup, PyPart, PyPoint};

fn anchors_to_py_list<'py>(
    py: Python<'py>,
    anchors: &[PointAnchor],
) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for a in anchors {
        let d = PyDict::new(py);
        d.set_item("point", a.point)?;
        d.set_item("body_point", a.body_point)?;
        d.set_item("nearest_body_point", a.nearest_body_point)?;
        d.set_item("distance_mm", a.distance_mm)?;
        d.set_item(
            "body_points",
            [a.body_points[0], a.body_points[1], a.body_points[2]],
        )?;
        d.set_item("weights", [a.weights[0], a.weights[1], a.weights[2]])?;
        d.set_item("offset", [a.offset[0], a.offset[1], a.offset[2]])?;
        list.append(d)?;
    }
    Ok(list)
}

pub(crate) fn extract_point_moves(
    obj: Option<&Bound<'_, PyAny>>,
    label: &str,
) -> PyResult<Vec<(usize, Vec3)>> {
    let Some(any) = obj else {
        return Ok(Vec::new());
    };
    if any.is_none() {
        return Ok(Vec::new());
    }
    let parse_vec = |v: &Bound<'_, PyAny>, ctx: &str| -> PyResult<Vec3> {
        if let Ok(pt) = v.extract::<PyRef<'_, PyPoint>>() {
            return Ok(pt.inner);
        }
        if let Ok((x, y, z)) = v.extract::<(f64, f64, f64)>() {
            return Ok(Vec3::new(x, y, z));
        }
        if let Ok(seq) = v.extract::<Vec<f64>>() {
            if seq.len() == 3 {
                return Ok(Vec3::new(seq[0], seq[1], seq[2]));
            }
        }
        Err(PyTypeError::new_err(format!(
            "{ctx}: expected (dx, dy, dz) tuple or Point"
        )))
    };

    let mut out = Vec::new();
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let idx_i: isize = k.extract().map_err(|_| {
                PyTypeError::new_err(format!("{label}: point index key must be int"))
            })?;
            if idx_i < 0 {
                return Err(PyValueError::new_err(format!(
                    "{label}: point index {idx_i} must be >= 0"
                )));
            }
            let dv = parse_vec(&v, &format!("{label}[{idx_i}]"))?;
            out.push((idx_i as usize, dv));
        }
        // Deterministic ordering by point index.
        out.sort_by_key(|(idx, _)| *idx);
        return Ok(out);
    }
    if let Ok(iter) = any.try_iter() {
        for (i, item_res) in iter.enumerate() {
            let item = item_res?;
            let pair: (isize, Bound<'_, PyAny>) = item.extract().map_err(|_| {
                PyTypeError::new_err(format!(
                    "{label}[{i}]: expected (index, (dx, dy, dz)) pair"
                ))
            })?;
            if pair.0 < 0 {
                return Err(PyValueError::new_err(format!(
                    "{label}[{i}]: point index {} must be >= 0",
                    pair.0
                )));
            }
            let dv = parse_vec(&pair.1, &format!("{label}[{i}]"))?;
            out.push((pair.0 as usize, dv));
        }
        return Ok(out);
    }
    Err(PyTypeError::new_err(format!(
        "{label}: expected dict {{index: (dx, dy, dz)}} or sequence of (index, (dx, dy, dz))"
    )))
}

fn extract_point_map(
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<HashMap<usize, usize>>> {
    let Some(any) = obj else {
        return Ok(None);
    };
    if any.is_none() {
        return Ok(None);
    }
    let mut map = HashMap::new();
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let gi: isize = k.extract().map_err(|_| {
                PyTypeError::new_err("point_map: garment vertex key must be int")
            })?;
            let bi: isize = v.extract().map_err(|_| {
                PyTypeError::new_err("point_map: body point index value must be int")
            })?;
            if gi < 0 || bi < 0 {
                return Err(PyValueError::new_err(
                    "point_map: indices must be >= 0",
                ));
            }
            map.insert(gi as usize, bi as usize);
        }
        return Ok(Some(map));
    }
    if any.downcast::<PyList>().is_ok() || any.downcast::<PyTuple>().is_ok() {
        let seq: Vec<isize> = any.extract().map_err(|_| {
            PyTypeError::new_err("point_map: expected list/tuple of int body point indices")
        })?;
        for (gi, bi) in seq.into_iter().enumerate() {
            if bi < 0 {
                return Err(PyValueError::new_err(format!(
                    "point_map[{gi}]: body point index {bi} must be >= 0"
                )));
            }
            map.insert(gi, bi as usize);
        }
        return Ok(Some(map));
    }
    Err(PyTypeError::new_err(
        "point_map: expected dict {garment_idx: body_point_idx} or list[int]",
    ))
}

fn extract_regions(
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<BTreeMap<String, RegionDial>> {
    let Some(any) = obj else {
        return Ok(BTreeMap::new());
    };
    if any.is_none() {
        return Ok(BTreeMap::new());
    }
    let outer = any.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err("regions: expected dict {region_name: {size/width/length/depth/move}}")
    })?;
    let mut out = BTreeMap::new();
    for (rk, rv) in outer.iter() {
        let rname: String = rk.extract().map_err(|_| {
            PyTypeError::new_err("regions: region name key must be str")
        })?;
        let inner = rv.downcast::<PyDict>().map_err(|_| {
            PyTypeError::new_err(format!(
                "regions[{rname:?}]: expected dict with keys from size, width, length, depth, move"
            ))
        })?;
        let mut dial = RegionDial::default();
        for (dk, dv) in inner.iter() {
            let dname: String = dk.extract().map_err(|_| {
                PyTypeError::new_err(format!("regions[{rname:?}]: dial key must be str"))
            })?;
            match dname.as_str() {
                "size" => { dial.size = dv.extract()?; dial.specified_mask |= FIELD_SIZE; }
                "width" => { dial.width = dv.extract()?; dial.specified_mask |= FIELD_WIDTH; }
                "length" => { dial.length = dv.extract()?; dial.specified_mask |= FIELD_LENGTH; }
                "depth" => { dial.depth = dv.extract()?; dial.specified_mask |= FIELD_DEPTH; }
                "girth" => { dial.girth = dv.extract()?; dial.specified_mask |= FIELD_GIRTH; }
                "angle" => { dial.angle = dv.extract()?; dial.specified_mask |= FIELD_ANGLE; }
                "curve" => { dial.curve = dv.extract()?; dial.specified_mask |= FIELD_CURVE; }
                "square" => { dial.square = dv.extract()?; dial.specified_mask |= FIELD_SQUARE; }
                "fold" => { dial.fold = dv.extract()?; dial.specified_mask |= FIELD_FOLD; }
                "point" => { dial.point = dv.extract()?; dial.specified_mask |= FIELD_POINT; }
                "flare" => { dial.flare = dv.extract()?; dial.specified_mask |= FIELD_FLARE; }
                "fullness" => { dial.fullness = dv.extract()?; dial.specified_mask |= FIELD_FULLNESS; }
                "move" => {
                    dial.specified_mask |= FIELD_MOVE;
                    if let Ok(pt) = dv.extract::<PyRef<'_, PyPoint>>() {
                        dial.move_xyz = pt.inner;
                    } else if let Ok((x, y, z)) = dv.extract::<(f64, f64, f64)>() {
                        dial.move_xyz = Vec3::new(x, y, z);
                    } else if let Ok(seq) = dv.extract::<Vec<f64>>() {
                        if seq.len() == 3 {
                            dial.move_xyz = Vec3::new(seq[0], seq[1], seq[2]);
                        } else {
                            return Err(PyTypeError::new_err(format!(
                                "regions[{rname:?}]['move']: expected (x, y, z) tuple or Point"
                            )));
                        }
                    } else {
                        return Err(PyTypeError::new_err(format!(
                            "regions[{rname:?}]['move']: expected (x, y, z) tuple or Point"
                        )));
                    }
                }
                other => {
                    return Err(PyValueError::new_err(format!(
                        "regions[{rname:?}]: unknown dial {other:?}; valid dials: size, width, length, depth, girth, move, angle, curve, square, fold, point, flare, fullness"
                    )));
                }
            }
        }
        out.insert(rname, dial);
    }
    Ok(out)
}

#[pyclass(name = "_PersonPlan", frozen, module = "meshwright._core")]
#[derive(Debug, Clone)]
pub struct PyPersonPlan {
    inner: PersonPlan,
}

#[pymethods]
impl PyPersonPlan {
    #[getter]
    fn joints<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, v) in &self.inner.joints {
            d.set_item(k, PyPoint::from_vec3(*v))?;
        }
        Ok(d)
    }

    #[getter]
    fn creases<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, pts) in &self.inner.creases {
            let list = PyList::new(py, pts.iter().map(|&p| PyPoint::from_vec3(p)))?;
            d.set_item(k, list)?;
        }
        Ok(d)
    }

    #[getter]
    fn stature_m(&self) -> f64 {
        self.inner.stature_m
    }

    #[getter]
    fn ground_dy(&self) -> f64 {
        self.inner.ground_dy
    }

    #[getter]
    fn height_lever(&self) -> f64 {
        self.inner.params.levers.height
    }

    #[getter]
    fn cage_points(&self) -> Vec<(f64, f64, f64)> {
        self.inner
            .cage_verts
            .iter()
            .map(|p| (p.x, p.y, p.z))
            .collect()
    }

    #[getter]
    fn cage_faces(&self) -> Vec<Vec<usize>> {
        self.inner.cage_faces.clone()
    }

    #[getter]
    fn surface_points(&self) -> Vec<(f64, f64, f64)> {
        self.inner
            .subdiv_verts
            .iter()
            .map(|p| (p.x, p.y, p.z))
            .collect()
    }

    #[getter]
    fn surface_faces(&self) -> Vec<Vec<usize>> {
        self.inner.subdiv_faces.clone()
    }

    #[getter]
    fn body_point_ids(&self) -> Vec<u32> {
        self.inner.body_point_ids.clone()
    }

    #[getter]
    fn body_point_count(&self) -> usize {
        self.inner.body_point_count
    }

    #[getter]
    fn eye_gaze_clamp(&self) -> Option<(f64, f64, f64)> {
        self.inner.face_spec.as_ref().map(|fs| {
            (
                fs.gaze_clamp_yaw_deg,
                fs.gaze_clamp_pitch_up_deg,
                fs.gaze_clamp_pitch_down_deg,
            )
        })
    }

    #[getter]
    fn crotch_anchors<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        anchors_to_py_list(py, &self.inner.crotch_anchors)
    }

    #[getter]
    fn face_landmarks<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (name, lm) in self.inner.face_landmarks() {
            let entry = PyDict::new(py);
            entry.set_item("point", PyPoint::from_vec3(lm.point))?;
            entry.set_item("body_point", lm.body_point)?;
            d.set_item(name, entry)?;
        }
        Ok(d)
    }

    #[getter]
    fn effective_hunch(&self) -> f64 {
        self.inner.params.levers.hunch
    }

    #[getter]
    fn self_check<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("open_edges", self.inner.self_check.open_edges)?;
        d.set_item("coincident", self.inner.self_check.coincident)?;
        d.set_item("total_folds", self.inner.self_check.total_folds)?;
        d.set_item("total_faces", self.inner.self_check.total_faces)?;
        Ok(d)
    }

    #[getter]
    fn stretch<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("edges", self.inner.stretch.edges)?;
        d.set_item("faults", self.inner.stretch.faults)?;
        d.set_item("worst_ratio", self.inner.stretch.worst_ratio)?;
        d.set_item("worst_part", &self.inner.stretch.worst_part)?;
        d.set_item("worst_region", &self.inner.stretch.worst_region)?;
        d.set_item("worst_height_m", self.inner.stretch.worst_height_m)?;
        Ok(d)
    }

    #[getter]
    fn beyond_human<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let list = PyList::empty(py);
        for b in &self.inner.beyond_human {
            let d = PyDict::new(py);
            d.set_item("dial", &b.dial)?;
            d.set_item("value", b.value)?;
            d.set_item("range", &b.range)?;
            list.append(d)?;
        }
        Ok(list)
    }

    #[getter]
    fn anatomy(&self) -> bool {
        self.inner.params.anatomy
    }

    #[getter]
    fn anatomy_default(&self) -> &str {
        &self.inner.params.anatomy_default
    }

    #[getter]
    fn advice(&self) -> Vec<String> {
        self.inner.advice.clone()
    }
}

/// People are adults. Every way to a body from Python passes here.
fn adult(age: f64) -> PyResult<()> {
    if age >= 18.0 {
        return Ok(());
    }
    Err(PyValueError::new_err(format!(
        "person: people are adults, age 18 or more (got {age})"
    )))
}

#[allow(clippy::too_many_arguments)]
#[pyfunction]
#[pyo3(signature = (
    sex,
    *,
    age=25.0,
    height_m=None,
    height_lever=0.5,
    weight=0.5,
    muscle=0.5,
    frame=0.0,
    hips=0.0,
    legs=0.0,
    head=0.0,
    bust=0.5,
    firmness=0.5,
    bust_shape=None,
    penis=0.5,
    areola_size=None,
    nipple_size=None,
    nipple_projection=None,
    nipple_ratio=None,
    areola_color=None,
    nipple_color=None,
    hunch=None,
    pregnancy=0.0,
    anatomy=false,
    anatomy_default="off",
    gravity=true,
    detail="medium",
    color=None,
    material=None,
    name="person",
    cage_moves=None,
    surface_moves=None,
    regions=None,
    advice=None
))]
fn _person_plan(
    sex: &str,
    age: f64,
    height_m: Option<f64>,
    height_lever: f64,
    weight: f64,
    muscle: f64,
    frame: f64,
    hips: f64,
    legs: f64,
    head: f64,
    bust: f64,
    firmness: f64,
    bust_shape: Option<Vec<Vec<f64>>>,
    penis: f64,
    areola_size: Option<f64>,
    nipple_size: Option<f64>,
    nipple_projection: Option<f64>,
    nipple_ratio: Option<f64>,
    areola_color: Option<&Bound<'_, PyAny>>,
    nipple_color: Option<&Bound<'_, PyAny>>,
    hunch: Option<f64>,
    pregnancy: f64,
    anatomy: bool,
    anatomy_default: &str,
    gravity: bool,
    detail: &str,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: &str,
    cage_moves: Option<&Bound<'_, PyAny>>,
    surface_moves: Option<&Bound<'_, PyAny>>,
    regions: Option<&Bound<'_, PyAny>>,
    advice: Option<Vec<String>>,
) -> PyResult<PyPersonPlan> {
    adult(age)?;
    let sex_v = PersonSex::parse(sex).map_err(PyValueError::new_err)?;
    let detail_v = PersonDetail::parse(detail).map_err(PyValueError::new_err)?;
    let (col, mat) = extract_color_and_material(color, material)?;
    let a_col = if let Some(ac) = areola_color.filter(|o| !o.is_none()) {
        Some(extract_color_and_material(Some(ac), None)?.0)
    } else {
        None
    };
    let n_col = if let Some(nc) = nipple_color.filter(|o| !o.is_none()) {
        Some(extract_color_and_material(Some(nc), None)?.0)
    } else {
        None
    };
    let c_moves = extract_point_moves(cage_moves, "cage_moves")?;
    let s_moves = extract_point_moves(surface_moves, "surface_moves")?;
    let reg_map = extract_regions(regions)?;
    let auto_age = hunch.is_none();
    // Stage 4f: per side (left, right) the six shape dials, then size, lift (m), turn (deg).
    let mut shape = [meshwright_core::person_rules::BustShape::default(); 2];
    if let Some(rows) = bust_shape {
        if rows.len() != 2 || rows.iter().any(|r| r.len() != 9 || r.iter().any(|v| !v.is_finite())) {
            return Err(PyValueError::new_err("person: bust_shape takes two rows of nine numbers"));
        }
        for (s, r) in rows.iter().enumerate() {
            shape[s] = meshwright_core::person_rules::BustShape {
                projection: r[0],
                upper: r[1],
                lower: r[2],
                height: r[3],
                spacing: r[4],
                outward: r[5],
                size: r[6],
                lift_m: r[7],
                turn_deg: r[8],
            };
        }
    }
    let params = PersonParams {
        sex: sex_v,
        pregnancy,
        levers: LeverValues {
            bust_shape: shape,
            age,
            weight,
            muscle,
            height: height_lever,
            head,
            frame,
            bust,
            firmness,
            penis,
            hips,
            legs,
            hunch: hunch.unwrap_or(0.0),
        },
        auto_age,
        height_m,
        anatomy,
        anatomy_default: anatomy_default.to_string(),
        areola_size: areola_size.unwrap_or(0.5),
        nipple_size: nipple_size.unwrap_or(0.5),
        nipple_projection: nipple_projection.unwrap_or(0.5),
        nipple_ratio,
        areola_color: a_col,
        nipple_color: n_col,
        nipple_auto: [areola_size.is_none(), nipple_size.is_none(), nipple_projection.is_none()],
        gravity,
        detail: detail_v,
        color: col,
        material: mat,
        name: name.to_string(),
        cage_moves: c_moves,
        surface_moves: s_moves,
        regions: reg_map,
        advice: advice.unwrap_or_default(),
    };
    let plan = prepare_person(params).map_err(PyValueError::new_err)?;
    Ok(PyPersonPlan { inner: plan })
}

fn extract_region_patches(
    obj: &Bound<'_, PyAny>,
    ctx: &str,
) -> PyResult<BTreeMap<String, RegionDialPatch>> {
    if obj.is_none() {
        return Ok(BTreeMap::new());
    }
    let outer = obj.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err(format!(
            "{ctx}: expected dict {{region_name: {{size/width/length/depth/girth/move}}}}"
        ))
    })?;
    let mut out = BTreeMap::new();
    for (rk, rv) in outer.iter() {
        let rname: String = rk.extract().map_err(|_| {
            PyTypeError::new_err(format!("{ctx}: region name key must be str"))
        })?;
        let inner = rv.downcast::<PyDict>().map_err(|_| {
            PyTypeError::new_err(format!(
                "{ctx}[{rname:?}]: expected dict with keys from size, width, length, depth, girth, move"
            ))
        })?;
        let mut patch = RegionDialPatch::default();
        for (dk, dv) in inner.iter() {
            let dname: String = dk.extract().map_err(|_| {
                PyTypeError::new_err(format!("{ctx}[{rname:?}]: dial key must be str"))
            })?;
            match dname.as_str() {
                "size" => patch.size = Some(dv.extract()?),
                "width" => patch.width = Some(dv.extract()?),
                "length" => patch.length = Some(dv.extract()?),
                "depth" => patch.depth = Some(dv.extract()?),
                "girth" => patch.girth = Some(dv.extract()?),
                "angle" => patch.angle = Some(dv.extract()?),
                "curve" => patch.curve = Some(dv.extract()?),
                "square" => patch.square = Some(dv.extract()?),
                "fold" => patch.fold = Some(dv.extract()?),
                "point" => patch.point = Some(dv.extract()?),
                "flare" => patch.flare = Some(dv.extract()?),
                "fullness" => patch.fullness = Some(dv.extract()?),
                "move" => {
                    if let Ok(pt) = dv.extract::<PyRef<'_, PyPoint>>() {
                        patch.move_xyz = Some(pt.inner);
                    } else if let Ok((x, y, z)) = dv.extract::<(f64, f64, f64)>() {
                        patch.move_xyz = Some(Vec3::new(x, y, z));
                    } else if let Ok(seq) = dv.extract::<Vec<f64>>() {
                        if seq.len() == 3 {
                            patch.move_xyz = Some(Vec3::new(seq[0], seq[1], seq[2]));
                        } else {
                            return Err(PyTypeError::new_err(format!(
                                "{ctx}[{rname:?}]['move']: expected (x, y, z) tuple or Point"
                            )));
                        }
                    } else {
                        return Err(PyTypeError::new_err(format!(
                            "{ctx}[{rname:?}]['move']: expected (x, y, z) tuple or Point"
                        )));
                    }
                }
                other => {
                    return Err(PyValueError::new_err(format!(
                        "{ctx}[{rname:?}]: unknown dial {other:?}; valid dials: size, width, length, depth, girth, move"
                    )));
                }
            }
        }
        out.insert(rname, patch);
    }
    Ok(out)
}

#[pyfunction]
#[pyo3(signature = (plan, skeleton, morphs=None, expressions=None))]
fn _person_finish(
    plan: PyRef<'_, PyPersonPlan>,
    skeleton: &Bound<'_, PyAny>,
    morphs: Option<&Bound<'_, PyDict>>,
    expressions: Option<Vec<String>>,
) -> PyResult<PyPart> {
    let sk = skeleton
        .extract::<PyRef<'_, PySkeleton>>()
        .map_err(|_| PyTypeError::new_err("skeleton: expected meshwright.Skeleton"))?;
    let expr_list = expressions.unwrap_or_default();

    let Some(md) = morphs else {
        let part = finish_person_part_with_keys_and_expressions(
            &plan.inner,
            &sk.inner,
            &[],
            &expr_list,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyPart { inner: part });
    };

    let mut key_specs: Vec<PersonKeySpec> = Vec::with_capacity(md.len());
    for (k, v) in md.iter() {
        let mname: String = k.extract()?;
        let sub = v.downcast::<PyDict>().map_err(|_| {
            PyTypeError::new_err(format!("morph {mname:?}: expected dict of settings"))
        })?;
        let mut lv = plan.inner.params.levers;
        let mut spec = PersonKeySpec {
            name: mname.clone(),
            ..PersonKeySpec::default()
        };
        for (lk, lv_any) in sub.iter() {
            let lname: String = lk.extract()?;
            match lname.as_str() {
                "sex" | "anatomy" | "detail" | "fingers" => {
                    return Err(PyValueError::new_err(format!(
                        "morph {mname:?}: setting {lname:?} changes the point layout and cannot be used in a shape key"
                    )));
                }
                "age" => {
                    lv.age = lv_any.extract()?;
                    adult(lv.age)?;
                }
                "weight" => lv.weight = lv_any.extract()?,
                "muscle" => lv.muscle = lv_any.extract()?,
                "height" => {
                    let h: f64 = lv_any.extract()?;
                    if h > 1.0 || plan.inner.stature_warp.active {
                        spec.height_m = Some(h);
                    }
                    if (0.0..=1.0).contains(&h) {
                        lv.height = h;
                    }
                }
                "head" => lv.head = lv_any.extract()?,
                "frame" => lv.frame = lv_any.extract()?,
                "bust" => lv.bust = lv_any.extract()?,
                "firmness" => lv.firmness = lv_any.extract()?,
                "penis" => lv.penis = lv_any.extract()?,
                "hips" => lv.hips = lv_any.extract()?,
                "legs" => lv.legs = lv_any.extract()?,
                "hunch" => {
                    lv.hunch = lv_any.extract()?;
                    spec.explicit_hunch = true;
                }
                "gravity" => spec.gravity = Some(lv_any.extract()?),
                "pregnancy" => spec.pregnancy = Some(lv_any.extract()?),
                "regions" => {
                    spec.region_patches =
                        extract_region_patches(&lv_any, &format!("morph {mname:?}.regions"))?;
                }
                "cage_moves" => {
                    spec.extra_cage_moves =
                        extract_point_moves(Some(&lv_any), &format!("morph {mname:?}.cage_moves"))?;
                }
                "surface_moves" => {
                    spec.extra_surface_moves = extract_point_moves(
                        Some(&lv_any),
                        &format!("morph {mname:?}.surface_moves"),
                    )?;
                }
                "bust_shape" => {
                    if !lv_any.is_none() {
                        let rows: Vec<Vec<f64>> = lv_any.extract()?;
                        if rows.len() != 2
                            || rows
                                .iter()
                                .any(|r| r.len() != 9 || r.iter().any(|x| !x.is_finite()))
                        {
                            return Err(PyValueError::new_err(format!(
                                "morph {mname:?}: bust_shape takes two rows of nine numbers"
                            )));
                        }
                        for (s, r) in rows.iter().enumerate() {
                            lv.bust_shape[s] = BustShape {
                                projection: r[0],
                                upper: r[1],
                                lower: r[2],
                                height: r[3],
                                spacing: r[4],
                                outward: r[5],
                                size: r[6],
                                lift_m: r[7],
                                turn_deg: r[8],
                            };
                        }
                    } else {
                        lv.bust_shape = [BustShape::default(); 2];
                    }
                }
                other => {
                    return Err(PyValueError::new_err(format!(
                        "morph {mname:?}: unknown setting {other:?}"
                    )));
                }
            }
        }
        spec.levers = Some(lv);
        key_specs.push(spec);
    }

    let part = finish_person_part_with_keys_and_expressions(
        &plan.inner,
        &sk.inner,
        &key_specs,
        &expr_list,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner: part })
}

fn extract_anchors(
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<HashMap<usize, ([usize; 3], [f64; 3])>>> {
    let Some(any) = obj else {
        return Ok(None);
    };
    if any.is_none() {
        return Ok(None);
    }
    let parse_entry = |v: &Bound<'_, PyAny>, ctx: &str| -> PyResult<([usize; 3], [f64; 3])> {
        let (pts_i, wts): (Vec<isize>, Vec<f64>) = if let Ok(d) = v.downcast::<PyDict>() {
            let p_obj = d
                .get_item("body_points")?
                .or(d.get_item("points")?)
                .ok_or_else(|| {
                    PyTypeError::new_err(format!(
                        "{ctx}: anchor dict must contain 'body_points' (or 'points') and 'weights'"
                    ))
                })?;
            let w_obj = d.get_item("weights")?.ok_or_else(|| {
                PyTypeError::new_err(format!("{ctx}: anchor dict must contain 'weights'"))
            })?;
            (p_obj.extract()?, w_obj.extract()?)
        } else if let Ok((p_seq, w_seq)) = v.extract::<(Vec<isize>, Vec<f64>)>() {
            (p_seq, w_seq)
        } else {
            return Err(PyTypeError::new_err(format!(
                "{ctx}: expected ((b0, b1, b2), (w0, w1, w2)) or {{'body_points': ..., 'weights': ...}}"
            )));
        };
        if pts_i.len() != 3 || wts.len() != 3 {
            return Err(PyValueError::new_err(format!(
                "{ctx}: expected 3 body point indices and 3 weights"
            )));
        }
        let mut pts = [0usize; 3];
        for k in 0..3 {
            if pts_i[k] < 0 {
                return Err(PyValueError::new_err(format!(
                    "{ctx}: body point index {} must be >= 0",
                    pts_i[k]
                )));
            }
            pts[k] = pts_i[k] as usize;
        }
        Ok((pts, [wts[0], wts[1], wts[2]]))
    };

    let mut out = HashMap::new();
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let gi: isize = k
                .extract()
                .map_err(|_| PyTypeError::new_err("anchors: keys must be int garment point indices"))?;
            if gi < 0 {
                return Err(PyValueError::new_err(format!(
                    "anchors: index {gi} must be >= 0"
                )));
            }
            if v.is_none() {
                continue;
            }
            out.insert(gi as usize, parse_entry(&v, &format!("anchors[{gi}]"))?);
        }
        return Ok(Some(out));
    }
    if let Ok(iter) = any.try_iter() {
        for (i, item_res) in iter.enumerate() {
            let item = item_res?;
            if item.is_none() {
                continue;
            }
            out.insert(i, parse_entry(&item, &format!("anchors[{i}]"))?);
        }
        return Ok(Some(out));
    }
    Err(PyTypeError::new_err(
        "anchors: expected dict {garment_idx: ((b0,b1,b2), (w0,w1,w2))} or sequence of anchors",
    ))
}

#[pyfunction]
#[pyo3(signature = (body, skeleton, item, point_map=None, anchors=None, clearance=None))]
fn _person_follow_skin<'py>(
    py: Python<'py>,
    body: &Bound<'py, PyAny>,
    skeleton: &Bound<'py, PyAny>,
    item: &Bound<'py, PyAny>,
    point_map: Option<&Bound<'py, PyAny>>,
    anchors: Option<&Bound<'py, PyAny>>,
    clearance: Option<f64>,
) -> PyResult<PyObject> {
    let bp = body
        .extract::<PyRef<'_, PyPart>>()
        .map_err(|_| PyTypeError::new_err("body: expected meshwright.Part"))?;
    let sk = skeleton
        .extract::<PyRef<'_, PySkeleton>>()
        .map_err(|_| PyTypeError::new_err("skeleton: expected meshwright.Skeleton"))?;
    let pmap = extract_point_map(point_map)?;
    let amap = extract_anchors(anchors)?;

    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        let out = bind_follow_skin_part_with_options(
            &bp.inner,
            &sk.inner,
            &gp.inner,
            pmap.as_ref(),
            amap.as_ref(),
            clearance,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyPart { inner: out }
            .into_pyobject(py)?
            .into_any()
            .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        let out = bind_follow_skin_group_with_options(
            &bp.inner,
            &sk.inner,
            &gg.inner,
            pmap.as_ref(),
            amap.as_ref(),
            clearance,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyGroup { inner: out }
            .into_pyobject(py)?
            .into_any()
            .unbind());
    }
    Err(PyTypeError::new_err(
        "bind(follow_skin=True): expected a meshwright.Part or meshwright.Group",
    ))
}

#[pyfunction]
fn _person_morph_errors<'py>(py: Python<'py>, body: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyDict>> {
    let bp = body
        .extract::<PyRef<'_, PyPart>>()
        .map_err(|_| PyTypeError::new_err("body: expected meshwright.Part"))?;
    let d = PyDict::new(py);
    if let meshwright_core::scene::Primitive::Cage(ref cage) = bp.inner.primitive {
        if let Some(ref meta) = cage.person_meta {
            for (k, &v) in &meta.morph_errors_mm {
                d.set_item(k, v)?;
            }
        }
    }
    Ok(d)
}

#[pyfunction]
fn _asset_person_anchors<'py>(
    py: Python<'py>,
    asset: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyList>> {
    let ap = asset
        .extract::<PyRef<'_, PyAsset>>()
        .map_err(|_| PyTypeError::new_err("asset: expected meshwright.Asset"))?;
    let anchors = person_anchors_for_asset(&ap.inner);
    anchors_to_py_list(py, &anchors)
}

#[pyfunction]
fn _asset_person_moved_by_anatomy<'py>(
    py: Python<'py>,
    asset: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyList>> {
    let ap = asset
        .extract::<PyRef<'_, PyAsset>>()
        .map_err(|_| PyTypeError::new_err("asset: expected meshwright.Asset"))?;
    let moved = person_moved_by_anatomy_for_asset(&ap.inner);
    let out = PyList::empty(py);
    for m in moved {
        let d = PyDict::new(py);
        d.set_item("body_point", m.body_point)?;
        d.set_item("distance_mm", m.distance_mm)?;
        out.append(d)?;
    }
    Ok(out)
}

#[pyfunction]
fn _person_old_to_new_body_points(detail: &str) -> PyResult<Vec<u32>> {
    let detail_v = PersonDetail::parse(detail).map_err(PyValueError::new_err)?;
    Ok(meshwright_core::person_head::old_to_new_body_point_map(detail_v.levels()).to_vec())
}

#[pyfunction]
fn _person_face_rig_json(
    plan: PyRef<'_, PyPersonPlan>,
    skeleton: &Bound<'_, PyAny>,
) -> PyResult<Option<String>> {
    let sk = skeleton
        .extract::<PyRef<'_, PySkeleton>>()
        .map_err(|_| PyTypeError::new_err("skeleton: expected meshwright.Skeleton"))?;
    let Some(rig) = meshwright_core::person::build_face_rig_report(&plan.inner, &sk.inner) else {
        return Ok(None);
    };
    let s = meshwright_core::serde_json::to_string(&rig)
        .map_err(|e| PyValueError::new_err(format!("face_rig serialize: {e}")))?;
    Ok(Some(s))
}

#[pyfunction]
#[pyo3(signature = (asset, *, eye, look, fov=28.0, width=512, height=640, clip=None, time=0.0, neutral=false))]
#[allow(clippy::too_many_arguments)]
fn _render_portrait_png<'py>(
    py: Python<'py>,
    asset: &Bound<'py, PyAny>,
    eye: [f64; 3],
    look: [f64; 3],
    fov: f64,
    width: u32,
    height: u32,
    clip: Option<PyRef<'_, crate::rig_py::PyClip>>,
    time: f64,
    neutral: bool,
) -> PyResult<Bound<'py, pyo3::types::PyBytes>> {
    let ap = asset
        .extract::<PyRef<'_, PyAsset>>()
        .map_err(|_| PyTypeError::new_err("asset: expected meshwright.Asset"))?;
    let mut scene = ap.inner.build_scene_mesh();
    if let Some(c) = clip {
        scene = meshwright_core::anim::pose_scene_at_clip_time(&scene, &c.inner, time);
    }
    let png = meshwright_core::render::render_portrait_png(
        &scene,
        Vec3::new(eye[0], eye[1], eye[2]),
        Vec3::new(look[0], look[1], look[2]),
        fov,
        width,
        height,
        neutral,
    )
    .map_err(PyValueError::new_err)?;
    Ok(pyo3::types::PyBytes::new(py, &png))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyPersonPlan>()?;
    m.add_function(wrap_pyfunction!(_person_plan, m)?)?;
    m.add_function(wrap_pyfunction!(_person_finish, m)?)?;
    m.add_function(wrap_pyfunction!(_person_follow_skin, m)?)?;
    m.add_function(wrap_pyfunction!(_person_morph_errors, m)?)?;
    m.add_function(wrap_pyfunction!(_asset_person_anchors, m)?)?;
    m.add_function(wrap_pyfunction!(_asset_person_moved_by_anatomy, m)?)?;
    m.add_function(wrap_pyfunction!(_person_old_to_new_body_points, m)?)?;
    m.add_function(wrap_pyfunction!(_person_face_rig_json, m)?)?;
    m.add_function(wrap_pyfunction!(_render_portrait_png, m)?)?;
    Ok(())
}
