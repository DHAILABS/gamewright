"""Slice 74 (faces F3 & F4) end-to-end tests:
1. 15 expression & speech keys on every body (default on, sparse glTF, gene coexistence,
   fitted apparel following, report["person"]["face"]["expressions"], Godot verification).
2. Eye look-at limits, upper-lid gaze follow, and `p.face_rig` + report fields.
3. Face clips (`blink`, `talk`, one-shots, `look_around`), `extras.meshwright.active_morphs`,
   additive layering over body clips in Godot, and guide caps.
"""

from __future__ import annotations

import json
import math
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._person import STANDARD_EXPRESSIONS, VRM_EXPRESSIONS

REPO_ROOT = Path(__file__).resolve().parent.parent


def _export_glb_and_report(asset: mw.Asset) -> tuple[bytes, dict]:
    arts = mw._core._build_asset_artifacts(
        asset,
        "none",
        None,
        None,
        "front",
        "neutral",
        "standard",
        None,
    )
    rep = json.loads(arts["check_json"])
    assert rep["ok"], rep.get("errors")
    return bytes(arts["glb"]), rep


def _parse_glb(glb: bytes) -> tuple[dict, int]:
    jlen, _ = struct.unpack_from("<II", glb, 12)
    doc = json.loads(glb[20 : 20 + jlen].decode("utf-8"))
    return doc, 20 + jlen + 8


def _read_accessor(glb: bytes, doc: dict, bin_off: int, acc_idx: int) -> list[tuple[float, float, float]]:
    acc = doc["accessors"][acc_idx]
    cnt = int(acc["count"])
    out = [(0.0, 0.0, 0.0)] * cnt
    if "bufferView" in acc:
        bv = doc["bufferViews"][acc["bufferView"]]
        off = bin_off + int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
        stride = int(bv.get("byteStride", 12))
        for i in range(cnt):
            out[i] = struct.unpack_from("<3f", glb, off + i * stride)
    if "sparse" in acc:
        sp = acc["sparse"]
        sc = int(sp["count"])
        ibv = doc["bufferViews"][sp["indices"]["bufferView"]]
        ioff = bin_off + int(ibv.get("byteOffset", 0)) + int(sp["indices"].get("byteOffset", 0))
        ict = int(sp["indices"]["componentType"])
        vbv = doc["bufferViews"][sp["values"]["bufferView"]]
        voff = bin_off + int(vbv.get("byteOffset", 0)) + int(sp["values"].get("byteOffset", 0))
        for i in range(sc):
            idx = (
                struct.unpack_from("<H", glb, ioff + i * 2)[0]
                if ict == 5123
                else struct.unpack_from("<I", glb, ioff + i * 4)[0]
            )
            out[idx] = struct.unpack_from("<3f", glb, voff + i * 12)
    return out


# ---------------------------------------------------------------------------
# Item 1: 15 expression & speech shape keys, on every body
# ---------------------------------------------------------------------------


