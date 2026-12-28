//! When the graphics driver restarts, the card is lost and nothing can be drawn any more. wgpu
//! then waits for itself for ever (24.0: a failed submit destroys its resources while it still
//! holds them), so the program says what happened and ends here, from a thread of its own.
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    thread::Builder,
    time::Duration,
};

/// What the program ends with.
pub const CODE: i32 = 74;
/// The last steps have this long. After it the program ends without them.
const LIMIT: Duration = Duration::from_secs(6);

type Steps = Box<dyn FnOnce() + Send>;
static LAST: Mutex<Option<Steps>> = Mutex::new(None);

/// What a game still does when the card is lost, such as telling the player. It runs beside the
/// threads that draw, which may stand still, and must not use the card or wait for them.
pub fn before_end(steps: impl FnOnce() + Send + 'static) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(steps));
}

/// End the program if this device is lost.
pub(crate) fn watch(device: &wgpu::Device, info: &wgpu::AdapterInfo) {
    let card = format!("{}, {:?}, {} {}", info.name, info.backend, info.driver, info.driver_info);
    // wgpu calls this before it waits for itself, with a lock held: nothing of wgpu in here.
    device.set_device_lost_callback(move |reason, why| {
        if let Some(line) = line(reason, &why, &card) { end(line); }
    });
}

/// The line for the log. None if the program let go of the device itself.
fn line(reason: wgpu::DeviceLostReason, why: &str, card: &str) -> Option<String> {
    match reason {
        wgpu::DeviceLostReason::Unknown => Some(format!("The graphics card was lost ({why}). {card}. The program ends.")),
        wgpu::DeviceLostReason::Destroyed => None,
    }
}

/// The driver does not come back from a call (`crate::standing`).
pub(crate) fn stands(step: &str) {
    end(format!("The graphics driver did not come back from {step}. The program ends."));
}

fn end(line: String) {
    static ENDING: AtomicBool = AtomicBool::new(false);
    if ENDING.swap(true, Ordering::SeqCst) { return; }
    let clock = Builder::new().spawn(|| { std::thread::sleep(LIMIT); stop() });
    let steps = Builder::new().spawn(move || {
        eprintln!("{line}");
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(last) = last { let _ = catch_unwind(AssertUnwindSafe(last)); }
        stop()
    });
    if clock.is_err() || steps.is_err() { stop(); }
}

/// End at once. An ordinary exit runs the driver's own tidying up, which may wait for the card.
#[cfg(windows)]
fn stop() -> ! {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn TerminateProcess(process: *mut std::ffi::c_void, code: u32) -> i32;
    }
    // SAFETY: the handle is this process's own and needs no closing.
    unsafe { TerminateProcess(GetCurrentProcess(), CODE as u32) };
    std::process::abort()
}
#[cfg(unix)]
fn stop() -> ! {
    unsafe extern "C" {
        fn _exit(code: i32) -> !;
    }
    // SAFETY: it takes a number and does not come back.
    unsafe { _exit(CODE) }
}
#[cfg(not(any(windows, unix)))]
fn stop() -> ! { std::process::exit(CODE) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, time::Instant};
    use wgpu::DeviceLostReason::{Destroyed, Unknown};

    #[test]
    fn only_a_lost_card_ends_the_program() {
        assert_eq!(line(Destroyed, "", "A card"), None);
        let said = line(Unknown, "Parent device is lost", "A card, Vulkan").unwrap();
        assert!(said.contains("Parent device is lost") && said.contains("A card, Vulkan"));
    }

    /// Run `program` below in a process of its own: its exit code, its words and its seconds.
    fn run(last: &str) -> (Option<i32>, String, f32) {
        let start = Instant::now();
        let ran = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lost::tests::program", "--ignored", "--nocapture"])
            .env("GW_TEST_LAST_STEPS", last)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr);
        (ran.status.code(), said, start.elapsed().as_secs_f32())
    }
    #[test]
    fn a_program_that_stands_still_ends_after_its_last_steps() {
        for last in ["short", "broken"] {
            let (code, said, seconds) = run(last);
            assert_eq!(code, Some(CODE), "{said}");
            assert_eq!(said.matches("The graphics card was lost (test)").count(), 1, "{said}");
            assert!(said.contains("last steps") && seconds < LIMIT.as_secs_f32(), "{seconds} s: {said}");
        }
        let (code, said, seconds) = run("endless");
        assert_eq!(code, Some(CODE), "{said}");
        assert!(seconds >= LIMIT.as_secs_f32() && seconds < LIMIT.as_secs_f32() + 5., "{seconds} s: {said}");
    }
    #[test]
    fn a_device_the_program_lets_go_ends_nothing() {
        let (code, said, _) = run("none");
        assert!(code == Some(0) && said.contains("1 passed") && !said.contains("last steps"), "{said}");
    }

    #[test]
    #[ignore = "run by the tests above, it ends its process"]
    fn program() {
        let last = std::env::var("GW_TEST_LAST_STEPS").unwrap_or_default();
        let steps = last.clone();
        before_end(move || {
            eprintln!("last steps");
            match steps.as_str() {
                "broken" => panic!("a last step broke"),
                "endless" => loop { std::thread::park(); },
                _ => {}
            }
        });
        // What the callback of `watch` does with each reason.
        let lost = |reason| if let Some(line) = line(reason, "test", "no card") { end(line); };
        lost(Destroyed);
        std::thread::sleep(Duration::from_millis(200));
        if last == "none" { return; }
        lost(Unknown);
        lost(Unknown);
        // As the thread that draws.
        loop { std::thread::park(); }
    }
}
