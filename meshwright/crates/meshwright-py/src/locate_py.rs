//! Slice 30 bindings: `_locate` (points clicked on a built glb), `_capture_origins` (record
//! where each part was made while a script runs), `_prepare_marks` and `_draw_marks` (marks).

use std::sync::Mutex;

use meshwright_core::focus_view;
use meshwright_core::locate::{self, Anchor, LocateQuery};
use meshwright_core::marks::{self, MarkInput, PlacedMark};
use meshwright_core::model_reference::decode_png_rgb;
use meshwright_core::look::LookConfig;
use meshwright_core::math::Vec3;
use meshwright_core::scene::{Asset, SceneMesh};
use meshwright_core::style::StyleKind;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use meshwright_core::serde_json::{self, json, Value};

use crate::PyAsset;

static RECORDER: Mutex<Option<Py<PyAny>>> = Mutex::new(None);
static CAPTURE_THREAD: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

fn origin_hook(id: u64) {
    // Only on the thread that runs the script (never from worker threads inside the core, which
    // would wait for the interpreter while the script's thread waits for them).
    let here = std::thread::current().id();
    if CAPTURE_THREAD.lock().ok().and_then(|g| *g) != Some(here) {
        return;
    }
    Python::with_gil(|py| {
        let cb = match RECORDER.lock() {
            Ok(g) => g.as_ref().map(|c| c.clone_ref(py)),
            Err(_) => None,
        };
        if let Some(cb) = cb {
            let _ = cb.call1(py, (id,));
        }
    });
}

/// Switch call-site recording on (with a Python callable taking the new part id) or off.
#[pyfunction(signature = (recorder=None))]
fn _capture_origins(recorder: Option<Py<PyAny>>) -> PyResult<()> {
    locate::set_origin_hook(origin_hook);
    let on = recorder.is_some();
    if let Ok(mut t) = CAPTURE_THREAD.lock() {
        *t = on.then(|| std::thread::current().id());
    }
    if let Ok(mut g) = RECORDER.lock() {
        *g = recorder;
    }
    locate::capture_origins(on);
    Ok(())
}

/// The scene the glb is built from (geometry only): the asset's look or style, or overrides.
pub(crate) fn locate_scene(asset: &Asset, style: Option<&str>, look_json: Option<&str>) -> PyResult<SceneMesh> {
    let look = match look_json {
        Some(raw) => Some(LookConfig::from_json_str(raw).map_err(PyValueError::new_err)?),
        None if style.is_none() => asset.look.clone(),
        None => None,
    };
    if let Some(l) = look {
        return Ok(asset.build_scene_mesh_for_look(&l).map_err(PyValueError::new_err)?.0);
    }
    let st = match style {
        Some(s) => StyleKind::parse(s).map_err(PyValueError::new_err)?,
        None => asset.style,
    };
    Ok(asset.build_scene_mesh_for_style(st).map_err(PyValueError::new_err)?.0)
}

fn vec3_of(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    let x = a[0].as_f64()?;
    let y = a[1].as_f64()?;
    let z = a[2].as_f64()?;
    (x.is_finite() && y.is_finite() && z.is_finite()).then(|| Vec3::new(x, y, z))
}

fn query_of(v: &Value) -> PyResult<LocateQuery> {
    let point = vec3_of(&v["point"]).ok_or_else(|| {
        PyValueError::new_err("locate: each point needs \"point\": [x, y, z] (finite numbers)")
    })?;
    Ok(LocateQuery {
        point,
        normal: vec3_of(&v["normal"]),
        clip: v["clip"].as_str().map(str::to_string),
        time: v["time"].as_f64().unwrap_or(0.0),
    })
}

/// Locate points (a JSON list of `{"point", "normal"?, "clip"?, "time"?}`); returns a JSON list.
#[pyfunction(signature = (asset, points_json, style=None, look_json=None))]
fn _locate(py: Python<'_>, asset: &PyAsset, points_json: &str, style: Option<&str>, look_json: Option<&str>) -> PyResult<String> {
    let raw: Value = serde_json::from_str(points_json).map_err(|e| PyValueError::new_err(format!("locate: {e}")))?;
    let list = raw.as_array().ok_or_else(|| PyValueError::new_err("locate: expected a list of points"))?;
    let queries: Vec<LocateQuery> = list.iter().map(query_of).collect::<PyResult<_>>()?;
    let scene = locate_scene(&asset.inner, style, look_json)?;
    let inner = asset.inner.clone();
    let out = py.allow_threads(move || locate::locate(&inner, &scene, &queries));
    serde_json::to_string(&out).map_err(|e| PyValueError::new_err(e.to_string()))
}

