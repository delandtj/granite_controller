#!/usr/bin/env python3
"""Core C13 (2026-12-30) on the routed C12 board. Usage: core_c13.py <in> <out>

In: the C12 board after tools/fdsync.py with the C13 netlist (U3's combined footprint, TP1-TP3).
- clears the copper that ran under U3 (its belly is a GND pad now); krt-reroute closes those nets
  (tools/core_c13.sh),
- +3V3 to U3 pins 4-6 from outside the chip, pin 7 straight into the belly pad,
- C18 / C20: the +3V3 hump on the back becomes a straight track,
- J7 (SWD on 2.54 mm) 2 mm away from J6 and 0.9 mm to the left,
- TP1-TP3: USART2 and GND on bare pads.
The Fly-Buck, the isolation gap, the connectors, the outline and the holes are not touched.
"""
import sys

import pcbnew

V = pcbnew.VECTOR2I_MM
F, B = pcbnew.F_Cu, pcbnew.B_Cu
mm = pcbnew.ToMM
b = pcbnew.LoadBoard(sys.argv[1])
CX, CY = 62.0, 132.0


def trk(name, layer, w, *pts):
    for p, q in zip(pts, pts[1:]):
        t = pcbnew.PCB_TRACK(b)
        t.SetStart(V(*p)); t.SetEnd(V(*q)); t.SetWidth(pcbnew.FromMM(w)); t.SetLayer(layer); t.SetNet(b.FindNet(name))
        b.Add(t)


def via(name, x, y, d=0.5, h=0.2):
    v = pcbnew.PCB_VIA(b)
    v.SetPosition(V(x, y)); v.SetWidth(pcbnew.FromMM(d)); v.SetDrill(pcbnew.FromMM(h)); v.SetNet(b.FindNet(name))
    b.Add(v)


def text(s, x, y, size=0.8):
    t = pcbnew.PCB_TEXT(b)
    t.SetText(s); t.SetPosition(V(x, y)); t.SetLayer(pcbnew.F_SilkS)
    t.SetTextSize(V(size, size)); t.SetTextThickness(pcbnew.FromMM(0.15))
    b.Add(t)


def at(p, x, y):
    return abs(mm(p.x) - x) < 0.06 and abs(mm(p.y) - y) < 0.06


def seg(layer, net, *ends):
    return (layer, net, ends)


