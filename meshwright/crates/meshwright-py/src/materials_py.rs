//! Slice 32 PyO3 bindings: `mw.base(...)` (a parametric base), `mw.mask.*` (mask sources and
//! operations), `mw.layer(...)` and `mw.layers(...)` (materials stacked by masks).

use meshwright_core::layers::{direction_vector, LayerSpec, Mask, NoiseKind};
use meshwright_core::principled::{BaseParams, Recipe};
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use crate::edit_py::PySelection;
use crate::{
    current_build_seed, extract_color, extract_optional_finite_f64, extract_optional_seed,
    extract_optional_str, extract_required_material, fmt_f64, repr_short, type_name, PyColor,
    PyImage, PyMaterial,
};

// ---------------------------------------------------------------------------
// mw.base(...)
// ---------------------------------------------------------------------------

#[pyclass(name = "Base", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyBase {
    pub(crate) inner: BaseParams,
}

#[pymethods]
impl PyBase {
    #[getter]
    fn name(&self) -> &str {
        &self.inner.name
    }
    #[getter]
    fn color(&self) -> PyColor {
        PyColor { inner: self.inner.color.clone() }
    }
    #[getter]
    fn roughness(&self) -> f64 {
        self.inner.roughness
    }
    #[getter]
    fn metal(&self) -> f64 {
        self.inner.metal
    }
    #[getter]
    fn ior(&self) -> f64 {
        self.inner.ior
    }
    #[getter]
    fn specular(&self) -> f64 {
        self.inner.specular
    }
    #[getter]
    fn sheen(&self) -> f64 {
        self.inner.sheen
    }
    #[getter]
    fn anisotropy(&self) -> f64 {
        self.inner.anisotropy
    }
    #[getter]
    fn coat(&self) -> f64 {
        self.inner.coat
    }
    #[getter]
    fn transmission(&self) -> f64 {
        self.inner.transmission
    }
    #[getter]
    fn subsurface(&self) -> f64 {
        self.inner.subsurface
    }
    #[getter]
    fn iridescence(&self) -> f64 {
        self.inner.iridescence
    }
    #[getter]
    fn dispersion(&self) -> f64 {
        self.inner.dispersion
    }
    #[getter]
    fn relief(&self) -> f64 {
        self.inner.relief
    }

    fn __repr__(&self) -> String {
        let p = &self.inner;
        let mut s = format!(
            "Base({:?}, color={:?}, roughness={}, metal={}",
            p.name,
            p.color.hex,
            fmt_f64(p.roughness),
            fmt_f64(p.metal)
        );
        for (k, v, d) in [
            ("ior", p.ior, 1.5),
            ("specular", p.specular, 0.5),
            ("sheen", p.sheen, 0.0),
            ("anisotropy", p.anisotropy, 0.0),
            ("coat", p.coat, 0.0),
            ("transmission", p.transmission, 0.0),
            ("subsurface", p.subsurface, 0.0),
            ("iridescence", p.iridescence, 0.0),
            ("dispersion", p.dispersion, 0.0),
        ] {
            if (v - d).abs() > 1e-9 {
                s.push_str(&format!(", {k}={}", fmt_f64(v)));
            }
        }
        s.push(')');
        s
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        let eq = other.extract::<PyRef<'_, PyBase>>().is_ok_and(|o| o.inner == self.inner);
        match op {
            CompareOp::Eq => Ok(eq),
            CompareOp::Ne => Ok(!eq),
            _ => Err(PyTypeError::new_err("Base only supports == and !=")),
        }
    }
}

fn opt_f(name: &str, o: Option<&Bound<'_, PyAny>>, d: f64) -> PyResult<f64> {
    extract_optional_finite_f64(name, o, d)
}

fn opt_color(name: &str, o: Option<&Bound<'_, PyAny>>) -> PyResult<Option<meshwright_core::math::Color>> {
    match o {
        None => Ok(None),
        Some(x) if x.is_none() => Ok(None),
        Some(x) => Ok(Some(extract_color(name, x)?)),
    }
}

