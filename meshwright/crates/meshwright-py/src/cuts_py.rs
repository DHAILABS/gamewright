//! Slice 29c bindings: `part.cut/union/intersect`, `part.drill`, `part.engrave/emboss`, and
//! `mw.text(...)`, a 2D shape (`Shape2D`).

use meshwright_core::boolean::BoolOp;
use meshwright_core::cuts;
use meshwright_core::scene::{Part, SceneNode};
use meshwright_core::shape2d::{text_shape, Align, Shape2D};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use crate::{
    extract_color, extract_finite_f64, extract_optional_finite_f64, extract_optional_material, extract_str, repr_short, type_name, PyGroup,
    PyPart,
};

/// A 2D shape: outlines (with holes) in metres, x to the right and y up as the face is seen.
/// `mw.text(...)` makes one; `part.engrave` and `part.emboss` cut it in or raise it.
#[pyclass(name = "Shape2D", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyShape2D {
    pub(crate) inner: Shape2D,
}

#[pymethods]
impl PyShape2D {
    /// The shape moved by (x, y) metres.
    #[pyo3(signature = (x, y=0.0))]
    fn r#move(&self, x: f64, y: f64) -> PyResult<Self> {
        if !x.is_finite() || !y.is_finite() {
            return Err(PyValueError::new_err("move: x and y must be finite numbers of metres"));
        }
        Ok(Self { inner: self.inner.moved(x, y) })
    }

    /// Width of the shape in metres.
    #[getter]
    fn width(&self) -> f64 {
        let (lo, hi) = self.inner.bounds();
        hi[0] - lo[0]
    }

    /// Height of the shape in metres.
    #[getter]
    fn height(&self) -> f64 {
        let (lo, hi) = self.inner.bounds();
        hi[1] - lo[1]
    }

    /// ((min x, min y), (max x, max y)) in metres.
    #[getter]
    fn bounds(&self) -> ((f64, f64), (f64, f64)) {
        let (lo, hi) = self.inner.bounds();
        ((lo[0], lo[1]), (hi[0], hi[1]))
    }

    /// The outlines: a list of polygons, each a list of rings (the outer one first, then holes),
    /// each a list of (x, y) points.
    fn outlines(&self) -> Vec<Vec<Vec<(f64, f64)>>> {
        self.inner
            .polys
            .iter()
            .map(|p| std::iter::once(&p.outer).chain(p.holes.iter()).map(|r| r.iter().map(|q| (q[0], q[1])).collect()).collect())
            .collect()
    }

    fn __repr__(&self) -> String {
        format!(
            "Shape2D({}, {} outlines, {:.4} x {:.4} m)",
            self.inner.label,
            self.inner.ring_count(),
            self.width(),
            self.height()
        )
    }
}

/// `mw.text(string, height, *, font="latin", weight=0.14, spacing=0.0, align="center")`.
#[pyfunction(signature = (string, height, *, font=None, weight=None, spacing=None, align=None))]
pub(crate) fn text(
    string: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    font: Option<&Bound<'_, PyAny>>,
    weight: Option<&Bound<'_, PyAny>>,
    spacing: Option<&Bound<'_, PyAny>>,
    align: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyShape2D> {
    let s = extract_str("string", string)?;
    let h = extract_finite_f64("height", height)?;
    if let Some(f) = font {
        if !f.is_none() {
            let name = extract_str("font", f)?;
            if name.trim().to_ascii_lowercase() != "latin" {
                return Err(PyValueError::new_err(format!(
                    "font: unknown font {name:?}; the built-in stroke font is 'latin' (capitals, digits, punctuation)"
                )));
            }
        }
    }
    let w = extract_optional_finite_f64("weight", weight, 0.14)?;
    let sp = extract_optional_finite_f64("spacing", spacing, 0.0)?;
    let al = match align {
        Some(a) if !a.is_none() => Align::parse(&extract_str("align", a)?).map_err(PyValueError::new_err)?,
        _ => Align::Center,
    };
    let inner = text_shape(&s, h, w, sp, al).map_err(PyValueError::new_err)?;
    Ok(PyShape2D { inner })
}

fn shape_of(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Shape2D> {
    if let Ok(s) = obj.extract::<PyRef<'_, PyShape2D>>() {
        return Ok(s.inner.clone());
    }
    if let Ok(pts) = obj.extract::<Vec<(f64, f64)>>() {
        return Shape2D::from_points(&pts).map_err(|e| PyValueError::new_err(format!("{what}: {e}")));
    }
    Err(PyTypeError::new_err(format!(
        "{what}: got {} {}; expected a 2D shape: mw.text(...), mw.circle(r), mw.rect(w, h) or a list of (x, y) points",
        type_name(obj),
        repr_short(obj)
    )))
}

fn push_operand(obj: &Bound<'_, PyAny>, out: &mut Vec<Part>, what: &str) -> PyResult<()> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        out.push(p.inner.clone());
        return Ok(());
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        let name = g.inner.name.clone();
        let merged = Part::merge(name, vec![SceneNode::Group(g.inner.clone())]).map_err(PyValueError::new_err)?;
        out.push(merged);
        return Ok(());
    }
    if let Ok(list) = obj.downcast::<PyList>() {
        for it in list.iter() {
            push_operand(&it, out, what)?;
        }
        return Ok(());
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        for it in tup.iter() {
            push_operand(&it, out, what)?;
        }
        return Ok(());
    }
    Err(PyTypeError::new_err(format!(
        "{what}: got {} {}; expected a Part, a Group, or a list of them",
        type_name(obj),
        repr_short(obj)
    )))
}

