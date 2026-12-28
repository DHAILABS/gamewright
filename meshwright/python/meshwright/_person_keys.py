"""Slice 68: general shape-key normalization and parameter resolution for `mw.person(...)`.

Kept in its own module so parallel work in `_person.py` (e.g. slice 69 face dials) merges cleanly.
Every key passes its merged settings through the same validation and bust-shape resolution path
as `person()` itself.
"""

from __future__ import annotations

from typing import Any, Mapping, Sequence

from meshwright._person_bust import DIALS as _BUST_DIALS, resolve as _resolve_bust_shape

# Settings that change point count / topology and therefore cannot appear in a shape key.
LAYOUT_CHANGING_SETTINGS: frozenset[str] = frozenset({"sex", "anatomy", "detail", "fingers"})

# Non-geometry / appearance / meta settings that cannot appear in a shape key.
NON_GEOMETRY_SETTINGS: frozenset[str] = frozenset({
    "morphs",
    "morph_steps",
    "expressions",
    "name",
    "tone",
    "color",
    "material",
    "areola_color",
    "nipple_color",
    "areola_size",
    "nipple_size",
    "nipple_projection",
    "nipple_ratio",
})

SCALAR_LEVERS: frozenset[str] = frozenset({
    "age",
    "weight",
    "muscle",
    "height",
    "head",
    "frame",
    "bust",
    "firmness",
    "penis",
    "hips",
    "legs",
    "hunch",
})

BUST_SHAPE_SETTINGS: frozenset[str] = frozenset({
    "bust_shape",
    *_BUST_DIALS,
    "bust_asymmetry",
    "seed",
})

OTHER_GEOMETRY_SETTINGS: frozenset[str] = frozenset({
    "regions",
    "cage_moves",
    "surface_moves",
    "pregnancy",
    "gravity",
})

ALLOWED_KEY_SETTINGS: frozenset[str] = (
    SCALAR_LEVERS | BUST_SHAPE_SETTINGS | OTHER_GEOMETRY_SETTINGS
)


def normalize_morphs(
    morphs: str | Sequence[str] | Mapping[str, Mapping[str, Any]] | None,
    *,
    presets: Mapping[str, tuple[str, dict[str, float]]],
    stepped_presets: Mapping[str, tuple[tuple[str, dict[str, float]], ...]],
    stepped: bool = False,
) -> dict[str, dict[str, Any]] | None:
    """Normalize `morphs=` into `{key_name: {setting: value}}`, keeping presets & 'stepped' exact."""
    if morphs is None:
        return None
    if isinstance(morphs, str):
        key = morphs.strip().lower()
        if key == "stepped":
            morphs = ["age", "weight", "muscle"]
            stepped = True
        else:
            morphs = [morphs]
    if isinstance(morphs, Mapping):
        out: dict[str, dict[str, Any]] = {}
        for k, v in morphs.items():
            if not isinstance(k, str):
                raise TypeError(f"morphs: morph name must be str, got {type(k).__name__}")
            if not isinstance(v, Mapping):
                raise TypeError(f"morphs[{k!r}]: expected dict of settings, got {type(v).__name__}")
            out[k] = {str(sk): sv for sk, sv in v.items()}
        return out
    if isinstance(morphs, (list, tuple)):
        out = {}
        for item in morphs:
            if not isinstance(item, str):
                raise TypeError(f"morphs: expected lever name string, got {type(item).__name__}")
            key = item.strip().lower()
            if stepped and key in stepped_presets:
                for mname, mlv in stepped_presets[key]:
                    out[mname] = dict(mlv)
                continue
            if key not in presets:
                raise ValueError(
                    f"morphs: unknown preset {item!r}; choose from {', '.join(sorted(presets))} "
                    "or pass 'stepped' or a dict {name: {setting: value}}"
                )
            mname, mlv = presets[key]
            out[mname] = dict(mlv)
        return out
    raise TypeError(
        "morphs: expected 'stepped', a list of preset names, or dict of setting overrides, "
        f"got {type(morphs).__name__}"
    )


