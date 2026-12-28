use super::*;
use roxmltree::Node as Element;
fn attr<'a>(n: Element<'a, '_>, key: &str) -> Result<&'a str> {
    n.attribute(key)
        .with_context(|| format!("{} missing {key}", n.tag_name().name()))
}
fn name(n: Element<'_, '_>) -> Result<String> {
    let s = attr(n, "name")?;
    ensure!(valid_id(s), "unsupported MaterialX name {s}");
    Ok(s.into())
}
fn insert(g: &mut Graph, id: String, node: Node) -> Result<()> {
    ensure!(
        g.nodes.insert(id.clone(), node).is_none(),
        "duplicate name {id}"
    );
    Ok(())
}
fn children<'a, 'b>(e: Element<'a, 'b>) -> impl Iterator<Item = Element<'a, 'b>> {
    e.children().filter(|n| n.is_element())
}
pub fn read(text: &str) -> Result<Graph> {
    read_mode(text, false)
}
pub(super) fn read_package(text: &str) -> Result<Graph> {
    read_mode(text, true)
}
fn read_mode(text: &str, package: bool) -> Result<Graph> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 16384,
            ..Default::default()
        },
    )?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("materialx") && root.attribute("version") == Some("1.39"),
        "expected MaterialX 1.39"
    );
    let mut g = Graph { nodes: Map::new() };
    let mut outputs = Map::new();
    let mut split = Map::<String, String>::new();
    let mut fixed = Map::<String, String>::new();
    let mut definitions = Map::new();
    for def in children(root).filter(|n| n.has_tag_name("nodedef")) {
        let op = attr(def, "node")?;
        ensure!(
            valid_id(op) && !LIB.contains_key(op),
            "invalid or reserved definition {op}"
        );
        let id = name(def)?;
        let group = children(root)
            .find(|n| n.has_tag_name("nodegraph") && n.attribute("nodedef") == Some(id.as_str()))
            .context("missing local nodegraph")?;
        ensure!(
            definitions.insert(op, (def, group)).is_none(),
            "duplicate local definition {op}"
        );
    }
    let mut scopes = vec![(root, String::new())];
    for group in children(root).filter(|n| n.has_tag_name("nodegraph")) {
        let id = name(group)?;
        if group.attribute("nodedef").is_some() {
            ensure!(
                definitions.values().any(|(_, g)| *g == group),
                "unknown nodedef at {id}"
            );
            continue;
        }
        scopes.push((group, format!("{id}__")));
        for o in children(group).filter(|n| n.has_tag_name("output")) {
            let pair = (id.clone(), name(o)?);
            ensure!(
                outputs
                    .insert(
                        pair,
                        (format!("{id}__{}", attr(o, "nodename")?), attr(o, "type")?)
                    )
                    .is_none(),
                "duplicate graph output"
            );
        }
    }
    for (scope, prefix) in &scopes {
        for n in children(*scope) {
            if matches!(
                n.tag_name().name(),
                "gltf_colorimage" | "separate3" | "separate4" | "chiang_hair_roughness"
            ) {
                split.insert(
                    format!("{prefix}{}", name(n)?),
                    n.tag_name().name().to_string(),
                );
            }
            if n.has_tag_name("input") && n.attribute("type") == Some("integer") {
                fixed.insert(format!("{prefix}{}", name(n)?), attr(n, "value")?.into());
            }
        }
    }
    for (scope, prefix) in scopes {
        for el in children(scope) {
            let op = el.tag_name().name();
            if op == "nodedef" && prefix.is_empty() {
                continue;
            }
            if package
                && prefix.is_empty()
                && (el.has_tag_name("look")
                    || el.has_tag_name(("http://www.w3.org/2001/XInclude", "include")))
            {
                continue;
            }
            if (op == "nodegraph" && prefix.is_empty()) || (!prefix.is_empty() && op == "output") {
                continue;
            }
            let id = format!("{prefix}{}", name(el)?);
            let ty = attr(el, "type")?.to_string();
            if op == "input" && fixed.contains_key(&id) {
                continue;
            }
            if op == "input" && !prefix.is_empty() {
                insert(
                    &mut g,
                    id,
                    Node {
                        op: "constant".into(),
                        ty,
                        inputs: Map::from([("value".into(), json!(attr(el, "value")?))]),
                    },
                )?;
                continue;
            }
            let mut inputs = Map::new();
            for i in children(el) {
                if op == "chiang_hair_roughness" && i.has_tag_name("output") {
                    continue;
                }
                ensure!(
                    i.has_tag_name("input"),
                    "{id} unsupported child {}",
                    i.tag_name().name()
                );
                let p = name(i)?;
                let typ = attr(i, "type")?;
                if i.attribute("value") == Some("")
                    && matches!(typ, "displacementshader" | "vector3" | "float")
                {
                    continue;
                }
                let keys = ["nodegraph", "interfacename", "nodename", "value"];
                ensure!(
                    keys.into_iter().filter(|k| i.has_attribute(*k)).count() == 1,
                    "{id}.{p} needs exactly one value or connection"
                );
                let value = if let Some(graph) = i.attribute("nodegraph") {
                    let output = attr(i, "output")?;
                    let (target, t) = outputs
                        .get(&(graph.into(), output.into()))
                        .with_context(|| format!("{id}.{p} unknown {graph}.{output}"))?;
                    ensure!(typ == *t, "{id}.{p} output type mismatch");
                    format!("@{target}")
                } else if let Some(n) = i.attribute("nodename").or(i.attribute("interfacename")) {
                    let key = format!("{prefix}{n}");
                    if let Some(v) = fixed.get(&key) {
                        v.clone()
                    } else if let Some(which) = i.attribute("output") {
                        ensure!(split.contains_key(&key), "unsupported multi-output {key}");
                        format!("@{key}__{which}")
                    } else {
                        format!("@{key}")
                    }
                } else {
                    let v = attr(i, "value")?;
                    ensure!(!v.starts_with('@'), "reserved @ in literal");
                    if typ == "filename" {
                        let mut path = String::new();
                        for scope in [root, scope, el, i] {
                            if scope == root && !path.is_empty() {
                                continue;
                            }
                            path.push_str(scope.attribute("fileprefix").unwrap_or(""));
                        }
                        path + v
                    } else {
                        v.into()
                    }
                };
                ensure!(
                    inputs
                        .insert(p.clone(), json!({"type":typ,"value":value}))
                        .is_none(),
                    "duplicate {id}.{p}"
                );
            }
            if op == "chiang_hair_roughness" {
                ensure!(ty == "multioutput", "invalid hair roughness output");
                let mut take =
                    |key: &str, default: f32| inputs.remove(key).unwrap_or_else(|| json!(default));
                let r = format!("{id}__roughness_R");
                insert(
                    &mut g,
                    r.clone(),
                    Node {
                        op: "combine2".into(),
                        ty: "vector2".into(),
                        inputs: Map::from([
                            ("in1".into(), take("longitudinal", 0.1)),
                            ("in2".into(), take("azimuthal", 0.2)),
                        ]),
                    },
                )?;
                for (suffix, default) in [("TT", 0.5), ("TRT", 2.)] {
                    insert(
                        &mut g,
                        format!("{id}__roughness_{suffix}"),
                        Node {
                            op: "multiply".into(),
                            ty: "vector2".into(),
                            inputs: Map::from([
                                ("in1".into(), json!(format!("@{r}"))),
                                ("in2".into(), take(&format!("scale_{suffix}"), default)),
                            ]),
                        },
                    )?;
                }
                ensure!(inputs.is_empty(), "bad inputs to {id}");
                continue;
            }
            if split.contains_key(&id) {
                let color = op == "gltf_colorimage";
                let input = if color {
                    ensure!(
                        inputs.len() == 1 && inputs.contains_key("file"),
                        "only default gltf_colorimage sampling"
                    );
                    insert(
                        &mut g,
                        id.clone(),
                        Node {
                            op: "image".into(),
                            ty: "color4".into(),
                            inputs,
                        },
                    )?;
                    json!(format!("@{id}"))
                } else {
                    inputs.remove("in").context("missing separate input")?
                };
                if color {
                    insert(
                        &mut g,
                        format!("{id}__outcolor"),
                        Node {
                            op: "convert".into(),
                            ty: "color3".into(),
                            inputs: Map::from([("in".into(), input.clone())]),
                        },
                    )?;
                }
                let letters = if color
                    || input["type"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("color"))
                {
                    "rgba"
                } else {
                    "xyzw"
                };
                for (j, c) in letters.chars().enumerate() {
                    if (op == "separate3" && j == 3) || (color && j != 3) {
                        continue;
                    }
                    insert(
                        &mut g,
                        format!("{id}__out{c}"),
                        Node {
                            op: "extract".into(),
                            ty: "float".into(),
                            inputs: Map::from([
                                ("in".into(), input.clone()),
                                ("index".into(), json!(j)),
                            ]),
                        },
                    )?;
                }
                continue;
            }
            insert(
                &mut g,
                id,
                Node {
                    op: op.into(),
                    ty,
                    inputs,
                },
            )?;
        }
    }
    if !definitions.is_empty() {
        let mut expanded = 0;
        while let Some(id) = g
            .nodes
            .iter()
            .find(|(_, n)| definitions.contains_key(n.op.as_str()))
            .map(|(id, _)| id.clone())
        {
            expanded += 1;
            ensure!(
                expanded <= 64 && g.nodes.len() <= 256,
                "recursive or oversized definitions"
            );
            let call = g.nodes.remove(&id).unwrap();
            let (def, group) = definitions[call.op.as_str()];
            expand(&mut g, &id, call, def, group, text)
                .with_context(|| format!("expanding {id}"))?;
        }
    }
    for (_, (target, t)) in outputs {
        ensure!(
            g.nodes.get(&target).is_some_and(|n| n.ty == t),
            "invalid graph output {target}"
        );
    }
    Ok(g)
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
pub fn write(g: &Graph) -> Result<String> {
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<materialx version=\"1.39\">\n");
    for (name, n) in &g.nodes {
        ensure!(valid_id(name), "invalid id");
        let sig = g.signature(n)?;
        xml.push_str(&format!("  <{} name=\"{name}\" type=\"{}\">\n", n.op, n.ty));
        for (p, v) in &n.inputs {
            let t = &sig[p].0;
            let (key, val) = if let Some(r) = link(v) {
                ("nodename", r.to_owned())
            } else {
                ("value", literal(t, v)?)
            };
            xml.push_str(&format!(
                "    <input name=\"{p}\" type=\"{t}\" {key}=\"{}\" />\n",
                esc(&val)
            ));
        }
        xml.push_str(&format!("  </{}>\n", n.op));
    }
    xml.push_str("</materialx>\n");
    Ok(xml)
}

