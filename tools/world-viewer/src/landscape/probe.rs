//! Measure fixed views, isolated workloads and a repeatable camera orbit.
use super::*;
use serde_json::{Value, json};
use std::time::Instant;
/// Timings and geometry counts from one `Landscape::draw_sampled` frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub reuse_shadow: bool,
    pub flat_models: bool,
    pub paint: f64,
    pub atlas: f64,
    pub vertices: usize,
    pub glyphs: usize,
    pub terrain_triangles: u32,
    pub visible_triangles: u64,
    pub shadow_triangles: u64,
    /// Actual submitted ground work in the near and two progressively farther sun maps.
    pub ground_shadow_triangles: [u32; 3],
    pub ground_shadow_draws: [u32; 3],
    /// Model instances drawn by the walk camera after frustum and pixel-size culling.
    pub visible_instances: usize,
    /// Model draw commands in the camera colour pass.
    pub model_colour_draws: usize,
    /// In-frustum model instances skipped because they cover fewer than `cull_below_pixels` pixels.
    pub skipped_instances: usize,
    /// Camera instances outside the frustum rejected by group bounds.
    pub group_rejected: usize,
    /// Visible model instances drawn with a stand-in mesh in the walk camera pass.
    pub stand_in_instances: usize,
    /// Caster instances drawn across the sun shadow maps.
    pub sun_instances: usize,
    /// In-frustum sun casters skipped because they are smaller than `cull_below_pixels` shadow texels.
    pub skipped_sun_instances: usize,
    /// Sun caster instances drawn with a stand-in mesh across the sun shadow maps.
    pub sun_stand_in_instances: usize,
}
fn stats(mut v: Vec<f64>) -> Value {
    v.sort_by(f64::total_cmp);
    json!({"median":v[v.len()/2],"p95":v[(95*v.len()).div_ceil(100)-1]})
}
const ORBIT_FRAMES: usize = 240;
fn orbit(player: Vec3, sight: Sight, step: usize) -> Sight {
    let angle = std::f32::consts::TAU * step as f32 / ORBIT_FRAMES as f32;
    let turn = Mat4::from_rotation_y(angle);
    Sight {
        eye: player + turn.transform_vector3(sight.eye - player),
        forward: turn.transform_vector3(sight.forward),
    }
}
#[test]
fn orbit_keeps_distance_and_returns_to_start() {
    let player = Vec3::new(100., 6., -31.);
    let s = Sight::shoulder(player, 0.6, -0.3, 7.);
    let half = orbit(player, s, ORBIT_FRAMES / 2);
    assert!((half.eye.distance(player) - s.eye.distance(player)).abs() < 1e-4);
    assert!(half.forward.dot(s.forward) < 0.);
    let end = orbit(player, s, ORBIT_FRAMES);
    assert!(end.eye.distance(s.eye) < 1e-4 && end.forward.distance(s.forward) < 1e-5);
}
impl Landscape {
    /// Offscreen wall times. Drains the queue each frame, excluding game updates and presentation.
    pub fn probe(
        &mut self,
        r: &mut Renderer,
        player: Vec3,
        camera: Camera<'_>,
        sizes: &[(u32, u32)],
        paint: impl Fn(&mut crate::overlay::Overlay),
    ) -> Value {
        let original = r.extent();
        let mut runs = vec![];
        let mut variants = vec!["full", "no_hud"];
        if matches!(camera, Camera::Walk { .. }) {
            variants.extend(["frozen_shadow", "flat_models", "no_models", "orbit"]);
        }
        variants.push("repeat");
        const N: usize = 21;
        for &(width, height) in sizes {
            self.resize(r, width, height);
            for &variant in &variants {
                let cam = match camera {
                    Camera::Walk { sight, .. } if variant == "no_models" => {
                        Camera::Walk { sight, models: &[] }
                    }
                    _ => camera,
                };
                let mut triangles = 0u64;
                if let Camera::Walk { models, .. } = cam {
                    for m in models {
                        triangles += u64::from(m.triangles()) * m.instances.len() as u64;
                    }
                }
                let mut rows = vec![];
                let mut s = Sample::default();
                let count = if variant == "orbit" { ORBIT_FRAMES } else { N };
                let mut worst = (0., 0, 0, 0);
                let mut baseline = (0, 0);
                for i in 0..count + 3 {
                    if i == 3 {
                        baseline = self.streams.borrow().totals();
                    }
                    let step = (i + count - 3) % count;
                    let cam = match cam {
                        Camera::Walk { sight, models } if variant == "orbit" => Camera::Walk {
                            sight: orbit(player, sight, step),
                            models,
                        },
                        _ => cam,
                    };
                    // First warm-up fills the map for this resolution. Only
                    // skip the pass while every shadow input remains fixed.
                    s.reuse_shadow = variant == "frozen_shadow" && i > 0;
                    s.flat_models = variant == "flat_models";
                    let start = Instant::now();
                    self.draw_inner(
                        r,
                        None,
                        player,
                        cam,
                        |ui| {
                            if variant != "no_hud" {
                                paint(ui)
                            }
                        },
                        Some(&mut s),
                    );
                    let submit = start.elapsed().as_secs_f64() * 1000.;
                    r.device().poll(w::Maintain::Wait);
                    let total = start.elapsed().as_secs_f64() * 1000.;
                    if i >= 3 {
                        if total > worst.0 {
                            worst = (total, step, s.terrain_triangles, s.visible_triangles);
                        }
                        rows.push([
                            total,
                            s.paint,
                            s.atlas,
                            submit - s.paint - s.atlas,
                            total - submit,
                        ]);
                    }
                }
                let metric = |k: usize| stats(rows.iter().map(|row| row[k]).collect());
                let totals = self.streams.borrow().totals();
                runs.push(json!({
                    "stream_allocations":totals.0-baseline.0,"stream_bytes_written":totals.1-baseline.1,
                    "width":width, "height":height, "variant":variant, "samples":count,
                    "slowest":{"ms":worst.0,"index":worst.1,"terrain_triangles":worst.2,"model_triangles":worst.3},
                    "terrain_triangles":self.count/3, "visible_terrain_triangles":s.terrain_triangles,
                    "model_triangles":triangles, "visible_model_triangles":s.visible_triangles,
                    "group_rejected":s.group_rejected,"visible_instances":s.visible_instances, "skipped_instances":s.skipped_instances,
                    "stand_in_instances":s.stand_in_instances,
                    "sun_instances":s.sun_instances, "skipped_sun_instances":s.skipped_sun_instances,
                    "sun_stand_in_instances":s.sun_stand_in_instances,
                    "shadow_triangles":s.shadow_triangles,"hud_vertices":s.vertices,"glyphs":s.glyphs,
                    "ms":{"frame":metric(0),"paint":metric(1),"glyph_atlas":metric(2),
                          "prepare_and_submit":metric(3),"queue_wait":metric(4)}
                }));
            }
        }
        self.resize(r, original.width, original.height);
        json!({"version":2,"depth_prepass":self.full.as_ref().is_some_and(|f| f.prepass.is_some()),"samples_per_pixel":if self.msaa.borrow().enabled(){4}else{1},"adapter":r.info.name,"backend":format!("{:?}",r.info.backend),"samples":N,"warmup":3,"runs":runs})
    }
}
#[test]
fn tail_latency() {
    let s = stats((1..=21).map(f64::from).rev().collect());
    assert_eq!(s["median"], 11.0);
    assert_eq!(s["p95"], 20.0);
}

