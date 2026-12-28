//! Slice 32b: `mw.asset(..., apart=...)`: `True` for the asset's own items, a group name or a
//! list of group names for those groups' items (see `meshwright_core::apart`).

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyList, PyString, PyTuple};

use meshwright_core::apart::ApartSpec;

pub fn extract_apart(v: Option<&Bound<'_, PyAny>>) -> PyResult<ApartSpec> {
    let Some(v) = v else {
        return Ok(ApartSpec::default());
    };
    if v.is_none() {
        return Ok(ApartSpec::default());
    }
    if let Ok(b) = v.downcast::<PyBool>() {
        return Ok(ApartSpec { all: b.is_true(), groups: Vec::new() });
    }
    if let Ok(s) = v.downcast::<PyString>() {
        return Ok(ApartSpec { all: false, groups: vec![s.to_str()?.to_string()] });
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(l) = v.downcast::<PyList>() {
        l.iter().collect()
    } else if let Ok(t) = v.downcast::<PyTuple>() {
        t.iter().collect()
    } else {
        return Err(PyTypeError::new_err(
            "apart: expected True, a group name or a list of group names",
        ));
    };
    let mut groups = Vec::with_capacity(items.len());
    for it in items {
        let s = it.downcast::<PyString>().map_err(|_| {
            PyTypeError::new_err("apart: expected True, a group name or a list of group names")
        })?;
        groups.push(s.to_str()?.to_string());
    }
    Ok(ApartSpec { all: false, groups })
}
