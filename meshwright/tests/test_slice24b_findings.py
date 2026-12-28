"""Slice 24b: findings from fur, hair and feather cards (the web session's horned owl and knight's
helmet, and slice 24's own fox): cards on regions only, feather rows that point where asked and lie on
a body, the small-part warning, deformers on cards, hair flow on a small root, a part seen through its
cards, and the fox's new look."""

from __future__ import annotations

import json
import math
import struct
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
FROZEN = REPO_ROOT / "tests" / "assets" / "web_frozen"
OWL = FROZEN / "horned_owl.py"
HELMET = FROZEN / "knights_helmet.py"
STYLES = ["flat", "toon", "painted", "realistic"]


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report["warnings"]]


# --- reading card strips back out of a .glb -------------------------------------------------------

_COMP = {5126: ("f", 4), 5125: ("I", 4), 5123: ("H", 2), 5121: ("B", 1)}
_NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def _glb(path: Path) -> tuple[dict, bytes]:
    data = Path(path).read_bytes()
    jlen = struct.unpack_from("<I", data, 12)[0]
    g = json.loads(data[20 : 20 + jlen])
    off = 20 + jlen
    blen = struct.unpack_from("<I", data, off)[0]
    return g, data[off + 8 : off + 8 + blen]


def _accessor(g: dict, binb: bytes, i: int) -> list[tuple]:
    a = g["accessors"][i]
    bv = g["bufferViews"][a["bufferView"]]
    fmt, size = _COMP[a["componentType"]]
    n = _NCOMP[a["type"]]
    start = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    stride = bv.get("byteStride", size * n)
    return [struct.unpack_from("<" + fmt * n, binb, start + k * stride) for k in range(a["count"])]


def _card_strips(glb: Path, part: str, segs: int) -> list[tuple[tuple, tuple]]:
    """(end_a, end_b) of every card of the mesh named `part` (an unskinned mesh at the origin, as
    the helmet's plume)."""
    g, binb = _glb(glb)
    out = []
    for mesh in g["meshes"]:
        if mesh.get("name") != part:
            continue
        for prim in mesh["primitives"]:
            pos = _accessor(g, binb, prim["attributes"]["POSITION"])
            uv = _accessor(g, binb, prim["attributes"]["TEXCOORD_0"])
            idx = [int(i[0]) for i in _accessor(g, binb, prim["indices"])]
            per = 2 * segs * 3
            for c in range(len(idx) // per):
                corners = {idx[k] for k in range(c * per, (c + 1) * per)}
                vs = [uv[i][1] for i in corners]
                lo, hi = min(vs), max(vs)

                def mean(v0: float) -> tuple:
                    sel = [pos[i] for i in corners if abs(uv[i][1] - v0) < 1e-6]
                    return tuple(sum(p[k] for p in sel) / len(sel) for k in range(3))

                out.append((mean(hi), mean(lo)))
    return out


def _roots_first(strips: list[tuple[tuple, tuple]], near: tuple) -> list[tuple[tuple, tuple]]:
    """Orient each strip root first: the root is the end nearer `near` on average over the set."""
    da = sum(math.dist(a, near) for a, _ in strips)
    db = sum(math.dist(b, near) for _, b in strips)
    return strips if da <= db else [(b, a) for a, b in strips]


# --- the frozen owl and helmet --------------------------------------------------------------------


# Toon warnings on the scripts' own solid parts, outside this slice: each lies wholly on the unlit
# side (a root of the stump, the right chin strap and its rivet), so every pixel lands in the shadow
# band. Recorded in NOTES for a later slice; nothing else may warn.
NOT_CARDS = {
    "horned_owl": {("toon_banding", "root_2")},
    "knights_helmet": {("toon_banding", "chin_strap_right"), ("toon_banding", "strap_rivet_right")},
}


def _card_clean(rep: dict, style: str) -> None:
    assert rep["ok"] is True, rep["errors"]
    seen = {(w["code"], w.get("part")) for w in rep["warnings"]}
    allowed = NOT_CARDS[rep["asset"]] if style == "toon" else set()
    assert seen <= allowed, rep["warnings"]


@pytest.mark.parametrize("style", STYLES)
def test_frozen_owl_builds_clean_in_every_style(tmp_path: Path, style: str) -> None:
    rep, _ = run_build(OWL, out_dir=tmp_path / style, style=style, render="sheet", timeout=300)
    _card_clean(rep, style)
    assert {c["part"] for c in rep["cards"]} >= {"plumage", "crown", "wing_l", "tail", "leg_down_1", "ear_tuft_l"}


@pytest.mark.parametrize("style", STYLES)
def test_frozen_helmet_builds_clean_in_every_style(tmp_path: Path, style: str) -> None:
    rep, _ = run_build(HELMET, out_dir=tmp_path / style, style=style, render="sheet", timeout=300)
    _card_clean(rep, style)


HELMET_ALLOW = '    mw.allow("hidden_parts", root, reason="the stalk the horsehair grows from; the hair covers it all round")\n'
HELMET_ALONG = "groom=mw.groom(along=arc, lift=0.22, clump=0.3, droop=0.7, spread=18))"
HELMET_FLOW = "groom=mw.groom((0.8, 0.15, -0.45), lift=0.4, droop=0.85))"
HELMET_ARC_ROOT = "root = mw.blob(mw.capsule(arc, radius=0.010, end_radius=0.006)"
HELMET_UPRIGHT_ROOT = (
    "root = mw.blob(mw.capsule((top.x, top.y - 0.006, top.z), (top.x, top.y + 0.02, top.z), radius=0.009, end_radius=0.006)"
)


def _helmet_variant(tmp_path: Path, name: str, *swaps: tuple[str, str]) -> Path:
    text = HELMET.read_text(encoding="utf-8")
    for old, new in swaps:
        assert old in text, old
        text = text.replace(old, new)
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    return p


def test_a_part_seen_through_its_cards_is_not_hidden(tmp_path: Path) -> None:
    # 2c.3: without its mw.allow work-around the plume's root, inside its hair, counts as seen.
    script = _helmet_variant(tmp_path, "no_allow", (HELMET_ALLOW, ""))
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="sheet", timeout=300)
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    assert any(p["name"] == "plume_root" for p in rep["parts"])
    assert not any(i["code"] == "hidden_parts" for i in rep["warnings"] + rep.get("checks_skipped", []) if isinstance(i, dict))


