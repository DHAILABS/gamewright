use meshwright_core::cloth::{ClothCorner, ClothEdge, ClothPinSpec, ClothSpec, CutEdgeShape};
use meshwright_core::curves::CurvePath;
use meshwright_core::material::MaterialSpec;
use meshwright_core::math::{Color, DetRng, Vec3};
use meshwright_core::scene::Part;
use meshwright_core::settle::{CoilSpec, ColliderTri};
use meshwright_core::stuffed::{StuffedInput, StuffedParams, StuffedSeam, StuffedTie};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt, PyList, PyString, PyTuple};

use crate::{
    current_build_seed, extract_2d_pairs, extract_bool, extract_color_and_material,
    extract_finite_f64, extract_optional_finite_f64, extract_optional_nonneg_f64,
    extract_optional_positive_f64, extract_optional_seed, extract_optional_sides,
    extract_optional_str, extract_point_like, extract_positive_finite_f64, extract_str,
    repr_short, type_name, PyGroup, PyPart, PyPath,
};

fn resolve_soft_seed(seed_opt: Option<i64>, name: &str) -> i64 {
    seed_opt.unwrap_or_else(|| DetRng::derive_seed(current_build_seed(), name))
}

fn extract_optional_color_and_material_with_default(
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    default_hex: &str,
) -> PyResult<(Color, Option<MaterialSpec>)> {
    let has_c = color.is_some_and(|o| !o.is_none());
    let has_m = material.is_some_and(|o| !o.is_none());
    if !has_c && !has_m {
        let c = Color::parse(default_hex).map_err(PyValueError::new_err)?;
        return Ok((c, None));
    }
    extract_color_and_material(color, material)
}

fn extract_steps(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let Some(o) = obj else {
        return Ok(None);
    };
    if o.is_none() {
        return Ok(None);
    }
    if o.is_instance_of::<PyString>() {
        let s = extract_str("steps", o)?;
        if s.trim().eq_ignore_ascii_case("auto") {
            return Ok(None);
        }
        return Err(PyValueError::new_err(format!(
            "steps: invalid string {s:?}; expected 'auto' or a positive integer"
        )));
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "steps: got {} {}; expected 'auto' or a positive int",
            type_name(o),
            repr_short(o)
        )));
    }
    let val: i64 = o.extract()?;
    if val < 1 {
        return Err(PyValueError::new_err(format!(
            "steps: invalid value {val}; must be >= 1"
        )));
    }
    Ok(Some(val as usize))
}

fn extract_stiffness(obj: Option<&Bound<'_, PyAny>>) -> PyResult<f64> {
    let Some(o) = obj else {
        return Ok(0.5);
    };
    if o.is_none() {
        return Ok(0.5);
    }
    if o.is_instance_of::<PyString>() {
        let s = extract_str("stiffness", o)?;
        return ClothSpec::parse_stiffness_preset(&s).map_err(PyValueError::new_err);
    }
    let v = extract_finite_f64("stiffness", o)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(PyValueError::new_err(format!(
            "stiffness: invalid value {v}; must be in [0.0, 1.0] or a material name"
        )));
    }
    Ok(v)
}

fn extract_uv_pair(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<[f64; 2]> {
    let items: Vec<Bound<'_, PyAny>> = if let Ok(t) = obj.downcast::<PyTuple>() {
        t.iter().collect()
    } else if let Ok(l) = obj.downcast::<PyList>() {
        l.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected a (u, v) tuple in [0, 1]",
            type_name(obj),
            repr_short(obj)
        )));
    };
    if items.len() != 2 {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: expected 2 values (u, v), got {}",
            items.len()
        )));
    }
    let u = extract_finite_f64(&format!("{arg_name}[0]"), &items[0])?;
    let v = extract_finite_f64(&format!("{arg_name}[1]"), &items[1])?;
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: invalid UV ({u}, {v}); values must be in [0.0, 1.0]"
        )));
    }
    Ok([u, v])
}

