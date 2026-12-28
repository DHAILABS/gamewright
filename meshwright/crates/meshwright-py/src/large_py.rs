//! Slice 35 bindings: `part.texels(...)`, `part.copy()`, the same on groups, and
//! `mw.asset(texel_density=, texture_size=, interior=)`.

use meshwright_core::scene::{Group, Part};
use meshwright_core::texels::{self, LargeSet};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt};

use crate::{extract_finite_f64, extract_optional_str};

fn opt_weight(weight: Option<&Bound<'_, PyAny>>) -> PyResult<Option<f64>> {
    match weight {
        Some(o) if !o.is_none() => {
            if o.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err("texels: weight must be a number (0 to 16), got a bool"));
            }
            let w = extract_finite_f64("weight", o)?;
            texels::validate_texel_weight(w).map(Some).map_err(PyValueError::new_err)
        }
        _ => Ok(None),
    }
}

fn opt_share(share: Option<&Bound<'_, PyAny>>) -> PyResult<Option<bool>> {
    match share {
        Some(o) if !o.is_none() => {
            if !o.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err("texels: share must be True or False"));
            }
            Ok(Some(o.extract::<bool>()?))
        }
        _ => Ok(None),
    }
}

pub(crate) fn part_texels(part: &Part, weight: Option<&Bound<'_, PyAny>>, share: Option<&Bound<'_, PyAny>>) -> PyResult<Part> {
    let w = opt_weight(weight)?;
    let s = opt_share(share)?;
    if w.is_none() && s.is_none() {
        return Err(PyValueError::new_err(
            "texels: give weight= (2 for parts seen close, 0 for faces nobody sees) or share=False",
        ));
    }
    texels::part_with_texels(part, w, s).map_err(PyValueError::new_err)
}

pub(crate) fn group_texels(g: &Group, weight: Option<&Bound<'_, PyAny>>, share: Option<&Bound<'_, PyAny>>) -> PyResult<Group> {
    let w = opt_weight(weight)?;
    let s = opt_share(share)?;
    if w.is_none() && s.is_none() {
        return Err(PyValueError::new_err(
            "texels: give weight= (2 for parts seen close, 0 for faces nobody sees) or share=False",
        ));
    }
    texels::group_with_texels(g, w, s).map_err(PyValueError::new_err)
}

pub(crate) fn part_copy(part: &Part, name: Option<&Bound<'_, PyAny>>) -> PyResult<Part> {
    let n = extract_optional_str("name", name)?;
    if let Some(ref s) = n {
        meshwright_core::scene::validate_name("name", s).map_err(PyValueError::new_err)?;
    }
    Ok(texels::part_copy(part, n))
}

pub(crate) fn group_copy(g: &Group, name: Option<&Bound<'_, PyAny>>) -> PyResult<Group> {
    let n = extract_optional_str("name", name)?;
    if let Some(ref s) = n {
        meshwright_core::scene::validate_name("name", s).map_err(PyValueError::new_err)?;
    }
    texels::group_copy(g, n).map_err(PyValueError::new_err)
}

/// `mw.asset(..., texel_density=None, texture_size=None, interior=False)`.
pub(crate) fn extract_large_set(
    texel_density: Option<&Bound<'_, PyAny>>,
    texture_size: Option<&Bound<'_, PyAny>>,
    interior: Option<&Bound<'_, PyAny>>,
) -> PyResult<LargeSet> {
    let mut out = LargeSet::default();
    if let Some(o) = texel_density {
        if !o.is_none() {
            if o.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err("texel_density: expected px per metre (a number), got a bool"));
            }
            let d = extract_finite_f64("texel_density", o)?;
            out.texel_density = Some(texels::validate_texel_density(d).map_err(PyValueError::new_err)?);
        }
    }
    if let Some(o) = texture_size {
        if !o.is_none() {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(
                    "texture_size: expected a whole number of pixels (512, 1024 or 2048)",
                ));
            }
            let v: i64 = o.extract()?;
            if v <= 0 || v > u32::MAX as i64 {
                return Err(PyValueError::new_err(format!(
                    "texture_size: {v} is not a sheet size; give 256, 512, 1024 or 2048"
                )));
            }
            out.texture_size = Some(texels::validate_texture_size(v as u32).map_err(PyValueError::new_err)?);
        }
    }
    if let Some(o) = interior {
        if !o.is_none() {
            let usage = "interior: expected True, False, or a list of points to look from, such as [(0, 1.6, 2)]";
            if o.is_instance_of::<PyBool>() {
                out.interior = o.extract::<bool>()?;
            } else if o.is_instance_of::<pyo3::types::PyString>() {
                return Err(PyTypeError::new_err(usage));
            } else {
                let items: Vec<Bound<'_, PyAny>> = o
                    .try_iter()
                    .map_err(|_| PyTypeError::new_err(usage))?
                    .collect::<PyResult<_>>()?;
                if items.is_empty() || items.len() > texels::MAX_INTERIOR_EYES {
                    return Err(PyValueError::new_err(format!(
                        "interior: give 1 to {} points to look from, got {}",
                        texels::MAX_INTERIOR_EYES,
                        items.len()
                    )));
                }
                for it in &items {
                    let p = crate::extract_point_like("interior", it).map_err(|_| PyTypeError::new_err(usage))?;
                    if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
                        return Err(PyValueError::new_err(usage));
                    }
                    out.eyes.push([p.x, p.y, p.z]);
                }
                out.interior = true;
            }
        }
    }
    Ok(out)
}
