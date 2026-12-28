"""Tests for the meshwright asset and part library (core, CLI, scripts, MCP, seed library)."""

from __future__ import annotations

import asyncio
import base64
import json
import os
import struct
import subprocess
import sys
from pathlib import Path

import pytest

from meshwright._library import (
    ENV_LIBRARY,
    Library,
    LibraryLookupError,
    add_to_library,
    get_entry,
    resolve_library_dir,
    search_library,
)
from meshwright._runner import run_build
from meshwright.mcp_server import (
    add_to_library as mcp_add_to_library,
    build as mcp_build,
    get_entry as mcp_get_entry,
    mcp,
    search_library as mcp_search_library,
    set_library_dir,
)

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"

EXPECTED_SEED_ASSETS = (
    "bookshelf",
    "signpost",
    "barrel",
    "cabinet",
    "gate",
    "table_square",
    "anvil_stump",
)
EXPECTED_SEED_PARTS = (
    "planked_top",
    "leg_frame",
    "banded_lathe",
    "hinged_lid",
)


def _run_cli(
    *args: str,
    cwd: Path | None = None,
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    run_env = os.environ.copy()
    run_env.pop(ENV_LIBRARY, None)
    if env is not None:
        run_env.update(env)
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=cwd or REPO_ROOT,
        env=run_env,
        capture_output=True,
        text=True,
        check=False,
    )


def _png_dimensions(png_bytes: bytes) -> tuple[int, int]:
    assert png_bytes.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", png_bytes[16:24])


def _write_clean_asset(path: Path, name: str = "crate", size: tuple[float, float, float] = (0.6, 0.5, 0.4)) -> Path:
    w, h, d = size
    path.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        f"    body = mw.box({w}, {h}, {d}, color='#8a6a45', name='body').place('bottom', at=mw.ORIGIN)\n"
        f"    return mw.asset({name!r}, body, budget=100)\n",
        encoding="utf-8",
    )
    return path


def _write_clean_part(path: Path) -> Path:
    path.write_text(
        "import meshwright as mw\n"
        "def make(width: float = 0.5, height: float = 0.2, color: str = '#7a5a3a') -> mw.Part:\n"
        '    """Simple wooden plinth block.\n\n'
        "    width: left-to-right width in metres (default 0.5).\n"
        "    height: vertical height in metres (default 0.2).\n"
        "    color: hex colour for the plinth (default '#7a5a3a').\n"
        '    """\n'
        "    return mw.box(width, height, width, color=color, name='plinth')\n",
        encoding="utf-8",
    )
    return path


