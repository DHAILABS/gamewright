//! Slice 22 bindings: `part.push/pull/inflate/pinch`, `mw.lattice(...)` with `Lattice`,
//! `part.deform(...)` / `group.deform(...)`, `part.wrap_onto(...)` and `mw.band_around(...)`.

use meshwright_core::deform::{
    band_around as core_band_around, deform_group, deform_part, inflate, node_world_bounds,
    node_world_triangles, pinch, push_pull, Falloff, Lattice, PointPick, Spot,
};
use meshwright_core::math::{Direction, Vec3};
use meshwright_core::scene::SceneNode;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString, PyTuple};

use crate::edit_py::{face_sel, PySelection};
use crate::{
    extract_color_and_material, extract_finite_f64, extract_move_kwargs, extract_optional_direction,
    extract_optional_finite_f64, extract_optional_point_like, extract_optional_str, extract_point_like,
    extract_str, repr_short, type_name, PyGroup, PyPart, PyPoint,
};

fn falloff_arg(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Falloff> {
    match extract_optional_str("falloff", obj)? {
        None => Ok(Falloff::Smooth),
        Some(s) => Falloff::parse(&s).map_err(PyValueError::new_err),
    }
}

fn dir_vec(d: Option<Direction>) -> Option<Vec3> {
    d.map(|d| d.unit_vec())
}

/// A shape argument (`Part` or `Group`) as a scene node.
fn shape_node(arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<SceneNode> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        return Ok(SceneNode::Part(p.inner.clone()));
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        return Ok(SceneNode::Group(g.inner.clone()));
    }
    Err(PyTypeError::new_err(format!(
        "{arg}: got {} {}; expected a Part or Group",
        type_name(obj),
        repr_short(obj)
    )))
}

fn spot_arg(part: &PyPart, obj: &Bound<'_, PyAny>) -> PyResult<Spot> {
    if obj.extract::<PyRef<'_, PySelection>>().is_ok() || obj.is_instance_of::<PyString>() {
        let sel = face_sel(&part.inner, "at", obj)?;
        return Ok(Spot::Faces(sel));
    }
    Ok(Spot::Point(extract_point_like("at", obj)?))
}

