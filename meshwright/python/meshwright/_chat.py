"""Slice 31: a printable model from any chat app.

Two halves of the copy-and-paste route (docs/CHAT-FLOW.md):

- **The chat form of a pack** (`chat_text`, also `guide_text(pack=..., for_chat=True)`, `meshwright
  guide --pack chat` and MCP `guide(pack=..., for_chat=True)`): the text a person pastes into a chat app
  that has no tools. For the `print` purpose it is the core for chats, at most `CORE_WORD_LIMIT` words:
  the design step, the answer format, shapes for a print, joining, the chosen process's limits, how to
  read the notes, a worked example and links to every chapter as a public page. Built from
  `guide/chat/chat.md`, the guide's chapters and `examples/`; chats get the hosted text.
- **The copy-back block** (`for_chat(report, ...)`, the worker's `--for-chat`, `report["for_chat"]` and
  `for_chat.txt`): the plain words a person pastes back into the chat after a build, at most
  `BLOCK_CHAR_LIMIT` characters, its last line restating the answer format.

The engine makes no model calls; `tools/chat_loop/` holds the harness the coordinating session runs.
"""

from __future__ import annotations

import json
import re
from importlib import resources
from pathlib import Path
from typing import Any, Iterable, Mapping, Sequence

from meshwright import _guides as g
from meshwright import _steer

DEFAULT_BASE_URL = "https://github.com/DHAILABS/gamewright/blob/main/meshwright/python/meshwright/guide/{topic}.md"
CORE_WORD_LIMIT = 2500
DESIGN_WORD_LIMIT = 150
BLOCK_CHAR_LIMIT = 6000
CHAT_SOURCE = "chat.md"
DEFAULT_PROCESS = "fdm"

# Slice 29's processes (the numbers are checked against the printing chapter by a test):
# name -> (what a person calls it, minimum wall mm, minimum detail mm, needs supports).
PROCESSES: dict[str, tuple[str, float, float, bool]] = {
    "fdm": ("a filament printer (FDM, such as PLA)", 1.0, 0.4, True),
    "resin": ("a resin printer", 0.8, 0.3, True),
    "resin_fine": ("a fine resin printer", 0.4, 0.1, True),
    "nylon": ("nylon powder (no supports needed)", 0.8, 0.5, False),
    "metal": ("metal printing", 1.0, 0.5, True),
    "micro": ("micro printing", 0.02, 0.005, True),
}

# The chapters a chat making a print is pointed at first, with what each is for.
PRINT_LINKS: tuple[tuple[str, str], ...] = (
    ("printing", "print sizes, processes, bases, hollowing and every print check"),
    ("shapes", "every shape and placing call in full"),
    ("curves", "curved parts: paths, tubes, sweeps, bends"),
    ("organic", "smooth rounded forms: blobs, figures, fruit"),
    ("joints", "parts that open, slide or turn"),
    ("checks", "what every check and warning means"),
)

# The answer format, restated as the last line of every copy-back block.
FORMAT_LINE = (
    'Answer with the whole script again in one ```python code block, returning mw.asset("model", ...), '
    "sizes in millimetres times MM."
)


# ---------------------------------------------------------------------------------------------
# The chat form of a pack


def _chat_source() -> str:
    return resources.files("meshwright").joinpath("guide", "chat", CHAT_SOURCE).read_text(encoding="utf-8")


def chat_header() -> dict[str, str]:
    m = g._HEADER_RE.match(_chat_source())
    out: dict[str, str] = {}
    if m:
        for line in m.group(1).splitlines():
            hit = re.match(r"^([a-z_]+):\s?(.*)$", line)
            if hit:
                out[hit.group(1)] = hit.group(2).strip()
    return out


def chat_sections() -> dict[str, str]:
    """`guide/chat/chat.md` cut at its section markers (header and markers dropped)."""
    raw = g._HEADER_RE.sub("", _chat_source(), count=1)
    out: dict[str, str] = {}
    name, start = g.INTRO, 0
    for m in g._SECTION_RE.finditer(raw):
        out[name] = raw[start : m.start()]
        name, start = m.group(1), m.end()
    out[name] = raw[start:]
    out.pop(g.INTRO, None)
    return out


