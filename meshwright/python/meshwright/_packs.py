"""Slice 36: the guide cut by purpose and style ("packs").

A person on the website, or an agent asked "what are you making, and in what style?", already knows
the answer; a pack is the guide cut to it. Two choices make a pack: the **purpose** (what is made)
and the **style**. Packs name chapters and `<!-- section: name -->` sections of the guide's sources
(`python/meshwright/guide/`), never their text, so chapters can change under them.

- `pack_text(purpose, style, hosted=False)`: the served pack (also `guide_text(pack=, style=)` and
  MCP `guide(pack=, style=)`): a short header; the core's loop; the compact reference of the calls
  the pack uses (`_reference`, in place of the core's list of calls); the core's conventions; the
  pack's own list of chapters (in place of the table); the pack's chapters and sections; the worked
  example's script in full; and a checklist of the checks that most often fire for it.
- `guide_packs()`: the index the website builds its radio buttons from (`meshwright guide --packs`).

Every purpose in every style is at most `WORD_LIMIT` words (tests/test_slice36_packs.py).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

from meshwright import _guides as g
from meshwright import _reference, _steer

WORD_LIMIT = 7000  # slice 39 (was 9000)
CORE_LIMIT = 2200  # slice 39: the core served alone

# A chapter in a pack: `None` takes the whole chapter, a tuple takes its intro and those sections.
Chapters = tuple[tuple[str, tuple[str, ...] | None], ...]


@dataclass(frozen=True)
class Purpose:
    id: str
    label: str  # a radio button
    question: str  # what a person picks
    covers: str
    leaves_out: str
    chapters: Chapters
    example: str  # a script in examples/
    checks: tuple[str, ...]  # codes that most often fire, first the most common
    # A different example where the default one is not clean in a style.
    example_for_style: dict[str, str] = field(default_factory=dict)
    # Slice 39: the purpose's chapters in a style that needs fewer (a toon showcase takes no layers).
    chapters_for_style: dict[str, Chapters] = field(default_factory=dict)
    # Slice 39c: `chapter/section`s a style brings that this purpose leaves out (one call away).
    skips: tuple[str, ...] = ()

    def example_for(self, style: str | None) -> str:
        return self.example_for_style.get(style or "", self.example)

    def chapters_for(self, style: str | None) -> Chapters:
        return self.chapters_for_style.get(style or "", self.chapters)


@dataclass(frozen=True)
class Style:
    id: str
    label: str
    question: str
    chapters: Chapters
    checks: tuple[str, ...]


_SHAPES_BASICS = ("primitives", "mirroring", "palettes", "seating", "grouping")

PURPOSES: tuple[Purpose, ...] = (
    Purpose(
        id="prop",
        label="Game prop",
        question="A prop for my game: furniture, a container, a tool, a weapon, a sign",
        covers="shapes and placement, box modelling, moving parts and sockets, curved parts, glass and "
        "liquids (bottles, lamps, potions), and a game engine's collision, LOD and instancing",
        leaves_out="dents and lattices, cuts and lettering, creatures and rigs, buildings and terrain, stone "
        "and scatter, soft goods, pictures, imported models and the library",
        chapters=(
            ("shapes", _SHAPES_BASICS + ("wear", "editing")),
            ("joints", ("joints", "sockets", "pitfalls")),
            ("curves", None),
            ("glass", ("optical",)),  # slice 39c: bottles, lamps and potions are props
            ("export", ("game",)),
        ),
        example="library/table_square/asset.py",
        example_for_style={"toon": "gate.py"},
        checks=("floating_parts", "not_grounded", "hinge_off_part", "coplanar_overlap", "sweep_pinch",
                "faceted_curve", "over_budget", "collision_missing"),
    ),
    Purpose(
        id="character",
        label="Animated creature",
        question="A creature or character that moves: an animal, a monster, a person",
        covers="standard rigs and ready-made clips, bones, skinned lofts, poses and walk cycles, fur and "
        "feathers, blended organic bodies, and sockets for held items",
        leaves_out="box modelling, curves, game-engine export and morph targets, "
        "buildings, terrain, stone, scatter, soft goods, glass, pictures and the library",
        chapters=(
            ("shapes", ("primitives", "seating", "grouping")),
            ("joints", ("sockets",)),
            ("creatures", None),
            # Slice 39c: the four-legged landmarks' table is one call away (`rigs/landmarks`), to stay in budget.
            ("rigs", ("fit", "bind", "clips", "checks")),
            ("organic", None),
        ),
        example="rig_troll.py",
        example_for_style={"toon": "rig_wolf.py"},
        skips=("realistic/layers",),
        checks=("skin_unweighted", "skin_stretches", "limb_through_body", "foot_slides", "clip_below_ground",
                "clip_foot_slide", "clip_loop", "floating_when_moved", "not_grounded"),
    ),
    Purpose(
        id="level",
        label="Level piece",
        question="A building, a kit piece, a terrain tile or a large set for a level",
        covers="walls, openings, roofs, block courses, tiling and forms, kit pieces, large sets and "
        "rooms, terrain tiles, scatter, and game-engine export",
        leaves_out="moving parts, curves, box modelling, creatures, organic forms, sculpted rocks, moss and snow cover, soft "
        "goods, glass, pictures and the library",
        chapters=(
            ("shapes", _SHAPES_BASICS),
            # Slice 39c: broken blocks and the splat rules' table are one call away, to stay in budget.
            ("buildings", ("walls", "courses", "forms", "large", "rooms")),
            ("scatter", None),
            ("terrain", ("tiles", "splat", "cliffs")),
            ("export", ("game",)),
        ),
        example="cliff_path.py",
        skips=("realistic/layers",),  # slice 39c: one call away, to stay in budget
        checks=("tile_seam", "not_grounded", "sunk_too_deep", "floating_parts", "coplanar_overlap",
                "hidden_parts", "scatter_short", "texel_density", "over_budget"),
    ),
    Purpose(
        id="nature",
        label="Nature piece",
        question="Rocks, logs, plants or ground cover",
        covers="sculpted rocks and stone, displacement, moss, lichen, snow and soil cover, splitting, "
        "far forms, scatter, ground to stand them on (terrain patches and splat layers), and blended "
        "organic forms",
        leaves_out="moving parts, curves, box modelling, buildings, cliffs, creatures and rigs, "
        "soft goods, glass, pictures and the library",
        chapters=(
            ("shapes", _SHAPES_BASICS),
            ("stone", None),
            ("scatter", None),
            ("terrain", ("tiles", "splat", "rules")),  # slice 39c: "a pine forest on a little hill"
            ("organic", None),
        ),
        example="boulder.py",
        skips=("realistic/layers",),  # slice 39c: moss and stains are `cover` and `stain` (stone)
        checks=("floating_parts", "sunk_too_deep", "far_outline", "far_colour", "split_tiny",
                "scatter_short", "scatter_floating", "uv_stretch"),
    ),
    Purpose(
        id="showcase",
        label="Showcase piece",
        question="A hero piece seen close: a render, a portfolio piece, a product shot",
        covers="shapes, curved parts, materials and layers, glass and liquids, and pictures and decals",
        # Slice 39c round 2: say where a scene of terrain, rocks and trees goes.
        leaves_out="box modelling, moving parts, creatures and rigs, buildings, terrain, stone, scatter "
        "(a scene of terrain, rocks and trees: the nature pack), soft goods, look dials, game-engine export and the library",
        chapters=(
            ("shapes", _SHAPES_BASICS),
            ("curves", None),
            ("realistic", ("layers", "bases")),
            ("glass", ("optical", "lacquer", "checks")),  # slice 39c: glass/export is one call away, to stay in budget
            ("pictures", None),
        ),
        example="toy_robot.py",
        example_for_style={"flat": "teapot.py", "toon": "teapot.py", "neutral": "teapot.py"},
        chapters_for_style={
            sid: (
                ("shapes", _SHAPES_BASICS),
                ("curves", None),
                ("realistic", ("layers",)),
                ("glass", ("optical", "lacquer", "checks")),
                ("pictures", None),
            )
            for sid in ("flat", "toon", "neutral")
        },
        checks=("glass_thin", "transparent_inside", "metal_tint", "decal_off_surface", "cutout_fringe",
                "hidden_parts", "floating_parts"),
    ),
)

STYLES: tuple[Style, ...] = (
    Style(
        id="flat",
        label="Flat colours",
        question="Plain flat colours, low-poly",
        chapters=(("looks", ("shape",)),),
        checks=("off_palette", "faceted_curve"),
    ),
    Style(
        id="toon",
        label="Toon",
        question="Cartoon: cel shading and outlines",
        chapters=(("toon", None), ("looks", ())),
        checks=("outline_gap", "toon_banding", "outline_budget", "glow_unlit"),
    ),
    Style(
        id="painted",
        label="Hand-painted",
        question="Hand-painted textures, chunky and stylised",
        chapters=(("painted", None), ("looks", ())),
        checks=("painted_flat", "painted_value", "atlas_seam"),
    ),
    Style(
        id="realistic",
        label="Realistic",
        question="Realistic PBR materials",
        chapters=(("realistic", ("layers", "styles", "real")), ("looks", ())),
        checks=("uv_stretch", "metal_tint", "texel_density", "texture_budget"),
    ),
    Style(
        id="neutral",
        label="Engine shaded",
        question="Plain material slots: my game engine does the look",
        chapters=(("export", ("neutral",)),),
        checks=("off_palette",),
    ),
)

PURPOSE_IDS = tuple(p.id for p in PURPOSES)
STYLE_IDS = tuple(s.id for s in STYLES)

# Slice 31: a model to print. Kept beside the five game purposes (which the website's radio buttons,
# the skill and the MCP prompts list) rather than among them; `guide(pack="print")` serves it and
# `guide(pack="print", for_chat=True)` (`meshwright._chat`) its form for chat apps.
PRINT_PURPOSE = Purpose(
    id="print",
    label="Printed model",
    question="A model to 3D print: a gift, a holder, a figure, a part at real size",
    covers="shapes and placement, curved parts, sizes in millimetres, joining parts into one solid, "
    "holes and lettering, print processes and the print checks",
    leaves_out="moving parts, creatures and rigs, buildings, terrain, stone, scatter, soft goods, "
    "materials and looks, game-engine export and the library",
    chapters=(
        ("shapes", _SHAPES_BASICS + ("cuts",)),
        ("curves", None),
        ("printing", None),
    ),
    example="print_coat_hook.py",
    checks=("print_floating", "print_thin_wall", "print_small_detail", "floating_parts", "not_grounded",
            "print_trapped_volume", "print_overhang", "sunk_too_deep"),
)
EXTRA_PURPOSES: tuple[Purpose, ...] = (PRINT_PURPOSE,)
ALL_PURPOSES: tuple[Purpose, ...] = PURPOSES + EXTRA_PURPOSES
ALL_PURPOSE_IDS = tuple(p.id for p in ALL_PURPOSES)


def purpose(pid: str) -> Purpose:
    key = pid.strip().lower()
    for p in ALL_PURPOSES:
        if p.id == key:
            return p
    raise KeyError(pid)


def style(sid: str) -> Style:
    key = sid.strip().lower()
    for s in STYLES:
        if s.id == key:
            return s
    raise KeyError(sid)


def merged_chapters(p: Purpose, s: Style | None) -> list[tuple[str, tuple[str, ...] | None]]:
    """The pack's chapters in the guide's order, the purpose's and the style's merged."""
    want: dict[str, set[str] | None] = {}
    for name, secs in p.chapters_for(s.id if s else None) + (s.chapters if s else ()):
        if name in want and want[name] is None:
            continue
        if secs is None:
            want[name] = None
        else:
            want.setdefault(name, set()).update(secs)  # type: ignore[union-attr]
    out = []
    for name in g.CHAPTERS:
        if name in want:
            secs = want[name]
            if secs is None:
                out.append((name, None))
            else:
                order = [k for k in g.sections(name) if k in secs and f"{name}/{k}" not in p.skips]
                out.append((name, tuple(order)))
    return out


def chapter_label(name: str, secs: tuple[str, ...] | None) -> str:
    if secs is None:
        return name
    if not secs:  # slice 39c: the chapter's opening alone (was an empty name)
        return f"{name} (opening)"
    return ", ".join(f"{name}/{k}" for k in secs)


def _chapter_text(name: str, secs: tuple[str, ...] | None) -> str:
    if secs is None:
        return g.body(name)
    parts = g.sections(name)
    missing = [k for k in secs if k not in parts]
    if missing:
        raise KeyError(f"chapter {name!r} has no section {missing}")
    intro = parts[g.INTRO].rstrip("\n") + "\n"
    rest = [k for k in parts if k != g.INTRO and k not in secs]
    note = ""
    if rest:
        taken = (
            f"the sections {', '.join(f'`{k}`' for k in secs)} of this chapter"
            if secs
            else "only this chapter's opening"  # slice 39c: was "the sections  of this chapter"
        )
        note = (
            f"\n*This pack takes {taken}; "
            f'the rest (`{"`, `".join(rest)}`): `guide(topic="{name}/<section>")` or '
            f'`guide(topic="{name}")`.*\n'
        )
    body = "".join(parts[k] for k in parts if k in secs)
    return intro + note + "\n" + body.lstrip("\n")


def example_path(name: str) -> Path:
    """A worked example: a script in `examples/`, or a library entry's (`library/<entry>/asset.py`).
    The repository's file, else the copy shipped in the package (slice 39c, `_guides.example_file`)."""
    rel = name if name.startswith("library/") else f"examples/{name}"
    return g.example_file(rel)


