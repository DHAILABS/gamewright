//! Slice 38b: an Asset given where parts go becomes a Group (`meshwright_core::nest`).
//!
//! Each conversion is recorded for the build (`_nested_assets`), so the worker can fold advice
//! warnings on parts that came from a library entry into one per entry and kind.

use std::sync::Mutex;

use meshwright_core::scene::{Group, SceneNode};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::{extract_optional_str, PyAsset, PyGroup, PyPart};

#[derive(Debug, Clone)]
struct Record {
    group: String,
    asset: String,
    library: Option<String>,
    names: Vec<String>,
}

static NESTED: Mutex<Vec<Record>> = Mutex::new(Vec::new());

pub(crate) fn reset() {
    if let Ok(mut g) = NESTED.lock() {
        g.clear();
    }
}

/// The asset as a Group named `name` (else the asset's name); records it and passes its
/// allowances and expectations on to the asset being built.
pub(crate) fn asset_to_group(a: &PyAsset, name: Option<String>) -> PyResult<Group> {
    let n = name.unwrap_or_else(|| a.inner.name.clone());
    let nested = meshwright_core::nest::asset_as_group(&a.inner, &n).map_err(PyValueError::new_err)?;
    for al in nested.allowances {
        crate::fit_py::push_pending_allowance(al);
    }
    for ex in nested.expectations {
        crate::fit_py::push_pending_expectation(ex);
    }
    if let Ok(mut g) = NESTED.lock() {
        g.push(Record { group: n, asset: a.inner.name.clone(), library: a.library.clone(), names: nested.names });
    }
    Ok(nested.group)
}

/// `asset.group(name=None)`: the asset as a Group to place inside another asset.
#[pyfunction(signature = (asset, name=None))]
fn _asset_group(asset: PyRef<'_, PyAsset>, name: Option<&Bound<'_, PyAny>>) -> PyResult<PyGroup> {
    let n = extract_optional_str("name", name)?;
    Ok(PyGroup { inner: asset_to_group(&asset, n)? })
}

/// The same asset marked as built from library entry `entry` (set by `lib.asset(...).build`).
#[pyfunction]
fn _asset_with_library(asset: PyRef<'_, PyAsset>, entry: String) -> PyAsset {
    PyAsset { inner: asset.inner.clone(), library: Some(entry) }
}

/// Assets placed inside other assets during this build, in order.
#[pyfunction]
fn _nested_assets(py: Python<'_>) -> PyResult<Vec<Py<PyDict>>> {
    let recs = NESTED.lock().map(|g| g.clone()).unwrap_or_default();
    let mut out = Vec::with_capacity(recs.len());
    for r in recs {
        let d = PyDict::new(py);
        d.set_item("group", r.group)?;
        d.set_item("asset", r.asset)?;
        d.set_item("library", r.library)?;
        d.set_item("names", r.names)?;
        out.push(d.unbind());
    }
    Ok(out)
}

#[pyfunction]
fn _reset_nested() {
    reset();
}

fn names_in(node: &SceneNode, out: &mut Vec<String>) {
    match node {
        SceneNode::Part(p) => out.extend(p.name.clone()),
        SceneNode::Group(g) => {
            out.push(g.name.clone());
            for c in &g.children {
                names_in(c, out);
            }
        }
        SceneNode::Socket(s) => out.push(s.name.clone()),
        SceneNode::Collider(c) => out.extend(c.name.clone()),
        SceneNode::Skeleton(_) => {}
    }
}

/// Records what a library part entry's `make(...)` returned (a Part or a Group), by its names,
/// so advice on those parts folds like advice on a placed library asset. Other values are ignored.
#[pyfunction]
fn _record_library_part(entry: String, made: &Bound<'_, PyAny>) {
    let node = if let Ok(p) = made.extract::<PyRef<'_, PyPart>>() {
        SceneNode::Part(p.inner.clone())
    } else if let Ok(g) = made.extract::<PyRef<'_, PyGroup>>() {
        SceneNode::Group(g.inner.clone())
    } else {
        return;
    };
    let mut names = Vec::new();
    names_in(&node, &mut names);
    let Some(first) = names.first().cloned() else {
        return;
    };
    if let Ok(mut g) = NESTED.lock() {
        g.push(Record { group: first, asset: entry.clone(), library: Some(entry), names: names[1..].to_vec() });
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_asset_group, m)?)?;
    m.add_function(wrap_pyfunction!(_asset_with_library, m)?)?;
    m.add_function(wrap_pyfunction!(_nested_assets, m)?)?;
    m.add_function(wrap_pyfunction!(_reset_nested, m)?)?;
    m.add_function(wrap_pyfunction!(_record_library_part, m)?)?;
    Ok(())
}
