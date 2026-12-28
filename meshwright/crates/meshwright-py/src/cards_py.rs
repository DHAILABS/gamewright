//! Slice 24 bindings: fur, hair and feather cards (`part.fur`, `part.hair`, `part.feathers`,
//! `mw.groom`, `mw.fur_patch`, `mw.feather`, `mw.feather_row`).

use meshwright_core::cards::{
    feather_row_ex, grow_cards_ex, FeatherRowOpts, CardAlpha, CardKind, CardPatch, CardSpec,
    FeatherSpec, Flow, GroomSpec,
};
use meshwright_core::math::{Direction, Vec3};
use meshwright_core::scene::Part;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyString, PyTuple};

use crate::{
    current_build_seed, extract_color, extract_finite_f64, extract_optional_seed, extract_optional_str,
    extract_point_like, repr_short, type_name, PyPart, PyPath,
};

fn opt_f64(name: &str, o: Option<&Bound<'_, PyAny>>, default: f64) -> PyResult<f64> {
    match o {
        Some(v) if !v.is_none() => extract_finite_f64(name, v),
        _ => Ok(default),
    }
}

fn opt_color(name: &str, o: Option<&Bound<'_, PyAny>>) -> PyResult<Option<meshwright_core::math::Color>> {
    match o {
        Some(v) if !v.is_none() => Ok(Some(extract_color(name, v)?)),
        _ => Ok(None),
    }
}

/// A direction word, or a vector (a Point or an (x, y, z) tuple).
fn extract_direction_vec(name: &str, o: &Bound<'_, PyAny>) -> PyResult<Vec3> {
    if o.is_instance_of::<PyString>() {
        let s: String = o.extract()?;
        let d = Direction::parse(s.trim()).map_err(|_| {
            PyValueError::new_err(format!(
                "{name}: unknown direction {s:?}; use 'up', 'down', 'left', 'right', 'front', 'back' or a vector"
            ))
        })?;
        return Ok(d.unit_vec());
    }
    let v = extract_point_like(name, o)?;
    if v.length() < 1e-9 {
        return Err(PyValueError::new_err(format!("{name}: must not be a zero vector")));
    }
    Ok(v.normalize())
}

fn extract_flow(
    flow: Option<&Bound<'_, PyAny>>,
    away: Option<&Bound<'_, PyAny>>,
    toward: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
    default: Option<Flow>,
    ctx: &str,
) -> PyResult<Option<Flow>> {
    let given = |o: Option<&Bound<'_, PyAny>>| o.is_some_and(|v| !v.is_none());
    let n = [given(flow), given(away), given(toward), given(along)].iter().filter(|b| **b).count();
    if n > 1 {
        return Err(PyValueError::new_err(format!(
            "{ctx}: pass only one of flow=, away=, toward= and along="
        )));
    }
    if given(flow) {
        return Ok(Some(Flow::Dir(extract_direction_vec("flow", flow.unwrap())?)));
    }
    if given(away) {
        return Ok(Some(Flow::Away(extract_point_like("away", away.unwrap())?)));
    }
    if given(toward) {
        return Ok(Some(Flow::Toward(extract_point_like("toward", toward.unwrap())?)));
    }
    if let Some(a) = along.filter(|v| !v.is_none()) {
        let p = a.extract::<PyRef<'_, PyPath>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "along: got {} {}; expected a meshwright.Path (from mw.path(...))",
                type_name(a),
                repr_short(a)
            ))
        })?;
        return Ok(Some(Flow::Along(p.inner.clone())));
    }
    Ok(default)
}

/// A groom: how cards are combed (`mw.groom(...)`).
#[pyclass(name = "Groom", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyGroom {
    pub(crate) inner: GroomSpec,
}

