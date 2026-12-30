#!/usr/bin/env python3
"""Rev C board from the routed rev B board: only the changed parts and nets.

usage: tools/from_b.py <net.xml> <in.kicad_pcb> <out.kicad_pcb>

Rev B's power stage, its hand copper and its pours stay as they are. This
adds the LED parts, moves the symbol links, values and pad nets to the rev C
netlist, and strips the copper of the nets that change (STRIP). krt-reroute
routes /OV_KILL and /VAUX, see tools/build.sh.
"""
import sys
import xml.etree.ElementTree as ET
import pcbnew

NET, SRC, DST = sys.argv[1:4]
FPDIR = "/usr/share/kicad/footprints/"
mm = pcbnew.FromMM
# ref: (x, y, rotation, back side)
# The strip between L1 and the polymers, west of the OV_KILL / PGOOD tracks: those
# two already cut F there, so it carries next to no VOUT current.
NEW = {
    "D5": (136.6, 112.4, 0, False), "D6": (136.6, 114.0, 0, False), "R22": (139.06, 120.85, 90, False),
    "R23": (136.9, 121.42, 0, False), "Q4": (137.5, 118.2, 0, False),
    "R24": (136.3, 115.7, 0, False), "R25": (138.25, 115.7, 0, False),
}
W = 0.2
TRACKS = [      # F.Cu, by hand: GRN outside, AMB inside, both right of the VIN via at (138.3, 115.05)
    ("/GRN", [(139.06, 120.34), (139.85, 119.55), (139.85, 112.95), (139.5, 112.6), (137.59, 112.6), (137.39, 112.4)]),
    ("/AMB", [(137.81, 121.42), (137.65, 121.26), (137.65, 119.0), (138.44, 118.2)]),
    ("/AMB", [(138.44, 118.2), (139.0, 118.2), (139.4, 117.8), (139.4, 114.3), (139.1, 114.0), (137.39, 114.0)]),
    ("/LEDB", [(136.81, 115.7), (137.74, 115.7)]),
    ("/LEDB", [(136.81, 115.7), (136.56, 115.95), (136.56, 117.25)]),
    ("/VOUT", [(135.79, 115.7), (135.36, 116.13), (135.36, 116.75)]),
    ("GND", [(138.76, 115.7), (138.76, 116.0), (138.16, 116.6), (137.4, 116.6)]),
    ("GND", [(136.56, 119.15), (136.45, 119.15), (136.0, 119.6)]),
    ("GND", [(135.81, 112.4), (135.81, 114.0)]),
    ("GND", [(135.81, 113.2), (136.65, 113.2)]),
    ("/VIN", [(135.99, 121.42), (135.08, 121.42), (134.8, 121.7)]),
]
B_TRACKS = [("/VAUX", [(136.66, 112.44), (136.15, 112.95), (136.15, 113.16), (135.71, 113.6), (135.71, 114.29)])]    # U2 INA held high
VIAS = [("/VOUT", 135.36, 116.75), ("GND", 136.65, 113.2)]
STRIP = {"/OV_KILL", "/OV_REF", "/PG_REF", "/VAUX"}
SILK = [("ON", 138.45, 113.3), ("OFF", 138.2, 114.85), ("PM-19V-250W-C", 120.0, 101.3)]        # green, amber, board

b = pcbnew.LoadBoard(SRC)
root = ET.parse(NET).getroot()
comps = {c.get("ref"): c for c in root.iter("comp")}
nets = {(n.get("ref"), n.get("pin")): x.get("name") for x in root.iter("net") for n in x.iter("node")}

for t in list(b.GetTracks()):
    if t.GetNetname() in STRIP:
        if t.GetParentGroup():
            sys.exit("%s copper in group %s" % (t.GetNetname(), t.GetParentGroup().GetName()))
        b.Delete(t)

# GND hops on F between three vias that all reach In2 anyway: the LED parts need the spot
for t in list(b.GetTracks()):
    if t.GetNetname() == "GND" and t.Type() != pcbnew.PCB_VIA_T and t.GetLayer() == pcbnew.F_Cu:
        if all(mm(135.4) <= p.x <= mm(139.9) and mm(116.5) <= p.y <= mm(121.1) for p in (t.GetStart(), t.GetEnd())):
            b.Delete(t)

for ref, (x, y, rot, back) in NEW.items():
    lib, name = comps[ref].findtext("footprint").split(":")
    f = pcbnew.FootprintLoad(FPDIR + lib + ".pretty", name)
    f.SetFPID(pcbnew.LIB_ID(lib, name))
    f.SetReference(ref)
    b.Add(f)
    f.SetPosition(pcbnew.VECTOR2I(mm(x), mm(y)))
    if back:
        f.Flip(f.GetPosition(), pcbnew.FLIP_DIRECTION_LEFT_RIGHT)
    f.SetOrientationDegrees(rot)
    f.Reference().SetVisible(False)
    f.Value().SetVisible(False)

have = {f.GetReference(): f for f in b.GetFootprints()}
if set(have) != set(comps):
    sys.exit("board and netlist differ: %s" % sorted(set(have) ^ set(comps)))
for ref, f in have.items():
    c = comps[ref]
    f.SetValue(c.findtext("value"))
    sheet = c.find("sheetpath").get("tstamps")
    f.SetPath(pcbnew.KIID_PATH(sheet + c.findtext("tstamps").split()[0]))
    f.SetSheetname(c.find("sheetpath").get("names"))
    f.SetSheetfile("pm-19v-250w-c.kicad_sch")
    for fld in c.iter("field"):
        if fld.get("name") in ("LCSC", "Description", "Datasheet"):
            f.SetField(fld.get("name"), fld.text or "")
            f.GetField(fld.get("name")).SetVisible(False)
    for pad in f.Pads():
        want = nets.get((ref, pad.GetNumber()))
        if want is None:
            continue
        ni = b.FindNet(want)
        if ni is None:
            ni = pcbnew.NETINFO_ITEM(b, want)
            b.Add(ni)
        pad.SetNet(ni)

grp = pcbnew.PCB_GROUP(b)
grp.SetName("led")
b.Add(grp)
V = lambda p: pcbnew.VECTOR2I(mm(p[0]), mm(p[1]))
for layer, net, pts in [(pcbnew.F_Cu, *x) for x in TRACKS] + [(pcbnew.B_Cu, *x) for x in B_TRACKS]:
    for p, q in zip(pts, pts[1:]):
        t = pcbnew.PCB_TRACK(b)
        t.SetStart(V(p)); t.SetEnd(V(q)); t.SetWidth(mm(W)); t.SetLayer(layer); t.SetNet(b.FindNet(net))
        b.Add(t); grp.AddItem(t)
for net, x, y in VIAS:
    v = pcbnew.PCB_VIA(b)
    v.SetPosition(V((x, y))); v.SetWidth(mm(0.5)); v.SetDrill(mm(0.2)); v.SetNet(b.FindNet(net))
    b.Add(v); grp.AddItem(v)

for txt, x, y in SILK:
    t = pcbnew.PCB_TEXT(b)
    t.SetText(txt)
    t.SetLayer(pcbnew.F_SilkS)
    t.SetTextSize(pcbnew.VECTOR2I(mm(0.6), mm(0.8)))
    t.SetTextThickness(mm(0.15))
    t.SetHorizJustify(pcbnew.GR_TEXT_H_ALIGN_LEFT)
    t.SetPosition(pcbnew.VECTOR2I(mm(x), mm(y)))
    b.Add(t)
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
b.Save(DST)
print("wrote", DST, len(have), "footprints")
