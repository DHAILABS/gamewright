//! The simple lighting, with which every Mac plays, draws the marks on the ground and on things.
//! A file of its own: the choice is read from the environment while the scene is made.
use glam::{Vec3, Vec4};
use image::{Rgba, RgbaImage};
use world_viewer::{
    landscape::{Batch, Camera, Landscape, Sight},
    renderer::Renderer,
    vfx::{Effect, Pattern},
};

fn png(pixel: [u8; 4]) -> &'static [u8] {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(512, 512, Rgba(pixel)).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner().leak()
}

/// A slab 6 m wide whose top lies at `y`.
fn slab(y: f32) -> Vec<[f32; 6]> {
    let c = |x: f32, z: f32| [x, y, z, 0.3, 0.3, 0.3];
    vec![c(-3., -3.), c(-3., 3.), c(3., 3.), c(-3., -3.), c(3., 3.), c(3., -3.)]
}

#[test]
fn a_ring_shows_on_ground_and_on_a_floor() -> anyhow::Result<()> {
    // Safety: the only test of this program, and nothing else runs yet.
    unsafe { std::env::set_var("GW_COMPACT_LIGHTING", "1") };
    let mut r = Renderer::headless()?;
    r.resize_frame(384, 240);
    let half = 20.;
    let v: Vec<[f32; 9]> = [(-half, -half), (-half, half), (half, half), (half, -half)]
        .map(|(x, z)| [x, 0., z, 1., 1., 1., 0., x, z]).to_vec();
    let maps = [[png([120, 120, 120, 255]), png([128, 128, 255, 255]), png([255, 220, 0, 255])]; 6];
    let mut scene = Landscape::configured(&r, &v, &[0, 1, 2, 0, 2, 3], &maps, false, true);
    assert!(scene.compact_lighting());
    let gold = RgbaImage::from_fn(512, 512, |x, y| {
        let d = Vec3::new(x as f32 - 255.5, y as f32 - 255.5, 0.).length() / 256.;
        Rgba([255, 190, 20, if (0.7..0.95).contains(&d) { 255 } else { 0 }])
    });
    scene.decal_images(&r, &[("ring", gold.as_raw(), 512, 512)])?;
    let sight = Sight { eye: Vec3::new(0., 4., 4.), forward: Vec3::new(0., -1., -1.).normalize() };
    let draw = |scene: &Landscape, models: &[Batch]| {
        scene.draw(&r, None, Vec3::ZERO, Camera::Walk { sight, models }, |_| {});
        r.readback()
    };
    let mut floor = Batch::new(&r, &slab(0.5));
    floor.place(&r, &[[0., 0., 0., 1., 0.]]);
    let painted = scene.parse_effect(r#"{"advanced":{"decals":[{"pattern":{"image":"ring"},"life":0,"fade":0,"radius":1.2}]}}"#)?;
    let drawn = |pattern: Pattern| painted.tuned(|_, a| {
        (a.decals[0].pattern, a.decals[0].color) = (pattern.clone(), Vec4::new(3.2, 1.78, 0.22, 0.98));
    });
    let forms: [(&str, Effect); 5] = [("painted", painted.clone()), ("target", drawn(Pattern::Target)?),
        ("arcs", drawn(Pattern::Arcs)?), ("studs", drawn(Pattern::Studs)?), ("hoop", drawn(Pattern::Hoop)?)];
    let gold = |p: &Rgba<u8>| i32::from(p[0]) > i32::from(p[2]) + 40;
    for (place, models, y) in [("ground", &[][..], 0.), ("floor", std::slice::from_ref(&floor), 0.5)] {
        let bare = draw(&scene, models)?;
        assert_eq!(bare.pixels().filter(|p| gold(p)).count(), 0);
        for (form, fx) in &forms {
            let at = Vec3::Y * y;
            let id = scene.vfx.play(fx, at, at, 1).unwrap();
            let marked = draw(&scene, models)?;
            let shown = marked.pixels().filter(|p| gold(p)).count();
            println!("{place}, {form}: {shown} gold points");
            assert!(shown > 60, "{place}: no {form}");
            // Nothing changes away from the mark, and nothing stays when it goes.
            assert_eq!(marked.get_pixel(3, 236), bare.get_pixel(3, 236));
            scene.vfx.stop(id, true);
            assert!(draw(&scene, models)? == bare, "{place}: {form} left something behind");
        }
    }
    Ok(())
}
