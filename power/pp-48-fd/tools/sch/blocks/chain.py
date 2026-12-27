"""Chain sheet: the board-to-board link between neighbouring plane boards, a
right-angle 2x7 2.54 mm plug / socket pair that mates directly in the plane
of the boards, no cable (docs/adr/0005-chained-plane-boards.md decision 4,
docs/press-deadline-line.md).

Signals: the rotating channel P0..P3 (SDA / SCL each), +3V3 from the core,
GND x 3, PRESS_EN (the press deadline, bused: one line for all units) and
EXP_RSTN (the units' TCA6424A /RESET, bused, open drain from the core,
pulled up by R30 on every unit). No VBUS.

Parts: "IN" (a unit's left edge) is the plug, HCTL PZ254-2-07-W-8.5
(C2894987), body flush with the edge, pins 6 mm out past it; "OUT" (the
core's and a unit's right edge) is the socket, CJT A2541HWR-2x7P (C19100281),
its face 4 mm out past the edge. Mated fully the boards stand 4 mm apart;
4..6 mm gap = 6..4 mm of the pins inside. FD batch 2 (2026-11-26): the plug
was the CJT A2541WR-2x7P (C5136987), out of stock at JLC; the PZ254 has the
same 2.54 mm pitch, 6.00 mm mating pin, 3.00 mm tail and 1.02 mm holes, so
the footprint and the mating height stay (its plastic is 2.5 mm per pin
against the A2541's 2.54, which the body width, not the pins, absorbs).
Both on B with pin 1 at the top
and the even pins in the row nearer the edge, so plug pin n meets socket
pin n and IN and OUT share one pinout (top to bottom, odd / even row):

     1 EXP_RSTN   2 PRESS_EN
     3 P3_SDA     4 P3_SCL
     5 P2_SDA     6 P2_SCL
     7 GND        8 GND
     9 P1_SDA    10 P1_SCL
    11 P0_SDA    12 P0_SCL
    13 +3V3      14 GND

3V3 and P0 at the bottom, by the unit's In2 channel; the static lines at
the top.

Core: one OUT socket J301, Pk = mux channel k (ports UNITk+1_SDA / SCL, as
the Mux sheet names them), EXP_RSTN from the MCU (port), PRESS_EN from the
deadline monostable U301 (74LVC1G123): every rising edge of PRESS_TRIG
(MCU PB12, a GPIO the press task toggles) retriggers it, Q stays high for ~1 s (R301 x C301)
after the last edge; a stuck-high, stuck-low or floating trigger (R302
pull-down) ends in PRESS_EN low. Unit: IN plug J301 (left edge) and OUT
socket J302 (strip, right edge); IN P0 is this unit's segment (ports SDA /
SCL), IN P1..P3 are wired to OUT P0..P2, OUT P3 is not connected; PRESS_EN
and EXP_RSTN pass straight through (ports to the Unit sheet).

Unit, CAN FD generation (docs/adr/0006-plane-link-can-fd.md): beside the
chain the unit carries the plane link, a 2x3 plug J303 (left, by J301) and
a 2x3 socket J304 (right, by J302) of the same CJT A2541 series, CAN_P,
CAN_N, LINK_GND, AUX_12V straight through (pin n = pin n), plus the
right-end split termination (R301 / R302 60.4R, C301 4.7 nF) behind the
2x2 jumper-cap header JP301 (plane_link(); parts and pinout in link.py).

Coordinates are in grid units of 1.27 mm (P(x, y)).
"""
from sch.draw import Block
from sch.blocks import link

G = 1.27
SYM = "Connector_Generic:Conn_02x07_Odd_Even"
PLUG = "Connector_PinHeader_2.54mm:PinHeader_2x07_P2.54mm_Horizontal"
SOCKET = "Connector_PinSocket_2.54mm:PinSocket_2x07_P2.54mm_Horizontal"
PLUG_FIELDS = {"LCSC": "C2894987", "MPN": "HCTL PZ254-2-07-W-8.5"}
SOCKET_FIELDS = {"LCSC": "C19100281", "MPN": "CJT A2541HWR-2x7P"}
IN = {1: "EXP_RSTN", 2: "PRESS_EN", 3: "P3_SDA", 4: "P3_SCL", 5: "P2_SDA", 6: "P2_SCL", 7: "GND",
      8: "GND", 9: "P1_SDA", 10: "P1_SCL", 11: "P0_SDA", 12: "P0_SCL", 13: "+3V3", 14: "GND"}
