mod apart_py;
mod cards_py;
mod deform_py;
mod duel_py;
mod edit_py;
mod findings_py;
mod large_py;
mod locate_py;
mod fit_py;
mod game_py;
mod house_style_py;
mod look_py;
mod materials_py;
mod mesh_py;
mod organic_py;
mod plant_py;
mod rig33_py;
mod rig_py;
mod scatter_py;
mod soft_py;
mod terrain_py;
mod text_py;
mod cuts_py;
mod findings34_py;
mod print_py;
mod nest_py;
mod person_py;
mod apparel_py;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicI64, Ordering};

use meshwright_core::blocks::{
    build_blocks_group, BlockTextureOption, BondKind, CourseSpec,
};
use meshwright_core::building::{
    build_boards_group, build_roof_group, BoardRun, Opening, OpeningTop, RoofKind,
};
use meshwright_core::cover::{
    group_cover_ex_full, part_cover_ex_full, CoverKind, CoverOutcome,
};
use meshwright_core::curves::{
    circle_outline, rect_outline, CurvePath, DetailLevel, OpenFace, ShadingMode,
};
use meshwright_core::decal::{parse_key_color, DecalLayer, DecalPlacement};
use meshwright_core::deposits::{DepositSpec, DepositTarget};
use meshwright_core::glow::{GlowSpec, DEFAULT_GLOW_STRENGTH};
use meshwright_core::image::{
    analyze_and_render_check_image_json, fit_image_bytes_to_max_bytes, sha256_hex, ImageData,
    ImageKind, ImageSpec, ImageTileMode,
};
use meshwright_core::material::{material_catalog, BaseMaterial, CoatingKind, MaterialSpec};
use meshwright_core::math::{
    suggest_direction, Aabb, Anchor, Color, DetRng, Direction, Palette, Vec3,
};
use meshwright_core::neutral::{render_neutral_labeled_lineup, MaskChannel};
use meshwright_core::outline::OutlineOverride;
use meshwright_core::painted::{render_painted_labeled_lineup_with_view, PaintedConfig};
use meshwright_core::pbr::render_pbr_labeled_lineup_with_view;
use meshwright_core::render::{
    render_labeled_lineup_with_view, render_lineup_with_view_and_beside, BesideConfig, LineupView,
    RenderMode, TileKind,
};
use meshwright_core::rock::DisplaceKind;
use meshwright_core::rock_gen::{build_rock_part, RockKind, RockParams};
use meshwright_core::scene::{Asset, BandError, Group, Part, SceneMesh, SceneNode, Socket};
use meshwright_core::stain::{
    apply_flat_or_toon_stains_to_scene, group_stain, part_stain,
};
use meshwright_core::style::{BakeQuality, StyleKind};
use meshwright_core::texture::{texture_catalog, TextureKind};
use meshwright_core::toon::{
    render_toon_labeled_lineup_with_view, DetailTag, ToonConfig, DEFAULT_TOON_BANDS,
    DEFAULT_TOON_OUTLINE_COLOR_HEX, DEFAULT_TOON_OUTLINE_M, DEFAULT_TOON_RIM,
    DEFAULT_TOON_SHADOW_AMOUNT, DEFAULT_TOON_SHADOW_HEX,
};
use meshwright_core::transparent::CutoutPattern;
use meshwright_core::look::LookConfig;
use meshwright_core::{build_asset_with_look, BuildOptions};
use pyo3::basic::CompareOp;
use pyo3::exceptions::{
    PyAttributeError, PyIndexError, PyKeyError, PyRuntimeError, PyTypeError, PyValueError,
    PyZeroDivisionError,
};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyDict, PyInt, PyList, PyString, PyTuple};

use rig_py::{
    extract_bone_name, extract_bone_names_from_args, extract_optional_clips, register_rig_module,
    PySkeleton,
};

static CURRENT_BUILD_SEED: AtomicI64 = AtomicI64::new(0);

pub(crate) fn current_build_seed() -> i64 {
    CURRENT_BUILD_SEED.load(Ordering::SeqCst)
}

pub(crate) fn extract_optional_seed(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<i64>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "seed: got {} {}; expected an int or None",
            type_name(o),
            repr_short(o)
        )));
    }
    let val: i64 = o.extract().map_err(|_| {
        PyValueError::new_err(format!("seed: invalid integer value {}", repr_short(o)))
    })?;
    Ok(Some(val))
}

fn extract_optional_block_idx(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<isize>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "block: got {} {}; expected an int or None",
            type_name(o),
            repr_short(o)
        )));
    }
    Ok(Some(o.extract::<isize>()?))
}

pub(crate) fn extract_optional_direction(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<Direction>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_required_direction(arg_name, o)?)),
    }
}

pub(crate) fn type_name(obj: &Bound<'_, PyAny>) -> String {
    obj.get_type()
        .name()
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

pub(crate) fn repr_short(obj: &Bound<'_, PyAny>) -> String {
    obj.repr()
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "<unrepresentable>".to_string())
}

pub(crate) fn extract_finite_f64(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<f64> {
    if obj.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got bool {}; expected a finite number (int or float)",
            repr_short(obj)
        )));
    }
    let val: f64 = obj.extract().map_err(|_| {
        PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a finite number (int or float)",
            type_name(obj),
            repr_short(obj)
        ))
    })?;
    if !val.is_finite() {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: invalid value {val}; must be a finite number"
        )));
    }
    Ok(val)
}

pub(crate) fn extract_optional_finite_f64(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
    default: f64,
) -> PyResult<f64> {
    match obj {
        None => Ok(default),
        Some(o) => extract_finite_f64(arg_name, o),
    }
}

pub(crate) fn extract_positive_finite_f64(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<f64> {
    let val = extract_finite_f64(arg_name, obj)?;
    if val <= 0.0 {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: invalid value {val}; must be a finite number > 0"
        )));
    }
    Ok(val)
}

pub(crate) fn extract_optional_sides(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_sides(Some(o))?))
}

pub(crate) fn extract_bool(arg_name: &str, obj: Option<&Bound<'_, PyAny>>, default: bool) -> PyResult<bool> {
    match obj {
        None => Ok(default),
        Some(o) if o.is_none() => Ok(default),
        Some(o) => {
            if !o.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err(format!(
                    "{arg_name}: got {} {}; expected a bool",
                    type_name(o),
                    repr_short(o)
                )));
            }
            o.extract()
        }
    }
}

fn extract_optional_open_face(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<OpenFace>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => {
            let s = extract_str("open", o)?;
            Ok(Some(OpenFace::parse(&s).map_err(PyValueError::new_err)?))
        }
    }
}

pub(crate) fn extract_optional_nonneg_f64(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<f64>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => {
            let v = extract_finite_f64(arg_name, o)?;
            if v < 0.0 {
                return Err(PyValueError::new_err(format!(
                    "{arg_name}: invalid value {v}; must be >= 0"
                )));
            }
            Ok(Some(v))
        }
    }
}

pub(crate) fn extract_optional_positive_f64(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<f64>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_positive_finite_f64(arg_name, o)?)),
    }
}

fn extract_optional_bend_at(
    at: Option<&Bound<'_, PyAny>>,
    along: Direction,
    bounds: Aabb,
) -> PyResult<Option<f64>> {
    let Some(o) = at else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    let axis = along.unit_vec();
    if let Ok(pt) = o.extract::<PyRef<'_, PyPoint>>() {
        return Ok(Some(pt.inner.dot(axis)));
    }
    if o.downcast::<PyTuple>().is_ok() {
        let p = extract_point_like("at", o)?;
        return Ok(Some(p.dot(axis)));
    }
    if o.is_instance_of::<PyString>() {
        let s = extract_str("at", o)?;
        let anchor = Anchor::parse(&s).map_err(PyValueError::new_err)?;
        return Ok(Some(bounds.at(anchor).dot(axis)));
    }
    let val = extract_finite_f64("at", o)?;
    Ok(Some(val))
}

pub(crate) fn extract_sides(obj: Option<&Bound<'_, PyAny>>) -> PyResult<usize> {
    let Some(o) = obj else {
        return Ok(8);
    };
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "sides: got {} {}; expected an int >= 3",
            type_name(o),
            repr_short(o)
        )));
    }
    let val: i64 = o.extract().map_err(|_| {
        PyValueError::new_err(format!(
            "sides: invalid value {}; must be an integer >= 3",
            repr_short(o)
        ))
    })?;
    if val < 3 {
        return Err(PyValueError::new_err(format!(
            "sides: invalid value {val}; must be an integer >= 3"
        )));
    }
    Ok(val as usize)
}

pub(crate) fn extract_str(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<String> {
    if !obj.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a str",
            type_name(obj),
            repr_short(obj)
        )));
    }
    obj.extract()
}

pub(crate) fn extract_optional_str(arg_name: &str, obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<String>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_str(arg_name, o)?)),
    }
}

pub(crate) fn extract_color(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Color> {
    if let Ok(c) = obj.extract::<PyRef<'_, PyColor>>() {
        return Ok(c.inner.clone());
    }
    if obj.is_instance_of::<PyString>() {
        let s: String = obj.extract()?;
        return Color::parse(&s).map_err(PyValueError::new_err);
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a hex str ('#rrggbb' or '#rgb') or meshwright.Color",
        type_name(obj),
        repr_short(obj)
    )))
}

fn extract_optional_color(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<Color>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_color(arg_name, o)?)),
    }
}

fn extract_color_or_list(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Vec<Color>> {
    if obj.extract::<PyRef<'_, PyColor>>().is_ok() || obj.is_instance_of::<PyString>() {
        return Ok(vec![extract_color(arg_name, obj)?]);
    }
    if let Ok(list) = obj.downcast::<PyList>() {
        if list.is_empty() {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: colour list must contain at least one colour"
            )));
        }
        let mut out = Vec::with_capacity(list.len());
        for (i, item) in list.iter().enumerate() {
            out.push(extract_color(&format!("{arg_name}[{i}]"), &item)?);
        }
        return Ok(out);
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        if tup.is_empty() {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: colour list must contain at least one colour"
            )));
        }
        let mut out = Vec::with_capacity(tup.len());
        for (i, item) in tup.iter().enumerate() {
            out.push(extract_color(&format!("{arg_name}[{i}]"), &item)?);
        }
        return Ok(out);
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a colour (hex str or Color) or a list/tuple of colours",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn extract_taper(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<(f64, f64)>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(tup) = o.downcast::<PyTuple>() {
        if tup.len() != 2 {
            return Err(PyValueError::new_err(format!(
                "taper: got tuple of length {} {}; expected a positive number or (width_scale, depth_scale)",
                tup.len(),
                repr_short(o)
            )));
        }
        let sx = extract_positive_finite_f64("taper[0]", &tup.get_item(0)?)?;
        let sz = extract_positive_finite_f64("taper[1]", &tup.get_item(1)?)?;
        return Ok(Some((sx, sz)));
    }
    if o.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!(
            "taper: got bool {}; expected a positive number, (width_scale, depth_scale), or None",
            repr_short(o)
        )));
    }
    let s: f64 = o.extract().map_err(|_| {
        PyTypeError::new_err(format!(
            "taper: got {} {}; expected a positive number, (width_scale, depth_scale), or None",
            type_name(o),
            repr_short(o)
        ))
    })?;
    if !s.is_finite() || s <= 0.0 {
        return Err(PyValueError::new_err(format!(
            "taper: invalid value {s}; must be a finite number > 0"
        )));
    }
    Ok(Some((s, s)))
}

pub(crate) fn extract_2d_pairs(arg_name: &str, pair_desc: &str, obj: &Bound<'_, PyAny>) -> PyResult<Vec<(f64, f64)>> {
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = obj.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = obj.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a list or tuple of {pair_desc} pairs",
            type_name(obj),
            repr_short(obj)
        )));
    };

    let mut out = Vec::with_capacity(items.len());
    for (i, pair) in items.iter().enumerate() {
        let (a_obj, b_obj) = if let Ok(t) = pair.downcast::<PyTuple>() {
            if t.len() != 2 {
                return Err(PyValueError::new_err(format!(
                    "{arg_name}[{i}]: got tuple of length {} {}; expected a {pair_desc} pair",
                    t.len(),
                    repr_short(pair)
                )));
            }
            (t.get_item(0)?, t.get_item(1)?)
        } else if let Ok(l) = pair.downcast::<PyList>() {
            if l.len() != 2 {
                return Err(PyValueError::new_err(format!(
                    "{arg_name}[{i}]: got list of length {} {}; expected a {pair_desc} pair",
                    l.len(),
                    repr_short(pair)
                )));
            }
            (l.get_item(0)?, l.get_item(1)?)
        } else {
            return Err(PyTypeError::new_err(format!(
                "{arg_name}[{i}]: got {} {}; expected a {pair_desc} 2-tuple",
                type_name(pair),
                repr_short(pair)
            )));
        };
        let a = extract_finite_f64(&format!("{arg_name}[{i}][0]"), &a_obj)?;
        let b = extract_finite_f64(&format!("{arg_name}[{i}][1]"), &b_obj)?;
        out.push((a, b));
    }
    Ok(out)
}

pub(crate) fn extract_anchor(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Anchor> {
    let s = extract_str(arg_name, obj)?;
    Anchor::parse(&s).map_err(PyValueError::new_err)
}

pub(crate) fn extract_direction(arg_name: &str, obj: Option<&Bound<'_, PyAny>>) -> PyResult<Direction> {
    match obj {
        None => Ok(Direction::Up),
        Some(o) => {
            let s = extract_str(arg_name, o)?;
            Direction::parse_for_arg(arg_name, &s).map_err(PyValueError::new_err)
        }
    }
}

pub(crate) fn extract_required_direction(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Direction> {
    let s = extract_str(arg_name, obj)?;
    Direction::parse_for_arg(arg_name, &s).map_err(PyValueError::new_err)
}

pub(crate) fn extract_move_kwargs(
    kwargs: Option<&Bound<'_, PyDict>>,
) -> PyResult<(f64, f64, f64, f64, f64, f64)> {
    let (mut up, mut down, mut left, mut right, mut front, mut back) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    if let Some(dict) = kwargs {
        for (k_obj, v_obj) in dict.iter() {
            let key: String = k_obj.extract().map_err(|_| {
                PyTypeError::new_err("move(): keyword arguments must be strings")
            })?;
            match key.as_str() {
                "up" => up = extract_finite_f64("up", &v_obj)?,
                "down" => down = extract_finite_f64("down", &v_obj)?,
                "left" => left = extract_finite_f64("left", &v_obj)?,
                "right" => right = extract_finite_f64("right", &v_obj)?,
                "front" => front = extract_finite_f64("front", &v_obj)?,
                "back" => back = extract_finite_f64("back", &v_obj)?,
                other => {
                    let suggestion = suggest_direction(other);
                    return Err(PyTypeError::new_err(format!(
                        "move(): invalid direction keyword {other:?}; valid directions are 'up', 'down', 'left', 'right', 'front', 'back' (did you mean '{suggestion}'?)"
                    )));
                }
            }
        }
    }
    Ok((up, down, left, right, front, back))
}

pub(crate) fn extract_point_like(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Vec3> {
    if let Ok(pt) = obj.extract::<PyRef<'_, PyPoint>>() {
        return Ok(pt.inner);
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        if tup.len() != 3 {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: got tuple of length {} {}; expected a Point or a 3-tuple of finite numbers (x, y, z)",
                tup.len(),
                repr_short(obj)
            )));
        }
        let x = extract_finite_f64(&format!("{arg_name}[0]"), &tup.get_item(0)?)?;
        let y = extract_finite_f64(&format!("{arg_name}[1]"), &tup.get_item(1)?)?;
        let z = extract_finite_f64(&format!("{arg_name}[2]"), &tup.get_item(2)?)?;
        return Ok(Vec3::new(x, y, z));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a Point or a 3-tuple (x, y, z)",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn extract_optional_point_like(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<Vec3>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_point_like(arg_name, o)?)),
    }
}

fn extract_optional_budget(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "budget: got {} {}; expected a positive int or None",
            type_name(o),
            repr_short(o)
        )));
    }
    let val: i64 = o.extract().map_err(|_| {
        PyValueError::new_err(format!(
            "budget: invalid value {}; must be a positive integer (> 0) or None",
            repr_short(o)
        ))
    })?;
    if val <= 0 {
        return Err(PyValueError::new_err(format!(
            "budget: invalid value {val}; must be a positive integer (> 0) or None"
        )));
    }
    Ok(Some(val as usize))
}

fn extract_optional_palette(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Palette>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(pal) = o.extract::<PyRef<'_, PyPalette>>() {
        return Ok(Some(pal.inner.clone()));
    }
    Err(PyTypeError::new_err(format!(
        "palette: got {} {}; expected a meshwright.Palette or None",
        type_name(o),
        repr_short(o)
    )))
}

fn flatten_scene_nodes(items: &Bound<'_, PyTuple>, out: &mut Vec<SceneNode>) -> PyResult<()> {
    for item in items.iter() {
        push_scene_item(&item, out)?;
    }
    Ok(())
}

fn push_scene_item(item: &Bound<'_, PyAny>, out: &mut Vec<SceneNode>) -> PyResult<()> {
    if let Ok(part) = item.extract::<PyRef<'_, PyPart>>() {
        out.push(SceneNode::Part(part.inner.clone()));
        return Ok(());
    }
    if let Ok(group) = item.extract::<PyRef<'_, PyGroup>>() {
        out.push(SceneNode::Group(group.inner.clone()));
        return Ok(());
    }
    if let Ok(sock) = item.extract::<PyRef<'_, PySocket>>() {
        out.push(SceneNode::Socket(sock.inner.clone()));
        return Ok(());
    }
    if let Ok(skel) = item.extract::<PyRef<'_, PySkeleton>>() {
        out.push(SceneNode::Skeleton(skel.inner.clone()));
        return Ok(());
    }
    if let Ok(col) = item.extract::<PyRef<'_, game_py::PyCollider>>() {
        out.push(SceneNode::Collider(col.inner.clone()));
        return Ok(());
    }
    if item.extract::<PyRef<'_, fit_py::PyExpectation>>().is_ok()
        || item.extract::<PyRef<'_, fit_py::PyAllowance>>().is_ok()
    {
        return Ok(());
    }
    if let Ok(list) = item.downcast::<PyList>() {
        for sub in list.iter() {
            push_scene_item(&sub, out)?;
        }
        return Ok(());
    }
    if let Ok(tup) = item.downcast::<PyTuple>() {
        for sub in tup.iter() {
            push_scene_item(&sub, out)?;
        }
        return Ok(());
    }
    // Slice 38b: an Asset becomes a Group named after it, its names prefixed.
    if let Ok(a) = item.extract::<PyRef<'_, PyAsset>>() {
        out.push(SceneNode::Group(nest_py::asset_to_group(&a, None)?));
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "parts: got {} {}; expected Part, Group, Socket, Skeleton, Asset, or a list/tuple of them",
        type_name(item),
        repr_short(item)
    )))
}

pub(crate) fn fmt_f64(v: f64) -> String {
    if v == 0.0 {
        "0.0".to_string()
    } else if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

/// An immutable sRGB colour, optionally carrying a palette entry name.
#[pyclass(name = "Color", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyColor {
    pub(crate) inner: Color,
}

#[pymethods]
impl PyColor {
    #[new]
    #[pyo3(signature = (hex, name=None))]
    fn new(hex: &Bound<'_, PyAny>, name: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let hex_s = extract_str("hex", hex)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = match name_opt {
            Some(n) => Color::parse_named(n, &hex_s).map_err(PyValueError::new_err)?,
            None => Color::parse(&hex_s).map_err(PyValueError::new_err)?,
        };
        Ok(Self { inner })
    }

    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    #[getter]
    fn hex(&self) -> String {
        self.inner.hex.clone()
    }

    fn __str__(&self) -> String {
        self.inner.hex.clone()
    }

    fn __repr__(&self) -> String {
        match &self.inner.name {
            Some(n) => format!("Color(name={n:?}, hex={:?})", self.inner.hex),
            None => format!("Color({:?})", self.inner.hex),
        }
    }

    fn __richcmp__<'py>(
        &self,
        py: Python<'py>,
        other: &Bound<'py, PyAny>,
        op: CompareOp,
    ) -> PyResult<Bound<'py, PyAny>> {
        match op {
            CompareOp::Eq => {
                if let Ok(c) = other.extract::<PyRef<'_, PyColor>>() {
                    Ok((self.inner == c.inner).into_pyobject(py)?.to_owned().into_any())
                } else {
                    Ok(py.NotImplemented().into_bound(py))
                }
            }
            CompareOp::Ne => {
                if let Ok(c) = other.extract::<PyRef<'_, PyColor>>() {
                    Ok((self.inner != c.inner).into_pyobject(py)?.to_owned().into_any())
                } else {
                    Ok(py.NotImplemented().into_bound(py))
                }
            }
            _ => Ok(py.NotImplemented().into_bound(py)),
        }
    }

    fn __hash__(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.inner.hash(&mut hasher);
        hasher.finish()
    }
}

/// An immutable named colour palette.
#[pyclass(name = "Palette", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyPalette {
    inner: Palette,
}

#[pymethods]
impl PyPalette {
    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    #[getter]
    fn colors<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        for (k, c) in &self.inner.entries {
            dict.set_item(k, PyColor { inner: c.clone() })?;
        }
        Ok(dict)
    }

    fn __getitem__(&self, key: &Bound<'_, PyAny>) -> PyResult<PyColor> {
        let name = extract_str("key", key)?;
        let c = self.inner.get(&name).map_err(PyKeyError::new_err)?;
        Ok(PyColor { inner: c.clone() })
    }

    fn __getattr__(&self, name: &str) -> PyResult<PyColor> {
        if name.starts_with("__") && name.ends_with("__") {
            return Err(PyAttributeError::new_err(format!(
                "'Palette' object has no attribute {name:?}"
            )));
        }
        let c = self.inner.get(name).map_err(PyAttributeError::new_err)?;
        Ok(PyColor { inner: c.clone() })
    }

    fn __contains__(&self, key: &Bound<'_, PyAny>) -> bool {
        if let Ok(s) = key.extract::<String>() {
            self.inner.contains_name(&s)
        } else {
            false
        }
    }

    fn __len__(&self) -> usize {
        self.inner.entries.len()
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let names: Vec<&str> = self.inner.entries.iter().map(|(k, _)| k.as_str()).collect();
        let tup = PyTuple::new(py, names)?;
        tup.call_method0("__iter__")
    }

    fn __repr__(&self) -> String {
        let names: Vec<&str> = self.inner.entries.iter().map(|(k, _)| k.as_str()).collect();
        match &self.inner.name {
            Some(n) => format!("Palette(name={n:?}, colors={names:?})"),
            None => format!("Palette(colors={names:?})"),
        }
    }
}

/// A position in metres, asset space (+X left, +Y up, +Z front).
#[pyclass(name = "Point", frozen, module = "meshwright")]
#[derive(Debug, Clone, Copy)]
pub struct PyPoint {
    pub(crate) inner: Vec3,
    pub(crate) normal: Option<Vec3>,
}

impl PyPoint {
    pub(crate) fn from_vec3(inner: Vec3) -> Self {
        Self {
            inner,
            normal: None,
        }
    }

    pub(crate) fn with_normal(inner: Vec3, normal: Vec3) -> Self {
        Self {
            inner,
            normal: Some(normal),
        }
    }
}

#[pymethods]
impl PyPoint {
    #[new]
    fn new(
        x: &Bound<'_, PyAny>,
        y: &Bound<'_, PyAny>,
        z: &Bound<'_, PyAny>,
    ) -> PyResult<Self> {
        let x = extract_finite_f64("x", x)?;
        let y = extract_finite_f64("y", y)?;
        let z = extract_finite_f64("z", z)?;
        Ok(Self::from_vec3(Vec3::new(x, y, z)))
    }

    #[getter]
    fn x(&self) -> f64 {
        self.inner.x
    }

    #[getter]
    fn y(&self) -> f64 {
        self.inner.y
    }

    #[getter]
    fn z(&self) -> f64 {
        self.inner.z
    }

    #[getter]
    fn normal(&self) -> Option<PyPoint> {
        self.normal.map(PyPoint::from_vec3)
    }

    #[pyo3(name = "move", signature = (**kwargs))]
    fn move_by(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        Ok(Self {
            inner: self.inner.move_directions(up, down, left, right, front, back),
            normal: self.normal,
        })
    }

