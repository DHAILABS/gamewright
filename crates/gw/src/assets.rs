use gw_assets::{dependencies::Graph, gltf_files};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};
type Names = BTreeMap<String, String>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    nodes: BTreeMap<String, Input>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Input {
    kind: String,
    #[serde(default)]
    files: Names,
    #[serde(default)]
    children: Names,
}
#[derive(Deserialize)]
struct Previous {
    version: u32,
    ids: Names,
    #[serde(default)]
    recipes: BTreeMap<String, serde_json::Value>,
}
fn model(key: &str) -> bool {
    Path::new(key)
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gltf") || ext.eq_ignore_ascii_case("glb"))
}
pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use gw_assets::package::{Builder, Package};
    if let [op, dir] = args
        && op == "verify"
    {
        let pkg = Package::open(Path::new(dir))?;
        println!(
            "{}",
            serde_json::json!({"generation":pkg.generation,"files":pkg.verify()?})
        );
        return Ok(());
    }
    let (args, dest) = match args {
        [op, plan, out] if op == "build" => (std::slice::from_ref(plan), Some(Path::new(out))),
        _ => (args, None),
    };
    let [path, prior @ ..] = args else {
        return Err("expected assets PLAN.json [PREVIOUS.json]".into());
    };
    let (previous, details) = match prior {
        [] => (Names::new(), BTreeMap::new()),
        [p] => {
            let report: Previous = serde_json::from_slice(&fs::read(p)?)?;
            if report.version != 1 {
                return Err("unsupported asset report".into());
            }
            (report.ids, report.recipes)
        }
        _ => return Err("expected assets PLAN.json [PREVIOUS.json]".into()),
    };
    let path = Path::new(path).canonicalize()?;
    let plan: Plan = serde_json::from_slice(&fs::read(&path)?)?;
    if plan.version != 1 {
        return Err("unsupported asset plan".into());
    }
    let root = path.parent().ok_or("asset plan has no directory")?;
    let mut graph = Graph::default();
    let mut documents = BTreeMap::new();
    let mut discovered = BTreeMap::new();
    let authored = dest.map(|_| plan.nodes.clone());
    let mut sources = BTreeMap::new();
    for (id, mut node) in plan.nodes {
        let mut extra = Names::new();
        for (role, key) in &node.files {
            if !model(key) {
                continue;
            }
            if !documents.contains_key(key) {
                documents.insert(key.clone(), fs::read(gltf_files::resolve(root, key)?)?);
            }
            for (suffix, file) in gltf_files::references(key, &documents[key])
                .map_err(|e| format!("{id}/{role}: {e}"))?
            {
                let input = format!("{role}/{suffix}");
                if node.files.contains_key(&input) || extra.insert(input.clone(), file).is_some() {
                    return Err(format!("duplicate glTF role {id}/{input}").into());
                }
            }
        }
        if !extra.is_empty() {
            discovered.insert(id.clone(), extra.clone());
            node.files.extend(extra);
        }
        graph.add(id, node.kind, node.files, node.children)?;
    }
    let snapshot = graph.scan(|key| {
        let data = match documents.remove(key) {
            Some(document) => document,
            None => fs::read(gltf_files::resolve(root, key)?).map_err(|e| e.to_string())?,
        };
        if dest.is_some() {
            sources.insert(key.to_owned(), data.clone());
        }
        Ok(data)
    })?;
    if let (Some(dir), Some(nodes)) = (dest, authored) {
        let mut builder = Builder::new(dir)?;
        for id in &snapshot.order {
            let node = &nodes[id];
            // Identical bytes can require different importers after a rename.
            let mut import = gw_assets::fingerprint::Recipe::new("package.v1");
            import.include("source", &snapshot.recipes[id])?;
            for (role, key) in &node.files {
                import.add(
                    format!("format/{role}"),
                    if model(key) { b"glb" } else { b"raw" },
                )?;
            }
            let recipe = import.id();
            builder.add(id, &node.kind, &recipe, node.children.clone(), || {
                let mut out = BTreeMap::new();
                for (role, key) in &node.files {
                    let data = &sources[key];
                    let bytes = if model(key) {
                        gltf_files::bundle(key, data, |name| {
                            sources
                                .get(name)
                                .cloned()
                                .ok_or_else(|| format!("unresolved package input {name}"))
                        })
                        .map_err(|e| format!("{id}/{role}: {e}"))?
                    } else {
                        data.clone()
                    };
                    out.insert(role.clone(), bytes);
                }
                Ok(out)
            })?;
        }
        println!("{}", serde_json::to_string(&builder.finish()?)?);
        return Ok(());
    }
    let reasons = graph.explain(&snapshot, &previous, &details)?;
    let ids = snapshot.ids();
    let removed: Vec<_> = previous.keys().filter(|k| !ids.contains_key(*k)).collect();
    let recipes: BTreeMap<_, _> = snapshot
        .recipes
        .iter()
        .map(|(k, v)| (k, v.inspect()))
        .collect();
    println!(
        "{}",
        serde_json::json!({"version":1,"ids":ids,"recipes":recipes,"order":snapshot.order,"changed":snapshot.changed(&previous),"removed":removed,"reasons":reasons,"discovered":discovered})
    );
    Ok(())
}

