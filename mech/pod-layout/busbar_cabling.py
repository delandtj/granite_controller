#!/usr/bin/env python3
# Generates busbar-cabling.html: where the main 48 V copper pair sits in the
# PRO9 tank and how long every 48 V cable is, for the 48-node pod (6 blocks,
# 6 supplies). Run:  python3 busbar_cabling.py
#
# Geometry sources: pod-layout.html (tank, rows, strip), mech/frame/Frame.FCStd
# (bar channels: BusBarNeg z 107..117, BusBarPos z 125..135, x 2.7..12.7),
# mech/frame/plane_carrier.py (units, XT60 edge at z 96), CB3000 spec sheet
# (287 x 185 x 70, M6 output studs on one end face).
# Tank axes here: x left to right, y front to back, h up from the floor.
import math
import os

HERE = os.path.dirname(os.path.abspath(__file__))

# ---- tank and blocks (pod-layout.html, preset n48) -------------------------
TANK_W, TANK_D, TANK_H, LIQ = 788.0, 664.5, 475.0, 422.0
CBAR_X0, CBAR_X1, CBAR_T = 379.0, 409.0, 14.0      # centre bar, assumed (not measured)
PITCH, INFRA, ENDF, NB = 41.6, 36.0, 9.0, 8
FW, PLANE, G0 = 216.0, 30.0, 6.0
SLOT = INFRA + NB * PITCH + ENDF                    # 377.8
HALF = (TANK_W - 30.0) / 2
GAPX = (HALF - SLOT) / 2                            # 0.6
LAYER = 212.0
FRAME_H = 210.0
ROW_Y = [G0, G0 + FW + PLANE + G0]                  # 6, 258
STRIP_Y0 = G0 + 2 * (FW + PLANE + G0)               # 510
BAR_IN = 7.7                                        # block bar centre from the plane-side face
H_NEG, H_POS = FRAME_H - 112.0, FRAME_H - 130.0     # 98, 80 above the frame bottom
BLOCK_BAR = 352.0                                   # the aluminium bars in hand
BAR_A = (SLOT - BLOCK_BAR) / 2                      # 12.9: the bar is centred in the block, no end reaches a face
BAR_B = BAR_A + BLOCK_BAR                           # 364.9, from the infra frame's outer face
H_FEED = 24.0                                       # feed hole, in the infra frame's window

L_INFRA = (GAPX + ENDF + NB * PITCH, GAPX + SLOT)   # 342.4 .. 378.4
R_INFRA = (HALF + 30.0 + GAPX, HALF + 30.0 + GAPX + INFRA)   # 409.6 .. 445.6
LANE = (L_INFRA[1], R_INFRA[0])

# a block: name, half, row, y of its frames, y of its plane, y of its bars
BLOCKS = [
    dict(key='L1', name='Row 1 left', half='L', fy=(ROW_Y[0] + PLANE, ROW_Y[0] + PLANE + FW), py=(ROW_Y[0], ROW_Y[0] + PLANE)),
    dict(key='R1', name='Row 1 right', half='R', fy=(ROW_Y[0], ROW_Y[0] + FW), py=(ROW_Y[0] + FW, ROW_Y[0] + FW + PLANE)),
    dict(key='L2', name='Row 2 left', half='L', fy=(ROW_Y[1] + PLANE, ROW_Y[1] + PLANE + FW), py=(ROW_Y[1], ROW_Y[1] + PLANE)),
]
for b in BLOCKS:
    b['by'] = b['fy'][0] + BAR_IN if b['half'] == 'L' else b['fy'][1] - BAR_IN
SPARE = dict(fy=(ROW_Y[1], ROW_Y[1] + FW), py=(ROW_Y[1] + FW, ROW_Y[1] + FW + PLANE))
XT60_ALONG = [39.0 + n * 82.5 + 67.5 for n in range(4)]    # from the infra frame's outer face

# ---- supplies (strip behind the rows, terminal ends towards the centre) -----
PSU_L, PSU_H, PSU_T = 287.0, 185.0, 70.0
PSU_XL = (GAPX + (SLOT - PSU_L) / 2, GAPX + (SLOT - PSU_L) / 2 + PSU_L)          # 46 .. 333
PSU_XR = (R_INFRA[0] + (SLOT - PSU_L) / 2, R_INFRA[0] + (SLOT - PSU_L) / 2 + PSU_L)   # 455 .. 742
DEEP_Y = [STRIP_Y0 + 0.25, STRIP_Y0 + 0.25 + PSU_T + 8.0]                        # 510.25, 588.25
OUT_FROM_TOP = 45.0                                  # centre of the four M6 output studs below the top edge
PSUS = [   # n, half, deep, level
    (1, 'L', 0, 0), (2, 'R', 0, 0), (3, 'L', 0, 1), (4, 'R', 0, 1), (5, 'L', 1, 0), (6, 'R', 1, 0)]
def psu_h(level):
    h0 = level * (PSU_H + 8.0)
    return h0, h0 + PSU_H

# ---- main copper pair --------------------------------------------------------
CU = 15.0
BAR_Y = (340.0, 640.0)                               # 300 long (the bars in hand), over row 2 and the strip
BAR_H = (430.0, 445.0)                               # hung beside the centre bar, taps up
NEG_X = (CBAR_X0 - 2.5 - CU, CBAR_X0 - 2.5)          # 361.5 .. 376.5, minus, left of the centre bar
POS_X = (CBAR_X1 + 2.5, CBAR_X1 + 2.5 + CU)          # 411.5 .. 426.5, plus, right of it
TAP0, TAP_P, NTAP = 360.0, 20.0, 14
TAPS = [TAP0 + i * TAP_P for i in range(NTAP)]
TAP_OF = {'L1': (0, 1), 'R1': (2, 3), 'L2': (4, 5), 'spare': (6, 7),
          3: 8, 1: 9, 2: 10, 4: 11, 5: 12, 6: 13}      # each lower supply's tap straight above it
# demo pods: four supplies, the two stacks at the front of the strip; their tails take every
# other tap, so the 18 mm washers under the M8 rings do not meet
PSUS4 = PSUS[:4]
TAP_OF4 = dict(TAP_OF)
TAP_OF4.update({'spare': (7, 9), 3: 6, 1: 8, 2: 10, 4: 12})
PSU_LEAD = 0.50                                      # ready-made battery cables, supply to bar
ALLOW = 60.0                                         # slack for the bends and the lugs
H_TAP = BAR_H[1] + 2.0

def up5(mm):
    return math.ceil(mm / 50.0 - 1e-9) * 0.05

def feed_len(b, layer):
    ty = TAPS[TAP_OF[b['key']][layer]]
    vert = H_TAP - (layer * LAYER + H_POS)           # the longer pole
    along = abs(ty - b['by'])
    across = 90.0                                    # 35 across the lane + 24 into the infra frame + the plus pole's turn under its bar
    return vert, along, across, vert + along + across + ALLOW

def psu_len(n, half, deep, level, tap_of=None):
    ty = TAPS[(tap_of or TAP_OF)[n]]
    yc = DEEP_Y[deep] + PSU_T / 2
    vert = H_TAP - (psu_h(level)[1] - OUT_FROM_TOP)
    along = abs(yc - ty)
    across = 95.0                                    # the pole that crosses to the far bar
    return vert, along, across, vert + along + across + ALLOW

# ---- svg helpers ---------------------------------------------------------------
def f(v):
    s = ('%.1f' % v).rstrip('0').rstrip('.')
    return s if s else '0'

