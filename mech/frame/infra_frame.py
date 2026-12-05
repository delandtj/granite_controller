# Infra frame generator: run with  freecadcmd infra_frame.py
#
# Builds InfraFrame.FCStd from Frame.FCStd: the same rails, legs, dovetails and
# bus bar holes as a node frame, but 36 mm deep and fitted for the block switch
# and the plane core (pp-48-core-fd, 68 x 72). The controller is not in this
# frame: it is on the plane carrier (plane_carrier.py).
#
# Frame axes (the same as Frame.FCStd): x across (0 = bus bar side), y = stacking
# direction (0 = back, the side that lies on the print bed), z = the frame's own
# height axis.
#
# IN THE TANK THE FRAMES STAND WITH FRAME z POINTING DOWN (checked on printed
# parts, 2026-11-19: a frame seated on the dovetails of its neighbours has
# frame z = 0 at the top). The first infra frame was laid out with frame z up
# and came out upside down.
#
# The numbers below are in LAYOUT axes, which are the tank's: lx across, lz up,
#   frame_x = W - lx      frame_z = H - lz      (y is the same)
# so in layout axes the bus bar side is at lx = W. turn() does the conversion;
# the CHK lines print frame axes.
#
# The core faces the BACK of the frame (-y), so that its two ribbon plugs for
# unit 1 point to the bus bar side, where the plane carrier is:
#   lx = CORE_X0 + board_x      lz = CORE_ZTOP - board_y
# Its parts side is towards y = 0, its ribbon headers towards the front.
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

# switch: Sodola SL902-SWTGW218AS, taken as 160 x 90 x 25, ports up
SW_W, SW_H, SW_T = 160.0, 90.0, 25.0
SW_Z = 99.5           # underside of the switch (lz)
SW_Y = 5.5            # back of the switch (just in front of the band)
SHELF_T = 4.0

# core: 68 x 72, holes 4 mm in from each corner
CORE_X0, CORE_ZTOP = 100.0, 93.5     # lx of board x = 0, lz of board y = 0. The board is 48 mm in from the bus bar
                                      # side: at 18 mm the two ribbon plugs for unit 1 ran into that side's bar
CORE_YF = 14.0                        # parts side of the board (it faces the back)
CORE_W, CORE_H = 68.0, 72.0

# The core is mounted like the boards on the plane carrier (plane_carrier.py), no screws:
# standoffs with a pin through the 3.2 mm board holes, and clips over the top and bottom edge.
# Pin and clip numbers are the carrier's (2.0 mm posts with root fillets: 1.2 mm posts broke off).
SO_D, PIN_D, PIN_H = 9.0, 2.9, 2.6            # standoff, pin, pin length (board 1.6 + 1)
CLIP_T, CLIP_W, CLIP_GAP, CLIP_NOSE, CLIP_ROOT = 2.0, 8.0, 0.3, 0.9, 1.5
CORE_CLIPS = (12.0, 48.0)     # start of each clip along board x, on both edges: clear of the standoffs
                              # (x 4 and 64) and of the XT30 plug (x 31.3..45.7, bottom edge)
CLIP_SLOT = 1.5               # relief in the underside of the shelf behind the top clips, so they can bend

# The tails (dovetail tenons) on the legs come from Frame.FCStd, thinned there for PETG
# (Params tail_clr, tools/tail_clr.py): 0.30 per side in a node frame's groove.

# cooler of the first node frame, in FRAME axes: centre of the chip, half width of the pocket
# (cooler base 90 x 90 plus 1 mm around), and how deep it reaches into the infra frame's front
COOLER_X, COOLER_Z, COOLER_HALF, COOLER_POCKET = 116.21, 100.25, 46.0, 6.0
BAR_T = 5.0           # thickness of the back bars (same as the bands)