fn anchor_of(v: &Value) -> Option<Anchor> {
    let part = v["part"].as_str()?.to_string();
    let local = vec3_of(&v["local"])?;
    let bary = v["bary"].as_array().and_then(|a| {
        (a.len() == 3).then(|| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)])
    });
    Some(Anchor {
        part,
        local,
        normal: vec3_of(&v["normal"]),
        triangle: v["triangle"].as_u64().map(|t| t as usize),
        bary,
        triangles: v["triangles"].as_u64().map(|t| t as usize),
    })
}

fn marks_of(list: &[Value]) -> Vec<MarkInput> {
    list.iter()
        .enumerate()
        .map(|(i, v)| MarkInput {
            n: v["n"].as_u64().map(|n| n as usize).unwrap_or(i + 1),
            anchor: anchor_of(&v["anchor"]),
            point: vec3_of(&v["point"]),
            normal: vec3_of(&v["normal"]),
            clip: v["clip"].as_str().map(str::to_string),
            time: v["time"].as_f64().unwrap_or(0.0),
        })
        .collect()
}

fn parse_list(raw: &str, what: &str) -> PyResult<Vec<Value>> {
    let v: Value = serde_json::from_str(raw).map_err(|e| PyValueError::new_err(format!("{what}: {e}")))?;
    match v {
        Value::Array(a) => Ok(a),
        _ => Err(PyValueError::new_err(format!("{what}: expected a list"))),
    }
}

fn error_entry(n: usize, e: &str) -> Value {
    let mut m = serde_json::Map::new();
    m.insert("n".into(), json!(n));
    m.insert("error".into(), json!(e));
    Value::Object(m)
}

