# Drive a running game

Drive sends host events to the same handler as the player's window and reads the frame after the game paints its interface. It has no game actions, console, or remote network endpoint. A client can see everything on screen and operate the player, so use a private session.

## Start a session

1. Enable the Cargo feature `world-viewer/drive` in the game build. It is off by default. The desktop runner already owns a driver for live play. A custom runner needs the hooks below.
2. Set `GW_DRIVE` to an **absolute Unix socket path** or `stdio`. An unset or empty value disables the driver. With the feature off, `Drive` is zero-sized and ignores the environment.
3. Set `GW_DRIVE_DIR` to a private output directory for pictures. The driver creates the directory if needed. Without it, only `look` is unavailable.

For example, start a drive-enabled client in a shell with a private temporary directory. Substitute the game's executable and private profile options for `./game`.

```sh
umask 077
session=$(mktemp -d)
export GW_DRIVE="$session/player.sock" GW_DRIVE_DIR="$session/shots"
export GW_DRIVE_HIDDEN=1
./game &
```

The Unix socket has mode 0600. Use a directory only your account can access. The listener accepts one active controller at a time. It refuses to overwrite an existing path and removes its own socket on normal drop. After a crash, use a fresh session directory. Disconnecting cancels pending work and releases all agent-held keys and buttons on the next poll. Keep one connection open across a sequence.

For stdio, reserve stdin and stdout for the protocol and send logs to stderr. Run `python3 tools/drive.py --game ./game` and type one request per line. This launches a child with `GW_DRIVE=stdio`. On EOF the client closes stdin and terminates the child if it stays alive. Use a socket for an independently running game.

## Worked session

After startup, in the same shell, walk until the game reports a door nearby or 2 seconds elapse, interact and inspect the result. This example assumes a game exposing `near.door` and binding W and E. The client adds `v` and sequential IDs. It waits for each reply.

```sh
python3 tools/drive.py --socket "$GW_DRIVE" <<'REQUESTS'
{"cmd":"read"}
{"cmd":"look","width":800}
{"cmd":"do","steps":[{"kind":"key","key":"KeyW","action":"down"}],"until":{"path":"near.door","op":"==","value":true},"max_ms":2000}
{"cmd":"input","input":{"kind":"key","key":"KeyE","action":"press"}}
{"cmd":"look","name":"after.png","width":800}
{"cmd":"read"}
REQUESTS
```

For example, a successful movement reply could be

```json
{"v":1,"id":3,"ok":true,"reason":"condition","elapsed_ms":416,"facts":{"near":{"door":true}}}
```

For branching, import `connect` from `tools/drive.py` and inspect `client.call("read")`. Use `client.send(dict)` and `client.receive()` to send a stop while a script is running. Match replies by ID, including the interrupted script's own reply.

## Wire protocol v1

Every request and reply is one UTF-8 JSON object followed by a newline. The request requires `"v":1`, a string or number `id`, and a `cmd`. Use distinct IDs for concurrent requests. For example, `{"v":1,"id":7,"cmd":"read"}`. A reply includes `v`, `id`, `ok` and result fields, or `ok:false` and `error`. Unparseable or oversized lines have a null ID. Unknown commands, fields, actions, key codes and incompatible versions fail explicitly. The limit excluding newline is 65,536 bytes per request and 1 MiB per reply. Input and output are bounded. Read replies promptly. Backpressure can disconnect a stalled client.

The host consumes at most one request per poll. An input acknowledgement means the host queued the events for this tick. The next poll can observe their effects. A picture waits for the next completed frame. Only one picture can be pending.

### input

Set `input` to one object from the table. The same objects work as `do` steps. All coordinates are physical pixels of the **full current window**, with the origin at the top left. Relative movement is a raw device delta. It does not move the OS cursor.

| Kind | Example |
| --- | --- |
| Key | `{"kind":"key","key":"KeyW","action":"down"}` |
| Button | `{"kind":"mouse","button":"Left","action":"press"}` |
| Cursor | `{"kind":"move","x":560,"y":350}` |
| Raw motion | `{"kind":"relative","dx":4,"dy":-2}` |
| Wheel in lines | `{"kind":"wheel","x":0,"y":-1}` |
| Text through KeyEvent.text | `{"kind":"text","text":"Åsa"}` |
| IME commit | `{"kind":"ime","text":"こんにちは"}` |

Use winit `KeyCode` names such as `ArrowUp`, `ShiftLeft`, `Digit1`, `Enter` and `Escape`. Buttons use `MouseButton` names such as `Left`, `Right` and `Middle`. Actions are `down`, `up` and `press`. A press on a free control sends both transitions in one poll. For continuous movement hold across frames. Repeated key downs set `repeat`. Agent keys have `is_synthetic=false` because games commonly discard synthetic focus restoration. Printable key mapping assumes a US layout. For arbitrary Unicode use one text route per edit, 1–4096 UTF-8 bytes. The text route sends a pressed and released `Convert` key with the string on press, avoiding per-letter shortcuts.

### look

Optional fields are `name`, `width`, and `crop:[x,y,width,height]`. A name must begin with a non-dot and use only ASCII letters, digits, dot, underscore and hyphen, end in `.png` and fit in 128 bytes. Omit it to generate a name. Files are created exclusively. Paths, symlinks and overwrites are refused. Cropping happens before aspect-preserving resizing. Both output dimensions must be 1–8192, with at most 16,777,216 pixels. Without a width the crop keeps its window width.

