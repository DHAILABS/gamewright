"""The house style (slice 37): a game's look, palette and budgets, set once in a short interview.

A house style is a versioned file, `house_style.json`, saved beside the scripts (pictures in a
`house_style/` folder next to it), or a library entry of kind `"house_style"` for the hosted
service. It holds:

- `name`, `version` (1 on the first save, one more on each save over it) and `words` for critics;
- `look`: the full look, every dial including the shape dials (the canonical look JSON);
- `palette`: up to 12 named colours, each with a role (`primary`, `accent`, `wood`, `metal`, ...);
- `budgets`: triangles and texture size by kind of asset (`small`, `prop`, `large`, `character`);
- `pictures`: the interview's sheets, the reference strip and any game screenshots.

Building with it: a script that sets neither `look=` nor `style=` on `mw.asset` gets the house
style's look as its `look=` (so the build is the very build `look=` of those dials gives); a script
that sets its own keeps it and the report says so. `mw.house("accent")` gives a palette colour by
name or role. The report gains `house_style` and, when a colour is far from every palette colour or
the script overrides the look, the advice warning `house_style_drift`.

Names (they do not collide with `style=`, which means a preset or the neutral export): "house
style", `house_style.json`, `--house-style`, `mw.house(...)`, `mw.house_palette()`,
`mw.palette_from_image(...)`, `mw.house_style_check(...)`, the MCP tools `house_style` and
`house_style_check`, and `meshwright house-style <step>` on the command line.
"""

from __future__ import annotations

import base64
import datetime
import json
import math
import re
import shutil
import struct
import tempfile
from pathlib import Path
from typing import Any, Mapping, Sequence

FILE_NAME = "house_style.json"
PICTURES_DIR = "house_style"
FORMAT = "meshwright.house_style"
FORMAT_VERSION = 1
LIBRARY_KIND = "house_style"
MAX_COLORS = 12
# ΔE (CIE76, in Lab) beyond which a material colour counts as off the palette. About 2.3 is a
# just-noticeable difference; the shades a palette colour takes on one asset (a darker stave, a
# lighter lid) stay within about 8; a different colour family (brown to green, steel to brass)
# is 20 or more. 12 passes the first and catches the second. See the slice's NOTES.
DRIFT_DELTA_E = 12.0
DEFAULT_LOOKS = ("toon", "clean_toy", "storybook", "painted", "gritty", "realistic")
DEFAULT_TUNE_DIALS = ("realism", "chunkiness", "softness")
MAX_TUNE_DIALS = 3
SUGGESTED_ROLES = (
    "primary", "secondary", "accent", "wood", "metal", "stone", "foliage", "cloth",
    "leather", "skin", "glass", "ground", "trim", "dark", "light",
)
DEFAULT_BUDGETS: dict[str, dict[str, int]] = {
    "small": {"triangles": 2000, "texture_size": 512},
    "prop": {"triangles": 20000, "texture_size": 1024},
    "large": {"triangles": 60000, "texture_size": 2048},
    "character": {"triangles": 30000, "texture_size": 2048},
}
_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
_COLOR_NAME_RE = re.compile(r"^[a-z][a-z0-9_]*$")
_HEX_RE = re.compile(r"^#?([0-9a-fA-F]{6})$")


class HouseStyleError(ValueError):
    """A house style that cannot be read, found or used."""


# ---------------------------------------------------------------------------------------------
# Colour
# ---------------------------------------------------------------------------------------------


def _hex(value: Any) -> str:
    raw = getattr(value, "hex", value)
    m = _HEX_RE.match(str(raw).strip())
    if not m:
        raise HouseStyleError(f"house style: {value!r} is not a colour; expected '#rrggbb'")
    return "#" + m.group(1).lower()


def _lin(c: float) -> float:
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _lab_f(t: float) -> float:
    d = 6.0 / 29.0
    return t ** (1.0 / 3.0) if t > d**3 else t / (3 * d * d) + 4.0 / 29.0


def hex_to_lab(hex_color: str) -> tuple[float, float, float]:
    """sRGB `#rrggbb` to CIE Lab (D65)."""
    h = _hex(hex_color)
    r, g, b = (_lin(int(h[i : i + 2], 16) / 255.0) for i in (1, 3, 5))
    x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047
    y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b
    z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883
    fx, fy, fz = _lab_f(x), _lab_f(y), _lab_f(z)
    return (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))


def delta_e(a: str, b: str) -> float:
    """CIE76 ΔE between two `#rrggbb` colours, rounded to 0.1."""
    la, lb = hex_to_lab(a), hex_to_lab(b)
    return round(math.sqrt(sum((p - q) ** 2 for p, q in zip(la, lb))), 1)


def guess_role(hex_color: str) -> str:
    """A first guess at a colour's role from its Lab colour (the user renames it if wrong)."""
    lab_l, a, b = hex_to_lab(hex_color)
    chroma = math.hypot(a, b)
    hue = math.degrees(math.atan2(b, a)) % 360.0
    if chroma < 12.0:
        if lab_l < 30.0:
            return "dark"
        if lab_l > 80.0:
            return "light"
        return "stone" if lab_l < 60.0 else "metal"
    if 20.0 <= hue < 95.0:
        return "wood" if lab_l < 62.0 and chroma < 45.0 else "accent"
    if 95.0 <= hue < 170.0:
        return "foliage"
    if 170.0 <= hue < 300.0:
        return "cloth"
    return "accent"


def _role_from_name(name: str) -> str | None:
    n = name.lower()
    table = (
        (("oak", "wood", "plank", "stave", "pine", "bark", "timber", "lid"), "wood"),
        (("iron", "steel", "metal", "brass", "gold", "copper", "bronze", "silver", "hoop", "nail", "rivet", "band", "lock", "hinge", "latch", "chain"), "metal"),
        (("stone", "rock", "slate", "granite", "brick", "marble"), "stone"),
        (("leaf", "moss", "grass", "foliage", "fern", "needle"), "foliage"),
        (("cloth", "linen", "wool", "fabric", "rope", "canvas", "cushion"), "cloth"),
        (("leather", "strap", "hide"), "leather"),
        (("glass", "crystal"), "glass"),
        (("skin", "flesh"), "skin"),
    )
    for keys, role in table:
        if any(k in n for k in keys):
            return role
    return None


def _clean_color_name(raw: str) -> str:
    s = re.sub(r"[^a-z0-9_]+", "_", str(raw).strip().lower()).strip("_")
    if not s or not s[0].isalpha():
        s = "c_" + s if s else "c"
    return s


def normalize_palette(colors: Sequence[Any]) -> list[dict[str, Any]]:
    """A palette from hex strings or `{"name", "role", "hex", "share"?}` dicts: at most 12, names
    unique (lowercase words), roles given or guessed."""
    if not isinstance(colors, (list, tuple)):
        raise HouseStyleError("palette: expected a list of colours")
    if len(colors) == 0:
        raise HouseStyleError("palette: give at least one colour")
    if len(colors) > MAX_COLORS:
        raise HouseStyleError(f"palette: at most {MAX_COLORS} colours (got {len(colors)})")
    out: list[dict[str, Any]] = []
    used: set[str] = set()
    for item in colors:
        if isinstance(item, Mapping):
            hx = _hex(item.get("hex") or item.get("color") or "")
            role = str(item.get("role") or "").strip().lower() or None
            name = str(item.get("name") or "").strip()
            share = item.get("share")
        else:
            hx = _hex(item)
            role, name, share = None, "", None
        if role is None and name and _clean_color_name(name) in SUGGESTED_ROLES:
            role = _clean_color_name(name)
        if role is None:
            role = (_role_from_name(name) if name else None) or guess_role(hx)
        role = _clean_color_name(role)
        base = _clean_color_name(name) if name else role
        cand, n = base, 2
        while cand in used:
            cand, n = f"{base}_{n}", n + 1
        used.add(cand)
        entry: dict[str, Any] = {"name": cand, "role": role, "hex": hx}
        if isinstance(share, (int, float)) and not isinstance(share, bool):
            entry["share"] = round(float(share), 3)
        out.append(entry)
    return out