/// Instantiate a local single-output definition by hygienically renaming
/// implementation nodes. Only declarative, typed input connections can cross
/// the call boundary. Shader source implementations are never evaluated.
fn expand(
    g: &mut Graph,
    id: &str,
    call: Node,
    def: Element<'_, '_>,
    group: Element<'_, '_>,
    text: &str,
) -> Result<()> {
    let mut pins = call.inputs;
    let mut args = Map::new();
    for pin in children(def).filter(|e| e.has_tag_name("input")) {
        let key = name(pin)?;
        let ty = attr(pin, "type")?;
        let arg = if let Some(v) = pins.remove(&key) {
            ensure!(v["type"] == ty, "{id}.{key} expected {ty}");
            v
        } else {
            let value = attr(pin, "value")?;
            ensure!(!value.starts_with('@'), "reserved @ in literal");
            json!({"type":ty,"value":value})
        };
        ensure!(
            args.insert(key, arg).is_none(),
            "duplicate definition input"
        );
    }
    ensure!(pins.is_empty(), "unexpected inputs on {id}");
    let mut source = String::from("<materialx version=\"1.39\">");
    let mut root = None;
    for node in children(group) {
        if node.has_tag_name("output") {
            ensure!(
                root.is_none() && attr(node, "type")? == call.ty,
                "one matching output required"
            );
            root = Some(attr(node, "nodename")?);
        } else {
            ensure!(
                !matches!(
                    node.tag_name().name(),
                    "nodedef" | "nodegraph" | "include" | "look"
                ),
                "nested declaration"
            );
            source.push_str(&text[node.range()]);
        }
    }
    source.push_str("</materialx>");
    let local = read(&source)?;
    let root = root.context("missing graph output")?;
    ensure!(
        local.nodes.get(root).is_some_and(|n| n.ty == call.ty),
        "invalid graph output"
    );
    let rename = |key: &str| {
        if key == root {
            id.to_string()
        } else {
            format!("{id}__{key}")
        }
    };
    for (key, node) in &local.nodes {
        ensure!(
            !args.contains_key(key) && valid_id(&rename(key)),
            "invalid local node {key}"
        );
        let mut n = node.clone();
        for input in n.inputs.values_mut() {
            if let Some(k) = link(input) {
                if let Some(v) = args.get(k) {
                    ensure!(input["type"] == v["type"], "bad interface type for {k}");
                    *input = v.clone();
                } else {
                    ensure!(local.nodes.contains_key(k), "unknown local link {k}");
                    let target = rename(k);
                    if input.is_object() {
                        input["value"] = json!(format!("@{target}"));
                    } else {
                        *input = json!(format!("@{target}"));
                    }
                }
            }
        }
        insert(g, rename(key), n)?;
    }
    Ok(())
}
