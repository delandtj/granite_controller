#!/usr/bin/env python3
"""The G0B1 build of core C13: same copper, other mask, paste and parts. Usage: core_g0b1.py <in> <out>

U3 becomes the STM32G0B1CEU6 (UFQFPN-48) with the _UFQFPN footprint; the MCP2518FD U5 and its parts are not fitted
(ADR 0006 decision 6). R33 / R34 stay, they hold nCS and nINT. For the fab outputs only: the project's own board is
the G070 build.
"""
import os
import sys

import pcbnew

LIB = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'pp48.pretty')
NAME = 'LQFP_UFQFPN-48_7x7mm_P0.5mm_UFQFPN'
b = pcbnew.LoadBoard(sys.argv[1])
old = b.FindFootprintByReference('U3')
new = pcbnew.FootprintLoad(LIB, NAME)
new.SetFPID(pcbnew.LIB_ID('pp48', NAME))
new.SetReference('U3'); new.SetValue('STM32G0B1CEU6')
b.Add(new)
new.SetPosition(old.GetPosition()); new.SetOrientation(old.GetOrientation()); new.SetPath(old.GetPath())
new.Reference().SetPosition(old.Reference().GetPosition()); new.Value().SetVisible(False)
new.SetField('LCSC', 'C2829190'); new.GetField('LCSC').SetVisible(False)
nets = {p.GetNumber(): p.GetNet() for p in old.Pads() if p.GetNumber()}
cu = lambda f: sorted((p.GetNumber(), p.GetPosition().x, p.GetPosition().y, p.GetSize().x, p.GetSize().y) for p in f.Pads() if p.GetNumber())
if cu(old) != cu(new):
    raise SystemExit('the two U3 footprints differ in copper')
for p in new.Pads():
    if p.GetNumber():
        p.SetNet(nets[p.GetNumber()])
b.Delete(old)
for r in ('U5', 'Y2', 'C33', 'C34', 'C35', 'R35', 'R36'):
    b.FindFootprintByReference(r).SetDNP(True)
pcbnew.ZONE_FILLER(b).Fill(b.Zones())
b.Save(sys.argv[2])
