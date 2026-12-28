//! Slice 34: `part.text(...)`, text written on a part with the engine's built-in font.

use meshwright_core::decal::{DecalLayer, DecalPlacement};
use meshwright_core::image::ImageSpec;
use meshwright_core::math::Color;
use meshwright_core::scene::{Group, Part};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::{extract_color, extract_optional_decal_at, extract_optional_finite_f64, extract_optional_str, extract_str};

/// The ink colour when none is given: a warm near-black.
const INK: &str = "#1d1a17";

#[allow(clippy::too_many_arguments)]
pub(crate) fn part_text(
    part: &Part,
    text: &Bound<'_, PyAny>,
    on: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    rotate: Option<&Bound<'_, PyAny>>,
    layer: Option<&Bound<'_, PyAny>>,
    weight: Option<&Bound<'_, PyAny>>,
    background: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let (img, placement, at_uv, size, rot, layer_v) = text_decal(text, on, at, height, color, rotate, layer, weight, background)?;
    part.apply_decal(img, placement, at_uv, size, rot, layer_v, None).map_err(PyValueError::new_err)
}

/// `group.text(...)`: as `part.text(...)`, on every part of the group the text falls on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn group_text(
    group: &Group,
    text: &Bound<'_, PyAny>,
    on: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    rotate: Option<&Bound<'_, PyAny>>,
    layer: Option<&Bound<'_, PyAny>>,
    weight: Option<&Bound<'_, PyAny>>,
    background: Option<&Bound<'_, PyAny>>,
) -> PyResult<Group> {
    let (img, placement, at_uv, size, rot, layer_v) = text_decal(text, on, at, height, color, rotate, layer, weight, background)?;
    group.apply_decal(img, placement, at_uv, size, rot, layer_v, None).map_err(PyValueError::new_err)
}

type TextDecal = (ImageSpec, DecalPlacement, [f64; 2], [f64; 2], f64, DecalLayer);

#[allow(clippy::too_many_arguments)]
fn text_decal(
    text: &Bound<'_, PyAny>,
    on: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    rotate: Option<&Bound<'_, PyAny>>,
    layer: Option<&Bound<'_, PyAny>>,
    weight: Option<&Bound<'_, PyAny>>,
    background: Option<&Bound<'_, PyAny>>,
) -> PyResult<TextDecal> {
    let s = extract_str("text", text)?;
    let on_s = match on {
        Some(o) if !o.is_none() => extract_str("on", o)?,
        _ => "front".to_string(),
    };
    let placement = DecalPlacement::parse(&on_s).map_err(PyValueError::new_err)?;
    let at_uv = extract_optional_decal_at(at)?;
    let h = extract_optional_finite_f64("height", height, 0.02)?;
    let col = match color {
        Some(c) if !c.is_none() => extract_color("color", c)?,
        _ => Color::parse(INK).map_err(PyValueError::new_err)?,
    };
    let bg = match background {
        Some(b) if !b.is_none() => {
            let c = extract_color("background", b)?;
            Some([c.r, c.g, c.b])
        }
        _ => None,
    };
    let rot = extract_optional_finite_f64("rotate", rotate, 0.0)?;
    let layer_v = match extract_optional_str("layer", layer)? {
        Some(l) => DecalLayer::parse(&l).map_err(PyValueError::new_err)?,
        None => DecalLayer::Print,
    };
    let w = extract_optional_finite_f64("weight", weight, 1.0)?;
    let (img, size) =
        meshwright_core::text::text_image(&s, h, [col.r, col.g, col.b], w, bg).map_err(PyValueError::new_err)?;
    Ok((img, placement, at_uv, size, rot, layer_v))
}