def example_script(name: str) -> str:
    return example_path(name).read_text(encoding="utf-8")


def _title(name: str) -> str:
    return g.header(name).get("title", name)


def _pack_header(p: Purpose, s: Style | None, chapters: list[tuple[str, tuple[str, ...] | None]]) -> str:
    style_words = f", {s.label.lower()} style" if s else ""
    lines = [
        f"# meshwright guide pack: {p.label.lower()}{style_words}",
        "",
        f"**This pack** is the guide cut to what you are making. Purpose: {p.question}."
        + (f" Style: {s.question}." if s else ""),
        f"It covers {p.covers}. It leaves out {p.leaves_out}.",
        "Read it all once, then build; fetch other chapters (`guide(topic=\"soft\")`) or sections "
        '(`guide(topic="shapes/dents")`) only when needed.',
        f"The script's first lines: `# request: ...`, `# purpose: {p.id}`, `# style: {s.id if s else '...'}`.",
    ]
    if p.id != PRINT_PURPOSE.id:
        # Slice 29d, round 2: chat tries found printing only by searching.
        lines.append('To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.')
    if s is None and p.id != PRINT_PURPOSE.id:  # slice 39c round 2: a print needs no style
        lines.append(
            "No style was chosen: ask the user, or use the project's house style (`house_style.json`, "
            '`guide(topic="looks/house")`), then fetch the style\'s '
            f'chapter (styles: {", ".join(f"`{x}`" for x in STYLE_IDS)}; '
            f'`guide(pack="{p.id}", style="toon")` serves the pack with it).'
        )
    lines.append("")
    lines.append(
        "In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, "
        f"the worked example `{p.example_for(s.id if s else None)}` and a checklist."
    )
    return "\n".join(lines) + "\n"


