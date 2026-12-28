//! Slice 29 bindings: `_print_asset` (the printable solid, its files, report and picture).

use meshwright_core::print::print_asset;
use meshwright_core::print_render::render_print;
use meshwright_core::print_spec::PrintSpec;
use meshwright_core::serde_json::{self, Value};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use crate::rig_py::PyPose;
use crate::PyAsset;

/// Print `asset` with options (a JSON object of `mw.print` keys) and an optional pose. Returns
/// `([(file name, bytes)], report JSON, picture PNG or None)`.
#[pyfunction(signature = (asset, options_json, pose=None, render=false))]
fn _print_asset<'py>(
    py: Python<'py>,
    asset: &PyAsset,
    options_json: &str,
    pose: Option<PyRef<'py, PyPose>>,
    render: bool,
) -> PyResult<(Vec<(String, Bound<'py, PyBytes>)>, String, Option<Bound<'py, PyBytes>>)> {
    let opts: Value = serde_json::from_str(options_json).map_err(|e| PyValueError::new_err(format!("print: options: {e}")))?;
    let mut spec = PrintSpec::default().merged_with_json(&opts).map_err(PyValueError::new_err)?;
    if let Some(p) = pose {
        if spec.clip.is_some() {
            return Err(PyValueError::new_err("print: give pose or clip, not both"));
        }
        spec.pose = Some(p.inner.clone());
    }
    let inner = asset.inner.clone();
    let out = py.allow_threads(move || -> Result<_, String> {
        let r = print_asset(&inner, &spec)?;
        let png = if render { Some(render_print(&r).encode_png()?) } else { None };
        Ok((r, png))
    });
    let (r, png) = out.map_err(PyValueError::new_err)?;
    let files = r.files.iter().map(|(n, b)| (n.clone(), PyBytes::new(py, b))).collect();
    let rep = serde_json::to_string(&r.report).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok((files, rep, png.map(|b| PyBytes::new(py, &b))))
}

/// Slice 29b: as `_print_asset`, with any of the pictures `views` names ("print", "preview").
/// Returns `([(file name, bytes)], report JSON, [(view, PNG)])`.
#[pyfunction(signature = (asset, options_json, pose=None, views=Vec::new()))]
fn _print_asset_views<'py>(
    py: Python<'py>,
    asset: &PyAsset,
    options_json: &str,
    pose: Option<PyRef<'py, PyPose>>,
    views: Vec<String>,
) -> PyResult<(Vec<(String, Bound<'py, PyBytes>)>, String, Vec<(String, Bound<'py, PyBytes>)>)> {
    let opts: Value = serde_json::from_str(options_json).map_err(|e| PyValueError::new_err(format!("print: options: {e}")))?;
    let mut spec = PrintSpec::default().merged_with_json(&opts).map_err(PyValueError::new_err)?;
    if let Some(p) = pose {
        if spec.clip.is_some() {
            return Err(PyValueError::new_err("print: give pose or clip, not both"));
        }
        spec.pose = Some(p.inner.clone());
    }
    let inner = asset.inner.clone();
    let out = py.allow_threads(move || -> Result<_, String> {
        let r = print_asset(&inner, &spec)?;
        let mut pics = Vec::new();
        for v in &views {
            let img = match v.as_str() {
                "print" => render_print(&r),
                "preview" => meshwright_core::print_preview::render_preview(&r, spec.extra.preview.as_ref()),
                other => return Err(format!("print: unknown print view {other:?}")),
            };
            pics.push((v.clone(), img.encode_png()?));
        }
        Ok((r, pics))
    });
    let (r, pics) = out.map_err(PyValueError::new_err)?;
    let files = r.files.iter().map(|(n, b)| (n.clone(), PyBytes::new(py, b))).collect();
    let rep = serde_json::to_string(&r.report).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok((files, rep, pics.into_iter().map(|(n, b)| (n, PyBytes::new(py, &b))).collect()))
}

/// Check print options (a JSON object of `mw.print` keys); raises ValueError naming the problem.
#[pyfunction]
fn _print_check_options(options_json: &str) -> PyResult<()> {
    let opts: Value = serde_json::from_str(options_json).map_err(|e| PyValueError::new_err(format!("print: options: {e}")))?;
    PrintSpec::default().merged_with_json(&opts).map_err(PyValueError::new_err)?;
    Ok(())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_print_asset, m)?)?;
    m.add_function(wrap_pyfunction!(_print_check_options, m)?)?;
    m.add_function(wrap_pyfunction!(_print_asset_views, m)?)?;
    Ok(())
}