/// A parametric base (Principled-style dials, each written as its glTF extension); pass it to
/// mw.material(...).
///
/// color: base colour (a palette entry such as pal.steel is checked as the palette's own).
/// roughness 0..1; metal 0..1; ior (dielectric index); specular 0..1 (0.5 = 4 % reflectance).
/// sheen 0..1 with sheen_color (default: a paler base colour) and sheen_roughness 0..1: cloth's
/// lit rim. anisotropy 0..1 stretches highlights along the surface's u, turned by
/// anisotropy_angle degrees. coat 0..1 and coat_roughness: a clear coat. transmission 0..1 with
/// thickness (metres) and attenuation (the colour light takes on crossing it). subsurface 0..1
/// with subsurface_color: light through skin or wax. iridescence 0..1 with iridescence_ior and
/// iridescence_thickness (nm, thin to thick): an oil or soap film. dispersion 0..1: fire in gems.
/// relief (normal-map strength 0..1), relief_scale (metres per feature) and relief_kind (smooth,
/// orange_peel, bead, rubber, grain, brushed, polished, spangle, hammered, pores, mottle, bone,
/// horn, fibres, cardboard, cork, concrete, asphalt, marble, cracks, ...): the surface's small
/// shape. name: the glTF material name.
#[allow(clippy::too_many_arguments)]
#[pyfunction(signature = (color, *, roughness=None, metal=None, ior=None, specular=None, sheen=None,
    sheen_color=None, sheen_roughness=None, anisotropy=None, anisotropy_angle=None, coat=None,
    coat_roughness=None, transmission=None, thickness=None, attenuation=None, subsurface=None,
    subsurface_color=None, iridescence=None, iridescence_ior=None, iridescence_thickness=None,
    dispersion=None, relief=None, relief_scale=None, relief_kind=None, name=None))]
pub(crate) fn base(
    color: &Bound<'_, PyAny>,
    roughness: Option<&Bound<'_, PyAny>>,
    metal: Option<&Bound<'_, PyAny>>,
    ior: Option<&Bound<'_, PyAny>>,
    specular: Option<&Bound<'_, PyAny>>,
    sheen: Option<&Bound<'_, PyAny>>,
    sheen_color: Option<&Bound<'_, PyAny>>,
    sheen_roughness: Option<&Bound<'_, PyAny>>,
    anisotropy: Option<&Bound<'_, PyAny>>,
    anisotropy_angle: Option<&Bound<'_, PyAny>>,
    coat: Option<&Bound<'_, PyAny>>,
    coat_roughness: Option<&Bound<'_, PyAny>>,
    transmission: Option<&Bound<'_, PyAny>>,
    thickness: Option<&Bound<'_, PyAny>>,
    attenuation: Option<&Bound<'_, PyAny>>,
    subsurface: Option<&Bound<'_, PyAny>>,
    subsurface_color: Option<&Bound<'_, PyAny>>,
    iridescence: Option<&Bound<'_, PyAny>>,
    iridescence_ior: Option<&Bound<'_, PyAny>>,
    iridescence_thickness: Option<&Bound<'_, PyAny>>,
    dispersion: Option<&Bound<'_, PyAny>>,
    relief: Option<&Bound<'_, PyAny>>,
    relief_scale: Option<&Bound<'_, PyAny>>,
    relief_kind: Option<&Bound<'_, PyAny>>,
    name: Option<&Bound<'_, PyAny>>,
) -> PyResult<PyBase> {
    let mut p = BaseParams::new(extract_color("color", color)?);
    p.roughness = opt_f("roughness", roughness, p.roughness)?;
    p.metal = opt_f("metal", metal, p.metal)?;
    p.ior = opt_f("ior", ior, p.ior)?;
    p.specular = opt_f("specular", specular, p.specular)?;
    p.sheen = opt_f("sheen", sheen, p.sheen)?;
    p.sheen_color = opt_color("sheen_color", sheen_color)?;
    p.sheen_roughness = opt_f("sheen_roughness", sheen_roughness, p.sheen_roughness)?;
    p.anisotropy = opt_f("anisotropy", anisotropy, p.anisotropy)?;
    p.anisotropy_angle = opt_f("anisotropy_angle", anisotropy_angle, p.anisotropy_angle)?;
    p.coat = opt_f("coat", coat, p.coat)?;
    p.coat_roughness = opt_f("coat_roughness", coat_roughness, p.coat_roughness)?;
    p.transmission = opt_f("transmission", transmission, p.transmission)?;
    p.thickness = opt_f("thickness", thickness, p.thickness)?;
    p.attenuation = opt_color("attenuation", attenuation)?;
    p.subsurface = opt_f("subsurface", subsurface, p.subsurface)?;
    p.subsurface_color = opt_color("subsurface_color", subsurface_color)?;
    p.iridescence = opt_f("iridescence", iridescence, p.iridescence)?;
    p.iridescence_ior = opt_f("iridescence_ior", iridescence_ior, p.iridescence_ior)?;
    if let Some(t) = iridescence_thickness.filter(|t| !t.is_none()) {
        let pair: (f64, f64) = t.extract().map_err(|_| {
            PyTypeError::new_err(format!(
                "iridescence_thickness: got {} {}; expected (low, high) in nanometres",
                type_name(t),
                repr_short(t)
            ))
        })?;
        p.iridescence_thickness = pair;
    }
    p.dispersion = opt_f("dispersion", dispersion, p.dispersion)?;
    p.relief = opt_f("relief", relief, p.relief)?;
    p.relief_scale = opt_f("relief_scale", relief_scale, p.relief_scale)?;
    if let Some(k) = extract_optional_str("relief_kind", relief_kind)? {
        p.recipe = Recipe::parse(&k).map_err(PyValueError::new_err)?;
    } else if p.relief > 0.0 {
        p.recipe = Recipe::OrangePeel;
    }
    if let Some(n) = extract_optional_str("name", name)? {
        if n.trim().is_empty() {
            return Err(PyValueError::new_err("name: expected a non-empty string"));
        }
        p.name = n;
    }
    p.validate().map_err(PyValueError::new_err)?;
    Ok(PyBase { inner: p })
}

