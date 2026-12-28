use meshwright_core::look::{LookConfig, BROAD_DIALS, FINE_DIALS};
use meshwright_core::look_bake::render_asset_preview_tile_for_look;
use meshwright_core::look_lab::run_look_lab_json;
use meshwright_core::style::BakeQuality;
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};

use crate::{current_build_seed, PyAsset};

/// An immutable look dial point (`mw.look(...)`).
#[pyclass(name = "Look", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyLook {
    pub(crate) inner: LookConfig,
}

#[pymethods]
impl PyLook {
    #[getter]
    fn preset(&self) -> &str {
        &self.inner.preset
    }
    #[getter]
    fn detail(&self) -> f64 {
        self.inner.detail
    }
    #[getter]
    fn light(&self) -> f64 {
        self.inner.light
    }
    #[getter]
    fn bands(&self) -> f64 {
        self.inner.bands
    }
    #[getter]
    fn band_softness(&self) -> f64 {
        self.inner.band_softness
    }
    #[getter]
    fn outline(&self) -> f64 {
        self.inner.outline
    }
    #[getter]
    fn strokes(&self) -> f64 {
        self.inner.strokes
    }
    #[getter]
    fn edges(&self) -> f64 {
        self.inner.edges
    }
    #[getter]
    fn warmth(&self) -> f64 {
        self.inner.warmth
    }
    #[getter]
    fn rim(&self) -> f64 {
        self.inner.rim
    }
    #[getter]
    fn shadow_amount(&self) -> f64 {
        self.inner.shadow_amount
    }
    #[getter]
    fn shadow(&self) -> &str {
        &self.inner.shadow
    }
    #[getter]
    fn saturation(&self) -> f64 {
        self.inner.saturation
    }
    #[getter]
    fn contrast(&self) -> f64 {
        self.inner.contrast
    }
    #[getter]
    fn value(&self) -> f64 {
        self.inner.value
    }
    #[getter]
    fn gloss(&self) -> f64 {
        self.inner.gloss
    }
    #[getter]
    fn rounding(&self) -> f64 {
        self.inner.rounding
    }
    #[getter]
    fn simplify(&self) -> f64 {
        self.inner.simplify
    }
    #[getter]
    fn weathering(&self) -> f64 {
        self.inner.weathering
    }
    #[getter]
    fn wetness(&self) -> f64 {
        self.inner.wetness
    }
    #[getter]
    fn snow(&self) -> f64 {
        self.inner.snow
    }
    #[getter]
    fn moss(&self) -> f64 {
        self.inner.moss
    }
    #[getter]
    fn dust(&self) -> f64 {
        self.inner.dust
    }
    #[getter]
    fn variation(&self) -> f64 {
        self.inner.variation
    }
    #[getter]
    fn crevices(&self) -> f64 {
        self.inner.crevices
    }
    #[getter]
    fn top_light(&self) -> f64 {
        self.inner.top_light
    }
    #[getter]
    fn highlights(&self) -> f64 {
        self.inner.highlights
    }
    #[getter]
    fn harmony(&self) -> f64 {
        self.inner.harmony
    }
    #[getter]
    fn key(&self) -> &str {
        &self.inner.key
    }
    #[getter]
    fn posterize(&self) -> f64 {
        self.inner.posterize
    }
    #[getter]
    fn inner_lines(&self) -> f64 {
        self.inner.inner_lines
    }
    #[getter]
    fn line_color(&self) -> f64 {
        self.inner.line_color
    }
    #[getter]
    fn line_hand(&self) -> f64 {
        self.inner.line_hand
    }
    // Slice 27b: shape dials.
    #[getter]
    fn wobble(&self) -> f64 {
        self.inner.shape.wobble
    }
    #[getter]
    fn chunkiness(&self) -> f64 {
        self.inner.shape.chunkiness
    }
    #[getter]
    fn softness(&self) -> f64 {
        self.inner.shape.softness
    }
    #[getter]
    fn faceting(&self) -> f64 {
        self.inner.shape.faceting
    }
    #[getter]
    fn detail_scale(&self) -> f64 {
        self.inner.shape.detail_scale
    }
    #[getter]
    fn broad<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, &v) in &self.inner.broad {
            d.set_item(k, v)?;
        }
        Ok(d)
    }
    #[getter]
    fn light_dir(&self) -> &str {
        &self.inner.light_dir
    }
    #[getter]
    fn outline_color(&self) -> &str {
        &self.inner.outline_color
    }

    /// Serialize this look's full dials to a JSON string.
    fn to_json(&self) -> PyResult<String> {
        self.inner.to_json_string().map_err(PyValueError::new_err)
    }

    /// Return a Python dict of this look's preset and dial values.
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("preset", &self.inner.preset)?;
        d.set_item("detail", self.inner.detail)?;
        d.set_item("light", self.inner.light)?;
        d.set_item("bands", self.inner.bands)?;
        d.set_item("band_softness", self.inner.band_softness)?;
        d.set_item("outline", self.inner.outline)?;
        d.set_item("strokes", self.inner.strokes)?;
        d.set_item("edges", self.inner.edges)?;
        d.set_item("warmth", self.inner.warmth)?;
        d.set_item("rim", self.inner.rim)?;
        d.set_item("shadow_amount", self.inner.shadow_amount)?;
        d.set_item("shadow", &self.inner.shadow)?;
        d.set_item("saturation", self.inner.saturation)?;
        d.set_item("contrast", self.inner.contrast)?;
        d.set_item("value", self.inner.value)?;
        d.set_item("gloss", self.inner.gloss)?;
        d.set_item("rounding", self.inner.rounding)?;
        d.set_item("simplify", self.inner.simplify)?;
        d.set_item("weathering", self.inner.weathering)?;
        d.set_item("wetness", self.inner.wetness)?;
        d.set_item("snow", self.inner.snow)?;
        d.set_item("moss", self.inner.moss)?;
        d.set_item("dust", self.inner.dust)?;
        d.set_item("variation", self.inner.variation)?;
        d.set_item("crevices", self.inner.crevices)?;
        d.set_item("top_light", self.inner.top_light)?;
        d.set_item("highlights", self.inner.highlights)?;
        d.set_item("harmony", self.inner.harmony)?;
        d.set_item("key", &self.inner.key)?;
        d.set_item("posterize", self.inner.posterize)?;
        d.set_item("inner_lines", self.inner.inner_lines)?;
        d.set_item("line_color", self.inner.line_color)?;
        d.set_item("line_hand", self.inner.line_hand)?;
        let bd = PyDict::new(py);
        for (k, &v) in &self.inner.broad {
            bd.set_item(k, v)?;
        }
        d.set_item("broad", bd)?;
        d.set_item("light_dir", &self.inner.light_dir)?;
        d.set_item("outline_color", &self.inner.outline_color)?;
        if self.inner.dials_pipeline {
            d.set_item("pipeline", "dials")?;
        }
        // Slice 27b: turned shape dials only, so a look without them is unchanged.
        for (k, v) in self.inner.shape.to_map() {
            d.set_item(k, v)?;
        }
        Ok(d)
    }

    /// `"dials"` when this look stays on the dial pipeline at every dial position (sliders),
    /// `"auto"` otherwise (exact preset values build with the old style pipelines).
    #[getter]
    fn pipeline(&self) -> &str {
        if self.inner.dials_pipeline {
            "dials"
        } else {
            "auto"
        }
    }

    /// Save this look to a JSON file on disk (compatible with `mw.look.load(path)` and `--looks-dir`).
    #[pyo3(signature = (path=None, *, name=None, labels=None, description=None, good_for=None))]
    fn save(
        &self,
        path: Option<&str>,
        name: Option<&str>,
        labels: Option<Vec<String>>,
        description: Option<&str>,
        good_for: Option<&str>,
    ) -> PyResult<String> {
        self.inner
            .save_json_file(path, name, labels, description, good_for)
            .map_err(PyValueError::new_err)
    }

    fn __repr__(&self) -> String {
        format!(
            "Look(preset={:?}, detail={:.3}, light={:.3}, bands={:.2}, outline={:.3}, strokes={:.3}, edges={:.3})",
            self.inner.preset,
            self.inner.detail,
            self.inner.light,
            self.inner.bands,
            self.inner.outline,
            self.inner.strokes,
            self.inner.edges,
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        let Ok(other_lk) = other.extract::<PyRef<'_, PyLook>>() else {
            return match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Look only supports == and !=")),
            };
        };
        let eq = self.inner == other_lk.inner;
        match op {
            CompareOp::Eq => Ok(eq),
            CompareOp::Ne => Ok(!eq),
            _ => Err(PyTypeError::new_err("Look only supports == and !=")),
        }
    }
}

