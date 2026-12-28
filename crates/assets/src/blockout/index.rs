//! Format 1 scene inventory. Bindings and host ground belong to the game.
use super::{Step, tweak};
use crate::{gltf_files, zone_ground::TravelParameters};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Component, Path, PathBuf},
};

#[derive(Serialize)]
pub struct Index {
    plan: String,
    files: Vec<File>,
    settings: [View; 1],
    resolved: Resolved,
}

#[derive(Serialize)]
struct File {
    path: String,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct View {
    zone: String,
    draw_mm: u32,
    haze: Haze,
}

#[derive(Serialize)]
struct Haze {
    start_mm: u32,
    full_mm: u32,
    colour: [f32; 3],
}

#[derive(Serialize)]
struct Resolved {
    dependencies: BTreeSet<Dependency>,
    #[serde(flatten)]
    instances: Instances,
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Dependency {
    from: String,
    to: String,
}

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Target {
    path: String,
    kind: String,
}

#[derive(Default, Serialize)]
pub(super) struct Instances {
    targets: Vec<Target>,
    areas: Vec<String>,
}

impl Instances {
    // Called by the builder on each expansion, never on an unused definition.
    pub(super) fn visit(&mut self, step: &Step, parent: Option<Option<&str>>) {
        let (id, kind) = match step {
            Step::Mark {
                id: Some(id), kind, ..
            } => (id, kind.as_str()),
            Step::Place { id: Some(id), .. } => (id, "part"),
            _ => return,
        };
        let path = match parent {
            None => id.clone(),
            Some(Some(instance)) => format!("{instance}/{id}"),
            Some(None) => return, // Anonymous placements have no instance path.
        };
        if kind == "area" {
            self.areas.push(path.clone());
        }
        self.targets.push(Target {
            path,
            kind: kind.to_owned(),
        });
    }
}

struct Inventory {
    root: PathBuf,
    files: BTreeMap<String, File>,
    dependencies: BTreeSet<Dependency>,
}

impl Inventory {
    // Resolve each component before reading. Canonicalizing just the final
    // path would silently follow aliases or allow an excursion outside root.
    fn relative(&self, source: &Path) -> Result<String, String> {
        let mut path = self.root.clone();
        let mut parts = source.components().peekable();
        while let Some(part) = parts.next() {
            match part {
                Component::CurDir => continue,
                Component::ParentDir if path != self.root => {
                    path.pop();
                    continue;
                }
                Component::Normal(name) => path.push(name),
                _ => return Err(format!("{} escapes package root", source.display())),
            }
            let meta =
                fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", source.display()))?;
            if meta.is_symlink() {
                return Err(format!(
                    "{}: symlink at {}",
                    source.display(),
                    path.display()
                ));
            }
            if parts.peek().is_some() && !meta.is_dir() {
                return Err(format!(
                    "{}: expected a directory at {}",
                    source.display(),
                    path.display()
                ));
            }
        }
        if !path.is_file() {
            return Err(format!("{}: expected a regular file", source.display()));
        }
        let relative = path.strip_prefix(&self.root).unwrap();
        Ok(relative
            .to_str()
            .ok_or("non-UTF-8 package path")?
            .replace(std::path::MAIN_SEPARATOR, "/"))
    }

