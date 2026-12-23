import os
FRAME = os.path.dirname(os.path.dirname(os.path.abspath(__file__))) + "/"  # mech/frame/
import sys
sys.argv=['x']
import FreeCAD as App, Import, Part, runpy, os
V=App.Vector
src=open(FRAME + "plane_carrier.py").read().replace('\nmain()\n','\n')
g={'__file__': FRAME + 'plane_carrier.py'}
exec(compile(src,'pc','exec'),g)
h=g['half']()
# tank way up: frame z points up since 2026-12-21, so the half is used as built (boards face -x;
# from 2026-11-19 to 12-21 it was turned 180 degrees about y here)
d=App.newDocument('h'); o=d.addObject('Part::Feature','CarrierHalf'); o.Shape=h; d.recompute()
Import.export([o],os.environ['OUT'])
print('CHK',h.BoundBox)
