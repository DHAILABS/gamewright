//! Native data-driven world host. The same Game is driven by the keyboard,
//! checkpoint routes and the stdio inspector. No project code runs in MCP.
pub mod cast;
#[cfg(feature = "cinema")]
pub mod cinema;
mod desktop;
pub mod view;
pub mod world;
pub mod world_zone;
pub mod catalog;
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{fs, path::Path, time::Instant};
use world::Game;
pub fn check(mut g: Game, route: &Path, out: Option<&Path>) -> Result<()> {
    let case: gw_cases::Scenario = serde_json::from_slice(&fs::read(route)?)?;
    case.validate().map_err(anyhow::Error::msg)?;
    #[cfg(feature = "cinema")]
    if out.is_none() && g.look.is_some() {
        cinema::validate(&g)?;
    }
    let mut frames = vec![];
    if let Some(dir) = out {
        fs::create_dir_all(dir)?
    }
    let mut capture = if out.is_some() {
        Some(Capture::new(&g)?)
    } else {
        None
    };
    for (i, f) in case.frames.iter().enumerate() {
        ensure!(f.click.is_none(), "world projects take stick and accept");
        let start = Instant::now();
        for n in 0..f.ticks {
            g.step(f.stick.into(), n == 0 && f.accept)?
        }
        g.stream(true)?;
        let step_us = start.elapsed().as_micros();
        let state = g.observe();
        let mut sample = json!({"tick":g.state.tick,"state":state});
        if let Some(dir) = out {
            let capture = capture.as_mut().unwrap();
            let mut profile = capture.frame(&g, true)?;
            let [w, h] = capture.size;
            let mut encoder = png::Encoder::new(
                std::io::BufWriter::new(fs::File::create(dir.join(format!("{i:02}.png")))?),
                w,
                h,
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header()?.write_image_data(&capture.pixels)?;
            profile["step_us"] = json!(step_us);
            profile["pages"] = json!(g.pages.stats());
            sample["profile"] = profile;
        }
        frames.push(sample);
        for (key, want) in &f.expect {
            if state.pointer(key) != Some(want) {
                println!(
                    "{}",
                    json!({"passed":false,"frames":frames,"path":key,"expected":want,"actual":state.pointer(key),"tick":g.state.tick})
                );
                anyhow::bail!(
                    "checkpoint {i}, tick {}, {key} expected {want}",
                    g.state.tick
                );
            }
        }
    }
    println!("{}", json!({"passed":true,"frames":frames}));
    Ok(())
}
/// Run a desktop world with a read-only callback after simulation, before each draw.
/// Keep the callback nonblocking. It runs on the window thread.
pub fn play_observed(game: Game, observe: impl FnMut(&Game) + 'static) -> Result<()> {
    desktop::observed(game, false, observe)
}

/// Show "Made with Gamewright" for 2.4 seconds when the window opens. Any key
/// or click skips it. Call it before [`run`], or leave it out to open straight away.
#[cfg(feature = "cinema")]
pub use world_viewer::opening_page;

pub fn run() -> Result<()> {
    let exe = std::env::current_exe()?;
    let here = exe.parent().context("missing player directory")?;
    let root = if here.join("controls.json").exists() {
        here
    } else {
        Path::new(".")
    };
    let log = world::data(root).join("last-crash.json");
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        if let Some(dir) = log.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _=fs::write(&log,json!({"version":1,"panic":p.to_string(),"os":std::env::consts::OS,"trace":std::backtrace::Backtrace::force_capture().to_string()}).to_string());
        original(p);
    }));
    let args: Vec<_> = std::env::args().skip(1).collect();
    let g = Game::open(root)?;
    match &args[..] {
        [] => desktop::run(g, false),
        [flag] if flag == "--window-test" => desktop::run(g, true),
        [flag, route, file] if flag == "--record" => record(g, route.as_ref(), file.as_ref()),
        [flag, path, rest @ ..] if flag == "--check" && rest.len() <= 1 => {
            check(g, path.as_ref(), rest.first().map(Path::new))
        }
        _ => anyhow::bail!("use --check ROUTE.json [FRAMES] or --window-test"),
    }
}
pub mod agent;

