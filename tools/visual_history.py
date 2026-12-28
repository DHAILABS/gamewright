"""Local visual evidence for the engine checker. No network or account access."""
import hashlib
import os
from pathlib import Path
import re


def sha(data):
    return hashlib.sha256(data).hexdigest()


def publish(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(f".{os.getpid()}.part")
    try:
        tmp.write_bytes(data)
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


def pixel_difference(left, right, output):
    """Measure maximum RGBA8 component change per pixel including alpha-only edits."""
    try:
        from PIL import Image, ImageChops, UnidentifiedImageError
    except ImportError:
        return {"status": "Pillow unavailable"}
    from io import BytesIO
    try:
        with Image.open(left) as a, Image.open(right) as b:
            if a.size != b.size:
                return {"status": "resized", "before": list(a.size), "after": list(b.size)}
            if a.width * a.height > 32_000_000:
                return {"status": "over 32 megapixels"}
            diff = ImageChops.difference(a.convert("RGBA"), b.convert("RGBA"))
    except UnidentifiedImageError:
        return {"status": "not a raster"}
    r, g, b, alpha = diff.split()
    level = ImageChops.lighter(ImageChops.lighter(r, g), ImageChops.lighter(b, alpha))
    histogram = level.histogram()
    total = level.width * level.height
    changed = total - histogram[0]
    result = {"status": "measured", "pixels": total, "changed": changed,
              "max_delta": level.getextrema()[1], "bounds": level.getbbox(),
              "above_one": sum(histogram[2:]), "above_eight": sum(histogram[9:])}
    if changed:
        # Cyan marks isolated rounding differences, orange and red mark larger changes.
        heat = Image.frombytes("P", level.size, level.tobytes())
        heat.putpalette([8, 13, 21, 53, 219, 241] + [255, 184, 62] * 7 + [255, 65, 35] * 247)
        buf = BytesIO()
        heat.save(buf, format="PNG")
        publish(output, buf.getvalue())
    return result


class History:
    def __init__(self, out, project):
        self.out = Path(out)
        self.project = Path(project)

    def archive(self, data):
        key = sha(data)
        path = self.out / "blobs" / key
        if not path.is_file() or path.is_symlink() or sha(path.read_bytes()) != key:
            publish(path, data)
        return key

    def _show(self, key, folder, label):
        if not isinstance(key, str) or not re.fullmatch("[a-f0-9]{64}", key):
            raise ValueError("invalid capture hash")
        blob = self.out / "blobs" / key
        if not blob.is_file() or blob.is_symlink():
            raise ValueError("missing archived capture")
        data = blob.read_bytes()
        if sha(data) != key:
            raise ValueError("archived capture failed its checksum")
        path = self.out / "comparison" / folder / (label + ".png")
        publish(path, data)
        relative = path.relative_to(self.project).as_posix()
        return sha(relative.encode())[:24]

    def compare(self, previous, current):
        """Only compare captures from selected stages, including missing baselines."""
        changes = []
        same = 0
        for stage, check in current.items():
            now = check.get("captures", {})
            old = previous.get(stage, {}).get("captures", {})
            for name in sorted(old.keys() | now.keys()):
                a, b = old.get(name), now.get(name)
                if a == b:
                    same += 1
                    continue
                entry = {"stage": stage, "name": name, "before": a, "after": b}
                changes.append(entry)
                if a and b:
                    if not re.fullmatch(r"[a-zA-Z0-9_-]+\.png", name):
                        raise ValueError("invalid capture name")
                    folder = name[:-4] + "-" + sha((a + b).encode())[:16]
                    left = self._show(a, folder, "before")
                    right = self._show(b, folder, "after")
                    pair = self.out / "comparison" / folder
                    heat = pair / "delta.png"
                    metrics = pixel_difference(pair / "before.png", pair / "after.png", heat)
                    if metrics.get("changed"):
                        key = sha(heat.relative_to(self.project).as_posix().encode())[:24]
                        metrics["url"] = f"http://127.0.0.1:7463/#{key}"
                    entry["difference"] = metrics
                    entry["url"] = f"http://127.0.0.1:7463/#{right}~{left}~50"
        return {"identical": same, "changes": changes}
