//! Read-only environment inspection, including missing development tools.
use serde_json::{Value, json};
use std::{path::Path, process::Command};

fn version(tool: &str) -> Option<String> {
    let out = Command::new(tool).arg("--version").output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub const MIN_RUST: &str = "1.95";
fn compatible(version: &str) -> bool {
    let Some(number) = version.split_whitespace().nth(1) else {
        return false;
    };
    let mut parts = number.split('.');
    let Some(major) = parts.next().and_then(|x| x.parse::<u32>().ok()) else {
        return false;
    };
    let Some(minor) = parts.next().and_then(|x| x.parse::<u32>().ok()) else {
        return false;
    };
    (major, minor) >= (1, 95)
}
fn export_support(verbose: &str) -> Value {
    let host = verbose
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::trim);
    let matrix: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, Vec<String>>,
    > = serde_json::from_str(include_str!("../../../tools/native_targets.json"))
        .expect("native target list");
    let supported: Vec<_> = matrix
        .into_values()
        .flat_map(|arch| arch.into_values().flatten())
        .collect();
    json!({
        "target": host,
        "supported": supported.iter().any(|t| Some(t.as_str()) == host),
        "supported_targets": supported,
    })
}
fn inspect(root: &Path) -> Value {
    let required = [
        "Cargo.toml",
        "Cargo.lock",
        "tools/world-viewer/Cargo.toml",
        "tools/world-viewer/Cargo.lock",
        "tools/world-viewer/src/desktop.rs",
        "crates/cases/Cargo.toml",
        "crates/physics/Cargo.toml",
        "crates/assets/Cargo.toml",
        "crates/audio/Cargo.toml",
    ];
    let mut missing: Vec<_> = required
        .into_iter()
        .filter(|p| !root.join(p).is_file())
        .collect();
    let cargo = version("cargo");
    let rustc = version("rustc");
    let verbose = Command::new("rustc")
        .arg("-vV")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| out.stdout)
        .unwrap_or_default();
    let native = export_support(&String::from_utf8_lossy(&verbose));
    for (name, v) in [("cargo", &cargo), ("rustc", &rustc)] {
        if !v.as_deref().is_some_and(compatible) {
            missing.push(name);
        }
    }
    json!({
        "minimum_rust":MIN_RUST,
        "native_export":native,
        "toolchain_hint":if missing.contains(&"rustc") || missing.contains(&"cargo") {Some("Run rustup update stable and select Rust 1.95 or newer for this project.")} else {None},
        "schema":1,"root":root,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "ready":missing.is_empty() && cargo.is_some() && rustc.is_some(),
        "missing":missing,"cargo":cargo,"rustc":rustc,
        "installation":std::env::var("GW_INSTALLATION_ID").ok(),
        "backend":std::env::var("WGPU_BACKEND").ok(),
        "scope":"Development tools and engine files. Run the starter route with frames to test rendering.",
        "next":["gw","new","--3d","grove"]
    })
}
pub fn command() -> Result<(), Box<dyn std::error::Error>> {
    let root = super::new::engine();
    let data = inspect(&root.canonicalize().unwrap_or(root));
    println!("{data}");
    if data["ready"] != true {
        return Err("check rustc and Cargo (1.95 or newer) and GW_ENGINE_ROOT".into());
    }
    Ok(())
}
#[test]
fn incomplete_root_has_actionable_paths() {
    let v = inspect(Path::new("Cargo.toml"));
    assert_eq!(v["ready"], false);
    assert!(
        v["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "tools/world-viewer/Cargo.toml")
    );
}

#[test]
fn rust_versions() {
    for version in ["rustc 1.92.0", "cargo 1.94.9", "rustc unknown", ""] {
        assert!(!compatible(version));
    }
    for version in [
        "rustc 1.95.0",
        "cargo 1.100.1 (abc)",
        "rustc 1.99.0-nightly",
    ] {
        assert!(compatible(version));
    }
}

#[test]
fn native_export_is_independent_of_development_readiness() {
    for host in [
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-gnu",
    ] {
        let info = export_support(&format!("rustc test\nhost: {host}\nrelease: test"));
        assert_eq!(info["target"], host);
        assert_eq!(info["supported"], true);
    }
    assert_eq!(
        export_support("host: riscv64gc-unknown-linux-gnu")["supported"],
        false
    );
    assert_eq!(export_support("")["supported"], false);
}
