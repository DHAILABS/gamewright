//! Slice 26 bindings: `mw.terrain`, `mw.splat`, `mw.carve`, `mw.cliff` and `_height_at`
//! (installed as `Part.height_at` / `Group.height_at` by `meshwright/_terrain.py`).

use meshwright_core::curves::DetailLevel;
use meshwright_core::math::{Direction, Vec3};
use meshwright_core::scene::{Group, SceneNode};
use meshwright_core::terrain::{
    build_terrain, default_layer_material, CarveKind, CarveSpec, CliffSpec, FlatSpec, GroundLine,
    SplatLayer, SplatRule, SplatSpec, TerrainKind, TerrainParams, TileAxes,
};
use meshwright_core::terrain_shape::{column_grids, grids_height_at, ColumnGrid, HeightGrid};
use std::sync::{Arc, Mutex};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString, PyTuple};

use crate::{
    current_build_seed, extract_color, extract_finite_f64, extract_optional_material,
    extract_optional_seed, extract_point_like, extract_positive_finite_f64, extract_str,
    repr_short, type_name, PyColor, PyGroup, PyMaterial, PyPart, PyPath, PyPoint,
};

/// A splat spec from `mw.splat(...)`.
#[pyclass(name = "Splat", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PySplat {
    pub(crate) inner: SplatSpec,
}

#[pymethods]
impl PySplat {
    fn __repr__(&self) -> String {
        let layers: Vec<String> = self
            .inner
            .layers
            .iter()
            .map(|l| format!("{}={:?}", l.name, l.rule.as_str()))
            .collect();
        format!("Splat({}, angle={}, noise={})", layers.join(", "), self.inner.angle, self.inner.noise)
    }

    /// Layer names in order.
    #[getter]
    fn layers(&self) -> Vec<String> {
        self.inner.layers.iter().map(|l| l.name.clone()).collect()
    }
}

/// A carved path or stream bed from `mw.carve(...)`.
#[pyclass(name = "Carve", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyCarve {
    pub(crate) inner: CarveSpec,
}

#[pymethods]
impl PyCarve {
    fn __repr__(&self) -> String {
        format!(
            "Carve(kind={:?}, width={}, depth={}, points={})",
            self.inner.kind.as_str(),
            self.inner.width,
            self.inner.depth,
            self.inner.line.points.len()
        )
    }
}

/// A cliff from `mw.cliff(...)`, built by `mw.terrain(..., cliffs=[...])`.
#[pyclass(name = "Cliff", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyCliff {
    pub(crate) inner: CliffSpec,
}

#[pymethods]
impl PyCliff {
    fn __repr__(&self) -> String {
        format!(
            "Cliff(height={}, depth={}, points={})",
            self.inner.height,
            self.inner.depth,
            self.inner.line.points.len()
        )
    }
}

fn items_of<'py>(arg: &str, obj: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    if let Ok(l) = obj.downcast::<PyList>() {
        Ok(l.iter().collect())
    } else if let Ok(t) = obj.downcast::<PyTuple>() {
        Ok(t.iter().collect())
    } else {
        Err(PyTypeError::new_err(format!(
            "{arg}: got {} {}; expected a list",
            type_name(obj),
            repr_short(obj)
        )))
    }
}

/// A ground line: an `mw.path` (heights used), `(x, y, z)` points (heights used) or `(x, z)`
/// pairs (the line follows the ground).
fn extract_ground_line(arg: &str, obj: &Bound<'_, PyAny>) -> PyResult<GroundLine> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPath>>() {
        let pts = p.inner.sample(DetailLevel::High);
        return Ok(GroundLine { points: pts, has_height: true });
    }
    let items = items_of(arg, obj).map_err(|_| {
        PyTypeError::new_err(format!(
            "{arg}: got {} {}; expected an mw.path(...), or a list of (x, z) pairs (following the ground) or (x, y, z) points",
            type_name(obj),
            repr_short(obj)
        ))
    })?;
    if items.len() < 2 {
        return Err(PyValueError::new_err(format!("{arg}: needs at least two points, got {}", items.len())));
    }
    let mut pts = Vec::with_capacity(items.len());
    let mut twos = 0;
    for it in &items {
        if it.extract::<PyRef<'_, PyPoint>>().is_err() {
            if let Ok(t) = it.downcast::<PyTuple>() {
                if t.len() == 2 {
                    let x = extract_finite_f64(arg, &t.get_item(0)?)?;
                    let z = extract_finite_f64(arg, &t.get_item(1)?)?;
                    pts.push(Vec3::new(x, 0.0, z));
                    twos += 1;
                    continue;
                }
            } else if let Ok(l) = it.downcast::<PyList>() {
                if l.len() == 2 {
                    let x = extract_finite_f64(arg, &l.get_item(0)?)?;
                    let z = extract_finite_f64(arg, &l.get_item(1)?)?;
                    pts.push(Vec3::new(x, 0.0, z));
                    twos += 1;
                    continue;
                }
            }
        }
        pts.push(extract_point_like(arg, it)?);
    }
    if twos != 0 && twos != pts.len() {
        return Err(PyValueError::new_err(format!(
            "{arg}: mixes (x, z) pairs and (x, y, z) points; use pairs to follow the ground, or points everywhere to set heights"
        )));
    }
    Ok(GroundLine { points: pts, has_height: twos == 0 })
}

