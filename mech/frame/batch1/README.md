# Infra frame, first batch

The infra frame as printed for the first batch of blocks, kept so that more
blocks can be added later with frames that match. Saved 2026-12-05 from
commit 7b427fd.

- Core 48 mm in from the bus bar side (CORE_X0 = 100), on pin standoffs with clips.
- Slots for the two 48 V feed lugs in the inner wall of the bar channels,
  14 mm wide, 24 mm from the outer face.
- Tails 0.30 clear per side in the node frames' grooves (for PETG).

Files: `infra_frame.stl`, `infra_frame.3mf` and `infra_frame_flood.3mf` are
the print files; `InfraFrame.step` is in tank axes (z up), `InfraFrame.FCStd`
in frame axes.

`infra_frame.py` is a copy for reference, do not run it here: it builds on
`Frame.FCStd` next to it and writes its outputs there. To regenerate this
batch exactly, check out commit 7b427fd and run it in `mech/frame/`.

Known issue: the minus feed lug has only 12 mm between the channel wall and
the edge of the switch for the 16 mm2 cable to turn. To revise before the
next design change, not in this batch.