    fn read(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let data = fs::read(self.root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        self.files.insert(
            path.into(),
            File {
                path: path.into(),
                bytes: data.len() as u64,
                sha256: format!("{:x}", Sha256::digest(&data)),
            },
        );
        Ok(data)
    }

    fn link(&mut self, from: &str, source: &Path) -> Result<String, String> {
        let to = self.relative(source)?;
        self.dependencies.insert(Dependency {
            from: from.into(),
            to: to.clone(),
        });
        Ok(to)
    }

    fn asset(&mut self, from: &str, source: &Path) -> Result<u64, String> {
        let to = self.link(from, source)?;
        if !self.files.contains_key(&to) {
            self.read(&to)?;
        }
        Ok(self.files[&to].bytes)
    }

    fn uri_size(&mut self, path: &str, uri: &str) -> Result<u64, String> {
        if let Some(url) = uri.strip_prefix("data:") {
            return Ok(gltf_files::embedded(url)?.len() as u64);
        }
        let file = gltf_files::external(path, uri).map_err(|e| format!("{uri}: {e}"))?;
        self.asset(path, Path::new(&file))
    }

    fn model(&mut self, path: &str) -> Result<(), String> {
        let bytes = self.read(path)?;
        let doc = gltf::Gltf::from_slice(&bytes).map_err(|e| e.to_string())?;
        if doc.as_json().asset.version != "2.0" {
            return Err("expected glTF 2.0".into());
        }
        for buffer in doc.buffers() {
            let size = match buffer.source() {
                gltf::buffer::Source::Bin => {
                    doc.blob.as_ref().ok_or("missing GLB payload")?.len() as u64
                }
                gltf::buffer::Source::Uri(uri) => self.uri_size(path, uri)?,
            };
            if size < buffer.length() as u64 {
                return Err(format!(
                    "truncated buffer {} ({:?})",
                    buffer.index(),
                    buffer.source()
                ));
            }
        }
        for view in doc.views() {
            if view.offset().saturating_add(view.length()) > view.buffer().length() {
                return Err(format!("buffer view {} exceeds buffer", view.index()));
            }
        }
        // image.source() assumes that a URI or a view with MIME type exists.
        for (i, image) in doc.as_json().images.iter().enumerate() {
            match (image.uri.as_deref(), image.buffer_view) {
                (Some(uri), None) => {
                    self.uri_size(path, uri)?;
                }
                (None, Some(_)) if image.mime_type.is_some() => {}
                _ => return Err(format!("invalid source for image {i}")),
            }
        }
        Ok(())
    }
}

impl Index {
    /// Do not let a successful index invalidate itself by replacing an input.
    pub fn write(&self, root: &Path, out: &Path) -> Result<(), String> {
        if let Ok(existing) = out.canonicalize() {
            let root = root.canonicalize().map_err(|e| e.to_string())?;
            if self
                .files
                .iter()
                .any(|file| root.join(&file.path) == existing)
            {
                return Err(format!("{} would overwrite an indexed file", out.display()));
            }
        }
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        crate::cache::publish(out, &bytes).map_err(|e| format!("{}: {e}", out.display()))
    }
}

/// Read the same plan and tweaks as the loader and expand all instances.
/// A zone may omit its ground file because the host supplies those bytes.
pub fn resolve(
    path: &Path,
    root: &Path,
    zone: Option<&str>,
    travel: Option<(&str, TravelParameters)>,
) -> Result<Index, String> {
    let absolute = |p: &Path| std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()));
    let root = absolute(root)?;
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let mut inventory = Inventory {
        root: canonical,
        files: BTreeMap::new(),
        dependencies: BTreeSet::new(),
    };
    let path = absolute(path)?;
    let relative = path
        .strip_prefix(&root)
        .or_else(|_| path.strip_prefix(&inventory.root))
        .map_err(|_| {
            format!(
                "{} escapes package root {}",
                path.display(),
                inventory.root.display()
            )
        })?;
    let plan = inventory.relative(relative)?;
    let dir = Path::new(&plan).parent().unwrap();
    let loaded = tweak::read_with(Path::new(&plan), |file| {
        let name = if file == Path::new(&plan) {
            plan.clone()
        } else {
            inventory.link(&plan, file).map_err(io::Error::other)?
        };
        inventory.read(&name).map_err(io::Error::other)
    })?;
    for (i, status) in loaded.statuses.iter().enumerate() {
        if matches!(status, tweak::Status::Gone(_) | tweak::Status::Pending) {
            return Err(format!(
                "{}: tweak {i} {} {}",
                loaded.tweak_path.as_ref().unwrap().display(),
                status.name(),
                status.detail().unwrap_or_default()
            ));
        }
    }
    let p = loaded.plan;
    let mut instances = Instances::default();
    p.resolve(Some(&mut instances))
        .map_err(|e| format!("{plan}: {e}"))?;
    instances.targets.sort();
    instances.areas.sort();
    let zone = p
        .terrain
        .as_ref()
        .and_then(|t| t.zone.as_deref())
        .or(zone)
        .filter(|z| !z.trim().is_empty())
        .ok_or("supply --zone ID for a plan without terrain.zone")?;
    if let Some(t) = &p.terrain {
        t.resolve_travel(travel)?;
        for file in [&t.file, &t.scene, &t.regions, &t.colour]
            .into_iter()
            .flatten()
        {
            inventory.asset(&plan, &dir.join(file))?;
        }
        if let Some(cover) = &t.cover {
            for file in cover
                .clear
                .iter()
                .chain(cover.rules.iter().filter_map(|r| r.mask.as_ref()))
            {
                inventory.asset(&plan, &dir.join(file))?;
            }
        }
    }
    if let Some(env) = &p.environment {
        for file in env.paths() {
            inventory.asset(&plan, &dir.join(file))?;
        }
    }
    for (_, _, file) in p.surface_paths() {
        inventory.asset(&plan, &dir.join(file))?;
    }
    for (_, file) in p.effect_paths() {
        inventory.asset(&plan, &dir.join(file))?;
    }
    let mut models = BTreeSet::new();
    for (_, file) in p.model_paths() {
        let model = inventory.link(&plan, &dir.join(file))?;
        if models.insert(model.clone()) {
            inventory
                .model(&model)
                .map_err(|e| format!("{model}: {e}"))?;
        }
    }
    let [start_mm, full_mm, draw_mm] = p.distances().map(|m| (f64::from(m) * 1000.).round() as u32);
    let colour = p
        .environment
        .as_ref()
        .and_then(|e| e.haze.as_ref()?.last())
        .map(|s| s.colour)
        .or(p.haze_colour)
        .unwrap_or(if p.terrain.is_some() {
            [0.66, 0.77, 0.81]
        } else {
            [0.45, 0.5, 0.52]
        });
    Ok(Index {
        plan,
        files: inventory.files.into_values().collect(),
        settings: [View {
            zone: zone.into(),
            draw_mm,
            haze: Haze {
                start_mm,
                full_mm,
                colour,
            },
        }],
        resolved: Resolved {
            dependencies: inventory.dependencies,
            instances,
        },
    })
}