// ---------------------------------------------------------------------------
// mw.mask.*
// ---------------------------------------------------------------------------

#[pyclass(name = "Mask", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyMask {
    pub(crate) inner: Mask,
}

fn to_mask(arg: &str, o: &Bound<'_, PyAny>) -> PyResult<Mask> {
    if let Ok(m) = o.extract::<PyRef<'_, PyMask>>() {
        return Ok(m.inner.clone());
    }
    if let Ok(v) = o.extract::<f64>() {
        if v.is_finite() {
            return Ok(Mask::Const(v));
        }
    }
    Err(PyTypeError::new_err(format!(
        "{arg}: got {} {}; expected a Mask (mw.mask.edges(...), ...) or a number",
        type_name(o),
        repr_short(o)
    )))
}

fn wrap(m: Mask) -> PyMask {
    PyMask { inner: m }
}

#[pymethods]
impl PyMask {
    fn __mul__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Mul(Box::new(self.inner.clone()), Box::new(to_mask("other", other)?))))
    }
    fn __rmul__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Mul(Box::new(to_mask("other", other)?), Box::new(self.inner.clone()))))
    }
    fn __add__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Add(Box::new(self.inner.clone()), Box::new(to_mask("other", other)?))))
    }
    fn __radd__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Add(Box::new(to_mask("other", other)?), Box::new(self.inner.clone()))))
    }
    fn __sub__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Sub(Box::new(self.inner.clone()), Box::new(to_mask("other", other)?))))
    }
    fn __rsub__(&self, other: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        Ok(wrap(Mask::Sub(Box::new(to_mask("other", other)?), Box::new(self.inner.clone()))))
    }

    /// Hard (or `soft`) cut at `at`: 1 above, 0 below.
    #[pyo3(signature = (at=0.5, soft=0.05))]
    fn threshold(&self, at: f64, soft: f64) -> PyResult<PyMask> {
        if !at.is_finite() || !soft.is_finite() || !(0.0..=1.0).contains(&soft) {
            return Err(PyValueError::new_err(format!(
                "threshold: invalid at={at}, soft={soft}; soft must be in [0.0, 1.0]"
            )));
        }
        Ok(wrap(Mask::Threshold { m: Box::new(self.inner.clone()), at, soft }))
    }

    /// Soften over `radius` metres (procedural sources only; baked sources stay per texel).
    fn blur(&self, radius: f64) -> PyResult<PyMask> {
        if !radius.is_finite() || !(0.0..=1.0).contains(&radius) {
            return Err(PyValueError::new_err(format!(
                "blur: invalid radius {radius}; must be in [0.0, 1.0] metres"
            )));
        }
        Ok(wrap(Mask::Blur { m: Box::new(self.inner.clone()), radius }))
    }

    /// Stretch `[lo, hi]` to `[0, 1]`.
    fn remap(&self, lo: f64, hi: f64) -> PyResult<PyMask> {
        if !lo.is_finite() || !hi.is_finite() {
            return Err(PyValueError::new_err("remap: lo and hi must be finite numbers"));
        }
        Ok(wrap(Mask::Remap { m: Box::new(self.inner.clone()), lo, hi }))
    }

    /// `1 - mask`.
    fn invert(&self) -> PyMask {
        wrap(Mask::Invert(Box::new(self.inner.clone())))
    }

    fn __invert__(&self) -> PyMask {
        self.invert()
    }

    fn __repr__(&self) -> String {
        format!("Mask({})", self.inner.describe())
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        let eq = other.extract::<PyRef<'_, PyMask>>().is_ok_and(|o| o.inner == self.inner);
        match op {
            CompareOp::Eq => Ok(eq),
            CompareOp::Ne => Ok(!eq),
            _ => Err(PyTypeError::new_err("Mask only supports == and !=")),
        }
    }
}