The result gives `path`, `frame`, PNG `size:[w,h]`, full `window:[w,h]` and `crop`. For a point `(u,v)` in the PNG send `x = crop[0] + u * crop[2] / size[0]` and similarly for y. For example, the centre of a 560×350 preview of an uncropped 1120×700 window is at (560,350) in input coordinates. Check the window size again after a resize. Capture reads the engine's composed color target, including the HUD. OS chrome, native dialogs and the hardware cursor are outside that target. Readback and PNG encoding incur work only on request.

### read

Returns `frame` (completed frames since startup), `window`, `focused`, `facts` and optional `controls` from the game. `frame_ms` has `median`, nearest-rank `p95` and `samples` over intervals ending in the last second. Both statistics are null until there is an interval. These are wall-clock intervals including stalls. Only expose public facts and semantic labels. Keep private fields, tokens and credentials out of both.

### do and stop

`do` requires 1–256 `steps` and `max_ms`. A step can also be `{"kind":"wait","ms":300}`. Durations are integers from 1 through 86,400,000 ms. Inputs run in order until a wait. `every_ms` repeats the sequence from the start of each cycle without overlap or bursts of missed cycles. No repeat runs more than once per poll. Without repeat or a condition, the script ends on the poll after its last input or when its final wait expires. With `until` it keeps its final state until the condition or time limit.

```json
{"v":1,"id":"walk","cmd":"do","max_ms":5000,"every_ms":400,"steps":[{"kind":"key","key":"KeyW","action":"down"},{"kind":"wait","ms":200},{"kind":"key","key":"KeyW","action":"up"}],"until":{"any":[{"path":"door","op":"exists"},{"all":[{"path":"player.x","op":">=","value":8},{"path":"busy","op":"==","value":false}]}]}}
```

Conditions are checked before the first step and every poll, including waits. Use a dotted path (array indices are decimal segments), `op` and `value`. Operators are `== != < <= > >=` or `exists` without a value. Ordering compares numbers or strings of the same type. Missing paths always fail, including `!=`. A present null satisfies `exists`. Nest nonempty `any` and `all` lists.

The script's ID receives `reason` (`complete`, `condition`, `timeout`, `replaced` or `stopped`), `elapsed_ms` and final `facts` sampled at the stopping poll. The host releases controls acquired by that script. The deadline uses monotonic time and takes effect at the first poll at or past the limit. A valid new `do` replaces the previous script. `{"v":1,"id":9,"cmd":"stop"}` interrupts it and gets its own acknowledgement. Release separately held manual controls with `up` or disconnect.

## Migrate an ApplicationHandler

Keep one `world_viewer::drive::Drive` across menus and play. Initialize it once with `Drive::from_env()?`. Implement `Facts` on game state, separate from the driver. Supply `fn facts(&self) -> serde_json::Value` and optionally `fn controls(&self) -> Option<world_viewer::panel::semantics::Tree>`. The latter defaults to `None`.

Move existing window and device match bodies into inherent methods. Import `world_viewer::host::{WindowEvent, KeyEvent, DeviceEvent, Event}` for those methods and editing helpers. The trait callback still accepts winit's original window event. Convert exactly once, including when forwarding between screens. Raw device events already have the host type.

```rust
fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, raw: winit::event::WindowEvent) {
    let event = WindowEvent::from(raw);
    if self.drive.enabled() && matches!(event, WindowEvent::RedrawRequested) { return; }
    if self.drive.allow_window_event(&event) { self.input(el, event); }
}

fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, raw: DeviceEvent) {
    self.device(raw);
}

fn about_to_wait(&mut self, el: &ActiveEventLoop) {
    // Keep existing service work and normal scheduling when disabled.
    if !self.drive.enabled() || el.exiting() { return; }
    let now = Instant::now();
    if now >= self.next {
        self.next = now + Duration::from_millis(16);
        for e in self.drive.poll(&self.game) {
            match e {
                Event::Window(e) => self.input(el, e),
                Event::Device(e) => self.device(e),
            }
        }
        if !el.exiting() { self.input(el, WindowEvent::RedrawRequested); }
    }
    el.set_control_flow(ControlFlow::WaitUntil(self.next));
}
```

Initialize `next` to `Instant::now()`. Apply the native-event filter before any focus cleanup. It records real focus and suppresses focus resets or conflicting key and button events while the driver holds controls. Feed polled events directly into the shared methods. Keep simulation running without focus. For hidden, minimized or occluded windows skip surface acquisition and render to the same offscreen target with the same HUD. Preserve the last nonzero physical size. After composing each frame, call `self.drive.after_frame(&display.renderer, size)` once. For CPU rendering or a custom compositor use `self.drive.after_pixels(&rgba, size)` with the final RGBA image instead. See `src/desktop/prepared.rs` and `src/desktop.rs` under `tools/world-viewer`.

The desktop runner honors `GW_DRIVE_HIDDEN=1` only with an active driver. It still creates a window and needs a display and graphics adapter. For a custom host set visibility at window creation and schedule frames directly from the timer. Do not rely on compositor redraws. A hidden window does not mute audio or isolate game data. Before initializing game services, point saves, settings, logs, caches and credentials at a fresh private profile directory (0700 on Unix), use a test account if needed, and skip opening the audio device or select the game's silent backend. Keep simulation clocks independent of audio callbacks. The driver cannot select those game-specific services.
