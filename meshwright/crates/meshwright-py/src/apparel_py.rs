//! PyO3 bindings for slice 63 apparel fit measurement (`p.fit`) and garment layering (`over=`).

use std::collections::{BTreeMap, HashMap};

use meshwright_core::anim::Clip;
use meshwright_core::apparel_fit::{
    bind_apparel_group_with_options, bind_apparel_part_with_options, evaluate_garment_fit_full,
    tag_attachment_group, tag_attachment_part, tag_hide_mask_group, tag_hide_mask_part,
    tag_panel_cover_group, tag_panel_cover_part, tag_wearable_group, tag_wearable_part,
    ApparelBindOptions, AttachmentSeatSpec, GarmentFitReport, HideMaskSpec, PanelCoverSpec,
};
use meshwright_core::scene::{Part, SceneNode};
use meshwright_core::serde_json;
use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};

use crate::rig_py::{PyClip, PySkeleton};
use crate::{PyGroup, PyPart};

fn collect_parts_from_node(node: &Bound<'_, PyAny>, out: &mut Vec<Part>, label: &str) -> PyResult<()> {
    if let Ok(p) = node.extract::<PyRef<'_, PyPart>>() {
        out.push(p.inner.clone());
        return Ok(());
    }
    if let Ok(g) = node.extract::<PyRef<'_, PyGroup>>() {
        fn walk_group(nodes: &[SceneNode], out: &mut Vec<Part>) {
            for n in nodes {
                match n {
                    SceneNode::Part(p) => out.push(p.clone()),
                    SceneNode::Group(sub) => walk_group(&sub.children, out),
                    _ => {}
                }
            }
        }
        walk_group(&g.inner.children, out);
        return Ok(());
    }
    if node.downcast::<PyList>().is_ok() || node.downcast::<PyTuple>().is_ok() {
        for item in node.try_iter()? {
            collect_parts_from_node(&item?, out, label)?;
        }
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "{label}: expected meshwright.Part, meshwright.Group, or a sequence of them"
    )))
}

fn extract_over_parts(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<Part>> {
    let mut out = Vec::new();
    let Some(any) = obj else {
        return Ok(out);
    };
    if any.is_none() {
        return Ok(out);
    }
    collect_parts_from_node(any, &mut out, "over")?;
    Ok(out)
}

fn extract_point_map(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<HashMap<usize, usize>>> {
    let Some(any) = obj else {
        return Ok(None);
    };
    if any.is_none() {
        return Ok(None);
    }
    let mut map = HashMap::new();
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let gi: isize = k.extract().map_err(|_| {
                PyTypeError::new_err("point_map: garment vertex key must be int")
            })?;
            let bi: isize = v.extract().map_err(|_| {
                PyTypeError::new_err("point_map: body point index value must be int")
            })?;
            if gi < 0 || bi < 0 {
                return Err(PyValueError::new_err("point_map: indices must be >= 0"));
            }
            map.insert(gi as usize, bi as usize);
        }
        return Ok(Some(map));
    }
    if any.downcast::<PyList>().is_ok() || any.downcast::<PyTuple>().is_ok() {
        let seq: Vec<isize> = any.extract().map_err(|_| {
            PyTypeError::new_err("point_map: expected list/tuple of int body point indices")
        })?;
        for (gi, bi) in seq.into_iter().enumerate() {
            if bi < 0 {
                return Err(PyValueError::new_err(format!(
                    "point_map[{gi}]: body point index {bi} must be >= 0"
                )));
            }
            map.insert(gi, bi as usize);
        }
        return Ok(Some(map));
    }
    Err(PyTypeError::new_err(
        "point_map: expected dict {garment_idx: body_point_idx} or list[int]",
    ))
}

