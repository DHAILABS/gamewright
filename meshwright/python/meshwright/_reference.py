"""Slice 39: the compact reference, one line per public call, generated from the stubs.

`python/meshwright/__init__.pyi` holds every public call's signature. This module reads it (with
`ast`, never by importing the engine) and writes one line per call: its name, its positional
arguments, its main keywords (after `*`; `=` gives a short default) and what it returns. Because it
is generated, it cannot drift from the stubs; `tests/test_slice39_reference.py` checks every line
against the stubs and against the live engine's signatures.

- `reference_text()`: every call (`guide(topic="reference")`, `meshwright guide --topic reference`).
- `reference_text(keys)`: the most used calls and those in `keys`; `used_keys(names, text)` gives a
  pack's keys (the calls its chapters document and its text mentions).
- `lines()`: the entries, for tests.
"""

from __future__ import annotations

import ast
import re
from dataclasses import dataclass
from functools import lru_cache
from importlib import resources

TOPIC = "reference"

# At most this many keywords on a line; MAIN orders the ones that matter most for calls with many.
MAX_KEYWORDS = 7
MAIN: dict[str, tuple[str, ...]] = {
    "asset": ("budget", "palette", "style", "look", "clips", "collision", "lod", "far", "tile", "apart",
              "interior", "print"),
    "material": ("tint", "coating", "wear", "grime", "glow", "clarity", "cutout", "scale"),
    "tube": ("end_radius", "radii", "sides", "color", "material", "caps", "slack", "settle"),
    "roof": ("pitch", "thickness", "color", "material", "overhang", "kind", "ridge", "courses"),
    "terrain": ("kind", "height", "seed", "path", "path_width", "cliffs", "paint", "tile"),
    "scatter": ("over", "along", "count", "density", "spacing", "seed", "scale", "pile"),
    "print": ("height_mm", "process", "colors", "fits", "holes", "min_wall", "exact", "separate"),
    "rock": ("kind", "seed", "sink", "budget", "roundness", "color", "material"),
}
SKIP_KEYWORDS = {"name"}  # every shape-making call takes name=; said once in the reference's head
# Methods a Socket, Collider or blob shape shares with parts: said once, not listed per class.
TRANSFORMS = {"at", "place", "move", "turn", "named", "mirrored", "scale"}
# Classes whose methods are listed, and how a line names their owner.
OWNERS = {
    "Path": "path",
    "Socket": "socket",
    "Asset": "asset",
    "Library": "lib",
    "Lattice": "lattice",
    "Skeleton": "skeleton",
    "Bone": "bone",
    "Pose": "pose",
    "Clip": "clip",
    "BlobShape": "blob",
    "Mask": "mask",
    "Random": "rng",
    "Look": "look",
    "HouseStyle": "house_style",
    "Shape2D": "outline",
}
# Classes reached as `mw.<name>.<call>` (namespaces and static holders).
NAMESPACES = {"_RigNamespace": "mw.rig", "_LookFactory": "mw.look", "mask": "mw.mask"}
# Classes whose name in a chapter's `names:` header brings in a namespace's or class's methods.
NAME_BRINGS = {"rig": "_RigNamespace", "look": "_LookFactory", "Look": "Look", "mask": "mask"}


@dataclass(frozen=True)
class Entry:
    key: str  # what a chapter's `names:` header calls it: "box", ".place", "Library.part"
    owner: str  # "" for mw.<call>, "shape", "part", "group", a class or namespace
    name: str
    positional: tuple[str, ...]
    keywords: tuple[str, ...]  # "kind" or 'kind="boulder"'
    more: int  # keywords left off the line
    returns: str

    def line(self) -> str:
        if self.owner == "":
            head = f"mw.{self.name}"
        elif self.owner.startswith("mw."):
            head = f"{self.owner}.{self.name}"
        else:
            head = f"{self.owner}.{self.name}"
        args = list(self.positional)
        if self.keywords:
            if not any(a.startswith("*") for a in args):
                args.append("*")
            args += list(self.keywords)
        if self.more:
            args.append("…")
        ret = f" → {self.returns}" if self.returns and self.returns != "None" else ""
        return f"`{head}({', '.join(args)}){ret}`"


def _stub_source() -> str:
    return resources.files("meshwright").joinpath("__init__.pyi").read_text(encoding="utf-8")


def _clean_type(text: str) -> str:
    text = text.replace("_core.", "").replace("_FilePath", "Path").replace("'", "")
    text = re.sub(r"\bCurvePath\b", "Path", text)
    return text


