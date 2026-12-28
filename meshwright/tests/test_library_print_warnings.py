"""A printable model with print warnings can still be kept in a library (kj, 7 December: his enclosure was refused)."""

from __future__ import annotations

import json
from pathlib import Path

from meshwright._library import add_to_library

THIN_PLATE = (
    "import meshwright as mw\n"
    "\n"
    "def build(seed=0):\n"
    "    plate = mw.box(0.03, 0.002, 0.03, color='#8a8a8a', name='plate').place('bottom', at=mw.ORIGIN)\n"
    "    return mw.asset('thin_plate', plate, print=mw.print(process='fdm', min_wall=3.0))\n"
)


def test_print_warnings_are_stored_not_refused(tmp_path: Path) -> None:
    script = tmp_path / "thin_plate.py"
    script.write_text(THIN_PLATE, encoding="utf-8")
    res = add_to_library(
        script=script,
        name="thin_plate",
        description="A 2 mm plate, thinner than the 3 mm minimum wall it is printed with.",
        tags=["test"],
        library_dir=tmp_path / "lib",
    )
    assert res["ok"] is True, res
    meta = json.loads((tmp_path / "lib" / "thin_plate" / "entry.json").read_text(encoding="utf-8"))
    stored = meta.get("warnings") or []
    assert any(w.get("class") == "print" and w.get("code") == "print_thin_wall" for w in stored), stored