    fn __add__<'py>(&self, py: Python<'py>, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if let Ok(pt) = other.extract::<PyRef<'_, PyPoint>>() {
            return Ok(Py::new(py, Self::from_vec3(self.inner.add(pt.inner)))?.into_bound(py).into_any());
        }
        if other.downcast::<PyTuple>().is_ok() {
            let v = extract_point_like("other", other)?;
            return Ok(Py::new(py, Self::from_vec3(self.inner.add(v)))?.into_bound(py).into_any());
        }
        Ok(py.NotImplemented().into_bound(py))
    }

    fn __radd__<'py>(&self, py: Python<'py>, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        self.__add__(py, other)
    }

    fn __sub__<'py>(&self, py: Python<'py>, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if let Ok(pt) = other.extract::<PyRef<'_, PyPoint>>() {
            return Ok(Py::new(py, Self::from_vec3(self.inner.sub(pt.inner)))?.into_bound(py).into_any());
        }
        if other.downcast::<PyTuple>().is_ok() {
            let v = extract_point_like("other", other)?;
            return Ok(Py::new(py, Self::from_vec3(self.inner.sub(v)))?.into_bound(py).into_any());
        }
        Ok(py.NotImplemented().into_bound(py))
    }

    fn __rsub__<'py>(&self, py: Python<'py>, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if let Ok(pt) = other.extract::<PyRef<'_, PyPoint>>() {
            return Ok(Py::new(py, Self::from_vec3(pt.inner.sub(self.inner)))?.into_bound(py).into_any());
        }
        if other.downcast::<PyTuple>().is_ok() {
            let v = extract_point_like("other", other)?;
            return Ok(Py::new(py, Self::from_vec3(v.sub(self.inner)))?.into_bound(py).into_any());
        }
        Ok(py.NotImplemented().into_bound(py))
    }

    fn __mul__<'py>(&self, py: Python<'py>, scalar: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if scalar.is_instance_of::<PyBool>() {
            return Ok(py.NotImplemented().into_bound(py));
        }
        let Ok(s) = scalar.extract::<f64>() else {
            return Ok(py.NotImplemented().into_bound(py));
        };
        if !s.is_finite() {
            return Err(PyValueError::new_err(format!(
                "scalar: invalid value {s}; must be a finite number"
            )));
        }
        Ok(Py::new(py, Self::from_vec3(self.inner.scale(s)))?.into_bound(py).into_any())
    }

    fn __rmul__<'py>(&self, py: Python<'py>, scalar: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        self.__mul__(py, scalar)
    }

    fn __truediv__<'py>(&self, py: Python<'py>, scalar: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        if scalar.is_instance_of::<PyBool>() {
            return Ok(py.NotImplemented().into_bound(py));
        }
        let Ok(s) = scalar.extract::<f64>() else {
            return Ok(py.NotImplemented().into_bound(py));
        };
        if !s.is_finite() {
            return Err(PyValueError::new_err(format!(
                "scalar: invalid value {s}; must be a finite non-zero number"
            )));
        }
        if s == 0.0 {
            return Err(PyZeroDivisionError::new_err("Point division by zero"));
        }
        Ok(Py::new(py, Self::from_vec3(self.inner.scale(1.0 / s)))?.into_bound(py).into_any())
    }

    fn __neg__(&self) -> Self {
        Self::from_vec3(self.inner.scale(-1.0))
    }

    fn __pos__(&self) -> Self {
        *self
    }

    fn __len__(&self) -> usize {
        3
    }

    fn __getitem__(&self, idx: isize) -> PyResult<f64> {
        let i = if idx < 0 { idx + 3 } else { idx };
        match i {
            0 => Ok(self.inner.x),
            1 => Ok(self.inner.y),
            2 => Ok(self.inner.z),
            _ => Err(PyIndexError::new_err(format!(
                "Point index {idx} out of range (valid: 0, 1, 2)"
            ))),
        }
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let tup = PyTuple::new(py, [self.inner.x, self.inner.y, self.inner.z])?;
        tup.call_method0("__iter__")
    }

    fn __richcmp__<'py>(
        &self,
        py: Python<'py>,
        other: &Bound<'py, PyAny>,
        op: CompareOp,
    ) -> PyResult<Bound<'py, PyAny>> {
        match op {
            CompareOp::Eq => {
                if let Ok(pt) = other.extract::<PyRef<'_, PyPoint>>() {
                    Ok((self.inner == pt.inner).into_pyobject(py)?.to_owned().into_any())
                } else {
                    Ok(py.NotImplemented().into_bound(py))
                }
            }
            CompareOp::Ne => {
                if let Ok(pt) = other.extract::<PyRef<'_, PyPoint>>() {
                    Ok((self.inner != pt.inner).into_pyobject(py)?.to_owned().into_any())
                } else {
                    Ok(py.NotImplemented().into_bound(py))
                }
            }
            _ => Ok(py.NotImplemented().into_bound(py)),
        }
    }

    fn __hash__(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.inner.x.to_bits().hash(&mut hasher);
        self.inner.y.to_bits().hash(&mut hasher);
        self.inner.z.to_bits().hash(&mut hasher);
        hasher.finish()
    }

    fn __repr__(&self) -> String {
        format!(
            "Point({}, {}, {})",
            fmt_f64(self.inner.x),
            fmt_f64(self.inner.y),
            fmt_f64(self.inner.z)
        )
    }
}

/// An immutable named attachment point with a facing direction.
#[pyclass(name = "Socket", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PySocket {
    pub(crate) inner: Socket,
}

#[pymethods]
impl PySocket {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn bounds(&self) -> (PyPoint, PyPoint) {
        let b = self.inner.bounds();
        (PyPoint::from_vec3(b.min), PyPoint::from_vec3(b.max))
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.size()
    }

    #[pyo3(signature = (anchor=None))]
    fn at(&self, anchor: Option<&Bound<'_, PyAny>>) -> PyResult<PyPoint> {
        let a = match anchor {
            None => Anchor::CENTER,
            Some(o) => extract_anchor("anchor", o)?,
        };
        Ok(PyPoint::from_vec3(self.inner.at(a)))
    }

    fn place(&self, anchor: &Bound<'_, PyAny>, at: &Bound<'_, PyAny>) -> PyResult<Self> {
        let a = extract_anchor("anchor", anchor)?;
        let target = extract_point_like("at", at)?;
        Ok(Self {
            inner: self.inner.place(a, target),
        })
    }

    #[pyo3(name = "move", signature = (**kwargs))]
    fn move_by(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        Ok(Self {
            inner: self.inner.move_by(up, down, left, right, front, back),
        })
    }

    #[pyo3(signature = (degrees, about=None, around=None))]
    fn turn(
        &self,
        degrees: &Bound<'_, PyAny>,
        about: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let dir = extract_direction("about", about)?;
        let pivot = extract_optional_point_like("around", around)?;
        Ok(Self {
            inner: self.inner.turn(deg, dir, pivot),
        })
    }

    fn named(&self, name: &Bound<'_, PyAny>) -> PyResult<Self> {
        let n = extract_str("name", name)?;
        let inner = self.inner.named(n).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (across="left", *, at=None, name=None))]
    fn mirrored(
        &self,
        across: &str,
        at: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = Direction::parse_for_arg("across", across).map_err(PyValueError::new_err)?;
        let pt = match at {
            None => Vec3::ZERO,
            Some(o) if o.is_none() => Vec3::ZERO,
            Some(o) => extract_point_like("at", o)?,
        };
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .mirrored(dir, pt, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn on(&self, bone: &Bound<'_, PyAny>) -> PyResult<Self> {
        let bone_name = extract_bone_name("bone", bone)?;
        let inner = self
            .inner
            .on_bone(bone_name)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn __repr__(&self) -> String {
        let p = self.inner.position;
        let facing = Direction::name_from_unit_vec(self.inner.facing)
            .map(|w| format!("{w:?}"))
            .unwrap_or_else(|| {
                format!(
                    "({}, {}, {})",
                    fmt_f64(self.inner.facing.x),
                    fmt_f64(self.inner.facing.y),
                    fmt_f64(self.inner.facing.z)
                )
            });
        format!(
            "Socket(name={:?}, at=({}, {}, {}), facing={facing})",
            self.inner.name,
            fmt_f64(p.x),
            fmt_f64(p.y),
            fmt_f64(p.z)
        )
    }
}

/// An immutable 3D curve or path sampled adaptively by the engine.
#[pyclass(name = "Path", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyPath {
    pub(crate) inner: CurvePath,
}

#[pymethods]
impl PyPath {
    #[getter]
    fn length(&self) -> f64 {
        self.inner.length()
    }

    #[getter]
    fn closed(&self) -> bool {
        self.inner.closed
    }

    fn at(&self, fraction: &Bound<'_, PyAny>) -> PyResult<PyPoint> {
        let f = extract_finite_f64("fraction", fraction)?;
        let pt = self.inner.at(f).map_err(PyValueError::new_err)?;
        Ok(PyPoint::from_vec3(pt))
    }

    fn direction(&self, fraction: &Bound<'_, PyAny>) -> PyResult<PyPoint> {
        let f = extract_finite_f64("fraction", fraction)?;
        let dir = self.inner.direction(f).map_err(PyValueError::new_err)?;
        Ok(PyPoint::from_vec3(dir))
    }

    fn then(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
        let o = other.extract::<PyRef<'_, PyPath>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "other: got {} {}; expected a meshwright.Path",
                type_name(other),
                repr_short(other)
            ))
        })?;
        let joined = self.inner.then(&o.inner).map_err(PyValueError::new_err)?;
        Ok(Self { inner: joined })
    }

    #[staticmethod]
    #[pyo3(signature = (*, turns=None, radius=None, rise=None, lying_on=None, hung_on=None, about=None, center=None, rope_radius=None, seed=None))]
    #[allow(clippy::too_many_arguments)]
    fn coil(
        turns: Option<&Bound<'_, PyAny>>,
        radius: Option<&Bound<'_, PyAny>>,
        rise: Option<&Bound<'_, PyAny>>,
        lying_on: Option<&Bound<'_, PyAny>>,
        hung_on: Option<&Bound<'_, PyAny>>,
        about: Option<&Bound<'_, PyAny>>,
        center: Option<&Bound<'_, PyAny>>,
        rope_radius: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        soft_py::_path_coil(turns, radius, rise, lying_on, hung_on, about, center, rope_radius, seed)
    }

    fn __repr__(&self) -> String {
        format!(
            "Path(length={}, closed={})",
            fmt_f64(self.inner.length()),
            if self.inner.closed { "True" } else { "False" }
        )
    }
}

/// An immutable primitive shape in asset space.
#[pyclass(name = "Part", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyPart {
    pub(crate) inner: Part,
}


/// Slice 23c: `"foot"` names the middle of a shape's lowest corners (see foot.rs).
fn is_foot(o: &Bound<'_, PyAny>) -> bool {
    o.extract::<String>().is_ok_and(|s| s == "foot")
}

fn foot_point(nodes: &[SceneNode]) -> PyResult<Vec3> {
    meshwright_core::foot::foot_of(nodes).ok_or_else(|| PyValueError::new_err("anchor 'foot': the shape has no triangles"))
}

