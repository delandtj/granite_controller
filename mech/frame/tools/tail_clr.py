import os
FRAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__))) + "/"  # mech/frame/
# Thinner tails (dovetail tenons) on the legs, for PETG (run once:  freecadcmd tools/tail_clr.py,
# then tools/export.py, infra_frame.py, end_frame.py, plane_carrier.py).
# The grooves are the tail profile plus dt_clr (0.15) per side. That slid in PLA, not in PETG.
# tail_clr is taken off each flank and off the tip of the tails, so a tail has
# dt_clr + tail_clr = 0.30 per side in a groove. The grooves do not change, so a new frame
# also slides onto a frame printed before this, and the end frame (grooves only) stays as it is.
import FreeCAD as App
import Part
V = App.Vector
d = App.openDocument(FRAME + "Frame.FCStd")
sh = d.getObject("Params")
row = 2
while sh.getContents("A%d" % row):
    row += 1
if "tail_clr" not in [sh.getAlias("B%d" % r) for r in range(2, row)]:
    sh.set("A%d" % row, "'tail_clr")
    sh.set("B%d" % row, "0.15")
    sh.setAlias("B%d" % row, "tail_clr")
    sh.set("C%d" % row, "'Taken off each flank and the tip of the tails; with dt_clr in the grooves: 0.30 per side (PETG)")
    d.recompute()
    for n in ("ArmBotSketch", "ArmTopSketch"):
        s = d.getObject(n)
        for (p, e) in list(s.ExpressionEngine):
            new = e
            # the flanks keep their angle: the tip is narrower by the same offset, and by what the
            # shorter tail loses along the slope
            new = new.replace("Params.dt_neck / 2", "(Params.dt_neck / 2 - Params.tail_clr)")
            new = new.replace("Params.dt_wide / 2", "(Params.dt_wide / 2 - Params.tail_clr"
                              " - (Params.dt_wide - Params.dt_neck) / 2 / Params.dt_depth * Params.tail_clr)")
            new = new.replace("Params.pitch + Params.dt_depth", "Params.pitch + Params.dt_depth - Params.tail_clr")
            if new != e:
                s.setExpression(p, new)
                print("CHK", n, p, "=", new)
d.recompute()
b = d.getObject("FrameBody")
print("CHK valid", b.Shape.isValid(), "solids", len(b.Shape.Solids), "bbox", b.Shape.BoundBox, "errors",
      [o.Name for o in d.Objects if "Invalid" in o.State or "Error" in o.State])
# gap between a tail and the groove of the next frame, across x, at three depths
body = b.Shape.copy()
nxt = body.copy()
pitch = float(sh.get("pitch"))
nxt.translate(V(0, pitch, 0))
def seg(s, y, z, x0):
    c = s.common(Part.makeBox(18, 0.01, 0.01, V(x0 - 1, y, z)))
    return sorted((round(q.BoundBox.XMin - x0, 3), round(q.BoundBox.XMax - x0, 3)) for q in c.Solids)
for x0 in (0.0, float(sh.get("frame_w")) - float(sh.get("band"))):
    for z in (5.0, float(sh.get("frame_h")) - 5.0):
        for dy in (0.5, 3.0, 5.5):
            t, g = seg(body, pitch + dy, z, x0), seg(nxt, pitch + dy, z, x0)
            print("CHK leg x %5.1f z %5.1f depth %.1f: gap %.3f and %.3f" % (x0, z, dy, t[0][0] - g[0][1], g[1][0] - t[0][1]))
print("CHK tip gap", round(pitch + float(sh.get("dt_depth")) + float(sh.get("dt_clr")) - body.BoundBox.YMax, 3),
      "clash with the next frame", round(body.common(nxt).Volume, 3))
d.save()
