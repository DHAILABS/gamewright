"""Slice 35: large sets, rooms and castles (the web session's chrome kitchen and castle gatehouse).

Texture space on large assets (per-part weights, a density target, the sheet size), sharing texture
space between copies (`part.copy()`, `share=False`, the reasons in `atlas.sharing`), charts the
atlas need not hold, and checks and pictures for rooms and big sets."""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path

import pytest

from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
FROZEN = REPO_ROOT / "tests" / "assets" / "web_frozen"
KITCHEN = FROZEN / "chrome_kitchen.py"
CASTLE = FROZEN / "castle_gate.py"
GODOT_BIN = shutil.which("godot")


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _swap(tmp_path: Path, src: Path, name: str, *subs: tuple[str, str]) -> Path:
    text = src.read_text(encoding="utf-8")
    for old, new in subs:
        assert old in text, old
        text = text.replace(old, new)
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    return p


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report["warnings"]]


def _part(report: dict, name: str) -> dict:
    return next(p for p in report["parts"] if p["name"] == name)


def _godot_ok(glb: Path) -> None:
    if GODOT_BIN is None:
        pytest.skip("godot is not installed")
    script = REPO_ROOT / "tools" / "godot_check.gd"
    out = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(script), "--", str(glb)],
        capture_output=True, text=True, timeout=180,
    )
    assert out.returncode == 0, out.stdout + out.stderr


# --- 1. Texture space on large assets -------------------------------------------------------------

ROW = """
def build(seed: int = 0):
    m = mw.material("concrete", seed=1)
    near = mw.box(0.4, 0.3, 0.3, material=m, name="near").move(left=-1)
    far = mw.box(0.4, 0.3, 0.3, material=m, name="far").move(left=1)
    {edit}
    return mw.asset("row", near, far, style="realistic"{asset})
"""


def test_texel_weight_gives_a_part_more_texture(tmp_path: Path) -> None:
    plain, _ = run_build(_write(tmp_path, "plain", ROW.format(edit="", asset="")), out_dir=tmp_path / "a", render="none")
    weighted, _ = run_build(
        _write(tmp_path, "weighted", ROW.format(edit="near = near.texels(weight=3)", asset="")),
        out_dir=tmp_path / "b", render="none",
    )
    assert plain["ok"] and weighted["ok"]
    a_near, a_far = _part(plain, "near")["px_per_m"], _part(plain, "far")["px_per_m"]
    b_near, b_far = _part(weighted, "near")["px_per_m"], _part(weighted, "far")["px_per_m"]
    assert abs(a_near - a_far) < 0.02 * a_near
    assert b_near > 2.7 * b_far, (b_near, b_far)
    # A deliberate weight is not "blurry".
    assert "texel_density" not in _codes(weighted)


def test_texel_weight_zero_is_a_token_chart(tmp_path: Path) -> None:
    rep, _ = run_build(
        _write(tmp_path, "token", ROW.format(edit="far = far.texels(weight=0)", asset="")),
        out_dir=tmp_path / "t", render="none",
    )
    assert rep["ok"]
    # A token chart is 2% of the part's density: small, but its uvs keep their winding, so the
    # tangents a game engine builds from them agree with the glb's (slice 32b's Godot test).
    assert _part(rep, "far")["px_per_m"] < 0.05 * _part(rep, "near")["px_per_m"]


def test_texels_arguments_are_checked() -> None:
    import meshwright as mw

    b = mw.box(1, 1, 1, color="#808080")
    with pytest.raises(ValueError, match="weight"):
        b.texels(weight=-1)
    with pytest.raises(ValueError, match="weight"):
        b.texels(weight=100)
    with pytest.raises(ValueError, match="give weight"):
        b.texels()
    with pytest.raises(TypeError):
        b.texels(share=1)
    with pytest.raises(ValueError, match="texture_size"):
        mw.asset("a", b, texture_size=4096)
    with pytest.raises(ValueError, match="texel_density"):
        mw.asset("a", b, texel_density=-2)
    g = mw.group("g", b, b.move(left=2).named("b2"))
    assert g.texels(weight=2).copy(name="g2") is not None


