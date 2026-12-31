# Block cabling

Status: exploring (2026-11-15). Nothing here is decided beyond what the
ADRs it cites decide and the decisions listed under "Decided"; the open
items are listed at the end.

A block is the unit everything else is a multiple of: one row of 8
nodes, one plane (core + 4 units, a port module per node), one block
switch and one controller. A pod is N blocks; the table at the end
scales the counts.

The harness drawings are WireViz files in `cabling/`. Each `.yml` is
the source; the `.svg` and `.bom.tsv` next to it are generated:

```sh
cd cabling
uvx wireviz -f st *.yml
```

| Drawing | What it shows |
|---------|---------------|
| `cabling/block-power.yml` | 48 V from the supply to the units, the core and the switch supply |
| `cabling/node.yml` | the 19 V and front-panel cables from a unit slot to its node |
| `cabling/link.yml` | the controller's ribbon to the core (CAN FD and its 12 V) |
| `cabling/core.yml` | the core's two ribbons to unit 1 (2x7 chain, 2x3 link) |
| `cabling/network.yml` | node patch cables, the switch uplink, the controller's port |

The level above, the container's three-phase feed and the 48 V bus per
pod, is in `docs/container-power.md`.

## What is cabled and what is not

Board to board, no cable (docs/adr/0005, 0006):

- unit to unit: the 2x7 chain and the 2x3 link, plugged edge to edge
  at 4 mm, the units on the plane carrier's 2.9 mm pin standoffs, held
  by clips (see Decided);
- port module to unit: four M2 screws carry the power, a 2x3 1.27 mm
  header the signals.

Cabled:

- Core to unit 1: the pod layout (2026-11) puts the core in the infra
  frame, off the row, so its chain and link reach unit 1 over two short
  ribbons, male IDC plug at the core, socket at the unit.
- 48 V: one XT60 lead per unit, one XT30 lead for the core, one lead
  into the switch supply's screw terminals. No 48 V passes between
  boards.
- 19 V and front panel: two cables per node.
- Link: one ribbon from the controller to the core. It is also the
  controller's only supply (12 V from the core, isolated from the bus).
- Ethernet: one patch cable per node, one uplink per switch, one patch
  cable for the controller.

## Cable schedule, one block

| Id | Qty | From | To | Cable | Ends | Current |
|----|-----|------|----|-------|------|---------|
| W2 | 1 | supply bus, no fuse or breaker per block | distribution block in the fluid | 2 x 16 mm2 | lugs | about 44 A |
| W3-W6 | 4 | distribution block | unit J201 | 2 x 4 mm2 | XT60H-F | 14 A, limit 18.3 A |
| W7 | 1 | distribution block | core J1 | 2 x 0.75 mm2 | XT30U-F | under 1 A |
| W8 | 1 | distribution block | CUI DQD50-48-S12-T, 1 +Vin, 2 -Vin | 2 x 0.75 mm2 | screw terminal, 0.4 Nm max | 0.6-0.9 A |
| W9 | 1 | DQD50, 6 +Vout, 5 -Vout | switch 12 V inlet | 2 x 0.75 mm2 | screw terminal, barrel plug | up to 2.5 A |
| W_19V | 8 | unit J1 / J51 | node DC-045D jack | 2 x 14 AWG | screw terminal, barrel plug | 6.3 A at the node's 120 W maximum; the slot can give 13.2 A |
| W_FP | 8 | unit J2 / J52 | motherboard front-panel header | 4 x 28 AWG ribbon, 0.25 m | JST GH 4p, 2.54 mm housing | signal |
| W_LINK | 1 | controller-fd J15 | core J2 | 6-way ribbon, 0.35 m | 2x3 IDC socket both ends | about 0.2 A at 12 V |
| W_CHAIN | 1 | core J301 | unit 1 J301 | 14-way ribbon, 0.15 m | 2x7 male IDC plug, 2x7 IDC socket | signal |
| W_CORELINK | 1 | core J3 | unit 1 link plug | 6-way ribbon, 0.15 m | 2x3 male IDC plug, 2x3 IDC socket | about 0.2 A at 12 V |
| P1-P8 | 8 | node RJ45 | switch port 1-8 | Cat6 patch | RJ45 | - |
| UP | 1 | switch port 9 | top-of-rack SFP+ | SFP+ DAC, or modules and fibre | SFP+ | - |
| PC | 1 | controller-fd J1 | management switch | Cat5e patch, straight | RJ45 | - |

Not a cable: two jumper caps on JP301 of unit 4 terminate the link.

What to buy is in `docs/block-bom.md`. The front-panel cable is 0.25 m,
measured on the frame by the user (2026-12-31); the estimate was 0.6 m.

Ribbon lengths follow the pod layout (pitch 41.6 mm, 216 mm frame, core
in the infra frame). The power leads are still placeholders (0.3-0.4 m
inside the block, 3 m to the outside): measure them on the first block.

## Grounds

Three domains, kept apart on purpose (docs/adr/0003 decision 14,
docs/adr/0006 decision 5, docs/adr/0008):

