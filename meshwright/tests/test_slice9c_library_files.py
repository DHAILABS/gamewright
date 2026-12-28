"""Slice 9c section 4: a library entry carries the models and pictures its script uses."""

from __future__ import annotations

import hashlib
import json
import shutil
import sys
from pathlib import Path

from meshwright._image import import_image
from meshwright._library import add_to_library
from meshwright._model import import_model
from meshwright._runner import run_build

sys.path.insert(0, str(Path(__file__).resolve().parent))
import model_fixtures as fx  # noqa: E402
from test_image_textures import _make_wood_png  # noqa: E402

SCRIPT = """import meshwright as mw


def build(seed=0):
    wood = mw.material(mw.image("my_wood", size=0.8, kind="wood"))
    plinth = mw.box(0.4, 0.1, 0.4, material=wood, name="plinth").place("bottom", at=mw.ORIGIN)
    figure = mw.mesh("figure", size=0.5, name="figure").place("bottom", at=plinth.at("top"))
    return mw.asset("figure_on_plinth", plinth, figure, style="realistic")
"""


def _sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _work(tmp_path: Path) -> Path:
    work = tmp_path / "work"
    (work / "src").mkdir(parents=True)
    glb = work / "src" / "figure_src.glb"
    glb.write_bytes(fx.carved_figure_glb())
    import_model(glb, name="figure", source="test figure", to=work / "models")
    png = work / "src" / "wood.png"
    png.write_bytes(_make_wood_png(64, 64))
    import_image(png, name="my_wood", use="tile", size=0.8, source="test wood", to=work / "textures")
    # An unused model and picture: never copied.
    import_model(glb, name="unused_figure", source="not used", to=work / "models")
    import_image(png, name="unused_wood", use="tile", size=0.8, source="not used", to=work / "textures")
    (work / "figure_on_plinth.py").write_text(SCRIPT, encoding="utf-8")
    return work


def test_entry_carries_its_models_and_pictures_and_builds_without_the_originals(tmp_path: Path) -> None:
    work = _work(tmp_path)
    lib = tmp_path / "lib"
    res = add_to_library(
        script=work / "figure_on_plinth.py",
        name="figure_plinth",
        description="A carved figure on a wooden plinth.",
        tags=["figure"],
        library_dir=lib,
        timeout=120,
    )
    assert res["ok"] is True, res
    entry = lib / "figure_plinth"
    carried = sorted(str(Path(p).relative_to(entry)) for p in res["files"]["carried"])
    assert carried == ["models/figure.glb", "models/figure.json", "textures/my_wood.json", "textures/my_wood.png"]
    # Files match the originals by hash; nothing extra at the top of the entry, no model.glb anywhere.
    assert _sha(entry / "models" / "figure.glb") == _sha(work / "models" / "figure.glb")
    assert _sha(entry / "textures" / "my_wood.png") == _sha(work / "textures" / "my_wood.png")
    report = json.loads((entry / "report.json").read_text(encoding="utf-8"))
    assert report["models"][0]["sha256"] == _sha(entry / "models" / "figure.glb")
    assert report["images"][0]["sha256"] == _sha(entry / "textures" / "my_wood.png")
    assert sorted(p.name for p in entry.iterdir()) == ["asset.py", "entry.json", "models", "report.json", "sheet.png", "textures"]
    assert not list(entry.rglob("model.glb"))

    # The originals are gone: the entry still builds, by itself and from another script.
    shutil.rmtree(work)
    rep, _ = run_build(entry / "asset.py", out_dir=tmp_path / "out1", render="none", quality="draft", timeout=120)
    assert rep["ok"] is True, rep.get("errors")
    user = tmp_path / "user"
    user.mkdir()
    (user / "uses_it.py").write_text(
        "import meshwright as mw\n\n\ndef build(seed=0):\n    return mw.library().asset('figure_plinth').build(seed)\n",
        encoding="utf-8",
    )
    rep2, _ = run_build(user / "uses_it.py", out_dir=tmp_path / "out2", render="none", quality="draft", library_dir=lib, timeout=120)
    assert rep2["ok"] is True, rep2.get("errors")
    assert rep2["triangles"] == rep["triangles"]


def test_inline_script_finds_files_beside_the_working_folder_and_lib_mesh_stays_library(tmp_path: Path, monkeypatch) -> None:
    work = _work(tmp_path)
    monkeypatch.chdir(work)
    lib = tmp_path / "lib"
    res = add_to_library(script=SCRIPT, name="inline_fig", description="Inline.", tags=["x"], library_dir=lib, timeout=120)
    assert res["ok"] is True, res
    assert (lib / "inline_fig" / "models" / "figure.glb").is_file()
    assert (lib / "inline_fig" / "textures" / "my_wood.png").is_file()
    # A mesh used through Library.mesh keeps its library: file and copies nothing.
    shutil.copytree(Path(__file__).resolve().parent.parent / "library" / "shrine_roof", lib / "shrine_roof")
    (work / "roof_user.py").write_text(
        "import meshwright as mw\n\n\ndef build(seed=0):\n"
        "    roof = mw.library().mesh('shrine_roof', name='roof').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('roof_user', roof)\n",
        encoding="utf-8",
    )
    res2 = add_to_library(script=work / "roof_user.py", name="roof_user", description="Roof.", tags=["x"], library_dir=lib, timeout=120)
    assert res2["ok"] is True, res2
    rep = json.loads((lib / "roof_user" / "report.json").read_text(encoding="utf-8"))
    assert rep["models"][0]["file"] == "library:shrine_roof"
    assert "carried" not in res2["files"]
    assert not (lib / "roof_user" / "models").exists()