OUT = IN                              # plug pin n mates socket pin n
STATIC = {"PRESS_EN": "input", "EXP_RSTN": "input"}      # unit side: port shapes


def P(x, y, d=None):
    """grid point; d = the direction a wire leaves it (a power symbol there faces away)"""
    return (x * G, y * G) if d is None else (x * G, y * G, d)


def pair(v):
    """P0_SDA .. P3_SCL (not PRESS_EN)"""
    return len(v) == 6 and v[0] == "P" and v[1].isdigit()


STUB = 10 * G                         # labels clear of the pin-end power symbols


def stub(b, ref, pin, net):
    """wire from the pin straight out; returns the far end for the label / port"""
    s = b.syms[ref]
    (x, y), (dx, dy) = s.pin_xy(pin), s.pin_out(pin)
    end = (x + dx * STUB, y + dy * STUB)
    b.wire(net, [(ref, pin), end])
    return end


def block(kind):
    b = Block("Chain", date="2026-10-29")
    if kind == "core":
        nets = {str(n): ("UNIT%d_%s" % (int(v[1]) + 1, v[3:]) if pair(v) else v) for n, v in OUT.items()}
        b.sym("J301", SYM, "CHAIN OUT", SOCKET, nets, at=P(60, 40), mirror="y",
              fields=SOCKET_FIELDS, desc="chain to unit 1 (right edge socket): Pk = mux channel k", ref_at=(-1.27, -12.7))
        for n, net in nets.items():               # ports on the right-hand stubs face away from the wire
            if net.startswith("UNIT"):
                end = stub(b, "J301", n, net)
                b.port(net, "bidirectional", side="left", pos=end, ang=0 if end[0] > b.syms["J301"].at[0] else None)
            elif net == "EXP_RSTN":
                b.port(net, "input", side="left", pos=stub(b, "J301", n, net), ang=0)
        # rev C12: the units only have 10k each; 1k here holds the bused line against coupled noise (PC7 sinks 3.3 mA)
        b.sym("R304", "Device:R", "1k", "Resistor_SMD:R_0402_1005Metric", {"1": "EXP_RSTN", "2": "+3V3"}, at=P(84, 88), rot=180,
              desc="EXP_RSTN pull-up at the chain connector")
        b.tie("EXP_RSTN", ("R304", "1"), 270)
        deadline(b)
        b.wire("PRESS_EN", [("J301", "2"), P(50, 34), P(50, 28), P(134, 28), P(134, 56), ("U301", "5")])   # over the top
        b.name("PRESS_EN", P(122, 56))
        b.text("CHAIN OUT  J301 2x7 socket, Pk = TCA9548A channel k (unit k + 1), PRESS_EN / EXP_RSTN bused", P(30, 24))
        return b.finish()

    # unit: own segment = IN P0; IN P1..P3 -> OUT P0..P2; OUT P3 open
    def in_net(v):
        if not pair(v): return v
        k = int(v[1])
        return v[3:] if k == 0 else "CH%d_%s" % (k, v[3:])

    def out_net(v):
        if not pair(v): return v
        k = int(v[1])
        return "NC" if k == 3 else "CH%d_%s" % (k + 1, v[3:])

    nin = {str(n): in_net(v) for n, v in IN.items()}
    nout = {str(n): out_net(v) for n, v in OUT.items()}
    b.sym("J301", SYM, "CHAIN IN", PLUG, nin, at=P(40, 40), mirror="y",
          fields=PLUG_FIELDS, desc="chain from the core side (left edge plug): P0 = this unit's segment")
    b.sym("J302", SYM, "CHAIN OUT", SOCKET, nout, at=P(100, 40),
          fields=SOCKET_FIELDS, desc="chain to the next unit (right edge socket): P0..P2 = IN P1..P3, P3 open")
    for n, net in nin.items():
        if net in STATIC:
            b.port(net, STATIC[net], side="left", pos=stub(b, "J301", n, net))
        elif net in ("SDA", "SCL"):
            b.port(net, "bidirectional", side="left", pos=stub(b, "J301", n, net))
        elif net.startswith("CH"):
            b.tie(net, stub(b, "J301", n, net))
    for n, net in nout.items():
        if net.startswith("CH") or net in STATIC:
            b.tie(net, stub(b, "J302", n, net), 180)
    b.text("CHAIN  J301 IN (P0 = own segment), J302 OUT (IN P1..P3 -> OUT P0..P2, P3 open; PRESS_EN, EXP_RSTN through)", P(20, 30))
    plane_link(b)
    return b.finish()