/// Collect collider triangles and names from `Part`, `Group`, or nested sequence of them.
/// Also returns `(has_ground, has_explicit_geometry)`.
pub(crate) fn extract_colliders_spec(
    arg_name: &str,
    obj: &Bound<'_, PyAny>,
    tris_out: &mut Vec<ColliderTri>,
    names_out: &mut Vec<String>,
) -> PyResult<(bool, bool)> {
    if obj.is_none() {
        return Ok((false, false));
    }
    if obj.is_instance_of::<PyString>() {
        let s = extract_str(arg_name, obj)?;
        let norm = s.trim().to_ascii_lowercase();
        if norm == "ground" || norm == "floor" {
            return Ok((true, false));
        }
        if norm == "none" {
            return Ok((false, false));
        }
        return Err(PyValueError::new_err(format!(
            "{arg_name}: unknown string {s:?}; expected 'ground', None, or a Part/Group"
        )));
    }
    if let Ok(part) = obj.extract::<PyRef<'_, PyPart>>() {
        let name = part
            .inner
            .name
            .clone()
            .unwrap_or_else(|| part.inner.kind.prefix().to_string());
        tris_out.extend(part.inner.extract_collider_tris(&name));
        if !names_out.contains(&name) {
            names_out.push(name);
        }
        return Ok((false, true));
    }
    if let Ok(group) = obj.extract::<PyRef<'_, PyGroup>>() {
        let name = group.inner.name.clone();
        tris_out.extend(group.inner.extract_collider_tris());
        if !names_out.contains(&name) {
            names_out.push(name);
        }
        return Ok((false, true));
    }
    if let Ok(list) = obj.downcast::<PyList>() {
        let mut ground = false;
        let mut geom = false;
        for item in list.iter() {
            let (g, m) = extract_colliders_spec(arg_name, &item, tris_out, names_out)?;
            ground |= g;
            geom |= m;
        }
        return Ok((ground, geom));
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        let mut ground = false;
        let mut geom = false;
        for item in tup.iter() {
            let (g, m) = extract_colliders_spec(arg_name, &item, tris_out, names_out)?;
            ground |= g;
            geom |= m;
        }
        return Ok((ground, geom));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected 'ground', None, Part, Group, or sequence",
        type_name(obj),
        repr_short(obj)
    )))
}

// ---------------------------------------------------------------------------
// Cloth method implementations delegated from `PyPart`
// ---------------------------------------------------------------------------

pub(crate) fn part_pin_impl(
    part: &Part,
    where_arg: &Bound<'_, PyAny>,
    at: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let at_single: Option<Vec3> = match at {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_point_like("at", o)?),
    };

    let mut pins = Vec::new();
    if where_arg.is_instance_of::<PyString>() {
        let s = extract_str("where", where_arg)?;
        if let Some(corner) = ClothCorner::parse(&s) {
            pins.push(ClothPinSpec::Corner {
                corner,
                target: at_single,
            });
        } else {
            let edge = ClothEdge::parse(&s).map_err(PyValueError::new_err)?;
            pins.push(ClothPinSpec::Edge {
                edge,
                target: at_single,
            });
        }
    } else if let Ok(tup) = where_arg.downcast::<PyTuple>() {
        if tup.len() == 2 && !tup.get_item(0)?.is_instance_of::<PyTuple>() && !tup.get_item(0)?.is_instance_of::<PyList>() && !tup.get_item(0)?.is_instance_of::<PyString>() {
            let uv = extract_uv_pair("where", where_arg)?;
            pins.push(ClothPinSpec::PointUv {
                u: uv[0],
                v: uv[1],
                target: at_single,
                is_ring: false,
            });
        } else {
            for item in tup.iter() {
                if item.is_instance_of::<PyString>() {
                    let s = extract_str("where", &item)?;
                    if let Some(corner) = ClothCorner::parse(&s) {
                        pins.push(ClothPinSpec::Corner { corner, target: None });
                    } else {
                        let edge = ClothEdge::parse(&s).map_err(PyValueError::new_err)?;
                        pins.push(ClothPinSpec::Edge { edge, target: None });
                    }
                } else {
                    let uv = extract_uv_pair("where", &item)?;
                    pins.push(ClothPinSpec::PointUv {
                        u: uv[0],
                        v: uv[1],
                        target: None,
                        is_ring: false,
                    });
                }
            }
        }
    } else if let Ok(list) = where_arg.downcast::<PyList>() {
        for item in list.iter() {
            if item.is_instance_of::<PyString>() {
                let s = extract_str("where", &item)?;
                if let Some(corner) = ClothCorner::parse(&s) {
                    pins.push(ClothPinSpec::Corner { corner, target: None });
                } else {
                    let edge = ClothEdge::parse(&s).map_err(PyValueError::new_err)?;
                    pins.push(ClothPinSpec::Edge { edge, target: None });
                }
            } else {
                let uv = extract_uv_pair("where", &item)?;
                pins.push(ClothPinSpec::PointUv {
                    u: uv[0],
                    v: uv[1],
                    target: None,
                    is_ring: false,
                });
            }
        }
    } else {
        return Err(PyTypeError::new_err(format!(
            "where: got {} {}; expected an edge name, corner name, (u, v) tuple, or list of pins",
            type_name(where_arg),
            repr_short(where_arg)
        )));
    }

    part.cloth_add_pins(pins).map_err(PyValueError::new_err)
}

