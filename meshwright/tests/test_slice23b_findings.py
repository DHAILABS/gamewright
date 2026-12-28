"""Slice 23b: findings from deformers and scatter (the web session's rusty drum), lathes that turn
back down, small toon outlines, clear oil, the timeout's process group and library files."""

from __future__ import annotations

import colorsys
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

import pytest

from meshwright._runner import run_build

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_toon import _decode_png_rgb  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
DRUM = REPO_ROOT / "tests" / "assets" / "web_frozen" / "rusty_drum.py"
LIBRARY = REPO_ROOT / "library"
GODOT_BIN = shutil.which("godot")
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report["warnings"]]


# --- 1.1 and 2: the frozen drum ------------------------------------------------------------------


@pytest.mark.parametrize("style", ["flat", "toon", "painted", "realistic"])
def test_frozen_drum_is_clean_with_and_without_the_sheet(tmp_path: Path, style: str) -> None:
    sheet, _ = run_build(DRUM, out_dir=tmp_path / "sheet", style=style, render="sheet", timeout=180)
    none, _ = run_build(DRUM, out_dir=tmp_path / "none", style=style, render="none", timeout=180)
    for rep in (sheet, none):
        assert rep["ok"] is True, rep["errors"]
        assert rep["warnings"] == [], rep["warnings"]
    assert sheet["clean"] == none["clean"]
    # The sheet ran every check; without pictures the view checks did not run, and the report says so.
    assert "checks_skipped" not in sheet
    assert "hidden_parts" in none["checks_skipped"]
    assert ("outline_gap" in none["checks_skipped"]) == (style == "toon")
    # The scatter placed every fungus it was asked for.
    fungi = [s for s in sheet["scatter"]["scatters"] if s["name"] == "fungi"][0]
    assert fungi["copies"] == fungi["wanted"] == 26


