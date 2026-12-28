"""Slice 34: the carousel's findings (deformers, the knife, signatures, limits that name the call)."""

from __future__ import annotations

import ast
import inspect
import json
import re
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright._where import describe, where_stopped

from slice34_variants import helmet_without_workarounds

REPO = Path(__file__).resolve().parent.parent


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{name}", render=kw.pop("render", "none"), **kw)
    return rep


def _part(rep, name):
    return next(p for p in rep["parts"] if p["name"] == name)


def _codes(rep):
    return sorted({w["code"] for w in rep["warnings"]})


STEPPED = """
import meshwright as mw

def build(seed=0):
    steel = mw.material("steel")
    helm = mw.lathe(
        [(0.0, 0.0), (0.099, 0.0), (0.103, 0.003), (0.103, 0.010), (0.100, 0.014), (0.099, 0.06),
         (0.099, 0.15), (0.094, 0.204), (0.071, 0.254), (0.032, 0.289), (0.0, 0.300)],
        sides=64, material=steel, name="helm").smooth(40).place("bottom", at=mw.ORIGIN)
    rim = mw.band_around(helm, at=AT, width=0.018, thickness=0.003, material=steel, name="band")
    return mw.asset("band", helm, rim, budget=40000)
"""


def test_band_on_a_stepped_rim_costs_about_what_a_band_on_a_smooth_wall_costs(tmp_path: Path) -> None:
    smooth = _build(tmp_path, "smooth", STEPPED.replace("AT", "0.184"))
    best = 1e9
    for _ in range(3):
        t0 = time.perf_counter()
        stepped = _build(tmp_path, "stepped", STEPPED.replace("AT", "0.016"))
        best = min(best, time.perf_counter() - t0)
    assert stepped["ok"] and stepped["clean"], stepped["warnings"]
    # Before: 22,316 triangles and 30 s for this band (an inside_out warning too).
    assert _part(stepped, "band")["triangles"] <= 3 * max(_part(smooth, "band")["triangles"], 1000)
    assert best < 10.0


def test_push_on_an_open_lathe_keeps_the_lathe_uvs(tmp_path: Path) -> None:
    body = """
import meshwright as mw

def build(seed=0):
    m = mw.material("burlap")
    prof = [(0.12, 0.0), (0.19, 0.06), (0.2, 0.22), (0.16, 0.4), (0.07, 0.47), (0.06, 0.5), (0.1, 0.56)]
    sack = mw.lathe(prof, sides=12, smooth=True, material=m, name="sack").smooth(60).place("bottom", at=mw.ORIGIN)
    if DENT:
        sack = sack.push(sack.at("front").move(up=-0.1), radius=0.05, depth=0.01)
    return mw.asset("sack", sack, budget=40000)
"""
    plain = _build(tmp_path, "plain", body.replace("DENT", "False"), style="painted")
    dented = _build(tmp_path, "dented", body.replace("DENT", "True"), style="painted")
    assert "uv_stretch" not in _codes(dented), dented["warnings"]  # was 1.81x over 67 %
    assert _part(dented, "sack")["uv_stretch"] <= _part(plain, "sack")["uv_stretch"] + 0.05


KNIFE = """
import meshwright as mw

def build(seed=0):
    steel = mw.material("steel")
    dark = mw.material(mw.base("#2a2826", roughness=0.95, name="shadow"))
    helm = mw.lathe([(0.0, 0.0), (0.0985, 0.0), (0.098, 0.06), (0.099, 0.12), (0.1, 0.15), (0.099, 0.176),
                     (0.094, 0.204), (0.085, 0.23), (0.071, 0.254), (0.053, 0.274), (0.032, 0.289), (0.0, 0.3)],
                    sides=64, material=steel, name="helm").smooth(40).place("bottom", at=mw.ORIGIN)
    front = helm.faces(facing="front", within=70)
    helm = helm.knife(mw.rect(0.05, 0.010), on=front, at=[(-0.032, 0.03), (0.032, 0.03)], depth=0, material=dark)
    helm = helm.extrude(helm.faces("new"), -0.004, material=dark)
    front = helm.faces(facing="front", within=70)
    helm = helm.knife(mw.circle(0.004, sides=10), on=front, at=[(x, -0.06) for x in (-0.03, 0.0, 0.03)],
                      depth=0.003, width=0.002, material=dark)
    barrel = mw.cylinder(0.2, 0.5, sides=16, material=mw.material("oak"), name="barrel").place("bottom", at=(0.5, 0, 0))
    barrel = barrel.knife(mw.rect(0.12, 0.08), on=barrel.faces(facing="front", within=80), depth=0)
    barrel = barrel.extrude(barrel.faces("new"), -0.03)
    return mw.asset("knife", helm, barrel, budget=40000, apart=True)
"""


