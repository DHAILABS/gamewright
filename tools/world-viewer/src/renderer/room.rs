//! How much room the system leaves this program on the card.
use super::w;

/// Bytes that may be on the card, and are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room { pub budget: u64, pub used: u64 }

/// It takes a moment the first time, so ask on another thread. None where the system does not say.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn card_room(info: &w::AdapterInfo) -> Option<Room> {
    use std::sync::Mutex;
    use windows::{Win32::Graphics::Dxgi::*, core::Interface};
    /// The card by its maker's numbers.
    struct Known([u32; 2], IDXGIAdapter3);
    // SAFETY: DXGI's adapters may be asked from any thread, and the lock lets in one at a time.
    unsafe impl Send for Known {}
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let numbers = [info.vendor, info.device];
    let mut known = KNOWN.lock().ok()?;
    if known.as_ref().is_none_or(|k| k.0 != numbers) {
        // SAFETY: plain calls whose results own what they point to.
        let found = unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            (0..).map_while(|i| factory.EnumAdapters1(i).ok())
                .find(|a| a.GetDesc1().is_ok_and(|d| [d.VendorId, d.DeviceId] == numbers))?
        };
        *known = Some(Known(numbers, found.cast().ok()?));
    }
    let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: `said` outlives the call that fills it.
    unsafe { known.as_ref()?.1.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut said) }.ok()?;
    Some(Room { budget: said.Budget, used: said.CurrentUsage })
}
/// AMD's driver says it for all programs together. Its own share of the main memory does not count.
#[cfg(target_os = "linux")]
pub(crate) fn card_room(info: &w::AdapterInfo) -> Option<Room> {
    if info.device_type != w::DeviceType::DiscreteGpu { return None; }
    let device = std::fs::read_dir("/sys/class/drm").ok()?.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD")).map(|e| e.path().join("device"))
        .find(|p| [("vendor", info.vendor), ("device", info.device)].iter().all(|(name, number)| {
            std::fs::read_to_string(p.join(name)).is_ok_and(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16) == Ok(*number))
        }))?;
    let read = |name: &str| std::fs::read_to_string(device.join(name)).ok()?.trim().parse().ok();
    Some(Room { budget: read("mem_info_vram_total")?, used: read("mem_info_vram_used")? })
}
#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn card_room(_: &w::AdapterInfo) -> Option<Room> { None }