pub(crate) fn part_pin_to_impl(
    part: &Part,
    target: &Bound<'_, PyAny>,
    along: Option<&Bound<'_, PyAny>>,
    every: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let along_edge = match along {
        None => ClothEdge::Top,
        Some(o) if o.is_none() => ClothEdge::Top,
        Some(o) => ClothEdge::parse(&extract_str("along", o)?).map_err(PyValueError::new_err)?,
    };
    let every_opt = extract_optional_positive_f64("every", every)?;
    let count_opt: Option<usize> = match count {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err("count: expected an int >= 2"));
            }
            let c: i64 = o.extract()?;
            if c < 2 {
                return Err(PyValueError::new_err("count: must be >= 2"));
            }
            Some(c as usize)
        }
    };

    let (bounds, name, tris) = if let Ok(p) = target.extract::<PyRef<'_, PyPart>>() {
        let nm = p
            .inner
            .name
            .clone()
            .unwrap_or_else(|| p.inner.kind.prefix().to_string());
        (p.inner.bounds(), nm.clone(), p.inner.extract_collider_tris(&nm))
    } else if let Ok(g) = target.extract::<PyRef<'_, PyGroup>>() {
        (g.inner.bounds(), g.inner.name.clone(), g.inner.extract_collider_tris())
    } else {
        return Err(PyTypeError::new_err(format!(
            "target: got {} {}; expected a Part or Group",
            type_name(target),
            repr_short(target)
        )));
    };

    part.cloth_pin_to(along_edge, every_opt, count_opt, bounds, name, tris)
        .map_err(PyValueError::new_err)
}

pub(crate) fn part_drape_over_impl(
    part: &Part,
    targets: &Bound<'_, PyTuple>,
) -> PyResult<Part> {
    if targets.is_empty() {
        return Err(PyValueError::new_err(
            "drape_over: pass at least one Part or Group to drape over",
        ));
    }
    let mut tris = Vec::new();
    let mut names = Vec::new();
    for item in targets.iter() {
        let _ = extract_colliders_spec("drape_over", &item, &mut tris, &mut names)?;
    }
    part.cloth_drape_over(tris, names)
        .map_err(PyValueError::new_err)
}

pub(crate) fn part_settle_impl(
    part: &Part,
    gravity: Option<&Bound<'_, PyAny>>,
    stiffness: Option<&Bound<'_, PyAny>>,
    wind: Option<&Bound<'_, PyAny>>,
    steps: Option<&Bound<'_, PyAny>>,
    floor: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let g = extract_optional_finite_f64("gravity", gravity, 1.0)?;
    let stiff = extract_stiffness(stiffness)?;
    let wind_vec = match wind {
        None => Vec3::ZERO,
        Some(o) if o.is_none() => Vec3::ZERO,
        Some(o) => extract_point_like("wind", o)?,
    };
    let steps_opt = extract_steps(steps)?;
    let floor_opt = match floor {
        None => Some(0.0),
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("floor", o)?),
    };
    part.cloth_settle(g, stiff, wind_vec, steps_opt, floor_opt)
        .map_err(PyValueError::new_err)
}

pub(crate) fn part_tear_impl(
    part: &Part,
    at: &Bound<'_, PyAny>,
    size: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let uv = extract_uv_pair("at", at)?;
    let sz = extract_optional_finite_f64("size", size, 0.08)?;
    let name = part.name.as_deref().unwrap_or("cloth");
    let sd = resolve_soft_seed(extract_optional_seed(seed)?, &format!("{name}_tear"));
    part.cloth_tear(uv, sz, sd).map_err(PyValueError::new_err)
}