#[pymethods]
impl PyPart {
    /// Slice 28: non-uniform scale along the asset's axes about `around` (default: the centre).
    #[pyo3(signature = (x, y=None, z=None, *, around=None))]
    fn scale(
        &self,
        x: &Bound<'_, PyAny>,
        y: Option<&Bound<'_, PyAny>>,
        z: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let (f, pivot) = duel_py::extract_scale_args(x, y, z, around)?;
        let inner = meshwright_core::part_scale::scale_part(&self.inner, f, pivot)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    /// The bone this part is on (`.on(bone)`), or None when unbound or skinned to a chain.
    #[getter]
    fn bone(&self) -> Option<String> {
        match &self.inner.skin_binding {
            Some(meshwright_core::rig::SkinBinding::OnBone(b)) => Some(b.clone()),
            _ => None,
        }
    }

    #[getter]
    fn bounds(&self) -> (PyPoint, PyPoint) {
        let b = self.inner.bounds();
        (PyPoint::from_vec3(b.min), PyPoint::from_vec3(b.max))
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.size()
    }

    #[pyo3(signature = (anchor=None))]
    fn at(&self, anchor: Option<&Bound<'_, PyAny>>) -> PyResult<PyPoint> {
        if anchor.is_some_and(is_foot) {
            return Ok(PyPoint::from_vec3(foot_point(&[SceneNode::Part(self.inner.clone())])?));
        }
        if let Some(o) = anchor {
            if let Ok(s) = o.extract::<String>() {
                let norm = s.trim().to_ascii_lowercase();
                if norm == "start" {
                    if let Some(pt) = self.inner.rope_endpoint(false) {
                        return Ok(PyPoint::from_vec3(pt));
                    }
                } else if norm == "end" {
                    if let Some(pt) = self.inner.rope_endpoint(true) {
                        return Ok(PyPoint::from_vec3(pt));
                    }
                }
            }
        }
        let a = match anchor {
            None => Anchor::CENTER,
            Some(o) => extract_anchor("anchor", o)?,
        };
        Ok(PyPoint::from_vec3(self.inner.at(a)))
    }

    fn place(&self, anchor: &Bound<'_, PyAny>, at: &Bound<'_, PyAny>) -> PyResult<Self> {
        if is_foot(anchor) {
            // Slice 23c: the middle of the lowest corners goes to the point.
            let target = extract_point_like("at", at)?;
            let shift = target.sub(foot_point(&[SceneNode::Part(self.inner.clone())])?);
            let c = self.inner.at(Anchor::CENTER);
            return Ok(Self { inner: self.inner.place(Anchor::CENTER, c.add(shift)) });
        }
        let a = extract_anchor("anchor", anchor)?;
        let target = extract_point_like("at", at)?;
        Ok(Self {
            inner: self.inner.place(a, target),
        })
    }

    #[pyo3(name = "move", signature = (**kwargs))]
    fn move_by(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        Ok(Self {
            inner: self.inner.move_by(up, down, left, right, front, back),
        })
    }

    #[pyo3(signature = (degrees, about=None, around=None))]
    fn turn(
        &self,
        degrees: &Bound<'_, PyAny>,
        about: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let dir = extract_direction("about", about)?;
        let pivot = extract_optional_point_like("around", around)?;
        Ok(Self {
            inner: self.inner.turn(deg, dir, pivot),
        })
    }

    fn named(&self, name: &Bound<'_, PyAny>) -> PyResult<Self> {
        let n = extract_str("name", name)?;
        let inner = self.inner.named(n).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (at, about, *, max, min=None))]
    fn hinge(
        &self,
        at: &Bound<'_, PyAny>,
        about: &Bound<'_, PyAny>,
        max: &Bound<'_, PyAny>,
        min: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let pivot = extract_point_like("at", at)?;
        let dir = extract_required_direction("about", about)?;
        let max_v = extract_finite_f64("max", max)?;
        let min_v = extract_optional_finite_f64("min", min, 0.0)?;
        let inner = self
            .inner
            .hinge(pivot, dir, min_v, max_v)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (toward, *, max, min=None))]
    fn slider(
        &self,
        toward: &Bound<'_, PyAny>,
        max: &Bound<'_, PyAny>,
        min: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = extract_required_direction("toward", toward)?;
        let max_v = extract_finite_f64("max", max)?;
        let min_v = extract_optional_finite_f64("min", min, 0.0)?;
        let inner = self
            .inner
            .slider(dir, min_v, max_v)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (at, about))]
    fn spin(&self, at: &Bound<'_, PyAny>, about: &Bound<'_, PyAny>) -> PyResult<Self> {
        let pivot = extract_point_like("at", at)?;
        let dir = extract_required_direction("about", about)?;
        let inner = self.inner.spin(pivot, dir).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (crease=None))]
    fn smooth(&self, crease: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let deg = extract_optional_finite_f64("crease", crease, 40.0)?;
        let inner = self.inner.smooth(deg).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Slice 35: texture weight (`weight=2` for parts seen close, `0` for faces nobody sees) and
    /// `share=False` (never share texture space with equal copies).
    #[pyo3(signature = (*, weight=None, share=None))]
    fn texels(&self, weight: Option<&Bound<'_, PyAny>>, share: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: large_py::part_texels(&self.inner, weight, share)? })
    }

    /// Slice 35: an equal copy that shares texture space with this one.
    #[pyo3(signature = (name=None))]
    fn copy(&self, name: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: large_py::part_copy(&self.inner, name)? })
    }

    #[pyo3(signature = (degrees, *, along="front", toward="up", at=None))]
    fn bend(
        &self,
        degrees: &Bound<'_, PyAny>,
        along: &str,
        toward: &str,
        at: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let along_d = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let toward_d =
            Direction::parse_for_arg("toward", toward).map_err(PyValueError::new_err)?;
        let at_coord = extract_optional_bend_at(at, along_d, self.inner.bounds())?;
        let inner = self
            .inner
            .bend(deg, along_d, toward_d, at_coord)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (degrees, *, along="up"))]
    fn twist(&self, degrees: &Bound<'_, PyAny>, along: &str) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let along_d = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let inner = self
            .inner
            .twist(deg, along_d)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn edge(&self, which: &Bound<'_, PyAny>) -> PyResult<PyPath> {
        if !self.inner.is_box() {
            return Err(PyTypeError::new_err(format!(
                "edge() is only supported on parts created by box(), got a {} part",
                self.inner.kind.prefix()
            )));
        }
        let s = extract_str("which", which)?;
        let path = self.inner.edge(&s).map_err(PyValueError::new_err)?;
        Ok(PyPath { inner: path })
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (path, *, count=None, spacing=None, align=None, start=None, end=None, name=None, inset=None, on=None))]
    fn along(
        &self,
        path: &Bound<'_, PyAny>,
        count: Option<&Bound<'_, PyAny>>,
        spacing: Option<&Bound<'_, PyAny>>,
        align: Option<&Bound<'_, PyAny>>,
        start: Option<&Bound<'_, PyAny>>,
        end: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        inset: Option<&Bound<'_, PyAny>>,
        on: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        // Slice 21: `rivet.along(box.edges(...), spacing=...)` places copies along edges.
        if let Some(g) = edit_py::along_dispatch(self.as_scene_node(), path, count, spacing, inset, on, name)? {
            return Ok(g);
        }
        let p = path.extract::<PyRef<'_, PyPath>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "path: got {} {}; expected a meshwright.Path",
                type_name(path),
                repr_short(path)
            ))
        })?;
        let count_opt = match count {
            None => None,
            Some(o) if o.is_none() => None,
            Some(o) => {
                if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                    return Err(PyTypeError::new_err(format!(
                        "count: got {} {}; expected an int >= 1",
                        type_name(o),
                        repr_short(o)
                    )));
                }
                let n: i64 = o.extract()?;
                if n < 1 {
                    return Err(PyValueError::new_err(format!(
                        "count: invalid value {n}; must be an integer >= 1"
                    )));
                }
                Some(n as usize)
            }
        };
        let spacing_opt = extract_optional_positive_f64("spacing", spacing)?;
        let align_b = extract_bool("align", align, true)?;
        let start_v = extract_optional_finite_f64("start", start, 0.0)?;
        let end_v = extract_optional_finite_f64("end", end, 1.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .along(&p.inner, count_opt, spacing_opt, align_b, start_v, end_v, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    #[pyo3(signature = (lower, upper, *, thickness, color=None, material=None, name=None))]
    fn band(
        &self,
        lower: &Bound<'_, PyAny>,
        upper: &Bound<'_, PyAny>,
        thickness: &Bound<'_, PyAny>,
        color: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let lower_v = extract_finite_f64("lower", lower)?;
        let upper_v = extract_finite_f64("upper", upper)?;
        let thick_v = extract_positive_finite_f64("thickness", thickness)?;
        let (col, mat_opt) = extract_color_and_material(color, material)?;
        let name_opt = extract_optional_str("name", name)?;
        let mut inner = self
            .inner
            .band(lower_v, upper_v, thick_v, col, name_opt)
            .map_err(|e| match e {
                BandError::WrongPartType(msg) => PyTypeError::new_err(msg),
                BandError::InvalidValue(msg) => PyValueError::new_err(msg),
            })?;
        if let Some(m) = mat_opt {
            inner = inner.apply_material(m);
        }
        Ok(Self { inner })
    }

    #[pyo3(signature = (name, r#where="center"))]
    fn opening_point(&self, name: &Bound<'_, PyAny>, r#where: &str) -> PyResult<PyPoint> {
        if !self.inner.is_wall() {
            return Err(PyTypeError::new_err(format!(
                "opening_point() is only supported on parts created by wall(), got a {} part",
                self.inner.kind.prefix()
            )));
        }
        let op_name = extract_str("name", name)?;
        let anchor = Anchor::parse(r#where).map_err(PyValueError::new_err)?;
        let pt = self
            .inner
            .opening_point(&op_name, anchor)
            .map_err(PyKeyError::new_err)?;
        Ok(PyPoint::from_vec3(pt))
    }

    #[pyo3(signature = (across="left", *, at=None, name=None))]
    fn mirrored(
        &self,
        across: &str,
        at: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = Direction::parse_for_arg("across", across).map_err(PyValueError::new_err)?;
        let pt = match at {
            None => Vec3::ZERO,
            Some(o) if o.is_none() => Vec3::ZERO,
            Some(o) => extract_point_like("at", o)?,
        };
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .mirrored(dir, pt, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (count, *, toward, spacing, name=None))]
    fn repeat(
        &self,
        count: &Bound<'_, PyAny>,
        toward: &Bound<'_, PyAny>,
        spacing: &Bound<'_, PyAny>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected an int >= 1",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be an integer >= 1"
            )));
        }
        let dir = extract_required_direction("toward", toward)?;
        let sp = extract_finite_f64("spacing", spacing)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .repeat(n_i64 as usize, dir, sp, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    fn on(&self, bone: &Bound<'_, PyAny>) -> PyResult<Self> {
        let bone_name = extract_bone_name("bone", bone)?;
        let inner = self
            .inner
            .on_bone(bone_name)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (*bones, blend=None))]
    fn skin(
        &self,
        bones: &Bound<'_, PyTuple>,
        blend: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        if !self.inner.is_loft() {
            return Err(PyTypeError::new_err(format!(
                "skin() is only supported on parts created by loft(), got a {} part",
                self.inner.kind.prefix()
            )));
        }
        let bone_names = extract_bone_names_from_args(bones)?;
        let blend_v = extract_optional_finite_f64("blend", blend, 0.15)?;
        let inner = self
            .inner
            .skin(bone_names, blend_v)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (count, *, about="up", at=None, start=None, name=None))]
    fn around(
        &self,
        count: &Bound<'_, PyAny>,
        about: &str,
        at: Option<&Bound<'_, PyAny>>,
        start: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected an int >= 1",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be an integer >= 1"
            )));
        }
        let dir = Direction::parse_for_arg("about", about).map_err(PyValueError::new_err)?;
        let pt = match at {
            None => Vec3::ZERO,
            Some(o) if o.is_none() => Vec3::ZERO,
            Some(o) => extract_point_like("at", o)?,
        };
        let start_deg = extract_optional_finite_f64("start", start, 0.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .around(n_i64 as usize, dir, pt, start_deg, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    #[pyo3(signature = (amount, *, scale=None, seed=None, along=None, kind="smooth", detail=None))]
    fn displace(
        &self,
        amount: &Bound<'_, PyAny>,
        scale: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
        kind: &str,
        detail: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let amt = extract_finite_f64("amount", amount)?;
        let sc = match scale {
            None => 1.0,
            Some(o) => extract_positive_finite_f64("scale", o)?,
        };
        let seed_opt = extract_optional_seed(seed)?;
        let along_opt = extract_optional_direction("along", along)?;
        let kind_v = DisplaceKind::parse(kind).map_err(PyValueError::new_err)?;
        let detail_opt = match detail {
            None => None,
            Some(o) if o.is_none() => None,
            Some(o) => Some(extract_positive_finite_f64("detail", o)?),
        };
        let inner = self
            .inner
            .displace_with_kind(
                amt,
                sc,
                seed_opt,
                current_build_seed(),
                along_opt,
                kind_v,
                detail_opt,
            )
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (edge))]
    fn subdivide(&self, edge: &Bound<'_, PyAny>) -> PyResult<Self> {
        let edge_m = extract_positive_finite_f64("edge", edge)?;
        let inner = self
            .inner
            .subdivide(edge_m)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (start_color, end_color, *, along="up", start=None, end=None))]
    fn gradient(
        &self,
        start_color: &Bound<'_, PyAny>,
        end_color: &Bound<'_, PyAny>,
        along: &str,
        start: Option<&Bound<'_, PyAny>>,
        end: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let c0 = extract_color("start_color", start_color)?;
        let c1 = extract_color("end_color", end_color)?;
        let dir = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let s0 = extract_optional_finite_f64("start", start, 0.0)?;
        let s1 = extract_optional_finite_f64("end", end, 1.0)?;
        let inner = self
            .inner
            .gradient(c0, c1, dir, s0, s1)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, facing="up", within=None, amount=None, soft=None, shell=None, grain=None, sheltered=true, kind=None, over_stain=false, seed=None))]
    #[allow(clippy::too_many_arguments)]
    fn cover(
        &self,
        py: Python<'_>,
        color: &Bound<'_, PyAny>,
        facing: &str,
        within: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        soft: Option<&Bound<'_, PyAny>>,
        shell: Option<&Bound<'_, PyAny>>,
        grain: Option<&Bound<'_, PyAny>>,
        sheltered: bool,
        kind: Option<&Bound<'_, PyAny>>,
        over_stain: bool,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let col = extract_color("color", color)?;
        let dir = Direction::parse_for_arg("facing", facing).map_err(PyValueError::new_err)?;
        let w_deg = extract_optional_finite_f64("within", within, 35.0)?;
        let amt = extract_optional_finite_f64("amount", amount, 1.0)?;
        let sft = extract_optional_finite_f64("soft", soft, 0.0)?;
        let shl = extract_optional_finite_f64("shell", shell, 0.0)?;
        let grn = extract_optional_finite_f64("grain", grain, 0.2)?;
        let cover_kind = match kind {
            None => CoverKind::Plain,
            Some(o) if o.is_none() => CoverKind::Plain,
            Some(o) => {
                let s = extract_str("kind", o)?;
                CoverKind::parse(&s).map_err(PyValueError::new_err)?
            }
        };
        let seed_opt = extract_optional_seed(seed)?;
        match part_cover_ex_full(
            &self.inner,
            col,
            dir,
            w_deg,
            amt,
            sft,
            shl,
            grn,
            sheltered,
            cover_kind,
            over_stain,
            seed_opt,
            current_build_seed(),
        )
        .map_err(PyValueError::new_err)?
        {
            CoverOutcome::Part(inner) => Ok(Py::new(py, PyPart { inner })?.into_any()),
            CoverOutcome::Group(inner) => Ok(Py::new(py, PyGroup { inner })?.into_any()),
        }
    }

    #[pyo3(signature = (color, from_ground=None, amount=None, *, seed=None))]
    fn stain(
        &self,
        color: &Bound<'_, PyAny>,
        from_ground: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let fg = extract_optional_finite_f64("from_ground", from_ground, 0.15)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.6)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = part_stain(&self.inner, col, fg, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (kind, *, scale=None, strength=None, accent=None, seed=None))]
    fn texture(
        &self,
        kind: &Bound<'_, PyAny>,
        scale: Option<&Bound<'_, PyAny>>,
        strength: Option<&Bound<'_, PyAny>>,
        accent: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let kind_str = extract_str("kind", kind)?;
        let kind_v = TextureKind::parse(&kind_str).map_err(PyValueError::new_err)?;
        let (sc, scale_explicit) = match scale {
            None => (1.0, false),
            Some(o) if o.is_none() => (1.0, false),
            Some(o) => (extract_positive_finite_f64("scale", o)?, true),
        };
        let str_v = extract_optional_finite_f64("strength", strength, 1.0)?;
        let acc = extract_optional_color("accent", accent)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .texture_with_scale_mode(
                kind_v,
                sc,
                scale_explicit,
                str_v,
                acc,
                seed_opt,
                current_build_seed(),
            )
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, below=None, fade=None, amount=None, seed=None))]
    fn grime(
        &self,
        color: &Bound<'_, PyAny>,
        below: Option<&Bound<'_, PyAny>>,
        fade: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let below_v = extract_optional_finite_f64("below", below, 1.0)?;
        let fade_v = extract_optional_finite_f64("fade", fade, 0.4)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.6)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .grime(col, below_v, fade_v, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, amount=None, seed=None))]
    fn streaks(
        &self,
        color: &Bound<'_, PyAny>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.3)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .streaks(col, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (face, uv=None))]
    fn face_point(
        &self,
        face: &Bound<'_, PyAny>,
        uv: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPoint> {
        fit_py::part_face_point_py(&self.inner, face, uv)
    }

    /// Turn and move this part so it rests on `on`. `at` is a face name with `uv` across it, or a point
    /// from which a ray is cast along `along` (a direction word or vector) to the surface. `axis` is
    /// turned to the surface normal, the part moves out by its own extent plus `clearance` metres (a
    /// negative clearance sinks it in), then spins `spin` degrees about the normal.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (on, at=None, uv=None, *, along=None, axis=None, clearance=None, spin=None))]
    fn seat(
        &self,
        on: &Bound<'_, PyAny>,
        at: Option<&Bound<'_, PyAny>>,
        uv: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
        axis: Option<&Bound<'_, PyAny>>,
        clearance: Option<&Bound<'_, PyAny>>,
        spin: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::part_seat_py(&self.inner, on, at, uv, along, axis, clearance, spin)
    }

    #[pyo3(signature = (in_, *, inset=None, gap=None, at=None))]
    fn flush(
        &self,
        in_: &Bound<'_, PyAny>,
        inset: Option<&Bound<'_, PyAny>>,
        gap: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::part_flush_py(&self.inner, in_, inset, gap, at)
    }

    #[pyo3(signature = (t, angle=None))]
    fn surface_at(
        &self,
        t: &Bound<'_, PyAny>,
        angle: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPoint> {
        fit_py::part_surface_at_py(&self.inner, t, angle)
    }

    #[pyo3(signature = (amount=None, *, count=None, size=None, edges=None, corners=None, seed=None))]
    fn chip(
        &self,
        amount: Option<&Bound<'_, PyAny>>,
        count: Option<&Bound<'_, PyAny>>,
        size: Option<&Bound<'_, PyAny>>,
        edges: Option<&Bound<'_, PyAny>>,
        corners: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::part_chip_py(&self.inner, amount, count, size, edges, corners, seed)
    }

    #[pyo3(signature = (material))]
    fn material(&self, material: &Bound<'_, PyAny>) -> PyResult<Self> {
        let mat = extract_required_material("material", material)?;
        Ok(Self {
            inner: meshwright_core::layers::apply_material_with_regions(&self.inner, mat)
                .map_err(PyValueError::new_err)?,
        })
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (image, *, on, at=None, size, rotate=None, layer=None, key=None))]
    fn decal(
        &self,
        image: &Bound<'_, PyAny>,
        on: &Bound<'_, PyAny>,
        at: Option<&Bound<'_, PyAny>>,
        size: &Bound<'_, PyAny>,
        rotate: Option<&Bound<'_, PyAny>>,
        layer: Option<&Bound<'_, PyAny>>,
        key: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let img = extract_required_image("image", image)?;
        let on_str = extract_str("on", on)?;
        let placement = DecalPlacement::parse(&on_str).map_err(PyValueError::new_err)?;
        let at_uv = extract_optional_decal_at(at)?;
        let aspect = img
            .data
            .as_ref()
            .map_or(1.0, |d| (d.height as f64) / (d.width.max(1) as f64));
        let size_wh = extract_decal_size(size, aspect)?;
        let rot_deg = extract_optional_finite_f64("rotate", rotate, 0.0)?;
        let layer_v = match extract_optional_str("layer", layer)? {
            Some(s) => DecalLayer::parse(&s).map_err(PyValueError::new_err)?,
            None => DecalLayer::Paint,
        };
        let key_opt = extract_optional_key_color(key)?;
        let inner = self
            .inner
            .apply_decal(img, placement, at_uv, size_wh, rot_deg, layer_v, key_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Slice 34: text written on the part in the engine's built-in font (a decal).
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (text, *, on=None, at=None, height=None, color=None, rotate=None, layer=None, weight=None, background=None))]
    fn text(
        &self,
        text: &Bound<'_, PyAny>,
        on: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        height: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        rotate: Option<&Bound<'_, PyAny>>,
        layer: Option<&Bound<'_, PyAny>>,
        weight: Option<&Bound<'_, PyAny>>,
        background: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let inner = text_py::part_text(&self.inner, text, on, at, height, color, rotate, layer, weight, background)?;
        Ok(Self { inner })
    }

    /// Slice 29c: this solid with `other` (a part, group or list) cut away.
    #[pyo3(signature = (other, *, cap_color=None, cap_material=None))]
    fn cut(&self, other: &Bound<'_, PyAny>, cap_color: Option<&Bound<'_, PyAny>>, cap_material: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_boolean(&self.inner, other, meshwright_core::boolean::BoolOp::Cut, cap_color, cap_material)? })
    }

    /// Slice 29c: one closed solid of this part and `other`, the faces inside each other gone.
    #[pyo3(signature = (other))]
    fn union(&self, other: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_boolean(&self.inner, other, meshwright_core::boolean::BoolOp::Union, None, None)? })
    }

    /// Slice 29c: the solid both this part and `other` fill.
    #[pyo3(signature = (other, *, cap_color=None, cap_material=None))]
    fn intersect(&self, other: &Bound<'_, PyAny>, cap_color: Option<&Bound<'_, PyAny>>, cap_material: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_boolean(&self.inner, other, meshwright_core::boolean::BoolOp::Intersect, cap_color, cap_material)? })
    }

    /// Slice 29c: round holes from a named side (through when `depth` is None).
    #[pyo3(signature = (diameter, *, on=None, at=None, depth=None, countersink=None))]
    fn drill(
        &self,
        diameter: &Bound<'_, PyAny>,
        on: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
        countersink: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_drill(&self.inner, diameter, on, at, depth, countersink)? })
    }

    /// Slice 29c: a 2D shape (mw.text, mw.circle, mw.rect, points) cut `depth` into a face.
    #[pyo3(signature = (shape, depth, *, on=None, at=None, color=None, material=None))]
    fn engrave(
        &self,
        shape: &Bound<'_, PyAny>,
        depth: &Bound<'_, PyAny>,
        on: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_letter(&self.inner, shape, depth, false, on, at, color, material)? })
    }

    /// Slice 29c: a 2D shape raised `height` from a face.
    #[pyo3(signature = (shape, height, *, on=None, at=None, color=None, material=None))]
    fn emboss(
        &self,
        shape: &Bound<'_, PyAny>,
        height: &Bound<'_, PyAny>,
        on: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self { inner: cuts_py::part_letter(&self.inner, shape, height, true, on, at, color, material)? })
    }

    #[pyo3(signature = (tag))]
    fn detail(&self, tag: &Bound<'_, PyAny>) -> PyResult<Self> {
        let s = extract_str("detail", tag)?;
        let dt = DetailTag::parse(&s).map_err(PyValueError::new_err)?;
        Ok(Self {
            inner: self.inner.with_detail_tag(dt),
        })
    }

    #[pyo3(signature = (width))]
    fn outline(&self, width: &Bound<'_, PyAny>) -> PyResult<Self> {
        let ov = extract_outline_override(width)?;
        Ok(Self {
            inner: self.inner.with_outline(ov),
        })
    }

    #[pyo3(signature = (color, strength=None))]
    fn glow(
        &self,
        color: &Bound<'_, PyAny>,
        strength: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let s = extract_optional_finite_f64("strength", strength, DEFAULT_GLOW_STRENGTH)?;
        let spec = GlowSpec::new(col, s).map_err(PyValueError::new_err)?;
        Ok(Self {
            inner: self.inner.with_glow(spec),
        })
    }

    #[pyo3(signature = (where_, *, at=None))]
    fn pin(&self, where_: &Bound<'_, PyAny>, at: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_pin_impl(&self.inner, where_, at)?,
        })
    }

    #[pyo3(signature = (target, *, along=None, every=None, count=None))]
    fn pin_to(
        &self,
        target: &Bound<'_, PyAny>,
        along: Option<&Bound<'_, PyAny>>,
        every: Option<&Bound<'_, PyAny>>,
        count: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_pin_to_impl(&self.inner, target, along, every, count)?,
        })
    }

    #[pyo3(signature = (*targets))]
    fn drape_over(&self, targets: &Bound<'_, PyTuple>) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_drape_over_impl(&self.inner, targets)?,
        })
    }

    #[pyo3(signature = (*, gravity=None, stiffness=None, wind=None, steps=None, floor=None))]
    fn settle(
        &self,
        gravity: Option<&Bound<'_, PyAny>>,
        stiffness: Option<&Bound<'_, PyAny>>,
        wind: Option<&Bound<'_, PyAny>>,
        steps: Option<&Bound<'_, PyAny>>,
        floor: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_settle_impl(&self.inner, gravity, stiffness, wind, steps, floor)?,
        })
    }

    #[pyo3(signature = (at, *, size=None, seed=None))]
    fn tear(
        &self,
        at: &Bound<'_, PyAny>,
        size: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_tear_impl(&self.inner, at, size, seed)?,
        })
    }

    #[pyo3(signature = (edge=None, *, depth=None, seed=None))]
    fn fray(
        &self,
        edge: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_fray_impl(&self.inner, edge, depth, seed)?,
        })
    }

    #[pyo3(signature = (edge=None, shape=None, *, count=None, depth=None))]
    fn cut_edge(
        &self,
        edge: Option<&Bound<'_, PyAny>>,
        shape: Option<&Bound<'_, PyAny>>,
        count: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: soft_py::part_cut_edge_impl(&self.inner, edge, shape, count, depth)?,
        })
    }

    #[pyo3(signature = (count, *, depth=None, seed=None, block=None))]
    fn facet(
        &self,
        count: &Bound<'_, PyAny>,
        depth: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        block: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected a non-negative integer",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 0 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be >= 0"
            )));
        }
        let depth_v = extract_optional_finite_f64("depth", depth, 0.15)?;
        let seed_opt = extract_optional_seed(seed)?;
        let block_opt = extract_optional_block_idx(block)?;
        let inner = self
            .inner
            .facet(n_i64 as usize, depth_v, seed_opt, current_build_seed(), block_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (pieces, *, seed=None, gap=None, name=None, block=None))]
    fn split(
        &self,
        pieces: &Bound<'_, PyAny>,
        seed: Option<&Bound<'_, PyAny>>,
        gap: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        block: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        if pieces.is_instance_of::<PyBool>() || !pieces.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "pieces: got {} {}; expected a positive integer",
                type_name(pieces),
                repr_short(pieces)
            )));
        }
        let p_i64: i64 = pieces.extract()?;
        if p_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "pieces: invalid value {p_i64}; must be >= 1"
            )));
        }
        let seed_opt = extract_optional_seed(seed)?;
        let gap_v = extract_optional_finite_f64("gap", gap, 0.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let block_opt = extract_optional_block_idx(block)?;
        let inner = self
            .inner
            .split(
                p_i64 as usize,
                seed_opt,
                gap_v,
                name_opt,
                current_build_seed(),
                block_opt,
            )
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    #[pyo3(signature = (triangles))]
    fn reduce(&self, triangles: &Bound<'_, PyAny>) -> PyResult<Self> {
        if triangles.is_instance_of::<PyBool>() || !triangles.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "triangles: got {} {}; expected a positive integer",
                type_name(triangles),
                repr_short(triangles)
            )));
        }
        let t_i64: i64 = triangles.extract()?;
        if t_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "triangles: invalid value {t_i64}; must be a positive integer"
            )));
        }
        let inner = self
            .inner
            .reduce(t_i64 as usize)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (levels=None, *, crease=None, crease_deg=None))]
    fn subdivide_smooth(
        &self,
        levels: Option<&Bound<'_, PyAny>>,
        crease: Option<&Bound<'_, PyAny>>,
        crease_deg: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let lv = organic_py::extract_positive_usize("levels", levels, 2)?;
        let rules = organic_py::extract_crease_rules(crease)?;
        let cdeg = extract_optional_finite_f64("crease_deg", crease_deg, 45.0)?;
        let inner = self
            .inner
            .subdivide_smooth(lv, &rules, cdeg)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (target=None, *, quads=None, feature_deg=None))]
    fn remesh(
        &self,
        target: Option<&Bound<'_, PyAny>>,
        quads: Option<&Bound<'_, PyAny>>,
        feature_deg: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let tgt = organic_py::extract_positive_usize("target", target, 1200)?;
        let q = extract_bool("quads", quads, true)?;
        let fdeg = extract_optional_finite_f64("feature_deg", feature_deg, 38.0)?;
        let inner = self
            .inner
            .remesh(tgt, q, fdeg)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[getter]
    fn face_count(&self) -> usize {
        self.inner.face_count()
    }

    #[getter]
    fn quad_count(&self) -> usize {
        self.inner.quad_count()
    }

    #[getter]
    fn quad_ratio(&self) -> f64 {
        self.inner.quad_ratio()
    }

    // Slice 21: selections and edits (bodies in edit_py.rs).
    #[pyo3(signature = (name=None, *, facing=None, within=None))]
    fn faces(
        &self,
        name: Option<&Bound<'_, PyAny>>,
        facing: Option<&Bound<'_, PyAny>>,
        within: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<edit_py::PySelection> {
        edit_py::faces(&self.inner, name, facing, within)
    }

    #[pyo3(signature = (*, sharper=None, on=None, along=None, r#loop=None))]
    fn edges(
        &self,
        sharper: Option<&Bound<'_, PyAny>>,
        on: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
        r#loop: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<edit_py::PySelection> {
        edit_py::edges(&self.inner, sharper, on, along, r#loop)
    }

    #[pyo3(signature = (faces, amount, *, depth=None, material=None))]
    fn inset(
        &self,
        faces: &Bound<'_, PyAny>,
        amount: &Bound<'_, PyAny>,
        depth: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        edit_py::do_inset(&self.inner, faces, amount, depth, material)
    }

    #[pyo3(signature = (faces, distance, *, taper=None, steps=None, material=None))]
    fn extrude(
        &self,
        faces: &Bound<'_, PyAny>,
        distance: &Bound<'_, PyAny>,
        taper: Option<&Bound<'_, PyAny>>,
        steps: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        edit_py::do_extrude(&self.inner, faces, distance, taper, steps, material)
    }

    #[pyo3(signature = (edges, width, *, segments=None, profile=None, material=None))]
    fn bevel(
        &self,
        edges: &Bound<'_, PyAny>,
        width: &Bound<'_, PyAny>,
        segments: Option<&Bound<'_, PyAny>>,
        profile: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        edit_py::do_bevel(&self.inner, edges, width, segments, profile, material)
    }

    #[pyo3(signature = (edges, count=None))]
    fn loop_cut(&self, edges: &Bound<'_, PyAny>, count: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        edit_py::do_loop_cut(&self.inner, edges, count)
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (shape, *, on, at=None, depth=None, width=None, material=None))]
    fn knife(
        &self,
        shape: &Bound<'_, PyAny>,
        on: &Bound<'_, PyAny>,
        at: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
        width: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        edit_py::do_knife(&self.inner, shape, on, at, depth, width, material)
    }

    #[pyo3(signature = (thickness, *, material=None))]
    fn solidify(&self, thickness: &Bound<'_, PyAny>, material: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        edit_py::do_solidify(&self.inner, thickness, material)
    }

    /// Slice 11b: fill the inside of a hollow part up to a level.
    #[pyo3(signature = (level=None, *, height=None, material=None, color=None, meniscus=None, gap=None, name=None))]
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &self,
        level: Option<&Bound<'_, PyAny>>,
        height: Option<&Bound<'_, PyAny>>,
        material: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        meniscus: Option<&Bound<'_, PyAny>>,
        gap: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        findings_py::do_fill(&self.inner, level, height, material, color, meniscus, gap, name)
    }

    /// Slice 24: fur cards grown from this part's surface.
    #[pyo3(signature = (length, density, *, groom=None, color=None, tip=None, width=None, segments=None, patches=None, alpha=None, seed=None, name=None, only=None))]
    #[allow(clippy::too_many_arguments)]
    fn fur(
        &self,
        length: &Bound<'_, PyAny>,
        density: &Bound<'_, PyAny>,
        groom: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        tip: Option<&Bound<'_, PyAny>>,
        width: Option<&Bound<'_, PyAny>>,
        segments: Option<&Bound<'_, PyAny>>,
        patches: Option<&Bound<'_, PyAny>>,
        alpha: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        only: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPart> {
        cards_py::do_cards(
            &self.inner,
            meshwright_core::cards::CardKind::Fur,
            length, density, groom, color, tip, width, segments, patches, alpha, seed, name, only,
        )
    }

    /// Slice 24: long hair cards (a head of hair, a mane).
    #[pyo3(signature = (length, density, *, groom=None, color=None, tip=None, width=None, segments=None, patches=None, alpha=None, seed=None, name=None, only=None))]
    #[allow(clippy::too_many_arguments)]
    fn hair(
        &self,
        length: &Bound<'_, PyAny>,
        density: &Bound<'_, PyAny>,
        groom: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        tip: Option<&Bound<'_, PyAny>>,
        width: Option<&Bound<'_, PyAny>>,
        segments: Option<&Bound<'_, PyAny>>,
        patches: Option<&Bound<'_, PyAny>>,
        alpha: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        only: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPart> {
        cards_py::do_cards(
            &self.inner,
            meshwright_core::cards::CardKind::Hair,
            length, density, groom, color, tip, width, segments, patches, alpha, seed, name, only,
        )
    }

    /// Slice 24: feather cards in overlapping rows over this part's surface.
    #[pyo3(signature = (feather, density, *, groom=None, patches=None, alpha=None, seed=None, name=None, only=None))]
    #[allow(clippy::too_many_arguments)]
    fn feathers(
        &self,
        feather: &Bound<'_, PyAny>,
        density: &Bound<'_, PyAny>,
        groom: Option<&Bound<'_, PyAny>>,
        patches: Option<&Bound<'_, PyAny>>,
        alpha: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        only: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPart> {
        cards_py::do_feathers(&self.inner, feather, density, groom, patches, alpha, seed, name, only)
    }

    #[pyo3(signature = (mode=None, *, crease=None))]
    fn shade(&self, mode: Option<&Bound<'_, PyAny>>, crease: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let m = edit_py::shade_mode(mode, crease)?;
        Ok(Self { inner: meshwright_core::shade::part_with_shade(&self.inner, m) })
    }

    // Slice 22: deformers (bodies in deform_py.rs).
    #[pyo3(signature = (at, radius=None, depth=None, *, falloff=None, toward=None))]
    fn push(
        &self,
        at: &Bound<'_, PyAny>,
        radius: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
        falloff: Option<&Bound<'_, PyAny>>,
        toward: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let d = depth.ok_or_else(|| PyTypeError::new_err("push(): missing depth (metres to push in)"))?;
        deform_py::do_push_pull(self, at, radius, d, falloff, toward, false)
    }

    #[pyo3(signature = (at, radius=None, depth=None, *, falloff=None, toward=None))]
    fn pull(
        &self,
        at: &Bound<'_, PyAny>,
        radius: Option<&Bound<'_, PyAny>>,
        depth: Option<&Bound<'_, PyAny>>,
        falloff: Option<&Bound<'_, PyAny>>,
        toward: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let d = depth.ok_or_else(|| PyTypeError::new_err("pull(): missing depth (metres to pull out)"))?;
        deform_py::do_push_pull(self, at, radius, d, falloff, toward, true)
    }

    #[pyo3(signature = (amount, *, r#where=None, radius=None, falloff=None))]
    fn inflate(
        &self,
        amount: &Bound<'_, PyAny>,
        r#where: Option<&Bound<'_, PyAny>>,
        radius: Option<&Bound<'_, PyAny>>,
        falloff: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        deform_py::do_inflate(self, amount, r#where, radius, falloff)
    }

    #[pyo3(signature = (at, radius, amount, *, around=None, falloff=None))]
    fn pinch(
        &self,
        at: &Bound<'_, PyAny>,
        radius: &Bound<'_, PyAny>,
        amount: &Bound<'_, PyAny>,
        around: Option<&Bound<'_, PyAny>>,
        falloff: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        deform_py::do_pinch(self, at, radius, amount, around, falloff)
    }

    fn deform(&self, lattice: &Bound<'_, PyAny>) -> PyResult<Self> {
        deform_py::do_deform_part(self, lattice)
    }

    #[pyo3(signature = (target, *, offset=None))]
    fn wrap_onto(&self, target: &Bound<'_, PyAny>, offset: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        deform_py::do_wrap_onto(self, target, offset)
    }

    #[pyo3(signature = (high))]
    fn bake_from(&self, high: &Bound<'_, PyAny>) -> PyResult<Self> {
        let hi_part = if let Ok(p) = high.extract::<PyRef<'_, PyPart>>() {
            p.inner.clone()
        } else if let Ok(g) = high.extract::<PyRef<'_, PyGroup>>() {
            Part::merge(format!("{}_high", g.inner.name), g.inner.children.clone())
                .map_err(PyValueError::new_err)?
        } else {
            return Err(PyTypeError::new_err(format!(
                "high: got {} {}; expected a Part or Group",
                type_name(high),
                repr_short(high)
            )));
        };
        Ok(Self {
            inner: self.inner.bake_from(hi_part),
        })
    }

    #[pyo3(signature = (moves))]
    fn move_points(&self, moves: &Bound<'_, PyAny>) -> PyResult<Self> {
        let parsed = person_py::extract_point_moves(Some(moves), "moves")?;
        let inner = meshwright_core::person::move_part_points(&self.inner, &parsed)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (kind))]
    fn collide(&self, kind: &Bound<'_, PyAny>) -> PyResult<Self> {
        let k = game_py::extract_part_collision_kind(kind)?;
        Ok(Self {
            inner: self.inner.collide(k),
        })
    }

    #[pyo3(signature = (name, target=None, *, scale=None, anchor=None, at=None, radius=None))]
    fn morph(
        &self,
        py: Python<'_>,
        name: &Bound<'_, PyAny>,
        target: Option<&Bound<'_, PyAny>>,
        scale: Option<&Bound<'_, PyAny>>,
        anchor: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        radius: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let morph_name = extract_str("name", name)?;
        let has_target = target.is_some_and(|t| !t.is_none());
        let has_scale = scale.is_some_and(|s| !s.is_none());
        if has_target && has_scale {
            return Err(PyValueError::new_err(
                "morph: pass either target (a Part or callable) or scale=, not both",
            ));
        }
        if !has_target && !has_scale {
            return Err(PyValueError::new_err(
                "morph: expected either target (a Part or callable(part) -> Part) or scale=",
            ));
        }
        if let Some(sc_obj) = scale.filter(|s| !s.is_none()) {
            let sc = game_py::extract_morph_scale(sc_obj)?;
            let anc = game_py::extract_morph_anchor(anchor)?;
            let at_pt = extract_optional_point_like("at", at)?;
            let rad = extract_optional_positive_f64("radius", radius)?;
            let inner = self
                .inner
                .morph_with_scale_at(morph_name, sc, anc, at_pt, rad)
                .map_err(PyValueError::new_err)?;
            return Ok(Self { inner });
        }
        let tgt_obj = target.unwrap();
        let target_part = if let Ok(p) = tgt_obj.extract::<PyRef<'_, PyPart>>() {
            p.inner.clone()
        } else if tgt_obj.is_callable() {
            let base_py = Py::new(
                py,
                PyPart {
                    inner: self.inner.clone(),
                },
            )?;
            let res = tgt_obj.call1((base_py,))?;
            let p = res.extract::<PyRef<'_, PyPart>>().map_err(|_| {
                PyTypeError::new_err(format!(
                    "morph {morph_name:?}: callable returned {} {}; expected a meshwright.Part",
                    type_name(&res),
                    repr_short(&res)
                ))
            })?;
            p.inner.clone()
        } else {
            return Err(PyTypeError::new_err(format!(
                "morph {morph_name:?}: target got {} {}; expected a meshwright.Part or callable(part) -> Part",
                type_name(tgt_obj),
                repr_short(tgt_obj)
            )));
        };
        let inner = self
            .inner
            .morph_with_part(morph_name, target_part)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn _with_library_tag(&self, tag: u64) -> Self {
        Self {
            inner: self.inner.with_library_tag(tag),
        }
    }

    fn __repr__(&self) -> String {
        let (w, h, d) = self.inner.size();
        match &self.inner.name {
            Some(n) => format!(
                "Part(name={n:?}, size=({}, {}, {}), color={:?})",
                fmt_f64(w),
                fmt_f64(h),
                fmt_f64(d),
                self.inner.color.hex
            ),
            None => format!(
                "Part(name=None, size=({}, {}, {}), color={:?})",
                fmt_f64(w),
                fmt_f64(h),
                fmt_f64(d),
                self.inner.color.hex
            ),
        }
    }
}

