import os
import random
from pathlib import Path as _FilePath
from types import ModuleType
from typing import Any, Callable, Iterator, Literal, Mapping, Sequence, TypeVar

__version__: str

_T = TypeVar("_T")

PointLike = Point | tuple[float, float, float]
ColorLike = str | Color
ColorOrList = ColorLike | Sequence[ColorLike]
PartLike = Part | Group | Socket | Skeleton | Collider | Asset | list["PartLike"] | tuple["PartLike", ...]
PoseTurn = tuple[str, float]
PoseValue = PoseTurn | PointLike | Sequence[PoseTurn | PointLike]

class ImageMissingError(FileNotFoundError):
    """Raised when `mw.image(name)` cannot locate `textures/<name>.*` beside the script."""

    image_name: str
    textures_dir: _FilePath

class Image:
    """An immutable imported picture usable as a material base or surface decal."""

    @property
    def name(self) -> str: ...
    @property
    def size(self) -> float: ...
    @property
    def kind(self) -> str | None: ...
    @property
    def metal(self) -> float | None: ...
    @property
    def roughness(self) -> float | None: ...
    @property
    def relief(self) -> float: ...
    @property
    def delight(self) -> bool: ...
    @property
    def tile(self) -> str: ...
    @property
    def rotate(self) -> float: ...
    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...
    @property
    def sha256(self) -> str: ...
    @property
    def source(self) -> str: ...
    def __repr__(self) -> str: ...
    def __eq__(self, other: object) -> bool: ...

class Color:
    """An immutable sRGB colour, optionally carrying a palette entry name."""

    def __init__(self, hex: str, name: str | None = None) -> None:
        """Create a Color from an sRGB hex string ('#rrggbb' or '#rgb') and optional name."""
        ...

    @property
    def name(self) -> str | None:
        """Palette entry name, or None for a plain hex colour."""
        ...

    @property
    def hex(self) -> str:
        """Canonical lowercase '#rrggbb' sRGB hex string."""
        ...

    def __str__(self) -> str:
        """Return the canonical '#rrggbb' hex string."""
        ...

    def __eq__(self, other: object) -> bool:
        """Return True if other is a Color with the same name and hex value."""
        ...

    def __hash__(self) -> int:
        """Return a hash consistent with Color equality."""
        ...

    def __repr__(self) -> str:
        """Return a readable representation of the Color."""
        ...

class Palette:
    """An immutable collection of named colours accessible by key or attribute."""

    @property
    def name(self) -> str | None:
        """Optional palette name from a palette JSON file."""
        ...

    @property
    def colors(self) -> dict[str, Color]:
        """Dictionary mapping colour names to Color instances."""
        ...

    def __getitem__(self, key: str) -> Color:
        """Look up a named Color; raises KeyError with suggestions if unknown."""
        ...

    def __getattr__(self, name: str) -> Color:
        """Look up a named Color by attribute; raises AttributeError with suggestions if unknown."""
        ...

    def __contains__(self, key: object) -> bool:
        """Return True if a colour name exists in the palette."""
        ...

    def __len__(self) -> int:
        """Return the number of colours in the palette."""
        ...

    def __iter__(self) -> Iterator[str]:
        """Iterate over colour names in the palette."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Palette."""
        ...

class Point:
    """A position in metres in asset space (+X left, +Y up, +Z front)."""

    def __init__(self, x: float, y: float, z: float) -> None:
        """Create a Point from finite coordinates in metres."""
        ...

    @property
    def x(self) -> float:
        """Coordinate along the asset's left (+X) / right (-X) axis in metres."""
        ...

    @property
    def y(self) -> float:
        """Coordinate along the up (+Y) / down (-Y) axis in metres."""
        ...

    @property
    def z(self) -> float:
        """Coordinate along the asset's front (+Z) / back (-Z) axis in metres."""
        ...

    @property
    def normal(self) -> Point | None:
        """Unit outward surface normal when returned by face_point() or surface_at(), else None."""
        ...

    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> Point:
        """Return a new Point shifted along named asset-space directions in metres."""
        ...

    def __add__(self, other: PointLike) -> Point:
        """Return the component-wise sum with a Point or 3-tuple."""
        ...

    def __radd__(self, other: PointLike) -> Point:
        """Return the component-wise sum with a 3-tuple on the left."""
        ...

    def __sub__(self, other: PointLike) -> Point:
        """Return the component-wise difference with a Point or 3-tuple."""
        ...

    def __rsub__(self, other: PointLike) -> Point:
        """Return the component-wise difference from a 3-tuple on the left."""
        ...

    def __mul__(self, scalar: float) -> Point:
        """Return the Point scaled by a finite number."""
        ...

    def __rmul__(self, scalar: float) -> Point:
        """Return the Point scaled by a finite number on the left."""
        ...

    def __truediv__(self, scalar: float) -> Point:
        """Return the Point divided by a finite non-zero number."""
        ...

    def __neg__(self) -> Point:
        """Return the negated Point."""
        ...

    def __pos__(self) -> Point:
        """Return an identical Point."""
        ...

    def __len__(self) -> int:
        """Return 3."""
        ...

    def __getitem__(self, index: int) -> float:
        """Return coordinate at index 0 (x), 1 (y), or 2 (z)."""
        ...

    def __iter__(self) -> Iterator[float]:
        """Yield x, y, z for tuple unpacking."""
        ...

    def __eq__(self, other: object) -> bool:
        """Return True if other is a Point with equal coordinates."""
        ...

    def __hash__(self) -> int:
        """Return a hash consistent with Point equality."""
        ...

    def __repr__(self) -> str:
        """Return a readable representation of the Point."""
        ...

ORIGIN: Point
"""The asset-space origin Point(0.0, 0.0, 0.0)."""

class Path:
    """An immutable 3D curve or path sampled adaptively by the engine."""

    @property
    def length(self) -> float:
        """Total arc length of the path in metres."""
        ...

    @property
    def closed(self) -> bool:
        """True if this path forms a closed loop."""
        ...

    def at(self, fraction: float) -> Point:
        """Return the Point at arc-length fraction in [0.0, 1.0]."""
        ...

    def direction(self, fraction: float) -> Point:
        """Return the unit tangent direction Point at arc-length fraction in [0.0, 1.0]."""
        ...

    def then(self, other: Path) -> Path:
        """Join this path end-to-start with other (error if endpoints are > 1 mm apart)."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Path."""
        ...

class Socket:
    """An immutable named attachment point with a facing direction and zero size."""

    @property
    def name(self) -> str:
        """Unique node name for the socket in the exported glTF."""
        ...

    @property
    def bounds(self) -> tuple[Point, Point]:
        """Zero-size bounding box (position, position) in asset space."""
        ...

    @property
    def size(self) -> tuple[float, float, float]:
        """Zero size (0.0, 0.0, 0.0)."""
        ...

    def at(self, anchor: str = "center") -> Point:
        """Return the socket's position in asset space."""
        ...

    def place(self, anchor: str, at: PointLike) -> Socket:
        """Return a new Socket moved to position at."""
        ...

    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> Socket:
        """Return a new Socket translated along named asset-space directions in metres."""
        ...

    def turn(
        self,
        degrees: float,
        about: str = "up",
        around: PointLike | None = None,
    ) -> Socket:
        """Return a new Socket rotated (position and facing) counter-clockwise about a direction."""
        ...

    def named(self, name: str) -> Socket:
        """Return a new Socket with the given non-empty name."""
        ...

    def mirrored(
        self,
        across: str = "left",
        *,
        at: PointLike = ...,
        name: str | None = None,
    ) -> Socket:
        """Return a new Socket reflected across the plane through at facing across."""
        ...

    def on(self, bone: Bone) -> Socket:
        """Return a new Socket rigidly attached to bone."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Socket."""
        ...

class Opening:
    """An immutable rectangular opening specification for wall() and boards()."""

    @property
    def at(self) -> float:
        """Distance of the opening centre along the wall from start, in metres."""
        ...

    @property
    def width(self) -> float:
        """Width of the opening along the wall, in metres."""
        ...

    @property
    def height(self) -> float:
        """Height of the opening, in metres."""
        ...

    @property
    def sill(self) -> float:
        """Height of the opening bottom above the wall's base, in metres (0.0 for doors)."""
        ...

    @property
    def top(self) -> str:
        """Top profile shape: 'flat', 'round', 'pointed', or 'segment'."""
        ...

    @property
    def rise(self) -> float | None:
        """Optional arch rise in metres (None for default)."""
        ...

    @property
    def name(self) -> str | None:
        """Optional opening name, or None (auto-named opening_1, opening_2, ...)."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Opening."""
        ...