pub(crate) fn part_fray_impl(
    part: &Part,
    edge: Option<&Bound<'_, PyAny>>,
    depth: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let e = match edge {
        None => ClothEdge::Bottom,
        Some(o) if o.is_none() => ClothEdge::Bottom,
        Some(o) => ClothEdge::parse(&extract_str("edge", o)?).map_err(PyValueError::new_err)?,
    };
    let d = extract_optional_finite_f64("depth", depth, 0.06)?;
    let name = part.name.as_deref().unwrap_or("cloth");
    let sd = resolve_soft_seed(extract_optional_seed(seed)?, &format!("{name}_fray"));
    part.cloth_fray(e, d, sd).map_err(PyValueError::new_err)
}

pub(crate) fn part_cut_edge_impl(
    part: &Part,
    edge: Option<&Bound<'_, PyAny>>,
    shape: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    depth: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let e = match edge {
        None => ClothEdge::Bottom,
        Some(o) if o.is_none() => ClothEdge::Bottom,
        Some(o) => ClothEdge::parse(&extract_str("edge", o)?).map_err(PyValueError::new_err)?,
    };
    let sh = match shape {
        None => CutEdgeShape::Tails,
        Some(o) if o.is_none() => CutEdgeShape::Tails,
        Some(o) => CutEdgeShape::parse(&extract_str("shape", o)?).map_err(PyValueError::new_err)?,
    };
    let cnt: usize = match count {
        None => 2,
        Some(o) if o.is_none() => 2,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err("count: expected a positive int"));
            }
            let c: i64 = o.extract()?;
            if c < 1 {
                return Err(PyValueError::new_err("count: must be >= 1"));
            }
            c as usize
        }
    };
    let d_opt = extract_optional_positive_f64("depth", depth)?;
    part.cloth_cut_edge(e, sh, cnt, d_opt)
        .map_err(PyValueError::new_err)
}

// ---------------------------------------------------------------------------
// Top-level Python functions (`cloth`, `stuffed`, `_path_coil`, `rope`)
// ---------------------------------------------------------------------------

#[pyfunction(signature = (width, height, *, thickness=None, density=None, color=None, material=None, seed=None, name=None))]
#[allow(clippy::too_many_arguments)]
pub fn cloth(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    thickness: Option<&Bound<'_, PyAny>>,
    density: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let t = extract_optional_finite_f64("thickness", thickness, 0.004)?;
    let d = extract_optional_finite_f64("density", density, 0.04)?;
    let (col, mat_opt) = extract_optional_color_and_material_with_default(color, material, "#d4cab8")?;
    let name_opt = extract_optional_str("name", name)?;
    let seed_name = name_opt.as_deref().unwrap_or("cloth");
    let sd = resolve_soft_seed(extract_optional_seed(seed)?, seed_name);
    let mut inner = Part::new_cloth(w, h, t, d, col, sd, name_opt).map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (shape, fill=None, *, thickness=None, tie=None, open=None, seam=None, slump=None, settle_on=None, steps=None, color=None, material=None, seed=None, name=None))]
