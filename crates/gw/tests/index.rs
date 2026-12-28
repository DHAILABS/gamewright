use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Package(PathBuf);

impl Package {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("gw-index-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("scene")).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.join("scene").join(name), data).unwrap();
    }

    fn index(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let run = Command::new(env!("CARGO_BIN_EXE_gw"))
            .current_dir(&self.0)
            .env_remove("GW_TRAVEL")
            .args([
                "index",
                "scene/plan.json",
                "--root",
                ".",
                "--out",
                "out.json",
            ])
            .args(args)
            .output()
            .unwrap();
        if !run.status.success() {
            return Err(String::from_utf8_lossy(&run.stderr).into_owned());
        }
        Ok(fs::read(self.0.join("out.json")).unwrap())
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_slice(&self.index(args).unwrap()).unwrap()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn quarry_handoff() {
    let package = Package::new("quarry");
    package.put("plan.json", include_bytes!("data/quarry/scene/plan.json"));
    package.put("stone.gltf", include_bytes!("data/quarry/scene/stone.gltf"));
    package.put("stone.bin", include_bytes!("data/quarry/scene/stone.bin"));
    let args = ["--zone", "cut"];
    let bytes = package.index(&args).unwrap();
    assert_eq!(bytes, package.index(&args).unwrap());
    assert_eq!(
        bytes.as_slice(),
        include_bytes!("data/quarry/scene/index.json")
    );
}

#[test]
fn tweaks_expand_at_each_instance_and_keep_ambiguous_paths() {
    let package = Package::new("instances");
    package.put(
        "plan.json",
        r#"{
        "version":1,"unit":1,"palette":{"a":[1,0,0]},"tweaks":"edit.json",
        "parts":{"box":[{"op":"mark","kind":"area","id":"pit","at":[0,0,0]}]},
        "steps":[{"op":"place","id":"one","part":"box","at":[0,0,0]},
                 {"op":"place","id":"one","part":"box","at":[2,0,0]},
                 {"op":"mark","id":"one","kind":"entry","at":[0,0,0]},
                 {"op":"mark","id":"out","kind":"exit","at":[0,0,0]}]
    }"#,
    );
    let args = ["--zone", "cut"];
    assert!(package.index(&args).unwrap_err().contains("edit.json"));
    package.put(
        "edit.json",
        r#"{"version":1,"next":2,"tweaks":[
        {"at":"box","add":{"op":"mark","id":"edit-1","kind":"exit","at":[0,0,0]}}
    ]}"#,
    );
    let index = package.json(&args);
    assert_eq!(
        index["resolved"],
        json!({
            "dependencies":[{"from":"scene/plan.json","to":"scene/edit.json"}],
            "targets":[
                {"path":"one","kind":"entry"},
                {"path":"one","kind":"part"},
                {"path":"one","kind":"part"},
                {"path":"one/edit-1","kind":"exit"},
                {"path":"one/edit-1","kind":"exit"},
                {"path":"one/pit","kind":"area"},
                {"path":"one/pit","kind":"area"},
                {"path":"out","kind":"exit"}
            ],
            "areas":["one/pit","one/pit"]
        })
    );
    assert_eq!(index["files"].as_array().unwrap().len(), 2);
}

#[test]
fn host_ground_and_explicit_view() {
    let package = Package::new("ground");
    package.put(
        "plan.json",
        r#"{
        "version":1,"unit":0.25,"palette":{"a":[1,0,0]},"steps":[],
        "terrain":{"zone":"moor","travel":"walk","materials":["a"],"regions":"colour.bin"},
        "far_distance":333.125,"haze_start":12.0625,"haze_full":320,"haze_colour":[0.2,0.4,0.6]
    }"#,
    );
    package.put("colour.bin", [0]);
    assert!(
        package
            .index(&["--travel", "other=1,2,450"])
            .unwrap_err()
            .contains("walk")
    );
    let index = package.json(&["--travel", "walk=1500,600,450"]);
    assert_eq!(
        index["settings"],
        json!([{"zone":"moor","draw_mm":333125,
        "haze":{"start_mm":12063,"full_mm":320000,"colour":[0.2,0.4,0.6]}}])
    );
    assert_eq!(
        index["resolved"]["dependencies"],
        json!([
            {"from":"scene/plan.json","to":"scene/colour.bin"}
        ])
    );
    assert_eq!(index["files"].as_array().unwrap().len(), 2);
}