/// Reproduce the post-load resize failure and compare a fixed camera with
/// 144 instanced turned columns. Timings are diagnostic, not pass thresholds.
#[test]
#[ignore = "synchronized GPU benchmark and readback"]
fn live_budget_and_water_targets() -> anyhow::Result<()> {
    use crate::desktop::{
        architecture::{Ground, Mesh},
        maps,
    };
    use crate::renderer::{FrameKind, PlanarResolution::*};
    let mut r = Renderer::headless()?;
    r.enable_post(Default::default());
    let maps = maps()?;
    let tiles = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
    let floor = Ground::Stone.floor(100., -0.3, [0.6; 3]);
    let eye = Vec3::new(0., 3., 12.);
    let focus = Vec3::new(0., 1., 0.);
    let rig = Rig::perspective(eye, focus, 1.)?;
    let mut mesh = Mesh::default();
    let profile: Vec<_> = (0..=20)
        .map(|i| (0.35 + (i as f32).cos() * 0.06, i as f32 * 0.14))
        .collect();
    mesh.turn(Vec3::ZERO, 96, &profile, [0.9, 0.3, 0.1]);
    let count = mesh.0.len();
    let mut model = gw_assets::rigid::Painted {
        mesh: mesh.0.clone(),
        uv: vec![[0.; 2]; count],
        sections: vec![(0..count as u32, Some(0))],
        materials: vec![Default::default()],
        ..Default::default()
    };
    let mut batch = mesh.batch(&r);
    let places: Vec<_> = (0..144)
        .map(|i| {
            [
                (i % 18) as f32 - 8.5,
                0.,
                2. - (i / 18) as f32 * 1.3,
                1.,
                0.,
            ]
        })
        .collect();
    batch.place(&r, &places);
    let mut painted = vec![];
    for smooth in [false, true] {
        if smooth {
            model.normals = model
                .mesh
                .iter()
                .map(|v| Vec3::new(v[0], 0., v[2]).normalize().to_array())
                .collect();
        }
        let mut lod = Batch::painted_auto_lod(&r, &model, 16, 1000.)?;
        lod.scenery = true;
        lod.place(&r, &places);
        painted.push(lod);
    }
    eprintln!("{} {:?}", r.info.name, r.info.backend);
    for multi in [false, true] {
        r.resize_frame(1280, 800);
        let mut stage =
            Landscape::try_configured(&r, &floor, &[0, 1, 2, 0, 2, 3], &tiles, multi, !multi)
                .map_err(anyhow::Error::msg)?;
        stage.lens = Some(crate::lens::Lens {
            water: Some(crate::lens::Water {
                planar: true,
                ..Default::default()
            }),
            temporal: 0.2,
            ..Default::default()
        });
        stage.shadow_softness = 2.5;
        stage
            .lights
            .push(crate::lights::Light::point(eye, 20., Vec3::ONE));
        let mut pictures = vec![];
        for (mode, simple, casts, w, h) in [
            (Full, false, true, 1280, 800),
            (Half, false, true, 1088, 680),
            (Full, false, true, 1089, 681),
            (Half, false, true, 1089, 681),
            (Half, false, true, 1280, 800),
            (Disabled, false, true, 1280, 800),
            (Disabled, true, true, 1280, 800),
            (Disabled, true, false, 1280, 800),
        ] {
            batch.scenery = simple;
            batch.casts_sun_shadow = casts;
            r.resize_frame(w, h);
            r.set_planar_resolution(mode);
            let mut times = vec![];
            let mut sample = Sample::default();
            let iterations = if multi || w != 1280 { 1 } else { 40 };
            for _ in 0..iterations {
                let start = Instant::now();
                stage.draw_sampled(
                    &r,
                    None,
                    focus,
                    rig.camera(std::slice::from_ref(&batch)),
                    &mut sample,
                    |_| {},
                );
                r.device().poll(w::Maintain::Wait);
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
            let image = r.readback()?;
            assert_eq!(image.dimensions(), (w, h));
            assert!(image.pixels().any(|p| p.0[0].saturating_sub(p.0[2]) > 20));
            if w == 1280 && !simple {
                // Eliminate history and projection jitter from the pixel comparison.
                stage.lens.as_mut().unwrap().temporal = 0.;
                stage.draw(
                    &r,
                    None,
                    focus,
                    rig.camera(std::slice::from_ref(&batch)),
                    |_| {},
                );
                let still = r.readback()?;
                if !multi && let Some(folder) = std::env::var_os("GW_BUDGET_FRAMES") {
                    still.save(std::path::Path::new(&folder).join(format!("{mode:?}.png")))?;
                }
                pictures.push(still);
                stage.lens.as_mut().unwrap().temporal = 0.2;
            }
            assert!(sample.visible_instances > 0);
            assert_eq!(sample.sun_instances > 0, casts);
            if iterations > 1 {
                eprintln!(
                    "{mode:?} scenery={simple} casts={casts} visible={} shadow={} ms {}",
                    sample.visible_triangles,
                    sample.shadow_triangles,
                    stats(times[4..].to_vec())
                );
            }
        }
        let difference = |a: usize, b: usize| {
            pictures[a]
                .iter()
                .zip(pictures[b].iter())
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum::<u64>()
        };
        assert!(difference(0, 2) > 10_000, "missing reflection");
        assert!(
            difference(0, 1) < difference(0, 2),
            "half view should resemble full water more than the fallback"
        );
        stage.fixed_shadow_filter = true;
        for model in &painted {
            let mut sample = Sample::default();
            stage.draw_sampled(
                &r,
                None,
                focus,
                rig.camera(std::slice::from_ref(model)),
                &mut sample,
                |_| {},
            );
            assert!(sample.stand_in_instances > 0);
            assert!(sample.visible_triangles < count as u64 / 3 * sample.visible_instances as u64);
            assert!(
                r.readback()?
                    .pixels()
                    .any(|p| p.0[0].saturating_sub(p.0[2]) > 20)
            );
        }
        stage.fixed_shadow_filter = false;
        batch.scenery = false;
        batch.casts_sun_shadow = true;
        r.set_planar_resolution(Full);
        r.set_frame_kind(FrameKind::Live);
        r.set_target_fps(Some(30));
        for (tier, width) in [1280, 1088, 896, 768, 640].into_iter().enumerate() {
            for _ in 0..18 {
                r.adapt_frame_time(0.05);
            }
            assert_eq!(r.quality_tier(), tier + 1);
            assert_eq!(r.extent().width, width);
            stage.draw(
                &r,
                None,
                focus,
                rig.camera(std::slice::from_ref(&batch)),
                |_| {},
            );
            let frame = r.readback()?;
            assert_eq!(frame.dimensions(), (width, width * 5 / 8));
            if !multi && let Some(folder) = std::env::var_os("GW_BUDGET_FRAMES") {
                frame.save(std::path::Path::new(&folder).join(format!("tier{}.png", tier + 1)))?;
            }
        }
        assert_eq!(r.extent().width, 640);
        assert_eq!(r.planar_resolution(), Disabled);
        stage.draw(
            &r,
            None,
            focus,
            rig.camera(std::slice::from_ref(&batch)),
            |_| {},
        );
        assert_eq!(r.readback()?.dimensions(), (640, 400));
        for kind in [
            FrameKind::Benchmark,
            FrameKind::Check,
            FrameKind::Record,
            FrameKind::Smoke,
            FrameKind::Trace,
        ] {
            r.set_frame_kind(kind);
            r.set_target_fps(Some(30));
            for _ in 0..120 {
                r.adapt_frame_time(0.05);
            }
            assert_eq!(r.extent().width, 1280);
            assert_eq!(r.planar_resolution(), Full);
        }
        assert!(stage.lens.unwrap().water.unwrap().planar);
        assert_eq!(stage.shadow_softness, 2.5);
    }
    Ok(())
}

#[test]
#[ignore = "headless GPU and stock ground textures"]
fn empty_ground_first_draw_replacement_and_picking() -> anyhow::Result<()> {
    use crate::desktop::architecture::{Ground, Mesh};
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let maps = crate::desktop::maps()?;
    let layers = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
    let rig = Rig::perspective(Vec3::new(0., 2., 5.), Vec3::ZERO, 0.625)?;
    assert!(Landscape::try_configured(&r, &[], &[0; 3], &layers, true, true).is_err());
    for hdr in [false, true] {
        if hdr {
            r.enable_post(Default::default());
        }
        let mut stage = Landscape::try_configured(&r, &[], &[], &layers, true, true)
            .map_err(anyhow::Error::msg)?;
        stage.terrain_shadows = true;
        stage.shadow_reach = 100.;
        if hdr {
            stage.lens = Some(Default::default());
        }
        let mut sample = Sample {
            terrain_triangles: 123,
            ..Default::default()
        };
        stage.draw_sampled(&r, None, Vec3::ZERO, rig.camera(&[]), &mut sample, |_| {});
        assert_eq!(r.readback()?.dimensions(), (320, 200));
        assert_eq!((sample.terrain_triangles, sample.shadow_triangles), (0, 0));
        assert!(matches!(
            stage.inspect_pixel(&r, &[], [160, 100])?,
            PixelHit::Sky
        ));

        let floor = Ground::Grass.floor(15., -0.8, [1.; 3]);
        stage.replace(&r, &floor, &[0, 1, 2, 0, 2, 3]);
        stage.draw_sampled(&r, None, Vec3::ZERO, rig.camera(&[]), &mut sample, |_| {});
        assert_eq!(sample.terrain_triangles, 2);
        assert!(matches!(
            stage.inspect_pixel(&r, &[], [160, 100])?,
            PixelHit::Ground { .. }
        ));

        stage.replace(&r, &[], &[]);
        let mut mesh = Mesh::default();
        mesh.block(Vec3::ZERO, Vec3::ONE, [1., 0., 0.]);
        let models = [mesh.batch(&r)];
        stage.draw_sampled(
            &r,
            None,
            Vec3::ZERO,
            rig.camera(&models),
            &mut sample,
            |_| {},
        );
        assert_eq!(sample.terrain_triangles, 0);
        assert!(sample.visible_triangles > 0 && sample.shadow_triangles > 0);
        assert!(matches!(
            stage.inspect_pixel(&r, &models, [160, 100])?,
            PixelHit::Model { .. }
        ));
        assert_eq!(r.readback()?.dimensions(), (320, 200));
    }
    Ok(())
}

#[test]
#[ignore = "GPU readback, cache reuse, culling equivalence and memory reclamation"]
fn gameplay_renderer() -> anyhow::Result<()> {
    use crate::desktop::architecture::Mesh;
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let maps = crate::desktop::maps()?;
    let layers = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
    let rig = Rig::perspective(Vec3::new(0., 2., 8.), Vec3::ZERO, 0.8)?;
    let mut mesh = Mesh::default();
    mesh.block(Vec3::ZERO, Vec3::ONE, [0.9, 0.4, 0.2]);
    let mut model = mesh.batch(&r);
    let mut instances = vec![[1000., 0., 0., 1., 0.]; 64 * 1024];
    instances.extend([
        [-2., 0., 0., 1., 0.],
        [0., 0., 0., 1., 0.],
        [2., 0., 0., 1., 0.],
    ]);
    model.place(&r, &instances);
    let mut upload = Stream::default();
    let visible = VisibleBatches::near(
        &r,
        std::slice::from_ref(&model),
        Vec3::ZERO,
        5.,
        &mut upload,
    );
    assert_eq!(visible.placements.len(), 3);
    assert_eq!(visible.group_rejected, 65536);
    let render = |models: &[Batch], msaa, depth| {
        let stage = Landscape::try_configured(&r, &[], &[], &layers, msaa, depth).unwrap();
        let mut sample = Sample::default();
        stage.draw_sampled(
            &r,
            None,
            rig.target(),
            rig.camera(models),
            &mut sample,
            |_| {},
        );
        let image = r.readback().unwrap();
        (image, sample)
    };
    let (first, sample) = render(std::slice::from_ref(&model), false, true);
    assert_eq!(sample.group_rejected, 65536);
    assert_eq!(sample.visible_instances, 3);
    let initial = r.landscape_cache_stats();
    assert!(initial.pipelines >= 15);
    model.place(&r, &instances[65536..]);
    let (reference, s) = render(std::slice::from_ref(&model), false, true);
    assert_eq!(s.group_rejected, 0);
    assert!(
        first == reference,
        "group visibility changed covered pixels"
    );
    let warm = r.landscape_cache_stats();
    assert!(warm.pipeline_hits >= initial.pipelines as u64 && warm.module_hits > 0);
    assert_eq!(warm.pipelines, initial.pipelines);
    render(std::slice::from_ref(&model), true, false);
    assert!(r.landscape_cache_stats().pipelines > initial.pipelines);
    assert!(
        Landscape::with_albedo(
            &r,
            &[],
            &[],
            &layers,
            false,
            true,
            Some("definitely_not_valid()")
        )
        .is_err()
    );
    assert_eq!(r.landscape_cache_stats().modules, 1);
    let mut stream = Stream::default();
    stream.upload(&r, "peak", &vec![1; 1024 * 1024]);
    for _ in 0..119 {
        stream.upload(&r, "quiet", &[42; 256]);
    }
    assert_eq!(stream.allocations, 1);
    stream.upload(&r, "quiet", &[42; 256]);
    assert_eq!(stream.gpu.as_ref().unwrap().size(), 256);
    assert_eq!(stream.allocations, 2);
    assert_eq!(stream.reclaimed, 1024 * 1024);
    assert!(stream.previous.capacity() <= 512);
    stream.upload(&r, "peak", &vec![1; 1024 * 1024]);
    for _ in 0..120 {
        stream.upload(&r, "quiet", &[]);
    }
    assert!(stream.gpu.is_none());
    eprintln!(
        "group rejects {} cache {:?}",
        sample.group_rejected,
        r.landscape_cache_stats()
    );
    r.clear_landscape_cache();
    assert_eq!(r.landscape_cache_stats().modules, 0);
    Ok(())
}
