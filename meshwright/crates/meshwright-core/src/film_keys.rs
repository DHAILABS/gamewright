//! Slice 9c: films at a clip's key times or at a stated number of frames.
//!
//! The filmstrip samples eight evenly spaced times, so a 0.13 s chop can fall between frames.
//! `--render "film strike: keys"` draws the side-view row at every key time of the clip (in rows of
//! eight); `--render "film strike: 12"` draws twelve evenly spaced frames. The front-left row keeps
//! its four evenly spaced frames. A plain `film strike` is the eight-frame film, unchanged.

use std::time::Instant;

use crate::anim::{pose_scene_at_clip_time, Clip};
use crate::film::{
    render_clip_filmstrip_with_atlas, render_clip_side_front_sheet, FILM_BOTTOM_FRAMES,
    FILM_BOTTOM_TILE, FILM_TOP_FRAMES, FILM_TOP_TILE, FILM_WIDTH,
};
use crate::render::{
    blit_and_label, draw_film_dividers, render_front_left_tile, render_ortho_left_tile,
    scene_frame_from_many, RenderConfig, RenderMode, RenderedImage,
};
use crate::scene::SceneMesh;
use crate::texture::TextureAtlas;

/// Most frames a film draws (four rows of eight).
pub const FILM_MAX_FRAMES: usize = 32;

/// How a film samples its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilmSampling {
    /// Eight evenly spaced frames (the film as before).
    Even8,
    /// Every key time of the clip (at most `FILM_MAX_FRAMES`, spread evenly over the keys if more).
    Keys,
    /// A stated number of evenly spaced frames (2 to `FILM_MAX_FRAMES`).
    Frames(usize),
}

/// Split a film spec `"strike: keys"` / `"strike: 12"` into the clip name and its sampling.
/// Anything else is a plain clip name with the eight-frame film.
pub fn split_film_spec(spec: &str) -> (&str, FilmSampling) {
    if let Some(idx) = spec.rfind(':') {
        let name = spec[..idx].trim();
        let opt = spec[idx + 1..].trim().to_ascii_lowercase();
        if !name.is_empty() {
            if opt == "keys" {
                return (name, FilmSampling::Keys);
            }
            if let Ok(n) = opt.parse::<usize>() {
                return (name, FilmSampling::Frames(n));
            }
        }
    }
    (spec.trim(), FilmSampling::Even8)
}

/// Refuse a frame count the film cannot draw.
pub fn validate_film_spec(spec: &str) -> Result<(), String> {
    if let (_, FilmSampling::Frames(n)) = split_film_spec(spec) {
        if !(2..=FILM_MAX_FRAMES).contains(&n) {
            return Err(format!(
                "render: film {spec:?} asks for {n} frames; give 2 to {FILM_MAX_FRAMES} frames, or 'keys' for the clip's key times"
            ));
        }
    }
    Ok(())
}

/// The sampling `mode` asks for clip `name` (the eight-frame film when the mode does not say).
pub fn film_sampling_for(mode: &RenderMode, name: &str) -> FilmSampling {
    let specs: Vec<&String> = match mode {
        RenderMode::Film(c) => vec![c],
        RenderMode::Films(cs) => cs.iter().collect(),
        _ => Vec::new(),
    };
    for s in specs {
        let (n, sampling) = split_film_spec(s);
        if n == name {
            return sampling;
        }
    }
    FilmSampling::Even8
}

/// The film of `clip` as `mode` asks for it.
pub fn render_clip_filmstrip_for(
    rest_scene: &SceneMesh,
    clip: &Clip,
    atlas: Option<&TextureAtlas>,
    mode: &RenderMode,
) -> (RenderedImage, f64) {
    if matches!(mode, RenderMode::Clips) {
        return render_clip_side_front_sheet(rest_scene, clip, atlas);
    }
    match film_sampling_for(mode, &clip.name) {
        FilmSampling::Even8 => render_clip_filmstrip_with_atlas(rest_scene, clip, atlas),
        sampling => render_clip_filmstrip_sampled(rest_scene, clip, atlas, sampling),
    }
}

