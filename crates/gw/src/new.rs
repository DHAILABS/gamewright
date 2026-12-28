//! Scaffold a separate Cargo workspace against this engine checkout.
use std::{fs, path::Path};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MANIFEST: &str = include_str!("../templates/arcade/Cargo.toml.in");

pub fn engine() -> std::path::PathBuf {
    std::env::var_os("GW_ENGINE_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

#[derive(Copy, Clone, PartialEq)]
pub enum Template {
    Arcade,
    Forest,
    Empty,
    Top,
    Iso,
    Third,
    Resonance,
    Defense,
    Windmill,
    World,
    Web,
    Android,
}

pub fn create(destination: &Path, kind: Template) -> Result<()> {
    let root = engine().canonicalize()?;
    let viewer = root.join("tools/world-viewer");
    if !viewer.join("src/arcade/scenario.rs").is_file() {
        return Err("expected gamewright checkout at GW_ENGINE_ROOT".into());
    }
    let name = destination
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("expected a new folder name")?;
    if name.len() > 64
        || !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("use a project name beginning with a letter, up to 64 ASCII letters, digits, dashes or underscores".into());
    }
    let template = match kind {
        Template::Web => "web",
        Template::Android => "android",
        Template::World => "world",
        Template::Forest => "forest",
        Template::Empty => "empty-3d",
        Template::Top => "top-down",
        Template::Iso => "isometric",
        Template::Third => "third-person",
        Template::Resonance => "gameplay",
        Template::Defense => "tower-defense",
        Template::Windmill => "windmill",
        Template::Arcade => "arcade",
    };
    let portable = matches!(kind, Template::Web | Template::Android);
    let stage = matches!(
        kind,
        Template::Empty
            | Template::Top
            | Template::Iso
            | Template::Third
            | Template::Resonance
            | Template::Defense
            | Template::Windmill
    );
    let mut files: Vec<(&str, &[u8])> = if stage {
        let (code, manifest, route): (&[u8], &[u8], &[u8]) = if kind == Template::Windmill {
            (
                include_bytes!("../templates/stage/windmill.rs"),
                include_bytes!("../templates/stage/windmill.json"),
                include_bytes!("../templates/stage/harbor.json"),
            )
        } else if kind == Template::Resonance {
            (
                include_bytes!("../templates/stage/resonance.rs"),
                include_bytes!("../templates/stage/resonance.json"),
                include_bytes!("../templates/stage/catch.json"),
            )
        } else if kind == Template::Defense {
            (
                include_bytes!("../templates/stage/defense.rs"),
                include_bytes!("../templates/stage/defense.json"),
                include_bytes!("../templates/stage/win.json"),
            )
        } else {
            (
                if kind == Template::Empty {
                    include_bytes!("../templates/stage/empty.rs")
                } else {
                    include_bytes!("../templates/stage/main.rs")
                },
                include_bytes!("../templates/stage/gamewright.json"),
                include_bytes!("../templates/stage/route.json"),
            )
        };
        vec![
            ("src/main.rs", code),
            ("gamewright.json", manifest),
            ("route.json", route),
            (
                "Cargo.toml",
                include_bytes!("../templates/stage/Cargo.toml.in"),
            ),
            (
                "README.md",
                if kind == Template::Windmill {
                    include_bytes!("../templates/stage/WINDMILL.md")
                } else {
                    include_bytes!("../templates/stage/README.md")
                },
            ),
            ("API.md", super::guide::GUIDE.as_bytes()),
        ]
    } else if portable {
        vec![
            (
                "Cargo.toml",
                include_bytes!("../templates/web/Cargo.toml.in"),
            ),
            (
                "gamewright.json",
                include_bytes!("../templates/web/gamewright.json"),
            ),
            ("src/lib.rs", include_bytes!("../templates/web/lib.rs")),
            ("src/main.rs", include_bytes!("../templates/web/main.rs")),
            ("route.json", include_bytes!("../templates/web/route.json")),
            ("README.md", include_bytes!("../templates/web/README.md")),
        ]
    } else if kind == Template::World {
        vec![
            (
                "render.json",
                include_bytes!("../templates/world/render.json"),
            ),
            (
                "surfaces.json",
                include_bytes!("../templates/world/surfaces.json"),
            ),
            ("guide.pcm", include_bytes!("../templates/world/guide.pcm")),
            (
                "traveller.actor",
                include_bytes!("../templates/world/traveller.actor"),
            ),
            (
                "keeper.actor",
                include_bytes!("../templates/world/keeper.actor"),
            ),
            (
                "motion-license.txt",
                include_bytes!("../templates/world/motion-license.txt"),
            ),
            (
                "Cargo.toml",
                include_bytes!("../templates/world/Cargo.toml.in"),
            ),
            ("src/main.rs", include_bytes!("../templates/world/main.rs")),
            (
                "pine.glb",
                include_bytes!("../templates/world/../forest/far.glb"),
            ),
            (
                "gamewright.json",
                include_bytes!("../templates/world/gamewright.json"),
            ),
            (
                "route.json",
                include_bytes!("../templates/world/route.json"),
            ),
            (
                "world.json",
                include_bytes!("../templates/world/world.json"),
            ),
            (
                "ridge.json",
                include_bytes!("../templates/world/ridge.json"),
            ),
            (
                "forest.json",
                include_bytes!("../templates/world/forest.json"),
            ),
            (
                "village.json",
                include_bytes!("../templates/world/village.json"),
            ),
            (
                "stride.json",
                include_bytes!("../templates/world/stride.json"),
            ),
            ("README.md", include_bytes!("../templates/world/README.md")),
        ]
    } else if kind == Template::Forest {
        vec![
            (
                "Cargo.toml",
                include_bytes!("../templates/forest/Cargo.toml.in"),
            ),
            (
                "gamewright.json",
                include_bytes!("../templates/forest/gamewright.json"),
            ),
            ("src/main.rs", include_bytes!("../templates/forest/main.rs")),
            (
                "src/sound.rs",
                include_bytes!("../templates/forest/sound.rs"),
            ),
            ("src/game.rs", include_bytes!("../templates/forest/game.rs")),
            (
                "src/grove.rs",
                include_bytes!("../templates/forest/grove.rs"),
            ),
            ("fox.glb", include_bytes!("../templates/forest/fox.glb")),
            (
                "spruce.glb",
                include_bytes!("../templates/forest/spruce.glb"),
            ),
            ("far.glb", include_bytes!("../templates/forest/far.glb")),
            ("fox.json", include_bytes!("../templates/forest/fox.json")),
            (
                "route.json",
                include_bytes!("../templates/forest/route.json"),
            ),
            ("README.md", include_bytes!("../templates/forest/README.md")),
            ("ENGINE.md", include_bytes!("../templates/forest/ENGINE.md")),
        ]
    } else {
        vec![
            ("Cargo.toml", MANIFEST.as_bytes()),
            (
                "gamewright.json",
                include_bytes!("../templates/arcade/gamewright.json"),
            ),
            ("src/main.rs", include_bytes!("../templates/arcade/game.rs")),
            ("src/art.rs", include_bytes!("../templates/arcade/art.rs")),
            (
                "route.json",
                include_bytes!("../templates/arcade/route.json"),
            ),
            ("README.md", include_bytes!("../templates/arcade/README.md")),
            ("ENGINE.md", include_bytes!("../templates/arcade/ENGINE.md")),
        ]
    };
    if kind == Template::Windmill {
        files.push((
            "harbor_mill.glb",
            include_bytes!("../templates/stage/harbor_mill.glb"),
        ));
        files.push((
            "harbor_mill.py",
            include_bytes!("../templates/stage/harbor_mill.py"),
        ));
    }
    if kind == Template::Resonance {
        files.push((
            "vault.json",
            include_bytes!("../templates/stage/vault.json"),
        ));
        files.push(("seal.json", include_bytes!("../templates/stage/seal.json")));
        files.push(("miss.json", include_bytes!("../templates/stage/miss.json")));
    }
    if kind == Template::Defense {
        files.push(("pine.glb", include_bytes!("../templates/forest/far.glb")));
        files.push((
            "breach.json",
            include_bytes!("../templates/stage/breach.json"),
        ));
    }
    files.push((
        "rust-toolchain.toml",
        b"[toolchain]\nchannel = \"stable\"\nprofile = \"minimal\"\n",
    ));
    files.push((".gitignore", b"/target/\n/frames/\n/.gw/\n"));
    // Seed dependency versions before the first build. Cargo will add the
    // project itself and prune entries specific to the sample executables.
    let lock = if kind == Template::World {
        fs::read(root.join("Cargo.lock"))?
    } else if portable {
        // The first export must work with cargo build --locked.
        include_str!("../templates/web/Cargo.lock.in")
            .replace("__NAME__", name)
            .into_bytes()
    } else {
        fs::read(viewer.join("Cargo.lock"))?
    };
    files.push(("Cargo.lock", &lock));
    let sdk = Path::new(super::bind::LINK);
    let paths = [
        ("__ENGINE__", sdk.join("tools/world-viewer")),
        ("__PLAY__", sdk.join("crates/play")),
        ("__WEB__", sdk.join("crates/web")),
        ("__AUDIO__", sdk.join("crates/audio")),
        ("__CASES__", sdk.join("crates/cases")),
        ("__ASSETS__", sdk.join("crates/assets")),
        ("__PHYSICS__", sdk.join("crates/physics")),
    ];
    fs::create_dir(destination)?;
    fs::create_dir(destination.join("src"))?;
    super::bind::bind(destination, false)?;
    for &(path, data) in &files {
        use std::io::Write;
        let mut output = fs::File::create_new(destination.join(path))?;
        if [".glb", ".actor", ".pcm"]
            .iter()
            .any(|suffix| path.ends_with(suffix))
            || path == "Cargo.lock"
        {
            output.write_all(data)?;
            continue;
        }
        let mut text = std::str::from_utf8(data)?.replace("__NAME__", name);
        if stage {
            let view = match kind {
                Template::Top => "Rig::top_down(Vec3::ZERO, 16.)?",
                Template::Iso => "Rig::isometric(Vec3::ZERO, 16.)?",
                Template::Third => "Rig::perspective(vec3(0., 3., 5.), Vec3::Y, 1.)?",
                _ => "Rig::perspective(vec3(6., 7., 10.), Vec3::ZERO, 0.95)?",
            };
            text = text
                .replace("__VIEW__", view)
                .replace("__TEMPLATE__", template)
                .replace(
                    "__FOLLOW__",
                    if kind == Template::Third {
                        "true"
                    } else {
                        "false"
                    },
                );
        }
        if path == "gamewright.json" && portable {
            text = text.replace("__HOST__", template);
        }
        if path == "Cargo.toml" {
            text = text.replace(
                "[package]",
                &format!("[package]\nrust-version = \"{}\"", super::doctor::MIN_RUST),
            );
            if kind == Template::Resonance {
                text = text.replace(
                    "path = __ENGINE__",
                    r#"path = __ENGINE__, features = ["gameplay"]"#,
                );
            }
            if kind == Template::Windmill {
                text = text.replace(
                    "[dependencies]",
                    "[dependencies]\ngw-audio = { path = __AUDIO__ }",
                );
            }
            for (token, dir) in &paths {
                text = text.replace(
                    token,
                    &serde_json::to_string(&dir.to_string_lossy().replace('\\', "/"))?,
                );
            }
        }
        output.write_all(text.as_bytes())?;
    }
    let (run, verify) = if portable {
        let output = if kind == Template::Web {
            "play.html"
        } else {
            "play.apk"
        };
        (
            vec!["gw", template, "Cargo.toml", output],
            vec!["cargo", "run", "--locked", "--", "--check", "route.json"],
        )
    } else {
        (
            vec!["cargo", "run"],
            vec!["cargo", "run", "--", "--check", "route.json", "frames"],
        )
    };
    println!(
        "{}",
        serde_json::json!({"project":destination.canonicalize()?,"template":template,"files":files.iter().map(|f|f.0).collect::<Vec<_>>(),"run":run,"verify":verify})
    );
    Ok(())
}