def _default(node: ast.expr | None) -> str | None:
    if node is None or not isinstance(node, ast.Constant) or node.value is None:
        return None
    if isinstance(node.value, (bool, int, float, str)):
        text = repr(node.value) if not isinstance(node.value, str) else f'"{node.value}"'
        return text if len(text) <= 12 else None
    return None


def _entry(fn: ast.FunctionDef, key: str, owner: str, method: bool) -> Entry:
    a = fn.args
    pos_nodes = list(a.posonlyargs) + list(a.args)
    if method and pos_nodes and pos_nodes[0].arg in ("self", "cls"):
        pos_nodes = pos_nodes[1:]
    pos_defaults = [None] * (len(list(a.posonlyargs) + list(a.args)) - len(a.defaults)) + list(a.defaults)
    if method and (list(a.posonlyargs) + list(a.args)) and (list(a.posonlyargs) + list(a.args))[0].arg in ("self", "cls"):
        pos_defaults = pos_defaults[1:]
    positional = []
    for arg, d in zip(pos_nodes, pos_defaults):
        if arg.arg in SKIP_KEYWORDS and d is not None:
            continue
        dv = _default(d)
        positional.append(f"{arg.arg}={dv}" if dv is not None else arg.arg)
    if a.vararg is not None:
        positional.append(f"*{a.vararg.arg}")
    kws = [(k.arg, _default(d)) for k, d in zip(a.kwonlyargs, a.kw_defaults) if k.arg not in SKIP_KEYWORDS]
    order = MAIN.get(fn.name) if owner == "" else None
    if order:
        chosen = [k for k in kws if k[0] in order]
        chosen.sort(key=lambda k: order.index(k[0]))
    else:
        chosen = kws[:MAX_KEYWORDS]
    chosen = chosen[:max(MAX_KEYWORDS, len(order or ()))]
    more = len(kws) - len(chosen) + (1 if a.kwarg is not None else 0)
    keywords = tuple(f"{k}={d}" if d is not None else k for k, d in chosen)
    returns = _clean_type(ast.unparse(fn.returns)) if fn.returns is not None else ""
    return Entry(key, owner, fn.name, tuple(positional), keywords, more, returns)


def _public_methods(cls: ast.ClassDef) -> list[ast.FunctionDef]:
    out = []
    for n in cls.body:
        if not isinstance(n, ast.FunctionDef) or n.name.startswith("_"):
            continue
        if any(isinstance(d, ast.Name) and d.id == "property" for d in n.decorator_list):
            continue
        out.append(n)
    return out


@lru_cache(maxsize=1)
def lines() -> tuple[Entry, ...]:
    """Every public call in the stubs, in the order: mw functions, shape methods, other classes."""
    tree = ast.parse(_stub_source())
    funcs: list[Entry] = []
    classes: dict[str, ast.ClassDef] = {}
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and not node.name.startswith("_"):
            funcs.append(_entry(node, node.name, "", False))
        elif isinstance(node, ast.ClassDef):
            classes[node.name] = node
    # Part and Group share most methods: one line as `shape.`, or `part.`/`group.` where only one has it.
    part = {m.name: m for m in _public_methods(classes["Part"])}
    group = {m.name: m for m in _public_methods(classes["Group"])}
    shape: list[Entry] = []
    for name in list(part) + [n for n in group if n not in part]:
        fn = part.get(name) or group[name]
        owner = "shape" if (name in part and name in group) else ("part" if name in part else "group")
        e = _entry(fn, "." + name, owner, True)
        if owner == "shape" and e.returns in ("Part", "Group"):
            e = Entry(e.key, e.owner, e.name, e.positional, e.keywords, e.more, "same kind")
        shape.append(e)
    others: list[Entry] = []
    for cname, owner in list(OWNERS.items()) + list(NAMESPACES.items()):
        cls = classes.get(cname)
        if cls is None:
            continue
        for fn in _public_methods(cls):
            if cname in ("Socket", "BlobShape", "Shape2D") and fn.name in TRANSFORMS | {"on"} - ({"on"} if cname == "Socket" else set()):
                continue
            static = any(isinstance(d, ast.Name) and d.id == "staticmethod" for d in fn.decorator_list)
            others.append(_entry(fn, f"{cname}.{fn.name}", owner, not static))
    return tuple(funcs + shape + others)


def keys_for(names: list[str] | set[str]) -> set[str]:
    """The entry keys a chapter's `names:` header documents (classes bring their methods)."""
    out: set[str] = set()
    wanted = set(names)
    for e in lines():
        cls = e.key.split(".", 1)[0] if "." in e.key and not e.key.startswith(".") else None
        if e.key in wanted:
            out.add(e.key)
        elif cls is not None and (cls in wanted or any(NAME_BRINGS.get(n) == cls for n in wanted)):
            out.add(e.key)
    if "look" in wanted:
        out.add("look")
    return out