def palette_from_image(
    image: str | Path | bytes | None = None,
    *,
    data: str | bytes | None = None,
    colors: int = 8,
    seed: int = 0,
) -> list[dict[str, Any]]:
    """The main colours of a picture (a game screenshot): k-means in Lab, seeded, at most 12.

    Give a PNG or JPEG as a path or bytes (`image`), or base64 text or bytes (`data`). Returns
    `[{"name", "role", "hex", "share"}]`, largest share first; shares are fractions of the picture
    (three decimals), roles a first guess. The same picture and seed give the same palette on any
    machine.
    """
    from meshwright._core import _palette_from_image

    raw = _image_bytes(image, data)
    if isinstance(colors, bool) or not isinstance(colors, int) or not 1 <= colors <= MAX_COLORS:
        raise HouseStyleError(f"palette_from_image: colors must be 1 to {MAX_COLORS}")
    swatches = _palette_from_image(raw, int(colors), int(seed))
    return normalize_palette(
        [{"hex": hx, "share": permille / 1000.0, "role": guess_role(hx)} for hx, permille, _lab in swatches]
    )


def _image_bytes(image: str | Path | bytes | None, data: str | bytes | None) -> bytes:
    if data is not None:
        if isinstance(data, bytes):
            return data
        txt = str(data).strip()
        if txt.startswith("data:") and "," in txt:
            txt = txt.split(",", 1)[1]
        try:
            return base64.b64decode(txt, validate=True)
        except ValueError as exc:
            raise HouseStyleError(f"image data: not base64 ({exc})") from None
    if isinstance(image, bytes):
        return image
    if image is None:
        raise HouseStyleError("give a picture: a path, or its bytes as data")
    p = Path(image)
    if not p.is_file():
        raise HouseStyleError(f"picture not found: {p}")
    return p.read_bytes()


# ---------------------------------------------------------------------------------------------
# The house style itself
# ---------------------------------------------------------------------------------------------


def _canonical_look(spec: Any) -> dict[str, Any]:
    from meshwright._looks import look_to_json

    try:
        return json.loads(look_to_json(spec))
    except (ValueError, TypeError) as exc:
        raise HouseStyleError(f"house style look: {exc}") from None


def normalize_budgets(budgets: Mapping[str, Any] | None) -> dict[str, dict[str, int]]:
    out = {k: dict(v) for k, v in DEFAULT_BUDGETS.items()}
    for kind, spec in (budgets or {}).items():
        k = _clean_color_name(kind)
        if not isinstance(spec, Mapping):
            raise HouseStyleError(f"budgets[{kind!r}]: expected {{'triangles': N, 'texture_size': N}}")
        cur = out.setdefault(k, {"triangles": 5000, "texture_size": 512})
        for key in ("triangles", "texture_size"):
            if key in spec:
                v = spec[key]
                if isinstance(v, bool) or not isinstance(v, int) or v <= 0:
                    raise HouseStyleError(f"budgets[{kind!r}][{key!r}]: expected a positive whole number")
                cur[key] = int(v)
    return out


class HouseStyle:
    """A house style: name, version, words, look, palette, budgets and pictures."""

    def __init__(
        self,
        name: str,
        look: Any,
        palette: Sequence[Any],
        *,
        words: str = "",
        budgets: Mapping[str, Any] | None = None,
        version: int = 1,
        pictures: Mapping[str, Any] | None = None,
        drift_delta_e: float = DRIFT_DELTA_E,
        materials: str | None = None,
        texel_density: float | None = None,
    ) -> None:
        if not isinstance(name, str) or not _NAME_RE.match(name.strip()):
            raise HouseStyleError(
                f"house style name {name!r}: use letters, digits, '_' or '-', starting with a letter or digit"
            )
        self.name = name.strip()
        self.look = _canonical_look(look)
        self.palette = normalize_palette(list(palette))
        self.words = str(words or "").strip()
        self.budgets = normalize_budgets(budgets)
        if isinstance(version, bool) or not isinstance(version, int) or version < 1:
            raise HouseStyleError("house style version: expected a whole number from 1")
        self.version = int(version)
        self.pictures: dict[str, Any] = dict(pictures or {})
        self.drift_delta_e = float(drift_delta_e)
        if materials is not None:
            m_norm = str(materials).strip().lower()
            if m_norm not in ("atlas", "tiled"):
                raise HouseStyleError(
                    f"house style materials: invalid mode {materials!r}; expected 'atlas' or 'tiled'"
                )
            self.materials: str | None = m_norm
        else:
            self.materials = None
        if texel_density is not None:
            if isinstance(texel_density, bool) or not isinstance(texel_density, (int, float)):
                raise HouseStyleError(
                    f"house style texel_density: expected a positive number, got {texel_density!r}"
                )
            td = float(texel_density)
            if not math.isfinite(td) or td <= 0.0:
                raise HouseStyleError(
                    f"house style texel_density: invalid value {texel_density!r}; must be > 0"
                )
            self.texel_density: float | None = td
        else:
            self.texel_density = None
        self.source: str | None = None
        self.folder: Path | None = None

    # -- serialisation ----------------------------------------------------------------------

    def to_dict(self) -> dict[str, Any]:
        out: dict[str, Any] = {
            "format": FORMAT,
            "format_version": FORMAT_VERSION,
            "name": self.name,
            "version": self.version,
            "words": self.words,
            "look": self.look,
            "palette": [dict(c) for c in self.palette],
            "budgets": {k: dict(v) for k, v in self.budgets.items()},
            "drift_delta_e": self.drift_delta_e,
            "pictures": dict(self.pictures),
        }
        if self.materials is not None:
            out["materials"] = self.materials
        if self.texel_density is not None:
            out["texel_density"] = self.texel_density
        return out

    def to_json(self) -> str:
        return json.dumps(self.to_dict(), indent=2) + "\n"

    @classmethod
    def from_dict(cls, raw: Mapping[str, Any]) -> "HouseStyle":
        if not isinstance(raw, Mapping):
            raise HouseStyleError("house style: expected a JSON object")
        if raw.get("format") not in (None, FORMAT):
            raise HouseStyleError(f"house style: format {raw.get('format')!r} is not {FORMAT!r}")
        fv = raw.get("format_version", FORMAT_VERSION)
        if isinstance(fv, int) and fv > FORMAT_VERSION:
            raise HouseStyleError(
                f"house style: format_version {fv} is newer than this engine's {FORMAT_VERSION}; update meshwright"
            )
        for key in ("name", "look", "palette"):
            if key not in raw:
                raise HouseStyleError(f"house style: missing {key!r}")
        return cls(
            str(raw["name"]),
            raw["look"],
            raw["palette"],
            words=str(raw.get("words") or ""),
            budgets=raw.get("budgets"),
            version=int(raw.get("version", 1)),
            pictures=raw.get("pictures") if isinstance(raw.get("pictures"), Mapping) else None,
            drift_delta_e=float(raw.get("drift_delta_e", DRIFT_DELTA_E)),
            materials=raw.get("materials"),
            texel_density=raw.get("texel_density"),
        )

    @classmethod
    def load(cls, path: str | Path) -> "HouseStyle":
        p = Path(path)
        if p.is_dir():
            p = p / FILE_NAME
        try:
            raw = json.loads(p.read_text(encoding="utf-8"))
        except FileNotFoundError:
            raise HouseStyleError(f"house style: file not found: {p}") from None
        except (OSError, json.JSONDecodeError) as exc:
            raise HouseStyleError(f"house style: cannot read {p}: {exc}") from None
        hs = cls.from_dict(raw)
        hs.source = str(p.resolve())
        hs.folder = p.resolve().parent
        return hs

    def save(self, path: str | Path) -> Path:
        p = Path(path)
        if p.is_dir() or p.suffix.lower() != ".json":
            p = p / FILE_NAME
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(self.to_json(), encoding="utf-8")
        self.source = str(p.resolve())
        self.folder = p.resolve().parent
        return p

    # -- use ----------------------------------------------------------------------------------

    def look_json(self) -> str:
        return json.dumps(self.look, separators=(",", ":"))

    def look_obj(self) -> Any:
        from meshwright._core import _look_from_json

        return _look_from_json(self.look_json())

    def find_color(self, key: str) -> dict[str, Any]:
        k = str(key).strip().lower()
        if k.startswith("house:"):
            k = k[6:]
        for c in self.palette:
            if c["name"] == k:
                return c
        for c in self.palette:
            if c["role"] == k:
                return c
        names = ", ".join(f"{c['name']} ({c['role']})" for c in self.palette)
        raise HouseStyleError(f"house: no colour or role {key!r} in house style {self.name!r}; it has {names}")

    def picture_path(self, kind: str) -> Path | None:
        rel = self.pictures.get(kind)
        if not isinstance(rel, str) or self.folder is None:
            return None
        p = (self.folder / rel).resolve()
        return p if p.is_file() else None