def test_item1_default_expressions_on_all_bodies_and_presets() -> None:
    assert len(STANDARD_EXPRESSIONS) == 15
    assert len(VRM_EXPRESSIONS) == 13

    # The standard set builds all 15 keys across adult ages and head widths.
    for label, kw in [
        ("man", dict(sex="male", age=25)),
        ("woman", dict(sex="female", age=25)),
        ("elderly78", dict(sex="male", age=78)),
        ("wide_head", dict(sex="male", age=25, regions={"head": {"width": 1.35}})),
    ]:
        p = mw.person(**kw)
        assert p.expressions == STANDARD_EXPRESSIONS, label
        glb, rep = _export_glb_and_report(mw.asset(f"expr_{label}", p, style="neutral"))
        gl, _ = _parse_glb(glb)
        body_m = next(m for m in gl["meshes"] if m["name"] == "body")
        assert body_m["extras"]["targetNames"] == list(STANDARD_EXPRESSIONS), label
        # Report lists all 15 keys with bytes and furthest point moved
        face_exprs = rep["person"]["face"]["expressions"]
        assert [e["name"] for e in face_exprs] == list(STANDARD_EXPRESSIONS), label
        for e in face_exprs:
            assert e["bytes"] > 0, (label, e)
            assert e["max_move_mm"] >= 2.0, (label, e)
            assert e["sparse"] is True, (label, e)

    # `expressions="none"` leaves them out; `"vrm"` emits 13; explicit list emits exact subset.
    p_none = mw.person("female", expressions="none")
    assert p_none.expressions == ()
    glb_n, rep_n = _export_glb_and_report(mw.asset("expr_none", p_none, style="neutral"))
    gl_n, _ = _parse_glb(glb_n)
    body_n = next(m for m in gl_n["meshes"] if m["name"] == "body")
    assert "targetNames" not in body_n.get("extras", {})
    assert not rep_n["person"]["face"].get("expressions")

    p_vrm = mw.person("female", expressions="vrm")
    assert p_vrm.expressions == VRM_EXPRESSIONS

    p_sub = mw.person("male", expressions=["happy", "blink", "aa", "afraid"])
    assert p_sub.expressions == ("happy", "blink", "aa", "afraid")

    with pytest.raises(ValueError, match="unknown expression"):
        mw.person("female", expressions=["happy", "not_a_real_key"])


def test_item1_gene_and_expression_keys_coexist_without_clashing() -> None:
    p = mw.person(
        "male",
        morphs={
            "nose_wide": {"regions": {"nose": {"width": 1.35}}},
            "weight_heavy": {"weight": 1.0},
        },
        expressions="standard",
    )
    glb, rep = _export_glb_and_report(mw.asset("gene_and_expr", p, style="neutral"))
    gl, _ = _parse_glb(glb)
    body_m = next(m for m in gl["meshes"] if m["name"] == "body")
    tnames = body_m["extras"]["targetNames"]
    assert tnames == ["nose_wide", "weight_heavy", *STANDARD_EXPRESSIONS]
    assert len(set(tnames)) == len(tnames)
    assert "nose_wide" in rep["person"]["keys"]
    assert "happy" in rep["person"]["keys"]
    assert len(rep["person"]["face"]["expressions"]) == 15

    # Clashing gene key name raises cleanly
    with pytest.raises(ValueError, match="clashes"):
        mw.person("female", morphs={"happy": {"weight": 0.8}})


def test_item1_expression_keys_follow_onto_fitted_beard_and_hood() -> None:
    p = mw.person("male", age=30, expressions=["aa", "happy", "surprised", "blink"])
    jaw_pt = p.joints["jaw"]
    mouth_pt = p.joints["mouth"]
    # Build a fitted cloth beard hugging the lower cheeks & chin, bound with follow_skin=True.
    beard_raw = mw.box(
        0.10,
        0.07,
        0.055,
        material=mw.material("cloth", tint="#4b3421"),
        name="beard",
    ).move(
        left=0.0,
        up=0.5 * (jaw_pt.y + mouth_pt.y) - 0.015,
        front=jaw_pt.z + 0.025,
    )
    beard = p.bind(beard_raw, follow_skin=True, clearance=0.004)
    glb, rep = _export_glb_and_report(mw.asset("bearded_man", p, beard, style="neutral"))
    gl, bin_off = _parse_glb(glb)
    gl_meshes = {m["name"]: m for m in gl["meshes"]}
    assert gl_meshes["beard"]["extras"]["targetNames"] == ["aa", "happy", "surprised", "blink"]

    # Verify beard vertices actually move downward with the jaw under `aa` (> 5 mm)!
    b_prim = gl_meshes["beard"]["primitives"][0]
    aa_deltas = _read_accessor(glb, gl, bin_off, b_prim["targets"][0]["POSITION"])
    min_dy_mm = min(d[1] for d in aa_deltas) * 1000.0
    max_move_mm = max(math.sqrt(d[0] ** 2 + d[1] ** 2 + d[2] ** 2) for d in aa_deltas) * 1000.0
    assert min_dy_mm < -5.0, f"beard did not drop with jaw under `aa` (min_dy={min_dy_mm:.2f} mm)"
    assert max_move_mm > 5.0
    assert "beard" in rep["person"]["keys"]["aa"]["parts"]