class Part:
    """An immutable 3D primitive shape in asset space."""

    @property
    def name(self) -> str | None:
        """Optional part name, or None if unnamed."""
        ...

    @property
    def bone(self) -> str | None:
        """Name of the bone this part is on (`.on(bone)`), or None when unbound or skinned to a chain."""
        ...

    @property
    def bounds(self) -> tuple[Point, Point]:
        """Axis-aligned bounding box (min, max) in asset space."""
        ...

    @property
    def size(self) -> tuple[float, float, float]:
        """Bounding-box dimensions (width, height, depth) in metres."""
        ...

    def at(self, anchor: str = "center") -> Point:
        """Return the Point at a named anchor on the axis-aligned bounding box."""
        ...

    def place(self, anchor: str, at: PointLike) -> Part:
        """Return a new Part moved so that self.at(anchor) equals at."""
        ...

    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> Part:
        """Return a new Part translated along named asset-space directions in metres."""
        ...

    def turn(
        self,
        degrees: float,
        about: str = "up",
        around: PointLike | None = None,
    ) -> Part:
        """Return a new Part rotated counter-clockwise by degrees about a named direction."""
        ...

    def scale(
        self,
        x: float,
        y: float | None = None,
        z: float | None = None,
        *,
        around: PointLike | None = None,
    ) -> Part:
        """Return a new Part scaled along the asset's axes (one factor or x, y, z) about `around` (default: its centre), with its joint, skin binding and morphs."""
        ...

    def named(self, name: str) -> Part:
        """Return a new Part with the given non-empty name."""
        ...

    def hinge(
        self,
        at: PointLike,
        about: str,
        *,
        max: float,
        min: float = 0.0,
    ) -> Part:
        """Return a new Part with a hinge joint turning about a line through at along about."""
        ...

    def slider(
        self,
        toward: str,
        *,
        max: float,
        min: float = 0.0,
    ) -> Part:
        """Return a new Part with a sliding joint moving along direction toward in metres."""
        ...

    def spin(self, at: PointLike, about: str) -> Part:
        """Return a new Part with a limitless spinning joint turning about a line through at along about."""
        ...

    def texels(self, *, weight: float | None = None, share: bool | None = None) -> Part:
        """Slice 35: texture for this part. `weight=2` packs its charts at twice the asset's
        density on each side (parts seen close), `weight=0` gives it a token chart (faces nobody
        sees). `share=False` stops it sharing texture space with equal copies."""
        ...
    def copy(self, name: str | None = None) -> Part:
        """Slice 35: an equal copy that shares texture space with this part (move or turn it)."""
        ...
    def smooth(self, crease: float = 40.0) -> Part:
        """Return a new Part shaded smoothly across edges meeting at less than crease degrees."""
        ...

    def bend(
        self,
        degrees: float,
        *,
        along: str = "front",
        toward: str = "up",
        at: PointLike | str | float | None = None,
    ) -> Part:
        """Return a new Part bent along direction along toward direction toward by degrees."""
        ...

    def twist(self, degrees: float, *, along: str = "up") -> Part:
        """Return a new Part twisted along direction along by degrees from start to end."""
        ...

    def edge(self, which: str) -> Path:
        """Return an edge of a box Part (e.g. 'top front') as a Path (only valid on box() parts)."""
        ...

    def along(
        self,
        path: Path | Selection,
        *,
        count: int | None = None,
        spacing: float | None = None,
        align: bool = True,
        start: float = 0.0,
        end: float = 1.0,
        name: str | None = None,
        inset: float | None = None,
        on: Selection | str | None = None,
    ) -> Group:
        """Place copies of this Part along path, aligning front along path direction when align=True.

        With an edge Selection (`box.edges(sharper=30)`): copies (rivets, bolts) along each run
        of edges, bottom on the surface and up along its normal; `inset` moves each row that far
        onto the faces beside the edge (only faces in `on`); `count` is per run of edges.
        """
        ...

    def band(
        self,
        lower: float,
        upper: float,
        *,
        thickness: float,
        color: ColorLike | None = None,
        material: Material | None = None,
        name: str | None = None,
    ) -> Part:
        """Return a new lathe Part wrapping a lathe or cylinder between heights lower and upper."""
        ...

    def pin(
        self,
        where: str | tuple[float, float] | Sequence[str | tuple[float, float]],
        *,
        at: PointLike | None = None,
    ) -> Part:
        """Pin an edge, corner, or (u, v) points of a cloth part (optionally at a world Point)."""
        ...

    def pin_to(
        self,
        target: Part | Group,
        *,
        along: str = "top",
        every: float | None = None,
        count: int | None = None,
    ) -> Part:
        """Hang a cloth edge along a rod/bar Part or Group with spaced pins or rings."""
        ...

    def drape_over(self, *targets: Part | Group | Sequence[Part | Group]) -> Part:
        """Register supporting Part(s) or Group(s) for cloth collision during settle()."""
        ...

    def settle(
        self,
        *,
        gravity: float = 1.0,
        stiffness: float | str = 0.5,
        wind: PointLike = (0.0, 0.0, 0.0),
        steps: int | str = "auto",
        floor: float | None = 0.0,
    ) -> Part:
        """Run deterministic cloth relaxation under gravity, wind, pins, and collisions."""
        ...

    def tear(
        self,
        at: tuple[float, float],
        *,
        size: float = 0.08,
        seed: int | None = None,
    ) -> Part:
        """Cut a closed hemmed jagged tear hole at cloth pattern UV (u, v) in [0, 1]."""
        ...

    def fray(
        self,
        edge: str = "bottom",
        *,
        depth: float = 0.06,
        seed: int | None = None,
    ) -> Part:
        """Raggedly fray a cloth edge inward by up to depth metres while keeping the hem closed."""
        ...

    def cut_edge(
        self,
        edge: str = "bottom",
        shape: str = "tails",
        *,
        count: int = 2,
        depth: float | None = None,
    ) -> Part:
        """Cut a cloth edge into tails, point, scallop, or battlement tabs with a closed hem."""
        ...

    def opening_point(self, name: str, where: str = "center") -> Point:
        """Return a Point on the named opening's box (only valid on parts created by wall())."""
        ...

    def mirrored(
        self,
        across: str = "left",
        *,
        at: PointLike = ...,
        name: str | None = None,
    ) -> Part:
        """Return a new Part reflected across the plane through at facing across, with outward normals."""
        ...

    def repeat(
        self,
        count: int,
        *,
        toward: str,
        spacing: float,
        name: str | None = None,
    ) -> Group:
        """Return a Group of count copies spaced by spacing metres toward direction toward."""
        ...

    def on(self, bone: Bone) -> Part:
        """Return a new Part rigidly attached to bone (100% weight)."""
        ...

    def skin(self, *bones: Bone | Sequence[Bone] | Skeleton, blend: float = 0.15) -> Part:
        """Return a new loft Part smoothly skinned along a chain of bones; `skin(rig)` binds any
        part to a whole rig with automatic weights (as `rig.bind(part)`)."""
        ...

    def around(
        self,
        count: int,
        *,
        about: str = "up",
        at: PointLike | None = None,
        start: float = 0.0,
        name: str | None = None,
    ) -> Group:
        """Return a Group of count copies evenly rotated 360/count deg about a direction through at."""
        ...

    def displace(
        self,
        amount: float,
        *,
        scale: float = 1.0,
        seed: int | None = None,
        along: str | None = None,
        kind: str = "smooth",
        detail: float | None = None,
    ) -> Part:
        """Displace vertices up to amount metres using deterministic 3D noise (smooth|ridged|cellular|layered); optional detail subdivides edges longer than detail metres first."""
        ...

    def subdivide(self, edge: float) -> Part:
        """Split edges longer than `edge` metres, keeping the mesh closed and preserving UVs and colours."""
        ...

    def gradient(
        self,
        start_color: ColorLike,
        end_color: ColorLike,
        *,
        along: str = "up",
        start: float = 0.0,
        end: float = 1.0,
    ) -> Part:
        """Blend per-vertex colours from start_color to end_color across bounds along direction along."""
        ...

    def cover(
        self,
        color: ColorLike,
        *,
        facing: str = "up",
        within: float = 35.0,
        amount: float = 1.0,
        soft: float = 0.0,
        shell: float = 0.0,
        grain: float = 0.2,
        sheltered: bool = True,
        kind: str | None = None,
        over_stain: bool = False,
        seed: int | None = None,
    ) -> Part | Group:
        """Cover faces facing `facing`. `kind` may be `'snow'`, `'dust'`, `'lichen'` (crusty rosettes with normal relief), or `'moss'` (cushions in crevices and tops). `soft` (0..1) blends noise-broken patches per texel in baked styles; `shell` (>0 m) builds a closed `<part>_cover` offset part."""
        ...

    def stain(
        self,
        color: ColorLike,
        from_ground: float = 0.15,
        amount: float = 0.6,
        *,
        seed: int | None = None,
    ) -> Part:
        """Add noise-broken soil, damp, or mud staining rising `from_ground` metres from `y = 0` in every style."""
        ...

    def texture(
        self,
        kind: str,
        *,
        scale: float = 1.0,
        strength: float = 1.0,
        accent: ColorLike | None = None,
        seed: int | None = None,
    ) -> Part:
        """Apply a seeded tileable procedural texture modulating the part's colour."""
        ...

    def grime(
        self,
        color: ColorLike,
        *,
        below: float = 1.0,
        fade: float = 0.4,
        amount: float = 0.6,
        seed: int | None = None,
    ) -> Part:
        """Bake ground-hugging damp, moss, or dirt patches up to `below` metres into this part's texture."""
        ...

    def streaks(
        self,
        color: ColorLike,
        *,
        amount: float = 0.3,
        seed: int | None = None,
    ) -> Part:
        """Bake faint vertical weathering streaks down from horizontal ledges into this part's texture."""
        ...

    def face_point(self, face: str, uv: tuple[float, float] = (0.5, 0.5)) -> Point:
        """Return a surface point on the named face at (u, v) in [0, 1]^2 with its outward .normal."""
        ...

    def seat(
        self,
        on: Part | Group,
        at: str | PointLike = "top",
        uv: tuple[float, float] = (0.5, 0.5),
        *,
        along: str | PointLike | None = None,
        axis: str | PointLike | None = "up",
        clearance: float = 0.0,
        spin: float = 0.0,
    ) -> Part:
        """Turn and move this part so it rests on `on`. `at` is a face name with `uv` across it, or a point
        from which a ray is cast along `along` (a direction word or vector) to the surface. `axis` is
        turned to the surface normal, the part moves out by its own extent plus `clearance` metres (a
        negative clearance sinks it in), then spins `spin` degrees about the normal."""
        ...

    def flush(
        self,
        in_: Part | Group,
        *,
        inset: float = 0.0,
        gap: float = 0.0,
        at: str | None = None,
    ) -> Part:
        """Size and place this part to fill an opening in `in_` with optional gap and inset."""
        ...

    def surface_at(self, t: float, angle: float = 0.0) -> Point:
        """Return a point on the surface of a tube/cylinder/lathe at fraction `t` and angle (deg), with `.normal`."""
        ...

    def chip(
        self,
        amount: float | int | None = None,
        *,
        count: int | None = None,
        size: float = 0.02,
        edges: str = "corners",
        corners: float = 0.5,
        seed: int | None = None,
    ) -> Part:
        """Knock irregular chips off corners/edges (`chip(count, size=, edges=)`) or legacy bevel chips (`chip(amount, corners=)`)."""
        ...

    def material(self, material: Material) -> Part:
        """Attach a layered physically based Material (from mw.material(...)) to this part."""
        ...

    def decal(
        self,
        image: Image,
        *,
        on: str,
        at: tuple[float, float] = (0.0, 0.0),
        size: float | tuple[float, float],
        rotate: float = 0.0,
        layer: str = "paint",
        key: ColorLike | None = None,
    ) -> Part:
        """Project or wrap an imported picture onto this part's surface (baked into the atlas in every style)."""
        ...

    def text(
        self,
        text: str,
        *,
        on: str = "front",
        at: tuple[float, float] = (0.0, 0.0),
        height: float = 0.02,
        color: ColorLike = "#1d1a17",
        rotate: float = 0.0,
        layer: str = "print",
        weight: float = 1.0,
        background: ColorLike | None = None,
    ) -> Part:
        """Write `text` on the part in the engine's own single-stroke font, as a decal: `height` is
        the capitals' height in metres, `on` and `at` as for decal() (`on="around"` wraps a lathe),
        lines split at "\\n" and centred, small letters set as small capitals. Same text, same bytes."""
        ...

    def cut(
        self,
        other: PartLike | Sequence[PartLike],
        *,
        cap_color: ColorLike | None = None,
        cap_material: Material | None = None,
    ) -> Part:
        """Slice 29c: this closed solid with `other` (a closed part, group, or list of them) cut away.
        Each solid's faces keep their colour, material and UVs; faces the cut makes take the cutter's
        (or `cap_color`/`cap_material`). A cutter that misses warns `boolean_missed`; an open part
        is an error."""
        ...

    def union(self, other: PartLike | Sequence[PartLike]) -> Part:
        """Slice 29c: one closed solid of this part and `other`, the faces inside each other removed
        (unlike `merge`, which keeps every piece's mesh as it is)."""
        ...

    def intersect(
        self,
        other: PartLike | Sequence[PartLike],
        *,
        cap_color: ColorLike | None = None,
        cap_material: Material | None = None,
    ) -> Part:
        """Slice 29c: the solid that both this part and `other` fill."""
        ...

    def drill(
        self,
        diameter: float,
        *,
        on: str = "front",
        at: tuple[float, float] | Sequence[tuple[float, float]] = (0.0, 0.0),
        depth: float | None = None,
        countersink: float | None = None,
    ) -> Part:
        """Slice 29c: round holes of `diameter` from the named side (`at` in metres from the part's
        centre as the side is seen, right and up; a list drills several), through the part when
        `depth` is None, with a 90° countersink of that top diameter. Each hole is listed in
        report["holes"] with its declared size."""
        ...

    def engrave(
        self,
        shape: Shape2D | Sequence[tuple[float, float]],
        depth: float,
        *,
        on: str = "front",
        at: tuple[float, float] = (0.0, 0.0),
        color: ColorLike | None = None,
        material: Material | None = None,
    ) -> Part:
        """Slice 29c: cut a 2D shape (`mw.text`, `mw.circle`, `mw.rect`, a point list) `depth` into a
        face (`on="around"` wraps the round side of a cylinder or lathe), as geometry. A shape that
        does not fit the face warns `text_overflow` (or `shape_overflow`)."""
        ...

    def emboss(
        self,
        shape: Shape2D | Sequence[tuple[float, float]],
        height: float,
        *,
        on: str = "front",
        at: tuple[float, float] = (0.0, 0.0),
        color: ColorLike | None = None,
        material: Material | None = None,
    ) -> Part:
        """Slice 29c: raise a 2D shape `height` from a face, as geometry (see engrave)."""
        ...

    def detail(self, tag: str) -> Part:
        """Tag this part's detail level ('fine', 'mid', or 'main'); toon omits 'fine' and far='auto' drops 'fine'/'mid'."""
        ...

    def outline(self, width: float | None) -> Part:
        """Override this part's toon outline thickness in metres, or pass None to disable its outline."""
        ...

    def glow(self, color: ColorLike, strength: float = 2.0) -> Part:
        """Attach emissive glow colour and strength (KHR_materials_emissive_strength + bloom)."""
        ...

    def facet(
        self,
        count: int,
        *,
        depth: float = 0.15,
        seed: int | None = None,
        block: int | None = None,
    ) -> Part:
        """Clip a closed part (or one block of a course when block= is given) by count seeded planes."""
        ...

    def split(
        self,
        pieces: int,
        *,
        seed: int | None = None,
        gap: float = 0.0,
        name: str | None = None,
        block: int | None = None,
    ) -> Group:
        """Fracture a closed part (or one block of a course) into seeded Voronoi chunks with optional gap."""
        ...

    def reduce(self, triangles: int) -> Part:
        """Simplify this closed part via quadric edge collapse to at most `triangles` triangles."""
        ...

    def subdivide_smooth(
        self,
        levels: int = 2,
        *,
        crease: float | Mapping[Any, Any] | None = None,
        crease_deg: float = 45.0,
    ) -> Part:
        """Apply Catmull-Clark smooth subdivision preserving creased edges."""
        ...

    def remesh(
        self,
        target: int = 1200,
        *,
        quads: bool = True,
        feature_deg: float = 38.0,
    ) -> Part:
        """Remesh into an even isotropic or mostly-quad mesh following the shape."""
        ...

    @property
    def face_count(self) -> int:
        """Number of polygon faces (quads + tris) on a cage, subdivided, or remeshed part."""
        ...

    @property
    def quad_count(self) -> int:
        """Number of quad faces on a cage, subdivided, or remeshed part."""
        ...

    @property
    def quad_ratio(self) -> float:
        """Fraction of faces that are quads in [0.0, 1.0]."""
        ...

    def faces(
        self,
        name: str | None = None,
        *,
        facing: str | None = None,
        within: float | None = None,
    ) -> Selection:
        """Select faces by rule: 'top', 'bottom', 'front', 'back', 'left', 'right' (the outermost
        faces that way), 'sides', 'all', 'new' (made by the last edit), or facing=direction
        within `within` degrees (default 30)."""
        ...

    def edges(
        self,
        *,
        sharper: float | None = None,
        on: Selection | str | None = None,
        along: str | None = None,
        loop: int | None = None,
    ) -> Selection:
        """Select edges: sharper than `sharper` degrees, round faces `on`, running `along` a
        direction (within 10 degrees), or the `loop`-th edge ring of a lathe or tube (negative
        counts from the end)."""
        ...

    def inset(
        self,
        faces: Selection | str,
        amount: float,
        *,
        depth: float = 0.0,
        material: Material | None = None,
    ) -> Part:
        """Inset each selected face by `amount` (a frame around a smaller face); depth > 0 sinks
        the inner face on straight walls (a recessed panel), depth < 0 raises it."""
        ...

    def extrude(
        self,
        faces: Selection | str,
        distance: float,
        *,
        taper: float = 0.0,
        steps: int = 1,
        material: Material | None = None,
    ) -> Part:
        """Push the selected faces out along their normal (negative pushes in: vents, sockets);
        `taper` shrinks the end by that fraction, `steps` adds rings along the walls."""
        ...

    def bevel(
        self,
        edges: Selection | str,
        width: float,
        *,
        segments: int = 2,
        profile: float = 0.5,
        material: Material | None = None,
    ) -> Part:
        """Round or chamfer the selected edges: `segments` 1 is a chamfer, `profile` 0.5 round,
        lower is concave, higher is boxier. 'sharp' bevels every sharp edge."""
        ...

    def loop_cut(self, edges: Selection, count: int = 1) -> Part:
        """Add `count` evenly spaced edge loops across the ring of quads crossing `edges`."""
        ...

    def knife(
        self,
        shape: Sequence[tuple[float, float]],
        *,
        on: Selection | str,
        at: tuple[float, float] | Sequence[tuple[float, float]] = (0.0, 0.0),
        depth: float = 0.002,
        width: float = 0.003,
        material: Material | None = None,
    ) -> Part:
        """Cut the outline `shape` (x across, y up as seen from outside) into the face(s) `on`,
        once per `at` offset from their centre: a groove `width` wide and `depth` deep, or with
        depth=0 an imprinted face that faces('new') selects for extrude()."""
        ...

    def solidify(self, thickness: float, *, material: Material | None = None) -> Part:
        """Give an open shell (sheet, uncapped tube or lathe, open cage) real thickness inward
        (negative goes outward), with a rim joining both sides."""
        ...

    def fill(
        self,
        level: float | None = None,
        *,
        height: float | None = None,
        material: Material | None = None,
        color: ColorLike | None = None,
        meniscus: bool = False,
        gap: float = 0.0003,
        name: str | None = None,
    ) -> Part:
        """A new closed part filling this hollow part's inside (a lathe, box or extrude made with
        wall=, or any open cavity) up to `level` (a fraction of the inside height) or `height`
        (metres above the inner floor), following the inner wall `gap` inside it; `meniscus`
        makes the surface climb the wall. For liquids, sand, grain and soup."""
        ...

    def fur(
        self,
        length: float,
        density: float,
        *,
        groom: Groom | None = None,
        color: ColorLike | None = None,
        tip: ColorLike | None = None,
        width: float | None = None,
        segments: int | None = None,
        patches: Sequence[FurPatch] | None = None,
        only: Sequence[FurPatch] | None = None,
        alpha: str = "mask",
        seed: int | None = None,
        name: str | None = None,
    ) -> Part:
        """A new part of fur cards grown over this part's surface: `density` cards per square
        metre, each `length` metres (varied by seed), 2 to 4 segment strips combed by `groom`,
        coloured `color` at the root and `tip` at the tip; `patches` change length, density,
        colour or flow by region (their density and length are factors); `only` grows cards inside
        the given patches alone. Alpha-tested ('mask') or 'blend'. Cards follow this part's bones;
        toon and flat draw them as a few large tufts."""
        ...

    def hair(
        self,
        length: float,
        density: float,
        *,
        groom: Groom | None = None,
        color: ColorLike | None = None,
        tip: ColorLike | None = None,
        width: float | None = None,
        segments: int | None = None,
        patches: Sequence[FurPatch] | None = None,
        only: Sequence[FurPatch] | None = None,
        alpha: str = "mask",
        seed: int | None = None,
        name: str | None = None,
    ) -> Part:
        """Like `fur` with long, narrow, drooping strands (a head of hair, a mane, a beard)."""
        ...

    def feathers(
        self,
        feather: Feather,
        density: float,
        *,
        groom: Groom | None = None,
        patches: Sequence[FurPatch] | None = None,
        only: Sequence[FurPatch] | None = None,
        alpha: str = "mask",
        seed: int | None = None,
        name: str | None = None,
    ) -> Part:
        """A new part of overlapping feather cards over this part's surface, laid by `groom`."""
        ...

    def shade(self, mode: str = "weighted", *, crease: float | None = None) -> Part:
        """Shading of this part: 'weighted' (flat faces, smooth bevels; the realistic default for
        bevelled parts), 'smooth' or 'flat'. `crease` in degrees (weighted 50, smooth 40)."""
        ...

    def push(
        self,
        at: PointLike | Selection | str,
        radius: float | None = None,
        depth: float | None = None,
        *,
        falloff: str = "smooth",
        toward: str | None = None,
    ) -> Part:
        """Dent the surface in by `depth` at the point `at` (fading to nothing at `radius`), or move
        selected faces in with a `radius` band round them. falloff: 'smooth', 'sphere', 'sharp'
        or 'linear'. The mesh is refined where the dent bends it; the centre moves exactly `depth`."""
        ...

    def pull(
        self,
        at: PointLike | Selection | str,
        radius: float | None = None,
        depth: float | None = None,
        *,
        falloff: str = "smooth",
        toward: str | None = None,
    ) -> Part:
        """The opposite of `push`: a bulge `depth` out at `at`, or selected faces moved out."""
        ...

    def inflate(
        self,
        amount: float,
        *,
        where: Selection | str | None = None,
        radius: float = 0.0,
        falloff: str = "smooth",
    ) -> Part:
        """Move the surface out along its own normals by `amount` (negative shrinks): the whole
        part, or the faces `where` with a `radius` band round them."""
        ...

    def pinch(
        self,
        at: PointLike,
        radius: float,
        amount: float,
        *,
        around: str | None = None,
        falloff: str = "smooth",
    ) -> Part:
        """Draw the surface toward the point `at` by the fraction `amount` (0 to below 1) at the
        centre, fading out at `radius`; with `around='up'`, toward the line through `at` (a waist)."""
        ...

    def deform(self, lattice: Lattice) -> Part:
        """Bend this part by a lattice from `mw.lattice(...)` whose points have been moved."""
        ...

    def wrap_onto(self, target: Part | Group, *, offset: float = 0.0005) -> Part:
        """Lay this part onto `target`'s surface: the faces that look at the target follow it
        `offset` above, and the rest keeps its height above them (a strap, a patch, a label)."""
        ...

    def bake_from(self, high: Part | Group) -> Part:
        """In realistic/painted styles, bake this part's normal map and occlusion from `high` (per-part exploded)."""
        ...

    def height_at(self, x: float, z: float) -> float:
        """Height of this part's highest surface straight above or below `(x, z)` (ValueError if none)."""
        ...

    def collide(self, kind: str) -> Part:
        """Set this part's collision shape kind: 'box', 'capsule', 'convex', 'mesh', or 'none'."""
        ...

    def morph(
        self,
        name: str,
        target: Part | Callable[[Part], Part] | None = None,
        *,
        scale: float | tuple[float, float, float] | None = None,
        anchor: str = "bottom",
        at: PointLike | None = None,
        radius: float | None = None,
    ) -> Part:
        """Attach a named morph target (Godot blend shape) from a deformed copy, callback, or scale."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Part."""
        ...