def test_entry_layout_and_metadata_from_report_and_overwrite_refusal(tmp_path: Path) -> None:
    lib_dir = tmp_path / "lib"
    script = _write_clean_asset(tmp_path / "crate.py", name="crate", size=(0.8, 0.5, 0.4))

    res = add_to_library(
        script=script,
        name="wooden_crate",
        description="Plain wooden shipping crate made of a single solid timber block.",
        tags=["Storage", "Wood", "Crate", "wood"],
        kind="asset",
        source="unit test acceptance",
        library_dir=lib_dir,
    )
    assert res["ok"] is True, res

    entry_dir = lib_dir / "wooden_crate"
    assert (entry_dir / "entry.json").is_file()
    assert (entry_dir / "asset.py").is_file()
    assert (entry_dir / "report.json").is_file()
    assert (entry_dir / "sheet.png").is_file()

    meta = json.loads((entry_dir / "entry.json").read_text(encoding="utf-8"))
    report = json.loads((entry_dir / "report.json").read_text(encoding="utf-8"))

    # Metadata comes from report, caller supplies description/tags/source
    assert meta["name"] == "wooden_crate"
    assert meta["kind"] == "asset"
    assert meta["description"] == "Plain wooden shipping crate made of a single solid timber block."
    assert meta["tags"] == ["storage", "wood", "crate"]
    assert meta["source"] == "unit test acceptance"
    assert meta["size_m"] == report["size_m"] == {"width": 0.8, "height": 0.5, "depth": 0.4}
    assert meta["triangles"] == report["triangles"] == 12
    assert meta["parts"] == ["body"]
    assert meta["joints"] == []
    assert meta["sockets"] == []
    assert meta["palette"] == ["#8a6a45"]
    assert len(meta["added"]) == 10  # YYYY-MM-DD
    assert _png_dimensions((entry_dir / "sheet.png").read_bytes()) == (1536, 1024)

    # Refuses to overwrite without replace=True
    dup = add_to_library(
        script=script,
        name="wooden_crate",
        description="Attempted overwrite.",
        tags=["wood"],
        library_dir=lib_dir,
    )
    assert dup["ok"] is False
    assert dup["code"] == "already_exists"
    assert "replace=True" in dup["message"]

    # Refuses replace=True if the replacement build is unclean, leaving original intact
    bad_script = tmp_path / "floating.py"
    bad_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    return mw.asset('crate', mw.box(0.5, 0.5, 0.5, color='#8a6a45', name='body').move(up=1.0))\n",
        encoding="utf-8",
    )
    bad_replace = add_to_library(
        script=bad_script,
        name="wooden_crate",
        description="Unclean replacement.",
        tags=["wood"],
        replace=True,
        library_dir=lib_dir,
    )
    assert bad_replace["ok"] is False
    assert bad_replace["code"] == "unclean_build"
    assert any(w["code"] == "not_grounded" for w in bad_replace["warnings"])
    assert json.loads((entry_dir / "entry.json").read_text(encoding="utf-8"))["description"] == (
        "Plain wooden shipping crate made of a single solid timber block."
    )

    # Succeeds with replace=True when clean
    updated_script = _write_clean_asset(tmp_path / "crate2.py", name="crate", size=(1.0, 0.6, 0.5))
    rep = add_to_library(
        script=updated_script,
        name="wooden_crate",
        description="Larger wooden shipping crate.",
        tags=["storage", "wood"],
        replace=True,
        library_dir=lib_dir,
    )
    assert rep["ok"] is True
    assert json.loads((entry_dir / "entry.json").read_text(encoding="utf-8"))["size_m"] == {
        "width": 1.0,
        "height": 0.6,
        "depth": 0.5,
    }


def test_add_to_library_refuses_unclean_builds_errors_and_warnings(tmp_path: Path) -> None:
    lib_dir = tmp_path / "lib"

    # 1. Warning (floating parts) -> refused with report warnings, no folder written
    warn_script = tmp_path / "warn.py"
    warn_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    a = mw.box(0.3, 0.3, 0.3, color='#8a6a45', name='a').place('bottom', at=mw.ORIGIN)\n"
        "    b = mw.box(0.2, 0.2, 0.2, color='#8a6a45', name='b').place('bottom', at=mw.Point(0, 0.8, 0))\n"
        "    return mw.asset('warn_asset', a, b)\n",
        encoding="utf-8",
    )
    res_warn = add_to_library(
        script=warn_script,
        name="bad_warn",
        description="Has floating parts.",
        tags=["test"],
        library_dir=lib_dir,
    )
    assert res_warn["ok"] is False
    assert res_warn["code"] == "unclean_build"
    assert any(w["code"] == "floating_parts" for w in res_warn["warnings"])
    assert not (lib_dir / "bad_warn").exists()

    # 2. Error (over budget) -> refused with report errors, no folder written
    err_script = tmp_path / "err.py"
    err_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    a = mw.box(0.3, 0.3, 0.3, color='#8a6a45', name='a').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('err_asset', a, budget=4)\n",
        encoding="utf-8",
    )
    res_err = add_to_library(
        script=err_script,
        name="bad_err",
        description="Exceeds budget.",
        tags=["test"],
        library_dir=lib_dir,
    )
    assert res_err["ok"] is False
    assert res_err["code"] == "unclean_build"
    assert any(e["code"] == "over_budget" for e in res_err["errors"])
    assert not (lib_dir / "bad_err").exists()

    # 3. Part without make() -> refused with no_make error
    bad_part = tmp_path / "no_make.py"
    bad_part.write_text("import meshwright as mw\nx = 1\n", encoding="utf-8")
    res_part = add_to_library(
        script=bad_part,
        name="bad_part",
        description="Missing make().",
        tags=["part"],
        kind="part",
        library_dir=lib_dir,
    )
    assert res_part["ok"] is False
    assert any(e["code"] == "no_make" for e in res_part["errors"])
    assert not (lib_dir / "bad_part").exists()


