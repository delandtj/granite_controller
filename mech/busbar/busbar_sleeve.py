# Busbar sleeve generator: run with  freecadcmd busbar_sleeve.py
#
# Printed cover for one bar of the pod's main 48 V copper pair (15 x 15 x 300,
# 14 tapped M6 holes 20 mm apart, first at 20 mm from the end; see
# mech/pod-layout/busbar_cabling.py). A bar gets two half sleeves and two lids:
#
#   busbar_sleeve_a   front half, bar x 0 .. 150, taps 1 .. 7
#   busbar_sleeve_b   back half, the mirror image, taps 8 .. 14
#   busbar_sleeve_lid snaps over either half (print 2 per bar)
#   busbar_sleeve_plate_k2plus.step  all eight parts for the pair on one 350 x 350 bed
#
# A half is a channel with one closed end. The bar lies on the floor; the walls
# stand RISE above the bar so lug and screw head stay below their tops. Above
# the bar the channel is LUG_W wide: the supply leads are battery cables with
# M8 rings 16 mm wide (on M6 screws with a wide washer) and a 12 mm jacket. The wall
# on the cable side is notched at every tap, the other wall is full and carries
# a mounting flange with two 4.5 mm holes. One countersunk M4 hole in the floor,
# 40 mm from the bar's end, takes a NYLON screw into a blind M4 hole in the
# underside of the bar; that holds the half on the bar, and the bar joins the
# two halves. The lid's two skirts snap into a groove along both walls and close
# the top of the notches, which leaves a window NOTCH wide and RISE - SKIRT high
# around each cable.
#
# Axes: x along the bar (0 = the bar's front end), y across (0 = outer face of
# the full wall, the cables leave at +y), z up (0 = underside, on the bed).
# Print the halves as modelled and the lid with its plate on the bed; nothing
# needs support.

import os
import FreeCAD as App
import Part
import Mesh
import MeshPart
import Import

HERE = os.path.dirname(os.path.abspath(__file__)) + "/"

# ---- the bar -----------------------------------------------------------------
CU = 15.0            # bar section, square
BAR_L = 300.0
TAP0, TAP_P, NTAP = 20.0, 20.0, 14
TAPS = [TAP0 + i * TAP_P for i in range(NTAP)]

# ---- the sleeve ----------------------------------------------------------------
CLR = 0.3            # around the bar, each side and at the end
FLOOR = 4.0
WALL_I = 2.4         # full wall
WALL_O = 3.2         # notched wall
END = 2.4            # closed end
RISE = 16.0          # walls above the top of the bar: ring 3 + wide washer 2 + spring washer 2 + M6 head 4 + air
NOTCH = 13.5         # opening per tap: the supply leads are 12 mm battery cables
LUG_W = 17.0         # channel width above the bar: the battery cables' M8 rings are 16 wide
JOINT = 0.1          # each half stops this far short of the middle of the bar
FL_W, FL_HOLE = 12.0, 4.5                 # mounting flange and its holes
FL_X = (25.0, 125.0)                      # hole positions from the bar's end
SCREW_X, SCREW_D, CSK_D = 40.0, 4.3, 8.4  # M4 countersunk nylon screw into the bar

CH_W = CU + 2 * CLR                       # 15.6, around the bar
W = WALL_I + LUG_W + WALL_O               # 22.6
YC = WALL_I + LUG_W / 2                   # centre line of the bar and its taps
Z_BAR = FLOOR + CU                        # top of the bar, 19
Z_TOP = Z_BAR + RISE                      # top of the walls, 35
HALF = BAR_L / 2

# ---- the lid and its snap --------------------------------------------------------
LID_T = 2.0
SKIRT = 4.0          # how far the skirts reach down the walls
SK_T = 1.6
SK_CLR = 0.2         # skirt to wall, each side
RIDGE = 0.5          # height of the snap ridge on the skirt
RIDGE_Z = 2.5        # ridge centre below the top of the walls
GROOVE_D, GROOVE_H = 0.6, 1.4

PLATE = 350          # bed of the Creality K2 Plus, for busbar_sleeve_plate_k2plus.step


def box(x0, x1, y0, y1, z0, z1):
    return Part.makeBox(x1 - x0, y1 - y0, z1 - z0, App.Vector(x0, y0, z0))


