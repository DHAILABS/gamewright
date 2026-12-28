"""Render the catalogue's pictures and measurements (slice 27).

For every built-in look in `looks/*.json` this renders the looks-lab probe and the loot chest
(`examples/loot_chest.py`) in that look, writes `looks/pictures/<name>_probe.png` and
`<name>_chest.png`, stores the probe's `look_measured` and the picture paths in the entry, and
copies the entries and pictures to the shipped `python/meshwright/_looks_data/`. It also writes
two overview sheets of the whole catalogue (`catalogue_probe.png`, `catalogue_chest.png`).

Run after changing a look's dials:  uv run python tools/make_look_pictures.py
Changing a built-in look's dials is a "Breaks" entry in docs/CHANGES.md.
"""

from __future__ import annotations

import json
import shutil
import tempfile
from pathlib import Path

import meshwright as mw

ROOT = Path(__file__).resolve().parent.parent
LOOKS = ROOT / "looks"
SHIPPED = ROOT / "python" / "meshwright" / "_looks_data"
CHEST = ROOT / "examples" / "loot_chest.py"
ORDER = ("flat", "toon", "painted", "realistic")


def _lab_spec(entry: dict) -> dict:
    return {"label": entry["name"], "preset": entry["preset"], **entry["dials"]}


def main() -> None:
    pics = LOOKS / "pictures"
    pics.mkdir(exist_ok=True)
    entries = {p.stem: json.loads(p.read_text(encoding="utf-8")) for p in sorted(LOOKS.glob("*.json"))}
    names = sorted(entries, key=lambda n: (ORDER.index(n) if n in ORDER else len(ORDER), n))
    with tempfile.TemporaryDirectory() as tmp:
        t = Path(tmp)
        for name in names:
            entry = entries[name]
            spec = _lab_spec(entry)
            probe = mw.look_lab(looks=[spec], out_dir=t / f"{name}_probe")
            chest = mw.look_lab(looks=[spec], subject=CHEST, out_dir=t / f"{name}_chest")
            shutil.copyfile(probe["files"]["png"], pics / f"{name}_probe.png")
            shutil.copyfile(chest["files"]["png"], pics / f"{name}_chest.png")
            entry["look_measured"] = probe["cells"][0]["look_measured"]
            entry["pictures"] = {
                "probe": f"pictures/{name}_probe.png",
                "chest": f"pictures/{name}_chest.png",
            }
            text = json.dumps(entry, indent=2) + "\n"
            (LOOKS / f"{name}.json").write_text(text, encoding="utf-8")
            print(f"{name}: {entry['look_measured']}")
        specs = [_lab_spec(entries[n]) for n in names]
        sheet_p = mw.look_lab(looks=specs, out_dir=t / "all_probe")
        sheet_c = mw.look_lab(looks=specs, subject=CHEST, out_dir=t / "all_chest")
        shutil.copyfile(sheet_p["files"]["png"], pics / "catalogue_probe.png")
        shutil.copyfile(sheet_c["files"]["png"], pics / "catalogue_chest.png")

    # Ship the same entries and pictures inside the package
    (SHIPPED / "pictures").mkdir(parents=True, exist_ok=True)
    for name in names:
        shutil.copyfile(LOOKS / f"{name}.json", SHIPPED / f"{name}.json")
        for kind in ("probe", "chest"):
            shutil.copyfile(pics / f"{name}_{kind}.png", SHIPPED / "pictures" / f"{name}_{kind}.png")


if __name__ == "__main__":
    main()
