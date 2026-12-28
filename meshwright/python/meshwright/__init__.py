"""meshwright: deterministic 3D asset generation engine for agentic AI."""

from __future__ import annotations

import inspect
import json as _json
import os
import random as _random
from pathlib import Path as _FilePath
from typing import Any, Mapping, Sequence, TypeVar

from meshwright._core import (
    ORIGIN,
    Allowance,
    Asset,
    BlobShape,
    Bone,
    Clip,
    Collider,
    Color,
    Course,
    Cutout,
    Deposit,
    Expectation,
    Group,
    Image,
    Leg,
    Look,
    Material,
    Opening,
    Painted,
    Palette,
    Part,
    Path as CurvePath,
    Point,
    Pose,
    Section,
    Skeleton,
    Socket,
    Toon,
    _blocks,
    _boards,
    _derive_seed,
    _image_from_bytes,
    _palette_from_dict,
    _palette_from_json,
    _path_coil,
    _reset_pending_checks,
    _roof,
    _set_core_build_seed,
    allow,
    allow_overlap,
    arc,
    asset as _core_asset,
    blob,
    bone,
    box,
    cage,
    capsule,
    circle,
    clip,
    cloth,
    collider,
    cone,
    course,
    curved_roof,
    cutout_from,
    cylinder,
    ellipsoid,
    expect_contact,
    expect_gap,
    expect_within,
    extrude,
    group,
    hang,
    helix,
    lathe,
    leg,
    loft,
    material,
    materials,
    merge,
    merge_by_bone,
    near,
    opening,
    painted,
    path as _path_fn,
    pose,
    rect,
    ring,
    rock,
    rod,
    rope,
    rounded_box,
    scatter,
    section,
    skeleton,
    socket,
    sphere,
    stuffed,
    sweep,
    textures,
    toon,
    torus,
    tube,
    walk,
    wall,
    wrap,
)
from meshwright import _core
from meshwright._core import Feather, FurPatch, Groom, feather, feather_row, fur_patch, groom
from meshwright._cards import whiskers
from meshwright._poses import clip, group, skeleton, install as _install_poses
from meshwright._person import Person, person, expand_parts as _expand_person_parts
from meshwright._sections import section
from meshwright._image import ImageMissingError, resolve_image_files
from meshwright import _model as _model_mod
from meshwright._core import Reference
from meshwright._core import Selection
from meshwright._core import Lattice, band_around, lattice
from meshwright._core import Base, Layer, Mask, base, layer, layers, mask
from meshwright._model import ModelMissingError
from meshwright._library import Library, no_library_message, resolve_library_dir
from meshwright._looks import (
    coerce_to_look as _coerce_to_look,
    list_looks as looks,
    look,
    run_look_lab as look_lab,
    set_looks_dir as _set_looks_dir,
)
from meshwright._version import __version__

_install_poses()

_T = TypeVar("_T")
_MISSING: Any = object()

_SCRIPT_DIR: _FilePath | None = None
_ACTIVE_LIBRARY: Library | None = None
_ACTIVE_LIBRARY_USAGE: list[dict[str, str]] | None = None
_BUILD_SEED: int = 0


def _set_script_dir(path: _FilePath | None) -> None:
    global _SCRIPT_DIR
    _SCRIPT_DIR = path
    if path is not None:
        _model_mod.reset_build_state()


def _set_active_library(lib: Library | None, usage_sink: list[dict[str, str]] | None = None) -> None:
    global _ACTIVE_LIBRARY, _ACTIVE_LIBRARY_USAGE
    _ACTIVE_LIBRARY = lib
    _ACTIVE_LIBRARY_USAGE = usage_sink


def _set_build_seed(seed: int) -> None:
    global _BUILD_SEED
    _BUILD_SEED = int(seed)
    _set_core_build_seed(_BUILD_SEED)


def build_seed() -> int:
    """Return the integer seed the current build was called with."""
    return _BUILD_SEED