fn opt<'a, 'py>(obj: Option<&'a Bound<'py, PyAny>>) -> Option<&'a Bound<'py, PyAny>> {
    obj.filter(|o| !o.is_none())
}

fn f64_or(arg: &str, obj: Option<&Bound<'_, PyAny>>, default: f64) -> PyResult<f64> {
    match opt(obj) {
        None => Ok(default),
        Some(o) => extract_finite_f64(arg, o),
    }
}

fn usize_or(arg: &str, obj: Option<&Bound<'_, PyAny>>, default: usize) -> PyResult<usize> {
    match opt(obj) {
        None => Ok(default),
        Some(o) => {
            if o.is_instance_of::<PyBool>() || !o.is_instance_of::<PyInt>() {
                return Err(PyTypeError::new_err(format!(
                    "{arg}: got {} {}; expected a non-negative integer",
                    type_name(o),
                    repr_short(o)
                )));
            }
            let v: i64 = o.extract()?;
            if v < 0 {
                return Err(PyValueError::new_err(format!("{arg}: invalid value {v}; must be >= 0")));
            }
            Ok(v as usize)
        }
    }
}

fn bool_or(arg: &str, obj: Option<&Bound<'_, PyAny>>, default: bool) -> PyResult<bool> {
    match opt(obj) {
        None => Ok(default),
        Some(o) if o.is_instance_of::<PyBool>() => o.extract(),
        Some(o) => Err(PyTypeError::new_err(format!("{arg}: got {} {}; expected True or False", type_name(o), repr_short(o)))),
    }
}

/// Slice 23b: `base=` is True, False, or a slab thickness in metres kept under the lowest point.
fn base_on(obj: Option<&Bound<'_, PyAny>>) -> PyResult<bool> {
    match opt(obj) {
        Some(o) if !o.is_instance_of::<PyBool>() && o.extract::<f64>().is_ok() => Ok(true),
        _ => bool_or("base", obj, true).map_err(|_| base_error(obj)),
    }
}

