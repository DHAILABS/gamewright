//! Slice 37 bindings: `_palette_from_image` (k-means in Lab, seeded) and `_compose_board` (the
//! interview's sheets and `house_style_check`).

use meshwright_core::house_style;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

/// The main colours of a PNG or JPEG: a list of `(hex, share_permille, (L, a, b) in hundredths)`.
#[pyfunction(signature = (data, colors=8, seed=0))]
fn _palette_from_image(data: &[u8], colors: usize, seed: u64) -> PyResult<Vec<(String, u32, (i32, i32, i32))>> {
    let swatches = house_style::palette_from_image(data, colors, seed).map_err(PyValueError::new_err)?;
    Ok(swatches
        .into_iter()
        .map(|s| {
            (
                format!("#{:02x}{:02x}{:02x}", s.rgb[0], s.rgb[1], s.rgb[2]),
                s.share_permille,
                (s.lab[0], s.lab[1], s.lab[2]),
            )
        })
        .collect())
}

/// A picture board (PNG bytes) from a JSON spec and the pictures it places.
#[pyfunction(signature = (spec_json, images=Vec::new()))]
fn _compose_board<'py>(py: Python<'py>, spec_json: &str, images: Vec<Vec<u8>>) -> PyResult<Bound<'py, PyBytes>> {
    let png = house_style::compose_board_json(spec_json, &images).map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &png))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_palette_from_image, m)?)?;
    m.add_function(wrap_pyfunction!(_compose_board, m)?)?;
    Ok(())
}
