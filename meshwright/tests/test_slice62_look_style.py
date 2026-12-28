"""Slice 62 (round 1): a look without `style=` uses the look's base style, not flat.

Regression tests for FINDINGS.md item 1:
- `mw.asset(..., look=mw.look("painted", ...))` and `look="storybook"` with no `style=` no longer
  fall back to `StyleKind::Flat` (which turned fur cards into grey tufts with 0 px/m UVs and
  dropped `cover()` to vertex-colour subdivision).
- Every base (`painted`, `realistic`, `toon`, `flat`) by name and by object, plus catalogue looks
  (`storybook`, `gritty`, `pastel_toon`, `poster`, `clean_toy`), gets its style in the report and
  in what is drawn.
- Precedence holds: build `--look`/`--style` wins over the script; in a script `look=` wins over
  `style=`.
- The house style path (`house_style.json` injecting the house look as `look=`) gets the same fix.
"""

from __future__ import annotations

import json
import struct
import subprocess
import sys
import zlib
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _house_style as hs
from meshwright._runner import run_build

SCRIPT_TMPL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    stone = mw.material("granite", tint="#777777", seed=seed)
    wood = mw.material("oak", tint="#7a5a3a", seed=seed)
    mound = (
        mw.box(0.8, 0.3, 0.8, bevel=0.04, material=stone, name="mound")
        .cover("#3e7a28", facing="up", within=55, amount=0.85, soft=0.25, kind="moss", seed=seed)
        .place("bottom", at=mw.ORIGIN)
    )
    grass = mound.fur(length=0.06, density=600, color="#557733", tip="#88aa44", name="grass")
    post = mw.box(0.12, 0.4, 0.12, bevel=0.01, material=wood, name="post").place(
        "bottom", at=mound.at("top")
    )
    rivet = (
        mw.cylinder(0.015, 0.015, sides=8, color="#444444", name="rivet")
        .place("bottom", at=post.at("top"))
        .detail("fine")
    )
    return mw.asset("meadow", mound, grass, post, rivet{extra_kw})
'''

BARE_COVER_SCRIPT_TMPL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    stone = mw.material("granite", tint="#777777", seed=seed)
    mound = mw.box(0.8, 0.3, 0.8, bevel=0.04, material=stone, name="mound")
    {cover_line}
    mound = mound.place("bottom", at=mw.ORIGIN)
    return mw.asset("moss_probe", mound{extra_kw})
'''


def _write_script(tmp_path: Path, name: str, extra_kw: str = "") -> Path:
    p = tmp_path / f"{name}.py"
    kw = f", {extra_kw}" if extra_kw else ""
    p.write_text(SCRIPT_TMPL.format(extra_kw=kw), encoding="utf-8")
    return p


def _glb_json(rep: dict) -> dict:
    raw = Path(rep["files"]["glb"]).read_bytes()
    chunk_len = struct.unpack("<I", raw[12:16])[0]
    return json.loads(raw[20 : 20 + chunk_len].decode("utf-8"))


