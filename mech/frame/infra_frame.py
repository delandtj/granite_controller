# Infra frame generator: run with  freecadcmd infra_frame.py
#
# Builds InfraFrame.FCStd from Frame.FCStd: the same rails, legs, dovetails and
# bus bar holes as a node frame, but 36 mm deep and fitted for the bare board of the block switch
# and the plane core (pp-48-core-fd, 68 x 72). The controller is not in this
# frame: it is on the plane carrier (plane_carrier.py).
#
# Frame axes (the same as Frame.FCStd): x across (0 = bus bar side), y = stacking
# direction (0 = back, the side that lies on the print bed), z = the frame's own
# height axis.
#
# Since the first block in the aquarium (2026-12-21) the block stands with
# FRAME z POINTING UP: the whole block is the model turned half a turn about x
# (before, 2026-11-19 to 12-21, frame z pointed down). The switch is on top.
#
# The numbers below are in LAYOUT axes: lx across with the bus bar side at
# lx = W, lz up,
#   frame_x = W - lx      frame_z = lz      (y is the same)
# turn() does the conversion (a mirror across x: every added part is a box,
# cylinder or a prism symmetric in x, and the core is placed so that it is
# not mirrored, see below); the CHK lines print frame axes.
#
# The core faces the FRONT of the frame (+y, towards node 1), so that its two
# ribbon plugs for unit 1 point to the bus bar side, where the plane carrier
# is, with its XT30 at the bottom edge:
#   lx = CORE_X0 + board_x      lz = CORE_ZTOP - board_y
# Its ribbon headers are towards y = 0 (the back band), its parts side
# towards the front. It sits on standoffs from the back with pins through its
# holes, clips over its top and bottom edge (barbs on the parts side).
#
# The added parts are plain solids fused onto the parametric frame body, so
# after changing a number below (or the Params sheet of Frame.FCStd) run this
# script again; InfraFrame.FCStd is overwritten.

import os
import FreeCAD as App
import Part
import Mesh
import MeshPart
import Import

HERE = os.path.dirname(os.path.abspath(__file__)) + "/"
V = App.Vector

DEPTH = 36.0          # frame depth (rail + legs), node frames are 41.6

# switch: the bare board of a Sodola SL902-SWTGW218AS (PCB-SWTG018AS), out of its case since
# 2026-12-23, ports up, parts to the front. Board axes: x right, y up seen from the front, from
# the bottom left corner:  lx = SW_X0 + board_x   lz = SW_Z0 + board_y
# The pins are proven by a test print (tools/switch_pin_test.py), the edges are read off a photo
# (+-0.5 mm), which is why the edge clips have a bigger gap and barb than the core's.
SW_W, SW_H, SW_T = 147.4, 80.0, 1.55
SW_X0, SW_Z0 = 34.3, 104.0           # centred across the frame
SW_HOLES = [(3.82, 32.36), (103.35, 4.18), (143.23, 58.85)]      # 3.4 mm
SW_SO, SW_SO_D, SW_PIN_D = 3.0, 6.0, 3.1                         # standoff height (user), diameter, pin
SW_ALL = 16.0                        # solder pins to the top of the jacks, just under (user)
SW_CAP_H = 13.0                      # C165 above the board, just under (user); C150 taken the same
# Clips for this board. A post on a 3 mm standoff would be too short to bend, so each post stands
# on the end of an arm that lies flat on the bed, along the board edge, and bends in its plane.
ARM_T, SWC_T, SWC_W, SWC_GAP, SWC_NOSE = 2.2, 3.0, 8.0, 0.7, 1.7
CROSS_Z = (104.3, 116.0)             # cross bar behind the lower part of the board

# core: 68 x 72, holes 4 mm in from each corner
CORE_X0, CORE_ZTOP = 100.0, 93.5     # lx of board x = 0, lz of board y = 0. The board is 48 mm in from the bus bar
                                      # side: at 18 mm the two ribbon plugs for unit 1 ran into that side's bar