/// An immutable named group of Parts, Groups, and/or Sockets.
#[pyclass(name = "Group", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyGroup {
    pub(crate) inner: Group,
}

#[pymethods]
impl PyGroup {
    /// Slice 28: scale every part, socket, joint and carried skeleton about `around`.
    #[pyo3(signature = (x, y=None, z=None, *, around=None))]
    fn scale(
        &self,
        x: &Bound<'_, PyAny>,
        y: Option<&Bound<'_, PyAny>>,
        z: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let (f, pivot) = duel_py::extract_scale_args(x, y, z, around)?;
        let inner = meshwright_core::part_scale::scale_group(&self.inner, f, pivot)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    #[getter]
    fn bounds(&self) -> (PyPoint, PyPoint) {
        let b = self.inner.bounds();
        (PyPoint::from_vec3(b.min), PyPoint::from_vec3(b.max))
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.size()
    }

    #[pyo3(signature = (anchor=None))]
    fn at(&self, anchor: Option<&Bound<'_, PyAny>>) -> PyResult<PyPoint> {
        if anchor.is_some_and(is_foot) {
            return Ok(PyPoint::from_vec3(foot_point(&[SceneNode::Group(self.inner.clone())])?));
        }
        let a = match anchor {
            None => Anchor::CENTER,
            Some(o) => extract_anchor("anchor", o)?,
        };
        Ok(PyPoint::from_vec3(self.inner.at(a)))
    }

    fn place(&self, anchor: &Bound<'_, PyAny>, at: &Bound<'_, PyAny>) -> PyResult<Self> {
        if is_foot(anchor) {
            // Slice 23c: the middle of the lowest corners goes to the point.
            let target = extract_point_like("at", at)?;
            let shift = target.sub(foot_point(&[SceneNode::Group(self.inner.clone())])?);
            let c = self.inner.at(Anchor::CENTER);
            return Ok(Self { inner: self.inner.place(Anchor::CENTER, c.add(shift)) });
        }
        let a = extract_anchor("anchor", anchor)?;
        let target = extract_point_like("at", at)?;
        Ok(Self {
            inner: self.inner.place(a, target),
        })
    }

    #[pyo3(name = "move", signature = (**kwargs))]
    fn move_by(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        Ok(Self {
            inner: self.inner.move_by(up, down, left, right, front, back),
        })
    }

    #[pyo3(signature = (degrees, about=None, around=None))]
    fn turn(
        &self,
        degrees: &Bound<'_, PyAny>,
        about: Option<&Bound<'_, PyAny>>,
        around: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let dir = extract_direction("about", about)?;
        let pivot = extract_optional_point_like("around", around)?;
        Ok(Self {
            inner: self.inner.turn(deg, dir, pivot),
        })
    }

    fn named(&self, name: &Bound<'_, PyAny>) -> PyResult<Self> {
        let n = extract_str("name", name)?;
        let inner = self.inner.named(n).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (at, about, *, max, min=None))]
    fn hinge(
        &self,
        at: &Bound<'_, PyAny>,
        about: &Bound<'_, PyAny>,
        max: &Bound<'_, PyAny>,
        min: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let pivot = extract_point_like("at", at)?;
        let dir = extract_required_direction("about", about)?;
        let max_v = extract_finite_f64("max", max)?;
        let min_v = extract_optional_finite_f64("min", min, 0.0)?;
        let inner = self
            .inner
            .hinge(pivot, dir, min_v, max_v)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (toward, *, max, min=None))]
    fn slider(
        &self,
        toward: &Bound<'_, PyAny>,
        max: &Bound<'_, PyAny>,
        min: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = extract_required_direction("toward", toward)?;
        let max_v = extract_finite_f64("max", max)?;
        let min_v = extract_optional_finite_f64("min", min, 0.0)?;
        let inner = self
            .inner
            .slider(dir, min_v, max_v)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (at, about))]
    fn spin(&self, at: &Bound<'_, PyAny>, about: &Bound<'_, PyAny>) -> PyResult<Self> {
        let pivot = extract_point_like("at", at)?;
        let dir = extract_required_direction("about", about)?;
        let inner = self.inner.spin(pivot, dir).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (crease=None))]
    fn smooth(&self, crease: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let deg = extract_optional_finite_f64("crease", crease, 40.0)?;
        let inner = self.inner.smooth(deg).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Slice 35: texture weight (`weight=2` for parts seen close, `0` for faces nobody sees) and
    /// `share=False` (never share texture space with equal copies).
    #[pyo3(signature = (*, weight=None, share=None))]
    fn texels(&self, weight: Option<&Bound<'_, PyAny>>, share: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: large_py::group_texels(&self.inner, weight, share)? })
    }

    /// Slice 35: an equal copy that shares texture space with this one.
    #[pyo3(signature = (name=None))]
    fn copy(&self, name: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self { inner: large_py::group_copy(&self.inner, name)? })
    }

    #[pyo3(signature = (degrees, *, along="front", toward="up", at=None))]
    fn bend(
        &self,
        degrees: &Bound<'_, PyAny>,
        along: &str,
        toward: &str,
        at: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let along_d = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let toward_d =
            Direction::parse_for_arg("toward", toward).map_err(PyValueError::new_err)?;
        let at_coord = extract_optional_bend_at(at, along_d, self.inner.bounds())?;
        let inner = self
            .inner
            .bend(deg, along_d, toward_d, at_coord)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (degrees, *, along="up"))]
    fn twist(&self, degrees: &Bound<'_, PyAny>, along: &str) -> PyResult<Self> {
        let deg = extract_finite_f64("degrees", degrees)?;
        let along_d = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let inner = self
            .inner
            .twist(deg, along_d)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (path, *, count=None, spacing=None, align=None, start=None, end=None, name=None, inset=None, on=None))]
    fn along(
        &self,
        path: &Bound<'_, PyAny>,
        count: Option<&Bound<'_, PyAny>>,
        spacing: Option<&Bound<'_, PyAny>>,
        align: Option<&Bound<'_, PyAny>>,
        start: Option<&Bound<'_, PyAny>>,
        end: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
        inset: Option<&Bound<'_, PyAny>>,
        on: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        // Slice 21: `rivet.along(box.edges(...), spacing=...)` places copies along edges.
        if let Some(g) = edit_py::along_dispatch(self.as_scene_node(), path, count, spacing, inset, on, name)? {
            return Ok(g);
        }
        let p = path.extract::<PyRef<'_, PyPath>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "path: got {} {}; expected a meshwright.Path",
                type_name(path),
                repr_short(path)
            ))
        })?;
        let count_opt = match count {
            None => None,
            Some(o) if o.is_none() => None,
            Some(o) => {
                if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                    return Err(PyTypeError::new_err(format!(
                        "count: got {} {}; expected an int >= 1",
                        type_name(o),
                        repr_short(o)
                    )));
                }
                let n: i64 = o.extract()?;
                if n < 1 {
                    return Err(PyValueError::new_err(format!(
                        "count: invalid value {n}; must be an integer >= 1"
                    )));
                }
                Some(n as usize)
            }
        };
        let spacing_opt = extract_optional_positive_f64("spacing", spacing)?;
        let align_b = extract_bool("align", align, true)?;
        let start_v = extract_optional_finite_f64("start", start, 0.0)?;
        let end_v = extract_optional_finite_f64("end", end, 1.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .along(&p.inner, count_opt, spacing_opt, align_b, start_v, end_v, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    #[pyo3(signature = (r#where="center"))]
    fn ridge_point(&self, r#where: &str) -> PyResult<PyPoint> {
        if !self.inner.is_roof() {
            return Err(PyTypeError::new_err(
                "ridge_point() is only supported on Groups created by roof()",
            ));
        }
        let pt = self
            .inner
            .ridge_point(r#where)
            .map_err(PyValueError::new_err)?;
        Ok(PyPoint::from_vec3(pt))
    }

    #[pyo3(signature = (across="left", *, at=None, name=None))]
    fn mirrored(
        &self,
        across: &str,
        at: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = Direction::parse_for_arg("across", across).map_err(PyValueError::new_err)?;
        let pt = match at {
            None => Vec3::ZERO,
            Some(o) if o.is_none() => Vec3::ZERO,
            Some(o) => extract_point_like("at", o)?,
        };
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .mirrored(dir, pt, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (count, *, toward, spacing, name=None))]
    fn repeat(
        &self,
        count: &Bound<'_, PyAny>,
        toward: &Bound<'_, PyAny>,
        spacing: &Bound<'_, PyAny>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected an int >= 1",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be an integer >= 1"
            )));
        }
        let dir = extract_required_direction("toward", toward)?;
        let sp = extract_finite_f64("spacing", spacing)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .repeat(n_i64 as usize, dir, sp, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    fn on(&self, bone: &Bound<'_, PyAny>) -> PyResult<Self> {
        let bone_name = extract_bone_name("bone", bone)?;
        let inner = self
            .inner
            .on_bone(bone_name)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (count, *, about="up", at=None, start=None, name=None))]
    fn around(
        &self,
        count: &Bound<'_, PyAny>,
        about: &str,
        at: Option<&Bound<'_, PyAny>>,
        start: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyGroup> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected an int >= 1",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be an integer >= 1"
            )));
        }
        let dir = Direction::parse_for_arg("about", about).map_err(PyValueError::new_err)?;
        let pt = match at {
            None => Vec3::ZERO,
            Some(o) if o.is_none() => Vec3::ZERO,
            Some(o) => extract_point_like("at", o)?,
        };
        let start_deg = extract_optional_finite_f64("start", start, 0.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .around(n_i64 as usize, dir, pt, start_deg, name_opt)
            .map_err(PyValueError::new_err)?;
        Ok(PyGroup { inner })
    }

    #[pyo3(signature = (amount, *, scale=None, seed=None, along=None, kind="smooth", detail=None))]
    fn displace(
        &self,
        amount: &Bound<'_, PyAny>,
        scale: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
        kind: &str,
        detail: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let amt = extract_finite_f64("amount", amount)?;
        let sc = match scale {
            None => 1.0,
            Some(o) => extract_positive_finite_f64("scale", o)?,
        };
        let seed_opt = extract_optional_seed(seed)?;
        let along_opt = extract_optional_direction("along", along)?;
        let kind_v = DisplaceKind::parse(kind).map_err(PyValueError::new_err)?;
        let detail_opt = match detail {
            None => None,
            Some(o) if o.is_none() => None,
            Some(o) => Some(extract_positive_finite_f64("detail", o)?),
        };
        let inner = self
            .inner
            .displace_with_kind(
                amt,
                sc,
                seed_opt,
                current_build_seed(),
                along_opt,
                kind_v,
                detail_opt,
            )
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (edge))]
    fn subdivide(&self, edge: &Bound<'_, PyAny>) -> PyResult<Self> {
        let edge_m = extract_positive_finite_f64("edge", edge)?;
        let inner = self
            .inner
            .subdivide(edge_m)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (start_color, end_color, *, along="up", start=None, end=None))]
    fn gradient(
        &self,
        start_color: &Bound<'_, PyAny>,
        end_color: &Bound<'_, PyAny>,
        along: &str,
        start: Option<&Bound<'_, PyAny>>,
        end: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let c0 = extract_color("start_color", start_color)?;
        let c1 = extract_color("end_color", end_color)?;
        let dir = Direction::parse_for_arg("along", along).map_err(PyValueError::new_err)?;
        let s0 = extract_optional_finite_f64("start", start, 0.0)?;
        let s1 = extract_optional_finite_f64("end", end, 1.0)?;
        let inner = self
            .inner
            .gradient(c0, c1, dir, s0, s1)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, facing="up", within=None, amount=None, soft=None, shell=None, grain=None, sheltered=true, kind=None, over_stain=false, seed=None))]
    #[allow(clippy::too_many_arguments)]
    fn cover(
        &self,
        color: &Bound<'_, PyAny>,
        facing: &str,
        within: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        soft: Option<&Bound<'_, PyAny>>,
        shell: Option<&Bound<'_, PyAny>>,
        grain: Option<&Bound<'_, PyAny>>,
        sheltered: bool,
        kind: Option<&Bound<'_, PyAny>>,
        over_stain: bool,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let dir = Direction::parse_for_arg("facing", facing).map_err(PyValueError::new_err)?;
        let w_deg = extract_optional_finite_f64("within", within, 35.0)?;
        let amt = extract_optional_finite_f64("amount", amount, 1.0)?;
        let sft = extract_optional_finite_f64("soft", soft, 0.0)?;
        let shl = extract_optional_finite_f64("shell", shell, 0.0)?;
        let grn = extract_optional_finite_f64("grain", grain, 0.2)?;
        let cover_kind = match kind {
            None => CoverKind::Plain,
            Some(o) if o.is_none() => CoverKind::Plain,
            Some(o) => {
                let s = extract_str("kind", o)?;
                CoverKind::parse(&s).map_err(PyValueError::new_err)?
            }
        };
        let seed_opt = extract_optional_seed(seed)?;
        let inner = group_cover_ex_full(
            &self.inner,
            col,
            dir,
            w_deg,
            amt,
            sft,
            shl,
            grn,
            sheltered,
            cover_kind,
            over_stain,
            seed_opt,
            current_build_seed(),
        )
        .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, from_ground=None, amount=None, *, seed=None))]
    fn stain(
        &self,
        color: &Bound<'_, PyAny>,
        from_ground: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let fg = extract_optional_finite_f64("from_ground", from_ground, 0.15)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.6)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = group_stain(&self.inner, col, fg, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (kind, *, scale=None, strength=None, accent=None, seed=None))]
    fn texture(
        &self,
        kind: &Bound<'_, PyAny>,
        scale: Option<&Bound<'_, PyAny>>,
        strength: Option<&Bound<'_, PyAny>>,
        accent: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let kind_str = extract_str("kind", kind)?;
        let kind_v = TextureKind::parse(&kind_str).map_err(PyValueError::new_err)?;
        let (sc, scale_explicit) = match scale {
            None => (1.0, false),
            Some(o) if o.is_none() => (1.0, false),
            Some(o) => (extract_positive_finite_f64("scale", o)?, true),
        };
        let str_v = extract_optional_finite_f64("strength", strength, 1.0)?;
        let acc = extract_optional_color("accent", accent)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .texture_with_scale_mode(
                kind_v,
                sc,
                scale_explicit,
                str_v,
                acc,
                seed_opt,
                current_build_seed(),
            )
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, below=None, fade=None, amount=None, seed=None))]
    fn grime(
        &self,
        color: &Bound<'_, PyAny>,
        below: Option<&Bound<'_, PyAny>>,
        fade: Option<&Bound<'_, PyAny>>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let below_v = extract_optional_finite_f64("below", below, 1.0)?;
        let fade_v = extract_optional_finite_f64("fade", fade, 0.4)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.6)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .grime(col, below_v, fade_v, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (color, *, amount=None, seed=None))]
    fn streaks(
        &self,
        color: &Bound<'_, PyAny>,
        amount: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let amt = extract_optional_finite_f64("amount", amount, 0.3)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .streaks(col, amt, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (face, uv=None))]
    fn face_point(
        &self,
        face: &Bound<'_, PyAny>,
        uv: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyPoint> {
        fit_py::group_face_point_py(&self.inner, face, uv)
    }

    /// Turn and move this group so it rests on `on`. `at` is a face name with `uv` across it, or a point
    /// from which a ray is cast along `along` (a direction word or vector) to the surface. `axis` is
    /// turned to the surface normal, the group moves out by its own extent plus `clearance` metres (a
    /// negative clearance sinks it in), then spins `spin` degrees about the normal.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (on, at=None, uv=None, *, along=None, axis=None, clearance=None, spin=None))]
    fn seat(
        &self,
        on: &Bound<'_, PyAny>,
        at: Option<&Bound<'_, PyAny>>,
        uv: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
        axis: Option<&Bound<'_, PyAny>>,
        clearance: Option<&Bound<'_, PyAny>>,
        spin: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::group_seat_py(&self.inner, on, at, uv, along, axis, clearance, spin)
    }

    #[pyo3(signature = (in_, *, inset=None, gap=None, at=None))]
    fn flush(
        &self,
        in_: &Bound<'_, PyAny>,
        inset: Option<&Bound<'_, PyAny>>,
        gap: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::group_flush_py(&self.inner, in_, inset, gap, at)
    }

    #[pyo3(signature = (amount=None, *, count=None, size=None, edges=None, corners=None, seed=None))]
    fn chip(
        &self,
        amount: Option<&Bound<'_, PyAny>>,
        count: Option<&Bound<'_, PyAny>>,
        size: Option<&Bound<'_, PyAny>>,
        edges: Option<&Bound<'_, PyAny>>,
        corners: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        fit_py::group_chip_py(&self.inner, amount, count, size, edges, corners, seed)
    }

    #[pyo3(signature = (material))]
    fn material(&self, material: &Bound<'_, PyAny>) -> PyResult<Self> {
        let mat = extract_required_material("material", material)?;
        if mat.layers.iter().any(|l| l.mask.has_region()) {
            return Err(PyValueError::new_err(
                "material: mask.region(...) belongs to one part; apply this material with part.material(...), not group.material(...)",
            ));
        }
        Ok(Self {
            inner: self.inner.apply_material(mat),
        })
    }

    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (image, *, on, at=None, size, rotate=None, layer=None, key=None))]
    fn decal(
        &self,
        image: &Bound<'_, PyAny>,
        on: &Bound<'_, PyAny>,
        at: Option<&Bound<'_, PyAny>>,
        size: &Bound<'_, PyAny>,
        rotate: Option<&Bound<'_, PyAny>>,
        layer: Option<&Bound<'_, PyAny>>,
        key: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let img = extract_required_image("image", image)?;
        let on_str = extract_str("on", on)?;
        let placement = DecalPlacement::parse(&on_str).map_err(PyValueError::new_err)?;
        let at_uv = extract_optional_decal_at(at)?;
        let aspect = img
            .data
            .as_ref()
            .map_or(1.0, |d| (d.height as f64) / (d.width.max(1) as f64));
        let size_wh = extract_decal_size(size, aspect)?;
        let rot_deg = extract_optional_finite_f64("rotate", rotate, 0.0)?;
        let layer_v = match extract_optional_str("layer", layer)? {
            Some(s) => DecalLayer::parse(&s).map_err(PyValueError::new_err)?,
            None => DecalLayer::Paint,
        };
        let key_opt = extract_optional_key_color(key)?;
        let inner = self
            .inner
            .apply_decal(img, placement, at_uv, size_wh, rot_deg, layer_v, key_opt)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    /// Slice 34: text written across the group in the engine's built-in font (a decal).
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (text, *, on=None, at=None, height=None, color=None, rotate=None, layer=None, weight=None, background=None))]
    fn text(
        &self,
        text: &Bound<'_, PyAny>,
        on: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
        height: Option<&Bound<'_, PyAny>>,
        color: Option<&Bound<'_, PyAny>>,
        rotate: Option<&Bound<'_, PyAny>>,
        layer: Option<&Bound<'_, PyAny>>,
        weight: Option<&Bound<'_, PyAny>>,
        background: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let inner = text_py::group_text(&self.inner, text, on, at, height, color, rotate, layer, weight, background)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (tag))]
    fn detail(&self, tag: &Bound<'_, PyAny>) -> PyResult<Self> {
        let s = extract_str("detail", tag)?;
        let dt = DetailTag::parse(&s).map_err(PyValueError::new_err)?;
        Ok(Self {
            inner: self.inner.with_detail_tag(dt),
        })
    }

    #[pyo3(signature = (width))]
    fn outline(&self, width: &Bound<'_, PyAny>) -> PyResult<Self> {
        let ov = extract_outline_override(width)?;
        Ok(Self {
            inner: self.inner.with_outline(ov),
        })
    }

    #[pyo3(signature = (color, strength=None))]
    fn glow(
        &self,
        color: &Bound<'_, PyAny>,
        strength: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let col = extract_color("color", color)?;
        let s = extract_optional_finite_f64("strength", strength, DEFAULT_GLOW_STRENGTH)?;
        let spec = GlowSpec::new(col, s).map_err(PyValueError::new_err)?;
        Ok(Self {
            inner: self.inner.with_glow(spec),
        })
    }

    #[pyo3(signature = (count, *, depth=None, seed=None))]
    fn facet(
        &self,
        count: &Bound<'_, PyAny>,
        depth: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        if count.is_instance_of::<PyBool>() || !count.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "count: got {} {}; expected a non-negative integer",
                type_name(count),
                repr_short(count)
            )));
        }
        let n_i64: i64 = count.extract()?;
        if n_i64 < 0 {
            return Err(PyValueError::new_err(format!(
                "count: invalid value {n_i64}; must be >= 0"
            )));
        }
        let depth_v = extract_optional_finite_f64("depth", depth, 0.15)?;
        let seed_opt = extract_optional_seed(seed)?;
        let inner = self
            .inner
            .facet(n_i64 as usize, depth_v, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (pieces, *, seed=None, gap=None, name=None))]
    fn split(
        &self,
        pieces: &Bound<'_, PyAny>,
        seed: Option<&Bound<'_, PyAny>>,
        gap: Option<&Bound<'_, PyAny>>,
        name: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        if pieces.is_instance_of::<PyBool>() || !pieces.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "pieces: got {} {}; expected a positive integer",
                type_name(pieces),
                repr_short(pieces)
            )));
        }
        let p_i64: i64 = pieces.extract()?;
        if p_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "pieces: invalid value {p_i64}; must be >= 1"
            )));
        }
        let seed_opt = extract_optional_seed(seed)?;
        let gap_v = extract_optional_finite_f64("gap", gap, 0.0)?;
        let name_opt = extract_optional_str("name", name)?;
        let inner = self
            .inner
            .split(p_i64 as usize, seed_opt, gap_v, name_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (triangles))]
    fn reduce(&self, triangles: &Bound<'_, PyAny>) -> PyResult<Self> {
        if triangles.is_instance_of::<PyBool>() || !triangles.is_instance_of::<PyInt>() {
            return Err(PyTypeError::new_err(format!(
                "triangles: got {} {}; expected a positive integer",
                type_name(triangles),
                repr_short(triangles)
            )));
        }
        let t_i64: i64 = triangles.extract()?;
        if t_i64 < 1 {
            return Err(PyValueError::new_err(format!(
                "triangles: invalid value {t_i64}; must be a positive integer"
            )));
        }
        let inner = self
            .inner
            .reduce(t_i64 as usize)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (levels=None, *, crease=None, crease_deg=None))]
    fn subdivide_smooth(
        &self,
        levels: Option<&Bound<'_, PyAny>>,
        crease: Option<&Bound<'_, PyAny>>,
        crease_deg: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let lv = organic_py::extract_positive_usize("levels", levels, 2)?;
        let rules = organic_py::extract_crease_rules(crease)?;
        let cdeg = extract_optional_finite_f64("crease_deg", crease_deg, 45.0)?;
        let inner = meshwright_core::subdiv::subdivide_smooth_group(&self.inner, lv, &rules, cdeg)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (target=None, *, quads=None, feature_deg=None))]
    fn remesh(
        &self,
        target: Option<&Bound<'_, PyAny>>,
        quads: Option<&Bound<'_, PyAny>>,
        feature_deg: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let tgt = organic_py::extract_positive_usize("target", target, 1200)?;
        let q = extract_bool("quads", quads, true)?;
        let fdeg = extract_optional_finite_f64("feature_deg", feature_deg, 38.0)?;
        let inner = meshwright_core::remesh::remesh_group(&self.inner, tgt, q, fdeg)
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    // Slice 21: shading for every part of the group.
    #[pyo3(signature = (mode=None, *, crease=None))]
    fn shade(&self, mode: Option<&Bound<'_, PyAny>>, crease: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let m = edit_py::shade_mode(mode, crease)?;
        Ok(Self { inner: meshwright_core::shade::group_with_shade(&self.inner, m) })
    }

    // Slice 22: a lattice deform of every part, socket and pivot in the group.
    fn deform(&self, lattice: &Bound<'_, PyAny>) -> PyResult<Self> {
        deform_py::do_deform_group(self, lattice)
    }

    #[pyo3(signature = (kind))]
    fn collide(&self, kind: &Bound<'_, PyAny>) -> PyResult<Self> {
        let k = game_py::extract_part_collision_kind(kind)?;
        Ok(Self {
            inner: self.inner.collide(k),
        })
    }

    fn _with_library_tag(&self, tag: u64) -> Self {
        Self {
            inner: self.inner.with_library_tag(tag),
        }
    }

    #[getter]
    fn parts(&self) -> Vec<PyPart> {
        self.inner
            .parts()
            .into_iter()
            .map(|p| PyPart { inner: p })
            .collect()
    }

    #[pyo3(signature = (name))]
    fn part(&self, name: &Bound<'_, PyAny>) -> PyResult<PyPart> {
        let s = extract_str("name", name)?;
        let inner = self.inner.part(&s).map_err(PyValueError::new_err)?;
        Ok(PyPart { inner })
    }

    #[pyo3(signature = (name, replacement))]
    fn replace(&self, name: &Bound<'_, PyAny>, replacement: &Bound<'_, PyAny>) -> PyResult<Self> {
        let s = extract_str("name", name)?;
        let node = if let Ok(p) = replacement.extract::<PyRef<'_, PyPart>>() {
            SceneNode::Part(p.inner.clone())
        } else if let Ok(g) = replacement.extract::<PyRef<'_, PyGroup>>() {
            SceneNode::Group(g.inner.clone())
        } else if let Ok(so) = replacement.extract::<PyRef<'_, PySocket>>() {
            SceneNode::Socket(so.inner.clone())
        } else {
            return Err(PyTypeError::new_err(format!(
                "replacement: got {} {}; expected a Part, Group, or Socket",
                type_name(replacement),
                repr_short(replacement)
            )));
        };
        let inner = self.inner.replace(&s, node).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (*names))]
    fn without(&self, names: &Bound<'_, PyTuple>) -> PyResult<Self> {
        let mut drop_names = Vec::with_capacity(names.len());
        for (i, item) in names.iter().enumerate() {
            drop_names.push(extract_str(&format!("names[{i}]"), &item)?);
        }
        let inner = self.inner.without(&drop_names).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    fn __repr__(&self) -> String {
        format!(
            "Group(name={:?}, children={})",
            self.inner.name,
            self.inner.children.len()
        )
    }
}

