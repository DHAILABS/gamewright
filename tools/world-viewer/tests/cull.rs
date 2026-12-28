//! Camera cell queries against a solid dividing wall.
use glam::{Affine3A, Vec3, vec3};
use gw_assets::{blockout::Level, rigid::Painted};
use world_viewer::{
    desktop::{Quality, level::{Kind, LevelStage, Models, Placed, Shape}},
    landscape::Sight,
    renderer::Renderer,
};

fn quad(mesh: &mut Vec<[f32; 6]>, p: Vec3, u: Vec3, v: Vec3) {
    for q in [p, p + u, p + u + v, p, p + u + v, p + v] {
        mesh.push([q.x, q.y, q.z, 0.5, 0.3, 0.2]);
    }
}

fn rooms() -> Level {
    let mut mesh = vec![];
    let x = Vec3::X * 6.;
    let y = Vec3::Y * 6.;
    // A spans z=8.5..24. B spans -7..7.5, in two cells. The wall
    // between them has a metre of thickness, with no line of sight around it.
    for (lo, hi) in [(8.5, 24.), (-7., 7.5)] {
        let p = vec3(1., 1., lo);
        let z = Vec3::Z * (hi - lo);
        quad(&mut mesh, p, x, y);
        quad(&mut mesh, p + z, y, x);
        quad(&mut mesh, p, z, x);
        quad(&mut mesh, p + y, x, z);
        quad(&mut mesh, p, y, z);
        quad(&mut mesh, p + x, z, y);
    }
    Level {
        terrain: None,
        mesh, uv: vec![], solids: vec![], markers: vec![], marker_sources: vec![],
        cells: 0, paint: vec![], normals: vec![],
    }
}

#[test]
fn wall_hides_b_and_its_model_until_the_eye_enters_b() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(64, 64);
    let mut stage = LevelStage::new(&mut r, &rooms(), Quality::Low)?;
    let mut models = Models::default();
    let mut panel = Painted::default();
    let lo = vec3(-0.5, -0.5, 0.);
    quad(&mut panel.mesh, lo, Vec3::X, Vec3::Y);
    let at = vec3(4., 4., 4.);
    models.kinds.push(Kind {
        id: "panel".into(), path: Default::default(), model: Shape::Rigid(panel),
        surface: None, lo, hi: -lo,
    });
    models.placed.push(Placed {
        kind: 0, marker: 0, at: Affine3A::from_translation(at), yaw: 0.,
        solid: false, lo: at + lo, hi: at - lo,
    });
    stage.set_models(&r, &models)?;
    let draw = |stage: &mut LevelStage, z| {
        let sight = Sight { eye: vec3(4., 4., z), forward: Vec3::NEG_Z };
        stage.draw(&r, None, sight, 0., |_| {});
        r.readback()
    };
    stage.set_culling(false);
    let reference = draw(&mut stage, 23.)?;
    stage.set_culling(true);
    draw(&mut stage, 23.)?;
    assert_eq!(stage.cull_stats().cells_hidden, 0);
    draw(&mut stage, 23.)?;
    let culled = draw(&mut stage, 23.)?;
    let stats = stage.cull_stats();
    assert_eq!(stats.cells_hidden, 2, "{stats:?}");
    assert_eq!(stats.models_hidden, 1);
    assert_eq!(stats.level_triangles_drawn, 10); // A without its rear wall
    assert_eq!(culled.as_raw(), reference.as_raw());
    draw(&mut stage, 6.)?;
    draw(&mut stage, 6.)?;
    let stats = stage.cull_stats();
    assert_eq!(stats.cells_drawn, 2, "{stats:?}");
    assert_eq!(stats.level_triangles_drawn, 12);
    assert_eq!(stats.models_hidden, 0);
    Ok(())
}
