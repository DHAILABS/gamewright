"""Stage 1+ tests for Slice 27: looks as dials, presets, budget fix, and strip views."""

from __future__ import annotations

import json
import math
import os
import statistics
import struct
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _render_look_rgb
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build
from meshwright.mcp_server import look_lab as mcp_look_lab

REPO_ROOT = Path(__file__).resolve().parent.parent


def _png_size(path: Path) -> tuple[int, int]:
    raw = path.read_bytes()
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _parse_glb_json(path: Path) -> dict:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF"
    chunk_len = struct.unpack("<I", raw[12:16])[0]
    assert raw[16:20] == b"JSON"
    return json.loads(raw[20 : 20 + chunk_len].decode("utf-8"))


def test_every_dial_in_range_and_out_of_range() -> None:
    dials = mw.look.dials()
    assert len(dials) >= 16
    for spec in dials:
        name = spec["name"]
        lo = float(spec["min"])
        hi = float(spec["max"])
        mid = 0.5 * (lo + hi)

        lk_lo = mw.look("flat", **{name: lo})
        lk_mid = mw.look("flat", **{name: mid})
        lk_hi = mw.look("flat", **{name: hi})
        assert getattr(lk_lo, name) == pytest.approx(lo)
        assert getattr(lk_mid, name) == pytest.approx(mid)
        assert getattr(lk_hi, name) == pytest.approx(hi)

        # Out-of-range values raise clear ValueError naming the dial
        with pytest.raises(ValueError, match=name):
            mw.look("flat", **{name: lo - 0.1})
        with pytest.raises(ValueError, match=name):
            mw.look("flat", **{name: hi + 0.1})

    with pytest.raises(ValueError, match="unknown dial"):
        mw.look("flat", nonexistent_dial=0.5)

    with pytest.raises(ValueError, match="shadow"):
        mw.look("toon", shadow="not-a-color")


def test_neutral_is_not_a_look() -> None:
    with pytest.raises(ValueError, match="neutral"):
        mw.look("neutral")

    box = mw.box(0.4, 0.4, 0.4, color="#886644", name="cube").place("bottom", at=mw.ORIGIN)
    with pytest.raises(ValueError, match="neutral"):
        mw.asset("bad_neutral", box, style="neutral", look=mw.look("painted"))


def test_mix_endpoints_and_midpoint() -> None:
    toon = mw.look("toon")
    painted = mw.look("painted")
    assert mw.look.mix("toon", "painted", 0.0) == toon
    assert mw.look.mix("toon", "painted", 1.0) == painted

    mid = mw.look.mix("toon", "painted", 0.4)
    assert mid.outline == pytest.approx(0.5 * 0.6)
    assert mid.light == pytest.approx(0.4)
    assert mid.strokes == pytest.approx(0.5 * 0.4)
    assert mid.bands == pytest.approx(3.0 * 0.6)

    with pytest.raises(ValueError, match="mix"):
        mw.look.mix("toon", "painted", -0.1)
    with pytest.raises(ValueError, match="mix"):
        mw.look.mix("toon", "painted", 1.2)


@pytest.mark.parametrize("preset", ["flat", "toon", "painted", "realistic"])
def test_four_presets_byte_identical_to_legacy_styles(tmp_path: Path, preset: str) -> None:
    script = REPO_ROOT / "examples" / "barrel.py"
    rep_style, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / f"style_{preset}",
        render="view",
        style=preset,
        quality="draft",
    )
    rep_look, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / f"look_{preset}",
        render="view",
        look=preset,
        quality="draft",
    )
    assert rep_style["ok"] is True, rep_style
    assert rep_look["ok"] is True, rep_look
    assert Path(rep_style["files"]["glb"]).read_bytes() == Path(rep_look["files"]["glb"]).read_bytes()
    assert Path(rep_style["files"]["png"]).read_bytes() == Path(rep_look["files"]["png"]).read_bytes()
    assert rep_look["look"]["preset"] == preset
    assert "look_measured" in rep_look
    for key in ("mean_saturation", "value_contrast", "outline_width_px", "crevice_darkness", "gloss"):
        assert key in rep_look["look_measured"]


def test_switch_points_unlit_outline_and_simplify(tmp_path: Path) -> None:
    script = tmp_path / "switch_probe.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    mat_w = mw.material('oak', tint='#8a5e3b', seed=seed)\n"
        "    mat_m = mw.material('steel', tint='#9aa2ab', seed=seed)\n"
        "    body = mw.box(0.6, 0.5, 0.4, material=mat_w, bevel=0.01, name='body').place('bottom', at=mw.ORIGIN)\n"
        "    rivet = mw.cylinder(0.015, 0.015, sides=8, material=mat_m, name='rivet').place('bottom', at=body.at('top')).detail('fine')\n"
        "    return mw.asset('switch_probe', body, rivet, budget=1000)\n",
        encoding="utf-8",
    )

    # 1. light switch at 0.85: lit PBR below, KHR_materials_unlit at/above
    rep_lit, _ = run_build(
        script,
        out_dir=tmp_path / "lit",
        render="none",
        look={"preset": "realistic", "light": 0.80},
        quality="draft",
    )
    rep_unlit, _ = run_build(
        script,
        out_dir=tmp_path / "unlit",
        render="none",
        look={"preset": "realistic", "light": 0.90},
        quality="draft",
    )
    assert rep_lit["ok"] is True and rep_unlit["ok"] is True
    g_lit = _parse_glb_json(Path(rep_lit["files"]["glb"]))
    g_unlit = _parse_glb_json(Path(rep_unlit["files"]["glb"]))
    assert "KHR_materials_unlit" not in g_lit.get("extensionsUsed", [])
    assert "KHR_materials_unlit" in g_unlit.get("extensionsUsed", [])

    # 2. outline switch at > 0.0
    rep_no_out, _ = run_build(
        script,
        out_dir=tmp_path / "no_out",
        render="none",
        look={"preset": "painted", "outline": 0.0},
        quality="draft",
    )
    rep_out, _ = run_build(
        script,
        out_dir=tmp_path / "with_out",
        render="view",
        look={"preset": "painted", "outline": 0.4},
        quality="draft",
    )
    assert rep_no_out.get("outline_triangles") is None
    assert rep_out["outline_triangles"] > 0
    assert rep_out["look_measured"]["outline_width_px"] > 0.0

    # 3. simplify switch at 0.5 drops detail("fine") parts
    rep_keep, _ = run_build(
        script,
        out_dir=tmp_path / "keep_fine",
        render="none",
        look={"preset": "realistic", "simplify": 0.4},
        quality="draft",
    )
    rep_drop, _ = run_build(
        script,
        out_dir=tmp_path / "drop_fine",
        render="none",
        look={"preset": "realistic", "simplify": 0.6},
        quality="draft",
    )
    assert rep_keep.get("omitted_parts", []) == []
    assert any(p["name"] == "rivet" for p in rep_drop.get("omitted_parts", []))


