//! How calm the cut-out hair of a head is, and what it costs.
//!
//! heads PLACE.plan.json --travel REF=.. EYE_X,Y,Z,YAW,PITCH FOLDER NAME OUT_DIR
//!
//! FOLDER holds NAME.glb with sheets beside it: `hair*.dds`, `NAME-skin*.dds`
//! and `NAME-eye.dds`. For each distance the head is drawn, turned a quarter of
//! a degree and drawn again; the pixels that jump by more than a quarter of the
//! range are counted. Then twenty heads fill the picture for the time.
//! GW_EDGES picks how edges are smoothed.
use anyhow::{Context, Result};
use glam::{Quat, Vec3};
use gw_assets::{Material, Texture, skin::Skin};
use world_viewer::{desktop::{Quality, level::{self, Guests, LevelStage}}, landscape::{Animator, Batch, Sight}, renderer::Renderer};

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    level::travel_args(&mut args)?;
    let [plan, eye, folder, name, out] = &args[..] else { anyhow::bail!("see the top of heads.rs") };
    let v: Vec<f32> = eye.split(',').map(|x| x.parse()).collect::<Result<_, _>>()?;
    let (feet, yaw) = (Vec3::new(v[0], v[1], v[2]), v[3].to_radians());
    let ahead = level::forward(yaw, 0.);
    let right = Vec3::new(-ahead.z, 0., ahead.x);
    // GW_EDGES picks off, filter or samples.
    let label = std::env::var("GW_EDGES").unwrap_or("off".into());

    let folder = std::path::Path::new(folder);
    let mut skin = Skin::default();
    skin.append(&std::fs::read(folder.join(format!("{name}.glb")))?, |_, c| c).map_err(anyhow::Error::msg)?;
    let mut sheet = |file: String| -> Result<Option<u32>> {
        let path = folder.join(&file);
        if !path.exists() { return Ok(None); }
        skin.textures.push(Texture { bytes: std::fs::read(path)?.into(), wrap: Default::default() });
        Ok(Some(skin.textures.len() as u32 - 1))
    };
    let mut set = |stem: &str| -> Result<[Option<u32>; 3]> {
        Ok([sheet(format!("{stem}.dds"))?, sheet(format!("{stem}-normal.dds"))?, sheet(format!("{stem}-surface.dds"))?])
    };
    let (hair, face, ball) = (set("hair")?, set(&format!("{name}-skin"))?, set(&format!("{name}-eye"))?);
    // The loader leaves out materials without pictures in the file, so they come
    // from its description: one section for each primitive, in order.
    let bytes = std::fs::read(folder.join(format!("{name}.glb")))?;
    let length = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
    let file: serde_json::Value = serde_json::from_slice(&bytes[20..20 + length])?;
    skin.materials = file["materials"].as_array().context("no materials")?.iter().map(|m| {
        let named = m["name"].as_str().unwrap_or_default();
        let [base, normal, rough] = if named.ends_with("_eye") { ball }
            else if named.ends_with("_skin") { face }
            else if named.contains("_hair") { hair } else { [None; 3] };
        let mode = m["alphaMode"].as_str().unwrap_or("OPAQUE");
        println!("{named}: {mode}, picture {}", base.is_some());
        Material { base, normal, rough, occlusion: rough, blend: mode == "BLEND",
            cutoff: (mode == "MASK").then(|| m["alphaCutoff"].as_f64().unwrap_or(0.5) as f32), ..Default::default() }
    }).collect();
    let mut from = 0;
    skin.sections = file["meshes"][0]["primitives"].as_array().context("no primitives")?.iter().map(|p| {
        let to = from + file["accessors"][p["indices"].as_u64().unwrap() as usize]["count"].as_u64().unwrap() as u32;
        let run = (from..to, p["material"].as_u64().map(|m| m as u32));
        from = to;
        run
    }).collect();
    anyhow::ensure!(from as usize == skin.indices.len(), "sections and triangles differ");
    skin.settle();

    let place = level::read(plan.as_ref())?;
    let mut r = Renderer::headless()?;
    r.resize_frame(1728, 1080);
    r.enable_capture_timing();
    r.set_skin_culling(true);
    let mut stage = LevelStage::new(&mut r, &place.level, Quality::High)?;
    stage.set_models(&r, &place.models)?;
    stage.set_surfaces(&r, &place.surfaces);
    stage.set_lighting(&place.lighting);
    stage.set_shadows(false);
    let ground = place.level.terrain.clone().context("this plan has no terrain")?;
    let height = |p: Vec3| level::foot_height(&ground.ground, glam::Vec2::new(p.x, p.z)).unwrap_or(feet.y);
    let eye = Vec3::new(feet.x, height(feet) + 1.56, feet.z);
    let pose = skin.matrices(|_| Quat::IDENTITY);
    let mut draw = |r: &mut Renderer, stage: &mut LevelStage, models: &mut Vec<Batch>| {
        stage.draw_with(r, None, Sight { eye, forward: ahead }, 1. / 60.,
            Guests { models, lights: &[], focus: feet }, |_| {});
        r.device().poll(wgpu::Maintain::Wait);
        r.finish_capture()
    };
    let facing = ahead.x.atan2(-ahead.z) + 0.45;
    for distance in [1., 2., 4., 8.] {
        let (animator, batch) = Animator::smooth(&r, &skin);
        let mut models = vec![batch.paint_skin(&r, &skin)?];
        animator.update(&r, &pose);
        let mut at = eye + ahead * distance;
        at.y = eye.y - 1.56;
        let mut shots = vec![];
        for turn in [0., 0.25_f32] {
            models[0].place(&r, &[[at.x, at.y, at.z, 1., facing + turn.to_radians()]]);
            for _ in 0..4 { draw(&mut r, &mut stage, &mut models); }
            shots.push(r.readback()?);
        }
        let jumps = shots[0].pixels().zip(shots[1].pixels())
            .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 64)).count();
        println!("{label} {distance} m: {jumps} pixels jump when the head turns a quarter of a degree");
        let half = (420. / distance.max(1.)) as u32 + 40;
        let (cx, cy) = (1728 / 2, 1080 / 2);
        image::imageops::crop_imm(&shots[0], cx - half, cy - half, half * 2, half * 2).to_image()
            .save(format!("{out}/{name}-{label}-{distance}m.png"))?;
    }
    let mut animators = vec![];
    let mut models = vec![];
    for i in 0..20 {
        let (animator, batch) = Animator::smooth(&r, &skin);
        let mut batch = batch.paint_skin(&r, &skin)?;
        let at = eye + ahead * 1.4 + right * ((i % 5) as f32 - 2.) * 0.4 + ahead * (i / 5) as f32 * 0.35;
        batch.place(&r, &[[at.x, eye.y - 1.56 + ((i / 5) as f32 - 1.5) * 0.3, at.z, 1., facing]]);
        animator.update(&r, &pose);
        animators.push(animator);
        models.push(batch);
    }
    for (what, count) in [("the place alone", 0), ("twenty heads", 20)] {
        let mut shown: Vec<Batch> = models.drain(..count.min(models.len())).collect();
        let mut gpu = vec![];
        for f in 0..60 {
            if let Some(s) = draw(&mut r, &mut stage, &mut shown) && f >= 12 { gpu.push(serde_json::to_value(s)?); }
        }
        let mut keys: Vec<String> = gpu.first().and_then(|g| g.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
        keys.sort();
        let line: Vec<String> = keys.iter().filter_map(|k| {
            let mut v: Vec<f64> = gpu.iter().filter_map(|g| g[k].as_f64()).collect();
            v.sort_by(f64::total_cmp);
            (!v.is_empty()).then(|| format!("{k} {:.2}", v[v.len() / 2]))
        }).collect();
        println!("{label} {what}: {}", line.join(", "));
        if count == 0 { r.readback()?.save(format!("{out}/place-{label}.png"))?; }
    }
    r.readback()?.save(format!("{out}/{name}-{label}-twenty.png"))?;
    Ok(())
}
