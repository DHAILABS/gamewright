//! Slice 23 PyO3 binding: `scatter(items, over=|region=|along=, ...)`, copies over a surface.

use meshwright_core::curves::CurvePath;
use meshwright_core::math::{DetRng, Direction, Vec3};
use meshwright_core::scatter::{
    node_label, scatter as core_scatter, scatter_name, Facing, MaskSource, Region, ScatterMask,
    ScatterOn, ScatterResult, ScatterSpec,
};
use meshwright_core::scene::{Group, SceneNode};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyInt, PyList, PyTuple};

use crate::{
    current_build_seed, extract_finite_f64, extract_optional_seed, extract_point_like, extract_str,
    repr_short, type_name, PyGroup, PyImage, PyPart, PyPath,
};

fn node_of(arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<SceneNode> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        return Ok(SceneNode::Part(p.inner.clone()));
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        return Ok(SceneNode::Group(g.inner.clone()));
    }
    Err(PyTypeError::new_err(format!(
        "{arg}: got {} {}; expected a Part or a Group",
        type_name(obj),
        repr_short(obj)
    )))
}

/// A Part, a Group, or a list or tuple of them.
fn nodes_of(arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<Vec<SceneNode>> {
    if let Ok(list) = obj.downcast::<PyList>() {
        return list.iter().enumerate().map(|(i, o)| node_of(&format!("{arg}[{i}]"), &o)).collect();
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        return tup.iter().enumerate().map(|(i, o)| node_of(&format!("{arg}[{i}]"), &o)).collect();
    }
    Ok(vec![node_of(arg, obj)?])
}

/// `over=`: one part or group, or several (joined into one surface named `a+b+c`).
fn surface_of(obj: &Bound<'_, PyAny>) -> PyResult<SceneNode> {
    let mut nodes = nodes_of("over", obj)?;
    match nodes.len() {
        0 => Err(PyValueError::new_err("over: give a Part, a Group or a list of them")),
        1 => Ok(nodes.remove(0)),
        _ => {
            let label = nodes.iter().map(node_label).collect::<Vec<_>>().join("+");
            Ok(SceneNode::Group(Group::new(label, nodes).map_err(PyValueError::new_err)?))
        }
    }
}

/// `along=`: a Path or a list of Paths.
fn paths_of(obj: &Bound<'_, PyAny>) -> PyResult<Vec<CurvePath>> {
    let one = |arg: &str, o: &Bound<'_, PyAny>| -> PyResult<CurvePath> {
        o.extract::<PyRef<'_, PyPath>>().map(|p| p.inner.clone()).map_err(|_| {
            PyTypeError::new_err(format!(
                "{arg}: got {} {}; expected a meshwright.Path (mw.path([...]), box.edge('top front')) or a list of them",
                type_name(o),
                repr_short(o)
            ))
        })
    };
    if let Ok(list) = obj.downcast::<PyList>() {
        return list.iter().enumerate().map(|(i, o)| one(&format!("along[{i}]"), &o)).collect();
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        return tup.iter().enumerate().map(|(i, o)| one(&format!("along[{i}]"), &o)).collect();
    }
    Ok(vec![one("along", obj)?])
}

fn pair(arg: &str, obj: &Bound<'_, PyAny>, what: &str) -> PyResult<(f64, f64)> {
    let items: Vec<Bound<'_, PyAny>> = if let Ok(t) = obj.downcast::<PyTuple>() {
        t.iter().collect()
    } else if let Ok(l) = obj.downcast::<PyList>() {
        l.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "{arg}: got {} {}; expected {what}",
            type_name(obj),
            repr_short(obj)
        )));
    };
    if items.len() != 2 {
        return Err(PyValueError::new_err(format!("{arg}: got {} values {}; expected {what}", items.len(), repr_short(obj))));
    }
    Ok((extract_finite_f64(&format!("{arg}[0]"), &items[0])?, extract_finite_f64(&format!("{arg}[1]"), &items[1])?))
}