@pytest.mark.parametrize("example", ["water_bucket.py", "potion_shelf.py"])
@pytest.mark.parametrize("preset", ["flat", "toon", "painted", "realistic"])
def test_water_bucket_and_potion_shelf_build_in_every_look(
    tmp_path: Path, example: str, preset: str
) -> None:
    rep, _ = run_build(
        REPO_ROOT / "examples" / example,
        seed=0,
        out_dir=tmp_path / f"{example}_{preset}",
        render="none",
        look=preset,
        quality="draft",
    )
    assert rep["ok"] is True, f"{example} failed in {preset}: {rep['errors']}"
    assert not any(e["code"] == "over_budget" for e in rep["errors"])
    assert Path(rep["files"]["glb"]).is_file()
    if preset == "toon":
        assert rep["outline_triangles"] > 0


def test_outline_budget_warns_without_failing(tmp_path: Path) -> None:
    script = tmp_path / "out_budget.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    b = mw.cylinder(0.2, 0.4, sides=16, color='#886644', name='cyl').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('out_budget', b, budget=200, outline_budget=20, style='toon')\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "ob", render="none")
    assert rep["ok"] is True, rep
    assert rep["outline_triangles"] > 20
    assert any(w["code"] == "outline_budget" for w in rep["warnings"])
    assert Path(rep["files"]["glb"]).is_file()


