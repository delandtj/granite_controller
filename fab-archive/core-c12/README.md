# Core rev C12: order sheet

12 assembled cores (user, 2026-12-27), one JLC order, replacing the batch 2
cores whose Fly-Buck U2 resets the units' expanders. Never ordered:
core C13 was ordered instead on 2026-12-30 (../core-c13/README.md).

Upload from `pp-48-core-fd/`: the gerbers zip, the BOM csv and the CPL csv.
Made with `pcbkit jlcfab` from power/pp-48-core-fd. If JLC
only sells boards in steps of five: 15 boards, 12 assembled if it lets you.
All 64 BOM lines were in stock for 15 on 2026-12-27; check again on the day.

Board settings: as the batch 2 core order (4 layers, parts on both sides).

## Against batch 2

- New parts: C36 10n 1kV 1206 (C107192), R27 10R 0603 (C22859), R304 1k 0402
  (C11702, already on the board).
- Moved: C11, C12, C13, C16, D2, R13, R17, R31. Nothing else in the BOM or
  the placement file differs.
- Left empty on purpose: C37, R28, C38, J4, J7, JP2.

## Before paying

- [x] Layout looked over and approved by the user, 2026-12-27.
- [x] Bench: plug + cap run with all 8 modules on, with the touch test: over
      an hour, 0 resets (batch 2 core, 2026-12-27).
- [ ] Optional, not worth holding the order for: 10 ohm in series with C13 on
      an old core (R27 is new here; bridge it if it causes trouble).
- [ ] JLC preview: D2 (moved and turned: cathode bar towards the bottom
      edge), pin 1 of U1, U2, U3, U5 and U6, C1's polarity.

## Checks

ERC 0, DRC the known 6, 0 unconnected, parity 0, isolation 0. How much the
new layout lowers the noise is not measured.