fn opt_f64(arg: &str, obj: Option<&Bound<'_, PyAny>>, default: f64) -> PyResult<f64> {
    match obj {
        None => Ok(default),
        Some(o) if o.is_none() => Ok(default),
        Some(o) => extract_finite_f64(arg, o),
    }
}

fn some<'a, 'py>(obj: Option<&'a Bound<'py, PyAny>>) -> Option<&'a Bound<'py, PyAny>> {
    obj.filter(|o| !o.is_none())
}

fn extract_count(obj: &Bound<'_, PyAny>) -> PyResult<usize> {
    if obj.is_instance_of::<PyBool>() || !obj.is_instance_of::<PyInt>() {
        return Err(PyTypeError::new_err(format!(
            "count: got {} {}; expected a whole number of copies",
            type_name(obj),
            repr_short(obj)
        )));
    }
    let n: i64 = obj.extract()?;
    if n < 1 {
        return Err(PyValueError::new_err(format!("count: got {n}; give at least 1 (or leave it out to fill)")));
    }
    Ok(n as usize)
}

fn extract_facing(obj: &Bound<'_, PyAny>) -> PyResult<Facing> {
    let s = extract_str("facing", obj)?;
    let t = s.trim().to_ascii_lowercase();
    if t == "sides" || t == "side" {
        return Ok(Facing::Sides);
    }
    let d = Direction::parse_for_arg("facing", &t).map_err(|e| {
        PyValueError::new_err(format!("{e}; or 'sides' for surfaces facing sideways"))
    })?;
    Ok(Facing::Dir(d.unit_vec()))
}

fn mask_one(arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<ScatterMask> {
    if let Ok(img) = obj.extract::<PyRef<'_, PyImage>>() {
        let Some(data) = img.inner.data.clone() else {
            return Err(PyValueError::new_err(format!(
                "{arg}: image {:?} has no pixels{}",
                img.inner.name,
                img.inner.missing_message.as_deref().map(|m| format!(" ({m})")).unwrap_or_default()
            )));
        };
        return Ok(ScatterMask { source: MaskSource::Picture(data), invert: false });
    }
    let s = extract_str(arg, obj)?;
    let t = s.trim().to_ascii_lowercase();
    let (invert, rest) = match t.strip_prefix("not ") {
        Some(r) => (true, r.trim()),
        None => (false, t.as_str()),
    };
    let source = match rest {
        "cover" | "covers" => MaskSource::Cover,
        "stain" | "stains" => MaskSource::Stain,
        // Slice 23b: any other name is a terrain's splat layer or carve, checked by the scatter.
        "" => {
            return Err(PyValueError::new_err(format!(
                "{arg}: unknown mask \"\"; give 'cover' (where the surface's soft cover lies), 'stain', a terrain's splat layer or carve such as 'not stream', or an mw.image(...) seen from the top (white keeps)"
            )))
        }
        other => MaskSource::Layer(other.to_string()),
    };
    Ok(ScatterMask { source, invert })
}

fn extract_masks(obj: &Bound<'_, PyAny>) -> PyResult<Vec<ScatterMask>> {
    if let Ok(list) = obj.downcast::<PyList>() {
        return list.iter().enumerate().map(|(i, o)| mask_one(&format!("mask[{i}]"), &o)).collect();
    }
    if let Ok(tup) = obj.downcast::<PyTuple>() {
        return tup.iter().enumerate().map(|(i, o)| mask_one(&format!("mask[{i}]"), &o)).collect();
    }
    Ok(vec![mask_one("mask", obj)?])
}