def test_search_ranking_filters_part_signature_and_determinism(tmp_path: Path) -> None:
    lib_dir = tmp_path / "lib"

    # Entry A: 'lantern' only in description
    a_script = _write_clean_asset(tmp_path / "a.py", name="post_a", size=(0.3, 1.8, 0.3))
    assert add_to_library(
        a_script,
        name="alpha_post",
        description="Tall stone post with space for a lantern on top.",
        tags=["stone", "outdoor"],
        library_dir=lib_dir,
    )["ok"]

    # Entry B: 'lantern' in tags (beats description-only)
    b_script = _write_clean_asset(tmp_path / "b.py", name="bracket_b", size=(0.4, 0.5, 0.4))
    assert add_to_library(
        b_script,
        name="iron_bracket",
        description="Forged metal wall mount.",
        tags=["iron", "lantern", "outdoor"],
        library_dir=lib_dir,
    )["ok"]

    # Entry C: 'lantern' in name + tags (highest score)
    c_script = _write_clean_asset(tmp_path / "c.py", name="lantern_c", size=(0.25, 0.4, 0.25))
    assert add_to_library(
        c_script,
        name="iron_lantern",
        description="Hanging forged lamp.",
        tags=["iron", "lantern"],
        library_dir=lib_dir,
    )["ok"]

    # Entry D: part entry
    d_script = _write_clean_part(tmp_path / "plinth_part.py")
    assert add_to_library(
        d_script,
        name="wood_plinth",
        description="Reusable wooden plinth block for outdoor props.",
        tags=["wood", "outdoor", "part"],
        kind="part",
        library_dir=lib_dir,
    )["ok"]

    # Ranking: name+tag > tag > description
    r1 = search_library("lantern", library_dir=lib_dir)
    assert r1["ok"] is True
    assert [h["name"] for h in r1["results"]] == ["iron_lantern", "iron_bracket", "alpha_post"]

    # Multi-word query: matching 2 words ranks above matching 1 word
    r2 = search_library("iron outdoor", library_dir=lib_dir)
    assert r2["results"][0]["name"] == "iron_bracket"

    # Determinism across repeated runs
    assert search_library("lantern", library_dir=lib_dir) == r1
    r_empty = search_library("", library_dir=lib_dir)
    assert [h["name"] for h in r_empty["results"]] == [
        "alpha_post",
        "iron_bracket",
        "iron_lantern",
        "wood_plinth",
    ]

    # Filter by kind='part' includes make signature and docstring, no images
    r_part = search_library("", kind="part", library_dir=lib_dir)
    assert len(r_part["results"]) == 1
    hit = r_part["results"][0]
    assert hit["name"] == "wood_plinth"
    assert hit["kind"] == "part"
    assert "make(" in hit["signature"]
    assert "width: float=0.5" in hit["signature"]
    assert "Simple wooden plinth block." in hit["docstring"]
    assert "sheet" not in hit and "image" not in hit

    # Filter by tags (all must match)
    r_tags = search_library("", tags=["iron", "outdoor"], library_dir=lib_dir)
    assert [h["name"] for h in r_tags["results"]] == ["iron_bracket"]

    # Filter by size: both separate min_size/max_size dicts and [lo, hi] range syntax
    r_sz1 = search_library("", min_size={"height": 0.45}, max_size={"height": 1.0}, library_dir=lib_dir)
    assert [h["name"] for h in r_sz1["results"]] == ["iron_bracket"]
    r_sz2 = search_library("", min_size={"height": [0.35, 0.55]}, library_dir=lib_dir)
    assert [h["name"] for h in r_sz2["results"]] == ["iron_bracket", "iron_lantern"]

    # Filter by max_triangles and limit
    r_tri = search_library("", max_triangles=12, limit=2, library_dir=lib_dir)
    assert len(r_tri["results"]) == 2
    assert r_tri["total_matches"] == 4


