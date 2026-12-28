use meshwright_core::blob::{build_blob_part, BlobNoiseLayer, BlobParams, BlobShape};
use meshwright_core::math::{Color, Direction, Vec3};
use meshwright_core::rock::DisplaceKind;
use meshwright_core::subdiv::{build_box_cage, build_custom_cage, CreaseRule};
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString, PyTuple};

use crate::rig_py::extract_bone_name;
use crate::{
    current_build_seed, extract_anchor, extract_bool, extract_color_and_material,
    extract_direction, extract_finite_f64, extract_move_kwargs, extract_optional_direction,
    extract_optional_finite_f64, extract_optional_nonneg_f64, extract_optional_point_like,
    extract_optional_positive_f64, extract_optional_seed, extract_optional_str,
    extract_point_like, extract_positive_finite_f64, extract_required_direction, extract_str,
    extract_taper, fmt_f64, repr_short, type_name, PyPart, PyPath, PyPoint,
};

/// An immutable signed-distance primitive for `mw.blob(...)`.
#[pyclass(name = "BlobShape", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyBlobShape {
    pub(crate) inner: BlobShape,
}

#[pymethods]
impl PyBlobShape {
    #[getter]
    fn bounds(&self) -> (PyPoint, PyPoint) {
        let b = self.inner.bounds();
        (PyPoint::from_vec3(b.min), PyPoint::from_vec3(b.max))
    }

    #[getter]
    fn size(&self) -> (f64, f64, f64) {
        self.inner.bounds().size()
    }

    #[pyo3(signature = (anchor=None))]
    fn at(&self, anchor: Option<&Bound<'_, PyAny>>) -> PyResult<PyPoint> {
        let a = match anchor {
            None => meshwright_core::math::Anchor::CENTER,
            Some(o) => extract_anchor("anchor", o)?,
        };
        Ok(PyPoint::from_vec3(self.inner.at(a)))
    }

    #[pyo3(signature = (**kwargs))]
    fn r#move(&self, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let (up, down, left, right, front, back) = extract_move_kwargs(kwargs)?;
        Ok(Self {
            inner: self.inner.move_by(up, down, left, right, front, back),
        })
    }

    #[pyo3(signature = (anchor, *, at))]
    fn place(&self, anchor: &Bound<'_, PyAny>, at: &Bound<'_, PyAny>) -> PyResult<Self> {
        let a = extract_anchor("anchor", anchor)?;
        let target = extract_point_like("at", at)?;
        Ok(Self {
            inner: self.inner.place(a, target),
        })
    }

    #[pyo3(signature = (degrees, *, about=None, around=None))]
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

    #[pyo3(signature = (factor))]
    fn scale(&self, factor: &Bound<'_, PyAny>) -> PyResult<Self> {
        let f = extract_positive_finite_f64("factor", factor)?;
        let inner = self.inner.with_scale(f).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (across=None, *, at=None))]
    fn mirrored(
        &self,
        across: Option<&Bound<'_, PyAny>>,
        at: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let dir = match across {
            None => Direction::Left,
            Some(o) if o.is_none() => Direction::Left,
            Some(o) => extract_required_direction("across", o)?,
        };
        let origin = extract_optional_point_like("at", at)?.unwrap_or(Vec3::ZERO);
        Ok(Self {
            inner: self.inner.reflect(dir, origin),
        })
    }

    #[pyo3(signature = (radius))]
    fn blend(&self, radius: &Bound<'_, PyAny>) -> PyResult<Self> {
        let r = extract_finite_f64("radius", radius)?;
        let inner = self.inner.with_blend(r).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (bone))]
    fn on(&self, bone: &Bound<'_, PyAny>) -> PyResult<Self> {
        let bname = extract_bone_name("bone", bone)?;
        let inner = self.inner.on_bone(bname).map_err(PyValueError::new_err)?;
        Ok(Self { inner })
    }

    #[pyo3(signature = (amount, *, scale=None, kind=None, seed=None, along=None))]
    fn displace(
        &self,
        amount: &Bound<'_, PyAny>,
        scale: Option<&Bound<'_, PyAny>>,
        kind: Option<&Bound<'_, PyAny>>,
        seed: Option<&Bound<'_, PyAny>>,
        along: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let amt = extract_finite_f64("amount", amount)?;
        let sc = extract_optional_positive_f64("scale", scale)?.unwrap_or(0.05);
        let k = match extract_optional_str("kind", kind)? {
            Some(s) => DisplaceKind::parse(&s).map_err(PyValueError::new_err)?,
            None => DisplaceKind::Smooth,
        };
        let s = extract_optional_seed(seed)?;
        let al = extract_optional_direction("along", along)?;
        let layer = BlobNoiseLayer::new(amt, sc, k, s, al).map_err(PyValueError::new_err)?;
        Ok(Self {
            inner: self.inner.with_noise(layer),
        })
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<PyObject> {
        let py = other.py();
        let eq = other
            .extract::<PyRef<'_, PyBlobShape>>()
            .map(|o| self.inner == o.inner)
            .unwrap_or(false);
        match op {
            CompareOp::Eq => Ok(eq.into_pyobject(py)?.to_owned().into_any().unbind()),
            CompareOp::Ne => Ok((!eq).into_pyobject(py)?.to_owned().into_any().unbind()),
            _ => Ok(py.NotImplemented()),
        }
    }

    fn __repr__(&self) -> String {
        let (w, h, d) = self.inner.bounds().size();
        format!(
            "BlobShape(size=({}, {}, {}), blend={:?}, bone={:?})",
            fmt_f64(w),
            fmt_f64(h),
            fmt_f64(d),
            self.inner.blend,
            self.inner.bone
        )
    }
}