pub(crate) fn part_boolean(
    part: &Part,
    other: &Bound<'_, PyAny>,
    op: BoolOp,
    cap_color: Option<&Bound<'_, PyAny>>,
    cap_material: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let what = match op {
        BoolOp::Cut => "cut",
        BoolOp::Union => "union",
        BoolOp::Intersect => "intersect",
    };
    let mut others = Vec::new();
    push_operand(other, &mut others, what)?;
    let cc = match cap_color {
        Some(c) if !c.is_none() => Some(extract_color("cap_color", c)?),
        _ => None,
    };
    let cm = extract_optional_material("cap_material", cap_material)?;
    cuts::boolean_parts(part, &others, op, cc.as_ref(), cm.as_ref()).map_err(PyValueError::new_err)
}

fn extract_at_list(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<[f64; 2]>> {
    let Some(o) = obj.filter(|o| !o.is_none()) else {
        return Ok(vec![[0.0, 0.0]]);
    };
    if let Ok(p) = o.extract::<(f64, f64)>() {
        return Ok(vec![[p.0, p.1]]);
    }
    if let Ok(list) = o.extract::<Vec<(f64, f64)>>() {
        if list.is_empty() {
            return Err(PyValueError::new_err("at: give at least one (u, v) point"));
        }
        return Ok(list.into_iter().map(|p| [p.0, p.1]).collect());
    }
    Err(PyTypeError::new_err(format!(
        "at: got {} {}; expected (u, v) in metres from the part's centre as the side is seen, or a list of them",
        type_name(o),
        repr_short(o)
    )))
}

fn extract_on(on: Option<&Bound<'_, PyAny>>, default: &str) -> PyResult<String> {
    match on {
        Some(o) if !o.is_none() => extract_str("on", o),
        _ => Ok(default.to_string()),
    }
}

pub(crate) fn part_drill(
    part: &Part,
    diameter: &Bound<'_, PyAny>,
    on: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    depth: Option<&Bound<'_, PyAny>>,
    countersink: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let d = extract_finite_f64("diameter", diameter)?;
    let on_s = extract_on(on, "front")?;
    let pts = extract_at_list(at)?;
    let depth_v = match depth {
        Some(x) if !x.is_none() => Some(extract_finite_f64("depth", x)?),
        _ => None,
    };
    let cs = match countersink {
        Some(x) if !x.is_none() => Some(extract_finite_f64("countersink", x)?),
        _ => None,
    };
    let mut cur = part.clone();
    for p in pts {
        cur = cuts::drill(&cur, d, &on_s, p, depth_v, cs).map_err(PyValueError::new_err)?;
    }
    Ok(cur)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn part_letter(
    part: &Part,
    shape: &Bound<'_, PyAny>,
    amount: &Bound<'_, PyAny>,
    raise: bool,
    on: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
) -> PyResult<Part> {
    let what = if raise { "emboss" } else { "engrave" };
    let s = shape_of(shape, what)?;
    let a = extract_finite_f64(if raise { "height" } else { "depth" }, amount)?;
    let on_s = extract_on(on, "front")?;
    let at_v = match at {
        Some(o) if !o.is_none() => {
            let p = o.extract::<(f64, f64)>().map_err(|_| {
                PyTypeError::new_err(format!("at: got {} {}; expected (u, v) in metres", type_name(o), repr_short(o)))
            })?;
            [p.0, p.1]
        }
        _ => [0.0, 0.0],
    };
    let col = match color {
        Some(c) if !c.is_none() => Some(extract_color("color", c)?),
        _ => None,
    };
    let mat = extract_optional_material("material", material)?;
    cuts::letter(part, &s, a, raise, &on_s, at_v, col.as_ref(), mat.as_ref()).map_err(PyValueError::new_err)
}