def plane_link(b):
    """unit: the CAN FD plane link straight through (docs/adr/0006-plane-link-can-fd.md decision 3): link plug
    J303 beside the chain plug J301 (left edge), link socket J304 beside the chain socket J302 (right edge),
    pin n = pin n, four nets by name (local to this board: no part but the termination touches them), and the
    right-end split termination on the socket side behind the 2x2 jumper-cap header JP301 (no caps; both caps
    on the last board)."""
    link.connectors(b, "J303", "J304", 40, 72, 92)
    for j in ("J303", "J304"):
        for num in ("3", "5"):
            b.tie(link.PINS[num], (j, num), 180)
        for num in ("4", "6"):
            b.tie(link.PINS[num], (j, num), 0)
    link.termination(b, ("JP301", "R301", "R302", "C301"), 80, 92)
    b.tie("LINK_GND", ("C301", "2"), 0)
    b.text("PLANE LINK  J303 IN plug / J304 OUT socket, 1 CAN_P 2 CAN_N 3/4 LINK_GND 5/6 AUX_12V straight through (ADR 0006)", P(20, 62))
    b.text("TERMINATION  JP301: jumper caps on 1-2 and 3-4 on the last board of the row only", P(70, 86))


def deadline(b):
    """core: PRESS_EN = 74LVC1G123 Q, retriggered by PRESS_TRIG rising edges (B), ~1 s after the last"""
    b.sym("U301", "pp:74LVC1G123", "74LVC1G123", "Package_SO:SSOP-8_2.95x2.8mm_P0.65mm",
          {"1": "GND", "2": "PRESS_TRIG", "3": "PRESS_CLRN", "4": "GND", "5": "PRESS_EN", "6": "CEXT", "7": "RCEXT", "8": "+3V3"},
          at=P(110, 60), fields={"LCSC": "C123302", "MPN": "TI SN74LVC1G123DCTR"}, ref_at=(15.24, 5.08), val_at=(19.05, 7.62),
          desc="press deadline: B rising edge (A low, /CLR high) retriggers, Q high for tw = R301 x C301 ~1 s")
    b.sym("R301", "Device:R", "100k", "Resistor_SMD:R_0402_1005Metric", {"1": "+3V3", "2": "RCEXT"}, at=P(90, 49),
          desc="Rext: tw ~ 1.0 x 100k x 10u = 1 s")
    b.sym("C301", "Device:C", "10u", "Capacitor_SMD:C_0805_2012Metric", {"1": "RCEXT", "2": "CEXT"}, at=P(84, 55),
          fields={"LCSC": "C15850"}, desc="Cext, X5R", ref_at=(-5.08, -1.27), val_at=(-5.08, 1.27))
    b.sym("C302", "Device:C", "100n", "Capacitor_SMD:C_0402_1005Metric", {"1": "+3V3", "2": "GND"}, at=P(124, 45),
          desc="U301 VCC")
    b.sym("R303", "Device:R", "10k", "Resistor_SMD:R_0402_1005Metric", {"1": "+3V3", "2": "PRESS_CLRN"}, at=P(96, 73),
          desc="/CLR pull-up (spare: an MCU pin could clear the press at once)", ref_at=(-5.08, -1.27), val_at=(-5.08, 1.27))
    b.sym("R302", "Device:R", "100k", "Resistor_SMD:R_0402_1005Metric", {"1": "PRESS_TRIG", "2": "GND"}, at=P(82, 69),
          desc="trigger pull-down: an MCU in reset (pin floating) gives no edges")
    b.wire("+3V3", [P(110, 42, (0, 1)), ("U301", "8")])                       # C302 at the VCC pin
    b.wire("+3V3", [P(110, 42), ("C302", "1")], sym=False)
    b.wire("RCEXT", [("C301", "1"), ("R301", "2"), P(90, 56), ("U301", "7")])
    b.name("RCEXT", P(92, 56))
    b.wire("CEXT", [("C301", "2"), ("U301", "6")])
    b.name("CEXT", P(86, 58))
    b.wire("PRESS_CLRN", [("R303", "2"), P(110, 76), ("U301", "3")])
    b.name("PRESS_CLRN", P(98, 76))
    b.wire("PRESS_TRIG", [("R302", "1"), P(82, 64), P(76, 64)])
    b.wire("PRESS_TRIG", [P(82, 64), ("U301", "2")])
    b.port("PRESS_TRIG", "input", side="left", pos=P(76, 64))
