# Native Android games

[Download The Tide Vault for ARM64](media/tide-vault-arm64.apk) (656 KB) or [watch the Android 13 walkthrough](media/tide-vault-android.mp4) (896 KB, silent). This is a development APK signed with a local Android debug certificate. The app requests no Android permissions. It runs offline.

![The Tide Vault in landscape on the Android emulator](media/tide-vault-android.png)

## Play

Use an ARM64 device with Android 8.0 or later and OpenGL ES 3.0. The build was exercised on an Android 13 x86-64 emulator. Physical phones still need testing. If you have multiple devices attached, select one with `adb -s SERIAL`.

```sh
adb install docs/media/tide-vault-arm64.apk
adb shell am start -n dev.gamewright.tide/dev.gamewright.Player
```

| Control | Action |
|---|---|
| Slide on the left | Move. Drag farther to run. |
| Drag on the right | Turn and look up or down. |
| Speaker | Toggle pickup and completion chimes. Sound starts muted. |
| Pause | Resume, restart or watch a run. |
| Watch run | Play the route through the live game. Play yourself restarts at the entrance. |

Collect all three astrolabes, wait for the gate to rise and walk through it. Rotation keeps the current run. Returning from the home screen opens the pause menu. Android can reclaim an app process under memory pressure. These games keep progress in memory only.

## Build an APK

Use a current Rust toolchain, Python 3, a JDK, the Android SDK and the Android NDK. The tested host was Linux with JDK 21, Android platform 37, build tools 37.0.0 and NDK 27.3.13750724. The builder targets API 35 with a minimum of 26. Install the Android platform, build tools and platform tools in your SDK and set `ANDROID_HOME`. Set `JAVA_HOME` if the JDK tools are outside your path. The packager selects the newest installed NDK or uses `ANDROID_NDK_HOME`. No Gradle wrapper or Android Studio project is needed.

From the repository or extracted SDK root, run

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo run --locked -- new --android terrace
cargo run --locked -- project terrace
cargo run --locked --manifest-path terrace/Cargo.toml -- --check terrace/route.json
cargo run --locked -- android terrace/Cargo.toml terrace.apk --label Terrace
cargo run --locked -- android crates/web/Cargo.toml vault.apk --example tide --label "The Tide Vault" --id dev.gamewright.tide
```

With `gw` on your path use `gw android PROJECT/Cargo.toml NEW.apk`. Choose a new filename. By default the APK carries both ARM64 and x86-64. Use `--abi arm64-v8a` or `--abi x86_64` to build a single architecture. Set `--id` to a unique application ID and `--label` for the launcher name. The JSON report gives the ID, ABIs, byte count, SHA-256 and signature type.

Build trusted Cargo projects. The [packager](../tools/android_package.py) builds the Rust cdylib for each target with the project lockfile. It checks the JNI export, compiles the Java activity, bundles resources and dependency notices, aligns the archive, signs it and verifies the signature before writing the APK. It uses the conventional local `~/.android/debug.keystore` and creates one if absent. A rebuild signed on a different machine can have a different certificate. Give it a distinct application ID to install alongside the existing game.

## How it works

The [starter](../crates/gw/templates/web/lib.rs) and [vault](../crates/web/examples/tide.rs) implement the same `gw_web::Game` interface described in the [portable game guide](WEB.md#port-a-game). Both `gw new --web` and `gw new --android` produce a game that can target either platform. Edit `src/lib.rs` and `route.json` to change the generated game and its native regression test.

The [Android activity](../tools/android/Player.java) handles lifecycle, multi-pointer input, the HUD and SoundPool. One GL thread owns the [Rust session](../crates/web/src/android.rs). It advances the game, draws meshes, lights, a mirrored floor and particles through OpenGL ES, then sends HUD changes over JNI. It rebuilds the GPU resources when Android recreates the surface. The browser and native renderer share the same [GLSL shaders](../crates/web/shaders) and scene data. The APK contains native libraries and DEX bytecode. It has no WebView or WebAssembly dependency.

This path covers portable triangle-based 3D games. Existing desktop games that use winit, native device APIs or the full desktop rendering pipeline still need a portable host. Store distribution, production signing, process-death restoration, physical hardware qualification and iOS remain open.

## Reproduce the Android checks

Use a dedicated x86-64 emulator with a portrait phone profile, a working OpenGL ES 3 context and the default display scaling. Build the two-architecture `vault.apk` above. Substitute the device serial from `adb devices`. The test installs or updates the app, sends touch gestures, briefly visits the launcher, changes rotation and restores the original rotation setting.

```sh
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example tide -- --frames 18 --fps 1 --trace native.jsonl
python3 -B tools/test_android.py vault.apk --serial emulator-5554 --trace native.jsonl --out android-frames
```

The [test](../tools/test_android.py) verifies the signature and ABI, compares an Android Rust test executable with the desktop trace, then drives the installed app through a touch pickup, audio toggle, background and resume, rotation, walkthrough, escape and restart. Omit `--trace` to test just the APK. The SDK packager also accepts `python3 -B tools/alpha_sdk.py --verify --android` to exercise both APK builds in an extracted SDK.

On 15 December 2026 the Android 13 emulator matched all 18 one-second desktop checkpoints for position, pickup count, gate opening and escape. The installed vault retained its first pickup across graphics recreation. The generated beacon game reached its finish screen using three touch swipes. The ARM64 build passed binary and signing checks. Speaker output, performance and thermal behavior on a physical handset are unmeasured.