def test_texture_size_sets_the_sheet(tmp_path: Path) -> None:
    script = _write(tmp_path, "sized", ROW.format(edit="", asset=", texture_size=512"))
    std, _ = run_build(script, out_dir=tmp_path / "s", render="none")
    fin, _ = run_build(script, out_dir=tmp_path / "f", render="none", quality="final")
    assert std["atlas"]["size"] == 256
    assert fin["atlas"]["size"] == 512


def test_texel_density_target_grows_the_final_sheet_and_warns_both_ways(tmp_path: Path) -> None:
    # Two 0.4 m boxes pack to about 380 px/m on a 512 sheet and 1,500 px/m on 2048.
    low = _write(tmp_path, "low", ROW.format(edit="", asset=", texture_size=512, texel_density=100"))
    rep_low, _ = run_build(low, out_dir=tmp_path / "l", render="none", quality="final")
    assert rep_low["atlas"]["size"] == 512
    assert rep_low["atlas"]["target_ppm"] == 100
    assert "texel_density" not in _codes(rep_low)

    grow = _write(tmp_path, "grow", ROW.format(edit="", asset=", texture_size=512, texel_density=1000"))
    rep_grow, _ = run_build(grow, out_dir=tmp_path / "g", render="none", quality="final")
    assert rep_grow["atlas"]["size"] == 2048
    assert rep_grow["atlas"]["texel_density_ppm"] >= 1000
    assert "texel_density" not in _codes(rep_grow)

    high = _write(tmp_path, "high", ROW.format(edit="", asset=", texel_density=9000"))
    rep_high, _ = run_build(high, out_dir=tmp_path / "h", render="none", quality="final")
    assert rep_high["atlas"]["size"] == 2048
    issues = [w for w in rep_high["warnings"] if w["code"] == "texel_density"]
    assert len(issues) == 1
    w = issues[0]
    assert w["class"] == "fixable"
    assert "9000" in w["message"] and "largest by area" in w["message"]
    assert w["parts"] and set(w["parts"]) <= {"near", "far"}
    # A standard build judges the target scaled to its sheet (half the final one).
    rep_std, _ = run_build(high, out_dir=tmp_path / "hs", render="none")
    assert rep_std["atlas"]["target_ppm"] == pytest.approx(4500, abs=0.01)
    assert "texel_density" in _codes(rep_std)


def test_collapsed_atlas_warns_without_a_target(tmp_path: Path) -> None:
    # 6,000 small unequal blocks over 200 m: the sheet falls to a few px/m.
    body = """
def build(seed: int = 0):
    m = mw.material("concrete", seed=1)
    parts = []
    for i in range(60):
        for j in range(100):
            parts.append(mw.box(1.0 + 0.001 * j, 1.0, 1.0 + 0.001 * i, material=m, name=f"b_{i}_{j}").move(left=i * 3.2, front=j * 2.1))
    return mw.asset("sprawl", *parts, style="realistic", budget=200000)
"""
    rep, _ = run_build(_write(tmp_path, "sprawl", body), out_dir=tmp_path / "s", render="none", timeout=600)
    assert rep["ok"]
    issues = [w for w in rep["warnings"] if w["code"] == "texel_density" and w.get("class") == "fixable"]
    assert issues, rep["atlas"]
    assert issues[0]["texel_density_ppm"] < 2.0


# --- 2. Sharing texture space between copies ------------------------------------------------------

