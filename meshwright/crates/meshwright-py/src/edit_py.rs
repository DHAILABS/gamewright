//! Slice 21 bindings: `Selection`, `part.faces(...)`, `part.edges(...)`, the edit operations
//! (`inset`, `extrude`, `bevel`, `loop_cut`, `knife`, `solidify`), `part.shade(...)` and
//! `item.along(edges, ...)`.

use meshwright_core::edit::{select_edges, select_faces, OnSpec, SelKind, Selection};
use meshwright_core::edit_bevel::bevel;
use meshwright_core::edit_ops::{
    edge_spots, extrude, inset, knife, loop_cut, place_along_edges, solidify,
};
use meshwright_core::scene::{Part, SceneNode};
use meshwright_core::shade::ShadeMode;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt, PyList, PyString, PyTuple};

use crate::{
    extract_2d_pairs, extract_finite_f64, extract_optional_direction, extract_optional_finite_f64,
    extract_optional_material, extract_optional_str, extract_str, repr_short, type_name, PyGroup,
    PyPart,
};

impl PyPart {
    pub(crate) fn as_scene_node(&self) -> SceneNode {
        SceneNode::Part(self.inner.clone())
    }
}

impl PyGroup {
    pub(crate) fn as_scene_node(&self) -> SceneNode {
        SceneNode::Group(self.inner.clone())
    }
}

/// A set of faces or edges of a part, chosen by rule (`part.faces(...)`, `part.edges(...)`).
#[pyclass(name = "Selection", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PySelection {
    pub(crate) inner: Selection,
}

#[pymethods]
impl PySelection {
    /// `"faces"` or `"edges"`.
    #[getter]
    fn kind(&self) -> &'static str {
        match self.inner.kind {
            SelKind::Faces => "faces",
            SelKind::Edges => "edges",
        }
    }

    fn __len__(&self) -> usize {
        self.inner.len()
    }

    fn __repr__(&self) -> String {
        format!(
            "Selection({}, {} {} of part {:?})",
            self.inner.label,
            self.inner.len(),
            self.kind(),
            self.inner.source.part_name
        )
    }

    fn __or__(&self, other: PyRef<'_, PySelection>) -> PyResult<Self> {
        Ok(Self { inner: self.inner.union(&other.inner).map_err(PyValueError::new_err)? })
    }

    fn __sub__(&self, other: PyRef<'_, PySelection>) -> PyResult<Self> {
        Ok(Self { inner: self.inner.difference(&other.inner).map_err(PyValueError::new_err)? })
    }

    fn __and__(&self, other: PyRef<'_, PySelection>) -> PyResult<Self> {
        Ok(Self { inner: self.inner.intersection(&other.inner).map_err(PyValueError::new_err)? })
    }
}

fn usize_arg(name: &str, obj: Option<&Bound<'_, PyAny>>, default: usize) -> PyResult<usize> {
    let Some(o) = obj else { return Ok(default) };
    if o.is_none() {
        return Ok(default);
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "{name}: got {} {}; expected an integer",
            type_name(o),
            repr_short(o)
        )));
    }
    let v: i64 = o.extract()?;
    if v < 0 {
        return Err(PyValueError::new_err(format!("{name}: invalid value {v}; must be >= 0")));
    }
    Ok(v as usize)
}

/// A face selection from a `Selection` or a face name (`"top"`, `"front"`, `"new"`, ...).
pub(crate) fn face_sel(part: &Part, arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<Selection> {
    if let Ok(s) = obj.extract::<PyRef<'_, PySelection>>() {
        return Ok(s.inner.clone());
    }
    if obj.is_instance_of::<PyString>() {
        let name = extract_str(arg, obj)?;
        return select_faces(part, Some(&name), None, 30.0).map_err(PyValueError::new_err);
    }
    Err(PyTypeError::new_err(format!(
        "{arg}: got {} {}; expected a face selection (part.faces(...)) or a face name such as 'top'",
        type_name(obj),
        repr_short(obj)
    )))
}

