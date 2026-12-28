use std::collections::HashMap;

use meshwright_core::anim::{build_walk_clip, sample_bone_world_position, Clip, Leg, Pose};
use meshwright_core::math::{Direction, Vec3};
use meshwright_core::rig::{Bone, Section, Skeleton};
use meshwright_core::scene::Part;
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyList, PyTuple};

use crate::{
    extract_color_and_material, extract_finite_f64, extract_optional_finite_f64,
    extract_optional_sides, extract_optional_str, extract_point_like, extract_positive_finite_f64,
    extract_required_direction, extract_str, fmt_f64, repr_short, type_name, PyPart, PyPoint,
};

/// An immutable rest-pose bone running from `head` (pivot) to `tail`.
#[pyclass(name = "Bone", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyBone {
    pub(crate) inner: Bone,
}

#[pymethods]
impl PyBone {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn head(&self) -> PyPoint {
        PyPoint::from_vec3(self.inner.head)
    }

    #[getter]
    fn tail(&self) -> PyPoint {
        PyPoint::from_vec3(self.inner.tail)
    }

    #[getter]
    fn parent(&self) -> Option<String> {
        self.inner.parent.clone()
    }

    #[getter]
    fn length(&self) -> f64 {
        self.inner.length()
    }

    #[getter]
    fn gaze_clamp(&self) -> Option<(f64, f64, f64)> {
        self.inner.gaze_clamp
    }

    fn at(&self, fraction: &Bound<'_, PyAny>) -> PyResult<PyPoint> {
        let f = extract_finite_f64("fraction", fraction)?;
        let pt = self.inner.at(f).map_err(PyValueError::new_err)?;
        Ok(PyPoint::from_vec3(pt))
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<PyObject> {
        let py = other.py();
        let eq = other
            .extract::<PyRef<'_, PyBone>>()
            .map(|o| self.inner == o.inner)
            .unwrap_or(false);
        match op {
            CompareOp::Eq => Ok(eq.into_pyobject(py)?.to_owned().into_any().unbind()),
            CompareOp::Ne => Ok((!eq).into_pyobject(py)?.to_owned().into_any().unbind()),
            _ => Ok(py.NotImplemented()),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Bone(name={:?}, head=({}, {}, {}), tail=({}, {}, {}), parent={:?})",
            self.inner.name,
            fmt_f64(self.inner.head.x),
            fmt_f64(self.inner.head.y),
            fmt_f64(self.inner.head.z),
            fmt_f64(self.inner.tail.x),
            fmt_f64(self.inner.tail.y),
            fmt_f64(self.inner.tail.z),
            self.inner.parent
        )
    }
}

/// An immutable validated bone hierarchy.
#[pyclass(name = "Skeleton", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PySkeleton {
    pub(crate) inner: Skeleton,
}

#[pymethods]
impl PySkeleton {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn bones(&self) -> Vec<PyBone> {
        self.inner
            .bones
            .iter()
            .cloned()
            .map(|inner| PyBone { inner })
            .collect()
    }

    #[getter]
    fn root(&self) -> PyBone {
        PyBone {
            inner: self.inner.root_bone().clone(),
        }
    }

    fn __len__(&self) -> usize {
        self.inner.bones.len()
    }

    fn __getitem__(&self, key: &Bound<'_, PyAny>) -> PyResult<PyBone> {
        let name = extract_str("bone", key)?;
        if let Some(idx) = self.inner.bone_index(&name) {
            return Ok(PyBone {
                inner: self.inner.bones[idx].clone(),
            });
        }
        Err(PyKeyError::new_err(format!(
            "skeleton {:?}: unknown bone {name:?}; available bones: [{}]",
            self.inner.name,
            self.inner.bone_names().join(", ")
        )))
    }

    fn __repr__(&self) -> String {
        format!(
            "Skeleton(name={:?}, bones={}, root={:?})",
            self.inner.name,
            self.inner.bones.len(),
            self.inner.root_bone().name
        )
    }
}

/// An immutable loft cross-section specification.
#[pyclass(name = "Section", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PySection {
    pub(crate) inner: Section,
}

#[pymethods]
impl PySection {
    #[getter]
    fn at(&self) -> PyPoint {
        PyPoint::from_vec3(self.inner.at)
    }

    #[getter]
    fn width(&self) -> f64 {
        self.inner.width
    }

