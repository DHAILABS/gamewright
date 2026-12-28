use super::*;
#[test]
fn every_signature_compiles() {
    let mut failures = vec![];
    for (op, out) in LIB.iter() {
        for (ty, sigs) in out {
            for sig in sigs {
                let mut inputs = Map::new();
                for (port, (typ, def, _)) in sig {
                    if typ == "surfaceshader" {
                        continue;
                    }
                    let v = match port.as_str() {
                        "file" | "filex" | "filey" | "filez" => "paper.png",
                        "fps" => continue,
                        "in2" if matches!(op.as_str(), "divide" | "modulo") => {
                            let text = vec!["1"; width(typ)].join(",");
                            inputs.insert(port.clone(), json!({"value":text,"type":typ}));
                            continue;
                        }
                        _ if def.is_empty() => continue,
                        _ => def,
                    };
                    inputs.insert(port.clone(), json!({"value":v,"type":typ}));
                }
                let mut graph = Graph { nodes: Map::new() };
                if op == "surface" {
                    graph.nodes.insert(
                        "fibre".into(),
                        Node {
                            op: "chiang_hair_bsdf".into(),
                            ty: "BSDF".into(),
                            inputs: Map::new(),
                        },
                    );
                    inputs.insert("bsdf".into(), json!("@fibre"));
                }
                if op == "surfacematerial" {
                    graph.nodes.insert(
                        "pbr".into(),
                        Node {
                            op: "gltf_pbr".into(),
                            ty: "surfaceshader".into(),
                            inputs: Map::new(),
                        },
                    );
                    inputs.insert("surfaceshader".into(), json!("@pbr"));
                }
                graph.nodes.insert(
                    "test".into(),
                    Node {
                        op: op.clone(),
                        ty: ty.clone(),
                        inputs,
                    },
                );
                let result = graph
                    .to_mtlx()
                    .and_then(|s| Graph::parse(&s))
                    .and_then(|g| g.compile(None));
                if let Err(e) = result {
                    failures.push(format!("{op} {ty} {e:#}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn rejected(nodes: Value, reason: &str) {
    let text = json!({"nodes":nodes}).to_string();
    let err = Graph::parse(&text)
        .and_then(|g| g.compile(None))
        .unwrap_err();
    assert!(format!("{err:#}").contains(reason), "{err:#}");
}

#[test]
fn rejects_invalid_edges_values_and_expensive_inputs() {
    rejected(
        json!({"node":{"op":"clamp","type":"float","in":"@typo"}}),
        "missing node typo",
    );
    rejected(
        json!({"a":{"op":"invert","type":"float","in":"@b"},"b":{"op":"invert","type":"float","in":"@a"}}),
        "cycle",
    );
    rejected(
        json!({"n":{"op":"normal","type":"vector3"},"s":{"op":"gltf_pbr","type":"surfaceshader","base_color":"@n"}}),
        "expects color3",
    );
    rejected(
        json!({"bad":{"op":"constant","type":"float","value":"NaN"}}),
        "finite",
    );
    rejected(
        json!({"bad":{"op":"image","type":"color3","file":"../road.png"}}),
        "relative image",
    );
    rejected(
        json!({"bad":{"op":"fractal3d","type":"float","octaves":9}}),
        "octaves",
    );
    rejected(
        json!({"bad":{"op":"extract","type":"float","in":[1,2],"index":2}}),
        "bounds",
    );
    rejected(
        json!({"bad":{"op":"smoothstep","type":"float","mystery":1}}),
        "unsupported port",
    );
    rejected(
        json!({"bad":{"op":"gltf_pbr","type":"surfaceshader","unknown_term":1}}),
        "unsupported port",
    );
    rejected(
        json!({"bad":{"op":"constant","type":"float","value":"0.); return bad()"}}),
        "invalid",
    );
    assert!(Graph::parse("<materialx version=\"1.38\"/>").is_err());
    assert!(
        Graph::parse("<!DOCTYPE a [<!ENTITY name 'data'>]><materialx version=\"1.39\"/>").is_err()
    );
}

#[test]
fn nodegraph_outputs_flatten_and_patches_are_atomic() -> Result<()> {
    let xml = r#"<materialx version="1.39">
        <nodegraph name="tint">
          <input name="light" type="color3" value="1,0.1,0.3"/>
          <multiply name="tinted" type="color3">
            <input name="in1" type="color3" interfacename="light"/>
            <input name="in2" type="float" value="0.9"/>
          </multiply>
          <output name="out" type="color3" nodename="tinted"/>
        </nodegraph>
        <gltf_pbr name="surface1" type="surfaceshader">
          <input name="base_color" type="color3" nodegraph="tint" output="out"/>
        </gltf_pbr>
    </materialx>"#;
    let g = Graph::parse(xml)?;
    let code = g.compile(None)?;
    assert_eq!(code.report.reachable, 3);
    assert_eq!(
        Graph::parse(&g.to_mtlx()?)?.compile(None)?.source(),
        code.source()
    );
    assert!(
        g.edited(r#"{"nodes":{"surface1":{"base_color":"@bad"}}}"#)
            .is_err()
    );
    assert_eq!(g.compile(None)?.source(), code.source());
    let changed = g.edited(r#"{"nodes":{"tint__tinted":{"in2":0.7}}}"#)?;
    assert_ne!(changed.compile(None)?.source(), code.source());
    Ok(())
}

#[test]
fn parameter_updates_leave_the_compiled_shader_alone() -> Result<()> {
    let graph = Graph::parse(include_str!("../../../../examples/materialx/caldera.mtlx"))?;
    let program = graph.compile(None)?;
    let mut values = program.defaults();
    assert_eq!(values[0], 3.4);
    program.set(&mut values, "gw_spell", 0.14)?;
    assert!(program.set(&mut values, "gw_spell", f32::NAN).is_err());
    assert!(program.set(&mut values, "other", 0.).is_err());
    assert_eq!(values[0], 0.14);
    let edited = graph.edited(r#"{"nodes":{"gw_spell":{"value":2}}}"#)?;
    assert_eq!(program.source(), edited.compile(None)?.source());
    let partial = graph.compile(Some("turbulence"))?;
    assert!(partial.report.reachable < program.report.reachable);
    assert!(!partial.report.animated);
    Ok(())
}

#[test]
fn library_round_trips_through_xml_and_wgsl() -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materialx");
    let variations: Map<String, Vec<(String, Value)>> =
        serde_json::from_str(&std::fs::read_to_string(root.join("variants.json"))?)?;
    let mut count = 0;
    let mut nodes = Set::new();
    for (slug, changes) in variations {
        let base = Graph::parse(&std::fs::read_to_string(root.join(format!("{slug}.mtlx")))?)?;
        for node in base.nodes.values() {
            nodes.insert(node.op.clone());
        }
        let mut all = vec![base.clone()];
        for (_, change) in changes {
            all.push(base.edited(&json!({"nodes":change}).to_string())?);
        }
        for graph in all {
            let mat = graph.compile(None)?;
            assert_eq!(mat.report.reachable, mat.report.nodes, "{slug}");
            assert_eq!(
                Graph::parse(&graph.to_mtlx()?)?.compile(None)?.source(),
                mat.source(),
                "{slug}"
            );
            count += 1;
        }
    }
    assert_eq!(count, 50);
    assert!(nodes.len() > 20);
    Ok(())
}

#[test]
fn image_reads_and_surface_bindings_are_live() -> Result<()> {
    use crate::renderer::Renderer;
    use image::{Rgba, RgbaImage};
    use studio::{Shape, Studio};
    let temp = tempfile::tempdir()?;
    let map = RgbaImage::from_fn(16, 16, |x, _| {
        if x < 8 {
            Rgba([255u8, 0, 0, 255])
        } else {
            Rgba([0, 255, 0, 255])
        }
    });
    map.save(temp.path().join("photo.png"))?;
    let graph = Graph::parse(
        r#"{"nodes":{
      "paper":{"op":"image","type":"color3","file":"photo.png"},
      "surface1":{"op":"gltf_pbr","type":"surfaceshader","base_color":"@paper"}
    }}"#,
    )?
    .compile(None)?;
    assert_eq!(graph.report.texture_reads, 1);
    let mut renderer = Renderer::headless()?;
    renderer.resize_frame(127, 97);
    let _surface = graph.surface(&renderer, temp.path(), 0)?;
    let studio = Studio::new(&renderer, &graph, temp.path())?;
    let image = studio.render(&renderer, Shape::Flat, 0., 0., 1., graph.defaults())?;
    assert_eq!(image.get_pixel(32, 32).0, [255, 0, 0, 255]);
    assert_eq!(image.get_pixel(95, 32).0, [0, 255, 0, 255]);
    Ok(())
}

#[test]
fn library_pins_variants_and_caching() -> Result<()> {
    use std::sync::Arc;
    let mut lib = Library::default();
    lib.define(
        "twice",
        r#"{"nodes":{
       "arg_x":{"op":"constant","type":"float","value":0.25},
       "double":{"op":"add","type":"float","in1":"@arg_x","in2":"@arg_x"}
    }}"#,
    )?;
    let source = r#"{"nodes":{
      "noise":{"op":"fractal3d","type":"float","octaves":7},
      "signal":{"op":"twice","type":"float","x":"@noise"}
    }}"#;
    let p = lib.compile(source, Quality::Full)?;
    assert!(Arc::ptr_eq(&p, &lib.compile(source, Quality::Full)?));
    assert!(
        lib.compile(&source.replace("\"x\"", "\"typo\""), Quality::Full)
            .is_err()
    );
    let low = lib.compile(source, Quality::Economy)?;
    assert_eq!(
        (p.report.noise_evaluations, low.report.noise_evaluations),
        (7, 3)
    );
    lib.link(
        &[
            ("distort", Domain::Vertex, source),
            ("shade", Domain::Surface, source),
        ],
        Quality::Full,
        "",
    )?;
    let bump = r#"{"nodes":{"height":{"op":"bump","type":"vector3","height":0.1}}}"#;
    assert!(
        lib.link(&[("bad", Domain::Vertex, bump)], Quality::Full, "")
            .is_err()
    );
    let cse = r#"{"nodes":{
        "a":{"op":"fractal2d","type":"float","octaves":5},
        "b":{"op":"fractal2d","type":"float","octaves":5},
        "sum":{"op":"add","type":"float","in1":"@a","in2":"@b"}}}"#;
    assert_eq!(lib.compile(cse, Quality::Full)?.report.noise_evaluations, 5);
    Ok(())
}
#[test]
fn five_maps_and_linear_channel_baking() -> Result<()> {
    use crate::renderer::Renderer;
    let dir = tempfile::tempdir()?;
    for (name, byte) in [
        ("base", 151u8),
        ("metal", 32),
        ("rough", 115),
        ("ao", 246),
        ("light", 81),
    ] {
        image::RgbaImage::from_pixel(8, 8, image::Rgba([byte, byte, byte, 255]))
            .save(dir.path().join(format!("{name}.png")))?;
    }
    let s = r#"{"nodes":{
        "base":{"op":"image","type":"color3","file":"base.png"},
        "metal":{"op":"image","type":"float","file":"metal.png"},
        "rough":{"op":"image","type":"float","file":"rough.png","filtertype":"closest"},
        "ao":{"op":"image","type":"float","file":"ao.png"},
        "glow":{"op":"image","type":"color3","file":"light.png"},
        "surface":{"op":"gltf_pbr","type":"surfaceshader","base_color":"@base","metallic":"@metal",
          "roughness":"@rough","occlusion":"@ao","emissive":"@glow","alpha_mode":1,"alpha":0.35,"alpha_cutoff":0.4}
    }}"#;
    let mat = Graph::parse(s)?.compile(None)?;
    assert_eq!(mat.report.maps.len(), 5);
    assert!(mat.report.mask && !mat.report.blend);
    let six = s
        .replace("\"alpha\":0.35", "\"alpha\":\"@opacity\"")
        .replace(
            "\"base\":{",
            r#""opacity":{"op":"image","type":"float","file":"opacity.png"},"base":{"#,
        );
    assert!(Graph::parse(&six)?.compile(None).is_err());
    let mut r = Renderer::headless()?;
    r.resize_frame(32, 32);
    let _surface = mat.surface(&r, dir.path(), 0)?;
    let studio = studio::Studio::new(&r, &mat, dir.path())?;
    studio.bake(&r, dir.path(), 0., mat.defaults())?;
    for (name, expected) in [
        ("orm", [246u8, 115, 32, 255]),
        ("emission", [81, 81, 81, 255]),
        ("base-color", [151, 151, 151, 0]),
        ("normal", [128, 128, 255, 255]),
    ] {
        let map = image::open(dir.path().join(format!("{name}.png")))?.to_rgba8();
        let got = map.get_pixel(8, 8).0;
        assert!(
            got.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
            "{name} {got:?}"
        );
    }
    Ok(())
}

