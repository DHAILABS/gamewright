//! Explicit capture. No device opens until the host calls Microphone::open.
//! Capture never starts with playback. Consumers decide what to do with samples.
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

const CHUNK: usize = 480;
#[derive(Debug)]
pub struct Block {
    pub samples: [f32; CHUNK],
    pub rate: u32,
    pub index: u64,
}
impl Block {
    pub fn rms(&self) -> f32 {
        (self.samples.iter().map(|v| v * v).sum::<f32>() / CHUNK as f32).sqrt()
    }
}
struct Capture {
    out: SyncSender<Block>,
    rate: u32,
    index: u64,
    data: [f32; CHUNK],
    at: usize,
}
impl Capture {
    fn new(rate: u32, out: SyncSender<Block>) -> Self {
        Self {
            rate,
            out,
            index: 0,
            data: [0.; CHUNK],
            at: 0,
        }
    }
    fn push(&mut self, sample: f32) -> bool {
        self.data[self.at] = if sample.is_finite() {
            sample.clamp(-1., 1.)
        } else {
            0.
        };
        self.at += 1;
        if self.at < CHUNK {
            return true;
        }
        self.at = 0;
        let block = Block {
            rate: self.rate,
            index: self.index,
            samples: self.data,
        };
        self.index = self.index.wrapping_add(1);
        // A gap in the returned sequence exposes an overrun without blocking the device.
        !matches!(
            self.out.try_send(block),
            Err(mpsc::TrySendError::Disconnected(_))
        )
    }
}
pub struct Microphone {
    blocks: Receiver<Block>,
    #[cfg(not(target_os = "linux"))]
    _stream: cpal::Stream,
}
impl Microphone {
    pub fn poll(&self) -> Result<Option<Block>, &'static str> {
        match self.blocks.try_recv() {
            Ok(b) => Ok(Some(b)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err("capture stopped"),
        }
    }
    #[cfg(target_os = "linux")]
    pub fn open() -> Result<Self, String> {
        use libpulse_binding::{
            sample::{Format, Spec},
            stream::Direction,
        };
        let spec = Spec {
            format: Format::S16le,
            channels: 1,
            rate: super::RATE,
        };
        let mic = libpulse_simple_binding::Simple::new(
            None,
            "Gamewright",
            Direction::Record,
            None,
            "Voice",
            &spec,
            None,
            None,
        )
        .map_err(|e| format!("{e:?}"))?;
        let (tx, blocks) = mpsc::sync_channel(8);
        let mut capture = Capture::new(super::RATE, tx);
        std::thread::Builder::new()
            .name("gw-input".into())
            .spawn(move || {
                let mut buf = [0; CHUNK * 2];
                while mic.read(&mut buf).is_ok() {
                    for pair in buf.chunks_exact(2) {
                        if !capture.push(i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.) {
                            return;
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { blocks })
    }
    #[cfg(not(target_os = "linux"))]
    pub fn open() -> Result<Self, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        fn build<T: cpal::SizedSample>(
            dev: &cpal::Device,
            cfg: cpal::StreamConfig,
            tx: SyncSender<Block>,
        ) -> Result<cpal::Stream, String>
        where
            f32: cpal::FromSample<T>,
        {
            let channels = cfg.channels as usize;
            let mut c = Capture::new(cfg.sample_rate, tx);
            dev.build_input_stream(
                cfg,
                move |data: &[T], _: &cpal::InputCallbackInfo| {
                    for frame in data.chunks_exact(channels) {
                        let v = frame
                            .iter()
                            .map(|&s| <f32 as cpal::Sample>::from_sample(s))
                            .sum::<f32>()
                            / channels as f32;
                        c.push(v);
                    }
                },
                |e| eprintln!("gamewright input {e}"),
                None,
            )
            .map_err(|e| e.to_string())
        }
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("no microphone")?;
        let config = device.default_input_config().map_err(|e| e.to_string())?;
        let (tx, blocks) = mpsc::sync_channel(8);
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, config.into(), tx),
            cpal::SampleFormat::I16 => build::<i16>(&device, config.into(), tx),
            cpal::SampleFormat::U16 => build::<u16>(&device, config.into(), tx),
            cpal::SampleFormat::I32 => build::<i32>(&device, config.into(), tx),
            other => Err(format!("unsupported capture format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            blocks,
            _stream: stream,
        })
    }
}
#[test]
fn bounded_capture_and_disconnect() {
    let (tx, rx) = mpsc::sync_channel(1);
    let mut sink = Capture::new(48000, tx);
    for _ in 0..2 * CHUNK {
        assert!(sink.push(0.5))
    }
    assert_eq!(rx.recv().unwrap().rms(), 0.5);
    for _ in 0..CHUNK {
        sink.push(f32::NAN);
    }
    let b = rx.recv().unwrap();
    assert_eq!(b.index, 2);
    assert_eq!(b.rms(), 0.);
    drop(rx);
    for _ in 0..CHUNK - 1 {
        sink.push(0.);
    }
    assert!(!sink.push(0.));
}