    #[getter]
    fn height(&self) -> f64 {
        self.inner.height
    }

    #[getter]
    fn round(&self) -> f64 {
        self.inner.round
    }

    fn __repr__(&self) -> String {
        format!(
            "Section(at=({}, {}, {}), width={}, height={}, round={})",
            fmt_f64(self.inner.at.x),
            fmt_f64(self.inner.at.y),
            fmt_f64(self.inner.at.z),
            fmt_f64(self.inner.width),
            fmt_f64(self.inner.height),
            fmt_f64(self.inner.round)
        )
    }
}

/// An immutable keyframe pose mapping bone names to rotations and optional root offset.
#[pyclass(name = "Pose", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyPose {
    pub(crate) inner: Pose,
}

#[pymethods]
impl PyPose {
    #[getter]
    fn bones(&self) -> Vec<String> {
        let mut names: Vec<String> = self.inner.rotations.keys().cloned().collect();
        for k in self.inner.moves.keys() {
            if !names.contains(k) {
                names.push(k.clone());
            }
        }
        names
    }

    fn merge(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
        let o = other.extract::<PyRef<'_, PyPose>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "other: got {} {}; expected meshwright.Pose",
                type_name(other),
                repr_short(other)
            ))
        })?;
        Ok(Self {
            inner: self.inner.merge(&o.inner),
        })
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<PyObject> {
        let py = other.py();
        let eq = other
            .extract::<PyRef<'_, PyPose>>()
            .map(|o| self.inner == o.inner)
            .unwrap_or(false);
        match op {
            CompareOp::Eq => Ok(eq.into_pyobject(py)?.to_owned().into_any().unbind()),
            CompareOp::Ne => Ok((!eq).into_pyobject(py)?.to_owned().into_any().unbind()),
            _ => Ok(py.NotImplemented()),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Pose(rotations={}, moves={})",
            self.inner.rotations.len(),
            self.inner.moves.len()
        )
    }
}

/// An immutable leg specification for `mw.walk(...)`.
#[pyclass(name = "Leg", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyLeg {
    pub(crate) inner: Leg,
}

#[pymethods]
impl PyLeg {
    #[getter]
    fn upper(&self) -> String {
        self.inner.upper.clone()
    }

    #[getter]
    fn lower(&self) -> String {
        self.inner.lower.clone()
    }

    #[getter]
    fn foot(&self) -> String {
        self.inner.foot.clone()
    }

    #[getter]
    fn ground(&self) -> f64 {
        self.inner.ground
    }

    fn __repr__(&self) -> String {
        format!(
            "Leg(upper={:?}, lower={:?}, foot={:?}, ground={})",
            self.inner.upper,
            self.inner.lower,
            self.inner.foot,
            fmt_f64(self.inner.ground)
        )
    }
}

/// An immutable keyframed animation clip.
#[pyclass(name = "Clip", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyClip {
    pub(crate) inner: Clip,
}

#[pymethods]
impl PyClip {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn seconds(&self) -> f64 {
        self.inner.seconds
    }

    #[getter(r#loop)]
    fn loop_clip(&self) -> bool {
        self.inner.loop_clip
    }

    #[getter]
    fn keys<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        for (t, p) in &self.inner.keys {
            dict.set_item(*t, PyPose { inner: p.clone() })?;
        }
        Ok(dict)
    }

    #[getter]
    fn morphs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        for (name, track) in &self.inner.morphs {
            let pairs = PyList::empty(py);
            for &(t, w) in track {
                pairs.append((t, w))?;
            }
            dict.set_item(name, pairs)?;
        }
        Ok(dict)
    }

    #[getter]
    fn extras<'py>(&self, py: Python<'py>) -> PyResult<PyObject> {
        let json_str = meshwright_core::serde_json::to_string(&self.inner.extras)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let json_mod = py.import("json")?;
        let obj = json_mod.call_method1("loads", (json_str,))?;
        Ok(obj.unbind())
    }

    #[getter]
    fn speed_mps(&self) -> Option<f64> {
        self.inner.extras.get("speed_mps").and_then(|v| v.as_f64())
    }

    /// Return a new Clip with updated keys while preserving walk metadata if present.
    fn with_keys(&self, keys: &Bound<'_, PyAny>) -> PyResult<Self> {
        let parsed = extract_clip_keys(keys)?;
        let inner = self
            .inner
            .with_keys(parsed)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn __repr__(&self) -> String {
        format!(
            "Clip(name={:?}, seconds={}, keys={}, loop={})",
            self.inner.name,
            fmt_f64(self.inner.seconds),
            self.inner.keys.len(),
            self.inner.loop_clip
        )
    }
}

