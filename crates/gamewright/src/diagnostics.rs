//! Opt-in local panic reports. No network traffic. Excludes arguments, environment and panic payload.
use std::{
    io::{self, Write},
    path::PathBuf,
    sync::OnceLock,
};

pub fn install_from_env(game: &'static str, version: &'static str) -> io::Result<bool> {
    let Some(dir) = std::env::var_os("GW_CRASH_DIR").filter(|v| !v.is_empty()) else {
        return Ok(false);
    };
    install(PathBuf::from(dir), game, version)?;
    Ok(true)
}
/// Call from main before starting threads. Preserve the application's previous hook.
pub fn install(dir: PathBuf, game: &'static str, version: &'static str) -> io::Result<()> {
    static ONCE: OnceLock<()> = OnceLock::new();
    std::fs::create_dir_all(&dir)?;
    ONCE.get_or_init(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info.location().map(|p| {
                (
                    p.file().rsplit(['/', '\\']).next().unwrap_or("unknown"),
                    p.line(),
                    p.column(),
                )
            });
            let _ = report(&dir, game, version, location);
            previous(info);
        }));
    });
    Ok(())
}
fn report(
    dir: &std::path::Path,
    game: &str,
    version: &str,
    location: Option<(&str, u32, u32)>,
) -> io::Result<()> {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let id = std::process::id();
    let report = serde_json::json!({"schema":1,"event":"panic","game":game,"version":version,"location":location,"unix_ms":time,"pid":id,"os":std::env::consts::OS,"arch":std::env::consts::ARCH});
    let mut file = std::fs::File::create_new(dir.join(format!("panic-{time}-{id}.json")))?;
    serde_json::to_writer(&mut file, &report)?;
    file.flush()
}
