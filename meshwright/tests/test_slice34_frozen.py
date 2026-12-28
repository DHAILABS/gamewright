"""Slice 34: the four frozen carousel assets build clean in every style without their work-arounds
(the knight's helmet, the fruit cart, the alchemist's still and the watermill; see slice34_variants.py)."""

from __future__ import annotations

import shutil
from pathlib import Path

import pytest

from meshwright._runner import run_build

import slice34_variants as variants

STYLES = ["flat", "toon", "painted", "realistic"]
VARIANTS = {
    "helmet": variants.helmet_without_workarounds,
    "cart": variants.cart_without_workarounds,
    "still": variants.still_without_workarounds,
    "watermill": variants.watermill_without_workarounds,
}


def _write(tmp_path: Path, name: str, src: str) -> Path:
    # The watermill's stone images sit beside the frozen scripts.
    shutil.copytree(variants.FROZEN / "textures", tmp_path / "textures", dirs_exist_ok=True)
    p = tmp_path / f"{name}.py"
    p.write_text(src, encoding="utf-8")
    return p


@pytest.mark.parametrize("style", STYLES)
@pytest.mark.parametrize("name", list(VARIANTS))
def test_frozen_assets_without_their_work_arounds_build_clean(tmp_path: Path, name: str, style: str) -> None:
    script = _write(tmp_path, name, VARIANTS[name]())
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=600, style=style)
    assert report["errors"] == [], report["errors"]
    assert report["clean"], [(w["code"], w.get("part"), w["message"][:160]) for w in report["warnings"]]


@pytest.mark.parametrize("style", STYLES)
def test_the_frozen_watermill_builds_clean(tmp_path: Path, style: str) -> None:
    report, _ = run_build(variants.FROZEN / "watermill.py", out_dir=tmp_path / "out", render="none", timeout=600,
                          style=style)
    assert report["errors"] == [] and report["clean"], report["warnings"]


def test_the_variants_use_what_slice_34_fixed() -> None:
    assert "knife(" in variants.helmet_without_workarounds()
    assert "mw.stuffed(mw.cylinder(0.176, 0.5, name=" in variants.cart_without_workarounds()
    still = variants.still_without_workarounds()
    assert "_core" in still and '.text("SAL' in still
    assert "mw.stuffed(" in variants.watermill_without_workarounds()