pub(crate) fn extract_bone_name(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<String> {
    if let Ok(b) = obj.extract::<PyRef<'_, PyBone>>() {
        return Ok(b.inner.name.clone());
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected meshwright.Bone",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn extract_bone_names_from_args(args: &Bound<'_, PyTuple>) -> PyResult<Vec<String>> {
    let mut out = Vec::new();
    for item in args.iter() {
        push_bone_name(&item, &mut out)?;
    }
    Ok(out)
}

fn push_bone_name(item: &Bound<'_, PyAny>, out: &mut Vec<String>) -> PyResult<()> {
    if let Ok(b) = item.extract::<PyRef<'_, PyBone>>() {
        out.push(b.inner.name.clone());
        return Ok(());
    }
    if let Ok(list) = item.downcast::<PyList>() {
        for sub in list.iter() {
            push_bone_name(&sub, out)?;
        }
        return Ok(());
    }
    if let Ok(tup) = item.downcast::<PyTuple>() {
        for sub in tup.iter() {
            push_bone_name(&sub, out)?;
        }
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "bones: got {} {}; expected meshwright.Bone or a list/tuple of Bones",
        type_name(item),
        repr_short(item)
    )))
}

fn push_bones(item: &Bound<'_, PyAny>, out: &mut Vec<Bone>) -> PyResult<()> {
    if let Ok(b) = item.extract::<PyRef<'_, PyBone>>() {
        out.push(b.inner.clone());
        return Ok(());
    }
    if let Ok(list) = item.downcast::<PyList>() {
        for sub in list.iter() {
            push_bones(&sub, out)?;
        }
        return Ok(());
    }
    if let Ok(tup) = item.downcast::<PyTuple>() {
        for sub in tup.iter() {
            push_bones(&sub, out)?;
        }
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "bones: got {} {}; expected meshwright.Bone or a list/tuple of Bones",
        type_name(item),
        repr_short(item)
    )))
}

fn extract_clip_keys(obj: &Bound<'_, PyAny>) -> PyResult<Vec<(f64, Pose)>> {
    let dict = obj.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err(format!(
            "keys: got {} {}; expected a dict mapping time (float seconds) to meshwright.Pose",
            type_name(obj),
            repr_short(obj)
        ))
    })?;
    let mut out = Vec::with_capacity(dict.len());
    for (k, v) in dict.iter() {
        let t = extract_finite_f64("keys time", &k)?;
        let p = v.extract::<PyRef<'_, PyPose>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "keys[{t}]: got {} {}; expected meshwright.Pose",
                type_name(&v),
                repr_short(&v)
            ))
        })?;
        out.push((t, p.inner.clone()));
    }
    Ok(out)
}

pub(crate) fn extract_optional_clips(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<Clip>> {
    let Some(o) = obj else {
        return Ok(Vec::new());
    };
    if o.is_none() {
        return Ok(Vec::new());
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = o.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "clips: got {} {}; expected a list or tuple of meshwright.Clip",
            type_name(o),
            repr_short(o)
        )));
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let c = item.extract::<PyRef<'_, PyClip>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "clips[{i}]: got {} {}; expected meshwright.Clip",
                type_name(item),
                repr_short(item)
            ))
        })?;
        out.push(c.inner.clone());
    }
    Ok(out)
}

fn extract_turn_pair(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<(Direction, f64)> {
    let tup = obj.downcast::<PyTuple>().map_err(|_| {
        PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a (direction, degrees) 2-tuple",
            type_name(obj),
            repr_short(obj)
        ))
    })?;
    if tup.len() != 2 {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: got tuple of length {}; expected a (direction, degrees) 2-tuple",
            tup.len()
        )));
    }
    let dir = extract_required_direction(arg_name, &tup.get_item(0)?)?;
    let deg = extract_finite_f64(arg_name, &tup.get_item(1)?)?;
    Ok((dir, deg))
}

