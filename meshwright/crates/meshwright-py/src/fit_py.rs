//! Slice 9b PyO3 bindings: `face_point`, `seat`, `flush`, `surface_at`, `chip(count, ...)`,
//! `wrap`, `expect_contact`, `expect_gap`, `expect_within`, `allow_overlap`, `allow`.

use std::sync::Mutex;

use meshwright_core::chip::{chip_group_irregular, chip_part_irregular, ChipEdges};
use meshwright_core::expect::{AllowanceSpec, ExpectRef, ExpectationSpec, GapAxis};
use meshwright_core::fit::{
    build_wrap_part, flush_group_in_triangles, flush_part_in_triangles, group_face_point,
    parse_face_direction, part_face_point, part_surface_at, seat_group_on_triangles,
    seat_part_on_triangles, SeatTarget,
};
use meshwright_core::math::{Aabb, Color, Direction};
use meshwright_core::scene::{Group, Part, SceneNode, Triangle};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt, PyList, PyString, PyTuple};

use crate::{
    current_build_seed, extract_color, extract_finite_f64, extract_optional_finite_f64,
    extract_optional_material, extract_optional_nonneg_f64, extract_optional_positive_f64,
    extract_optional_seed, extract_optional_str, extract_point_like, extract_positive_finite_f64,
    extract_required_direction, extract_str, repr_short, type_name, PyGroup, PyPart, PyPoint,
};

static PENDING_CHECKS: Mutex<(Vec<ExpectationSpec>, Vec<AllowanceSpec>)> =
    Mutex::new((Vec::new(), Vec::new()));

pub(crate) fn push_pending_expectation(spec: ExpectationSpec) {
    if let Ok(mut guard) = PENDING_CHECKS.lock() {
        guard.0.push(spec);
    }
}

pub(crate) fn push_pending_allowance(spec: AllowanceSpec) {
    if let Ok(mut guard) = PENDING_CHECKS.lock() {
        guard.1.push(spec);
    }
}

pub(crate) fn drain_pending_checks() -> (Vec<ExpectationSpec>, Vec<AllowanceSpec>) {
    if let Ok(mut guard) = PENDING_CHECKS.lock() {
        let exps = std::mem::take(&mut guard.0);
        let allows = std::mem::take(&mut guard.1);
        (exps, allows)
    } else {
        (Vec::new(), Vec::new())
    }
}

/// Slice 39c: pending checks set aside while a library asset builds inside another script, so the
/// inner `mw.asset(...)` does not take the outer script's `mw.allow` and `mw.expect_*` calls.
type PendingChecks = (Vec<ExpectationSpec>, Vec<AllowanceSpec>);
static STASHED_CHECKS: Mutex<Vec<PendingChecks>> = Mutex::new(Vec::new());

/// Set the pending checks aside (a stack, for library assets inside library assets).
#[pyfunction]
pub(crate) fn _stash_pending_checks() {
    let taken = drain_pending_checks();
    if let Ok(mut st) = STASHED_CHECKS.lock() {
        st.push(taken);
    }
}

/// Put the checks set aside by the last `_stash_pending_checks` back in front of any pending now.
#[pyfunction]
pub(crate) fn _unstash_pending_checks() {
    let saved = STASHED_CHECKS.lock().ok().and_then(|mut st| st.pop());
    if let Some((mut exps, mut allows)) = saved {
        if let Ok(mut guard) = PENDING_CHECKS.lock() {
            exps.append(&mut guard.0);
            allows.append(&mut guard.1);
            guard.0 = exps;
            guard.1 = allows;
        }
    }
}

#[pyfunction]
pub(crate) fn _reset_pending_checks() {
    if let Ok(mut st) = STASHED_CHECKS.lock() {
        st.clear();
    }
    // Slice 29c: notes left by cuts (warnings, drilled holes) wait with the checks.
    meshwright_core::cuts::reset_notes();
    crate::nest_py::reset();
    if let Ok(mut guard) = PENDING_CHECKS.lock() {
        guard.0.clear();
        guard.1.clear();
    }
}