# ---------------------------------------------------------------------------------------------
# Finding the house style for a build
# ---------------------------------------------------------------------------------------------

_EXPLICIT: HouseStyle | None = None
_DISABLED = False
_ASSETS: list[tuple[Any, dict[str, Any]]] = []
_CACHE: dict[str, tuple[float, HouseStyle]] = {}


def set_active(hs: HouseStyle | None, *, disabled: bool = False) -> None:
    """Set the build's house style explicitly (`--house-style`), or turn finding one off."""
    global _EXPLICIT, _DISABLED
    _EXPLICIT = hs
    _DISABLED = bool(disabled)
    _ASSETS.clear()


def _beside(script_dir: Path | None) -> HouseStyle | None:
    if script_dir is None:
        return None
    p = Path(script_dir) / FILE_NAME
    if not p.is_file():
        return None
    key = str(p.resolve())
    mtime = p.stat().st_mtime
    hit = _CACHE.get(key)
    if hit is not None and hit[0] == mtime:
        return hit[1]
    hs = HouseStyle.load(p)
    _CACHE[key] = (mtime, hs)
    return hs


def active() -> HouseStyle | None:
    """The house style in force: the one given with `--house-style`, else `house_style.json`
    beside the script being built, else None."""
    if _DISABLED:
        return None
    if _EXPLICIT is not None:
        return _EXPLICIT
    import meshwright as mw

    return _beside(getattr(mw, "_SCRIPT_DIR", None))


def resolve(spec: str | None, *, script_path: str | Path | None = None, library_dir: str | Path | None = None) -> HouseStyle | None:
    """`--house-style SPEC`: `none` turns it off; a file or folder; else a library entry's name."""
    if spec is None:
        return _beside(Path(script_path).resolve().parent) if script_path is not None else None
    s = str(spec).strip()
    if s.lower() in ("none", "off", "no"):
        return None
    p = Path(s)
    if p.is_file() or (p.is_dir() and (p / FILE_NAME).is_file()):
        return HouseStyle.load(p)
    from meshwright._library import resolve_library_dir

    lib = resolve_library_dir(library_dir)
    if lib is not None and _NAME_RE.match(s):
        entry = lib / s / FILE_NAME
        if entry.is_file():
            return HouseStyle.load(entry)
    where = f" or in the library {lib}" if lib is not None else ""
    raise HouseStyleError(f"house style {s!r} not found as a file{where}; save one with the interview's save step")


def note_asset(asset: Any, kwargs: Mapping[str, Any]) -> dict[str, Any] | None:
    """Called by `mw.asset`: give the house look, materials and texel_density to a script that
    sets none of its own, and remember which assets set their own. Returns kwargs to use (or None
    to leave them)."""
    hs = active()
    if hs is None:
        return None
    own_look = kwargs.get("look") is not None
    own_style = kwargs.get("style") is not None
    own_painted = kwargs.get("painted") is not None
    own_materials = kwargs.get("materials") is not None
    own_texel_density = kwargs.get("texel_density") is not None
    info = {
        "own_look": own_look,
        "own_style": own_style,
        "own_painted": own_painted,
        "own_materials": own_materials,
        "own_texel_density": own_texel_density,
        "look": kwargs.get("look"),
        "style": kwargs.get("style"),
        "painted": kwargs.get("painted"),
        "materials": kwargs.get("materials"),
        "texel_density": kwargs.get("texel_density"),
    }
    new_kwargs: dict[str, Any] | None = None

    def _mut() -> dict[str, Any]:
        nonlocal new_kwargs
        if new_kwargs is None:
            new_kwargs = dict(kwargs)
        return new_kwargs

    if not own_look and not own_style:
        if own_painted:
            # Slice 73: a script's own `painted=mw.painted(lit=False)` overrides the house style's
            # `lit` setting while preserving the rest of the house look.
            painted_obj = kwargs["painted"]
            lk_dict = dict(hs.look)
            if hasattr(painted_obj, "lit"):
                p_lit = bool(painted_obj.lit)
                lk_dict["painted_lit"] = p_lit
                if not p_lit and lk_dict.get("preset") == "painted":
                    lk_dict["light"] = 1.0
                elif p_lit and lk_dict.get("light", 1.0) >= 0.85:
                    lk_dict["light"] = 0.80
            if hasattr(painted_obj, "warmth"):
                lk_dict["warmth"] = float(painted_obj.warmth)
            if hasattr(painted_obj, "edges"):
                lk_dict["edges"] = float(painted_obj.edges)
            if hasattr(painted_obj, "strokes"):
                lk_dict["strokes"] = float(painted_obj.strokes)
            if hasattr(painted_obj, "light"):
                lk_dict["light_dir"] = str(painted_obj.light)
            from meshwright._core import _look_from_json

            _mut()["look"] = _look_from_json(json.dumps(lk_dict, separators=(",", ":")))
        else:
            _mut()["look"] = hs.look_obj()

    if hs.materials is not None and not own_materials:
        _mut()["materials"] = hs.materials
    if hs.texel_density is not None and not own_texel_density:
        _mut()["texel_density"] = hs.texel_density

    return {"info": info, "kwargs": new_kwargs}


def remember(asset: Any, info: Mapping[str, Any]) -> None:
    _ASSETS.append((asset, dict(info)))
    del _ASSETS[:-64]


def info_for(asset: Any) -> dict[str, Any] | None:
    for a, info in reversed(_ASSETS):
        if a is asset:
            return info
    return None


def house(key: str) -> Any:
    """A colour of the house style by name or role: `color=mw.house("accent")`.

    Raises a clear error when no house style is in force (none beside the script and no
    `--house-style`)."""
    import meshwright as mw

    hs = active()
    if hs is None:
        raise HouseStyleError(
            f"house({key!r}): no house style; save one beside the script (house_style.json, the interview's "
            "save step) or build with --house-style NAME"
        )
    c = hs.find_color(key)
    return mw.palette({c["name"]: c["hex"]}).colors[c["name"]]


def house_palette() -> Any:
    """The house style's palette as a `mw.Palette`, by colour name (and by role, for each role's
    first colour)."""
    import meshwright as mw

    hs = active()
    if hs is None:
        raise HouseStyleError("house_palette(): no house style; save one beside the script or build with --house-style NAME")
    entries: dict[str, str] = {c["name"]: c["hex"] for c in hs.palette}
    for c in hs.palette:
        entries.setdefault(c["role"], c["hex"])
    return mw.palette(entries)


# ---------------------------------------------------------------------------------------------
# The report's `house_style` entry and the drift warning
# ---------------------------------------------------------------------------------------------

_DIAL_SKIP = ("broad", "light_dir", "outline_color", "key", "shadow", "pipeline")


def look_overrides(script_look: Mapping[str, Any], house_look: Mapping[str, Any]) -> dict[str, dict[str, Any]]:
    """The dials where `script_look` differs from the house look."""
    out: dict[str, dict[str, Any]] = {}
    keys = sorted(set(script_look) | set(house_look))
    for k in keys:
        if k in ("broad",):
            continue
        a = script_look.get(k)
        b = house_look.get(k)
        if k in ("chunkiness", "softness", "wobble", "faceting", "detail_scale"):
            a = 0.0 if a is None else a
            b = 0.0 if b is None else b
        if isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool):
            if abs(float(a) - float(b)) > 1e-4:
                out[k] = {"script": a, "house": b}
        elif a != b and not (k in _DIAL_SKIP and (a is None or b is None)):
            out[k] = {"script": a, "house": b}
    return out


