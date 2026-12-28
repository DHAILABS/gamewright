//! Slice 9c bindings: `_pose_plant` (used by `Pose.plant` in `meshwright/_poses.py`).

use meshwright_core::math::Vec3;
use meshwright_core::plant::plant_pose;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use crate::rig_py::{PyPose, PySkeleton};
use crate::{extract_point_like, extract_str, repr_short, type_name};

#[pyfunction]
#[pyo3(signature = (pose, skeleton, feet, root=None))]
fn _pose_plant(
    pose: &Bound<'_, PyAny>,
    skeleton: &Bound<'_, PyAny>,
    feet: &Bound<'_, PyAny>,
    root: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPose> {
    let p = pose.extract::<PyRef<'_, PyPose>>().map_err(|_| {
        PyTypeError::new_err(format!("pose: got {} {}; expected meshwright.Pose", type_name(pose), repr_short(pose)))
    })?;
    let sk = skeleton.extract::<PyRef<'_, PySkeleton>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "rig: got {} {}; expected meshwright.Skeleton",
            type_name(skeleton),
            repr_short(skeleton)
        ))
    })?;
    let items: Vec<Bound<'_, PyAny>> = if let Ok(l) = feet.downcast::<PyList>() {
        l.iter().collect()
    } else if let Ok(t) = feet.downcast::<PyTuple>() {
        t.iter().collect()
    } else {
        return Err(PyTypeError::new_err("feet: expected a list of (bone name, (x, y, z) move) pairs"));
    };
    let mut parsed: Vec<(String, Vec3)> = Vec::with_capacity(items.len());
    for it in items {
        let pair = it
            .downcast::<PyTuple>()
            .map_err(|_| PyTypeError::new_err("feet: expected (bone name, (x, y, z) move) pairs"))?;
        if pair.len() != 2 {
            return Err(PyTypeError::new_err("feet: expected (bone name, (x, y, z) move) pairs"));
        }
        let name = extract_str("feet", &pair.get_item(0)?)?;
        let mv = extract_point_like("feet", &pair.get_item(1)?)?;
        parsed.push((name, mv));
    }
    let root_v = match root {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_point_like("root", o)?),
    };
    let inner = plant_pose(&sk.inner, &p.inner, &parsed, root_v).map_err(PyValueError::new_err)?;
    Ok(PyPose { inner })
}

#[pyfunction]
fn _pose_between(p0: PyRef<'_, PyPose>, p1: PyRef<'_, PyPose>, u: f64, skeleton: PyRef<'_, PySkeleton>) -> PyPose {
    PyPose {
        inner: meshwright_core::plant::pose_between(&skeleton.inner, &p0.inner, &p1.inner, u),
    }
}

#[pyfunction]
fn _pose_bone_offsets(
    pose: PyRef<'_, PyPose>,
    skeleton: PyRef<'_, PySkeleton>,
    names: Vec<String>,
) -> PyResult<Vec<(f64, f64, f64)>> {
    let offs = meshwright_core::plant::bone_offsets(&skeleton.inner, &pose.inner, &names).map_err(PyValueError::new_err)?;
    Ok(offs.into_iter().map(|v| (v.x, v.y, v.z)).collect())
}

/// `section(..., w_along="left")`: the same section with its width along a named direction.
#[pyfunction]
fn _section_w_along(section: PyRef<'_, crate::rig_py::PySection>, w_along: &str) -> PyResult<crate::rig_py::PySection> {
    let inner = section.inner.with_w_along(w_along).map_err(PyValueError::new_err)?;
    Ok(crate::rig_py::PySection { inner })
}

/// `mw.image(..., grain="along")`: the same image with its grain along a path.
#[pyfunction]
fn _image_grain_along(image: PyRef<'_, crate::PyImage>) -> crate::PyImage {
    let mut inner = image.inner.clone();
    inner.grain_along = true;
    crate::PyImage { inner }
}

/// `--only "skull, jaw*"`: the asset with only the named parts and groups (for views).
#[pyfunction]
fn _asset_only(asset: PyRef<'_, crate::PyAsset>, only: &str) -> PyResult<crate::PyAsset> {
    let inner = meshwright_core::only::asset_only(&asset.inner, only).map_err(PyValueError::new_err)?;
    Ok(crate::PyAsset { inner, library: asset.library.clone() })
}

pub(crate) fn register_plant_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_asset_only, m)?)?;
    m.add_function(wrap_pyfunction!(_section_w_along, m)?)?;
    m.add_function(wrap_pyfunction!(_image_grain_along, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_plant, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_between, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_bone_offsets, m)?)?;
    Ok(())
}
