use std::collections::BTreeMap;

use meshwright_core::collision::{
    ColliderSpec, CollisionMode, PartCollisionKind, DEFAULT_MAX_COLLIDERS,
};
use meshwright_core::lod::LodConfig;
use meshwright_core::math::{Anchor, Direction, Vec3};
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyTuple};

use crate::{
    extract_anchor, extract_direction, extract_finite_f64, extract_move_kwargs,
    extract_optional_point_like, extract_optional_str, extract_point_like, extract_str, fmt_f64,
    repr_short, type_name, PyPart, PyPoint,
};

/// An immutable hand-made collision shape (`mw.collider(mw.box(...), name="counter_col")`).
#[pyclass(name = "Collider", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyCollider {
    pub(crate) inner: ColliderSpec,
}

#[pymethods]
impl PyCollider {
    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone().or_else(|| self.inner.shape.name.clone())
    }

    #[getter]
    fn kind(&self) -> Option<String> {
        self.inner.explicit_kind.map(|k| k.as_str().to_string())
    }

    #[getter]
    fn bounds(&self) -> (PyPoint, PyPoint) {
        let b = self.inner.bounds();
        (PyPoint::from_vec3(b.min), PyPoint::from_vec3(b.max))
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.bounds().size()
    }

    fn at(&self, anchor: &Bound<'_, PyAny>) -> PyResult<PyPoint> {
        let a = extract_anchor("anchor", anchor)?;
        Ok(PyPoint::from_vec3(self.inner.bounds().at(a)))
    }

    #[pyo3(signature = (**kwargs))]
    fn r#move(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        let delta = Vec3::new(right - left, up - down, front - back);
        Ok(Self {
            inner: self.inner.translate(delta),
        })
    }

    #[pyo3(signature = (anchor, *, at))]
    fn place(&self, anchor: &Bound<'_, PyAny>, at: &Bound<'_, PyAny>) -> PyResult<Self> {
        let a = extract_anchor("anchor", anchor)?;
        let target = extract_point_like("at", at)?;
        let current = self.inner.bounds().at(a);
        Ok(Self {
            inner: self.inner.translate(target.sub(current)),
        })
    }

    #[pyo3(signature = (angle, *, about=None, around=None))]
    fn turn(
        &self,
        angle: &Bound<'_, PyAny>,
        about: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("angle", angle)?;
        let dir = extract_direction("about", about)?;
        let pivot = match extract_optional_point_like("around", around)? {
            Some(p) => p,
            None => self.inner.bounds().center(),
        };
        Ok(Self {
            inner: self.inner.rotate_around(dir.unit_vec(), deg, pivot),
        })
    }

    fn named(&self, name: &Bound<'_, PyAny>) -> PyResult<Self> {
        let n = extract_str("name", name)?;
        let inner = ColliderSpec::new(self.inner.shape.clone(), Some(n), self.inner.explicit_kind)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (across=None, *, at=None, name=None))]
    fn mirrored(
        &self,
        across: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = match across {
            None => Direction::Right,
            Some(o) => {
                let s = extract_str("across", o)?;
                Direction::parse_for_arg("across", &s).map_err(PyValueError::new_err)?
            }
        };
        let origin = extract_optional_point_like("at", at)?.unwrap_or(Vec3::ZERO);
        let new_name = extract_optional_str("name", name)?;
        Ok(Self {
            inner: self.inner.reflect(dir, origin, new_name),
        })
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<PyObject> {
        let py = other.py();
        let eq = other
            .extract::<PyRef<'_, PyCollider>>()
            .map(|o| self.inner == o.inner)
            .unwrap_or(false);
        match op {
            CompareOp::Eq => Ok(eq.into_pyobject(py)?.to_owned().into_any().unbind()),
            CompareOp::Ne => Ok((!eq).into_pyobject(py)?.to_owned().into_any().unbind()),
            _ => Ok(py.NotImplemented()),
        }
    }

    fn __repr__(&self) -> String {
        let (w, h, d) = self.inner.bounds().size();
        format!(
            "Collider(name={:?}, kind={:?}, size=({}, {}, {}))",
            self.name(),
            self.kind(),
            fmt_f64(w),
            fmt_f64(h),
            fmt_f64(d),
        )
    }
}

