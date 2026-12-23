# Test plate for the bare switch board: run with  freecadcmd tools/switch_pin_test.py
#
# Checks whether the bare board (PCB-SWTG018AS) drops onto three locating pins, before those
# pins go into infra_frame.py. Writes ../switch_pin_test.3mf, .stl and .step.
#
# Axes: the board seen with its ports up (+y) and its parts side facing you (+z), origin at the
# bottom left corner of the board. The plate lies flat on the bed (z = 0) and the board lies on
# the standoffs with its parts side up, so nothing is mirrored. The STEP file is in these axes,
# the meshes are the same but centred on the bed.
#
# Three standoffs with a pin each, joined by flat bars. Raised dots on the bar next to each
# pin give its number: 1, 2 or 3 dots for H1, H2, H3. Prints without supports.

import os
import FreeCAD as App
import Part
import Mesh
import MeshPart
import Import

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__))) + "/"
OUT = HERE + "switch_pin_test"
V = App.Vector

# hole centres on the board, and the centre distances measured with calipers (the ones that count)
HOLES = [(3.62, 32.36), (103.47, 4.02), (143.41, 58.93)]
DIST = {(0, 1): 103.8, (0, 2): 142.3, (1, 2): 67.9}
HOLE_D = 3.4
RING_D = 6.0                          # copper ring round each hole, the standoff stays inside it

SO_D, SO_H = 6.0, 4.0                 # standoff, height above the bars (room for solder pins)
PIN_D, PIN_H, PIN_TIP = 3.1, 2.6, 0.5 # pin, its length (board 1.6 + 1), taper as in infra_frame.py
BAR_W, BAR_T = 10.0, 3.0              # flat bars between the standoffs
DOT_D, DOT_H = 2.4, 0.6               # number dots, raised on the bar
DOT_X0, DOT_DX = 8.0, 4.0             # first dot from the pin centre, and the step along the bar
DOT_TO = (1, 2, 0)                    # the dots of each pin lie on the bar towards this one

ZTOP = BAR_T + SO_H                   # top of the standoffs, where the board lies


def cyl(x, y, z0, z1, d):
    return Part.makeCylinder(d / 2.0, z1 - z0, V(x, y, z0))


def bar(a, b):
    a, b = V(a[0], a[1], 0), V(b[0], b[1], 0)
    u = (b - a).normalize()
    n = V(-u.y, u.x, 0) * (BAR_W / 2)
    return Part.Face(Part.makePolygon([a - n, b - n, b + n, a + n, a - n])).extrude(V(0, 0, BAR_T))


def build():
    parts = [bar(HOLES[i], HOLES[j]) for (i, j) in DIST]
    for i, (x, y) in enumerate(HOLES):
        parts.append(cyl(x, y, 0, BAR_T, BAR_W))              # round corner
        parts.append(cyl(x, y, 0, ZTOP, SO_D))
        parts.append(cyl(x, y, 0, ZTOP + PIN_H - PIN_TIP, PIN_D))
        parts.append(Part.makeCone(PIN_D / 2, PIN_D / 2 - PIN_TIP, PIN_TIP, V(x, y, ZTOP + PIN_H - PIN_TIP)))
        t = HOLES[DOT_TO[i]]
        u = V(t[0] - x, t[1] - y, 0).normalize()
        for k in range(i + 1):
            r = DOT_X0 + k * DOT_DX
            parts.append(cyl(x + u.x * r, y + u.y * r, 0, BAR_T + DOT_H, DOT_D))
    s = parts[0].fuse(parts[1:]).removeSplitter()
    return s.Solids[0] if len(s.Solids) == 1 else s


def pin_axes(shape):
    """Centre and diameter of the pins, read back from the finished solid: vertical cylinder
    faces that reach above the standoffs."""
    found = {}
    for f in shape.Faces:
        if isinstance(f.Surface, Part.Cylinder) and f.BoundBox.ZMax > ZTOP + 0.1:
            c = f.Surface.Center
            found[(round(c.x, 3), round(c.y, 3))] = 2 * f.Surface.Radius
    return sorted(found.items())                              # by x: H1, H2, H3


def main():
    shape = build()
    print("CHK valid", shape.isValid(), "solids", len(shape.Solids), "bbox", shape.BoundBox, "vol", round(shape.Volume))
    pins = pin_axes(shape)
    print("CHK pins found", len(pins), pins)
    for (i, j), want in DIST.items():
        (a, _), (b, _) = pins[i], pins[j]
        d = ((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2) ** 0.5
        print("CHK H%d-H%d %.3f, measured %.1f, off %+.3f %s" % (i + 1, j + 1, d, want, d - want, "ok" if abs(d - want) <= 0.05 else "BAD"))
    for i, (_, d) in enumerate(pins):
        print("CHK pin H%d %.2f in a %.1f hole: %.2f play %s" % (i + 1, d, HOLE_D, HOLE_D - d, "ok" if d < HOLE_D else "BAD"))
    print("CHK standoff %.1f within the %.1f ring %s" % (SO_D, RING_D, "ok" if SO_D <= RING_D else "BAD"))

    # handedness, seen from +z (parts side): H1 -> H2 -> H3 runs counterclockwise, a mirrored plate would not
    (a, _), (b, _), (c, _) = pins
    turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    print("CHK seen from the pin side H1-H2-H3 counterclockwise", "ok" if turn > 0 else "BAD (mirrored)")

    # above the board's seat only the pins, and each within its hole
    above = shape.common(Part.makeBox(400, 400, 50, V(-100, -100, ZTOP)))
    rest = above
    for (x, y) in HOLES:
        rest = rest.cut(cyl(x, y, ZTOP - 1, ZTOP + 50, HOLE_D))
    print("CHK above the standoff tops (z %.1f): %.1f mm3, outside the holes %.4f mm3 %s" % (
        ZTOP, above.Volume, rest.Volume, "ok" if above.Volume > 1 and rest.Volume < 1e-3 else "BAD"))

    doc = App.newDocument("SwitchPinTest")
    f = doc.addObject("Part::Feature", "SwitchPinTest")
    f.Shape = shape
    Import.export([f], OUT + ".step")
    p = shape.copy()
    bb = p.BoundBox
    p.translate(V(-bb.Center.x, -bb.Center.y, -bb.ZMin))      # centred on the bed, no turn
    mf = doc.addObject("Mesh::Feature", "print_mesh")
    mf.Mesh = MeshPart.meshFromShape(Shape=p, LinearDeflection=0.02, AngularDeflection=0.2, Relative=False)
    for ext in (".stl", ".3mf"):
        Mesh.export([mf], OUT + ext)
        chk = Mesh.Mesh(OUT + ext)
        print("CHK", ext, "bbox", chk.BoundBox, "vol", round(chk.Volume), "watertight", chk.isSolid(), "nonmanifold", chk.hasNonManifolds())


main()
