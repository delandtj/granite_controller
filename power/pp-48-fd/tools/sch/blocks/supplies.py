"""Supplies sheet: the plane's 3V3 (LM5164 buck) from VIN, ahead of the tile hot-swap.

The LM5164 drawing is power/pp-48-2s bucks.py's (datasheet layout, type 3
ripple injection), fed from VIN (the bus at the input connector, ahead of
the tile hot-swap) so the core stays up and reports when the hot-swap
trips (ADR 0003). Load: ~20 mA per column (INA238, TCA9535, ADC,
photoMOS / opto LEDs, pull-ups) plus the MCU, ~0.2 A at N = 8.
Isolated 12 V aux for the controller (ADR 0003 decision 14): U2 LM5018
(300 mA; the LM5017MR symbol, same pins) Fly-Buck from VIN (LM5018
datasheet 8.2.2, K = 9e-11): 1:1 coupled inductor L2 Coilcraft
LPD5030V-333 (33 uH, 1000 V winding to winding; L1 = 1-2 dot 1 primary,
L2 = 4-3 dot 4 secondary, one winding per side of the part), primary
VOUT1 12.7 V (R14 / R17), ~800 kHz (R12 169k from VIN: ripple 0.43 A
at 75 V, peak ~0.32 A under the 0.39 A minimum current limit and the
0.49 A Isat), type 3 ripple (R13 / C14 / C15, required for a Fly-Buck),
UVLO on 30.3 V / 2 V hysteresis (R10 / R11), D2 VOUT1 -> VCC. Secondary:
D6 100 V Schottky, ISO_12V ~12.0 V at up to 100 mA (~1.2 W), C30 / C31,
D7 13 V TVS and the LED (~2 mA) as the preload. ISO_12V / LINK_GND are
the plane link's domain (docs/adr/0006-plane-link-can-fd.md): ISO_12V
feeds the link's LINK_5V regulator and, through the OR diode D10, the
row's AUX_12V (Link sheet); never tied to GND: functional isolation,
>= 1 mm gap on every layer around the island. (Was ISO_12V / LINK_GND
to the PH 2p J4, gone with ADR 0006.)
"""
from sch.draw import Block, R0402, R0603, R0805, C0402, C0603, C0805, C1206, C1210, LED0603

G = 1.27