def chat_body() -> str:
    """The source's served words (every section), for its word guard."""
    return "".join(chat_sections().values())


def normalize_base_url(base_url: str | None) -> str:
    base = (base_url or DEFAULT_BASE_URL).strip()
    if "{topic}" in base:
        return base
    return base if base.endswith(("/", "=")) else base + "/"


def link(topic: str, base_url: str | None = None) -> str:
    """The public page of a chapter (`printing`) or a section (`printing/checks`).

    `base_url` ends with `/` or holds `{topic}`, so either form of page works. The default is the
    guide's own files in the public repository, which have one page a chapter."""
    base = normalize_base_url(base_url)
    if base == DEFAULT_BASE_URL:
        topic = topic.split("/")[0]
    if "{topic}" in base:
        return base.replace("{topic}", topic)
    return base + topic


_GUIDE_CALL_RE = re.compile(r'`?guide\(topic="([a-z0-9_/]+)"\)`?')


def linkify(text: str, base_url: str | None = None) -> str:
    """Replace `guide(topic="x")` calls (which a chat cannot make) with the chapter's link."""
    return _GUIDE_CALL_RE.sub(lambda m: link(m.group(1), base_url), text)


def normalize_process(process: str | None) -> str:
    key = (process or DEFAULT_PROCESS).strip().lower()
    if key not in PROCESSES:
        raise ValueError(f"process: unknown {process!r}; processes are {', '.join(PROCESSES)}")
    return key


def _process_text(process: str, base_url: str | None) -> str:
    what, wall, detail, supports = PROCESSES[process]
    lines = [
        f"## Printing rules for {what}",
        "",
        f"This print is made on {what}. Put `print=mw.print(process=\"{process}\")` in `mw.asset(...)` "
        "so every build checks it for that process.",
        "",
        f"- **Walls at least {wall:g} mm thick** everywhere: thinner walls break or do not print.",
        f"- **Detail at least {detail:g} mm**: raised or engraved letters have strokes and depth of at least "
        f"{1.5 * detail:g} mm (1.5 × the detail), and grooves and gaps between parts are at least {detail:g} mm wide, or they vanish or close.",
        "- **One solid**: every piece joined to the rest (see above); a loose piece prints apart.",
        "- **No closed hollow inside** a solid part (it traps material); make it solid or open it.",
        "- Sizes are real: the model prints at the size the script gives, in millimetres.",
    ]
    if supports:
        lines.append(
            "- Steep overhangs get supports added by the printer; the notes mention them as advice only."
        )
    lines += [
        "",
        f"Everything else on printing (other processes, bases, hollowing): {link('printing', base_url)}",
    ]
    return "\n".join(lines) + "\n"


def _example_text(name: str) -> str:
    from meshwright._packs import example_path, example_script

    if not example_path(name).is_file():
        return ""
    return (
        "## A worked example\n\n"
        "A coat hook that builds cleanly and prints as one piece on a filament printer. Copy its "
        "structure: sizes in a comment, `MM`, big shapes first, each part placed on what holds it and "
        "sunk into it, every part named.\n\n"
        "```python\n" + example_script(name).rstrip("\n") + "\n```\n"
    )


def _links_text(first: Sequence[tuple[str, str]], base_url: str | None, inline: Sequence[str]) -> str:
    shown = {t for t, _ in first}
    rest = [t for t in g.CHAPTERS if t not in shown]
    lines = [
        "## More instructions, one link each",
        "",
        "Everything above is enough for a simple model. Before using a feature from a chapter below, "
        "open its link and read it (plain text, no sign-in). If you cannot open links, say so once to "
        "the person and use only what is on this page.",
        "",
    ]
    for topic, what in first:
        tag = " (included below)" if topic in inline else ""
        lines.append(f"- For {what}, open {link(topic, base_url)}{tag}")
    lines.append("- Other chapters: " + ", ".join(link(t, base_url) for t in rest) + ".")
    return "\n".join(lines) + "\n"


def _inline_text(inline: Sequence[str], base_url: str | None) -> list[str]:
    out = []
    for topic in inline:
        key = topic.strip().lower()
        if key != g.CORE and key not in g.CHAPTERS and not g.is_section(key):
            raise ValueError(f"inline: unknown chapter {topic!r}; chapters are {', '.join(g.CHAPTERS)}")
        out.append(linkify(g.guide_text(key, hosted=True), base_url))
    return out