def test_script_uses_lib_part_and_lib_asset_and_reports_library_field(tmp_path: Path) -> None:
    # Build a potting stand using lib.part('planked_top'), lib.part('leg_frame'), and lib.asset('table_square')
    script = tmp_path / "potting_stand.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    lib = mw.library()\n"
        "    planked_top = lib.part('planked_top')\n"
        "    leg_frame = lib.part('leg_frame')\n"
        "    ref_table = lib.asset('table_square')\n"
        "    width, depth, height, top_t = 0.90, 0.50, 0.80, 0.045\n"
        "    frame = leg_frame(\n"
        "        width=width, depth=depth, height=height - top_t,\n"
        "        leg_color=ref_table.LEG_COLOR, rail_color=ref_table.RAIL_COLOR,\n"
        "    )\n"
        "    top = planked_top(\n"
        "        width=width, depth=depth, thickness=top_t, boards=3,\n"
        "        shades=ref_table.BOARD_SHADES, seed=seed,\n"
        "    ).place('bottom', at=frame.at('top'))\n"
        "    return mw.asset('potting_stand', frame, top, budget=250)\n",
        encoding="utf-8",
    )

    out_a = tmp_path / "out_a"
    out_b = tmp_path / "out_b"
    r1, _ = run_build(script, seed=3, out_dir=out_a, render="none", library_dir=SEED_LIBRARY)
    r2, _ = run_build(script, seed=3, out_dir=out_b, render="none", library_dir=SEED_LIBRARY)

    assert r1["ok"] is True, r1
    assert r1["errors"] == []
    assert r1["warnings"] == []
    assert r1["library"] == [
        {"name": "planked_top", "kind": "part"},
        {"name": "leg_frame", "kind": "part"},
        {"name": "table_square", "kind": "asset"},
    ]
    assert (out_a / "potting_stand.glb").read_bytes() == (out_b / "potting_stand.glb").read_bytes()


def test_lib_asset_with_local_palette_works_from_unrelated_directory(tmp_path: Path) -> None:
    # Importing anvil_stump from a script outside the library folder must still find anvil_stump/palette.json
    caller = tmp_path / "use_anvil.py"
    caller.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    mod = mw.library().asset('anvil_stump')\n"
        "    return mod.build(seed=seed)\n",
        encoding="utf-8",
    )
    report, _ = run_build(caller, seed=0, out_dir=tmp_path / "out", render="none", library_dir=SEED_LIBRARY)
    assert report["ok"] is True, report
    assert report["warnings"] == []
    assert report["library"] == [{"name": "anvil_stump", "kind": "asset"}]


def test_unknown_names_and_wrong_kind_raise_with_nearest_names() -> None:
    lib = Library(SEED_LIBRARY)

    with pytest.raises(LibraryLookupError) as exc_part:
        lib.part("planked_tp")
    assert "planked_top" in str(exc_part.value)

    with pytest.raises(LibraryLookupError) as exc_asset:
        lib.asset("table_sqare")
    assert "table_square" in str(exc_asset.value)

    # Wrong kind suggests the right method
    with pytest.raises(LibraryLookupError) as exc_wrong_kind:
        lib.part("table_square")
    assert "lib.asset('table_square')" in str(exc_wrong_kind.value)

    with pytest.raises(LibraryLookupError) as exc_wrong_kind2:
        lib.asset("planked_top")
    assert "lib.part('planked_top')" in str(exc_wrong_kind2.value)

    # get_entry with unknown name suggests nearest
    missing = get_entry("barel", library_dir=SEED_LIBRARY)
    assert missing["ok"] is False
    assert "barrel" in missing["message"]