#[pyfunction]
pub fn _look_from_json(json_str: &str) -> PyResult<PyLook> {
    let inner = LookConfig::from_json_str(json_str).map_err(PyValueError::new_err)?;
    Ok(PyLook { inner })
}

#[pyfunction]
pub fn _look_mix(a: &PyLook, b: &PyLook, t: f64) -> PyResult<PyLook> {
    let inner = LookConfig::mix(&a.inner, &b.inner, t).map_err(PyValueError::new_err)?;
    Ok(PyLook { inner })
}

#[pyfunction]
pub fn _look_dials<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for d in FINE_DIALS {
        let item = PyDict::new(py);
        item.set_item("name", d.name)?;
        item.set_item("min", d.min)?;
        item.set_item("max", d.max)?;
        item.set_item("default", d.default)?;
        item.set_item("switch_point", d.switch_point)?;
        item.set_item("description", d.description)?;
        list.append(item)?;
    }
    Ok(list)
}

/// Slice 27b: metadata for the five shape dials (they change geometry, not textures).
#[pyfunction]
pub fn _look_shape_dials<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for d in meshwright_core::shape_dials::SHAPE_DIALS {
        let item = PyDict::new(py);
        item.set_item("name", d.name)?;
        item.set_item("min", d.min)?;
        item.set_item("max", d.max)?;
        item.set_item("default", d.default)?;
        item.set_item("switch_point", d.switch_point)?;
        item.set_item("description", d.description)?;
        list.append(item)?;
    }
    Ok(list)
}

