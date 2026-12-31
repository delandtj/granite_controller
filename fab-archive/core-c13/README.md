# Core C13: order sheet

C12 with a land pattern for U3 that takes two chips. Drawn 2026-12-30.
**Only the `g0b1` set is ordered** (JLC, 2026-12-30, SMT026123066780; planned: 5,
the exact quantity is in the JLC order). **The `g070` set is not ordered**
(user, 2026-12-31). Nothing built or tested
yet: work through "First board" when they arrive. C12's set stays in fab-archive/core-c12 (KiCad source: commit 4752353).

| Set | U3 | For |
|---|---|---|
| `g070/` | STM32G070CBT6, LQFP-48, 128 KB (C529338) | first two pods: the firmware of today |
| `g0b1/` | STM32G0B1CEU6, UFQFPN-48, 512 KB (C2829190) | a few now to develop on (user, 2026-12-30), the later pods after that. **No pod quantity before the firmware and the bootloader have run on these** |

Upload the gerbers zip, the BOM csv and the CPL csv of **one** folder, never
mixed: the copper is the same, solder mask and paste are not. A g070 board
cannot take the UFQFPN chip (its belly pad is under the mask), but it takes
any LQFP-48 STM32G0B1 without the N suffix (CBT6, CCT6, CET6).

Board settings: as the batch 2 core order (4 layers, parts on both sides).

## Against C12

- U3: pads from the UFQFPN's inner end to the LQFP's outer end, a 5.6 mm GND
  pad under the chip with 6 vias. Everything that ran under the chip is routed
  around it: +3V3, SWCLK, SCL2, CAN_RX, MCP_CS, ADR1.
- J7 (SWD, 2.54 mm holes) 2 mm further from J6, 0.9 mm to the left.
- +3V3 between C18 and C20 on the back is straight.
- New bare pads TX, RX, GND (TP1-TP3): USART2 of the ROM bootloader, to flash
  a blank chip with a 3.3 V USB-serial adapter. Not tried yet. BOOT0 is
  SWCLK, on J7 with RST.
- `g070/`: BOM as C12 (U3's footprint name differs), CPL the same as C12.
- `g0b1/`: U3 changed; U5, Y2, C33, C34, C35, R35, R36 not fitted.
- Not touched: the Fly-Buck and its noise fixes, the isolation gap, the
  connectors, the outline, the holes.

## JLC checks

Seen in JLC's top view of the `g0b1` set on 2026-12-30: U3 is the flat
package, its pin 1 dot at the marked corner (JLC's view is turned a quarter
clockwise: upper right there); U5 and Y2 empty as meant. J2, J3 and J301 are
on the bottom, so not in that view; the BOM has 61 lines (`g070`: 64).

JLC's placement pictures of the `g0b1` order, both sides, were checked against
the board file on 2026-12-31: pin 1 or polarity of every polarised part is right.
JLC asked about D1 and J6; both are right as drawn (D1's cathode is on VIN).

To check if the `g070` set is ordered:

- [ ] Both sides: U3's pin 1 at the upper left (by the triangle),
      J2, J3 and J301 on the bottom with their open ends off the edge, the
      rest as on the C12 sheet (D2, pin 1 of U1, U2, U5, U6, C1).
- [ ] JLC may ask about U3's long pads: they are meant, two packages share them.
- [ ] For a reorder: stock again on the day (2026-12-30: all lines fine for
      15 g070, 30 g0b1).

## First board

- [ ] 3.3 V and SWD first, 48 V off; then the touch test of docs/handoff.md
      with the cap plug in the last unit, then once without it.

- [ ] g0b1: these are bench boards. Flash over SWD (J5, J6 or J7); the
      `link-fdcan` build first, then the bootloader.

## Checks (2026-12-30)

ERC 0. DRC the known 6 warnings, 0 unconnected, parity 0. Isolation 0 pairs
under 1 mm. Both sets: 0 DRC errors, F copper identical. Firmware `cargo
check` passes for both chips (the G0B1 build is still set up for the 256 KB
CC part).

Rebuild: `power/pp-48-fd/tools/core_c13.sh <C12 board>`, then
`power/pp-48-fd/tools/core_fab.sh <out dir>`.
