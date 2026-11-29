#!/usr/bin/env python3
"""Draw connector maps of the boards for the site book, from the PCBs.

Reads each board's .kicad_pcb with pcbnew (KiCad's python) and writes an
SVG to site/src/images/: board outline, mounting holes and the parts an
installer touches, at their real positions and sizes (footprint bounding
boxes), pin 1 marked, seen from the top. Bottom-side parts are drawn
dashed and see-through. Labels sit outside the outline with leaders.

Run from anywhere after a board moves a connector:

    python3 tools/board_map_svg.py              # all boards
    python3 tools/board_map_svg.py core unit    # some of them
"""
import sys
from pathlib import Path

import pcbnew

ROOT = Path(__file__).resolve().parent.parent
IMAGES = ROOT / "site" / "src" / "images"

S = 6.0  # px per mm
FONT = 13
LINE = 15  # px between label lines
CHAR = 7.0  # rough px per character, for spacing labels apart

# Colours chosen to read on the book's light and dark themes: the drawing
# carries its own light card behind it.
CARD = "#f6f5ef"
BOARD = "#2e6b45"
BOARD_EDGE = "#173a25"
PART = "#e4e2da"
PART_EDGE = "#333"
MODULE = "#9aa3ad"
TEXT = "#1d1d1d"
MUTED = "#5b5b5b"
PIN1 = "#c0392b"
LED = "#58d68d"

# Per board: the parts to draw and label. A part is (ref, side, lines):
# side is where its label goes (top, bottom, left, right, or None for a
# label inside the part). `groups` put one caption over several parts,
# `zones` draw a dashed outline over a set of parts (a module that sits
# on its pins), `overhang` hatches the part of a footprint that reaches
# past the outline (an antenna).
BOARDS = {
    "controller": {
        "pcb": "controller-fd/granite-controller-fd.kicad_pcb",
        "out": "controller-fd-connectors.svg",
        "title": "controller-fd, top view",
        "margins": (30, 80, 215, 125),
        "parts": [
            ("J1", "top", ["J1 ETHERNET", "RJ45, 10/100"]),
            ("J4", "top-near", ["J4"]),
            ("J5", "top-near", ["J5"]),
            ("J6", "top-near", ["J6"]),
            ("J7", "top-near", ["J7"]),
            ("J2", "right", ["J2 USB", "USB-C, console", "and bench power"]),
            ("J10", "right", ["J10 DRY IN", "dry contacts, JST PH 5p"]),
            ("J15", "right", ["J15 plane link", "and 12 V in, 2x3 keyed", "bottom side, past", "the edge"]),
            ("J9", "bottom", ["J9 I2C", "sensor port, JST PH 4p"]),
        ],
        "modules": [("U1", "ESP32-C6")],
        "groups": [(["J4", "J5", "J6", "J7"], "1-WIRE probes, JST PH 3p")],
        "overhang": [("U1", ["ESP32 antenna past the edge:", "keep metal clear"])],
    },
    "core": {
        "pcb": "power/pp-48-core-fd/pp-48-core-fd.kicad_pcb",
        "out": "core-fd-connectors.svg",
        "title": "core-fd, top view",
        "margins": (210, 75, 225, 120),
        "parts": [
            ("J2", "left", ["J2 LINK IN", "from the controller", "(W_LINK), bottom side"]),
            ("U3", None, ["MCU"]),
            ("U4", None, ["CAN"]),
            ("SW1", "top", ["SW1 address", "ON = 0"]),
            ("JP1", "right", ["JP1 TERM", "link termination"]),
            ("J3", "right", ["J3 LINK OUT", "to unit 1 (W_CORELINK)", "bottom side, 2x3"]),
            ("J301", "right", ["J301 CHAIN OUT", "to unit 1 (W_CHAIN)", "bottom side, 2x7"]),
            ("J6", "right", ["J6 SWD", "10-pin Cortex"]),
            ("J5", "left", ["J5 SWD", "Tag-Connect TC2030"]),
            ("D4", "bottom", ["RUN LED", "blinks"]),
            ("D5", "left", ["12V LED", "bottom side"]),
            ("D3", "right", ["3V3 LED", "bottom side"]),
            ("J1", "bottom", ["J1 48 V in", "XT30, pin 1 = -"]),
        ],
        "modules": [],
        "groups": [],
        "overhang": [],
    },
    "unit": {
        "pcb": "power/pp-48-unit-fd/pp-48-unit-fd.kicad_pcb",
        "out": "unit-fd-connectors.svg",
        "title": "unit-fd, top view",
        "margins": (190, 95, 190, 120),
        "parts": [
            ("J303", "left", ["J303 LINK IN", "bottom side, 2x3"]),
            ("J301", "left", ["J301 CHAIN IN", "from the core or the", "previous unit", "bottom side, 2x7"]),
            ("JP301", "left", ["JP301 TERM", "caps on the last unit"]),
            ("J201", "right", ["J201 48 V in", "XT60, pin 1 = -"]),
            ("J304", "right", ["J304 LINK OUT", "bottom side, 2x3"]),
            ("J302", "right", ["J302 CHAIN OUT", "to the next unit", "bottom side, 2x7"]),
            ("J3", "top-in", ["J3 AUX"]),
            ("J53", "top-in", ["J53 AUX"]),
            ("SO1", None, []), ("SO2", None, []), ("SO3", None, []), ("SO4", None, []),
            ("SO51", None, []), ("SO52", None, []), ("SO53", None, []), ("SO54", None, []),
            ("J2", "bottom", ["J2", "front panel A"]),
            ("J1", "bottom", ["J1", "node A 19 V"]),
            ("J52", "bottom", ["J52", "front panel B"]),
            ("J51", "bottom", ["J51", "node B 19 V"]),
        ],
        "modules": [],
        "groups": [],
        "zones": [
            (["SO1", "SO2", "SO3", "SO4"], "slot A module"),
            (["SO51", "SO52", "SO53", "SO54"], "slot B module"),
        ],
        "overhang": [],
    },
}


