"""Read-only screenshot browser. Expose indexed images and explicitly published timing reports on loopback."""

import hashlib
import json
import os
import re
import shutil
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PORT = 7463
PROFILES = ROOT / "target/frame-profiles"
REPLAYS = ROOT / "target/physics-replays"
ASSETS = {
    "/physics": (HERE / "physics.html", "text/html; charset=utf-8"),
    "/physics.js": (HERE / "physics.js", "text/javascript"),
    "/physics.css": (HERE / "physics.css", "text/css"),
    "/frames": (HERE / "frames.html", "text/html; charset=utf-8"),
    "/frames.js": (HERE / "frames.js", "text/javascript"),
    "/frames.css": (HERE / "frames.css", "text/css"),
    "/": (HERE / "index.html", "text/html; charset=utf-8"),
    "/gallery.js": (HERE / "gallery.js", "text/javascript"),
    "/gallery.css": (HERE / "gallery.css", "text/css"),
    "/mark.svg": (ROOT / "site/public/mark.svg", "image/svg+xml"),
}
TYPES = {
    ".png": "image/png",
    ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg",
    ".webp": "image/webp",
}


def describe(path):
    title = path.stem.replace("-", " ").replace("_", " ").capitalize()
    group = path.parent.name
    step = re.fullmatch(r"step-(\d+)", group)
    if step and path.name == "screenshot.png":
        group = path.parent.parent.name
        title = f"Step {step[1]}"
        report = path.parent.parent / "inspection.json"
        try:
            if (
                report.is_file()
                and not report.is_symlink()
                and report.stat().st_size < 1_000_000
            ):
                frames = json.loads(report.read_bytes())["frames"]
                for frame in frames:
                    if frame["step"] == int(step[1]):
                        title += f" · {float(frame['angle_deg']):g}°"
                        break
        except (OSError, KeyError, ValueError, TypeError):
            pass  # The inspection may still be writing its report.
    elif title == "Screenshot":
        title = group
        group = path.parent.parent.name
    return title, group


def inventory():
    items = []
    for directory in ("target", "captures"):
        base = ROOT / directory
        if base.is_symlink():
            continue
        for folder, dirs, files in os.walk(base):
            if Path(folder) == ROOT / "target":
                dirs[:] = [
                    d for d in dirs if d not in ("debug", "release", "doc", "package")
                ]
            for name in files:
                path = Path(folder) / name
                if (
                    path.suffix.lower() not in TYPES
                    or path.is_symlink()
                    or not path.is_file()
                ):
                    continue
                try:
                    stat = path.stat()
                except OSError:
                    continue
                if not stat.st_size:
                    continue
                relative = path.relative_to(ROOT).as_posix()
                title, group = describe(path)
                items.append(
                    {
                        "id": hashlib.sha256(relative.encode()).hexdigest()[:24],
                        "path": relative,
                        "title": title,
                        "group": group,
                        "version": str(stat.st_mtime_ns),
                        "bytes": stat.st_size,
                    }
                )
    return sorted(items, key=lambda item: (-int(item["version"]), item["path"]))


def profiles(directory=PROFILES):
    if directory.resolve() != directory or not directory.is_dir():
        return {}
    entries = {}
    for path in directory.glob("*.json"):
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", path.stem):
            continue
        if not path.is_symlink() and path.is_file() and path.stat().st_size <= 64*1024*1024:
            entries[path.stem] = path
    return entries


class Gallery(BaseHTTPRequestHandler):
    def headers_for(self, kind, size):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(size))
        self.send_header("Cache-Control", "no-store")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; frame-ancestors 'none'; object-src 'none'",
        )
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()

    def do_GET(self):
        if (
            self.headers.get("Host") != f"127.0.0.1:{PORT}"
            or self.headers.get("Sec-Fetch-Site") == "cross-site"
            and self.headers.get("Sec-Fetch-Mode") != "navigate"
        ):
            return self.send_error(403)
        route = urlsplit(self.path).path
        if route == "/images":
            body = json.dumps(inventory()).encode()
            self.headers_for("application/json", len(body))
            self.wfile.write(body)
            return
        if route in ("/profiles","/replays"):
            body = json.dumps(sorted(profiles(REPLAYS if route == "/replays" else PROFILES))).encode()
            self.headers_for("application/json", len(body))
            self.wfile.write(body)
            return
        if route.startswith(("/profiles/","/replays/")):
            path = profiles(REPLAYS if route.startswith("/replays/") else PROFILES).get(route.split("/", 2)[-1])
            if path is None:
                return self.send_error(404)
            kind = "application/json"
        elif route in ASSETS:
            path, kind = ASSETS[route]
        elif route.startswith("/image/"):
            item = next((i for i in inventory() if route == "/image/" + i["id"]), None)
            if not item:
                return self.send_error(404)
            path = ROOT / item["path"]
            kind = TYPES[path.suffix.lower()]
        else:
            return self.send_error(404)
        try:
            if path.resolve() != path:
                return self.send_error(404)
            with path.open("rb") as stream:
                self.headers_for(kind, os.fstat(stream.fileno()).st_size)
                shutil.copyfileobj(stream, self.wfile)
        except FileNotFoundError:
            self.send_error(404)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_request(self, code="-", size="-"):
        if code != 200:
            super().log_request(code, size)


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", PORT), Gallery) as server:
        print(f"http://127.0.0.1:{PORT}/", flush=True)
        server.serve_forever()