@pytest.mark.parametrize("root", ["arc", "upright"])
def test_hair_flow_and_droop_hold_on_a_small_root(tmp_path: Path, root: str) -> None:
    # 2c.2: the web session's first groom, a flow vector with lift and droop, on the plume's root.
    swaps = [(HELMET_ALONG, HELMET_FLOW), (HELMET_ALLOW, "")]
    if root == "upright":
        swaps.append((HELMET_ARC_ROOT, HELMET_UPRIGHT_ROOT))
    script = _helmet_variant(tmp_path, f"flow_{root}", *swaps)
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=300)
    assert rep["ok"] is True, rep["errors"]
    strips = _card_strips(Path(rep["files"]["glb"]), "plume", 3)
    assert len(strips) > 100
    # The roots sit together on the small stalk; orient each strip from the stalk.
    centre = tuple(sum(a[k] + b[k] for a, b in strips) / (2 * len(strips)) for k in range(3))
    spread_a = sum(math.dist(a, centre) for a, _ in strips)
    spread_b = sum(math.dist(b, centre) for _, b in strips)
    strips = strips if spread_a <= spread_b else [(b, a) for a, b in strips]
    flat = (0.8 / math.hypot(0.8, 0.45), 0.0, -0.45 / math.hypot(0.8, 0.45))
    heading, steep, drop = 0.0, 0, 0.0
    for a, b in strips:
        d = tuple(b[k] - a[k] for k in range(3))
        n = math.sqrt(sum(x * x for x in d))
        d = tuple(x / n for x in d)
        h = math.hypot(d[0], d[2]) or 1.0
        heading += (d[0] * flat[0] + d[2] * flat[2]) / h
        steep += d[1] > 0.7
        drop += b[1] - a[1]
    heading /= len(strips)
    # Most strands head the flow's way; hardly any stands up more than 45 degrees; the tips droop.
    assert heading > 0.8, heading
    assert steep < 0.05 * len(strips), (steep, len(strips))
    assert drop / len(strips) < 0.0


