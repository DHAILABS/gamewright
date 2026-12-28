"""Slice 23c: where a glb's bytes go, for `report["bytes"]`.

The web session's mountain stream asked which parts and textures make a glb large (its normal map
alone was 1.5 MB). This reads the written glb: bytes per mesh (each mesh once, however many nodes
share it) and per texture image, largest first.
"""

from __future__ import annotations

import json
import struct
from typing import Any

#: Meshes listed by name; the rest are summed under "other_meshes".
TOP_MESHES = 40

_COMPONENT = {5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4}
_WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT2": 4, "MAT3": 9, "MAT4": 16}


def _png_size(data: bytes) -> tuple[int, int] | None:
    if data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) >= 24:
        return struct.unpack(">II", data[16:24])
    return None


def glb_bytes(raw: bytes) -> dict[str, Any]:
    """Bytes of a glb by mesh and by texture image (an empty summary if it cannot be read)."""
    out: dict[str, Any] = {"total": len(raw)}
    try:
        n = struct.unpack("<I", raw[12:16])[0]
        doc = json.loads(raw[20 : 20 + n].decode("utf-8"))
        bin_start = 20 + n + 8
    except (struct.error, ValueError, UnicodeDecodeError):
        return out
    accessors = doc.get("accessors", [])
    views = doc.get("bufferViews", [])

    def acc_bytes(i: int | None) -> int:
        if i is None or i >= len(accessors):
            return 0
        a = accessors[i]
        return int(a.get("count", 0)) * _COMPONENT.get(a.get("componentType"), 4) * _WIDTH.get(a.get("type"), 1)

    meshes = []
    for mi, mesh in enumerate(doc.get("meshes", [])):
        total, verts = 0, 0
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            total += sum(acc_bytes(i) for i in attrs.values())
            total += acc_bytes(prim.get("indices"))
            for target in prim.get("targets", []):
                total += sum(acc_bytes(i) for i in target.values())
            pos = attrs.get("POSITION")
            if pos is not None and pos < len(accessors):
                verts += int(accessors[pos].get("count", 0))
        meshes.append({"mesh": mesh.get("name", f"mesh_{mi}"), "bytes": total, "vertices": verts})
    meshes.sort(key=lambda m: (-m["bytes"], m["mesh"]))
    out["meshes"] = meshes[:TOP_MESHES]
    if len(meshes) > TOP_MESHES:
        rest = meshes[TOP_MESHES:]
        out["other_meshes"] = {"count": len(rest), "bytes": sum(m["bytes"] for m in rest)}

    textures = []
    for ii, img in enumerate(doc.get("images", [])):
        bv = img.get("bufferView")
        if bv is None or bv >= len(views):
            continue
        view = views[bv]
        size = int(view.get("byteLength", 0))
        entry: dict[str, Any] = {"image": img.get("name", f"image_{ii}"), "bytes": size, "mime": img.get("mimeType", "")}
        start = bin_start + int(view.get("byteOffset", 0))
        wh = _png_size(raw[start : start + 24])
        if wh is not None:
            entry["size_px"] = list(wh)
        textures.append(entry)
    textures.sort(key=lambda t: (-t["bytes"], t["image"]))
    out["textures"] = textures
    out["meshes_total"] = sum(m["bytes"] for m in meshes)
    out["textures_total"] = sum(t["bytes"] for t in textures)
    return out