class Group:
    """An immutable named hierarchy node containing Parts, Groups, and/or Sockets."""

    def height_at(self, x: float, z: float) -> float:
        """Height of the group's highest surface straight above or below `(x, z)` (ValueError if none)."""
        ...

    @property
    def name(self) -> str:
        """Group name used as a parent node name in glTF."""
        ...

    @property
    def bounds(self) -> tuple[Point, Point]:
        """Axis-aligned bounding box (min, max) enclosing geometry children."""
        ...

    @property
    def size(self) -> tuple[float, float, float]:
        """Bounding-box dimensions (width, height, depth) in metres."""
        ...

    def at(self, anchor: str = "center") -> Point:
        """Return the Point at a named anchor on the group's bounding box."""
        ...

    def place(self, anchor: str, at: PointLike) -> Group:
        """Return a new Group moved so that self.at(anchor) equals at."""
        ...

    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> Group:
        """Return a new Group translated along named asset-space directions in metres."""
        ...

    def turn(
        self,
        degrees: float,
        about: str = "up",
        around: PointLike | None = None,
    ) -> Group:
        """Return a new Group rotated counter-clockwise by degrees about a named direction."""
        ...

    def scale(
        self,
        x: float,
        y: float | None = None,
        z: float | None = None,
        *,
        around: PointLike | None = None,
    ) -> Group:
        """Return a new Group scaled along the asset's axes about `around` (default: its centre): parts, sockets, joints and any Skeleton it carries."""
        ...

    def named(self, name: str) -> Group:
        """Return a new Group with the given non-empty name."""
        ...

    def hinge(
        self,
        at: PointLike,
        about: str,
        *,
        max: float,
        min: float = 0.0,
    ) -> Group:
        """Return a new Group with a hinge joint turning about a line through at along about."""
        ...

    def slider(
        self,
        toward: str,
        *,
        max: float,
        min: float = 0.0,
    ) -> Group:
        """Return a new Group with a sliding joint moving along direction toward in metres."""
        ...

    def spin(self, at: PointLike, about: str) -> Group:
        """Return a new Group with a limitless spinning joint turning about a line through at along about."""
        ...

    def texels(self, *, weight: float | None = None, share: bool | None = None) -> Group:
        """Slice 35: `part.texels(...)` for every part in the group."""
        ...
    def copy(self, name: str | None = None) -> Group:
        """Slice 35: every part copied; each copy shares texture space with its original."""
        ...
    def smooth(self, crease: float = 40.0) -> Group:
        """Return a new Group with smooth shading applied to all descendant parts."""
        ...

    def bend(
        self,
        degrees: float,
        *,
        along: str = "front",
        toward: str = "up",
        at: PointLike | str | float | None = None,
    ) -> Group:
        """Return a new Group bent along direction along toward direction toward by degrees."""
        ...

    def twist(self, degrees: float, *, along: str = "up") -> Group:
        """Return a new Group twisted along direction along by degrees from start to end."""
        ...

    def along(
        self,
        path: Path | Selection,
        *,
        count: int | None = None,
        spacing: float | None = None,
        align: bool = True,
        start: float = 0.0,
        end: float = 1.0,
        name: str | None = None,
        inset: float | None = None,
        on: Selection | str | None = None,
    ) -> Group:
        """Place copies of this Group along path, aligning front along path direction when align=True.

        With an edge Selection, as Part.along: copies along the edges, `inset` onto faces `on`.
        """
        ...

    def ridge_point(self, where: str = "center") -> Point:
        """Return a Point on the top ridge line of a Group created by roof()."""
        ...

    def mirrored(
        self,
        across: str = "left",
        *,
        at: PointLike = ...,
        name: str | None = None,
    ) -> Group:
        """Return a new Group reflected across the plane through at facing across (flipping hinge signs)."""
        ...

    def repeat(
        self,
        count: int,
        *,
        toward: str,
        spacing: float,
        name: str | None = None,
    ) -> Group:
        """Return a Group of count copies spaced by spacing metres toward direction toward."""
        ...

    def on(self, bone: Bone) -> Group:
        """Return a new Group with every child rigidly attached to bone."""
        ...

    def around(
        self,
        count: int,
        *,
        about: str = "up",
        at: PointLike | None = None,
        start: float = 0.0,
        name: str | None = None,
    ) -> Group:
        """Return a Group of count copies evenly rotated 360/count deg about a direction through at."""
        ...

    def displace(
        self,
        amount: float,
        *,
        scale: float = 1.0,
        seed: int | None = None,
        along: str | None = None,
        kind: str = "smooth",
        detail: float | None = None,
    ) -> Group:
        """Displace vertices up to amount metres using deterministic 3D noise (smooth|ridged|cellular|layered); optional detail subdivides edges longer than detail metres first."""
        ...

    def subdivide(self, edge: float) -> Group:
        """Split edges longer than `edge` metres across parts in this group, keeping meshes closed and preserving UVs and colours."""
        ...

    def gradient(
        self,
        start_color: ColorLike,
        end_color: ColorLike,
        *,
        along: str = "up",
        start: float = 0.0,
        end: float = 1.0,
    ) -> Group:
        """Blend per-vertex colours from start_color to end_color across bounds along direction along."""
        ...

    def cover(
        self,
        color: ColorLike,
        *,
        facing: str = "up",
        within: float = 35.0,
        amount: float = 1.0,
        soft: float = 0.0,
        shell: float = 0.0,
        grain: float = 0.2,
        sheltered: bool = True,
        kind: str | None = None,
        over_stain: bool = False,
        seed: int | None = None,
    ) -> Group:
        """Cover faces facing `facing`. `kind` may be `'snow'`, `'dust'`, `'lichen'`, or `'moss'`. `soft` (0..1) blends noise-broken patches per texel in baked styles; `shell` (>0 m) builds closed `<part>_cover` offset parts."""
        ...

    def stain(
        self,
        color: ColorLike,
        from_ground: float = 0.15,
        amount: float = 0.6,
        *,
        seed: int | None = None,
    ) -> Group:
        """Add noise-broken soil, damp, or mud staining rising `from_ground` metres from `y = 0` across all parts in this group."""
        ...

    def texture(
        self,
        kind: str,
        *,
        scale: float = 1.0,
        strength: float = 1.0,
        accent: ColorLike | None = None,
        seed: int | None = None,
    ) -> Group:
        """Apply a seeded tileable procedural texture across all geometry parts in this group."""
        ...

    def grime(
        self,
        color: ColorLike,
        *,
        below: float = 1.0,
        fade: float = 0.4,
        amount: float = 0.6,
        seed: int | None = None,
    ) -> Group:
        """Bake ground-hugging grime patches up to `below` metres into every textured part in this group."""
        ...

    def streaks(
        self,
        color: ColorLike,
        *,
        amount: float = 0.3,
        seed: int | None = None,
    ) -> Group:
        """Bake faint vertical weathering streaks down from horizontal ledges and course joints."""
        ...

    def face_point(self, face: str, uv: tuple[float, float] = (0.5, 0.5)) -> Point:
        """Return a surface point on the named face of this group at (u, v) in [0, 1]^2 with `.normal`."""
        ...

    def seat(
        self,
        on: Part | Group,
        at: str | PointLike = "top",
        uv: tuple[float, float] = (0.5, 0.5),
        *,
        along: str | PointLike | None = None,
        axis: str | PointLike | None = "up",
        clearance: float = 0.0,
        spin: float = 0.0,
    ) -> Group:
        """Turn and move this group so it rests on `on`. `at` is a face name with `uv` across it, or a point
        from which a ray is cast along `along` (a direction word or vector) to the surface. `axis` is
        turned to the surface normal, the group moves out by its own extent plus `clearance` metres (a
        negative clearance sinks it in), then spins `spin` degrees about the normal."""
        ...

    def flush(
        self,
        in_: Part | Group,
        *,
        inset: float = 0.0,
        gap: float = 0.0,
        at: str | None = None,
    ) -> Group:
        """Size and place this group to fill an opening in `in_` with optional gap and inset."""
        ...

    def chip(
        self,
        amount: float | int | None = None,
        *,
        count: int | None = None,
        size: float = 0.02,
        edges: str = "corners",
        corners: float = 0.5,
        seed: int | None = None,
    ) -> Group:
        """Knock irregular chips off corners/edges (`chip(count, size=, edges=)`) or legacy bevel chips across this group."""
        ...

    def material(self, material: Material) -> Group:
        """Attach a layered physically based Material across all geometry parts in this group."""
        ...

    def detail(self, tag: str) -> Group:
        """Tag every part in this group as 'fine', 'mid', or 'main'; toon omits 'fine' and far='auto' drops 'fine'/'mid'."""
        ...

    def outline(self, width: float | None) -> Group:
        """Override toon outline thickness in metres across this group, or pass None to disable outlines."""
        ...

    def text(
        self,
        text: str,
        *,
        on: str = "front",
        at: tuple[float, float] = (0.0, 0.0),
        height: float = 0.02,
        color: ColorLike = "#1d1a17",
        rotate: float = 0.0,
        layer: str = "print",
        weight: float = 1.0,
        background: ColorLike | None = None,
    ) -> Group:
        """Write `text` across the group's parts in the engine's own font, as Part.text() does."""
        ...

    def glow(self, color: ColorLike, strength: float = 2.0) -> Group:
        """Attach emissive glow colour and strength across every part in this group."""
        ...

    def facet(
        self,
        count: int,
        *,
        depth: float = 0.15,
        seed: int | None = None,
    ) -> Group:
        """Clip each closed part in this group by count seeded planes."""
        ...

    def split(
        self,
        pieces: int,
        *,
        seed: int | None = None,
        gap: float = 0.0,
        name: str | None = None,
    ) -> Group:
        """Fracture this group into seeded Voronoi chunks with optional gap."""
        ...

    def reduce(self, triangles: int) -> Group:
        """Simplify parts in this group proportionally to at most `triangles` total triangles."""
        ...

    def subdivide_smooth(
        self,
        levels: int = 2,
        *,
        crease: float | Mapping[Any, Any] | None = None,
        crease_deg: float = 45.0,
    ) -> Group:
        """Apply Catmull-Clark smooth subdivision to every Part in this group."""
        ...

    def remesh(
        self,
        target: int = 1200,
        *,
        quads: bool = True,
        feature_deg: float = 38.0,
    ) -> Group:
        """Remesh every Part in this group into an even isotropic or mostly-quad mesh."""
        ...

    def shade(self, mode: str = "weighted", *, crease: float | None = None) -> Group:
        """Set the shading ('weighted', 'smooth' or 'flat') of every Part in this group."""
        ...

    def deform(self, lattice: Lattice) -> Group:
        """Bend every part, socket and joint pivot of this group by one lattice."""
        ...

    def collide(self, kind: str) -> Group:
        """Set collision shape kind ('box', 'capsule', 'convex', 'mesh', or 'none') on all parts in this group."""
        ...

    @property
    def parts(self) -> list[Part]:
        """Return all leaf Parts inside this group in declaration order."""
        ...

    def part(self, name: str) -> Part:
        """Return the named Part inside this group."""
        ...

    def replace(self, name: str, replacement: Part | Group | Socket) -> Group:
        """Return a new Group with the named child replaced by `replacement`."""
        ...

    def without(self, *names: str) -> Group:
        """Return a new Group omitting any children whose names appear in `names`."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Group."""
        ...

