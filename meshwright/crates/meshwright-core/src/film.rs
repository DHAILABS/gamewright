use std::time::Instant;

use crate::anim::{pose_scene_at_clip_time, Clip};
use crate::render::{
    blit_and_label, draw_film_dividers, render_front_left_tile, render_ortho_front_tile,
    render_ortho_left_tile, scene_frame_from_many, RenderConfig, RenderedImage,
};
use crate::scene::SceneMesh;
use crate::texture::TextureAtlas;

pub const FILM_TOP_FRAMES: usize = 8;
pub const FILM_BOTTOM_FRAMES: usize = 4;
pub const FILM_TOP_TILE: u32 = 256;
pub const FILM_BOTTOM_TILE: u32 = 512;
pub const FILM_WIDTH: u32 = FILM_TOP_TILE * (FILM_TOP_FRAMES as u32); // 2048
pub const FILM_HEIGHT: u32 = FILM_TOP_TILE + FILM_BOTTOM_TILE; // 768

/// Render a clip filmstrip (`2048 x 768`) without a pre-baked atlas (bakes on demand if textured).
pub fn render_clip_filmstrip(rest_scene: &SceneMesh, clip: &Clip) -> (RenderedImage, f64) {
    let has_tex = rest_scene.meshes.iter().any(|m| !m.textures.is_empty());
    if has_tex {
        if let Ok((atlas, _)) = TextureAtlas::bake_for_scene(rest_scene) {
            return render_clip_filmstrip_with_atlas(rest_scene, clip, Some(&atlas));
        }
    }
    render_clip_filmstrip_with_atlas(rest_scene, clip, None)
}

/// Render a clip filmstrip (`2048 x 768`) using an optional pre-baked `TextureAtlas`:
/// - Top row: 8 evenly spaced frames from the orthographic `left` view with ground line & 0.1 m grid.
/// - Bottom row: 4 evenly spaced frames from the `front left` 3/4 view.
/// - Frame times printed on every tile, shared framing across all frames.
pub fn render_clip_filmstrip_with_atlas(
    rest_scene: &SceneMesh,
    clip: &Clip,
    atlas: Option<&TextureAtlas>,
) -> (RenderedImage, f64) {
    let t0 = Instant::now();

    let top_times: Vec<f64> = (0..FILM_TOP_FRAMES)
        .map(|i| {
            if clip.loop_clip {
                clip.seconds * (i as f64) / (FILM_TOP_FRAMES as f64)
            } else {
                clip.seconds * (i as f64) / ((FILM_TOP_FRAMES - 1) as f64)
            }
        })
        .collect();

    let bottom_times: Vec<f64> = (0..FILM_BOTTOM_FRAMES)
        .map(|i| {
            if clip.loop_clip {
                clip.seconds * (i as f64) / (FILM_BOTTOM_FRAMES as f64)
            } else {
                clip.seconds * (i as f64) / ((FILM_BOTTOM_FRAMES - 1) as f64)
            }
        })
        .collect();

    let top_scenes: Vec<SceneMesh> = top_times
        .iter()
        .map(|&t| pose_scene_at_clip_time(rest_scene, clip, t))
        .collect();

    let bottom_scenes: Vec<SceneMesh> = if clip.loop_clip {
        // For looping clips, bottom times 0/4, 1/4, 2/4, 3/4 match top indices 0, 2, 4, 6.
        vec![
            top_scenes[0].clone(),
            top_scenes[2].clone(),
            top_scenes[4].clone(),
            top_scenes[6].clone(),
        ]
    } else {
        bottom_times
            .iter()
            .map(|&t| pose_scene_at_clip_time(rest_scene, clip, t))
            .collect()
    };

    // One shared SceneFrame across rest + all filmstrip frames so scale never shifts between frames.
    let mut frame_refs: Vec<&SceneMesh> = Vec::with_capacity(1 + top_scenes.len() + bottom_scenes.len());
    frame_refs.push(rest_scene);
    for s in &top_scenes {
        frame_refs.push(s);
    }
    if !clip.loop_clip {
        for s in &bottom_scenes {
            frame_refs.push(s);
        }
    }
    let cfg = RenderConfig::default();
    let frame = scene_frame_from_many(&frame_refs, cfg.fov_y_deg, cfg.margin_factor);

    // Render all 12 frames in parallel deterministically.
    let (top_imgs, bot_imgs) = std::thread::scope(|s| {
        let top_handles: Vec<_> = top_scenes
            .iter()
            .map(|sc| s.spawn(move || render_ortho_left_tile(sc, frame, FILM_TOP_TILE, atlas)))
            .collect();
        let bot_handles: Vec<_> = bottom_scenes
            .iter()
            .map(|sc| s.spawn(move || render_front_left_tile(sc, frame, FILM_BOTTOM_TILE, atlas)))
            .collect();

        let top_out: Vec<RenderedImage> = top_handles.into_iter().map(|h| h.join().unwrap()).collect();
        let bot_out: Vec<RenderedImage> = bot_handles.into_iter().map(|h| h.join().unwrap()).collect();
        (top_out, bot_out)
    });

    let w = FILM_WIDTH as usize;
    let h = FILM_HEIGHT as usize;
    let top_ts = FILM_TOP_TILE as usize;
    let bot_ts = FILM_BOTTOM_TILE as usize;
    let mut rgb = vec![0_u8; w * h * 3];

    for (i, img) in top_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("{} left t={:.2}s", clip.name, top_times[i])
        } else {
            format!("t={:.2}s", top_times[i])
        };
        blit_and_label(&mut rgb, w, h, img, i * top_ts, 0, &label, 1);
    }

    for (i, img) in bot_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("front left t={:.2}s", bottom_times[i])
        } else {
            format!("t={:.2}s", bottom_times[i])
        };
        blit_and_label(&mut rgb, w, h, img, i * bot_ts, top_ts, &label, 2);
    }

    draw_film_dividers(
        &mut rgb,
        w,
        h,
        top_ts,
        FILM_TOP_FRAMES,
        top_ts,
        FILM_BOTTOM_FRAMES,
        bot_ts,
    );

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    (
        RenderedImage {
            width: FILM_WIDTH,
            height: FILM_HEIGHT,
            rgb,
        },
        elapsed,
    )
}