def rect(cls, x0, y0, x1, y1, extra=''):
    return '<rect class="%s" x="%s" y="%s" width="%s" height="%s"%s/>' % (cls, f(min(x0, x1)), f(min(y0, y1)), f(abs(x1 - x0)), f(abs(y1 - y0)), extra)

def line(cls, pts, extra=''):
    return '<polyline class="%s" points="%s"%s/>' % (cls, ' '.join('%s,%s' % (f(x), f(y)) for x, y in pts), extra)

def text(x, y, s, cls='t', anchor='start', extra=''):
    return '<text class="%s" x="%s" y="%s" text-anchor="%s"%s>%s</text>' % (cls, f(x), f(y), anchor, extra, s)

def dot(cls, x, y, r=3):
    return '<circle class="%s" cx="%s" cy="%s" r="%s"/>' % (cls, f(x), f(y), f(r))

# ---- sheet 1: top view -----------------------------------------------------------
def sheet_top(psus=None, tap_of=None):
    full = psus is None
    psus, tap_of = psus or PSUS, tap_of or TAP_OF
    o = ['<svg viewBox="-78 -44 950 772" role="img" aria-label="Tank top view to scale: the two copper bars lie beside the centre bar from 340 to 640 mm depth, block feeds run along the centre lane, supply tails come from the strip at the back">']
    o.append(rect('tank', 0, 0, TANK_W, TANK_D))
    o.append(rect('cbar', CBAR_X0, 0, CBAR_X1, TANK_D))
    # blocks
    for b in BLOCKS:
        left = b['half'] == 'L'
        x0, x1 = (GAPX, GAPX + SLOT) if left else (R_INFRA[0], R_INFRA[0] + SLOT)
        o.append(rect('frm', x0, b['fy'][0], x1, b['fy'][1]))
        inf = L_INFRA if left else R_INFRA
        o.append(rect('infra', inf[0], b['fy'][0], inf[1], b['fy'][1]))
        for k in range(NB + 1):
            fx = (GAPX + ENDF + k * PITCH) if left else (R_INFRA[1] + k * PITCH)
            o.append(line('thin', [(fx, b['fy'][0]), (fx, b['fy'][1])]))
        o.append(rect('plane', x0, b['py'][0], x1, b['py'][1]))
        # block bar pair (one over the other), wholly inside the block
        bx0, bx1 = (LANE[0] - BAR_B, LANE[0] - BAR_A) if left else (LANE[1] + BAR_A, LANE[1] + BAR_B)
        o.append(line('albar', [(bx0, b['by']), (bx1, b['by'])]))
        # unit plugs and their leads to the bars
        ymid = (b['py'][0] + b['py'][1]) / 2
        for d in XT60_ALONG:
            ux = (L_INFRA[1] - d) if left else (R_INFRA[0] + d)
            o.append(line('lead', [(ux, ymid), (ux, b['by'])]))
            o.append(rect('xt', ux - 8, ymid - 5, ux + 8, ymid + 5))
        cx = (x0 + x1) / 2
        o.append(text(cx, (b['fy'][0] + b['fy'][1]) / 2 + 22, b['name'] + ', 2 layers', 't big', 'middle'))
        o.append(text(cx, (b['fy'][0] + b['fy'][1]) / 2 + 42, 'bar pair at depth ' + f(round(b['by'])), 't soft', 'middle'))
    o.append(rect('free', R_INFRA[0], SPARE['fy'][0], R_INFRA[0] + SLOT, SPARE['py'][1]))
    o.append(text(R_INFRA[0] + SLOT / 2 + 30, (SPARE['fy'][0] + SPARE['py'][1]) / 2 + 5, 'spare slot (taps %d, %d)' % tuple(t + 1 for t in tap_of['spare']), 't soft', 'middle'))
    # supplies
    for n, half, deep, level in psus:
        if level == 1:
            continue
        px = PSU_XL if half == 'L' else PSU_XR
        y0 = DEEP_Y[deep]
        o.append(rect('psu', px[0], y0, px[1], y0 + PSU_T))
        tx = px[1] if half == 'L' else px[0]
        o.append(rect('term', tx - 5, y0 + 6, tx + 5, y0 + PSU_T - 6))
        lab = 'supply %d, over it %d' % (n, n + 2) if deep == 0 else 'supply %d' % n
        o.append(text((px[0] + px[1]) / 2, y0 + PSU_T / 2 + 5, lab, 't', 'middle'))
    for n, half, deep, level in PSUS:
        if level == 0 and not any(p[0] == n for p in psus):
            px = PSU_XL if half == 'L' else PSU_XR
            o.append(rect('free', px[0], DEEP_Y[deep], px[1], DEEP_Y[deep] + PSU_T))
            o.append(text((px[0] + px[1]) / 2, DEEP_Y[deep] + PSU_T / 2 + 5, 'free (supply %d not fitted)' % n, 't soft', 'middle'))
    # block feeds: minus to the left bar, plus to the right bar
    for b in BLOCKS:
        t = tap_of[b['key']]
        ty = (TAPS[t[0]] + TAPS[t[1]]) / 2
        sx = (LANE[0] - H_FEED) if b['half'] == 'L' else (LANE[1] + H_FEED)
        o.append(line('neg', [(sx, b['by']), (388, b['by']), (388, ty), (NEG_X[1], ty)]))
        o.append(line('pos', [(sx, b['by']), (400, b['by']), (400, ty), (POS_X[0], ty)]))
    # supply tails
    for n, half, deep, level in psus:
        ty = TAPS[tap_of[n]]
        yc = DEEP_Y[deep] + PSU_T / 2 + (-6 if level == 0 else 6)
        if half == 'L':
            tx, ax, bx = PSU_XL[1], 346 + deep * 6 - level * 5, 439 - deep * 6 + level * 5
            o.append(line('neg', [(tx, yc - 4), (ax, yc - 4), (ax, ty), (NEG_X[0], ty)]))
            o.append(line('pos', [(tx, yc + 4), (bx, yc + 4), (bx, ty), (POS_X[1], ty)]))
        else:
            tx, ax, bx = PSU_XR[0], 442 - deep * 6 + level * 5, 349 + deep * 6 - level * 5
            o.append(line('pos', [(tx, yc - 4), (ax, yc - 4), (ax, ty), (POS_X[1], ty)]))
            o.append(line('neg', [(tx, yc + 4), (bx, yc + 4), (bx, ty), (NEG_X[0], ty)]))
    # the copper pair on top
    o.append(rect('cu', NEG_X[0], BAR_Y[0], NEG_X[1], BAR_Y[1]))
    o.append(rect('cu', POS_X[0], BAR_Y[0], POS_X[1], BAR_Y[1]))
    for ty in TAPS:
        o.append(dot('tap', (NEG_X[0] + NEG_X[1]) / 2, ty, 2.6))
        o.append(dot('tap', (POS_X[0] + POS_X[1]) / 2, ty, 2.6))
    # callouts
    o.append(line('call', [(NEG_X[0] - 2, 345), (300, 345)]))
    o.append(text(296, 341, 'minus bar', 't big', 'end'))
    o.append(text(296, 357, 'Cu 15 x 15 x 300', 't soft', 'end'))
    o.append(line('call', [(POS_X[1] + 2, 345), (488, 345)]))
    o.append(text(492, 341, 'plus bar', 't big'))
    o.append(text(492, 357, 'Cu 15 x 15 x 300', 't soft'))
    o.append(text(394, -24, 'centre bar, about 30 wide (not measured)', 't soft', 'middle'))
    o.append(line('call', [(394, -18), (394, 0)]))
    # dimension: bar span in depth
    dx = TANK_W + 22
    o.append(line('dim', [(dx, BAR_Y[0]), (dx, BAR_Y[1])]))
    for yy in BAR_Y:
        o.append(line('dim', [(dx - 6, yy), (dx + 6, yy)]))
        o.append(line('ext', [(POS_X[1] + 4, yy), (dx - 8, yy)]))
    o.append(text(dx + 14, (BAR_Y[0] + BAR_Y[1]) / 2, 'bars: depth 340 to 640', 't', 'middle', ' transform="rotate(90 %s %s)"' % (f(dx + 14), f((BAR_Y[0] + BAR_Y[1]) / 2))))
    o.append(text(-12, ROW_Y[0] + 126, 'row 1', 't soft', 'end'))
    o.append(text(-12, ROW_Y[1] + 126, 'row 2', 't soft', 'end'))
    o.append(text(-12, STRIP_Y0 + 78, 'strip', 't soft', 'end'))
    o.append(text(-12, 14, 'front', 't soft', 'end'))
    o.append(line('dim', [(0, TANK_D + 22), (TANK_W, TANK_D + 22)]))
    o.append(text(TANK_W / 2, TANK_D + 42, '788 inside, 664.5 front to back; drawn to scale, 1 unit = 1 mm', 't', 'middle'))
    o.append('</svg>')
    return ''.join(o)