class Deposit:
    """An immutable localized proximity deposit created with mw.near(...)."""

    @property
    def target(self) -> str: ...
    @property
    def coating(self) -> str: ...
    @property
    def radius(self) -> float: ...
    @property
    def amount(self) -> float: ...
    @property
    def above(self) -> float: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Cutout:
    """An immutable custom 2D polygon alpha cut-out pattern created by mw.cutout_from(...)."""

    @property
    def kind(self) -> str: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Material:
    """An immutable layered physically based material (base + optional coating, wear, grime, clarity, cutout, mortar, deposits)."""

    @property
    def base(self) -> str: ...
    @property
    def tint(self) -> Color | None: ...
    @property
    def coating(self) -> str | None: ...
    @property
    def coating_tint(self) -> Color | None: ...
    @property
    def wear(self) -> float: ...
    @property
    def grime(self) -> float: ...
    @property
    def scale(self) -> float: ...
    @property
    def clarity(self) -> float | None: ...
    @property
    def cutout(self) -> str | None: ...
    @property
    def seed(self) -> int: ...
    @property
    def glow(self) -> Color | None: ...
    @property
    def glow_strength(self) -> float: ...
    @property
    def mortar(self) -> bool: ...
    @property
    def deposits(self) -> list[Deposit]: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Painted:
    """Immutable configuration for style='painted' (light direction, warmth, edge highlights, strokes, lit mode)."""

    @property
    def light(self) -> str: ...
    @property
    def warmth(self) -> float: ...
    @property
    def edges(self) -> float: ...
    @property
    def strokes(self) -> float: ...
    @property
    def lit(self) -> bool: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Toon:
    """Immutable toon style profile configuration (cel ramp, shadow tint, rim, and outlines)."""

    @property
    def bands(self) -> int: ...
    @property
    def shadow(self) -> Color: ...
    @property
    def shadow_amount(self) -> float: ...
    @property
    def rim(self) -> float: ...
    @property
    def outline(self) -> float: ...
    @property
    def outline_color(self) -> Color: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Look:
    """Immutable dial point describing a visual look."""

    @property
    def preset(self) -> str: ...
    @property
    def detail(self) -> float: ...
    @property
    def light(self) -> float: ...
    @property
    def bands(self) -> float: ...
    @property
    def band_softness(self) -> float: ...
    @property
    def outline(self) -> float: ...
    @property
    def strokes(self) -> float: ...
    @property
    def edges(self) -> float: ...
    @property
    def warmth(self) -> float: ...
    @property
    def rim(self) -> float: ...
    @property
    def shadow_amount(self) -> float: ...
    @property
    def shadow(self) -> str: ...
    @property
    def saturation(self) -> float: ...
    @property
    def contrast(self) -> float: ...
    @property
    def value(self) -> float: ...
    @property
    def gloss(self) -> float: ...
    @property
    def rounding(self) -> float: ...
    @property
    def simplify(self) -> float: ...
    @property
    def weathering(self) -> float: ...
    @property
    def wetness(self) -> float: ...
    @property
    def snow(self) -> float: ...
    @property
    def moss(self) -> float: ...
    @property
    def dust(self) -> float: ...
    @property
    def variation(self) -> float: ...
    @property
    def crevices(self) -> float: ...
    @property
    def top_light(self) -> float: ...
    @property
    def highlights(self) -> float: ...
    @property
    def harmony(self) -> float: ...
    @property
    def key(self) -> str: ...
    @property
    def posterize(self) -> float: ...
    @property
    def inner_lines(self) -> float: ...
    @property
    def line_color(self) -> float: ...
    @property
    def line_hand(self) -> float: ...
    @property
    def broad(self) -> dict[str, float]: ...
    @property
    def light_dir(self) -> str: ...
    @property
    def outline_color(self) -> str: ...
    @property
    def pipeline(self) -> str: ...
    @property
    def wobble(self) -> float: ...
    @property
    def chunkiness(self) -> float: ...
    @property
    def softness(self) -> float: ...
    @property
    def faceting(self) -> float: ...
    @property
    def detail_scale(self) -> float: ...
    def to_json(self) -> str: ...
    def to_dict(self) -> dict[str, Any]: ...
    def save(
        self,
        path: str | None = None,
        *,
        name: str | None = None,
        labels: Sequence[str] | None = None,
        description: str | None = None,
        good_for: str | None = None,
    ) -> str: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class _LookFactory:
    def __call__(
        self,
        preset: str | Look | Mapping[str, Any] | None = None,
        /,
        *,
        pipeline: Literal["dials", "auto"] | None = None,
        **dials: Any,
    ) -> Look: ...
    def mix(
        self,
        a: Look | str | Mapping[str, Any],
        b: Look | str | Mapping[str, Any],
        t: float,
    ) -> Look: ...
    def load(self, path: str | _FilePath) -> Look: ...
    def dials(self) -> list[dict[str, Any]]: ...
    def broad_dials(self) -> list[dict[str, Any]]: ...
    def shape_dials(self) -> list[dict[str, Any]]: ...

look: _LookFactory

def locate(
    script_or_asset: str | _FilePath | Asset,
    points: Sequence[Mapping[str, Any]] | Mapping[str, Any] | str | _FilePath,
    *,
    seed: int = 0,
    style: str | None = None,
    look: Look | str | Mapping[str, Any] | None = None,
    library: str | _FilePath | None = None,
) -> list[dict[str, Any]]:
    """Slice 30: locate points clicked on a built glb (part, script line, material, side, rest point, anchor)."""
    ...

def look_lab(
    *,
    looks: Sequence[Look | str | Mapping[str, Any]] | None = None,
    base: Look | str | Mapping[str, Any] | None = None,
    sweep: Mapping[str, Sequence[float]] | None = None,
    materials: Sequence[str] | str | None = None,
    subject: str | _FilePath | None = None,
    out_dir: str | _FilePath | None = None,
    looks_dir: str | _FilePath | None = None,
    seed: int = 0,
    cell_px: int = 256,
) -> dict[str, Any]:
    """Render a grid of looks on the built-in room probe or an asset script and return look_lab.json data."""
    ...

def looks(
    query: str | None = None,
    *,
    looks_dir: str | _FilePath | None = None,
    out_dir: str | _FilePath | None = None,
    materials: Sequence[str] | str | None = None,
    render_sheet: bool = True,
) -> dict[str, Any]:
    """List or search catalogue looks (and optional `--looks-dir` account looks) with a labelled probe contact sheet."""
    ...

class Course:
    """An immutable per-course setting for blocks()."""

    @property
    def height(self) -> float: ...
    @property
    def stand_out(self) -> float: ...
    def __repr__(self) -> str: ...

class Asset:
    """A validated asset ready to check, render, and export to glTF 2.0."""

    @property
    def name(self) -> str:
        """Asset name used for the glTF root node and output filenames."""
        ...

    @property
    def budget(self) -> int | None:
        """Optional maximum triangle budget."""
        ...

    @property
    def cutaway(self) -> float | None:
        """Optional cutaway height in metres for rendering interior cut tiles."""
        ...

    @property
    def detail(self) -> str | None:
        """Curve tessellation detail level: 'low', 'medium', 'high', or None (legacy 8-side default)."""
        ...

    @property
    def shading(self) -> str:
        """Default shading mode for parts: 'flat' or 'smooth'."""
        ...

    @property
    def parts(self) -> list[Part]:
        """Leaf parts in build order with resolved names."""
        ...

    @property
    def triangles(self) -> int:
        """Total triangle count across all leaf parts."""
        ...

    def group(self, name: str | None = None) -> Group:
        """This asset as a Group to place inside another asset (slice 38b), named `name` or the asset's name.

        Every name inside gets the group's name as a prefix (`barrel_left_body`); give two copies two
        names. Colours and materials stay on the parts; style, look, palette, budget and clips yield
        to the outer asset. An Asset given to `mw.asset(...)` or `mw.group(...)` does the same.
        """
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Asset."""
        ...

def near(
    target: Part | Group | Socket,
    coating: str,
    *,
    radius: float,
    amount: float = 1.0,
    above: float = 0.0,
) -> Deposit:
    """Gather a coating within radius metres of target's surface (or socket point), reaching above metres higher."""
    ...

def cutout_from(
    outline_points: Sequence[tuple[float, float]],
    *,
    invert: bool = False,
    tile: bool = False,
) -> Cutout:
    """Create a custom alpha cut-out pattern from a 2D simple polygon."""
    ...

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
    ...

def material(
    base: str | Image | Base,
    *,
    tint: ColorLike | None = None,
    coating: str | None = None,
    coating_tint: ColorLike | None = None,
    wear: float = 0.0,
    grime: float = 0.0,
    scale: float = 1.0,
    clarity: float | None = None,
    cutout: str | Cutout | None = None,
    seed: int | None = None,
    glow: ColorLike | None = None,
    glow_strength: float = 2.0,
    mortar: bool = True,
    deposits: Sequence[Deposit] | None = None,
    name: str | None = None,
) -> Material:
    """Create a layered physically based Material (base + optional coating, wear, grime, clarity, cutout, glow, mortar, and deposits)."""
    ...

def materials() -> list[str]:
    """Return one-line descriptions of every curated base material and coating."""
    ...

def painted(
    *,
    light: str = "up left front",
    warmth: float = 0.5,
    edges: float = 0.6,
    strokes: float = 0.5,
    lit: bool = False,
) -> Painted:
    """Configure hand-painted synthesis for style='painted' (unlit by default; lit=True exports matte lit)."""
    ...

def toon(
    *,
    bands: int = 3,
    shadow: ColorLike = "#3a4a6a",
    shadow_amount: float = 0.35,
    rim: float = 0.30,
    outline: float | None = 0.012,
    outline_color: ColorLike = "#1d1b22",
) -> Toon:
    """Create a Toon shading and outline configuration for `mw.asset(..., style='toon', toon=...)`."""
    ...

def box(
    width: float,
    height: float,
    depth: float,
    *,
    color: ColorLike | None = None,
    material: Material | None = None,
    taper: float | tuple[float, float] | None = None,
    bevel: float | None = None,
    round: bool | float = False,
    wall: float | None = None,
    open: str | None = None,
    name: str | None = None,
) -> Part:
    """Create a box centred at the origin, optionally tapered, bevelled/rounded, or hollow."""
    ...

def lathe(
    profile: Sequence[tuple[float, float]] | Path,
    *,
    sides: int | None = None,
    smooth: bool = False,
    wall: float | None = None,
    color: ColorOrList | None = None,
    material: Material | None = None,
    cap_color: ColorLike | None = None,
    name: str | None = None,
) -> Part:
    """Create a solid or hollow turned shape about up from (radius, height) pairs or a Path."""
    ...

def cylinder(
    radius: float,
    height: float,
    *,
    sides: int | None = None,
    color: ColorOrList | None = None,
    material: Material | None = None,
    cap_color: ColorLike | None = None,
    name: str | None = None,
) -> Part:
    """Create a cylinder centred at the origin with apothem radius (sides chosen from detail if omitted)."""
    ...

def rod(
    start: PointLike,
    end: PointLike,
    radius: float,
    *,
    sides: int = 8,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
) -> Part:
    """Create a straight flat-ended rod in place from start to end with apothem radius (axis to flat side)."""
    ...

def extrude(
    outline: Sequence[tuple[float, float]],
    depth: float,
    *,
    color: ColorLike | None = None,
    material: Material | None = None,
    bevel: float | None = None,
    round: bool | float = False,
    wall: float | None = None,
    open: str | None = None,
    name: str | None = None,
) -> Part:
    """Create a front-plane simple polygon extruded front to back by depth, optionally bevelled or hollow."""
    ...

def path(
    *points: PointLike | Sequence[PointLike],
    smooth: bool = True,
    closed: bool = False,
) -> Path:
    """Create a 3D Path through points (centripetal Catmull-Rom when smooth=True, else straight segments)."""
    ...