CORE_YF = 14.0                        # header side of the board (it faces the back), on the standoffs
CORE_W, CORE_H = 68.0, 72.0

# The core is mounted like the boards on the plane carrier (plane_carrier.py), no screws:
# standoffs with a pin through the 3.2 mm board holes, and clips over the top and bottom edge.
# Pin and clip numbers are the carrier's (2.0 mm posts with root fillets: 1.2 mm posts broke off).
SO_D, PIN_D, PIN_H = 9.0, 2.9, 2.6            # standoff, pin, pin length (board 1.6 + 1)
CLIP_T, CLIP_W, CLIP_GAP, CLIP_NOSE, CLIP_ROOT = 2.0, 8.0, 0.3, 0.9, 1.5
CORE_CLIPS = (12.0, 48.0)     # start of each clip along board x, on both edges: clear of the standoffs
                              # (x 4 and 64) and of the XT30 plug (x 31.3..45.7, bottom edge)

# The tails (dovetail tenons) on the legs come from Frame.FCStd, thinned there for PETG
# (Params tail_clr, tools/tail_clr.py): 0.30 per side in a node frame's groove.

# cooler of the first node frame, in FRAME axes, for the clash check: centre of the chip, half width,
# and the most a 90 x 90 cooler can stand proud of the rail back between two nodes
COOLER_X, COOLER_Z, COOLER_HALF, COOLER_PROUD = 116.21, 100.25, 45.0, 8.7
BAR_T = 5.0           # thickness of the back bars (same as the bands)

# 48 V feed lugs (mech/pod-layout/busbar_cabling.py): the block's bars lie wholly inside the block and
# are fed here, on a tapped M4 hole FEED_Y from the back. A 16 mm2 lug is wider than the 10.4 mm
# channel, so it comes in from the inside of the frame through a slot in the channel's inner wall:
# over the minus bar (open towards low z) and under the plus bar. FRAME axes.
FEED_Y, FEED_W = 24.0, 14.0          # centre of the slots along y, and their width
FEED_X = (12.5, 16.5)                # through the inner wall (x 12.9 .. 16)
FEED_NEG_Z = (104.0, 110.5)          # the wall's 2 mm lip and 3.5 mm beside the bar (z 107 .. 117)
FEED_POS_Z = (131.5, 138.0)          # the same under the plus bar (z 125 .. 135)


def box(x0, x1, y0, y1, z0, z1):
    return Part.makeBox(x1 - x0, y1 - y0, z1 - z0, V(x0, y0, z0))


def cyl(x, z, y0, y1, d):
    return Part.makeCylinder(d / 2.0, y1 - y0, V(x, y0, z), V(0, 1, 0))


def prism_zy(pts, x0, x1):
    w = Part.makePolygon([V(x0, y, z) for (y, z) in pts] + [V(x0, pts[0][0], pts[0][1])])
    return Part.Face(w).extrude(V(x1 - x0, 0, 0))


def clip(sz, x0, ze):
    """Clip on a core edge at lz = ze (sz = -1: the board is above it, 1: below it), layout axes.
    A post along y from a foot on the bed, with a barb over the board's front face; the barb's
    two faces are 30 degrees off the post, so it prints without supports (as on the carrier)."""
    x1 = x0 + CLIP_W
    zin = ze + sz * CLIP_GAP                   # inner face of the post
    zo = zin + sz * CLIP_T                     # outer face
    h = CLIP_NOSE * 1.7320508
    yb = CORE_YF + 1.6 + 0.2                   # underside of the barb: 0.2 over the board
    r = CLIP_ROOT
    parts = [box(x0, x1, BAR_T, yb + 2 * h + 0.6, min(zin, zo), max(zin, zo)),
             prism_zy([(yb, zin), (yb + h, zin - sz * CLIP_NOSE), (yb + 2 * h, zin)], x0, x1),
             prism_zy([(BAR_T, zin), (BAR_T, zin - sz * r), (BAR_T + r, zin)], x0, x1),
             prism_zy([(BAR_T, zo), (BAR_T, zo + sz * r), (BAR_T + r, zo)], x0, x1),
             box(x0 - 1, x1 + 1, 0, BAR_T, min(zin - sz * (r + 4), zo + sz * (r + 4)), max(zin - sz * (r + 4), zo + sz * (r + 4)))]
    s = parts[0]
    for p in parts[1:]:
        s = s.fuse(p)
    return s