/// An immutable rectangular opening specification for `wall()` and `boards()`.
#[pyclass(name = "Opening", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyOpening {
    inner: Opening,
}

#[pymethods]
impl PyOpening {
    #[getter]
    fn at(&self) -> f64 {
        self.inner.at
    }

    #[getter]
    fn width(&self) -> f64 {
        self.inner.width
    }

    #[getter]
    fn height(&self) -> f64 {
        self.inner.height
    }

    #[getter]
    fn sill(&self) -> f64 {
        self.inner.sill
    }

    #[getter]
    fn top(&self) -> &'static str {
        self.inner.top.as_str()
    }

    #[getter]
    fn rise(&self) -> Option<f64> {
        self.inner.rise
    }

    #[getter]
    fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }

    fn __repr__(&self) -> String {
        format!(
            "Opening(at={}, width={}, height={}, sill={}, name={:?})",
            fmt_f64(self.inner.at),
            fmt_f64(self.inner.width),
            fmt_f64(self.inner.height),
            fmt_f64(self.inner.sill),
            self.inner.name
        )
    }
}

/// A validated asset ready to check, render, and export.
#[pyclass(name = "Asset", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyAsset {
    inner: Asset,
    /// Slice 38b: the library entry this asset was built from (`lib.asset(...).build`).
    pub(crate) library: Option<String>,
}

#[pymethods]
impl PyAsset {
    #[getter]
    fn name(&self) -> String {
        self.inner.name.clone()
    }

    /// Slice 29c: the holes `part.drill` made, as JSON (the records of `report["holes"]`), for
    /// the print step's compensation and measurement.
    fn _drilled_holes(&self) -> String {
        meshwright_core::cuts::hole_reports_json(&self.inner)
    }

    #[getter]
    fn budget(&self) -> Option<usize> {
        self.inner.budget
    }

    #[getter]
    fn cutaway(&self) -> Option<f64> {
        self.inner.cutaway
    }

    #[getter]
    fn detail(&self) -> Option<&'static str> {
        self.inner.detail.map(DetailLevel::as_str)
    }

    #[getter]
    fn shading(&self) -> &'static str {
        self.inner.shading.as_str()
    }

    #[getter]
    fn parts(&self) -> Vec<PyPart> {
        self.inner
            .parts
            .iter()
            .cloned()
            .map(|inner| PyPart { inner })
            .collect()
    }

    #[getter]
    fn triangles(&self) -> usize {
        self.inner.triangles
    }

    fn __repr__(&self) -> String {
        format!(
            "Asset(name={:?}, parts={}, triangles={}, budget={:?})",
            self.inner.name,
            self.inner.parts.len(),
            self.inner.triangles,
            self.inner.budget
        )
    }
}

#[pyclass(name = "Deposit", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyDeposit {
    pub(crate) inner: DepositSpec,
}

#[pymethods]
impl PyDeposit {
    #[getter]
    fn target(&self) -> String {
        self.inner.target.label().to_string()
    }

    #[getter]
    fn coating(&self) -> &'static str {
        self.inner.coating.as_str()
    }

    #[getter]
    fn radius(&self) -> f64 {
        self.inner.radius
    }

    #[getter]
    fn amount(&self) -> f64 {
        self.inner.amount
    }

    #[getter]
    fn above(&self) -> f64 {
        self.inner.above
    }

    fn __repr__(&self) -> String {
        format!(
            "Deposit(target={:?}, coating={:?}, radius={}, amount={}, above={})",
            self.inner.target.label(),
            self.inner.coating.as_str(),
            fmt_f64(self.inner.radius),
            fmt_f64(self.inner.amount),
            fmt_f64(self.inner.above),
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyDeposit>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Deposit only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Deposit only supports == and !=")),
            }
        }
    }
}

#[pyfunction(signature = (target, coating, *, radius, amount=None, above=None))]
fn near(
    target: &Bound<'_, PyAny>,
    coating: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    amount: Option<&Bound<'_, PyAny>>,
    above: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyDeposit> {
    let dep_target = if let Ok(p) = target.extract::<PyRef<'_, PyPart>>() {
        DepositTarget::from_part(&p.inner)
    } else if let Ok(g) = target.extract::<PyRef<'_, PyGroup>>() {
        DepositTarget::from_group(&g.inner)
    } else if let Ok(s) = target.extract::<PyRef<'_, PySocket>>() {
        DepositTarget::from_socket(&s.inner)
    } else {
        return Err(PyTypeError::new_err(format!(
            "target: got {} {}; expected a Part, Group, or Socket",
            type_name(target),
            repr_short(target)
        )));
    };
    let coat_str = extract_str("coating", coating)?;
    let coat_v = CoatingKind::parse(&coat_str).map_err(PyValueError::new_err)?;
    let radius_v = extract_positive_finite_f64("radius", radius)?;
    let amount_v = extract_optional_finite_f64("amount", amount, 1.0)?;
    let above_v = extract_optional_finite_f64("above", above, 0.0)?;
    let inner = DepositSpec::new(dep_target, coat_v, radius_v, amount_v, above_v)
        .map_err(PyValueError::new_err)?;
    Ok(PyDeposit { inner })
}

fn extract_optional_deposits(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<DepositSpec>> {
    let Some(o) = obj else {
        return Ok(Vec::new());
    };
    if o.is_none() {
        return Ok(Vec::new());
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = o.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "deposits: got {} {}; expected a list or tuple of Deposit objects (from mw.near(...))",
            type_name(o),
            repr_short(o)
        )));
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if let Ok(d) = item.extract::<PyRef<'_, PyDeposit>>() {
            out.push(d.inner.clone());
        } else {
            return Err(PyTypeError::new_err(format!(
                "deposits[{i}]: got {} {}; expected meshwright.Deposit (from mw.near(...))",
                type_name(item),
                repr_short(item)
            )));
        }
    }
    Ok(out)
}

#[pyclass(name = "Cutout", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyCutout {
    pub(crate) inner: CutoutPattern,
}

#[pymethods]
impl PyCutout {
    #[getter]
    fn kind(&self) -> &'static str {
        self.inner.kind_str()
    }

    fn __repr__(&self) -> String {
        match &self.inner {
            CutoutPattern::Custom {
                points,
                invert,
                tile,
            } => format!(
                "Cutout(kind='custom', points={}, invert={}, tile={})",
                points.len(),
                if *invert { "True" } else { "False" },
                if *tile { "True" } else { "False" }
            ),
            other => format!("Cutout(kind={:?})", other.kind_str()),
        }
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyCutout>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Cutout only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Cutout only supports == and !=")),
            }
        }
    }
}

#[pyclass(name = "Image", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyImage {
    pub(crate) inner: ImageSpec,
}

#[pymethods]
impl PyImage {
    #[getter]
    fn name(&self) -> &str {
        &self.inner.name
    }

    #[getter]
    fn size(&self) -> f64 {
        self.inner.size_m
    }

    #[getter]
    fn kind(&self) -> Option<&'static str> {
        self.inner.kind.map(ImageKind::as_str)
    }

    #[getter]
    fn metal(&self) -> Option<f64> {
        self.inner.metal
    }

    #[getter]
    fn roughness(&self) -> Option<f64> {
        self.inner.roughness
    }

    #[getter]
    fn relief(&self) -> f64 {
        self.inner.relief
    }

    #[getter]
    fn delight(&self) -> bool {
        self.inner.delight
    }

    #[getter]
    fn tile(&self) -> &'static str {
        self.inner.tile.as_str()
    }

    #[getter]
    fn rotate(&self) -> f64 {
        self.inner.rotate_deg
    }

    #[getter]
    fn width(&self) -> u32 {
        self.inner.data.as_ref().map_or(0, |d| d.width)
    }

    #[getter]
    fn height(&self) -> u32 {
        self.inner.data.as_ref().map_or(0, |d| d.height)
    }

    #[getter]
    fn sha256(&self) -> String {
        self.inner
            .data
            .as_ref()
            .map_or_else(String::new, |d| d.sha256.clone())
    }

    #[getter]
    fn source(&self) -> String {
        self.inner
            .data
            .as_ref()
            .map_or_else(String::new, |d| d.source.clone())
    }

    fn __repr__(&self) -> String {
        format!(
            "Image(name={:?}, size={}, kind={:?}, tile={:?}, delight={})",
            self.inner.name,
            fmt_f64(self.inner.size_m),
            self.inner.kind.map(ImageKind::as_str),
            self.inner.tile.as_str(),
            if self.inner.delight { "True" } else { "False" }
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyImage>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Image only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Image only supports == and !=")),
            }
        }
    }
}

fn extract_required_image(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<ImageSpec> {
    if let Ok(im) = obj.extract::<PyRef<'_, PyImage>>() {
        return Ok(im.inner.clone());
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected meshwright.Image (from mw.image(...))",
        type_name(obj),
        repr_short(obj)
    )))
}

fn extract_optional_decal_at(obj: Option<&Bound<'_, PyAny>>) -> PyResult<[f64; 2]> {
    let Some(o) = obj else {
        return Ok([0.0, 0.0]);
    };
    if o.is_none() {
        return Ok([0.0, 0.0]);
    }
    let items: Vec<Bound<'_, PyAny>> = o.try_iter()?.collect::<PyResult<_>>()?;
    if items.len() != 2 {
        return Err(PyValueError::new_err(format!(
            "at: expected a 2-tuple (u, v) in metres, got {} items",
            items.len()
        )));
    }
    Ok([
        extract_finite_f64("at[0]", &items[0])?,
        extract_finite_f64("at[1]", &items[1])?,
    ])
}

fn extract_decal_size(obj: &Bound<'_, PyAny>, aspect: f64) -> PyResult<[f64; 2]> {
    if !obj.is_instance_of::<PyBool>() {
        if let Ok(v) = obj.extract::<f64>() {
            if !v.is_finite() || v <= 0.0 {
                return Err(PyValueError::new_err(format!(
                    "size: invalid value {v}; must be a finite number > 0"
                )));
            }
            return Ok([v, (v * aspect).max(1e-6)]);
        }
    }
    if let Ok(iter) = obj.try_iter() {
        let items: Vec<Bound<'_, PyAny>> = iter.collect::<PyResult<_>>()?;
        if items.len() == 2 {
            let w = extract_positive_finite_f64("size[0]", &items[0])?;
            let h = extract_positive_finite_f64("size[1]", &items[1])?;
            return Ok([w, h]);
        }
    }
    Err(PyTypeError::new_err(format!(
        "size: got {} {}; expected a positive number or (width, height) tuple in metres",
        type_name(obj),
        repr_short(obj)
    )))
}

fn extract_optional_key_color(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Color>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(c) = o.extract::<PyRef<'_, PyColor>>() {
        return Ok(Some(c.inner.clone()));
    }
    if let Ok(s) = o.downcast::<PyString>() {
        let col = parse_key_color(s.to_str()?).map_err(PyValueError::new_err)?;
        return Ok(Some(col));
    }
    Err(PyTypeError::new_err(format!(
        "key: got {} {}; expected a colour name ('white', 'black'), hex string, mw.Color, or None",
        type_name(o),
        repr_short(o)
    )))
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (name, bytes, use_kind, default_size_m, source, *, size=None, kind=None, metal=None, roughness=None, relief=None, delight=None, tile=None, rotate=None, cached_sha256=None, cached_analysis_json=None))]
fn _image_from_bytes(
    name: &str,
    bytes: &[u8],
    use_kind: &str,
    default_size_m: f64,
    source: &str,
    size: Option<&Bound<'_, PyAny>>,
    kind: Option<&Bound<'_, PyAny>>,
    metal: Option<&Bound<'_, PyAny>>,
    roughness: Option<&Bound<'_, PyAny>>,
    relief: Option<&Bound<'_, PyAny>>,
    delight: Option<&Bound<'_, PyAny>>,
    tile: Option<&Bound<'_, PyAny>>,
    rotate: Option<&Bound<'_, PyAny>>,
    cached_sha256: Option<String>,
    cached_analysis_json: Option<String>,
) -> PyResult<PyImage> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    static IMAGE_DATA_CACHE: OnceLock<Mutex<HashMap<(String, String, String, i64, String), Arc<ImageData>>>> =
        OnceLock::new();

    let sha = sha256_hex(bytes);
    let cache_key = (
        name.to_string(),
        sha,
        use_kind.to_string(),
        (default_size_m * 10000.0).round() as i64,
        source.to_string(),
    );
    let cache = IMAGE_DATA_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let data = if let Some(hit) = cache.lock().ok().and_then(|g| g.get(&cache_key).cloned()) {
        hit
    } else {
        let loaded = Arc::new(
            ImageData::from_bytes_with_meta(
                name.to_string(),
                bytes,
                use_kind.to_string(),
                default_size_m,
                source.to_string(),
                cached_sha256.as_deref(),
                cached_analysis_json.as_deref(),
            )
            .map_err(PyValueError::new_err)?,
        );
        if let Ok(mut g) = cache.lock() {
            if g.len() >= 32 {
                g.clear();
            }
            g.insert(cache_key, Arc::clone(&loaded));
        }
        loaded
    };

    let size_opt = extract_optional_positive_f64("size", size)?;
    let kind_opt = match extract_optional_str("kind", kind)? {
        Some(s) => Some(ImageKind::parse(&s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let metal_opt = match metal {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("metal", o)?),
    };
    let rough_opt = match roughness {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("roughness", o)?),
    };
    let relief_v = extract_optional_finite_f64("relief", relief, 0.5)?;
    let delight_v = extract_bool("delight", delight, true)?;
    let tile_v = match extract_optional_str("tile", tile)? {
        Some(s) => ImageTileMode::parse(&s).map_err(PyValueError::new_err)?,
        None => ImageTileMode::Auto,
    };
    let rot_v = extract_optional_finite_f64("rotate", rotate, 0.0)?;

    let inner = ImageSpec::new(
        data, size_opt, kind_opt, metal_opt, rough_opt, relief_v, delight_v, tile_v, rot_v,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyImage { inner })
}

#[pyfunction(signature = (name, bytes, use_kind, size_m, source, *, max_kb=None))]
fn _analyze_import_image<'py>(
    py: Python<'py>,
    name: &str,
    bytes: &[u8],
    use_kind: &str,
    size_m: f64,
    source: &str,
    max_kb: Option<u32>,
) -> PyResult<Bound<'py, PyDict>> {
    let final_bytes: Vec<u8> = if let Some(kb) = max_kb {
        if kb == 0 {
            return Err(PyValueError::new_err("max_kb: must be > 0"));
        }
        fit_image_bytes_to_max_bytes(bytes, (kb as usize) * 1024).map_err(PyValueError::new_err)?
    } else {
        bytes.to_vec()
    };
    let (json_str, check_jpg) =
        analyze_and_render_check_image_json(name, &final_bytes, use_kind, size_m, source)
            .map_err(PyValueError::new_err)?;
    let out = PyDict::new(py);
    out.set_item("json", json_str)?;
    out.set_item("check_jpg", PyBytes::new(py, &check_jpg))?;
    out.set_item("image_bytes", PyBytes::new(py, &final_bytes))?;
    Ok(out)
}

#[pyclass(name = "Material", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyMaterial {
    pub(crate) inner: MaterialSpec,
}

#[pymethods]
impl PyMaterial {
    #[getter]
    fn base(&self) -> String {
        if let Some(ref img) = self.inner.image_base {
            img.name.clone()
        } else {
            self.inner.base_name().to_string()
        }
    }

    /// The parametric base (`mw.base(...)` or a named base such as "chrome"), or None.
    #[getter]
    fn parametric(&self) -> Option<materials_py::PyBase> {
        // The named base `skin` is drawn by its family and carries no recipe: give the named one.
        match &self.inner.principled {
            Some(p) => Some(materials_py::PyBase { inner: (**p).clone() }),
            None if self.inner.base == BaseMaterial::Skin && self.inner.image_base.is_none() => {
                meshwright_core::principled::named_base("skin").map(|inner| materials_py::PyBase { inner })
            }
            None => None,
        }
    }

    #[getter]
    fn layers(&self) -> Vec<materials_py::PyLayer> {
        self.inner.layers.iter().map(|l| materials_py::PyLayer { inner: l.clone() }).collect()
    }

    #[getter]
    fn tint(&self) -> Option<PyColor> {
        self.inner.tint.clone().map(|c| PyColor { inner: c })
    }

    #[getter]
    fn coating(&self) -> Option<&'static str> {
        self.inner.coating.map(|c| c.as_str())
    }

    #[getter]
    fn coating_tint(&self) -> Option<PyColor> {
        self.inner.coating_tint.clone().map(|c| PyColor { inner: c })
    }

    #[getter]
    fn wear(&self) -> f64 {
        self.inner.wear
    }

    #[getter]
    fn grime(&self) -> f64 {
        self.inner.grime
    }

    #[getter]
    fn scale(&self) -> f64 {
        self.inner.scale
    }

    #[getter]
    fn seed(&self) -> i64 {
        self.inner.seed
    }

    #[getter]
    fn glow(&self) -> Option<PyColor> {
        self.inner.glow.as_ref().map(|g| PyColor {
            inner: g.color.clone(),
        })
    }

    #[getter]
    fn glow_strength(&self) -> f64 {
        self.inner.glow.as_ref().map_or(0.0, |g| g.strength)
    }

    #[getter]
    fn mortar(&self) -> bool {
        self.inner.mortar
    }

    #[getter]
    fn deposits(&self) -> Vec<PyDeposit> {
        self.inner
            .deposits
            .iter()
            .cloned()
            .map(|inner| PyDeposit { inner })
            .collect()
    }

    #[getter]
    fn clarity(&self) -> Option<f64> {
        self.inner.clarity
    }

    #[getter]
    fn cutout(&self) -> Option<&'static str> {
        self.inner.cutout.as_ref().map(CutoutPattern::kind_str)
    }

    fn __repr__(&self) -> String {
        format!(
            "Material(base={:?}, tint={:?}, coating={:?}, wear={}, grime={}, scale={}, clarity={:?}, cutout={:?})",
            self.inner.base.as_str(),
            self.inner.tint.as_ref().map(|c| c.hex.as_str()),
            self.inner.coating.map(|c| c.as_str()),
            fmt_f64(self.inner.wear),
            fmt_f64(self.inner.grime),
            fmt_f64(self.inner.scale),
            self.inner.clarity,
            self.inner.cutout.as_ref().map(CutoutPattern::kind_str)
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyMaterial>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Material only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Material only supports == and !=")),
            }
        }
    }
}

#[pyclass(name = "Painted", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyPainted {
    pub(crate) inner: PaintedConfig,
}

#[pymethods]
impl PyPainted {
    #[getter]
    fn light(&self) -> &str {
        &self.inner.light
    }

    #[getter]
    fn warmth(&self) -> f64 {
        self.inner.warmth
    }

    #[getter]
    fn edges(&self) -> f64 {
        self.inner.edges
    }

    #[getter]
    fn strokes(&self) -> f64 {
        self.inner.strokes
    }

    #[getter]
    fn lit(&self) -> bool {
        self.inner.lit
    }

    fn __repr__(&self) -> String {
        format!(
            "Painted(light={:?}, warmth={}, edges={}, strokes={}, lit={})",
            self.inner.light,
            fmt_f64(self.inner.warmth),
            fmt_f64(self.inner.edges),
            fmt_f64(self.inner.strokes),
            if self.inner.lit { "True" } else { "False" }
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyPainted>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Painted only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Painted only supports == and !=")),
            }
        }
    }
}

#[pyfunction(signature = (*, light=None, warmth=None, edges=None, strokes=None, lit=false))]
fn painted(
    light: Option<&Bound<'_, PyAny>>,
    warmth: Option<&Bound<'_, PyAny>>,
    edges: Option<&Bound<'_, PyAny>>,
    strokes: Option<&Bound<'_, PyAny>>,
    lit: bool,
) -> PyResult<PyPainted> {
    let light_str = match extract_optional_str("light", light)? {
        Some(s) => s,
        None => "up left front".to_string(),
    };
    let warmth_v = extract_optional_finite_f64("warmth", warmth, 0.5)?;
    let edges_v = extract_optional_finite_f64("edges", edges, 0.6)?;
    let strokes_v = extract_optional_finite_f64("strokes", strokes, 0.5)?;
    let inner = PaintedConfig::new(&light_str, warmth_v, edges_v, strokes_v, lit)
        .map_err(PyValueError::new_err)?;
    Ok(PyPainted { inner })
}

