//! What a crowd of dressed, animated heroes costs in a real place.
//!
//! crowd PLACE.plan.json --travel REF=.. EYE_X,Y,Z,YAW,PITCH BODY.glb "PART.glb PART.glb;PART.glb .." COUNTS OUT_DIR
//!
//! Every hero has a mesh and a pose of its own, as heroes in different clothes
//! do in a game. Outfits are separated by `;` and taken in turn. GW_CROWD picks
//! a variation: `still` poses nobody again, `bare` leaves the clothes off,
//! `onemat` draws each hero with one untextured material, `noshadow` keeps heroes out of the sun map.
//! GW_CROWD_SHARE=1 lets heroes in the same outfit share one model.
//! GW_CROWD_DISTANCE moves the first row away from the eye (3 m).
use anyhow::{Context, Result};
use glam::{Quat, Vec3};
use gw_assets::skin::Skin;
use std::time::Instant;
use world_viewer::{desktop::{Quality, level::{self, Guests, LevelStage}}, landscape::{Animator, Batch, PreparedSkin, Sight}, renderer::Renderer};

/// One surface for all clothes, as the game does it: fabric, grain and finish
/// from the folder in GW_CROWD_CLOTH.
fn cloth(skin: &mut Skin, from: u32, runs: usize) -> Result<()> {
    let Some(dir) = std::env::var_os("GW_CROWD_CLOTH") else { return Ok(()) };
    let first = skin.textures.len() as u32;
    for name in ["fabric.png", "grain.png", "finish.png"] {
        let bytes = std::fs::read(std::path::Path::new(&dir).join(name))?;
        skin.textures.push(gw_assets::Texture { bytes: bytes.into(), wrap: Default::default() });
    }
    let id = skin.materials.len() as u32;
    skin.materials.push(gw_assets::Material { base: Some(first), normal: Some(first + 1),
        rough: Some(first + 2), occlusion: Some(first + 2), ..Default::default() });
    skin.sections.truncate(runs);
    if let Some((range, _)) = skin.sections.last_mut() { range.end = from; }
    skin.sections.push((from..skin.indices.len() as u32, Some(id)));
    Ok(())
}

