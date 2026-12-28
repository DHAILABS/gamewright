# gamewright audio

Use `gw-audio` for both live playback and audio regression tests. The mixer owns the sample clock. A stalled renderer or a loading screen leaves playing sounds alone. Games choose the cues, gain and timing. No soundtrack, game protocol, account or window is required.

```rust
use gw_audio::{Bus, Clip, Output};
use std::time::Duration;

fn change_scene(device: &Output, theme: &Clip, wind: &Clip, click: &Clip) {
    let mut mix = device.mixer();
    mix.crossfade(Bus::Music, Some(theme), 0.5, Duration::from_secs(2));
    mix.crossfade(Bus::Ambience, Some(wind), 0.3, Duration::from_secs(1));
    mix.play(Bus::Ui, click, 0.35);
}
```

* Open one `Output::open("Game name")` and keep it alive. Linux uses PulseAudio or PipeWire's PulseAudio service and a 30 ms target buffer. Other platforms currently support offline rendering. Games can continue without a device if opening fails.
* Load clips outside the mixer lock. `Clip::load` expects raw signed 16-bit little-endian, stereo, 48 kHz PCM. Convert with `ffmpeg -i input.ogg -ar 48000 -ac 2 -f s16le output.pcm`. Clip clones share storage. Reuse the same clip to keep the playhead while reversing a transition.
* A bus has one selected loop. Each change ramps power and preserves up to two outgoing loops. Crossfade to `None` to fade looping music out. One-shots can overlap across all five buses, up to 32 concurrent sounds. `Mixer::shoot` gives each a rank, a pitch and a place. At capacity the lowest rank gives way, of those the most distant, and of those the one nearest its end. That can be the new sound, which is then not played.
* With the `vorbis` feature, `Clip::vorbis` loads Ogg cues and `Output::play_file` streams Vorbis audio in `.ogg` and `.ogv` files in process. Other formats and builds without the feature use ffmpeg for streaming. Keep the returned playback handle until the scene ends or the line is skipped. Each of eight streams has a bounded decode queue. Dropping the handle requests a short fade, and `Playback::fade` one of the length you give. `Output::play_tracks` plays one or more tracks that begin on the same sample and stay together. Each follows the volume of the bus it names, plays as mixed from the volume `full_at` up, and can go over into a loop without end, joined to the sample at 48 kHz. Opened held, they are decoded, silent and ready to begin. Use clips for low-latency button clicks.
* Music that must go on where it stopped is a track: `Mixer::add_track` takes one `Feed` per layer and keeps the layers in step, `track_fade` brings it in and out and `track_layers` chooses what is heard of it. A track at zero takes nothing from its decoder, so it resumes at the same place. `Feed::vorbis` streams a piece held in memory round and round, its end faded into its beginning when it was not made as a loop. A render without a device waits while `track_waits` says so.
* `volume` and `master` take linear gains from zero to one and a ramp duration. Muting preserves the playhead. `stop` ends every sound on a bus. The final conversion saturates to 16 bits. Leave headroom when layering sounds.
* For deterministic tests, create a `Mixer::default()`, submit clips and call `render` on a slice of stereo frames. Streaming depends on the external decoder's timing.

Run `cargo test --locked -p gw-audio`. To include the silent device check and live decoder check, set `GW_AUDIO_FILE` to the absolute path of a local file with audible content near the beginning and add `-- --include-ignored`.

## Spatial effects

Use `Mixer::listen` with listener position and camera right vector. Use the same world frame in metres for the source. A point source averages the two input channels and pans the mono result with equal power. Distance attenuation starts at `near` and fades out completely at `far`. Moving outside this radius silences playback while the clip cursor advances.

```rust
use gw_audio::{Bus, Clip, Emitter, Listener, Mixer};
use std::time::Duration;

fn passing_sound(mixer: &mut Mixer, clip: &Clip) {
    mixer.listen(Listener::default(), Duration::ZERO);
    let source = Emitter { position: [-2., 0., 0.], near: 1., far: 15. };
    if let Some(id) = mixer.play_at(Bus::Effects, clip, 0.4, source) {
        mixer.move_emitter(id, [2., 0., 0.], Duration::from_millis(300));
    }
}
```

A voice ID belongs to its mixer. Movement returns false after completion or eviction. A movement ramp interpolates channel gains. Update positions each frame for curved trajectories. A third-person game can place the listener at the player's figure and use the camera's yaw for panning nearby steps, while music, UI and the player's own steps stay in stereo. Occlusion, reverberation and Doppler remain open.