class Random(_random.Random):
    """Deterministic RNG (subclass of random.Random) with asset-building helpers."""

    def __init__(self, x: Any = _MISSING) -> None:
        if x is _MISSING or x is None:
            super().__init__(_BUILD_SEED)
        else:
            super().__init__(x)

    def jitter(self, value: float, amount: float) -> float:
        """Return value varied uniformly by up to +/- amount."""
        if isinstance(amount, bool) or not isinstance(amount, (int, float)):
            raise TypeError(f"amount: expected a number >= 0, got {type(amount).__name__}")
        if amount < 0:
            raise ValueError(f"amount: invalid value {amount}; must be >= 0")
        if amount == 0:
            return float(value)
        return float(value) + self.uniform(-float(amount), float(amount))

    def pick(self, seq: Sequence[_T], *, not_: Any = _MISSING) -> _T:
        """Return a random element from seq, never equal to not_ when given."""
        items = list(seq)
        if not items:
            raise ValueError("pick: sequence must not be empty")
        if not_ is not _MISSING and not_ is not None:
            filtered = [item for item in items if item != not_]
            if not filtered:
                raise ValueError(f"pick: no element in sequence differs from {not_!r}")
            items = filtered
        return self.choice(items)

    def shades(self, colors: Sequence[_T], n: int) -> list[_T]:
        """Return n elements from colors such that no two neighbours are equal (when len >= 2)."""
        if isinstance(n, bool) or not isinstance(n, int) or n < 0:
            raise ValueError(f"n: invalid value {n!r}; must be an int >= 0")
        if n == 0:
            return []
        items = list(colors)
        if not items:
            raise ValueError("shades: colors must not be empty")
        if len(items) == 1:
            return [items[0]] * n
        out: list[_T] = []
        for _ in range(n):
            prev = out[-1] if out else _MISSING
            out.append(self.pick(items, not_=prev))
        return out


def _resolve_primitive_seed(seed: int | None, name: str) -> int:
    if seed is None:
        return int(_derive_seed(_BUILD_SEED, name))
    if isinstance(seed, bool) or not isinstance(seed, int):
        raise TypeError(f"seed: got {type(seed).__name__} {seed!r}; expected an int or None")
    return int(seed)


def boards(
    start: Point | tuple[float, float, float],
    end: Point | tuple[float, float, float],
    *,
    height: float,
    thickness: float,
    board_width: float,
    colors: str | Color | Sequence[str | Color] | None = None,
    material: Material | None = None,
    run: str = "up",
    gap: float = 0.0,
    openings: Sequence[Opening] = (),
    jitter: float = 0.0,
    ragged: float = 0.0,
    seed: int | None = None,
    name: str | None = None,
) -> Group:
    """Build a board-clad wall from start to end, cut around openings with seeded colours and jitter.

    jitter varies how far each board stands out of the wall without changing its top height.
    ragged lowers each board's top by a seeded amount in [0, ragged] (never raising it); use
    ragged only where board tops show (e.g. fences), not under a roof.
    """
    group_name = "boards" if name is None else name
    if not isinstance(group_name, str):
        raise TypeError(f"name: got {type(group_name).__name__} {group_name!r}; expected a str or None")
    resolved_seed = _resolve_primitive_seed(seed, group_name)
    return _boards(
        start,
        end,
        height=height,
        thickness=thickness,
        board_width=board_width,
        colors=colors,
        material=material,
        run=run,
        gap=gap,
        openings=list(openings) if openings else (),
        jitter=jitter,
        ragged=ragged,
        seed=resolved_seed,
        name=group_name,
    )


def blocks(
    start: Point | tuple[float, float, float],
    end: Point | tuple[float, float, float],
    height: float,
    *,
    courses: int | Sequence[float | Course],
    depth: float,
    color: str | Color | None = None,
    material: Material | None = None,
    shades: Sequence[str | Color] | str | Color | None = None,
    block_length: tuple[float, float] | float = (0.6, 1.0),
    joint: float = 0.012,
    bond: str = "running",
    stand_out: float = 0.0,
    chip: float = 0.0,
    openings: Sequence[Opening] = (),
    texture: str | Mapping[str, Any] | None = None,
    seed: int | None = None,
    name: str | None = None,
) -> Group:
    """Build a coursed block wall from start to end with a dark mortar core and merged course parts."""
    group_name = "blocks" if name is None else name
    if not isinstance(group_name, str):
        raise TypeError(f"name: got {type(group_name).__name__} {group_name!r}; expected a str or None")
    resolved_seed = _resolve_primitive_seed(seed, group_name)
    return _blocks(
        start,
        end,
        height,
        courses=courses,
        depth=depth,
        color=color,
        material=material,
        shades=shades,
        block_length=block_length,
        joint=joint,
        bond=bond,
        stand_out=stand_out,
        chip=chip,
        openings=list(openings) if openings else (),
        texture=dict(texture) if isinstance(texture, Mapping) else texture,
        seed=resolved_seed,
        name=group_name,
    )