#[pymethods]
impl PyGroom {
    #[getter]
    fn lift(&self) -> f64 {
        self.inner.lift
    }
    #[getter]
    fn clump(&self) -> f64 {
        self.inner.clump
    }
    #[getter]
    fn curl(&self) -> f64 {
        self.inner.curl
    }
    #[getter]
    fn droop(&self) -> f64 {
        self.inner.droop
    }
    #[getter]
    fn spread(&self) -> f64 {
        self.inner.spread
    }
    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other.extract::<PyRef<'_, PyGroom>>().is_ok_and(|o| o.inner == self.inner)
    }
    fn __repr__(&self) -> String {
        let flow = match &self.inner.flow {
            Flow::Dir(d) => match Direction::name_from_unit_vec(*d) {
                Some(w) => format!("{w:?}"),
                None => format!("({:.3}, {:.3}, {:.3})", d.x, d.y, d.z),
            },
            Flow::Away(p) => format!("away from ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z),
            Flow::Toward(p) => format!("toward ({:.3}, {:.3}, {:.3})", p.x, p.y, p.z),
            Flow::Along(_) => "along a path".to_string(),
        };
        format!(
            "Groom(flow={flow}, lift={}, clump={}, curl={}, droop={}, spread={})",
            self.inner.lift, self.inner.clump, self.inner.curl, self.inner.droop, self.inner.spread
        )
    }
}

/// `mw.groom(flow="down", *, lift=0.3, clump=0.3, curl=0.0, droop=0.0, spread=14.0, away=None,
/// toward=None, along=None)`.
#[pyfunction(signature = (flow=None, *, lift=None, clump=None, curl=None, droop=None, spread=None, away=None, toward=None, along=None))]
#[allow(clippy::too_many_arguments)]
pub fn groom(
    flow: Option<&Bound<'_, PyAny>>,
    lift: Option<&Bound<'_, PyAny>>,
    clump: Option<&Bound<'_, PyAny>>,
    curl: Option<&Bound<'_, PyAny>>,
    droop: Option<&Bound<'_, PyAny>>,
    spread: Option<&Bound<'_, PyAny>>,
    away: Option<&Bound<'_, PyAny>>,
    toward: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyGroom> {
    let d = GroomSpec::default();
    let flow = extract_flow(flow, away, toward, along, Some(d.flow.clone()), "groom")?.unwrap_or(d.flow);
    let g = GroomSpec {
        flow,
        lift: opt_f64("lift", lift, d.lift)?,
        clump: opt_f64("clump", clump, d.clump)?,
        curl: opt_f64("curl", curl, d.curl)?,
        droop: opt_f64("droop", droop, d.droop)?,
        spread: opt_f64("spread", spread, d.spread)?,
    };
    g.validate().map_err(PyValueError::new_err)?;
    Ok(PyGroom { inner: g })
}

/// A region where fur differs (`mw.fur_patch(...)`).
#[pyclass(name = "FurPatch", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyFurPatch {
    pub(crate) inner: CardPatch,
}

#[pymethods]
impl PyFurPatch {
    #[getter]
    fn radius(&self) -> f64 {
        self.inner.radius
    }
    #[getter]
    fn length(&self) -> f64 {
        self.inner.length
    }
    #[getter]
    fn density(&self) -> f64 {
        self.inner.density
    }
    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other.extract::<PyRef<'_, PyFurPatch>>().is_ok_and(|o| o.inner == self.inner)
    }
    fn __repr__(&self) -> String {
        let p = self.inner.at;
        format!(
            "FurPatch(at=({:.3}, {:.3}, {:.3}), radius={}, length={}, density={}{})",
            p.x,
            p.y,
            p.z,
            self.inner.radius,
            self.inner.length,
            self.inner.density,
            self.inner.color.as_ref().map(|c| format!(", color={:?}", c.hex)).unwrap_or_default()
        )
    }
}

