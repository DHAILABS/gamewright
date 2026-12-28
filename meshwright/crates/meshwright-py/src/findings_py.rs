//! Slice 11b bindings: `part.fill(...)` (filling a vessel) and `mw.curved_roof(...)`.

use meshwright_core::curved_roof::{curved_roof as build_curved_roof, CurvedRoofSpec};
use meshwright_core::fill::{fill_vessel, FillLevel, FillSpec, FILL_GAP_M};
use meshwright_core::scene::Part;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;

use crate::{
    extract_bool, extract_color_and_material, extract_finite_f64, extract_optional_str, PyPart,
};

fn opt_f64(name: &str, o: Option<&Bound<'_, PyAny>>) -> PyResult<Option<f64>> {
    match o {
        Some(v) if !v.is_none() => Ok(Some(extract_finite_f64(name, v)?)),
        _ => Ok(None),
    }
}

fn opt_count(name: &str, o: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    match o {
        Some(v) if !v.is_none() => {
            if v.is_instance_of::<pyo3::types::PyBool>() {
                return Err(PyTypeError::new_err(format!("curved_roof: {name} must be a whole number, got a bool")));
            }
            let n: i64 = v
                .extract()
                .map_err(|_| PyTypeError::new_err(format!("curved_roof: {name} must be a whole number")))?;
            if n < 1 {
                return Err(PyValueError::new_err(format!("curved_roof: {name} must be at least 1, got {n}")));
            }
            Ok(Some(n as usize))
        }
        _ => Ok(None),
    }
}

/// `mw.curved_roof(width, height, *, depth=None, sides=4, upturn=None, curve=0.4, flare=0.1,
/// thickness=None, top=None, segments=None, rings=None, color=None, material=None, name=None)`.
#[pyfunction(signature = (width, height, *, depth=None, sides=None, upturn=None, curve=None, flare=None, thickness=None, top=None, segments=None, rings=None, color=None, material=None, name=None))]
#[allow(clippy::too_many_arguments)]
pub fn curved_roof(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    depth: Option<&Bound<'_, PyAny>>,
    sides: Option<&Bound<'_, PyAny>>,
    upturn: Option<&Bound<'_, PyAny>>,
    curve: Option<&Bound<'_, PyAny>>,
    flare: Option<&Bound<'_, PyAny>>,
    thickness: Option<&Bound<'_, PyAny>>,
    top: Option<&Bound<'_, PyAny>>,
    segments: Option<&Bound<'_, PyAny>>,
    rings: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let (color, mat) = extract_color_and_material(color, material)?;
    let spec = CurvedRoofSpec {
        width: extract_finite_f64("width", width)?,
        height: extract_finite_f64("height", height)?,
        depth: opt_f64("depth", depth)?,
        sides: opt_count("sides", sides)?.unwrap_or(4),
        upturn: opt_f64("upturn", upturn)?,
        curve: opt_f64("curve", curve)?.unwrap_or(0.4),
        flare: opt_f64("flare", flare)?.unwrap_or(0.1),
        thickness: opt_f64("thickness", thickness)?,
        top: opt_f64("top", top)?,
        segments: opt_count("segments", segments)?,
        rings: opt_count("rings", rings)?,
        material: mat,
        color,
        name: extract_optional_str("name", name)?,
    };
    let inner = build_curved_roof(&spec).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn register_findings_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(curved_roof, m)?)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn do_fill(
    part: &Part,
    level: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    meniscus: Option<&Bound<'_, PyAny>>,
    gap: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let opt = |n: &str, o: Option<&Bound<'_, PyAny>>| -> PyResult<Option<f64>> {
        match o {
            Some(v) if !v.is_none() => Ok(Some(extract_finite_f64(n, v)?)),
            _ => Ok(None),
        }
    };
    let level = opt("level", level)?;
    let height = opt("height", height)?;
    let lvl = match (level, height) {
        (Some(_), Some(_)) => {
            return Err(PyValueError::new_err("fill: pass level= (a fraction) or height= (metres), not both"))
        }
        (Some(f), None) => FillLevel::Fraction(f),
        (None, Some(h)) => FillLevel::Height(h),
        (None, None) => {
            return Err(PyValueError::new_err(
                "fill: pass level= (a fraction of the inside height, e.g. 0.66) or height= (metres above the inner floor)",
            ))
        }
    };
    let (color, mat) = extract_color_and_material(color, material)?;
    let meniscus = extract_bool("meniscus", meniscus, false)?;
    let gap = opt("gap", gap)?.unwrap_or(FILL_GAP_M);
    let name = extract_optional_str("name", name)?;
    let spec = FillSpec { level: lvl, material: mat, color, meniscus, gap, name };
    let (inner, _) = fill_vessel(part, &spec).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}