def test_knife_cuts_slits_holes_and_a_window_across_curved_faces(tmp_path: Path) -> None:
    rep = _build(tmp_path, "knife", KNIFE)
    assert rep["ok"] and rep["clean"], (rep["errors"], rep["warnings"])
    helm = _part(rep, "helm")
    assert "#2a2826" in {c["hex"] for c in helm["colors"]}

    # `at` is measured from the part's middle as seen from the front: a slot at (0.02, 0.03) on a
    # 0.3 m drum, pulled out 2 cm, meets a probe at x 0.02, y 0.18 and not one beside it.
    def drum_with_probe(px: float, py: float) -> str:
        return f"""
import meshwright as mw

def build(seed=0):
    d = mw.lathe([(0.0, 0.0), (0.1, 0.0), (0.1, 0.3), (0.0, 0.3)], sides=64, color="#888888", name="drum")
    d = d.place("bottom", at=mw.ORIGIN)
    d = d.knife(mw.rect(0.01, 0.01), on=d.faces(facing="front", within=70), at=(0.02, 0.03), depth=0)
    d = d.extrude(d.faces("new"), 0.02)
    probe = mw.box(0.003, 0.003, 0.004, color="#cc0000", name="probe").place("center", at=({px}, {py}, 0.113))
    return mw.asset("drum", d, probe)
"""

    hit = _build(tmp_path, "hit", drum_with_probe(0.02, 0.18))
    assert "floating_parts" not in _codes(hit), hit["warnings"]
    for k, (px, py) in enumerate([(0.02, 0.165), (-0.02, 0.18)]):
        miss = _build(tmp_path, f"miss{k}", drum_with_probe(px, py))
        assert "floating_parts" in _codes(miss)


def test_knife_across_curved_faces_explains_what_it_cannot_do() -> None:
    b = mw.cylinder(0.2, 0.5, sides=16, color="#888888", name="barrel")
    front = b.faces(facing="front", within=60)
    with pytest.raises(ValueError, match="convex"):
        b.knife([(0, 0), (0.1, 0), (0.1, 0.03), (0.03, 0.03), (0.03, 0.1), (0, 0.1)], on=front, depth=0)
    with pytest.raises(ValueError, match="runs off the selected faces"):
        b.knife(mw.rect(0.5, 0.05), on=front, depth=0)


def test_knife_and_a_deep_extrude_still_cut_a_cooking_space(tmp_path: Path) -> None:
    # Slice 34 item 4c.5: the film's oven worked first try; keep it working.
    rep = _build(tmp_path, "oven", """
import meshwright as mw

def build(seed=0):
    body = mw.box(0.6, 0.5, 0.45, color="#d8d8d8", name="oven").place("bottom", at=mw.ORIGIN)
    body = body.knife(mw.rect(0.44, 0.3), on=body.faces("front"), depth=0)
    body = body.extrude(body.faces("new"), -0.34)
    return mw.asset("oven", body)
""")
    assert rep["ok"] and rep["clean"], (rep["errors"], rep["warnings"])
    assert _part(rep, "oven")["triangles"] > 12


def test_knights_helmet_builds_clean_without_its_workarounds(tmp_path: Path) -> None:
    rep = _build(tmp_path, "knights_helmet", helmet_without_workarounds())
    assert rep["ok"], rep["errors"]
    assert rep["clean"], rep["warnings"]
    assert _part(rep, "rim_band")["triangles"] < 4000


# ---- signatures: the stubs, the code and the guide's signature lines agree ----------------------

def _stub_functions() -> dict[str, ast.FunctionDef]:
    tree = ast.parse((REPO / "python/meshwright/__init__.pyi").read_text(encoding="utf-8"))
    out: dict[str, ast.FunctionDef] = {}
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and not node.name.startswith("_"):
            out[node.name] = node
        elif isinstance(node, ast.ClassDef) and not node.name.startswith("_"):
            for n in node.body:
                if isinstance(n, ast.FunctionDef) and not n.name.startswith("_"):
                    out[f"{node.name}.{n.name}"] = n
    return out


def _names(fn: ast.FunctionDef) -> list[str]:
    a = fn.args
    return [x.arg for x in a.posonlyargs + a.args + a.kwonlyargs if x.arg not in ("self", "cls")]