def lm5164(b, gx, gy, u, vout, nets, rron, l, rfb1, cout, ca, rsuffix, cbase, lcsc_l=""):
    """one LM5164 buck, symbol origin at (gx, gy) in 1.27 mm grid units;
    returns P() and the x (grid units) where the output rail ends"""
    def P(x, y): return ((gx + x) * G, (gy + y) * G)
    r, c = rsuffix, cbase
    rr = lambda k: "R%d" % (r + k)
    cc = lambda k: "C%d" % (c + k)
    lref = "L%d" % (1 if u == "U1" else 2)
    vo, sw, fb, inj, en, bst = nets["vout"], nets["sw"], nets["fb"], nets["inj"], nets["en"], nets["bst"]

    # FD batch 2 (2026-11-26): LM5164DDAT (C2071198), the small-reel order code of the same die
    # and HSOP-8 package; was LM5164DDAR (C477928), out of stock at JLC. Symbol unchanged.
    b.sym(u, "Regulator_Switching:LM5164DDA", "LM5164DDAT", "Package_SO:HSOP-8-1EP_3.9x4.9mm_P1.27mm_EP2.41x3.1mm",
          {"1": "GND", "2": "VIN", "3": nets["en"], "4": nets["ron"], "5": nets["fb"], "6": "NC", "7": nets["bst"], "8": nets["sw"], "9": "GND"},
          at=P(0, 0), fields={"LCSC": "C2071198"}, desc="100 V 1 A COT buck, %s" % vout, ref_at=(0, -13.97))

    # ---------------------------------------------------------- input side (left)
    yr = -22                                       # VBUS rail above the chip
    xen, xcb, xv, xch, xron = -30, -24, -12, -8, -16
    b.sym(rr(0), "Device:R", "1M", R0805, {"1": "VIN", "2": nets["en"]}, at=P(xen, -7), desc="EN/UVLO top (VIN, ahead of the tile hot-swap)")
    b.sym(rr(1), "Device:R", "52.3k", R0402, {"1": nets["en"], "2": "GND"}, at=P(xen, 3), desc="on at 30 V, off at 28 V")
    b.sym(rr(2), "Device:R", rron, R0402, {"1": nets["ron"], "2": "GND"}, at=P(xron, 7), desc="FSW = VOUT x 2500 / RRON")
    b.sym(cc(3), "Device:C", "2.2u 100V", C1210, {"1": "VIN", "2": "GND"}, at=P(xcb, -16),
          fields={"LCSC": "C338133"}, desc="input, at the VIN pin")
    b.sym(cc(4), "Device:C", "100n 100V", C0603, {"1": "VIN", "2": "GND"}, at=P(xch, -16), desc="input HF")
    b.wire("VIN", [P(xen + 3, yr), P(xen, yr), (rr(0), "1"), P(xen, yr), P(xcb, yr), (cc(3), "1"), P(xcb, yr),
                    P(xv, yr), (u, "2"), P(xv, yr), P(xch, yr), (cc(4), "1")])
    b.wire(en, [(rr(0), "2"), (u, "3")])
    b.wire(en, [(rr(0), "2"), (rr(1), "1")])
    b.wire(nets["ron"], [(u, "4"), (rr(2), "1")])

    # ---------------------------------------------------------- switch node (right)
    xbst, xra, xl = 15, 17, 22
    b.sym(cc(0), "Device:C", "2.2n 50V", C0402, {"1": nets["bst"], "2": nets["sw"]}, at=P(xbst, -8), desc="bootstrap")
    b.sym(lref, "Device:L", l, "Inductor_SMD:L_Bourns_SRR1260", {"1": nets["sw"], "2": nets["vout"]}, at=P(xl, -2), rot=90,
          fields={"LCSC": lcsc_l, "MPN": "Bourns SRR1260-330M" if l == "33u" else "Sumida CDRH127/LDNP-680MC"},
          desc="shielded, Isat >= 1.5 A, Bourns SRR1260 land pattern")
    b.wire(bst, [(u, "7"), P(12, -6), P(12, -13), P(xbst, -13), (cc(0), "1")])
    b.wire(sw, [(u, "8"), P(xbst, -2), (lref, "1")])
    b.wire(sw, [P(xbst, -2), (cc(0), "2")])

    # ---------------------------------------------------------- ripple injection and feedback
    # type 3 as the datasheet draws it (SNVSAU4D Figure 7-1): RA and CA in series across
    # the inductor (SW -> INJ -> VOUT), CB from the INJ node down to FB
    xinj, xca, xd = 29, 33, 40
    b.sym(rr(5), "Device:R", "453k", R0402, {"1": nets["sw"], "2": nets["inj"]}, at=P(21, 4), rot=90,
          desc="ripple injection RA (type 3)")
    b.sym(cc(1), "Device:C", ca, C0402, {"1": nets["inj"], "2": nets["vout"]}, at=P(xca, 4), rot=90,
          desc="ripple injection CA")
    b.sym(cc(2), "Device:C", "100n", C0402, {"1": nets["inj"], "2": nets["fb"]}, at=P(xinj, 11),
          desc="ripple injection CB (DC block)")
    b.sym(rr(3), "Device:R", rfb1, R0402, {"1": nets["vout"], "2": nets["fb"]}, at=P(xd, 9), desc="feedback top")
    b.sym(rr(4), "Device:R", "49.9k", R0402, {"1": nets["fb"], "2": "GND"}, at=P(xd, 20), desc="feedback bottom, VFB 1.2 V")
    b.wire(sw, [P(xra, -2), (rr(5), "1")])
    b.wire(inj, [(rr(5), "2"), P(xinj, 4), (cc(2), "1")])
    b.wire(inj, [P(xinj, 4), (cc(1), "1")])
    yfb = 15
    b.wire(fb, [(u, "5"), P(12, yfb), P(xd, yfb), (rr(3), "2")])
    b.wire(fb, [P(xinj, yfb), (cc(2), "2")])
    b.wire(fb, [P(xd, yfb), (rr(4), "1")])

    # ---------------------------------------------------------- output
    xo1, xo2 = 52, 65
    b.sym(cc(5), "Device:C", cout, C1210, {"1": nets["vout"], "2": "GND"}, at=P(xo1, 4), desc="output X7R")
    b.sym(cc(6), "Device:C", cout, C1210, {"1": nets["vout"], "2": "GND"}, at=P(xo2, 4), desc="output X7R")
    rail = [P(29, -2), (lref, "2"), P(29, -2), P(37, -2), P(37, 4), (cc(1), "2"), P(37, 4), P(37, -2)]   # CA to VOUT
    for x, e in ((xd, (rr(3), "1")), (xo1, (cc(5), "1")), (xo2, (cc(6), "1"))):
        rail += [P(x, -2), e, P(x, -2)]
    return P, rail

