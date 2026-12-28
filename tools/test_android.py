"""Exercise a signed Tide Vault APK on a dedicated, already booted emulator."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time
import uuid
import xml.etree.ElementTree as ET
import zipfile

from android_package import ROOT, cargo_env, java_path, run, toolchain


def checkpoints(adb, tools, trace):
    manifest = ROOT / "crates/web/Cargo.toml"
    triple = "x86_64-linux-android"
    output = run("cargo", "test", "--locked", "--release", "--example", "tide", "--target", triple,
                 "--manifest-path", manifest, "--message-format=json-render-diagnostics", "--no-run",
                 env=cargo_env(tools, triple, manifest))
    binaries = [item["executable"] for item in map(json.loads, output.splitlines()) if item.get("executable")]
    if len(binaries) != 1:
        raise ValueError("missing native game test")
    binary = "/data/local/tmp/gw-" + uuid.uuid4().hex
    try:
        adb("push", binaries[0], binary)
        adb("shell", "chmod", "755", binary)
        log = adb("shell", binary, "--nocapture", "--test-threads=1")
    finally:
        adb("shell", "rm", "-f", binary)
    android = [json.loads(line.split("GW_CHECK ")[1]) for line in log.splitlines() if "GW_CHECK " in line]
    desktop = [json.loads(line)["detail"] for line in trace.read_text().splitlines()[1:]]
    if len(android) != 18 or desktop != android:
        raise ValueError("Android and desktop traces differ")
    print("Matched all 18 native checkpoints")


def exercise(args):
    java_path()
    build, _, tools = toolchain()
    command = ["adb", "-s", args.serial]

    def adb(*flags):
        return run(*command, *flags).strip()

    if adb("shell", "getprop", "ro.kernel.qemu") != "1":
        raise ValueError("use a dedicated Android emulator")
    run(build / ("apksigner.bat" if os.name == "nt" else "apksigner"), "verify", args.apk)
    with zipfile.ZipFile(args.apk) as package:
        if "lib/x86_64/libgame.so" not in package.namelist():
            raise ValueError("include x86_64 for this emulator")
    info = run(build / "aapt", "dump", "badging", args.apk)
    app = re.search(r"package: name='([a-z0-9._]+)'", info)[1]
    if "uses-permission:" in info or "name='dev.gamewright.Player'" not in info:
        raise ValueError("expected an offline Gamewright application")
    if args.trace:
        checkpoints(adb, tools, args.trace)

    def shot(name):
        if args.out:
            args.out.mkdir(parents=True, exist_ok=True)
            (args.out / (name+".png")).write_bytes(subprocess.check_output([*command, "exec-out", "screencap", "-p"]))

    xml = "/data/local/tmp/gw-" + uuid.uuid4().hex + ".xml"

    def controls():
        adb("shell", "uiautomator", "dump", xml)
        root = ET.fromstring(adb("shell", "cat", xml))
        items = {}
        for node in root.iter("node"):
            if node.get("package") != app:
                continue
            bounds = list(map(int, re.findall(r"\d+", node.get("bounds"))))
            for key in ("content-desc", "text"):
                label = node.get(key)
                if label:
                    items[label] = bounds
        return items

    def tap(bounds):
        x, y, right, bottom = bounds
        adb("shell", "input", "tap", str((x + right)//2), str((y + bottom)//2))
        time.sleep(.4)

    def launch(cold):
        adb("shell", "am", "start", "-W", *(["-S"] if cold else []), "-n", app+"/dev.gamewright.Player")
        time.sleep(1)

    rotation = adb("shell", "wm", "user-rotation").split()
    if rotation not in (["free"], ["lock", "0"], ["lock", "1"], ["lock", "2"], ["lock", "3"]):
        raise ValueError("unexpected rotation setting")
    try:
        adb("install", "-r", args.apk)
        adb("shell", "wm", "user-rotation", "lock", "0")
        launch(True)
        ui = controls()
        if "0 of 3" not in ui or ui["Enable sound"][2] >= ui["Pause"][0]:
            raise ValueError("wrong initial state or overlapping buttons")
        tap(ui["Enable sound"])
        shot("portrait")
        w, h = map(int, re.findall(r"(\d+)x(\d+)", adb("shell", "wm", "size"))[-1])
        adb("shell", "input", "swipe", str(w//5), str(h*3//4), str(w//5), str(h//2), "2000")
        state = controls()
        if "1 of 3" not in state or "Mute sound" not in state:
            raise ValueError("swipe or sound toggle failed")
        adb("shell", "input", "keyevent", "KEYCODE_HOME")
        time.sleep(1)
        launch(False)
        resumed = controls()
        if "1 of 3" not in resumed or "Paused" not in resumed:
            raise ValueError("lost game state in background")
        tap(resumed["Resume"])
        adb("shell", "wm", "user-rotation", "lock", "1")
        time.sleep(1)
        landscape = controls()
        if "1 of 3" not in landscape or landscape["Mute sound"][2] >= landscape["Pause"][0]:
            raise ValueError("rotation changed game state or obscured controls")
        print("Touch pickup, audio toggle, pause, graphics recreation and rotation passed")
        tap(landscape["Pause"])
        tap(controls()["Restart"])
        shot("landscape")
        ui = controls()
        if "0 of 3" not in ui:
            raise ValueError("restart did not clear the relics")
        pid = adb("shell", "pidof", app)
        tap(next(v for k, v in ui.items() if k.endswith("Watch run")))
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            log = adb("logcat", "-d", "--pid="+pid, "-s", "Gamewright:I")
            states = [json.loads(line.split("HUD ")[1]) for line in log.splitlines() if "HUD {" in line]
            if states and states[-1].get("complete"):
                break
            time.sleep(.5)
        counts = [sum(s["progress"]) for s in states]
        if not states or not states[-1]["complete"] or counts[-5:] != [0, 1, 2, 3, 3]:
            raise ValueError(f"walkthrough failed with pickup counts {counts}")
        if states[-2]["task"] != "Walk through the gate" or "Vault restored" not in controls():
            raise ValueError("gate or escape failed")
        shot("finish")
        tap(controls()["Restart"])
        if "0 of 3" not in controls():
            raise ValueError("could not start another game")
        print("Walkthrough, all pickups, gate, escape and restart passed")
    finally:
        adb("shell", "wm", "user-rotation", *rotation)
        adb("shell", "rm", "-f", xml)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--serial", required=True, help="test emulator serial from adb devices")
    parser.add_argument("--trace", type=Path, help="18-frame desktop Tide Vault JSONL at 1 fps")
    parser.add_argument("--out", type=Path, help="save portrait, landscape and finish screenshots")
    exercise(parser.parse_args())
