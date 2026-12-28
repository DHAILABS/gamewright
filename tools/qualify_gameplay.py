#!/usr/bin/env python3
"""Exercise generated games through the installed CLI and real stdio transport."""
import argparse
import base64
import json
import os
from unittest.mock import patch
from pathlib import Path
import subprocess
import tempfile
import time


class Client:
    def __init__(self, gw, project, *options, binary=None):
        command=[gw, "mcp", "--stage"] if binary is None else [binary,"--mcp"]
        self.player = subprocess.Popen([*command,*options], cwd=project, text=True,
                                       stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.seq = 0
        self.request("initialize")
        self.request("notifications/initialized", notify=True)
        assert "verify" in {spec["name"] for spec in self.request("tools/list")["tools"]}

    def request(self, method, notify=False, **params):
        msg = dict(jsonrpc="2.0", method=method, params=params)
        if not notify:
            self.seq += 1
            msg["id"] = self.seq
        print(json.dumps(msg), file=self.player.stdin, flush=True)
        if not notify:
            line = self.player.stdout.readline()
            assert line, f"player exited ({self.player.poll()})"
            reply = json.loads(line)
            assert reply["id"] == self.seq and "error" not in reply, reply
            return reply["result"]

    def call(self, name_, fail=False, **params):
        reply = self.request("tools/call", name=name_, arguments=params)
        assert bool(reply.get("isError")) == fail, (name_, str(reply)[:500])
        if not fail:
            if name_ in ("camera", "compare"):
                data = base64.b64decode(reply["content"][1]["data"], validate=True)
                assert data.startswith(b"\x89PNG") and len(data) > 500
            return reply["structuredContent"]

    def __enter__(self):
        return self.call

    def __exit__(self, *exc):
        self.player.stdin.close()
        assert self.player.wait(timeout=45) == 0


def keys(gw, project, binary=None):
    """Drive genuine X11 events on a disposable private screen."""
    with subprocess.Popen(["Xvfb","-displayfd","1","-nolisten","tcp","-screen","0","1280x800x24"],
                          stdout=subprocess.PIPE,text=True) as server:
        try:
            number=server.stdout.readline().strip()
            assert number.isdigit() and server.poll() is None
            with patch.dict(os.environ,DISPLAY=":"+number):
                os.environ.pop("WAYLAND_DISPLAY",None)
                def key(action, value):
                    assert server.poll() is None
                    subprocess.run(["xdotool",action,value],check=True)
                with Client(gw,project,"--live",binary=binary) as call:
                    start=call("step",ticks=300,accept=True)
                    assert start["paused"] and start["history"]["tick"]==300
                    window = subprocess.check_output(
                        ["xdotool", "search", "--onlyvisible", "--name", "Beacon Pass"],
                        text=True, timeout=5).splitlines()[0]
                    subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True, timeout=5)
                    assert subprocess.check_output(["xdotool","getwindowfocus"],text=True).strip()==window
                    def wait_for(check):
                        ticks=[]
                        for _ in range(10):
                            state=call("scene")
                            ticks.append(state["history"]["tick"])
                            if check(state):
                                return state
                        raise AssertionError(ticks)
                    key("keydown","BackSpace")
                    try:
                        earlier=wait_for(lambda s:s["history"]["tick"]<300)
                    finally:
                        key("keyup","BackSpace")
                    # Drain one presentation plus the release before stepping.
                    call("scene")
                    paused=call("scene")
                    assert paused["paused"] and paused["history"]["tick"]<=earlier["history"]["tick"]
                    key("key","F7")
                    single=wait_for(lambda s:s["history"]["tick"]>paused["history"]["tick"])
                    assert single["history"]["tick"]==paused["history"]["tick"]+1
                    assert single["history"]["tick"]==single["history"]["latest"]
                    key("key","F6")
                    later=wait_for(lambda s:not s["paused"] and s["history"]["tick"]>single["history"]["tick"])
                    print("window key ticks", [s["history"]["tick"] for s in (start,earlier,paused,single,later)],flush=True)
        finally:
            server.terminate()