def _core_for_pack(p: Purpose, s: Style | None, chapters: list[tuple[str, tuple[str, ...] | None]]) -> str:
    """The core's loop, the pack's compact reference (in place of the core's list of calls), the
    core's conventions and the pack's own list of chapters (in place of the table)."""
    parts = g.sections(g.CORE)
    taken = {n for n, _ in chapters}
    others = [n for n in g.CHAPTERS if n not in taken]
    table = (
        "## Chapters in This Pack\n\n"
        "They follow the core, in this order: "
        + "; ".join(f"`{chapter_label(n, secs)}`" for n, secs in chapters)
        + ". Anything else is one call away, `guide(topic=...)`: "
        + ", ".join(f"`{n}`" for n in others)
        + ".\n\n"
    )
    # The core's opening points at its table of chapters; in a pack it is the list below.
    intro = parts[g.INTRO].replace("using the table of chapters below", "from the pack's list of chapters below")
    reference = _reference.reference_text(reference_keys(p, s, chapters)).replace(
        "# Compact Reference", "## Compact Reference: the Calls in This Pack", 1
    )
    return intro.rstrip("\n") + "\n\n" + reference.rstrip("\n") + "\n\n" + parts["model"].rstrip("\n") + "\n\n" + table


def reference_keys(p: Purpose, s: Style | None, chapters: list[tuple[str, tuple[str, ...] | None]] | None = None) -> set[str]:
    """The calls a pack's reference lists: those its chapters document and its text mentions."""
    chapters = merged_chapters(p, s) if chapters is None else chapters
    names = list(g.names(g.CORE))
    for n, _ in chapters:
        names += g.names(n)
    core = g.sections(g.CORE)
    text = core[g.INTRO] + core["model"] + "".join(_chapter_text(n, secs) for n, secs in chapters)
    return _reference.used_keys(names, text)