- Bus ground: supply, units, port modules, nodes. Earthed at one
  point, at the supply. Node ground is bus ground.
- Link ground: the link, the controller and everything on it
  (Ethernet, USB, probes). Isolated from the bus at the core.
  Functional isolation, not a safety barrier.
- Switch supply output: floats (proposed), so the switch's shielded
  ports do not tie bus ground to the network.

The front-panel cable has no ground wire of its own: a press returns
through the 19 V cable.

## Network

- The block switch has 8 copper ports and one SFP+, and a block has 8
  nodes. There is no port for the controller, so it is cabled to a
  management switch outside the block (firmware/docs/adr/0006,
  "Physical layout"). A controller on its own block's switch would
  cost a node.
- VLAN 1 is the switch's management VLAN (firmware/docs/adr/0006
  component 25). Node ports do not carry it. The uplink carries it
  untagged, and the PVID of the upstream port puts it in the
  management VLAN; the data VLANs ride the uplink tagged.
- The controller's port is 10/100 without auto-MDIX: a straight cable.

## Decided (user, 2026-12-01)

- **No fuse or breaker per block.** The block's 48 V is protected by
  the fuses at the power supplies, upstream of the bus. Nothing is
  added between the bus and the distribution block. The rule "no fuses
  in the fluid" (site/src/planning/immersion.md) still holds.
- **Block feed W2: 2 x 16 mm2**, as drawn in `cabling/block-power.yml`
  and listed in docs/block-bom.md. The pod layout's 2 x 10 mm2 is
  dropped.
- **Core and switch-supply leads (W7, W8, 0.75 mm2): no protection of
  their own for now; revisit later.** This is a known open item: with
  no block fuse, a short on one of these leads is cleared only by the
  supply fuse, which is sized for a whole block, so the thin wire can
  overheat before anything opens. No part is chosen for it.
- **Unit boards mount on pins and clips**: the plane carrier's 2.9 mm
  pin standoffs through the units' holes, held by printed clips. The
  clip fit is still to be checked: make one, test it. The core (in the
  infra frame) and the carrier itself keep 3 mm self-tapping screws
  (docs/handoff-frames.md).

## Open

- **19 V at the node: barrel plug** (user, 2026-11-23) into the AXB35's
  DC-045D jack. Measure the jack's pin before ordering, and check the
  plug's rating against 6.3 A (the node's 120 W maximum; the slot can
  give 13.2 A at 250 W); see docs/block-bom.md.
- **Core ribbon plugs.** The male IDC plugs go into the core's
  right-angle sockets side by side, 7.4 mm between their end pins: try
  the fit first. Check the current per chain pin against 28 AWG.
- **Motherboard front-panel pinout** and how it drives the power LED:
  not confirmed, so the node end of W_FP is not fixed.
- **Distribution block.** The part in the fluid is not chosen.
- **4 mm2 into an XT60H-F.** The ADR asks for 4 mm2 or more to a
  unit; check that it fits the cup, or use 12 AWG.
- **Supply and tank entry.** Which supply, and how 48 V and the
  network cables pass the tank wall (docs/handoff.md).
- **Switch supply.** A bought CUI DQD50-48-S12-T (ordered) replaces
  the pp-48-sw12 board of docs/adr/0008. Its input fuse is "TBD by
  customer" in the datasheet; none is fitted for now (see the leads
  below). Whether the switch sits in the fluid is open.
- **Core and switch-supply leads: protection to revisit** (user,
  2026-12-01). 0.75 mm2 with no protection of its own and no block
  fuse: a short on one of them is only cleared by the supply fuse,
  sized for a whole block, and can overheat the wire first. Built as
  drawn for now.
- **Unit clips.** The 2.9 mm pins in the units' holes and the clips
  snapping over the board edge without breaking: make one, test it
  (docs/handoff-frames.md, open checks).
- **Standby controller.** Not cabled here. It would sit at the far
  end of the link and terminate it instead of the jumper caps.

## Scaling to a pod

Per block, so multiply: 4 unit leads, 1 core lead, 1 switch-supply
lead and its 12 V lead, 2 core ribbons, 8 node power cables, 8
front-panel cables, 8 node patch cables, 1 uplink.

Per controller: 1 link ribbon and 1 patch cable to the management
switch. One controller per block is what is drawn. Up to 8 planes fit
one link (docs/adr/0006), so a controller could take 2 blocks (16
nodes) with the second core plugged onto the first plane's last unit;
that needs both planes in one line.

| Pod | Blocks | Unit leads | Node cable sets | Patch cables | Uplinks | Controllers at 1 / 2 blocks each |
|-----|--------|-----------|-----------------|--------------|---------|-----------------------------------|
| 8 nodes | 1 | 4 | 8 | 8 | 1 | 1 / 1 |
| 48 nodes | 6 | 24 | 48 | 48 | 6 | 6 / 3 |
| 64 nodes | 8 | 32 | 64 | 64 | 8 | 8 / 4 |
| 96 nodes | 12 | 48 | 96 | 96 | 12 | 12 / 6 |