fn extract_optional_bone_name(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<String>> {
    match obj {
        None => Ok(None),
        Some(o) if o.is_none() => Ok(None),
        Some(o) => Ok(Some(extract_bone_name("bone", o)?)),
    }
}

fn collect_blob_shapes(arg_name: &str, obj: &Bound<'_, PyAny>, out: &mut Vec<BlobShape>) -> PyResult<()> {
    if obj.is_none() {
        return Ok(());
    }
    if let Ok(bs) = obj.extract::<PyRef<'_, PyBlobShape>>() {
        out.push(bs.inner.clone());
        return Ok(());
    }
    if let Ok(lst) = obj.downcast::<PyList>() {
        for item in lst.iter() {
            collect_blob_shapes(arg_name, &item, out)?;
        }
        return Ok(());
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        for item in tup.iter() {
            collect_blob_shapes(arg_name, &item, out)?;
        }
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "{arg_name}: got {} {}; expected a BlobShape (mw.sphere, mw.ellipsoid, mw.capsule, mw.rounded_box, mw.torus, mw.cone) or sequence of BlobShapes",
        type_name(obj),
        repr_short(obj)
    )))
}

#[pyfunction(signature = (radius, *, blend=None, bone=None))]
pub fn sphere(
    radius: &Bound<'_, PyAny>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let r = extract_positive_finite_f64("radius", radius)?;
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let bn = extract_optional_bone_name(bone)?;
    let inner = BlobShape::sphere(r, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (rx, ry, rz, *, blend=None, bone=None))]
pub fn ellipsoid(
    rx: &Bound<'_, PyAny>,
    ry: &Bound<'_, PyAny>,
    rz: &Bound<'_, PyAny>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let x = extract_positive_finite_f64("rx", rx)?;
    let y = extract_positive_finite_f64("ry", ry)?;
    let z = extract_positive_finite_f64("rz", rz)?;
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let bn = extract_optional_bone_name(bone)?;
    let inner = BlobShape::ellipsoid(x, y, z, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (start_or_path, end=None, radius_pos=None, *, radius=None, end_radius=None, blend=None, bone=None))]
#[allow(clippy::too_many_arguments)]
pub fn capsule(
    start_or_path: &Bound<'_, PyAny>,
    end: Option<&Bound<'_, PyAny>>,
    radius_pos: Option<&Bound<'_, PyAny>>,
    radius: Option<&Bound<'_, PyAny>>,
    end_radius: Option<&Bound<'_, PyAny>>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let er = extract_optional_positive_f64("end_radius", end_radius)?;
    let bn = extract_optional_bone_name(bone)?;

    if let Ok(path_ref) = start_or_path.extract::<PyRef<'_, PyPath>>() {
        // Path form: capsule(path, radius) or capsule(path, radius=...)
        let r_obj = radius.or(end).ok_or_else(|| {
            PyTypeError::new_err("capsule(path, radius=...): missing required 'radius' argument")
        })?;
        let r = extract_positive_finite_f64("radius", r_obj)?;
        let inner = BlobShape::capsule_path(&path_ref.inner, r, er, b, bn)
            .map_err(PyValueError::new_err)?;
        return Ok(PyBlobShape { inner });
    }

    // Segment form: capsule(start, end, radius=...) or capsule(start, end, radius)
    let p0 = extract_point_like("start", start_or_path)?;
    let end_obj = end.ok_or_else(|| {
        PyTypeError::new_err(
            "capsule(start, end, radius=...): missing required 'end' point argument",
        )
    })?;
    let p1 = extract_point_like("end", end_obj)?;
    let r_obj = radius.or(radius_pos).ok_or_else(|| {
        PyTypeError::new_err("capsule(start, end, radius=...): missing required 'radius' argument")
    })?;
    let r = extract_positive_finite_f64("radius", r_obj)?;
    let inner = BlobShape::capsule_segment(p0, p1, r, er, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (width, height, depth, *, radius=None, blend=None, bone=None))]
