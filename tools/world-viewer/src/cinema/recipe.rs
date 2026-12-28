//! Serializable material packages. All strings are names, types or data.
//! Only the validated MaterialX compiler emits expressions from author input.
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, PathBuf},
};

pub(super) fn asset(root: &Path, name: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    ensure!(
        !name.is_empty()
            && !name.contains(['\\', ':'])
            && path.components().all(|p| matches!(p, Component::Normal(_))),
        "invalid relative asset {name}"
    );
    let root = if root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        root
    }
    .canonicalize()?;
    let file = root
        .join(path)
        .canonicalize()
        .with_context(|| format!("resolve {name}"))?;
    ensure!(
        file.starts_with(&root) && file.is_file(),
        "asset {name} outside package or not a file"
    );
    Ok(file)
}
#[derive(Clone, Copy, Default, Deserialize, Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Model {
    #[default]
    Standard,
    Ground,
    Foliage,
    Skin,
    Eye,
    Hair,
    Fur,
    Cloth,
    Enamel,
}
impl Model {
    fn kind(self) -> u32 {
        match self {
            Self::Standard => 0,
            Self::Ground => 5,
            Self::Foliage => 7,
            Self::Skin => 10,
            Self::Eye => 11,
            Self::Hair => 12,
            Self::Fur => 13,
            Self::Cloth => 14,
            Self::Enamel => 15,
        }
    }
}
#[derive(Clone, Copy, Default, Deserialize, Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Medium {
    #[default]
    Air,
    Glass,
    Lake,
    Ocean,
    River,
    Waterfall,
    Wine,
    Milk,
    Ice,
    Water,
}
impl Medium {
    // absorption per metre, diffuse scattering, IOR, thickness (zero uses
    // opaque scene depth), wave amplitude, angular rate and foam coverage.
    fn values(self) -> ([f32; 3], [f32; 3], f32, f32, f32, f32, f32) {
        match self {
            Self::Air => ([0.; 3], [0.; 3], 1., 0., 0., 0., 0.),
            Self::Glass => (
                [0.28, 0.083, 0.12],
                [0.015, 0.023, 0.026],
                1.52,
                0.012,
                0.,
                0.,
                0.,
            ),
            Self::Water => (
                [0.32, 0.078, 0.036],
                [0.018, 0.09, 0.12],
                1.333,
                0.09,
                0.,
                0.,
                0.,
            ),
            Self::Lake => (
                [0.82, 0.38, 0.54],
                [0.024, 0.116, 0.094],
                1.333,
                0.,
                0.038,
                1.25,
                0.15,
            ),
            Self::Ocean => (
                [0.43, 0.105, 0.052],
                [0.008, 0.086, 0.138],
                1.333,
                0.,
                0.31,
                1.45,
                0.87,
            ),
            Self::River => (
                [0.66, 0.37, 0.26],
                [0.048, 0.14, 0.173],
                1.333,
                0.,
                0.096,
                3.2,
                0.65,
            ),
            Self::Waterfall => (
                [1.54, 0.82, 0.65],
                [0.41, 0.62, 0.68],
                1.333,
                0.34,
                0.,
                4.4,
                0.74,
            ),
            Self::Wine => (
                [10., 128., 72.],
                [0.085, 0.003, 0.018],
                1.35,
                0.063,
                0.,
                0.,
                0.,
            ),
            Self::Milk => ([51., 62., 84.], [0.94, 0.88, 0.73], 1.35, 0.072, 0., 0., 0.),
            Self::Ice => ([1.5, 0.64, 0.3], [0.42, 0.69, 0.82], 1.31, 0.37, 0., 0., 0.),
        }
    }
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Optics {
    absorption: Option<[f32; 3]>,
    scatter: Option<[f32; 3]>,
    ior: Option<f32>,
    thickness: Option<f32>,
    waves: Option<f32>,
    speed: Option<f32>,
    foam: Option<f32>,
    flow: Option<[f32; 2]>,
}
fn vec3([x, y, z]: [f32; 3]) -> String {
    format!("vec3f({x:?},{y:?},{z:?})")
}
impl Optics {
    fn code(&self, medium: Medium, model: Model) -> Result<String> {
        let (a, s, i, t, w, h, f) = medium.values();
        let a = self.absorption.unwrap_or(a);
        let s = self.scatter.unwrap_or(s);
        let i = self.ior.unwrap_or(i);
        let t = self.thickness.unwrap_or(t);
        let w = self.waves.unwrap_or(w);
        let h = self.speed.unwrap_or(h);
        let f = self.foam.unwrap_or(f);
        let [x, z] = self.flow.unwrap_or([1., 0.32]);
        ensure!(
            a.iter().chain(&s).all(|v| (0.0..=1024.).contains(v))
                && (1.0..=3.).contains(&i)
                && (0.0..=1000.).contains(&t)
                && (0.0..=10.).contains(&w)
                && (0.0..=100.).contains(&h)
                && (0.0..=1.).contains(&f)
                && (0.0001..=1e6).contains(&(x * x + z * z)),
            "invalid optical coefficients or flow"
        );
        let water = matches!(medium, Medium::Lake | Medium::River | Medium::Ocean);
        let class = match medium {
            Medium::Air => 0,
            Medium::Waterfall => 3,
            Medium::Ice => 4,
            _ if water => 2,
            _ => 1,
        };
        Ok(format!(
            "Profile({}u,{class}u,{},{},{i:?},{t:?},{w:?},{h:?},{f:?},normalize(vec2f({x:?},{z:?})))",
            model.kind(),
            vec3(a),
            vec3(s)
        ))
    }
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Blend {
    #[default]
    Mix,
    Height,
    Coat,
    Detail,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Call {
    graph: String,
    constants: BTreeMap<String, f32>,
    signals: BTreeMap<String, usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    surface: Call,
    mask: Option<Call>,
    amount: Option<f32>,
    signal: Option<usize>,
    #[serde(default)]
    blend: Blend,
    #[serde(default)]
    invert: bool,
    transition: Option<f32>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Material {
    base: Call,
    model: Model,
    medium: Medium,
    optics: Optics,
    layers: Vec<Layer>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    #[serde(default)]
    graphs: BTreeMap<String, Value>,
    materials: BTreeMap<String, Value>,
    slots: Vec<String>,
    #[serde(default)]
    particles: u32,
}
/// A loaded package no longer depends on files for compilation.
/// Texture files are resolved relative to the package at bind time.
pub struct Recipe {
    sources: BTreeMap<String, String>,
    materials: BTreeMap<String, Material>,
    slots: Vec<String>,
    particles: u32,
}
#[derive(Serialize, Debug)]
pub struct SetReport {
    pub slots: Vec<String>,
    pub graphs: BTreeMap<String, crate::materialx::Report>,
    pub maps: Vec<(String, bool)>,
    pub refractive: bool,
    pub particles: u32,
    pub worst_case_reads: u32,
    pub worst_case_noise: u32,
    pub draws: usize,
    pub shader_bytes: usize,
}
fn merge(dst: &mut Value, src: &Value) {
    if let (Some(base), Some(add)) = (dst.as_object_mut(), src.as_object()) {
        for (key, v) in add {
            if v.is_null() {
                base.remove(key);
            } else {
                merge(base.entry(key).or_insert(Value::Null), v);
            }
        }
    } else {
        *dst = src.clone();
    }
}
fn inherit(materials: &BTreeMap<String, Value>, name: &str) -> Result<Material> {
    let mut chain = Vec::new();
    let mut key = name;
    loop {
        ensure!(
            chain.len() < 16 && !chain.contains(&key),
            "cycle or inheritance depth exceeds 16 at {key}"
        );
        chain.push(key);
        let record = materials
            .get(key)
            .with_context(|| format!("missing parent {key}"))?;
        ensure!(record.is_object(), "expected a material object for {key}");
        let Some(parent) = record.get("extends") else {
            break;
        };
        key = parent.as_str().context("extends must name a material")?;
    }
    let mut result = json!({});
    for name in chain.into_iter().rev() {
        merge(&mut result, &materials[name]);
    }
    result.as_object_mut().unwrap().remove("extends");
    Ok(serde_json::from_value(result)?)
}
impl Recipe {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(fs::metadata(path)?.len() <= 4 << 20, "oversized package");
        Self::parse(
            &fs::read_to_string(path)?,
            path.parent().unwrap_or(Path::new(".")),
        )
    }
    /// The package may contain inline JSON graphs or relative .mtlx / JSON file names.
    pub fn parse(text: &str, root: &Path) -> Result<Self> {
        ensure!(text.len() <= 4 << 20, "oversized package");
        let p: Package = serde_json::from_str(text)?;
        ensure!(
            (1..=256).contains(&p.slots.len())
                && p.materials.len() <= 256
                && p.graphs.len() <= 64
                && p.particles <= 1000000,
            "invalid package sizes"
        );
        let mut sources = BTreeMap::new();
        let mut bytes = 0;
        for (name, value) in p.graphs {
            ensure!(!name.is_empty() && name.len() <= 128, "invalid graph name");
            let source = if let Some(file) = value.get("source").and_then(Value::as_str) {
                let material = value["material"]
                    .as_str()
                    .context("source requires material name")?;
                ensure!(
                    value.as_object().unwrap().len() == 2,
                    "unsupported keys for source {file}"
                );
                let doc = crate::materialx::Document::load(root, Path::new(file))?;
                serde_json::to_string(
                    doc.graphs
                        .get(material)
                        .with_context(|| format!("missing material {material} in {file}"))?,
                )?
            } else if let Some(file) = value.as_str() {
                let path = asset(root, file)?;
                ensure!(
                    fs::metadata(&path)?.len() <= 1 << 20,
                    "oversized graph {file}"
                );
                let text = fs::read_to_string(path)?;
                let mut graph = crate::materialx::Graph::parse(&text)
                    .with_context(|| format!("graph {name} in {file}"))?;
                if let Some(parent) = Path::new(file)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                {
                    graph.rebase(parent)?;
                }
                serde_json::to_string(&graph)?
            } else {
                serde_json::to_string(&value)?
            };
            bytes += source.len();
            ensure!(bytes <= 16 << 20, "package graph budget exceeded");
            sources.insert(name, source);
        }
        let mut materials = BTreeMap::new();
        for name in p.materials.keys() {
            let mat = inherit(&p.materials, name).with_context(|| format!("material {name}"))?;
            ensure!(mat.layers.len() <= 8, "{name} exceeds eight layers");
            materials.insert(name.clone(), mat);
        }
        for name in &p.slots {
            ensure!(materials.contains_key(name), "unresolved material {name}");
        }
        Ok(Self {
            sources,
            materials,
            slots: p.slots,
            particles: p.particles,
        })
    }
    pub fn compile(&self, quality: Quality) -> Result<(Plan, SetReport)> {
        self.compile_with_effects(quality, STANDARD_EFFECTS)
    }
    /// Link a trusted game module implementing deform, illuminate, emit, opacity and grade.
    /// The module can call stock_illuminate to keep the shared material response.
    pub fn compile_with_effects(
        &self,
        quality: Quality,
        effects: &str,
    ) -> Result<(Plan, SetReport)> {
        let mut lib = Library::default();
        let mut programs = BTreeMap::new();
        for (i, (name, source)) in self.sources.iter().enumerate() {
            let p = lib
                .compile_bound(source, quality, 12)
                .with_context(|| format!("graph {name}"))?;
            programs.insert(name.clone(), (format!("graph_{i}"), p));
        }
        let mut used = BTreeSet::new();
        let mut surfaces="fn instance_surface(id:u32,input:GwInputs)->GwSurface{var ctx=input;var a=neutral(input.n);switch id{".to_owned();
        let mut cutout = String::from("fn needs_cutout(id:u32)->bool{switch id{");
        let mut profiles = "fn profile(id:u32)->Profile{switch id{".to_owned();
        let mut refractive = false;
        let mut worst = (0, 0);
        for (slot, name) in self.slots.iter().enumerate() {
            let mat = &self.materials[name];
            let profile = mat
                .optics
                .code(mat.medium, mat.model)
                .with_context(|| format!("material {name}"))?;
            profiles += &format!("case {slot}u:{{return {profile};}}");
            refractive |= mat.medium != Medium::Air;
            if programs
                .get(&mat.base.graph)
                .is_some_and(|(_, p)| p.report.mask || p.report.blend)
            {
                cutout += &format!("case {slot}u:{{return true;}}");
            }
            let mut cost = (0, 0);
            let mut call = |c: &Call, var: &str| -> Result<String> {
                let (func, p) = programs
                    .get(&c.graph)
                    .with_context(|| format!("unknown graph '{}' on {name}", c.graph))?;
                used.insert(c.graph.clone());
                cost.0 += p.report.texture_reads;
                cost.1 += p.report.noise_evaluations;
                let mut args = p.defaults();
                for (k, v) in &c.constants {
                    p.set(&mut args, k, *v)
                        .with_context(|| format!("{name}.{}", c.graph))?;
                }
                let mut pins = args.map(|x| format!("{x:?}"));
                for (k, &ch) in &c.signals {
                    ensure!(
                        ch < 4 && !c.constants.contains_key(k),
                        "bad or conflicting signal {name}.{k}"
                    );
                    let pin = p
                        .report
                        .parameters
                        .iter()
                        .position(|(id, _)| id == k)
                        .with_context(|| format!("unknown pin {name}.{k}"))?;
                    pins[pin] = format!("input.params[{ch}]");
                }
                Ok(format!(
                    "ctx.params=vec4f({});{var}={func}(ctx);",
                    pins.join(",")
                ))
            };
            surfaces += &format!("case {slot}u:{{");
            if !mat.base.graph.is_empty() {
                surfaces += &call(&mat.base, "a")?;
            } else {
                ensure!(
                    mat.base.constants.is_empty() && mat.base.signals.is_empty(),
                    "pins need a base graph on {name}"
                );
            }
            for (i, l) in mat.layers.iter().enumerate() {
                let amount = l.amount.unwrap_or(1.);
                let width = l.transition.unwrap_or(0.15);
                ensure!(
                    (0.0..=1.).contains(&amount) && (0.001..=1.).contains(&width),
                    "invalid amount or transition on {name} layer {i}"
                );
                surfaces += &call(&l.surface, &format!("let top_{i}"))
                    .with_context(|| format!("layer {i} on {name}"))?;
                let mut mask = "1.".to_string();
                if let Some(m) = &l.mask {
                    surfaces += &call(m, &format!("let mask_{i}"))
                        .with_context(|| format!("mask {i} on {name}"))?;
                    mask = format!("mask_{i}.base.x");
                }
                if l.invert {
                    mask = format!("(1.-{mask})");
                }
                if let Some(ch) = l.signal {
                    ensure!(ch < 4, "bad layer signal on {name}");
                    mask = format!("{mask}*input.params[{ch}]");
                }
                let op = match l.blend {
                    Blend::Mix => 0,
                    Blend::Height => 1,
                    Blend::Coat => 2,
                    Blend::Detail => 3,
                };
                surfaces += &format!(
                    "a=stack_layers(a,top_{i},saturate({amount:?}*{mask}),{op}u,{width:?},input.n);"
                );
            }
            ensure!(
                cost.0 <= 96 && cost.1 <= 256,
                "slot {slot} ({name}) exceeds 96 texture reads or 256 noise evaluations"
            );
            worst = (worst.0.max(cost.0), worst.1.max(cost.1));
            surfaces += "return a;}";
        }
        surfaces += "default:{return a;}}}";
        profiles += "default:{return Profile();}}}";
        cutout += "default:{return false;}}}";
        let hooks = format!(
            "{cutout}\n{profiles}\n{surfaces}\n{}\n{}\n{effects}\n{}",
            include_str!("stack.wgsl"),
            include_str!("stock.wgsl"),
            if refractive {
                include_str!("liquid.wgsl")
            } else {
                ""
            }
        );
        let entries = used
            .iter()
            .map(|k| {
                (
                    programs[k].0.as_str(),
                    Domain::Surface,
                    self.sources[k].as_str(),
                )
            })
            .collect::<Vec<_>>();
        let mut plan = compile(&mut lib, &entries, quality, &hooks, self.particles)?;
        plan.materials = self.slots.clone();
        let report = SetReport {
            slots: self.slots.clone(),
            graphs: programs
                .into_iter()
                .map(|(k, (_, p))| (k, p.report.clone()))
                .collect(),
            maps: plan.maps.clone(),
            refractive,
            particles: self.particles,
            worst_case_reads: worst.0,
            worst_case_noise: worst.1,
            draws: plan.draws.len(),
            shader_bytes: plan.code.len(),
        };
        Ok((plan, report))
    }
}
impl SetReport {
    /// Uncompressed base level RGBA8 footprint. Distinct sRGB and raw views
    /// currently require two uploads. Check each file in the package.
    pub fn textures(&self, root: &Path) -> Result<u64> {
        let mut bytes = 0u64;
        for (name, _) in &self.maps {
            let img = image::open(asset(root, name)?).with_context(|| format!("decode {name}"))?;
            bytes += u64::from(img.width()) * u64::from(img.height()) * 4;
        }
        Ok(bytes)
    }
}