#[pyclass(name = "Expectation", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyExpectation {
    pub(crate) inner: ExpectationSpec,
}

#[pymethods]
impl PyExpectation {
    fn __repr__(&self) -> String {
        format!("Expectation({:?})", self.inner)
    }
}

#[pyclass(name = "Allowance", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyAllowance {
    pub(crate) inner: AllowanceSpec,
}

#[pymethods]
impl PyAllowance {
    fn __repr__(&self) -> String {
        format!(
            "Allowance(check={:?}, parts={:?}, reason={:?})",
            self.inner.check, self.inner.parts, self.inner.reason
        )
    }
}

// =========================================================================
// Helpers for extracting targets, UV pairs, and shape references
// =========================================================================

fn extract_uv(obj: Option<&Bound<'_, PyAny>>) -> PyResult<(f64, f64)> {
    let Some(o) = obj else {
        return Ok((0.5, 0.5));
    };
    if o.is_none() {
        return Ok((0.5, 0.5));
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(tup) = o.downcast::<PyTuple>() {
        tup.iter().collect()
    } else if let Ok(list) = o.downcast::<PyList>() {
        list.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "uv: got {} {}; expected a (u, v) tuple of two floats in [0, 1]",
            type_name(o),
            repr_short(o)
        )));
    };
    if items.len() != 2 {
        return Err(PyValueError::new_err(format!(
            "uv: expected 2 coordinates (u, v), got {}",
            items.len()
        )));
    }
    let u = extract_finite_f64("uv[0]", &items[0])?;
    let v = extract_finite_f64("uv[1]", &items[1])?;
    Ok((u, v))
}

fn collect_node_tris(
    node: &SceneNode,
    out: &mut Vec<Triangle>,
    bounds: &mut Option<Aabb>,
    any_smooth: &mut bool,
) {
    match node {
        SceneNode::Part(p) => {
            let pm = p.build_mesh(
                p.name.clone().unwrap_or_else(|| "part".to_string()),
                String::new(),
            );
            *any_smooth |= pm.is_smooth;
            if !pm.triangles.is_empty() {
                *bounds = Some(match *bounds {
                    Some(b) => b.union(pm.bounds),
                    None => pm.bounds,
                });
                out.extend_from_slice(&pm.triangles);
            }
        }
        SceneNode::Group(g) => {
            for ch in &g.children {
                collect_node_tris(ch, out, bounds, any_smooth);
            }
        }
        SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
    }
}

fn extract_target_triangles(
    arg_name: &str,
    obj: &Bound<'_, PyAny>,
) -> PyResult<(Vec<Triangle>, Aabb, bool, String)> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        let label = p.inner.name.clone().unwrap_or_else(|| "part".to_string());
        let pm = p.inner.build_mesh(label.clone(), String::new());
        if pm.triangles.is_empty() {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: target part '{label}' has no geometry"
            )));
        }
        return Ok((pm.triangles, pm.bounds, pm.is_smooth, label));
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        let label = g.inner.name.clone();
        let mut tris = Vec::new();
        let mut bounds = None;
        let mut any_smooth = false;
        for ch in &g.inner.children {
            collect_node_tris(ch, &mut tris, &mut bounds, &mut any_smooth);
        }
        let Some(b) = bounds else {
            return Err(PyValueError::new_err(format!(
                "{arg_name}: target group '{label}' has no geometry"
            )));
        };
        return Ok((tris, b, any_smooth, label));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a Part or Group",
        type_name(obj),
        repr_short(obj)
    )))
}

