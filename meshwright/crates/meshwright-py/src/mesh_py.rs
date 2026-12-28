//! Slice 25 bindings: importing a model as a part (`mw.mesh`), a reference to fit
//! (`mw.reference`), and the import analysis with its check image.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use meshwright_core::image::sha256_hex;
use meshwright_core::math::Vec3;
use meshwright_core::model_import::{
    analyze_model, build_mesh_part, effective_scale, parse_model, placed_positions, settle_scale_problem, to_json, ImportedModel,
    MeshOptions,
};
use meshwright_core::model_reference::{
    apply_reference_to_sheet, apply_reference_to_view, compose_model_check_image, decode_png_rgb,
    encode_jpeg, measure_reference, ReferenceMesh,
};
use meshwright_core::render::RenderMode;
use meshwright_core::scene::{Asset, SceneNode};
use meshwright_core::{build_asset_with_options, BuildOptions};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

use crate::{PyAsset, PyMaterial, PyPart};

const MODEL_CACHE_MAX: usize = 16;

fn model_cache() -> &'static Mutex<HashMap<String, Arc<ImportedModel>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<ImportedModel>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Parse (or fetch from a small in-process cache keyed by the bytes' SHA-256) a model.
fn load_model(data: &[u8]) -> PyResult<(Arc<ImportedModel>, String)> {
    let sha = sha256_hex(data);
    if let Some(m) = model_cache().lock().ok().and_then(|c| c.get(&sha).cloned()) {
        return Ok((m, sha));
    }
    let parsed = Arc::new(parse_model(data).map_err(PyValueError::new_err)?);
    if let Ok(mut c) = model_cache().lock() {
        if c.len() >= MODEL_CACHE_MAX {
            c.clear();
        }
        c.insert(sha.clone(), parsed.clone());
    }
    Ok((parsed, sha))
}

fn select(model: &Arc<ImportedModel>, node: Option<&str>) -> PyResult<Arc<ImportedModel>> {
    match node {
        Some(n) => Ok(Arc::new(model.select_node(n).map_err(PyValueError::new_err)?)),
        None => Ok(model.clone()),
    }
}

/// A model drawn as a ghost on every sheet view and measured against the asset's silhouette.
#[pyclass(name = "Reference", frozen, module = "meshwright")]
#[derive(Clone)]
pub struct PyReference {
    pub(crate) inner: Arc<ReferenceMesh>,
    pub(crate) sha256: String,
}

#[pymethods]
impl PyReference {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn sha256(&self) -> String {
        self.sha256.clone()
    }

    #[getter]
    fn triangles(&self) -> usize {
        self.inner.tris.len()
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.bounds().map(|b| b.size()).unwrap_or((0.0, 0.0, 0.0))
    }

    fn __repr__(&self) -> String {
        format!(
            "Reference({:?}, triangles={})",
            self.inner.name,
            self.inner.tris.len()
        )
    }
}

/// Analyse model bytes and render the import check image (JPEG). Returns json + jpeg + sha256.
#[pyfunction(signature = (name, data, *, size=None, scale=None))]
pub fn _model_analyze<'py>(
    py: Python<'py>,
    name: &str,
    data: &[u8],
    size: Option<f64>,
    scale: Option<f64>,
) -> PyResult<Bound<'py, PyDict>> {
    let (model, sha) = load_model(data)?;
    let mut analysis = analyze_model(&model);
    let factor = effective_scale(&model, size, scale).map_err(PyValueError::new_err)?;
    if size.is_some() || scale.is_some() {
        settle_scale_problem(&mut analysis, factor);
    }
    let json = to_json(&analysis).map_err(PyValueError::new_err)?;

    // Render the model's own sheet (flat style, scaled as `mw.mesh` would by default).
    let part = build_mesh_part(
        &model,
        &MeshOptions {
            name: "model".to_string(),
            size: None,
            scale: Some(factor),
            center: true,
            material: None,
            materials: Vec::new(),
        },
    )
    .map_err(PyValueError::new_err)?;
    let part = part.place(
        meshwright_core::math::Anchor::parse("bottom").map_err(PyValueError::new_err)?,
        Vec3::ZERO,
    );
    let asset_name = if meshwright_core::scene::validate_asset_name("name", name).is_ok() {
        name.to_string()
    } else {
        "model".to_string()
    };
    let asset = Asset::new(asset_name, vec![SceneNode::Part(part)], None, None)
        .map_err(PyValueError::new_err)?;
    let arts = py
        .allow_threads(|| {
            build_asset_with_options(&asset, None, RenderMode::Sheet, None, BuildOptions::default())
        })
        .map_err(PyValueError::new_err)?;
    let sheet_png = arts
        .sheet_png
        .ok_or_else(|| PyValueError::new_err("model: the check sheet was not rendered"))?;
    let sheet = decode_png_rgb(&sheet_png).map_err(PyValueError::new_err)?;
    let check = compose_model_check_image(&sheet, name, &analysis, factor);
    let jpg = encode_jpeg(&check, 82).map_err(PyValueError::new_err)?;

    let out = PyDict::new(py);
    out.set_item("json", json)?;
    out.set_item("check_jpg", PyBytes::new(py, &jpg))?;
    out.set_item("sha256", sha)?;
    out.set_item("scale", factor)?;
    Ok(out)
}

