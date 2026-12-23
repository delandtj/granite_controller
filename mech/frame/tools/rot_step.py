import FreeCAD as App, Import, os
V=App.Vector
src=os.environ["ROT_IN"]; dst=os.environ["ROT_OUT"]
d=App.newDocument("r")
Import.insert(src,"r")
objs=[o for o in d.Objects if hasattr(o,"Shape") and o.TypeId=="Part::Feature"]
# frame z points up in the tank since 2026-12-21: model axes are tank axes, so this only
# copies the STEP (from 2026-11-19 to 12-21 it turned it 180 degrees about y)
d.recompute()
Import.export(objs,dst)
print("CHK",[(o.Label,o.Shape.BoundBox.YMin,o.Shape.BoundBox.YMax) for o in objs])