fn extract_pose_value(
    bone_name: &str,
    obj: &Bound<'_, PyAny>,
) -> PyResult<(Vec<(Direction, f64)>, Option<Vec3>)> {
    if let Ok(pt) = obj.extract::<PyRef<'_, PyPoint>>() {
        return Ok((Vec::new(), Some(pt.inner)));
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        if tup.len() == 2 {
            let turn = extract_turn_pair(&format!("pose[{bone_name:?}]"), obj)?;
            return Ok((vec![turn], None));
        }
        if tup.len() == 3 {
            let pt = extract_point_like(&format!("pose[{bone_name:?}]"), obj)?;
            return Ok((Vec::new(), Some(pt)));
        }
        return Err(PyValueError::new_err(format!(
            "pose[{bone_name:?}]: got tuple of length {}; expected (direction, degrees), Point, or list of turns",
            tup.len()
        )));
    }
    if let Ok(list) = obj.downcast::<PyList>() {
        let mut turns = Vec::new();
        let mut mv: Option<Vec3> = None;
        for (i, item) in list.iter().enumerate() {
            let label = format!("pose[{bone_name:?}][{i}]");
            if let Ok(pt) = item.extract::<PyRef<'_, PyPoint>>() {
                if mv.is_some() {
                    return Err(PyValueError::new_err(format!(
                        "{label}: duplicate Point move offset for bone {bone_name:?}"
                    )));
                }
                mv = Some(pt.inner);
            } else if let Ok(tup) = item.downcast::<PyTuple>() {
                if tup.len() == 2 {
                    turns.push(extract_turn_pair(&label, &item)?);
                } else if tup.len() == 3 {
                    if mv.is_some() {
                        return Err(PyValueError::new_err(format!(
                            "{label}: duplicate move offset for bone {bone_name:?}"
                        )));
                    }
                    mv = Some(extract_point_like(&label, &item)?);
                } else {
                    return Err(PyValueError::new_err(format!(
                        "{label}: got tuple of length {}; expected (direction, degrees) or (x, y, z)",
                        tup.len()
                    )));
                }
            } else {
                return Err(PyTypeError::new_err(format!(
                    "{label}: got {} {}; expected (direction, degrees) or Point",
                    type_name(&item),
                    repr_short(&item)
                )));
            }
        }
        return Ok((turns, mv));
    }
    Err(PyTypeError::new_err(format!(
        "pose[{bone_name:?}]: got {} {}; expected (direction, degrees), list of turns, or Point",
        type_name(obj),
        repr_short(obj)
    )))
}

#[pyfunction(signature = (name, head, tail, *, parent=None, gaze_clamp=None))]
pub fn bone(
    name: &Bound<'_, PyAny>,
    head: &Bound<'_, PyAny>,
    tail: &Bound<'_, PyAny>,
    parent: Option<&Bound<'_, PyAny>>,
    gaze_clamp: Option<(f64, f64, f64)>,
) -> PyResult<PyBone> {
    let n = extract_str("name", name)?;
    let h = extract_point_like("head", head)?;
    let t = extract_point_like("tail", tail)?;
    let parent_name = match parent {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_bone_name("parent", o)?),
    };
    let mut inner = Bone::new(n, h, t, parent_name).map_err(PyValueError::new_err)?;
    if let Some((yaw, up, down)) = gaze_clamp {
        inner = inner
            .with_gaze_clamp(yaw, up, down)
            .map_err(PyValueError::new_err)?;
    }
    Ok(PyBone { inner })
}