def roof(
    on: Part | Group,
    *,
    pitch: float,
    thickness: float,
    color: str | Color | None = None,
    material: Material | None = None,
    overhang: float = 0.0,
    eaves: float | None = None,
    ridge: str = "left",
    kind: str = "gable",
    high: str = "back",
    courses: int = 0,
    colors: Sequence[str | Color] | str | Color | None = None,
    jitter: float = 0.0,
    gables: str | Color | None = None,
    seed: int | None = None,
    name: str = "roof",
) -> Group:
    """Build a gable or shed roof seated on top of shape `on`, with optional courses and gables."""
    if not isinstance(name, str):
        raise TypeError(f"name: got {type(name).__name__} {name!r}; expected a str")
    resolved_seed = _resolve_primitive_seed(seed, name)
    return _roof(
        on,
        pitch=pitch,
        thickness=thickness,
        color=color,
        material=material,
        overhang=overhang,
        eaves=eaves,
        ridge=ridge,
        kind=kind,
        high=high,
        courses=courses,
        colors=colors,
        jitter=jitter,
        gables=gables,
        seed=resolved_seed,
        name=name,
    )


def library(path: str | os.PathLike[str] | None = None) -> Library:
    """Return the active meshwright Library handle (for importing reusable parts and assets)."""
    if path is not None:
        resolved = resolve_library_dir(path)
        if resolved is None or not resolved.is_dir():
            raise FileNotFoundError(
                f"Library directory not found: {path!r}. {no_library_message()}"
            )
        return Library(resolved, usage_sink=_ACTIVE_LIBRARY_USAGE)

    if _ACTIVE_LIBRARY is not None:
        return _ACTIVE_LIBRARY

    resolved = resolve_library_dir()
    if resolved is None or not resolved.is_dir():
        raise FileNotFoundError(no_library_message())
    return Library(resolved, usage_sink=_ACTIVE_LIBRARY_USAGE)


def _resolve_palette_path(raw: _FilePath) -> _FilePath:
    if raw.is_absolute():
        return raw
    frame = inspect.currentframe()
    try:
        caller = frame.f_back.f_back if frame and frame.f_back else None
        if caller is not None:
            caller_file = caller.f_globals.get("__file__")
            if caller_file:
                candidate = _FilePath(caller_file).resolve().parent / raw
                if candidate.is_file() or _SCRIPT_DIR is None:
                    return candidate
    finally:
        del frame
    if _SCRIPT_DIR is not None:
        return _SCRIPT_DIR / raw
    return _FilePath.cwd() / raw


def _collect_image_search_bases() -> list[_FilePath]:
    bases: list[_FilePath] = []
    frame = inspect.currentframe()
    try:
        caller = frame.f_back.f_back if frame and frame.f_back else None
        if caller is not None:
            caller_file = caller.f_globals.get("__file__")
            if caller_file:
                bases.append(_FilePath(caller_file).resolve().parent)
    finally:
        del frame
    if _SCRIPT_DIR is not None and _SCRIPT_DIR not in bases:
        bases.append(_SCRIPT_DIR)
    cwd = _FilePath.cwd()
    if cwd not in bases:
        bases.append(cwd)
    return bases


def image(
    name: str,
    *,
    size: float | None = None,
    kind: str | None = None,
    metal: float | None = None,
    roughness: float | None = None,
    relief: float = 0.5,
    delight: bool = True,
    tile: str = "auto",
    rotate: float = 0.0,
    grain: str | None = None,
) -> Image:
    """Load an imported picture (`textures/<name>.*` beside the script) for use as a material base or decal.

    `grain="along"` runs the picture's width (its grain) along a tube's or loft's path, and along
    the longest side of other parts.
    """
    if grain not in (None, "along"):
        raise ValueError(f"grain: invalid value {grain!r}; expected 'along' or None")
    img_path, meta = resolve_image_files(name, _collect_image_search_bases())
    raw_bytes = img_path.read_bytes()
    use_kind = str((meta or {}).get("use") or "tile")
    default_size = float((meta or {}).get("size_m") or 1.0)
    source = str((meta or {}).get("source") or "")
    cached_sha256 = str(meta["sha256"]) if (meta and isinstance(meta.get("sha256"), str)) else None
    cached_analysis_json = (
        _json.dumps(meta["analysis"])
        if (meta and isinstance(meta.get("analysis"), dict))
        else None
    )
    made = _image_from_bytes(
        name,
        raw_bytes,
        use_kind,
        default_size,
        source,
        size=size,
        kind=kind,
        metal=metal,
        roughness=roughness,
        relief=relief,
        delight=delight,
        tile=tile,
        rotate=rotate,
        cached_sha256=cached_sha256,
        cached_analysis_json=cached_analysis_json,
    )
    if grain == "along":
        made = _core._image_grain_along(made)
    return made


