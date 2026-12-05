# Frames, first batch

The frames of a block as printed for the first batch, kept so that more
blocks can be added later with parts that match. Saved 2026-12-05: the infra
frame from commit 7b427fd, the rest from commit 67b2fba (the files in
`mech/frame/` on that day).

| Part | Print files | CAD | Last changed |
|------|-------------|-----|--------------|
| Node frame | `frame.stl`, `frame.3mf`, `frame_flood.3mf`, `flood_modifiers.stl` | `Frame.FCStd`, `Frame.step` | 2026-12-05 |
| Node frame for the K129 cooler | `frame_k129.stl`, `frame_k129.3mf` | `Frame_k129.step` | 2026-11-26 |
| Infra frame | `infra_frame.stl`, `infra_frame.3mf`, `infra_frame_flood.3mf` | `InfraFrame.FCStd`, `InfraFrame.step`, `infra_frame.py` | 2026-12-05 |
| End frame | `end_frame.stl`, `end_frame.3mf`, `end_frame_flood.3mf` | `EndFrame.FCStd`, `EndFrame.step`, `end_frame.py` | 2026-11-26 |
| Plane carrier, one half | `plane_carrier_half.stl`, `plane_carrier_half.3mf` | `PlaneCarrier.FCStd`, `PlaneCarrier.step`, `plane_carrier_half.step`, `plane_carrier.py` | 2026-12-02 |

Infra frame in this batch:

- Core 48 mm in from the bus bar side (CORE_X0 = 100), on pin standoffs with clips.
- Slots for the two 48 V feed lugs in the inner wall of the bar channels,
  14 mm wide, 24 mm from the outer face.
- Tails 0.30 clear per side in the node frames' grooves (for PETG).

Node frame in this batch: tails 0.15 thinner per side (commit 81bf47a). The
K129 variant was exported on 2026-11-26, before that change.

`InfraFrame.step` is in tank axes (z up); the `.FCStd` files are in frame axes.

The `.py` generators are copies for reference, do not run them here: they
build on `Frame.FCStd` next to them and write their outputs there. To
regenerate this batch exactly, check out commit 67b2fba and run them in
`mech/frame/`.

Known issue: the minus feed lug has only 12 mm between the channel wall and
the edge of the switch for the 16 mm2 cable to turn. To revise in the next
design, not in this batch.