fn base_metres(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Option<f64>> {
    match opt(obj) {
        Some(o) if !o.is_instance_of::<PyBool>() => match o.extract::<f64>() {
            Ok(t) if t.is_finite() && t > 0.0 => Ok(Some(t)),
            _ => Err(base_error(obj)),
        },
        _ => Ok(None),
    }
}

fn base_error(obj: Option<&Bound<'_, PyAny>>) -> PyErr {
    let o = opt(obj);
    let got = o.map(|o| format!("{} {}", type_name(o), repr_short(o))).unwrap_or_default();
    PyTypeError::new_err(format!(
        "base: got {got}; expected True, False, or a slab thickness in metres kept under the deepest carve, such as base=0.1"
    ))
}

/// `mw.splat(grass="up", rock="steep", dirt="path", scree="foot", angle=35, noise=0.5)`.
#[pyfunction(signature = (*, angle=None, noise=None, **layers))]
fn splat(
    angle: Option<&Bound<'_, PyAny>>,
    noise: Option<&Bound<'_, PyAny>>,
    layers: Option<&Bound<'_, PyDict>>,
) -> PyResult<PySplat> {
    let angle = f64_or("angle", angle, 35.0)?;
    if !(5.0..=85.0).contains(&angle) {
        return Err(PyValueError::new_err(format!("angle: invalid value {angle}; must be between 5 and 85 degrees")));
    }
    let noise = f64_or("noise", noise, 0.5)?;
    if !(0.0..=1.0).contains(&noise) {
        return Err(PyValueError::new_err(format!("noise: invalid value {noise}; must be between 0 and 1")));
    }
    let Some(layers) = layers else {
        return Err(PyValueError::new_err(
            "splat: give at least one layer, e.g. mw.splat(grass=\"up\", rock=\"steep\", dirt=\"path\")",
        ));
    };
    let seed = current_build_seed();
    let mut out = Vec::new();
    for (k, v) in layers.iter() {
        let name: String = k.extract()?;
        let arg = format!("splat {name}");
        let (rule_obj, what): (Bound<'_, PyAny>, Option<Bound<'_, PyAny>>) = if v.is_instance_of::<PyString>() {
            (v.clone(), None)
        } else if let Ok(t) = v.downcast::<PyTuple>() {
            if t.len() != 2 {
                return Err(PyTypeError::new_err(format!(
                    "{arg}: expected a rule such as \"up\", or (rule, material or colour)"
                )));
            }
            (t.get_item(0)?, Some(t.get_item(1)?))
        } else {
            return Err(PyTypeError::new_err(format!(
                "{arg}: got {} {}; expected a rule such as \"up\", or (rule, material or colour)",
                type_name(&v),
                repr_short(&v)
            )));
        };
        let rule = SplatRule::parse(&extract_str(&arg, &rule_obj)?).map_err(|e| PyValueError::new_err(format!("{arg}: {e}")))?;
        let (material, color) = match what {
            Some(w) if w.extract::<PyRef<'_, PyMaterial>>().is_ok() => (extract_optional_material(&arg, Some(&w))?, None),
            Some(w) if w.is_instance_of::<PyString>() || w.extract::<PyRef<'_, PyColor>>().is_ok() => {
                (None, Some(extract_color(&arg, &w)?))
            }
            Some(w) => {
                return Err(PyTypeError::new_err(format!(
                    "{arg}: got {} {}; expected an mw.material(...) or a colour",
                    type_name(&w),
                    repr_short(&w)
                )))
            }
            None => match default_layer_material(&name, seed) {
                Some(m) => (Some(m), None),
                None => {
                    return Err(PyValueError::new_err(format!(
                        "{arg}: {name:?} is not a built-in layer (grass, meadow, moss, dirt, mud, rock, scree, gravel, sand, snow); give it a material: {name}=(\"{}\", mw.material(...))",
                        rule.as_str()
                    )))
                }
            },
        };
        out.push(SplatLayer { name, rule, material, color });
    }
    if out.is_empty() {
        return Err(PyValueError::new_err("splat: give at least one layer"));
    }
    Ok(PySplat { inner: SplatSpec { layers: out, angle, noise } })
}

/// `mw.carve(path, width=1.0, depth=0.12, kind="path")`.
#[pyfunction(signature = (path, *, width=None, depth=None, kind="path"))]
fn carve(
    path: &Bound<'_, PyAny>,
    width: Option<&Bound<'_, PyAny>>,
    depth: Option<&Bound<'_, PyAny>>,
    kind: &str,
) -> PyResult<PyCarve> {
    let kind = CarveKind::parse(kind).map_err(PyValueError::new_err)?;
    let line = extract_ground_line("path", path)?;
    let (dw, dd) = match kind {
        CarveKind::Path | CarveKind::Ford => (1.0, 0.12),
        CarveKind::Stream => (0.8, 0.3),
    };
    let width = f64_or("width", width, dw)?;
    let depth = f64_or("depth", depth, dd)?;
    if width <= 0.0 {
        return Err(PyValueError::new_err(format!("width: invalid value {width}; must be > 0")));
    }
    if depth < 0.0 {
        return Err(PyValueError::new_err(format!("depth: invalid value {depth}; must be >= 0")));
    }
    Ok(PyCarve { inner: CarveSpec { line, width, depth, kind } })
}