def test_item1_godot_reads_sparse_expression_morphs(tmp_path: Path) -> None:
    godot = shutil.which("godot")
    if not godot:
        pytest.skip("godot not installed")

    p = mw.person("female", age=25, detail="medium")
    glb, rep = _export_glb_and_report(mw.asset("godot_f3_woman", p, style="neutral"))
    glb_path = tmp_path / "f3_woman.glb"
    out_json = tmp_path / "godot_morphs.json"
    glb_path.write_bytes(glb)

    proc = subprocess.run(
        [godot, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_morph_check.gd"), "--", str(glb_path), str(out_json)],
        capture_output=True,
        text=True,
        timeout=60,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    gd = json.loads(out_json.read_text())
    assert gd["body"]["blend_shape_names"] == list(STANDARD_EXPRESSIONS)
    gl, bin_off = _parse_glb(glb)
    body_gl = next(m for m in gl["meshes"] if m["name"] == "body")
    prim = body_gl["primitives"][0]
    base_pos = _read_accessor(glb, gl, bin_off, prim["attributes"]["POSITION"])
    surf_gd = gd["body"]["surfaces"][0]
    for ti, ename in enumerate(STANDARD_EXPRESSIONS):
        deltas = _read_accessor(glb, gl, bin_off, prim["targets"][ti]["POSITION"])
        gd_verts = surf_gd["blend_shapes"][ti]
        worst_mm = max(
            math.dist((bx + dx, by + dy, bz + dz), tuple(gv)) * 1000.0
            for (bx, by, bz), (dx, dy, dz), gv in zip(base_pos, deltas, gd_verts)
        )
        assert worst_mm < 0.01, f"Godot blend shape {ename} differed by {worst_mm:.5f} mm"


# ---------------------------------------------------------------------------
# Item 2: Eyes that look at a point, documented limits, upper-lid follow & p.face_rig
# ---------------------------------------------------------------------------


def test_item2_face_rig_limits_and_look_down_lid_follow() -> None:
    for label, kw in [
        ("man", dict(sex="male", age=25)),
        ("woman", dict(sex="female", age=25)),
        ("elderly78", dict(sex="male", age=78)),
        ("wide_head", dict(sex="male", age=25, regions={"head": {"width": 1.35}})),
    ]:
        p = mw.person(**kw)
        fr = p.face_rig
        assert fr["head_bone"] == "Head", label
        assert fr["limits"] == {"yaw_deg": 30.0, "pitch_up_deg": 20.0, "pitch_down_deg": 25.0}, label
        assert abs(fr["upper_lid_follow"]["ratio"] - 1.0 / 3.0) < 0.01, label
        assert fr["upper_lid_follow"]["morph_left"] == "blinkLeft"
        assert fr["upper_lid_follow"]["morph_right"] == "blinkRight"

        # Eye centers in Head bone's frame reconstruct exact world LeftEye/RightEye bone heads
        by = {b.name: b for b in p.rig.bones}
        head_h = by["Head"].head
        for key, bname in (("left_eye", "LeftEye"), ("right_eye", "RightEye")):
            eye = fr[key]
            assert eye["bone"] == bname
            recon = (
                head_h.x + eye["center"][0],
                head_h.y + eye["center"][1],
                head_h.z + eye["center"][2],
            )
            bh = by[bname].head
            err_mm = math.dist(recon, (bh.x, bh.y, bh.z)) * 1000.0
            assert err_mm < 0.01, f"{label}.{bname} center mismatch: {err_mm:.4f} mm"
            assert eye["forward"][2] > 0.98, (label, eye["forward"])
            assert eye["up"][1] > 0.95, (label, eye["up"])

        glb, rep = _export_glb_and_report(mw.asset(f"rig_{label}", p, style="neutral"))
        assert rep["person"]["face"]["rig"] == fr, label

    # Look-down clip automatically couples blinkLeft/blinkRight (~1/3) in exported glTF weights
    p = mw.person("female", age=25)
    look_down = mw.pose(LeftEye=("left", 25.0), RightEye=("left", 25.0))
    clip = mw.clip("look_down", 1.0, {0.0: look_down, 1.0: look_down})
    glb, _ = _export_glb_and_report(mw.asset("look_down_test", p, clips=[clip], style="neutral"))
    gl, bin_off = _parse_glb(glb)
    body_m = next(m for m in gl["meshes"] if m["name"] == "body")
    tnames = body_m["extras"]["targetNames"]
    bl_idx = tnames.index("blinkLeft")
    br_idx = tnames.index("blinkRight")
    anim = gl["animations"][0]
    w_chs = [ch for ch in anim["channels"] if ch["target"]["path"] == "weights"]
    assert w_chs, "look_down clip must emit coupled upper-lid follow weights channel"
    body_node = next(i for i, n in enumerate(gl["nodes"]) if n.get("name") == "body")
    body_w_ch = next(ch for ch in w_chs if ch["target"]["node"] == body_node)
    acc = gl["accessors"][anim["samplers"][body_w_ch["sampler"]]["output"]]
    bv = gl["bufferViews"][acc["bufferView"]]
    off = bin_off + int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
    weights0 = struct.unpack_from(f"<{len(tnames)}f", glb, off)
    assert 0.25 <= weights0[bl_idx] <= 0.45, f"blinkLeft follow weight={weights0[bl_idx]}"
    assert 0.25 <= weights0[br_idx] <= 0.45, f"blinkRight follow weight={weights0[br_idx]}"


# ---------------------------------------------------------------------------
# Item 3: Face clips, additive layering, active_morphs, Godot walk+smile+blink
# ---------------------------------------------------------------------------


def test_item3_face_clips_seeded_blink_talk_oneshots_look_around() -> None:
    expected_face = (
        "blink",
        "talk",
        "smile",
        "frown",
        "angry",
        "sad",
        "surprised",
        "afraid",
        "disgusted",
        "look_around",
    )
    assert mw.rig.FACE_CLIPS == expected_face

    p = mw.person("female", age=25)
    face_clips = p.clips("face")
    assert [c.name for c in face_clips] == list(expected_face)

    # Seeded blink jitter: two people with different seeds must NOT blink at the same time
    b1 = p.clip("blink", seed=1)
    b2 = p.clip("blink", seed=2)
    b1_again = p.clip("blink", seed=1)
    assert b1.loop and b2.loop
    assert b1.seconds == b1_again.seconds
    assert abs(b1.seconds - b2.seconds) > 0.05, (b1.seconds, b2.seconds)
    # Peak blink times differ too
    t1_peak = max(b1.morphs["blink"], key=lambda kv: kv[1])[0]
    t2_peak = max(b2.morphs["blink"], key=lambda kv: kv[1])[0]
    assert abs(t1_peak - t2_peak) > 0.08, (t1_peak, t2_peak)

    # One-shots are non-looping; blink/talk/look_around loop
    for name in ("smile", "frown", "angry", "sad", "surprised", "afraid", "disgusted"):
        c = p.clip(name)
        assert not c.loop, name
        assert 0.8 <= c.seconds <= 1.4, (name, c.seconds)
    assert p.clip("talk").loop
    assert p.clip("talk", face_only=True).loop
    assert p.clip("look_around").loop

    # Export walk + all face clips; verify `extras.meshwright.active_morphs` and zero warnings
    walk = p.clip("walk")
    glb, rep = _export_glb_and_report(
        mw.asset("face_clips_all", p, clips=[walk, *face_clips], style="neutral")
    )
    gl, _ = _parse_glb(glb)
    anims = {a["name"]: a for a in gl["animations"]}
    nodes = gl["nodes"]

    # Walk touches NO blend shapes and NO LeftEye/RightEye/Jaw bones
    for ch in anims["walk"]["channels"]:
        assert ch["target"]["path"] != "weights"
        nname = nodes[ch["target"]["node"]].get("name", "")
        assert nname not in ("LeftEye", "RightEye", "Jaw")

    # Active morphs metadata per face clip
    assert anims["blink"]["extras"]["meshwright"]["active_morphs"] == ["blink"]
    assert anims["smile"]["extras"]["meshwright"]["active_morphs"] == ["happy"]
    assert anims["frown"]["extras"]["meshwright"]["active_morphs"] == ["angry", "sad"]
    assert anims["angry"]["extras"]["meshwright"]["active_morphs"] == ["angry"]
    assert anims["sad"]["extras"]["meshwright"]["active_morphs"] == ["sad"]
    assert anims["surprised"]["extras"]["meshwright"]["active_morphs"] == ["surprised"]
    assert anims["afraid"]["extras"]["meshwright"]["active_morphs"] == ["afraid"]
    assert anims["disgusted"]["extras"]["meshwright"]["active_morphs"] == ["disgusted"]
    assert anims["talk"]["extras"]["meshwright"]["active_morphs"] == ["aa", "ee", "ih", "oh", "ou"]
    assert anims["look_around"]["extras"]["meshwright"]["active_morphs"] == ["blinkLeft", "blinkRight"]

    # Talk (default standing) also carries aa..oh + Jaw
    glb_t, _ = _export_glb_and_report(mw.asset("talk_standing", p, clips=[p.clip("talk")], style="neutral"))
    gl_t, _ = _parse_glb(glb_t)
    assert gl_t["animations"][0]["extras"]["meshwright"]["active_morphs"] == ["aa", "ee", "ih", "oh", "ou"]


def test_item3_godot_additive_walk_smile_blink_and_talk(tmp_path: Path) -> None:
    godot = shutil.which("godot")
    if not godot:
        pytest.skip("godot not installed")

    p = mw.person("female", age=25, detail="medium")
    clips = [
        p.clip("walk"),
        p.clip("smile"),
        p.clip("blink", seed=7),
        p.clip("talk", face_only=True),
        p.clip("look_around"),
    ]
    glb, rep = _export_glb_and_report(mw.asset("godot_f4_additive", p, clips=clips, style="neutral"))
    glb_path = tmp_path / "f4_additive.glb"
    out_json = tmp_path / "f4_additive.json"
    glb_path.write_bytes(glb)

    proc = subprocess.run(
        [
            godot,
            "--headless",
            "--script",
            str(REPO_ROOT / "tools" / "godot_face_clips_check.gd"),
            "--",
            str(glb_path),
            str(out_json),
        ],
        capture_output=True,
        text=True,
        timeout=60,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    gd = json.loads(out_json.read_text())
    assert gd["ok"] is True

    # Disjoint channels in Godot import
    assert gd["track_audit"]["walk"]["blend_shapes"] == []
    assert "LeftEye" not in gd["track_audit"]["walk"]["bones"]
    assert "RightEye" not in gd["track_audit"]["walk"]["bones"]
    assert "Jaw" not in gd["track_audit"]["walk"]["bones"]
    assert gd["track_audit"]["smile"]["bones"] == []
    assert gd["track_audit"]["blink"]["bones"] == []

    # Simultaneous additive playback of walk + smile + blink in Godot AnimationTree!
    comb = gd["additive_walk_smile_blink"]
    assert max(comb["left_leg_deg"], comb["right_leg_deg"]) > 10.0, comb
    assert comb["happy_weight"] > 0.70, comb
    assert comb["blink_weight"] > 0.85, comb

    # Talk speech loop moves Jaw and all 5 vowels
    assert gd["talk"]["max_jaw_deg"] > 5.0, gd["talk"]
    for v in ("aa", "ih", "ou", "ee", "oh"):
        assert gd["talk"]["vowel_peaks"].get(v, 0.0) > 0.45, (v, gd["talk"])

    # Look around turns eyes and triggers upper-lid follow on look-down
    assert gd["look_around"]["max_eye_deg"] > 10.0, gd["look_around"]
    assert gd["look_around"]["max_lid_follow"] > 0.20, gd["look_around"]