def _normalize_inline(inline: str | Iterable[str] | None) -> list[str]:
    if inline is None:
        return []
    items = [inline] if isinstance(inline, str) else list(inline)
    out: list[str] = []
    for item in items:
        for tok in str(item).split(","):
            tok = tok.strip().lower()
            if tok and tok not in out:
                out.append(tok)
    return out


def chat_core(
    *,
    base_url: str | None = None,
    process: str | None = None,
    making: str = "an object to 3D print",
    example: str | None = "print_coat_hook.py",
    links: Sequence[tuple[str, str]] = PRINT_LINKS,
    inline: Sequence[str] = (),
    printing: bool = True,
) -> str:
    """The core for chats: the sections of `chat.md`, the process's rules, the example, the links."""
    proc = normalize_process(process)
    secs = chat_sections()
    order = ["opening", "design", "answer", "shapes"] + (["joining"] if printing else [])
    blocks = [secs[k].replace("{making}", making) for k in order]
    if printing:
        blocks.append(_process_text(proc, base_url))
    blocks.append(secs["reading"])
    if example:
        ex = _example_text(example)
        if ex:
            blocks.append(ex)
    blocks.append(_links_text(links, base_url, inline))
    text = "\n".join(b.strip("\n") + "\n" for b in blocks)
    return g.strip_local(linkify(text, base_url))


def chat_text(
    pack: str | None = "print",
    style: str | None = None,
    *,
    base_url: str | None = None,
    process: str | None = None,
    inline: str | Iterable[str] | None = None,
) -> str:
    """The chat form of a pack: what a person pastes into a chat app with no tools.

    `print` (also `chat`): the core for chats with the chosen process's rules. Any other purpose:
    the same framing and shapes, the pack's own chapters as links, its example and its checklist.
    `inline="printing"` (or a list) adds those chapters' text, for chats that cannot open links."""
    from meshwright import _packs

    key = (pack or "print").strip().lower()
    if key == "chat":
        key = "print"
    if not _packs.is_known(key, style):
        return _packs.unknown_pack_text(pack, style)
    inl = _normalize_inline(inline)
    p = _packs.purpose(key)
    s = _packs.style(style) if style else None
    if p.id == "print":
        links = list(PRINT_LINKS)
        if s is not None:
            links += [(n, f"the {s.label.lower()} look") for n, _ in s.chapters if n not in dict(links)]
        core = chat_core(base_url=base_url, process=process, links=links, inline=inl)
        extra = _inline_text(inl, base_url)
        return g.SEPARATOR.join(b.rstrip("\n") + "\n" for b in [core, *extra])
    chapters = _packs.merged_chapters(p, s)
    links = [(n, g.header(n).get("title", n).split(":")[0].lower()) for n, _ in chapters]
    making = (p.question[0].lower() + p.question[1:]).split(":")[0].replace("my ", "their ")
    core = chat_core(
        base_url=base_url,
        process=process,
        making=making,
        example=None,
        links=links,
        inline=inl,
        printing=False,
    )
    ex_name = p.example_for(s.id if s else None)
    ex = _packs._example_text(p, s).replace("Worked Example", "A worked example")
    checklist = _chat_checklist(_packs.checklist_codes(p, s), base_url)
    blocks = [core, *_inline_text(inl, base_url), ex if ex_name else "", checklist]
    text = g.SEPARATOR.join(b.rstrip("\n") + "\n" for b in blocks if b)
    return g.strip_local(linkify(text, base_url))


def _chat_checklist(codes: Sequence[str], base_url: str | None) -> str:
    """The pack's checklist for chats: each check's fix and the page that explains it."""
    lines = [
        "# Checklist",
        "",
        "The checks that most often fire for this pack, each with its fix and the page that explains it. "
        f"Every check is explained at {link('checks', base_url)}.",
        "",
    ]
    for code in codes:
        home = _steer.home_for(code)
        more = f" ({link(home, base_url)})" if home else ""
        lines.append(f"- `{code}`: {_steer.fix_for(code)}{more}")
    return "\n".join(lines) + "\n"