#[test]
fn resources_are_closed_and_deduplicated() {
    let package = Package::new("resources");
    package.put(
        "plan.json",
        r#"{
        "version":1,"unit":1,"palette":{"a":[1,0,0]},"steps":[],
        "models":{"x":{"path":"x.gltf","lod":[{"from":8,"path":"low.gltf"}]}},
        "surfaces":{"a":{"albedo":"a.png","normal":"n.png","height":"h.png","orm":"o.png"}},
        "effects":{"torch":{"effect":"flame"},"cloud":{"effect":"cloud.json"}},
        "terrain":{"file":"floor","scene":"paint","materials":["a"]}
    }"#,
    );
    for name in [
        "a.png",
        "n.png",
        "h.png",
        "o.png",
        "cloud.json",
        "floor",
        "paint",
    ] {
        package.put(name, [0]);
    }
    package.put(
        "x.gltf",
        r#"{"asset":{"version":"2.0"},"images":[{"uri":"%61.png"},{"uri":"a.png"}]}"#,
    );
    package.put("low.gltf", include_bytes!("data/quarry/scene/stone.gltf"));
    let args = ["--zone", "cut"];
    assert!(package.index(&args).unwrap_err().contains("stone.bin"));
    package.put("stone.bin", include_bytes!("data/quarry/scene/stone.bin"));
    let index = package.json(&args);
    let edges: Vec<_> = index["resolved"]["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["from"].as_str().unwrap(), d["to"].as_str().unwrap()))
        .collect();
    let plan = "scene/plan.json";
    assert_eq!(
        edges,
        [
            ("scene/low.gltf", "scene/stone.bin"),
            (plan, "scene/a.png"),
            (plan, "scene/cloud.json"),
            (plan, "scene/floor"),
            (plan, "scene/h.png"),
            (plan, "scene/low.gltf"),
            (plan, "scene/n.png"),
            (plan, "scene/o.png"),
            (plan, "scene/paint"),
            (plan, "scene/x.gltf"),
            ("scene/x.gltf", "scene/a.png")
        ]
    );
    assert_eq!(index["files"].as_array().unwrap().len(), 11);
}

#[test]
fn refuses_malformed_models_escapes_and_symlinks_by_name() {
    let package = Package::new("failures");
    package.put("plan.json", include_bytes!("data/quarry/scene/plan.json"));
    let args = ["--zone", "cut"];
    package.put("stone.gltf", "bad");
    assert!(package.index(&args).unwrap_err().contains("stone.gltf"));
    package.put(
        "stone.gltf",
        r#"{"asset":{"version":"2.0"},"images":[{"uri":"../../outside.png"}]}"#,
    );
    let error = package.index(&args).unwrap_err();
    assert!(
        error.contains("outside.png") && error.contains("root"),
        "{error}"
    );
    #[cfg(unix)]
    {
        package.put("stone.gltf", include_bytes!("data/quarry/scene/stone.gltf"));
        std::os::unix::fs::symlink("plan.json", package.0.join("scene/stone.bin")).unwrap();
        let error = package.index(&args).unwrap_err();
        assert!(
            error.contains("stone.bin") && error.contains("symlink"),
            "{error}"
        );
    }
    assert!(!package.0.join("out.json").exists());
}

#[test]
fn default_root_and_embedded_resources() {
    let package = Package::new("embedded");
    package.put(
        "plan.json",
        r#"{
        "version":1,"unit":1,"palette":{"a":[1,0,0]},"steps":[],
        "models":{"x":{"path":"x.gltf"}}
    }"#,
    );
    package.put(
        "x.gltf",
        r#"{"asset":{"version":"2.0"},
        "buffers":[{"uri":"data:application/octet-stream;base64,AQID","byteLength":3}],
        "images":[{"uri":"data:image/png;base64,AQID"}]}"#,
    );
    let run = |extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_gw"))
            .current_dir(package.0.join("scene"))
            .env_remove("GW_TRAVEL")
            .args(["index", "plan.json", "--zone", "cut", "--out", "out.json"])
            .args(extra)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&fs::read(package.0.join("scene/out.json")).unwrap())
            .unwrap()
    };
    let index = run(&[]);
    assert_eq!(index["plan"], "plan.json");
    assert_eq!(index["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        index["resolved"]["dependencies"],
        json!([{"from":"plan.json","to":"x.gltf"}])
    );
    assert_eq!(run(&["--root", ".."])["plan"], "scene/plan.json");
}

#[test]
fn missing_or_escaping_tweak_is_refused_before_loading() {
    let package = Package::new("tweak");
    let args = ["--zone", "cut"];
    let mut plan =
        json!({"version":1,"unit":1,"palette":{"a":[1,0,0]},"steps":[],"tweaks":"../../bad.json"});
    package.put("plan.json", plan.to_string());
    let error = package.index(&args).unwrap_err();
    assert!(
        error.contains("bad.json") && error.contains("root"),
        "{error}"
    );
    plan["tweaks"] = json!("edit.json");
    package.put("plan.json", plan.to_string());
    package.put(
        "edit.json",
        r#"{"version":1,"next":1,"tweaks":[{"at":"gone","set":{"turn":1},"was":{"turn":0}}]}"#,
    );
    let error = package.index(&args).unwrap_err();
    assert!(
        error.contains("edit.json") && error.contains("gone"),
        "{error}"
    );
}
