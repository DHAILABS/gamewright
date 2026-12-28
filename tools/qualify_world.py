"""Black-box world and MCP acceptance checks. Requires an installed gw, no checkout."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile


def probe(gw, root):
    def run(*args, cwd=root):
        return json.loads(subprocess.check_output([gw, *args], cwd=cwd))

    world = root / "crossing"
    run("new", "--world", world)
    path = world / "world.json"
    cfg = json.loads(path.read_bytes())
    cfg["title"] = "Crossing"
    cfg["objects"]["fallen_lintel"] = dict(kind="wall", at=[1.8, 0], size=[0.3, 1.2, 2], color=[115, 62, 82])
    path.write_text(json.dumps(cfg))
    broken = subprocess.run([gw, "check"], cwd=world, capture_output=True)
    assert broken.returncode and json.loads(broken.stdout)["passed"] is False
    with subprocess.Popen([gw, "mcp", "--write"], cwd=world, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as child:
        serial = 0

        def rpc(method, notify=False, **params):
            nonlocal serial
            serial += 1
            msg = dict(jsonrpc="2.0", method=method, params=params)
            if not notify:
                msg["id"] = serial
            child.stdin.write(json.dumps(msg) + "\n")
            child.stdin.flush()
            if notify:
                return
            result = json.loads(child.stdout.readline())
            assert result["id"] == serial
            return result["result"]

        def tool(name, /, fail=False, **args):
            result = rpc("tools/call", name=name, arguments=args)
            assert bool(result.get("isError")) == fail, result.get("content", [{}])[0]
            if fail:
                return
            if name == "camera":
                assert base64.b64decode(result["content"][1]["data"]).startswith(b"\x89PNG")
            return result["structuredContent"]

        assert rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                   clientInfo={"name": "acceptance", "version": "1"})["capabilities"]["tools"] == {}
        rpc("notifications/initialized", notify=True)
        tools = rpc("tools/list")["tools"]
        assert len(tools) == 16
        assert tool("mesh", file="pine.glb")["triangles"] > 0
        assert tool("probe", to=[3, 0])["blocked_by"] == "fallen_lintel"
        tool("baseline", name="blocked")
        tool("branch", name="before")
        tool("step", stick=[1, 0], ticks=60, accept=True)
        assert tool("scene")["state"]["at"][0] < 1.8
        assert tool("trace", tick=0)["at"] == [0, 0]
        assert tool("scene")["state"]["tick"] == 60
        tool("edit_state", path="/hp", value=9, fail=True)
        assert tool("edit_state", path="/hp", value=0)["hp"] == 0
        tool("step", ticks=1, fail=True)
        assert tool("rewind", tick=0)["at"] == [0, 0]
        tool("edit", path="/speed", value=-1, persist=True, fail=True)
        assert json.loads(path.read_bytes()) == cfg
        tool("edit", path="/objects/fallen_lintel/at", value=[1.8, -2.2])
        assert tool("compare", name="blocked")["passed"] is False
        tool("restore", name="before")
        assert tool("compare", name="blocked")["changed_pixels"] == 0
        tool("edit", path="/objects/fallen_lintel/at", value=[1.8, -2.2], persist=True)
        assert tool("probe", to=[3, 0])["clear"]
        cam = dict(target=[0, 0], pitch=0.7, yaw=-0.2)
        count, x, y = tool("camera", camera=cam)["visible"]["player"]
        assert count > 1 and tool("pick", camera=cam, x=x, y=y)["id"] == "player"
        profile = tool("profile")
        tool("step", stick=[1, 0], ticks=120)
        assert tool("probe", to=[12, 0])["missing"] == ["amber", "sentinel"]
        tool("step", ticks=9999, fail=True)
        cfg = json.loads(path.read_bytes())
        path.write_text("{")
        tool("reload", fail=True)
        assert tool("scene")["state"]["tick"] == 120
        cfg["speed"] = 2
        path.write_text(json.dumps(cfg))
        tool("reload")
        assert tool("scene")["world"]["speed"] == 2
        cfg["speed"] = 3
        path.write_text(json.dumps(cfg))
        child.stdin.close()
        assert child.wait(timeout=30) == 0
    assert run("cook", cwd=world)["models"]["pine.glb"]["hit"]
    result = run("profile", cwd=world)
    frames = result["cases"]["light"]["report"]["frames"]
    final = frames[-1]
    assert final["state"]["complete"] and final["profile"]["pages"]["evictions"] >= 2
    if os.environ.get("GW_RENDERER") != "software":
        for sample in frames:
            render = sample["profile"]
            assert render["renderer"] == "cinema" and render["size"] == [1280, 720]
            assert render["pass_ms"] is None or len(render["pass_ms"]) == len(render["passes"]) == 7
        assert final["profile"]["geometry_uploads"] == final["profile"]["pages"]["swaps"]
    assert run("run", "--", "--window-test", cwd=world)["presented"] == 2
    archive = world / "game.zip"
    packaged = run("export", str(archive), cwd=world)
    assert packaged["cases"]["light"] == len(frames)
    with zipfile.ZipFile(archive) as exported:
        for asset in ("guide.pcm", "keeper.actor", "traveller.actor", "motion-license.txt",
                      "stride.json", "render.json", "surfaces.json"):
            assert exported.read(asset) == (world / asset).read_bytes()
    assert hashlib.sha256(archive.read_bytes()).hexdigest() == packaged["sha256"]
    print(json.dumps({"tools": len(tools), "blocked_and_repaired": True, "profile": profile,
                      "final": final, "archive": packaged["sha256"], "installed": packaged["cases"]}))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("gw", type=Path)
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        probe(args.gw.resolve(), Path(tmp))