/// `mw.cliff(path, height, depth=1.2, ...)`.
#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (path, height, depth=None, *, seed=None, strata=None, ledges=None, rocks=None, overhang=None, facing=None, taper=None, sink=None, budget=None, material=None, name=None, fill=None))]
fn cliff(
    path: &Bound<'_, PyAny>,
    height: &Bound<'_, PyAny>,
    depth: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    strata: Option<&Bound<'_, PyAny>>,
    ledges: Option<&Bound<'_, PyAny>>,
    rocks: Option<&Bound<'_, PyAny>>,
    overhang: Option<&Bound<'_, PyAny>>,
    facing: Option<&Bound<'_, PyAny>>,
    taper: Option<&Bound<'_, PyAny>>,
    sink: Option<&Bound<'_, PyAny>>,
    budget: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    fill: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyCliff> {
    // Slice 23c: how far back the ground stays at the cliff's top (True or None: the whole tile).
    let fill_m = match opt(fill) {
        None => None,
        Some(o) if o.is_instance_of::<PyBool>() => {
            if o.extract::<bool>()? {
                None
            } else {
                Some(0.0)
            }
        }
        Some(o) => {
            let v = extract_finite_f64("fill", o)?;
            if v < 0.0 {
                return Err(PyValueError::new_err(format!("fill: invalid value {v}; give metres behind the cliff (>= 0), or True for the whole tile")));
            }
            Some(v)
        }
    };
    let line = extract_ground_line("path", path)?;
    let height = extract_positive_finite_f64("height", height)?;
    let depth = f64_or("depth", depth, 1.2)?;
    if depth < 0.3 {
        return Err(PyValueError::new_err(format!("depth: invalid value {depth}; a cliff must be at least 0.3 m deep")));
    }
    let strata = f64_or("strata", strata, 0.5)?;
    if !(0.0..=1.0).contains(&strata) {
        return Err(PyValueError::new_err(format!("strata: invalid value {strata}; must be between 0 and 1")));
    }
    let overhang = f64_or("overhang", overhang, 0.2)?;
    if !(0.0..=1.0).contains(&overhang) {
        return Err(PyValueError::new_err(format!("overhang: invalid value {overhang}; must be between 0 and 1 m")));
    }
    let sink = f64_or("sink", sink, 0.3)?;
    if !(0.05..=2.0).contains(&sink) {
        return Err(PyValueError::new_err(format!("sink: invalid value {sink}; must be between 0.05 and 2 m")));
    }
    let facing_dir = match opt(facing) {
        None => Direction::parse("front").map_err(PyValueError::new_err)?,
        Some(o) => Direction::parse_for_arg("facing", &extract_str("facing", o)?).map_err(PyValueError::new_err)?,
    };
    let f = facing_dir.unit_vec();
    if f.y.abs() > 0.5 {
        return Err(PyValueError::new_err("facing: a cliff faces a horizontal direction (front, back, left or right)"));
    }
    let budget = usize_or("budget", budget, 2500)?;
    if budget < 200 {
        return Err(PyValueError::new_err(format!("budget: invalid value {budget}; a cliff needs at least 200 triangles")));
    }
    Ok(PyCliff {
        inner: CliffSpec {
            line,
            height,
            depth,
            seed: extract_optional_seed(seed)?,
            strata,
            ledges: usize_or("ledges", ledges, 2)?.min(8),
            rocks: usize_or("rocks", rocks, 6)?.min(60),
            overhang,
            facing: Vec3::new(f.x, 0.0, f.z),
            taper: bool_or("taper", taper, true)?,
            sink,
            budget,
            material: extract_optional_material("material", opt(material))?,
            name: match opt(name) {
                None => None,
                Some(o) => Some(extract_str("name", o)?),
            },
            fill: fill_m,
        },
    })
}

fn extract_tile(obj: Option<&Bound<'_, PyAny>>) -> PyResult<TileAxes> {
    match opt(obj) {
        None => Ok(TileAxes::default()),
        Some(o) if o.is_instance_of::<PyBool>() => {
            let b: bool = o.extract()?;
            Ok(TileAxes { x: b, z: b })
        }
        Some(o) if o.is_instance_of::<PyString>() => {
            let s: String = o.extract()?;
            match s.trim().to_ascii_lowercase().as_str() {
                "left" | "right" | "x" => Ok(TileAxes { x: true, z: false }),
                "front" | "back" | "z" => Ok(TileAxes { x: false, z: true }),
                "both" | "all" => Ok(TileAxes { x: true, z: true }),
                _ => Err(PyValueError::new_err(format!(
                    "tile: unknown value {s:?}; use True (both axes), \"left\" (repeat left-right) or \"front\" (repeat front-back)"
                ))),
            }
        }
        Some(o) => Err(PyTypeError::new_err(format!(
            "tile: got {} {}; expected True, False, \"left\" or \"front\"",
            type_name(o),
            repr_short(o)
        ))),
    }
}

fn shape_bounds(obj: &Bound<'_, PyAny>) -> Option<meshwright_core::math::Aabb> {
    if let Ok(p) = obj.extract::<PyRef<'_, PyPart>>() {
        return Some(p.inner.bounds());
    }
    if let Ok(g) = obj.extract::<PyRef<'_, PyGroup>>() {
        return Some(g.inner.bounds());
    }
    None
}