SHARE = """
def build(seed: int = 0):
    m = mw.material("concrete", seed=1)
    a = mw.box(0.5, 0.3, 0.2, material=m, name="a")
    placed = [a.move(left=i * 0.6).named(f"placed_{i}") for i in range(3)]
    b = mw.box(0.4, 0.3, 0.2, material=m, name="b").move(up=1)
    copies = [b.copy(name=f"copy_{i}").move(left=i * 0.6) for i in range(3)]
    c = mw.box(0.3, 0.3, 0.2, material=m, name="c").move(up=2)
    lone = [c.copy(name=f"lone_{i}").move(left=i * 0.6).texels(share=False) for i in range(2)]
    g = mw.box(0.2, 0.3, 0.2, material=mw.material("granite"), name="g").move(up=3)
    stone = [g.copy(name=f"stone_{i}").move(left=i * 0.6) for i in range(2)]
    return mw.asset("share", *placed, *copies, *lone, *stone, style="realistic")
"""


def test_copy_shares_and_the_reasons_are_reported(tmp_path: Path) -> None:
    rep, _ = run_build(_write(tmp_path, "share", SHARE), out_dir=tmp_path / "s", render="none")
    assert rep["ok"]
    sharing = {tuple(e["parts"]): e for e in rep["atlas"]["sharing"]}
    copies = sharing[("copy_0", "copy_1", "copy_2")]
    assert copies["shared"] == 3 and "reason" not in copies
    placed = sharing[("placed_0", "placed_1", "placed_2")]
    assert placed["shared"] == 0 and "part.copy()" in placed["reason"]
    lone = sharing[("lone_0", "lone_1")]
    assert lone["shared"] == 0 and "share=False" in lone["reason"]
    stone = sharing[("stone_0", "stone_1")]
    assert stone["shared"] == 0 and "granite" in stone["reason"]
    # Copies that share cost their texture once.
    assert rep["atlas"]["shared_groups"] == 1


# --- 3. Charts the atlas need not hold ------------------------------------------------------------


def test_bevel_charts_are_packed_with_their_faces(tmp_path: Path) -> None:
    body = """
def build(seed: int = 0):
    m = mw.material("concrete", seed=1)
    a = mw.box(0.4, 0.3, 0.3, material=m, bevel=0.03, name="bevelled")
    b = mw.box(0.4, 0.3, 0.3, material=m, name="plain").move(left=1)
    return mw.asset("bevels", a, b, style="realistic")
"""
    rep, _ = run_build(_write(tmp_path, "bevels", body), out_dir=tmp_path / "b", render="none")
    assert rep["ok"]
    assert _part(rep, "plain")["uv_charts"] == 6
    # A bevelled box was 22 charts (6 faces, 12 strips, corners); its strips now fold onto faces.
    assert _part(rep, "bevelled")["uv_charts"] <= 8
    assert _part(rep, "bevelled")["uv_stretch"] < 1.5


def test_buried_faces_are_dropped(tmp_path: Path) -> None:
    body = """
def build(seed: int = 0):
    m = mw.material("concrete", seed=1)
    big = mw.box(1.0, 1.0, 1.0, material=m, name="big")
    parts = [big]
    if {inner}:
        parts.append(mw.box(0.6, 0.6, 0.6, material=m, name="inside").move(up=0.2))
    return mw.asset("buried", *parts, style="realistic")
"""
    alone, _ = run_build(_write(tmp_path, "alone", body.format(inner=False)), out_dir=tmp_path / "a", render="none")
    with_inner, _ = run_build(_write(tmp_path, "inner", body.format(inner=True)), out_dir=tmp_path / "i", render="none")
    assert alone["ok"] and with_inner["ok"]
    # The box inside costs the atlas a token chart, not 2.16 m² of texture.
    assert with_inner["atlas"]["texel_density_ppm"] > 0.95 * alone["atlas"]["texel_density_ppm"]