def _decode_png_rgb(path: Path) -> tuple[int, int, bytes]:
    raw = path.read_bytes()
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    pos = 8
    w = h = 0
    idat = bytearray()
    while pos < len(raw):
        ln = struct.unpack(">I", raw[pos : pos + 4])[0]
        ctype = raw[pos + 4 : pos + 8]
        chunk = raw[pos + 8 : pos + 8 + ln]
        pos += 12 + ln
        if ctype == b"IHDR":
            w, h = struct.unpack(">II", chunk[:8])
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    decomp = zlib.decompress(bytes(idat))
    stride = w * 3
    out = bytearray(h * stride)
    prev = bytearray(stride)
    for y in range(h):
        filt = decomp[y * (stride + 1)]
        row = bytearray(decomp[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        if filt == 1:
            for i in range(3, stride):
                row[i] = (row[i] + row[i - 3]) & 0xFF
        elif filt == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif filt == 3:
            for i in range(stride):
                a = row[i - 3] if i >= 3 else 0
                row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif filt == 4:
            for i in range(stride):
                a = row[i - 3] if i >= 3 else 0
                b = prev[i]
                c = prev[i - 3] if i >= 3 else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        out[y * stride : (y + 1) * stride] = row
        prev = row
    return w, h, bytes(out)


def _part(rep: dict, name: str) -> dict:
    return next(p for p in rep["parts"] if p["name"] == name)


def _mesh_has_uvs(rep: dict, name: str) -> bool:
    gj = _glb_json(rep)
    for mesh in gj.get("meshes", []):
        if mesh.get("name") == name:
            return any("TEXCOORD_0" in prim.get("attributes", {}) for prim in mesh.get("primitives", []))
    return False


def _has_mask_card_material(rep: dict) -> bool:
    gj = _glb_json(rep)
    return any(
        m.get("alphaMode") == "MASK" and m.get("doubleSided") is True
        for m in gj.get("materials", [])
    )


# --- 1. Every base by name and by object, with no style= -----------------------------------------


@pytest.mark.parametrize(
    ("label", "look_expr", "want_style", "want_drawn", "want_atlas", "want_omitted"),
    [
        # Painted base: by name, exact object, turned object, and catalogue look
        ("painted_name", 'look="painted"', "painted", "cards", True, 0),
        ("painted_obj", 'look=mw.look("painted")', "painted", "cards", True, 0),
        ("painted_turned", 'look=mw.look("painted", crevices=0.5)', "painted", "cards", True, 0),
        ("storybook_name", 'look="storybook"', "storybook", "cards", True, 0),
        ("storybook_obj", 'look=mw.look("storybook", warmth=0.6)', "storybook", "cards", True, 0),
        # Realistic base: by name, exact object, turned object, and catalogue look
        ("realistic_name", 'look="realistic"', "realistic", "cards", True, 0),
        ("realistic_obj", 'look=mw.look("realistic")', "realistic", "cards", True, 0),
        ("realistic_turned", 'look=mw.look("realistic", age=0.4)', "realistic", "cards", True, 0),
        ("gritty_name", 'look="gritty"', "gritty", "cards", True, 0),
        # Toon base: exact/unbaked toon matches style="toon" (tufts, outlines, fine omitted);
        # atlas-backed toon looks (`poster`, `mw.look("toon", age=0.5)`) draw cards & per-texel cover.
        ("toon_name", 'look="toon"', "toon", "tufts", False, 1),
        ("toon_obj", 'look=mw.look("toon")', "toon", "tufts", False, 1),
        ("toon_turned_unbaked", 'look=mw.look("toon", outline=0.6)', "toon", "tufts", False, 1),
        ("pastel_toon_name", 'look="pastel_toon"', "pastel_toon", "tufts", False, 1),
        ("poster_name", 'look="poster"', "poster", "cards", True, 1),
        ("toon_aged_atlas", 'look=mw.look("toon", age=0.5)', "toon", "cards", True, 1),
        # Flat base: exact/unbaked flat draws tufts; atlas-backed `clean_toy` draws cards.
        ("flat_name", 'look="flat"', "flat", "tufts", False, 0),
        ("flat_obj", 'look=mw.look("flat")', "flat", "tufts", False, 0),
        ("flat_turned_unbaked", 'look=mw.look("flat", saturation=0.7)', "flat", "tufts", False, 0),
        ("clean_toy_name", 'look="clean_toy"', "clean_toy", "cards", True, 0),
    ],
)
def test_look_without_style_gets_base_style_and_cards(
    tmp_path: Path,
    label: str,
    look_expr: str,
    want_style: str,
    want_drawn: str,
    want_atlas: bool,
    want_omitted: int,
) -> None:
    script = _write_script(tmp_path, label, look_expr)
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{label}", render="none", quality="draft")
    assert rep["ok"] is True, rep.get("errors")
    assert rep["style"] == want_style
    assert rep["look"]["preset"] == want_style
    assert ("atlas" in rep) is want_atlas
    assert len(rep.get("omitted_parts") or []) == want_omitted

    (card_rep,) = rep["cards"]
    assert card_rep["drawn_as"] == want_drawn

    grass_part = _part(rep, "grass")
    mound_part = _part(rep, "mound")
    if want_drawn == "cards":
        assert _has_mask_card_material(rep), f"{label} expected alpha-masked card material in GLB"
        assert (grass_part.get("uv_charts") or 0) > 0
        assert _mesh_has_uvs(rep, "grass"), f"{label} expected TEXCOORD_0 UVs on grass cards"
        # Baked styles evaluate moss cover per texel without subdividing the 44-tri mound
        # (or 32 tris after curve simplification when simplify >= 0.5).
        assert mound_part["triangles"] <= 44
    else:
        assert not _has_mask_card_material(rep)
        # Unbaked flat/toon subdivide the mound for vertex-colour cover.
        assert mound_part["triangles"] > 44


@pytest.mark.parametrize(
    ("label", "look_expr", "base_style"),
    [
        ("painted_turned", 'look=mw.look("painted", crevices=0.5)', "painted"),
        ("storybook", 'look="storybook"', "painted"),
        ("realistic_turned", 'look=mw.look("realistic", age=0.4)', "realistic"),
        ("gritty", 'look="gritty"', "realistic"),
    ],
)
def test_look_without_style_matches_explicit_base_style_to_the_byte(
    tmp_path: Path, label: str, look_expr: str, base_style: str
) -> None:
    s_no_style = _write_script(tmp_path, f"{label}_no_style", look_expr)
    s_with_style = _write_script(tmp_path, f"{label}_with_style", f'{look_expr}, style="{base_style}"')
    rep_a, _ = run_build(s_no_style, seed=0, out_dir=tmp_path / f"a_{label}", render="none", quality="draft")
    rep_b, _ = run_build(s_with_style, seed=0, out_dir=tmp_path / f"b_{label}", render="none", quality="draft")
    assert rep_a["ok"] and rep_b["ok"]
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_b["files"]["glb"]).read_bytes()
    assert rep_a["cards"] == rep_b["cards"]
    assert _part(rep_a, "mound")["triangles"] == _part(rep_b, "mound")["triangles"]


def test_storybook_does_not_wrap_fur_cards_in_outline_shells(tmp_path: Path) -> None:
    script = _write_script(tmp_path, "story", 'look="storybook"')
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none", quality="draft")
    assert rep["ok"]
    assert rep["cards"][0]["drawn_as"] == "cards"
    # Before the fix, tufts took outlines and produced ~4,300 outline triangles; with cards kept
    # as cards (`OutlineOverride::Off`), only the solid mound, post and rivet are outlined.
    assert 0 < rep["outline_triangles"] < 400


@pytest.mark.parametrize(
    ("label", "look_expr"),
    [
        ("painted_turned", 'look=mw.look("painted", crevices=0.5)'),
        ("storybook", 'look="storybook"'),
        ("realistic_turned", 'look=mw.look("realistic", age=0.4)'),
    ],
)
def test_per_texel_cover_renders_visibly_in_unified_look_pipeline(
    tmp_path: Path, label: str, look_expr: str
) -> None:
    bare_py = tmp_path / f"{label}_bare.py"
    moss_py = tmp_path / f"{label}_moss.py"
    bare_py.write_text(
        BARE_COVER_SCRIPT_TMPL.format(cover_line="", extra_kw=f", {look_expr}"),
        encoding="utf-8",
    )
    moss_py.write_text(
        BARE_COVER_SCRIPT_TMPL.format(
            cover_line='mound = mound.cover("#2e8b22", facing="up", within=55, amount=0.9, soft=0.2, kind="moss", seed=seed)',
            extra_kw=f", {look_expr}",
        ),
        encoding="utf-8",
    )
    rep_bare, _ = run_build(bare_py, seed=0, out_dir=tmp_path / f"bare_{label}", render="top", quality="draft")
    rep_moss, _ = run_build(moss_py, seed=0, out_dir=tmp_path / f"moss_{label}", render="top", quality="draft")
    assert rep_bare["ok"] and rep_moss["ok"]
    # Per-texel moss adds zero extra geometry.
    assert _part(rep_moss, "mound")["triangles"] == _part(rep_bare, "mound")["triangles"]
    # And visibly shifts the top view greener than bare grey stone.
    def green_excess(png_path: Path) -> float:
        w, h, rgb = _decode_png_rgb(png_path)
        cx0, cx1 = w // 3, (2 * w) // 3
        cy0, cy1 = h // 3, (2 * h) // 3
        tot = 0.0
        n = 0
        for y in range(cy0, cy1):
            row = y * w * 3
            for x in range(cx0, cx1):
                i = row + x * 3
                r, g, b = rgb[i], rgb[i + 1], rgb[i + 2]
                tot += g - 0.5 * (r + b)
                n += 1
        return tot / max(n, 1)

    assert green_excess(Path(rep_moss["files"]["png"])) > green_excess(Path(rep_bare["files"]["png"])) + 8.0


# --- 2. House style path -------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("hs_name", "hs_look"),
    [
        ("storybook_hs", {"preset": "storybook"}),
        ("painted_hs", {"preset": "painted", "crevices": 0.5}),
        ("realistic_hs", {"preset": "realistic", "age": 0.4}),
    ],
)
def test_house_style_without_script_style_draws_cards_and_per_texel_cover(
    tmp_path: Path, hs_name: str, hs_look: dict
) -> None:
    proj = tmp_path / hs_name
    proj.mkdir()
    pal = [
        {"name": "stone", "role": "stone", "hex": "#777777"},
        {"name": "wood", "role": "wood", "hex": "#7a5a3a"},
        {"name": "foliage", "role": "foliage", "hex": "#557733"},
    ]
    hs.HouseStyle(hs_name, hs_look, pal, words="test").save(proj)
    script = _write_script(proj, "meadow")
    rep_hs, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{hs_name}", render="none", quality="draft")
    assert rep_hs["ok"], rep_hs.get("errors")
    assert rep_hs["house_style"]["applied"] is True
    assert rep_hs["cards"][0]["drawn_as"] == "cards"
    assert _has_mask_card_material(rep_hs)
    assert _part(rep_hs, "mound")["triangles"] == 44

    # Matches an explicit `look=` build with no house style to the byte.
    plain = tmp_path / f"plain_{hs_name}"
    plain.mkdir()
    script_plain = _write_script(plain, "meadow", f"look={json.dumps(hs_look)}")
    rep_plain, _ = run_build(script_plain, seed=0, out_dir=tmp_path / f"out_plain_{hs_name}", render="none", quality="draft")
    assert rep_plain["ok"], rep_plain.get("errors")
    assert Path(rep_hs["files"]["glb"]).read_bytes() == Path(rep_plain["files"]["glb"]).read_bytes()