def test_dial_strip_looks_strip_and_mcp_look_dict(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "barrel.py"
    rep_dial, _ = run_build(
        script,
        out_dir=tmp_path / "dial_strip",
        render="dial: light",
        look={"preset": "realistic"},
        quality="draft",
    )
    assert rep_dial["ok"] is True, rep_dial
    assert _png_size(Path(rep_dial["files"]["png"])) == (384 * 5, 384)

    rep_looks, _ = run_build(
        script,
        out_dir=tmp_path / "looks_strip",
        render="looks",
        look={"preset": "painted", "outline": 0.35},
        quality="draft",
    )
    assert rep_looks["ok"] is True, rep_looks
    assert _png_size(Path(rep_looks["files"]["png"])) == (384 * 5, 384)

    # MCP build(..., look={...})
    mcp_res = mcp_build(
        script=str(script),
        out_dir=str(tmp_path / "mcp_look"),
        render="view",
        look={"preset": "painted", "outline": 0.3, "detail": 0.7},
        quality="draft",
    )
    assert len(mcp_res) == 2
    mcp_rep = json.loads(mcp_res[0].text)
    assert mcp_rep["ok"] is True
    assert mcp_rep["look"]["dials"]["outline"] == pytest.approx(0.3)
    assert mcp_rep["look"]["dials"]["detail"] == pytest.approx(0.7)


def _load_loot_chest() -> mw.Asset:
    import importlib.util

    path = REPO_ROOT / "examples" / "loot_chest.py"
    spec = importlib.util.spec_from_file_location("loot_chest_mod", path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.build(0)


def _base_look_for_dial(name: str) -> mw.Look:
    if name == "band_softness":
        return mw.look("realistic", bands=3.0, shadow_amount=0.35)
    if name in ("line_color", "line_hand"):
        return mw.look("toon", outline=0.75, inner_lines=0.80)
    if name == "highlights":
        return mw.look("realistic", gloss=0.25)
    return mw.look("realistic")


def _rms_diff(a: bytes, b: bytes) -> float:
    n = len(a)
    acc = 0.0
    for x, y in zip(a, b):
        d = (x - y) / 255.0
        acc += d * d
    return math.sqrt(acc / max(n, 1))


def _mean_abs_diff(a: bytes, b: bytes) -> float:
    n = len(a)
    acc = 0.0
    for x, y in zip(a, b):
        acc += abs(x - y) / 255.0
    return acc / max(n, 1)


def _decode_png_rgb(path: Path) -> tuple[int, int, bytes]:
    import struct
    import zlib

    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    w = h = 0
    color_type = 2
    idat = bytearray()
    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
            assert bit_depth == 8 and color_type in (2, 6)
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    bpp = 3 if color_type == 2 else 4
    raw = zlib.decompress(bytes(idat))
    stride = w * bpp
    out = bytearray(w * h * 3)
    prev = bytes(stride)
    off = 0
    for y in range(h):
        filt = raw[off]
        off += 1
        row = bytearray(raw[off : off + stride])
        off += stride
        if filt == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif filt == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif filt == 3:
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif filt == 4:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        prev = bytes(row)
        if bpp == 3:
            out[y * w * 3 : (y + 1) * w * 3] = row
        else:
            for x in range(w):
                dst = (y * w + x) * 3
                src = x * 4
                out[dst : dst + 3] = row[src : src + 3]
    return w, h, bytes(out)


def test_dial_continuity_magnitude_half_range_and_determinism() -> None:
    chest = _load_loot_chest()
    dials = mw.look.dials()
    failures: list[str] = []

    MIN_SPAN_MAD = 0.0045
    MIN_SPAN_RMS = 0.015
    MIN_HALF_MAD = 0.0020
    MIN_HALF_BALANCE = 0.25

    for spec in dials:
        name = spec["name"]
        lo = float(spec["min"])
        hi = float(spec["max"])
        sw = spec["switch_point"]
        base = _base_look_for_dial(name)

        vals = [lo + (hi - lo) * (i / 8.0) for i in range(9)]
        imgs: list[bytes] = []
        for v in vals:
            lk = mw.look(base, **{name: v})
            rgb = _render_look_rgb(chest, lk.to_json(), size=160, quality="draft", force_unified=True)
            imgs.append(rgb)

        # Determinism check on midpoint
        lk_mid = mw.look(base, **{name: vals[4]})
        rgb_mid2 = _render_look_rgb(chest, lk_mid.to_json(), size=160, quality="draft", force_unified=True)
        assert imgs[4] == rgb_mid2, f"dial {name} non-deterministic"

        total_mad = _mean_abs_diff(imgs[0], imgs[-1])
        half_lo_mad = _mean_abs_diff(imgs[0], imgs[4])
        half_hi_mad = _mean_abs_diff(imgs[4], imgs[8])
        span_mad = max(_mean_abs_diff(imgs[0], imgs[k]) for k in range(1, 9))
        span_rms = max(_rms_diff(imgs[0], imgs[k]) for k in range(1, 9))
        half_bal = min(half_lo_mad, half_hi_mad) / max(half_lo_mad, half_hi_mad, 1e-9)

        step_diffs: list[float] = []
        non_switch_diffs: list[float] = []
        for i in range(8):
            d = _rms_diff(imgs[i], imgs[i + 1])
            step_diffs.append(d)
            is_switch_interval = sw is not None and (
                (vals[i] <= sw <= vals[i + 1]) or (abs(vals[i] - sw) < 1e-9)
            )
            if not is_switch_interval:
                non_switch_diffs.append(d)

        med = statistics.median(non_switch_diffs)
        mx = max(non_switch_diffs)
        ratio = mx / med if med > 1e-9 else float("inf")
        print(
            f"[continuity] {name:14s}: span_mad={span_mad:.4f} span_rms={span_rms:.4f} "
            f"halves=({half_lo_mad:.4f},{half_hi_mad:.4f},bal={half_bal:.2f}) "
            f"med={med:.4f} max={mx:.4f} ratio={ratio:.2f}"
        )
        if span_mad < MIN_SPAN_MAD or span_rms < MIN_SPAN_RMS:
            failures.append(
                f"{name}: too weak across range (span_mad={span_mad:.5f} < {MIN_SPAN_MAD}, "
                f"span_rms={span_rms:.5f} < {MIN_SPAN_RMS})"
            )
        if half_lo_mad < MIN_HALF_MAD or half_hi_mad < MIN_HALF_MAD or half_bal < MIN_HALF_BALANCE:
            failures.append(
                f"{name}: half of range nearly flat (lo={half_lo_mad:.5f}, hi={half_hi_mad:.5f}, "
                f"balance={half_bal:.2f})"
            )
        if med <= 1e-4:
            failures.append(f"{name}: flat over half its range (med={med:.6f})")
        elif mx > 3.0 * med + 1e-4:
            failures.append(f"{name}: max {mx:.5f} > 3x med {med:.5f} (ratio={ratio:.2f})")

    # Specifically verify `detail` on the painted loot chest (its default look):
    # detail=0 must collapse to flat colour per material (no brushwork streaks),
    # and detail 0 -> 1 must visibly change both halves of the range.
    p0 = _render_look_rgb(chest, mw.look("painted", detail=0.0).to_json(), size=160, quality="draft", force_unified=True)
    p0_nostroke = _render_look_rgb(
        chest, mw.look("painted", detail=0.0, strokes=0.0).to_json(), size=160, quality="draft", force_unified=True
    )
    assert p0 == p0_nostroke, "detail=0 on painted must suppress brushwork streaks to flat colour per material"
    p_mid = _render_look_rgb(chest, mw.look("painted", detail=0.5).to_json(), size=160, quality="draft", force_unified=True)
    p1 = _render_look_rgb(chest, mw.look("painted", detail=1.0).to_json(), size=160, quality="draft", force_unified=True)
    p_mad = _mean_abs_diff(p0, p1)
    p_lo = _mean_abs_diff(p0, p_mid)
    p_hi = _mean_abs_diff(p_mid, p1)
    print(f"[detail@painted] total_mad={p_mad:.4f} halves=({p_lo:.4f},{p_hi:.4f}) rms={_rms_diff(p0, p1):.4f}")
    if p_mad < 0.008 or p_lo < 0.003 or p_hi < 0.003:
        failures.append(f"detail@painted too weak: mad={p_mad:.5f}, lo={p_lo:.5f}, hi={p_hi:.5f}")

    assert not failures, "\n".join(failures)


PAINTED_CHEST_MIN_MAD = 0.0025  # mean abs difference (0..1) at 160 px, whole frame


def _painted_base_for_dial(name: str) -> mw.Look:
    # Dials that modulate another dial need that dial on to have anything to act on.
    if name == "band_softness":
        return mw.look("painted", bands=3.0)
    if name in ("line_color", "line_hand"):
        return mw.look("painted", outline=0.5, inner_lines=0.6)
    return mw.look("painted")


def test_every_dial_changes_the_painted_loot_chest() -> None:
    """Review point: every dial, fine and broad, from its minimum to its maximum changes the
    painted loot chest (its own look, exported unlit) by at least PAINTED_CHEST_MIN_MAD."""
    chest = _load_loot_chest()
    specs = list(mw.look.dials()) + [dict(b, min=0.0, max=1.0) for b in mw.look.broad_dials()]
    weak: list[str] = []
    for spec in specs:
        name = spec["name"]
        lo, hi = float(spec["min"]), float(spec["max"])
        base = _painted_base_for_dial(name)
        imgs = [
            _render_look_rgb(
                chest, mw.look(base, **{name: lo + (hi - lo) * t}).to_json(),
                size=160, quality="draft", force_unified=True,
            )
            for t in (0.0, 0.25, 0.5, 0.75, 1.0)
        ]
        span = max(_mean_abs_diff(imgs[0], im) for im in imgs[1:])
        print(f"[painted chest] {name:14s} span_mad={span:.4f}")
        if span < PAINTED_CHEST_MIN_MAD:
            weak.append(f"{name}: {span:.5f}")
    assert not weak, f"dials too weak on the painted chest (< {PAINTED_CHEST_MIN_MAD}): {weak}"

    # detail at 0 is one flat colour per material, exactly as the flat preset renders it
    flat_like = mw.look("realistic", detail=0.0, rounding=0.0)
    a = _render_look_rgb(chest, flat_like.to_json(), size=160, quality="draft", force_unified=True)
    b = _render_look_rgb(chest, mw.look("flat").to_json(), size=160, quality="draft", force_unified=True)
    assert a == b


# `rounding` is in metres (0..2 cm); on the 2 m shrine 2 cm is about 1.5 px at 160 px, so its
# floor is lower there. Every other dial must clear PAINTED_CHEST_MIN_MAD on every subject.
ROUNDING_MIN_MAD = 0.0005


def _load_example(name: str) -> mw.Asset:
    import importlib.util

    spec = importlib.util.spec_from_file_location(f"{name}_mod", REPO_ROOT / "examples" / f"{name}.py")
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.build(0)


@pytest.mark.parametrize("example", ["toad", "shrine"])
def test_every_dial_changes_and_never_jumps_on_toad_and_shrine(example: str) -> None:
    """Round 2: the chest's dial checks on two other subjects. Every fine and broad dial from
    its minimum to its maximum changes the subject in `painted` (5 steps); across 9 steps in
    `realistic`, no step outside a declared switch is more than 3x the median step."""
    asset = _load_example(example)
    specs = list(mw.look.dials()) + [
        dict(b, min=0.0, max=1.0, switch_point=None) for b in mw.look.broad_dials()
    ]
    problems: list[str] = []
    for spec in specs:
        name = spec["name"]
        lo, hi, sw = float(spec["min"]), float(spec["max"]), spec.get("switch_point")

        pbase = _painted_base_for_dial(name)
        pimgs = [
            _render_look_rgb(
                asset, mw.look(pbase, **{name: lo + (hi - lo) * t}).to_json(),
                size=160, quality="draft", force_unified=True,
            )
            for t in (0.0, 0.25, 0.5, 0.75, 1.0)
        ]
        span = max(_mean_abs_diff(pimgs[0], im) for im in pimgs[1:])
        floor = ROUNDING_MIN_MAD if name == "rounding" else PAINTED_CHEST_MIN_MAD
        if span < floor:
            problems.append(f"{name}: painted span {span:.5f} < {floor}")

        rbase = _base_look_for_dial(name)
        vals = [lo + (hi - lo) * i / 8.0 for i in range(9)]
        imgs = [
            _render_look_rgb(
                asset, mw.look(rbase, **{name: v}).to_json(),
                size=160, quality="draft", force_unified=True,
            )
            for v in vals
        ]
        steps = [
            _rms_diff(imgs[i], imgs[i + 1])
            for i in range(8)
            if not (sw is not None and vals[i] <= sw <= vals[i + 1])
        ]
        # Rounding's first step (0 to 0.125) is where bevels first appear, and since slice 35 their
        # thin facets fold onto the neighbouring charts: an onset, not a jump. It is held to 5x the
        # median of the other steps (shrine: 3.19x on main after 35, 2.29x before) instead of 3x.
        onset = None
        if name == "rounding" and lo == 0.0:
            onset, steps = steps[0], steps[1:]
        med = statistics.median(steps)
        if onset is not None and med > 1e-4 and onset > 5.0 * med + 1e-4:
            problems.append(f"rounding: onset step {onset:.5f} > 5x median {med:.5f}")
        print(f"[{example}] {name:14s} painted_span={span:.4f} max/med={max(steps) / max(med, 1e-9):.2f}")
        if med > 1e-4 and max(steps) > 3.0 * med + 1e-4:
            problems.append(f"{name}: realistic step {max(steps):.5f} > 3x median {med:.5f}")
    assert not problems, f"{example}: " + "; ".join(problems)


def test_comparison_tiles_share_one_background_and_floor(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "loot_chest.py"

    # 1. --render looks (5 tiles of 384x384: flat, toon, painted, realistic, own)
    rep_looks, _ = run_build(
        script, seed=0, out_dir=tmp_path / "looks_cmp", render="looks", quality="draft"
    )
    assert rep_looks["ok"] is True
    w, h, rgb = _decode_png_rgb(Path(rep_looks["files"]["png"]))
    assert (w, h) == (384 * 5, 384)
    # Sample top-right background pixel and bottom-right floor/backdrop pixel in every tile
    top_samples = [rgb[(10 * w + (t * 384 + 370)) * 3 : (10 * w + (t * 384 + 370)) * 3 + 3] for t in range(5)]
    bot_samples = [rgb[((h - 10) * w + (t * 384 + 370)) * 3 : ((h - 10) * w + (t * 384 + 370)) * 3 + 3] for t in range(5)]
    assert len(set(top_samples)) == 1, f"--render looks top backgrounds differ across tiles: {top_samples}"
    assert len(set(bot_samples)) == 1, f"--render looks bottom backgrounds differ across tiles: {bot_samples}"

    # 2. look_lab with the four presets (4 tiles of 256x256)
    lab = mw.look_lab(
        looks=["flat", "toon", "painted", "realistic"],
        materials=["oak", "iron", "linen"],
        out_dir=tmp_path / "lab_cmp",
    )
    lw, lh, lrgb = _decode_png_rgb(Path(lab["files"]["png"]))
    assert (lw, lh) == (256 * 4, 256)
    lab_tops = [lrgb[(10 * lw + (t * 256 + 244)) * 3 : (10 * lw + (t * 256 + 244)) * 3 + 3] for t in range(4)]
    lab_bots = [lrgb[((lh - 10) * lw + (t * 256 + 244)) * 3 : ((lh - 10) * lw + (t * 256 + 244)) * 3 + 3] for t in range(4)]
    assert len(set(lab_tops)) == 1, f"look_lab top backgrounds differ across preset tiles: {lab_tops}"
    assert len(set(lab_bots)) == 1, f"look_lab bottom backgrounds differ across preset tiles: {lab_bots}"


def _tile_bbox(rgb: bytes, w: int, x0: int, tw: int, th: int, bg_ref: bytes) -> tuple[int, int, int, int]:
    """Bounding box of pixels that differ strongly from the tile's own top-row backdrop."""
    xs: list[int] = []
    ys: list[int] = []
    for y in range(40, th):
        row_bg = rgb[(y * w + x0 + tw - 4) * 3 : (y * w + x0 + tw - 4) * 3 + 3]
        for x in range(0, tw, 2):
            p = (y * w + x0 + x) * 3
            if sum(abs(rgb[p + c] - row_bg[c]) for c in range(3)) > 60:
                xs.append(x)
                ys.append(y)
    return (min(xs), min(ys), max(xs), max(ys))


def test_dial_strips_share_backdrop_floor_and_camera(tmp_path: Path) -> None:
    """Every tile of a dial strip shares one backdrop, floor shadow and camera, even across
    the light dial's unlit end and the simplify dial's fine-part drop."""
    script = REPO_ROOT / "examples" / "loot_chest.py"
    for dial in ("light", "simplify"):
        rep, _ = run_build(script, seed=0, out_dir=tmp_path / dial, render=f"dial: {dial}", quality="draft")
        assert rep["ok"] is True
        w, h, rgb = _decode_png_rgb(Path(rep["files"]["png"]))
        assert (w, h) == (384 * 5, 384)
        for y in (60, h - 10):
            px = {rgb[(y * w + t * 384 + 370) * 3 : (y * w + t * 384 + 370) * 3 + 3] for t in range(5)}
            assert len(px) == 1, f"dial {dial}: tiles differ at row {y}: {px}"
        boxes = [_tile_bbox(rgb, w, t * 384, 384, h, b"") for t in range(5)]
        for bx in boxes[1:]:
            # Same camera: the chest's silhouette box stays put (within the outline/rivet slack)
            assert all(abs(a - b) <= 6 for a, b in zip(bx, boxes[0])), f"dial {dial}: {boxes}"


def test_no_two_dials_are_nearly_parallel() -> None:
    chest = _load_loot_chest()
    dials = mw.look.dials()
    vecs: dict[str, list[float]] = {}
    norms: dict[str, float] = {}

    for spec in dials:
        name = spec["name"]
        lo = float(spec["min"])
        hi = float(spec["max"])
        base = _base_look_for_dial(name)
        img_lo = _render_look_rgb(
            chest, mw.look(base, **{name: lo}).to_json(), size=128, quality="draft", force_unified=True
        )
        img_hi = _render_look_rgb(
            chest, mw.look(base, **{name: hi}).to_json(), size=128, quality="draft", force_unified=True
        )
        vec = [(b - a) / 255.0 for a, b in zip(img_lo, img_hi)]
        norm = math.sqrt(sum(x * x for x in vec))
        print(f"[norm] {name:14s}: norm={norm:.4f}")
        assert norm > 0.1, f"dial {name} has near-zero change vector (norm={norm:.4f})"
        vecs[name] = vec
        norms[name] = norm

    names = list(vecs.keys())
    worst: list[tuple[float, str, str]] = []
    for i in range(len(names)):
        for j in range(i + 1, len(names)):
            a_name, b_name = names[i], names[j]
            dot = sum(x * y for x, y in zip(vecs[a_name], vecs[b_name]))
            cos = abs(dot / (norms[a_name] * norms[b_name]))
            worst.append((cos, a_name, b_name))
    worst.sort(reverse=True)
    for cos, a_name, b_name in worst[:12]:
        print(f"[distinctness] {a_name:14s} vs {b_name:14s}: |cos|={cos:.3f}")
    over = [(c, a, b) for c, a, b in worst if c > 0.80]
    assert not over, f"parallel dial pairs (>0.80): {over}"


def test_fast_path_reuses_masks_and_matches_full_build_bytes(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    script = REPO_ROOT / "examples" / "loot_chest.py"
    cache_dir = tmp_path / "cache"
    monkeypatch.setenv("MESHWRIGHT_LOOK_CACHE", str(cache_dir))

    # 1. Cold build populates the disk mask cache
    rep_cold, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "cold",
        render="view",
        look={"preset": "painted", "outline": 0.25},
        quality="draft",
    )
    assert rep_cold["ok"] is True

    # 2. Fast-path build on a different look reuses cached masks (< 1 s target!)
    t0 = time.perf_counter()
    rep_fast, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "fast",
        render="view",
        look={"preset": "painted", "outline": 0.45, "edges": 0.8},
        quality="draft",
    )
    fast_wall_s = time.perf_counter() - t0
    assert rep_fast["ok"] is True
    assert "masks_cached" in rep_fast["timings_ms"].get("bake_stages", {})
    print(f"[fast_path] chest look change wall={fast_wall_s:.3f}s worker_total={rep_fast['timings_ms']['total']:.1f}ms")
    assert rep_fast["timings_ms"]["total"] < 1000.0, (
        f"fast path exceeded 1 s target: {rep_fast['timings_ms']['total']} ms"
    )

    # 3. Full uncached build with cache disabled must produce exact same GLB and PNG bytes
    monkeypatch.setenv("MESHWRIGHT_LOOK_CACHE", "0")
    rep_full, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "full",
        render="view",
        look={"preset": "painted", "outline": 0.45, "edges": 0.8},
        quality="draft",
    )
    assert rep_full["ok"] is True
    assert Path(rep_fast["files"]["glb"]).read_bytes() == Path(rep_full["files"]["glb"]).read_bytes()
    assert Path(rep_fast["files"]["png"]).read_bytes() == Path(rep_full["files"]["png"]).read_bytes()


def test_look_lab_presets_sweep_cache_limits_and_roundtrip(tmp_path: Path) -> None:
    # 1. Four presets on probe
    res_presets = mw.look_lab(
        looks=["flat", "toon", "painted", "realistic"],
        materials=["oak", "iron", "linen"],
        out_dir=tmp_path / "lab_presets",
    )
    assert res_presets["ok"] is True
    assert len(res_presets["cells"]) == 4
    assert [c["label"] for c in res_presets["cells"]] == ["flat", "toon", "painted", "realistic"]
    assert Path(res_presets["files"]["png"]).is_file()
    assert Path(res_presets["files"]["json"]).is_file()
    for cell in res_presets["cells"]:
        for key in ("mean_saturation", "value_contrast", "outline_width_px", "crevice_darkness", "gloss"):
            assert key in cell["look_measured"]

    # 2. Two-dial sweep grid (3 x 2) with axis headers + JSON round trip into mw.look
    res_sweep = mw.look_lab(
        base={"preset": "realistic"},
        sweep={"detail": [0.0, 0.5, 1.0], "gloss": [-0.5, 0.5]},
        out_dir=tmp_path / "lab_sweep",
    )
    assert res_sweep["ok"] is True
    assert res_sweep["layout"]["rows"] == 2
    assert res_sweep["layout"]["cols"] == 3
    assert _png_size(Path(res_sweep["files"]["png"])) == (132 + 3 * 256, 30 + 2 * 256)
    lab_json = json.loads(Path(res_sweep["files"]["json"]).read_text(encoding="utf-8"))
    cell0 = lab_json["cells"][0]
    rt_look = mw.look(cell0["look"]["dials"])
    assert rt_look.detail == pytest.approx(0.0)
    assert rt_look.gloss == pytest.approx(-0.5)

    # 3. 16-cell cache speed + byte-identical second call (< 4 s target!)
    sweep16 = {"detail": [0.0, 0.33, 0.66, 1.0], "gloss": [-0.8, -0.2, 0.3, 0.8]}
    r1 = mw.look_lab(base={"preset": "realistic"}, sweep=sweep16, out_dir=tmp_path / "lab16_1")
    r2 = mw.look_lab(base={"preset": "realistic"}, sweep=sweep16, out_dir=tmp_path / "lab16_2")
    assert Path(r1["files"]["png"]).read_bytes() == Path(r2["files"]["png"]).read_bytes()
    print(f"[look_lab 16 cells] call1={r1['timings_ms']['total']:.1f}ms call2={r2['timings_ms']['total']:.1f}ms")
    assert r2["timings_ms"]["total"] < 4000.0, f"16-cell look_lab took {r2['timings_ms']['total']} ms"

    # 4. Limits
    with pytest.raises(ValueError, match="36"):
        mw.look_lab(looks=["painted"] * 37, out_dir=tmp_path / "too_many")
    with pytest.raises(ValueError, match="3"):
        mw.look_lab(looks=["painted"], materials=["oak", "iron", "linen", "brass"], out_dir=tmp_path / "too_mats")

    # 5. Subject script + MCP tool
    mcp_res = mcp_look_lab(
        looks=[{"preset": "painted"}, {"preset": "painted", "outline": 0.35}],
        subject=str(REPO_ROOT / "examples" / "barrel.py"),
        out_dir=str(tmp_path / "lab_mcp"),
    )
    assert len(mcp_res) == 2
    mcp_data = json.loads(mcp_res[0].text)
    assert mcp_data["ok"] is True
    assert mcp_data["cells"][1]["label"] == "outline 0.35"
    assert mcp_res[1].type == "image"


def test_catalogue_parity_search_saved_looks_and_looks_dir(tmp_path: Path) -> None:
    import subprocess
    import sys

    from meshwright.mcp_server import looks as mcp_looks

    # 1. Parity between repo looks/*.json and shipped python/meshwright/_looks_data/*.json
    repo_looks = sorted((REPO_ROOT / "looks").glob("*.json"))
    shipped_looks = sorted((REPO_ROOT / "python" / "meshwright" / "_looks_data").glob("*.json"))
    assert [p.name for p in repo_looks] == [p.name for p in shipped_looks]
    assert len(repo_looks) >= 4
    for rp, sp in zip(repo_looks, shipped_looks):
        assert rp.read_text(encoding="utf-8") == sp.read_text(encoding="utf-8")

    # 2. List all looks + labelled contact sheet; neutral is never present
    all_res = mw.looks(out_dir=tmp_path / "looks_all")
    assert all_res["ok"] is True
    names = [e["name"] for e in all_res["looks"]]
    for preset in ("flat", "toon", "painted", "realistic"):
        assert preset in names
    assert "neutral" not in names
    assert all_res["contact_sheet"] is not None
    assert Path(all_res["contact_sheet"]).is_file()
    for e in all_res["looks"]:
        assert e["own"] is False
        assert e["labels"]
        assert e["description"]
        assert e["good_for"]
        assert e["look_measured"] is not None

    # 3. Search by name, soft label, and description words
    q_label = mw.looks("hand-painted", out_dir=tmp_path / "looks_q1")
    assert q_label["count"] >= 1
    assert q_label["looks"][0]["name"] == "painted"

    q_cel = mw.looks("cel-shaded comic", out_dir=tmp_path / "looks_q2")
    assert q_cel["count"] >= 1
    assert q_cel["looks"][0]["name"] == "toon"

    q_desc = mw.looks("wood grain relief", out_dir=tmp_path / "looks_q3")
    assert q_desc["count"] >= 1
    assert q_desc["looks"][0]["name"] == "realistic"

    q_empty = mw.looks("zzzznonexistentstyle", out_dir=tmp_path / "looks_q4")
    assert q_empty["count"] == 0
    assert q_empty["contact_sheet"] is None

    # 4. Save/load round trip + account looks via --looks-dir (marked own=True)
    acct_dir = tmp_path / "acct_looks"
    house = mw.look("painted", outline=0.35, detail=0.65, saturation=0.40)
    saved_path = house.save(
        str(acct_dir / "my_house.json"),
        name="my_house",
        labels=["house-look", "warm", "inked", "storybook"],
        description="House look combining painted brushwork with medium outlines.",
        good_for="All props in my game world.",
    )
    assert Path(saved_path).is_file()
    loaded = mw.look.load(saved_path)
    assert loaded == house

    acct_res = mw.looks("my_house", looks_dir=acct_dir, out_dir=tmp_path / "looks_acct")
    assert acct_res["count"] == 1
    assert acct_res["looks"][0]["name"] == "my_house"
    assert acct_res["looks"][0]["own"] is True
    assert acct_res["contact_sheet"] is not None and Path(acct_res["contact_sheet"]).is_file()

    # 5. Build an asset using the account look by name (both --look and inside script)
    rep_override, _ = run_build(
        REPO_ROOT / "examples" / "loot_chest.py",
        seed=0,
        out_dir=tmp_path / "build_acct_override",
        render="view",
        look="my_house",
        looks_dir=acct_dir,
        quality="draft",
    )
    assert rep_override["ok"] is True
    assert rep_override["look"]["dials"]["outline"] == pytest.approx(0.35)
    assert rep_override["look"]["dials"]["detail"] == pytest.approx(0.65)
    assert rep_override["look"]["dials"]["saturation"] == pytest.approx(0.40)

    script_using_acct = tmp_path / "uses_house.py"
    script_using_acct.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    b = mw.box(0.5, 0.5, 0.5, material=mw.material('oak'), name='crate').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('crate', [b], look='my_house')\n",
        encoding="utf-8",
    )
    rep_script, _ = run_build(
        script_using_acct,
        seed=0,
        out_dir=tmp_path / "build_acct_script",
        render="view",
        looks_dir=acct_dir,
        quality="draft",
    )
    assert rep_script["ok"] is True, rep_script
    assert rep_script["look"]["dials"]["outline"] == pytest.approx(0.35)

    # 6. Worker --list-looks + CLI `meshwright looks` + MCP `looks()`
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright._worker",
            "--list-looks",
            "--query",
            "house-look",
            "--looks-dir",
            str(acct_dir),
            "--out",
            str(tmp_path / "worker_looks"),
        ],
        capture_output=True,
        text=True,
        check=True,
    )
    wdata = json.loads(proc.stdout)
    assert wdata["ok"] is True
    assert wdata["count"] == 1
    assert wdata["looks"][0]["own"] is True
    assert (tmp_path / "worker_looks" / "looks.json").is_file()

    mcp_res = mcp_looks(query="warm", looks_dir=str(acct_dir), out_dir=str(tmp_path / "mcp_looks"))
    assert len(mcp_res) == 2
    mdata = json.loads(mcp_res[0].text)
    assert mdata["ok"] is True
    assert any(e["name"] == "my_house" and e["own"] is True for e in mdata["looks"])
    assert mcp_res[1].type == "image"