/// An edge selection from a `Selection`, `"sharp"` (every edge sharper than 30 degrees) or a
/// face name (the sharp edges round that face).
pub(crate) fn edge_sel(part: &Part, arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<Selection> {
    if let Ok(s) = obj.extract::<PyRef<'_, PySelection>>() {
        return Ok(s.inner.clone());
    }
    if obj.is_instance_of::<PyString>() {
        let name = extract_str(arg, obj)?;
        let on = if name.trim().eq_ignore_ascii_case("sharp") { None } else { Some(OnSpec::Named(name)) };
        return select_edges(part, Some(30.0), on.as_ref(), None, None).map_err(PyValueError::new_err);
    }
    Err(PyTypeError::new_err(format!(
        "{arg}: got {} {}; expected an edge selection (part.edges(...)), 'sharp', or a face name",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn faces(
    part: &Part,
    name: Option<&Bound<'_, PyAny>>,
    facing: Option<&Bound<'_, PyAny>>,
    within: Option<&Bound<'_, PyAny>>,
) -> PyResult<PySelection> {
    let nm = extract_optional_str("name", name)?;
    let dir = extract_optional_direction("facing", facing)?;
    let w = extract_optional_finite_f64("within", within, 30.0)?;
    let inner = select_faces(part, nm.as_deref(), dir, w).map_err(PyValueError::new_err)?;
    Ok(PySelection { inner })
}

pub(crate) fn edges(
    part: &Part,
    sharper: Option<&Bound<'_, PyAny>>,
    on: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
    loop_: Option<&Bound<'_, PyAny>>,
) -> PyResult<PySelection> {
    let sh = match sharper {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("sharper", o)?),
    };
    let on_spec = match on {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(s) = o.extract::<PyRef<'_, PySelection>>() {
                Some(OnSpec::Faces(s.inner.clone()))
            } else if o.is_instance_of::<PyString>() {
                Some(OnSpec::Named(extract_str("on", o)?))
            } else {
                return Err(PyTypeError::new_err(format!(
                    "on: got {} {}; expected a face name such as 'top' or a face selection",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let dir = extract_optional_direction("along", along)?;
    let li = match loop_ {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "loop: got {} {}; expected an integer (0 is the lowest loop, -1 the last)",
                    type_name(o),
                    repr_short(o)
                )));
            }
            Some(o.extract::<i64>()?)
        }
    };
    let inner = select_edges(part, sh, on_spec.as_ref(), dir, li).map_err(PyValueError::new_err)?;
    Ok(PySelection { inner })
}

pub(crate) fn do_inset(
    part: &Part,
    sel: &Bound<'_, PyAny>,
    amount: &Bound<'_, PyAny>,
    depth: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let s = face_sel(part, "faces", sel)?;
    let a = extract_finite_f64("amount", amount)?;
    let d = extract_optional_finite_f64("depth", depth, 0.0)?;
    let m = extract_optional_material("material", material)?;
    let inner = inset(part, &s, a, d, m.as_ref()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_extrude(
    part: &Part,
    sel: &Bound<'_, PyAny>,
    distance: &Bound<'_, PyAny>,
    taper: Option<&Bound<'_, PyAny>>,
    steps: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let s = face_sel(part, "faces", sel)?;
    let d = extract_finite_f64("distance", distance)?;
    let t = extract_optional_finite_f64("taper", taper, 0.0)?;
    let st = usize_arg("steps", steps, 1)?;
    let m = extract_optional_material("material", material)?;
    let inner = extrude(part, &s, d, t, st, m.as_ref()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_bevel(
    part: &Part,
    sel: &Bound<'_, PyAny>,
    width: &Bound<'_, PyAny>,
    segments: Option<&Bound<'_, PyAny>>,
    profile: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let s = edge_sel(part, "edges", sel)?;
    let w = extract_finite_f64("width", width)?;
    let sg = usize_arg("segments", segments, 2)?;
    let pr = extract_optional_finite_f64("profile", profile, 0.5)?;
    let m = extract_optional_material("material", material)?;
    let inner = bevel(part, &s, w, sg, pr, m.as_ref()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_loop_cut(
    part: &Part,
    sel: &Bound<'_, PyAny>,
    count: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let s = edge_sel(part, "edges", sel)?;
    let c = usize_arg("count", count, 1)?;
    let inner = loop_cut(part, &s, c).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

fn extract_at_list(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<(f64, f64)>> {
    let Some(o) = obj else { return Ok(vec![(0.0, 0.0)]) };
    if o.is_none() {
        return Ok(vec![(0.0, 0.0)]);
    }
    // A single (x, y) pair, or a list of them.
    let seq: Option<Vec<Bound<'_, PyAny>>> = if let Ok(t) = o.downcast::<PyTuple>() {
        Some(t.iter().collect())
    } else if let Ok(l) = o.downcast::<PyList>() {
        Some(l.iter().collect())
    } else {
        None
    };
    if let Some(items) = seq {
        if items.len() == 2 && items.iter().all(|x| x.extract::<f64>().is_ok()) {
            return Ok(vec![(
                extract_finite_f64("at[0]", &items[0])?,
                extract_finite_f64("at[1]", &items[1])?,
            )]);
        }
    }
    extract_2d_pairs("at", "(x, y)", o)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn do_knife(
    part: &Part,
    shape: &Bound<'_, PyAny>,
    on: &Bound<'_, PyAny>,
    at: Option<&Bound<'_, PyAny>>,
    depth: Option<&Bound<'_, PyAny>>,
    width: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let pts = extract_2d_pairs("shape", "(x, y)", shape)?;
    let s = face_sel(part, "on", on)?;
    let ats = extract_at_list(at)?;
    let d = extract_optional_finite_f64("depth", depth, 0.002)?;
    let w = extract_optional_finite_f64("width", width, 0.003)?;
    let m = extract_optional_material("material", material)?;
    let inner = knife(part, &pts, &s, &ats, d, w, m.as_ref()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_solidify(
    part: &Part,
    thickness: &Bound<'_, PyAny>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let t = extract_finite_f64("thickness", thickness)?;
    let m = extract_optional_material("material", material)?;
    let inner = solidify(part, t, m.as_ref()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn shade_mode(
    mode: Option<&Bound<'_, PyAny>>,
    crease: Option<&Bound<'_, PyAny>>,
) -> PyResult<ShadeMode> {
    let m = extract_optional_str("mode", mode)?.unwrap_or_else(|| "weighted".to_string());
    let c = match crease {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("crease", o)?),
    };
    ShadeMode::parse(&m, c).map_err(PyValueError::new_err)
}

/// If `path` is an edge selection, place `item` along it (`item.along(edges, ...)`); returns
/// `None` for an ordinary path (then `inset=`/`on=` must not be given).
#[allow(clippy::too_many_arguments)]
pub(crate) fn along_dispatch(
    item: SceneNode,
    path: &Bound<'_, PyAny>,
    count: Option<&Bound<'_, PyAny>>,
    spacing: Option<&Bound<'_, PyAny>>,
    inset_v: Option<&Bound<'_, PyAny>>,
    on: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<PyGroup>> {
    let Ok(sel) = path.extract::<PyRef<'_, PySelection>>() else {
        let given = |o: Option<&Bound<'_, PyAny>>| o.is_some_and(|x| !x.is_none());
        if given(inset_v) || given(on) {
            return Err(PyTypeError::new_err(
                "along: inset= and on= only apply when placing along edges (a part.edges(...) selection)",
            ));
        }
        return Ok(None);
    };
    let c = match count {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            let n = usize_arg("count", Some(o), 1)?;
            if n == 0 {
                return Err(PyValueError::new_err("count: invalid value 0; must be an integer >= 1"));
            }
            Some(n)
        }
    };
    let sp = match spacing {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("spacing", o)?),
    };
    let nm = extract_optional_str("name", name)?;
    along_edges(item, &sel, c, sp, inset_v, on, nm).map(Some)
}

/// `item.along(edges, spacing=, count=, inset=, on=, name=)` for a Part or Group item.
#[allow(clippy::too_many_arguments)]
pub(crate) fn along_edges(
    item: SceneNode,
    sel: &PySelection,
    count: Option<usize>,
    spacing: Option<f64>,
    inset_v: Option<&Bound<'_, PyAny>>,
    on: Option<&Bound<'_, PyAny>>,
    name: Option<String>,
) -> PyResult<PyGroup> {
    let ins = extract_optional_finite_f64("inset", inset_v, 0.0)?;
    let on_sel: Option<Selection> = match on {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(s) = o.extract::<PyRef<'_, PySelection>>() {
                Some(s.inner.clone())
            } else if o.is_instance_of::<PyString>() {
                // A face name on the part the edges came from.
                let nm = extract_str("on", o)?;
                let src = &sel.inner.source;
                let faces = select_faces_on_source(src, &nm)?;
                Some(faces)
            } else {
                return Err(PyTypeError::new_err(format!(
                    "on: got {} {}; expected a face selection or a face name",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let spots = edge_spots(&sel.inner, spacing, count, ins, on_sel.as_ref()).map_err(PyValueError::new_err)?;
    let inner = place_along_edges(&item, &spots, name).map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

fn select_faces_on_source(
    src: &std::sync::Arc<meshwright_core::edit::SelSource>,
    name: &str,
) -> PyResult<Selection> {
    // Rebuild a stand-in part from the snapshot so the named-face rule sees the same mesh.
    let part = src.mesh.clone().into_part_for_selection(src.transform);
    select_faces(&part, Some(name), None, 30.0).map_err(PyValueError::new_err)
}
