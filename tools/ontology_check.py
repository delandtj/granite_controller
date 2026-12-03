#!/usr/bin/env python3
"""Check the code pointers in ontology/*.md.

A pointer is `granite:<path>[:<line>]` or `metal:<path>[:<line>]`.
metal-provider.md also uses the short forms `S/<path>` and `G/<path>`.
Reports every pointer whose file is missing or whose line is past the
end of the file. Exit status 1 when any is broken.
"""
import argparse
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
SHORT = {
    "S/": "crates/my_provider_compute_metal_server/",
    "G/": "crates/my_granite_pdu_lib/",
}
FULL = re.compile(r"\b(granite|metal):([A-Za-z0-9_./-]+)(?::(\d+))?")
ABBR = re.compile(r"(?<![A-Za-z0-9_/:])([SG]/)([A-Za-z0-9_./-]+)(?::(\d+))?")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--metal", default="~/Geomind/my_provider_compute_metal",
                    help="checkout of my_provider_compute_metal")
    args = ap.parse_args()
    metal = pathlib.Path(args.metal).expanduser()
    roots = {"granite": REPO, "metal": metal}
    if not metal.is_dir():
        print(f"note: {metal} not found, metal: pointers are skipped")
        roots.pop("metal")

    seen = bad = 0
    for md in sorted((REPO / "ontology").glob("*.md")):
        for n, text in enumerate(md.read_text().splitlines(), 1):
            found = [(m.group(1), m.group(2), m.group(3)) for m in FULL.finditer(text)]
            found += [("metal", SHORT[m.group(1)] + m.group(2), m.group(3))
                      for m in ABBR.finditer(text)]
            for repo, path, line in found:
                path = path.rstrip(".")
                if repo not in roots or path.endswith("/") or "<" in path:
                    continue
                seen += 1
                target = roots[repo] / path
                if not target.is_file():
                    print(f"{md.name}:{n}: missing {repo}:{path}")
                    bad += 1
                elif line and int(line) > len(target.read_text(errors="replace").splitlines()):
                    print(f"{md.name}:{n}: {repo}:{path} has no line {line}")
                    bad += 1
    print(f"{seen} pointers, {bad} broken")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