def core_words(process: str | None = None, base_url: str | None = None) -> int:
    return g.word_count(chat_core(process=process, base_url=base_url))


# ---------------------------------------------------------------------------------------------
# The copy-back block


def _mm(v: float) -> str:
    if v >= 10:
        return f"{v:.0f}"
    if v >= 1:
        return f"{v:.1f}".rstrip("0").rstrip(".")
    return f"{v:.2f}".rstrip("0").rstrip(".")


def _script_lines(script_text: str | None) -> list[str]:
    return script_text.splitlines() if script_text else []


def _line_of_part(part: str, lines: Sequence[str]) -> int | None:
    """The first script line naming a part (`"blade"` in quotes), or None."""
    if not part or not lines:
        return None
    for quote in ('"', "'"):
        needle = f"{quote}{part}{quote}"
        for i, line in enumerate(lines, 1):
            if needle in line and not line.lstrip().startswith("#"):
                return i
    return None


def _quote_line(n: int | None, lines: Sequence[str]) -> str:
    if n is None or not (1 <= n <= len(lines)):
        return ""
    text = lines[n - 1].strip()
    if len(text) > 100:
        text = text[:97] + "..."
    return f": {text}"


def _parts_words(parts: Sequence[str], lines: Sequence[str]) -> str:
    out = []
    for p in list(parts)[:4]:
        n = _line_of_part(p, lines)
        out.append(f"{p} (script line {n})" if n else p)
    more = len(parts) - 4
    return ", ".join(out) + (f" and {more} more" if more > 0 else "")


def _size_line(report: Mapping[str, Any]) -> str | None:
    pr = report.get("print")
    if isinstance(pr, Mapping) and pr.get("size_mm"):
        x, y, z = (float(v) for v in pr["size_mm"][:3])
        return f"Size: {_mm(x)} mm wide, {_mm(y)} mm deep and {_mm(z)} mm tall (as it prints)."
    size = report.get("size_m")
    if isinstance(size, Mapping) and size.get("width") is not None:
        w, h, d = (float(size[k]) * 1000.0 for k in ("width", "height", "depth"))
        return f"Size: {_mm(w)} mm wide, {_mm(d)} mm deep and {_mm(h)} mm tall."
    return None


def _note_lines(report: Mapping[str, Any], lines: Sequence[str]) -> list[str]:
    out = []
    located = report.get("located") or []
    for i, note in enumerate(located, 1):
        if not isinstance(note, Mapping):
            continue
        label = note.get("id", i)
        text = str(note.get("text") or "").strip()
        head = f'Note {label}: "{text}"' if text else f"Note {label}"
        if note.get("error"):
            out.append(f"{head} (the point could not be found on the model).")
            continue
        part = note.get("part")
        where = []
        if part:
            where.append(f"on the part {part}")
        script = note.get("script")
        n = None
        if isinstance(script, str) and script:
            first = script.split(" -> ")[0]
            m = re.search(r":(\d+)$", first)
            if m:
                n = int(m.group(1))
        if n is None and part:
            n = _line_of_part(str(part), lines)
        if n is not None:
            where.append(f"made at script line {n}{_quote_line(n, lines)}")
        tail = "; ".join(where)
        out.append(f"{head}, {tail}. Change that part as the note asks." if tail else f"{head}.")
    return out


def _print_parts(report: Mapping[str, Any]) -> dict[str, Mapping[str, Any]]:
    pr = report.get("print") or {}
    return {str(p.get("name")): p for p in pr.get("parts") or [] if isinstance(p, Mapping)}