#[pyfunction(signature = (name, *bones, root=None))]
pub fn skeleton(
    name: &Bound<'_, PyAny>,
    bones: &Bound<'_, PyTuple>,
    root: Option<&Bound<'_, PyAny>>,
) -> PyResult<PySkeleton> {
    let n = extract_str("name", name)?;
    let mut raw_bones = Vec::new();
    for item in bones.iter() {
        push_bones(&item, &mut raw_bones)?;
    }
    let root_opt = match root {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(b) = o.extract::<PyRef<'_, PyBone>>() {
                Some(b.inner.clone())
            } else {
                return Err(PyTypeError::new_err(format!(
                    "root: got {} {}; expected meshwright.Bone or None",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let inner = Skeleton::new(n, raw_bones, root_opt).map_err(PyValueError::new_err)?;
    Ok(PySkeleton { inner })
}

#[pyfunction(signature = (at, width, height, *, round=None))]
pub fn section(
    at: &Bound<'_, PyAny>,
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    round: Option<&Bound<'_, PyAny>>,
) -> PyResult<PySection> {
    let p = extract_point_like("at", at)?;
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let r = extract_optional_finite_f64("round", round, 1.0)?;
    let inner = Section::new(p, w, h, r).map_err(PyValueError::new_err)?;
    Ok(PySection { inner })
}

#[pyfunction(signature = (sections, *, sides=None, color=None, material=None, caps=None, name=None))]
pub fn loft(
    sections: &Bound<'_, PyAny>,
    sides: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    caps: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = sections.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = sections.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "sections: got {} {}; expected a list or tuple of meshwright.Section",
            type_name(sections),
            repr_short(sections)
        )));
    };
    let mut parsed_sections = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let sec = item.extract::<PyRef<'_, PySection>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "sections[{i}]: got {} {}; expected meshwright.Section",
                type_name(item),
                repr_short(item)
            ))
        })?;
        parsed_sections.push(sec.inner);
    }
    let s = extract_optional_sides(sides)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let caps_b = match caps {
        None => true,
        Some(o) => {
            if !o.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err(format!(
                    "caps: got {} {}; expected a bool",
                    type_name(o),
                    repr_short(o)
                )));
            }
            o.extract::<bool>()?
        }
    };
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_loft_ex(&parsed_sections, s, col, caps_b, name_opt)
        .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (**turns))]
pub fn pose(turns: Option<&Bound<'_, PyDict>>) -> PyResult<PyPose> {
    let mut turn_list = Vec::new();
    let mut move_list = Vec::new();
    if let Some(dict) = turns {
        for (k_obj, v_obj) in dict.iter() {
            let bone_name = extract_str("pose bone name", &k_obj)?;
            let (bone_turns, bone_move) = extract_pose_value(&bone_name, &v_obj)?;
            if !bone_turns.is_empty() {
                turn_list.push((bone_name.clone(), bone_turns));
            }
            if let Some(mv) = bone_move {
                move_list.push((bone_name, mv));
            }
        }
    }
    let inner = Pose::from_turns_and_moves(turn_list, move_list).map_err(PyValueError::new_err)?;
    Ok(PyPose { inner })
}