pub(crate) fn do_push_pull(
    part: &PyPart,
    at: &Bound<'_, PyAny>,
    radius: Option<&Bound<'_, PyAny>>,
    depth: &Bound<'_, PyAny>,
    falloff: Option<&Bound<'_, PyAny>>,
    toward: Option<&Bound<'_, PyAny>>,
    out: bool,
) -> PyResult<PyPart> {
    let spot = spot_arg(part, at)?;
    let r = match (&spot, radius) {
        (Spot::Point(_), None) => {
            return Err(PyTypeError::new_err(
                "radius: required when at is a point (the dent's radius in metres)",
            ))
        }
        (_, r) => extract_optional_finite_f64("radius", r, 0.0)?,
    };
    let d = extract_finite_f64("depth", depth)?;
    let f = falloff_arg(falloff)?;
    let tw = dir_vec(extract_optional_direction("toward", toward)?);
    let inner = push_pull(&part.inner, &spot, r, d, f, tw, out).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_inflate(
    part: &PyPart,
    amount: &Bound<'_, PyAny>,
    where_: Option<&Bound<'_, PyAny>>,
    radius: Option<&Bound<'_, PyAny>>,
    falloff: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let a = extract_finite_f64("amount", amount)?;
    let sel = match where_ {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(face_sel(&part.inner, "where", o)?),
    };
    let r = extract_optional_finite_f64("radius", radius, 0.0)?;
    let f = falloff_arg(falloff)?;
    let inner = inflate(&part.inner, a, sel.as_ref(), r, f).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_pinch(
    part: &PyPart,
    at: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    amount: &Bound<'_, PyAny>,
    around: Option<&Bound<'_, PyAny>>,
    falloff: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let p = extract_point_like("at", at)?;
    let r = extract_finite_f64("radius", radius)?;
    let a = extract_finite_f64("amount", amount)?;
    let ax = dir_vec(extract_optional_direction("around", around)?);
    let f = falloff_arg(falloff)?;
    let inner = pinch(&part.inner, p, r, a, f, ax).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn lattice_of(obj: &Bound<'_, PyAny>) -> PyResult<Lattice> {
    if let Ok(l) = obj.extract::<PyRef<'_, PyLattice>>() {
        return Ok(l.inner.clone());
    }
    Err(PyTypeError::new_err(format!(
        "lattice: got {} {}; expected a Lattice from mw.lattice(part, divisions=(3, 3, 3))",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn do_deform_part(part: &PyPart, lattice: &Bound<'_, PyAny>) -> PyResult<PyPart> {
    let lat = lattice_of(lattice)?;
    let inner = deform_part(&part.inner, &lat).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn do_deform_group(group: &PyGroup, lattice: &Bound<'_, PyAny>) -> PyResult<PyGroup> {
    let lat = lattice_of(lattice)?;
    let inner = deform_group(&group.inner, &lat).map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

pub(crate) fn do_wrap_onto(
    part: &PyPart,
    target: &Bound<'_, PyAny>,
    offset: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let node = shape_node("target", target)?;
    let off = extract_optional_finite_f64("offset", offset, 0.0005)?;
    let tris = node_world_triangles(&node);
    let inner = meshwright_core::deform::wrap_onto(&part.inner, &tris, off).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

fn pick_arg(obj: &Bound<'_, PyAny>) -> PyResult<PointPick> {
    if obj.is_instance_of::<PyString>() {
        return Ok(PointPick::Named(extract_str("which", obj)?));
    }
    let items: Option<Vec<Bound<'_, PyAny>>> = if let Ok(t) = obj.downcast::<PyTuple>() {
        Some(t.iter().collect())
    } else if let Ok(l) = obj.downcast::<PyList>() {
        Some(l.iter().collect())
    } else {
        None
    };
    if let Some(items) = items {
        if items.len() == 3 {
            let mut ix = [None, None, None];
            for (k, it) in items.iter().enumerate() {
                if it.is_none() {
                    continue;
                }
                if it.is_instance_of::<PyBool>() || !it.is_instance_of::<PyInt>() {
                    return Err(PyTypeError::new_err(format!(
                        "which[{k}]: got {} {}; expected a point index (0, 1, ...) or None for every point that way",
                        type_name(it),
                        repr_short(it)
                    )));
                }
                let v: i64 = it.extract()?;
                if v < 0 {
                    return Err(PyValueError::new_err(format!("which[{k}]: invalid index {v}; must be >= 0")));
                }
                ix[k] = Some(v as usize);
            }
            return Ok(PointPick::Index(ix));
        }
    }
    Err(PyTypeError::new_err(format!(
        "which: got {} {}; expected an index tuple (i, j, k) counted from right, bottom, back (None means every point that way) or a name such as 'top' or 'top_left'",
        type_name(obj),
        repr_short(obj)
    )))
}

/// A box of control points round a part or group, from `mw.lattice(...)`. Immutable: each move
/// returns a new lattice.
#[pyclass(name = "Lattice", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyLattice {
    pub(crate) inner: Lattice,
}

#[pymethods]
impl PyLattice {
    /// Points along left-right, up and front-back.
    #[getter]
    fn divisions(&self) -> (usize, usize, usize) {
        (self.inner.dims[0], self.inner.dims[1], self.inner.dims[2])
    }

    /// Move the picked points: `move_point((1, 3, 1), up=0.05)` or `move_point("top", left=0.1)`.
    #[pyo3(signature = (which, **kwargs))]
    fn move_point(&self, which: &Bound<'_, PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let pick = pick_arg(which)?;
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        let d = Vec3::new(left - right, up - down, front - back);
        let inner = self.inner.moved(&pick, d).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Scale the picked points about their centre (or `around`): one factor or one per axis.
    #[pyo3(signature = (which, x, y=None, z=None, *, around=None))]
    fn scale_points(
        &self,
        which: &Bound<'_, PyAny>,
        x: &Bound<'_, PyAny>,
        y: Option<&Bound<'_, PyAny>>,
        z: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let pick = pick_arg(which)?;
        let fx = extract_finite_f64("x", x)?;
        let (fy, fz) = match (y, z) {
            (None, None) => (fx, fx),
            _ => (
                extract_optional_finite_f64("y", y, 1.0)?,
                extract_optional_finite_f64("z", z, 1.0)?,
            ),
        };
        let c = extract_optional_point_like("around", around)?;
        let inner = self.inner.scaled(&pick, Vec3::new(fx, fy, fz), c).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Where the point `(i, j, k)` is now.
    fn point(&self, which: &Bound<'_, PyAny>) -> PyResult<PyPoint> {
        let pick = pick_arg(which)?;
        let ids = self.inner.pick(&pick).map_err(PyValueError::new_err)?;
        if ids.len() != 1 {
            return Err(PyValueError::new_err(format!(
                "which: picks {} points; point() needs exactly one (give every index)",
                ids.len()
            )));
        }
        Ok(PyPoint::from_vec3(self.inner.points[ids[0]]))
    }

    fn __repr__(&self) -> String {
        let [a, b, c] = self.inner.dims;
        let moved = if self.inner.is_rest() { "False" } else { "True" };
        format!("Lattice(divisions=({a}, {b}, {c}), moved={moved})")
    }
}

/// `mw.lattice(shape, divisions=(2, 2, 2))`: a lattice round a part's or group's bounds.
#[pyfunction]
#[pyo3(signature = (shape, divisions=None))]
fn lattice(shape: &Bound<'_, PyAny>, divisions: Option<&Bound<'_, PyAny>>) -> PyResult<PyLattice> {
    let node = shape_node("shape", shape)?;
    let dims = match divisions {
        None => [2, 2, 2],
        Some(o) if o.is_none() => [2, 2, 2],
        Some(o) => {
            let v: Vec<i64> = o.extract().map_err(|_| {
                PyTypeError::new_err(format!(
                    "divisions: got {} {}; expected three point counts (across, up, front-back) such as (3, 4, 3)",
                    type_name(o),
                    repr_short(o)
                ))
            })?;
            if v.len() != 3 || v.iter().any(|&x| x < 0) {
                return Err(PyValueError::new_err(format!(
                    "divisions: got {v:?}; expected three point counts (across, up, front-back) such as (3, 4, 3)"
                )));
            }
            [v[0] as usize, v[1] as usize, v[2] as usize]
        }
    };
    let bounds = node_world_bounds(&node);
    let inner = Lattice::around(bounds, dims).map_err(PyValueError::new_err)?;
    Ok(PyLattice { inner })
}

/// `mw.band_around(shape, at, width, thickness, *, color=, material=, offset=0.0005, about="up", name=None)`.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
#[pyo3(signature = (shape, at, width, thickness, *, color=None, material=None, offset=None, about=None, sides=None, name=None))]
fn band_around(
    shape: &Bound<'_, PyAny>,
    at: &Bound<'_, PyAny>,
    width: &Bound<'_, PyAny>,
    thickness: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    offset: Option<&Bound<'_, PyAny>>,
    about: Option<&Bound<'_, PyAny>>,
    sides: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let node = shape_node("shape", shape)?;
    let h = extract_finite_f64("at", at)?;
    let w = extract_finite_f64("width", width)?;
    let t = extract_finite_f64("thickness", thickness)?;
    let (c, m) = extract_color_and_material(color, material)?;
    let off = extract_optional_finite_f64("offset", offset, 0.0005)?;
    let ax = extract_optional_direction("about", about)?.unwrap_or(Direction::Up);
    let segs = match sides {
        None => 96,
        Some(o) if o.is_none() => 96,
        Some(o) => {
            let v: i64 = o.extract().map_err(|_| PyTypeError::new_err("sides: expected an integer (8 or more)"))?;
            if v < 8 {
                return Err(PyValueError::new_err(format!("sides: invalid value {v}; must be at least 8")));
            }
            v as usize
        }
    };
    let nm = extract_optional_str("name", name)?;
    let inner = core_band_around(&node, h, w, t, off, ax, c, m, nm, segs).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub fn register_deform_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyLattice>()?;
    m.add_function(wrap_pyfunction!(lattice, m)?)?;
    m.add_function(wrap_pyfunction!(band_around, m)?)?;
    Ok(())
}
