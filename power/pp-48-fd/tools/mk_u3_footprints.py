#!/usr/bin/env python3
"""Write the two U3 footprints of core C13 into pp48.pretty. Usage: mk_u3_footprints.py

One copper pattern for LQFP-48 (7 x 7 body, STM32G070CBT6) and UFQFPN-48 (7 x 7, STM32G0B1CEU6): same pin numbers,
same 0.5 mm pitch. The perimeter pads run from the QFN's inner end (3.10 mm, ST land pattern) to the LQFP's outer
end (4.90 mm, KiCad's LQFP-48). The belly pad is GND and numbered 7 like the GND pin beside it, so the schematic
symbol keeps its 48 pins. The two files differ in mask and paste only:
  _LQFP:   paste under the leads only, belly pad covered by mask (an LQFP must not sit on solder)
  _UFQFPN: short paste at the inner end, belly pad open with 16 paste windows (about 54 %)
"""
import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = '/usr/share/kicad/footprints/Package_QFP.pretty/LQFP-48_7x7mm_P0.5mm.kicad_mod'
OUT = os.path.join(HERE, '..', 'pp48.pretty')
IN, END, W, EP = 3.10, 4.90, 0.30, 5.60
PASTE = {'LQFP': (3.42, 4.90, 0.30), 'UFQFPN': (3.10, 3.75, 0.28)}


def balanced(s, i):
    d = 0
    for j in range(i, len(s)):
        d += (s[j] == '(') - (s[j] == ')')
        if d == 0:
            return j + 1


def rect(num, x, y, w, h, layers, extra='', shape='roundrect'):
    rr = '(roundrect_rratio 0.25) ' if shape == 'roundrect' else ''
    return '\t(pad "%s" smd %s (at %.4g %.4g) (size %.4g %.4g) (layers %s) %s%s)\n' % (
        num, shape, x, y, w, h, ' '.join('"%s"' % l for l in layers), rr, extra)


def side(n, a, b):
    """centre and size of a strip from radius a to b at pin n"""
    k, i = divmod(n - 1, 12)
    t, r, l = -2.75 + 0.5 * i, (a + b) / 2, b - a
    return [(-r, t, l, None), (t, r, None, l), (r, -t, l, None), (-t, -r, None, l)][k]


src = open(SRC).read()
while True:
    m = re.search(r'\n\t\(pad "', src)
    if not m:
        break
    src = src[:m.start()] + src[balanced(src, m.start() + 2):]
for kind in PASTE:
    name = 'LQFP_UFQFPN-48_7x7mm_P0.5mm_' + kind
    a, b, w = PASTE[kind]
    pads = ''
    for n in range(1, 49):
        x, y, sx, sy = side(n, IN, END)
        pads += rect(n, x, y, sx or W, sy or W, ('F.Cu', 'F.Mask'))
        x, y, sx, sy = side(n, a, b)
        pads += rect('', x, y, sx or w, sy or w, ('F.Paste',))
    pads += rect(7, 0, 0, EP, EP, ('F.Cu',) if kind == 'LQFP' else ('F.Cu', 'F.Mask'),
                 '(property pad_prop_heatsink) (zone_connect 2)', 'rect')
    if kind == 'UFQFPN':
        for i in range(4):
            for j in range(4):
                pads += rect('', -2.1 + 1.4 * i, -2.1 + 1.4 * j, 1.03, 1.03, ('F.Paste',))
    s = src.replace('(footprint "LQFP-48_7x7mm_P0.5mm"', '(footprint "%s"' % name)
    s = s.replace('(property "Value" "LQFP-48_7x7mm_P0.5mm"', '(property "Value" "%s"' % name)
    s = re.sub(r'\(descr "[^"]*"\)', '(descr "Core U3: one land pattern for LQFP-48 and UFQFPN-48, mask and paste for the %s '
               '(tools/mk_u3_footprints.py)")' % kind, s, count=1)
    k = s.find('\n\t(embedded_fonts')
    if k < 0:
        k = s.find('\n\t(model')
    s = s[:k + 1] + pads + s[k + 1:]
    open(os.path.join(OUT, name + '.kicad_mod'), 'w').write(s)
    print('wrote', name)