def test_every_public_stub_signature_matches_the_code() -> None:
    bad = []
    for label, fn in _stub_functions().items():
        owner, _, attr = label.rpartition(".")
        obj = getattr(getattr(mw, owner, None), attr, None) if owner else getattr(mw, attr, None)
        if obj is None or isinstance(obj, property) or not callable(obj):
            continue
        try:
            sig = inspect.signature(obj)
        except (TypeError, ValueError):
            continue
        params = sig.parameters
        if any(p.kind == p.VAR_KEYWORD for p in params.values()):
            continue
        runtime = {n.rstrip("_") for n, p in params.items() if n not in ("self", "cls") and p.kind != p.VAR_POSITIONAL}
        stub = {n.rstrip("_") for n in _names(fn)}
        if runtime != stub:
            bad.append(f"{label}: stub only {sorted(stub - runtime)}, code only {sorted(runtime - stub)}")
    assert not bad, "\n".join(bad)


_SIG = re.compile(r"`(mw|part|shape|group)\.(\w+)\(([^`]*)\)[^`]*`")


def _guide_params(args: str) -> tuple[list[str], list[str]]:
    depth, cur, parts = 0, "", []
    for c in args:
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        if c == "," and depth == 0:
            parts.append(cur.strip())
            cur = ""
        else:
            cur += c
    if cur.strip():
        parts.append(cur.strip())
    pos, kw, star = [], [], False
    for p in parts:
        if p == "*":
            star = True
            continue
        n = p.split("=")[0].split(":")[0].strip()
        if not n.isidentifier():
            continue
        (kw if star or "=" in p else pos).append(n)
    return pos, kw


def test_guide_signature_lines_match_the_stubs() -> None:
    """Every signature line in the guide (`mw.f(a, b, *, c=...)` with a `*`, or with `-> Type`)
    names only parameters the stub has, positional ones in the stub's order."""
    funcs = _stub_functions()
    methods: dict[str, list[ast.FunctionDef]] = {}
    for label, fn in funcs.items():
        if "." in label:
            methods.setdefault(label.split(".")[1], []).append(fn)
    bad = []
    checked = 0
    for ch in sorted((REPO / "python/meshwright/guide").glob("*.md")):
        for m in _SIG.finditer(ch.read_text(encoding="utf-8")):
            recv, name, args = m.groups()
            whole = m.group(0)
            if "*" not in args and "->" not in whole:
                continue
            pos, kw = _guide_params(args)
            cands = [funcs[name]] if recv == "mw" and name in funcs else methods.get(name, [])
            if not cands:
                bad.append(f"{ch.name}: {recv}.{name} is not in the stubs")
                continue
            checked += 1
            ok = False
            for fn in cands:
                names = _names(fn)
                if fn.args.kwarg is not None:
                    ok = True
                    break
                stub_pos = [x.arg for x in fn.args.posonlyargs + fn.args.args if x.arg not in ("self", "cls")]
                # Positional names in order, unless the guide names a keyword the first positional
                # also takes (`chip(count, ...)` for `chip(amount, *, count=)`).
                in_order = stub_pos[: len(pos)] == pos or (len(stub_pos) >= len(pos) and all(p in names for p in pos))
                if all(p in names for p in pos + kw) and in_order:
                    ok = True
                    break
            if not ok:
                bad.append(f"{ch.name}: {whole}")
    assert checked >= 20
    assert not bad, "\n".join(bad)


# ---- limits name the call and the part ----------------------------------------------------------

def test_where_reads_a_faulthandler_dump_and_names_the_call(tmp_path: Path) -> None:
    script = tmp_path / "helm.py"
    script.write_text(
        "import meshwright as mw\n\n"
        "def build(seed=0):\n"
        "    helm = mw.lathe([(0, 0), (0.1, 0), (0.0, 0.3)], color='#888888', name='helm')\n"
        "    rim = mw.band_around(helm, at=0.016, width=0.018,\n"
        "                         thickness=0.003, color='#b08a45', name='rim_band')\n"
        "    return mw.asset('h', helm, rim)\n",
        encoding="utf-8",
    )
    dump = (
        "Fatal Python error: Aborted\n\nCurrent thread 0x00007f (most recent call first):\n"
        f'  File "{script}", line 6 in build\n'
        '  File "/x/meshwright/_worker.py", line 300 in run\n'
    )
    w = where_stopped(dump, script)
    assert w == {"line": 6, "call": "mw.band_around", "part": "rim_band", "source": "thickness=0.003, color='#b08a45', name='rim_band')"}
    assert "`mw.band_around(...)` on part 'rim_band' at line 6" in describe(w)


def test_a_timeout_names_the_line_and_the_call_that_was_running(tmp_path: Path) -> None:
    rep = _build(tmp_path, "spin", """
import meshwright as mw

def build(seed=0):
    p = mw.box(0.1, 0.1, 0.1, color="#888888", name="spinner")
    while True:
        p = p.move(up=0.0)
""", timeout=3.0)
    err = rep["errors"][0]
    assert err["code"] == "timeout"
    assert err["line"] in (6, 7), err
    assert "at line" in err["message"]
    report = json.loads((tmp_path / "out_spin" / "report.json").read_text(encoding="utf-8"))
    assert report["errors"][0]["line"] == err["line"]