fn extract_region(obj: &Bound<'_, PyAny>, at: Vec3) -> PyResult<Region> {
    let center = Vec3::new(at.x, 0.0, at.z);
    if obj.downcast::<PyTuple>().is_ok() || obj.downcast::<PyList>().is_ok() {
        let (width, depth) = pair("region", obj, "(width, depth) in metres, or a radius")?;
        return Ok(Region::Rect { center, width, depth });
    }
    if obj.is_instance_of::<PyBool>() || obj.extract::<f64>().is_err() {
        return Err(PyTypeError::new_err(format!(
            "region: got {} {}; expected (width, depth) in metres for a rectangle, or a radius for a disc",
            type_name(obj),
            repr_short(obj)
        )));
    }
    let radius = extract_finite_f64("region", obj)?;
    Ok(Region::Disc { center, radius })
}

fn extract_clusters(obj: &Bound<'_, PyAny>) -> PyResult<(usize, f64)> {
    let (n, r) = pair("clusters", obj, "(count, radius), e.g. clusters=(4, 0.08)")?;
    if n.fract() != 0.0 || n < 1.0 {
        return Err(PyValueError::new_err(format!("clusters: count {n} must be a whole number >= 1")));
    }
    Ok((n as usize, r))
}

/// Scatter copies of `items` over a surface (`over=`), the ground (`region=`) or along a path
/// (`along=`), Poisson-disc spaced and seeded; see the guide's "scatter" chapter.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(signature = (items, *, over=None, region=None, at=None, along=None, density=None, count=None,
    spacing=None, facing=None, within=None, height=None, slope=None, mask=None, avoid=None,
    scale=None, align=None, turn=None, tilt=None, sink=None, clusters=None, weights=None,
    merge=None, name=None, seed=None, pile=None))]