fn record(mut g: Game, route: &Path, out: &Path) -> Result<()> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let case: gw_cases::Scenario = serde_json::from_slice(&fs::read(route)?)?;
    case.validate().map_err(anyhow::Error::msg)?;
    ensure!(!out.exists(), "movie exists");
    let mut output = Capture::new(&g)?;
    let [w, h] = output.size;
    let temp = tempfile::tempdir()?;
    let voice = !g.cast.speech.is_empty();
    let video = temp.path().join("video.mp4");
    let sound = temp.path().join("speech.pcm");
    let mut pcm = std::io::BufWriter::new(fs::File::create(&sound)?);
    let mut encoder = Command::new("ffmpeg")
        .args([
            "-n",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &format!("{w}x{h}"),
            "-framerate",
            "30",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-crf",
            "17",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(if voice { video.as_path() } else { out })
        .stdin(Stdio::piped())
        .spawn()
        .context("install ffmpeg to record an MP4")?;
    let mut input = encoder.stdin.take().unwrap();
    let result = (|| -> Result<()> {
        let mut capture = |game: &mut Game| -> Result<()> {
            game.stream(true)?;
            output.frame(game, false)?;
            input.write_all(&output.pixels)?;
            Ok(())
        };
        capture(&mut g)?;
        if voice {
            g.cast.audio_tick(&g.state, &mut pcm)?;
        }
        for f in case.frames {
            for n in 0..f.ticks {
                g.step(f.stick.into(), f.accept && n == 0)?;
                if voice {
                    g.cast.audio_tick(&g.state, &mut pcm)?;
                }
                if g.state.tick.is_multiple_of(2) {
                    capture(&mut g)?;
                }
            }
            let state = g.observe();
            for (p, want) in f.expect {
                ensure!(state.pointer(&p) == Some(&want), "route diverged at {p}");
            }
        }
        if !g.state.tick.is_multiple_of(2) {
            capture(&mut g)?;
        }
        Ok(())
    })();
    drop(input);
    let status = encoder.wait()?;
    result?;
    ensure!(status.success(), "movie encoder failed");
    if voice {
        pcm.flush()?;
        drop(pcm);
        let status = Command::new("ffmpeg")
            .args(["-n", "-loglevel", "error", "-i"])
            .arg(video)
            .args(["-f", "s16le", "-ar", "16000", "-ac", "1", "-i"])
            .arg(sound)
            .args(["-c:v", "copy", "-c:a", "aac", "-movflags", "+faststart"])
            .arg(out)
            .status()?;
        ensure!(status.success(), "could not mux voice track");
    }
    Ok(())
}

struct Capture {
    size: [u32; 2],
    pixels: Vec<u8>,
    #[cfg(feature = "cinema")]
    gpu: Option<cinema::Offscreen>,
}
impl Capture {
    fn new(_g: &Game) -> Result<Self> {
        #[cfg(feature = "cinema")]
        if cinema::enabled(_g) {
            return Ok(Self {
                gpu: Some(cinema::Offscreen::new(_g)?),
                size: _g.look.as_ref().unwrap().size,
                pixels: vec![],
            });
        }
        Ok(Self {
            size: [view::W as u32, view::H as u32],
            pixels: vec![],
            #[cfg(feature = "cinema")]
            gpu: None,
        })
    }
    fn frame(&mut self, g: &Game, _profile: bool) -> Result<serde_json::Value> {
        #[cfg(feature = "cinema")]
        if let Some(gpu) = self.gpu.as_mut() {
            let (pixels, timing) = gpu.capture(g, _profile)?;
            self.pixels = pixels;
            return Ok(timing);
        }
        let start = Instant::now();
        let img = view::draw(g, Default::default())?;
        self.pixels.clear();
        for pixel in img.pixels {
            let [_, r, g, b] = pixel.to_be_bytes();
            self.pixels.extend([r, g, b, 255]);
        }
        Ok(
            json!({"renderer":"software","draw_us":start.elapsed().as_micros(),"triangles":img.triangles}),
        )
    }
}

#[cfg(test)]
mod qualification;
