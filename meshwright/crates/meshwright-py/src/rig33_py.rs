//! Slice 33 bindings for standard rigs: automatic skinning (`_skin_auto`), poses from quaternions
//! (`_pose_from_quats`, `_pose_quats`) and forward kinematics (`_pose_world`), used by
//! `meshwright/_rig.py` and `meshwright/_rig_clips.py`.

use meshwright_core::anim::{compute_skeleton_world_poses_moved, Pose, Quat};
use meshwright_core::math::Vec3;
use meshwright_core::rig_bind::{skin_auto_node, skin_auto_part};
use meshwright_core::scene::SceneNode;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple};

use crate::rig_py::{PyPose, PySkeleton};
use crate::{repr_short, type_name, PyGroup, PyPart, PySocket};

fn skel_of<'py>(skeleton: &Bound<'py, PyAny>) -> PyResult<PyRef<'py, PySkeleton>> {
    skeleton.extract::<PyRef<'_, PySkeleton>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "rig: got {} {}; expected a rig (meshwright.Skeleton)",
            type_name(skeleton),
            repr_short(skeleton)
        ))
    })
}

/// Bind a Part, Group or Socket to `skeleton` with automatic weights.
#[pyfunction]
fn _skin_auto(py: Python<'_>, shape: &Bound<'_, PyAny>, skeleton: &Bound<'_, PyAny>) -> PyResult<PyObject> {
    let sk = skel_of(skeleton)?;
    if let Ok(p) = shape.extract::<PyRef<'_, PyPart>>() {
        let inner = skin_auto_part(&p.inner, &sk.inner).map_err(PyValueError::new_err)?;
        return Ok(Py::new(py, PyPart { inner })?.into_any());
    }
    if let Ok(g) = shape.extract::<PyRef<'_, PyGroup>>() {
        let node = skin_auto_node(&SceneNode::Group(g.inner.clone()), &sk.inner).map_err(PyValueError::new_err)?;
        if let SceneNode::Group(inner) = node {
            return Ok(Py::new(py, PyGroup { inner })?.into_any());
        }
    }
    if let Ok(s) = shape.extract::<PyRef<'_, PySocket>>() {
        let node = skin_auto_node(&SceneNode::Socket(s.inner.clone()), &sk.inner).map_err(PyValueError::new_err)?;
        if let SceneNode::Socket(inner) = node {
            return Ok(Py::new(py, PySocket { inner })?.into_any());
        }
    }
    Err(PyTypeError::new_err(format!(
        "bind: got {} {}; expected a Part, Group or Socket",
        type_name(shape),
        repr_short(shape)
    )))
}

fn f64s(o: &Bound<'_, PyAny>, n: usize, what: &str) -> PyResult<Vec<f64>> {
    let t: Vec<f64> = o
        .extract()
        .map_err(|_| PyTypeError::new_err(format!("{what}: expected {n} numbers")))?;
    if t.len() != n || t.iter().any(|v| !v.is_finite()) {
        return Err(PyValueError::new_err(format!("{what}: expected {n} finite numbers")));
    }
    Ok(t)
}

/// A Pose from bone -> (x, y, z, w) rotations and bone -> (x, y, z) moves.
#[pyfunction]
#[pyo3(signature = (rotations, moves=None))]
fn _pose_from_quats(rotations: &Bound<'_, PyDict>, moves: Option<&Bound<'_, PyDict>>) -> PyResult<PyPose> {
    let mut p = Pose::empty();
    for (k, v) in rotations.iter() {
        let name: String = k.extract()?;
        let q = f64s(&v, 4, &format!("rotation of {name:?}"))?;
        p.rotations.insert(name, Quat::new(q[0], q[1], q[2], q[3]).normalize());
    }
    if let Some(m) = moves {
        for (k, v) in m.iter() {
            let name: String = k.extract()?;
            let d = f64s(&v, 3, &format!("move of {name:?}"))?;
            p.moves.insert(name, Vec3::new(d[0], d[1], d[2]));
        }
    }
    Ok(PyPose { inner: p })
}

/// A Pose's rotations (x, y, z, w) and moves (x, y, z), as two dicts.
#[pyfunction]
fn _pose_quats<'py>(py: Python<'py>, pose: PyRef<'_, PyPose>) -> PyResult<Bound<'py, PyTuple>> {
    let r = PyDict::new(py);
    for (k, q) in &pose.inner.rotations {
        r.set_item(k, (q.x, q.y, q.z, q.w))?;
    }
    let m = PyDict::new(py);
    for (k, d) in &pose.inner.moves {
        m.set_item(k, (d.x, d.y, d.z))?;
    }
    PyTuple::new(py, [r.into_any(), m.into_any()])
}

/// Forward kinematics: bone -> ((head x, y, z), (rot x, y, z, w)) in asset space for `pose`.
#[pyfunction]
fn _pose_world<'py>(py: Python<'py>, skeleton: &Bound<'py, PyAny>, pose: PyRef<'_, PyPose>) -> PyResult<Bound<'py, PyDict>> {
    let sk = skel_of(skeleton)?;
    let s = &sk.inner;
    let rots: Vec<Quat> = (0..s.bones.len()).map(|i| pose.inner.rotation_for_bone(s, i)).collect();
    let moves = pose.inner.moves_for(s);
    let (pos, rot, _) = compute_skeleton_world_poses_moved(s, &rots, &moves);
    let out = PyDict::new(py);
    for (i, b) in s.bones.iter().enumerate() {
        out.set_item(&b.name, ((pos[i].x, pos[i].y, pos[i].z), (rot[i].x, rot[i].y, rot[i].z, rot[i].w)))?;
    }
    Ok(out)
}

