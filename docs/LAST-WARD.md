# The Last Ward

[Watch the full reel](media/last-ward.mp4) · [Download the compact copy](media/last-ward-small.mp4) · [Browse the encounter source](../tools/world-viewer/examples/ward)

Two companies of sixteen enter a ruined sanctuary. The blue captain interrupts the first red spell. The survivors exchange volleys and channel beams. A healer restores the captain, who catches the final salvo on a shield and answers with an expanding wave.

The encounter is a scripted, looping desktop demonstration. It runs without a server or player input. Its armour, cloaks, staffs, arena, sound effects and score are generated locally. The ground uses the [CC0 example ground pictures](../examples/ground/README.md).

## Run from the source checkout

```sh
cd tools/world-viewer
cargo run --locked --example ward
cargo run --locked --example ward -- --quality low
GW_REDUCED=1 cargo run --locked --example ward -- --quality low
```

Escape exits. The standard reel includes bright magic and lightning. Reduced motion uses a fixed wide camera and steady beam cores. It suppresses lightning forks, decorative particles and local effect lights. It keeps the poses, projectile paths and timing.

## Where to make changes

| Goal | Entry point |
|---|---|
| Change the opening counter or final salvo | [Battle orders](../tools/world-viewer/examples/ward/battle.rs) specify a caster, target, release tick and spell. Combat alone owns damage, blocks, healing and interruptions. |
| Attach a cast to a prop | [Pose](../tools/world-viewer/examples/ward/pose.rs) solves the elbow, uses the wrist as the grip and transforms the staff tip into world space. The [armour batches](../tools/world-viewer/examples/ward/company.rs) use those same transforms. |
| Add a shield or a directed beam | [Magic](../tools/world-viewer/examples/ward/magic.rs) builds recipes once. Projectiles keep their release point. Continuous beams follow the palm. Shields intercept across their face. Unblocked hits leave slope-aligned frost or molten cracks, while blocked hits shed sparks. |
| Change a camera or the sound of a spell | [Shots](../tools/world-viewer/examples/ward/shots.rs) supplies both the view and the listener. [Sound](../tools/world-viewer/examples/ward/sound.rs) positions events at tick boundaries, 400 stereo sample frames per tick at 48 kHz. |
| Reuse the runtime features | See [stance and reach](ANIMATION.md#planted-stance-and-grips) and [casting from moving characters](VFX.md#casting-from-moving-characters). |

## Reproduce the reel and checks

From the repository root, use a graphics adapter, FFmpeg with libx264, AAC and drawtext, FFprobe, Python 3, DejaVu fonts and Rust.

```sh
tools/ward-reel.sh
tools/ward-encode.sh
tools/ward-bench.sh
cargo test --locked -p gw-scene --lib stance::
cd tools/world-viewer
cargo test --locked --example ward
cargo test --locked --lib vfx::
cargo test --locked --test effects
```

The capture streams 840 rendered frames at 1600 × 1000 directly to FFmpeg. The mixer exports 1,344,000 stereo sample frames. FFmpeg adds the title and fades. The two distribution files in `captures/ward` contain the same 28 seconds. The smaller version uses 512 × 320 at 20 fps. Both are checked for duration, start time, format and complete decoding.

The benchmark samples the same 120 Hz simulation at 24 fps, writing one JSON summary and one JSONL trace per profile. It checks all 672 snapshots per run against the other runs. The tests also check cancelled orders, unique results, planted feet, limb lengths, cue overflow and the return to a single ambient system.

## Local results

The three profiles agreed on 94 attack resolutions, including 23 blocks. Four casts were interrupted before release, seven healing spells fired and the final wave defeated sixteen opponents. No protected particle or cast was refused. This checks admission and timing. It cannot guarantee that every effect is visible behind geometry.

The live window responds to sustained frame time changes. Fixed runs disable this adaptation. The measurements below include CPU submission and GPU completion in a development build, exclude the first frame, and omit image readback, video encoding and live audio. The film uses an offline clock.

Measured on 15 December 2026 with Linux, AMD Radeon integrated graphics, RADV Rembrandt, Mesa 26.0.8 and Vulkan.

| Profile | Resolution | Median | p95 | p99 | Peak live CPU particles | Dropped CPU particles |
|---|---|---:|---:|---:|---:|---:|
| High | 1280 × 800 | 26.07 ms | 35.19 ms | 38.39 ms | 4,951 | 0 |
| Low | 640 × 400 | 9.93 ms | 13.78 ms | 14.30 ms | 405 | 33,373 |
| Low with reduced motion | 640 × 400 | 10.33 ms | 11.85 ms | 12.16 ms | 85 | 0 |

Low constrains the CPU pool to 512 particles. Both tiers reserve 64 cast slots and 192 particles for primary cues. Low refused decorative emissions under pressure. Reduced motion skips them before allocation. GPU ash uses a separate budget. The changing number of spark contacts never affects combat.
