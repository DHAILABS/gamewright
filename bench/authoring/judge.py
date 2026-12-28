"""Score one project against the hidden scripts. Usage: judge.py PROJECT PHASE"""
import json, os, struct, subprocess, sys, tempfile, time, zlib
HERE = os.path.dirname(os.path.abspath(__file__))
COLORS = {"player": (0xF2, 0xC1, 0x4E), "wall": (0x5B, 0x6C, 0x7D), "warden": (0xD1, 0x49, 0x5B),
          "lit": (0xFF, 0xE9, 0xA8), "unlit": (0x3A, 0x3F, 0x4B), "closed": (0x7A, 0x4E, 0x2D), "open": (0x6B, 0xCB, 0x77)}


def png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    at, chunks, header = 8, b"", None
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + size]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        if kind == b"IDAT":
            chunks += body
        at += 12 + size
    w, h, depth, color, _, _, interlace = header
    assert depth == 8 and color in (2, 6) and interlace == 0, f"unsupported PNG kind {header}"
    n = 3 if color == 2 else 4
    raw, rows, prev = zlib.decompress(chunks), [], bytearray(w * n)
    for y in range(h):
        f, line = raw[y * (w * n + 1)], bytearray(raw[y * (w * n + 1) + 1:(y + 1) * (w * n + 1)])
        for i in range(len(line)):
            a = line[i - n] if i >= n else 0
            b, c = prev[i], (prev[i - n] if i >= n else 0)
            if f == 1: line[i] = (line[i] + a) & 255
            elif f == 2: line[i] = (line[i] + b) & 255
            elif f == 3: line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(line)
        prev = line
    return w, h, lambda x, y: tuple(rows[y][x * n:x * n + 3])


def close(a, b, tol):
    if isinstance(a, bool) or isinstance(b, bool) or isinstance(a, str) or isinstance(b, str):
        return a == b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(a - b) <= tol
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(close(x, y, tol) for x, y in zip(a, b))
    return a == b


def main(project, phase):
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    results, total, good = {}, 0, 0
    names = sorted(f[:-5] for f in os.listdir(f"{HERE}/scripts") if f.startswith(f"p{phase}-"))
    for name in names:
        script, expected = f"{HERE}/scripts/{name}.json", json.load(open(f"{HERE}/expected/{name}.json"))["observations"]
        level = [f"{HERE}/level2.json"] if "level2" in name else []
        entry = {"observations": len(expected), "matched": 0}
        with tempfile.TemporaryDirectory() as tmp:
            out, started = f"{tmp}/out.json", time.time()
            try:
                run = subprocess.run(["./check", script, out, *level], cwd=project, env=env, capture_output=True, timeout=600)
                entry["seconds"] = round(time.time() - started, 2)
                got = json.load(open(out))["observations"]
                keys = None
                for want, have in zip(expected, got):
                    bad = [k for k in want if k not in have or not close(want[k], have[k], 0.6 if k in ("player", "warden", "wardens") else 0)]
                    if not bad:
                        entry["matched"] += 1
                    elif "first_mismatch" not in entry:
                        entry["first_mismatch"] = {"tick": want["tick"], "fields": bad, "want": {k: want[k] for k in bad}, "got": {k: have.get(k) for k in bad}}
                if len(got) != len(expected):
                    entry["count"] = len(got)
            except Exception as error:
                entry["error"] = f"{type(error).__name__}: {error}"[:300]
                if "run" in dir():
                    entry["stderr"] = run.stderr.decode(errors="replace")[-300:]
        entry["pass"] = entry["matched"] == len(expected) and "count" not in entry and "error" not in entry
        total += len(expected); good += entry["matched"]
        results[name] = entry
    # Pictures: entity colours at known places after known scripts.
    shots = {}
    plan = [(f"p{phase}-idle", [], "idle")] + ([(f"p{phase}-win" if phase == 1 else "p2-win-walk", [], "win")]) + \
           ([("p2-level2-idle", [f"{HERE}/level2.json"], "level2")] if phase == 2 else [])
    for name, level, label in plan:
        final = json.load(open(f"{HERE}/expected/{name}.json"))["observations"][-1]
        spec = json.load(open(level[0])) if level else json.load(open(f"{HERE}/level1.json"))
        entry = {"probes": 0, "matched": 0}
        with tempfile.TemporaryDirectory() as tmp:
            out = f"{tmp}/shot.png"
            try:
                run = subprocess.run(["./shot", f"{HERE}/scripts/{name}.json", out, *level], cwd=project, env=env, capture_output=True, timeout=600)
                w, h, pixel = png(out)
                entry["size"] = [w, h]
                probes = [("player", final["player"])]
                probes += [("warden", p) for p in (final["wardens"] if phase == 2 else [final["warden"]])]
                probes += [("wall", [x + ww / 2, y + hh / 2]) for x, y, ww, hh in spec["walls"]]
                lit = final.get("lanterns") or [final["lit"] == len(spec["lanterns"])] * len(spec["lanterns"])
                gx, gy, gw, gh = spec["gate"]
                probes += [("open" if all(lit) else "closed", [gx + gw / 2, gy + gh - 2])]
                for kind, (x, y) in probes:
                    entry["probes"] += 1
                    if (w, h) == (640, 360):
                        got = pixel(min(639, int(x * 2)), min(359, int(y * 2)))
                        if all(abs(a - b) <= 12 for a, b in zip(got, COLORS[kind])):
                            entry["matched"] += 1
                        else:
                            entry.setdefault("misses", []).append({"kind": kind, "at": [x, y], "got": list(got)})
                import shutil
                os.makedirs(f"{HERE}/shots", exist_ok=True)
                shutil.copy(out, f"{HERE}/shots/{os.path.basename(os.path.abspath(project))}-p{phase}-{label}.png")
            except Exception as error:
                entry["error"] = f"{type(error).__name__}: {error}"[:300]
                if "run" in dir():
                    entry["stderr"] = run.stderr.decode(errors="replace")[-300:]
        entry["pass"] = entry["probes"] > 0 and entry["matched"] == entry["probes"]
        shots[label] = entry
    report = {"project": project, "phase": phase, "scripts_passed": sum(r["pass"] for r in results.values()), "scripts": len(results),
              "observations_matched": good, "observations": total, "shots_passed": sum(s["pass"] for s in shots.values()),
              "shots": len(shots), "detail": results, "shot_detail": shots}
    print(json.dumps(report, indent=1))


main(sys.argv[1], int(sys.argv[2]))