fn extract_anchors(
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<HashMap<usize, ([usize; 3], [f64; 3])>>> {
    let Some(any) = obj else {
        return Ok(None);
    };
    if any.is_none() {
        return Ok(None);
    }
    let parse_entry = |v: &Bound<'_, PyAny>, ctx: &str| -> PyResult<([usize; 3], [f64; 3])> {
        let (pts_i, wts): (Vec<isize>, Vec<f64>) = if let Ok(d) = v.downcast::<PyDict>() {
            let p_obj = d
                .get_item("body_points")?
                .or(d.get_item("points")?)
                .ok_or_else(|| {
                    PyTypeError::new_err(format!(
                        "{ctx}: anchor dict must contain 'body_points' (or 'points') and 'weights'"
                    ))
                })?;
            let w_obj = d.get_item("weights")?.ok_or_else(|| {
                PyTypeError::new_err(format!("{ctx}: anchor dict must contain 'weights'"))
            })?;
            (p_obj.extract()?, w_obj.extract()?)
        } else if let Ok((p_seq, w_seq)) = v.extract::<(Vec<isize>, Vec<f64>)>() {
            (p_seq, w_seq)
        } else {
            return Err(PyTypeError::new_err(format!(
                "{ctx}: expected ((b0, b1, b2), (w0, w1, w2)) or {{'body_points': ..., 'weights': ...}}"
            )));
        };
        if pts_i.len() != 3 || wts.len() != 3 {
            return Err(PyValueError::new_err(format!(
                "{ctx}: expected 3 body point indices and 3 weights"
            )));
        }
        let mut pts = [0usize; 3];
        for k in 0..3 {
            if pts_i[k] < 0 {
                return Err(PyValueError::new_err(format!(
                    "{ctx}: body point index {} must be >= 0",
                    pts_i[k]
                )));
            }
            pts[k] = pts_i[k] as usize;
        }
        Ok((pts, [wts[0], wts[1], wts[2]]))
    };

    let mut out = HashMap::new();
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let gi: isize = k
                .extract()
                .map_err(|_| PyTypeError::new_err("anchors: keys must be int garment point indices"))?;
            if gi < 0 {
                return Err(PyValueError::new_err(format!(
                    "anchors: index {gi} must be >= 0"
                )));
            }
            if v.is_none() {
                continue;
            }
            out.insert(gi as usize, parse_entry(&v, &format!("anchors[{gi}]"))?);
        }
        return Ok(Some(out));
    }
    if let Ok(iter) = any.try_iter() {
        for (i, item_res) in iter.enumerate() {
            let item = item_res?;
            if item.is_none() {
                continue;
            }
            out.insert(i, parse_entry(&item, &format!("anchors[{i}]"))?);
        }
        return Ok(Some(out));
    }
    Err(PyTypeError::new_err(
        "anchors: expected dict {garment_idx: ((b0,b1,b2), (w0,w1,w2))} or sequence of anchors",
    ))
}

fn extract_push_limit(obj: Option<&Bound<'_, PyAny>>) -> PyResult<BTreeMap<String, f64>> {
    let mut out = BTreeMap::new();
    let Some(any) = obj else {
        return Ok(out);
    };
    if any.is_none() {
        return Ok(out);
    }
    if any.is_instance_of::<pyo3::types::PyBool>() {
        return Err(PyTypeError::new_err(
            "push_limit: expected a non-negative number in mm or dict {panel_or_region: mm}",
        ));
    }
    if let Ok(v) = any.extract::<f64>() {
        if !v.is_finite() || v < 0.0 {
            return Err(PyValueError::new_err(format!(
                "push_limit: invalid limit {v}; must be finite and >= 0 mm"
            )));
        }
        out.insert("default".to_string(), v);
        return Ok(out);
    }
    if let Ok(d) = any.downcast::<PyDict>() {
        for (k, v) in d.iter() {
            let key: String = k.extract().map_err(|_| {
                PyTypeError::new_err("push_limit: panel/region key must be str")
            })?;
            if v.is_instance_of::<pyo3::types::PyBool>() {
                return Err(PyTypeError::new_err(format!(
                    "push_limit[{key:?}]: limit must be a non-negative number in mm"
                )));
            }
            let lim: f64 = v.extract().map_err(|_| {
                PyTypeError::new_err(format!(
                    "push_limit[{key:?}]: limit must be a non-negative number in mm"
                ))
            })?;
            if !lim.is_finite() || lim < 0.0 {
                return Err(PyValueError::new_err(format!(
                    "push_limit[{key:?}]: invalid limit {lim}; must be finite and >= 0 mm"
                )));
            }
            out.insert(key, lim);
        }
        return Ok(out);
    }
    Err(PyTypeError::new_err(
        "push_limit: expected a non-negative number in mm or dict {panel_or_region: mm}",
    ))
}