/// `mw.fur_patch(at, radius, *, length=1.0, density=1.0, color=None, tip=None, flow=None,
/// away=None, toward=None, along=None)`.
#[pyfunction(signature = (at, radius, *, length=None, density=None, color=None, tip=None, flow=None, away=None, toward=None, along=None))]
#[allow(clippy::too_many_arguments)]
pub fn fur_patch(
    at: &Bound<'_, PyAny>,
    radius: &Bound<'_, PyAny>,
    length: Option<&Bound<'_, PyAny>>,
    density: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    tip: Option<&Bound<'_, PyAny>>,
    flow: Option<&Bound<'_, PyAny>>,
    away: Option<&Bound<'_, PyAny>>,
    toward: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyFurPatch> {
    let p = CardPatch {
        at: extract_point_like("at", at)?,
        radius: extract_finite_f64("radius", radius)?,
        length: opt_f64("length", length, 1.0)?,
        density: opt_f64("density", density, 1.0)?,
        color: opt_color("color", color)?,
        tip: opt_color("tip", tip)?,
        flow: extract_flow(flow, away, toward, along, None, "fur_patch")?,
    };
    p.validate().map_err(PyValueError::new_err)?;
    Ok(PyFurPatch { inner: p })
}

/// A feather's shape (`mw.feather(...)`).
#[pyclass(name = "Feather", frozen, module = "meshwright")]
#[derive(Debug, Clone)]
pub struct PyFeather {
    pub(crate) inner: FeatherSpec,
}

#[pymethods]
impl PyFeather {
    #[getter]
    fn length(&self) -> f64 {
        self.inner.length
    }
    #[getter]
    fn width(&self) -> f64 {
        self.inner.width
    }
    #[getter]
    fn curve(&self) -> f64 {
        self.inner.curve
    }
    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other.extract::<PyRef<'_, PyFeather>>().is_ok_and(|o| o.inner == self.inner)
    }
    fn __repr__(&self) -> String {
        format!(
            "Feather(length={}, width={}, curve={})",
            self.inner.length, self.inner.width, self.inner.curve
        )
    }
}

/// `mw.feather(length, width, curve=0.0, *, color=None, tip=None)`.
#[pyfunction(signature = (length, width, curve=None, *, color=None, tip=None))]
pub fn feather(
    length: &Bound<'_, PyAny>,
    width: &Bound<'_, PyAny>,
    curve: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    tip: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyFeather> {
    let f = FeatherSpec {
        length: extract_finite_f64("length", length)?,
        width: extract_finite_f64("width", width)?,
        curve: opt_f64("curve", curve, 0.0)?,
        color: opt_color("color", color)?,
        tip: opt_color("tip", tip)?,
    };
    f.validate().map_err(PyValueError::new_err)?;
    Ok(PyFeather { inner: f })
}

fn extract_alpha(o: Option<&Bound<'_, PyAny>>) -> PyResult<CardAlpha> {
    match o {
        Some(v) if !v.is_none() => {
            let s: String = v.extract().map_err(|_| {
                PyTypeError::new_err("alpha: expected 'mask' (alpha-tested) or 'blend'")
            })?;
            CardAlpha::parse(&s).map_err(PyValueError::new_err)
        }
        _ => Ok(CardAlpha::Mask),
    }
}

fn extract_patches(o: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<CardPatch>> {
    let Some(v) = o.filter(|v| !v.is_none()) else {
        return Ok(Vec::new());
    };
    let items: Vec<Bound<'_, PyAny>> = if let Ok(l) = v.downcast::<PyList>() {
        l.iter().collect()
    } else if let Ok(t) = v.downcast::<PyTuple>() {
        t.iter().collect()
    } else if let Ok(p) = v.extract::<PyRef<'_, PyFurPatch>>() {
        return Ok(vec![p.inner.clone()]);
    } else {
        return Err(PyTypeError::new_err(format!(
            "patches: got {} {}; expected a list of mw.fur_patch(...)",
            type_name(v),
            repr_short(v)
        )));
    };
    items
        .iter()
        .map(|it| {
            it.extract::<PyRef<'_, PyFurPatch>>().map(|p| p.inner.clone()).map_err(|_| {
                PyTypeError::new_err(format!(
                    "patches: got {} {}; expected mw.fur_patch(...)",
                    type_name(it),
                    repr_short(it)
                ))
            })
        })
        .collect()
}

