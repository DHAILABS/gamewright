"""Public person contract and exported geometry helpers shared by the hand and pose tests."""

import numpy as np
import pytest
from scipy.spatial.transform import Rotation

import meshwright as mw
from test_slice68_keys import _parse_glb, _read_accessor
from test_slice70_clips import _sample_glb_skeleton


def test_person_adult_ages_and_default_anatomy(monkeypatch):
    monkeypatch.delenv("MESHWRIGHT_ANATOMY_DEFAULT", raising=False)
    for age in (8, 17.99):
        with pytest.raises(ValueError, match="age 18"):
            mw.person(age=age)
    with pytest.raises(ValueError, match="age 18"):
        mw.person(morphs={"younger": {"age": 15}})

    person = mw.person(age=18)
    assert person.surface()[0]
    assert person.anatomy is False
    assert person.anatomy_default == "off"


def _max_clip_edge_stretch(data):
    """Skin the exported body's triangles at each animation key and compare to rest."""
    gl, offset = _parse_glb(data)

    def read(index):
        return np.asarray(_read_accessor(data, gl, offset, index))

    skin = gl["skins"][0]
    names = [gl["nodes"][i]["name"] for i in skin["joints"]]
    inverse_bind = read(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
    prim = gl["meshes"][0]["primitives"][0]
    attrs = prim["attributes"]
    vertices = read(attrs["POSITION"])
    positions = np.column_stack((vertices, np.ones(len(vertices))))
    joints = read(attrs["JOINTS_0"])
    weights = read(attrs["WEIGHTS_0"])
    triangles = read(prim["indices"]).reshape(-1, 3)
    a = triangles.ravel()
    b = np.roll(triangles, 1, axis=1).ravel()
    rest = np.linalg.norm(vertices[a] - vertices[b], axis=1)
    # Use the same edge set as the engine's skin_stretches check.
    keep = rest > 0.001
    a, b, rest = a[keep], b[keep], rest[keep]

    results = {}
    for anim in gl["animations"]:
        times = np.unique([t for s in anim["samplers"] for t, in read(s["input"])])
        ratios = []
        for t in times:
            pose, _ = _sample_glb_skeleton(gl, data[offset:], anim["name"], t)
            world = np.tile(np.eye(4), (len(names), 1, 1))
            world[:, :3, 3] = [pose[n][0] for n in names]
            world[:, :3, :3] = Rotation.from_quat([pose[n][1] for n in names]).as_matrix()
            transforms = (world @ inverse_bind)[:, :3]
            posed = np.einsum("nk,nkij,nj->ni", weights, transforms[joints], positions)
            stretch = np.linalg.norm(posed[a] - posed[b], axis=1) / rest
            ratios.append((stretch.min(), stretch.max()))
        results[anim["name"]] = min(lo for lo, _ in ratios), max(hi for _, hi in ratios)
    return results