#[allow(clippy::too_many_arguments)]
pub fn stuffed(
    shape: &Bound<'_, PyAny>,
    fill: Option<&Bound<'_, PyAny>>,
    thickness: Option<&Bound<'_, PyAny>>,
    tie: Option<&Bound<'_, PyAny>>,
    open: Option<&Bound<'_, PyAny>>,
    seam: Option<&Bound<'_, PyAny>>,
    slump: Option<&Bound<'_, PyAny>>,
    settle_on: Option<&Bound<'_, PyAny>>,
    steps: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let fill_val = extract_optional_finite_f64("fill", fill, 0.85)?;
    let open_b = extract_bool("open", open, false)?;
    let slump_val = extract_optional_finite_f64("slump", slump, 0.5)?;
    let tie_opt = match tie {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(StuffedTie::parse(&extract_str("tie", o)?).map_err(PyValueError::new_err)?),
    };
    let steps_opt = extract_steps(steps)?;
    let name_opt = extract_optional_str("name", name)?;

    // Resolve input shape (3D Part OR 2D outline) and inherited color/material
    let (input, default_seam, inherited_col, inherited_mat, inherited_name) =
        if let Ok(p) = shape.extract::<PyRef<'_, PyPart>>() {
            (
                StuffedInput::Box3D {
                    bounds: p.inner.bounds(),
                },
                StuffedSeam::Side,
                Some(p.inner.color.clone()),
                p.inner.material.clone(),
                p.inner.name.clone(),
            )
        } else {
            let pts = extract_2d_pairs("shape", "(x, z)", shape)?;
            let thick = extract_optional_finite_f64("thickness", thickness, 0.12)?;
            (
                StuffedInput::Outline2D {
                    points: pts,
                    thickness: thick,
                },
                StuffedSeam::Perimeter,
                None,
                None,
                None,
            )
        };

    let seam_val = match seam {
        None => default_seam,
        Some(o) if o.is_none() => StuffedSeam::None,
        Some(o) => StuffedSeam::parse(&extract_str("seam", o)?).map_err(PyValueError::new_err)?,
    };

    let mut colliders = Vec::new();
    let mut collider_names = Vec::new();
    let settle_on_ground = match settle_on {
        None => true, // default: "ground"
        Some(o) if o.is_none() => false,
        Some(o) => {
            let (has_ground, _has_geom) =
                extract_colliders_spec("settle_on", o, &mut colliders, &mut collider_names)?;
            has_ground
        }
    };

    let has_c = color.is_some_and(|o| !o.is_none());
    let has_m = material.is_some_and(|o| !o.is_none());
    let (col, mat_opt) = if has_c || has_m {
        extract_color_and_material(color, material)?
    } else if let Some(im) = inherited_mat {
        (im.preview_color(), Some(im))
    } else if let Some(ic) = inherited_col {
        (ic, None)
    } else {
        (
            Color::parse("#cbbda4").map_err(PyValueError::new_err)?,
            None,
        )
    };

    let final_name = name_opt.or(inherited_name);
    let seed_name = final_name.as_deref().unwrap_or("stuffed");
    let sd = resolve_soft_seed(extract_optional_seed(seed)?, seed_name);

    let params = StuffedParams {
        input,
        fill: fill_val,
        tie: tie_opt,
        open: open_b,
        seam: seam_val,
        slump: slump_val,
        settle_on_ground,
        colliders,
        collider_names,
        steps: steps_opt,
        seed: sd,
    };
    let mut inner = Part::new_stuffed(&params, col, final_name).map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

