#!/usr/bin/env python3
"""Core rev C12 (2026-12-27): the Fly-Buck's noise, on the routed board. Usage: core_c12.py <in> <out>

In: the routed batch 2 core after tools/fdsync.py with the new netlist (adds R27, R28, R304, C36-C38, JP2,
J4, J7).
Bench: U2's switching edges, carried over L2's winding capacitance onto the chain, reset the units' expanders;
U2 off or 10 nF GND - LINK_GND cured or nearly cured it. This script
- closes that loop at L2: C36 (C37) 1206 across the isolation gap beside it,
- shortens SW2 from about 40 mm of track, 25 mm of it a ring on B around U2, to the few mm between U2, L2, C13, R13
  and the snubber R28 / C38,
- puts C12 right under U2's VIN / RTN pins, C11 below it,
- moves D2 (VCC bias) to the right of U2, R17 to the FB node's side, away from SW2,
- adds R304, 1k EXP_RSTN pull-up on the trace to the chain connector,
- adds JP2 (U2 off) + J4 (external 12 V) and J7 (SWD on 2.54 mm).
"""
import sys

import pcbnew

V = pcbnew.VECTOR2I_MM
F, B = pcbnew.F_Cu, pcbnew.B_Cu
mm = pcbnew.ToMM
SUP = '/Supplies/'
b = pcbnew.LoadBoard(sys.argv[1])


def place(ref, x, y, layer, pad1):
    """centre of the pads at (x, y), rotated so that pad 1 lies towards pad1 = (dx, dy)"""
    fp = b.FindFootprintByReference(ref)
    if fp.GetLayer() != layer:
        fp.Flip(fp.GetPosition(), pcbnew.FLIP_DIRECTION_TOP_BOTTOM)
    best = None
    for rot in (0, 90, 180, 270):
        fp.SetOrientationDegrees(rot)
        ps = [p.GetPosition() for p in fp.Pads()]
        cx, cy = sum(p.x for p in ps) / len(ps), sum(p.y for p in ps) / len(ps)
        p1 = fp.FindPadByNumber('1').GetPosition()
        score = (p1.x - cx) * pad1[0] + (p1.y - cy) * pad1[1]
        if best is None or score > best[0]:
            best = (score, rot)
    fp.SetOrientationDegrees(best[1])
    ps = [p.GetPosition() for p in fp.Pads()]
    c = V(x, y)
    fp.Move(pcbnew.VECTOR2I(int(c.x - sum(p.x for p in ps) / len(ps)), int(c.y - sum(p.y for p in ps) / len(ps))))


def net(name):
    return b.FindNet(name) or b.FindNet(SUP + name)


def trk(name, layer, w, *pts):
    for p, q in zip(pts, pts[1:]):
        t = pcbnew.PCB_TRACK(b)
        t.SetStart(V(*p)); t.SetEnd(V(*q)); t.SetWidth(pcbnew.FromMM(w)); t.SetLayer(layer); t.SetNet(net(name))
        b.Add(t)


def via(name, x, y, d=0.5, h=0.2):
    v = pcbnew.PCB_VIA(b)
    v.SetPosition(V(x, y)); v.SetWidth(pcbnew.FromMM(d)); v.SetDrill(pcbnew.FromMM(h)); v.SetNet(net(name))
    b.Add(v)


def near(p, *pts):
    return any(abs(mm(p.x) - x) < 0.06 and abs(mm(p.y) - y) < 0.06 for x, y in pts)


# ---- old copper: the U2 nets that are redrawn, single VIN / GND pieces of the parts that move
REDRAW = [SUP + n for n in ('SW2', 'BST2', 'INJ2', 'FB2', 'UVLO2', 'VCC2')]
GONE_VIN = [(79.2, 122.8), (79.4, 122.8), (80.2, 122.0), (80.3, 122.0), (81.2, 122.9), (82.0, 122.9), (82.5, 122.4), (82.5, 122.1),
            (80.9, 122.6), (81.1, 122.6), (84.2, 126.4), (84.5, 126.1), (72.8, 143.0), (82.1, 143.0)]
items = [t for t in b.Tracks()]
n = 0
for t in items:
    name, s, e = t.GetNetname(), t.GetStart(), t.GetEnd()
    is_via = t.GetClass() == 'PCB_VIA'
    x, y = mm(s.x), mm(s.y)
    kill = name in REDRAW
    if name == SUP + 'VOUT1':
        kill = (not is_via and t.GetLayer() == B) or x < 80
    if name == 'VIN':
        if is_via:
            kill = near(s, (80.9, 122.6), (84.2, 126.4))
        elif t.GetLayer() == F or near(s, (80.9, 122.6), (81.1, 122.6)):
            kill = near(s, *GONE_VIN) or near(e, *GONE_VIN)
    if name == 'GND':
        kill = near(s, (82.1, 114.0), (82.2, 114.1), (80.0, 113.2), (80.8, 114.0))
    if name == '/Mux/MUX_RSTN':
        kill = not is_via and near(s, (89.2, 147.4)) and near(e, (88.7, 146.9))
    if kill:
        b.Delete(t); n += 1