fn extract_flats(obj: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<FlatSpec>> {
    let Some(o) = opt(obj) else { return Ok(Vec::new()) };
    let items = if shape_bounds(o).is_some() { vec![o.clone()] } else { items_of("flatten", o)? };
    let mut out = Vec::new();
    for it in items {
        if let Some(b) = shape_bounds(&it) {
            let margin = 0.12;
            out.push(FlatSpec::Rect {
                min_x: b.min.x - margin,
                max_x: b.max.x + margin,
                min_z: b.min.z - margin,
                max_z: b.max.z + margin,
                y: b.min.y,
            });
            continue;
        }
        let vals = items_of("flatten", &it).map_err(|_| {
            PyTypeError::new_err(format!(
                "flatten: got {} {}; expected a Part, a Group, or (x, z, radius) / (x, z, radius, y)",
                type_name(&it),
                repr_short(&it)
            ))
        })?;
        if vals.len() != 3 && vals.len() != 4 {
            return Err(PyValueError::new_err("flatten: a circle is (x, z, radius) or (x, z, radius, y)"));
        }
        let x = extract_finite_f64("flatten", &vals[0])?;
        let z = extract_finite_f64("flatten", &vals[1])?;
        let radius = extract_positive_finite_f64("flatten radius", &vals[2])?;
        let y = if vals.len() == 4 { Some(extract_finite_f64("flatten", &vals[3])?) } else { None };
        out.push(FlatSpec::Circle { x, z, radius, y });
    }
    Ok(out)
}

fn extract_carves(
    obj: Option<&Bound<'_, PyAny>>,
    width: f64,
    depth: f64,
) -> PyResult<Vec<CarveSpec>> {
    let Some(o) = opt(obj) else { return Ok(Vec::new()) };
    if let Ok(c) = o.extract::<PyRef<'_, PyCarve>>() {
        return Ok(vec![c.inner.clone()]);
    }
    if o.extract::<PyRef<'_, PyPath>>().is_ok() {
        return Ok(vec![CarveSpec { line: extract_ground_line("path", o)?, width, depth, kind: CarveKind::Path }]);
    }
    let items = items_of("path", o)?;
    if !items.is_empty() && items.iter().all(|i| i.extract::<PyRef<'_, PyCarve>>().is_ok() || i.extract::<PyRef<'_, PyPath>>().is_ok()) {
        let mut out = Vec::new();
        for i in items {
            if let Ok(c) = i.extract::<PyRef<'_, PyCarve>>() {
                out.push(c.inner.clone());
            } else {
                out.push(CarveSpec { line: extract_ground_line("path", &i)?, width, depth, kind: CarveKind::Path });
            }
        }
        return Ok(out);
    }
    Ok(vec![CarveSpec { line: extract_ground_line("path", o)?, width, depth, kind: CarveKind::Path }])
}