def test_library_discovery_flag_env_default_and_no_library(tmp_path: Path) -> None:
    # 1. Empty workspace with no ./library, no env, no flag -> None + helpful message
    empty_cwd = tmp_path / "empty_ws"
    empty_cwd.mkdir()
    assert resolve_library_dir(None, cwd=empty_cwd, env={}) is None

    proc_none = _run_cli("library", "search", cwd=empty_cwd)
    assert proc_none.returncode == 1
    out_none = json.loads(proc_none.stdout)
    assert out_none["ok"] is False
    assert "No meshwright library found" in out_none["message"]
    assert "MESHWRIGHT_LIBRARY" in out_none["message"]

    # 2. Default ./library folder when it exists under cwd
    default_lib = empty_cwd / "library"
    script = _write_clean_asset(tmp_path / "default_crate.py", name="default_crate")
    assert add_to_library(script, "default_crate", "Default folder crate.", ["wood"], library_dir=default_lib)["ok"]
    assert resolve_library_dir(None, cwd=empty_cwd, env={}) == default_lib.resolve()

    proc_default = _run_cli("library", "search", "default", cwd=empty_cwd)
    assert proc_default.returncode == 0
    assert [h["name"] for h in json.loads(proc_default.stdout)["results"]] == ["default_crate"]

    # 3. Environment variable MESHWRIGHT_LIBRARY overrides ./library
    env_lib = tmp_path / "env_lib"
    env_script = _write_clean_asset(tmp_path / "env_crate.py", name="env_crate")
    assert add_to_library(env_script, "env_crate", "Env library crate.", ["wood"], library_dir=env_lib)["ok"]
    assert resolve_library_dir(None, cwd=empty_cwd, env={ENV_LIBRARY: str(env_lib)}) == env_lib.resolve()

    proc_env = _run_cli("library", "search", cwd=empty_cwd, env={ENV_LIBRARY: str(env_lib)})
    assert proc_env.returncode == 0
    assert [h["name"] for h in json.loads(proc_env.stdout)["results"]] == ["env_crate"]

    # 4. --library DIR flag overrides both MESHWRIGHT_LIBRARY and ./library
    flag_lib = tmp_path / "flag_lib"
    flag_script = _write_clean_asset(tmp_path / "flag_crate.py", name="flag_crate")
    assert add_to_library(flag_script, "flag_crate", "Flag library crate.", ["wood"], library_dir=flag_lib)["ok"]
    assert resolve_library_dir(flag_lib, cwd=empty_cwd, env={ENV_LIBRARY: str(env_lib)}) == flag_lib.resolve()

    proc_flag = _run_cli(
        "library", "search", "--library", str(flag_lib), cwd=empty_cwd, env={ENV_LIBRARY: str(env_lib)}
    )
    assert proc_flag.returncode == 0
    assert [h["name"] for h in json.loads(proc_flag.stdout)["results"]] == ["flag_crate"]

    # Also works via `meshwright build --library`
    user_script = tmp_path / "use_flag_lib.py"
    user_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    return mw.library().asset('flag_crate').build(seed=seed)\n",
        encoding="utf-8",
    )
    proc_build = _run_cli(
        "build",
        str(user_script),
        "--out",
        str(tmp_path / "build_out"),
        "--render",
        "none",
        "--library",
        str(flag_lib),
        cwd=empty_cwd,
        env={ENV_LIBRARY: str(env_lib)},
    )
    assert proc_build.returncode == 0, proc_build.stderr + proc_build.stdout
    rep = json.loads(proc_build.stdout)
    assert rep["library"] == [{"name": "flag_crate", "kind": "asset"}]


def test_cli_library_add_show_search(tmp_path: Path) -> None:
    lib_dir = tmp_path / "cli_lib"
    script = _write_clean_part(tmp_path / "plinth.py")

    p_add = _run_cli(
        "library",
        "add",
        str(script),
        "--name",
        "stone_plinth",
        "--description",
        "Square plinth base block.",
        "--tags",
        "stone,base,part",
        "--kind",
        "part",
        "--source",
        "cli test",
        "--library",
        str(lib_dir),
    )
    assert p_add.returncode == 0, p_add.stderr + p_add.stdout
    added = json.loads(p_add.stdout)
    assert added["ok"] is True
    assert added["entry"]["kind"] == "part"

    p_search = _run_cli("library", "search", "plinth", "--kind", "part", "--library", str(lib_dir))
    assert p_search.returncode == 0
    hits = json.loads(p_search.stdout)["results"]
    assert len(hits) == 1 and hits[0]["name"] == "stone_plinth"
    assert "make(" in hits[0]["signature"]

    p_show = _run_cli("library", "show", "stone_plinth", "--library", str(lib_dir))
    assert p_show.returncode == 0
    shown = json.loads(p_show.stdout)
    assert shown["ok"] is True
    assert shown["metadata"]["name"] == "stone_plinth"
    assert "def make(" in shown["script"]
    assert Path(shown["files"]["sheet"]).is_file()