/// Create a hand-made collision shape from a Part (`mw.collider(mw.box(...), name="counter_col")`).
#[pyfunction(signature = (shape, *, name=None, kind=None))]
pub fn collider(
    shape: &Bound<'_, PyAny>,
    name: Option<&Bound<'_, PyAny>>,
    kind: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyCollider> {
    let part = shape.extract::<PyRef<'_, PyPart>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "shape: got {} {}; expected a meshwright.Part (e.g. mw.box(...) or mw.cylinder(...))",
            type_name(shape),
            repr_short(shape)
        ))
    })?;
    let name_opt = extract_optional_str("name", name)?;
    let kind_opt = match extract_optional_str("kind", kind)? {
        Some(s) => Some(PartCollisionKind::parse(&s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let inner = ColliderSpec::new(part.inner.clone(), name_opt, kind_opt)
        .map_err(PyValueError::new_err)?;
    Ok(PyCollider { inner })
}

pub(crate) fn extract_part_collision_kind(obj: &Bound<'_, PyAny>) -> PyResult<PartCollisionKind> {
    let s = extract_str("kind", obj)?;
    PartCollisionKind::parse(&s).map_err(PyValueError::new_err)
}

pub(crate) fn extract_collision_mode(
    collision: Option<&Bound<'_, PyAny>>,
    max_colliders: Option<&Bound<'_, PyAny>>,
) -> PyResult<CollisionMode> {
    let max_shapes = match max_colliders {
        None => DEFAULT_MAX_COLLIDERS,
        Some(o) if o.is_none() => DEFAULT_MAX_COLLIDERS,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "max_colliders: got {} {}; expected a positive integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v <= 0 {
                return Err(PyValueError::new_err(format!(
                    "max_colliders: invalid value {v}; must be >= 1"
                )));
            }
            v as usize
        }
    };
    match collision {
        None => Ok(CollisionMode::None),
        Some(o) if o.is_none() => Ok(CollisionMode::None),
        Some(o) => {
            let s = extract_str("collision", o)?;
            match s.trim().to_ascii_lowercase().as_str() {
                "auto" => Ok(CollisionMode::Auto { max_shapes }),
                "none" | "off" => Ok(CollisionMode::None),
                _ => Err(PyValueError::new_err(format!(
                    "collision: invalid value {s:?}; expected 'auto', 'none', or None"
                ))),
            }
        }
    }
}

pub(crate) fn extract_optional_lod(
    lod: Option<&Bound<'_, PyAny>>,
    lod_distances: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<LodConfig>> {
    let Some(lo) = lod else {
        if lod_distances.is_some_and(|d| !d.is_none()) {
            return Err(PyValueError::new_err(
                "lod_distances: requires lod=[...] to be specified as well",
            ));
        }
        return Ok(None);
    };
    if lo.is_none() {
        if lod_distances.is_some_and(|d| !d.is_none()) {
            return Err(PyValueError::new_err(
                "lod_distances: requires lod=[...] to be specified as well",
            ));
        }
        return Ok(None);
    }
    let ratio_items: Vec<Bound<'_, PyAny>> = if let Ok(list) = lo.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = lo.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "lod: got {} {}; expected a list or tuple of ratios such as [1.0, 0.5, 0.25, 0.1]",
            type_name(lo),
            repr_short(lo)
        )));
    };
    let mut ratios = Vec::with_capacity(ratio_items.len());
    for (i, item) in ratio_items.iter().enumerate() {
        ratios.push(extract_finite_f64(&format!("lod[{i}]"), item)?);
    }
    let distances = match lod_distances {
        None => None,
        Some(d) if d.is_none() => None,
        Some(d) => {
            let dist_items: Vec<Bound<'_, PyAny>> = if let Ok(list) = d.downcast::<PyList>() {
                list.iter().collect()
            } else if let Ok(tup) = d.downcast::<PyTuple>() {
                tup.iter().collect()
            } else {
                return Err(PyTypeError::new_err(format!(
                    "lod_distances: got {} {}; expected a list or tuple of distances in metres",
                    type_name(d),
                    repr_short(d)
                )));
            };
            let mut ds = Vec::with_capacity(dist_items.len());
            for (i, item) in dist_items.iter().enumerate() {
                ds.push(extract_finite_f64(&format!("lod_distances[{i}]"), item)?);
            }
            Some(ds)
        }
    };
    let cfg = LodConfig::new(ratios, distances).map_err(PyValueError::new_err)?;
    Ok(Some(cfg))
}