print('removed', n, 'items')

# ---- placement (pad 1 direction)
place('R13', 79.9, 113.29, B, (0, 1))        # SW2 down, INJ2 up
place('C13', 81.78, 115.5, B, (1, 0))        # BSTR2 right, SW2 left
place('R27', 82.31, 116.9, B, (-1, 0))       # BSTR2 left, BST2 right
place('R28', 79.0, 116.4, F, (-1, 0))        # SNB2 left, SW2 right at U2 pin 8
place('C38', 78.09, 119.1, F, (0, 1))        # GND down
place('D2', 88.9, 118.3, F, (0, 1))          # VCC2 down, VOUT1 up
place('R17', 87.3, 114.5, B, (0, -1))        # FB2 up
place('C16', 85.3, 116.3, B, (-1, 0))
place('C12', 82.32, 123.44, F, (1, 0))        # VIN right, GND left: at U2 pins 2 / 1
place('C11', 83.0, 125.8, F, (1, 0))
place('JP2', 87.7, 122.6, B, (-1, 0))        # UVLO2 left
place('C36', 78.0, 110.0, F, (0, -1))        # LINK_GND up
place('C37', 90.4, 110.0, F, (0, -1))
place('J4', 60.97, 102.4, F, (1, 0))         # ISO_12V right
place('J7', 81.58, 145.0, F, (-1, 0))        # NRST SWCLK SWDIO GND 3V3 from the left
place('R304', 97.0, 143.4, F, (0, -1))       # EXP_RSTN up, on its trace; 3V3 down
r31 = b.FindFootprintByReference('R31'); r31.Move(V(0, 0.35))

# ---- switch node: U2 pin 8 - L2 pad 1 on F, one via to C13 / R13, the snubber pad beside the pin
trk('SW2', F, 0.6, (81.69, 116.2), (81.5, 115.8), (81.5, 113.9), (82.39, 113.0), (82.39, 111.9))
trk('SW2', F, 0.6, (81.69, 116.4), (79.91, 116.4))
via('SW2', 81.3, 114.2)
trk('SW2', B, 0.4, (81.3, 114.2), (81.3, 115.5))
trk('SW2', B, 0.4, (81.3, 114.2), (79.9, 114.2))
trk('SNB2', F, 0.6, (78.09, 116.4), (78.09, 118.15))
# boot: pin 7 - R27 - C13
trk('BST2', F, 0.2, (82.97, 116.44), (82.97, 115.0)); via('BST2', 82.97, 115.0)
trk('BST2', B, 0.2, (82.97, 115.0), (83.13, 115.4), (83.13, 116.9))
trk('BSTR2', B, 0.2, (82.26, 115.5), (82.26, 115.6), (81.48, 116.4), (81.48, 116.9))
# ripple injection, feedback
trk('INJ2', B, 0.2, (79.9, 112.38), (80.18, 112.1), (84.38, 112.1), (84.8, 112.52))
trk('INJ2', B, 0.2, (83.2, 112.1), (83.2, 113.2), (84.1, 114.1)); via('INJ2', 84.1, 114.1)
trk('INJ2', F, 0.2, (84.1, 114.1), (84.32, 114.1), (84.82, 114.6))
trk('VOUT1', B, 0.3, (84.0, 112.8), (84.0, 113.08), (84.4, 113.48), (84.8, 113.48))
trk('FB2', F, 0.2, (85.5, 116.44), (85.5, 115.3), (85.78, 115.02), (85.78, 114.6), (85.81, 113.4))
trk('FB2', F, 0.2, (85.8, 114.0), (86.55, 114.0)); via('FB2', 86.55, 114.0)
trk('FB2', B, 0.2, (86.55, 114.0), (87.3, 113.99))
# VCC and its bias diode
trk('VCC2', F, 0.2, (84.23, 116.44), (84.23, 115.3), (84.0, 115.1)); via('VCC2', 84.0, 115.1)
trk('VCC2', B, 0.2, (84.0, 115.1), (84.0, 115.7), (84.33, 116.03))
trk('VCC2', B, 0.2, (84.33, 116.3), (84.33, 117.0), (84.73, 117.4), (86.6, 117.4), (87.5, 118.3), (87.5, 119.95))
via('VCC2', 87.5, 119.95)
trk('VCC2', F, 0.2, (87.5, 119.95), (88.9, 119.95))
trk('VOUT1', F, 0.4, (87.8, 112.45), (88.7, 112.45), (89.3, 113.05), (89.3, 116.25), (88.9, 116.65))
# UVLO
trk('UVLO2', F, 0.2, (84.23, 121.56), (84.23, 123.3)); via('UVLO2', 84.23, 123.3)
trk('UVLO2', B, 0.2, (84.23, 123.3), (83.85, 122.92), (83.69, 122.6))
trk('UVLO2', B, 0.2, (84.23, 123.3), (84.23, 123.6), (85.11, 124.48))
trk('UVLO2', B, 0.2, (85.11, 124.3), (85.4, 124.0), (85.4, 123.0), (85.8, 122.6), (87.05, 122.6))
# input: C12 on the pins, C11 below, the plane through four vias
trk('VIN', F, 0.6, (82.97, 121.6), (83.05, 123.4))
trk('VIN', F, 0.6, (83.1, 123.4), (84.35, 124.65), (84.47, 125.2))
trk('GND', F, 0.6, (81.69, 121.6), (81.6, 123.4))
for x, y in ((85.45, 126.1), (85.45, 126.8)):
    via('VIN', x, y)
    trk('VIN', F, 0.4, (84.6, y), (x, y))