/// Place marks on the model as built now and let `focus: mark N` frame them. Returns a JSON list
/// of placed marks (`n`, `part`, `point`, `anchored`) or `n` with `error`.
#[pyfunction(signature = (asset, marks_json, style=None, look_json=None))]
fn _prepare_marks(asset: &PyAsset, marks_json: &str, style: Option<&str>, look_json: Option<&str>) -> PyResult<String> {
    let list = parse_list(marks_json, "marks")?;
    let inputs = marks_of(&list);
    let scene = locate_scene(&asset.inner, style, look_json)?;
    let placed = marks::place_marks(&scene, &inputs);
    let ok: Vec<PlacedMark> = placed.iter().filter_map(|r| r.as_ref().ok().cloned()).collect();
    marks::set_focus_marks(&scene, &ok);
    let out: Vec<Value> = placed
        .iter()
        .zip(&inputs)
        .map(|(r, m)| match r {
            Ok(pm) => marks::mark_report(pm, &scene, &[]),
            Err(e) => error_entry(m.n, e),
        })
        .collect();
    serde_json::to_string(&out).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Forget the marks `focus: mark N` frames.
#[pyfunction]
fn _clear_marks() {
    marks::clear_focus_marks();
}

/// Draw marks on finished pictures: `images` is a list of `(kind, png)` with kind `"sheet"`,
/// `"view"` (the 768 px front-left view) or a focus spec (`"focus: mark 3"`, `"focus: lid"`).
/// Returns the new pictures (same order; unchanged for kinds it cannot draw on) and the marks
/// report (JSON).
#[pyfunction(signature = (asset, marks_json, images, style=None, look_json=None))]
fn _draw_marks<'py>(
    py: Python<'py>,
    asset: &PyAsset,
    marks_json: &str,
    images: Vec<(String, Vec<u8>)>,
    style: Option<&str>,
    look_json: Option<&str>,
) -> PyResult<(Vec<Bound<'py, PyBytes>>, String)> {
    let list = parse_list(marks_json, "marks")?;
    let inputs = marks_of(&list);
    let scene = locate_scene(&asset.inner, style, look_json)?;
    let moved = if scene.has_joints() { Some(locate_moved_scene(&asset.inner, style, look_json)?) } else { None };
    let placed = marks::place_marks(&scene, &inputs);
    let ok: Vec<PlacedMark> = placed.iter().filter_map(|r| r.as_ref().ok().cloned()).collect();
    let mut views: Vec<Vec<(String, &'static str)>> = vec![Vec::new(); ok.len()];
    let mut out_imgs = Vec::with_capacity(images.len());
    for (kind, png) in &images {
        let Ok(mut img) = decode_png_rgb(png) else {
            out_imgs.push(PyBytes::new(py, png));
            continue;
        };
        let drawn: Option<Vec<(String, &'static str)>> = if kind == "sheet" {
            let per = marks::draw_on_sheet(&mut img, &scene, moved.as_ref(), &ok);
            for (k, v) in per.into_iter().enumerate() {
                views[k].extend(v);
            }
            None
        } else if (kind == "view" || ["front left", "front", "left", "back right", "top"].contains(&kind.as_str()))
            && img.width == img.height
        {
            let frame = marks::sheet_frame(&scene, moved.as_ref());
            let view = if kind == "view" { "front left" } else { kind.as_str() };
            let cam = marks::MarkCam::for_view(&frame, view);
            let st = marks::draw_on_view(&mut img, &cam, &scene, &ok);
            Some(st.into_iter().map(|s| (kind.clone(), s)).collect())
        } else if let Some(spec) = kind.strip_prefix("focus:") {
            let spec = spec.trim();
            let cam = match marks::mark_number(spec) {
                Some(n) => marks::focus_cam(n),
                None => focus_part_cam(&scene, spec),
            };
            match cam {
                // A focus picture with a `--beside` panel is wider than high; it is left as it is.
                Some(cam) if img.width == img.height => {
                    let st = marks::draw_on_view(&mut img, &cam, &scene, &ok);
                    Some(st.into_iter().map(|s| (kind.clone(), s)).collect())
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(d) = drawn {
            for (k, v) in d.into_iter().enumerate() {
                views[k].push(v);
            }
        }
        let bytes = img.encode_png().map_err(PyValueError::new_err)?;
        out_imgs.push(PyBytes::new(py, &bytes));
    }
    let mut k = 0;
    let report: Vec<Value> = placed
        .iter()
        .zip(&inputs)
        .map(|(r, m)| match r {
            Ok(pm) => {
                let v = marks::mark_report(pm, &scene, &views[k]);
                k += 1;
                v
            }
            Err(e) => error_entry(m.n, e),
        })
        .collect();
    let rep = serde_json::to_string(&report).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok((out_imgs, rep))
}

fn focus_part_cam(scene: &SceneMesh, spec: &str) -> Option<marks::MarkCam> {
    if focus_view::is_inside_spec(spec) {
        return None;
    }
    let fv = focus_view::resolve_focus_view(scene, spec).ok()?;
    let (az, el) = match focus_view::split_focus_direction(spec) {
        Ok((_, Some((az, el, _)))) => (az, el),
        _ => (35.0, 30.0),
    };
    Some(marks::MarkCam::perspective(&fv.frame, az, el))
}

pub(crate) fn locate_moved_scene(asset: &Asset, style: Option<&str>, look_json: Option<&str>) -> PyResult<SceneMesh> {
    let look = match look_json {
        Some(raw) => Some(LookConfig::from_json_str(raw).map_err(PyValueError::new_err)?),
        None if style.is_none() => asset.look.clone(),
        None => None,
    };
    if let Some(l) = look {
        return asset.build_moved_scene_mesh_for_look(&l).map_err(PyValueError::new_err);
    }
    let st = match style {
        Some(s) => StyleKind::parse(s).map_err(PyValueError::new_err)?,
        None => asset.style,
    };
    asset.build_moved_scene_mesh_for_style(st).map_err(PyValueError::new_err)
}

/// Pose an anchor (from `located`) at `time` of `clip` (a skeleton clip or a joint's
/// `<group>_open` / `<group>_spin`): the point in glb world coordinates, as a viewer would show it.
#[pyfunction(signature = (asset, anchor_json, clip, time, style=None, look_json=None))]
fn _pose_anchor(asset: &PyAsset, anchor_json: &str, clip: &str, time: f64, style: Option<&str>, look_json: Option<&str>) -> PyResult<Option<(f64, f64, f64)>> {
    let v: Value = serde_json::from_str(anchor_json).map_err(|e| PyValueError::new_err(format!("anchor: {e}")))?;
    let a = anchor_of(&v).ok_or_else(|| PyValueError::new_err("anchor: needs \"part\" and \"local\""))?;
    let scene = locate_scene(&asset.inner, style, look_json)?;
    let Some(h) = locate::place_anchor(&scene, &a) else {
        return Ok(None);
    };
    Ok(locate::pose_rest_point(&scene, clip, time, h.mesh, h.tri, h.bary).map(|p| (p.x, p.y, p.z)))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_pose_anchor, m)?)?;
    m.add_function(wrap_pyfunction!(_capture_origins, m)?)?;
    m.add_function(wrap_pyfunction!(_locate, m)?)?;
    m.add_function(wrap_pyfunction!(_prepare_marks, m)?)?;
    m.add_function(wrap_pyfunction!(_clear_marks, m)?)?;
    m.add_function(wrap_pyfunction!(_draw_marks, m)?)?;
    Ok(())
}