def test_deform_on_hair_keeps_the_cards(tmp_path: Path) -> None:
    # 2c.1: a lattice on a hair part moves the cards; the strand atlas and alpha stay.
    script = _write(tmp_path, "bent_plume", """
def build(seed=0):
    root = mw.blob(mw.capsule((0, 0.3, 0), (0, 0.34, 0), radius=0.02), detail=0.004, color="#4a1512", name="root")
    hair = root.hair(0.08, 30000, color="#8e1f1c", tip="#c8443a", seed=seed, name="plume",
                     groom=mw.groom("up", lift=0.6))
    lat = mw.lattice(hair, divisions=(2, 2, 2)).move_point("top", left=0.03)
    hair = hair.deform(lat)
    post = mw.cylinder(0.01, 0.3, color="#4a3120", name="post").place("bottom", at=mw.ORIGIN)
    return mw.asset("bent_plume", post, root, hair, style="realistic")
""")
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, rep["errors"]
    (c,) = rep["cards"]
    assert c["part"] == "plume" and c["cards"] > 100
    g, _ = _glb(Path(rep["files"]["glb"]))
    (mesh,) = [m for m in g["meshes"] if m.get("name") == "plume"]
    mat = g["materials"][mesh["primitives"][0]["material"]]
    assert mat["alphaMode"] == "MASK" and mat["doubleSided"] is True
    assert "baseColorTexture" in mat["pbrMetallicRoughness"]


def test_reshaping_deformers_refuse_cards_with_a_message() -> None:
    root = mw.blob(mw.sphere(0.03), detail=0.005, color="#4a1512", name="root").place("bottom", at=(0, 0.3, 0))
    hair = root.hair(0.08, 20000, color="#8e1f1c", name="plume")
    with pytest.raises(ValueError, match=r"plume.*groom\(along=path\)"):
        hair.inflate(0.01)
    with pytest.raises(ValueError, match="plume"):
        hair.push((0.0, 0.33, 0.03), radius=0.02, depth=0.005)


# --- cards on regions only ------------------------------------------------------------------------


def test_only_grows_cards_in_the_named_regions(tmp_path: Path) -> None:
    # 1.1: the owl's face discs as regions of the head, not parts of their own.
    script = _write(tmp_path, "face", """
def build(seed=0):
    head = mw.blob(mw.ellipsoid(0.084, 0.068, 0.076), detail=0.006, color="#3d2f22", name="head").place("bottom", at=(0, 0.3, 0))
    c = head.at("center")
    discs = [mw.fur_patch((s * 0.036, c.y + 0.01, c.z + 0.07), 0.04) for s in (1, -1)]
    face = head.fur(0.024, 34000, color="#f0e9d8", tip="#b98c5a", segments=2, only=discs, seed=seed, name="face_fur",
                    groom=mw.groom("front", lift=0.1))
    post = mw.cylinder(0.02, 0.3, color="#4a3120", name="post").place("bottom", at=mw.ORIGIN)
    return mw.asset("face", post, head, face, style="realistic")
""")
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, rep["errors"]
    (c,) = rep["cards"]
    # Two discs of 4 cm radius at 34000 per m^2, fading over their outer 45%: about 2 x 90 cards.
    assert 120 < c["cards"] < 260, c["cards"]
    # The same call without only= covers the whole head, many times more.
    whole = script.read_text().replace(" only=discs,", "")
    p2 = tmp_path / "whole.py"
    p2.write_text(whole)
    rep2, _ = run_build(p2, out_dir=tmp_path / "out2", render="none")
    assert rep2["cards"][0]["cards"] > 4 * c["cards"]


def test_only_errors_name_the_problem() -> None:
    ball = mw.blob(mw.sphere(0.05), detail=0.008, color="#7a3418", name="ball").place("bottom", at=(0, 0.1, 0))
    with pytest.raises(TypeError, match="only"):
        ball.fur(0.02, 3000, only=[(0, 0, 0)])
    with pytest.raises(ValueError, match="only"):
        ball.fur(0.02, 3000, only=[])
    with pytest.raises(ValueError, match="only="):
        ball.fur(0.02, 3000, only=[mw.fur_patch((1, 1, 1), 0.05)])
    with pytest.raises(ValueError, match="density=0"):
        ball.fur(0.02, 3000, only=[mw.fur_patch((0, 0.2, 0), 0.05, density=0.0)])


