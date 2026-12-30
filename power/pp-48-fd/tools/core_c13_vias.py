#!/usr/bin/env python3
"""GND vias in U3's belly pad, between its paste windows, where the back is free. Usage: core_c13_vias.py <in> <out>"""
import sys

import pcbnew

b = pcbnew.LoadBoard(sys.argv[1])
c = b.FindFootprintByReference('U3').GetPosition()
mm, um = pcbnew.ToMM, pcbnew.FromMM
others = [t for t in b.Tracks() if t.GetNetname() != 'GND' and (t.GetClass() == 'PCB_VIA' or t.GetLayer() == pcbnew.B_Cu)]
pads = [p for f in b.GetFootprints() for p in f.Pads() if p.IsOnLayer(pcbnew.B_Cu) and p.GetNetname() != 'GND']
n = 0
for i in (-1, 0, 1):
    for j in (-1, 0, 1):
        v = pcbnew.PCB_VIA(b)
        v.SetPosition(pcbnew.VECTOR2I(c.x + um(1.4 * i), c.y + um(1.4 * j)))
        v.SetWidth(um(0.5)); v.SetDrill(um(0.2)); v.SetNet(b.FindNet('GND'))
        sh = v.GetEffectiveShape(pcbnew.B_Cu)
        if any(sh.Collide(o.GetEffectiveShape(pcbnew.B_Cu), um(0.16)) for o in others + pads):
            continue
        b.Add(v); n += 1
print('belly pad vias:', n)
if n < 4:
    raise SystemExit('too few belly pad vias')
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
b.Save(sys.argv[2])