def flybuck(b, gx, gy):
    """the isolated 12 V aux, LM5018 U2 at (gx, gy) in 1.27 mm grid units"""
    def P(x, y): return ((gx + x) * G, (gy + y) * G)
    b.sym("U2", "Regulator_Switching:LM5017MR", "LM5018MRX/NOPB",
          "pp48:SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.95x4.9mm_Mask2.71x3.4mm_ThermalVias",
          {"1": "GND", "2": "VIN", "3": "UVLO2", "4": "RON2", "5": "FB2", "6": "VCC2", "7": "BST2", "8": "SW2", "9": "GND"},
          at=P(0, 0), fields={"LCSC": "C471040"}, desc="100 V 300 mA COT synchronous buck (LM5017 pinout), Fly-Buck primary 12.7 V",
          ref_at=(0, -11.43))

    # ---------------------------------------------------------- input side (left)
    yr = -22
    b.sym("R10", "Device:R", "100k", R0805, {"1": "VIN", "2": "UVLO2"}, at=P(-36, -7), desc="UVLO top, 20 uA x 100k = 2 V hysteresis")
    b.sym("R11", "Device:R", "4.22k", R0402, {"1": "UVLO2", "2": "GND"}, at=P(-36, 3), desc="on at 30.3 V, off at 28.3 V")
    b.sym("R12", "Device:R", "169k", R0805, {"1": "VIN", "2": "RON2"}, at=P(-18, -12), desc="RON from VIN: fsw = VOUT1 / (9e-11 x RON) ~ 800 kHz, on-time 200 ns at 75 V")
    b.sym("C11", "Device:C", "2.2u 100V", C1210, {"1": "VIN", "2": "GND"}, at=P(-30, -16),
          fields={"LCSC": "C338133"}, desc="input, at the VIN pin")
    b.sym("C12", "Device:C", "100n 100V", C0603, {"1": "VIN", "2": "GND"}, at=P(-5, -16), desc="input HF")
    b.wire("VIN", [P(-39, yr), P(-36, yr), ("R10", "1"), P(-36, yr), P(-30, yr), ("C11", "1"), P(-30, yr), P(-18, yr),
                   ("R12", "1"), P(-18, yr), P(-12, yr), ("U2", "2"), P(-12, yr), P(-5, yr), ("C12", "1")])
    b.wire("UVLO2", [("R10", "2"), P(-36, -2), P(-26, -2), P(-26, 2), ("U2", "3")])
    b.wire("UVLO2", [P(-36, -2), ("R11", "1")])
    b.wire("RON2", [("R12", "2"), ("U2", "4")])
    b.sym("JP2", "Jumper:SolderJumper_2_Open", "U2 OFF", "Jumper:SolderJumper-2_P1.3mm_Open_Pad1.0x1.5mm",
          {"1": "UVLO2", "2": "GND"}, at=P(-46, 3), rot=270, bom=False, desc="solder: Fly-Buck off, 12 V from J4")
    b.wire("UVLO2", [P(-36, -2), P(-46, -2), ("JP2", "1")])
    b.wire("GND", [P(-1, 14), P(-1, 12), P(-2, 12), ("U2", "1"), P(-2, 12), P(0, 12), ("U2", "9")])

    # ---------------------------------------------------------- switch node, coupled inductor
    b.sym("C13", "Device:C", "10n 50V", C0402, {"1": "BSTR2", "2": "SW2"}, at=P(14, -8), desc="bootstrap")
    b.sym("L2", "Device:L_Coupled_1243", "33u", "pp48:L_Coilcraft_LPD5030V",
          {"1": "SW2", "2": "VOUT1", "4": "LINK_GND", "3": "SEC2"}, at=P(42, -8), mirror="x", ref_at=(0, -6.35),
          fields={"LCSC": "C5441621", "MPN": "Coilcraft LPD5030V-333MRC"},
          desc="Fly-Buck coupled inductor 1:1, 33 uH, Isat 0.49 A (10 %), 1000 V winding to winding; L1 1-2 primary, L2 4-3 secondary (dots 1, 4)")
    # core rev C12 (2026-12-27, bench: the switch-node edges reset the units' expanders): R27 slows the high-side
    # turn-on, R28 / C38 is the place for an RC snubber (not fitted), C36 / C37 below close the common-mode loop
    b.sym("R27", "Device:R", "10R", R0603, {"1": "BSTR2", "2": "BST2"}, at=P(11, -12), fields={"LCSC": "C22859"},
          desc="boot resistor: softer SW2 rising edge", ref_at=(-6.35, -1.27), val_at=(-6.35, 1.27))
    b.wire("BST2", [("U2", "7"), P(11, -4), ("R27", "2")])
    b.wire("BSTR2", [("R27", "1"), P(11, -17), P(14, -17), ("C13", "1")])
    b.name("BST2", at=P(11, -4), ang=90)
    b.name("BSTR2", at=P(12, -17))
    b.sym("R28", "Device:R", "22R", R0805, {"1": "SNB2", "2": "SW2"}, at=P(23, -7), dnp=True, desc="snubber on SW2, not fitted")
    b.sym("C38", "Device:C", "100p 100V", C0805, {"1": "GND", "2": "SNB2"}, at=P(23, -17), dnp=True,
          desc="snubber on SW2, not fitted: C x VIN^2 x fsw = 0.17 W in R28 at 48 V")
    b.wire("SW2", [P(23, -2), ("R28", "2")])
    b.wire("SNB2", [("R28", "1"), ("C38", "2")])
    b.wire("GND", [P(36, -20), P(36, -22), P(23, -22), ("C38", "1")])
    b.name("SNB2", at=P(23, -12))
    b.wire("SW2", [("U2", "8"), P(14, -2), P(36, -2), P(36, -6), ("L2", "1")])
    b.wire("SW2", [P(14, -2), ("C13", "2")])
    b.wire("LINK_GND", [P(34, -10), ("L2", "4")])
    b.name("SW2", at=P(18, -2))

    # ---------------------------------------------------------- type 3 ripple, feedback, VCC
    b.sym("R13", "Device:R", "200k", R0805, {"1": "SW2", "2": "INJ2"}, at=P(26, 4), rot=90, desc="ripple Rr (type 3)")
    b.sym("C14", "Device:C", "1n", C0402, {"1": "INJ2", "2": "VOUT1"}, at=P(44, 4), rot=90, desc="ripple Cr")
    b.sym("C15", "Device:C", "100n", C0402, {"1": "INJ2", "2": "FB2"}, at=P(40, 11), desc="ripple Cac (DC block)")
    b.sym("R14", "Device:R", "18.7k", R0402, {"1": "VOUT1", "2": "FB2"}, at=P(54, 9), desc="feedback top")
    b.sym("R17", "Device:R", "2k", R0402, {"1": "FB2", "2": "GND"}, at=P(54, 20), desc="feedback bottom: VOUT1 = 1.225 V x 10.35 = 12.7 V")
    b.sym("C16", "Device:C", "1u 25V", C0603, {"1": "VCC2", "2": "GND"}, at=P(10, 10), desc="VCC", ref_at=(-5.08, -1.27), val_at=(-6.35, 1.27))
    b.sym("D2", "Device:D", "1N4148W", "Diode_SMD:D_SOD-123", {"1": "VCC2", "2": "VOUT1"}, at=P(13, 22), rot=270,
          fields={"LCSC": "C917030"}, desc="VCC from VOUT1 (12.7 V > 8.55 V + VF): bias off the VIN regulator")
    b.wire("SW2", [P(22, -2), P(22, 4), ("R13", "1")])
    b.wire("INJ2", [("R13", "2"), P(40, 4), ("C15", "1")])
    b.wire("INJ2", [P(40, 4), ("C14", "1")])
    b.name("INJ2", at=P(36, 4))
    b.wire("FB2", [("U2", "5"), P(16, 2), P(16, 15), P(54, 15), ("R14", "2")])
    b.wire("FB2", [P(40, 15), ("C15", "2")])
    b.wire("FB2", [P(54, 15), ("R17", "1")])
    b.wire("VCC2", [("U2", "6"), P(13, 6), ("D2", "1")])
    b.wire("VCC2", [P(10, 6), ("C16", "1")])

    # ---------------------------------------------------------- primary output VOUT1
    b.sym("C29", "Device:C", "4.7u 25V", C0805, {"1": "VOUT1", "2": "GND"}, at=P(62, 2), desc="primary output COUT1")
    b.wire("VOUT1", [("L2", "2"), P(48, -6), P(48, 4), ("C14", "2"), P(48, 4), P(48, -6), P(54, -6), ("R14", "1"),
                     P(54, -6), P(62, -6), ("C29", "1"), P(62, -6), P(74, -6), P(74, 29), P(13, 29), ("D2", "2")])

    # ---------------------------------------------------------- secondary: the link domain (LINK_GND island)
    b.sym("D6", "Device:D_Schottky", "SS110", "Diode_SMD:D_SMA", {"1": "ISO_12V", "2": "SEC2"}, at=P(53, -22), rot=180,
          fields={"LCSC": "C2482"}, desc="secondary rectifier 100 V 1 A (VR = VIN, 1:1)")
    b.sym("C30", "Device:C", "10u 25V", C0805, {"1": "ISO_12V", "2": "LINK_GND"}, at=P(62, -19), desc="secondary output COUT2")
    b.sym("C31", "Device:C", "10u 25V", C0805, {"1": "ISO_12V", "2": "LINK_GND"}, at=P(76, -19), desc="secondary output COUT2")
    b.sym("D7", "Device:D_Zener", "SMF13A", "Diode_SMD:D_SOD-123F", {"1": "ISO_12V", "2": "LINK_GND"}, at=P(86, -19), rot=270,
          fields={"LCSC": "C353315"}, desc="13 V TVS: caps VOUT2 when the controller is unplugged (the Fly-Buck secondary rises unloaded)")
    b.sym("R9", "Device:R", "4.7k", R0603, {"1": "ISO_12V", "2": "LED12_A"}, at=P(96, -19), desc="12V LED, also the ~2 mA preload")
    b.sym("D5", "Device:LED", "GREEN 12V", LED0603, {"1": "LINK_GND", "2": "LED12_A"}, at=P(96, -10), rot=90,
          fields={"LCSC": "C12624"})
    b.wire("SEC2", [("L2", "3"), P(48, -10), P(48, -22), ("D6", "2")])
    b.name("SEC2", at=P(48, -14), ang=90)
    b.wire("ISO_12V", [P(59, -25), P(59, -22), ("D6", "1"), P(59, -22), P(62, -22), ("C30", "1"), P(62, -22), P(76, -22),
                        ("C31", "1"), P(76, -22), P(86, -22), ("D7", "1"), P(86, -22), P(96, -22), ("R9", "1")])
    b.wire("LINK_GND", [P(58, -13), P(58, -15), P(62, -15), ("C30", "2"), P(62, -15), P(76, -15), ("C31", "2"), P(76, -15),
                        P(86, -15), ("D7", "2")])
    b.wire("LED12_A", [("R9", "2"), ("D5", "2")])
    b.wire("LINK_GND", [P(96, -4), ("D5", "1")])
    b.name("LED12_A", at=P(96, -14))
    # ---------------------------------------------------------- GND to LINK_GND, external 12 V
    b.sym("C36", "Device:C", "10n 1kV", C1206, {"1": "LINK_GND", "2": "GND"}, at=P(112, -19), fields={"LCSC": "C107192"},
          desc="common-mode return of L2's winding capacitance, across the gap beside L2")
    b.sym("C37", "Device:C", "10n 1kV", C1206, {"1": "LINK_GND", "2": "GND"}, at=P(126, -19), fields={"LCSC": "C107192"},
          dnp=True, desc="second C36 on L2's other side, not fitted")
    b.sym("J4", "Connector_Generic:Conn_01x02", "12V EXT", "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical",
          {"1": "ISO_12V", "2": "LINK_GND"}, at=P(114, 2), dnp=True, desc="external 12 V (12.5 V max: D7) with JP2 closed, not fitted")
    b.text("ISOLATED 12 V AUX  U2 LM5018 Fly-Buck from VIN, L2 1:1, secondary on the LINK_GND island", P(-40, -30))