def defense(gw, project, render, window):
    with Client(gw, project) as call:
        call("edit", path="/coins", value=3, fail=True)
        assert call("scene")["state"]["coins"] == 90
    for live in [False, True] if window else [False]:
        with Client(gw, project, "--write", *(["--live"] if live else [])) as call:
            assert call("scene")["paused"]
            call("step", ticks=0, fail=True)
            call("step", ticks=1, stick=[1, 1], fail=True)
            call("step", ticks=1, events=[dict(event="key", code="Bad", down=True)], fail=True)
            assert call("scene")["history"]["tick"] == 0
            assert call("step", ticks=730, accept=True)["state"]["life"] == 0
            call("branch", name="loss")
            assert call("trace", tick=0)["state"]["life"] == 3
            assert call("scene")["history"]["tick"] == 730
            call("rewind", tick=0)
            call("edit", path="/life", value=99, fail=True)
            assert call("scene")["history"]["latest"] == 730
            assert call("edit", path="/coins", value=100)["history"]["latest"] == 0
            call("rewind", tick=12, fail=True)
            call("step", ticks=1, click=[376, 241])
            assert call("scene")["state"]["coins"] == 60
            failed=call("verify", commit=True, route=dict(version=2, frames=[dict(ticks=1, expect={"/coins":3})]))
            assert failed["passed"] is False
            assert call("scene")["history"]["tick"] == 1
            assert call("restore", name="loss")["state"]["life"] == 0
            call("drop", name="loss")
            call("rewind", tick=0)
            if render:
                call("camera", name="base")
                assert call("compare", name="base", limit=0.1)["passed"]
                assert len(call("pick", at=[500, 330])["rgba"]) == 4
                call("pick", at=[1008, 0], fail=True)
                call("step", ticks=1, click=[376, 241])
                assert call("compare", name="base", debug=True)["changed"] > 10
                stats = call("profile", samples=3)
                assert stats["summary"]["wall_ms"]["samples"] == 3
                print(json.dumps(stats["summary"]), flush=True)
                call("rewind", tick=0)
            route = json.loads((project / "route.json").read_text())
            result = call("verify", route=route, commit=True)
            assert result["passed"] and result["state"]["won"], result
            if live:
                before = call("resume")["history"]["tick"]
                time.sleep(.4)
                assert call("pause")["history"]["tick"] > before
                budget=call("scene")["renderer"]
                assert budget["target_fps"]==60
                print("live budget",budget,flush=True)
            else:
                call("resume", fail=True)
            print("defense", live, "passed", flush=True)



def vault(gw, project, render):
    with Client(gw, project, "--write") as call:
        assert call("step", ticks=90)["state"]["missed"]
        call("rewind", tick=0)
        call("step", ticks=30, stick=[1, 0])
        t = call("step", ticks=38)
        assert t["state"]["caught"] and t["debug"]["animation"]["room"]["state"] == "opening"
        assert t["history"]["latest"] == 68
        call("branch", name="impact")
        win = call("step", ticks=52)
        assert win["state"]["won"] and win["state"]["chimes"] == 1
        assert len(win["debug"]["recent_cues"]) == 2
        for tick in [49, 55, 59, 74, 87, 108]:
            call("rewind", tick=tick)
            again = call("step", ticks=120-tick)
            assert again["state"] == win["state"], (tick, again["state"], win["state"])
            assert again["debug"] == win["debug"], (tick, again["debug"], win["debug"])
        assert call("restore", name="impact")["debug"] == t["debug"]
        settled = call("step", ticks=3532)
        history = settled["history"]
        assert history["tick"] == 3600 and history["oldest"] >= 1800
        assert history["bytes"] <= 32 * 1024 * 1024 and history["points"] > 180
        call("rewind", tick=history["oldest"] - 1, fail=True)
        call("rewind", tick=history["oldest"])
        again = call("step", ticks=3600 - history["oldest"])
        assert again["state"] == settled["state"] and again["debug"] == settled["debug"]
        # The original branch survives eviction from the active timeline.
        assert call("restore", name="impact")["debug"] == t["debug"]
        call("edit", path="/speed", value=30, fail=True)
        if render:
            call("camera", name="hit", debug=True)
            assert call("compare", name="hit", debug=False)["changed"] > 20
            call("step", ticks=35)
            call("rewind", tick=68)
            assert call("compare", name="hit", limit=0.05, debug=True)["passed"]
        call("rewind", tick=0)
        call("edit", path="/speed", value=2)
        call("step", ticks=30, stick=[1, 0])
        assert call("step", ticks=60)["state"]["missed"]
        print("vault passed", flush=True)
    if render:
        for ms in ["0.000001","60000"]:
            profile=subprocess.run([gw,"profile","--budget-ms",ms],cwd=project,capture_output=True,text=True)
            data=json.loads(profile.stdout)
            assert (profile.returncode==0)==data["passed"]==(ms=="60000")
            assert data["performance"]["worst_p95_ms"]>0
            assert (project/data["output"]/"report.json").is_file()
            print("budget",ms,data["performance"],flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gw", type=Path)
    parser.add_argument("--render", action="store_true")
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--keys",action="store_true",help="exercise live input inside Xvfb with xdotool")
    opt = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        project = Path(folder) / "defense"
        subprocess.run([opt.gw.resolve(), "new", "--tower-defense", project], check=True)
        defense(opt.gw.resolve(), project, opt.render, opt.window)
        if opt.keys:
            keys(opt.gw.resolve(),project)
        project = Path(folder) / "vault"
        subprocess.run([opt.gw.resolve(), "new", "--gameplay", project], check=True)
        vault(opt.gw.resolve(), project, opt.render)