/// `only=[patches]` (slice 24b): the regions cards grow in; each must be a `mw.fur_patch`.
fn extract_only(o: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<CardPatch>> {
    let given = o.is_some_and(|v| !v.is_none());
    let v = extract_patches(o).map_err(|e| {
        PyTypeError::new_err(e.to_string().replacen("patches:", "only:", 1))
    })?;
    if given && v.is_empty() {
        return Err(PyValueError::new_err("only: give at least one mw.fur_patch(...), or leave only= out to grow cards everywhere"));
    }
    Ok(v)
}

fn extract_groom(o: Option<&Bound<'_, PyAny>>, default: GroomSpec) -> PyResult<GroomSpec> {
    match o {
        Some(v) if !v.is_none() => v.extract::<PyRef<'_, PyGroom>>().map(|g| g.inner.clone()).map_err(|_| {
            PyTypeError::new_err(format!(
                "groom: got {} {}; expected mw.groom(...)",
                type_name(v),
                repr_short(v)
            ))
        }),
        _ => Ok(default),
    }
}

fn extract_segments(o: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    match o {
        Some(v) if !v.is_none() => {
            let n: i64 = v
                .extract()
                .map_err(|_| PyTypeError::new_err("segments: expected a whole number 1 to 8"))?;
            if !(1..=8).contains(&n) {
                return Err(PyValueError::new_err(format!("segments: must be 1 to 8, got {n}")));
            }
            Ok(Some(n as usize))
        }
        _ => Ok(None),
    }
}

/// `part.fur(...)` and `part.hair(...)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn do_cards(
    part: &Part,
    kind: CardKind,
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
    let only = extract_only(only)?;
    let color = match opt_color("color", color)? {
        Some(c) => c,
        None => part
            .material
            .as_ref()
            .map(|m| m.preview_color())
            .unwrap_or_else(|| part.color.clone()),
    };
    let default_groom = match kind {
        CardKind::Hair => GroomSpec { lift: 0.15, clump: 0.5, droop: 0.4, ..GroomSpec::default() },
        _ => GroomSpec::default(),
    };
    let spec = CardSpec {
        kind,
        length: extract_finite_f64("length", length)?,
        width: match width {
            Some(v) if !v.is_none() => Some(extract_finite_f64("width", v)?),
            _ => None,
        },
        density: extract_finite_f64("density", density)?,
        segments: extract_segments(segments)?,
        groom: extract_groom(groom, default_groom)?,
        color,
        tip: opt_color("tip", tip)?,
        patches: extract_patches(patches)?,
        seed: extract_optional_seed(seed)?.unwrap_or_else(current_build_seed),
        alpha: extract_alpha(alpha)?,
        name: extract_optional_str("name", name)?,
        feather_curve: 0.0,
    };
    let inner = grow_cards_ex(part, &spec, &only).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

/// `part.feathers(feather, density, *, groom=None, patches=None, alpha="mask", seed=None, name=None)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn do_feathers(
    part: &Part,
    feather: &Bound<'_, PyAny>,
    density: &Bound<'_, PyAny>,
    groom: Option<&Bound<'_, PyAny>>,
    patches: Option<&Bound<'_, PyAny>>,
    alpha: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    only: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let only = extract_only(only)?;
    let f = feather.extract::<PyRef<'_, PyFeather>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "feather: got {} {}; expected mw.feather(length, width, curve)",
            type_name(feather),
            repr_short(feather)
        ))
    })?;
    let fs = f.inner.clone();
    let color = fs.color.clone().unwrap_or_else(|| {
        part.material.as_ref().map(|m| m.preview_color()).unwrap_or_else(|| part.color.clone())
    });
    let spec = CardSpec {
        kind: CardKind::Feather,
        length: fs.length,
        width: Some(fs.width),
        density: extract_finite_f64("density", density)?,
        segments: Some(2),
        groom: extract_groom(groom, GroomSpec { lift: 0.08, clump: 0.0, spread: 6.0, ..GroomSpec::default() })?,
        color,
        tip: fs.tip.clone(),
        patches: extract_patches(patches)?,
        seed: extract_optional_seed(seed)?.unwrap_or_else(current_build_seed),
        alpha: extract_alpha(alpha)?,
        name: extract_optional_str("name", name)?,
        feather_curve: fs.curve,
    };
    let inner = grow_cards_ex(part, &spec, &only).map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

