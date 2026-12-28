//! Slice 28 bindings: `mw.asset(..., rigs=[...])`, `part.scale(...)` / `group.scale(...)`,
//! and the glb weld/pack helpers used by the worker (`pack="web"`).

use meshwright_core::math::Vec3;
use meshwright_core::scene::SceneNode;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyTuple};

use crate::rig_py::PySkeleton;
use crate::{extract_point_like, repr_short, type_name};

/// Append the skeletons of `rigs=[...]` to the asset's children.
pub(crate) fn push_rigs(
    rigs: Option<&Bound<'_, PyAny>>,
    out: &mut Vec<SceneNode>,
) -> PyResult<()> {
    let Some(obj) = rigs else {
        return Ok(());
    };
    if obj.is_none() {
        return Ok(());
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = obj.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = obj.downcast::<PyTuple>() {
        tup.iter().collect()
    } else if obj.extract::<PyRef<'_, PySkeleton>>().is_ok() {
        vec![obj.clone()]
    } else {
        return Err(PyTypeError::new_err(format!(
            "rigs: got {} {}; expected a list of Skeletons from mw.skeleton(...)",
            type_name(obj),
            repr_short(obj)
        )));
    };
    for (i, item) in items.iter().enumerate() {
        let Ok(sk) = item.extract::<PyRef<'_, PySkeleton>>() else {
            return Err(PyTypeError::new_err(format!(
                "rigs[{i}]: got {} {}; expected a Skeleton from mw.skeleton(...)",
                type_name(item),
                repr_short(item)
            )));
        };
        let already = out.iter().any(|n| match n {
            SceneNode::Skeleton(s) => s.name == sk.inner.name,
            _ => false,
        });
        if already {
            return Err(PyValueError::new_err(format!(
                "rigs[{i}]: skeleton {:?} is passed twice (as a part and in rigs=); pass it once",
                sk.inner.name
            )));
        }
        out.push(SceneNode::Skeleton(sk.inner.clone()));
    }
    Ok(())
}

/// Parse `scale(x, y=None, z=None, *, around=None)` into factors and an optional pivot.
pub(crate) fn extract_scale_args(
    x: &Bound<'_, PyAny>,
    y: Option<&Bound<'_, PyAny>>,
    z: Option<&Bound<'_, PyAny>>,
    around: Option<&Bound<'_, PyAny>>,
) -> PyResult<(Vec3, Option<Vec3>)> {
    let num = |label: &str, o: &Bound<'_, PyAny>| -> PyResult<f64> {
        let v: f64 = o.extract().map_err(|_| {
            PyTypeError::new_err(format!(
                "scale: {label} got {} {}; expected a positive number",
                type_name(o),
                repr_short(o)
            ))
        })?;
        Ok(v)
    };
    let fx = num("x", x)?;
    let (fy, fz) = match (y, z) {
        (None, None) => (fx, fx),
        (Some(a), Some(b)) if !a.is_none() && !b.is_none() => (num("y", a)?, num("z", b)?),
        _ => {
            return Err(PyValueError::new_err(
                "scale: pass one factor (uniform) or three (x, y, z)",
            ))
        }
    };
    let pivot = match around {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_point_like("around", o)?),
    };
    Ok((Vec3::new(fx, fy, fz), pivot))
}

/// `meshwright._core._weld_glb(data) -> bytes`: weld identical corners (already done by every
/// export; exposed for tests and for packing glbs made by older engines).
#[pyfunction]
fn _weld_glb<'py>(py: Python<'py>, data: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
    let out = meshwright_core::glb_pack::weld_glb(data).map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &out))
}

/// `meshwright._core._pack_glb(data, mode="web", jpeg_quality=88) -> (bytes, dict)`.
#[pyfunction]
#[pyo3(signature = (data, mode="web", jpeg_quality=None))]
fn _pack_glb<'py>(
    py: Python<'py>,
    data: &[u8],
    mode: &str,
    jpeg_quality: Option<u8>,
) -> PyResult<(Bound<'py, PyBytes>, Bound<'py, PyDict>)> {
    if mode != "web" {
        return Err(PyValueError::new_err(format!(
            "pack: unknown mode {mode:?}; expected 'web'"
        )));
    }
    let q = jpeg_quality.unwrap_or(meshwright_core::glb_pack::WEB_JPEG_QUALITY);
    let (out, stats) =
        meshwright_core::glb_pack::pack_web_glb(data, q).map_err(PyValueError::new_err)?;
    let d = PyDict::new(py);
    d.set_item("mode", "web")?;
    d.set_item("bytes_before", stats.bytes_before)?;
    d.set_item("bytes_after", stats.bytes_after)?;
    d.set_item("vertices", stats.vertices)?;
    d.set_item("normal_maps_jpeg", stats.normal_maps_jpeg)?;
    d.set_item("jpeg_quality", q)?;
    d.set_item("tangents_dropped", stats.tangents_dropped)?;
    Ok((PyBytes::new(py, &out), d))
}

/// `meshwright._core._glb_corners(a, b) -> dict`: compare two glbs triangle corner by triangle
/// corner through their index buffers (for tests: a welded glb must equal the unwelded one).
/// Keys: `same` (every primitive's corners byte-identical, in order), `corners`, `vertices_a`,
/// `vertices_b`.
#[pyfunction]
fn _glb_corners<'py>(py: Python<'py>, a: &[u8], b: &[u8]) -> PyResult<Bound<'py, PyDict>> {
    use meshwright_core::glb_pack::{expanded_corner_bytes, vertex_count};
    let ca = expanded_corner_bytes(a).map_err(PyValueError::new_err)?;
    let cb = expanded_corner_bytes(b).map_err(PyValueError::new_err)?;
    let d = PyDict::new(py);
    d.set_item("same", ca == cb)?;
    d.set_item("corners", ca.iter().map(Vec::len).sum::<usize>())?;
    d.set_item("vertices_a", vertex_count(a).map_err(PyValueError::new_err)?)?;
    d.set_item("vertices_b", vertex_count(b).map_err(PyValueError::new_err)?)?;
    Ok(d)
}

pub(crate) fn register_duel_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_glb_corners, m)?)?;
    m.add_function(wrap_pyfunction!(_weld_glb, m)?)?;
    m.add_function(wrap_pyfunction!(_pack_glb, m)?)?;
    Ok(())
}