# ---- sheet 2: elevation on the centre line -------------------------------------------
def sheet_side():
    Y = lambda h: TANK_H - h
    o = ['<svg viewBox="-78 -30 880 560" role="img" aria-label="Section along the centre line: the copper bars hang at 430 to 445 mm, above the two layers; every feed rises up the infra frame faces to a tap on top of the bars">']
    o.append(rect('liq', 0, Y(LIQ), TANK_D, Y(0)))
    o.append(rect('tank', 0, Y(TANK_H), TANK_D, Y(0)))
    o.append(rect('cbar', 0, Y(TANK_H), TANK_D, Y(TANK_H - CBAR_T)))
    o.append(text(8, Y(TANK_H - CBAR_T) - 3, 'centre bar (assumed 14 thick, at the rim)', 't soft'))
    o.append(line('liqline', [(0, Y(LIQ)), (TANK_D, Y(LIQ))]))
    o.append(text(TANK_D - 6, Y(LIQ) + 14, 'liquid, 422 at most', 't liqt', 'end'))
    # infra frame faces
    for b in BLOCKS:
        for layer in (0, 1):
            h0 = layer * LAYER
            cls = 'face' if b['half'] == 'L' else 'face far'
            o.append(rect(cls, b['fy'][0], Y(h0 + FRAME_H), b['fy'][1], Y(h0)))
    o.append(text(BLOCKS[0]['fy'][0] + 60, Y(150), 'row 1 left', 't soft'))
    o.append(text(BLOCKS[2]['fy'][0] + 70, Y(150), 'row 2 left', 't soft'))
    o.append(text(BLOCKS[1]['fy'][0] + 60, Y(18), 'row 1 right (dashed)', 't soft'))
    # supplies, left half ends
    for n, half, deep, level in PSUS:
        if half != 'L':
            continue
        h0, h1 = psu_h(level)
        y0 = DEEP_Y[deep]
        o.append(rect('psu', y0, Y(h1), y0 + PSU_T, Y(h0)))
        o.append(rect('term', y0 + 28, Y(h1 - 12), y0 + 42, Y(h1 - 78)))
        o.append(text(y0 + PSU_T / 2, Y(h0 + 40), '%d, %d' % (n, n + 1), 't', 'middle'))
    o.append(text(DEEP_Y[0] + 74, Y(-16), 'supplies, terminal ends', 't soft', 'middle'))
    # feeds
    for b in BLOCKS:
        for layer in (0, 1):
            ty = TAPS[TAP_OF[b['key']][layer]]
            hn, hp = layer * LAYER + H_NEG, layer * LAYER + H_POS
            off = -4 if layer == 0 else 4
            o.append(line('pos', [(b['by'], Y(hp)), (b['by'] + off - 3, Y(hp)), (b['by'] + off - 3, Y(BAR_H[1] + 9)), (ty - 2, Y(BAR_H[1] + 9)), (ty - 2, Y(BAR_H[1]))]))
            o.append(line('neg', [(b['by'], Y(hn)), (b['by'] + off + 3, Y(hn)), (b['by'] + off + 3, Y(BAR_H[1] + 5)), (ty + 2, Y(BAR_H[1] + 5)), (ty + 2, Y(BAR_H[1]))]))
            o.append(rect('alend', b['by'] - 5, Y(hn + 5), b['by'] + 5, Y(hn - 5)))
            o.append(rect('alend', b['by'] - 5, Y(hp + 5), b['by'] + 5, Y(hp - 5)))
    for n, half, deep, level in PSUS:
        if half != 'L':
            continue
        ty = TAPS[TAP_OF[n]]
        yc = DEEP_Y[deep] + PSU_T / 2
        ht = psu_h(level)[1] - OUT_FROM_TOP
        o.append(line('pos', [(yc - 4, Y(ht)), (yc - 4, Y(BAR_H[1] + 9 + level * 6)), (ty - 2, Y(BAR_H[1] + 9 + level * 6)), (ty - 2, Y(BAR_H[1]))]))
        o.append(line('neg', [(yc + 4, Y(ht - 22)), (yc + 4, Y(BAR_H[1] + 5 + level * 6)), (ty + 2, Y(BAR_H[1] + 5 + level * 6)), (ty + 2, Y(BAR_H[1]))]))
    # the pair (both bars coincide in this view)
    o.append(rect('cu', BAR_Y[0], Y(BAR_H[1]), BAR_Y[1], Y(BAR_H[0])))
    for ty in TAPS:
        o.append(line('tapm', [(ty, Y(BAR_H[1])), (ty, Y(BAR_H[0]))]))
    o.append(text(TAPS[3], Y(BAR_H[0]) + 15, 'taps 1-6: blocks', 't', 'middle'))
    o.append(text(TAPS[6] + 12, Y(BAR_H[0]) + 15, '7, 8', 't soft', 'middle'))
    o.append(text(TAPS[10] + 12, Y(BAR_H[0]) + 15, 'taps 9-14: supplies', 't', 'middle'))
    # labels for the block bar ends
    o.append(text(BLOCKS[0]['by'] + 12, Y(H_NEG) + 4, 'minus, 98', 't'))
    o.append(text(BLOCKS[0]['by'] + 12, Y(H_POS) + 4, 'plus, 80', 't'))
    o.append(text(BLOCKS[0]['by'] + 12, Y(LAYER + H_NEG) + 4, 'minus, 310', 't'))
    o.append(text(BLOCKS[0]['by'] + 12, Y(LAYER + H_POS) + 4, 'plus, 292', 't'))
    # dims
    o.append(line('dim', [(-30, Y(0)), (-30, Y(BAR_H[1]))]))
    for hh in (0, BAR_H[0], BAR_H[1]):
        o.append(line('dim', [(-36, Y(hh)), (-24, Y(hh))]))
    o.append(text(-40, Y(215), 'bar top 445 above the floor', 't', 'middle', ' transform="rotate(-90 -40 %s)"' % f(Y(215))))
    o.append(line('dim', [(BAR_Y[0], Y(-38)), (BAR_Y[1], Y(-38))]))
    for yy in BAR_Y:
        o.append(line('dim', [(yy, Y(-32)), (yy, Y(-44))]))
    o.append(text((BAR_Y[0] + BAR_Y[1]) / 2 - 60, Y(-38) - 6, '300, from depth 340 to 640', 't', 'middle'))
    o.append(text(0, Y(-38) + 4, 'front', 't soft'))
    o.append(text(TANK_D, Y(-38) + 4, 'back', 't soft', 'end'))
    o.append('</svg>')
    return ''.join(o)