def _report_colors(report: Mapping[str, Any]) -> dict[str, dict[str, Any]]:
    seen: dict[str, dict[str, Any]] = {}
    for part in report.get("parts") or []:
        cols = part.get("colors") if isinstance(part.get("colors"), list) and part.get("colors") else [part.get("color")]
        for col in cols:
            if not isinstance(col, Mapping) or not isinstance(col.get("hex"), str):
                continue
            hx = col["hex"].lower()
            e = seen.setdefault(hx, {"hex": hx, "name": col.get("name"), "parts": []})
            pname = part.get("name")
            if pname and pname not in e["parts"] and len(e["parts"]) < 8:
                e["parts"].append(pname)
    return seen


def asset_kind(report: Mapping[str, Any]) -> str:
    """Which budget an asset falls under: `character` (a skeleton), else by its longest side:
    `small` up to 0.5 m, `prop` up to 3 m, `large` beyond."""
    if report.get("rig"):
        return "character"
    size = report.get("size_m")
    vals = list(size.values()) if isinstance(size, Mapping) else (list(size) if isinstance(size, (list, tuple)) else [])
    longest = max((float(v) for v in vals if isinstance(v, (int, float))), default=0.0)
    if longest <= 0.5:
        return "small"
    if longest <= 3.0:
        return "prop"
    return "large"


def report_entry(
    hs: HouseStyle,
    report: Mapping[str, Any],
    *,
    info: Mapping[str, Any] | None = None,
    command_line: str | None = None,
    hosted: bool = False,
) -> tuple[dict[str, Any], dict[str, Any] | None]:
    """`report["house_style"]` and the `house_style_drift` warning (or None) for a build."""
    colors = []
    for hx, e in _report_colors(report).items():
        best = min(hs.palette, key=lambda c: (delta_e(hx, c["hex"]), c["name"]))
        de = delta_e(hx, best["hex"])
        colors.append(
            {
                "hex": hx,
                "name": e["name"],
                "parts": e["parts"],
                "nearest": best["name"],
                "role": best["role"],
                "nearest_hex": best["hex"],
                "delta_e": de,
                "off_palette": de > hs.drift_delta_e,
            }
        )
    colors.sort(key=lambda c: (-c["delta_e"], c["hex"]))
    look_from = "house style"
    overrides: dict[str, dict[str, Any]] = {}
    script_look: dict[str, Any] | None = None
    if command_line is not None:
        look_from = command_line
    elif info is not None and (info.get("own_look") or info.get("own_style")):
        look_from = "script"
        if info.get("own_look"):
            lk = info.get("look")
            try:
                script_look = json.loads(lk.to_json()) if hasattr(lk, "to_json") else _canonical_look(lk)
            except (ValueError, TypeError, HouseStyleError):
                script_look = None
        else:
            st = str(info.get("style"))
            if st.strip().lower() == "neutral":
                overrides = {"style": {"script": "neutral", "house": hs.look.get("preset")}}
            else:
                try:
                    script_look = _canonical_look(st)
                except HouseStyleError:
                    script_look = None
        if script_look is not None:
            overrides = look_overrides(script_look, hs.look)
    elif report.get("look") is None:
        look_from = "none"
    kind = asset_kind(report)
    limits = hs.budgets.get(kind) or DEFAULT_BUDGETS["prop"]
    tex = int((report.get("atlas") or {}).get("size") or 0)
    if tex == 0 and isinstance(report.get("tiled"), Mapping):
        tiled_rep = report["tiled"]
        tile_max = max(
            (max(int(p) for p in t.get("pixels") or (0, 0)) for t in tiled_rep.get("tiles") or ()),
            default=0,
        )
        ov_sz = int((tiled_rep.get("overlay") or {}).get("size") or 0)
        tex = max(tile_max, ov_sz)
    tris = int(report.get("triangles") or 0)
    budget = {
        "kind": kind,
        "triangles": tris,
        "triangles_limit": limits["triangles"],
        "texture_size": tex,
        "texture_size_limit": limits["texture_size"],
        "over": tris > limits["triangles"] or tex > limits["texture_size"],
    }
    off = [c for c in colors if c["off_palette"]]
    entry: dict[str, Any] = {
        "name": hs.name,
        "version": hs.version,
        "words": hs.words,
        "source": ("library:" + hs.name) if hosted or hs.source is None else hs.source,
        "look_from": look_from,
        "applied": look_from == "house style",
        "overrides": overrides,
        "colors": colors,
        "max_delta_e": max((c["delta_e"] for c in colors), default=0.0),
        "drift_delta_e": hs.drift_delta_e,
        "off_palette": [c["hex"] for c in off],
        "budget": budget,
    }
    warning = None
    reasons: list[str] = []
    if off:
        shown = ", ".join(
            f"{c['hex']} on {'/'.join(c['parts'][:3]) or '?'} (ΔE {c['delta_e']:g} from {c['nearest']})" for c in off[:4]
        )
        more = f" and {len(off) - 4} more" if len(off) > 4 else ""
        reasons.append(f"{len(off)} colour(s) off the palette: {shown}{more}; use mw.house('<role>')")
    if look_from == "script" and (overrides or info and info.get("own_style")):
        pre = overrides.get("preset") or overrides.get("style")
        dial_names = sorted(k for k in overrides if k not in ("preset", "style"))
        what = f"{pre['script']!r} instead of {pre['house']!r}" if pre else "its own dials"
        if dial_names:
            what += f"; {len(dial_names)} dial(s) differ: " + ", ".join(dial_names[:6]) + ("..." if len(dial_names) > 6 else "")
        reasons.append(f"the script sets its own look ({what}); drop look=/style= to use the house look")
    if reasons:
        warning = {
            "code": "house_style_drift",
            "class": "advice",
            "message": f"house style {hs.name!r} v{hs.version}: " + "; ".join(reasons) + ".",
            "house_style": hs.name,
            "off_palette": [c["hex"] for c in off],
            "overrides": sorted(overrides),
        }
    return entry, warning


def apply_to_report(report: dict[str, Any], hs: HouseStyle, *, info: Mapping[str, Any] | None, command_line: str | None, hosted: bool = False) -> None:
    """Add `house_style` and any drift warning to a build report (in place)."""
    entry, warning = report_entry(hs, report, info=info, command_line=command_line, hosted=hosted)
    report["house_style"] = entry
    if warning is not None:
        report.setdefault("warnings", []).append(warning)
        report["clean"] = False


# ---------------------------------------------------------------------------------------------
# Pictures
# ---------------------------------------------------------------------------------------------


def _png_size(data: bytes) -> tuple[int, int]:
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        w, h = struct.unpack(">II", data[16:24])
        return int(w), int(h)
    # JPEG: walk the markers to a start-of-frame.
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            i += 1
            continue
        marker = data[i + 1]
        seg = struct.unpack(">H", data[i + 2 : i + 4])[0]
        if marker in (0xC0, 0xC1, 0xC2):
            h, w = struct.unpack(">HH", data[i + 5 : i + 9])
            return int(w), int(h)
        i += 2 + seg
    raise HouseStyleError("picture: cannot read its size")


def _board(width: int, height: int, ops: list[dict[str, Any]], images: list[bytes]) -> bytes:
    from meshwright._core import _compose_board

    spec = {"width": int(width), "height": int(height), "background": "#ecedf0", "ops": ops}
    return bytes(_compose_board(json.dumps(spec), images))


def _text(x: int, y: int, text: str, scale: int = 1, color: str = "#181a20") -> dict[str, Any]:
    # The bitmap font has no ΔE: write dE.
    return {"op": "text", "x": x, "y": y, "text": text.replace("Δ", "d"), "scale": scale, "color": color}