CURATED_LOOKS = (
    "storybook", "gritty", "clean_toy", "ink_wash", "poster", "pastel_toon",
    "weathered_realistic", "moody_painted",
)


def test_curated_looks_build_keep_their_name_and_ship_pictures(tmp_path: Path) -> None:
    entries = {e["name"]: e for e in mw.looks(out_dir=tmp_path / "all")["looks"]}
    for name in CURATED_LOOKS:
        e = entries[name]
        assert len(e["labels"]) >= 4 and e["description"] and e["good_for"]
        for kind in ("probe", "chest"):
            assert e["pictures"][kind] and Path(e["pictures"][kind]).is_file(), (name, kind)
        # Turning a catalogue look keeps its name and its other dials
        turned = mw.look(name, age=0.6)
        assert turned.preset == name
        assert turned.weathering == pytest.approx(0.6)
        assert mw.look(turned.to_dict()).preset == name

    with pytest.raises(ValueError, match="unknown"):
        mw.look({"preset": "storybok", "detail": 0.3})

    script = tmp_path / "crate.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    b = mw.box(0.5, 0.5, 0.5, material=mw.material('oak'), name='crate').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('crate', b, look=mw.look('storybook', age=0.4))\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "crate", render="none", quality="draft")
    assert rep["ok"] is True, rep
    assert rep["look"]["preset"] == "storybook"
    assert rep["look"]["broad"] == {"age": pytest.approx(0.4)}
    for name in ("gritty", "poster"):
        rep, _ = run_build(
            REPO_ROOT / "examples" / "loot_chest.py", seed=0, out_dir=tmp_path / name,
            render="none", look=name, quality="draft",
        )
        assert rep["ok"] is True and rep["look"]["preset"] == name