def block(N=2):
    b = Block("Supplies")
    b.power("VIN", "power:VBUS", value="VIN")
    G1 = (45, 44)

    # 3V3 buck U1: LM5164, 200 kHz, type 3 ripple injection
    P, rail = lm5164(b, *G1, "U1", "3.3 V", dict(en="EN1", ron="RON1", fb="FB1", bst="BST1", sw="SW1", inj="INJ1", vout="+3V3"),
                     "41.2k", "33u", "86.6k", "22u 10V", "1.5n", 3, 4, lcsc_l="C840528")
    b.sym("R18", "Device:R", "1k", R0402, {"1": "+3V3", "2": "LED33_A"}, at=P(77, 3), desc="3V3 LED")
    b.sym("D3", "Device:LED", "GREEN 3V3", LED0603, {"1": "GND", "2": "LED33_A"}, at=P(77, 12), rot=90, fields={"LCSC": "C12624"})
    b.wire("+3V3", rail + [P(77, -2), ("R18", "1")])
    b.wire("LED33_A", [("R18", "2"), ("D3", "2")])
    b.wire("GND", [P(77, 17), ("D3", "1")])          # GND below the LED arrows
    b.name("LED33_A", at=P(77, 8))
    b.text("3V3 BUCK  U1 LM5164, 200 kHz, from VIN", P(-34, -30))

    # isolated 12 V aux U2: LM5018 Fly-Buck (see the docstring)
    b.power("ISO_12V", "power:+12V", value="ISO_12V")
    b.power("LINK_GND", "power:GND", value="LINK_GND")
    flybuck(b, 62, 112)
    return b.finish()