#[pyfunction]
#[pyo3(signature = (body, skeleton, item, over=None, point_map=None, anchors=None, clearance=None, regions=None, push=true, push_limit=None))]
#[allow(clippy::too_many_arguments)]
fn _person_bind_layered<'py>(
    py: Python<'py>,
    body: &Bound<'py, PyAny>,
    skeleton: &Bound<'py, PyAny>,
    item: &Bound<'py, PyAny>,
    over: Option<&Bound<'py, PyAny>>,
    point_map: Option<&Bound<'py, PyAny>>,
    anchors: Option<&Bound<'py, PyAny>>,
    clearance: Option<f64>,
    regions: Option<Vec<String>>,
    push: bool,
    push_limit: Option<&Bound<'py, PyAny>>,
) -> PyResult<PyObject> {
    let bp = body
        .extract::<PyRef<'_, PyPart>>()
        .map_err(|_| PyTypeError::new_err("body: expected meshwright.Part"))?;
    let sk = skeleton
        .extract::<PyRef<'_, PySkeleton>>()
        .map_err(|_| PyTypeError::new_err("skeleton: expected meshwright.Skeleton"))?;
    let over_parts = extract_over_parts(over)?;
    let pmap = extract_point_map(point_map)?;
    let amap = extract_anchors(anchors)?;
    let plim = extract_push_limit(push_limit)?;
    let opts = ApparelBindOptions {
        regions: regions.unwrap_or_default(),
        push,
        push_limit: plim,
    };

    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        let out = bind_apparel_part_with_options(
            &bp.inner,
            &sk.inner,
            &gp.inner,
            &over_parts,
            pmap.as_ref(),
            amap.as_ref(),
            clearance,
            &opts,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyPart { inner: out }
            .into_pyobject(py)?
            .into_any()
            .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        let out = bind_apparel_group_with_options(
            &bp.inner,
            &sk.inner,
            &gg.inner,
            &over_parts,
            pmap.as_ref(),
            amap.as_ref(),
            clearance,
            &opts,
        )
        .map_err(PyValueError::new_err)?;
        return Ok(PyGroup { inner: out }
            .into_pyobject(py)?
            .into_any()
            .unbind());
    }
    Err(PyTypeError::new_err(
        "bind(follow_skin=True): expected a meshwright.Part or meshwright.Group",
    ))
}

#[pyfunction]
#[pyo3(signature = (body, skeleton, garment, over=None, clips=None, covers=None, cover_body_points=None, side=None, seat_part=None, seat_parts=None, anchor=None, seat_point=None))]
#[allow(clippy::too_many_arguments)]
fn _person_fit(
    body: &Bound<'_, PyAny>,
    skeleton: &Bound<'_, PyAny>,
    garment: &Bound<'_, PyAny>,
    over: Option<&Bound<'_, PyAny>>,
    clips: Option<&Bound<'_, PyAny>>,
    covers: Option<Vec<String>>,
    cover_body_points: Option<Vec<u32>>,
    side: Option<String>,
    seat_part: Option<String>,
    seat_parts: Option<&Bound<'_, PyAny>>,
    anchor: Option<[f64; 3]>,
    seat_point: Option<[f64; 3]>,
) -> PyResult<(String, f64)> {
    let bp = body
        .extract::<PyRef<'_, PyPart>>()
        .map_err(|_| PyTypeError::new_err("body: expected meshwright.Part"))?;
    let sk = skeleton
        .extract::<PyRef<'_, PySkeleton>>()
        .map_err(|_| PyTypeError::new_err("skeleton: expected meshwright.Skeleton"))?;
    let gp = garment
        .extract::<PyRef<'_, PyPart>>()
        .map_err(|_| PyTypeError::new_err("garment: expected meshwright.Part"))?;
    let over_parts = extract_over_parts(over)?;

    let mut clip_list: Vec<Clip> = Vec::new();
    if let Some(cs) = clips.filter(|o| !o.is_none()) {
        if let Ok(c) = cs.extract::<PyRef<'_, PyClip>>() {
            clip_list.push(c.inner.clone());
        } else if let Ok(iter) = cs.try_iter() {
            for (i, item_res) in iter.enumerate() {
                let item = item_res?;
                let c = item.extract::<PyRef<'_, PyClip>>().map_err(|_| {
                    PyTypeError::new_err(format!("clips[{i}]: expected meshwright.Clip"))
                })?;
                clip_list.push(c.inner.clone());
            }
        } else {
            return Err(PyTypeError::new_err(
                "clips: expected a meshwright.Clip or sequence of Clips",
            ));
        }
    }

    let cov_spec = if covers.as_ref().is_some_and(|v| !v.is_empty())
        || cover_body_points.as_ref().is_some_and(|v| !v.is_empty())
    {
        let side_s = side.unwrap_or_else(|| "inside".to_string());
        if !matches!(side_s.trim().to_ascii_lowercase().as_str(), "inside" | "outside") {
            return Err(PyValueError::new_err(format!(
                "side: unknown {side_s:?}; choose 'inside' or 'outside'"
            )));
        }
        Some(PanelCoverSpec {
            covers: covers.unwrap_or_default(),
            cover_body_points: cover_body_points.unwrap_or_default(),
            side: side_s,
        })
    } else {
        None
    };

    let seat_spec = if let Some(sp_name) = seat_part {
        let mut s_parts = Vec::new();
        if let Some(sp_obj) = seat_parts.filter(|o| !o.is_none()) {
            collect_parts_from_node(sp_obj, &mut s_parts, "seat")?;
        }
        Some(AttachmentSeatSpec {
            seat_part: sp_name,
            seat_parts: s_parts,
            anchor_m: anchor,
            seat_point_m: seat_point,
        })
    } else {
        None
    };

    let (report, elapsed_ms) = evaluate_garment_fit_full(
        &bp.inner,
        &sk.inner,
        &gp.inner,
        &over_parts,
        &clip_list,
        cov_spec.as_ref(),
        seat_spec.as_ref(),
    )
    .map_err(PyValueError::new_err)?;
    let json = serde_json::to_string(&report)
        .map_err(|e| PyRuntimeError::new_err(format!("fit report json error: {e}")))?;
    Ok((json, elapsed_ms))
}

