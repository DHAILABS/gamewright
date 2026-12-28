"""Slice 38, item 1: a clear out-of-memory reply where `RLIMIT_DATA` does not hold (gVisor).

The worker probes whether the kernel enforces `RLIMIT_DATA`; where it does not, it falls back to
`RLIMIT_AS` at 2 GiB and says which limit it used in `report["memory_limit"]`. gVisor is not on
this server, so the fallback is forced with `MESHWRIGHT_MEMORY_PROBE=fails`.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

REPO_ROOT = Path(__file__).resolve().parents[1]
GIB = 1024 * 1024 * 1024

BOX = (
    "import meshwright as mw\n"
    "def build(seed: int):\n"
    "    return mw.asset('box', mw.box(0.4, 0.4, 0.4, color='#cc6633', name='b').move(up=0.2))\n"
)


def _fill(gib: float) -> str:
    return (
        "import meshwright as mw\n"
        "def build(seed: int):\n"
        f"    data = bytearray({int(gib * GIB)})\n"
        "    data[::4096] = b'x' * len(data[::4096])\n"
        "    return mw.asset('box', mw.box(0.4, 0.4, 0.4, color='#cc6633', name='b').move(up=0.2))\n"
    )


def _worker(tmp_path: Path, source: str, probe: str | None, *extra: str) -> tuple[int, dict]:
    script = tmp_path / "asset.py"
    script.write_text(source, encoding="utf-8")
    out = tmp_path / "out"
    out.mkdir(exist_ok=True)
    env = dict(os.environ)
    env.pop("MESHWRIGHT_MEMORY_PROBE", None)
    if probe is not None:
        env["MESHWRIGHT_MEMORY_PROBE"] = probe
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out),
         "--render", "none", *extra],
        cwd=REPO_ROOT, env=env, capture_output=True, text=True, timeout=300, check=False,
    )
    report = json.loads((out / "report.json").read_text(encoding="utf-8"))
    return proc.returncode, report


def test_probe_finds_data_limit_on_this_kernel() -> None:
    code = (
        "import resource\n"
        "from meshwright._memlimit import data_limit_holds\n"
        "lim = 2 * 1024 ** 3\n"
        "print(data_limit_holds(lim))\n"
        "s, h = resource.getrlimit(resource.RLIMIT_DATA)\n"
        "resource.setrlimit(resource.RLIMIT_DATA, (lim, h))\n"
        "print(data_limit_holds(lim))\n"
    )
    env = dict(os.environ)
    env.pop("MESHWRIGHT_MEMORY_PROBE", None)
    proc = subprocess.run([sys.executable, "-c", code], env=env, capture_output=True, text=True,
                          check=True)
    # Without the limit the big untouched mapping is granted; with it, a normal Linux kernel refuses.
    assert proc.stdout.split() == ["False", "True"]


def test_probe_can_be_forced(monkeypatch: pytest.MonkeyPatch) -> None:
    from meshwright._memlimit import data_limit_holds

    monkeypatch.setenv("MESHWRIGHT_MEMORY_PROBE", "fails")
    assert data_limit_holds(2 * GIB) is False
    monkeypatch.setenv("MESHWRIGHT_MEMORY_PROBE", "holds")
    assert data_limit_holds(2 * GIB) is True


@pytest.mark.parametrize("probe, kind", [(None, "data"), ("fails", "address_space")])
def test_small_build_reports_its_limit(tmp_path: Path, probe: str | None, kind: str) -> None:
    rc, report = _worker(tmp_path, BOX, probe)
    assert rc == 0, report
    assert report["ok"] is True
    assert report["memory_limit"] == {"kind": kind, "bytes": 2 * GIB}


@pytest.mark.parametrize("probe, kind", [(None, "data"), ("fails", "address_space")])
def test_filling_one_gib_runs(tmp_path: Path, probe: str | None, kind: str) -> None:
    rc, report = _worker(tmp_path, _fill(1), probe)
    assert rc == 0, report["errors"]
    assert report["memory_limit"]["kind"] == kind


@pytest.mark.parametrize("probe, kind", [(None, "data"), ("fails", "address_space")])
def test_filling_three_gib_gets_the_clear_error(
    tmp_path: Path, probe: str | None, kind: str
) -> None:
    rc, report = _worker(tmp_path, _fill(3), probe)
    assert rc == 1
    assert report["ok"] is False
    assert report["errors"][0]["code"] == "out_of_memory"
    assert "2 GiB" in report["errors"][0]["message"]
    assert report["memory_limit"] == {"kind": kind, "bytes": 2 * GIB}


def test_seed_builds_carry_the_limit(tmp_path: Path) -> None:
    rc, report = _worker(tmp_path, BOX, "fails", "--seeds", "0,1")
    assert rc == 0, report
    assert report["memory_limit"]["kind"] == "address_space"
    seed_report = json.loads((tmp_path / "out" / "box_s0_report.json").read_text())
    assert seed_report["memory_limit"]["kind"] == "address_space"