def vcyl(d, x, y, z0, z1):
    return Part.makeCylinder(d / 2.0, z1 - z0, App.Vector(x, y, z0))


def half_a():
    x0, x1 = -(CLR + END), HALF - JOINT
    s = box(x0, x1, 0, W, 0, Z_TOP)
    s = s.fuse(box(x0, x1, -FL_W, 0, 0, FLOOR))
    # the channel, open at the joint end: snug around the bar, wider above it for the rings
    s = s.cut(box(-CLR, x1 + 1, YC - CH_W / 2, YC + CH_W / 2, FLOOR, Z_TOP + 1))
    s = s.cut(box(-CLR, x1 + 1, WALL_I, WALL_I + LUG_W, Z_BAR, Z_TOP + 1))
    # one notch per tap in the cable-side wall, from the top of the bar up
    for t in TAPS:
        if t < HALF:
            s = s.cut(box(t - NOTCH / 2, t + NOTCH / 2, WALL_I + LUG_W - 0.1, W + 1, Z_BAR, Z_TOP + 1))
    # snap grooves along both outer faces
    zg = Z_TOP - RIDGE_Z
    s = s.cut(box(x0 - 1, x1 + 1, -1, GROOVE_D, zg - GROOVE_H / 2, zg + GROOVE_H / 2))
    s = s.cut(box(x0 - 1, x1 + 1, W - GROOVE_D, W + 1, zg - GROOVE_H / 2, zg + GROOVE_H / 2))
    # screw into the underside of the bar, head sunk into the floor
    yc = YC
    s = s.cut(vcyl(SCREW_D, SCREW_X, yc, -1, FLOOR + 1))
    s = s.cut(Part.makeCone(CSK_D / 2.0, SCREW_D / 2.0, (CSK_D - SCREW_D) / 2.0, App.Vector(SCREW_X, yc, 0)))
    # flange holes
    for fx in FL_X:
        s = s.cut(vcyl(FL_HOLE, fx, -FL_W / 2, -1, FLOOR + 1))
    return s.removeSplitter()


def half_b():
    m = App.Matrix()
    m.A11 = -1.0
    m.A14 = BAR_L                      # x -> 300 - x
    return half_a().transformGeometry(m)


def lid():
    # modelled in place on half a; profile in the y-z plane, pushed along x
    x0, x1 = -(CLR + END), HALF - JOINT
    yo0, yo1 = -(SK_CLR + SK_T), W + SK_CLR + SK_T
    s = box(x0, x1, yo0, yo1, Z_TOP, Z_TOP + LID_T)
    s = s.fuse(box(x0, x1, yo0, -SK_CLR, Z_TOP - SKIRT, Z_TOP))
    s = s.fuse(box(x0, x1, W + SK_CLR, yo1, Z_TOP - SKIRT, Z_TOP))
    zr = Z_TOP - RIDGE_Z
    for yf, sgn in ((-SK_CLR, 1.0), (W + SK_CLR, -1.0)):
        pts = [App.Vector(x0, yf, zr - RIDGE), App.Vector(x0, yf + sgn * RIDGE, zr), App.Vector(x0, yf, zr + RIDGE)]
        tri = Part.Face(Part.makePolygon(pts + [pts[0]])).extrude(App.Vector(x1 - x0, 0, 0))
        s = s.fuse(tri)
    return s.removeSplitter()


def bar():
    s = box(0, BAR_L, YC - CU / 2, YC + CU / 2, FLOOR, Z_BAR)
    yc = YC
    for t in TAPS:
        s = s.cut(vcyl(5.0, t, yc, FLOOR - 1, Z_BAR + 1))
    return s