def arc(start: PointLike, through: PointLike, end: PointLike) -> Path:
    """Create a circular arc Path passing through start, through, and end."""
    ...

def ring(center: PointLike, radius: float, *, about: str = "up") -> Path:
    """Create a closed circular Path of given radius centred at center perpendicular to about."""
    ...

def helix(
    center: PointLike,
    radius: float,
    height: float,
    turns: float,
    *,
    about: str = "up",
) -> Path:
    """Create a helical Path rising height along about with turns revolutions around center."""
    ...

def hang(start: PointLike, end: PointLike, *, sag: float) -> Path:
    """Create a catenary Path hanging from start to end, sagging sag metres below the chord midpoint."""
    ...

def tube(
    path: Path,
    radius: float,
    *,
    end_radius: float | None = None,
    radii: Sequence[float] | None = None,
    sides: int | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    caps: bool = True,
    cap: bool | None = None,
    settle: bool = False,
    slack: float | None = None,
    over: Part | Group | Sequence[Part | Group] | None = None,
    pin_ends: bool | None = None,
    steps: int | None = None,
    name: str | None = None,
) -> Part:
    """Create a round tube along path, optionally tapered via end_radius or radii. `cap` is
    `caps` by another name; `settle=True` makes it a rope that settles (see `mw.rope`)."""
    ...

class Groom:
    """How fur, hair or feather cards are combed (from `mw.groom`)."""

    @property
    def lift(self) -> float: ...
    @property
    def clump(self) -> float: ...
    @property
    def curl(self) -> float: ...
    @property
    def droop(self) -> float: ...
    @property
    def spread(self) -> float: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class FurPatch:
    """A round region of a fur or hair coat with its own length, density, colour or flow."""

    @property
    def radius(self) -> float: ...
    @property
    def length(self) -> float: ...
    @property
    def density(self) -> float: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Feather:
    """A feather's shape (from `mw.feather`)."""

    @property
    def length(self) -> float: ...
    @property
    def width(self) -> float: ...
    @property
    def curve(self) -> float: ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

def groom(
    flow: str | PointLike | None = "down",
    *,
    lift: float = 0.3,
    clump: float = 0.3,
    curl: float = 0.0,
    droop: float = 0.0,
    spread: float = 14.0,
    away: PointLike | None = None,
    toward: PointLike | None = None,
    along: Path | None = None,
) -> Groom:
    """Comb cards towards a named direction or vector (`flow`), `away` from or `toward` a point, or
    `along` a path. `lift` 0 lies flat to 1 stands up; `clump` 0..1 draws tips together; `curl`
    and `droop` bend them; `spread` jitters each card's direction by up to that many degrees."""
    ...

def fur_patch(
    at: PointLike,
    radius: float,
    *,
    length: float = 1.0,
    density: float = 1.0,
    color: ColorLike | None = None,
    tip: ColorLike | None = None,
    flow: str | PointLike | None = None,
    away: PointLike | None = None,
    toward: PointLike | None = None,
    along: Path | None = None,
) -> FurPatch:
    """A round region (`radius` metres about `at`) where cards take factors of the coat's length
    and density (density 0 leaves it bare), their own colour and tip, or their own flow."""
    ...

def feather(
    length: float,
    width: float,
    curve: float = 0.0,
    *,
    color: ColorLike | None = None,
    tip: ColorLike | None = None,
) -> Feather:
    """A feather's shape: `length` and `width` in metres, `curve` (-1..1) bending it sideways."""
    ...

def feather_row(
    feather: Feather,
    along: Path,
    count: int,
    *,
    toward: str | PointLike = "back",
    up: str | PointLike | None = None,
    lengths: tuple[float, float] = (1.0, 0.6),
    fan: float = 0.0,
    color: ColorLike | None = None,
    alpha: str = "mask",
    seed: int | None = None,
    name: str | None = None,
    on: Part | None = None,
    lift: float = 0.0,
) -> Part:
    """`count` overlapping feathers rooted along a path (a wing's edge, a tail), every one pointing
    exactly `toward`, their lengths running from `lengths[0]` to `lengths[1]` of the feather's.
    `up` turns their faces about that direction (default: away from the row's centre line); `fan`
    spreads them by that many degrees across the row, in the plane of their faces. `on=body` lays
    the row along the body's surface and copies its bones; `lift` (0..1) stands it off by up to 90°."""
    ...

def whiskers(
    at: PointLike,
    *,
    toward: str | PointLike = "left",
    count: int = 5,
    length: float = 0.06,
    spread: float = 24.0,
    droop: float = 0.25,
    radius: float = 0.0005,
    color: ColorLike = "#f2efe8",
    mirrored: bool = True,
    seed: int | None = None,
    name: str = "whiskers",
) -> Part:
    """Whiskers or stiff hairs as thin tapered tubes fanning from `at` towards `toward`, mirrored
    across x = 0; put the result `.on(head_bone)` so it moves with the head."""
    ...

def sweep(
    outline: Sequence[tuple[float, float]],
    path: Path,
    *,
    twist: float = 0.0,
    color: ColorLike | None = None,
    material: Material | None = None,
    caps: bool = True,
    name: str | None = None,
) -> Part:
    """Sweep a 2D (across, up) outline along path with minimal-twist parallel transport, turning
    it `twist` degrees in all from start to end; `caps=False` leaves the ends open."""
    ...

def circle(radius: float, *, sides: int | None = None) -> list[tuple[float, float]]:
    """Return a 2D circular outline point list of radius metres for sweep() or extrude()."""
    ...

def rect(width: float, height: float, *, round: float = 0.0) -> list[tuple[float, float]]:
    """Return a 2D rectangular outline point list, optionally with rounded corners of radius round."""
    ...

class Shape2D:
    """Slice 29c: a 2D shape (outlines with holes, metres, x right and y up as the face is seen) for
    `part.engrave` and `part.emboss`; `mw.text(...)` makes one."""

    @property
    def width(self) -> float: ...
    @property
    def height(self) -> float: ...
    @property
    def bounds(self) -> tuple[tuple[float, float], tuple[float, float]]: ...
    def move(self, x: float, y: float = 0.0) -> Shape2D:
        """The shape moved by (x, y) metres."""
        ...
    def outlines(self) -> list[list[list[tuple[float, float]]]]:
        """Polygons, each a list of rings (outer first, then holes) of (x, y) points."""
        ...

def text(
    string: str,
    height: float,
    *,
    font: str = "latin",
    weight: float = 0.14,
    spacing: float = 0.0,
    align: str = "center",
) -> Shape2D:
    """Slice 29c: the outline of `string` in the engine's stroke font as a 2D shape, capitals
    `height` metres tall, strokes `weight` × height wide, `spacing` × height extra between letters,
    centred on (0, 0) (`align` "left"/"right" puts that end there). For engrave and emboss;
    `part.text` is the decal."""
    ...

def socket(
    name: str,
    at: PointLike,
    *,
    facing: str = "up",
) -> Socket:
    """Create an immutable named attachment Socket at position at facing a named direction."""
    ...

def palette(source: Mapping[str, ColorLike] | str | os.PathLike[str]) -> Palette:
    """Create a named Palette from a dict or a JSON file path relative to the script's folder."""
    ...

def group(name: str, *parts: PartLike, loose: bool | str = False) -> Group:
    """Create an immutable named Group from Parts, Groups, Sockets, or nested lists/tuples.

    `loose=True` (or a reason string) allows `floating_when_moved` among its pieces.
    """
    ...

def merge(name: str, *shapes: PartLike) -> Part:
    """Join Parts and Groups into one single Part (one glTF node, one primitive per material; no joints or sockets)."""
    ...

def merge_by_bone(*shapes: PartLike, name: str | None = None) -> list[Part]:
    """Merge Parts per bone: one Part per bone they are on (and one for unbound parts), in first-met order.

    Named `<name>_<bone>` (unbound: `<name>`) when `name` is given, else `<bone>_mesh` (`unbound_mesh`).
    """
    ...

def rock(
    width: float,
    height: float,
    depth: float | None = None,
    *,
    seed: int | None = None,
    kind: str = "boulder",
    sink: float = 0.0,
    budget: int = 800,
    roundness: float | None = None,
    facets: int | None = None,
    crags: float | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
    far_budget: int | None = None,
) -> Part:
    """Build a natural asymmetric rock (`'boulder'`, `'slab'`, `'outcrop'`, `'cobble'`, `'pebble'`) with cleavage facets, two-scale sculpted detail baked via `bake_from`, low-bellied sunk massing, and an automatic far form."""
    ...

class Splat:
    """Splat layers for mw.terrain(paint=...), from mw.splat(...)."""

    @property
    def layers(self) -> list[str]:
        """Layer names in order."""
        ...

class Carve:
    """A path or stream bed cut into a terrain, from mw.carve(...)."""

class Cliff:
    """A cliff face built by mw.terrain(cliffs=[...]), from mw.cliff(...)."""

_GroundLine = Path | Sequence[tuple[float, float]] | Sequence[PointLike]

def terrain(
    width: float,
    depth: float | None = None,
    *,
    kind: str = "hills",
    height: float = 1.0,
    seed: int | None = None,
    erosion: float = 0.0,
    tile: bool | str = False,
    cell: float | None = None,
    rise: float = 0.0,
    path: _GroundLine | Carve | Sequence[Carve] | None = None,
    path_width: float = 1.0,
    path_depth: float = 0.12,
    flatten: Part | Group | Sequence[Part | Group | tuple[float, ...]] | None = None,
    cliffs: Cliff | Sequence[Cliff] | None = None,
    paint: Splat | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
    base: bool | float = True,
    heights: Callable[[float, float], float] | Sequence[Sequence[float]] | None = None,
    blend: float | None = None,
) -> Part | Group:
    """A heightfield terrain tile (`'flat'`, `'hills'`, `'dunes'`, `'rocky'`, `'terraces'`) with erosion, carved paths, flattened footprints, cliffs and splat layers; a Group (ground, cliffs, fallen rocks) when `cliffs` is given.

    `heights=`: your own ground in place of the noise kinds, a function `(x, z) -> y` called at every vertex or rows
    of heights (back edge first, each row from -x to +x) read bilinearly. `blend=`: metres each `flatten`
    footprint blends into the ground (0.6). `cell=` defaults to `max(width, depth) / 64`, kept within 0.04 to 0.5 m.
    """
    ...

def splat(*, angle: float = 35.0, noise: float = 0.5, **layers: str | tuple[str, Material | ColorLike]) -> Splat:
    """Splat layers by rule (`'up'`, `'steep'`, `'path'`, `'stream'`, `'low'`, `'high'`, `'hollow'`, `'ridge'`, `'foot'`, `'base'`): `mw.splat(grass="up", rock="steep", dirt="path")`."""
    ...

def carve(path: _GroundLine, *, width: float | None = None, depth: float | None = None, kind: str = "path") -> Carve:
    """A path (`kind='path'`), stream bed (`kind='stream'`) or ford (`kind='ford'`, a shallow crossing paved over a stream) cut into a terrain along `path`. Where a path crosses a stream the stream wins."""
    ...

def cliff(
    path: _GroundLine,
    height: float,
    depth: float = 1.2,
    *,
    seed: int | None = None,
    strata: float = 0.5,
    ledges: int = 2,
    rocks: int = 6,
    overhang: float = 0.2,
    facing: str = "front",
    taper: bool = True,
    sink: float = 0.3,
    budget: int = 2500,
    material: Material | None = None,
    name: str | None = None,
    fill: bool | float | None = None,
) -> Cliff:
    """A sculpted cliff face along `path` (strata, ledges, overhang, fallen rocks), built and joined to the ground by `mw.terrain(cliffs=[...])`.

    The cliff is clipped flush with the tile's walls. `taper=False` keeps full height to the path's ends. `fill=`:
    how far (metres) the ground behind the cliff stays at its top before falling away (the whole tile by default).
    """
    ...

class Collider:
    """An immutable hand-made collision shape created with mw.collider(...)."""

    @property
    def name(self) -> str | None: ...
    @property
    def kind(self) -> str | None: ...
    @property
    def bounds(self) -> tuple[Point, Point]: ...
    @property
    def size(self) -> tuple[float, float, float]: ...
    def at(self, anchor: str = "center") -> Point: ...
    def place(self, anchor: str, at: PointLike) -> Collider: ...
    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> Collider: ...
    def turn(
        self,
        angle: float,
        about: str = "up",
        around: PointLike | None = None,
    ) -> Collider: ...
    def named(self, name: str) -> Collider: ...
    def mirrored(
        self,
        across: str = "right",
        *,
        at: PointLike | None = None,
        name: str | None = None,
    ) -> Collider: ...
    def __repr__(self) -> str: ...

def collider(
    shape: Part | Group,
    *,
    name: str | None = None,
    kind: str | None = None,
) -> Collider:
    """Create a hand-made collision shape from a Part (box, cylinder, convex, or mesh); a Group is merged first."""
    ...