def mm(v):
    return pcbnew.ToMM(v)


def esc(t):
    return t.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def spread(items, lo_gap):
    """Push 1-D label positions apart: items are [pos, size], sorted."""
    items.sort(key=lambda it: it[0])
    for _ in range(50):
        moved = False
        for a, b in zip(items, items[1:]):
            need = (a[1] + b[1]) / 2 + lo_gap
            if b[0] - a[0] < need:
                push = (need - (b[0] - a[0])) / 2
                a[0] -= push
                b[0] += push
                moved = True
        if not moved:
            break
    return items


def draw(name, cfg):
    board = pcbnew.LoadBoard(str(ROOT / cfg["pcb"]))
    edge = board.GetBoardEdgesBoundingBox()
    bx, by = mm(edge.GetX()), mm(edge.GetY())
    bw, bh = mm(edge.GetWidth()), mm(edge.GetHeight())
    ml, mt, mr, mb = cfg["margins"]

    def X(x):
        return ml + (x - bx) * S

    def Y(y):
        return mt + (y - by) * S

    width = ml + bw * S + mr
    height = mt + bh * S + mb
    out = []
    add = out.append
    add(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width:.0f} {height:.0f}" '
        f'width="{width:.0f}" height="{height:.0f}" font-family="sans-serif" font-size="{FONT}">'
    )
    add(
        f'<title>{esc(cfg["title"])}</title>'
        '<defs><pattern id="hatch" width="6" height="6" patternUnits="userSpaceOnUse" '
        'patternTransform="rotate(45)"><line x1="0" y1="0" x2="0" y2="6" '
        f'stroke="{MUTED}" stroke-width="1.2"/></pattern></defs>'
    )
    add(f'<rect width="100%" height="100%" rx="8" fill="{CARD}"/>')
    add(
        f'<rect x="{X(bx):.1f}" y="{Y(by):.1f}" width="{bw * S:.1f}" height="{bh * S:.1f}" '
        f'rx="{1.0 * S:.1f}" fill="{BOARD}" stroke="{BOARD_EDGE}" stroke-width="2"/>'
    )

    def fp(ref):
        f = board.FindFootprintByReference(ref)
        if f is None:
            raise SystemExit(f"{name}: {ref} not on the board")
        return f

    def box(f):
        r = f.GetBoundingBox(False)
        return mm(r.GetX()), mm(r.GetY()), mm(r.GetWidth()), mm(r.GetHeight())

    def pad1(f):
        for n in ("1", "A1"):
            for p in f.Pads():
                if p.GetNumber() == n:
                    return mm(p.GetX()), mm(p.GetY())
        return None

    def text(xp, yp, lines, anchor="middle", first_bold=True):
        for i, line in enumerate(lines):
            weight = ' font-weight="bold"' if i == 0 and first_bold else ""
            fill = TEXT if i == 0 else MUTED
            add(
                f'<text x="{xp:.1f}" y="{yp + i * LINE:.1f}" text-anchor="{anchor}" '
                f'fill="{fill}"{weight}>{esc(line)}</text>'
            )

    def leader(points):
        d = " ".join(f"{'M' if i == 0 else 'L'}{x:.1f},{y:.1f}" for i, (x, y) in enumerate(points))
        add(f'<path d="{d}" fill="none" stroke="{MUTED}" stroke-width="1"/>')

    for f in board.GetFootprints():
        if f.GetReference().startswith("H") and "MountingHole" in str(f.GetFPID().GetLibItemName()):
            add(
                f'<circle cx="{X(mm(f.GetX())):.1f}" cy="{Y(mm(f.GetY())):.1f}" r="{1.6 * S:.1f}" '
                f'fill="{CARD}" stroke="{BOARD_EDGE}" stroke-width="1.5"/>'
            )

    bottom_edge = by + bh
    for ref, label in cfg.get("modules", []):
        x, y, w, h = box(fp(ref))
        top_h = min(y + h, bottom_edge) - y
        add(
            f'<rect x="{X(x):.1f}" y="{Y(y):.1f}" width="{w * S:.1f}" height="{top_h * S:.1f}" '
            f'fill="{MODULE}" stroke="{PART_EDGE}" stroke-width="1"/>'
        )
        text(X(x + w / 2), Y(y + top_h / 2) + 4, [label], first_bold=False)

    for ref, lines in cfg.get("overhang", []):
        x, y, w, h = box(fp(ref))
        if y + h > bottom_edge:
            add(
                f'<rect x="{X(x):.1f}" y="{Y(bottom_edge):.1f}" width="{w * S:.1f}" '
                f'height="{(y + h - bottom_edge) * S:.1f}" fill="url(#hatch)" stroke="{PART_EDGE}" '
                'stroke-width="1" stroke-dasharray="4 3"/>'
            )
            text(X(x + w / 2), Y(y + h) + 22, lines, first_bold=False)

    labels = {"top": [], "bottom": [], "left": [], "right": []}
    for ref, side, lines in cfg["parts"]:
        f = fp(ref)
        x, y, w, h = box(f)
        is_led = ref.startswith("D")
        flipped = f.IsFlipped()
        style = ' stroke-dasharray="5 3" fill-opacity="0.55"' if flipped else ""
        fill = LED if is_led else PART
        add(
            f'<rect x="{X(x):.1f}" y="{Y(y):.1f}" width="{w * S:.1f}" height="{h * S:.1f}" '
            f'rx="2" fill="{fill}" stroke="{PART_EDGE}" stroke-width="1.2"{style}/>'
        )
        p = pad1(f)
        if p is not None and not is_led and not ref.startswith(("U", "SO")):
            add(f'<circle cx="{X(p[0]):.1f}" cy="{Y(p[1]):.1f}" r="3.2" fill="{PIN1}"/>')
        if side is None:
            if lines:
                text(X(x + w / 2), Y(y + h / 2) + 4, lines, first_bold=False)
            continue
        if side == "top-near":
            text(X(x + w / 2), Y(by) - 10, lines)
            continue
        if side == "top-in":
            text(X(x + w / 2), Y(y) - 6, lines, first_bold=False)
            continue
        labels[side].append((ref, lines, (x, y, w, h)))

    for refs, caption in cfg.get("zones", []):
        boxes = [box(fp(r)) for r in refs]
        x0 = min(b[0] for b in boxes)
        y0 = min(b[1] for b in boxes)
        x1 = max(b[0] + b[2] for b in boxes)
        y1 = max(b[1] + b[3] for b in boxes)
        add(
            f'<rect x="{X(x0):.1f}" y="{Y(y0):.1f}" width="{(x1 - x0) * S:.1f}" '
            f'height="{(y1 - y0) * S:.1f}" fill="none" stroke="{CARD}" stroke-width="1.5" '
            'stroke-dasharray="7 4"/>'
        )
        add(
            f'<text x="{X((x0 + x1) / 2):.1f}" y="{Y((y0 + y1) / 2) - 26:.1f}" text-anchor="middle" '
            f'fill="{CARD}" font-weight="bold">{esc(caption)}</text>'
        )

    # Top and bottom rows: x follows the part, pushed apart to fit.
    for side in ("top", "bottom"):
        rows = []
        for ref, lines, (x, y, w, h) in labels[side]:
            size = max(len(t) for t in lines) * CHAR
            rows.append([X(x + w / 2), size, lines, (x, y, w, h)])
        spread(rows, 14)
        for lx, _, lines, (x, y, w, h) in rows:
            px = X(x + w / 2)
            if side == "top":
                ly = Y(by) - 18 - LINE * (len(lines) - 1)
                leader([(px, Y(y)), (px, Y(by) - 10), (lx, Y(by) - 10), (lx, ly + LINE * (len(lines) - 1) + 4)][:: 1])
                text(lx, ly, lines)
            else:
                ly = Y(by + bh) + 30
                part_bottom = Y(min(y + h, by + bh + 20))
                leader([(px, part_bottom), (px, Y(by + bh) + 10), (lx, Y(by + bh) + 10), (lx, ly - 12)])
                text(lx, ly, lines)

    # Left and right columns: y follows the part, pushed apart to fit.
    for side in ("left", "right"):
        cols = []
        for ref, lines, (x, y, w, h) in labels[side]:
            cols.append([Y(y + h / 2), LINE * len(lines), lines, (x, y, w, h)])
        spread(cols, 10)
        for ly, size, lines, (x, y, w, h) in cols:
            py = Y(y + h / 2)
            ty = ly - size / 2 + 11
            if side == "right":
                lx = X(bx + bw) + 60
                leader([(X(x + w), py), (lx - 24, py), (lx - 8, ly)])
                text(lx, ty, lines, anchor="start")
            else:
                lx = X(bx) - 60
                leader([(X(x), py), (lx + 24, py), (lx + 8, ly)])
                text(lx, ty, lines, anchor="end")

    for refs, caption in cfg.get("groups", []):
        boxes = [box(fp(r)) for r in refs]
        gx0 = X(min(b[0] for b in boxes))
        gx1 = X(max(b[0] + b[2] for b in boxes))
        gy = Y(by) - 34
        add(
            f'<path d="M{gx0:.1f},{gy + 8:.1f} V{gy:.1f} H{gx1:.1f} V{gy + 8:.1f}" fill="none" '
            f'stroke="{MUTED}" stroke-width="1"/>'
        )
        text((gx0 + gx1) / 2, gy - 6, [caption])

    ky = height - 18
    add(f'<circle cx="{ml - 14:.1f}" cy="{ky - 4:.1f}" r="3.2" fill="{PIN1}"/>')
    add(
        f'<text x="{ml - 4:.1f}" y="{ky:.1f}" fill="{MUTED}">pin 1; dashed: bottom side. '
        f'{esc(cfg["title"])}, to scale, from the PCB file.</text>'
    )
    add("</svg>")

    IMAGES.mkdir(parents=True, exist_ok=True)
    path = IMAGES / cfg["out"]
    path.write_text("\n".join(out) + "\n")
    print(f"wrote {path.relative_to(ROOT)}")


def main() -> int:
    names = sys.argv[1:] or list(BOARDS)
    for n in names:
        if n not in BOARDS:
            print(f"unknown board {n}; known: {', '.join(BOARDS)}", file=sys.stderr)
            return 1
        draw(n, BOARDS[n])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
