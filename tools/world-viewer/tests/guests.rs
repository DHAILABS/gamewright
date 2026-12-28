//! A game's own models and lights in a stage's frame.
use glam::{Affine3A, Vec3, vec3};
use gw_assets::blockout::Level;
use world_viewer::{
    desktop::{Quality, level::{Guests, LevelStage}},
    landscape::{Batch, Sight},
    lights::Light,
    renderer::Renderer,
};

fn quad(p: Vec3, u: Vec3, v: Vec3) -> Vec<[f32; 6]> {
    [p, p + u, p + u + v, p, p + u + v, p + v]
        .map(|q| [q.x, q.y, q.z, 0.5, 0.3, 0.2]).to_vec()
}

#[test]
fn guests_are_drawn_lit_and_handed_back() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(64, 64);
    // A wall facing the camera, 10 m away.
    let level = Level {
        terrain: None, mesh: quad(vec3(-8., -8., -10.), Vec3::X * 16., Vec3::Y * 16.),
        uv: vec![], solids: vec![], markers: vec![], marker_sources: vec![],
        cells: 0, paint: vec![], normals: vec![],
    };
    let mut stage = LevelStage::new(&mut r, &level, Quality::Low)?;
    let sight = Sight { eye: Vec3::ZERO, forward: Vec3::NEG_Z };
    let mut models: Vec<Batch> = [-1.5, 0.5].iter().enumerate().map(|(i, &x)| {
        let mut b = Batch::new(&r, &quad(vec3(x, -0.5, 0.), Vec3::X, Vec3::Y)).named(format!("guest {i}"));
        b.place_affine(&r, &[Affine3A::from_translation(Vec3::NEG_Z * 4.)]);
        b
    }).collect();
    let mut shot = |models: &mut Vec<Batch>, lights: &[Light]| {
        stage.draw_with(&r, None, sight, 0., Guests { models, lights, focus: Vec3::ZERO }, |_| {});
        r.readback()
    };
    let empty = shot(&mut vec![], &[])?;
    let full = shot(&mut models, &[])?;
    let names: Vec<_> = models.iter().map(|b| b.source.as_deref().unwrap()).collect();
    assert_eq!(names, ["guest 0", "guest 1"]);
    assert_ne!(full.as_raw(), empty.as_raw(), "guests were not drawn");
    // Nothing of a guest stays behind, and the next frame draws them again.
    assert_eq!(shot(&mut vec![], &[])?.as_raw(), empty.as_raw());
    assert_eq!(shot(&mut models, &[])?.as_raw(), full.as_raw());
    // A guest light brightens this frame only.
    let sum = |i: &[u8]| i.iter().map(|&v| u64::from(v)).sum::<u64>();
    let lamp = [Light::point(Vec3::NEG_Z * 3., 12., Vec3::splat(20.))];
    assert!(sum(shot(&mut models, &lamp)?.as_raw()) > sum(full.as_raw()));
    assert_eq!(shot(&mut models, &[])?.as_raw(), full.as_raw());
    // The plain call draws the same picture as an empty guest list.
    stage.draw(&r, None, sight, 0., |_| {});
    assert_eq!(r.readback()?.as_raw(), empty.as_raw());
    Ok(())
}