pub(crate) fn scatter(
    py: Python<'_>,
    items: &Bound<'_, PyAny>,
    over: Option<&Bound<'_, PyAny>>,
    region: Option<&Bound<'_, PyAny>>,
    at: Option<&Bound<'_, PyAny>>,
    along: Option<&Bound<'_, PyAny>>,
    density: Option<&Bound<'_, PyAny>>,
    count: Option<&Bound<'_, PyAny>>,
    spacing: Option<&Bound<'_, PyAny>>,
    facing: Option<&Bound<'_, PyAny>>,
    within: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    slope: Option<&Bound<'_, PyAny>>,
    mask: Option<&Bound<'_, PyAny>>,
    avoid: Option<&Bound<'_, PyAny>>,
    scale: Option<&Bound<'_, PyAny>>,
    align: Option<&Bound<'_, PyAny>>,
    turn: Option<&Bound<'_, PyAny>>,
    tilt: Option<&Bound<'_, PyAny>>,
    sink: Option<&Bound<'_, PyAny>>,
    clusters: Option<&Bound<'_, PyAny>>,
    weights: Option<&Bound<'_, PyAny>>,
    merge: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    pile: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let kinds = nodes_of("items", items)?;
    if kinds.is_empty() {
        return Err(PyValueError::new_err("items: give at least one Part or Group to scatter"));
    }
    let (over, region, along) = (some(over), some(region), some(along));
    let at_p = match some(at) {
        Some(o) => extract_point_like("at", o)?,
        None => Vec3::ZERO,
    };
    let on = match (over, region, along) {
        (_, Some(_), Some(_)) => {
            return Err(PyValueError::new_err("scatter: give region= or along=, not both"));
        }
        (Some(_), Some(_), None) => {
            return Err(PyValueError::new_err(
                "scatter: give over= (a part's surface) or region= (the ground), not both; use height=/facing= to keep copies to part of a surface",
            ));
        }
        (Some(o), None, None) => ScatterOn::Surface(surface_of(o)?),
        (None, Some(r), None) => ScatterOn::Ground(extract_region(r, at_p)?),
        (o, None, Some(a)) => {
            let rest = match o {
                Some(o) => Some(surface_of(o)?),
                None => None,
            };
            ScatterOn::Path(paths_of(a)?, rest)
        }
        (None, None, None) => {
            return Err(PyValueError::new_err(
                "scatter: say where copies go: over=part (its surface), region=(width, depth) or region=radius (the ground round at=), or along=path",
            ));
        }
    };
    if some(at).is_some() && region.is_none() {
        return Err(PyValueError::new_err("at: only used with region= (the centre of the ground area)"));
    }
    let n = kinds.len();
    let mut spec = ScatterSpec::new(kinds, on);
    if let Some(w) = some(weights) {
        let vals: Vec<f64> = if let Ok(l) = w.downcast::<PyList>() {
            l.iter().enumerate().map(|(i, o)| extract_finite_f64(&format!("weights[{i}]"), &o)).collect::<PyResult<_>>()?
        } else if let Ok(t) = w.downcast::<PyTuple>() {
            t.iter().enumerate().map(|(i, o)| extract_finite_f64(&format!("weights[{i}]"), &o)).collect::<PyResult<_>>()?
        } else {
            return Err(PyTypeError::new_err(format!(
                "weights: got {} {}; expected a list of {n} numbers, one per item",
                type_name(w),
                repr_short(w)
            )));
        };
        spec.weights = vals;
    }
    if let Some(d) = some(density) {
        spec.density = Some(extract_finite_f64("density", d)?);
    }
    if let Some(c) = some(count) {
        spec.count = Some(extract_count(c)?);
    }
    spec.spacing = opt_f64("spacing", spacing, spec.spacing)?;
    if let Some(f) = some(facing) {
        spec.facing = Some(extract_facing(f)?);
    }
    spec.within = opt_f64("within", within, spec.within)?;
    if let Some(h) = some(height) {
        spec.height = Some(pair("height", h, "(low, high) heights in metres")?);
    }
    if let Some(s) = some(slope) {
        spec.slope = Some(pair("slope", s, "(low, high) degrees from flat")?);
    }
    if let Some(m) = some(mask) {
        spec.masks = extract_masks(m)?;
    }
    if let Some(a) = some(avoid) {
        spec.avoid = nodes_of("avoid", a)?;
    }
    if let Some(s) = some(scale) {
        spec.scale = if s.downcast::<PyTuple>().is_ok() || s.downcast::<PyList>().is_ok() {
            pair("scale", s, "a factor or (low, high) factors")?
        } else {
            let f = extract_finite_f64("scale", s)?;
            (f, f)
        };
    }
    spec.align = opt_f64("align", align, spec.align)?;
    spec.turn = opt_f64("turn", turn, spec.turn)?;
    spec.tilt = opt_f64("tilt", tilt, spec.tilt)?;
    spec.sink = opt_f64("sink", sink, spec.sink)?;
    if let Some(c) = some(clusters) {
        spec.clusters = Some(extract_clusters(c)?);
    }
    if let Some(m) = some(merge) {
        if !m.is_instance_of::<PyBool>() {
            return Err(PyTypeError::new_err(format!("merge: got {} {}; expected True or False", type_name(m), repr_short(m))));
        }
        spec.merge = m.extract()?;
    }
    if let Some(pl) = some(pile) {
        if !pl.is_instance_of::<PyBool>() {
            return Err(PyTypeError::new_err(format!("pile: got {} {}; expected True or False", type_name(pl), repr_short(pl))));
        }
        spec.pile = pl.extract()?;
    }
    if let Some(nm) = some(name) {
        spec.name = Some(extract_str("name", nm)?);
    }
    spec.seed = match extract_optional_seed(seed)? {
        Some(s) => s,
        None => DetRng::derive_seed(current_build_seed(), &scatter_name(&spec)),
    };
    match core_scatter(spec).map_err(PyValueError::new_err)? {
        ScatterResult::Group(inner) => Ok(Py::new(py, PyGroup { inner })?.into_any()),
        ScatterResult::Part(inner) => Ok(Py::new(py, PyPart { inner })?.into_any()),
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(scatter, m)?)?;
    Ok(())
}