def prism_xy(pts, z0, z1):
    w = Part.makePolygon([V(x, y, z0) for (x, y) in pts] + [V(pts[0][0], pts[0][1], z0)])
    return Part.Face(w).extrude(V(0, 0, z1 - z0))


def sw_clip(edge, c, root):
    """Switch board clip on edge "bottom", "left" or "right", layout axes. c: centre of the clip along
    the edge, root: where its arm meets the frame. The barb's holding face meets the board edge
    0.2 above the board at the nominal gap; both faces are 30 degrees off the post."""
    e = {"bottom": SW_Z0, "left": SW_X0, "right": SW_X0 + SW_W}[edge]
    o = 1 if edge == "right" else -1           # outwards from the board
    ei, eo, ea = e + o * SWC_GAP, e + o * (SWC_GAP + SWC_T), e + o * (SWC_GAP + SWC_T - ARM_T)
    h = SWC_NOSE * 1.7320508
    yb = BAR_T + SW_SO + SW_T + 0.2 - SWC_GAP * 1.7320508
    a0, a1 = c - SWC_W / 2, c + SWC_W / 2
    arm = (min(a0, root), max(a1, root))
    tri = [(yb, ei), (yb + h, ei - o * SWC_NOSE), (yb + 2 * h, ei)]
    if edge == "bottom":
        s = box(a0, a1, 0, yb + 2 * h + 0.6, min(ei, eo), max(ei, eo))
        s = s.fuse(prism_zy(tri, a0, a1))
        return s.fuse(box(arm[0], arm[1], 0, BAR_T, min(ea, eo), max(ea, eo)))
    s = box(min(ei, eo), max(ei, eo), 0, yb + 2 * h + 0.6, a0, a1)
    s = s.fuse(prism_xy([(x, y) for (y, x) in tri], a0, a1))
    return s.fuse(box(min(ea, eo), max(ea, eo), 0, BAR_T, arm[0], arm[1]))