/// The side-view times a sampling draws.
pub fn film_times(clip: &Clip, sampling: FilmSampling) -> Vec<f64> {
    let even = |n: usize| -> Vec<f64> {
        (0..n)
            .map(|i| {
                if clip.loop_clip {
                    clip.seconds * (i as f64) / (n as f64)
                } else {
                    clip.seconds * (i as f64) / ((n - 1).max(1) as f64)
                }
            })
            .collect()
    };
    match sampling {
        FilmSampling::Even8 => even(FILM_TOP_FRAMES),
        FilmSampling::Frames(n) => even(n.clamp(2, FILM_MAX_FRAMES)),
        FilmSampling::Keys => {
            let mut ts: Vec<f64> = clip.keys.iter().map(|(t, _)| *t).collect();
            ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
            if ts.is_empty() {
                return even(FILM_TOP_FRAMES);
            }
            if ts.len() > FILM_MAX_FRAMES {
                let n = ts.len();
                ts = (0..FILM_MAX_FRAMES)
                    .map(|i| ts[(i * (n - 1)) / (FILM_MAX_FRAMES - 1)])
                    .collect();
            }
            ts
        }
    }
}

/// A film with the side-view row at the sampling's times, in rows of eight 256 px tiles, and the
/// usual four front-left frames below.
pub fn render_clip_filmstrip_sampled(
    rest_scene: &SceneMesh,
    clip: &Clip,
    atlas: Option<&TextureAtlas>,
    sampling: FilmSampling,
) -> (RenderedImage, f64) {
    let t0 = Instant::now();
    let top_times = film_times(clip, sampling);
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
    let bottom_scenes: Vec<SceneMesh> = bottom_times
        .iter()
        .map(|&t| pose_scene_at_clip_time(rest_scene, clip, t))
        .collect();
    let mut frame_refs: Vec<&SceneMesh> = vec![rest_scene];
    frame_refs.extend(top_scenes.iter());
    frame_refs.extend(bottom_scenes.iter());
    let cfg = RenderConfig::default();
    let frame = scene_frame_from_many(&frame_refs, cfg.fov_y_deg, cfg.margin_factor);

    let (top_imgs, bot_imgs) = std::thread::scope(|s| {
        let th: Vec<_> = top_scenes
            .iter()
            .map(|sc| s.spawn(move || render_ortho_left_tile(sc, frame, FILM_TOP_TILE, atlas)))
            .collect();
        let bh: Vec<_> = bottom_scenes
            .iter()
            .map(|sc| s.spawn(move || render_front_left_tile(sc, frame, FILM_BOTTOM_TILE, atlas)))
            .collect();
        let a: Vec<RenderedImage> = th.into_iter().map(|h| h.join().unwrap()).collect();
        let b: Vec<RenderedImage> = bh.into_iter().map(|h| h.join().unwrap()).collect();
        (a, b)
    });

    let cols = FILM_TOP_FRAMES;
    let rows = top_times.len().div_ceil(cols).max(1);
    let top_ts = FILM_TOP_TILE as usize;
    let bot_ts = FILM_BOTTOM_TILE as usize;
    let w = FILM_WIDTH as usize;
    let top_h = rows * top_ts;
    let h = top_h + bot_ts;
    let mut rgb = vec![0_u8; w * h * 3];
    let what = match sampling {
        FilmSampling::Keys => "keys",
        _ => "left",
    };
    for (i, img) in top_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("{} {} t={:.2}s", clip.name, what, top_times[i])
        } else {
            format!("t={:.2}s", top_times[i])
        };
        blit_and_label(&mut rgb, w, h, img, (i % cols) * top_ts, (i / cols) * top_ts, &label, 1);
    }
    // Cells of the last row with no frame: a plain neutral grey.
    for i in top_imgs.len()..rows * cols {
        let (x0, y0) = ((i % cols) * top_ts, (i / cols) * top_ts);
        for y in y0..y0 + top_ts {
            for x in x0..x0 + top_ts {
                let o = (y * w + x) * 3;
                rgb[o..o + 3].copy_from_slice(&[214, 218, 224]);
            }
        }
    }
    for (i, img) in bot_imgs.iter().enumerate() {
        let label = if i == 0 {
            format!("front left t={:.2}s", bottom_times[i])
        } else {
            format!("t={:.2}s", bottom_times[i])
        };
        blit_and_label(&mut rgb, w, h, img, i * bot_ts, top_h, &label, 2);
    }
    // Dividers: the usual ones for the first row and the bottom row, then a line under each row.
    draw_film_dividers(&mut rgb, w, h, top_h, cols, top_ts, FILM_BOTTOM_FRAMES, bot_ts);
    for r in 1..rows {
        let y = r * top_ts;
        for x in 0..w {
            let o = (y * w + x) * 3;
            rgb[o..o + 3].copy_from_slice(&[176, 182, 190]);
        }
    }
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