def asset(
    name: str,
    *parts: PartLike,
    budget: int | None = None,
    outline_budget: int | None = None,
    palette: Palette | None = None,
    cutaway: float | None = None,
    tile: float | None = None,
    overhang: Sequence[str] | None = None,
    detail: str | None = None,
    shading: str = "flat",
    clips: Sequence[Clip] | None = None,
    style: str = "flat",
    toon: Toon | None = None,
    unique_uv: bool = False,
    textures: int | None = None,
    painted: Painted | None = None,
    far: str | bool | None = None,
    far_budget: int | None = None,
    masks: Sequence[str] | None = None,
    collision: str | None = None,
    max_colliders: int | None = None,
    lod: Sequence[float] | None = None,
    lod_distances: Sequence[float] | None = None,
    lightmap_uv: bool = False,
    instancing: bool = True,
    dense_morphs: bool = False,
    look: Look | str | None = None,
    rigs: Sequence[Skeleton] | None = None,
    bake_onto_static: bool = False,
    apart: bool | str | Sequence[str] | None = None,
    texel_density: float | None = None,
    texture_size: int | None = None,
    interior: bool | Sequence[Point | tuple[float, float, float]] | None = None,
    materials: str = "atlas",
    print: PrintOptions | Mapping[str, Any] | str | None = None,
) -> Asset:
    """Create a validated Asset from Parts, Groups, Sockets, Skeletons, Colliders, and optional Clips.

    Slice 29: `print=mw.print(...)` gives the asset its print settings; every build then also
    writes the printable files (`--print` on the command line or `print=` in MCP overrides them).

    `apart=True` says the asset's own items are separate things standing on the ground (a still
    life, a sample board); a group name or list of names says it of those groups' items. The ground
    then holds each item that rests on it whole, with the asset's main body, so `floating_parts`
    stays quiet; an item that does not hold together on its own is still reported.

    Slice 35: `texel_density=` is the px/m parts at weight 1 need at `--quality final` (warned as
    `texel_density` when the sheet cannot give it); `texture_size=` is the sheet at `final`
    (standard bakes half, draft a quarter; 2048 at most); `interior=True` says the asset is a room
    or set seen from inside, so `hidden_parts` and `glow_unlit` also look from inside it (standing
    height over its middle and quarters); a list of points (`interior=[(0, 1.6, 2), (0, 1.1, 0.2)]`,
    at most 16) adds the places a camera will stand."""
    ...

def textures() -> list[str]:
    """Return one-line descriptions of every curated procedural texture kind."""
    ...

def course(
    height: float,
    *,
    stand_out: float = 0.0,
    color: ColorLike | None = None,
    material: Material | None = None,
    texture: str | Mapping[str, Any] | None = None,
    block_length: tuple[float, float] | float | None = None,
) -> Course:
    """Create a per-course specification for blocks()."""
    ...