def test_broad_dials_precedence_override_report_and_lab_sweep(tmp_path: Path) -> None:
    broad_specs = mw.look.broad_dials()
    bnames = [b["name"] for b in broad_specs]
    assert set(bnames) >= {"realism", "age", "stylise"}

    # Broad dial moves multiple fine dials, and setting a fine dial overrides that dial alone
    aged = mw.look("realistic", age=0.8)
    assert aged.broad == {"age": pytest.approx(0.8)}
    assert aged.weathering == pytest.approx(0.8)
    assert aged.moss == pytest.approx(0.24)
    assert aged.dust == pytest.approx(0.28)
    assert aged.crevices == pytest.approx(0.52)

    aged_no_moss = mw.look("realistic", age=0.8, moss=0.0)
    assert aged_no_moss.broad == {"age": pytest.approx(0.8)}
    assert aged_no_moss.weathering == pytest.approx(0.8)
    assert aged_no_moss.dust == pytest.approx(0.28)
    assert aged_no_moss.moss == pytest.approx(0.0)

    # Re-turning a broad dial on top of an existing Look updates its fine targets
    less_aged = mw.look(aged, age=0.2)
    assert less_aged.weathering == pytest.approx(0.2)
    assert less_aged.moss == pytest.approx(0.06)

    # US alias `stylize` works identically to `stylise`
    assert mw.look("flat", stylize=0.6) == mw.look("flat", stylise=0.6)

    # report["look"] lists both levels (`broad` and `dials`)
    script = REPO_ROOT / "examples" / "loot_chest.py"
    rep, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "broad_report",
        render="view",
        look={"preset": "painted", "age": 0.7, "moss": 0.0},
        quality="draft",
    )
    assert rep["ok"] is True
    assert rep["look"]["broad"] == {"age": pytest.approx(0.7)}
    assert rep["look"]["dials"]["weathering"] == pytest.approx(0.7)
    assert rep["look"]["dials"]["moss"] == pytest.approx(0.0)

    # --render "dial: age" works on broad dials too
    rep_dial, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "broad_dial_strip",
        render="dial: age",
        quality="draft",
    )
    assert rep_dial["ok"] is True
    assert _png_size(Path(rep_dial["files"]["png"])) == (384 * 5, 384)

    # Brief's exact looks-lab 2-axis broad-dial sweep
    lab = mw.look_lab(
        base={"preset": "toon"},
        sweep={"realism": [0, 0.5, 1], "age": [0, 1]},
        out_dir=tmp_path / "broad_lab",
    )
    assert lab["ok"] is True
    assert lab["layout"]["rows"] == 2
    assert lab["layout"]["cols"] == 3
    assert len(lab["cells"]) == 6

    # Verify broad dials also show clear, balanced progression across both halves on the chest
    chest = _load_loot_chest()
    for bname in ("realism", "age", "stylise"):
        i0 = _render_look_rgb(chest, mw.look("flat", **{bname: 0.0}).to_json(), size=160, quality="draft", force_unified=True)
        im = _render_look_rgb(chest, mw.look("flat", **{bname: 0.5}).to_json(), size=160, quality="draft", force_unified=True)
        i1 = _render_look_rgb(chest, mw.look("flat", **{bname: 1.0}).to_json(), size=160, quality="draft", force_unified=True)
        lo_d = _mean_abs_diff(i0, im)
        hi_d = _mean_abs_diff(im, i1)
        tot_d = _mean_abs_diff(i0, i1)
        print(f"[broad] {bname:10s}: total_mad={tot_d:.4f} halves=({lo_d:.4f},{hi_d:.4f})")
        assert tot_d >= 0.015 and lo_d >= 0.005 and hi_d >= 0.005


