//! Deterministic route capture. Encode video as it arrives and spool only
//! uncompressed audio, so memory usage does not grow with the frame count.
use super::*;
use anyhow::Context;
use std::{
    io::BufWriter,
    process::{Child, Command, Stdio},
};

const SAMPLES: usize = (gw_audio::RATE / TICKS_PER_SECOND) as usize;
const _: () = assert!(gw_audio::RATE.is_multiple_of(TICKS_PER_SECOND));

struct Clock {
    total: u64,
    fps: u32,
    frames: u64,
}

impl Clock {
    fn new(route: &Scenario, fps: u32) -> Result<Self> {
        route.validate_desktop().map_err(anyhow::Error::msg)?;
        ensure!(
            (1..=TICKS_PER_SECOND).contains(&fps),
            "capture fps must be 1..=60"
        );
        let total = route.frames.iter().map(|f| u64::from(f.ticks)).sum();
        ensure!(total > 0, "video needs at least one gameplay tick");
        Ok(Self {
            total,
            fps,
            frames: 0,
        })
    }
    // Sample the last tick of each output interval. Flush a partial interval
    // at the end so the final picture includes the outcome of the last tick.
    fn picture(&mut self, tick: u64) -> bool {
        if tick >= (self.frames + 1) * u64::from(TICKS_PER_SECOND) / u64::from(self.fps)
            || tick == self.total
        {
            self.frames += 1;
            true
        } else {
            false
        }
    }
}

/// Replay validated input and stream pictures and audio to caller-owned sinks.
/// Picture timestamps are one-based simulation ticks. Audio offsets are
/// zero-based stereo sample frames at 48 kHz. A failed expectation is an error.
/// The default Game::capture_audio implementation supplies silence.
pub fn capture_game<G: Game>(
    route: &Scenario,
    fps: u32,
    quality: Quality,
    mut picture: impl FnMut(u64, &image::RgbaImage) -> Result<()>,
    mut audio: impl FnMut(u64, &[[i16; 2]]) -> Result<()>,
) -> Result<Value> {
    let mut clock = Clock::new(route, fps)?;
    let mut session = Session::<G>::new(true)?;
    let mut r = Renderer::headless()?;
    r.set_frame_kind(FrameKind::Record);
    prepare(&mut r, quality);
    let mut view = G::load(&mut r, quality)?;
    let mut size = None;
    let report = walk_route(
        route,
        &mut session,
        |game, tick| {
            let mut pcm = [[0; 2]; SAMPLES];
            game.capture_audio(&mut view, &mut pcm)?;
            audio((tick - 1) * SAMPLES as u64, &pcm)?;
            if clock.picture(tick) {
                game.draw(&mut view, &mut r, None)?;
                let image = r.readback()?;
                let dims = image.dimensions();
                ensure!(
                    *size.get_or_insert(dims) == dims,
                    "render size changed during capture at tick {tick}"
                );
                picture(tick, &image)?;
            }
            Ok(())
        },
        |_, _, _| Ok(()),
    )?;
    ensure!(
        report["passed"] == true,
        "capture checkpoint failed at tick {} in block {} at {}. Expected {}, got {}",
        report["tick"],
        report["block"],
        report["path"],
        report["expected"],
        report["actual"]
    );
    Ok(
        json!({"passed":true, "ticks":clock.total, "fps":fps, "size":size, "frames":clock.frames,
        "audio_rate":gw_audio::RATE,"audio_frames":clock.total*SAMPLES as u64,
        "checkpoints":report["frames"].as_array().unwrap().len()}),
    )
}

#[derive(Parser)]
#[command(name = "--capture")]
struct Options {
    route: PathBuf,
    output: PathBuf,
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=60))]
    fps: u32,
    #[arg(long, value_enum, default_value = "high")]
    quality: Quality,
}

// Exclusive scratch directory on the destination filesystem. No uncompressed
// video files. Publication uses a hard link so a race cannot replace a movie.
struct Take(PathBuf);
impl Drop for Take {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Encoder(Child);
impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.0.stdin.take();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn ffmpeg() -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-loglevel", "error", "-n"]);
    cmd
}

