//! `gw model`: Meshwright, the model builder in `meshwright/`. It is a Python
//! package around a Rust core, kept in an environment of its own under
//! `~/.gamewright/models`. Everything runs on this computer.
use crate::new::engine;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn folder() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("GW_MODELS") {
        return Ok(dir.into());
    }
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or("set GW_MODELS to a folder for models")?;
    Ok(Path::new(&home).join(".gamewright/models"))
}
fn source() -> PathBuf {
    engine().join("meshwright")
}
/// The version line of Meshwright's pyproject.toml names its environment.
fn version() -> Result<String> {
    let text = fs::read_to_string(source().join("pyproject.toml"))
        .map_err(|_| "this engine folder has no Meshwright")?;
    text.lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| "Meshwright's version is missing".into())
}
fn python(environment: &Path) -> PathBuf {
    environment.join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    })
}
/// The environment's Python, once `setup` has finished.
fn ready() -> Result<Option<PathBuf>> {
    let environment = folder()?.join(version()?);
    Ok(environment
        .join("ready")
        .is_file()
        .then(|| python(&environment)))
}
/// A library folder in the project wins, then MESHWRIGHT_LIBRARY, then the
/// person's own library beside the environments.
fn library() -> Result<PathBuf> {
    if Path::new("library").is_dir() {
        return Ok(env::current_dir()?.join("library"));
    }
    match env::var_os("MESHWRIGHT_LIBRARY") {
        Some(dir) if !dir.is_empty() => Ok(dir.into()),
        _ => Ok(folder()?.join("library")),
    }
}
fn quiet(tool: &str, args: &[&str]) -> bool {
    Command::new(tool)
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}
fn run(command: &mut Command) -> Result<()> {
    // Standard output may be an MCP connection or JSON for a script.
    let status = command.stdout(std::io::stderr()).status()?;
    if !status.success() {
        return Err(format!(
            "{} failed with {status}",
            command.get_program().to_string_lossy()
        )
        .into());
    }
    Ok(())
}
fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Build Meshwright from its source and install it into its own environment.
pub fn setup() -> Result<()> {
    let base = folder()?;
    let environment = base.join(version()?);
    let _ = fs::remove_file(environment.join("ready"));
    fs::create_dir_all(&base)?;
    let source = source();
    let uv = quiet("uv", &["--version"]);
    let python = python(&environment);
    if uv {
        run(Command::new("uv")
            .args(["venv", "--quiet", "--clear", "--python", "3.12"])
            .arg(&environment))?;
    } else {
        let enough = "import sys; sys.exit(sys.version_info < (3, 12))";
        let tool = env::var("GW_PYTHON")
            .unwrap_or_else(|_| if cfg!(windows) { "python" } else { "python3" }.into());
        if !quiet(&tool, &["-c", enough]) {
            return Err("models need Python 3.12 or newer, or uv (docs.astral.sh/uv). Install one, then run gw model setup".into());
        }
        run(Command::new(tool)
            .args(["-m", "venv", "--clear"])
            .arg(&environment))?;
    }
    let mut install = if uv {
        let mut c = Command::new("uv");
        c.args(["pip", "install", "--quiet", "--python"])
            .arg(&python);
        c
    } else {
        let mut c = Command::new(&python);
        c.args([
            "-m",
            "pip",
            "install",
            "--quiet",
            "--disable-pip-version-check",
        ]);
        c
    };
    // Build outside the engine folder, which stays as it was delivered.
    let build = base.join("build");
    install.env("CARGO_TARGET_DIR", &build);
    eprintln!("Building Meshwright. This takes a few minutes, once.");
    install.arg(&source);
    run(&mut install)?;
    if build.is_dir() {
        fs::remove_dir_all(build)?;
    }
    let library = base.join("library");
    if !library.exists() {
        copy(&source.join("library"), &library)?;
    }
    fs::write(environment.join("ready"), "")?;
    eprintln!("Models are ready. Your library is in {}", library.display());
    Ok(())
}

/// The command that serves the model tools, for `gw mcp` to pass on.
fn server() -> Result<Option<Vec<String>>> {
    let Some(python) = ready()? else {
        return Ok(None);
    };
    Ok(Some(vec![
        python.to_string_lossy().into_owned(),
        // UTF-8 for every file and pipe, on Windows too.
        "-X".into(),
        "utf8".into(),
        "-m".into(),
        "meshwright.cli".into(),
        "mcp".into(),
        "--library".into(),
        library()?.to_string_lossy().into_owned(),
    ]))
}
/// Tell the MCP server, in this process or in a game it starts, about them.
pub fn offer() -> Option<(&'static str, String)> {
    match server() {
        Ok(Some(command)) => Some((gw_cases::mcp::MODELS, serde_json::to_string(&command).ok()?)),
        Ok(None) => {
            eprintln!("Run gw model setup once to add the model tools.");
            None
        }
        Err(e) => {
            eprintln!("No model tools: {e}");
            None
        }
    }
}

pub fn command(args: &[String]) -> Result<()> {
    if args == ["setup"] {
        return setup();
    }
    let python = match ready()? {
        Some(python) => python,
        None => {
            setup()?;
            ready()?.ok_or("Meshwright setup did not finish")?
        }
    };
    let status = Command::new(python)
        .args(["-X", "utf8", "-m", "meshwright.cli"])
        .args(args)
        .env("MESHWRIGHT_LIBRARY", library()?)
        .status()?;
    // The build report has said what is wrong. Keep its exit code.
    std::process::exit(status.code().unwrap_or(1));
}
