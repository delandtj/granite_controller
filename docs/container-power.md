# Container power

Status: exploring (2026-11-15). Nothing here is decided; the open
items are listed at the end.

One container holds 2 pods of 48 nodes (6 blocks each), 3 GPU nodes,
4 storage nodes and the switches that come with them. The feed is
3 x 400 V with neutral, 63 A per phase.

The drawing is `cabling/container-power.yml` (WireViz, generated
`.svg` and `.bom.tsv` next to it). What hangs on one block feed is
in `docs/block-cabling.md`.

## How the phases are shared

- Each pod has its own 48 V bus. A rectifier shelf feeds it, with its
  230 V modules in multiples of three, one third on each phase. All
  modules share the bus load, so a pod loads the three phases equally
  whatever nodes are on or off.
- Losing a phase costs a pod a third of its rectifiers, not a third of
  its nodes.
- Each bus is earthed at one point, at its shelf (docs/adr/0003
  decision 14). Two pods are two buses and two earth points, both on
  the container's earth bar.
- The 230 V loads hang on one three-phase rack PDU and are spread by
  hand: one GPU node per phase; the storage nodes and switches fill
  up the phases after that. A device with two supplies takes them
  from two different phases.
- Cooling (pumps, dry cooler) shares the same 63 A. Three-phase
  motors load the phases equally by themselves.

## Budget

A feed of 63 A per phase is 43.5 kW. Taking 80 % for continuous load
leaves 50 A per phase, 34.8 kW.

Per block, at the wall. Assumed: 95 % port module, 95 % rectifier,
25 W for the switch and the core. Not measured.

| | Node maximum (120 W per node) | Slot limit (250 W per node) |
|---|---|---|
| 8 nodes at 19 V | 0.96 kW | 2.00 kW |
| Block at 48 V | 1.04 kW | 2.13 kW |
| Block at 230 V | 1.09 kW | 2.24 kW |

Per phase:

| Load | Node maximum | Slot limit |
|------|---------|---------|
| Pod A (6 blocks, 6.5 / 13.5 kW) | 9.5 A | 19.6 A |
| Pod B (6 blocks, 6.5 / 13.5 kW) | 9.5 A | 19.6 A |
| Both pods | 19.0 A | 39.1 A |
| Left of 50 A continuous | 31.0 A | 10.9 A |
| Left of 63 A | 44.0 A | 23.9 A |

The nodes are 120 W at most (user, 2026-12-05), so the first column
is the real ceiling of a pod; the second is what the slots could
deliver. With every node at 120 W, the GPU nodes, storage nodes,
switches and cooling together have 31.0 A per phase, 21.4 kW in all,
before the feed passes 80 %. At the slot limit they would have
10.9 A per phase, 7.5 kW.

## Sizes that follow

- Rectifier shelf per pod: 6.2 kW out with every node at 120 W, about
  130 A at 48 V (12.8 kW, about 270 A, at the slot limit). Six 3 kW
  modules (two per phase) give 18 kW; with one phase lost 12 kW
  remain, which carries the 6.2 kW. Four modules (12 kW) carry it
  too, with one module to spare, but cannot be split equally over
  three phases.
- Branch per shelf: 32 A three-phase breaker, 5 x 6 mm2.
- Bus to blocks: six feeds per pod, 2 x 16 mm2, one per block, with
  no fuse or breaker per block (decided, user, 2026-12-01; see
  docs/block-cabling.md). Protection is the fuses at the supplies,
  upstream.
- Neutral: full size. Balanced loads leave little current in it, but
  a lost phase or an uneven PDU does not.

## Open

- **GPU and storage node power**, and whether they have two supplies.
  Until then the PDU branch and the phase table above are not
  complete. Three GPU nodes of more than 2.5 kW each do not fit beside
  two pods at the slot limit.
- **Cooling load.** Not known, and it comes out of the same 63 A.
- **Rectifiers.** Not chosen: make, module size, single-phase modules
  on a three-phase shelf or three-phase modules, spare modules.
- **Bus voltage.** The planes are designed for 40-60 V in
  (docs/handoff.md); 48 V or 54 V on the bus is not fixed. At 54 V the
  bus current drops to about 115 A per pod (240 A at the slot limit).
- **Earth leakage protection** in front of the rectifiers (which type
  of device they need) is not looked at.
- **Where it all sits**: board, shelves and buses relative to the two
  tanks. Every length in the drawing is a placeholder.