def build():
    src = App.openDocument(HERE + "Frame.FCStd")
    sh = src.getObject("Params")
    sh.set("B18", str(DEPTH))                      # pitch
    for n in ("Standoffs", "PilotHoles"):
        src.getObject(n).Suppressed = True
    src.recompute()
    bad = [o.Name for o in src.Objects if "Invalid" in o.State]
    base = src.getObject("FrameBody").Shape.copy()
    W = float(sh.get("frame_w"))
    H = float(sh.get("frame_h"))
    band = float(sh.get("band"))
    # flood openings: the node frame's slicer modifier boxes (walls 0), the rails are the same here
    flood = [o.Shape.copy() for o in src.getObject("FloodModifiers").Links]
    App.closeDocument(src.Name)                    # never saved: Frame.FCStd stays as it is

    add = []
    # cross bar behind the lower part of the switch board; between the core's two bars it reaches
    # down to the feet of the core's top clips
    add.append(box(band, W - band, 0, BAR_T, *CROSS_Z))
    add.append(box(CORE_X0 - 1, CORE_X0 + CORE_W + 1, 0, BAR_T, 90.0, CROSS_Z[0]))
    # upright bars behind H1 and H3, up into the top band, clear of the clip arms beside the board
    top = H - 25.0
    add.append(box(SW_X0 + 0.3, SW_X0 + 11, 0, BAR_T, CROSS_Z[0], top))
    add.append(box(SW_X0 + SW_W - 11, SW_X0 + SW_W - 0.3, 0, BAR_T, CROSS_Z[0], top))
    for bx, by in SW_HOLES:
        x, z, yb = SW_X0 + bx, SW_Z0 + by, BAR_T + SW_SO
        add.append(cyl(x, z, 0, yb, SW_SO_D))
        add.append(cyl(x, z, yb, yb + PIN_H - 0.5, SW_PIN_D))
        add.append(Part.makeCone(SW_PIN_D / 2, SW_PIN_D / 2 - 0.5, 0.5, V(x, yb + PIN_H - 0.5, z), V(0, 1, 0)))
    # clips: two on the bottom edge on arms from one shared root, one on each side edge
    zo = SW_Z0 - SWC_GAP - SWC_T
    add.append(box(67.0, 73.0, 0, BAR_T, zo, CROSS_Z[0]))
    add.append(sw_clip("bottom", 48.5, 68.0))
    add.append(sw_clip("bottom", 92.0, 72.0))
    xl, xr = SW_X0 - SWC_GAP - SWC_T, SW_X0 + SW_W + SWC_GAP + SWC_T
    add.append(box(xl, SW_X0 + 1, 0, BAR_T, 146.0, 152.0))
    add.append(sw_clip("left", SW_Z0 + 22.0, 147.0))
    add.append(box(SW_X0 + SW_W - 1, xr, 0, BAR_T, 142.0, 148.0))
    add.append(sw_clip("right", SW_Z0 + 66.5, 147.0))
    # two back bars that carry the core standoffs, from the lower band to the cross bar
    core_holes = [(CORE_X0 + bx, CORE_ZTOP - by) for bx in (4.0, 64.0) for by in (4.0, 68.0)]
    for bx in (4.0, 64.0):
        add.append(box(CORE_X0 + bx - 5, CORE_X0 + bx + 5, 0, BAR_T, 20.0, CROSS_Z[0] + 1))
    cut = []
    for (x, z) in core_holes:
        add.append(cyl(x, z, 0, CORE_YF, SO_D))
        add.append(cyl(x, z, CORE_YF, CORE_YF + PIN_H - 0.5, PIN_D))
        add.append(Part.makeCone(PIN_D / 2, PIN_D / 2 - 0.5, 0.5, V(x, CORE_YF + PIN_H - 0.5, z), V(0, 1, 0)))
    # clips over the bottom and the top edge of the core, each on a foot that lies on the bed
    for bx in CORE_CLIPS:
        add.append(clip(-1, CORE_X0 + bx, CORE_ZTOP - CORE_H))
        add.append(clip(1, CORE_X0 + bx, CORE_ZTOP))

    # layout axes -> frame axes
    def turn(sh):
        return sh.mirror(V(W / 2.0, 0, 0), V(1, 0, 0))

    add = [turn(s) for s in add]
    cut = [turn(s) for s in cut]

    shape = base
    for s in add:
        shape = shape.fuse(s)
    for s in cut:
        shape = shape.cut(s)
    # slots for the two feed lugs in the inner wall of the bar channels
    before = shape.Volume
    for z0, z1 in (FEED_NEG_Z, FEED_POS_Z):
        shape = shape.cut(box(FEED_X[0], FEED_X[1], FEED_Y - FEED_W / 2, FEED_Y + FEED_W / 2, z0, z1))
    print("CHK feed slots removed %.0f mm3 (2 x %.1f x %.0f x %.1f of wall is %.0f)" % (
        before - shape.Volume, 3.1, FEED_W, 5.5, 2 * 3.1 * FEED_W * 5.5))
    # zip tie recess across the top of the tenons (as on the node frame, see tools/tie_slots.py):
    # the tie that locks this frame into the first node frame lies flush with the top of the legs
    for tx in (0.0, 200.0):
        shape = shape.cut(box(tx, tx + 16.0, DEPTH + 0.9, DEPTH + 5.3, -1.0, 1.6))
    shape = shape.removeSplitter()

    yb = CORE_YF + 1.6                 # parts side of the core (front)
    core = box(CORE_X0, CORE_X0 + CORE_W, CORE_YF, yb, CORE_ZTOP - CORE_H, CORE_ZTOP)
    for (x, z) in core_holes:
        core = core.cut(cyl(x, z, CORE_YF - 1, yb + 1, 3.2))      # the pins go through these
    sx, sz, sb = SW_X0, SW_Z0, BAR_T + SW_SO             # switch board corner and its back face
    sf = sb + SW_T
    switch = box(sx, sx + SW_W, sb, sf, sz, sz + SW_H)
    for bx, by in SW_HOLES:
        switch = switch.cut(cyl(sx + bx, sz + by, sb - 1, sf + 1, 3.4))
    # the jacks' front assumes solder pins of 1 mm, the worst case for the room to node 1's cooler
    jf = sb - 1.0 + SW_ALL
    refs = {
        "Switch": switch,
        "Switch_jacks": box(sx + 18.5, sx + 136.5, sf, jf, sz + 72.0, sz + 86.5),
        "Switch_SFP": box(sx, sx + 16.0, sf, jf, sz + 38.5, sz + 89.0),
        "Switch_DC_jack": box(sx + 137.0, sx + SW_W + 1.0, sf, jf, sz + 71.7, sz + 88.0),
        "Switch_magnetics": box(sx + 17.0, sx + 134.5, sf, sf + 7.0, sz + 56.0, sz + 70.5),
        "Switch_heatsinks": box(sx + 38.0, sx + 114.5, sf, sf + 10.0, sz + 30.5, sz + 47.5),
        "Switch_cap_C165": cyl(sx + 34.0, sz + 5.5, sf, sf + SW_CAP_H, 10.0),
        "Switch_cap_C150": cyl(sx + 133.0, sz + 46.7, sf, sf + SW_CAP_H, 10.0),
        "Switch_reset": box(sx + 131.5, sx + 140.5, sf, sf + 6.0, sz - 2.5, sz + 6.0),
        "Core": core,
        # connector envelopes from the board files (courtyards), with the plug that goes on them
        # ribbon plugs on the header side (back), XT30 and C1 on the parts side (front)
        "Core_J2_link_plug": box(CORE_X0 - 15, CORE_X0 + 8.4, CORE_YF - 7.5, CORE_YF, CORE_ZTOP - 36.8, CORE_ZTOP - 28.2),
        "Core_J3_link_plug": box(CORE_X0 + 57.7, CORE_X0 + 85, CORE_YF - 7.5, CORE_YF, CORE_ZTOP - 36.8, CORE_ZTOP - 28.2),
        "Core_J301_chain_plug": box(CORE_X0 + 57.7, CORE_X0 + 85, CORE_YF - 7.5, CORE_YF, CORE_ZTOP - 59.6, CORE_ZTOP - 40.8),
        "Core_XT30_plug": box(CORE_X0 + 31.3, CORE_X0 + 45.7, yb, yb + 6.9, CORE_ZTOP - 72.4 - 20, CORE_ZTOP - 56.5),
        "Core_C1_cap": box(CORE_X0 + 16.2, CORE_X0 + 28.8, yb, yb + 10.9, CORE_ZTOP - 54.8, CORE_ZTOP - 44.0),
    }
    refs = {n: turn(r) for n, r in refs.items()}
    return shape, refs, W, H, bad, flood