/// Slice 23c `heights=`: a function `(x, z) -> y` called at every vertex of the ground's grid, or
/// rows of heights (back edge first, each row from -x to +x), read bilinearly.
fn extract_heights(o: &Bound<'_, PyAny>, w: f64, d: f64, cell: Option<f64>) -> PyResult<HeightGrid> {
    if o.is_callable() {
        let (cols, rows) = meshwright_core::terrain_shape::vertex_grid(w, d, cell);
        let mut values = Vec::with_capacity(cols * rows);
        for j in 0..rows {
            let z = -d * 0.5 + d * j as f64 / (rows - 1) as f64;
            for i in 0..cols {
                let x = -w * 0.5 + w * i as f64 / (cols - 1) as f64;
                let y = o.call1((x, z))?;
                let y: f64 = y.extract().map_err(|_| {
                    PyTypeError::new_err(format!(
                        "heights: the function returned {} {} at x={x:.3}, z={z:.3}; expected a number of metres",
                        type_name(&y),
                        repr_short(&y)
                    ))
                })?;
                values.push(y);
            }
        }
        return HeightGrid::new(rows, cols, values).map_err(PyValueError::new_err);
    }
    let rows_in = items_of("heights", o)?;
    let mut values = Vec::new();
    let mut cols = 0;
    for (r, row) in rows_in.iter().enumerate() {
        let cells = items_of("heights", row)?;
        if r == 0 {
            cols = cells.len();
        } else if cells.len() != cols {
            return Err(PyValueError::new_err(format!(
                "heights: row {r} has {} values; every row must have {cols} (the first row's count)",
                cells.len()
            )));
        }
        for c in cells {
            values.push(c.extract::<f64>().map_err(|_| {
                PyTypeError::new_err(format!(
                    "heights: got {} {}; expected rows of numbers (metres) or a function (x, z) -> y",
                    type_name(&c),
                    repr_short(&c)
                ))
            })?);
        }
    }
    HeightGrid::new(rows_in.len(), cols, values).map_err(PyValueError::new_err)
}

/// `mw.terrain(width, depth, kind="hills", height=1.0, ...)`.
#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (width, depth=None, *, kind="hills", height=None, seed=None, erosion=None, tile=None, cell=None, rise=None, path=None, path_width=None, path_depth=None, flatten=None, cliffs=None, paint=None, color=None, material=None, name=None, base=None, heights=None, blend=None))]
fn terrain(
    py: Python<'_>,
    width: &Bound<'_, PyAny>,
    depth: Option<&Bound<'_, PyAny>>,
    kind: &str,
    height: Option<&Bound<'_, PyAny>>,
    seed: Option<&Bound<'_, PyAny>>,
    erosion: Option<&Bound<'_, PyAny>>,
    tile: Option<&Bound<'_, PyAny>>,
    cell: Option<&Bound<'_, PyAny>>,
    rise: Option<&Bound<'_, PyAny>>,
    path: Option<&Bound<'_, PyAny>>,
    path_width: Option<&Bound<'_, PyAny>>,
    path_depth: Option<&Bound<'_, PyAny>>,
    flatten: Option<&Bound<'_, PyAny>>,
    cliffs: Option<&Bound<'_, PyAny>>,
    paint: Option<&Bound<'_, PyAny>>,
    color: Option<&Bound<'_, PyAny>>,
    material: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
    base: Option<&Bound<'_, PyAny>>,
    heights: Option<&Bound<'_, PyAny>>,
    blend: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyObject> {
    let w = extract_positive_finite_f64("width", width)?;
    let d = match opt(depth) {
        None => w,
        Some(o) => extract_positive_finite_f64("depth", o)?,
    };
    let kind = TerrainKind::parse(kind).map_err(PyValueError::new_err)?;
    let pw = f64_or("path_width", path_width, 1.0)?;
    let pd = f64_or("path_depth", path_depth, 0.12)?;
    let cliffs_v = match opt(cliffs) {
        None => Vec::new(),
        Some(o) => {
            if let Ok(c) = o.extract::<PyRef<'_, PyCliff>>() {
                vec![c.inner.clone()]
            } else {
                let mut v = Vec::new();
                for it in items_of("cliffs", o)? {
                    let c = it.extract::<PyRef<'_, PyCliff>>().map_err(|_| {
                        PyTypeError::new_err(format!(
                            "cliffs: got {} {}; expected mw.cliff(...) values",
                            type_name(&it),
                            repr_short(&it)
                        ))
                    })?;
                    v.push(c.inner.clone());
                }
                v
            }
        }
    };
    let splat_v = match opt(paint) {
        None => None,
        Some(o) => Some(
            o.extract::<PyRef<'_, PySplat>>()
                .map_err(|_| {
                    PyTypeError::new_err(format!(
                        "paint: got {} {}; expected mw.splat(...)",
                        type_name(o),
                        repr_short(o)
                    ))
                })?
                .inner
                .clone(),
        ),
    };
    let cell_v = match opt(cell) {
        None => None,
        Some(o) => Some(extract_positive_finite_f64("cell", o)?),
    };
    let name_v = match opt(name) {
        None => None,
        Some(o) => Some(extract_str("name", o)?),
    };
    let heights_v = match opt(heights) {
        None => None,
        Some(o) => Some(extract_heights(o, w, d, cell_v)?),
    };
    let blend_v = match opt(blend) {
        None => None,
        Some(o) => Some(extract_positive_finite_f64("blend", o)?),
    };
    let params = TerrainParams {
        width: w,
        depth: d,
        kind,
        height: f64_or("height", height, 1.0)?,
        seed: extract_optional_seed(seed)?,
        erosion: f64_or("erosion", erosion, 0.0)?,
        tile: extract_tile(tile)?,
        cell: cell_v,
        rise: f64_or("rise", rise, 0.0)?,
        carves: extract_carves(path, pw, pd)?,
        flats: extract_flats(flatten)?,
        cliffs: cliffs_v,
        splat: splat_v,
        color: match opt(color) {
            None => None,
            Some(o) => Some(extract_color("color", o)?),
        },
        material: extract_optional_material("material", opt(material))?,
        name: name_v.clone(),
        base: base_on(base)?,
        base_m: base_metres(base)?,
        heights: heights_v,
        blend: blend_v,
    };
    let built = py
        .allow_threads(|| build_terrain(&params, current_build_seed()))
        .map_err(PyValueError::new_err)?;
    if built.cliffs.is_empty() {
        return Ok(Py::new(py, PyPart { inner: built.ground })?.into_any());
    }
    let mut children = vec![SceneNode::Part(built.ground)];
    for (c, r) in built.cliffs {
        children.push(SceneNode::Part(c));
        if let Some(r) = r {
            children.push(SceneNode::Part(r));
        }
    }
    let gname = match name_v {
        None => "terrain".to_string(),
        Some(n) if n == "terrain" => "terrain_set".to_string(),
        Some(n) => format!("{n}_terrain"),
    };
    let g = Group::new(gname, children).map_err(PyValueError::new_err)?;
    Ok(Py::new(py, PyGroup { inner: g })?.into_any())
}