/// Render a transparent contact sheet with row-major source and pixel metadata.
pub fn preview(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use gw_assets::{cache, preview};
    use serde_json::json;
    let [dir, side, out, sources @ ..] = args else {
        return Err("expected preview CACHE SIDE OUTPUT.png MODEL.glb...".into());
    };
    let side = side.parse::<usize>()?;
    if !(1..=1024).contains(&side)
        || sources.is_empty()
        || sources.len() > 4096
        || !out.ends_with(".png")
    {
        return Err("expected side 1..1024, .png output and 1..4096 inputs".into());
    }
    let cols = (sources.len() as f64).sqrt().ceil() as usize;
    let rows = sources.len().div_ceil(cols);
    let (w, h) = (cols * side, rows * side);
    if w * h > 16 * 1024 * 1024 {
        return Err("preview exceeds 16 megapixels".into());
    }
    let mut pixels = vec![0u8; 4 * w * h];
    let mut items = vec![];
    let started = std::time::Instant::now();
    for (i, name) in sources.iter().enumerate() {
        let data = fs::read(name).map_err(|e| format!("{name}: {e}"))?;
        let pic =
            preview::load(dir.as_ref(), &data, side as u32).map_err(|e| format!("{name}: {e}"))?;
        let x = i % cols * side;
        let y = i / cols * side;
        for (row, line) in pic.pixels.chunks_exact(side * 4).enumerate() {
            let at = 4 * ((y + row) * w + x);
            pixels[at..at + 4 * side].copy_from_slice(line);
        }
        items.push(json!({"source":name,"rect":[x,y,side,side],"id":pic.id,"cache":format!("{:?}",pic.status)}));
    }
    let compose_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut png = vec![];
    {
        let mut encoder = png::Encoder::new(&mut png, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
    }
    cache::publish(out.as_ref(), &png)?;
    println!(
        "{}",
        json!({"version":1,"compose_ms":compose_ms,"export_ms":started.elapsed().as_secs_f64()*1000.-compose_ms,"image":out,"size":[w,h],"grid":[cols,rows],"models":items})
    );
    Ok(())
}

pub fn bundle(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [root, name, output] = args else {
        return Err("expected bundle ROOT MODEL.gltf OUTPUT.glb".into());
    };
    let root = Path::new(root).canonicalize()?;
    let source = gltf_files::resolve(&root, name)?;
    let bytes = fs::read(&source)?;
    let output = Path::new(output);
    let existing = output.canonicalize().ok();
    if existing.as_ref() == Some(&source) {
        return Err("output would overwrite the source document".into());
    }
    let packed = gltf_files::bundle(name, &bytes, |key| {
        let path = gltf_files::resolve(&root, key)?;
        if existing.as_ref() == Some(&path) {
            return Err("output would overwrite a source resource".into());
        }
        fs::read(&path).map_err(|e| format!("{key}: {e}"))
    })?;
    gw_assets::cache::publish(output, &packed)?;
    println!(
        "{}",
        serde_json::json!({"version":1,"source":name,"bytes":packed.len(),"resources":gltf_files::references(name,&bytes)?,"output":output})
    );
    Ok(())
}

pub fn level(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    let mut args = args.to_vec();
    let travel = gw_assets::zone_ground::TravelBinding::take(&mut args)?;
    let [file, outputs @ ..] = args.as_slice() else {
        return Err("expected gw level LEVEL.json [NEW.glb]".into());
    };
    let path = Path::new(file);
    let data = fs::read(path)?;
    let level = if data.starts_with(b"glTF") {
        gw_assets::blockout::Level::from_glb(&data)?
    } else {
        let read = gw_assets::blockout::read(path)?;
        if let Some(line) = gw_assets::blockout::tweak::summary(&read.statuses) {
            eprintln!("{line}");
        }
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        read.plan.model_files(dir)?;
        read.plan.surface_files(dir)?;
        read.plan.effect_files(dir)?;
        read.plan
            .build_with_travel(dir, None, travel.as_ref().map(|t| t.pair()))?
    };
    match outputs {
        [] => {}
        [file]
            if Path::new(file)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("glb")) =>
        {
            let bytes = level.glb()?;
            fs::File::create_new(file)?.write_all(&bytes)?;
        }
        _ => return Err("expected a single new .glb output".into()),
    }
    let triangles = level.mesh.len() / 3;
    if triangles > 400_000 {
        eprintln!(
            "warning: {triangles} triangles, past the 400,000 levels were held to before; \
             every view draws them all"
        );
    }
    println!("{}", level.metadata());
    Ok(())
}

pub fn index(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "expected gw index PLAN [--travel REF=STEP_MM,WADE_MM,WADE_PERMILLE] [--root DIR] [--zone ID] --out index.json";
    let mut args = args.to_vec();
    let travel = gw_assets::zone_ground::TravelBinding::take(&mut args)?;
    let [file, rest @ ..] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let (mut root, mut zone, mut out) = (None, None, None);
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            return Err(USAGE.into());
        };
        match flag.as_str() {
            "--root" if root.is_none() => root = Some(Path::new(value)),
            "--zone" if zone.is_none() => zone = Some(value.as_str()),
            "--out" if out.is_none() => out = Some(Path::new(value)),
            _ => return Err(USAGE.into()),
        }
    }
    let out = out.ok_or(USAGE)?;
    let path = Path::new(file);
    let root = root.unwrap_or_else(|| {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    });
    let index =
        gw_assets::blockout::index::resolve(path, root, zone, travel.as_ref().map(|t| t.pair()))?;
    index.write(root, out)?;
    Ok(())
}