# --- feather rows ---------------------------------------------------------------------------------


def test_feather_row_takes_on_and_lift_and_refuses_up_with_on() -> None:
    body = mw.blob(mw.ellipsoid(0.088, 0.12, 0.082), detail=0.008, color="#3d2f22", name="body").place("bottom", at=(0, 0.3, 0))
    quill = mw.feather(0.16, 0.042, 0.12, color="#4e3a28", tip="#9c7f58")
    edge = mw.path((0.078, 0.69 - 0.3 + 0.12, 0.03), (0.092, 0.42, -0.01), (0.086, 0.37, -0.045))
    wing = mw.feather_row(quill, along=edge, count=10, toward="down", on=body, seed=0, name="wing")
    assert isinstance(wing, mw.Part)
    lifted = mw.feather_row(quill, along=edge, count=10, toward="down", on=body, lift=0.3, name="wing2")
    assert isinstance(lifted, mw.Part)
    with pytest.raises(ValueError, match="up= or on="):
        mw.feather_row(quill, along=edge, count=10, toward="down", up="left", on=body)
    with pytest.raises(ValueError, match="lift"):
        mw.feather_row(quill, along=edge, count=10, lift=2.0)
    with pytest.raises(TypeError, match="on"):
        mw.feather_row(quill, along=edge, count=10, on="body")


# --- small parts ----------------------------------------------------------------------------------


LEGS = """
def build(seed=0):
    leg = mw.blob(mw.capsule((0.036, 0.075, 0.02), (0.036, 0.012, 0.04), radius=0.024, end_radius=0.02),
                  detail=0.005, color="#d8c8a8", name="leg_1")
    down = leg.fur(0.018, {density}, color="#d8c8a8", tip="#f0e9d8", segments=2, seed=seed, name="leg_down_1",
                   groom=mw.groom("down", lift=0.25, spread=16))
    return mw.asset("legs", leg, down, style="realistic")
"""


def test_sparse_fur_on_a_small_part_is_a_fixable_warning(tmp_path: Path) -> None:
    # 1.3: the owl's first legs, 1.8 cm fur at 14000 per m^2 on 2 cm capsules.
    rep, _ = run_build(_write(tmp_path, "thin", LEGS.format(density=14000)), out_dir=tmp_path / "a", render="none")
    (w,) = [w for w in rep["warnings"] if w["code"] == "cards_sparse"]
    assert w["class"] == "fixable"
    assert w["part"] == "leg_down_1" and w["parts"] == ["leg_down_1", "leg_1"]
    assert "Raise density to about" in w["message"]
    want = int(w["message"].split("Raise density to about ")[1].split(",")[0])
    rep2, _ = run_build(_write(tmp_path, "full", LEGS.format(density=want)), out_dir=tmp_path / "b", render="none")
    assert "cards_sparse" not in _codes(rep2), rep2["warnings"]


# --- the fox --------------------------------------------------------------------------------------


@pytest.mark.parametrize("style", ["realistic", "painted", "toon"])
def test_the_fox_keeps_its_budget_and_draws_soft_clumps_in_toon(tmp_path: Path, style: str) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / "fox.py", out_dir=tmp_path / style, style=style, render="none")
    assert rep["ok"] is True and rep["warnings"] == [], rep["warnings"]
    assert rep["triangles"] <= 42000
    coat = next(c for c in rep["cards"] if c["part"] == "coat")
    if style == "toon":
        # One soft clump of 48 triangles per 20 cards at most (short face cards get none).
        assert coat["drawn_as"] == "tufts"
        assert coat["triangles"] <= (coat["cards"] // 20 + 1) * 48
        assert coat["triangles"] % 48 == 0
    else:
        assert coat["drawn_as"] == "cards"


def test_the_fox_library_entry_is_the_example() -> None:
    assert (REPO_ROOT / "library" / "fox" / "asset.py").read_text() == (REPO_ROOT / "examples" / "fox.py").read_text()
