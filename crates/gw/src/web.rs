//! Package a trusted Rust game as a portable, self-contained HTML document.
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8], &'static str> {
    let (next, rest) = bytes
        .split_at_checked(n)
        .ok_or("truncated WebAssembly section")?;
    *bytes = rest;
    Ok(next)
}

fn number(bytes: &mut &[u8]) -> Result<usize, &'static str> {
    let mut n = 0;
    for i in 0..5 {
        let b = take(bytes, 1)?[0];
        if i == 4 && b > 15 {
            break;
        }
        n |= usize::from(b & 127) << (7 * i);
        if b < 128 {
            return Ok(n);
        }
    }
    Err("invalid WebAssembly length")
}

// Check the interface of the compiler's output. The browser validates the
// instructions and verifies the ABI version before calling the game.
fn interface(bytes: &[u8]) -> Result<(), &'static str> {
    let mut data = bytes
        .strip_prefix(b"\0asm\x01\0\0\0")
        .ok_or("expected WebAssembly 1")?;
    let mut required = vec![
        "gw_version",
        "gw_init",
        "gw_ptr",
        "gw_len",
        "gw_vertices",
        "gw_floats",
        "gw_step",
        "memory",
    ];
    while !data.is_empty() {
        let id = take(&mut data, 1)?[0];
        let len = number(&mut data)?;
        let mut section = take(&mut data, len)?;
        if id == 2 && number(&mut section)? != 0 {
            return Err("browser games must have no host imports");
        }
        if id != 7 {
            continue;
        }
        let count = number(&mut section)?;
        for _ in 0..count {
            let len = number(&mut section)?;
            let name = take(&mut section, len)?;
            let kind = take(&mut section, 1)?[0];
            number(&mut section)?;
            if kind == if name == b"memory" { 2 } else { 0 } {
                required.retain(|key| key.as_bytes() != name);
            }
        }
        if !section.is_empty() {
            return Err("unexpected export data");
        }
    }
    if !required.is_empty() {
        return Err("missing Gamewright web exports, call gw_web::export! in a cdylib");
    }
    Ok(())
}

// Rust includes source paths in panic locations even in a stripped binary.
// Apply the most specific mappings last. Keep paths with spaces as one flag.
fn remap(cmd: &mut Command, project: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut flags = vec![];
    let home = env::home_dir();
    let cargo = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|p| p.join(".cargo")));
    for (dir, label) in [
        (home, "home"),
        (Some(crate::new::engine()), "gamewright"),
        (Some(project.to_owned()), "game"),
        (cargo, "cargo"),
    ] {
        let Some(path) = dir.and_then(|p| p.canonicalize().ok()) else {
            continue;
        };
        let text = path.to_str().ok_or("web builds require UTF-8 paths")?;
        flags.push(format!("--remap-path-prefix={text}={label}"));
        #[cfg(windows)]
        if let Some(short) = text.strip_prefix(r"\\?\") {
            flags.push(format!("--remap-path-prefix={short}={label}"));
        }
    }
    // Cargo gives inherited environment flags precedence over config arrays.
    if let Some(existing) = env::var_os("CARGO_ENCODED_RUSTFLAGS").or_else(|| {
        env::var("RUSTFLAGS")
            .ok()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join("\x1f").into())
    }) {
        let mut all = existing;
        if !all.is_empty() {
            all.push("\x1f");
        }
        all.push(flags.join("\x1f"));
        cmd.env("CARGO_ENCODED_RUSTFLAGS", all);
    } else {
        cmd.arg("--config").arg(format!(
            "target.wasm32-unknown-unknown.rustflags={}",
            serde_json::to_string(&flags)?
        ));
    }
    Ok(())
}

fn compile(manifest: &Path, example: Option<&str>) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut cmd = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cmd.args([
        "build",
        "--locked",
        "--release",
        "--message-format=json-render-diagnostics",
        "--target",
        "wasm32-unknown-unknown",
        "--manifest-path",
    ])
    .arg(manifest);
    if let Some(name) = example {
        cmd.args(["--example", name]);
    } else {
        cmd.arg("--lib");
    }
    remap(
        &mut cmd,
        manifest.parent().ok_or("missing project directory")?,
    )?;
    let result = cmd.output()?;
    if !result.status.success() {
        return Err(format!("web build failed. Check rustup target add wasm32-unknown-unknown and the project lockfile.\n{}",
            String::from_utf8_lossy(&result.stderr)).into());
    }
    let mut files = vec![];
    for row in result.stdout.split(|b| *b == b'\n') {
        let Ok(item) = serde_json::from_slice::<Value>(row) else {
            continue;
        };
        if item["reason"] != "compiler-artifact"
            || item["manifest_path"]
                .as_str()
                .and_then(|p| Path::new(p).canonicalize().ok())
                .as_deref()
                != Some(manifest)
        {
            continue;
        }
        if let Some(names) = item["filenames"].as_array() {
            files.extend(
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|n| n.ends_with(".wasm"))
                    .map(PathBuf::from),
            );
        }
    }
    if files.len() != 1 {
        return Err(
            "expected one .wasm file. Set crate-type = [\"cdylib\"] in the selected project".into(),
        );
    }
    Ok(files.remove(0))
}

pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let usage = "expected gw web Cargo.toml NEW.html [--example NAME]";
    let [project, name, rest @ ..] = args else {
        return Err(usage.into());
    };
    let example = match rest {
        [] => None,
        [flag, name] if flag == "--example" => Some(name.as_str()),
        _ => return Err(usage.into()),
    };
    let path = Path::new(name);
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("html"))
        || path.try_exists()?
    {
        return Err("choose a new .html file".into());
    }
    let manifest = Path::new(project).canonicalize()?;
    if manifest.file_name().is_none_or(|name| name != "Cargo.toml") {
        return Err(usage.into());
    }
    let module = fs::read(compile(&manifest, example)?)?;
    interface(&module)?;
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(&module)?;
    let page = include_str!("web/player.html")
        .replace("@STYLE@", include_str!("web/player.css"))
        .replace("@RENDER@", include_str!("web/render.js"))
        .replace(
            "@meshVS@",
            include_str!("../../web/shaders/mesh.vert").trim_end(),
        )
        .replace(
            "@meshFS@",
            include_str!("../../web/shaders/mesh.frag").trim_end(),
        )
        .replace(
            "@pointVS@",
            include_str!("../../web/shaders/point.vert").trim_end(),
        )
        .replace(
            "@pointFS@",
            include_str!("../../web/shaders/point.frag").trim_end(),
        )
        .replace("@PLAYER@", include_str!("web/player.js"))
        .replace("@GAME@", &STANDARD.encode(gzip.finish()?));
    let mut out = fs::File::create_new(path)?;
    out.write_all(page.as_bytes())?;
    out.flush()?;
    println!(
        "{}",
        json!({"version":1,"output":path,"module_bytes":module.len(),
        "bytes":page.len(),"sha256":format!("{:x}",Sha256::digest(page.as_bytes()))})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_imports_impostors_and_bad_lengths() {
        let module = b"\0asm\x01\0\0\0";
        for extra in [
            &b""[..],
            b"\x02\x01\x01",
            b"\x07\x01\x01",
            b"\x07\xff\xff\xff\xff\x10",
            b"\x07\x09\x01\x06memory\0",
        ] {
            assert!(interface(&[&module[..], extra].concat()).is_err());
        }
    }
}