def mesh(
    model: str | os.PathLike[str],
    *,
    node: str | None = None,
    name: str | None = None,
    size: float | None = None,
    scale: float | None = None,
    origin: str = "center",
    material: Material | None = None,
    materials: Mapping[str, Material] | None = None,
    triangles: int | None = None,
    source: str | None = None,
) -> Part:
    """Use an imported model (`models/<name>.glb|obj` beside the script) as a normal Part.

    `size` is the longest side in metres (or `scale` a factor); `node` picks one node of the file;
    `material` replaces every material, `materials={"robe": ...}` replaces them by name;
    `triangles` reduces it; `origin="model"` keeps the file's coordinates instead of centring.
    """
    return _model_mod.mesh(
        model,
        _collect_image_search_bases(),
        node=node,
        name=name,
        size=size,
        scale=scale,
        origin=origin,
        material=material,
        materials=materials,
        triangles=triangles,
        source=source,
    )


def reference(
    model: str | os.PathLike[str],
    *,
    node: str | None = None,
    size: float | None = None,
    scale: float | None = None,
    place: str = "ground",
    at: Point | tuple[float, float, float] | None = None,
    name: str | None = None,
) -> Reference:
    """Ghost an imported model on every sheet view and report silhouette overlap with the asset.

    `place="ground"` centres it on X/Z with its bottom on y = 0; `"center"` or `"model"` otherwise.
    """
    return _model_mod.reference(
        model,
        _collect_image_search_bases(),
        node=node,
        size=size,
        scale=scale,
        place=place,
        at=at,
        name=name,
    )


def palette(source: Mapping[str, str | Color] | str | os.PathLike[str]) -> Palette:
    """Load a named colour Palette from a dict or a JSON file relative to the script's folder."""
    if isinstance(source, dict):
        return _palette_from_dict(source)
    if isinstance(source, (str, os.PathLike)):
        resolved = _resolve_palette_path(_FilePath(source))
        if not resolved.is_file():
            raise FileNotFoundError(
                f"palette: file not found: {str(source)!r} (resolved to {str(resolved)!r})"
            )
        text = resolved.read_text(encoding="utf-8")
        return _palette_from_json(text, str(source))
    raise TypeError(
        f"palette: got {type(source).__name__} {source!r}; "
        "expected a dict mapping colour names to hex strings or a path to a JSON palette file"
    )


class _PathFactory:
    """Callable factory for 3D paths (`mw.path(...)`) with `mw.path.coil(...)`."""

    def __call__(
        self,
        *points: Point | tuple[float, float, float],
        smooth: bool = True,
        closed: bool = False,
    ) -> CurvePath:
        return _path_fn(*points, smooth=smooth, closed=closed)

    @staticmethod
    def coil(
        *,
        turns: float = 4.0,
        radius: float = 0.18,
        rise: float = 0.0,
        lying_on: str | float | Part | Group | None = "ground",
        hung_on: Part | Group | Point | tuple[float, float, float] | None = None,
        about: str | None = None,
        center: Point | tuple[float, float, float] | tuple[float, float] | None = None,
        rope_radius: float | None = None,
        seed: int | None = None,
    ) -> CurvePath:
        """Build a coiled path lying flat/stacked on a surface or hung vertically on a hook."""
        return _path_coil(
            turns=turns,
            radius=radius,
            rise=rise,
            lying_on=lying_on,
            hung_on=hung_on,
            about=about,
            center=center,
            rope_radius=rope_radius,
            seed=seed,
        )


path = _PathFactory()