pub(crate) fn extract_required_material(
    arg_name: &str,
    obj: &Bound<'_, PyAny>,
) -> PyResult<MaterialSpec> {
    if let Ok(m) = obj.extract::<PyRef<'_, PyMaterial>>() {
        return Ok(m.inner.clone());
    }
    if let Ok(b) = obj.extract::<PyRef<'_, materials_py::PyBase>>() {
        return materials_py::material_from_base(&b);
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected meshwright.Material (from mw.material(...))",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn extract_optional_material(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<MaterialSpec>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_required_material(arg_name, o)?)),
    }
}

pub(crate) fn extract_color_and_material(
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<(Color, Option<MaterialSpec>)> {
    let mat_opt = extract_optional_material("material", material)?;
    let col_opt = match color {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_color("color", o)?),
    };
    match (col_opt, mat_opt) {
        (Some(c), m) => Ok((c, m)),
        (None, Some(m)) => Ok((m.preview_color(), Some(m))),
        // Slice 34: a shape may be made without a colour when another call gives it one (the form
        // passed to `mw.stuffed(..., material=)`); `mw.asset` refuses a part still without one.
        (None, None) => Ok((findings34_py::unset_color(), None)),
    }
}

pub(crate) fn extract_colors_and_material(
    arg_name: &str,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<(Vec<Color>, Option<MaterialSpec>)> {
    let mat_opt = extract_optional_material("material", material)?;
    let cols_opt = match color {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_color_or_list(arg_name, o)?),
    };
    match (cols_opt, mat_opt) {
        (Some(cs), m) => Ok((cs, m)),
        (None, Some(m)) => Ok((vec![m.preview_color()], Some(m))),
        // Slice 34: as in `extract_color_and_material` (cylinder, lathe).
        (None, None) if arg_name == "color" => Ok((vec![findings34_py::unset_color()], None)),
        (None, None) => Err(PyValueError::new_err(format!(
            "{arg_name}: either {arg_name}= or material= must be provided"
        ))),
    }
}

fn extract_optional_cutout(
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<CutoutPattern>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(c) = o.extract::<PyRef<'_, PyCutout>>() {
        return Ok(Some(c.inner.clone()));
    }
    if let Ok(s) = o.downcast::<PyString>() {
        let pat = CutoutPattern::parse(s.to_str()?).map_err(PyValueError::new_err)?;
        return Ok(Some(pat));
    }
    Err(PyTypeError::new_err(format!(
        "cutout: got {} {}; expected 'holes', 'slots', 'grille', 'lattice', or mw.cutout_from(outline_points)",
        type_name(o),
        repr_short(o)
    )))
}

#[pyfunction(signature = (outline_points, *, invert=None, tile=None))]
fn cutout_from(
    outline_points: &Bound<'_, PyAny>,
    invert: Option<&Bound<'_, PyAny>>,
    tile: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyCutout> {
    let pts = extract_2d_pairs("outline_points", "(u, v)", outline_points)?;
    let inv_b = extract_bool("invert", invert, false)?;
    let tile_b = extract_bool("tile", tile, false)?;
    let inner = CutoutPattern::from_outline(&pts, inv_b, tile_b).map_err(PyValueError::new_err)?;
    Ok(PyCutout { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (base, *, tint=None, coating=None, coating_tint=None, wear=None, grime=None, scale=None, clarity=None, cutout=None, seed=None, glow=None, glow_strength=None, mortar=None, deposits=None, name=None))]
fn material(
    base: &Bound<'_, PyAny>,
    tint: Option<&Bound<'_, PyAny>>,
    coating: Option<&Bound<'_, PyAny>>,
    coating_tint: Option<&Bound<'_, PyAny>>,
    wear: Option<&Bound<'_, PyAny>>,
    grime: Option<&Bound<'_, PyAny>>,
    scale: Option<&Bound<'_, PyAny>>,
    clarity: Option<&Bound<'_, PyAny>>,
    cutout: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    glow: Option<&Bound<'_, PyAny>>,
    glow_strength: Option<&Bound<'_, PyAny>>,
    mortar: Option<&Bound<'_, PyAny>>,
    deposits: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyMaterial> {
    // Slice 32: a parametric base (mw.base(...)) or a named base from principled.rs.
    let mut principled_opt: Option<meshwright_core::principled::BaseParams> = None;
    let (base_v, image_base_opt) = if let Ok(img) = base.extract::<PyRef<'_, PyImage>>() {
        (img.inner.fallback_base_material(), Some(img.inner.clone()))
    } else if let Ok(b) = base.extract::<PyRef<'_, materials_py::PyBase>>() {
        principled_opt = Some(b.inner.clone());
        (BaseMaterial::Plaster, None)
    } else {
        let base_str = extract_str("base", base)?;
        match BaseMaterial::parse(&base_str) {
            Ok(b) => (b, None),
            Err(e) => match meshwright_core::principled::named_base(&base_str) {
                Some(p) => {
                    principled_opt = Some(p);
                    (BaseMaterial::Plaster, None)
                }
                None => {
                    // Slice 39c: testers passed a hex colour first (`mw.material("#35e0ff")`).
                    let t = base_str.trim();
                    let hex = t.trim_start_matches('#');
                    let colour = (t.starts_with('#') || hex.len() == 6)
                        && matches!(hex.len(), 3 | 6 | 8)
                        && hex.chars().all(|c| c.is_ascii_hexdigit());
                    let hint = if colour {
                        format!(
                            ". {t:?} is a colour, but the first argument names what the surface is made of: \
                             write mw.material(\"<base>\", tint=\"{t}\"), e.g. mw.material(\"plastic_matte\", \
                             tint=\"{t}\")"
                        )
                    } else {
                        String::new()
                    };
                    return Err(PyValueError::new_err(format!(
                        "{e}; or a named base: {}{hint}",
                        meshwright_core::principled::NAMED_BASES.join(", ")
                    )));
                }
            },
        }
    };
    let tint_opt = extract_optional_color("tint", tint)?;
    let coating_opt = match extract_optional_str("coating", coating)? {
        Some(s) => Some(CoatingKind::parse(&s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let ct_opt = extract_optional_color("coating_tint", coating_tint)?;
    let wear_v = extract_optional_finite_f64("wear", wear, 0.0)?;
    let grime_v = extract_optional_finite_f64("grime", grime, 0.0)?;
    let scale_v = extract_optional_finite_f64("scale", scale, 1.0)?;
    let clarity_opt = match clarity {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("clarity", o)?),
    };
    let cutout_opt = extract_optional_cutout(cutout)?;
    let seed_v = extract_optional_seed(seed)?.unwrap_or_else(current_build_seed);
    let glow_opt = match extract_optional_color("glow", glow)? {
        Some(c) => {
            let gs = extract_optional_finite_f64(
                "glow_strength",
                glow_strength,
                DEFAULT_GLOW_STRENGTH,
            )?;
            Some(GlowSpec::new(c, gs).map_err(PyValueError::new_err)?)
        }
        None => None,
    };
    let mortar_v = extract_bool("mortar", mortar, true)?;
    let deposits_v = extract_optional_deposits(deposits)?;
    let name_opt = extract_optional_str("name", name)?;
    let made = match principled_opt {
        Some(p) => MaterialSpec::new_principled(
            p, tint_opt, coating_opt, ct_opt, wear_v, grime_v, scale_v, seed_v, clarity_opt, cutout_opt,
        ),
        None => MaterialSpec::new_ex(
            base_v,
            tint_opt,
            coating_opt,
            ct_opt,
            wear_v,
            grime_v,
            scale_v,
            seed_v,
            clarity_opt,
            cutout_opt,
        ),
    };
    let inner = made
    .map_err(PyValueError::new_err)?
    .with_image_base(image_base_opt)
    .with_glow(glow_opt)
    .with_mortar(mortar_v)
    .with_deposits(deposits_v)
    .with_name(name_opt);
    Ok(PyMaterial { inner })
}

#[pyclass(name = "Toon", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyToon {
    pub(crate) inner: ToonConfig,
}

#[pymethods]
impl PyToon {
    #[getter]
    fn bands(&self) -> u8 {
        self.inner.bands
    }

    #[getter]
    fn shadow(&self) -> PyColor {
        PyColor {
            inner: self.inner.shadow.clone(),
        }
    }

    #[getter]
    fn shadow_amount(&self) -> f64 {
        self.inner.shadow_amount
    }

    #[getter]
    fn rim(&self) -> f64 {
        self.inner.rim
    }

    #[getter]
    fn outline(&self) -> f64 {
        self.inner.outline
    }

    #[getter]
    fn outline_color(&self) -> PyColor {
        PyColor {
            inner: self.inner.outline_color.clone(),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Toon(bands={}, shadow={:?}, shadow_amount={}, rim={}, outline={}, outline_color={:?})",
            self.inner.bands,
            self.inner.shadow.hex,
            fmt_f64(self.inner.shadow_amount),
            fmt_f64(self.inner.rim),
            fmt_f64(self.inner.outline),
            self.inner.outline_color.hex
        )
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        if let Ok(o) = other.extract::<PyRef<'_, PyToon>>() {
            match op {
                CompareOp::Eq => Ok(self.inner == o.inner),
                CompareOp::Ne => Ok(self.inner != o.inner),
                _ => Err(PyTypeError::new_err("Toon only supports == and !=")),
            }
        } else {
            match op {
                CompareOp::Eq => Ok(false),
                CompareOp::Ne => Ok(true),
                _ => Err(PyTypeError::new_err("Toon only supports == and !=")),
            }
        }
    }
}

fn extract_outline_override(obj: &Bound<'_, PyAny>) -> PyResult<OutlineOverride> {
    if obj.is_none() {
        return Ok(OutlineOverride::Off);
    }
    let w = extract_finite_f64("outline", obj)?;
    if w < 0.0 {
        return Err(PyValueError::new_err(format!(
            "outline: invalid width {w}; must be >= 0 or None"
        )));
    }
    if w == 0.0 {
        Ok(OutlineOverride::Off)
    } else {
        Ok(OutlineOverride::Width(w))
    }
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (*, bands=None, shadow=None, shadow_amount=None, rim=None, outline=None, outline_color=None))]
fn toon(
    bands: Option<&Bound<'_, PyAny>>,
    shadow: Option<&Bound<'_, PyAny>>,
    shadow_amount: Option<&Bound<'_, PyAny>>,
    rim: Option<&Bound<'_, PyAny>>,
    outline: Option<&Bound<'_, PyAny>>,
    outline_color: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyToon> {
    let bands_v: u8 = match bands {
        None => DEFAULT_TOON_BANDS,
        Some(o) if o.is_none() => DEFAULT_TOON_BANDS,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "bands: got {} {}; expected int 2 or 3",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let b: i64 = o.extract()?;
            if b != 2 && b != 3 {
                return Err(PyValueError::new_err(format!(
                    "bands: invalid value {b}; toon cel ramp supports 2 or 3 bands"
                )));
            }
            b as u8
        }
    };
    let shadow_c = match extract_optional_color("shadow", shadow)? {
        Some(c) => c,
        None => Color::parse(DEFAULT_TOON_SHADOW_HEX).expect("valid default shadow hex"),
    };
    let sa_v = extract_optional_finite_f64("shadow_amount", shadow_amount, DEFAULT_TOON_SHADOW_AMOUNT)?;
    let rim_v = extract_optional_finite_f64("rim", rim, DEFAULT_TOON_RIM)?;
    let (outline_v, outline_explicit) = match outline {
        None => (DEFAULT_TOON_OUTLINE_M, false),
        Some(o) if o.is_none() => (0.0, true),
        Some(o) => (extract_finite_f64("outline", o)?, true),
    };
    let outline_c = match extract_optional_color("outline_color", outline_color)? {
        Some(c) => c,
        None => Color::parse(DEFAULT_TOON_OUTLINE_COLOR_HEX).expect("valid default outline hex"),
    };
    let inner = ToonConfig::new(bands_v, shadow_c, sa_v, rim_v, outline_v, outline_c)
        .map_err(PyValueError::new_err)?
        .with_outline_explicit(outline_explicit);
    Ok(PyToon { inner })
}

#[pyfunction]
fn materials() -> Vec<String> {
    material_catalog()
}

fn extract_bevel_and_round(
    bevel: Option<&Bound<'_, PyAny>>,
    round: Option<&Bound<'_, PyAny>>,
) -> PyResult<(Option<f64>, bool)> {
    let bevel_opt = extract_optional_nonneg_f64("bevel", bevel)?;
    let Some(r_obj) = round else {
        return Ok((bevel_opt, false));
    };
    if r_obj.is_none() {
        return Ok((bevel_opt, false));
    }
    if r_obj.is_instance_of::<PyBool>() {
        let rb: bool = r_obj.extract()?;
        return Ok((bevel_opt, rb));
    }
    if let Ok(r_val) = r_obj.extract::<f64>() {
        if !r_val.is_finite() || r_val < 0.0 {
            return Err(PyValueError::new_err(format!(
                "round: invalid value {r_val}; must be a bool or a finite number >= 0"
            )));
        }
        if r_val == 0.0 {
            return Ok((bevel_opt, false));
        }
        if bevel_opt.is_some_and(|b| b > 0.0) {
            return Err(PyValueError::new_err(
                "bevel and round cannot both be > 0; pass either bevel=b (optionally with round=True) or round=r",
            ));
        }
        return Ok((Some(r_val), true));
    }
    Err(PyTypeError::new_err(format!(
        "round: got {} {}; expected a bool or a non-negative number",
        type_name(r_obj),
        repr_short(r_obj)
    )))
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(name = "box", signature = (width, height, depth, *, color=None, material=None, taper=None, bevel=None, round=None, wall=None, open=None, name=None))]
fn make_box(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    depth: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    taper: Option<&Bound<'_, PyAny>>,
    bevel: Option<&Bound<'_, PyAny>>,
    round: Option<&Bound<'_, PyAny>>,
    wall: Option<&Bound<'_, PyAny>>,
    open: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let d = extract_positive_finite_f64("depth", depth)?;
    let (parsed_color, mat_opt) = extract_color_and_material(color, material)?;
    let parsed_taper = extract_taper(taper)?;
    let (bevel_opt, round_b) = extract_bevel_and_round(bevel, round)?;
    let wall_opt = extract_optional_positive_f64("wall", wall)?;
    let open_opt = extract_optional_open_face(open)?;
    let name_opt = extract_optional_str("name", name)?;

    let mut inner = Part::new_box_ex(
        w,
        h,
        d,
        parsed_color,
        parsed_taper,
        bevel_opt,
        round_b,
        wall_opt,
        open_opt,
        name_opt,
    )
    .map_err(|e| {
        // Slice 39c: name the argument the script passed (`round=` sets the bevel's width).
        let passed_round = bevel.is_none_or(|b| b.is_none()) && round.is_some_and(|r| !r.is_none());
        if passed_round && e.starts_with("bevel: width") {
            let half = w.min(h).min(d) * 0.5;
            PyValueError::new_err(format!(
                "box: round={} must be less than half the box's smallest side ({half} m of {} m); use round={:.4} or less, or a thicker box",
                bevel_opt.unwrap_or(0.0),
                w.min(h).min(d),
                (half - 0.0005).max(0.0)
            ))
        } else {
            PyValueError::new_err(e)
        }
    })?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (profile, *, sides=None, smooth=None, wall=None, color=None, material=None, cap_color=None, name=None))]
fn lathe(
    profile: &Bound<'_, PyAny>,
    sides: Option<&Bound<'_, PyAny>>,
    smooth: Option<&Bound<'_, PyAny>>,
    wall: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    cap_color: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let (prof, path_opt) = if let Ok(p) = profile.extract::<PyRef<'_, PyPath>>() {
        (Vec::new(), Some(p.inner.clone()))
    } else {
        (extract_2d_pairs("profile", "(radius, height)", profile)?, None)
    };
    let s = extract_optional_sides(sides)?;
    let smooth_b = extract_bool("smooth", smooth, false)?;
    let wall_opt = extract_optional_positive_f64("wall", wall)?;
    let (side_colors, mat_opt) = extract_colors_and_material("color", color, material)?;
    let cap = extract_optional_color("cap_color", cap_color)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_lathe_ex(
        prof,
        s,
        smooth_b,
        path_opt,
        wall_opt,
        side_colors,
        cap,
        name_opt,
        meshwright_core::scene::PartKind::Lathe,
    )
    .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (radius, height, *, sides=None, color=None, material=None, cap_color=None, name=None))]
fn cylinder(
    radius: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    sides: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    cap_color: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let r = extract_positive_finite_f64("radius", radius)?;
    let h = extract_positive_finite_f64("height", height)?;
    let s = extract_optional_sides(sides)?;
    let (side_colors, mat_opt) = extract_colors_and_material("color", color, material)?;
    let cap = extract_optional_color("cap_color", cap_color)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_cylinder_ex(r, h, s, side_colors, cap, name_opt)
        .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (start, end, radius, *, sides=None, color=None, material=None, name=None))]
fn rod(
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    sides: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let p0 = extract_point_like("start", start)?;
    let p1 = extract_point_like("end", end)?;
    let r = extract_positive_finite_f64("radius", radius)?;
    let s = extract_optional_sides(sides)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_rod_ex(p0, p1, r, s, col, name_opt).map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (outline, depth, *, color=None, material=None, bevel=None, round=None, wall=None, open=None, name=None))]
fn extrude(
    outline: &Bound<'_, PyAny>,
    depth: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    bevel: Option<&Bound<'_, PyAny>>,
    round: Option<&Bound<'_, PyAny>>,
    wall: Option<&Bound<'_, PyAny>>,
    open: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let pts = extract_2d_pairs("outline", "(left, up)", outline)?;
    let d = extract_positive_finite_f64("depth", depth)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let (bevel_opt, round_b) = extract_bevel_and_round(bevel, round)?;
    let wall_opt = extract_optional_positive_f64("wall", wall)?;
    let open_opt = extract_optional_open_face(open)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner =
        Part::new_extrude_ex(&pts, d, col, bevel_opt, round_b, wall_opt, open_opt, name_opt)
            .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (*points, smooth=None, closed=None))]
fn path(
    points: &Bound<'_, PyTuple>,
    smooth: Option<&Bound<'_, PyAny>>,
    closed: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPath> {
    let smooth_b = extract_bool("smooth", smooth, true)?;
    let closed_b = extract_bool("closed", closed, false)?;

    // Support both mw.path(p0, p1, p2) and mw.path([p0, p1, p2])
    let mut pts: Vec<Vec3> = Vec::new();
    if points.len() == 1 {
        let only = points.get_item(0)?;
        if let Ok(list) = only.downcast::<PyList>() {
            for (i, item) in list.iter().enumerate() {
                pts.push(extract_point_like(&format!("points[{i}]"), &item)?);
            }
        } else if let Ok(tup) = only.downcast::<PyTuple>() {
            // Distinguish a tuple of points from a single 3-tuple of numbers
            let is_single_coord = tup.len() == 3
                && tup
                    .get_item(0)
                    .map(|x| x.extract::<f64>().is_ok() && !x.is_instance_of::<PyBool>())
                    .unwrap_or(false);
            if is_single_coord {
                pts.push(extract_point_like("points[0]", &only)?);
            } else {
                for (i, item) in tup.iter().enumerate() {
                    pts.push(extract_point_like(&format!("points[{i}]"), &item)?);
                }
            }
        } else {
            pts.push(extract_point_like("points[0]", &only)?);
        }
    } else {
        for (i, item) in points.iter().enumerate() {
            pts.push(extract_point_like(&format!("points[{i}]"), &item)?);
        }
    }

    let inner = CurvePath::from_points(pts, smooth_b, closed_b).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

#[pyfunction(signature = (start, through, end))]
fn arc(
    start: &Bound<'_, PyAny>,
    through: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
) -> PyResult<PyPath> {
    let a = extract_point_like("start", start)?;
    let b = extract_point_like("through", through)?;
    let c = extract_point_like("end", end)?;
    let inner = CurvePath::new_arc(a, b, c).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

#[pyfunction(signature = (center, radius, *, about=None))]
fn ring(
    center: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    about: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPath> {
    let c = extract_point_like("center", center)?;
    let r = extract_positive_finite_f64("radius", radius)?;
    let dir = extract_direction("about", about)?;
    let inner = CurvePath::new_ring(c, r, dir).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

#[pyfunction(signature = (center, radius, height, turns, *, about=None))]
fn helix(
    center: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    turns: &Bound<'_, PyAny>,
    about: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPath> {
    let c = extract_point_like("center", center)?;
    let r = extract_positive_finite_f64("radius", radius)?;
    let h = extract_finite_f64("height", height)?;
    let t = extract_finite_f64("turns", turns)?;
    let dir = extract_direction("about", about)?;
    let inner = CurvePath::new_helix(c, r, h, t, dir).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

#[pyfunction(signature = (start, end, *, sag))]
fn hang(
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    sag: &Bound<'_, PyAny>,
) -> PyResult<PyPath> {
    let a = extract_point_like("start", start)?;
    let b = extract_point_like("end", end)?;
    let s = extract_positive_finite_f64("sag", sag)?;
    let inner = CurvePath::new_hang(a, b, s).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (path, radius, *, end_radius=None, radii=None, sides=None, color=None, material=None, caps=None, cap=None, settle=None, slack=None, over=None, pin_ends=None, steps=None, name=None))]
fn tube(
    path: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    end_radius: Option<&Bound<'_, PyAny>>,
    radii: Option<&Bound<'_, PyAny>>,
    sides: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    caps: Option<&Bound<'_, PyAny>>,
    cap: Option<&Bound<'_, PyAny>>,
    settle: Option<&Bound<'_, PyAny>>,
    slack: Option<&Bound<'_, PyAny>>,
    over: Option<&Bound<'_, PyAny>>,
    pin_ends: Option<&Bound<'_, PyAny>>,
    steps: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let settle_b = extract_bool("settle", settle, false)?;
    if settle_b {
        return soft_py::rope(
            path,
            radius,
            None,
            settle,
            slack,
            over,
            None,
            None,
            pin_ends,
            None,
            steps,
            sides,
            cap,
            caps,
            color,
            material,
            None,
            name,
        );
    }
    let p = path.extract::<PyRef<'_, PyPath>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "path: got {} {}; expected a meshwright.Path",
            type_name(path),
            repr_short(path)
        ))
    })?;
    let r = extract_finite_f64("radius", radius)?;
    let er_opt = extract_optional_nonneg_f64("end_radius", end_radius)?;
    let radii_opt = match radii {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
                list.iter().collect()
            } else if let Ok(tup) = o.downcast::<PyTuple>() {
                tup.iter().collect()
            } else {
                return Err(PyTypeError::new_err(format!(
                    "radii: got {} {}; expected a list or tuple of numbers >= 0",
                    type_name(o),
                    repr_short(o)
                )));
            };
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                out.push(extract_finite_f64(&format!("radii[{i}]"), item)?);
            }
            Some(out)
        }
    };
    let s = extract_optional_sides(sides)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let caps_b = match (cap, caps) {
        (Some(c), _) if !c.is_none() => extract_bool("cap", Some(c), true)?,
        (_, Some(c)) if !c.is_none() => extract_bool("caps", Some(c), true)?,
        _ => true,
    };
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_tube(p.inner.clone(), r, er_opt, radii_opt, s, col, caps_b, name_opt)
        .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (outline, path, *, twist=None, color=None, material=None, caps=None, name=None))]
fn sweep(
    outline: &Bound<'_, PyAny>,
    path: &Bound<'_, PyAny>,
    twist: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    caps: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let pts = extract_2d_pairs("outline", "(across, up)", outline)?;
    let p = path.extract::<PyRef<'_, PyPath>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "path: got {} {}; expected a meshwright.Path",
            type_name(path),
            repr_short(path)
        ))
    })?;
    let tw = extract_optional_finite_f64("twist", twist, 0.0)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let caps_b = extract_bool("caps", caps, true)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner = Part::new_sweep(&pts, p.inner.clone(), tw, col, caps_b, name_opt)
        .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (radius, *, sides=None))]
fn circle(radius: &Bound<'_, PyAny>, sides: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<(f64, f64)>> {
    let r = extract_positive_finite_f64("radius", radius)?;
    let s = extract_optional_sides(sides)?.unwrap_or_else(|| DetailLevel::Medium.circle_sides());
    circle_outline(r, s).map_err(PyValueError::new_err)
}