#[pyfunction]
pub fn _look_broad_dials<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for b in BROAD_DIALS {
        let item = PyDict::new(py);
        item.set_item("name", b.name)?;
        item.set_item("min", b.min)?;
        item.set_item("max", b.max)?;
        item.set_item("description", b.description)?;
        let targets = PyDict::new(py);
        for t in b.targets {
            let pair = PyList::new(py, [t.at_zero, t.at_one])?;
            targets.set_item(t.fine_dial, pair)?;
        }
        item.set_item("targets", targets)?;
        list.append(item)?;
    }
    Ok(list)
}

#[pyfunction(signature = (asset_obj, look_json, size=192, quality="draft", force_unified=false))]
pub fn _render_look_rgb<'py>(
    py: Python<'py>,
    asset_obj: &PyAsset,
    look_json: &str,
    size: u32,
    quality: &str,
    force_unified: bool,
) -> PyResult<Bound<'py, PyBytes>> {
    let mut look = LookConfig::from_json_str(look_json).map_err(PyValueError::new_err)?;
    if force_unified {
        look.exact_legacy = None;
    }
    let q = BakeQuality::parse(quality).map_err(PyValueError::new_err)?;
    let (img, _) =
        render_asset_preview_tile_for_look(&asset_obj.inner, &look, q, current_build_seed(), size)
            .map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &img.rgb))
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (cells_json, rows, cols, col_headers=None, row_headers=None, materials=None, subject_asset=None, cell_px=256, seed=0))]
pub fn _run_look_lab<'py>(
    py: Python<'py>,
    cells_json: &str,
    rows: usize,
    cols: usize,
    col_headers: Option<Vec<String>>,
    row_headers: Option<Vec<String>>,
    materials: Option<Vec<String>>,
    subject_asset: Option<&PyAsset>,
    cell_px: u32,
    seed: i64,
) -> PyResult<Bound<'py, PyDict>> {
    let mats = materials.unwrap_or_default();
    let (png, cells_out, total_ms) = run_look_lab_json(
        cells_json,
        rows,
        cols,
        col_headers.as_deref(),
        row_headers.as_deref(),
        &mats,
        subject_asset.map(|a| &a.inner),
        cell_px,
        seed,
    )
    .map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    out.set_item("png", PyBytes::new(py, &png))?;
    out.set_item("cells_json", cells_out)?;
    out.set_item("rows", rows)?;
    out.set_item("cols", cols)?;
    out.set_item("total_ms", total_ms)?;
    Ok(out)
}

pub fn extract_optional_look(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<LookConfig>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(lk) = o.extract::<PyRef<'_, PyLook>>() {
        return Ok(Some(lk.inner.clone()));
    }
    if let Ok(s) = o.extract::<String>() {
        let cfg = LookConfig::from_preset_name(&s).map_err(PyValueError::new_err)?;
        return Ok(Some(cfg));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: expected meshwright.Look (from mw.look(...)) or a look name string"
    )))
}