# --- 3. Precedence: look= vs style= in script and on build (--look / --style) --------------------


def test_script_look_wins_over_script_style(tmp_path: Path) -> None:
    # `look=` baked wins over `style="flat"`
    s1 = _write_script(tmp_path, "look_wins_painted", 'style="flat", look=mw.look("painted", crevices=0.5)')
    rep1, _ = run_build(s1, seed=0, out_dir=tmp_path / "out1", render="none", quality="draft")
    assert rep1["ok"]
    assert rep1["style"] == "painted"
    assert rep1["cards"][0]["drawn_as"] == "cards"
    assert _part(rep1, "mound")["triangles"] == 44

    # `look=` flat wins over `style="painted"`
    s2 = _write_script(tmp_path, "look_wins_flat", 'style="painted", look=mw.look("flat", saturation=0.7)')
    rep2, _ = run_build(s2, seed=0, out_dir=tmp_path / "out2", render="none", quality="draft")
    assert rep2["ok"]
    assert rep2["style"] == "flat"
    assert rep2["cards"][0]["drawn_as"] == "tufts"
    assert _part(rep2, "mound")["triangles"] > 44


def test_build_look_override_wins_over_script_style(tmp_path: Path) -> None:
    script_flat = _write_script(tmp_path, "script_flat", 'style="flat"')
    rep_sb, _ = run_build(
        script_flat, seed=0, out_dir=tmp_path / "out_sb", render="none", quality="draft", look="storybook"
    )
    assert rep_sb["ok"], rep_sb.get("errors")
    assert rep_sb["style"] == "storybook"
    assert rep_sb["cards"][0]["drawn_as"] == "cards"
    assert _has_mask_card_material(rep_sb)
    assert _part(rep_sb, "mound")["triangles"] == 44

    # Worker CLI `--look` path on a script that sets `style="flat"`.
    worker_out = tmp_path / "worker_look"
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright._worker",
            "--script",
            str(script_flat),
            "--out",
            str(worker_out),
            "--render",
            "none",
            "--quality",
            "draft",
            "--look",
            json.dumps({"preset": "painted", "crevices": 0.5}),
        ],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    wrep = json.loads((worker_out / "report.json").read_text(encoding="utf-8"))
    assert wrep["ok"], wrep.get("errors")
    assert wrep["style"] == "painted"
    assert wrep["cards"][0]["drawn_as"] == "cards"
    assert _part(wrep, "mound")["triangles"] == 44

    # Opposite direction: `--look` unbaked flat wins over a script with `style="painted"`.
    script_painted = _write_script(tmp_path, "script_painted", 'style="painted"')
    rep_fl, _ = run_build(
        script_painted,
        seed=0,
        out_dir=tmp_path / "out_fl",
        render="none",
        quality="draft",
        look=mw.look("flat", saturation=0.7),
    )
    assert rep_fl["ok"]
    assert rep_fl["style"] == "flat"
    assert rep_fl["cards"][0]["drawn_as"] == "tufts"
    assert _part(rep_fl, "mound")["triangles"] > 44


def test_build_style_override_wins_over_script_look(tmp_path: Path) -> None:
    script_sb = _write_script(tmp_path, "script_sb", 'look="storybook"')
    rep_fl, _ = run_build(
        script_sb, seed=0, out_dir=tmp_path / "out_fl", render="none", quality="draft", style="flat"
    )
    assert rep_fl["ok"]
    assert rep_fl["cards"][0]["drawn_as"] == "tufts"
    assert _part(rep_fl, "mound")["triangles"] > 44

    script_fl = _write_script(tmp_path, "script_fl", 'look="flat"')
    rep_pt, _ = run_build(
        script_fl, seed=0, out_dir=tmp_path / "out_pt", render="none", quality="draft", style="painted"
    )
    assert rep_pt["ok"]
    assert rep_pt["style"] == "painted"
    assert rep_pt["cards"][0]["drawn_as"] == "cards"
    assert _part(rep_pt, "mound")["triangles"] == 44
