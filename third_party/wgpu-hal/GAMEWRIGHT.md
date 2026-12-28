# wgpu-hal 24.0.4 with four fixes, a setting and two measurements

Copied from crates.io without its examples and tests. The first fix is in
`src/metal/device.rs`: shader libraries, render pipelines and compute pipelines
are compiled on a clone of the Metal device, after its lock has been released.
Upstream holds the lock for the whole compile, so creating any buffer, or writing
one through the queue, waits on every other thread. On a Mac with an empty shader
store that froze the loading picture for minutes. An `MTLDevice` may be used from
several threads at once.

The second fix is in `src/vulkan`: buffers and textures of 1 MB or more, except
temporary ones, have a memory allocator with a lock of its own. Upstream holds one
lock while the driver finds memory, which takes some ten milliseconds for a large
picture, and every small write from the drawing thread waited behind it.

The third fix is in `src/metal`. On AMD Macs the driver leaks a resource manager
for each additional render command buffer encoded before the first is committed.
`record.rs` keeps each HAL buffer as an independent list of commands. Only
`Queue::submit` in `mod.rs` knows their execution order. It hands them to
`command.rs` in that order and commits one Metal command buffer for the submit.
This includes pending writes. A submit without work still signals its fence.

wgpu-core records a Pre Pass after its pass and places it before the pass in
the submitted list. Metal barriers do nothing, so a Pre Pass with only barriers
adds no commands. A clear or query reset runs at its position in that list,
before the pass. Labels have no bearing on the order. The lists own their
arguments and share immutable bind group and pipeline data created in
`device.rs`. Discarding a list drops its commands without touching Metal encoders.

The fourth fix is in `src/metal/gamewright.rs` (`Transfers`), called from `create_buffer` and
`destroy_buffer`. wgpu-core makes a buffer for every write through the queue and frees it when
the card is done. On a Mac both ends are calls into the kernel, and the pages in between are new
each time. Buffers of up to 4 MB that the processor writes and the card copies from are kept for
the next write of a like size, 32 MB of them at most.

The setting is Metal's `shouldMaximizeConcurrentCompilation` (macOS 13.3), turned on for
each device, because the engine compiles several programs at once.

The measurements are for Metal only and off by default. They live in
`src/metal/gamewright.rs`, with calls from `device.rs` and from `submit` in `mod.rs`:

- `GW_PIPELINE_TRACE=1` also writes `GW_METAL` lines: the time to write the Metal
  text and to compile it (`library_ms`), per shader stage, and the time to make
  the program for the card (`pipeline_ms`).
- `GW_GPU_TRACE=1` writes one `GW_GPU` line per submit with the time the card was
  busy. With one Metal command buffer, `busy_ms` and `span_ms` coincide. It works
  on cards that offer no timestamp queries.

To use it, the workspace that builds the program needs this in its `Cargo.toml`:

```toml
[patch.crates-io]
wgpu-hal = { path = "../../third_party/wgpu-hal" }
```

When upgrading wgpu, keep the Metal submission fix until the new backend also
avoids encoding multiple render command buffers before committing the first.