/// Slice 70: render an 8-frame side-and-front key-frame sheet (`2048 x 512`) for `--render clips`:
/// - Top row: 8 evenly spaced frames from the orthographic `left` (side) view with ground line & 0.1 m grid.
/// - Bottom row: the same 8 evenly spaced frames from the orthographic `front` view.
pub fn render_clip_side_front_sheet(
    rest_scene: &SceneMesh,
    clip: &Clip,
    atlas: Option<&TextureAtlas>,
) -> (RenderedImage, f64) {
    let t0 = Instant::now();
    let n = FILM_TOP_FRAMES;
    let times: Vec<f64> = (0..n)
        .map(|i| {
            if clip.loop_clip {
                clip.seconds * (i as f64) / (n as f64)
            } else {
                clip.seconds * (i as f64) / ((n - 1) as f64)
            }
        })
        .collect();
    let scenes: Vec<SceneMesh> = times
        .iter()
        .map(|&t| pose_scene_at_clip_time(rest_scene, clip, t))
        .collect();

    let mut frame_refs: Vec<&SceneMesh> = Vec::with_capacity(1 + scenes.len());
    frame_refs.push(rest_scene);
    for s in &scenes {
        frame_refs.push(s);
    }
    let cfg = RenderConfig::default();
    let frame = scene_frame_from_many(&frame_refs, cfg.fov_y_deg, cfg.margin_factor);

    let (side_imgs, front_imgs) = std::thread::scope(|s| {
        let side_handles: Vec<_> = scenes
            .iter()
            .map(|sc| s.spawn(move || render_ortho_left_tile(sc, frame, FILM_TOP_TILE, atlas)))
            .collect();
        let front_handles: Vec<_> = scenes
            .iter()
            .map(|sc| s.spawn(move || render_ortho_front_tile(sc, frame, FILM_TOP_TILE, atlas)))
            .collect();
        let side_out: Vec<RenderedImage> = side_handles.into_iter().map(|h| h.join().unwrap()).collect();
        let front_out: Vec<RenderedImage> = front_handles.into_iter().map(|h| h.join().unwrap()).collect();
        (side_out, front_out)
    });

    let ts = FILM_TOP_TILE as usize;
    let w = FILM_WIDTH as usize;
    let h = ts * 2;
    let mut rgb = vec![0_u8; w * h * 3];

    for (i, img) in side_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("{} side t={:.2}s", clip.name, times[i])
        } else {
            format!("t={:.2}s", times[i])
        };
        blit_and_label(&mut rgb, w, h, img, i * ts, 0, &label, 1);
    }
    for (i, img) in front_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("front t={:.2}s", times[i])
        } else {
            format!("t={:.2}s", times[i])
        };
        blit_and_label(&mut rgb, w, h, img, i * ts, ts, &label, 1);
    }
    draw_film_dividers(&mut rgb, w, h, ts, n, ts, n, ts);

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    (
        RenderedImage {
            width: FILM_WIDTH,
            height: h as u32,
            rgb,
        },
        elapsed,
    )
}