/// `mw.mask`: the mask sources.
#[pyclass(name = "mask", frozen, module = "meshwright")]
pub(crate) struct PyMaskSources;

fn check_pos(name: &str, v: f64, hi: f64) -> PyResult<f64> {
    if !v.is_finite() || v <= 0.0 || v > hi {
        return Err(PyValueError::new_err(format!(
            "{name}: invalid value {v}; must be > 0 and at most {hi}"
        )));
    }
    Ok(v)
}

#[pymethods]
impl PyMaskSources {
    /// Within `width` metres of a convex edge (at most 0.011, the bake's edge reach).
    #[staticmethod]
    #[pyo3(signature = (width=0.004))]
    fn edges(width: f64) -> PyResult<PyMask> {
        Ok(wrap(Mask::Edges { width: check_pos("width", width, 0.011)? }))
    }
    #[staticmethod]
    fn curvature() -> PyMask {
        wrap(Mask::Curvature)
    }
    #[staticmethod]
    fn cavity() -> PyMask {
        wrap(Mask::Cavity)
    }
    #[staticmethod]
    fn occlusion() -> PyMask {
        wrap(Mask::Occlusion)
    }
    /// 0 below `lo`, 1 above `hi` (metres above the ground).
    #[staticmethod]
    fn height(lo: f64, hi: f64) -> PyResult<PyMask> {
        if !lo.is_finite() || !hi.is_finite() || hi < lo {
            return Err(PyValueError::new_err(format!(
                "height: invalid range ({lo}, {hi}); expected lo <= hi in metres"
            )));
        }
        Ok(wrap(Mask::Height { lo, hi }))
    }
    #[staticmethod]
    #[pyo3(signature = (direction="up"))]
    fn facing(direction: &str) -> PyResult<PyMask> {
        let dir = direction_vector(direction).map_err(PyValueError::new_err)?;
        Ok(wrap(Mask::Facing { dir, name: direction.trim().to_ascii_lowercase() }))
    }
    /// Noise with features about `scale` metres across.
    #[staticmethod]
    #[pyo3(signature = (scale=0.1, kind="cloud", seed=None, angle=None))]
    fn noise(scale: f64, kind: &str, seed: Option<&Bound<'_, PyAny>>, angle: Option<f64>) -> PyResult<PyMask> {
        let k = NoiseKind::parse(kind).map_err(PyValueError::new_err)?;
        let s = extract_optional_seed(seed)?.unwrap_or_else(current_build_seed);
        let sc = check_pos("scale", scale, 100.0)?;
        // Slice 32b: `angle` turns streaks from running down the surface (0) toward level (90).
        if let Some(a) = angle {
            if !a.is_finite() || !(-360.0..=360.0).contains(&a) {
                return Err(PyValueError::new_err(format!("angle: invalid value {a}; must be in [-360, 360] degrees")));
            }
            if k != NoiseKind::Streaks {
                return Err(PyValueError::new_err(format!(
                    "angle: only kind=\"streaks\" has a direction (got kind={:?})",
                    k.as_str()
                )));
            }
            if a != 0.0 {
                return Ok(wrap(Mask::Streaks { scale: sc, seed: s, angle: a }));
            }
        }
        Ok(wrap(Mask::Noise { scale: sc, kind: k, seed: s }))
    }
    /// Stripes along the surface's `u` (or `v`): `width` metres wide, `gap` metres apart
    /// (a single stripe when `gap` is None).
    #[staticmethod]
    #[pyo3(signature = (along="u", width=0.02, gap=None, offset=0.0))]
    fn stripes(along: &str, width: f64, gap: Option<f64>, offset: f64) -> PyResult<PyMask> {
        // Slice 32b: asset words. "level": bands at a height above the ground (offset = the band's
        // lower edge in metres up); "upright": bars running up the sides (as "v").
        let key = along.trim().to_ascii_lowercase();
        let level = key == "level";
        let along_u = match key.as_str() {
            "u" => true,
            "v" | "upright" | "level" => false,
            other => {
                return Err(PyValueError::new_err(format!(
                    "along: unknown value {other:?}; expected 'level' (bands at a height above the ground), 'upright' (bars up the sides), 'u' or 'v'"
                )))
            }
        };
        let w = check_pos("width", width, 100.0)?;
        let g = match gap {
            Some(g) if g.is_finite() && g >= 0.0 => g,
            Some(g) => return Err(PyValueError::new_err(format!("gap: invalid value {g}; must be >= 0"))),
            None => 1000.0,
        };
        if !offset.is_finite() {
            return Err(PyValueError::new_err("offset: must be a finite number"));
        }
        if level {
            return Ok(wrap(Mask::Level { width: w, gap: g, offset }));
        }
        Ok(wrap(Mask::Stripes { along_u, width: w, gap: g, offset }))
    }
    /// A picture's brightness, `size` metres per repeat.
    #[staticmethod]
    #[pyo3(signature = (image, size=1.0))]
    fn image(image: &Bound<'_, PyAny>, size: f64) -> PyResult<PyMask> {
        let img = image.extract::<PyRef<'_, PyImage>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "image: got {} {}; expected mw.image(name)",
                type_name(image),
                repr_short(image)
            ))
        })?;
        Ok(wrap(Mask::Image { image: Box::new(img.inner.clone()), size: check_pos("size", size, 100.0)? }))
    }
    /// The faces of a face selection (`part.faces(...)`): 1 on them, 0 elsewhere.
    #[staticmethod]
    fn region(selection: &Bound<'_, PyAny>) -> PyResult<PyMask> {
        let sel = selection.extract::<PyRef<'_, PySelection>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "region: got {} {}; expected a face Selection (part.faces(...))",
                type_name(selection),
                repr_short(selection)
            ))
        })?;
        if sel.inner.kind != meshwright_core::edit::SelKind::Faces {
            return Err(PyValueError::new_err(format!(
                "region: expected a face selection (part.faces(...)), got an edge selection ({})",
                sel.inner.label
            )));
        }
        Ok(wrap(Mask::Region { sel: Box::new(sel.inner.clone()) }))
    }
    /// A constant mask (`mw.mask.constant(0.5)`).
    #[staticmethod]
    fn constant(value: f64) -> PyResult<PyMask> {
        if !value.is_finite() {
            return Err(PyValueError::new_err("constant: must be a finite number"));
        }
        Ok(wrap(Mask::Const(value)))
    }
}