def asset(
    name: str,
    *parts: Any,
    **kwargs: Any,
) -> Asset:
    """Create a validated Asset, resolving catalogue or account look names when `look=` is given."""
    lk = kwargs.get("look")
    if lk is not None and not isinstance(lk, Look):
        kwargs["look"] = _coerce_to_look(lk)
    # Slice 29: `print=mw.print(...)` is kept beside the asset for the print step.
    print_opts = _print_mod.take_from_kwargs(kwargs)
    # Slice 29b: mw.fit(...) and mw.hole(...) beside the parts are for the print step.
    parts = tuple(_expand_person_parts(parts))
    parts, fits, holes = _print_mod.take_fits(parts)
    # Slice 37: under a house style, a script that sets no look gets the house look as `look=`.
    house = _house_style_mod.note_asset(None, kwargs)
    try:
        built = _core_asset(name, *parts, **((house and house["kwargs"]) or kwargs))
    except ValueError as exc:
        # Slice 38b: an asset placed twice under one name says how to name each copy.
        better = _nest_mod.duplicate_hint(exc)
        if better is None:
            raise
        raise ValueError(better) from None
    if house is not None:
        _house_style_mod.remember(built, house["info"])
    if print_opts is not None:
        _print_mod.remember(built, print_opts)
    _print_mod.remember_fits(built, fits, holes)
    return built


def along(edges: Selection, item: Part | Group, spacing: float | None = None, **kw: Any) -> Group:
    """Copies of `item` along selected edges: `mw.along(box.edges(sharper=30), rivet, 0.05)`.

    Same as `item.along(edges, spacing=..., count=, inset=, on=, name=)`.
    """
    return item.along(edges, spacing=spacing, **kw)


__all__ = [
    "ORIGIN",
    "Allowance",
    "Asset",
    "BlobShape",
    "Bone",
    "Clip",
    "Collider",
    "Color",
    "Course",
    "Cutout",
    "Deposit",
    "Expectation",
    "Group",
    "Image",
    "ImageMissingError",
    "Lattice",
    "Leg",
    "Library",
    "Look",
    "Material",
    "ModelMissingError",
    "Opening",
    "Painted",
    "Palette",
    "Part",
    "Path",
    "Person",
    "Point",
    "Pose",
    "Random",
    "Reference",
    "Section",
    "Selection",
    "Skeleton",
    "Socket",
    "Toon",
    "allow",
    "allow_overlap",
    "along",
    "arc",
    "asset",
    "band_around",
    "blob",
    "blocks",
    "boards",
    "bone",
    "box",
    "build_seed",
    "cage",
    "capsule",
    "circle",
    "clip",
    "cloth",
    "collider",
    "cone",
    "course",
    "curved_roof",
    "cutout_from",
    "cylinder",
    "ellipsoid",
    "expect_contact",
    "expect_gap",
    "expect_within",
    "extrude",
    "group",
    "hang",
    "helix",
    "image",
    "lathe",
    "lattice",
    "leg",
    "library",
    "loft",
    "look",
    "look_lab",
    "looks",
    "material",
    "materials",
    "merge",
    "merge_by_bone",
    "mesh",
    "near",
    "opening",
    "painted",
    "palette",
    "path",
    "person",
    "pose",
    "rect",
    "reference",
    "ring",
    "rock",
    "rod",
    "roof",
    "rope",
    "rounded_box",
    "scatter",
    "section",
    "skeleton",
    "socket",
    "sphere",
    "stuffed",
    "sweep",
    "textures",
    "toon",
    "torus",
    "tube",
    "walk",
    "wall",
    "wrap",
    # Slice 24: fur, hair and feather cards.
    "Feather",
    "FurPatch",
    "Groom",
    "feather",
    "feather_row",
    "fur_patch",
    "groom",
    "whiskers",
    "Base",
    "Layer",
    "Mask",
    "base",
    "layer",
    "layers",
    "mask",
]

Path = CurvePath

# Slice 26: terrain tiles, splat layers, carved paths and cliffs.
from meshwright._terrain import (  # noqa: E402
    Carve,
    Cliff,
    Splat,
    carve,
    cliff,
    install as _install_terrain,
    splat,
    terrain,
)

_install_terrain()
__all__ += ["Carve", "Cliff", "Splat", "carve", "cliff", "splat", "terrain"]

# Slice 33: standard rigs fitted from landmarks, automatic skinning, ready-made clips.
from meshwright._rig import install as _install_rig, rig  # noqa: E402

_install_rig()
__all__ += ["rig"]

# Slice 30: notes on a model (locate points clicked on a built glb).
from meshwright._notes import locate  # noqa: E402

__all__ += ["locate"]

# Slice 38b: a library asset inside your own asset (`asset.group(name)`, or the Asset as a part).
from meshwright import _nest as _nest_mod  # noqa: E402

_nest_mod.install()

