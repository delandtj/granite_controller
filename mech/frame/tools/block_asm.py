# Assembled block as built (2026-12-21): run with  freecadcmd tools/block_asm.py
#
# The first block in the aquarium is the whole model turned half a turn about
# the across axis (x): frame z points UP in the tank, so the model's own
# coordinates are the tank's, with z up. Nothing is rotated here.
#   - carrier on x < 0, unit XT60s at the bottom edge of the units, node
#     outputs (GH, terminals) at the top, controller strip below the units
#   - infra frame (with switch and core) at y 0..36, unit 1's chain plug at
#     that end; end frame at the far end
# Node boards are the BoardRef stand-in (180 x 1.6 x 180) from Frame.FCStd.
# No coolers: the HaloStack bridge/copper stack in Frame.FCStd is obsolete.
# Ribbons are not drawn.
# Writes asm/block_asm.step (one body per part) and prints CHK lines.
import os
import FreeCAD as App, Import, Part
V = App.Vector
FRAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__))) + "/"
OUT = os.environ.get("ASM_OUT", FRAME + "asm/block_asm.step")
INFRA_D, PITCH, N = 36.0, 41.6, 8

fr = App.openDocument(FRAME + "Frame.FCStd")
node = fr.getObject("FrameBody").Shape.copy()
board = fr.getObject("BoardRef").Shape.copy()
infra = App.openDocument(FRAME + "InfraFrame.FCStd")
car = App.openDocument(FRAME + "PlaneCarrier.FCStd")
end = App.openDocument(FRAME + "EndFrame.FCStd")

doc = App.newDocument("block_asm")
out = []
def add(name, shape, dy=0.0):
    s = shape.copy()
    if dy:
        s.translate(V(0, dy, 0))
    o = doc.addObject("Part::Feature", name)
    o.Shape = s
    out.append(o)
    return o

for o in infra.Objects:
    if o.TypeId == "Part::Feature":
        add(o.Name, o.Shape)
for k in range(N):
    y = INFRA_D + k * PITCH
    add("Node%d_frame" % (k + 1), node, y)
    add("Node%d_board" % (k + 1), board, y)
add("EndFrame", end.getObject("EndFrame").Shape, INFRA_D + N * PITCH)
for o in car.Objects:
    if o.TypeId == "Part::Feature":
        add(o.Name, o.Shape)
L = INFRA_D + N * PITCH + 9.0
add("BusBarPos", Part.makeBox(10, L, 10, V(3, 0, 125)))
add("BusBarNeg", Part.makeBox(10, L, 10, V(3, 0, 107)))
doc.recompute()
Import.export(out, OUT)

print("CHK block length %.1f, bodies %d -> %s" % (L, len(out), OUT))
