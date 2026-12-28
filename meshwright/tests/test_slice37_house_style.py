"""Slice 37: the house style, set once in a short interview.

A house style file round-trips; a build under it is the build `look=` of its dials gives, to the
byte; `palette_from_image` is deterministic; `house_style_drift` fires on an off-palette colour and
an overridden look and not on a matching build; every interview step returns its sheet, locally and
hosted; the library's new kind is searchable and fetchable; no example has a house style.
"""

from __future__ import annotations

import asyncio
import base64
import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _house_style as hs
from meshwright._library import get_entry, search_library
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
DEMO = REPO / "tests" / "targets" / "37-house-style" / "demo"

PALETTE = [
    {"name": "wood", "role": "wood", "hex": "#8a5a33"},
    {"name": "wood_dark", "role": "wood", "hex": "#5e3d22"},
    {"name": "wood_light", "role": "wood", "hex": "#b8834a"},
    {"name": "iron", "role": "metal", "hex": "#4a4d52"},
    {"name": "stone", "role": "stone", "hex": "#7d7a74"},
    {"name": "accent", "role": "accent", "hex": "#b5402f"},
]
LOOK = {"preset": "storybook", "chunkiness": 0.4, "softness": 0.4}

HOUSE_SCRIPT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    plinth = mw.box(0.32, 0.14, 0.32, color=mw.house("stone"), name="plinth").place("bottom", at=mw.ORIGIN)
    post = mw.box(0.12, 1.2, 0.12, color=mw.house("wood"), name="post").place("bottom", at=plinth.at("top"))
    arm = mw.box(0.6, 0.16, 0.035, color=mw.house("accent"), name="arm").place(
        "right_back", at=post.at("top_front").move(down=0.2)
    )
    return mw.asset("sign", mw.group("structure", plinth, post), arm, budget=400, outline_budget=800)
