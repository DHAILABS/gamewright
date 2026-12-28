//! MaterialX 1.39 real-time profile. No executable strings from the input are copied into WGSL.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use std::sync::LazyLock;
mod emit;
mod layers;
mod library;
pub use library::{Domain, Library, Linked, Quality};
mod document;
pub mod studio;
mod xml;
pub use document::{Assignment, Document};

pub const PORTS: &str = include_str!("ports.json");
type Signature = Map<String, (String, String, bool)>;
static LIB: LazyLock<Map<String, Map<String, Vec<Signature>>>> =
    LazyLock::new(|| serde_json::from_str(PORTS).unwrap());

#[derive(Clone, Deserialize, Serialize, Debug)]
pub struct Node {
    pub op: String,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(flatten)]
    pub inputs: Map<String, Value>,
}
#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Map<String, Node>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub output: String,
    pub nodes: usize,
    pub reachable: usize,
    pub texture_reads: u32,
    pub noise_evaluations: u32,
    pub parameters: Vec<(String, f32)>,
    pub image: Option<String>,
    pub maps: Vec<(String, bool)>,
    pub animated: bool,
    pub blend: bool,
    pub mask: bool,
}
/// A validated material function with a deterministic parameter layout.
#[derive(Debug)]
pub struct Program {
    pub report: Report,
    wgsl: String,
    /// Opaque glTF shading with just the colour, metalness and roughness
    /// supplied by the graph. The default dielectric has no extra optics.
    pub(crate) plain_pbr: bool,
}
impl Program {
    pub fn source(&self) -> &str {
        &self.wgsl
    }
    pub fn defaults(&self) -> [f32; 4] {
        std::array::from_fn(|i| self.report.parameters.get(i).map_or(0., |x| x.1))
    }
    pub fn set(&self, params: &mut [f32; 4], key: &str, value: f32) -> Result<()> {
        ensure!(value.is_finite(), "non-finite parameter");
        let i = self
            .report
            .parameters
            .iter()
            .position(|x| x.0 == key)
            .with_context(|| format!("unknown parameter {key}"))?;
        params[i] = value;
        Ok(())
    }
}
fn raw(v: &Value) -> &Value {
    v.get("value").unwrap_or(v)
}
fn link(v: &Value) -> Option<&str> {
    raw(v).as_str()?.strip_prefix('@')
}
fn width(t: &str) -> usize {
    match t {
        "color3" | "vector3" => 3,
        "color4" | "vector4" => 4,
        "vector2" => 2,
        _ => 1,
    }
}
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}
fn number(s: &str) -> Result<f32> {
    let v = s.trim().parse::<f32>()?;
    ensure!(v.is_finite(), "expected a finite number");
    Ok(v)
}
fn literal(t: &str, v: &Value) -> Result<String> {
    let text = match raw(v) {
        Value::Array(a) => a
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => bail!("expected literal or @node"),
    };
    match t {
        "boolean" => ensure!(
            matches!(text.as_str(), "true" | "false"),
            "expected boolean"
        ),
        "integer" => {
            text.parse::<i32>()?;
        }
        "string" | "filename" => ensure!(
            text.len() <= 1024 && !text.chars().any(char::is_control),
            "invalid string"
        ),
        "BSDF" | "material" | "surfaceshader" => bail!("expected node link"),
        _ => {
            let parts = text.split(',').map(number).collect::<Result<Vec<_>>>()?;
            ensure!(parts.len() == width(t), "expected {t}");
        }
    }
    Ok(text)
}
impl Graph {
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= 1024 * 1024, "graph exceeds 1 MiB");
        let text = text.trim_start_matches('\u{feff}').trim();
        let g: Self = if text.starts_with('<') {
            xml::read(text)?
        } else {
            serde_json::from_str(text)?
        };
        ensure!(
            (1..=256).contains(&g.nodes.len()),
            "expected 1 to 256 nodes"
        );
        for (name, n) in &g.nodes {
            ensure!(valid_id(name), "invalid node name {name}");
            g.signature(n)
                .with_context(|| format!("{name} ({})", n.op))?;
        }
        Ok(g)
    }
    fn signature(&self, n: &Node) -> Result<&'static Signature> {
        let sigs = LIB
            .get(&n.op)
            .with_context(|| format!("unsupported node {}", n.op))?
            .get(&n.ty)
            .with_context(|| format!("unsupported result type {}", n.ty))?;
        let mut errors = Set::new();
        for sig in sigs {
            let check = || -> Result<()> {
                for (p, v) in &n.inputs {
                    let (t, _, uniform) = sig
                        .get(p)
                        .with_context(|| format!("unknown or unsupported port {p}"))?;
                    if v.is_object() {
                        ensure!(
                            v.get("type") == Some(&json!(t)) && v.as_object().unwrap().len() == 2,
                            "{p} expects {t}"
                        );
                    }
                    if let Some(id) = link(v) {
                        ensure!(!uniform, "{p} must be uniform");
                        let other = self
                            .nodes
                            .get(id)
                            .with_context(|| format!("{p} refers to missing node {id}"))?;
                        ensure!(
                            &other.ty == t,
                            "{p} expects {t}, {id} provides {}",
                            other.ty
                        );
                    } else {
                        literal(t, v).with_context(|| format!("invalid {t} literal for {p}"))?;
                    }
                }
                Ok(())
            };
            match check() {
                Ok(()) => return Ok(sig),
                Err(e) => {
                    errors.insert(format!("{e:#}"));
                }
            }
        }
        bail!("{}", errors.into_iter().collect::<Vec<_>>().join(" or "))
    }
    pub fn to_mtlx(&self) -> Result<String> {
        xml::write(self)
    }
    /// A JSON merge patch against the authoring representation. The caller can swap
    /// in the returned graph only after a complete, successful compilation.
    pub fn edited(&self, patch: &str) -> Result<Self> {
        fn apply(target: &mut Value, change: Value) {
            if let Value::Object(updates) = change {
                if !target.is_object() {
                    *target = json!({});
                }
                let target = target.as_object_mut().unwrap();
                for (name, next) in updates {
                    if next.is_null() {
                        target.remove(&name);
                    } else {
                        apply(target.entry(name).or_insert(Value::Null), next);
                    }
                }
            } else {
                *target = change;
            }
        }
        ensure!(patch.len() <= 1024 * 1024, "patch exceeds 1 MiB");
        let mut target = serde_json::to_value(self)?;
        apply(&mut target, serde_json::from_str(patch)?);
        let graph = Self::parse(&serde_json::to_string(&target)?)?;
        graph.compile(None)?;
        Ok(graph)
    }
    fn visit<'a>(
        &'a self,
        id: &'a str,
        stack: &mut Set<&'a str>,
        order: &mut Vec<&'a str>,
    ) -> Result<()> {
        if order.contains(&id) {
            return Ok(());
        }
        ensure!(stack.len() < 64, "graph depth exceeds 64 at {id}");
        ensure!(stack.insert(id), "cycle through {id}");
        for dep in self
            .nodes
            .get(id)
            .with_context(|| format!("missing node {id}"))?
            .inputs
            .values()
            .filter_map(link)
        {
            self.visit(dep, stack, order)?;
        }
        stack.remove(id);
        order.push(id);
        Ok(())
    }
    /// Select a named result for intermediate previews. Unreachable nodes stay out of the shader.
    pub fn compile(&self, output: Option<&str>) -> Result<Program> {
        self.compile_bound(output, 5)
    }
    fn compile_bound(&self, output: Option<&str>, limit: usize) -> Result<Program> {
        let out = if let Some(id) = output {
            id
        } else {
            let mut roots = self
                .nodes
                .iter()
                .filter(|(_, n)| n.ty == "material")
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>();
            if roots.is_empty() {
                let used = self
                    .nodes
                    .values()
                    .flat_map(|n| n.inputs.values().filter_map(link))
                    .collect::<Set<_>>();
                roots.extend(
                    self.nodes
                        .keys()
                        .map(String::as_str)
                        .filter(|k| !used.contains(k)),
                );
            }
            ensure!(
                roots.len() == 1,
                "expected one output, use --output NAME for multiple roots or check for a cycle"
            );
            roots[0]
        };
        let mut order = vec![];
        let mut stack = Set::new();
        self.visit(out, &mut stack, &mut order)?;
        let reachable = order.len();
        for id in self.nodes.keys() {
            self.visit(id, &mut stack, &mut order)?;
        }
        let mut report = Report {
            output: out.into(),
            nodes: order.len(),
            reachable,
            parameters: vec![],
            texture_reads: 0,
            noise_evaluations: 0,
            image: None,
            maps: vec![],
            animated: false,
            blend: false,
            mask: false,
        };
        for (id, node) in &self.nodes {
            if node.op == "constant" && node.ty == "float" && id.starts_with("gw_") {
                let val = match node.inputs.get("value") {
                    Some(v) => number(&literal("float", v)?)?,
                    None => 0.,
                };
                report.parameters.push((id.clone(), val));
            }
        }
        ensure!(
            report.parameters.len() <= 4,
            "only four live gw_ floats per material"
        );
        let mut code = String::from(include_str!("functions.wgsl"));
        code.push_str("\nfn gw_material(ctx:GwInputs)->GwSurface {\n");
        let mut emitted = Map::new();
        let mut unused = report.clone();
        let mut common = Map::new();
        for (i, id) in order.iter().enumerate() {
            let node = &self.nodes[*id];
            let active = i < reachable;
            let old_cost = (report.texture_reads, report.noise_evaluations);
            let expr = emit::expression(
                id,
                node,
                self.signature(node)?,
                &emitted,
                if active { &mut report } else { &mut unused },
            )
            .with_context(|| format!("{id} ({})", node.op))?;
            if active && let Some(previous) = common.get(&expr) {
                emitted.insert(*id, String::clone(previous));
                (report.texture_reads, report.noise_evaluations) = old_cost;
                continue;
            }
            let var = format!("gw_n{i}");
            if active {
                code.push_str(&format!("  let {var} = {expr}; // {id}\n"));
                common.insert(expr, var.clone());
            }
            emitted.insert(*id, var);
        }
        let result = &emitted[out];
        let ty = &self.nodes[out].ty;
        let result = match ty.as_str() {
            "BSDF" | "material" | "surfaceshader" => result.clone(),
            t => {
                let c = match width(t) {
                    1 => format!("vec3f({result})"),
                    2 => format!("vec3f({result},0.)"),
                    _ => format!("{result}.xyz"),
                };
                format!("GwSurface({c},0.,0.45,ctx.n,vec3f(0.),1.,1.,GwLayer())")
            }
        };
        code.push_str(&format!("  return {result};\n}}\n"));
        ensure!(
            report.noise_evaluations <= 128 && report.texture_reads <= 32,
            "material exceeds 128 noise evaluations or 32 texture reads"
        );
        ensure!(
            report.maps.len() <= limit,
            "material uses {} independent maps, this target supports {limit}",
            report.maps.len()
        );
        let declarations = layers::LOCAL
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let slot = if index == 0 { 0 } else { index + 1 };
                format!("@group(0) @binding({slot}) var {name}:texture_2d<f32>;")
            })
            .collect::<String>();
        let check =
            format!("{declarations} @group(0) @binding(1) var paint_sampler:sampler;\n{code}");
        validate_wgsl(&check)?;
        let output = &self.nodes[out];
        let surface = if output.op == "surfacematerial" {
            output.inputs.get("surfaceshader").and_then(link).and_then(|id| self.nodes.get(id))
        } else {
            Some(output)
        };
        let plain_pbr = report.maps.is_empty() && surface.is_some_and(|s| {
            s.op == "gltf_pbr" && s.inputs.keys().all(|k| {
                matches!(k.as_str(), "base_color" | "metallic" | "roughness")
            })
        });
        Ok(Program { report, wgsl: code, plain_pbr })
    }
}
pub(super) fn validate_wgsl(code: &str) -> Result<()> {
    let m = naga::front::wgsl::parse_str(code)
        .map_err(|e| anyhow::anyhow!("{}", e.emit_to_string(code)))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&m)
    .map_err(|e| anyhow::anyhow!("{}", e.emit_to_string(code)))?;
    Ok(())
}