pub fn rounded_box(
    width: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    depth: &Bound<'_, PyAny>,
    radius: Option<&Bound<'_, PyAny>>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let w = extract_positive_finite_f64("width", width)?;
    let h = extract_positive_finite_f64("height", height)?;
    let d = extract_positive_finite_f64("depth", depth)?;
    let r = extract_optional_nonneg_f64("radius", radius)?.unwrap_or(0.0);
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let bn = extract_optional_bone_name(bone)?;
    let inner = BlobShape::rounded_box(w, h, d, r, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (major_radius, minor_radius, *, about=None, blend=None, bone=None))]
pub fn torus(
    major_radius: &Bound<'_, PyAny>,
    minor_radius: &Bound<'_, PyAny>,
    about: Option<&Bound<'_, PyAny>>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let maj = extract_positive_finite_f64("major_radius", major_radius)?;
    let min_r = extract_positive_finite_f64("minor_radius", minor_radius)?;
    let dir = extract_direction("about", about)?;
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let bn = extract_optional_bone_name(bone)?;
    let inner = BlobShape::torus(maj, min_r, dir, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (radius, height, *, top_radius=None, round=None, blend=None, bone=None))]
pub fn cone(
    radius: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    top_radius: Option<&Bound<'_, PyAny>>,
    round: Option<&Bound<'_, PyAny>>,
    blend: Option<&Bound<'_, PyAny>>,
    bone: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBlobShape> {
    let r = extract_positive_finite_f64("radius", radius)?;
    let h = extract_positive_finite_f64("height", height)?;
    let tr = extract_optional_nonneg_f64("top_radius", top_radius)?.unwrap_or(0.0);
    let rnd = extract_optional_nonneg_f64("round", round)?.unwrap_or(0.0);
    let b = extract_optional_nonneg_f64("blend", blend)?;
    let bn = extract_optional_bone_name(bone)?;
    let inner = BlobShape::cone(r, h, tr, rnd, b, bn).map_err(PyValueError::new_err)?;
    Ok(PyBlobShape { inner })
}

#[pyfunction(signature = (*shapes, blend=None, minus=None, intersect=None, minus_blend=None, intersect_blend=None, detail=None, budget=None, noise=None, noise_scale=None, noise_kind=None, noise_seed=None, noise_along=None, color=None, material=None, smooth=None, crease=None, seed=None, name=None))]
#[allow(clippy::too_many_arguments)]
pub fn blob(
    shapes: &Bound<'_, PyTuple>,
    blend: Option<&Bound<'_, PyAny>>,
    minus: Option<&Bound<'_, PyAny>>,
    intersect: Option<&Bound<'_, PyAny>>,
    minus_blend: Option<&Bound<'_, PyAny>>,
    intersect_blend: Option<&Bound<'_, PyAny>>,
    detail: Option<&Bound<'_, PyAny>>,
    budget: Option<&Bound<'_, PyAny>>,
    noise: Option<&Bound<'_, PyAny>>,
    noise_scale: Option<&Bound<'_, PyAny>>,
    noise_kind: Option<&Bound<'_, PyAny>>,
    noise_seed: Option<&Bound<'_, PyAny>>,
    noise_along: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    smooth: Option<&Bound<'_, PyAny>>,
    crease: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let mut pos_shapes = Vec::new();
    for item in shapes.iter() {
        collect_blob_shapes("shapes", &item, &mut pos_shapes)?;
    }
    let mut minus_shapes = Vec::new();
    if let Some(m) = minus {
        collect_blob_shapes("minus", m, &mut minus_shapes)?;
    }
    let mut int_shapes = Vec::new();
    if let Some(i) = intersect {
        collect_blob_shapes("intersect", i, &mut int_shapes)?;
    }

    let blend_val = extract_optional_nonneg_f64("blend", blend)?.unwrap_or(0.0);
    let mb_val = extract_optional_nonneg_f64("minus_blend", minus_blend)?;
    let ib_val = extract_optional_nonneg_f64("intersect_blend", intersect_blend)?;
    let detail_val = extract_optional_positive_f64("detail", detail)?;

    let budget_val = match budget {
        None => None,
        Some(o) if o.is_none() => None,
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "budget: got {} {}; expected a positive integer or None",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v < 4 {
                return Err(PyValueError::new_err(format!(
                    "budget: invalid value {v}; must be >= 4"
                )));
            }
            Some(v as usize)
        }
    };

    let mut noise_layers = Vec::new();
    let noise_amt = extract_optional_finite_f64("noise", noise, 0.0)?;
    if noise_amt.abs() > 1e-12 {
        let sc = extract_optional_positive_f64("noise_scale", noise_scale)?.unwrap_or(0.08);
        let nk = match extract_optional_str("noise_kind", noise_kind)? {
            Some(s) => DisplaceKind::parse(&s).map_err(PyValueError::new_err)?,
            None => DisplaceKind::Smooth,
        };
        let ns = extract_optional_seed(noise_seed)?;
        let nal = extract_optional_direction("noise_along", noise_along)?;
        noise_layers
            .push(BlobNoiseLayer::new(noise_amt, sc, nk, ns, nal).map_err(PyValueError::new_err)?);
    }

    let (eff_color, eff_mat) = if color.is_none() && material.is_none() {
        (Color::parse("#888888").unwrap(), None)
    } else {
        extract_color_and_material(color, material)?
    };
    let smooth_flag = extract_bool("smooth", smooth, true)?;
    let crease_deg = extract_optional_finite_f64("crease", crease, 45.0)?;
    let seed_opt = extract_optional_seed(seed)?;
    let name_opt = extract_optional_str("name", name)?;

    let params = BlobParams {
        shapes: pos_shapes,
        minus: minus_shapes,
        intersect: int_shapes,
        blend: blend_val,
        minus_blend: mb_val,
        intersect_blend: ib_val,
        detail: detail_val,
        budget: budget_val,
        noise: noise_layers,
        color: eff_color,
        material: eff_mat,
        smooth: smooth_flag,
        crease: crease_deg,
        seed: seed_opt,
        name: name_opt,
    };
    let inner = build_blob_part(params, current_build_seed()).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

fn extract_divisions(obj: Option<&Bound<'_, PyAny>>) -> PyResult<(usize, usize, usize)> {
    let Some(o) = obj else {
        return Ok((1, 1, 1));
    };
    if o.is_none() {
        return Ok((1, 1, 1));
    }
    if !o.is_instance_of::<PyBool>() && o.is_instance_of::<PyInt>() {
        let v: i64 = o.extract()?;
        if v <= 0 {
            return Err(PyValueError::new_err(format!(
                "divisions: invalid value {v}; must be >= 1"
            )));
        }
        let u = v as usize;
        return Ok((u, u, u));
    }
    let items: Vec<i64> = o.extract().map_err(|_| {
        PyTypeError::new_err(format!(
            "divisions: got {} {}; expected a positive int or 3-tuple of ints (nx, ny, nz)",
            type_name(o),
            repr_short(o)
        ))
    })?;
    if items.len() != 3 || items.iter().any(|&v| v <= 0) {
        return Err(PyValueError::new_err(format!(
            "divisions: invalid value {}; expected positive int or 3 positive ints",
            repr_short(o)
        )));
    }
    Ok((items[0] as usize, items[1] as usize, items[2] as usize))
}

/// A cage for `.subdivide()`, or your own triangles as a part.
///
/// `mw.cage(width, height, depth, divisions=1, taper=None)`: a box of quads to subdivide.
/// `mw.cage(vertices, faces)`: vertices as (x, y, z) points in metres and faces as lists of vertex
/// indices (triangles or quads, counter-clockwise seen from outside). Used without `.subdivide()`
/// it is a mesh of your own, such as a mountain sheet with heights computed in the script.
#[pyfunction(signature = (*args, divisions=None, taper=None, color=None, material=None, name=None))]
pub fn cage(
    args: &Bound<'_, PyTuple>,
    divisions: Option<&Bound<'_, PyAny>>,
    taper: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let (eff_color, eff_mat) = if color.is_none() && material.is_none() {
        (Color::parse("#888888").unwrap(), None)
    } else {
        extract_color_and_material(color, material)?
    };
    let name_opt = extract_optional_str("name", name)?;

    match args.len() {
        3 => {
            // Box cage form: mw.cage(width, height, depth, divisions=..., taper=...)
            let w = extract_positive_finite_f64("width", &args.get_item(0)?)?;
            let h = extract_positive_finite_f64("height", &args.get_item(1)?)?;
            let d = extract_positive_finite_f64("depth", &args.get_item(2)?)?;
            let divs = extract_divisions(divisions)?;
            let tap = extract_taper(taper)?;
            let inner = build_box_cage(w, h, d, divs, tap, eff_color, eff_mat, name_opt)
                .map_err(PyValueError::new_err)?;
            Ok(PyPart { inner })
        }
        2 => {
            // Explicit polygon cage form: mw.cage(vertices, faces, ...)
            let v_obj = args.get_item(0)?;
            let f_obj = args.get_item(1)?;
            let mut verts = Vec::new();
            for item in v_obj.try_iter().map_err(|_| {
                PyTypeError::new_err("vertices: expected a sequence of Points or (x, y, z) tuples")
            })? {
                let it = item?;
                verts.push(extract_point_like("vertices", &it)?);
            }
            let mut faces = Vec::new();
            for item in f_obj.try_iter().map_err(|_| {
                PyTypeError::new_err("faces: expected a sequence of vertex-index sequences")
            })? {
                let it = item?;
                let mut f = Vec::new();
                for idx_item in it.try_iter().map_err(|_| {
                    PyTypeError::new_err("faces: each face must be a sequence of integer indices")
                })? {
                    let idx_o = idx_item?;
                    if idx_o.is_instance_of::<PyBool>() || !idx_o.is_instance_of::<PyInt>() {
                        return Err(PyTypeError::new_err(
                            "faces: vertex indices must be non-negative integers",
                        ));
                    }
                    let idx_i: i64 = idx_o.extract()?;
                    if idx_i < 0 {
                        return Err(PyValueError::new_err(format!(
                            "faces: invalid negative vertex index {idx_i}"
                        )));
                    }
                    f.push(idx_i as usize);
                }
                faces.push(f);
            }
            let inner = build_custom_cage(verts, faces, eff_color, eff_mat, name_opt)
                .map_err(PyValueError::new_err)?;
            Ok(PyPart { inner })
        }
        n => Err(PyTypeError::new_err(format!(
            "cage(): expected either (width, height, depth, ...) or (vertices, faces, ...); got {n} positional arguments"
        ))),
    }
}

pub(crate) fn extract_crease_rules(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<CreaseRule>> {
    let Some(o) = obj else {
        return Ok(Vec::new());
    };
    if o.is_none() {
        return Ok(Vec::new());
    }
    // Single float -> crease sharp edges (> 35 deg) with that weight
    if !o.is_instance_of::<PyBool>() && o.extract::<f64>().is_ok() {
        let w = extract_finite_f64("crease", o)?;
        if w < 0.0 {
            return Err(PyValueError::new_err(format!(
                "crease: invalid weight {w}; must be >= 0"
            )));
        }
        return Ok(vec![CreaseRule::Angle {
            min_deg: 35.0,
            sharpness: w,
        }]);
    }
    let dict = o.downcast::<PyDict>().map_err(|_| {
        PyTypeError::new_err(format!(
            "crease: got {} {}; expected None, a float, or a dict mapping edge selectors to weights",
            type_name(o),
            repr_short(o)
        ))
    })?;

    let mut rules = Vec::new();
    for (k_obj, v_obj) in dict.iter() {
        if let Ok(s_obj) = k_obj.downcast::<PyString>() {
            let raw = s_obj.to_str()?.trim().to_ascii_lowercase();
            if raw == "all" {
                let w = extract_finite_f64("crease['all']", &v_obj)?;
                rules.push(CreaseRule::All { sharpness: w });
            } else if raw == "angle" {
                if let Ok(tup) = v_obj.downcast::<PyTuple>() {
                    if tup.len() != 2 {
                        return Err(PyValueError::new_err(
                            "crease['angle']: tuple must be (min_deg, weight)",
                        ));
                    }
                    let deg = extract_finite_f64("crease['angle'][0]", &tup.get_item(0)?)?;
                    let w = extract_finite_f64("crease['angle'][1]", &tup.get_item(1)?)?;
                    rules.push(CreaseRule::Angle {
                        min_deg: deg,
                        sharpness: w,
                    });
                } else {
                    let deg = extract_finite_f64("crease['angle']", &v_obj)?;
                    rules.push(CreaseRule::Angle {
                        min_deg: deg,
                        sharpness: 1.0,
                    });
                }
            } else {
                let w = extract_finite_f64(&format!("crease[{raw:?}]"), &v_obj)?;
                if w < 0.0 {
                    return Err(PyValueError::new_err(format!(
                        "crease[{raw:?}]: invalid weight {w}; must be >= 0"
                    )));
                }
                let normalized = raw.replace(['-', ' '], "_");
                let dir_from_word = |word: &str| -> Option<Direction> {
                    match word {
                        "top" | "up" => Some(Direction::Up),
                        "bottom" | "down" => Some(Direction::Down),
                        "left" => Some(Direction::Left),
                        "right" => Some(Direction::Right),
                        "front" => Some(Direction::Front),
                        "back" => Some(Direction::Back),
                        _ => None,
                    }
                };
                if let Some(d) = dir_from_word(&normalized) {
                    rules.push(CreaseRule::Direction {
                        dir: d,
                        sharpness: w,
                    });
                } else {
                    let parts: Vec<&str> = normalized.split('_').filter(|p| !p.is_empty()).collect();
                    if parts.len() == 2 {
                        if let (Some(d1), Some(d2)) =
                            (dir_from_word(parts[0]), dir_from_word(parts[1]))
                        {
                            rules.push(CreaseRule::EdgePair {
                                d1,
                                d2,
                                sharpness: w,
                            });
                            continue;
                        }
                    }
                    return Err(PyValueError::new_err(format!(
                        "crease: unknown edge selector {raw:?}; use 'bottom', 'top', 'left', 'right', 'front', 'back', 'top_front', 'angle', 'all', (u, v), or (point_a, point_b)"
                    )));
                }
            }
        } else if let Ok(tup) = k_obj.downcast::<PyTuple>() {
            if tup.len() != 2 {
                return Err(PyValueError::new_err(
                    "crease: tuple key must be (u, v) vertex indices or (point_a, point_b)",
                ));
            }
            let w = extract_finite_f64("crease weight", &v_obj)?;
            let a_obj = tup.get_item(0)?;
            let b_obj = tup.get_item(1)?;
            if !a_obj.is_instance_of::<PyBool>()
                && a_obj.is_instance_of::<PyInt>()
                && !b_obj.is_instance_of::<PyBool>()
                && b_obj.is_instance_of::<PyInt>()
            {
                let u: i64 = a_obj.extract()?;
                let v: i64 = b_obj.extract()?;
                if u < 0 || v < 0 {
                    return Err(PyValueError::new_err(
                        "crease: vertex indices must be non-negative",
                    ));
                }
                rules.push(CreaseRule::VertexEdge {
                    u: u as usize,
                    v: v as usize,
                    sharpness: w,
                });
            } else {
                let pa = extract_point_like("crease key[0]", &a_obj)?;
                let pb = extract_point_like("crease key[1]", &b_obj)?;
                rules.push(CreaseRule::PointEdge {
                    a: pa,
                    b: pb,
                    sharpness: w,
                });
            }
        } else {
            return Err(PyTypeError::new_err(format!(
                "crease: unsupported key type {}; expected str or 2-tuple",
                type_name(&k_obj)
            )));
        }
    }
    Ok(rules)
}

pub(crate) fn extract_positive_usize(
    arg_name: &str,
    obj: Option<&Bound<'_, PyAny>>,
    default: usize,
) -> PyResult<usize> {
    let Some(o) = obj else {
        return Ok(default);
    };
    if o.is_none() {
        return Ok(default);
    }
    if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "{arg_name}: got {} {}; expected an integer",
            type_name(o),
            repr_short(o)
        )));
    }
    let v: i64 = o.extract()?;
    if v < 0 {
        return Err(PyValueError::new_err(format!(
            "{arg_name}: invalid value {v}; must be >= 0"
        )));
    }
    Ok(v as usize)
}

pub fn register_organic_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBlobShape>()?;
    m.add_function(wrap_pyfunction!(sphere, m)?)?;
    m.add_function(wrap_pyfunction!(ellipsoid, m)?)?;
    m.add_function(wrap_pyfunction!(capsule, m)?)?;
    m.add_function(wrap_pyfunction!(rounded_box, m)?)?;
    m.add_function(wrap_pyfunction!(torus, m)?)?;
    m.add_function(wrap_pyfunction!(cone, m)?)?;
    m.add_function(wrap_pyfunction!(blob, m)?)?;
    m.add_function(wrap_pyfunction!(cage, m)?)?;
    Ok(())
}