def main():
    shape, refs, W, H, bad, flood = build()
    print("CHK recompute problems", bad)
    print("CHK infra frame valid", shape.isValid(), "solids", len(shape.Solids), "bbox", shape.BoundBox, "vol", round(shape.Volume))
    for n, r in refs.items():
        c = shape.common(r).Volume
        others = sum(r.common(o).Volume for m, o in refs.items() if m != n and "Core" not in (n, m))
        print("CHK ref %-22s x %6.1f..%6.1f y %5.1f..%5.1f z %6.1f..%6.1f  clash with frame %.1f  with other parts %.1f" % (
            n, r.BoundBox.XMin, r.BoundBox.XMax, r.BoundBox.YMin, r.BoundBox.YMax, r.BoundBox.ZMin, r.BoundBox.ZMax, c, others))
    cool = box(COOLER_X - COOLER_HALF, COOLER_X + COOLER_HALF, DEPTH - COOLER_PROUD, DEPTH,
               COOLER_Z - COOLER_HALF, COOLER_Z + COOLER_HALF)
    print("CHK node 1 cooler %.1f proud: clash with frame %.1f, with parts %s" % (
        COOLER_PROUD, shape.common(cool).Volume, [(n, round(r.common(cool).Volume, 1)) for n, r in refs.items() if r.common(cool).Volume > 0.01]))
    print("CHK room to that cooler:", ", ".join("%s %.1f" % (n, r.distToShape(cool)[0]) for n, r in
          list(refs.items()) + [("frame", shape)] if n.startswith("Switch") or n == "frame"))
    # the node frame that follows it in the block
    node = App.openDocument(HERE + "Frame.FCStd")
    nxt = node.getObject("FrameBody").Shape.copy()
    App.closeDocument(node.Name)
    nxt.translate(V(0, DEPTH, 0))
    print("CHK clash with the next node frame", round(shape.common(nxt).Volume, 3))

    if os.path.exists(HERE + "InfraFrame.FCStd"):
        os.remove(HERE + "InfraFrame.FCStd")
    doc = App.newDocument("InfraFrame")
    f = doc.addObject("Part::Feature", "InfraFrame")
    f.Shape = shape
    grp = doc.addObject("App::DocumentObjectGroup", "Reference")
    for n, r in refs.items():
        o = doc.addObject("Part::Feature", n)
        o.Shape = r
        grp.addObject(o)
    doc.recompute()
    doc.saveAs(HERE + "InfraFrame.FCStd")
    # the STEP file is in frame axes, which are the tank's (z up) since 2026-12-21
    Import.export([f], HERE + "InfraFrame.step")

    # print orientation: back on the bed, legs up, centred (same as the node frame)
    m = App.Matrix()
    m.rotateX(1.5707963267948966)
    def orient(s):
        s = s.copy()
        s.translate(V(-W / 2, 0, -H / 2))
        return s.transformGeometry(m)

    def mesh(s, name):
        o = doc.addObject("Mesh::Feature", name)
        o.Mesh = MeshPart.meshFromShape(Shape=orient(s), LinearDeflection=0.02, AngularDeflection=0.2, Relative=False)
        return o

    for fl in flood:
        inner = fl.common(Part.makeBox(W, 100, H, V(0, -50, 0)))
        print("CHK flood modifier y %.1f..%.1f z %.1f..%.1f: solid inside %.2f" % (
            fl.BoundBox.YMin, fl.BoundBox.YMax, fl.BoundBox.ZMin, fl.BoundBox.ZMax, shape.common(inner).Volume / inner.Volume))
    mf = mesh(shape, "print_mesh")
    mm = mesh(Part.makeCompound(flood), "flood_modifiers")
    Mesh.export([mf], HERE + "infra_frame.stl")
    Mesh.export([mf], HERE + "infra_frame.3mf")
    Mesh.export([mf, mm], HERE + "infra_frame_flood.3mf")   # set walls 0 on flood_modifiers in the slicer
    doc.removeObject("print_mesh")
    doc.removeObject("flood_modifiers")
    chk = Mesh.Mesh(HERE + "infra_frame.stl")
    print("CHK stl bbox", chk.BoundBox, "vol", round(chk.Volume), "solid", chk.isSolid(), "nonmanifold", chk.hasNonManifolds())

    # scratch export for pictures
    out = os.environ.get("INFRA_VIZ")
    if out:
        objs = [f] + [doc.getObject(n) for n in refs]
        Import.export(objs, out)


main()