# single pieces that go: (layer, net, (end, end))
GONE = [
    # the +3V3 hump behind C18 / C20, and the piece of the ring from C20 to R20 (ADR1 passes there now;
    # the ring stays closed through C18)
    seg(B, '+3V3', (58.3, 127.9), (56.7, 126.3)), seg(B, '+3V3', (58.5, 127.9), (60.9, 125.5)),
    seg(B, '+3V3', (60.9, 125.5), (62.2, 125.5)), seg(B, '+3V3', (62.5, 125.5), (62.2, 125.5)),
    seg(B, '+3V3', (63.2, 124.8), (62.5, 125.5)), seg(B, '+3V3', (65.4, 124.8), (63.2, 124.8)),
    seg(B, '+3V3', (66.4, 125.8), (65.4, 124.8)), seg(B, '+3V3', (66.4, 125.8), (66.5, 126.1)),
    seg(B, '+3V3', (65.7, 126.9), (66.5, 126.1)), seg(B, '+3V3', (65.7, 127.1), (65.7, 126.9)),
    seg(B, '+3V3', (59.1, 129.1), (59.1, 130.8)), seg(B, '+3V3', (58.5, 128.5), (59.1, 129.1)),
    # SPI escapes below U3, C21's GND via, the +3V3 via and SCL2's end at R24 beside them
    seg(F, '/MCU/SPI_SCK', (60.5, 137.2), (60.3, 137.2)), seg(F, '/MCU/SPI_SCK', (60.8, 136.9), (60.5, 137.2)),
    seg(F, '/MCU/SPI_SCK', (59.6, 137.9), (60.3, 137.2)), seg(B, '/MCU/SPI_SCK', (57.5, 138.0), (59.5, 138.0)),
    seg(B, '/MCU/SPI_SCK', (56.4, 139.1), (57.5, 138.0)),
    seg(F, '/MCU/SPI_MISO', (60.5, 137.8), (61.2, 137.1)), seg(F, '/MCU/SPI_MISO', (61.2, 137.1), (61.2, 136.2)),
    seg(B, '/MCU/SPI_MISO', (58.7, 137.5), (58.8, 137.4)), seg(B, '/MCU/SPI_MISO', (57.5, 137.5), (58.7, 137.5)),
    seg(B, '/MCU/SPI_MISO', (60.1, 137.4), (60.5, 137.8)), seg(B, '/MCU/SPI_MISO', (58.8, 137.4), (60.1, 137.4)),
    seg(F, '/MCU/MCP_CS', (60.2, 135.3), (60.2, 136.2)), seg(B, '/MCU/MCP_CS', (57.9, 135.0), (59.7, 135.0)),
    seg(B, 'GND', (58.6, 136.8), (58.9, 136.5)), seg(B, 'GND', (58.9, 136.5), (58.9, 136.0)),
    seg(F, '+3V3', (61.3, 139.3), (60.6, 139.3)), seg(B, '+3V3', (60.6, 139.3), (60.1, 139.3)),
    seg(B, '+3V3', (60.1, 139.3), (59.5, 139.9)),
    seg(B, '/SCL2', (60.4, 138.7), (61.3, 137.8)), seg(B, '/SCL2', (59.4, 138.7), (60.4, 138.7)),
    # J7's old connections
    seg(F, '/MCU/SWCLK', (76.75, 142.71), (79.04, 145.0)), seg(F, '/MCU/SWDIO', (80.5, 143.92), (81.58, 145.0)),
    seg(B, '/MCU/NRST', (74.75, 143.75), (75.25, 143.75)), seg(B, '/MCU/NRST', (75.25, 143.75), (76.5, 145.0)),
    seg(F, '+3V3', (86.66, 145.0), (87.68, 146.02)),
    seg(B, '/SDA2', (77.9, 146.7), (77.9, 140.1)), seg(B, '/SDA2', (68.8, 155.8), (77.9, 146.7)),
]
REDO = ('/MCU/ADR1', '/MCU/ADR2', '/CAN_RX')   # short nets, routed again from scratch
INNER = ('/MCU/SWCLK', '/SCL2', '/CAN_RX', '/MCU/MCP_CS', '/MCU/ADR1', 'GND', '+3V3')
VIAS = ((59.6, 137.9), (60.5, 137.8), (58.6, 136.8), (60.6, 139.3))      # SCK, MISO, C21's GND, +3V3
n = 0
hit = set()
for t in [x for x in b.Tracks()]:
    s, e, name = t.GetStart(), t.GetEnd(), t.GetNetname()
    kill = False
    if t.GetClass() != 'PCB_VIA':
        for i, (lay, net, (p, q)) in enumerate(GONE):
            if t.GetLayer() == lay and name == net and ((at(s, *p) and at(e, *q)) or (at(s, *q) and at(e, *p))):
                kill = True; hit.add(i)
    elif any(at(s, *p) for p in VIAS):
        kill = True
    # everything on F, and every via, inside the pad ring
    if t.GetClass() == 'PCB_VIA' or t.GetLayer() == F:
        for k in range(21):
            x, y = mm(s.x + (e.x - s.x) * k / 20) - CX, mm(s.y + (e.y - s.y) * k / 20) - CY
            if abs(x) < 3.25 and abs(y) < 3.25:
                if name not in INNER:
                    raise SystemExit('unexpected copper under U3: ' + name)
                kill = True
    if name in REDO:
        kill = True
    if kill:
        b.Delete(t); n += 1
miss = [g for i, g in enumerate(GONE) if i not in hit]
print('removed', n, 'items; not found:', miss)