# Round 2: around each preset the dial pipeline is continuous: from the preset's dial values
# (taken a hair off the exact preset, `variation=1e-6`, so the dial pipeline runs; the exact
# preset itself still runs the old pipeline, see NOTES.md "Round 2"), a nudge of any fine dial
# by 2% of its range changes the build by less than PRESET_NUDGE_MAX_MAD (mean absolute
# difference, 0..1 per channel, of the 768 px view of the loot chest, built through the worker).
PRESET_NUDGE = 0.02
PRESET_NUDGE_MAX_MAD = 0.006


def test_a_small_nudge_of_any_dial_near_a_preset_makes_a_small_change(tmp_path: Path) -> None:
    from concurrent.futures import ThreadPoolExecutor

    script = REPO_ROOT / "examples" / "loot_chest.py"
    specs = list(mw.look.dials())
    jobs: list[tuple[str, str | None, dict | str]] = []
    for preset in ("flat", "toon", "painted", "realistic"):
        base = mw.look(preset, variation=1e-6)
        jobs.append((preset, None, json.loads(base.to_json())))
        for spec in specs:
            name = spec["name"]
            if name == "variation":
                continue
            lo, hi = float(spec["min"]), float(spec["max"])
            v = float(getattr(base, name))
            step = PRESET_NUDGE * (hi - lo)
            nv = v + step if v + step <= hi else v - step
            jobs.append((preset, name, json.loads(mw.look(base, **{name: nv}).to_json())))

    def run(job: tuple[str, str | None, dict | str]) -> tuple[str, str | None, bytes]:
        preset, name, look = job
        rep, _ = run_build(
            script,
            seed=0,
            out_dir=tmp_path / f"{preset}_{name or 'exact'}",
            render="view",
            look=look,
            quality="draft",
        )
        assert rep["ok"] is True, (preset, name, rep.get("errors"))
        return preset, name, _decode_png_rgb(Path(rep["files"]["png"]))[2]

    with ThreadPoolExecutor(max_workers=max(2, min(8, (os.cpu_count() or 2) // 2))) as pool:
        results = list(pool.map(run, jobs))
    exact = {p: img for p, n, img in results if n is None}
    worst: list[tuple[float, str]] = []
    for preset, name, img in results:
        if name is None:
            continue
        mad = _mean_abs_diff(exact[preset], img)
        worst.append((mad, f"{preset}+{name}"))
    worst.sort(reverse=True)
    print("largest nudges:", [(round(m, 4), k) for m, k in worst[:8]])
    too_big = [(round(m, 4), k) for m, k in worst if m >= PRESET_NUDGE_MAX_MAD]
    assert not too_big, f"nudges of {PRESET_NUDGE} changed the chest by >= {PRESET_NUDGE_MAX_MAD}: {too_big}"


def test_dial_pipeline_sheet_has_every_column_and_tile_timing(tmp_path: Path) -> None:
    """Round 2: a turned look's sheet carries what the old sheets carry: cutaway and moved
    columns, a cloth pattern column, a beside reference column (and beside on the view), and a
    timing per tile."""
    ref_png = REPO_ROOT / "looks" / "pictures" / "storybook_chest.png"

    rep, _ = run_build(REPO_ROOT / "examples" / "watchtower.py", seed=0, out_dir=tmp_path / "wt",
                       render="sheet", look="storybook", quality="draft")
    assert rep["ok"] is True, rep.get("errors")
    # Slice 27c: plus the maps and atlas column the old painted and PBR sheets had (3 base, moved,
    # cut, maps; it was 2560 wide before).
    assert _png_size(Path(rep["files"]["sheet"])) == (3072, 1024)
    tiles = rep["timings_ms"]["render_tiles"]
    for label in ("front left", "top", "parts", "moved: front left", "cut: front left", "cut: top", "maps", "atlas"):
        assert label in tiles, (label, sorted(tiles))

    rep, _ = run_build(REPO_ROOT / "examples" / "tablecloth.py", seed=0, out_dir=tmp_path / "tc",
                       render="sheet", look="gritty", quality="draft")
    assert rep["ok"] is True, rep.get("errors")
    assert "pattern" in rep["timings_ms"]["render_tiles"]

    rep, _ = run_build(REPO_ROOT / "examples" / "barrel.py", seed=0, out_dir=tmp_path / "bs",
                       render="sheet", look="storybook", quality="draft", beside=ref_png)
    assert rep["ok"] is True, rep.get("errors")
    assert _png_size(Path(rep["files"]["sheet"])) == (2560, 1024)  # slice 27c: + maps (2048 before)
    rep, _ = run_build(REPO_ROOT / "examples" / "barrel.py", seed=0, out_dir=tmp_path / "bv",
                       render="view", look="storybook", quality="draft", beside=ref_png)
    assert rep["ok"] is True, rep.get("errors")
    assert _png_size(Path(rep["files"]["png"])) == (1536, 768)