def test_mcp_library_tools_end_to_end(tmp_path: Path) -> None:
    lib_dir = tmp_path / "mcp_lib"
    script = _write_clean_asset(tmp_path / "display_cube.py", name="display_cube", size=(0.5, 0.5, 0.5))

    prev = None
    try:
        set_library_dir(lib_dir)

        # 1. add_to_library via MCP
        add_text = mcp_add_to_library(
            script=str(script),
            name="display_cube",
            description="Half-metre wooden display cube.",
            tags=["display", "wood"],
            kind="asset",
            source="mcp test",
        )
        add_res = json.loads(add_text)
        assert add_res["ok"] is True

        # 2. search_library via MCP (no images)
        search_text = mcp_search_library(query="display cube", kind="asset")
        search_res = json.loads(search_text)
        assert search_res["ok"] is True
        assert [h["name"] for h in search_res["results"]] == ["display_cube"]

        # 3. get_entry via MCP returns metadata JSON, script text, and sheet PNG
        blocks = mcp_get_entry("display_cube")
        assert len(blocks) == 3
        assert blocks[0].type == "text"
        assert json.loads(blocks[0].text)["name"] == "display_cube"
        assert blocks[1].type == "text"
        assert "def build(" in blocks[1].text
        assert blocks[2].type == "image"
        assert blocks[2].mime_type == "image/png"
        assert _png_dimensions(base64.b64decode(blocks[2].data)) == (1536, 1024)

        # 4. Also dispatch through MCPServer.call_tool
        async def _dispatch() -> None:
            s_res = await mcp.call_tool("search_library", {"query": "display"})
            assert json.loads(s_res.content[0].text)["results"][0]["name"] == "display_cube"

            g_res = await mcp.call_tool("get_entry", {"name": "display_cube"})
            assert len(g_res.content) == 3
            assert g_res.content[2].type == "image"

        asyncio.run(_dispatch())

        # 5. build() uses the MCP server's configured library
        consumer = tmp_path / "use_cube.py"
        consumer.write_text(
            "import meshwright as mw\n"
            "def build(seed: int = 0):\n"
            "    return mw.library().asset('display_cube').build(seed=seed)\n",
            encoding="utf-8",
        )
        b_blocks = mcp_build(script=str(consumer), out_dir=str(tmp_path / "mcp_out"), render="none")
        b_report = json.loads(b_blocks[0].text)
        assert b_report["ok"] is True
        assert b_report["library"] == [{"name": "display_cube", "kind": "asset"}]
    finally:
        set_library_dir(prev)


@pytest.mark.parametrize("name", EXPECTED_SEED_ASSETS)
def test_every_seed_asset_builds_clean(tmp_path: Path, name: str) -> None:
    entry_dir = SEED_LIBRARY / name
    assert (entry_dir / "entry.json").is_file()
    assert (entry_dir / "asset.py").is_file()
    assert (entry_dir / "report.json").is_file()
    assert (entry_dir / "sheet.png").is_file()

    meta = json.loads((entry_dir / "entry.json").read_text(encoding="utf-8"))
    assert meta["name"] == name
    assert meta["kind"] == "asset"

    report, _ = run_build(
        entry_dir / "asset.py",
        seed=0,
        out_dir=tmp_path / name,
        render="sheet",
        library_dir=SEED_LIBRARY,
    )
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert report["warnings"] == []
    assert report["triangles"] == meta["triangles"]
    assert report["size_m"] == meta["size_m"]


@pytest.mark.parametrize("name", EXPECTED_SEED_PARTS)
def test_every_seed_part_builds_clean(tmp_path: Path, name: str) -> None:
    entry_dir = SEED_LIBRARY / name
    assert (entry_dir / "entry.json").is_file()
    assert (entry_dir / "asset.py").is_file()
    assert (entry_dir / "report.json").is_file()
    assert (entry_dir / "sheet.png").is_file()

    meta = json.loads((entry_dir / "entry.json").read_text(encoding="utf-8"))
    assert meta["name"] == name
    assert meta["kind"] == "part"

    report, _ = run_build(
        entry_dir / "asset.py",
        seed=0,
        out_dir=tmp_path / name,
        render="sheet",
        library_dir=SEED_LIBRARY,
        entry_kind="part",
        part_name=name,
    )
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert report["warnings"] == []
    assert report["triangles"] == meta["triangles"]
    assert report["size_m"] == meta["size_m"]


def test_hinged_lid_rounded_variant_builds_clean(tmp_path: Path) -> None:
    script = tmp_path / "vaulted_hood.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    make_lid = mw.library().part('hinged_lid')\n"
        "    hood = make_lid(width=0.72, depth=0.44, thickness=0.04, rounded=True, arch_height=0.09, hinge_edge='back')\n"
        "    return mw.asset('vaulted_hood', hood, budget=200)\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet", library_dir=SEED_LIBRARY)
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert report["warnings"] == []
    assert report["library"] == [{"name": "hinged_lid", "kind": "part"}]