trk('VIN', B, 0.2, (84.2, 126.1), (85.45, 126.1))
# GND stitching at the hot loop, the snubber and C36's ends
for x, y in ((80.7, 122.9), (80.7, 123.7), (80.4, 126.2), (76.7, 120.5), (76.7, 119.8), (76.7, 112.3), (77.6, 113.1), (78.5, 113.1),
             (90.1, 114.4), (91.8, 112.3), (90.9, 113.1)):
    via('GND', x, y)
for x, y in ((77.3, 107.7), (78.3, 107.5), (79.3, 107.7), (89.6, 107.6), (91.2, 107.6)):
    via('LINK_GND', x, y)
# external 12 V, SWD
trk('ISO_12V', F, 0.5, (62.24, 102.4), (64.3, 102.4), (65.1, 101.6))
trk('/MCU/SWCLK', F, 0.2, (77.3, 137.6), (76.75, 138.15), (76.75, 142.71), (79.04, 145.0))
trk('/MCU/SWDIO', F, 0.2, (79.9, 136.96), (80.5, 137.5), (80.5, 143.92), (81.58, 145.0))
trk('/MCU/NRST', B, 0.2, (74.75, 143.75), (75.25, 143.75), (76.5, 145.0))
trk('+3V3', F, 0.4, (86.66, 145.0), (87.68, 146.02))
trk('+3V3', F, 0.2, (97.0, 143.91), (94.6, 143.91), (93.5, 145.01), (93.5, 145.6))
trk('/EXP_RSTN', F, 0.2, (97.0, 142.5), (97.0, 142.89))
trk('/Mux/MUX_RSTN', F, 0.2, (89.2, 147.4), (89.04, 147.24), (88.4, 147.24))
for ref in ('C36', 'C37', 'C38', 'C12', 'C11'):
    for p in b.FindFootprintByReference(ref).Pads():
        if 'GND' in p.GetNetname():
            p.SetLocalZoneConnection(pcbnew.ZONE_CONNECTION_FULL)
for ref, x, y in (('J4', 56.9, 102.4), ('J7', 74.3, 146.3), ('C2', 80.4, 137.4), ('JP2', 87.7, 120.9), ('U2', 86.8, 122.2)):
    b.FindFootprintByReference(ref).Reference().SetPosition(V(x, y))
for txt, x, y, layer in (('RST', 76.5, 147.3, F), ('CLK', 79.04, 147.3, F), ('DIO', 81.58, 147.3, F), ('GND', 84.12, 147.3, F),
                         ('3V3', 86.4, 147.3, F), ('+12V', 62.5, 104.6, F), ('-', 59.7, 104.6, F), ('U2 OFF', 87.7, 124.2, B)):
    t = pcbnew.PCB_TEXT(b)
    t.SetText(txt); t.SetPosition(V(x, y)); t.SetLayer(pcbnew.F_SilkS if layer == F else pcbnew.B_SilkS)
    t.SetTextSize(V(0.8, 0.8)); t.SetTextThickness(pcbnew.FromMM(0.15)); t.SetMirrored(layer == B)
    b.Add(t)
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
b.Save(sys.argv[2])
