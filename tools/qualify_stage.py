"""Exercise the desktop API through an installed CLI in disposable projects."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zipfile


def verify_movie(path, frames):
    streams = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", path]))["streams"]
    video, audio = streams
    assert video["codec_name"] == "h264" and int(video["nb_frames"]) == frames
    assert audio["codec_name"] == "aac" and audio["sample_rate"] == "48000" and audio["channels"] == 2
    assert all(abs(float(s["duration"]) - 6.) < 0.001 for s in streams)
    pcm = subprocess.check_output(["ffmpeg", "-v", "error", "-i", path, "-map", "0:a", "-f", "s16le", "-"])
    assert len(pcm) >= 288000 * 4
    for second in range(6):
        chunk = pcm[second * 192000:(second + 1) * 192000]
        left, right = zip(*struct.iter_unpack("<hh", chunk))
        assert max(left) > 1000 and max(right) > 1000 and left != right


def qualify(gw, base, render, window, export, video=False):
    def invoke(*args, project=base, fail=False, error=None):
        result = subprocess.run([gw, *args], cwd=project, text=True, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE)
        if (result.returncode != 0) != fail:
            raise RuntimeError(f"{args} in {project}\n{result.stderr}\n{result.stdout}")
        if error is not None:
            assert error in result.stderr, result.stderr
        return result.stdout

    def query(*args, **kwargs):
        return json.loads(invoke(*args, **kwargs))

    for terms in ["mouse drag", "camera ray", "text baseline", "ground stone", "viewport 1008", "replay ticks",
                  "dynamic resolution", "wind weights", "ambient particles", "painted_auto_lod",
                  "bloom", "meshwright pivot", "replay video", "capture_audio"]:
        assert query("api", "--json", *terms.split())["results"], terms
    assert not query("api", "--json", "nonexistent-topic")["results"]
    doctor = query("doctor")
    native = doctor["native_export"]
    assert "x86_64-apple-darwin" in native["supported_targets"]
    if export:
        assert native["supported"], native
    sdk = Path(doctor["root"])
    if (sdk / "api.json").exists():
        symbols = query("api", "--json", "--symbols", "Rig", "zoom_at")["results"]
        assert any(s["path"].endswith("::Rig::zoom_at") for s in symbols)
    api = invoke("api").strip()
    summary = {}
    for flag in ["empty-3d", "top-down", "isometric", "third-person", "windmill", "tower-defense"]:
        project = base / flag
        query("new", "--" + flag, project)
        assert api == (project / "API.md").read_text().strip()
        manifest = (project / "Cargo.toml").read_text()
        assert 'channel = "stable"' in (project / "rust-toolchain.toml").read_text()
        assert 'rust-version = "1.95"' in manifest
        assert ".gw/engine/tools/world-viewer" in manifest and str(base) not in manifest
        assert "/.gw/" in (project / ".gitignore").read_text()
        if flag == "empty-3d":
            assert "Mesh" not in (project / "src/main.rs").read_text()
        if flag == "tower-defense":
            moved = base / "copy with spaces"
            shutil.copytree(project, moved, ignore=shutil.ignore_patterns(".gw", "target"))
            project = moved
            assert not (project / ".gw").exists()
        if export and flag == "windmill":
            # The very first build may need to resolve the starter's seeded lockfile.
            packed = query("export", "first.zip", project=project)
            assert packed["rendered"] and packed["cases"] == {"harbor": 4}
        result = query("check", project=project)
        assert result["passed"] and result["host"] == "stage"
        assert (project / ".gw/engine").is_symlink()
        cases = result["cases"]
        summary[flag] = {k: len(v["report"]["frames"]) for k, v in cases.items()}
        if flag == "tower-defense":
            last = cases["defend"]["report"]["frames"][-1]["state"]
            assert last["won"] and last["life"] == 3 and last["kills"] == 16
            assert cases["breach"]["report"]["frames"][0]["state"]["life"] == 0
            # The second click hits the top of the first tower. Its ground
            # intersection lies beyond the build pad, so it must use the ray.
            route = {"version": 2, "frames": [
                {"ticks": 1, "click": [376, 241]},
                {"ticks": 1, "click": [376, 192], "expect": {"/coins": 20, "/towers/0": 2}},
            ]}
            (project / "tower.json").write_text(json.dumps(route))
            assert query("run", "--", "--check", "tower.json", project=project)["passed"]
            route["frames"][-1]["expect"]["/coins"] = 99
            (project / "bad.json").write_text(json.dumps(route))
            assert not query("run", "--", "--check", "bad.json", project=project, fail=True)["passed"]
        elif flag == "windmill":
            states = cases["harbor"]["report"]["frames"]
            assert [f["state"]["angle"] for f in states] == [0, 90, 330, 120]
            if video:
                movie = project / "sail test.mp4"
                record = ("record", "--video", "harbor", movie.name, "--fps", "29", "--quality", "low")
                report = query(*record, project=project)
                assert report["passed"] and report["checkpoints"] == 4 and report["ticks"] == 360
                assert report["frames"] == 174 and report["audio_frames"] == 288000
                verify_movie(movie, 174)
                digest = hashlib.sha256(movie.read_bytes()).digest()
                invoke(*record, project=project, fail=True)
                assert hashlib.sha256(movie.read_bytes()).digest() == digest
                bad = {"version": 2, "frames": [{"ticks": 3, "expect": {"/angle": 0}}]}
                (project / "bad.json").write_text(json.dumps(bad))
                invoke("run", "--", "--capture", "bad.json", "failed.mp4", project=project,
                       fail=True, error='capture checkpoint failed at tick 3 in block 0 at "/angle". Expected 0, got 3')
                assert not (project / "failed.mp4").exists()
                assert not list(project.glob(".gw-capture-*"))
        else:
            assert cases["start"]["report"]["frames"][-1]["state"]["position"] != [0, 0, 0]
        if render:
            report = query("record", "shots", project=project)
            assert report["passed"]
            for i, case in enumerate(sorted(cases)):
                frames = sorted((project / "shots" / str(i)).glob("*.png"))
                assert len(frames) == summary[flag][case]
                hashes = set()
                for png in frames:
                    data = png.read_bytes()
                    assert data[:8] == b"\x89PNG\r\n\x1a\n"
                    w, h = struct.unpack(">II", data[16:24])
                    assert w * 10 == h * 16 and h >= 400
                    hashes.add(hashlib.sha256(data).digest())
                assert len(hashes) > 1
        if window and flag == "isometric":
            invoke("run", "--", "--smoke-window", "--target-fps", "30", "--save-input", "live.json", project=project)
            tape = json.loads((project / "live.json").read_bytes())
            state = tape["frames"][-1]["expect"][""]
            assert state["picked"] and state["position"] != [0, 0, 0]
            assert query("run", "--", "--check", "live.json", project=project)["passed"]
        if export and flag == "tower-defense":
            packed = query("export", "game.zip", project=project)
            assert packed["rendered"] and packed["cases"] == summary[flag]
            with zipfile.ZipFile(project / "game.zip") as game:
                assert any("notices/" in name for name in game.namelist())
                assert not any(".gw/engine" in name for name in game.namelist())
        print(flag, summary[flag], flush=True)

    # Simulate a project emitted by the older absolute-path generator.
    legacy = manifest.replace('exclude = [".gw/engine"]\n', '').replace(".gw/engine/", "/old/gamewright/")
    cargo = project / "Cargo.toml"
    cargo.write_text(legacy)
    assert query("bind", project=project)["migrated"]
    assert cargo.read_text() == manifest
    assert not query("bind", project=project)["migrated"]
    link = project / ".gw/engine"
    link.unlink()
    link.mkdir()
    invoke("bind", project=project, fail=True)
    assert link.is_dir() and not link.is_symlink()
    print("Migration, rebinding and directory protection passed.", flush=True)
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("gw", type=Path)
    parser.add_argument("--render", action="store_true")
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--export", action="store_true")
    parser.add_argument("--video", action="store_true", help="encode and decode a replay with FFmpeg and ffprobe")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="gw-stage-") as tmp:
        os.environ.setdefault("CARGO_TARGET_DIR", str(Path(tmp) / "target"))
        qualify(args.gw.resolve(), Path(tmp), args.render, args.window, args.export, args.video)
