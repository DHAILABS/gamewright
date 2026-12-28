"""Render a trusted, previously qualified standalone game without rebuilding it."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile


def verify(archive, output):
    report = json.loads(archive.with_suffix(".json").read_bytes())
    if (report["archive"] != archive.name or not report["complete"] or report["ticks"] != 618
            or hashlib.sha256(archive.read_bytes()).hexdigest() != report["sha256"]):
        raise ValueError("expected a verified game with a matching checksum")
    output.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        with zipfile.ZipFile(archive) as zipped:
            for name in zipped.namelist():
                if name not in {"play", "play.exe", "route.json", "NotoSans.txt", "NotoOther.txt",
                                "sha256.json", "README.md"}:
                    raise ValueError(f"unknown archive entry {name}")
            zipped.extractall(work)
        binary = work / ("play.exe" if (work / "play.exe").exists() else "play")
        binary.chmod(0o755)
        cmd = [binary, "--check", "route.json"]
        cpu = json.loads(subprocess.check_output(cmd, cwd=work, timeout=60))
        state = json.loads(subprocess.check_output([*cmd, output.resolve()], cwd=work, timeout=900))
        if (cpu != state or not state["passed"] or len(state["frames"]) != 8
                or not state["frames"][-1]["state"]["complete"]):
            raise ValueError("CPU and graphics routes must reach the same state at every checkpoint")
    hashes = {}
    for i in range(8):
        path = output / f"{i:02}.png"
        data = path.read_bytes()
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            raise ValueError(f"not an image at checkpoint {i}")
        hashes[path.name] = hashlib.sha256(data).hexdigest()
    if len(set(hashes.values())) != 8:
        raise ValueError("expected eight distinct frames")
    result = dict(archive=archive.name, sha256=report["sha256"], images=hashes, states=state["frames"])
    (output / "result.json").write_text(json.dumps(result, indent=2))
    print("All eight frames are distinct and match the CPU route.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    verify(args.archive, args.output)