# ---- U3's supply pins
trk('+3V3', F, 0.3, (57.8, 130.75), (57.8, 131.75))
trk('+3V3', F, 0.3, (57.8, 130.75), (56.75, 130.75), (56.63, 130.63)); via('+3V3', 56.63, 130.63)
trk('+3V3', B, 0.4, (56.63, 130.63), (57.92, 130.63), (58.52, 130.03), (58.52, 128.2))
trk('GND', F, 0.3, (58.0, 132.25), (60.0, 132.25))
# escapes of pins 13-17: TX and RX go straight down, CS / SCK / MISO each to a via
trk('/MCU/UART_TX', F, 0.2, (59.25, 136.75), (58.15, 137.85), (58.15, 140.5))
trk('/MCU/UART_RX', F, 0.15, (59.75, 136.83), (58.6, 137.98), (58.6, 140.5))
trk('/MCU/MCP_CS', F, 0.2, (60.25, 136.9), (59.95, 137.32)); via('/MCU/MCP_CS', 59.95, 137.32)
trk('/MCU/MCP_CS', B, 0.2, (59.95, 137.32), (59.95, 135.4), (59.55, 135.0), (57.9, 135.0))
trk('/MCU/SPI_SCK', F, 0.2, (60.75, 136.9), (60.75, 137.25), (60.0, 138.0), (60.0, 138.34)); via('/MCU/SPI_SCK', 60.0, 138.34)
trk('/MCU/SPI_SCK', B, 0.2, (60.0, 138.34), (59.86, 138.2), (57.3, 138.2), (56.4, 139.1))
trk('/MCU/SPI_MISO', F, 0.2, (61.25, 136.9), (61.25, 137.5), (60.8, 137.95)); via('/MCU/SPI_MISO', 60.8, 137.95)
trk('/MCU/SPI_MISO', B, 0.2, (60.8, 137.95), (60.68, 137.83), (57.83, 137.83), (57.5, 137.5))
trk('/SCL2', B, 0.2, (61.3, 137.8), (61.3, 138.3), (60.71, 138.89), (59.2, 138.89))
trk('+3V3', F, 0.4, (61.3, 139.3), (60.6, 139.3), (60.3, 139.6)); via('+3V3', 60.3, 139.6)
trk('+3V3', B, 0.4, (60.3, 139.6), (59.8, 139.6), (59.5, 139.9))
# C18 - C20, straight; the feed from (57.0, 126.5)
trk('+3V3', B, 0.4, (57.0, 126.5), (57.6, 127.1), (63.42, 127.1), (64.52, 128.2))
trk('+3V3', B, 0.4, (58.52, 127.1), (58.52, 128.2))

# ---- J7: pin 1 to (75.6, 147.0)
j7 = b.FindFootprintByReference('J7')
j7.Move(V(75.6 - 76.5, 147.0 - 145.0))
j7.Reference().SetPosition(V(73.2, 148.6))
trk('/MCU/SWCLK', F, 0.2, (76.75, 142.71), (76.75, 145.61), (78.14, 147.0))
trk('/MCU/SWDIO', F, 0.2, (80.5, 143.92), (80.5, 146.82), (80.68, 147.0))
trk('/MCU/NRST', B, 0.2, (73.2, 145.3), (73.9, 145.3), (75.6, 147.0))
trk('+3V3', F, 0.4, (85.76, 147.0), (85.8, 147.9))
trk('/SDA2', B, 0.2, (77.9, 140.1), (77.9, 144.5), (76.87, 145.53), (76.87, 148.13), (69.2, 155.8), (68.8, 155.8))
for d in [x for x in b.GetDrawings()]:
    if d.GetClass() == 'PCB_TEXT' and d.GetText() in ('RST', 'CLK', 'DIO', 'GND', '3V3') and abs(mm(d.GetPosition().y) - 147.3) < 0.1:
        d.Move(V(-0.9, 2.05))

# ---- USART2 pads, names, board name
for ref, x, label in (('TP1', 55.0, 'TX'), ('TP2', 58.0, 'RX'), ('TP3', 61.0, 'GND')):
    fp = b.FindFootprintByReference(ref)
    fp.SetPosition(V(x, 160.5))
    fp.Reference().SetVisible(False); fp.Value().SetVisible(False)
    text(label, x, 162.3)
text('CORE C13', 58.0, 165.5, 1.0)
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
b.Save(sys.argv[2])