def test_slanted_charts_are_packed_turned(tmp_path: Path) -> None:
    body = """
def build(seed: int = 0):
    m = mw.material("oak", seed=1)
    stringer = mw.extrude([(0.0, 0.0), (11.0, 6.4), (11.0, 6.7), (0.0, 0.3)], 0.06, material=m, name="stringer")
    crates = [mw.box(1.0 + 0.01 * i, 1.0, 1.0, material=m, name=f"crate_{i}").move(left=2 + 1.2 * i, front=3) for i in range(16)]
    return mw.asset("stair", stringer, *crates, style="realistic")
"""
    rep, _ = run_build(_write(tmp_path, "stair", body), out_dir=tmp_path / "s", render="none")
    assert rep["ok"]
    # Packed by its upright box (11 x 6.7 m) the stringer's sides held the set to 60 px/m on
    # v2026.12.06.14; turned along its length the set reaches the limit its 12.7 m side sets.
    assert rep["atlas"]["texel_density_ppm"] > 72


# --- 4. Checks and pictures for rooms and big sets ------------------------------------------------

ROOM = """
def build(seed: int = 0):
    plaster = mw.material("plaster", seed=1)
    oak = mw.material("oak", seed=2)
    P = mw.Point
    walls = [
        mw.box(4.196, 0.1, 3.196, material=plaster, name="floor").place("bottom", at=P(0, 0, 0)),
        mw.box(4.4, 0.1, 3.4, material=plaster, name="ceiling").place("bottom", at=P(0, 2.7, 0)),
        mw.box(0.1, 2.7, 3.4, material=plaster, name="wall_left").place("bottom", at=P(2.15, 0, 0)),
        mw.box(0.1, 2.7, 3.4, material=plaster, name="wall_right").place("bottom", at=P(-2.15, 0, 0)),
        mw.box(4.2, 2.7, 0.1, material=plaster, name="wall_back").place("bottom", at=P(0, 0, -1.65)),
        mw.box(4.2, 2.7, 0.1, material=plaster, name="wall_front").place("bottom", at=P(0, 0, 1.65)),
    ]
    table = mw.box(1.0, 0.75, 0.6, material=oak, name="table").place("bottom", at=P(0, 0.1, -0.8))
    lamp = mw.box(0.3, 0.06, 0.3, color="#fff2c0", name="lamp").place("top", at=P(0, 2.7, 0)).glow("#ffd890", strength=2.5)
    return mw.asset("room", *walls, table, lamp, style="realistic"{asset})
"""


def test_a_room_is_judged_from_inside(tmp_path: Path) -> None:
    outside, _ = run_build(_write(tmp_path, "out", ROOM.format(asset="")), out_dir=tmp_path / "o", timeout=120)
    assert outside["ok"], outside["errors"]
    assert {"hidden_parts", "glow_unlit"} <= set(_codes(outside))
    inside, _ = run_build(
        _write(tmp_path, "in", ROOM.format(asset=", interior=True")), out_dir=tmp_path / "i", timeout=120
    )
    assert inside["ok"], inside["errors"]
    assert not {"hidden_parts", "glow_unlit"} & set(_codes(inside)), inside["warnings"]
    # Named eye points are taken too, and checked.
    named, _ = run_build(
        _write(tmp_path, "named", ROOM.format(asset=", interior=[(0, 1.6, 1.2), mw.Point(1, 1, 0)]")),
        out_dir=tmp_path / "n",
        timeout=120,
    )
    assert named["ok"] and "hidden_parts" not in _codes(named)
    bad, _ = run_build(_write(tmp_path, "bad", ROOM.format(asset=", interior='yes'")), out_dir=tmp_path / "b")
    assert not bad["ok"] and "interior" in bad["errors"][0]["message"]


