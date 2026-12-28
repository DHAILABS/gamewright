#!/usr/bin/env python3
"""Export public runtime signatures and local rustdoc links as JSON."""
import argparse
import html
import json
import os
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
VIEW = ROOT / "tools/world-viewer"
DEVICES = ROOT / "crates/devices"
MEDIA = ROOT / "crates/media"
CRATES = ["gamewright", "gw-assets", "gw-audio", "gw-physics", "gw-play", "gw-replica", "gw-scene", "gw-spatial", "gw-tiles"]
ITEM = re.compile(r'<pre class="rust item-decl">(.*?)</pre>', re.S)
METHOD = re.compile(r'<section id="((?:method|tymethod)\.[^"]+)"[^>]*>[^<]*(?:<a [^>]*>.*?</a>)?\s*<h4 class="code-header">(.*?)</h4>', re.S)


def plain(markup):
    return " ".join(html.unescape(re.sub("<[^>]*>", "", markup)).split())


def collect(root, name):
    directory = root / os.environ.get("CARGO_TARGET_DIR", "target") / "doc" / name
    if not directory.is_dir():
        raise ValueError(f"missing {directory}, run without --cached")
    for page in sorted(directory.rglob("*.html")):
        parts = page.name.split(".")
        if len(parts) != 3 or parts[0] not in {"fn", "struct", "enum", "type", "trait", "constant", "macro", "union", "static"}:
            continue
        body = page.read_text()
        declaration = ITEM.search(body)
        if not declaration:
            continue
        symbol = "::".join([name, *page.parent.relative_to(directory).parts, parts[1]])
        link = (root.relative_to(ROOT) / "target/doc" / name / page.relative_to(directory)).as_posix()
        description = re.search(r'<div class="docblock"><p>(.*?)</p>', body[declaration.end():].split('<h2', 1)[0], re.S)
        signature = re.sub(r"Show [0-9]+ (fields|variants)", "", plain(declaration[1]))
        if parts[0] in {"constant", "static"}:
            signature = signature.partition(" = ")[0].rstrip(";") + ";"
        yield dict(path=symbol, kind=parts[0], signature=signature, doc=link,
                   summary=plain(description[1]) if description else "")
        for anchor, signature in METHOD.findall(body):
            signature = plain(signature)
            if signature.startswith("pub ") or parts[0] == "trait" and anchor.startswith("tymethod."):
                yield dict(path=symbol+"::"+anchor.split(".",1)[1], kind="method",
                           signature=signature, doc=link+"#"+anchor)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--html", type=Path, help="also write an offline search page")
    parser.add_argument("--cached", action="store_true", help="use already generated docs")
    parser.add_argument("query", nargs="*", help="require all terms, ignoring case")
    args = parser.parse_args()
    if not args.cached:
        command = ["cargo", "doc", "--offline", "--locked", "--no-deps", "--lib"]
        subprocess.run(command+["--all-features"]+[v for c in CRATES for v in ("-p", c)], cwd=ROOT, check=True)
        subprocess.run(command+["--features", "gameplay"], cwd=VIEW, check=True)
        subprocess.run(command, cwd=DEVICES, check=True)
        subprocess.run(command, cwd=MEDIA, check=True)
    sources = [(ROOT, name.replace("-", "_")) for name in CRATES]+[(VIEW, "world_viewer"), (DEVICES, "gw_devices"), (MEDIA, "gw_media")]
    items = [row for root, name in sources for row in collect(root, name)]
    required = {"world_viewer::world::gameplay::Sim::cue", "gw_scene::world::World::restore", "world_viewer::world::timeline::Player::advance",
                "gw_devices::Controllers::rumble", "gw_media::decode", "gw_replica::private::Channel::seal"}
    if not required.issubset({r["path"] for r in items}):
        parser.error("rustdoc output changed or incomplete, rebuild documentation")
    matches = [r for r in items if all(term.casefold() in r["path"].casefold() for term in args.query)]
    if args.html:
        template = (ROOT / "tools/sdk/api.html").read_text(encoding="utf-8")
        encoded = json.dumps(matches, ensure_ascii=True).replace("<", "\\u003c")
        args.html.write_text(template.replace("__ITEMS__", encoded), encoding="utf-8")
    print(json.dumps({"schema": 1, "items": matches}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