#[pyfunction(signature = (name, seconds, keys=None, *, r#loop=true, morphs=None))]
pub fn clip(
    name: &Bound<'_, PyAny>,
    seconds: &Bound<'_, PyAny>,
    keys: Option<&Bound<'_, PyAny>>,
    r#loop: bool,
    morphs: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyClip> {
    let n = extract_str("name", name)?;
    let secs = extract_positive_finite_f64("seconds", seconds)?;
    let parsed_keys = match keys {
        None => Vec::new(),
        Some(k) if k.is_none() => Vec::new(),
        Some(k) => extract_clip_keys(k)?,
    };
    let parsed_morphs = crate::game_py::extract_optional_morph_tracks(morphs)?;
    let inner = Clip::new_with_morphs(n, secs, parsed_keys, parsed_morphs, r#loop)
        .map_err(PyValueError::new_err)?;
    Ok(PyClip { inner })
}

#[pyfunction(signature = (upper, lower, foot, *, ground=None))]
pub fn leg(
    upper: &Bound<'_, PyAny>,
    lower: &Bound<'_, PyAny>,
    foot: &Bound<'_, PyAny>,
    ground: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyLeg> {
    // Slice 39c: a bone's name works as well as the Bone (the guide says bone names).
    let name_of = |arg: &str, o: &Bound<'_, PyAny>| -> PyResult<String> {
        if o.is_instance_of::<pyo3::types::PyString>() {
            let s: String = o.extract()?;
            if s.trim().is_empty() {
                return Err(PyValueError::new_err(format!("{arg}: bone name must not be empty")));
            }
            return Ok(s);
        }
        extract_bone_name(arg, o).map_err(|_| {
            PyTypeError::new_err(format!(
                "{arg}: got {} {}; expected a meshwright.Bone or a bone's name (e.g. \"LeftUpperLeg\")",
                type_name(o),
                repr_short(o)
            ))
        })
    };
    let u = name_of("upper", upper)?;
    let l = name_of("lower", lower)?;
    let f = name_of("foot", foot)?;
    let g = extract_optional_finite_f64("ground", ground, 0.0)?;
    let inner = Leg::new(u, l, f, g).map_err(PyValueError::new_err)?;
    Ok(PyLeg { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (skeleton, *, legs, seconds, stride, lift, lands, down=None, body_bob=None, body_roll=None, name=None))]
pub fn walk(
    skeleton: &Bound<'_, PyAny>,
    legs: &Bound<'_, PyAny>,
    seconds: &Bound<'_, PyAny>,
    stride: &Bound<'_, PyAny>,
    lift: &Bound<'_, PyAny>,
    lands: &Bound<'_, PyAny>,
    down: Option<&Bound<'_, PyAny>>,
    body_bob: Option<&Bound<'_, PyAny>>,
    body_roll: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyClip> {
    let skel = skeleton.extract::<PyRef<'_, PySkeleton>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "skeleton: got {} {}; expected meshwright.Skeleton",
            type_name(skeleton),
            repr_short(skeleton)
        ))
    })?;

    let leg_items: Vec<Bound<'_, PyAny>> = if let Ok(list) = legs.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = legs.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "legs: got {} {}; expected a list or tuple of meshwright.Leg",
            type_name(legs),
            repr_short(legs)
        )));
    };
    let mut parsed_legs = Vec::with_capacity(leg_items.len());
    for (i, item) in leg_items.iter().enumerate() {
        let lg = item.extract::<PyRef<'_, PyLeg>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "legs[{i}]: got {} {}; expected meshwright.Leg",
                type_name(item),
                repr_short(item)
            ))
        })?;
        parsed_legs.push(lg.inner.clone());
    }

    let secs = extract_positive_finite_f64("seconds", seconds)?;
    let st = extract_positive_finite_f64("stride", stride)?;
    let lf = extract_finite_f64("lift", lift)?;
    let dn = extract_optional_finite_f64("down", down, 0.65)?;
    let bob = extract_optional_finite_f64("body_bob", body_bob, 0.02)?;
    let roll = extract_optional_finite_f64("body_roll", body_roll, 0.0)?;
    let clip_name = extract_optional_str("name", name)?.unwrap_or_else(|| "walk".to_string());

    let lands_dict = lands.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err(format!(
            "lands: got {} {}; expected a dict mapping leg upper bone name to phase fraction",
            type_name(lands),
            repr_short(lands)
        ))
    })?;
    let mut lands_map = HashMap::with_capacity(lands_dict.len());
    for (k, v) in lands_dict.iter() {
        let key_name = if let Ok(b) = k.extract::<PyRef<'_, PyBone>>() {
            b.inner.name.clone()
        } else {
            extract_str("lands key", &k)?
        };
        let phase = extract_finite_f64(&format!("lands[{key_name:?}]"), &v)?;
        lands_map.insert(key_name, phase);
    }

    let inner = build_walk_clip(
        &skel.inner,
        &parsed_legs,
        secs,
        st,
        lf,
        &lands_map,
        dn,
        bob,
        roll,
        clip_name,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyClip { inner })
}

#[pyfunction]
pub fn _sample_bone_world_position(
    skeleton: &PySkeleton,
    clip: &PyClip,
    bone_name: &str,
    time: f64,
) -> PyResult<PyPoint> {
    let pt = sample_bone_world_position(&skeleton.inner, &clip.inner, bone_name, time)
        .ok_or_else(|| PyValueError::new_err(format!("unknown bone {bone_name:?}")))?;
    Ok(PyPoint::from_vec3(pt))
}

pub(crate) fn register_rig_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBone>()?;
    m.add_class::<PySkeleton>()?;
    m.add_class::<PySection>()?;
    m.add_class::<PyPose>()?;
    m.add_class::<PyLeg>()?;
    m.add_class::<PyClip>()?;
    m.add_function(wrap_pyfunction!(bone, m)?)?;
    m.add_function(wrap_pyfunction!(skeleton, m)?)?;
    m.add_function(wrap_pyfunction!(section, m)?)?;
    m.add_function(wrap_pyfunction!(loft, m)?)?;
    m.add_function(wrap_pyfunction!(pose, m)?)?;
    m.add_function(wrap_pyfunction!(clip, m)?)?;
    m.add_function(wrap_pyfunction!(leg, m)?)?;
    m.add_function(wrap_pyfunction!(walk, m)?)?;
    m.add_function(wrap_pyfunction!(_sample_bone_world_position, m)?)?;
    Ok(())
}
