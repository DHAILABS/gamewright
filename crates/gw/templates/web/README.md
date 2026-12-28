# __NAME__

Walk up to all three lights. Use WASD to move, drag to look and R to restart. On touch displays slide your left thumb to move and drag with your right thumb to look.

Run these commands here, with the Gamewright CLI on your path.

```sh
rustup target add wasm32-unknown-unknown
gw project .
cargo run --locked -- --check route.json
gw web Cargo.toml play.html
```

Open `play.html` directly. Choose a fresh filename for each export. Change `SPOTS` in `src/lib.rs` to move the beacons. Edit `route.json` to give the native test the new sequence of local X and Z movements at 60 ticks per second. Forward is negative Z. The project uses local paths to the engine in `Cargo.toml`.

## Native Android

The same project also builds with `gw android Cargo.toml play.apk`. Install the ARM64 and x86-64 Android Rust targets, JDK 17 or later, Android SDK and NDK and Python 3. Set `ANDROID_HOME` and optionally `ANDROID_NDK_HOME`. Use `gw android --help` for application ID, label and ABI options. The resulting APK is signed with a local debug certificate for testing. Use `adb install play.apk` on your test device. Drag on the left to move and on the right to look. Pause to restart.