/// Slice 23c: the column grids of the last Parts and Groups asked, by object. Parts and Groups
/// never change once made, and each entry holds its object, so its address is not reused.
type HeightCache = Vec<(Py<PyAny>, Arc<Vec<ColumnGrid>>)>;
static HEIGHT_CACHE: Mutex<HeightCache> = Mutex::new(Vec::new());
const HEIGHT_CACHE_LEN: usize = 8;

/// Highest surface of a Part or Group at `(x, z)`.
#[pyfunction]
fn _height_at(shape: &Bound<'_, PyAny>, x: f64, z: f64) -> PyResult<Option<f64>> {
    let hit = {
        let c = HEIGHT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        c.iter().find(|(o, _)| o.as_ptr() == shape.as_ptr()).map(|(_, g)| g.clone())
    };
    let grids = match hit {
        Some(g) => g,
        None => {
            let nodes = if let Ok(p) = shape.extract::<PyRef<'_, PyPart>>() {
                vec![SceneNode::Part(p.inner.clone())]
            } else if let Ok(g) = shape.extract::<PyRef<'_, PyGroup>>() {
                vec![SceneNode::Group(g.inner.clone())]
            } else {
                return Err(PyTypeError::new_err("height_at: expected a Part or Group"));
            };
            let g = Arc::new(column_grids(&nodes));
            let mut c = HEIGHT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if c.len() >= HEIGHT_CACHE_LEN {
                c.remove(0);
            }
            c.push((shape.clone().unbind(), g.clone()));
            g
        }
    };
    Ok(grids_height_at(&grids, x, z))
}

pub(crate) fn register_terrain_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PySplat>()?;
    m.add_class::<PyCarve>()?;
    m.add_class::<PyCliff>()?;
    m.add_function(wrap_pyfunction!(terrain, m)?)?;
    m.add_function(wrap_pyfunction!(splat, m)?)?;
    m.add_function(wrap_pyfunction!(carve, m)?)?;
    m.add_function(wrap_pyfunction!(cliff, m)?)?;
    m.add_function(wrap_pyfunction!(_height_at, m)?)?;
    Ok(())
}
