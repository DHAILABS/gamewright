//! Keep SDK paths out of tracked project files. A project-local link pins
//! an existing installation across updates. A fresh clone can resolve it again.
use std::{
    fs,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const LINK: &str = ".gw/engine";

pub fn bind(project: &Path, change: bool) -> Result<PathBuf> {
    let target = super::new::engine().canonicalize()?;
    if !target.join("tools/world-viewer/src/lib.rs").is_file() {
        return Err("missing engine, check GW_ENGINE_ROOT".into());
    }
    let dir = project.join(".gw");
    if dir.is_symlink() {
        return Err("refusing a redirected .gw directory".into());
    }
    fs::create_dir_all(&dir)?;
    let path = project.join(LINK);
    if path.is_symlink() {
        if let Ok(existing) = path.canonicalize()
            && (!change || existing == target)
        {
            return Ok(existing);
        }
    } else if path.exists() {
        return Err("expected .gw/engine to be a link, leaving directory unchanged".into());
    }
    let tmp = dir.join(format!("engine.tmp-{}", std::process::id()));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &tmp)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&target, &tmp)
        .map_err(|e| format!("SDK link failed, enable Windows Developer Mode for symlinks. {e}"))?;
    #[cfg(windows)]
    if path.is_symlink() {
        fs::remove_dir(&path)?;
    }
    if let Err(e) = fs::rename(&tmp, &path) {
        #[cfg(unix)]
        let _ = fs::remove_file(tmp);
        #[cfg(windows)]
        let _ = fs::remove_dir(tmp);
        return Err(e.into());
    }
    Ok(target)
}
pub fn ensure(project: &Path) -> Result<()> {
    let manifest = project.join("Cargo.toml");
    if manifest.is_file() && fs::read_to_string(&manifest)?.contains(".gw/engine/") {
        bind(project, false)?;
    }
    Ok(())
}
pub fn command() -> Result<()> {
    let root = std::env::current_dir()?;
    if !root.join("gamewright.json").is_file() {
        return Err("run gw bind inside a Gamewright project".into());
    }
    let file = root.join("Cargo.toml");
    let old = fs::read_to_string(&file)?;
    let mut text = old.clone();
    // Only migrate the exact inline dependency form emitted by older starters.
    for line in old.lines() {
        let Some((name, raw)) = line.split_once(" = { path = ") else {
            continue;
        };
        let raw = raw
            .split_once(", ")
            .or_else(|| raw.split_once(" }"))
            .map(|v| v.0)
            .unwrap_or("");
        let Ok(path) = serde_json::from_str::<String>(raw) else {
            continue;
        };
        let suffix = match name {
            "world-viewer" => "tools/world-viewer".to_owned(),
            "gw-play" | "gw-audio" | "gw-cases" | "gw-physics" | "gw-assets" | "gw-web" => {
                format!("crates/{}", &name[3..])
            }
            _ => continue,
        };
        if path.replace('\\', "/").ends_with(&format!("/{suffix}")) {
            text = text.replace(
                line,
                &line.replacen(raw, &format!("\"{LINK}/{suffix}\""), 1),
            );
        }
    }
    if !text.contains(".gw/engine/") {
        return Err("no generated Gamewright path dependencies found".into());
    }
    if !text.contains("exclude = [\".gw/engine\"]") {
        if text.contains("exclude =") || !text.contains("[workspace]") {
            return Err("add .gw/engine to the Cargo workspace exclusions before migrating".into());
        }
        text = text.replacen("[workspace]", "[workspace]\nexclude = [\".gw/engine\"]", 1);
    }
    let engine = bind(&root, true)?;
    if old != text {
        use std::io::Write;
        let tmp = root.join(".gw").join("new-manifest");
        fs::File::create_new(&tmp)?.write_all(text.as_bytes())?;
        fs::rename(tmp, file)?;
    }
    println!(
        "{}",
        serde_json::json!({"engine":engine,"migrated":old!=text})
    );
    Ok(())
}