#[pyfunction(signature = (width, height, *, round=None))]
fn rect(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    round: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<(f64, f64)>> {
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let r = extract_optional_finite_f64("round", round, 0.0)?;
    rect_outline(w, h, r).map_err(PyValueError::new_err)
}

#[pyfunction(signature = (name, at, *, facing=None))]
fn socket(
    name: &Bound<'_, PyAny>,
    at: &Bound<'_, PyAny>,
    facing: Option<&Bound<'_, PyAny>>,
) -> PyResult<PySocket> {
    let n = extract_str("name", name)?;
    let pos = extract_point_like("at", at)?;
    let dir = extract_direction("facing", facing)?;
    let inner = Socket::new(n, pos, dir).map_err(PyValueError::new_err)?;
    Ok(PySocket { inner })
}

#[pyfunction(signature = (name, *parts))]
fn group(name: &Bound<'_, PyAny>, parts: &Bound<'_, PyTuple>) -> PyResult<PyGroup> {
    let name = extract_str("name", name)?;
    let mut children = Vec::new();
    flatten_scene_nodes(parts, &mut children)?;
    let inner = Group::new(name, children).map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

#[pyfunction(signature = (name, *shapes))]
fn merge(name: &Bound<'_, PyAny>, shapes: &Bound<'_, PyTuple>) -> PyResult<PyPart> {
    let name = extract_str("name", name)?;
    let mut nodes = Vec::new();
    flatten_scene_nodes(shapes, &mut nodes)?;
    let inner = Part::merge(name, nodes).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

/// Merge parts per bone: one Part per bone they are on (plus one for unbound parts), in the
/// order the bones are first met. Names are `<name>_<bone>` (unbound: `<name>`) when `name` is
/// given, else `<bone>_mesh` (unbound: `unbound_mesh`).
#[pyfunction(signature = (*shapes, name=None))]
fn merge_by_bone(shapes: &Bound<'_, PyTuple>, name: Option<String>) -> PyResult<Vec<PyPart>> {
    let mut nodes = Vec::new();
    flatten_scene_nodes(shapes, &mut nodes)?;
    let split = meshwright_core::scene::split_parts_by_bone(&nodes).map_err(PyValueError::new_err)?;
    if split.is_empty() {
        return Err(PyValueError::new_err(
            "merge_by_bone: requires at least one geometry Part",
        ));
    }
    let mut out = Vec::with_capacity(split.len());
    for (bone, parts) in split {
        let part_name = match (&name, &bone) {
            (Some(n), Some(b)) => format!("{n}_{b}"),
            (Some(n), None) => n.clone(),
            (None, Some(b)) => format!("{b}_mesh"),
            (None, None) => "unbound_mesh".to_string(),
        };
        let inner = Part::merge(part_name, parts).map_err(PyValueError::new_err)?;
        out.push(PyPart { inner });
    }
    Ok(out)
}

fn extract_openings(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<Opening>> {
    let Some(o) = obj else {
        return Ok(Vec::new());
    };
    if o.is_none() {
        return Ok(Vec::new());
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = o.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "openings: got {} {}; expected a list or tuple of meshwright.Opening",
            type_name(o),
            repr_short(o)
        )));
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let op = item.extract::<PyRef<'_, PyOpening>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "openings[{i}]: got {} {}; expected meshwright.Opening",
                type_name(item),
                repr_short(item)
            ))
        })?;
        out.push(op.inner.clone());
    }
    Ok(out)
}

fn extract_bounds_from_shape(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Aabb> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        return Ok(p.inner.bounds());
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        return Ok(g.inner.bounds());
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a meshwright.Part or meshwright.Group",
        type_name(obj),
        repr_short(obj)
    )))
}

#[pyfunction(signature = (at, width, height, *, sill=None, top="flat", rise=None, name=None))]
fn opening(
    at: &Bound<'_, PyAny>,
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    sill: Option<&Bound<'_, PyAny>>,
    top: &str,
    rise: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyOpening> {
    let at_v = extract_finite_f64("at", at)?;
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let sill_v = extract_optional_finite_f64("sill", sill, 0.0)?;
    let top_v = OpeningTop::parse(top).map_err(PyValueError::new_err)?;
    let rise_opt = extract_optional_positive_f64("rise", rise)?;
    let name_opt = extract_optional_str("name", name)?;
    let inner = Opening::new_with_top(at_v, w, h, sill_v, top_v, rise_opt, name_opt)
        .map_err(PyValueError::new_err)?;
    Ok(PyOpening { inner })
}

#[pyfunction(signature = (start, end, *, height, thickness, color=None, material=None, openings=None, name=None))]
fn wall(
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    thickness: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    openings: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let p0 = extract_point_like("start", start)?;
    let p1 = extract_point_like("end", end)?;
    let h = extract_positive_finite_f64("height", height)?;
    let t = extract_positive_finite_f64("thickness", thickness)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let ops = extract_openings(openings)?;
    let name_opt = extract_optional_str("name", name)?;
    let mut inner =
        Part::new_wall(p0, p1, h, t, col, ops, name_opt).map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (start, end, *, height, thickness, board_width, colors=None, material=None, run="up", gap=None, openings=None, jitter=None, ragged=None, seed=0, name="boards"))]
fn _boards(
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    thickness: &Bound<'_, PyAny>,
    board_width: &Bound<'_, PyAny>,
    colors: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    run: &str,
    gap: Option<&Bound<'_, PyAny>>,
    openings: Option<&Bound<'_, PyAny>>,
    jitter: Option<&Bound<'_, PyAny>>,
    ragged: Option<&Bound<'_, PyAny>>,
    seed: i64,
    name: &str,
) -> PyResult<PyGroup> {
    let p0 = extract_point_like("start", start)?;
    let p1 = extract_point_like("end", end)?;
    let h = extract_positive_finite_f64("height", height)?;
    let t = extract_positive_finite_f64("thickness", thickness)?;
    let bw = extract_positive_finite_f64("board_width", board_width)?;
    let (cols, mat_opt) = extract_colors_and_material("colors", colors, material)?;
    let run_mode = BoardRun::parse(run).map_err(PyValueError::new_err)?;
    let gap_v = extract_optional_finite_f64("gap", gap, 0.0)?;
    let ops = extract_openings(openings)?;
    let jitter_v = extract_optional_finite_f64("jitter", jitter, 0.0)?;
    let ragged_v = extract_optional_finite_f64("ragged", ragged, 0.0)?;
    let group_name = name.to_string();
    let mut inner = build_boards_group(
        p0, p1, h, t, bw, cols, run_mode, gap_v, &ops, jitter_v, ragged_v, seed, group_name,
    )
    .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyGroup { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (on, *, pitch, thickness, color=None, material=None, overhang=None, eaves=None, ridge="left", kind="gable", high="back", courses=None, colors=None, jitter=None, gables=None, seed=0, name="roof"))]
fn _roof(
    on: &Bound<'_, PyAny>,
    pitch: &Bound<'_, PyAny>,
    thickness: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    overhang: Option<&Bound<'_, PyAny>>,
    eaves: Option<&Bound<'_, PyAny>>,
    ridge: &str,
    kind: &str,
    high: &str,
    courses: Option<&Bound<'_, PyAny>>,
    colors: Option<&Bound<'_, PyAny>>,
    jitter: Option<&Bound<'_, PyAny>>,
    gables: Option<&Bound<'_, PyAny>>,
    seed: i64,
    name: &str,
) -> PyResult<PyGroup> {
    let on_bounds = extract_bounds_from_shape("on", on)?;
    let pitch_v = extract_positive_finite_f64("pitch", pitch)?;
    let thick_v = extract_positive_finite_f64("thickness", thickness)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let overhang_v = extract_optional_finite_f64("overhang", overhang, 0.0)?;
    let eaves_v = match eaves {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("eaves", o)?),
    };
    let ridge_dir = Direction::parse_for_arg("ridge", ridge).map_err(PyValueError::new_err)?;
    let kind_v = RoofKind::parse(kind).map_err(PyValueError::new_err)?;
    let high_dir = Direction::parse_for_arg("high", high).map_err(PyValueError::new_err)?;
    let courses_v = match courses {
        None => 0_usize,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "courses: got {} {}; expected an int >= 0",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let c: i64 = o.extract()?;
            if c < 0 {
                return Err(PyValueError::new_err(format!(
                    "courses: invalid value {c}; must be >= 0"
                )));
            }
            c as usize
        }
    };
    let cols_opt = match colors {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_color_or_list("colors", o)?),
    };
    let jitter_v = extract_optional_finite_f64("jitter", jitter, 0.0)?;
    let gables_opt = extract_optional_color("gables", gables)?;
    let group_name = name.to_string();
    let mut inner = build_roof_group(
        on_bounds,
        pitch_v,
        thick_v,
        col,
        overhang_v,
        eaves_v,
        ridge_dir,
        kind_v,
        high_dir,
        courses_v,
        cols_opt,
        jitter_v,
        gables_opt,
        seed,
        group_name,
    )
    .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyGroup { inner })
}

#[pyfunction]
fn _derive_seed(build_seed: i64, name: &str) -> i64 {
    DetRng::derive_seed(build_seed, name)
}

#[pyfunction]
fn _set_core_build_seed(seed: i64) {
    CURRENT_BUILD_SEED.store(seed, Ordering::SeqCst);
}

/// An immutable per-course specification for `blocks()`.
#[pyclass(name = "Course", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyCourse {
    inner: CourseSpec,
}

#[pymethods]
impl PyCourse {
    #[getter]
    fn height(&self) -> f64 {
        self.inner.height
    }

    #[getter]
    fn stand_out(&self) -> f64 {
        self.inner.stand_out
    }

    fn __repr__(&self) -> String {
        format!(
            "Course(height={}, stand_out={})",
            fmt_f64(self.inner.height),
            fmt_f64(self.inner.stand_out)
        )
    }
}

fn extract_block_length_range(
    arg_name: &str,
    obj: &Bound<'_, PyAny>,
) -> PyResult<(f64, f64)> {
    if obj.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got bool {}; expected a (min, max) tuple or positive number",
            repr_short(obj)
        )));
    }
    if let Ok(single) = obj.extract::<f64>() {
        if !single.is_finite() || single <= 0.0 {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: invalid value {single}; must be finite > 0"
            )));
        }
        return Ok((single, single));
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(tup) = obj.downcast::<PyTuple>() {
        tup.iter().collect()
    } else if let Ok(list) = obj.downcast::<PyList>() {
        list.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a (min, max) 2-tuple or positive number",
            type_name(obj),
            repr_short(obj)
        )));
    };
    if items.len() != 2 {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: got {} item(s); expected a (min, max) 2-tuple",
            items.len()
        )));
    }
    let lo = extract_positive_finite_f64(&format!("{arg_name}[0]"), &items[0])?;
    let hi = extract_positive_finite_f64(&format!("{arg_name}[1]"), &items[1])?;
    if hi < lo {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: max ({hi}) must be >= min ({lo})"
        )));
    }
    Ok((lo, hi))
}

fn extract_optional_block_texture(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<BlockTextureOption>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if let Ok(s) = o.downcast::<PyString>() {
        let kind = TextureKind::parse(s.to_str()?).map_err(PyValueError::new_err)?;
        return Ok(Some(BlockTextureOption::from_kind(kind)));
    }
    if let Ok(d) = o.downcast::<PyDict>() {
        let Some(k_obj) = d.get_item("kind")? else {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: texture dict must include 'kind'"
            )));
        };
        let kind_str = extract_str("kind", &k_obj)?;
        let kind = TextureKind::parse(&kind_str).map_err(PyValueError::new_err)?;
        let (scale, scale_explicit) = match d.get_item("scale")? {
            None => (1.0, false),
            Some(v) if v.is_none() => (1.0, false),
            Some(v) => (extract_positive_finite_f64("scale", &v)?, true),
        };
        let strength = match d.get_item("strength")? {
            None => 1.0,
            Some(v) if v.is_none() => 1.0,
            Some(v) => extract_finite_f64("strength", &v)?,
        };
        let accent = match d.get_item("accent")? {
            None => None,
            Some(v) if v.is_none() => None,
            Some(v) => Some(extract_color("accent", &v)?),
        };
        let seed = match d.get_item("seed")? {
            None => None,
            Some(v) => extract_optional_seed(Some(&v))?,
        };
        return Ok(Some(BlockTextureOption {
            kind,
            scale,
            scale_explicit,
            strength,
            accent,
            seed,
        }));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a texture kind string, dict, or None",
        type_name(o),
        repr_short(o)
    )))
}

#[pyfunction]
fn textures() -> Vec<String> {
    texture_catalog()
}

#[pyfunction(signature = (height, *, stand_out=None, color=None, material=None, texture=None, block_length=None))]
fn course(
    height: &Bound<'_, PyAny>,
    stand_out: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    texture: Option<&Bound<'_, PyAny>>,
    block_length: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyCourse> {
    let h = extract_positive_finite_f64("height", height)?;
    let so = extract_optional_finite_f64("stand_out", stand_out, 0.0)?;
    let col = extract_optional_color("color", color)?;
    let mat = extract_optional_material("material", material)?;
    let tex = extract_optional_block_texture("texture", texture)?;
    let bl = match block_length {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_block_length_range("block_length", o)?),
    };
    let inner =
        CourseSpec::new_with_material(h, so, col, tex, mat, bl).map_err(PyValueError::new_err)?;
    Ok(PyCourse { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (start, end, height, *, courses, depth, color=None, material=None, shades=None, block_length=None, joint=None, bond="running", stand_out=None, chip=None, openings=None, texture=None, seed=0, name="blocks"))]
fn _blocks(
    start: &Bound<'_, PyAny>,
    end: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    courses: &Bound<'_, PyAny>,
    depth: &Bound<'_, PyAny>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    shades: Option<&Bound<'_, PyAny>>,
    block_length: Option<&Bound<'_, PyAny>>,
    joint: Option<&Bound<'_, PyAny>>,
    bond: &str,
    stand_out: Option<&Bound<'_, PyAny>>,
    chip: Option<&Bound<'_, PyAny>>,
    openings: Option<&Bound<'_, PyAny>>,
    texture: Option<&Bound<'_, PyAny>>,
    seed: i64,
    name: &str,
) -> PyResult<PyGroup> {
    let p0 = extract_point_like("start", start)?;
    let p1 = extract_point_like("end", end)?;
    let h = extract_positive_finite_f64("height", height)?;
    let d = extract_positive_finite_f64("depth", depth)?;
    let (col, mat_opt) = extract_color_and_material(color, material)?;
    let shades_opt = match shades {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_color_or_list("shades", o)?),
    };
    let bl = match block_length {
        None => (0.6, 1.0),
        Some(o) if o.is_none() => (0.6, 1.0),
        Some(o) => extract_block_length_range("block_length", o)?,
    };
    let j = extract_optional_finite_f64("joint", joint, 0.012)?;
    let bond_v = BondKind::parse(bond).map_err(PyValueError::new_err)?;
    let so = extract_optional_finite_f64("stand_out", stand_out, 0.0)?;
    let chip_v = extract_optional_finite_f64("chip", chip, 0.0)?;
    let ops = extract_openings(openings)?;
    let tex = extract_optional_block_texture("texture", texture)?;

    let course_specs: Vec<CourseSpec> = if !courses.is_instance_of::<PyBool>()
        && courses.is_instance_of::<PyInt>()
    {
        let n: i64 = courses.extract()?;
        if n < 1 {
            return Err(PyValueError::new_err(format!(
                "courses: invalid count {n}; must be an integer >= 1"
            )));
        }
        let ch = h / (n as f64);
        (0..(n as usize))
            .map(|_| CourseSpec::new_with_material(ch, 0.0, None, None, mat_opt.clone(), None))
            .collect::<Result<Vec<_>, _>>()
            .map_err(PyValueError::new_err)?
    } else {
        let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = courses.downcast::<PyList>() {
            list.iter().collect()
        } else if let Ok(tup) = courses.downcast::<PyTuple>() {
            tup.iter().collect()
        } else {
            return Err(PyTypeError::new_err(format!(
                "courses: got {} {}; expected an int >= 1 or a list of heights / Course objects",
                type_name(courses),
                repr_short(courses)
            )));
        };
        let mut specs = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            if let Ok(c) = item.extract::<PyRef<'_, PyCourse>>() {
                let mut cs = c.inner.clone();
                if cs.material.is_none() {
                    cs.material = mat_opt.clone();
                }
                specs.push(cs);
            } else {
                let ch = extract_positive_finite_f64(&format!("courses[{i}]"), item)?;
                specs.push(
                    CourseSpec::new_with_material(ch, 0.0, None, None, mat_opt.clone(), None)
                        .map_err(PyValueError::new_err)?,
                );
            }
        }
        specs
    };

    let inner = build_blocks_group(
        p0,
        p1,
        h,
        course_specs,
        d,
        col,
        shades_opt,
        bl,
        j,
        bond_v,
        so,
        chip_v,
        &ops,
        tex,
        seed,
        current_build_seed(),
        name.to_string(),
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (width, height, depth=None, *, seed=None, kind="boulder", sink=None, budget=None, roundness=None, facets=None, crags=None, color=None, material=None, name=None, far_budget=None))]
fn rock(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    depth: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    kind: &str,
    sink: Option<&Bound<'_, PyAny>>,
    budget: Option<&Bound<'_, PyAny>>,
    roundness: Option<&Bound<'_, PyAny>>,
    facets: Option<&Bound<'_, PyAny>>,
    crags: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    far_budget: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let d_opt = match depth {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_positive_finite_f64("depth", o)?),
    };
    let seed_opt = extract_optional_seed(seed)?;
    let rk = RockKind::parse(kind).map_err(PyValueError::new_err)?;
    let sk = extract_optional_finite_f64("sink", sink, 0.0)?;
    let bud = match budget {
        None => 800_usize,
        Some(o) if o.is_none() => 800_usize,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "budget: got {} {}; expected a positive integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v <= 0 {
                return Err(PyValueError::new_err(format!(
                    "budget: invalid value {v}; must be a positive integer"
                )));
            }
            v as usize
        }
    };
    let round_opt = match roundness {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("roundness", o)?),
    };
    let facets_opt = match facets {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "facets: got {} {}; expected a non-negative integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v < 0 {
                return Err(PyValueError::new_err(format!(
                    "facets: invalid value {v}; must be >= 0"
                )));
            }
            Some(v as usize)
        }
    };
    let crags_opt = match crags {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("crags", o)?),
    };
    let col_opt = match color {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_color("color", o)?),
    };
    let mat_opt = match material {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(m) = o.extract::<PyRef<'_, PyMaterial>>() {
                Some(m.inner.clone())
            } else {
                return Err(PyTypeError::new_err(format!(
                    "material: got {} {}; expected a Material (from mw.material(...))",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let name_opt = match name {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_str("name", o)?),
    };
    let fb_opt = match far_budget {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "far_budget: got {} {}; expected a non-negative integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v < 0 {
                return Err(PyValueError::new_err(format!(
                    "far_budget: invalid value {v}; must be >= 0"
                )));
            }
            Some(v as usize)
        }
    };

    let inner = build_rock_part(
        RockParams {
            width: w,
            height: h,
            depth: d_opt,
            seed: seed_opt,
            kind: rk,
            sink: sk,
            budget: bud,
            roundness: round_opt,
            facets: facets_opt,
            crags: crags_opt,
            color: col_opt,
            material: mat_opt,
            name: name_opt,
            far_budget: fb_opt,
        },
        current_build_seed(),
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (name, *parts, budget=None, outline_budget=None, palette=None, cutaway=None, tile=None, overhang=None, detail=None, shading="flat", clips=None, style="flat", toon=None, unique_uv=false, textures=None, painted=None, far=None, far_budget=None, masks=None, collision=None, max_colliders=None, lod=None, lod_distances=None, lightmap_uv=false, instancing=true, dense_morphs=false, look=None, rigs=None, bake_onto_static=false, apart=None, texel_density=None, texture_size=None, interior=None, materials="atlas", fit=None))]
fn asset(
    py: Python<'_>,
    name: &Bound<'_, PyAny>,
    parts: &Bound<'_, PyTuple>,
    budget: Option<&Bound<'_, PyAny>>,
    outline_budget: Option<&Bound<'_, PyAny>>,
    palette: Option<&Bound<'_, PyAny>>,
    cutaway: Option<&Bound<'_, PyAny>>,
    tile: Option<&Bound<'_, PyAny>>,
    overhang: Option<&Bound<'_, PyAny>>,
    detail: Option<&Bound<'_, PyAny>>,
    shading: &str,
    clips: Option<&Bound<'_, PyAny>>,
    style: &str,
    toon: Option<&Bound<'_, PyAny>>,
    unique_uv: bool,
    textures: Option<&Bound<'_, PyAny>>,
    painted: Option<&Bound<'_, PyAny>>,
    far: Option<&Bound<'_, PyAny>>,
    far_budget: Option<&Bound<'_, PyAny>>,
    masks: Option<&Bound<'_, PyAny>>,
    collision: Option<&Bound<'_, PyAny>>,
    max_colliders: Option<&Bound<'_, PyAny>>,
    lod: Option<&Bound<'_, PyAny>>,
    lod_distances: Option<&Bound<'_, PyAny>>,
    lightmap_uv: bool,
    instancing: bool,
    dense_morphs: bool,
    look: Option<&Bound<'_, PyAny>>,
    rigs: Option<&Bound<'_, PyAny>>,
    bake_onto_static: bool,
    apart: Option<&Bound<'_, PyAny>>,
    texel_density: Option<&Bound<'_, PyAny>>,
    texture_size: Option<&Bound<'_, PyAny>>,
    interior: Option<&Bound<'_, PyAny>>,
    materials: &str,
    fit: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyAsset> {
    let cached_fits = apparel_py::extract_cached_apparel_fits(py, fit)?;
    let large_set = large_py::extract_large_set(texel_density, texture_size, interior)?;
    let materials_mode =
        meshwright_core::tiled::MaterialMode::parse(materials).map_err(PyValueError::new_err)?;
    let name = extract_str("name", name)?;
    // Slice 32b: `apart=True` (the asset's own items) or a group name or list of group names.
    let apart_spec = crate::apart_py::extract_apart(apart)?;
    let mut children = Vec::new();
    flatten_scene_nodes(parts, &mut children)?;
    // Slice 28: `rigs=[rig_a, rig_b]` adds skeletons (the same as passing them as parts).
    duel_py::push_rigs(rigs, &mut children)?;
    findings34_py::refuse_uncoloured(&children)?;
    let budget = extract_optional_budget(budget)?;
    let outline_budget_opt = match outline_budget {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "outline_budget: got {} {}; expected a positive integer or None",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v <= 0 {
                return Err(PyValueError::new_err(format!(
                    "outline_budget: invalid budget {v}; must be a positive integer (> 0) or None"
                )));
            }
            Some(v as usize)
        }
    };
    let look_opt = look_py::extract_optional_look("look", look)?;
    let pal = extract_optional_palette(palette)?;
    let cut_opt = match cutaway {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("cutaway", o)?),
    };
    let tile_opt = match tile {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_positive_finite_f64("tile", o)?),
    };
    let overhang_names = match overhang {
        None => Vec::new(),
        Some(o) if o.is_none() => Vec::new(),
        Some(o) => {
            let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
                list.iter().collect()
            } else if let Ok(tup) = o.downcast::<PyTuple>() {
                tup.iter().collect()
            } else {
                return Err(PyTypeError::new_err(format!(
                    "overhang: got {} {}; expected a list or tuple of part/group names",
                    type_name(o),
                    repr_short(o)
                )));
            };
            let mut names = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                names.push(extract_str(&format!("overhang[{i}]"), item)?);
            }
            names
        }
    };
    let detail_opt = match detail {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            let s = extract_str("detail", o)?;
            Some(DetailLevel::parse(&s).map_err(PyValueError::new_err)?)
        }
    };
    let shading_v = ShadingMode::parse(shading).map_err(PyValueError::new_err)?;
    let style_v = StyleKind::parse(style).map_err(PyValueError::new_err)?;
    let toon_opt: Option<ToonConfig> = match toon {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(t) = o.extract::<PyRef<'_, PyToon>>() {
                Some(t.inner.clone())
            } else {
                return Err(PyTypeError::new_err(format!(
                    "toon: got {} {}; expected meshwright.Toon (from mw.toon(...))",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let tex_budget_opt = match textures {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "textures: got {} {}; expected a positive integer (e.g. 512, 1024, 2048)",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v <= 0 {
                return Err(PyValueError::new_err(format!(
                    "textures: invalid budget {v}; must be a positive integer"
                )));
            }
            Some(v as u32)
        }
    };
    let painted_cfg = match painted {
        None => PaintedConfig::default(),
        Some(o) if o.is_none() => PaintedConfig::default(),
        Some(o) => {
            if let Ok(p) = o.extract::<PyRef<'_, PyPainted>>() {
                p.inner.clone()
            } else {
                return Err(PyTypeError::new_err(format!(
                    "painted: got {} {}; expected a Painted object from mw.painted(...)",
                    type_name(o),
                    repr_short(o)
                )));
            }
        }
    };
    let far_opt: Option<bool> = match far {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(b) = o.extract::<bool>() {
                Some(b)
            } else {
                let s = extract_str("far", o)?;
                match s.trim().to_ascii_lowercase().as_str() {
                    "auto" => Some(true),
                    "none" | "off" => Some(false),
                    _ => {
                        return Err(PyValueError::new_err(format!(
                            "far: invalid value {s:?}; expected 'auto', False, or None"
                        )));
                    }
                }
            }
        }
    };
    let far_budget_opt = match far_budget {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "far_budget: got {} {}; expected a positive integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v <= 0 {
                return Err(PyValueError::new_err(format!(
                    "far_budget: invalid budget {v}; must be a positive integer"
                )));
            }
            Some(v as usize)
        }
    };
    let clip_list = extract_optional_clips(clips)?;
    let mask_list: Vec<MaskChannel> = match masks {
        None => Vec::new(),
        Some(o) if o.is_none() => Vec::new(),
        Some(o) => {
            let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = o.downcast::<PyList>() {
                list.iter().collect()
            } else if let Ok(tup) = o.downcast::<PyTuple>() {
                tup.iter().collect()
            } else {
                return Err(PyTypeError::new_err(format!(
                    "masks: got {} {}; expected a list or tuple of mask names ('wear', 'cover', 'grime', 'gradient')",
                    type_name(o),
                    repr_short(o)
                )));
            };
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let s = extract_str(&format!("masks[{i}]"), item)?;
                out.push(MaskChannel::parse(&s).map_err(PyValueError::new_err)?);
            }
            out
        }
    };
    let collision_mode = game_py::extract_collision_mode(collision, max_colliders)?;
    let lod_cfg = game_py::extract_optional_lod(lod, lod_distances)?;
    let (pending_expectations, pending_allowances) = fit_py::drain_pending_checks();
    let inner = Asset::new(name, children, budget, pal)
        .and_then(|a| a.with_cutaway(cut_opt))
        .and_then(|a| a.with_tile(tile_opt, overhang_names))
        .map(|a| {
            a.with_optional_detail(detail_opt)
                .with_shading(shading_v)
                .with_style(style_v)
                .with_painted(painted_cfg)
                .with_toon(toon_opt)
                .with_unique_uv(unique_uv)
                .with_collision(collision_mode)
                .with_lod(lod_cfg)
                .with_lightmap_uv(lightmap_uv)
                .with_instancing(instancing)
                .with_dense_morphs(dense_morphs)
                .with_expectations(pending_expectations)
                .with_allowances(pending_allowances)
                .with_cut_notes(meshwright_core::cuts::drain_notes())
                .with_cached_apparel_fits(cached_fits)
                .with_bake_onto_static(bake_onto_static)
                .with_large_set(large_set)
                .with_materials(materials_mode)
        })
        .and_then(|a| a.with_outline_budget(outline_budget_opt))
        .and_then(|a| a.with_look(look_opt))
        .and_then(|a| a.with_texture_budget(tex_budget_opt))
        .and_then(|a| a.with_masks(mask_list))
        .and_then(|a| match far_opt {
            Some(flag) => a.with_far_auto(flag, far_budget_opt),
            None => {
                let keep_auto = a.far_auto;
                let keep_budget = far_budget_opt.or(a.far_budget);
                a.with_far_auto(keep_auto, keep_budget)
            }
        })
        .and_then(|a| a.with_clips(clip_list))
        .and_then(|a| a.with_apart(apart_spec))
        .map_err(PyValueError::new_err)?;
    Ok(PyAsset { inner, library: None })
}