/// What this program holds, in MB: its own memory, then the graphics card's
/// (as the Linux driver counts it; on an integrated card both are one).
fn memory() -> [f64; 2] {
    let own = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines()
        .find_map(|l| l.strip_prefix("RssAnon:")?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.);
    let mut clients = std::collections::BTreeMap::new();
    for file in std::fs::read_dir("/proc/self/fdinfo").into_iter().flatten().flatten() {
        let text = std::fs::read_to_string(file.path()).unwrap_or_default();
        let Some(id) = text.lines().find_map(|l| l.strip_prefix("drm-client-id:")) else { continue };
        let kb: f64 = text.lines().filter(|l| l.starts_with("drm-memory-vram:") || l.starts_with("drm-memory-gtt:"))
            .filter_map(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()).sum();
        clients.insert(id.trim().to_owned(), kb);
    }
    [own / 1024., clients.values().sum::<f64>() / 1024.]
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    level::travel_args(&mut args)?;
    let [plan, eye, body, outfits, counts, out] = &args[..] else { anyhow::bail!("see the top of crowd.rs") };
    let how = std::env::var("GW_CROWD").unwrap_or_default();
    let has = |s: &str| how.split(',').any(|h| h == s);
    let first: f32 = std::env::var("GW_CROWD_DISTANCE").ok().and_then(|s| s.parse().ok()).unwrap_or(3.);
    let v: Vec<f32> = eye.split(',').map(|x| x.parse()).collect::<Result<_, _>>()?;
    let (eye, yaw) = (Vec3::new(v[0], v[1], v[2]), v[3].to_radians());
    let forward = level::forward(yaw, v[4].to_radians());

    let place = level::read(plan.as_ref())?;
    let mut r = Renderer::headless()?;
    r.resize_frame(1728, 1080);
    r.enable_capture_timing();
    // As the game does.
    r.set_skin_culling(true);
    let mut stage = LevelStage::new(&mut r, &place.level, Quality::High)?;
    stage.set_models(&r, &place.models)?;
    stage.set_surfaces(&r, &place.surfaces);
    stage.set_lighting(&place.lighting);
    stage.set_shadows(false);
    let ground = place.level.terrain.clone().context("this plan has no terrain")?;

    let bytes = std::fs::read(body)?;
    let outfits = outfits.split(';').map(|parts| -> Result<Skin> {
        let mut skin = Skin::default();
        skin.append(&bytes, |_, c| c).map_err(anyhow::Error::msg)?;
        let (from, runs) = (skin.indices.len() as u32, skin.sections.len());
        if !has("bare") {
            for part in parts.split_whitespace() {
                skin.append(&std::fs::read(part)?, |_, c| c).map_err(anyhow::Error::msg).context(part.to_owned())?;
            }
            cloth(&mut skin, from, runs)?;
        }
        skin.settle();
        if has("onemat") {
            skin.sections.clear();
            skin.materials.clear();
            skin.textures.clear();
        }
        Ok(skin)
    }).collect::<Result<Vec<_>>>()?;
    for (i, s) in outfits.iter().enumerate() {
        println!("outfit {i}: {} triangles, {} vertices, {} sections, {} joints", s.indices.len() / 3, s.vertices.len(), s.sections.len(), s.joint_names().len());
    }
    let ahead = Vec3::new(forward.x, 0., forward.z).normalize();
    let right = Vec3::new(-ahead.z, 0., ahead.x);
    for count in counts.split(',').map(|n| n.parse::<usize>()) {
        let count = count?;
        let mut animators = vec![];
        let mut models: Vec<Batch> = vec![];
        let mut shared = vec![];
        r.device().poll(wgpu::Maintain::Wait);
        let before = memory();
        // GW_FIGURE_VERSIONS=0 draws every hero in full.
        let cols = if count <= 1 { 1 } else { ((count as f32).sqrt()).ceil() as usize };
        let started = Instant::now();
        let (mut longest, mut blocked, mut sent, mut steps) = (0_f64, 0_f64, 0_f64, 0);
        let small = r.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("small writes"), size: 1024, usage: wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        for i in 0..count {
            let skin = &outfits[i % outfits.len()];
            // GW_CROWD_STEPS=1 loads each hero over several frames, as a game does.
            // GW_CROWD_SHARE=1: heroes in the same outfit share one model, as in a game.
            let (animator, mut batch) = if std::env::var_os("GW_CROWD_SHARE").is_some() {
                if shared.len() < outfits.len().min(i + 1) { shared.push(PreparedSkin::for_tier(skin.clone(), world_viewer::renderer::Tier::Full).upload(&r)?); }
                let (_, animator, batch) = shared[i % outfits.len()].instance(&r);
                (animator, batch)
            } else if std::env::var_os("GW_CROWD_STEPS").is_some() {
                let mut up = PreparedSkin::for_tier(skin.clone(), world_viewer::renderer::Tier::Full).in_steps()?;
                let model = loop {
                    let t = Instant::now();
                    let model = up.step(&r)?;
                    let ms = t.elapsed().as_secs_f64() * 1000.;
                    longest = longest.max(ms);
                    if ms > 2. { println!("hero {i} step {steps}: {ms:.1} ms{}", if model.is_some() { ", the last" } else { "" }); }
                    sent += ms;
                    steps += 1;
                    if let Some(model) = model { break model; }
                    // A frame ends with a submit, which gives back what was sent through.
                    r.queue().submit([]);
                    r.device().poll(wgpu::Maintain::Wait);
                    // A small write, as every frame makes many: does it have to wait?
                    let until = Instant::now();
                    while until.elapsed().as_millis() < 16 {
                        let t = Instant::now();
                        r.queue().write_buffer(&small, 0, &[0; 1024]);
                        blocked = blocked.max(t.elapsed().as_secs_f64() * 1000.);
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                };
                let (_, animator, batch) = model.instance(&r);
                (animator, batch)
            } else {
                let (animator, batch) = Animator::smooth(&r, skin);
                (animator, batch.paint_skin(&r, skin)?)
            };
            let (row, col) = (i / cols, i % cols);
            let mut at = eye + ahead * (first + row as f32 * 1.6) + right * ((col as f32 - (cols - 1) as f32 / 2.) * 1.1);
            at.y = level::foot_height(&ground.ground, glam::Vec2::new(at.x, at.z)).unwrap_or(eye.y - 1.7);
            batch.place(&r, &[[at.x, at.y, at.z, 1., (i % 7) as f32 * 0.4 - yaw]]);
            if has("noshadow") { batch.casts_sun_shadow = false; }
            animators.push((animator, skin));
            models.push(batch);
        }
        let built = started.elapsed().as_secs_f64() * 1000.;
        if steps > 0 {
            println!("loaded in {:.1} frames a hero, {:.1} ms a hero in all, longest {longest:.1} ms, a small write in between waited up to {blocked:.1} ms", steps as f64 / count as f64, sent / count as f64);
        }
        // Simpler versions arrive from their own thread, a few each frame.
        let waiting = Instant::now();
        let (mut worst, mut waited) = (0_f64, 0_f64);
        while !has("nowait") && models.iter().any(|m| m.stand_ins() == 0) && waiting.elapsed().as_secs() < 20 {
            let t = Instant::now();
            for (a, skin) in &animators { a.update(&r, &skin.matrices(|_| Quat::IDENTITY)); }
            // This thread's own time, then with the wait for the graphics card.
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.);
            r.device().poll(wgpu::Maintain::Wait);
            waited = waited.max(t.elapsed().as_secs_f64() * 1000.);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        println!("versions on {} of {count} after {:.0} ms, longest step {worst:.1} ms, {waited:.1} ms with the wait for the graphics card",
            models.iter().filter(|m| m.stand_ins() > 0).count(), waiting.elapsed().as_secs_f64() * 1000.);
        let (mut frame, mut pose, mut gpu) = (vec![], vec![], vec![]);
        for f in 0..46 {
            let t = f as f32 / 30.;
            let start = Instant::now();
            if f == 0 || !has("still") {
                Animator::batch(&r, || for (i, (a, skin)) in animators.iter().enumerate() {
                    let swing = (t * 6. + i as f32).sin() * 0.45;
                    let m = skin.matrices(|joint| match joint {
                        "thigh_l" | "upperarm_r" => Quat::from_rotation_x(swing),
                        "thigh_r" | "upperarm_l" => Quat::from_rotation_x(-swing),
                        _ => Quat::IDENTITY,
                    });
                    a.update(&r, &m);
                });
            }
            let posed = start.elapsed().as_secs_f64() * 1000.;
            stage.draw_with(&r, None, Sight { eye, forward }, 1. / 30.,
                Guests { models: &mut models, lights: &[], focus: eye - Vec3::Y * 1.7 }, |_| {});
            r.device().poll(wgpu::Maintain::Wait);
            let total = start.elapsed().as_secs_f64() * 1000.;
            let sample = r.finish_capture();
            if f >= 8 { frame.push(total); pose.push(posed); gpu.extend(sample); }
        }
        let after = memory();
        println!("{count:4} heroes: {:.1} MB of memory and {:.1} MB of graphics memory each", (after[0] - before[0]) / count as f64, (after[1] - before[1]) / count as f64);
        let median = |mut v: Vec<f64>| { v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(f64::NAN) };
        println!("{how:>9} {count:4} heroes: frame {:6.1} ms  pose cpu {:5.2}  built in {built:.0} ms  gpu {}", median(frame), median(pose),
            serde_json::to_string(gpu.get(gpu.len() / 2).context("no gpu sample")?)?);
        r.readback()?.save(format!("{out}/crowd-{}-{count}.png", if how.is_empty() { "full" } else { &how }))?;
    }
    Ok(())
}