_HEAD = (
    "# Compact Reference\n\n"
    "One line per call: positional arguments, then the main keywords after `*` (`=` gives a short default, "
    "`…` means more keywords exist), then what it returns. `shape.` is a method of a `Part` and a `Group`; "
    "Sockets, Colliders and blob shapes also take `.at`, `.place`, `.move`, `.turn` and `.mirrored`. Every "
    "call that makes a part also takes `name=`. Sizes are metres and angles degrees; a name ending in "
    "`_mm` is millimetres.\n"
)


@lru_cache(maxsize=1)
def homes() -> dict[str, str]:
    """Each entry's chapter: the one whose `names:` header documents it (`core` for none)."""
    from meshwright import _guides as g

    out: dict[str, str] = {}
    for t in (g.CORE, *g.CHAPTERS):
        for k in sorted(keys_for(g.names(t))):
            out.setdefault(k, t)
    return out


def reference_text(keys: set[str] | None = None, *, most_used: bool = True) -> str:
    """The reference: every call, or only the entries in `keys` (see `keys_for`).

    The most used calls come first (all of them, whatever `keys` says, when `most_used`), then the
    rest grouped by the chapter that documents them, in the guide's order."""
    from meshwright import _guides as g

    by_key = {e.key: e for e in lines()}
    first = [by_key[k] for k in MOST_USED if k in by_key and (most_used or keys is None or k in keys)]
    taken = {e.key for e in first}
    rest = [e for e in lines() if (keys is None or e.key in keys) and e.key not in taken]
    out = [_HEAD, "\n**Most used**\n\n", *(_item(e) for e in first)]
    home = homes()
    for t in (g.CORE, *g.CHAPTERS):
        entries = [e for e in rest if home.get(e.key, g.CORE) == t]
        if entries:
            out.append(f"\n**{t}**\n\n")
            out.extend(_item(e) for e in entries)
    return "".join(out)


# Slice 39c: a few words after a line where alpha testers lost a build to what the signature hides.
NOTES: dict[str, str] = {
    "box": "`bevel` or `wall`, not both",
    "cylinder": "8 to 48 sides by radius unless `detail=` or `sides=` sets them",  # slice 39c, round 2: was 8
    "material": '`base` is a material name (`"oak"`, `"steel"`), not a colour (that is `tint=`); `glow=` '
    "with `glow_strength=` emits",
    "cone": "a blob shape: put it inside `mw.blob(...)`, which takes `color` and `name`",
    "blob": "keeps its shapes where they are (not centred)",
    "collider": "a Group is merged into one Part first",
    "helix": "`center` is the bottom of the coil",
}


def _item(e: Entry) -> str:
    note = NOTES.get(e.key)
    return f"- {e.line()}: {note}\n" if note else f"- {e.line()}\n"


def used_keys(names: list[str] | set[str], text: str) -> set[str]:
    """The entries `names` document whose call `text` mentions (`.name` or `` `name ``): a pack's reference."""
    allowed = keys_for(names)
    out = set(EVERY_PACK)
    for e in lines():
        if e.key in allowed and re.search(_use_pattern(e), text):
            out.add(e.key)
    return out


def _use_pattern(e: Entry) -> str:
    """How a text calls an entry: `mw.rock`, `mw.rig.humanoid`, or a method as `.seat(` or `` `.seat` ``."""
    name = re.escape(e.name)
    if e.owner == "":
        return r"\bmw\." + name + r"\b"
    if e.owner.startswith("mw."):
        return r"\b" + re.escape(e.owner.split(".", 1)[1]) + r"\." + name + r"\b"
    return r"\." + name + r"(?:\(|`)"


# Calls every pack's reference carries besides the most used: those the core's list names (an
# example may use them in any pack; tests/test_slice36_packs.py's _CORE_CALLS_ALLOWED).
EVERY_PACK: tuple[str, ...] = ("path", ".hinge", "socket")

# The calls every pack's reference starts with (the core's "most used calls" that every purpose needs).
MOST_USED: tuple[str, ...] = (
    "box", "cylinder", "lathe", "asset", "group", ".place", ".at", ".move", ".turn", ".seat", ".flush",
    "palette", "material", ".mirrored", ".repeat", ".around", "merge", "library", "Library.part",
    "Library.asset", "Asset.group", "expect_contact", "allow",
)