def test_focus_direction_and_inside_camera_render(tmp_path: Path) -> None:
    script = _write(tmp_path, "room", ROOM.format(asset=", interior=True"))
    rep, _ = run_build(
        script,
        out_dir=tmp_path / "v",
        render="focus: table, focus: table from back, inside at=(0, 1.6, 1.2) look=(0, 0.8, -1.2), sheet",
        timeout=180,
    )
    assert rep["ok"], rep["errors"]
    files = rep["files"]
    views = files["views"]
    front = Path(views["focus: table"])
    back = Path(views["focus: table from back"])
    inside = Path(views["inside at=(0, 1.6, 1.2) look=(0, 0.8, -1.2)"])
    assert front.name == "room_focus_table.png" and back.name == "room_focus_table_from_back.png"
    for p in (front, back, inside):
        assert p.is_file() and p.stat().st_size > 10_000
    # Seen from outside, the closed room's front wall hides the table: the default focus shows a
    # plain wall; from the back the wall in front of the table is cut away and the table shows.
    assert front.read_bytes() != back.read_bytes()
    # (Clipping at the lens, so the floor under an inside camera is drawn, is tested in Rust:
    # tests_slice35.rs, near_plane_clipping_keeps_the_part_in_front.)
    # The list asks for the sheet, so `<name>.png` is the sheet's picture and the first focus
    # picture is listed under its own name.
    assert files["renders"]["focus: table"] == str(front)
    assert Path(files["png"]).name == "room.png" and Path(files["sheet"]).is_file()
    # An unknown direction is refused, naming the directions.
    bad, _ = run_build(script, out_dir=tmp_path / "b", render="focus: table from behind", timeout=120)
    assert not bad["ok"] and "back right" in bad["errors"][0]["message"]
    worse, _ = run_build(script, out_dir=tmp_path / "w", render="inside at=(0,1.6) look=(0,1,0)", timeout=120)
    assert not worse["ok"] and "at=" in worse["errors"][0]["message"]


def test_only_with_no_match_is_an_error_naming_the_nearest_parts(tmp_path: Path) -> None:
    rep, _ = run_build(KITCHEN, out_dir=tmp_path / "o", render="none", only="microwav_door")
    assert not rep["ok"] and rep["errors"][0]["code"] == "invalid_only"
    msg = rep["errors"][0]["message"]
    assert '"microwav_door"' in msg and "microwave_door" in msg.split("nearest names:")[1][:40]
    focus, _ = run_build(KITCHEN, out_dir=tmp_path / "f", render="focus: microwave_dor", timeout=120)
    assert not focus["ok"] and "microwave_door" in focus["errors"][0]["message"].split("nearest names:")[1]


def test_the_studio_floor_follows_the_assets_own_ground(tmp_path: Path) -> None:
    body = """
def build(seed: int = 0):
    turf = mw.material("concrete", tint="#5f7a3a", seed=1)
    water = mw.material("concrete", tint="#3b6f8f", seed=2)
    P = mw.Point
    near = mw.box(6.0, 1.0, 2.0, material=turf, name="ground_front").place("top", at=P(0, 0, 2.0))
    far = mw.box(6.0, 1.0, 2.0, material=turf, name="ground_back").place("top", at=P(0, 0, -2.0))
    bed = mw.box(6.0, 0.2, 2.0, material=turf, name="moat_bed").place("bottom", at=P(0, -1.0, 0))
    moat = mw.box(6.0, 0.05, 2.0, material=water, name="moat_water").place("top", at=P(0, -0.4, 0))
    hut = mw.box(1.5, 2.0, 1.5, material=turf, name="hut").place("bottom", at=P(0, -0.1, -2.0))
    return mw.asset("moat", near, far, bed, moat, hut, style="realistic")
"""
    rep, _ = run_build(_write(tmp_path, "moat", body), out_dir=tmp_path / "m", render="top", timeout=120)
    assert rep["ok"], rep["errors"]
    # The ground, the moat's bed and its water lie below y = 0 on purpose; the hut set 0.1 m into
    # the ground is within the third a part may sink.
    assert not {"sunk_too_deep", "not_grounded"} & set(_codes(rep)), rep["warnings"]
    # The picture's floor drops to the ground's underside, so the water 0.4 m below y = 0 shows
    # from above (tests_slice35.rs, the_studio_floor_drops_under_an_assets_own_ground).
    assert Path(rep["files"]["png"]).is_file()