fn extract_seat_target(
    at: Option<&Bound<'_, PyAny>>,
    uv: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
) -> PyResult<SeatTarget> {
    let Some(at_obj) = at else {
        let uv_v = extract_uv(uv)?;
        return Ok(SeatTarget::Face {
            face: Direction::Up,
            uv: uv_v,
        });
    };
    if at_obj.is_none() {
        let uv_v = extract_uv(uv)?;
        return Ok(SeatTarget::Face {
            face: Direction::Up,
            uv: uv_v,
        });
    }
    if at_obj.is_instance_of::<PyString>() {
        let s = extract_str("at", at_obj)?;
        let face = parse_face_direction(&s).map_err(PyValueError::new_err)?;
        let uv_v = extract_uv(uv)?;
        return Ok(SeatTarget::Face { face, uv: uv_v });
    }
    let pt = extract_point_like("at", at_obj)?;
    let ray_dir = match along {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyString>() {
                let d = extract_required_direction("along", o)?;
                Some(d.unit_vec())
            } else {
                let v = extract_point_like("along", o)?;
                if v.length_sq() < 1e-12 {
                    return Err(PyValueError::new_err("along: vector must be non-zero"));
                }
                Some(v.normalize())
            }
        }
    };
    Ok(SeatTarget::PointRay {
        point: pt,
        along: ray_dir,
    })
}

fn extract_seat_axis(axis: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Direction>> {
    let Some(o) = axis else {
        return Ok(Some(Direction::Up));
    };
    if o.is_none() {
        return Ok(None);
    }
    let s = extract_str("axis", o)?;
    let norm = s.trim().to_ascii_lowercase();
    if norm == "none" || norm == "keep" {
        return Ok(None);
    }
    let d = parse_face_direction(&s).map_err(PyValueError::new_err)?;
    Ok(Some(d))
}

fn collect_group_part_names(g: &Group, out: &mut Vec<String>) {
    for ch in &g.children {
        match ch {
            SceneNode::Part(p) => {
                if let Some(ref n) = p.name {
                    out.push(n.clone());
                }
            }
            SceneNode::Group(sg) => collect_group_part_names(sg, out),
            _ => {}
        }
    }
}

fn extract_expect_ref(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<ExpectRef> {
    if obj.is_instance_of::<PyString>() {
        let name = extract_str(arg_name, obj)?;
        return Ok(ExpectRef::from_name(name));
    }
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        return Ok(ExpectRef::from_part(&p.inner));
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        return Ok(ExpectRef::from_group(&g.inner));
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a Part, Group, or part name str",
        type_name(obj),
        repr_short(obj)
    )))
}

fn extract_allow_part_names(arg_name: &str, obj: &Bound<'_, PyAny>) -> PyResult<Vec<String>> {
    if obj.is_instance_of::<PyString>() {
        return Ok(vec![extract_str(arg_name, obj)?]);
    }
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        let n = p.inner.name.clone().ok_or_else(|| {
            PyValueError::new_err(format!(
                "{arg_name}: Part must have a name (pass name=...) to reference it in an allowance"
            ))
        })?;
        return Ok(vec![n]);
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        let mut names = Vec::new();
        collect_group_part_names(&g.inner, &mut names);
        if names.is_empty() {
            names.push(g.inner.name.clone());
        }
        return Ok(names);
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a Part, Group, or part name str",
        type_name(obj),
        repr_short(obj)
    )))
}

// =========================================================================
// Method implementations for PyPart and PyGroup
// =========================================================================