def blocks(
    start: PointLike,
    end: PointLike,
    height: float,
    *,
    courses: int | Sequence[float | Course],
    depth: float,
    color: ColorLike | None = None,
    material: Material | None = None,
    shades: ColorOrList | None = None,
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
    """Create a coursed block wall from start to end with a mortar core and merged course parts."""
    ...

def opening(
    at: float,
    width: float,
    height: float,
    *,
    sill: float = 0.0,
    top: str = "flat",
    rise: float | None = None,
    name: str | None = None,
) -> Opening:
    """Define a flat or arched wall/board opening centred at metres from start with bottom at sill."""
    ...

def wall(
    start: PointLike,
    end: PointLike,
    *,
    height: float,
    thickness: float,
    color: ColorLike | None = None,
    material: Material | None = None,
    openings: Sequence[Opening] = (),
    name: str | None = None,
) -> Part:
    """Create a straight wall from start to end with solid reveals around any openings."""
    ...

def boards(
    start: PointLike,
    end: PointLike,
    *,
    height: float,
    thickness: float,
    board_width: float,
    colors: ColorOrList | None = None,
    material: Material | None = None,
    run: str = "up",
    gap: float = 0.0,
    openings: Sequence[Opening] = (),
    jitter: float = 0.0,
    ragged: float = 0.0,
    seed: int | None = None,
    name: str | None = None,
) -> Group:
    """Create a Group of upright ('up') or horizontal ('along') boards cut around openings.

    jitter varies how far each board stands out of the wall without changing board tops;
    ragged lowers each board's top by a seeded amount in [0, ragged] (use only where tops show,
    not under a roof).
    """
    ...

def roof(
    on: Part | Group,
    *,
    pitch: float,
    thickness: float,
    color: ColorLike | None = None,
    material: Material | None = None,
    overhang: float = 0.0,
    eaves: float | None = None,
    ridge: str = "left",
    kind: str = "gable",
    high: str = "back",
    courses: int = 0,
    colors: ColorOrList | None = None,
    jitter: float = 0.0,
    gables: ColorLike | None = None,
    seed: int | None = None,
    name: str = "roof",
) -> Group:
    """Create a gable or shed roof seated on top of shape `on`, with optional shingle courses and gables."""
    ...

def curved_roof(
    width: float,
    height: float,
    *,
    depth: float | None = None,
    sides: int = 4,
    upturn: float | None = None,
    curve: float = 0.4,
    flare: float = 0.1,
    thickness: float | None = None,
    top: float | None = None,
    segments: int = 8,
    rings: int = 6,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
) -> Part:
    """A temple, pagoda, lantern or gazebo roof: concave hip slopes on a square, rectangular
    (`depth`, with a ridge) or `sides`-gon plan whose eaves sweep up `upturn` metres (default
    0.35 x height) into the corners, `flare` reaching the tips further out. Flat underside at the
    bottom; a flat seat of radius `top` at `at("top")` for a finial. `segments` per side, `rings`
    up the slope."""
    ...

def build_seed() -> int:
    """Return the integer seed the current build was invoked with."""
    ...

class Random(random.Random):
    """Deterministic RNG (subclass of random.Random) with jitter, pick, and shades helpers."""

    def __init__(self, x: Any = ...) -> None: ...

    def jitter(self, value: float, amount: float) -> float:
        """Return value varied uniformly by up to +/- amount."""
        ...

    def pick(self, seq: Sequence[_T], *, not_: Any = ...) -> _T:
        """Return a random element from seq, never equal to not_ when provided."""
        ...

    def shades(self, colors: Sequence[_T], n: int) -> list[_T]:
        """Return n elements from colors with no two neighbouring elements equal."""
        ...

class Library:
    """Handle to a meshwright library folder for loading reusable parts and assets."""

    @property
    def path(self) -> _FilePath:
        """Absolute path to the library folder."""
        ...

    def part(self, name: str) -> Callable[..., Part | Group]:
        """Return the make(...) function of a 'part' entry in this library."""
        ...

    def asset(self, name: str) -> ModuleType:
        """Return the loaded module of an 'asset' entry in this library."""
        ...

    def used_entries(self) -> list[dict[str, str]]:
        """Return entries loaded during this build in first-use order."""
        ...

    def mesh(
        self,
        entry: str,
        /,
        *,
        name: str | None = None,
        size: float | None = None,
        scale: float | None = None,
        origin: str = "center",
        material: Material | None = None,
        materials: Mapping[str, Material] | None = None,
        triangles: int | None = None,
        source: str | None = None,
    ) -> Part:
        """Use a library entry's built glb as one mesh Part (when its script's pieces are not wanted)."""
        ...

    def __repr__(self) -> str:
        """Return a readable summary of the Library."""
        ...

class ModelMissingError(FileNotFoundError):
    """Raised when `mw.mesh(...)` / `mw.reference(...)` cannot find the model beside the script."""

    model_ref: str
    models_dir: _FilePath

class Reference:
    """A model ghosted on every sheet view and measured against the asset's silhouette."""

    @property
    def name(self) -> str: ...
    @property
    def sha256(self) -> str: ...
    @property
    def triangles(self) -> int: ...
    @property
    def size(self) -> tuple[float, float, float]: ...
    def __repr__(self) -> str: ...

class Selection:
    """Faces or edges of one part, chosen by rule (`part.faces(...)`, `part.edges(...)`).

    Combine with `|` (either), `-` (but not) and `&` (both). A selection follows its faces
    through later edits of the same part (split faces resolve to their pieces) and says so in
    an error when they no longer exist.
    """

    @property
    def kind(self) -> str:
        """'faces' or 'edges'."""
        ...

    def __len__(self) -> int: ...
    def __or__(self, other: Selection) -> Selection: ...
    def __sub__(self, other: Selection) -> Selection: ...
    def __and__(self, other: Selection) -> Selection: ...
    def __repr__(self) -> str: ...

def along(edges: Selection, item: Part | Group, spacing: float | None = None, **kw: Any) -> Group:
    """Copies of `item` along selected edges (same as `item.along(edges, spacing=..., ...)`)."""
    ...

class Lattice:
    """A box of control points round a part or group (`mw.lattice(...)`). Immutable: each move
    returns a new lattice. Points are indexed (i, j, k) from the right, bottom and back."""

    @property
    def divisions(self) -> tuple[int, int, int]:
        """Points along left-right, up and front-back."""
        ...

    def move_point(self, which: tuple[int | None, int | None, int | None] | str, **move: float) -> Lattice:
        """Move the picked points (`(1, 3, 1)`, `(None, 3, None)` for a whole row, or names such
        as 'top' and 'top_left') by up=, down=, left=, right=, front=, back= metres."""
        ...

    def scale_points(
        self,
        which: tuple[int | None, int | None, int | None] | str,
        x: float,
        y: float | None = None,
        z: float | None = None,
        *,
        around: PointLike | None = None,
    ) -> Lattice:
        """Scale the picked points about their centre (or `around`): one factor or one per axis."""
        ...

    def point(self, which: tuple[int, int, int] | str) -> Point:
        """Where one point is now."""
        ...

    def __repr__(self) -> str: ...

def lattice(shape: Part | Group, divisions: tuple[int, int, int] = (2, 2, 2)) -> Lattice:
    """A lattice round `shape`'s bounds with 2 to 12 points each way (across, up, front-back);
    move its points and pass it to `part.deform(...)` or `group.deform(...)`."""
    ...

def band_around(
    shape: Part | Group,
    at: float,
    width: float,
    thickness: float,
    *,
    color: ColorLike | None = None,
    material: Material | None = None,
    offset: float = 0.0005,
    about: str = "up",
    sides: int = 96,
    name: str | None = None,
) -> Part:
    """A strap `width` wide and `thickness` thick round `shape`, centred `at` metres above its
    lowest point (along `about`), wrapped onto its surface (dents, bulges, a crate's corners)."""
    ...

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
    """Use an imported model (`models/<name>.glb|obj` beside the script) as a normal Part."""
    ...

def reference(
    model: str | os.PathLike[str],
    *,
    node: str | None = None,
    size: float | None = None,
    scale: float | None = None,
    place: str = "ground",
    at: PointLike | None = None,
    name: str | None = None,
) -> Reference:
    """Ghost an imported model on every sheet view and report silhouette overlap with the asset."""
    ...

def library(path: str | os.PathLike[str] | None = None) -> Library:
    """Return the meshwright Library this build runs with."""
    ...

class Bone:
    """An immutable rest-pose bone running from head (pivot) to tail."""

    @property
    def name(self) -> str: ...
    @property
    def head(self) -> Point: ...
    @property
    def tail(self) -> Point: ...
    @property
    def parent(self) -> str | None: ...
    @property
    def length(self) -> float: ...
    def at(self, fraction: float) -> Point:
        """Return the rest-pose Point along the bone (0 = head, 1 = tail)."""
        ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Skeleton:
    """An immutable validated bone hierarchy."""

    @property
    def name(self) -> str: ...
    @property
    def bones(self) -> list[Bone]: ...
    @property
    def root(self) -> Bone: ...
    def __len__(self) -> int: ...
    def __getitem__(self, name: str) -> Bone: ...
    def __repr__(self) -> str: ...
    def bone(self, name: str) -> Bone:
        """The bone called `name` (for `.on(rig.bone("RightHand"))`)."""
        ...
    def bind(self, *items: Part | Group | Socket | Sequence[Part | Group | Socket]) -> Any:
        """Bind parts, groups and sockets to this rig with automatic weights (at most four bones a
        vertex, normalised, deterministic); a piece inside one bone goes wholly on that bone.
        Returns the bound item, or a list when given several."""
        ...
    def clip(
        self,
        name: str,
        *,
        speed: float = 1.0,
        weight: float = 0.5,
        energy: float = 0.5,
        handed: Literal["right", "left"] = "right",
        travel: bool = False,
        **dials: Any,
    ) -> Clip:
        """A ready-made clip of a standard rig (`mw.rig.HUMANOID_CLIPS`, `mw.rig.PEOPLE_CLIPS`, `mw.rig.QUADRUPED_CLIPS`)."""
        ...
    def clips(
        self,
        names: Sequence[str] | str | None = None,
        *,
        speed: float = 1.0,
        weight: float = 0.5,
        energy: float = 0.5,
        handed: Literal["right", "left"] = "right",
        travel: bool = False,
        **dials: Any,
    ) -> list[Clip]:
        """The named ready-made clips (every clip of the rig's kind when `names` is None)."""
        ...

class _RigNamespace:
    """`mw.rig`: standard rigs fitted from landmarks or a size, with ready-made clips."""

    Error: type[ValueError]
    HUMANOID_CLIPS: tuple[str, ...]
    PEOPLE_CLIPS: tuple[str, ...]
    FACE_CLIPS: tuple[str, ...]
    QUADRUPED_CLIPS: tuple[str, ...]
    @staticmethod
    def humanoid(
        *,
        hips: PointLike | None = None,
        neck: PointLike | None = None,
        head: PointLike | None = None,
        shoulder: Any = None,
        elbow: Any = None,
        wrist: Any = None,
        knee: Any = None,
        ankle: Any = None,
        toe: Any = None,
        hip: Any = None,
        thumb: Any = None,
        fingers: Any = None,
        height: float | None = None,
        build: Literal["average", "slender", "stocky", "heavy"] = "average",
        pose: Literal["T", "A"] = "T",
        mirror: bool = True,
        name: str = "rig",
    ) -> Skeleton:
        """A humanoid rig with Godot `SkeletonProfileHumanoid` bone names."""
        ...
    @staticmethod
    def quadruped(
        *,
        hips: PointLike | None = None,
        withers: PointLike | None = None,
        head: PointLike | None = None,
        nose: PointLike | None = None,
        tail_root: PointLike | None = None,
        tail_tip: PointLike | None = None,
        hip: Any = None,
        stifle: Any = None,
        hock: Any = None,
        hind_foot: Any = None,
        shoulder: Any = None,
        elbow: Any = None,
        wrist: Any = None,
        fore_foot: Any = None,
        knee: Any = None,
        carpus: Any = None,
        height: float | None = None,
        build: Literal["average", "slender", "heavy"] = "average",
        mirror: bool = True,
        name: str = "rig",
    ) -> Skeleton:
        """A four-legged rig (head toward +Z)."""
        ...
    four_legged = quadruped
    @staticmethod
    def clips(rig: Skeleton, names: Sequence[str] | None = None, **dials: Any) -> list[Clip]: ...
    @staticmethod
    def kind(rig: Skeleton) -> Literal["humanoid", "quadruped"] | None: ...

rig: _RigNamespace

class Section:
    """An immutable cross-section specification for loft()."""

    @property
    def at(self) -> Point: ...
    @property
    def width(self) -> float: ...
    @property
    def height(self) -> float: ...
    @property
    def round(self) -> float: ...
    def __repr__(self) -> str: ...

class Pose:
    """An immutable keyframe pose mapping bone names to rotations and optional root offset."""

    @property
    def bones(self) -> list[str]: ...
    def merge(self, other: Pose) -> Pose:
        """Return a new Pose combining self with overrides from other."""
        ...
    def plant(
        self,
        feet: Sequence[str] | Mapping[str, Point | tuple[float, float, float]],
        root: Point | tuple[float, float, float] | None = None,
        *,
        rig: Skeleton | None = None,
    ) -> Pose:
        """Solve the leg chains so the named feet stay at their rest place (or move by a stated amount) while the root moves."""
        ...
    def __eq__(self, other: object) -> bool: ...
    def __repr__(self) -> str: ...

class Leg:
    """An immutable leg chain specification for walk()."""

    @property
    def upper(self) -> str: ...
    @property
    def lower(self) -> str: ...
    @property
    def foot(self) -> str: ...
    @property
    def ground(self) -> float: ...
    def __repr__(self) -> str: ...

class Clip:
    """An immutable keyframed animation clip."""

    @property
    def name(self) -> str: ...
    @property
    def seconds(self) -> float: ...
    @property
    def loop(self) -> bool: ...
    @property
    def keys(self) -> dict[float, Pose]: ...
    @property
    def morphs(self) -> dict[str, list[tuple[float, float]]]: ...
    @property
    def extras(self) -> dict[str, Any]: ...
    @property
    def speed_mps(self) -> float | None: ...
    def with_keys(self, keys: Mapping[float, Pose]) -> Clip:
        """Return a new Clip with updated keys while preserving walk metadata if present."""
        ...
    def __repr__(self) -> str: ...

def bone(
    name: str,
    head: PointLike,
    tail: PointLike,
    *,
    parent: Bone | None = None,
) -> Bone:
    """Create a rest-pose Bone running from head (pivot) to tail."""
    ...

def skeleton(
    name: str,
    *bones: Bone | Sequence[Bone],
    root: Bone | None = None,
) -> Skeleton:
    """Create a validated Skeleton holding the given bones."""
    ...

def section(
    at: PointLike,
    width: float,
    height: float,
    *,
    round: float = 1.0,
    w_along: str | None = None,
) -> Section:
    """Create a cross-section centred on at with width, height, and round in [0, 1].

    The width runs along the asset's left-right, unless the path runs left-right (then it lies flat
    across the path); `w_along="front"` (or "left", "up", ...) names the direction instead.
    """
    ...

def loft(
    sections: Sequence[Section],
    *,
    sides: int | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    caps: bool = True,
    name: str | None = None,
) -> Part:
    """Create a closed tube Part through ordered cross-sections."""
    ...

def pose(**turns: PoseValue) -> Pose:
    """Create a keyframe Pose mapping bone names to turns (direction, degrees) and/or root Point offset."""
    ...

def clip(
    name: str,
    seconds: float,
    keys: Mapping[float, Pose] | None = None,
    *,
    loop: bool = True,
    morphs: Mapping[str, Sequence[tuple[float, float]]] | None = None,
    loose: bool | str = False,
) -> Clip:
    """Create a keyframed animation Clip from time-to-Pose keys and/or morph weight tracks.

    `loose=True` (or a reason string) allows `floating_when_moved` for this clip (pieces that part a little).
    """
    ...

def leg(
    upper: Bone | str,
    lower: Bone | str,
    foot: Bone | str,
    *,
    ground: float = 0.0,
) -> Leg:
    """Define a two-bone leg plus foot for walk(): bones, or bone names ("LeftUpperLeg")."""
    ...

def walk(
    skeleton: Skeleton,
    *,
    legs: Sequence[Leg],
    seconds: float,
    stride: float,
    lift: float,
    lands: Mapping[str | Bone, float],
    down: float = 0.65,
    body_bob: float = 0.02,
    body_roll: float = 0.0,
    name: str = "walk",
) -> Clip:
    """Generate an in-place looping walk Clip with analytic two-bone IK and planted feet."""
    ...

def cloth(
    width: float,
    height: float,
    *,
    thickness: float = 0.004,
    density: float = 0.04,
    color: ColorLike | None = None,
    material: Material | None = None,
    seed: int | None = None,
    name: str = "cloth",
) -> Part:
    """Create a rectangular cloth sheet with flat-pattern UVs and closed thickness hem."""
    ...

def stuffed(
    shape: Part | Sequence[tuple[float, float]],
    fill: float = 0.85,
    *,
    thickness: float | None = None,
    tie: str | None = None,
    open: bool = False,
    seam: str | None = "side",
    slump: float = 0.5,
    settle_on: str | Part | Group | Sequence[str | Part | Group] | None = "ground",
    steps: int | str = "auto",
    color: ColorLike | None = None,
    material: Material | None = None,
    seed: int | None = None,
    name: str | None = None,
) -> Part:
    """Create a closed inflated and gravity-settled stuffed cloth shape (pillow, cushion, bolster)."""
    ...

def rope(
    path: Path | Sequence[PointLike],
    radius: float,
    *,
    twist: float = 0.0,
    settle: bool = False,
    slack: float = 0.0,
    over: str | Part | Group | Sequence[str | Part | Group] | None = None,
    drape_over: str | Part | Group | Sequence[str | Part | Group] | None = None,
    settle_on: str | Part | Group | Sequence[str | Part | Group] | None = "ground",
    pin_ends: bool | tuple[bool, bool] = True,
    gravity: float = 1.0,
    steps: int | str = "auto",
    sides: int | None = None,
    cap: bool = True,
    caps: bool | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    seed: int | None = None,
    name: str | None = None,
) -> Part:
    """Create a coiled, twisted, or gravity-settled rope/cord Part."""
    ...

def scatter(
    items: Part | Group | Sequence[Part | Group],
    *,
    over: Part | Group | Sequence[Part | Group] | None = None,
    region: tuple[float, float] | float | None = None,
    at: PointLike | None = None,
    along: Path | Sequence[Path] | None = None,
    density: float | None = None,
    count: int | None = None,
    spacing: float = 0.0,
    facing: str | None = None,
    within: float = 45.0,
    height: tuple[float, float] | None = None,
    slope: tuple[float, float] | None = None,
    mask: str | Image | Sequence[str | Image] | None = None,
    avoid: Part | Group | Sequence[Part | Group] | None = None,
    scale: float | tuple[float, float] = 1.0,
    align: float = 1.0,
    turn: float = 180.0,
    tilt: float = 0.0,
    sink: float = 0.02,
    clusters: tuple[int, float] | None = None,
    weights: Sequence[float] | None = None,
    merge: bool = False,
    name: str | None = None,
    seed: int | None = None,
    pile: bool = False,
) -> Group | Part:
    """Seeded, Poisson-spaced copies of `items` over a part (`over=`), the ground (`region=`) or
    along a path (`along=`); a Group of copies, or one Part with `merge=True`. `pile=True` drops
    each copy onto the surface and the copies before it, so they heap and touch."""
    ...

class Expectation:
    """A geometric expectation verified on build (contact, gap, or containment)."""
    ...

class Allowance:
    """A named, reasoned exemption from a build check."""
    ...

def wrap(
    rod: Part,
    width: float = 0.02,
    thickness: float = 0.003,
    pitch: float | None = None,
    overlap: float = 0.3,
    start: float | None = None,
    end: float | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
) -> Part:
    """Wind a closed helical strap around a cylinder, lathe, or rod between `start` and `end`."""
    ...

def expect_contact(
    a: Part | Group | str,
    b: Part | Group | str,
    *,
    max_gap: float = 0.001,
) -> Expectation:
    """Assert that two shapes touch within `max_gap` metres."""
    ...

def expect_gap(
    a: Part | Group | str,
    b: Part | Group | str,
    *,
    axis: str | None = None,
    min_gap: float = 0.0,
    max_gap: float | None = None,
) -> Expectation:
    """Assert that the gap between `a` and `b` (optionally along `axis`) lies in `[min_gap, max_gap]`."""
    ...

def expect_within(
    inner: Part | Group | str,
    outer: Part | Group | str,
    *,
    margin: float = 0.0,
) -> Expectation:
    """Assert that `inner` lies completely within `outer`'s bounds with at least `margin` metres to spare."""
    ...

def allow_overlap(
    a: Part | Group | str,
    b: Part | Group | str,
    reason: str,
) -> Allowance:
    """Allow interpenetration between `a` and `b` with an explicit reason recorded in the report."""
    ...

def allow(
    check: str,
    part: Part | Group | str | Sequence[Part | Group | str] | None = None,
    *,
    reason: str,
) -> Allowance:
    """Allow a named warning check on a part (or whole asset) with an explicit reason recorded in the report.
    The check is a warning's `code` ("floating" covers every floating check); an unknown name raises ValueError."""
    ...

class BlobShape:
    """An immutable signed-distance primitive for mw.blob(...)."""

    @property
    def bounds(self) -> tuple[Point, Point]: ...
    @property
    def size(self) -> tuple[float, float, float]: ...
    def at(self, anchor: str = "center") -> Point: ...
    def move(
        self,
        *,
        up: float = 0.0,
        down: float = 0.0,
        left: float = 0.0,
        right: float = 0.0,
        front: float = 0.0,
        back: float = 0.0,
    ) -> BlobShape: ...
    def place(self, anchor: str, at: PointLike) -> BlobShape: ...
    def turn(
        self,
        degrees: float,
        *,
        about: str = "up",
        around: PointLike | None = None,
    ) -> BlobShape: ...
    def scale(self, factor: float) -> BlobShape: ...
    def mirrored(self, across: str = "left", *, at: PointLike | None = None) -> BlobShape: ...
    def blend(self, radius: float) -> BlobShape: ...
    def on(self, bone: Bone | str) -> BlobShape: ...
    def displace(
        self,
        amount: float,
        *,
        scale: float = 0.05,
        kind: str = "smooth",
        seed: int | None = None,
        along: str | None = None,
    ) -> BlobShape: ...
    def __repr__(self) -> str: ...
    def __eq__(self, other: object) -> bool: ...

def sphere(
    radius: float,
    *,
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create a sphere SDF primitive centred at the origin."""
    ...

def ellipsoid(
    rx: float,
    ry: float,
    rz: float,
    *,
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create an ellipsoid SDF primitive with semi-axes (rx, ry, rz) along (left, up, front)."""
    ...

def capsule(
    start_or_path: PointLike | Path,
    end: PointLike | float | None = None,
    radius_pos: float | None = None,
    *,
    radius: float | None = None,
    end_radius: float | None = None,
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create a capsule SDF primitive between two points or along a Path, with optional tapering."""
    ...

def rounded_box(
    width: float,
    height: float,
    depth: float,
    *,
    radius: float = 0.0,
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create a box SDF primitive centred at the origin with optional edge rounding radius."""
    ...

def torus(
    major_radius: float,
    minor_radius: float,
    *,
    about: str = "up",
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create a torus SDF primitive centred at the origin perpendicular to `about`."""
    ...

def cone(
    radius: float,
    height: float,
    *,
    top_radius: float = 0.0,
    round: float = 0.0,
    blend: float | None = None,
    bone: Bone | str | None = None,
) -> BlobShape:
    """Create a capped cone/frustum SDF primitive centred at the origin."""
    ...

def blob(
    *shapes: BlobShape | Sequence[BlobShape],
    blend: float = 0.0,
    minus: BlobShape | Sequence[BlobShape] = (),
    intersect: BlobShape | Sequence[BlobShape] = (),
    minus_blend: float | None = None,
    intersect_blend: float | None = None,
    detail: float | None = None,
    budget: int | None = None,
    noise: float = 0.0,
    noise_scale: float = 0.08,
    noise_kind: str = "smooth",
    noise_seed: int | None = None,
    noise_along: str | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    smooth: bool = True,
    crease: float = 45.0,
    seed: int | None = None,
    name: str | None = None,
) -> Part:
    """Build a closed organic mesh from blended SDF shapes via Dual Contouring, optional QEM budget + bake_from, and automatic unwrapping."""
    ...

def cage(
    *args: Any,
    divisions: int | tuple[int, int, int] = (1, 1, 1),
    taper: float | tuple[float, float] | None = None,
    color: ColorLike | None = None,
    material: Material | None = None,
    name: str | None = None,
) -> Part:
    """Create a quad box cage (width, height, depth, divisions=, taper=) or explicit polygon cage (vertices, faces) for Catmull-Clark subdivision; without `.subdivide()`, `mw.cage(vertices, faces)` is a mesh of your own triangles."""
    ...

# --- Slice 32: parametric bases, masks and layers -------------------------------------------------

class Base:
    """A parametric surface (`mw.base(...)` or a named base such as "chrome"); use wherever a base name goes."""
    @property
    def name(self) -> str: ...
    @property
    def color(self) -> Color: ...
    @property
    def roughness(self) -> float: ...
    @property
    def metal(self) -> float: ...
    @property
    def ior(self) -> float: ...
    @property
    def specular(self) -> float: ...
    @property
    def sheen(self) -> float: ...
    @property
    def anisotropy(self) -> float: ...
    @property
    def coat(self) -> float: ...
    @property
    def transmission(self) -> float: ...
    @property
    def subsurface(self) -> float: ...
    @property
    def iridescence(self) -> float: ...
    @property
    def dispersion(self) -> float: ...
    @property
    def relief(self) -> float: ...

def base(
    color: ColorLike,
    *,
    roughness: float = 0.5,
    metal: float = 0.0,
    ior: float = 1.5,
    specular: float = 0.5,
    sheen: float = 0.0,
    sheen_color: ColorLike | None = None,
    sheen_roughness: float = 0.5,
    anisotropy: float = 0.0,
    anisotropy_angle: float = 0.0,
    coat: float = 0.0,
    coat_roughness: float = 0.03,
    transmission: float = 0.0,
    thickness: float = 0.0,
    attenuation: ColorLike | None = None,
    subsurface: float = 0.0,
    subsurface_color: ColorLike | None = None,
    iridescence: float = 0.0,
    iridescence_ior: float = 1.3,
    iridescence_thickness: tuple[float, float] = (100.0, 400.0),
    dispersion: float = 0.0,
    relief: float = 0.0,
    relief_scale: float = 0.01,
    relief_kind: str | None = None,
    name: str | None = None,
) -> Base:
    """A parametric base (Principled-style dials, each written as its glTF extension); pass it to mw.material(...).

    color: base colour (a palette entry such as ``pal.steel`` is checked as the palette's own).
    roughness 0..1; metal 0..1; ior (dielectric index, 1.0..3.0); specular 0..1 (dielectric
    reflectance, 0.5 = 4 %). sheen 0..1 with sheen_color (default: a paler base colour) and
    sheen_roughness 0..1: cloth's lit rim. anisotropy 0..1 stretches highlights along the surface's
    u, turned by anisotropy_angle degrees. coat 0..1 and coat_roughness: a clear coat.
    transmission 0..1 with thickness (metres) and attenuation (the colour light takes on crossing
    it): glass and clear plastics. subsurface 0..1 with subsurface_color: light through skin or wax.
    iridescence 0..1 with iridescence_ior and iridescence_thickness (nm, thin to thick): an oil or
    soap film. dispersion 0..1: coloured fire in gems. relief (0..1 normal-map strength),
    relief_scale (metres per feature) and relief_kind (smooth, orange_peel, bead, rubber, grain,
    brushed, polished, spangle, hammered, pores, mottle, bone, horn, fibres, cardboard, cork,
    concrete, asphalt, marble, cracks, ...): the surface's small shape. name: the glTF material name.
    """
    ...

class Mask:
    """Where a layer shows (0 to 1); combine with * + -, .threshold(), .blur(), .remap(), .invert()."""
    def __mul__(self, other: Mask | float) -> Mask: ...
    def __rmul__(self, other: Mask | float) -> Mask: ...
    def __add__(self, other: Mask | float) -> Mask: ...
    def __radd__(self, other: Mask | float) -> Mask: ...
    def __sub__(self, other: Mask | float) -> Mask: ...
    def __rsub__(self, other: Mask | float) -> Mask: ...
    def __invert__(self) -> Mask: ...
    def threshold(self, at: float = 0.5, soft: float = 0.05) -> Mask: ...
    def blur(self, radius: float) -> Mask: ...
    def remap(self, lo: float, hi: float) -> Mask: ...
    def invert(self) -> Mask: ...

class mask:
    """Mask sources: mw.mask.edges(...), mw.mask.noise(...), ..."""
    @staticmethod
    def edges(width: float = 0.004) -> Mask: ...
    @staticmethod
    def curvature() -> Mask: ...
    @staticmethod
    def cavity() -> Mask: ...
    @staticmethod
    def occlusion() -> Mask: ...
    @staticmethod
    def height(lo: float, hi: float) -> Mask: ...
    @staticmethod
    def facing(direction: str = "up") -> Mask: ...
    @staticmethod
    def noise(scale: float = 0.1, kind: str = "cloud", seed: int | None = None, angle: float | None = None) -> Mask:
        """World-space noise. ``angle`` (kind="streaks" only) turns streaks from running down the
        surface (0) toward level (90 degrees)."""
    @staticmethod
    def stripes(along: str = "u", width: float = 0.02, gap: float | None = None, offset: float = 0.0) -> Mask:
        """Bands ``width`` metres wide every ``width + gap``. ``along="level"``: level bands by
        height above the ground, the first from ``offset`` metres up, alike on every shape;
        ``"upright"`` (or ``"v"``): bars up the sides; ``"u"``: bands along the surface's u
        (level on a box's sides, along the profile from the part's own end on round shapes)."""
    @staticmethod
    def image(image: Image, size: float = 1.0) -> Mask: ...
    @staticmethod
    def region(selection: Selection) -> Mask: ...
    @staticmethod
    def constant(value: float) -> Mask: ...

class Layer:
    """One material over another where its mask says (mw.layer(...))."""
    @property
    def material(self) -> Material: ...
    @property
    def mask(self) -> Mask: ...
    @property
    def opacity(self) -> float: ...

def layer(material: Material | Base, *, mask: Mask | float, opacity: float = 1.0) -> Layer:
    """A material shown where `mask` is high, for mw.layers(...)."""
    ...

def layers(base_material: Material | Base, layers: Sequence[Layer]) -> Material:
    """Stack layers (at most 8) over a base material; returns a Material."""
    ...

class HouseStyle:
    """Slice 37: a house style (name, version, words, look, palette, budgets, pictures)."""
    name: str
    version: int
    words: str
    look: dict[str, Any]
    palette: list[dict[str, Any]]
    budgets: dict[str, dict[str, int]]
    pictures: dict[str, Any]
    def __init__(self, name: str, look: Any, palette: Sequence[Any], *, words: str = "", budgets: Mapping[str, Any] | None = None, version: int = 1, pictures: Mapping[str, Any] | None = None, drift_delta_e: float = 12.0) -> None: ...
    @classmethod
    def load(cls, path: str | _FilePath) -> HouseStyle: ...
    def save(self, path: str | _FilePath) -> _FilePath: ...
    def to_dict(self) -> dict[str, Any]: ...

def house(key: str) -> Color:
    """Slice 37: a colour of the house style in force, by name or role (`mw.house("accent")`)."""
    ...

def house_palette() -> Palette:
    """Slice 37: the house style's palette, by colour name and by role."""
    ...

def palette_from_image(image: str | _FilePath | bytes | None = None, *, data: str | bytes | None = None, colors: int = 8, seed: int = 0) -> list[dict[str, Any]]:
    """Slice 37: the main colours of a picture, by seeded k-means in Lab (at most 12, with shares)."""
    ...

def house_style_check(build: Any, *, house_style: str | HouseStyle | None = None, out_dir: str | _FilePath | None = None, library_dir: str | _FilePath | None = None, hosted: bool = False) -> dict[str, Any]:
    """Slice 37: one sheet with a build beside its house style's reference strip and the drift numbers."""
    ...

class PrintOptions(dict[str, Any]):
    """Slice 29: print settings made by `mw.print(...)` (a dict of its keys, plus `pose`)."""
    pose: Pose | None

def print(
    format: str | Sequence[str] | None = None,
    *,
    height_mm: float | None = None,
    scale: str | float | None = None,
    unit: Literal["millimeter", "micron"] | None = None,
    process: Literal["resin", "resin_fine", "nylon", "fdm", "metal", "micro"] | str | None = None,
    pose: Pose | None = None,
    clip: str | None = None,
    time: float | None = None,
    morphs: Mapping[str, float] | None = None,
    base: Literal["round25", "round32", "round40", "square25"] | None = None,
    hollow: float | None = None,
    drain_holes: int | None = None,
    drain_hole_mm: float | None = None,
    colours: bool | int | None = None,
    colors: bool | int | None = None,
    min_wall: float | None = None,
    min_detail: float | None = None,
    min_gap: float | None = None,
    min_hole: float | None = None,
    thicken: bool | None = None,
    resolution_mm: float | None = None,
    shop: str | Mapping[str, Any] | None = None,
    colour: str | None = None,
    color: str | None = None,
    finish: str | None = None,
    fits: Sequence[Fit] | None = None,
    holes: Sequence[Hole] | None = None,
    relief: bool | None = None,
    text_relief: float | None = None,
    exact: bool | None = None,
    separate: bool | None = None,
    down: str | Mapping[str, str] | None = None,
) -> PrintOptions:
    """Slice 29: print settings for `mw.asset(..., print=mw.print(...))`: format ('3mf', 'stl',
    'obj'), size (`height_mm=` or `scale='1:56'`, else real size), unit, process and its limits
    (mm), pose or clip and time, base, hollow wall and drain holes, colours. Slice 29b:
    `process='shop:<offer id>'` with `colour=`, `finish=` and `shop=` (a profile), fits, holes,
    relief (painted detail as relief) and `text_relief` (mm; negative cuts). Slice 29d: `exact=False`
    forces the grid; `separate=True` prints each top-level part or group as its own object.
    Slice 39c: `down="top"` (or `{"lid": "top"}`, per printed object) lays that face on the bed."""
    ...

class Fit(dict[str, Any]):
    """Slice 29b: `mw.fit(kind, a, b)`, a fit between parts for printing."""

class Hole(dict[str, Any]):
    """Slice 29b: `mw.hole(diameter_mm, at=, axis=)`, a round hole printed true to size."""

def fit(
    kind: Literal["slip", "press", "hinge_in_place", "snap"],
    a: Part | Group | str | Sequence[Part | Group | str],
    b: Part | Group | str | Sequence[Part | Group | str],
    *,
    clearance_mm: float | None = None,
) -> Fit:
    """Slice 29b: when printed, `a` is cut back from `b` by the offer's clearance for this kind
    (a slip-on lid, a pressed pin, a hinge printed in place, a snap); pass it to `mw.asset`
    beside the parts or in `mw.print(fits=[...])`. The glb is unchanged."""
    ...

def hole(
    diameter_mm: float,
    *,
    at: tuple[float, float, float] | Point,
    axis: str | tuple[float, float, float] = "up",
    part: Part | Group | str | None = None,
    depth_mm: float | None = None,
) -> Hole:
    """Slice 29b: a round hole printed `diameter_mm` across after the offer's compensation (a
    2 mm centre hole), cut along `axis` through `part`; the report gives what was applied."""
    ...

class Person:
    """Slice 61: a rigged person from mw.person; pass it to mw.asset like a part."""
    name: str
    sex: str
    body: Part
    rig: Skeleton
    height_m: float
    weight: float
    beyond_human: tuple[str, ...]
    @property
    def advice(self) -> Any: ...
    @property
    def anatomy(self) -> Any: ...
    @property
    def anatomy_default(self) -> Any: ...
    @property
    def body_point_ids(self) -> Any: ...
    @property
    def crotch_anchors(self) -> Any: ...
    @property
    def expressions(self) -> tuple[str, ...]: ...
    @property
    def face_landmarks(self) -> Any: ...
    @property
    def face_rig(self) -> dict[str, Any]: ...
    def at(
        self,
        anchor: str = 'center',
    ) -> Point:
        ...
    def bind(
        self,
        *parts: Any,
        follow_skin: bool = False,
        bone: Any = None,
        over: Any = None,
        regions: Sequence[str] | str | None = None,
        push: bool = True,
        push_limit: float | Mapping[str, float] | None = None,
        seat: Any = None,
        anchor: Any = None,
        seat_point: Any = None,
        covers: Sequence[str | int] | None = None,
        side: str = 'inside',
        point_map: Mapping[int, int] | Sequence[int] | None = None,
        anchors: Mapping[int, Any] | Sequence[Any] | None = None,
        point_space: str = 'point',
        clearance: float | None = None,
        hides: bool | Sequence[str] | str | None = None,
    ) -> Any:
        ...
    def bone(
        self,
        name: str,
    ) -> Bone:
        ...
    def cage(
        self,
    ) -> tuple[list[tuple[float, float, float]], list[list[int]]]:
        ...
    def clip(
        self,
        name: str,
        **dials: Any,
    ) -> Clip:
        ...
    def clips(
        self,
        names: Sequence[str] | str | None = None,
        **dials: Any,
    ) -> list[Clip]:
        ...
    def fit(
        self,
        garment: Any,
        *,
        clips: Any = None,
        over: Any = None,
        covers: Sequence[str | int] | None = None,
        side: str = 'inside',
        seat: Any = None,
        anchor: Any = None,
        seat_point: Any = None,
    ) -> dict[str, Any]:
        ...
    def hand(
        self,
        side: str,
        pose: str,
        *,
        amount: float = 1.0,
        diameter: float | None = None,
        name: str | None = None,
    ) -> Clip:
        ...
    def move(
        self,
        **kwargs: Any,
    ) -> Group:
        ...
    def move_points(
        self,
        moves: Mapping[int, Any] | Sequence[tuple[int, Any]],
        *,
        space: str = 'surface',
    ) -> Person:
        ...
    def place(
        self,
        anchor: str,
        *,
        at: Any,
    ) -> Group:
        ...
    def surface(
        self,
    ) -> tuple[list[tuple[float, float, float]], list[list[int]]]:
        ...
    def turn(
        self,
        degrees: float,
        **kwargs: Any,
    ) -> Group:
        ...

def person(
    sex: str = 'female',
    *,
    age: float = 25.0,
    height: float | None = None,
    weight: float = 0.5,
    muscle: float = 0.5,
    frame: float = 0.0,
    hips: float = 0.0,
    legs: float = 0.0,
    head: float = 0.0,
    bust: float | None = None,
    firmness: float | None = None,
    bust_shape: str | None = None,
    bust_projection: float | None = None,
    bust_upper_fullness: float | None = None,
    bust_lower_fullness: float | None = None,
    bust_height: float | None = None,
    bust_spacing: float | None = None,
    bust_outward: float | None = None,
    bust_asymmetry: float | None = None,
    seed: int | None = None,
    penis: float | None = None,
    areola_size: float | None = None,
    nipple_size: float | None = None,
    nipple_projection: float | None = None,
    nipple_ratio: float | None = None,
    areola_color: Any = None,
    nipple_color: Any = None,
    hunch: float | None = None,
    pregnancy: float = 0.0,
    anatomy: bool | None = None,
    gravity: bool = True,
    detail: str = 'medium',
    fingers: bool = True,
    morphs: str | Sequence[str] | Mapping[str, Mapping[str, float]] | None = None,
    morph_steps: bool = False,
    expressions: str | Sequence[str] | None = 'standard',
    tone: str | float | None = None,
    color: Any = None,
    material: Any = None,
    cage_moves: Mapping[int, Any] | Sequence[tuple[int, Any]] | None = None,
    surface_moves: Mapping[int, Any] | Sequence[tuple[int, Any]] | None = None,
    regions: Mapping[str, Mapping[str, Any]] | None = None,
    name: str = 'person',
) -> Person:
    """Slice 61: a parametric rigged person (adults only, age 18 or more; anatomy only with anatomy=True or MESHWRIGHT_ANATOMY_DEFAULT=on). Dials in the rigs chapter."""
    ...
