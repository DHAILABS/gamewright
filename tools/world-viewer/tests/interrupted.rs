//! Kill only a test-owned helper at a known point inside checkpoint publication.
use anyhow::{Result, ensure};
use serde::{Serialize, Serializer, ser::SerializeSeq};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

struct Interrupted;
impl Serialize for Interrupted {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(2))?;
        seq.serialize_element(&"writing".repeat(8192))?;
        // The partial now exceeds BufWriter capacity. Parent waits for this
        // marker before killing the helper, independent of machine speed.
        fs::write("barrier", b"pending").map_err(serde::ser::Error::custom)?;
        std::thread::sleep(Duration::from_secs(15));
        seq.serialize_element("too late")?;
        seq.end()
    }
}

#[test]
fn interrupted_save_resumes_pending_action() -> Result<()> {
    if std::env::var_os("GW_INTERRUPT_WRITER").as_deref()
        == Some(std::env::current_dir()?.as_os_str())
    {
        return Ok(gamewright::save::publish(
            Path::new("slot.json"),
            &Interrupted,
        )?);
    }
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let run = |dir: &str, args: &[&str]| -> Result<()> {
        let out = Command::new(env!("CARGO_BIN_EXE_room"))
            .current_dir(root)
            .args(["--demo", "--verify-only", "--out", dir])
            .args(args)
            .output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    };
    run("before", &["--checkpoint", "50"])?;
    fs::copy(
        root.join("before/checkpoint-50.json"),
        root.join("slot.json"),
    )?;
    let original = fs::read(root.join("slot.json"))?;
    let value: serde_json::Value = serde_json::from_slice(&original)?;
    ensure!(value["room"]["doors"]["entrance"]["pending"]["remaining"] == 7);
    let mut child = Command::new(std::env::current_exe()?)
        .current_dir(root)
        .args(["--exact", "interrupted_save_resumes_pending_action"])
        .env("GW_INTERRUPT_WRITER", root.canonicalize()?)
        .spawn()?;
    let start = Instant::now();
    while !root.join("barrier").exists() && start.elapsed() < Duration::from_secs(10) {
        ensure!(child.try_wait()?.is_none(), "writer exited before barrier");
        std::thread::sleep(Duration::from_millis(5));
    }
    child.kill()?;
    let status = child.wait()?;
    ensure!(
        !status.success() && root.join("barrier").exists(),
        "writer did not reach publication"
    );
    let partial = root.join(format!(".gw-{}-0.partial", child.id()));
    ensure!(partial.metadata()?.len() > 8192 && fs::read(root.join("slot.json"))? == original);
    run("after", &["--resume", "slot.json", "--checkpoint", "51"])?;
    let rows = |dir: &str| fs::read_to_string(root.join(dir).join("recording.jsonl"));
    ensure!(
        rows("before")?
            .lines()
            .skip(51)
            .eq(rows("after")?.lines().skip(1))
    );
    let newer: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("after/checkpoint-51.json"))?)?;
    gamewright::save::publish(&root.join("slot.json"), &newer)?;
    run("again", &["--resume", "slot.json"])?;
    ensure!(
        rows("before")?
            .lines()
            .skip(52)
            .eq(rows("again")?.lines().skip(1))
    );
    Ok(())
}