'''


def _style() -> hs.HouseStyle:
    return hs.HouseStyle("hearth", LOOK, PALETTE, words="chunky, warm, storybook")


def _project(tmp: Path, script: str = HOUSE_SCRIPT, name: str = "sign.py") -> Path:
    tmp.mkdir(parents=True, exist_ok=True)
    _style().save(tmp)
    p = tmp / name
    p.write_text(script, encoding="utf-8")
    return p


def _drift(report: dict) -> list[dict]:
    return [w for w in report.get("warnings", []) if w.get("code") == "house_style_drift"]


# --- the file -------------------------------------------------------------------------------


def test_house_style_file_round_trips(tmp_path: Path) -> None:
    style = _style()
    path = style.save(tmp_path)
    assert path.name == "house_style.json"
    back = hs.HouseStyle.load(tmp_path)
    assert back.to_dict() == style.to_dict()
    d = back.to_dict()
    assert d["format"] == "meshwright.house_style" and d["format_version"] == 1
    assert d["version"] == 1 and d["words"] == "chunky, warm, storybook"
    # The look holds every dial, the shape dials included.
    assert d["look"]["chunkiness"] == 0.4 and d["look"]["softness"] == 0.4 and "saturation" in d["look"]
    assert [c["role"] for c in d["palette"]] == ["wood", "wood", "wood", "metal", "stone", "accent"]
    assert set(d["budgets"]) >= {"small", "prop", "large", "character"}
    assert json.loads(path.read_text())["name"] == "hearth"


def test_house_style_refuses_bad_files() -> None:
    with pytest.raises(hs.HouseStyleError, match="at most 12"):
        hs.HouseStyle("x", "flat", ["#000000"] * 13)
    with pytest.raises(hs.HouseStyleError, match="not a colour"):
        hs.HouseStyle("x", "flat", ["red-ish"])
    with pytest.raises(hs.HouseStyleError, match="newer"):
        hs.HouseStyle.from_dict({"format_version": 99, "name": "x", "look": "flat", "palette": ["#000000"]})
    with pytest.raises(hs.HouseStyleError, match="name"):
        hs.HouseStyle("bad name!", "flat", ["#000000"])


def test_palette_names_are_unique_and_roles_guessed() -> None:
    pal = hs.normalize_palette(["#7a532f", "#7a532f", {"name": "accent", "hex": "#b5402f"}, "#4c7a2c"])
    assert [c["name"] for c in pal] == ["wood", "wood_2", "accent", "foliage"]
    assert pal[2]["role"] == "accent"


# --- building under it ------------------------------------------------------------------------


def test_build_under_house_style_matches_look_to_the_byte(tmp_path: Path) -> None:
    house_script = _project(tmp_path / "house")
    rep_house, _ = run_build(house_script, out_dir=tmp_path / "out_house", render="none")
    assert rep_house["ok"], rep_house.get("errors")
    # The same asset written with the colours and look= spelled out, no house style anywhere.
    explicit = HOUSE_SCRIPT
    for role, hx in (("stone", "#7d7a74"), ("wood", "#8a5a33"), ("accent", "#b5402f")):
        explicit = explicit.replace(f'mw.house("{role}")', f'"{hx}"')
    explicit = explicit.replace("outline_budget=800)", f"outline_budget=800, look={json.dumps(_style().look)})")
    plain_dir = tmp_path / "plain"
    plain_dir.mkdir()
    (plain_dir / "sign.py").write_text(explicit, encoding="utf-8")
    rep_look, _ = run_build(plain_dir / "sign.py", out_dir=tmp_path / "out_look", render="none")
    assert rep_look["ok"], rep_look.get("errors")
    glb_house = (tmp_path / "out_house" / "sign.glb").read_bytes()
    glb_look = (tmp_path / "out_look" / "sign.glb").read_bytes()
    assert glb_house == glb_look
    # And as the worker's --look of the same dials.
    flat = explicit.replace(f", look={json.dumps(_style().look)})", ")")
    (plain_dir / "sign.py").write_text(flat, encoding="utf-8")
    rep_cli, _ = run_build(plain_dir / "sign.py", out_dir=tmp_path / "out_cli", render="none", look=_style().look)
    assert (tmp_path / "out_cli" / "sign.glb").read_bytes() == glb_house
    assert rep_house["look"] == rep_look["look"]
    h = rep_house["house_style"]
    assert h["name"] == "hearth" and h["version"] == 1 and h["applied"] is True and h["look_from"] == "house style"
    assert "house_style" not in rep_look


def test_matching_build_has_no_drift_and_reports_numbers(tmp_path: Path) -> None:
    rep, _ = run_build(_project(tmp_path), out_dir=tmp_path / "out", render="none")
    assert rep["ok"]
    assert _drift(rep) == []
    h = rep["house_style"]
    assert h["max_delta_e"] == 0.0 and h["off_palette"] == [] and h["overrides"] == {}
    assert {c["nearest"] for c in h["colors"]} == {"stone", "wood", "accent"}
    assert all(c["delta_e"] == 0.0 for c in h["colors"])
    b = h["budget"]
    assert b["kind"] == "prop" and b["triangles"] == rep["triangles"] and b["over"] is False


def test_drift_fires_on_an_off_palette_colour(tmp_path: Path) -> None:
    script = HOUSE_SCRIPT.replace('color=mw.house("accent")', 'color="#3a7bd5"')
    rep, _ = run_build(_project(tmp_path, script), out_dir=tmp_path / "out", render="none")
    assert rep["ok"] and rep["clean"] is False
    (w,) = _drift(rep)
    assert w["class"] == "advice" and w["off_palette"] == ["#3a7bd5"]
    assert "arm" in w["message"] and "mw.house" in w["message"]
    off = [c for c in rep["house_style"]["colors"] if c["off_palette"]]
    assert len(off) == 1 and off[0]["delta_e"] > hs.DRIFT_DELTA_E
    # A shade near a palette colour is not drift.
    near = HOUSE_SCRIPT.replace('color=mw.house("accent")', 'color="#b0442f"')
    rep2, _ = run_build(_project(tmp_path / "near", near), out_dir=tmp_path / "out2", render="none")
    assert _drift(rep2) == []


def test_drift_fires_on_an_overridden_look_and_the_script_keeps_it(tmp_path: Path) -> None:
    script = HOUSE_SCRIPT.replace("outline_budget=800)", 'outline_budget=800, look="toon")')
    rep, _ = run_build(_project(tmp_path, script), out_dir=tmp_path / "out", render="none")
    assert rep["ok"]
    assert rep["look"]["preset"] == "toon"
    h = rep["house_style"]
    assert h["look_from"] == "script" and h["applied"] is False
    assert h["overrides"]["preset"] == {"script": "toon", "house": "storybook"}
    (w,) = _drift(rep)
    assert "'toon' instead of 'storybook'" in w["message"]
    # A command-line look is the user's choice: reported, not drift.
    rep2, _ = run_build(_project(tmp_path / "cl"), out_dir=tmp_path / "out2", render="none", look="toon")
    assert rep2["house_style"]["look_from"] == "--look" and _drift(rep2) == []


def test_house_style_none_and_missing(tmp_path: Path) -> None:
    script = _project(tmp_path)
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", house_style="none")
    assert not rep["ok"] and "no house style" in json.dumps(rep["errors"])
    rep2, _ = run_build(script, out_dir=tmp_path / "out2", render="none", house_style="nope")
    assert not rep2["ok"] and rep2["errors"][0]["code"] == "invalid_house_style"


def test_house_and_house_palette_outside_a_build() -> None:
    with pytest.raises(ValueError, match="no house style"):
        mw.house("wood")
    hs.set_active(_style())
    try:
        assert mw.house("accent").hex == "#b5402f"
        assert mw.house("metal").hex == "#4a4d52"  # by role
        assert mw.house("house:stone").hex == "#7d7a74"
        pal = mw.house_palette()
        assert pal.wood_dark.hex == "#5e3d22" and pal.metal.hex == "#4a4d52"
        with pytest.raises(ValueError, match="no colour or role"):
            mw.house("glass")
    finally:
        hs.set_active(None)


# --- palette_from_image ----------------------------------------------------------------------


def _screenshot() -> bytes:
    from meshwright._core import _compose_board

    spec = {
        "width": 120,
        "height": 80,
        "background": "#3b6e2e",
        "ops": [
            {"op": "rect", "x": 0, "y": 0, "w": 60, "h": 80, "color": "#8a5a33"},
            {"op": "rect", "x": 60, "y": 0, "w": 60, "h": 20, "color": "#d8dde4"},
            {"op": "rect", "x": 90, "y": 50, "w": 30, "h": 30, "color": "#b5402f"},
            {"op": "text", "x": 4, "y": 4, "text": "HP 100", "scale": 1, "color": "#ffffff"},
        ],
    }
    return bytes(_compose_board(json.dumps(spec), []))


def test_palette_from_image_is_deterministic_and_rounded(tmp_path: Path) -> None:
    png = _screenshot()
    a = mw.palette_from_image(png, colors=4, seed=0)
    b = mw.palette_from_image(data=base64.b64encode(png).decode("ascii"), colors=4, seed=0)
    assert a == b
    (tmp_path / "shot.png").write_bytes(png)
    assert mw.palette_from_image(tmp_path / "shot.png", colors=4) == a
    # Another machine: the same numbers, written here (8-bit colours, shares in thousandths).
    assert [(c["hex"], c["share"]) for c in a] == EXPECTED_SCREENSHOT_PALETTE
    assert [c["role"] for c in a] == ["wood", "foliage", "light", "accent"]
    for c in a:
        assert c["share"] == round(c["share"], 3)
    assert len(mw.palette_from_image(png, colors=12)) <= 12
    with pytest.raises(ValueError):
        mw.palette_from_image(png, colors=13)


# The white HUD text joins the pale sky; the four areas keep their colours exactly.
EXPECTED_SCREENSHOT_PALETTE = [("#8a5a33", 0.485), ("#3b6e2e", 0.281), ("#dce1e7", 0.14), ("#b5402f", 0.094)]


# --- the interview ---------------------------------------------------------------------------


def _sheet(res: dict, out: Path) -> Path:
    p = Path(res["files"]["sheet"])
    return p if p.is_absolute() else out / p


@pytest.mark.parametrize("hosted", [False, True])
def test_each_interview_step_returns_its_sheet(tmp_path: Path, hosted: bool) -> None:
    out = tmp_path / "out"
    lib = tmp_path / "library"
    lib.mkdir()
    res = hs.interview_looks(out_dir=out, hosted=hosted, looks=["toon", "storybook", "realistic"], cell_px=160)
    assert res["ok"] and res["step"] == "looks" and len(res["cells"]) == 3
    assert _sheet(res, out).is_file() and (out / "house_style_looks.json").is_file()
    assert res["cells"][1]["look"] == {"preset": "storybook"}
    res = hs.interview_tune({"preset": "storybook"}, dials=["chunkiness"], out_dir=out, hosted=hosted, cell_px=128)
    assert res["step"] == "tune" and len(res["cells"]) == 6 and _sheet(res, out).is_file()
    assert res["cells"][3]["look"] == {"preset": "storybook", "chunkiness": res["cells"][3]["value"]}
    shot = base64.b64encode(_screenshot()).decode("ascii")
    if hosted:
        res = hs.interview_palette(image_data=shot, count=4, out_dir=out, hosted=True)
        with pytest.raises(hs.HouseStyleError, match="hosted"):
            hs.interview_palette(image=str(tmp_path / "x.png"), out_dir=out, hosted=True)
    else:
        (tmp_path / "shot.png").write_bytes(_screenshot())
        res = hs.interview_palette(image=tmp_path / "shot.png", count=4, out_dir=out)
    assert res["source"] == "image" and len(res["palette"]) == 4 and _sheet(res, out).is_file()
    pal = res["palette"]
    if hosted:
        res = hs.interview_save("hearth", look=LOOK, palette=pal, words="warm", out_dir=out, hosted=True,
                                library_dir=lib, screenshots_data=[shot])
        assert res["files"]["library_entry"] == "hearth" and "house_style" not in res["files"]
        assert not Path(res["files"]["sheet"]).is_absolute()
        saved = hs.HouseStyle.load(lib / "hearth")
        with pytest.raises(hs.HouseStyleError, match="hosted"):
            hs.interview_save("x", look=LOOK, palette=pal, to=tmp_path, out_dir=out, hosted=True, library_dir=lib)
    else:
        res = hs.interview_save("hearth", look=LOOK, palette=pal, words="warm", out_dir=out, to=tmp_path / "game")
        saved = hs.HouseStyle.load(tmp_path / "game")
        assert res["library_entry"] is None and not (lib / "hearth").exists()
    assert _sheet(res, out).is_file()
    assert saved.picture_path("strip") is not None and saved.picture_path("looks") is not None
    # Saving again over it raises the version.
    if hosted:
        res2 = hs.interview_save("hearth", look=LOOK, palette=pal, out_dir=out, hosted=True, library_dir=lib)
    else:
        res2 = hs.interview_save("hearth", look=LOOK, palette=pal, out_dir=out, to=tmp_path / "game")
    assert res2["house_style"]["version"] == 2


def test_palette_from_the_chosen_look_and_from_colours(tmp_path: Path) -> None:
    res = hs.interview_palette(look="storybook", out_dir=tmp_path)
    roles = {c["role"] for c in res["palette"]}
    assert res["source"] == "look" and "wood" in roles and "metal" in roles
    res = hs.interview_palette(colors=["#8a5a33", {"name": "accent", "hex": "#b5402f"}], out_dir=tmp_path)
    assert [c["name"] for c in res["palette"]] == ["wood", "accent"]
    with pytest.raises(hs.HouseStyleError, match="exactly one"):
        hs.interview_palette(colors=["#000000"], look="toon", out_dir=tmp_path)


def test_worker_steps_hosted_and_house_style_from_the_library(tmp_path: Path) -> None:
    lib = tmp_path / "library"
    lib.mkdir()
    out = tmp_path / "steps"
    spec = {"hosted": True, "name": "hearth", "look": LOOK, "palette": PALETTE, "words": "chunky, warm"}
    cmd = [sys.executable, "-m", "meshwright._worker", "--out", str(out), "--library", str(lib)]
    proc = subprocess.run(cmd + ["--house-style-step", "save", "--house-style-spec", json.dumps(spec)],
                          capture_output=True, text=True, timeout=120)
    assert proc.returncode == 0, proc.stderr
    res = json.loads((out / "house_style_save.json").read_text())
    assert res["ok"] and res["files"]["sheet"] == "house_style_save.png" and (out / "house_style_save.png").is_file()
    # Searchable and fetchable as the library's new kind.
    found = search_library("warm", kind="house_style", library_dir=lib)
    assert [r["name"] for r in found["results"]] == ["hearth"]
    assert found["results"][0]["kind"] == "house_style" and found["results"][0]["version"] == 1
    assert search_library("hearth", kind="asset", library_dir=lib)["results"] == []
    entry = get_entry("hearth", library_dir=lib)
    assert entry["ok"] and entry["metadata"]["kind"] == "house_style"
    assert entry["house_style"]["palette"][0]["hex"] == "#8a5a33" and Path(entry["files"]["sheet"]).is_file()
    # A hosted build names it; the script's folder has no house style.
    script_dir = tmp_path / "job"
    script_dir.mkdir()
    (script_dir / "asset.py").write_text(HOUSE_SCRIPT, encoding="utf-8")
    rep, _ = run_build(script_dir / "asset.py", out_dir=tmp_path / "out", render="sheet", library_dir=lib,
                       house_style="hearth")
    assert rep["ok"], rep.get("errors")
    assert rep["house_style"]["source"] == "library:hearth" and _drift(rep) == []
    # The critic's check, hosted, through the worker.
    chk = subprocess.run(cmd + ["--house-style-step", "check", "--house-style-spec",
                                json.dumps({"hosted": True, "build": str(tmp_path / "out")})],
                         capture_output=True, text=True, timeout=120)
    assert chk.returncode == 0, chk.stdout + chk.stderr
    res = json.loads((out / "house_style_check.json").read_text())
    assert res["verdict"] == "on style" and (out / "house_style_check.png").is_file()
    # A bad step answers with an error code, not a traceback.
    bad = subprocess.run(cmd + ["--house-style-step", "tune", "--house-style-spec", "{}"],
                         capture_output=True, text=True, timeout=60)
    assert bad.returncode == 1 and json.loads(bad.stdout)["error"]["code"] == "invalid_house_style"


def test_house_style_check_sheet_shows_drift(tmp_path: Path) -> None:
    script = HOUSE_SCRIPT.replace('color=mw.house("accent")', 'color="#3a7bd5"')
    proj = tmp_path / "proj"
    p = _project(proj, script)
    hs.interview_save("hearth", look=LOOK, palette=PALETTE, to=proj, out_dir=tmp_path / "iv")
    rep, _ = run_build(p, out_dir=tmp_path / "out", render="view")
    res = mw.house_style_check(tmp_path / "out")
    assert res["verdict"] == "drift" and res["warning"]["code"] == "house_style_drift"
    assert Path(res["files"]["sheet"]).is_file()
    assert res["house_style"]["off_palette"] == ["#3a7bd5"]


def test_cli_and_mcp(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    from meshwright import cli
    from meshwright.mcp_server import mcp

    pal_file = tmp_path / "pal.json"
    pal_file.write_text(json.dumps({"palette": PALETTE}))
    game = tmp_path / "game"
    assert cli.main(["house-style", "save", "hearth", "--look", json.dumps(LOOK), "--palette", str(pal_file),
                     "--words", "chunky", "--to", str(game), "--out", str(tmp_path / "iv")]) == 0
    capsys.readouterr()
    assert cli.main(["house-style", "show", str(game / "house_style.json")]) == 0
    shown = json.loads(capsys.readouterr().out)
    assert shown["house_style"]["name"] == "hearth"
    assert cli.main(["house-style", "palette", "--colors", "wood=#8a5a33,sign:accent=#b5402f",
                     "--out", str(tmp_path / "iv")]) == 0
    got = json.loads(capsys.readouterr().out)
    assert [(c["name"], c["role"]) for c in got["palette"]] == [("wood", "wood"), ("sign", "accent")]
    assert cli.main(["house-style", "tune"]) == 2

    async def _run() -> None:
        res = await mcp.call_tool("house_style", {"step": "palette", "colors": ["#8a5a33"], "out_dir": str(tmp_path / "m")})
        assert json.loads(res.content[0].text)["palette"][0]["hex"] == "#8a5a33"
        assert any(getattr(b, "type", "") == "image" for b in res.content)
        bad = await mcp.call_tool("house_style", {"step": "dance"})
        assert "Error" in bad.content[0].text

    asyncio.run(_run())


# --- the demo and the examples -----------------------------------------------------------------


def test_demo_set_builds_without_drift_and_the_off_palette_one_warns(tmp_path: Path) -> None:
    demo = tmp_path / "demo"
    shutil.copytree(DEMO, demo)
    for name in ("barrel", "park_bench", "signpost"):
        rep, _ = run_build(demo / f"{name}.py", out_dir=tmp_path / name, render="none")
        assert rep["ok"], (name, rep.get("errors"))
        assert rep["house_style"]["applied"] and _drift(rep) == [], name
        assert rep["look"]["preset"] == "storybook" and rep["shape"]
    rep, _ = run_build(demo / "signpost_off_palette.py", out_dir=tmp_path / "off", render="none")
    assert len(_drift(rep)) == 1
    rep, _ = run_build(demo / "barrel_own_look.py", out_dir=tmp_path / "own", render="none")
    assert rep["house_style"]["look_from"] == "script" and len(_drift(rep)) == 1


def test_no_house_style_in_examples_or_the_library(tmp_path: Path) -> None:
    for folder in (REPO / "examples", REPO / "library"):
        assert not list(folder.rglob("house_style.json")), folder
    rep, _ = run_build(REPO / "examples" / "signpost.py", out_dir=tmp_path / "s", render="none")
    assert rep["ok"] and "house_style" not in rep
    assert not [w for w in rep["warnings"] if w["code"] == "house_style_drift"]