# ---- sheet 3: inside a block, section through a frame window ---------------------------
def sheet_block():
    S = 5.0
    X = lambda x: 300 + x * S
    Z = lambda z: (z - 52) * S
    o = ['<svg viewBox="0 0 760 660" role="img" aria-label="Section through a block between two frames: the minus bar is the upper one and is tapped from above, the plus bar is the lower one and is tapped from below; a unit lead leaves the XT60 upwards and turns in over the carrier">']
    R = lambda cls, x0, z0, x1, z1, extra='': rect(cls, X(x0), Z(z0), X(x1), Z(z1), extra)
    # controller strip and unit on the carrier
    o.append(R('plane', -14.0, 56, -15.6, 92))
    o.append(text(X(-17), Z(70), 'controller strip', 't soft', 'end'))
    o.append(R('frm', -4, 92, 0, 107))
    o.append(R('frm', -4, 157, 0, 172))
    o.append(R('plane', -10, 96, -11.6, 168))
    o.append(R('xt', -11.6, 96.5, -27.6, 104.5))
    o.append(R('pm', -13.6, 108, -30.2, 166))
    o.append(text(X(-32), Z(100), 'XT60, unit top edge', 't', 'end'))
    o.append(text(X(-32), Z(138), 'port module', 't soft', 'end'))
    o.append(text(X(-32), Z(176), 'unit, node terminals below', 't soft', 'end'))
    o.append(text(X(-2), Z(182), 'carrier', 't soft', 'middle'))
    # sleeve of the frame, between two rails
    o.append(R('frm', 0, 104.8, 2.5, 137.2))
    o.append(R('frm', 12.9, 104.8, 16, 137.2))
    o.append(R('frm', 2.5, 117.2, 12.9, 124.8))
    o.append(R('albox', 2.7, 107, 12.7, 117))
    o.append(R('albox', 2.7, 125, 12.7, 135))
    o.append(text(X(7.7), Z(112) + 5, '-', 't big', 'middle'))
    o.append(text(X(7.7), Z(130) + 5, '+', 't big', 'middle'))
    # motherboard edge
    o.append(line('dash', [(X(18), Z(60)), (X(18), Z(180))]))
    o.append(text(X(20), Z(176), 'node board edge, 18 in', 't soft'))
    # leads
    o.append(line('neg', [(X(-17), Z(96.5)), (X(-17), Z(82)), (X(7.7), Z(82)), (X(7.7), Z(106))]))
    o.append(line('pos', [(X(-22), Z(96.5)), (X(-22), Z(77)), (X(22.5), Z(77)), (X(22.5), Z(142)), (X(7.7), Z(142)), (X(7.7), Z(136))]))
    o.append(rect('lug', X(3.4), Z(105.2), X(12), Z(106.6)))
    o.append(rect('lug', X(3.4), Z(135.6), X(12), Z(137)))
    o.append(text(X(26), Z(80), 'plus lead, about 0.18 m', 't'))
    o.append(text(X(26), Z(96), 'minus lead, about 0.12 m', 't'))
    o.append(text(X(26), Z(112) + 4, 'minus bar: open upwards, M4 lug on top', 't'))
    o.append(text(X(26), Z(130) + 4, 'plus bar: open downwards, M4 lug underneath', 't'))
    o.append(text(X(26), Z(150), 'channel 10.4 wide between the 2 mm lips', 't soft'))
    # axes
    o.append(line('dim', [(X(-40), Z(186)), (X(60), Z(186))]))
    o.append(text(X(-40), Z(186) + 16, 'outside of the block', 't soft'))
    o.append(text(X(60), Z(186) + 16, 'inside the frame', 't soft', 'end'))
    o.append(text(X(-40), Z(56) + 4, 'up', 't soft'))
    o.append('</svg>')
    return ''.join(o)

# ---- sheet 3b: holes in a block bar ---------------------------------------------------
RAIL = 12.0                                          # a node frame's rail, the first 12 mm of its pitch (assumed)
WIN = [INFRA + k * PITCH + RAIL + (PITCH - RAIL) / 2 for k in range(NB)]   # window centres, 62.8 .. 354
UNIT_WIN = {1: 0, 3: 1, 5: 2, 7: 3}                  # window index -> unit

def sheet_bar():
    X = lambda mm: 70 + mm * 2.0
    o = ['<svg viewBox="0 0 950 250" role="img" aria-label="A block bar seen from above, wholly inside the block, with its nine holes: the feed hole in the infra frame and one in each of the eight frame windows, 41.6 mm apart">']
    o.append(rect('infra', X(0), 70, X(INFRA), 150))
    for k in range(NB):
        f0 = INFRA + k * PITCH
        o.append(rect('thin', X(f0), 70, X(f0 + PITCH), 150))
        o.append(rect('frm', X(f0), 70, X(f0 + RAIL), 150))
    o.append(rect('thin', X(SLOT - ENDF), 70, X(SLOT), 150))
    o.append(rect('albox', X(BAR_A), 100, X(BAR_B), 120))
    o.append(dot('tap', X(H_FEED), 110, 4.3))
    o.append(text(X(H_FEED), 166, f(H_FEED), 't', 'middle'))
    o.append(text(X(H_FEED), 60, 'feed', 't', 'middle'))
    for k, w in enumerate(WIN):
        o.append(dot('tap', X(w), 110, 4.3))
        o.append(text(X(w), 166, f(w), 't', 'middle'))
        if k in UNIT_WIN:
            o.append(text(X(w), 60, 'unit %d' % (UNIT_WIN[k] + 1), 't', 'middle'))
        else:
            o.append(text(X(w), 60, 'core, switch' if k == 0 else 'spare', 't' if k == 0 else 't soft', 'middle'))
    for ux in XT60_ALONG:
        o.append(rect('xt', X(ux) - 8, 30, X(ux) + 8, 40))
    o.append(line('dim', [(X(0), 150), (X(0), 200)]))
    o.append(text(X(0) + 6, 198, '0 = outer face of the infra frame; mm along the block', 't soft'))
    o.append(line('dim', [(X(BAR_A), 222), (X(BAR_B), 222)]))
    for xx in (BAR_A, BAR_B):
        o.append(line('dim', [(X(xx), 216), (X(xx), 228)]))
    o.append(text(X(SLOT / 2), 242, 'bar %s long, from %s to %s: %s inside each end of the block' % (f(BLOCK_BAR), f(BAR_A), f(BAR_B), f(BAR_A)), 't', 'middle'))
    o.append('</svg>')
    return ''.join(o)

def bar_rows():
    row = '<tr><td>%s</td><td class="n">%s</td><td class="n">%s</td><td>%s</td></tr>'
    r = [row % ('Feed, infra frame', f(H_FEED), f(H_FEED - BAR_A), '16 mm2 feed to the copper bar')]
    for k, w in enumerate(WIN):
        use = 'unit %d (its plug is at %s)' % (UNIT_WIN[k] + 1, f(XT60_ALONG[UNIT_WIN[k]])) if k in UNIT_WIN else ('core lead and switch-supply lead, both rings on one screw' if k == 0 else 'spare')
        r.append(row % ('Window %d' % (k + 1), f(w), f(w - BAR_A), use))
    return ''.join(r)