pub(super) fn command<G: Game>(args: Vec<std::ffi::OsString>) -> Result<()> {
    let options = Options::try_parse_from(args)?;
    let out = std::env::current_dir()?.join(&options.output);
    ensure!(
        out.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "expected a new .mp4 file"
    );
    ensure!(
        !out.try_exists()?,
        "refusing to overwrite {}",
        out.display()
    );
    let route = serde_json::from_slice(&fs::read(&options.route)?)?;
    Clock::new(&route, options.fps)?;
    let parent = out.parent().context("missing movie directory")?;
    fs::create_dir_all(parent)?;
    let dir = parent.join(format!(".gw-capture-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let take = Take(dir);
    let raw = take.0.join("sound.pcm");
    let video = take.0.join("frames.mp4");
    let movie = take.0.join("ready.mp4");
    let mut sound = BufWriter::new(fs::File::create_new(&raw)?);
    let mut encoder = None;
    let mut report = capture_game::<G>(
        &route,
        options.fps,
        options.quality,
        |_, image| {
            if encoder.is_none() {
                let size = format!("{}x{}", image.width(), image.height());
                let child = ffmpeg()
                    .args([
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "rgba",
                        "-video_size",
                        &size,
                        "-framerate",
                        &options.fps.to_string(),
                        "-i",
                        "pipe:0",
                        "-an",
                        "-vf",
                        "pad=ceil(iw/2)*2:ceil(ih/2)*2",
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "17",
                        "-pix_fmt",
                        "yuv420p",
                    ])
                    .arg(&video)
                    .stdin(Stdio::piped())
                    .spawn()
                    .context("video capture requires ffmpeg with libx264 on PATH")?;
                encoder = Some(Encoder(child));
            }
            encoder
                .as_mut()
                .unwrap()
                .0
                .stdin
                .as_mut()
                .unwrap()
                .write_all(image.as_raw())
                .context("writing video to ffmpeg")?;
            Ok(())
        },
        |_, pcm| {
            sound.write_all(bytemuck::cast_slice(pcm))?;
            Ok(())
        },
    )?;
    sound.flush()?;
    drop(sound);
    let mut encoder = encoder.context("no pictures rendered")?;
    ensure!(encoder.0.wait()?.success(), "ffmpeg video encoding failed");
    let format = if cfg!(target_endian = "little") {
        "s16le"
    } else {
        "s16be"
    };
    let status = ffmpeg()
        .arg("-i")
        .arg(&video)
        .args([
            "-f",
            format,
            "-ar",
            &gw_audio::RATE.to_string(),
            "-ac",
            "2",
            "-i",
        ])
        .arg(&raw)
        .args([
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ])
        .arg(&movie)
        .status()?;
    ensure!(status.success(), "ffmpeg audio mux failed");
    fs::hard_link(movie, &out).context("publishing video to a new file")?;
    report["output"] = json!(out);
    println!("{report}");
    Ok(())
}

#[test]
fn frame_schedule_includes_last_tick_and_never_drifts() {
    for fps in [1, 24, 29, 30, 50, 59, 60] {
        for total in [1, 59, 60, 61, 2639, 100_000] {
            let mut c = Clock {
                total,
                fps,
                frames: 0,
            };
            let ticks: Vec<_> = (1..=total).filter(|&t| c.picture(t)).collect();
            assert_eq!(ticks.last(), Some(&total));
            assert_eq!(c.frames, (total * u64::from(fps)).div_ceil(60));
            for (i, t) in ticks.into_iter().enumerate() {
                assert_eq!(t, (((i as u64 + 1) * 60) / u64::from(fps)).min(total));
            }
        }
    }
}

#[test]
fn invalid_capture_options_fail_before_creating_a_renderer() {
    let mut route = Scenario {
        version: 2,
        frames: vec![Frame::default()],
    };
    assert!(Clock::new(&route, 30).is_err());
    route.frames[0].ticks = 1;
    assert!(Clock::new(&route, 0).is_err());
    assert!(Clock::new(&route, 61).is_err());
    assert!(Clock::new(&route, 60).is_ok());
    route.version = 3;
    assert!(Clock::new(&route, 30).is_err());
}