def _print_check_line(w: Mapping[str, Any], report: Mapping[str, Any], lines: Sequence[str]) -> str:
    pr = report.get("print") or {}
    limits = pr.get("limits_mm") or {}
    what = pr.get("process_what") or pr.get("process") or "this printer"
    code = str(w.get("code"))
    parts = [str(p) for p in w.get("parts") or []]
    by_part = _print_parts(report)
    if code == "print_thin_wall":
        wall = limits.get("min_wall")
        bits = []
        for p in parts[:4]:
            # Slice 29d: the true thinnest patch (min_mm), not the 2% reading.
            info = by_part.get(p, {})
            true_min = info.get("min_mm")
            thin = true_min if true_min is not None else info.get("thinnest_mm")
            n = _line_of_part(p, lines)
            at = f" (script line {n})" if n else ""
            where = " at its thinnest" if true_min is not None else ""
            bits.append(f"{p}{at} is {_mm(float(thin))} mm thin{where}" if thin is not None else f"{p}{at} is too thin")
        need = f"; {what} needs walls of at least {_mm(float(wall))} mm" if wall is not None else ""
        return f"Too thin to print: {', '.join(bits) or 'some walls'}{need}. Make those parts thicker."
    if code == "print_small_detail":
        det = limits.get("min_detail")
        bits = []
        reliefs = {str(r.get("part")): r.get("relief_mm") for r in w.get("relief_mm") or [] if isinstance(r, Mapping)}
        for p in parts[:4]:
            n = _line_of_part(p, lines)
            at = f" (script line {n})" if n else ""
            rel = reliefs.get(p)
            bits.append(f"{p}{at} stands only {_mm(float(rel))} mm out" if rel is not None else f"{p}{at} is too fine")
        need = f"; {what} needs at least {_mm(float(det))} mm" if det is not None else ""
        return (
            f"Detail too fine to print: {', '.join(bits) or 'some detail'}{need}. Make it bigger, raise it "
            "further, widen the gaps, or leave it out."
        )
    if code == "print_floating":
        return (
            f"Not joined to the rest, so it would print as a loose piece: {_parts_words(parts, lines) or 'some pieces'}. "
            "Move each so it sinks 1 to 2 mm into the part that holds it."
        )
    if code == "print_trapped_volume":
        return (
            f"A closed hollow inside {_parts_words(parts, lines) or 'the model'} would trap material. Make "
            "that part solid, or open the hollow to the outside."
        )
    if code == "print_overhang":
        area = w.get("area_mm2")
        size = f"about {float(area):.0f} mm² of " if area is not None else ""
        return (
            f"Advice: {size}surface faces steeply down (under {_parts_words(parts, lines) or 'some parts'}); "
            "the printer adds supports there. Fine as it is; a slope of 45 degrees or less avoids them."
        )
    if code == "print_bump":
        return (
            f"Advice: {_parts_words(parts, lines)} is named like a recess but stands out of the surface. "
            "If it should be sunk in, move it into the surface."
        )
    if code == "print_open_parts":
        return (
            f"Advice: {_parts_words(parts, lines)} is a flat sheet with no thickness; it was thickened to "
            "print. Give it a real thickness in the script."
        )
    if code == "print_coarse_grid":
        return "Advice: the model is large for its finest detail; very small details may come out soft."
    if code == "print_not_solid":
        return "The engine could not make a closed solid of this model (the engine's fault, not yours)."
    msg = str(w.get("message") or code).removeprefix("print: ")
    return msg[0].upper() + msg[1:] if msg else code


# Plain words for the checks a chat model most often meets; other codes use `_steer`'s fix.
_PLAIN: dict[str, str] = {
    "floating_parts": "{parts} do not touch the rest of the model. Move each so it sinks 1 to 2 mm into the part that holds it.",
    "not_grounded": "The model does not stand on the ground. Place its lowest part with .place(\"bottom\", at=mw.ORIGIN).",
    "sunk_too_deep": "{parts} sinks too far into the ground or its support. Raise it so it rests on it.",
    "coplanar_overlap": "Two faces of {parts} lie in the same plane. Move one of them by 1 or 2 mm.",
    "repeated_geometry": "{parts} is there twice in the same place. Remove the copy.",
    "inside_out": "{parts} is inside out (a negative size or a mirrored copy). Build it the right way round.",
    "tips_over": "The model would tip over. Make its base wider or move weight down.",
    "hidden_parts": "{parts} cannot be seen from any side (it is inside another part). Remove it if it is not needed.",
    "faceted_curve": "{parts} looks faceted. Add detail=\"medium\" or detail=\"high\" to mw.asset(...).",
    "sweep_pinch": "{parts} bends tighter than its own thickness and folds. Widen the bend or make it thinner.",
    "floating_pieces": "{parts} has a loose piece inside it. Move that piece into contact.",
    "over_budget": "The model has too many triangles. Use fewer pieces or less detail.",
}