pub(crate) fn extract_morph_scale(obj: &Bound<'_, PyAny>) -> PyResult<[f64; 3]> {
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        if tup.len() != 3 {
            return Err(PyValueError::new_err(format!(
                "scale: got tuple of length {} {}; expected a positive number or (sx, sy, sz)",
                tup.len(),
                repr_short(obj)
            )));
        }
        let sx = extract_finite_f64("scale[0]", &tup.get_item(0)?)?;
        let sy = extract_finite_f64("scale[1]", &tup.get_item(1)?)?;
        let sz = extract_finite_f64("scale[2]", &tup.get_item(2)?)?;
        return Ok([sx, sy, sz]);
    }
    if let Ok(list) = obj.downcast::<PyList>() {
        if list.len() != 3 {
            return Err(PyValueError::new_err(format!(
                "scale: got list of length {} {}; expected a positive number or (sx, sy, sz)",
                list.len(),
                repr_short(obj)
            )));
        }
        let sx = extract_finite_f64("scale[0]", &list.get_item(0)?)?;
        let sy = extract_finite_f64("scale[1]", &list.get_item(1)?)?;
        let sz = extract_finite_f64("scale[2]", &list.get_item(2)?)?;
        return Ok([sx, sy, sz]);
    }
    let s = extract_finite_f64("scale", obj)?;
    Ok([s, s, s])
}

pub(crate) fn extract_morph_anchor(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Anchor> {
    match obj {
        None => Ok(Anchor::parse("bottom").unwrap()),
        Some(o) if o.is_none() => Ok(Anchor::parse("bottom").unwrap()),
        Some(o) => extract_anchor("anchor", o),
    }
}

pub(crate) fn extract_optional_morph_tracks(
    morphs: Option<&Bound<'_, PyAny>>,
) -> PyResult<BTreeMap<String, Vec<(f64, f64)>>> {
    let mut out = BTreeMap::new();
    let Some(m) = morphs else {
        return Ok(out);
    };
    if m.is_none() {
        return Ok(out);
    }
    let dict = m.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err(format!(
            "morphs: got {} {}; expected a dict mapping morph name to [(time, weight), ...]",
            type_name(m),
            repr_short(m)
        ))
    })?;
    for (k_obj, v_obj) in dict.iter() {
        let name = extract_str("morphs key", &k_obj)?;
        let pairs: Vec<Bound<'_, PyAny>> = if let Ok(list) = v_obj.downcast::<PyList>() {
            list.iter().collect()
        } else if let Ok(tup) = v_obj.downcast::<PyTuple>() {
            tup.iter().collect()
        } else {
            return Err(PyTypeError::new_err(format!(
                "morphs[{name:?}]: got {} {}; expected a list/tuple of (time, weight) pairs",
                type_name(&v_obj),
                repr_short(&v_obj)
            )));
        };
        let mut keys = Vec::with_capacity(pairs.len());
        for (i, pair) in pairs.iter().enumerate() {
            let (t_obj, w_obj) = if let Ok(t) = pair.downcast::<PyTuple>() {
                if t.len() != 2 {
                    return Err(PyValueError::new_err(format!(
                        "morphs[{name:?}][{i}]: expected a (time, weight) pair, got length {}",
                        t.len()
                    )));
                }
                (t.get_item(0)?, t.get_item(1)?)
            } else if let Ok(l) = pair.downcast::<PyList>() {
                if l.len() != 2 {
                    return Err(PyValueError::new_err(format!(
                        "morphs[{name:?}][{i}]: expected a (time, weight) pair, got length {}",
                        l.len()
                    )));
                }
                (l.get_item(0)?, l.get_item(1)?)
            } else {
                return Err(PyTypeError::new_err(format!(
                    "morphs[{name:?}][{i}]: got {} {}; expected a (time, weight) 2-tuple",
                    type_name(pair),
                    repr_short(pair)
                )));
            };
            let t = extract_finite_f64(&format!("morphs[{name:?}][{i}][0]"), &t_obj)?;
            let w = extract_finite_f64(&format!("morphs[{name:?}][{i}][1]"), &w_obj)?;
            keys.push((t, w));
        }
        out.insert(name, keys);
    }
    Ok(out)
}

pub(crate) fn register_game_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyCollider>()?;
    m.add_function(wrap_pyfunction!(collider, m)?)?;
    Ok(())
}