// ---------------------------------------------------------------------------
// mw.layer(...) and mw.layers(...)
// ---------------------------------------------------------------------------

#[pyclass(name = "Layer", frozen, module = "meshwright")]
#[derive(Clone)]
pub(crate) struct PyLayer {
    pub(crate) inner: LayerSpec,
}

#[pymethods]
impl PyLayer {
    #[getter]
    fn material(&self) -> PyMaterial {
        PyMaterial { inner: (*self.inner.material).clone() }
    }
    #[getter]
    fn mask(&self) -> PyMask {
        wrap(self.inner.mask.clone())
    }
    #[getter]
    fn opacity(&self) -> f64 {
        self.inner.opacity
    }
    fn __repr__(&self) -> String {
        format!(
            "Layer({:?}, mask={}, opacity={})",
            self.inner.material.base_name(),
            self.inner.mask.describe(),
            fmt_f64(self.inner.opacity)
        )
    }
}

#[pyfunction(signature = (material, *, mask, opacity=1.0))]
pub(crate) fn layer(material: &Bound<'_, PyAny>, mask: &Bound<'_, PyAny>, opacity: f64) -> PyResult<PyLayer> {
    let m = extract_required_material("material", material)?;
    let mk = to_mask("mask", mask)?;
    let inner = LayerSpec::new(m, mk, opacity).map_err(PyValueError::new_err)?;
    Ok(PyLayer { inner })
}

