//! Not part of wgpu. Two measurements for the Mac, off unless asked for, one setting, and the
//! transfer buffers that are used again.
use objc::{msg_send, sel, sel_impl};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};

/// `GW_PIPELINE_TRACE=1` splits the time of each program into its parts:
/// `write` turns the module into Metal text, `library` is Metal reading that
/// text, `pipeline` is making the program for the graphics card.
pub(super) fn pipeline_trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("GW_PIPELINE_TRACE").is_ok_and(|v| v == "1"))
}

fn gpu_trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("GW_GPU_TRACE").is_ok_and(|v| v == "1"))
}

/// `GW_GPU_TRACE=1` writes one line per submit once the graphics card is done.
/// Gamewright: one native buffer spans the submit, so busy and span coincide.
/// Needs macOS 10.15. For cards without timestamp queries.
pub(super) fn time_submit(raw: &metal::CommandBufferRef) {
    static SUBMIT: AtomicU64 = AtomicU64::new(0);
    if !gpu_trace() {
        return;
    }
    let submit = SUBMIT.fetch_add(1, Ordering::Relaxed);
    let done = block::ConcreteBlock::new(move |b: &metal::CommandBufferRef| {
        let from: f64 = unsafe { msg_send![b, GPUStartTime] };
        let to: f64 = unsafe { msg_send![b, GPUEndTime] };
        if to > from {
            let ms = (to - from) * 1000.;
            eprintln!(
                "GW_GPU submit={submit} buffers=1 busy_ms={ms:.2} span_ms={ms:.2} end_s={to:.4}"
            );
        }
    })
    .copy();
    raw.add_completed_handler(&done);
}

/// macOS compiles for one program on few threads at a time unless it is asked for more. From
/// macOS 13.3; an older one is left as it is.
pub(super) fn compile_on_every_thread(device: &metal::DeviceRef) {
    unsafe {
        let knows: objc::runtime::BOOL =
            msg_send![device, respondsToSelector: sel!(setShouldMaximizeConcurrentCompilation:)];
        if knows != objc::runtime::NO {
            let _: () = msg_send![device, setShouldMaximizeConcurrentCompilation: objc::runtime::YES];
        }
    }
}

/// wgpu-core makes a buffer for every `Queue::write_buffer` and frees it when the card is done.
/// On a Mac each of them is a call into the kernel at both ends, and new pages for every write in
/// between. They are kept here for the next write of about that size instead.
#[derive(Default)]
pub(super) struct Transfers {
    kept: Vec<metal::Buffer>,
    bytes: u64,
}
unsafe impl Send for Transfers {}

/// Larger ones carry a place's pictures and models while it loads. They go back at once.
const LARGEST: u64 = 4 << 20;
/// What may lie unused. Three pictures on their way want some 3 MB each.
const KEPT: u64 = 32 << 20;

impl Transfers {
    /// Only buffers that the processor writes and the card copies from. No other use has them, so
    /// one is like another.
    pub(super) fn serves(usage: crate::BufferUses, size: u64) -> bool {
        usage == crate::BufferUses::MAP_WRITE | crate::BufferUses::COPY_SRC && size <= LARGEST
    }
    /// The length one is made with, so that the next write of a like size finds it.
    pub(super) fn length(size: u64) -> u64 {
        size.max(256).next_power_of_two()
    }
    pub(super) fn take(&mut self, size: u64) -> Option<metal::Buffer> {
        let length = Self::length(size);
        let i = self.kept.iter().rposition(|b| b.length() == length)?;
        self.bytes -= length;
        Some(self.kept.swap_remove(i))
    }
    /// The card is done with it: wgpu-core frees nothing earlier.
    pub(super) fn keep(&mut self, buffer: metal::Buffer) {
        self.bytes += buffer.length();
        self.kept.push(buffer);
        while self.bytes > KEPT {
            self.bytes -= self.kept.remove(0).length();
        }
    }
}