# Slice 37: the house style (a game's look, palette and budgets, set once in an interview).
from meshwright import _house_style as _house_style_mod  # noqa: E402
from meshwright._house_style import (  # noqa: E402
    HouseStyle,
    house,
    house_palette,
    house_style_check,
    palette_from_image,
)

__all__ += ["HouseStyle", "house", "house_palette", "house_style_check", "palette_from_image"]

# Slice 29: printing through a print service (3MF, STL and OBJ), `mw.asset(..., print=mw.print(...))`.
from meshwright import _print as _print_mod  # noqa: E402
from meshwright._print import PrintOptions, print_options as print  # noqa: E402, A001

__all__ += ["PrintOptions", "print"]

# Slice 29c: cuts, holes and lettering as geometry; mw.text(...) is a 2D shape for engrave/emboss.
from meshwright._core import Shape2D, text  # noqa: E402

__all__ += ["Shape2D", "text"]

# Slice 29b: the print shop (fits and holes for printing; shop profiles in _print_shop).
from meshwright._print_shop import Fit, Hole, fit, hole  # noqa: E402

__all__ += ["Fit", "Hole", "fit", "hole"]

# Slice 39c: errors that teach the fix (alpha testers passed `color=` to mw.cone, a Group to
# mw.collider). The wrappers pass every call that worked before straight through.
import functools as _functools  # noqa: E402

_PART_ONLY_KEYWORDS = ("color", "colour", "name", "material", "sides", "cap_color")


def _blob_shape(fn: Any) -> Any:
    @_functools.wraps(fn)
    def call(*args: Any, **kwargs: Any) -> Any:
        bad = [k for k in kwargs if k in _PART_ONLY_KEYWORDS]
        if bad:
            solid = (
                " For a solid cone part, turn a profile: mw.lathe([(0, 0), (radius, 0), (0, height)], color=...)."
                if fn.__name__ == "cone"
                else ""
            )
            raise TypeError(
                f"{fn.__name__}() got an unexpected keyword argument {bad[0]!r}: mw.{fn.__name__} makes a blob "
                f"shape, which has no {bad[0]}. Put it inside mw.blob(...), which takes color=, material= and "
                f"name=: mw.blob(mw.{fn.__name__}(...), blend=0.02, color=\"#...\", name=\"...\") "
                f'(guide(topic="organic")).{solid}'
            )
        return fn(*args, **kwargs)

    return call


sphere = _blob_shape(sphere)
ellipsoid = _blob_shape(ellipsoid)
capsule = _blob_shape(capsule)
rounded_box = _blob_shape(rounded_box)
torus = _blob_shape(torus)
cone = _blob_shape(cone)

_native_collider = collider


@_functools.wraps(_native_collider)
def collider(shape: Any, *, name: Any = None, kind: Any = None) -> Collider:
    """A hand-made collision shape from a Part; a Group is merged into one Part first (`mw.merge`)."""
    if isinstance(shape, Group):
        shape = merge(shape.name, shape)
    return _native_collider(shape, name=name, kind=kind)


# Slice 39c (round 2): `mw.allow` refuses a check name that matches no warning (an alpha tester's
# allowance for a misspelt check stayed unused with no word why), listing the real ones. The names
# are the codes in `_steer.CODES` (every code the engine emits; a test keeps it so) and the
# family names "floating" and "overlap".
_native_allow = allow
_ALLOW_FAMILIES = ("floating", "overlap", "interpenetration")


@_functools.wraps(_native_allow)
def allow(check: Any, part: Any = None, *, reason: Any) -> Allowance:
    """Allow a warning (its code, e.g. "floating_parts", "tips_over") on parts or, with no part, the whole asset."""
    if isinstance(check, str):
        key = check.strip().lower()
        from meshwright import _steer as _st

        if key and key not in _st.CODES and key not in _ALLOW_FAMILIES:
            import difflib as _difflib

            names = sorted(set(_st.CODES) | set(_ALLOW_FAMILIES))
            close = _difflib.get_close_matches(key, names, n=3, cutoff=0.6)
            hint = f" Did you mean {', '.join(repr(c) for c in close)}?" if close else ""
            raise ValueError(
                f"allow: no check is called {check!r}; the check is the warning's `code` in the report.{hint} "
                f"\"floating\" covers every floating_* check and \"overlap\" every overlap check. "
                f"The checks: {', '.join(names)}."
            )
    return _native_allow(check, part, reason=reason)