#[pyfunction]
pub(crate) fn layers(base_material: &Bound<'_, PyAny>, layers: &Bound<'_, PyAny>) -> PyResult<PyMaterial> {
    let base = extract_required_material("base_material", base_material)?;
    if !base.layers.is_empty() {
        return Err(PyValueError::new_err(
            "base_material: already has layers; list every layer in one mw.layers(...)",
        ));
    }
    let items: Vec<Bound<'_, PyAny>> = if let Ok(l) = layers.downcast::<PyList>() {
        l.iter().collect()
    } else if let Ok(t) = layers.downcast::<PyTuple>() {
        t.iter().collect()
    } else {
        return Err(PyTypeError::new_err(format!(
            "layers: got {} {}; expected a list of mw.layer(...)",
            type_name(layers),
            repr_short(layers)
        )));
    };
    if items.is_empty() {
        return Err(PyValueError::new_err("layers: expected at least one mw.layer(...)"));
    }
    if items.len() > 8 {
        return Err(PyValueError::new_err(format!(
            "layers: {} layers; use at most 8 in one material",
            items.len()
        )));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, it) in items.iter().enumerate() {
        let l = it.extract::<PyRef<'_, PyLayer>>().map_err(|_| {
            PyTypeError::new_err(format!(
                "layers[{i}]: got {} {}; expected mw.layer(material, mask=...)",
                type_name(it),
                repr_short(it)
            ))
        })?;
        out.push(l.inner.clone());
    }
    Ok(PyMaterial { inner: base.with_layers(out) })
}

/// Material from a `Base` with every other setting at its default (for `material=mw.base(...)`).
pub(crate) fn material_from_base(b: &PyBase) -> PyResult<meshwright_core::material::MaterialSpec> {
    meshwright_core::material::MaterialSpec::new_principled(
        b.inner.clone(),
        None,
        None,
        None,
        0.0,
        0.0,
        1.0,
        current_build_seed(),
        None,
        None,
    )
    .map_err(PyValueError::new_err)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBase>()?;
    m.add_class::<PyMask>()?;
    m.add_class::<PyMaskSources>()?;
    m.add_class::<PyLayer>()?;
    m.add_function(wrap_pyfunction!(base, m)?)?;
    m.add_function(wrap_pyfunction!(layer, m)?)?;
    m.add_function(wrap_pyfunction!(layers, m)?)?;
    Ok(())
}