KITCHEN_SWAPS = (
    # The film flies into the microwave: it gets four times the texture; the hood's slotted
    # filters 2.5 times, so their slots bake as slots; the rest of the room is seen from metres.
    (
        "plate, wave_cover, cav_lamp, controls, door, knuckles)",
        "plate, wave_cover, cav_lamp, controls, door, knuckles).texels(weight=4)",
    ),
    (
        '"top", at=P(HOB_X + sx, hood_y, ZB + 0.24)) for nm, sx',
        '"top", at=P(HOB_X + sx, hood_y, ZB + 0.24)).texels(weight=2.5) for nm, sx',
    ),
    # The work-arounds for the checks give way to interior= with the film's cameras: the room's
    # open front, the hob seen from below, the cooking space.
    ('    mw.allow("hidden_parts", reason="a room seen from inside: the film camera sees parts that the five outside views cannot")\n', ""),
    ('    mw.allow("glow_unlit", hood_lamps, reason="the hood lamps shine down on the hob; the film camera sees them from below")\n', ""),
    ('    mw.allow("glow_unlit", cav_lamp, reason="the lamp is on the ceiling of the cooking space; the film camera ends inside and sees it")\n', ""),
    (
        'palette=pal, style="realistic", budget=90000,',
        'palette=pal, style="realistic", budget=90000, interior=[(0, 1.6, 2.0), (1.0, 1.15, -1.55), (0, 1.1, -1.72)],',
    ),
)


@pytest.mark.parametrize("which", ["kitchen", "castle"])
def test_frozen_sets_build_clean_and_sharp_within_the_hosted_limit(tmp_path: Path, which: str) -> None:
    if which == "kitchen":
        script = _swap(tmp_path, KITCHEN, "kitchen", *KITCHEN_SWAPS)
        close, floor = "microwave_", 200.0
    else:
        # The castle without its work-around for sunk_too_deep (the moat's ground, water and
        # banks lie below y = 0 on purpose); its gate wall is what the film flies at.
        script = _swap(
            tmp_path,
            CASTLE,
            "castle",
            (
                "    for part in (*ground.parts, *[q for g in banks for q in g.parts]):\n"
                '        mw.allow("sunk_too_deep", part, reason="the moat lies below the ground\'s top at y = 0: its ground, water and stone bank")\n',
                "",
            ),
        )
        close, floor = "gate_front", 40.0
    best = None
    for attempt in range(3):
        rep, _ = run_build(script, out_dir=tmp_path / f"o{attempt}", quality="final", timeout=120)
        assert rep["ok"], rep["errors"]
        total = rep["timings_ms"]["total"]
        best = total if best is None else min(best, total)
        if best < 30_000:
            break
    # The hosted service stops a build after 30 s.
    assert best is not None and best < 30_000, best
    if which == "kitchen":
        # Judged from inside, only parts no camera in the room can see stay hidden: floor tiles
        # under the counter's plinth, splashback tiles behind the fridge and the hood's back plate
        # behind its filters. The lamps are seen (no glow_unlit).
        others = [w for w in rep["warnings"] if w["code"] != "hidden_parts"]
        assert not others, others
        hidden = next((w["parts"] for w in rep["warnings"] if w["code"] == "hidden_parts"), [])
        assert len(hidden) <= 8, hidden
        assert all(n.startswith(("floor_tile_", "splash_tile_", "hood_filter_back")) for n in hidden), hidden
    else:
        assert rep["clean"], rep["warnings"]
        assert rep["atlas"]["texel_density_ppm"] >= floor
    ppm = [p["px_per_m"] for p in rep["parts"] if p.get("px_per_m") and p["name"].startswith(close)]
    assert ppm and min(ppm) >= floor, (min(ppm), floor)
    _godot_ok(Path(rep["files"]["glb"]))