def export_print(shape, name, flip=False):
    # as printed: lowest face on z = 0; the lid is turned plate down
    p = shape.copy()
    if flip:
        p.rotate(App.Vector(0, 0, 0), App.Vector(1, 0, 0), 180)
    bb = p.BoundBox
    p.translate(App.Vector(-bb.XMin, -bb.YMin, -bb.ZMin))
    mesh = MeshPart.meshFromShape(Shape=p, LinearDeflection=0.02, AngularDeflection=0.2, Relative=False)
    doc = App.ActiveDocument
    mf = doc.addObject("Mesh::Feature", name + "_mesh")
    mf.Mesh = mesh
    Mesh.export([mf], HERE + name + ".stl")
    Mesh.export([mf], HERE + name + ".3mf")
    po = doc.addObject("Part::Feature", name + "_print")
    po.Shape = p
    Import.export([po], HERE + name + ".step")
    chk = Mesh.Mesh(HERE + name + ".stl")
    bb = p.BoundBox
    print("%-18s %6.1f x %5.1f x %5.1f  %6.1f cm3  solid %s  stl ok %s" % (
        name, bb.XLength, bb.YLength, bb.ZLength, p.Volume / 1000.0,
        p.isValid() and len(p.Solids) == 1, chk.isSolid() and not chk.hasNonManifolds()))
    doc.removeObject(mf.Name)
    doc.removeObject(po.Name)
    return p


def plate(pa, pb, pl):
    # everything for the copper pair on one bed (Creality K2 Plus, 350 x 350): two columns,
    # each two halves and two lids, as printed, GAP apart
    doc = App.ActiveDocument
    objs, GAP = [], 8.0
    for col, hs in ((0, pa), (1, pb)):
        y = 0.0
        for i, src in enumerate((hs, hs, pl, pl)):
            s = src.copy()
            s.translate(App.Vector(col * (hs.BoundBox.XLength + GAP), y, 0))
            y += src.BoundBox.YLength + GAP
            o = doc.addObject("Part::Feature", "%s_%d" % (("SleeveA", "SleeveB")[col] if i < 2 else "Lid%s" % "AB"[col], i % 2 + 1))
            o.Shape = s
            objs.append(o)
    doc.recompute()
    bb = Part.makeCompound([o.Shape for o in objs]).BoundBox
    assert bb.XLength <= PLATE - 20 and bb.YLength <= PLATE - 20
    for i, a in enumerate(objs):
        for b in objs[i + 1:]:
            assert a.Shape.distToShape(b.Shape)[0] >= GAP - 1e-6
    Import.export(objs, HERE + "busbar_sleeve_plate_k2plus.step")
    print("plate: %d parts, %.1f x %.1f x %.1f on a %d bed" % (len(objs), bb.XLength, bb.YLength, bb.ZLength, PLATE))
    for o in objs:
        doc.removeObject(o.Name)


def main():
    doc = App.newDocument("BusbarSleeve")
    a, b, l = half_a(), half_b(), lid()
    m = App.Matrix()
    m.A11 = -1.0
    m.A14 = BAR_L
    lb = l.transformGeometry(m)
    cu = bar()
    # nothing may touch the bar or its neighbour
    for nm, s in (("a", a), ("b", b), ("lid", l), ("lid b", lb)):
        assert s.common(cu).Volume < 1e-6, nm
    assert a.common(b).Volume < 1e-6 and a.common(l).Volume < 1e-6 and b.common(lb).Volume < 1e-6
    # the snap: the ridge sits in the groove with clearance all round
    assert RIDGE - SK_CLR < GROOVE_D and 2 * RIDGE < GROOVE_H + 2 * (GROOVE_D - (RIDGE - SK_CLR))
    for nm, s, col in (("SleeveA", a, (0.85, 0.85, 0.80)), ("SleeveB", b, (0.85, 0.85, 0.80)),
                       ("LidA", l, (0.55, 0.60, 0.65)), ("LidB", lb, (0.55, 0.60, 0.65)), ("Bar", cu, (0.80, 0.50, 0.25))):
        o = doc.addObject("Part::Feature", nm)
        o.Shape = s
    pa = export_print(a, "busbar_sleeve_a")
    pb = export_print(b, "busbar_sleeve_b")
    pl = export_print(l, "busbar_sleeve_lid", flip=True)
    plate(pa, pb, pl)
    doc.recompute()
    doc.saveAs(HERE + "BusbarSleeve.FCStd")
    Import.export([doc.getObject(n) for n in ("SleeveA", "SleeveB", "LidA", "LidB", "Bar")], HERE + "BusbarSleeve.step")
    print("window per cable: %.1f wide, %.0f high; engagement of the snap %.1f mm" % (NOTCH, RISE - SKIRT, RIDGE - SK_CLR))


main()
