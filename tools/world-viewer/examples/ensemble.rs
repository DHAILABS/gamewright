//! Render four independently sampled copies of one tower mesh, then solo controls.
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3, vec3};
use serde_json::json;
use std::{fs, path::PathBuf};
use world_viewer::{
    cinema::{History, PipelineCache, Scene, district::Production, world_effects},
    materialx::Quality,
    renderer::Renderer,
};

fn main() -> Result<()> {
    let root = PathBuf::from("captures/tower");
    let out = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("ensemble"));
    fs::create_dir_all(&out)?;
    let mut doc: Production = serde_json::from_slice(&fs::read(root.join("production.json"))?)?;
    doc.characters.clear();
    doc.rooms.clear();
    doc.script =
        serde_json::from_value(json!({"hz":60,"start":"take","takes":{"take":{"ticks":3600,
        "camera":[[0,{"eye":[0,1.5,6.8],"target":[0,1.4,0],"fov":36}]]}}}))?;
    let people: Vec<_> = (0..4)
        .map(|i| {
            json!({"id":format!("a{i}"),"prefab":"actor",
        "local":{"position":[(1.5-i as f32)*1.85,0,0]}})
        })
        .collect();
    doc.scene = json!({"version":1,"prefabs":{"actor":[{"id":"body","component":{"mesh":"wizard"}}]},
        "instances":people});
    let mut game = doc.build(&root)?;
    let stream = fs::read(root.join("motion.bin"))?;
    let poses: Vec<Vec<Mat4>> = stream
        .chunks_exact((96 * 16 + 8) * 4)
        .map(|row| {
            row.chunks_exact(64)
                .map(|m| {
                    Mat4::from_cols_array(&std::array::from_fn(|i| {
                        f32::from_le_bytes(m[4 * i..4 * i + 4].try_into().unwrap())
                    }))
                })
                .collect()
        })
        .collect();
    ensure!(poses.len() == 841, "incomplete source track");
    let mut r = Renderer::headless()?;
    let size = [1120, 630];
    r.resize_frame(size[0], size[1]);
    let fx = world_effects(include_str!("../../../games/tower/tower.wgsl"));
    let plan = game.recipe.compile_with_effects(Quality::Economy, &fx)?.0;
    let mut scene = Scene::new(&r, &mut PipelineCache::default(), &plan, &root)?;
    let mut history = History::default();
    let draw = |game: &mut world_viewer::cinema::district::Runtime,
                history: &mut History,
                scene: &mut Scene,
                ids: [usize; 4],
                mask: u8,
                cut: u32|
     -> Result<image::RgbaImage> {
        game.advance(0, None, size)?;
        let f = &mut game.frame;
        f.view = Mat4::look_at_lh(vec3(0., 1.6, 6.3), vec3(0., 1.35, 0.), Vec3::Y);
        f.projection = Mat4::perspective_lh(0.67, 16. / 9., 0.02, 50.);
        f.environment.sky = vec3(0.42, 0.51, 0.65);
        f.environment.toward_sun = vec3(-0.3, 0.56, 1.).normalize();
        f.environment.sunlight = vec3(1.91, 1.37, 0.86);
        f.environment.bloom = 0.;
        f.light_view_projection = Mat4::orthographic_lh(-5., 5., -3., 3., 0.01, 20.)
            * Mat4::look_at_lh(vec3(0., 3., 7.), Vec3::Y, Vec3::Y);
        let mut packet = game.packet(size[1], None, 0)?;
        let off = [Mat4::from_translation(Vec3::Y * 20.); 96];
        for k in 0..4 {
            let i = if cut % 2 == 0 { k } else { 3 - k };
            if game.graph.handle(&format!("a{i}")).is_none() {
                continue;
            }
            packet.pose(
                &format!("a{i}/body"),
                if mask & (1 << i) == 0 {
                    &off
                } else {
                    &poses[ids[i]]
                },
                None,
            )?;
        }
        scene.place_world(&packet)?;
        let data = history.encode(&game.frame, cut.into(), size);
        let mut enc = r.device().create_command_encoder(&Default::default());
        scene.encode(r.queue(), &mut enc, r.color_target(), &data, None);
        r.queue().submit([enc.finish()]);
        r.readback()
    };
    let mut ids = [120, 369, 555, 705];
    let mut cut = 1;
    let mut results = vec![];
    let mut previous: Option<image::RgbaImage> = None;
    for round in 0..2 {
        let joined = draw(&mut game, &mut history, &mut scene, ids, 15, cut)?;
        joined.save(out.join(format!("group{round}.png")))?;
        for i in 0..4 {
            cut += 1;
            let solo = draw(&mut game, &mut history, &mut scene, ids, 1 << i, cut)?;
            let mut wrong = 0;
            let mut changed = 0;
            for y in 0..size[1] {
                for x in (i * 280)..((i + 1) * 280) {
                    let p = (x, y);
                    wrong += u64::from(joined[p] != solo[p]);
                    changed += u64::from(previous.as_ref().is_some_and(|im| im[p] != joined[p]));
                }
            }
            results.push((round, i, ids[i as usize], wrong, changed));
            solo.save(out.join(format!("single{round}-{i}.png")))?;
        }
        previous = Some(joined);
        if round == 0 {
            let h = game.graph.handle("a0").unwrap();
            ensure!(game.graph.despawn(h));
            cut += 1;
            let hidden = draw(&mut game, &mut history, &mut scene, ids, 15, cut)?;
            hidden.save(out.join("absent.png"))?;
            let original = previous.as_ref().unwrap();
            ensure!(
                hidden
                    .enumerate_pixels()
                    .any(|(x, y, p)| x < 280 && p != &original[(x, y)])
            );
            ensure!(
                hidden
                    .enumerate_pixels()
                    .all(|(x, y, p)| x < 280 || p == &original[(x, y)])
            );
            game.graph
                .spawn_at(
                    "a0",
                    "actor",
                    world_viewer::world::Transform {
                        position: Vec3::X * (1.5 * 1.85),
                        ..Default::default()
                    },
                )
                .map_err(anyhow::Error::msg)?;
        }
        ids.swap(0, 1);
        cut += 1;
    }
    fs::write(out.join("rendering.trace"), serde_json::to_vec(&results)?)?;
    Ok(())
}