# ---- sheet 4: sleeve for one copper bar ------------------------------------------------------
def sheet_sleeve():
    S = 9.0
    o = ['<svg viewBox="0 0 760 420" role="img" aria-label="Cross-section of the printed sleeve: a channel around the 15 x 15 copper bar with walls 16 mm higher than the bar, a snap-on lid over the lugs, and a notch in the outer wall for each cable">']
    x0, yb = 150.0, 330.0      # outer left, bottom
    W, FL, CL, WALL, RISE = 15.0, 4.0, 0.3, 3.5, 16.0     # as mech/busbar/busbar_sleeve.py, walls averaged
    ow = W + 2 * CL + 2 * WALL
    oh = FL + W + RISE
    P = lambda x, y: (x0 + x * S, yb - y * S)
    def R(cls, xa, ya, xb, yb_):
        a, b = P(xa, ya), P(xb, yb_)
        return rect(cls, a[0], a[1], b[0], b[1])
    o.append(R('frm', 0, 0, ow, FL))
    o.append(R('frm', 0, FL, WALL, oh))
    o.append(R('frm', ow - WALL, FL, ow, FL + W + 1.0))          # outer wall, notched here
    o.append(R('notch', ow - WALL, FL + W + 1.0, ow, oh))
    o.append(R('cu', WALL + CL, FL, WALL + CL + W, FL + W))
    o.append(R('lug', WALL + CL + 1.0, FL + W, ow + 9.0, FL + W + 1.6))  # lug palm, leaving through the notch
    o.append(R('cable', ow + 9.0, FL + W - 2.6, ow + 34.0, FL + W + 4.2))
    o.append(R('screw', WALL + CL + 4.0, FL + W + 1.6, WALL + CL + 11.0, FL + W + 7.6))
    o.append(R('lid', -WALL, oh, ow + WALL, oh + 2.0))
    o.append(R('lid', -WALL, oh - 6.0, 0, oh))
    o.append(R('lid', ow, oh - 3.0, ow + WALL, oh))
    c = P(WALL + CL + W / 2, FL + W / 2)
    o.append(text(c[0], c[1] + 5, 'Cu 15 x 15', 't big', 'middle'))
    a = P(ow + 36, FL + W + 1)
    o.append(text(a[0], a[1] + 4, '16 mm2 lug, or the battery cable&#39;s M8 ring, on M6', 't'))
    a = P(ow + 36, oh + 1)
    o.append(text(a[0], a[1] + 4, 'snap-on lid, one per 150 mm half', 't'))
    a = P(ow + 36, FL + 5)
    o.append(text(a[0], a[1] + 4, 'outer wall notched 13.5 wide at every tap', 't'))
    a = P(-4, FL + W + 6)
    o.append(text(a[0], a[1] + 4, 'inner wall full height', 't', 'end'))
    a = P(-4, FL + W + 2)
    o.append(text(a[0], a[1] + 8, '(faces the centre bar)', 't soft', 'end'))
    # dims
    a, b = P(0, -2.5), P(ow, -2.5)
    o.append(line('dim', [a, b]))
    o.append(text((a[0] + b[0]) / 2, a[1] + 18, 'outside %s' % f(ow), 't', 'middle'))
    a, b = P(-6.5, 0), P(-6.5, oh + 2)
    o.append(line('dim', [a, b]))
    o.append(text(a[0] - 8, (a[1] + b[1]) / 2 + 40, 'outside %s with the lid' % f(oh + 2), 't', 'middle', ' transform="rotate(-90 %s %s)"' % (f(a[0] - 8), f((a[1] + b[1]) / 2 + 40))))
    o.append(text(x0 + 420, yb - 60, 'floor 4, 0.3 around the bar, 17 wide above it for the rings', 't soft'))
    o.append(text(x0 + 420, yb - 40, 'walls stand 16 above the bar: ring 3 + washers 4 + head 4 + air', 't soft'))
    o.append('</svg>')
    return ''.join(o)

# ---- tables ---------------------------------------------------------------------
def tables():
    rows, tot = [], 0.0
    for b in BLOCKS:
        for layer in (0, 1):
            v, a, c, L = feed_len(b, layer)
            cut = up5(L)
            tot += 2 * cut
            t = TAP_OF[b['key']][layer] + 1
            rows.append('<tr><td>%s, %s layer</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td><td class="n"><b>%.2f m</b></td></tr>' % (
                b['name'], 'lower' if layer == 0 else 'upper', t, round(v), round(a), round(v + a + c), cut))
    feeds = ''.join(rows)
    prow, pmax = [], 0.0
    for p in PSUS:
        v, a, c, L = psu_len(*p)
        pmax = max(pmax, L)
        where = '%s half, %s, %s' % ('left' if p[1] == 'L' else 'right', 'lower' if p[3] == 0 else 'upper', 'front of the strip' if p[2] == 0 else 'back of the strip')
        prow.append((p[0], '<tr><td>Supply %d</td><td>%s</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td></tr>' % (
            p[0], where, TAP_OF[p[0]] + 1, round(v), round(a), round(v + a + c))))
    assert pmax <= PSU_LEAD * 1000, pmax
    pcut = PSU_LEAD
    psus = ''.join(r for _, r in sorted(prow))
    tot16 = tot                                      # the supply tails are bought ready-made
    return feeds, psus, pcut, pmax, tot, tot16

def table4():
    rows, pmax = [], 0.0
    for p in PSUS4:
        v, a, c, L = psu_len(*p, tap_of=TAP_OF4)
        pmax = max(pmax, L)
        where = '%s half, %s' % ('left' if p[1] == 'L' else 'right', 'lower' if p[3] == 0 else 'upper')
        rows.append((p[0], '<tr><td>Supply %d</td><td>%s</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td><td class="n">%d</td></tr>' % (
            p[0], where, TAP_OF4[p[0]] + 1, round(v), round(a), round(v + a + c))))
    assert pmax <= PSU_LEAD * 1000, pmax
    return ''.join(r for _, r in sorted(rows)), pmax

def main():
    feeds, psus, pcut, pmax, totfeed, tot16 = tables()
    psus4, pmax4 = table4()
    html = TEMPLATE
    for k, v in dict(TOP=sheet_top(), SIDE=sheet_side(), BLOCK=sheet_block(), BAR=sheet_bar(), BARROWS=bar_rows(), SLEEVE=sheet_sleeve(), FEEDS=feeds, PSUS=psus,
                     TOP4=sheet_top(PSUS4, TAP_OF4), PSUS4=psus4, PMAX4='%d' % round(pmax4), SPARE4='%d' % round(PSU_LEAD * 1000 - pmax4),
                     PCUT='%.2f' % pcut, PMAX='%d' % round(pmax), FTOT='%.1f' % totfeed, TOT16='%.1f' % tot16,
                     HALF16='%.1f' % (math.ceil(tot16 / 2 * 1.1 * 2) / 2)).items():
        html = html.replace('@@' + k + '@@', v)
    assert '@@' not in html
    html.encode('ascii')
    with open(os.path.join(HERE, 'busbar-cabling.html'), 'w') as fh:
        fh.write(html)
    print('feeds %.1f m, supply tails 12 x %.2f m, 16 mm2 total %.1f m; demo pod longest tail %d mm' % (totfeed, pcut, tot16, round(pmax4)))