/// Build a `Part` from model bytes (`mw.mesh`).
#[pyfunction(signature = (data, name, *, node=None, size=None, scale=None, center=true, material=None, materials=None))]
#[allow(clippy::too_many_arguments)]
pub fn _mesh_from_bytes(
    py: Python<'_>,
    data: &[u8],
    name: &str,
    node: Option<&str>,
    size: Option<f64>,
    scale: Option<f64>,
    center: bool,
    material: Option<PyRef<'_, PyMaterial>>,
    materials: Option<Vec<(String, PyRef<'_, PyMaterial>)>>,
) -> PyResult<PyPart> {
    let (model, _) = load_model(data)?;
    let model = select(&model, node)?;
    let opts = MeshOptions {
        name: name.to_string(),
        size,
        scale,
        center,
        material: material.map(|m| m.inner.clone()),
        materials: materials
            .unwrap_or_default()
            .into_iter()
            .map(|(n, m)| (n, m.inner.clone()))
            .collect(),
    };
    let part = py
        .allow_threads(|| build_mesh_part(&model, &opts))
        .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner: part })
}

/// Analysis of model bytes after node selection (for `mw.mesh` usage records).
#[pyfunction(signature = (data, *, node=None))]
pub fn _model_info(data: &[u8], node: Option<&str>) -> PyResult<String> {
    let (model, _) = load_model(data)?;
    let model = select(&model, node)?;
    to_json(&analyze_model(&model)).map_err(PyValueError::new_err)
}

/// Build a reference from model bytes. `place`: "ground" (centred on X/Z, bottom on y = 0),
/// "center" (bounds centred on the origin) or "model" (the file's coordinates).
#[pyfunction(signature = (data, name, *, node=None, size=None, scale=None, place="ground", at=None))]
#[allow(clippy::too_many_arguments)]
pub fn _reference_from_bytes(
    data: &[u8],
    name: &str,
    node: Option<&str>,
    size: Option<f64>,
    scale: Option<f64>,
    place: &str,
    at: Option<(f64, f64, f64)>,
) -> PyResult<PyReference> {
    let (model, sha) = load_model(data)?;
    let model = select(&model, node)?;
    let factor = effective_scale(&model, size, scale).map_err(PyValueError::new_err)?;
    let mut tris = match place {
        "ground" | "center" => placed_positions(&model, factor, true),
        "model" => placed_positions(&model, factor, false),
        other => {
            return Err(PyValueError::new_err(format!(
                "place: unknown value {other:?}; use 'ground', 'center' or 'model'"
            )))
        }
    };
    let mut shift = Vec3::ZERO;
    if place == "ground" {
        let min_y = tris
            .iter()
            .flat_map(|t| t.iter().map(|v| v.y))
            .fold(f64::INFINITY, f64::min);
        shift = Vec3::new(0.0, -min_y, 0.0);
    }
    if let Some((x, y, z)) = at {
        shift = shift.add(Vec3::new(x, y, z));
    }
    if shift != Vec3::ZERO {
        for t in &mut tris {
            for v in t.iter_mut() {
                *v = v.add(shift);
            }
        }
    }
    Ok(PyReference {
        inner: Arc::new(ReferenceMesh {
            name: name.to_string(),
            tris,
        }),
        sha256: sha,
    })
}

/// Measure the asset against the reference and ghost it onto the built sheet / view PNGs.
#[pyfunction(signature = (asset, reference, *, style=None, look_json=None, sheet_png=None, view_png=None))]
pub fn _apply_reference<'py>(
    py: Python<'py>,
    asset: &PyAsset,
    reference: &PyReference,
    style: Option<&str>,
    look_json: Option<&str>,
    sheet_png: Option<&[u8]>,
    view_png: Option<&[u8]>,
) -> PyResult<Bound<'py, PyDict>> {
    let scene = crate::locate_py::locate_scene(&asset.inner, style, look_json)?;
    let moved = if scene.has_joints() {
        Some(crate::locate_py::locate_moved_scene(
            &asset.inner,
            style,
            look_json,
        )?)
    } else {
        None
    };
    let reference_mesh = reference.inner.clone();
    let (report, sheet_out, view_out) = py.allow_threads(|| -> Result<_, String> {
        let report = measure_reference(&scene, &reference_mesh);
        let sheet_out = match sheet_png {
            Some(bytes) => {
                let mut img = decode_png_rgb(bytes)?;
                apply_reference_to_sheet(&mut img, &scene, moved.as_ref(), &reference_mesh, &report);
                Some(img.encode_png()?)
            }
            None => None,
        };
        let view_out = match view_png {
            Some(bytes) => {
                let mut img = decode_png_rgb(bytes)?;
                apply_reference_to_view(&mut img, &scene, moved.as_ref(), &reference_mesh);
                Some(img.encode_png()?)
            }
            None => None,
        };
        Ok((report, sheet_out, view_out))
    })
    .map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    out.set_item(
        "report_json",
        to_json(&report).map_err(PyValueError::new_err)?,
    )?;
    match sheet_out {
        Some(b) => out.set_item("sheet_png", PyBytes::new(py, &b))?,
        None => out.set_item("sheet_png", py.None())?,
    }
    match view_out {
        Some(b) => out.set_item("png", PyBytes::new(py, &b))?,
        None => out.set_item("png", py.None())?,
    }
    Ok(out)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyReference>()?;
    m.add_function(wrap_pyfunction!(_model_analyze, m)?)?;
    m.add_function(wrap_pyfunction!(_model_info, m)?)?;
    m.add_function(wrap_pyfunction!(_mesh_from_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_reference_from_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_apply_reference, m)?)?;
    Ok(())
}