#[pyfunction]
fn _tag_wearable(py: Python<'_>, item: &Bound<'_, PyAny>, mesh_name: &str) -> PyResult<Py<PyAny>> {
    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        return Ok(PyPart {
            inner: tag_wearable_part(&gp.inner, mesh_name),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        return Ok(PyGroup {
            inner: tag_wearable_group(&gg.inner, mesh_name),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    Err(PyTypeError::new_err(
        "_tag_wearable: expected meshwright.Part or meshwright.Group",
    ))
}

#[pyfunction]
#[pyo3(signature = (item, seat_part, anchor=None, seat_point=None, seat_parts=None))]
fn _tag_attachment(
    py: Python<'_>,
    item: &Bound<'_, PyAny>,
    seat_part: &str,
    anchor: Option<[f64; 3]>,
    seat_point: Option<[f64; 3]>,
    seat_parts: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let mut s_parts = Vec::new();
    if let Some(sp_obj) = seat_parts.filter(|o| !o.is_none()) {
        collect_parts_from_node(sp_obj, &mut s_parts, "seat")?;
    }
    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        return Ok(PyPart {
            inner: tag_attachment_part(&gp.inner, seat_part, &s_parts, anchor, seat_point),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        return Ok(PyGroup {
            inner: tag_attachment_group(&gg.inner, seat_part, &s_parts, anchor, seat_point),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    Err(PyTypeError::new_err(
        "_tag_attachment: expected meshwright.Part or meshwright.Group",
    ))
}

#[pyfunction]
#[pyo3(signature = (item, covers, cover_body_points=None, side="inside"))]
fn _tag_panel_cover(
    py: Python<'_>,
    item: &Bound<'_, PyAny>,
    covers: Vec<String>,
    cover_body_points: Option<Vec<u32>>,
    side: &str,
) -> PyResult<Py<PyAny>> {
    let bps = cover_body_points.unwrap_or_default();
    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        return Ok(PyPart {
            inner: tag_panel_cover_part(&gp.inner, &covers, &bps, side),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        return Ok(PyGroup {
            inner: tag_panel_cover_group(&gg.inner, &covers, &bps, side),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    Err(PyTypeError::new_err(
        "_tag_panel_cover: expected meshwright.Part or meshwright.Group",
    ))
}

#[pyfunction]
#[pyo3(signature = (item, mode, regions=None))]
fn _tag_hide_mask(
    py: Python<'_>,
    item: &Bound<'_, PyAny>,
    mode: &str,
    regions: Option<Vec<String>>,
) -> PyResult<Py<PyAny>> {
    let spec = match mode.trim().to_ascii_lowercase().as_str() {
        "auto" => HideMaskSpec::Auto,
        "all" | "true" => HideMaskSpec::All,
        "disabled" | "false" | "none" => HideMaskSpec::Disabled,
        "regions" => HideMaskSpec::Regions(regions.unwrap_or_default()),
        other => {
            return Err(PyValueError::new_err(format!(
                "hides: unknown mode {other:?}; expected True, False, None, or region names"
            )));
        }
    };
    if let Ok(gp) = item.extract::<PyRef<'_, PyPart>>() {
        return Ok(PyPart {
            inner: tag_hide_mask_part(&gp.inner, spec),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    if let Ok(gg) = item.extract::<PyRef<'_, PyGroup>>() {
        return Ok(PyGroup {
            inner: tag_hide_mask_group(&gg.inner, &spec),
        }
        .into_pyobject(py)?
        .into_any()
        .unbind());
    }
    Err(PyTypeError::new_err(
        "_tag_hide_mask: expected meshwright.Part or meshwright.Group",
    ))
}

/// Slice 63 round 3 (item 12): parse `mw.asset(..., fit=...)` into cached `GarmentFitReport`s.
/// Accepts a single `p.fit(...)` dict, a `Group` fit dict (`{"parts": [...]}`), a list/tuple of
/// fit dicts, a full `report["apparel"]` or `report.json` dict, a `{name: fit_dict}` mapping, or
/// a JSON string of any of those.
pub fn extract_cached_apparel_fits(
    py: Python<'_>,
    obj: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<GarmentFitReport>> {
    let Some(any) = obj else {
        return Ok(Vec::new());
    };
    if any.is_none() {
        return Ok(Vec::new());
    }
    let json_str: String = if let Ok(s) = any.extract::<String>() {
        s
    } else {
        let json_mod = py.import("json")?;
        json_mod
            .call_method1("dumps", (any,))
            .map_err(|e| {
                PyTypeError::new_err(format!(
                    "fit: expected a fit report dict from p.fit(...), a list of fit reports, or a JSON string ({e})"
                ))
            })?
            .extract()?
    };
    let val: serde_json::Value = serde_json::from_str(&json_str)
        .map_err(|e| PyValueError::new_err(format!("fit: invalid fit report JSON: {e}")))?;

    fn collect_reports(v: &serde_json::Value, out: &mut Vec<GarmentFitReport>) -> Result<(), String> {
        match v {
            serde_json::Value::Null => Ok(()),
            serde_json::Value::Array(arr) => {
                for item in arr {
                    collect_reports(item, out)?;
                }
                Ok(())
            }
            serde_json::Value::Object(map) => {
                if let Some(apparel) = map.get("apparel") {
                    return collect_reports(apparel, out);
                }
                if let Some(fit_val) = map.get("fit") {
                    return collect_reports(fit_val, out);
                }
                if let Some(parts_val) = map.get("parts") {
                    if parts_val.is_array() {
                        return collect_reports(parts_val, out);
                    }
                }
                if map.contains_key("garment") && map.contains_key("total_points") {
                    let rep: GarmentFitReport = serde_json::from_value(v.clone())
                        .map_err(|e| format!("fit: malformed garment fit report: {e}"))?;
                    out.push(rep);
                    return Ok(());
                }
                // Mapping `{part_name: fit_report_dict}`:
                if !map.is_empty() && map.values().all(|sub| sub.is_object() || sub.is_array()) {
                    for sub in map.values() {
                        collect_reports(sub, out)?;
                    }
                    return Ok(());
                }
                Err("fit: expected a fit report from p.fit(...), report['apparel'], or a list of fit reports".to_string())
            }
            _ => Err("fit: expected a fit report dict, list of fit reports, or JSON string".to_string()),
        }
    }

    let mut out = Vec::new();
    collect_reports(&val, &mut out).map_err(PyValueError::new_err)?;
    Ok(out)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_person_bind_layered, m)?)?;
    m.add_function(wrap_pyfunction!(_person_fit, m)?)?;
    m.add_function(wrap_pyfunction!(_tag_wearable, m)?)?;
    m.add_function(wrap_pyfunction!(_tag_attachment, m)?)?;
    m.add_function(wrap_pyfunction!(_tag_panel_cover, m)?)?;
    m.add_function(wrap_pyfunction!(_tag_hide_mask, m)?)?;
    Ok(())
}