/// The clip with `ground_fit` set: each key's root is lifted at build time so the body rests on
/// the ground rather than in it.
#[pyfunction]
fn _clip_ground_fit(clip: PyRef<'_, crate::rig_py::PyClip>) -> crate::rig_py::PyClip {
    let mut inner = clip.inner.clone();
    inner.ground_fit = true;
    crate::rig_py::PyClip { inner }
}

#[pyfunction]
fn _kneel_support(
    body: PyRef<'_, PyPart>,
    skeleton: &Bound<'_, PyAny>,
    pose: PyRef<'_, PyPose>,
    side: &str,
) -> PyResult<[f64; 4]> {
    let sk = skel_of(skeleton)?;
    meshwright_core::person::kneel_support(&body.inner, &sk.inner, &pose.inner, side)
        .ok_or_else(|| PyValueError::new_err("kneel needs a skinned person with two legs"))
}

#[pyfunction]
fn _clip_kneel(
    clip: PyRef<'_, crate::rig_py::PyClip>,
    side: String,
    start: f64,
    end: f64,
) -> crate::rig_py::PyClip {
    let mut inner = clip.inner.clone();
    inner.kneel_hold = Some((side, start, end));
    crate::rig_py::PyClip { inner }
}

#[pyfunction]
fn _clip_hand_layer(
    clip: PyRef<'_, crate::rig_py::PyClip>,
    axes: Vec<(String, [f64; 3], [f64; 3])>,
) -> crate::rig_py::PyClip {
    let mut inner = clip.inner.clone();
    inner.hand_layer = Some(axes.into_iter().map(|(side, [x, y, z], [u, v, w])| {
        (side, (Vec3::new(x, y, z), Vec3::new(u, v, w).normalize()))
    }).collect());
    crate::rig_py::PyClip { inner }
}

#[pyfunction]
fn _clip_face_layer(clip: PyRef<'_, crate::rig_py::PyClip>) -> crate::rig_py::PyClip {
    let mut inner = clip.inner.clone();
    inner.face_layer = true;
    crate::rig_py::PyClip { inner }
}

#[pyfunction]
fn _hands_intersect(
    body: PyRef<'_, PyPart>,
    skeleton: &Bound<'_, PyAny>,
    pose: PyRef<'_, PyPose>,
    side: Option<&str>,
) -> PyResult<bool> {
    let sk = skel_of(skeleton)?;
    meshwright_core::person::hands_intersect(
        &body.inner, &sk.inner, &pose.inner, side,
    ).ok_or_else(|| PyValueError::new_err("expected a skinned person hand"))
}

#[pyfunction]
fn _hand_distance(
    body: PyRef<'_, PyPart>,
    skeleton: &Bound<'_, PyAny>,
    pose: PyRef<'_, PyPose>,
    side: &str,
    axis: [f64; 3],
    offset: Option<[f64; 3]>,
) -> PyResult<f64> {
    let sk = skel_of(skeleton)?;
    let [u, v, w] = axis;
    meshwright_core::person::hand_distance(
        &body.inner, &sk.inner, &pose.inner, side,
        offset.map(|[x, y, z]| Vec3::new(x, y, z)), Vec3::new(u, v, w),
    ).ok_or_else(|| PyValueError::new_err("expected a skinned person hand"))
}

#[pyfunction]
fn _clip_with_extras(
    clip: PyRef<'_, crate::rig_py::PyClip>,
    extras_json: &str,
) -> PyResult<crate::rig_py::PyClip> {
    let map: std::collections::BTreeMap<String, meshwright_core::serde_json::Value> =
        meshwright_core::serde_json::from_str(extras_json)
            .map_err(|e| PyValueError::new_err(format!("extras: invalid JSON object: {e}")))?;
    let mut inner = clip.inner.clone();
    for (k, v) in map {
        inner.extras.insert(k, v);
    }
    Ok(crate::rig_py::PyClip { inner })
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(_kneel_support, m)?)?;
    m.add_function(wrap_pyfunction!(_clip_kneel, m)?)?;
    m.add_function(wrap_pyfunction!(_clip_hand_layer, m)?)?;
    m.add_function(wrap_pyfunction!(_clip_face_layer, m)?)?;
    m.add_function(wrap_pyfunction!(_clip_with_extras, m)?)?;
    m.add_function(wrap_pyfunction!(_hands_intersect, m)?)?;
    m.add_function(wrap_pyfunction!(_hand_distance, m)?)?;
    m.add_function(wrap_pyfunction!(_clip_ground_fit, m)?)?;
    m.add_function(wrap_pyfunction!(_skin_auto, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_from_quats, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_quats, m)?)?;
    m.add_function(wrap_pyfunction!(_pose_world, m)?)?;
    Ok(())
}
