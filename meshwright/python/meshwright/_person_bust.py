"""Bust shape for `mw.person`: six dials, named shapes over them, a seeded spread and a seeded
left/right mismatch. Everything here resolves to plain numbers per side; the core drapes them."""

from __future__ import annotations

from typing import Any, Mapping

# The dials, each 0..1 with 0.5 the default shape.
DIALS: tuple[str, ...] = (
    "bust_projection",  # 0 wide shallow base .. 1 narrow base projecting far
    "bust_upper_fullness",  # 0 straight to slightly hollow upper slope .. 1 full round upper half
    "bust_lower_fullness",  # 0 tight lower half .. 1 full round lower half
    "bust_height",  # 0 set low on the chest .. 1 set high
    "bust_spacing",  # 0 close together .. 1 wide apart
    "bust_outward",  # 0 pointing straight ahead .. 1 pointing apart ("east-west")
)

# Named shapes: only the dials that leave 0.5.
SHAPES: dict[str, dict[str, float]] = {
    "round": {"bust_upper_fullness": 0.9, "bust_lower_fullness": 0.6, "bust_height": 0.6},
    "teardrop": {"bust_projection": 0.6, "bust_upper_fullness": 0.0, "bust_lower_fullness": 1.0, "bust_height": 0.4},
    "conical": {"bust_projection": 0.78, "bust_upper_fullness": 0.2, "bust_lower_fullness": 0.15},
    "torpedo": {"bust_projection": 1.0, "bust_upper_fullness": 0.45, "bust_lower_fullness": 0.3, "bust_outward": 0.62},
    "slender": {"bust_projection": 0.85, "bust_upper_fullness": 0.1, "bust_lower_fullness": 0.65, "bust_height": 0.3},
    "shallow": {"bust_projection": 0.0, "bust_lower_fullness": 0.35, "bust_height": 0.62, "bust_spacing": 0.6},
    "wide-set": {"bust_spacing": 1.0, "bust_outward": 0.58},
    "close-set": {"bust_spacing": 0.0, "bust_outward": 0.3},
    "east-west": {"bust_outward": 1.0, "bust_spacing": 0.68},
}

# A seed spreads each dial the script left alone by this much (one standard deviation).
SPREAD = 0.11
# Full mismatch (bust_asymmetry=1): the most the two sides differ by.
ASYM_SIZE = 0.16  # share of the size
ASYM_HEIGHT_M = 0.011  # on the 1.63 m default woman (the larger side also hangs lower)
ASYM_TURN_DEG = 12.0
ASYM_LEAST = 0.35  # every woman gets at least this share of each


class _Rng:
    """splitmix64: the same numbers on every platform and Python version."""

    def __init__(self, seed: int) -> None:
        self.s = (int(seed) * 0x9E3779B97F4A7C15 + 0x1234567) & 0xFFFFFFFFFFFFFFFF

    def unit(self) -> float:
        self.s = (self.s + 0x9E3779B97F4A7C15) & 0xFFFFFFFFFFFFFFFF
        z = self.s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & 0xFFFFFFFFFFFFFFFF
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & 0xFFFFFFFFFFFFFFFF
        z ^= z >> 31
        return (z >> 11) / float(1 << 53)

    def bell(self) -> float:
        """Roughly normal, within +-2."""
        return max(-2.0, min(2.0, (sum(self.unit() for _ in range(4)) - 2.0) / 0.57735027))

    def signed(self, least: float) -> float:
        """Either sign, magnitude from `least` to 1."""
        mag = least + (1.0 - least) * self.unit()
        return mag if self.unit() < 0.5 else -mag


def shape_names() -> tuple[str, ...]:
    return tuple(SHAPES)


def resolve(
    shape: str | None,
    dials: Mapping[str, float | None],
    asymmetry: float | None,
    seed: int | None,
) -> tuple[list[list[float]] | None, dict[str, Any]]:
    """Per side (left, right): the six dials, then this side's size against the pair's, its extra
    height in metres and its extra outward turn in degrees. `None` when nothing leaves the
    default. The second value goes into the report."""
    if shape is not None:
        key = str(shape).strip().lower().replace("_", "-").replace(" ", "-")
        if key in ("default", "natural"):
            preset: dict[str, float] = {}
        elif key in SHAPES:
            preset = SHAPES[key]
        else:
            raise ValueError(f"person: unknown bust_shape {shape!r}; one of {', '.join(SHAPES)}")
    else:
        key, preset = None, {}
    rng = None if seed is None else _Rng(int(seed))
    vals: list[float] = []
    for name in DIALS:
        given = dials.get(name)
        spread = 0.0 if rng is None else SPREAD * rng.bell()
        if given is not None:
            v = float(given)
            if v != v:
                raise ValueError(f"person: {name} is not a number")
        else:
            v = min(1.0, max(0.0, float(preset.get(name, 0.5)) + spread))
        vals.append(v)
    a = 0.0 if asymmetry is None else float(asymmetry)
    if a < 0.0 or a != a:
        raise ValueError("person: bust_asymmetry runs from 0 (matched) to 1")
    sides = [vals + [1.0, 0.0, 0.0], vals + [1.0, 0.0, 0.0]]
    if a > 0.0:
        r = _Rng(0 if seed is None else int(seed) + 7919)
        d_size = 0.5 * a * ASYM_SIZE * r.signed(ASYM_LEAST)
        d_h = 0.5 * a * ASYM_HEIGHT_M * r.signed(ASYM_LEAST)
        d_t = 0.5 * a * ASYM_TURN_DEG * r.signed(ASYM_LEAST)
        sides[0][6:] = [1.0 + d_size, d_h, d_t]
        sides[1][6:] = [1.0 - d_size, -d_h, -d_t]
    info = {
        "shape": key,
        "dials": {n: round(v, 4) for n, v in zip(DIALS, vals)},
        "asymmetry": round(a, 4),
        "seed": seed,
    }
    plain = all(v == 0.5 for v in vals) and a == 0.0
    return (None if plain else sides), info