/// `mw.feather_row(feather, along, count, *, toward="back", up=None, lengths=(1.0, 0.6), fan=0.0,
/// color=None, alpha="mask", seed=None, name=None, on=None, lift=0.0)`.
#[pyfunction(signature = (feather, along, count, *, toward=None, up=None, lengths=None, fan=None, color=None, alpha=None, seed=None, name=None, on=None, lift=None))]
#[allow(clippy::too_many_arguments)]
pub fn feather_row(
    feather: &Bound<'_, PyAny>,
    along: &Bound<'_, PyAny>,
    count: &Bound<'_, PyAny>,
    toward: Option<&Bound<'_, PyAny>>,
    up: Option<&Bound<'_, PyAny>>,
    lengths: Option<&Bound<'_, PyAny>>,
    fan: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    alpha: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    on: Option<&Bound<'_, PyAny>>,
    lift: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyPart> {
    let f = feather.extract::<PyRef<'_, PyFeather>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "feather: got {} {}; expected mw.feather(length, width, curve)",
            type_name(feather),
            repr_short(feather)
        ))
    })?;
    let on_part: Option<Part> = match on {
        Some(v) if !v.is_none() => Some(v.extract::<PyRef<'_, PyPart>>().map(|p| p.inner.clone()).map_err(|_| {
            PyTypeError::new_err(format!(
                "on: got {} {}; expected the Part the feathers lie on",
                type_name(v),
                repr_short(v)
            ))
        })?),
        _ => None,
    };
    let path = along.extract::<PyRef<'_, PyPath>>().map_err(|_| {
        PyTypeError::new_err(format!(
            "along: got {} {}; expected a meshwright.Path (from mw.path(...))",
            type_name(along),
            repr_short(along)
        ))
    })?;
    if count.is_instance_of::<pyo3::types::PyBool>() {
        return Err(PyTypeError::new_err("count: expected a whole number, got a bool"));
    }
    let n: i64 = count
        .extract()
        .map_err(|_| PyTypeError::new_err("count: expected a whole number"))?;
    if n < 2 {
        return Err(PyValueError::new_err(format!("feather_row: count must be at least 2, got {n}")));
    }
    let toward_v = match toward {
        Some(v) if !v.is_none() => extract_direction_vec("toward", v)?,
        _ => Direction::Back.unit_vec(),
    };
    let up_v = match up {
        Some(v) if !v.is_none() => Some(extract_direction_vec("up", v)?),
        _ => None,
    };
    let lens = match lengths {
        Some(v) if !v.is_none() => {
            let (a, b): (f64, f64) = v
                .extract()
                .map_err(|_| PyTypeError::new_err("lengths: expected (first, last) factors of the feather's length"))?;
            (a, b)
        }
        _ => (1.0, 0.6),
    };
    let color = opt_color("color", color)?
        .or_else(|| f.inner.color.clone())
        .unwrap_or_else(|| meshwright_core::math::Color::parse("#6b5a48").expect("valid hex"));
    let opts = FeatherRowOpts { up: up_v, on: on_part.as_ref(), lift: opt_f64("lift", lift, 0.0)? };
    let inner = feather_row_ex(
        &f.inner,
        &path.inner,
        n as usize,
        toward_v,
        lens,
        opt_f64("fan", fan, 0.0)?,
        &color,
        extract_alpha(alpha)?,
        extract_optional_seed(seed)?.unwrap_or_else(current_build_seed),
        extract_optional_str("name", name)?,
        &opts,
    )
    .map_err(PyValueError::new_err)?;
    Ok(PyPart { inner })
}

pub(crate) fn register_cards_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyGroom>()?;
    m.add_class::<PyFurPatch>()?;
    m.add_class::<PyFeather>()?;
    m.add_function(wrap_pyfunction!(groom, m)?)?;
    m.add_function(wrap_pyfunction!(fur_patch, m)?)?;
    m.add_function(wrap_pyfunction!(feather, m)?)?;
    m.add_function(wrap_pyfunction!(feather_row, m)?)?;
    Ok(())
}