#[cfg(test)]
mod tests;

pub const MAX_PROGRAMS: usize = 16;

pub(crate) fn install(source: &str, programs: &[&Program]) -> std::result::Result<String, String> {
    if programs.len() > MAX_PROGRAMS
        || programs.iter().map(|p| p.report.reachable).sum::<usize>() > 768
    {
        return Err("scene exceeds 16 graphs or 768 reachable nodes".into());
    }
    let (head, rest) = source
        .split_once("// GW_BEGIN")
        .ok_or("missing material hook")?;
    let (_, tail) = rest.split_once("// GW_END").ok_or("missing material end")?;
    let helpers = include_str!("functions.wgsl");
    let mut src = format!("{head}\n{helpers}\nconst GW_COUNT={};\n", programs.len());
    let mut cases = String::new();
    let mut plain = Vec::new();
    for (i, mat) in programs.iter().enumerate() {
        let name = format!("gw_material_{i}");
        src += &mat
            .source()
            .strip_prefix(helpers)
            .unwrap()
            .replacen("gw_material", &name, 1);
        let case = format!("case {}:{{return {name}(ctx);}}\n", i + 1);
        cases += &case;
        if mat.plain_pbr { plain.push((name, case)); }
    }
    // The draw already selected an eligible slot. With a single such
    // material, leave the compiler a direct call with constant PBR factors.
    let layer = match plain.as_slice() {
        [] => "return GwSurface();".to_owned(),
        [(name, _)] => format!("return {name}(ctx);"),
        _ => {
            let arms = plain.iter().map(|(_, case)| case.as_str()).collect::<String>();
            format!("switch i32(look.scroll.z){{{arms} default:{{return GwSurface();}}}}")
        }
    };
    src += &format!(
        "fn gw_inputs(v:Painted,face:vec3f)->GwInputs{{
        return GwInputs(v.p,v.object,face,v.uv.xy+moved(),cam.eye_time.w,look.custom,normalize(cam.eye_time.xyz-v.p));
    }}
    fn gw_vertex_layer(v:Painted,face:vec3f)->GwSurface{{
        let ctx=gw_inputs(v,face);
        {layer}
    }}
    fn gw_eval(v:Painted,face:vec3f)->GwSurface{{
        var result=gw_dispatch(gw_inputs(v,face));
        if look.scroll.w>0.5 {{
            let uv=v.uv.xy+moved();
            let paint=textureSample(paint_map,paint_sampler,uv);
            result.base*=paint.rgb;
            result.alpha*=paint.a;
            if dot(look.c.rgb,look.c.rgb)>0. {{result.glow+=look.c.rgb*glow_share(v.own.y)*textureSample(glow_map,paint_sampler,uv).rgb;}}
        }}
        return result;
    }}
    fn gw_dispatch(ctx:GwInputs)->GwSurface{{
        switch i32(look.scroll.z){{{cases} default:{{return GwSurface();}}}}
    }}\n{tail}"
    );
    Ok(src)
}