def _to_plain_regions(raw: Any, key_name: str) -> dict[str, dict[str, Any]]:
    if raw is None:
        return {}
    if not isinstance(raw, Mapping):
        raise TypeError(f"morph {key_name!r}.regions: expected dict of region overrides")
    out: dict[str, dict[str, Any]] = {}
    for rname, rdials in raw.items():
        if not isinstance(rname, str):
            raise TypeError(f"morph {key_name!r}.regions: region name must be str")
        if not isinstance(rdials, Mapping):
            raise TypeError(f"morph {key_name!r}.regions[{rname!r}]: expected dict of region dials")
        out[rname] = {str(dk): dv for dk, dv in rdials.items()}
    return out


def resolve_morph_specs_for_core(
    norm_morphs: Mapping[str, Mapping[str, Any]] | None,
    base: Mapping[str, Any],
) -> dict[str, dict[str, Any]] | None:
    """Validate and resolve each shape key's settings against `base` through the same path as `person()`.

    Returns a plain dict `{key_name: core_dict}` ready for `_core._person_finish`.
    """
    if norm_morphs is None:
        return None

    base_sex: str = str(base["sex_norm"])
    base_age: float = float(base["age"])

    resolved: dict[str, dict[str, Any]] = {}
    for key_name, overrides in norm_morphs.items():
        key_age = float(overrides.get("age", base_age))
        if not key_age >= 18.0:
            raise ValueError(f"morph {key_name!r}: people are adults, age 18 or more (got {key_age:g})")

        # Validate every setting key by name.
        for sk in overrides:
            if sk in LAYOUT_CHANGING_SETTINGS:
                raise ValueError(
                    f"morph {key_name!r}: setting {sk!r} changes the point layout "
                    "and cannot be used in a shape key"
                )
            if sk in NON_GEOMETRY_SETTINGS:
                raise ValueError(
                    f"morph {key_name!r}: setting {sk!r} cannot be used in a shape key"
                )
            if sk not in ALLOWED_KEY_SETTINGS:
                raise ValueError(f"morph {key_name!r}: unknown setting {sk!r}")

        core_entry: dict[str, Any] = {}
        for sk, sv in overrides.items():
            if sk in SCALAR_LEVERS:
                if sv is None:
                    continue
                core_entry[sk] = float(sv)
            elif sk == "pregnancy":
                core_entry["pregnancy"] = float(sv)
            elif sk == "gravity":
                core_entry["gravity"] = bool(sv)
            elif sk == "regions":
                core_entry["regions"] = _to_plain_regions(sv, key_name)
            elif sk == "cage_moves":
                core_entry["cage_moves"] = sv
            elif sk == "surface_moves":
                core_entry["surface_moves"] = sv
            elif sk in BUST_SHAPE_SETTINGS:
                pass  # resolved together below via `_resolve_bust_shape`

        # Resolve bust shape dials through the exact same `_resolve_bust_shape` path as `person()`.
        if any(k in overrides for k in BUST_SHAPE_SETTINGS):
            m_shape = overrides.get("bust_shape", base.get("bust_shape"))
            m_dials = {
                d: overrides.get(d, base.get(d))
                for d in _BUST_DIALS
            }
            m_asym = overrides.get("bust_asymmetry", base.get("bust_asymmetry"))
            m_seed = overrides.get("seed", base.get("seed"))
            if base_sex == "female":
                eff_bs, _ = _resolve_bust_shape(m_shape, m_dials, m_asym, m_seed)
                core_entry["bust_shape"] = eff_bs
            else:
                # Validate meaningless values just like `person()` does, leaving geometry neutral.
                _resolve_bust_shape(m_shape, m_dials, m_asym, None)

        resolved[key_name] = core_entry
    return resolved