#[test]
fn stage_textures_share_the_right_colour_space() {
    let raw = r#"{"nodes":{"a":{"op":"image","type":"vector3","file":"p.png"}}}"#;
    let color = raw.replace("vector3", "color3");
    let mut lib = Library::default();
    let entries = [
        ("wind", Domain::Vertex, raw),
        ("dye", Domain::Surface, &color),
        ("gust", Domain::Volume, raw),
    ];
    let pack = lib.link_maps(&entries, Quality::Full, "").unwrap();
    assert_eq!(
        pack.maps,
        vec![("p.png".into(), false), ("p.png".into(), true)]
    );
    assert_eq!(
        pack.shader.matches("textureSampleLevel(gw_tex_0,").count(),
        2
    );
    assert_eq!(
        pack.shader.matches("textureSampleLevel(gw_tex_1,").count(),
        1
    );
    assert!(lib.link(&entries, Quality::Full, "").is_err());
}

#[test]
fn package_includes_geometry_assignments_and_local_functions() -> Result<()> {
    use std::fs;
    let t = tempfile::tempdir()?;
    let path = t.path();
    fs::create_dir(path.join("lib"))?;
    fs::write(
        path.join("lib/base.mtlx"),
        r#"<materialx version="1.39">
      <nodedef name="offset_def" node="offset_value">
        <input name="offset" type="float" value="0.12"/><output name="out" type="float"/>
      </nodedef>
      <nodegraph name="body" nodedef="offset_def">
        <add name="sum" type="float"><input name="in1" type="float" interfacename="offset"/>
          <input name="in2" type="float" value="0.02"/></add>
        <output name="out" type="float" nodename="sum"/>
      </nodegraph>
      <offset_value name="amount" type="float"><input name="offset" type="float" value="0.41"/></offset_value>
      <nodegraph name="surface_data" fileprefix="../images/">
        <hextiledimage name="color" type="color3"><input name="file" type="filename" value="rock.png"/></hextiledimage>
        <output name="out" type="color3" nodename="color"/>
      </nodegraph>
      <gltf_pbr name="shader" type="surfaceshader">
        <input name="roughness" type="float" nodename="amount"/>
        <input name="base_color" type="color3" nodegraph="surface_data" output="out"/>
      </gltf_pbr>
      <surfacematerial name="Rock" type="material"><input name="surfaceshader" type="surfaceshader" nodename="shader"/></surfacematerial>
    </materialx>"#,
    )?;
    let main = path.join("main.mtlx");
    let source = r#"<materialx version="1.39" xmlns:xi="http://www.w3.org/2001/XInclude">
    <xi:include href="lib/base.mtlx"/>
    <look name="wet"><materialassign name="surface" geom="Hill" material="Rock"/></look></materialx>"#;
    fs::write(&main, source)?;
    let load = || Document::load(path, std::path::Path::new("main.mtlx"));
    let doc = load()?;
    assert_eq!(doc.assignments[0].geom, "Hill");
    let r = doc.inspect(Quality::Full)?;
    assert_eq!(r["Rock"].maps, [("images/rock.png".into(), true)]);
    assert_eq!(r["Rock"].texture_reads, 3);
    assert!(doc.graphs["Rock"].compile(None)?.source().contains("0.41"));
    for invalid in [
        "main.mtlx",
        "../parent.mtlx",
        "/other",
        "https://example.org/data",
    ] {
        fs::write(&main, source.replace("lib/base.mtlx", invalid))?;
        assert!(load().is_err());
    }
    fs::write(&main, source.replace("Rock", "Missing"))?;
    assert!(load().is_err());
    Ok(())
}

#[test]
fn recursive_definition_does_not_grow_unbounded() {
    let source = r#"<materialx version="1.39"><nodedef name="d" node="call_self"><output name="out" type="float"/></nodedef>
    <nodegraph name="g" nodedef="d"><call_self name="rec" type="float"/><output name="out" type="float" nodename="rec"/></nodegraph>
    <call_self name="x" type="float"/></materialx>"#;
    assert!(
        Graph::parse(source)
            .unwrap_err()
            .to_string()
            .contains("recursive")
    );
}
