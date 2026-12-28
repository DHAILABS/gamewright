"""Audit unmodified examples from a local ASWF MaterialX 1.39.6 checkout.

The SDK checks the document. The Gamewright column only covers the import
and compile step. No textures, lighting, renderers or screenshots are compared.
"""

import argparse
import collections
import csv
import json
import subprocess
import sys
from pathlib import Path

import MaterialX as mx


def audit(source, shader, root):
    library = mx.createDocument()
    mx.loadLibraries(
        mx.getDefaultDataLibraryFolders(), mx.getDefaultDataSearchPath(), library
    )
    for path in sorted(source.rglob("*.mtlx")):
        doc = mx.createDocument()
        try:
            mx.readFromXmlFile(doc, str(path))
            doc.setDataLibrary(library)
            ok, reason = doc.validate()
        except (
            RuntimeError,
            ValueError,
            OSError,
            mx.ExceptionFileMissing,
            mx.ExceptionParseError,
        ) as exc:
            ok, reason = False, str(exc)
        command = (
            [shader, "import", "--root", root, path.relative_to(root)]
            if root
            else [shader, "validate", path]
        )
        check = subprocess.run(command, text=True, capture_output=True, check=False)
        report = json.loads(check.stdout) if root and not check.returncode else {}
        why = check.stderr.strip().splitlines()[-1].strip() if check.returncode else ""
        yield (
            path.relative_to(source).as_posix(),
            ok,
            check.returncode == 0,
            why or reason.strip(),
            len(report.get("materials", {})),
            len(report.get("assignments", [])),
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "source", type=Path, help="resources/Materials/Examples directory"
    )
    parser.add_argument(
        "--shader",
        type=Path,
        default=Path(__file__).parent / "world-viewer/target/debug/shader",
    )
    parser.add_argument(
        "--root",
        type=Path,
        help="Asset package root for full document import including local includes and looks",
    )
    args = parser.parse_args()
    if mx.getVersionString() != "1.39.6":
        parser.error("Install MaterialX==1.39.6 for this comparison")
    rows = list(audit(args.source, args.shader, args.root))
    if not rows:
        parser.error("No examples found")
    csvout = csv.writer(sys.stdout, lineterminator="\n")
    header = ["document", "sdk_1.39.6_valid", "gamewright_compiles", "diagnostic"]
    if args.root:
        header.extend(["material_roots", "look_assignments"])
    csvout.writerow(header)
    csvout.writerows(row[: len(header)] for row in rows)
    print(
        f"{sum(r[1] for r in rows)}/{len(rows)} SDK valid, "
        f"{sum(r[2] for r in rows)}/{len(rows)} compile",
        file=sys.stderr,
    )
    for key, count in sorted(
        collections.Counter(r[0].split("/")[0] for r in rows).items()
    ):
        n = sum(r[2] for r in rows if r[0].split("/")[0] == key)
        print(f"{key} {n}/{count}", file=sys.stderr)


if __name__ == "__main__":
    main()