pub(crate) fn part_face_point_py(
    part: &Part,
    face: &Bound<'_, PyAny>,
    uv: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPoint> {
    let face_s = extract_str("face", face)?;
    let dir = parse_face_direction(&face_s).map_err(PyValueError::new_err)?;
    let uv_v = extract_uv(uv)?;
    let sp = part_face_point(part, dir, uv_v).map_err(PyValueError::new_err)?;
    Ok(PyPoint::with_normal(sp.point, sp.normal))
}

pub(crate) fn group_face_point_py(
    group: &Group,
    face: &Bound<'_, PyAny>,
    uv: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPoint> {
    let face_s = extract_str("face", face)?;
    let dir = parse_face_direction(&face_s).map_err(PyValueError::new_err)?;
    let uv_v = extract_uv(uv)?;
    let sp = group_face_point(group, dir, uv_v).map_err(PyValueError::new_err)?;
    Ok(PyPoint::with_normal(sp.point, sp.normal))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn part_seat_py(
    part: &Part,
    on: &Bound<'_, PyAny>,
    at: Option<&Bound<'_, PyAny>>,
    uv: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
    axis: Option<&Bound<'_, PyAny>>,
    clearance: Option<&Bound<'_, PyAny>>,
    spin: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let (target_tris, target_bounds, target_smooth, _label) = extract_target_triangles("on", on)?;
    let target = extract_seat_target(at, uv, along)?;
    let axis_opt = extract_seat_axis(axis)?;
    let clr = extract_optional_finite_f64("clearance", clearance, 0.0)?;
    let spin_deg = extract_optional_finite_f64("spin", spin, 0.0)?;
    let inner = seat_part_on_triangles(
        part,
        &target_tris,
        target_bounds,
        target_smooth,
        target,
        axis_opt,
        clr,
        spin_deg,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn group_seat_py(
    group: &Group,
    on: &Bound<'_, PyAny>,
    at: Option<&Bound<'_, PyAny>>,
    uv: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
    axis: Option<&Bound<'_, PyAny>>,
    clearance: Option<&Bound<'_, PyAny>>,
    spin: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyGroup> {
    let (target_tris, target_bounds, target_smooth, _label) = extract_target_triangles("on", on)?;
    let target = extract_seat_target(at, uv, along)?;
    let axis_opt = extract_seat_axis(axis)?;
    let clr = extract_optional_finite_f64("clearance", clearance, 0.0)?;
    let spin_deg = extract_optional_finite_f64("spin", spin, 0.0)?;
    let inner = seat_group_on_triangles(
        group,
        &target_tris,
        target_bounds,
        target_smooth,
        target,
        axis_opt,
        clr,
        spin_deg,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

pub(crate) fn part_flush_py(
    part: &Part,
    in_: &Bound<'_, PyAny>,
    inset: Option<&Bound<'_, PyAny>>,
    gap: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let (target_tris, target_bounds, _smooth, label) = extract_target_triangles("in_", in_)?;
    let inset_m = extract_optional_finite_f64("inset", inset, 0.0)?;
    let gap_m = extract_optional_nonneg_f64("gap", gap)?.unwrap_or(0.0);
    if let Some(at_o) = at.filter(|o| !o.is_none()) {
        let s = extract_str("at", at_o)?;
        let face = parse_face_direction(&s).map_err(PyValueError::new_err)?;
        let inner =
            flush_part_in_triangles(part, &target_tris, target_bounds, &label, inset_m, gap_m, face)
                .map_err(PyValueError::new_err)?;
        return Ok(PyPart { inner });
    }
    let try_faces = [
        Direction::Front,
        Direction::Back,
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ];
    let mut last_err = None;
    for face in try_faces {
        match flush_part_in_triangles(part, &target_tris, target_bounds, &label, inset_m, gap_m, face)
        {
            Ok(inner) => return Ok(PyPart { inner }),
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }
    }
    Err(PyValueError::new_err(
        last_err.unwrap_or_else(|| format!("flush: no opening found in '{label}'")),
    ))
}

pub(crate) fn group_flush_py(
    group: &Group,
    in_: &Bound<'_, PyAny>,
    inset: Option<&Bound<'_, PyAny>>,
    gap: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyGroup> {
    let (target_tris, target_bounds, _smooth, label) = extract_target_triangles("in_", in_)?;
    let inset_m = extract_optional_finite_f64("inset", inset, 0.0)?;
    let gap_m = extract_optional_nonneg_f64("gap", gap)?.unwrap_or(0.0);
    if let Some(at_o) = at.filter(|o| !o.is_none()) {
        let s = extract_str("at", at_o)?;
        let face = parse_face_direction(&s).map_err(PyValueError::new_err)?;
        let inner = flush_group_in_triangles(
            group,
            &target_tris,
            target_bounds,
            &label,
            inset_m,
            gap_m,
            face,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyGroup { inner });
    }
    let try_faces = [
        Direction::Front,
        Direction::Back,
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ];
    let mut last_err = None;
    for face in try_faces {
        match flush_group_in_triangles(
            group,
            &target_tris,
            target_bounds,
            &label,
            inset_m,
            gap_m,
            face,
        ) {
            Ok(inner) => return Ok(PyGroup { inner }),
            Err(e) => {
                if last_err.is_none() {
                    last_err = Some(e);
                }
            }
        }
    }
    Err(PyValueError::new_err(
        last_err.unwrap_or_else(|| format!("flush: no opening found in '{label}'")),
    ))
}

pub(crate) fn part_surface_at_py(
    part: &Part,
    t: &Bound<'_, PyAny>,
    angle: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPoint> {
    let frac = extract_finite_f64("t", t)?;
    let ang_deg = extract_optional_finite_f64("angle", angle, 0.0)?;
    let sp = part_surface_at(part, frac, ang_deg).map_err(PyValueError::new_err)?;
    Ok(PyPoint::with_normal(sp.point, sp.normal))
}

fn is_irregular_chip_call(
    amount: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    size: Option<&Bound<'_, PyAny>>,
    edges: Option<&Bound<'_, PyAny>>,
    corners: Option<&Bound<'_, PyAny>>,
) -> bool {
    if count.is_some() || size.is_some() || edges.is_some() {
        return true;
    }
    if corners.is_some() {
        return false;
    }
    if let Some(a) = amount {
        if !a.is_instance_of::<PyBool>() && a.is_instance_of::<PyInt>() {
            return true;
        }
    }
    false
}

fn extract_irregular_chip_args(
    amount: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    size: Option<&Bound<'_, PyAny>>,
    edges: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<(usize, f64, Option<i64>, ChipEdges)> {
    let cnt_obj = count.or(amount).ok_or_else(|| {
        PyTypeError::new_err("chip: expected count (int) or amount (float)")
    })?;
    if cnt_obj.is_instance_of::<PyBool>() || !cnt_obj.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "count: got {} {}; expected a non-negative int",
            type_name(cnt_obj),
            repr_short(cnt_obj)
        )));
    }
    let cnt_i64: i64 = cnt_obj.extract()?;
    if cnt_i64 < 0 {
        return Err(PyValueError::new_err(format!(
            "count: invalid value {cnt_i64}; must be >= 0"
        )));
    }
    let size_m = match size {
        None => 0.02,
        Some(o) if o.is_none() => 0.02,
        Some(o) => extract_positive_finite_f64("size", o)?,
    };
    let seed_opt = extract_optional_seed(seed)?;
    let edges_v = match extract_optional_str("edges", edges)? {
        None => ChipEdges::Corners,
        Some(s) => ChipEdges::parse(&s).map_err(PyValueError::new_err)?,
    };
    Ok((cnt_i64 as usize, size_m, seed_opt, edges_v))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn part_chip_py(
    part: &Part,
    amount: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    size: Option<&Bound<'_, PyAny>>,
    edges: Option<&Bound<'_, PyAny>>,
    corners: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    if is_irregular_chip_call(amount, count, size, edges, corners) {
        let (cnt, size_m, seed_opt, edges_v) =
            extract_irregular_chip_args(amount, count, size, edges, seed)?;
        let inner = chip_part_irregular(part, cnt, size_m, edges_v, seed_opt, current_build_seed())
            .map_err(PyValueError::new_err)?;
        return Ok(PyPart { inner });
    }
    let amt_obj = amount.ok_or_else(|| {
        PyTypeError::new_err("chip: missing required argument 'amount' or 'count'")
    })?;
    let amt = extract_finite_f64("amount", amt_obj)?;
    let cor = extract_optional_finite_f64("corners", corners, 0.5)?;
    let seed_opt = extract_optional_seed(seed)?;
    let inner = part
        .chip(amt, cor, seed_opt, current_build_seed())
        .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn group_chip_py(
    group: &Group,
    amount: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    size: Option<&Bound<'_, PyAny>>,
    edges: Option<&Bound<'_, PyAny>>,
    corners: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyGroup> {
    if is_irregular_chip_call(amount, count, size, edges, corners) {
        let (cnt, size_m, seed_opt, edges_v) =
            extract_irregular_chip_args(amount, count, size, edges, seed)?;
        let inner =
            chip_group_irregular(group, cnt, size_m, edges_v, seed_opt, current_build_seed())
                .map_err(PyValueError::new_err)?;
        return Ok(PyGroup { inner });
    }
    let amt_obj = amount.ok_or_else(|| {
        PyTypeError::new_err("chip: missing required argument 'amount' or 'count'")
    })?;
    let amt = extract_finite_f64("amount", amt_obj)?;
    let cor = extract_optional_finite_f64("corners", corners, 0.5)?;
    let seed_opt = extract_optional_seed(seed)?;
    let inner = group
        .chip(amt, cor, seed_opt, current_build_seed())
        .map_err(PyValueError::new_err)?;
    Ok(PyGroup { inner })
}

// =========================================================================
// Top-level functions: wrap, expect_*, allow*
// =========================================================================

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (rod, width=None, thickness=None, pitch=None, overlap=None, start=None, end=None, color=None, material=None, name=None))]
fn wrap(
    rod: &Bound<'_, PyAny>,
    width: Option<&Bound<'_, PyAny>>,
    thickness: Option<&Bound<'_, PyAny>>,
    pitch: Option<&Bound<'_, PyAny>>,
    overlap: Option<&Bound<'_, PyAny>>,
    start: Option<&Bound<'_, PyAny>>,
    end: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let rod_part = rod.extract::<PyRef<'_, PyPart>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "rod: got {} {}; expected a Part (cylinder, lathe, or rod)",
            type_name(rod),
            repr_short(rod)
        ))
    })?;
    let width_m = match width {
        None => 0.02,
        Some(o) if o.is_none() => 0.02,
        Some(o) => extract_positive_finite_f64("width", o)?,
    };
    let thick_m = match thickness {
        None => 0.003,
        Some(o) if o.is_none() => 0.003,
        Some(o) => extract_positive_finite_f64("thickness", o)?,
    };
    let pitch_opt = extract_optional_positive_f64("pitch", pitch)?;
    let overlap_v = extract_optional_finite_f64("overlap", overlap, 0.3)?;
    let start_opt = match start {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("start", o)?),
    };
    let end_opt = match end {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => Some(extract_finite_f64("end", o)?),
    };
    let mat_opt = extract_optional_material("material", material)?;
    let col = match color {
        Some(o) if !o.is_none() => extract_color("color", o)?,
        _ => match mat_opt.as_ref() {
            Some(m) => m.preview_color(),
            None => Color::parse("#7a5a3a").expect("valid default wrap color"),
        },
    };
    let name_opt = extract_optional_str("name", name)?;
    let inner = build_wrap_part(
        &rod_part.inner,
        width_m,
        thick_m,
        pitch_opt,
        overlap_v,
        start_opt,
        end_opt,
        col,
        mat_opt,
        name_opt,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

#[pyfunction(signature = (a, b, *, max_gap=None))]
fn expect_contact(
    a: &Bound<'_, PyAny>,
    b: &Bound<'_, PyAny>,
    max_gap: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyExpectation> {
    let ra = extract_expect_ref("a", a)?;
    let rb = extract_expect_ref("b", b)?;
    let mg = extract_optional_nonneg_f64("max_gap", max_gap)?.unwrap_or(0.001);
    let spec = ExpectationSpec::Contact {
        a: ra,
        b: rb,
        max_gap_m: mg,
    };
    push_pending_expectation(spec.clone());
    Ok(PyExpectation { inner: spec })
}

#[pyfunction(signature = (a, b, *, axis=None, min_gap=None, max_gap=None))]
fn expect_gap(
    a: &Bound<'_, PyAny>,
    b: &Bound<'_, PyAny>,
    axis: Option<&Bound<'_, PyAny>>,
    min_gap: Option<&Bound<'_, PyAny>>,
    max_gap: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyExpectation> {
    let ra = extract_expect_ref("a", a)?;
    let rb = extract_expect_ref("b", b)?;
    let ax = match extract_optional_str("axis", axis)? {
        None => None,
        Some(s) => Some(GapAxis::parse(&s).map_err(PyValueError::new_err)?),
    };
    let min_g = extract_optional_nonneg_f64("min_gap", min_gap)?.unwrap_or(0.0);
    let max_g = extract_optional_nonneg_f64("max_gap", max_gap)?;
    if let Some(hi) = max_g {
        if hi < min_g {
            return Err(PyValueError::new_err(format!(
                "expect_gap: max_gap ({hi}) must be >= min_gap ({min_g})"
            )));
        }
    }
    let spec = ExpectationSpec::Gap {
        a: ra,
        b: rb,
        axis: ax,
        min_gap_m: min_g,
        max_gap_m: max_g,
    };
    push_pending_expectation(spec.clone());
    Ok(PyExpectation { inner: spec })
}

#[pyfunction(signature = (inner, outer, *, margin=None))]
fn expect_within(
    inner: &Bound<'_, PyAny>,
    outer: &Bound<'_, PyAny>,
    margin: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyExpectation> {
    let ri = extract_expect_ref("inner", inner)?;
    let ro = extract_expect_ref("outer", outer)?;
    let m = extract_optional_finite_f64("margin", margin, 0.0)?;
    let spec = ExpectationSpec::Within {
        inner: ri,
        outer: ro,
        margin_m: m,
    };
    push_pending_expectation(spec.clone());
    Ok(PyExpectation { inner: spec })
}

#[pyfunction(signature = (a, b, reason))]
fn allow_overlap(
    a: &Bound<'_, PyAny>,
    b: &Bound<'_, PyAny>,
    reason: &Bound<'_, PyAny>,
) -> PyResult<PyAllowance> {
    let na = extract_allow_part_names("a", a)?;
    let nb = extract_allow_part_names("b", b)?;
    let reason_s = extract_str("reason", reason)?;
    let mut parts = Vec::with_capacity(na.len() + nb.len());
    parts.extend(na);
    parts.extend(nb);
    let spec = AllowanceSpec::new("interpenetration", parts, &reason_s)
        .map_err(PyValueError::new_err)?;
    push_pending_allowance(spec.clone());
    Ok(PyAllowance { inner: spec })
}

#[pyfunction(signature = (check, part=None, *, reason))]
fn allow(
    check: &Bound<'_, PyAny>,
    part: Option<&Bound<'_, PyAny>>,
    reason: &Bound<'_, PyAny>,
) -> PyResult<PyAllowance> {
    let check_s = extract_str("check", check)?;
    let reason_s = extract_str("reason", reason)?;
    let parts = match part {
        None => Vec::new(),
        Some(o) if o.is_none() => Vec::new(),
        Some(o) => {
            if let Ok(list) = o.downcast::<PyList>() {
                let mut acc = Vec::new();
                for item in list.iter() {
                    acc.extend(extract_allow_part_names("part", &item)?);
                }
                acc
            } else if let Ok(tup) = o.downcast::<PyTuple>() {
                let mut acc = Vec::new();
                for item in tup.iter() {
                    acc.extend(extract_allow_part_names("part", &item)?);
                }
                acc
            } else {
                extract_allow_part_names("part", o)?
            }
        }
    };
    let spec = AllowanceSpec::new(&check_s, parts, &reason_s).map_err(PyValueError::new_err)?;
    push_pending_allowance(spec.clone());
    Ok(PyAllowance { inner: spec })
}

pub(crate) fn register_fit_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyExpectation>()?;
    m.add_class::<PyAllowance>()?;
    m.add_function(wrap_pyfunction!(wrap, m)?)?;
    m.add_function(wrap_pyfunction!(expect_contact, m)?)?;
    m.add_function(wrap_pyfunction!(expect_gap, m)?)?;
    m.add_function(wrap_pyfunction!(expect_within, m)?)?;
    m.add_function(wrap_pyfunction!(allow_overlap, m)?)?;
    m.add_function(wrap_pyfunction!(allow, m)?)?;
    m.add_function(wrap_pyfunction!(_reset_pending_checks, m)?)?;
    m.add_function(wrap_pyfunction!(_stash_pending_checks, m)?)?;
    m.add_function(wrap_pyfunction!(_unstash_pending_checks, m)?)?;
    Ok(())
}
