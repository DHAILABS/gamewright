//! Import a bounded family of MaterialX documents from one asset root.
//! The single-graph reader never performs I/O or follows includes.
use super::*;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Serialize, Debug)]
pub struct Assignment {
    pub look: String,
    pub name: String,
    pub geom: String,
    pub material: String,
}
#[derive(Default, Debug, Serialize)]
pub struct Document {
    pub graphs: Map<String, Graph>,
    pub assignments: Vec<Assignment>,
}
fn relative(parent: &Path, reference: &str) -> Result<PathBuf> {
    ensure!(
        !reference.is_empty() && !reference.contains([':', '\\']),
        "invalid package path {reference}"
    );
    let mut dest = PathBuf::new();
    for part in parent.join(reference).components() {
        match part {
            Component::CurDir => (),
            Component::Normal(s) => dest.push(s),
            Component::ParentDir => ensure!(dest.pop(), "path leaves package: {reference}"),
            _ => bail!("absolute package path {reference}"),
        }
    }
    ensure!(!dest.as_os_str().is_empty(), "empty package path");
    Ok(dest)
}
impl Graph {
    /// Rebase filenames after flattening relative material and nodegraph prefixes.
    pub fn rebase(&mut self, parent: &Path) -> Result<()> {
        for n in self.nodes.values_mut() {
            for (port, input) in &mut n.inputs {
                if !matches!(port.as_str(), "file" | "filex" | "filey" | "filez") {
                    continue;
                }
                let dst = if input.is_object() {
                    &mut input["value"]
                } else {
                    input
                };
                if let Some(name) = dst.as_str() {
                    let file = relative(parent, name)?;
                    *dst = json!(
                        file.to_str()
                            .context("texture name must be UTF-8")?
                            .replace('\\', "/")
                    );
                }
            }
        }
        Ok(())
    }
    fn isolate(&self, id: &str) -> Result<Self> {
        let mut order = vec![];
        self.visit(id, &mut Set::new(), &mut order)?;
        ensure!(order.len() <= 256, "{id} exceeds 256 nodes");
        Ok(Graph {
            nodes: order
                .into_iter()
                .map(|k| (k.to_string(), self.nodes[k].clone()))
                .collect(),
        })
    }
}
impl Document {
    /// The explicit root allows references like ../../Images when they stay inside the package.
    pub fn load(root: &Path, entry: &Path) -> Result<Self> {
        // Path::parent on a bare package filename returns the empty path.
        let root = root.join(".").canonicalize()?;
        let mut todo = vec![(
            relative(Path::new(""), entry.to_str().context("invalid path")?)?,
            Set::new(),
        )];
        let mut done = Set::new();
        let mut result = Self::default();
        let mut bytes = 0;
        while let Some((file, mut ancestors)) = todo.pop() {
            let full = root
                .join(&file)
                .canonicalize()
                .with_context(|| format!("open {}", file.display()))?;
            ensure!(
                full.starts_with(&root) && full.is_file(),
                "include outside asset directory"
            );
            ensure!(
                ancestors.len() < 16 && ancestors.insert(full.clone()),
                "cyclic include or depth exceeds 16"
            );
            if !done.insert(full.clone()) {
                continue;
            }
            ensure!(done.len() <= 64, "too many includes");
            let len = fs::metadata(&full)?.len();
            ensure!(
                len <= 1 << 20 && bytes + len <= 16 << 20,
                "oversized material library"
            );
            bytes += len;
            let text = fs::read_to_string(&full)?;
            let doc = roxmltree::Document::parse_with_options(
                &text,
                roxmltree::ParsingOptions {
                    nodes_limit: 16384,
                    ..Default::default()
                },
            )?;
            let el = doc.root_element();
            let parent = file.parent().context("missing parent")?;
            for node in el.children().filter(|n| n.is_element()) {
                if node.has_tag_name(("http://www.w3.org/2001/XInclude", "include")) {
                    ensure!(
                        node.attribute("parse").unwrap_or("xml") == "xml"
                            && node.attribute("xpointer").is_none(),
                        "unsupported XInclude options"
                    );
                    let href = node.attribute("href").context("missing include href")?;
                    ensure!(todo.len() < 64, "too many includes");
                    todo.push((relative(parent, href)?, ancestors.clone()));
                }
                if node.has_tag_name("look") {
                    let look = node.attribute("name").context("unnamed look")?;
                    for a in node.children().filter(|a| a.is_element()) {
                        ensure!(
                            a.has_tag_name("materialassign"),
                            "unsupported assignment in {look}"
                        );
                        result.assignments.push(Assignment {
                            look: look.into(),
                            name: a
                                .attribute("name")
                                .context("missing assignment name")?
                                .into(),
                            geom: a
                                .attribute("geom")
                                .context("missing geometry selector")?
                                .into(),
                            material: a
                                .attribute("material")
                                .context("missing material name")?
                                .into(),
                        });
                    }
                }
            }
            let mut graph =
                xml::read_package(&text).with_context(|| format!("import {}", file.display()))?;
            if graph.nodes.is_empty() {
                continue;
            }
            graph.rebase(parent)?;
            let mut roots = graph
                .nodes
                .iter()
                .filter(|(_, node)| node.ty == "material")
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            if roots.is_empty() {
                let used = graph
                    .nodes
                    .values()
                    .flat_map(|n| n.inputs.values().filter_map(link))
                    .collect::<Set<_>>();
                roots.extend(
                    graph
                        .nodes
                        .keys()
                        .filter(|k| !used.contains(k.as_str()))
                        .cloned(),
                );
            }
            ensure!(!roots.is_empty(), "no material roots in {}", file.display());
            for id in roots {
                ensure!(result.graphs.len() < 256, "too many materials");
                let sub = graph.isolate(&id)?;
                for (key, n) in &sub.nodes {
                    sub.signature(n)
                        .with_context(|| format!("{id}.{key} ({})", n.op))?;
                }
                ensure!(
                    result.graphs.insert(id.clone(), sub).is_none(),
                    "duplicate material {id}"
                );
            }
        }
        ensure!(!result.graphs.is_empty(), "empty library");
        for a in &result.assignments {
            ensure!(
                result.graphs.contains_key(&a.material),
                "{}.{} references missing {}",
                a.look,
                a.name,
                a.material
            );
        }
        Ok(result)
    }
    /// Validate each material independently. A library can span multiple passes.
    pub fn inspect(&self, quality: Quality) -> Result<Map<String, Report>> {
        let mut reports = Map::new();
        for (id, g) in &self.graphs {
            reports.insert(
                id.clone(),
                g.variant(None, quality, 12)
                    .with_context(|| format!("material {id}"))?
                    .report,
            );
        }
        Ok(reports)
    }
}
