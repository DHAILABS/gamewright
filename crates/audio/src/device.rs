//! Adapt the mixer's 48 kHz stereo blocks to whatever a sound device asks for.
//! The conversion is plain Rust and runs in tests. Only `start` touches a device.
use super::*;

const BLOCK: usize = 480;

/// Pulls whole mixer blocks on demand and hands out device frames.
/// Other rates use linear interpolation, with two source frames of latency.
/// Linux writes mixer blocks straight to the sound server and only tests this.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) struct Feeder {
    step: f64,
    channels: usize,
    phase: f64,
    pair: [[f32; 2]; 2],
    block: [[i16; 2]; BLOCK],
    at: usize,
}
#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Feeder {
    pub(crate) fn new(rate: u32, channels: u16) -> Option<Self> {
        ((8_000..=384_000).contains(&rate) && (1..=32).contains(&channels)).then(|| Self {
            step: RATE as f64 / rate as f64,
            channels: channels as usize,
            phase: 0.,
            pair: [[0.; 2]; 2],
            block: [[0; 2]; BLOCK],
            at: BLOCK,
        })
    }
    fn pull(&mut self, mixer: &mut Mixer) -> [f32; 2] {
        if self.at == BLOCK {
            mixer.render(&mut self.block);
            self.at = 0;
        }
        let frame = self.block[self.at].map(|s| s as f32 / 32768.);
        self.at += 1;
        frame
    }
    /// Interleaved output in -1..1. Mono devices get the mean of both
    /// channels. Channels after the first two stay silent.
    pub(crate) fn fill(&mut self, mixer: &mut Mixer, out: &mut [f32]) {
        let exact = self.step == 1.;
        for frame in out.chunks_exact_mut(self.channels) {
            let [left, right] = if exact {
                self.pull(mixer)
            } else {
                while self.phase >= 1. {
                    self.pair[0] = self.pair[1];
                    self.pair[1] = self.pull(mixer);
                    self.phase -= 1.;
                }
                let t = self.phase as f32;
                self.phase += self.step;
                let [a, b] = self.pair;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            };
            match frame {
                [mono] => *mono = (left + right) * 0.5,
                [l, r, rest @ ..] => {
                    *l = left;
                    *r = right;
                    rest.fill(0.)
                }
                [] => {}
            }
        }
    }
}

/// Open the default output and keep it alive while the mixer has an owner.
/// The stream stays on its own thread because some hosts tie it to one.
#[cfg(not(target_os = "linux"))]
pub(crate) fn start(mixer: std::sync::Weak<Mutex<Mixer>>) -> std::io::Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::io::Error;
    fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        config: cpal::StreamConfig,
        mixer: std::sync::Weak<Mutex<Mixer>>,
    ) -> Result<cpal::Stream, String> {
        let mut feeder =
            Feeder::new(config.sample_rate, config.channels).ok_or("unsupported device format")?;
        let mut scratch = Vec::new();
        device
            .build_output_stream(
                config,
                move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                    scratch.resize(data.len(), 0.);
                    scratch.fill(0.);
                    // A missing or poisoned mixer plays silence until the owner goes away.
                    if let Some(shared) = mixer.upgrade()
                        && let Ok(mut m) = shared.lock()
                    {
                        feeder.fill(&mut m, &mut scratch)
                    }
                    for (out, sample) in data.iter_mut().zip(&scratch) {
                        *out = T::from_sample(*sample)
                    }
                },
                |e| eprintln!("gamewright audio {e}"),
                None,
            )
            .map_err(|e| e.to_string())
    }
    let (ready, opened) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("gw-audio".into())
        .spawn(move || {
            let open = || -> Result<cpal::Stream, String> {
                let device = cpal::default_host()
                    .default_output_device()
                    .ok_or("no sound output device")?;
                let supported = device.default_output_config().map_err(|e| e.to_string())?;
                let format = supported.sample_format();
                let config: cpal::StreamConfig = supported.into();
                let stream = match format {
                    cpal::SampleFormat::F32 => build::<f32>(&device, config, mixer.clone()),
                    cpal::SampleFormat::I16 => build::<i16>(&device, config, mixer.clone()),
                    cpal::SampleFormat::U16 => build::<u16>(&device, config, mixer.clone()),
                    cpal::SampleFormat::I32 => build::<i32>(&device, config, mixer.clone()),
                    other => Err(format!("unsupported sample format {other}")),
                }?;
                stream.play().map_err(|e| e.to_string())?;
                Ok(stream)
            };
            let stream = open();
            let _ = ready.send(stream.as_ref().map(drop).map_err(String::clone));
            if let Ok(_playing) = stream {
                while mixer.strong_count() > 0 {
                    std::thread::sleep(Duration::from_millis(50))
                }
            }
        })?;
    opened
        .recv()
        .map_err(|_| Error::other("the audio thread ended before opening a device"))?
        .map_err(Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ramp(frames: i16) -> Clip {
        Clip::pcm(
            (0..frames)
                .flat_map(|i| [i * 100, -i * 100])
                .flat_map(i16::to_le_bytes)
                .collect(),
        )
        .unwrap()
    }
    fn play(rate: u32, channels: u16, frames: usize) -> Vec<f32> {
        let mut mixer = Mixer::default();
        mixer.play(Bus::Effects, &ramp(200), 1.);
        let mut out = vec![9.; frames * channels as usize];
        Feeder::new(rate, channels)
            .unwrap()
            .fill(&mut mixer, &mut out);
        out
    }
    #[test]
    fn matching_rate_copies_every_frame() {
        let out = play(RATE, 2, 4);
        let expect: Vec<f32> = (0..4)
            .flat_map(|i| [i as f32 * 100. / 32768., -i as f32 * 100. / 32768.])
            .collect();
        assert_eq!(out, expect);
    }
    #[test]
    fn other_rates_keep_pitch_and_level() {
        // 100 ms of device frames covers 100 ms of source at either rate.
        for rate in [44_100, 96_000] {
            let frames = rate as usize / 10;
            let out = play(rate, 2, frames);
            let left: Vec<f32> = out.iter().step_by(2).copied().collect();
            let top = left.iter().position(|v| *v == left.iter().fold(0f32, |a, b| a.max(*b)));
            assert!(
                left[..=top.unwrap()].windows(2).all(|w| w[1] >= w[0]),
                "{rate} rises without steps back"
            );
            // The 200 frame ramp ends 2 source frames late and then stays silent.
            let end = (202. * rate as f64 / RATE as f64).ceil() as usize;
            assert!(left[end + 1..].iter().all(|v| *v == 0.), "{rate} ends");
            let peak = left.iter().fold(0f32, |a, b| a.max(*b));
            assert!((peak - 19_900. / 32768.).abs() < 0.004, "{rate} peak {peak}");
        }
        let doubled = play(96_000, 2, 16);
        assert!((doubled[2 * 7] - 150. / 32768.).abs() < 1e-6, "midpoint between frames");
    }
    #[test]
    fn mono_and_surround_layouts() {
        assert!(play(RATE, 1, 8).iter().all(|v| *v == 0.), "opposite channels cancel");
        let six = play(RATE, 6, 3);
        assert_eq!(six[6..12], [100. / 32768., -100. / 32768., 0., 0., 0., 0.]);
        assert!(Feeder::new(RATE, 0).is_none() && Feeder::new(100, 2).is_none());
    }
}