# 48 V feed lugs (mech/pod-layout/busbar_cabling.py): the block's bars lie wholly inside the block and
# are fed here, on a tapped M4 hole FEED_Y from the back. A 16 mm2 lug is wider than the 10.4 mm
# channel, so it comes in from the inside of the frame through a slot in the channel's inner wall:
# over the minus bar (open towards low z) and under the plus bar. FRAME axes.
FEED_Y, FEED_W = 24.0, 14.0          # centre of the slots along y, and their width
FEED_X = (12.5, 16.5)                # through the inner wall (x 12.9 .. 16)
FEED_NEG_Z = (104.0, 110.5)          # the wall's 2 mm lip and 3.5 mm beside the bar (z 107 .. 117), down to the shelf top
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
    shelf_bot = SW_Z - SHELF_T
    # shelf under the switch (with a relief behind each top clip of the core), back rib and two front lips
    shelf = box(band, W - band, 0, DEPTH, shelf_bot, SW_Z)
    for bx in CORE_CLIPS:
        shelf = shelf.cut(box(CORE_X0 + bx - 0.5, CORE_X0 + bx + CLIP_W + 0.5, BAR_T, DEPTH + 1, shelf_bot - 1, shelf_bot + CLIP_SLOT))
    add.append(shelf)
    add.append(box(band, W - band, 0, BAR_T, SW_Z, SW_Z + 8))
    for x0 in (30.0, W - 60.0):
        add.append(box(x0, x0 + 30, SW_Y + SW_T + 0.5, SW_Y + SW_T + 3.5, SW_Z, SW_Z + 3))
    # two back bars that carry the core standoffs, from the lower band to the shelf
    core_holes = [(CORE_X0 + bx, CORE_ZTOP - by) for bx in (4.0, 64.0) for by in (4.0, 68.0)]
    for bx in (4.0, 64.0):
        add.append(box(CORE_X0 + bx - 5, CORE_X0 + bx + 5, 0, BAR_T, 20.0, shelf_bot))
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
        sh.rotate(V(W / 2.0, 0, H / 2.0), V(0, 1, 0), 180)
        return sh

    add = [turn(s) for s in add]
    cut = [turn(s) for s in cut]

    shape = base
    for s in add:
        shape = shape.fuse(s)
    for s in cut:
        shape = shape.cut(s)
    # pocket in the front for the first node's cooler: a tall cooler (Dynatron K129, 26.5 mm)
    # stands up to 5.2 mm proud of the node frame's rail back and reaches in here (frame axes)
    shape = shape.cut(box(COOLER_X - COOLER_HALF, COOLER_X + COOLER_HALF, DEPTH - COOLER_POCKET, DEPTH + 1,
                          COOLER_Z - COOLER_HALF, COOLER_Z + COOLER_HALF))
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

    yb = CORE_YF + 1.6                 # ribbon header side of the core
    core = box(CORE_X0, CORE_X0 + CORE_W, CORE_YF, yb, CORE_ZTOP - CORE_H, CORE_ZTOP)
    for (x, z) in core_holes:
        core = core.cut(cyl(x, z, CORE_YF - 1, yb + 1, 3.2))      # the pins go through these
    refs = {
        "Switch": box((W - SW_W) / 2, (W + SW_W) / 2, SW_Y, SW_Y + SW_T, SW_Z, SW_Z + SW_H),
        "Core": core,
        # connector envelopes from the board files (courtyards), with the plug that goes on them
        "Core_J2_link_plug": box(CORE_X0 - 15, CORE_X0 + 8.4, yb, yb + 7.5, CORE_ZTOP - 36.8, CORE_ZTOP - 28.2),
        "Core_J3_link_plug": box(CORE_X0 + 57.7, CORE_X0 + 85, yb, yb + 7.5, CORE_ZTOP - 36.8, CORE_ZTOP - 28.2),
        "Core_J301_chain_plug": box(CORE_X0 + 57.7, CORE_X0 + 85, yb, yb + 7.5, CORE_ZTOP - 59.6, CORE_ZTOP - 40.8),
        "Core_XT30_plug": box(CORE_X0 + 31.3, CORE_X0 + 45.7, CORE_YF - 6.9, CORE_YF, CORE_ZTOP - 72.4 - 20, CORE_ZTOP - 56.5),
        "Core_C1_cap": box(CORE_X0 + 16.2, CORE_X0 + 28.8, CORE_YF - 10.9, CORE_YF, CORE_ZTOP - 54.8, CORE_ZTOP - 44.0),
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
    # the STEP file is in tank axes (z up), so its origin is the corner diagonally opposite the
    # frame-axes origin on the x-z face. InfraFrame.FCStd stays in frame axes: other scripts read it.
    st = doc.addObject("Part::Feature", "InfraFrame_step")
    tm = App.Matrix()
    tm.A11, tm.A14, tm.A33, tm.A34 = -1.0, W, -1.0, H      # x -> W - x, z -> H - z
    st.Shape = shape.transformGeometry(tm)
    doc.recompute()
    Import.export([st], HERE + "InfraFrame.step")
    doc.removeObject("InfraFrame_step")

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