#[pyfunction(signature = (*, turns=None, radius=None, rise=None, lying_on=None, hung_on=None, about=None, center=None, rope_radius=None, seed=None))]
#[allow(clippy::too_many_arguments)]
pub fn _path_coil(
    turns: Option<&Bound<'_, PyAny>>,
    radius: Option<&Bound<'_, PyAny>>,
    rise: Option<&Bound<'_, PyAny>>,
    lying_on: Option<&Bound<'_, PyAny>>,
    hung_on: Option<&Bound<'_, PyAny>>,
    about: Option<&Bound<'_, PyAny>>,
    center: Option<&Bound<'_, PyAny>>,
    rope_radius: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPath> {
    let t = extract_optional_finite_f64("turns", turns, 4.0)?;
    let r = extract_optional_finite_f64("radius", radius, 0.18)?;
    let rs = extract_optional_finite_f64("rise", rise, 0.0)?;
    let rr = extract_optional_finite_f64("rope_radius", rope_radius, 0.012)?;

    let (base_y, default_cx, default_cz) = match lying_on {
        None => (0.0, 0.0, 0.0),
        Some(o) if o.is_none() => (0.0, 0.0, 0.0),
        Some(o) if o.is_instance_of::<PyString>() => {
            let s = extract_str("lying_on", o)?;
            if s.trim().eq_ignore_ascii_case("ground") || s.trim().eq_ignore_ascii_case("floor") {
                (0.0, 0.0, 0.0)
            } else {
                return Err(PyValueError::new_err(format!(
                    "lying_on: unknown string {s:?}; expected 'ground', a height float, or a Part/Group"
                )));
            }
        }
        Some(o) => {
            if let Ok(p) = o.extract::<PyRef<'_, PyPart>>() {
                let b = p.inner.bounds();
                let c = b.center();
                (b.max.y, c.x, c.z)
            } else if let Ok(g) = o.extract::<PyRef<'_, PyGroup>>() {
                let b = g.inner.bounds();
                let c = b.center();
                (b.max.y, c.x, c.z)
            } else {
                (extract_finite_f64("lying_on", o)?, 0.0, 0.0)
            }
        }
    };

    let center_xz = match center {
        None => [default_cx, default_cz],
        Some(o) if o.is_none() => [default_cx, default_cz],
        Some(o) => {
            // Accept Point, (x, y, z), or (x, z)
            if let Ok(pt) = extract_point_like("center", o) {
                [pt.x, pt.z]
            } else if let Ok(tup) = o.downcast::<PyTuple>() {
                if tup.len() == 2 {
                    [
                        extract_finite_f64("center[0]", &tup.get_item(0)?)?,
                        extract_finite_f64("center[1]", &tup.get_item(1)?)?,
                    ]
                } else {
                    return Err(PyValueError::new_err(
                        "center: expected a Point, (x, y, z), or (x, z)",
                    ));
                }
            } else {
                return Err(PyTypeError::new_err(
                    "center: expected a Point, (x, y, z), or (x, z)",
                ));
            }
        }
    };

    let hung_on_anchor: Option<[f64; 3]> = match hung_on {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if let Ok(p) = o.extract::<PyRef<'_, PyPart>>() {
                let b = p.inner.bounds();
                let c = b.center();
                Some([c.x, b.max.y, c.z])
            } else if let Ok(g) = o.extract::<PyRef<'_, PyGroup>>() {
                let b = g.inner.bounds();
                let c = b.center();
                Some([c.x, b.max.y, c.z])
            } else {
                let pt = extract_point_like("hung_on", o)?;
                Some([pt.x, pt.y, pt.z])
            }
        }
    };

    let hang_axis = match about {
        None => [0.0, 0.0, 1.0],
        Some(o) if o.is_none() => [0.0, 0.0, 1.0],
        Some(o) => {
            let s = extract_str("about", o)?;
            match s.trim().to_ascii_lowercase().as_str() {
                "front" | "+z" | "z" => [0.0, 0.0, 1.0],
                "back" | "-z" => [0.0, 0.0, -1.0],
                "left" | "+x" | "x" => [1.0, 0.0, 0.0],
                "right" | "-x" => [-1.0, 0.0, 0.0],
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "about: unknown axis {s:?}; expected 'front', 'back', 'left', or 'right'"
                    )));
                }
            }
        }
    };

    let sd = resolve_soft_seed(extract_optional_seed(seed)?, "coil");
    let spec = CoilSpec {
        turns: t,
        outer_radius: r,
        rise: rs,
        base_y,
        center_xz,
        rope_radius_hint: rr,
        hung_on: hung_on_anchor,
        hang_axis,
        seed: sd,
    };
    let inner = CurvePath::new_coil(spec).map_err(PyValueError::new_err)?;
    Ok(PyPath { inner })
}

fn extract_pin_ends(obj: Option<&Bound<'_, PyAny>>) -> PyResult<(bool, bool)> {
    let Some(o) = obj else {
        return Ok((true, true));
    };
    if o.is_none() {
        return Ok((true, true));
    }
    if o.is_instance_of::<PyBool>() {
        let b: bool = o.extract()?;
        return Ok((b, b));
    }
    if let Ok(tup) = o.downcast::<PyTuple>() {
        if tup.len() == 2 {
            let a = extract_bool("pin_ends[0]", Some(&tup.get_item(0)?), true)?;
            let b = extract_bool("pin_ends[1]", Some(&tup.get_item(1)?), true)?;
            return Ok((a, b));
        }
    }
    Err(PyTypeError::new_err(
        "pin_ends: expected a bool or (bool, bool) tuple",
    ))
}

fn extract_curve_path_or_points(obj: &Bound<'_, PyAny>) -> PyResult<CurvePath> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPath>>() {
        return Ok(p.inner.clone());
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(list) = obj.downcast::<PyList>() {
        list.iter().collect()
    } else if let Ok(tup) = obj.downcast::<PyTuple>() {
        tup.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "path: got {} {}; expected a meshwright.Path or sequence of 3D points",
            type_name(obj),
            repr_short(obj)
        )));
    };
    let mut pts = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        pts.push(extract_point_like(&format!("points[{i}]"), item)?);
    }
    CurvePath::from_points(pts, true, false).map_err(PyValueError::new_err)
}

