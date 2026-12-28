//! Convert trusted authoring files offline. The runtime still consumes plain GLBs.
use gw_assets::{gltf_files, rigid};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let wind = args.first().is_some_and(|a| a == "--wind");
    let args = if wind { &args[1..] } else { args };
    let [source, dest] = args else {
        return Err("expected gw import [--wind] INPUT.{blend,fbx,dae,obj} NEW.glb or gw import --wind INPUT.glb NEW.glb".into());
    };
    let source = Path::new(source).canonicalize()?;
    let dest = Path::new(dest);
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !source.is_file()
        || !(matches!(ext.as_str(), "blend" | "obj" | "fbx" | "dae") || (wind && ext == "glb"))
    {
        return Err("expected a Blender, Wavefront OBJ, FBX or Collada file".into());
    }
    if !dest
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
        || dest.try_exists()?
    {
        return Err("choose a new .glb output path".into());
    }
    let folder = dest
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!(".gw-import-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let work = Work(folder);
    let path = work.0.canonicalize()?.join("model.glb");
    if ext == "glb" {
        fs::copy(&source, &path)?;
    } else {
        let result = Command::new(env::var_os("GW_BLENDER").unwrap_or_else(|| "blender".into()))
            .args([
                "--background",
                "--factory-startup",
                "--disable-autoexec",
                "--python-exit-code",
                "1",
                "--python-expr",
                include_str!("import_model.py"),
                "--",
            ])
            .arg(&source)
            .arg(&path)
            .output()
            .map_err(|e| {
                format!("could not run Blender. Set GW_BLENDER to its executable ({e})")
            })?;
        if !result.status.success() || !path.is_file() {
            return Err(format!(
                "Blender conversion failed ({})\n{}\n{}",
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            )
            .into());
        }
    }
    let mut bytes = fs::read(&path)?;
    if !gltf_files::references("model.glb", &bytes)?.is_empty() {
        return Err("expected a self-contained GLB".into());
    }
    if wind {
        bytes = gw_assets::author_wind(&bytes)?;
        fs::write(&path, &bytes)?;
    }
    let mesh = rigid::import_painted(&bytes)?;
    let mut min = glam::Vec3::splat(f32::INFINITY);
    let mut max = -min;
    for v in &mesh.mesh {
        let point = glam::Vec3::from_slice(v);
        min = min.min(point);
        max = max.max(point);
    }
    // Publish only the verified file and never replace another writer's target.
    fs::hard_link(&path, dest)?;
    println!(
        "{}",
        serde_json::json!({"version":1,"source":source,"format":ext,"output":dest,"wind":wind,
        "bytes":bytes.len(),"triangles":mesh.mesh.len()/3,"bounds":[min,max],
        "materials":mesh.materials.len(),"textures":mesh.textures.len()})
    );
    Ok(())
}
