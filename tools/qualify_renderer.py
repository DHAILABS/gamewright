#!/usr/bin/env python3
"""Exercise one native graphics backend in a clean checkout without game assets."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import subprocess
import tempfile

from showcase_metrics import measure

ROOT = Path(__file__).resolve().parents[1]
VIEW = ROOT / "tools/world-viewer"
TESTS = {
    "effects": ["material_decals_use_linear_maps_and_rebind_live_layers",
                "volume_depth_respects_painted_holes_with_and_without_msaa"],
    "lighting": ["lens_history_focus_and_cuts", "live_gpu_trace_tracks_optional_passes_per_draw",
                 "screen_space_indirect_tracks_visible_emission",
                 "trimmed_sun_maps_match_full_maps_with_reflection_and_local_shadows"],
    "paint": ["rectangular_light_matches_diffuse_integration_and_reflects_its_shape"],
    "world_scenes": ["rectangular_light_tracks_prefab_pose_enable_and_removal"],
}


def build():
    args = ["cargo", "build", "--locked", "--message-format=json-render-diagnostics",
            "--example", "area_lights", "--bin", "city", "--bin", "observatory"]
    records = subprocess.check_output(args, cwd=VIEW).splitlines()
    return {item["target"]["name"]: Path(item["executable"])
            for item in map(json.loads, records) if item.get("executable")}


def check_tests(text, names):
    passed = re.findall(r"^test (\S+) \.\.\. ok$", text, re.MULTILINE)
    if sorted(passed) != sorted(names):
        raise ValueError(f"expected {names}, saw {passed}")
    return passed


def run_tests(out):
    names = [name for group in TESTS.values() for name in group]
    args = ["cargo", "test", "--locked", "--no-fail-fast"]
    for suite in TESTS:
        args.extend(["--test", suite])
    log = out / "tests.log"
    with log.open("w") as stream:
        subprocess.run([*args, "--", "--exact", *names, "--test-threads=1", "--color=never"],
                       cwd=VIEW, stdout=stream, stderr=subprocess.STDOUT, check=True)
    return check_tests(log.read_text(), names)


def studio(binary, panels, out):
    image = out / f"studio-{panels}.png"
    result = json.loads(subprocess.check_output(
        [binary, "--rig", "studio", "--panels", str(panels), "--frames", "32", "--output", image],
        timeout=300))
    if (result["panels"] != panels or result["frames"] != 32 or result["rig"] != "studio"
            or not 0 < result["median_ms"] < math.inf
            or result["gpu_timing"] and not 0 <= result["scene_ms"] < math.inf):
        raise ValueError(f"invalid lighting result {result}")
    data = image.read_bytes()
    if (data[:8] != b"\x89PNG\r\n\x1a\n" or data[-8:-4] != b"IEND"
            or tuple(int.from_bytes(data[i:i+4], "big") for i in (16, 20)) != (1280, 800)):
        raise ValueError(f"invalid 1280 × 800 capture {image}")
    result["sha256"] = hashlib.sha256(data).hexdigest()
    return result


def film(binary, directory):
    directory.mkdir()
    return measure(binary, "high", 48, 4, False, directory)


def window(binary):
    result = json.loads(subprocess.check_output([binary, "--quality", "low", "--smoke-window"],
                                                timeout=90))
    if result["presented"] != 3:
        raise ValueError("expected three presented frames")
    return result


def collect(report, name, run, *args):
    # Keep independent measurements even if a driver fails one test.
    try:
        result = run(*args)
        report[name] = result
        if name != "tests" and result["backend"].lower() != report["requested_backend"]:
            raise ValueError(f"unexpected graphics backend {result['backend']}")
        if name.startswith("studio-") and any(
                other.startswith("studio-") and other != name and row["sha256"] == result["sha256"]
                for other, row in report.items()):
            raise ValueError("changing panel count left the image unchanged")
        print(name, "ok", flush=True)
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError) as exc:
        report["failures"][name] = str(exc)
        print(name, exc, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", required=True, choices=("metal", "vulkan", "dx12", "gl"))
    parser.add_argument("--window", action="store_true", help="also present on a desktop surface")
    parser.add_argument("--output", type=Path, help="new directory for traces, PNGs and report")
    args = parser.parse_args()
    os.environ["WGPU_BACKEND"] = args.backend
    for var in ("GW_FRAME_TRACE", "GW_GPU_TRACE", "GW_FRAME_TIMELINE"):
        os.environ.pop(var, None)
    if args.output:
        out = args.output.resolve()
        out.mkdir(parents=True)
    else:
        base = ROOT / "captures/runtime"
        base.mkdir(parents=True, exist_ok=True)
        out = Path(tempfile.mkdtemp(prefix=args.backend + "-", dir=base))
    print(out, flush=True)
    report = dict(requested_backend=args.backend, os=platform.platform(), arch=platform.machine(),
                  revision=subprocess.check_output(["git", "describe", "--always", "--dirty"],
                                                   cwd=ROOT, text=True).strip(),
                  rustc=subprocess.check_output(["rustc", "-V"], cwd=VIEW, text=True).strip(),
                  failures={})
    binaries = build()
    collect(report, "tests", run_tests, out)
    for n in (0, 1, 4):
        collect(report, f"studio-{n}", studio, binaries["area_lights"], n, out)
    for name in ("city", "observatory"):
        collect(report, name, film, binaries[name], out / name)
    if args.window:
        collect(report, "window", window, binaries["city"])
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    if report["failures"]:
        raise SystemExit(f"Failed {', '.join(report['failures'])}. See {out}")


if __name__ == "__main__":
    main()
