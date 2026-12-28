//! Link small graphs as typed functions into a vertex, particle, volume or post pass.
use super::*;
use std::sync::Arc;

#[derive(Debug, Default, Copy, Clone, PartialOrd, Ord, Eq, PartialEq, clap::ValueEnum)]
pub enum Quality {
    Economy,
    #[default]
    Full,
}
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Domain {
    Vertex,
    Surface,
    Particle,
    Volume,
    Post,
}
/// Bindings in order, with independent views for colour and raw data.
/// Slot 1 is the sampler, the first image occupies slot 2.
#[derive(Debug)]
pub struct Linked {
    pub shader: String,
    pub maps: Vec<(String, bool)>,
}
#[derive(Default)]
pub struct Library {
    definitions: Map<String, Graph>,
    cache: Map<(String, Quality, usize), Arc<Program>>,
}
impl Library {
    /// Scalar and vector constant nodes prefixed arg_ are the public pins.
    /// A call site is a node whose op is the registered function name.
    pub fn define(&mut self, name: &str, source: &str) -> Result<()> {
        ensure!(
            valid_id(name) && !LIB.contains_key(name),
            "bad or reserved function name"
        );
        let graph = self.parse(source)?;
        graph.compile(None)?;
        self.definitions.insert(name.into(), graph);
        Ok(())
    }
    pub fn parse(&self, source: &str) -> Result<Graph> {
        if !source.trim_start().starts_with('{') || self.definitions.is_empty() {
            return Graph::parse(source);
        }
        ensure!(source.len() <= 1 << 20, "oversized graph");
        let mut g: Graph = serde_json::from_str(source)?;
        let calls = g
            .nodes
            .iter()
            .filter(|(_, n)| self.definitions.contains_key(&n.op))
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        for name in calls {
            let node = g.nodes.remove(&name).unwrap();
            let def = &self.definitions[&node.op];
            let root = def.compile(None)?.report.output;
            ensure!(
                def.nodes[&root].ty == node.ty,
                "{name} output type mismatch"
            );
            let rename = |id: &str| {
                if id == root {
                    name.clone()
                } else {
                    format!("{name}__{id}")
                }
            };
            let mut inputs = node.inputs;
            for (key, n) in &def.nodes {
                let mut sub = n.clone();
                for val in sub.inputs.values_mut() {
                    if let Some(from) = link(val) {
                        *val = json!(format!("@{}", rename(from)));
                    }
                }
                if let Some(port) = key.strip_prefix("arg_") {
                    ensure!(n.op == "constant", "{key} is not a constant");
                    if let Some(v) = inputs.remove(port) {
                        sub.inputs.insert("value".into(), v);
                    }
                }
                ensure!(
                    g.nodes.len() < 256 && g.nodes.insert(rename(key), sub).is_none(),
                    "too many nodes or duplicate name"
                );
            }
            ensure!(inputs.is_empty(), "unknown pins on {name}");
        }
        Graph::parse(&serde_json::to_string(&g)?)
    }
    /// Content-keyed, per-library cache. Failed edits never replace a good program.
    pub fn compile(&mut self, source: &str, quality: Quality) -> Result<Arc<Program>> {
        self.compile_bound(source, quality, 5)
    }
    pub(crate) fn compile_bound(
        &mut self,
        source: &str,
        quality: Quality,
        limit: usize,
    ) -> Result<Arc<Program>> {
        let g = self.parse(source)?;
        let key = (g.to_mtlx()?, quality, limit);
        if let Some(p) = self.cache.get(&key) {
            return Ok(p.clone());
        }
        let p = Arc::new(g.variant(None, quality, limit)?);
        if self.cache.len() >= 64 {
            self.cache.pop_first();
        }
        self.cache.insert(key, p.clone());
        Ok(p)
    }
    /// The calling pass supplies GwInputs. ctx.params carries four draw-specific signals.
    pub fn link(
        &mut self,
        entries: &[(&str, Domain, &str)],
        quality: Quality,
        host: &str,
    ) -> Result<String> {
        let linked = self.link_maps(entries, quality, host)?;
        ensure!(
            linked.maps.is_empty(),
            "use link_maps for image-backed graphs"
        );
        Ok(linked.shader)
    }
    /// Link programs for a single pass family. Names in generated expressions
    /// are remapped before concatenation, so slots are local to each graph.
    pub fn link_maps(
        &mut self,
        entries: &[(&str, Domain, &str)],
        quality: Quality,
        host: &str,
    ) -> Result<Linked> {
        self.link_slots(entries, quality, host, &[2, 3, 4, 5, 6, 7, 8, 9])
    }
    pub(crate) fn link_slots(
        &mut self,
        entries: &[(&str, Domain, &str)],
        quality: Quality,
        host: &str,
        slots: &[u32],
    ) -> Result<Linked> {
        let mut code = include_str!("functions.wgsl").to_owned();
        let mut maps = Vec::new();
        let mut nodes = 0;
        ensure!(entries.len() <= 64, "too many linked programs");
        let mut names = Set::new();
        for &(name, stage, source) in entries {
            ensure!(
                valid_id(name) && names.insert(name),
                "invalid or duplicate graph entry point"
            );
            let p = self.compile_bound(
                source,
                quality,
                if slots.len() > 8 { slots.len() } else { 5 },
            )?;
            nodes += p.report.reachable;
            ensure!(nodes <= 4096, "linked shader exceeds 4096 nodes");
            let f = p
                .source()
                .split_once("fn gw_material(")
                .context("missing compiled function")?
                .1;
            if stage == Domain::Vertex {
                ensure!(
                    !f.contains("gw_bump(") && !f.contains("gw_normalmap("),
                    "vertex graphs cannot use derivatives"
                );
            }
            let mut body = f.to_owned();
            for (map, local) in p.report.maps.iter().zip(layers::LOCAL) {
                let slot = maps.iter().position(|m| m == map).unwrap_or_else(|| {
                    maps.push(map.clone());
                    maps.len() - 1
                });
                ensure!(
                    slot < slots.len(),
                    "graph {name} needs texture {} ({}) but the pass supports {}",
                    slot + 1,
                    map.0,
                    slots.len()
                );
                body = body.replace(local, &format!("gw_tex_{slot}"));
            }
            code += &format!("\nfn {name}({body}");
        }
        if !maps.is_empty() {
            code.push_str("\n@group(0) @binding(1) var paint_sampler:sampler;\n");
            for (i, &binding) in slots.iter().take(maps.len()).enumerate() {
                code += &format!(
                    "@group(0) @binding({}) var gw_tex_{i}:texture_2d<f32>;\n",
                    binding
                );
            }
        }
        code.push_str(host);
        validate_wgsl(&code)?;
        Ok(Linked { shader: code, maps })
    }
}
impl Graph {
    pub fn compile_quality(&self, out: Option<&str>, quality: Quality) -> Result<Program> {
        self.variant(out, quality, 5)
    }
    pub(super) fn variant(
        &self,
        out: Option<&str>,
        quality: Quality,
        limit: usize,
    ) -> Result<Program> {
        if quality == Quality::Full {
            return self.compile_bound(out, limit);
        }
        let mut variant = self.clone();
        for node in variant.nodes.values_mut() {
            if matches!(node.op.as_str(), "fractal2d" | "fractal3d") {
                let oct = node
                    .inputs
                    .get("octaves")
                    .map(|v| literal("integer", v))
                    .transpose()?
                    .unwrap_or_else(|| "3".into())
                    .parse::<i32>()?;
                ensure!((1..=8).contains(&oct), "expected 1 to 8 octaves");
                node.inputs.insert("octaves".into(), json!(oct.min(3)));
            }
        }
        variant.compile_bound(out, limit)
    }
}