def _example_text(p: Purpose, s: Style | None) -> str:
    name = p.example_for(s.id if s else None)
    sid = s.id if s else None
    how = f'build it with `style="{sid}"`' if sid else "build it as it is"
    if not example_path(name).is_file():  # never: the package ships it (tests/test_slice39c_guide.py)
        entry = name.split("/")[1] if name.startswith("library/") else name.removesuffix(".py")
        return f'# Worked Example: `{name}`\n\nRead it with `get_entry("{entry}")` ({how}).\n'
    what = f"The library entry `{name.split('/')[1]}`'s script" if name.startswith("library/") else f"The engine's example `{name}`"
    return (
        f"# Worked Example: `{name}`\n\n"
        f"{what} builds clean for this pack ({how}). Copy its structure: "
        "a `build(seed)` that makes the big shapes first, places each part on what holds it, and "
        "returns `mw.asset(...)`.\n\n"
        "```python\n" + example_script(name).rstrip("\n") + "\n```\n"
    )


def checklist_codes(p: Purpose, s: Style | None) -> list[str]:
    out: list[str] = []
    for code in p.checks + (s.checks if s else ()):
        if code not in out:
            out.append(code)
    return out


def _checklist(p: Purpose, s: Style | None) -> str:
    lines = [
        "# Checklist",
        "",
        "The checks that most often fire for this pack, each with its fix. Every build reply names the "
        'chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.',
        "",
    ]
    for code in checklist_codes(p, s):
        lines.append(f"- `{code}`: {_steer.fix_for(code)} (`{_steer.home_for(code)}`)")
    lines += [
        "",
        "Then look at the sheet: sizes against the grid in `front` and `left`, every part where it "
        "belongs in `parts`, and the whole against the request. Stop when the report is clean and the "
        "sheet matches the request.",
    ]
    return "\n".join(lines) + "\n"