TEMPLATE = r'''<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Pod 48 V Busbar Cabling</title>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Atkinson+Hyperlegible:wght@400;700&amp;family=Barlow+Semi+Condensed:wght@600;700&amp;display=swap">
<style>
/* layout: engineering sheets in reading order - answer, plan view, section, block detail, cut list, sleeve, open checks */
:root{--bg:#eef1f2;--sheet:#ffffff;--ink:#182126;--soft:#56646b;--rule:#c5ced2;--frame:#dfe5e7;--plane:#cfe3d4;--cu:#c9722a;--cuedge:#8a4a14;--pos:#c0281f;--neg:#1f5fb0;--al:#7d8a91;--liq:#e3f0f4;--warn:#85600a;--warnbg:#fbf1d6;
 --head:"Barlow Semi Condensed","Arial Narrow",system-ui,sans-serif;--body:"Atkinson Hyperlegible",system-ui,sans-serif}
@media(prefers-color-scheme:dark){:root:not([data-theme="light"]){--bg:#12181b;--sheet:#1a2226;--ink:#e3e9eb;--soft:#9eacb2;--rule:#36434a;--frame:#2a353b;--plane:#24402e;--cu:#d98a45;--cuedge:#f0b47c;--pos:#ff8378;--neg:#7fb0f5;--al:#9aa8af;--liq:#17282e;--warn:#e6bd58;--warnbg:#33290f;color-scheme:dark}}
:root[data-theme="dark"]{--bg:#12181b;--sheet:#1a2226;--ink:#e3e9eb;--soft:#9eacb2;--rule:#36434a;--frame:#2a353b;--plane:#24402e;--cu:#d98a45;--cuedge:#f0b47c;--pos:#ff8378;--neg:#7fb0f5;--al:#9aa8af;--liq:#17282e;--warn:#e6bd58;--warnbg:#33290f;color-scheme:dark}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:17px/1.5 var(--body)}
main{max-width:1000px;margin:0 auto;padding:28px 16px 64px;display:grid;grid-template-columns:minmax(0,1fr);gap:44px}
header,section{display:grid;grid-template-columns:minmax(0,1fr);gap:14px}
h1,h2,h3{font-family:var(--head);margin:0;line-height:1.15;text-wrap:balance}
h1{font-size:40px}h2{font-size:28px;border-top:3px solid var(--ink);padding-top:14px}h3{font-size:21px;margin-top:8px}
p,ul,ol{margin:0;max-width:68ch}ul,ol{padding-left:24px;display:grid;gap:6px}
.kicker{font-size:13px;letter-spacing:.07em;text-transform:uppercase;color:var(--soft)}
.lede{font-size:19px}.sub{color:var(--soft)}
.answer{background:var(--sheet);border:1.5px solid var(--ink);border-left:8px solid var(--cu);padding:14px 18px;display:grid;gap:8px}
.answer p{max-width:72ch}
.note{padding:10px 14px;border:1.5px solid var(--warn);background:var(--warnbg)}
figure{margin:0;display:grid;gap:8px}
.draw{overflow-x:auto;background:var(--sheet);border:1px solid var(--rule);padding:8px}
.draw svg{display:block;width:100%;height:auto;margin:auto}
figcaption{color:var(--soft);font-size:15px;max-width:72ch}
.legend{display:flex;flex-wrap:wrap;gap:6px 18px;font-size:15px}
.legend i{display:inline-block;width:26px;height:0;border-top:3px solid;vertical-align:middle;margin-right:6px}
.legend i.box{height:12px;border:1.5px solid var(--cuedge);background:var(--cu)}
.tw{overflow-x:auto;background:var(--sheet);border:1px solid var(--rule)}
table{border-collapse:collapse;width:100%;font-size:15px;font-variant-numeric:tabular-nums;min-width:560px}
th,td{text-align:left;vertical-align:top;padding:8px 12px;border-bottom:1px solid var(--rule)}
th{font-family:var(--head);font-size:16px}tr:last-child td{border-bottom:0}
.n{text-align:right;white-space:nowrap}
svg text{font-family:var(--head)}
.t{font-size:13px;fill:var(--ink)}.t.soft{fill:var(--soft)}.t.big{font-size:15px;font-weight:700}.t.liqt{fill:var(--neg)}
.tank{fill:none;stroke:var(--ink);stroke-width:2}
.cbar{fill:var(--rule);fill-opacity:.55;stroke:var(--soft);stroke-width:1;stroke-dasharray:5 4}
.frm{fill:var(--frame);stroke:var(--soft);stroke-width:1}
.infra{fill:var(--rule);stroke:var(--soft);stroke-width:1}
.thin{fill:none;stroke:var(--soft);stroke-width:.5;opacity:.6}
.plane{fill:var(--plane);stroke:var(--soft);stroke-width:1}
.pm{fill:var(--sheet);stroke:var(--soft);stroke-width:1}
.free{fill:none;stroke:var(--soft);stroke-width:1.2;stroke-dasharray:7 5}
.psu{fill:var(--sheet);stroke:var(--ink);stroke-width:1.4}
.term{fill:var(--cu);fill-opacity:.35;stroke:var(--cuedge);stroke-width:1}
.xt{fill:#e8d44a;stroke:#8a7a10;stroke-width:1}
.albar{fill:none;stroke:var(--al);stroke-width:5}
.albox,.alend{fill:var(--al);stroke:var(--ink);stroke-width:1}
.lead{fill:none;stroke:var(--ink);stroke-width:1.4}
.pos{fill:none;stroke:var(--pos);stroke-width:2.2;stroke-linejoin:round}
.neg{fill:none;stroke:var(--neg);stroke-width:2.2;stroke-linejoin:round}
.cu{fill:var(--cu);stroke:var(--cuedge);stroke-width:1.5}
.tap{fill:var(--sheet);stroke:var(--cuedge);stroke-width:1}
.tapm{fill:none;stroke:var(--cuedge);stroke-width:1}
.lug{fill:var(--al);stroke:var(--ink);stroke-width:.8}
.screw{fill:var(--soft);stroke:var(--ink);stroke-width:.8}
.cable{fill:var(--pos);fill-opacity:.8;stroke:var(--ink);stroke-width:.8}
.notch{fill:none;stroke:var(--soft);stroke-width:1;stroke-dasharray:4 3}
.lid{fill:var(--plane);stroke:var(--soft);stroke-width:1}
.liq{fill:var(--liq);stroke:none}.liqline{fill:none;stroke:var(--neg);stroke-width:1;stroke-dasharray:8 5}
.face{fill:var(--frame);fill-opacity:.7;stroke:var(--soft);stroke-width:1}
.face.far{fill:none;stroke-dasharray:6 4}
.dim,.call{fill:none;stroke:var(--ink);stroke-width:1}.ext{fill:none;stroke:var(--soft);stroke-width:.6;stroke-dasharray:3 3}
.dash{fill:none;stroke:var(--soft);stroke-width:1.2;stroke-dasharray:6 4}
</style>
</head>
<body>
<main>
<header>
 <p class="kicker">Proposal, 5 Dec 2026 - 48-node pod, 6 blocks, 6 supplies (4 in a demo pod)</p>
 <h1>Pod 48 V busbar and cabling</h1>
 <p class="lede">Where the two copper bars go, how every block and supply reaches them, and what to cut. Drawn for the pod as laid out today: blocks across the halves in two rows and two layers, supplies in the strip at the back.</p>
 <div class="answer">
  <p><b>Put the copper pair on the centre line, at the top, lying front to back.</b> One bar on each side of the tank's centre bar, 300 mm long, from 340 to 640 mm depth, top face at about 445 mm above the floor, every tap a vertical M6 screw reached from above.</p>
  <p>Minus on the left, plus on the right, so the centre bar stands between the two polarities. The pair sits towards the back, over row 2 and the supplies, because the supply leads are fixed: every supply reaches its tap with a 0.50 m battery cable. The block feeds are cut to suit, 0.50 to 0.85 m.</p>
  <p>The reason is service, not copper. Blocks and supplies leave the tank straight up. With the bars on top, a block or a supply is freed by two screws at the bar and lifts out with its own tails; no joint is ever down in a 30 mm gap between two layers of frames.</p>
 </div>
 <div class="note"><b>Three things this rests on, none measured yet.</b> The centre bar is taken as a rail at the rim, about 30 wide and 14 thick, with free space under it. The supplies lie with their terminal end towards the centre and the output studs at the top. The bars hang above the liquid (stack top 424, liquid 422 at most). If the centre bar turns out to be a wall down to the floor, the plan view still holds but the feeds must rise on their own side of it.</div>
</header>

<section>
 <h2>Sheet 1 - Tank from above</h2>
 <figure>
  <div class="draw">@@TOP@@</div>
  <div class="legend"><span><i class="box"></i>copper bar, 15 x 15 x 300</span><span><i style="border-color:var(--al);border-width:5px 0 0 0"></i>block bar pair in the frame channels</span><span><i style="border-color:var(--pos)"></i>plus, 16 mm2</span><span><i style="border-color:var(--neg)"></i>minus, 16 mm2</span><span><i style="border-color:var(--ink);border-width:1.4px 0 0 0"></i>unit leads, 4 mm2</span></div>
  <figcaption>The block bars lie wholly inside their blocks, at 44 and 296 mm depth on the left and 214 mm on the right, and are fed through the infra frame at the centre. The bars start 82 mm behind the front edge of row 2 and reach over the supplies' strip, so each lower supply has its tap straight above it and the row 1 blocks have the longest run along the lane (316 and 336 mm on the left). Block feeds take taps 1 to 6 at the front, the supplies taps 9 to 14 at the back, taps 7 and 8 wait for the spare slot.</figcaption>
 </figure>
</section>

<section>
 <h2>Sheet 2 - Section along the centre line</h2>
 <figure>
  <div class="draw">@@SIDE@@</div>
  <figcaption>Seen from the right half. In every block the minus bar is the upper one (98 mm above its frame's foot) and the plus bar the lower one (80 mm); the upper layer is 212 mm higher. Each block bar takes its feed lug inside the infra frame, 24 mm from the lane; the tail leaves the frame, rises up its face and runs to its tap. Supply tails rise from the output studs at the top of each supply.</figcaption>
 </figure>
 <h3>Considered and dropped</h3>
 <div class="tw"><table><thead><tr><th>Position</th><th>Cable</th><th>Why not</th></tr></thead><tbody>
  <tr><td>Upright, between the supplies' terminal ends at the back</td><td>supply tails 0.15 to 0.25 m, block feeds 0.3 to 0.6 m</td><td>Shortest high-current runs, and a 300 mm bar spans both layers. But every lug is a horizontal screw up to 380 mm down a 46 mm gap: nothing can be undone without emptying the strip.</td></tr>
  <tr><td>Lying in the lane, half way up (about 190 mm)</td><td>all runs 0.15 to 0.3 m</td><td>Shortest in total, and unreachable once the upper layer is in. It also fills the lane the uplinks need.</td></tr>
  <tr><td>Lying at the top, beside the centre bar (this proposal)</td><td>supply tails 0.50 m, block feeds 0.50 to 0.85 m</td><td>About 8 m of 16 mm2 for the block feeds instead of about 5, in exchange for every joint being on top.</td></tr>
 </tbody></table></div>
</section>

<section>
 <h2>Sheet 3 - Inside a block</h2>
 <p>The two 10 x 10 channels in the frames carry the block's own bar pair. They carry <b>48 V</b> (confirmed 4 Dec 2026); each node's 19 V is made by its own port module on the unit. The bars replace the "distribution block in the fluid" of the cabling guide.</p>
 <figure>
  <div class="draw">@@BLOCK@@</div>
  <figcaption>Cut between two frames, tank way up, to scale. Between the rails the printed sleeve leaves the minus bar open upwards and the plus bar open downwards, 29.6 mm long in every frame pitch. All four unit plugs sit over such an opening (106, 189, 271 and 354 mm from the infra frame's outer face), so each unit's lead drops straight in; units 2 and 4 pass through the opening in the carrier strut.</figcaption>
 </figure>
 <div class="tw"><table><thead><tr><th>In each block</th><th class="n">Qty</th><th>Wire</th><th class="n">Cut</th><th>Ends</th></tr></thead><tbody>
  <tr><td>Unit minus lead</td><td class="n">4</td><td>4 mm2 black</td><td class="n">0.12 m</td><td>XT60H-F cup, ring lug M4</td></tr>
  <tr><td>Unit plus lead</td><td class="n">4</td><td>4 mm2 red</td><td class="n">0.18 m</td><td>XT60H-F cup, ring lug M4</td></tr>
  <tr><td>Core lead, bars in the infra frame to core J1</td><td class="n">1 pair</td><td>0.75 mm2</td><td class="n">about 0.25 m</td><td>ring lug M4, XT30U-F</td></tr>
  <tr><td>Switch supply lead, bars to the converter on the carrier</td><td class="n">1 pair</td><td>0.75 mm2</td><td class="n">about 0.20 m</td><td>ring lug M4, bare ends</td></tr>
 </tbody></table></div>
 <p class="sub">The unit lengths follow from the model (67 and 135 mm of path plus 40 mm). The core and switch-supply lengths are estimates: measure them on the first block.</p>
 <p><b>Holes in a block bar.</b> The bars are 352 mm long and lie wholly inside the block, 12.9 mm short of each outer face, so no bar end can touch anything outside it. One hole per frame window, 41.6 mm apart, plus the feed hole in the infra frame: nine holes, all M4, tapped through, vertical. All twelve bars are drilled the same, plus and minus, left and right blocks.</p>
 <figure>
  <div class="draw">@@BAR@@</div>
  <figcaption>A block bar from above, infra frame on the left. Shaded bands are the frames' rails, the bar is open between them. The unit plugs (small boxes) sit within 2.1 mm of the centres of windows 2, 4, 6 and 8. The core and the switch supply share the hole in window 1.</figcaption>
 </figure>
 <div class="tw"><table><thead><tr><th>Hole</th><th class="n">From the infra frame's outer face</th><th class="n">From the bar's end</th><th>For</th></tr></thead><tbody>@@BARROWS@@</tbody></table></div>
 <p class="sub">The minus bar takes its screws from above and the plus bar from below, so a through thread serves both. The window centres assume each node frame's rail takes the first 12 mm of its pitch: drill one bar and try it in a printed block before the other eleven.</p>
</section>

<section>
 <h2>Cut list, bars to blocks and supplies</h2>
 <p>Each block feed is a red and black pair of the same length, 16 mm2, lug M6 at the copper bar. Lengths are the path of the longer pole plus 60 mm, rounded up to 5 cm. The supply tails are the twelve 0.50 m battery cables.</p>
 <div class="tw"><table><thead><tr><th>Block feed</th><th class="n">Tap</th><th class="n">Rise</th><th class="n">Along</th><th class="n">Path</th><th class="n">Cut, each pole</th></tr></thead><tbody>@@FEEDS@@</tbody></table></div>
 <div class="tw"><table><thead><tr><th>Supply tail</th><th>Where</th><th class="n">Tap</th><th class="n">Rise</th><th class="n">Along</th><th class="n">Path</th></tr></thead><tbody>@@PSUS@@</tbody></table></div>
 <p><b>All twelve supply tails are the @@PCUT@@ m battery cables</b>, uncut; loop the spare on the two upper supplies. The longest path with its 60 mm of slack is @@PMAX@@ mm, so the lower supplies at the back have about 15 mm to spare: lay one cable in place before drilling the taps. The supplies have no share pin, so equal tail resistance is what keeps them from loading unevenly before the setpoints are trimmed.</p>
 <div class="tw"><table><thead><tr><th>Totals for the pod</th><th class="n">Amount</th></tr></thead><tbody>
  <tr><td>16 mm2 for the six block feeds, red plus black</td><td class="n">@@FTOT@@ m</td></tr>
  <tr><td>Battery cables 0.50 m for the supply tails, in hand</td><td class="n">12</td></tr>
  <tr><td>16 mm2 to buy, with 10% spare</td><td class="n">@@TOT16@@ m, so @@HALF16@@ m red and @@HALF16@@ m black</td></tr>
  <tr><td>Lugs 16 mm2 / M6 for the 12 block taps (the battery cables bring their own)</td><td class="n">12</td></tr>
  <tr><td>Wide M6 washers (18 mm) with spring washers, for the M8 rings at the bar and at the supply studs</td><td class="n">24</td></tr>
  <tr><td>Lugs 16 mm2 / M4 for the feeds at the block bars (through a cutout in the infra frame), with M4 screw and spring washer</td><td class="n">12</td></tr>
  <tr><td>Tapped M6 holes per copper bar, 20 mm apart, first at 20 mm from the front end</td><td class="n">14</td></tr>
 </tbody></table></div>
 <p class="sub">At 44 A a block's longest feed (0.85 m out and back) drops 82 mV and loses about 3.6 W. A 0.50 m supply tail at 62.5 A drops 68 mV if the cable is 16 mm2. The bars themselves see 150 A in 225 mm2, well under 1 A per mm2, so they stay cool above the liquid.</p>
</section>

<section>
 <h2>Demo pod - four supplies</h2>
 <p>A demo pod has 48 nodes of 120 W at most, about 6.3 kW at 48 V with the losses, and four supplies. Three of them carry that load, so one is spare. The supplies go in the two stacks at the front of the strip; the two places at the back stay free. Bars, block feeds, block bars and the tap pattern are as above.</p>
 <figure>
  <div class="draw">@@TOP4@@</div>
  <figcaption>The four supply tails take taps 7, 9, 11 and 13, one tap between each. The 18 mm washers under the M8 rings then have 40 mm between centres and do not meet. The spare block slot takes taps 8 and 10 between them (its feed lugs are narrow), taps 12 and 14 stay empty.</figcaption>
 </figure>
 <div class="tw"><table><thead><tr><th>Supply tail</th><th>Where</th><th class="n">Tap</th><th class="n">Rise</th><th class="n">Along</th><th class="n">Path</th></tr></thead><tbody>@@PSUS4@@</tbody></table></div>
 <p><b>Eight 0.50 m battery cables</b>, uncut. The longest path with its 60 mm of slack is @@PMAX4@@ mm (supply 1, on tap 9), which leaves @@SPARE4@@ mm, about what the six-supply layout has: lay that cable in place before drilling the taps.</p>
 <div class="tw"><table><thead><tr><th>What changes for a demo pod</th><th class="n">Amount</th></tr></thead><tbody>
  <tr><td>Battery cables 0.50 m</td><td class="n">8</td></tr>
  <tr><td>Wide M6 washers (18 mm) with spring washers, at the bar and at the supply studs</td><td class="n">16</td></tr>
  <tr><td>Current in the copper bars, all nodes at 120 W</td><td class="n">about 130 A</td></tr>
  <tr><td>Current per supply, four sharing</td><td class="n">about 33 A</td></tr>
  <tr><td>Current per block feed</td><td class="n">about 21 A</td></tr>
 </tbody></table></div>
</section>

<section>
 <h2>Sheet 4 - The sleeve</h2>
 <figure>
  <div class="draw">@@SLEEVE@@</div>
  <figcaption>Cross-section at a tap. A channel deep enough that lug and screw head stay below the wall tops, and a lid that closes it: with the lid on, nothing conductive is exposed from any side; with the lid off, a tool laid across the sleeve still rests on plastic.</figcaption>
 </figure>
 <ul>
  <li>Print each bar's sleeve in two halves of 150 mm with the joint between taps 7 and 8, so it fits a 256 mm bed.</li>
  <li>Keep the wall towards the centre bar full height along the whole length; notch only the outer wall, 13.5 mm wide at each tap, for the cable. The model is mech/busbar/busbar_sleeve.py: two halves and two lids per bar, with a flange and two holes per half to mount it.</li>
  <li>Close both ends of the channel. The bar is held by its own taps' friction and the end walls, not by glue.</li>
  <li>Hang both sleeves from the centre bar with one printed saddle near each end. Its shape waits for the centre bar's real section.</li>
  <li>Give each block bar end in the lane a push-on cap that covers the lug and its screw.</li>
  <li>Same material question as the frames: PETG in the fluid is untested. These sleeves sit above the liquid but will be wetted.</li>
 </ul>
</section>

<section>
 <h2>Measure before cutting copper</h2>
 <ol>
  <li><b>The centre bar.</b> Width, thickness, how far it reaches down, whether it lifts out, and whether it is metal. It sets the bar height and the saddle.</li>
  <li><b>Head room.</b> The bars sit at 430 to 445 mm, the lid closes at 475. Check the lid and the network plugs on the infra frames against a 23 mm wide, 37 mm high sleeve over each row of infra frames.</li>
  <li><b>Supply orientation.</b> Terminal end towards the centre, output studs up. The mains lands on the same end, lower down: route it down and outwards, away from the 48 V tails.</li>
  <li><b>Feed into the block bars.</b> The feed lug now sits inside the infra frame, on a tapped M4 hole 24 mm from its outer face: the minus lug from above, the plus lug from below. The channel is 10.4 mm wide and the 16 mm2 lug's palm does not fit it, so the printed infra frames get a small cutout by hand at the feed hole and the lug comes in from the inside of the infra frame (decided 5 Dec 2026). Infra frames printed from now on have the two slots (mech/frame/infra_frame.py: 14 mm wide at 24 mm from the outer face, through the channel's inner wall, over the minus bar and under the plus bar); the ones already printed are cut to match. Check that a 16 mm2 cable can leave the plus bar downwards and turn out to the lane, and that the open channel ends (12.9 mm deep) need no plug.</li>
  <li><b>Unit taps.</b> The channel is 10.4 mm wide between the lips, so the ring lug's palm must be 10 mm or less. The plus lug has about 5 mm under the bar before the board's edge tab.</li>
  <li><b>Aluminium to tinned copper lugs.</b> Tinned lugs, a spring washer under every screw, threads cut in the bar; fine under oil, but check the first joints after a week of load.</li>
  <li><b>The battery cables.</b> 12 mm outside, M8 rings 16 mm wide (measured 5 Dec 2026). They go on M6 at the bar and at the supply studs with a wide M6 washer (18 mm, DIN 9021) and a spring washer: centre the ring before tightening. At 20 mm pitch two rings are 4 mm apart. Their cross-section is not read off yet: each carries 62.5 A at full load, so 16 mm2 or more.</li>
  <li><b>What sits in the supply tails.</b> The fuse per supply and the ideal-diode stage, if they come, go in these tails. A 0.50 m cable has no length to spare for them on the lower supplies.</li>
 </ol>
 <p class="sub">Sources: the pod layout page (tank 788 x 664.5, rows, strip, six supplies), the frame model (bar channels at 7.7 mm from the plane-side face), the plane carrier generator (unit and plug positions) and the CB3000 sheet (287 x 185 x 70, M6 output studs). Generated by mech/pod-layout/busbar_cabling.py. Nothing here has been tried on parts.</p>
</section>
</main>
</body>
</html>
'''

if __name__ == '__main__':
    main()