def _title_band(width: int, title: str, subtitle: str) -> tuple[list[dict[str, Any]], int]:
    ops = [
        {"op": "rect", "x": 0, "y": 0, "w": width, "h": 44, "color": "#22252c"},
        _text(10, 8, title, 2, "#f0f2f5"),
        _text(10, 30, subtitle[: max(10, width // 8 - 2)], 1, "#c8ccd4"),
    ]
    return ops, 44


def _swatch_ops(palette: Sequence[Mapping[str, Any]], x0: int, y0: int, width: int) -> tuple[list[dict[str, Any]], int]:
    """Swatches in a row of up to 6 per line, each with name, role, hex and share."""
    ops: list[dict[str, Any]] = []
    per = max(1, min(6, (width - 10) // 110))
    sw = max(60, (width - 10 * (per + 1)) // per)
    sh = 54
    for i, c in enumerate(palette):
        r, k = divmod(i, per)
        x = x0 + 10 + k * (sw + 10)
        y = y0 + 8 + r * (sh + 40)
        ops.append({"op": "rect", "x": x - 1, "y": y - 1, "w": sw + 2, "h": sh + 2, "color": "#55595f"})
        ops.append({"op": "rect", "x": x, "y": y, "w": sw, "h": sh, "color": c["hex"]})
        ops.append(_text(x, y + sh + 4, str(c["name"])[: sw // 8]))
        line2 = str(c["role"])
        if isinstance(c.get("share"), (int, float)):
            line2 = f"{c['role']} {round(100 * float(c['share']))}%"
        ops.append(_text(x, y + sh + 15, line2[: sw // 8], 1, "#4a4f58"))
        ops.append(_text(x, y + sh + 26, str(c["hex"])[: sw // 8], 1, "#4a4f58"))
    rows = max(1, math.ceil(len(palette) / per))
    return ops, 8 + rows * (sh + 40)


# ---------------------------------------------------------------------------------------------
# The interview
# ---------------------------------------------------------------------------------------------


def default_subject() -> Path | None:
    """The interview's reference asset: the loot chest from the examples, when installed."""
    here = Path(__file__).resolve()
    for root in (here.parents[2] if len(here.parents) > 2 else None, Path.cwd()):
        if root is None:
            continue
        p = root / "examples" / "loot_chest.py"
        if p.is_file():
            return p
    return None


def _subject_path(subject: str | None, work: Path, *, hosted: bool, library_dir: str | Path | None) -> Path | None:
    if subject is None or str(subject).strip() == "":
        return default_subject()
    s = str(subject)
    if "\n" in s or "def build" in s:
        p = work / "subject.py"
        p.write_text(s, encoding="utf-8")
        return p
    from meshwright._library import resolve_library_dir

    lib = resolve_library_dir(library_dir)
    if lib is not None and _NAME_RE.match(s.strip()) and (lib / s.strip() / "asset.py").is_file():
        return lib / s.strip() / "asset.py"
    if hosted:
        raise HouseStyleError(
            f"subject {s!r}: hosted, pass the script's text or a library entry's name, not a path"
        )
    p = Path(s)
    if not p.is_file():
        raise HouseStyleError(f"subject script not found: {p}")
    return p


def _load_subject(path: Path | None, seed: int) -> Any:
    if path is None:
        return None
    import meshwright as mw
    from meshwright._looks import _load_subject_asset

    prev = getattr(mw, "_SCRIPT_DIR", None)
    try:
        return _load_subject_asset(path, seed)
    finally:
        mw._set_script_dir(prev)
        mw._set_build_seed(0)


def _lab_png(
    cells: list[dict[str, Any]],
    rows: int,
    cols: int,
    *,
    subject_asset: Any,
    seed: int,
    cell_px: int,
    col_headers: list[str] | None = None,
    row_headers: list[str] | None = None,
) -> tuple[bytes, list[dict[str, Any]]]:
    from meshwright._core import _run_look_lab

    raw = _run_look_lab(
        json.dumps(cells),
        rows,
        cols,
        col_headers=col_headers,
        row_headers=row_headers,
        materials=["oak", "iron", "linen"],
        subject_asset=subject_asset,
        cell_px=int(cell_px),
        seed=int(seed),
    )
    return bytes(raw["png"]), json.loads(raw["cells_json"])


def _out_dir(out_dir: str | Path | None) -> Path:
    d = Path(out_dir) if out_dir is not None else Path.cwd() / "out" / "house_style"
    d.mkdir(parents=True, exist_ok=True)
    return d


def _file_ref(path: Path, out: Path, hosted: bool) -> str:
    return path.name if hosted else str(path)


def _finish(payload: dict[str, Any], out: Path, step: str, png: bytes, hosted: bool) -> dict[str, Any]:
    from meshwright._version import stamp

    png_path = out / f"house_style_{step}.png"
    json_path = out / f"house_style_{step}.json"
    png_path.write_bytes(png)
    payload["files"] = {"sheet": _file_ref(png_path, out, hosted), "json": _file_ref(json_path, out, hosted)}
    payload = stamp(payload)
    json_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return payload


def _compact(spec: Any) -> dict[str, Any]:
    """A short look spec to pass on to the next step: `{"preset": name, dial: value, ...}`."""
    if isinstance(spec, str):
        return {"preset": spec.strip()}
    if isinstance(spec, Mapping):
        return {str(k): v for k, v in spec.items() if k != "label"}
    if hasattr(spec, "to_json"):
        return json.loads(spec.to_json())
    raise HouseStyleError(f"look: expected a look name or a dial dict, got {type(spec).__name__}")


def interview_looks(
    *,
    subject: str | None = None,
    looks: Sequence[Any] | None = None,
    out_dir: str | Path | None = None,
    seed: int = 0,
    hosted: bool = False,
    library_dir: str | Path | None = None,
    cell_px: int = 256,
) -> dict[str, Any]:
    """Step 1, looks: one reference asset (the loot chest, or `subject`) in six looks across the
    catalogue, as one labelled sheet."""
    from meshwright._looks import coerce_to_look

    out = _out_dir(out_dir)
    chosen = list(looks) if looks is not None else list(DEFAULT_LOOKS)
    if not 2 <= len(chosen) <= 9:
        raise HouseStyleError("looks: give 2 to 9 looks to compare (six is the interview's default)")
    with tempfile.TemporaryDirectory(prefix="mw_house_") as tmp:
        spath = _subject_path(subject, Path(tmp), hosted=hosted, library_dir=library_dir)
        asset = _load_subject(spath, seed)
        cols = 3 if len(chosen) > 4 else len(chosen)
        rows = math.ceil(len(chosen) / cols)
        cells = []
        for i, spec in enumerate(chosen):
            lk = coerce_to_look(_compact(spec) if not isinstance(spec, str) else spec)
            label = spec if isinstance(spec, str) else str((spec.get("label") if isinstance(spec, Mapping) else None) or lk.preset)
            cells.append({"row": i // cols, "col": i % cols, "label": f"{i + 1}. {label}", "look": json.loads(lk.to_json())})
        lab, measured = _lab_png(cells, rows, cols, subject_asset=asset, seed=seed, cell_px=cell_px)
    lw, lh = _png_size(lab)
    ops, top = _title_band(lw, "1. Looks", "Which one is closest to your game? Pick one (or two to mix).")
    ops.append({"op": "image", "image": 0, "x": 0, "y": top, "w": lw, "h": lh})
    png = _board(lw, lh + top, ops, [lab])
    payload = {
        "ok": True,
        "step": "looks",
        "subject": "probe" if spath is None else ("library entry" if hosted else str(spath)),
        "cells": [
            {"n": i + 1, "label": c["label"].split(". ", 1)[1], "look": _compact(chosen[i]), "look_measured": m.get("look_measured")}
            for i, (c, m) in enumerate(zip(cells, measured))
        ],
        "ask": "Which look is closest to your game? Name a number, or two to mix (mw.look.mix).",
        "next": "tune with base= the chosen cell's look",
    }
    return _finish(payload, out, "looks", png, hosted)


def _dial_meta() -> dict[str, dict[str, Any]]:
    import meshwright as mw

    meta: dict[str, dict[str, Any]] = {}
    for d in mw.look.dials():
        meta[d["name"]] = {"min": float(d["min"]), "max": float(d["max"]), "kind": "fine"}
    for d in mw.look.shape_dials():
        meta[d["name"]] = {"min": float(d.get("min", 0.0)), "max": float(d.get("max", 1.0)), "kind": "shape"}
    for d in mw.look.broad_dials():
        meta[d["name"]] = {"min": float(d.get("min", 0.0)), "max": float(d.get("max", 1.0)), "kind": "broad"}
    return meta


def strip_values(dial: str, current: float | None, lo: float, hi: float) -> list[float]:
    """Five values of a dial for a tuning strip: around the current value when it has one, else
    the dial's whole range."""
    span = hi - lo
    if current is None:
        return [round(lo + span * i / 4.0, 3) for i in range(5)]
    step = span * 0.2
    start = min(max(current - 2 * step, lo), hi - 4 * step)
    vals = [round(start + step * i, 3) for i in range(5)]
    nearest = min(range(5), key=lambda i: abs(vals[i] - current))
    vals[nearest] = round(float(current), 3)
    return vals


def interview_tune(
    base: Any,
    *,
    dials: Sequence[str] | None = None,
    subject: str | None = None,
    out_dir: str | Path | None = None,
    seed: int = 0,
    hosted: bool = False,
    library_dir: str | Path | None = None,
    cell_px: int = 200,
) -> dict[str, Any]:
    """Step 2, tune: strips of two or three dials around the chosen look (`base`); each row is one
    dial, its first cell the look as chosen."""
    from meshwright._looks import coerce_to_look, look as mw_look

    out = _out_dir(out_dir)
    names = [str(d).strip().lower() for d in (dials if dials is not None else DEFAULT_TUNE_DIALS)]
    if not 1 <= len(names) <= MAX_TUNE_DIALS:
        raise HouseStyleError(f"tune: give 1 to {MAX_TUNE_DIALS} dials")
    meta = _dial_meta()
    for n in names:
        if n not in meta:
            raise HouseStyleError(f"tune: unknown dial {n!r}; try realism, age, stylise, chunkiness, softness, wobble")
    base_spec = _compact(base)
    base_look = coerce_to_look(base_spec)
    bd = json.loads(base_look.to_json())
    cells: list[dict[str, Any]] = []
    out_cells: list[dict[str, Any]] = []
    for r, n in enumerate(names):
        m = meta[n]
        if m["kind"] == "broad":
            cur = (bd.get("broad") or {}).get(n)
        elif m["kind"] == "shape":
            cur = float(bd.get(n, 0.0))
        else:
            cur = bd.get(n) if isinstance(bd.get(n), (int, float)) else None
        vals = strip_values(n, None if cur is None else float(cur), m["min"], m["max"])
        cells.append({"row": r, "col": 0, "label": "as chosen", "look": bd})
        out_cells.append({"cell": f"{n} as chosen", "dial": n, "value": cur, "look": base_spec})
        for c, v in enumerate(vals, start=1):
            lk = mw_look(base_look, **{n: v})
            cells.append({"row": r, "col": c, "label": f"{n} {v:g}", "look": json.loads(lk.to_json())})
            out_cells.append({"cell": f"{n} {v:g}", "dial": n, "value": v, "look": {**base_spec, n: v}})
    with tempfile.TemporaryDirectory(prefix="mw_house_") as tmp:
        spath = _subject_path(subject, Path(tmp), hosted=hosted, library_dir=library_dir)
        asset = _load_subject(spath, seed)
        lab, measured = _lab_png(cells, len(names), 6, subject_asset=asset, seed=seed, cell_px=cell_px, row_headers=names)
    for oc, m in zip(out_cells, measured):
        oc["look_measured"] = m.get("look_measured")
    lw, lh = _png_size(lab)
    ops, top = _title_band(lw, "2. Tune", "Which cell in each row is right? Keep 'as chosen' if none is better.")
    ops.append({"op": "image", "image": 0, "x": 0, "y": top, "w": lw, "h": lh})
    png = _board(lw, lh + top, ops, [lab])
    payload = {
        "ok": True,
        "step": "tune",
        "base": base_spec,
        "dials": names,
        "cells": out_cells,
        "ask": "For each row: which cell is right? Merge the picked values into the look; stop after three rounds.",
        "next": "tune again with the merged look as base (at most three rounds), then palette",
    }
    return _finish(payload, out, "tune", png, hosted)


def _palette_from_look(look_spec: Any, subject_path: Path | None, seed: int) -> list[dict[str, Any]]:
    """The reference asset's material colours (as the script wrote them), largest area first, near
    duplicates (ΔE < 6) merged, at most 12."""
    from meshwright._model import build_asset_artifacts
    from meshwright._looks import look_to_json

    asset = _load_subject(subject_path, seed)
    if asset is None:
        raise HouseStyleError("palette from a look needs a subject script (the loot chest is not installed here)")
    arts = build_asset_artifacts(asset, render="none", quality="draft", look_json=look_to_json(_compact(look_spec)))
    check = json.loads(arts["check_json"])
    weight: dict[str, float] = {}
    names: dict[str, str] = {}
    for part in check.get("parts") or []:
        cols = part.get("colors") if isinstance(part.get("colors"), list) and part.get("colors") else [part.get("color")]
        cols = [c for c in cols if isinstance(c, Mapping) and isinstance(c.get("hex"), str)]
        for c in cols:
            hx = c["hex"].lower()
            weight[hx] = weight.get(hx, 0.0) + float(part.get("triangles") or 1) / len(cols)
            if c.get("name"):
                names.setdefault(hx, str(c["name"]))
            else:
                names.setdefault(hx, str(part.get("name") or ""))
    merged: list[list[Any]] = []
    for hx in sorted(weight, key=lambda h: (-weight[h], h)):
        for m in merged:
            if delta_e(hx, m[0]) < 6.0:
                m[1] += weight[hx]
                break
        else:
            merged.append([hx, weight[hx], names.get(hx, "")])
    merged.sort(key=lambda m: (-m[1], m[0]))
    merged = merged[:MAX_COLORS]
    total = sum(m[1] for m in merged) or 1.0
    return normalize_palette(
        [{"hex": m[0], "name": m[2], "share": m[1] / total} for m in merged]
    )


def interview_palette(
    *,
    colors: Sequence[Any] | None = None,
    image: str | Path | None = None,
    image_data: str | bytes | None = None,
    look: Any = None,
    subject: str | None = None,
    count: int = 8,
    seed: int = 0,
    out_dir: str | Path | None = None,
    hosted: bool = False,
    library_dir: str | Path | None = None,
) -> dict[str, Any]:
    """Step 3, palette: from a list of colours, from a game screenshot (`image` or `image_data`,
    `palette_from_image`), or from the chosen look's materials on the reference asset (`look`)."""
    out = _out_dir(out_dir)
    sources = [x is not None for x in (colors, image if image is not None else image_data, look)]
    if sum(sources) != 1:
        raise HouseStyleError("palette: give exactly one of colors=, image= (or image_data=), look=")
    pictures: list[bytes] = []
    if colors is not None:
        palette = normalize_palette(list(colors))
        source = "colors"
    elif image is not None or image_data is not None:
        if hosted and image is not None:
            raise HouseStyleError("palette: hosted, send the screenshot as image_data (base64), not a path")
        raw = _image_bytes(image, image_data)
        palette = palette_from_image(raw, colors=count, seed=seed)
        pictures.append(raw)
        source = "image"
    else:
        with tempfile.TemporaryDirectory(prefix="mw_house_") as tmp:
            spath = _subject_path(subject, Path(tmp), hosted=hosted, library_dir=library_dir)
            palette = _palette_from_look(look, spath, seed)
        source = "look"
    width = 760
    ops, top = _title_band(width, "3. Palette", "Rename colours and fix roles; drop any that are not the game's.")
    y = top
    if pictures:
        pw, ph = _png_size(pictures[0])
        box_h = min(320, int(round(ph * (width - 20) / max(pw, 1))))
        ops.append({"op": "image", "image": 0, "x": 10, "y": y + 10, "w": width - 20, "h": box_h})
        y += box_h + 20
    sops, sh = _swatch_ops(palette, 0, y, width)
    ops += sops
    png = _board(width, y + sh + 10, ops, pictures)
    payload = {
        "ok": True,
        "step": "palette",
        "source": source,
        "palette": palette,
        "ask": "Are these the game's colours? Rename each by what it is for (wood, accent, ...) and drop extras.",
        "next": "save with name=, look= and palette=",
    }
    return _finish(payload, out, "palette", png, hosted)


def _strip_png(hs: HouseStyle, subject_path: Path | None, seed: int) -> bytes:
    """The reference strip: the reference asset in the house look, then the palette, name and words."""
    asset = _load_subject(subject_path, seed)
    cell = {"row": 0, "col": 0, "label": hs.name, "look": hs.look}
    lab, _ = _lab_png([cell], 1, 1, subject_asset=asset, seed=seed, cell_px=320)
    lw, lh = _png_size(lab)
    width = 760
    ops, top = _title_band(width, f"House style: {hs.name} v{hs.version}", hs.words or "(no words)")
    ops.append({"op": "image", "image": 0, "x": 10, "y": top + 10, "w": lw, "h": lh})
    x = lw + 24
    look_lines = [f"look: {hs.look.get('preset', 'custom')}"]
    for k in ("realism", "age", "stylise"):
        if k in (hs.look.get("broad") or {}):
            look_lines.append(f"{k} {hs.look['broad'][k]:g}")
    for k in ("chunkiness", "softness", "wobble", "faceting", "detail_scale"):
        if hs.look.get(k):
            look_lines.append(f"{k} {hs.look[k]:g}")
    for i, line in enumerate(look_lines):
        ops.append(_text(x, top + 16 + i * 14, line))
    sops, sh = _swatch_ops(hs.palette[:6], x - 10, top + 20 + 14 * len(look_lines), width - x + 10)
    ops += sops
    rest = hs.palette[6:]
    y = max(top + 20 + lh, top + 20 + 14 * len(look_lines) + sh)
    if rest:
        rops, rh = _swatch_ops(rest, 0, y, width)
        ops += rops
        y += rh
    return _board(width, y + 10, ops, [lab])


def _next_version(name: str, to_file: Path | None, lib: Path | None) -> int:
    prev = 0
    for p in (to_file, (lib / name / FILE_NAME) if lib is not None else None):
        if p is not None and p.is_file():
            try:
                raw = json.loads(p.read_text(encoding="utf-8"))
                if str(raw.get("name")) == name:
                    prev = max(prev, int(raw.get("version", 1)))
            except (OSError, ValueError, TypeError):
                pass
    return prev + 1


def _write_pictures(hs: HouseStyle, folder: Path, pics: Mapping[str, bytes]) -> None:
    pdir = folder / PICTURES_DIR
    pdir.mkdir(parents=True, exist_ok=True)
    rel: dict[str, Any] = {}
    for kind, data in pics.items():
        ext = ".jpg" if data[:3] == b"\xff\xd8\xff" else ".png"
        fname = f"{kind}{ext}"
        (pdir / fname).write_bytes(data)
        rel[kind] = f"{PICTURES_DIR}/{fname}"
    hs.pictures = rel


def interview_save(
    name: str,
    *,
    look: Any,
    palette: Sequence[Any],
    words: str = "",
    budgets: Mapping[str, Any] | None = None,
    materials: str | None = None,
    texel_density: float | None = None,
    sheets: Sequence[str | Path] | None = None,
    screenshots: Sequence[str | Path] | None = None,
    screenshots_data: Sequence[str] | None = None,
    to: str | Path | None = None,
    library_dir: str | Path | None = None,
    library: bool | None = None,
    subject: str | None = None,
    out_dir: str | Path | None = None,
    seed: int = 0,
    hosted: bool = False,
) -> dict[str, Any]:
    """Step 4, save: write `house_style.json` (in `to`, default the current folder) with its pictures,
    and the library entry (kind `house_style`) when a library is given. Hosted, only the library entry
    is written and screenshots come as data."""
    from meshwright._library import resolve_library_dir

    out = _out_dir(out_dir)
    if hosted and (to is not None or screenshots or sheets):
        raise HouseStyleError("save: hosted, the house style goes to the library; pass no paths (screenshots as screenshots_data)")
    # The library entry is written when a library is named (or hosted), never into a `./library`
    # found by chance.
    want_lib = hosted or library is True or (library is None and library_dir is not None)
    lib = resolve_library_dir(library_dir) if want_lib else None
    if hosted and lib is None:
        raise HouseStyleError("save: hosted needs the account's library (--library)")
    to_file: Path | None = None
    if not hosted:
        base = Path(to) if to is not None else Path.cwd()
        to_file = base if base.suffix.lower() == ".json" else base / FILE_NAME
    hs = HouseStyle(
        name,
        _compact(look),
        list(palette),
        words=words,
        budgets=budgets,
        materials=materials,
        texel_density=texel_density,
    )
    hs.version = _next_version(hs.name, to_file, lib)
    pics: dict[str, bytes] = {}
    with tempfile.TemporaryDirectory(prefix="mw_house_") as tmp:
        spath = _subject_path(subject, Path(tmp), hosted=hosted, library_dir=library_dir)
        pics["strip"] = _strip_png(hs, spath, seed)
    for i, s in enumerate(sheets or []):
        pics[f"sheet_{i + 1}"] = Path(s).read_bytes()
    for step in ("looks", "tune", "palette"):
        p = out / f"house_style_{step}.png"
        if p.is_file() and not any(k.startswith("sheet_") for k in pics):
            pics[step] = p.read_bytes()
    for i, s in enumerate(screenshots or []):
        pics[f"screenshot_{i + 1}"] = _image_bytes(s, None)
    for i, d in enumerate(screenshots_data or []):
        pics[f"screenshot_{i + 1 + len(screenshots or [])}"] = _image_bytes(None, d)
    files: dict[str, Any] = {}
    if to_file is not None:
        _write_pictures(hs, to_file.parent, pics)
        hs.save(to_file)
        files["house_style"] = str(to_file)
        files["pictures"] = {k: str(to_file.parent / v) for k, v in hs.pictures.items()}
    entry_meta = None
    if lib is not None:
        entry_meta = write_library_entry(hs, lib, pics)
        files["library_entry"] = hs.name if hosted else str(lib / hs.name)
    (out / "house_style_save.png").write_bytes(pics["strip"])
    from meshwright._version import stamp

    payload: dict[str, Any] = {
        "ok": True,
        "step": "save",
        "house_style": hs.to_dict(),
        "library_entry": entry_meta,
        "files": {**files, "sheet": _file_ref(out / "house_style_save.png", out, hosted)},
        "next": "build scripts with no look= and colours from mw.house('<role>'); check with house_style_check",
    }
    payload = stamp(payload)
    (out / "house_style_save.json").write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return payload


def write_library_entry(hs: HouseStyle, lib: Path, pics: Mapping[str, bytes]) -> dict[str, Any]:
    """Write (or replace) the library entry `<lib>/<name>/` of kind `house_style`."""
    lib.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix=f".staging_{hs.name}_", dir=lib))
    try:
        copy = HouseStyle.from_dict(hs.to_dict())
        copy.version = hs.version
        _write_pictures(copy, stage, pics)
        copy.save(stage / FILE_NAME)
        shutil.copy2(stage / PICTURES_DIR / "strip.png", stage / "sheet.png")
        roles = sorted({c["role"] for c in hs.palette})
        meta = {
            "name": hs.name,
            "kind": LIBRARY_KIND,
            "description": hs.words or f"house style {hs.name}",
            "tags": ["house style", str(hs.look.get("preset", "custom"))] + roles,
            "version": hs.version,
            "look": str(hs.look.get("preset", "custom")),
            "palette": [c["hex"] for c in hs.palette],
            "added": datetime.date.today().isoformat(),
            "source": "house style interview",
        }
        (stage / "entry.json").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
        dest = lib / hs.name
        if dest.exists():
            shutil.rmtree(dest)
        stage.rename(dest)
    except Exception:
        shutil.rmtree(stage, ignore_errors=True)
        raise
    return meta


# ---------------------------------------------------------------------------------------------
# The critic's sheet
# ---------------------------------------------------------------------------------------------


def _read_report(build: Any) -> tuple[dict[str, Any], Path | None]:
    if isinstance(build, Mapping):
        rep = dict(build)
        rp = (rep.get("files") or {}).get("report")
        return rep, Path(rp).parent if isinstance(rp, str) else None
    p = Path(build)
    if p.is_dir():
        p = p / "report.json"
    if not p.is_file():
        raise HouseStyleError(f"house_style_check: no report.json at {p}")
    return json.loads(p.read_text(encoding="utf-8")), p.parent


def house_style_check(
    build: Any,
    *,
    house_style: str | HouseStyle | None = None,
    out_dir: str | Path | None = None,
    library_dir: str | Path | None = None,
    hosted: bool = False,
) -> dict[str, Any]:
    """One sheet for an outside critic or the user: the build beside the house style's reference
    strip, with the drift numbers. `build` is a build's out folder, its report.json, or the report."""
    report, folder = _read_report(build)
    if isinstance(house_style, HouseStyle):
        hs = house_style
    elif house_style is not None:
        hs = resolve(house_style, library_dir=library_dir)
    else:
        src = (report.get("house_style") or {}).get("source")
        name = (report.get("house_style") or {}).get("name")
        if isinstance(src, str) and src.startswith("library:"):
            hs = resolve(src[8:], library_dir=library_dir)
        elif isinstance(src, str) and Path(src).is_file():
            hs = HouseStyle.load(src)
        elif name:
            hs = resolve(str(name), library_dir=library_dir)
        else:
            raise HouseStyleError("house_style_check: the build has no house_style; pass house_style=NAME or a file")
    if hs is None:
        raise HouseStyleError("house_style_check: no house style")
    entry, warning = report_entry(hs, report, info=None, command_line=None, hosted=hosted)
    if isinstance(report.get("house_style"), Mapping):
        # The build's own record knows whether the script set its own look.
        prev = report["house_style"]
        entry["look_from"] = prev.get("look_from", entry["look_from"])
        entry["overrides"] = prev.get("overrides", entry["overrides"])
        entry["applied"] = prev.get("applied", entry["applied"])
    files = report.get("files") or {}
    pic: bytes | None = None
    for key in ("png", "sheet"):
        cand = files.get(key)
        if isinstance(cand, str):
            cp = Path(cand)
            if not cp.is_absolute() and folder is not None:
                cp = folder / cp.name
            if cp.is_file():
                pic = cp.read_bytes()
                break
    strip = hs.picture_path("strip")
    images: list[bytes] = []
    width, panel = 1180, 400
    ops, top = _title_band(width, f"House style check: {report.get('asset', '?')} vs {hs.name} v{hs.version}", hs.words)
    ops.append(_text(10, top + 6, "the build", 1, "#4a4f58"))
    ops.append(_text(panel + 30, top + 6, "the house style", 1, "#4a4f58"))
    if pic is not None:
        images.append(pic)
        ops.append({"op": "image", "image": len(images) - 1, "x": 10, "y": top + 20, "w": panel, "h": panel})
    else:
        ops.append(_text(20, top + 40, "(the build wrote no picture)"))
    if strip is not None:
        images.append(strip.read_bytes())
        ops.append({"op": "image", "image": len(images) - 1, "x": panel + 30, "y": top + 20, "w": width - panel - 40, "h": panel})
    y = top + panel + 34
    off = entry["off_palette"]
    verdict = "drift" if (off or (entry["look_from"] == "script" and entry["overrides"])) else "on style"
    lines = [
        f"verdict: {verdict}.  look from: {entry['look_from']}.  colours: {len(entry['colors'])}, "
        f"off the palette: {len(off)} (limit dE {hs.drift_delta_e:g}), largest dE {entry['max_delta_e']:g}",
    ]
    if entry["overrides"]:
        lines.append("dials the script overrides: " + ", ".join(
            f"{k} {v.get('script')} (house {v.get('house')})" for k, v in list(entry["overrides"].items())[:6]))
    b = entry["budget"]
    lines.append(
        f"budget ({b['kind']}): {b['triangles']} of {b['triangles_limit']} triangles, texture {b['texture_size']} of "
        f"{b['texture_size_limit']}{'  OVER' if b['over'] else ''}"
    )
    ops += [_text(10, y + 14 * i, line[:146]) for i, line in enumerate(lines)]
    y += 14 * len(lines) + 8
    for i, c in enumerate(entry["colors"][:24]):
        r, k = divmod(i, 3)
        x = 10 + k * 390
        yy = y + r * 22
        ops.append({"op": "rect", "x": x, "y": yy, "w": 16, "h": 16, "color": c["hex"]})
        ops.append({"op": "rect", "x": x + 18, "y": yy, "w": 16, "h": 16, "color": c["nearest_hex"]})
        col = "#b0201a" if c["off_palette"] else "#181a20"
        ops.append(_text(x + 40, yy + 4, f"{c['hex']} -> {c['nearest']} dE {c['delta_e']:g}"[:42], 1, col))
    y += 22 * max(1, math.ceil(min(len(entry["colors"]), 24) / 3)) + 8
    png = _board(width, y, ops, images)
    out = Path(out_dir) if out_dir is not None else (folder or Path.cwd() / "out")
    out.mkdir(parents=True, exist_ok=True)
    payload = {
        "ok": True,
        "step": "check",
        "asset": report.get("asset"),
        "verdict": verdict,
        "house_style": entry,
        "warning": warning,
    }
    return _finish(payload, out, "check", png, hosted)


def run_step(step: str, spec: Mapping[str, Any], *, out_dir: str | Path | None, library_dir: str | Path | None, hosted: bool) -> dict[str, Any]:
    """One interview step (or the check) from a JSON-like spec: the worker's and CLI's entry point."""
    s = dict(spec)
    seed = int(s.pop("seed", 0))
    common = {"out_dir": out_dir, "hosted": hosted}
    if step == "looks":
        return interview_looks(subject=s.get("subject"), looks=s.get("looks"), seed=seed, library_dir=library_dir, **common)
    if step == "tune":
        if s.get("base") is None:
            raise HouseStyleError("tune: give base= (the look chosen at the looks step)")
        return interview_tune(s["base"], dials=s.get("dials"), subject=s.get("subject"), seed=seed, library_dir=library_dir, **common)
    if step == "palette":
        return interview_palette(
            colors=s.get("colors"), image=s.get("image"), image_data=s.get("image_data"), look=s.get("look"),
            subject=s.get("subject"), count=int(s.get("count", 8)), seed=seed, library_dir=library_dir, **common,
        )
    if step == "save":
        for key in ("name", "look", "palette"):
            if s.get(key) is None:
                raise HouseStyleError(f"save: give {key}=")
        return interview_save(
            str(s["name"]), look=s["look"], palette=s["palette"], words=str(s.get("words") or ""),
            budgets=s.get("budgets"), materials=s.get("materials"), texel_density=s.get("texel_density"),
            sheets=s.get("sheets"), screenshots=s.get("screenshots"),
            screenshots_data=s.get("screenshots_data"), to=s.get("to"), library_dir=library_dir,
            subject=s.get("subject"), seed=seed, **common,
        )
    if step == "check":
        if s.get("build") is None:
            raise HouseStyleError("check: give build= (a build's out folder or report.json)")
        return house_style_check(s["build"], house_style=s.get("house_style"), library_dir=library_dir, **common)
    raise HouseStyleError(f"house style step {step!r}: expected looks, tune, palette, save or check")