def unknown_pack_text(pack: str | None, style_id: str | None) -> str:
    lines = []
    if pack is not None and pack.strip().lower() not in ALL_PURPOSE_IDS:
        lines.append(f"Unknown guide pack {pack!r}.")
    if style_id is not None and style_id.strip().lower() not in STYLE_IDS:
        lines.append(f"Unknown style {style_id!r}.")
    if pack is None:
        lines.append("A style needs a purpose: pass `pack=` too.")
    lines.append("Packs (purposes): " + "; ".join(f"`{p.id}`: {p.question}" for p in ALL_PURPOSES) + ".")
    lines.append("Styles: " + "; ".join(f"`{s.id}`: {s.question}" for s in STYLES) + ".")
    return "\n".join(lines) + "\n"


def is_known(pack: str | None, style_id: str | None) -> bool:
    if pack is None or pack.strip().lower() not in ALL_PURPOSE_IDS:
        return False
    return style_id is None or style_id.strip().lower() in STYLE_IDS


def pack_text(pack: str | None, style_id: str | None = None, *, hosted: bool = False) -> str:
    """The guide cut to a purpose (and a style, if given). Unknown names list the packs and styles."""
    if not is_known(pack, style_id):
        return unknown_pack_text(pack, style_id)
    p = purpose(pack)  # type: ignore[arg-type]
    s = style(style_id) if style_id is not None else None
    chapters = merged_chapters(p, s)
    blocks = [
        _pack_header(p, s, chapters),
        _core_for_pack(p, s, chapters),
        *(_chapter_text(n, secs) for n, secs in chapters),
        _example_text(p, s),
        _checklist(p, s),
    ]
    text = g.SEPARATOR.join(b.rstrip("\n") + "\n" for b in blocks)
    return g.strip_local(text) if hosted else text


def style_text(style_id: str, *, hosted: bool = False) -> str:
    """A style's chapters and checks alone (the skill's style references)."""
    s = style(style_id)
    chapters = [(n, secs) for n, secs in merged_chapters(PURPOSES[0], s) if (n, secs) in _style_only(s)]
    head = (
        f"# meshwright style: {s.label.lower()}\n\n"
        f"{s.question}. Read this beside the purpose's reference. In it: "
        + "; ".join(chapter_label(n, secs) for n, secs in chapters)
        + "; the style's checks.\n"
    )
    checks = ["# Style Checks", ""] + [
        f"- `{c}`: {_steer.fix_for(c)} (`{_steer.home_for(c)}`)" for c in s.checks
    ]
    blocks = [head, *(_chapter_text(n, secs) for n, secs in chapters), "\n".join(checks) + "\n"]
    text = g.SEPARATOR.join(b.rstrip("\n") + "\n" for b in blocks)
    return g.strip_local(text) if hosted else text