#[pyfunction]
fn _palette_from_dict(mapping: &Bound<'_, PyDict>) -> PyResult<PyPalette> {
    let mut raw = Vec::with_capacity(mapping.len());
    for (k, v) in mapping.iter() {
        let name = extract_str("palette key", &k)?;
        let hex = if let Ok(c) = v.extract::<PyRef<'_, PyColor>>() {
            c.inner.hex.clone()
        } else {
            extract_str(&format!("palette[{name:?}]"), &v)?
        };
        raw.push((name, hex));
    }
    let inner = Palette::new(None, raw).map_err(PyValueError::new_err)?;
    Ok(PyPalette { inner })
}

#[pyfunction]
fn _palette_from_json(json_str: &str, source: &str) -> PyResult<PyPalette> {
    let inner = Palette::from_json_str(json_str, source).map_err(PyValueError::new_err)?;
    Ok(PyPalette { inner })
}

/// Internal bridge used by meshwright._worker to run Rust checks, render, and glTF export.
#[pyfunction(signature = (asset_obj, render="sheet", far_asset=None, beside_png=None, beside_view="front left", style=None, quality="standard", look_json=None))]
fn _build_asset_artifacts<'py>(
    py: Python<'py>,
    asset_obj: &PyAsset,
    render: &str,
    far_asset: Option<&PyAsset>,
    beside_png: Option<&[u8]>,
    beside_view: &str,
    style: Option<&str>,
    quality: &str,
    look_json: Option<&str>,
) -> PyResult<Bound<'py, PyDict>> {
    let mode = RenderMode::parse(render).map_err(PyValueError::new_err)?;
    let beside_cfg = match beside_png {
        Some(bytes) => {
            let view = TileKind::parse(beside_view).map_err(PyValueError::new_err)?;
            Some(BesideConfig::from_image_bytes(bytes, view).map_err(PyValueError::new_err)?)
        }
        None => None,
    };
    let style_override = match style {
        Some(s) => Some(StyleKind::parse(s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let look_override = match look_json {
        Some(raw) => Some(LookConfig::from_json_str(raw).map_err(PyValueError::new_err)?),
        None => None,
    };
    let quality_v = BakeQuality::parse(quality).map_err(PyValueError::new_err)?;
    let opts = BuildOptions {
        style_override,
        quality: quality_v,
        build_seed: current_build_seed(),
    };
    let artifacts = build_asset_with_look(
        &asset_obj.inner,
        far_asset.map(|f| &f.inner),
        mode,
        beside_cfg.as_ref(),
        opts,
        look_override.as_ref(),
    )
    .map_err(PyValueError::new_err)?;
    let check_json = artifacts.check_json().map_err(PyRuntimeError::new_err)?;

    let out = PyDict::new(py);
    out.set_item("ok", artifacts.check.ok)?;
    out.set_item("check_json", check_json)?;
    out.set_item("mesh_ms", artifacts.mesh_ms)?;
    if let Some(af_ms) = artifacts.check.apparel_fit_ms {
        out.set_item("apparel_fit_ms", af_ms)?;
    }
    out.set_item("bake_ms", artifacts.bake_ms)?;
    let bake_stages_dict = PyDict::new(py);
    for (label, ms) in &artifacts.bake_stages_ms {
        bake_stages_dict.set_item(label, *ms)?;
    }
    out.set_item("bake_stages_ms", bake_stages_dict)?;
    out.set_item("render_ms", artifacts.render_ms)?;
    out.set_item("encode_ms", artifacts.encode_ms)?;
    let tiles_dict = PyDict::new(py);
    for (label, ms) in &artifacts.render_tiles_ms {
        tiles_dict.set_item(label, *ms)?;
    }
    out.set_item("render_tiles_ms", tiles_dict)?;
    out.set_item("export_ms", artifacts.export_ms)?;
    match artifacts.glb {
        Some(bytes) => out.set_item("glb", PyBytes::new(py, &bytes))?,
        None => out.set_item("glb", py.None())?,
    }
    match artifacts.far_glb {
        Some(bytes) => out.set_item("far_glb", PyBytes::new(py, &bytes))?,
        None => out.set_item("far_glb", py.None())?,
    }
    let lods_dict = PyDict::new(py);
    for (suffix, bytes) in &artifacts.lod_glbs {
        lods_dict.set_item(suffix, PyBytes::new(py, bytes))?;
    }
    out.set_item("lod_glbs", lods_dict)?;
    match artifacts.png {
        Some(bytes) => out.set_item("png", PyBytes::new(py, &bytes))?,
        None => out.set_item("png", py.None())?,
    }
    match artifacts.sheet_png {
        Some(bytes) => out.set_item("sheet_png", PyBytes::new(py, &bytes))?,
        None => out.set_item("sheet_png", py.None())?,
    }
    let films_dict = PyDict::new(py);
    for (clip_name, bytes) in &artifacts.filmstrips {
        films_dict.set_item(clip_name, PyBytes::new(py, bytes))?;
    }
    out.set_item("filmstrips", films_dict)?;
    Ok(out)
}

#[pyfunction(signature = (items, beside_png=None, view="front", style=None, quality="standard", look_json=None))]
fn _render_lineup_png<'py>(
    py: Python<'py>,
    items: Vec<(i64, PyRef<'_, PyAsset>)>,
    beside_png: Option<&[u8]>,
    view: &str,
    style: Option<&str>,
    quality: &str,
    look_json: Option<&str>,
) -> PyResult<Bound<'py, PyBytes>> {
    let lineup_view = LineupView::parse(view).map_err(PyValueError::new_err)?;
    let style_override = match style {
        Some(s) => Some(StyleKind::parse(s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let look_override = match look_json {
        Some(raw) => Some(LookConfig::from_json_str(raw).map_err(PyValueError::new_err)?),
        None => None,
    };
    let bake_quality = BakeQuality::parse(quality).map_err(PyValueError::new_err)?;
    let beside_cfg = match beside_png {
        Some(bytes) => {
            Some(BesideConfig::from_image_bytes(bytes, TileKind::Front).map_err(PyValueError::new_err)?)
        }
        None => None,
    };
    let eff_style = look_override
        .as_ref()
        .map(|l| l.effective_style())
        .or(style_override)
        .unwrap_or_else(|| {
            items
                .first()
                .map(|(_, a)| a.inner.effective_style())
                .unwrap_or(StyleKind::Flat)
        });
    let img = if eff_style == StyleKind::Toon {
        let mut toon_scenes: Vec<(i64, SceneMesh)> = Vec::with_capacity(items.len());
        for (seed, a) in &items {
            let (mut sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Toon)
                .map_err(PyValueError::new_err)?;
            apply_flat_or_toon_stains_to_scene(&mut sc, true);
            toon_scenes.push((*seed, sc));
        }
        let toon_items: Vec<(String, &SceneMesh)> = toon_scenes
            .iter()
            .map(|(s, sc)| (format!("seed {s}"), sc))
            .collect();
        let raw = render_toon_labeled_lineup_with_view(&toon_items, None, lineup_view)
            .map_err(PyValueError::new_err)?;
        match beside_cfg.as_ref() {
            Some(b) => b.prepend_beside(&raw),
            None => raw,
        }
    } else if eff_style == StyleKind::Realistic {
        let mut scenes: Vec<(i64, SceneMesh)> = Vec::with_capacity(items.len());
        for (seed, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Realistic)
                .map_err(PyValueError::new_err)?;
            scenes.push((*seed, sc));
        }
        let pbr_items: Vec<(String, &SceneMesh, i64)> = scenes
            .iter()
            .map(|(s, sc)| (format!("seed {s}"), sc, *s))
            .collect();
        let raw = render_pbr_labeled_lineup_with_view(
            &pbr_items,
            None,
            lineup_view,
            bake_quality,
            0.003,
        )
        .map_err(PyValueError::new_err)?;
        match beside_cfg.as_ref() {
            Some(b) => b.prepend_beside(&raw),
            None => raw,
        }
    } else if eff_style == StyleKind::Painted {
        let mut scenes: Vec<(i64, SceneMesh)> = Vec::with_capacity(items.len());
        for (seed, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Painted)
                .map_err(PyValueError::new_err)?;
            scenes.push((*seed, sc));
        }
        let painted_items: Vec<(String, &SceneMesh, i64)> = scenes
            .iter()
            .map(|(s, sc)| (format!("seed {s}"), sc, *s))
            .collect();
        let raw = render_painted_labeled_lineup_with_view(
            &painted_items,
            None,
            lineup_view,
            bake_quality,
            0.003,
        )
        .map_err(PyValueError::new_err)?;
        match beside_cfg.as_ref() {
            Some(b) => b.prepend_beside(&raw),
            None => raw,
        }
    } else if eff_style == StyleKind::Neutral {
        let mut scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (seed, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Neutral)
                .map_err(PyValueError::new_err)?;
            scenes.push((format!("seed {seed}"), sc));
        }
        let view_str = match lineup_view {
            LineupView::Front => "front",
            LineupView::FrontLeft => "front left",
            LineupView::Top => "top",
        };
        render_neutral_labeled_lineup(&scenes, view_str, beside_cfg.as_ref())
            .map_err(PyValueError::new_err)?
    } else {
        let mut scenes: Vec<(i64, SceneMesh)> = Vec::with_capacity(items.len());
        for (seed, a) in &items {
            let (mut sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Flat)
                .map_err(PyValueError::new_err)?;
            apply_flat_or_toon_stains_to_scene(&mut sc, false);
            scenes.push((*seed, sc));
        }
        let refs: Vec<(i64, &SceneMesh)> = scenes.iter().map(|(s, sc)| (*s, sc)).collect();
        render_lineup_with_view_and_beside(&refs, lineup_view, beside_cfg.as_ref())
            .map_err(PyValueError::new_err)?
    };
    let png = img.encode_png().map_err(PyRuntimeError::new_err)?;
    Ok(PyBytes::new(py, &png))
}

#[pyfunction(signature = (items, tiled_flank=None, beside_png=None, view=None, style=None, quality="standard", build_seed=0, look_json=None))]
fn _render_labeled_lineup_png<'py>(
    py: Python<'py>,
    items: Vec<(String, PyRef<'_, PyAsset>)>,
    tiled_flank: Option<(PyRef<'_, PyAsset>, f64)>,
    beside_png: Option<&[u8]>,
    view: Option<&str>,
    style: Option<&str>,
    quality: &str,
    build_seed: i64,
    look_json: Option<&str>,
) -> PyResult<Bound<'py, PyBytes>> {
    let lineup_view = match view {
        Some(v) => LineupView::parse(v).map_err(PyValueError::new_err)?,
        None => {
            if tiled_flank.is_some() {
                LineupView::FrontLeft
            } else {
                LineupView::Front
            }
        }
    };
    let style_override = match style {
        Some(s) => Some(StyleKind::parse(s).map_err(PyValueError::new_err)?),
        None => None,
    };
    let look_override = match look_json {
        Some(raw) => Some(LookConfig::from_json_str(raw).map_err(PyValueError::new_err)?),
        None => None,
    };
    let bake_quality = BakeQuality::parse(quality).map_err(PyValueError::new_err)?;
    let beside_cfg = match beside_png {
        Some(bytes) => Some(
            BesideConfig::from_image_bytes(bytes, TileKind::Front).map_err(PyValueError::new_err)?,
        ),
        None => None,
    };
    let eff_style = look_override
        .as_ref()
        .map(|l| l.effective_style())
        .or(style_override)
        .unwrap_or_else(|| {
            items
                .first()
                .map(|(_, a)| a.inner.effective_style())
                .unwrap_or(StyleKind::Flat)
        });
    let img = if eff_style == StyleKind::Toon {
        let mut toon_scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (lbl, a) in &items {
            let (mut sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Toon)
                .map_err(PyValueError::new_err)?;
            apply_flat_or_toon_stains_to_scene(&mut sc, true);
            toon_scenes.push((lbl.clone(), sc));
        }
        let flank_scene = match tiled_flank.as_ref() {
            Some((a, tl)) => {
                let (mut sc, _) = a
                    .inner
                    .build_scene_mesh_for_style(StyleKind::Toon)
                    .map_err(PyValueError::new_err)?;
                apply_flat_or_toon_stains_to_scene(&mut sc, true);
                Some((sc, *tl))
            }
            None => None,
        };
        let toon_items: Vec<(String, &SceneMesh)> = toon_scenes
            .iter()
            .map(|(lbl, sc)| (lbl.clone(), sc))
            .collect();
        let flank_ref = flank_scene.as_ref().map(|(sc, tl)| (sc, *tl));
        render_toon_labeled_lineup_with_view(&toon_items, flank_ref, lineup_view)
            .map_err(PyValueError::new_err)?
    } else if eff_style == StyleKind::Realistic {
        let mut scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (lbl, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Realistic)
                .map_err(PyValueError::new_err)?;
            scenes.push((lbl.clone(), sc));
        }
        let flank_scene = match tiled_flank.as_ref() {
            Some((a, tl)) => {
                let (sc, _) = a
                    .inner
                    .build_scene_mesh_for_style(StyleKind::Realistic)
                    .map_err(PyValueError::new_err)?;
                Some((sc, *tl))
            }
            None => None,
        };
        let pbr_items: Vec<(String, &SceneMesh, i64)> = scenes
            .iter()
            .map(|(lbl, sc)| (lbl.clone(), sc, build_seed))
            .collect();
        let flank_ref = flank_scene.as_ref().map(|(sc, tl)| (sc, *tl, build_seed));
        render_pbr_labeled_lineup_with_view(
            &pbr_items,
            flank_ref,
            lineup_view,
            bake_quality,
            0.003,
        )
        .map_err(PyValueError::new_err)?
    } else if eff_style == StyleKind::Painted {
        let mut scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (lbl, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Painted)
                .map_err(PyValueError::new_err)?;
            scenes.push((lbl.clone(), sc));
        }
        let flank_scene = match tiled_flank.as_ref() {
            Some((a, tl)) => {
                let (sc, _) = a
                    .inner
                    .build_scene_mesh_for_style(StyleKind::Painted)
                    .map_err(PyValueError::new_err)?;
                Some((sc, *tl))
            }
            None => None,
        };
        let painted_items: Vec<(String, &SceneMesh, i64)> = scenes
            .iter()
            .map(|(lbl, sc)| (lbl.clone(), sc, build_seed))
            .collect();
        let flank_ref = flank_scene.as_ref().map(|(sc, tl)| (sc, *tl, build_seed));
        render_painted_labeled_lineup_with_view(
            &painted_items,
            flank_ref,
            lineup_view,
            bake_quality,
            0.003,
        )
        .map_err(PyValueError::new_err)?
    } else if eff_style == StyleKind::Neutral {
        let mut scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (lbl, a) in &items {
            let (sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Neutral)
                .map_err(PyValueError::new_err)?;
            let sc = match tiled_flank.as_ref() {
                Some((fa, tl)) => {
                    let (flank_sc, _) = fa
                        .inner
                        .build_scene_mesh_for_style(StyleKind::Neutral)
                        .map_err(PyValueError::new_err)?;
                    meshwright_core::tiling::build_tiled_scene(&sc, &flank_sc, *tl)
                }
                None => sc,
            };
            scenes.push((lbl.clone(), sc));
        }
        let view_str = match lineup_view {
            LineupView::Front => "front",
            LineupView::FrontLeft => "front left",
            LineupView::Top => "top",
        };
        render_neutral_labeled_lineup(&scenes, view_str, None).map_err(PyValueError::new_err)?
    } else {
        let mut scenes: Vec<(String, SceneMesh)> = Vec::with_capacity(items.len());
        for (lbl, a) in &items {
            let (mut sc, _) = a
                .inner
                .build_scene_mesh_for_style(StyleKind::Flat)
                .map_err(PyValueError::new_err)?;
            apply_flat_or_toon_stains_to_scene(&mut sc, false);
            scenes.push((lbl.clone(), sc));
        }
        let flank_scene = match tiled_flank.as_ref() {
            Some((a, tl)) => {
                let (mut sc, _) = a
                    .inner
                    .build_scene_mesh_for_style(StyleKind::Flat)
                    .map_err(PyValueError::new_err)?;
                apply_flat_or_toon_stains_to_scene(&mut sc, false);
                Some((sc, *tl))
            }
            None => None,
        };
        let refs: Vec<(String, &SceneMesh)> = scenes
            .iter()
            .map(|(lbl, sc)| (lbl.clone(), sc))
            .collect();
        let flank_ref = flank_scene.as_ref().map(|(sc, tl)| (sc, *tl));
        render_labeled_lineup_with_view(&refs, flank_ref, lineup_view)
            .map_err(PyValueError::new_err)?
    };
    let final_img = match beside_cfg.as_ref() {
        Some(b) => b.prepend_beside(&img),
        None => img,
    };
    let png = final_img.encode_png().map_err(PyRuntimeError::new_err)?;
    Ok(PyBytes::new(py, &png))
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyColor>()?;
    m.add_class::<PyImage>()?;
    m.add_class::<PyDeposit>()?;
    m.add_class::<PyCutout>()?;
    m.add_class::<PyMaterial>()?;
    m.add_class::<PyPainted>()?;
    m.add_class::<PyToon>()?;
    m.add_class::<look_py::PyLook>()?;
    m.add_class::<PyPalette>()?;
    m.add_class::<PyPoint>()?;
    m.add_class::<PyPath>()?;
    m.add_class::<PySocket>()?;
    m.add_class::<PyOpening>()?;
    m.add_class::<PyCourse>()?;
    m.add_class::<PyPart>()?;
    m.add_class::<PyGroup>()?;
    m.add_class::<PyAsset>()?;
    // Slice 29c: 2D shapes and mw.text(...) for engraving and embossing.
    m.add_class::<cuts_py::PyShape2D>()?;
    m.add_function(wrap_pyfunction!(cuts_py::text, m)?)?;
    m.add_class::<edit_py::PySelection>()?;
    m.add_function(wrap_pyfunction!(make_box, m)?)?;
    m.add_function(wrap_pyfunction!(lathe, m)?)?;
    m.add_function(wrap_pyfunction!(cylinder, m)?)?;
    m.add_function(wrap_pyfunction!(rod, m)?)?;
    m.add_function(wrap_pyfunction!(rock, m)?)?;
    m.add_function(wrap_pyfunction!(extrude, m)?)?;
    m.add_function(wrap_pyfunction!(path, m)?)?;
    m.add_function(wrap_pyfunction!(arc, m)?)?;
    m.add_function(wrap_pyfunction!(ring, m)?)?;
    m.add_function(wrap_pyfunction!(helix, m)?)?;
    m.add_function(wrap_pyfunction!(hang, m)?)?;
    m.add_function(wrap_pyfunction!(tube, m)?)?;
    m.add_function(wrap_pyfunction!(sweep, m)?)?;
    m.add_function(wrap_pyfunction!(circle, m)?)?;
    m.add_function(wrap_pyfunction!(rect, m)?)?;
    m.add_function(wrap_pyfunction!(opening, m)?)?;
    m.add_function(wrap_pyfunction!(course, m)?)?;
    m.add_function(wrap_pyfunction!(cutout_from, m)?)?;
    m.add_function(wrap_pyfunction!(_image_from_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_analyze_import_image, m)?)?;
    m.add_function(wrap_pyfunction!(material, m)?)?;
    m.add_function(wrap_pyfunction!(materials, m)?)?;
    m.add_function(wrap_pyfunction!(painted, m)?)?;
    m.add_function(wrap_pyfunction!(toon, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_look_from_json, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_look_mix, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_look_dials, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_look_broad_dials, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_look_shape_dials, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_render_look_rgb, m)?)?;
    m.add_function(wrap_pyfunction!(look_py::_run_look_lab, m)?)?;
    m.add_function(wrap_pyfunction!(near, m)?)?;
    m.add_function(wrap_pyfunction!(textures, m)?)?;
    m.add_function(wrap_pyfunction!(wall, m)?)?;
    m.add_function(wrap_pyfunction!(_boards, m)?)?;
    m.add_function(wrap_pyfunction!(_blocks, m)?)?;
    m.add_function(wrap_pyfunction!(_roof, m)?)?;
    m.add_function(wrap_pyfunction!(_derive_seed, m)?)?;
    m.add_function(wrap_pyfunction!(_set_core_build_seed, m)?)?;
    m.add_function(wrap_pyfunction!(socket, m)?)?;
    m.add_function(wrap_pyfunction!(group, m)?)?;
    m.add_function(wrap_pyfunction!(merge, m)?)?;
    m.add_function(wrap_pyfunction!(merge_by_bone, m)?)?;
    m.add_function(wrap_pyfunction!(asset, m)?)?;
    m.add_function(wrap_pyfunction!(_palette_from_dict, m)?)?;
    m.add_function(wrap_pyfunction!(_palette_from_json, m)?)?;
    m.add_function(wrap_pyfunction!(_build_asset_artifacts, m)?)?;
    register_rig_module(m)?;
    soft_py::register_soft_module(m)?;
    game_py::register_game_module(m)?;
    fit_py::register_fit_module(m)?;
    mesh_py::register(m)?;
    scatter_py::register(m)?;
    materials_py::register(m)?;
    organic_py::register_organic_module(m)?;
    plant_py::register_plant_module(m)?;
    duel_py::register_duel_module(m)?;
    findings_py::register_findings_module(m)?;
    cards_py::register_cards_module(m)?;
    deform_py::register_deform_module(m)?;
    terrain_py::register_terrain_module(m)?;
    rig33_py::register(m)?;
    locate_py::register(m)?;
    house_style_py::register(m)?;
    print_py::register(m)?;
    nest_py::register(m)?;
    person_py::register(m)?;
    apparel_py::register(m)?;
    m.add_function(wrap_pyfunction!(_render_lineup_png, m)?)?;
    m.add_function(wrap_pyfunction!(_render_labeled_lineup_png, m)?)?;
    m.add("ORIGIN", PyPoint::from_vec3(Vec3::ZERO))?;
    Ok(())
}