def _issue_parts(item: Mapping[str, Any]) -> list[str]:
    if isinstance(item.get("part"), str):
        return [item["part"]]
    if isinstance(item.get("parts"), list):
        return [str(p) for p in item["parts"]]
    clusters = item.get("clusters")
    if isinstance(clusters, list) and clusters:
        # The smaller clusters are the loose ones.
        sizes = sorted(clusters, key=lambda c: len(c.get("parts") or []))
        return [str(p) for c in sizes[:-1] for p in c.get("parts") or []]
    return []


def _warning_line(w: Mapping[str, Any], lines: Sequence[str]) -> str:
    code = str(w.get("code") or "warning")
    parts = _issue_parts(w)
    pw = _parts_words(parts, lines) or "A part"
    plain = _PLAIN.get(code)
    if plain:
        text = plain.format(parts=pw)
        return text[0].upper() + text[1:]
    fix = _steer.fix_for(code)
    lead = f"{pw}: " if parts else ""
    if fix:
        return f"{lead}{fix}"
    msg = str(w.get("message") or code)
    return f"{lead}{msg[:300]}"


def _error_line(e: Mapping[str, Any], lines: Sequence[str]) -> str:
    code = str(e.get("code") or "error")
    msg = str(e.get("message") or "").strip()
    if len(msg) > 500:
        msg = msg[:497] + "..."
    if code == "script_error":
        n = e.get("line")
        n = int(n) if isinstance(n, int) else None
        where = f"at script line {n}{_quote_line(n, lines)}" if n else "before it reached a line of its own"
        return (
            f"The script stopped {where}. Python said: {msg}. Fix that line (the message often says how) "
            "and check the lines that use it."
        )
    if code == "expectation_failed":
        return f"A check the script itself states failed: {msg}. Move the parts until it holds."
    if code == "bad_return":
        return 'build() must end with return mw.asset("model", ...) holding the parts.'
    if code == "no_build":
        return "The script has no build function: define def build(seed: int) -> mw.Asset: and return mw.asset(\"model\", ...)."
    if code == "invalid_print":
        return f"The print settings are not valid: {msg}. Use print=mw.print(process=\"fdm\") or another process from the instructions."
    if code in ("timeout", "out_of_memory"):
        return "The model is too big to build at once. Use fewer pieces and less detail."
    fix = _steer.fix_for(code)
    return f"{msg}. {fix}" if fix and msg else (fix or msg or code)


def _quote_text(report: Mapping[str, Any]) -> str | None:
    """Slice 29b's quote, when there is one, as one line ("Printed in example PLA: about NOK 120")."""
    pr = report.get("print")
    q = pr.get("quote") if isinstance(pr, Mapping) else None
    if not isinstance(q, Mapping):
        return None
    for key in ("text", "summary", "line"):
        if isinstance(q.get(key), str) and q[key].strip():
            return q[key].strip().rstrip(".") + "."
    price = next((q[k] for k in ("total", "price", "amount") if isinstance(q.get(k), (int, float))), None)
    if price is None:
        return None
    currency = str(q.get("currency") or "").strip()
    material = q.get("material") or q.get("offer_name") or q.get("offer") or pr.get("material")
    example = " example" if q.get("example") or q.get("example_prices") else ""
    what = f" in{example} {material}" if material else ""
    return f"Printed{what}: about {currency + ' ' if currency else ''}{price:.0f}."