#[pyfunction(signature = (path, radius, *, twist=None, settle=None, slack=None, over=None, drape_over=None, settle_on=None, pin_ends=None, gravity=None, steps=None, sides=None, cap=None, caps=None, color=None, material=None, seed=None, name=None))]
#[allow(clippy::too_many_arguments)]
pub fn rope(
    path: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    twist: Option<&Bound<'_, PyAny>>,
    settle: Option<&Bound<'_, PyAny>>,
    slack: Option<&Bound<'_, PyAny>>,
    over: Option<&Bound<'_, PyAny>>,
    drape_over: Option<&Bound<'_, PyAny>>,
    settle_on: Option<&Bound<'_, PyAny>>,
    pin_ends: Option<&Bound<'_, PyAny>>,
    gravity: Option<&Bound<'_, PyAny>>,
    steps: Option<&Bound<'_, PyAny>>,
    sides: Option<&Bound<'_, PyAny>>,
    cap: Option<&Bound<'_, PyAny>>,
    caps: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let cp = extract_curve_path_or_points(path)?;
    let r = extract_positive_finite_f64("radius", radius)?;
    let tw = extract_optional_nonneg_f64("twist", twist)?.unwrap_or(0.0);
    let settle_b = extract_bool("settle", settle, false)?;
    let slack_val = extract_optional_nonneg_f64("slack", slack)?.unwrap_or(0.0);
    let g = extract_optional_finite_f64("gravity", gravity, 1.0)?;
    let steps_opt = extract_steps(steps)?;
    let (pin_start, pin_end) = extract_pin_ends(pin_ends)?;
    let sides_opt = extract_optional_sides(sides)?;
    let caps_b = match (cap, caps) {
        (Some(c), _) if !c.is_none() => extract_bool("cap", Some(c), true)?,
        (_, Some(c)) if !c.is_none() => extract_bool("caps", Some(c), true)?,
        _ => true,
    };
    let (col, mat_opt) =
        extract_optional_color_and_material_with_default(color, material, "#b39b74")?;
    let name_opt = extract_optional_str("name", name)?;
    let seed_name = name_opt.as_deref().unwrap_or("rope");
    let sd = resolve_soft_seed(extract_optional_seed(seed)?, seed_name);

    let mut colliders = Vec::new();
    let mut collider_names = Vec::new();
    let mut has_ground = true;
    let mut has_explicit_geom = false;

    if let Some(so) = settle_on {
        if so.is_none() {
            has_ground = false;
        } else {
            let (g_flag, m_flag) =
                extract_colliders_spec("settle_on", so, &mut colliders, &mut collider_names)?;
            has_ground = g_flag;
            has_explicit_geom |= m_flag;
        }
    }
    if let Some(ov) = over {
        if !ov.is_none() {
            let (g_flag, m_flag) =
                extract_colliders_spec("over", ov, &mut colliders, &mut collider_names)?;
            has_ground |= g_flag;
            has_explicit_geom |= m_flag;
        }
    }
    if let Some(dv) = drape_over {
        if !dv.is_none() {
            let (g_flag, m_flag) =
                extract_colliders_spec("drape_over", dv, &mut colliders, &mut collider_names)?;
            has_ground |= g_flag;
            has_explicit_geom |= m_flag;
        }
    }

    let floor_y = if has_ground { Some(0.0) } else { None };
    let auto_scene_collide = settle_b && !has_explicit_geom;

    let mut inner = Part::new_rope(
        &cp,
        r,
        tw,
        settle_b,
        slack_val,
        g,
        steps_opt,
        pin_start,
        pin_end,
        floor_y,
        colliders,
        collider_names,
        auto_scene_collide,
        sides_opt,
        caps_b,
        col,
        sd,
        name_opt,
    )
    .map_err(PyValueError::new_err)?;
    if let Some(m) = mat_opt {
        inner = inner.apply_material(m);
    }
    Ok(PyPart { inner })
}

pub(crate) fn register_soft_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(cloth, m)?)?;
    m.add_function(wrap_pyfunction!(stuffed, m)?)?;
    m.add_function(wrap_pyfunction!(_path_coil, m)?)?;
    m.add_function(wrap_pyfunction!(rope, m)?)?;
    Ok(())
}
