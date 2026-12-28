//! Compare both ends of the creature fade with single-mesh references.
use glam::{Vec3, vec3};
use world_viewer::{
    desktop::{Quality, level::{self, LevelStage}},
    landscape::Sight,
    renderer::Renderer,
};

#[test]
fn fox_changes_colour_only_at_distance() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let fox = include_bytes!("../../../crates/gw/templates/forest/fox.glb");
    std::fs::write(dir.path().join("fox.glb"), fox)?;
    // Change just the base tint in the fixture's JSON chunk, leaving the
    // byte offsets of the skin, animation and texture untouched.
    let mut blue = fox.to_vec();
    let white = br#""baseColorFactor":[1.0,1.0,1.0,1.0]"#;
    let pos = blue.windows(white.len()).position(|s| s == white).unwrap();
    blue[pos..pos + white.len()].copy_from_slice(br#""baseColorFactor":[0.0,0.0,1.0,1.0]"#);
    std::fs::write(dir.path().join("blue.glb"), blue)?;
    let plan = dir.path().join("fox.plan.json");
    let load = |path: &str, lod: serde_json::Value, landmark: bool| -> anyhow::Result<_> {
        let json = serde_json::json!({
            "version":1, "unit":0.5, "palette":{"a":[0.5,0.5,0.5]},
            "models":{"fox":{"path":path,"clip":"trot","solid":false,"lod":lod,"landmark":landmark}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"},
                     {"op":"mark","kind":"model:fox","at":[10,0,10]}]
        });
        std::fs::write(&plan, json.to_string())?;
        level::read(&plan)
    };
    let place = load("fox.glb", serde_json::json!([{"path":"blue.glb","from":15}]), false)?;
    let mut r = Renderer::headless()?;
    r.resize_frame(1280, 800);
    let mut stage = LevelStage::new(&mut r, &place.level, Quality::Low)?;
    stage.set_models(&r, &place.models)?;
    let draw = |stage: &mut LevelStage, distance: f32, detail: bool| -> anyhow::Result<_> {
        stage.set_detail_levels(detail);
        let sight = Sight { eye: vec3(5., 0.4, 5. + distance), forward: Vec3::NEG_Z };
        stage.draw(&r, None, sight, 0., |_| {});
        Ok(r.readback()?.into_raw())
    };
    let near = draw(&mut stage, 5., true)?;
    assert_eq!(stage.model_stats().creatures_by_version, [1, 0]);
    assert!(near == draw(&mut stage, 5., false)?);
    let far = draw(&mut stage, 60., true)?;
    assert_eq!(stage.model_stats().creatures_by_version, [0, 1]);
    assert!(far != draw(&mut stage, 60., false)?);
    // A landmark changes at the same distances.
    let landmark = load("fox.glb", serde_json::json!([{"path":"blue.glb","from":15}]), true)?;
    stage.set_models(&r, &landmark.models)?;
    assert!(near == draw(&mut stage, 5., true)?);
    assert!(far == draw(&mut stage, 60., true)?);
    let reference = load("blue.glb", serde_json::json!([]), false)?;
    stage.set_models(&r, &reference.models)?;
    assert!(far == draw(&mut stage, 60., false)?);
    Ok(())
}