def for_chat(
    report: Mapping[str, Any],
    *,
    script_text: str | None = None,
    limit: int = BLOCK_CHAR_LIMIT,
) -> str:
    """The copy-back block for a build's report: plain words, most important first, at most `limit`
    characters (cut from the least important end), the answer format in its last line."""
    lines = _script_lines(script_text)
    errors = [e for e in report.get("errors") or [] if isinstance(e, Mapping)]
    warnings = [w for w in report.get("warnings") or [] if isinstance(w, Mapping)]
    pr = report.get("print") if isinstance(report.get("print"), Mapping) else None
    ok = bool(report.get("ok")) and not errors

    head: list[str] = ["Notes from meshwright on the last script:"]
    if ok:
        head.append("It built." + (" It is ready to print." if report.get("clean") else ""))
    else:
        head.append("It did not build. Fix the error below first.")
    items: list[str] = []  # most important first; cut from the end
    for e in errors:
        items.append(_error_line(e, lines))
    size = _size_line(report) if ok else None
    if size:
        head.append(size)
    items.extend(_note_lines(report, lines))
    print_codes: set[str] = set()
    floating_parts: set[str] = set()
    if pr is not None:
        pw = [w for w in pr.get("warnings") or [] if isinstance(w, Mapping)]
        pw.sort(key=lambda w: bool(w.get("advice")))
        for w in pw:
            print_codes.add(str(w.get("code")))
            if w.get("code") == "print_floating":
                floating_parts.update(str(p) for p in w.get("parts") or [])
            items.append(_print_check_line(w, report, lines))
    for w in warnings:
        code = str(w.get("code"))
        if w.get("class") == "print" or code.startswith("print_"):
            continue  # already said as a print check
        if code == "floating_parts" and floating_parts and set(_issue_parts(w)) <= floating_parts:
            continue  # the print check said it
        items.append(_warning_line(w, lines))
    needs_fix = any(not t.startswith("Advice:") for t in items)
    tail: list[str] = []
    quote = _quote_text(report)
    if quote:
        head.append(quote)
    if ok:
        if pr is None:
            tail.append(
                'The print was not checked: add print=mw.print(process="fdm") (or the process in the '
                "instructions) to mw.asset(...)."
            )
        tail.append(
            "Compare the model's picture with the agreed design (the person can paste it from the page) "
            "and say what differs."
        )
    if ok and not needs_fix:
        tail.append("Nothing to fix. Change only what the person asks for next.")
    else:
        tail.append("Fix the first problem first and keep the rest of the script as it is.")
    tail.append(FORMAT_LINE)

    def render(n_items: int) -> str:
        body = items[:n_items]
        left_out = len(items) - n_items
        extra = [f"({left_out} more notes left out: fix these first.)"] if left_out > 0 else []
        numbered = [f"{i}. {t}" for i, t in enumerate(body, 1)]
        return "\n".join(head + numbered + extra + tail) + "\n"

    n = len(items)
    text = render(n)
    while len(text) > limit and n > 0:
        n -= 1
        text = render(n)
    if len(text) > limit:  # only a huge first error; keep the format line
        keep = limit - len(FORMAT_LINE) - 2
        text = text[:keep].rstrip() + "\n" + FORMAT_LINE + "\n"
    return text


def apply_to_report(report: dict[str, Any], script_path: str | Path | None) -> str:
    """`meshwright build --for-chat` and MCP `build(for_chat=True)`: the block for a report the runner
    returned (also a runner error such as a timeout, which the worker never saw). Writes
    `for_chat.txt` beside `report.json` and adds `report["for_chat"]`; returns the text."""
    rp = (report.get("files") or {}).get("report")
    if isinstance(report.get("for_chat"), str):
        return report["for_chat"]
    script_text = None
    if script_path is not None:
        try:
            script_text = Path(script_path).read_text(encoding="utf-8")
        except OSError:
            script_text = None
    text = for_chat(report, script_text=script_text)
    report["for_chat"] = text
    if isinstance(rp, str) and Path(rp).is_file():
        txt = Path(rp).parent / "for_chat.txt"
        txt.write_text(text, encoding="utf-8")
        report.setdefault("files", {})["for_chat"] = str(txt)
        Path(rp).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return text


def apply_for_chat(out_dir: Path, script_path: str | Path | None) -> None:
    """The worker's `--for-chat` (an addition): `report["for_chat"]`, `for_chat.txt`, `files["for_chat"]`."""
    report_path = Path(out_dir) / "report.json"
    if not report_path.is_file():
        return
    try:
        report = json.loads(report_path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return
    script_text = None
    if script_path is not None:
        try:
            script_text = Path(script_path).read_text(encoding="utf-8")
        except OSError:
            script_text = None
    text = for_chat(report, script_text=script_text)
    txt = Path(out_dir) / "for_chat.txt"
    txt.write_text(text, encoding="utf-8")
    report["for_chat"] = text
    report.setdefault("files", {})["for_chat"] = str(txt)
    report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