def test_hidden_copies_are_reported_once_per_scatter(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "hid",
        """def build(seed: int = 0) -> mw.Asset:
    floor = mw.box(2.0, 0.05, 2.0, color="#777766", name="floor").place("bottom", at=mw.ORIGIN)
    pebble = mw.box(0.06, 0.04, 0.06, color="#aa7744", name="pebble")
    stones = mw.scatter([pebble], over=floor, facing="up", count=30, name="stones", seed=1)
    crate = mw.box(0.9, 0.4, 0.9, color="#335577", name="crate").place("bottom", at=floor.at("top").move(down=0.01))
    return mw.asset("hid", floor, stones, crate)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="sheet")
    hidden = [w for w in rep["warnings"] if w["code"] == "hidden_parts"]
    assert len(hidden) == 1, hidden
    msg = hidden[0]["message"]
    assert msg.startswith("Scatter 'stones': ") and "copies are hidden in every view" in msg
    assert "lower sink=" in msg and "avoid=" in msg
    assert msg.count("Scatter 'stones'") == 1
    # The report's part list still names every part of every hidden copy.
    assert hidden[0]["parts"] and all("pebble" in p or "stones" in p for p in hidden[0]["parts"])


# --- 1.2: scatter_short --------------------------------------------------------------------------


def test_a_scatter_clearly_short_warns_with_the_reason_and_the_fix(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "short2",
        """def build(seed: int = 0) -> mw.Asset:
    post = mw.cylinder(0.3, 1.0, sides=24, color="#777766", name="post").place("bottom", at=mw.ORIGIN)
    knob = mw.box(0.07, 0.03, 0.07, color="#aa7744", name="knob")
    knobs = mw.scatter([knob], over=post, facing="sides", height=(0.45, 0.6), count=40, spacing=0.01,
                       name="knobs", seed=2)
    return mw.asset("short2", post, knobs)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    short = [w for w in rep["warnings"] if w["code"] == "scatter_short"]
    assert len(short) == 1, rep["warnings"]
    w = short[0]
    assert w["class"] == "fixable"
    assert w["message"].startswith("Scatter 'knobs': 31 of 40 copies placed on 'post'; of ")
    assert "were rejected by height (the largest reason)" in w["message"]
    assert w["message"].endswith("Widen height= or lower count=.")
    assert rep["clean"] is False


def test_a_short_scatter_names_crowding_when_it_is_a_large_share(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "short",
        """def build(seed: int = 0) -> mw.Asset:
    floor = mw.box(1.2, 0.05, 1.2, color="#777766", name="floor").place("bottom", at=mw.ORIGIN)
    block = mw.box(0.16, 0.08, 0.16, color="#aa7744", name="block")
    blocks = mw.scatter([block], over=floor, facing="up", height=(0.0, 1.0), count=40, spacing=0.03,
                        name="blocks", seed=3)
    return mw.asset("short", floor, blocks)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    short = [w for w in rep["warnings"] if w["code"] == "scatter_short"]
    assert len(short) == 1, rep["warnings"]
    msg = short[0]["message"]
    assert msg.startswith("Scatter 'blocks': 27 of 40 copies placed on 'floor'")
    # Since 23c the same seed rejects most points by crowding itself, so its fix leads the sentence (capitalised).
    assert "rejected by crowding" in msg and "Lower spacing= or scale=" in msg and msg.endswith("or lower count=.")


def test_a_scatter_one_copy_short_or_under_half_does_not_warn_short(tmp_path: Path) -> None:
    # Under half placed is scatter_empty's (advice); nothing new fires beside it.
    script = _write(
        tmp_path,
        "under",
        """def build(seed: int = 0) -> mw.Asset:
    post = mw.cylinder(0.3, 1.0, sides=24, color="#777766", name="post").place("bottom", at=mw.ORIGIN)
    knob = mw.box(0.07, 0.03, 0.07, color="#aa7744", name="knob")
    knobs = mw.scatter([knob], over=post, facing="sides", height=(0.45, 0.6), count=90, spacing=0.01,
                       name="knobs", seed=2)
    return mw.asset("under", post, knobs)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert "scatter_short" not in _codes(rep)


# --- 1.3: one line per scatter -------------------------------------------------------------------


def test_lists_people_read_show_one_line_per_scatter(tmp_path: Path) -> None:
    rep, _ = run_build(DRUM, out_dir=tmp_path / "out", render="focus: no_such_part", timeout=180)
    assert rep["ok"] is False
    msg = json.dumps(rep["errors"])
    assert "fungi (26 copies)" in msg
    assert "fungus_big" not in msg and "fungus_small" not in msg
    # The report's part list keeps every copy.
    ok, _ = run_build(DRUM, out_dir=tmp_path / "ok", render="none", timeout=180)
    assert sum(1 for p in ok["parts"] if p["name"].startswith("fungi_")) == 52  # a stem and a cap each


def test_the_parts_tile_renders_with_scatters(tmp_path: Path) -> None:
    # The legend's grouping itself is tested in Rust (tests_slice23b); here the tile still renders.
    rep, _ = run_build(DRUM, out_dir=tmp_path / "out", render="parts", timeout=180)
    assert rep["ok"] is True, rep["errors"]
    w, h, _ = _decode_png_rgb(Path(rep["files"]["png"]))
    assert w > 0 and h > 0


# --- 3: lathes that turn back down ---------------------------------------------------------------

RECESSED = """def build(seed: int = 0) -> mw.Asset:
    # A solid lid whose top is sunk inside a raised rim, and a hollow cup whose rim rolls outward and down.
    lid = mw.lathe([(0.0, 0.0), (0.12, 0.0), (0.12, 0.04), (0.1, 0.045), (0.09, 0.025), (0.0, 0.025)],
                   sides=24, color="#886644", name="lid").place("bottom", at=mw.ORIGIN)
    cup = mw.lathe([(0.0, 0.0), (0.06, 0.0), (0.07, 0.1), (0.09, 0.11), (0.095, 0.09)],
                   sides=24, wall=0.005, color="#aa6644", name="cup").place("bottom", at=lid.at("top").move(right=0.3))
    return mw.asset("recessed", lid, cup)
"""


def test_a_recessed_lathe_builds_clean(tmp_path: Path) -> None:
    rep, _ = run_build(_write(tmp_path, "recessed", RECESSED), out_dir=tmp_path / "out", render="sheet")
    assert rep["ok"] is True, rep["errors"]
    assert "inverted_normals" not in _codes(rep) and "open_edges" not in _codes(rep)


def test_a_crossing_lathe_profile_is_refused_with_its_points(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "crossing",
        """def build(seed: int = 0) -> mw.Asset:
    bad = mw.lathe([(0.0, 0.0), (0.3, 0.0), (0.1, 0.4), (0.1, 0.2), (0.3, 0.6), (0.0, 0.6)], color="#888888", name="bad")
    return mw.asset("crossing", bad)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is False
    msg = json.dumps(rep["errors"])
    assert "crosses itself" in msg and "profile[" in msg


# Glb digests of main at v2026.12.06.7 plus slice 26 (flat style), before slice 23b. A lathe whose
# heights only rise must build byte for byte as before. Re-pin only when a later slice changes these
# files on purpose and says so in docs/CHANGES.md.
OLD_LATHES = {
    "barrel": "eb3dc39dfd82dddb13632a12a7492e8f7c65743b1dc41a667dbb94c32d37df00",
    "teapot": "3b1fcf7f430b78f028b38f41832f41dbdf34744b1de01d4acb0bbdfe36e2cac5",
    "street_lamp": "88c54c87f676460901a2ed6a8809a2d696953f5df52941755394f3c926fafb1d",
}


@pytest.mark.parametrize("name", sorted(OLD_LATHES))
def test_old_lathes_build_byte_for_byte_as_before(tmp_path: Path, name: str) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / f"{name}.py", out_dir=tmp_path, style="flat", render="none")
    assert rep["ok"] is True, rep["errors"]
    digest = hashlib.sha256(Path(rep["files"]["glb"]).read_bytes()).hexdigest()
    assert digest == OLD_LATHES[name]


# --- 4.1: small parts keep their toon outlines thin --------------------------------------------

BOLTS = """def build(seed: int = 0) -> mw.Asset:
    plate = mw.box(2.0, 0.2, 2.0, color="#557799", name="plate").place("bottom", at=mw.ORIGIN)
    parts = [plate]
    for i in range({n}):
        parts.append(mw.box(0.012, 0.012, 0.012, color="#cc8833", name=f"bolt_{{i}}")
                     .place("bottom", at=plate.at("top").move(left=-0.8 + 0.2 * i)))
    return mw.asset("bolts", *parts, style="toon")
"""


def test_tiny_parts_get_no_toon_outline_to_swallow_them(tmp_path: Path) -> None:
    with_bolts, _ = run_build(_write(tmp_path, "b8", BOLTS.format(n=8)), out_dir=tmp_path / "b8", render="none")
    without, _ = run_build(_write(tmp_path, "b0", BOLTS.format(n=0)), out_dir=tmp_path / "b0", render="none")
    assert with_bolts["ok"] and without["ok"]
    # The 12 mm bolts are smaller than the outline's width (about 2 cm here): no shell is drawn round them.
    assert with_bolts.get("outline_triangles") == without.get("outline_triangles")


# --- 4.2: clear oil reads amber ------------------------------------------------------------------

OIL_FONT = """def build(seed: int = 0) -> mw.Asset:
    glass = mw.material("glass", tint="#eef2ee", clarity=0.95)
    oil = mw.material("liquid", tint="#c8902e", clarity=0.85)
    stand = mw.box(0.3, 0.02, 0.3, material=mw.material("oak"), name="stand").place("bottom", at=mw.ORIGIN)
    font = mw.lathe([(0.03, 0.0), (0.07, 0.02), (0.09, 0.07), (0.08, 0.12), (0.03, 0.15), (0.03, 0.17)],
                    sides=32, smooth=True, wall=0.004, material=glass, name="font").place("bottom", at=stand.at("top"))
    liquid = mw.lathe([(0.0, 0.0), (0.03, 0.0), (0.066, 0.017), (0.085, 0.07), (0.079, 0.1), (0.0, 0.1)],
                      sides=32, smooth=False, material=oil, name="oil").place("bottom", at=font.at("bottom").move(up=0.0045))
    return mw.asset("oil_font", stand, font, liquid, style="realistic")
"""


def test_clear_oil_reads_amber_and_deeper_where_thicker(tmp_path: Path) -> None:
    rep, _ = run_build(_write(tmp_path, "oil_font", OIL_FONT), out_dir=tmp_path / "out", render="front")
    assert rep["ok"] is True, rep["errors"]
    w, h, px = _decode_png_rgb(Path(rep["files"]["png"]))
    pts = []
    for y in range(int(h * 0.42), int(h * 0.63)):
        for x in range(w):
            i = (y * w + x) * 3
            hh, ss, vv = colorsys.rgb_to_hsv(px[i] / 255, px[i + 1] / 255, px[i + 2] / 255)
            if 15 / 360 <= hh <= 55 / 360 and ss > 0.25 and vv > 0.15:
                pts.append((x, ss, hh))
    assert len(pts) > 5000
    xs = sorted(p[0] for p in pts)
    x0, x1 = xs[len(xs) // 50], xs[-len(xs) // 50 - 1]
    mid_x = (x0 + x1) / 2
    mid = [p[1] for p in pts if abs(p[0] - mid_x) < (x1 - x0) / 6]
    side = [p[1] for p in pts if abs(p[0] - mid_x) > (x1 - x0) / 3]
    sat = sum(p[1] for p in pts) / len(pts)
    hue = 360 * sum(p[2] for p in pts) / len(pts)
    assert sat > 0.55, sat  # amber, not grey (0.45 before this slice)
    assert 20 <= hue <= 45, hue
    assert sum(mid) / len(mid) > sum(side) / len(side)  # deeper where the light crosses more oil


# --- 4.3: a timeout kills the whole process group ----------------------------------------------


def _alive(pid: int) -> bool:
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return False
    return stat.rsplit(")", 1)[1].split()[0] != "Z"


@pytest.mark.skipif(os.name != "posix", reason="process groups are posix")
def test_a_timeout_leaves_no_child_behind(tmp_path: Path) -> None:
    pids = tmp_path / "pids.txt"
    script = _write(
        tmp_path,
        "spawner",
        f"""import os
import subprocess
import sys
import time


def build(seed: int = 0) -> mw.Asset:
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(120)"])
    open({str(pids)!r}, "w").write(f"{{os.getpid()}} {{child.pid}}")
    while True:
        time.sleep(0.05)
""",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=6)
    assert rep["ok"] is False and rep["errors"][0]["code"] == "timeout"
    worker, child = (int(s) for s in pids.read_text().split())
    deadline = time.time() + 5
    while time.time() < deadline and (_alive(worker) or _alive(child)):
        time.sleep(0.05)
    assert not _alive(worker), "the worker outlived its timeout"
    assert not _alive(child), "the script's child outlived the timeout"


# --- 4.4: every library entry has its files -----------------------------------------------------


def _entries() -> list[Path]:
    return sorted(p for p in LIBRARY.iterdir() if p.is_dir() and (p / "entry.json").exists())


def test_every_library_entry_has_the_same_files() -> None:
    entries = _entries()
    assert any(e.name == "mossy_log" for e in entries)
    for e in entries:
        for f in ("asset.py", "entry.json", "report.json", "sheet.png"):
            assert (e / f).is_file(), f"library/{e.name} lacks {f}"
        assert (e / "sheet.png").read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", e.name
        report = json.loads((e / "report.json").read_text(encoding="utf-8"))
        assert report.get("ok") is True, e.name


# --- Godot -------------------------------------------------------------------------------------


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not installed")
def test_frozen_drum_loads_in_godot(tmp_path: Path) -> None:
    rep, _ = run_build(DRUM, out_dir=tmp_path / "out", render="none", timeout=180)
    assert rep["ok"] is True, rep["errors"]
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", rep["files"]["glb"]],
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