SMALL = """
import meshwright as mw


def build(seed=0):
    return mw.asset("small", mw.box(0.3, 0.2, 0.3, color="#aa6633", name="crate").place("bottom", at=mw.ORIGIN))
"""


def test_a_single_view_also_writes_a_file_named_by_the_view(tmp_path: Path) -> None:
    rep = _build(tmp_path, "small", SMALL, render="back right")
    out = tmp_path / "out_small"
    # <name>.png stays as before; the view also gets its own file (item 5.4, by addition).
    assert (out / "small.png").is_file() and rep["files"]["png"].endswith("small.png")
    named = out / "small_back_right.png"
    assert named.read_bytes() == (out / "small.png").read_bytes()
    assert rep["files"]["views"] == {"back right": str(named)} or rep["files"]["views"]["back right"].endswith(
        "small_back_right.png")
    sheet = _build(tmp_path, "sheet", SMALL, render="sheet")
    assert "views" not in sheet["files"]


def test_missing_picture_advice_is_worded_for_its_route(monkeypatch) -> None:
    from meshwright._image import ImageMissingError

    monkeypatch.delenv("MESHWRIGHT_ROUTE", raising=False)
    assert "meshwright image import PATH --name oak" in str(ImageMissingError("oak", Path("textures")))
    monkeypatch.setenv("MESHWRIGHT_ROUTE", "mcp")
    msg = str(ImageMissingError("oak", Path("textures")))
    assert "import_image tool" in msg and "meshwright image import" not in msg
    monkeypatch.setenv("MESHWRIGHT_ROUTE", "hosted")
    msg = str(ImageMissingError("oak", Path("textures")))
    assert "pictures argument" in msg and "meshwright image import" not in msg


def test_what_a_script_prints_is_shown(tmp_path: Path) -> None:
    body = SMALL.replace("def build(seed=0):\n", "def build(seed=0):\n    print('crate made', 3)\n")
    rep = _build(tmp_path, "printer", body)
    assert rep["printed"] == "crate made 3"
    on_disk = json.loads((tmp_path / "out_printer" / "report.json").read_text(encoding="utf-8"))
    assert on_disk["printed"] == "crate made 3"
    quiet = _build(tmp_path, "quiet", SMALL)
    assert "printed" not in quiet


def test_a_duplicate_name_made_by_a_copy_says_how_to_name_it() -> None:
    def box():
        return mw.box(0.1, 0.1, 0.1, color="#888888")

    with pytest.raises(ValueError) as ring:
        mw.asset("a", box().move(right=0.5).around(4, about="up", at=mw.ORIGIN),
                 box().move(right=0.8).around(4, about="up", at=mw.ORIGIN))
    assert '"box_ring"' in str(ring.value) and "name=" in str(ring.value)
    post = mw.box(0.1, 0.1, 0.1, color="#888888", name="post")
    with pytest.raises(ValueError) as along:
        mw.asset("a", post.along(mw.path([(0, 0, 0), (1, 0, 0)]), spacing=0.3),
                 post.along(mw.path([(0, 0, 1), (1, 0, 1)]), spacing=0.3))
    assert '"post_along"' in str(along.value) and ".along()" in str(along.value)
    with pytest.raises(ValueError) as by_hand:
        mw.asset("a", box().named("door"), box().named("door"))
    assert ".around()" not in str(by_hand.value)


def test_glow_survives_a_merge_of_parts_that_glow_alike(tmp_path: Path) -> None:
    body = """import meshwright as mw
def build(seed=0):
    a = mw.box(0.1, 0.1, 0.1, color="#ffaa00").glow("#ffaa00", 3.0)
    b = mw.box(0.1, 0.1, 0.1, color="#ffaa00").move(up=0.1).glow("#ffaa00", 3.0)
    return mw.asset("lamp", mw.merge("flame", a, b))
"""
    rep = _build(tmp_path, "lamp", body)
    assert rep["ok"], rep["errors"]
    glb = (tmp_path / "out_lamp" / "lamp.glb").read_bytes()
    n = int.from_bytes(glb[12:16], "little")
    mats = json.loads(glb[20:20 + n])["materials"]
    assert any("KHR_materials_emissive_strength" in m.get("extensions", {}) for m in mats)
    lit = mw.box(0.1, 0.1, 0.1, color="#ffaa00").glow("#ffaa00", 3.0)
    with pytest.raises(ValueError, match="merge the glowing parts apart"):
        mw.merge("mixed", lit, mw.box(0.1, 0.1, 0.1, color="#444444").move(up=0.1))