def _style_only(s: Style) -> list[tuple[str, tuple[str, ...] | None]]:
    out = []
    for name, secs in s.chapters:
        if secs is None:
            out.append((name, None))
        else:
            out.append((name, tuple(k for k in g.sections(name) if k in secs)))
    return out


def words(pack: str, style_id: str | None, *, hosted: bool = False) -> int:
    return g.word_count(pack_text(pack, style_id, hosted=hosted))


def mcp_instructions(hosted: bool = True) -> str:
    """The MCP server's instructions (at most five sentences); the hosted service reuses them."""
    write = "write the script" if hosted else "write the script to a file"
    # Slice 39b: the first sentence says what the tools are for (Haiku left them alone in 5 of 23 cold runs).
    return (
        "meshwright makes 3D models (game assets, printable parts, renders and animated characters, as glTF "
        "and print files): a request to make, model or print an object, a creature, a plant, a building or "
        "a scene means these tools. "
        "Make one asset per fresh conversation (handoff(asset) carries one into a new one, from its block); "
        "if it is not clear what the user is making and in what style, ask, then read that pack with "
        "guide(pack=..., style=...) and fetch other chapters only when needed. "
        "A project's house style (house_style.json, or build(house_style=NAME)) gives every script "
        "without a look of its own its look and palette; house_style(step=...) sets one up and "
        "house_style_check compares a build with it. "
        f"Search the library first, {write}, build it, look at the sheet, fix the first problem the "
        "report or the sheet shows, and build again. "
        "Stop when the report is clean and the sheet matches the request, and say what is left."
    )


def opening_message(purpose_id: str, request: str = "", style_id: str | None = None) -> str:
    """The opening message of an MCP prompt (`make_prop`, ...): the pack's header, the call, the request."""
    p = purpose(purpose_id)
    s = None
    if style_id:
        try:
            s = style(style_id)
        except KeyError:
            s = None
    lines = [
        f"What I am making: {p.question[0].lower() + p.question[1:]} (the {p.id} pack).",
        f"The pack covers {p.covers}; it leaves out {p.leaves_out}.",
    ]
    if s is not None:
        lines.append(f"Style: {s.label.lower()} ({s.question[0].lower() + s.question[1:]}).")
        lines.append(f'First call guide(pack="{p.id}", style="{s.id}") and read it all.')
    else:
        lines.append(
            "No style chosen yet: ask me which ("
            + ", ".join(f"{x.id}: {x.question[0].lower() + x.question[1:]}" for x in STYLES)
            + "), unless the project has a house style (house_style.json; house_style_check compares a build "
            + f'with it); then call guide(pack="{p.id}", style=...) and read it all.'
        )
    lines.append(
        "Then search the library, write the script, build, look at the sheet, fix the first problem and "
        "build again, until the report is clean and the sheet matches the request."
    )
    lines.append("")
    lines.append("Request: " + (request.strip() or "(ask me what I want)"))
    return "\n".join(lines) + "\n"


def guide_packs() -> dict:
    """The index for the website's choices: each purpose with its styles, chapters, words and example."""
    purposes = [_purpose_index(p) for p in PURPOSES]
    return {
        "purposes": purposes,
        "styles": [{"id": s.id, "label": s.label, "question": s.question} for s in STYLES],
        "word_limit": WORD_LIMIT,
        # Slice 31 (an addition): the purposes beside the game ones, with their form for chats.
        "more_purposes": [
            {
                **_purpose_index(p),
                "chat": {
                    "call": f'guide(pack="{p.id}", for_chat=True, process="fdm")',
                    "command": f"meshwright guide --pack {'chat' if p.id == 'print' else p.id} --for-chat",
                },
            }
            for p in EXTRA_PURPOSES
        ],
    }


def _purpose_index(p: Purpose) -> dict:
    entry = {
        "id": p.id,
        "label": p.label,
        "question": p.question,
        "covers": p.covers,
        "leaves_out": p.leaves_out,
        "chapters": [chapter_label(n, secs) for n, secs in merged_chapters(p, None)],
        "example": p.example,
        "checks": list(p.checks),
        "styles": {
            s.id: {
                "words": words(p.id, s.id),
                "hosted_words": words(p.id, s.id, hosted=True),
                "chapters": [chapter_label(n, secs) for n, secs in merged_chapters(p, s)],
                "example": p.example_for(s.id),
            }
            for s in STYLES
        },
        "call": f'guide(pack="{p.id}", style="<style>")',
    }
    if p in PURPOSES:
        entry["prompt"] = f"make_{p.id}"
    return entry
